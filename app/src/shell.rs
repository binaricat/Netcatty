//! Main-window chrome shell (`AppView.tsx` equivalent).
//!
//! Structure:
//! - Root vertical column filling the window (`Mona Sans` UI font, sharp corners)
//! - Top tab bar: 36px (`h-9`) with official `Vaults` & `SFTP` root tabs + session tabs
//! - Body area filling remaining height:
//!   - When `active_tab_id == "vault"` (default on launch): official `VaultView`
//!     (left `VaultNavSidebar`, `VaultPageHeader`, grid/list/tree host collections,
//!     New Host split button + menu, inline New Host / Local Shell asides)
//!   - When `active_tab_id == "sftp"`: SFTP placeholder
//!   - When on a session/work tab (SSH, Telnet, Mosh, ET, RDP, VNC, Local, or Editor):
//!     existing 220px `TerminalHostTreeSidebar` + center terminal / remote desktop pane.

pub(crate) mod ai_context;
mod chat_history_files;
pub(crate) mod chat_manager;
mod command_history;
mod browser_bookmarks;
mod host_browser;
#[cfg(target_os = "linux")]
pub(crate) use host_browser::viewport as browser_viewport;
mod script_dialog;
mod recording_save;
mod log_appearance;
#[cfg(all(target_os = "linux", not(test)))]
mod session_document_portal;
mod session_log_actions;
mod desktop_recordings;
mod desktop_playback;
mod active_chrome;
pub(crate) use active_chrome::sync_window_title;
mod quick_script_editor;
mod session_names;
mod script_library;
#[cfg(all(test, feature = "ui-tests"))]
mod script_package_tests;
mod script_banner;
#[cfg(all(test,feature="ui-tests"))]
mod compose_directory_tests;
#[cfg(all(test,feature="ui-tests"))]
mod terminal_search_tests;
mod vault_snippet_run;
pub(crate) mod terminal_appearance;
#[cfg(target_os = "macos")]
mod macos_osc;
#[cfg(windows)]
mod windows_osc;
#[cfg(all(test, feature="ui-tests"))]
mod snippet_target_tests;
mod host_form;
mod host_agent;
mod host_probe;
mod host_editor_surface;
mod host_protocol;
#[cfg(all(test, feature = "ui-tests"))]
mod host_surface_tests;
mod identity_form;
mod note_export;
mod key_export;
mod group_form;
mod vnc_port_input;
mod vault_tree;
mod vault_tags;
mod vault_export;
mod vault_import;
mod vault_plugin_import;
mod quick_connect;
mod deep_link;
mod startup_landing;
mod remote_desktop_launch;
#[cfg(all(test,feature="ui-tests"))]
mod ssh_multifactor_tests;
#[cfg(all(test,feature="ui-tests"))]
mod ssh_startup_tests;
#[cfg(all(test,feature="ui-tests"))]
mod ssh_route_progress_tests;
#[cfg(all(test, feature="ui-tests"))]
mod settings_scroll_tests;
#[cfg(all(test, feature="ui-tests"))]
mod ai_search_jump_tests;
#[cfg(all(test, feature="ui-tests"))]
mod sftp_association_tests;
#[cfg(all(test, feature="ui-tests", unix))]
mod terminal_emulation_tests;
#[cfg(all(test, feature="ui-tests", unix))]
mod terminal_sidebar_resize_tests;
#[cfg(all(test, feature="ui-tests", unix))]
mod workspace_append_shortcut_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod wave5_chrome_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod tab_menu_shortcut_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod workspace_side_panel_sync_tests;
#[cfg(all(test, feature="ui-tests", unix))]
mod font_zoom_tests;
mod ssh_reconnect;
mod ssh_login;
mod password_assist;
mod sidebar_files;
mod system_tmux;
mod system_actions;
mod system_ports;
#[cfg(all(test, feature = "ui-tests"))]
mod forward_feedback_tests;
mod system_containers;
mod terminal_file_drop;
mod workspace_drag_split;
mod workspace_restore;
mod closed_tab_history;
mod ssh_cwd;
mod editor_setup;
mod osc7_setup;
use workspace_restore::TerminalCopyAction;
mod workspace_copy;
mod workspace_add;
mod workspace_desktop;
#[cfg(all(test, feature = "ui-tests"))]
mod workspace_detach_tests;
mod terminal_shortcuts;
mod workspace_add_dialog;
mod terminal_clipboard;
mod system_desktop;
#[cfg(test)]
mod ui_test_support;
#[cfg(all(test, feature = "ui-tests", target_os = "macos"))]
mod settings_capture_tests;
#[cfg(all(test, feature="ui-tests"))]
mod opacity_persistence_tests;
#[cfg(all(test, feature="ui-tests"))]
pub(crate) fn offline_test_window(cx: &App) -> bool {
    cx.has_global::<ui_test_support::OfflineHome>()
}
#[cfg(all(test, feature="ui-tests"))]
mod vault_dropdown_tests;
mod editor_actions;
mod tab_order;
mod editor_window;
mod app_lock;
pub(crate) mod app_lock_runtime;
pub(crate) mod app_lock_system_auth;
pub(crate) mod close_guard;
pub(crate) mod global_hotkey;
pub(crate) mod terminal_popup;
use crate::chrome::sftp::global_center::{self, Bucket as TransferBucket};
pub(crate) use app_lock::{LockScreenSnapshot,SecondaryWindowLock};
#[cfg(all(test,feature="ui-tests"))]
mod sftp_auth_tests;
#[cfg(all(test, feature="ui-tests"))]
mod transfer_center_tests;
#[cfg(all(test,feature="ui-tests",unix))]
mod transfer_overwrite_tests;
#[cfg(all(test,feature="ui-tests"))]
mod sync_settings_tests;
mod sync_refresh;
mod auto_sync;
#[cfg(any(windows, target_os = "macos"))]
mod online;
#[cfg(target_os = "linux")]
#[path = "shell/online/linux.rs"]
mod online;
pub(crate) mod auto_launch;
pub(crate) mod tray;
#[cfg(all(test,feature="ui-tests"))]
mod provider_badge_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod app_icon_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod permission_grants_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod permission_grants_geometry_tests;
#[cfg(all(test, feature = "ui-tests", unix))]
mod managed_agent_settings_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod release_check_settings_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod ai_privacy_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod toast_tests;
#[cfg(all(test,feature="ui-tests"))]
mod search_settings_tests;
#[cfg(all(test,feature="ui-tests"))]
mod plugin_settings_tests;
#[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
mod plugin_picker_window;
#[cfg(all(test,feature="ui-tests"))]
mod theme_pack_tests;
#[cfg(all(test,feature="ui-tests",unix))]
mod custom_theme_tests;
mod sftp_actions;
#[cfg(all(test, feature = "ui-tests"))]
mod sftp_encoding_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod sftp_open_with_tests;
mod sftp_dual_pane;
#[cfg(all(test, feature = "ui-tests"))]
mod host_picker_keyboard_tests;
mod vault_names;
mod sftp_chmod;
mod known_host_store;
mod port_forward;
mod port_forward_runtime;
mod compose_snippets;
mod sftp_archives;
#[cfg(all(test, feature = "ui-tests"))]
mod ai_interaction_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod ai_scripts_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod session_log_auto_tests;
#[cfg(all(test, feature = "ui-tests", target_os = "linux"))]
mod job_turn_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod remote_keyboard_grab_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod compose_interaction_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod locale_interaction_tests;
mod sftp_entries;

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
#[cfg(test)]
use netcatty_domain::models::KeyType as DomainKeyType;
#[cfg(test)]
use netcatty_terminal::TerminalConfig;
use netcatty_terminal::{
    SplitDirection as TermSplitDirection, TerminalToolbarItem,
    TerminalViewCallbacks,
};
use netcatty_transport::host_browser::HostBrowserTunnel;
use netcatty_transport::script_runner::{
    ScriptHostMetadata, ScriptLanguage, ScriptRecorder, ScriptRunHandle, ScriptRunRequest,
    ScriptRunStatus as TransportScriptRunStatus, ScriptRunner, ScriptTriggerEngine,
};
use netcatty_transport::{
    DockerAction, LocalPtyConfig, RdpConfig, SshConnectConfig,
    SystemdAction, VncConfig,
};
use parking_lot::Mutex;

