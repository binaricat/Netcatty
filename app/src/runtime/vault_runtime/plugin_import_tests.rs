use super::*;
use netcatty_domain::storage::{Device, ProfileSecrets};
use serde_json::json;

fn records() -> Vec<Value> {
    vec![
        json!({"type":"draft","draft":{"kind":"host","value":{"hostname":"fixture.invalid","identityId":"account","group":"staging"}}}),
        json!({"type":"draft","draft":{"kind":"identity","value":{"label":"deploy","username":"worker","authMethod":"key","password":" sample password ","id":"account","keyId":"source-key"}}}),
        json!({"type":"draft","draft":{"kind":"key","value":{"label":"worker","type":"ED25519","id":"source-key","privateKey":"sample private key","passphrase":"sample phrase"}}}),
        json!({"type":"draft","draft":{"kind":"snippet","value":{"label":"test","command":"echo hello"}}}),
        json!({"type":"draft","draft":{"kind":"group","value":"staging"}}),
    ]
}

#[test]
fn import_rechecks_latest_vault_and_reopens_with_protected_credentials() {
    let root = tempfile::tempdir().unwrap();
    let system = Arc::new(MemorySecretStore::default());
    let open = || {
        let device = Device::new(root.path().into(), system.clone());
        let store = FileVaultStore::with_device(root.path().into(), device.clone());
        VaultRuntime::open_with_store(store, Arc::new(ProfileSecrets::new(device, "vault")))
            .unwrap()
    };
    let mut vault = open();
    let mut other = open();
    let data = records();
    let before = vault.snapshot().clone();
    let preview = vault.preview_plugin_import(&data, Some("Target")).unwrap();
    assert_eq!(vault.snapshot(), &before);
    assert_eq!(preview.counts.added, 5);
    assert_eq!(
        other.commit_plugin_import(&data, Some("Target")).unwrap(),
        preview.counts
    );
    assert_eq!(
        vault
            .commit_plugin_import(&data, Some("Target"))
            .unwrap()
            .added,
        0
    );
    drop(other);
    drop(vault);
    let vault = open();
    check_imported(&vault);
    let raw = fs::read(vault.store.vault_file_path()).unwrap();
    for secret in ["sample password", "sample phrase", "sample private key"] {
        assert!(!raw
            .windows(secret.len())
            .any(|chunk| chunk == secret.as_bytes()));
    }
}

#[derive(Default, Debug)]
struct FailingStore(parking_lot::Mutex<BTreeMap<String, String>>);
impl SecretStore for FailingStore {
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        if key.ends_with(":passphrase") {
            return Err(DomainError::SecretStore("test failure".into()));
        }
        self.0.lock().insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        Ok(self.0.lock().get(key).cloned())
    }
    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        self.0.lock().remove(key);
        Ok(())
    }
}

#[test]
fn errors_cannot_leave_partial_records_or_credentials() {
    let root = tempfile::tempdir().unwrap();
    let credentials = Arc::new(FailingStore::default());
    let mut vault = VaultRuntime::open_with_store(
        FileVaultStore::with_dir(root.path().into()),
        credentials.clone(),
    )
    .unwrap();
    let before = vault.snapshot().clone();
    let mut data = records();
    let error = vault.commit_plugin_import(&data, None).unwrap_err();
    assert!(error.contains("test failure"));
    assert!(credentials.0.lock().is_empty());
    assert_eq!(vault.snapshot(), &before);
    assert_eq!(vault.store.load_snapshot().unwrap(), before);
    data.push(json!({"type":"error","message":"bad file"}));
    let preview = vault.preview_plugin_import(&data, None).unwrap();
    assert_eq!(preview.validation_errors, 1);
    assert!(vault
        .commit_plugin_import(&data, None)
        .unwrap_err()
        .contains("errors"));
    assert!(credentials.0.lock().is_empty());
    assert_eq!(vault.store.load_snapshot().unwrap(), before);
}

fn check_imported(vault: &VaultRuntime) {
    let p = vault.payload();
    let host = p
        .hosts
        .iter()
        .find(|h| h.hostname == "fixture.invalid")
        .unwrap();
    let identity = p
        .identities
        .iter()
        .find(|i| Some(&i.id) == host.identity_id.as_ref())
        .unwrap();
    let key = p
        .keys
        .iter()
        .find(|k| Some(&k.id) == identity.key_id.as_ref())
        .unwrap();
    assert_eq!(host.group.as_deref(), Some("Target"));
    assert_eq!(
        p.hosts
            .iter()
            .filter(|h| h.hostname == "fixture.invalid")
            .count(),
        1
    );
    assert_eq!(
        vault.identity_password(identity).unwrap().as_deref(),
        Some(" sample password ")
    );
    assert_eq!(
        vault
            .load_secret(&format!("key:{}:passphrase", key.id))
            .unwrap()
            .as_deref(),
        Some("sample phrase")
    );
    assert_eq!(key.private_key, "sample private key");
    assert!(p.group_configs.iter().any(|g| g.path == "Target"));
    assert!(p.snippets.iter().any(|s| s.command == "echo hello"));
}

