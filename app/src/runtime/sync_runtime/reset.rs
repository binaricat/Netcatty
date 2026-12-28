//! Reset the local vault and discard its merge baseline. The first successful
//! recovery is download-only, even after restart and under PreferLocal.
use super::*;
use crate::runtime::vault_runtime::VaultRuntime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Recovery {
    Legacy,
    Replica,
}

impl SyncRuntime {
    pub(crate) fn recovering_vault(&self) -> bool {
        self.awaiting_download.is_some()
    }

    pub(crate) fn clear_local_vault(
        &mut self,
        vault: &mut VaultRuntime,
    ) -> Result<(), DomainError> {
        let (key, _) = self.unlocked_credentials().ok_or_else(|| {
            DomainError::SyncBlocked("Unlock sync before clearing local data.".into())
        })?;
        let _guard = self.state_lock()?;
        self.validate_key(&key)?;
        if self.state.checkpoints_dir != vault.root_dir().join("checkpoints") {
            return Err(DomainError::SyncBlocked("The active vault changed.".into()));
        }
        if !self.pending_key_updates.is_empty() {
            return Err(DomainError::SyncBlocked(
                "Finish the cloud master key update before clearing local data.".into(),
            ));
        }
        let mode = if self.replica_status(&key)?.0 {
            Recovery::Replica
        } else {
            Recovery::Legacy
        };
        let history_path = self.state.checkpoints_dir.join(history::HISTORY_FILE);
        let history = match fs::read(&history_path) {
            Ok(raw) => Some(raw),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(DomainError::Storage(e.to_string())),
        };

        let state = self.state.clone();
        let prior = self.awaiting_download;
        let base = self.encrypted_base.take();
        let base_snapshots = std::mem::take(&mut self.encrypted_base_snapshots);
        let replica = self.encrypted_replica_store.take();
        let anchors = std::mem::take(&mut self.remote_anchors);
        self.awaiting_download = Some(mode);
        self.state.local_version = 0;
        self.state.local_updated_at_ms = None;
        self.state.last_content_hash = None;
        self.state.last_synced_base = None;
        self.state.tombstones = TombstoneMap::default();
        self.replica_review = None;
        self.state.last_blocked_finding = None;
        self.state.pending_conflict = None;
        self.state.sync_state = SyncState::Idle;

        self.forget_locked()?;
        let mut prepared = false;
        let mut history_changed = false;
        let result = vault.clear_local_collections(|| {
            if history.is_some() {
                key_rotation::atomic_file(&history_path, b"[]")?;
                history_changed = true;
            }
            self.persist_state_locked()?;
            prepared = true;
            Ok(())
        });
        if let Err(error) = result {
            self.state = state;
            self.encrypted_base = base;
            self.encrypted_base_snapshots = base_snapshots;
            self.encrypted_replica_store = replica;
            self.remote_anchors = anchors;
            self.awaiting_download = prior;
            if history_changed {
                if let Some(bytes) = history {
                    key_rotation::atomic_file(&history_path, &bytes)?;
                }
            }
            if prepared {
                self.persist_state_locked()?;
            }
            return Err(error);
        }
        self.history.clear();
        self.review_snapshot = None;
        self.schedule = Default::default();
        self.bump_security_generation();
        Ok(())
    }

    pub(crate) fn finish_download(&mut self) -> Result<(), DomainError> {
        if let Some(mode) = self.awaiting_download.take() {
            if let Err(error) = self.persist_state() {
                self.awaiting_download = Some(mode);
                return Err(error);
            }
        }
        Ok(())
    }
}

pub(super) fn restore_collections(local: &SyncPayload, remote: &SyncPayload) -> SyncPayload {
    let mut result = merge_sync_payloads(
        None,
        local,
        remote,
        MergeSyncPayloadsOptions {
            preserve_deletions: false,
        },
    )
    .payload;
    netcatty_domain::importers::managed_sources::retain_local_managed_sources(local, &mut result);
    result
}
