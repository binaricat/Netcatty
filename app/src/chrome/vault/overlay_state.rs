use super::*;

pub(crate) fn quick_connect_host_protocol(target: &QuickConnectTarget) -> HostProtocol {
    match target.protocol {
        Some(QuickConnectProtocol::Rdp) => HostProtocol::Rdp,
        Some(QuickConnectProtocol::Vnc) => HostProtocol::Vnc,
        None => HostProtocol::Ssh,
    }
}

// ---------------------------------------------------------------------------
// Vault Overlay / Dialog State Global (QuickConnect, Rename/Delete/Move Group, Group Selection)
// ---------------------------------------------------------------------------

pub const KEY_RENAME_GROUP_INPUT: &str = "vault-dialog.rename_group";

#[derive(Debug, Clone)]
pub struct VaultQuickConnectOverlay {
    pub target: QuickConnectTarget,
    pub warnings: Vec<String>,
    pub raw_input: String,
}

#[derive(Debug, Clone)]
pub struct RenameGroupDialogState {
    pub target_path: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DeleteGroupDialogState {
    pub group_paths: Vec<String>,
    pub managed_files: Vec<ManagedSshSource>,
    pub delete_hosts: bool,
    pub is_bulk: bool,
}

impl DeleteGroupDialogState {
    pub fn has_managed_groups(&self) -> bool {
        !self.managed_files.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct MoveSelectedHostsDialogState {
    pub target_group: String,
}

/// Pure validation helper for Rename Group dialog (`VaultView.tsx:1257-1296`, `02a-033`, `02a-091`).
pub fn validate_rename_group_input(
    target_path: &str,
    raw_name: &str,
    existing_groups: &[String],
) -> Result<String, &'static str> {
    use netcatty_domain::host_tree::{renamed_group_path, GroupRenameError};
    renamed_group_path(target_path, raw_name, existing_groups).map_err(|error| match error {
        GroupRenameError::Required => "vault.groups.errors.required",
        GroupRenameError::InvalidChars => "vault.groups.errors.invalidChars",
        GroupRenameError::DuplicatePath => "vault.groups.errors.duplicatePath",
    })
}

/// Pure filter helper for Move Selected Hosts group list (`VaultViewLayout.tsx:1979-1983`, `02a-165`):
/// hides implicit `"General"` unless explicitly created or has `"General/*"` child subgroups.
pub fn filter_move_target_group_paths(
    all_group_paths: &[String],
    custom_groups: &[String],
) -> Vec<String> {
    let has_general_child = all_group_paths.iter().any(|g| g.starts_with("General/"));
    let has_custom_general = custom_groups.iter().any(|g| g == "General");
    all_group_paths
        .iter()
        .filter(|path| path.as_str() != "General" || has_custom_general || has_general_child)
        .cloned()
        .collect()
}

#[derive(Default, Clone)]
pub struct VaultUiOverlayState {
    pub group_menu:Option<(String,Point<Pixels>)>,
    pub selected_group_paths: HashSet<String>,
    pub quick_connect: Option<VaultQuickConnectOverlay>,
    pub rename_group: Option<RenameGroupDialogState>,
    pub delete_group: Option<DeleteGroupDialogState>,
    pub move_hosts: Option<MoveSelectedHostsDialogState>,
}

impl VaultUiOverlayState {
    pub fn snapshot(input_owner: gpui_kit::WindowId, cx: &App) -> Self {
        crate::ui_bridge::WindowState::<Self>::get(input_owner, cx).cloned().unwrap_or_default()
    }

    pub fn update(input_owner: gpui_kit::WindowId, cx: &mut App, f: impl FnOnce(&mut Self)) {
        f(crate::ui_bridge::WindowState::<Self>::get_mut(input_owner, cx));
        cx.refresh_windows();
    }

