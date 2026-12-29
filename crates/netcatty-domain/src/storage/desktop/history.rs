//! Access chat and replay records only when their consumers request them.
use super::*;
use crate::models::SyncStorageKeys;
use indexed_db::live::{CHATS, REPLAYS, Transaction};
use sha2::{Digest, Sha256};

/// Read-only listing. Deferred rows carry scope and timestamps, never a
/// replacement for the original session. Open their bodies with `read_chat`.
#[derive(Default)]
pub struct ChatHistory {
    pub rows: Vec<Value>,
    pub unavailable: Vec<String>,
    pub deferred: std::collections::BTreeSet<String>,
}

fn fingerprint(row: &Value) -> Result<[u8; 32], DomainError> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, row).map_err(|_| invalid())?;
    Ok(hash.finalize().into())
}

fn excluded(data: &Desktop) -> Result<std::collections::BTreeSet<String>, DomainError> {
    let recovery = data.db.read("netcatty_ai_sessions_idb_recovery_v1")?;
    indexed_db::blocked(recovery.as_deref()).map_err(|_| invalid())
}

impl FileVaultStore {
    /// Export a consistent revision without opening IndexedDB on normal startup.
    pub fn load_snapshot_with_chats(&self) -> Result<VaultSnapshot, DomainError> {
        let _lock = self.write_lock()?;
        let mut snapshot = self.load_snapshot()?;
        self.attach_chats(&mut snapshot.payload)?;
        Ok(snapshot)
    }

    /// Caller holds the vault writer lock, shared by chat and vault edits.
    pub fn attach_chats(&self, payload: &mut SyncPayload) -> Result<(), DomainError> {
        if let Some(data) = &self.desktop {
            payload.ai_sessions = Some(self.read_chats()?);
            payload.sync_meta = data
                .db
                .read(SyncStorageKeys::LOCAL_SYNC_META)?
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|_| invalid())?;
        }
        Ok(())
    }

    pub fn read_chats(&self) -> Result<Vec<Value>, DomainError> {
        self.read_chat_rows(None, None)
    }

    pub fn read_chat(&self, id: &str) -> Result<Option<Value>, DomainError> {
        Ok(self.read_chat_rows(Some(id), None)?.pop())
    }

    /// Display only. Never use the readable subset for export, sync or replacement.
    pub fn chat_history(&self, active: Option<&str>) -> Result<ChatHistory, DomainError> {
        let mut listing = ChatHistory::default();
        listing.rows = self.read_chat_rows(active, Some(&mut listing))?;
        Ok(listing)
    }

    fn read_chat_rows(
        &self,
        id: Option<&str>,
        listing: Option<&mut ChatHistory>,
    ) -> Result<Vec<Value>, DomainError> {
        let Some(data) = self.desktop.as_deref() else {
            let mut rows = self.load_snapshot()?.payload.ai_sessions.unwrap_or_default();
            if let Some(id) = id.filter(|_| listing.is_none()) {
                rows.retain(|row| row["id"] == id);
            }
            return Ok(rows);
        };
        if !data
            .root
            .join(indexed_db::PATH)
            .try_exists()
            .map_err(|_| invalid())?
        {
            return Ok(Vec::new());
        }
        let blocked = excluded(data)?;
        let mut tx = Transaction::open(&data.root, CHATS, false).map_err(|_| invalid())?;
        let mut rows = tx
            .select(&blocked, id, listing)
            .map_err(|_| invalid())?;
        rows.sort_by_key(|row| std::cmp::Reverse(row["updatedAt"].as_u64().unwrap_or_default()));
        Ok(rows)
    }

    pub fn edit_chats_if_changed(
        &self,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        self.edit_chat_rows(None, edit)
    }

    /// The edit only needs the named session unless it could evict older sessions.
    pub fn edit_chat(
        &self,
        id: &str,
        retention: Option<usize>,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        self.edit_chat_rows(Some((id, retention)), |snapshot| {
            edit(snapshot).map(|_| true)
        })
    }

    fn edit_chat_rows(
        &self,
        scope: Option<(&str, Option<usize>)>,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        let Some(data) = self.desktop.as_deref() else {
            return self.edit_snapshot_if_changed(edit).map(drop);
        };
        let _lock = self.write_lock()?;
        let mut snapshot = VaultSnapshot::default();
        let raw = data.db.read(SyncStorageKeys::LOCAL_SYNC_META)?;
        snapshot.payload.sync_meta = raw
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| invalid())?;
        let before = snapshot.payload.sync_meta.clone();
        Self::commit_chats(data, snapshot, scope, edit, |snapshot| {
            if snapshot.payload.sync_meta == before {
                return Ok(());
            }
            let meta = snapshot
                .payload
                .sync_meta
                .map(|m| serde_json::to_string(&m))
                .transpose()
                .map_err(|_| invalid())?;
            data.db.commit(&[(SyncStorageKeys::LOCAL_SYNC_META, meta)])
        })
    }

    pub(super) fn commit_chats(
        data: &Desktop,
        mut snapshot: VaultSnapshot,
        scope: Option<(&str, Option<usize>)>,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<bool, DomainError>,
        finish: impl FnOnce(VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let blocked = excluded(data)?;
        let mut tx = Transaction::open(&data.root, CHATS, true).map_err(|_| invalid())?;
        let only = scope.and_then(|(id, cap)| cap.is_none_or(|n| tx.count() < n).then_some(id));
        let rows = tx.select(&blocked, only, None).map_err(|_| invalid())?;
        // A deep copy here doubles the resident size of every image in the vault.
        let mut previous = BTreeMap::new();
        for row in &rows {
            let digest = if only.is_none() { Some(fingerprint(row)?) } else { None };
            previous.insert(row["id"].as_str().unwrap().to_owned(), digest);
        }
        snapshot.payload.ai_sessions = Some(rows);
        if !edit(&mut snapshot)? {
            return Ok(());
        }
        let mut changes = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for row in snapshot.payload.ai_sessions.take().unwrap_or_default() {
            let id = row["id"].as_str().ok_or_else(invalid)?.to_owned();
            if only.is_some_and(|target| target != id)
                || blocked.contains(&id)
                || !seen.insert(id.clone())
            {
                return Err(invalid());
            }
            if let Some(Some(before)) = previous.remove(&id) {
                if before == fingerprint(&row)? {
                    continue;
                }
            }
            changes.insert(id, Some(row));
        }
        changes.extend(previous.into_keys().map(|id| (id, None)));
        let changed = !changes.is_empty();
        tx.commit_with(changes, || finish(snapshot).map_err(|_| ()))
            .map_err(|_| invalid())?;
        if changed {
            *data.vault_modified.lock().unwrap() = Some(std::time::SystemTime::now());
        }
        Ok(())
    }
}

