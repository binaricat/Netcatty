use super::*;

impl Default for SettingsState {
    fn default() -> Self {
        let default_temp_dir = netcatty_transport::local_pty::default_netcatty_temp_dir();
        let temp_dir_path = netcatty_transport::local_pty::netcatty_temp_dir();
        let temp_dir_is_custom = netcatty_transport::local_pty::custom_temp_dir().is_some()
            || temp_dir_path != default_temp_dir;
        Self {
            update_status: None,
            update_download: netcatty_domain::release_check::UpdateDownload::default(),
            update_asset: None,
            update_manual_install: None,
            update_package: None,

            plugins_view: PluginsSubView::Landing,
            plugins_log_config_open: false,
            plugin_import_status: None,
            plugin_debug_logs: false,
            plugin_log_level: "Info",
            plugin_sources: Vec::new(),
            plugin_source_index: 0,
            plugin_source_consent: false,
            plugin_permission_modes: std::collections::BTreeMap::new(),
            plugin_catalog_selected: None,
            plugin_catalog_scroll: 0.0,
            plugin_catalog_saved_scroll: 0.0,
            github_install_open: false,
            github_install_input: String::new(),
            github_install_error: None,
            github_install_accepted: false,
            github_download_percent: None,
            github_download_epoch: 0,
            plugin_market: Default::default(),
            cli_codex: netcatty_domain::cli_runtime::CodexCard {
                found: false,
                resolving: false,
                login: netcatty_domain::cli_runtime::CodexLogin::Idle,
                login_url: None,
                integration: netcatty_domain::cli_runtime::CodexIntegration::NotLoggedIn,
                connected: false,
                pending_custom_path: false,
                loading: false,
                runtime: netcatty_domain::cli_runtime::CodexRuntime::Sdk,
                app_server_checking: false,
                app_server_available: false,
            },
            claude_env: std::collections::BTreeMap::new(),
            cursor_auth_mode: netcatty_domain::cli_runtime::CursorAuthMode::CliLogin,
            cursor_api_key: String::new(),
            grok_runtime: "acp".into(),
            opencode_version: String::new(),
            codebuddy_internet: String::new(),
            codebuddy_env: String::new(),
            plugins: Vec::new(),

            custom_accent_error: None,
            interface_font_family: "Mona Sans".into(),
            custom_css: String::new(),
            app_icon_variant: "original",
            show_recent_hosts: true,
            select_before_connect: false,
            show_only_ungrouped_root: false,
            show_sftp_tab: true,
            show_host_tree_sidebar: true,
            remove_top_tabs_drag_area: false,
            auto_import_known_hosts: true,
            notes_font: None,
            notes_font_size: 14,
            notes_code_font_size: 13,

            follow_app_terminal_theme: true,
            terminal_theme_id: "netcatty-dark".to_string(),
            terminal_theme_filter: TerminalThemeFilter::All,
            custom_theme_editor: None,
            theme_import_error: None,
            terminal_theme_picker_open: false,
            terminal_font: "auto".to_string(),
            terminal_cjk_font: String::new(),
            terminal_font_size: 14,
            terminal_font_weight: "400 - Normal",
            terminal_font_weight_bold: "700 - Bold",
            terminal_font_smoothing: true,
            terminal_font_ligatures: true,
            terminal_line_padding: 0,
            terminal_minimum_contrast:1,
            terminal_emulation: "xterm-256color",
            terminal_cursor_style: "block",
            terminal_cursor_blink: true,
            terminal_cursor_width:2,
            terminal_highlight_cursor_line:false,
            terminal_copy_on_select: false,
            terminal_normalize_copy: true,
            terminal_preserve_selection: false,
            terminal_upload_clipboard_image: false,
            terminal_bracketed_paste: true,
            terminal_confirm_paste: false,
            terminal_minimum_paste_lines: 2,
            terminal_scroll_paste: true,
            terminal_word_separators: netcatty_domain::models::TerminalSettings::default().word_separators,
            terminal_right_click_behavior: "context-menu",
            tab_double_click_behavior: "duplicate".into(),
            dynamic_tab_title: "agent",
            osc_notifications: "always".into(),
            terminal_middle_click_behavior: "paste",
            terminal_long_press_menu: false,
            terminal_fullscreen_menu: false,
            terminal_scrollback: 3000,
            terminal_bell: "Off",
            terminal_alt_is_meta: false,
            shift_enter_enabled:true,
            shift_enter_text:r"\e\r".into(),
            shift_enter_force:false,
            terminal_option_arrow:false,
            terminal_kitty:false,
            has_panel_preset: false,
            terminal_side_panel_auto_open: false,
            terminal_side_panel_tab: "scripts",
            local_shell_side_panel_auto_open: false,
            local_shell_side_panel_tab: "scripts",
            terminal_local_shell: String::new(),
            terminal_local_shell_args: String::new(),
            terminal_local_start_dir: String::new(),
            terminal_link_modifier: "none",
            terminal_verify_host_keys: true,
            terminal_temp_allow_legacy_algorithms: false,
            terminal_temp_network_device_mode: false,
            terminal_x11_display: String::new(),
            default_proxy_profile_id: None,
            terminal_auto_reconnect: true,
            terminal_auto_reconnect_interval: 5,
            // Regression guard (#15 #11): default false so disconnected panes stay visible
            force_prompt_new_line: false,
            terminal_auto_close_on_exit: false,
            disconnected_notice_mode: "terminal",
            terminal_bold_as_bright: true,
            terminal_scroll_on_input: true,
            terminal_scroll_on_output: false,
            terminal_scroll_on_key_press: false,
            terminal_smooth_scrolling: false,
            terminal_clear_wipes_scrollback: true,
            terminal_osc52_clipboard: "write-only",
            terminal_show_line_timestamps: false,
            terminal_show_host_info_bar: true,
            terminal_host_info_bar_title_mode: "address",
            terminal_server_stats_refresh_interval: 5,
            hibernate_hidden_tabs: false,
            hibernate_hidden_tabs_delay_sec: 5,
            hibernate_keep_renderer_count: 2,
            hibernate_skip_alt_screen: true,
            terminal_panel: Default::default(),
            terminal_server_stats: true,
            terminal_renderer_type: "auto",
            terminal_inline_images: Default::default(),
            terminal_workspace_focus_style: "dim",
            terminal_autocomplete: true,
            completion_ghost:false,
            completion_popup:true,
            completion_host_only:true,
            completion_snippets:true,
            terminal_password_assist: "hint".into(),
            terminal_keyword_highlight_enabled: true,
            terminal_keyword_rules: official_default_keyword_highlight_rules(),
            keyword_editor: None,

            hotkey_scheme: if cfg!(target_os = "macos") {
                HotkeyScheme::Mac
            } else {
                HotkeyScheme::Pc
            },
            disable_terminal_font_zoom: false,
            shell_only_tab_numbers: false,
            show_tab_number_badges: true,
            disabled_shortcut_ids_mac: HashSet::new(),
            disabled_shortcut_ids_pc: HashSet::new(),
            custom_shortcuts_mac: HashMap::new(),
            custom_shortcuts_pc: HashMap::new(),
            recording_shortcut: None,
            pending_modifier_binding: None,

            // Official defaults (`settingsStateDefaults.ts:127-133`, `transferConcurrency.ts`)
            sftp_double_click: "Open file",
            sftp_default_view: "List View",
            sftp_tree_folder_double_click: "Enter directory",
            sftp_show_hidden: false,
            sftp_auto_sync: false,
            sftp_compressed_upload: true,
            sftp_download_dir: String::new(),
            selecting_download_dir: false,
            sftp_packed_download: true,
            sftp_follow_cwd: false,
            sftp_auto_open_sidebar: false,
            sftp_transfer_concurrency: 6,
            sftp_skip_unchanged: true,
            sftp_idle_ttl: "5 minutes",
            sftp_default_opener: "Ask every time",
            sftp_default_app_path: None,
            sftp_external_editor: ExternalEditorConfig::default(),
            sftp_associations: Vec::new(),
            sftp_assoc_error: None,
            sftp_assoc_adding: false,
            sftp_assoc_picking: false,

            // Official AI defaults (`useAISettingsState.ts`, `infrastructure/ai/types.ts`)
            ai_sub_tab: AiSubTab::Providers,
            ai_providers: Vec::new(),
            ai_editing_provider_id: None,
            ai_provider_editor_open: false,
            ai_provider_editor_type: "OpenAI Compatible",
            ai_provider_editor_error: None,
            ai_external_agents: default_external_agents(),
            ai_agent_probe_generation: 0,
            ai_privacy: netcatty_domain::ai_privacy::AiPrivacyConfig::default(),
            ai_privacy_open: false,
            ai_privacy_draft_enabled: false,
            ai_privacy_draft_private_ips: false,
            ai_privacy_draft_cidrs: String::new(),
            ai_privacy_draft_patterns: String::new(),
            ai_privacy_base: netcatty_domain::ai_privacy::AiPrivacyConfig::default(),
            ai_privacy_snapshot: None,
            ai_privacy_conflict: false,
            ai_privacy_applying: false,
            ai_privacy_stamp: None,
            ai_privacy_error: None,
            ai_privacy_draft_error: None,
            ai_privacy_applied: false,
            ai_grants: Vec::new(),
            ai_grant_base: Vec::new(),
            ai_grant_error: None,
            ai_grant_stamp: None,
            ai_default_agent: "catty".into(),
            ai_permission_mode: crate::chrome::side_panel::state::AiPermissionMode::Confirm,
            ai_tool_integration_mode: "MCP + Built-in Tools",
            ai_terminal_selection_action: true,
            ai_auto_llm_title: true,
            ai_mcp_servers: Vec::new(),
            mcp_dialog: None,
            ai_mcp_servers_expanded: false,
            ai_mcp_editor_open: false,
            ai_mcp_editing_id: None,
            ai_mcp_editor_transport: McpServerTransport::Stdio,
            ai_mcp_editor_error: None,

            ai_command_timeout_sec: DEFAULT_AI_COMMAND_TIMEOUT_SEC,
            ai_response_idle_sec: 120,
            ai_max_iterations: DEFAULT_AI_MAX_ITERATIONS,
            ai_tool_output_max_chars: DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS,
            ai_command_blocklist: official_default_command_blocklist(),

            sync_sub_tab: SyncSubTab::Providers,
            sync_master_key_unlocked: false,
            sync_master_key_configured: false,
            sync_master_key_busy: false,
            sync_setup_open: false,
            sync_backup_history_open: false,
            sync_backup_retention_open: false,
            sync_master_key_ack: false,
            sync_master_key_show: false,
            sync_rotation: None,
            sync_unlock_dialog: None,
            sync_unlock_prompted: false,
            sync_master_key_error: None,
            sync_auto_enabled: false,
            sync_strategy: netcatty_domain::sync::CloudSyncStrategy::SmartMerge,
            sync_convergent_enabled: false,
            sync_chat_history:false,
            sync_chat_loading:false,
            sync_prefs_dirty_keys: std::collections::BTreeSet::new(),
            sync_local_version: 0,
            sync_local_updated_at_ms: None,
            sync_remote_version: 0,
            sync_remote_updated_at_ms: None,
            sync_webdav_key_pending: false,
            sync_history: Vec::new(),
            sync_blocked_finding: None,
            sync_blocked_provider_idx: None,
            sync_push_review: None,
            sync_force_push_confirm_open: false,
            sync_active_conflict: None,
            sync_manual_review: None,
            sync_github_device_flow: None,
            sync_browser_oauth: None,
            sync_oauth_attempt_seq: 0,
            storage_draft: Default::default(),
            sync_providers: vec![
                CloudProviderState {
                    host: Default::default(), plugin: None, missing_slot: None,
                    id: "github".into(),
                    name: "GitHub Gist".into(),
                    subtitle: "Sync encrypted vault snapshot to a private GitHub Gist".into(),
                    connected: false,
                    account: None,
                    last_error: None,
                    busy: false,
                    expanded: false,
                    creds: SyncProviderCredentials {
                        github_filename: "netcatty-vault.json".to_string(),
                        ..SyncProviderCredentials::default()
                    },
                },
                CloudProviderState {
                    host: Default::default(), plugin: None, missing_slot: None,
                    id: "google".into(),
                    name: "Google Drive".into(),
                    subtitle: "Store end-to-end encrypted vault data in appDataFolder".into(),
                    connected: false,
                    account: None,
                    last_error: None,
                    busy: false,
                    expanded: false,
                    creds: SyncProviderCredentials {
                        google_folder_or_file: "netcatty-vault.json".to_string(),
                        ..SyncProviderCredentials::default()
                    },
                },
                CloudProviderState {
                    host: Default::default(), plugin: None, missing_slot: None,
                    id: "onedrive".into(),
                    name: "Microsoft OneDrive".into(),
                    subtitle: "Store encrypted sync snapshots in OneDrive App Folder".into(),
                    connected: false,
                    account: None,
                    last_error: None,
                    busy: false,
                    expanded: false,
                    creds: SyncProviderCredentials {
                        onedrive_folder_or_file: "netcatty-vault.json".to_string(),
                        ..SyncProviderCredentials::default()
                    },
                },
                CloudProviderState {
                    host: Default::default(), plugin: None, missing_slot: None,
                    id: "webdav".into(),
                    name: "WebDAV".into(),
                    subtitle: "Nextcloud, ownCloud, or self-hosted WebDAV endpoint".into(),
                    connected: false,
                    account: None,
                    last_error: None,
                    busy: false,
                    expanded: false,
                    creds: SyncProviderCredentials {
                        webdav_path: "/netcatty-vault.json".to_string(),
                        ..SyncProviderCredentials::default()
                    },
                },
                CloudProviderState {
                    host: Default::default(), plugin: None, missing_slot: None,
                    id: "s3".into(),
                    name: "S3 Compatible".into(),
                    subtitle: "Amazon S3, Cloudflare R2, MinIO, or custom S3 bucket".into(),
                    connected: false,
                    account: None,
                    last_error: None,
                    busy: false,
                    expanded: false,
                    creds: SyncProviderCredentials {
                        s3_force_path_style: true,
                        ..SyncProviderCredentials::default()
                    },
                },
            ],
            sync_backups: Vec::new(),
            backup_encryption_available: true,
            pending_restore: None,
            pending_clear_backups: false,
            sync_last_status: "Ready".to_string(),
            gist_history: None,

            // Official System defaults (`domain/httpNetworkProxy.ts`, `settingsStateDefaults.ts`)
            auto_update_enabled: true,
            auto_launch_enabled: false,
            auto_launch_supported: false,
            network_proxy_mode: "Use system proxy",
            network_proxy_url: String::new(),
            network_proxy_bypass: DEFAULT_HTTP_NETWORK_PROXY_BYPASS.to_string(),
            app_lock_enabled: false,
            app_lock_timeout_minutes: 15,
            system_unlock_enabled: false,
            system_unlock_auto_prompt_enabled: false,
            system_unlock_supported: false,
            system_unlock_available: false,
            system_unlock_label: None,
            system_unlock_busy: false,
            system_unlock_error: None,
            app_lock_dialog_mode: None,
            app_lock_saving:false,
            app_lock_dialog_error: None,
            app_lock_status_notice: None,
            temp_dir_path,
            temp_dir_is_custom,
            temp_dir_size_bytes: 0,
            temp_dir_file_count: 0,
            temp_dir_notice: None,
            temp_path_error: None,
            restore_previous_session: true,
            restore_terminal_cwd: false,
            startup_landing: "vault",
            #[cfg(target_os = "linux")]
            ssh_handler_registered: false,
            ssh_deep_link_enabled: true,
            jms_deep_link_enabled: false,
            jms_rdp_launch_mode: "builtin",
            crash_logs: Vec::new(),
            expanded_crash_log: None,
            expanded_crash_entries: Vec::new(),
            crash_log_notice: None,
            ssh_debug_logs_enabled: false,
            ssh_debug_log_size: None,
            global_hotkey_enabled: true,
            global_hotkey: crate::shell::global_hotkey::DEFAULT_GLOBAL_HOTKEY.into(),
            global_hotkey_error: None,
            close_to_tray: true,
            show_tray_icon: true,
        }
    }
}

