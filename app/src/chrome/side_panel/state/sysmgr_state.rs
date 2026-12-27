use super::*;

#[derive(Debug, Clone, PartialEq)]
pub struct SystemOverviewMetrics {
    pub hostname: String,
    pub os_label: String,
    pub kernel: String,
    pub uptime: String,
    pub cpu_pct: f32,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub disk_pct: f32,
    pub load_avg: String,
    pub net_rx_mbps: f32,
    pub net_tx_mbps: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub user: String,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub mem_mb: u32,
    pub rss_kb: u64,
    pub vsz_kb: u64,
    pub elapsed: String,
    pub state: String,
}

/// Stable display order of a polled list (`components/systemManager/listStable.ts`
/// `useStableListOrder`): the rows are re-sorted only when the sort token or the membership
/// changes; while both are unchanged the last order is kept even when the polled values move.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StableProcessOrder {
    pub(super) order: Vec<u32>,
    pub(super) token: String,
}

impl StableProcessOrder {
    pub fn apply(
        &mut self,
        rows: &mut Vec<&ProcessRow>,
        token: &str,
        compare: impl Fn(&ProcessRow, &ProcessRow) -> std::cmp::Ordering,
    ) {
        if token == self.token && rows.len() == self.order.len() {
            if rows.iter().map(|row| row.pid).eq(self.order.iter().copied()) {
                return;
            }
            let mut by_pid: std::collections::HashMap<_, _> =
                rows.iter().map(|row| (row.pid, *row)).collect();
            if let Some(ordered) = self.order.iter().map(|pid| by_pid.remove(pid)).collect::<Option<Vec<_>>>() {
                *rows = ordered;
                return;
            }
        }
        rows.sort_by(|a, b| compare(a, b));
        self.order = rows.iter().map(|row| row.pid).collect();
        self.token = token.to_owned();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmuxSessionRow {
    pub name: String,
    pub windows: u32,
    pub attached: bool,
    pub created: String,
    pub activity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TmuxPrompt {
    NewSession,
    RenameSession(String),
    DetachSession(String),
    KillSession(String),
    NewWindow(String),
    RenameWindow(String, u32, String),
    KillWindow(String, u32, String),
}

impl TmuxPrompt {
    pub fn session(&self) -> Option<&str> {
        match self {
            Self::NewSession => None,
            Self::RenameSession(s) | Self::DetachSession(s) | Self::KillSession(s) |
            Self::NewWindow(s) | Self::RenameWindow(s, ..) | Self::KillWindow(s, ..) => Some(s),
        }
    }
    pub fn initial_text(&self) -> Option<&str> {
        match self {
            Self::NewSession | Self::NewWindow(_) => Some(""),
            Self::RenameSession(n) | Self::RenameWindow(_, _, n) => Some(n),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmuxDetails {
    pub updated: Option<std::time::Instant>,
    pub reload: bool,
    pub request: uuid::Uuid,
    pub summary: TmuxSessionRow,
    pub loading: bool,
    pub windows: Vec<netcatty_transport::system_manager::TmuxWindowInfo>,
    pub clients: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerContainerRow {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
    pub state: String,
    pub ports: String,
    pub running: bool,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuDeviceRow {
    pub index: u8,
    pub name: String,
    pub util_pct: u8,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
    pub temp_c: u8,
    pub power_w: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortEndpoint {
    pub saved_rule: Option<String>,
    pub local: u16,
    pub address: String,
    pub connecting: bool,
    pub rule_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningPortRow {
    pub proto: String,
    pub bind_addr: String,
    pub port: u16,
    pub process: String,
    pub pid: u32,
    pub forwarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardEditor {
    pub id: uuid::Uuid,
    pub attempt: uuid::Uuid,
    pub row: ListeningPortRow,
    pub host_id: String,
    pub host_label: String,
    pub local: u16,
    pub bind: String,
    pub busy: bool,
    pub validation: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemServiceRow {
    pub unit: String,
    pub description: String,
    pub active_state: String,
    pub sub_state: String,
    pub scope: netcatty_transport::system_manager::ServiceScope,
    pub active: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KubePodRow {
    pub namespace: String,
    pub name: String,
    pub ready: String,
    pub status: String,
    pub restarts: u32,
    pub age: String,
    pub node: String,
    pub containers: Vec<String>,
    pub shell_containers: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemSessionState {
    #[default]
    Connected,
    NoSession,
    Connecting,
    Unsupported,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemDockerContainerOp {
    Start,
    Stop,
    Restart,
    Pause,
    Unpause,
    Kill,
    Remove,
}

impl SystemDockerContainerOp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Pause => "pause",
            Self::Unpause => "unpause",
            Self::Kill => "kill",
            Self::Remove => "rm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemKubePodOp {
    Shell,
    Logs,
    Describe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemConfirmAction {
    SignalProcess {
        pid: u32,
        signal: &'static str,
    },
    ServiceAction {
        unit: String,
        scope: netcatty_transport::system_manager::ServiceScope,
        action: netcatty_transport::types::SystemdAction,
    },
    DockerContainer {
        container_id: String,
        container_name: String,
        action: SystemDockerContainerOp,
    },
    DockerRemoveImage {
        image_id: String,
        repository: String,
        tag: String,
        label: String,
    },
    DockerPruneImages {
        all: bool,
    },
    KubeDeletePod {
        pod_name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemKubeContainerPicker {
    pub pod_name: String,
    pub action: SystemKubePodOp,
    pub containers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContainerInspectRecord {
    pub request: Option<uuid::Uuid>,
    pub updated_at: Option<std::time::Instant>,
    pub loading: bool,
    pub summary_json: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessFilter {
    All,
    Running,
}

impl ProcessFilter {
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSortField {
    Cpu,
    Mem,
    Pid,
    Command,
    User,
}

impl ProcessSortField {
    pub const ALL: &'static [Self] = &[
        Self::Cpu,
        Self::Mem,
        Self::Pid,
        Self::Command,
        Self::User,
    ];

    /// i18n key of the sort chip label (`systemManager.processes.sort.*`).
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Cpu => "systemManager.processes.sort.cpu",
            Self::Mem => "systemManager.processes.sort.mem",
            Self::Pid => "systemManager.processes.sort.pid",
            Self::Command => "systemManager.processes.sort.command",
            Self::User => "systemManager.processes.sort.user",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortsFilter {
    All,
    Tcp,
    Udp,
}

impl PortsFilter {
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicesFilter {
    All,
    Running,
    Failed,
    Inactive,
}

impl ServicesFilter {
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::Failed => "Failed",
            Self::Inactive => "Inactive",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerSubTab {
    Containers,
    Images,
}

impl DockerSubTab {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Containers => "Containers",
            Self::Images => "Images",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerFilter {
    All,
    Running,
    Stopped,
    Paused,
}

impl DockerFilter {
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::Paused => "Paused",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerRuntimeKind {
    Docker,
    Podman,
    Nerdctl,
    Kubernetes,
}

impl DockerRuntimeKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
            Self::Nerdctl => "nerdctl",
            Self::Kubernetes => "Kubernetes",
        }
    }

    pub const fn to_container_runtime(
        self,
    ) -> Option<netcatty_transport::system_manager::ContainerRuntime> {
        use netcatty_transport::system_manager::ContainerRuntime;
        match self {
            Self::Docker => Some(ContainerRuntime::Docker),
            Self::Podman => Some(ContainerRuntime::Podman),
            Self::Nerdctl => Some(ContainerRuntime::Nerdctl),
            Self::Kubernetes => None,
        }
    }

    pub const fn from_container_source(
        src: netcatty_transport::system_manager::ContainerSource,
    ) -> Self {
        use netcatty_transport::system_manager::ContainerSource;
        match src {
            ContainerSource::Docker => Self::Docker,
            ContainerSource::Podman => Self::Podman,
            ContainerSource::Nerdctl => Self::Nerdctl,
            ContainerSource::Kubernetes => Self::Kubernetes,
        }
    }

    pub const fn to_container_source(
        self,
    ) -> netcatty_transport::system_manager::ContainerSource {
        use netcatty_transport::system_manager::ContainerSource;
        match self {
            Self::Docker => ContainerSource::Docker,
            Self::Podman => ContainerSource::Podman,
            Self::Nerdctl => ContainerSource::Nerdctl,
            Self::Kubernetes => ContainerSource::Kubernetes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerImageRow {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created: String,
}

pub type ImageKey = (String, String, String);

impl DockerImageRow {
    pub fn key(&self) -> ImageKey {
        (self.id.clone(), self.repository.clone(), self.tag.clone())
    }

    pub fn display_name(&self) -> String {
        match (self.repository.is_empty(), self.tag.is_empty()) {
            (false, false) => format!("{}:{}", self.repository, self.tag),
            (false, true) => self.repository.clone(),
            (true, false) => self.tag.clone(),
            (true, true) => self.id.clone(),
        }
    }

    pub fn subtitle(&self) -> String {
        let mut text = format!("{} · {}", self.id.chars().take(12).collect::<String>(), self.size);
        if !self.created.is_empty() {
            text.push_str(" · ");
            text.push_str(&self.created);
        }
        text
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SystemWorkspaceHost {
    pub label: String,
    pub username: String,
    pub hostname: String,
    pub port: u16,
    pub distro: Option<String>,
    pub protocol: String,
    pub custom_icon: Option<IconName>,
    pub custom_color_hex: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SystemManagerPanelState {
    pub active_tab: SystemManagerTab,
    pub tab_overflow_open: bool,
    pub tab_layout: serde_json::Value,
    // Electron keeps the chosen tab while a different host's capabilities are being probed.
    pub tab_awaiting_capability: Option<SystemManagerTab>,
    pub tab_customize: Option<(gpui_kit::Point<Pixels>, Option<usize>)>,
    pub loaded: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub filter_query: String,
    pub process_filter: ProcessFilter,
    pub process_sort: ProcessSortField,
    pub process_sort_asc: bool,
    pub selected_pid: Option<u32>,
    /// Display order of the Processes list (`listStable.ts` `useStableListOrder`).
    pub process_order: std::rc::Rc<std::cell::RefCell<StableProcessOrder>>,
    pub ports_filter: PortsFilter,
    pub services_filter: ServicesFilter,
    pub docker_sub_tab: DockerSubTab,
    pub docker_filter: DockerFilter,
    pub docker_runtime: DockerRuntimeKind,
    pub expanded_container_id: Option<String>,
    pub panel_bounds: std::rc::Rc<std::cell::Cell<Option<gpui_kit::Bounds<gpui_kit::Pixels>>>>,
    pub tmux_snippet_mode: bool,
    pub tmux_snippets: Vec<crate::chrome::vault::snippets::SnippetItem>,
    pub tmux_selected_snippet: Option<String>,
    pub tmux_prefetch: Option<(uuid::Uuid, Vec<TmuxSessionRow>)>,
    pub tmux_poll: Option<uuid::Uuid>,
    pub tmux_prompt: Option<TmuxPrompt>,
    pub tmux_busy: HashSet<String>,
    pub tmux_action_errors: HashMap<String, String>,
    pub expanded_tmux: HashSet<String>,
    pub tmux_details: HashMap<String, TmuxDetails>,
    pub tmux_version: Option<String>,
    pub tmux_error: Option<String>,
    pub source_attempt: Option<uuid::Uuid>,
    pub refresh_request: Option<uuid::Uuid>,
    pub cpu_history: Vec<f32>,
    pub mem_history: Vec<f32>,
    pub disk_history: Vec<f32>,
    pub net_history: Vec<f32>,
    pub overview: SystemOverviewMetrics,
    pub processes: Vec<ProcessRow>,
    pub tmux_sessions: Vec<TmuxSessionRow>,
    pub docker_containers: Vec<DockerContainerRow>,
    pub docker_images: Vec<DockerImageRow>,
    pub gpu_devices: Vec<GpuDeviceRow>,
    pub listening_ports: Vec<ListeningPortRow>,
    pub services: Vec<SystemServiceRow>,
    pub kube_pods: Vec<KubePodRow>,
    pub session_state: SystemSessionState,
    pub capabilities: Option<netcatty_transport::system_manager::ExtendedSystemCapabilities>,
    pub host_device_type: Option<String>,
    pub host_distro: Option<String>,
    pub workspace_host: Option<SystemWorkspaceHost>,
    pub overview_has_session: bool,
    pub local_session: bool,
    pub host_os: Option<String>,
    pub detected_container_sources: Vec<DockerRuntimeKind>,
    pub kube_contexts: Vec<String>,
    pub kube_context: Option<String>,
    pub kube_namespaces: Vec<String>,
    pub kube_namespace: Option<String>,
    pub kube_scope_error: Option<String>,
    pub confirm_action: Option<SystemConfirmAction>,
    pub confirm_busy: bool,
    pub renice_pid: Option<u32>,
    pub renice_busy: bool,
    pub kube_container_picker: Option<SystemKubeContainerPicker>,
    pub pending_container_action: Option<(String, SystemDockerContainerOp)>,
    pub container_panel_mounted: bool,
    pub image_inspect: HashMap<ImageKey, ContainerInspectRecord>,
    pub selected_image: Option<ImageKey>,
    pub image_raw: bool,
    pub image_tag_target: Option<ImageKey>,
    pub image_request: Option<uuid::Uuid>,
    pub container_inspect: HashMap<String, ContainerInspectRecord>,
    pub container_stats: HashMap<String, netcatty_transport::system_manager::RichDockerStatInfo>,
    pub action_error: Option<String>,
    pub process_action_error: Option<String>,
    pub list_refreshing: bool,
    pub can_forward_ports: bool,
    pub port_endpoints: HashMap<(String, String, u16), PortEndpoint>,
    pub forward_editor: Option<ForwardEditor>,
    pub stopping_ports: std::collections::HashSet<String>,
    pub starting_ports: std::collections::HashSet<String>,
    pub docker_error: Option<String>,
    pub images_error: Option<String>,
    pub kube_error: Option<String>,
    pub ports_error: Option<String>,
    pub services_error: Option<String>,
    pub processes_error: Option<String>,
}

impl Default for SystemManagerPanelState {
    fn default() -> Self {
        Self {
            active_tab: SystemManagerTab::Overview,
            tab_overflow_open: false,
            tab_layout: serde_json::Value::Null,
            tab_awaiting_capability: None,
            tab_customize: None,
            loaded: false,
            loading: false,
            error: None,
            filter_query: String::new(),
            process_filter: ProcessFilter::All,
            process_sort: ProcessSortField::Cpu,
            process_sort_asc: false,
            selected_pid: None,
            process_order: Default::default(),
            ports_filter: PortsFilter::All,
            services_filter: ServicesFilter::All,
            docker_sub_tab: DockerSubTab::Containers,
            docker_filter: DockerFilter::All,
            docker_runtime: DockerRuntimeKind::Docker,
            expanded_container_id: None,
            panel_bounds: Default::default(),
            tmux_snippet_mode: false,
            tmux_snippets: Vec::new(),
            tmux_selected_snippet: None,
            tmux_prefetch: None,
            tmux_poll: None,
            tmux_prompt: None,
            tmux_busy: HashSet::new(),
            tmux_action_errors: HashMap::new(),
            expanded_tmux: HashSet::new(),
            tmux_details: HashMap::new(),
            tmux_version: None,
            tmux_error: None,
            source_attempt: None,
            refresh_request: None,
            cpu_history: Vec::new(),
            mem_history: Vec::new(),
            disk_history: Vec::new(),
            net_history: Vec::new(),
            overview: SystemOverviewMetrics {
                hostname: String::new(),
                os_label: String::new(),
                kernel: String::new(),
                uptime: String::new(),
                cpu_pct: 0.0,
                mem_used_gb: 0.0,
                mem_total_gb: 0.0,
                disk_pct: 0.0,
                load_avg: String::new(),
                net_rx_mbps: 0.0,
                net_tx_mbps: 0.0,
            },
            processes: Vec::new(),
            tmux_sessions: Vec::new(),
            docker_containers: Vec::new(),
            docker_images: Vec::new(),
            gpu_devices: Vec::new(),
            listening_ports: Vec::new(),
            services: Vec::new(),
            kube_pods: Vec::new(),
            session_state: SystemSessionState::Connected,
            capabilities: None,
            host_device_type: None,
            host_distro: None,
            workspace_host: None,
            overview_has_session: false,
            local_session: false,
            host_os: None,
            detected_container_sources: Vec::new(),
            kube_contexts: Vec::new(),
            kube_context: None,
            kube_namespaces: Vec::new(),
            kube_namespace: None,
            kube_scope_error: None,
            confirm_action: None,
            confirm_busy: false,
            renice_pid: None,
            renice_busy: false,
            kube_container_picker: None,
            pending_container_action: None,
            container_panel_mounted: false,
            image_inspect: HashMap::new(),
            selected_image: None,
            image_raw: false,
            image_tag_target: None,
            image_request: None,
            container_inspect: HashMap::new(),
            container_stats: HashMap::new(),
            action_error: None,
            process_action_error: None,
            list_refreshing: false,
            can_forward_ports: false,
            port_endpoints: HashMap::new(),
            forward_editor: None,
            stopping_ports: Default::default(),
            starting_ports: Default::default(),
            docker_error: None,
            images_error: None,
            kube_error: None,
            ports_error: None,
            services_error: None,
            processes_error: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Tool 8: Notes Quick Panel
// ---------------------------------------------------------------------------

