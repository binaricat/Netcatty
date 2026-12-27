use super::*;

/// Official measured layout constants from `SftpTabBar.tsx`, `SftpPaneToolbar.tsx`,
/// `SftpPaneView.tsx`, `SftpPaneTreeNode.tsx`, and `SftpTransferQueue.tsx`.
pub const SFTP_TAB_BAR_HEIGHT: f32 = 32.0;
pub const SFTP_TOOLBAR_ROW_HEIGHT: f32 = 28.0;
pub const SFTP_TOOLBAR_HEIGHT: f32 = 56.0;
pub const SFTP_COLUMN_HEADER_HEIGHT: f32 = 34.0;
pub const SFTP_FOOTER_HEIGHT: f32 = 36.0;
pub const SFTP_ROW_HEIGHT_COMFORTABLE: f32 = 44.0;
pub const SFTP_ROW_HEIGHT_COMPACT: f32 = 24.0;
pub const SFTP_TREE_ROW_HEIGHT: f32 = 28.0;
pub const SFTP_TREE_INDENT_STEP: f32 = 16.0;
pub const SFTP_FOCUS_INDICATOR_SIZE: f32 = 12.0;
pub const SFTP_TRANSFER_QUEUE_MIN_HEIGHT: f32 = 112.0;
pub const SFTP_TRANSFER_QUEUE_DEFAULT_HEIGHT: f32 = 220.0;
pub const SFTP_TRANSFER_QUEUE_MAX_HEIGHT: f32 = 480.0;
pub use crate::ui_bridge::{
    SFTP_TRANSFER_CHILD_NAME_DEFAULT_W, SFTP_TRANSFER_CHILD_NAME_MAX_W, SFTP_TRANSFER_CHILD_NAME_MIN_W,
};
pub const SFTP_SPLIT_RATIO_MIN: f32 = 0.25;
pub const SFTP_SPLIT_RATIO_MAX: f32 = 0.75;

pub const LOCAL_FS_KEY: &str = "local";

/// Which side of the dual-pane SFTP split a pane or action belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SftpPaneSide {
    Sidebar,
    Left,
    Right,
}

impl SftpPaneSide {
    pub const fn opposite(self) -> Self {
        match self {
            Self::Sidebar => Self::Left,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub const fn id_prefix(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// File browser presentation mode per pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpViewMode {
    List,
    Tree,
}

/// Row vertical density per pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpListDensity {
    Comfortable,
    Compact,
}

impl SftpListDensity {
    pub const fn row_height(self) -> f32 {
        match self {
            Self::Comfortable => SFTP_ROW_HEIGHT_COMFORTABLE,
            Self::Compact => SFTP_ROW_HEIGHT_COMPACT,
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Comfortable => Self::Compact,
            Self::Compact => Self::Comfortable,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Comfortable => "Comfortable",
            Self::Compact => "Compact",
        }
    }
}

/// Filename encoding is session-local; Auto is not an editor codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpEncoding {
    Auto,
    Utf8,
    Gb18030,
    Named(&'static encoding_rs::Encoding),
}

impl SftpEncoding {
    pub const ALL: &[Self] = &[Self::Auto, Self::Utf8, Self::Gb18030];

    pub fn from_host(saved: Option<netcatty_domain::models::SftpFilenameEncoding>) -> Self {
        use netcatty_domain::models::SftpFilenameEncoding as Saved;
        match saved {
            Some(Saved::Gb18030) => Self::Gb18030,
            Some(Saved::Utf8) => Self::Utf8,
            Some(Saved::Named(enc)) => Self::Named(enc),
            Some(Saved::Auto) | None => Self::Auto,
        }
    }

    pub fn to_transport(self) -> netcatty_domain::models::SftpFilenameEncoding {
        use netcatty_domain::models::SftpFilenameEncoding as Saved;
        match self {
            Self::Auto => Saved::Auto,
            Self::Utf8 => Saved::Utf8,
            Self::Gb18030 => Saved::Gb18030,
            Self::Named(enc) => Saved::from_encoding(enc).unwrap_or(Saved::Auto),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Utf8 => "UTF-8",
            Self::Gb18030 => "GB18030",
            Self::Named(enc) => enc.name(),
        }
    }
}

/// Sortable columns in the SFTP file table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpSortField {
    Name,
    Modified,
    Size,
    Kind,
    Permissions,
    Owner,
}

impl SftpSortField {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Modified",
            Self::Size => "Size",
            Self::Kind => "Kind",
            Self::Permissions => "Permissions",
            Self::Owner => "Owner",
        }
    }
}

/// Sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpSortOrder {
    Asc,
    Desc,
}

impl SftpSortOrder {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
}

/// Entry filesystem kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpEntryKind {
    Directory,
    File,
    Symlink,
}

/// Single file, folder, or symlink row in an SFTP directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpFileEntry {
    pub hidden: bool,
    pub name: String,
    pub kind: SftpEntryKind,
    pub size: u64,
    /// Unix milliseconds, matching the transport and Electron lastModified.
    pub modified_ts: u64,
    pub modified_label: String,
    pub mode: u16,
    pub owner: String,
    pub group: String,
    pub symlink_target: Option<String>,
    pub symlink_is_dir: bool,
}

impl SftpFileEntry {
    /// Keep the display placeholder out of the owner sort key.
    pub fn owner_label(&self) -> &str {
        if self.owner.is_empty() { "--" } else { &self.owner }
    }

    pub fn is_navigable_dir(&self) -> bool {
        self.kind == SftpEntryKind::Directory
            || (self.kind == SftpEntryKind::Symlink && self.symlink_is_dir)
    }

    pub fn is_hidden(&self) -> bool {
        self.name != ".." && (self.hidden || self.name.starts_with('.'))
    }

    pub fn is_archive(&self) -> bool {
        !self.is_navigable_dir() && netcatty_transport::scp_protocol::is_extractable_archive(&self.name)
    }

    /// Electron `SftpFileRow.tsx` type column, shown with CSS `capitalize`: `Folder`, `Link`,
    /// `Link → Folder`, or the text after the last dot lowercased (the whole name when there is no dot).
    pub fn kind_label(&self) -> String {
        let raw = match self.kind {
            _ if self.kind == SftpEntryKind::Symlink && self.symlink_is_dir => "link → folder".to_string(),
            SftpEntryKind::Directory => "folder".to_string(),
            SftpEntryKind::Symlink => "link".to_string(),
            SftpEntryKind::File => {
                let ext = self.name.rsplit('.').next().unwrap_or_default().to_lowercase();
                if ext.is_empty() { "file".to_string() } else { ext }
            }
        };
        capitalize_words(&raw)
    }

    pub fn permissions_symbolic(&self) -> String {
        let prefix = match self.kind {
            SftpEntryKind::Directory => 'd',
            SftpEntryKind::Symlink => 'l',
            SftpEntryKind::File => '-',
        };
        format!("{prefix}{}", chmod_mode_to_symbolic(self.mode))
    }

    pub fn permissions_octal(&self) -> String {
        chmod_mode_to_octal(self.mode)
    }
}

/// Directory bookmark in a pane.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SftpBookmark {
    pub id: String,
    pub label: String,
    pub path: String,
    #[serde(default, skip_serializing)]
    pub global: bool,
}

/// One tab inside a left or right SFTP pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionStatus { Idle, Connecting, Connected, Failed }

impl ConnectionStatus {
    pub(super) fn reusable(self) -> bool { matches!(self, Self::Connecting | Self::Connected) }
}

#[derive(Debug, Clone)]
pub(super) struct DirectoryBeforeNavigation {
    connection: uuid::Uuid,
    pub(super) path: String,
    pub(super) history: Vec<String>,
    pub(super) history_index: usize,
    pub(super) selected_names: indexmap::IndexSet<String>,
    pub(super) last_selected_name: Option<String>,
    pub(super) selected_tree_paths: indexmap::IndexSet<String>,
    pub(super) last_selected_tree_path: Option<String>,
    pub(super) keyboard_focus: Option<String>,
    pub(super) keyboard_range: (usize, usize),
    pub(super) filter_query: String,
}

