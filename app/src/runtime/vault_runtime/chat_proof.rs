//! The vault and its backups never carry authority to replay summaries.
use super::chat_sessions::ChatSessionStore;
use netcatty_domain::DomainError;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Duration};

const DIR: &str = "catty-summary-generations-v1";
const TASK_DIR: &str = "catty-local-task-evidence-v1";
const TASK_MAX_FILE: u64 = 16 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskEvidence {
    sequence: u64,
    nonce: [u8; 16],
    excerpts: Vec<String>,
}

pub(super) struct PendingTaskProof {
    key: String,
    value: String,
    path: std::path::PathBuf,
    bytes: Vec<u8>,
}

fn task_account(root: &Path, id: &str, slot: u8) -> String {
    format!("task-v1-{}-{slot}", account(root, id))
}

fn task_digest(root: &Path, row: &Value, record: &TaskEvidence) -> Option<[u8; 32]> {
    let excerpts = &record.excerpts;
    let id = row["id"].as_str()?;
    if record.sequence == 0 || id.is_empty() || row["agentId"] != "catty" || !row["scope"].is_object()
        || excerpts.is_empty() || excerpts.len() > 4
        || excerpts.iter().any(|s| s.trim().is_empty() || s.encode_utf16().count() > 350)
    { return None; }
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, &("catty-task-evidence-v1", account(root,id), id, &row["scope"], record.sequence, excerpts)).ok()?;
    Some(digest.finalize().into())
}

fn read_task_file(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > TASK_MAX_FILE { return None; }
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(TASK_MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= TASK_MAX_FILE).then_some(bytes)
}

fn revoked(result: std::io::Result<()>) -> Result<(), DomainError> {
    match result {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(DomainError::Storage(format!("Cannot revoke chat summary: {e}"))),
    }
}

