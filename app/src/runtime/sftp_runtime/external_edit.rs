use super::*;

/// Private file handle lives through queueing, streaming and the final ownership check.
/// A replaced directory entry must neither be opened nor removed during cleanup.
pub(super) struct EditorDownload {
    pub(super) source: Arc<dyn SftpSession>,
    pub(super) file: Arc<std::fs::File>,
    path: PathBuf,
    registered: bool,
}

impl EditorDownload {
    pub(super) fn verify(&self) -> Result<(), TransportError> {
        overwrite::verify_local_stage(&self.file, &self.path)
    }
}

impl Drop for EditorDownload {
    fn drop(&mut self) {
        if !self.registered && self.verify().is_ok() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl LiveSftpController {
    #[cfg(test)]
    pub async fn prepare_external_edit(
        &self,
        fs_key: &str,
        remote_path: &str,
        temp_dir: &Path,
    ) -> Result<PathBuf, TransportError> {
        self.prepare_external_edit_from(fs_key, self.session(fs_key)?, remote_path, temp_dir).await.map(|(path, _)| path)
    }

    pub(crate) async fn prepare_external_edit_from(
        &self,
        fs_key: &str,
        source: Arc<dyn SftpSession>,
        remote_path: &str,
        temp_dir: &Path,
    ) -> Result<(PathBuf, Arc<std::fs::File>), TransportError> {
        tokio::fs::create_dir_all(temp_dir).await?;
        netcatty_transport::local_pty::assert_safe_temp_dir(temp_dir, None)?;
        let file_name = external_edit_file_name(remote_path);
        let id = uuid::Uuid::new_v4();
        let local_temp = temp_dir.join(format!("{id}-{file_name}"));
        let mut opts = std::fs::File::options();
        opts.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut stage = EditorDownload {
            file: Arc::new(opts.open(&local_temp)?),
            source: source.clone(),
            path: local_temp.clone(),
            registered: false,
        };
        let transfer_id = format!("download-temp-{id}");
        self.run_file_transfer(
            transfer_id.clone(), fs_key, LOCAL_FS_KEY, remote_path,
            local_temp.to_str().ok_or_else(|| TransportError::Io("Invalid temp path".into()))?,
            fs_key, "Local", None, None, None, None, Some(&stage),
        ).await?;
        stage.verify()?;

        // A close or reconnect may finish while the file is downloading. Register its
        // owner while holding the session map, so subsequent teardown sees the binding.
        let sessions = self.sessions.read();
        let mut edits = self.external_watchers.write();
        if !sessions.get(fs_key).is_some_and(|current| Arc::ptr_eq(current, &source))
            || self.session_leases.is_soft_closed(fs_key)
            || self.window_closed.is_cancelled()
        {
            return Err(TransportError::Io("External edit source has closed".into()));
        }
        edits.insert(
            local_temp.clone(),
            ExternalEditBinding {
                transfer_id,
                fs_key: fs_key.to_string(),
                endpoint: self.endpoint_identity(fs_key),
                remote_path: remote_path.to_string(),
                source,
                watcher: None,
                sync_cancel: CancellationToken::new(),
            },
        );
        stage.registered = true;
        Ok((local_temp, stage.file.clone()))
    }

    pub fn watch_external_edit(
        &self,
        local_temp: &Path,
    ) -> Result<Option<async_channel::Receiver<PathBuf>>, TransportError> {
        let mut edits = self.external_watchers.write();
        let binding = edits.get_mut(local_temp)
            .ok_or_else(|| TransportError::Io("External edit has already closed".into()))?;
        if binding.watcher.is_some() {
            return Ok(None);
        }
        let watcher = ExternalEditWatcher::watch_file(local_temp)?;
        let changes = watcher.changes();
        binding.watcher = Some(watcher);
        Ok(Some(changes))
    }

    // The download is complete before the OS accepts the launch. Like Electron,
    // update that same row if the application could not actually start.
    pub(crate) async fn external_launch_failed(&self, path: &Path, opened: &std::fs::File, message: &str) {
        let Some(binding) = self.external_watchers.write().remove(path) else { return };
        binding.sync_cancel.cancel();
        let size = opened.metadata().map(|m| m.len()).unwrap_or_default();
        if overwrite::verify_local_stage(opened, path).is_ok() {
            let _ = std::fs::remove_file(path);
        }
        let Some(handle) = self.active_transfers.read().get(&binding.transfer_id).cloned() else { return };
        let failed = TransferProgress {
            transfer_id: binding.transfer_id,
            direction: TransferDirection::Download,
            state: TransferState::Failed,
            source_path: handle.source_path.clone(),
            dest_path: handle.dest_path.clone(),
            bytes_transferred: size,
            total_bytes: Some(size),
            bytes_per_sec: 0,
            error: Some(message.to_owned()),
            checkpoint: None,
        };
        self.record_transfer(&handle, &failed).await;
        self.notify_progress(&handle, &failed);
    }

    #[cfg(test)]
    pub async fn sync_external_edit(&self, local_temp: &Path) -> Result<Option<u64>, TransportError> {
        Ok(self.sync_external_edit_result(local_temp).await?.map(|(bytes, _)| bytes))
    }

    /// Stream a locally edited temp file back to its remote SFTP target without whole-file
    /// RAM buffering, honoring watcher cancellation (`fileWatcherBridge.cjs:282-344`, `11c3-059`).
    pub(crate) async fn sync_external_edit_result(
        &self,
        local_temp: &Path,
    ) -> Result<Option<(u64, Option<String>)>, TransportError> {
        let (session, fs_key, endpoint, remote_path, cancel) = {
            let edits = self.external_watchers.read();
            let Some(binding) = edits.get(local_temp) else {
                // A debounced change can arrive after this owner has closed.
                return Ok(None);
            };
            (
                binding.source.clone(),
                binding.fs_key.clone(),
                binding.endpoint.clone(),
                binding.remote_path.clone(),
                binding.sync_cancel.child_token(),
            )
        };
        // Internal watcher uploads share admission but don't publish global rows
        // or persisted checkpoints containing a local editor's private path.
        let id = format!("filewatch-{}", uuid::Uuid::new_v4());
        let pending = self.concurrency_gate.enqueue_transfer(&id, LOCAL_FS_KEY, &fs_key);
        let _slot = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(None),
            _ = self.window_closed.cancelled() => return Ok(None),
            slot = pending.acquire(&cancel) => slot?,
        };
        if !self.sessions.read().get(&fs_key).is_some_and(|active| Arc::ptr_eq(active, &session)) {
            return Ok(None);
        }
        let physical = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Ok(None),
            path = Self::physical_entry(session.as_ref(), &remote_path) => path?,
        };
        let destination_key = format!("overwrite:{endpoint}:{physical}");
        let leases = {
            let sessions = self.sessions.read();
            if !sessions.get(&fs_key).is_some_and(|current| Arc::ptr_eq(current, &session))
                || self.session_leases.is_soft_closed(&fs_key)
                || cancel.is_cancelled()
            {
                return Ok(None);
            }
            self.lease_registered_channels(&sessions, &id, LOCAL_FS_KEY, &fs_key)
        };
        let result = self
            .publish_external_edit(session.as_ref(), local_temp, &remote_path, destination_key, cancel.clone())
            .await
            .map(Some);
        self.release_transfer_leases(&id, &leases).await;
        if cancel.is_cancelled() || self.window_closed.is_cancelled() {
            return Ok(None);
        }
        result
    }

