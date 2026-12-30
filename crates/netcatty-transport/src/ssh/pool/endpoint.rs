use super::*;

/// Default idle park after last lease returns (5 minutes).
/// 0 = park until app quit / discard (ControlPersist yes).
pub const DEFAULT_SSH_TRANSPORT_IDLE_TTL_MS: u64 = 5 * 60_000;

/// Global safety bound for authenticated transports with no active leases.
pub const DEFAULT_MAX_IDLE_SSH_TRANSPORTS: usize = 24;

/// Storage key mirrored in `infrastructure/config/storageKeys.ts`.
pub const STORAGE_KEY_SSH_TRANSPORT_IDLE_TTL_MS: &str = "netcatty_ssh_transport_idle_ttl_ms_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeaseKind {
    Shell,
    Sftp,
    Transfer,
    Forward,
    Monitor,
    Channel,
}

impl LeaseKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Sftp => "sftp",
            Self::Transfer => "transfer",
            Self::Forward => "forward",
            Self::Monitor => "monitor",
            Self::Channel => "channel",
        }
    }
}

/// Matching mode for `endpoint_allows_reuse`, `find_transport_by_endpoint`, and
/// `begin_transport_dial`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReuseKind {
    /// Exact `agent_forwarding` and `forwarding_agent_fingerprint` match, exact `sftp_sudo`.
    Shell,
    /// Asymmetric `agent_forwarding` (channel without ForwardAgent may reuse a transport
    /// with ForwardAgent; never the reverse), ignores `sftp_sudo`.
    Channel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportState {
    Live,
    Idle,
    Closing,
    Dead,
}

/// Abstract physical connection managed by `SshTransportPool`.
pub trait PoolConnection: Clone + Send + Sync + 'static {
    fn is_healthy(&self) -> bool;
    fn disconnect_signal(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        None
    }
    fn remote_ssh_version(&self) -> String;
    fn close_connection(&self, reason: &str);
}

/// Abstract jump-host hop connection stored alongside a transport and closed
/// ONLY when the final shared transport dies.
pub trait ChainHopHandle: Send + Sync + 'static {
    fn close_hop(&self, reason: &str);
}

impl PoolConnection for Arc<SshClientConnection> {
    fn disconnect_signal(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        Some(self.subscribe_disconnect())
    }

    fn is_healthy(&self) -> bool {
        !self.is_disconnected() && !self.is_invalidated()
    }

    fn remote_ssh_version(&self) -> String {
        self.remote_ssh_version_banner()
    }