    pub fn open_quick_connect(input_owner: gpui_kit::WindowId, raw_input: &str, cx: &mut App) {
        let parsed = parse_quick_connect_input_with_warnings(raw_input);
        let Some(target) = parsed.target else {
            return;
        };
        Self::update(input_owner, cx, |s| {
            s.quick_connect = Some(VaultQuickConnectOverlay {
                target,
                warnings: parsed.warnings,
                raw_input: raw_input.trim().to_string(),
            });
        });
    }

    pub fn open_rename_group(target_path: String, window: &mut Window, cx: &mut App) {
        let input_owner = window.window_handle().window_id();
        let leaf = target_path
            .rsplit_once('/')
            .map(|(_, l)| l)
            .unwrap_or(&target_path)
            .to_string();
        let first_open = !UiInputRegistry::contains(input_owner, KEY_RENAME_GROUP_INPUT, cx);
        let placeholder = crate::chrome::i18n::Messages::current(cx).text("vault.groups.placeholder.example");
        let input = UiInputRegistry::ensure(KEY_RENAME_GROUP_INPUT, &leaf, placeholder, window, cx);
        if first_open {
            // One listener per registered field. Cursor navigation is not an edit.
            use gpui_kit::component::input::InputEvent;
            cx.subscribe(&input, move |_, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let overlay = crate::ui_bridge::WindowState::<Self>::get_mut(input_owner, cx);
                    if let Some(rename) = overlay.rename_group.as_mut() {
                        rename.error = None;
                    }
                }
            }).detach();
        }
        UiInputRegistry::set_value(KEY_RENAME_GROUP_INPUT, &leaf, window, cx);
        UiInputRegistry::focus(KEY_RENAME_GROUP_INPUT, window, cx);
        Self::update(input_owner, cx, |s| {
            s.group_menu = None;
            s.rename_group = Some(RenameGroupDialogState {
                target_path,
                error: None,
            });
        });
    }

    pub fn open_delete_group(
        input_owner: gpui_kit::WindowId,
        group_paths: Vec<String>,
        managed_files: Vec<ManagedSshSource>,
        is_bulk: bool,
        cx: &mut App,
    ) {
        Self::update(input_owner, cx, |s| {
            s.group_menu = None;
            s.delete_group = Some(DeleteGroupDialogState {
                group_paths,
                managed_files,
                delete_hosts: false,
                is_bulk,
            });
        });
    }

    pub fn open_move_hosts(input_owner: gpui_kit::WindowId, cx: &mut App) {
        Self::update(input_owner, cx, |s| {
            s.move_hosts = Some(MoveSelectedHostsDialogState {
                target_group: String::new(),
            });
        });
    }

    pub fn toggle_group_selected(input_owner: gpui_kit::WindowId, path: String, cx: &mut App) {
        Self::update(input_owner, cx, |s| {
            if !s.selected_group_paths.remove(&path) {
                s.selected_group_paths.insert(path);
            }
        });
    }

    pub fn clear_group_selection(input_owner: gpui_kit::WindowId, cx: &mut App) {
        if let Some(s) = crate::ui_bridge::WindowState::<Self>::get_existing_mut(input_owner, cx) {
            if !s.selected_group_paths.is_empty() {
                s.selected_group_paths.clear();
                cx.refresh_windows();
            }
        }
    }

    pub fn close_all_overlays(input_owner: gpui_kit::WindowId, cx: &mut App) -> bool {
        if let Some(s) = crate::ui_bridge::WindowState::<Self>::get_existing_mut(input_owner, cx) {
            let mut changed=s.group_menu.take().is_some();
            if s.quick_connect.take().is_some() {
                changed = true;
            }
            if s.rename_group.take().is_some() {
                changed = true;
            }
            if s.delete_group.take().is_some() {
                changed = true;
            }
            if s.move_hosts.take().is_some() {
                changed = true;
            }
            if changed {
                cx.refresh_windows();
                return true;
            }
        }
        false
    }
}

