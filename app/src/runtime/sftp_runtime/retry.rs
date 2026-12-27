use super::*;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferControlAction {
    Pause,
    Resume,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupersededControlOutcome {
    pub success: bool,
    pub superseded_by: Option<TransferControlAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileControlPlan {
    pub root_action: Option<TransferControlAction>,
    pub backend_actions: Vec<(String, TransferControlAction)>,
}

/// Pure reconciliation matching Electron `reconcileSupersededControls`
/// (`application/state/sftp/globalSftpTransferControl.ts:66-106`, `10d2-024`).
pub fn plan_superseded_control_reconciliation(
    epoch_current: bool,
    root_cancelled: bool,
    root_status: Option<SftpTransferStatus>,
    backend_ids: &[String],
    results: &[SupersededControlOutcome],
    requested_action: TransferControlAction,
) -> Option<ReconcileControlPlan> {
    if !epoch_current || root_cancelled {
        return None;
    }
    let status = root_status?;
    if matches!(
        status,
        SftpTransferStatus::Completed | SftpTransferStatus::Cancelled | SftpTransferStatus::Failed
    ) {
        return None;
    }

    let decisions: Vec<Option<TransferControlAction>> = results
        .iter()
        .map(|result| {
            if result.superseded_by.is_some() {
                result.superseded_by
            } else if result.success {
                Some(requested_action)
            } else {
                None
            }
        })
        .collect();

    let root_action = if !decisions.is_empty()
        && decisions
            .iter()
            .all(|d| *d == Some(TransferControlAction::Resume))
    {
        Some(TransferControlAction::Resume)
    } else if !decisions.is_empty()
        && decisions
            .iter()
            .all(|d| *d == Some(TransferControlAction::Pause))
    {
        Some(TransferControlAction::Pause)
    } else if status == SftpTransferStatus::Active
        && decisions.contains(&Some(TransferControlAction::Resume))
    {
        Some(TransferControlAction::Resume)
    } else {
        None
    };

    let mut backend_actions = Vec::new();
    for (idx, decision) in decisions.into_iter().enumerate() {
        if let (Some(id), Some(action)) = (backend_ids.get(idx), decision) {
            backend_actions.push((id.clone(), action));
        }
    }

    Some(ReconcileControlPlan {
        root_action,
        backend_actions,
    })
}

#[derive(Default)]
pub(super) struct TransferControlEpochRegistry {
    epochs: RwLock<HashMap<String, u64>>,
    pause_latched: RwLock<HashSet<String>>,
    cancelled: RwLock<HashSet<String>>,
}

impl TransferControlEpochRegistry {
    pub(super) fn bump_epoch(&self, id: &str) -> u64 {
        let mut guard = self.epochs.write();
        let next = guard.get(id).copied().unwrap_or(0).saturating_add(1);
        guard.insert(id.to_owned(), next);
        next
    }

    pub(super) fn is_epoch_current(&self, id: &str, epoch: u64) -> bool {
        self.epochs.read().get(id).copied().unwrap_or(0) == epoch
    }

    pub(super) fn current_epoch(&self, id: &str) -> u64 {
        self.epochs.read().get(id).copied().unwrap_or(0)
    }

    pub(super) fn latch_pause(&self, id: &str) {
        self.pause_latched.write().insert(id.to_owned());
    }

    pub(super) fn release_pause(&self, id: &str) {
        self.pause_latched.write().remove(id);
    }

    pub(super) fn mark_cancelled(&self, id: &str) {
        self.cancelled.write().insert(id.to_owned());
    }

    pub(super) fn is_cancelled(&self, id: &str) -> bool {
        self.cancelled.read().contains(id)
    }

    pub(super) fn forget(&self, id: &str) {
        self.epochs.write().remove(id);
        self.pause_latched.write().remove(id);
        self.cancelled.write().remove(id);
    }

    pub(super) fn is_pause_latched(&self, id: &str) -> bool {
        self.pause_latched.read().contains(id)
    }
}

pub(super) struct DedicatedResumeGuard<'a> {
    controller: &'a LiveSftpController,
    keys: Vec<String>,
}

pub(super) fn durable_endpoint(key: &str) -> &str {
    key.strip_prefix("dedicated-resume:")
        .and_then(|rest| rest.split_once(':'))
        .map_or(key, |(_, endpoint)| endpoint)
}

impl Drop for DedicatedResumeGuard<'_> {
    fn drop(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        let mut sessions = self.controller.sessions.write();
        let mut fingerprints = self.controller.fingerprints.write();
        let mut to_close = Vec::new();
        for key in self.keys.drain(..) {
            fingerprints.remove(&key);
            if let Some(session) = sessions.remove(&key) {
                to_close.push(session);
            }
        }
        drop(sessions);
        drop(fingerprints);
        if !to_close.is_empty() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    for session in to_close {
                        let _ = session.close().await;
                    }
                });
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct TransferEndpoints {
    pub(super) source: Arc<dyn SftpSession>,
    pub(super) target: Arc<dyn SftpSession>,
    pub(super) fingerprint: String,
}