impl Desktop {
    pub(super) fn replays(&self) -> Result<BTreeMap<String, String>, DomainError> {
        if !self
            .root
            .join(indexed_db::PATH)
            .try_exists()
            .map_err(|_| invalid())?
        {
            return Ok(BTreeMap::new());
        }
        Transaction::open(&self.root, REPLAYS, false)
            .and_then(|mut tx| tx.read(&Default::default()))
            .map_err(|_| invalid())?
            .into_iter()
            .map(|row| {
                Ok((
                    row["id"].as_str().ok_or_else(invalid)?.to_owned(),
                    row["data"].as_str().ok_or_else(invalid)?.to_owned(),
                ))
            })
            .collect()
    }
}

impl FileVaultStore {
    pub fn desktop_replay(root: &Path, id: &str) -> Option<Result<Option<String>, DomainError>> {
        let data = active(root)?;
        Some((|| {
            if !data
                .root
                .join(indexed_db::PATH)
                .try_exists()
                .map_err(|_| invalid())?
            {
                return Ok(None);
            }
            Transaction::open(&data.root, REPLAYS, false)
                .and_then(|mut tx| tx.get(id))
                .map_err(|_| invalid())?
                .map(|row| row["data"].as_str().map(str::to_owned).ok_or_else(invalid))
                .transpose()
        })())
    }
}

impl Desktop {
    pub(super) fn save_replays(
        &self,
        changes: &BTreeMap<String, Option<String>>,
    ) -> Result<(), DomainError> {
        if !changes.is_empty() {
            let batch = changes
                .iter()
                .map(|(id, value)| {
                    (
                        id.clone(),
                        value.as_ref().map(|text| json!({"id":id,"data":text})),
                    )
                })
                .collect();
            Transaction::open(&self.root, REPLAYS, true)
                .and_then(|tx| tx.commit(batch))
                .map_err(|_| invalid())?;
        }
        Ok(())
    }
}
