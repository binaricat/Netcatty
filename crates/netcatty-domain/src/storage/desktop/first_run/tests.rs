use super::*;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};

mod synthetic;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) mod kill;

#[cfg(target_os = "linux")]
#[test]
fn locked_json_only_requires_password_and_publishes_a_locked_pair() {
    const CHILD: &str = "NETCATTY_TEST_LOCKED_BOOKMARKS";
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["locked_json_only_requires_password", "--nocapture"])
            .env(CHILD, "1").env("XDG_CONFIG_HOME", &dir).current_dir(&dir)
            .status().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
        return;
    }
    let dir = std::env::current_dir().unwrap();
    assert_eq!(dirs::config_dir().unwrap(), dir);
    let root = dir.join(ELECTRON_NAME);
    fs::create_dir(&root).unwrap();
    let verifier = crate::crypto::WebCryptoCompatibleCrypto
        .create_app_lock_verifier("synthetic lock", 100_000).unwrap();
    let record = json!({"enabled":true,"passwordVerifier":verifier,"timeoutMinutes":5,
        "systemUnlockEnabled":false,"systemUnlockAutoPromptEnabled":false});
    let lock = root.join("app-lock-settings.json");
    fs::write(&lock, record.to_string()).unwrap();
    let file = root.join("host-browser-bookmarks.json");
    let local = dir.join("native");
    let store = FileVaultStore::with_dir(local.clone());
    let authorize = || store.authorize_desktop_import("synthetic lock", VaultSnapshot::default).unwrap().unwrap();
    let import = || authorize()();
    assert!(import().is_err());
    fs::write(&file, "[").unwrap();
    assert!(import().is_err());
    let original = r#"[{"id":"a","hostId":"north","url":"https://docs.test","title":"Docs"}]"#;
    fs::write(&file, original).unwrap();
    assert!(store.authorize_desktop_import("wrong", VaultSnapshot::default).unwrap().is_none());
    let stale = authorize();
    let mut changed = record.clone();
    changed["timeoutMinutes"] = json!(10);
    fs::write(&lock, changed.to_string()).unwrap();
    assert!(stale().is_err());
    fs::write(&lock, record.to_string()).unwrap();
    let partial = root.join("Local Storage/leveldb");
    fs::create_dir_all(&partial).unwrap();
    assert!(import().is_err());
    fs::remove_dir(&partial).unwrap();
    fs::remove_dir(root.join("Local Storage")).unwrap();
    assert!(!store.vault_file_path().exists());
    assert!(!local.join(SETTINGS_FILE_NAME).exists());
    import().unwrap();
    let prefs: Value = serde_json::from_slice(&fs::read(local.join(SETTINGS_FILE_NAME)).unwrap()).unwrap();
    assert_eq!(prefs["settings"]["appLockEnabled"], true);
    assert_eq!(prefs["settings"]["appLockTimeoutMinutes"], 5);
    assert_eq!(prefs["appLockVerifier"], record["passwordVerifier"]);
    assert!(store.desktop_import_pending().unwrap());
    store.confirm_desktop_import().unwrap();
    assert!(import().is_err());
    assert_eq!(store.load_snapshot().unwrap().payload.browser_bookmarks.unwrap()[0].id, "a");
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    assert_eq!(fs::read_to_string(lock).unwrap(), record.to_string());
}

#[cfg(target_os = "linux")]
#[test]
fn locked_import_rejects_unsupported_authentication_and_unknown_policies() {
    let verifier = crate::crypto::WebCryptoCompatibleCrypto
        .create_app_lock_verifier("synthetic lock", 100_000)
        .unwrap();
    let record = json!({
        "enabled": true, "timeoutMinutes": 5, "passwordVerifier": verifier,
        "systemUnlockEnabled": false, "systemUnlockAutoPromptEnabled": false
    });
    assert_eq!(FileVaultStore::import_verifier(&record).unwrap(), verifier);
    for (key, value) in [
        ("enabled", json!(false)),
        ("systemUnlockEnabled", json!(true)),
        ("systemUnlockAutoPromptEnabled", json!(true)),
        ("timeoutMinutes", json!(7)),
        ("passwordVerifier", Value::Null),
        ("futurePolicy", json!(true)),
    ] {
        let mut unsupported = record.clone();
        unsupported[key] = value;
        assert!(FileVaultStore::import_verifier(&unsupported).is_err());
    }
}

