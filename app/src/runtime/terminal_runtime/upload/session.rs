use super::*;

pub(super) struct Chunk {
    pub(super) data: Bytes,
    pub(super) display: oneshot::Sender<Bytes>,
}
pub(in crate::runtime::terminal_runtime) struct Capture {
    pub(super) source: Arc<dyn TerminalTransport>,
    pub(in crate::runtime::terminal_runtime) abort: CancellationToken,
    pub(super) id: uuid::Uuid,
    pub(super) incoming: mpsc::Sender<Chunk>,
}
#[derive(Clone, Default)]
pub(crate) struct Progress {
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub position: usize,
    pub count: usize,
    pub bytes_per_second: u64,
    pub finalizing: bool,
}
pub(crate) enum Outcome {
    Complete,
    Missing,
    Cancelled,
}
pub(crate) struct Upload {
    pub cancel: CancellationToken,
    pub progress: watch::Receiver<Progress>,
    pub result: tokio::task::JoinHandle<anyhow::Result<Outcome>>,
}

pub(crate) struct OverwritePromptRequest {
    pub filename: String,
    pub respond: oneshot::Sender<OverwriteDecision>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UploadOutcome {
    Complete(Vec<String>),
    Cancelled,
}

pub(crate) struct RemoteUpload {
    pub selection: oneshot::Sender<Option<Vec<PathBuf>>>,
    pub cancel: CancellationToken,
    pub progress: watch::Receiver<Progress>,
    pub overwrite_requests: mpsc::Receiver<OverwritePromptRequest>,
    pub result: tokio::task::JoinHandle<anyhow::Result<UploadOutcome>>,
}

pub(super) fn reserve(
    adapter: &LiveTerminalAdapter,
    source: &Arc<dyn TerminalTransport>,
    abort: CancellationToken,
) -> anyhow::Result<(uuid::Uuid, mpsc::Receiver<Chunk>)> {
    let mut slot = adapter.upload.lock();
    if slot.is_some() {
        bail!("A file transfer is already in progress");
    }
    let id = uuid::Uuid::new_v4();
    let (incoming, rx) = mpsc::channel(1);
    if !adapter
        .current_transport()
        .is_some_and(|current| Arc::ptr_eq(&current, source))
    {
        bail!("Terminal connection changed");
    }
    source.set_file_transfer_active(true);
    *slot = Some(Capture {
        source: source.clone(),
        id,
        incoming,
        abort,
    });
    Ok((id, rx))
}

pub(super) fn release(adapter: &LiveTerminalAdapter, id: uuid::Uuid) {
    let mut slot = adapter.upload.lock();
    if slot.as_ref().is_some_and(|s| s.id == id) {
        if let Some(job) = slot.take() {
            job.source.set_file_transfer_active(false);
        }
    }
}

// Keep completed downloads beside any existing file, including a symbolic link of the same name.
pub(super) fn publish(
    staged: tempfile::NamedTempFile,
    dir: &Path,
    name: &str,
) -> anyhow::Result<String> {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let suffix = name.strip_prefix(stem).unwrap_or("");
    let mut staged = staged;
    for n in 0..10_000 {
        let candidate = if n == 0 {
            name.to_owned()
        } else {
            format!("{stem} ({n}){suffix}")
        };
        match staged.persist_noclobber(dir.join(&candidate)) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => staged = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }
    bail!("No unused download filename")
}

impl TerminalSessionManager {
    pub(crate) fn start_file_upload(
        &self,
        id: &str,
        paths: Vec<PathBuf>,
        fallback: bool,
    ) -> anyhow::Result<Upload> {
        let session = self.sessions.get(id).context("Terminal session closed")?;
        session.adapter.start_drag_drop(
            paths,
            fallback,
            session.cancel.clone(),
            session.ui_events.clone(),
        )
    }
}

impl LiveTerminalAdapter {
    pub(super) fn start_drag_drop(
        self: &Arc<Self>,
        paths: Vec<PathBuf>,
        fallback: bool,
        closed: CancellationToken,
        ui: async_channel::Sender<TerminalByteEvent>,
    ) -> anyhow::Result<Upload> {
        let adapter = self.clone();
        let transport = self
            .current_transport()
            .context("Terminal transport closed")?;
        let cancel = closed.child_token();
        let (txid, mut rx) = reserve(&adapter, &transport, cancel.clone())?;
        let (progress, progress_rx) = watch::channel(Progress::default());
        let abort = cancel.clone();
        let job = self.tokio.spawn(async move {
            // Keep unconfirmed text outside the cancellable handshake future.
            let mut pending = Vec::new();
            let transfer = send_drag_drop(
                transport.as_ref(),
                &mut rx,
                paths,
                fallback,
                &progress,
                &mut pending,
            );
            let outcome = tokio::select! {
                biased;
                _ = closed.cancelled() => Ok(DragDropStep::Done(Outcome::Cancelled, false)),
                _ = abort.cancelled() => Ok(DragDropStep::Done(Outcome::Cancelled, true)),
                result = transfer => result,
            };
            if !pending.is_empty() && !closed.is_cancelled() {
                let text = transport.file_transfer_display_output(Bytes::from(pending));
                let _ = ui.send(TerminalByteEvent::output(text)).await;
            }
            let result = match outcome {
                Ok(DragDropStep::Done(res, needs_abort)) => {
                    if needs_abort && !closed.is_cancelled() {
                        abort_remote_rz(transport.as_ref(), &mut rx, &closed).await;
                    }
                    Ok(res)
                }
                Ok(DragDropStep::RecoveredErr(err)) => Err(err),
                Err(err) => {
                    if !closed.is_cancelled() {
                        abort_remote_rz(transport.as_ref(), &mut rx, &closed).await;
                    }
                    Err(err)
                }
            };
            release(&adapter, txid);
            result
        });
        Ok(Upload {
            cancel,
            progress: progress_rx,
            result: job,
        })
    }
}

pub(in crate::runtime::terminal_runtime) fn start_remote(
    adapter: &Arc<LiveTerminalAdapter>,
    source: &Arc<dyn TerminalTransport>,
    closed: &CancellationToken,
    wire: Bytes,
    ssh_session_id: Option<String>,
) -> anyhow::Result<RemoteUpload> {
    let stop = closed.child_token();
    let (txid, mut incoming) = reserve(adapter, source, stop.clone())?;
    let (selection_tx, mut selection_rx) = oneshot::channel();
    let (progress_tx, progress_rx) = watch::channel(Progress::default());
    let (overwrite_tx, overwrite_rx) = mpsc::channel(1);
    let owner = Arc::clone(adapter);
    let source = Arc::clone(source);
    let cancel = stop.clone();
    let closed = closed.clone();

    let result = adapter.tokio.spawn(async move {
        let inner = run_remote_upload(
            Arc::clone(&owner),
            source.as_ref(),
            &mut incoming,
            wire,
            ssh_session_id,
            &mut selection_rx,
            &progress_tx,
            &overwrite_tx,
            &stop,
        );
        let task_result = tokio::select! {
            biased;
            _ = closed.cancelled() => Ok(RemoteTaskOutcome::PeerCancelled),
            _ = stop.cancelled() => Ok(RemoteTaskOutcome::LocalCancelled),
            res = inner => res,
        };
        let final_result = match task_result {
            Ok(RemoteTaskOutcome::Complete(names)) => Ok(UploadOutcome::Complete(names)),
            Ok(RemoteTaskOutcome::PeerCancelled) => Ok(UploadOutcome::Cancelled),
            Ok(RemoteTaskOutcome::LocalCancelled) => {
                abort_remote_rz(source.as_ref(), &mut incoming, &closed).await;
                Ok(UploadOutcome::Cancelled)
            }
            Ok(RemoteTaskOutcome::AlreadyAbortedError(err)) => Err(err),
            Err(err) => {
                abort_remote_rz(source.as_ref(), &mut incoming, &closed).await;
                Err(err)
            }
        };
        release(&owner, txid);
        final_result
    });

    Ok(RemoteUpload {
        selection: selection_tx,
        cancel,
        progress: progress_rx,
        overwrite_requests: overwrite_rx,
        result,
    })
}

impl LiveTerminalAdapter {
    pub(in crate::runtime::terminal_runtime) async fn filter_upload_output(
        &self,
        bytes: Bytes,
        transfer_source: Option<&dyn TerminalTransport>,
    ) -> Bytes {
        let endpoint = self.upload.lock().as_ref().map(|s| s.incoming.clone());
        let Some(tx) = endpoint else { return bytes };
        let (reply, due) = oneshot::channel();
        if tx
            .send(Chunk {
                data: bytes.clone(),
                display: reply,
            })
            .await
            .is_err()
        {
            return bytes;
        }
        let readable = due.await.unwrap_or_default();
        match transfer_source {
            Some(source) if !readable.is_empty() => source.file_transfer_display_output(readable),
            _ => readable,
        }
    }
}

#[derive(Debug)]
pub(super) enum Handshake {
    More,
    Ready(Vec<u8>),
    Missing,
}
pub(super) const RZ: &[u8] = b"**\x18B01";

/// Match one echo of this upload's command, never a generic shell pattern.
pub(super) struct DragDropCommandEcho<'a> {
    command: &'a [u8],
    pending_lf: bool,
    last_displayed: Option<u8>,
}

