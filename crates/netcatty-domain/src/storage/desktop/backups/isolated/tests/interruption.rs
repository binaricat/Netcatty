use super::*;
use crate::storage::native_tests::PUBLISH_HOOK;
use std::time::{Duration, Instant};

const SLOT: &str = "local-vault-backup-key";
const CHILD: &str = "NETCATTY_BACKUP_INTERRUPTION_CHILD";

// Only synthetic keys: each process reconstructs its own in-memory keyring.
fn open(root: &Path) -> (FileVaultStore, ProfileSecrets) {
    let dir = root.join("native");
    let system = Arc::new(MemorySecretStore::default());
    let id = fs::read_to_string(dir.join("storage-key-id")).unwrap();
    system.set_secret(&id, &BASE64.encode([17; 32])).unwrap();
    let device = Device::new(dir.clone(), system);
    (
        FileVaultStore::with_device(dir, device.clone()),
        ProfileSecrets::new(device, "vault"),
    )
}

fn restore(root: &Path) -> Result<VaultSnapshot, DomainError> {
    let (store, secrets) = open(root);
    let history = History {
        root: root.join("electron"),
    };
    let mut rows = vec![];
    history.add_backups(&mut rows);
    let [row] = rows.as_slice() else {
        panic!("expected one original")
    };
    store.restore_from(
        || Ok(crate::storage::decode_backup_key(&secrets.get_secret(SLOT)?.unwrap()).unwrap()),
        None,
        Default::default(),
        |_| Ok(()),
        |_, _| Ok(()),
        |current| {
            history.read_with(
                &store,
                &row.path,
                Some(row.file_digest),
                current,
                |_, token| {
                    assert_eq!(token, b"token");
                    Ok(Zeroizing::new(fixture().to_string()))
                },
            )
        },
    )
}

fn interrupt(root: &Path, vault: bool, stop: bool) {
    let target = root.join("native/vault.json");
    let backups = root.join("native/backups");
    let ready = root.join("ready");
    PUBLISH_HOOK.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |tmp, path| {
            if (vault && path == target) || (!vault && path.parent() == Some(&backups)) {
                assert!(!fs::read_to_string(tmp).unwrap().contains("marker-"));
                if stop {
                    fs::write(&ready, b"synced").unwrap();
                    // A bounded wait also terminates an orphan if the parent dies.
                    std::thread::sleep(Duration::from_secs(45));
                    panic!("parent failed to stop child");
                }
                // Inject a real rename error without damaging the previous snapshot.
                fs::remove_file(tmp).unwrap();
            }
        }))
    });
    let result = restore(root);
    PUBLISH_HOOK.with_borrow_mut(|hook| *hook = None);
    assert!(matches!(result, Err(DomainError::Storage(s)) if s.contains("atomic rename")));
}

fn kill_at_publish(root: &Path, id: Uuid, vault: bool) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .env(CHILD, id.to_string())
        .env("NC_TEST_VAULT_PHASE", vault.to_string())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    while !root.join("ready").exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "child exited before fsync"
        );
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child did not reach publish boundary");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
}

#[test]
fn restore_publish_failure_and_process_kill_allow_retry() {
    let dir = |id: Uuid| std::env::temp_dir().join(format!("nc-restore-{id}"));
    if let Ok(id) = std::env::var(CHILD) {
        let root = dir(Uuid::parse_str(&id).unwrap());
        interrupt(
            &root,
            std::env::var("NC_TEST_VAULT_PHASE").unwrap() == "true",
            true,
        );
        return;
    }
    for (vault, stop) in [(false, false), (true, false), (false, true), (true, true)] {
        let id = Uuid::new_v4();
        let root = dir(id);
        fs::create_dir(&root).unwrap();
        let original = root.join("electron/vault-backups");
        fs::create_dir_all(&original).unwrap();
        let envelope = json!({"id":"one","createdAt":1,"reason":"before_restore",
            "payloadEncoding":"safeStorage-v1","payloadData":BASE64.encode(b"token")});
        fs::write(original.join("vault-backup-one.json"), envelope.to_string()).unwrap();
        let source = tree(&original);
        let native = root.join("native");
        fs::create_dir(&native).unwrap();
        fs::write(native.join("storage-key-id"), Uuid::new_v4().to_string()).unwrap();
        let (store, secrets) = open(&root);
        let key = generate_backup_key();
        secrets.set_secret(SLOT, &BASE64.encode(key)).unwrap();
        let old: VaultSnapshot = serde_json::from_value(json!({"payload":{"hosts":[
            {"id":"old","label":"original","hostname":"old.invalid","password":"marker-old"}]}}))
        .unwrap();
        store.save_snapshot(&old).unwrap();
        let before = fs::read(store.vault_file_path()).unwrap();
        let slots = tree(&native.join("credentials"));
        if stop {
            kill_at_publish(&root, id, vault);
        } else {
            interrupt(&root, vault, false);
        }
        let (cold, keys) = open(&root);
        assert_eq!(tree(&original), source);
        assert_eq!(tree(&native.join("credentials")), slots);
        assert_eq!(keys.get_secret(SLOT).unwrap().unwrap(), BASE64.encode(key));
        assert_eq!(fs::read(cold.vault_file_path()).unwrap(), before);
        let mut latest = cold.load_snapshot().unwrap();
        assert_eq!(
            latest.payload.hosts[0].password.as_deref(),
            Some("marker-old")
        );
        let copies = cold.list_backups().unwrap();
        assert_eq!(copies.len(), usize::from(vault));
        if vault {
            assert_eq!(
                cold.read_backup(&copies[0].path, &key)
                    .unwrap()
                    .payload
                    .hosts,
                latest.payload.hosts
            );
        }
        latest.payload.hosts[0].label = "edited after restart".into();
        latest.payload.hosts[0].password = Some("marker-new".into());
        cold.save_snapshot(&latest).unwrap();
        restore(&root).unwrap();
        let (cold, _) = open(&root);
        let incoming = cold.load_snapshot().unwrap().payload;
        assert_eq!(incoming.hosts.len(), 2);
        assert_eq!(incoming.hosts[0].password.as_deref(), Some("marker-j"));
        assert_eq!(incoming.keys[0].private_key, "marker-k");
        let interrupted = copies;
        let copies = cold.list_backups().unwrap();
        assert_eq!(copies.len(), interrupted.len() + 1);
        for first in &interrupted {
            assert!(copies.contains(first));
            assert_eq!(cold.read_backup(&first.path, &key).unwrap().payload.hosts, old.payload.hosts);
        }
        let edited = copies.iter().find(|b| !interrupted.contains(b)).unwrap();
        let saved = cold.read_backup(&edited.path, &key).unwrap();
        assert_eq!(saved.payload.hosts, latest.payload.hosts);
        // A caller can miss the successful return and retry the identical source.
        restore(&root).unwrap();
        let again = cold.list_backups().unwrap();
        assert!(copies.iter().all(|item| again.contains(item)));
        assert_eq!(
            cold.read_backup(&edited.path, &key)
                .unwrap()
                .payload
                .hosts,
            latest.payload.hosts
        );
        restore(&root).unwrap();
        assert_eq!(cold.list_backups().unwrap(), again);
        assert_eq!(tree(&original), source);
        assert_eq!(tree(&native.join("credentials")), slots);
        fs::remove_dir_all(root).unwrap();
    }
}
