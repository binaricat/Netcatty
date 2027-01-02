use super::*;
use super::seed_tests::SeedFixture as Fixture;
use std::sync::atomic::{AtomicUsize, Ordering};

mod keychain;

struct CountStore(AtomicUsize);
impl SecretStore for CountStore {
    fn get_secret(&self, name: &str) -> Result<Option<String>, DomainError> {
        assert_eq!(name, "netcatty Key");
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some("synthetic-only".into()))
    }
    fn set_secret(&self, _: &str, _: &str) -> Result<(), DomainError> {
        panic!("must not replace the original key")
    }
    fn delete_secret(&self, _: &str) -> Result<(), DomainError> {
        panic!("must not delete the original key")
    }
}

#[test]
fn one_authorization_per_profile_and_no_plaintext_fallback() {
    let store = Arc::new(CountStore(AtomicUsize::new(0)));
    let fields = Fields::new(store.clone());
    let encoded = fields.seal("测试 secret").unwrap();
    for _ in 0..100 {
        assert_eq!(fields.open(&encoded).unwrap(), "测试 secret");
    }
    assert_eq!(store.0.load(Ordering::SeqCst), 1);
    assert!(fields.open("enc:v1:broken").is_err());
    assert!(fields.open("enc:v2:unknown").is_err());
    let other = Arc::new(MemorySecretStore::default());
    other.set_secret("Netcatty", "synthetic-only").unwrap();
    let missing = Fields::new(other);
    assert!(missing.open(&encoded).is_err());
    assert!(missing.seal("example").is_err());
}

#[test]
fn electron_keychain_account_must_match_real_generic_password_item() {
    // Real signed Electron v1.2.4 creates service "netcatty Safe Storage",
    // account "netcatty Key". The bare package-name account is a different item.
    let correct = Arc::new(MemorySecretStore::default());
    correct.set_secret("netcatty Key", "synthetic-only").unwrap();
    let sealed = Fields::new(correct.clone()).seal("fixture credential").unwrap();
    assert_eq!(Fields::new(correct).open(&sealed).unwrap(), "fixture credential");

    let wrong = Arc::new(MemorySecretStore::default());
    for account in ["netcatty", "Netcatty Key", "Electron Key"] {
        wrong.set_secret(account, "synthetic-only").unwrap();
    }
    let fields = Fields::new(wrong);
    assert!(fields.open(&sealed).is_err());
    assert!(fields.seal("fixture credential").is_err());
}

#[test]
fn preserves_unknown_fields_and_absence_of_defaults() {
    let raw =
        json!([{"id":"h","label":"before","hostname":"example.invalid","extra":{"nested":12}}]);
    let model: SyncPayload = serde_json::from_value(json!({"hosts":raw})).unwrap();
    let mut output = serde_json::to_value(model).unwrap()["hosts"].clone();
    let visible = output.clone();
    output[0]["label"] = "after".into();
    records::preserve(&raw, &visible, "hosts", &mut output).unwrap();
    let mut expected = raw;
    expected[0]["label"] = "after".into();
    assert_eq!(output, expected);
}

