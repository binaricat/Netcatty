#[cfg(unix)]
use super::*;

#[cfg(unix)]
#[::core::prelude::v1::test]
fn linux_csv_atomic_write_failure_rolls_back_and_retries_in_same_runtime() {
    use netcatty_domain::storage::Device;
    use std::os::unix::fs::PermissionsExt;
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let secrets = Arc::new(MemorySecretStore::default());
    let device = Device::new(root.clone(), secrets.clone());
    let store = FileVaultStore::with_device(root.clone(), device);
    store.save_snapshot(&VaultSnapshot::default()).unwrap();
    let mut vault = VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();

    let csv = "Label,Hostname,Port\nAlpha,127.0.0.1,42131\nBeta,127.0.0.1,42132\n";
    let extended = format!("{csv}Gamma,127.0.0.1,42133\n");
    let import = |vault: &mut VaultRuntime, text: &str| {
        vault.import_named_texts_with(
            ImportFormat::Csv,
            &[("hosts.csv".into(), text.into())],
            None,
            None,
        )
    };
    assert_eq!(import(&mut vault, csv).unwrap().hosts.len(), 2);
    let original = vault.snapshot.clone();
    let last_saved = vault.last_saved.lock().clone();
    let path = store.vault_file_path();
    let bytes = fs::read(&path).unwrap();

    // Ensure vault.lock already exists so write_lock() can open it while dir is 0o500,
    // causing atomic temp creation/rename of vault.json to fail cleanly with PermissionDenied.
    assert!(root.join("vault.lock").is_file());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o500)).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| import(&mut vault, &extended)));
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let error = result.unwrap_or_else(|panic| resume_unwind(panic)).unwrap_err();
    assert!(
        matches!(&error, DomainError::Storage(_)),
        "expected storage write/rename error, got: {error}"
    );
    assert_eq!(vault.snapshot, original);
    assert_eq!(*vault.last_saved.lock(), last_saved);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!fs::read_dir(&root).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vault.json.tmp.")
    }));

    // Retry in the exact same VaultRuntime instance once the directory is writable again.
    let added = import(&mut vault, &extended).unwrap().hosts;
    assert_eq!(added.len(), 1);
    assert_eq!((added[0].label.as_str(), added[0].port), ("Gamma", Some(42133)));
    let mut expected = original.payload.hosts.clone();
    expected.extend(added);
    assert_eq!(vault.payload().hosts, expected);
    assert_eq!(store.load_snapshot().unwrap().payload.hosts, expected);
    assert!(import(&mut vault, &extended).unwrap().hosts.is_empty());
    assert_eq!(vault.payload().hosts, expected);
    assert_eq!(vault.last_saved.lock().payload.hosts, expected);
    assert_eq!(vault.reopen().unwrap().payload().hosts, expected);
}
