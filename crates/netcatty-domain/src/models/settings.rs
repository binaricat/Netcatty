//! Wire-compatible application settings covering all 9 Settings tabs with official defaults.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::SftpBookmark;

mod desktop_companion;
pub mod terminal_input;
use terminal_input::{default_shift_enter_text, default_multiline_paste_min_lines};
pub use desktop_companion::{DesktopRestoreSource, SessionDesktopCompanion};
pub mod http_proxy;

pub const DEFAULT_TERMINAL_WORD_SEPARATORS: &str = " ()[]{}'\"";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBindingExtra {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pc: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyBinding {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<KeyBindingExtra>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeywordHighlightRule {
    pub id: String,
    pub label: String,
    pub patterns: Vec<String>,
    pub color: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customized: Option<bool>,
}

pub fn default_keyword_highlight_rules() -> Vec<KeywordHighlightRule> {
    vec![
        KeywordHighlightRule {
            id: "error".into(),
            label: "Error".into(),
            patterns: vec![
                r"\[error\]".into(),
                r"\[err\]".into(),
                r"\berror\b".into(),
                r"\bfail(ed)?\b".into(),
                r"\bfatal\b".into(),
                r"\bcritical\b".into(),
                r"\bexception\b".into(),
            ],
            color: "#F87171".into(),
            enabled: true,
            customized: None,
        },
        KeywordHighlightRule {
            id: "warning".into(),
            label: "Warning".into(),
            patterns: vec![
                r"\[warn(ing)?\]".into(),
                r"\bwarn(ing)?\b".into(),
                r"\bcaution\b".into(),
                r"\bdeprecated\b".into(),
            ],
            color: "#FBBF24".into(),
            enabled: true,
            customized: None,
        },
        KeywordHighlightRule {
            id: "ok".into(),
            label: "OK".into(),
            patterns: vec![
                r"\[ok\]".into(),
                r"\bok\b".into(),
                r"\bsuccess(ful)?\b".into(),
                r"\bpassed\b".into(),
                r"\bcompleted\b".into(),
                r"\bdone\b".into(),
            ],
            color: "#34D399".into(),
            enabled: true,
            customized: None,
        },
        KeywordHighlightRule {
            id: "info".into(),
            label: "Info".into(),
            patterns: vec![
                r"\[info\]".into(),
                r"\[notice\]".into(),
                r"\[note\]".into(),
                r"\bnotice\b".into(),
                r"\bnote\b".into(),
            ],
            color: "#3B82F6".into(),
            enabled: true,
            customized: None,
        },
        KeywordHighlightRule {
            id: "debug".into(),
            label: "Debug".into(),
            patterns: vec![
                r"\[debug\]".into(),
                r"\[trace\]".into(),
                r"\[verbose\]".into(),
                r"\bdebug\b".into(),
                r"\btrace\b".into(),
                r"\bverbose\b".into(),
            ],
            color: "#A78BFA".into(),
            enabled: true,
            customized: None,
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSettings {
    #[serde(default = "default_scrollback")]
    pub scrollback: u32,
    #[serde(default = "default_true")]
    pub draw_bold_in_bright_colors: bool,
    #[serde(default = "default_term_type")]
    pub terminal_emulation_type: String,
    #[serde(default = "default_startup_delay_ms", deserialize_with = "read_startup_delay")]
    pub startup_command_delay_ms: u32,
    #[serde(default = "default_true")]
    pub font_ligatures: bool,
    #[serde(default = "default_true")]
    pub font_smoothing: bool,
    #[serde(default = "default_font_weight")]
    pub font_weight: u16,
    #[serde(default = "default_font_weight_bold")]
    pub font_weight_bold: u16,
    #[serde(default)]
    pub line_padding: f32,
    #[serde(default)]
    pub fallback_font: String,
    #[serde(default = "default_cursor_shape")]
    pub cursor_shape: String,
    #[serde(default = "default_true")]
    pub cursor_blink: bool,
    #[serde(default = "default_cursor_bar_width")]
    pub cursor_bar_width: f32,
    #[serde(default)]
    pub highlight_cursor_line: bool,
    #[serde(default = "default_min_contrast")]
    pub minimum_contrast_ratio: f32,
    // Keyboard
    #[serde(default)]
    pub alt_as_meta: bool,
    #[serde(default)]
    pub option_arrow_word_jump: bool,
    #[serde(default = "default_true")]
    pub shift_enter_newline_enabled: bool,
    #[serde(default = "default_shift_enter_text", deserialize_with = "terminal_input::read_shift_enter_text")]
    pub shift_enter_newline_text: String,
    #[serde(default)]
    pub shift_enter_force_text: bool,
    #[serde(default)]
    pub kitty_keyboard_protocol_enabled: bool,
    #[serde(default = "default_true")]
    pub scroll_on_input: bool,
    #[serde(default)]
    pub scroll_on_output: bool,
    #[serde(default)]
    pub scroll_on_key_press: bool,
    #[serde(default = "default_true")]
    pub scroll_on_paste: bool,
    #[serde(default)]
    pub smooth_scrolling: bool,
    #[serde(default)]
    pub hibernate_hidden_tabs: bool,
    #[serde(default = "default_hibernate_delay")]
    pub hibernate_hidden_tabs_delay_sec: u32,
    #[serde(default = "default_hibernate_keep")]
    pub hibernate_keep_renderer_count: u32,
    #[serde(default = "default_true")]
    pub hibernate_skip_alt_screen: bool,
    // Mouse & selection
    #[serde(default = "default_context_menu")]
    pub right_click_behavior: String,
    #[serde(default)]
    pub show_context_menu_over_fullscreen_apps: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub middle_click_behavior: String,
    #[serde(default)]
    pub copy_on_select: bool,
    #[serde(default = "default_true")]
    pub normalize_text_on_copy: bool,
    #[serde(default = "default_word_separators")]
    pub word_separators: String,
    #[serde(default = "default_link_modifier")]
    pub link_modifier: String,
    /// Per regression guard #15 #11: MUST default to `false` so exit errors stay readable!
    #[serde(default)]
    pub auto_close_on_exit: bool,
    #[serde(default = "default_disconnected_notice_mode")]
    pub disconnected_notice_mode: String,
    #[serde(default = "default_tab_double_click")]
    pub tab_double_click_behavior: String,
    // Keyword highlighting
    #[serde(default = "default_true")]
    pub keyword_highlight_enabled: bool,
    #[serde(default = "default_keyword_highlight_rules")]
    pub keyword_highlight_rules: Vec<KeywordHighlightRule>,
    // Local shell
    #[serde(default)]
    pub local_shell: String,
    #[serde(default)]
    pub local_shell_args: Vec<String>,
    #[serde(default)]
    pub local_start_dir: String,
    // SSH connection
    #[serde(default = "default_true")]
    pub verify_host_keys: bool,
    #[serde(default)]
    pub temporary_connections_allow_legacy_algorithms: bool,
    #[serde(default)]
    pub temporary_connections_network_device_mode: bool,
    #[serde(default = "default_keepalive_interval")]
    pub keepalive_interval: u32,
    #[serde(default = "default_keepalive_count_max")]
    pub keepalive_count_max: u32,
    #[serde(default = "default_true")]
    pub ssh_auto_reconnect_enabled: bool,
    #[serde(default = "default_reconnect_interval", deserialize_with = "read_reconnect_interval")]
    pub ssh_auto_reconnect_interval: u32,
    #[serde(default)]
    pub x11_display: String,
    // Host info bar & stats
    #[serde(default = "default_true")]
    pub show_host_info_bar: bool,
    #[serde(default = "default_address")]
    pub host_info_bar_title_mode: String,
    #[serde(default = "default_true")]
    pub show_server_stats: bool,
    #[serde(default = "default_stats_refresh")]
    pub server_stats_refresh_interval: u32,
    // Paste & OSC & scrollback
    #[serde(default)]
    pub disable_bracketed_paste: bool,
    #[serde(default)]
    pub auto_upload_clipboard_image_on_paste: bool,
    #[serde(default)]
    pub confirm_before_multiline_paste: bool,
    #[serde(default = "default_multiline_paste_min_lines", deserialize_with = "terminal_input::read_paste_lines")]
    pub multiline_paste_confirm_min_lines: u32,
    #[serde(default = "default_true")]
    pub clear_wipes_scrollback: bool,
    #[serde(default)]
    pub preserve_selection_on_input: bool,
    #[serde(default)]
    pub force_prompt_new_line: bool,
    #[serde(default = "default_osc52")]
    pub osc52_clipboard: String,
    #[serde(default = "default_always")]
    pub osc_notifications: String,
    #[serde(default = "default_agent")]
    pub dynamic_tab_title_mode: String,
    #[serde(default)]
    pub show_line_timestamps: bool,
    #[serde(default = "default_true")]
    pub autocomplete_enabled: bool,
    #[serde(default)]
    pub autocomplete_ghost_text: bool,
    #[serde(default = "default_true")]
    pub autocomplete_popup_menu: bool,
    #[serde(default = "default_hint")]
    pub password_prompt_assist: String,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl TerminalSettings {
    pub fn middle_click_action(&self) -> &'static str {
        match self.middle_click_behavior.as_str() {
            "context-menu" => "context-menu",
            "disabled" => "disabled",
            "paste" => "paste",
            _ if self.extras.get("middleClickPaste").and_then(Value::as_bool) == Some(false) => {
                "disabled"
            }
            _ => "paste",
        }
    }
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            scrollback: default_scrollback(),
            draw_bold_in_bright_colors: true,
            terminal_emulation_type: default_term_type(),
            startup_command_delay_ms: default_startup_delay_ms(),
            font_ligatures: true,
            font_smoothing: true,
            font_weight: default_font_weight(),
            font_weight_bold: default_font_weight_bold(),
            line_padding: 0.0,
            fallback_font: String::new(),
            cursor_shape: default_cursor_shape(),
            cursor_blink: true,
            cursor_bar_width: default_cursor_bar_width(),
            highlight_cursor_line: false,
            minimum_contrast_ratio: default_min_contrast(),
            alt_as_meta: false,
            option_arrow_word_jump: false,
            shift_enter_newline_enabled: true,
            shift_enter_newline_text: default_shift_enter_text(),
            shift_enter_force_text: false,
            kitty_keyboard_protocol_enabled: false,
            scroll_on_input: true,
            scroll_on_output: false,
            scroll_on_key_press: false,
            scroll_on_paste: true,
            smooth_scrolling: false,
            hibernate_hidden_tabs: false,
            hibernate_hidden_tabs_delay_sec: default_hibernate_delay(),
            hibernate_keep_renderer_count: default_hibernate_keep(),
            hibernate_skip_alt_screen: true,
            right_click_behavior: default_context_menu(),
            show_context_menu_over_fullscreen_apps: false,
            middle_click_behavior: default_paste(),
            copy_on_select: false,
            normalize_text_on_copy: true,
            word_separators: default_word_separators(),
            link_modifier: default_link_modifier(),
            auto_close_on_exit: false,
            disconnected_notice_mode: default_disconnected_notice_mode(),
            tab_double_click_behavior: default_tab_double_click(),
            keyword_highlight_enabled: true,
            keyword_highlight_rules: default_keyword_highlight_rules(),
            local_shell: String::new(),
            local_shell_args: Vec::new(),
            local_start_dir: String::new(),
            verify_host_keys: true,
            temporary_connections_allow_legacy_algorithms: false,
            temporary_connections_network_device_mode: false,
            keepalive_interval: default_keepalive_interval(),
            keepalive_count_max: default_keepalive_count_max(),
            ssh_auto_reconnect_enabled: true,
            ssh_auto_reconnect_interval: default_reconnect_interval(),
            x11_display: String::new(),
            show_host_info_bar: true,
            host_info_bar_title_mode: default_address(),
            show_server_stats: true,
            server_stats_refresh_interval: default_stats_refresh(),
            disable_bracketed_paste: false,
            auto_upload_clipboard_image_on_paste: false,
            confirm_before_multiline_paste: false,
            multiline_paste_confirm_min_lines: default_multiline_paste_min_lines(),
            clear_wipes_scrollback: true,
            preserve_selection_on_input: false,
            force_prompt_new_line: false,
            osc52_clipboard: default_osc52(),
            osc_notifications: default_always(),
            dynamic_tab_title_mode: default_agent(),
            show_line_timestamps: false,
            autocomplete_enabled: true,
            autocomplete_ghost_text: false,
            autocomplete_popup_menu: true,
            password_prompt_assist: default_hint(),
            extras: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    #[serde(default)]
    pub providers: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_provider_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_model_id: Option<String>,
    #[serde(default = "default_confirm")]
    pub global_permission_mode: String, // "observer" | "confirm" | "auto"
    #[serde(default = "default_mcp")]
    pub tool_integration_mode: String, // "mcp" | "skills"
    #[serde(default)]
    pub command_blocklist: Vec<String>,
    #[serde(default = "default_ai_cmd_timeout")]
    pub command_timeout: u32,
    #[serde(default = "default_ai_max_iter")]
    pub max_iterations: u32,
    #[serde(default = "default_true")]
    pub show_terminal_selection_action: bool,
    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl AiSettings {
    pub fn agent_available(row: &Value) -> bool {
        row["enabled"] == true && row["available"] != false
            && ["sdkBackend", "acpCommand"].iter()
                .any(|key|row[key].as_str().is_some_and(|s|!s.is_empty()))
    }

    /// The Electron identifier is only a reference to a configured agent.
    /// Retain an unavailable selection so a draft cannot go to the wrong provider.
    pub fn default_agent_id(&self) -> &str {
        let selected = self.extras.get("defaultAgentId").and_then(Value::as_str);
        let rows = self.extras.get("externalAgents").and_then(Value::as_array);
        let (Some(id), Some(rows)) = (selected.filter(|id| !id.is_empty()), rows) else {
            return "catty";
        };
        if rows.iter().any(|row| {
            row["id"] == id && row["enabled"] == true
                && (Self::agent_available(row) || row["available"] == false)
        }) {
            id
        } else {
            "catty"
        }
    }

    pub fn session_message_cap(&self) -> usize {
        self.extras
            .get("sessionMessageCap")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()))
            .filter(|n| n.is_finite())
            .map(|n| n.round().clamp(50., 2000.) as usize)
            .unwrap_or(200)
    }
    pub fn response_idle_seconds(&self) -> u32 {
        self.extras
            .get("responseIdleTimeout")
            .and_then(Value::as_f64)
            .map(|n| n.clamp(1.0, 86_400.0) as u32)
            .unwrap_or(120)
    }
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            providers: Vec::new(),
            active_provider_id: None,
            active_model_id: None,
            global_permission_mode: default_confirm(),
            tool_integration_mode: default_mcp(),
            command_blocklist: Vec::new(),
            command_timeout: default_ai_cmd_timeout(),
            max_iterations: default_ai_max_iter(),
            show_terminal_selection_action: true,
            extras: BTreeMap::new(),
        }
    }
}

/// Complete wire-compatible `AppSettings` matching `SyncPayload['settings']`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    // Appearance
    #[serde(default = "default_theme_mode")]
    pub theme: String, // "light" | "dark" | "system"
    #[serde(default = "default_light_ui_theme")]
    pub light_ui_theme_id: String,
    #[serde(default = "default_dark_ui_theme")]
    pub dark_ui_theme_id: String,
    #[serde(default = "default_accent_mode")]
    pub accent_mode: String, // "theme" | "custom"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_accent: Option<String>,
    #[serde(default = "default_ui_font")]
    pub ui_font_family_id: String,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    #[serde(default = "default_opacity")]
    pub window_opacity: f32,
    #[serde(default)]
    pub window_background_blur: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_css: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_code_font_size: Option<f32>,

    // Terminal
    #[serde(default = "default_terminal_theme")]
    pub terminal_theme: String,
    #[serde(default)]
    pub follow_app_terminal_theme: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_theme_dark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_theme_light: Option<String>,
    #[serde(default = "default_terminal_font")]
    pub terminal_font_family: String,
    #[serde(default = "default_terminal_font_size")]
    pub terminal_font_size: f32,
    #[serde(default)]
    pub terminal_settings: TerminalSettings,
    #[serde(default)]
    pub auto_close_on_exit_default_migrated: bool,
    #[serde(default)]
    pub terminal_side_panel_auto_open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_side_panel_auto_open_tab: Option<String>,
    #[serde(default)]
    pub local_shell_side_panel_auto_open: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_shell_side_panel_auto_open_tab: Option<String>,
    #[serde(default)]
    pub custom_terminal_themes: Vec<Value>,

    // Keyboard & navigation
    #[serde(default)]
    pub custom_key_bindings: BTreeMap<String, KeyBinding>,
    #[serde(default)]
    pub editor_word_wrap: bool,

    // SFTP
    #[serde(default = "default_sftp_double_click")]
    pub sftp_double_click_behavior: String, // "open" | "transfer"
    #[serde(default)]
    pub sftp_auto_sync: bool,
    #[serde(default)]
    pub sftp_show_hidden_files: bool,
    #[serde(default = "default_true")]
    pub sftp_use_compressed_upload: bool,
    #[serde(default = "default_true")]
    pub sftp_use_packed_download: bool,
    #[serde(default = "default_true")]
    pub sftp_skip_unchanged: bool,
    #[serde(default)]
    pub sftp_auto_open_sidebar: bool,
    #[serde(default)]
    pub sftp_follow_terminal_cwd: bool,
    #[serde(default = "default_list")]
    pub sftp_default_view_mode: String, // "list" | "tree"
    #[serde(default = "default_navigate", deserialize_with = "tree_double_click")]
    pub sftp_tree_double_click_behavior: String,
    #[serde(default)]
    pub sftp_global_bookmarks: Vec<SftpBookmark>,

    // Vault & Tabs & Workspace
    #[serde(default = "default_true")]
    pub show_recent_hosts: bool,
    #[serde(default = "default_connect")]
    pub host_click_behavior: String, // "connect" | "select"
    #[serde(default)]
    pub show_only_ungrouped_hosts_in_root: bool,
    #[serde(default = "default_true")]
    pub show_sftp_tab: bool,
    #[serde(default)]
    pub shell_only_tab_number_shortcuts: bool,
    #[serde(default = "default_true")]
    pub show_tab_number_badges: bool,
    #[serde(default)]
    pub disable_terminal_font_zoom: bool,
    #[serde(default = "default_true")]
    pub show_host_tree_sidebar: bool,
    #[serde(default = "default_dim")]
    pub workspace_focus_style: String, // "dim" | "border"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_proxy_profile_id: Option<String>,

    // AI & External MCP
    #[serde(default)]
    pub ai: AiSettings,
    #[serde(default)]
    pub external_mcp_enabled: bool,

    // App Lock & Sync
    #[serde(default)]
    pub app_lock_enabled: bool,
    #[serde(default = "default_auto_sync_interval")]
    pub auto_sync_interval_minutes: u32,

    #[serde(flatten)]
    pub extras: BTreeMap<String, Value>,
}

impl AppSettings {
    pub fn valid_tree_double_click(value: &Value) -> bool {
        matches!(value.as_str(), Some("navigate" | "expand"))
    }

    pub const DEFAULT_FOLDER_TRANSFER_CONCURRENCY: u8 = 6;

    pub fn folder_transfer_concurrency(&self) -> u8 {
        self.extras.get("sftpExtras")
            .and_then(|extras| extras.get("transferConcurrency"))
            .and_then(Value::as_f64)
            .filter(|value| value.fract() == 0.0 && (1.0..=16.0).contains(value))
            .map(|value| value as u8)
            .unwrap_or(Self::DEFAULT_FOLDER_TRANSFER_CONCURRENCY)
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: default_theme_mode(),
            light_ui_theme_id: default_light_ui_theme(),
            dark_ui_theme_id: default_dark_ui_theme(),
            accent_mode: default_accent_mode(),
            custom_accent: None,
            ui_font_family_id: default_ui_font(),
            ui_language: default_ui_language(),
            window_opacity: default_opacity(),
            window_background_blur: false,
            custom_css: None,
            note_font_family: None,
            note_font_size: None,
            note_code_font_size: None,
            terminal_theme: default_terminal_theme(),
            follow_app_terminal_theme: true,
            terminal_theme_dark: None,
            terminal_theme_light: None,
            terminal_font_family: default_terminal_font(),
            terminal_font_size: default_terminal_font_size(),
            terminal_settings: TerminalSettings::default(),
            auto_close_on_exit_default_migrated: true,
            terminal_side_panel_auto_open: false,
            terminal_side_panel_auto_open_tab: None,
            local_shell_side_panel_auto_open: false,
            local_shell_side_panel_auto_open_tab: None,
            custom_terminal_themes: Vec::new(),
            custom_key_bindings: BTreeMap::new(),
            editor_word_wrap: false,
            sftp_double_click_behavior: default_sftp_double_click(),
            sftp_auto_sync: false,
            sftp_show_hidden_files: false,
            sftp_use_compressed_upload: true,
            sftp_use_packed_download: true,
            sftp_skip_unchanged: true,
            sftp_auto_open_sidebar: false,
            sftp_follow_terminal_cwd: false,
            sftp_default_view_mode: default_list(),
            sftp_tree_double_click_behavior: default_navigate(),
            sftp_global_bookmarks: Vec::new(),
            show_recent_hosts: true,
            host_click_behavior: default_connect(),
            show_only_ungrouped_hosts_in_root: false,
            show_sftp_tab: true,
            shell_only_tab_number_shortcuts: false,
            show_tab_number_badges: true,
            disable_terminal_font_zoom: false,
            show_host_tree_sidebar: true,
            workspace_focus_style: default_dim(),
            default_proxy_profile_id: None,
            ai: AiSettings::default(),
            external_mcp_enabled: false,
            app_lock_enabled: false,
            auto_sync_interval_minutes: default_auto_sync_interval(),
            extras: BTreeMap::new(),
        }
    }
}

