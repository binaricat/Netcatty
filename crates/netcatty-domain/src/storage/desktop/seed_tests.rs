//! Cross-platform unit tests for desktop preference, SFTP, display, chat, proxy,
//! snippet, release, retention, and apply-marker seeding (macOS, Linux, Windows).
use super::*;

#[test]
fn narrow_preference_reads_recover_fields_without_marking_the_vault_incomplete() {
    let fixture = SeedFixture::new(&[
        ("netcatty_term_settings_v1", r#"{"cursorBlink":"invalid","startupCommandDelayMs":25}"#),
        ("netcatty_restore_previous_session_v1", "invalid"),
    ]);
    let store = fixture.store();
    let data = store.desktop.as_ref().unwrap();

    assert_eq!(data.terminal_settings().unwrap().startup_command_delay_ms, 25);
    assert!(!data.restore_previous_session().unwrap());
    assert!(!data.incomplete.load(std::sync::atomic::Ordering::Acquire));
    assert!(!data.incomplete_outside_hosts.load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn completion_seed_respects_persisted_clear_and_keeps_new_commands() {
    let fixture = SeedFixture::new(&[]);
    let clearing_window = fixture.store();
    let importing_window = clearing_window.clone();
    let initial = importing_window
        .seed_desktop_completions("local-shell".into(), vec!["echo imported".into()])
        .unwrap();
    assert_eq!(initial.completion_history.len(), 1);
    let repeated = importing_window
        .seed_desktop_completions("local-shell".into(), vec!["echo imported".into()])
        .unwrap();
    assert_eq!(repeated.completion_history[0].frequency, 1);

    clearing_window.edit_desktop_commands(true, |rows, frequencies| {
        rows.clear();
        frequencies.clear();
    }).unwrap();
    clearing_window.edit_desktop_commands(false, |_, frequencies| {
        crate::completion_history::record(frequencies, "echo current", "local-shell", "linux", 1);
    }).unwrap();
    let after = importing_window
        .seed_desktop_completions("another-host".into(), vec!["echo stale".into()])
        .unwrap();
    assert!(after.completion_history_cleared);
    assert_eq!(after.completion_history.len(), 1);
    assert_eq!(after.completion_history[0].command, "echo current");
    assert!(!after.completion_seeded_hosts.iter().any(|id| id == "another-host"));
    let persisted = clearing_window.load_snapshot().unwrap();
    assert_eq!(persisted.completion_history, after.completion_history);
}

#[test]
fn closing_chat_scope_keeps_other_pointers_and_skips_redundant_writes() {
    const POINTERS: &str = "netcatty_ai_active_session_map_v1";
    const REVISION: &str = "netcatty_settings_revision_v1";
    let fixture = SeedFixture::new(&[
        (POINTERS, r#"{"terminal:closed":"chat-a","terminal:open":"chat-b","workspace:other":null}"#),
        (REVISION, "7"),
    ]);
    let store = fixture.store();
    let desktop = store.desktop.as_ref().unwrap();

    for _ in 0..2 {
        desktop.edit_chat_pointers(|pointers| {
            pointers.remove("terminal:closed");
        }).unwrap();
    }

    let raw = desktop.db.read(POINTERS).unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&raw).unwrap(), json!({
        "terminal:open": "chat-b",
        "workspace:other": null,
    }));
    assert_eq!(desktop.db.read(REVISION).unwrap().as_deref(), Some("8"));
}

#[test]
fn connection_edits_preserve_other_windows_history_and_opaque_rows() {
    let hosts = r#"[{"id":"h","label":"Lab","hostname":"lab.invalid","username":"u","protocol":"ssh"}]"#;
    let logs = r#"[ {"id":"old","hostId":"h","hostLabel":"Lab","hostname":"lab.invalid","username":"u","protocol":"ssh","startTime":1,"localUsername":"u","localHostname":"local","saved":true,"terminalData":"inline","future":7}, {"opaque":1} ]"#;
    let fixture = SeedFixture::new(&[
        ("netcatty_hosts_v1", hosts),
        ("netcatty_connection_logs_v1", logs),
        ("netcatty_shell_history_v1", "[ {} ]"),
    ]);
    let store = fixture.store();
    let db = &store.desktop.as_ref().unwrap().db;
    store.edit_hosts(|rows| rows[0].last_connected_at = Some(42)).unwrap();
    assert_eq!(db.read("netcatty_connection_logs_v1").unwrap().as_deref(), Some(logs));
    let marked = db.read("netcatty_hosts_v1").unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&marked).unwrap()[0]["lastConnectedAt"], 42);
    store.edit_connection_logs(|rows| {
        let mut added = rows[0].clone();
        added.id = "new".into();
        added.terminal_data = None;
        rows.insert(0, added);
        Ok(())
    }).unwrap();
    assert_eq!(db.read("netcatty_hosts_v1").unwrap(), Some(marked));
    assert_eq!(db.read("netcatty_shell_history_v1").unwrap().as_deref(), Some("[ {} ]"));
    let raw = db.read("netcatty_connection_logs_v1").unwrap().unwrap();
    let rows: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(rows[0]["id"], "new");
    assert_eq!(rows[1]["terminalData"], "inline");
    assert_eq!(rows[1]["future"], 7);
    assert_eq!(rows[2], json!({"opaque":1}));
    store.edit_desktop_commands(false, |commands, _| {
        commands.push(serde_json::from_value(json!({"id":"cmd","hostId":"h","hostLabel":"Lab",
            "sessionId":"session","command":"pwd","timestamp":3})).unwrap());
    }).unwrap();
    assert_eq!(db.read("netcatty_connection_logs_v1").unwrap(), Some(raw));
    assert_eq!(store.load_snapshot().unwrap().shell_history[0].command, "pwd");
}

