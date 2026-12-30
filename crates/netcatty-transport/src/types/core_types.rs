use super::*;

pub type EntityId = String;
pub type TimestampMs = i64;

/// Header text for an SSH login that every configured method refused.
pub const AUTH_ALL_METHODS_FAILED: &str = "All configured authentication methods failed";

/// Unified error type returned by all transport and backend services.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("Cloud backup changed during upload (HTTP {0}). Review both copies again.")]
    CloudConflict(u16),
    #[error("{0}")]
    AiPayloadTooLarge(String),
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    /// Only the remote desktop endpoint rejected credentials. Tunnel errors stay separate.
    #[error("authentication failed: {0}")]
    DesktopAuth(String),
    #[error("host key rejected: {0}")]
    HostKeyRejected(String),
    #[error("channel/io error: {0}")]
    Io(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("cancelled")]
    Cancelled,
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    /// The sibling probe failed before a WebDAV create could reach the target.
    #[error("{0}")]
    WebDavCreateProbe(String),
    #[error("protocol error: WebDAV push failed: HTTP 412 Precondition Failed. Backup changed during upload. Review both copies again.")]
    WebDavPreconditionFailed,
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("not found: {0}")]
    NotFound(String),
}

impl TransportError {
    /// The SSH connection dialog and its progress log already identify the failed operation.
    pub fn ssh_connection_message(&self) -> String {
        match self {
            Self::Connect(message) | Self::Auth(message) | Self::Timeout(message) | Self::Protocol(message) => message.clone(),
            error => error.to_string(),
        }
    }

    /// The bare server or driver message, without the variant prefix shown by `Display`.
    pub fn server_message(&self) -> String {
        match self {
            Self::AiPayloadTooLarge(message)
            | Self::Connect(message)
            | Self::Auth(message)
            | Self::DesktopAuth(message)
            | Self::HostKeyRejected(message)
            | Self::Io(message)
            | Self::Timeout(message)
            | Self::Unsupported(message)
            | Self::Protocol(message)
            | Self::WebDavCreateProbe(message)
            | Self::PermissionDenied(message)
            | Self::NotFound(message) => message.clone(),
            Self::Cancelled | Self::WebDavPreconditionFailed | Self::CloudConflict(_) => self.to_string(),
        }
    }
}

impl From<std::io::Error> for TransportError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound(err.to_string()),
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied(err.to_string()),
            _ => Self::Io(err.to_string()),
        }
    }
}

/// Lifecycle status of a terminal or remote desktop session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
    Error,
}

/// User decision for an unknown or changed SSH host key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKeyDecision {
    AcceptOnce,
    AcceptAndSave,
    Reject,
}

/// FIDO2 prompt kinds matching Electron `components/FidoPromptModal.tsx` and `netcatty-terminal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FidoPromptKind {
    Pin,
    Touch,
    Confirm,
    Recovery,
}

/// FIDO2 recovery reasons matching Electron `fidoSignFlow.cjs` and `components/FidoPromptModal.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FidoRecoveryReason {
    DeviceUnavailable,
    Timeout,
    PinFailed,
    #[default]
    Failed,
}