/// Reconcile pre-migration snapshots where `autoCloseOnExit: true` was the legacy default
/// rather than an explicit user choice (#15 #11, `domain/sync.ts:reconcileInboundAutoCloseOnExit`).
pub fn reconcile_inbound_auto_close_on_exit(settings: &mut AppSettings) {
    if settings.terminal_settings.auto_close_on_exit && !settings.auto_close_on_exit_default_migrated
    {
        settings.terminal_settings.auto_close_on_exit = false;
    }
    settings.auto_close_on_exit_default_migrated = true;
}

/// Local target before platform shell defaults and home expansion. Older native
/// snapshots only have the materialized local shell fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLaunchTarget {
    /// True for older snapshots that already contained the backend executable, argv and cwd.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub materialized: bool,
    pub program: Option<String>,
    pub args: Option<Vec<String>>,
    pub directory: Option<String>,
}

/// Persisted open-tab metadata for Session Restore (excludes ephemeral hosts & secrets).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct RestoredLocalShell {
    #[serde(skip_serializing_if="Option::is_none")]
    pub launch_target: Option<LocalLaunchTarget>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub local_shell:Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub local_shell_name:Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub local_shell_args:Option<Vec<String>>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub local_shell_icon:Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub local_start_dir:Option<String>,
}

