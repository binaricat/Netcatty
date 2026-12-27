use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::sync::atomic::{AtomicUsize, Ordering};
use zeroize::Zeroizing;

fn valid_payload() -> SyncPayload {
    serde_json::from_value(json!({
        "hosts": [
            {"id": "jump", "label": "Jump", "hostname": "jump.invalid", "username": "ops", "port": 22},
            {"id": "app", "label": "应用 🐈", "hostname": "app.invalid", "hostChain": {"hostIds": ["jump"]}, "proxyProfileId": "p1"}
        ],
        "keys": [],
        "identities": [],
        "groupConfigs": [],
        "knownHosts": [],
        "proxyProfiles": [
            {"id": "p1", "label": "Proxy", "createdAt": 1, "config": {"type": "socks5", "host": "proxy.invalid", "port": 1080}}
        ],
        "portForwardingRules": [
            {"id": "pf1", "label": "Manual", "type": "dynamic", "bindAddress": "127.0.0.1", "localPort": 1081, "hostId": "app", "createdAt": 1, "autoStart": false, "autoReconnect": false, "status": "inactive"}
        ],
        "notes": [
            {"id": "n1", "title": "Note 🐈", "content": "![img](data:image/png;base64,iVBORw0KGgo=)", "group": "ops", "createdAt": 1, "updatedAt": 2}
        ],
        "noteGroups": ["ops"],
        "snippets": [
            {"id": "s1", "label": "Deploy", "command": "echo {{env}}", "package": "prod"}
        ],
        "snippetPackages": ["prod"],
        "customGroups": ["Prod"]
    }))
    .unwrap()
}

