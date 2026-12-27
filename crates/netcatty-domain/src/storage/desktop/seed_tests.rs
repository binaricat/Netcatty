//! Cross-platform unit tests for desktop preference, SFTP, display, chat, proxy,
//! snippet, release, retention, and apply-marker seeding (macOS, Linux, Windows).
use super::*;

struct SeedFixture(PathBuf);

impl SeedFixture {
    fn new(values: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("netcatty-seed-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        db::install_fixture(&fixture.0, values);
        fixture
    }

    fn db(&self) -> Db {
        Db::open(&self.0).unwrap()
    }
}

impl Drop for SeedFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn apply_marker_matches_electron_timestamp_rules() {
    for raw in [
        "",
        "{",
        "null",
        "[]",
        "{}",
        r#"{"startedAt":"1"}"#,
        r#"{"startedAt":0}"#,
    ] {
        assert!(check_vault_apply(Some(raw.into())).is_ok());
    }
    assert!(check_vault_apply(None).is_ok());
    assert!(check_vault_apply(Some(r#"{"startedAt":1}"#.into())).is_err());
}

#[test]
fn seed_system_honors_explicit_device_preferences_without_modifying_chromium() {
    let logs_dir = if cfg!(windows) { "C:/Fixture/示例" } else { "/tmp/示例" };
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_global_hotkey_enabled_v1", "false"),
        ("netcatty_toggle_window_hotkey_v1", "⌃ + F8"),
        ("netcatty_show_tray_icon_v1", "false"),
        ("netcatty_close_to_tray_v1", "false"),
        ("netcatty_ssh_debug_logs_enabled_v1", "true"),
        ("netcatty_ssh_deep_link_enabled_v1", "false"),
        ("netcatty_jms_deep_link_enabled_v1", "true"),
        ("netcatty_jumpserver_rdp_launch_mode_v1", "system"),
        ("netcatty_restore_previous_session_v1", "false"),
        ("netcatty_restore_terminal_cwd_v1", "true"),
        ("netcatty_startup_landing_v1", "local-terminal"),
        ("netcatty_session_logs_timestamps_enabled_v1", "true"),
        ("netcatty_session_logs_enabled_v1", "true"),
        ("netcatty_session_logs_dir_v1", logs_dir),
        ("netcatty_session_logs_format_v1", "html"),
    ]);
    let db = fixture.db();
    let mut settings = crate::models::AppSettings::default();
    preferences::seed(&db, &mut settings).unwrap();
    assert_eq!(
        settings.extras["systemPrefs"],
        json!({
            "globalHotkeyEnabled":false, "globalHotkey":"⌃ + F8",
            "closeToTray":false, "showTrayIcon":false,
            "sshDebugLogsEnabled":true, "sshDeepLinkEnabled":false,
            "jmsDeepLinkEnabled":true, "jumpServerRdpLaunchMode":"system",
            "restorePreviousSession":false, "restoreTerminalCwd":true, "startupLanding":"local-terminal",
            "sessionLogsEnabled":true, "sessionLogsTimestamps":true,
            "sessionLogsDir":logs_dir, "sessionLogsFormat":"html"
        })
    );
    assert_eq!(
        db.read("netcatty_toggle_window_hotkey_v1")
            .unwrap()
            .as_deref(),
        Some("⌃ + F8")
    );
}

#[test]
fn seed_system_does_not_enable_logs_or_trust_invalid_paths_from_malformed_values() {
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_ssh_debug_logs_enabled_v1", "1"),
        ("netcatty_session_logs_enabled_v1", "TRUE"),
        ("netcatty_session_logs_dir_v1", "../../log"),
        ("netcatty_session_logs_format_v1", "other"),
        ("netcatty_toggle_window_hotkey_v1", "\n"),
        ("netcatty_startup_landing_v1", "other"),
    ]);
    let mut settings = crate::models::AppSettings::default();
    preferences::seed(&fixture.db(), &mut settings).unwrap();
    assert!(!settings.extras.contains_key("systemPrefs"));
}

