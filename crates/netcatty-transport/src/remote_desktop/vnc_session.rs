use super::*;
use crate::types::VncEncoding;

pub(crate) trait DesktopIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin> DesktopIo for T {}

#[derive(Clone, Default)]
pub enum DesktopRoute {
    #[default]
    Direct,
    /// Direct TCP dial through SOCKS5, HTTP CONNECT, or a proxy command.
    Proxy(crate::types::ProxyConfig),
    Ssh(Arc<crate::ssh::SshClientConnection>),
}

impl DesktopRoute {
    pub(super) async fn open(&self, host: &str, port: u16) -> Result<(Box<dyn DesktopIo>, std::net::SocketAddr), TransportError> {
        match self {
            Self::Direct => {
                let stream = TcpStream::connect((host,port)).await?;
                stream.set_nodelay(true)?;
                let addr=stream.local_addr()?;
                Ok((Box::new(stream),addr))
            }
            Self::Proxy(proxy) => {
                let timeout = Duration::from_secs(20);
                let stream: Box<dyn DesktopIo> = match proxy.kind {
                    crate::types::ProxyKind::Http => Box::new(crate::ssh::connect_via_http_proxy(proxy, host, port, timeout).await?),
                    crate::types::ProxyKind::Socks5 => Box::new(crate::ssh::connect_via_socks5_proxy(proxy, host, port, timeout).await?),
                    crate::types::ProxyKind::Command => {
                        let inner = crate::ssh_proxy_command::open(
                            proxy.command.as_deref().unwrap_or_default(),
                            host,
                            port,
                            timeout,
                            || {},
                        )?;
                        // The proxy-command stream is not Sync. Bridge it through a
                        // loopback TCP socket so RDP's framed reader can share it.
                        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|err| TransportError::Connect(err.to_string()))?;
                        let bridge = listener.local_addr().map_err(|err| TransportError::Connect(err.to_string()))?;
                        tokio::spawn(async move {
                            if let Ok((mut local, _)) = listener.accept().await {
                                let mut inner = inner;
                                let _ = tokio::io::copy_bidirectional(&mut local, &mut inner).await;
                            }
                        });
                        let stream = TcpStream::connect(bridge).await?;
                        stream.set_nodelay(true)?;
                        Box::new(stream)
                    }
                };
                Ok((stream, std::net::SocketAddr::from(([127, 0, 0, 1], 0))))
            }
            Self::Ssh(connection) => {
                let channel = connection.open_direct_tcpip(host,port,"127.0.0.1",0).await?;
                Ok((Box::new(channel.into_stream()), std::net::SocketAddr::from(([127,0,0,1],0))))
            }
        }
    }
}

/// RFB XVP power action codes (RFC 6143 / TightVNC XVP extension, message type 250).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VncXvpAction {
    Shutdown = 2,
    Reboot = 3,
    Reset = 4,
}

impl VncXvpAction {
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            2 => Some(Self::Shutdown),
            3 => Some(Self::Reboot),
            4 => Some(Self::Reset),
            _ => None,
        }
    }
}

pub fn encode_vnc_xvp_packet(action: VncXvpAction) -> [u8; 4] {
    [250, 0, 1, action as u8]
}

pub(super) enum VncCmd {
    Encoding(VncEncoding),
    Refresh,
    Pointer { x: u16, y: u16, buttons: u8, wheel: i16 },
    Key { keysym: u32, pressed: bool },
    Clipboard(String),
    Resize { width: u16, height: u16, screen_id: u32, flags: u32 },
    SetReadOnly(bool),
    SetPaused(bool),
    Xvp(VncXvpAction),
}

/// Pure-Rust RFB VNC client over `tokio::net::TcpStream` emitting `RgbaFrame`s.
pub struct VncSession {
    pub(super) events_rx: async_channel::Receiver<RemoteDesktopEvent>,
    pub(super) events_tx: async_channel::Sender<RemoteDesktopEvent>,
    pub(super) cmd_tx: mpsc::Sender<VncCmd>,
    pub(super) cancel: CancellationToken,
    pub(super) closed: Arc<AtomicBool>,
    pub(super) size: Arc<Mutex<(u32, u32)>>,
    pub(super) resize_screen: Arc<Mutex<Option<(u32, u32)>>>,
    pub(super) view_only: AtomicBool,
    pub(super) security_label: &'static str,
}

impl VncSession {
    pub async fn connect(config: VncConfig) -> Result<Self, TransportError> {
        Self::connect_with_progress(config,None).await
    }

    pub async fn connect_with_progress(config:VncConfig,progress:Option<async_channel::Sender<RemoteDesktopEvent>>)->Result<Self,TransportError> {
        Self::connect_over(config,progress,DesktopRoute::Direct).await
    }