/// Original endpoint for a restored SSH, Telnet or remote desktop session. An edit to the
/// saved host can change the live connection without changing this fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionNetworkTarget {
    pub hostname: String,
    pub username: String,
    pub port: Option<u16>,
}

/// SSH-family declaration at session creation. An absent flag still inherits from the Vault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSshTransport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<super::BuiltInHostProtocol>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mosh_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub et_enabled: Option<bool>,
}

impl SessionSshTransport {
    pub fn from_host(host: &super::Host) -> Option<Self> {
        crate::protocol::can_serve_as_ssh_jump_host(host.protocol.as_ref()).then(|| Self {
            protocol: host.protocol.as_ref().and_then(super::HostProtocol::built_in),
            mosh_enabled: host.mosh_enabled,
            et_enabled: host.et_enabled,
        })
    }

    pub fn apply_to_host(&self, host: &mut super::Host) {
        if let Some(protocol) = self.protocol {
            host.protocol = Some(super::HostProtocol::BuiltIn(protocol));
        }
        host.mosh_enabled = self.mosh_enabled.or(host.mosh_enabled);
        host.et_enabled = self.et_enabled.or(host.et_enabled);
    }
}

fn read_session_ssh_transport<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<SessionSshTransport>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_object().map(|selection| SessionSshTransport {
        protocol: selection.get("protocol").cloned().and_then(|protocol| serde_json::from_value(protocol).ok())
            .filter(|protocol| matches!(protocol, super::BuiltInHostProtocol::Ssh | super::BuiltInHostProtocol::Mosh | super::BuiltInHostProtocol::Et)),
        mosh_enabled: selection.get("moshEnabled").and_then(Value::as_bool),
        et_enabled: selection.get("etEnabled").and_then(Value::as_bool),
    }))
}

