use super::*;
#[test]
fn saved_ai_privacy_distinguishes_missing_from_incomplete_without_rewriting_legacy() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_eq!(open().saved_ai_privacy(), Ok(None));
    let legacy = "netcatty_ai_external_mcp_redaction_v1";
    let shared = "netcatty_ai_privacy_v1";
    let old = json!({"enabled":true,"redactPrivateIps":true,"cidrs":[],"patterns":["old"]}).to_string();
    open().update_local_ui(legacy, |v: &mut Value| *v = json!(old)).unwrap();
    assert!(open().saved_ai_privacy().unwrap().unwrap().redact_private_ips);
    assert!(open().local_ui::<Value>(shared).is_none());
    open().update_settings(|s| { s.ai.extras.insert(shared.into(), json!({"enabled":false})); }).unwrap();
    let path = dir.path().join(SETTINGS_FILE_NAME);
    let before = std::fs::read(&path).unwrap();
    assert!(open().saved_ai_privacy().is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
    open().update_local_ui(shared, |v: &mut Value| {
        *v = json!({"enabled":false,"redactPrivateIps":false,"cidrs":[],"patterns":[]});
    }).unwrap();
    assert!(!open().saved_ai_privacy().unwrap().unwrap().enabled);
    assert_eq!(open().local_ui::<String>(legacy).unwrap(), old);
}

