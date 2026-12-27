use super::*;

pub const DEFAULT_EXEC_MAX_BUFFER: usize = 10 * 1024 * 1024;
pub const PROCESS_LIST_MAX_BUFFER: usize = 64 * 1024 * 1024;
pub const LISTEN_PORTS_MAX_BUFFER: usize = 16 * 1024 * 1024;
pub const SERVICES_MAX_BUFFER: usize = 16 * 1024 * 1024;
pub const CLEAR_STARTUP_OUTPUT: &str = "printf '\\033[H\\033[2J\\033[3J';";
pub const NETCATTY_POPUP_HISTORY_MARKER: &str = "__NC_POPUP__";
pub const ERR_SINGLE_CHANNEL_BASTION: &str = "ERR_SINGLE_CHANNEL_BASTION";
pub const TMUX_ENV_TTL_MS: u64 = 60_000;

/// Normalize exec maxBuffer matching `execOnSession.cjs:normalizeExecMaxBuffer`.
pub fn normalize_exec_max_buffer(value: Option<usize>, fallback: usize) -> usize {
    match value {
        Some(v) if v > 0 => v,
        _ => fallback,
    }
}

/// True when `conn.exec` failed because the underlying transport/channel is gone
/// (`execConnHealth.cjs:isTransportExecError`).
pub fn is_transport_exec_error(message: &str) -> bool {
    let msg = message.to_ascii_lowercase();
    msg.contains("not connected")
        || msg.contains("connection lost")
        || msg.contains("socket hang up")
        || msg.contains("econnreset")
        || msg.contains("closed")
        || msg.contains("destroyed")
        || msg.contains("channel open failure")
        || msg.contains("unable to exec")
        || msg.contains("no response")
}

/// Per-session execution options matching `execOnSession.cjs`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionExecOptions {
    pub stdin: Option<String>,
    pub max_buffer: Option<usize>,
}

/// Structured command execution result matching official bridge shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeExecResult {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub pending: bool,
}

impl BridgeExecResult {
    pub fn ok(stdout: impl Into<String>, stderr: impl Into<String>, code: i32) -> Self {
        Self {
            success: true,
            stdout: stdout.into(),
            stderr: stderr.into(),
            code: Some(code),
            error: None,
            error_code: None,
            pending: false,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            stdout: String::new(),
            stderr: String::new(),
            code: Some(1),
            error: Some(msg.into()),
            error_code: None,
            pending: false,
        }
    }

    pub fn pending(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            stdout: String::new(),
            stderr: String::new(),
            code: None,
            error: Some(msg.into()),
            error_code: None,
            pending: true,
        }
    }

    pub fn is_successful_command(&self) -> bool {
        self.success && matches!(self.code, None | Some(0))
    }

    pub fn command_error(&self, fallback: &str) -> String {
        let stderr = self.stderr.trim();
        if !stderr.is_empty() {
            return stderr.to_string();
        }
        if let Some(err) = self.error.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return err.to_string();
        }
        fallback.to_string()
    }
}

/// Session metadata held alongside registered transports (`execOnSession.cjs`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionExecMeta {
    pub single_channel_ssh: bool,
    pub is_local: bool,
    /// `"linux"`, `"darwin"`, `"win32"`, or empty (auto from `cfg!`).
    pub platform: String,
    /// Explicit sudo autofill password saved for System Manager ONLY (never transport auth password).
    pub system_manager_sudo_password: Option<String>,
    /// True when a Mosh handshake is still in progress without companion SSH ready.
    pub mosh_handshake_pending: bool,
}

impl SessionExecMeta {
    pub fn effective_platform(&self) -> &str {
        if !self.platform.is_empty() {
            &self.platform
        } else if cfg!(target_os = "windows") {
            "win32"
        } else if cfg!(target_os = "macos") {
            "darwin"
        } else {
            "linux"
        }
    }

    pub fn is_local_windows(&self) -> bool {
        self.is_local && self.effective_platform() == "win32"
    }

    pub fn sudo_password(&self) -> Option<&str> {
        self.system_manager_sudo_password
            .as_deref()
            .filter(|s| !s.is_empty())
    }
}

/// Optional mock/custom executor hook for unit testing full async bridge flows
/// (including `stdin`, `timeout_ms`, `max_buffer`, multi-call sudo fallback, etc.).
pub type CustomExecFn = Arc<
    dyn Fn(
            String,
            String,
            u64,
            SessionExecOptions,
        ) -> Pin<Box<dyn Future<Output = BridgeExecResult> + Send>>
        + Send
        + Sync,
>;

pub(super) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ===========================================================================
// Shell Quoting & Sanitizers
// ===========================================================================

/// POSIX single-quote escaping matching `shQuote` across `tmuxEnv.cjs`/`dockerOps.cjs`/`containerRuntime.shared.cjs`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