impl<'a> DragDropCommandEcho<'a> {
    pub(super) fn new(command: &'a [u8]) -> Self {
        Self {
            command,
            pending_lf: false,
            last_displayed: None,
        }
    }

    pub(super) fn unmatched_command(&self) -> Option<&[u8]> {
        (!self.command.is_empty()).then_some(self.command)
    }

    // Keep an incomplete candidate verbatim so mismatches and cancellation
    // can release even the original cursor motion, not normalized output.
    fn strip(&mut self, bytes: &mut Vec<u8>) -> usize {
        if self.pending_lf && !bytes.is_empty() {
            self.pending_lf = false;
            if bytes[0] == b'\n' {
                bytes.remove(0);
            }
        }
        let Some(command) = self.unmatched_command() else {
            return 0;
        };
        'candidate: for start in 0..bytes.len() {
            let mut pos = start;
            for (i, &expected) in command.iter().enumerate() {
                // At a soft wrap Readline may redraw the last column: x\rx.
                if i > 0 && expected != b'\r' && bytes.get(pos) == Some(&b'\r') {
                    if pos + 1 == bytes.len() {
                        return bytes.len() - start;
                    }
                    if bytes[pos + 1] != command[i - 1] {
                        continue 'candidate;
                    }
                    pos += 2;
                }
                match bytes.get(pos) {
                    None => return bytes.len() - start,
                    Some(&byte) if byte == expected => pos += 1,
                    _ => continue 'candidate,
                }
            }
            self.pending_lf = pos == bytes.len();
            if bytes.get(pos) == Some(&b'\n') {
                pos += 1;
            }
            // Hide the command, not the line break separating the two prompts.
            bytes.splice(start..pos, *b"\r\n");
            self.command = &[];
            break;
        }
        0
    }
}

