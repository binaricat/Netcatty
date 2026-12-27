use super::*;

pub const SSH_BRIDGE_DIR_NAME: &str = "ssh-bridge";
pub const SSH_BRIDGE_DISCOVERY_ENV_VAR: &str = "NETCATTY_SSH_BRIDGE_DISCOVERY_FILE";
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;
pub const LOOPBACK_TCP_AUTO_ENDPOINT: &str = "tcp://127.0.0.1:0";
pub(super) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
pub(super) const MAX_HANDSHAKE_BYTES: usize = 4096;

#[derive(Debug, Clone, Default)]
pub struct BridgePathOptions {
    pub user_data_dir: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct BridgeHostKeyInfo {
    pub private_key: ssh_key::PrivateKey,
    pub public_key_openssh: String,
    pub key_path: PathBuf,
    pub known_hosts_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeStatus {
    pub running: bool,
    pub endpoint: Option<String>,
    pub discovery_path: PathBuf,
    pub known_hosts_path: PathBuf,
    pub registered_targets: usize,
}

#[derive(Clone)]
pub struct BridgeTargetRequest {
    pub bridge_host: String,
    pub connection: Arc<SshClientConnection>,
    pub host_id: Option<String>,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub user_data_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeTargetRegistration {
    pub status: BridgeStatus,
    pub bridge_host: String,
    pub connected: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BridgeDiscoveryFile {
    pub(super) version: u32,
    pub(super) pid: u32,
    pub(super) endpoint: String,
    pub(super) token: String,
    pub(super) known_hosts_path: String,
    pub(super) started_at: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ProxyHandshakeRequest {
    pub(super) token: String,
    pub(super) host: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ProxyHandshakeReply {
    pub(super) ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) error: Option<String>,
}

pub fn is_valid_bridge_hostname(host: &str) -> bool {
    let Some(prefix) = host.strip_suffix(".netcatty") else {
        return false;
    };
    if prefix.is_empty() || prefix.len() > 63 {
        return false;
    }
    let bytes = prefix.as_bytes();
    let is_alnum = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if !is_alnum(bytes[0]) || !is_alnum(bytes[bytes.len() - 1]) {
        return false;
    }
    bytes.iter().all(|&b| is_alnum(b) || b == b'-')
}

pub(super) fn fnv1a_hex(input: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for b in input.bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

/// Derive a deterministic per-endpoint canonical `*.netcatty` alias when a live
/// resolved endpoint differs from the requested saved profile (`sshChannelBridge.cjs:73-87`).
pub fn build_canonical_bridge_hostname(
    requested_bridge_host: &str,
    host_id: Option<&str>,
    hostname: &str,
    username: &str,
    port: u16,
) -> String {
    let clean_host = hostname.trim().to_ascii_lowercase();
    if clean_host.is_empty() {
        return requested_bridge_host.to_string();
    }
    let clean_user = username.trim();
    let effective_port = if port == 0 { 22 } else { port };
    let endpoint_key = format!("{clean_user}@{clean_host}:{effective_port}");
    let stable_key = match host_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => format!("host:{id}|{endpoint_key}"),
        None => endpoint_key,
    };

    let without_domain = requested_bridge_host
        .strip_suffix(".netcatty")
        .unwrap_or(requested_bridge_host);
    let trimmed_suffix = if without_domain.len() > 9
        && without_domain.as_bytes()[without_domain.len() - 9] == b'-'
        && without_domain[without_domain.len() - 8..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        &without_domain[..without_domain.len() - 9]
    } else {
        without_domain
    };
    let mut slug: String = trimmed_suffix.chars().take(32).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug = "host".to_string();
    }
    let candidate = format!("{slug}-{}.netcatty", fnv1a_hex(&stable_key));
    if is_valid_bridge_hostname(&candidate) {
        candidate
    } else {
        requested_bridge_host.to_string()
    }
}

pub(super) fn timing_safe_str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(super) fn default_user_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(crate::local_pty::default_netcatty_temp_dir)
        .join("netcatty-gpui")
}

pub fn get_ssh_bridge_state_dir(options: &BridgePathOptions) -> PathBuf {
    if let Ok(explicit) = std::env::var(SSH_BRIDGE_DISCOVERY_ENV_VAR) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            if let Some(parent) = Path::new(trimmed).parent() {
                return parent.to_path_buf();
            }
        }
    }
    if let Some(ref state) = options.state_dir {
        return state.clone();
    }
    let base = options
        .user_data_dir
        .clone()
        .unwrap_or_else(default_user_data_dir);
    base.join(SSH_BRIDGE_DIR_NAME)
}

pub fn get_ssh_bridge_discovery_file_path(options: &BridgePathOptions) -> PathBuf {
    if let Ok(explicit) = std::env::var(SSH_BRIDGE_DISCOVERY_ENV_VAR) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    get_ssh_bridge_state_dir(options).join("discovery.json")
}

pub fn get_ssh_bridge_host_key_path(options: &BridgePathOptions) -> PathBuf {
    get_ssh_bridge_state_dir(options).join("host_ed25519_key")
}

pub fn get_ssh_bridge_known_hosts_path(options: &BridgePathOptions) -> PathBuf {
    get_ssh_bridge_state_dir(options).join("known_hosts")
}

pub fn get_ssh_bridge_socket_path(options: &BridgePathOptions, nonce: &str) -> String {
    if cfg!(windows) {
        return LOOPBACK_TCP_AUTO_ENDPOINT.to_string();
    }
    let state_dir = get_ssh_bridge_state_dir(options);
    let short_nonce: String = nonce.chars().take(6).collect();
    let candidate = state_dir.join(format!("b-{}-{short_nonce}.sock", std::process::id()));
    if candidate.to_string_lossy().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return candidate.to_string_lossy().into_owned();
    }
    let managed = crate::local_pty::netcatty_temp_dir().join(format!("nc-{short_nonce}.sock"));
    if managed.to_string_lossy().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return managed.to_string_lossy().into_owned();
    }
    LOOPBACK_TCP_AUTO_ENDPOINT.to_string()
}