fn read_serial_snapshot<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<super::SerialConfig>, D::Error> {
    let mut value = Value::deserialize(deserializer)?;
    let Some(device) = value.as_object_mut() else { return Ok(None) };
    device.retain(|field, value| match field.as_str() {
        "path" => value.as_str().is_some_and(|path| !path.is_empty()),
        "baudRate" => value.is_number(),
        "dataBits" => matches!(value.as_f64(), Some(5. | 6. | 7. | 8.)),
        "stopBits" => matches!(value.as_f64(), Some(1. | 1.5 | 2.)),
        "parity" => matches!(value.as_str(), Some("none" | "even" | "odd" | "mark" | "space")),
        "flowControl" => matches!(value.as_str(), Some("none" | "xon/xoff" | "rts/cts")),
        "backspaceBehavior" => matches!(value.as_str(), Some("default" | "ctrl-h")),
        "localEcho" | "lineMode" | "byteOrientedBackspace" => value.is_boolean(),
        _ => false,
    });
    for field in ["baudRate", "dataBits"] {
        if let Some(number) = device.get(field).and_then(Value::as_f64) {
            if number.fract() == 0. && (0. ..=u32::MAX as f64).contains(&number) {
                device.insert(field.into(), Value::from(number as u32));
            }
        }
    }
    Ok(serde_json::from_value(value).ok())
}