use crate::chrome::distro_avatar::HostAvatarOverride;
use crate::chrome::editor::{CodeEditorState, EditorAction, render_editor_view};
use crate::chrome::host_tree::HostTreeUiState;
use crate::chrome::overlays::{
    AppLockFocusHandles, AppLockGateInput, AppLockOverlayState, AppLockReason, AppLockUnlockError,
    DEFAULT_APP_LOCK_IDLE_TIMEOUT_MIN, HostContextMenuState, OverlayAction, QuickConnectState,
    QuickControlsState, QuickSwitcherItem, ToastHub, TopBarPopover, TopTabContextKind,
    TopTabContextMenuState, is_app_lock_text_edit_shortcut,
    next_app_lock_focus_index, normalize_app_lock_timeout_minutes, render_app_lock_overlay,
    render_external_mcp_approvals_host, render_host_context_menu, render_quick_connect_wizard,
    render_quick_controls_popover, render_quick_switcher, render_sync_status_popover,
    render_tab_overflow_popover, render_toast_stack, render_top_tab_context_menu, should_render_app_lock_gate_children, toast_error, toast_info,
    toast_success, ExternalMcpApprovalDecision, PendingExternalMcpApproval,
};
use crate::chrome::remote_desktop_pane::RemoteDesktopAction;
use crate::chrome::settings::open_or_focus_settings_window;
use crate::chrome::sftp::{
    SftpAction, SftpModalState, SftpPaneSide, SftpTransferStatus, SftpWorkspaceState,
    render_sftp_view,
};
use crate::chrome::side_panel::state::ScriptRunStatus as UiScriptRunStatus;
use crate::chrome::side_panel::{
    SidePanelAction, SidePanelDock, SidePanelState, SidePanelTool, SplitDirection,
    render_side_panel,
};
use crate::chrome::terminal_pane::TerminalTopbarAction;
use crate::chrome::top_tabs::{EDITOR_TAB_ID_PREFIX, EditorTopTabItem, TopTabsAction};
use crate::chrome::vault::aside::{
    HostAsideInteractiveState, HostAsideSubPanel, HostAsideView,
    LocalShellAsideView, render_vault_delete_confirm_dialog,
};
use crate::ui_bridge::{
    ResizeLayoutGlobal, ResizeTarget, UiInputRegistry, resize_drag_handle,
};
use crate::chrome::vault::host_collection::HostCardMeta;
use crate::chrome::vault::host_icon::{
    HostIconPickerAction, HostIconPresentation, HostIconPickerState,
};
use crate::chrome::vault::keychain::KeychainAction;
use crate::chrome::vault::known_hosts::KnownHostsAction;
use crate::chrome::vault::port_forwarding::PortForwardAction;
use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
use crate::chrome::vault::snippets::{SnippetKind, SnippetsAction};
use crate::chrome::vault::subpages::{VaultSubpageAction, VaultSubpageEffect, VaultSubpagesState};
use crate::chrome::vault::{
    ToolbarCollapseAnim, VaultAction, VaultAsideKind, VaultDropdown, VaultModal, VaultRenderProps,
    render_vault_view,
};
use crate::chrome::{host_tree, terminal_pane, top_tabs};
use crate::model::{
    HostEntry, HostGroup, HostProtocol, SFTP_TAB_ID, SessionStatus, VAULT_TAB_ID, VaultNavSection,
    VaultSortMode, VaultViewMode, WorkTabItem, WorkTabKind,
};
use crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController;
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::runtime::sftp_runtime::LiveSftpController;
use crate::runtime::sidepanel_runtime::LiveSidePanelController;
use crate::runtime::sync_runtime::SyncRuntime;
use crate::runtime::terminal_runtime::{
    TerminalLaunchSpec, TerminalRuntimeCallbacks, TerminalSessionManager, launch_spec_from_host,
};
use crate::runtime::vault_runtime::VaultRuntime;
use crate::runtime::workspace_runtime::LiveWorkspaceController;
use crate::theme::{
    AppearanceStore, watch_desktop_appearance, ui_font,
};
use crate::tokio_bridge::TokioRuntime;

