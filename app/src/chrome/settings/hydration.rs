use super::*;

/// Toggle open select popover ID: clicking the active trigger closes it.
pub fn toggle_select_popover_id(open_id: &mut Option<String>, target_id: &str) -> bool {
    if open_id.as_deref() == Some(target_id) {
        *open_id = None;
        false
    } else {
        *open_id = Some(target_id.to_string());
        true
    }
}

pub(super) fn parse_font_weight_number(label: &str, default: u16) -> u16 {
    label
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&w| (100..=900).contains(&w))
        .unwrap_or(default)
}

pub(super) fn font_weight_label(weight: u16) -> &'static str {
    match weight {
        100 => "100 - Thin",
        200 => "200 - ExtraLight",
        300 => "300 - Light",
        400 => "400 - Normal",
        500 => "500 - Medium",
        600 => "600 - SemiBold",
        700 => "700 - Bold",
        800 => "800 - ExtraBold",
        900 => "900 - Black",
        _ => "400 - Normal",
    }
}

// Share the exact spellings used by the execution layer for shell-specific matching.
use netcatty_transport::ai::safety::{
    COMMON_PATTERNS as BLOCKLIST_COMMON, POSIX_NATIVE_PATTERNS as BLOCKLIST_POSIX_NATIVE,
    POSIX_PATTERNS as BLOCKLIST_POSIX, POWERSHELL_PATTERNS as BLOCKLIST_POWERSHELL,
};

pub fn official_legacy_command_blocklist() -> Vec<String> {
    BLOCKLIST_COMMON
        .iter()
        .chain(BLOCKLIST_POSIX_NATIVE.iter())
        .chain(BLOCKLIST_POSIX.iter())
        .map(|s| (*s).to_string())
        .collect()
}

pub fn official_default_command_blocklist() -> Vec<String> {
    netcatty_transport::ai::safety::default_command_blocklist()
}

/// Port of `domain/commandBlocklist.ts:migrateLegacyCommandBlocklist` (tested against
/// `application/state/commandBlocklistSettings.test.ts`).
pub fn migrate_legacy_command_blocklist(stored: &[String]) -> Vec<String> {
    let has_any_ps = stored
        .iter()
        .any(|p| BLOCKLIST_POWERSHELL.contains(&p.as_str()));
    if has_any_ps {
        return stored.to_vec();
    }
    let legacy = official_legacy_command_blocklist();
    let has_all_legacy = legacy.iter().all(|req| stored.contains(req));
    if !has_all_legacy {
        return stored.to_vec();
    }
    let mut out = stored.to_vec();
    for ps in BLOCKLIST_POWERSHELL {
        if !out.iter().any(|p| p == ps) {
            out.push((*ps).to_string());
        }
    }
    out
}

pub use netcatty_domain::models::settings::http_proxy::sanitize_proxy_url;

pub fn normalize_command_timeout_sec(value: u32) -> u32 {
    if value == 0 {
        return DEFAULT_AI_COMMAND_TIMEOUT_SEC;
    }
    value.clamp(1, MAX_AI_COMMAND_TIMEOUT_SEC)
}

pub fn normalize_max_iterations(value: u32) -> u32 {
    value.clamp(1, MAX_AI_MAX_ITERATIONS)
}

pub fn normalize_tool_output_max_chars(value: u32) -> u32 {
    if value == 0 {
        return DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS;
    }
    value.clamp(MIN_AI_TOOL_OUTPUT_MAX_CHARS, MAX_AI_TOOL_OUTPUT_MAX_CHARS)
}

/// Port of `SettingsApplicationTab.tsx:36-64` (`buildIssueUrl`).
pub fn build_github_issue_url(version: &str, platform: &str) -> String {
    let mapped_platform = match platform {
        "macos" | "darwin" => Some("macOS"),
        "windows" | "win32" => Some("Windows"),
        "linux" => Some("Linux"),
        _ => None,
    };
    let install_source = if version == "0.0.0" {
        "Built+from+source+%28npm+run+dev+%2F+pack%29"
    } else {
        "GitHub+Release+%28.dmg+%2F+.exe+%2F+.AppImage+%2F+.deb+%2F+.rpm+%2F+.pacman%29"
    };
    let mut url = format!(
        "https://github.com/binaricat/Netcatty/issues/new?template=bug_report.yml&title=%5BBug%5D+&version={version}&install_source={install_source}"
    );
    if let Some(p) = mapped_platform {
        url.push_str("&platform=");
        url.push_str(p);
    }
    url
}

