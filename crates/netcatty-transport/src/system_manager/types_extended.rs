use super::*;

impl AcceleratorVendor {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ascend => "ascend",
            Self::Nvidia => "nvidia",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceleratorDeviceInfo {
    pub vendor: AcceleratorVendor,
    pub index: u32,
    pub uuid: String,
    pub name: String,
    pub utilization_percent: Option<f64>,
    pub memory_used_mb: Option<f64>,
    pub memory_total_mb: Option<f64>,
    pub temperature_c: Option<f64>,
    pub power_draw_w: Option<f64>,
    pub power_limit_w: Option<f64>,
    pub fan_percent: Option<f64>,
    pub driver_version: Option<String>,
    pub health: Option<String>,
}

impl AcceleratorDeviceInfo {
    pub fn to_legacy(&self) -> GpuAcceleratorInfo {
        GpuAcceleratorInfo {
            index: self.index,
            vendor: match self.vendor {
                AcceleratorVendor::Nvidia => "nvidia".to_string(),
                AcceleratorVendor::Ascend => "ascend".to_string(),
            },
            name: self.name.clone(),
            utilization_percent: self.utilization_percent.map(|v| v as f32),
            memory_used_mb: self.memory_used_mb.map(|v| v.round().max(0.0) as u64),
            memory_total_mb: self.memory_total_mb.map(|v| v.round().max(0.0) as u64),
            temperature_c: self.temperature_c.map(|v| v as f32),
            power_draw_w: self.power_draw_w.map(|v| v as f32),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceleratorProcessInfo {
    pub vendor: AcceleratorVendor,
    pub gpu_index: u32,
    pub pid: u32,
    pub process_name: String,
    pub memory_used_mb: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceleratorSnapshot {
    pub devices: Vec<AcceleratorDeviceInfo>,
    pub processes: Vec<AcceleratorProcessInfo>,
    pub nvidia_driver_version: Option<String>,
    pub probed_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichListeningPortInfo {
    pub id: String,
    pub protocol: String,
    pub address: String,
    pub port: u16,
    pub pid: Option<u32>,
    pub process_name: String,
}

impl RichListeningPortInfo {
    pub fn to_legacy(&self) -> ListeningPortInfo {
        ListeningPortInfo {
            protocol: self.protocol.clone(),
            local_address: self.address.clone(),
            port: self.port,
            pid: self.pid,
            process: if self.process_name.is_empty() {
                None
            } else {
                Some(self.process_name.clone())
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceScope {
    System,
    User,
}

impl ServiceScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichSystemdUnitInfo {
    pub name: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub description: String,
    pub scope: ServiceScope,
}

impl RichSystemdUnitInfo {
    pub fn to_legacy(&self) -> SystemdUnitInfo {
        SystemdUnitInfo {
            unit: self.name.clone(),
            load_state: self.load_state.clone(),
            active_state: self.active_state.clone(),
            sub_state: self.sub_state.clone(),
            description: self.description.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxVersion {
    pub raw: String,
    pub major: u32,
    pub minor: u32,
    pub patch: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TmuxDetectInfo {
    pub version: TmuxVersion,
    pub binary: String,
    pub sockets: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) struct CachedTmuxEnv {
    pub(super) version: TmuxVersion,
    pub(super) binary: String,
    pub(super) sockets: Vec<String>,
    pub(super) preferred_socket: Option<String>,
    pub(super) detected_at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RichTmuxSessionInfo {
    pub name: String,
    pub windows: u32,
    pub attached: bool,
    pub created: i64,
    pub activity: String,
    pub group: String,
}

impl RichTmuxSessionInfo {
    pub fn to_legacy(&self) -> TmuxSessionInfo {
        TmuxSessionInfo {
            name: self.name.clone(),
            windows: self.windows,
            attached: self.attached,
            created: if self.created > 0 {
                self.created.to_string()
            } else {
                String::new()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxWindowInfo {
    pub index: u32,
    pub name: String,
    pub panes: u32,
    pub active: bool,
    pub layout: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxWindowAllRow {
    pub session: String,
    pub window: TmuxWindowInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxPaneInfo {
    pub index: u32,
    pub title: String,
    pub command: String,
    pub active: bool,
    pub pid: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxClientInfo {
    pub name: String,
    pub tty: String,
    pub activity: String,
    pub session: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxQueryDebug {
    pub last_output: String,
    pub tried: Vec<String>,
    pub sockets: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxListSessionsOutput {
    pub success: bool,
    pub sessions: Vec<RichTmuxSessionInfo>,
    pub tmux_version: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxListWindowsOutput {
    pub success: bool,
    pub windows: Vec<TmuxWindowInfo>,
    pub error: Option<String>,
    pub debug: Option<TmuxQueryDebug>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmuxListPanesOutput {
    pub success: bool,
    pub panes: Vec<TmuxPaneInfo>,
    pub error: Option<String>,
    pub debug: Option<TmuxQueryDebug>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TmuxSplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RichTmuxAction {
    KillSession {
        session_name: String,
    },
    RenameSession {
        session_name: String,
        new_name: String,
    },
    DetachSession {
        session_name: String,
    },
    CreateWindow {
        session_name: String,
        window_name: Option<String>,
    },
    KillWindow {
        session_name: String,
        window_index: u32,
    },
    RenameWindow {
        session_name: String,
        window_index: u32,
        new_name: String,
    },
    KillPane {
        session_name: String,
        window_index: u32,
        pane_index: u32,
    },
    SplitPane {
        session_name: String,
        window_index: u32,
        pane_index: Option<u32>,
        direction: TmuxSplitDirection,
    },
    SendKeys {
        session_name: String,
        window_index: u32,
        pane_index: u32,
        keys: String,
        enter: bool,
    },
    SelectWindow {
        session_name: String,
        window_index: u32,
    },
    KillServer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOpOutput<T> {
    pub success: bool,
    pub data: Option<T>,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub pending: bool,
}

impl<T> RuntimeOpOutput<T> {
    pub fn ok(data: T) -> Self {
        Self {
            success: true,
            data: Some(data),
            error: None,
            error_code: None,
            pending: false,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            data: None,
            error: Some(msg.into()),
            error_code: None,
            pending: false,
        }
    }

    pub fn error_code(code: impl Into<String>) -> Self {
        Self {
            success: false,
            data: None,
            error: None,
            error_code: Some(code.into()),
            pending: false,
        }
    }

    pub fn from_failure(res: &BridgeExecResult) -> Self {
        let error = res.error.clone().filter(|s| !s.is_empty());
        let error_code = res.error_code.clone().filter(|s| !s.is_empty());
        let fallback_error = if error.is_none() && error_code.is_none() {
            Some("command failed".to_string())
        } else {
            error
        };
        Self {
            success: false,
            data: None,
            error: fallback_error,
            error_code,
            pending: res.pending,
        }
    }
}

// ===========================================================================
// Collector Scripts (Exact Official Parity)
// ===========================================================================

pub fn nerdctl_usable_clause(mark_command: &str) -> String {
    format!(
        "if command -v nerdctl >/dev/null 2>&1; then \
         _nc_nerdctl_err=$( {{ if command -v timeout >/dev/null 2>&1; then timeout 3 nerdctl info; else nerdctl info; fi; }} 2>&1 >/dev/null ); \
         _nc_nerdctl_code=$?; \
         if [ \"$_nc_nerdctl_code\" -eq 0 ] || printf \"%s\\n\" \"$_nc_nerdctl_err\" | grep -i \"permission denied\" >/dev/null 2>&1; then \
         {mark_command}; fi; fi; "
    )
}

pub fn capability_script_posix() -> String {
    let nerdctl = nerdctl_usable_clause("printf \"%s\\n\" __NC_NERDCTL__=1");
    format!(
        "exec sh -c '\
         printf \"%s\\n\" \"__NC_OS__=$(uname -s)\"; \
         if [ -f /etc/os-release ]; then grep \"^ID=\" /etc/os-release | head -n 1; fi; \
         command -v tmux >/dev/null 2>&1 && printf \"%s\\n\" __NC_TMUX__=1; \
         command -v docker >/dev/null 2>&1 && printf \"%s\\n\" __NC_DOCKER__=1; \
         command -v podman >/dev/null 2>&1 && printf \"%s\\n\" __NC_PODMAN__=1; \
         {nerdctl}\
         command -v kubectl >/dev/null 2>&1 && printf \"%s\\n\" __NC_KUBECTL__=1; \
         command -v nvidia-smi >/dev/null 2>&1 && printf \"%s\\n\" __NC_NVIDIA_SMI__=1; \
         command -v npu-smi >/dev/null 2>&1 && printf \"%s\\n\" __NC_NPU_SMI__=1; \
         command -v ss >/dev/null 2>&1 && printf \"%s\\n\" __NC_SS__=1; \
         command -v netstat >/dev/null 2>&1 && printf \"%s\\n\" __NC_NETSTAT__=1; \
         command -v lsof >/dev/null 2>&1 && printf \"%s\\n\" __NC_LSOF__=1; \
         command -v systemctl >/dev/null 2>&1 && printf \"%s\\n\" __NC_SYSTEMCTL__=1\
         '"
    )
}

pub const CAPABILITY_SCRIPT_WINDOWS: &str = "\
Write-Output \"__NC_OS__=Windows\"; \
if (Get-Command tmux -ErrorAction SilentlyContinue) { Write-Output '__NC_TMUX__=1' }; \
docker info 2>$null; if ($LASTEXITCODE -eq 0) { Write-Output '__NC_DOCKER__=1' }; \
if (Get-Command podman -ErrorAction SilentlyContinue) { Write-Output '__NC_PODMAN__=1' }; \
if (Get-Command nerdctl -ErrorAction SilentlyContinue) { nerdctl info 2>$null; if ($LASTEXITCODE -eq 0) { Write-Output '__NC_NERDCTL__=1' } }; \
if (Get-Command kubectl -ErrorAction SilentlyContinue) { Write-Output '__NC_KUBECTL__=1' }; \
if (Get-Command nvidia-smi -ErrorAction SilentlyContinue) { Write-Output '__NC_NVIDIA_SMI__=1' }; \
if (Get-Command npu-smi -ErrorAction SilentlyContinue) { Write-Output '__NC_NPU_SMI__=1' }; \
Write-Output '__NC_NETSTAT__=1'; \
if (Get-Command ss -ErrorAction SilentlyContinue) { Write-Output '__NC_SS__=1' }; \
if (Get-Command lsof -ErrorAction SilentlyContinue) { Write-Output '__NC_LSOF__=1' }; \
if (Get-Command systemctl -ErrorAction SilentlyContinue) { Write-Output '__NC_SYSTEMCTL__=1' }";

pub const PROCESS_LIST_SCRIPT_POSIX: &str = "exec sh -c 'ps -eo pid= -o ppid= -o user= -o stat= -o pcpu= -o pmem= -o rss= -o vsz= -o etime= -o args= 2>/dev/null || top -b -n 1 2>/dev/null || ps ww 2>/dev/null || ps 2>/dev/null'";

pub const PROCESS_LIST_SCRIPT_WINDOWS: &str = "Get-CimInstance Win32_Process | Sort-Object KernelModeTime -Descending | Select-Object ProcessId,ParentProcessId,Name,WorkingSetSize | ConvertTo-Json -Compress";

pub const NVIDIA_GPU_QUERY: &str = "nvidia-smi --query-gpu=index,uuid,name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,power.limit,fan.speed,driver_version --format=csv,noheader,nounits";
pub const NVIDIA_PROCESS_QUERY: &str = "nvidia-smi --query-compute-apps=gpu_uuid,pid,process_name,used_gpu_memory --format=csv,noheader,nounits";

pub fn accelerator_collect_script_posix() -> String {
    let inner = format!(
        "printf \"%s\\n\" \"__NC_ACCEL_BEGIN__\"; \
         if command -v nvidia-smi >/dev/null 2>&1; then \
         printf \"%s\\n\" \"__NC_NVIDIA_DEVICES__\"; \
         {NVIDIA_GPU_QUERY} 2>/dev/null || true; \
         printf \"%s\\n\" \"__NC_NVIDIA_PROCESSES__\"; \
         {NVIDIA_PROCESS_QUERY} 2>/dev/null || true; \
         fi; \
         if command -v npu-smi >/dev/null 2>&1; then \
         printf \"%s\\n\" \"__NC_NPU_BEGIN__\"; \
         ids=$(npu-smi info -l 2>/dev/null | sed -n 's/^[[:space:]]*NPU ID[[:space:]]*:[[:space:]]*\\([0-9][0-9]*\\).*/\\1/p'); \
         if [ -z \"$ids\" ]; then \
         ids=$(npu-smi info -m 2>/dev/null | awk 'NR>1 && $1 ~ /^[0-9]+$/ {{print $1}}' | sort -nu); \
         fi; \
         if [ -n \"$ids\" ]; then \
         for id in $ids; do \
         printf \"%s\\n\" \"__NC_NPU_DEVICE__=$id\"; \
         npu-smi info -t board -i \"$id\" 2>/dev/null || true; \
         npu-smi info -t common -i \"$id\" 2>/dev/null || true; \
         npu-smi info -t usages -i \"$id\" 2>/dev/null || true; \
         npu-smi info -t memory -i \"$id\" 2>/dev/null || true; \
         done; \
         fi; \
         printf \"%s\\n\" \"__NC_NPU_INFO__\"; \
         npu-smi info 2>/dev/null || true; \
         printf \"%s\\n\" \"__NC_NPU_PROCS__\"; \
         npu-smi info -t proc-mem 2>/dev/null || true; \
         printf \"%s\\n\" \"__NC_NPU_END__\"; \
         fi; \
         printf \"%s\\n\" \"__NC_ACCEL_END__\""
    );
    format!("exec sh -c {}", serde_json::to_string(&inner).unwrap())
}

pub fn accelerator_collect_script_windows() -> String {
    format!(
        "Write-Output \"__NC_ACCEL_BEGIN__\"; \
         if (Get-Command nvidia-smi -ErrorAction SilentlyContinue) {{ \
         Write-Output \"__NC_NVIDIA_DEVICES__\"; \
         {NVIDIA_GPU_QUERY} 2>$null; \
         Write-Output \"__NC_NVIDIA_PROCESSES__\"; \
         {NVIDIA_PROCESS_QUERY} 2>$null; \
         }}; \
         if (Get-Command npu-smi -ErrorAction SilentlyContinue) {{ \
         Write-Output \"__NC_NPU_BEGIN__\"; \
         Write-Output \"__NC_NPU_INFO__\"; \
         npu-smi info 2>$null; \
         Write-Output \"__NC_NPU_PROCS__\"; \
         npu-smi info -t proc-mem 2>$null; \
         Write-Output \"__NC_NPU_END__\"; \
         }}; \
         Write-Output \"__NC_ACCEL_END__\""
    )
}

pub fn listen_ports_script_posix() -> String {
    let inner = concat!(
        "printf \"%s\\n\" \"__NC_PORTS_BEGIN__\"; ",
        "if command -v ss >/dev/null 2>&1; then ",
        "printf \"%s\\n\" \"__NC_SS__\"; ",
        "ss -H -tulnp 2>/dev/null || ss -tulnp 2>/dev/null || true; ",
        "fi; ",
        "if command -v netstat >/dev/null 2>&1; then ",
        "printf \"%s\\n\" \"__NC_NETSTAT__\"; ",
        "if netstat -lntup 2>/dev/null; then :; ",
        "elif netstat -lntp 2>/dev/null; then ",
        "netstat -lnup 2>/dev/null || true; ",
        "elif netstat -anv -p tcp >/dev/null 2>&1; then ",
        "netstat -anv -p tcp 2>/dev/null | grep -i LISTEN || true; ",
        "netstat -anv -p udp 2>/dev/null || true; ",
        "else ",
        "netstat -anp 2>/dev/null | grep -Ei 'LISTEN|^udp' || netstat -an 2>/dev/null | grep -Ei 'LISTEN|^udp' || true; ",
        "fi; ",
        "fi; ",
        "if command -v lsof >/dev/null 2>&1; then ",
        "printf \"%s\\n\" \"__NC_LSOF__\"; ",
        "lsof -nP -iTCP -sTCP:LISTEN 2>/dev/null || true; ",
        "lsof -nP -iUDP -sUDP:Idle 2>/dev/null || true; ",
        "fi; ",
        "printf \"%s\\n\" \"__NC_PORTS_END__\""
    );
    format!("exec sh -c {}", serde_json::to_string(inner).unwrap())
}

pub const LISTEN_PORTS_SCRIPT_WINDOWS: &str = concat!(
    "Write-Output \"__NC_PORTS_BEGIN__\"; ",
    "Write-Output \"__NC_WIN__\"; ",
    "$rows = @(); ",
    "$rows += @(Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | ",
    "Select-Object LocalAddress,LocalPort,OwningProcess,@{Name='Protocol';Expression={'tcp'}}); ",
    "$rows += @(Get-NetUDPEndpoint -ErrorAction SilentlyContinue | Where-Object { ",
    "$a = [string]$_.LocalAddress; ",
    "$wildcard = ($a -eq '0.0.0.0' -or $a -eq '::' -or $a -eq '*'); ",
    "$loopback = ($a -eq '127.0.0.1' -or $a -eq '::1'); ",
    "if ($wildcard -or $loopback) { $true } else { $_.LocalPort -lt 49152 } ",
    "} | Select-Object LocalAddress,LocalPort,OwningProcess,@{Name='Protocol';Expression={'udp'}}); ",
    "if ($rows.Count -gt 0) { $rows | ConvertTo-Json -Compress } else { Write-Output '[]' }; ",
    "Write-Output \"__NC_PORTS_END__\""
);

pub fn list_services_script_posix() -> String {
    let inner = concat!(
        "printf \"%s\\n\" \"__NC_SERVICES_BEGIN__\"; ",
        "if command -v systemctl >/dev/null 2>&1; then ",
        "printf \"%s\\n\" \"__NC_SYSTEM__\"; ",
        "systemctl list-units --type=service --all --no-pager --no-legend --plain 2>/dev/null ",
        "|| systemctl list-units --type=service --all --no-pager --no-legend 2>/dev/null ",
        "|| true; ",
        "printf \"%s\\n\" \"__NC_USER__\"; ",
        "systemctl --user list-units --type=service --all --no-pager --no-legend --plain 2>/dev/null ",
        "|| systemctl --user list-units --type=service --all --no-pager --no-legend 2>/dev/null ",
        "|| true; ",
        "fi; ",
        "printf \"%s\\n\" \"__NC_SERVICES_END__\""
    );
    format!("exec sh -c {}", serde_json::to_string(inner).unwrap())
}

pub const TMUX_DETECT_SCRIPT: &str = concat!(
    "uid=$(id -u 2>/dev/null || echo 0); ",
    "echo \"__TMUX_VERSION__=$(tmux -V 2>/dev/null || true)\"; ",
    "echo \"__TMUX_BIN__=$(command -v tmux 2>/dev/null || which tmux 2>/dev/null || true)\"; ",
    "for d in \"${TMUX_TMPDIR:-/tmp}/tmux-$uid\" \"/tmp/tmux-$uid\"; do; ",
    "[ -d \"$d\" ] || continue; ",
    "for s in \"$d\"/*; do [ -S \"$s\" ] && echo \"__SOCKET__=$s\"; done; ",
    "done"
);

pub const TMUX_LIST_WINDOWS_FMT: &str =
    "#{window_index}\\t#{window_name}\\t#{window_panes}\\t#{window_active}\\t#{window_layout}";
pub const TMUX_LIST_ALL_WINDOWS_FMT: &str =
    "#{session_name}\\t#{window_index}\\t#{window_name}\\t#{window_panes}\\t#{window_active}\\t#{window_layout}";
pub const TMUX_LIST_PANES_FMT: &str =
    "#{pane_index}\\t#{pane_title}\\t#{pane_current_command}\\t#{pane_active}\\t#{pane_pid}\\t#{pane_width}\\t#{pane_height}";
pub const TMUX_LIST_CLIENTS_FMT: &str =
    "#{client_name}\\t#{client_tty}\\t#{client_activity}\\t#{client_session}";

// ===========================================================================
pub(super) fn monitor_stat_gate() -> &'static crate::shared_stats::SharedStats<BridgeExecResult> {
    static GATE: std::sync::OnceLock<crate::shared_stats::SharedStats<BridgeExecResult>> =
        std::sync::OnceLock::new();
    GATE.get_or_init(crate::shared_stats::SharedStats::new)
}

// DefaultSystemManagerService (Serialized Per-Session Queue + Full Ops)
// ===========================================================================

/// Default implementation of `SystemManagerService` dispatching structured shell
/// probes over registered `TerminalTransport` sessions with per-session FIFO
/// serialization, single-channel bastion guard, and full official bridge APIs.
#[derive(Default)]
pub struct DefaultSystemManagerService {
    pub(super) sessions: RwLock<HashMap<String, Arc<dyn TerminalTransport>>>,
    pub(super) session_meta: RwLock<HashMap<String, SessionExecMeta>>,
    pub(super) docker_auth: tokio::sync::Mutex<()>,
    pub(super) exec_queues: RwLock<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    pub(super) tmux_env_cache: RwLock<HashMap<String, CachedTmuxEnv>>,
    pub(super) custom_exec: RwLock<Option<CustomExecFn>>,
}
