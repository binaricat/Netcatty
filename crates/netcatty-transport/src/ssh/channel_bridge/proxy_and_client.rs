use super::*;

#[derive(Clone)]
pub(super) struct PendingPty {
    pub(super) term: String,
    pub(super) col_width: u32,
    pub(super) row_height: u32,
    pub(super) pix_width: u32,
    pub(super) pix_height: u32,
    pub(super) modes: Vec<(Pty, u32)>,
}

pub(super) enum ClientToRemoteMsg {
    Data(Bytes),
    WindowChange {
        col_width: u32,
        row_height: u32,
        pix_width: u32,
        pix_height: u32,
    },
    Signal(Sig),
    Eof,
    Close,
}

pub(super) struct BridgedChannelEntry {
    pub(super) _local_channel: Option<Channel<server::Msg>>,
    pub(super) tx: Option<mpsc::Sender<ClientToRemoteMsg>>,
    pub(super) pending_envs: Vec<(String, String)>,
    pub(super) pending_pty: Option<PendingPty>,
}

pub(super) struct BridgeServerHandler {
    pub(super) remote: Arc<SshClientConnection>,
    pub(super) _lease: Option<SshChannelLease>,
    pub(super) channels: HashMap<ChannelId, BridgedChannelEntry>,
    pub(super) reverse_forwards: HashMap<(String, u32), (String, u32)>,
    pub(super) cancel: CancellationToken,
    pub(super) closed: AtomicBool,
}

impl BridgeServerHandler {
    pub(super) fn new(remote: Arc<SshClientConnection>, lease: Option<SshChannelLease>) -> Self {
        Self {
            remote,
            _lease: lease,
            channels: HashMap::new(),
            reverse_forwards: HashMap::new(),
            cancel: CancellationToken::new(),
            closed: AtomicBool::new(false),
        }
    }

    pub(super) async fn start_remote_session_channel(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
        kind: RemoteSessionKind,
    ) -> Result<(), russh::Error> {
        let remote_res = self
            .remote
            .open_session_channel_bounded(BoundedChannelOpenOptions::session())
            .await;
        let Ok(remote_ch) = remote_res else {
            let _ = session.channel_failure(channel);
            return Ok(());
        };

        let (envs, pty) = match self.channels.get_mut(&channel) {
            Some(entry) => (
                std::mem::take(&mut entry.pending_envs),
                entry.pending_pty.take(),
            ),
            None => {
                let _ = session.channel_failure(channel);
                return Ok(());
            }
        };

        for (name, val) in envs {
            let _ = remote_ch.set_env(false, name, val).await;
        }
        if let Some(pty) = pty {
            let _ = remote_ch
                .request_pty(
                    false,
                    &pty.term,
                    pty.col_width,
                    pty.row_height,
                    pty.pix_width,
                    pty.pix_height,
                    &pty.modes,
                )
                .await;
        }

        let start_ok = match kind {
            RemoteSessionKind::Exec(cmd) => remote_ch.exec(true, cmd).await.is_ok(),
            RemoteSessionKind::Shell => remote_ch.request_shell(true).await.is_ok(),
            RemoteSessionKind::Subsystem(name) => {
                remote_ch.request_subsystem(true, name).await.is_ok()
            }
        };
        if !start_ok {
            let _ = remote_ch.close().await;
            let _ = session.channel_failure(channel);
            return Ok(());
        }

        let (cmd_tx, cmd_rx) = mpsc::channel::<ClientToRemoteMsg>(256);
        if let Some(entry) = self.channels.get_mut(&channel) {
            entry.tx = Some(cmd_tx);
        }
        let local_handle = session.handle();
        let _ = session.channel_success(channel);
        spawn_channel_pump(remote_ch, local_handle, channel, cmd_rx, self.cancel.clone());
        Ok(())
    }
}

impl Drop for BridgeServerHandler {
    fn drop(&mut self) {
        self.cancel.cancel();
        if !self.closed.swap(true, Ordering::SeqCst) {
            for ((addr, port), _) in self.reverse_forwards.drain() {
                self.remote.set_forwarded_tcpip_handler(&addr, port, None);
                let remote = Arc::clone(&self.remote);
                if let Ok(rt) = tokio::runtime::Handle::try_current() {
                    rt.spawn(async move {
                        let _ = remote.handle().cancel_tcpip_forward(addr, port).await;
                    });
                }
            }
        }
    }
}