#[test]
fn ai_privacy_rechecks_changes_deletion_and_corruption_under_the_write_lock() {
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let mut editor = open();
    let policy = netcatty_domain::ai_privacy::AiPrivacyConfig::default();
    editor.save_ai_privacy(None, &policy).unwrap();
    let expected = editor.privacy_snapshot();
    let path = dir.path().join(SETTINGS_FILE_NAME);
    for replacement in [None, Some(serde_json::json!({"enabled":false})), Some(serde_json::json!({"enabled":true,"redactPrivateIps":true,"cidrs":[],"patterns":[]}))] {
        open().update_envelope(|disk| {
            let key = "netcatty_ai_privacy_v1";
            disk.local_ui.remove(key);
            if let Some(value) = replacement { disk.local_ui.insert(key.into(), value); }
        }).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(editor.save_ai_privacy(expected.as_ref(), &policy).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn reset_custom_shortcuts_clears_latest_bindings_and_rebases_only_the_shortcut_field() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    let binding = serde_json::json!({"pc":"Ctrl + F","extra":[{"pc":"Ctrl + Shift + F9"}]});
    seed.update_settings(|s| {
        s.custom_key_bindings.insert("quick-switch".into(), serde_json::from_value(binding.clone()).unwrap());
    }).unwrap();
    let mut editor = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    seed.update_settings(|s| {
        s.custom_key_bindings.insert("sftp-rename".into(), serde_json::from_value(binding.clone()).unwrap());
    }).unwrap();
    editor.reset_custom_shortcuts().unwrap();
    assert!(editor.settings().custom_key_bindings.is_empty());
    seed.update_settings(|s| {
        s.custom_key_bindings.insert("copy".into(), serde_json::from_value(binding).unwrap());
    }).unwrap();
    editor.save_window_form(|s| s.window_opacity = 0.83).unwrap();
    let reopened = SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    let keys: Vec<_> = reopened.settings().custom_key_bindings.keys().map(String::as_str).collect();
    assert_eq!(keys, ["copy"]);
    assert_eq!(reopened.settings().window_opacity, 0.83);
}

#[test]
fn reset_shortcut_for_one_scheme_preserves_the_other_scheme_and_extras() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut writer = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let original = serde_json::json!({
        "pc": "Ctrl + F8", "mac": "Disabled",
        "extra": [{"pc": "Ctrl + F9", "mac": "Cmd + F9"}],
    });
    writer.update_settings(|settings| {
        settings.custom_key_bindings.insert("quick-switch".into(), serde_json::from_value(original).unwrap());
    }).unwrap();
    let mut editor = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    writer.update_settings(|settings| {
        settings.custom_key_bindings.get_mut("quick-switch").unwrap().pc = Some("Ctrl + F10".into());
    }).unwrap();

    editor.reset_shortcut_for_scheme("quick-switch", true).unwrap();
    editor.save_window_form(|settings| settings.window_opacity = 0.83).unwrap();
    let persisted = SettingsRuntime::open_in_dir(root).unwrap();
    let binding = &persisted.settings().custom_key_bindings["quick-switch"];
    assert_eq!(binding.pc.as_deref(), Some("Ctrl + F10"));
    assert_eq!(binding.mac, None);
    assert_eq!(binding.extra.len(), 1);
    assert_eq!(binding.extra[0].pc.as_deref(), Some("Ctrl + F9"));
    assert_eq!(binding.extra[0].mac.as_deref(), Some("Cmd + F9"));
    assert_eq!(persisted.settings().window_opacity, 0.83);
}

#[test]
fn editing_shortcut_extras_preserves_slots_and_rejects_a_shifted_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let id = "quick-switch";
    let mut writer = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let f9 = KeyBindingExtra { pc: Some("F9".into()), mac: None };
    writer.update_shortcut_extras(id, None, |extras| extras.push(f9.clone())).unwrap();
    let mut editor = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let old = editor.settings().custom_key_bindings[id].extra.clone();

    writer.update_shortcut_extras(id, None, |extras| extras.insert(
        0,
        KeyBindingExtra { pc: Some("F8".into()), mac: None },
    )).unwrap();
    assert!(editor.update_shortcut_extras(id, Some(&old), |extras| {
        extras.remove(0);
    }).is_err());
    writer.update_settings(|settings| {
        settings.custom_key_bindings.get_mut(id).unwrap().pc = Some("Ctrl + J".into());
    }).unwrap();

    editor.update_shortcut_extras(id, None, |extras| extras.push(f9.clone())).unwrap();
    let expected = editor.settings().custom_key_bindings[id].extra.clone();
    assert_eq!(&expected[1..], [f9.clone(), f9]);
    editor.update_shortcut_extras(id, Some(&expected), |extras| {
        extras[1].mac = Some("⌘ + F9".into());
    }).unwrap();
    editor.save_window_form(|settings| settings.window_opacity = 0.85).unwrap();
    let reopened = SettingsRuntime::open_in_dir(root).unwrap();
    let binding = &reopened.settings().custom_key_bindings[id];
    assert_eq!(binding.pc.as_deref(), Some("Ctrl + J"));
    assert_eq!(binding.extra[0].pc.as_deref(), Some("F8"));
    assert_eq!(binding.extra[1].pc.as_deref(), Some("F9"));
    assert_eq!(binding.extra[1].mac.as_deref(), Some("⌘ + F9"));
    assert_eq!(binding.extra[2].mac, None);
    assert_eq!(reopened.settings().window_opacity, 0.85);
}

#[test]
fn editing_custom_theme_keeps_unknown_fields_and_concurrent_additions(){
    use serde_json::json;
    let dir=tempfile::tempdir().unwrap();
    let mut runtime=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let raw=vec![json!({"id":"legacy","name":"Legacy","extra":{"v":1},"colors":{"background":"#101010","future":"purple"}})];
    runtime.update_settings(|s|s.custom_terminal_themes=raw.clone()).unwrap();
    let before=vec![json!({"id":"legacy","isCustom":true,"name":"Legacy","colors":{"background":"#101010"}})];
    let after=vec![json!({"id":"legacy","isCustom":true,"name":"Edited","colors":{"background":"#101010"}})];
    let next=apply_custom_theme_edits(&raw,&before,after);
    let mut second=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    second.update_settings(|s|s.custom_terminal_themes.push(json!({"id":"added","name":"Concurrent"}))).unwrap();
    let saved=runtime.save_custom_theme_changes(raw.clone(),next).unwrap();
    assert_eq!(saved[0]["extra"]["v"],1);assert_eq!(saved[0]["colors"]["future"],"purple");assert!(saved[0].get("isCustom").is_none());assert_eq!(saved[1]["id"],"added");
    let mut conflict=raw.clone();conflict[0]["name"]=json!("Stale");
    assert!(runtime.save_custom_theme_changes(raw,conflict).is_err());
    assert_eq!(SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().custom_terminal_themes,saved);
}

