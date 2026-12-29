//! Access chat and replay records only when their consumers request them.
use super::*;
use indexed_db::live::{CHATS, REPLAYS, Transaction};

fn excluded(data: &Desktop) -> Result<std::collections::BTreeSet<String>, DomainError> {
    let recovery = data.db.read("netcatty_ai_sessions_idb_recovery_v1")?;
    indexed_db::blocked(recovery.as_deref()).map_err(|_| invalid())
}

impl FileVaultStore {
    pub fn read_chats(&self) -> Result<Vec<Value>, DomainError> {
        let Some(data) = self.desktop.as_deref() else {
            return Ok(self
                .load_snapshot()?
                .payload
                .ai_sessions
                .unwrap_or_default());
        };
        if !data
            .root
            .join(indexed_db::PATH)
            .try_exists()
            .map_err(|_| invalid())?
        {
            return indexed_db::legacy_chats(data, Vec::new());
        }
        let blocked = excluded(data)?;
        let mut tx = Transaction::open(&data.root, CHATS, false).map_err(|_| invalid())?;
        let mut rows = tx.read(&blocked).map_err(|_| invalid())?;
        if tx.chat_marker().map_err(|_| invalid())?.is_some() {
            rows = indexed_db::legacy_chats(data, rows)?;
        }
        rows.sort_by_key(|row| std::cmp::Reverse(row["updatedAt"].as_u64().unwrap_or_default()));
        Ok(rows)
    }

    pub fn edit_chats_if_changed(
        &self,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        let Some(data) = self.desktop.as_deref() else {
            return self.edit_snapshot_if_changed(edit).map(drop);
        };
        let blocked = excluded(data)?;
        let mut tx = Transaction::open(&data.root, CHATS, true).map_err(|_| invalid())?;
        let rows = tx.read(&blocked).map_err(|_| invalid())?;
        let mut snapshot = VaultSnapshot::default();
        snapshot.payload.ai_sessions =
            Some(if tx.chat_marker().map_err(|_| invalid())?.is_some() {
                indexed_db::legacy_chats(data, rows.clone())?
            } else {
                rows.clone()
            });
        if !edit(&mut snapshot)? {
            return Ok(());
        }
        let mut previous: BTreeMap<_, _> = rows
            .into_iter()
            .map(|v| (v["id"].as_str().unwrap().to_owned(), v))
            .collect();
        let mut changes = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for row in snapshot.payload.ai_sessions.unwrap_or_default() {
            let id = row["id"].as_str().ok_or_else(invalid)?.to_owned();
            if blocked.contains(&id) || !seen.insert(id.clone()) {
                return Err(invalid());
            }
            if previous.remove(&id).as_ref() != Some(&row) {
                changes.insert(id, Some(row));
            }
        }
        changes.extend(previous.into_keys().map(|id| (id, None)));
        tx.commit(changes).map_err(|_| invalid())
    }

    pub fn desktop_replays(root: &Path) -> Option<Result<BTreeMap<String, String>, DomainError>> {
        let data = active(root)?;
        Some((|| {
            if !data
                .root
                .join(indexed_db::PATH)
                .try_exists()
                .map_err(|_| invalid())?
            {
                return Ok(BTreeMap::new());
            }
            Transaction::open(&data.root, REPLAYS, false)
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
        })())
    }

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

    pub fn save_desktop_replays(
        root: &Path,
        changes: &BTreeMap<String, Option<String>>,
    ) -> Result<bool, DomainError> {
        let Some(data) = active(root) else {
            return Ok(false);
        };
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
            Transaction::open(&data.root, REPLAYS, true)
                .and_then(|tx| tx.commit(batch))
                .map_err(|_| invalid())?;
        }
        Ok(true)
    }
}