#[test]
fn installed_agent_uses_only_matching_local_probe() {
    let mut raw = json!({"id":"discovered_codex","sdkBackend":"codex","enabled":true,
        "commandSource":"manual","available":true,"cliVersion":"untrusted"});
    let root = std::env::temp_dir();
    raw["command"] = json!(root.join("codex"));
    let fixture = SeedFixture::new(&[(chat::AGENTS, &json!([raw]).to_string())]);
    let store = fixture.store();
    let data = store.desktop.as_ref().unwrap();
    let read = || {
        let mut env = SettingsDiskEnvelope::default();
        let reader = SettingsReader { desktop: data, cursor: data.db.startup().unwrap() };
        chat::seed(&reader, &mut env).unwrap();
        env.settings.ai.extras["externalAgents"][0].clone()
    };
    assert_eq!(read()["available"], false);
    raw["cliVersion"] = json!("1.2.3");
    data.record_agent_probe(&raw);
    assert_eq!(read()["available"], true);
    assert_eq!(read()["command"], raw["command"]);
    assert_eq!(read()["cliVersion"], "1.2.3");
    for (field, value) in [("enabled", json!(false)), ("available", json!(false)), ("commandSource", json!("auto"))] {
        let mut edited = raw.clone();
        edited[field] = value;
        data.db.commit(&[(chat::AGENTS, Some(json!([edited]).to_string()))]).unwrap();
        assert!(!crate::models::settings::AiSettings::agent_available(&read()));
    }
    raw["command"] = json!(root.join("other"));
    data.db.commit(&[(chat::AGENTS, Some(json!([raw]).to_string()))]).unwrap();
    assert_eq!(read()["available"], false);
}

