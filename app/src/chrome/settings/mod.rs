//! Standalone Settings window (`settingsWindow.cjs`, `SettingsPage.tsx`,
//! `settingsWindowChrome.ts`, `SettingsSearchControl.tsx`).
//!
//! Opens as a separate GPUI window (`980x720`, min `820x600`, title `"netcatty Settings"`,
//! Linux client decorations consistent with the main experiment window) rather than a
//! main-window work tab. Left sidebar (`w-56` = 224px) holds search and all 9 official
//! vertical tabs in exact order:
//! Application, Plugins, Appearance, Terminal, Shortcuts, SFTP, AI, Sync & Cloud, System.

pub mod search_catalog;
mod sidebar_search;
mod topics;
use topics::Topic;
mod sections;
pub(crate) mod font_zoom;
mod shortcut_chord;
pub(crate) use shortcut_chord::resolve_shortcuts;
pub(crate) use sections::{active_shortcut_for_keystroke, sftp_shortcut_defaults};
pub(crate) use shortcut_chord::matches_saved_snippet_shortcut;
pub(crate) mod tab_ai;
mod ai_privacy;
mod permission_grants;
mod tab_sftp;
pub(crate) use tab_sftp::apply_ssh_idle_ttl;
mod tab_sync;
mod sync_chat_history;
pub(crate) mod sync_feedback;
pub(crate) mod sync_dialogs;
mod sync_key_rotation;
mod sync_migration;
mod sync_plugins;
mod sync_disconnect;
mod backup_actions;
pub(crate) mod sync_oauth;
mod web_search;
mod title_preferences;
mod chat_storage;
mod ai_prompt_input;
mod quick_messages;
mod number_stepper;
mod user_skills;
pub(crate) mod title_naming;
mod cjk_font;
mod keyboard;
mod local_shell;
mod terminal_limits;
mod terminal_scrollback;
mod font_controls;
mod plugin_removal;
mod plugin_preferences;
mod plugin_install;
mod plugin_market_actions;
pub(crate) mod sync_overview;
mod tab_system;
mod desktop_recording_preferences;
mod session_log_preferences;
mod theme_pack_picker;

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_domain::crypto::DerivedMasterKey;
use netcatty_domain::models::{KeyBinding as DomainKeyBinding, KeyBindingExtra, KeywordHighlightRule};
use netcatty_settings_core::{normalize_keyword_highlight_rules, official_default_keyword_highlight_rules};
use netcatty_transport::local_pty::{
    clear_dir_contents_detailed, discover_local_shells, get_temp_dir_info,
    reset_custom_temp_dir, set_custom_temp_dir,
};
use netcatty_forms::{NcInput, NcInputSize};
use netcatty_ui::prelude::*;
use serde_json::{Value, json};

use crate::macos_traffic_light_position;
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::runtime::sidepanel_runtime::LiveSidePanelController;
use crate::runtime::sync_runtime::{SyncProviderConfig, SyncRuntime};
use crate::runtime::vault_runtime::VaultRuntime;
use crate::theme::{
    AccentMode, AppearanceStore, NetcattyTokens, mix_srgb, parse_hsl_token,
    watch_desktop_appearance, ui_font,
};
use crate::tokio_bridge::TokioRuntime;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

gpui_kit::actions!(netcatty_settings, [CloseSettingsWindowAction]);


mod helpers;
mod hydration;
mod state_defaults;
mod types;
mod view_init;
mod view_navigation;
mod view_persist;
mod view_render;

pub use helpers::*;
pub use netcatty_domain::locale::resolve_supported_locale;
pub use search_catalog::SettingsPlatform;
#[cfg(test)]
pub use search_catalog::filter_settings_search_catalog;
pub(crate) use hydration::saved_http_proxy;
pub use hydration::{
    build_github_issue_url, normalize_command_timeout_sec,
    normalize_max_iterations, normalize_tool_output_max_chars, official_default_command_blocklist,
    sanitize_proxy_url, toggle_select_popover_id,
};
pub use types::*;

#[allow(unused_imports)]
pub(crate) use hydration::hydrate_appearance_from_runtime;
#[allow(unused_imports)]
pub(crate) use state_defaults::{
    close_settings_window, open_or_focus_settings_window, settings_window, show_settings_tab, update_panel_preset_status,
};
#[allow(unused_imports)]
pub(crate) use types::default_external_agents;

#[allow(unused_imports)]
use self::{
    helpers::*,
    hydration::*,
    state_defaults::*,
    types::*,
};

/// Keep pending work cancellable on window close without retaining every
/// completed request for the lifetime of a long-lived settings window.
#[derive(Default)]
pub(crate) struct SettingsTasks(Vec<Task<()>>);

impl SettingsTasks {
    pub(crate) fn push(&mut self, task: Task<()>) {
        self.0.retain(|pending| !pending.is_ready());
        if !task.is_ready() {
            self.0.push(task);
        }
    }
}

