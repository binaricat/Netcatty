use super::*;
#[path = "terminal_panel_preferences.rs"]
mod terminal_panel_preferences;
pub use terminal_panel_preferences::TerminalPanelPreferences;

/// Register Settings-window-specific GPUI keybindings (`Cmd+W` on macOS, `Ctrl+W` elsewhere).
pub fn bind_settings_keybindings(cx: &mut App) {
    let ctx = Some("SettingsWindow");
    #[cfg(target_os = "macos")]
    let bindings = vec![KeyBinding::new("cmd-w", CloseSettingsWindowAction, ctx)];
    #[cfg(not(target_os = "macos"))]
    let bindings = vec![KeyBinding::new("ctrl-w", CloseSettingsWindowAction, ctx)];
    cx.bind_keys(bindings);
}

/// Official standalone Settings window geometry (`electron/bridges/windowManager/settingsWindow.cjs`).
pub const SETTINGS_WINDOW_TITLE: &str = "netcatty Settings";
pub const SETTINGS_WINDOW_WIDTH: f32 = 980.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 720.0;
pub const SETTINGS_WINDOW_MIN_WIDTH: f32 = 820.0;
pub const SETTINGS_WINDOW_MIN_HEIGHT: f32 = 600.0;

/// Official macOS top traffic-light spacer in `SettingsPage.tsx:440` (`<div className="h-6" />`).
pub const SETTINGS_MAC_TRAFFIC_LIGHT_SPACER_HEIGHT: f32 = 24.0;

pub const fn settings_titlebar_mac_spacer_height(is_macos: bool, is_fullscreen: bool) -> f32 {
    if is_macos && !is_fullscreen {
        SETTINGS_MAC_TRAFFIC_LIGHT_SPACER_HEIGHT
    } else {
        0.0
    }
}

/// Official left navigation sidebar width (`w-56` = 14rem = 224px in `SettingsPage.tsx:465`).
pub const SETTINGS_SIDEBAR_WIDTH: f32 = 224.0;

/// Official defaults from `domain/httpNetworkProxy.ts`, `infrastructure/ai/types.ts`,
/// and `domain/aiToolOutputLimit.ts`.
pub const DEFAULT_HTTP_NETWORK_PROXY_BYPASS: &str = "<local>";
pub const DEFAULT_AI_COMMAND_TIMEOUT_SEC: u32 = 60;
pub const MAX_AI_COMMAND_TIMEOUT_SEC: u32 = 24 * 60 * 60;
pub const DEFAULT_AI_MAX_ITERATIONS: u32 = 200;
pub const MAX_AI_MAX_ITERATIONS: u32 = 1000;
pub const DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS: u32 = 24_000;
pub const MIN_AI_TOOL_OUTPUT_MAX_CHARS: u32 = 2_000;
pub const MAX_AI_TOOL_OUTPUT_MAX_CHARS: u32 = 200_000;

/// Official Settings navigation tabs in exact order (`components/SettingsPage.tsx:468-529`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    Application,
    Plugins,
    Appearance,
    Terminal,
    Shortcuts,
    Sftp,
    Ai,
    SyncCloud,
    System,
}