fn deserialize_fresh_connection<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<bool, D::Error> {
    Ok(Value::deserialize(deserializer)? == Value::Bool(true))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRestoreTab {
    /// Live-only provenance used to prune unsaved Quick Connect sessions before serializing a workspace.
    #[serde(skip)]
    pub ephemeral_host: bool,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "deserialize_fresh_connection"
    )]
    pub require_fresh_connection: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_target: Option<SessionNetworkTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_companion: Option<SessionDesktopCompanion>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_session_ssh_transport")]
    pub ssh_transport: Option<SessionSshTransport>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "read_serial_snapshot")]
    pub serial_config: Option<super::SerialConfig>,
    #[serde(flatten)]
    pub local:RestoredLocalShell,
    pub tab_id: String,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub selected_port: Option<u16>,
    pub title: String,
    pub protocol: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distro: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_cwd: Option<String>,
}

impl SessionRestoreTab {
    /// Older terminal snapshots held only the Vault card subtitle and effective port.
    pub fn recorded_network_target(&self) -> Option<SessionNetworkTarget> {
        if let Some(target) = &self.network_target {
            return Some(target.clone());
        }
        if !matches!(self.protocol.as_str(), "ssh" | "telnet" | "mosh") {
            return None;
        }
        let (username, hostname) = self.address.as_deref()?.rsplit_once('@')?;
        if hostname.is_empty() || hostname.chars().any(char::is_whitespace)
            || username.chars().any(char::is_control)
        {
            return None;
        }
        Some(SessionNetworkTarget {
            hostname: hostname.to_owned(),
            username: username.to_owned(),
            port: Some(self.selected_port?),
        })
    }
}