#[test]
fn identity_and_key_references_must_resolve_uniquely() {
    let mut payload = SyncPayload::default();
    payload.hosts.push(serde_json::from_value(json!({
        "id":"target", "hostname":"host.invalid", "label":"target", "identityId":"svc"
    })).unwrap());
    assert!(credentials::validate(&payload).is_err());
    payload.identities.push(serde_json::from_value(json!({
        "id":"svc", "label":"service", "username":"svc", "authMethod":"key", "keyId":"k", "created":1
    })).unwrap());
    assert!(credentials::validate(&payload).is_err());
    payload.keys.push(serde_json::from_value(json!({
        "id":"k", "label":"key", "type":"ED25519", "privateKey":"enc:v1:fixture",
        "source":"imported", "category":"key", "created":1
    })).unwrap());
    credentials::validate(&payload).unwrap();
    payload.keys.push(payload.keys[0].clone());
    assert!(credentials::validate(&payload).is_err());
    payload.keys.pop();
    payload.identities.push(payload.identities[0].clone());
    assert!(credentials::validate(&payload).is_err());
}

#[test]
fn totp_recovery_guidance_only_identifies_unsupported_syntax() {
    use crate::totp::TotpEngine;
    assert!(TotpEngine::unsupported_prompt_syntax(r"^\p{L}+$"));
    for pattern in ["[", "", r"^Lab \d:$", &"a".repeat(201)] {
        assert!(!TotpEngine::unsupported_prompt_syntax(pattern));
    }
}

#[test]
fn credentials_require_both_encrypted_source_and_device_protection() {
    for (protected, value) in [(false, "enc:v1:YWJj"), (true, "plaintext"), (true, "enc:v1:!")] {
        let mut doc = json!({"payload":{"proxyProfiles":[{"config":{"password":value}}]}});
        assert!(credentials::open(Path::new(""), &mut doc, protected).is_err());
        #[cfg(target_os = "linux")]
        {
            let mut doc = json!({"payload":{"hosts":[{"totp":{"uri":value}}]}});
            assert!(credentials::open(Path::new(""), &mut doc, protected).is_err());
        }
    }
}

#[test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON on Windows or the Linux fixture VM"]
fn interrupted_restore_never_publishes_partial_collections() {
    let temp = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir(&temp).unwrap();
    let store = FileVaultStore::with_dir(temp.join("native"));
    #[cfg(target_os = "linux")]
    let root = dirs::config_dir().unwrap().join("interrupted");
    #[cfg(windows)]
    let root = {
        // fixture.cjs only accepts an empty direct child of the temp directory.
        let path = temp.clone();
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../research/electron-idb-check/tests/fixture.cjs");
        assert!(
            std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
                .arg(script)
                .arg(&path)
                .args(["--first-run-profile", "--interrupted-restore"])
                .status()
                .unwrap()
                .success()
        );
        path
    };
    assert!(root.join("Local Storage/leveldb/CURRENT").is_file());
    assert!(matches!(
        store.import_from(
            &root,
            || panic!("must stop before creating a snapshot"),
            |_| false
        ),
        Err(DomainError::InterruptedVaultApply)
    ));
    assert!(!store.root_dir().join(SETTINGS_FILE_NAME).exists());
    assert!(!store.vault_file_path().exists());
    fs::remove_dir_all(temp).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Requires an isolated Electron --first-run-profile --mixed-address-book fixture"]
fn mixed_address_book_keeps_safe_hosts_without_starting_forwards() {
    let source = dirs::config_dir().unwrap().join("mixed");
    assert!(source.join("expected.json").is_file());
    let temp = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let store = FileVaultStore::with_dir(temp.clone());
    let import = || store.import_from(&source, VaultSnapshot::default, |_| panic!("unresolved route")).unwrap();
    let report = import().unwrap();
    assert!(report.imported_hosts > 0 && report.skipped_hosts > 0);
    store.confirm_desktop_import().unwrap();
    assert!(FileVaultStore::desktop_import_incomplete(&temp));
    assert!(import().is_none());
    assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), report.imported_hosts);
    fs::remove_dir_all(temp).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Requires a disposable Electron --first-run-profile fixture on Linux"]