impl SettingsTab {
    /// Exact official vertical tab order from `SettingsPage.tsx`.
    pub const ALL: &[Self] = &[
        Self::Application,
        Self::Plugins,
        Self::Appearance,
        Self::Terminal,
        Self::Shortcuts,
        Self::Sftp,
        Self::Ai,
        Self::SyncCloud,
        Self::System,
    ];

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Application => "settings.tab.application",
            Self::Plugins => "settings.tab.plugins",
            Self::Appearance => "settings.tab.appearance",
            Self::Terminal => "settings.tab.terminal",
            Self::Shortcuts => "settings.tab.shortcuts",
            Self::Sftp => "settings.tab.sftpFileAssociations",
            Self::Ai => "settings.tab.ai",
            Self::SyncCloud => "settings.tab.syncCloud",
            Self::System => "settings.tab.system",
        }
    }

    pub fn label(self) -> &'static str {
        crate::chrome::i18n::Messages::for_locale("en").text(self.label_key())
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::Plugins => "plugins",
            Self::Appearance => "appearance",
            Self::Terminal => "terminal",
            Self::Shortcuts => "shortcuts",
            Self::Sftp => "file-associations",
            Self::Ai => "ai",
            Self::SyncCloud => "sync",
            Self::System => "system",
        }
    }

    pub const fn icon(self) -> IconName {
        match self {
            Self::Application => IconName::AppWindow,
            Self::Plugins => IconName::Puzzle,
            Self::Appearance => IconName::Palette,
            Self::Terminal => IconName::SquareTerminal,
            Self::Shortcuts => IconName::Keyboard,
            Self::Sftp => IconName::FileType,
            Self::Ai => IconName::Sparkles,
            Self::SyncCloud => IconName::Cloud,
            Self::System => IconName::HardDrive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginsSubView {
    Landing,
    Installed,
    Marketplace,
    ThirdParty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiSubTab {
    Providers,
    Agents,
    Tools,
    Search,
    Safety,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncSubTab {
    Providers,
    Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyScheme {
    Disabled,
    Mac,
    Pc,
}

impl HotkeyScheme {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Mac => "mac",
            Self::Pc => "pc",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "disabled" => Self::Disabled,
            "mac" => Self::Mac,
            "pc" => Self::Pc,
            _ if cfg!(target_os = "macos") => Self::Mac,
            _ => Self::Pc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalThemeFilter {
    All,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLockDialogMode {
    Setup,
    Change,
    Disable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpServerTransport {
    Stdio,
    Http,
}

impl McpServerTransport {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Http => "http",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Stdio => "Stdio",
            Self::Http => "HTTP / SSE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalPluginItem {
    pub has_settings: bool,
    pub brand_icon: Option<Value>,
    pub icons: [Option<Arc<gpui_kit::Image>>; 2],
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub description: String,
    pub source: netcatty_domain::plugin_market::InstalledPluginSource,
    pub archive_sha256: String,
    pub manifest_sha256: String,
    pub permissions: Vec<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct LocalAiProvider {
    pub id: String,
    pub provider_type: String,
    pub name: String,
    pub api_key: String,
    pub base_url: String,
    pub models: Vec<String>,
    pub model: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct ExternalAgentConfig {
    pub source: Option<serde_json::Value>,
    pub id: String,
    pub name: String,
    pub description: String,
    pub cli_path: String,
    pub cli_args: String,
    pub enabled: bool,
    pub detected_status: String,
    pub probe_request: u64,
    pub cli_version: String,
}

impl ExternalAgentConfig {
    pub(super) fn managed_key(&self) -> &str {
        self.id.strip_prefix("discovered_").unwrap_or(&self.id)
    }

    pub(super) fn custom_path(&self) -> &str {
        if self.managed_key() == "cursor"
            || self.source.as_ref().is_some_and(|row| row["commandSource"] == "auto")
            || !std::path::Path::new(&self.cli_path).is_absolute()
        {
            ""
        } else {
            &self.cli_path
        }
    }

    pub(super) fn stored_arguments(value: &serde_json::Value) -> String {
        value["args"].as_array()
            .map(|args| shell_words::join(args.iter().filter_map(serde_json::Value::as_str)))
            .unwrap_or_else(|| value["cliArgs"].as_str().unwrap_or_default().to_owned())
    }

    pub(super) fn from_stored(row: &serde_json::Value) -> Option<Self> {
        let id = row["id"].as_str()?;
        let command = row["command"].as_str().or_else(|| row["cliPath"].as_str()).unwrap_or_default();
        Some(Self {
            id: id.to_owned(),
            name: row["name"].as_str().unwrap_or(id).into(),
            description: row["description"].as_str().unwrap_or_default().into(),
            cli_path: command.into(),
            cli_args: Self::stored_arguments(row),
            enabled: row["enabled"].as_bool().unwrap_or(false),
            detected_status: if !command.is_empty() && (row["available"] == true || row["enabled"] == true) {
                format!("Detected · {command}")
            } else {
                "Not checked".into()
            },
            probe_request: 0,
            cli_version: row["cliVersion"]
                .as_str()
                .filter(|v| !v.starts_with("Detected") && !v.starts_with("Found") && !v.starts_with("Not "))
                .unwrap_or_default()
                .into(),
            source: Some(row.clone()),
        })
    }

    pub(super) fn to_stored(&self) -> Option<serde_json::Value> {
        use serde_json::json;
        let mut row = match &self.source {
            Some(source) => source.clone(),
            None if !self.enabled && self.cli_args.is_empty() && self.cli_path == self.id => return None,
            None => json!({"id":self.id, "name":self.name, "command":self.cli_path, "sdkBackend":self.id, "args":[], "enabled":self.enabled}),
        };
        if row["enabled"].as_bool().unwrap_or(false) != self.enabled {
            row["enabled"] = json!(self.enabled);
        }
        let previous = row["command"].as_str().or_else(|| row["cliPath"].as_str()).unwrap_or_default();
        if self.cli_path != previous {
            row["command"] = json!(self.cli_path);
            row["commandSource"] = json!("manual");
            if row.get("cliPath").is_some() { row["cliPath"] = json!(self.cli_path); }
        }
        row["cliVersion"] = json!(self.cli_version);
        if Self::stored_arguments(&row) != self.cli_args {
            if let Ok(args) = shell_words::split(&self.cli_args) { row["args"] = json!(args); }
            if row.get("cliArgs").is_some() { row["cliArgs"] = json!(self.cli_args); }
        }
        Some(row)
    }
}

pub(super) fn managed_agent(id: &str, name: &str, description: &str) -> ExternalAgentConfig {
    ExternalAgentConfig {
        source: None,
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        cli_path: id.to_owned(),
        cli_args: String::new(),
        enabled: false,
        detected_status: "Not checked".to_owned(),
        probe_request: 0,
        cli_version: String::new(),
    }
}

pub(crate) fn default_external_agents() -> Vec<ExternalAgentConfig> {
    vec![
        managed_agent("codex", "Codex CLI", "Connect a local OpenAI Codex CLI runtime for autonomous terminal tasks."),
        managed_agent("claude", "Claude Code", "Connect a local Claude Code CLI installation via ACP / stdio bridge."),
        managed_agent("copilot", "GitHub Copilot CLI", "Use GitHub Copilot CLI as an external coding and shell assistant."),
        managed_agent("agy", "Antigravity CLI", "Use the Antigravity CLI as an external coding assistant."),
        managed_agent("cursor", "Cursor CLI", "Use the Cursor CLI as an external coding assistant."),
        managed_agent("opencode", "OpenCode", "Use the OpenCode CLI as an external coding assistant."),
        managed_agent("grok", "Grok", "Use the Grok CLI as an external coding assistant."),
        managed_agent("codebuddy", "CodeBuddy", "Use CodeBuddy Code as an external coding assistant."),
        managed_agent("mimo", "MiMo", "Use MiMo Code as an external coding assistant."),
    ]
}

#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub transport: McpServerTransport,
    pub command: String,
    pub args: String,
    pub url: String,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct ExternalEditorConfig {
    pub(super) original: Value,
    pub preset: String,
    pub binary_path: String,
    pub args: String,
    pub connection_mode: &'static str,      // "bridge" | "direct"
    pub terminal_requests_enabled: bool,
    pub auto_shell_integration: bool,
    pub default_trust_policy: &'static str, // "ask" | "allow" | "deny"
}

impl Default for ExternalEditorConfig {
    fn default() -> Self {
        Self {
            original: crate::external_editor::normalize(None),
            preset: "Zed".to_string(),
            binary_path: String::new(),
            args: "{sshUri}".to_string(),
            connection_mode: "bridge",
            terminal_requests_enabled: true,
            auto_shell_integration: false,
            default_trust_policy: "ask",
        }
    }
}

#[cfg(test)]
mod external_editor_preferences_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn switching_preserves_per_editor_arguments_paths_and_host_trust() {
        let raw=json!({"defaultEditor":"custom","connectionMode":"direct","editors":{
            "custom":{"executablePath":"/custom editor","customArgs":["--name", "two words","{kind}"]},
            "zed":{"executablePath":"/installed/Zed"}},
            "trustedHosts":{"saved-host":"ask"}});
        let mut settings=ExternalEditorConfig::read(&raw);
        assert_eq!(settings.binary_path,"/custom editor");
        settings.switch_preset("Zed");
        assert_eq!(settings.binary_path,"/installed/Zed");
        settings.binary_path="/another/Zed".into();
        settings.switch_preset("Custom");
        assert_eq!(settings.binary_path,"/custom editor");
        let latest=settings.stored();
        assert_eq!(latest["editors"]["custom"]["customArgs"],raw["editors"]["custom"]["customArgs"]);
        assert_eq!(latest["editors"]["zed"]["executablePath"],"/another/Zed");
        assert_eq!(latest["trustedHosts"],raw["trustedHosts"]);
        assert_eq!(ExternalEditorConfig::default().preset,"Zed");
        let old=ExternalEditorConfig::read(&json!({"preset":"Cursor","binaryPath":"/old/cursor","autoShellIntegration":true}));
        assert_eq!(old.stored()["editors"]["cursor"]["executablePath"],"/old/cursor");
        assert_eq!(old.stored()["autoSetupShellIntegration"],true);
    }
}

impl ExternalEditorConfig {
    pub(super) fn apply_preset(&mut self, id: &str) {
        self.preset = crate::external_editor::label(id).into();
        self.binary_path = self.original["editors"][id]["executablePath"].as_str().unwrap_or("").into();
        if id=="custom" {
            self.args = self.original["editors"]["custom"]["customArgs"].as_array()
                .into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
        }
    }
    pub(super) fn read(raw:&Value) -> Self {
        let original=crate::external_editor::normalize(Some(raw));
        let id=crate::external_editor::preset_id(original["defaultEditor"].as_str().unwrap_or("zed"));
        let mut state=Self {
            connection_mode: if original["connectionMode"]=="direct" {"direct"}else{"bridge"},
            terminal_requests_enabled:original["terminalRequestsEnabled"].as_bool().unwrap_or(true),
            auto_shell_integration:original["autoSetupShellIntegration"].as_bool().unwrap_or(false),
            default_trust_policy:match original["defaultTrustPolicy"].as_str(){Some("allow")=>"allow",Some("deny")=>"deny",_=>"ask"},
            original,..Default::default()
        };
        state.apply_preset(id); state
    }
    pub(super) fn stored(&self) -> Value {
        let id=crate::external_editor::preset_id(&self.preset);
        let mut value=self.original.clone();
        value["defaultEditor"]=json!(id);
        value["editors"][id]["executablePath"]=json!(self.binary_path.trim());
        if id=="custom" {
            let old=value["editors"][id]["customArgs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
            if old!=self.args {
                let mut args:Vec<_>=self.args.split_whitespace().take(32).collect();
                if args.is_empty(){args.push("{sshUri}");}
                value["editors"][id]["customArgs"]=json!(args);
            }
        }
        value["connectionMode"]=json!(self.connection_mode);
        value["terminalRequestsEnabled"]=json!(self.terminal_requests_enabled);
        value["autoSetupShellIntegration"]=json!(self.auto_shell_integration);
        value["defaultTrustPolicy"]=json!(self.default_trust_policy);
        value
    }
    pub(super) fn switch_preset(&mut self, name:&str) {
        self.original=self.stored();
        self.apply_preset(crate::external_editor::preset_id(name));
    }
}
#[derive(Debug, Clone)]
pub struct LocalSftpAssociation {
    pub extension: String,
    pub opener: String,
}

pub use crate::runtime::cloud_connections::{SyncProviderCredentials, build_sync_provider_config};

#[derive(Clone)]
pub struct CloudProviderState {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub(super) plugin: Option<netcatty_transport::plugin_host::HostProvider>,
    pub(super) host: crate::runtime::cloud_connections::plugin::Host,
    pub(super) missing_slot: Option<String>,
    pub connected: bool,
    pub account: Option<String>,
    pub last_error: Option<String>,
    pub busy: bool,
    pub expanded: bool,
    pub creds: SyncProviderCredentials,
}

/// Interactive settings state covering all 9 official tabs (zero demo fixtures;
/// backed by real `SettingsRuntime` / `AppSettings` and `LiveSidePanelController`).
pub struct SettingsState {
    // Application
    pub update_status: Option<String>,
    pub update_download: netcatty_domain::release_check::UpdateDownload,
    pub update_asset: Option<netcatty_domain::release_check::UpdateAsset>,
    pub(crate) update_manual_install: Option<crate::runtime::app_update::ManualInstallCandidate>,
    pub update_package: Option<std::path::PathBuf>,

    // Plugins (hydrated from real `LiveSidePanelController::list_plugins()`)
    pub plugins_view: PluginsSubView,
    pub plugins_log_config_open: bool,
    pub plugin_import_status: Option<String>,
    pub plugin_debug_logs: bool,
    pub plugin_log_level: &'static str,
    pub plugin_sources: Vec<netcatty_domain::plugin_market::PluginSource>,
    pub plugin_source_index: usize,
    pub plugin_source_consent: bool,
    pub plugin_permission_modes: std::collections::BTreeMap<String, String>,
    pub plugin_catalog_selected: Option<String>,
    pub plugin_catalog_scroll: f32,
    pub plugin_catalog_saved_scroll: f32,
    pub github_install_open: bool,
    pub github_install_input: String,
    pub github_install_error: Option<String>,
    pub github_install_accepted: bool,
    pub github_download_percent: Option<u8>,
    /// Bumped when the GitHub install dialog is cancelled so a finished download cannot install.
    pub github_download_epoch: u64,
    pub plugin_market: crate::chrome::settings::plugin_market_actions::PluginMarketUiState,
    pub cli_codex: netcatty_domain::cli_runtime::CodexCard,
    pub claude_env: std::collections::BTreeMap<String, String>,
    pub cursor_auth_mode: netcatty_domain::cli_runtime::CursorAuthMode,
    pub cursor_api_key: String,
    pub grok_runtime: String,
    pub opencode_version: String,
    pub codebuddy_internet: String,
    pub codebuddy_env: String,
    pub plugins: Vec<LocalPluginItem>,

    // Appearance (theme, palette, accent, opacity, frosted glass, language & UI font
    // live in shared `AppearanceStore` and persist via `SettingsRuntime`)
    pub custom_accent_error: Option<String>,
    pub interface_font_family: String,
    pub custom_css: String,
    pub app_icon_variant: &'static str,
    pub show_recent_hosts: bool,
    pub select_before_connect: bool,
    pub show_only_ungrouped_root: bool,
    pub show_sftp_tab: bool,
    pub show_host_tree_sidebar: bool,
    pub remove_top_tabs_drag_area: bool,
    pub auto_import_known_hosts: bool,
    pub notes_font: Option<String>,
    pub notes_font_size: u8,
    pub notes_code_font_size: u8,

    // Terminal
    pub follow_app_terminal_theme: bool,
    pub terminal_theme_id: String,
    pub terminal_theme_filter: TerminalThemeFilter,
    pub custom_theme_editor: Option<crate::theme::CustomThemeModalState>,
    pub theme_import_error: Option<String>,
    pub terminal_theme_picker_open: bool,
    pub terminal_font: String,
    pub terminal_cjk_font: String,
    pub terminal_font_size: u8,
    pub terminal_font_weight: &'static str,
    pub terminal_font_weight_bold: &'static str,
    pub terminal_font_smoothing: bool,
    pub terminal_font_ligatures: bool,
    pub terminal_line_padding: u8,
    pub terminal_minimum_contrast:u8,
    pub terminal_emulation: &'static str,
    pub terminal_cursor_style: &'static str, // "block" | "bar" | "underline"
    pub terminal_cursor_blink: bool,
    pub terminal_cursor_width:u8,
    pub terminal_highlight_cursor_line:bool,
    pub terminal_copy_on_select: bool,
    pub terminal_normalize_copy: bool,
    pub terminal_preserve_selection: bool,
    pub terminal_upload_clipboard_image: bool,
    pub terminal_bracketed_paste: bool,
    pub terminal_confirm_paste: bool,
    pub terminal_minimum_paste_lines: u32,
    pub terminal_scroll_paste: bool,
    pub terminal_word_separators: String,
    pub terminal_right_click_behavior: &'static str,
    pub tab_double_click_behavior: String,
    pub dynamic_tab_title: &'static str,
    pub osc_notifications: String,
    pub terminal_middle_click_behavior: &'static str,
    pub terminal_long_press_menu: bool,
    pub terminal_fullscreen_menu: bool,
    pub terminal_scrollback: u32,
    pub terminal_bell: &'static str,
    pub terminal_alt_is_meta: bool,
    pub shift_enter_enabled: bool,
    pub shift_enter_text:String,
    pub shift_enter_force:bool,
    pub terminal_option_arrow:bool,
    pub terminal_kitty:bool,
    pub has_panel_preset: bool,
    pub terminal_side_panel_auto_open: bool,
    pub terminal_side_panel_tab: &'static str,
    pub local_shell_side_panel_auto_open: bool,
    pub local_shell_side_panel_tab: &'static str,
    pub terminal_local_shell: String,
    pub terminal_local_shell_args: String,
    pub terminal_local_start_dir: String,
    pub terminal_link_modifier: &'static str,
    pub terminal_verify_host_keys: bool,
    pub terminal_temp_allow_legacy_algorithms: bool,
    pub terminal_temp_network_device_mode: bool,
    pub terminal_x11_display: String,
    pub default_proxy_profile_id: Option<String>,
    pub terminal_auto_reconnect: bool,
    pub terminal_auto_reconnect_interval: u16,
    pub force_prompt_new_line: bool,
    pub terminal_auto_close_on_exit: bool,
    pub disconnected_notice_mode: &'static str,
    pub terminal_bold_as_bright: bool,
    pub terminal_scroll_on_input: bool,
    pub terminal_scroll_on_output: bool,
    pub terminal_scroll_on_key_press: bool,
    pub terminal_smooth_scrolling: bool,
    pub terminal_clear_wipes_scrollback: bool,
    pub terminal_osc52_clipboard: &'static str,
    pub terminal_show_line_timestamps: bool,
    pub terminal_show_host_info_bar: bool,
    pub terminal_host_info_bar_title_mode: &'static str,
    pub terminal_server_stats_refresh_interval: u32,
    pub hibernate_hidden_tabs: bool,
    pub hibernate_hidden_tabs_delay_sec: u32,
    pub hibernate_keep_renderer_count: u32,
    pub hibernate_skip_alt_screen: bool,
    pub terminal_panel: TerminalPanelPreferences,
    pub terminal_server_stats: bool,
    pub terminal_renderer_type: &'static str,
    pub terminal_inline_images: netcatty_domain::terminal_images::ImageOptions,
    pub terminal_workspace_focus_style: &'static str,
    pub terminal_autocomplete: bool,
    pub completion_ghost:bool,
    pub completion_popup:bool,
    pub completion_host_only:bool,
    pub completion_snippets:bool,
    pub terminal_password_assist: String,
    pub terminal_keyword_highlight_enabled: bool,
    pub terminal_keyword_rules: Vec<KeywordHighlightRule>,
    pub(super) keyword_editor: Option<super::sections::keyword::Editor>,

    // Shortcuts
    pub hotkey_scheme: HotkeyScheme,
    pub disable_terminal_font_zoom: bool,
    pub shell_only_tab_numbers: bool,
    pub show_tab_number_badges: bool,
    pub disabled_shortcut_ids_mac: HashSet<&'static str>,
    pub disabled_shortcut_ids_pc: HashSet<&'static str>,
    pub custom_shortcuts_mac: HashMap<&'static str, String>,
    pub custom_shortcuts_pc: HashMap<&'static str, String>,
    pub(super) recording_shortcut: Option<ShortcutRecording>,
    pub pending_modifier_binding: Option<String>,

    // SFTP & File Associations & External Editor
    pub sftp_double_click: &'static str,
    pub sftp_default_view: &'static str,
    pub sftp_tree_folder_double_click: &'static str,
    pub sftp_show_hidden: bool,
    pub sftp_auto_sync: bool,
    pub sftp_compressed_upload: bool,
    pub sftp_download_dir: String,
    pub selecting_download_dir: bool,
    pub sftp_packed_download: bool,
    pub sftp_follow_cwd: bool,
    pub sftp_auto_open_sidebar: bool,
    pub sftp_transfer_concurrency: u8,
    pub sftp_skip_unchanged: bool,
    pub sftp_idle_ttl: &'static str,
    pub sftp_default_opener: &'static str,
    pub sftp_default_app_path: Option<String>,
    pub sftp_external_editor: ExternalEditorConfig,
    pub sftp_associations: Vec<LocalSftpAssociation>,
    pub sftp_assoc_error: Option<String>,
    pub sftp_assoc_adding: bool,
    pub sftp_assoc_picking: bool,

    // AI (All 5 sub-tabs)
    pub ai_sub_tab: AiSubTab,
    pub ai_providers: Vec<LocalAiProvider>,
    pub ai_editing_provider_id: Option<String>,
    pub ai_provider_editor_open: bool,
    pub ai_provider_editor_type: &'static str,
    pub ai_provider_editor_error: Option<String>,
    pub ai_external_agents: Vec<ExternalAgentConfig>,
    pub ai_agent_probe_generation: u64,
    pub ai_privacy: netcatty_domain::ai_privacy::AiPrivacyConfig,
    pub ai_privacy_open: bool,
    pub ai_privacy_error: Option<String>,
    pub ai_privacy_draft_error: Option<String>,
    pub ai_privacy_applied: bool,
    pub ai_privacy_draft_enabled: bool,
    pub ai_privacy_draft_private_ips: bool,
    pub ai_privacy_draft_cidrs: String,
    pub ai_privacy_draft_patterns: String,
    pub ai_privacy_base: netcatty_domain::ai_privacy::AiPrivacyConfig,
    pub ai_privacy_snapshot: Option<serde_json::Value>,
    pub ai_privacy_conflict: bool,
    pub ai_privacy_applying: bool,
    pub ai_privacy_stamp: Option<(std::time::SystemTime, u64)>,
    pub ai_grants: Vec<netcatty_transport::ai::permission_grants::PermissionGrantRule>,
    pub ai_grant_base: Vec<netcatty_transport::ai::permission_grants::PermissionGrantRule>,
    pub ai_grant_error: Option<String>,
    pub ai_grant_stamp: Option<(std::time::SystemTime, u64)>,
    pub ai_default_agent: String,
    pub ai_permission_mode: crate::chrome::side_panel::state::AiPermissionMode,
    pub ai_tool_integration_mode: &'static str,
    pub ai_terminal_selection_action: bool,
    pub ai_auto_llm_title: bool,
    pub ai_mcp_servers: Vec<McpServerConfig>,
    pub(super) mcp_dialog: Option<super::tab_ai::external_mcp::Dialog>,
    pub ai_mcp_servers_expanded: bool,
    pub ai_mcp_editor_open: bool,
    pub ai_mcp_editing_id: Option<String>,
    pub ai_mcp_editor_transport: McpServerTransport,
    pub ai_mcp_editor_error: Option<String>,

    pub ai_command_timeout_sec: u32,
    pub ai_response_idle_sec: u32,
    pub ai_max_iterations: u32,
    pub ai_tool_output_max_chars: u32,
    pub ai_command_blocklist: Vec<String>,

    // Sync & Cloud
    pub sync_sub_tab: SyncSubTab,
    pub sync_master_key_unlocked: bool,
    pub sync_master_key_configured: bool,
    pub sync_master_key_busy: bool,
    pub sync_setup_open: bool,
    pub sync_backup_history_open: bool,
    pub sync_backup_retention_open: bool,
    pub sync_master_key_ack: bool,
    pub sync_master_key_show: bool,
    pub(super) sync_rotation: Option<sync_key_rotation::RotationForm>,
    pub(super) sync_unlock_dialog: Option<sync_dialogs::UnlockDialogState>,
    /// The unlock prompt has already been shown (or dismissed) for the current locked episode.
    pub(super) sync_unlock_prompted: bool,
    pub sync_master_key_error: Option<String>,
    pub sync_auto_enabled: bool,
    pub sync_strategy: netcatty_domain::sync::CloudSyncStrategy,
    pub sync_chat_history: bool,
    pub(super) sync_chat_loading: bool,
    pub sync_convergent_enabled: bool,
    pub sync_prefs_dirty_keys: std::collections::BTreeSet<&'static str>,
    pub sync_local_version: u64,
    pub sync_local_updated_at_ms: Option<i64>,
    pub sync_remote_version: u64,
    pub sync_remote_updated_at_ms: Option<i64>,
    pub(super) sync_webdav_key_pending: bool,
    pub(super) sync_history: Vec<crate::runtime::sync_runtime::HistoryEvent>,
    pub sync_blocked_finding: Option<netcatty_domain::sync::ShrinkFinding>,
    pub sync_blocked_provider_idx: Option<usize>,
    pub(super) sync_push_review: Option<crate::runtime::sync_runtime::ReviewSnapshot>,
    pub sync_force_push_confirm_open: bool,
    pub(crate) sync_active_conflict: Option<sync_dialogs::ActiveConflictState>,
    pub(super) sync_manual_review: Option<sync_overview::ManualReview>,
    pub(crate) sync_github_device_flow: Option<sync_oauth::GitHubDeviceFlowState>,
    pub(crate) sync_browser_oauth: Option<sync_oauth::BrowserOAuthState>,
    pub(crate) sync_oauth_attempt_seq: u64,
    pub(super) storage_draft: tab_sync::StorageDraft,
    pub sync_providers: Vec<CloudProviderState>,
    pub sync_backups: Vec<netcatty_domain::models::VaultBackupInfo>,
    pub backup_encryption_available: bool,
    pub pending_restore: Option<netcatty_domain::models::VaultBackupInfo>,
    pub pending_clear_backups: bool,
    pub sync_last_status: String,
    pub gist_history: Option<GistHistoryModalState>,

    // System
    pub auto_update_enabled: bool,
    pub auto_launch_enabled: bool,
    pub auto_launch_supported: bool,
    pub network_proxy_mode: &'static str,
    pub network_proxy_url: String,
    pub network_proxy_bypass: String,
    pub app_lock_enabled: bool,
    pub app_lock_timeout_minutes: u32,
    pub system_unlock_enabled: bool,
    pub system_unlock_auto_prompt_enabled: bool,
    pub system_unlock_supported: bool,
    pub system_unlock_available: bool,
    pub system_unlock_label: Option<String>,
    pub system_unlock_busy: bool,
    pub system_unlock_error: Option<String>,
    pub app_lock_dialog_mode: Option<AppLockDialogMode>,
    pub app_lock_saving: bool,
    pub app_lock_dialog_error: Option<String>,
    pub app_lock_status_notice: Option<String>,
    pub temp_dir_path: PathBuf,
    pub temp_dir_is_custom: bool,
    pub temp_dir_size_bytes: u64,
    pub temp_dir_file_count: usize,
    pub temp_dir_notice: Option<String>,
    pub temp_path_error: Option<(String, String)>,
    pub restore_previous_session: bool,
    pub restore_terminal_cwd: bool,
    pub startup_landing: &'static str,
    #[cfg(target_os = "linux")]
    pub ssh_handler_registered: bool,
    pub ssh_deep_link_enabled: bool,
    pub jms_deep_link_enabled: bool,
    pub jms_rdp_launch_mode: &'static str,
    pub crash_logs: Vec<CrashLogFileSummary>,
    pub expanded_crash_log: Option<String>,
    pub expanded_crash_entries: Vec<CrashLogEntry>,
    pub crash_log_notice: Option<String>,
    pub ssh_debug_logs_enabled: bool,
    pub ssh_debug_log_size: Option<u64>,
    pub global_hotkey_enabled: bool,
    pub(super) global_hotkey: String,
    pub(super) global_hotkey_error: Option<String>,
    pub close_to_tray: bool,
    pub show_tray_icon: bool,
}

#[derive(Debug, Clone)]
pub struct GistHistoryModalState {
    pub(crate) request_id: uuid::Uuid,
    pub(crate) credential_slot: String,
    pub provider_idx: usize,
    pub config: SyncProviderConfig,
    pub loading: bool,
    pub revisions: Vec<netcatty_transport::sync::GistRevisionSummary>,
    pub selected_sha: Option<String>,
    pub preview_summary: Option<GistPreview>,
    pub restoring: bool,
    pub error: Option<String>,
}

#[derive(Default, Clone)]
pub struct GistPreview {
    pub(crate) payload: Arc<netcatty_domain::models::SyncPayload>,
    pub(crate) security_generation: u64,
    pub version: u64,
    pub device: Option<String>,
    pub counts: [usize; 5],
}

impl std::fmt::Debug for GistPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GistPreview")
            .field("version", &self.version)
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashLogFileSummary {
    pub file_name: String,
    pub date: String,
    pub entry_count: usize,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashLogEntry {
    pub timestamp: String,
    pub source: String,
    pub message: String,
    pub stack: Option<String>,
}