/// The connection settings used by this browse tab, held only while its owner lives.
pub(crate) struct SftpBrowseSource {
    pub key: String,
    pub config: netcatty_transport::SshConnectConfig,
    pub options: netcatty_transport::sftp::SftpOpenOptions,
    pub lifetime: tokio_util::sync::CancellationToken,
}

impl Drop for SftpBrowseSource {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

impl std::fmt::Debug for SftpBrowseSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The connection and sudo options can contain credentials.
        f.debug_struct("SftpBrowseSource").field("key", &self.key).finish_non_exhaustive()
    }
}

/// A filter belongs to the directory being browsed, even when the last
/// committed query was empty and only the IME has a local draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterDirectory {
    tab_id: String,
    fs_key: String,
    path: String,
}

impl FilterDirectory {
    pub fn of(tab: &SftpTabState) -> Self {
        Self {
            tab_id: tab.id.clone(),
            fs_key: tab.fs_key.clone(),
            path: tab.current_path.clone(),
        }
    }

    pub fn matches(&self, tab: &SftpTabState) -> bool {
        self.tab_id == tab.id && self.fs_key == tab.fs_key && self.path == tab.current_path
    }
}

#[derive(Debug, Clone, Copy)]
pub enum FilterOpening {
    Background,
    Focus(uuid::Uuid),
}

impl FilterOpening {
    pub fn focus_request(self) -> Option<uuid::Uuid> {
        match self {
            Self::Background => None,
            Self::Focus(request) => Some(request),
        }
    }
}

/// Transient drag hint, shared with the confirmed-directory render snapshot.
#[derive(Debug, Clone, Default)]
pub(crate) struct DropHint(
    std::rc::Rc<std::cell::RefCell<Option<(String, gpui_kit::Bounds<gpui_kit::Pixels>)>>>,
);

impl DropHint {
    pub(crate) fn path(&self) -> Option<String> {
        self.0.borrow().as_ref().map(|(path, _)| path.clone())
    }