pub(super) fn handshake(
    pending: &mut Vec<u8>,
    chunk: Chunk,
    marker: &[u8],
    mut echo: Option<&mut DragDropCommandEcho<'_>>,
) -> Handshake {
    pending.extend_from_slice(&chunk.data);
    if let Some(start) = pending.windows(RZ.len()).position(|b| b == RZ) {
        let wire = pending.split_off(start);
        if let Some(echo) = echo {
            echo.strip(pending);
            // rz can start its first frame immediately after unterminated text.
            // Finish only a matched drop's display line, never the wire bytes.
            if echo.unmatched_command().is_none() {
                match pending.last().copied().or(echo.last_displayed) {
                    Some(b'\n') | None => {}
                    Some(b'\r') => pending.push(b'\n'),
                    Some(_) => pending.extend_from_slice(b"\r\n"),
                }
            }
        }
        let _ = chunk.display.send(Bytes::from(std::mem::take(pending)));
        return Handshake::Ready(wire);
    }
    if !marker.is_empty() {
        if let Some(start) = pending.windows(marker.len()).position(|b| b == marker) {
            let tail = pending.split_off(start + marker.len());
            pending.truncate(start);
            if let Some(echo) = echo {
                echo.strip(pending);
            }
            let mut shown = std::mem::take(pending);
            shown.extend(tail);
            let _ = chunk.display.send(Bytes::from(shown));
            return Handshake::Missing;
        }
    }
    let partial_echo = echo.as_deref_mut().map_or(0, |echo| echo.strip(pending));
    let keep = (1..=pending
        .len()
        .min(marker.len().max(RZ.len()).saturating_sub(1)))
        .rev()
        .find(|&n| {
            [RZ, marker].iter().any(|needle| {
                !needle.is_empty() && needle.starts_with(&pending[pending.len() - n..])
            })
        })
        .unwrap_or(0);
    let tail = pending.split_off(pending.len() - keep.max(partial_echo));
    if let (Some(echo), Some(&last)) = (echo, pending.last()) {
        echo.last_displayed = Some(last);
    }
    let _ = chunk
        .display
        .send(Bytes::from(std::mem::replace(pending, tail)));
    Handshake::More
}