    fn close_connection(&self, reason: &str) {
        self.invalidate_for_pool(reason);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepalivePolicy {
    pub keepalive_interval_ms: u64,
    pub keepalive_count_max: u32,
}

/// Mirrors `resolveConnectionKeepalivePolicy` in `sshConnectionPool.cjs`.
pub fn resolve_connection_keepalive_policy(
    keepalive_interval_secs: Option<u32>,
    keepalive_count_max: Option<u32>,
) -> KeepalivePolicy {
    let interval_secs = keepalive_interval_secs.unwrap_or(10);
    let keepalive_interval_ms = u64::from(interval_secs).saturating_mul(1000);
    let count = if keepalive_interval_secs.is_none() {
        3
    } else {
        keepalive_count_max.unwrap_or(3)
    };
    KeepalivePolicy {
        keepalive_interval_ms,
        keepalive_count_max: if keepalive_interval_ms > 0 { count } else { 0 },
    }
}

/// Raw endpoint input consumed by `normalize_endpoint` / `build_endpoint_key`.
/// Raw secrets are hashed immediately and NEVER retained in the pool.
#[derive(Debug, Clone, Default)]
pub struct PoolEndpointInput {
    pub host_id: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub protocol: String,
    pub sftp_sudo: bool,
    pub single_channel_ssh: bool,
    pub jump_hosts: Vec<PoolEndpointInput>,
    pub proxy: Option<ProxyConfig>,
    pub auth_method: String,
    pub auth_policy_version: Option<String>,
    pub key_id: String,
    pub certificate: String,
    pub requires_mfa: bool,
    pub verify_host_keys: bool,
    pub ignore_known_host_trust_for_reuse: bool,
    pub known_hosts: Vec<KnownHostRecord>,
    pub use_ssh_agent: Option<bool>,
    pub identity_agent: Option<String>,
    pub identities_only: Option<bool>,
    pub add_keys_to_agent: Option<bool>,
    pub use_keychain: Option<bool>,
    pub agent_public_keys: Vec<String>,
    pub agent_forwarding: bool,
    pub forwarding_agent_socket: String,
    pub keepalive_interval_secs: Option<u32>,
    pub keepalive_count_max: Option<u32>,
    pub password: String,
    pub private_key: String,
    pub public_key: String,
    pub passphrase: String,
    pub identity_file_paths: Vec<String>,
    pub legacy_algorithms: bool,
    pub skip_ecdsa_host_key: bool,
    pub algorithms: Option<HostAlgorithmOverrides>,
    /// Optional explicit override for pre-computed auth fingerprint.
    pub auth_fingerprint_override: Option<String>,
}

/// Non-secret canonical endpoint retained in the SSH transport pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedEndpoint {
    pub host_id: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub protocol: String,
    pub sftp_sudo: bool,
    pub single_channel_ssh: bool,
    pub jump_fingerprint: String,
    pub proxy_fingerprint: String,
    pub auth_fingerprint: String,
    pub agent_forwarding: bool,
    pub forwarding_agent_fingerprint: String,
    pub keepalive_interval_ms: u64,
    pub keepalive_count_max: u32,
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(super) fn sha256_str(s: &str) -> String {
    sha256_hex(s.as_bytes())
}

pub(super) fn expand_identity_file_path(file_path: &str) -> String {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let home = dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else if trimmed == "~" {
        home
    } else {
        trimmed.to_string()
    }
}

/// Hashes both normalized path and file contents on disk so rotating a key file
/// in place invalidates transport reuse (`11b1-048`).
pub fn fingerprint_identity_files(identity_file_paths: &[String]) -> String {
    let mut entries = Vec::with_capacity(identity_file_paths.len());
    for raw in identity_file_paths {
        let expanded = expand_identity_file_path(raw);
        if expanded.is_empty() {
            entries.push(serde_json::json!({ "path": raw, "state": "invalid" }));
            continue;
        }
        let normalized = Path::new(&expanded).to_string_lossy().into_owned();
        match std::fs::read(&expanded) {
            Ok(bytes) => {
                entries.push(serde_json::json!({
                    "path": normalized,
                    "content": sha256_hex(&bytes),
                }));
            }
            Err(err) => {
                entries.push(serde_json::json!({
                    "path": normalized,
                    "state": format!("{:?}", err.kind()),
                }));
            }
        }
    }
    sha256_str(&serde_json::to_string(&entries).unwrap_or_default())
}

pub fn fingerprint_proxy(proxy: Option<&ProxyConfig>) -> String {
    let Some(p) = proxy else {
        return "-".to_string();
    };
    let has_any = !p.host.is_empty()
        || p.port != 0
        || p.command.as_deref().is_some_and(|c| !c.is_empty());
    if !has_any {
        return "-".to_string();
    }
    let val = serde_json::json!({
        "type": p.kind,
        "host": p.host,
        "port": p.port,
        "command": p.command,
        "username": p.username,
        "password": p.password,
    });
    sha256_str(&serde_json::to_string(&val).unwrap_or_default())
}

pub fn fingerprint_jump_hosts(jump_hosts: &[PoolEndpointInput]) -> String {
    if jump_hosts.is_empty() {
        return "-".to_string();
    }
    let items: Vec<serde_json::Value> = jump_hosts
        .iter()
        .map(|hop| {
            serde_json::json!({
                "hostId": hop.host_id,
                "hostname": hop.hostname,
                "port": if hop.port == 0 { 22 } else { hop.port },
                "username": if hop.username.is_empty() { "root" } else { &hop.username },
                "authFingerprint": fingerprint_auth(hop),
                "identityFileContentFingerprint": fingerprint_identity_files(&hop.identity_file_paths),
                "proxyFingerprint": fingerprint_proxy(hop.proxy.as_ref()),
                "verifyHostKeys": hop.verify_host_keys,
                // Each hop owns a separate SSH client and timeout policy.
                "keepaliveInterval": hop.keepalive_interval_secs,
                "keepaliveCountMax": hop.keepalive_count_max,
            })
        })
        .collect();
    sha256_str(&serde_json::to_string(&items).unwrap_or_default())
}

pub(super) fn parse_known_host_target(value: &str) -> Option<(String, u16)> {
    let first = value.trim().split(',').next()?.trim();
    if first.is_empty() {
        return None;
    }
    if let Some(rest) = first.strip_prefix('[') {
        if let Some((host, port_str)) = rest.split_once("]:") {
            if let Ok(port) = port_str.parse::<u16>() {
                return Some((host.trim().to_ascii_lowercase(), port));
            }
        }
    }
    Some((first.to_ascii_lowercase(), 22))
}

/// Digests only known-host entries relevant to this target or its jump hops.
pub fn fingerprint_known_host_trust(endpoint: &PoolEndpointInput) -> String {
    let any_verification = endpoint.verify_host_keys
        || endpoint.jump_hosts.iter().any(|h| h.verify_host_keys);
    if !any_verification {
        return "disabled".to_string();
    }
    let mut targets: HashSet<String> = HashSet::new();
    let mut add_target = |hostname: &str, port: u16, verify: bool| {
        if !verify {
            return;
        }
        let h = hostname.trim().to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        let p = if port == 0 { 22 } else { port };
        targets.insert(format!("{h}|{p}"));
    };
    add_target(&endpoint.hostname, endpoint.port, endpoint.verify_host_keys);
    for hop in &endpoint.jump_hosts {
        add_target(&hop.hostname, hop.port, hop.verify_host_keys);
    }

    let mut relevant: Vec<String> = Vec::new();
    for kh in &endpoint.known_hosts {
        let Some((parsed_host, parsed_port)) = parse_known_host_target(&kh.hostname) else {
            continue;
        };
        if parsed_host == "(hashed)" {
            continue;
        }
        let port = if kh.port != 0 { kh.port } else { parsed_port };
        let port = if port == 0 { 22 } else { port };
        if !targets.contains(&format!("{parsed_host}|{port}")) {
            continue;
        }
        let entry = serde_json::json!({
            "fingerprint": kh.fingerprint_sha256,
            "hostname": parsed_host,
            "keyType": kh.key_type,
            "port": port,
            "publicKeyDigest": sha256_str(&kh.public_key_openssh),
        });
        relevant.push(serde_json::to_string(&entry).unwrap_or_default());
    }
    relevant.sort();
    sha256_str(&serde_json::to_string(&relevant).unwrap_or_default())
}

/// Non-secret 16-hex-char digest of credential material (`digestAuthMaterial`).
pub fn digest_auth_material(endpoint: &PoolEndpointInput) -> String {
    let method = if endpoint.auth_method.is_empty() {
        "auto".to_string()
    } else {
        endpoint.auth_method.to_ascii_lowercase()
    };
    let mut h = Sha256::new();
    h.update(method.as_bytes());
    h.update(b"\0");
    h.update(endpoint.key_id.as_bytes());
    h.update(b"\0");
    let identity_paths = endpoint.identity_file_paths.join("\n");
    let id_file_fp = fingerprint_identity_files(&endpoint.identity_file_paths);

    match method.as_str() {
        "password" => {
            h.update(endpoint.password.as_bytes());
        }
        "certificate" => {
            h.update(endpoint.certificate.as_bytes());
            h.update(b"\0");
            let key_src = if !endpoint.private_key.is_empty() {
                &endpoint.private_key
            } else {
                &endpoint.public_key
            };
            h.update(key_src.as_bytes());
            h.update(b"\0");
            h.update(endpoint.passphrase.as_bytes());
        }
        "key" => {
            let key_src = if !endpoint.private_key.is_empty() {
                &endpoint.private_key
            } else {
                &endpoint.public_key
            };
            h.update(key_src.as_bytes());
            h.update(b"\0");
            h.update(endpoint.passphrase.as_bytes());
            h.update(b"\0");
            h.update(identity_paths.as_bytes());
            h.update(b"\0");
            h.update(id_file_fp.as_bytes());
        }
        _ => {
            // auto / agent: conservatively cover every configured key source + password fallback.
            h.update(endpoint.public_key.as_bytes());
            h.update(b"\0");
            if !endpoint.private_key.is_empty() {
                h.update(b"private-key:");
                h.update(endpoint.private_key.as_bytes());
                h.update(b"\0");
            }
            h.update(if endpoint.certificate.is_empty() {
                b"nocert".as_slice()
            } else {
                b"cert".as_slice()
            });
            h.update(b"\0");
            h.update(identity_paths.as_bytes());
            h.update(b"\0");
            h.update(id_file_fp.as_bytes());
            h.update(b"\0pw:");
            h.update(endpoint.password.as_bytes());
        }
    }
    let hex = {
        let digest = h.finalize();
        let mut out = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    };
    hex[..16].to_string()
}

/// Non-secret SHA-256 auth + security-policy digest (`fingerprintAuth`).
pub fn fingerprint_auth(endpoint: &PoolEndpointInput) -> String {
    if let Some(over) = &endpoint.auth_fingerprint_override {
        if !over.is_empty() {
            return over.clone();
        }
    }
    let material = digest_auth_material(endpoint);
    let cert_digest = if endpoint.certificate.is_empty() {
        "none".to_string()
    } else {
        sha256_str(&endpoint.certificate)
    };
    let known_host_trust = if endpoint.ignore_known_host_trust_for_reuse {
        "ignored".to_string()
    } else {
        fingerprint_known_host_trust(endpoint)
    };
    let payload = serde_json::json!({
        "addKeysToAgent": endpoint.add_keys_to_agent,
        "agentPublicKeys": endpoint.agent_public_keys,
        "algorithmOverrides": endpoint.algorithms,
        "authPolicyVersion": endpoint.auth_policy_version,
        "authType": endpoint.auth_method,
        "certificate": cert_digest,
        "identitiesOnly": endpoint.identities_only,
        "identityAgent": endpoint.identity_agent,
        "keyId": endpoint.key_id,
        "knownHostTrust": known_host_trust,
        "legacyAlgorithms": endpoint.legacy_algorithms,
        "material": material,
        "requiresMfa": endpoint.requires_mfa,
        "skipEcdsaHostKey": endpoint.skip_ecdsa_host_key,
        "useKeychain": endpoint.use_keychain,
        "useSshAgent": endpoint.use_ssh_agent,
        "verifyHostKeys": endpoint.verify_host_keys,
    });
    sha256_str(&serde_json::to_string(&payload).unwrap_or_default())
}

/// Converts a live `SshConnectConfig` into a `PoolEndpointInput` (matching
/// `buildConnectionReuseEndpoint`).
pub fn build_connection_reuse_endpoint(
    config: &SshConnectConfig,
    known_hosts: &[KnownHostRecord],
    sftp_sudo: bool,
) -> PoolEndpointInput {
    let auth_method = match config.auth_method {
        SshAuthMethod::Auto => "auto",
        SshAuthMethod::Password => "password",
        SshAuthMethod::Key => "key",
        SshAuthMethod::Certificate => "certificate",
        SshAuthMethod::KeyboardInteractive => "keyboard-interactive",
        SshAuthMethod::Agent => "agent",
    }
    .to_string();

    let mut private_key = String::new();
    let mut certificate = String::new();
    let mut passphrase = String::new();
    let mut identity_file_paths = Vec::new();
    for key in &config.keys {
        if let Some(pem) = &key.private_key_pem {
            private_key.push_str(pem);
            private_key.push('\n');
        }
        if let Some(cert) = &key.certificate_openssh {
            certificate.push_str(cert);
            certificate.push('\n');
        }
        if let Some(pp) = &key.passphrase {
            passphrase.push_str(pp);
            passphrase.push('\n');
        }
        if let Some(path) = &key.private_key_path {
            // Fingerprint the same file the SSH client opens, including on jump hosts.
            let resolved = crate::ssh::agent_socket::identity_path(
                path, &config.hostname, config.port, &config.username,
            );
            identity_file_paths.push(resolved.as_deref().unwrap_or(path).to_string_lossy().into_owned());
        }
    }

    let jump_hosts = config
        .jump_chain
        .iter()
        .map(|hop| build_connection_reuse_endpoint(hop, known_hosts, false))
        .collect();

    PoolEndpointInput {
        host_id: config.vault_host_id.clone().unwrap_or_default(),
        hostname: config.hostname.clone(),
        port: if config.port == 0 { 22 } else { config.port },
        username: if config.username.is_empty() {
            "root".to_string()
        } else {
            config.username.clone()
        },
        protocol: "ssh".to_string(),
        sftp_sudo,
        single_channel_ssh: config.single_channel_ssh,
        jump_hosts,
        proxy: config.proxy.clone(),
        auth_method,
        // The native credential picker can replace keys or passwords independently
        // of the current auth method. Never let another login borrow this transport.
        auth_policy_version: Some(sha256_hex(&serde_json::to_vec(&(
            &config.keys, &config.password, &config.totp_secret, &config.totp_prompt_pattern,
            config.totp_auto_submit, format!("{:?}", config.host_key_policy),
        )).expect("SSH login material is serializable"))),
        key_id: config
            .keys
            .first()
            .map(|k| k.label.clone())
            .unwrap_or_default(),
        certificate,
        requires_mfa: config.requires_mfa,
        verify_host_keys: config.host_key_policy != HostKeyPolicy::AcceptAll,
        ignore_known_host_trust_for_reuse: false,
        known_hosts: known_hosts.to_vec(),
        use_ssh_agent: Some(config.use_ssh_agent),
        identity_agent: config.identity_agent.clone(),
        identities_only: Some(config.identities_only),
        add_keys_to_agent: config.add_keys_to_agent,
        use_keychain: config.use_keychain,
        agent_public_keys: config.agent_public_keys.clone(),
        agent_forwarding: config.agent_forwarding,
        forwarding_agent_socket: config.identity_agent.clone().unwrap_or_default(),
        keepalive_interval_secs: Some(config.keepalive_interval_secs),
        keepalive_count_max: Some(config.keepalive_count_max),
        password: config.password.clone().unwrap_or_default(),
        private_key,
        public_key: String::new(),
        passphrase,
        identity_file_paths,
        legacy_algorithms: config.legacy_algorithms,
        skip_ecdsa_host_key: config.skip_ecdsa_host_key,
        algorithms: config.algorithms.clone(),
        auth_fingerprint_override: None,
    }
}

pub fn normalize_endpoint(input: &PoolEndpointInput) -> Option<NormalizedEndpoint> {
    let hostname = input.hostname.trim();
    if hostname.is_empty() {
        return None;
    }
    let host_id = input.host_id.trim().to_string();
    let keepalive =
        resolve_connection_keepalive_policy(input.keepalive_interval_secs, input.keepalive_count_max);
    let forwarding_agent_fingerprint =
        if input.agent_forwarding && !input.forwarding_agent_socket.is_empty() {
            sha256_str(&input.forwarding_agent_socket)
        } else {
            "-".to_string()
        };

    Some(NormalizedEndpoint {
        host_id,
        hostname: hostname.to_string(),
        port: if input.port == 0 { 22 } else { input.port },
        username: if input.username.is_empty() {
            "root".to_string()
        } else {
            input.username.clone()
        },
        protocol: if input.protocol.is_empty() {
            "ssh".to_string()
        } else {
            input.protocol.clone()
        },
        sftp_sudo: input.sftp_sudo,
        single_channel_ssh: input.single_channel_ssh,
        jump_fingerprint: fingerprint_jump_hosts(&input.jump_hosts),
        proxy_fingerprint: fingerprint_proxy(input.proxy.as_ref()),
        auth_fingerprint: fingerprint_auth(input),
        agent_forwarding: input.agent_forwarding,
        forwarding_agent_fingerprint,
        keepalive_interval_ms: keepalive.keepalive_interval_ms,
        keepalive_count_max: keepalive.keepalive_count_max,
    })
}

pub fn build_endpoint_key(ep: &NormalizedEndpoint) -> String {
    let profile = if ep.host_id.is_empty() {
        "-"
    } else {
        &ep.host_id
    };
    let sudo = if ep.sftp_sudo { "sudo" } else { "nosudo" };
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|keepalive:{}:{}",
        profile,
        ep.hostname,
        ep.port,
        ep.username,
        ep.protocol,
        sudo,
        ep.jump_fingerprint,
        ep.proxy_fingerprint,
        ep.auth_fingerprint,
        ep.keepalive_interval_ms,
        ep.keepalive_count_max
    )
}

/// Same key as `build_endpoint_key`, ignoring known-host trust digest.
pub fn build_channel_adoption_key(input: &PoolEndpointInput) -> Option<String> {
    let mut clone = input.clone();
    clone.ignore_known_host_trust_for_reuse = true;
    normalize_endpoint(&clone).map(|ep| build_endpoint_key(&ep))
}

pub fn same_endpoint(left: &NormalizedEndpoint, right: &NormalizedEndpoint) -> bool {
    if !left.host_id.is_empty() && !right.host_id.is_empty() && left.host_id != right.host_id {
        return false;
    }
    left.hostname == right.hostname
        && left.port == right.port
        && left.username == right.username
        && left.protocol == right.protocol
        && left.sftp_sudo == right.sftp_sudo
        && left.jump_fingerprint == right.jump_fingerprint
        && left.proxy_fingerprint == right.proxy_fingerprint
        && left.auth_fingerprint == right.auth_fingerprint
        && left.keepalive_interval_ms == right.keepalive_interval_ms
        && left.keepalive_count_max == right.keepalive_count_max
}

pub fn same_transport_endpoint(left: &NormalizedEndpoint, right: &NormalizedEndpoint) -> bool {
    if !left.host_id.is_empty() && !right.host_id.is_empty() && left.host_id != right.host_id {
        return false;
    }
    left.hostname == right.hostname
        && left.port == right.port
        && left.username == right.username
        && left.protocol == right.protocol
        && left.jump_fingerprint == right.jump_fingerprint
        && left.proxy_fingerprint == right.proxy_fingerprint
        && left.auth_fingerprint == right.auth_fingerprint
        && left.keepalive_interval_ms == right.keepalive_interval_ms
        && left.keepalive_count_max == right.keepalive_count_max
}

/// Enforces `singleChannelSsh` isolation and asymmetric `agentForwarding` rules:
/// - `Shell`: exact `agent_forwarding` and `forwarding_agent_fingerprint` match.
/// - `Channel`: a transport with `agent_forwarding=true` may satisfy a channel request
///   with `agent_forwarding=false`, but a transport with `agent_forwarding=false` NEVER
///   satisfies a request requiring `agent_forwarding=true`.
pub fn endpoint_allows_reuse(
    requested: &NormalizedEndpoint,
    existing: &NormalizedEndpoint,
    kind: ReuseKind,
) -> bool {
    let base_ok = match kind {
        ReuseKind::Shell => same_endpoint(requested, existing),
        ReuseKind::Channel => same_transport_endpoint(requested, existing),
    };
    if !base_ok {
        return false;
    }
    if requested.single_channel_ssh || existing.single_channel_ssh {
        return false;
    }
    match kind {
        ReuseKind::Shell => {
            requested.agent_forwarding == existing.agent_forwarding
                && (!requested.agent_forwarding
                    || requested.forwarding_agent_fingerprint
                        == existing.forwarding_agent_fingerprint)
        }
        ReuseKind::Channel => !(requested.agent_forwarding && !existing.agent_forwarding),
    }
}

