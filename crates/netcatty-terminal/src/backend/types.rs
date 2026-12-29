use super::*;

/// Device-local host encoding choices. Only explicit toolbar actions save a
/// preference. Resolving a launch spec must not write back its defaults.
pub struct HostEncodingPreference {
    pub load: std::rc::Rc<dyn Fn(&str) -> Option<String>>,
    pub save: std::rc::Rc<dyn Fn(&str, Option<&str>, &str, &mut gpui_kit::App)>,
    pub blocked: fn(&mut gpui_kit::App),
}
impl gpui_kit::Global for HostEncodingPreference {}

pub struct ToolbarPreference {
    pub layout: crate::TerminalToolbarLayout,
    pub save: std::rc::Rc<dyn Fn(serde_json::Value, &mut gpui_kit::App)>,
    pub recording: std::rc::Rc<dyn Fn(&str, &gpui_kit::App) -> bool>,
    pub stop_recording: std::rc::Rc<dyn Fn(&str, &mut gpui_kit::Window, &mut gpui_kit::App)>,
    pub start_recording: std::rc::Rc<dyn Fn(&str, &mut gpui_kit::App)>,
}
impl gpui_kit::Global for ToolbarPreference {}



/// Explicitly allow typed input to reach password challenges across this profile's terminals.
pub struct BroadcastPasswordPreference {
    pub enabled: bool,
    pub save: std::rc::Rc<dyn Fn(bool) -> Result<(), String>>,
}

impl gpui_kit::Global for BroadcastPasswordPreference {}

/// All panes share visibility. Search terms and selections belong to the individual pane.
pub struct TerminalSearchPreference {
    pub open: bool,
    pub save: Option<std::rc::Rc<dyn Fn(bool)>>,
}

impl gpui_kit::Global for TerminalSearchPreference {}

#[derive(Default)]
pub struct TerminalComposePreference {
    pub open: bool,
    pub save: Option<std::rc::Rc<dyn Fn(bool)>>,
}

impl gpui_kit::Global for TerminalComposePreference {}

/// Connection lifecycle phase for a terminal session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionStatus {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
    Error,
}

/// Real transport connection stage matching `netcatty_transport::ConnectionStage` (#222)
/// and official `components/terminal/connectionTimeouts.ts` / `createTerminalSessionStarters.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalConnectionStage {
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

impl TerminalConnectionStage {
    /// Wire status string matching official `hasConnectionPassedTcpDial` (`connectionTimeouts.ts:57-63`).
    pub const fn as_wire_str(self) -> &'static str {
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

    /// True once TCP dial has succeeded and the session has moved into SSH auth/shell setup.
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

    /// Human-readable stage subtitle shown in `TerminalConnectionProgress`.
    pub const fn status_label(self) -> &'static str {
        match self {
            Self::Connecting => "Establishing connection...",
            Self::TcpConnected => "TCP connected, starting handshake...",
            Self::Authenticating => "Authenticating...",
            Self::AuthAttempt => "Trying authentication method...",
            Self::Authenticated => "Authenticated, opening session...",
            Self::Connected => "Connected",
            Self::Forwarding => "Opening jump tunnel...",
            Self::Shell => "Starting interactive shell...",
            Self::Error => "Connection failed",
        }
    }
}

/// Structured live connection progress event emitted by transports (`#222`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalConnectionProgress {
    /// 1-based current hop (`1` for direct connections).
    pub hop: u32,
    /// Total hops (`1` for direct, `> 1` for ProxyJump chains).
    pub total_hops: u32,
    /// Current hop label or hostname.
    pub label: String,
    /// Current hop `host:port` (IPv6 bracketed).
    pub address: String,
    /// Current transport stage.
    pub stage: TerminalConnectionStage,
    /// Optional stage detail (e.g. `"publickey"`, `"waiting for user input..."`, error text).
    pub detail: Option<String>,
    /// Official formatted log line appended to the connection log list.
    pub log_line: String,
    /// Monotonic hop/stage progress percent (`0..=100`).
    pub progress_percent: u8,
}

/// Jump-host chain progress snapshot rendered in `TerminalConnectionDialog` header
/// (`components/terminal/TerminalConnectionDialog.tsx:30-35`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainProgress {
    pub current_hop: u32,
    pub total_hops: u32,
    pub current_host_label: Option<String>,
    pub current_host_address: Option<String>,
}

/// Per-GPU telemetry entry matching `GpuDeviceStats` (`application/state/useServerStats.ts`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerGpuDeviceStats {
    pub index: u32,
    pub name: Option<String>,
    pub utilization: Option<f32>,
    pub memory_used_mb: Option<f32>,
    pub memory_total_mb: Option<f32>,
}