    // A new file could already occupy the deleted path. Never unlink it here.
    pub(crate) fn retire_missing_external_edit(&self, local_temp: &Path) {
        if let Some(binding) = self.external_watchers.write().remove(local_temp) {
            binding.sync_cancel.cancel();
        }
    }

    pub fn stop_external_edit(&self, local_temp: &Path) {
        if let Some(binding) = self.external_watchers.write().remove(local_temp) {
            binding.sync_cancel.cancel();
            let _ = std::fs::remove_file(local_temp);
        }
    }

    /// Apply a live `TransferProgress` update directly onto `SftpWorkspaceState::transfers`.
    pub fn apply_transfer_progress_to_workspace(
        workspace: &mut SftpWorkspaceState,
        progress: &TransferProgress,
        source_label: &str,
        target_label: &str,
        mut details: TransferDetails,
    ) {
        if let Some(failure) = details.pause_failure.take() {
            // A child's save may have failed. Only update the root's control
            // state, never copy the child's paths or byte counts to its parent.
            if let Some(row) = workspace.transfers.iter_mut().find(|row| {
                row.id == progress.transfer_id && row.status == SftpTransferStatus::Pausing
            }) {
                row.details.pause_failure = Some(failure);
            }
            return;
        }
        if details.dismiss_packed && details.packed_download() {
            workspace.transfers.retain(|row| row.id != progress.transfer_id);
            workspace.transfer_center.dismiss(&progress.transfer_id);
            workspace.user_paused.remove(&progress.transfer_id);
            return;
        }
        // Directory attempts can publish Running directly. Once a newer attempt
        // is visible, callbacks for the old one must not replace its row.
        if details.start_time != 0 && workspace.transfers.iter().any(|row| {
            row.id == progress.transfer_id && row.details.start_time > details.start_time
        }) {
            return;
        }
        let ui_dir = SftpTransferDirection::from(progress.direction);
        details.checkpoint_bytes = progress.checkpoint.as_ref().map(|checkpoint| checkpoint.offset);
        let ui_status = match progress.state {
            TransferState::Queued => SftpTransferStatus::Queued,
            TransferState::Running => SftpTransferStatus::Active,
            TransferState::Paused => SftpTransferStatus::Paused,
            TransferState::Completed => SftpTransferStatus::Completed,
            TransferState::Failed => SftpTransferStatus::Failed,
            TransferState::Cancelled => SftpTransferStatus::Cancelled,
        };
        // A control can settle before already queued progress reaches this window.
        // Compressed uploads and local copies have no writer pause receipts, but
        // must respect the same terminal states as individually checkpointed files.
        if ui_status != SftpTransferStatus::Cancelled && workspace.transfers.iter().any(|row| {
            (row.id == progress.transfer_id || Some(&row.id) == details.parent_id.as_ref())
                && row.status == SftpTransferStatus::Cancelled
        }) {
            return;
        }
        let file_name = file_name(&progress.dest_path).unwrap_or(&progress.dest_path).to_owned();

        let user_paused = workspace.user_paused.contains(&progress.transfer_id)
            || details.parent_id.as_ref().is_some_and(|id| workspace.user_paused.contains(id));
        // A delayed compressed upload or local copy tick can still say
        // Paused after Resume, even without a writer checkpoint receipt.
        if ui_status == SftpTransferStatus::Paused {
            if !user_paused { return; }
            if details.confirm_pause {
                for child in workspace.transfers.iter_mut().filter(|row| {
                    row.details.parent_id.as_ref() == Some(&progress.transfer_id)
                        && row.status == SftpTransferStatus::Pausing
                }) {
                    child.status = SftpTransferStatus::Paused;
                    workspace.transfer_center.pause(&child.id);
                }
            }
        }
        let ui_status = if user_paused && matches!(ui_status, SftpTransferStatus::Active | SftpTransferStatus::Queued) {
            if details.confirm_pause {
                let root = details.parent_id.as_ref().unwrap_or(&progress.transfer_id);
                if workspace.transfers.iter().any(|row| row.id == *root && row.status == SftpTransferStatus::Paused) {
                    return;
                }
                SftpTransferStatus::Pausing
            } else {
                SftpTransferStatus::Paused
            }
        } else {
            ui_status
        };
        let speed = if matches!(ui_status, SftpTransferStatus::Pausing | SftpTransferStatus::Paused) { 0 } else { progress.bytes_per_sec };
        if matches!(
            ui_status,
            SftpTransferStatus::Completed | SftpTransferStatus::Failed | SftpTransferStatus::Cancelled
        ) {
            workspace.user_paused.remove(&progress.transfer_id);
        }
        details.known_empty = progress.total_bytes == Some(0);
        if let Some(existing) = workspace
            .transfers
            .iter_mut()
            .find(|t| t.id == progress.transfer_id)
        {
            if progress.total_bytes.is_none() {
                details.known_empty = existing.details.known_empty;
            }
            if existing.status == SftpTransferStatus::Cancelled
                && existing.details.warning.as_deref().is_some_and(|warning| {
                    matches!(warning, crate::chrome::sftp::ARCHIVE_CLEANUP_WARNING | crate::chrome::sftp::EXTRACTION_WARNING)
                        || crate::chrome::sftp::cancelled_stage_warning(warning)
                })
            {
                return;
            }
            // Queued or a newer start time denotes a retry. A duplicate completion
            // may add a cleanup warning but cannot move the original finish time.
            let same_attempt = details.start_time <= existing.details.start_time;
            if same_attempt && existing.status == SftpTransferStatus::Completed
                && matches!(ui_status, SftpTransferStatus::Active | SftpTransferStatus::Paused | SftpTransferStatus::Completed)
            {
                if ui_status == SftpTransferStatus::Completed && details.warning.is_some()
                    && existing.details.warning != details.warning
                {
                    existing.details.dismissed_child = false;
                    existing.details.warning.clone_from(&details.warning);
                    workspace.transfer_center.update(&progress.transfer_id, |task| {
                        task.warning.clone_from(&details.warning);
                    });
                }
                return;
            }
            if same_attempt && existing.status == SftpTransferStatus::Failed
                && (matches!(ui_status, SftpTransferStatus::Active | SftpTransferStatus::Paused)
                    || (ui_status == SftpTransferStatus::Completed && details.warning.is_some())) {
                return;
            }
            existing.file_name.clone_from(&file_name);
            existing.target_path.clone_from(&progress.dest_path);
            existing.direction = ui_dir;
            if existing.source_label.is_empty() && existing.target_label.is_empty() {
                existing.source_label = source_label.to_owned();
                existing.target_label = target_label.to_owned();
            }
            if ui_status == SftpTransferStatus::Pausing {
                details.pause_failure.clone_from(&existing.details.pause_failure);
            }
            // Progress comes from a cloned worker handle. The queue owns
            // priority changes made after that handle was registered.
            if same_attempt {
                details.priority = details.priority.max(existing.details.priority);
            }
            // Duplicate terminal notifications should not bring back a dismissed row.
            // Show it again on a retry or a new error, warning or outcome.
            details.dismissed_child = existing.details.dismissed_child
                && existing.status == ui_status
                && existing.details.start_time == details.start_time
                && existing.details.warning == details.warning
                && existing.error == progress.error;
            existing.details = details.clone();
            existing.status = ui_status;
            existing.transferred_bytes = progress.bytes_transferred;
            if let Some(total) = progress.total_bytes {
                existing.total_bytes = total;
            }
            existing.speed_bytes_per_sec = speed;
            existing.error = progress.error.clone();
        } else {
            workspace.transfers.insert(
                0,
                SftpTransferItem {
                    id: progress.transfer_id.clone(),
                    file_name: file_name.clone(),
                    source_path: progress.source_path.clone(),
                    target_path: progress.dest_path.clone(),
                    source_label: source_label.to_string(),
                    target_label: target_label.to_string(),
                    direction: ui_dir,
                    status: ui_status,
                    total_bytes: progress.total_bytes.unwrap_or(0),
                    transferred_bytes: progress.bytes_transferred,
                    speed_bytes_per_sec: speed,
                    details: details.clone(),
                    error: progress.error.clone(),
                },
            );
        }

        // Keep multi-owner `SftpTransferCenter` (`domain/sftpTransferCenter.ts:352-399`) in sync
        let owner_id = details
            .owner_id
            .clone()
            .unwrap_or_else(|| "main-sftp-view".to_string());
        let task_status = ui_status.to_task_status();
        workspace.transfer_center.update(&progress.transfer_id, |task| {
            task.file_name.clone_from(&file_name);
            task.target_path.clone_from(&progress.dest_path);
        });
        if workspace.transfer_center.get_task(&progress.transfer_id).is_none() {
            workspace.transfer_center.add(
                &owner_id,
                vec![PersistedTransferTask {
                    id: progress.transfer_id.clone(),
                    file_name,
                    source_path: progress.source_path.clone(),
                    target_path: progress.dest_path.clone(),
                    directory_checkpoint: None,
                    directory_entry_index: None,
                    directory_entry_identity: None,
                    packed_target_paths: details.packed_target_paths.clone(),
                    source_connection_id: source_label.to_string(),
                    target_connection_id: details
                        .target_connection_id
                        .clone()
                        .unwrap_or_else(|| target_label.to_string()),
                    target_host_id: details.target_host_id.clone(),
                    target_connection_key: details.target_connection_key.clone(),
                    target_is_local: Some(matches!(ui_dir, SftpTransferDirection::LocalCopy | SftpTransferDirection::Download)),
                    direction: ui_dir.stored().into(),
                    status: task_status,
                    total_bytes: progress.total_bytes.unwrap_or(0),
                    transferred_bytes: progress.bytes_transferred,
                    speed,
                    error: progress.error.clone(),
                    warning: details.warning.clone(),
                    background: details.background.then_some(true),
                    progress_mode: details.progress_mode.clone(),
                    start_time: details.start_time,
                    end_time: None,
                    is_directory: details.is_directory,
                    parent_task_id: details.parent_id.clone(),
                    source_last_modified: None,
                    preflight_stat_skipped: None,
                    retryable: details.persisted_retryable(),
                    owner_id: Some(owner_id.clone()),
                    source_host_id: None,
                    source_host_label: Some(source_label.to_string()),
                    target_host_label: Some(target_label.to_string()),
                    phase: details.phase.clone(),
                    control_kind: details.control_kind,
                    resumable: Some(details.persisted_resumable().unwrap_or(true)),
                    checkpoint_bytes: progress.checkpoint.as_ref().map(|c| c.offset),
                    priority: (details.priority > 0).then_some(details.priority),
                    updated_at: Some(history::now()),
                    conflict: None,
                    reconnect_required: Some(details.reconnect_required),
                    lifecycle_epoch: None,
                    dismissed_child: details.dismissed_child,
                    save_as_receipt: None,
                }],
            );
        } else if ui_status == SftpTransferStatus::Completed {
            workspace
                .transfer_center
                .complete(&progress.transfer_id, history::now());
            workspace.transfer_center.update(&progress.transfer_id, |t| {
                t.transferred_bytes = progress.bytes_transferred;
                if let Some(total) = progress.total_bytes {
                    t.total_bytes = total;
                }
                t.warning = details.warning.clone();
                t.error = progress.error.clone();
            });
        } else {
            workspace.transfer_center.update(&progress.transfer_id, |t| {
                t.status = task_status;
                if ui_status == SftpTransferStatus::Queued || details.start_time > t.start_time {
                    t.end_time = None;
                    t.start_time = details.start_time;
                }
                t.transferred_bytes = progress.bytes_transferred;
                if let Some(total) = progress.total_bytes {
                    t.total_bytes = total;
                }
                t.speed = speed;
                t.error = progress.error.clone();
                t.warning = details.warning.clone();
                t.phase = details.phase.clone();
                t.checkpoint_bytes = progress.checkpoint.as_ref().map(|c| c.offset);
                t.updated_at = Some(history::now());
            });
        }
    }
}