#[test]
fn interrupted_apply_blocks_attachment_until_electron_clears_it() {
    let raw = r#"{"startedAt":123,"protectiveBackupId":"备份"}"#;
    let f = Fixture::new(&[(APPLY_IN_PROGRESS, raw), ("netcatty_notes_v1", "[]")]);
    let local = f.0.join("native");
    let memory = Arc::new(CountStore(AtomicUsize::new(0)));
    assert!(matches!(
        Desktop::open(f.0.clone(), &local, memory.clone(), memory.clone()),
        Err(DomainError::InterruptedVaultApply)
    ));
    assert_eq!(memory.0.load(Ordering::SeqCst), 0);
    assert!(!local.exists());
    let db = Db::open(&f.0).unwrap();
    assert_eq!(db.read(APPLY_IN_PROGRESS).unwrap().as_deref(), Some(raw));
    db.commit(&[(APPLY_IN_PROGRESS, None)]).unwrap();
    drop(db);
    assert!(f.store().load_snapshot().unwrap().payload.notes.is_empty());
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn only_an_empty_global_bookmark_array_marks_a_clear() {
    for raw in [None, Some("null"), Some("[{}]"), Some("[ ]")] {
        let mut records = vec![("netcatty_sftp_local_bookmarks_v1", "[]")];
        if let Some(value) = raw {
            records.push(("netcatty_sftp_global_bookmarks_v1", value));
        }
        let f = Fixture::new(&records);
        fs::write(f.0.join("fixture-only"), b"Netcatty").unwrap();
        let _store = FileVaultStore::desktop_fixture(&f.0, f.0.clone(), true).unwrap();
        let fields = FileVaultStore::desktop_explicit_preferences(&f.0).unwrap();
        assert_eq!(fields.contains("sftpGlobalBookmarks"), raw == Some("[ ]"), "{raw:?}");
    }
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn installed_agent_probe_survives_settings_reopen_but_not_profile_restart() {
    let raw = json!([{"id":"discovered_codex","sdkBackend":"codex","enabled":true,
        "commandSource":"auto","command":"codex","available":true}]);
    let f = Fixture::new(&[(chat::AGENTS, &raw.to_string())]);
    fs::write(f.0.join("fixture-only"), b"Netcatty").unwrap();
    let open = || FileVaultStore::desktop_fixture(&f.0, f.0.clone(), true).unwrap();
    let read = || {
        let mut env = SettingsDiskEnvelope::default();
        FileVaultStore::seed_desktop_preferences(&f.0, &mut env).unwrap();
        env
    };
    let store = open();
    let exe = f.0.join("fixture-cli");
    fs::write(&exe, b"fixture").unwrap();
    for source in ["auto", "manual"] {
        let before = read();
        let mut after = before.clone();
        let row = &mut after.settings.ai.extras.get_mut("externalAgents").unwrap()[0];
        row["commandSource"] = json!(source);
        row["command"] = json!(exe);
        row["cliVersion"] = json!("1.2.3");
        row["available"] = json!(true);
        let checked = row.clone();
        FileVaultStore::save_desktop_preferences(&f.0, &before, &after).unwrap();
        FileVaultStore::record_agent_probe(&f.0, &checked);
        let refreshed = read();
        let agent = &refreshed.settings.ai.extras["externalAgents"][0];
        assert!(crate::models::settings::AiSettings::agent_available(agent));
        assert_eq!(agent["command"], json!(exe));
        assert_eq!(agent["cliVersion"], "1.2.3");
        assert!(refreshed.local_ui.get("electronAgentPathDrafts").is_none());
    }
    drop(store);
    let _store = open();
    let initial = read();
    assert_eq!(initial.settings.ai.extras["externalAgents"][0]["available"], false);
    assert_eq!(initial.local_ui["electronAgentPathDrafts"]["codex"], json!(exe));
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn installed_agent_edits_preserve_unexposed_fields_and_do_not_activate_manual_paths() {
    let path = std::env::temp_dir().join("fixture-cli");
    let raw = json!([
        {"id":"other","env":{"custom":true}},
        {"id":"discovered_codex","sdkBackend":"codex","enabled":true,"commandSource":"auto",
         "command":"codex","cliPath":"codex","args":["keep"],"future":42}
    ]);
    let f = Fixture::new(&[(chat::AGENTS, &raw.to_string()), ("netcatty_ai_external_mcp_redaction_v1", "{}")]);
    fs::write(f.0.join("fixture-only"), b"Netcatty").unwrap();
    let open = || FileVaultStore::desktop_fixture(&f.0, f.0.clone(), true).unwrap();
    let read = || {
        let mut env = SettingsDiskEnvelope::default();
        FileVaultStore::seed_desktop_preferences(&f.0, &mut env).unwrap();
        env
    };
    let store = open();
    let before = read();
    assert!(!before.local_ui.contains_key("netcatty_ai_external_mcp_redaction_v1"));
    let mut after = before.clone();
    let row = &mut after.settings.ai.extras.get_mut("externalAgents").unwrap()[0];
    row["commandSource"] = json!("manual");
    row["command"] = json!(path);
    FileVaultStore::save_desktop_preferences(&f.0, &before, &after).unwrap();
    drop(store);
    let _store = open();
    let before = read();
    assert_eq!(before.local_ui["electronAgentPathDrafts"]["codex"], json!(path));
    assert_eq!(before.settings.ai.extras["externalAgents"][0]["command"], "");
    let mut after = before.clone();
    after.settings.ai.extras.get_mut("externalAgents").unwrap()[0]["codexRuntime"] = json!("app-server");
    FileVaultStore::save_desktop_preferences(&f.0, &before, &after).unwrap();
    assert_eq!(read().settings.ai.extras["externalAgents"][0]["codexRuntime"], "app-server");
    let saved: Value = serde_json::from_str(&active(&f.0).unwrap().db.read(chat::AGENTS).unwrap().unwrap()).unwrap();
    let mut expected = raw;
    expected[1]["commandSource"] = json!("manual");
    expected[1]["command"] = json!(path);
    expected[1]["cliPath"] = json!(path);
    expected[1]["codexRuntime"] = json!("app-server");
    assert_eq!(saved, expected);
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn installed_preferences_round_trip_through_the_original_electron_records() {
    let viewer = json!({"path": std::env::temp_dir().join("Viewer.app"), "name":"Viewer"});
    let f = Fixture::new(&[
        ("netcatty_sftp_transfer_pool_idle_ttl_ms_v1", "900000"),
        ("netcatty_show_recent_hosts_v1", "true"),
        ("netcatty_close_to_tray_v1", "false"),
        ("netcatty_global_hotkey_enabled_v1", "true"),
        ("netcatty_toggle_window_hotkey_v1", ""),
        ("netcatty.sessionLogApplication", &viewer.to_string()),
        ("netcatty_term_settings_v1", r#"{"future":11,"autoCloseOnExit":false,"rendererType":"webgl","hibernateReplayChunkBytes":8192,"hibernatePreferWasmSerialize":true,"startupCommandDelayMs":0}"#),
        ("netcatty_term_font_size_v1", "17|19|electron"),
        ("netcatty_sftp_file_associations_v1", r#"{"txt":"builtin-editor","x":{"openerType":"future"}}"#),
        ("netcatty_sftp_default_opener_v1", r#"{"openerType":"builtin-editor"}"#),
        ("netcatty_global_default_proxy_profile_v1", "lab"),
    ]);
    fs::write(f.0.join("fixture-only"), b"Netcatty").unwrap();
    let open = || FileVaultStore::desktop_fixture(&f.0, f.0.clone(), true).unwrap();
    let store = open();
    let mut old = SettingsDiskEnvelope::default();
    FileVaultStore::seed_desktop_preferences(&f.0, &mut old).unwrap();
    assert_eq!(old.settings.extras["systemPrefs"]["showTrayIcon"], false);
    assert_eq!(old.settings.extras["systemPrefs"]["globalHotkeyEnabled"], false);
    assert_eq!(old.local_ui["netcatty.sessionLogApplication"]["name"], "Viewer");
    assert_eq!(old.settings.terminal_settings.extras["hibernateReplayChunkBytes"], 8192);
    assert_eq!(old.settings.terminal_settings.extras["hibernatePreferWasmSerialize"], true);
    assert_eq!(old.settings.terminal_settings.startup_command_delay_ms, 0);
    let mut new = old.clone();
    new.settings.show_recent_hosts = false;
    new.local_ui.get_mut("netcatty.sessionLogApplication").unwrap()["name"] = "Edited".into();
    new.settings.terminal_settings.extras.insert("hibernatePreferWasmSerialize".into(), false.into());
    new.settings.ai.global_permission_mode = "observer".into();
    new.settings.ai.command_blocklist = Some(vec!["lab-denied".into()]);
    new.settings.ai.show_terminal_selection_action = false;
    let servers = json!([{"id":"lab","name":"Local","transport":"stdio","command":"fixture",
        "args":["--label", "two words", ""],"enabled":false}]);
    new.settings.ai.extras.insert("mcpServers".into(), servers.clone());
    new.local_ui.insert("cattyReselect".into(), true.into());
    new.local_ui.insert(
        crate::chrome_sizing::UI_CHROME_SIZING_STORAGE_KEY.into(),
        serde_json::to_value(crate::chrome_sizing::UiChromeSizing {
            top_tab_font_size: 16.0,
            top_tab_icon_size: 20.0,
            ..Default::default()
        })
        .unwrap(),
    );
    new.settings.default_proxy_profile_id = None;
    new.settings.terminal_settings.auto_close_on_exit = true;
    new.settings.terminal_font_size = 23.;
    new.settings.extras.insert("sftpExtras".into(), json!({"idleTtl":"Never","defaultOpener":"Ask every time"}));
    new.settings.extras.insert("fileAssociations".into(), json!([{"extension":"rs","opener":"/Applications/Editor.app"}]));
    new.local_ui.insert("netcatty_terminal_encoding_by_host_v1".into(), json!({"netcatty_terminal_encoding_by_host_v1:alpha":"gb18030","netcatty_hosts_v1":"invalid"}));
    assert!(FileVaultStore::save_desktop_preferences(&f.0, &old, &new).unwrap());
    drop(store);
    let _reopened = open();
    let data = active(&f.0).unwrap();
    let read = |name| data.db.read(name).unwrap();
    assert_eq!(read("netcatty_show_recent_hosts_v1").as_deref(), Some("false"));
    assert_eq!(read(hosts::PROXY).as_deref(), Some(""));
    assert_eq!(read("netcatty_ssh_transport_idle_ttl_ms_v1").as_deref(), Some("0"));
    assert_eq!(read("netcatty_sftp_default_opener_v1"), None);
    assert_eq!(read("netcatty_hosts_v1"), None);
    assert_eq!(read("netcatty_terminal_encoding_by_host_v1:alpha").as_deref(), Some("gb18030"));
    assert!(read("netcatty_term_font_size_v1").unwrap().starts_with("23|"));
    let object = |k| serde_json::from_str::<Value>(&read(k).unwrap()).unwrap();
    assert_eq!(object("netcatty_term_settings_v1")["future"], 11);
    let rules = object("netcatty_sftp_file_associations_v1");
    assert!(rules.get("txt").is_none());
    assert_eq!(rules["x"]["openerType"], "future");
    assert_eq!(rules["rs"]["systemApp"]["path"], "/Applications/Editor.app");
    let mut actual = SettingsDiskEnvelope::default();
    FileVaultStore::seed_desktop_preferences(&f.0, &mut actual).unwrap();
    assert!(actual.settings.terminal_settings.auto_close_on_exit);
    assert_eq!(actual.settings.terminal_settings.extras["rendererType"], "webgl");
    assert_eq!(actual.settings.terminal_settings.extras["hibernatePreferWasmSerialize"], false);
    assert_eq!(actual.local_ui["netcatty.sessionLogApplication"]["name"], "Edited");
    assert_eq!(read("netcatty_show_tray_icon_v1"), None);
    assert_eq!(read("netcatty_toggle_window_hotkey_v1").as_deref(), Some(""));
    assert_eq!(read("netcatty_global_hotkey_enabled_v1").as_deref(), Some("true"));
    assert_eq!(read("netcatty_term_auto_close_exit_migrated_v1"), None);
    assert_eq!(actual.settings.ai.global_permission_mode, "observer");
    assert_eq!(actual.settings.ai.command_blocklist.as_ref().unwrap(), &["lab-denied"]);
    assert!(!actual.settings.ai.show_terminal_selection_action);
    assert_eq!(actual.settings.ai.extras.get("mcpServers"), Some(&servers));
    assert_eq!(actual.local_ui["cattyReselect"], true);
    let restored_sizing: crate::chrome_sizing::UiChromeSizing = serde_json::from_value(
        actual.local_ui[crate::chrome_sizing::UI_CHROME_SIZING_STORAGE_KEY].clone(),
    )
    .unwrap();
    assert_eq!(restored_sizing.top_tab_font_size(), 16.0);
    assert_eq!(restored_sizing.top_tab_icon_size(), 20.0);
    assert_eq!(actual.settings.extras["sftpExtras"]["idleTtl"], "Never");
    let mut reset = actual.clone();
    reset.settings.ai.extras.insert("mcpServers".into(), json!([]));
    reset.local_ui.remove("netcatty.sessionLogApplication");
    reset.settings.extras.get_mut("systemPrefs").unwrap()["closeToTray"] = true.into();
    reset.settings.extras.get_mut("sftpExtras").unwrap().as_object_mut().unwrap().remove("idleTtl");
    FileVaultStore::save_desktop_preferences(&f.0, &actual, &reset).unwrap();
    let mut cleared = SettingsDiskEnvelope::default();
    FileVaultStore::seed_desktop_preferences(&f.0, &mut cleared).unwrap();
    assert_eq!(cleared.settings.ai.extras.get("mcpServers"), Some(&json!([])));
    assert_eq!(read("netcatty.sessionLogApplication"), None);
    assert_eq!(read("netcatty_show_tray_icon_v1").as_deref(), Some("false"));
    assert_eq!(read("netcatty_ssh_transport_idle_ttl_ms_v1"), None);
    assert_eq!(read("netcatty_sftp_transfer_pool_idle_ttl_ms_v1").as_deref(), Some("900000"));
    for path in ["native-v2", "netcatty-gpui", "desktop-overrides.json", "settings.json", "desktop-state.json"] {
        assert!(!f.0.join(path).exists(), "unexpected {path}");
    }
}

#[test]
fn shared_unresolved_hosts_are_editable_without_changing_electron_connection_targets() {
    let hosts = json!([
        {"id":"a","label":"Alpha","hostname":"a.invalid","future":{"accent":"indigo"}},
        {"id":"x","hostname":"broken.invalid","port":"wrong","group":"Work/Ops"},
        {"id":"b","label":"Beta","hostname":"b.invalid"},
        {"id":"r","label":"Proxy","hostname":"r.invalid","proxyProfileId":"missing","password":"enc:v2:opaque"},
        {"id":"l","label":"Shell","hostname":"localhost","protocol":"local","localShell":"sh","localShellArgs":["-c","exit 1"]}
    ]).to_string();
    let f = Fixture::new(&[("netcatty_hosts_v1", &hosts)]);
    let mut expected: Value = serde_json::from_str(&hosts).unwrap();
    {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        let list = &mut snapshot.payload.hosts;
        assert_eq!(list.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["a", "b", "x", "r", "l"]);
        assert!(list[2..].iter().all(|h| h.desktop_execution_error().is_some()));
        assert_eq!(list[2].group.as_deref(), Some("Work/Ops"));
        assert!(!serde_json::to_string(list).unwrap().contains("opaque"));
        list[3].hostname = "edit.invalid".into();
        assert!(store.save_snapshot(&snapshot).is_err());
        snapshot.payload.hosts[3].hostname = "r.invalid".into();
        snapshot.payload.hosts[2].group = Some("Personal".into());
        assert!(store.save_snapshot(&snapshot).is_err());
        snapshot.payload.hosts[2].group = Some("Work/Ops".into());
        snapshot.payload.hosts[3].label = "edited".into();
        snapshot.payload.hosts[4].notes = Some("review shell".into());
        expected[3]["label"] = json!("edited");
        expected[4]["notes"] = json!("review shell");
        store.desktop.as_ref().unwrap().delete_secret("host:password:r").unwrap();
        store.save_snapshot(&snapshot).unwrap();
        snapshot.payload.hosts[2].password = Some("never-persist".into());
        assert!(store.save_snapshot(&snapshot).is_err());
    }
    for _ in 0..2 {
        let store = f.store();
        let snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts[3].label, "edited");
        assert_eq!(snapshot.payload.hosts[4].notes.as_deref(), Some("review shell"));
        store.save_snapshot(&snapshot).unwrap();
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), expected);
        assert!(data.incomplete.load(Ordering::Acquire));
    }
    {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        snapshot.payload.hosts.clear();
        store.save_snapshot(&snapshot).unwrap();
        assert_eq!(store.desktop.as_ref().unwrap().db.read("netcatty_hosts_v1").unwrap().as_deref(), Some("[]"));
    }
    assert!(f.store().load_snapshot().unwrap().payload.hosts.is_empty());
}

#[test]
fn shared_passwords_stay_deferred_until_first_use() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let cipher = Fields::new(system.clone()).seal("saved").unwrap();
    let hosts = json!([{"id":"a","label":"A","hostname":"a.invalid","password":cipher}]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &hosts.to_string())]);
    let root = f.0.join("native");
    system.0.store(0, Ordering::SeqCst);
    let data = Desktop::open(f.0.clone(), &root, system.clone(), system.clone()).unwrap().unwrap();
    assert_eq!(system.0.load(Ordering::SeqCst), 0);
    assert_eq!(data.get_secret("host:password:a").unwrap().as_deref(), Some("saved"));
    assert_eq!(system.0.load(Ordering::SeqCst), 1);
}

#[test]
fn everyday_shared_proxy_does_not_disappear_when_keychain_requires_authorization() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let cipher = Fields::new(system.clone()).seal("saved").unwrap();
    system.0.store(0, Ordering::SeqCst);
    let mut rows = json!([
        {"id":"a","label":"A","hostname":"a.invalid","password":cipher},
        {"id":"b","label":"B","hostname":"b.invalid","proxyProfileId":"p"}
    ]);
    let profiles = json!([{"id":"p","label":"Proxy","createdAt":1,
        "config":{"type":"http","host":"proxy.invalid","port":8080,"password":cipher}}]);
    let providers = json!([{"id":"ai","name":"old","apiKey":cipher,"customHeaders":{"token":cipher}}]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &rows.to_string()),
        ("netcatty_proxy_profiles_v1", &profiles.to_string()),
        ("netcatty_ai_providers_v1", &providers.to_string())]);
    let root_dir = f.0.join("native");
    let store = FileVaultStore {
        desktop: Desktop::open(f.0.clone(), &root_dir, system.clone(), system.clone()).unwrap(),
        root_dir, device: None,
    };
    let data = store.desktop.as_ref().unwrap();
    let mut snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.hosts[1].desktop_execution_error(), None);
    assert_eq!(snapshot.payload.proxy_profiles[0].config.password.as_deref(), Some("saved"));
    assert_eq!(snapshot.payload.hosts[1].proxy_profile_id.as_deref(), Some("p"));
    snapshot.payload.hosts[0].label = "Edited".into();
    store.save_snapshot(&snapshot).unwrap();
    rows[0]["label"] = "Edited".into();
    assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), rows);
    assert_eq!(data.db.read("netcatty_proxy_profiles_v1").unwrap().unwrap(), profiles.to_string());
    let mut view = data.view.lock().unwrap();
    let mut incoming = view["ai"].clone();
    incoming["providers"][0]["name"] = "Edited".into();
    ai::stage(data, &mut view["ai"], incoming.as_object_mut().unwrap(), &mut vec![]).unwrap();
    assert_eq!(system.0.load(Ordering::SeqCst), 1);
    assert_eq!(data.get_secret("host:password:a").unwrap().as_deref(), Some("saved"));
    assert_eq!(system.0.load(Ordering::SeqCst), 1);
}

