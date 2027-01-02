use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardKind {
    Local,
    Remote,
    Dynamic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardStatus {
    #[default]
    Inactive,
    Connecting,
    Active,
    Reconnecting,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortForwardRule {
    pub id: EntityId,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: PortForwardKind,
    pub bind_address: String,
    pub local_port: u16,
    pub remote_host: Option<String>,
    pub remote_port: Option<u16>,
    pub auto_reconnect: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortForwardRuntimeState {
    pub rule_id: EntityId,
    /// Process-local identity of the registered tunnel, never persisted.
    #[serde(skip)]
    pub generation: u64,
    pub status: PortForwardStatus,
    pub bound_port: Option<u16>,
    pub active_connections: u32,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Serial & Telnet DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialParity {
    #[default]
    None,
    Odd,
    Even,
    #[cfg(windows)]
    Mark,
    #[cfg(windows)]
    Space,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SerialStopBits {
    #[default]
    One,
    #[cfg(windows)]
    OneAndHalf,
    Two,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialFlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortInfo {
    pub port_name: String,
    pub port_type: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialConfig {
    #[serde(default)]
    pub terminal_charset: Option<String>,
    pub session_id: String,
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: SerialParity,
    pub stop_bits: SerialStopBits,
    pub flow_control: SerialFlowControl,
    pub local_echo: bool,
    pub byte_oriented_backspace: bool,
    #[serde(default)]
    pub line_mode: Option<bool>,
    #[serde(default)]
    pub backspace_behavior: Option<String>,
    #[serde(skip)]
    pub effective_backspace_ctrl_h: bool,
    pub auto_login_username: Option<String>,
    pub auto_login_password: Option<String>,
    #[serde(default)]
    pub startup_command: Option<String>,
    #[serde(default = "default_convert_lf_to_crlf")]
    pub convert_lf_to_crlf: bool,
    pub line_delay_ms: u64,
}

pub(super) fn default_convert_lf_to_crlf() -> bool {
    true
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self {
            terminal_charset: None,
            session_id: uuid::Uuid::new_v4().to_string(),
            port_name: String::new(),
            baud_rate: 115_200,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
            flow_control: SerialFlowControl::None,
            local_echo: false,
            byte_oriented_backspace: false,
            line_mode: None,
            backspace_behavior: None,
            effective_backspace_ctrl_h: false,
            auto_login_username: None,
            auto_login_password: None,
            startup_command: None,
            convert_lf_to_crlf: true,
            line_delay_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelnetConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openvpn: Option<ProxyConfig>,
    #[serde(default)]
    pub terminal_charset: Option<String>,
    pub session_id: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub term: String,
    pub cols: u16,
    pub rows: u16,
    pub connect_timeout_secs: u64,
    pub line_delay_ms: u64,
    #[serde(default)]
    pub startup_command: Option<String>,
    pub naws_debounce_ms: u64,
}

impl Default for TelnetConfig {
    fn default() -> Self {
        Self {
            openvpn: None,
            terminal_charset: None,
            session_id: uuid::Uuid::new_v4().to_string(),
            hostname: String::new(),
            port: 23,
            username: None,
            password: None,
            startup_command: None,
            term: "XTERM-256COLOR".to_string(),
            cols: 80,
            rows: 24,
            connect_timeout_secs: 10,
            line_delay_ms: 0,
            naws_debounce_ms: 50,
        }
    }
}

// ---------------------------------------------------------------------------
// System Manager DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemCapabilities {
    pub os: String,
    pub distro: Option<String>,
    pub has_tmux: bool,
    pub has_docker: bool,
    pub has_systemd: bool,
    pub has_gpu: bool,
    pub has_kubectl: bool,
    pub has_ss: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub user: String,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub rss_kb: u64,
    pub state: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxSessionInfo {
    pub name: String,
    pub windows: u32,
    pub attached: bool,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TmuxAction {
    NewSession { name: String },
    KillSession { name: String },
    RenameSession { name: String, new_name: String },
    AttachCommand { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainerInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub ports: String,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerImageInfo {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DockerContainerStats {
    pub id: String,
    pub name: String,
    pub cpu_percent: String,
    pub mem_usage: String,
    pub mem_percent: String,
    pub net_io: String,
    pub block_io: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockerAction {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningPortInfo {
    pub protocol: String,
    pub local_address: String,
    pub port: u16,
    pub pid: Option<u32>,
    pub process: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemdUnitInfo {
    pub unit: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemdAction {
    Start,
    Stop,
    Restart,
    Reload,
    Enable,
    Disable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuAcceleratorInfo {
    pub index: u32,
    pub vendor: String,
    pub name: String,
    pub utilization_percent: Option<f32>,
    pub memory_used_mb: Option<u64>,
    pub memory_total_mb: Option<u64>,
    pub temperature_c: Option<f32>,
    pub power_draw_w: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KubectlPodInfo {
    pub namespace: String,
    pub name: String,
    pub ready: String,
    pub status: String,
    pub restarts: u32,
    pub age: String,
    pub node: Option<String>,
}

// ---------------------------------------------------------------------------
// Remote Desktop (VNC / RDP) DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    /// Full-frame (`None`) or dirty rectangle `(x, y, w, h)` RGBA8888 pixel buffer.
    pub dirty_rect: Option<(u32, u32, u32, u32)>,
    pub pixels: Bytes,
    /// Original Tight JPEG bytes when the rectangle was not expanded only as RGBA.
    pub jpeg_passthrough: Option<Bytes>,
}

#[derive(Debug, Clone)]
pub struct ClipboardUploadProgress {
    pub name: String,
    pub count: usize,
    pub transferred: u64,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteClipboardFile {
    pub generation: u64,
    pub index: usize,
    pub name: String,
    pub size: Option<u64>,
    pub is_directory: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopMonitor {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
    pub scale_factor: u32,
}

#[derive(Debug, Clone, Default)]
pub struct VncCursor {
    pub width: u16,
    pub height: u16,
    pub hotspot_x: u16,
    pub hotspot_y: u16,
    pub rgba: Bytes,
}

#[derive(Debug, Clone, Default)]
pub struct DesktopNetworkStats {
    pub tls: bool,
    pub ssh_tunnel: bool,
    pub rtt_ms: Option<f64>,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub rx_bps: f64,
    pub tx_bps: f64,
}

#[derive(Debug, Clone)]
pub enum RemoteDesktopEvent {
    NetworkStats(DesktopNetworkStats),
    Cursor(VncCursor),
    /// IronRDP draws the pointer into the framebuffer or explicitly hides it.
    RdpPointerHidden(bool),
    MonitorLayout(Vec<DesktopMonitor>),
    ClipboardFiles(Vec<RemoteClipboardFile>),
    ClipboardUpload(ClipboardUploadProgress),
    Stage(String),
    /// Group all rectangles of an RFB FramebufferUpdate or a completed RDP graphics frame.
    /// Unmarked frames (e.g. RDP bitmap updates) have no such wire boundary.
    FrameBegin,
    Frame(RgbaFrame),
    FrameEnd,
    /// Signed 16-bit little-endian stereo PCM at 48 kHz.
    Audio(Bytes),
    Status(SessionStatus),
    ClipboardText(String),
    ClipboardImage(Bytes),
    /// One connection only. Never use a certificate decision for legacy security.
    StandardSecurityPrompt {
        hostname: String,
        port: u16,
        respond: async_channel::Sender<bool>,
    },
    CertificatePrompt {
        subject: String,
        fingerprint_sha256: String,
        respond: async_channel::Sender<bool>,
    },
    Resized {
        width: u32,
        height: u32,
    },
    AuthRejected(String),
    Error(String),
}

/// A live Tight encoding preference. A missing JPEG level forbids lossy encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VncEncoding {
    Host,
    Tight { jpeg: Option<u8>, compression: u8 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VncConfig {
    pub hostname: String,
    pub port: u16,
    #[serde(default)]
    pub username: Option<String>,
    pub password: Option<String>,
    pub shared: bool,
    pub view_only: bool,
    pub connect_timeout_secs: u64,
    #[serde(default)]
    pub accept_invalid_certs: bool,
    /// Optional Tight JPEG quality level (`0..=9`, maps to RFB pseudo-encoding `-32..-23`).
    #[serde(default)]
    pub quality_level: Option<u8>,
    /// Optional Tight zlib compression level (`0..=9`, maps to RFB pseudo-encoding `-256..-247`).
    #[serde(default)]
    pub compression_level: Option<u8>,
}

impl Default for VncConfig {
    fn default() -> Self {
        Self {
            hostname: String::new(),
            port: 5900,
            username: None,
            password: None,
            shared: true,
            view_only: false,
            connect_timeout_secs: 15,
            accept_invalid_certs: false,
            quality_level: None,
            compression_level: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RdpSecurityMode {
    /// NLA -> TLS -> Standard RDP negotiation (#13); legacy login requires approval.
    #[default]
    Auto,
    Nla,
    Tls,
    StandardRdp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RdpConfig {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[serde(skip)]
    pub negotiate_drives: bool,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[serde(skip)]
    pub drive_profile: Option<crate::remote_desktop::rdpdr_jail::session::DriveProfile>,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    #[serde(default="default_desktop_audio")]
    pub audio_enabled:bool,
    pub password: Option<String>,
    pub domain: Option<String>,
    pub width: u16,
    pub height: u16,
    pub color_depth: Option<u8>,
    #[serde(default)]
    pub desktop_scale_factor: u32,
    pub security: RdpSecurityMode,
    pub load_balance_info: Option<String>,
    pub alternate_shell: Option<String>,
    pub shell_working_dir: Option<String>,
    pub accept_invalid_certs: bool,
    #[serde(default)]
    pub windows_tls: bool,
    #[serde(default)]
    pub allow_legacy_tls: bool,
    #[serde(default)]
    pub prefer_rsa_key_exchange: bool,
    pub connect_timeout_secs: u64,
}

pub(super) fn default_desktop_audio()->bool{true}
impl Default for RdpConfig {
    fn default() -> Self {
        Self {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            negotiate_drives: false,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drive_profile: None,
            hostname: String::new(),
            port: 3389,
            username: String::new(),
            audio_enabled:true,
            password: None,
            domain: None,
            width: 1280,
            height: 800,
            color_depth: None,
            desktop_scale_factor: 100,
            security: RdpSecurityMode::Auto,
            load_balance_info: None,
            alternate_shell: None,
            shell_working_dir: None,
            accept_invalid_certs: false,
            windows_tls: false,
            allow_legacy_tls: false,
            prefer_rsa_key_exchange: false,
            connect_timeout_secs: 15,
        }
    }
}

// ---------------------------------------------------------------------------
// Cloud Sync DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudProviderKind {
    GithubGist,
    WebDav,
    S3,
    GoogleDrive,
    OneDrive,
    Plugin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAccountInfo {
    pub provider: CloudProviderKind,
    pub account_name: Option<String>,
    pub endpoint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncFileMeta {
    pub version: u64,
    pub updated_at: TimestampMs,
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    pub app_version: String,
    pub iv: String,
    pub salt: String,
    pub algorithm: String,
    pub kdf: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kdf_iterations: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_schema_version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncedFile {
    pub meta: SyncFileMeta,
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncObjectInfo {
    pub id: String,
    pub name: String,
    pub etag: Option<String>,
    pub size: Option<u64>,
    pub updated_at: Option<String>,
}

// ---------------------------------------------------------------------------
// AI & MCP DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiProviderKind {
    OpenAi,
    Anthropic,
    GoogleGemini,
    OpenAiCompatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiPermissionMode {
    Observer,
    #[default]
    Confirm,
    Auto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMessageFile {
    pub filename: String,
    pub media_type: String,
    pub base64_data: String,
}

impl AiMessageFile {
    /// Routine Catty turns send images directly. The selected document stays
    /// available to the chat's attachment reader.
    pub(crate) fn request_placeholder(&self, omit_images: bool) -> Option<String> {
        let image = self.media_type.starts_with("image/");
        if image && !omit_images {
            return None;
        }
        let name = if image || self.filename.is_empty() {
            String::new()
        } else {
            format!("filename={}, ", self.filename)
        };
        Some(format!(
            "[file attachment omitted to keep the AI request small: {name}mediaType={}, {} chars]",
            self.media_type, self.base64_data.len()
        ))
    }
}

/// A matched, previously completed read-only call in the current chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStoredExchange {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    pub result: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMessage {
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub exchanges: Vec<AiStoredExchange>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub provider_continuation: Option<serde_json::Value>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub files: Vec<AiMessageFile>,
    pub role: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiToolSpec {
    pub name: String,
    pub description: String,
    pub parameters_schema: serde_json::Value,
    #[serde(default)]
    pub is_write_tool: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiContextBudget {
    pub provider_id: String,
    pub context_window: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiResponsesConfig {
    /// The producer identity persisted in each message's providerContinuation.
    pub source: serde_json::Value,
    pub explicit_reasoning_effort: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAnthropicHistory {
    pub source: serde_json::Value,
    /// A durable summary changed the prefix to which prior signatures are bound.
    pub strip_signed_history: bool,
    #[serde(default)]
    pub require_signed_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTurnRequest {
    /// User-entered text of a sidebar turn, before inline attachment references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_goal: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub anthropic_history: Option<AiAnthropicHistory>,
    /// Original providerContinuation.source identity when this request uses the stateless Responses API.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub responses_config: Option<AiResponsesConfig>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub context_budget: Option<AiContextBudget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<netcatty_domain::model_reasoning::Reasoning>,
    pub provider: AiProviderKind,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub system_prompt: Option<String>,
    pub messages: Vec<AiMessage>,
    pub tools: Vec<AiToolSpec>,
    pub permission_mode: AiPermissionMode,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub max_steps: Option<u32>,
    pub idle_timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_timeout_secs: Option<u64>,
    #[serde(default)]
    pub extra_headers: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelInfo {
    pub id: String,
    pub name: String,
    pub provider: AiProviderKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexUserInputOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexUserInputQuestion {
    pub id: String,
    #[serde(default)]
    pub header: Option<String>,
    pub question: String,
    #[serde(default)]
    pub options: Vec<CodexUserInputOption>,
    #[serde(default)]
    pub is_other: bool,
    #[serde(default)]
    pub is_secret: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationFieldOption {
    pub key: String,
    pub label: String,
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationField {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    pub field_type: String,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub options: Vec<ElicitationFieldOption>,
    #[serde(default)]
    pub min_length: Option<usize>,
    #[serde(default)]
    pub max_length: Option<usize>,
    #[serde(default)]
    pub minimum: Option<f64>,
    #[serde(default)]
    pub maximum: Option<f64>,
    #[serde(default)]
    pub min_items: Option<usize>,
    #[serde(default)]
    pub max_items: Option<usize>,
    #[serde(default)]
    pub default_value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Debug, Clone)]
pub enum AiStreamChunk {
    ProviderContinuation(serde_json::Value),
    CompactionStatus(Option<&'static str>),
    /// Pending estimate, replaced on retry. Only publish once ContextDelta arrives.
    ContextSnapshot { input: u64, window: u64 },
    ContextDelta { estimated: u64, tool_step: bool },
    TextDelta(String),
    ReasoningDelta(String),
    ToolCall {
        id: String,
        name: String,
        arguments_json: String,
    },
    ToolApprovalRequired {
        tool_call_id: String,
        tool_name: String,
        arguments_json: String,
        respond: async_channel::Sender<bool>,
    },
    CodexUserInputRequired {
        interaction_id: String,
        questions: Vec<CodexUserInputQuestion>,
        auto_resolution_ms: Option<u64>,
        respond: async_channel::Sender<HashMap<String, Vec<String>>>,
    },
    CodexUserInputExpired(String),
    /// The native agent has advertised steering for the active turn.
    NativeSteerReady(tokio::sync::mpsc::Sender<crate::external_agent::ExternalSteerRequest>),
    /// Open a new assistant segment without acknowledging the pending input.
    NativeReplyStarted,
    /// Local display text acknowledged by the agent for the active native turn.
    /// The chat acknowledges delivery after applying it to the reply.
    NativeSteerAccepted {
        text: String,
        delivery: async_channel::Sender<bool>,
    },
    CodebuddyElicitationCompleted(String),
    CodebuddyElicitationRequired {
        elicitation_id: String,
        source: Option<String>,
        message: Option<String>,
        fields: Vec<ElicitationField>,
        respond: async_channel::Sender<(
            ElicitationAction,
            Option<serde_json::Map<String, serde_json::Value>>,
        )>,
    },
    ToolResult {
        tool_call_id: String,
        output: String,
        is_error: bool,
    },
    StepBudgetExhausted {
        steps_completed: u32,
        active_jobs: Vec<String>,
    },
    TurnStart {
        turn_id: String,
    },
    ModelCallStart {
        step: u32,
    },
    StepEnd {
        step: u32,
        input_tokens: u64,
        output_tokens: u64,
    },
    Activity(netcatty_domain::agent_activity::AgentActivity),
    Performance {
        duration_ms: u64,
        steps: u32,
    },
    TurnEnd {
        turn_id: String,
        ok: bool,
    },
    Usage { turn:netcatty_domain::agent_activity::AgentUsage, step_input_tokens:u64 },
    Done,
    /// The active Catty request failed local input-budget validation; no model request was made.
    UserInputRejected,
    /// The provider explicitly stopped at its output limit; the partial reply is retained.
    OutputLimitReached,
    /// An error reported inside an otherwise open provider stream. Later text can still arrive.
    MessageError(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolSpec {
    pub server: String,
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "lowercase")]
pub enum McpServerConfig {
    Stdio {
        name: String,
        command: String,
        args: Vec<String>,
        env: HashMap<String, String>,
    },
    Http {
        name: String,
        url: String,
        headers: HashMap<String, String>,
    },
}

// ---------------------------------------------------------------------------
// Plugin Host DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginPermission {
    VaultRead,
    VaultWrite,
    TerminalRead,
    TerminalExec,
    SftpRead,
    SftpWrite,
    NetworkHttp,
    UiRender,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifestSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub entry: String,
    pub enabled: bool,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub views: Vec<String>,
    #[serde(flatten)]
    pub extras: BTreeMap<String, serde_json::Value>,
}