gpui_kit::actions!(
    netcatty_shell,
    [
        ToggleQuickSwitcher,
        OpenSettingsAction,
        NewLocalShellAction,
        ReopenClosedTabAction,
        CloseActiveTabAction,
        SwitchTab1,
        SwitchTab2,
        SwitchTab3,
        SwitchTab4,
        SwitchTab5,
        SwitchTab6,
        SwitchTab7,
        SwitchTab8,
        SwitchTab9,
        SplitHorizontalAction,
        SplitVerticalAction,
        DismissOverlayAction,
    ]
);

pub fn bind_global_keybindings(cx: &mut App) {
    // Escape goes to a focused remote canvas (grab or not, as Electron's canvas key handler does),
    // so shell overlay dismissal must not claim it; pane popovers still close in the pane handler.
    let escape = Some("NetcattyShell && !remote_desktop_canvas");
    // Escape can restore a side-panel overlay, but never a magnified terminal.
    cx.bind_keys([KeyBinding::new("escape", DismissOverlayAction, escape)]);
}

enum TerminalUiCommand {
    Toolbar(TerminalToolbarItem),
    EnterReconnect,
    CleanExit(std::sync::Weak<crate::runtime::terminal_runtime::LiveTerminalAdapter>),
    ZmodemDownload(
        std::sync::Weak<crate::runtime::terminal_runtime::LiveTerminalAdapter>,
        Result<crate::runtime::terminal_runtime::upload::download::Download, String>,
    ),
    ZmodemUpload(
        std::sync::Weak<crate::runtime::terminal_runtime::LiveTerminalAdapter>,
        Result<crate::runtime::terminal_runtime::upload::RemoteUpload, String>,
    ),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShellWindowRole {
    Primary,
    SessionPeer,
}

struct PaneMagnifyContext {
    terminal_ids: Vec<String>,
    side_panel_ids: Vec<String>,
    focused: String,
    last: Option<netcatty_domain::pane_magnification::PaneMagnifyTarget>,
    magnified: Option<netcatty_domain::pane_magnification::PaneMagnifyTarget>,
}

/// Shared update availability state populated by startup auto-update check or Settings > System.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AvailableUpdateState {
    pub latest_version: Option<String>,
    pub release_url: Option<String>,
    pub dismissed: bool,
}