use crate::model::SessionStatus;

#[test]
fn first_system_preferences_merge_distinct_fields_but_reject_conflicting_edits() {
    let profile = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    let mut form = open();
    let mut stale = open();
    assert!(!form.settings().extras.contains_key("systemPrefs"));
    form.update_session_log_preference(session_logs::SessionLogChange::Enabled(true)).unwrap();
    form.save_window_form(|s| {
        s.extras.insert("systemPrefs".into(), serde_json::json!({"restoreTerminalCwd": true}));
        s.terminal_settings.kitty_keyboard_protocol_enabled = true;
    }).unwrap();
    assert!(stale.save_window_form(|s| {
        s.extras.insert("systemPrefs".into(), serde_json::json!({"restoreTerminalCwd": false}));
    }).is_err());
    let saved = open();
    assert!(saved.settings().terminal_settings.kitty_keyboard_protocol_enabled);
    assert_eq!(saved.settings().extras["systemPrefs"], serde_json::json!({
        "sessionLogsEnabled": true, "restoreTerminalCwd": true
    }));
}

#[test]
fn open_settings_forms_preserve_unseen_edits_and_report_conflicting_changes() {
    let profile=tempfile::tempdir().unwrap();
    let mut first=SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    let mut second=SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    let old_font=second.settings().terminal_font_size;
    let old_opacity=second.settings().window_opacity;
    first.save_window_form(|s|{s.terminal_font_size=21.;s.window_opacity=old_opacity;}).unwrap();
    second.save_window_form(|s|{s.terminal_font_size=old_font;s.window_opacity=0.82;}).unwrap();
    second.save_window_form(|s|{s.terminal_font_size=old_font;s.window_opacity=0.75;}).unwrap();
    let check=SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    assert_eq!(check.settings().terminal_font_size,21.);
    assert_eq!(check.settings().window_opacity,0.75);
    assert!(first.save_window_form(|s|s.window_opacity=0.9).is_err());
    assert_eq!(SettingsRuntime::open_in_dir(profile.path().into()).unwrap().settings().window_opacity,0.75);
}