pub use search_catalog::{
    SETTINGS_SEARCH_CATALOG, SettingsPlatform, SettingsSearchEntry, SettingsSearchHit,
    filter_settings_search_catalog,
};

pub fn build_settings_window_options(
    window_background: WindowBackgroundAppearance,
    cx: &App,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(SETTINGS_WINDOW_WIDTH), px(SETTINGS_WINDOW_HEIGHT)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(SETTINGS_WINDOW_TITLE.into()),
            appears_transparent: true,
            traffic_light_position: macos_traffic_light_position(),
        }),
        window_background,
        window_decorations: Some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(
            px(SETTINGS_WINDOW_MIN_WIDTH),
            px(SETTINGS_WINDOW_MIN_HEIGHT),
        )),
        ..WindowOptions::default()
    }
}

pub(super) struct SettingsWindowEntry {
    pub(super) handle: AnyWindowHandle,
    pub(super) lock_owner: EntityId,
}

#[derive(Default)]
pub(super) struct SettingsWindows(HashMap<Option<PathBuf>, SettingsWindowEntry>);

impl Global for SettingsWindows {}

pub(crate) fn settings_window(profile: Option<&Path>, cx: &App) -> Option<AnyWindowHandle> {
    let profile = profile.map(Path::to_path_buf);
    cx.try_global::<SettingsWindows>()?.0.get(&profile).map(|entry| entry.handle)
}