#[test]
fn secret_free_export_does_not_touch_keyring_and_roundtrips_through_leveldb() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("nc-export-{}", Uuid::new_v4()));
    let home = base.join("home");
    let native = base.join("native");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&home).unwrap();
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&native).unwrap();
    let store = FileVaultStore::with_dir(native.clone());
    let payload = valid_payload();
    store.save_snapshot(&VaultSnapshot { payload: payload.clone(), ..Default::default() }).unwrap();
    let revision = fs::read(store.vault_file_path()).unwrap();

    let calls = AtomicUsize::new(0);
    let exported = store
        .export_electron_vault_to(&home, payload.clone(), &revision, |stage, p| {
            write_profile_with(stage, p, |doc| {
                credentials::seal_with(doc, || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    panic!("secret-free vault must not query keyring")
                })
            })
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(exported, home.join("Netcatty-Electron-Export"));
    assert_eq!(fs::metadata(&exported).unwrap().permissions().mode() & 0o777, 0o700);

    // Read back with the exact same Chromium LevelDB reader used on first run.
    let (_src, rows) = indexed_db::local_storage(&exported).unwrap();
    let db = Db { _source: _src, rows };
    let hosts: Vec<Value> = serde_json::from_str(&db.read("netcatty_hosts_v1").unwrap().unwrap()).unwrap();
    let notes: Vec<Value> = serde_json::from_str(&db.read("netcatty_notes_v1").unwrap().unwrap()).unwrap();
    let snippets: Vec<Value> = serde_json::from_str(&db.read("netcatty_snippets_v1").unwrap().unwrap()).unwrap();
    let forwards: Vec<Value> = serde_json::from_str(&db.read("netcatty_port_forwarding_v1").unwrap().unwrap()).unwrap();
    assert_eq!(hosts[1]["label"], "应用 🐈");
    assert_eq!(notes[0]["content"], "![img](data:image/png;base64,iVBORw0KGgo=)");
    assert_eq!(snippets[0]["command"], "echo {{env}}");
    assert_eq!(forwards[0]["autoStart"], false);
    assert_eq!(forwards[0]["autoReconnect"], false);

    // Existing ~/Netcatty-Electron-Export must never be overwritten.
    assert!(store
        .export_electron_vault_to(&home, payload, &revision, |stage, p| {
            write_profile_with(stage, p, |doc| credentials::seal_with(doc, || panic!()))
        })
        .is_err());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn export_seals_secrets_with_v11_lazily_once_and_verifies_totp() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("nc-export-sec-{}", Uuid::new_v4()));
    let stage = base.join("stage");
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&stage).unwrap();

    let mut payload = valid_payload();
    payload.hosts[0].password = Some("jump-pass-秘密".into());
    payload.hosts[0].totp = Some(crate::models::HostTotpConfig {
        uri: "otpauth://totp/Lab:ops?secret=JBSWY3DPEHPK3PXP&issuer=Lab".into(),
        auto_submit: Some(true),
        prompt_pattern: Some(r"^Code:\s*$".into()),
        extras: Default::default(),
    });
    payload.proxy_profiles[0].config.password = Some("proxy-pass".into());

    let calls = AtomicUsize::new(0);
    let key = [0x42u8; 16];
    write_profile_with(&stage, payload, |doc| {
        credentials::seal_with(doc, || {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(Zeroizing::new(key))
        })
    })
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let (_src, rows) = indexed_db::local_storage(&stage).unwrap();
    let db = Db { _source: _src, rows };
    let raw_hosts = db.read("netcatty_hosts_v1").unwrap().unwrap();
    assert!(!raw_hosts.contains("jump-pass-秘密"));
    assert!(!raw_hosts.contains("JBSWY3DPEHPK3PXP"));
    let hosts: Vec<Value> = serde_json::from_str(&raw_hosts).unwrap();
    let enc_pw = hosts[0]["password"].as_str().unwrap();
    let enc_totp = hosts[0]["totp"]["uri"].as_str().unwrap();
    assert!(enc_pw.starts_with("enc:v1:"));
    assert!(enc_totp.starts_with("enc:v1:"));
    let raw_proxies = db.read("netcatty_proxy_profiles_v1").unwrap().unwrap();
    assert!(!raw_proxies.contains("proxy-pass"));
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn export_rejects_unsafe_forwards_dangling_refs_extra_collections_and_bad_home() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("nc-export-reject-{}", Uuid::new_v4()));
    fs::DirBuilder::new().recursive(true).mode(0o700).create(&base).unwrap();

    let reject = |name: &str, payload: SyncPayload| {
        let dir = base.join(name);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let res = write_profile_with(&dir, payload, |doc| {
            credentials::seal_with(doc, || Ok(Zeroizing::new([9u8; 16])))
        });
        assert!(res.is_err(), "expected rejection for {name}");
    };

    // 1. Auto-start or auto-reconnect forwarding rules
    let mut p = valid_payload();
    p.port_forwarding_rules[0].auto_start = Some(true);
    reject("auto_start_true", p);

    let mut p = valid_payload();
    p.port_forwarding_rules[0].auto_reconnect = Some(true);
    reject("auto_reconnect_true", p);

    let mut p = valid_payload();
    p.port_forwarding_rules[0].auto_start = None;
    reject("auto_start_missing", p);

    // 2. Duplicate / dangling host and proxy IDs
    let mut p = valid_payload();
    p.hosts.push(p.hosts[0].clone());
    reject("duplicate_host", p);

    let mut p = valid_payload();
    p.hosts[1].host_chain = Some(crate::models::HostChainConfig {
        host_ids: vec!["missing".into()],
        extras: Default::default(),
    });
    reject("dangling_chain", p);

    let mut p = valid_payload();
    p.hosts[1].proxy_profile_id = Some("missing-proxy".into());
    reject("dangling_proxy", p);

    // 3. Unsupported non-vault collections & metadata
    let mut p = valid_payload();
    p.raw_settings_json = Some(json!({"theme": "dark"}));
    reject("raw_settings", p);

    let mut p = valid_payload();
    p.extras.insert("futureCollection".into(), json!([1]));
    reject("unknown_extras", p);

    let mut p = valid_payload();
    p.browser_bookmarks = Some(vec![serde_json::from_value(json!({
        "id": "b1", "title": "Docs", "url": "https://docs.invalid",
        "scope": "all-hosts", "hostId": null, "icon": "", "color": "",
        "order": 0, "createdAt": 1, "updatedAt": 2
    }))
    .unwrap()]);
    reject("browser_bookmarks", p);

    let mut p = valid_payload();
    p.ai_sessions = Some(vec![json!({"id": "c1"})]);
    reject("ai_sessions", p);

    let mut p = valid_payload();
    p.monitor_panels = Some(vec![json!({"id": "m1"})]);
    reject("monitor_panels", p);

    let mut p = valid_payload();
    p.hosts[0].notes = Some("enc:gpui:leak".into());
    reject("enc_gpui_leak", p);

    let mut p = valid_payload();
    p.hosts[0].totp = Some(crate::models::HostTotpConfig {
        uri: "otpauth://totp/Lab:ops?secret=JBSWY3DPEHPK3PXP".into(),
        auto_submit: Some(true),
        prompt_pattern: Some(r"^\p{L}+$".into()),
        extras: Default::default(),
    });
    reject("unsupported_totp_prompt", p);

    // 4. Store-level guards: unknown localStorage key, pending receipt, revision mismatch, group-writable/symlink home
    let native = base.join("native");
    let home = base.join("home");
    fs::DirBuilder::new().mode(0o700).create(&native).unwrap();
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let store = FileVaultStore::with_dir(native.clone());
    store.save_snapshot(&VaultSnapshot { payload: valid_payload(), ..Default::default() }).unwrap();
    let rev = fs::read(store.vault_file_path()).unwrap();

    // Unknown localStorage key in revision
    let mut with_ls: Value = serde_json::from_slice(&rev).unwrap();
    with_ls["localStorage"] = json!({"unknown": "1"});
    let ls_rev = serde_json::to_vec(&with_ls).unwrap();
    assert!(store.export_electron_vault_to(&home, valid_payload(), &ls_rev, write_profile).is_err());

    // Pending .electron-first-window receipt blocks export
    fs::write(native.join(health::RECEIPT), b"profile").unwrap();
    assert!(store
        .export_electron_vault_to(&home, valid_payload(), &rev, |stage, p| {
            write_profile_with(stage, p, |doc| credentials::seal_with(doc, || panic!()))
        })
        .is_err());
    fs::remove_file(native.join(health::RECEIPT)).unwrap();

    // Concurrent revision mismatch blocks export
    let mut other = valid_payload();
    other.hosts[0].label = "Changed".into();
    store.save_snapshot(&VaultSnapshot { payload: other, ..Default::default() }).unwrap();
    assert!(store
        .export_electron_vault_to(&home, valid_payload(), &rev, |stage, p| {
            write_profile_with(stage, p, |doc| credentials::seal_with(doc, || panic!()))
        })
        .is_err());
    let rev = fs::read(store.vault_file_path()).unwrap();

    // Symlinked home or group-writable home rejected
    let link_home = base.join("home-link");
    symlink(&home, &link_home).unwrap();
    assert!(store
        .export_electron_vault_to(&link_home, valid_payload(), &rev, |stage, p| {
            write_profile_with(stage, p, |doc| credentials::seal_with(doc, || panic!()))
        })
        .is_err());
    fs::set_permissions(&home, fs::Permissions::from_mode(0o770)).unwrap();
    assert!(store
        .export_electron_vault_to(&home, valid_payload(), &rev, |stage, p| {
            write_profile_with(stage, p, |doc| credentials::seal_with(doc, || panic!()))
        })
        .is_err());
    // Ensure failed exports left no staging dirs or target behind
    assert!(!home.join("Netcatty-Electron-Export").exists());
    assert!(!fs::read_dir(&home).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".netcatty-export-")));
    fs::remove_dir_all(base).unwrap();
}