#[test]
fn shared_wire_port_round_trips_and_corrects_in_place_with_ciphertext() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let cipher = Fields::new(system.clone()).seal("saved-password").unwrap();
    let mut raw = json!([
        {"id":"x","label":"X","group":"Ops","hostname":"x.invalid","port":"wrong",
         "password":cipher,"future":{"accent":"blue"}},
        {"id":"a","label":"A","hostname":"a.invalid"}
    ]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &raw.to_string())]);
    let root_dir = f.0.join("native");
    let open = || FileVaultStore {
        desktop: Desktop::open(f.0.clone(), &root_dir, system.clone(), system.clone()).unwrap(),
        root_dir: root_dir.clone(), device: None,
    };
    for correct in [false, true] {
        let store = open();
        let data = store.desktop.as_ref().unwrap();
        let mut snapshot = store.load_snapshot().unwrap();
        assert!(!data.incomplete.load(Ordering::Acquire));
        assert!(data.blocked_sessions.contains("x"));
        let x = &mut snapshot.payload.hosts[0];
        assert!(x.desktop_execution_error().is_some());
        assert_eq!(x.port, Some(0));
        assert_eq!(x.extras["gpuiHostPassword"], true);
        if correct {
            x.port = Some(2222);
            x.extras.remove("gpuiInvalidPort");
            raw[0]["port"] = json!(2222);
        } else {
            x.group = Some("Ops/Test".into());
            snapshot.payload.hosts[1].label = "renamed".into();
            raw[0]["group"] = json!("Ops/Test");
            raw[1]["label"] = json!("renamed");
        }
        store.save_snapshot(&snapshot).unwrap();
        let saved = data.db.read("netcatty_hosts_v1").unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), raw);
    }
    let store = open();
    let snapshot = store.load_snapshot().unwrap();
    let x = &snapshot.payload.hosts[0];
    assert_eq!((x.id.as_str(), x.port, x.group.as_deref()), ("x", Some(2222), Some("Ops/Test")));
    assert!(x.desktop_execution_error().is_none());
    assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:x").unwrap().as_deref(), Some("saved-password"));
}

