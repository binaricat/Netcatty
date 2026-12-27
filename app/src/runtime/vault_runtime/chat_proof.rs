//! The vault and its backups never carry authority to replay summaries.
use super::chat_sessions::ChatSessionStore;
use netcatty_domain::DomainError;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Duration};

const DIR: &str = "catty-summary-generations-v1";

fn revoked(result: std::io::Result<()>) -> Result<(), DomainError> {
    match result {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(DomainError::Storage(format!("Cannot revoke chat summary: {e}"))),
    }
}

pub(super) fn forget_all(root: &Path) -> Result<(), DomainError> {
    revoked(fs::remove_dir_all(root.join(DIR)))
}

fn account(root: &Path, id: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(root.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(id);
    format!("{:x}", hash.finalize())
}

// Bound the wait even when a platform credential service is locked or stalled.
// A late write cannot authenticate another generation.
fn credential(key: String, value: Option<String>) -> Option<String> {
    use netcatty_domain::storage::{KeyringSecretStore, SecretStore};
    if cfg!(test) {
        // Separate processes share a fake keyring, never the login keychain.
        let path = std::path::PathBuf::from(std::env::var_os("NETCATTY_TEST_SUMMARY_KEYRING")?).join(key);
        if let Some(value) = value {
            fs::write(path, value).ok()?;
            return None;
        }
        return fs::read_to_string(path).ok();
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let store = KeyringSecretStore::with_service("netcatty.catty.summary.v1");
        if let Some(value) = value {
            let _ = store.set_secret(&key, &value);
        } else if let Ok(Some(value)) = store.get_secret(&key) {
            let _ = tx.send(value);
        }
    }).ok()?;
    rx.recv_timeout(Duration::from_millis(100)).ok()
}

impl ChatSessionStore {
    pub(super) fn forget_summary(&self, id: &str) -> Result<(), DomainError> {
        let root = self.0.root_dir();
        revoked(fs::remove_file(root.join(DIR).join(account(root, id))))
    }

    // Rotate under the vault writer lock. Only publish to the keychain after
    // the snapshot commits; either half on its own is unusable after a crash.
    pub(super) fn stage_summary(&self, id: &str, digest: [u8; 32]) -> Option<(String, String)> {
        let root = self.0.root_dir();
        let key = account(root, id);
        let nonce = uuid::Uuid::new_v4();
        crate::runtime::settings_runtime::write_atomic(&root.join(DIR).join(&key), nonce.as_bytes()).ok()?;
        Some((key, proof(nonce.as_bytes(), digest)))
    }

    pub(crate) fn authentic_summary(&self, row: &Value, digest: [u8; 32]) -> bool {
        let Some(id) = row["id"].as_str() else { return false };
        let root = self.0.root_dir();
        let key = account(root, id);
        let path = root.join(DIR).join(&key);
        let Ok(nonce) = fs::read(&path) else { return false };
        nonce.len() == 16 && credential(key, None) == Some(proof(&nonce, digest))
            && fs::read(path).ok() == Some(nonce)
    }
}

pub(super) fn publish((key, value): (String, String)) {
    credential(key, Some(value));
}

fn proof(nonce: &[u8], digest: [u8; 32]) -> String {
    format!("{:x}", Sha256::new().chain_update(nonce).chain_update(digest).finalize())
}

#[test]
fn failed_revocation_blocks_import_delete_and_recreation() {
    use super::chat_backup::ImportContext;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = ChatSessionStore::new(root.into());
    let row = serde_json::json!({"id":"a","scope":{"type":"global"},"title":"a",
        "agentId":"catty","updatedAt":1,"messages":[]});
    store.save(row.clone(), None).unwrap();
    let backup = root.join("backup.json");
    store.export_backup(&backup, None).unwrap();
    let blocked = root.join(DIR).join(account(root, "a"));
    fs::create_dir_all(&blocked).unwrap();
    let import = || store.import_backup(&backup, ImportContext {
        live_targets: Default::default(),
        active_chats: Default::default(),
        message_cap: None,
    });
    assert!(import().is_err());
    assert!(store.delete("a").is_err());
    assert_eq!(store.read().unwrap(), vec![row.clone()]);
    fs::remove_dir(&blocked).unwrap();
    store.delete("a").unwrap();
    fs::create_dir(&blocked).unwrap();
    assert!(store.save(row, None).is_err());
    assert!(import().is_err());
    assert!(store.read().unwrap().is_empty());
    fs::remove_dir(blocked).unwrap();
    assert_eq!(import().unwrap(), 1);
}

#[test]
fn summary_import_revokes_identical_chats_only_at_commit_and_skips_ineligible_rows() {
    use super::chat_backup::ImportContext;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = ChatSessionStore::new(root.into());
    let proof_path = |id| root.join(DIR).join(account(root, id));
    let mut imported = Vec::new();
    for id in ["same", "busy", "other-agent", "absent"] {
        let row = json!({"id":id,"scope":{"type":"global"},"title":id,
            "agentId":"catty","updatedAt":1,"messages":[]});
        store.save(row.clone(), None).unwrap();
        store.stage_summary(id, [1; 32]).unwrap();
        if id != "absent" {
            imported.push(row);
        }
    }
    let before = store.read().unwrap();
    let mut mismatch = imported[2].clone();
    mismatch["agentId"] = json!("other");
    mismatch["updatedAt"] = json!(2);
    imported.push(mismatch);
    let plan = store
        .plan_import(
            imported,
            ImportContext {
                live_targets: Default::default(),
                active_chats: Default::default(),
                message_cap: Some(50),
            },
            false,
            &["busy".to_owned()].into(),
        )
        .unwrap();
    assert!(proof_path("same").exists());
    store.commit_import(plan).unwrap();
    assert!(!proof_path("same").exists());
    for id in ["busy", "other-agent", "absent"] {
        assert!(proof_path(id).exists(), "{id}");
    }
    assert_eq!(store.read().unwrap(), before);
}