/// Official `:root { --radius: 0.65rem; }` (`netcatty-ref/index.html:38,64`) at 16px root font-size.
pub const OFFICIAL_ROOT_RADIUS_PX: f32 = 0.65 * 16.0;
/// Official `rounded-md` (`@theme { --radius-md: calc(var(--radius) - 2px); }` in
/// `netcatty-ref/index.css:99`) = `8.4px` for Vault header `Button` and `Input` controls
/// (`components/ui/button.tsx`, `components/ui/input.tsx`, `VaultViewLayout.tsx`).
/// Renders a ~6px top-row corner inset (`6,4,2,2,1,1,0` px) matching Electron, whereas
/// stock Tailwind `6.0px` only rendered a 4px inset (`4,2,1,1,0` px).
pub const VAULT_TOOLBAR_BUTTON_RADIUS: f32 = OFFICIAL_ROOT_RADIUS_PX - 2.0;
/// Official dropdown panel / menu item radii kept at 6px (`components/ui/dropdown.tsx`).
pub const VAULT_DROPDOWN_RADIUS: f32 = 6.0;
pub const VAULT_DROPDOWN_PADDING: f32 = 4.0;
pub const VAULT_DROPDOWN_ITEM_RADIUS: f32 = 6.0;
/// Official `rounded-xl` (12px) radius on `vault-surface` (`VaultViewLayout.tsx:933`).
pub const VAULT_SURFACE_RADIUS: f32 = 12.0;

/// Corner radii for the New Host split button (`outer_envelope`, `main_left`, `chevron_right`).
/// GPUI's `overflow_hidden()` clips to a rectangle rather than a rounded stencil, so the inner
/// split halves carry matching outer-side radii (mirroring `rounded-r-none` / `rounded-l-none`
/// in `VaultViewLayout.tsx:1089,1099`) so hover fills never paint square corners past the wrapper.
pub const fn vault_new_host_split_radii() -> (f32, f32, f32) {
    (
        VAULT_TOOLBAR_BUTTON_RADIUS,
        VAULT_TOOLBAR_BUTTON_RADIUS,
        VAULT_TOOLBAR_BUTTON_RADIUS,
    )
}

/// Official Vault toolbar auto collapse/expand animation timing & expanded max widths
/// (`VaultViewLayout.tsx:1074-1212`: `duration-200 ease-in-out`, `max-w-[260px]`, `max-w-[320px]`).
pub const VAULT_TOOLBAR_COLLAPSE_MS: u64 = 200;
pub const VAULT_NEW_HOST_EXPANDED_MAX_W: f32 = 260.0;
pub const VAULT_SESSION_ACTIONS_EXPANDED_MAX_W: f32 = 320.0;
pub(super) const VAULT_HEADER_GAP: f32 = 12.0;

/// Compute `(max_width_px, opacity, negative_margin_left_px)` for a Vault header
/// action cluster at resolved `openness` in `0.0..=1.0`.
pub fn toolbar_collapse_metrics_from_openness(
    openness: f32,
    expanded_max_w: f32,
    collapsed_margin_px: f32,
) -> (f32, f32, f32) {
    let openness = openness.clamp(0.0, 1.0);
    let max_w = expanded_max_w * openness;
    let ml = -collapsed_margin_px * (1.0 - openness);
    (max_w, openness, ml)
}

/// Compute `(max_width_px, opacity, negative_margin_left_px)` for an animated
/// Vault header action cluster at eased progress `delta` in `0.0..=1.0`.
#[cfg(test)]
pub fn toolbar_collapse_metrics(
    is_host_aside_open: bool,
    delta: f32,
    expanded_max_w: f32,
    collapsed_margin_px: f32,
) -> (f32, f32, f32) {
    let clamped = delta.clamp(0.0, 1.0);
    let openness = if is_host_aside_open {
        1.0 - clamped
    } else {
        clamped
    };
    toolbar_collapse_metrics_from_openness(openness, expanded_max_w, collapsed_margin_px)
}

