use super::{
    AppLockDialogMode, DEFAULT_AI_COMMAND_TIMEOUT_SEC, DEFAULT_AI_MAX_ITERATIONS,
    DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS, DEFAULT_HTTP_NETWORK_PROXY_BYPASS,
    SETTINGS_MAC_TRAFFIC_LIGHT_SPACER_HEIGHT, SETTINGS_SIDEBAR_WIDTH, SETTINGS_WINDOW_HEIGHT,
    SETTINGS_WINDOW_TITLE, SETTINGS_WINDOW_WIDTH, SUPPORTED_UI_LOCALES, SettingsState,
    SettingsTab, ShortcutRecorderState, SyncProviderCredentials, build_github_issue_url,
    build_sync_provider_config, format_bytes_human, format_modifier_only_tab_shortcut,
    format_recorded_keystroke, match_supported_locale, migrate_legacy_command_blocklist,
    normalize_extension, official_default_command_blocklist, official_legacy_command_blocklist,
    parse_hex_or_hsl_to_token, parse_models_csv,
    resolve_supported_locale, sanitize_proxy_url, settings_titlebar_mac_spacer_height,
    special_suffix_for_binding, toggle_select_popover_id, validate_app_lock_change,
};
use crate::runtime::sync_runtime::SyncProviderConfig;
use gpui_kit::{Keystroke, Modifiers};

#[test]
fn settings_macos_titlebar_spacer_matches_official() {
    assert_eq!(SETTINGS_MAC_TRAFFIC_LIGHT_SPACER_HEIGHT, 24.0);
    assert_eq!(settings_titlebar_mac_spacer_height(true, false), 24.0);
    assert_eq!(settings_titlebar_mac_spacer_height(true, true), 0.0);
    assert_eq!(settings_titlebar_mac_spacer_height(false, false), 0.0);
}

#[test]
fn settings_nav_order_matches_official() {
    let labels: Vec<&str> = SettingsTab::ALL.iter().map(|tab| tab.label()).collect();
    assert_eq!(
        labels,
        vec![
            "Application",
            "Plugins",
            "Appearance",
            "Terminal",
            "Shortcuts",
            "SFTP",
            "AI",
            "Sync & Cloud",
            "System",
        ]
    );
    assert_eq!(SETTINGS_WINDOW_WIDTH, 980.0);
    assert_eq!(SETTINGS_WINDOW_HEIGHT, 720.0);
    assert_eq!(SETTINGS_WINDOW_TITLE, "netcatty Settings");
    assert_eq!(SETTINGS_SIDEBAR_WIDTH, 224.0);
}