pub(super) enum RemoteSessionKind {
    Exec(Vec<u8>),
    Shell,
    Subsystem(String),
}

pub(super) async fn send_chunked_server_data(
    handle: &server::Handle,
    channel: ChannelId,
    ext: Option<u32>,
    data: Bytes,
) -> Result<(), ()> {
    const CHUNK_SIZE: usize = 16 * 1024;
    if data.is_empty() {
        return Ok(());
    }
    let mut offset = 0usize;
    while offset < data.len() {
        let end = (offset + CHUNK_SIZE).min(data.len());
        let chunk = data.slice(offset..end);
        let res = match ext {
            None => handle.data(channel, chunk).await.map_err(|_| ()),
            Some(code) => handle.extended_data(channel, code, chunk).await.map_err(|_| ()),
        };
        res?;
        offset = end;
    }
    Ok(())
}

pub(super) fn spawn_channel_pump(
    remote_ch: Channel<russh::client::Msg>,
    local_handle: server::Handle,
    local_id: ChannelId,
    mut cmd_rx: mpsc::Receiver<ClientToRemoteMsg>,
    cancel: CancellationToken,
) {
    let (mut remote_read, remote_write) = remote_ch.split();

    let cancel_in = cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = cancel_in.cancelled() => break,
                msg = cmd_rx.recv() => {
                    match msg {
                        Some(ClientToRemoteMsg::Data(bytes)) => {
                            if remote_write.data_bytes(bytes).await.is_err() {
                                break;
                            }
                        }
                        Some(ClientToRemoteMsg::WindowChange { col_width, row_height, pix_width, pix_height }) => {
                            let _ = remote_write.window_change(col_width, row_height, pix_width, pix_height).await;
                        }
                        Some(ClientToRemoteMsg::Signal(sig)) => {
                            let _ = remote_write.signal(sig).await;
                        }
                        Some(ClientToRemoteMsg::Eof) => {
                            let _ = remote_write.eof().await;
                        }
                        Some(ClientToRemoteMsg::Close) | None => {
                            let _ = remote_write.close().await;
                            break;
                        }
                    }
                }
            }
        }
    });

    tokio::spawn(async move {
        let mut eof_sent = false;
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let _ = local_handle.close(local_id).await;
                    break;
                }
                msg = remote_read.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) => {
                            if send_chunked_server_data(&local_handle, local_id, None, data).await.is_err() {
                                break;
                            }
                        }
                        Some(ChannelMsg::ExtendedData { data, ext }) => {
                            if send_chunked_server_data(&local_handle, local_id, Some(ext), data).await.is_err() {
                                break;
                            }
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => {
                            let _ = local_handle.exit_status_request(local_id, exit_status).await;
                        }
                        Some(ChannelMsg::ExitSignal { signal_name, core_dumped, error_message, lang_tag }) => {
                            let _ = local_handle.exit_signal_request(local_id, signal_name, core_dumped, error_message, lang_tag).await;
                        }
                        Some(ChannelMsg::Eof) => {
                            if !eof_sent {
                                eof_sent = true;
                                let _ = local_handle.eof(local_id).await;
                            }
                        }
                        Some(ChannelMsg::Close) | None => {
                            if !eof_sent {
                                let _ = local_handle.eof(local_id).await;
                            }
                            let _ = local_handle.close(local_id).await;
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
    });
}

