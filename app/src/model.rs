//! Chrome fixtures, protocol definitions, vault state models, and measured
//! layout constants from official Netcatty (`netcatty-ref`).

/// Measured layout constants from `netcatty-ref`:
/// - `TopTabs.tsx`: `h-9` (36px), tabs `h-7` (28px), left padding `76px` on macOS
///   non-fullscreen and `12px` on Linux/Windows/fullscreen (`TopTabs.tsx:1158`).
/// - `terminalHostTreeStore.ts`: `TERMINAL_HOST_TREE_DEFAULT_WIDTH = 220`.
/// - `TerminalHostTreeToolbar.tsx`: `h-9` (36px), icon buttons `h-6 w-6` (24px).
/// - `SftpPaneTreeNode.tsx`: `TREE_ROW_HEIGHT = 28`.
/// - `VaultView.tsx`: sidebar `208px` (collapsed `56px`), `HostTreeView.tsx`: 40px rows.
pub const TOP_TABS_HEIGHT: f32 = 36.0;
pub const TOP_TAB_HEIGHT: f32 = 28.0;
pub const TOP_TABS_LEFT_PADDING: f32 = 12.0;
pub const TOP_TABS_MAC_LEFT_PADDING: f32 = 76.0;
pub const TOP_TAB_MIN_WIDTH: f32 = 140.0;
pub const TOP_TAB_MAX_WIDTH: f32 = 220.0;

pub const HOST_TREE_DEFAULT_WIDTH: f32 = 220.0;
pub const HOST_TREE_TOOLBAR_HEIGHT: f32 = 36.0;
pub const HOST_TREE_ROW_HEIGHT: f32 = 28.0;
pub const HOST_TREE_INDENT_STEP: f32 = 16.0;

pub const TERMINAL_TOPBAR_HEIGHT: f32 = 36.0;

pub const VAULT_NAV_WIDTH_KEY: &str = "netcatty_vault_sidebar_width_v1";
pub const VAULT_NAV_COLLAPSED_KEY: &str = "netcatty_vault_sidebar_collapsed_v1";
pub const VAULT_SIDEBAR_DEFAULT_WIDTH: f32 = 208.0;
pub const VAULT_SIDEBAR_COLLAPSED_WIDTH: f32 = 56.0;
pub const VAULT_SIDEBAR_LABEL_THRESHOLD: f32 = 132.0;
pub const VAULT_TREE_ROW_HEIGHT: f32 = 40.0;
pub const VAULT_GRID_CARD_HEIGHT: f32 = 68.0;
pub const VAULT_LIST_ROW_HEIGHT: f32 = 56.0;
pub const VAULT_HOST_ASIDE_WIDTH: f32 = 420.0;
#[allow(dead_code)]
pub const VAULT_LOCAL_SHELL_ASIDE_WIDTH: f32 = 380.0;

/// Official special root tab IDs (`activeTabId === 'vault' | 'sftp'`).
pub const VAULT_TAB_ID: &str = "vault";
pub const SFTP_TAB_ID: &str = "sftp";

pub use netcatty_ui::protocol_visuals::HostProtocol;

/// Official vault host collection modes (`useStoredViewMode(..., "grid")`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all="lowercase")]
pub enum VaultViewMode {
    Grid,
    List,
    Tree,
}

impl Default for VaultViewMode {
    fn default() -> Self {
        Self::Grid
    }
}

/// Official vault left-sidebar sections (`VaultView.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultNavSection {
    Hosts,
    Keychain,
    Proxies,
    PortForwarding,
    Scripts,
    Notes,
    KnownHosts,
    Logs,
}

impl VaultNavSection {
    pub const ALL: &[Self] = &[
        Self::Hosts,
        Self::Keychain,
        Self::Proxies,
        Self::PortForwarding,
        Self::Scripts,
        Self::Notes,
        Self::KnownHosts,
        Self::Logs,
    ];

    /// Official English strings from `application/i18n/locales/en/core.ts`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hosts => "Hosts",
            Self::Keychain => "Keychain",
            Self::Proxies => "Proxies",
            Self::PortForwarding => "Port Forwarding",
            Self::Scripts => "Scripts",
            Self::Notes => "Notes",
            Self::KnownHosts => "Known Hosts",
            Self::Logs => "Logs",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Hosts => "hosts",
            Self::Keychain => "keys",
            Self::Proxies => "proxies",
            Self::PortForwarding => "port",
            Self::Scripts => "snippets",
            Self::Notes => "notes",
            Self::KnownHosts => "knownhosts",
            Self::Logs => "logs",
        }
    }
}

/// Official vault host sort modes (`components/ui/sort-dropdown.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all="lowercase")]
pub enum VaultSortMode {
    Manual,
    Az,
    Za,
    Newest,
    Oldest,
    Group,
    Ip,
}