/// Interactive authentication or host-key prompt emitted by a transport.
#[derive(Debug, Clone)]
pub enum AuthPrompt {
    HostKeyVerify {
        hostname: String,
        port: u16,
        key_type: String,
        fingerprint_sha256: String,
        /// Disputed history has no authoritative previous fingerprint.
        disputed: bool,
        previous_fingerprint: Option<String>,
        respond: async_channel::Sender<HostKeyDecision>,
    },
    Password {
        reason: netcatty_domain::ssh_login::LoginPromptReason,
        prompt: String,
        hostname:String,
        port:u16,
        username:String,
        respond: async_channel::Sender<Option<netcatty_domain::ssh_login::SshLogin>>,
    },
    Passphrase {
        key_label: String,
        respond: async_channel::Sender<Option<(Zeroizing<String>, bool)>>,
    },
    KeyboardInteractive {
        name: String,
        instructions: String,
        /// `(prompt_text, echo)`
        prompts: Vec<(String, bool)>,
        /// Only a login challenge can prefill or replace the saved host password.
        allow_login_password: bool,
        totp_suggestion: Option<netcatty_domain::totp::ManualTotp>,
        respond: async_channel::Sender<Option<Vec<String>>>,
    },
    FidoTouch {
        request_id: String,
        session_id: String,
        message: String,
        cancel: async_channel::Sender<()>,
    },
    FidoPrompt {
        request_id: String,
        session_id: String,
        kind: FidoPromptKind,
        title: Option<String>,
        message: Option<String>,
        key_name: Option<String>,
        notification_only: bool,
        reason: FidoRecoveryReason,
        allow_password_fallback: bool,
        respond: async_channel::Sender<Option<String>>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerGpuSample {
    pub index: u32,
    pub name: String,
    pub utilization: Option<u32>,
    pub memory_used_mb: Option<u64>,
    pub memory_total_mb: Option<u64>,
}

/// Periodic remote server resource telemetry snapshot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStats {
    pub fd_used: Option<u64>,
    pub fd_max: Option<u64>,
    pub cpu_percent: f32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    #[serde(default)]
    pub cpu_cores: Option<u32>,
    #[serde(default)]
    pub cpu_per_core: Vec<f32>,
    #[serde(default)]
    pub cpu_instant: bool,
    #[serde(default)]
    pub mem_buffers_bytes: u64,
    #[serde(default)]
    pub mem_cached_bytes: u64,
    #[serde(default)]
    pub mem_free_bytes: u64,
    #[serde(default)]
    pub swap_used_bytes: u64,
    #[serde(default)]
    pub swap_total_bytes: u64,
    #[serde(default)]
    pub top_processes: Vec<(f32, String)>,
    #[serde(default)]
    pub disks: Vec<netcatty_domain::system_disk::MountedDiskInfo>,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    #[serde(default)]
    pub latency_ms: Option<u32>,
    #[serde(default)]
    pub net_interfaces: Vec<(String, u64, u64)>,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    pub uptime_secs: u64,
    pub load_avg: [f32; 3],
    #[serde(default)]
    pub gpus: Vec<ServerGpuSample>,
}

/// Result of a non-interactive auxiliary command execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Options for `TerminalTransport::exec_one_shot_with_options` and
/// `SshClientConnection::exec_one_shot_with_options`.
#[derive(Debug, Clone)]
pub struct ExecOneShotOptions {
    pub stdin: Option<Vec<u8>>,
    pub opening_timeout_ms: Option<u64>,
    pub run_timeout_ms: Option<u64>,
    pub max_output_bytes: Option<usize>,
    pub cancel: Option<tokio_util::sync::CancellationToken>,
    pub invalidate_on_open_timeout: bool,
    pub invalidate_transport_on_abort: bool,
    pub guard_single_channel_ssh: bool,
}

impl Default for ExecOneShotOptions {
    fn default() -> Self {
        Self {
            stdin: None,
            opening_timeout_ms: None,
            run_timeout_ms: None,
            max_output_bytes: None,
            cancel: None,
            invalidate_on_open_timeout: true,
            invalidate_transport_on_abort: true,
            guard_single_channel_ssh: false,
        }
    }
}

/// Official Netcatty connection progress stage (`electron/bridges/sshBridge.cjs`
/// `netcatty:chain:progress` + `components/terminal/runtime/createTerminalSessionStarters.ts:676-714`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionStage {
    Connecting,
    TcpConnected,
    Authenticating,
    AuthAttempt,
    Authenticated,
    Connected,
    Forwarding,
    Shell,
    Error,
}

impl ConnectionStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::TcpConnected => "tcp-connected",
            Self::Authenticating => "authenticating",
            Self::AuthAttempt => "auth-attempt",
            Self::Authenticated => "authenticated",
            Self::Connected => "connected",
            Self::Forwarding => "forwarding",
            Self::Shell => "shell",
            Self::Error => "error",
        }
    }

    /// Official `hasConnectionPassedTcpDial` (`components/terminal/connectionTimeouts.ts:57`).
    pub const fn has_passed_tcp_dial(self) -> bool {
        matches!(
            self,
            Self::TcpConnected
                | Self::Authenticating
                | Self::Authenticated
                | Self::Connected
                | Self::Shell
        )
    }
}