    pub(in crate::chrome::sftp) fn row(
        &self, path: &str, bounds: gpui_kit::Bounds<gpui_kit::Pixels>, position: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> bool {
        let mut hint = self.0.borrow_mut();
        if bounds.contains(&position) {
            let changed = hint.as_ref().is_none_or(|(old, _)| old != path);
            *hint = Some((path.to_owned(), bounds));
            changed
        } else if hint.as_ref().is_some_and(|(old, _)| old == path) {
            *hint = None;
            true
        } else {
            false
        }
    }

    pub(in crate::chrome::sftp) fn clear_outside(&self, position: gpui_kit::Point<gpui_kit::Pixels>) -> bool {
        let mut hint = self.0.borrow_mut();
        if hint.as_ref().is_some_and(|(_, bounds)| !bounds.contains(&position)) {
            *hint = None;
            true
        } else {
            false
        }
    }

    pub(in crate::chrome::sftp) fn clear(&self) {
        let _ = self.0.borrow_mut().take();
    }
}

#[derive(Debug, Clone)]
pub struct SftpTabState {
    /// The tab ID can survive a reconnect, and several tabs can share an
    /// endpoint. Neither alone identifies a clipboard source.
    pub(crate) clipboard_connection: uuid::Uuid,
    pub(crate) browse_source: Option<std::sync::Arc<SftpBrowseSource>>,
    pub(crate) source_session_id: Option<String>,
    pub(crate) connect_cancel: Option<tokio_util::sync::CancellationToken>,
    pub(crate) connect_request: Option<uuid::Uuid>,
    pub listing_request: Option<uuid::Uuid>,
    pub(super) before_navigation: Option<DirectoryBeforeNavigation>,
    pub connection_status: ConnectionStatus,
    pub id: String,
    pub label: String,
    pub is_local: bool,
    pub host_id: Option<String>,
    pub fs_key: String,
    pub home_path: String,
    pub current_path: String,
    pub history: Vec<String>,
    pub history_index: usize,
    pub selected_names: indexmap::IndexSet<String>,
    pub last_selected_name: Option<String>,
    pub(super) list_mouse_anchor: Option<usize>,
    pub(super) list_file_draft: String,
    pub(super) list_folder_draft: String,
    // A collapsed branch may reuse the shared listing only while both
    // its original connection and that exact listing are still current.
    pub(crate) tree_cache: HashMap<String, (
        std::sync::Weak<dyn netcatty_transport::traits::SftpSession>,
        std::sync::Weak<Vec<SftpFileEntry>>,
    )>,
    pub(crate) tree_requests: HashMap<String, uuid::Uuid>,
    pub(super) tree_last_click: Option<String>,
    pub expanded_tree_paths: HashSet<String>,
    pub loading_tree_paths: HashSet<String>,
    pub error_tree_paths: HashSet<String>,
    pub selected_tree_paths: indexmap::IndexSet<String>,
    pub last_selected_tree_path: Option<String>,
    pub keyboard_focus: Option<String>,
    /// List and tree keyboard selection track indices among selectable rows.
    pub(super) keyboard_range: (usize, usize),
    pub scroll: gpui_kit::UniformListScrollHandle,
    pub short_scroll: gpui_kit::ScrollHandle,
    pub(crate) drop_hint: DropHint,
    // Physical row and scroll handle used by the last painted single tree selection.
    pub(super) tree_reveal: std::cell::Cell<Option<(usize, bool)>>,
    pub show_hidden: bool,
    pub view_mode: SftpViewMode,
    pub density: SftpListDensity,
    pub encoding: SftpEncoding,
    pub text_encoding: &'static str,
    pub filter_focus: Option<FilterOpening>,
    pub filter_query: String,
    pub path_edit: Option<uuid::Uuid>,
    pub path_suggestion: Option<usize>,
    pub path_input: String,
    pub(crate) bookmark_focus: std::rc::Rc<std::cell::OnceCell<gpui_kit::FocusHandle>>,
    pub(crate) tab_focus: std::rc::Rc<std::cell::OnceCell<gpui_kit::FocusHandle>>,
    pub column_widths: super::super::column_layout::ColumnWidths,
    pub sort_field: SftpSortField,
    pub sort_order: SftpSortOrder,
    pub loading: bool,
    pub reconnecting: bool,
    pub error: Option<String>,
    pub connection_logs: Vec<String>,
    pub show_error_logs: bool,
}

// useSftpPaneActions compares history and filters using isSameSftpPath.
// Keep the original spelling for requests, cache keys and stale reply guards.
fn same_navigation_path(a: &str, b: &str) -> bool {
    use netcatty_transport::sftp::transfer_paths::normalize_for_compare;
    a == b || normalize_for_compare(a) == normalize_for_compare(b)
}

/// Pure Electron parity helper (`getNextSftpToolbarDisplayPath`, `SftpPaneToolbar.test.ts:490`, `sftp-235`):
/// keep the previous confirmed path while loading the same connection; update immediately on
/// connection switch or once loading completes.
pub fn next_sftp_toolbar_display_path<'a>(
    previous_display_path: &'a str,
    previous_connection_id: Option<&str>,
    connection_id: Option<&str>,
    current_path: &'a str,
    loading: bool,
) -> &'a str {
    if loading
        && !previous_display_path.is_empty()
        && previous_connection_id.is_some()
        && previous_connection_id == connection_id
    {
        previous_display_path
    } else {
        current_path
    }
}

impl SftpTabState {
    /// A branch above the selection can finish loading, collapse, or fail after
    /// the selection action. Reveal its new position once, never on every paint:
    /// the user can still scroll away from a selected item.
    pub(in crate::chrome::sftp) fn reveal_tree_reflow(&self, index: Option<usize>, count: usize) {
        let next = index.map(|i| (i, count > 50));
        if self.tree_reveal.replace(next) != next {
            if let Some(i) = index {
                self.reveal_row(i, count);
            }
        }
    }