pub fn get_ssh_proxy_launcher_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("netcatty"))
}

pub(super) fn ensure_private_dir(dir: &Path) -> Result<(), TransportError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    Ok(())
}

pub(super) fn write_private_file(path: &Path, content: &[u8]) -> Result<(), TransportError> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o600))?;
    }
    tmp.write_all(content)?;
    tmp.flush()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub(super) fn random_hex_token_32() -> String {
    let mut hasher = Sha256::new();
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    hasher.update(uuid::Uuid::new_v4().as_bytes());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    hasher.update(now.to_le_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Load or create the per-installation Ed25519 bridge host key + `known_hosts` file
/// (`sshChannelBridge.cjs:130-184`).
pub fn ensure_host_key_and_known_hosts(
    options: &BridgePathOptions,
) -> Result<BridgeHostKeyInfo, TransportError> {
    let state_dir = get_ssh_bridge_state_dir(options);
    ensure_private_dir(&state_dir)?;
    let key_path = get_ssh_bridge_host_key_path(options);
    let known_hosts_path = get_ssh_bridge_known_hosts_path(options);

    let private_key = match std::fs::read_to_string(&key_path) {
        Ok(raw) => match ssh_key::PrivateKey::from_openssh(&raw) {
            Ok(key) => key,
            Err(_) => generate_and_persist_host_key(&key_path)?,
        },
        Err(_) => generate_and_persist_host_key(&key_path)?,
    };

    let public_key_openssh = private_key
        .public_key()
        .to_openssh()
        .map_err(|e| TransportError::Protocol(format!("Failed to format bridge public key: {e}")))?;
    let expected_kh = format!("*.netcatty {public_key_openssh}\n");
    let existing_kh = std::fs::read_to_string(&known_hosts_path).unwrap_or_default();
    if existing_kh != expected_kh {
        write_private_file(&known_hosts_path, expected_kh.as_bytes())?;
    }

    Ok(BridgeHostKeyInfo {
        private_key,
        public_key_openssh,
        key_path,
        known_hosts_path,
    })
}

pub(super) fn generate_and_persist_host_key(key_path: &Path) -> Result<ssh_key::PrivateKey, TransportError> {
    let u1 = uuid::Uuid::new_v4();
    let u2 = uuid::Uuid::new_v4();
    let mut seed = [0u8; 32];
    seed[..16].copy_from_slice(u1.as_bytes());
    seed[16..].copy_from_slice(u2.as_bytes());
    let keypair = Ed25519Keypair::from_seed(&seed);
    let private_key: ssh_key::PrivateKey = keypair.into();
    let pem = private_key
        .to_openssh(LineEnding::LF)
        .map_err(|e| TransportError::Protocol(format!("Failed to encode bridge Ed25519 key: {e}")))?;
    write_private_file(key_path, pem.as_bytes())?;
    Ok(private_key)
}

#[derive(Clone)]
#[allow(dead_code)]
pub(super) struct RegisteredTarget {
    pub(super) bridge_host: String,
    pub(super) connection: Arc<SshClientConnection>,
    pub(super) host_id: Option<String>,
    pub(super) hostname: String,
    pub(super) port: u16,
    pub(super) username: String,
}

#[derive(Default)]
pub(super) struct BridgeRuntimeState {
    pub(super) started: bool,
    pub(super) endpoint: Option<String>,
    pub(super) token: Option<String>,
    pub(super) discovery_path: Option<PathBuf>,
    pub(super) host_key_info: Option<BridgeHostKeyInfo>,
    pub(super) accept_task: Option<tokio::task::JoinHandle<()>>,
    pub(super) cancel: Option<CancellationToken>,
}

/// Process-local SSH channel multiplexer bridge serving local `ProxyCommand` clients
/// over an authenticated IPC socket (`sshChannelBridge.cjs`).
pub struct SshChannelBridge {
    pub(super) path_options: RwLock<BridgePathOptions>,
    pub(super) targets: RwLock<HashMap<String, RegisteredTarget>>,
    pub(super) state: Mutex<BridgeRuntimeState>,
    pub(super) start_lock: AsyncMutex<()>,
}

pub(super) static GLOBAL_SSH_BRIDGE: OnceLock<Arc<SshChannelBridge>> = OnceLock::new();

pub fn global_ssh_channel_bridge() -> &'static Arc<SshChannelBridge> {
    GLOBAL_SSH_BRIDGE.get_or_init(|| Arc::new(SshChannelBridge::new(BridgePathOptions::default())))
}

/// Stop the global SSH channel bridge during app quit if it was ever initialized.
pub async fn stop_global_ssh_channel_bridge_if_initialized() {
    if let Some(bridge) = GLOBAL_SSH_BRIDGE.get() {
        bridge.stop().await;
    }
}

impl SshChannelBridge {
    pub fn new(options: BridgePathOptions) -> Self {
        Self {
            path_options: RwLock::new(options),
            targets: RwLock::new(HashMap::new()),
            state: Mutex::new(BridgeRuntimeState::default()),
            start_lock: AsyncMutex::new(()),
        }
    }

    pub fn set_path_options(&self, options: BridgePathOptions) {
        *self.path_options.write() = options;
    }

    pub fn status(&self) -> BridgeStatus {
        let path_opts = self.path_options.read().clone();
        let state = self.state.lock();
        BridgeStatus {
            running: state.started,
            endpoint: state.endpoint.clone(),
            discovery_path: state
                .discovery_path
                .clone()
                .unwrap_or_else(|| get_ssh_bridge_discovery_file_path(&path_opts)),
            known_hosts_path: state
                .host_key_info
                .as_ref()
                .map(|k| k.known_hosts_path.clone())
                .unwrap_or_else(|| get_ssh_bridge_known_hosts_path(&path_opts)),
            registered_targets: self.targets.read().len(),
        }
    }

    pub async fn ensure_started(self: &Arc<Self>) -> Result<BridgeStatus, TransportError> {
        {
            let state = self.state.lock();
            if state.started {
                drop(state);
                return Ok(self.status());
            }
        }
        let _guard = self.start_lock.lock().await;
        {
            let state = self.state.lock();
            if state.started {
                drop(state);
                return Ok(self.status());
            }
        }

        let path_opts = self.path_options.read().clone();
        let host_key_info = ensure_host_key_and_known_hosts(&path_opts)?;
        let token = random_hex_token_32();
        let nonce: String = uuid::Uuid::new_v4().simple().to_string().chars().take(12).collect();
        let candidate_endpoint = get_ssh_bridge_socket_path(&path_opts, &nonce);
        let discovery_path = get_ssh_bridge_discovery_file_path(&path_opts);

        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-NetcattyBridge_1.0"));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg.keys.push(host_key_info.private_key.clone());
        let srv_cfg = Arc::new(srv_cfg);

        let cancel = CancellationToken::new();
        let bridge_weak = Arc::downgrade(self);

        let (actual_endpoint, accept_task) =
            bind_and_spawn_listener(&candidate_endpoint, srv_cfg, bridge_weak, cancel.clone())
                .await?;

        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let discovery = BridgeDiscoveryFile {
            version: 1,
            pid: std::process::id(),
            endpoint: actual_endpoint.clone(),
            token: token.clone(),
            known_hosts_path: host_key_info.known_hosts_path.to_string_lossy().into_owned(),
            started_at,
        };
        let encoded = serde_json::to_vec_pretty(&discovery)
            .map_err(|e| TransportError::Io(e.to_string()))?;
        write_private_file(&discovery_path, &encoded)?;

        {
            let mut state = self.state.lock();
            state.started = true;
            state.endpoint = Some(actual_endpoint);
            state.token = Some(token);
            state.discovery_path = Some(discovery_path);
            state.host_key_info = Some(host_key_info);
            state.accept_task = Some(accept_task);
            state.cancel = Some(cancel);
        }

        Ok(self.status())
    }

    pub async fn register_target(
        self: &Arc<Self>,
        req: BridgeTargetRequest,
    ) -> Result<BridgeTargetRegistration, TransportError> {
        if let Some(ref ud) = req.user_data_dir {
            let mut opts = self.path_options.write();
            if opts.user_data_dir.is_none() {
                opts.user_data_dir = Some(ud.clone());
            }
        }
        let requested_host = req.bridge_host.trim().to_ascii_lowercase();
        if !is_valid_bridge_hostname(&requested_host) {
            return Err(TransportError::Protocol(format!(
                "Invalid SSH bridge hostname: {requested_host}"
            )));
        }
        if req.connection.is_disconnected() {
            return Err(TransportError::Io(
                "No active SSH connection is available for this host.".into(),
            ));
        }

        let status = self.ensure_started().await?;
        let (peer_host, peer_port, peer_user) = req.connection.peer_endpoint();
        let effective_hostname = if !peer_host.is_empty() {
            peer_host.to_string()
        } else {
            req.hostname.clone()
        };
        let effective_port = if peer_port > 0 {
            peer_port
        } else if req.port > 0 {
            req.port
        } else {
            22
        };
        let effective_user = if !peer_user.is_empty() {
            peer_user.to_string()
        } else {
            req.username.clone()
        };

        let differs = effective_hostname.to_ascii_lowercase() != req.hostname.trim().to_ascii_lowercase()
            || effective_port != (if req.port == 0 { 22 } else { req.port })
            || (!effective_user.is_empty() && effective_user != req.username.trim());
        let effective_bridge_host = if differs {
            build_canonical_bridge_hostname(
                &requested_host,
                req.host_id.as_deref(),
                &effective_hostname,
                &effective_user,
                effective_port,
            )
        } else {
            requested_host
        };

        self.targets.write().insert(
            effective_bridge_host.clone(),
            RegisteredTarget {
                bridge_host: effective_bridge_host.clone(),
                connection: req.connection,
                host_id: req.host_id,
                hostname: effective_hostname,
                port: effective_port,
                username: effective_user,
            },
        );

        let mut updated_status = status;
        updated_status.registered_targets = self.targets.read().len();
        Ok(BridgeTargetRegistration {
            status: updated_status,
            bridge_host: effective_bridge_host,
            connected: true,
        })
    }

    pub fn unregister_target(&self, bridge_host: &str) {
        self.targets
            .write()
            .remove(&bridge_host.trim().to_ascii_lowercase());
    }

    pub async fn stop(&self) {
        self.targets.write().clear();
        let (endpoint, discovery_path, accept_task, cancel) = {
            let mut state = self.state.lock();
            state.started = false;
            state.token = None;
            (
                state.endpoint.take(),
                state.discovery_path.take(),
                state.accept_task.take(),
                state.cancel.take(),
            )
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        if let Some(task) = accept_task {
            task.abort();
            let _ = task.await;
        }
        if let Some(ref ep) = endpoint {
            if !ep.starts_with("tcp://") {
                let _ = std::fs::remove_file(ep);
            }
        }
        if let Some(ref dp) = discovery_path {
            if let Ok(raw) = std::fs::read_to_string(dp) {
                if let Ok(parsed) = serde_json::from_str::<BridgeDiscoveryFile>(&raw) {
                    if parsed.pid == std::process::id() {
                        let _ = std::fs::remove_file(dp);
                    }
                }
            }
        }
    }
}

pub(super) async fn bind_and_spawn_listener(
    candidate_endpoint: &str,
    srv_cfg: Arc<server::Config>,
    bridge: std::sync::Weak<SshChannelBridge>,
    cancel: CancellationToken,
) -> Result<(String, tokio::task::JoinHandle<()>), TransportError> {
    if candidate_endpoint == LOOPBACK_TCP_AUTO_ENDPOINT {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let ep = format!("tcp://127.0.0.1:{port}");
        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let Some(b) = bridge.upgrade() else { break; };
                        let cfg = Arc::clone(&srv_cfg);
                        tokio::spawn(async move {
                            handle_incoming_socket(stream, b, cfg).await;
                        });
                    }
                }
            }
        });
        return Ok((ep, handle));
    }

    #[cfg(unix)]
    {
        let sock_path = PathBuf::from(candidate_endpoint);
        if let Some(parent) = sock_path.parent() {
            ensure_private_dir(parent)?;
        }
        if sock_path.exists() {
            let _ = std::fs::remove_file(&sock_path);
        }
        let listener = tokio::net::UnixListener::bind(&sock_path)?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
        }
        let ep = sock_path.to_string_lossy().into_owned();
        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let Some(b) = bridge.upgrade() else { break; };
                        let cfg = Arc::clone(&srv_cfg);
                        tokio::spawn(async move {
                            handle_incoming_socket(stream, b, cfg).await;
                        });
                    }
                }
            }
        });
        Ok((ep, handle))
    }
    #[cfg(not(unix))]
    {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let ep = format!("tcp://127.0.0.1:{port}");
        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break; };
                        let Some(b) = bridge.upgrade() else { break; };
                        let cfg = Arc::clone(&srv_cfg);
                        tokio::spawn(async move {
                            handle_incoming_socket(stream, b, cfg).await;
                        });
                    }
                }
            }
        });
        Ok((ep, handle))
    }
}

