use super::*;

/// Guard detecting ZMODEM `ZSINIT` (frame type 0x02) hex/bin headers.
pub fn is_zsinit_frame(frame: &[u8]) -> bool {
    frame.starts_with(b"**\x18B02")
        || frame.starts_with(b"*\x18A\x02")
        || frame.starts_with(b"*\x18C\x02")
}

pub(super) async fn send_files(
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    mut wire: Vec<u8>,
    entries: Vec<UploadEntry>,
    status: &watch::Sender<Progress>,
    skip_initial_zrqinit: bool,
    initial_rz_echo: Option<&[u8]>,
) -> anyhow::Result<SendFilesOutcome> {
    let mut files: VecDeque<UploadEntry> = entries.into();
    let count = files.len();
    let mut sender = Sender::new()?;
    let mut suppressed_initial_zrqinit = skip_initial_zrqinit;
    let mut echo_suppressor = PendingEchoSuppressor::default();
    if let Some(cmd) = initial_rz_echo {
        echo_suppressor.record_rz_drop_echo(cmd, std::time::Instant::now());
    }
    let mut current: Option<tokio::fs::File> = None;
    let mut current_entry: Option<UploadEntry> = None;
    let mut skipped_offer_indices = Vec::new();
    let mut completed_names = Vec::new();
    let mut progress = Progress::default();
    let mut started = std::time::Instant::now();
    let mut next = true;
    let mut eof_sent = false;
    let mut session_done = false;
    let mut displayed: Option<oneshot::Sender<Bytes>> = None;
    let mut timeouts = 0;
    let mut consecutive_cancel = 0;
    loop {
        if next {
            if let Some(entry) = files.pop_front() {
                current = Some(tokio::fs::File::open(&entry.path).await?);
                eof_sent = false;
                sender.start_file(FileInfo::new(
                    entry.name.as_bytes(),
                    Some(Position::new(entry.size)),
                ))?;
                progress = Progress {
                    name: entry.name.clone(),
                    total: u64::from(entry.size),
                    done: 0,
                    position: count - files.len(),
                    count,
                    ..Progress::default()
                };
                current_entry = Some(entry);
                started = std::time::Instant::now();
                status.send_replace(progress.clone());
            } else if !skipped_offer_indices.is_empty() {
                if let Some(reply) = displayed.take() {
                    let _ = oneshot::Sender::send(reply, Bytes::new());
                }
                return Ok(SendFilesOutcome {
                    skipped_offer_indices,
                    peer_cancelled: false,
                    completed_names,
                });
            } else {
                progress.finalizing = true;
                status.send_replace(progress.clone());
                sender.finish()?;
            }
            next = false;
        }
        match sender.poll() {
            Action::WriteWire(out) => {
                let byte_count = out.len();
                if suppressed_initial_zrqinit
                    && (out.starts_with(b"**\x18B00") || is_zsinit_frame(out))
                {
                    suppressed_initial_zrqinit = false;
                    sender.wire_written(byte_count);
                    continue;
                }
                suppressed_initial_zrqinit = false;
                if is_zeof_frame(out) {
                    eof_sent = true;
                    progress.done = progress.total;
                    progress.finalizing = true;
                    status.send_replace(progress.clone());
                }
                let encoded = pty_wire(out);
                echo_suppressor.record_outgoing(&encoded, std::time::Instant::now());
                transport.write_file_transfer(encoded).await?;
                sender.wire_written(byte_count);
            }
            Action::ReadFile { offset, max_len } => {
                let f = current.as_mut().context("No current upload")?;
                f.seek(std::io::SeekFrom::Start(offset.get().into()))
                    .await?;
                let mut bytes = vec![0; max_len];
                let read = f.read(&mut bytes).await?;
                sender.submit_file(&bytes[..read])?;
                progress.done = u64::from(offset.get()) + read as u64;
                let seconds = started.elapsed().as_secs_f64();
                if seconds >= 0.1 {
                    progress.bytes_per_second = (progress.done as f64 / seconds).round() as u64;
                }
                status.send_replace(progress.clone());
            }
            Action::Event(Event::FileCompleted) => {
                let finished = current_entry.take().context("No current upload entry")?;
                current = None;
                if !eof_sent {
                    skipped_offer_indices.push(finished.original_index);
                } else {
                    completed_names.push(finished.name);
                }
                next = true;
            }
            Action::Event(Event::SessionCompleted) => {
                // The sender still owes the receiver its final two "O" bytes.
                session_done = true;
            }
            Action::Event(Event::Aborted) => {
                if let Some(reply) = displayed.take() {
                    let _ = oneshot::Sender::send(reply, Bytes::new());
                }
                return Ok(SendFilesOutcome {
                    skipped_offer_indices,
                    peer_cancelled: true,
                    completed_names,
                });
            }
            Action::Idle => {
                if session_done {
                    if let Some(reply) = displayed.take() {
                        let tail = wire
                            .strip_prefix(b"\r\x8a")
                            .or_else(|| wire.strip_prefix(b"\r\n"))
                            .unwrap_or(&wire);
                        let tail = tail.strip_prefix(b"\x11").unwrap_or(tail);
                        let cleaned = echo_suppressor.strip_echoed(tail, std::time::Instant::now());
                        let _: Result<(), Bytes> =
                            oneshot::Sender::send(reply, Bytes::from(cleaned));
                    }
                    return Ok(SendFilesOutcome {
                        skipped_offer_indices,
                        peer_cancelled: false,
                        completed_names,
                    });
                }
                if !wire.is_empty() {
                    let consumed = sender.submit_wire(&wire)?;
                    if consumed == 0 {
                        bail!("ZMODEM receiver did not consume input");
                    }
                    wire.drain(..consumed);
                    continue;
                }
                if let Some(reply) = displayed.take() {
                    let _ = oneshot::Sender::send(reply, Bytes::new());
                }
                match tokio::time::timeout(Duration::from_secs(10), incoming.recv()).await {
                    Ok(Some(chunk)) => {
                        if peer_cancelled_bytes(&chunk.data, &mut consecutive_cancel) {
                            let _ = chunk.display.send(Bytes::new());
                            return Ok(SendFilesOutcome {
                                skipped_offer_indices,
                                peer_cancelled: true,
                                completed_names,
                            });
                        }
                        wire = chunk.data.to_vec();
                        displayed = Some(chunk.display);
                        timeouts = 0;
                    }
                    Ok(None) => bail!("Terminal disconnected"),
                    Err(_) => {
                        timeouts += 1;
                        if timeouts > 3 {
                            bail!("ZMODEM receiver stopped responding");
                        }
                        sender.timeout()?;
                    }
                }
            }
            _ => return Err(anyhow!("Unexpected ZMODEM sender state")),
        }
    }
}

