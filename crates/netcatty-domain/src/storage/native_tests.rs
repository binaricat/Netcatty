use super::*;
use serde_json::{json, Value};
use std::sync::Arc;

type PublishHook = Box<dyn Fn(&Path, &Path)>;
thread_local! {
    pub(super) static PUBLISH_HOOK: std::cell::RefCell<Option<PublishHook>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn before_publish(temp: &Path, target: &Path) {
    PUBLISH_HOOK.with_borrow(|hook| {
        if let Some(hook) = hook { hook(temp, target); }
    });
}

#[cfg(windows)]
#[test]
fn windows_reader_blocking_replace_preserves_vault_until_retry() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = std::env::temp_dir().join(format!("netcatty-locked-{}", Uuid::new_v4()));
    let system = Arc::new(MemorySecretStore::default());
    let open = || FileVaultStore::with_device(root.clone(), Device::new(root.clone(), system.clone()));
    let store = open();
    let mut snapshot = VaultSnapshot::default();
    snapshot.payload.hosts.push(crate::models::Host {
        id: "lab".into(), hostname: "lab.invalid".into(), label: "original".into(),
        ..Default::default()
    });
    store.save_snapshot(&snapshot).unwrap();
    let path = store.vault_file_path();
    let original = fs::read(&path).unwrap();
    // Permit reads and writes, but deny FILE_SHARE_DELETE required by rename.
    let reader = File::options().read(true).share_mode(3).open(&path).unwrap();
    snapshot.payload.hosts[0].label = "edited".into();
    let error = store.save_snapshot(&snapshot).unwrap_err();
    assert!(matches!(&error, DomainError::Storage(message) if message.starts_with("atomic rename ")), "{error}");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(open().load_snapshot().unwrap().payload.hosts[0].label, "original");
    assert!(!fs::read_dir(&root).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".tmp.")));
    drop(reader);
    store.save_snapshot(&snapshot).unwrap();
    assert_eq!(open().load_snapshot().unwrap().payload.hosts[0].label, "edited");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn protected_records_reopen_without_plaintext_and_reject_tampering() {
    let root = std::env::temp_dir().join(format!("netcatty-local-test-{}", Uuid::new_v4()));
    let system = Arc::new(MemorySecretStore::default());
    let open = || {
        let device = Device::new(root.clone(), system.clone());
        (
            FileVaultStore::with_device(root.clone(), device.clone()),
            ProfileSecrets::new(device, "vault"),
        )
    };
    let (store, secrets) = open();
    let snapshot:VaultSnapshot=serde_json::from_value(json!({"payload":{
      "hosts":[{"id":"h","hostname":"example.invalid","username":"demo","label":"测试","os":"linux","tags":[],"password":"test-marker-host","extraFixture":42}],
      "keys":[{"id":"k","type":"ED25519","label":"test","privateKey":"test-marker-key","created":1,"category":"key","source":"imported"}]
    }})).unwrap();
    store.save_snapshot(&snapshot).unwrap();
    secrets.set_secret("demo", "test-marker-value").unwrap();
    let raw = fs::read_to_string(store.vault_file_path()).unwrap();
    assert!(!raw.contains("test-marker-"));
    let fields: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        fields["localStorage"]["netcatty_hosts_v1"][0]["extraFixture"],
        42
    );
    assert!(fields["localStorage"]["netcatty_keys_v1"][0]["privateKey"]
        .as_str()
        .unwrap()
        .starts_with("enc:"));
    for file in fs::read_dir(root.join("credentials")).unwrap() {
        assert!(!fs::read_to_string(file.unwrap().path())
            .unwrap()
            .contains("test-marker-"));
    }
    let (reopened, values) = open();
    assert_eq!(
        values.get_secret("demo").unwrap().as_deref(),
        Some("test-marker-value")
    );
    assert_eq!(
        reopened.load_snapshot().unwrap().payload.keys,
        snapshot.payload.keys
    );
    reopened
        .edit_snapshot_fields(|doc| {
            doc["payload"]["hosts"][0]["label"] = "renamed".into();
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.load_snapshot().unwrap().payload.hosts[0]
            .password
            .as_deref(),
        Some("test-marker-host")
    );
    let missing = FileVaultStore::with_device(
        root.clone(),
        Device::new(root.clone(), Arc::new(MemorySecretStore::default())),
    );
    assert!(missing.load_snapshot().is_err());
    let mut altered = fields;
    altered["localStorage"]["netcatty_hosts_v1"][0]["id"] = "different".into();
    fs::write(
        store.vault_file_path(),
        serde_json::to_vec(&altered).unwrap(),
    )
    .unwrap();
    assert!(store.load_snapshot().is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn credential_status_refresh_uses_existing_key_and_never_provisions_a_new_one(){
    let root=std::env::temp_dir().join(format!("netcatty-status-{}",Uuid::new_v4()));
    let system=Arc::new(MemorySecretStore::default());
    let store=ProfileSecrets::new(Device::new(root.clone(),system.clone()),"vault");
    assert_eq!(store.protection_available(false),None);
    assert_eq!(store.protection_available(true),None);
    assert!(!root.exists());
    store.set_secret("fixture","test").unwrap();
    assert_eq!(store.protection_available(false),Some(true));
    assert_eq!(store.protection_available(true),Some(true));
    let marker=fs::read_to_string(root.join("storage-key-id")).unwrap();
    system.delete_secret(&marker).unwrap();
    assert_eq!(store.protection_available(true),Some(false));
    assert!(system.get_secret(&marker).unwrap().is_none());
    assert_eq!(fs::read_to_string(root.join("storage-key-id")).unwrap(),marker);
    fs::remove_dir_all(root).unwrap();
}
