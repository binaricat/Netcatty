use super::*;
mod dispatch;
mod source_check;
use source_check::ResumePlan;

async fn parent_pause_changed(group: &mut Option<tokio::sync::watch::Receiver<bool>>) {
    match group {
        Some(rx) => { let _ = rx.changed().await; }
        None => std::future::pending().await,
    }
}

impl LiveSftpController {
    /// Run a cross-pane streaming transfer (Local<->Remote, Remote<->Remote, Local<->Local)
    /// with pause/resume/cancel/retry support and live progress updates.
    #[allow(clippy::too_many_arguments)]
    pub async fn transfer_file(
        &self,
        transfer_id: String,
        source_fs_key: &str,
        dest_fs_key: &str,
        source_path: &str,
        dest_path: &str,
        source_label: &str,
        target_label: &str,
        resume_checkpoint: Option<&TransferCheckpoint>,
    ) -> Result<TransferProgress, TransportError> {
        self.transfer_file_in_folder(transfer_id, source_fs_key, dest_fs_key, source_path, dest_path,
            source_label, target_label, resume_checkpoint, None, None, None).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn transfer_file_in_folder(
        &self, transfer_id:String, source_fs_key:&str, dest_fs_key:&str, source_path:&str,
        dest_path:&str, source_label:&str, target_label:&str, resume_checkpoint:Option<&TransferCheckpoint>,
        folder: Option<(&str, &TransferController, Option<&tokio::sync::watch::Sender<usize>>, bool)>,
        unchanged_size:Option<u64>,publication:Option<&Replacement>,
    ) -> Result<TransferProgress, TransportError> {
        self.run_file_transfer(transfer_id, source_fs_key, dest_fs_key, source_path, dest_path,
            source_label, target_label, resume_checkpoint, folder, unchanged_size, publication, None).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_file_transfer(
        &self, transfer_id:String, source_fs_key:&str, dest_fs_key:&str, source_path:&str,
        dest_path:&str, source_label:&str, target_label:&str, resume_checkpoint:Option<&TransferCheckpoint>,
        folder: Option<(&str, &TransferController, Option<&tokio::sync::watch::Sender<usize>>, bool)>,
        unchanged_size:Option<u64>,publication:Option<&Replacement>,
        editor_download: Option<&external_edit::EditorDownload>,
    ) -> Result<TransferProgress, TransportError> {
        self.run_file_transfer_inner(
            transfer_id, source_fs_key, dest_fs_key, source_path, dest_path,
            source_label, target_label, resume_checkpoint, folder, unchanged_size,
            publication, editor_download, false,
        ).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_file_transfer_inner(
        &self, transfer_id:String, source_fs_key:&str, dest_fs_key:&str, source_path:&str,
        dest_path:&str, source_label:&str, target_label:&str, resume_checkpoint:Option<&TransferCheckpoint>,
        folder: Option<(&str, &TransferController, Option<&tokio::sync::watch::Sender<usize>>, bool)>,
        unchanged_size:Option<u64>,publication:Option<&Replacement>,
        editor_download: Option<&external_edit::EditorDownload>,
        use_staged_part: bool,
    ) -> Result<TransferProgress, TransportError> {
        let endpoints = self.checked_transfer_endpoints(&transfer_id, source_fs_key, dest_fs_key)?;
        let (source, dest) = (endpoints.source, endpoints.target);
        let temporary = editor_download.is_some();
        if let Some(stage) = editor_download {
            if !Arc::ptr_eq(&stage.source, &source) {
                return Err(TransportError::Io("External edit source has closed".into()));
            }
            stage.verify()?;
        }
        let direction = transfer_direction(source_fs_key, dest_fs_key);
        let _guard = self.acquire_transfer_task(&transfer_id)?;
        let endpoint_fp = endpoints.fingerprint;
        let barrier = folder.and_then(|(_, _, barrier, _)| barrier);
        let mut controller = folder.map_or_else(|| {
            let controller = self.pending_retries.read().get(&transfer_id).map(|attempt| attempt.cancel.clone())
                .map_or_else(TransferController::new, TransferController::with_cancellation);
            if self.control_epochs.is_cancelled(&transfer_id) {
                controller.cancel();
            }
            controller
        }, |(_, control, _, replace_existing)| control.file_in_folder(replace_existing));
        let direct_upload = folder.is_none()
            && publication.is_none()
            && direction == TransferDirection::Upload
            && dest.pipelined_writer().is_some();
        let prepared = publication.and_then(Replacement::save_as_file);
        let save_as = prepared.is_some();
        let prepared = prepared.or_else(|| editor_download.map(|stage| stage.file.clone()));
        let receipt = (direct_upload || barrier.is_some() || prepared.is_some())
            .then(|| controller.require_pause_receipt());
        // The temp path and checkpoint must not outlive the editor that requested it.
        let logical_path = if temporary {
            format!("(temp)/{transfer_id}/{}", external_edit_file_name(source_path))
        } else {
            publication.map_or_else(||dest_path.to_owned(),|p|p.display(dest_path))
        };
        let mut handle = ActiveTransferHandle {
            selection: SelectionControl::current(),
            transfer_id: transfer_id.clone(),
            direction,
            source_fs_key: source_fs_key.into(),
            dest_fs_key: dest_fs_key.into(),
            source_path: source_path.into(),
            dest_path: logical_path.clone(),
            source_label: source_label.into(),
            target_label: target_label.into(),
            endpoint_fingerprint: endpoint_fp.clone(),
            controller: controller.clone(),
            publication_state:publication.map(Replacement::publication_state),
            details: TransferDetails {
                unpublished: temporary || (publication.is_some() && !save_as),
                background: temporary,
                retryable: temporary.then_some(false),
                source_host_id: transfer_host_id(source_fs_key),
                target_host_id: transfer_host_id(dest_fs_key),
                target_connection_id: Some(dest_fs_key.into()),
                target_connection_key: Some(endpoint_fp.clone()),
                parent_id: folder.map(|(id, ..)| id.to_string()).or_else(|| {
                    self.pending_retries.read().get(&transfer_id).and_then(|attempt| attempt.parent_id.clone())
                }),
                confirm_pause: receipt.is_some(),
                start_time: history::now(),
                ..Default::default()
            },
            running: true,
            last_checkpoint: resume_checkpoint.cloned(),
        };
        {
            let mut active = self.active_transfers.write();
            if self.window_closed.is_cancelled() { return Err(TransportError::Cancelled); }
            if active.get(&transfer_id).is_some_and(|h| h.running) {
                return Err(TransportError::Io("Transfer is already running".into()));
            }
            admission::check_targets(&active, &handle)?;
            active.insert(transfer_id.clone(), handle.clone());
        }
        let leased_sessions = self.acquire_transfer_leases(&transfer_id, source_fs_key, dest_fs_key);
        let queued = TransferProgress {
            transfer_id: transfer_id.clone(),
            direction,
            state: TransferState::Queued,
            source_path: source_path.into(),
            dest_path: logical_path.clone(),
            bytes_transferred: resume_checkpoint.map_or(0, |c| c.offset),
            total_bytes: resume_checkpoint.and_then(|c| c.expected_size),
            bytes_per_sec: 0,
            error: None,
            checkpoint: resume_checkpoint.cloned(),
        };
        if let Some(size)=unchanged_size {
            let done=TransferProgress{state:TransferState::Completed,bytes_transferred:size,total_bytes:Some(size),..queued};
            if let Some(active)=self.active_transfers.write().get_mut(&transfer_id){active.running=false;}
            let saved = self.record_transfer(&handle,&done).await;
            self.notify_progress_reliable(&handle,&done).await;
            self.release_transfer_leases(&transfer_id, &leased_sessions).await;
            if !saved && barrier.is_some() && self.history.is_some() {
                return Err(TransportError::Io(format!("Could not save completed {}", SftpTransferDirection::from(direction).stored())));
            }
            return Ok(done);
        }
        let parent = folder.map(|(_, parent, ..)| parent);
        let _concurrency_slot = match self.acquire_file_slot(&handle, &queued, parent, barrier).await {
            Ok(guard) => guard,
            Err(err) => {
                let cancelled = TransferProgress {
                    state: TransferState::Cancelled,
                    ..queued
                };
                if let Some(active) = self.active_transfers.write().get_mut(&transfer_id) {
                    active.running = false;
                }
                let _ = self.record_transfer(&handle, &cancelled).await;
                self.notify_progress_reliable(&handle, &cancelled).await;
                self.release_transfer_leases(&transfer_id, &leased_sessions).await;
                return Err(err);
            }
        };
        // A stream without writer receipts can block on its first read (e.g.
        // a FIFO). Stop advertising queued-only pause receipts immediately.
        if self.history.is_some() && !handle.details.confirm_pause {
            self.notify_progress(&handle, &TransferProgress {
                state: TransferState::Running,
                ..queued.clone()
            });
        }
        if resume_checkpoint.is_some_and(|cp| cp.offset > 0) {
            handle.details.phase = Some("verifying".into());
            self.notify_progress(&handle, &TransferProgress {
                state: TransferState::Running,
                ..queued.clone()
            });
        }
        let (tx, rx) = async_channel::unbounded::<TransferProgress>();
        // Snapshot the existing remote file inside the admission slot, after
        // registration, so a queued or cancelled transfer never starts a read.
        let mut original_digest = None;
        let copy = async {
            if let Some(plan) = publication.filter(|plan| {
                plan.id == transfer_id && dest_fs_key != LOCAL_FS_KEY && plan.replaces_existing()
            }) {
                original_digest = plan.snapshot_contents(dest.as_ref(), &controller).await?;
            }
            let mut checkpoint = resume_checkpoint.cloned();
            let has_prepared_download = prepared.is_some();
            let controller = if let Some(file) = prepared {
                if let Some(cp) = &mut checkpoint { cp.dest_path = dest_path.to_owned(); }
                controller.with_prepared_download(file)
            } else if publication.is_some_and(|plan| plan.id == transfer_id && !plan.replaces_existing())
                && checkpoint.as_ref().is_some_and(|cp| cp.offset == 0)
            {
                if let Some(cp) = &mut checkpoint { cp.dest_path = dest_path.to_owned(); }
                controller.with_fresh_stage()
            } else { controller };
            self.dispatch_file_stream(dispatch::StreamDispatchContext {
                transfer_id: transfer_id.clone(),
                direction,
                source_fs_key,
                dest_fs_key,
                source,
                dest: dest.clone(),
                source_path,
                dest_path,
                endpoint_fp: &endpoint_fp,
                checkpoint,
                controller,
                progress_tx: tx,
                allow_s2s_staging: publication.is_none() && folder.is_none() && !temporary,
                use_staged_part: use_staged_part && publication.is_none() && folder.is_none() && !temporary,
                has_prepared_download,
            })
            .await
        };
        let relay = async {
            let mut latest = queued;
            let mut last_saved = None;
            let mut resumed_child = false;
            while let Ok(mut progress) = rx.recv().await {
                if publication.is_some() || temporary {
                    progress.dest_path = logical_path.clone();
                    if !save_as { progress.checkpoint = None; }
                    if let Some(cp) = &mut progress.checkpoint { cp.dest_path = logical_path.clone(); }
                }
                if matches!(
                    progress.state,
                    TransferState::Running | TransferState::Paused
                ) {
                    if let (Some(receipt), Some((_, parent, ..)), TransferState::Paused) = (&receipt, folder, progress.state) {
                        let mut changes = parent.pause_changes();
                        let saved = self.record_transfer(&handle, &progress).await;
                        // Only the folder's durable snapshot confirms the group to the UI.
                        if !saved || parent.is_paused() || !handle.controller.is_paused() {
                            progress.state = TransferState::Running;
                        }
                        self.notify_progress(&handle, &progress);
                        if saved {
                            if folder::park_child(&handle.controller, barrier).await.is_ok() {
                                // Resume can precede the next ACK or even go straight to CLOSE.
                                progress.state = TransferState::Running;
                                self.record_transfer(&handle, &progress).await;
                            }
                        } else {
                            tokio::select! {
                                _ = handle.controller.wait_if_paused() => {},
                                _ = changes.changed() => {},
                            }
                        }
                        resumed_child = true;
                        receipt.notify_one();
                        latest = progress;
                        last_saved = None;
                        continue;
                    }
                    if let (Some(receipt), None, TransferState::Paused) = (&receipt, folder, progress.state) {
                        // Capture the pause generation before waiting for the history lock.
                        let mut changes = handle.controller.pause_changes();
                        let update = Self::progress_update(&handle, &progress);
                        let cancel = handle.controller.cancel_token();
                        let saved = self.record_transfer(&handle, &progress).await;
                        if handle.controller.is_paused() && !cancel.is_cancelled() {
                            if (saved || (temporary && self.history.is_none())) && !changes.has_changed().unwrap_or(true) {
                                let _ = self.progress_tx.try_send(update);
                            }
                            // A failed save keeps the writer parked without claiming Paused.
                            tokio::select! {
                                _ = changes.changed() => {},
                                _ = cancel.cancelled() => {},
                            }
                        }
                        if !handle.controller.is_paused() && !cancel.is_cancelled() {
                            progress.state = TransferState::Running;
                            self.record_transfer(&handle, &progress).await;
                            self.notify_progress(&handle, &progress);
                        }
                        receipt.notify_one();
                        latest = progress;
                        last_saved = None;
                        continue;
                    }
                    if receipt.is_none() && handle.controller.is_paused() {
                        progress.state = TransferState::Paused;
                        progress.bytes_per_sec = 0;
                    }
                    self.notify_progress(&handle, &progress);
                    let final_ack = resumed_child && progress.total_bytes == Some(progress.bytes_transferred);
                    if progress.state == TransferState::Paused || final_ack
                        || last_saved.is_none_or(|time: std::time::Instant| {
                            time.elapsed() >= std::time::Duration::from_secs(2)
                        })
                    {
                        self.record_transfer(&handle, &progress).await;
                        last_saved = Some(std::time::Instant::now());
                    }
                }
                latest = progress;
            }
            latest
        };
        let (mut result, mut last) = tokio::join!(copy, relay);
        // A successful stream receipt alone does not prove the final file size.
        // In particular, a cross-session move must keep its source on a short write.
        if let Ok(done) = &result {
            let verified = if let Some(plan) = publication {
                plan.verify_staged_file(dest.as_ref(), dest_path, done).await
            } else {
                overwrite::published_file_stat(dest.as_ref(), dest_path).await.and_then(|entry| {
                    overwrite::verify_direct_upload(
                        dest_path,
                        done.total_bytes.unwrap_or(done.bytes_transferred),
                        done.bytes_transferred,
                        &entry,
                    ).map(|_| ())
                })
            };
            if let Err(error) = verified {
                result = Err(error);
            }
        }
        if let (Some(plan),Ok(done))=(publication,result.as_mut()){
            done.dest_path = logical_path.clone();
            if !save_as { done.checkpoint = None; }
            if let Some(cp) = &mut done.checkpoint { cp.dest_path = logical_path.clone(); }
            if handle.transfer_id==plan.id{
                let mut promoting=done.clone();promoting.state=TransferState::Running;promoting.bytes_per_sec=0;
                handle.details.phase = Some("publishing".into());
                let publication = async {
                    if save_as && self.history.is_some() {
                        plan.record_publication(self, &handle, &promoting).await?;
                    } else {
                        self.record_transfer(&handle, &promoting).await;
                    }
                    self.notify_progress(&handle, &promoting);
                    plan.commit(dest.as_ref(),&handle.controller,original_digest).await
                }.await;
                match publication {
                    Ok(warning)=>handle.details.warning=warning,Err(e)=>{last=promoting;result=Err(e);}
                }
            }else{
                let mut staged=done.clone();staged.state=TransferState::Running;staged.bytes_per_sec=0;
                handle.details.phase=Some("publishing".into());
                self.notify_progress(&handle,&staged);self.record_transfer(&handle,&staged).await;
                plan.defer(&handle,done);return result;
            }
        }
        handle.details.phase=None;
        if let Some(stage) = editor_download {
            if let Ok(done) = &mut result {
                done.dest_path = logical_path.clone();
                done.checkpoint = None;
                if let Err(error) = stage.verify() {
                    result = Err(error);
                }
            }
        }
        handle.details.unpublished=temporary || (publication.is_some_and(Replacement::replaces_existing) && result.is_err());
        match &result {
            Ok(done) => last = done.clone(),
            Err(error) => {
                let writer_started = last.state != TransferState::Queued;
                last.state = if matches!(error, TransportError::Cancelled) {
                    TransferState::Cancelled
                } else {
                    TransferState::Failed
                };
                last.error = Some(match error {
                    TransportError::PermissionDenied(detail)
                        if matches!(handle.direction, TransferDirection::Upload | TransferDirection::Download) =>
                    {
                        let direction = if matches!(handle.direction, TransferDirection::Upload) { "upload" } else { "download" };
                        format!("SFTP pipelined {direction} failed: {detail}")
                    }
                    _ => error.to_string(),
                });
                last.bytes_per_sec = 0;
                // A producer can queue more bytes than the destination actually committed.
                if let Some(cp) = last.checkpoint.as_mut().filter(|_| writer_started) {
                    let probe_path = self.staged_probe_path(&transfer_id, dest_path);
                    if let Ok(target) = dest.lstat(&probe_path).await {
                        if target.kind == TransportEntryKind::File && target.size <= cp.offset {
                            cp.offset = target.size;
                        } else {
                            last.checkpoint = None;
                        }
                    } else {
                        last.checkpoint = None;
                    }
                    last.bytes_transferred = last.checkpoint.as_ref().map_or(0, |cp| cp.offset);
                }
            }
        }
        handle.running=false;handle.last_checkpoint=last.checkpoint.clone();
        self.active_transfers.write().insert(transfer_id.clone(),handle.clone());
        // cancel_transfer holds the active map's read lock through cancellation, even during CLOSE.
        if (direct_upload || temporary) && handle.controller.cancel_token().is_cancelled() {
            result = Err(TransportError::Cancelled);
            last.state = TransferState::Cancelled;
            last.error = Some(TransportError::Cancelled.to_string());
            last.bytes_per_sec = 0;
        }
        let saved = self.record_transfer(&handle, &last).await;
        self.notify_progress_reliable(&handle, &last).await;
        self.release_transfer_leases(&transfer_id, &leased_sessions).await;
        if !saved && barrier.is_some() && self.history.is_some() && result.is_ok() {
            return Err(TransportError::Io(format!("Could not save completed {}", SftpTransferDirection::from(direction).stored())));
        }
        if result.is_ok() && handle.details.parent_id.is_none() {
            if let Some(results) = handle.selection.as_ref().and_then(|s| s.upload_results.as_ref()) {
                let mut stats = results.lock();
                stats.file_name = netcatty_sftp_core::path::path_leaf(source_path).map(str::to_owned);
                stats.warnings.extend(handle.details.warning.clone());
            }
        }
        result
    }

    // A paused file must neither own a slot nor block the front of the queue.
    // No streams are open yet, so a queued child can also acknowledge a folder pause.
    pub(super) async fn acquire_file_slot(
        &self,
        handle: &ActiveTransferHandle,
        queued: &TransferProgress,
        parent: Option<&TransferController>,
        barrier: Option<&tokio::sync::watch::Sender<usize>>,
    ) -> Result<TransferSlotGuard, TransportError> {
        // Even a stream without writer receipts (e.g. compressed upload) has a
        // durable queue entry. Report a failed save on that row and allow Retry.
        // Once admitted, the original handle resumes its stream-specific policy.
        let mut queued_handle;
        let handle = if self.history.is_some() && !handle.details.confirm_pause {
            queued_handle = handle.clone();
            queued_handle.details.confirm_pause = true;
            &queued_handle
        } else {
            handle
        };
        let cancel = handle.controller.cancel_token();
        let mut local = handle.controller.pause_changes();
        let mut group = parent.map(TransferController::pause_changes);
        let mut pending: Option<PendingTransferSlot> = None;
        loop {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            let paused = *local.borrow_and_update();
            let parent_paused = group.as_mut().is_some_and(|rx| *rx.borrow_and_update());
            if paused || parent_paused {
                if paused {
                    let progress = TransferProgress { state: TransferState::Paused, ..queued.clone() };
                    let saved = self.record_transfer(handle, &progress).await;
                    if !cancel.is_cancelled() && !local.has_changed().unwrap_or(true)
                        && (saved || self.history.is_none())
                    {
                        let mut update = Self::progress_update(handle, &progress);
                        update.pause_guard = Some(local.clone());
                        let _ = self.progress_tx.try_send(update);
                    }
                }
                // The parent owns its own durable pause confirmation. Keep listening
                // to both generations, including resume immediately followed by pause.
                if let Some(tx) = barrier { tx.send_modify(|n| *n += 1); }
                tokio::select! {
                    _ = cancel.cancelled() => {},
                    _ = local.changed() => {},
                    _ = parent_pause_changed(&mut group) => {},
                }
                if let Some(tx) = barrier { tx.send_modify(|n| *n -= 1); }
                continue;
            }
            self.record_transfer(handle, queued).await;
            if handle.controller.is_paused() || cancel.is_cancelled() { continue; }
            let ticket = match &mut pending {
                Some(ticket) => { ticket.resume(); ticket }
                None => pending.insert(self.concurrency_gate.enqueue_transfer(
                    &queued.transfer_id, &handle.source_fs_key, &handle.dest_fs_key,
                )),
            };
            self.notify_progress(handle, queued);
            {
                let admission = ticket.wait_for_slot(&cancel);
                tokio::pin!(admission);
                // A redundant Resume must not move this file to the back of the queue.
                while !handle.controller.is_paused() {
                    tokio::select! {
                        biased;
                        _ = local.changed() => {},
                        _ = parent_pause_changed(&mut group) => {},
                        result = &mut admission => {
                            if !handle.controller.is_paused() { return result; }
                            break;
                        }
                    }
                }
            }
            ticket.park();
        }
    }

    pub(super) async fn record_transfer(&self, handle: &ActiveTransferHandle, progress: &TransferProgress) -> bool {
        let Some(history) = self.history.clone() else {
            return false;
        };
        // Closing the source is an interruption, not an explicit cancellation.
        // Preserve the durable contiguous checkpoint. Packed streams cannot resume.
        if self.window_closed.is_cancelled() && !handle.details.packed_download()
            && !matches!(progress.state, TransferState::Completed) && handle.details.warning.is_none() {
            return false;
        }
        let task = history::record(handle, progress);
        let pause = (progress.state == TransferState::Paused)
            .then(|| handle.controller.clone());
        // Capture the control generation before the blocking save. If a folder
        // is waiting on a child checkpoint, its parent owns the retry button.
        let pending = pause.as_ref().filter(|_| handle.details.confirm_pause).and_then(|control| {
            if let Some(parent) = handle.details.parent_id.as_ref() {
                let active = self.active_transfers.read();
                let root = active.get(parent)?;
                if root.controller.is_paused() {
                    return Some((parent.clone(), root.controller.pause_changes()));
                }
            }
            Some((progress.transfer_id.clone(), control.pause_changes()))
        });
        let images = handle.selection.as_ref().and_then(|s| s.upload_results.as_ref())
            .and_then(|results| results.lock().images.upgrade());
        let failure = match tokio::task::spawn_blocking(move || history.save_selection(task, pause, images)).await {
            Ok(Ok(())) => return true,
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
        };
        if let Some((id, guard)) = pending {
            if *guard.borrow() && !guard.has_changed().unwrap_or(true) && !handle.controller.cancel_token().is_cancelled() {
                let mut update = Self::progress_update(handle, progress);
                update.progress.transfer_id = id;
                // Never emit a successful pause receipt for a failed save.
                update.progress.state = TransferState::Running;
                update.pause_guard = Some(guard);
                update.details.pause_failure = Some(failure.clone());
                let _ = self.progress_tx.try_send(update);
            }
        }
        let _ = self
            .event_tx
            .try_send(SftpRuntimeEvent::StatusBanner(failure));
        false
    }

    pub fn with_transfer_history(mut self, profile: Option<&Path>) -> Self {
        if let Some(root) = profile {
            self.concurrency_gate = Arc::new(TransferConcurrencyGate::for_profile(root, self.transfer_concurrency()));
        }
        self.history = profile.map(history::TransferHistory::new);
        self.settings_root = profile.map(Path::to_owned);
        self
    }

    pub fn restored_items(&self) -> Result<Vec<SftpTransferItem>, TransportError> {
        self.history.as_ref().map_or(Ok(Vec::new()), |h| h.items())
    }

    pub fn clear_transfer_history(&self, ids: &[String]) -> Result<(), TransportError> {
        self.clear_queue_history(ids, &Default::default())
    }

    pub(crate) fn clear_queue_history(
        &self, ids: &[String], dismissed: &std::collections::HashSet<String>,
    ) -> Result<(), TransportError> {
        if let Some(history) = &self.history {
            history.clear(ids, dismissed)?;
        }
        self.release_retired_transfers(ids);
        Ok(())
    }

    pub(crate) fn release_retired_transfers(&self, ids: &[String]) {
        let mut active = self.active_transfers.write();
        for id in ids {
            if !active.get(id).is_some_and(|handle| handle.running) {
                active.remove(id);
                self.control_epochs.forget(id);
            }
        }
    }

    pub(super) fn progress_update(handle: &ActiveTransferHandle, progress: &TransferProgress) -> LiveTransferUpdate {
        LiveTransferUpdate {
            pause_guard: (progress.state == TransferState::Paused)
                .then(|| handle.controller.pause_changes()),
            progress: progress.clone(),
            source_label: handle.source_label.clone(),
            target_label: handle.target_label.clone(),
            details: TransferDetails {
                target_connection_id: Some(handle.dest_fs_key.clone()),
                ..handle.details.clone()
            },
        }
    }

    pub(super) fn notify_progress(&self, handle: &ActiveTransferHandle, progress: &TransferProgress) {
        self.ingest_live_progress(handle, progress);
        let _ = self.progress_tx.try_send(Self::progress_update(handle, progress));
    }

    /// Reliably deliver terminal (`Completed`/`Failed`/`Cancelled`) and `Paused`
    /// progress updates without lossy `try_send` (`11c2-076`).
    pub(super) async fn notify_progress_reliable(
        &self,
        handle: &ActiveTransferHandle,
        progress: &TransferProgress,
    ) {
        self.ingest_live_progress(handle, progress);
        let _ = self
            .progress_tx
            .send(Self::progress_update(handle, progress))
            .await;
    }

    pub(crate) fn interrupt_window_transfers(&self) {
        self.window_closed.cancel();
        for attempt in self.pending_retries.read().values() { attempt.cancel.cancel(); }
        for handle in self.active_transfers.read().values().filter(|h| h.running) {
            handle.controller.cancel();
        }
    }

    pub fn prioritize_transfer(&self, transfer_id: &str) -> bool {
        self.concurrency_gate.prioritize(transfer_id)
    }

    pub fn pause_transfer(&self, transfer_id: &str) -> bool {
        if self.active_transfers.read().get(transfer_id).is_some_and(|h| h.details.packed_download()) {
            return false;
        }
        let _epoch = self.control_epochs.bump_epoch(transfer_id);
        self.control_epochs.latch_pause(transfer_id);
        if let Some(h) = self
            .active_transfers
            .read()
            .get(transfer_id)
            .filter(|h| h.running)
        {
            h.controller.pause();
            return true;
        }
        false
    }

    pub fn resume_transfer(&self, transfer_id: &str) -> bool {
        let active = self.active_transfers.read();
        if active.get(transfer_id).is_some_and(|h| h.details.packed_download()) {
            return false;
        }
        let _epoch = self.control_epochs.bump_epoch(transfer_id);
        self.control_epochs.release_pause(transfer_id);
        if let Some(h) = active.get(transfer_id).filter(|h| h.running) {
            // Resume the directory walk and its parked streams as one operation.
            // Clear individual pauses first so no child is stranded on its own gate.
            if h.details.is_directory {
                for child in active.values().filter(|child| {
                    child.running && child.details.parent_id.as_deref() == Some(transfer_id)
                        && self.control_epochs.is_pause_latched(&child.transfer_id)
                }) {
                    self.control_epochs.bump_epoch(&child.transfer_id);
                    self.control_epochs.release_pause(&child.transfer_id);
                    child.controller.resume();
                }
            }
            h.controller.resume();
            return true;
        }
        false
    }

    pub fn cancel_transfer(&self, transfer_id: &str) -> bool {
        self.cancel_selection_transfer(transfer_id, false)
    }

    pub(crate) fn cancel_selection_transfer(&self, transfer_id: &str, all: bool) -> bool {
        let transfers = self.active_transfers.read();
        let running = transfers.get(transfer_id).filter(|h| h.running);
        let mut state = running.and_then(|h| h.publication_state.as_ref()).map(|s| s.lock());
        if matches!(
            state.as_deref(),
            Some(
                overwrite::PublicationState::Committing
                    | overwrite::PublicationState::Published
                    | overwrite::PublicationState::RecoveryRequired
            )
        ) {
            return false;
        }
        let accepted = || {
            self.control_epochs.bump_epoch(transfer_id);
            self.control_epochs.mark_cancelled(transfer_id);
            true
        };
        if let Some(h) = running {
            if let Some(history)=&self.history {
                if history.mark_cancelled(transfer_id).is_err() { return false; }
            }
            if let Some(phase)=state.as_deref_mut(){*phase=overwrite::PublicationState::Cancelled;}
            if let Some(selection) = &h.selection {
                if all {
                    selection.batch.cancel();
                } else if h.details.parent_id.is_none() || h.publication_state.is_some() {
                    // A regular folder child has its own cancellation token.
                    // The selection member belongs to its entire directory.
                    selection.member.cancel();
                }
            }
            h.controller.cancel();
            return accepted();
        }
        // Hold the active map's read lock through cancellation: a pending
        // transfer cannot start publishing between lookup and notification.
        if let Some(attempt) = self.pending_retries.read().get(transfer_id) {
            if let Some(history) = &self.history {
                let result = if attempt.task_guard.is_some() {
                    history.mark_cancelled(transfer_id)
                } else {
                    history.cancel_interrupted(transfer_id)
                };
                if result.is_err() { return false; }
            }
            attempt.cancel.cancel();
            return accepted();
        }
        self.history
            .as_ref()
            .and_then(|h| {
                // A reconnect or conflict can own the retry before any writer exists.
                let _claim = h.acquire_task(&format!("retry:{transfer_id}")).ok()?;
                h.cancel_interrupted(transfer_id).ok()
            })
            .unwrap_or(false) && accepted()
    }

    pub(super) async fn retry_transfer_inner(
        &self, transfer_id: &str, cancel: &CancellationToken, restart: bool,
    ) -> Result<(), TransportError> {
        let check_publication = |warning: Option<&str>| {
            if crate::chrome::sftp::publication_unknown(warning) {
                return Err(TransportError::Io("Publication outcome unknown. Check the destination before starting a new transfer.".into()));
            }
            Ok(())
        };
        // A dedicated resume normally needs no UI. Only request a panel when
        // the original endpoint cannot be resolved, never on a fingerprint mismatch.
        let request_panel = |err: &TransportError| {
            if !restart && !cancel.is_cancelled() && matches!(err, TransportError::Io(msg) if msg == RECONNECT_ENDPOINTS) {
                let _ = self.event_tx.try_send(SftpRuntimeEvent::OpenResumePanel(transfer_id.to_owned()));
            }
        };
        let mut cold_start = false;
        let live = self.active_transfers.read().get(transfer_id).cloned();
        let (prev, _dedicated_guard) = if let Some(mut previous) = live {
            if previous.running {return Err(TransportError::Io("Transfer is already running".into()));}
            check_publication(previous.details.warning.as_deref())?;
            if previous.details.packed_download() { return Err(TransportError::Io("Start a new packed download.".into())); }
            if previous.details.unpublished{return Err(TransportError::Io("Restart the replacement from the original destination.".into()));}
            let (src, dst, guard) = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                result = self.ensure_resume_endpoints(
                    transfer_id,
                    &previous.source_fs_key,
                    &previous.dest_fs_key,
                    previous.details.source_host_id.as_deref(),
                    previous.details.target_host_id.as_deref(),
                    &previous.endpoint_fingerprint,
                ) => result.inspect_err(request_panel)?,
            };
            if cancel.is_cancelled() { return Err(TransportError::Cancelled); }
            if previous.details.is_directory {
                return self.resume_folder(transfer_id,&src,&dst,&previous.source_path,&previous.dest_path).await.map(|_| ());
            }
            previous.source_fs_key = src;
            previous.dest_fs_key = dst;
            (previous, guard)
        } else {
            let history = self
                .history
                .as_ref()
                .ok_or_else(|| TransportError::Io("No transfer history".into()))?;
            let task = history
                .recoverable(transfer_id)?
                .ok_or_else(|| TransportError::Io("No recoverable transfer found".into()))?;
            check_publication(task.warning.as_deref())?;
            if task.control_kind == Some(crate::chrome::sftp::transfer_center::TransferControlKind::PackedDownload)
                || (task.retryable == Some(false) && (restart || task.checkpoint_bytes.unwrap_or(0) == 0))
            {
                return Err(TransportError::Io("This transfer cannot be retried. Start a new transfer.".into()));
            }
            if task.resumable==Some(false){return Err(TransportError::Io("Restart the replacement from the original destination.".into()));}
            let fingerprint = task.target_connection_key.clone().ok_or_else(|| {
                TransportError::Io(
                    RECONNECT_ENDPOINTS.into(),
                )
            })?;
            use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
            let interrupted = matches!(task.status, Status::Interrupted | Status::Attention);
            let attention = async |message: &str| {
                let row = history.resume_attention(&task, message.into(), false)?;
                self.event_tx
                    .send(SftpRuntimeEvent::RetryRowRefreshed(Box::new(row)))
                    .await
                    .map_err(|_| TransportError::Cancelled)
            };
            let endpoints = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                result = self.ensure_resume_endpoints(
                    transfer_id,
                    &task.source_connection_id,
                    &task.target_connection_id,
                    task.source_host_id.as_deref(),
                    task.target_host_id.as_deref(),
                    &fingerprint,
                ) => result.inspect_err(request_panel),
            };
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            // A dropped connection prompt also returns Cancelled, without a user stop.
            let (source_fs_key, dest_fs_key, guard) = match endpoints {
                Err(TransportError::Cancelled) => {
                    let message = "Reconnect failed. Check host credentials and retry.";
                    if interrupted {
                        return attention(message).await;
                    }
                    return Err(TransportError::Io(message.into()));
                }
                // The server error can include private connection details. Save only the stage.
                Err(TransportError::Unsupported(_)) if interrupted => {
                    return attention("File transfer service unavailable. Reconnect and retry.").await;
                }
                Err(TransportError::Io(_)) if interrupted => {
                    return attention("Could not reconnect to the original endpoints. Retry.").await;
                }
                result => result?,
            };
            if task.is_directory {
                return self.resume_folder(transfer_id,&source_fs_key,&dest_fs_key,&task.source_path,&task.target_path).await.map(|_| ());
            }
            let offset = task.checkpoint_bytes.unwrap_or(0);
            let mut restart_failed = (restart || offset == 0) && task.status == Status::Failed;
            if interrupted && task.parent_task_id.is_none() && !restart {
                match self.plan_source_resume(&task, &source_fs_key, cancel).await? {
                    ResumePlan::Continue => {}
                    ResumePlan::Restart => restart_failed = true,
                    ResumePlan::Attention(message) => {
                        let row = history.resume_attention(&task, message.into(), true)?;
                        return self.event_tx.send(SftpRuntimeEvent::RetryRowRefreshed(Box::new(row)))
                            .await.map_err(|_| TransportError::Cancelled);
                    }
                }
            }
            // With no receipt we can restart only at a missing target. Publish
            // through an exclusive sibling so a racing create cannot be lost.
            if interrupted && !restart_failed && !restart && offset == 0 && task.parent_task_id.is_none()
                && !task.id.starts_with("saveas-v2-") && task.transferred_bytes == 0
            {
                let target = self.session(&dest_fs_key)?;
                cold_start = tokio::select! {
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    result = target.lstat(&task.target_path) => matches!(result, Err(TransportError::NotFound(_))),
                };
            }
            if !restart_failed && !cold_start && (offset == 0 || task.source_last_modified.is_none())
                && !(offset == 0 && task.id.starts_with("saveas-v2-")) {
                let message = "No verified partial file is available for this transfer";
                // Failed with no checkpoint would turn the next Resume into a fresh upload.
                if task.parent_task_id.is_none() && interrupted {
                    return attention(message).await;
                }
                return Err(TransportError::Io(message.into()));
            }
            let cp = TransferCheckpoint {
                endpoint_fingerprint: fingerprint.clone(),
                source_path: task.source_path.clone(),
                dest_path: task.target_path.clone(),
                offset,
                expected_size: (task.total_bytes > 0 || (cold_start && task.checkpoint_bytes == Some(0)
                    && task.source_last_modified.is_some_and(|time| time != 0)
                    && self.active_protocol(&source_fs_key) != Some(ActiveFileProtocol::Scp)))
                    .then_some(task.total_bytes),
                modified_ms: task.source_last_modified.and_then(|v| v.try_into().ok()),
            };
            (
                ActiveTransferHandle {
                    selection: None,
                    transfer_id: task.id,
                    direction: transfer_direction(&source_fs_key, &dest_fs_key),
                    source_fs_key,
                    dest_fs_key,
                    source_path: task.source_path,
                    dest_path: task.target_path,
                    source_label: task.source_host_label.unwrap_or_default(),
                    target_label: task.target_host_label.unwrap_or_default(),
                    endpoint_fingerprint: fingerprint,
                    controller: TransferController::new(),
                    publication_state:None,
                    running: false,
                    details: TransferDetails { parent_id: task.parent_task_id, start_time: task.start_time, source_host_id: task.source_host_id, target_host_id: task.target_host_id, ..Default::default()},
                    last_checkpoint: (!restart_failed).then_some(cp),
                },
                guard,
            )
        };
        if let Some(attempt) = self.pending_retries.write().get_mut(transfer_id) {
            attempt.parent_id = prev.details.parent_id.clone();
        }
        if prev.transfer_id.starts_with("saveas-v2-") && prev.dest_fs_key == LOCAL_FS_KEY {
            let cp = if restart { None } else { prev.last_checkpoint.as_ref() };
            return self.save_as_download(&prev.source_fs_key, &prev.source_path, &prev.dest_path,
                &prev.source_label, Some((&prev.transfer_id, cp))).await.map(|_| ());
        }
        if restart
            || (!self.has_s2s_resume(&prev.transfer_id)
                && prev
                    .last_checkpoint
                    .as_ref()
                    .is_none_or(|checkpoint| checkpoint.offset == 0))
        {
            return self.restart_failed_file(&prev, cancel, cold_start).await;
        }
        let cp_offset = prev.last_checkpoint.as_ref().map_or(0, |c| c.offset);
        if self.should_retry_staged(
            &prev.transfer_id,
            None,
            cp_offset,
            prev.details.is_directory,
            prev.details.background,
        ) {
            return self
                .transfer_file_staged(
                    prev.transfer_id,
                    &prev.source_fs_key,
                    &prev.dest_fs_key,
                    &prev.source_path,
                    &prev.dest_path,
                    &prev.source_label,
                    &prev.target_label,
                    prev.last_checkpoint.as_ref(),
                )
                .await
                .map(|_| ());
        }
        self.transfer_file(
            prev.transfer_id,
            &prev.source_fs_key,
            &prev.dest_fs_key,
            &prev.source_path,
            &prev.dest_path,
            &prev.source_label,
            &prev.target_label,
            prev.last_checkpoint.as_ref(),
        )
        .await.map(|_| ())
    }

    pub(super) async fn resume_folder(&self,id:&str,src:&str,dst:&str,source_path:&str,target_path:&str)->Result<TransferProgress,TransportError>{
        // Old staging records do not retain the user's final destination or the original snapshot.
        if file_name(target_path)
            .and_then(|n|n.strip_prefix(".netcatty-incoming-")).is_some_and(|suffix|uuid::Uuid::parse_str(suffix).is_ok()) {
            return Err(TransportError::Io("Restart this replacement from the original destination.".into()));
        }
        self.run_folder_copy(src,dst,source_path,target_path,false,Some(id)).await
    }

}