/// Explicit 200ms ease-in-out state machine for the Vault toolbar auto-collapse/expand
/// transition.
///
/// Anchors the wall-clock start on the first post-mount animation frame (`PendingStart`
/// -> `Running`) so a heavy first-frame mount of `HostDetailsPanel` (especially under
/// software Vulkan / lavapipe) cannot consume the entire 200ms duration and snap in a
/// single frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolbarCollapseAnim {
    Idle {
        openness: f32,
    },
    PendingStart {
        start_openness: f32,
        target_openness: f32,
    },
    Running {
        started_at: Instant,
        start_openness: f32,
        target_openness: f32,
    },
}

impl ToolbarCollapseAnim {
    pub fn expanded() -> Self {
        Self::Idle { openness: 1.0 }
    }

    pub fn trigger(&mut self, collapsed: bool, now: Instant) {
        let current = self.sample(now);
        let target = if collapsed { 0.0 } else { 1.0 };
        if (current - target).abs() < 1e-4 {
            *self = Self::Idle { openness: target };
            return;
        }
        *self = Self::PendingStart {
            start_openness: current,
            target_openness: target,
        };
    }

    /// Sample current openness (`0.0` collapsed .. `1.0` expanded) at `now`.
    pub fn sample(&self, now: Instant) -> f32 {
        match *self {
            Self::Idle { openness } => openness,
            Self::PendingStart { start_openness, .. } => start_openness,
            Self::Running {
                started_at,
                start_openness,
                target_openness,
            } => {
                let duration_s = Duration::from_millis(VAULT_TOOLBAR_COLLAPSE_MS).as_secs_f32();
                let raw_t = (now.saturating_duration_since(started_at).as_secs_f32() / duration_s)
                    .clamp(0.0, 1.0);
                let eased = ease_in_out(raw_t);
                start_openness + (target_openness - start_openness) * eased
            }
        }
    }