pub(super) fn forget_all(root: &Path) -> Result<(), DomainError> {
    revoked(fs::remove_dir_all(root.join(DIR)))?;
    revoked(fs::remove_dir_all(root.join(TASK_DIR)))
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
fn credential_result(key: String, value: Option<String>) -> Result<Option<String>, ()> {
    use netcatty_domain::storage::{KeyringSecretStore, SecretStore};
    if cfg!(test) {
        // Separate processes share a fake keyring, never the login keychain.
        let path = std::path::PathBuf::from(std::env::var_os("NETCATTY_TEST_SUMMARY_KEYRING").ok_or(())?).join(key);
        if let Some(value) = value {
            fs::write(path, value).map_err(|_| ())?;
            return Ok(None);
        }
        return match fs::read_to_string(path) {
            Ok(value) => Ok(Some(value)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        };
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().spawn(move || {
        let store = KeyringSecretStore::with_service("netcatty.catty.summary.v1");
        let result = if let Some(value) = value {
            store.set_secret(&key, &value).map(|_| None)
        } else {
            store.get_secret(&key)
        };
        let _ = tx.send(result.map_err(|_| ()));
    }).map_err(|_| ())?;
    rx.recv_timeout(Duration::from_millis(100)).map_err(|_| ())?
}

fn credential(key: String, value: Option<String>) -> Option<String> {
    credential_result(key,value).ok().flatten()
}

// A staged inactive slot cannot authenticate until its independent proof is
// published after the vault commit. The other authenticated slot remains
// readable on failure. Two files and two credential digest keys per chat.
fn read_task_slot(root: &Path, row: &Value, slot: u8) -> Result<Option<TaskEvidence>, ()> {
    let id = row["id"].as_str().ok_or(())?;
    let key = task_account(root, id, slot);
    let path = root.join(TASK_DIR).join(&key);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(meta) if !meta.is_file() || meta.len() > TASK_MAX_FILE => return Ok(None),
        Ok(_) => {}
    }
    let bytes = read_task_file(&path).ok_or(())?;
    let Ok(record) = serde_json::from_slice::<TaskEvidence>(&bytes) else { return Ok(None) };
    let Some(digest) = task_digest(root,row, &record) else { return Ok(None) };
    let proof_matches = credential_result(key, None)? == Some(proof(&record.nonce, digest));
    if !proof_matches { return Ok(None); }
    if read_task_file(&path).as_deref() != Some(bytes.as_slice()) { return Err(()); }
    Ok(Some(record))
}

fn newest_task(root: &Path, row: &Value) -> Result<Option<(u8, TaskEvidence)>, ()> {
    // An unreadable newer slot may contain a later amendment. Fail closed
    // to visible user rows instead of replaying a possibly superseded task.
    // Neither file is changed, so the prior proof remains recoverable.
    match (read_task_slot(root,row,0)?,read_task_slot(root,row,1)?) {
        (Some(a), Some(b)) => {
            if a.sequence == b.sequence { return Err(()); }
            Ok(Some(if a.sequence > b.sequence { (0,a) } else { (1,b) }))
        }
        (Some(a),None) => Ok(Some((0,a))),
        (None,Some(b)) => Ok(Some((1,b))),
        (None,None) => Ok(None),
    }
}

impl ChatSessionStore {
    pub(crate) fn forget_task_evidence(&self, id: &str) -> Result<(), DomainError> {
        let root = self.0.root_dir();
        for slot in [0,1] {
            revoked(fs::remove_file(root.join(TASK_DIR).join(task_account(root, id, slot))))?;
        }
        Ok(())
    }

    pub(super) fn forget_chat_authority(&self, id: &str) -> Result<(), DomainError> {
        self.forget_summary(id)?;
        self.forget_task_evidence(id)
    }

    pub(crate) fn has_task_evidence(&self, id: &str) -> bool {
        let root = self.0.root_dir();
        [0,1].into_iter().any(|slot| match fs::symlink_metadata(root.join(TASK_DIR).join(task_account(root,id,slot))) {
            Ok(_) => true,
            Err(err) => err.kind() != std::io::ErrorKind::NotFound,
        })
    }

    /// Local-only user quotes are never accepted from a vault/backup field.
    /// Require the same root/chat/scope and independently stored credential
    /// proof; tampered, missing, copied or malformed sidecars are inert.
    pub(crate) fn authenticated_task_evidence(&self, row: &Value) -> Option<Vec<String>> {
        newest_task(self.0.root_dir(),row).ok().flatten().map(|(_,record)|record.excerpts)
    }

    /// Stage only new authoritative quotes during an actual retention write.
    /// Write the inactive slot, so an aborted vault commit or failed keyring
    /// publication cannot erase the last authenticated generation. An invalid
    /// unpublished slot is reusable, but its contents are never trusted.
    pub(super) fn stage_task_evidence(&self, row: &Value, newly_dropped: &[String]) -> Result<Option<PendingTaskProof>, ()> {
        let id = row["id"].as_str().ok_or(())?;
        let root = self.0.root_dir();
        let (slot, sequence, previous) = match newest_task(root,row)? {
            Some((active,record)) => (1-active,record.sequence.checked_add(1).ok_or(())?,record.excerpts),
            None => (0,1,Vec::new()),
        };
        let excerpts = netcatty_transport::AiTurnRequest::retained_user_excerpts(
            previous.iter().chain(newly_dropped).map(String::as_str),
        );
        if excerpts == previous { return Ok(None); }
        let key = task_account(root,id,slot);
        let nonce = *uuid::Uuid::new_v4().as_bytes();
        let record = TaskEvidence { sequence, nonce, excerpts };
        let digest = task_digest(root,row,&record).ok_or(())?;
        let bytes = serde_json::to_vec(&record).map_err(|_| ())?;
        if bytes.len() as u64 > TASK_MAX_FILE { return Err(()); }
        let path = root.join(TASK_DIR).join(&key);
        crate::runtime::settings_runtime::write_atomic(&path, &bytes).map_err(|_| ())?;
        Ok(Some(PendingTaskProof { key, value:proof(&nonce,digest), path, bytes }))
    }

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

pub(super) fn publish_task_evidence(pending: PendingTaskProof) -> bool {
    // A concurrent save or deletion may have replaced/revoked this slot
    // before the post-commit proof could publish. Never report that as saved.
    let still_staged = || read_task_file(&pending.path).as_deref() == Some(pending.bytes.as_slice());
    still_staged()
        && credential_result(pending.key.clone(),Some(pending.value.clone())).is_ok()
        && still_staged()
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

#[test]
fn task_evidence_rotation_keeps_last_authenticated_generation() {
    const CHILD: &str = "NETCATTY_TASK_ROTATION_CHILD";
    let root = match std::env::var_os(CHILD) {
        Some(root) => std::path::PathBuf::from(root),
        None => {
            let dir = tempfile::tempdir().unwrap();
            let keyring = dir.path().join("keyring");
            fs::create_dir(&keyring).unwrap();
            let name = std::thread::current().name().unwrap().to_owned();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(CHILD, dir.path().join("profile"))
                .env("NETCATTY_TEST_SUMMARY_KEYRING", &keyring)
                .status().unwrap();
            assert!(status.success());
            return;
        }
    };
    let keyring = std::path::PathBuf::from(std::env::var_os("NETCATTY_TEST_SUMMARY_KEYRING").unwrap());
    let store = ChatSessionStore::new(root.clone());
    let row = serde_json::json!({"id":"fixture","agentId":"catty","title":"fixture","updatedAt":1,"scope":{"type":"global"},"messages":[]});
    store.save(row.clone(),None).unwrap();
    let stage = |text: &str| store.stage_task_evidence(&row,&[text.to_owned()]).unwrap().unwrap();
    let evidence = || store.authenticated_task_evidence(&row).unwrap_or_default();
    assert!(publish_task_evidence(stage("Use batch B3")));
    assert_eq!(evidence(),["Use batch B3"]);
    let other_root = root.with_file_name("copied-profile");
    let other_store = ChatSessionStore::new(other_root.clone());
    other_store.save(row.clone(),None).unwrap();
    let from = task_account(&root,"fixture",0);
    let to = task_account(&other_root,"fixture",0);
    fs::create_dir_all(other_root.join(TASK_DIR)).unwrap();
    fs::copy(root.join(TASK_DIR).join(&from),other_root.join(TASK_DIR).join(&to)).unwrap();
    fs::copy(keyring.join(from),keyring.join(to)).unwrap();
    assert!(other_store.authenticated_task_evidence(&row).is_none(),"copied proof is not authority for another local profile");
    // The vault commit never happened: authenticated previous slot survives.
    let _unpublished = stage("Use batch B4");
    assert_eq!(evidence(),["Use batch B3"]);
    assert!(publish_task_evidence(stage("Use batch B4")));
    assert_eq!(evidence(),["Use batch B3","Use batch B4"]);
    // Credential publication to inactive slot fails. Last authenticated slot
    // remains readable, and a later authoritative eviction can repair it.
    let blocked = stage("Use batch B3");
    let path = keyring.join(&blocked.key);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(!publish_task_evidence(blocked));
    assert!(evidence().is_empty(),"unreadable newer proof must not replay a stale task");
    fs::remove_dir(&path).unwrap();
    assert_eq!(evidence(),["Use batch B3","Use batch B4"],"previous authenticated file is still recoverable");
    assert!(publish_task_evidence(stage("Use batch B3")));
    assert_eq!(evidence(),["Use batch B3","Use batch B4","Use batch B3"]);
    // Late proof publication cannot recreate a revoked slot.
    let late = stage("Use batch B5");
    store.delete("fixture").unwrap();
    assert!(!publish_task_evidence(late));
    store.save(row.clone(),None).unwrap();
    assert!(evidence().is_empty());
    // First-ever publication failure cannot permanently block new evidence.
    let first = stage("Unpublished task");
    let path = keyring.join(&first.key);
    if path.is_file() { fs::remove_file(&path).unwrap(); }
    fs::create_dir(&path).unwrap();
    assert!(!publish_task_evidence(first));
    assert!(evidence().is_empty());
    fs::remove_dir(&path).unwrap();
    assert!(publish_task_evidence(stage("New authoritative task")));
    assert_eq!(evidence(),["New authoritative task"]);
    // A genuine vault save still commits when keyring publication is blocked.
    // It returns a separate warning rather than silently losing cold evidence.
    let blocked_key = task_account(&root,"fixture",1);
    let path = keyring.join(blocked_key);
    if path.is_file() { fs::remove_file(&path).unwrap(); }
    fs::create_dir(&path).unwrap();
    let before = store.read().unwrap().remove(0);
    let mut proposed = before.clone();
    proposed["messages"] = serde_json::json!([{"id":"new","role":"user","content":"new visible request","timestamp":2}]);
    let (_,warning) = store.save_with_task_evidence(proposed.clone(),Some(&before),Some(500),true,Some(vec!["New evicted amendment".into()])).unwrap();
    assert!(warning);
    assert_eq!(store.read().unwrap(),[proposed.clone()]);
    assert!(evidence().is_empty());
    let mut next = proposed.clone();
    next["messages"].as_array_mut().unwrap().push(serde_json::json!({"id":"next","role":"user","content":"next visible request","timestamp":3}));
    let (_,warning) = store.save_with_task_evidence(next.clone(),Some(&proposed),Some(500),true,Some(vec!["Another evicted amendment".into()])).unwrap();
    assert!(warning,"staging unavailable must also be reported, not silently lost");
    assert_eq!(store.read().unwrap(),[next]);
    fs::remove_dir(path).unwrap();
    assert_eq!(evidence(),["New authoritative task"]);
}