impl server::Handler for BridgeServerHandler {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn auth_password(
        &mut self,
        _user: &str,
        _password: &str,
    ) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        _user: &str,
        _key: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let id = channel.id();
        reply.accept().await;
        self.channels.insert(
            id,
            BridgedChannelEntry {
                _local_channel: Some(channel),
                tx: None,
                pending_envs: Vec::new(),
                pending_pty: None,
            },
        );
        Ok(())
    }

    async fn env_request(
        &mut self,
        channel: ChannelId,
        variable_name: &str,
        variable_value: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(entry) = self.channels.get_mut(&channel) {
            entry
                .pending_envs
                .push((variable_name.to_string(), variable_value.to_string()));
            let _ = session.channel_success(channel);
        } else {
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        col_width: u32,
        row_height: u32,
        pix_width: u32,
        pix_height: u32,
        modes: &[(Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(entry) = self.channels.get_mut(&channel) {
            entry.pending_pty = Some(PendingPty {
                term: term.to_string(),
                col_width,
                row_height,
                pix_width,
                pix_height,
                modes: modes.to_vec(),
            });
            let _ = session.channel_success(channel);
        } else {
            let _ = session.channel_failure(channel);
        }
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.start_remote_session_channel(
            channel,
            session,
            RemoteSessionKind::Exec(data.to_vec()),
        )
        .await
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.start_remote_session_channel(channel, session, RemoteSessionKind::Shell)
            .await
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.start_remote_session_channel(
            channel,
            session,
            RemoteSessionKind::Subsystem(name.to_string()),
        )
        .await
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        originator_address: &str,
        originator_port: u32,
        reply: ChannelOpenHandle,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let remote_ch = match self
            .remote
            .open_direct_tcpip_bounded(
                host_to_connect,
                port_to_connect as u16,
                originator_address,
                originator_port as u16,
                BoundedChannelOpenOptions::forward_out(),
            )
            .await
        {
            Ok(ch) => ch,
            Err(_) => {
                reply.reject(ChannelOpenFailure::ConnectFailed).await;
                return Ok(());
            }
        };

        let id = channel.id();
        let local_handle = session.handle();
        reply.accept().await;
        let (cmd_tx, cmd_rx) = mpsc::channel::<ClientToRemoteMsg>(256);
        self.channels.insert(
            id,
            BridgedChannelEntry {
                _local_channel: Some(channel),
                tx: Some(cmd_tx),
                pending_envs: Vec::new(),
                pending_pty: None,
            },
        );
        spawn_channel_pump(remote_ch, local_handle, id, cmd_rx, self.cancel.clone());
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        address: &str,
        port: &mut u32,
        session: &mut server::Session,
    ) -> Result<bool, Self::Error> {
        let req_addr = if address.is_empty() {
            "127.0.0.1"
        } else {
            address
        };
        let Ok(bound_port) = self
            .remote
            .open_forward_in_bounded(
                req_addr,
                *port,
                BoundedChannelOpenOptions::forward_in(),
            )
            .await
        else {
            return Ok(false);
        };
        if *port == 0 {
            *port = bound_port;
        }
        let srv_handle = session.handle();
        let bind_addr = req_addr.to_string();
        let bind_port = if bound_port > 0 { bound_port } else { *port };
        let orig_addr = address.to_string();
        let orig_port = *port;
        let cancel = self.cancel.clone();
        self.remote.set_forwarded_tcpip_handler(
            &bind_addr,
            bind_port,
            Some(Arc::new(move |remote_ch, _conn_addr, _conn_port, src_addr, src_port| {
                let srv = srv_handle.clone();
                let conn_addr = orig_addr.clone();
                let cancel_f = cancel.clone();
                tokio::spawn(async move {
                    if let Ok(local_ch) = srv
                        .channel_open_forwarded_tcpip(
                            conn_addr,
                            orig_port,
                            src_addr,
                            src_port,
                        )
                        .await
                    {
                        let local_id = local_ch.id();
                        let (mut l_read, _l_write) = local_ch.split();
                        let (cmd_tx, cmd_rx) = mpsc::channel::<ClientToRemoteMsg>(256);
                        let cancel_r = cancel_f.clone();
                        tokio::spawn(async move {
                            loop {
                                tokio::select! {
                                    biased;
                                    _ = cancel_r.cancelled() => break,
                                    msg = l_read.wait() => {
                                        match msg {
                                            Some(ChannelMsg::Data { data }) => {
                                                if cmd_tx.send(ClientToRemoteMsg::Data(data)).await.is_err() {
                                                    break;
                                                }
                                            }
                                            Some(ChannelMsg::Eof) => {
                                                let _ = cmd_tx.send(ClientToRemoteMsg::Eof).await;
                                            }
                                            Some(ChannelMsg::Close) | None => {
                                                let _ = cmd_tx.send(ClientToRemoteMsg::Close).await;
                                                break;
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        });
                        spawn_channel_pump(remote_ch, srv, local_id, cmd_rx, cancel_f);
                    } else {
                        let _ = remote_ch.close().await;
                    }
                });
            })),
        );
        self.reverse_forwards
            .insert((address.to_string(), *port), (bind_addr, bind_port));
        Ok(true)
    }

    async fn cancel_tcpip_forward(
        &mut self,
        address: &str,
        port: u32,
        _session: &mut server::Session,
    ) -> Result<bool, Self::Error> {
        if let Some((bind_addr, bind_port)) =
            self.reverse_forwards.remove(&(address.to_string(), port))
        {
            self.remote
                .set_forwarded_tcpip_handler(&bind_addr, bind_port, None);
            let _ = self
                .remote
                .handle()
                .cancel_tcpip_forward(bind_addr, bind_port)
                .await;
            return Ok(true);
        }
        Ok(false)
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.channels.get(&channel).and_then(|c| c.tx.as_ref()) {
            let _ = tx.send(ClientToRemoteMsg::Data(Bytes::copy_from_slice(data))).await;
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        col_width: u32,
        row_height: u32,
        pix_width: u32,
        pix_height: u32,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.channels.get(&channel).and_then(|c| c.tx.as_ref()) {
            let _ = tx
                .send(ClientToRemoteMsg::WindowChange {
                    col_width,
                    row_height,
                    pix_width,
                    pix_height,
                })
                .await;
        }
        Ok(())
    }

    async fn signal(
        &mut self,
        channel: ChannelId,
        signal: Sig,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.channels.get(&channel).and_then(|c| c.tx.as_ref()) {
            let _ = tx.send(ClientToRemoteMsg::Signal(signal)).await;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.channels.get(&channel).and_then(|c| c.tx.as_ref()) {
            let _ = tx.send(ClientToRemoteMsg::Eof).await;
        }
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(mut entry) = self.channels.remove(&channel) {
            if let Some(tx) = entry.tx.take() {
                let _ = tx.send(ClientToRemoteMsg::Close).await;
            }
        }
        Ok(())
    }
}

/// CLI entrypoint for OpenSSH `ProxyCommand`:
/// `<exe> --ssh-bridge-proxy <bridgeHost> [discoveryFilePath]`
pub fn try_run_ssh_bridge_proxy() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    run_ssh_bridge_proxy_args(&args)
}

pub fn run_ssh_bridge_proxy_args(args: &[OsString]) -> Option<i32> {
    let start_idx = if args.get(1).and_then(|a| a.to_str()) == Some("--ssh-bridge-proxy") {
        2
    } else if args
        .first()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("netcatty-ssh-proxy"))
    {
        1
    } else {
        return None;
    };

    let target_host = args
        .get(start_idx)
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !is_valid_bridge_hostname(&target_host) {
        eprintln!(
            "[netcatty-ssh-proxy] Invalid Netcatty bridge host \"{target_host}\". Expected \"<alias>.netcatty\"."
        );
        return Some(1);
    }

    let explicit_discovery = if args.len() > start_idx + 1 {
        let joined: Vec<String> = args[start_idx + 1..]
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let candidate = joined.join(" ").trim().to_string();
        (!candidate.is_empty()).then_some(PathBuf::from(candidate))
    } else {
        None
    };

    let discovery_path = explicit_discovery
        .unwrap_or_else(|| get_ssh_bridge_discovery_file_path(&BridgePathOptions::default()));
    let raw = match std::fs::read_to_string(&discovery_path) {
        Ok(r) => r,
        Err(err) => {
            eprintln!(
                "[netcatty-ssh-proxy] Netcatty SSH bridge is not running ({}): {err}",
                discovery_path.display()
            );
            return Some(1);
        }
    };
    let discovery: BridgeDiscoveryFile = match serde_json::from_str(&raw) {
        Ok(d) => d,
        Err(err) => {
            eprintln!("[netcatty-ssh-proxy] Invalid SSH bridge discovery file: {err}");
            return Some(1);
        }
    };
    if discovery.endpoint.is_empty() || discovery.token.is_empty() {
        eprintln!("[netcatty-ssh-proxy] Netcatty SSH bridge discovery file is incomplete.");
        return Some(1);
    }

    match run_proxy_io(&discovery.endpoint, &discovery.token, &target_host) {
        Ok(()) => Some(0),
        Err(err) => {
            eprintln!("[netcatty-ssh-proxy] {err}");
            Some(1)
        }
    }
}

pub(super) fn run_proxy_io(endpoint: &str, token: &str, target_host: &str) -> Result<(), String> {
    if let Some(addr) = endpoint.strip_prefix("tcp://") {
        let stream = std::net::TcpStream::connect(addr)
            .map_err(|e| format!("Failed to connect to Netcatty SSH bridge: {e}"))?;
        let _ = stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
        run_proxy_over_std_stream(stream, token, target_host)
    } else {
        #[cfg(unix)]
        {
            let stream = std::os::unix::net::UnixStream::connect(endpoint)
                .map_err(|e| format!("Failed to connect to Netcatty SSH bridge: {e}"))?;
            let _ = stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT));
            run_proxy_over_std_stream(stream, token, target_host)
        }
        #[cfg(not(unix))]
        {
            Err("Unix socket endpoint unsupported on this platform".into())
        }
    }
}

trait ReadWriteClone: std::io::Read + std::io::Write + Send + 'static {
    fn try_clone_split(&self) -> std::io::Result<Box<dyn std::io::Write + Send>>;
    fn clear_timeout(&self);
}

impl ReadWriteClone for std::net::TcpStream {
    fn try_clone_split(&self) -> std::io::Result<Box<dyn std::io::Write + Send>> {
        Ok(Box::new(self.try_clone()?))
    }
    fn clear_timeout(&self) {
        let _ = self.set_read_timeout(None);
    }
}

#[cfg(unix)]
impl ReadWriteClone for std::os::unix::net::UnixStream {
    fn try_clone_split(&self) -> std::io::Result<Box<dyn std::io::Write + Send>> {
        Ok(Box::new(self.try_clone()?))
    }
    fn clear_timeout(&self) {
        let _ = self.set_read_timeout(None);
    }
}

pub(super) fn run_proxy_over_std_stream<S: ReadWriteClone>(
    mut stream: S,
    token: &str,
    target_host: &str,
) -> Result<(), String> {
    let mut handshake = serde_json::to_vec(&ProxyHandshakeRequest {
        token: token.to_string(),
        host: target_host.to_string(),
    })
    .map_err(|e| e.to_string())?;
    handshake.push(b'\n');
    stream
        .write_all(&handshake)
        .map_err(|e| format!("Failed writing bridge handshake: {e}"))?;
    stream
        .flush()
        .map_err(|e| format!("Failed flushing bridge handshake: {e}"))?;

    let mut reply_buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    loop {
        if reply_buf.len() > MAX_HANDSHAKE_BYTES {
            return Err("Handshake response exceeded maximum length".into());
        }
        let n = stream
            .read(&mut byte)
            .map_err(|e| format!("Timed out or failed reading bridge handshake: {e}"))?;
        if n == 0 {
            return Err("SSH bridge closed during handshake".into());
        }
        if byte[0] == b'\n' {
            break;
        }
        reply_buf.push(byte[0]);
    }
    stream.clear_timeout();

    let reply: ProxyHandshakeReply = serde_json::from_slice(&reply_buf)
        .map_err(|e| format!("Invalid bridge handshake response: {e}"))?;
    if !reply.ok {
        return Err(reply
            .error
            .unwrap_or_else(|| "Netcatty SSH bridge rejected connection".into()));
    }

    let mut writer = stream.try_clone_split().map_err(|e| e.to_string())?;
    let stdin_pump = std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = [0u8; 16 * 1024];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if writer.write_all(&buf[..n]).is_err() || writer.flush().is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut stdout = std::io::stdout().lock();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stdout.write_all(&buf[..n]).is_err() || stdout.flush().is_err() {
                    break;
                }
            }
        }
    }
    drop(stdin_pump);
    Ok(())
}