pub(crate) fn close_settings_window(
    profile: Option<&Path>,
    owner: EntityId,
    primary: bool,
    cx: &mut App,
) {
    let profile = profile.map(Path::to_path_buf);
    let Some(entry) = cx.try_global::<SettingsWindows>().and_then(|windows| windows.0.get(&profile)) else {
        return;
    };
    if primary || entry.lock_owner == owner {
        let handle = entry.handle;
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Open Settings once per profile, or focus and raise the existing window.
pub(crate) fn open_or_focus_settings_window(
    profile: Option<&Path>,
    owner:Entity<crate::shell::NetcattyShell>, initial_lock:crate::shell::LockScreenSnapshot,
    appearance: Entity<AppearanceStore>,
    settings:Option<&SettingsRuntime>,
    vault:Option<&VaultRuntime>,
    cx: &mut App,
) -> Result<AnyWindowHandle> {
    if let Some(handle) = settings_window(profile, cx) {
        let activated = handle.update(cx, |_, window, _| {
            #[cfg(any(windows,target_os="linux"))]
            crate::shell::tray::set_window_visible(window, true);
            window.activate_window();
        });
        if activated.is_ok() {
            return Ok(handle);
        }
    }

    let settings_runtime=settings.map(|s|SettingsRuntime::open_in_dir(s.root_dir().to_owned())).transpose()?;
    let vault_runtime=vault.map(VaultRuntime::reopen).transpose()?;
    let window_background = appearance.read(cx).window_background_appearance();
    let options = build_settings_window_options(window_background, cx);
    let lock_owner = owner.entity_id();
    let (handle, _view) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| SettingsWindowView::new(owner,initial_lock,appearance,settings_runtime,vault_runtime,window,cx))
    })?;
    if !cx.has_global::<SettingsWindows>() {
        cx.set_global(SettingsWindows::default());
        cx.on_window_closed(|cx, id| {
            let before = cx.global::<SettingsWindows>().0.len();
            cx.global_mut::<SettingsWindows>().0.retain(|_, entry| entry.handle.window_id() != id);
            if cx.global::<SettingsWindows>().0.len() < before {
                crate::schedule_allocator_trim(cx);
            }
        }).detach();
    }
    cx.global_mut::<SettingsWindows>().0.insert(profile.map(Path::to_path_buf), SettingsWindowEntry { handle, lock_owner });
    Ok(handle)
}

