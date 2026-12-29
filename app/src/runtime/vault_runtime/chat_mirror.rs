//! Debounced, per-profile backup generations for the local chat history.
use super::{
    DomainError, FileVaultStore, VaultSnapshot, VaultStore,
    chat_sessions::ChatSessionStore,
};
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const DELAY: Duration = Duration::from_secs(2);
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_GENERATIONS: usize = 5;
static PENDING: LazyLock<Mutex<HashMap<PathBuf, Instant>>> = LazyLock::new(Default::default);
// A quit flush and an expiring timer must observe one another's writes.
static WRITER: Mutex<()> = Mutex::new(());

fn generations(root: &Path) -> Vec<PathBuf> {
    let mut files = std::fs::read_dir(root.join("ai-sessions-backup"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| {
            f.file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("ai-sessions-") && s.ends_with(".json"))
        })
        .map(|f| f.path())
        .collect::<Vec<_>>();
    files.sort_unstable_by(|a, b| b.cmp(a));
    files
}
fn write_generation(root: &Path, records: &[Value]) -> Result<(), DomainError> {
    let store = FileVaultStore::with_dir(root.to_owned());
    let mut bytes = vec![b'['];
    for (index, record) in records.iter().enumerate() {
        if index != 0 { bytes.push(b','); }
        let mut row = record.clone();
        store.expand_chat_files(&mut row, &mut (MAX_BYTES as usize).saturating_sub(bytes.len()))?;
        serde_json::to_writer(&mut bytes, &row).map_err(|e| DomainError::Storage(e.to_string()))?;
        if bytes.len() as u64 >= MAX_BYTES {
            return Err(DomainError::Storage("Chat backup exceeds 64 MiB".into()));
        }
    }
    bytes.push(b']');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(DomainError::Storage("Chat backup exceeds 64 MiB".into()));
    }
    if let Some(last) = generations(root).first() {
        if last.metadata().is_ok_and(|m| m.len() == bytes.len() as u64)
            && std::fs::read(last).is_ok_and(|old| old == bytes)
        {
            return Ok(());
        }
    }
    let dir = root.join("ai-sessions-backup");
    let mut timestamp = chrono::Utc::now();
    let destination = loop {
        let path = dir.join(format!(
            "ai-sessions-{}.json",
            timestamp.format("%Y%m%dT%H%M%S-%3fZ")
        ));
        if !path.exists() {
            break path;
        }
        timestamp += chrono::Duration::milliseconds(1);
    };
    crate::runtime::settings_runtime::write_atomic(&destination, &bytes)?;
    for file in generations(root).into_iter().skip(MAX_GENERATIONS) {
        let _ = std::fs::remove_file(file);
    }
    Ok(())
}

pub(super) fn before_replacement(root: &Path, records: &[Value]) -> Result<(), DomainError> {
    let _writer = WRITER.lock();
    write_generation(root, records)
}

pub(super) fn before_eviction(root: &Path, records: &[Value]) {
    let _writer = WRITER.lock();
    let _ = write_generation(root, records);
}

pub(super) fn schedule(root: &Path) {
    let root = root.to_owned();
    if PENDING
        .lock()
        .insert(root.clone(), Instant::now() + DELAY)
        .is_some()
    {
        return;
    }
    // A burst shares one timer. Serializing is deferred until the last write settles.
    let fallback = root.clone();
    if std::thread::Builder::new()
        .name("chat-history-backup".into())
        .spawn(move || {
            loop {
                let Some(deadline) = PENDING.lock().get(&root).copied() else {
                    return;
                };
                let wait = deadline.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                    continue;
                }
                if write_pending(&root, false) {
                    return;
                }
            }
        })
        .is_err()
    {
        write_pending(&fallback, true);
    }
}
fn write_pending(root: &Path, force: bool) -> bool {
    let _writer = WRITER.lock();
    {
        let mut queue = PENDING.lock();
        let Some(&deadline) = queue.get(root) else {
            return true;
        };
        if !force && deadline > Instant::now() {
            return false;
        }
        queue.remove(root);
    }
    // The profile may have been removed while a timer was pending.
    let store = FileVaultStore::with_dir(root.to_owned());
    if store.vault_file_path().is_file() {
        if let Ok(Some(rows)) = store.load_snapshot().map(|db| db.payload.ai_sessions) {
            let _ = write_generation(root, &rows);
        }
    }
    true
}
pub(crate) fn flush(root: &Path) {
    write_pending(root, true);
}