#[test]
fn explicit_port_repair_rechecks_the_original_route_and_updates_only_the_original() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let encrypted = Fields::new(system.clone()).seal("original-password").unwrap();
    let mut rows = json!([
        {"id":"x","hostname":"loop.invalid","port":"wrong","future":{"accent":"blue"},"password":encrypted},
        {"id":"r","hostname":"r.invalid","port":"wrong","proxyProfileId":"missing"},
        {"id":"a","hostname":"a.invalid","label":"Alpha"}
    ]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &rows.to_string())]);
    let root_dir = f.0.join("native");
    let open = || FileVaultStore {
        desktop: Desktop::open(f.0.clone(), &root_dir, system.clone(), system.clone()).unwrap(),
        root_dir: root_dir.clone(), device: None,
    };
    {
        let store = open();
        let mut snapshot = store.load_snapshot().unwrap();
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(data.get_secret("host:password:x").unwrap(), None);
        let mut x = snapshot.payload.hosts[1].clone();
        x.port = Some(45281);
        let mut r = snapshot.payload.hosts[2].clone();
        r.port = Some(45281);
        let repair = |draft| store.repaired_host(draft, &snapshot.payload).unwrap();
        assert!(repair(&r).is_none());
        let mut redirected = x.clone();
        redirected.hostname = "other.invalid".into();
        assert!(repair(&redirected).is_none());
        let mut moved = x.clone();
        moved.group = Some("Other".into());
        assert!(repair(&moved).is_none());
        let verified = repair(&x).unwrap();
        assert_eq!(data.get_secret("host:password:x").unwrap(), None);
        snapshot.payload.hosts[1] = verified;
        store.save_snapshot(&snapshot).unwrap();
        assert_eq!(data.get_secret("host:password:x").unwrap().as_deref(), Some("original-password"));
        rows[0]["port"] = json!(45281);
        rows[0]["label"] = json!(x.label);
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), rows);
    }
    for n in 1..=2 {
        let store = open();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts.len(), 3);
        assert!(snapshot.payload.hosts[2].desktop_execution_error().is_some());
        assert!(snapshot.payload.hosts[0].desktop_execution_error().is_none());
        assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:x").unwrap().as_deref(), Some("original-password"));
        let x = &mut snapshot.payload.hosts[0];
        assert_eq!((x.id.as_str(), x.port), ("x", Some(45281)));
        x.last_connected_at = Some(n);
        x.label = format!("edited-{n}");
        rows[0]["label"] = json!(x.label);
        rows[0]["lastConnectedAt"] = json!(n);
        snapshot.payload.hosts[1].label = format!("real-{n}");
        store.save_snapshot(&snapshot).unwrap();
        rows[2]["label"] = json!(format!("real-{n}"));
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), rows);
        assert_eq!(store.load_snapshot().unwrap().payload.hosts, snapshot.payload.hosts);
        assert!(data.incomplete.load(Ordering::Acquire));
    }
    {
        let store = open();
        let mut snapshot = store.load_snapshot().unwrap();
        snapshot.payload.hosts.retain(|h| h.id != "r");
        store.save_snapshot(&snapshot).unwrap();
    }
    assert_eq!(open().load_snapshot().unwrap().payload.hosts.len(), 2);
}

#[test]
fn mixed_shared_profile_preserves_quarantined_rows_across_edits_and_restore() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let encrypted = Fields::new(system.clone()).seal("synthetic-original").unwrap();
    let hosts = json!([
        {"id":"h","label":"before","hostname":"one.invalid","password":encrypted,
         "fontFamily":"pingfang-sc","fontFamilyOverride":true,"singleChannelSsh":true,
         "future":{"color":"blue"},"fontSize":"future","tags":["good",42]},
        {"id":"bad","label":"broken","hostname":"bad.invalid","password":"enc:v2:opaque"},
        {"id":"dup","label":"first","hostname":"a.invalid","password":encrypted},
        {"id":"dup","label":"second","hostname":"b.invalid"},
        {"id":"dependent","label":"jump","hostname":"jump.invalid","hostChain":{"hostIds":["bad"]}},
        {"id":"other","label":"other","hostname":"other.invalid","sshInputCompatibility":false},null
    ]);
    let providers = json!([{"id":"ok","name":"before","apiKey":encrypted},null,{"id":"bad","apiKey":"enc:v1:broken"}]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &hosts.to_string()),
        ("netcatty_notes_v1", "[broken"), ("netcatty_snippet_packages_v1", r#"["a",3,"b"]"#),
        ("netcatty_ai_providers_v1", &providers.to_string()), ("netcatty_unknown_v1", "opaque")]);
    let root_dir = f.0.join("native");
    let open = || FileVaultStore {
        desktop: Desktop::open(f.0.clone(), &root_dir, system.clone(), system.clone()).unwrap(),
        root_dir: root_dir.clone(), device: None,
    };
    {
        let store = open();
        let data = store.desktop.as_ref().unwrap();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts.len(), 6);
        assert_eq!(snapshot.payload.hosts[0].ssh_input_compatibility, None);
        assert_eq!(snapshot.payload.hosts[1].ssh_input_compatibility, Some(false));
        assert_eq!(snapshot.payload.hosts[0].font_family.as_deref(), Some("pingfang-sc"));
        assert!(snapshot.payload.hosts[2..].iter().all(|h| h.desktop_execution_error().is_some()));
        assert_eq!(snapshot.payload.snippet_packages, ["a", "b"]);
        assert_eq!(data.get_secret("host:password:dup").unwrap(), None);
        let mut backup = data.backup_snapshot(&snapshot).unwrap();
        snapshot.payload.hosts[0].label = "renamed".into();
        store.save_snapshot(&snapshot).unwrap();
        let mut expected = hosts.clone();
        expected[0]["label"] = "renamed".into();
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), expected);
        snapshot.payload.hosts[0].id = "bad".into();
        assert!(store.save_snapshot(&snapshot).is_err());
        data.restore_snapshot(&mut backup).unwrap();
        let mut view = data.view.lock().unwrap();
        assert_eq!(view["ai"]["providers"].as_array().unwrap().len(), 1);
        let mut updates = vec![];
        let mut incoming = view["ai"].clone();
        incoming["providers"][0]["name"] = "after".into();
        ai::stage(data, &mut view["ai"], incoming.as_object_mut().unwrap(), &mut updates).unwrap();
        let before = data.db.settings_modified();
        data.db.commit(&updates).unwrap();
        assert_ne!(before, data.db.settings_modified(), "provider-only sync must refresh open settings and chats");
    }
    for _ in 0..2 {
        let store = open();
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 6);
        assert_eq!(data.get_secret("host:password:h").unwrap().as_deref(), Some("synthetic-original"));
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), hosts);
        let mut expected = providers.clone();
        expected[0]["name"] = "after".into();
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_ai_providers_v1").unwrap().unwrap()).unwrap(), expected);
        assert_eq!(data.db.read("netcatty_notes_v1").unwrap().as_deref(), Some("[broken"));
        assert_eq!(data.db.read("netcatty_unknown_v1").unwrap().as_deref(), Some("opaque"));
    }
}

#[test]
#[cfg(feature = "desktop-fixtures")]
fn shared_upload_requires_a_complete_projection_of_the_active_profile() {
    let hosts = r#"[{"id":"grouped","hostname":"group.invalid","label":"child","group":"Ops"},{"id":"safe","hostname":"safe.invalid","label":"safe","directProxy":true}]"#;
    let f = Fixture::new(&[("netcatty_hosts_v1", hosts), ("netcatty_group_configs_v1", "[broken")]);
    fs::write(f.0.join("fixture-only"), b"Netcatty").unwrap();
    let local = f.0.join("native");
    let open = || FileVaultStore::desktop_fixture(&f.0, local.clone(), true).unwrap();
    assert!(!FileVaultStore::desktop_import_incomplete(&local));
    {
        let store = open();
        let snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts.len(), 2);
        assert_eq!(snapshot.payload.hosts[0].id, "safe");
        assert!(snapshot.payload.hosts[1].desktop_execution_error().is_some());
        store.save_snapshot(&snapshot).unwrap();
        assert!(FileVaultStore::desktop_import_incomplete(&local));
    }
    Db::open(&f.0).unwrap().commit(&[("netcatty_group_configs_v1", Some("[]".into()))]).unwrap();
    let store = open();
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 2);
    assert!(!FileVaultStore::desktop_import_incomplete(&local));
    assert!(!FileVaultStore::desktop_import_incomplete(&local.join("unrelated")));
    drop(store);
    assert!(!FileVaultStore::desktop_import_incomplete(&local));
}

#[test]
fn incomplete_desktop_never_falls_back_to_an_empty_vault() {
    let f = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    assert!(db::installed(&f.0).unwrap());
    fs::remove_file(f.0.join("Local Storage/leveldb/CURRENT")).unwrap();
    assert!(db::installed(&f.0).is_err());
    let missing = f.0.join("missing");
    assert!(!db::installed(&missing).unwrap());
}

#[test]
fn desktop_session_invalid_or_empty_snapshot_alone_does_not_block_the_profile() {
    for raw in ["1", "{", r#"{"version":1,"activeTabId":"vault","tabOrder":[],"sessions":[],"workspaces":[]}"#] {
        let f = Fixture::new(&[(SESSION_RESTORE, raw)]);
        let memory = Arc::new(MemorySecretStore::default());
        assert!(Desktop::open(f.0.clone(), &f.0, memory.clone(), memory)
            .unwrap().is_some());
    }
}

