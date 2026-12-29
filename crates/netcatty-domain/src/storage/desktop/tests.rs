use super::*;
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

struct Fixture(PathBuf);
impl Fixture {
    fn new(values: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("netcatty-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let fixture = Self(root);
        db::install_fixture(&fixture.0, values);
        fixture
    }
    fn store(&self) -> FileVaultStore {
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
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[cfg(feature = "desktop-fixtures")]
#[test]
fn installed_preferences_round_trip_through_the_original_electron_records() {
    let f = Fixture::new(&[
        ("netcatty_show_recent_hosts_v1", "true"),
        ("netcatty_term_settings_v1", r#"{"future":11,"autoCloseOnExit":false}"#),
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
    let mut new = old.clone();
    new.settings.show_recent_hosts = false;
    new.settings.ai.global_permission_mode = "observer".into();
    new.settings.ai.command_blocklist = Some(vec!["lab-denied".into()]);
    new.settings.ai.show_terminal_selection_action = false;
    new.local_ui.insert("cattyReselect".into(), true.into());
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
    assert_eq!(read("netcatty_term_auto_close_exit_migrated_v1"), None);
    assert_eq!(actual.settings.ai.global_permission_mode, "observer");
    assert_eq!(actual.settings.ai.command_blocklist.as_ref().unwrap(), &["lab-denied"]);
    assert!(!actual.settings.ai.show_terminal_selection_action);
    assert_eq!(actual.local_ui["cattyReselect"], true);
    assert_eq!(actual.settings.extras["sftpExtras"]["idleTtl"], "Never");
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
    let expected = {
        let store = f.store();
        let mut snapshot = store.load_snapshot().unwrap();
        let list = &mut snapshot.payload.hosts;
        assert_eq!(list.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["a", "b", "x", "r", "l"]);
        assert!(list[2..].iter().all(|h| h.desktop_execution_error().is_some()));
        assert_eq!(list[2].group.as_deref(), Some("Work/Ops"));
        assert!(!serde_json::to_string(list).unwrap().contains("opaque"));
        list[2].label = "edited".into();
        list[2].group = Some("Personal".into());
        list[3].hostname = "edit.invalid".into();
        list[4].notes = Some("review shell".into());
        store.desktop.as_ref().unwrap().delete_secret("host:password:r").unwrap();
        store.save_snapshot(&snapshot).unwrap();
        let expected = snapshot.payload.hosts.clone();
        snapshot.payload.hosts[2].password = Some("never-persist".into());
        assert!(store.save_snapshot(&snapshot).is_err());
        expected
    };
    for _ in 0..2 {
        let store = f.store();
        let snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts, expected);
        store.save_snapshot(&snapshot).unwrap();
        let state = fs::read_to_string(store.vault_file_path()).unwrap();
        assert!(!state.contains("opaque") && !state.contains("never-persist"));
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(data.db.read("netcatty_hosts_v1").unwrap().unwrap(), hosts);
        assert!(data.incomplete.load(Ordering::Acquire));
    }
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
    data.validate_upgrade().unwrap();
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
    data.validate_upgrade().unwrap();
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
fn explicit_port_repair_rechecks_the_original_route_and_never_publishes_the_local_host() {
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
        assert!(data.delete_secret("host:password:x").is_err());
    }
    for n in 1..=2 {
        let store = open();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts.len(), 3);
        assert!(snapshot.payload.hosts[2].desktop_execution_error().is_some());
        assert!(snapshot.payload.hosts[1].desktop_execution_error().is_none());
        assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:x").unwrap().as_deref(), Some("original-password"));
        assert_eq!(store.current_doc().unwrap()["manualRecoveryIds"], json!(["x"]));
        let state = fs::read_to_string(store.vault_file_path()).unwrap();
        assert!(!state.contains("manualRecoveryIds") && !state.contains("original-password") && !state.contains(&encrypted));
        let x = &mut snapshot.payload.hosts[1];
        assert_eq!((x.id.as_str(), x.port), ("x", Some(45281)));
        x.last_connected_at = Some(n);
        x.label = format!("edited-{n}");
        snapshot.payload.hosts[0].label = format!("real-{n}");
        store.save_snapshot(&snapshot).unwrap();
        rows[2]["label"] = json!(format!("real-{n}"));
        let data = store.desktop.as_ref().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&data.db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap(), rows);
        assert_eq!(store.load_snapshot().unwrap().payload.hosts, snapshot.payload.hosts);
        assert!(data.incomplete.load(Ordering::Acquire));
    }
    rows[0]["future"]["accent"] = json!("replaced");
    Db::open(&f.0).unwrap().commit(&[("netcatty_hosts_v1", Some(rows.to_string()))]).unwrap();
    let store = open();
    let snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.hosts.len(), 3);
    assert!(snapshot.payload.hosts[1..].iter().all(|h| h.desktop_execution_error().is_some()));
    assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:x").unwrap(), None);
}

#[test]
fn mixed_shared_profile_preserves_quarantined_rows_across_edits_and_restore() {
    let system = Arc::new(CountStore(AtomicUsize::new(0)));
    let encrypted = Fields::new(system.clone()).seal("synthetic-original").unwrap();
    let hosts = json!([
        {"id":"h","label":"before","hostname":"one.invalid","password":encrypted,
         "future":{"color":"blue"},"fontSize":"future","tags":["good",42]},
        {"id":"bad","label":"broken","hostname":"bad.invalid","password":"enc:v2:opaque"},
        {"id":"dup","label":"first","hostname":"a.invalid","password":encrypted},
        {"id":"dup","label":"second","hostname":"b.invalid"},
        {"id":"dependent","label":"jump","hostname":"jump.invalid","hostChain":{"hostIds":["bad"]}},
        {"id":"other","label":"other","hostname":"other.invalid"},null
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
        data.validate_upgrade().unwrap();
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(snapshot.payload.hosts.len(), 6);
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
        data.restore_snapshot(&store, &mut backup).unwrap();
        let mut view = data.view.lock().unwrap();
        assert_eq!(view["ai"]["providers"].as_array().unwrap().len(), 1);
        let mut updates = vec![];
        let mut incoming = view["ai"].clone();
        incoming["providers"][0]["name"] = "after".into();
        ai::stage(data, &mut view["ai"], incoming.as_object_mut().unwrap(), &mut updates).unwrap();
        data.db.commit(&updates).unwrap();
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
    assert!(FileVaultStore::desktop_import_incomplete(&local));
}

#[test]
fn upgrade_checks_deferred_credentials_and_broken_history_before_commit() {
    let f = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    let store = f.store();
    let data = store.desktop.as_ref().unwrap();
    data.validate_upgrade().unwrap();
    data.slots.lock().unwrap().insert("host:password:h".into(), "enc:v1:broken".into());
    assert!(data.validate_upgrade().is_err());
    data.slots.lock().unwrap().clear();
    data.view.lock().unwrap()["ai"] = json!({"providers":[{"id":"p","apiKey":"enc:v1:broken"}]});
    assert!(data.validate_upgrade().is_err());
    data.view.lock().unwrap()["ai"] = json!({});
    data.validate_upgrade().unwrap();
    fs::create_dir_all(f.0.join("IndexedDB/app_netcatty_0.indexeddb.leveldb")).unwrap();
    assert!(data.validate_upgrade().is_err());
    assert!(!store.vault_file_path().exists());
}

#[test]
fn incomplete_desktop_never_falls_back_to_an_empty_vault() {
    let f = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    let local = f.0.join("native");
    assert!(db::installed(&f.0, &local).unwrap());
    fs::remove_file(f.0.join("Local Storage/leveldb/CURRENT")).unwrap();
    assert!(db::installed(&f.0, &local).is_err());
    let missing = f.0.join("missing");
    assert!(!db::installed(&missing, &local).unwrap());
    fs::create_dir(&local).unwrap();
    for name in ["desktop-state.pending", "desktop-state.json"] {
        let path = local.join(name);
        fs::write(&path, b"preserve").unwrap();
        assert!(db::installed(&missing, &local).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"preserve");
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn desktop_session_invalid_or_empty_snapshot_alone_does_not_select_a_vault() {
    for raw in ["1", "{", r#"{"version":1,"activeTabId":"vault","tabOrder":[],"sessions":[],"workspaces":[]}"#] {
        let f = Fixture::new(&[(SESSION_RESTORE, raw)]);
        let memory = Arc::new(MemorySecretStore::default());
        assert!(Desktop::open(f.0.clone(), &f.0.join("native"), memory.clone(), memory)
            .unwrap().is_none());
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
    assert!(f.store().load_snapshot().is_err());
    assert_eq!(read(), expected);
    assert_eq!(
        fs::read(f.0.join("native/desktop-state.json")).unwrap(),
        serde_json::to_vec(&native).unwrap()
    );
}

#[test]
fn seed_history_and_preferences_without_rewriting_or_reimporting_cleared_history() {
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
        let db = &store.desktop.as_ref().unwrap().db;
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
        assert_eq!(
            data.connection_logs[0].terminal_data.as_deref(),
            Some("output")
        );
        data.shell_history.clear();
        data.connection_logs.clear();
        store.save_snapshot(&data).unwrap();
        assert_eq!(
            db.read("netcatty_shell_history_v1").unwrap().as_deref(),
            Some(history)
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
fn managed_ssh_sources_and_host_links_round_trip_in_same_desktop_batch() {
    let key = "netcatty_managed_sources_v1";
    let source = json!([{"id":"selected","type":"ssh_config","filePath":"/synthetic/config",
        "groupName":"Team/Ops","lastSyncedAt":123,"lastFileHash":"opaque","future":[4]}]);
    let fixture = Fixture::new(&[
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
        serde_json::from_str::<Value>(&Db::open(&fixture.0).unwrap().read(name).unwrap().unwrap()).unwrap()
    };
    let mut expected = source;
    expected[0]["groupName"] = "Work/Ops".into();
    assert_eq!(read(key),expected);
    assert_eq!(read("netcatty_hosts_v1")[0]["group"],"Work/Ops");
    {
        let store = fixture.store();
        let mut snapshot = store.load_snapshot().unwrap();
        snapshot.payload.extras.insert("managedSources".into(),json!([]));
        snapshot.payload.hosts[0].managed_source_id = None;
        store.save_snapshot(&snapshot).unwrap();
    }
    assert_eq!(read(key),json!([]));
    assert!(read("netcatty_hosts_v1")[0].get("managedSourceId").is_none());
}

#[test]
fn missing_desktop_managed_ssh_key_never_publishes_stale_sidecar_paths() {
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]")]);
    let store = fixture.store();
    let mut sidecar = VaultSnapshot::default();
    sidecar.payload.extras.insert("managedSources".into(),json!([{"id":"other","filePath":"/never/open"}]));
    fs::write(fixture.0.join("native/desktop-state.json"),serde_json::to_vec(&sidecar).unwrap()).unwrap();
    let snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.extras["managedSources"],json!([]));
    store.save_snapshot(&snapshot).unwrap();
    drop(store);
    assert!(Db::open(&fixture.0).unwrap().read("netcatty_managed_sources_v1").unwrap().is_none());
}

#[test]
fn preference_only_profile_seeds_without_attaching_or_keeping_a_database_lock() {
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
    let seed = PreferenceSeed::new();
    let memory = Arc::new(MemorySecretStore::default());
    let open = |slot: &PreferenceSeed| {
        Desktop::open_with_seed(
            fixture.0.clone(), &local, memory.clone(), memory.clone(), slot, || panic!("preferences only"),
        ).unwrap()
    };
    assert!(open(&seed).is_none());
    let (profile, initial) = seed.get().unwrap();
    assert_eq!(profile, &local);
    assert_eq!(initial.local_ui[RETENTION], 100);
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
    fs::create_dir_all(local.join(BACKUPS_DIR_NAME)).unwrap();
    let existing = PreferenceSeed::new();
    assert!(open(&existing).is_none());
    assert!(!existing.get().unwrap().1.local_ui.contains_key(RETENTION));
    let path = local.join(SETTINGS_FILE_NAME);
    fs::write(&path, "existing").unwrap();
    let occupied = PreferenceSeed::new();
    assert!(open(&occupied).is_none());
    assert!(occupied.get().is_none());
    assert_eq!(fs::read_to_string(path).unwrap(), "existing");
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
    let raw = json!({"hosts":[{"id":"h","hostname":"example.invalid","label":"backup"}]}).to_string();
    let secret = Fields::new(Arc::new(CountStore(AtomicUsize::new(0)))).seal(&raw).unwrap();
    for (id, encoding, value) in [
        ("a", "plain-json-v1", raw.as_str()),
        ("b", "safeStorage-v1", &secret[7..]),
        ("c", "future", raw.as_str()),
    ] {
        let path = dir.join(format!("vault-backup-{id}.json"));
        fs::write(path, json!({"id":id, "createdAt":42, "reason":"before_restore",
            "payloadEncoding":encoding,"payloadData":value,"preview":{"hostCount":3},
            "sourceAppVersion":"bad/version"}).to_string()).unwrap();
    }
    symlink(dir.join("vault-backup-a.json"), dir.join("vault-backup-link.json")).unwrap();
    let list = store.backup_history().unwrap();
    assert_eq!(list.len(), 2);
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
    assert!(data.read_payload(&dir.join("vault-backup-a.json"), None, &SyncPayload::default()).is_err());
}

#[test]
fn partial_electron_restore_preserves_absent_collections_but_clears_explicit_arrays() {
    let fixture = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","label":"shared","hostname":"example.invalid","lastConnectedAt":83,"password":"original"}]"#),
        ("netcatty_known_hosts_v1", r#"[{"id":"trust","hostname":"host.invalid","port":2222,"keyType":"ssh-ed25519","publicKey":"fixture","discoveredAt":20}]"#),
        ("netcatty_port_forwarding_v1", r#"[{"id":"forward","label":"test","type":"local","localPort":7000,"bindAddress":"127.0.0.1","createdAt":1}]"#),
    ]);
    let local = fixture.0.join("native");
    let keychain = Arc::new(CountStore(AtomicUsize::new(0)));
    let desktop = Desktop::open(fixture.0.clone(), &local, keychain.clone(), keychain).unwrap();
    let store = FileVaultStore { desktop, root_dir: local, device: None };
    let dir = fixture.0.join("vault-backups");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("vault-backup-test.json");
    let key = generate_backup_key();
    let restore = |payload: Value| {
        fs::write(&path, json!({"id":"test","createdAt":1,"reason":"before_restore",
            "payloadEncoding":"plain-json-v1","payloadData":payload.to_string()}).to_string()).unwrap();
        store.restore_with_backup(&path, &key, 4, BackupVersions::default(), |_,_| Ok(())).unwrap()
    };
    store.edit_snapshot(|doc| {
        doc.completion_history_cleared = true;
        doc.completion_seeded_hosts.push("local".into());
        doc.payload.ai_sessions = Some(vec![json!({"id":"preserved"})]);
        Ok(())
    }).unwrap();
    let kept = restore(json!({"settings":{"terminalFontSize":22}}));
    assert_eq!(kept.payload.known_hosts.len(), 1);
    assert_eq!(kept.payload.port_forwarding_rules.len(), 1);
    assert_eq!(kept.payload.ai_sessions.unwrap().len(), 1);
    assert_eq!(store.desktop.as_ref().unwrap().get_secret("host:password:h").unwrap().as_deref(), Some("original"));
    let cleared = restore(json!({"hosts":[{"id":"h","label":"restored","hostname":"example.invalid"}],
        "knownHosts":[],"portForwardingRules":[],"aiSessions":[]}));
    assert_eq!(cleared.payload.hosts[0].last_connected_at, Some(83));
    let saved = store.load_snapshot().unwrap();
    assert!(saved.payload.known_hosts.is_empty());
    assert!(saved.payload.port_forwarding_rules.is_empty());
    assert!(saved.payload.ai_sessions.unwrap().is_empty());
    assert!(saved.completion_history_cleared);
    assert_eq!(saved.completion_seeded_hosts, ["local"]);
    assert!(store.desktop.as_ref().unwrap().get_secret("host:password:h").unwrap().is_none());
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
    store.edit_snapshot(|s| {
        s.payload.browser_bookmarks.as_mut().unwrap()[0].title = "After".into();
        Ok(())
    }).unwrap();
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
fn browser_bookmark_seed_keeps_site_art_out_of_sync_and_honors_later_deletion() {
    let mut f = Fixture::new(&[("netcatty_notes_v1", "[]")]);
    f.0 = f.0.canonicalize().unwrap(); // The protected reader disallows symlinks, including macOS /var.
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
    store.save_snapshot(&snapshot).unwrap();
    drop(store);
    assert!(f.store().load_snapshot().unwrap().payload.browser_bookmarks.unwrap().is_empty());
    assert_eq!(fs::read_to_string(bookmarks).unwrap(), records);
}

#[test]
fn standalone_browser_bookmarks_only_seed_a_fresh_unlocked_profile() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    fs::create_dir(&dir).unwrap();
    let fixture = Fixture(dir);
    let source = fixture.0.join("source");
    let local = fixture.0.join("local");
    fs::create_dir(&source).unwrap();
    let bookmarks = source.join("host-browser-bookmarks.json");
    let original = r#"[{"id":"one","scope":"all-hosts","url":"https://docs.test/"}]"#;
    fs::write(&bookmarks, original).unwrap();
    fs::write(source.join("host-browser-site-icons.json"),r##"[{"hostId":"h","origin":"https://docs.test","glyph":"文","color":"#123456"}]"##).unwrap();
    browser::remember_source(&source, &local);
    let lock = source.join("app-lock-settings.json");
    fs::write(&lock,r#"{"enabled":true}"#).unwrap();
    assert!(browser::standalone(&source, &local, VaultSnapshot::default()).unwrap().is_none());
    fs::remove_file(lock).unwrap();
    let store = FileVaultStore::with_dir(local.clone());
    let mut initial = VaultSnapshot::default();
    initial.payload.snippets = serde_json::from_value(json!([{"id":"1","label":"Sample","command":"fixture","tags":[]}])).unwrap();
    let seeded = store.initialize_if_absent(initial.clone()).unwrap();
    assert_eq!(seeded.payload.snippets.len(), initial.payload.snippets.len());
    assert_eq!(seeded.payload.browser_bookmarks.unwrap()[0].id,"one");
    assert_eq!(FileVaultStore::browser_site_icons(&local,"h")["https://docs.test"].glyph, "文");
    assert!(!source.join("Local Storage").exists());
    assert_eq!(fs::read_to_string(&bookmarks).unwrap(), original);
    store.edit_snapshot(|s| { s.payload.browser_bookmarks = Some(vec![]);Ok(()) }).unwrap();
    assert!(store.initialize_if_absent(initial.clone()).unwrap().payload.browser_bookmarks.unwrap().is_empty());
    assert!(browser::standalone(&source, &local, initial).unwrap().is_none());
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
    assert_eq!(store.desktop.as_ref().unwrap().db.read("netcatty:commandHistory").unwrap(), Some(raw));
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
fn saved_file_passphrases_preserve_prior_native_entries_and_refuse_conflicts() {
    use crate::default_key_passphrases::DefaultKeyPassphraseFile;
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    let fields = Fields::new(Arc::new(CountStore(AtomicUsize::new(0))));
    let encoded = json!({"/fixtures/a": fields.seal("fixture-a").unwrap()}).to_string();
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]"), (KEY, &encoded)]);
    let legacy = Arc::new(MemorySecretStore::default());
    let raw = json!({"entries":{"/fixtures/b":"fixture-b"}}).to_string();
    legacy.set_secret(SLOT, &raw).unwrap();
    let data = Desktop::open(fixture.0.clone(), &fixture.0.join("native"),
        Arc::new(CountStore(AtomicUsize::new(0))), legacy.clone()).unwrap().unwrap();
    let combined = data.get_secret(SLOT).unwrap().unwrap();
    let map: DefaultKeyPassphraseFile = serde_json::from_str(&combined).unwrap();
    assert_eq!(map.entries.len(), 2);
    // Read-through must not modify either original.
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some(encoded.as_str()));
    assert_eq!(legacy.get_secret(SLOT).unwrap().as_deref(), Some(raw.as_str()));
    legacy.set_secret(SLOT, &json!({"entries":{"/fixtures/a":"fixture-conflict"}}).to_string()).unwrap();
    assert!(data.get_secret(SLOT).is_err());
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some(encoded.as_str()));
    legacy.set_secret(SLOT, &raw).unwrap();
    data.set_secret(SLOT, &combined).unwrap();
    assert!(legacy.get_secret(SLOT).unwrap().is_none());
    let disk: Value = serde_json::from_str(&data.db.read(KEY).unwrap().unwrap()).unwrap();
    assert_eq!(fields.open(disk["/fixtures/a"].as_str().unwrap()).unwrap(), "fixture-a");
    assert_eq!(fields.open(disk["/fixtures/b"].as_str().unwrap()).unwrap(), "fixture-b");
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
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some(raw.as_str()));
}

#[test]
fn saved_file_passphrase_legacy_delete_error_restores_electron_map() {
    const KEY: &str = "netcatty_default_key_passphrases_v1";
    const SLOT: &str = "ssh:default-key-passphrases";
    struct RetainLegacy(MemorySecretStore);
    impl SecretStore for RetainLegacy {
        fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> { self.0.get_secret(key) }
        fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> { self.0.set_secret(key, value) }
        fn delete_secret(&self, _: &str) -> Result<(), DomainError> { Err(invalid()) }
    }
    let fields = Fields::new(Arc::new(CountStore(AtomicUsize::new(0))));
    let raw = json!({"/fixtures/a": fields.seal("fixture-a").unwrap()}).to_string();
    let fixture = Fixture::new(&[("netcatty_hosts_v1", "[]"), (KEY, &raw)]);
    let old = Arc::new(RetainLegacy(MemorySecretStore::default()));
    let legacy = json!({"entries":{"/fixtures/b":"fixture-b"}}).to_string();
    old.set_secret(SLOT, &legacy).unwrap();
    let data = Desktop::open(fixture.0.clone(), &fixture.0.join("native"),
        Arc::new(CountStore(AtomicUsize::new(0))), old.clone()).unwrap().unwrap();
    let combined = data.get_secret(SLOT).unwrap().unwrap();
    assert!(data.set_secret(SLOT, &combined).is_err());
    assert_eq!(data.db.read(KEY).unwrap().as_deref(), Some(raw.as_str()));
    assert_eq!(old.get_secret(SLOT).unwrap().as_deref(), Some(legacy.as_str()));
}

#[test]
fn native_successor_requires_explicit_unattached_proof_and_existing_vault() {
    let root = std::env::temp_dir().join(format!("netcatty-native-health-{}", Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let _cleanup = Fixture(root.clone());
    let secret_store = Arc::new(MemorySecretStore::default());
    let device = Device::new(root.clone(), secret_store.clone());
    let store = FileVaultStore::with_device(root.clone(), device);
    let check = |eligible, proof: Option<&Path>| ai::validate_unattached_upgrade(&store, proof, eligible);
    // Missing original vault never becomes a successful empty default.
    assert!(check(true, Some(&root)).is_err());
    let snapshot: VaultSnapshot = serde_json::from_value(json!({"payload":{"hosts":[{
        "id":"native","hostname":"native.invalid","label":"native only","username":"demo","os":"linux","tags":[],"password":"fixture-secret",
    }]}})).unwrap();
    store.save_snapshot(&snapshot).unwrap();
    check(true, Some(&root)).unwrap();
    assert!(check(false, Some(&root)).is_err()); // legacy migration still requires Desktop ACTIVE
    assert!(check(true, None).is_err());
    assert!(check(true, Some(&root.join("other"))).is_err());

    // An attached or interrupted profile must never fall back to the native branch.
    for marker in ["desktop-selected", "desktop-state.pending", "desktop-state.json"] {
        fs::write(root.join(marker), b"electron\n").unwrap();
        assert!(check(true, Some(&root)).is_err());
        fs::remove_file(root.join(marker)).unwrap();
    }
    let vault = store.vault_file_path();
    let bytes = fs::read(&vault).unwrap();
    for corrupt in [b"corrupt".as_slice(), b"{}".as_slice()] {
        fs::write(&vault, corrupt).unwrap();
        assert!(check(true, Some(&root)).is_err());
    }
    fs::write(&vault, &bytes).unwrap();
    let missing_key = FileVaultStore::with_device(root.clone(),
        Device::new(root.clone(), Arc::new(MemorySecretStore::default())));
    assert!(ai::validate_unattached_upgrade(&missing_key, Some(&root), true).is_err());
    assert_eq!(fs::read(&vault).unwrap(), bytes);
    let link_target = root.join("target.json");
    fs::rename(&vault, &link_target).unwrap();
    std::os::unix::fs::symlink(&link_target, &vault).unwrap();
    assert!(check(true, Some(&root)).is_err());
}

#[test]
fn everyday_optional_settings_do_not_disable_sync_and_backups() {
    let f = Fixture::new(&[
        ("netcatty_hosts_v1", r#"[{"id":"h","hostname":"db","label":"DB"}]"#),
        ("netcatty_terminal_side_panel_auto_open_v1", "not-a-boolean"),
        ("netcatty_term_settings_v1", r#"{"fontSize":"obsolete"}"#),
    ]);
    let store = f.store();
    let data = store.desktop.as_ref().unwrap();
    FileVaultStore::seed_from_db(data.as_ref(), &mut Default::default()).unwrap();
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 1);
    assert!(!data.incomplete.load(Ordering::Acquire));
    let key = generate_backup_key();
    let path = store.create_backup_with_settings(
        "before_restore", 4, &key, BackupVersions::default(), |_| Ok(()),
    ).unwrap().unwrap();
    assert!(path.is_file());
    assert_eq!(store.backup_history().unwrap().len(), 1);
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