pub(crate) fn latest(root: &Path) -> Option<Vec<Value>> {
    let _writer = WRITER.lock();
    for path in generations(root) {
        if !path.metadata().is_ok_and(|m| m.len() <= MAX_BYTES) {
            continue;
        }
        let Some(rows) = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Value>>(&bytes).ok())
        else {
            continue;
        };
        if rows.is_empty() {
            return Some(rows);
        }
        let valid = rows
            .into_iter()
            .filter(netcatty_catty_core::valid_chat)
            .collect::<Vec<_>>();
        if !valid.is_empty() {
            return Some(valid);
        }
    }
    None
}
fn recoverable_rows(store: &FileVaultStore) -> Result<Option<Vec<Value>>, DomainError> {
    let Some(mut restored) = latest(store.root_dir()) else {
        return Ok(None);
    };
    if let Some(limit) =
        crate::runtime::settings_runtime::SettingsRuntime::message_cap_in_dir(store.root_dir())
    {
        // Do not rotate the recovery source while the vault is being reconstructed.
        restored.sort_by(|a, b| {
            b["updatedAt"]
                .as_f64()
                .unwrap_or_default()
                .total_cmp(&a["updatedAt"].as_f64().unwrap_or_default())
        });
        restored.truncate(1000);
        for row in &mut restored {
            netcatty_catty_core::retain_messages(row, limit);
        }
    }
    Ok(Some(restored))
}

pub(super) fn restore_missing(
    store: &FileVaultStore,
    snapshot: &mut VaultSnapshot,
) -> Result<(), DomainError> {
    if snapshot.payload.ai_sessions.is_some() {
        return Ok(());
    }
    let Some(restored) = recoverable_rows(store)? else {
        return Ok(());
    };
    if let Some(repaired) = store.recover_chat_history(restored, || {
        super::chat_proof::forget_all(store.root_dir())
    })? {
        *snapshot = repaired;
    }
    Ok(())
}

pub(super) fn recover_if_chat_field_malformed(
    store: &FileVaultStore,
) -> Result<Option<VaultSnapshot>, DomainError> {
    let Some(recovered) = recoverable_rows(store)? else {
        return Ok(None);
    };
    store.recover_chat_history(recovered, || super::chat_proof::forget_all(store.root_dir()))
}

impl ChatSessionStore {
    pub(super) fn edit_chats(
        &self,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        self.0.edit_snapshot(edit)?;
        schedule(self.0.root_dir());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::vault_runtime::VaultRuntime;
    use serde_json::json;

    fn chat(id: &str) -> Value {
        json!({"id":id,"title":id,"agentId":"catty","scope":{"type":"global"},"updatedAt":2,
            "messages":[{"id":"m","role":"user","content":"fixture","timestamp":2}]})
    }

    #[test]
    fn chat_mirror_falls_back_to_a_valid_generation_and_preserves_other_vault_fields() {
        let root = tempfile::tempdir().unwrap();
        let store = FileVaultStore::with_dir(root.path().into());
        VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let folder = root.path().join("ai-sessions-backup");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("ai-sessions-1.json"),
            json!([chat("first"),{"invalid":true}]).to_string(),
        )
        .unwrap();
        std::fs::write(folder.join("ai-sessions-2.json"), b"corrupt").unwrap();
        std::fs::write(folder.join("ai-sessions-3.json"), b"[{\"id\":false}]").unwrap();
        let path = store.vault_file_path();
        let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        file["payload"]["aiSessions"] = "a malformed field".into();
        file["payload"]["untouchedFutureField"] = json!({"visible":"unrelated data"});
        file["rootExtension"] = json!([1, 2, 3]);
        std::fs::write(&path, file.to_string()).unwrap();
        let blocked = root.path().join("catty-summary-generations-v1");
        std::fs::write(&blocked, b"not a directory").unwrap();
        assert!(recover_if_chat_field_malformed(&store).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), file.to_string());
        std::fs::remove_file(blocked).unwrap();
        let opened = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        assert_eq!(opened.payload().ai_sessions, Some(vec![chat("first")]));
        let recovered: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(recovered["rootExtension"], file["rootExtension"]);
        assert_eq!(
            recovered["payload"]["untouchedFutureField"],
            file["payload"]["untouchedFutureField"]
        );
        let mut existing = recovered.clone();
        existing["payload"]["aiSessions"] = json!([]);
        std::fs::write(&path, existing.to_string()).unwrap();
        assert!(
            VaultRuntime::open_in_dir(root.path().into(), true)
                .unwrap()
                .payload()
                .ai_sessions
                .as_deref()
                .is_some_and(|rows| rows.is_empty())
        );
        std::fs::write(folder.join("ai-sessions-4.json"), b"[]").unwrap();
        existing["payload"]
            .as_object_mut()
            .unwrap()
            .remove("aiSessions");
        std::fs::write(&path, existing.to_string()).unwrap();
        assert_eq!(
            VaultRuntime::open_in_dir(root.path().into(), true)
                .unwrap()
                .payload()
                .ai_sessions
                .as_deref(),
            Some([].as_slice())
        );
        std::fs::write(&path, b"whole vault broken").unwrap();
        assert!(VaultRuntime::open_in_dir(root.path().into(), true).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"whole vault broken");
    }
}