/// Format `host:port`, bracketing bare IPv6 literals (`[::1]:22`).
/// 1:1 port of `formatChainHopAddress` (`electron/bridges/sshBridge/chainProgress.cjs:11`).
pub fn format_chain_hop_address(hostname: &str, port: u16) -> String {
    let trimmed = hostname.trim();
    let effective_port = if port == 0 { 22 } else { port };
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("[{trimmed}]:{effective_port}")
    } else {
        format!("{trimmed}:{effective_port}")
    }
}

/// Official `resolveHopConnectionProgress` (`components/terminal/connectionProgress.ts:11`):
/// maps `(hop, total)` to `[10..=90]`: `(0, 1) => 10`, `(1, 1) => 90`, `(1, 2) => 50`, `(2, 2) => 90`.
pub fn resolve_hop_connection_progress(hop: u32, total_hops: u32) -> u8 {
    let total = total_hops.max(1);
    let clamped_hop = hop.min(total);
    let pct = 10 + (clamped_hop * 80) / total;
    pct.clamp(10, 90) as u8
}

/// Official `advanceMonotonicConnectionProgress` (`components/terminal/connectionProgress.ts:17`).
pub const fn advance_monotonic_connection_progress(prev: u8, next: u8) -> u8 {
    let m = if next > prev { next } else { prev };
    if m > 100 { 100 } else { m }
}

/// Format the official human-readable progress log line (`createTerminalSessionStarters.ts:673-714`).
pub fn format_connection_progress_log(
    hop: u32,
    total_hops: u32,
    label: &str,
    stage: ConnectionStage,
    detail: Option<&str>,
) -> String {
    let prefix = if total_hops > 1 {
        format!("[{hop}/{total_hops}] ")
    } else {
        String::new()
    };
    match stage {
        ConnectionStage::Connecting => format!("{prefix}Connecting to {label}..."),
        ConnectionStage::TcpConnected => format!("{prefix}{label} - TCP connected"),
        ConnectionStage::Authenticating => format!("{prefix}{label} - Key exchange complete"),
        ConnectionStage::AuthAttempt => match detail {
            Some(err) if err.ends_with("rejected") => format!("{prefix}{label} - ✗ {err}"),
            Some("waiting for user input...") => {
                format!("{prefix}{label} - waiting for user input...")
            }
            Some("user responded") => format!("{prefix}{label} - user responded"),
            Some(method) => format!("{prefix}{label} - Trying {method}..."),
            None => format!("{prefix}{label} - Authenticating..."),
        },
        ConnectionStage::Authenticated => format!("{prefix}{label} - Authenticated"),
        ConnectionStage::Connected => format!("{prefix}{label} - Connected"),
        ConnectionStage::Forwarding => format!("{prefix}{label} - Forwarding..."),
        ConnectionStage::Shell => format!("{prefix}Opening shell..."),
        ConnectionStage::Error => match detail {
            Some(err) if !err.is_empty() => format!("{prefix}{label} - Error: {err}"),
            _ => format!("{prefix}{label} - Error"),
        },
    }
}

/// Structured live connection progress event matching `netcatty:chain:progress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionProgressEvent {
    pub hop: u32,
    pub total_hops: u32,
    pub label: String,
    pub address: String,
    pub stage: ConnectionStage,
    pub detail: Option<String>,
    pub log_line: String,
    pub progress_percent: u8,
}