#[test]
fn desktop_sftp_import_respects_device_scope_and_legacy_options() {
    let download_dir = if cfg!(windows) { "C:/Fixture/Downloads" } else { "/tmp/Downloads" };
    let opener_path = if cfg!(windows) { "C:/Fixture/Editor.exe" } else { "/Applications/Fixture.app" };
    let padded_download_dir = format!(" {download_dir} ");
    let associations = r#"{"":"builtin-editor","conf":"builtin-editor","yaml":{"openerType":"system-app","systemApp":{"path":"FIXTURE_PATH"}},"bad":{"openerType":"system-app","systemApp":{"path":"relative"}},"unknown":"other"}"#.replace("FIXTURE_PATH", opener_path);
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        (
            "netcatty_sftp_default_opener_v1",
            r#"{"openerType":"builtin-editor"}"#,
        ),
        (
            "netcatty_sftp_file_associations_v1",
            &associations,
        ),
        ("netcatty_sftp_transfer_pool_idle_ttl_ms_v1", "900000"),
        ("netcatty_sftp_transfer_concurrency_v1", "20"),
        ("netcatty_sftp_default_download_dir_v1", &padded_download_dir),
        ("netcatty_sftp_last_download_dir_v1", "invalid-relative"),
        ("netcatty_sftp_default_view_mode_v1", "tree"),
        ("netcatty_sftp_list_density_v1", "compact"),
        ("netcatty_sftp_use_compressed_upload_v1", "ask"),
        ("netcatty_sftp_use_packed_download_v1", "false"),
        ("netcatty_sftp_skip_unchanged_v1", "false"),
        ("netcatty_sftp_show_hidden_files_v1", "true"),
        ("netcatty_sftp_tree_double_click_behavior_v1", "expand"),
        ("netcatty_sftp_double_click_behavior_v1", "transfer"),
        ("netcatty_sftp_auto_sync_v1", "yes"),
        ("netcatty_sftp_auto_open_sidebar_v1", "true"),
        ("netcatty_sftp_follow_terminal_cwd_v1", "true"),
        (
            "netcatty_sftp_host_view_modes_v1",
            r#"{"local":"list","server":"tree","invalid":1}"#,
        ),
    ]);
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    sftp::seed(&fixture.db(), &mut initial).unwrap();
    let settings = initial.settings;
    assert_eq!(
        settings.extras["sftpExtras"],
        json!({
            "downloadDir":download_dir, "idleTtl":"15 minutes", "defaultOpener":"Built-in Editor"
        })
    );
    assert_eq!(
        settings.extras["fileAssociations"],
        json!([
            {"extension":"","opener":"builtin-editor"},
            {"extension":"conf","opener":"builtin-editor"},
            {"extension":"yaml","opener":opener_path}
        ])
    );
    assert_eq!(settings.folder_transfer_concurrency(), 6);
    assert!(!settings.extras.contains_key("lastDownloadDir"));
    assert!(settings.sftp_use_compressed_upload && !settings.sftp_use_packed_download);
    assert!(settings.sftp_show_hidden_files && !settings.sftp_skip_unchanged);
    assert!(!settings.sftp_auto_sync);
    assert!(settings.sftp_auto_open_sidebar && settings.sftp_follow_terminal_cwd);
    assert_eq!(settings.sftp_tree_double_click_behavior, "expand");
    assert_eq!(settings.sftp_double_click_behavior, "transfer");
    assert_eq!(settings.sftp_default_view_mode, "tree");
    assert_eq!(initial.local_ui["netcatty_sftp_list_density_v1"], "compact");
    assert_eq!(
        initial.local_ui["netcatty_sftp_host_view_modes_v1"],
        json!({"local":"list","server":"tree"})
    );
}