#[test]
fn ai_provider_hydration_keeps_the_configured_base_url() {
    let dir = std::env::temp_dir().join(format!(
        "netcatty-ai-provider-hydrate-{}",
        uuid::Uuid::new_v4()
    ));
    let mut settings =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    settings
        .update_settings(|s| {
            // Shape written by the Providers panel: `providerId` + `baseURL`.
            s.ai.providers = vec![serde_json::json!({
                "id": "deepseek",
                "providerId": "deepseek",
                "name": "DeepSeek",
                "baseURL": "https://api.deepseek.com",
                "defaultModel": "deepseek-chat",
                "enabled": true,
            })];
        })
        .unwrap();
    let reopened =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let mut hydrated = SettingsState::default();
    super::hydrate_state_from_runtime(&mut hydrated, &reopened);
    assert_eq!(hydrated.ai_providers.len(), 1);
    assert_eq!(hydrated.ai_providers[0].base_url, "https://api.deepseek.com");
    assert_eq!(hydrated.ai_providers[0].provider_type, "deepseek");

    // An unrelated settings change must not replace the complete provider record.
    settings.update_settings(|s| s.terminal_font_size = 18.).unwrap();
    let reopened =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let mut hydrated = SettingsState::default();
    super::hydrate_state_from_runtime(&mut hydrated, &reopened);
    assert_eq!(hydrated.ai_providers[0].base_url, "https://api.deepseek.com");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_defaults_have_zero_fixtures_and_match_official_spec() {
    let state = SettingsState::default();
    // Regression guard (#15 #11): auto_close_on_exit defaults to false
    assert!(!state.terminal_auto_close_on_exit);
    // Zero hardcoded fixtures
    assert!(state.plugins.is_empty());
    assert!(state.sftp_associations.is_empty());
    assert!(state.ai_providers.is_empty());
    assert!(state.ai_mcp_servers.is_empty());
    assert!(state.network_proxy_url.is_empty());
    assert_eq!(state.network_proxy_bypass, DEFAULT_HTTP_NETWORK_PROXY_BYPASS);
    assert!(state.sync_providers.iter().all(|p| !p.connected && p.account.is_none()));
    assert!(state.ai_external_agents.iter().all(|a| a.cli_args.is_empty()));
    // Official SFTP & AI & Terminal defaults (`settingsStateDefaults.ts`, `transferConcurrency.ts`, `infrastructure/ai/types.ts`)
    assert!(!state.sftp_auto_sync);
    assert!(state.sftp_compressed_upload);
    assert!(!state.sftp_follow_cwd);
    assert!(state.sftp_skip_unchanged);
    assert_eq!(state.sftp_transfer_concurrency, 6);
    assert_eq!(state.terminal_right_click_behavior, "context-menu");
    assert!(state.terminal_verify_host_keys);
    assert!(state.terminal_auto_reconnect);
    assert_eq!(state.terminal_renderer_type, "auto");
    assert_eq!(state.terminal_keyword_rules.len(), 7);
    assert_eq!(state.ai_command_timeout_sec, DEFAULT_AI_COMMAND_TIMEOUT_SEC);
    assert_eq!(state.ai_max_iterations, DEFAULT_AI_MAX_ITERATIONS);
    assert_eq!(state.ai_tool_output_max_chars, DEFAULT_AI_TOOL_OUTPUT_MAX_CHARS);
    assert_eq!(state.ai_command_blocklist.len(), 21);
    assert!(netcatty_terminal::themes::theme_by_id(&state.terminal_theme_id).is_some());
}

#[test]
fn select_popover_toggles_closed_on_second_click() {
    let mut open_id: Option<String> = None;
    assert!(toggle_select_popover_id(&mut open_id, "appearance-language"));
    assert_eq!(open_id.as_deref(), Some("appearance-language"));
    // Second click on same trigger toggles closed
    assert!(!toggle_select_popover_id(&mut open_id, "appearance-language"));
    assert_eq!(open_id, None);
    // Clicking another trigger switches cleanly
    assert!(toggle_select_popover_id(&mut open_id, "a"));
    assert!(toggle_select_popover_id(&mut open_id, "b"));
    assert_eq!(open_id.as_deref(), Some("b"));
}

#[test]
fn command_blocklist_migration_matches_official_test_suite() {
    // Port of `application/state/commandBlocklistSettings.test.ts`
    let legacy = official_legacy_command_blocklist();
    let full = official_default_command_blocklist();

    // 1. Untouched legacy defaults gain PowerShell group once
    assert_eq!(migrate_legacy_command_blocklist(&legacy), full);

    // 2. Customized legacy settings preserve removed defaults
    let customized = legacy[1..].to_vec();
    assert_eq!(migrate_legacy_command_blocklist(&customized), customized);
    assert_eq!(migrate_legacy_command_blocklist(&[]), Vec::<String>::new());

    // 3. Legacy settings keep user additions while gaining PowerShell defaults
    let mut with_custom = legacy.clone();
    with_custom.push("company-forbidden-command".to_string());
    let migrated = migrate_legacy_command_blocklist(&with_custom);
    assert!(migrated.contains(&"company-forbidden-command".to_string()));
    assert_eq!(migrated.len(), full.len() + 1);

    // 4. Already containing a PowerShell default is left unchanged
    let mut already = legacy.clone();
    already.push(full[legacy.len()].clone());
    assert_eq!(migrate_legacy_command_blocklist(&already), already);
}

#[test]
fn sanitize_proxy_url_strips_credentials_like_official_domain() {
    // Port of `domain/httpNetworkProxy.ts:sanitizeProxyUrl`
    assert_eq!(
        sanitize_proxy_url("http://alice:secret@127.0.0.1:7890"),
        "http://127.0.0.1:7890"
    );
    assert_eq!(
        sanitize_proxy_url("socks5://user:pass@proxy.corp:1080/path"),
        "socks5://proxy.corp:1080/path"
    );
    assert_eq!(
        sanitize_proxy_url("user:pass@127.0.0.1:8080"),
        "127.0.0.1:8080"
    );
    assert_eq!(
        sanitize_proxy_url("http://127.0.0.1:"),
        "http://127.0.0.1:"
    );
    assert_eq!(sanitize_proxy_url("   "), "");
}

#[test]
fn github_issue_url_matches_official_application_tab() {
    let dev_url = build_github_issue_url("0.0.0", "macos");
    assert!(dev_url.contains("template=bug_report.yml"));
    assert!(dev_url.contains("platform=macOS"));
    assert!(dev_url.contains("Built+from+source"));

    let rel_url = build_github_issue_url("1.4.0", "linux");
    assert!(rel_url.contains("version=1.4.0"));
    assert!(rel_url.contains("platform=Linux"));
    assert!(rel_url.contains("GitHub+Release"));
}

#[test]
fn shortcut_recorder_formats_chords_tab_modifiers_and_ignores_escape() {
    // Port of `SettingsShortcutsTab.test.tsx`
    let tab_alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    assert_eq!(
        format_modifier_only_tab_shortcut(&tab_alt, false).as_deref(),
        Some("Alt + [1...9]")
    );
    let tab_ctrl_alt = Modifiers {
        control: true,
        alt: true,
        ..Modifiers::default()
    };
    assert_eq!(
        format_modifier_only_tab_shortcut(&tab_ctrl_alt, false).as_deref(),
        Some("Ctrl + Alt + [1...9]")
    );

    let mac_chord = Keystroke {
        modifiers: Modifiers {
            platform: true,
            shift: true,
            ..Modifiers::default()
        },
        key: "k".to_string(),
        key_char: None,
    };
    assert_eq!(
        format_recorded_keystroke(&mac_chord, true).as_deref(),
        Some("⌘ + Shift + K")
    );
    let pc_arrow = Keystroke {
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        key: "right".to_string(),
        key_char: None,
    };
    assert_eq!(
        format_recorded_keystroke(&pc_arrow, false).as_deref(),
        Some("Alt + →")
    );
    let esc = Keystroke {
        modifiers: Modifiers::default(),
        key: "escape".to_string(),
        key_char: None,
    };
    assert_eq!(format_recorded_keystroke(&esc, true), None);
}

#[test]
fn hex_and_hsl_accent_parsing_handles_valid_and_invalid_inputs() {
    let blue = parse_hex_or_hsl_to_token("#3b82f6").expect("valid 6-digit hex");
    assert!(crate::theme::parse_hsl_token(&blue).is_some());

    let short = parse_hex_or_hsl_to_token("#0af").expect("valid 3-digit hex");
    assert!(crate::theme::parse_hsl_token(&short).is_some());

    let direct = parse_hex_or_hsl_to_token("221.2 83.2% 53.3%").expect("valid direct hsl");
    assert_eq!(direct, "221.2 83.2% 53.3%");

    assert!(parse_hex_or_hsl_to_token("not-a-color").is_none());
    assert!(parse_hex_or_hsl_to_token("").is_none());
}

#[test]
fn sync_provider_config_validation_covers_all_five_providers() {
    let empty = SyncProviderCredentials::default();
    assert!(build_sync_provider_config("github", &empty).is_err());
    assert!(build_sync_provider_config("webdav", &empty).is_err());
    assert!(build_sync_provider_config("s3", &empty).is_err());
    assert!(build_sync_provider_config("google", &empty).is_err());
    assert!(build_sync_provider_config("onedrive", &empty).is_err());

    let gh = SyncProviderCredentials {
        github_token: "ghp_test123".into(),
        github_gist_id: "gist42".into(),
        github_filename: "vault.json".into(),
        ..SyncProviderCredentials::default()
    };
    assert!(matches!(
        build_sync_provider_config("github", &gh),
        Ok(SyncProviderConfig::GithubGist { .. })
    ));

    let s3 = SyncProviderCredentials {
        s3_endpoint: "https://r2.example.com".into(),
        s3_bucket: "vaults".into(),
        s3_region: "auto".into(),
        s3_access_key: "AKIA".into(),
        s3_secret_key: "SECRET".into(),
        ..SyncProviderCredentials::default()
    };
    assert!(matches!(
        build_sync_provider_config("s3", &s3),
        Ok(SyncProviderConfig::S3 { .. })
    ));
}

#[test]
fn app_lock_validation_models_and_extensions_work() {
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", "", "")
            .is_err()
    );
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", "a", "a")
            .is_ok()
    );
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", "123", "123")
            .is_ok()
    );
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", " ", " ")
            .is_ok()
    );
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", "secret", "other")
            .is_err()
    );
    assert!(
        validate_app_lock_change(AppLockDialogMode::Setup, |_| false, "", "secret", "secret")
            .is_ok()
    );
    assert!(
        validate_app_lock_change(
            AppLockDialogMode::Change,
            |p| p == "oldpass",
            "wrong",
            "newpass",
            "newpass"
        )
        .is_err()
    );
    assert!(
        validate_app_lock_change(
            AppLockDialogMode::Change,
            |p| p == "oldpass",
            "oldpass",
            "newpass",
            "newpass"
        )
        .is_ok()
    );

    assert_eq!(
        parse_models_csv("gpt-4.1, claude-3.7-sonnet, gpt-4.1"),
        vec!["gpt-4.1".to_string(), "claude-3.7-sonnet".to_string()]
    );
    assert_eq!(normalize_extension("YAML").as_deref(), Some(".yaml"));
    assert_eq!(normalize_extension("*.toml").as_deref(), Some(".toml"));
    assert_eq!(normalize_extension("   "), None);
    assert_eq!(format_bytes_human(512), "512 B");
    assert_eq!(format_bytes_human(2048), "2.0 KB");
}