#[test]
fn resolves_notes_only_and_explicitly_empty_profiles() {
    let f = Fixture::new(&[(
        "netcatty_notes_v1",
        r#"[{"id":"n","title":"test","content":"猫","createdAt":1,"updatedAt":2}]"#,
    )]);
    assert_eq!(
        f.store().load_snapshot().unwrap().payload.notes[0].content,
        "猫"
    );
    let f = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    assert!(f.store().load_snapshot().unwrap().payload.hosts.is_empty());
}

#[test]
fn panels_reorder_keeps_opaque_fields_and_rejects_conflicts() {
    let key = "netcatty_monitor_panels_v1";
    let f = Fixture::new(&[(key, r#"[{"id":"a","unrecognized":[1,2]},{"id":"b"}]"#)]);
    {
        let store = f.store();
        let mut data = store.load_snapshot().unwrap();
        data.payload.monitor_panels.as_mut().unwrap().reverse();
        store.save_snapshot(&data).unwrap();
    }
    let expected = json!([{"id":"b"},{"id":"a","unrecognized":[1,2]}]);
    let read = || {
        serde_json::from_str::<Value>(&Db::open(&f.0).unwrap().read(key).unwrap().unwrap()).unwrap()
    };
    assert_eq!(read(), expected);
    let mut native = VaultSnapshot::default();
    native.payload.monitor_panels = Some(vec![json!({"id":"local"})]);
    fs::write(
        f.0.join("native/desktop-state.json"),
        serde_json::to_vec(&native).unwrap(),
    )
    .unwrap();
    assert_eq!(json!(f.store().load_snapshot().unwrap().payload.monitor_panels), expected);
    assert_eq!(read(), expected);
    assert_eq!(
        fs::read(f.0.join("native/desktop-state.json")).unwrap(),
        serde_json::to_vec(&native).unwrap()
    );
}

#[test]
fn clearing_history_preserves_unreadable_rows_and_ignores_retired_replay_map() {
    let history = r#"[{"id":"cmd","hostId":"h","hostLabel":"host","command":"ls","sessionId":"s","timestamp":1},{}]"#;
    let f = Fixture::new(&[
        ("netcatty_shell_history_v1", history),
        (
            "netcatty_connection_logs_v1",
            r#"[{"id":"log","hostId":"h","hostLabel":"host","hostname":"example.invalid","username":"test","protocol":"ssh","startTime":1,"localUsername":"user","localHostname":"local","saved":true}]"#,
        ),
        (
            "netcatty_connection_log_terminal_data_v1",
            r#"{"log":"output"}"#,
        ),
        ("netcatty_ui_language_v1", "zh-TW"),
        ("netcatty_color_v1", r#"{"color":"120 80% 40%","version":17}"#),
        ("netcatty_theme_v1", "dark"),
        ("netcatty_term_font_size_v1", "21|1|example"),
    ]);
    {
        let store = f.store();
        let db = store.desktop.as_ref().unwrap().db.as_ref();
        let mut settings = crate::models::AppSettings::default();
        preferences::seed(db, &mut settings).unwrap();
        assert_eq!(settings.theme, "dark");
        assert_eq!(settings.ui_language, "zh-TW");
        assert_eq!(
            serde_json::from_str::<Value>(settings.custom_accent.as_deref().unwrap()).unwrap(),
            json!({"color":"120 80% 40%","version":17})
        );
        assert_eq!(settings.terminal_font_size, 21.);
        let mut data = store.load_snapshot().unwrap();
        assert_eq!(data.shell_history.len(), 1);
        assert_eq!(data.shell_history[0].command, "ls");
        assert!(data.connection_logs[0].saved);
        assert!(data.connection_logs[0].terminal_data.is_none());
        data.shell_history.clear();
        data.connection_logs.clear();
        store.save_snapshot(&data).unwrap();
        assert_eq!(
            db.read("netcatty_shell_history_v1").unwrap().as_deref(),
            Some("[{}]")
        );
    }
    let data = f.store().load_snapshot().unwrap();
    assert!(data.connection_logs.is_empty() && data.shell_history.is_empty());
}

#[test]
fn seed_history_keeps_valid_recordings_and_falls_back_to_legacy_ids() {
    let mut row = json!({
        "id":"desktop", "hostId":"h", "hostLabel":"host", "hostname":"example.invalid",
        "username":"test", "protocol":"rdp", "startTime":1, "localUsername":"user",
        "localHostname":"local", "saved":true, "recordingId":"legacy",
        "recordings":[null, {"id":2}, {"id":""}, {
            "id":"clip", "startedAt":1, "endedAt":10, "durationMs":9, "bytes":512,
            "mimeType":"video/webm", "hasAudio":false
        }, {"id":"clip"}]
    });
    let mut rows = vec![row.clone()];
    let mut partial = row.clone();
    partial["id"] = json!("partial");
    partial["recordingId"] = json!(42);
    partial["recordings"] = json!([{"id":"available","bytes":32,"width":-1,"hasAudio":"bad"}]);
    rows.push(partial);
    row["id"] = json!("fallback");
    row["recordings"] = json!([null, {}, {"id":false}]);
    rows.push(row.clone());
    row["id"] = json!("non-array");
    row["recordings"] = json!("broken");
    rows.push(row);
    rows.push(json!({}));
    let raw = serde_json::to_string(&rows).unwrap();
    let fixture = Fixture::new(&[("netcatty_connection_logs_v1", &raw)]);
    let store = fixture.store();
    let data = store.load_snapshot().unwrap();
    assert_eq!(data.connection_logs.len(), 4);
    for log in &data.connection_logs {
        let clips = crate::session_log::recording_clips(log);
        assert_eq!(clips.len(), 1);
        if log.id == "desktop" {
            assert_eq!(clips[0].id, "clip");
            assert_eq!(clips[0].bytes, 512);
        } else if log.id == "partial" {
            assert_eq!(clips[0].id, "available");
            assert_eq!(clips[0].bytes, 32);
            assert_eq!(clips[0].width, None);
            assert!(!clips[0].has_audio);
        } else {
            assert_eq!(clips[0].id, "legacy");
        }
    }
    let db = &store.desktop.as_ref().unwrap().db;
    assert_eq!(db.read("netcatty_connection_logs_v1").unwrap(), Some(raw));
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn desktop_sftp_transfer_journal_is_read_from_the_active_fixture_only() {
    let raw = r#"{"version":1,"tasks":[{"id":"sample"}]}"#;
    let fixture = Fixture::new(&[
        ("netcatty_hosts_v1", "[]"),
        ("netcatty_sftp_transfer_center_v1", raw),
    ]);
    fs::write(fixture.0.join("fixture-only"), b"Netcatty").unwrap();
    let root = fixture.0.join("native");
    let _store = FileVaultStore::desktop_fixture(&fixture.0, root.clone(), true).unwrap();
    assert_eq!(
        FileVaultStore::desktop_sftp_transfer_center(&root).unwrap().as_deref(),
        Some(raw)
    );
    assert!(FileVaultStore::desktop_sftp_transfer_center(&root.join("other")).unwrap().is_none());
}

#[test]
fn preference_only_profile_reads_original_keys_without_creating_another_vault() {
    let fixture = Fixture::new(&[
        ("netcatty_theme_v1", "dark"),
        ("netcatty_ui_language_v1", "ar"),
        ("netcatty_term_font_size_v1", "19|3|window"),
        ("unrelated", "opaque"),
        (RETENTION, "101"),
        (crate::side_panel::SIDE_PANEL_POSITION_KEY, "top"),
        (crate::side_panel::preset::PRESET_KEY, "{broken"),
    ]);
    let local = fixture.0.join("native");
    let memory = Arc::new(MemorySecretStore::default());
    let data = Desktop::mount(fixture.0.clone(), memory.clone(), memory).unwrap();
    let mut initial = SettingsDiskEnvelope::default();
    FileVaultStore::seed_from_db(data.as_ref(), &mut initial).unwrap();
    assert_eq!(FileVaultStore::read_retention(data.as_ref()).unwrap(), Some(100));
    drop(data);
    assert!(!initial.local_ui.contains_key(crate::side_panel::SIDE_PANEL_POSITION_KEY));
    assert!(!initial.local_ui.contains_key(crate::side_panel::preset::PRESET_KEY));
    assert_eq!(initial.settings.theme, "dark");
    assert_eq!(initial.settings.ui_language, "ar");
    assert_eq!(initial.settings.terminal_font_size, 19.);
    assert!(!local.exists());
    {
        let db = Db::open(&fixture.0).unwrap();
        assert_eq!(db.read("unrelated").unwrap().as_deref(), Some("opaque"));
        assert!(db.read("netcatty_hosts_v1").unwrap().is_none());
    }
}

#[test]
fn backup_history_lists_without_unlocking_and_rejects_links_and_unknown_encodings() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    let dir = f.0.join("vault-backups");
    fs::create_dir(&dir).unwrap();
    let counter = Arc::new(CountStore(AtomicUsize::new(0)));
    let local = f.0.join("native");
    let desktop = Desktop::open(f.0.clone(), &local, counter.clone(), counter.clone()).unwrap();
    let store = FileVaultStore { desktop, root_dir: local, device: None };
    let data = store.desktop.as_ref().unwrap();
    let payload = json!({"hosts":[{"id":"h","hostname":"example.invalid","label":"backup"}]});
    let raw = payload.to_string();
    let gzip = BASE64.encode(backup_codec::compress_json(&payload).unwrap());
    let secret = Fields::new(Arc::new(CountStore(AtomicUsize::new(0)))).seal(&gzip).unwrap();
    for (id, encoding, value) in [
        ("a", "plain-json-v1", raw.as_str()),
        ("b", "safeStorage-gzip-v1", &secret[7..]),
        ("c", "future", raw.as_str()),
    ] {
        let path = dir.join(format!("vault-backup-{id}.json"));
        fs::write(path, json!({"id":id, "createdAt":42, "reason":"before_restore",
            "payloadEncoding":encoding,"payloadData":value,"preview":{"hostCount":3},
            "sourceAppVersion":"bad/version"}).to_string()).unwrap();
    }
    symlink(dir.join("vault-backup-b.json"), dir.join("vault-backup-link.json")).unwrap();
    let list = store.backup_history().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].label, "b");
    assert_eq!(list[0].host_count, 3);
    assert!(list[0].versions.source_app_version.is_none());
    assert_eq!(counter.0.load(Ordering::SeqCst), 0);
    for item in list {
        assert_eq!(data.read_payload(&item.path, Some(item.file_digest), &SyncPayload::default()).unwrap().hosts.len(), 1);
    }
    assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    assert!(data.read_payload(&dir.join("vault-backup-link.json"), None, &SyncPayload::default()).is_err());
    assert!(data.read_payload(&dir.join("vault-backup-c.json"), None, &SyncPayload::default()).is_err());
    fs::rename(&dir, f.0.join("outside")).unwrap();
    symlink(f.0.join("outside"), &dir).unwrap();
    assert!(store.backup_history().unwrap().is_empty());
    assert!(data.read_payload(&dir.join("vault-backup-b.json"), None, &SyncPayload::default()).is_err());
}

#[test]
fn partial_electron_restore_preserves_absent_collections_but_clears_explicit_arrays() {
    let fixture = Fixture::new(&[
        (REMOTE_CERTS, r#"[{"id":"local-pin"}]"#),
        ("netcatty_term_font_size_v1", "17|19|fixture"),
        ("netcatty_hosts_v1", r#"[{"id":"h","label":"shared","hostname":"example.invalid","lastConnectedAt":83,"password":"original"}]"#),
        ("netcatty_known_hosts_v1", r#"[{"id":"trust","hostname":"host.invalid","port":2222,"keyType":"ssh-ed25519","publicKey":"fixture","discoveredAt":20}]"#),
        ("netcatty_port_forwarding_v1", r#"[{"id":"forward","label":"test","type":"local","localPort":7000,"bindAddress":"127.0.0.1","createdAt":1}]"#),
    ]);
    let local = fixture.0.canonicalize().unwrap();
    let keychain = Arc::new(CountStore(AtomicUsize::new(0)));
    let desktop = Desktop::open(local.clone(), &local, keychain.clone(), keychain).unwrap();
    let dir = local.join("vault-backups");
    let store = FileVaultStore { desktop, root_dir: local, device: None };
    fs::create_dir(&dir).unwrap();
    let path = dir.join("vault-backup-test.json");
    let key = generate_backup_key();
    let restore = |payload: Value| {
        let gzip = BASE64.encode(backup_codec::compress_json(&payload).unwrap());
        let sealed = store.desktop.as_ref().unwrap().fields.seal(&gzip).unwrap();
        fs::write(&path, json!({"id":"test","createdAt":1,"reason":"before_restore",
            "payloadEncoding":"safeStorage-gzip-v1","payloadData":&sealed[7..]}).to_string()).unwrap();
        store.restore_with_backup(&path, &key, 4, BackupVersions::default(), |_,_| Ok(())).unwrap()
    };
    store.edit_snapshot(|doc| {
        doc.completion_history_cleared = true;
        doc.completion_seeded_hosts.push("local-shell".into());
        doc.payload.ai_sessions = Some(vec![json!({"id":"preserved"})]);
        Ok(())
    }).unwrap();
    let kept = restore(json!({"settings":{"terminalFontSize":23}}));
    let db = &store.desktop.as_ref().unwrap().db;
    assert!(db.read("netcatty_term_font_size_v1").unwrap().unwrap().starts_with("23|"));
    assert_eq!(kept.payload.known_hosts.len(), 1);
    assert_eq!(kept.payload.port_forwarding_rules.len(), 1);
    assert_eq!(kept.payload.ai_sessions.unwrap().len(), 1);
    assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:h").unwrap().as_deref(), Some("original"));

    let host = json!({"id":"h","label":"mixed","hostname":"example.invalid","password":"restored",
        "protocols":[{"protocol":"ssh","port":2222,"enabled":true}],
        "environmentVariables":[{"name":"LANG","value":"C"}]});
    let forward = |id: &str, port: u16, start: bool, reconnect: bool| json!({
        "id":id,"label":id,"type":"local","localPort":port,"bindAddress":"127.0.0.1",
        "createdAt":1,"hostId":"h","remoteHost":"db.invalid","remotePort":5432,
        "autoStart":start,"autoReconnect":reconnect
    });
    restore(json!({"hosts":[host],"portForwardingRules":[
        forward("launch", 7001, true, false), forward("manual", 7002, false, true)
    ]}));
    let saved = store.load_snapshot().unwrap().payload;
    assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:h").unwrap().as_deref(), Some("restored"));
    let restored = serde_json::to_value(&saved.hosts[0]).unwrap();
    assert_eq!(restored["protocols"], host["protocols"]);
    assert_eq!(restored["environmentVariables"], host["environmentVariables"]);
    let rules = saved.port_forwarding_rules.iter()
        .map(|r| (r.id.as_str(), r.auto_start, r.auto_reconnect))
        .collect::<Vec<_>>();
    assert_eq!(rules, [("launch", Some(true), Some(false)), ("manual", Some(false), Some(true))]);

    let cleared = restore(json!({"hosts":[{"id":"h","label":"restored","hostname":"example.invalid"}],
        "knownHosts":[],"portForwardingRules":[],"aiSessions":[],"remoteDesktopCerts":[]}));
    assert_eq!(cleared.payload.hosts[0].last_connected_at, Some(83));
    assert_eq!(db.read(REMOTE_CERTS).unwrap().as_deref(), Some(r#"[{"id":"local-pin"}]"#));
    let saved = store.load_snapshot_with_chats().unwrap();
    assert!(saved.payload.known_hosts.is_empty());
    assert!(saved.payload.port_forwarding_rules.is_empty());
    assert!(saved.payload.ai_sessions.unwrap().is_empty());
    assert!(saved.completion_history_cleared);
    assert_eq!(saved.completion_seeded_hosts, ["local-shell"]);
    assert!(store.desktop.as_ref().unwrap().get_secret("host:password:h").unwrap().is_none());
    drop(store);
    let mut reopened = crate::models::AppSettings::default();
    preferences::seed(&Db::open(&fixture.0).unwrap(), &mut reopened).unwrap();
    assert_eq!(reopened.terminal_font_size, 23.);
}

#[test]
fn installed_bookmarks_round_trip_the_electron_file_only() {
    let f = Fixture::new(&[("netcatty_notes_v1", "[]")]);
    let root = f.0.canonicalize().unwrap();
    let open = || {
        let memory = Arc::new(MemorySecretStore::default());
        FileVaultStore {
            desktop: Desktop::open(root.clone(), &root, memory.clone(), memory).unwrap(),
            root_dir: root.clone(),
            device: None,
        }
    };
    let path = root.join("host-browser-bookmarks.json");
    let mut raw = json!([
        {"id":"one","scope":"host","hostId":"a","title":"Before","url":"https://one.test/","order":9,"createdAt":11,"updatedAt":13,"iconDataUrl":null,"future":{"a":1}},
        {"id":"two","scope":"all-hosts","url":"https://two.test/","order":2,"createdAt":7,"updatedAt":8}
    ]);
    let bytes = serde_json::to_vec_pretty(&raw).unwrap();
    fs::write(&path, &bytes).unwrap();
    let store = open();
    store.edit_snapshot(|s| { s.payload.browser_bookmarks = None; Ok(()) }).unwrap();
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let mut failed = store.current_doc().unwrap();
    failed["payload"]["browserBookmarks"] = json!([]);
    failed["shellHistory"] = json!(false);
    assert!(store.write_json(failed).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(store.vault_modified(), None);
    store.edit_snapshot(|s| {
        s.payload.browser_bookmarks.as_mut().unwrap()[0].title = "After".into();
        Ok(())
    }).unwrap();
    assert!(store.vault_modified().is_some());
    raw[0]["title"] = "After".into();
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(), raw);
    let file = root.join("extra.json");
    fs::write(&file, r#"[{"id":"three","scope":"all-hosts","url":"https://three.test/"}]"#).unwrap();
    let plan = store.preview_browser_bookmarks_from_file(&file).unwrap();
    assert_eq!(store.append_browser_bookmarks(plan).unwrap().len(), 3);
    assert!(!store.vault_file_path().exists());
    drop(store);
    let store = open();
    store.edit_snapshot(|s| {
        let rows = s.payload.browser_bookmarks.as_mut().unwrap();
        assert_eq!(rows[2].url, "https://three.test/");
        rows.clear();
        Ok(())
    }).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"[]");
    drop(store);
    let store = open();
    assert_eq!(store.load_snapshot().unwrap().payload.browser_bookmarks, Some(vec![]));
    fs::write(&path, &bytes).unwrap();
    assert!(store.edit_snapshot(|s| {
        s.payload.browser_bookmarks = Some(serde_json::from_value(json!([{
            "id":"new","scope":"all-hosts","title":"New","url":"https://new.test/","icon":"N","color":"#112233","order":0,"createdAt":1,"updatedAt":1
        }])).unwrap());
        Ok(())
    }).is_err());
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn browser_bookmarks_exclude_site_art_and_protect_ambiguous_ids() {
    let f = Fixture::new(&[("netcatty_notes_v1", "[]")]);
    let bookmarks = f.0.join("host-browser-bookmarks.json");
    let records = json!([
        {"id":"one","scope":"host","hostId":"a","title":"😀".repeat(75),"url":"https://site.test","color":"bad","icon":"北🌲京尾","iconMode":"custom","createdAt":9,"order":7},
        {"id":"two","scope":"all-hosts","hostId":"a","url":"https://site.test:8443","siteIconGlyph":"not synced"},
        {"id":"three","scope":"all-hosts","url":"https://u:p@site.test"},
        {"id":"one","scope":"all-hosts","url":"https://duplicate.test"}
    ]).to_string();
    fs::write(&bookmarks, &records).unwrap();
    let store = f.store();
    let mut snapshot = store.load_snapshot().unwrap();
    let items = snapshot.payload.browser_bookmarks.as_mut().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].title.encode_utf16().count(), 120);
    assert_eq!(items[0].icon, "北🌲京");
    assert_eq!(items[0].color, "#247969");
    assert_eq!((items[0].order, items[0].created_at), (7, 9));
    assert!(items[1].host_id.is_none());
    assert!(!serde_json::to_string(items).unwrap().contains("siteIcon"));
    items.clear();
    assert!(store.save_snapshot(&snapshot).is_err());
    drop(store);
    assert_eq!(f.store().load_snapshot().unwrap().payload.browser_bookmarks.unwrap().len(), 2);
    assert_eq!(fs::read_to_string(bookmarks).unwrap(), records);
}

#[test]
fn completion_history_import_is_local_and_clearing_survives_reopen() {
    let raw = json!({"version":1,"entries":[
        {"command":"echo completed","hostId":"local-terminal","os":"macos","frequency":9,"createdAt":4,"lastUsedAt":7},
        {"command":"echo completed","hostId":"router","os":"linux","frequency":2,"createdAt":2,"lastUsedAt":5},
        {"command":"ignored","hostId":"router","os":"linux","frequency":0,"createdAt":2,"lastUsedAt":5},
        {"command":"incomplete"}
    ]}).to_string();
    let f = Fixture::new(&[
        ("netcatty:commandHistory", &raw),
        ("netcatty:localHistSeeded:local-terminal", "true"),
    ]);
    {
        let store = f.store();
        let mut data = store.load_snapshot().unwrap();
        assert_eq!(data.completion_history.len(), 2);
        assert_eq!(data.completion_history[0].host_id, "local-shell");
        assert_eq!(data.completion_history[0].frequency, 9);
        assert_eq!(data.completion_history[0].last_used_at, 7);
        assert_eq!(data.completion_history[1].host_id, "router");
        assert_eq!(data.completion_seeded_hosts, ["local-shell"]);
        assert!(!data.completion_history_cleared);
        assert!(data.shell_history.is_empty());
        assert!(!serde_json::to_string(&data.payload).unwrap().contains("echo completed"));
        data.completion_history.clear();
        data.completion_history_cleared = true;
        store.save_snapshot(&data).unwrap();
    }
    let store = f.store();
    let data = store.load_snapshot().unwrap();
    assert!(data.completion_history_cleared && data.completion_history.is_empty());
    let stored = store.desktop.as_ref().unwrap().db.read("netcatty:commandHistory").unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&stored).unwrap(), json!({"version":1,"clearGeneration":1,"entries":[]}));
}

#[test]
fn completion_history_import_honors_a_clear_without_entries() {
    for raw in [None, Some("{"), Some(r#"{"version":1,"entries":[]}"#)] {
        let mut rows = vec![("netcatty:commandHistoryCleared", "true")];
        if let Some(raw) = raw {
            rows.push(("netcatty:commandHistory", raw));
        }
        let f = Fixture::new(&rows);
        let snapshot = f.store().load_snapshot().unwrap();
        assert!(snapshot.completion_history_cleared);
        assert!(snapshot.completion_history.is_empty());
    }
}

#[test]
fn saved_file_passphrases_use_shared_electron_storage_and_survive_reopen() {
    use crate::default_key_passphrases::DefaultKeyPassphraseFile;
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    let fields = Fields::new(Arc::new(CountStore(AtomicUsize::new(0))));
    let path = "~/.ssh/synthetic-key";
    let original = "fixture-only-passphrase";
    let encoded = serde_json::to_string(&json!({(path): fields.seal(original).unwrap()})).unwrap();
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]"), (KEY, &encoded)]);
    let local = fixture.0.join("native");
    let open = || Desktop::open(fixture.0.clone(), &local,
        Arc::new(CountStore(AtomicUsize::new(0))),
        Arc::new(MemorySecretStore::default())).unwrap().unwrap();
    let data = open();
    let raw = data.get_secret(SLOT).unwrap().expect("Electron's saved file passphrase");
    let mut map: DefaultKeyPassphraseFile = serde_json::from_str(&raw).unwrap();
    assert_eq!(map.entries.get(path).map(String::as_str), Some(original));
    map.entries.insert(path.into(), "fixture-rotated-passphrase".into());
    data.set_secret(SLOT, &serde_json::to_string(&map).unwrap()).unwrap();
    let raw = data.db.read(KEY).unwrap().unwrap();
    assert!(!raw.contains("fixture-rotated-passphrase"));
    let disk: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(fields.open(disk[path].as_str().unwrap()).unwrap(), "fixture-rotated-passphrase");
    drop(data);
    let data = open();
    let map: DefaultKeyPassphraseFile = serde_json::from_str(&data.get_secret(SLOT).unwrap().unwrap()).unwrap();
    assert_eq!(map.entries.get(path).map(String::as_str), Some("fixture-rotated-passphrase"));
    data.delete_secret(SLOT).unwrap();
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some("{}"));
    let raw = data.get_secret(SLOT).unwrap().unwrap();
    assert!(serde_json::from_str::<DefaultKeyPassphraseFile>(&raw).unwrap().entries.is_empty());
}

#[test]
fn saved_file_passphrases_ignore_conflicting_and_extra_native_entries() {
    use crate::default_key_passphrases::DefaultKeyPassphraseFile;
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    let fields = Fields::new(Arc::new(CountStore(AtomicUsize::new(0))));
    let encoded = json!({"/fixtures/a": fields.seal("fixture-a").unwrap()}).to_string();
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]"), (KEY, &encoded)]);
    let legacy = Arc::new(MemorySecretStore::default());
    let raw = json!({"entries":{"/fixtures/a":"conflict","/fixtures/b":"fixture-b"}}).to_string();
    legacy.set_secret(SLOT, &raw).unwrap();
    let data = Desktop::open(fixture.0.clone(), &fixture.0.join("native"),
        Arc::new(CountStore(AtomicUsize::new(0))), legacy.clone()).unwrap().unwrap();
    let mut map: DefaultKeyPassphraseFile = serde_json::from_str(&data.get_secret(SLOT).unwrap().unwrap()).unwrap();
    assert_eq!(map.entries.len(), 1);
    assert_eq!(map.entries["/fixtures/a"], "fixture-a");
    map.entries.insert("/fixtures/a".into(), "rotated".into());
    data.set_secret(SLOT, &serde_json::to_string(&map).unwrap()).unwrap();
    let disk: Value = serde_json::from_str(&data.db.read(KEY).unwrap().unwrap()).unwrap();
    assert_eq!(fields.open(disk["/fixtures/a"].as_str().unwrap()).unwrap(), "rotated");
    assert!(disk.get("/fixtures/b").is_none());
    assert_eq!(legacy.get_secret(SLOT).unwrap().as_deref(), Some(raw.as_str()));
    data.delete_secret(SLOT).unwrap();
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some("{}"));
    assert_eq!(legacy.get_secret(SLOT).unwrap().as_deref(), Some(raw.as_str()));
}

#[test]
fn saved_file_passphrase_read_errors_do_not_erase_ciphertext() {
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    let raw = json!({"/fixtures/key":"enc:v1:broken"}).to_string();
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]"), (KEY, &raw)]);
    let data = Desktop::open(fixture.0.clone(), &fixture.0.join("native"),
        Arc::new(CountStore(AtomicUsize::new(0))), Arc::new(MemorySecretStore::default())).unwrap().unwrap();
    assert!(data.get_secret(SLOT).is_err());
    assert!(data.set_secret(SLOT, &json!({"entries":{"/fixtures/key":"fixture-new"}}).to_string()).is_err());
    assert!(data.delete_secret(SLOT).is_err());
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some(raw.as_str()));
}