#[test]
fn explicitly_checked_manual_agent_survives_reopen_on_its_device() {
    let fixture = SeedFixture::new(&[]);
    let executable = fixture.0.join("custom-agent.exe");
    fs::write(&executable, b"checked agent").unwrap();
    let row = json!({
        "id": "discovered_claude",
        "sdkBackend": "claude",
        "enabled": true,
        "command": executable,
        "commandSource": "manual",
        "available": true,
        "cliVersion": "1.2.3",
    });
    fixture.db().commit(&[(chat::AGENTS, Some(json!([row]).to_string()))]).unwrap();

    let device = Arc::new(MemorySecretStore::default());
    let open = |secrets: Arc<MemorySecretStore>| {
        Desktop::open(fixture.0.clone(), &fixture.0, secrets.clone(), secrets)
            .unwrap()
            .unwrap()
    };
    let read = |desktop: &Desktop| {
        let mut env = SettingsDiskEnvelope::default();
        chat::seed(desktop, &mut env).unwrap();
        env
    };
    {
        let desktop = open(device.clone());
        assert_eq!(read(&desktop).local_ui["electronAgentPathDrafts"]["claude"], row["command"]);
        desktop.record_agent_probe(&row);
        assert!(read(&desktop).local_ui.get("electronAgentPathDrafts").is_none());
    }
    {
        let desktop = open(device.clone());
        assert_eq!(desktop.verified_agent_version(&row).unwrap(), None);
        desktop.remember_manual_agent_check(&row).unwrap();
    }
    {
        let desktop = open(Arc::new(MemorySecretStore::default()));
        assert_eq!(desktop.verified_agent_version(&row).unwrap(), None);
        desktop.other.set_secret("manual-agent-approval/discovered_claude", "{").unwrap();
        assert!(matches!(chat::seed(desktop.as_ref(), &mut SettingsDiskEnvelope::default()),
            Err(DomainError::SecretStore(_))));
    }
    let desktop = open(device.clone());
    let preferences = read(&desktop);
    let restored = &preferences.settings.ai.extras["externalAgents"][0];
    assert!(crate::models::settings::AiSettings::agent_available(restored));
    assert_eq!(restored["cliVersion"], "1.2.3");
    assert!(preferences.local_ui.get("electronAgentPathDrafts").is_none());
    assert_eq!(desktop.verified_agent_version(&row).unwrap(), Some("1.2.3".into()));
    let mut changed_path = row.clone();
    changed_path["command"] = json!(fixture.0.join("other.exe"));
    assert_eq!(desktop.verified_agent_version(&changed_path).unwrap(), None);

    fs::write(&executable, b"replacement agent binary").unwrap();
    assert_eq!(desktop.verified_agent_version(&row).unwrap(), None);
    desktop.remember_manual_agent_check(&row).unwrap();
    let mut reset = row.clone();
    reset["commandSource"] = json!("auto");
    desktop.record_agent_probe(&reset);
    desktop.remember_manual_agent_check(&reset).unwrap();
    drop(desktop);
    assert_eq!(open(device).verified_agent_version(&row).unwrap(), None);
}

#[cfg(windows)]
#[test]
fn manual_codex_check_tracks_the_native_launcher_behind_the_script() {
    let fixture = SeedFixture::new(&[]);
    let package = fixture.0.join("node_modules/@openai/codex");
    let script = package.join("bin/codex.js");
    let target = if cfg!(target_arch = "aarch64") { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" };
    let launcher = package.join("vendor").join(target).join("bin/codex.exe");
    for path in [&script, &launcher] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"checked").unwrap();
    }
    let row = json!({
        "id":"discovered_codex", "sdkBackend":"codex", "command":script,
        "commandSource":"manual", "available":true, "enabled":true, "cliVersion":"1.2.3"
    });
    let store = fixture.store();
    let desktop = store.desktop.as_ref().unwrap();
    desktop.remember_manual_agent_check(&row).unwrap();
    assert_eq!(desktop.verified_agent_version(&row).unwrap().as_deref(), Some("1.2.3"));
    fs::write(launcher, b"replaced launcher").unwrap();
    assert_eq!(desktop.verified_agent_version(&row).unwrap(), None);
}

pub(super) struct SeedFixture(pub(super) PathBuf);