/// Top memory process entry rendered in the Memory HoverCard (`TerminalServerStats.tsx:257-282`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerTopProcess {
    pub mem_percent: f32,
    pub command: String,
}

pub use netcatty_domain::system_disk::MountedDiskInfo as ServerDiskMount;

/// Per-interface network rate rendered in the Network HoverCard (`TerminalServerStats.tsx:388-405`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerNetInterface {
    pub name: String,
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
}

/// Live server metrics displayed in the 32px `TerminalHostInfoTopbar` (`TerminalServerStats.tsx`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStats {
    pub fd_used: Option<u64>,
    pub fd_max: Option<u64>,
    pub cpu_percent: f32,
    #[serde(default)]
    pub cpu_pending: bool,
    #[serde(default)]
    pub cpu_cores: Option<u32>,
    #[serde(default)]
    pub cpu_per_core: Vec<f32>,
    #[serde(default)]
    pub gpu_percent: Option<f32>,
    #[serde(default)]
    pub gpu_name: Option<String>,
    #[serde(default)]
    pub gpu_mem_used_mb: Option<f32>,
    #[serde(default)]
    pub gpu_mem_total_mb: Option<f32>,
    #[serde(default)]
    pub gpus: Vec<ServerGpuDeviceStats>,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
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
    pub top_processes: Vec<ServerTopProcess>,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    #[serde(default)]
    pub disks: Vec<ServerDiskMount>,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    #[serde(default)]
    pub net_interfaces: Vec<ServerNetInterface>,
    #[serde(default)]
    pub latency_ms: Option<u32>,
    pub uptime_secs: u64,
    pub load_avg: [f32; 3],
    #[serde(default)]
    pub last_updated_ms: Option<u64>,
}

impl ServerStats {
    pub fn mem_percent(&self) -> f32 {
        if self.mem_total_bytes == 0 {
            0.0
        } else {
            (self.mem_used_bytes as f64 / self.mem_total_bytes as f64 * 100.0) as f32
        }
    }

    pub fn disk_percent(&self) -> f32 {
        if self.disk_total_bytes == 0 {
            0.0
        } else {
            (self.disk_used_bytes as f64 / self.disk_total_bytes as f64 * 100.0) as f32
        }
    }

