use super::*;
#[path = "local_scan.rs"]
mod local_scan;

enum ChildOutcome {
    Completed,
    CancelledIndividually,
}

/// A listing's placeholder zero does not establish that either file is empty.
/// All adapters supply milliseconds, including for dates early in 1970.
pub(super) fn unchanged_file_size(
    source: &TransportSftpEntry,
    source_size: Option<u64>,
    target: &TransportSftpEntry,
    target_size: Option<u64>,
) -> Option<u64> {
    let size = source_size?;
    (source.kind == TransportEntryKind::File
        && target.kind == TransportEntryKind::File
        && target_size == Some(size)
        && source.modified_ms / 1000 > 0
        && source.modified_ms / 1000 == target.modified_ms / 1000)
        .then_some(size)
}

impl LiveSftpController {
    pub(in crate::runtime::sftp_runtime) async fn start_folder_copy(
        &self,
        src_fs: &str,
        dst_fs: &str,
        src_dir: &str,
        dst_dir: &str,
        merge_existing: bool,
        start: FolderStart<'_>,
    ) -> Result<TransferProgress, TransportError> {
        // A conflict already owns a queue row, but has no checkpoint to restore.
        let ordinary_download = matches!(start, FolderStart::OrdinaryDownload);
        let (task_id, resume_id, publication) = match start {
            FolderStart::New | FolderStart::OrdinaryDownload => (None, None, None),
            FolderStart::Conflict(id) => (Some(id), None, None),
            FolderStart::Resume(id) => (Some(id), Some(id), None),
            FolderStart::Replace(plan) => (Some(plan.id.as_str()), None, Some(plan)),
        };
        let (_, _, use_compressed_upload, use_packed_download) = self.folder_settings();
        let can_fast_path = resume_id.is_none() && publication.is_none() && !merge_existing;

        let src_leaf = file_name(src_dir).unwrap_or_default();
        let dst_leaf = file_name(dst_dir).unwrap_or_default();
        if task_id.is_none() && can_fast_path && !src_leaf.is_empty() && src_leaf == dst_leaf {
            if src_fs == LOCAL_FS_KEY && dst_fs != LOCAL_FS_KEY && use_compressed_upload {
                let dst_parent = parent_posix_path(dst_dir);
                if let Ok(dst_sess) = self.session(dst_fs) {
                    if let Some(conn) = dst_sess.ssh_connection() {
                        if !conn.is_single_channel()
                            && self.session_protocols.read().get(dst_fs)
                                != Some(&ActiveFileProtocol::Scp)
                            && self
                                .cached_remote_tar_available(
                                    dst_fs,
                                    &conn,
                                    &CancellationToken::new(),
                                )
                                .await
                                .unwrap_or(false)
                        {
                            match self
                                .upload_folder_compressed(
                                    dst_fs,
                                    Path::new(src_dir),
                                    &dst_parent,
                                    None,
                                )
                                .await
                            {
                                Ok(progress) => return Ok(progress),
                                Err(TransportError::Unsupported(_)) => {}
                                Err(err) => return Err(err),
                            }
                        }
                    }
                }
            } else if src_fs != LOCAL_FS_KEY && dst_fs == LOCAL_FS_KEY && use_packed_download && !ordinary_download
                && self.session(src_fs)?.lstat(src_dir).await?.kind == TransportEntryKind::Directory
            {
                let src_parent = parent_posix_path(src_dir);
                if let Some(local_parent) = Path::new(dst_dir).parent() {
                    if src_parent.starts_with('/') {
                        let packed_id = format!("packed-{}", uuid::Uuid::new_v4());
                        match self
                            .download_packed_selection(
                                src_fs,
                                &src_parent,
                                &[src_leaf.to_owned()],
                                local_parent,
                                Some(&packed_id),
                            )
                            .await
                        {
                            Ok(PackedDownloadOutcome::Completed { bytes }) => {
                                return Ok(TransferProgress {
                                    transfer_id: packed_id,
                                    direction: TransferDirection::Download,
                                    state: TransferState::Completed,
                                    source_path: src_dir.into(),
                                    dest_path: dst_dir.into(),
                                    bytes_transferred: bytes,
                                    total_bytes: Some(bytes),
                                    bytes_per_sec: 0,
                                    error: None,
                                    checkpoint: None,
                                });
                            }
                            Ok(PackedDownloadOutcome::Unsupported) => {}
                            Ok(PackedDownloadOutcome::Conflict) => {
                                return Err(TransportError::Io(format!(
                                    "Another entry already exists at {dst_dir}."
                                )));
                            }
                            Ok(PackedDownloadOutcome::Cancelled) => {
                                return Err(TransportError::Cancelled);
                            }
                            Err(err) => return Err(err),
                        }
                    }
                }
            }
        }

        let id = task_id.map(str::to_owned)
            .unwrap_or_else(|| format!("folder-{}", uuid::Uuid::new_v4()));
        let control = self.pending_retries.read().get(&id)
            .map(|attempt| TransferController::with_cancellation(attempt.cancel.clone()))
            .unwrap_or_else(TransferController::new);
        let mut handle = ActiveTransferHandle {
            selection: SelectionControl::current(),
            transfer_id: id.clone(),
            direction: transfer_direction(src_fs, dst_fs),
            source_fs_key: src_fs.into(),
            dest_fs_key: dst_fs.into(),
            source_path: src_dir.into(),
            dest_path: publication.map_or_else(|| dst_dir.into(), |p| p.final_path().into()),
            source_label: publication.map_or_else(|| src_fs.into(), |p| p.source_label.clone()),
            target_label: publication.map_or_else(|| dst_fs.into(), |p| p.target_label.clone()),
            controller: control.clone(),
            publication_state: publication.map(Replacement::publication_state),
            details: TransferDetails {
                confirm_pause: publication.is_none() && match transfer_direction(src_fs, dst_fs) {
                    TransferDirection::Upload => self.session(dst_fs)?.pipelined_writer().is_some(),
                    TransferDirection::Download => self.session(src_fs)?.pipelined_writer().is_some()
                        && self.session(dst_fs)?.local_writer().is_some(),
                    _ => false,
                },
                unpublished: publication.is_some(),
                source_host_id: transfer_host_id(src_fs),
                target_host_id: transfer_host_id(dst_fs),
                is_directory: true,
                progress_mode: Some("files".into()),
                phase: Some("scanning".into()),
                start_time: history::now(),
                ..Default::default()
            },
            endpoint_fingerprint: transfer_endpoint_fingerprint(
                &self.fingerprints.read(),
                src_fs,
                dst_fs,
            ),
            running: true,
            last_checkpoint: None,
        };
        let _guard = self.acquire_transfer_task(&id)?;
        let mut previous = HashMap::new();
        if let Some(id) = resume_id {
            let history = self
                .history
                .as_ref()
                .ok_or_else(|| TransportError::Io("No folder transfer history".into()))?;
            let (parent, children) = history.folder_snapshot(id)?;
            for task in children {
                let paths = (task.source_path.clone(), task.target_path.clone());
                if previous.insert(paths, task).is_some() {
                    return Err(TransportError::Io(
                        "More than one saved child identifies the same file.".into(),
                    ));
                }
            }
            if let Some(parent) = parent {
                self.restore_directory_manifest(&handle, &parent, &mut previous).await?;
            }
        }
        {
            let mut active = self.active_transfers.write();
            if self.window_closed.is_cancelled() { return Err(TransportError::Cancelled); }
            if control.cancel_token().is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if active.get(&id).is_some_and(|old| old.running) {
                return Err(TransportError::Io(
                    "Another transfer is already running.".into(),
                ));
            }
            admission::check_targets(&active, &handle)?;
            active.insert(id.clone(), handle.clone());
        }
        let leased_sessions = self.acquire_transfer_leases(&id, src_fs, dst_fs);
        let mut progress = TransferProgress {
            transfer_id: id.clone(),
            direction: handle.direction,
            state: TransferState::Running,
            source_path: src_dir.into(),
            dest_path: publication.map_or_else(|| dst_dir.into(), |p| p.final_path().into()),
            bytes_transferred: 0,
            total_bytes: None,
            bytes_per_sec: 0,
            error: None,
            checkpoint: None,
        };
        self.publish_folder(&handle, &progress).await;
        let mut result = async {
            self.guard_folder_destination(src_fs, dst_fs, src_dir, dst_dir).await?;
            if can_fast_path
                && src_fs != LOCAL_FS_KEY
                && dst_fs != LOCAL_FS_KEY
                && self.endpoint_identity(src_fs) == self.endpoint_identity(dst_fs)
            {
                if let (Ok(s_sess), Ok(_d_sess)) = (self.session(src_fs), self.session(dst_fs)) {
                    if let Some(conn) = s_sess.ssh_connection() {
                        if same_host_copy_directory(
                            &conn,
                            src_dir,
                            dst_dir,
                            handle.controller.cancel_token(),
                        )
                        .await?
                        {
                            return Ok(());
                        }
                    }
                }
            }
            self.copy_folder_entries(
                &mut handle,
                &mut progress,
                merge_existing,
                resume_id.is_some(),
                previous,
                publication,
                dst_dir,
            ).await
        }.await;
        if let Some(plan) = publication {
            if result.is_ok() {
                handle.details.phase = Some("publishing".into());
                self.publish_folder(&handle, &progress).await;
                match self.session(dst_fs) {
                    Ok(fs) => match plan.commit(fs.as_ref(), &handle.controller, None).await {
                        Ok(w) => handle.details.warning = w,
                        Err(e) => result = Err(e),
                    },
                    Err(e) => result = Err(e),
                }
            }
            plan.finish_children(self, &result).await;
        }
        progress.state = match &result {
            Ok(()) => TransferState::Completed,
            Err(TransportError::Cancelled) => TransferState::Cancelled,
            Err(error) => {
                progress.error = Some(error.to_string());
                TransferState::Failed
            }
        };
        if let Some(results) = handle.selection.as_ref().and_then(|s| s.upload_results.as_ref()) {
            let mut stats = results.lock();
            if result.is_ok() {
                stats.completed_roots += 1;
                stats.warnings.extend(handle.details.warning.clone());
            }
            // Failed staged replacements do not publish any of their children.
            if result.is_ok() || publication.is_none() {
                stats.files += progress.bytes_transferred as usize;
            }
        }
        handle.details.unpublished = publication.is_some() && result.is_err();
        handle.running = false;
        handle.details.phase = None;
        self.active_transfers.write().insert(id.clone(), handle.clone());
        self.publish_folder(&handle, &progress).await;
        self.release_transfer_leases(&id, &leased_sessions).await;
        result.map(|()| progress)
    }