#[test]
fn missing_file_passphrase_map_does_not_consult_native_storage() {
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    struct Unavailable;
    impl SecretStore for Unavailable {
        fn get_secret(&self, _: &str) -> Result<Option<String>, DomainError> { Err(invalid()) }
        fn set_secret(&self, _: &str, _: &str) -> Result<(), DomainError> { Err(invalid()) }
        fn delete_secret(&self, _: &str) -> Result<(), DomainError> { Err(invalid()) }
    }
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    let data = Desktop::open(fixture.0.clone(), &fixture.0.join("native"),
        Arc::new(CountStore(AtomicUsize::new(0))), Arc::new(Unavailable)).unwrap().unwrap();
    assert!(data.get_secret(SLOT).unwrap().is_none());
    assert!(data.db.read(KEY).unwrap().is_none());
    data.set_secret(SLOT, &json!({"entries":{"/fixtures/a":"fixture-a"}}).to_string()).unwrap();
    data.delete_secret(SLOT).unwrap();
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some("{}"));
}


#[test]
fn everyday_optional_settings_do_not_disable_sync_and_backups() {
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","hostname":"db","label":"DB"}]"#),
        ("netcatty_terminal_side_panel_auto_open_v1", "not-a-boolean"),
        ("netcatty_term_settings_v1", r#"{"fontSize":"obsolete"}"#),
    ]);
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let desktop = Desktop::open(f.0.clone(), &f.0, system.clone(), system).unwrap();
    let store = FileVaultStore { desktop, root_dir: f.0.clone(), device: None };
    let data = store.desktop.as_ref().unwrap();
    FileVaultStore::seed_from_db(data.as_ref(), &mut Default::default()).unwrap();
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 1);
    assert!(!data.incomplete.load(Ordering::Acquire));
    let path = store.create_backup_with_settings(
        "before_restore", 4, None, BackupVersions::default(), |_| Ok(()),
    ).unwrap().unwrap();
    assert!(path.is_file());
    assert_eq!(path.parent().unwrap(), f.0.join("vault-backups"));
    assert!(!f.0.join("backups").exists());
    assert_eq!(store.backup_history().unwrap().len(), 1);
    assert_eq!(store.clear_backups().unwrap(), 1);
    assert!(!path.exists());
}