    pub fn mem_used_gib(&self) -> f64 {
        self.mem_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn mem_total_gib(&self) -> f64 {
        self.mem_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn mem_buffers_gib(&self) -> f64 {
        self.mem_buffers_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn mem_cached_gib(&self) -> f64 {
        self.mem_cached_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn mem_free_gib(&self) -> f64 {
        let free = if self.mem_free_bytes > 0 {
            self.mem_free_bytes
        } else {
            self.mem_total_bytes
                .saturating_sub(self.mem_used_bytes)
                .saturating_sub(self.mem_buffers_bytes)
                .saturating_sub(self.mem_cached_bytes)
        };
        free as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn swap_used_gib(&self) -> f64 {
        self.swap_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn swap_total_gib(&self) -> f64 {
        self.swap_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn disk_used_gib(&self) -> f64 {
        self.disk_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn disk_total_gib(&self) -> f64 {
        self.disk_total_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
    }

    pub fn cpu_label(&self) -> String {
        if self.cpu_pending { "--".into() } else { format!("{:.0}%", self.cpu_percent) }
    }

    /// Compact inline summary shown in the host info topbar when width >= 760px.
    pub fn format_compact(&self) -> String {
        format!(
            "CPU {} · MEM {:.0}% · DISK {:.0}% · ↓{} ↑{}",
            self.cpu_label(),
            self.mem_percent(),
            self.disk_percent(),
            format_net_speed(self.net_rx_bytes_per_sec),
            format_net_speed(self.net_tx_bytes_per_sec),
        )
    }
}

/// Official `formatNetSpeed` (`components/terminal/terminalHelpers.ts:296-306`).
pub fn format_net_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec < 1024 {
        format!("{bytes_per_sec}B/s")
    } else if bytes_per_sec < 1024 * 1024 {
        format!("{:.1}K/s", bytes_per_sec as f64 / 1024.0)
    } else if bytes_per_sec < 1024 * 1024 * 1024 {
        format!("{:.1}M/s", bytes_per_sec as f64 / (1024.0 * 1024.0))
    } else {
        format!(
            "{:.1}G/s",
            bytes_per_sec as f64 / (1024.0 * 1024.0 * 1024.0)
        )
    }
}

/// Host key verification choice returned by `HostKeyVerifyModal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyDecision {
    AcceptOnce,
    AcceptAndSave,
    Reject,
}

/// Auth method selected inside `TerminalAuthDialog` (`components/terminal/TerminalAuthDialog.tsx:17`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalAuthMethod {
    #[default]
    Password,
    Key,
    Certificate,
}

/// Key / certificate option offered in `TerminalAuthDialog` (`04b-055`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAuthKeyOption {
    pub id: String,
    pub label: String,
    pub key_type: String,
    pub is_certificate: bool,
    pub passphrase: Option<String>,
}

/// Saved password identity option offered in `TerminalAuthDialog` (`#3475`, `04b-054`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAuthIdentityOption {
    pub id: String,
    pub label: String,
    pub username: String,
}

/// All 4 FIDO2 prompt kinds matching `components/FidoPromptModal.tsx:10` (`04b-076`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FidoPromptKind {
    Pin,
    Touch,
    Confirm,
    Recovery,
}

/// FIDO2 recovery reasons matching `components/FidoPromptModal.tsx:18` (`04b-079`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FidoRecoveryReason {
    DeviceUnavailable,
    Timeout,
    PinFailed,
    #[default]
    Failed,
}

/// Interactive prompt displayed as an overlay modal inside a terminal pane.
#[derive(Debug, Clone)]
pub enum TerminalPrompt {
    HostKeyVerify {
        hostname: String,
        port: u16,
        key_type: String,
        fingerprint_sha256: String,
        disputed: bool,
        previous_fingerprint: Option<String>,
        respond: async_channel::Sender<HostKeyDecision>,
    },
    Password {
        reason: netcatty_domain::ssh_login::LoginPromptReason,
        title: String,
        prompt: String,
        allow_remember: bool,
        hostname:String,
        port:u16,
        username:String,
        respond: async_channel::Sender<Option<netcatty_domain::ssh_login::SshLogin>>,
    },
    Passphrase {
        key_label: String,
        allow_remember: bool,
        respond: async_channel::Sender<Option<(String, bool)>>,
    },
    KeyboardInteractive {
        name: String,
        instructions: String,
        prompts: Vec<(String, bool)>,
        /// Computes a fresh code when the user chooses to fill a field.
        totp_suggestion: Option<netcatty_domain::totp::ManualTotp>,
        /// Optional saved host password prefilled into `first_password_prompt_index` (`04b-091`).
        saved_password: Option<String>,
        /// When present, allows "Remember password" and persists the submitted password to the target host (`04b-096`).
        save_password: Option<async_channel::Sender<String>>,
        respond: async_channel::Sender<Option<Vec<String>>>,
    },
    FidoTouch {
        message: String,
        cancel: async_channel::Sender<()>,
    },
    /// Full 4-kind FIDO2 prompt (`pin` / `touch` / `confirm` / `recovery`, `FidoPromptModal.tsx`).
    FidoPrompt {
        request_id: String,
        kind: FidoPromptKind,
        title: Option<String>,
        message: Option<String>,
        key_name: Option<String>,
        notification_only: bool,
        reason: FidoRecoveryReason,
        allow_password_fallback: bool,
        /// `Some(pin | "" | "retry" | "fallback")` on submit, `None` on cancel.
        respond: async_channel::Sender<Option<String>>,
    },
    MultilinePasteConfirm {
        id:u64,
        sensitive:bool,
        text: String,
        line_count: usize,
        char_count: usize,
    },
}

/// Events pushed from a backend transport into `TerminalEngine` / `TerminalSessionEntity`.
#[derive(Debug, Clone)]
pub enum TerminalByteEvent {
    Output { bytes: Bytes, received_at: std::time::Instant },
    LocalEcho(Bytes),
    TelnetEchoMode { remote_echo: bool, local_echo: bool },
    StartupReady { command: String, session_override: bool, delay_ms: u32 },
    StartupCancelled,
    Status(SessionStatus),
    ConnectionProgress(TerminalConnectionProgress),
    Distro(Option<String>),
    Stats(ServerStats),
    Title(String),
    Cwd(String),
    InitialLocalCwd(String),
    Prompt(TerminalPrompt),
    /// Dismiss an active FIDO touch/prompt modal once signing completes, fails, or is cancelled.
    ClearPrompt { request_id: String },
    Exited(netcatty_domain::session_exit::SessionExit),
    Error(String),
}

impl TerminalByteEvent {
    /// Stamp output at ingress, before rendering can be delayed by other windows.
    pub fn output(bytes: Bytes) -> Self {
        Self::Output { bytes, received_at: std::time::Instant::now() }
    }
}