impl Default for VaultSortMode { fn default() -> Self { Self::Manual } }

impl VaultSortMode {
    pub const ALL: &[Self] = &[
        Self::Manual,
        Self::Az,
        Self::Za,
        Self::Newest,
        Self::Oldest,
        Self::Group,
        Self::Ip,
    ];

    /// Official English strings from `application/i18n/locales/en/core.ts`.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual order",
            Self::Az => "A-z",
            Self::Za => "Z-a",
            Self::Newest => "Newest to oldest",
            Self::Oldest => "Oldest to newest",
            Self::Group => "By group",
            Self::Ip => "By IP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkTabKind {
    Log,
    Ssh,
    Local,
    Rdp,
    Vnc,
}

impl WorkTabKind {
    /// Map a vault host protocol into the right session chrome kind
    /// (mirrors `isRemoteDesktopProtocol` routing in `TerminalLayerSupport.tsx`).
    pub const fn from_protocol(protocol: HostProtocol) -> Self {
        match protocol {
            HostProtocol::Rdp => Self::Rdp,
            HostProtocol::Vnc => Self::Vnc,
            HostProtocol::Local => Self::Local,
            HostProtocol::Ssh
            | HostProtocol::Mosh
            | HostProtocol::Et
            | HostProtocol::Telnet
            | HostProtocol::Plugin
            | HostProtocol::Serial => Self::Ssh,
        }
    }

    pub const fn remote_desktop_protocol(self) -> Option<HostProtocol> {
        match self {
            Self::Rdp => Some(HostProtocol::Rdp),
            Self::Vnc => Some(HostProtocol::Vnc),
            _ => None,
        }
    }
}

/// Official session connection status (`TerminalSession['status']` in `TopTabItems.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SessionStatus {
    Connected,
    Connecting,
    Disconnected,
}

