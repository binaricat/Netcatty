use super::*;

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires dbus-run-session"]
fn inactive_kwallet_package_without_wallet_data_is_not_a_failed_lookup() {
    const CHILD: &str = "NETCATTY_TEST_INACTIVE_KWALLET";
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        assert_eq!(dirs::data_dir().as_ref(), Some(&root));
        assert!(kwallet_passwords().is_ok_and(|passwords| passwords.is_empty()));
        fs::create_dir(root.join("kwalletd")).unwrap();
        assert!(kwallet_passwords().is_err());
        return;
    }
    let root = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(Uuid::new_v4().to_string());
    let services = root.join("dbus-1/services");
    fs::create_dir_all(&services).unwrap();
    fs::write(
        services.join("org.kde.kwalletd5.service"),
        "[D-BUS Service]\nName=org.kde.kwalletd5\nExec=/bin/false\n",
    )
    .unwrap();
    let status = std::process::Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["inactive_kwallet_package", "--ignored"])
        .current_dir(&root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &root)
        .env("XDG_DATA_HOME", &root)
        .env("XDG_DATA_DIRS", &root)
        .env(CHILD, "1")
        .status()
        .unwrap();
    fs::remove_dir_all(root).unwrap();
    assert!(status.success());
}

#[cfg(target_os = "linux")]
#[test]
fn electron_rsa_key_and_references_survive_first_run() {
    use crate::storage::desktop::db::install_fixture;
    use aws_lc_rs::{
        encoding::AsDer,
        rsa::{KeyPair, KeySize},
    };

    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let private = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        BASE64.encode(pair.as_der().unwrap().as_ref())
    );
    let mut rows = json!({
        "keys":[{"id":"k","label":"lab","category":"key","source":"imported","type":"RSA","created":1,
            "privateKey":private,"passphrase":"fixture-pass","savePassphrase":true,"futureColor":"blue"}],
        "identities":[{"id":"i","label":"service","username":"svc","authMethod":"password","password":"fixture-id","created":1}],
        "proxyProfiles":[{"id":"p","label":"relay","createdAt":1,"config":{"type":"socks5","host":"relay.invalid","port":1080,"username":"lab","password":"fixture-proxy"}}],
        "hosts":[{"id":"jump","label":"jump","hostname":"jump.invalid","authMethod":"password","password":"fixture-host","savePassword":true},
            {"id":"target","label":"target","hostname":"target.invalid","authMethod":"key","identityFileId":"k","hostChain":{"hostIds":["jump"]}},
            {"id":"service","label":"service","hostname":"service.invalid","identityId":"i","proxyProfileId":"p"}],
        "groupConfigs":[]
    });
    let key = derive_key(b"test-wallet");
    seal_with(&mut rows, || Ok(key.clone())).unwrap();
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    install_fixture(
        &root,
        &[
            ("netcatty_keys_v1", &rows["keys"].to_string()),
            ("netcatty_identities_v1", &rows["identities"].to_string()),
            ("netcatty_hosts_v1", &rows["hosts"].to_string()),
            (
                "netcatty_proxy_profiles_v1",
                &rows["proxyProfiles"].to_string(),
            ),
        ],
    );
    let db = Db::open(&root).unwrap();
    let mut snapshot = VaultSnapshot::default();
    let mut partial = false;
    collections::load(&db, &mut snapshot.payload, &mut partial);
    assert_eq!(snapshot.payload.keys.len(), 1);
    address_book::transfer_same_profile(
        &mut snapshot.payload,
        db.records("netcatty_hosts_v1", &mut partial).unwrap(),
        vec![],
        vec![],
        db.records("netcatty_proxy_profiles_v1", &mut partial)
            .unwrap(),
        None,
    );
    drop(db);
    let mut doc = serde_json::to_value(snapshot).unwrap();
    // Editable drafts can make a failed wallet lookup look like a full import.
    let mut failed = doc.clone();
    let mut incomplete = false;
    recover_with_source(
        &root,
        &mut failed,
        true,
        &mut incomplete,
        &SourceCache {
            key: OnceCell::from(None),
            ..Default::default()
        },
    )
    .unwrap();
    let mut drafts = serde_json::from_value::<VaultSnapshot>(failed)
        .unwrap()
        .payload;
    address_book::retain_resolved(&mut drafts, None);
    address_book::project_unresolved(&mut drafts, rows["hosts"].as_array().unwrap());
    assert!(incomplete && drafts.keys.is_empty());
    assert_eq!(drafts.hosts.len(), 3);
    assert!(
        drafts
            .hosts
            .iter()
            .all(|h| h.desktop_execution_error().is_some())
    );

    let source = SourceCache {
        key: OnceCell::from(Some(Source { keys: vec![key] })),
        ..Default::default()
    };
    let mut unsafe_doc = doc.clone();
    unsafe_doc["payload"]["keys"][0]["futureSecret"] = true.into();
    let mut skipped = false;
    recover_with_source(&root, &mut unsafe_doc, true, &mut skipped, &source).unwrap();
    assert!(skipped);
    assert!(unsafe_doc["payload"]["keys"].as_array().unwrap().is_empty());
    assert!(
        unsafe_doc["payload"]["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["id"] != "target")
    );

    recover_with_source(&root, &mut doc, true, &mut partial, &source).unwrap();
    let mut snapshot = serde_json::from_value::<VaultSnapshot>(doc).unwrap();
    address_book::retain_resolved(&mut snapshot.payload, None);
    let native = root.join("native");
    let system = std::sync::Arc::new(crate::storage::MemorySecretStore::default());
    let open =
        || FileVaultStore::with_device(native.clone(), Device::new(native.clone(), system.clone()));
    let store = open();
    store.save_snapshot(&snapshot).unwrap();
    let disk = fs::read_to_string(store.vault_file_path()).unwrap();
    assert!(!disk.contains("BEGIN PRIVATE KEY") && !disk.contains("fixture-"));
    let payload = open().load_snapshot().unwrap().payload;
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(payload.keys.len(), 1);
    assert!(!partial);
    assert!(payload.keys[0].private_key == private);
    assert!(payload.keys[0].passphrase.as_deref() == Some("fixture-pass"));
    assert_eq!(payload.keys[0].extras["futureColor"], "blue");
    assert_eq!(payload.hosts.len(), 3);
    assert!(payload.hosts[0].password.as_deref() == Some("fixture-host"));
    assert_eq!(
        payload.hosts[1].host_chain.as_ref().unwrap().host_ids,
        ["jump"]
    );
    assert_eq!(
        payload.hosts[1].identity_file_id.as_ref(),
        Some(&payload.keys[0].id)
    );
    assert_eq!(
        payload.hosts[2].identity_id.as_ref(),
        Some(&payload.identities[0].id)
    );
    assert!(payload.identities[0].password.as_deref() == Some("fixture-id"));
    assert_eq!(
        payload.hosts[2].proxy_profile_id.as_ref(),
        Some(&payload.proxy_profiles[0].id)
    );
    assert!(payload.proxy_profiles[0].config.password.as_deref() == Some("fixture-proxy"));
}

