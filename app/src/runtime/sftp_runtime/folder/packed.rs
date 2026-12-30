use super::*;
use crate::chrome::sftp::transfer_center::TransferControlKind;

pub(in crate::runtime::sftp_runtime) enum FolderStart<'a> {
    New,
    OrdinaryDownload,
    Conflict(&'a str),
    Resume(&'a str),
    Replace(&'a Replacement),
}

// Only count a child while it cannot write: before opening its destination or
// while the drained writer is waiting for the checkpoint consumer's receipt.
pub(in crate::runtime::sftp_runtime) async fn park_child(
    control: &TransferController,
    parked: Option<&watch::Sender<usize>>,
) -> Result<(), TransportError> {
    let Some(parked) = parked else { return control.wait_if_paused().await };
    if control.cancel_token().is_cancelled() { return Err(TransportError::Cancelled); }
    if !control.is_paused() { return Ok(()); }
    parked.send_modify(|n| *n += 1);
    let result = control.wait_if_paused().await;
    parked.send_modify(|n| *n -= 1);
    result
}

pub(super) const TAR_SUPPORT_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(10);
pub(super) const MAX_TAR_SUPPORT_CACHE_ENTRIES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackedDownloadOutcome {
    Completed { bytes: u64 },
    Conflict,
    Unsupported,
    Cancelled,
}

#[derive(Clone, Copy)]
pub(super) struct CachedTarSupport {
    pub(super) available: bool,
    pub(super) cached_at: std::time::Instant,
}

pub(super) static REMOTE_TAR_SUPPORT_CACHE: LazyLock<
    parking_lot::Mutex<HashMap<String, CachedTarSupport>>,
> = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

pub(super) static COMPRESSION_TARGET_LOCKS: LazyLock<
    parking_lot::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
> = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));

pub(super) struct TempFileCleanupGuard(Option<PathBuf>);
impl TempFileCleanupGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }
}
impl Drop for TempFileCleanupGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub(super) struct TempDirCleanupGuard(Option<PathBuf>);
impl TempDirCleanupGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }
}
impl Drop for TempDirCleanupGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

pub(super) fn compression_target_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = COMPRESSION_TARGET_LOCKS.lock();
    if let Some(existing) = map.get(key) {
        return Arc::clone(existing);
    }
    if map.len() >= 128 {
        map.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    map.insert(key.to_string(), Arc::clone(&lock));
    lock
}

pub(in crate::runtime::sftp_runtime) fn transfer_direction(source: &str, target: &str) -> TransferDirection {
    match (source == LOCAL_FS_KEY, target == LOCAL_FS_KEY) {
        (true, false) => TransferDirection::Upload,
        (false, true) => TransferDirection::Download,
        (false, false) => TransferDirection::RemoteToRemote,
        (true, true) => TransferDirection::LocalToLocal,
    }
}


impl LiveSftpController {
    pub(super) fn folder_settings(&self) -> (u8, bool, bool, bool) {
        self.settings_root
            .as_ref()
            .and_then(|root| SettingsRuntime::open_in_dir(root.clone()).ok())
            .map_or(
                (
                    AppSettings::DEFAULT_FOLDER_TRANSFER_CONCURRENCY,
                    true,
                    true,
                    true,
                ),
                |runtime| {
                    let s = runtime.settings();
                    (
                        s.folder_transfer_concurrency(),
                        s.sftp_skip_unchanged,
                        s.sftp_use_compressed_upload,
                        s.sftp_use_packed_download,
                    )
                },
            )
    }

    pub(super) async fn cached_remote_tar_available(
        &self,
        fs_key: &str,
        conn: &Arc<SshClientConnection>,
        cancel: &CancellationToken,
    ) -> Result<bool, TransportError> {
        let cache_key = format!("{}|{}", self.endpoint_identity(fs_key), fs_key);
        {
            let cache = REMOTE_TAR_SUPPORT_CACHE.lock();
            if let Some(entry) = cache.get(&cache_key) {
                if entry.cached_at.elapsed() < TAR_SUPPORT_CACHE_TTL {
                    return Ok(entry.available);
                }
            }
        }
        let available = probe_remote_tar_available(conn, cancel.clone()).await?;
        let mut cache = REMOTE_TAR_SUPPORT_CACHE.lock();
        if cache.len() >= MAX_TAR_SUPPORT_CACHE_ENTRIES {
            cache.retain(|_, v| v.cached_at.elapsed() < TAR_SUPPORT_CACHE_TTL);
            if cache.len() >= MAX_TAR_SUPPORT_CACHE_ENTRIES {
                cache.clear();
            }
        }
        cache.insert(
            cache_key,
            CachedTarSupport {
                available,
                cached_at: std::time::Instant::now(),
            },
        );
        Ok(available)
    }