impl gpui_kit::Global for AvailableUpdateState {}

/// A manual request supersedes a delayed or in-flight automatic check.
#[derive(Clone,Copy,PartialEq,Eq)]
pub(crate) struct ReleaseCheckEpoch(u64);
impl gpui_kit::Global for ReleaseCheckEpoch {}
impl ReleaseCheckEpoch {
    pub(crate) fn begin(cx:&mut gpui_kit::App)->Self {
        let next=Self(cx.try_global::<Self>().map_or(1,|n|n.0.wrapping_add(1)));
        cx.set_global(next);
        next
    }
    pub(crate) fn current(self,cx:&gpui_kit::App)->bool{
        cx.try_global::<Self>()==Some(&self)
    }
}
pub(crate) struct LastReleaseCheck(pub u64);
impl gpui_kit::Global for LastReleaseCheck {}
pub(crate) struct AutoUpdatePreferenceChanged;
impl gpui_kit::Global for AutoUpdatePreferenceChanged {}

/// Lazily allocated `SftpWorkspaceState` wrapper for auxiliary auth/host-key modals
/// (`port_auth`, `host_probe_auth`) so cold startup avoids duplicating full dual-pane SFTP state.
#[derive(Default)]
pub(super) struct LazySftpAuth(Option<Box<SftpWorkspaceState>>);