#[test]
fn everyday_cosmetic_repairs_do_not_disable_sync_and_backups() {
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","hostname":"db","label":"DB","fontWeight":"normal","iconMode":"old"}]"#),
        ("netcatty_notes_v1", r#"[{"id":"n","title":"note","content":"text","createdAt":1,"updatedAt":2,"order":"old"}]"#),
    ]);
    let store = f.store();
    let snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.hosts.len(), 1);
    assert_eq!(snapshot.payload.notes[0].content, "text");
    assert!(!store.desktop.as_ref().unwrap().incomplete.load(Ordering::Acquire));
}

#[test]
fn everyday_clearing_a_proxy_inherits_the_group_route() {
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","hostname":"db","label":"DB","proxyProfileId":"","group":"Ops"}]"#),
        ("netcatty_group_configs_v1", r#"[{"path":"Ops","proxyProfileId":"p"}]"#),
        ("netcatty_proxy_profiles_v1", r#"[{"id":"p","label":"Proxy","createdAt":1,"config":{"type":"http","host":"proxy","port":8080}}]"#),
    ]);
    let store = f.store();
    let payload = store.load_snapshot().unwrap().payload;
    let h = &payload.hosts[0];
    assert_eq!(h.desktop_execution_error(), None);
    let resolved = crate::host_tree::resolve_effective_host(h, &payload.group_configs, None);
    assert!(matches!(resolved.effective_proxy, Some(crate::models::ProxySelection::Profile(id)) if id == "p"));
}