pub(super) enum DrainResult<T> {
    Done(T),
    PeerCancelled,
}

pub(super) async fn run_while_draining<F, T>(
    incoming: &mut mpsc::Receiver<Chunk>,
    consecutive_cancel: &mut usize,
    fut: F,
) -> anyhow::Result<DrainResult<T>>
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(fut);
    loop {
        tokio::select! {
            biased;
            val = &mut fut => return Ok(DrainResult::Done(val)),
            chunk = incoming.recv() => {
                let chunk = chunk.context("Terminal disconnected")?;
                let cancelled = peer_cancelled_bytes(&chunk.data, consecutive_cancel);
                let _ = chunk.display.send(Bytes::new());
                if cancelled {
                    return Ok(DrainResult::PeerCancelled);
                }
            }
        }
    }
}

pub(super) struct CancelOnDrop(CancellationToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Debug)]
pub(super) struct PeerCancelledDuringPrompt;

impl std::fmt::Display for PeerCancelledDuringPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ZMODEM peer cancelled while awaiting overwrite decision")
    }
}

impl std::error::Error for PeerCancelledDuringPrompt {}

pub(super) struct RemoteOverwriteResolver<'a> {
    pub(super) incoming: &'a mut mpsc::Receiver<Chunk>,
    pub(super) consecutive_cancel: &'a mut usize,
    pub(super) overwrite_tx: &'a mpsc::Sender<OverwritePromptRequest>,
}

impl netcatty_upload_plan::OverwriteResolver for RemoteOverwriteResolver<'_> {
    async fn resolve<'a>(&'a mut self, filename: &'a str) -> anyhow::Result<OverwriteDecision> {
        match run_while_draining(
            self.incoming,
            self.consecutive_cancel,
            request_overwrite_decision(self.overwrite_tx, filename),
        )
        .await?
        {
            DrainResult::Done(decision) => Ok(decision),
            DrainResult::PeerCancelled => Err(anyhow::Error::new(PeerCancelledDuringPrompt)),
        }
    }
}