#[test]
fn electron_multi_encoding_hosts_import_save_reopen_and_round_trip() {
    use crate::chrome::sftp::SftpEncoding;
    use crate::runtime::sftp_runtime::map_ui_encoding;
    use netcatty_transport::sftp::FilenameEncodingDetector;

    let root = tempfile::tempdir().unwrap();
    let system = Arc::new(MemorySecretStore::default());
    let open = || {
        let device = Device::new(root.path().into(), system.clone());
        let store = FileVaultStore::with_device(root.path().into(), device.clone());
        VaultRuntime::open_with_store(store, Arc::new(ProfileSecrets::new(device, "vault")))
            .unwrap()
    };

    // Mirrors Electron vault-electron-encoding batch plus additional CJK/legacy encodings.
    let cases = [
        ("utf8.invalid", "UTF8", "utf-8", encoding_rs::UTF_8, "日本語.txt"),
        ("sjis.invalid", "shift_jis", "shift_jis", encoding_rs::SHIFT_JIS, "表テスト.txt"),
        ("gb.invalid", "gb18030", "gb18030", encoding_rs::GB18030, "测试文件.txt"),
        ("big5.invalid", "big5", "big5", encoding_rs::BIG5, "繁體測試.txt"),
        ("eucjp.invalid", "euc-jp", "euc-jp", encoding_rs::EUC_JP, "設定ファイル.txt"),
        ("euckr.invalid", "euc-kr", "euc-kr", encoding_rs::EUC_KR, "한국어.txt"),
        ("win1252.invalid", "windows-1252", "windows-1252", encoding_rs::WINDOWS_1252, "café.txt"),
    ];
    let data: Vec<Value> = cases
        .iter()
        .map(|(hostname, enc, _, _, _)| {
            json!({
                "type": "draft",
                "draft": {
                    "kind": "host",
                    "value": {
                        "hostname": hostname,
                        "sftpEncoding": enc,
                    }
                }
            })
        })
        .collect();

    let mut vault = open();
    let preview = vault.preview_plugin_import(&data, None).unwrap();
    assert_eq!(preview.validation_errors, 0, "errors: {:?}", preview.errors);
    assert_eq!(preview.counts.added, cases.len());
    assert_eq!(vault.commit_plugin_import(&data, None).unwrap().added, cases.len());
    drop(vault);

    // Reopen persisted vault from disk and verify exact round-trip + SFTP filename codec.
    let reopened = open();
    for (hostname, _, expected_wire, enc, sample_name) in cases {
        let host = reopened
            .payload()
            .hosts
            .iter()
            .find(|h| h.hostname == hostname)
            .unwrap_or_else(|| panic!("missing reopened host {hostname}"));
        let host_json = serde_json::to_value(host).unwrap();
        assert_eq!(host_json["sftpEncoding"], expected_wire);

        let ui_enc = SftpEncoding::from_host(host.sftp_encoding);
        let transport_enc = map_ui_encoding(ui_enc);
        assert_eq!(transport_enc.as_str(), expected_wire);

        let detector = FilenameEncodingDetector::new(transport_enc);
        let (wire_bytes, _, unmappable) = enc.encode(sample_name);
        assert!(!unmappable);
        let resolved = detector.resolve_for_listing(&[wire_bytes.as_ref()]);
        let decoded = detector.checked_name(wire_bytes.as_ref(), resolved).unwrap();
        assert_eq!(decoded, sample_name);
        let full_path = format!("/dir/{decoded}");
        let (expected_path_bytes, _, _) = enc.encode(&full_path);
        assert_eq!(detector.encode_path(&full_path).as_bytes(), expected_path_bytes.as_ref());
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the real Electron test runtime with its fake Keychain"]
fn imports_in_isolated_electron_profile() {
    use super::super::desktop_tests::{open, run};
    let profile = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let root = profile.path();
    fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    run(root, "seed", 1);
    let data = records();
    let mut vault = open(root, local.path());
    assert_eq!(
        vault
            .commit_plugin_import(&data, Some("Target"))
            .unwrap()
            .added,
        5
    );
    drop(vault);
    let mut vault = open(root, local.path());
    check_imported(&vault);
    assert_eq!(
        vault
            .commit_plugin_import(&data, Some("Target"))
            .unwrap()
            .added,
        0
    );
    assert_eq!(
        vault.load_secret("host:password:h0").unwrap().as_deref(),
        Some("demo-口令-1")
    );
    assert_eq!(
        vault.load_secret("key:k:passphrase").unwrap().as_deref(),
        Some("test-passphrase")
    );
}
