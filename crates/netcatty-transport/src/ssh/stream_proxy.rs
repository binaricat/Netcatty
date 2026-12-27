use super::*;

pub(super) fn emit_connection_progress(
    events_tx: &async_channel::Sender<TransportEvent>,
    hop: u32,
    total_hops: u32,
    label: &str,
    address: &str,
    stage: ConnectionStage,
    detail: Option<String>,
) {
    let ev = ConnectionProgressEvent::new(hop, total_hops, label, address, stage, detail);
    let _ = events_tx.try_send(TransportEvent::ConnectionProgress(ev));
}

// ---------------------------------------------------------------------------
// PrefixedStream: Preserves Coalesced Bytes After HTTP CONNECT / SOCKS5 Proxy
// ---------------------------------------------------------------------------

/// Wraps an async byte stream with a leading buffer of bytes already read during
/// proxy handshake (e.g., an SSH banner coalesced into the HTTP 200 TCP packet).
/// Regression guard #15 (#3804).
pub struct PrefixedStream<S> {
    pub(super) prefix: Vec<u8>,
    pub(super) offset: usize,
    pub(super) inner: S,
}

impl<S> PrefixedStream<S> {
    pub fn new(prefix: Vec<u8>, inner: S) -> Self {
        Self {
            prefix,
            offset: 0,
            inner,
        }
    }

    pub fn remaining_prefix_len(&self) -> usize {
        self.prefix.len().saturating_sub(self.offset)
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for PrefixedStream<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.offset < self.prefix.len() {
            let remaining = &self.prefix[self.offset..];
            let to_copy = remaining.len().min(buf.remaining());
            buf.put_slice(&remaining[..to_copy]);
            self.offset += to_copy;
            if self.offset >= self.prefix.len() {
                self.prefix.clear();
                self.offset = 0;
            }
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PrefixedStream<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub trait AsyncByteStream: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> AsyncByteStream for T {}
pub type BoxedStream = Box<dyn AsyncByteStream>;

// ---------------------------------------------------------------------------
// HTTP CONNECT & SOCKS5 Proxy Connectors
// ---------------------------------------------------------------------------

fn proxy_connect_error(kind: &str, address: &str, error: io::Error) -> TransportError {
    if error.kind() == io::ErrorKind::ConnectionRefused {
        TransportError::Connect(tcp_connect_error_text(address, &error))
    } else {
        TransportError::Connect(format!("{kind} proxy connect failed: {error}"))
    }
}

/// Connect through an HTTP `CONNECT` proxy, returning a `PrefixedStream` that
/// preserves any bytes coalesced after `\r\n\r\n`.
pub async fn connect_via_http_proxy(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> Result<PrefixedStream<TcpStream>, TransportError> {
    let proxy_addr = format_chain_hop_address(&proxy.host, proxy.port);
    let deadline = tokio::time::Instant::now() + timeout;
    let timed_out = |_| {
        TransportError::Timeout(format!(
            "Proxy connection timeout to {}",
            format_chain_hop_address(target_host, target_port)
        ))
    };
    let mut stream = tokio::time::timeout_at(deadline, TcpStream::connect(&proxy_addr))
        .await
        .map_err(timed_out)?
        .map_err(|e| proxy_connect_error("HTTP", &proxy_addr, e))?;
    let _ = stream.set_nodelay(true);

    let authority = format_authority(target_host, target_port);
    let mut req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
    );
    if let Some((user, pass)) = proxy.username.as_deref().zip(proxy.password.as_deref())
        .filter(|(user, pass)| !user.is_empty() && !pass.is_empty())
    {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        req.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
    }
    req.push_str("\r\n");

    tokio::time::timeout_at(deadline, async {
        stream.write_all(req.as_bytes()).await?;
        stream.flush().await
    })
    .await
    .map_err(timed_out)?
    .map_err(|e| TransportError::Connect(format!("HTTP proxy write failed: {e}")))?;

    let mut header_buf = Vec::with_capacity(512);
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        let n = tokio::time::timeout_at(deadline, stream.read(&mut tmp))
            .await
            .map_err(timed_out)?
            .map_err(|e| TransportError::Connect(format!("HTTP proxy read failed: {e}")))?;
        if n == 0 {
            return Err(TransportError::Connect(
                "HTTP proxy closed connection before response".into(),
            ));
        }
        header_buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_http_header_end(&header_buf) {
            break pos;
        }
        if header_buf.len() > 16_384 {
            return Err(TransportError::Protocol(
                "HTTP proxy response header too large".into(),
            ));
        }
    };

    // proxyUtils.cjs decodes the status line as Latin-1. Do not expose
    // subsequent headers or the start of a coalesced SSH banner in the error.
    let line = header_buf[..header_end]
        .split(|&byte| matches!(byte, b'\r' | b'\n'))
        .next()
        .unwrap_or_default();
    let status_line: String = line.iter().copied().map(char::from).collect();
    let mut status = status_line.split_ascii_whitespace();
    if !matches!(status.next(), Some("HTTP/1.0" | "HTTP/1.1")) || status.next() != Some("200") {
        return Err(TransportError::Connect(format!(
            "HTTP proxy error: {status_line}"
        )));
    }

    let trailing = header_buf.split_off(header_end);
    Ok(PrefixedStream::new(trailing, stream))
}

pub(super) fn find_http_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|idx| idx + 4)
}