pub(super) async fn request_overwrite_decision(
    overwrite_tx: &mpsc::Sender<OverwritePromptRequest>,
    filename: &str,
) -> OverwriteDecision {
    let (respond, rx) = oneshot::channel();
    if overwrite_tx
        .send(OverwritePromptRequest {
            filename: filename.to_owned(),
            respond,
        })
        .await
        .is_err()
    {
        return OverwriteDecision {
            action: OverwriteAction::Cancel,
            apply_to_rest: false,
        };
    }
    match tokio::time::timeout(Duration::from_secs(120), rx).await {
        Ok(Ok(decision)) => decision,
        Ok(Err(_)) => OverwriteDecision {
            action: OverwriteAction::Cancel,
            apply_to_rest: false,
        },
        Err(_) => OverwriteDecision {
            action: OverwriteAction::Skip,
            apply_to_rest: false,
        },
    }
}

pub(super) fn build_zfin_header() -> Vec<u8> {
    let payload = [8u8, 0, 0, 0, 0];
    let crc = netcatty_transport::serial::crc16_xmodem(&payload).to_be_bytes();
    let mut out = Vec::from(b"**\x18B".as_slice());
    for byte in payload.into_iter().chain(crc) {
        out.extend_from_slice(format!("{byte:02x}").as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out
}

pub(super) fn find_valid_zfin_offset(buf: &[u8]) -> Option<usize> {
    const PREFIX: &[u8] = b"**\x18B08";
    const HEADER_HEX_LEN: usize = 18;
    for (pos, _) in buf
        .windows(PREFIX.len())
        .enumerate()
        .filter(|(_, w)| *w == PREFIX)
    {
        if pos + HEADER_HEX_LEN > buf.len() {
            continue;
        }
        let hex_slice = &buf[pos + 4..pos + HEADER_HEX_LEN];
        if !hex_slice.iter().all(u8::is_ascii_hexdigit) {
            continue;
        }
        let mut octets = [0u8; 7];
        for (target, digits) in octets.iter_mut().zip(hex_slice.chunks_exact(2)) {
            let [high, low] =
                [digits[0], digits[1]].map(|d| (d as char).to_digit(16).unwrap() as u8);
            *target = (high << 4) | low;
        }
        if netcatty_transport::serial::crc16_xmodem(&octets[..5]).to_be_bytes() == octets[5..] {
            return Some(pos);
        }
    }
    None
}

pub(super) async fn finish_remote_without_offers(
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    consecutive_cancel: &mut usize,
) -> anyhow::Result<RemoteTaskOutcome> {
    while let Ok(chunk) = incoming.try_recv() {
        let cancelled = peer_cancelled_bytes(&chunk.data, consecutive_cancel);
        let _ = chunk.display.send(Bytes::new());
        if cancelled {
            return Ok(RemoteTaskOutcome::PeerCancelled);
        }
    }

    let zfin = build_zfin_header();
    transport
        .write_file_transfer(Bytes::from(zfin.clone()))
        .await?;

    let mut pending = Vec::new();
    let mut timeouts = 0;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), incoming.recv()).await {
            Ok(Some(chunk)) => {
                if peer_cancelled_bytes(&chunk.data, consecutive_cancel) {
                    let _ = chunk.display.send(Bytes::new());
                    return Ok(RemoteTaskOutcome::PeerCancelled);
                }
                pending.extend_from_slice(&chunk.data);
                if let Some(pos) = find_valid_zfin_offset(&pending) {
                    let mut after = pos + 18;
                    if pending.get(after..after + 2) == Some(b"\r\n")
                        || pending.get(after..after + 2) == Some(b"\r\x8a")
                    {
                        after += 2;
                    }
                    if pending.get(after) == Some(&0x11) {
                        after += 1;
                    }
                    let tail = Bytes::copy_from_slice(&pending[after..]);
                    transport
                        .write_file_transfer(Bytes::from_static(b"OO"))
                        .await?;
                    let _ = chunk.display.send(tail);
                    return Ok(RemoteTaskOutcome::Complete(Vec::new()));
                }
                let _ = chunk.display.send(Bytes::new());
                if pending.len() > 64 {
                    let keep = pending.len() - 32;
                    pending.drain(..keep);
                }
                timeouts = 0;
            }
            Ok(None) => bail!("Terminal disconnected"),
            Err(_) => {
                timeouts += 1;
                if timeouts > 3 {
                    bail!("ZMODEM receiver stopped responding");
                }
                transport
                    .write_file_transfer(Bytes::from(zfin.clone()))
                    .await?;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn restore_accepted_modes(
    adapter: &LiveTerminalAdapter,
    probe: Option<&RemoteConflictProbe>,
    all_names: &[String],
    remove_indices: &[usize],
    skipped_indices: &[usize],
    incoming: &mut mpsc::Receiver<Chunk>,
    consecutive_cancel: &mut usize,
    cancel: &CancellationToken,
) -> anyhow::Result<bool> {
    let Some(probe) = probe else {
        return Ok(true);
    };
    let Some(conn) = adapter.current_ssh_connection() else {
        return Ok(true);
    };
    let restores: Vec<ModeRestore> = accepted_mode_restores(
        &probe.dir,
        all_names,
        remove_indices,
        skipped_indices,
        &probe.modes,
    );
    if restores.is_empty() {
        return Ok(true);
    }
    let transport_entries: Vec<netcatty_transport::ssh::ZmodemModeRestore> = restores
        .into_iter()
        .map(|entry| netcatty_transport::ssh::ZmodemModeRestore {
            path: entry.path,
            mode: entry.mode,
        })
        .collect();
    let chmod_guard = CancelOnDrop(cancel.child_token());
    let chmod_token = chmod_guard.0.clone();
    let chmod_res = match run_while_draining(
        incoming,
        consecutive_cancel,
        conn.restore_remote_modes(&transport_entries, chmod_token),
    )
    .await?
    {
        DrainResult::Done(res) => res,
        DrainResult::PeerCancelled => return Ok(false),
    };
    drop(chmod_guard);
    if let Err(err) = chmod_res {
        if matches!(err, netcatty_transport::TransportError::Cancelled) || cancel.is_cancelled() {
            return Ok(false);
        }
        eprintln!("[ZMODEM] restore_remote_modes failed: {err}");
    }
    Ok(true)
}

pub(super) enum RemoteTaskOutcome {
    Complete(Vec<String>),
    LocalCancelled,
    PeerCancelled,
    AlreadyAbortedError(anyhow::Error),
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_remote_upload(
    adapter: Arc<LiveTerminalAdapter>,
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    wire: Bytes,
    ssh_session_id: Option<String>,
    selection: &mut oneshot::Receiver<Option<Vec<PathBuf>>>,
    status: &watch::Sender<Progress>,
    overwrite_tx: &mpsc::Sender<OverwritePromptRequest>,
    cancel: &CancellationToken,
) -> anyhow::Result<RemoteTaskOutcome> {
    let mut consecutive_cancel = 0;
    let picked = loop {
        tokio::select! {
            biased;
            res = &mut *selection => match res {
                Ok(Some(paths)) if !paths.is_empty() => break paths,
                _ => return Ok(RemoteTaskOutcome::LocalCancelled),
            },
            chunk = incoming.recv() => {
                let chunk = chunk.context("Terminal disconnected")?;
                let cancelled = peer_cancelled_bytes(&chunk.data, &mut consecutive_cancel);
                let _ = chunk.display.send(Bytes::new());
                if cancelled {
                    return Ok(RemoteTaskOutcome::PeerCancelled);
                }
            }
        }
    };

    let entries = collect_files(picked).await?;
    let all_names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();

    let mut plan = netcatty_upload_plan::UploadPlan {
        offer_indices: (0..entries.len()).collect(),
        remove_indices: Vec::new(),
        aborted: false,
    };
    let mut probe_result: Option<RemoteConflictProbe> = None;

    if let (Some(sid), Some(conn)) = (ssh_session_id.as_deref(), adapter.current_ssh_connection()) {
        let probe_guard = CancelOnDrop(cancel.child_token());
        let probe_token = probe_guard.0.clone();
        let probe = match run_while_draining(
            incoming,
            &mut consecutive_cancel,
            conn.probe_zmodem_receive_conflicts(sid, &all_names, probe_token),
        )
        .await?
        {
            DrainResult::Done(probe) => probe,
            DrainResult::PeerCancelled => return Ok(RemoteTaskOutcome::PeerCancelled),
        };
        drop(probe_guard);

        if cancel.is_cancelled() {
            return Ok(RemoteTaskOutcome::LocalCancelled);
        }

        if let Some(probe) = probe {
            if !probe.dir.is_empty() && !probe.existing.is_empty() {
                let converted_probe = RemoteConflictProbe {
                    dir: probe.dir,
                    existing: probe.existing,
                    modes: probe.modes,
                };
                let plan_res = {
                    let mut resolver = RemoteOverwriteResolver {
                        incoming,
                        consecutive_cancel: &mut consecutive_cancel,
                        overwrite_tx,
                    };
                    netcatty_upload_plan::build_upload_plan_with(
                        &all_names,
                        &converted_probe.existing,
                        &mut resolver,
                    )
                    .await
                };

                match plan_res {
                    Ok(resolved) => plan = resolved,
                    Err(err) if err.is::<PeerCancelledDuringPrompt>() => {
                        return Ok(RemoteTaskOutcome::PeerCancelled);
                    }
                    Err(err) => return Err(err),
                }

                if cancel.is_cancelled() || plan.aborted {
                    return Ok(RemoteTaskOutcome::LocalCancelled);
                }

                if !plan.remove_indices.is_empty() {
                    let targets =
                        removal_targets(&converted_probe.dir, &all_names, &plan.remove_indices);
                    if !targets.is_empty() {
                        if cancel.is_cancelled() {
                            return Ok(RemoteTaskOutcome::LocalCancelled);
                        }
                        let rm_guard = CancelOnDrop(cancel.child_token());
                        let rm_token = rm_guard.0.clone();
                        let rm_res = match run_while_draining(
                            incoming,
                            &mut consecutive_cancel,
                            conn.remove_remote_files(&targets, rm_token),
                        )
                        .await?
                        {
                            DrainResult::Done(res) => res,
                            DrainResult::PeerCancelled => {
                                return Ok(RemoteTaskOutcome::PeerCancelled);
                            }
                        };
                        drop(rm_guard);
                        if let Err(err) = rm_res {
                            if matches!(err, netcatty_transport::TransportError::Cancelled)
                                || cancel.is_cancelled()
                            {
                                return Ok(RemoteTaskOutcome::LocalCancelled);
                            }
                            eprintln!("[ZMODEM] remove_remote_files failed; rz will skip: {err}");
                        }
                    }
                }
                probe_result = Some(converted_probe);
            }
        }
    }

    if plan.offer_indices.is_empty() {
        return finish_remote_without_offers(transport, incoming, &mut consecutive_cancel).await;
    }

    let offer_entries: Vec<UploadEntry> = plan
        .offer_indices
        .iter()
        .filter_map(|&idx| entries.get(idx).cloned())
        .collect();
    let offer_count = offer_entries.len();

    let send_outcome = send_files(
        transport,
        incoming,
        wire.to_vec(),
        offer_entries,
        status,
        true,
        None,
    )
    .await?;

    if send_outcome.peer_cancelled {
        return Ok(RemoteTaskOutcome::PeerCancelled);
    }

    if !send_outcome.skipped_offer_indices.is_empty() {
        finish_or_abort_after_zskip(transport, incoming, &mut consecutive_cancel, cancel).await;
        if !restore_accepted_modes(
            &adapter,
            probe_result.as_ref(),
            &all_names,
            &plan.remove_indices,
            &send_outcome.skipped_offer_indices,
            incoming,
            &mut consecutive_cancel,
            cancel,
        )
        .await?
        {
            return Ok(RemoteTaskOutcome::LocalCancelled);
        }
        let msg =
            format_skipped_error(&send_outcome.skipped_offer_indices, &all_names, offer_count);
        return Ok(RemoteTaskOutcome::AlreadyAbortedError(anyhow!(msg)));
    }

    if !restore_accepted_modes(
        &adapter,
        probe_result.as_ref(),
        &all_names,
        &plan.remove_indices,
        &[],
        incoming,
        &mut consecutive_cancel,
        cancel,
    )
    .await?
    {
        return Ok(RemoteTaskOutcome::LocalCancelled);
    }

    Ok(RemoteTaskOutcome::Complete(send_outcome.completed_names))
}

pub(super) enum DragDropStep {
    Done(Outcome, bool),
    RecoveredErr(anyhow::Error),
}

const RZ_PROBE_TIMEOUT_MS: u64 = 3_000;

enum OutOfBandRz {
    Present,
    Missing,
    Unavailable,
}

async fn probe_rz_out_of_band(
    ssh: Option<&SshClientConnection>,
    incoming: &mut mpsc::Receiver<Chunk>,
) -> anyhow::Result<OutOfBandRz> {
    let Some(conn) = ssh.filter(|conn| conn.allows_directory_probe() && !conn.is_single_channel())
    else {
        return Ok(OutOfBandRz::Unavailable);
    };
    let probe = conn.exec_one_shot_with_options(
        "sh -lc 'command -v rz >/dev/null 2>&1'",
        netcatty_transport::ExecOneShotOptions {
            opening_timeout_ms: Some(RZ_PROBE_TIMEOUT_MS),
            run_timeout_ms: Some(RZ_PROBE_TIMEOUT_MS),
            max_output_bytes: Some(1024),
            invalidate_on_open_timeout: false,
            invalidate_transport_on_abort: false,
            guard_single_channel_ssh: true,
            ..Default::default()
        },
    );
    tokio::pin!(probe);
    loop {
        tokio::select! {
            biased;
            result = &mut probe => {
                return Ok(match result {
                    Ok(out) if out.exit_code == 0 => OutOfBandRz::Present,
                    Ok(_) => OutOfBandRz::Missing,
                    Err(_) => OutOfBandRz::Unavailable,
                });
            }
            chunk = incoming.recv() => {
                let chunk = chunk.context("Terminal disconnected")?;
                let _ = chunk.display.send(chunk.data);
            }
        }
    }
}

pub(super) async fn send_drag_drop(
    transport: &dyn TerminalTransport,
    incoming: &mut mpsc::Receiver<Chunk>,
    paths: Vec<PathBuf>,
    fallback: bool,
    status: &watch::Sender<Progress>,
    ssh: Option<&SshClientConnection>,
) -> anyhow::Result<DragDropStep> {
    let entries = collect_files(paths).await?;
    let all_names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    let offer_count = entries.len();
    let mut rz_confirmed = false;
    if fallback {
        match probe_rz_out_of_band(ssh, incoming).await? {
            OutOfBandRz::Missing => return Ok(DragDropStep::Done(Outcome::Missing, false)),
            OutOfBandRz::Present => rz_confirmed = true,
            OutOfBandRz::Unavailable => {}
        }
    }
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let marker = format!("\x1b]1337;NetcattyRzMissing={nonce}\x07");
    let command = if fallback && !rz_confirmed {
        format!(" sh -lc 'if command -v rz >/dev/null 2>&1; then exec rz -y; else printf \"\\033]1337;NetcattyRzMissing={nonce}\\007\"; fi'\r")
    } else if fallback {
        " sh -lc 'exec rz -y'\r".into()
    } else {
        " rz -y\r".into()
    };
    let rz_echo_bytes = command.as_bytes().to_vec();
    let mut echo = DragDropCommandEcho::new(&rz_echo_bytes);
    transport.write_file_transfer(Bytes::from(command)).await?;
    let handshake = tokio::time::timeout(Duration::from_secs(15), async {
        let mut pending = Vec::new();
        loop {
            let chunk = incoming.recv().await.context("Terminal disconnected")?;
            match handshake(&mut pending, chunk, marker.as_bytes(), Some(&mut echo)) {
                Handshake::More => continue,
                result => return Ok::<_, anyhow::Error>(result),
            }
        }
    })
    .await;
    let wire = match handshake {
        Ok(Ok(Handshake::Ready(wire))) => wire,
        Ok(Ok(Handshake::Missing)) if fallback => {
            return Ok(DragDropStep::Done(Outcome::Missing, false))
        }
        Err(_) if fallback => {
            transport
                .write_file_transfer(Bytes::from_static(b"\x03"))
                .await?;
            return Ok(DragDropStep::Done(Outcome::Missing, false));
        }
        Ok(Err(e)) => return Err(e),
        _ => bail!("ZMODEM receiver did not start"),
    };

    let outcome = send_files(
        transport,
        incoming,
        wire,
        entries,
        status,
        false,
        Some(&rz_echo_bytes),
    )
    .await?;
    if outcome.peer_cancelled {
        return Ok(DragDropStep::Done(Outcome::Cancelled, false));
    }
    if !outcome.skipped_offer_indices.is_empty() {
        let mut consecutive_cancel = 0;
        let never = CancellationToken::new();
        finish_or_abort_after_zskip(transport, incoming, &mut consecutive_cancel, &never).await;
        return Ok(DragDropStep::RecoveredErr(anyhow!(format_skipped_error(
            &outcome.skipped_offer_indices,
            &all_names,
            offer_count,
        ))));
    }
    Ok(DragDropStep::Done(Outcome::Complete, false))
}