    pub(super) fn reveal_row(&self,index:usize,count:usize) {
        if count>50 {
            self.scroll.scroll_to_item(index,gpui_kit::ScrollStrategy::Nearest);
        } else {
            self.short_scroll.scroll_to_item(index);
        }
    }

    // In-flight navigation or same-connection reload updates current_path before
    // the listing arrives; hold the previous confirmed origin while loading (`sftp-235`).
    fn pending_origin(&self) -> Option<&DirectoryBeforeNavigation> {
        if !self.loading && self.listing_request.is_none() {
            return None;
        }
        self.before_navigation.as_ref().filter(|old| old.connection == self.clipboard_connection)
    }

    /// Keep breadcrumbs and Copy current path on the same confirmed location
    /// while a new listing or same-connection reload is pending (`getNextSftpToolbarDisplayPath`, `sftp-235`).
    pub fn toolbar_display_path(&self) -> &str {
        match self.pending_origin() {
            Some(old) => next_sftp_toolbar_display_path(
                old.path.as_str(),
                Some(self.fs_key.as_str()),
                Some(self.fs_key.as_str()),
                self.current_path.as_str(),
                true,
            ),
            None => self.current_path.as_str(),
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.pending_origin().map_or(self.history_index, |old| old.history_index) > 0
    }

    pub fn can_go_forward(&self) -> bool {
        if let Some(old) = self.pending_origin() {
            return old.history_index + 1 < old.history.len();
        }
        self.history_index + 1 < self.history.len()
    }

    pub fn can_go_up(&self) -> bool {
        self.current_path != pane_root(&self.current_path)
    }

    pub(crate) fn can_duplicate(&self) -> bool {
        self.connection_status == ConnectionStatus::Connected
            && !self.fs_key.is_empty()
            && (self.is_local || self.host_id.as_ref().is_some_and(|id| !id.is_empty()))
    }

    pub fn is_disconnected_placeholder(&self) -> bool {
        !self.is_local && self.fs_key.is_empty() && self.connection_status == ConnectionStatus::Idle
    }

    pub(crate) fn reconcile_deleted(&mut self, targets: &[String], remaining: &[String]) {
        let mut deleted: HashSet<_> = targets.iter().map(String::as_str).collect();
        for path in remaining {
            deleted.remove(path.as_str());
        }
        let removed = |path: &str| {
            deleted.contains(path) || path.match_indices(path_separator(path)).any(|(i, _)| deleted.contains(&path[..i]))
        };
        let removed_name = |name: &str| removed(&join_posix_path(&self.current_path, name));
        self.selected_names.retain(|name| !removed_name(name));
        if self.selected_names.is_empty() { self.list_mouse_anchor = None; }
        self.selected_tree_paths.retain(|path| !removed(path));
        if self.last_selected_name.as_deref().is_some_and(removed_name) {
            self.last_selected_name = self.selected_names.iter().min().cloned();
        }
        if self.last_selected_tree_path.as_deref().is_some_and(removed) {
            self.last_selected_tree_path = self.selected_tree_paths.iter().min().cloned();
        }
        if self.keyboard_focus.as_deref().is_some_and(|focus| {
            if self.view_mode == SftpViewMode::Tree { removed(focus) } else { removed_name(focus) }
        }) {
            self.keyboard_focus = None;
        }
    }

    fn remember_directory(&mut self) {
        if self.before_navigation.is_none() {
            self.before_navigation = Some(DirectoryBeforeNavigation {
                connection: self.clipboard_connection,
                path: self.current_path.clone(),
                history: self.history.clone(),
                history_index: self.history_index,
                selected_names: self.selected_names.clone(),
                last_selected_name: self.last_selected_name.clone(),
                selected_tree_paths: self.selected_tree_paths.clone(),
                last_selected_tree_path: self.last_selected_tree_path.clone(),
                keyboard_focus: self.keyboard_focus.clone(),
                keyboard_range: self.keyboard_range,
                filter_query: self.filter_query.clone(),
            });
        }
    }

    fn begin_directory_change(&mut self) {
        if self.history.is_empty() {
            self.push_history(&self.current_path.clone());
        }
        if let Some(saved) = self.pending_origin() {
            let (entries, index) = (saved.history.clone(), saved.history_index);
            self.history = entries;
            self.history_index = index;
        }
        self.remember_directory();
    }

    pub(super) fn begin_refresh(&mut self) {
        // A refresh inherits an optimistic step only on the same connection
        // and destination. A replacement connection owns a fresh rollback
        // point, even if the tab ID, endpoint and path are unchanged.
        if let Some(old) = &self.before_navigation {
            if old.connection != self.clipboard_connection {
                self.before_navigation = None;
                self.history.clear();
                self.history_index = 0;
            } else if !self.history.get(self.history_index)
                .is_some_and(|target| same_navigation_path(target, &self.current_path))
            {
                self.history.clone_from(&old.history);
                self.history_index = old.history_index;
                self.before_navigation = None;
            }
        }
        if self.history.is_empty() {
            self.push_history(&self.current_path.clone());
        }
        self.remember_directory();
        self.clear_directory_selection();
    }

    fn push_history(&mut self, path: &str) {
        if path.is_empty() || self.history.get(self.history_index)
            .is_some_and(|current| same_navigation_path(current, path))
        {
            return;
        }
        self.history.truncate(self.history_index + 1);
        self.history.push(path.to_owned());
        const MAX_HISTORY: usize = 50;
        let expired = self.history.len().saturating_sub(MAX_HISTORY);
        self.history.drain(..expired);
        self.history_index = self.history.len() - 1;
    }

    pub(crate) fn confirm_connection_directory(&mut self, home: String, path: &str, resumed: bool) {
        self.home_path = home;
        if !resumed {
            self.history.clear();
            self.history_index = 0;
        }
        self.push_history(path);
        if !resumed || !same_navigation_path(path, &self.current_path) {
            self.reset_tree();
            self.set_navigation_path(path.to_owned());
        } else {
            self.current_path = path.to_owned();
            self.path_input = path.to_owned();
        }
        self.confirm_directory();
    }

    pub fn confirm_directory(&mut self) {
        if let Some(old) = self.before_navigation.take().filter(|old| old.path != self.current_path) {
            // Back/forward are optimistic. Commit the observed path as a new
            // branch if the step no longer matches the confirmed directory.
            if !self.history.get(self.history_index)
                .is_some_and(|path| same_navigation_path(path, &self.current_path))
            {
                if self.history == old.history {
                    self.history_index = old.history_index;
                }
                self.push_history(&self.current_path.clone());
            }
            if !same_navigation_path(&old.path, &self.current_path) {
                self.filter_query.clear();
            }
            self.list_file_draft.clear();
            self.list_folder_draft.clear();
            self.reset_tree();
        }
        self.listing_request = None;
    }

    pub(super) fn reset_tree(&mut self) {
        self.tree_cache.clear();
        self.tree_requests.clear();
        self.tree_last_click = None;
        self.expanded_tree_paths.clear();
        self.loading_tree_paths.clear();
        self.error_tree_paths.clear();
    }

    pub fn listing_still_wanted(&self, requested: &str) -> bool {
        requested == "~" || requested.is_empty() || self.current_path == requested
    }

    pub fn restore_directory(&mut self) {
        self.listing_request = None;
        let Some(saved) = self.before_navigation.take() else { return };
        if !same_navigation_path(&self.current_path, &saved.path) {
            self.filter_query = saved.filter_query;
        }
        self.current_path = saved.path;
        self.history = saved.history;
        self.history_index = saved.history_index;
        self.selected_names = saved.selected_names;
        self.last_selected_name = saved.last_selected_name;
        self.selected_tree_paths = saved.selected_tree_paths;
        self.last_selected_tree_path = saved.last_selected_tree_path;
        self.keyboard_focus = saved.keyboard_focus;
        self.keyboard_range = saved.keyboard_range;
        if self.path_edit.is_none() {
            self.path_input = self.current_path.clone();
        }
    }

    // A failed listing may restore the path, but should not resurrect a
    // previous selection after the user moved to another pane or cleared it.
    pub(super) fn dismiss_selection(&mut self) {
        self.clear_directory_selection();
        if let Some(saved) = &mut self.before_navigation {
            saved.selected_names.clear();
            saved.selected_tree_paths.clear();
            saved.last_selected_name = None;
            saved.last_selected_tree_path = None;
            saved.keyboard_focus = None;
        }
    }

    fn clear_directory_selection(&mut self) {
        self.tree_last_click = None;
        self.list_mouse_anchor = None;
        self.selected_names.clear();
        self.last_selected_name = None;
        self.selected_tree_paths.clear();
        self.last_selected_tree_path = None;
        self.keyboard_focus = None;
    }

    pub fn navigate_to(&mut self, raw_path: &str) {
        let next = pane_path(raw_path, &self.current_path, &self.home_path);
        if next == self.current_path {
            self.path_edit = None;
            self.path_input = next;
            self.path_suggestion = None;
            return;
        }
        self.begin_directory_change();
        self.push_history(&next);
        self.set_navigation_path(next);
    }

    fn set_navigation_path(&mut self, next: String) {
        if !same_navigation_path(&self.current_path, &next) {
            self.filter_query.clear();
        }
        self.current_path = next.clone();
        self.path_input = next;
        self.path_edit = None;
        self.path_suggestion = None;
        self.clear_directory_selection();
    }

    pub fn go_back(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.begin_directory_change();
        self.history_index -= 1;
        self.set_navigation_path(self.history[self.history_index].clone());
        true
    }

    pub fn go_forward(&mut self) -> bool {
        if !self.can_go_forward() {
            return false;
        }
        self.begin_directory_change();
        self.history_index += 1;
        self.set_navigation_path(self.history[self.history_index].clone());
        true
    }

    pub fn go_up(&mut self) -> bool {
        if !self.can_go_up() {
            return false;
        }
        let parent = parent_posix_path(&self.current_path);
        self.navigate_to(&parent);
        true
    }

    /// Explicit breadcrumb, Home and bookmark visits re-list even the current
    /// directory. Submitting an unchanged path editor is a no-op instead.
    pub(super) fn visit_directory(&mut self, path: &str) {
        if path == self.current_path {
            self.begin_refresh();
        }
        self.navigate_to(path);
    }

    pub fn go_home(&mut self) {
        let home = self.home_path.clone();
        self.visit_directory(&home);
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TabStrip {
    // The drag preview owns the id. Cancellation outside the strip drops it too.
    pub dragging: std::rc::Rc<std::cell::RefCell<std::rc::Weak<String>>>,
    pub handle: gpui_kit::ScrollHandle,
    pub active: std::rc::Rc<std::cell::RefCell<String>>,
    pub focused: std::rc::Rc<Cell<Option<usize>>>,
}

/// Container for one side (Left or Right) of the dual-pane SFTP view.
#[derive(Debug, Clone)]
pub struct SftpPaneState {
    pub(crate) strip: TabStrip,
    // The initial press must survive redraws before GPUI starts the drag.
    pub column_press: std::rc::Rc<Cell<gpui_kit::Pixels>>,
    pub side: SftpPaneSide,
    pub tabs: Vec<SftpTabState>,
    pub active_tab_id: String,
    pub bookmarks: Vec<SftpBookmark>,
}

impl SftpPaneState {
    pub fn active_tab(&self) -> Option<&SftpTabState> {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .or_else(|| self.tabs.first())
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut SftpTabState> {
        let active_id = self.active_tab_id.clone();
        if let Some(pos) = self.tabs.iter().position(|t| t.id == active_id) {
            self.tabs.get_mut(pos)
        } else {
            self.tabs.first_mut()
        }
    }

    pub fn is_path_bookmarked(&self, path: &str) -> bool {
        let normalized = absolute_sftp_path(path);
        self.bookmarks.iter().any(|b| b.path == normalized)
    }
}

