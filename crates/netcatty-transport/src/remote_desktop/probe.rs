//! Protocol identification for a user-requested host test. No desktop session is created.
use super::*;
use x509_cert::{der::Decode, Certificate};

#[derive(Debug, Clone)]
pub enum ProbeProtocol {
    Rdp {
        security: RdpSecurityMode,
        load_balance_info: Option<String>,
    },
    Vnc,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProbeOptions {
    pub windows_tls: bool,
    pub allow_legacy_tls: bool,
    pub prefer_rsa_key_exchange: bool,
}

#[derive(Debug, Clone)]
pub struct CertificateInfo {
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    pub valid_from: String,
    pub valid_to: String,
}

#[derive(Debug, Clone, Default)]
pub struct DesktopProbeReport {
    pub rtt_ms: u128,
    pub banner: String,
    pub security_types: Vec<String>,
    pub tls: Option<String>,
    pub certificate: Option<CertificateInfo>,
}

type Stream = crate::ssh::BoxedStream;

pub async fn probe(
    route: DesktopRoute,
    proxy: Option<crate::types::ProxyConfig>,
    host: &str,
    port: u16,
    protocol: ProbeProtocol,
    progress: async_channel::Sender<RemoteDesktopEvent>,
) -> Result<DesktopProbeReport, TransportError> {
    probe_with_cancel(
        route,
        proxy,
        host,
        port,
        protocol,
        ProbeOptions::default(),
        progress,
        CancellationToken::new(),
    )
    .await
}

async fn dial_stream(
    route: &DesktopRoute,
    proxy: Option<&crate::types::ProxyConfig>,
    host: &str,
    port: u16,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Stream, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(TransportError::Cancelled),
        res = tokio::time::timeout(timeout, async {
            let stream: Stream = match (route, proxy) {
                (DesktopRoute::Direct, Some(proxy)) => match proxy.kind {
                    crate::types::ProxyKind::OpenVpn => Box::new(crate::openvpn::connect(proxy, host, port, timeout).await?),
                    crate::types::ProxyKind::Http => {
                        Box::new(crate::ssh::connect_via_http_proxy(proxy, host, port, timeout).await?)
                    }
                    crate::types::ProxyKind::Socks5 => {
                        Box::new(crate::ssh::connect_via_socks5_proxy(proxy, host, port, timeout).await?)
                    }
                    crate::types::ProxyKind::Command => crate::ssh_proxy_command::open(
                        proxy.command.as_deref().unwrap_or(""),
                        host,
                        port,
                        timeout,
                        || {},
                    )?,
                },
                (route, _) => Box::new(route.open(host, port).await?.0),
            };
            Ok::<_, TransportError>(stream)
        }) => {
            res.map_err(|_| TransportError::Timeout("Desktop TCP connection".into()))?
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn probe_with_cancel(
    route: DesktopRoute,
    proxy: Option<crate::types::ProxyConfig>,
    host: &str,
    port: u16,
    protocol: ProbeProtocol,
    options: ProbeOptions,
    progress: async_channel::Sender<RemoteDesktopEvent>,
    cancel: CancellationToken,
) -> Result<DesktopProbeReport, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    let _ = progress.try_send(RemoteDesktopEvent::Stage(format!(
        "Connecting to {}",
        crate::types::format_chain_hop_address(host, port)
    )));
    let started = std::time::Instant::now();
    let timeout = Duration::from_secs(8);
    let stream = dial_stream(&route, proxy.as_ref(), host, port, timeout, &cancel).await?;
    let rtt_ms = started.elapsed().as_millis();
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    let _ = progress.try_send(RemoteDesktopEvent::Stage("TCP connected".into()));
    let mut report = match protocol {
        ProbeProtocol::Rdp {
            security,
            load_balance_info,
        } => {
            let mut retry_windows = false;
            let first = tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(TransportError::Cancelled),
                res = tokio::time::timeout(
                    timeout,
                    rdp(
                        stream,
                        host,
                        security,
                        load_balance_info.as_deref(),
                        options,
                        &progress,
                        &cancel,
                        &mut retry_windows,
                    ),
                ) => res.map_err(|_| TransportError::Timeout("Desktop handshake".into()))?,
            };
            match first {
                Ok(report) => report,
                Err(err)
                    if !matches!(err, TransportError::Cancelled)
                        && !cancel.is_cancelled()
                        && !options.windows_tls
                        && !options.prefer_rsa_key_exchange
                        && (retry_windows || (legacy_tls::is_rsa_key_exchange_retryable_error(&err.to_string())
                            && legacy_tls::is_available())) =>
                {
                    let stage = if retry_windows {
                        WINDOWS_TLS_RETRY_STAGE
                    } else {
                        "Retrying TLS with RSA key exchange"
                    };
                    let _ = progress.try_send(RemoteDesktopEvent::Stage(stage.into()));
                    let retry_stream =
                        dial_stream(&route, proxy.as_ref(), host, port, timeout, &cancel).await?;
                    let retry_options = ProbeOptions {
                        windows_tls: retry_windows,
                        allow_legacy_tls: options.allow_legacy_tls,
                        prefer_rsa_key_exchange: !retry_windows,
                    };
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => Err(TransportError::Cancelled),
                        res = tokio::time::timeout(
                            timeout,
                            rdp(
                                retry_stream,
                                host,
                                security,
                                load_balance_info.as_deref(),
                                retry_options,
                                &progress,
                                &cancel,
                                &mut retry_windows,
                            ),
                        ) => res.map_err(|_| TransportError::Timeout("Desktop handshake".into()))?,
                    }?
                }
                Err(err) => return Err(err),
            }
        }
        ProbeProtocol::Vnc => tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(TransportError::Cancelled),
            res = tokio::time::timeout(timeout, vnc(stream, host, &progress, &cancel)) => {
                res.map_err(|_| TransportError::Timeout("Desktop handshake".into()))?
            }
        }?,
    };
    report.rtt_ms = rtt_ms;
    Ok(report)
}