fn linux_first_run_imports_history_and_preferences_once() {
    let root = PathBuf::from(std::env::var_os("NETCATTY_TEST_LINUX_FIXTURE").unwrap());
    assert_eq!(root, dirs::config_dir().unwrap().join("netcatty"));
    assert!(root.join("expected.json").is_file());
    let store = FileVaultStore::default_isolated().unwrap();
    let local = store.root_dir().to_owned();
    assert_eq!(local, std::env::temp_dir().join("netcatty-import-check/netcatty-gpui"));
    if local.exists() {
        assert!(fs::read_dir(&local).unwrap().all(|entry| entry.unwrap().file_name() == "vault.lock"));
    }
    assert!(!local.join(SETTINGS_FILE_NAME).exists());
    assert!(!store.vault_file_path().exists());
    // POSIX record locks are per process. A second process is needed to
    // verify that the snapshot reader backs off while Chromium is writing.
    if std::env::var_os("NETCATTY_EXPECT_LOCKED").is_some() {
        assert!(
            store
                .import_desktop_snapshot(VaultSnapshot::default, |count| {
                    assert_eq!(count, 1);
                    true
                })
                .is_err()
        );
        assert!(!local.join(SETTINGS_FILE_NAME).exists() && !store.vault_file_path().exists());
        return;
    }
    for path in [
        "Local Storage/leveldb/LOCK",
        "IndexedDB/app_netcatty_0.indexeddb.leveldb/LOCK",
    ] {
        use rustix::fs::{FlockOperation, fcntl_lock};
        let lock = File::options().write(true).open(root.join(path)).unwrap();
        fcntl_lock(&lock, FlockOperation::NonBlockingLockExclusive).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "linux_first_run_imports_history_and_preferences_once",
                "--ignored",
            ])
            .env("NETCATTY_EXPECT_LOCKED", "1")
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        drop(lock);
    }
    let report = store
        .import_desktop_snapshot(VaultSnapshot::default, |count| {
            assert_eq!(count, 1);
            true
        })
        .unwrap()
        .unwrap();
    assert_eq!(report.imported_hosts, 5);
    assert_eq!(report.skipped_hosts, 0);
    assert_eq!(report.skipped_proxies, 0);
    assert_eq!(report.skipped_group_configs, 0);
    assert_eq!(report.skipped_forwards, 0);
    verify_import(&store, &root, true);
    fs::remove_dir_all(local).unwrap();
}