impl LazySftpAuth {
    pub(super) fn visible_modal(&self) -> Option<&SftpModalState> {
        self.0.as_deref().and_then(SftpWorkspaceState::visible_modal)
    }

    pub(super) fn state(&self) -> Option<&SftpWorkspaceState> {
        self.0.as_deref()
    }

    pub(super) fn state_mut(&mut self) -> &mut SftpWorkspaceState {
        self.0.get_or_insert_with(Default::default)
    }

    pub(super) fn apply(&mut self, action: SftpAction) {
        if let Some(state) = self.0.as_deref_mut() {
            state.apply(action);
            if state.visible_modal().is_none() {
                self.0 = None;
            }
        }
    }
}

pub struct NetcattyShell {
    window_role: ShellWindowRole,
    input_owner: gpui_kit::WindowId,
    command_history: command_history::CommandHistory,
    focus_handle: FocusHandle,
    appearance: Entity<AppearanceStore>,
    tabs: Vec<WorkTabItem>,
    tab_order: Vec<String>,
    last_visible_tab_order: Vec<String>,
    tab_close_batch: Option<tab_order::CloseBatch>,
    checking_busy_tabs: bool,
    #[cfg(target_os = "macos")]
    vault_idle: vault_idle::VaultIdle,
    active_tab_id: String,
    last_keyboard_workspace:String,
    previous_active_tab: Option<String>,
    closed_tab_history: Vec<netcatty_domain::closed_tab_history::ClosedTabEntry>,
    groups: Vec<HostGroup>,
    ungrouped_hosts: Vec<HostEntry>,
    active_host_id: Option<String>,
    sidebar_open: bool,
    sidebar_motion: host_tree::motion::SidebarMotion,
    last_visible_tree_tokens: Option<crate::theme::NetcattyTokens>,
    titlebar_drag_pending: Rc<Cell<bool>>,
    editor_window: Option<AnyWindowHandle>,
    closing_editor_window: bool,
    source_waiting_for_editor_close: Option<AnyWindowHandle>,
    root_tabs_anim_gen: u64,
    session_log_choosers: HashMap<String, u64>,
    next_id_seq: u64,

    // Vault homepage state
    vault_nav_section: VaultNavSection,
    vault_view_mode: VaultViewMode,
    vault_sort_mode: VaultSortMode,
    vault_search_input: Entity<InputState>,
    vault_selected_tags: HashSet<String>,
    vault_selected_group_path: Option<String>,
    vault_tree_expanded_paths: HashSet<String>,
    vault_tree_filter: Option<vault_tree::TreeFilter>,
    vault_host_viewport: crate::chrome::vault::host_viewport::HostViewport,
    sidebar_host_viewport: crate::chrome::vault::host_viewport::HostViewport,
    sidebar_toolbar_layout:host_tree::toolbar::Layout,
    sftp_toolbar_layout: crate::chrome::sftp::sidebar_toolbar::Layout,
    vault_name_subscription:Option<Subscription>,
    vault_pending_named_group:Option<String>,
    vault_list_focus: FocusHandle,
    vault_focused_item: Option<crate::chrome::vault::VaultListItem>,
    vault_multi_select: bool,
    show_sftp_tab: bool,
    vault_selected_hosts: HashSet<String>,
    vault_dropdown: Option<VaultDropdown>,
    known_hosts_mounted: bool,
    known_hosts_auto_imported: bool,
    vault_dropdown_anchors: crate::chrome::vault::VaultDropdownAnchors,
    vault_tag_fields: Option<crate::chrome::vault::tag_filter::TagFields>,
    vault_aside: Option<VaultAsideKind>,
    host_editor_width: f32,
    vault_toolbar_anim: ToolbarCollapseAnim,
    vault_toolbar_anim_frame_scheduled: bool,
    vault_modal: Option<VaultModal>,
    vault_import_request: Option<Task<()>>,
    plugin_import: Option<Box<vault_plugin_import::Session>>,
    vault_import_step: crate::chrome::vault::import_dialog::ImportStep,
    vault_import_progress: Option<crate::chrome::vault::import_dialog::ImportProgress>,
    import_destination: crate::chrome::vault::import_dialog::DestinationForm,

