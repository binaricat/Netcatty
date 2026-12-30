use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemManagerTab {
    Overview,
    Processes,
    Ports,
    Services,
    Tmux,
    Docker,
    Gpu,
}

impl SystemManagerTab {
    pub fn is_system_list(self) -> bool {
        matches!(self, Self::Processes | Self::Ports | Self::Services)
    }

    pub fn has_list_refresh(self) -> bool {
        self.is_system_list() || self == Self::Docker
    }

    pub const ALL: &'static [Self] = &[
        Self::Overview,
        Self::Processes,
        Self::Ports,
        Self::Services,
        Self::Tmux,
        Self::Docker,
        Self::Gpu,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Processes => "processes",
            Self::Ports => "ports",
            Self::Services => "services",
            Self::Tmux => "tmux",
            Self::Docker => "docker",
            Self::Gpu => "gpu",
        }
    }

    #[allow(dead_code)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Processes => "Processes",
            Self::Ports => "Ports",
            Self::Services => "Services",
            Self::Tmux => "Tmux",
            Self::Docker => "Docker",
            Self::Gpu => "GPU",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Overview => IconName::Gauge,
            Self::Processes => IconName::LayoutList,
            Self::Ports => IconName::Network,
            Self::Services => IconName::Cog,
            Self::Tmux => IconName::SquareTerminal,
            Self::Docker => IconName::Box,
            Self::Gpu => IconName::CircuitBoard,
        }
    }
}

// ---------------------------------------------------------------------------
// Tool 1: SFTP Quick Panel
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_label: String,
    pub permissions: String,
    pub modified: String,
}

/// Independent tab entry inside the SFTP side panel (`sidepanel-140`, `sidepanel-143`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpSidebarTab {
    pub id: String,
    pub label: String,
    pub host_id: Option<String>,
    pub cwd: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpPanelState {
    pub cwd: String,
    pub entries: std::sync::Arc<[SftpEntry]>,
    pub selected_entry: Option<String>,
    pub status_notice: Option<String>,
    pub host_picker_open: bool,
    pub host_picker_query: String,
    pub queue_collapsed: bool,
    /// Independent tabs within this terminal tab's SFTP side panel (`sidepanel-140`).
    pub sidebar_tabs: Vec<SftpSidebarTab>,
    pub active_sidebar_tab_id: String,
}

impl Default for SftpPanelState {
    fn default() -> Self {
        Self {
            cwd: String::new(),
            entries: Default::default(),
            selected_entry: None,
            status_notice: None,
            host_picker_open: false,
            host_picker_query: String::new(),
            queue_collapsed: false,
            sidebar_tabs: vec![SftpSidebarTab {
                id: "sftp-tab-1".to_string(),
                label: "Files".to_string(),
                host_id: None,
                cwd: String::new(),
            }],
            active_sidebar_tab_id: "sftp-tab-1".to_string(),
        }
    }
}

impl SftpPanelState {
    #[cfg(test)]
    /// Open a new independent sidebar tab preserving the current tab's `cwd`.
    pub fn add_sidebar_tab(&mut self, label: impl Into<String>, host_id: Option<String>) -> String {
        self.sync_active_tab_cwd();
        let next_idx = self.sidebar_tabs.len() + 1;
        let id = format!("sftp-tab-{next_idx}");
        self.sidebar_tabs.push(SftpSidebarTab {
            id: id.clone(),
            label: label.into(),
            host_id,
            cwd: String::new(),
        });
        self.active_sidebar_tab_id = id.clone();
        self.cwd.clear();
        self.selected_entry = None;
        id
    }

