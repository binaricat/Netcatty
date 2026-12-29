use super::*;
#[cfg(target_os = "linux")]
#[test]
fn locked_json_only_requires_password_without_creating_a_copy() {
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
    assert!(FileVaultStore::desktop_password_required().unwrap());
    let authorize = || FileVaultStore::authorize_desktop("synthetic lock").unwrap().unwrap();
    let original = r#"[{"id":"a","hostId":"north","url":"https://docs.test","title":"Docs"}]"#;
    fs::write(&file, original).unwrap();
    assert!(FileVaultStore::authorize_desktop("wrong").unwrap().is_none());
    let stale = authorize();
    let mut changed = record.clone();
    changed["timeoutMinutes"] = json!(10);
    fs::write(&lock, changed.to_string()).unwrap();
    assert!(stale().is_err());
    fs::write(&lock, record.to_string()).unwrap();
    authorize()().unwrap();
    assert!(!local.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    assert_eq!(fs::read_to_string(lock).unwrap(), record.to_string());
}

#[cfg(target_os = "linux")]
#[test]
fn locked_profile_requires_a_valid_verifier_even_with_extra_policy_fields() {
    let verifier = crate::crypto::WebCryptoCompatibleCrypto
        .create_app_lock_verifier("synthetic lock", 100_000)
        .unwrap();
    let record = json!({
        "enabled": true, "timeoutMinutes": 5, "passwordVerifier": verifier,
        "systemUnlockEnabled": false, "systemUnlockAutoPromptEnabled": false
    });
    assert_eq!(FileVaultStore::import_verifier(&record).unwrap(), verifier);
    let mut extended = record.clone();
    extended["systemUnlockEnabled"] = true.into();
    extended["futurePolicy"] = true.into();
    assert_eq!(FileVaultStore::import_verifier(&extended).unwrap(), verifier);
    for (key, value) in [
        ("enabled", json!(false)),
        ("passwordVerifier", Value::Null),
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
fn same_profile_import_allows_local_key_reference_not_portable_backup() {
    let mut payload = SyncPayload::default();
    payload.keys.push(serde_json::from_value(json!({"id":"k", "label":"fixture", "type":"ED25519", "privateKey":"", "filePath":"~/.ssh/fixture key", "source":"reference", "category":"key", "created":1})).unwrap());
    payload.hosts.push(serde_json::from_value(json!({"id":"h", "hostname":"fixture.invalid", "label":"fixture", "authMethod":"key", "identityFileId":"k", "identityFilePaths":["~/.ssh/fixture key"]})).unwrap());
    assert!(credentials::validate(&payload).is_err());
    credentials::validate_same_profile(&payload).unwrap();
    payload.keys[0].file_path = Some("bad\npath".into());
    assert!(credentials::validate_same_profile(&payload).is_err());
}