    parked_host_editor: host_editor_surface::ParkedHostEditor,
    host_editor_scroll: ScrollHandle,
    work_editor_active: bool,
    work_editor_opened: Option<netcatty_domain::models::Host>,

    // New/Edit Host aside state
    aside_editing_host_id: Option<String>,
    aside_editing_group_path: Option<String>,
    host_form_initial: Option<host_form::HostFormInitial>,
    host_copy_draft:Option<netcatty_domain::models::Host>,
    protocol_dialog: Option<host_protocol::ProtocolDialog>,
    aside_protocol: HostProtocol,
    aside_distro: String,
    aside_group: String,
    plugin_host_draft: Option<Entity<crate::chrome::vault::aside::plugin_connection::PluginDraft>>,
    aside_icon_picker: HostIconPickerState,
    aside_auth_method: &'static str,
    aside_sub_panel: Option<HostAsideSubPanel>,
    aside_serial_baud: u32,
    aside_label_input: Entity<InputState>,
    aside_hostname_input: Entity<InputState>,
    aside_port_input: Entity<InputState>,
    aside_username_input: Entity<InputState>,
    aside_password_input: Entity<InputState>,
    aside_domain_input: Entity<InputState>,

    // New Local Shell aside state
    local_label_input: Entity<InputState>,
    local_shell_input: Entity<InputState>,
    local_start_dir_input: Entity<InputState>,
    local_startup_cmd_input: Entity<TextareaState>,

    // New Group modal input
    new_group_parent: Option<String>,
    new_group_input: Entity<InputState>,

    // Vault subpages, Dual-Pane SFTP, Built-in Editor, Side Panel & Overlays
    vault_subpages: VaultSubpagesState,
    theme_transition: crate::theme::transition::WindowTheme,
    chrome_palette_cache: Option<(netcatty_terminal::TerminalTheme, crate::theme::NetcattyTokens)>,
    log_replays: log_appearance::LogReplayTabs,
    sftp_state: SftpWorkspaceState,
    trusted_host_keys:Arc<known_host_store::TrustedHostKeys>,
    port_auth: LazySftpAuth,
    host_probe: Option<host_probe::HostProbe>,
    host_probe_auth: LazySftpAuth,
    host_probe_cancel:Option<tokio_util::sync::CancellationToken>,
    host_agent_status:host_agent::AgentStatus,
    forward_autostart_pending:bool,
    pending_tray_forwards: Vec<(String, bool)>,
    stopping_forwards:HashMap<String,(Option<u64>,bool)>,
    saved_forwards: Entity<port_forward_runtime::SavedForwardRuntime>,
    editor_state: CodeEditorState,
    side_panel_state: SidePanelState,
    tabs_scroll_handle: ScrollHandle,
    active_tab_scroll: top_tabs::scroll::ActiveTabScroll,
    desktop_drop: Option<(String, netcatty_terminal::SplitDropHint)>,
    workspace_add_dialog: Option<workspace_add_dialog::WorkspaceAddDialog>,
    quick_switcher_open: bool,
    quick_switcher_previous_focus: Option<FocusHandle>,
    quick_shells:Vec<netcatty_transport::LocalShellInfo>,
    pending_cwd_persist: Option<gpui_kit::Task<()>>,
    restored_workspaces:std::collections::BTreeMap<String,crate::runtime::workspace_runtime::RestoredWorkspace>,
    local_sessions:HashMap<String,netcatty_domain::models::settings::RestoredLocalShell>,
    quick_switcher_input: Entity<InputState>,
    quick_switcher_selected: usize,
    quick_switcher_keyboard_nav: bool,
    quick_switcher_pointer: Option<(f32, f32)>,
    quick_switcher_scroll: ScrollHandle,
    quick_connect: QuickConnectState,
    quick_connect_endpoint_input: Entity<InputState>,
    quick_connect_domain_input: Entity<InputState>,
    quick_connect_ports: Vec<Entity<InputState>>,
    transient_hosts: HashMap<String, netcatty_domain::models::Host>,
    selected_protocol_ports: HashMap<String,(HostProtocol,u16)>,
    quick_connect_username_input: Entity<InputState>,
    quick_connect_password_input: Entity<InputState>,
    quick_controls: QuickControlsState,
    pending_external_mcp_approvals: Vec<PendingExternalMcpApproval>,
    external_mcp_always_allowed: HashSet<String>,
    tab_overflow: crate::chrome::overlays::TabOverflowMenu,
    top_bar_popover: Option<TopBarPopover>,
    transfer_bucket: TransferBucket,
    transfer_expanded: std::collections::HashSet<String>,
    transfer_show_background: bool,
    transfer_trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    sync_trigger_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    tab_context_menu: Option<TopTabContextMenuState>,
    workspace_tab_ids: std::collections::HashSet<String>,
    session_name_dialog: Option<session_names::NameDialog>,
    host_context_menu: Option<HostContextMenuState>,
    editor_sessions: std::collections::HashMap<String, editor_setup::Setup>,
    app_locked: bool,
    startup_landing: startup_landing::StartupLanding,
    pending_deep_links: Vec<netcatty_domain::launch_args::LaunchIntent>,
    app_lock_presented: bool,
    last_auto_prompted_lock_epoch: Option<u64>,
    app_lock_input: Entity<InputState>,
    app_lock_focus: AppLockFocusHandles,
    app_lock_state: AppLockOverlayState,
    app_lock_runtime: Entity<app_lock_runtime::AppLockRuntime>,
    system_auth_provider: Arc<dyn app_lock_system_auth::SystemAuthProvider>,
    terminal_popups: terminal_popup::TerminalPopupRegistry,
    pending_quit_transfers_count: Option<usize>,
    transfers_confirmed_force_close: bool,
    is_quitting: bool,
    last_settings_mtime: Option<std::time::SystemTime>,
    pending_delete_hosts: Option<Vec<String>>,
    pending_ai_selections: HashMap<String, Vec<String>>,