    /// Advance one animation frame at `now`. Returns `true` if another frame should be
    /// scheduled, or `false` once settled in `Idle`.
    pub fn advance(&mut self, now: Instant) -> bool {
        match *self {
            Self::Idle { .. } => false,
            Self::PendingStart {
                start_openness,
                target_openness,
            } => {
                // Begin the 200ms timer after the mount frame has finished presenting,
                // seeded by one nominal 16ms tick so Frame 1 visibly starts moving.
                let started_at = now
                    .checked_sub(Duration::from_millis(16))
                    .unwrap_or(now);
                *self = Self::Running {
                    started_at,
                    start_openness,
                    target_openness,
                };
                true
            }
            Self::Running {
                started_at,
                target_openness,
                ..
            } => {
                let elapsed = now.saturating_duration_since(started_at);
                if elapsed >= Duration::from_millis(VAULT_TOOLBAR_COLLAPSE_MS) {
                    *self = Self::Idle {
                        openness: target_openness,
                    };
                    false
                } else {
                    true
                }
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        !matches!(self, Self::Idle { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultDropdown {
    ViewMode,
    TagFilter,
    Sort,
    NewHost,
}

#[derive(Debug, Clone, Default)]
pub struct VaultDropdownAnchors {
    pub(super) buttons: Rc<[Cell<Option<Bounds<Pixels>>>; 4]>,
    pub(super) viewport: Rc<[Cell<Pixels>; 4]>,
}

impl VaultDropdownAnchors {
    pub(super) fn track(&self, menu: VaultDropdown, open: bool) -> AnyElement {
        let anchors = self.clone();
        canvas(move |bounds, window, _| {
            let button_changed = anchors.buttons[menu as usize].replace(Some(bounds)) != Some(bounds);
            let height = window.viewport_size().height;
            let window_changed = anchors.viewport[menu as usize].replace(height) != height;
            if open && (button_changed || window_changed) {
                window.request_animation_frame();
            }
        }, |_, _, _, _| {}).absolute().inset_0().size_full().into_any_element()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum VaultModal {
    NewGroup,
    Import,
    Export,
    Serial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultAsideKind {
    Host,
    LocalShell,
    Group,
    Serial,
}

impl VaultAsideKind {
    /// VaultViewLayout keeps host creation and local sessions available
    /// when editing a group. The action clusters wrap below search.
    pub(crate) fn collapses_host_toolbar(self) -> bool {
        !matches!(self, Self::Group)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultListItem {
    Host(String),
    Group(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HostListPreferences {
    pub recent: bool,
    pub only_ungrouped: bool,
    pub select_before_connect: bool,
    pub show_sftp_tab: bool,
    pub shell_only_tab_numbers: bool,
    pub show_host_tree_sidebar: bool,
}

impl Global for HostListPreferences {}

impl HostListPreferences {
    pub fn set_show_host_tree_sidebar(value: bool, cx: &mut App) {
        if let Some(mut next) = cx.try_global::<Self>().copied().filter(|p| p.show_host_tree_sidebar != value) {
            next.show_host_tree_sidebar = value;
            cx.set_global(next);
            cx.refresh_windows();
        }
    }
    pub fn set_shell_only_tab_numbers(value: bool, cx: &mut App) {
        if let Some(mut next) = cx.try_global::<Self>().copied().filter(|prefs|prefs.shell_only_tab_numbers != value) {
            next.shell_only_tab_numbers = value;
            cx.set_global(next);
            cx.refresh_windows();
        }
    }
    pub fn publish(recent: bool, only_ungrouped: bool, select_before_connect: bool, show_sftp_tab: bool, cx: &mut App) {
        let shell_only_tab_numbers = cx.try_global::<Self>().is_some_and(|p|p.shell_only_tab_numbers);
        let show_host_tree_sidebar = cx.try_global::<Self>().is_none_or(|p| p.show_host_tree_sidebar);
        let next = Self { recent, only_ungrouped, select_before_connect, show_sftp_tab, shell_only_tab_numbers, show_host_tree_sidebar };
        if cx.try_global::<Self>() != Some(&next) {
            cx.set_global(next);
            cx.refresh_windows();
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum VaultAction {
    ToggleSidebarCollapsed,
    SelectNavSection(VaultNavSection),
    OpenSettings,
    ClearSearch,
    TriggerConnect,
    ToggleDropdown(VaultDropdown),
    CloseDropdown,
    SetViewMode(VaultViewMode),
    ToggleTagFilter(String),
    ClearTagFilters,
    EditTag(String),
    CancelTagEdit,
    DeleteTag(String),
    SetSortMode(VaultSortMode),
    ToggleMultiSelect,
    ToggleSelectHost(String),
    SelectAllHosts { hosts: HashSet<String>, groups: HashSet<String> },
    ClearSelection,
    DropHostList(host_drag::DropRequest),
    MoveSelectedToGroup(String),
    BulkConnectSelected,
    BulkDeleteSelected,
    SelectGroupBreadcrumb(Option<String>),
    ToggleTreeGroup(String),
    ExpandAllTreeGroups,
    CollapseAllTreeGroups,
    ClickItem(VaultListItem),
    FocusItem(VaultListItem),
    ClearItemFocus,
    RenameInline(VaultListItem),
    MarqueeSelection(HashSet<String>, bool),
    OpenFocusedItem,
    ActivateHost(String),
    EditHost(String),
    OpenHostContextMenu(String),
    OpenNewHostAside(HostProtocol),
    OpenNewLocalShellAside,
    OpenGroupAside(String),
    ConnectDesktop(String,HostProtocol),
    NewHostInGroup(String),
    NewSubgroup(String),
    RequestRemoveGroups(Vec<String>,bool),
    RemoveGroups(Vec<String>,bool,bool,Vec<ManagedSshSource>),
    SaveGroupAside,
    RenameGroupPath(String,String),
    OpenSerialAside,
    CloseAside,
    SelectAsideProtocol(HostProtocol),
    EnableAsideProtocol(HostProtocol),
    SwitchOnlyAsideProtocol(HostProtocol),
    RemoveAsideProtocol(HostProtocol),
    SelectAsideDistro(String),
    SelectAsideGroup(String),
    CreateAsideGroup(String),
    CycleAsideAuthMethod,
    TestHostConnection(Option<HostProtocol>),
    OpenHostAsideSubPanel(HostAsideSubPanel),
    ClearHostFormProxy,
    PopHostAsideSubPanel,
    HostIcon(HostIconPickerAction),
    SaveHostAside,
    SaveSerialAside,
    SaveLocalShellAside { connect: bool },
    ConnectSerialModal { save: bool },
    OpenModal(VaultModal),
    CloseModal,
    CreateNewGroup,
    DownloadImportTemplate,
    SelectImportFormat(netcatty_domain::importers::ImportFormat),
    SetImportStep(import_dialog::ImportStep),
    SetImportGroupMode(import_dialog::GroupMode),
    SelectImportGroup(String),
    UnmanageGroup(String),
    PickImport(netcatty_domain::importers::ImportFormat, import_dialog::FileChoice),
    PickPluginImport(netcatty_transport::plugin_host::HostImporter),
    CancelPluginImport,
    CommitPluginImport,
    CancelImportProgress,
    CloseImportProgress,
    ExportVaultFormat(crate::runtime::vault_runtime::ExportFormat),
    OpenLocalTerminal,
    Subpage(VaultSubpageAction),
}

pub struct VaultRenderProps<'a> {
    pub tree_hosts: &'a [netcatty_domain::models::Host],
    pub tokens: &'a NetcattyTokens,
    pub groups: &'a [HostGroup],
    pub custom_groups: &'a [String],
    pub group_configs: &'a [netcatty_domain::models::GroupConfig],
    pub ungrouped_hosts: &'a [HostEntry],
    pub host_meta: &'a HashMap<String, HostCardMeta>,
    pub search_matches: Option<&'a HashSet<String>>,
    pub viewport: &'a host_viewport::HostViewport,
    pub list_focus: &'a FocusHandle,
    pub focused_item: Option<&'a VaultListItem>,
    pub show_recent_hosts:bool,
    pub only_ungrouped_at_root:bool,
    pub nav_section: VaultNavSection,
    pub sidebar_collapsed: bool,
    pub view_mode: VaultViewMode,
    pub sort_mode: VaultSortMode,
    pub search_input: &'a Entity<InputState>,
    pub search_query: &'a str,
    pub all_tags: &'a [String],
    pub selected_tags: &'a HashSet<String>,
    pub tag_fields: Option<&'a tag_filter::TagFields>,
    pub selected_group_path: Option<&'a str>,
    pub editing_group_path: Option<&'a str>,
    pub tree_expanded_paths: &'a HashSet<String>,
    pub multi_select_mode: bool,
    pub selected_host_ids: &'a HashSet<String>,
    pub live_session_count: usize,
    pub active_dropdown: Option<VaultDropdown>,
    pub dropdown_anchors: VaultDropdownAnchors,
    pub active_aside: Option<VaultAsideKind>,
    pub toolbar_openness: f32,
    pub translucent_window: bool,
    pub host_aside: &'a HostAsideView<'a>,
    pub local_shell_aside: &'a LocalShellAsideView<'a>,
    pub active_modal: Option<VaultModal>,
    pub import_step: import_dialog::ImportStep,
    pub plugin_import: Option<&'a import_dialog::PluginImportUi>,
    pub import_progress: Option<&'a import_dialog::ImportProgress>,
    pub managed_groups: std::collections::HashSet<String>,
    pub import_destination: &'a import_dialog::DestinationForm,
    pub new_group_parent: Option<&'a str>,
    pub new_group_input: &'a Entity<InputState>,
    pub viewport_width: f32,
    pub subpages: &'a VaultSubpagesState,
}