#[test]
fn appearance_changes_survive_another_open_windows_settings_write() {
    let dir = std::env::temp_dir().join(format!("netcatty-two-windows-{}", Uuid::new_v4()));
    let mut shell = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let mut settings_window = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    settings_window.update_settings(|s| {
        s.follow_app_terminal_theme = false;
        s.terminal_theme_light = Some("netcatty-light".into());
    }).unwrap();
    shell.update_settings(|s| s.window_opacity = 0.85).unwrap();
    let latest = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    assert!(!latest.settings().follow_app_terminal_theme);
    assert_eq!(latest.settings().terminal_theme_light.as_deref(), Some("netcatty-light"));
    assert_eq!(latest.revision(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fresh_settings_follow_the_app_and_legacy_manual_choices_survive_restart() {
    let dir = std::env::temp_dir().join(format!("netcatty-settings-theme-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    for (settings, expected) in [
        (serde_json::json!({}), true),
        (serde_json::json!({"terminalTheme": "dracula"}), false),
        (serde_json::json!({"terminalTheme": "dracula", "followAppTerminalTheme": true}), true),
        (serde_json::json!({"followAppTerminalTheme": false}), false),
    ] {
        fs::write(dir.join(SETTINGS_FILE_NAME), serde_json::json!({ "settings": settings }).to_string()).unwrap();
        let runtime = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
        assert_eq!(runtime.settings().follow_app_terminal_theme, expected);
        assert_eq!(runtime.settings().dark_ui_theme_id, "midnight");
        runtime.save().unwrap();
        assert_eq!(SettingsRuntime::open_in_dir(dir.clone()).unwrap().settings().follow_app_terminal_theme, expected);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_ssh_ports_only_restore_explicit_flags_when_the_tab_records_a_selection() {
    use crate::runtime::workspace_runtime::RestoredWorkspace;
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let selected = format!("tab-{}", Uuid::new_v4());
    let inherited = format!("tab-{}", Uuid::new_v4());
    let copied = format!("tab-copy-{}", Uuid::new_v4());
    let mut tabs = Vec::new();
    let mut workspaces = std::collections::BTreeMap::new();
    for (id, tab_port) in [(&selected, Some(2222)), (&inherited, None), (&copied, Some(2222))] {
        let pane: SessionRestoreTab = serde_json::from_value(json!({
            "tabId": id, "title": "Host", "protocol": "ssh", "hostId": id, "selectedPort": 2222,
        })).unwrap();
        workspaces.insert(id.clone(), RestoredWorkspace::from_single_tab(&pane));
        tabs.push(json!({"tabId": id, "title": "Host", "protocol": "ssh", "hostId": id, "selectedPort": tab_port}));
    }
    fs::write(root.path().join(SESSION_RESTORE_FILE_NAME), serde_json::to_vec(&json!({
        "savedAtMs": 1, "tabs": tabs, "workspaces": workspaces,
    })).unwrap()).unwrap();
    let snapshot = runtime.load_session_restore().unwrap();
    for id in [&selected, &inherited, &copied] {
        let workspace = &snapshot.workspaces[id];
        let pane = &workspace.panes[&workspace.focused_session_id];
        let tab = snapshot.tabs.iter().find(|tab| &tab.tab_id == id).unwrap();
        assert_eq!(pane.ssh_transport, tab.ssh_transport);
        assert_eq!(pane.ssh_transport.as_ref().map(|flags| (flags.mosh_enabled, flags.et_enabled)),
            (id == &selected).then_some((Some(false), Some(false))));
    }
    let malformed: SessionRestoreTab = serde_json::from_value(json!({
        "tabId": "modern", "title": "Host", "protocol": "ssh",
        "sshTransport": {"moshEnabled": false, "etEnabled": "invalid"},
    })).unwrap();
    let mut host = netcatty_domain::models::Host {mosh_enabled: Some(true), et_enabled: Some(true), ..Default::default()};
    malformed.ssh_transport.unwrap().apply_to_host(&mut host);
    assert_eq!(host.mosh_enabled, Some(false));
    assert_eq!(host.et_enabled, Some(true));
}

#[test]
fn legacy_detached_tab_restores_its_own_host_and_drops_unsaved_remote_panes() {
    use crate::runtime::workspace_runtime::RestoredWorkspace;
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let mut tabs = Vec::new();
    let mut workspaces = std::collections::BTreeMap::new();
    for (id, host_id) in [("tab-detached-saved", Some("second")), ("tab-detached-temp", None)] {
        let pane: SessionRestoreTab = serde_json::from_value(json!({
            "tabId": id, "title": "From pane", "protocol": "telnet", "hostId": host_id,
            "address": "127.0.0.1:2323", "selectedPort": 2323
        })).unwrap();
        let mut layout = serde_json::to_value(RestoredWorkspace::from_single_tab(&pane)).unwrap();
        layout.as_object_mut().unwrap().remove("explicitWorkspace");
        workspaces.insert(id, layout);
        tabs.push(json!({"tabId": id, "title": "Retained title", "protocol": "ssh", "hostId": "first"}));
    }
    let legacy = json!({
        "savedAtMs": 1, "activeTabId": "tab-detached-temp", "workspaces": workspaces, "tabs": tabs
    });
    fs::write(root.path().join(SESSION_RESTORE_FILE_NAME), serde_json::to_vec(&legacy).unwrap()).unwrap();
    let snapshot = runtime.load_session_restore().unwrap();
    assert_eq!(snapshot.active_tab_id.as_deref(), Some(crate::model::VAULT_TAB_ID));
    assert_eq!(snapshot.tabs.len(), 1);
    assert!(!snapshot.workspaces.contains_key("tab-detached-temp"));
    let saved = &snapshot.tabs[0];
    assert_eq!(saved.tab_id, "tab-detached-saved");
    assert_eq!(saved.title, "Retained title");
    assert_eq!(saved.host_id.as_deref(), Some("second"));
    assert_eq!(saved.protocol, "telnet");
    assert_eq!(saved.selected_port, Some(2323));
    assert_eq!(saved.address.as_deref(), Some("127.0.0.1:2323"));
}

#[test]
fn settings_persistence_app_lock_and_session_restore_roundtrip() {
    let dir = std::env::temp_dir().join(format!("netcatty-settings-rt-{}", Uuid::new_v4()));
    let mut rt = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    assert!(!rt.settings().terminal_settings.auto_close_on_exit);
    assert!(!rt.is_app_lock_configured());

    // Update settings atomically
    let rev = rt
        .update_settings(|s| {
            s.terminal_font_size = 15.0;
            s.window_opacity = 0.9;
        })
        .unwrap();
    assert_eq!(rev, 1);

    // App Lock PBKDF2-SHA256 verification (1,000 iters for fast unit test)
    rt.set_app_lock_password_with_iterations("my-passcode-123", 1_000)
        .unwrap();
    assert!(rt.is_app_lock_configured());
    assert!(rt.verify_app_lock_password("my-passcode-123"));
    assert!(!rt.verify_app_lock_password("wrong-passcode"));

    // Verify plaintext passcode is NEVER written to settings.json
    let raw = fs::read_to_string(dir.join(SETTINGS_FILE_NAME)).unwrap();
    assert!(!raw.contains("my-passcode-123"));

    // Session restore save/load
    let tabs = vec![WorkTabItem {
        id: "tab-1".into(),
        title: "OrbStack Lab".into(),
        kind: WorkTabKind::Ssh,
        distro: Some("alpine".into()),
        host_id: Some("host-orbstack-test-lab".into()),
        address: Some("testuser@127.0.0.1:22222".into()),
        status: SessionStatus::Connected,
    }];
    rt.save_session_restore(Some("tab-1"), &tabs).unwrap();

    // Reload fresh runtime from disk
    let reloaded = SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    assert_eq!(reloaded.settings().terminal_font_size, 15.0);
    assert!(reloaded.verify_app_lock_password("my-passcode-123"));
    let restored_tabs = reloaded.load_session_restore().unwrap();
    assert_eq!(restored_tabs.active_tab_id.as_deref(), Some("tab-1"));
    assert_eq!(restored_tabs.tabs.len(), 1);
    assert_eq!(restored_tabs.tabs[0].protocol, "ssh");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn panel_preset_roundtrip_and_clear_are_local_to_device() {
    use netcatty_domain::side_panel::*;
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let layout = create_side_panel_layout(SidePanelTool::Builtin(BuiltinSidePanelTool::Notes), "p".into());
    let terminal_window = open();
    open().save_panel_preset(Some(&layout)).unwrap();
    assert_eq!(terminal_window.panel_preset().unwrap(), Some(layout));
    assert!(!serde_json::to_string(open().settings()).unwrap().contains(preset::PRESET_KEY));
    open().save_panel_preset(None).unwrap();
    assert!(terminal_window.panel_preset().unwrap().is_none());
}

#[test]
fn settings_editor_approval_merge_preserves_independent_hosts_and_rejects_conflicts() {
    use serde_json::json;
    let profile = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    let mut form = open();
    let mut approval = open();
    let mut initial = crate::external_editor::normalize(None);
    initial["trustedHosts"]["host:first"] = json!("allow");
    approval.update_settings(|s| {
        s.extras.insert("externalEditor".into(), initial);
    }).unwrap();
    let mut edited = crate::external_editor::normalize(None);
    edited["trustedHosts"]["host:second"] = json!("deny");
    form.save_window_form(|s| {
        s.extras.insert("externalEditor".into(), edited);
    }).unwrap();
    assert_eq!(open().settings().extras["externalEditor"]["trustedHosts"],
        json!({"host:first":"allow","host:second":"deny"}));
    let mut stale = open();
    approval.update_settings(|s| {
        s.extras.get_mut("externalEditor").unwrap()["trustedHosts"]["host:first"] = json!("deny");
    }).unwrap();
    assert!(stale.save_window_form(|s| {
        s.extras.get_mut("externalEditor").unwrap()["trustedHosts"]["host:first"] = json!("ask");
    }).is_err());
    assert_eq!(open().settings().extras["externalEditor"]["trustedHosts"]["host:first"], "deny");
}

#[test]
fn restore_disable_clears_before_returning_and_stale_windows_cannot_revive_the_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let stale = open();
    let path = root.path().join(SESSION_RESTORE_FILE_NAME);
    stale.save_session_restore(Some("sftp"), &[]).unwrap();
    assert!(path.is_file());
    let set_enabled = |enabled: bool| {
        open().update_settings(|settings| {
            settings.extras.insert("systemPrefs".into(),
                serde_json::json!({"restorePreviousSession": enabled}));
        }).unwrap();
    };
    set_enabled(false);
    assert!(!path.exists());
    stale.save_session_restore(Some("sftp"), &[]).unwrap();
    assert!(!path.exists());
    // Simulate a process that stopped after publishing the disabled setting.
    fs::write(&path, b"interrupted snapshot").unwrap();
    assert!(stale.load_session_restore().unwrap().tabs.is_empty());
    assert!(!path.exists());
    fs::write(&path, b"interrupted snapshot").unwrap();
    set_enabled(true);
    assert!(!path.exists());
    stale.save_session_restore(Some("sftp"), &[]).unwrap();
    assert_eq!(open().load_session_restore().unwrap().active_tab_id.as_deref(), Some("sftp"));
}

#[test]
fn restore_disable_is_durable_even_when_snapshot_removal_fails() {
    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let path = root.path().join(SESSION_RESTORE_FILE_NAME);
    fs::create_dir(&path).unwrap();
    let result = open().update_settings(|settings| {
        settings.extras.insert("systemPrefs".into(),
            serde_json::json!({"restorePreviousSession": false}));
    });
    assert!(result.is_err());
    assert!(!open().restore_previous_session());
    assert!(path.is_dir());
}

#[test]
fn save_plugin_permission_mode_preserves_plugin_prefs_and_avoids_cloud_preference_materialization() {
    use netcatty_domain::models::SyncPayload;
    use serde_json::{Value, json};

    // Fresh profile with no pluginPrefs and no explicitCloudPreferences.
    let fresh_dir = tempfile::tempdir().unwrap();
    let mut fresh = SettingsRuntime::open_in_dir(fresh_dir.path().into()).unwrap();
    let mut before_fresh_cloud = SyncPayload::default();
    fresh
        .export_cloud_preferences(&mut before_fresh_cloud)
        .unwrap();
    assert!(before_fresh_cloud.raw_settings_json.is_none());
    assert!(fresh.local_ui::<Value>("explicitCloudPreferences").is_none());

    fresh
        .save_plugin_permission_mode("demo.plugin:fs.read", "allow")
        .unwrap();

    let reopened_fresh = SettingsRuntime::open_in_dir(fresh_dir.path().into()).unwrap();
    assert_eq!(
        reopened_fresh.settings().extras["pluginPrefs"]["permissionModes"]["demo.plugin:fs.read"],
        "allow"
    );
    assert!(
        reopened_fresh
            .local_ui::<Value>("explicitCloudPreferences")
            .is_none()
    );
    let mut after_fresh_cloud = SyncPayload::default();
    reopened_fresh
        .export_cloud_preferences(&mut after_fresh_cloud)
        .unwrap();
    assert_eq!(
        after_fresh_cloud.raw_settings_json,
        before_fresh_cloud.raw_settings_json
    );

    // A later full-form save on the same runtime handle must not conflict or revert the mode.
    fresh
        .save_window_form(|s| {
            s.window_opacity = 0.84;
        })
        .unwrap();
    let after_form = SettingsRuntime::open_in_dir(fresh_dir.path().into()).unwrap();
    assert_eq!(after_form.settings().window_opacity, 0.84);
    assert_eq!(
        after_form.settings().extras["pluginPrefs"]["permissionModes"]["demo.plugin:fs.read"],
        "allow"
    );

    // Existing profile with stored pluginPrefs and an explicit cloud preference.
    let existing_dir = tempfile::tempdir().unwrap();
    let mut seed = SettingsRuntime::open_in_dir(existing_dir.path().into()).unwrap();
    seed.update_settings(|s| {
        s.theme = "light".into();
        s.extras.insert(
            "pluginPrefs".into(),
            json!({
                "debugLogs": true,
                "logLevel": "Debug",
                "thirdPartyUrls": ["https://example.invalid/catalog.json"],
                "permissionModes": {"other.plugin:net": "deny"},
                "unknownFuture": 42
            }),
        );
    })
    .unwrap();

    let mut editor = SettingsRuntime::open_in_dir(existing_dir.path().into()).unwrap();
    let before_explicit = editor.local_ui::<Value>("explicitCloudPreferences");
    let mut before_cloud = SyncPayload::default();
    editor.export_cloud_preferences(&mut before_cloud).unwrap();

    editor
        .save_plugin_permission_mode("demo.plugin:fs.read", "ask")
        .unwrap();

    let reopened = SettingsRuntime::open_in_dir(existing_dir.path().into()).unwrap();
    let plugin_prefs = &reopened.settings().extras["pluginPrefs"];
    assert_eq!(plugin_prefs["debugLogs"], true);
    assert_eq!(plugin_prefs["logLevel"], "Debug");
    assert_eq!(
        plugin_prefs["thirdPartyUrls"],
        json!(["https://example.invalid/catalog.json"])
    );
    assert_eq!(plugin_prefs["unknownFuture"], 42);
    assert_eq!(plugin_prefs["permissionModes"]["other.plugin:net"], "deny");
    assert_eq!(plugin_prefs["permissionModes"]["demo.plugin:fs.read"], "ask");
    assert_eq!(
        reopened.local_ui::<Value>("explicitCloudPreferences"),
        before_explicit
    );
    let mut after_cloud = SyncPayload::default();
    reopened
        .export_cloud_preferences(&mut after_cloud)
        .unwrap();
    assert_eq!(after_cloud.raw_settings_json, before_cloud.raw_settings_json);

    // A later full-form save keeps both permission modes and the unrelated edit.
    editor
        .save_window_form(|s| {
            s.window_opacity = 0.77;
        })
        .unwrap();
    let final_saved = SettingsRuntime::open_in_dir(existing_dir.path().into()).unwrap();
    assert_eq!(final_saved.settings().window_opacity, 0.77);
    assert_eq!(
        final_saved.settings().extras["pluginPrefs"]["permissionModes"]["other.plugin:net"],
        "deny"
    );
    assert_eq!(
        final_saved.settings().extras["pluginPrefs"]["permissionModes"]["demo.plugin:fs.read"],
        "ask"
    );
}