impl ConnectionProgressEvent {
    pub fn new(
        hop: u32,
        total_hops: u32,
        label: impl Into<String>,
        address: impl Into<String>,
        stage: ConnectionStage,
        detail: Option<String>,
    ) -> Self {
        let label = label.into();
        let address = address.into();
        let total = total_hops.max(1);
        let current = hop.clamp(1, total);
        let log_line =
            format_connection_progress_log(current, total, &label, stage, detail.as_deref());
        let progress_percent = match stage {
            ConnectionStage::Connected if current == total => 100,
            ConnectionStage::Connected => resolve_hop_connection_progress(current, total),
            ConnectionStage::Shell => 95,
            ConnectionStage::Authenticated => resolve_hop_connection_progress(current, total),
            ConnectionStage::Authenticating | ConnectionStage::AuthAttempt => {
                let hop_end = resolve_hop_connection_progress(current, total);
                let hop_start = resolve_hop_connection_progress(current.saturating_sub(1), total);
                hop_start.saturating_add((hop_end.saturating_sub(hop_start)) * 2 / 3)
            }
            ConnectionStage::TcpConnected => {
                let hop_end = resolve_hop_connection_progress(current, total);
                let hop_start = resolve_hop_connection_progress(current.saturating_sub(1), total);
                hop_start.saturating_add((hop_end.saturating_sub(hop_start)) / 3)
            }
            ConnectionStage::Connecting | ConnectionStage::Forwarding => {
                resolve_hop_connection_progress(current.saturating_sub(1), total)
            }
            ConnectionStage::Error => resolve_hop_connection_progress(current, total),
        };
        Self {
            hop: current,
            total_hops: total,
            label,
            address,
            stage,
            detail,
            log_line,
            progress_percent,
        }
    }
}

/// Outcome emitted by SSH key authentication when a passphrase should be persisted
/// (user checked "Remember") or purged (a cached passphrase failed to decrypt).
#[derive(Debug, Clone)]
pub enum PassphraseOutcome {
    Remember {
        key_id: Option<String>,
        key_path: Option<String>,
        passphrase: Zeroizing<String>,
    },
    Purge {
        key_id: Option<String>,
        key_path: Option<String>,
    },
}

/// Unified asynchronous event emitted by any `TerminalTransport`.
#[derive(Debug, Clone)]
pub enum TransportEvent {
    Output(Bytes),
    /// Bytes still to be classified as file protocol or ordinary terminal text.
    FileTransferOutput(Bytes),
    Status(SessionStatus),
    ConnectionProgress(ConnectionProgressEvent),
    Prompt(AuthPrompt),
    /// Dismiss an active non-blocking prompt (such as `AuthPrompt::FidoTouch` / `FidoPrompt`)
    /// once hardware signing completes, fails, or is cancelled.
    ClearPrompt {
        request_id: String,
    },
    /// Persist or purge a remembered SSH key passphrase in the vault / default-key store.
    PassphraseOutcome(PassphraseOutcome),
    DistroDetected(String),
    CwdChanged(String),
    ServerStats(ServerStats),
    TelnetEchoMode {
        remote_echo: bool,
        local_echo: bool,
    },
    Exited(netcatty_domain::session_exit::SessionExit),
    Error(String),
}

// ---------------------------------------------------------------------------
// SSH / Proxy / Jump / Known Hosts DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SshAuthMethod {
    #[default]
    Auto,
    Password,
    Key,
    Certificate,
    Agent,
    KeyboardInteractive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKeyMaterial {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    pub label: String,
    /// PEM / OpenSSH private key content, if supplied inline.
    pub private_key_pem: Option<String>,
    /// Filesystem path to private key, if supplied by path.
    pub private_key_path: Option<PathBuf>,
    /// Optional OpenSSH certificate (`-cert.pub`) content.
    pub certificate_openssh: Option<String>,
    /// Optional saved passphrase (cleared on drop when moved to `Zeroizing`).
    pub passphrase: Option<String>,
}
impl From<netcatty_domain::models::SshKey> for SshKeyMaterial {
    fn from(key: netcatty_domain::models::SshKey) -> Self {
        let reference = key.source == netcatty_domain::models::KeySource::Reference;
        Self {
            key_id: Some(key.id),
            label: key.label,
            private_key_pem: (!reference && !key.private_key.is_empty()).then_some(key.private_key),
            private_key_path: key.file_path.filter(|_| reference).map(Into::into),
            certificate_openssh: key.certificate,
            passphrase: key.passphrase,
        }
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    Http,
    Socks5,
    OpenVpn,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyConfig {
    #[serde(rename = "type")]
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub command: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

/// Per-category SSH algorithm overrides matching Netcatty's `HostAlgorithmOverrides`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAlgorithmOverrides {
    pub kex: Option<Vec<String>>,
    pub cipher: Option<Vec<String>>,
    pub hmac: Option<Vec<String>>,
    pub server_host_key: Option<Vec<String>>,
    pub compress: Option<Vec<String>>,
}

/// Known host entry keyed by canonical `(hostname, port, key_type)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHostRecord {
    pub hostname: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint_sha256: String,
    pub public_key_openssh: String,
}

/// Policy for unknown host keys when no interactive UI prompt responder is attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostKeyPolicy {
    /// Ask via `TransportEvent::Prompt(AuthPrompt::HostKeyVerify { .. })` when unknown/changed.
    #[default]
    Prompt,
    /// Accept unknown keys automatically (still rejects mismatched known keys unless `AcceptAll`).
    AcceptNew,
    /// Accept any key (only for explicit testing / insecure mode).
    AcceptAll,
    /// Strict mode: reject any unknown or mismatched key without prompting.
    Strict,
}