#[test]
fn bad_credentials_remove_owners_not_just_auth_fields() {
    let mut doc = json!({"payload": {
        "keys": [{"id":"k","label":"key","type":"RSA","source":"imported","category":"key","privateKey":"plaintext","created":1}],
        "identities": [{"id":"i","label":"test","username":"user","authMethod":"key","keyId":"k","created":1}],
        "proxyProfiles": [{"id":"p","config":{"password":"enc:v1:!"}},{"id":"safe","config":{}}],
        "groupConfigs": [{"path":"team/sub"},{"path":"team","identityId":"i"},{"path":"other","telnetPassword":"bad"}],
        "hosts": [{"id":"1","group":"team/sub"},{"id":"2","proxyProfileId":"p"},
            {"id":"3","identityFileId":"k","identityFilePaths":["~/.ssh/other"]},
            {"id":"4","telnetIdentityId":"i"},{"id":"5","totp":{"uri":"plaintext","autoSubmit":true}},
            {"id":"6","group":"other"},{"id":"7","proxyConfig":{"password":"bad"}},
            {"id":"rdp","rdpConfig":{"identityId":"i"}},{"id":"vnc","vncConfig":{"identityId":"i"}},
            {"id":"proxy","proxyConfig":{"identityId":"i"}},
            {"id":"8","group":"teammate","proxyProfileId":"safe"}]
    }});
    let mut partial = false;
    recover(Path::new(""), &mut doc, true, &mut partial).unwrap();
    assert!(partial);
    let payload = &doc["payload"];
    for name in ["keys", "identities", "groupConfigs"] {
        assert_eq!(payload[name], json!([]));
    }
    assert_eq!(
        payload["hosts"],
        json!([{"id":"8","group":"teammate","proxyProfileId":"safe"}])
    );
    assert_eq!(payload["proxyProfiles"], json!([{"id":"safe","config":{}}]));
}