    pub async fn connect_over(config:VncConfig,progress:Option<async_channel::Sender<RemoteDesktopEvent>>,route:DesktopRoute)->Result<Self,TransportError> {
        // Individual network I/O steps apply `connect_timeout_secs`; do NOT wrap the
        // entire handshake so interactive TOFU CertificatePrompt dialogs never time out.
        Self::handshake(config,progress,route).await
    }

    pub(super) async fn handshake(config:VncConfig,progress:Option<async_channel::Sender<RemoteDesktopEvent>>,route:DesktopRoute)->Result<Self,TransportError>{
        let stage=|msg:&str|{if let Some(s)=&progress{let _=s.try_send(RemoteDesktopEvent::Stage(msg.into()));}};
        let addr = (config.hostname.as_str(),config.port);
        let timeout = Duration::from_secs(config.connect_timeout_secs.max(1));
        let dial = std::time::Instant::now();
        let (mut stream,_) = tokio::time::timeout(timeout,route.open(addr.0,addr.1)).await
            .map_err(|_|TransportError::Timeout("VNC connection".into()))??;
        let latency = dial.elapsed();
        stage("Negotiating RFB version");

        // 1. RFB ProtocolVersion handshake (12 bytes: "RFB xxx.yyy\n")
        let mut ver_buf = [0u8; 12];
        tokio::time::timeout(timeout, stream.read_exact(&mut ver_buf))
            .await
            .map_err(|_| TransportError::Timeout("VNC version handshake timed out".into()))??;
        let server_ver = String::from_utf8_lossy(&ver_buf);
        if !server_ver.starts_with("RFB ") {
            return Err(TransportError::Protocol(format!(
                "invalid VNC banner: {server_ver}"
            )));
        }
        let minor: u32 = server_ver
            .get(8..11)
            .and_then(|s| s.parse().ok())
            .unwrap_or(8);
        let negotiated_minor = if minor >= 8 {
            8
        } else if minor >= 7 {
            7
        } else {
            3
        };
        let client_ver = format!("RFB 003.{negotiated_minor:03}\n");
        tokio::time::timeout(timeout, async {
            stream.write_all(client_ver.as_bytes()).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| TransportError::Timeout("VNC version write timed out".into()))??;

        // 2. Security negotiation (encrypted-first: VeNCrypt 19 -> Apple ARD 30 -> VncAuth 2 -> None 1)
        let has_password = config.password.as_deref().is_some_and(|p| !p.is_empty());
        let selected_sec = if negotiated_minor >= 7 {
            let mut count_buf = [0u8; 1];
            tokio::time::timeout(timeout, stream.read_exact(&mut count_buf))
                .await
                .map_err(|_| TransportError::Timeout("VNC security list timed out".into()))??;
            let count = count_buf[0] as usize;
            if count == 0 {
                let reason = tokio::time::timeout(timeout, read_rfb_string(&mut stream))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                return Err(TransportError::Auth(format!(
                    "VNC server rejected connection: {reason}"
                )));
            }
            let mut types = vec![0u8; count];
            tokio::time::timeout(timeout, stream.read_exact(&mut types))
                .await
                .map_err(|_| TransportError::Timeout("VNC security types read timed out".into()))??;
            let choice = vnc_security::select_vnc_security_type(&types, has_password)?;
            tokio::time::timeout(timeout, async {
                stream.write_all(&[choice]).await?;
                stream.flush().await
            })
            .await
            .map_err(|_| TransportError::Timeout("VNC security selection write timed out".into()))??;
            choice
        } else {
            let mut sec_buf = [0u8; 4];
            tokio::time::timeout(timeout, stream.read_exact(&mut sec_buf))
                .await
                .map_err(|_| TransportError::Timeout("VNC 3.3 security type timed out".into()))??;
            let code = u32::from_be_bytes(sec_buf);
            if code == 0 {
                let reason = tokio::time::timeout(timeout, read_rfb_string(&mut stream))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                return Err(TransportError::Auth(reason));
            }
            code as u8
        };

        stage("Authenticating VNC session");
        let security_label: &'static str = match selected_sec {
            vnc_security::SEC_NONE => {
                if negotiated_minor >= 8 {
                    vnc_security::read_rfb_security_result(&mut stream, negotiated_minor, timeout).await?;
                }
                "None"
            }
            vnc_security::SEC_VNC_AUTH => {
                let mut challenge = [0u8; 16];
                tokio::time::timeout(timeout, stream.read_exact(&mut challenge))
                    .await
                    .map_err(|_| TransportError::Timeout("VNC challenge timed out".into()))??;
                let password = config.password.as_deref().unwrap_or("");
                let response = vnc_des_encrypt_challenge(password.as_bytes(), &challenge);
                tokio::time::timeout(timeout, async {
                    stream.write_all(&response).await?;
                    stream.flush().await
                })
                .await
                .map_err(|_| TransportError::Timeout("VNC auth write timed out".into()))??;
                vnc_security::read_rfb_security_result(&mut stream, negotiated_minor, timeout).await?;
                "VNCAuth"
            }
            vnc_security::SEC_VENCRYPT => {
                let (upgraded, label) = vnc_security::negotiate_vencrypt(
                    stream,
                    &config,
                    negotiated_minor,
                    &progress,
                    timeout,
                )
                .await?;
                stream = upgraded;
                label
            }
            vnc_security::SEC_RA2
            | vnc_security::SEC_RA2_NE
            | vnc_security::SEC_RA2_256
            | vnc_security::SEC_RA2_NE_256 => {
                let (upgraded, label) = vnc_security::vnc_ra2::authenticate_ra2(
                    stream,
                    selected_sec,
                    &config,
                    negotiated_minor,
                    timeout,
                )
                .await?;
                stream = upgraded;
                label
            }
            vnc_security::SEC_APPLE_ARD => {
                vnc_security::authenticate_ard(&mut stream, &config, negotiated_minor, timeout).await?
            }
            other => {
                return Err(TransportError::Unsupported(format!(
                    "unsupported VNC security type: {other}"
                )));
            }
        };

        // 3. ClientInit & ServerInit
        stream
            .write_all(&[if config.shared { 1 } else { 0 }])
            .await?;
        stream.flush().await?;

        stage("Reading RFB desktop configuration");
        let mut init_hdr = [0u8; 24];
        stream.read_exact(&mut init_hdr).await?;
        let fb_width = u16::from_be_bytes([init_hdr[0], init_hdr[1]]) as u32;
        let fb_height = u16::from_be_bytes([init_hdr[2], init_hdr[3]]) as u32;
        if !valid_rfb_size(fb_width, fb_height) { return Err(TransportError::Protocol("Invalid VNC framebuffer size".into())); }
        let name_len = u32::from_be_bytes(init_hdr[20..24].try_into().unwrap()) as usize;
        if name_len > 1_048_576 { return Err(TransportError::Protocol("VNC desktop name exceeds limit".into())); }
        let mut name_buf = vec![0u8; name_len];
        stream.read_exact(&mut name_buf).await?;

        // 4. SetPixelFormat: 32bpp, depth 24, little-endian RGBA8888 (R=0, G=8, B=16)
        let set_pf: [u8; 20] = [
            0, // SetPixelFormat
            0, 0, 0, // padding
            32, // bits-per-pixel
            24, // depth
            0,  // big-endian-flag = false (little-endian)
            1,  // true-color-flag = true
            0, 255, // red-max = 255
            0, 255, // green-max = 255
            0, 255, // blue-max = 255
            0,  // red-shift = 0
            8,  // green-shift = 8
            16, // blue-shift = 16
            0, 0, 0, // padding
        ];
        stream.write_all(&set_pf).await?;

        // 5. SetEncodings: RFC 6143 Tight (+7), CopyRect (1), Raw (0), DesktopSize (-223),
        // ExtendedDesktopSize (-308), LastRect (-224), and quality/compression presets.
        let saved_quality = config.quality_level;
        let saved_compression = config.compression_level;
        let set_enc = build_vnc_set_encodings_packet(saved_quality, saved_compression);
        stream.write_all(&set_enc).await?;

        // Request initial full framebuffer update
        let req = encode_fb_update_request(false, 0, 0, fb_width as u16, fb_height as u16);
        stream.write_all(&req).await?;
        stream.flush().await?;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<VncCmd>(128);
        let cancel = CancellationToken::new();
        let closed = Arc::new(AtomicBool::new(false));
        let size = Arc::new(Mutex::new((fb_width, fb_height)));

        let _ = events_tx.try_send(RemoteDesktopEvent::Status(SessionStatus::Connected));
        let _ = events_tx.try_send(RemoteDesktopEvent::Resized {
            width: fb_width,
            height: fb_height,
        });

        // Backpressure server-driven Fence replies when the peer stops reading.
        let (internal_tx, mut internal_rx) = mpsc::channel::<Vec<u8>>(16);
        let direct = matches!(route, DesktopRoute::Direct).then(|| (config.hostname.clone(),config.port));
        let fence = telemetry::Fence::default();
        let security = telemetry::Security {
            tls: security_label.starts_with("VeNCrypt X509"),
            ssh_tunnel: matches!(route, DesktopRoute::Ssh(_)),
        };
        let stream = telemetry::wrap(stream, &events_tx, direct, latency, security, Some((fence.clone(),internal_tx.clone())));
        let (reader, mut writer) = tokio::io::split(stream);
        let mut reader = tokio::io::BufReader::with_capacity(64 * 1024, reader);
        let mut view_only = config.view_only;
        let mut drag = None;
        let cancel_w = cancel.clone();
        let refresh_size=size.clone();
        let resize_screen = Arc::new(Mutex::new(None));
        let paused = Arc::new(AtomicBool::new(false));
        let paused_w = Arc::clone(&paused);
        let continuous_active = Arc::new(AtomicBool::new(false));
        let continuous_active_w = Arc::clone(&continuous_active);
        let continuous_active_r = Arc::clone(&continuous_active);
        let continuous_supported = Arc::new(AtomicBool::new(false));
        let continuous_supported_w = Arc::clone(&continuous_supported);
        let continuous_supported_r = Arc::clone(&continuous_supported);
        let write_updates = async move {
            loop {
                tokio::select! {
                    biased;
                    Some(raw) = internal_rx.recv() => {
                        if writer.write_all(&raw).await.is_err() || writer.flush().await.is_err() {
                            break;
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            VncCmd::SetReadOnly(next) => {
                                if next {
                                    if let Some((x,y)) = drag.take() {
                                        let mut release = [5u8,0,0,0,0,0];
                                        release[2..4].copy_from_slice(&u16::to_be_bytes(x));
                                        release[4..].copy_from_slice(&u16::to_be_bytes(y));
                                        if writer.write_all(&release).await.is_err() || writer.flush().await.is_err(){ break; }
                                    }
                                }
                                view_only = next;
                            }
                            VncCmd::Pointer { x, y, buttons, wheel } if !view_only => {
                                drag = (buttons & 7 != 0).then_some((x,y));
                                let mut pkt = vec![5u8, buttons];
                                pkt.extend_from_slice(&x.to_be_bytes());
                                pkt.extend_from_slice(&y.to_be_bytes());
                                if writer.write_all(&pkt).await.is_err() {
                                    break;
                                }
                                if wheel != 0 {
                                    let wheel_mask = if wheel > 0 { buttons | 0x08 } else { buttons | 0x10 };
                                    let mut p1 = vec![5u8, wheel_mask];
                                    p1.extend_from_slice(&x.to_be_bytes());
                                    p1.extend_from_slice(&y.to_be_bytes());
                                    let _ = writer.write_all(&p1).await;
                                    let _ = writer.write_all(&pkt).await;
                                }
                                let _ = writer.flush().await;
                            }
                            VncCmd::Key { keysym, pressed } if !view_only => {
                                let mut pkt = vec![4u8, if pressed { 1 } else { 0 }, 0, 0];
                                pkt.extend_from_slice(&keysym.to_be_bytes());
                                if writer.write_all(&pkt).await.is_err() || writer.flush().await.is_err() {
                                    break;
                                }
                            }
                            VncCmd::Clipboard(text) if !view_only => {
                                let bytes: Vec<u8> = text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
                                let mut pkt = vec![6u8, 0, 0, 0];
                                pkt.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                                pkt.extend_from_slice(&bytes);
                                if writer.write_all(&pkt).await.is_err() || writer.flush().await.is_err() {
                                    break;
                                }
                            }
                            VncCmd::Encoding(encoding) => {
                                let mut message = match encoding {
                                    VncEncoding::Host => build_vnc_set_encodings_packet(saved_quality, saved_compression),
                                    VncEncoding::Tight { jpeg, compression } => encoding_packet(tight_encodings(jpeg, compression)),
                                };
                                let (width, height) = *refresh_size.lock();
                                message.extend_from_slice(&encode_fb_update_request(false, 0, 0, width as u16, height as u16));
                                if writer.write_all(&message).await.is_err() || writer.flush().await.is_err() { break; }
                            }
                            VncCmd::Refresh => {
                                let (width,height)=*refresh_size.lock();
                                if writer.write_all(&encode_fb_update_request(false,0,0,width as u16,height as u16)).await.is_err()
                                    || writer.flush().await.is_err()
                                {
                                    break;
                                }
                            }
                            VncCmd::Resize { width, height, screen_id, flags } if !view_only => {
                                let packet = vnc_tight::encode_set_desktop_size(width, height, screen_id, flags);
                                if writer.write_all(&packet).await.is_err() || writer.flush().await.is_err() {
                                    break;
                                }
                            }
                            VncCmd::SetPaused(next_paused) => {
                                let was_paused = paused_w.swap(next_paused, Ordering::Relaxed);
                                if was_paused != next_paused {
                                    if next_paused {
                                        if continuous_active_w.swap(false, Ordering::Relaxed) {
                                            let pkt = encode_enable_continuous_updates(false, 0, 0, 0, 0);
                                            if writer.write_all(&pkt).await.is_err() || writer.flush().await.is_err() {
                                                break;
                                            }
                                        }
                                    } else {
                                        let (width, height) = *refresh_size.lock();
                                        let req = if continuous_supported_w.load(Ordering::Relaxed) {
                                            continuous_active_w.store(true, Ordering::Relaxed);
                                            encode_enable_continuous_updates(true, 0, 0, width as u16, height as u16).to_vec()
                                        } else {
                                            encode_fb_update_request(true, 0, 0, width as u16, height as u16)
                                        };
                                        if writer.write_all(&req).await.is_err() || writer.flush().await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                            VncCmd::Xvp(action) if !view_only => {
                                let pkt = encode_vnc_xvp_packet(action);
                                if writer.write_all(&pkt).await.is_err() || writer.flush().await.is_err() {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        };
        tokio::spawn(async move {
            // On shutdown discard the stream, even mid-packet or mid-flush.
            tokio::select! {
                biased;
                _ = cancel_w.cancelled() => {},
                _ = write_updates => {},
            }
        });

        let events_tx_r = events_tx.clone();
        let size_r = Arc::clone(&size);
        let resize_screen_r = Arc::clone(&resize_screen);
        let paused_r = Arc::clone(&paused);
        // A slow or truncated rectangle must not retain a framebuffer after close.
        let stop_reader = cancel.clone();
        let read_updates = async move {
            let mut cur_w = fb_width;
            let mut cur_h = fb_height;
            let mut framebuffer = vec![0u8; (cur_w as usize) * (cur_h as usize) * 4];
            for px in framebuffer.chunks_exact_mut(4) {
                px[3] = 255;
            }

            let mut tight = vnc_tight::TightDecoder::new();
            let mut fallbacks = vnc_encodings::VncFallbackDecoders::new();
            'messages: loop {
                let mut msg_type = [0u8; 1];
                if reader.read_exact(&mut msg_type).await.is_err() {
                    break;
                }

                match msg_type[0] {
                    0 => {
                        // FramebufferUpdate
                        let mut hdr = [0u8; 3];
                        if reader.read_exact(&mut hdr).await.is_err() {
                            break;
                        }
                        let num_rects = u16::from_be_bytes([hdr[1], hdr[2]]);
                        if events_tx_r.send(RemoteDesktopEvent::FrameBegin).await.is_err() {
                            break 'messages;
                        }
                        for _ in 0..num_rects {
                            let mut rhdr = [0u8; 12];
                            if reader.read_exact(&mut rhdr).await.is_err() {
                                break 'messages;
                            }
                            let rx = u16::from_be_bytes([rhdr[0], rhdr[1]]) as u32;
                            let ry = u16::from_be_bytes([rhdr[2], rhdr[3]]) as u32;
                            let rw = u16::from_be_bytes([rhdr[4], rhdr[5]]) as u32;
                            let rh = u16::from_be_bytes([rhdr[6], rhdr[7]]) as u32;
                            let enc = i32::from_be_bytes([rhdr[8], rhdr[9], rhdr[10], rhdr[11]]);

                            if matches!(enc, 0 | 1 | 5 | 6 | 16)
                                && (rx + rw > cur_w || ry + rh > cur_h)
                            {
                                break 'messages;
                            }
                            match enc {
                                vnc_cursor::RICH | vnc_cursor::X_CURSOR | vnc_cursor::VMWARE => {
                                    match vnc_cursor::read(&mut reader, enc, rx, ry, rw, rh).await {
                                        Ok(cursor) => {
                                            if events_tx_r.send(RemoteDesktopEvent::Cursor(cursor)).await.is_err() {
                                                break 'messages;
                                            }
                                        }
                                        Err(err) => {
                                            let _ = events_tx_r.try_send(RemoteDesktopEvent::Error(err.to_string()));
                                            break 'messages;
                                        }
                                    }
                                }
                                0 => {
                                    // Raw RGBA (32bpp)
                                    let byte_len = (rw as usize) * (rh as usize) * 4;
                                    let mut rect_buf = vec![0u8; byte_len];
                                    if reader.read_exact(&mut rect_buf).await.is_err() {
                                        break 'messages;
                                    }
                                    // Ensure opaque alpha channel
                                    for px in rect_buf.chunks_exact_mut(4) {
                                        px[3] = 255;
                                    }
                                    blit_rgba(
                                        &mut framebuffer,
                                        cur_w,
                                        cur_h,
                                        rx,
                                        ry,
                                        rw,
                                        rh,
                                        &rect_buf,
                                    );
                                    let _ = events_tx_r.send(RemoteDesktopEvent::Frame(
                                        RgbaFrame {
                                            width: cur_w,
                                            height: cur_h,
                                            dirty_rect: Some((rx, ry, rw, rh)),
                                            pixels: Bytes::from(rect_buf),
                                            jpeg_passthrough: None,
                                        },
                                    )).await;
                                }
                                1 => {
                                    // CopyRect
                                    let mut src = [0u8; 4];
                                    if reader.read_exact(&mut src).await.is_err() {
                                        break 'messages;
                                    }
                                    let sx = u16::from_be_bytes([src[0], src[1]]) as u32;
                                    let sy = u16::from_be_bytes([src[2], src[3]]) as u32;
                                    let copied =
                                        copy_rgba_rect(&mut framebuffer, cur_w, cur_h, sx, sy, rx, ry, rw, rh);
                                    let _ = events_tx_r.send(RemoteDesktopEvent::Frame(
                                        RgbaFrame {
                                            width: cur_w,
                                            height: cur_h,
                                            dirty_rect: Some((rx, ry, rw, rh)),
                                            pixels: Bytes::from(copied),
                                            jpeg_passthrough: None,
                                        },
                                    )).await;
                                }
                                vnc_encodings::ENCODING_HEXTILE
                                | vnc_encodings::ENCODING_ZLIB
                                | vnc_encodings::ENCODING_ZRLE => {
                                    let decoded = match enc {
                                        vnc_encodings::ENCODING_HEXTILE => {
                                            vnc_encodings::read_hextile(&mut reader, rw, rh).await
                                        }
                                        vnc_encodings::ENCODING_ZLIB => {
                                            fallbacks.read_zlib(&mut reader, rw, rh).await
                                        }
                                        _ => fallbacks.read_zrle(&mut reader, rw, rh).await,
                                    };
                                    let rect_buf = match decoded {
                                        Ok(buf) => buf,
                                        Err(error) => {
                                            let _ = events_tx_r.try_send(RemoteDesktopEvent::Error(error.to_string()));
                                            break 'messages;
                                        }
                                    };
                                    blit_rgba(&mut framebuffer, cur_w, cur_h, rx, ry, rw, rh, &rect_buf);
                                    let _ = events_tx_r.send(RemoteDesktopEvent::Frame(RgbaFrame {
                                        width: cur_w,
                                        height: cur_h,
                                        dirty_rect: Some((rx, ry, rw, rh)),
                                        pixels: Bytes::from(rect_buf),
                                        jpeg_passthrough: None,
                                    })).await;
                                }
                                7 => {
                                    let rect = match vnc_tight::read_rectangle(&mut reader, &mut tight, rw, rh).await {
                                        Ok(rect) => rect,
                                        Err(error) => {
                                            let _ = events_tx_r.try_send(RemoteDesktopEvent::Error(error.to_string()));
                                            break 'messages;
                                        }
                                    };
                                    if rect.rgba.len() == (rw as usize) * (rh as usize) * 4 {
                                        blit_rgba(&mut framebuffer, cur_w, cur_h, rx, ry, rw, rh, &rect.rgba);
                                    }
                                    let _ = events_tx_r.send(RemoteDesktopEvent::Frame(RgbaFrame {
                                        width: cur_w,
                                        height: cur_h,
                                        dirty_rect: Some((rx, ry, rw, rh)),
                                        pixels: Bytes::from(rect.rgba),
                                        jpeg_passthrough: rect.jpeg,
                                    })).await;
                                }
                                -223 | -308 => {
                                    if enc == -308 {
                                        let mut layout_header = [0; 4];
                                        if reader.read_exact(&mut layout_header).await.is_err() {break 'messages;}
                                        let mut first = None;
                                        for index in 0..layout_header[0] {
                                            let mut screen = [0; 16];
                                            if reader.read_exact(&mut screen).await.is_err(){break 'messages;}
                                            if index == 0 {
                                                first = Some((u32::from_be_bytes(screen[..4].try_into().unwrap()), u32::from_be_bytes(screen[12..].try_into().unwrap())));
                                            }
                                        }
                                        if rx == 1 && ry != 0 {continue;}
                                        *resize_screen_r.lock() = first;
                                    }
                                    if !valid_rfb_size(rw, rh) {break 'messages;}
                                    // DesktopSize pseudo-encoding
                                    cur_w = rw;
                                    cur_h = rh;
                                    *size_r.lock() = (cur_w, cur_h);
                                    framebuffer = vec![0u8; (cur_w as usize) * (cur_h as usize) * 4];
                                    if continuous_active_r.load(Ordering::Relaxed) && !paused_r.load(Ordering::Relaxed) {
                                        if internal_tx
                                            .send(encode_enable_continuous_updates(true, 0, 0, cur_w as u16, cur_h as u16).to_vec())
                                            .await
                                            .is_err()
                                        {
                                            break 'messages;
                                        }
                                    }
                                    if events_tx_r.send(RemoteDesktopEvent::Resized {
                                        width: cur_w,
                                        height: cur_h,
                                    }).await.is_err() { break 'messages; }
                                }
                                vnc_encodings::PSEUDO_QEMU_EXTENDED_KEY => {
                                    // Server acknowledges QEMU Extended Key Event support (0 payload bytes).
                                }
                                -224 => {
                                    // LastRect pseudo-encoding terminates the current FramebufferUpdate.
                                    break;
                                }
                                _ => {
                                    let _ = events_tx_r.try_send(RemoteDesktopEvent::Error(
                                        format!("unsupported VNC encoding {enc}"),
                                    ));
                                    break 'messages;
                                }
                            }
                        }

                        // LastRect also lands here. Never commit a truncated update.
                        if events_tx_r.send(RemoteDesktopEvent::FrameEnd).await.is_err() {
                            break 'messages;
                        }
                        // Request next incremental framebuffer update unless paused or using continuous updates
                        if !paused_r.load(Ordering::Relaxed) && !continuous_active_r.load(Ordering::Relaxed) {
                            let req = encode_fb_update_request(true, 0, 0, cur_w as u16, cur_h as u16);
                            if internal_tx.send(req).await.is_err() { break 'messages; }
                        }
                    }
                    1 => {
                        // SetColourMapEntries (skip)
                        let mut hdr = [0u8; 5];
                        if reader.read_exact(&mut hdr).await.is_err() {
                            break;
                        }
                        let num = u16::from_be_bytes([hdr[3], hdr[4]]) as usize;
                        let mut skip = vec![0u8; num * 6];
                        if reader.read_exact(&mut skip).await.is_err() {
                            break;
                        }
                    }
                    150 => {
                        // EndOfContinuousUpdates: per RFB ContinuousUpdates (-313) spec,
                        // servers send this once upon seeing -313 to advertise support and
                        // again after disabling continuous updates.
                        continuous_supported_r.store(true, Ordering::Relaxed);
                        if !paused_r.load(Ordering::Relaxed)
                            && !continuous_active_r.swap(true, Ordering::Relaxed)
                        {
                            if internal_tx
                                .send(encode_enable_continuous_updates(true, 0, 0, cur_w as u16, cur_h as u16).to_vec())
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                    248 => {
                        if fence.receive(&mut reader, &internal_tx).await.is_err() {break;}
                    }
                    2 => {
                        // Bell
                    }
                    3 => {
                        // ServerCutText
                        let mut hdr = [0u8; 7];
                        if reader.read_exact(&mut hdr).await.is_err() {
                            break;
                        }
                        let len = u32::from_be_bytes(hdr[3..].try_into().unwrap()) as usize;
                        if len > 16 * 1024 * 1024 {break;}
                        let mut bytes = vec![0; len];
                        if reader.read_exact(&mut bytes).await.is_err() {break;}
                        let text = bytes.into_iter().map(char::from).collect();
                        if events_tx_r.send(RemoteDesktopEvent::ClipboardText(text)).await.is_err() {break;}
                    }
                    _ => break,
                }
            }
        };
        let finished = events_tx.clone();
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = stop_reader.cancelled() => return,
                _ = read_updates => {}
            }
            stop_reader.cancel();
            let _ = finished.send(RemoteDesktopEvent::Status(SessionStatus::Disconnected)).await;
        });

        Ok(Self {
            events_rx,
            events_tx,
            cmd_tx,
            cancel,
            closed,
            size,
            resize_screen,
            view_only: AtomicBool::new(config.view_only),
            security_label,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        *self.size.lock()
    }
}

#[async_trait]
impl RemoteDesktopSession for VncSession {
    fn supports_dynamic_resize(&self) -> bool {
        !self.view_only.load(Ordering::Acquire) && !self.closed.load(Ordering::SeqCst) && self.resize_screen.lock().is_some()
    }

    fn security_label(&self) -> Option<&'static str> {
        Some(self.security_label)
    }
    fn events(&self) -> async_channel::Receiver<RemoteDesktopEvent> {
        self.events_rx.clone()
    }

    async fn send_pointer(
        &self,
        x: u16,
        y: u16,
        buttons: u8,
        wheel_delta: i16,
    ) -> Result<(), TransportError> {
        self.cmd_tx
            .send(VncCmd::Pointer {
                x,
                y,
                buttons,
                wheel: wheel_delta,
            })
            .await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn send_key(
        &self,
        scancode: u32,
        pressed: bool,
        unicode: Option<char>,
    ) -> Result<(), TransportError> {
        let keysym = unicode.map(char_to_x11_keysym).unwrap_or(scancode);
        self.cmd_tx
            .send(VncCmd::Key { keysym, pressed })
            .await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn send_clipboard(&self, text: String) -> Result<(), TransportError> {
        self.cmd_tx
            .send(VncCmd::Clipboard(text))
            .await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn set_vnc_read_only(&self, next:bool)->Result<(),TransportError>{
        // Preserve FIFO ordering with key releases and mouse-up on entry.
        self.cmd_tx.send(VncCmd::SetReadOnly(next)).await
            .map_err(|_|TransportError::Io("VNC session closed".into()))?;
        self.view_only.store(next,Ordering::Release);
        Ok(())
    }

    async fn set_vnc_encoding(&self, encoding: VncEncoding) -> Result<(), TransportError> {
        self.cmd_tx.send(VncCmd::Encoding(encoding)).await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn request_refresh(&self)->Result<(),TransportError>{
        self.cmd_tx.send(VncCmd::Refresh).await.map_err(|_|TransportError::Io("VNC session closed".into()))
    }

    async fn set_paused(&self, paused: bool) -> Result<(), TransportError> {
        self.cmd_tx
            .send(VncCmd::SetPaused(paused))
            .await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn send_xvp_action(&self, action: u8) -> Result<(), TransportError> {
        let Some(act) = VncXvpAction::from_code(action) else {
            return Err(TransportError::Protocol(format!("Unknown VNC XVP action code: {action}")));
        };
        self.cmd_tx
            .send(VncCmd::Xvp(act))
            .await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn request_resize(&self, width: u32, height: u32) -> Result<(), TransportError> {
        let extended = self.resize_screen.lock().is_some();
        if !vnc_tight::set_desktop_size_allowed(width, height, self.view_only.load(Ordering::Acquire), extended) {
            return Err(TransportError::Unsupported("VNC SetDesktopSize is unavailable".into()));
        }
        let (screen_id, flags) = (*self.resize_screen.lock()).ok_or_else(||TransportError::Unsupported("VNC server has not advertised desktop resizing".into()))?;
        self.cmd_tx.send(VncCmd::Resize {width:width as u16,height:height as u16,screen_id,flags}).await
            .map_err(|_| TransportError::Io("VNC session closed".into()))
    }

    async fn close(&self) -> Result<(), TransportError> {
        if !self.closed.swap(true, Ordering::SeqCst) {
            self.cancel.cancel();
            let _ = self
                .events_tx
                .try_send(RemoteDesktopEvent::Status(SessionStatus::Disconnected));
        }
        Ok(())
    }
}

impl Drop for VncSession {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}


/// Build the RFB `SetEncodings` list advertising RFC 6143 Tight (`+7`), CopyRect (`1`),
/// Raw (`0`), DesktopSize (`-223`), ExtendedDesktopSize (`-308`), LastRect (`-224`),
/// and Tight JPEG quality (`-32..-23`) / zlib compression (`-256..-247`) pseudo-encodings.
pub fn build_vnc_set_encodings(
    quality_level: Option<u8>,
    compression_level: Option<u8>,
) -> Vec<i32> {
    // resolveRemoteDesktopConnectionSpec normalizes absent fields to 6 and 2
    // before sending them to the Electron bridge.
    tight_encodings(Some(quality_level.unwrap_or(6)), compression_level.unwrap_or(2))
}

fn tight_encodings(jpeg: Option<u8>, compression: u8) -> Vec<i32> {
    let mut list = vec![
        -308,
        7,
        vnc_encodings::ENCODING_ZRLE,
        1,
        vnc_encodings::ENCODING_HEXTILE,
        vnc_encodings::ENCODING_ZLIB,
        0,
        -223,
        -224,
        vnc_encodings::PSEUDO_QEMU_EXTENDED_KEY,
        vnc_cursor::RICH,
        vnc_cursor::X_CURSOR,
        vnc_cursor::VMWARE,
        -312,
        PSEUDO_CONTINUOUS_UPDATES,
    ];
    if let Some(quality) = jpeg {
        list.push(-32 + i32::from(quality.min(9)));
    }
    list.push(-256 + i32::from(compression.min(9)));
    list
}

pub const PSEUDO_CONTINUOUS_UPDATES: i32 = -313;

pub(super) fn encode_enable_continuous_updates(
    enable: bool,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
) -> [u8; 10] {
    let mut pkt = [0u8; 10];
    pkt[0] = 150;
    pkt[1] = u8::from(enable);
    pkt[2..4].copy_from_slice(&x.to_be_bytes());
    pkt[4..6].copy_from_slice(&y.to_be_bytes());
    pkt[6..8].copy_from_slice(&w.to_be_bytes());
    pkt[8..10].copy_from_slice(&h.to_be_bytes());
    pkt
}

pub fn build_vnc_set_encodings_packet(
    quality_level: Option<u8>,
    compression_level: Option<u8>,
) -> Vec<u8> {
    encoding_packet(build_vnc_set_encodings(quality_level, compression_level))
}

fn encoding_packet(encodings: Vec<i32>) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(4 + encodings.len() * 4);
    pkt.push(2u8); // SetEncodings
    pkt.push(0u8); // padding
    pkt.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for enc in encodings {
        pkt.extend_from_slice(&enc.to_be_bytes());
    }
    pkt
}