fn verify_import(store: &FileVaultStore, root: &Path, autostart: bool) {
    assert!(store.desktop_import_pending().unwrap());
    let path = store.root_dir().join(SETTINGS_FILE_NAME);
    let mut raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    electron::unpack_settings(&mut raw).unwrap();
    let prefs: SettingsDiskEnvelope = serde_json::from_value(raw).unwrap();
    assert_eq!(prefs.settings.theme, "dark");
    assert_eq!(prefs.settings.terminal_font_size, 19.);
    assert_ne!(prefs.settings.ui_language, "fr");
    let encodings = "netcatty_terminal_encoding_by_host_v1";
    let tips = crate::protocol::NETWORK_DEVICE_TIP_PREFIX;
    assert_eq!(
        prefs.local_ui.get(encodings),
        Some(&json!({
            "netcatty_terminal_encoding_by_host_v1:dev": "gb18030",
            "netcatty_terminal_encoding_by_host_v1:console": "utf-8"
        }))
    );
    assert_eq!(prefs.local_ui.get(&format!("{tips}dev")), Some(&Value::Bool(true)));
    assert_eq!(prefs.local_ui.keys().filter(|key| key.starts_with(tips)).count(), 1);
    let synced = serde_json::to_string(&prefs.settings).unwrap();
    assert!(!synced.contains(encodings) && !synced.contains(tips));
    let mut snapshot = store.load_snapshot().unwrap();
    assert_eq!(snapshot.shell_history[0].command, "echo 测试🐈");
    assert!(snapshot.completion_history_cleared);
    assert_eq!(snapshot.completion_history.len(), 1);
    assert_eq!(snapshot.completion_history[0].host_id, "local-shell");
    assert_eq!(snapshot.completion_history[0].frequency, 3);
    assert_eq!(snapshot.completion_history[0].command, "echo after-clear");
    assert!(!serde_json::to_string(&snapshot.payload).unwrap().contains("echo after-clear"));
    assert_eq!(snapshot.payload.ai_sessions.as_ref().unwrap().len(), 4);
    assert!(
        snapshot.connection_logs[0]
            .terminal_data
            .as_deref()
            .unwrap()
            .starts_with("终端回放")
    );
    let payload = &snapshot.payload;
    assert_eq!(
        payload
            .hosts
            .iter()
            .map(|h| h.id.as_str())
            .collect::<Vec<_>>(),
        ["dev", "direct", "screen", "via", "console"]
    );
    let config = payload.hosts[4].serial_config.as_ref().unwrap();
    assert_eq!(config.baud_rate, 115200);
    assert_eq!(config.path, "COM10");
    assert_eq!(config.local_echo, Some(true));
    let rules = &payload.port_forwarding_rules;
    assert_eq!(
        rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["socks", "local", "remote"]
    );
    assert_eq!(rules[0].host_id.as_deref(), Some("via"));
    assert_eq!(rules[0].auto_start, Some(true));
    assert_eq!(snapshot.manual_forward_ids.contains(&rules[0].id), !autostart);
    assert_eq!(rules[0].auto_reconnect, Some(true));
    assert_eq!(rules[0].last_used_at, Some(9));
    assert_eq!(rules[1].remote_port, Some(5432));
    assert!(
        rules
            .iter()
            .all(|r| r.status == crate::models::PortForwardStatus::Inactive && r.error.is_none())
    );
    assert_eq!(payload.custom_groups, ["Fleet", "Fleet/研发", "Empty"]);
    assert_eq!(payload.group_configs.len(), 2);
    let effective =
        crate::host_tree::resolve_effective_host(&payload.hosts[0], &payload.group_configs, None);
    assert_eq!(payload.proxy_profiles.len(), 1);
    assert_eq!(
        effective.effective_proxy,
        Some(crate::models::ProxySelection::Profile("gateway".into()))
    );
    assert_eq!(
        payload.hosts[3].host_chain.as_ref().unwrap().host_ids,
        ["direct", "dev"]
    );
    assert_eq!(effective.host.username, "dev");
    assert_eq!(effective.host.port, Some(2222));
    assert_eq!(effective.host.font_size, Some(15.));
    assert_eq!(effective.host.tags, ["linux", "dev"]);
    assert_eq!(effective.host.pinned, Some(true));
    assert_eq!(payload.hosts[0].ssh_input_compatibility, Some(true));
    assert_eq!(payload.hosts[1].ssh_input_compatibility, Some(false));
    assert_eq!(payload.hosts[1].save_password, Some(false));
    assert_eq!(
        payload.hosts[2].vnc_config.as_ref().unwrap().view_only,
        Some(true)
    );
    assert_eq!(snapshot.payload.notes[0].content, "笔记🐈");
    assert_eq!(snapshot.payload.note_groups, ["notes"]);
    assert_eq!(snapshot.payload.snippets[0].command, "pwd");
    assert_eq!(snapshot.payload.snippet_packages, ["tools"]);
    assert_eq!(store.desktop_backup_retention().unwrap(), Some(31));
    for file in [&path, &store.vault_file_path()] {
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            !fs::read_to_string(file)
                .unwrap()
                .contains("FAKE_EXCLUDED_FIELD")
        );
    }
    snapshot.payload.hosts[0].label = "Renamed".into();
    snapshot.shell_history.clear();
    snapshot.completion_history.clear();
    snapshot.payload.ai_sessions = Some(Vec::new());
    store.save_snapshot(&snapshot).unwrap();
    fs::remove_file(path).unwrap();
    assert!(
        store
            .import_from(root, || panic!("should not initialize twice"), |_| false)
            .unwrap()
            .is_none()
    );
    let next = store.load_snapshot().unwrap();
    assert_eq!(next.payload.ai_sessions, Some(vec![]));
    assert!(next.shell_history.is_empty());
    assert!(next.completion_history_cleared && next.completion_history.is_empty());
    assert_eq!(
        next.payload.port_forwarding_rules,
        snapshot.payload.port_forwarding_rules
    );
    assert_eq!(
        next.payload.hosts[4].serial_config,
        snapshot.payload.hosts[4].serial_config
    );
    assert_eq!(next.payload.hosts[0].label, "Renamed");
    assert_eq!(next.payload.hosts[0].group.as_deref(), Some("Fleet/研发"));
}