fn protocol_error(error: impl std::fmt::Display) -> TransportError {
    TransportError::Protocol(error.to_string())
}

fn populate_cert_info(
    der: &[u8],
    fingerprint: String,
    report: &mut DesktopProbeReport,
) -> Result<(), TransportError> {
    let cert = Certificate::from_der(der)
        .map_err(protocol_error)?
        .tbs_certificate;
    report.certificate = Some(CertificateInfo {
        fingerprint,
        subject: cert.subject.to_string(),
        issuer: cert.issuer.to_string(),
        valid_from: cert.validity.not_before.to_string(),
        valid_to: cert.validity.not_after.to_string(),
    });
    Ok(())
}

async fn inspect_tls(
    stream: Stream,
    host: &str,
    options: ProbeOptions,
    report: &mut DesktopProbeReport,
    cancel: &CancellationToken,
    retry: Option<(u32, &mut bool)>,
) -> Result<(), TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    #[cfg(windows)]
    if options.windows_tls {
        let (_, der) = windows_tls::connect(stream, host).await?;
        report.tls = Some("Windows TLS".into());
        return populate_cert_info(&der, legacy_tls::format_sha256_fingerprint(&der), report);
    }
    if options.allow_legacy_tls || options.prefer_rsa_key_exchange {
        let tls_stream = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(TransportError::Cancelled),
            res = legacy_tls::connect_tls(
                stream,
                host,
                legacy_tls::LegacyTlsOptions {
                    allow_legacy_tls: options.allow_legacy_tls,
                    prefer_rsa_key_exchange: options.prefer_rsa_key_exchange,
                },
            ) => res,
        }?;
        let version = tls_stream.protocol_version();
        let cipher = tls_stream.cipher_name();
        if !version.is_empty() && !cipher.is_empty() {
            report.tls = Some(format!("{version} · {cipher}"));
        } else if !version.is_empty() {
            report.tls = Some(version);
        }
        let der = tls_stream
            .peer_cert_der()
            .ok_or_else(|| protocol_error("Missing peer certificate"))?;
        let fingerprint = legacy_tls::format_sha256_fingerprint(der);
        return populate_cert_info(der, fingerprint, report);
    }

    let captured = Arc::new(Mutex::new(None));
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(protocol_error)?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(RdpFingerprintVerifier {
        captured_sha256: captured.clone(),
    }))
    .with_no_client_auth();
    let server = legacy_tls::rustls_server_name(host)?;
    let stream = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(TransportError::Cancelled),
        res = TlsConnector::from(Arc::new(tls)).connect(server, stream) => {
            if let (Err(err), Some((selected, retry))) = (&res, retry) {
                *retry = retry_windows_tls(selected, err, captured.lock().is_some());
            }
            res?
        },
    };
    let session = stream.get_ref().1;
    report.tls = Some(format!(
        "{:?} · {:?}",
        session
            .protocol_version()
            .ok_or_else(|| protocol_error("Missing TLS version"))?,
        session
            .negotiated_cipher_suite()
            .ok_or_else(|| protocol_error("Missing TLS cipher"))?
            .suite()
    ));
    let der = session
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| protocol_error("Missing peer certificate"))?;
    let fingerprint = captured
        .lock()
        .take()
        .map(|(_, fp)| fp)
        .unwrap_or_else(|| legacy_tls::format_sha256_fingerprint(der.as_ref()));
    populate_cert_info(der.as_ref(), fingerprint, report)
}