pub fn sanitize_docker_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(64)
        .collect()
}

pub fn sanitize_container_name(name: &str) -> Option<String> {
    let trimmed: String = name.trim().chars().take(128).collect();
    if trimmed.is_empty() {
        return None;
    }
    let clean: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        .collect();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn sanitize_image_ref(raw: &str) -> Option<String> {
    let trimmed: String = raw.trim().chars().take(256).collect();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// `serviceOps.cjs:sanitizeUnitName`: `^[A-Za-z0-9:._@\\-]+$`, <= 256 chars.
pub fn sanitize_unit_name(name: &str) -> Option<String> {
    let trimmed: String = name.trim().chars().take(256).collect();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, ':' | '.' | '_' | '@' | '\\' | '-')
    }) {
        Some(trimmed)
    } else {
        None
    }
}

pub fn sanitize_tmux_session_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(64).collect())
}

pub(super) fn validate_identifier(val: &str, kind: &str) -> Result<(), TransportError> {
    if val.is_empty()
        || !val.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | ':' | '/')
        })
    {
        return Err(TransportError::Protocol(format!(
            "invalid {kind} identifier: '{val}'"
        )));
    }
    Ok(())
}

/// Popup shell dialect for interactive command builders (`containerRuntime.shared.cjs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PopupShell {
    #[default]
    Posix,
    Powershell,
    Cmd,
}

impl PopupShell {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s {
            Some("powershell") => Self::Powershell,
            Some("cmd") => Self::Cmd,
            _ => Self::Posix,
        }
    }
}

pub fn popup_history_prefix(shell: PopupShell) -> String {
    match shell {
        PopupShell::Powershell => format!("$__nc_popup='{NETCATTY_POPUP_HISTORY_MARKER}'; "),
        PopupShell::Cmd => format!("set \"{NETCATTY_POPUP_HISTORY_MARKER}=1\"& "),
        PopupShell::Posix => String::new(),
    }
}

pub fn is_safe_shell_arg(value: &str, shell: PopupShell) -> bool {
    if value.is_empty() || value.len() > 512 {
        return false;
    }
    if value.bytes().any(|b| b <= 31 || b == 127) {
        return false;
    }
    if shell == PopupShell::Cmd && (value.contains('%') || value.contains('!')) {
        return false;
    }
    true
}

pub fn quote_shell_arg(shell: PopupShell, value: &str) -> String {
    match shell {
        PopupShell::Cmd => format!("\"{}\"", value.replace('"', "\"\"")),
        PopupShell::Powershell => format!("'{}'", value.replace('\'', "''")),
        PopupShell::Posix => sh_quote(value),
    }
}

// ===========================================================================
// Extended Rich DTOs (Full Official Parity)
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerRuntime {
    Docker,
    Podman,
    Nerdctl,
}

impl ContainerRuntime {
    pub const ALL: &'static [Self] = &[Self::Docker, Self::Podman, Self::Nerdctl];

    pub fn from_str_or_default(s: Option<&str>) -> Self {
        match s {
            Some("podman") => Self::Podman,
            Some("nerdctl") => Self::Nerdctl,
            _ => Self::Docker,
        }
    }