impl From<netcatty_terminal::SessionStatus> for SessionStatus {
    fn from(status: netcatty_terminal::SessionStatus) -> Self {
        use netcatty_terminal::SessionStatus as Live;
        match status {
            Live::Connected => Self::Connected,
            Live::Connecting | Live::Reconnecting => Self::Connecting,
            Live::Disconnected | Live::Error => Self::Disconnected,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkTabItem {
    pub id: String,
    pub title: String,
    pub kind: WorkTabKind,
    pub distro: Option<String>,
    pub host_id: Option<String>,
    pub address: Option<String>,
    pub status: SessionStatus,
}

impl WorkTabItem {
    pub const fn is_connected(&self) -> bool {
        matches!(self.status, SessionStatus::Connected)
    }
}

#[derive(Debug, Clone)]
pub struct HostEntry {
    pub vault_index: usize,
    pub notes: Option<String>,
    pub avatar: Option<netcatty_terminal::distro_avatar::HostAvatarOverride>,
    pub id: String,
    pub label: String,
    pub hostname: String,
    pub username: String,
    pub port: u16,
    pub distro: String,
    pub protocol: HostProtocol,
    pub domain: Option<String>,
    pub local_shell_name: Option<String>,
    pub tags: Vec<String>,
    pub group: Option<String>,
    pub companion_rdp: bool,
    pub companion_vnc: bool,
    pub created_at: u64,
}

impl HostEntry {
    /// Row subtitle shared by vault cards (`getVaultHostRowSubtitle` in `domain/localShellHost.ts`).
    pub fn vault_card_subtitle(&self) -> String {
        match self.protocol {
            HostProtocol::Local => self
                .local_shell_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Local Shell")
                .to_string(),
            HostProtocol::Rdp => {
                let host_part = if self.port != 0 && self.port != HostProtocol::Rdp.default_port() {
                    format!("{}:{}", self.hostname, self.port)
                } else {
                    self.hostname.clone()
                };
                let user = self.username.trim();
                let user_part = match (self.domain.as_deref().map(str::trim), user) {
                    (Some(dom), u) if !dom.is_empty() && !u.is_empty() => format!("{dom}\\{u}"),
                    (_, u) => u.to_string(),
                };
                if user_part.is_empty() {
                    host_part
                } else {
                    format!("{user_part}@{host_part}")
                }
            }
            HostProtocol::Vnc => {
                let host_part = if self.port != 0 && self.port != HostProtocol::Vnc.default_port() {
                    format!("{}:{}", self.hostname, self.port)
                } else {
                    self.hostname.clone()
                };
                let user = self.username.trim();
                if user.is_empty() {
                    host_part
                } else {
                    format!("{user}@{host_part}")
                }
            }
            HostProtocol::Plugin => self.hostname.clone(),
            _ => format!("{}@{}", self.username, self.hostname),
        }
    }

    /// Row subtitle used in `HostTreeView.tsx:953-957`.
    pub fn vault_tree_subtitle(&self) -> String {
        if self.protocol == HostProtocol::Local || self.protocol.is_remote_desktop() {
            return self.vault_card_subtitle();
        }
        if matches!(self.protocol, HostProtocol::Serial | HostProtocol::Plugin) {
            return self.hostname.clone();
        }
        let port = if self.port == 0 {
            self.protocol.default_port()
        } else {
            self.port
        };
        format!("{}@{}:{}", self.username, self.hostname, port)
    }

    /// Official `matchesVaultHostSearch` (supports `proto:<name>` tokens and substring match).
    pub fn matches_search(&self, raw_query: &str, group_name: Option<&str>) -> bool {
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            return true;
        }
        let mut remainder_terms: Vec<String> = Vec::new();
        for token in trimmed.split_whitespace() {
            if let Some(proto_filter) = token
                .strip_prefix("proto:")
                .or_else(|| token.strip_prefix("PROTO:"))
            {
                let want = proto_filter.to_ascii_lowercase();
                if !want.is_empty() && self.protocol.as_str() != want {
                    return false;
                }
            } else {
                remainder_terms.push(token.to_ascii_lowercase());
            }
        }
        if remainder_terms.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {} {} {} {}",
            self.label,
            self.hostname,
            self.username,
            self.protocol.badge_label(),
            group_name.unwrap_or(""),
            self.tags.join(" "),
        )
        .to_ascii_lowercase();
        remainder_terms.iter().all(|term| haystack.contains(term))
    }
}

#[derive(Debug, Clone)]
pub struct HostGroup {
    pub path: String,
    pub name: String,
    pub default_expanded: bool,
    pub hosts: Vec<HostEntry>,
}

#[cfg(test)]
pub fn sample_tabs() -> Vec<WorkTabItem> {
    vec![
        WorkTabItem {
            id: "tab-prod-eu-01".into(),
            title: "prod-eu-01".into(),
            kind: WorkTabKind::Ssh,
            distro: Some("ubuntu".into()),
            host_id: Some("host-prod-eu-01".into()),
            address: Some("ops@10.24.8.14".into()),
            status: SessionStatus::Connected,
        },
        WorkTabItem {
            id: "tab-host-win-jump-01".into(),
            title: "win-jump-01".into(),
            kind: WorkTabKind::Rdp,
            distro: Some("windows".into()),
            host_id: Some("host-win-jump-01".into()),
            address: Some("administrator@10.24.2.50".into()),
            status: SessionStatus::Connected,
        },
        WorkTabItem {
            id: "tab-host-kvm-desktop-01".into(),
            title: "kvm-desktop-01".into(),
            kind: WorkTabKind::Vnc,
            distro: Some("linux".into()),
            host_id: Some("host-kvm-desktop-01".into()),
            address: Some("192.168.10.14".into()),
            status: SessionStatus::Connected,
        },
        WorkTabItem {
            id: "tab-local".into(),
            title: "Local".into(),
            kind: WorkTabKind::Local,
            distro: Some("linux".into()),
            host_id: None,
            address: Some("bash · /workspace".into()),
            status: SessionStatus::Connected,
        },
    ]
}

#[cfg(test)]
pub fn sample_host_groups() -> Vec<HostGroup> {
    vec![
        HostGroup {
            path: "Production".into(),
            name: "Production".into(),
            default_expanded: true,
            hosts: vec![
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-prod-eu-01".into(),
                    label: "prod-eu-01".into(),
                    hostname: "10.24.8.14".into(),
                    username: "ops".into(),
                    port: 22,
                    distro: "ubuntu".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["prod".into(), "edge".into()],
                    created_at: 1001,
                },
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-prod-us-02".into(),
                    label: "prod-us-02".into(),
                    hostname: "10.24.8.19".into(),
                    username: "ops".into(),
                    port: 22,
                    distro: "ubuntu".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["prod".into()],
                    created_at: 1002,
                },
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-db-replica-02".into(),
                    label: "db-replica-02".into(),
                    hostname: "10.24.12.22".into(),
                    username: "postgres".into(),
                    port: 22,
                    distro: "debian".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["prod".into(), "db".into()],
                    created_at: 1003,
                },
            ],
        },
        HostGroup {
            path: "Staging".into(),
            name: "Staging".into(),
            default_expanded: true,
            hosts: vec![
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-stg-api-01".into(),
                    label: "stg-api-01".into(),
                    hostname: "10.30.4.11".into(),
                    username: "deploy".into(),
                    port: 22,
                    distro: "arch".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["staging".into()],
                    created_at: 1004,
                },
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-stg-worker-01".into(),
                    label: "stg-worker-01".into(),
                    hostname: "10.30.4.18".into(),
                    username: "deploy".into(),
                    port: 22,
                    distro: "rocky".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["staging".into()],
                    created_at: 1005,
                },
            ],
        },
        HostGroup {
            path: "Homelab".into(),
            name: "Homelab".into(),
            default_expanded: false,
            hosts: vec![
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-pve-node-01".into(),
                    label: "pve-node-01".into(),
                    hostname: "192.168.10.2".into(),
                    username: "root".into(),
                    port: 22,
                    distro: "debian".into(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["homelab".into()],
                    created_at: 1006,
                },
                HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: usize::MAX,
                    notes: None,
                    avatar: None,
                    id: "host-kvm-desktop-01".into(),
                    label: "kvm-desktop-01".into(),
                    hostname: "192.168.10.14".into(),
                    username: "".into(),
                    port: 5900,
                    distro: "linux".into(),
                    protocol: HostProtocol::Vnc,
                    domain: None,
                    local_shell_name: None,
                    tags: vec!["homelab".into(), "vnc".into()],
                    created_at: 1007,
                },
            ],
        },
    ]
}