#[test]
fn desktop_recording_preferences_round_finite_limits_and_reject_invalid_fps() {
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_remote_desktop_auto_record_v1", "true"),
        (
            "netcatty_remote_desktop_recording_include_audio_v1",
            "false",
        ),
        ("netcatty_remote_desktop_recording_fps_v1", "7"),
        ("netcatty_remote_desktop_recording_max_mb_v1", "512.5"),
        ("netcatty_remote_desktop_recording_retention_days_v1", "0"),
    ]);
    let mut settings = crate::models::AppSettings::default();
    preferences::seed(&fixture.db(), &mut settings).unwrap();
    assert_eq!(settings.extras["remoteDesktopAutoRecord"], true);
    assert_eq!(settings.extras["remoteDesktopRecordingIncludeAudio"], false);
    assert!(!settings.extras.contains_key("remoteDesktopRecordingFps"));
    assert_eq!(settings.extras["remoteDesktopRecordingMaxMb"], 513);
    assert_eq!(settings.extras["remoteDesktopRecordingRetentionDays"], 0);
}

#[test]
fn desktop_sftp_column_toolbar_and_bookmark_scopes() {
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_sftp_transfer_panel_height_v1", "96"),
        ("netcatty_sftp_transfer_child_name_width_v1", "508"),
        ("netcatty_sftp_directories_first_v1", "false"),
        ("netcatty_sftp_visible_columns_v1", r#"{"name":false,"owner":false,"size":"invalid"}"#),
        ("netcatty_sftp_toolbar_layout_v1", r#"{"order":["copyPath","refresh"],"placement":{"copyPath":"collapse"}}"#),
        ("netcatty_sftp_local_bookmarks_v1", r#"[{"id":"one","label":"Local","path":"/work","global":true},{"id":"one","label":"Duplicate","path":"/tmp"},{}]"#),
        ("netcatty_sftp_global_bookmarks_v1", r#"[{"id":"one","label":"Shared","path":"/srv"}]"#),
    ]);
    let mut envelope = crate::models::SettingsDiskEnvelope::default();
    sftp::seed(&fixture.db(), &mut envelope).unwrap();
    let ui = &envelope.local_ui;
    assert_eq!(ui["netcatty_sftp_transfer_panel_height_v1"], 112.0);
    assert_eq!(ui["netcatty_sftp_transfer_child_name_width_v1"], 480.0);
    assert_eq!(ui["netcatty_sftp_directories_first_v1"], false);
    assert_eq!(ui["netcatty_sftp_visible_columns_v1"], json!({"name":true,"owner":false}));
    assert_eq!(ui["netcatty_sftp_toolbar_layout_v1"]["placement"]["copyPath"], "collapse");
    assert_eq!(ui["netcatty_sftp_local_bookmarks_v1"], json!([{"id":"one","label":"Local","path":"/work"}]));
    assert_eq!(envelope.settings.sftp_global_bookmarks.len(), 1);
    assert_eq!(envelope.settings.sftp_global_bookmarks[0].path, "/srv");
}

#[test]
fn desktop_chat_keeps_broken_privacy_visible_without_falling_back() {
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_ai_permission_mode_v1", "automatic"),
        ("netcatty_ai_command_blocklist_v1", r#"["abc",1]"#),
        ("netcatty_ai_privacy_v1", "{"),
        ("netcatty_ai_external_mcp_redaction_v1", r#"{"enabled":false}"#),
        ("netcatty_ai_command_timeout_v1", "NaN"),
        ("netcatty_ai_tool_output_max_chars_v1", "999999"),
        ("netcatty_ai_max_iterations_v1", "99999"),
        ("netcatty_ai_external_mcp_http_enabled_v1", "true"),
    ]);
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    let timeout = initial.settings.ai.command_timeout;
    chat::seed(&fixture.db(), &mut initial).unwrap();
    let ai = initial.settings.ai;
    assert_eq!(ai.global_permission_mode, "confirm");
    assert!(ai.command_blocklist.is_empty());
    assert_eq!(ai.command_timeout, timeout);
    assert_eq!(ai.extras["toolOutputMaxChars"], 200_000);
    assert_eq!(ai.max_iterations, 1000);
    let privacy = initial.local_ui["netcatty_ai_privacy_v1"].clone();
    assert!(crate::ai_privacy::AiPrivacyConfig::parse(privacy).is_err());
    assert!(!initial.local_ui.contains_key("netcatty_ai_external_mcp_redaction_v1"));
    assert!(!initial.local_ui.contains_key("netcatty_ai_external_mcp_http_enabled_v1"));
}

#[test]
fn desktop_display_ignores_invalid_values_and_preserves_unrelated_fields() {
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_remove_top_tabs_drag_area_v1", "true"),
        ("netcatty_workspace_focus_style_v1", "border"),
        ("netcatty_vault_notes_editor_mode_v1", "unknown"),
        ("netcatty_vault_notes_tree_width_v1", "100000"),
        ("netcatty_vault_notes_font_size_v1", "NaN"),
        ("netcatty_vault_notes_code_font_size_v1", "3"),
        ("netcatty_custom_themes_v1", r#"[{"id":"missing-colors"}]"#),
        ("netcatty_show_sftp_tab_v1", "0"),
    ]);
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    initial.settings.extras.insert("appearancePrefs".into(), json!({"other":25}));
    display::seed(&fixture.db(), &mut initial).unwrap();
    let prefs = &initial.settings.extras["appearancePrefs"];
    assert_eq!(prefs["other"], 25);
    assert_eq!(prefs["removeTopTabsDragArea"], true);
    assert!(initial.settings.show_sftp_tab);
    assert!(initial.settings.custom_terminal_themes.is_empty());
    assert_eq!(initial.settings.workspace_focus_style, "border");
    assert_eq!(initial.settings.note_code_font_size, Some(10.));
    assert_eq!(initial.settings.note_font_size, None);
    assert!(!initial.local_ui.contains_key("netcatty_vault_notes_editor_mode_v1"));
    assert_eq!(initial.local_ui["netcatty_vault_notes_tree_width_v1"].as_f64(), Some(520.));
}

#[test]
fn desktop_proxy_preserves_custom_drafts_and_discards_credentials_in_every_mode() {
    for (mode, saved, url, bypass) in [
        ("custom", "custom", "socks5://host:", "local.test"),
        ("system", "system", "", "<local>"),
        ("direct", "direct", "", "<local>"),
        ("unknown", "system", "", "<local>"),
    ] {
        let input = json!({"mode": mode, "url":" socks5://a:b@host: ", "bypass":" local.test "}).to_string();
        let fixture = SeedFixture::new(&[
            ("netcatty_hosts_v1", "[]"),
            ("netcatty_http_network_proxy_v1", &input),
        ]);
        let mut settings = crate::models::AppSettings::default();
        preferences::seed(&fixture.db(), &mut settings).unwrap();
        assert_eq!(settings.extras["networkProxy"], json!({"mode":saved,"url":url,"bypass":bypass}));
    }
}

#[test]
fn desktop_snippets_layout_import_is_local_and_checks_each_bound() {
    let width = "netcatty_snippets_panel_width_v1";
    let script = "netcatty_script_editor_height_v1";
    let command = "netcatty_snippet_script_editor_height_v1";
    for (raw, expected) in [
        ("12", [320., 120., 80.]),
        ("780", [720., 480., 520.]),
        ("351.5", [351.5; 3]),
    ] {
        let fixture = SeedFixture::new(&[("netcatty_hosts_v1", "[]"), (width, raw), (script, raw), (command, raw)]);
        let mut initial = crate::models::SettingsDiskEnvelope::default();
        display::seed(&fixture.db(), &mut initial).unwrap();
        for (key, value) in [width, script, command].into_iter().zip(expected) {
            assert_eq!(initial.local_ui[key], value);
            assert!(!initial.settings.extras.contains_key(key));
        }
    }
    let fixture = SeedFixture::new(&[("netcatty_hosts_v1", "[]"), (width, "NaN"), (script, "inf"), (command, "bad")]);
    let mut initial = crate::models::SettingsDiskEnvelope::default();
    display::seed(&fixture.db(), &mut initial).unwrap();
    for key in [width, script, command] {
        assert!(!initial.local_ui.contains_key(key));
    }
}

#[test]
fn release_and_snippet_preferences_keep_valid_siblings_and_reject_untrusted_assets() {
    let cache = "netcatty_update_latest_release_v1";
    let time = "netcatty_update_last_check_v1";
    let skip = "netcatty_update_dismissed_version_v1";
    let vars = "netcatty_snippet_var_values_v1";
    let seed = |values: &[(&str, &str)]| {
        let f = SeedFixture::new(values);
        let db = f.db();
        let mut initial = crate::models::SettingsDiskEnvelope::default();
        preferences::seed_announcements(&db, &mut initial).unwrap();
        preferences::seed(&db, &mut initial.settings).unwrap();
        display::seed(&db, &mut initial).unwrap();
        initial
    };
    let valid = r#"{"tagName":"v1.2.3","version":"1.2.3","htmlUrl":"file:///bad","assets":[{"url":"file:///bad"}],"unknown":"bad"}"#;
    let first = seed(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_auto_update_enabled_v1", "false"),
        (time, "1234"), (skip, "1.2.3"), (cache, valid),
        (vars, r#"{"s":{"host":" 台北 ","port":"", "bad":7},"bad":[],"nested":{"name":{}}}"#),
    ]);
    assert_eq!(first.settings.extras["systemPrefs"]["autoUpdateEnabled"], false);
    assert_eq!(first.settings.extras[vars], json!({"s":{"host":" 台北 ","port":""}}));
    assert_eq!(first.local_ui[time], 1234);
    assert_eq!(first.local_ui[skip], "1.2.3");
    let raw = first.local_ui[cache].as_str().unwrap();
    assert!(!raw.contains("bad"));
    let row = serde_json::from_str::<Value>(raw).unwrap();
    assert_eq!(row["assets"], json!([]));
    assert_eq!(row["htmlUrl"], "https://github.com/binaricat/Netcatty/releases/tag/v1.2.3");
    for (timestamp, release) in [
        ("18446744073709551615", valid), ("not-a-date", valid),
        ("1234", r#"{"tagName":"v1.2","version":"1.3"}"#),
        ("1234", r#"{"tagName":"../evil","version":"../evil"}"#),
    ] {
        let bad = seed(&[("netcatty_hosts_v1", "[]"), (cache, release), (time, timestamp),
                        (skip, "../evil"), (vars, "[]"), ("netcatty_auto_update_enabled_v1", "bad")]);
        assert!(!bad.local_ui.contains_key(cache));
        assert!(!bad.local_ui.contains_key(skip));
        assert_eq!(bad.local_ui.contains_key(time), timestamp == "1234");
        assert!(!bad.settings.extras.contains_key(vars));
        assert!(!bad.settings.extras.contains_key("systemPrefs"));
    }
}

#[test]
fn backup_retention_matches_desktop_decimal_prefix() {
    for (raw, count) in [
        ("31.6", Some(31)), ("32.5", Some(32)), ("  +12x", Some(12)), ("-10", Some(1)),
        ("1e2", Some(1)), ("oops", None), ("101", Some(100)), ("-", None),
    ] {
        assert_eq!(FileVaultStore::parse_retention(raw), count, "{raw}");
    }
    assert_eq!(FileVaultStore::parse_retention(&"9".repeat(350)), None);
}

#[test]
fn desktop_chat_imports_inactive_mcp_address_drafts_without_enabling_listeners() {
    for (listen, client, valid) in [
        (" :: ", " fe80::42%en0 ", true),
        ("::%en0", "0.0.0.0", false),
    ] {
        let fixture = SeedFixture::new(&[
            ("netcatty_hosts_v1", "[]"),
            ("netcatty_ai_external_mcp_http_enabled_v1", "true"),
            ("netcatty_ai_external_mcp_http_allow_custom_bind_v1", "true"),
            ("netcatty_ai_external_mcp_http_listen_address_v1", listen),
            ("netcatty_ai_external_mcp_http_client_host_v1", client),
        ]);
        let mut initial = crate::models::SettingsDiskEnvelope::default();
        chat::seed(&fixture.db(), &mut initial).unwrap();
        let value = initial.local_ui.get("netcatty_ai_external_mcp_http");
        if valid {
            assert_eq!(value.unwrap(), &json!({"enabled":false,"allowCustomBind":false,"listenAddress":"::","clientHost":"fe80::42%en0"}));
        } else {
            assert!(value.is_none());
        }
    }
}