pub struct SettingsWindowView {
    input_owner: gpui_kit::WindowId,
    lock_screen:crate::shell::SecondaryWindowLock,
    interface_font_picker:cjk_font::Picker,
    notes_font_picker:cjk_font::Picker,
    primary_font_picker:cjk_font::Picker,
    cjk_picker: cjk_font::Picker,
    installed_font_families: Vec<String>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) ai_privacy_error_focus: FocusHandle,
    pub(crate) ai_privacy_confirm_discard: bool,
    pub(crate) ai_privacy_opener_focus: FocusHandle,
    pub(crate) appearance: Entity<AppearanceStore>,
    pub(crate) active_tab: SettingsTab,
    selected_topics: HashMap<SettingsTab, Topic>,
    search_results: sidebar_search::Results,
    pub(crate) search_opener: FocusHandle,
    pub(crate) nav_focus: FocusHandle,
    nav_scroll: ScrollHandle,
    pub(crate) search_expanded: bool,
    pub(crate) chrome_sizing_expanded: bool,
    pub(crate) search_active_index: usize,
    pub(crate) highlighted_anchor_id: Option<&'static str>,
    pub(crate) mcp_focus: tab_ai::external_mcp::DialogFocus,
    mcp_http_copy_failed: bool,
    mcp_block_copy_failed: Option<&'static str>,
    mcp_copy_feedback: Option<(&'static str, uuid::Uuid)>,
    pub(crate) open_select_id: Option<String>,
    select_triggers: std::cell::RefCell<HashMap<String, FocusHandle>>,
    select_options: Vec<FocusHandle>,
    select_scroll: ScrollHandle,
    sync_history_scroll: ScrollHandle,
    select_active: usize,
    pub(crate) settings_runtime: Option<SettingsRuntime>,
    pending_local_reset: Option<VaultRuntime>,
    pub(crate) vault_runtime: Option<VaultRuntime>,
    pub(crate) proxy_choices: Vec<(String, String)>,
    pub(crate) sync_runtime: Arc<tokio::sync::Mutex<SyncRuntime>>,
    pub(crate) sidepanel_controller: Option<Arc<LiveSidePanelController>>,
    pub(crate) state: SettingsState,
    pub(crate) bg_tasks: SettingsTasks,
    pub(crate) codex_auth: tab_ai::codex_auth::CodexAuth,
    plugin_settings_owner: WeakEntity<crate::shell::NetcattyShell>,
    external_mcp_approvals: Vec<crate::chrome::overlays::PendingExternalMcpApproval>,
    plugin_preferences: Option<plugin_preferences::Form>,
    github_download_task: Option<Task<()>>,
    update_download_task: Option<Task<()>>,
    update_badge_timer: Option<Task<()>>,
    credential_check: bool,
    credential_availability: Option<bool>,
    theme_pack_error: Option<(crate::theme::ResolvedThemeMode, String)>,
    theme_transition: crate::theme::transition::WindowTheme,
    displayed_palette:Option<NetcattyTokens>,
    recording_storage:desktop_recording_preferences::RecordingStorage,
    session_log_clear: session_log_preferences::ClearState,
    plugin_removal: Option<plugin_removal::Confirmation>,
    migration: sync_migration::Panel,
    sync_plugins: sync_plugins::Panel,
    sync_disconnect: Option<sync_disconnect::Request>,
    codebuddy_editor: std::cell::RefCell<Option<tab_ai::codebuddy_config::Editor>>,
    claude_editor: std::cell::RefCell<Option<tab_ai::claude_config::Editor>>,
    claude_open: std::cell::Cell<Option<bool>>,
    cursor_probe: Option<(Option<String>, bool)>,
    cursor_form: Option<tab_ai::cursor::Form>,
    blocklist: Option<tab_ai::blocklist::Editor>,
    search_form:Option<web_search::Form>,
    title_picker:title_preferences::Picker,
    chat_storage:chat_storage::Measurement,
    quick_editor: Option<quick_messages::Editor>,
    user_skills: user_skills::State,
    plugin_list_revision: u64,
    local_backups_loaded: bool,
    pub(crate) backup_controls: tab_sync::BackupControls,
    ai_agent_probe_seen: u64,
    agent_dialog: Option<&'static str>,
    agent_close: FocusHandle,
    pending_plugin_ids: std::collections::HashSet<String>,
    titlebar_drag_pending: Rc<Cell<bool>>,
    shell_ui:local_shell::ShellUi,
    settings_focus:keyboard::Focus,
    /// Last painted overflow state of the settings scroll pane, so the in-flow scrollbar
    /// gutter and thumb appear on the first frame after a tab makes the pane overflow.
    scroll_pane_overflow: Rc<Cell<Option<bool>>>,
    /// The toast hub subscription is started on the first render.
    toast_hub_started: bool,
    startup_delay_field: Entity<gpui_kit::component::input::InputState>,
    keepalive_fields: [Entity<gpui_kit::component::input::InputState>; 2],
    reconnect_interval_field: Entity<gpui_kit::component::input::InputState>,
    pub(crate) scrollback_field: Entity<gpui_kit::component::input::InputState>,
    terminal_limit_fields: [Entity<gpui_kit::component::input::InputState>; 11],
    paste_threshold_field: Option<Entity<gpui_kit::component::input::InputState>>,
    word_separators_field: Option<Entity<gpui_kit::component::input::InputState>>,
    shift_enter_field: Option<Entity<gpui_kit::component::input::InputState>>,
    pub(crate) system_auth_provider: std::sync::Arc<dyn crate::shell::app_lock_system_auth::SystemAuthProvider>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShortcutRecordingTarget {
    Primary,
    NewExtra,
    Extra(usize),
}

#[derive(Clone)]
struct ShortcutRecording {
    id: &'static str,
    scheme: HotkeyScheme,
    target: ShortcutRecordingTarget,
    expected_extras: Option<Vec<KeyBindingExtra>>,
    previous_modifiers: Modifiers,
}


#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