pub fn map_ui_encoding(enc: SftpEncoding) -> SftpFilenameEncoding {
    enc.to_transport()
}

/// Convert a transport-layer `SftpEntry` into the UI `SftpFileEntry` row model.
pub fn convert_entry(entry: TransportSftpEntry) -> SftpFileEntry {
    let kind = match entry.kind {
        TransportEntryKind::Directory => SftpEntryKind::Directory,
        TransportEntryKind::File => SftpEntryKind::File,
        TransportEntryKind::Symlink => SftpEntryKind::Symlink,
    };
    let symlink_is_dir = entry.link_target == Some(TransportEntryKind::Directory);
    let modified_ts = entry.modified_ms.max(0) as u64;
    let modified_label = DateTime::from_timestamp_millis(modified_ts as i64)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "--".to_string());

    SftpFileEntry {
        hidden: entry.hidden,
        name: entry.name,
        kind,
        size: entry.size,
        modified_ts,
        modified_label,
        mode: (entry.mode & 0o7777) as u16,
        owner: entry.owner.unwrap_or_default(),
        group: entry.group.unwrap_or_else(|| "--".to_string()),
        symlink_target: if kind == SftpEntryKind::Symlink {
            Some(if symlink_is_dir {
                "dir".to_string()
            } else if entry.link_target.is_some() {
                "file".to_string()
            } else {
                "broken".to_string()
            })
        } else {
            None
        },
        symlink_is_dir,
    }
}

/// Format an `SftpFileEntry` summary string for status banners and quick panel rows.
pub fn format_entry_summary(entry: &SftpFileEntry) -> String {
    if entry.is_navigable_dir() {
        format!("{}/ ({})", entry.name, entry.permissions_symbolic())
    } else {
        format!(
            "{} ({}, {})",
            entry.name,
            format_byte_size(entry.size),
            entry.permissions_symbolic()
        )
    }
}

