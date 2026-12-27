use super::*;

/// Progress update throttle interval matching Electron (`11c2-076`, 200ms).
pub const TRANSFER_PROGRESS_THROTTLE: Duration = Duration::from_millis(200);

/// Controls an active transfer's pause/resume/cancel lifecycle.
#[derive(Clone)]
pub struct TransferController {
    pub(super) archive: bool,
    fresh_stage: bool,
    pause_source: Option<Arc<LocalPauseSource>>,
    pub(super) prepared_download: Option<Arc<std::fs::File>>,
    pub(super) paused: watch::Sender<bool>,
    pub(super) parent_paused: Option<watch::Sender<bool>>,
    pub(super) replace_existing: bool,
    pub(super) pause_receipt: Option<Arc<tokio::sync::Notify>>,
    pub(super) cancel: CancellationToken,
    pub(super) transferred: Arc<AtomicU64>,
}

/// Local source identity for a parked stream. A reader may have prefetched
/// the old bytes before pause, so checking the destination offset alone is
/// insufficient. For checkpoint resumes, bind the entire admitted source too.
#[derive(Debug, PartialEq, Eq)]
struct LocalSourceStamp {
    size: u64,
    modified: Option<std::time::SystemTime>,
    created: Option<std::time::SystemTime>,
    #[cfg(unix)]
    unix_identity: (u64, u64, i64, i64),
}

impl LocalSourceStamp {
    async fn read(path: &Path) -> Result<Self, TransportError> {
        Self::from_regular(tokio::fs::metadata(path).await?)
    }

