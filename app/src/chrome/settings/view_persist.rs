use super::*;

/// Selective `memoryKeys` RMW merge matching `syncConfigPersist.ts:46-96` (`11a2-308`).
pub(super) fn merge_sync_prefs_for_persist(
    stored: Option<&serde_json::Map<String, Value>>,
    memory: &serde_json::Map<String, Value>,
    memory_keys: &std::collections::BTreeSet<&'static str>,
) -> serde_json::Map<String, Value> {
    let mut out = stored.cloned().unwrap_or_default();
    for (k, v) in memory {
        if memory_keys.contains(k.as_str()) || !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

impl SettingsWindowView {
    pub(crate) fn persist_plugin_permission_mode(&mut self, key: &str, mode: &str) {
        let Some(sr) = self.settings_runtime.as_mut() else {
            return;
        };
        if let Err(error) = sr.save_plugin_permission_mode(key, mode) {
            crate::chrome::overlays::toast_error(error.to_string(), None);
        }
    }

    pub(crate) fn persist_settings(&mut self, cx: &App) {
        let Some(sr) = self.settings_runtime.as_mut() else {
            return;
        };
        let app_store = self.appearance.read(cx);
        let theme_mode = app_store.theme_mode.id().to_string();
        let light_ui_theme_id = app_store.light_ui_theme_id.clone();
        let dark_ui_theme_id = app_store.dark_ui_theme_id.clone();
        let accent_mode = match app_store.accent_mode {
            AccentMode::Theme => "theme".to_string(),
            AccentMode::Custom => "custom".to_string(),
        };
        let custom_accent = app_store.persisted_custom_accent();
        let ui_font_family_id = app_store.ui_font_family_id.clone();
        let ui_language = resolve_supported_locale(app_store.ui_language).to_string();
        let window_opacity = app_store.window_opacity;
        let window_background_blur = app_store.window_background_blur;

        let state = &self.state;
        let font_weight_bold = parse_font_weight_number(state.terminal_font_weight_bold, 700);
        let font_smoothing = state.terminal_font_smoothing;
        let font_ligatures = state.terminal_font_ligatures;
        let line_padding = state.terminal_line_padding as f32;
        let minimum_contrast=f32::from(state.terminal_minimum_contrast);
        let fallback_font = if state.terminal_cjk_font.trim().eq_ignore_ascii_case("auto") {
            String::new()
        } else {
            state.terminal_cjk_font.clone()
        };
        let term_emulation = state.terminal_emulation.to_string();
        let scrollback = state.terminal_scrollback;
        let cursor_shape = state.terminal_cursor_style.to_string();
        let cursor_blink = state.terminal_cursor_blink;
        let cursor_width=state.terminal_cursor_width;
        let highlight_cursor_line=state.terminal_highlight_cursor_line;
        let copy_on_select = state.terminal_copy_on_select;
        let normalize_copy = state.terminal_normalize_copy;
        let preserve_selection = state.terminal_preserve_selection;
        let upload_clipboard_image = state.terminal_upload_clipboard_image;
        let (bracketed,confirm,minimum,scroll_paste)=(state.terminal_bracketed_paste,state.terminal_confirm_paste,state.terminal_minimum_paste_lines,state.terminal_scroll_paste);
        let word_separators = state.terminal_word_separators.clone();
        let right_click_behavior = state.terminal_right_click_behavior.to_string();
        let tab_double_click = state.tab_double_click_behavior.clone();
        let dynamic_title = state.dynamic_tab_title;
        let osc_notifications = state.osc_notifications.clone();
        let middle_click_behavior = state.terminal_middle_click_behavior.to_string();
        let long_press_menu = state.terminal_long_press_menu;
        let fullscreen_menu = state.terminal_fullscreen_menu;
        let alt_as_meta = state.terminal_alt_is_meta;
        let shift_enter_enabled=state.shift_enter_enabled;
        let shift_enter_text=state.shift_enter_text.clone();
        let shift_enter_force=state.shift_enter_force;
        let option_arrow=state.terminal_option_arrow;
        let kitty=state.terminal_kitty;
        let force_prompt_new_line = state.force_prompt_new_line;
        let auto_close = state.terminal_auto_close_on_exit;
        let disconnected_notice_mode = state.disconnected_notice_mode;
        let draw_bold_bright = state.terminal_bold_as_bright;
        let scroll_on_input = state.terminal_scroll_on_input;
        let scroll_on_output = state.terminal_scroll_on_output;
        let scroll_on_key_press = state.terminal_scroll_on_key_press;
        let smooth_scrolling = state.terminal_smooth_scrolling;
        let hibernate_hidden_tabs = state.hibernate_hidden_tabs;
        let hibernate_delay = state.hibernate_hidden_tabs_delay_sec;
        let keep = state.hibernate_keep_renderer_count;
        let skip_alt_screen = state.hibernate_skip_alt_screen;
        let terminal_panel = state.terminal_panel;
        let show_server_stats = state.terminal_server_stats;
        let verify_host_keys = state.terminal_verify_host_keys;
        let ssh_auto_reconnect = state.terminal_auto_reconnect;
        let ssh_auto_reconnect_interval = state.terminal_auto_reconnect_interval as u32;
        let renderer_type = state.terminal_renderer_type.to_string();
        let terminal_bell = state.terminal_bell.to_string();
        let terminal_inline_images = state.terminal_inline_images;
        let local_shell = if state.terminal_local_shell.trim().is_empty()
            || state.terminal_local_shell == "System default"
        {
            String::new()
        } else {
            state.terminal_local_shell.clone()
        };
        let side_panel_auto_open = state.terminal_side_panel_auto_open;
        let side_panel_tab = Some(state.terminal_side_panel_tab.to_string());
        let local_shell_side_panel_auto_open = state.local_shell_side_panel_auto_open;
        let local_shell_side_panel_tab = Some(state.local_shell_side_panel_tab.to_string());
        let local_shell_args = netcatty_domain::shell_args::parse(&state.terminal_local_shell_args);
        let local_start_dir = state.terminal_local_start_dir.trim().to_string();
        let link_modifier = state.terminal_link_modifier.to_string();
        let temp_allow_legacy = state.terminal_temp_allow_legacy_algorithms;
        let temp_network_device = state.terminal_temp_network_device_mode;
        let x11_display = state.terminal_x11_display.trim().to_string();
        let default_proxy_profile_id = state.default_proxy_profile_id.clone().filter(|s| !s.is_empty());
        let clear_wipes_scrollback = state.terminal_clear_wipes_scrollback;
        let osc52_clipboard = state.terminal_osc52_clipboard.to_string();
        let show_line_timestamps = state.terminal_show_line_timestamps;
        let show_host_info_bar = state.terminal_show_host_info_bar;
        let host_info_bar_title_mode = state.terminal_host_info_bar_title_mode.to_string();
        let server_stats_refresh_interval = state.terminal_server_stats_refresh_interval.clamp(5, 300);
        let workspace_focus_style = state.terminal_workspace_focus_style.to_owned();
        let autocomplete_enabled = state.terminal_autocomplete;
        let (ghost,popup,host_only,snippets)=(state.completion_ghost,state.completion_popup,state.completion_host_only,state.completion_snippets);
        let password_assist = state.terminal_password_assist.clone();
        let kw_enabled = state.terminal_keyword_highlight_enabled;
        let kw_rules = state.terminal_keyword_rules.clone();
        let note_font_family = state.notes_font.clone();
        let note_font_size = Some(state.notes_font_size as f32);
        let note_code_font_size = Some(state.notes_code_font_size as f32);

        // Vault & Shortcuts
        let show_recent_hosts = state.show_recent_hosts;
        let host_click_behavior = if state.select_before_connect {
            "select".to_string()
        } else {
            "connect".to_string()
        };
        let show_only_ungrouped = state.show_only_ungrouped_root;
        let show_sftp_tab = state.show_sftp_tab;
        let show_host_tree = state.show_host_tree_sidebar;
        let disable_zoom = state.disable_terminal_font_zoom;
        let shell_only_nums = state.shell_only_tab_numbers;
        let show_tab_badges = state.show_tab_number_badges;
        let hotkey_scheme_id = state.hotkey_scheme.id().to_string();

        let mut custom_key_bindings: BTreeMap<String, DomainKeyBinding> = BTreeMap::new();
        for (&id, chord) in &state.custom_shortcuts_mac {
            let entry = custom_key_bindings
                .entry(id.to_string())
                .or_default();
            entry.mac = Some(chord.clone());
        }
        for (&id, chord) in &state.custom_shortcuts_pc {
            let entry = custom_key_bindings
                .entry(id.to_string())
                .or_default();
            entry.pc = Some(chord.clone());
        }
        for &id in &state.disabled_shortcut_ids_mac {
            let entry = custom_key_bindings
                .entry(id.to_string())
                .or_default();
            entry.mac = Some("Disabled".to_string());
        }
        for &id in &state.disabled_shortcut_ids_pc {
            let entry = custom_key_bindings
                .entry(id.to_string())
                .or_default();
            entry.pc = Some("Disabled".to_string());
        }

        // SFTP
        let sftp_double_click = if state.sftp_double_click == "Transfer file" {
            "transfer".to_string()
        } else {
            "open".to_string()
        };
        let sftp_view_mode = if state.sftp_default_view == "Tree View" {
            "tree".to_string()
        } else {
            "list".to_string()
        };
        let sftp_tree_dc = if state.sftp_tree_folder_double_click == "Expand / collapse" {
            "expand".to_string()
        } else {
            "navigate".to_string()
        };
        let sftp_show_hidden = state.sftp_show_hidden;
        let sftp_auto_sync = state.sftp_auto_sync;
        let sftp_compressed_upload = state.sftp_compressed_upload;
        let sftp_packed_download = state.sftp_packed_download;
        let sftp_skip_unchanged = state.sftp_skip_unchanged;
        let sftp_auto_open_sidebar = state.sftp_auto_open_sidebar;
        let sftp_follow_cwd = state.sftp_follow_cwd;
        let sftp_extras = json!({
            "downloadDir": state.sftp_download_dir,
            "transferConcurrency": state.sftp_transfer_concurrency,
            "idleTtl": state.sftp_idle_ttl,
            "defaultOpener": state.sftp_default_opener,
            "defaultAppPath": state.sftp_default_app_path,
        });

        // AI
        let ai_permission_mode=state.ai_permission_mode.setting().to_owned();
        let ai_tool_mode = match state.ai_tool_integration_mode {
            "Built-in Only" => "skills".to_string(),
            "Disabled" => "disabled".to_string(),
            _ => "mcp".to_string(),
        };
        let ai_timeout = normalize_command_timeout_sec(state.ai_command_timeout_sec);
        let ai_max_iter = normalize_max_iterations(state.ai_max_iterations);
        let ai_output_cap = normalize_tool_output_max_chars(state.ai_tool_output_max_chars);
        let ai_sel_action = state.ai_terminal_selection_action;
        let ai_auto_title = state.ai_auto_llm_title;
        let ai_default_agent = state.ai_default_agent.to_string();

        let external_editor = state.sftp_external_editor.stored();
        let file_associations: Vec<Value> = state
            .sftp_associations
            .iter()
            .map(|a| json!({ "extension": a.extension, "opener": a.opener }))
            .collect();
        let external_agents: Vec<Value> = state
            .ai_external_agents
            .iter()
            .filter_map(ExternalAgentConfig::to_stored)
            .collect();
        let mcp_servers: Vec<Value> = state
            .ai_mcp_servers
            .iter()
            .map(|m| {
                json!({
                    "id": m.id,
                    "name": m.name,
                    "transport": m.transport.id(),
                    "command": m.command,
                    "args": m.args,
                    "url": m.url,
                    "enabled": m.enabled,
                })
            })
            .collect();
        let sanitized_proxy_url = sanitize_proxy_url(&state.network_proxy_url);
        let proxy_mode_wire = match state.network_proxy_mode {
            "Direct connection" => "direct",
            "Custom proxy" => "custom",
            _ => "system",
        };
        let proxy_bypass = if state.network_proxy_bypass.trim().is_empty() {
            DEFAULT_HTTP_NETWORK_PROXY_BYPASS
        } else {
            state.network_proxy_bypass.trim()
        };
        netcatty_transport::http_proxy::set_global_http_proxy(
            netcatty_transport::http_proxy::HttpNetworkProxyConfig::from_wire(
                proxy_mode_wire,
                &sanitized_proxy_url,
                proxy_bypass,
            ),
        );
        let proxy_cfg = json!({
            "mode": proxy_mode_wire,
            "url": sanitized_proxy_url,
            "bypass": proxy_bypass,
        });
        let lock_timeout_minutes = state.app_lock_timeout_minutes;
        let lock_timeout = app_lock_timeout_label(lock_timeout_minutes).to_string();
        let system_unlock_enabled = state.app_lock_enabled && state.system_unlock_enabled;
        let system_unlock_auto_prompt_enabled =
            system_unlock_enabled && state.system_unlock_auto_prompt_enabled;
        let system_extras = json!({
            "autoUpdateEnabled": state.auto_update_enabled,
            "autoLaunchEnabled": state.auto_launch_enabled,
            "restorePreviousSession": state.restore_previous_session,
            "restoreTerminalCwd": state.restore_terminal_cwd,
            "startupLanding": state.startup_landing,
            "sshDeepLinkEnabled": state.ssh_deep_link_enabled,
            "jmsDeepLinkEnabled": state.jms_deep_link_enabled,
            "jumpServerRdpLaunchMode": state.jms_rdp_launch_mode,
            "sshDebugLogsEnabled": state.ssh_debug_logs_enabled,
            "globalHotkeyEnabled": state.global_hotkey_enabled,
            "globalHotkey": state.global_hotkey,
            "closeToTray": state.close_to_tray,
            "showTrayIcon": state.show_tray_icon,
        });
        let plugin_extras = json!({
            "debugLogs": state.plugin_debug_logs,
            "logLevel": state.plugin_log_level,
            "thirdPartyUrls": state.plugin_sources,
            "permissionModes": state.plugin_permission_modes,
        });
        let strategy_str = match state.sync_strategy {
            netcatty_domain::sync::CloudSyncStrategy::SmartMerge => "smartMerge",
            netcatty_domain::sync::CloudSyncStrategy::SmartMergePreserve => "smartMergePreserve",
            netcatty_domain::sync::CloudSyncStrategy::PreferCloud => "preferCloud",
            netcatty_domain::sync::CloudSyncStrategy::PreferLocal => "preferLocal",
        };
        let sync_extras = json!({
            "autoSyncEnabled": state.sync_auto_enabled,
            "convergentEnabled": state.sync_convergent_enabled,
            "chatHistory":state.sync_chat_history,
            "syncStrategy": strategy_str,
        });
        let appearance_extras = json!({
            "appIconVariant": state.app_icon_variant,
            "removeTopTabsDragArea": state.remove_top_tabs_drag_area,
            "autoImportKnownHosts": state.auto_import_known_hosts,
        });

        let sync_prefs_dirty_keys = std::mem::take(&mut self.state.sync_prefs_dirty_keys);
        if let Err(error)=sr.save_window_form(|s| {
            // Appearance
            s.theme = theme_mode;
            s.light_ui_theme_id = light_ui_theme_id;
            s.dark_ui_theme_id = dark_ui_theme_id;
            s.accent_mode = accent_mode;
            s.custom_accent = custom_accent;
            s.ui_font_family_id = ui_font_family_id;
            s.ui_language = ui_language;
            s.window_opacity = window_opacity;
            s.window_background_blur = window_background_blur;
            s.note_font_family = note_font_family;
            s.note_font_size = note_font_size;
            s.note_code_font_size = note_code_font_size;
            s.show_recent_hosts = show_recent_hosts;
            s.host_click_behavior = host_click_behavior;
            s.show_only_ungrouped_hosts_in_root = show_only_ungrouped;
            s.show_sftp_tab = show_sftp_tab;
            s.show_host_tree_sidebar = show_host_tree;

            // Terminal
            app_store.write_terminal_settings(s);
            s.terminal_settings.font_weight_bold = font_weight_bold;
            s.terminal_settings.font_smoothing = font_smoothing;
            s.terminal_settings.font_ligatures = font_ligatures;
            s.terminal_settings.line_padding = line_padding;
            s.terminal_settings.minimum_contrast_ratio=minimum_contrast;
            s.terminal_settings.fallback_font = fallback_font;
            s.terminal_settings.terminal_emulation_type = term_emulation;
            s.terminal_settings.scrollback = scrollback;
            s.terminal_settings.cursor_shape = cursor_shape;
            s.terminal_settings.cursor_blink = cursor_blink;
            s.terminal_settings.highlight_cursor_line=highlight_cursor_line;
            s.terminal_settings.cursor_bar_width=f32::from(cursor_width);
            s.terminal_settings.copy_on_select = copy_on_select;
            s.terminal_settings.normalize_text_on_copy = normalize_copy;
            s.terminal_settings.preserve_selection_on_input = preserve_selection;
            s.terminal_settings.auto_upload_clipboard_image_on_paste = upload_clipboard_image;
            s.terminal_settings.disable_bracketed_paste = !bracketed;
            s.terminal_settings.confirm_before_multiline_paste = confirm;
            s.terminal_settings.multiline_paste_confirm_min_lines = minimum;
            s.terminal_settings.scroll_on_paste = scroll_paste;
            s.terminal_settings.word_separators = word_separators;
            s.terminal_settings.right_click_behavior = right_click_behavior;
            s.terminal_settings.tab_double_click_behavior = tab_double_click;
            s.terminal_settings.dynamic_tab_title_mode = dynamic_title.into();
            s.terminal_settings.osc_notifications = osc_notifications;
            if middle_click_behavior != s.terminal_settings.middle_click_action() {
                s.terminal_settings.middle_click_behavior = middle_click_behavior;
            }
            if long_press_menu || s.terminal_settings.extras.contains_key("rightClickLongPressMenu") {
                s.terminal_settings.extras.insert("rightClickLongPressMenu".into(),Value::Bool(long_press_menu));
            }
            s.terminal_settings.show_context_menu_over_fullscreen_apps = fullscreen_menu;
            s.terminal_settings.alt_as_meta = alt_as_meta;
            s.terminal_settings.option_arrow_word_jump=option_arrow;
            s.terminal_settings.kitty_keyboard_protocol_enabled=kitty;
            s.terminal_settings.shift_enter_newline_enabled=shift_enter_enabled;
            s.terminal_settings.shift_enter_newline_text=shift_enter_text;
            s.terminal_settings.shift_enter_force_text=shift_enter_force;
            s.terminal_settings.force_prompt_new_line = force_prompt_new_line;
            s.terminal_settings.auto_close_on_exit = auto_close;
            s.terminal_settings.disconnected_notice_mode = disconnected_notice_mode.into();
            s.terminal_settings.draw_bold_in_bright_colors = draw_bold_bright;
            s.terminal_settings.scroll_on_input = scroll_on_input;
            s.terminal_settings.scroll_on_output = scroll_on_output;
            s.terminal_settings.scroll_on_key_press = scroll_on_key_press;
            s.terminal_settings.smooth_scrolling = smooth_scrolling;
            s.terminal_settings.hibernate_hidden_tabs = hibernate_hidden_tabs;
            s.terminal_settings.hibernate_hidden_tabs_delay_sec = hibernate_delay;
            s.terminal_settings.hibernate_keep_renderer_count = keep;
            s.terminal_settings.hibernate_skip_alt_screen = skip_alt_screen;
            terminal_panel.write(&mut s.terminal_settings);
            s.terminal_settings.show_server_stats = show_server_stats;
            s.terminal_settings.verify_host_keys = verify_host_keys;
            s.terminal_settings.ssh_auto_reconnect_enabled = ssh_auto_reconnect;
            s.terminal_settings.ssh_auto_reconnect_interval = ssh_auto_reconnect_interval;
            s.terminal_settings
                .extras
                .insert("rendererType".to_string(), Value::String(renderer_type));
            s.terminal_settings
                .extras
                .insert("bell".to_string(), Value::String(terminal_bell));
            terminal_inline_images.write(&mut s.terminal_settings.extras);
            s.terminal_settings.local_shell = local_shell;
            s.terminal_settings.local_shell_args = local_shell_args;
            s.terminal_settings.local_start_dir = local_start_dir;
            s.terminal_settings.link_modifier = link_modifier;
            s.terminal_settings.temporary_connections_allow_legacy_algorithms = temp_allow_legacy;
            s.terminal_settings.temporary_connections_network_device_mode = temp_network_device;
            s.terminal_settings.x11_display = x11_display;
            s.terminal_settings.clear_wipes_scrollback = clear_wipes_scrollback;
            s.terminal_settings.osc52_clipboard = osc52_clipboard;
            s.terminal_settings.show_line_timestamps = show_line_timestamps;
            s.terminal_settings.show_host_info_bar = show_host_info_bar;
            s.terminal_settings.host_info_bar_title_mode = host_info_bar_title_mode;
            s.terminal_settings.server_stats_refresh_interval = server_stats_refresh_interval;
            s.terminal_side_panel_auto_open = side_panel_auto_open;
            s.terminal_side_panel_auto_open_tab = side_panel_tab;
            s.local_shell_side_panel_auto_open = local_shell_side_panel_auto_open;
            s.local_shell_side_panel_auto_open_tab = local_shell_side_panel_tab;
            s.default_proxy_profile_id = default_proxy_profile_id;
            s.workspace_focus_style = workspace_focus_style;
            s.terminal_settings.autocomplete_enabled = autocomplete_enabled;
            s.terminal_settings.autocomplete_ghost_text=ghost;s.terminal_settings.autocomplete_popup_menu=popup;
            s.terminal_settings.extras.insert("autocompleteHistoryScope".into(),json!(if host_only{"host"}else{"global"}));
            s.terminal_settings.extras.insert("autocompleteShowSnippets".into(),json!(snippets));
            s.terminal_settings.password_prompt_assist = password_assist;
            s.terminal_settings.keyword_highlight_enabled = kw_enabled;
            s.terminal_settings.keyword_highlight_rules = kw_rules;

            // Shortcuts
            s.disable_terminal_font_zoom = disable_zoom;
            s.shell_only_tab_number_shortcuts = shell_only_nums;
            s.show_tab_number_badges = show_tab_badges;
            for (id,binding) in &s.custom_key_bindings {
                if !binding.extra.is_empty() {
                    custom_key_bindings.entry(id.clone()).or_default().extra.clone_from(&binding.extra);
                }
            }
            s.custom_key_bindings = custom_key_bindings;
            s.extras
                .insert("hotkeyScheme".to_string(), Value::String(hotkey_scheme_id));

            // SFTP
            s.sftp_double_click_behavior = sftp_double_click;
            s.sftp_default_view_mode = sftp_view_mode;
            s.sftp_tree_double_click_behavior = sftp_tree_dc;
            s.sftp_show_hidden_files = sftp_show_hidden;
            s.sftp_auto_sync = sftp_auto_sync;
            s.sftp_use_compressed_upload = sftp_compressed_upload;
            s.sftp_use_packed_download = sftp_packed_download;
            s.sftp_skip_unchanged = sftp_skip_unchanged;
            s.sftp_auto_open_sidebar = sftp_auto_open_sidebar;
            s.sftp_follow_terminal_cwd = sftp_follow_cwd;
            s.extras.insert("sftpExtras".to_string(), sftp_extras);
            s.extras
                .insert("externalEditor".to_string(), external_editor);
            s.extras.insert(
                "fileAssociations".to_string(),
                Value::Array(file_associations),
            );

            // AI
            // Only the provider editor saves the full records.
            s.ai.global_permission_mode = ai_permission_mode;
            s.ai.tool_integration_mode = ai_tool_mode;
            s.ai.command_timeout = ai_timeout;
            s.ai.max_iterations = ai_max_iter;
            s.ai.show_terminal_selection_action = ai_sel_action;
            s.ai.extras
                .insert("toolOutputMaxChars".to_string(), json!(ai_output_cap));
            s.ai.extras
                .insert("autoLlmTitle".to_string(), Value::Bool(ai_auto_title));
            s.ai.extras
                .insert("defaultAgentId".to_string(), Value::String(ai_default_agent));
            s.ai.extras
                .insert("externalAgents".to_string(), Value::Array(external_agents));
            s.ai.extras
                .insert("mcpServers".to_string(), Value::Array(mcp_servers));

            // System, Plugins, Sync, Appearance extras
            s.extras.insert("networkProxy".to_string(), proxy_cfg);
            s.extras.insert(
                "appLockTimeoutMinutes".to_string(),
                json!(lock_timeout_minutes),
            );
            s.extras
                .insert("appLockTimeout".to_string(), Value::String(lock_timeout));
            s.extras.insert(
                "systemUnlockEnabled".to_string(),
                Value::Bool(system_unlock_enabled),
            );
            s.extras.insert(
                "systemUnlockAutoPromptEnabled".to_string(),
                Value::Bool(system_unlock_auto_prompt_enabled),
            );
            for (name,controls) in [
                ("systemPrefs",system_extras),("pluginPrefs",plugin_extras),
                ("appearancePrefs",appearance_extras)
            ] {
                let entry=s.extras.entry(name.to_owned()).or_insert(Value::Null);
                if let (Some(stored),Some(known))=(entry.as_object_mut(),controls.as_object()) {
                    stored.extend(known.clone());
                } else { *entry=controls; }
            }
            if let Some(memory_map) = sync_extras.as_object() {
                let stored_map = s.extras.get("syncPrefs").and_then(Value::as_object);
                let merged = merge_sync_prefs_for_persist(
                    stored_map,
                    memory_map,
                    &sync_prefs_dirty_keys,
                );
                s.extras.insert("syncPrefs".to_owned(), Value::Object(merged));
            }
        }) {
            self.state.sync_prefs_dirty_keys.extend(sync_prefs_dirty_keys);
            crate::chrome::overlays::toast_error(error.to_string(),None);
            return;
        }
        apply_ssh_idle_ttl(sr.settings(), cx);
    }

    pub(crate) fn refresh_temp_dir_metrics(&mut self) {
        let default_path = netcatty_transport::local_pty::default_netcatty_temp_dir();
        let current = netcatty_transport::local_pty::netcatty_temp_dir();
        self.state.temp_dir_is_custom =
            netcatty_transport::local_pty::custom_temp_dir().is_some() || current != default_path;
        self.state.temp_dir_path = current;
        view_init::request_temp_dir_metrics_refresh(self.input_owner);
    }

    pub(crate) fn choose_custom_temp_dir(&mut self, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::chrome::i18n::Messages::current(cx).text("settings.system.tempDirChoose").into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = match prompt.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(err)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.state.temp_dir_notice = Some(err.to_string());
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let Some(path) = chosen else { return };
            let _ = this.update(cx, |view, cx| {
                match set_custom_temp_dir(&path) {
                    Ok(_) => view.temp_folder_changed(cx),
                    Err(err) => {
                        view.state.temp_dir_notice = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn temp_folder_changed(&mut self, cx: &mut App) {
        self.refresh_temp_dir_metrics();
        self.state.temp_dir_notice = None;
        self.state.temp_path_error = None;
        // Re-seed from the managed folder only on successful selection or reset.
        UiInputRegistry::remove_inputs(self.input_owner, ["settings.system.tempDirManual".into()], cx);
    }

    pub(crate) fn reset_custom_temp_dir_now(&mut self, cx: &mut App) {
        match reset_custom_temp_dir() {
            Ok(_) => self.temp_folder_changed(cx),
            Err(err) => {
                self.state.temp_dir_notice = Some(err.to_string());
            }
        }
    }

    pub(crate) fn clear_temp_dir_now(&mut self, cx: &App) {
        match clear_dir_contents_detailed(&self.state.temp_dir_path) {
            Ok(result) => {
                if result.failed_count == 0 {
                    self.state.temp_dir_size_bytes = 0;
                    self.state.temp_dir_file_count = 0;
                }
                self.refresh_temp_dir_metrics();
                self.state.temp_dir_notice = Some(crate::chrome::i18n::Messages::current(cx).format(
                    "settings.system.clearResult",
                    &[("deleted", &result.deleted_count.to_string()), ("failed", &result.failed_count.to_string())],
                ));
            }
            Err(e) => {
                self.state.temp_dir_notice = Some(e.to_string());
            }
        }
    }

    pub(crate) fn spawn_sync_test_connection(
        &mut self,
        provider_idx: usize,
        config: SyncProviderConfig,
        credentials: SyncProviderCredentials,
        cx: &mut Context<Self>,
    ) {
        use crate::runtime::cloud_connections::{self, Connection};
        let Some(target) = self.state.sync_providers.get(provider_idx).map(|p| p.id.clone()) else { return };
        let previous = self.settings_runtime.as_ref()
            .and_then(|settings| cloud_connections::list(settings).remove(&target));
        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = true;
            p.last_error = None;
        }
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.test").into();
        self.publish_sync_overview(cx);
        cx.notify();

        let test_task = SyncRuntime::spawn_test_connection(cx, config);
        let ui_task = cx.spawn(async move |this, cx| {
            let result = test_task.await;
            let _ = this.update(cx, |view, cx| {
                let mut saved = false;
                let labels = crate::chrome::i18n::Messages::current(cx);
                if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                    if p.id != target { return; }
                    p.busy = false;
                    match result {
                        Ok(Ok(info)) => {
                            let label = info
                                .account_name
                                .unwrap_or_else(|| format!("{:?}", info.provider));
                            let connection = Connection {
                                name: p.name.clone(),
                                account: Some(label.clone()),
                                ..Default::default()
                            };
                            saved = match (view.settings_runtime.as_mut(), view.vault_runtime.as_ref()) {
                                (Some(settings), Some(vault)) => cloud_connections::save_connection(
                                    settings, vault, &target, &credentials, connection,
                                    previous.as_ref().map(|c| c.credential_slot.as_str()),
                                ).is_ok(),
                                _ => false,
                            };
                            if saved {
                                p.creds = credentials;
                                p.connected = true;
                                p.account = Some(label.clone());
                                p.last_error = None;
                                view.state.sync_last_status =
                                    format!("{} · {} ({label})", labels.text("sync.connected"), p.name);
                            } else {
                                let error = labels.text("cloudSync.provider.saveFailed");
                                p.last_error = Some(error.into());
                                view.state.sync_last_status = error.into();
                            }
                        }
                        Ok(Err(err)) => {
                            p.last_error = Some(err.to_string());
                            view.state.sync_last_status =
                                crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                        Err(join_err) => {
                            p.last_error = Some(join_err.to_string());
                            view.state.sync_last_status =
                                crate::chrome::settings::sync_feedback::failure(&join_err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                    }
                }
                if saved {
                    view.close_provider_dialog(cx);
                    if let Some(key) = match target.as_str() {
                        "webdav" => Some("cloudSync.connect.webdav.success"),
                        "s3" => Some("cloudSync.connect.s3.success"),
                        _ => None,
                    } {
                        crate::chrome::overlays::toast_success(labels.text(key), None);
                    }
                }
                view.publish_sync_overview(cx);
                cx.notify();
            });
        });
        self.bg_tasks.push(ui_task);
    }

    pub(crate) fn spawn_sync_push(
        &mut self,
        provider_idx: usize,
        config: SyncProviderConfig,
        cx: &mut Context<Self>,
    ) {
        self.spawn_sync_push_with_force(provider_idx, config, false, cx);
    }

    pub(crate) fn spawn_sync_push_with_force(
        &mut self,
        provider_idx: usize,
        config: SyncProviderConfig,
        force_push: bool,
        cx: &mut Context<Self>,
    ) {
        if self.migration.initialized {self.single_replica_sync(provider_idx,config,netcatty_domain::sync::CloudSyncStrategy::PreferLocal,cx);return;}
        let Ok(generation) = self.sync_runtime.try_lock().map(|rt| rt.security_generation()) else { return };
        let Some((master_key, password)) = self.sync_credentials() else {
            self.state.sync_last_status =
                crate::chrome::i18n::Messages::current(cx).text("cloudSync.unlock.empty").into();
            if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                p.last_error = Some("Master Key is locked".to_string());
            }
            cx.notify();
            return;
        };

        let local_payload = match self.vault_runtime.as_ref().map(|v| v.cloud_payload()).transpose() {
            Ok(payload) => payload.unwrap_or_default(),
            Err(error) => {
                self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error.to_string(), crate::chrome::i18n::Messages::current(cx));
                if let Some(p) = self.state.sync_providers.get_mut(provider_idx) { p.last_error = Some(error.to_string()); }
                cx.notify();
                return;
            }
        };

        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = true;
            p.last_error = None;
        }
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.push").into();
        self.publish_sync_overview(cx);
        cx.notify();

        let credentials = self.state.sync_providers[provider_idx].creds.clone();
        let reviewed = self.state.sync_push_review.clone();
        let include_chats=self.state.sync_chat_history;
        let sync_rt = self.sync_runtime.clone();
        let bg_task = TokioRuntime::spawn(cx, async move {
            let provider = SyncRuntime::build_provider(&config)?;
            let mut rt = sync_rt.lock_owned().await;
            rt.assert_security_generation(generation)?;
            rt.require_unpaused_sync()?;
            rt.include_chat_history=include_chats;
            rt.finish_remote_key_update(provider.as_ref()).await?;
            let (_, remote, condition) = rt.pull_for_review(provider.as_ref(), &credentials, &local_payload, &password).await?;
            if force_push && (reviewed.is_none() || reviewed != rt.review_snapshot) {
                return Err(netcatty_domain::DomainError::SyncBlocked(
                    "Snapshot changed. Push again to review it.".into(),
                ));
            }
            rt.clear_blocked_finding();
            let push_res = rt
                .push_payload(provider, &local_payload, &master_key, remote.as_ref(), condition.as_ref(), force_push)
                .await;
            let blocked = rt.state().last_blocked_finding.clone();
            let versions = (
                rt.state().local_version,
                rt.state().local_updated_at_ms,
                rt.state().remote_version,
                rt.state().remote_updated_at_ms,
            );
            Ok::<_, netcatty_domain::DomainError>(((push_res, blocked, versions, rt.review_snapshot.clone()), rt))
        });

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |view, cx| {
                let mut guard = None;
                let result = result.map(|answer| answer.map(|(outcome, rt)| {
                    guard = Some(rt);
                    outcome
                }));
                let mut succeeded = false;
                let mut synced_version=None;
                if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                    p.busy = false;
                    match result {
                        Ok(Ok((Ok(push_res), blocked, (lv, lt, rv, rt_ms), _))) => {
                            succeeded = true;
                            synced_version=Some(push_res.version);
                            view.state.sync_local_version = lv;
                            view.state.sync_local_updated_at_ms = lt;
                            view.state.sync_remote_version = rv;
                            view.state.sync_remote_updated_at_ms = rt_ms;
                            if view.state.sync_blocked_provider_idx == Some(provider_idx) {
                                view.state.sync_blocked_finding = blocked;
                                view.state.sync_push_review = None;
                                view.state.sync_blocked_provider_idx = None;
                                view.state.sync_manual_review = None;
                            }
                            p.connected = true;
                            p.last_error = None;
                            if let Some(ref rid) = push_res.resource_id {
                                if p.id == "github" && p.creds.github_gist_id.is_empty() {
                                    p.creds.github_gist_id = rid.clone();
                                } else if p.id == "google" && p.creds.google_file_id.is_empty() {
                                    p.creds.google_file_id = rid.clone();
                                }
                            }
                            let labels = crate::chrome::i18n::Messages::current(cx);
                            let name = super::sync_feedback::name(&p.id, &p.name, labels);
                            let mut status = labels.format(
                                if push_res.pushed { "cloudSync.task.pushed" } else { "cloudSync.task.current" },
                                &[("version", &push_res.version.to_string()), ("name", &name)],
                            );
                            if push_res.pushed {
                                status.push_str(&format!(" · SHA-256 {}…", push_res.content_hash.chars().take(10).collect::<String>()));
                            }
                            view.state.sync_last_status = status;
                        }
                        Ok(Ok((Err(netcatty_domain::DomainError::SyncBlocked(reason)), _, _, _)))
                            if reason == SyncRuntime::WEBDAV_TARGET_APPEARED =>
                        {
                            let message = crate::chrome::i18n::Messages::current(cx)
                                .text("cloudSync.webdav.targetAppeared");
                            p.last_error = Some(message.into());
                            view.state.sync_last_status = message.into();
                        }
                        Ok(Ok((Err(err), blocked, _, snapshot))) => {
                            if let Some(finding) = blocked {
                                view.state.sync_manual_review = None;
                                view.state.sync_push_review = snapshot;
                                view.state.sync_blocked_finding = Some(finding);
                                view.state.sync_blocked_provider_idx = Some(provider_idx);
                            }
                            p.last_error = Some(err.to_string());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                        Ok(Err(netcatty_domain::DomainError::DecryptionFailed)) => {
                            let message = crate::chrome::i18n::Messages::current(cx)
                                .text("cloudSync.conflict.decryptFailed");
                            p.last_error = Some(message.into());
                            view.state.sync_last_status = message.into();
                        }
                        Ok(Err(err)) => {
                            p.last_error = Some(err.to_string());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                        Err(join_err) => {
                            p.last_error = Some(join_err.to_string());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&join_err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                    }
                }
                if succeeded {view.remember_provider(provider_idx,synced_version);}
                drop(guard);
                view.publish_sync_overview(cx);
                cx.notify();
            });
        });
        self.bg_tasks.push(ui_task);
    }

    pub(crate) fn spawn_sync_pull(
        &mut self,
        provider_idx: usize,
        config: SyncProviderConfig,
        cx: &mut Context<Self>,
    ) {
        if self.migration.initialized {self.single_replica_sync(provider_idx,config,netcatty_domain::sync::CloudSyncStrategy::PreferCloud,cx);return;}
        let Ok(generation) = self.sync_runtime.try_lock().map(|rt| rt.security_generation()) else { return };
        let Some((master_key, master_password)) = self.sync_credentials() else {
            self.state.sync_last_status =
                crate::chrome::i18n::Messages::current(cx).text("cloudSync.unlock.empty").into();
            if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
                p.last_error = Some("Master Key is locked".to_string());
            }
            cx.notify();
            return;
        };

        let local_payload = match self.vault_runtime.as_ref().map(|v| v.cloud_payload()).transpose() {
            Ok(payload) => payload.unwrap_or_default(),
            Err(error) => {
                self.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error.to_string(), crate::chrome::i18n::Messages::current(cx));
                if let Some(p) = self.state.sync_providers.get_mut(provider_idx) { p.last_error = Some(error.to_string()); }
                cx.notify();
                return;
            }
        };

        if let Some(p) = self.state.sync_providers.get_mut(provider_idx) {
            p.busy = true;
            p.last_error = None;
        }
        self.state.sync_last_status = crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.pull").into();
        self.publish_sync_overview(cx);
        cx.notify();

        let include_chats=self.state.sync_chat_history;
        let sync_rt = self.sync_runtime.clone();
        let bg_task = TokioRuntime::spawn(cx, async move {
            let provider = SyncRuntime::build_provider(&config)?;
            let mut rt = sync_rt.lock_owned().await;
            rt.assert_security_generation(generation)?;
            rt.require_unpaused_sync()?;
            rt.include_chat_history=include_chats;
            rt.pull_and_merge(provider, &local_payload, &master_password, &master_key)
                .await.map(|result| result.map(|pull| (pull, rt, local_payload)))
        });

        let ui_task = cx.spawn(async move |this, cx| {
            let result = bg_task.await;
            let _ = this.update(cx, |view, cx| {
                let mut succeeded=matches!(&result,Ok(Ok(_)));
                let mut synced_version=None;
                let mut merged_to_apply = None;
                if let Some(p) = view.state.sync_providers.get_mut(provider_idx) {
                    p.busy = false;
                    match result {
                        Ok(Ok(Some((pull_res, rt, before)))) => {
                            synced_version=Some(pull_res.remote_version);
                            p.connected = true;
                            p.last_error = None;
                            let ver = pull_res.remote_version;
                            let host_count = pull_res.merged_payload.hosts.len();
                            merged_to_apply = Some((pull_res.merged_payload, pull_res.pending_download, rt, before));
                            let labels = crate::chrome::i18n::Messages::current(cx);
                            let name = super::sync_feedback::name(&p.id, &p.name, labels);
                            view.state.sync_last_status = format!("{} · {} {host_count}",
                                labels.format("cloudSync.task.pulled", &[("name",&name),("version",&ver.to_string())]),
                                labels.text("cloudSync.revisionHistory.hosts"));
                        }
                        Ok(Ok(None)) => {
                            p.last_error = None;
                            view.state.sync_last_status =
                                crate::chrome::i18n::Messages::current(cx).format("cloudSync.task.empty", &[("name",&p.name)]);
                            // The provider card and sync status are on separate tabs.
                            crate::chrome::overlays::toast_info(view.state.sync_last_status.clone(), None);
                        }
                        Ok(Err(err)) => {
                            p.last_error = Some(err.to_string());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                        Err(join_err) => {
                            p.last_error = Some(join_err.to_string());
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&join_err.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                    }
                }
                if let (Some((payload, download, mut rt, before)), Some(vr)) = (merged_to_apply, view.vault_runtime.as_mut()) {
                    if let Err(err) = vr.apply_manual_merge(&before, payload, include_chats) {
                        succeeded=false;
                        if let Some(p)=view.state.sync_providers.get_mut(provider_idx){p.last_error=Some(err.to_string());}
                        view.state.sync_last_status =
                            crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.applyFailed").into();
                    } else {
                        if let Some(download) = download {
                            rt.record_applied_download(download);
                        }
                        if let Err(error) = rt.finish_download() {
                            succeeded = false;
                            view.state.sync_last_status = crate::chrome::settings::sync_feedback::failure(&error.to_string(), crate::chrome::i18n::Messages::current(cx));
                        }
                        cx.set_global(sync_overview::VaultSyncApplied(vr.root_dir().into()));
                    }
                }
                if succeeded {view.remember_provider(provider_idx,synced_version);}
                view.publish_sync_overview(cx);
                cx.notify();
            });
        });
        self.bg_tasks.push(ui_task);
    }

    /// Sync live-edited text fields (Network Proxy URL/Bypass) from
    /// `UiInputRegistry` and persist automatically when changed, matching official
    /// `DebouncedTextarea` / live-input behavior (`settings-982`, `settings-264`).
    pub(super) fn sync_live_inputs_and_persist(&mut self, cx: &App) {
        let mut dirty = tab_sftp::editor_inputs::sync(self, cx);
        if self.state.network_proxy_mode == "Custom proxy" {
            if UiInputRegistry::contains(self.input_owner, "settings.system.proxy.url", cx) {
                let raw_url = UiInputRegistry::value(self.input_owner, "settings.system.proxy.url", cx);
                let sanitized = sanitize_proxy_url(&raw_url);
                if sanitized != self.state.network_proxy_url {
                    self.state.network_proxy_url = sanitized;
                    dirty = true;
                }
            }
            if UiInputRegistry::contains(self.input_owner, "settings.system.proxy.bypass", cx) {
                let bypass = UiInputRegistry::value(self.input_owner, "settings.system.proxy.bypass", cx)
                    .trim()
                    .to_string();
                if bypass != self.state.network_proxy_bypass {
                    self.state.network_proxy_bypass = bypass;
                    dirty = true;
                }
            }
        }
        if UiInputRegistry::contains(self.input_owner, "settings.terminal.local_start_dir", cx) {
            let val = UiInputRegistry::value(self.input_owner, "settings.terminal.local_start_dir", cx);
            if val != self.state.terminal_local_start_dir {
                self.state.terminal_local_start_dir = val;
                dirty = true;
            }
        }
        if UiInputRegistry::contains(self.input_owner, "settings.terminal.x11_display", cx) {
            let val = UiInputRegistry::value(self.input_owner, "settings.terminal.x11_display", cx);
            if val != self.state.terminal_x11_display {
                self.state.terminal_x11_display = val;
                dirty = true;
            }
        }
        if dirty {
            self.persist_settings(cx);
        }
    }

}