/// Complete connection configuration for an SSH session (also used for jump hops & port-forward).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConnectConfig {
    #[serde(default)]
    pub terminal_charset: Option<String>,
    /// Frozen when the interactive terminal starts this attempt.
    #[serde(default)]
    pub input_compatibility: bool,
    /// Local vault owner of this dial target, including independently saved jump hosts.
    #[serde(skip)]
    pub vault_host_id: Option<String>,
    #[serde(skip)]
    pub vault_label: Option<String>,
    pub session_id: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    #[serde(default)]
    pub auth_method: SshAuthMethod,
    pub password: Option<String>,
    pub keys: Vec<SshKeyMaterial>,
    /// Optional `otpauth://totp/...` URI or base32 secret for TOTP auto-fill in keyboard-interactive.
    pub totp_secret: Option<String>,
    #[serde(default)]
    pub totp_auto_submit: Option<bool>,
    #[serde(default)]
    pub totp_prompt_pattern: Option<String>,
    pub use_ssh_agent: bool,
    #[serde(default)]
    pub requires_mfa: bool,
    #[serde(default)]
    pub identities_only: bool,
    #[serde(default)]
    pub identity_file_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_keys_to_agent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_keychain: Option<bool>,
    #[serde(default)]
    pub agent_public_keys: Vec<String>,
    #[serde(default)]
    pub identity_agent: Option<String>,
    pub agent_forwarding: bool,
    pub x11_forwarding: bool,
    /// Optional local X11 DISPLAY override (`host > settings > env DISPLAY`, SSH-06).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x11_display: Option<String>,
    /// Cached passphrases for default disk keys (`~/.ssh/id_*`, SSH-05).
    #[serde(default)]
    pub default_key_passphrases: netcatty_domain::default_key_passphrases::DefaultKeyPassphraseFile,
    pub proxy: Option<ProxyConfig>,
    /// Ordered outer-to-inner ProxyJump hops.
    pub jump_chain: Vec<SshConnectConfig>,
    pub legacy_algorithms: bool,
    pub skip_ecdsa_host_key: bool,
    pub algorithms: Option<HostAlgorithmOverrides>,
    /// Keepalive interval in seconds (`0` disables keepalive). Default: 30.
    pub keepalive_interval_secs: u32,
    /// Maximum unanswered keepalives before disconnect. Default: 10 (matching Electron, `10a-257`).
    pub keepalive_count_max: u32,
    /// Connect/handshake timeout in seconds. Default: 20.
    pub connect_timeout_secs: u64,
    #[serde(default = "default_auth_timeout")]
    pub auth_timeout_secs: u64,
    #[serde(default)]
    pub single_channel_ssh:bool,
    #[serde(default)]
    pub is_network_device: bool,
    #[serde(default)]
    pub sftp_sudo: bool,
    #[serde(default)]
    pub sftp_file_protocol: crate::scp_protocol::FileProtocolPreference,
    pub term: String,
    pub cols: u16,
    pub rows: u16,
    pub env: Vec<(String, String)>,
    pub startup_command: Option<String>,
    /// A command requested for this particular tab, e.g. attaching to tmux.
    /// Other startup commands are inherited from the saved host.
    #[serde(default)]
    pub startup_command_is_session_override: bool,
    #[serde(skip)]
    pub host_key_policy: HostKeyPolicy,
}