    pub(super) async fn publish_folder(&self, handle: &ActiveTransferHandle, progress: &TransferProgress) {
        self.record_transfer(handle, progress).await;
        self.notify_progress(handle, progress);
    }

    pub(super) async fn notify_folder_progress(
        &self,
        handle: &ActiveTransferHandle,
        progress: &TransferProgress,
        last_saved: &mut std::time::Instant,
    ) {
        // Capture the pause generation before waiting for the history lock.
        // A resume followed by a second pause invalidates this first tick.
        let update = Self::progress_update(handle, progress);
        if last_saved.elapsed() >= std::time::Duration::from_secs(2) {
            self.record_transfer(handle, progress).await;
            *last_saved = std::time::Instant::now();
        }
        let _ = self.progress_tx.try_send(update);
    }

    pub(super) async fn confirm_folder_pause(&self, handle: &ActiveTransferHandle, progress: &TransferProgress) {
        let cancel = handle.controller.cancel_token();
        let mut changes = handle.controller.pause_changes();
        while *changes.borrow_and_update() && !cancel.is_cancelled() {
            let mut snapshot = progress.clone();
            snapshot.state = TransferState::Paused;
            if self.record_transfer(handle, &snapshot).await
                && !cancel.is_cancelled() && matches!(changes.has_changed(), Ok(false))
            {
                let _ = self.progress_tx.try_send(LiveTransferUpdate {
                    pause_guard: Some(changes.clone()),
                    progress: snapshot,
                    source_label: handle.source_label.clone(),
                    target_label: handle.target_label.clone(),
                    details: handle.details.clone(),
                });
            }
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = changes.changed() => {},
            }
        }
        if !cancel.is_cancelled() {
            self.publish_folder(handle, progress).await;
        }
    }

    pub(super) async fn copy_folder_entries(
        &self,
        handle: &mut ActiveTransferHandle,
        progress: &mut TransferProgress,
        merge_existing: bool,
        restoring: bool,
        mut previous: HashMap<(String, String), PersistedTransferTask>,
        publication: Option<&Replacement>,
        write_dir: &str,
    ) -> Result<(), TransportError> {
        let (src_fs, dst_fs) = (handle.source_fs_key.as_str(), handle.dest_fs_key.as_str());
        let control = handle.controller.clone();
        let parent_id = handle.transfer_id.clone();
        let (parked_tx, mut parked) = watch::channel(0usize);
        let barrier = handle.details.confirm_pause.then_some(&parked_tx);
        let mut changes = control.pause_changes();
        let cancel = control.cancel_token();
        let src_sess = self.session(src_fs)?;
        let dst_sess = self.session(dst_fs)?;
        let (limit, skip_unchanged) = self
            .settings_root
            .as_ref()
            .and_then(|root| SettingsRuntime::open_in_dir(root.clone()).ok())
            .map_or(
                (AppSettings::DEFAULT_FOLDER_TRANSFER_CONCURRENCY, true),
                |runtime| {
                    let settings = runtime.settings();
                    (
                        settings.folder_transfer_concurrency(),
                        settings.sftp_skip_unchanged,
                    )
                },
            );
        let concurrency = usize::from(limit);
        let skip_unchanged =
            skip_unchanged && merge_existing && !handle.dest_path.contains(".netcatty-");
        if let Some(plan) = publication {
            plan.create_directory_stage(&dst_sess, write_dir).await?;
        } else {
            Self::prepare_copy_dir(dst_sess.as_ref(), write_dir, merge_existing || restoring).await?;
        }
        let mut directories = Vec::new();
        let mut files: std::collections::VecDeque<(String, String)> =
            std::collections::VecDeque::new();
        let upload = handle.selection.as_ref().and_then(|s| s.upload_results.clone());
        let mut local = if src_fs == LOCAL_FS_KEY {
            let progressive = upload.is_some() && !restoring && publication.is_none();
            Some(local_scan::LocalScan::start(PathBuf::from(&handle.source_path), &cancel, progressive))
        } else {
            directories.push((handle.source_path.clone(), write_dir.to_owned()));
            None
        };
        let mut single_name = None;
        let mut discovered = 0usize;
        let mut listing = None;
        let mut active = FuturesUnordered::new();
        let mut last_saved = std::time::Instant::now();
        let mut failure = None;
        let mut cancelled_child = false;
        loop {
            // All directories in one folder share a limit. Already claimed siblings
            // finish publishing their own result before the parent releases its lease.
            while failure.is_none() && active.len() < concurrency {
                if cancel.is_cancelled() {
                    failure = Some(TransportError::Cancelled);
                    break;
                }
                if control.is_paused() && (barrier.is_some() || !active.is_empty()) {
                    break;
                }
                if barrier.is_none() {
                    if let Err(error) = control.wait_if_paused().await {
                        failure = Some(error);
                        break;
                    }
                }
                if let Some((source, target)) = files.pop_front() {
                    if handle.details.phase.as_deref() != Some("transferring") {
                        handle.details.phase = Some("transferring".into());
                        if src_fs == LOCAL_FS_KEY {
                            self.publish_folder(handle, progress).await;
                            last_saved = std::time::Instant::now();
                        } else {
                            self.notify_folder_progress(handle, progress, &mut last_saved)
                                .await;
                        }
                    }
                    if barrier.is_some() && (control.is_paused() || cancel.is_cancelled()) {
                        files.push_front((source, target));
                        break;
                    }
                    let old = previous.remove(&(source.clone(), target.clone()));
                    active.push(self.copy_folder_file(
                        src_fs,
                        dst_fs,
                        source,
                        target,
                        merge_existing,
                        &parent_id,
                        &control,
                        barrier,
                        old,
                        skip_unchanged,
                        publication,
                    ));
                    continue;
                }
                if let Some(scan) = local.as_mut() {
                    // Finish polling already admitted files before waiting for
                    // another scan batch or provisioning its subdirectories.
                    if !active.is_empty() { break; }
                    let batch = tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                        _ = changes.changed(), if barrier.is_some() => break,
                        next = scan.next() => next?,
                    };
                    let Some(batch) = batch else {
                        if discovered == 1 {
                            if let Some(results) = &upload {
                                results.lock().file_name = single_name.take();
                            }
                        }
                        local = None;
                        break;
                    };
                    handle.details.phase = Some("scanning".into());
                    let count = batch.iter().filter(|entry| !entry.is_dir).count();
                    discovered += count;
                    *progress.total_bytes.get_or_insert(0) += count as u64;
                    for entry in batch {
                        if barrier.is_some() {
                            if control.is_paused() { self.confirm_folder_pause(handle, progress).await; }
                            if cancel.is_cancelled() { return Err(TransportError::Cancelled); }
                        } else {
                            control.wait_if_paused().await?;
                        }
                        let target = netcatty_transport::sftp::transfer_paths::join_transfer_target_path(
                            write_dir, &entry.relative_path,
                        ).map_err(TransportError::Protocol)?;
                        if entry.is_dir {
                            Self::prepare_copy_dir(dst_sess.as_ref(), &target, merge_existing || restoring).await?;
                        } else {
                            if discovered == 1 && upload.is_some() {
                                single_name = Path::new(&handle.source_path).parent()
                                    .and_then(|parent| entry.local_path.strip_prefix(parent).ok())
                                    .map(|name| name.to_string_lossy().into_owned());
                            }
                            files.push_back((entry.local_path.to_string_lossy().into_owned(), target));
                        }
                    }
                    self.notify_folder_progress(handle, progress, &mut last_saved).await;
                    continue;
                }
                if listing.is_none() {
                    let Some((source, target)) = directories.pop() else {
                        break;
                    };
                    handle.details.phase = Some("scanning".into());
                    let session = &src_sess;
                    listing = Some(Box::pin(async move {
                        let entries = session.list(&source).await;
                        (source, target, entries)
                    }));
                }
                // Keep the same directory handle across a pause. The outer loop
                // polls claimed children until they have all parked.
                let (source, target, entries) = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        failure = Some(TransportError::Cancelled);
                        break;
                    }
                    _ = changes.changed(), if barrier.is_some() => break,
                    result = listing.as_mut().unwrap() => result,
                };
                listing = None;
                let listed = async {
                    for entry in entries? {
                        let s_path = Self::entry_path(&source, &entry.name)?;
                        let d_path = join_transfer_entry(&target, &entry.name).map_err(TransportError::Protocol)?;
                        if entry.kind == TransportEntryKind::Directory {
                            Self::prepare_copy_dir(
                                dst_sess.as_ref(),
                                &d_path,
                                merge_existing || restoring,
                            )
                            .await?;
                            directories.push((s_path, d_path));
                        } else {
                            files.push_back((s_path, d_path));
                            *progress.total_bytes.get_or_insert(0) += 1;
                        }
                    }
                    progress.total_bytes.get_or_insert(0);
                    Ok(())
                }
                .await;
                if let Err(error) = listed {
                    failure = Some(error);
                }
                self.notify_folder_progress(handle, progress, &mut last_saved)
                    .await;
            }
            if barrier.is_some() && !cancel.is_cancelled() {
                let paused = *changes.borrow_and_update();
                let ready = *parked.borrow_and_update() == active.len();
                if paused && ready && failure.is_none() {
                    self.confirm_folder_pause(handle, progress).await;
                    continue;
                }
                // Resume can race the pause check above while only subdirectories remain.
                if !paused && failure.is_none() && active.len() < concurrency
                    && (!files.is_empty() || !directories.is_empty() || listing.is_some()
                        || (local.is_some() && active.is_empty()))
                {
                    continue;
                }
            }
            let result = tokio::select! {
                result = active.next() => result,
                _ = changes.changed(), if barrier.is_some() => continue,
                _ = parked.changed(), if barrier.is_some() && !cancel.is_cancelled() => continue,
            };
            let Some(result) = result else {
                break;
            };
            match result {
                Ok(outcome) => {
                    match outcome {
                        ChildOutcome::Completed => {
                            progress.bytes_transferred += 1;
                            self.notify_folder_progress(handle, progress, &mut last_saved).await;
                        }
                        ChildOutcome::CancelledIndividually => {
                            cancelled_child = true;
                            if let Some(results) = handle.selection.as_ref().and_then(|s| s.upload_results.as_ref()) {
                                results.lock().cancelled = true;
                            }
                            progress.total_bytes = progress.total_bytes.map(|n| n.saturating_sub(1));
                            // Persist the reduced count even if the user closes the window now.
                            self.publish_folder(handle, progress).await;
                            last_saved = std::time::Instant::now();
                        }
                    }
                }
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        if restoring && failure.is_none() && !previous.is_empty() {
            return Err(TransportError::Io(
                "Some previously transferred source files are missing.".into(),
            ));
        }
        if failure.is_none() && (cancel.is_cancelled() || (cancelled_child && progress.total_bytes == Some(0))) {
            return Err(TransportError::Cancelled);
        }
        failure.map_or(Ok(()), Err)
    }

    async fn copy_folder_file(
        &self,
        src_fs: &str,
        dst_fs: &str,
        source: String,
        target: String,
        merge_existing: bool,
        parent_id: &str,
        control: &TransferController,
        barrier: Option<&watch::Sender<usize>>,
        previous: Option<PersistedTransferTask>,
        skip_unchanged: bool,
        publication: Option<&Replacement>,
    ) -> Result<ChildOutcome, TransportError> {
        #[cfg(all(test, feature = "ui-tests"))]
        {
            let probe = self.before_test_folder_copy.read().clone();
            if let Some(probe) = probe {
                let (resume,wait) = tokio::sync::oneshot::channel();
                probe.send((source.clone(),resume)).map_err(|_| TransportError::Cancelled)?;
                wait.await.map_err(|_| TransportError::Cancelled)?;
            }
        }
        park_child(control, barrier).await?;
        let destination = self.session(dst_fs)?;
        let mut checkpoint = None;
        let mut unchanged_size = None;
        let mut replace_existing = false;
        let mut child_id = format!("dir-tx-{}", uuid::Uuid::new_v4());
        if let Some(previous) = previous {
            if publication.is_none()
                && previous.status == crate::chrome::sftp::transfer_center::TransferTaskStatus::Cancelled
            {
                return Ok(ChildOutcome::CancelledIndividually);
            }
            child_id = previous.id.clone();
            let reject = async |message: String| -> Result<ChildOutcome, TransportError> {
                if matches!(transfer_direction(src_fs, dst_fs), TransferDirection::Download) {
                    let history = self.history.as_ref().expect("restored folder history");
                    if let Some(row) = history.invalidate_download_child(&previous, &message)? {
                        self.event_tx
                            .send(SftpRuntimeEvent::RetryRowRefreshed(Box::new(row)))
                            .await
                            .map_err(|_| TransportError::Cancelled)?;
                    }
                }
                Err(TransportError::Io(message))
            };
            match destination.lstat(&target).await {
                Ok(entry) if entry.kind == TransportEntryKind::File => {
                    use crate::chrome::sftp::transfer_center::TransferTaskStatus;
                    let endpoint =
                        transfer_endpoint_fingerprint(&self.fingerprints.read(), src_fs, dst_fs);
                    if previous
                        .target_connection_key
                        .as_ref()
                        .is_some_and(|key| key != &endpoint)
                    {
                        return Err(TransportError::Io(
                            "The original file connection has changed.".into(),
                        ));
                    }
                    let completed = previous.status == TransferTaskStatus::Completed;
                    let direction = transfer_direction(src_fs, dst_fs);
                    if completed {
                        if entry.size != previous.transferred_bytes {
                            return reject(format!(
                                "Completed destination changed: {target}. Confirm the destination before retransferring."
                            )).await;
                        }
                        if direction == TransferDirection::LocalToLocal {
                            return Ok(ChildOutcome::Completed);
                        }
                    } else if previous.checkpoint_bytes != Some(entry.size)
                        || previous.source_last_modified.is_none()
                        || previous.target_connection_key.is_none()
                    {
                        return reject(format!(
                            "No verified partial file is available: {target}. Confirm the destination before retransferring."
                        )).await;
                    }
                    checkpoint = Some(TransferCheckpoint {
                        endpoint_fingerprint: endpoint,
                        source_path: source.clone(),
                        dest_path: target.clone(),
                        offset: entry.size,
                        expected_size: Some(if completed { entry.size } else { previous.total_bytes }),
                        modified_ms: previous
                            .source_last_modified
                            .and_then(|ms| ms.try_into().ok()),
                    });
                }
                Err(TransportError::NotFound(_)) => {}
                Ok(_) => return reject(format!("Cannot resume into {target}")).await,
                Err(error) => return Err(error),
            }
        } else {
            match destination.lstat_with_size(&target).await {
                Err(TransportError::NotFound(_)) => {}
                Ok((entry, target_size)) if merge_existing && entry.kind == TransportEntryKind::File => {
                    replace_existing = true;
                    if skip_unchanged {
                        let origin = self.session(src_fs)?;
                        if let Ok((fresh, source_size)) = origin.lstat_with_size(&source).await {
                            unchanged_size = unchanged_file_size(&fresh, source_size, &entry, target_size);
                        }
                    }
                }
                Ok((entry, _)) if merge_existing && entry.kind == TransportEntryKind::Symlink => {
                    destination.delete(&target, false).await?
                }
                Ok(_) => return Err(TransportError::Io(format!("Cannot replace {target}"))),
                Err(error) => return Err(error),
            }
        }
        park_child(control, barrier).await?;
        let result = self.transfer_file_in_folder(
            child_id.clone(),
            src_fs,
            dst_fs,
            &source,
            &target,
            publication.map_or(src_fs, |p| p.source_label.as_str()),
            publication.map_or(dst_fs, |p| p.target_label.as_str()),
            checkpoint.as_ref(),
            Some((parent_id, control, barrier, replace_existing)),
            unchanged_size,
            publication,
        )
        .await;
        // Only an acknowledged, individual cancellation can shrink the batch.
        // Never publish a partial replacement or swallow an unrelated abort.
        if publication.is_none()
            && !control.cancel_token().is_cancelled()
            && self.control_epochs.is_cancelled(&child_id)
            && matches!(result, Err(TransportError::Cancelled))
        {
            return Ok(ChildOutcome::CancelledIndividually);
        }
        result.map(|_| ChildOutcome::Completed)
    }
}