#[test]
fn rejects_locked_corrupt_or_linked_profiles_and_existing_settings() {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let root = dir.join("original");
    let db = root.join("Local Storage/leveldb");
    let local = dir.join("native");
    fs::create_dir_all(&db).unwrap();
    fs::write(db.join("CURRENT"), "MANIFEST-000001\n").unwrap();
    fs::write(db.join("LOCK"), "").unwrap();
    fs::write(db.join("MANIFEST-000001"), [1, 2, 3]).unwrap();
    let store = FileVaultStore::with_dir(local.clone());
    let attempt = || store.import_from(&root, || panic!("must not seed"), |_| false);
    let lock = root.join("app-lock-settings.json");
    fs::write(&lock, r#"{"enabled":true}"#).unwrap();
    assert!(attempt().is_err());
    assert!(!local.exists());
    fs::write(&lock, "{").unwrap();
    assert!(attempt().is_err());
    fs::write(root.join("other"), r#"{"enabled":false}"#).unwrap();
    fs::remove_file(&lock).unwrap();
    #[cfg(unix)]
    symlink(root.join("other"), &lock).unwrap();
    #[cfg(windows)]
    fs::hard_link(root.join("other"), &lock).unwrap();
    assert!(attempt().is_err());
    fs::remove_file(&lock).unwrap();
    assert!(attempt().is_err());
    assert!(!store.vault_file_path().exists());
    fs::write(local.join(SETTINGS_FILE_NAME), "kept").unwrap();
    assert!(attempt().unwrap().is_none());
    assert_eq!(
        fs::read_to_string(local.join(SETTINGS_FILE_NAME)).unwrap(),
        "kept"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn publishing_a_snapshot_never_replaces_either_concurrent_native_file() {
    for existing in [VAULT_FILE_NAME, SETTINGS_FILE_NAME] {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let store = FileVaultStore::with_dir(dir.clone());
        let vault = store.vault_file_path();
        let settings = dir.join(SETTINGS_FILE_NAME);
        let id = Uuid::new_v4();
        let a = dir.join(format!(".electron-{id}"));
        let b = a.with_extension("settings");
        fs::write(&a, b"new vault").unwrap();
        fs::write(&b, b"new settings").unwrap();
        store.record_import_pair(id, b"new vault", b"new settings").unwrap();
        fs::write(dir.join(existing), b"existing").unwrap();
        assert!(store.desktop_import_pending().is_err());
        assert_eq!(fs::read(a).unwrap(), b"new vault");
        assert_eq!(fs::read(b).unwrap(), b"new settings");
        assert_eq!(fs::read(dir.join(existing)).unwrap(), b"existing");
        assert_ne!(vault.exists(), settings.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON on Windows or the Linux fixture VM"]
fn portable_snapshot_uses_only_the_portable_source_and_preserves_backups() {
    let temp = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let data = temp.join("便携 设备/data");
    fs::create_dir_all(&data).unwrap();
    #[cfg(target_os = "linux")]
    {
        fn copy(from: &Path, to: &Path) {
            for entry in fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let path = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    fs::create_dir(&path).unwrap();
                    copy(&entry.path(), &path);
                } else {
                    assert!(entry.file_type().unwrap().is_file());
                    fs::copy(entry.path(), &path).unwrap();
                }
            }
        }
        let source = PathBuf::from(std::env::var_os("NETCATTY_TEST_LINUX_FIXTURE").unwrap());
        assert_eq!(source, dirs::config_dir().unwrap().join("netcatty"));
        assert!(source.join("expected.json").is_file());
        copy(&source, &data);
    }
    #[cfg(windows)]
    {
        let empty = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&empty).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../research/electron-idb-check/tests/fixture.cjs");
        assert!(
            std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
                .arg(script)
                .arg(&empty)
                .arg("--first-run-profile")
                .status()
                .unwrap()
                .success()
        );
        for name in ["Local Storage", "IndexedDB"] {
            fs::rename(empty.join(name), data.join(name)).unwrap();
        }
        fs::remove_dir_all(empty).unwrap();
    }
    let backups = data.join("ai-sessions-backup");
    fs::create_dir(&backups).unwrap();
    fs::write(backups.join("ai-sessions-1.json"), "[]").unwrap();
    let (native, source) = crate::profile_directory::windows_directories(
        Some(data.clone()),
        Some(temp.join("roaming")),
    )
    .unwrap();
    let store = FileVaultStore::with_dir(native);
    #[cfg(windows)]
    for name in [
        "Local Storage/leveldb/LOCK",
        "IndexedDB/app_netcatty_0.indexeddb.leveldb/LOCK",
    ] {
        let writer = File::options().write(true).open(source.join(name)).unwrap();
        assert!(
            store
                .import_from(&source, VaultSnapshot::default, |_| false)
                .is_err()
        );
        assert!(!store.vault_file_path().exists());
        drop(writer);
    }
    assert_eq!(
        store
            .import_from(&source, VaultSnapshot::default, |_| false)
            .unwrap()
            .unwrap()
            .imported_hosts,
        5
    );
    verify_import(&store, &source, false);
    assert_eq!(
        fs::read_to_string(backups.join("ai-sessions-1.json")).unwrap(),
        "[]"
    );
    assert!(!temp.join("roaming").exists());
    assert!(!data.join(SETTINGS_FILE_NAME).exists());
    assert!(!data.join("vault.json").exists());
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn json_only_bookmarks_are_host_scoped_and_imported_once() {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let root = dir.join("source");
    let local = dir.join("native");
    fs::create_dir_all(&root).unwrap();
    let file = root.join("host-browser-bookmarks.json");
    let original = r#"[{"id":"team","title":"Docs","url":"https://docs.test","hostId":"north"}]"#;
    fs::write(&file, original).unwrap();
    fs::write(
        root.join("host-browser-site-icons.json"),
        r#"[{"hostId":"north","origin":"https://docs.test","glyph":"D"}]"#,
    )
    .unwrap();
    let store = FileVaultStore::with_dir(local.clone());
    let lock = root.join("app-lock-settings.json");
    fs::write(&lock, r#"{"enabled":true}"#).unwrap();
    assert!(
        store
            .import_from(&root, VaultSnapshot::default, |_| false)
            .unwrap()
            .is_none()
    );
    assert!(!store.vault_file_path().exists());
    assert!(!store.desktop_import_pending().unwrap());
    fs::remove_file(lock).unwrap();
    assert!(
        store
            .import_from(&root, VaultSnapshot::default, |_| false)
            .unwrap()
            .is_some()
    );
    let reopened = FileVaultStore::with_dir(local.clone());
    assert!(reopened.desktop_import_pending().unwrap());
    reopened.confirm_desktop_import().unwrap();
    assert!(!store.desktop_import_pending().unwrap());
    let rows = store
        .load_snapshot()
        .unwrap()
        .payload
        .browser_bookmarks
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].host_id.as_deref(), Some("north"));
    assert_eq!(
        FileVaultStore::browser_site_icons(&local, "north")["https://docs.test"].glyph,
        "D"
    );
    assert!(FileVaultStore::browser_site_icons(&local, "south").is_empty());
    store
        .edit_snapshot(|s| {
            s.payload.browser_bookmarks = Some(vec![]);
            Ok(())
        })
        .unwrap();
    assert!(
        store
            .import_from(&root, || panic!("second seed"), |_| false)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .load_snapshot()
            .unwrap()
            .payload
            .browser_bookmarks
            .unwrap()
            .is_empty()
    );
    assert!(!root.join("Local Storage").exists());
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_profile_import_allows_local_key_reference_not_portable_backup() {
    let mut payload = SyncPayload::default();
    payload.keys.push(serde_json::from_value(json!({"id":"k", "label":"fixture", "type":"ED25519", "privateKey":"", "filePath":"~/.ssh/fixture key", "source":"reference", "category":"key", "created":1})).unwrap());
    payload.hosts.push(serde_json::from_value(json!({"id":"h", "hostname":"fixture.invalid", "label":"fixture", "authMethod":"key", "identityFileId":"k", "identityFilePaths":["~/.ssh/fixture key"]})).unwrap());
    assert!(credentials::validate(&payload).is_err());
    credentials::validate_same_profile(&payload).unwrap();
    payload.keys[0].file_path = Some("bad\npath".into());
    assert!(credentials::validate_same_profile(&payload).is_err());
}