    pub(in crate::runtime::sftp_runtime) async fn copy_directory_recursive(
        &self,
        src_fs: &str,
        dst_fs: &str,
        src_dir: &str,
        dst_dir: &str,
        merge_existing: bool,
    ) -> Result<(), TransportError> {
        self.run_folder_copy(src_fs, dst_fs, src_dir, dst_dir, merge_existing, None)
            .await
            .map(|_| ())
    }

    pub(in crate::runtime::sftp_runtime) async fn run_folder_copy(
        &self,
        src_fs: &str,
        dst_fs: &str,
        src_dir: &str,
        dst_dir: &str,
        merge_existing: bool,
        resume_id: Option<&str>,
    ) -> Result<TransferProgress, TransportError> {
        self.start_folder_copy(
            src_fs,
            dst_fs,
            src_dir,
            dst_dir,
            merge_existing,
            resume_id.map_or(FolderStart::New, FolderStart::Resume),
        )
        .await
    }

    /// Standalone 3-phase compressed folder upload (`compressUploadBridge.cjs`, `11c2-015`,
    /// `11c2-034`, `11c2-039`):
    /// 1) Local `.tar.gz` compression in `netcatty_temp_dir()` (0-30%)
    /// 2) Resumable SFTP upload to remote `.netcatty-*.tar.gz` (30-90%)
    /// 3) Per-target locked atomic remote extraction + cleanup (90-100%)
    pub async fn upload_folder_compressed(
        &self,
        dst_fs: &str,
        src_local_dir: &Path,
        dst_remote_parent: &str,
        existing_transfer_id: Option<&str>,
    ) -> Result<TransferProgress, TransportError> {
        let folder_name = src_local_dir
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| {
                TransportError::Protocol("Invalid local folder name for compressed upload".into())
            })?
            .to_string();
        let src_dir = src_local_dir.to_string_lossy().into_owned();
        let final_remote_dir = join_posix_path(dst_remote_parent, &folder_name);
        let id = existing_transfer_id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("compress-{}", uuid::Uuid::new_v4()));
        let control = TransferController::new();
        let mut handle = ActiveTransferHandle {
            selection: SelectionControl::current(),
            transfer_id: id.clone(),
            direction: TransferDirection::Upload,
            source_fs_key: LOCAL_FS_KEY.into(),
            dest_fs_key: dst_fs.into(),
            source_path: src_dir.clone(),
            dest_path: final_remote_dir.clone(),
            source_label: LOCAL_FS_KEY.into(),
            target_label: dst_fs.into(),
            controller: control.clone(),
            publication_state: Some(Default::default()),
            details: TransferDetails {
                unpublished: false,
                control_kind: Some(TransferControlKind::CompressedUpload),
                target_host_id: transfer_host_id(dst_fs),
                is_directory: true,
                progress_mode: Some("bytes".into()),
                phase: Some("compressing".into()),
                start_time: history::now(),
                ..Default::default()
            },
            endpoint_fingerprint: transfer_endpoint_fingerprint(
                &self.fingerprints.read(),
                LOCAL_FS_KEY,
                dst_fs,
            ),
            running: true,
            last_checkpoint: None,
        };
        let _guard = self
            .history
            .as_ref()
            .map(|history| history.acquire_task(&id))
            .transpose()?;
        {
            let mut active = self.active_transfers.write();
            if self.window_closed.is_cancelled() { return Err(TransportError::Cancelled); }
            if active.get(&id).is_some_and(|old| old.running) {
                return Err(TransportError::Io(
                    "Another transfer is already running.".into(),
                ));
            }
            admission::check_targets(&active, &handle)?;
            active.insert(id.clone(), handle.clone());
        }
        let leased_sessions = self.acquire_transfer_leases(&id, LOCAL_FS_KEY, dst_fs);
        let mut progress = TransferProgress {
            transfer_id: id.clone(),
            direction: TransferDirection::Upload,
            state: TransferState::Queued,
            source_path: src_dir,
            dest_path: final_remote_dir,
            bytes_transferred: 0,
            total_bytes: None,
            bytes_per_sec: 0,
            error: None,
            checkpoint: None,
        };
        let result = async {
            let _slot = self.acquire_file_slot(&handle, &progress, None, None).await?;
            control.wait_if_paused().await?;
            progress.state = TransferState::Running;
            self.publish_folder(&handle, &progress).await;
            self.execute_compressed_upload_in_handle(
                &mut handle,
                &mut progress,
                dst_fs,
                src_local_dir,
                dst_remote_parent,
                &folder_name,
            ).await
        }.await;

        progress.state = match &result {
            Ok(()) => TransferState::Completed,
            Err(TransportError::Cancelled) => {
                // CLOSE acknowledges a handle, not ownership of its current pathname.
                // SFTP v3 cannot condition REMOVE on identity, even after a fresh LSTAT.
                if matches!(handle.details.phase.as_deref(), Some("uploading" | "extracting"))
                    && !handle.details.warning.as_deref().is_some_and(crate::chrome::sftp::cancelled_stage_warning)
                {
                    handle.details.warning = Some(crate::chrome::sftp::ARCHIVE_CLEANUP_WARNING.into());
                }
                TransferState::Cancelled
            }
            Err(error) => {
                progress.error = Some(error.to_string());
                TransferState::Failed
            }
        };
        if result.is_ok() && handle.details.parent_id.is_none() {
            if let Some(results) = handle.selection.as_ref().and_then(|s| s.upload_results.as_ref()) {
                let mut stats = results.lock();
                stats.file_name = Some(folder_name.clone());
                stats.warnings.extend(handle.details.warning.clone());
            }
        }
        if result.is_ok() {
            let final_total = progress.total_bytes.unwrap_or(progress.bytes_transferred).max(100);
            progress.total_bytes = Some(final_total);
            progress.bytes_transferred = final_total;
        }
        handle.running = false;
        handle.details.phase = None;
        self.active_transfers.write().insert(id.clone(), handle.clone());
        self.publish_folder(&handle, &progress).await;
        self.release_transfer_leases(&id, &leased_sessions).await;
        result.map(|()| progress)
    }

    pub(super) async fn execute_compressed_upload_in_handle(
        &self,
        handle: &mut ActiveTransferHandle,
        progress: &mut TransferProgress,
        dst_fs: &str,
        src_local_dir: &Path,
        dst_remote_parent: &str,
        folder_name: &str,
    ) -> Result<(), TransportError> {
        let dst_sess = self.session(dst_fs)?;
        let conn = dst_sess.ssh_connection().ok_or_else(|| {
            TransportError::Unsupported("Compressed upload requires an SSH session".into())
        })?;
        if self.session_protocols.read().get(dst_fs) == Some(&ActiveFileProtocol::Scp) {
            return Err(TransportError::Unsupported(
                "Compressed upload is unavailable in SCP mode".into(),
            ));
        }
        if !self
            .cached_remote_tar_available(dst_fs, &conn, &handle.controller.cancel_token())
            .await?
        {
            return Err(TransportError::Unsupported(
                "tar command is not available on the remote server".into(),
            ));
        }

        // Phase 1: Compressing locally (0-30%)
        handle.details.phase = Some("compressing".into());
        handle.controller.wait_if_paused().await?;
        progress.total_bytes = Some(100);
        progress.bytes_transferred = 0;
        self.publish_folder(handle, progress).await;

        let temp_root = safe_netcatty_temp_dir()?;
        let local_archive = temp_root.join(format!(
            ".compress-{}-{}.tar.gz",
            handle.transfer_id,
            uuid::Uuid::new_v4().simple()
        ));
        let _local_cleanup = TempFileCleanupGuard::new(local_archive.clone());

        let (comp_tx, comp_rx) = async_channel::unbounded::<(u64, u64)>();
        let compress_fut = compress_folder_to_tar_gz(
            src_local_dir,
            &local_archive,
            handle.controller.clone(),
            move |done, total| {
                let _ = comp_tx.try_send((done, total));
            },
        );
        let compress_relay = async {
            let mut last_saved = std::time::Instant::now();
            while let Ok((done, total)) = comp_rx.recv().await {
                let ratio = if total > 0 {
                    (done as f64 / total as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                progress.total_bytes = Some(total.max(100));
                progress.bytes_transferred = ((ratio * 0.30) * total.max(100) as f64) as u64;
                self.notify_folder_progress(handle, progress, &mut last_saved)
                    .await;
            }
        };
        let (stats_res, ()) = tokio::join!(compress_fut, compress_relay);
        let stats = stats_res?;

        handle.controller.wait_if_paused().await?;
        let display_total = stats.source_bytes.max(100);
        progress.total_bytes = Some(display_total);
        progress.bytes_transferred = (display_total * 30) / 100;
        self.notify_progress(handle, progress);

        // Phase 2: Upload archive (30-90%)
        handle.details.phase = Some("uploading".into());
        handle.controller.wait_if_paused().await?;
        self.publish_folder(handle, progress).await;

        if dst_sess.pipelined_writer().is_none() {
            return Err(TransportError::Unsupported("Compressed upload requires exclusive SFTP creation".into()));
        }
        let remote_archive = build_remote_archive_path(
            dst_remote_parent,
            folder_name,
            &local_archive.file_name().unwrap().to_string_lossy(),
        );
        let local_src = Arc::new(LocalFsSession::new(None));
        let local_archive_str = local_archive
            .to_str()
            .ok_or_else(|| TransportError::Io("Invalid temp archive path".into()))?
            .to_string();

        handle.details.warning = Some(crate::chrome::sftp::ARCHIVE_CLEANUP_WARNING.into());
        let (up_tx, up_rx) = async_channel::unbounded::<TransferProgress>();
        let upload_fut = transfer_file_with_progress(
            format!("compress-{}", handle.transfer_id),
            TransferDirection::Upload,
            local_src,
            Arc::clone(&dst_sess),
            &local_archive_str,
            &remote_archive,
            &handle.endpoint_fingerprint,
            None,
            handle.controller.archive_upload(),
            Some(up_tx),
        );

        let relay_fut = async {
            let mut last_saved = std::time::Instant::now();
            while let Ok(up_prog) = up_rx.recv().await {
                let ratio = up_prog
                    .total_bytes
                    .filter(|&t| t > 0)
                    .map_or(0.0, |t| (up_prog.bytes_transferred as f64 / t as f64).clamp(0.0, 1.0));
                progress.bytes_transferred =
                    ((0.30 + ratio * 0.60) * display_total as f64) as u64;
                progress.bytes_per_sec = up_prog.bytes_per_sec;
                if handle.controller.is_paused() {
                    progress.state = TransferState::Paused;
                } else {
                    progress.state = TransferState::Running;
                }
                self.notify_folder_progress(handle, progress, &mut last_saved)
                    .await;
            }
        };

        let (upload_res, ()) = tokio::join!(upload_fut, relay_fut);
        upload_res?;

        progress.state = TransferState::Running;
        progress.bytes_transferred = (display_total * 90) / 100;
        self.notify_progress(handle, progress);

        // Phase 3: Atomic remote extraction under per-target lock (90-100%)
        handle.details.phase = Some("extracting".into());
        handle.controller.wait_if_paused().await?;
        self.publish_folder(handle, progress).await;

        let lock_key = format!(
            "{}|{}|{}",
            self.endpoint_identity(dst_fs),
            dst_remote_parent.trim_end_matches('/'),
            folder_name
        );
        let target_lock = compression_target_lock(&lock_key);
        let cancel = handle.controller.cancel_token();
        let _target_guard = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            guard = target_lock.lock() => guard,
        };

        // Persist the attempt before dispatch. Its name is a diagnostic, never deletion authority.
        let attempt = uuid::Uuid::new_v4();
        handle.details.warning = Some(format!("{}:{}", crate::chrome::sftp::INTERRUPTED_EXTRACTION, attempt.simple()));
        self.record_transfer(handle, progress).await;
        let publication = handle.publication_state.as_ref().unwrap();
        let outcome = extract_compressed_upload_atomic(
            attempt,
            &conn,
            &remote_archive,
            dst_remote_parent,
            folder_name,
            Some(stats.archive_bytes),
            cancel,
            || {
                let mut state = publication.lock();
                if *state == super::super::overwrite::PublicationState::Cancelled {
                    return false;
                }
                *state = super::super::overwrite::PublicationState::Committing;
                true
            },
        )
        .await?;
        let warning = match outcome {
            ExtractionOutcome::Completed => None,
            ExtractionOutcome::CancelledWithoutResult => Some(crate::chrome::sftp::UNKNOWN_EXTRACTION),
            ExtractionOutcome::CancelledBeforePublish => Some(crate::chrome::sftp::UNPUBLISHED_STAGE),
        };
        if let Some(key) = warning {
            handle.details.warning = Some(format!("{key}:{}", attempt.simple()));
            return Err(TransportError::Cancelled);
        }

        *publication.lock() = super::super::overwrite::PublicationState::Published;
        // Publication confirms the target, not ownership of the remaining remote paths.
        handle.details.warning = Some(format!("{}:{}", crate::chrome::sftp::RETAINED_STAGE, attempt.simple()));
        let _ = handle.controller.wait_if_paused().await;
        progress.bytes_transferred = display_total;
        self.notify_progress(handle, progress);
        Ok(())
    }

    /// Packed tar streaming download (`packedDownload.ts` + `packedDownload.cjs`, `10d2-029`,
    /// `11c2-208`). Validates archive trailer + entries in staging and publishes atomically.
    pub async fn download_packed_selection(
        &self,
        src_fs: &str,
        remote_dir: &str,
        names: &[String],
        local_dir: &Path,
        existing_transfer_id: Option<&str>,
    ) -> Result<PackedDownloadOutcome, TransportError> {
        self.download_packed_selection_with_options(
            src_fs,
            remote_dir,
            names,
            local_dir,
            existing_transfer_id,
            false,
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_packed_selection_with_options(
        &self,
        src_fs: &str,
        remote_dir: &str,
        names: &[String],
        local_dir: &Path,
        existing_transfer_id: Option<&str>,
        sudo_mode: bool,
        encoding_utf8: bool,
    ) -> Result<PackedDownloadOutcome, TransportError> {
        let (_, _, _, use_packed_download) = self.folder_settings();
        if !use_packed_download || names.is_empty() || !remote_dir.starts_with('/') {
            return Ok(PackedDownloadOutcome::Unsupported);
        }
        let src_sess = self.session(src_fs)?;
        let Some(conn) = src_sess.ssh_connection() else {
            return Ok(PackedDownloadOutcome::Unsupported);
        };
        // Explicit options can only narrow eligibility. Callers that don't
        // supply options must still honor the live session's actual settings.
        let sudo_mode = sudo_mode || src_sess.pipelined_writer().is_some_and(|s| s.is_sudo());
        let encoding_utf8 = encoding_utf8 && src_sess.filename_detector().is_none_or(|detector| {
            detector.current().as_str() == "utf-8"
                && names.iter().all(|name| {
                    let path = join_posix_path(remote_dir, name);
                    detector.encode_path(&path).as_bytes() == path.as_bytes()
                })
        });
        if names.len() > 1000 || names.iter().any(|name| check_entry_name(name).is_err() || name.contains('\\')) {
            return Ok(PackedDownloadOutcome::Unsupported);
        }
        let id = existing_transfer_id
            .map(str::to_owned)
            .unwrap_or_else(|| format!("packed-{}", uuid::Uuid::new_v4()));
        let control = TransferController::new();
        let src_path = if names.len() == 1 {
            join_posix_path(remote_dir, &names[0])
        } else {
            remote_dir.to_string()
        };
        let dst_path = if names.len() == 1 {
            local_dir.join(&names[0]).to_string_lossy().into_owned()
        } else {
            local_dir.to_string_lossy().into_owned()
        };

        let mut handle = ActiveTransferHandle {
            selection: SelectionControl::current(),
            transfer_id: id.clone(),
            direction: TransferDirection::Download,
            source_fs_key: src_fs.into(),
            dest_fs_key: LOCAL_FS_KEY.into(),
            source_path: src_path.clone(),
            dest_path: dst_path.clone(),
            source_label: src_fs.into(),
            target_label: LOCAL_FS_KEY.into(),
            controller: control.clone(),
            publication_state: None,
            details: TransferDetails {
                unpublished: false,
                control_kind: Some(TransferControlKind::PackedDownload),
                packed_target_paths: Some(names.iter()
                    .map(|name| local_dir.join(name).to_string_lossy().into_owned())
                    .collect()),
                source_host_id: transfer_host_id(src_fs),
                target_host_id: None,
                is_directory: true,
                progress_mode: Some("bytes".into()),
                phase: Some("receiving".into()),
                start_time: history::now(),
                ..Default::default()
            },
            endpoint_fingerprint: transfer_endpoint_fingerprint(
                &self.fingerprints.read(),
                src_fs,
                LOCAL_FS_KEY,
            ),
            running: true,
            last_checkpoint: None,
        };
        let _guard = self
            .history
            .as_ref()
            .map(|history| history.acquire_task(&id))
            .transpose()?;
        {
            let mut active = self.active_transfers.write();
            if self.window_closed.is_cancelled() { return Err(TransportError::Cancelled); }
            if active.get(&id).is_some_and(|old| old.running) {
                return Err(TransportError::Io(
                    "Another transfer is already running.".into(),
                ));
            }
            admission::check_targets(&active, &handle)?;
            active.insert(id.clone(), handle.clone());
        }
        let leased_sessions = self.acquire_transfer_leases(&id, src_fs, LOCAL_FS_KEY);
        let mut progress = TransferProgress {
            transfer_id: id.clone(),
            direction: TransferDirection::Download,
            state: TransferState::Queued,
            source_path: src_path,
            dest_path: dst_path,
            bytes_transferred: 0,
            total_bytes: None,
            bytes_per_sec: 0,
            error: None,
            checkpoint: None,
        };
        self.publish_folder(&handle, &progress).await;

        let outcome_res = async {
            let _slot = self.concurrency_gate.enqueue_transfer(&id, src_fs, LOCAL_FS_KEY)
                .acquire(&control.cancel_token()).await?;
            progress.state = TransferState::Running;
            self.publish_folder(&handle, &progress).await;
            let probe = probe_remote_packed_download(
                &conn,
                conn.is_single_channel(),
                sudo_mode,
                encoding_utf8,
                names,
                remote_dir,
                control.cancel_token(),
            )
            .await?;
            let PackedDownloadProbe::Supported(format) = probe else {
                return Ok(PackedDownloadOutcome::Unsupported);
            };

            for name in names {
                if std::fs::symlink_metadata(local_dir.join(name)).is_ok() {
                    return Ok(PackedDownloadOutcome::Conflict);
                }
            }

            self.execute_packed_download_in_handle(
                &mut handle,
                &mut progress,
                &conn,
                format,
                remote_dir,
                names,
                local_dir,
            ).await
        }.await;

        let outcome_res = if control.cancel_token().is_cancelled()
            && matches!(outcome_res, Ok(PackedDownloadOutcome::Unsupported | PackedDownloadOutcome::Conflict))
        {
            Ok(PackedDownloadOutcome::Cancelled)
        } else {
            outcome_res
        };
        let outcome = match &outcome_res {
            Ok(PackedDownloadOutcome::Completed { bytes }) => {
                progress.state = TransferState::Completed;
                progress.total_bytes = Some(*bytes);
                progress.bytes_transferred = *bytes;
                PackedDownloadOutcome::Completed { bytes: *bytes }
            }
            Ok(PackedDownloadOutcome::Conflict) => {
                progress.state = TransferState::Cancelled;
                PackedDownloadOutcome::Conflict
            }
            Ok(PackedDownloadOutcome::Unsupported) => {
                progress.state = TransferState::Cancelled;
                PackedDownloadOutcome::Unsupported
            }
            Ok(PackedDownloadOutcome::Cancelled) | Err(TransportError::Cancelled) => {
                progress.state = TransferState::Cancelled;
                PackedDownloadOutcome::Cancelled
            }
            Err(err) => {
                progress.state = TransferState::Failed;
                progress.error = Some(err.to_string());
                PackedDownloadOutcome::Cancelled
            }
        };

        handle.running = false;
        handle.details.phase = None;
        if matches!(outcome, PackedDownloadOutcome::Unsupported | PackedDownloadOutcome::Conflict) {
            // A fallback is not a user cancellation. Retire this reservation in the
            // same FIFO as its queued/running snapshots before the next attempt.
            self.active_transfers.write().remove(&id);
            handle.details.dismiss_packed = true;
            self.notify_progress(&handle, &progress);
            if let Err(err) = self.history.as_ref().map_or(Ok(()), |h| h.retire_packed(&id)) {
                self.report_error(err.to_string()).await;
            }
        } else {
            self.active_transfers.write().insert(id.clone(), handle.clone());
            self.publish_folder(&handle, &progress).await;
        }
        self.release_transfer_leases(&id, &leased_sessions).await;

        match outcome_res {
            Ok(_) => Ok(outcome),
            Err(TransportError::Cancelled) => Ok(PackedDownloadOutcome::Cancelled),
            Err(err) => Err(err),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn execute_packed_download_in_handle(
        &self,
        handle: &mut ActiveTransferHandle,
        progress: &mut TransferProgress,
        conn: &Arc<SshClientConnection>,
        format: netcatty_transport::sftp::packed_download::PackedArchiveFormat,
        remote_dir: &str,
        names: &[String],
        local_dir: &Path,
    ) -> Result<PackedDownloadOutcome, TransportError> {
        let temp_root = safe_netcatty_temp_dir()?;
        let work_dir = temp_root.join(format!(
            ".packed-{}-{}",
            handle.transfer_id,
            uuid::Uuid::new_v4().simple()
        ));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&work_dir)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(&work_dir)?;
        let _cleanup = TempDirCleanupGuard::new(work_dir.clone());

        let archive_path = work_dir.join("stream.tar");
        let stage_dir = work_dir.join("stage");
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(&stage_dir)?;
        }
        #[cfg(not(unix))]
        std::fs::create_dir_all(&stage_dir)?;

        let cmd = build_remote_packed_tar_command(remote_dir, names, format)?;
        let (byte_tx, byte_rx) = async_channel::unbounded::<u64>();
        let stream_fut = conn.exec_stream_to_file(
            &cmd,
            &archive_path,
            PACKED_OPEN_TIMEOUT,
            PACKED_IDLE_TIMEOUT,
            handle.controller.cancel_token(),
            move |bytes| {
                let _ = byte_tx.try_send(bytes);
            },
        );

        let relay_fut = async {
            let mut last_saved = std::time::Instant::now();
            while let Ok(bytes) = byte_rx.recv().await {
                progress.bytes_transferred = progress.bytes_transferred.max(bytes);
                self.notify_folder_progress(handle, progress, &mut last_saved)
                    .await;
            }
        };

        let (stream_res, ()) = tokio::join!(stream_fut, relay_fut);
        let total_bytes = stream_res?;
        progress.bytes_transferred = total_bytes;

        handle.details.phase = Some("extracting".into());
        self.publish_folder(handle, progress).await;

        let cancel = handle.controller.cancel_token();
        let (stage_outcome, manifest) = extract_packed_archive_staged(
            &archive_path,
            &stage_dir,
            format,
            names,
            cancel.clone(),
        )
        .await?;

        if stage_outcome == PackedStageOutcome::Unsupported {
            return Ok(PackedDownloadOutcome::Unsupported);
        }

        let publish_outcome =
            publish_packed_archive(&stage_dir, local_dir, names, manifest, cancel).await?;
        match publish_outcome {
            PackedPublishOutcome::Completed => {
                Ok(PackedDownloadOutcome::Completed { bytes: total_bytes })
            }
            PackedPublishOutcome::Conflict => Ok(PackedDownloadOutcome::Conflict),
            PackedPublishOutcome::Unsupported => Ok(PackedDownloadOutcome::Unsupported),
        }
    }

}