fn negotiation_failure(code: u32) -> TransportError {
    let detail = match code {
        1 => "SSL_REQUIRED_BY_SERVER: Server requires TLS/SSL security (use TLS or Auto mode)",
        2 => "SSL_NOT_ALLOWED_BY_SERVER: Server does not allow TLS/SSL",
        3 => "SSL_CERT_NOT_ON_SERVER: Server has no TLS certificate configured",
        4 => "INCONSISTENT_FLAGS: Inconsistent RDP negotiation flags",
        5 => "HYBRID_REQUIRED_BY_SERVER: Server requires Network Level Authentication (NLA / CredSSP)",
        6 => "SSL_WITH_USER_AUTH_REQUIRED_BY_SERVER: Server requires TLS with user authentication",
        _ => return protocol_error(format!("RDP negotiation failed (code {code})")),
    };
    protocol_error(detail)
}

#[allow(clippy::too_many_arguments)]
async fn rdp(
    mut stream: Stream,
    host: &str,
    security: RdpSecurityMode,
    load_balance_info: Option<&str>,
    options: ProbeOptions,
    progress: &async_channel::Sender<RemoteDesktopEvent>,
    cancel: &CancellationToken,
    retry_windows: &mut bool,
) -> Result<DesktopProbeReport, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    let requested = rdp_connection_modes(security, options.windows_tls)?[0];
    let mut req = build_x224_connection_request(requested, "");
    if let Some(info) = load_balance_info
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty())
    {
        let cookie = format!("{info}\r\n");
        let length = u8::try_from(usize::from(req[4]) + cookie.len())
            .map_err(|_| protocol_error("RDP routing data is too long"))?;
        req.splice(11..11, cookie.bytes());
        req[4] = length;
        let total = req.len() as u16;
        req[2..4].copy_from_slice(&total.to_be_bytes());
    }
    stream.write_all(&req).await?;
    let mut header = [0; 4];
    stream.read_exact(&mut header).await?;
    let size = u16::from_be_bytes([header[2], header[3]]) as usize;
    if size < 11 || header[..2] != [3, 0] {
        return Err(protocol_error("Invalid RDP negotiation packet"));
    }
    let mut packet = vec![0; size];
    packet[..4].copy_from_slice(&header);
    stream.read_exact(&mut packet[4..]).await?;
    let selected = match parse_x224_connection_confirm(&packet)? {
        X224NegotiationOutcome::SelectedProtocol(p) => p,
        X224NegotiationOutcome::StandardRdpImplicit => 0,
        X224NegotiationOutcome::FailureCode(code) => return Err(negotiation_failure(code)),
    };
    check_windows_tls_selection(options.windows_tls, selected)?;
    let name = match selected {
        0 => "Standard RDP",
        1 => "TLS",
        2 => "NLA / CredSSP",
        4 => "RDSTLS",
        8 => "NLA / CredSSP Extended",
        _ => return Err(protocol_error("Unknown RDP security protocol")),
    };
    let _ = progress.try_send(RemoteDesktopEvent::Stage(format!(
        "RDP negotiated · {name}"
    )));
    let mut report = DesktopProbeReport {
        banner: name.to_owned(),
        ..Default::default()
    };
    if selected != 0 {
        let _ = progress.try_send(RemoteDesktopEvent::Stage("TLS handshake".into()));
        inspect_tls(stream, host, options, &mut report, cancel, Some((selected, retry_windows))).await?;
    }
    Ok(report)
}