pub(super) async fn send_handshake_reply<S: AsyncWrite + Unpin>(stream: &mut S, reply: ProxyHandshakeReply) {
    if let Ok(mut line) = serde_json::to_vec(&reply) {
        line.push(b'\n');
        let _ = stream.write_all(&line).await;
        let _ = stream.flush().await;
    }
}

pub(super) async fn handle_incoming_socket<S>(
    mut stream: S,
    bridge: Arc<SshChannelBridge>,
    srv_cfg: Arc<server::Config>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    let nl_pos = match tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        loop {
            if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                return Ok::<usize, &'static str>(pos);
            }
            if buf.len() > MAX_HANDSHAKE_BYTES {
                return Err("Handshake too large");
            }
            match stream.read(&mut chunk).await {
                Ok(0) => return Err("Unexpected EOF during handshake"),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(_) => return Err("Handshake read error"),
            }
        }
    })
    .await
    {
        Ok(Ok(pos)) => pos,
        Ok(Err(msg)) => {
            send_handshake_reply(
                &mut stream,
                ProxyHandshakeReply {
                    ok: false,
                    error: Some(msg.into()),
                },
            )
            .await;
            return;
        }
        Err(_) => {
            send_handshake_reply(
                &mut stream,
                ProxyHandshakeReply {
                    ok: false,
                    error: Some("Handshake timed out".into()),
                },
            )
            .await;
            return;
        }
    };

    let header = String::from_utf8_lossy(&buf[..nl_pos]).into_owned();
    let remainder = buf[nl_pos + 1..].to_vec();

    let Ok(req) = serde_json::from_str::<ProxyHandshakeRequest>(&header) else {
        send_handshake_reply(
            &mut stream,
            ProxyHandshakeReply {
                ok: false,
                error: Some("Malformed handshake JSON".into()),
            },
        )
        .await;
        return;
    };

    let expected_token = bridge.state.lock().token.clone();
    if !expected_token
        .as_deref()
        .is_some_and(|t| timing_safe_str_eq(&req.token, t))
    {
        send_handshake_reply(
            &mut stream,
            ProxyHandshakeReply {
                ok: false,
                error: Some("Unauthorized".into()),
            },
        )
        .await;
        return;
    }

    let bridge_host = req.host.trim().to_ascii_lowercase();
    if !is_valid_bridge_hostname(&bridge_host) {
        send_handshake_reply(
            &mut stream,
            ProxyHandshakeReply {
                ok: false,
                error: Some("Invalid bridge host".into()),
            },
        )
        .await;
        return;
    }

    let target = bridge.targets.read().get(&bridge_host).cloned();
    let Some(target) = target else {
        send_handshake_reply(
            &mut stream,
            ProxyHandshakeReply {
                ok: false,
                error: Some(format!(
                    "No active Netcatty session registered for {bridge_host}. Open it from Netcatty first."
                )),
            },
        )
        .await;
        return;
    };

    if target.connection.is_disconnected() {
        send_handshake_reply(
            &mut stream,
            ProxyHandshakeReply {
                ok: false,
                error: Some(format!(
                    "Netcatty SSH session for {bridge_host} is disconnected. Reconnect in Netcatty and try again."
                )),
            },
        )
        .await;
        return;
    }

    let lease = target
        .connection
        .channel_lease(LeaseKind::Forward, false)
        .ok()
        .flatten();

    send_handshake_reply(&mut stream, ProxyHandshakeReply { ok: true, error: None }).await;

    let prefixed = PrefixedStream::new(remainder, stream);
    let handler = BridgeServerHandler::new(target.connection, lease);
    let _ = server::run_stream(srv_cfg, prefixed, handler).await;
}