pub(super) struct RetryAttempt {
    pub(super) cancel: CancellationToken,
    // An individually retried file is still a child, even without a live folder walk.
    pub(super) parent_id: Option<String>,
    // During manifest verification the task is locked but has no active row yet.
    // Keep ownership scoped to this attempt, never infer it from a busy lock.
    pub(super) task_guard: Option<history::TaskGuard>,
    endpoints: Option<TransferEndpoints>,
}

struct PendingRetry<'a> {
    pending: &'a RwLock<HashMap<String, RetryAttempt>>,
    id: &'a str,
}

impl Drop for PendingRetry<'_> {
    fn drop(&mut self) {
        self.pending.write().remove(self.id);
    }
}

impl LiveSftpController {
    pub(super) async fn ensure_resume_endpoints<'a>(
        &'a self,
        transfer_id: &str,
        source_hint: &str,
        target_hint: &str,
        source_host_id: Option<&str>,
        target_host_id: Option<&str>,
        expected_fingerprint: &str,
    ) -> Result<(String, String, DedicatedResumeGuard<'a>), TransportError> {
        let source_hint = durable_endpoint(source_hint);
        let target_hint = durable_endpoint(target_hint);
        let matched = recover_connection_keys(
            &self.fingerprints.read(), source_hint, target_hint, expected_fingerprint,
        ).ok();
        let (source_hint, target_hint) = matched.as_ref()
            .map_or((source_hint, target_hint), |(src, dst)| (src.as_str(), dst.as_str()));
        let opener = self.dedicated_opener.read().clone();
        let mut guard = DedicatedResumeGuard {
            controller: self,
            keys: Vec::new(),
        };

        let resolve_side = async |hint: &str,
                                  host_id: Option<&str>,
                                  guard: &mut DedicatedResumeGuard<'a>|
               -> Result<String, TransportError> {
            if hint == LOCAL_FS_KEY {
                return Ok(LOCAL_FS_KEY.to_owned());
            }
            if self.check_session(hint).await {
                return Ok(hint.to_owned());
            }
            let opener = opener.as_ref().ok_or_else(|| {
                TransportError::Io(RECONNECT_ENDPOINTS.into())
            })?;
            let lookup_key = host_id
                .filter(|id| !id.is_empty())
                .map(|id| format!("host:{id}"))
                .unwrap_or_else(|| {
                    original_host_key(hint)
                        .unwrap_or(hint)
                        .to_owned()
                });
            let _dial_slot = self
                .channel_pool
                .acquire_dedicated_dial_slot(&self.window_closed)
                .await?;
            let (session, fp) = match (opener)(hint).await {
                Ok(res) => res,
                Err(_) if lookup_key != hint && original_host_key(hint).is_none() => (opener)(&lookup_key).await?,
                Err(err) => return Err(err),
            };
            let dedicated_key = format!("dedicated-resume:{transfer_id}:{hint}");
            self.sessions.write().insert(dedicated_key.clone(), session);
            self.fingerprints.write().insert(dedicated_key.clone(), fp);
            guard.keys.push(dedicated_key.clone());
            Ok(dedicated_key)
        };

        let src = resolve_side(source_hint, source_host_id, &mut guard).await?;
        let dst = resolve_side(target_hint, target_host_id, &mut guard).await?;
        if transfer_endpoint_fingerprint(&self.fingerprints.read(), &src, &dst) != expected_fingerprint {
            return Err(TransportError::Io(
                "The original transfer endpoints have changed. Reconnect and retry.".into(),
            ));
        }
        Ok((src, dst, guard))
    }

    pub async fn retry_transfer(&self, id: &str) -> Result<(), TransportError> {
        self.run_retry(id, false).await
    }

    pub async fn restart_failed_transfer(&self, id: &str) -> Result<(), TransportError> {
        self.run_retry(id, true).await
    }

    async fn run_retry(&self, id: &str, restart: bool) -> Result<(), TransportError> {
        let cancel = CancellationToken::new();
        // Register only after obtaining retry ownership. A losing window must
        // never route a cancellation to a request it does not control.
        let _attempt = {
            let mut pending = self.pending_retries.write();
            if pending.contains_key(id) {
                return Ok(());
            }
            let guard = if let Some(history) = &self.history {
                Some(history.try_acquire_task(&format!("retry:{id}"))?.ok_or_else(|| {
                    TransportError::Io("Another window is retrying this transfer. Check its progress there or retry later.".into())
                })?)
            } else {
                None
            };
            pending.insert(
                id.into(),
                RetryAttempt {
                    cancel: cancel.clone(),
                    parent_id: None,
                    task_guard: None,
                    endpoints: None,
                },
            );
            guard
        };
        let _pending = PendingRetry {
            pending: &self.pending_retries,
            id,
        };
        if let Some(history) = &self.history {
            use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
            // A paused stream may have a live writer even without a retry. Do
            // not open a credentials prompt for a transfer we cannot take over.
            let _probe = history.acquire_task(id)?;
            let mut task = history.snapshot(id)?.ok_or_else(|| {
                TransportError::Io("This transfer is no longer in the transfer history.".into())
            })?;
            history.reconcile_locked(&mut task)?;
            if matches!(task.status, Status::Completed | Status::Cancelled) {
                self.event_tx
                    .send(SftpRuntimeEvent::RetryRowRefreshed(Box::new(task)))
                    .await
                    .map_err(|_| TransportError::Cancelled)?;
                return Ok(());
            }
            if restart && task.status != Status::Failed {
                return Err(TransportError::Io("Transfer state changed. Check the latest progress before restarting.".into()));
            }
        }
        self.retry_transfer_inner(id, &cancel, restart).await
    }

    /// A pending retry holds the lock through the transition to the active map.
    /// Ordinary transfers release their guard at the end of the file or folder.
    pub(super) fn acquire_transfer_task(
        &self,
        id: &str,
    ) -> Result<Option<history::TaskGuard>, TransportError> {
        let Some(history) = &self.history else { return Ok(None) };
        let mut pending = self.pending_retries.write();
        if let Some(attempt) = pending.get_mut(id) {
            if attempt.cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            attempt.task_guard = Some(history.acquire_task(id)?);
            return Ok(None);
        }
        drop(pending);
        history.acquire_task(id).map(Some)
    }

    pub(super) fn checked_transfer_endpoints(
        &self,
        id: &str,
        source: &str,
        target: &str,
    ) -> Result<TransferEndpoints, TransportError> {
        // Session replacement and removal hold this lock through their fingerprint update.
        let sessions = self.sessions.read();
        self.validate_selection_sessions(&sessions)?;
        let session = |key: &str| {
            sessions
                .get(key)
                .cloned()
                .ok_or_else(|| TransportError::Io(format!("SFTP session '{key}' is not connected")))
        };
        let current = TransferEndpoints {
            source: session(source)?,
            target: session(target)?,
            fingerprint: transfer_endpoint_fingerprint(&self.fingerprints.read(), source, target),
        };
        if self
            .pending_retries
            .read()
            .get(id)
            .and_then(|attempt| attempt.endpoints.as_ref())
            .is_some_and(|expected| {
                !Arc::ptr_eq(&expected.source, &current.source)
                    || !Arc::ptr_eq(&expected.target, &current.target)
                    || expected.fingerprint != current.fingerprint
            })
        {
            return Err(TransportError::Io(
                "The original transfer endpoints have changed. Reconnect and retry.".into(),
            ));
        }
        Ok(current)
    }

    pub(super) async fn request_conflict_choice(
        &self,
        item: &SftpConflictItem,
    ) -> Result<(SftpConflictResolution, bool), TransportError> {
        let (reply, response) = async_channel::bounded(1);
        self.event_tx
            .send(SftpRuntimeEvent::ConflictDetected {
                item: item.clone(),
                reply,
            })
            .await
            .map_err(|_| TransportError::Cancelled)?;
        tokio::select! {
            biased;
            _ = self.window_closed.cancelled() => Err(TransportError::Cancelled),
            result = response.recv() => result.map_err(|_| TransportError::Cancelled),
        }
    }

    pub(super) async fn restart_failed_file(
        &self,
        previous: &ActiveTransferHandle,
        cancel: &CancellationToken,
        cold_start: bool,
    ) -> Result<(), TransportError> {
        let endpoints = self.checked_transfer_endpoints(
            &previous.transfer_id,
            &previous.source_fs_key,
            &previous.dest_fs_key,
        )?;
        if endpoints.fingerprint != previous.endpoint_fingerprint {
            return Err(TransportError::Io(
                "Reconnect the original transfer endpoints before retrying.".into(),
            ));
        }
        if let Some(attempt) = self.pending_retries.write().get_mut(&previous.transfer_id) {
            attempt.endpoints = Some(endpoints.clone());
        }
        let (source, target) = (endpoints.source, endpoints.target);
        let source_entry = source.lstat(&previous.source_path).await?;
        if source_entry.kind == TransportEntryKind::Directory {
            return Err(TransportError::Io("Source is now a directory.".into()));
        }
        let existing = match target.lstat(&previous.dest_path).await {
            Ok(entry) => Some(entry),
            Err(TransportError::NotFound(_)) => None,
            Err(error) => return Err(error),
        };
        let incoming = convert_entry(source_entry.clone());
        let collision = existing.clone().map(convert_entry);
        let item = SftpConflictItem {
            transfer_id: previous.transfer_id.clone(),
            source_fs_key: previous.source_fs_key.clone(),
            target_fs_key: previous.dest_fs_key.clone(),
            target_side: if previous.dest_fs_key == LOCAL_FS_KEY {
                SftpPaneSide::Left
            } else {
                SftpPaneSide::Right
            },
            target_dir: parent_posix_path(&previous.dest_path),
            source_path: previous.source_path.clone(),
            target_path: previous.dest_path.clone(),
            file_name: file_name(&previous.dest_path)
                .ok_or_else(|| TransportError::Io("Missing destination filename".into()))?
                .into(),
            is_directory: false,
            existing_type: existing
                .as_ref()
                .and_then(|entry| self.conflict_target_type(&previous.dest_fs_key, entry)),
            apply_to_all_count: None,
            existing_size: collision.as_ref().map_or(0, |entry| entry.size),
            new_size: incoming.size,
            existing_modified: crate::chrome::sftp::state::format_conflict_modified(
                collision.as_ref().map_or(0, |entry| entry.modified_ts),
            ),
            new_modified: crate::chrome::sftp::state::format_conflict_modified(incoming.modified_ts),
        };
        let choice = if existing.is_some() {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Some(SftpConflictResolution::Stop),
                answer = self.request_conflict_choice(&item) => match answer {
                    Ok((choice, _)) => Some(choice),
                    Err(TransportError::Cancelled) => Some(SftpConflictResolution::Stop),
                    Err(error) => return Err(error),
                }
            }
        } else {
            None
        };
        if cancel.is_cancelled()
            || matches!(
                choice,
                Some(SftpConflictResolution::Stop | SftpConflictResolution::Skip)
            )
        {
            let progress = TransferProgress {
                transfer_id: previous.transfer_id.clone(),
                direction: previous.direction,
                state: TransferState::Cancelled,
                source_path: previous.source_path.clone(),
                dest_path: previous.dest_path.clone(),
                bytes_transferred: 0,
                total_bytes: Some(source_entry.size),
                bytes_per_sec: 0,
                error: None,
                checkpoint: None,
            };
            self.active_transfers.write().remove(&previous.transfer_id);
            self.record_transfer(previous, &progress).await;
            self.notify_progress(previous, &progress);
            return Ok(());
        }
        if !Arc::ptr_eq(&source, &self.session(&item.source_fs_key)?)
            || !Arc::ptr_eq(&target, &self.session(&item.target_fs_key)?)
        {
            return Err(TransportError::Io(
                "Reconnect and retry with the original endpoints.".into(),
            ));
        }
        if let (Some(choice), Some(existing)) = (choice, existing) {
            if source.lstat(&item.source_path).await? != source_entry
                || target.lstat(&item.target_path).await? != existing
            {
                return Err(TransportError::Io(
                    "Source or destination changed while resolving the conflict.".into(),
                ));
            }
            self.resolve_conflict_item(
                &item,
                choice,
                &previous.source_label,
                &previous.target_label,
            )
            .await?;
        } else {
            self.publish_new_transfer(
                &item,
                &item.target_path,
                &previous.source_label,
                &previous.target_label,
                if cold_start { previous.last_checkpoint.as_ref() } else { None },
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_child_retry_discards_stale_checkpoint_and_stays_under_its_folder() {
        use crate::chrome::sftp::{global_center::Command, SftpAction};
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile");
        let src = root.path().join("source");
        let dst = root.path().join("target");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        let input = src.join("child.txt");
        let output = dst.join("child.txt");
        let controller = || {
            let ctrl = LiveSftpController::with_local_home(root.path().into())
                .with_transfer_history(Some(&profile));
            ctrl.register_session("host:box", "original", Arc::new(LocalFsSession::new(None)));
            ctrl
        };
        let old = controller();
        let id = "child-retry";
        assert!(old.transfer_file(
            id.into(), LOCAL_FS_KEY, "host:box", input.to_str().unwrap(),
            output.to_str().unwrap(), "local", "box", None,
        ).await.is_err());
        let history = old.history.as_ref().unwrap();
        let mut child = history.snapshot(id).unwrap().unwrap();
        let mut parent = child.clone();
        parent.id = "folder".into();
        parent.is_directory = true;
        parent.source_path = src.display().to_string();
        parent.target_path = dst.display().to_string();
        history.save(parent, None).unwrap();
        child.parent_task_id = Some("folder".into());
        child.transferred_bytes = 40;
        child.checkpoint_bytes = Some(40);
        child.total_bytes = 100;
        child.error = Some("SFTP channel closed".into());
        history.save(child, None).unwrap();
        drop(old);

        std::fs::write(&input, b"new bytes").unwrap();
        let next = controller();
        let mut ui = SftpWorkspaceState::default();
        ui.transfers = next.restored_items().unwrap();
        let row = ui.transfers.iter().find(|t| t.id == id).unwrap();
        assert_eq!(row.details.parent_id.as_deref(), Some("folder"));
        let retry = Command::Retry.action(row, false).unwrap();
        assert!(matches!(&retry, SftpAction::RestartFailedFile(_)));
        let mut live = row.clone();
        live.details.restored = false;
        assert!(matches!(Command::Retry.action(&live, false), Some(SftpAction::RestartFailedFile(_))));
        assert!(matches!(Command::Resume.action(&live, false), Some(SftpAction::RetryTransfer(_))));
        ui.apply(retry);
        let queued = ui.transfers.iter().find(|t| t.id == id).unwrap();
        assert_eq!(queued.transferred_bytes, 0);
        assert!(queued.details.checkpoint_bytes.is_none());

        next.restart_failed_transfer(id).await.unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"new bytes");
        let rows = controller().restored_items().unwrap();
        let retried = rows.iter().find(|t| t.id == id).unwrap();
        assert_eq!(retried.status, SftpTransferStatus::Completed);
        assert_eq!(retried.details.parent_id.as_deref(), Some("folder"));
        assert_eq!(rows.iter().filter(|t| t.details.parent_id.is_none()).count(), 1);
    }

    #[tokio::test]
    async fn restored_failed_file_conflicts_keep_one_durable_task_and_both_originals() {
        for (choice, disconnected) in [
            (SftpConflictResolution::Skip, false),
            (SftpConflictResolution::Stop, false),
            (SftpConflictResolution::Rename, false),
            (SftpConflictResolution::Overwrite, false),
            (SftpConflictResolution::Rename, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let profile = dir.path().join("profile");
            let src = dir.path().join("upload.txt");
            let dst = dir.path().join("remote.name.txt");
            let copy = dir.path().join("remote.name (copy).txt");
            let controller = || {
                let controller = LiveSftpController::with_local_home(dir.path().into())
                    .with_transfer_history(Some(&profile));
                controller.register_session(
                    "host:box",
                    "original",
                    Arc::new(LocalFsSession::new(None)),
                );
                controller
            };
            let id = "restored-failure";
            let old = controller();
            assert!(
                old.transfer_file(
                    id.into(),
                    LOCAL_FS_KEY,
                    "host:box",
                    src.to_str().unwrap(),
                    dst.to_str().unwrap(),
                    "local",
                    "box",
                    None
                )
                .await
                .is_err()
            );
            drop(old);
            std::fs::write(&src, b"new file bytes").unwrap();
            std::fs::write(&dst, b"original destination").unwrap();
            let next = controller();
            let events = next.runtime_events();
            if disconnected {
                use crate::chrome::sftp::{global_center::Command, SftpAction};
                let history = next.history.as_ref().unwrap();
                let mut task = history.snapshot(id).unwrap().unwrap();
                task.error = Some("SFTP session lost. Please reconnect.".into());
                task.checkpoint_bytes = Some(4);
                task.transferred_bytes = 4;
                task.total_bytes = 14;
                history.save(task.clone(), None).unwrap();

                let mut ui = SftpWorkspaceState::default();
                ui.transfers = next.restored_items().unwrap();
                ui.transfer_center.add("detached", vec![task]);
                let mut live = ui.transfers[0].clone();
                live.details.checkpoint_bytes = None;
                assert!(matches!(Command::Retry.action(&live, false), Some(SftpAction::RestartFailedFile(_))));
                assert!(Command::Resume.action(&live, false).is_none());
                live.details.checkpoint_bytes = Some(4);
                live.details.restored = false;
                assert!(matches!(Command::Retry.action(&live, false), Some(SftpAction::RetryTransfer(_))));
                live.details.owner_id = Some("background-agent".into());
                assert!(matches!(Command::Retry.action(&live, false), Some(SftpAction::RestartFailedFile(_))));
                for target in [Some(id), None] {
                    let mut resume = ui.clone();
                    let actions = Command::Resume.actions(&resume, target);
                    assert!(matches!(actions.as_slice(), [SftpAction::RetryTransfer(_)]));
                    resume.apply(actions[0].clone());
                    assert_eq!(resume.transfers[0].details.checkpoint_bytes, Some(4));
                    assert_eq!(resume.transfer_center.get_task(id).unwrap().transferred_bytes, 4);
                }
                let retry = Command::Retry.action(&ui.transfers[0], false).unwrap();
                assert!(matches!(&retry, SftpAction::RestartFailedFile(_)));
                ui.apply(retry);
                assert_eq!(ui.transfers[0].transferred_bytes, 0);
                assert!(ui.transfers[0].details.checkpoint_bytes.is_none());
                let queued = ui.transfer_center.get_task(id).unwrap();
                assert_eq!(queued.transferred_bytes, 0);
                assert!(queued.checkpoint_bytes.is_none() && queued.end_time.is_none());
            }
            let retry = async {
                if disconnected {
                    next.restart_failed_transfer(id).await
                } else {
                    next.retry_transfer(id).await
                }
            };
            let (result, ()) = tokio::join!(retry, async {
                let event = tokio::time::timeout(std::time::Duration::from_secs(5), events.recv())
                    .await
                    .expect("no retry conflict from restored failure")
                    .unwrap();
                let SftpRuntimeEvent::ConflictDetected { item, reply } = event else {
                    panic!("wrong event")
                };
                assert_eq!(item.transfer_id, id);
                assert_eq!(item.file_name, "remote.name.txt");
                assert_eq!(item.existing_size, 20);
                assert_eq!(item.new_size, 14);
                // A stale window still has a failed row while this one owns the question.
                let other = controller();
                assert!(
                    other
                        .retry_transfer(id)
                        .await
                        .unwrap_err()
                        .to_string()
                        .contains("Another window")
                );
                assert!(other.runtime_events().try_recv().is_err());
                assert!(other.clear_transfer_history(&[id.into()]).is_err(),
                    "a stale window cannot erase an outstanding retry");
                assert_eq!(other.restored_items().unwrap().len(), 1);
                reply.send((choice, false)).await.unwrap();
            });
            result.unwrap();
            // A queued click arriving after the winner has completed/cancelled also does no work.
            let stale = controller();
            let stale_events = stale.runtime_events();
            stale.retry_transfer(id).await.unwrap();
            let refresh = stale_events
                .try_recv()
                .expect("finished retry must refresh the stale row");
            let mut ui = SftpWorkspaceState::default();
            LiveSftpController::apply_runtime_event(&mut ui, refresh);
            let rows = controller().restored_items().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].id, id);
            assert_eq!(rows[0].source_path, src.to_str().unwrap());
            assert_eq!(std::fs::read(&src).unwrap(), b"new file bytes");
            if choice == SftpConflictResolution::Rename {
                assert_eq!(rows[0].target_path, copy.to_str().unwrap());
                assert_eq!(rows[0].file_name, "remote.name (copy).txt");
                assert_eq!(std::fs::read(&copy).unwrap(), b"new file bytes");
            } else {
                assert_eq!(rows[0].target_path, dst.to_str().unwrap());
                assert!(!copy.exists());
            }
            let (bytes, state) = match choice {
                SftpConflictResolution::Overwrite => {
                    (&b"new file bytes"[..], SftpTransferStatus::Completed)
                }
                SftpConflictResolution::Rename => {
                    (&b"original destination"[..], SftpTransferStatus::Completed)
                }
                _ => (&b"original destination"[..], SftpTransferStatus::Cancelled),
            };
            assert_eq!(rows[0].status, state);
            assert_eq!(ui.transfers.len(), 1);
            assert_eq!(ui.transfers[0].status, state);
            assert_eq!(ui.transfers[0].target_path, rows[0].target_path);
            assert_eq!(
                ui.transfer_center.get_task(id).unwrap().status,
                state.to_task_status()
            );
            assert_eq!(std::fs::read(&dst).unwrap(), bytes);
            assert!(
                !std::fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .any(|entry| entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".netcatty-incoming-"))
            );
        }
    }

    #[test]
    fn reconcile_superseded_controls_aligns_root_and_children_with_epochs() {
        let backend_ids = vec!["child-1".to_string(), "child-2".to_string()];

        // All children superseded by resume -> root resumes cleanly.
        let plan = plan_superseded_control_reconciliation(
            true,
            false,
            Some(SftpTransferStatus::Paused),
            &backend_ids,
            &[
                SupersededControlOutcome {
                    success: false,
                    superseded_by: Some(TransferControlAction::Resume),
                },
                SupersededControlOutcome {
                    success: false,
                    superseded_by: Some(TransferControlAction::Resume),
                },
            ],
            TransferControlAction::Pause,
        )
        .expect("reconcile plan");
        assert_eq!(plan.root_action, Some(TransferControlAction::Resume));
        assert_eq!(
            plan.backend_actions,
            vec![
                ("child-1".into(), TransferControlAction::Resume),
                ("child-2".into(), TransferControlAction::Resume),
            ]
        );

        // Stale epoch or cancelled root returns None.
        assert!(
            plan_superseded_control_reconciliation(
                false,
                false,
                Some(SftpTransferStatus::Paused),
                &backend_ids,
                &[],
                TransferControlAction::Pause,
            )
            .is_none()
        );
        assert!(
            plan_superseded_control_reconciliation(
                true,
                true,
                Some(SftpTransferStatus::Paused),
                &backend_ids,
                &[],
                TransferControlAction::Pause,
            )
            .is_none()
        );

        // Mixed child pause+resume keeps root active without re-pausing it.
        let mixed = plan_superseded_control_reconciliation(
            true,
            false,
            Some(SftpTransferStatus::Active),
            &backend_ids,
            &[
                SupersededControlOutcome {
                    success: true,
                    superseded_by: None,
                },
                SupersededControlOutcome {
                    success: false,
                    superseded_by: Some(TransferControlAction::Pause),
                },
            ],
            TransferControlAction::Resume,
        )
        .expect("mixed plan");
        assert_eq!(mixed.root_action, Some(TransferControlAction::Resume));
        assert_eq!(
            mixed.backend_actions,
            vec![
                ("child-1".into(), TransferControlAction::Resume),
                ("child-2".into(), TransferControlAction::Pause),
            ]
        );
    }

    #[tokio::test]
    async fn transfer_navigation_only_requests_panel_for_missing_resume_endpoint() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        let src = dir.path().join("file");
        let dst = dir.path().join("download");
        std::fs::write(&src, b"data").unwrap();
        let controller = LiveSftpController::with_local_home(dir.path().into())
            .with_transfer_history(Some(&profile));
        controller.register_session("host:box", "fp-box", Arc::new(LocalFsSession::new(None)));
        let id = "resume-navigation";
        controller.transfer_file(
            id.into(), "host:box", LOCAL_FS_KEY, src.to_str().unwrap(), dst.to_str().unwrap(),
            "Origin", "local", None,
        ).await.unwrap();
        std::fs::remove_file(&dst).unwrap();
        let path = profile.join("sftp-transfer-center.json");
        let raw = std::fs::read_to_string(&path).unwrap();
        let mut tasks = deserialize_sftp_transfer_center(Some(&raw), false, None).tasks;
        assert_eq!(tasks[0].source_host_id.as_deref(), Some("box"));
        tasks[0].status = crate::chrome::sftp::transfer_center::TransferTaskStatus::Failed;
        tasks[0].checkpoint_bytes = Some(0);
        crate::runtime::settings_runtime::write_atomic(
            &path, serialize_sftp_transfer_center(&tasks).as_bytes(),
        ).unwrap();
        drop(controller);

        let restored = LiveSftpController::with_local_home(dir.path().into())
            .with_transfer_history(Some(&profile));
        let row = restored.restored_items().unwrap().remove(0);
        assert_eq!(row.details.source_host_id.as_deref(), Some("box"));
        let events = restored.runtime_events();
        assert!(restored.restart_failed_transfer(id).await.is_err());
        assert!(events.is_empty());
        assert!(restored.retry_transfer(id).await.is_err());
        assert!(matches!(events.try_recv(), Ok(SftpRuntimeEvent::OpenResumePanel(task)) if task == id));
        assert!(!dst.exists());
    }

    #[tokio::test]
    async fn dedicated_resume_reopens_disconnected_endpoint_and_cleans_up_temp_session() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("profile");
        let src = dir.path().join("upload.bin");
        let dst = dir.path().join("target.bin");
        std::fs::write(&src, b"dedicated-resume-payload").unwrap();

        let controller = LiveSftpController::with_local_home(dir.path().into())
            .with_transfer_history(Some(&profile));
        controller.register_session("host:box#ep", "fp-box", Arc::new(LocalFsSession::new(None)));

        let id = "dedicated-resume-1";
        assert!(
            controller
                .transfer_file(
                    id.into(),
                    LOCAL_FS_KEY,
                    "host:box#ep",
                    src.to_str().unwrap(),
                    dst.to_str().unwrap(),
                    "local",
                    "box",
                    None,
                )
                .await
                .is_ok()
        );
        // Simulate pane closed & session removed + failed prior row in durable history.
        let _ = controller.release_browse_session("host:box#ep");
        assert!(controller.session("host:box#ep").is_err());

        // Write a recoverable failed history record with destination removed.
        std::fs::remove_file(&dst).unwrap();
        let history_path = profile.join("sftp-transfer-center.json");
        let raw = std::fs::read_to_string(&history_path).unwrap();
        let mut tasks = deserialize_sftp_transfer_center(Some(&raw), false, None).tasks;
        tasks[0].status = crate::chrome::sftp::transfer_center::TransferTaskStatus::Failed;
        tasks[0].checkpoint_bytes = Some(0);
        tasks[0].target_host_id = Some("box".into());
        crate::runtime::settings_runtime::write_atomic(
            &history_path,
            serialize_sftp_transfer_center(&tasks).as_bytes(),
        )
        .unwrap();
        controller.active_transfers.write().clear();

        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opened_clone = Arc::clone(&opened);
        controller.set_dedicated_opener(Arc::new(move |_key| {
            let opened = Arc::clone(&opened_clone);
            Box::pin(async move {
                opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok((
                    Arc::new(LocalFsSession::new(None)) as Arc<dyn SftpSession>,
                    "fp-box".to_string(),
                ))
            })
        }));

        controller.retry_transfer(id).await.unwrap();
        assert_eq!(opened.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(&dst).unwrap(), b"dedicated-resume-payload");
        // Scoped dedicated key must NOT leak into pane sessions after completion.
        assert!(controller.session("host:box#ep").is_err());
        assert!(controller
            .sessions
            .read()
            .keys()
            .all(|k| !k.starts_with("dedicated-resume:")));
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod zero_start;