    // Live Wave 3/5 runtime controllers
    vault_runtime: Option<VaultRuntime>,
    settings_runtime: Option<SettingsRuntime>,
    #[allow(dead_code)]
    sync_runtime: Arc<tokio::sync::Mutex<SyncRuntime>>,
    sync_recovery: Option<crate::runtime::sync_runtime::RecoveryPreview>,
    auto_sync_prefs: Option<auto_sync::Preferences>,
    sync_activation_fallback: bool,
    pending_sync: auto_sync::PendingEdits,
    workspace_controller: LiveWorkspaceController,
    sftp_controller: Arc<LiveSftpController>,
    rdp_vnc_controller: Arc<LiveRemoteDesktopController>,
    desktop_targets: HashMap<String, remote_desktop_launch::DesktopSessionTarget>,
    remote_fullscreen: crate::chrome::remote_desktop_pane::Fullscreen,
    desktop_playback_entered_fullscreen: bool,
    desktop_capture_files: Vec<std::path::PathBuf>,
    desktop_log_ids: HashMap<String, desktop_recordings::DesktopLog>,
    system_desktop: system_desktop::SystemDesktopClients,
    sidepanel_controller: Option<Arc<LiveSidePanelController>>,
    plugin_prompts: std::collections::VecDeque<plugin_requests::Prompt>,
    plugin_tab_ids: Vec<String>,
    sftp_local_loaded: bool,
    sidebar_files:sidebar_files::SidebarFiles,
    /// Maps open editor tab `(host_label, path)` to the backing SFTP `fs_key` for live saves.
    editor_reads: HashMap<String, uuid::Uuid>,
    editor_open_request: Option<crate::chrome::sftp::state::OpenEditorRequest>,
    editor_close_owner: Option<PendingSftpOwnerAction>,