    #[cfg(test)]
    /// Switch active sidebar tab while preserving each tab's `cwd`.
    pub fn select_sidebar_tab(&mut self, tab_id: &str) -> bool {
        if tab_id == self.active_sidebar_tab_id {
            return true;
        }
        self.sync_active_tab_cwd();
        if let Some(target) = self.sidebar_tabs.iter().find(|t| t.id == tab_id).cloned() {
            self.active_sidebar_tab_id = target.id;
            self.cwd = target.cwd;
            self.selected_entry = None;
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    /// Close a sidebar tab (keeping at least one tab open) and restore neighbor `cwd`.
    pub fn close_sidebar_tab(&mut self, tab_id: &str) -> bool {
        if self.sidebar_tabs.len() <= 1 {
            return false;
        }
        let Some(pos) = self.sidebar_tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        self.sidebar_tabs.remove(pos);
        if self.active_sidebar_tab_id == tab_id {
            let next_pos = pos.min(self.sidebar_tabs.len() - 1);
            let next = self.sidebar_tabs[next_pos].clone();
            self.active_sidebar_tab_id = next.id;
            self.cwd = next.cwd;
            self.selected_entry = None;
        }
        true
    }

    #[cfg(test)]
    fn sync_active_tab_cwd(&mut self) {
        if let Some(cur) = self
            .sidebar_tabs
            .iter_mut()
            .find(|t| t.id == self.active_sidebar_tab_id)
        {
            cur.cwd = self.cwd.clone();
        }
    }
}

pub(super) fn parent_posix_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(idx) => trimmed[..idx].to_string(),
    }
}

// ---------------------------------------------------------------------------
// Tool 2: Host Browser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserBookmark {
    pub id: String,
    pub title: String,
    pub url: String,
    pub glyph: String,
    pub custom_image: Option<String>,
    pub site_icon_data_url: Option<String>,
    pub site_icon_glyph: Option<String>,
    pub site_icon_color: Option<String>,
    pub color: String,
}