    fn from_regular(metadata: std::fs::Metadata) -> Result<Self, TransportError> {
        if !metadata.is_file() {
            return Err(TransportError::Protocol("The source is no longer a file".into()));
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            #[cfg(unix)]
            unix_identity: (metadata.dev(), metadata.ino(), metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

struct LocalPauseSource {
    path: PathBuf,
    stamp: LocalSourceStamp,
    fingerprint: Option<String>,
}

impl LocalPauseSource {
    async fn hash(path: PathBuf, cancel: CancellationToken) -> Result<String, TransportError> {
        tokio::task::spawn_blocking(move || compute_local_source_fingerprint(&path, None, &cancel))
            .await
            .map_err(|error| TransportError::Io(error.to_string()))?
    }

    async fn capture(path: PathBuf, checkpoint: bool, cancel: CancellationToken) -> Result<Option<Self>, TransportError> {
        let metadata = tokio::fs::metadata(&path).await?;
        if !metadata.is_file() {
            // A live FIFO or other non-seekable local stream can be paused
            // in place, but cannot be fingerprinted or reopened at a saved
            // checkpoint. Never read/hash it as a file or block on its writer.
            if checkpoint {
                return Err(TransportError::Protocol(
                    "Cannot resume a non-regular local source from a saved checkpoint".into(),
                ));
            }
            return Ok(None);
        }
        let stamp = LocalSourceStamp::from_regular(metadata)?;
        let fingerprint = if checkpoint {
            Some(Self::hash(path.clone(), cancel).await?)
        } else {
            None
        };
        let source = Self { path, stamp, fingerprint };
        source.check_stamp().await?;
        Ok(Some(source))
    }

    async fn check_stamp(&self) -> Result<(), TransportError> {
        if LocalSourceStamp::read(&self.path).await.ok().as_ref() != Some(&self.stamp) {
            return Err(Self::changed());
        }
        Ok(())
    }

    fn changed() -> TransportError {
        TransportError::Protocol("The source file has changed since the transfer was paused".into())
    }

    async fn revalidate(&self, cancel: CancellationToken) -> Result<(), TransportError> {
        self.check_stamp().await?;
        if let Some(expected) = &self.fingerprint {
            let actual = Self::hash(self.path.clone(), cancel).await?;
            if &actual != expected {
                return Err(Self::changed());
            }
            self.check_stamp().await?;
        }
        Ok(())
    }
}

impl TransferController {
    pub fn new() -> Self {
        Self::with_cancellation(CancellationToken::new())
    }

    pub fn with_cancellation(cancel: CancellationToken) -> Self {
        Self {
            archive: false,
            fresh_stage: false,
            pause_source: None,
            prepared_download: None,
            paused: watch::channel(false).0,
            parent_paused: None,
            replace_existing: false,
            pause_receipt: None,
            cancel,
            transferred: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Use the caller's already-open private file for a Save As download.
    /// No pathname is reopened for writing between verification and append.
    pub fn with_prepared_download(mut self, file: Arc<std::fs::File>) -> Self {
        self.prepared_download = Some(file);
        self
    }

    /// The caller just created an exclusive, private staging file. Its zero
    /// length is not an untrusted partial at the user's final destination.
    pub fn with_fresh_stage(mut self) -> Self {
        self.fresh_stage = true;
        self
    }

    /// Create the temporary archive exclusively and bound CLOSE after cancellation.
    pub fn archive_upload(&self) -> Self {
        Self { archive: true, ..self.clone() }
    }

    /// A file can be controlled separately while still obeying the enclosing folder.
    pub fn file_in_folder(&self, replace_existing: bool) -> Self {
        Self {
            archive: false,
            fresh_stage: false,
            pause_source: None,
            prepared_download: None,
            paused: watch::channel(false).0,
            parent_paused: Some(self.paused.clone()),
            replace_existing,
            pause_receipt: None,
            cancel: self.cancel.child_token(),
            transferred: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn pause_changes(&self) -> watch::Receiver<bool> {
        self.paused.subscribe()
    }

    /// The progress consumer releases each drained writer after handling its checkpoint.
    pub fn require_pause_receipt(&mut self) -> Arc<tokio::sync::Notify> {
        let receipt = Arc::new(tokio::sync::Notify::new());
        self.pause_receipt = Some(receipt.clone());
        receipt
    }

    pub fn pause(&self) {
        self.paused.send_replace(true);
    }

    pub fn resume(&self) {
        self.paused.send_replace(false);
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn is_paused(&self) -> bool {
        *self.paused.borrow() || self.parent_paused.as_ref().is_some_and(|p| *p.borrow())
    }

    pub fn bytes_transferred(&self) -> u64 {
        self.transferred.load(Ordering::Relaxed)
    }

    pub(super) async fn validate_resumed_source(&self) -> Result<(), TransportError> {
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if let Some(source) = &self.pause_source {
            source.revalidate(self.cancel.child_token()).await?;
        }
        if self.cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        Ok(())
    }

    pub async fn wait_if_paused(&self) -> Result<(), TransportError> {
        if self.cancel.is_cancelled() { return Err(TransportError::Cancelled); }
        if !self.is_paused() { return Ok(()); }
        let mut local = self.paused.subscribe();
        let mut parent = self.parent_paused.as_ref().map(watch::Sender::subscribe);
        loop {
            if self.cancel.is_cancelled() { return Err(TransportError::Cancelled); }
            let local_paused = *local.borrow_and_update();
            let parent_paused = parent.as_mut().is_some_and(|p| *p.borrow_and_update());
            if !local_paused && !parent_paused {return Ok(());}
            tokio::select! {
                _ = self.cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = local.changed() => {},
                _ = async {match &mut parent {
                    Some(p) => {let _ = p.changed().await;}
                    None => std::future::pending::<()>().await,
                }} => {},
            }
        }
    }
}

impl Default for TransferController {
    fn default() -> Self {
        Self::new()
    }
}

/// Verify whether a saved resume checkpoint is safe to resume against the current target (#15 #3814).
pub fn validate_resume_checkpoint(
    checkpoint: &TransferCheckpoint,
    current_endpoint_fingerprint: &str,
    current_source_size: Option<u64>,
) -> Result<u64, TransportError> {
    if checkpoint.endpoint_fingerprint != current_endpoint_fingerprint {
        return Err(TransportError::Protocol(format!(
            "refusing SFTP resume: endpoint changed from '{}' to '{}'",
            checkpoint.endpoint_fingerprint, current_endpoint_fingerprint
        )));
    }
    if let (Some(expected), Some(actual)) = (checkpoint.expected_size, current_source_size) {
        if expected != actual {
            return Err(TransportError::Protocol(format!(
                "refusing SFTP resume: source size changed ({expected} -> {actual})"
            )));
        }
    }
    Ok(checkpoint.offset)
}

pub(super) fn unverified_partial(direction: TransferDirection) -> TransportError {
    let message = if matches!(direction, TransferDirection::Download | TransferDirection::LocalToLocal) {
        "Cannot verify the local download. The existing file was left unchanged."
    } else {
        "Cannot verify the existing upload. Nothing was written. Start a new upload and confirm the destination before replacing anything."
    };
    TransportError::Protocol(message.into())
}

// Consume exactly the reused bytes from the same source stream that will supply
// the suffix. The two readers need not agree on packet boundaries.
pub(super) async fn verify_transfer_prefix(
    direction: TransferDirection,
    source: &async_channel::Receiver<Bytes>,
    dest: &dyn SftpSession,
    path: &str,
    offset: u64,
    cancel: CancellationToken,
) -> Result<Bytes, TransportError> {
    let (tx, rx) = async_channel::bounded::<Bytes>(PIPELINE_DEPTH);
    let compare = async move {
        let mut local = Bytes::new();
        let mut remaining = offset;
        while let Ok(mut remote) = rx.recv().await {
            remaining = remaining.checked_sub(remote.len() as u64)?;
            while !remote.is_empty() {
                if local.is_empty() {
                    local = source.recv().await.ok()?;
                }
                let n = local.len().min(remote.len());
                if local.split_to(n) != remote.split_to(n) {
                    return None;
                }
            }
        }
        (remaining == 0).then_some(local)
    };
    let (read, tail) = tokio::join!(dest.read_stream(path, 0, tx, cancel.clone()), compare);
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    if read.ok() != Some(offset) {
        return Err(unverified_partial(direction));
    }
    tail.ok_or_else(|| unverified_partial(direction))
}

/// Stream a file between any two `SftpSession`s (Local<->Remote, Remote<->Remote, Local<->Local)
/// with `<= 32 KiB` chunks, pause/resume/cancel, progress callbacks, and verified resume checkpoints.
#[allow(clippy::too_many_arguments)]
pub async fn transfer_file_with_progress(
    transfer_id: String,
    direction: TransferDirection,
    source: Arc<dyn SftpSession>,
    dest: Arc<dyn SftpSession>,
    source_path: &str,
    dest_path: &str,
    endpoint_fingerprint: &str,
    resume_checkpoint: Option<&TransferCheckpoint>,
    controller: TransferController,
    progress_tx: Option<async_channel::Sender<TransferProgress>>,
) -> Result<TransferProgress, TransportError> {
    // A saved checkpoint must be rejected for a non-seekable local source
    // before same_file opens the source path (opening a FIFO can block until
    // a writer connects). Fresh streams still follow the existing live gate.
    if resume_checkpoint.is_some()
        && matches!(direction, TransferDirection::Upload | TransferDirection::LocalToLocal)
        && source.local_writer().is_some()
        && !tokio::fs::metadata(source_path).await?.is_file()
    {
        return Err(TransportError::Protocol(
            "Cannot resume a non-regular local source from a saved checkpoint".into(),
        ));
    }
    if resume_checkpoint.is_some() && direction == TransferDirection::LocalToLocal
        && dest.local_writer().is_some()
    {
        // The same-file comparison also opens the destination. An existing
        // nonregular destination (or symlink) cannot be a saved partial.
        match tokio::fs::symlink_metadata(dest_path).await {
            Ok(metadata) if !metadata.is_file() => return Err(unverified_partial(direction)),
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    if (Arc::ptr_eq(&source, &dest) && source_path == dest_path)
        || (direction == TransferDirection::LocalToLocal && same_file::is_same_file(source_path,dest_path).unwrap_or(false))
    {
        return Err(TransportError::Protocol("Source and destination are the same file".into()));
    }
    // Both downloads and server-to-server relays read a remote snapshot.
    let remote_source = matches!(direction, TransferDirection::Download | TransferDirection::RemoteToRemote);
    let (src_stat, total_bytes) = if remote_source {
        // A queued file can disappear or become a directory before a slot
        // opens. Do not start either stream on an unverifiable source.
        let (entry, size) = source.download_stat(source_path).await?;
        let size = match entry.kind {
            SftpEntryKind::File => size,
            // SCP reports the link's own size. Read the target size on the wire.
            SftpEntryKind::Symlink if entry.link_target == Some(SftpEntryKind::File) => None,
            _ => return Err(TransportError::Protocol(
                "Cannot verify the current remote source before download".into(),
            )),
        };
        (Some(entry), size)
    } else {
        let stat = source.stat(source_path).await;
        let entry = if resume_checkpoint.is_some() { Some(stat?) } else { stat.ok() };
        let size = entry.as_ref().filter(|s| s.kind != SftpEntryKind::Symlink).map(|s| s.size);
        (entry, size)
    };
    let mut target_modified = None;
    let mut snapshot = None;
    let start_offset = if let Some(cp) = resume_checkpoint {
        use netcatty_sftp_core::transfer_center::{validate_transfer_resume_source, ResumeSourceStat};

        let offset = validate_resume_checkpoint(cp, endpoint_fingerprint, None)?;
        if cp.source_path != source_path || cp.dest_path != dest_path {
            return Err(TransportError::Protocol("The source or destination changed since the transfer stopped".into()));
        }
        let observed = ResumeSourceStat {
            size: total_bytes.unwrap_or_default(),
            size_known: total_bytes.is_some(),
            last_modified: src_stat.as_ref().map(|s| s.modified_ms as u64),
        };
        if let Some(reason) = validate_transfer_resume_source(
            cp.expected_size, cp.modified_ms.map(|ms| ms as u64), Some(offset), observed, remote_source,
        ) {
            return Err(TransportError::Protocol(reason.into()));
        }
        if remote_source && cp.expected_size.zip(total_bytes).is_some_and(|(planned, now)| planned < now) {
            snapshot = cp.expected_size;
            if snapshot.is_some_and(|size| offset > size) {
                return Err(unverified_partial(direction));
            }
        }
        match dest.lstat(dest_path).await {
            Ok(entry) if entry.kind == SftpEntryKind::File && entry.size == offset => {
                target_modified = Some(entry.modified_ms);
                offset
            }
            Ok(entry)
                if entry.kind == SftpEntryKind::File
                    && is_reusable_stage_path(dest_path)
                    && entry.size < offset =>
            {
                let clamped = clamp_resume_stage_offset(offset, Some(entry.size));
                target_modified = (clamped > 0).then_some(entry.modified_ms);
                clamped
            }
            Err(TransportError::NotFound(_))
                if offset == 0 || is_reusable_stage_path(dest_path) =>
            {
                0
            }
            _ if direction == TransferDirection::Upload => return Err(unverified_partial(direction)),
            Ok(_) => return Err(TransportError::Protocol(
                "The partial file changed since the transfer stopped".into(),
            )),
            Err(error) => return Err(error),
        }
    } else {
        0
    };

    let mut controller = controller;
    if !remote_source && source.local_writer().is_some() {
        controller.pause_source = LocalPauseSource::capture(
            PathBuf::from(source_path), resume_checkpoint.is_some(), controller.cancel_token(),
        ).await?.map(Arc::new);
    }

    let observed_size = total_bytes;
    let total_bytes = snapshot.or(total_bytes);
    let (raw_tx, raw_rx) = async_channel::bounded::<Bytes>(PIPELINE_DEPTH * 2);

    let read_cancel = controller.cancel.child_token();
    let write_cancel = controller.cancel.child_token();

    let src_clone = Arc::clone(&source);
    let src_path = source_path.to_string();
    let verify = target_modified.is_some()
        && (controller.prepared_download.is_some() || remote_source || direction == TransferDirection::Upload
            || (direction == TransferDirection::LocalToLocal && start_offset > 0));
    let read_offset = if verify { 0 } else { start_offset };
    let mut reader_task = Some(tokio::spawn(async move {
        let read = if let Some(end) = snapshot {
            read_snapshot(src_clone.as_ref(), &src_path, end, raw_tx, read_cancel).await?
        } else {
            src_clone.read_stream(&src_path, read_offset, raw_tx, read_cancel).await?
        };
        if total_bytes.is_some_and(|size| read < size.saturating_sub(read_offset)) {
            let label = match direction {
                TransferDirection::Download => "Download",
                TransferDirection::Upload => "Upload",
                TransferDirection::LocalToLocal => "Local copy",
                TransferDirection::RemoteToRemote => "Remote copy",
            };
            return Err(TransportError::Io(format!(
                "{label} ended before the expected size."
            )));
        }
        Ok(read)
    }));
    // Read once before opening the destination. An unreadable source must leave an
    // existing destination intact, while an empty readable file is a valid copy.
    let tail = if verify {
        verify_transfer_prefix(
            direction, &raw_rx, dest.as_ref(), dest_path, start_offset, controller.cancel_token(),
        ).await?
    } else {
        Bytes::new()
    };
    let report = |offset: u64, state, speed| {
        if let Some(ptx) = &progress_tx {
            let _ = ptx.try_send(TransferProgress {
                transfer_id: transfer_id.clone(),
                direction,
                state,
                source_path: source_path.to_string(),
                dest_path: dest_path.to_string(),
                bytes_transferred: offset,
                total_bytes,
                bytes_per_sec: speed,
                error: None,
                checkpoint: Some(TransferCheckpoint {
                    endpoint_fingerprint: endpoint_fingerprint.to_string(),
                    source_path: source_path.to_string(),
                    dest_path: dest_path.to_string(),
                    offset,
                    expected_size: total_bytes,
                    modified_ms: src_stat.as_ref().map(|s| s.modified_ms),
                }),
            });
        }
    };
    let local_writer = dest.local_writer().filter(|_| matches!(direction, TransferDirection::Download | TransferDirection::LocalToLocal)
        && (controller.parent_paused.is_some() || controller.prepared_download.is_some())
        && controller.pause_receipt.is_some());
    let mut next_chunk = if !tail.is_empty() {
        Some(tail)
    } else if local_writer.is_some() && !verify {
        // No destination is open yet. A stalled first READ can park at zero.
        let mut local = controller.pause_changes();
        let mut parent = controller.parent_paused.as_ref().unwrap_or(&controller.paused).subscribe();
        let mut parked = false;
        loop {
            if *local.borrow_and_update() || *parent.borrow_and_update() {
                parked = true;
                report(0, TransferState::Paused, 0);
                tokio::select! {
                    _ = controller.cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = controller.pause_receipt.as_ref().unwrap().notified() => continue,
                }
            }
            if parked {
                controller.validate_resumed_source().await?;
                if controller.is_paused() { continue; }
                parked = false;
            }
            tokio::select! {
                _ = controller.cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = local.changed() => {},
                _ = parent.changed() => {},
                chunk = raw_rx.recv() => break chunk.ok(),
            }
        }
    } else {
        raw_rx.recv().await.ok()
    };
    if next_chunk.is_none() {
        reader_task.take().unwrap().await.map_err(|e| TransportError::Io(e.to_string()))??;
    }
    if verify {
        let target = dest.lstat(dest_path).await.map_err(|_| unverified_partial(direction))?;
        let (current, size) = if remote_source {
            let (entry, size) = source.download_stat(source_path).await.map_err(|_| unverified_partial(direction))?;
            let size = if entry.kind == SftpEntryKind::Symlink { None } else { size };
            (entry, size)
        } else {
            let entry = source.stat(source_path).await.map_err(|_| unverified_partial(direction))?;
            let size = Some(entry.size);
            (entry, size)
        };
        if target.kind != SftpEntryKind::File
            || target.size != start_offset
            || Some(target.modified_ms) != target_modified
            || size != observed_size
            || Some(current.kind) != src_stat.as_ref().map(|s| s.kind)
            || Some(current.modified_ms) != src_stat.as_ref().map(|s| s.modified_ms)
            || (start_offset == 0 && !controller.fresh_stage && total_bytes != Some(0))
            || total_bytes.is_some_and(|end| next_chunk.is_none() != (start_offset == end))
        {
            return Err(unverified_partial(direction));
        }
    }
    if controller.cancel.is_cancelled() { return Err(TransportError::Cancelled); }

    // Empty files have no data ACK to report while the destination opens and closes.
    if total_bytes == Some(0) && next_chunk.is_none() && !verify {
        if let Some(tx) = &progress_tx {
            let _ = tx.try_send(TransferProgress {
                transfer_id: transfer_id.clone(),
                direction,
                state: TransferState::Running,
                source_path: source_path.into(),
                dest_path: dest_path.into(),
                bytes_transferred: 0,
                total_bytes,
                bytes_per_sec: 0,
                error: None,
                checkpoint: None,
            });
        }
    }
    let started = Instant::now();
    let mut transferred = start_offset;
    controller.transferred.store(transferred, Ordering::Relaxed);
    let mut last_emit = Instant::now() - Duration::from_secs(1);

    let controlled_writer = dest
        .pipelined_writer()
        .filter(|_| controller.parent_paused.is_some() || controller.pause_receipt.is_some() || controller.archive);
    let (gate_res, write_res) = if verify && next_chunk.is_none() {
        (Ok(()), Ok(0))
    } else if controlled_writer.is_some() || local_writer.is_some() {
        let mut paused_child = false;
        let mut progress = |confirmed, state| {
            transferred = confirmed;
            controller.transferred.store(confirmed, Ordering::Relaxed);
            paused_child |= state == TransferState::Paused && controller.parent_paused.is_some();
            // A short tail may finish inside the throttle interval, then block on CLOSE.
            if state == TransferState::Paused
                || (paused_child && total_bytes == Some(confirmed))
                || last_emit.elapsed() >= TRANSFER_PROGRESS_THROTTLE
            {
                last_emit = Instant::now();
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let speed = if state == TransferState::Paused {
                    0
                } else {
                    ((confirmed.saturating_sub(start_offset)) as f64 / elapsed) as u64
                };
                report(confirmed, state, speed);
            }
        };
        let result = if let Some(writer) = local_writer {
            writer.write_folder_download(
                dest_path, start_offset, next_chunk, raw_rx, &controller, &mut progress,
            ).await
        } else {
            let upload = ControlledUpload { control: &controller, progress: &mut progress };
            controlled_writer.unwrap().write_pipelined(
                dest_path, start_offset, next_chunk, raw_rx, write_cancel, Some(upload),
            ).await
        };
        (Ok(()), result)
    } else {
        let (gated_tx, gated_rx) = async_channel::bounded::<Bytes>(PIPELINE_DEPTH * 2);
        let dst_path = dest_path.to_string();
        let expected_size = total_bytes.map(|t| t.saturating_sub(start_offset));
        let writer_task = tokio::spawn(async move {
            dest.write_stream_sized(&dst_path, start_offset, expected_size, gated_rx, write_cancel)
                .await
        });
        let gate_res: Result<(), TransportError> = async {
            let mut frontier = ConcurrentRangeFrontier::new(start_offset);
            while let Some(chunk) = next_chunk.take() {
                while controller.is_paused() {
                    let paused_offset = frontier.contiguous_checkpoint();
                    if let Some(ptx) = &progress_tx {
                        let _ = ptx
                            .send(TransferProgress {
                                transfer_id: transfer_id.clone(),
                                direction,
                                state: TransferState::Paused,
                                source_path: source_path.to_string(),
                                dest_path: dest_path.to_string(),
                                bytes_transferred: paused_offset,
                                total_bytes,
                                bytes_per_sec: 0,
                                error: None,
                                checkpoint: Some(TransferCheckpoint {
                                    endpoint_fingerprint: endpoint_fingerprint.to_string(),
                                    source_path: source_path.to_string(),
                                    dest_path: dest_path.to_string(),
                                    offset: paused_offset,
                                    expected_size: total_bytes,
                                    modified_ms: src_stat.as_ref().map(|s| s.modified_ms),
                                }),
                            })
                            .await;
                    }
                    controller.wait_if_paused().await?;
                    controller.validate_resumed_source().await?;
                }
                if controller.cancel.is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                let n = chunk.len() as u64;
                let chunk_start = transferred;
                gated_tx
                    .send(chunk)
                    .await
                    .map_err(|_| TransportError::Io("destination writer aborted".into()))?;
                transferred = frontier.record_completed(chunk_start, n);
                controller.transferred.store(transferred, Ordering::Relaxed);

                if last_emit.elapsed() >= TRANSFER_PROGRESS_THROTTLE {
                    last_emit = Instant::now();
                    let elapsed = started.elapsed().as_secs_f64().max(0.001);
                    let speed =
                        ((transferred.saturating_sub(start_offset)) as f64 / elapsed) as u64;
                    report(transferred, TransferState::Running, speed);
                }
                next_chunk = raw_rx.recv().await.ok();
            }
            Ok(())
        }
        .await;

        drop(gated_tx);
        drop(raw_rx);
        let write_res = writer_task
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        (gate_res, write_res)
    };
    let read_res = match reader_task {
        Some(task) => task.await.map_err(|e| TransportError::Io(e.to_string()))?,
        None => Ok(0),
    };

    let final_err = write_res
        .err()
        .or_else(|| gate_res.err())
        .or_else(|| read_res.err());

    let elapsed = started.elapsed().as_secs_f64().max(0.001);
    let speed = ((transferred.saturating_sub(start_offset)) as f64 / elapsed) as u64;
    let checkpoint = TransferCheckpoint {
        endpoint_fingerprint: endpoint_fingerprint.to_string(),
        source_path: source_path.to_string(),
        dest_path: dest_path.to_string(),
        offset: transferred,
        expected_size: total_bytes,
        modified_ms: src_stat.as_ref().map(|s| s.modified_ms),
    };

    if let Some(err) = final_err {
        let state = if matches!(err, TransportError::Cancelled) {
            TransferState::Cancelled
        } else {
            TransferState::Failed
        };
        let failed = TransferProgress {
            transfer_id,
            direction,
            state,
            source_path: source_path.to_string(),
            dest_path: dest_path.to_string(),
            bytes_transferred: transferred,
            total_bytes,
            bytes_per_sec: speed,
            error: Some(err.to_string()),
            checkpoint: Some(checkpoint),
        };
        if let Some(ref ptx) = progress_tx {
            let _ = ptx.send(failed).await;
        }
        return Err(err);
    }

    // Once the stream closes successfully the wire length is authoritative
    // for sources whose size could not be determined before the first read.
    let total_bytes = if remote_source {
        total_bytes.or(Some(transferred))
    } else {
        total_bytes
    };
    let done = TransferProgress {
        transfer_id,
        direction,
        state: TransferState::Completed,
        source_path: source_path.to_string(),
        dest_path: dest_path.to_string(),
        bytes_transferred: transferred,
        total_bytes,
        bytes_per_sec: speed,
        error: None,
        checkpoint: Some(TransferCheckpoint { expected_size: total_bytes, ..checkpoint }),
    };
    if let Some(ref ptx) = progress_tx {
        let _ = ptx.send(done.clone()).await;
    }
    Ok(done)
}

// The reader must still close its remote handle when the saved range ends
// inside a packet. Only our own cancellation at the snapshot boundary is OK.
async fn read_snapshot(
    source: &dyn SftpSession,
    path: &str,
    end: u64,
    output: async_channel::Sender<Bytes>,
    cancel: CancellationToken,
) -> Result<u64, TransportError> {
    let stop = cancel.child_token();
    let (tx, rx) = async_channel::bounded::<Bytes>(2);
    let read = source.read_stream(path, 0, tx, stop.clone());
    let forward = async move {
        let mut sent = 0;
        while let Ok(mut chunk) = rx.recv().await {
            chunk.truncate((end - sent).min(chunk.len() as u64) as usize);
            sent += chunk.len() as u64;
            if !chunk.is_empty() && output.send(chunk).await.is_err() {
                return Err(TransportError::Cancelled);
            }
            if sent == end {
                stop.cancel();
                return Ok((sent, true));
            }
        }
        Ok((sent, false))
    };
    let (result, forwarded) = tokio::join!(read, forward);
    let (sent, stopped) = forwarded?;
    match result {
        Err(TransportError::Cancelled) if stopped && !cancel.is_cancelled() => Ok(sent),
        other => other.map(|_| sent),
    }
}

#[cfg(test)]
mod pause_source_tests {
    use super::*;

    #[tokio::test]
    async fn pipelined_pause_rejects_rewritten_source_before_next_write() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        std::fs::write(&source, b"AAAABBBB").unwrap();
        let mut control = TransferController::new();
        control.pause_source = LocalPauseSource::capture(
            source.clone(), true, control.cancel_token(),
        ).await.unwrap().map(Arc::new);
        assert!(control.pause_source.is_some());
        control.pause();
        let (tx, rx) = async_channel::bounded(1);
        drop(tx);
        let (_disconnect, connected) = watch::channel(false);
        let (paused_tx, paused_rx) = async_channel::bounded(1);
        let mut progress = |offset, state| {
            if state == TransferState::Paused {
                let _ = paused_tx.try_send(offset);
            }
        };
        let mut writes = 0;
        let result = russh_session::write_window(
            4, Some(Bytes::from_static(b"BBBB")), rx,
            control.cancel_token(), connected, 2,
            Some(russh_session::ControlledUpload { control: &control, progress: &mut progress }),
            |_, _| {
                writes += 1;
                Ok(std::future::ready(Ok(())))
            },
        );
        let (result, ()) = tokio::join!(result, async {
            assert_eq!(tokio::time::timeout(Duration::from_secs(3), paused_rx.recv()).await.unwrap().unwrap(), 4);
            std::fs::write(&source, b"CCCCDDDD").unwrap();
            control.resume();
        });
        assert!(result.is_err());
        assert_eq!(writes, 0, "no stale suffix may reach the next WRITE");
    }
}