#[cfg(test)]
pub fn sample_ungrouped_hosts() -> Vec<HostEntry> {
    vec![
        HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: usize::MAX,
            notes: None,
            avatar: None,
            id: "host-bastion-edge".into(),
            label: "bastion-edge".into(),
            hostname: "203.0.113.10".into(),
            username: "admin".into(),
            port: 22,
            distro: "linux".into(),
            protocol: HostProtocol::Ssh,
            domain: None,
            local_shell_name: None,
            tags: vec!["bastion".into()],
            created_at: 1008,
        },
        HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: usize::MAX,
            notes: None,
            avatar: None,
            id: "host-win-jump-01".into(),
            label: "win-jump-01".into(),
            hostname: "10.24.2.50".into(),
            username: "administrator".into(),
            port: 3389,
            distro: "windows".into(),
            protocol: HostProtocol::Rdp,
            domain: None,
            local_shell_name: None,
            tags: vec!["windows".into(), "rdp".into()],
            created_at: 1009,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_defaults_and_search_filtering() {
        assert_eq!(VaultViewMode::default(), VaultViewMode::Grid);

        let groups = sample_host_groups();
        let ungrouped = sample_ungrouped_hosts();
        let rdp_host = ungrouped
            .iter()
            .find(|h| h.id == "host-win-jump-01")
            .expect("win-jump-01 fixture");
        assert_eq!(rdp_host.protocol, HostProtocol::Rdp);
        assert!(rdp_host.matches_search("proto:rdp", None));
        assert!(!rdp_host.matches_search("proto:vnc", None));
        assert!(rdp_host.matches_search("win-jump", None));

        let vnc_host = groups
            .iter()
            .flat_map(|g| g.hosts.iter())
            .find(|h| h.protocol == HostProtocol::Vnc)
            .expect("Homelab VNC fixture");
        assert!(vnc_host.matches_search("proto:vnc", Some("Homelab")));
        assert!(!vnc_host.matches_search("proto:rdp", Some("Homelab")));
    }

    #[test]
    fn remote_desktop_tab_kinds_and_seed_tabs() {
        assert_eq!(WorkTabKind::from_protocol(HostProtocol::Rdp), WorkTabKind::Rdp);
        assert_eq!(WorkTabKind::from_protocol(HostProtocol::Vnc), WorkTabKind::Vnc);
        assert_eq!(WorkTabKind::from_protocol(HostProtocol::Ssh), WorkTabKind::Ssh);
        assert_eq!(WorkTabKind::from_protocol(HostProtocol::Mosh), WorkTabKind::Ssh);
        assert_eq!(WorkTabKind::from_protocol(HostProtocol::Local), WorkTabKind::Local);

        assert_eq!(WorkTabKind::Rdp.remote_desktop_protocol(), Some(HostProtocol::Rdp));
        assert_eq!(WorkTabKind::Vnc.remote_desktop_protocol(), Some(HostProtocol::Vnc));
        assert_eq!(WorkTabKind::Ssh.remote_desktop_protocol(), None);

        let tabs = sample_tabs();
        let rdp_tab = tabs
            .iter()
            .find(|t| t.host_id.as_deref() == Some("host-win-jump-01"))
            .expect("seeded RDP tab for win-jump-01");
        assert_eq!(rdp_tab.kind, WorkTabKind::Rdp);
        assert_eq!(rdp_tab.distro.as_deref(), Some("windows"));

        let vnc_tab = tabs
            .iter()
            .find(|t| t.host_id.as_deref() == Some("host-kvm-desktop-01"))
            .expect("seeded VNC tab for kvm-desktop-01");
        assert_eq!(vnc_tab.kind, WorkTabKind::Vnc);
        assert_eq!(vnc_tab.distro.as_deref(), Some("linux"));

        // Settings opens as a standalone window, never as a main-window work tab.
        assert!(tabs.iter().all(|t| t.id != "tab-settings" && t.title != "Settings"));
    }
}