pub(super) fn default_auth_timeout() -> u64 { 120 }

impl Default for SshConnectConfig {
    fn default() -> Self {
        Self {
            terminal_charset: None,
            input_compatibility: false,
            vault_host_id: None,
            vault_label: None,
            session_id: uuid::Uuid::new_v4().to_string(),
            hostname: String::new(),
            port: 22,
            username: String::new(),
            auth_method: SshAuthMethod::Auto,
            password: None,
            keys: Vec::new(),
            totp_secret: None,
            totp_auto_submit: None,
            totp_prompt_pattern: None,
            use_ssh_agent: true,
            requires_mfa: false,
            identities_only: false,
            identity_file_paths: Vec::new(),
            add_keys_to_agent: None,
            use_keychain: None,
            agent_public_keys: Vec::new(),
            identity_agent: None,
            agent_forwarding: false,
            x11_forwarding: false,
            x11_display: None,
            default_key_passphrases: Default::default(),
            proxy: None,
            jump_chain: Vec::new(),
            legacy_algorithms: false,
            skip_ecdsa_host_key: false,
            algorithms: None,
            keepalive_interval_secs: 30,
            keepalive_count_max: 10,
            connect_timeout_secs: 20,
            auth_timeout_secs: default_auth_timeout(),
            single_channel_ssh:false,
            is_network_device: false,
            sftp_sudo: false,
            sftp_file_protocol: Default::default(),
            term: "xterm-256color".to_string(),
            cols: 80,
            rows: 24,
            env: Vec::new(),
            startup_command: None,
            startup_command_is_session_override: false,
            host_key_policy: HostKeyPolicy::Prompt,
        }
    }
}

// ---------------------------------------------------------------------------
// Local PTY / Mosh / Eternal Terminal DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalShellInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub args: Vec<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalPtyConfig {
    #[serde(skip)]
    pub launch_target: Option<netcatty_domain::models::settings::LocalLaunchTarget>,
    #[serde(default)]
    pub startup_command:Option<String>,
    /// Preserves the declared SSH host policy when localhost launches a local PTY.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_input_compatibility: Option<bool>,
    pub session_id: String,
    pub program: Option<String>,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    pub term: String,
}