impl SeedFixture {
    pub(super) fn new(values: &[(&str, &str)]) -> Self {
        let root = db::fixture_temp_dir().join(format!("netcatty-seed-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        db::install_fixture(&fixture.0, values);
        fixture
    }

    fn db(&self) -> Db {
        Db::open(&self.0).unwrap()
    }

    pub(super) fn store(&self) -> FileVaultStore {
        let root_dir = self.0.join("native");
        let memory = Arc::new(MemorySecretStore::default());
        let desktop = Desktop::open(self.0.clone(), &root_dir, memory.clone(), memory)
            .unwrap()
            .unwrap();
        FileVaultStore {
            desktop: Some(desktop),
            root_dir,
            device: None,
        }
    }
}

impl Drop for SeedFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn managed_ssh_sources_and_host_links_round_trip_in_same_desktop_batch() {
    let key = "netcatty_managed_sources_v1";
    let source = json!([{"id":"selected","type":"ssh_config","filePath":"/synthetic/config",
        "groupName":"Team/Ops","lastSyncedAt":123,"lastFileHash":"opaque","future":[4]}]);
    let fixture = SeedFixture::new(&[
        (key, &source.to_string()),
        ("netcatty_hosts_v1", r#"[{"id":"a","label":"alpha","hostname":"alpha.invalid","group":"Team/Ops","managedSourceId":"selected"}]"#),
    ]);
    {
        let store = fixture.store();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.extras["managedSources"],source);
        snapshot.payload.extras.get_mut("managedSources").unwrap()[0]["groupName"] = "Work/Ops".into();
        snapshot.payload.hosts[0].group = Some("Work/Ops".into());
        store.save_snapshot(&snapshot).unwrap();
    }
    let read = |name| {
        serde_json::from_str::<Value>(&fixture.db().read(name).unwrap().unwrap()).unwrap()
    };
    let mut expected = source;
    expected[0]["groupName"] = "Work/Ops".into();
    assert_eq!(read(key),expected);
    assert_eq!(read("netcatty_hosts_v1")[0]["group"],"Work/Ops");
    {
        let store = fixture.store();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts[0].managed_source_id.as_deref(), Some("selected"));
        snapshot.payload.extras.insert("managedSources".into(),json!([]));
        snapshot.payload.hosts[0].managed_source_id = None;
        store.save_snapshot(&snapshot).unwrap();
    }
    assert_eq!(read(key),json!([]));
    assert!(read("netcatty_hosts_v1")[0].get("managedSourceId").is_none());
    assert_eq!(fixture.store().load_snapshot().unwrap().payload.extras["managedSources"], json!([]));
}

#[test]
fn missing_desktop_managed_ssh_key_never_publishes_stale_sidecar_paths() {
    let fixture = SeedFixture::new(&[("netcatty_hosts_v1", "[]")]);
    let store = fixture.store();
    let mut sidecar = VaultSnapshot::default();
    sidecar.payload.extras.insert("managedSources".into(),json!([{"id":"other","filePath":"/never/open"}]));
    fs::write(fixture.0.join("native/desktop-state.json"),serde_json::to_vec(&sidecar).unwrap()).unwrap();
    let snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.extras["managedSources"],json!([]));
    store.save_snapshot(&snapshot).unwrap();
    drop(store);
    assert!(fixture.db().read("netcatty_managed_sources_v1").unwrap().is_none());
}