#[test]
fn everyday_plugin_host_survives_reopening_the_shared_vault() {
    let f = Fixture::new(&[("netcatty_hosts_v1", r#"[{"id":"p","hostname":"db","label":"DB",
        "protocol":"plugin:io.example.db","pluginConnection":{"providerId":"io.example.db","configuration":{"database":"app"}}}]"#)]);
    for _ in 0..2 {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        let host = &mut snapshot.payload.hosts[0];
        assert_eq!(host.desktop_execution_error(), None);
        assert_eq!(host.plugin_connection.as_ref().unwrap().configuration["database"], "app");
        host.label = "New label".into();
        store.save_snapshot(&snapshot).unwrap();
    }
}

#[test]
fn everyday_saved_terminal_survives_reopening_the_shared_vault() {
    let shell = if cfg!(windows) { "powershell.exe" } else { "/bin/sh" };
    let rows = json!([{"id":"t","label":"Local","hostname":"localhost","username":"",
        "protocol":"local","os":std::env::consts::OS,"localShell":shell,"startupCommand":"pwd"}]);
    let f = Fixture::new(&[("netcatty_hosts_v1", &rows.to_string())]);
    let store = f.store();
    let payload = store.load_snapshot().unwrap().payload;
    let h = &payload.hosts[0];
    assert_eq!(h.desktop_execution_error(), None);
    assert_eq!(h.local_shell.as_deref(), Some(shell));
    assert_eq!(h.startup_command.as_deref(), Some("pwd"));
}

#[test]
fn rebinding_a_missing_forward_target_does_not_transfer_automatic_actions() {
    let key = "netcatty_port_forwarding_v1";
    let rules = json!([{"id":"a","label":"A","type":"dynamic","hostId":"gone","createdAt":1,
        "localPort":1080,"bindAddress":"127.0.0.1","autoStart":true,"autoReconnect":true}]);
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"keep","hostname":"db","label":"DB"}]"#),
        (key, &rules.to_string()),
    ]);
    {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        let rule = &snapshot.payload.port_forwarding_rules[0];
        assert_eq!((rule.auto_start, rule.auto_reconnect), (Some(false), Some(false)));
        store.save_snapshot(&snapshot).unwrap();
        assert_eq!(store.desktop.as_ref().unwrap().db.read(key).unwrap().unwrap(), rules.to_string());
        snapshot.payload.port_forwarding_rules[0].host_id = Some("keep".into());
        store.save_snapshot(&snapshot).unwrap();
    }
    let snapshot = f.store().load_snapshot().unwrap();
    let rule = &snapshot.payload.port_forwarding_rules[0];
    assert_eq!(rule.host_id.as_deref(), Some("keep"));
    assert_eq!((rule.auto_start, rule.auto_reconnect), (Some(false), Some(false)));
}

#[test]
fn everyday_forwards_keep_saved_startup_without_blocking_other_rules() {
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","hostname":"db","label":"DB"}]"#),
        ("netcatty_port_forwarding_v1", r#"[
            {"id":"a","label":"A","type":"dynamic","hostId":"h","createdAt":1,"localPort":1080,"bindAddress":"127.0.0.1","autoStart":true,"lastUsedAt":"old"},
            {"id":"b","label":"B","type":"dynamic","hostId":"h","createdAt":2,"localPort":1081,"bindAddress":"127.0.0.1","autoStart":"yes"}
        ]"#),
    ]);
    for _ in 0..2 {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        let rules = &snapshot.payload.port_forwarding_rules;
        assert_eq!(rules[0].auto_start, Some(true));
        assert!(!rules[1].auto_start.unwrap_or(false));
        assert!(!store.desktop.as_ref().unwrap().incomplete.load(Ordering::Acquire));
        snapshot.payload.hosts[0].label = "Updated".into();
        store.save_snapshot(&snapshot).unwrap();
    }
}
