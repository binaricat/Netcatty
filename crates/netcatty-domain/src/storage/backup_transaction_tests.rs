use super::*;
use crate::models::Host;
use serde_json::json;

fn host_snapshot(id: &str, label: &str) -> VaultSnapshot {
    let mut snap = VaultSnapshot::default();
    snap.payload.hosts.push(Host {
        id: id.into(),
        label: label.into(),
        hostname: format!("{id}.invalid"),
        ..Host::default()
    });
    snap
}

#[test]
fn check_backup_key_rejects_symlink_and_directory_named_like_backup() {
    let dir = std::env::temp_dir().join(format!("nc-bk-key-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = FileVaultStore::with_dir(dir.clone());
    let key = generate_backup_key();
    store.save_snapshot(&host_snapshot("h1", "One")).unwrap();
    let valid = store.create_backup("manual", 5, &key).unwrap().unwrap();
    assert!(store.check_backup_key(Some(&key)).is_ok());

    // Subdirectory masquerading as a backup-*.json file must fail closed.
    let fake_dir = store.backups_dir().join("backup-2-subdir.json");
    fs::create_dir(&fake_dir).unwrap();
    assert!(store.check_backup_key(Some(&key)).is_err());
    assert!(store.create_backup("manual", 5, &key).is_err());
    fs::remove_dir(&fake_dir).unwrap();
    assert!(store.check_backup_key(Some(&key)).is_ok());

    // Symlink masquerading as a backup-*.json file must fail closed on Unix.
    #[cfg(unix)]
    {
        let link = store.backups_dir().join("backup-3-link.json");
        std::os::unix::fs::symlink(&valid, &link).unwrap();
        assert!(store.check_backup_key(Some(&key)).is_err());
        assert!(store.create_backup("manual", 5, &key).is_err());
        fs::remove_file(&link).unwrap();
        assert!(store.check_backup_key(Some(&key)).is_ok());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn prune_locked_protects_new_backup_even_with_future_timestamp_clock_skew() {
    let dir = std::env::temp_dir().join(format!("nc-bk-skew-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = FileVaultStore::with_dir(dir.clone());
    let key = generate_backup_key();

    store.save_snapshot(&host_snapshot("old", "Old")).unwrap();
    let first = store.create_backup("manual", 5, &key).unwrap().unwrap();
    // Simulate an older backup whose filename sorts in the far future due to clock skew.
    let future = store.backups_dir().join("backup-9999999999999-future.json");
    fs::rename(&first, &future).unwrap();

    store.save_snapshot(&host_snapshot("new", "New")).unwrap();
    let newest = store
        .create_backup_with_settings("manual", 1, &key, Default::default(), |_| Ok(()))
        .unwrap()
        .unwrap();
    assert!(newest.is_file());
    assert!(!future.exists(), "future-timestamped older backup must be pruned when retention=1");
    let listed = store.list_backups().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].path, newest);
    assert_eq!(store.read_backup(&newest, &key).unwrap().payload.hosts[0].id, "new");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn restore_rejects_symlink_or_oversized_native_backup_without_mutating_vault() {
    let dir = std::env::temp_dir().join(format!("nc-bk-oversize-{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = FileVaultStore::with_dir(dir.clone());
    let key = generate_backup_key();
    store.save_snapshot(&host_snapshot("orig", "Original")).unwrap();
    let before = fs::read(store.vault_file_path()).unwrap();
    fs::create_dir_all(store.backups_dir()).unwrap();

    // Oversized sparse file (> MAX_BACKUP_FILE_BYTES) must be rejected before writing a protective backup.
    let huge = store.backups_dir().join("backup-1-huge.json");
    let f = File::create(&huge).unwrap();
    f.set_len(MAX_BACKUP_FILE_BYTES + 1).unwrap();
    drop(f);
    assert!(store
        .restore_with_backup(&huge, &key, 5, Default::default(), |_, _| panic!("must not prepare"))
        .is_err());
    assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
    assert!(store.list_backups().unwrap().is_empty());
    fs::remove_file(&huge).unwrap();

    // Symlink in backups dir must be rejected before writing a protective backup.
    #[cfg(unix)]
    {
        let valid = store.create_backup("manual", 5, &key).unwrap().unwrap();
        let target = dir.join("outside.json");
        fs::rename(&valid, &target).unwrap();
        let link = store.backups_dir().join("backup-2-link.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(store
            .restore_with_backup(&link, &key, 5, Default::default(), |_, _| panic!("must not prepare"))
            .is_err());
        assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
        assert!(store.list_backups().unwrap().is_empty());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn native_backup_prune_never_touches_electron_vault_backups_directory() {
    let dir = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("nc-bk-iso-{}", Uuid::new_v4()));
    let electron_backups = dir.join("electron/vault-backups");
    let native = dir.join("native");
    fs::create_dir_all(&electron_backups).unwrap();
    fs::create_dir_all(&native).unwrap();
    let electron_file = electron_backups.join("vault-backup-keep.json");
    let electron_bytes = serde_json::to_vec(&json!({
        "id": "keep",
        "reason": "before_restore",
        "createdAt": 1234,
        "preview": {"hostCount": 1},
        "payloadEncoding": "safeStorage-v1",
        "payloadData": BASE64.encode(b"opaque")
    }))
    .unwrap();
    fs::write(&electron_file, &electron_bytes).unwrap();

    let store = FileVaultStore::with_dir(native);
    let key = generate_backup_key();
    store.save_snapshot(&host_snapshot("a", "A")).unwrap();
    store.create_backup("manual", 1, &key).unwrap().unwrap();
    store.save_snapshot(&host_snapshot("b", "B")).unwrap();
    store.create_backup("manual", 1, &key).unwrap().unwrap();

    assert_eq!(store.list_backups().unwrap().len(), 1);
    assert_eq!(fs::read(&electron_file).unwrap(), electron_bytes);
    fs::remove_dir_all(dir).unwrap();
}