/// A PTY may consume control characters that a pipe transports unchanged.
/// Apply ZDLE escaping to every remaining control byte inside a binary frame.
/// Already escaped bytes, subpacket endings, and hex-header line endings retain their wire format.
pub(super) fn pty_wire(frame: &[u8]) -> Bytes {
    if frame.starts_with(b"**\x18B") {
        return Bytes::copy_from_slice(frame);
    }
    let mut out = Vec::with_capacity(frame.len());
    let mut input = frame.iter().copied();
    while let Some(byte) = input.next() {
        match byte {
            0x18 => {
                out.push(byte);
                if let Some(escaped) = input.next() {
                    out.push(escaped);
                }
            }
            b if b & 0x60 == 0 => out.extend_from_slice(&[0x18, b ^ 0x40]),
            b => out.push(b),
        }
    }
    Bytes::from(out)
}

#[derive(Clone)]
pub(super) struct UploadEntry {
    pub(super) original_index: usize,
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) size: u32,
}

pub(super) async fn collect_files(paths: Vec<PathBuf>) -> anyhow::Result<Vec<UploadEntry>> {
    let mut files = Vec::new();
    let mut visiting: VecDeque<_> = paths.into();
    while let Some(path) = visiting.pop_front() {
        let meta = tokio::fs::symlink_metadata(&path).await?;
        if meta.is_dir() {
            let mut directory = tokio::fs::read_dir(&path).await?;
            while let Some(entry) = directory.next_entry().await? {
                visiting.push_back(entry.path());
            }
        } else if meta.is_file()
            || (meta.is_symlink() && tokio::fs::metadata(&path).await?.is_file())
        {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .context("File name cannot be sent")?
                .to_owned();
            if name.contains(['\r', '\n', '\0']) {
                bail!("File name cannot be sent");
            }
            let size: u32 = tokio::fs::metadata(&path)
                .await?
                .len()
                .try_into()
                .context("File exceeds the ZMODEM limit")?;
            let original_index = files.len();
            files.push(UploadEntry {
                original_index,
                path,
                name,
                size,
            });
        }
    }
    if files.is_empty() {
        bail!("No files to upload");
    }
    Ok(files)
}

pub(super) fn peer_cancelled_bytes(bytes: &[u8], consecutive: &mut usize) -> bool {
    for &byte in bytes {
        *consecutive = if byte == 0x18 { *consecutive + 1 } else { 0 };
        if *consecutive >= 5 {
            return true;
        }
    }
    false
}

pub(super) fn is_zeof_frame(out: &[u8]) -> bool {
    // zmodem2 reports both ZSKIP and an accepted file as FileCompleted.
    // An accepted file (including an empty one) transmits ZEOF (frame 11) in ZBIN32, ZBIN16, or ZHEX.
    if let Some(frame) = out
        .strip_prefix(b"*\x18C")
        .or_else(|| out.strip_prefix(b"*\x18A"))
    {
        return frame.first() == Some(&11) || frame.starts_with(&[0x18, 11 ^ 0x40]);
    }
    out.starts_with(b"**\x18B0b") || out.starts_with(b"**\x18B0B")
}

pub(super) fn format_skipped_error(
    skipped_offer_indices: &[usize],
    names: &[String],
    total_offered: usize,
) -> String {
    let listed = skipped_offer_indices
        .iter()
        .filter_map(|&idx| names.get(idx).map(String::as_str))
        .collect::<Vec<_>>()
        .join(", ");
    if skipped_offer_indices.len() == total_offered {
        format!(
            "Remote protected existing files and skipped the upload (not overwritten): {listed}"
        )
    } else {
        format!("Remote skipped some files (not overwritten): {listed}")
    }
}

pub(super) fn strip_zmodem_hex_headers(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"**\x18B")
            && i + 20 <= bytes.len()
            && bytes[i + 4..i + 18].iter().all(u8::is_ascii_hexdigit)
            && bytes[i + 18] == b'\r'
            && matches!(bytes[i + 19], b'\n' | 0x8a)
        {
            i += 20;
            if bytes.get(i) == Some(&0x11) {
                i += 1;
            }
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

pub(super) fn looks_like_residual_zmodem_data(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|&byte| matches!(byte, 0x18 | 0x08 | 0x11 | 0x13 | b'\r' | b'\n'))
}