#[test]
fn desktop_session_preserves_omissions_only_for_the_same_session_and_host() {
    let raw = json!({"version":1,"savedAt":1,"sessions":[
        {"id":"a","hostId":"h"}, {"id":"b","hostId":"h","protocol":"local","localStartDir":"/b"}
    ]});
    let fixture = SeedFixture::new(&[(SESSION_RESTORE, &raw.to_string())]);
    let db = fixture.db();
    let read = || serde_json::from_str::<Value>(&db.read(SESSION_RESTORE).unwrap().unwrap()).unwrap();
    let mut next = raw.clone();
    next["savedAt"] = 2.into();
    next["sessions"][0]["protocol"] = "local".into();
    next["sessions"][0]["localStartDir"] = "/default".into();
    db.save_session_restore(Some(next.clone())).unwrap();
    assert_eq!(read(), raw);
    next["sessions"][1]["localStartDir"] = "/edited".into();
    next["sessions"].as_array_mut().unwrap().push(json!({"id":"c","hostId":"h","protocol":"ssh"}));
    db.save_session_restore(Some(next.clone())).unwrap();
    let mut expected = next.clone();
    expected["sessions"][0] = raw["sessions"][0].clone();
    assert_eq!(read(), expected);
    next["sessions"][0]["hostId"] = "another".into();
    db.save_session_restore(Some(next.clone())).unwrap();
    assert_eq!(read(), next);
    db.save_session_restore(None).unwrap();
    assert_eq!(db.read(SESSION_RESTORE).unwrap(), None);
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn recovery_keeps_valid_settings_but_never_rebinds_an_orphaned_command() {
    let fixture = SeedFixture::new(&[
        ("netcatty_theme_v1", "light"),
        ("netcatty_term_font_size_v1", "17|123|device"),
        ("netcatty_startup_landing_v1", "local-terminal"),
        ("netcatty_ai_permission_mode_v1", "auto"),
        ("netcatty_ai_command_blocklist_v1", r#"["blocked",false]"#),
        ("netcatty_term_settings_v1", r#"{
            "copyOnSelect":true,"verifyHostKeys":"false","osc52Clipboard":true,
            "localShellArgs":["-c","not-a-command"],"sshAutoReconnectEnabled":1,
            "keywordHighlightRules":[null,{"id":"example","label":"ok","patterns":["ok"],"color":"red","enabled":true}]
        }"#),
    ]);
    let mut partial = false;
    let db = fixture.db();
    let initial = FileVaultStore::recover_preferences(&db, &fixture.0, &mut partial).unwrap();
    assert!(partial);
    let settings = &initial.settings;
    assert_eq!(settings.theme, "light");
    assert_eq!(settings.terminal_font_size, 17.);
    assert_eq!(settings.ai.global_permission_mode, "observer");
    assert_eq!(settings.ai.command_blocklist.as_ref().unwrap(), &["blocked"]);
    assert_eq!(settings.extras["systemPrefs"]["startupLanding"], "vault");
    let terminal = &settings.terminal_settings;
    assert!(terminal.copy_on_select && terminal.verify_host_keys);
    assert!(!terminal.ssh_auto_reconnect_enabled);
    assert_eq!(terminal.osc52_clipboard, "off");
    assert!(terminal.local_shell_args.is_empty());
    assert_eq!(terminal.keyword_highlight_rules.len(), 1);
    assert_eq!(terminal.keyword_highlight_rules[0].id, "example");
    // A filesystem error probing retention must still reach the caller.
    let invalid_path = fixture.0.join("invalid\0path");
    assert!(FileVaultStore::recover_preferences(&db, &invalid_path, &mut partial).is_err());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn undecodable_chromium_value_is_isolated_only_for_snapshot_recovery() {
    let privacy = "netcatty_ai_privacy_v1";
    let encoding = "netcatty_terminal_encoding_by_host_v1:lab";
    let tip = "netcatty_network_device_suggest_handled_v1:lab";
    let fixture = SeedFixture::new(&[
        (privacy, "broken-policy"), (encoding, "broken-encoding"), (tip, "true"),
        (hosts::PROXY, "broken-proxy"), ("netcatty_theme_v1", "dark"),
        ("netcatty_ai_external_mcp_redaction_v1", r#"{"enabled":false}"#),
    ]);
    // Corrupt only the Chromium string tag, not the LevelDB record's CRC.
    let log = fs::read_dir(fixture.0.join("Local Storage/leveldb")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|s| s == "log")).unwrap();
    let mut bytes = fs::read(&log).unwrap();
    for marker in ["broken-policy", "broken-encoding", "broken-proxy"] {
        let pos = bytes.windows(marker.len()).position(|w| w == marker.as_bytes()).unwrap();
        bytes[pos - 1] = 3;
    }
    test_db::write_private_file(&log, &test_db::fragment(&bytes[7..]));
    let db = fixture.db();
    assert!(FileVaultStore::standalone_preferences(&db, &fixture.0).is_err());
    let mut partial = false;
    let mut initial = FileVaultStore::recover_preferences(&db, &fixture.0, &mut partial).unwrap();
    assert!(partial && db.read(hosts::PROXY).is_err());
    assert!(!initial.local_ui.contains_key("explicitCloudPreferences"));
    assert_eq!(initial.settings.theme, "dark");
    assert!(crate::ai_privacy::AiPrivacyConfig::parse(initial.local_ui[privacy].clone()).is_err());
    partial = false;
    let host = crate::models::Host { id: "lab".into(), ..Default::default() };
    terminal::recover_host_preferences(&db, &[host], &mut initial, &mut partial).unwrap();
    assert!(partial);
    assert_eq!(initial.local_ui[tip], true);
    assert!(!initial.local_ui.contains_key("netcatty_terminal_encoding_by_host_v1"));
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn live_history_preserves_valid_siblings_of_malformed_records() {
    let fixture = SeedFixture::new(&[
        ("netcatty_connection_logs_v1", r#"[false,{
            "id":"log","hostId":"h","hostLabel":"host","hostname":"host.invalid",
            "username":"u","protocol":"ssh","startTime":1,"saved":true,
            "localUsername":"x","localHostname":"y","terminalData":42,"endTime":[],
            "remoteDesktopMeta":{"monitorCount":999,"securityLabel":"TLS"},
            "remoteDesktopEvents":[null,{"id":"e","kind":"connected","timestamp":1,"summary":"ok","detail":42}]
        }]"#),
        ("netcatty_connection_log_terminal_data_v1", r#"{"log":"replay"}"#),
        ("netcatty_shell_history_v1", r#"[{}, {"id":"s","command":"ls","hostId":"h","hostLabel":"host","sessionId":"t","timestamp":1}]"#),
    ]);
    let secrets = Arc::new(ProfileSecrets::current("test"));
    let data = Desktop::open(fixture.0.clone(), &fixture.0, secrets.clone(), secrets).unwrap().unwrap();
    let mut doc = serde_json::to_value(VaultSnapshot::default()).unwrap();
    data.read_history(&mut doc).unwrap();
    assert!(data.incomplete.load(std::sync::atomic::Ordering::Acquire));
    let snapshot: VaultSnapshot = serde_json::from_value(doc).unwrap();
    assert_eq!(snapshot.shell_history.len(), 1);
    assert_eq!(snapshot.connection_logs.len(), 1);
    let log = &snapshot.connection_logs[0];
    assert!(log.terminal_data.is_none());
    assert_eq!(log.remote_desktop_meta.as_ref().unwrap().security_label.as_deref(), Some("TLS"));
    assert_eq!(log.remote_desktop_events.as_ref().unwrap().len(), 1);
}

#[test]
fn known_host_history_survives_unrelated_edits_without_blocking_sync() {
    let key = "netcatty_known_hosts_v1";
    let pin = |id, hostname, public_key| json!({
        "id":id,"hostname":hostname,"port":2222,"keyType":"ssh-ed25519",
        "publicKey":public_key,"discoveredAt":10
    });
    let pins = json!([pin("a", "same", "A"), pin("b", "same", "A"),
        pin("c", "conflict", "A"), pin("d", "conflict", "B"),
        pin("e", "(hashed)", "A"), pin("f", "(hashed)", "B"), pin("g", "normal", "C")]);
    let fixture = SeedFixture::new(&[(key, &pins.to_string())]);
    let open = || {
        let secrets = Arc::new(MemorySecretStore::default());
        Desktop::mount(fixture.0.clone(), secrets.clone(), secrets).unwrap()
    };
    let data = open();
    assert!(!data.incomplete_outside_hosts.load(std::sync::atomic::Ordering::Acquire));
    let mut doc = data.installed_doc().unwrap();
    let rows = doc["payload"]["knownHosts"].as_array_mut().unwrap();
    assert_eq!(rows.len(), 7);
    rows.retain(|row| row["id"] != "g");
    data.save(doc).unwrap();
    drop(data);
    let reopened = open();
    let raw: Value = serde_json::from_str(&reopened.db.read(key).unwrap().unwrap()).unwrap();
    assert_eq!(raw.as_array().unwrap(), &pins.as_array().unwrap()[..6]);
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
fn desktop_sftp_reads_device_options_without_transfer_pool_ttl() {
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
            "downloadDir":download_dir, "defaultOpener":"Built-in Editor"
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
#[cfg(target_os = "macos")]
fn desktop_sync_rejects_cached_webdav_key_after_keychain_loss() {
    let fixture = SeedFixture::new(&[]);
    let memory = Arc::new(MemorySecretStore::default());
    memory.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "original").unwrap();
    let sync = sync_handoff::DesktopSync(Desktop::mount(fixture.0.clone(), memory.clone(), memory.clone()).unwrap());
    let row = |password| Some(json!({"config":{"password":password}}));
    sync.save_connection("webdav", None, row("first")).unwrap();
    let slot = sync.connections()[0].1.clone();
    memory.delete_secret(ELECTRON_KEYCHAIN_ACCOUNT).unwrap();
    for key in [None, Some("different")] {
        if let Some(value) = key {
            memory.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, value).unwrap();
        }
        assert_eq!(sync.0.fields.protection_available(true), Some(false));
        assert!(sync.save_connection("webdav", Some(&slot), row("second")).is_err());
        assert_eq!(sync.connections()[0].1, slot);
    }
    memory.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "original").unwrap();
    sync.save_connection("webdav", Some(&slot), row("second")).unwrap();
}

#[test]
#[cfg(windows)]
fn desktop_sync_updates_webdav_metadata_without_resealing_a_working_password() {
    use crate::models::SyncStorageKeys as Keys;
    let password = "synthetic-webdav-password";
    let sealed = windows_io::legacy_password_fixture(password);
    let mut row = json!({
        "provider": "webdav", "status": "connected", "resourceId": "/netcatty-vault.json",
        "account": {"id": "example.invalid", "name": "alice@example.invalid"},
        "config": {
            "endpoint": "https://example.invalid/dav",
            "authType": "basic",
            "username": "alice",
            "password": sealed
        }
    });
    let fixture = SeedFixture::new(&[(Keys::PROVIDER_WEBDAV, &row.to_string())]);
    fs::write(
        fixture.0.join("Local State"),
        br#"{"os_crypt":{"encrypted_key":"RFBBUEk="}}"#,
    ).unwrap();
    let store = fixture.store();
    let sync = sync_handoff::DesktopSync(store.desktop.as_ref().unwrap().clone());
    let slot = sync.connections()[0].1.clone();
    assert_eq!(sync.login(&slot).unwrap().webdav_password.unwrap().as_str(), password);
    assert!(sync.0.fields.seal(password).is_err());

    row["config"]["password"] = password.into();
    row["lastSyncVersion"] = 7.into();
    assert_eq!(sync.active_webdav_slot(&row).as_ref(), Some(&slot));
    sync.save_connection("webdav", Some(&slot), Some(row.clone())).unwrap();
    let raw = sync.0.db.read(Keys::PROVIDER_WEBDAV).unwrap().unwrap();
    let saved: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(saved["lastSyncVersion"], 7);
    assert_eq!(saved["config"]["password"], sealed);

    let updated_slot = sync.connections()[0].1.clone();
    for (field, value) in [
        ("password", "changed-password"),
        ("endpoint", "https://example.invalid/another-folder"),
    ] {
        let mut edited = row.clone();
        edited["config"][field] = value.into();
        assert!(sync.active_webdav_slot(&edited).is_none());
        assert!(sync.save_connection("webdav", Some(&updated_slot), Some(edited)).is_err());
        assert_eq!(sync.connections()[0].1, updated_slot);
    }
    assert_eq!(sync.login(&updated_slot).unwrap().webdav_password.unwrap().as_str(), password);

    // An explicitly connected HTTP session can transfer, but cannot restore.
    row["config"]["endpoint"] = "http://example.invalid/dav".into();
    row["config"]["allowInsecure"] = true.into();
    let mut http = row.clone();
    http["config"]["password"] = sealed.into();
    sync.0.db.commit(&[(Keys::PROVIDER_WEBDAV, Some(http.to_string()))]).unwrap();
    let active = sync.active_webdav_slot(&row).unwrap();
    assert!(sync.login(&active).is_err());
    assert!(sync.save_connection("webdav", Some(&updated_slot), Some(row.clone())).is_err());
    sync.save_connection("webdav", Some(&active), Some(row)).unwrap();
}

#[test]
fn desktop_sync_reopens_the_current_account_and_respects_disconnect() {
    use crate::models::SyncStorageKeys as Keys;
    let fixture = SeedFixture::new(&[
        (Keys::PROVIDER_WEBDAV, r#"{"provider":"webdav","status":"syncing","resourceId":"/netcatty-vault.json","account":{"id":"example.invalid","name":"alice@example.invalid"},"config":{"endpoint":"https://example.invalid/dav","username":"alice","authType":"basic","password":"enc:v1:broken"}}"#),
        (Keys::SYNC_PREFERENCES, r#"{"autoSync":false,"syncStrategy":"preferCloud"}"#),
        (Keys::SYNC_CONFIG, r#"{"autoSync":true,"syncStrategy":"preferLocal"}"#),
        ("netcatty_cloud_sync_ai_sessions_v1", r#"{"enabled":true}"#),
    ]);
    let reopen = || {
        let memory = Arc::new(MemorySecretStore::default());
        sync_handoff::DesktopSync(Desktop::mount(fixture.0.clone(), memory.clone(), memory).unwrap())
    };
    let sync = reopen();
    let rows = sync.connections();
    assert_eq!(rows.len(), 1);
    let (provider, slot, row) = &rows[0];
    assert_eq!(*provider, "webdav");
    assert_eq!(row["account"]["id"], "example.invalid");
    assert!(row.get("config").is_none());
    assert!(sync.login(slot).unwrap().webdav_password.is_none());
    for expected in [Some(slot.as_str()), None] {
        assert!(sync.save_connection(provider, expected, Some(json!({"config":{}}))).is_err());
        assert_eq!(sync.connections()[0].1, *slot);
    }
    sync.save_connection(provider, Some(slot), None).unwrap();
    drop(sync);

    let sync = reopen();
    assert!(sync.connections().is_empty());
    assert!(sync.login(slot).is_err());
    assert!(sync.save_connection(provider, Some(slot), Some(json!({}))).is_err());
    assert!(sync.connections().is_empty());
    let prefs = sync.prefs();
    assert_eq!(prefs["autoSyncEnabled"], false);
    assert_eq!(prefs["syncStrategy"], "preferCloud");
    assert_eq!(prefs["chatHistory"], true);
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
    assert!(ai.command_blocklist.is_none());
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
        preferences::seed_local_ui(&db, &mut initial).unwrap();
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
fn desktop_mcp_http_requires_explicit_device_grants_and_valid_bind() {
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
        assert!(!initial.settings.external_mcp_enabled);
        let value = &initial.local_ui["netcatty_ai_external_mcp_http"];
        if valid {
            assert_eq!(value, &json!({"enabled":true,"allowCustomBind":true,"listenAddress":"::","clientHost":"fe80::42%en0"}));
        } else {
            assert_eq!(value, &json!({"enabled":false,"allowCustomBind":false}));
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_label_edits_preserve_unread_passwords_without_exposing_them() {
    let key = "netcatty_hosts_v1";
    let passwords = ["synthetic-plain", "enc:v1:broken", "enc:v1:djEweHh4eHh4eHh4eHh4eHh4eA=="];
    let hosts: Vec<_> = passwords.iter().enumerate().map(|(i, value)| json!({
        "id":format!("h{i}"), "label":"before", "hostname":"fixture.invalid",
        "authMethod":"password", "savePassword":true, "password":value
    })).collect();
    let fixture = SeedFixture::new(&[(key, &json!(hosts).to_string())]);
    let secrets = Arc::new(MemorySecretStore::default());
    let data = Desktop::mount(fixture.0.clone(), secrets.clone(), secrets).unwrap();
    let mut doc = data.installed_doc().unwrap();
    let rows = doc["payload"]["hosts"].as_array_mut().unwrap();
    assert_eq!(rows.len(), hosts.len());
    for row in rows {
        let id = row["id"].as_str().unwrap();
        assert!(row["password"].is_null());
        assert!(!matches!(data.get_secret(&format!("host:password:{id}")), Ok(Some(_))));
        row["label"] = "after".into();
    }
    data.save(doc).unwrap();
    drop(data);
    let saved: Vec<Value> = serde_json::from_str(&fixture.db().read(key).unwrap().unwrap()).unwrap();
    assert_eq!(saved.len(), hosts.len());
    for original in hosts {
        let row = saved.iter().find(|r| r["id"] == original["id"]).unwrap();
        assert_eq!(row["label"], "after");
        assert!(row["password"] == original["password"]);
        assert!(row.get("gpuiHostPassword").is_none());
    }
}
