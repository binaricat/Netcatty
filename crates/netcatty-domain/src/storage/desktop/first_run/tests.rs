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

#[cfg(target_os = "linux")]
#[test]
fn desktop_system_unlock_reads_policy_and_rechecks_the_lock_record() {
    const CHILD: &str = "NETCATTY_TEST_SYSTEM_UNLOCK_POLICY";
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["desktop_system_unlock_reads_policy", "--nocapture"])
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
    let lock = root.join("app-lock-settings.json");
    let disabled = json!({"enabled":true,"passwordVerifier":verifier,"timeoutMinutes":5,
        "systemUnlockEnabled":false,"systemUnlockAutoPromptEnabled":false});
    fs::write(&lock, disabled.to_string()).unwrap();
    assert_eq!(
        FileVaultStore::desktop_system_unlock_policy().unwrap(),
        super::DesktopSystemUnlockPolicy { enabled: false, auto_prompt_enabled: false },
    );
    assert!(FileVaultStore::authorize_desktop_system_unlock().unwrap().is_none());

    let enabled = json!({"enabled":true,"passwordVerifier":verifier,"timeoutMinutes":5,
        "systemUnlockEnabled":true,"systemUnlockAutoPromptEnabled":true});
    fs::write(&lock, enabled.to_string()).unwrap();
    assert_eq!(
        FileVaultStore::desktop_system_unlock_policy().unwrap(),
        super::DesktopSystemUnlockPolicy { enabled: true, auto_prompt_enabled: true },
    );
    let recheck = FileVaultStore::authorize_desktop_system_unlock().unwrap().unwrap();
    recheck().unwrap();
    let mut changed = enabled.clone();
    changed["systemUnlockEnabled"] = json!(false);
    fs::write(&lock, changed.to_string()).unwrap();
    assert!(recheck().is_err());
    fs::write(&lock, enabled.to_string()).unwrap();
    FileVaultStore::authorize_desktop_system_unlock().unwrap().unwrap()().unwrap();

    let unlocked = json!({"enabled":false,"passwordVerifier":null});
    fs::write(&lock, unlocked.to_string()).unwrap();
    assert_eq!(
        FileVaultStore::desktop_system_unlock_policy().unwrap(),
        super::DesktopSystemUnlockPolicy::default(),
    );
    assert!(FileVaultStore::authorize_desktop_system_unlock().is_err());
}