    pub const fn binary(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
            Self::Nerdctl => "nerdctl",
        }
    }

    pub const fn as_source(self) -> ContainerSource {
        match self {
            Self::Docker => ContainerSource::Docker,
            Self::Podman => ContainerSource::Podman,
            Self::Nerdctl => ContainerSource::Nerdctl,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContainerSource {
    Docker,
    Podman,
    Nerdctl,
    Kubernetes,
}

impl ContainerSource {
    pub const ORDER: &'static [Self] = &[
        Self::Docker,
        Self::Podman,
        Self::Nerdctl,
        Self::Kubernetes,
    ];

    pub const fn as_runtime(self) -> Option<ContainerRuntime> {
        match self {
            Self::Docker => Some(ContainerRuntime::Docker),
            Self::Podman => Some(ContainerRuntime::Podman),
            Self::Nerdctl => Some(ContainerRuntime::Nerdctl),
            Self::Kubernetes => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
            Self::Nerdctl => "nerdctl",
            Self::Kubernetes => "kubernetes",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "docker" => Some(Self::Docker),
            "podman" => Some(Self::Podman),
            "nerdctl" => Some(Self::Nerdctl),
            "kubernetes" => Some(Self::Kubernetes),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerRuntimePreference {
    pub source: Option<ContainerSource>,
    pub engine: Option<ContainerRuntime>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeProbeResult {
    pub docker: bool,
    pub podman: bool,
    pub nerdctl: bool,
    pub kubernetes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedSystemCapabilities {
    pub target_os: String,
    pub distro: Option<String>,
    pub has_tmux: bool,
    pub has_docker: bool,
    pub has_podman: bool,
    pub has_nerdctl: bool,
    pub has_kubectl: bool,
    pub has_nvidia_smi: bool,
    pub has_npu_smi: bool,
    pub has_ss: bool,
    pub has_netstat: bool,
    pub has_lsof: bool,
    pub has_systemctl: bool,
    pub probed_at: u64,
}

impl ExtendedSystemCapabilities {
    pub fn to_legacy(&self) -> SystemCapabilities {
        SystemCapabilities {
            os: self.target_os.clone(),
            distro: self.distro.clone(),
            has_tmux: self.has_tmux,
            has_docker: self.has_docker || self.has_podman || self.has_nerdctl,
            has_systemd: self.has_systemctl,
            has_gpu: self.has_nvidia_smi || self.has_npu_smi,
            has_kubectl: self.has_kubectl,
            has_ss: self.has_ss || self.has_netstat || self.has_lsof,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub user: String,
    pub stat: String,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub rss_kb: u64,
    pub vsz_kb: u64,
    pub elapsed: String,
    pub command: String,
}

impl ExtendedProcessInfo {
    pub fn to_legacy(&self) -> ProcessInfo {
        ProcessInfo {
            pid: self.pid,
            ppid: self.ppid,
            user: self.user.clone(),
            cpu_percent: self.cpu_percent,
            mem_percent: self.mem_percent,
            rss_kb: self.rss_kb,
            state: self.stat.clone(),
            command: self.command.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichDockerContainerInfo {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
    pub state: String,
    pub ports: String,
    pub created_at: String,
}

impl RichDockerContainerInfo {
    pub fn to_legacy(&self) -> DockerContainerInfo {
        DockerContainerInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            image: self.image.clone(),
            state: self.state.clone(),
            status: self.status.clone(),
            ports: self.ports.clone(),
            created: self.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichDockerImageInfo {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created_at: String,
    pub digest: String,
    pub name: String,
}

impl RichDockerImageInfo {
    pub fn row_key(&self) -> String {
        format!("{}\0{}\0{}", self.id, self.repository, self.tag)
    }

    pub fn to_legacy(&self) -> DockerImageInfo {
        DockerImageInfo {
            id: self.id.clone(),
            repository: self.repository.clone(),
            tag: self.tag.clone(),
            size: self.size.clone(),
            created: self.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichDockerStatInfo {
    pub id: String,
    pub name: String,
    pub cpu_percent: f64,
    pub mem_usage: String,
    pub mem_percent: f64,
    pub net_io: String,
    pub block_io: String,
    pub pids: u64,
}

impl RichDockerStatInfo {
    pub fn to_legacy(&self) -> DockerContainerStats {
        DockerContainerStats {
            id: self.id.clone(),
            name: self.name.clone(),
            cpu_percent: format!("{:.2}%", self.cpu_percent),
            mem_usage: self.mem_usage.clone(),
            mem_percent: format!("{:.2}%", self.mem_percent),
            net_io: self.net_io.clone(),
            block_io: self.block_io.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RichDockerAction {
    Start,
    Stop,
    Restart,
    Remove,
    Pause,
    Unpause,
    Kill,
    Rename { new_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerImageAction {
    Pull {
        image_ref: String,
    },
    Remove {
        image_id: String,
        force: bool,
        repository: Option<String>,
        tag: Option<String>,
    },
    Prune {
        all: bool,
    },
    Tag {
        image_id: String,
        repository: String,
        tag: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeFailureMessage {
    pub key: String,
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KubeContextInfo {
    pub name: String,
    pub namespace: String,
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KubeContextsResult {
    pub contexts: Vec<KubeContextInfo>,
    pub current: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichKubectlPodInfo {
    pub name: String,
    pub namespace: String,
    pub status: String,
    pub ready: String,
    pub restarts: u32,
    pub age: String,
    pub node: Option<String>,
    pub containers: Vec<String>,
    pub shell_containers: Vec<String>,
}

impl RichKubectlPodInfo {
    pub fn to_legacy(&self) -> KubectlPodInfo {
        KubectlPodInfo {
            namespace: self.namespace.clone(),
            name: self.name.clone(),
            ready: self.ready.clone(),
            status: self.status.clone(),
            restarts: self.restarts,
            age: self.age.clone(),
            node: self.node.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KubectlOp {
    Contexts,
    Namespaces {
        context: String,
    },
    Pods {
        context: String,
        namespace: String,
    },
    Delete {
        context: String,
        namespace: String,
        pod: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KubectlOpOutput {
    pub success: bool,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub contexts: Option<KubeContextsResult>,
    pub namespaces: Option<Vec<String>>,
    pub pods: Option<Vec<RichKubectlPodInfo>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AcceleratorVendor {
    Ascend,
    Nvidia,
}

