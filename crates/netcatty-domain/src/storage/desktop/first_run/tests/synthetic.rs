//! Cross-platform synthetic LevelDB/IndexedDB first-run & cross-version readback tests.
use super::*;
use crate::storage::desktop::db::{ensure_private_dir, fragment, install_fixture, write_private_file};

pub(super) fn hosts_log(hop: &str) -> Vec<u8> {
    let hosts = serde_json::json!([
        {"id":"a","label":"A","hostname":"a.invalid"},
        {"id":"b","label":"B","hostname":"b.invalid","hostChain":{"hostIds":[hop]}}
    ]);
    let mut batch = 1u64.to_le_bytes().to_vec();
    batch.extend(2u32.to_le_bytes());
    batch.extend_from_slice(b"\x01\x07VERSION\x011\x01");
    let key = b"_app://netcatty\0\x01netcatty_hosts_v1";
    batch.push(key.len() as u8);
    batch.extend_from_slice(key);
    let value = format!("\x01{hosts}");
    let mut len = value.len();
    while len >= 128 {
        batch.push((len as u8) | 128);
        len >>= 7;
    }
    batch.push(len as u8);
    batch.extend_from_slice(value.as_bytes());
    fragment(&batch)
}

#[test]
fn only_installed_persistent_mcp_preserves_the_local_switch() {
    for (mode, flag, expected) in [
        (Some("persistent"), Some("true"), true),
        (Some("persistent"), Some("false"), false),
        (Some("persistent"), Some("1"), false),
        (Some("persistent"), None, false),
        (Some("temporary"), Some("true"), false),
        (Some("unknown"), Some("true"), false),
        (None, Some("true"), false),
    ] {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
        let root = dir.join(ELECTRON_NAME);
        let mut rows = vec![
            ("netcatty_hosts_v1", "[]"),
            ("netcatty_ai_external_mcp_http_enabled_v1", "true"),
            ("netcatty_ai_external_mcp_http_allow_custom_bind_v1", "true"),
            ("netcatty_ai_external_mcp_http_listen_address_v1", "0.0.0.0"),
        ];
        if let Some(mode) = mode {
            rows.push((chat::MCP_MODE, mode));
        }
        if let Some(flag) = flag {
            rows.push(("netcatty_ai_external_mcp_enabled_v1", flag));
        }
        install_fixture(&root, &rows);
        {
            let db = Db::open(&root).unwrap();
            let prefs = FileVaultStore::standalone_preferences(&db, &dir.join("native")).unwrap();
            assert!(!prefs.settings.external_mcp_enabled);
            let http = &prefs.local_ui["netcatty_ai_external_mcp_http"];
            assert_eq!(http["enabled"], false);
            assert_eq!(http["allowCustomBind"], false);
            assert_eq!(persistent_mcp_enabled(&db, &prefs, &root, Some(&dir)), expected);
            assert!(!persistent_mcp_enabled(&db, &prefs, &root, None));
            assert!(!persistent_mcp_enabled(&db, &prefs, &dir.join("data"), Some(&dir)));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn first_run_hands_off_device_journals_once_after_authorization() {
    for flag in ["false", "true", "invalid"] {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
        let root = dir.join(ELECTRON_NAME);
        install_fixture(&root, &[
            ("netcatty_restore_previous_session_v1", flag),
            ("netcatty_session_restore_v1", "tree"),
            ("netcatty_sftp_transfer_center_v1", "journal"),
        ]);
        let native = dir.join("native");
        let store = FileVaultStore::with_dir(native.clone()).with_journal_import(|root, _, tree, tasks| {
            assert!(root.join(SETTINGS_FILE_NAME).is_file());
            assert_eq!(tasks, Some("journal"));
            fs::write(root.join("observed"), tree.unwrap_or("disabled")).unwrap();
            true
        });
        store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap().unwrap();
        let observed = native.join("observed");
        assert_eq!(fs::read_to_string(&observed).unwrap(), if flag == "true" { "tree" } else { "disabled" });
        fs::remove_file(&observed).unwrap();
        store.confirm_desktop_import().unwrap();
        store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
        assert!(!observed.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn confirmed_journals_do_not_depend_on_managed_sources_or_bypass_a_lock() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let native = dir.join("native");
    install_fixture(&root, &[
        ("netcatty_hosts_v1", r#"[{"id":"a","label":"A","hostname":"a.invalid","username":"alice","port":22}]"#),
        ("netcatty_session_restore_v1", "previous"),
    ]);
    let store = FileVaultStore::with_dir(native.clone());
    store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap().unwrap();
    store.confirm_desktop_import().unwrap();
    write_private_file(&native.join(".electron-metadata-v1"), b"1");
    let store = store.with_journal_import(|root, _, tree, _| {
        fs::write(root.join("observed"), tree.unwrap()).unwrap();
        true
    });
    let boot = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
    let lock = root.join("app-lock-settings.json");
    let observed = native.join("observed");
    write_private_file(&lock, br#"{"enabled":true}"#);
    boot();
    assert!(!observed.exists());
    fs::remove_file(lock).unwrap();
    boot();
    assert_eq!(fs::read_to_string(&observed).unwrap(), "previous");
    fs::remove_file(&observed).unwrap();
    boot();
    assert!(!observed.exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_run_auto_update() {
    let off = r#"{"enabled":false}"#;
    let mut observed = Vec::new();
    for (file, local) in [
        (Some(off), None),
        (Some(off), Some("true")),
        (Some(r#"{"enabled":true}"#), Some("false")),
        (Some("{"), Some("false")),
        (Some("{"), Some("true")),
        (Some(r#"{"enabled":"false"}"#), Some("true")),
        (None, None),
        (Some(off), Some("no-db")),
        (None, Some("no-db")),
    ] {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        let root = dir.join("data");
        ensure_private_dir(&dir);
        ensure_private_dir(&root);
        write_private_file(&dir.join("auto-update-pref.json"), off.as_bytes());
        if let Some(raw) = file {
            write_private_file(&root.join("auto-update-pref.json"), raw.as_bytes());
        }
        if local != Some("no-db") {
            let (key, value) = match local {
                Some(flag) => ("netcatty_auto_update_enabled_v1", flag),
                None => ("netcatty_hosts_v1", "[]"),
            };
            install_fixture(&root, &[(key, value)]);
        }
        let native = root.join("netcatty-gpui");
        let store = FileVaultStore::with_dir(native.clone());
        let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
        import();
        let path = native.join(SETTINGS_FILE_NAME);
        if path.exists() {
            let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            observed.push(doc["settings"]["systemPrefs"]["autoUpdateEnabled"].as_bool());
            assert_ne!(local, Some("no-db"));
            store.confirm_desktop_import().unwrap();
            doc["settings"]["systemPrefs"]["autoUpdateEnabled"] = true.into();
            let changed = serde_json::to_vec(&doc).unwrap();
            fs::write(&path, &changed).unwrap();
            assert!(import().is_none());
            assert_eq!(fs::read(path).unwrap(), changed);
        } else {
            assert!(!store.vault_file_path().exists());
            assert_eq!(local, Some("no-db"));
            let mut initial = SettingsDiskEnvelope::default();
            inherit_update_opt_out(&root, &mut initial);
            observed.push(
                initial
                    .settings
                    .extras
                    .get("systemPrefs")
                    .and_then(|v| v["autoUpdateEnabled"].as_bool()),
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
    assert_eq!(
        observed,
        [
            Some(false),
            Some(false),
            Some(false),
            Some(false),
            Some(true),
            Some(true),
            None,
            Some(false),
            None
        ]
    );
}

#[test]
fn malformed_system_preferences_are_only_repaired_in_a_new_seed() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let native = root.join("netcatty-gpui");
    ensure_private_dir(&root);
    ensure_private_dir(&native);
    write_private_file(&root.join("auto-update-pref.json"), br#"{"enabled":false}"#);
    for broken in [json!(null), json!([]), json!(3), json!("bad")] {
        let mut seed = SettingsDiskEnvelope::default();
        seed.settings
            .extras
            .insert("systemPrefs".into(), broken.clone());
        inherit_update_opt_out(&root, &mut seed);
        assert_eq!(
            seed.settings.extras["systemPrefs"]["autoUpdateEnabled"],
            false
        );
        let bytes = serde_json::to_vec(&json!({"settings":{"systemPrefs":broken}})).unwrap();
        let path = native.join(SETTINGS_FILE_NAME);
        fs::write(&path, &bytes).unwrap();
        let store = FileVaultStore::with_dir(native.clone());
        assert!(store
            .import_from(&root, VaultSnapshot::default, |_| panic!())
            .unwrap()
            .is_none());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn first_run_keeps_a_disabled_forward_after_its_host_was_deleted() {
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let forwards = json!([
        {"id":"db","label":"DB","type":"local","bindAddress":"127.0.0.1","localPort":15432,
         "remoteHost":"db.invalid","remotePort":5432,"hostId":"deleted","createdAt":1,
         "autoStart":false,"autoReconnect":false,"status":"active"},
        {"id":"socks","label":"SOCKS","type":"dynamic","bindAddress":"127.0.0.1",
         "localPort":1080,"hostId":"ssh","createdAt":2,"autoStart":true}
    ]);
    install_fixture(
        &root,
        &[
            ("netcatty_hosts_v1", r#"[{"id":"ssh","label":"SSH","hostname":"ssh.invalid"}]"#),
            ("netcatty_port_forwarding_v1", &forwards.to_string()),
        ],
    );
    let native = root.join("netcatty-gpui");
    let store = FileVaultStore::with_dir(native.clone());
    let report = store
        .import_from(&root, VaultSnapshot::default, |count| {
            assert_eq!(count, 1);
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!(report.skipped_forwards, 0);
    store.confirm_desktop_import().unwrap();

    let reopened = FileVaultStore::with_dir(native);
    let rules = reopened.load_snapshot().unwrap().payload.port_forwarding_rules;
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].host_id.as_deref(), Some("deleted"));
    assert_eq!(rules[0].auto_start, Some(false));
    assert_eq!(rules[0].auto_reconnect, Some(false));
    assert_eq!(rules[0].status, crate::models::PortForwardStatus::Inactive);
    assert_eq!(rules[0].remote_port, Some(5432));
    assert_eq!(rules[1].host_id.as_deref(), Some("ssh"));
    assert_eq!(rules[1].auto_start, Some(true));
    let denied = FileVaultStore::with_dir(root.join("denied"));
    denied.import_from(&root, VaultSnapshot::default, |_| false).unwrap().unwrap();
    denied.confirm_desktop_import().unwrap();
    let saved = denied.load_snapshot().unwrap();
    assert_eq!(saved.payload.port_forwarding_rules, rules);
    assert_eq!(saved.manual_forward_ids, ["socks"]);
    assert!(serde_json::to_value(saved.payload).unwrap().get("manualForwardIds").is_none());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixed_address_book_and_invalid_history_rows_are_recoverable_but_missing_manifests_are_not() {
    for portable in [false, true] {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(Uuid::new_v4().to_string());
        ensure_private_dir(&dir);
        let root = dir.join(if portable {
            "USB space/data"
        } else {
            "netcatty"
        });
        if portable {
            ensure_private_dir(&dir.join("USB space"));
        }
        ensure_private_dir(&root);
        let native = if portable { &root } else { &dir }.join("netcatty-gpui");
        ensure_private_dir(&root.join("Local Storage"));
        let db = root.join("Local Storage/leveldb");
        ensure_private_dir(&db);
        write_private_file(&db.join("LOCK"), &[]);
        write_private_file(
            &db.join("MANIFEST-000001"),
            &fragment(b"\x01\x1aleveldb.BytewiseComparator\x02\x02"),
        );
        let log = db.join("000002.log");
        let store = FileVaultStore::with_dir(native.clone());
        let import = || {
            store.import_from(&root, VaultSnapshot::default, |_| {
                panic!("unexpected connection")
            })
        };
        assert!(import().is_err());
        assert!(!store.vault_file_path().exists());
        assert!(!native.join(SETTINGS_FILE_NAME).exists());
        assert!(!native.join(health::RECEIPT).exists());
        write_private_file(&db.join("CURRENT"), b"MANIFEST-000001\n");
        write_private_file(&log, &hosts_log("missing"));
        assert_eq!(import().unwrap().unwrap().imported_hosts, 1);
        store.confirm_desktop_import().unwrap();
        assert!(FileVaultStore::desktop_import_incomplete(&native));
        assert!(import().unwrap().is_none());
        assert_eq!(store.load_snapshot().unwrap().payload.hosts[0].id, "a");
        assert_eq!(fs::read(&log).unwrap(), hosts_log("missing"));
        write_private_file(&log, &hosts_log("a"));
        ensure_private_dir(&root.join("IndexedDB"));
        let idb = root.join("IndexedDB/app_netcatty_0.indexeddb.leveldb");
        ensure_private_dir(&idb);
        write_private_file(&idb.join("LOCK"), &[]);
        let fresh = FileVaultStore::with_dir(dir.join("fresh"));
        assert!(fresh.import_from(&root, VaultSnapshot::default, |_| false).is_err());
        assert!(!fresh.vault_file_path().exists());
        assert!(FileVaultStore::desktop_import_incomplete(&native));
        write_private_file(&idb.join("CURRENT"), b"MANIFEST-000001\n");
        write_private_file(
            &idb.join("MANIFEST-000001"),
            &fragment(b"\x01\x08idb_cmp1\x02\x02"),
        );
        let wal = idb.join("000002.log");
        for (name, table) in [
            ("netcatty_ai_sessions", "sessions"),
            ("netcatty_connection_log_terminal_data", "entries"),
        ] {
            let be = |s: &str| s.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<_>>();
            let mut key = vec![0, 0, 0, 0, 201];
            for text in ["app_netcatty_0", name] {
                key.push(text.len() as u8);
                key.extend(be(text));
            }
            let mut batch = 1u64.to_le_bytes().to_vec();
            batch.extend(3u32.to_le_bytes());
            for (key, value) in [
                (key, vec![1]),
                (vec![0, 1, 0, 0, 50, 1, 0], be(table)),
                (vec![0, 1, 1, 1, 1, 1, 0, b'x'], vec![1, 255]),
            ] {
                batch.extend([1, key.len() as u8]);
                batch.extend(key);
                batch.push(value.len() as u8);
                batch.extend(value);
            }
            write_private_file(&wal, &fragment(&batch));
            let fresh = FileVaultStore::with_dir(dir.join(table));
            assert_eq!(fresh.import_from(&root, VaultSnapshot::default, |_| false).unwrap().unwrap().imported_hosts, 2);
            assert!(FileVaultStore::desktop_import_incomplete(fresh.root_dir()));
            assert_eq!(fs::read(&wal).unwrap(), fragment(&batch));
        }
        fs::rename(&idb, dir.join("saved-idb")).unwrap();
        assert!(import().unwrap().is_some());
        assert!(!FileVaultStore::desktop_import_incomplete(&native));
        assert!(native.join(SETTINGS_FILE_NAME).is_file());
        let reopened = FileVaultStore::with_dir(native);
        let hosts = reopened.load_snapshot().unwrap().payload.hosts;
        assert_eq!(
            hosts.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(hosts[1].host_chain.as_ref().unwrap().host_ids, ["a"]);
        assert!(import().unwrap().is_none());
        assert_eq!(fs::read(log).unwrap(), hosts_log("a"));
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn unsafe_hosts_are_editable_but_never_targets_or_credential_sources() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let store = FileVaultStore::with_dir(dir.join("native"));
    let rows = json!([
        {"id":"safe","label":"OK","hostname":"ok.invalid","futureHint":"retained"},
        {"id":"x","hostname":"broken.invalid","port":"wrong"},
        {"id":"r","label":"Route","hostname":"route.invalid","proxyProfileId":"missing","password":"hidden-marker"},
        {"id":"l","label":"Local","hostname":"localhost","protocol":"local","localShell":"sh","localShellArgs":["-c","exit 1"]},
        {"id":"j","label":"Jump","hostname":"j.invalid","hostChain":{"hostIds":["r"]}},
        {"id":"p","label":"Port","hostname":"p.invalid","port":{"password":"hidden-marker"}}
    ]);
    install_fixture(&root, &[("netcatty_hosts_v1", &rows.to_string())]);
    let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
    import().unwrap();
    store.confirm_desktop_import().unwrap();
    let first = store.load_snapshot().unwrap();
    assert_eq!(first.payload.hosts.len(), 6);
    assert_eq!(first.payload.hosts[0].extras["futureHint"], "retained");
    let blocked = &first.payload.hosts[1..];
    assert!(blocked.iter().all(|h| h.desktop_execution_error().is_some()));
    assert_eq!(blocked[1].proxy_profile_id.as_deref(), Some("missing"));
    assert!(blocked[2].local_shell_args.is_none());
    assert_eq!(blocked[3].host_chain.as_ref().unwrap().host_ids, ["r"]);
    assert!(!serde_json::to_string(&first).unwrap().contains("hidden-marker"));
    assert_eq!(serde_json::to_value(&first.payload).unwrap()["hosts"][1]["port"], "wrong");
    store.edit_snapshot(|v| {
        let host = &mut v.payload.hosts[1];
        host.label = "Edited".into();
        host.notes = Some("Local note".into());
        host.order = Some(100);
        host.ssh_input_compatibility = Some(false);
        Ok(())
    }).unwrap();
    let edited = fs::read(store.vault_file_path()).unwrap();
    assert!(import().is_none());
    assert_eq!(edited, fs::read(store.vault_file_path()).unwrap());
    assert_eq!(store.load_snapshot().unwrap().payload.hosts[1].label, "Edited");
    let mut fixed = rows;
    fixed[1]["port"] = 2022.into();
    fixed[1]["label"] = "Old label".into();
    fixed[1]["hostname"] = "other.invalid".into();
    install_fixture(&root, &[("netcatty_hosts_v1", &fixed.to_string())]);
    assert!(import().is_none());
    assert_eq!(edited, fs::read(store.vault_file_path()).unwrap());
    fixed[1]["hostname"] = "broken.invalid".into();
    install_fixture(&root, &[("netcatty_hosts_v1", &fixed.to_string())]);
    assert!(import().is_none());
    let after = store.load_snapshot().unwrap();
    assert_eq!(after.payload.hosts.len(), 6);
    assert!(after.payload.hosts[1].desktop_execution_error().is_none());
    assert_eq!(after.payload.hosts[1].label, "Edited");
    assert_eq!(after.payload.hosts[1].port, Some(2022));
    assert_eq!(after.payload.hosts[1].notes.as_deref(), Some("Local note"));
    assert_eq!(after.payload.hosts[1].order, Some(100));
    assert_eq!(after.payload.hosts[1].ssh_input_compatibility, Some(false));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn explicit_port_repair_revalidates_the_original_route_and_survives_retry() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let native = dir.join("native");
    let device = Device::new(native.clone(), std::sync::Arc::new(MemorySecretStore::default()));
    let store = FileVaultStore::with_device(native, device);
    let rows = json!([
        {"id":"a","label":"A","hostname":"a.invalid","port":70000,"futureColor":"amber"},
        {"id":"b","hostname":"b.invalid","port":"wrong","proxyProfileId":"missing"},
        {"id":"c","hostname":"c.invalid","port":"wrong","hostChain":{"hostIds":["b"]}}
    ]);
    install_fixture(&root, &[("netcatty_hosts_v1", &rows.to_string())]);
    let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
    import().unwrap();
    store.confirm_desktop_import().unwrap();
    let mut snap = store.load_snapshot().unwrap();
    assert_eq!(snap.payload.hosts.len(), 3);
    assert!(snap.payload.hosts.iter().all(|h| h.desktop_execution_error().is_some()));
    assert_eq!(serde_json::to_value(&snap.payload).unwrap()["hosts"][0]["port"], 70000);
    snap.payload.hosts[0].port = Some(2288);
    store.edit_snapshot(|s| { *s = snap; Ok(()) }).unwrap();
    assert!(import().is_none());
    let after = store.load_snapshot().unwrap();
    assert_eq!(after.payload.hosts.len(), 3);
    assert!(after.payload.hosts[1..].iter().all(|h| h.desktop_execution_error().is_some()));
    let saved = &after.payload.hosts[0];
    assert!(saved.desktop_execution_error().is_none());
    assert_eq!(saved.id, "a");
    assert_eq!(saved.port, Some(2288));
    assert_eq!(saved.extras["futureColor"], "amber");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn managed_metadata_survives_upgrade_without_granting_file_access_or_replaying_deletions() {
    for partial in [false, true] {
        let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
        let root = dir.join("source");
        let native = dir.join("native");
        let store = FileVaultStore::with_dir(native.clone());
        let sources = json!([{"type":"ssh_config","id":"s","groupName":"Ops",
            "filePath":dir.join("config"),"lastSyncedAt":42,"futureColor":"blue"}]);
        install_fixture(&root, &[
            ("netcatty_hosts_v1", r#"[{"id":"a","label":"A","hostname":"a.invalid","username":"alice","group":"Ops/DB","managedSourceId":"s","port":22}]"#),
            ("netcatty_managed_sources_v1", &sources.to_string()),
            ("netcatty_notes_v1", if partial { "[null]" } else { "[]" }),
        ]);
        let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
        import().unwrap();
        store.confirm_desktop_import().unwrap();
        let current = || store.load_snapshot().unwrap().payload;
        assert_eq!(current().extras["managedSources"], sources);
        // Model the pre-fix vault, which stored membership but not its source.
        store.edit_snapshot(|s| {
            s.payload.extras.remove("managedSources");
            s.payload.hosts[0].label = "Edited".into();
            Ok(())
        }).unwrap();
        let lock = root.join("app-lock-settings.json");
        write_private_file(&lock, br#"{"enabled":true}"#);
        assert!(import().is_none());
        assert!(!current().extras.contains_key("managedSources"));
        fs::remove_file(lock).unwrap();
        assert!(import().is_none());
        assert_eq!(current().extras["managedSources"], sources);
        assert_eq!(current().hosts[0].label, "Edited");
        assert_eq!(FileVaultStore::desktop_import_incomplete(&native), partial);
        assert!(!native.join("managed-ssh-files.json").exists());
        assert!(!dir.join("config").exists());
        store.edit_snapshot(|s| {
            s.payload.extras.insert("managedSources".into(), json!([]));
            s.payload.hosts[0].managed_source_id = None;
            Ok(())
        }).unwrap();
        let before = fs::read(store.vault_file_path()).unwrap();
        assert!(import().is_none());
        assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn mixed_collections_preserve_healthy_rows_and_local_edits_across_retry() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let native = dir.join("native");
    let store = FileVaultStore::with_dir(native.clone());
    let source = |bad: bool, pending: bool| {
        let mut notes = vec![json!({"id":"n","content":"body","tags":["ok",5],"future":true})];
        notes.extend([json!({"title":"legacy"}), json!({"title":"legacy"})]);
        notes.push(if bad { Value::Null } else { json!({"id":"new","content":"recovered"}) });
        install_fixture(&root, &[
            ("netcatty_hosts_v1", if bad { r#"[{"id":"h","hostname":"h.invalid","label":"H","keywordHighlightEnabled":5},null]"# }
                else { r#"[{"id":"h","hostname":"h.invalid","label":"H","keywordHighlightEnabled":false},{"id":"app","hostname":"app.invalid","label":"App"}]"# }),
            ("netcatty_port_forwarding_v1", r#"[{"id":"pf","label":"DB","type":"local","bindAddress":"127.0.0.1","localPort":15432,"remoteHost":"db.invalid","remotePort":5432,"hostId":"app","createdAt":1,"autoStart":false,"autoReconnect":false}]"#),
            ("netcatty_notes_v1", &json!(notes).to_string()),
            ("netcatty_snippets_v1", r#"[{"id":"s","label":"Inspect","command":"date","tags":17,"description":"kept"}]"#),
            ("netcatty_known_hosts_v1", if bad { r#"[{"id":"pin","port":22,"hostname":"one","keyType":"ssh-ed25519","publicKey":"SHA256:abc","discoveredAt":2},{"id":"bad","port":0}]"# } else { r#"[{"id":"pin","port":22,"hostname":"one","keyType":"ssh-ed25519","publicKey":"SHA256:abc","discoveredAt":2}]"# }),
            ("netcatty_groups_v1", if bad { r#"["ops",false]"# } else { r#"["ops"]"# }),
            ("netcatty_identities_v1", if pending { "{" } else { "[]" }),
        ]);
    };
    source(true, true);
    let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
    import().unwrap();
    store.confirm_desktop_import().unwrap();
    let snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.payload.notes[0].extras["future"], true);
    assert_eq!(snapshot.payload.snippets[0].description.as_deref(), Some("kept"));
    assert_eq!(snapshot.payload.known_hosts.len(), 1);
    assert_eq!(snapshot.payload.custom_groups, ["ops"]);
    assert_eq!(snapshot.payload.hosts.len(), 1);
    assert_eq!(snapshot.payload.port_forwarding_rules[0].host_id.as_deref(), Some("app"));
    store.edit_snapshot(|v| {
        v.payload.notes[0].content = "local".into();
        v.payload.notes.remove(1);
        Ok(())
    }).unwrap();
    let before = fs::read(store.vault_file_path()).unwrap();
    assert!(import().is_none());
    assert_eq!(before, fs::read(store.vault_file_path()).unwrap());
    // The original LevelDB can no longer be opened, but the confirmed
    // native profile is usable. A pending native journal still takes priority.
    fs::remove_file(root.join("Local Storage/leveldb/LOCK")).unwrap();
    assert!(import().is_none());
    assert!(FileVaultStore::desktop_import_incomplete(&native));
    assert_eq!(before, fs::read(store.vault_file_path()).unwrap());
    let journal = native.join(".electron-repair");
    fs::write(&journal, b"{").unwrap();
    assert!(store.import_from(&root, VaultSnapshot::default, |_| false).is_err());
    fs::remove_file(journal).unwrap();
    source(false, true);
    assert!(import().is_none());
    assert!(FileVaultStore::desktop_import_incomplete(&native));
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 2);
    source(false, false);
    import().unwrap();
    assert!(import().is_none());
    let payload = store.load_snapshot().unwrap().payload;
    assert_eq!(payload.hosts[0].extras["keywordHighlightEnabled"], false);
    assert_eq!(payload.port_forwarding_rules[0].host_id.as_deref(), Some("app"));
    assert_eq!(payload.port_forwarding_rules[0].auto_start, Some(false));
    let notes = payload.notes;
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[0].content, "local");
    assert_eq!(notes[1].id, snapshot.payload.notes[2].id);
    assert_eq!(notes[2].content, "recovered");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unusable_collections_stay_recoverable_without_publishing_an_empty_sync_source() {
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let native = dir.join("native");
    let store = FileVaultStore::with_dir(native.clone());
    install_fixture(&root, &[("netcatty_hosts_v1", "[false]"), ("netcatty_snippets_v1", "{"), ("netcatty_notes_v1", "null")]);
    let import = || store.import_from(&root, VaultSnapshot::default, |_| panic!()).unwrap();
    import().unwrap();
    store.confirm_desktop_import().unwrap();
    assert!(store.load_snapshot().unwrap().payload.hosts.is_empty());
    assert!(FileVaultStore::desktop_import_incomplete(&native));
    assert!(import().is_none());
    install_fixture(&root, &[("netcatty_hosts_v1", r#"[{"id":"a","label":"A","hostname":"one.invalid"}]"#)]);
    assert_eq!(import().unwrap().imported_hosts, 1);
    assert!(!FileVaultStore::desktop_import_incomplete(&native));
    assert!(import().is_none());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cross_version_readback_of_settings_themes_shortcuts_notes_images_snippets_and_history() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("nc-xver-{}", Uuid::new_v4()));
    let root = base.join("electron");
    let local = base.join("native");
    ensure_private_dir(&base);
    ensure_private_dir(&root);

    let png = "![图](data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=)";
    let custom_theme = json!([{
        "id": "custom-nord-lab",
        "name": "Lab Nord",
        "type": "dark",
        "colors": {
            "background": "#1e222a",
            "foreground": "#eceff4",
            "cursor": "#88c0d0",
            "selection": "#434c5e",
            "black": "#3b4252", "red": "#bf616a", "green": "#a3be8c", "yellow": "#ebcb8b",
            "blue": "#81a1c1", "magenta": "#b48ead", "cyan": "#88c0d0", "white": "#e5e9f0",
            "brightBlack": "#4c566a", "brightRed": "#bf616a", "brightGreen": "#a3be8c", "brightYellow": "#ebcb8b",
            "brightBlue": "#81a1c1", "brightMagenta": "#b48ead", "brightCyan": "#8fbcbb", "brightWhite": "#eceff4"
        }
    }]);
    let shortcuts = json!({
        "version": 4,
        "origin": "electron-lab",
        "bindings": {
            "quick-switch": {"pc": "Disabled", "mac": "⌘ + K", "extra": [{"pc": "Ctrl + F9"}]},
            "new-tab": {"pc": "Ctrl + Shift + T"}
        }
    });
    let term_settings = json!({
        "fontWeight": 500,
        "cursorShape": "bar",
        "autoCloseOnExit": true,
        "shiftEnterNewlineText": "\\n",
        "scrollOnInput": false
    });
    let notes = json!([{
        "id": "note-img",
        "title": "运维笔记",
        "content": format!("Header\n{png}"),
        "group": "Ops/Runbooks",
        "createdAt": 100,
        "updatedAt": 200,
        "futureField": {"keep": true}
    }]);
    let snippets = json!([{
        "id": "snip-deploy",
        "label": "Deploy Script",
        "command": "echo {{env}} && uname -a",
        "package": "Deploy"
    }]);
    let snippet_vars = json!({
        "snip-deploy": {"env": "staging-测试"}
    });
    let shell_history = json!([{
        "id": "cmd-1", "hostId": "app", "hostLabel": "App",
        "command": "systemctl status nginx", "sessionId": "s1", "timestamp": 500
    }]);
    let conn_logs = json!([{
        "id": "log-1", "hostId": "app", "hostLabel": "App", "hostname": "app.invalid",
        "username": "ops", "protocol": "ssh", "startTime": 600,
        "localUsername": "user", "localHostname": "local", "saved": true,
        "recordings": [{"id": "rec-1", "startedAt": 600, "endedAt": 610, "durationMs": 10, "bytes": 128}]
    }]);
    let replay_map = json!({"log-1": "legacy replay 终端回放"});
    let completions = json!({
        "clearGeneration": 2,
        "version": 1,
        "entries": [{"command": "kubectl get pods", "hostId": "local-terminal", "os": "linux", "frequency": 4, "createdAt": 1, "lastUsedAt": 9}]
    });
    let hosts = json!([
        {"id": "jump", "label": "Jump", "hostname": "jump.invalid", "username": "ops", "port": 22},
        {"id": "app", "label": "App 🐈", "hostname": "app.invalid", "sftpSudo": true, "group": "Prod", "hostChain": {"hostIds": ["jump"]}, "proxyProfileId": "gw"}
    ]);
    let proxies = json!([
        {"id": "gw", "label": "Gateway", "createdAt": 1, "config": {"type": "socks5", "host": "proxy.invalid", "port": 1080}}
    ]);
    let group_configs = json!([
        {"path": "Prod", "username": "deploy", "port": 2222}
    ]);
    let forwards = json!([
        {"id": "pf-1", "label": "DB", "type": "local", "bindAddress": "127.0.0.1", "localPort": 15432, "remoteHost": "db.invalid", "remotePort": 5432, "hostId": "app", "createdAt": 1, "autoStart": false, "autoReconnect": false, "status": "active", "error": "old"},
        {"id":"pf-2","label":"SOCKS","type":"dynamic","bindAddress":"127.0.0.1","localPort":18181,
         "remoteHost":"","hostId":"app","createdAt":2,"autoStart":false,"autoReconnect":false,"status":"inactive"}
    ]);

    let custom_theme_s = custom_theme.to_string();
    let shortcuts_s = shortcuts.to_string();
    let term_s = term_settings.to_string();
    let notes_s = notes.to_string();
    let snippets_s = snippets.to_string();
    let snippet_vars_s = snippet_vars.to_string();
    let shell_history_s = shell_history.to_string();
    let conn_logs_s = conn_logs.to_string();
    let replay_map_s = replay_map.to_string();
    let completions_s = completions.to_string();
    let hosts_s = hosts.to_string();
    let proxies_s = proxies.to_string();
    let group_configs_s = group_configs.to_string();
    let forwards_s = forwards.to_string();

    install_fixture(
        &root,
        &[
            ("netcatty_theme_v1", "dark"),
            ("netcatty_ui_language_v1", "zh-CN"),
            ("netcatty_term_font_size_v1", "18|2|origin"),
            ("netcatty_custom_themes_v1", &custom_theme_s),
            ("netcatty_hotkey_scheme_v1", "pc"),
            ("netcatty_custom_key_bindings_v1", &shortcuts_s),
            ("netcatty_term_settings_v1", &term_s),
            ("netcatty_window_opacity_v1", r#"{"version":2,"opacity":1,"preferredOpacity":0.75}"#),
            ("netcatty_notes_v1", &notes_s),
            ("netcatty_note_groups_v1", r#"["Ops/Runbooks"]"#),
            ("netcatty_snippets_v1", &snippets_s),
            ("netcatty_snippet_packages_v1", r#"["Deploy"]"#),
            ("netcatty_snippet_var_values_v1", &snippet_vars_s),
            ("netcatty_shell_history_v1", &shell_history_s),
            ("netcatty_connection_logs_v1", &conn_logs_s),
            ("netcatty_connection_log_terminal_data_v1", &replay_map_s),
            ("netcatty:commandHistoryCleared", "true"),
            ("netcatty:commandHistory", &completions_s),
            ("netcatty_hosts_v1", &hosts_s),
            ("netcatty_proxy_profiles_v1", &proxies_s),
            ("netcatty_group_configs_v1", &group_configs_s),
            ("netcatty_groups_v1", r#"["Prod"]"#),
            ("netcatty_port_forwarding_v1", &forwards_s),
        ],
    );
    write_private_file(
        &root.join("host-browser-bookmarks.json"),
        br#"[{"id":"bm-1","hostId":"app","title":"Metrics","url":"https://metrics.invalid"}]"#,
    );

    let store = FileVaultStore::with_dir(local.clone());
    let report = store
        .import_from(&root, VaultSnapshot::default, |_| panic!("manual forward only"))
        .unwrap()
        .unwrap();
    assert_eq!(report.imported_hosts, 2);
    assert!(store.desktop_import_pending().unwrap());
    store.confirm_desktop_import().unwrap();
    assert!(!store.desktop_import_pending().unwrap());

    // 1. Verify Settings, Custom Themes, Shortcuts, Terminal Migrations, and Snippet Vars
    let mut raw_prefs: Value =
        serde_json::from_slice(&fs::read(local.join(SETTINGS_FILE_NAME)).unwrap()).unwrap();
    electron::unpack_settings(&mut raw_prefs).unwrap();
    let prefs: SettingsDiskEnvelope = serde_json::from_value(raw_prefs).unwrap();
    assert_eq!(prefs.settings.theme, "dark");
    assert_eq!(prefs.settings.ui_language, "zh-CN");
    assert_eq!(prefs.settings.terminal_font_size, 18.0);
    assert_eq!(prefs.settings.custom_terminal_themes.len(), 1);
    assert_eq!(prefs.settings.custom_terminal_themes[0]["id"], "custom-nord-lab");
    assert_eq!(prefs.settings.extras["hotkeyScheme"], "pc");
    assert_eq!(
        prefs.settings.custom_key_bindings["quick-switch"].pc.as_deref(),
        Some("Disabled")
    );
    assert_eq!(
        prefs.settings.custom_key_bindings["quick-switch"].extra[0].pc.as_deref(),
        Some("Ctrl + F9")
    );
    // Unmigrated materialized defaults must migrate once to GPUI/Electron new defaults
    assert!(!prefs.settings.terminal_settings.auto_close_on_exit);
    assert_eq!(prefs.settings.terminal_settings.shift_enter_newline_text, r"\e\r");
    assert!(!prefs.settings.terminal_settings.scroll_on_input);
    assert_eq!(
        prefs.settings.extras["netcatty_snippet_var_values_v1"]["snip-deploy"]["env"],
        "staging-测试"
    );

    // 2. Verify Notes (+ PNG + unknown field), Snippets, History, Replay, Recordings, Completions, Bookmarks
    let mut snap = store.load_snapshot().unwrap();
    assert_eq!(snap.payload.notes.len(), 1);
    assert!(snap.payload.notes[0].content.contains(png));
    assert_eq!(snap.payload.notes[0].extras["futureField"]["keep"], true);
    assert_eq!(snap.payload.note_groups, ["Ops/Runbooks"]);
    assert_eq!(snap.payload.snippets[0].command, "echo {{env}} && uname -a");
    assert_eq!(snap.payload.snippet_packages, ["Deploy"]);
    assert_eq!(snap.shell_history[0].command, "systemctl status nginx");
    assert_eq!(
        snap.connection_logs[0].terminal_data.as_deref(),
        Some("legacy replay 终端回放")
    );
    assert_eq!(snap.connection_logs[0].recordings.as_ref().unwrap()[0].id, "rec-1");
    assert!(snap.completion_history_cleared);
    assert_eq!(snap.completion_history[0].command, "kubectl get pods");
    assert_eq!(snap.payload.browser_bookmarks.as_ref().unwrap()[0].id, "bm-1");
    assert_eq!(
        snap.payload.port_forwarding_rules[0].status,
        crate::models::PortForwardStatus::Inactive
    );

    // 3. Edit Notes (preserving PNG), Snippets, Hosts -> Save -> Cold Reopen -> No Second Import
    snap.payload.notes[0].title = "运维笔记 v2".into();
    snap.payload.notes[0].content.push_str("\nEdited line");
    snap.payload.snippets[0].command = "echo {{env}} && uptime".into();
    snap.payload.hosts[1].label = "App Edited 🐈".into();
    store.save_snapshot(&snap).unwrap();

    let reopened = FileVaultStore::with_dir(local.clone());
    assert!(reopened
        .import_from(&root, || panic!("must not re-import"), |_| false)
        .unwrap()
        .is_none());
    let reloaded = reopened.load_snapshot().unwrap();
    assert_eq!(reloaded.payload.notes[0].title, "运维笔记 v2");
    assert!(reloaded.payload.notes[0].content.contains(png));
    assert!(reloaded.payload.notes[0].content.ends_with("\nEdited line"));
    assert_eq!(reloaded.payload.notes[0].extras["futureField"]["keep"], true);
    assert_eq!(reloaded.payload.snippets[0].command, "echo {{env}} && uptime");
    assert_eq!(reloaded.payload.hosts[1].label, "App Edited 🐈");
    assert_eq!(reloaded.payload.hosts[1].sftp_sudo, Some(true));
    let socks = &reloaded.payload.port_forwarding_rules[1];
    assert_eq!(socks.host_id.as_deref(), Some("app"));
    assert_eq!(socks.remote_host, None);
    assert_eq!(socks.auto_start, Some(false));

    // 4. On Linux, downgrade-export Vault collections to Electron LevelDB and read back cleanly
    #[cfg(target_os = "linux")]
    {
        let mut export_payload = reloaded.payload.clone();
        export_payload.browser_bookmarks = None;
        let out = base.join("downgrade-electron");
        ensure_private_dir(&out);
        export::write_profile_with(&out, export_payload, |doc| {
            credentials::seal_with(doc, || panic!("secret-free downgrade export"))
        })
        .unwrap();
        let db = Db::open(&out).unwrap();
        let back_notes: Vec<Value> =
            serde_json::from_str(&db.read("netcatty_notes_v1").unwrap().unwrap()).unwrap();
        let back_snippets: Vec<Value> =
            serde_json::from_str(&db.read("netcatty_snippets_v1").unwrap().unwrap()).unwrap();
        let back_hosts: Vec<Value> =
            serde_json::from_str(&db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap();
        assert_eq!(back_notes[0]["title"], "运维笔记 v2");
        assert!(back_notes[0]["content"].as_str().unwrap().contains(png));
        assert_eq!(back_notes[0]["futureField"]["keep"], true);
        assert_eq!(back_snippets[0]["command"], "echo {{env}} && uptime");
        assert_eq!(back_hosts[1]["label"], "App Edited 🐈");
    }

    fs::remove_dir_all(base).unwrap();
}

#[test]
fn first_run_preserves_known_hosts_and_provider_configuration() {
    use std::sync::Arc;
    let dir = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let native = dir.join("native");
    ensure_private_dir(&dir);
    ensure_private_dir(&root);
    let known = json!([{"id":"fixture-known","hostname":"fixture.invalid","port":2222,"keyType":"ssh-ed25519","publicKey":"SHA256:dGhpcy1pcy1hLWZpeHR1cmU","discoveredAt":1}]).to_string();
    let providers = json!([{"id":"fixture-provider","name":"Fixture","baseUrl":"http://127.0.0.1:9/v1","apiKey":"","customHeaders":{"X-Fixture":""}}]).to_string();
    install_fixture(&root, &[("netcatty_hosts_v1", "[]"), ("netcatty_known_hosts_v1", &known),
        ("netcatty_ai_providers_v1", &providers), ("netcatty_ai_active_provider_v1", "fixture-provider"),
        ("netcatty_ai_active_model_v1", "fixture-model")]);
    let device = Device::new(native.clone(), Arc::new(MemorySecretStore::default()));
    let store = FileVaultStore::with_device(native.clone(), device);
    assert!(store.import_from(&root, VaultSnapshot::default, |_| panic!("no forwards")).unwrap().is_some());
    let snap = store.load_snapshot().unwrap();
    assert_eq!(snap.payload.known_hosts.len(), 1);
    assert_eq!(snap.payload.known_hosts[0].id, "fixture-known");
    assert_eq!(snap.payload.known_hosts[0].port, 2222);
    let mut settings: Value = serde_json::from_slice(&fs::read(native.join(SETTINGS_FILE_NAME)).unwrap()).unwrap();
    electron::unpack_settings(&mut settings).unwrap();
    assert_eq!(settings["settings"]["ai"]["providers"][0]["id"], "fixture-provider");
    assert_eq!(settings["settings"]["ai"]["activeProviderId"], "fixture-provider");
    assert_eq!(settings["settings"]["ai"]["activeModelId"], "fixture-model");
    assert_eq!(settings["settings"]["ai"]["globalPermissionMode"], "confirm");
    assert!(store.desktop_import_pending().unwrap());
    store.confirm_desktop_import().unwrap();
    assert!(store.import_from(&root, VaultSnapshot::default, |_| false).unwrap().is_none());
    fs::remove_dir_all(dir).unwrap();
}