fn vnc_type(id: u32) -> String {
    match id {
        1 => "None",
        2 => "VNCAuth",
        5 => "RA2",
        6 => "RA2ne",
        16 => "Tight",
        18 => "TLS",
        19 => "VeNCrypt",
        20 => "SASL",
        21 => "MD5",
        22 => "xvp",
        30 => "Apple ARD",
        35 => "Apple DH",
        113 => "MSLogonII",
        129 => "RA2-256",
        130 => "RA2ne-256",
        _ => return format!("Type {id}"),
    }
    .into()
}

async fn vnc(
    mut stream: Stream,
    host: &str,
    progress: &async_channel::Sender<RemoteDesktopEvent>,
    cancel: &CancellationToken,
) -> Result<DesktopProbeReport, TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    let mut bytes = [0; 12];
    stream.read_exact(&mut bytes).await?;
    if !bytes.starts_with(b"RFB ")
        || bytes[7] != b'.'
        || bytes[11] != b'\n'
        || !bytes[4..7]
            .iter()
            .chain(&bytes[8..11])
            .all(u8::is_ascii_digit)
    {
        return Err(protocol_error("Invalid VNC/RFB protocol banner"));
    }
    let banner = std::str::from_utf8(&bytes[..11])
        .map_err(protocol_error)?
        .to_owned();
    let major = banner[4..7].parse::<u32>().map_err(protocol_error)?;
    let minor = banner[8..11].parse::<u32>().map_err(protocol_error)?;
    let version = if major < 3 || major == 3 && minor < 7 {
        3
    } else if major == 3 && minor == 7 {
        7
    } else {
        8
    };
    let _ = progress.try_send(RemoteDesktopEvent::Stage(banner.clone()));
    stream
        .write_all(format!("RFB 003.00{version}\n").as_bytes())
        .await?;
    let count = if version < 7 {
        stream.read_u32().await?
    } else {
        u32::from(stream.read_u8().await?)
    };
    if count == 0 {
        // A zero type/count already means rejection. An omitted or malformed
        // optional explanation must not turn it into a socket error.
        let detail = tokio::time::timeout(Duration::from_secs(2), async {
            let len = stream.read_u32().await?.min(4096) as usize;
            let mut reason = vec![0; len];
            stream.read_exact(&mut reason).await?;
            Ok::<_, std::io::Error>(String::from_utf8_lossy(&reason).trim().to_owned())
        })
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "Server rejected connection".into());
        return Err(protocol_error(format!("VNC connection refused: {detail}")));
    }
    let types = if version < 7 {
        vec![count]
    } else {
        let mut values = vec![0; count as usize];
        stream.read_exact(&mut values).await?;
        values.into_iter().map(u32::from).collect()
    };
    let mut report = DesktopProbeReport {
        banner,
        security_types: types.iter().copied().map(vnc_type).collect(),
        ..Default::default()
    };
    let _ = progress.try_send(RemoteDesktopEvent::Stage(format!(
        "VNC security · {}",
        report.security_types.join(", ")
    )));
    if version >= 7 && types.contains(&19) {
        let _ = tokio::time::timeout(
            Duration::from_secs(4),
            vencrypt(stream, host, &mut report, progress, cancel),
        )
        .await;
    }
    Ok(report)
}