    // Wave 5 native embedded Host Browser (WKWebView) + real Script Engine
    browser_address_input: Entity<InputState>,
    host_browsers: host_browser::BrowserSessions,
    script_runner: Arc<ScriptRunner>,
    script_dialogs: script_dialog::ScriptDialogs,
    recording_save: Option<recording_save::RecordingSave>,
    terminal_screen_exports:std::collections::HashSet<String>,
    paste_confirmation: Option<(gpui_kit::WeakEntity<netcatty_terminal::TerminalView>,u64)>,
    script_library: script_library::ScriptLibrary,
    /// Last directory-probe policy per session. Terminal command submission reads
    /// this cache instead of borrowing NetcattyShell, which panics while the shell
    /// is already being updated (script library click).
    cwd_probe_policies: HashMap<String, std::rc::Rc<std::cell::Cell<Option<bool>>>>,
    quick_script_editor: Option<quick_script_editor::QuickScriptEditor>,
    #[allow(dead_code)]
    script_triggers: Arc<ScriptTriggerEngine>,
    script_recorder: Arc<recording_save::RecordingSessions>,
    active_script_handles: HashMap<String, ScriptRunHandle>,
    connect_runs: HashMap<String, String>,
    session_activity: HashSet<String>,
    osc_notification_limiter: netcatty_terminal::OscNotificationLimiter,
    open_external_url: Option<Arc<dyn Fn(&str) -> std::io::Result<()> + Send + Sync>>,
    catty_opened_sessions: ai_context::OpenedSessionOwnership,
    catty_reconnect_budget: ai_context::ReconnectBudget,
    #[cfg(target_os = "linux")]
    x11_window_id: Option<u32>,

    _subscriptions: Vec<Subscription>,
    input_subscriptions: Vec<Subscription>,
}

#[derive(Clone, Debug)]
pub(super) enum PendingSftpOwnerAction {
    CloseTab {
        side: SftpPaneSide,
        tab_id: String,
    },
    DisconnectTab {
        side: SftpPaneSide,
        tab_id: String,
    },
    SwitchTabTarget {
        side: SftpPaneSide,
        tab_id: String,
        target: crate::chrome::sftp::state::SftpSwitchTarget,
    },
}

impl PendingSftpOwnerAction {
    pub(super) fn owner_tab_id(&self) -> &str {
        match self {
            Self::CloseTab { tab_id, .. }
            | Self::DisconnectTab { tab_id, .. }
            | Self::SwitchTabTarget { tab_id, .. } => tab_id,
        }
    }
}

pub(crate) fn host_avatar_override(domain_host: &netcatty_domain::models::Host) -> Option<HostAvatarOverride> {
    let appearance=HostIconPickerState::from_host(domain_host);
    let custom_icon=domain_host.icon_id.filter(|_|appearance.use_custom_type).map(|icon|icon.icon_name());
    let custom_color_hex=(appearance.color_manual || custom_icon.is_some()).then(||appearance.effective_color_hex());
    if custom_icon.is_some() || custom_color_hex.is_some() {
        Some(HostAvatarOverride {
            custom_icon,
            custom_color_hex,
        })
    } else {
        None
    }
}


mod boot;
mod boot_workspace;
mod overlay_sftp_dispatch;
mod quick_switcher_actions;
#[cfg(target_os = "macos")]
mod vault_idle;
mod render;
mod render_root;
mod plugin_requests;
mod plugin_terminal;
mod plugin_placements;
mod plugin_commands;
mod plugin_terminal_menus;
mod plugin_application_menu;
pub(crate) use plugin_application_menu::{refresh_plugin_application_menu, application_menu_button};
#[cfg(all(test,feature="ui-tests"))]
mod plugin_placement_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod plugin_snippet_tests;
mod plugin_setting_targets;
pub(crate) use plugin_setting_targets::plugin_setting_targets;
pub(crate) use render_root::group_path_for_host;
mod shortcut_actions;
mod side_panel_dispatch;
mod top_tabs_dispatch;
mod vault_dispatch;
mod vault_host_actions;
mod vault_host_actions_kbi;
mod window_layout;

#[cfg(test)]
#[path = "shell/shell_tests.rs"]
mod tests;