impl From<&netcatty_domain::BrowserBookmark> for BrowserBookmark {
    fn from(b: &netcatty_domain::BrowserBookmark) -> Self {
        Self {
            id: b.id.clone(),
            title: b.title.clone(),
            url: b.url.clone(),
            glyph: b.icon.clone(),
            color: netcatty_domain::browser_bookmarks::icons::color(&b.color).into(),
            site_icon_data_url: None,
            site_icon_glyph: None,
            site_icon_color: None,
            custom_image: (b.icon_mode == Some(netcatty_domain::BrowserBookmarkIconMode::Custom))
                .then(|| b.icon_data_url.clone())
                .flatten(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserTabItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub history: Vec<String>,
    pub history_index: usize,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum BrowserRouteStatus {Connecting,Connected,Disconnected,Unsupported,NeedsSession}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BookmarkIconChoice { #[default] Website, Text, Image }

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct BookmarkIconDraft {
    pub filename: Option<String>,
    pub error: Option<String>,
    pub site_icon_data_url: Option<String>,
    pub site_icon_glyph: Option<String>,
    pub site_icon_color: Option<String>,
    pub mode: BookmarkIconChoice,
    pub color: String,
    pub image: Option<String>,
    pub revision: uuid::Uuid,
    pub busy: bool,
}

impl Default for BookmarkIconDraft {
    fn default() -> Self {
        Self {
            filename: None,
            error: None,
            site_icon_data_url: None,
            site_icon_glyph: None,
            site_icon_color: None,
            mode: BookmarkIconChoice::Website,
            color: "#247969".into(),
            image: None,
            busy: false,
            revision: uuid::Uuid::new_v4(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SiteIconEditor {
    pub tab_id: String,
    pub url: String,
    pub draft: BookmarkIconDraft,
    pub saving: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct BookmarkSites {
    pub root: std::path::PathBuf,
    pub host: String,
    pub request: uuid::Uuid,
    pub epoch: u64,
    pub icons: Arc<std::collections::BTreeMap<String, netcatty_domain::browser_bookmarks::icons::SiteIcon>>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BrowserPageSnapshot {
    pub tab_id: String,
    pub url: String,
    pub image: Arc<gpui_kit::Image>,
}

impl std::fmt::Debug for BrowserPageSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserPageSnapshot").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct HostBrowserPanelState {
    pub tabs: Vec<BrowserTabItem>,
    pub active_tab_id: String,
    pub bookmarks_open: bool,
    pub add_bookmark_open: bool,
    pub editing_bookmark: Option<String>,
    pub bookmark_shared: bool,
    pub site_icon_menu: Option<(String, gpui_kit::Point<Pixels>)>,
    pub site_icon_editor: Option<SiteIconEditor>,
    pub bookmark_icon: BookmarkIconDraft,
    pub bookmark_owner: Option<String>,
    pub(crate) bookmark_sites: Option<BookmarkSites>,
    pub downloads_open: bool,
    pub downloads: Vec<netcatty_transport::host_browser::BrowserDownload>,
    pub download_menu: Option<String>,
    pub url: String,
    pub bookmarks: Vec<BrowserBookmark>,
    pub route:BrowserRouteStatus,
    pub socks5_proxy_active: bool,
    pub socks5_proxy_addr: String,
    pub loading: bool,
    pub status_notice: Option<String>,
    /// Exact window-relative logical bounds of the live `WKWebView` viewport painted by GPUI `canvas`.
    pub viewport_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(crate) certificate_retry: bool,
    pub(crate) page_snapshot: Option<BrowserPageSnapshot>,
}

impl PartialEq for HostBrowserPanelState {
    fn eq(&self, other: &Self) -> bool {
        self.tabs == other.tabs
            && self.active_tab_id == other.active_tab_id
            && self.certificate_retry == other.certificate_retry
            && self.page_snapshot == other.page_snapshot
            && self.bookmarks_open == other.bookmarks_open
            && self.site_icon_menu == other.site_icon_menu
            && self.site_icon_editor == other.site_icon_editor
            && self.bookmark_icon == other.bookmark_icon
            && self.bookmark_shared == other.bookmark_shared
            && self.bookmark_owner == other.bookmark_owner
            && self.editing_bookmark == other.editing_bookmark
            && self.add_bookmark_open == other.add_bookmark_open
            && self.downloads == other.downloads
            && self.download_menu == other.download_menu
            && self.downloads_open == other.downloads_open
            && self.url == other.url
            && self.bookmarks == other.bookmarks
            && self.route==other.route
            && self.socks5_proxy_active == other.socks5_proxy_active
            && self.socks5_proxy_addr == other.socks5_proxy_addr
            && self.loading == other.loading
            && self.status_notice == other.status_notice
    }
}

impl Default for HostBrowserPanelState {
    fn default() -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        Self {
            tabs: vec![BrowserTabItem {
                id: id.clone(),
                title: "New tab".to_string(),
                url: String::new(),
                loading: false,
                history: Vec::new(),
                history_index: 0,
                can_go_back: false,
                can_go_forward: false,
            }],
            active_tab_id: id,
            bookmarks_open: false,
            add_bookmark_open: false,
            editing_bookmark: None,
            bookmark_shared: false,
            site_icon_editor: None,
            site_icon_menu: None,
            bookmark_icon: Default::default(),
            bookmark_owner: None,
            bookmark_sites: None,
            downloads_open: false,
            downloads: Vec::new(),
            download_menu: None,
            url: String::new(),
            bookmarks: Vec::new(),
            route:BrowserRouteStatus::Connecting,
            socks5_proxy_active: false,
            socks5_proxy_addr: "127.0.0.1:0".to_string(),
            loading: false,
            status_notice: None,
            viewport_bounds: Arc::new(Mutex::new(None)),
            certificate_retry: false,
            page_snapshot: None,
        }
    }
}

impl HostBrowserPanelState {
    pub(crate) fn on_download_started(&mut self) {
        self.downloads_open = true;
        self.bookmarks_open = false;
        self.download_menu = None;
        self.site_icon_menu = None;
    }

    pub(crate) fn icon_draft_mut(&mut self) -> &mut BookmarkIconDraft {
        self.site_icon_editor.as_mut().map(|editor| &mut editor.draft).unwrap_or(&mut self.bookmark_icon)
    }
    pub(crate) fn image_draft(&mut self) -> Option<&mut BookmarkIconDraft> {
        if !self.add_bookmark_open && self.site_icon_editor.is_none() { return None; }
        let draft = self.icon_draft_mut();
        (draft.mode == BookmarkIconChoice::Image).then_some(draft)
    }
    pub(crate) fn site_icon(&self, url: &str) -> Option<&netcatty_domain::browser_bookmarks::icons::SiteIcon> {
        let sites = self.bookmark_sites.as_ref()?;
        if sites.icons.is_empty() || self.bookmark_owner.as_deref() != Some(&sites.host) {
            return None;
        }
        sites.icons.get(&netcatty_domain::browser_bookmarks::icons::origin(url)?)
    }

    pub fn can_go_back(&self) -> bool {
        self.active_tab().is_some_and(|tab| tab.can_go_back)
    }

    pub fn can_go_forward(&self) -> bool {
        self.active_tab().is_some_and(|tab| tab.can_go_forward)
    }

    pub fn active_tab(&self) -> Option<&BrowserTabItem> {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .or_else(|| self.tabs.first())
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut BrowserTabItem> {
        let active_id = self.active_tab_id.clone();
        if let Some(pos) = self.tabs.iter().position(|t| t.id == active_id) {
            self.tabs.get_mut(pos)
        } else {
            self.tabs.first_mut()
        }
    }
}

// ---------------------------------------------------------------------------
// Tool 3: Scripts / Snippets
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScriptsTab {
    #[default]
    Library,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptRunStatus {
    Running,
    Paused,
    Completed,
    Stopped,
    Failed,
}

impl ScriptRunStatus {
    pub const fn status_key(self) -> &'static str {
        match self {
            Self::Running => "scripts.running.status.running",
            Self::Paused => "scripts.running.status.paused",
            Self::Completed => "scripts.running.status.completed",
            Self::Stopped => "scripts.running.status.stopped",
            Self::Failed => "scripts.running.status.failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptSnippet {
    pub id: String,
    pub name: String,
    pub package_path: String,
    pub command: String,
    pub is_script: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptRunItem {
    pub id: String,
    pub session_id: String,
    pub snippet_id: String,
    pub name: String,
    pub command: String,
    pub status: ScriptRunStatus,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub operations: usize,
    pub activity_label: String,
    pub progress: Option<(String, u64, u64)>,
    pub waiting_for: Option<String>,
    pub error: Option<String>,
    pub logs: Vec<String>,
    pub elapsed: String,
    pub output_preview: String,
}

/// Official `formatDuration` (`components/scripts/ScriptRunList.tsx:16-22`,
/// `components/scripts/ScriptRunLogDialog.tsx:18-24`): `MM:SS` (`00:00`).
pub fn format_script_run_duration(started_at: i64, ended_at: Option<i64>) -> String {
    let end = ended_at.unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let ms = end.saturating_sub(started_at);
    let seconds = ms / 1000;
    let minutes = seconds / 60;
    let rest = seconds % 60;
    format!("{minutes:02}:{rest:02}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptsNewItemMode {
    Snippet,
    Script,
    Package,
}

pub fn validate_script_package_name(name: &str, packages: &[String]) -> Result<String, &'static str> {
    static VALID_NAME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let name = name.trim();
    if name.is_empty() {
        return Err("snippets.renameDialog.error.empty");
    }
    if !VALID_NAME.get_or_init(|| regex::Regex::new(r"^/?[\p{L}\p{N}A-Za-z0-9_-]+(/[\p{L}\p{N}A-Za-z0-9_-]+)*/?\z").unwrap()).is_match(name) {
        return Err("snippets.renameDialog.error.invalidChars");
    }
    let path = name.strip_suffix('/').unwrap_or(name).to_string();
    if packages.iter().any(|existing| existing.to_lowercase() == path.to_lowercase()) {
        return Err("snippets.renameDialog.error.duplicate");
    }
    Ok(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptsPanelState {
    pub focused_session_id: Option<String>,
    pub active_tab: ScriptsTab,
    pub recording: bool,
    pub search_expanded: bool,
    pub search_query: String,
    pub expanded_packages: BTreeSet<String>,
    pub packages: Vec<String>,
    pub multi_select_mode: bool,
    pub selected_snippet_ids: BTreeSet<String>,
    pub new_item_mode: Option<ScriptsNewItemMode>,
    pub package_error: Option<&'static str>,
    pub snippets: Vec<ScriptSnippet>,
    pub runs: Vec<ScriptRunItem>,
    pub log_run_id: Option<String>,
    pub next_snippet_seq: u32,
    pub status_notice: Option<String>,
}

impl Default for ScriptsPanelState {
    fn default() -> Self {
        Self {
            active_tab: ScriptsTab::Library,
            focused_session_id: None,
            recording: false,
            search_expanded: false,
            search_query: String::new(),
            expanded_packages: BTreeSet::new(),
            packages: Vec::new(),
            multi_select_mode: false,
            selected_snippet_ids: BTreeSet::new(),
            new_item_mode: None,
            package_error: None,
            snippets: Vec::new(),
            runs: Vec::new(),
            log_run_id: None,
            next_snippet_seq: 1,
            status_notice: None,
        }
    }
}

impl ScriptsPanelState {
    /// Collect all distinct package paths (explicit packages + snippet packages), sorted.
    pub fn all_packages(&self) -> Vec<String> {
        let mut paths=Vec::new();
        let mut unique=BTreeSet::new();
        for path in self.packages.iter().chain(self.snippets.iter().map(|s|&s.package_path)){
            let mut prefix=String::new();
            for part in path.split('/').filter(|p|!p.is_empty()){
                if !prefix.is_empty(){prefix.push('/');}
                prefix.push_str(part);
                if unique.insert(prefix.clone()){paths.push(prefix.clone());}
            }
        }
        paths
    }
}

// ---------------------------------------------------------------------------
// Tool 4: Command History
// ---------------------------------------------------------------------------

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub enum HistoryScope { #[default] Host, Global }

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct HistoryEntry {
    pub id: String,
    pub command: String,
    pub host_label: String,
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryPanelState {
    /// Logical scroll position only. Parked tabs do not keep virtual rows alive.
    pub scroll_anchor: std::rc::Rc<std::cell::Cell<Option<(usize, Pixels)>>>,
    pub workspace:String,
    pub entries: Vec<HistoryEntry>,
    pub global_entries: Vec<HistoryEntry>,
    pub scope: HistoryScope,
    pub session: Option<String>,
    pub host_label: String,
    pub supported: bool,
    pub loading: bool,
    pub search_query:String,
    pub selected_id:Option<String>,
    pub status_notice:Option<String>,
    pub confirm_clear:bool,
}

impl HistoryPanelState {
    pub fn search_key(&self)->String{format!("sp.history.search.{}",self.workspace)}
    pub fn rows(&self)->&[HistoryEntry] {
        match self.scope {HistoryScope::Host=>&self.entries,HistoryScope::Global=>&self.global_entries}
    }
}

// ---------------------------------------------------------------------------
// Tool 5: Theme & Font Live Preview
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalThemeSwatch {
    pub id: String,
    pub name: String,
    pub is_dark: bool,
    pub bg_hex: u32,
    pub fg_hex: u32,
    pub green_hex: u32,
    pub blue_hex: u32,
    pub yellow_hex: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeFontPanelState {
    pub selected_theme_id: String,
    pub theme_overridden: bool,
    pub font_family_overridden: bool,
    pub font_size_overridden: bool,
    pub themes: Vec<TerminalThemeSwatch>,
    pub font_family: String,
    pub available_fonts: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_weight_overridden: bool,
    pub follow_app_theme: bool,
    pub status_notice: Option<String>,
}

impl Default for ThemeFontPanelState {
    fn default() -> Self {
        Self {
            selected_theme_id: String::new(),
            theme_overridden: false,
            font_family_overridden: false,
            font_size_overridden: false,
            themes: Vec::new(),
            font_family: "jetbrains-mono".to_string(),
            available_fonts: Vec::new(),
            font_size: 14.0,
            font_weight: 400,
            font_weight_overridden: false,
            follow_app_theme: true,
            status_notice: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Tool 6: AI / Catty Chat
// ---------------------------------------------------------------------------