pub(super) fn format_authority(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Connect through an RFC 1928 / RFC 1929 SOCKS5 proxy, returning a `PrefixedStream`.
pub async fn connect_via_socks5_proxy(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> Result<PrefixedStream<TcpStream>, TransportError> {
    tokio::time::timeout(timeout, socks5_handshake(proxy, target_host, target_port))
        .await
        .map_err(|_| TransportError::Timeout(format!(
            "Proxy connection timeout to {}",
            format_chain_hop_address(target_host, target_port)
        )))?
}

pub(super) async fn socks5_handshake(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
) -> Result<PrefixedStream<TcpStream>, TransportError> {
    let proxy_addr = format_chain_hop_address(&proxy.host, proxy.port);
    let mut stream = TcpStream::connect(&proxy_addr)
        .await
        .map_err(|e| proxy_connect_error("SOCKS5", &proxy_addr, e))?;
    let _ = stream.set_nodelay(true);

    let has_auth = proxy.username.as_deref().is_some_and(|s| !s.is_empty())
        && proxy.password.as_deref().is_some_and(|s| !s.is_empty());
    let greeting: Vec<u8> = if has_auth {
        vec![0x05, 0x02, 0x00, 0x02]
    } else {
        vec![0x05, 0x01, 0x00]
    };
    stream.write_all(&greeting).await?;
    stream.flush().await?;

    let mut method_reply = [0u8; 2];
    stream.read_exact(&mut method_reply)
        .await
        .map_err(|e| TransportError::Connect(format!("SOCKS5 greeting read failed: {e}")))?;
    if method_reply[0] != 0x05 {
        return Err(TransportError::Protocol("Invalid SOCKS5 response".into()));
    }

    match method_reply[1] {
        0x00 => {}
        0x02 if has_auth => {
            let user = proxy.username.as_deref().unwrap_or("").as_bytes();
            let pass = proxy.password.as_deref().unwrap_or("").as_bytes();
            if user.len() > 255 || pass.len() > 255 {
                return Err(TransportError::Protocol(
                    "SOCKS5 username/password exceeds 255 bytes".into(),
                ));
            }
            let mut auth_req = Vec::with_capacity(3 + user.len() + pass.len());
            auth_req.push(0x01);
            auth_req.push(user.len() as u8);
            auth_req.extend_from_slice(user);
            auth_req.push(pass.len() as u8);
            auth_req.extend_from_slice(pass);
            stream.write_all(&auth_req).await?;
            stream.flush().await?;

            let mut auth_reply = [0u8; 2];
            stream.read_exact(&mut auth_reply).await?;
            if auth_reply[1] != 0x00 {
                return Err(TransportError::Connect("SOCKS5 authentication failed".into()));
            }
        }
        _ => return Err(TransportError::Connect("SOCKS5 authentication method not supported".into())),
    }

    // Brackets delimit an IPv6 authority, not the binary SOCKS5 address.
    // Keep the original name for scoped literals: ATYP 4 cannot carry a zone ID.
    let ipv6_candidate = target_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(target_host);
    let mut req = vec![0x05, 0x01, 0x00];
    if let Ok(ip4) = target_host.parse::<std::net::Ipv4Addr>() {
        req.push(0x01);
        req.extend_from_slice(&ip4.octets());
    } else if let Ok(ip6) = ipv6_candidate.parse::<std::net::Ipv6Addr>() {
        req.push(0x04);
        req.extend_from_slice(&ip6.octets());
    } else {
        let host_bytes = target_host.as_bytes();
        if host_bytes.len() > 255 {
            return Err(TransportError::Protocol("SOCKS5 domain too long".into()));
        }
        req.push(0x03);
        req.push(host_bytes.len() as u8);
        req.extend_from_slice(host_bytes);
    }
    req.extend_from_slice(&target_port.to_be_bytes());
    stream.write_all(&req).await?;
    stream.flush().await?;

    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr)
        .await
        .map_err(|e| TransportError::Connect(format!("SOCKS5 reply read failed: {e}")))?;
    if hdr[0] != 0x05 {
        return Err(TransportError::Protocol("Invalid SOCKS5 connect reply".into()));
    }
    let addr_len = match hdr[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut l = [0u8; 1];
            stream.read_exact(&mut l).await?;
            l[0] as usize
        }
        _ => return Err(TransportError::Protocol("Invalid SOCKS5 connect reply".into())),
    };
    let mut bound_address = vec![0u8; addr_len + 2];
    stream.read_exact(&mut bound_address).await?;
    if hdr[1] != 0 {
        let reason = match hdr[1] {
            1 => "General failure",
            2 => "Connection not allowed",
            3 => "Network unreachable",
            4 => "Host unreachable",
            5 => "Connection refused",
            6 => "TTL expired",
            7 => "Command not supported",
            8 => "Address type not supported",
            _ => "Unknown",
        };
        return Err(TransportError::Connect(format!("SOCKS5 error: {reason}")));
    }

    Ok(PrefixedStream::new(Vec::new(), stream))
}

#[cfg(test)]
#[path = "stream_proxy_tests.rs"]
mod tests;