#[cfg(target_os = "linux")]
#[test]
fn unreadable_source_or_unwritable_target_defers_only_credential_owners() {
    let root = Path::new("");
    let mut payload = json!({"hosts":[{"id":"a","password":"fixture"},{"id":"b"}],
        "keys":[],"identities":[],"groupConfigs":[],"proxyProfiles":[]});
    let key = derive_key(b"test-wallet");
    seal_with(&mut payload, || Ok(key.clone())).unwrap();
    let mut doc = json!({"payload":payload});
    let mut unavailable = doc.clone();
    let mut partial = false;
    let failed = SourceCache {
        key: OnceCell::from(None),
        ..Default::default()
    };
    recover_with_source(root, &mut unavailable, true, &mut partial, &failed).unwrap();
    assert!(partial);
    assert_eq!(unavailable["payload"]["hosts"], json!([{"id":"b"}]));
    assert!(recover(root, &mut doc.clone(), false, &mut partial).is_err());
    let native = std::env::temp_dir().join(Uuid::new_v4().to_string());
    fs::create_dir_all(native.join("storage-key.lock")).unwrap();
    let device = Device::new(
        native.clone(),
        std::sync::Arc::new(crate::storage::MemorySecretStore::default()),
    );
    let cache = || SourceCache {
        key: OnceCell::from(Some(Source {
            keys: vec![key.clone()],
        })),
        device: Some(device.clone()),
        ..Default::default()
    };
    let mut pending = doc.clone();
    partial = false;
    recover_with_source(root, &mut pending, true, &mut partial, &cache()).unwrap();
    assert!(partial);
    assert_eq!(pending, unavailable);
    partial = false;
    assert!(open_file_passphrases(root, Some(r#"{"/good":""}"#), true, &mut partial, &cache())
        .unwrap().is_none());
    assert!(partial);
    fs::remove_dir(native.join("storage-key.lock")).unwrap();
    let source = cache();
    partial = false;
    recover_with_source(root, &mut doc, true, &mut partial, &source).unwrap();
    assert!(!partial);
    assert_eq!(doc["payload"]["hosts"][0]["password"], "fixture");
    fs::remove_dir_all(native).unwrap();
}

#[test]
fn no_path_alias_or_provider_fallback() {
    let root = Path::new("");
    let raw = r#"{"C:/keys/test":"", "c:\\KEYS\\test":"bad", "/good":"", "/bad":42, "/dup":"bad", "/dup":""}"#;
    let mut partial = false;
    let source = SourceCache::default();
    let plain = open_file_passphrases(root, Some(raw), true, &mut partial, &source)
        .unwrap()
        .unwrap();
    assert!(partial);
    assert_eq!(
        serde_json::from_str::<Value>(&plain).unwrap(),
        json!({"entries":{"/good":""}})
    );
    assert!(open_file_passphrases(root, Some(raw), false, &mut partial, &source).is_err());

    let mut ai = json!({"providers":[{"id":"bad","customHeaders":{"X":"plaintext"}},
        {"id":"dup"},{"id":"dup","apiKey":"bad"},{"id":"slot","credentialSlot":"x"},{"id":"safe","apiKey":""}],
        "activeProviderId":"bad","activeModelId":"model","webSearchConfig":{"apiKey":"enc:v1:!"}});
    partial = false;
    filter_ai(root, &source, &mut ai, &mut partial).unwrap();
    assert!(partial);
    assert_eq!(ai, json!({"providers":[{"id":"safe","apiKey":""}]}));
}