pub(crate) fn update_panel_preset_status(handle: AnyWindowHandle, saved: bool, cx: &mut App) {
    let _ = handle.update(cx, |root, _, cx| {
        if let Ok(root) = root.downcast::<gpui_kit::base::Root>() {
            if let Ok(view) = root.read(cx).view().clone().downcast::<SettingsWindowView>() {
                view.update(cx, |settings, cx| {
                    settings.state.has_panel_preset = saved;
                    cx.notify();
                });
            }
        }
    });
}

pub(crate) fn show_settings_tab(handle:AnyWindowHandle,tab:SettingsTab,cx:&mut App){
    let _=handle.update(cx,|root,_,cx|{
        if let Ok(root)=root.downcast::<gpui_kit::base::Root>() {
            if let Ok(view)=root.read(cx).view().clone().downcast::<SettingsWindowView>() {
                view.update(cx,|settings,cx|settings.select_tab(tab,cx));
            }
        }
    });
}

/// Download a release/package artifact using workspace `reqwest` (zero external `curl`).
pub(super) async fn download_with_reqwest(
    url: String,
    dest: std::path::PathBuf,
    size: u64,
    sha256: Option<String>,
    require_ncpkg: bool,
    progress: std::sync::Arc<std::sync::atomic::AtomicU8>,
) -> Result<(), String> {
    netcatty_transport::plugin_host::download::download_package_file(
        url,
        dest,
        size,
        sha256,
        require_ncpkg,
        None,
        progress,
    )
    .await
    .map(|_| ())
}

