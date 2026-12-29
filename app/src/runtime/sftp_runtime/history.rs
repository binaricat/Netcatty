mod clipboard;
mod desktop;
mod retire;

fn lock_name(id: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(id.as_bytes()))
}

use super::*;
use crate::chrome::sftp::transfer_center::{
    SFTP_TRANSFER_CENTER_VERSION, TransferTaskStatus as Status,
};

#[derive(Clone)]
pub(super) struct TransferHistory(PathBuf);

fn open_lock(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

pub(super) struct TaskGuard {
    file: Option<std::fs::File>,
    path: PathBuf,
    registry: std::fs::File,
}
impl Drop for TaskGuard {
    fn drop(&mut self) {
        // No other process may open this path between unlocking and unlinking it.
        if self.registry.lock().is_ok() {
            self.file.take();
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl TransferHistory {
    pub fn new(profile: &Path) -> Self {
        Self(profile.join("sftp-transfer-center.json"))
    }

    fn load(&self, restore: bool) -> Result<Vec<PersistedTransferTask>, TransportError> {
        Ok(self.read_journal(restore)?.0)
    }

    fn read_journal(&self, restore: bool) -> Result<(Vec<PersistedTransferTask>, Option<serde_json::Value>), TransportError> {
        use netcatty_domain::FileVaultStore;
        let root = self.0.parent().unwrap();
        let shared = FileVaultStore::desktop_profile_attached(root);
        let raw = if shared {
            FileVaultStore::desktop_sftp_transfer_center(root)
                .map_err(|e| TransportError::Io(e.to_string()))?
                .unwrap_or_else(|| serialize_sftp_transfer_center(&[]))
        } else {
            match std::fs::read_to_string(&self.0) {
                Ok(raw) => raw,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), None)),
                Err(e) => return Err(e.into()),
            }
        };
        let header: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| TransportError::Io(e.to_string()))?;
        if header.get("version").and_then(|v| v.as_f64())
            != Some(f64::from(SFTP_TRANSFER_CENTER_VERSION))
            || !header["tasks"].is_array()
        {
            return Err(TransportError::Io(
                "Unrecognized file-transfer history".into(),
            ));
        }
        let mut tasks = deserialize_sftp_transfer_center(Some(&raw), restore, None).tasks;
        if shared {
            let cold = FileVaultStore::desktop_cold_transfers(root, tasks.iter().map(|t| t.id.as_str()))
                .map_err(|e| TransportError::Io(e.to_string()))?;
            desktop::display_only(&mut tasks, &cold);
        }
        Ok((tasks, shared.then_some(header)))
    }

    fn update(
        &self,
        edit: impl FnOnce(&mut Vec<PersistedTransferTask>),
    ) -> Result<(), TransportError> {
        self.update_checked(|tasks| {
            edit(tasks);
            Ok(())
        })
    }

    fn update_checked(
        &self,
        edit: impl FnOnce(&mut Vec<PersistedTransferTask>) -> Result<(), TransportError>,
    ) -> Result<(), TransportError> {
        if let Some(parent) = self.0.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.0.with_extension("lock"))?;
        lock.lock()?;
        let (mut tasks, shared) = self.read_journal(false)?;
        let images = clipboard::tracked(&tasks);
        edit(&mut tasks)?;
        use crate::chrome::sftp::transfer_center::{compact_idle_sftp_directories, retain_sftp_transfer_journal};
        let mut tasks = retain_sftp_transfer_journal(&tasks, now());
        // A different window may still be publishing by child ID. Keep its
        // journal intact and hold idle group leases through the atomic write.
        let mut guards = Vec::new();
        let mut idle = std::collections::HashSet::new();
        for parent in tasks.iter().filter(|t| t.is_directory && t.parent_task_id.is_none()
            && !t.status.is_terminal() && t.progress_mode.as_deref() == Some("files")
            && t.control_kind.is_none() && t.target_connection_key.is_some()
            && t.directory_checkpoint.is_none() && t.total_bytes > 0)
        {
            if let Some(guard) = self.try_acquire_task(&parent.id)? {
                idle.insert(parent.id.clone());
                guards.push(guard);
            }
        }
        if !idle.is_empty() {
            compact_idle_sftp_directories(&mut tasks, &idle);
        }
        if let Some(original) = shared {
            netcatty_domain::FileVaultStore::save_desktop_sftp_transfer_center(
                self.0.parent().unwrap(), desktop::encode(original, &tasks),
            )
        } else {
            crate::runtime::settings_runtime::write_atomic(
                &self.0,
                serialize_sftp_transfer_center(&tasks).as_bytes(),
            )
        }
        .map_err(|e| TransportError::Io(e.to_string()))?;
        self.release_images(images, &tasks);
        Ok(())
    }

    pub fn acquire_task(&self, id: &str) -> Result<TaskGuard, TransportError> {
        self.try_acquire_task(id)?.ok_or_else(|| TransportError::Io("Transfer is busy".into()))
    }

    fn lock_registry(&self) -> Result<(PathBuf, std::fs::File), TransportError> {
        let dir = self.0.with_file_name("sftp-transfer-locks");
        std::fs::create_dir_all(&dir)?;
        let registry = open_lock(&dir.join("registry"))?;
        registry.lock()?;
        Ok((dir, registry))
    }

    pub fn try_acquire_task(&self, id: &str) -> Result<Option<TaskGuard>, TransportError> {
        let (dir, registry) = self.lock_registry()?;
        let path = dir.join(lock_name(id));
        let file = open_lock(&path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        registry.unlock()?;
        Ok(Some(TaskGuard {
            file: Some(file),
            path,
            registry,
        }))
    }

    /// Other windows may have reserved a destination without creating its file.
    /// A stale Queued record left by an interrupted process has no live owner.
    pub(super) fn live_peer_destinations(
        &self,
        own: &[PersistedTransferTask],
    ) -> Result<Vec<PersistedTransferTask>, TransportError> {
        let mut peers = Vec::new();
        for mut row in self.load(false)? {
            if !row.status.is_path_conflict_active()
                || row.id.starts_with(crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX)
                || own.iter().any(|task| task.id == row.id)
                || self.try_acquire_task(&row.id)?.is_some()
            {
                continue;
            }
            // The stored fingerprint combines both endpoints, but these checks
            // should compare only the destination, like admission::active_tasks.
            row.target_connection_key = Some(super::admission::destination_key(&row.target_connection_id).into());
            peers.push(row);
        }
        Ok(peers)
    }

    pub fn snapshot(&self, id: &str) -> Result<Option<PersistedTransferTask>, TransportError> {
        Ok(self.load(false)?.into_iter().find(|task| task.id == id))
    }

    #[cfg(test)]
    pub fn finished(&self, id: &str) -> Result<Option<PersistedTransferTask>, TransportError> {
        Ok(self.load(false)?.into_iter().find(|task| task.id == id &&
            matches!(task.status, Status::Completed | Status::Cancelled)))
    }

    pub fn recoverable(&self, id: &str) -> Result<Option<PersistedTransferTask>, TransportError> {
        if id.starts_with(crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX) {
            return Ok(None);
        }
        Ok(self
            .load(true)?
            .into_iter()
            .find(|t| t.id == id && !matches!(t.status, Status::Completed | Status::Cancelled)))
    }

    pub fn resume_attention(
        &self,
        expected: &PersistedTransferTask,
        error: String,
        reset_checkpoint: bool,
    ) -> Result<PersistedTransferTask, TransportError> {
        use crate::chrome::sftp::transfer_center::sanitize_sftp_transfer_task;
        let _guard = self.acquire_task(&expected.id)?;
        let mut refreshed = None;
        self.update(|tasks| {
            let Some(row) = tasks.iter_mut().find(|t| t.id == expected.id) else { return };
            // A different window may have advanced or cancelled the task during reconnect.
            let current = sanitize_sftp_transfer_task(row.clone(), true, None);
            if current.as_ref() != Some(expected) {
                refreshed = current;
                return;
            }
            row.status = Status::Attention;
            row.error = Some(error);
            row.reconnect_required = Some(!reset_checkpoint);
            if reset_checkpoint {
                row.checkpoint_bytes = Some(0);
                row.transferred_bytes = 0;
                row.retryable = Some(true);
            }
            row.speed = 0;
            row.phase = None;
            row.updated_at = Some(now());
            refreshed = Some(row.clone());
        })?;
        refreshed.ok_or(TransportError::Cancelled)
    }

    pub fn invalidate_download_child(
        &self,
        expected: &PersistedTransferTask,
        message: &str,
    ) -> Result<Option<PersistedTransferTask>, TransportError> {
        let mut changed = None;
        self.update(|tasks| {
            if tasks.iter().any(|t| expected.parent_task_id.as_ref() == Some(&t.id)
                && t.status == Status::Cancelled) {
                return;
            }
            let Some(row) = tasks.iter_mut().find(|t| **t == *expected) else { return };
            if row.status == Status::Cancelled {
                return;
            }
            row.status = Status::Failed;
            row.error = Some(message.into());
            row.speed = 0;
            row.phase = None;
            row.end_time = Some(now());
            row.updated_at = row.end_time;
            changed = Some(row.clone());
        })?;
        Ok(changed)
    }

    pub fn folder_snapshot(&self, id: &str) -> Result<(Option<PersistedTransferTask>, Vec<PersistedTransferTask>), TransportError> {
        let mut tasks = self.load(false)?;
        let parent = tasks.iter().find(|t| t.id == id).cloned();
        tasks.retain(|task| task.parent_task_id.as_deref() == Some(id));
        Ok((parent, tasks))
    }

    pub fn rebuild_directory(
        &self,
        parent: &PersistedTransferTask,
        retained: &HashMap<(String, String), PersistedTransferTask>,
        children: &[PersistedTransferTask],
    ) -> Result<(), TransportError> {
        let mut saved = false;
        self.update(|tasks| {
            // A scan can span many round trips. Do not commit against a changed
            // snapshot or reuse an ID belonging to an unrelated transfer.
            let mut seen = 0;
            let ids: std::collections::HashSet<_> = children.iter().map(|t| t.id.as_str()).collect();
            for task in tasks.iter() {
                if ids.contains(task.id.as_str()) {
                    return;
                }
                if task.parent_task_id.as_ref() == Some(&parent.id) {
                    let paths = (task.source_path.clone(), task.target_path.clone());
                    if retained.get(&paths) != Some(task) {
                        return;
                    }
                    seen += 1;
                }
            }
            if seen != retained.len() {
                return;
            }
            let Some(current) = tasks.iter_mut().find(|t| **t == *parent) else {return;};
            current.directory_checkpoint = None;
            tasks.extend_from_slice(children);
            saved = true;
        })?;
        if saved { Ok(()) } else { Err(TransportError::Cancelled) }
    }

    pub fn cancel_interrupted(&self, id: &str) -> Result<bool, TransportError> {
        let _guard = self.acquire_task(id)?;
        let changed = self.mark_cancelled(id)?;
        if changed && id.starts_with("saveas-v2-") {
            if let Some(task) = self.snapshot(id)? {
                super::overwrite::discard_interrupted(id, &task.target_path);
            }
        }
        Ok(changed)
    }

    pub fn mark_cancelled(&self, id: &str) -> Result<bool, TransportError> {
        let mut changed = false;
        self.update(|tasks| {
            if !tasks.iter().any(|t| t.id == id && !t.status.is_terminal()) {
                return;
            }
            for t in tasks.iter_mut().filter(|t| {
                (t.id == id || t.parent_task_id.as_deref() == Some(id)) && !t.status.is_terminal()
            }) {
                t.status = Status::Cancelled;
                t.error = None;
                t.end_time = Some(now());
                t.speed = 0;
                t.phase = None;
                t.reconnect_required = Some(false);
                changed = true;
            }
        })?;
        Ok(changed)
    }

    pub fn save(&self, mut record: PersistedTransferTask, pause: Option<TransferController>) -> Result<(), TransportError> {
        self.update(|tasks| {
            // A resume can overtake the file lock. Keep the confirmed offset,
            // but don't restore a pause that is no longer requested.
            if pause.is_some_and(|control| !control.is_paused()) {
                record.status = Status::Transferring;
            }
            // A cancellation is durable as soon as the user accepts it. An earlier
            // progress notification can still be waiting for this file's lock.
            if record.status != Status::Cancelled
                && tasks.iter().any(|t| {
                    t.status == Status::Cancelled
                        && (t.id == record.id || record.parent_task_id.as_ref() == Some(&t.id))
                })
            {
                if tasks.iter().any(|t| t.id == record.id) {
                    return;
                }
                record.status = Status::Cancelled;
                record.speed = 0;
                record.end_time = Some(now());
                record.phase = None;
            }
            if let Some(index) = tasks.iter().position(|t| t.id == record.id) {
                let previous=&tasks[index];
                if matches!(previous.status, Status::Completed | Status::Cancelled)
                    && record.status == previous.status && record.warning.is_none() {
                    record.warning=previous.warning.clone();
                }
                record.dismissed_child = previous.dismissed_child
                    && previous.status == record.status && previous.warning == record.warning
                    && previous.error == record.error && previous.parent_task_id == record.parent_task_id;
                record.start_time = previous.start_time;
                tasks[index] = record;
            } else {
                tasks.push(record);
            }
        })
    }

    pub(super) fn reconcile_locked(&self, task: &mut PersistedTransferTask) -> Result<(), TransportError> {
        if super::overwrite::reconcile(task) {
            self.save(task.clone(), None)?;
        }
        Ok(())
    }

    pub fn items(&self) -> Result<Vec<SftpTransferItem>, TransportError> {
        use crate::chrome::sftp::transfer_center::sanitize_sftp_transfer_task;
        let mut saved = self.load(false)?;
        for task in saved.iter_mut().filter(|task|task.save_as_receipt.is_some()) {
            let Some(_guard) = self.try_acquire_task(&task.id)? else { continue; };
            if let Some(mut latest) = self.snapshot(&task.id)? {
                self.reconcile_locked(&mut latest)?;
                *task = latest;
            }
        }
        // A durable pause confirms the checkpoint, not a live connection.
        // Cold views and retries must agree on interrupted folder and child rows.
        let restored: Vec<_> = saved.into_iter()
            .filter_map(|task| sanitize_sftp_transfer_task(task, true, None))
            .collect();
        let mut tasks = crate::chrome::sftp::transfer_center::prune_sftp_transfer_view(&restored, now());
        let mut counts = HashMap::<String, (u64, u64)>::new();
        for task in &tasks {
            if task.status == Status::Cancelled {
                continue;
            }
            if let Some(parent) = &task.parent_task_id {
                let (done, found) = counts.entry(parent.clone()).or_default();
                *found += 1;
                *done += u64::from(task.status == Status::Completed);
            }
        }
        for task in &mut tasks {
            if task.status == Status::Interrupted && task.is_directory
                && task.progress_mode.as_deref() == Some("files")
            {
                if let Some(&(done, found)) = counts.get(&task.id) {
                    let folded = task.directory_checkpoint.as_ref().map_or(0, |cp| cp.completed as u64);
                    task.transferred_bytes = task.transferred_bytes.max(folded + done);
                    task.total_bytes = task.total_bytes.max(folded + found);
                }
            }
        }
        tasks.sort_by_key(|t| {
            (
                std::cmp::Reverse(t.priority.unwrap_or_default()),
                std::cmp::Reverse(t.start_time),
            )
        });
        Ok(tasks.into_iter().map(item_from_task).collect())
    }
}