#[test]
fn settings_runtime_hydration_round_trips_real_values_without_fixtures() {
    let dir = std::env::temp_dir().join(format!(
        "netcatty-settings-wave0-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut sr = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("open temp settings runtime");
    sr.update_settings(|s| {
        s.follow_app_terminal_theme = false;
        s.terminal_theme = "dracula".to_string();
        s.terminal_font_family = "Fira Code".to_string();
        s.terminal_font_size = 16.0;
        s.terminal_settings.font_weight = 500;
        s.terminal_settings.auto_close_on_exit = true;
        s.sftp_auto_sync = true;
        s.sftp_use_compressed_upload = false;
        s.sftp_follow_terminal_cwd = true;
        s.ai.command_timeout = 95;
        s.ai.max_iterations = 42;
        s.ai.command_blocklist = official_legacy_command_blocklist();
        s.extras.insert(
            "networkProxy".to_string(),
            serde_json::json!({
                "mode": "Custom proxy",
                "url": "http://alice:secret@10.0.0.2:8080",
                "bypass": "localhost,*.corp",
            }),
        );
        s.extras.insert(
            "syncPrefs".to_string(),
            serde_json::json!({
                "autoSyncEnabled": false,
                "convergentEnabled": false,
            }),
        );
    })
    .expect("persist settings");

    let reopened = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("reopen settings runtime");
    let mut hydrated = SettingsState::default();
    super::hydrate_state_from_runtime(&mut hydrated, &reopened);

    assert!(!hydrated.follow_app_terminal_theme);
    assert_eq!(hydrated.terminal_theme_id, "dracula");
    assert_eq!(hydrated.terminal_font, "Fira Code");
    assert_eq!(hydrated.terminal_font_size, 16);
    assert_eq!(hydrated.terminal_font_weight, "500 - Medium");
    assert!(hydrated.terminal_auto_close_on_exit);
    assert!(hydrated.sftp_auto_sync);
    assert!(!hydrated.sftp_compressed_upload);
    assert!(hydrated.sftp_follow_cwd);
    assert_eq!(hydrated.ai_command_timeout_sec, 95);
    assert_eq!(hydrated.ai_max_iterations, 42);
    // Legacy blocklist automatically migrates to include PowerShell defaults
    assert_eq!(
        hydrated.ai_command_blocklist,
        official_default_command_blocklist()
    );
    // Proxy credentials stripped on hydration too
    assert_eq!(hydrated.network_proxy_mode, "Custom proxy");
    assert_eq!(hydrated.network_proxy_url, "http://10.0.0.2:8080");
    assert_eq!(hydrated.network_proxy_bypass, "localhost,*.corp");
    assert!(!hydrated.sync_auto_enabled);
    assert!(!hydrated.sync_convergent_enabled);
    // Zero fixtures injected when lists are empty
    assert!(hydrated.plugins.is_empty());
    assert!(hydrated.sftp_associations.is_empty());
    assert!(hydrated.ai_providers.is_empty());
    assert!(hydrated.ai_mcp_servers.is_empty());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_appearance_resolves_via_canonical_terminal_appearance_api() {
    let store = crate::theme::AppearanceStore::new(crate::theme::ResolvedThemeMode::Dark);
    let mut settings = netcatty_domain::AppSettings::default();
    settings.follow_app_terminal_theme = true;
    let follow = crate::theme::resolved_terminal_appearance(None, &settings, &store);
    assert!(
        !follow.theme_id.is_empty(),
        "follow_app_terminal_theme must resolve a canonical theme id"
    );

    settings.follow_app_terminal_theme = false;
    settings.terminal_theme = "dracula".to_string();
    let manual = crate::theme::resolved_terminal_appearance(None, &settings, &store);
    assert_eq!(manual.theme_id, "dracula");
    assert_eq!(manual.terminal_theme.id, "dracula");
}

#[test]
fn shortcut_recorder_handles_keyup_modifier_only_and_official_key_symbols() {
    // Port of `SettingsShortcutsTab.test.tsx:52-68` + `domain/models/keyBindings.ts:121-158`
    assert_eq!(special_suffix_for_binding("Ctrl + [1...9]"), Some("[1...9]"));
    assert_eq!(special_suffix_for_binding("⌘ + arrows"), Some("arrows"));
    assert_eq!(special_suffix_for_binding("Disabled"), None);

    // 1. Single modifier `Alt` saved on `keyup` without requiring a digit
    let mut rec = ShortcutRecorderState {
        recording_id: Some("switch-tab-1-9"),
        suffix: Some("[1...9]"),
        pending_modifier_binding: None,
    };
    let alt_down = Keystroke {
        modifiers: Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        key: "alt".to_string(),
        key_char: None,
    };
    assert_eq!(rec.handle_key_down(&alt_down, false), None);
    assert_eq!(
        rec.pending_modifier_binding.as_deref(),
        Some("Alt + [1...9]")
    );
    let alt_up = Keystroke {
        modifiers: Modifiers::default(),
        key: "alt".to_string(),
        key_char: None,
    };
    assert_eq!(
        rec.handle_key_up(&alt_up).as_deref(),
        Some("Alt + [1...9]")
    );
    assert_eq!(rec.recording_id, None);

    // 2. Multi-modifier `Ctrl + Alt` waits until ALL modifiers are released
    let mut multi = ShortcutRecorderState {
        recording_id: Some("switch-tab-1-9"),
        suffix: Some("[1...9]"),
        pending_modifier_binding: None,
    };
    let ctrl_down = Keystroke {
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
        key: "control".to_string(),
        key_char: None,
    };
    let ctrl_alt_down = Keystroke {
        modifiers: Modifiers {
            control: true,
            alt: true,
            ..Modifiers::default()
        },
        key: "alt".to_string(),
        key_char: None,
    };
    assert_eq!(multi.handle_key_down(&ctrl_down, false), None);
    assert_eq!(multi.handle_key_down(&ctrl_alt_down, false), None);
    // Releasing Alt while Ctrl is still held does NOT commit yet
    let alt_up_ctrl_still_held = Keystroke {
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
        key: "alt".to_string(),
        key_char: None,
    };
    assert_eq!(multi.handle_key_up(&alt_up_ctrl_still_held), None);
    // Releasing Ctrl commits the full `Ctrl + Alt + [1...9]` chord
    let ctrl_up_all_released = Keystroke {
        modifiers: Modifiers::default(),
        key: "control".to_string(),
        key_char: None,
    };
    assert_eq!(
        multi.handle_key_up(&ctrl_up_all_released).as_deref(),
        Some("Ctrl + Alt + [1...9]")
    );

    // 3. Official PC `Win` modifier + special key symbols (`↵`, `⇥`, `Del`, `⌫`)
    let pc_enter = Keystroke {
        modifiers: Modifiers {
            control: true,
            platform: true,
            ..Modifiers::default()
        },
        key: "enter".to_string(),
        key_char: None,
    };
    assert_eq!(
        format_recorded_keystroke(&pc_enter, false).as_deref(),
        Some("Ctrl + Win + ↵")
    );
    for (key, expected) in [
        ("pageup", "Ctrl + Win + PageUp"),
        ("pagedown", "Ctrl + Win + PageDown"),
        ("É", "Ctrl + Win + É"),
        ("ä", "Ctrl + Win + ä"),
    ] {
        let stroke = Keystroke { key: key.into(), ..pc_enter.clone() };
        assert_eq!(format_recorded_keystroke(&stroke, false).as_deref(), Some(expected));
    }
    let tab_key = Keystroke {
        modifiers: Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        },
        key: "tab".to_string(),
        key_char: None,
    };
    assert_eq!(
        format_recorded_keystroke(&tab_key, false).as_deref(),
        Some("Ctrl + Shift + ⇥")
    );
    let del_key = Keystroke {
        modifiers: Modifiers::default(),
        key: "delete".to_string(),
        key_char: None,
    };
    assert_eq!(
        format_recorded_keystroke(&del_key, false).as_deref(),
        Some("Del")
    );
}

#[test]
fn supported_ui_locales_match_official_i18n_config() {
    // Port of `infrastructure/config/i18n.ts:9-60`
    let ids: Vec<&str> = SUPPORTED_UI_LOCALES.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, vec!["en", "es", "ru", "zh-CN", "zh-TW", "ar"]);
    assert_eq!(match_supported_locale("ar_EG"), Some("ar"));
    assert_eq!(match_supported_locale("العربية"), Some("ar"));
    assert_eq!(match_supported_locale("en-US"), Some("en"));
    assert_eq!(match_supported_locale("es-MX"), Some("es"));
    assert_eq!(match_supported_locale("ru_RU"), Some("ru"));
    assert_eq!(match_supported_locale("zh-Hant-HK"), Some("zh-TW"));
    assert_eq!(match_supported_locale("zh-Hans"), Some("zh-CN"));
    assert_eq!(match_supported_locale("简体中文"), Some("zh-CN"));
    assert_eq!(match_supported_locale("繁體中文"), Some("zh-TW"));
    assert_eq!(resolve_supported_locale("fr-FR"), "en");
}

#[test]
fn renderer_verify_host_keys_right_click_and_per_scheme_shortcuts_round_trip() {
    let dir = std::env::temp_dir().join(format!(
        "netcatty-settings-batch1-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut sr = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("open temp settings runtime");
    sr.update_settings(|s| {
        s.terminal_settings.verify_host_keys = false;
        s.terminal_settings.right_click_behavior = "select-word".to_string();
        s.terminal_settings.ssh_auto_reconnect_enabled = true;
        s.terminal_settings.ssh_auto_reconnect_interval = 12;
        s.terminal_settings
            .extras
            .insert("rendererType".to_string(), serde_json::json!("webgl"));
        s.custom_key_bindings.insert(
            "copy".to_string(),
            netcatty_domain::models::KeyBinding {
                mac: Some("⌘ + Shift + C".to_string()),
                pc: Some("Ctrl + Alt + C".to_string()),
                ..Default::default()
            },
        );
    })
    .expect("save settings");

    let reopened = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("reopen settings");
    let mut hydrated = SettingsState::default();
    super::hydrate_state_from_runtime(&mut hydrated, &reopened);

    assert!(!hydrated.terminal_verify_host_keys);
    assert_eq!(hydrated.terminal_right_click_behavior, "select-word");
    assert!(hydrated.terminal_auto_reconnect);
    assert_eq!(hydrated.terminal_auto_reconnect_interval, 12);
    assert_eq!(hydrated.terminal_renderer_type, "webgl");
    assert_eq!(
        hydrated.custom_shortcuts_mac.get("copy").map(String::as_str),
        Some("⌘ + Shift + C")
    );
    assert_eq!(
        hydrated.custom_shortcuts_pc.get("copy").map(String::as_str),
        Some("Ctrl + Alt + C")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cjk_font_options_match_official_terminal_cjk_fonts_rules() {
    // Port of `domain/terminalCjkFonts.test.ts` (`settings-048`)
    let installed = ["PingFang SC", "Sarasa Mono SC", "Hiragino Sans"];
    let opts = super::build_terminal_cjk_font_options(
        Some(&installed),
        "Missing Font",
        &["Maple Mono CN"],
    );
    assert_eq!(opts[0].value, "");
    assert_eq!(opts[0].kind, super::TerminalCjkFontOptionKind::Auto);
    assert_eq!(opts[1].value, "Sarasa Mono SC");
    assert_eq!(opts[1].kind, super::TerminalCjkFontOptionKind::Recommended);
    assert_eq!(opts[2].value, "Maple Mono CN");
    assert_eq!(opts[2].kind, super::TerminalCjkFontOptionKind::Recommended);
    // Remaining installed sorted case-insensitively
    assert_eq!(opts[3].value, "Hiragino Sans");
    assert_eq!(opts[3].kind, super::TerminalCjkFontOptionKind::Installed);
    assert_eq!(opts[4].value, "PingFang SC");
    assert_eq!(opts[4].kind, super::TerminalCjkFontOptionKind::Installed);
    // Selected font absent from installed list is marked Unavailable
    assert_eq!(opts[5].value, "Missing Font");
    assert_eq!(opts[5].kind, super::TerminalCjkFontOptionKind::Unavailable);

    // When installed families are unknown (`None`), missing selected is Unverified
    let unverified = super::build_terminal_cjk_font_options(None, "Custom CJK", &[]);
    assert_eq!(unverified.last().unwrap().kind, super::TerminalCjkFontOptionKind::Unverified);
}

#[test]
fn app_lock_timeout_and_typed_error_mapping_match_official_spec() {
    // Port of `domain/appLock.ts` + `AppLockSettingsSection.tsx` (`settings-102`, `settings-115`)
    assert_eq!(super::APP_LOCK_TIMEOUT_OPTIONS_MINUTES, &[0, 1, 5, 15, 30, 60]);
    assert_eq!(super::app_lock_timeout_label(0), "Never");
    assert_eq!(super::app_lock_timeout_label(60), "1 hour");
    assert_eq!(super::app_lock_timeout_minutes_from_str("30"), Some(30));
    assert_eq!(super::app_lock_timeout_minutes_from_str("Never"), Some(0));
    assert_eq!(super::app_lock_timeout_minutes_from_str("99"), None);

    assert_eq!(
        super::validate_app_lock_change_typed(AppLockDialogMode::Setup, |_| true, "", "", ""),
        Err(super::AppLockChangeError::EmptyNext)
    );
    assert_eq!(
        super::validate_app_lock_change_typed(
            AppLockDialogMode::Change,
            |_| false,
            "wrong",
            "abcd",
            "abcd"
        ),
        Err(super::AppLockChangeError::Incorrect)
    );
    let messages = crate::chrome::i18n::Messages::for_locale("zh-CN");
    let error = |err| messages.text(super::map_app_lock_change_error(err));
    assert_eq!(error(super::AppLockChangeError::Locked), "请先解锁 Netcatty，再更改系统解锁。");
    assert_eq!(error(super::AppLockChangeError::Unsupported), "此设备当前无法使用系统解锁。");
    assert_eq!(error(super::AppLockChangeError::Mismatch), "两次输入的新密码不一致。");
}

#[test]
fn terminal_theme_gallery_uses_184_user_visible_themes_plus_custom() {
    // Port of `04a-055`/`169`/`170`/`171`/`199`/`201`
    let defaults = SettingsState::default();
    assert!(defaults.follow_app_terminal_theme);

    let base = super::build_terminal_theme_gallery(&[]);
    assert_eq!(base.len(), 184);
    assert!(!base.iter().any(|t| t.id.starts_with("ui-")));

    let custom = netcatty_domain::appearance::TerminalTheme {
        id: "custom-solar".to_string(),
        name: "Custom Solar".to_string(),
        theme_type: netcatty_domain::appearance::TerminalThemeType::Dark,
        is_custom: Some(true),
        colors: netcatty_domain::appearance::TerminalThemeColors {
            background: "#002b36".into(),
            foreground: "#839496".into(),
            foreground_intense: None,
            cursor: "#93a1a1".into(),
            selection: "#073642".into(),
            black: "#073642".into(),
            red: "#dc322f".into(),
            green: "#859900".into(),
            yellow: "#b58900".into(),
            blue: "#268bd2".into(),
            magenta: "#d33682".into(),
            cyan: "#2aa198".into(),
            white: "#eee8d5".into(),
            bright_black: "#002b36".into(),
            bright_red: "#cb4b16".into(),
            bright_green: "#586e75".into(),
            bright_yellow: "#657b83".into(),
            bright_blue: "#839496".into(),
            bright_magenta: "#6c71c4".into(),
            bright_cyan: "#93a1a1".into(),
            bright_white: "#fdf6e3".into(),
        },
    };
    let with_custom = super::build_terminal_theme_gallery(&[custom]);
    assert_eq!(with_custom.len(), 185);
    assert!(with_custom.iter().any(|t| t.id == "custom-solar"));
}

#[test]
fn notes_font_menu_family_survives_settings_form_hydration() {
    let dir = std::env::temp_dir().join(format!("notes-font-{}", uuid::Uuid::new_v4()));
    let mut runtime = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let css = "\"DejaVu Sans Mono\", monospace";
    runtime.update_settings(|s| s.note_font_family = Some(css.into())).unwrap();
    let mut state = SettingsState::default();
    super::hydrate_state_from_runtime(&mut state, &runtime);
    assert_eq!(state.notes_font.as_deref(), Some(css));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn custom_terminal_font_bell_inline_images_and_external_editor_round_trip() {
    let dir = std::env::temp_dir().join(format!(
        "netcatty-settings-batch2-test-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let mut sr = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("open temp settings runtime");
    sr.update_settings(|s| {
        s.terminal_font_family = "Iosevka".to_string();
        s.terminal_font_size = 32.0;
        s.terminal_settings.fallback_font = "Maple Mono CN".to_string();
        s.terminal_settings.local_shell = "/opt/homebrew/bin/nu".to_string();
        s.terminal_settings
            .extras
            .insert("bell".to_string(), serde_json::json!("Visual flash"));
        s.terminal_settings
            .extras
            .insert("inlineImagesEnabled".to_string(), serde_json::json!(false));
        s.extras.insert(
            "externalEditor".to_string(),
            serde_json::json!({
                "preset": "Zed",
                "binaryPath": "/usr/local/bin/zed",
                "args": "{sshUri}",
                "connectionMode": "direct",
                "terminalRequestsEnabled": false,
                "autoShellIntegration": true,
                "defaultTrustPolicy": "deny"
            }),
        );
        s.extras
            .insert("appLockTimeoutMinutes".to_string(), serde_json::json!(0));
    })
    .expect("save settings");

    let reopened = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.clone())
        .expect("reopen settings");
    let mut hydrated = SettingsState::default();
    super::hydrate_state_from_runtime(&mut hydrated, &reopened);

    assert_eq!(hydrated.terminal_font, "Iosevka");
    assert_eq!(hydrated.terminal_font_size, 32);
    assert_eq!(hydrated.terminal_cjk_font, "Maple Mono CN");
    assert_eq!(hydrated.terminal_local_shell, "/opt/homebrew/bin/nu");
    assert_eq!(hydrated.terminal_bell, "Visual flash");
    assert!(!hydrated.terminal_inline_images.enabled);
    assert_eq!(hydrated.sftp_external_editor.connection_mode, "direct");
    assert_eq!(hydrated.sftp_external_editor.default_trust_policy, "deny");
    assert_eq!(hydrated.app_lock_timeout_minutes, 0);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn settings_tasks_discard_finished_work() {
    let mut tasks = super::SettingsTasks::default();
    for _ in 0..1000 {
        tasks.push(gpui_kit::Task::ready(()));
    }
    assert!(tasks.0.is_empty());
}

#[test]
fn sync_prefs_selective_memory_keys_rmw_merge_preserves_other_window_edits() {
    use serde_json::{Map, Value, json};
    use std::collections::BTreeSet;

    let stored: Map<String, Value> = json!({
        "autoSyncEnabled": false,
        "convergentEnabled": true,
        "chatHistory": true,
        "syncStrategy": "preferCloud",
        "autoSyncInterval": 15
    })
    .as_object()
    .unwrap()
    .clone();
    let memory: Map<String, Value> = json!({
        "autoSyncEnabled": true,
        "convergentEnabled": false,
        "chatHistory": false,
        "syncStrategy": "smartMerge"
    })
    .as_object()
    .unwrap()
    .clone();

    // Updating only autoSyncEnabled must NOT clobber chatHistory, convergentEnabled, or syncStrategy
    let dirty = BTreeSet::from(["autoSyncEnabled"]);
    let merged = super::view_persist::merge_sync_prefs_for_persist(Some(&stored), &memory, &dirty);
    assert_eq!(merged["autoSyncEnabled"], json!(true));
    assert_eq!(merged["convergentEnabled"], json!(true));
    assert_eq!(merged["chatHistory"], json!(true));
    assert_eq!(merged["syncStrategy"], json!("preferCloud"));
    assert_eq!(merged["autoSyncInterval"], json!(15));

    // Unrelated settings save (empty memory_keys) preserves all existing disk syncPrefs
    let empty_dirty = BTreeSet::new();
    let merged_none =
        super::view_persist::merge_sync_prefs_for_persist(Some(&stored), &memory, &empty_dirty);
    assert_eq!(merged_none, stored);

    // First-ever save with no stored syncPrefs initializes all keys from memory
    let first = super::view_persist::merge_sync_prefs_for_persist(None, &memory, &empty_dirty);
    assert_eq!(first, memory);
}