pub use netcatty_domain::locale::{resolve_supported_locale, SUPPORTED_UI_LOCALES};
#[cfg(test)]
pub use netcatty_domain::locale::match_supported_locale;

pub(crate) fn hydrate_appearance_from_runtime(
    appearance: &Entity<AppearanceStore>,
    sr: &SettingsRuntime,
    cx: &mut App,
) {
    let s = sr.settings();
    let lang = resolve_supported_locale(&s.ui_language);
    let settings_clone = s.clone();

    appearance.update(cx, |store, cx| {
        store.plugin_packs.attach_profile(sr.root_dir());
                    store.set_custom_themes_persist_dir(sr.root_dir().into());
                    store.sync_from_app_settings(&settings_clone, cx);
        store.set_ui_language(lang, cx);
    });
}

pub(super) fn hydrate_state_from_runtime(state: &mut SettingsState, sr: &SettingsRuntime) {
    let s = sr.settings();
    state.show_recent_hosts = s.show_recent_hosts;
    state.select_before_connect = s.host_click_behavior == "select";
    state.show_only_ungrouped_root = s.show_only_ungrouped_hosts_in_root;
    state.show_sftp_tab = s.show_sftp_tab;
    state.show_host_tree_sidebar = s.show_host_tree_sidebar;
    state.notes_font.clone_from(&s.note_font_family);
    if let Some(nfs) = s.note_font_size {
        state.notes_font_size = nfs.clamp(10.0, 32.0) as u8;
    }
    if let Some(ncfs) = s.note_code_font_size {
        state.notes_code_font_size = ncfs.clamp(10.0, 32.0) as u8;
    }
    if let Some(ap) = s.extras.get("appearancePrefs").and_then(Value::as_object) {
        if let Some(v) = ap.get("appIconVariant").and_then(Value::as_str) {
            state.app_icon_variant = crate::app_icon::resolve(v).id;
        }
        if let Some(v) = ap.get("removeTopTabsDragArea").and_then(Value::as_bool) {
            state.remove_top_tabs_drag_area = v;
        }
        if let Some(v) = ap.get("autoImportKnownHosts").and_then(Value::as_bool) {
            state.auto_import_known_hosts = v;
        }
    }

    // Terminal
    if !s.terminal_theme.is_empty() {
        state.terminal_theme_id = s.terminal_theme.clone();
    }
    state.follow_app_terminal_theme = s.follow_app_terminal_theme;
    let tf = s.terminal_font_family.trim();
    state.terminal_font = if tf.is_empty() {
        "JetBrains Mono".to_string()
    } else if let Some(found) = netcatty_domain::appearance::find_terminal_font(tf) {
        found.name.to_string()
    } else {
        tf.to_string()
    };
    let cjk = s.terminal_settings.fallback_font.trim();
    state.terminal_cjk_font = if cjk.is_empty() || cjk.eq_ignore_ascii_case("auto") {
        String::new()
    } else {
        cjk.to_string()
    };
    state.terminal_font_size = s.terminal_font_size.clamp(10.0, 32.0) as u8;
    state.terminal_font_weight = font_weight_label(s.terminal_settings.font_weight);
    state.terminal_font_weight_bold = font_weight_label(s.terminal_settings.font_weight_bold);
    state.terminal_font_smoothing = s.terminal_settings.font_smoothing;
    state.terminal_font_ligatures = s.terminal_settings.font_ligatures;
    state.terminal_line_padding = s.terminal_settings.line_padding.clamp(0.0, 10.0) as u8;
    state.terminal_minimum_contrast=s.terminal_settings.minimum_contrast_ratio.round().clamp(1.,21.) as u8;
    state.terminal_emulation=crate::runtime::terminal_runtime::environment::terminal_type(&s.terminal_settings.terminal_emulation_type);
    state.terminal_cursor_style = match s.terminal_settings.cursor_shape.as_str() {
        "bar" => "bar",
        "underline" => "underline",
        _ => "block",
    };
    state.terminal_cursor_blink = s.terminal_settings.cursor_blink;
    state.terminal_highlight_cursor_line=s.terminal_settings.highlight_cursor_line;
    state.terminal_cursor_width=netcatty_terminal::themes::typography::normalize_cursor_width(s.terminal_settings.cursor_bar_width);
    state.terminal_copy_on_select = s.terminal_settings.copy_on_select;
    state.terminal_normalize_copy = s.terminal_settings.normalize_text_on_copy;
    state.terminal_preserve_selection = s.terminal_settings.preserve_selection_on_input;
    state.terminal_upload_clipboard_image = s.terminal_settings.auto_upload_clipboard_image_on_paste;
    state.terminal_bracketed_paste = !s.terminal_settings.disable_bracketed_paste;
    state.terminal_confirm_paste = s.terminal_settings.confirm_before_multiline_paste;
    state.terminal_minimum_paste_lines = s.terminal_settings.multiline_paste_confirm_min_lines.clamp(1,1000);
    state.terminal_scroll_paste = s.terminal_settings.scroll_on_paste;
    state.terminal_word_separators = s.terminal_settings.word_separators.clone();
    state.tab_double_click_behavior = match s.terminal_settings.tab_double_click_behavior.as_str() {
        "copy" => "copy",
        "disabled" => "disabled",
        _ => "duplicate",
    }.into();
    state.dynamic_tab_title = netcatty_terminal::session_title::Mode::parse(&s.terminal_settings.dynamic_tab_title_mode).id();
    state.osc_notifications = s.terminal_settings.osc_notifications.clone();
    state.terminal_middle_click_behavior = s.terminal_settings.middle_click_action();
    state.terminal_long_press_menu = s.terminal_settings.extras.get("rightClickLongPressMenu").and_then(Value::as_bool).unwrap_or(false);
    state.terminal_fullscreen_menu = s.terminal_settings.show_context_menu_over_fullscreen_apps;
    state.terminal_right_click_behavior = match s.terminal_settings.right_click_behavior.as_str() {
        "paste" => "paste",
        "select-word" => "select-word",
        _ => "context-menu",
    };
    state.terminal_scrollback = s.terminal_settings.scrollback.min(100_000);
    if let Some(bell) = s.terminal_settings.extras.get("bell").and_then(Value::as_str) {
        state.terminal_bell = match bell {
            "Visual flash" => "Visual flash",
            "System beep" => "System beep",
            _ => "Off",
        };
    }
    state.terminal_alt_is_meta = s.terminal_settings.alt_as_meta;
    state.shift_enter_enabled=s.terminal_settings.shift_enter_newline_enabled;
    state.shift_enter_text=s.terminal_settings.shift_enter_newline_text.clone();
    state.shift_enter_force=s.terminal_settings.shift_enter_force_text;
    state.terminal_option_arrow=s.terminal_settings.option_arrow_word_jump;
    state.terminal_kitty=s.terminal_settings.kitty_keyboard_protocol_enabled;
    state.has_panel_preset = sr.panel_preset().ok().flatten().is_some();
    state.terminal_side_panel_auto_open = s.terminal_side_panel_auto_open;
    let panel_id = |value: Option<&str>| {
        use crate::chrome::side_panel::state::SidePanelTool;
        value.and_then(SidePanelTool::from_id).unwrap_or(SidePanelTool::Scripts).id()
    };
    state.terminal_side_panel_tab = panel_id(s.terminal_side_panel_auto_open_tab.as_deref());
    state.local_shell_side_panel_auto_open = s.local_shell_side_panel_auto_open;
    state.local_shell_side_panel_tab = panel_id(s.local_shell_side_panel_auto_open_tab.as_deref());
    let ls = s.terminal_settings.local_shell.trim();
    state.terminal_local_shell = if ls.is_empty() || ls == "System default" {
        String::new()
    } else {
        ls.to_string()
    };
    state.terminal_local_shell_args = netcatty_domain::shell_args::format(&s.terminal_settings.local_shell_args);
    state.terminal_local_start_dir = s.terminal_settings.local_start_dir.clone();
    state.terminal_link_modifier = match s.terminal_settings.link_modifier.trim().to_ascii_lowercase().as_str() {
        "none" => "none",
        "ctrl" | "control" => "ctrl",
        "alt" | "option" => "alt",
        _ => "meta",
    };
    state.terminal_verify_host_keys = s.terminal_settings.verify_host_keys;
    state.terminal_temp_allow_legacy_algorithms = s.terminal_settings.temporary_connections_allow_legacy_algorithms;
    state.terminal_temp_network_device_mode = s.terminal_settings.temporary_connections_network_device_mode;
    state.terminal_x11_display = s.terminal_settings.x11_display.clone();
    state.default_proxy_profile_id = s.default_proxy_profile_id.clone().filter(|id| !id.is_empty());
    state.terminal_clear_wipes_scrollback = s.terminal_settings.clear_wipes_scrollback;
    state.terminal_osc52_clipboard = match s.terminal_settings.osc52_clipboard.trim().to_ascii_lowercase().as_str() {
        "off" => "off",
        "read-write" | "readwrite" => "read-write",
        "prompt" => "prompt",
        _ => "write-only",
    };
    state.terminal_show_line_timestamps = s.terminal_settings.show_line_timestamps;
    state.terminal_show_host_info_bar = s.terminal_settings.show_host_info_bar;
    state.terminal_host_info_bar_title_mode = if s.terminal_settings.host_info_bar_title_mode.trim().eq_ignore_ascii_case("label") {
        "label"
    } else {
        "address"
    };
    state.terminal_server_stats_refresh_interval = s.terminal_settings.server_stats_refresh_interval.clamp(5, 300);
    state.terminal_auto_reconnect = s.terminal_settings.ssh_auto_reconnect_enabled;
    state.terminal_auto_reconnect_interval =
        (s.terminal_settings.ssh_auto_reconnect_interval.clamp(5, 3600)) as u16;
    state.force_prompt_new_line = s.terminal_settings.force_prompt_new_line;
    state.terminal_auto_close_on_exit = s.terminal_settings.auto_close_on_exit;
    state.disconnected_notice_mode = if s.terminal_settings.disconnected_notice_mode == "dialog" { "dialog" } else { "terminal" };
    state.terminal_bold_as_bright = s.terminal_settings.draw_bold_in_bright_colors;
    state.terminal_scroll_on_input = s.terminal_settings.scroll_on_input;
    state.terminal_scroll_on_output = s.terminal_settings.scroll_on_output;
    state.terminal_scroll_on_key_press = s.terminal_settings.scroll_on_key_press;
    state.terminal_smooth_scrolling = s.terminal_settings.smooth_scrolling;
    state.hibernate_hidden_tabs = s.terminal_settings.hibernate_hidden_tabs;
    state.hibernate_hidden_tabs_delay_sec = s.terminal_settings.hibernate_hidden_tabs_delay_sec.clamp(5, 600);
    state.hibernate_keep_renderer_count = s.terminal_settings.hibernate_keep_renderer_count.min(12);
    state.hibernate_skip_alt_screen = s.terminal_settings.hibernate_skip_alt_screen;
    state.terminal_panel = super::TerminalPanelPreferences::read(&s.terminal_settings);
    state.terminal_server_stats = s.terminal_settings.show_server_stats;
    state.terminal_renderer_type = s
        .terminal_settings
        .extras
        .get("rendererType")
        .or_else(|| s.terminal_settings.extras.get("renderer"))
        .and_then(Value::as_str)
        .map(|v| match v {
            "webgl" => "webgl",
            "dom" => "dom",
            _ => "auto",
        })
        .unwrap_or("auto");
    state.terminal_inline_images =
        netcatty_domain::terminal_images::ImageOptions::read(&s.terminal_settings.extras);
    state.terminal_workspace_focus_style = if s.workspace_focus_style == "border" { "border" } else { "dim" };
    let completion=netcatty_terminal::autocomplete::Preferences::from(&s.terminal_settings);
    state.terminal_autocomplete=completion.enabled;state.completion_ghost=completion.ghost;state.completion_popup=completion.popup;
    state.completion_host_only=completion.host_only;state.completion_snippets=completion.snippets;
    state.terminal_password_assist = match s.terminal_settings.password_prompt_assist.as_str() { "off"=>"off", "picker"=>"picker", _=>"hint" }.into();
    state.terminal_keyword_highlight_enabled = s.terminal_settings.keyword_highlight_enabled;
    state.terminal_keyword_rules =
        normalize_keyword_highlight_rules(&s.terminal_settings.keyword_highlight_rules);

    // Shortcuts (per-scheme Mac & PC overrides)
    if let Some(scheme) = s.extras.get("hotkeyScheme").and_then(Value::as_str) {
        state.hotkey_scheme = HotkeyScheme::from_id(scheme);
    }
    state.disable_terminal_font_zoom = s.disable_terminal_font_zoom;
    state.shell_only_tab_numbers = s.shell_only_tab_number_shortcuts;
    state.show_tab_number_badges = s.show_tab_number_badges;
    for (id, binding) in &s.custom_key_bindings {
        if let Some(static_id) = sections::lookup_shortcut_id(id) {
            if let Some(ref mac) = binding.mac {
                if mac == "Disabled" {
                    state.disabled_shortcut_ids_mac.insert(static_id);
                } else {
                    state.custom_shortcuts_mac.insert(static_id, mac.clone());
                }
            }
            if let Some(ref pc) = binding.pc {
                if pc == "Disabled" {
                    state.disabled_shortcut_ids_pc.insert(static_id);
                } else {
                    state.custom_shortcuts_pc.insert(static_id, pc.clone());
                }
            }
        }
    }

    // SFTP
    state.sftp_double_click = if s.sftp_double_click_behavior == "transfer" {
        "Transfer file"
    } else {
        "Open file"
    };
    state.sftp_default_view = if s.sftp_default_view_mode == "tree" {
        "Tree View"
    } else {
        "List View"
    };
    state.sftp_tree_folder_double_click = if s.sftp_tree_double_click_behavior == "expand" {
        "Expand / collapse"
    } else {
        "Enter directory"
    };
    state.sftp_show_hidden = s.sftp_show_hidden_files;
    state.sftp_auto_sync = s.sftp_auto_sync;
    state.sftp_compressed_upload = s.sftp_use_compressed_upload;
    state.sftp_packed_download = s.sftp_use_packed_download;
    state.sftp_skip_unchanged = s.sftp_skip_unchanged;
    state.sftp_auto_open_sidebar = s.sftp_auto_open_sidebar;
    state.sftp_follow_cwd = s.sftp_follow_terminal_cwd;
    state.sftp_transfer_concurrency = s.folder_transfer_concurrency();
    state.sftp_idle_ttl = tab_sftp::saved_ssh_idle_preset(s).0;
    if let Some(se) = s.extras.get("sftpExtras").and_then(Value::as_object) {
        if let Some(dir) = se.get("downloadDir").and_then(Value::as_str) {
            state.sftp_download_dir = dir.to_string();
        }
        state.sftp_default_app_path = se.get("defaultAppPath").and_then(Value::as_str)
            .filter(|path| std::path::Path::new(path).is_absolute()).map(str::to_owned);
        if let Some(op) = se.get("defaultOpener").and_then(Value::as_str) {
            state.sftp_default_opener = match op {
                "Built-in Editor" => "Built-in Editor",
                "System Application" if state.sftp_default_app_path.is_some() => "System Application",
                _ => "Ask every time",
            };
        }
    }

    state.app_lock_enabled = sr.is_app_lock_configured();

    // Hydrate AI providers & settings
    state.ai_permission_mode=crate::chrome::side_panel::state::AiPermissionMode::from_setting(&s.ai.global_permission_mode);
    state.ai_tool_integration_mode = match s.ai.tool_integration_mode.as_str() {
        "skills" => "Built-in Only",
        "disabled" => "Disabled",
        _ => "MCP + Built-in Tools",
    };
    let stored_providers = tab_ai::stored_provider_configs(&s.ai);
    if !stored_providers.is_empty() {
        let mut loaded = Vec::new();
        for item in stored_providers {
            let Some(obj) = item.as_object() else { continue };
            let id = obj
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("provider")
                .to_string();
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Provider")
                .to_string();
            let provider_type = obj
                .get("providerId")
                .or_else(|| obj.get("providerType"))
                .and_then(Value::as_str)
                .unwrap_or("OpenAI Compatible")
                .to_string();
            let api_key = obj
                .get("apiKey")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let base_url = obj
                .get("baseURL")
                .or_else(|| obj.get("baseUrl"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let models: Vec<String> = obj
                .get("models")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let model = obj
                .get("defaultModel")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .or_else(|| models.first().cloned())
                .unwrap_or_default();
            let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            loaded.push(LocalAiProvider {
                id,
                provider_type,
                name,
                api_key,
                base_url,
                model,
                enabled,
            });
        }
        state.ai_providers = loaded;
    }
    if !s.ai.command_blocklist.is_empty() {
        state.ai_command_blocklist = migrate_legacy_command_blocklist(&s.ai.command_blocklist);
    }
    state.ai_command_timeout_sec = normalize_command_timeout_sec(s.ai.command_timeout);
    state.ai_response_idle_sec = s.ai.response_idle_seconds();
    state.ai_max_iterations = normalize_max_iterations(s.ai.max_iterations);
    state.ai_terminal_selection_action = s.ai.show_terminal_selection_action;
    if let Some(cap) = s.ai.extras.get("toolOutputMaxChars").and_then(Value::as_u64) {
        state.ai_tool_output_max_chars = normalize_tool_output_max_chars(cap as u32);
    }
    if let Some(v) = s.ai.extras.get("autoLlmTitle").and_then(Value::as_bool) {
        state.ai_auto_llm_title = v;
    }
    state.ai_default_agent = s.ai.default_agent_id().to_owned();
    if let Some(arr) = s.ai.extras.get("externalAgents").and_then(Value::as_array) {
        let mut agents: Vec<_> = arr.iter().filter_map(ExternalAgentConfig::from_stored).collect();
        for default in std::mem::take(&mut state.ai_external_agents) {
            if default.source.is_none() && !agents.iter().any(|agent| agent.managed_key() == default.id) {
                agents.push(default);
            }
        }
        state.cli_codex.runtime = match agents.iter().find(|a| a.managed_key() == "codex")
            .and_then(|a| a.source.as_ref()).and_then(|row| row["codexRuntime"].as_str()) {
            Some("app-server") => netcatty_domain::cli_runtime::CodexRuntime::AppServer,
            _ => netcatty_domain::cli_runtime::CodexRuntime::Sdk,
        };
        state.grok_runtime = agents.iter().find(|a| a.managed_key() == "grok")
            .and_then(|a| a.source.as_ref())
            .map(netcatty_transport::external_agent::grok_runtime)
            .unwrap_or(netcatty_domain::cli_runtime::GrokRuntime::Acp)
            .as_str().into();
        state.ai_external_agents = agents;
    }
    match sr.saved_ai_privacy() {
        Ok(config) => {
            state.ai_privacy = config.unwrap_or_default();
            state.ai_privacy_error = None;
        }
        Err(error) => state.ai_privacy_error = Some(error.to_owned()),
    }
    ai_privacy::hydrate(state, sr);
    permission_grants::hydrate(state, sr);
    if let Some(arr) = s.ai.extras.get("mcpServers").and_then(Value::as_array) {
        let mut servers = Vec::new();
        for item in arr {
            let Some(obj) = item.as_object() else { continue };
            servers.push(McpServerConfig {
                id: obj
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("mcp")
                    .to_string(),
                name: obj
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("MCP Server")
                    .to_string(),
                transport: match obj.get("transport").and_then(Value::as_str) {
                    Some("http") => McpServerTransport::Http,
                    _ => McpServerTransport::Stdio,
                },
                command: obj
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                args: obj
                    .get("args")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: obj
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            });
        }
        state.ai_mcp_servers = servers;
    }
    if let Some(ed) = s.extras.get("externalEditor") {
        state.sftp_external_editor=ExternalEditorConfig::read(ed);
    }
    state.sftp_associations = file_associations(sr);
    use netcatty_transport::http_proxy::HttpNetworkProxyMode;
    let proxy = saved_http_proxy(s);
    state.network_proxy_mode = match proxy.mode {
        HttpNetworkProxyMode::Direct => "Direct connection",
        HttpNetworkProxyMode::Custom => "Custom proxy",
        HttpNetworkProxyMode::System => "Use system proxy",
    };
    state.network_proxy_url = proxy.url.clone();
    state.network_proxy_bypass = proxy.bypass.clone();
    if let Some(mins) = s.extras.get("appLockTimeoutMinutes").and_then(Value::as_u64) {
        let m = mins as u32;
        if APP_LOCK_TIMEOUT_OPTIONS_MINUTES.contains(&m) {
            state.app_lock_timeout_minutes = m;
        }
    } else if let Some(timeout) = s.extras.get("appLockTimeout").and_then(Value::as_str) {
        if let Some(m) = app_lock_timeout_minutes_from_str(timeout) {
            state.app_lock_timeout_minutes = m;
        }
    }
    state.system_unlock_enabled = s
        .extras
        .get("systemUnlockEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    state.system_unlock_auto_prompt_enabled = state.system_unlock_enabled
        && s.extras
            .get("systemUnlockAutoPromptEnabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    state.auto_update_enabled = sr.automatic_updates();
    let launch=crate::shell::auto_launch::os_auto_launch_enabled().ok().flatten();
    state.auto_launch_supported=launch.is_some();
    // A disabled control must not erase the last preference on an unrelated save.
    state.auto_launch_enabled = launch.unwrap_or_else(|| {
        s.extras.get("systemPrefs")
            .and_then(|p| p.get("autoLaunchEnabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    });
    state.restore_previous_session = sr.restore_previous_session();
    state.restore_terminal_cwd = sr.restore_terminal_cwd();
    state.startup_landing = sr.startup_landing();
    if let Some(sp) = s.extras.get("systemPrefs").and_then(Value::as_object) {
        if let Some(v) = sp.get("sshDeepLinkEnabled").and_then(Value::as_bool) {
            state.ssh_deep_link_enabled = v;
        }
        if let Some(v) = sp.get("jmsDeepLinkEnabled").and_then(Value::as_bool) {
            state.jms_deep_link_enabled = v;
        }
        if let Some(v) = sp.get("jumpServerRdpLaunchMode").and_then(Value::as_str) {
            state.jms_rdp_launch_mode = match v {
                "system" => "system",
                _ => "builtin",
            };
        }
        if let Some(v) = sp.get("sshDebugLogsEnabled").and_then(Value::as_bool) {
            state.ssh_debug_logs_enabled = v;
        }
        if let Some(v) = sp.get("globalHotkeyEnabled").and_then(Value::as_bool) {
            state.global_hotkey_enabled = v;
        }
        if let Some(v) = sp.get("globalHotkey").and_then(Value::as_str)
            .map(str::trim).filter(|v| !v.is_empty() && *v != "Disabled") {
            state.global_hotkey = v.to_owned();
        }
        if let Some(v) = sp.get("closeToTray").and_then(Value::as_bool) {
            state.close_to_tray = v;
        }
        if let Some(v) = sp.get("showTrayIcon").and_then(Value::as_bool) {
            state.show_tray_icon = v;
        }
    }
    if let Some(pp) = s.extras.get("pluginPrefs").and_then(Value::as_object) {
        if let Some(v) = pp.get("debugLogs").and_then(Value::as_bool) {
            state.plugin_debug_logs = v;
        }
        if let Some(v) = pp.get("logLevel").and_then(Value::as_str) {
            state.plugin_log_level = match v {
                "Error" => "Error",
                "Warn" => "Warn",
                "Debug" => "Debug",
                _ => "Info",
            };
        }
        if let Some(arr) = pp.get("thirdPartyUrls").and_then(Value::as_array) {
            state.plugin_sources = arr
                .iter()
                .filter_map(|value| {
                    if let Some(url) = value.as_str() {
                        Some(netcatty_domain::plugin_market::PluginSource::from_url(url))
                    } else {
                        serde_json::from_value(value.clone()).ok()
                    }
                })
                .collect();
        }
        if let Some(modes) = pp.get("permissionModes").and_then(Value::as_object) {
            state.plugin_permission_modes = modes
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|mode| (key.clone(), mode.to_owned())))
                .collect();
        }
    }
    hydrate_sync_settings(state, sr);
}

pub(super) fn hydrate_sync_settings(state: &mut SettingsState, sr: &SettingsRuntime) {
    let s = sr.settings();
    state.sync_auto_enabled = sr.auto_sync_enabled();
    if let Some(drafts) = sr.local_ui::<Value>("desktopSyncDrafts") {
        for provider in state.sync_providers.iter_mut().filter(|p| !p.connected) {
            let draft = &drafts[&provider.id];
            let text = |key: &str| draft[key].as_str().unwrap_or_default().to_owned();
            let creds = &mut provider.creds;
            match provider.id.as_str() {
                "webdav" if creds.webdav_url.is_empty() && draft["endpoint"].is_string() => {
                    creds.webdav_url = text("endpoint");
                    creds.webdav_username = text("username");
                    creds.webdav_auth = serde_json::from_value(draft["authType"].clone()).unwrap_or_default();
                }
                "s3" if creds.s3_endpoint.is_empty() && draft["endpoint"].is_string() => {
                    creds.s3_endpoint = text("endpoint");
                    creds.s3_region = text("region");
                    creds.s3_bucket = text("bucket");
                    creds.s3_prefix = draft["prefix"].as_str().map(str::to_owned);
                    creds.s3_force_path_style = draft["forcePathStyle"] == true;
                }
                _ => (),
            }
        }
    }
    if let Some(sp) = s.extras.get("syncPrefs").and_then(Value::as_object) {
        state.sync_chat_history=sp.get("chatHistory").and_then(Value::as_bool).unwrap_or(false);
        if let Some(v) = sp.get("convergentEnabled").and_then(Value::as_bool) {
            state.sync_convergent_enabled = v;
        }
        if let Some(v) = sp.get("syncStrategy").and_then(Value::as_str) {
            state.sync_strategy = netcatty_domain::sync::normalize_cloud_sync_strategy(Some(v));
        }
    }
}




pub(crate) fn saved_http_proxy(
    settings: &netcatty_domain::models::AppSettings,
) -> netcatty_transport::http_proxy::HttpNetworkProxyConfig {
    let proxy = settings.extras.get("networkProxy");
    let field = |key: &str| {
        proxy
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
    };
    let bypass = field("bypass");
    netcatty_transport::http_proxy::HttpNetworkProxyConfig::from_wire(
        field("mode"),
        sanitize_proxy_url(field("url")),
        if bypass.is_empty() {
            DEFAULT_HTTP_NETWORK_PROXY_BYPASS
        } else {
            bypass
        },
    )
}

fn file_associations(sr: &SettingsRuntime) -> Vec<LocalSftpAssociation> {
    sr.settings().extras.get("fileAssociations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| Some(LocalSftpAssociation {
            extension: item.get("extension")?.as_str()?.to_owned(),
            opener: item.get("opener")?.as_str()?.to_owned(),
        }))
        .collect()
}

impl SettingsWindowView {
    /// The opener can save a rule while Settings is open. Update just the list
    /// so the next unrelated save keeps that rule and any in-progress drafts.
    pub(crate) fn refresh_file_associations(sr: &SettingsRuntime, cx: &mut App) {
        let Some(handle) = settings_window(Some(sr.root_dir()), cx) else { return };
        let _ = handle.update(cx, |root, _, cx| {
            let Ok(root) = root.downcast::<gpui_kit::base::Root>() else { return };
            let Ok(view) = root.read(cx).view().clone().downcast::<Self>() else { return };
            view.update(cx, |view, cx| {
                if let Some(runtime) = view.settings_runtime.as_mut() {
                    runtime.adopt_file_associations(sr);
                }
                view.state.sftp_associations = file_associations(sr);
                cx.notify();
            });
        });
    }
}