async fn vencrypt(
    mut stream: Stream,
    host: &str,
    report: &mut DesktopProbeReport,
    progress: &async_channel::Sender<RemoteDesktopEvent>,
    cancel: &CancellationToken,
) -> Result<(), TransportError> {
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    stream.write_u8(19).await?;
    let mut version = [0; 2];
    stream.read_exact(&mut version).await?;
    if version[0] != 0 || version[1] < 2 {
        return Ok(());
    }
    stream.write_all(&[0, 2]).await?;
    if stream.read_u8().await? != 0 {
        return Ok(());
    }
    let n = stream.read_u8().await?;
    if n > 64 {
        return Ok(());
    }
    let mut choices = Vec::new();
    for _ in 0..n {
        let id = stream.read_u32().await?;
        let name = match id {
            256 => "Plain".into(),
            257 => "TLSNone".into(),
            258 => "TLSVnc".into(),
            259 => "TLSPlain".into(),
            260 => "X509None".into(),
            261 => "X509Vnc".into(),
            262 => "X509Plain".into(),
            _ => id.to_string(),
        };
        report.security_types.push(format!("VeNCrypt:{name}"));
        choices.push(id);
    }
    if let Some(id) = (260..=262).find(|s| choices.contains(s)) {
        stream.write_u32(id).await?;
        if stream.read_u8().await? == 1 {
            let _ = progress.try_send(RemoteDesktopEvent::Stage("TLS handshake".into()));
            inspect_tls(stream, host, ProbeOptions::default(), report, cancel, None).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn vnc_probe_uses_proxy_reports_vencrypt_and_stops_before_login() {
        use crate::types::{ProxyConfig, ProxyKind};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                headers.push(socket.read_u8().await.unwrap());
            }
            assert!(headers.starts_with(b"CONNECT desktop.invalid:5999 "));
            socket
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\nRFB 003.008\n")
                .await
                .unwrap();
            let mut client = [0; 12];
            socket.read_exact(&mut client).await.unwrap();
            assert_eq!(&client, b"RFB 003.008\n");
            socket.write_all(&[2, 2, 19]).await.unwrap();
            assert_eq!(socket.read_u8().await.unwrap(), 19);
            socket.write_all(&[0, 2]).await.unwrap();
            assert_eq!(socket.read_u16().await.unwrap(), 2);
            socket
                .write_all(&[0, 2, 0, 0, 1, 0, 0, 0, 1, 2])
                .await
                .unwrap();
            let mut bytes = [0; 16];
            assert_eq!(socket.read(&mut bytes).await.unwrap(), 0);
        });
        let proxy = ProxyConfig {
            kind: ProxyKind::Http,
            host: "127.0.0.1".into(),
            port,
            username: None,
            password: None,
            command: None,
        };
        let (tx, _) = async_channel::unbounded();
        let result = probe(
            DesktopRoute::Direct,
            Some(proxy),
            "desktop.invalid",
            5999,
            ProbeProtocol::Vnc,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(
            result.security_types,
            ["VNCAuth", "VeNCrypt", "VeNCrypt:Plain", "VeNCrypt:TLSVnc"]
        );
        assert!(result.certificate.is_none());
        server.await.unwrap();
    }
}

#[cfg(test)]
#[path = "probe_refusal_tests.rs"]
mod refusal_tests;
