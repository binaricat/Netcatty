//! Import an Electron v1 journal once, as inert display rows. Native transfers
//! must never acquire an external checkpoint, session, or replayable endpoint.
use super::*;
use crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX;

impl TransferHistory {
    #[cfg(target_os = "macos")]
    pub(super) fn import_desktop(&self) -> Result<(), TransportError> {
        let Some(root) = self.0.parent() else {
            return Ok(());
        };
        if self.0.try_exists()? {
            return Ok(());
        }
        if let Some(raw) = netcatty_domain::FileVaultStore::desktop_sftp_transfer_center(root)
            .map_err(|e| TransportError::Io(e.to_string()))?
        {
            self.import_snapshot(&raw)?;
        }
        Ok(())
    }

    pub(in crate::runtime::sftp_runtime) fn import_snapshot(&self, raw: &str) -> Result<(), TransportError> {
        if self.0.try_exists()? { return Ok(()); }
        let parsed = deserialize_sftp_transfer_center(Some(raw), true, None);
        if parsed.tasks.is_empty() {
            return Ok(());
        }
        let mut ids = HashMap::new();
        let mut rows = Vec::new();
        for mut task in crate::chrome::sftp::transfer_center::prune_sftp_transfer_view(&parsed.tasks, now()) {
            if ids.contains_key(&task.id) {
                continue;
            }
            let id = format!("{IMPORTED_TRANSFER_PREFIX}{}", uuid::Uuid::new_v4());
            ids.insert(std::mem::replace(&mut task.id, id.clone()), id);
            task.retryable = Some(false);
            task.resumable = Some(false);
            task.source_connection_id.clear();
            task.target_connection_id.clear();
            task.target_host_id = None;
            task.target_connection_key = None;
            task.source_host_id = None;
            task.source_last_modified = None;
            task.control_kind = None;
            task.checkpoint_bytes = None;
            task.directory_checkpoint = None;
            task.directory_entry_identity = None;
            task.directory_entry_index = None;
            task.save_as_receipt = None;
            task.owner_id = None;
            task.conflict = None;
            task.preflight_stat_skipped = None;
            task.lifecycle_epoch = None;
            task.packed_target_paths = None;
            task.phase = None;
            task.reconnect_required = Some(false);
            task.speed = 0;
            rows.push(task);
        }
        for row in &mut rows {
            row.parent_task_id = row
                .parent_task_id
                .as_ref()
                .and_then(|parent| ids.get(parent))
                .filter(|id| **id != row.id)
                .cloned();
        }
        // Use the writer's lock and check again. An empty native journal is a
        // deliberate clear, and another window may already have initialized it.
        if let Some(root) = self.0.parent() {
            std::fs::create_dir_all(root)?;
        }
        let lock = open_lock(&self.0.with_extension("lock"))?;
        lock.try_lock().map_err(|e| TransportError::Io(e.to_string()))?;
        if !self.0.try_exists()? {
            crate::runtime::settings_runtime::write_atomic(
                &self.0,
                serialize_sftp_transfer_center(&rows).as_bytes(),
            )
            .map_err(|e| TransportError::Io(e.to_string()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::sftp::global_center::Command;
    use serde_json::json;

    #[test]
    fn imported_history_is_display_only_and_clear_does_not_reimport() {
        let root = tempfile::tempdir().unwrap();
        let journal = TransferHistory::new(root.path());
        let row = |id: &str, status: &str| {
            json!({
                "id":id,"fileName":id,"sourcePath":"/source","targetPath":"/destination","status":status,
                "direction":"download","startTime":now(),"speed":17,"totalBytes":100,"transferredBytes":32,
                "retryable":true,"resumable":true,"checkpointBytes":32,
                "sourceConnectionId":"host:forbidden","targetConnectionKey":"key-forbidden",
                "ownerId":"owner-forbidden","saveAsReceipt":"ab".repeat(32),"targetIsLocal":true,
                "password":"secret-forbidden","stagedTargetPath":"stage-forbidden"
            })
        };
        let mut packed = row("packed", "queued");
        packed["controlKind"] = "packed-download".into();
        let mut folder = row("folder", "paused");
        folder["isDirectory"] = true.into();
        let mut child = row("child", "completed");
        child["parentTaskId"] = "folder".into();
        let mut expired = row("expired", "completed");
        expired["startTime"] = 1.into();
        let raw=json!({"version":1,"tasks":[folder,child,packed,row("live","transferring"),row("failed","failed"),row("done","completed"),row("done","completed"),expired,{}]}).to_string();
        journal
            .import_snapshot(r#"{"version":2,"tasks":[]}"#)
            .unwrap();
        assert!(!journal.0.exists());
        journal.import_snapshot(&raw).unwrap();
        let stored = std::fs::read_to_string(&journal.0).unwrap();
        assert!(!stored.contains("forbidden"));
        assert!(!stored.contains("checkpointBytes"));
        assert!(!stored.contains("saveAsReceipt"));
        let rows = journal.items().unwrap();
        assert_eq!(rows.len(), 6);
        let find = |name: &str| rows.iter().find(|row| row.file_name == name).unwrap();
        assert_eq!(find("folder").status, SftpTransferStatus::Interrupted);
        assert_eq!(
            find("child").details.parent_id.as_deref(),
            Some(find("folder").id.as_str())
        );
        assert_eq!(find("live").status, SftpTransferStatus::Interrupted);
        let mut view = crate::chrome::sftp::state::SftpWorkspaceState::unmounted(false);
        view.transfers = rows.clone();
        assert_eq!(view.active_transfers_count(), 0);
        let mut native = find("live").clone();
        native.id = "native-interrupted".into();
        view.transfers.push(native);
        assert_eq!(view.active_transfers_count(), 1);
        assert_eq!(find("packed").status, SftpTransferStatus::Cancelled);
        assert_eq!(find("failed").status, SftpTransferStatus::Failed);
        assert_eq!(find("done").status, SftpTransferStatus::Completed);
        for item in &rows {
            assert!(item.can_dismiss() && !item.can_retry());
            assert_eq!(item.speed_bytes_per_sec, 0);
            assert!(!item.details.reconnect_required);
            assert!(item.details.target_connection_id.is_none());
            assert!(journal.recoverable(&item.id).unwrap().is_none());
            for cmd in [
                Command::Pause,
                Command::Resume,
                Command::Retry,
                Command::Cancel,
                Command::CancelAll,
                Command::Prioritize,
            ] {
                assert!(cmd.action(item, false).is_none());
            }
        }
        journal
            .clear(&rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>(), &Default::default())
            .unwrap();
        journal.import_snapshot(&raw).unwrap();
        assert!(journal.items().unwrap().is_empty());
    }
}