pub(super) async fn abort_remote_rz(
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    closed: &CancellationToken,
) {
    if closed.is_cancelled() {
        return;
    }
    // lrzsz canit(): cancel a live binary receiver, then interrupt an unstarted or raw-mode rz.
    let mut canit = vec![0x18; 10];
    canit.extend_from_slice(&[0x08; 10]);
    if !matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            transport.write_file_transfer(Bytes::from(canit)),
        )
        .await,
        Ok(Ok(()))
    ) {
        return;
    }

    let deadline = tokio::time::Instant::now() + Duration::from_millis(120);
    loop {
        tokio::select! {
            biased;
            _ = closed.cancelled() => return,
            _ = tokio::time::sleep_until(deadline) => break,
            recv = incoming.recv() => match recv {
                Some(chunk) => {
                    let stripped = strip_zmodem_hex_headers(&chunk.data);
                    if looks_like_residual_zmodem_data(&stripped) {
                        let _ = chunk.display.send(Bytes::new());
                    } else {
                        let _ = chunk.display.send(Bytes::from(stripped));
                    }
                }
                None => return,
            }
        }
    }

    if !closed.is_cancelled() {
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            transport.write_file_transfer(Bytes::from_static(&[3])),
        )
        .await;
        // Let the kernel tty SIGINT / input-flush settle before releasing the slot
        // so an immediate next command is not discarded by the trailing Ctrl+C.
        let settle = tokio::time::Instant::now() + Duration::from_millis(70);
        loop {
            tokio::select! {
                biased;
                _ = closed.cancelled() => return,
                _ = tokio::time::sleep_until(settle) => break,
                recv = incoming.recv() => match recv {
                    Some(chunk) => {
                        let stripped = strip_zmodem_hex_headers(&chunk.data);
                        if looks_like_residual_zmodem_data(&stripped) {
                            let _ = chunk.display.send(Bytes::new());
                        } else {
                            let _ = chunk.display.send(Bytes::from(stripped));
                        }
                    }
                    None => return,
                }
            }
        }
    }
}

pub(super) async fn finish_or_abort_after_zskip(
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    consecutive_cancel: &mut usize,
    closed: &CancellationToken,
) {
    // Closing cleanly with ZFIN/OO lets lrzsz `rz` restore TTY termios and avoids
    // a double-free crash in lrzsz when receiving CAN immediately after ZSKIP.
    if matches!(
        tokio::time::timeout(
            Duration::from_secs(2),
            finish_remote_without_offers(transport, incoming, consecutive_cancel),
        )
        .await,
        Ok(Ok(
            RemoteTaskOutcome::Complete(_) | RemoteTaskOutcome::PeerCancelled
        ))
    ) {
        return;
    }
    abort_remote_rz(transport, incoming, closed).await;
}

pub(super) struct SendFilesOutcome {
    pub(super) skipped_offer_indices: Vec<usize>,
    pub(super) peer_cancelled: bool,
    pub(super) completed_names: Vec<String>,
}

/// ZMODEM outgoing echo stripper (1500ms window), 5s drag-drop `rz -y` echo suppression,
/// and `ZSINIT` frame guard (`electron/bridges/zmodemHelper.cjs:142-270`).
#[derive(Debug, Default)]
pub struct PendingEchoSuppressor {
    pub(super) pending: Vec<(Vec<u8>, std::time::Instant, std::time::Duration)>,
}

impl PendingEchoSuppressor {
    pub const OUTGOING_ECHO_TTL: std::time::Duration = std::time::Duration::from_millis(1500);
    pub const RZ_DROP_ECHO_TTL: std::time::Duration = std::time::Duration::from_secs(5);

    pub fn record_outgoing(&mut self, bytes: &[u8], now: std::time::Instant) {
        if !bytes.is_empty() {
            self.pending
                .push((bytes.to_vec(), now, Self::OUTGOING_ECHO_TTL));
        }
    }

    pub fn record_rz_drop_echo(&mut self, command: &[u8], now: std::time::Instant) {
        if !command.is_empty() {
            self.pending
                .push((command.to_vec(), now, Self::RZ_DROP_ECHO_TTL));
        }
    }

    pub fn strip_echoed(&mut self, incoming: &[u8], now: std::time::Instant) -> Vec<u8> {
        self.pending
            .retain(|(_, ts, ttl)| now.saturating_duration_since(*ts) <= *ttl);
        if self.pending.is_empty() || incoming.is_empty() {
            return incoming.to_vec();
        }
        let mut remaining = incoming;
        let mut out = Vec::with_capacity(incoming.len());
        while !remaining.is_empty() {
            let mut matched = false;
            for idx in 0..self.pending.len() {
                let needle = &self.pending[idx].0;
                if !needle.is_empty() && remaining.starts_with(needle) {
                    remaining = &remaining[needle.len()..];
                    self.pending.remove(idx);
                    matched = true;
                    break;
                }
            }
            if !matched {
                out.push(remaining[0]);
                remaining = &remaining[1..];
            }
        }
        out
    }
}