pub(super) fn item_from_task(t: PersistedTransferTask) -> SftpTransferItem {
    let imported = t.id.starts_with(crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX);
    SftpTransferItem {
        id: t.id,
        file_name: t.file_name,
        source_path: t.source_path,
        target_path: t.target_path,
        source_label: t.source_host_label.unwrap_or_default(),
        target_label: t.target_host_label.unwrap_or_default(),
        direction: SftpTransferDirection::restored(
            &t.direction,
            &t.source_connection_id,
            &t.target_connection_id,
        ),
        status: match t.status {
            Status::Pending | Status::Queued => SftpTransferStatus::Queued,
            Status::Transferring | Status::Pausing => SftpTransferStatus::Active,
            Status::Interrupted => SftpTransferStatus::Interrupted,
            Status::Attention => SftpTransferStatus::Attention,
            Status::Paused => SftpTransferStatus::Paused,
            Status::Cancelled => SftpTransferStatus::Cancelled,
            Status::Completed => SftpTransferStatus::Completed,
            Status::Failed => SftpTransferStatus::Failed,
        },
        total_bytes: t.total_bytes,
        transferred_bytes: t.transferred_bytes,
        speed_bytes_per_sec: 0,
        details: crate::chrome::sftp::state::TransferDetails {
            known_empty: t.total_bytes == 0 && t.source_last_modified.is_some_and(|time| time != 0),
            confirm_pause: false,
            pause_failure: None,
            unpublished:t.resumable==Some(false),
            control_kind: t.control_kind,
            packed_target_paths: t.packed_target_paths,
            dismiss_packed: false,
            dismissed_child: t.dismissed_child,
            retryable: t.retryable,
            checkpoint_bytes: t.checkpoint_bytes,
            source_host_id: t.source_host_id.or_else(|| transfer_host_id(&t.source_connection_id)),
            target_host_id: t
                .target_host_id
                .or_else(|| transfer_host_id(&t.target_connection_id)),
            target_connection_id: (!imported).then_some(t.target_connection_id),
            target_connection_key: t.target_connection_key,
            owner_id: t.owner_id,
            peer_window: None,
            prompt: None,
            priority: t.priority.unwrap_or(0),
            parent_id: t.parent_task_id,
            is_directory: t.is_directory,
            start_time: t.start_time,
            warning: t.warning,
            background: t.background == Some(true),
            phase: t.phase,
            progress_mode: t.progress_mode,
            restored: true,
            reconnect_required: !imported && t.reconnect_required == Some(true),
        },
        error: t.error,
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn record(
    handle: &ActiveTransferHandle,
    progress: &TransferProgress,
) -> PersistedTransferTask {
    let time = now();
    let status = match progress.state {
        TransferState::Queued => Status::Queued,
        TransferState::Running => Status::Transferring,
        TransferState::Paused => Status::Paused,
        TransferState::Completed => Status::Completed,
        TransferState::Cancelled => Status::Cancelled,
        TransferState::Failed => Status::Failed,
    };
    PersistedTransferTask {
        id: progress.transfer_id.clone(),
        file_name: file_name(&handle.dest_path).unwrap_or_default().to_owned(),
        source_path: handle.source_path.clone(),
        target_path: handle.dest_path.clone(),
        source_connection_id: super::retry::durable_endpoint(&handle.source_fs_key).into(),
        target_connection_id: super::retry::durable_endpoint(&handle.dest_fs_key).into(),
        target_is_local: Some(handle.dest_fs_key == LOCAL_FS_KEY),
        direction: SftpTransferDirection::from(handle.direction)
            .stored()
            .into(),
        status,
        source_host_label: Some(handle.source_label.clone()),
        target_host_label: Some(handle.target_label.clone()),
        error: progress.error.clone(),
        transferred_bytes: progress.bytes_transferred,
        total_bytes: progress.total_bytes.unwrap_or(0),
        speed: 0,
        start_time: handle.details.start_time,
        end_time: status.is_terminal().then_some(time),
        updated_at: Some(time),
        checkpoint_bytes: progress.checkpoint.as_ref().map(|c| c.offset),
        source_last_modified: progress
            .checkpoint
            .as_ref()
            .and_then(|c| c.modified_ms)
            .and_then(|v| v.try_into().ok()),
        directory_checkpoint: None,
        directory_entry_index: None,
        directory_entry_identity: None,
        packed_target_paths: handle.details.packed_target_paths.clone(),
        target_host_id: handle.details.target_host_id.clone(),
        target_connection_key: Some(handle.endpoint_fingerprint.clone()),
        warning: handle.details.warning.clone(),
        background: handle.details.background.then_some(true),
        progress_mode: handle.details.progress_mode.clone(),
        is_directory: handle.details.is_directory,
        parent_task_id: handle.details.parent_id.clone(),
        preflight_stat_skipped: None,
        retryable: handle.details.persisted_retryable(),
        owner_id: None,
        source_host_id: handle.details.source_host_id.clone(),
        phase: if status == Status::Paused && handle.direction == TransferDirection::Download && handle.details.is_directory {
            None
        } else {
            handle.details.phase.clone()
        },
        control_kind: handle.details.control_kind,
        resumable: handle.details.persisted_resumable(),
        priority: None,
        conflict: None,
        reconnect_required: None,
        lifecycle_epoch: None,
        dismissed_child: false,
        save_as_receipt: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconnect_paused_folder_displays_completed_children_newer_than_parent_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let history = TransferHistory::new(root.path());
        let record = |id: &str, status: &str| serde_json::json!({
            "id": id, "fileName": id, "sourcePath": format!("/src/{id}"),
            "targetPath": format!("/dst/{id}"), "startTime": now(),
            "sourceConnectionId": "local", "targetConnectionId": "host:test",
            "direction": "upload", "status": status
        });
        let mut parent = record("folder", "transferring");
        parent["isDirectory"] = true.into();
        parent["progressMode"] = "files".into();
        parent["totalBytes"] = 3.into();
        let mut done = record("done", "completed");
        let mut partial = record("partial", "paused");
        let mut skipped = record("skipped", "cancelled");
        let mut skipped_again = record("skipped-again", "cancelled");
        for task in [&mut done, &mut partial, &mut skipped, &mut skipped_again] {
            task["parentTaskId"] = "folder".into();
        }
        let snapshot = serde_json::json!({"version":1,"tasks":[parent,done,partial,skipped,skipped_again]}).to_string();
        std::fs::write(&history.0, &snapshot).unwrap();
        let rows = history.items().unwrap();
        let row = rows.iter().find(|r| r.id == "folder").unwrap();
        assert_eq!(row.status, SftpTransferStatus::Interrupted);
        assert_eq!((row.transferred_bytes, row.total_bytes), (1, 3));
        assert_eq!(std::fs::read_to_string(&history.0).unwrap(), snapshot);
    }

    #[test]
    fn queue_visible_clear_survives_restart_and_keeps_directory_retry_entries() {
        let root = tempfile::tempdir().unwrap();
        let history = TransferHistory::new(root.path());
        let record = |id: &str, status: &str| serde_json::json!({
            "id": id, "fileName": id, "sourcePath": format!("/src/{id}"),
            "targetPath": format!("/dst/{id}"), "startTime": now(),
            "sourceConnectionId": "local", "targetConnectionId": "host:test",
            "direction": "upload", "status": status
        });
        let mut parent = record("folder", "failed");
        parent["isDirectory"] = true.into();
        let mut done = record("done", "completed");
        done["transferredBytes"] = 12.into();
        done["totalBytes"] = 12.into();
        let mut skipped = record("skipped", "cancelled");
        let mut failed = record("failed", "failed");
        for task in [&mut done, &mut skipped, &mut failed] {
            task["parentTaskId"] = "folder".into();
        }
        let top = record("top", "completed");
        let snapshot = serde_json::json!({"version":1,"tasks":[parent,done,skipped,failed,top]}).to_string();
        std::fs::write(&history.0, &snapshot).unwrap();
        let dismissed = ["done".to_owned(), "skipped".to_owned()].into_iter().collect();
        let lock = history.acquire_task("folder").unwrap();
        assert!(history.clear(&["top".into()], &dismissed).is_err());
        assert_eq!(std::fs::read_to_string(&history.0).unwrap(), snapshot);
        drop(lock);
        history.clear(&["top".into()], &dismissed).unwrap();
        let reopened = TransferHistory::new(root.path());
        let items = reopened.items().unwrap();
        assert_eq!(items.len(), 4);
        for item in items {
            assert_eq!(item.details.dismissed_child, dismissed.contains(&item.id));
        }
        let (_, children) = reopened.folder_snapshot("folder").unwrap();
        assert_eq!(children.len(), 3);
        let mut done = children.into_iter().find(|task| task.id == "done").unwrap();
        assert_eq!(done.transferred_bytes, 12);
        assert_eq!(done.status, Status::Completed);
        done.warning = Some("new cleanup warning".into());
        reopened.save(done, None).unwrap();
        let row = reopened.items().unwrap().into_iter().find(|t| t.id == "done").unwrap();
        assert!(!row.details.dismissed_child);
    }

    #[test]
    fn each_transfer_has_only_one_writer_and_releases_its_lock_file() {
        let profile = tempfile::tempdir().unwrap();
        let first = TransferHistory::new(profile.path());
        let another = TransferHistory::new(profile.path());
        let active = first.acquire_task("copy").unwrap();
        assert!(another.acquire_task("copy").is_err());
        let independent = another.acquire_task("other").unwrap();
        drop(active);
        let retried = another.acquire_task("copy").unwrap();
        assert!(first.acquire_task("copy").is_err());
        drop(retried);
        drop(independent);
        let files = std::fs::read_dir(profile.path().join("sftp-transfer-locks"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(files, [std::ffi::OsString::from("registry")]);
    }
}