/// Persisted Session Restore snapshot written atomically to `session-restore.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", bound(deserialize = "W: Deserialize<'de>"))]
pub struct SessionRestoreSnapshot<W = serde_json::Value> {
    /// Terminal workspace layouts recorded alongside the existing tab metadata.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub workspaces: BTreeMap<String,W>,
    pub saved_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_tab_id: Option<String>,
    #[serde(default)]
    pub tabs: Vec<SessionRestoreTab>,
}

/// Native preferences file, separate from the shared vault sidecar.
pub const SETTINGS_FILE_NAME: &str = "settings.json";

/// On-disk settings envelope storing `AppSettings`, optional App Lock PBKDF2 verifier,
/// and last mutation version for echo-loop prevention.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsDiskEnvelope {
    /// Window-local preferences kept outside the synchronized app settings.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub local_ui: BTreeMap<String, Value>,
    #[serde(default = "default_settings_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_lock_verifier: Option<crate::crypto::AppLockVerifier>,
}

fn default_settings_schema_version() -> u32 {
    1
}

fn default_true() -> bool { true }
fn default_hibernate_delay() -> u32 { 5 }
fn default_hibernate_keep() -> u32 { 2 }
fn default_scrollback() -> u32 { 3_000 }
fn default_term_type() -> String { "xterm-256color".into() }
fn default_startup_delay_ms() -> u32 { 600 }
fn read_startup_delay<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_f64().filter(|n| n.is_finite())
        .map_or_else(default_startup_delay_ms, |n| n.clamp(0.0, 10_000.0) as u32))
}
fn default_font_weight() -> u16 { 400 }
fn default_font_weight_bold() -> u16 { 700 }
fn default_cursor_shape() -> String { "block".into() }
fn default_cursor_bar_width() -> f32 { 2.0 }
fn default_min_contrast() -> f32 { 1.0 }
fn default_context_menu() -> String { "context-menu".into() }
fn default_paste() -> String { "paste".into() }
fn default_word_separators() -> String { DEFAULT_TERMINAL_WORD_SEPARATORS.into() }
fn default_link_modifier() -> String { "none".into() }
fn default_disconnected_notice_mode() -> String { "terminal".into() }
fn default_tab_double_click() -> String { "duplicate".into() }
fn default_keepalive_interval() -> u32 { 30 }
fn default_keepalive_count_max() -> u32 { 10 }
fn default_reconnect_interval() -> u32 { 5 }