impl Default for LocalPtyConfig {
    fn default() -> Self {
        Self {
            launch_target: None,
            startup_command:None,
            ssh_input_compatibility: None,
            session_id: uuid::Uuid::new_v4().to_string(),
            program: None,
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            cols: 80,
            rows: 24,
            term: "xterm-256color".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCwdGitInfo {
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    #[serde(default)]
    pub git_detached: bool,
    #[serde(default)]
    pub branches_available:bool,
    pub git_dirty: bool,
    pub changed_files: usize,
    pub worktree_root: Option<String>,
    pub branches: Vec<String>,
    pub additions: usize,
    pub deletions: usize,
    pub changes_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoshConfig {
    pub ssh: Option<Box<SshConnectConfig>>,
    pub session_id: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub mosh_binary: Option<String>,
    pub mosh_server_path: Option<String>,
    pub ssh_identity_file: Option<String>,
    pub extra_args: Vec<String>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EtConfig {
    #[serde(default)]
    pub jump_et_port:Option<u16>,
    pub ssh: Option<Box<SshConnectConfig>>,
    pub session_id: String,
    pub hostname: String,
    pub et_port: u16,
    pub ssh_port: Option<u16>,
    pub username: String,
    pub et_binary: Option<String>,
    pub extra_args: Vec<String>,
    pub cols: u16,
    pub rows: u16,
}

impl EtConfig {
    pub fn set_ssh_port(&mut self, port: u16) {
        self.ssh_port = Some(port);
        if let Some(ssh) = &mut self.ssh {
            ssh.port = port;
        }
    }
}

// ---------------------------------------------------------------------------
// SFTP & Transfer DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SftpEntryKind {
    File,
    Directory,
    Symlink,
}

pub use netcatty_domain::models::SftpFilenameEncoding;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SftpEntry {
    pub name: String,
    pub kind: SftpEntryKind,
    pub size: u64,
    pub modified_ms: TimestampMs,
    pub mode: u32,
    pub permissions: String,
    pub owner: Option<String>,
    pub group: Option<String>,
    /// Resolved target kind if `kind == Symlink`; `None` for broken symlinks or non-symlinks.
    pub link_target: Option<SftpEntryKind>,
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferDirection {
    Upload,
    Download,
    RemoteToRemote,
    LocalToLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransferState {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferCheckpoint {
    pub endpoint_fingerprint: String,
    pub source_path: String,
    pub dest_path: String,
    pub offset: u64,
    pub expected_size: Option<u64>,
    pub modified_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    pub transfer_id: EntityId,
    pub direction: TransferDirection,
    pub state: TransferState,
    pub source_path: String,
    pub dest_path: String,
    pub bytes_transferred: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_sec: u64,
    pub error: Option<String>,
    pub checkpoint: Option<TransferCheckpoint>,
}

// ---------------------------------------------------------------------------
// Port Forwarding DTOs
// ---------------------------------------------------------------------------


impl SshConnectConfig {
    pub fn set_login(&mut self, login: &netcatty_domain::ssh_login::SshLogin) {
        self.username = login.username.clone();
        let previous_agent = self.use_ssh_agent;
        self.agent_public_keys.clear();
        self.add_keys_to_agent = None;
        self.use_keychain = None;
        self.identities_only = false;
        self.use_ssh_agent = false;
        match &login.credential {
            netcatty_domain::ssh_login::LoginCredential::Password(password) => {
                self.auth_method = SshAuthMethod::Password;
                self.password = Some(password.clone());
                self.keys.clear();
            }
            netcatty_domain::ssh_login::LoginCredential::Key(key) => {
                self.auth_method = if key.certificate.is_some() {
                    SshAuthMethod::Certificate
                } else {
                    SshAuthMethod::Key
                };
                self.password = None;
                let host = netcatty_domain::models::Host {
                    identity_file_id: Some(key.id.clone()),
                    auth_method: Some(if self.auth_method == SshAuthMethod::Certificate { netcatty_domain::models::HostAuthMethod::Certificate } else { netcatty_domain::models::HostAuthMethod::Key }),
                    use_ssh_agent: Some(previous_agent),
                    ..Default::default()
                };
                let login = netcatty_domain::ssh_auth::resolve(&host, std::slice::from_ref(key.as_ref()), &[], false);
                let agent = netcatty_domain::ssh_auth::agent_selection(&host, &login);
                self.identities_only = agent.restricted;
                self.use_ssh_agent = agent.enabled;
                self.agent_public_keys = agent.public_keys;
                self.keys = vec![SshKeyMaterial::from(*key.clone())];
            }
        }
    }
}

#[cfg(test)]
mod ssh_connect_config_tests {
    use super::*;

    #[test]
    fn ssh_connect_config_defaults_keepalive_count_max_to_10_and_supports_identity_fields() {
        let cfg = SshConnectConfig::default();
        assert_eq!(cfg.keepalive_count_max, 10);
        assert!(cfg.identity_file_paths.is_empty());
        assert_eq!(cfg.add_keys_to_agent, None);
        assert_eq!(cfg.use_keychain, None);

        let mut custom = cfg;
        custom.identity_file_paths = vec!["~/.ssh/id_ed25519".into(), "~/.ssh/id_work".into()];
        custom.add_keys_to_agent = Some(true);
        custom.use_keychain = Some(true);
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("identityFilePaths"));
        assert!(json.contains("addKeysToAgent"));
        assert!(json.contains("useKeychain"));
        let decoded: SshConnectConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.keepalive_count_max, 10);
        assert_eq!(decoded.identity_file_paths, custom.identity_file_paths);
        assert_eq!(decoded.add_keys_to_agent, Some(true));
        assert_eq!(decoded.use_keychain, Some(true));
    }
}