fn read_reconnect_interval<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(normalize_ssh_reconnect_interval(value.as_f64()))
}

pub fn normalize_ssh_reconnect_interval(value: Option<f64>) -> u32 {
    value.filter(|n| n.is_finite())
        .map_or_else(default_reconnect_interval, |n| n.round().clamp(5.0, 3600.0) as u32)
}
fn default_address() -> String { "address".into() }
fn default_stats_refresh() -> u32 { 5 }
fn default_osc52() -> String { "write-only".into() }
fn default_always() -> String { "always".into() }
fn default_agent() -> String { "agent".into() }
fn default_hint() -> String { "hint".into() }
fn default_confirm() -> String { "confirm".into() }
fn default_mcp() -> String { "mcp".into() }
fn default_ai_cmd_timeout() -> u32 { 60 }
fn default_ai_max_iter() -> u32 { 200 }
fn default_theme_mode() -> String { "system".into() }
fn default_light_ui_theme() -> String { "snow".into() }
fn default_dark_ui_theme() -> String { "midnight".into() }
fn default_accent_mode() -> String { "theme".into() }
fn default_ui_font() -> String { "mona-sans".into() }
fn default_ui_language() -> String { crate::locale::preferred_system_language().into() }
fn default_opacity() -> f32 { 1.0 }
fn default_terminal_theme() -> String { "netcatty-dark".into() }
fn default_terminal_font() -> String { "auto".into() }
fn default_terminal_font_size() -> f32 { crate::appearance::DEFAULT_FONT_SIZE }
fn default_sftp_double_click() -> String { "open".into() }
fn default_list() -> String { "list".into() }
fn tree_double_click<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(match value {
        Value::String(ref mode) if AppSettings::valid_tree_double_click(&value) => mode.clone(),
        _ => default_navigate(),
    })
}

fn default_navigate() -> String { "navigate".into() }
fn default_connect() -> String { "connect".into() }
fn default_dim() -> String { "dim".into() }
fn default_auto_sync_interval() -> u32 { 5 }

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
