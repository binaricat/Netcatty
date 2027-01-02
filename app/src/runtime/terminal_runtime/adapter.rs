use super::*;

/// `netcatty_terminal::TerminalByteSink` implementation backed by a live
/// `Arc<dyn netcatty_transport::TerminalTransport>` on the shared Tokio runtime.
///
/// Uses a dedicated out-of-band priority lane for `send_interrupt()` (`0x03` / SIGINT)
/// so Ctrl+C is never queued behind bulk writes (#15 #2).
pub struct LiveTerminalAdapter {
    pub(super) recording: Arc<AttemptSessionLog>,
    stats_control: std::sync::OnceLock<tokio::sync::watch::Sender<super::manager_transport::ServerStatsControl>>,
    script_recording_paused: AtomicBool,
    pub(super) configurable_encoding: AtomicBool,
    pub(super) input_version: Arc<AtomicU64>,
    pub(super) upload: Mutex<Option<upload::Capture>>,
    pub(super) tokio: TokioHandle,
    pub(super) transport: Arc<RwLock<Option<Arc<dyn TerminalTransport>>>>,
    pub(super) ssh_connection: Arc<RwLock<Option<Arc<SshClientConnection>>>>,
    pub(super) compose_source: Arc<compose_context::SessionContextSource>,
    pub(super) write_tx: async_channel::Sender<AdapterCommand>,
    pub(super) closed: Arc<AtomicBool>,
    resize_tx: tokio::sync::watch::Sender<(u16, u16)>,
    pub(super) serial_input: Option<SerialInput>,
    pub(super) telnet_local_echo: Option<Arc<AtomicBool>>,
    pub(super) input_write_policy: InputWritePolicy,
    pub(super) session_id: String,
    pub(super) on_input_bytes: Option<TerminalInputObserver>,
}

impl LiveTerminalAdapter {
    pub fn new(tokio: TokioHandle) -> Arc<Self> {
        Self::new_with_hooks(tokio, String::new(), None)
    }

    pub fn new_with_hooks(
        tokio: TokioHandle,
        session_id: String,
        on_input_bytes: Option<TerminalInputObserver>,
    ) -> Arc<Self> {
        let recording = AttemptSessionLog::new(tokio.clone(), 0);
        Self::with_recording(tokio, session_id, on_input_bytes, recording, None, None, None, InputWritePolicy::Whole)
    }

    pub(super) fn set_telnet_local_echo(&self, local_echo: bool) {
        if let Some(flag) = &self.telnet_local_echo {
            flag.store(local_echo, Ordering::Release);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_recording(
        tokio: TokioHandle,
        session_id: String,
        on_input_bytes: Option<TerminalInputObserver>,
        recording: Arc<AttemptSessionLog>,
        serial_input: Option<SerialInput>,
        telnet_local_echo: Option<Arc<AtomicBool>>,
        local_echo_ui: Option<async_channel::Sender<TerminalByteEvent>>,
        input_write_policy: InputWritePolicy,
    ) -> Arc<Self> {
        let (write_tx, write_rx) = async_channel::bounded::<AdapterCommand>(512);
        let (resize_tx, mut resize_rx) = tokio::sync::watch::channel((80, 24));
        let transport: Arc<RwLock<Option<Arc<dyn TerminalTransport>>>> =
            Arc::new(RwLock::new(None));
        let ssh_connection: Arc<RwLock<Option<Arc<SshClientConnection>>>> =
            Arc::new(RwLock::new(None));
        let closed = Arc::new(AtomicBool::new(false));

        // Background writer task preserves input ordering while remaining non-blocking on GPUI.
        let compose_source = Arc::new(compose_context::SessionContextSource {session_id: session_id.clone(), ..Default::default()});
        let log = recording.clone();
        let context_bg = compose_source.clone();
        let transport_bg = Arc::clone(&transport);
        let closed_bg = Arc::clone(&closed);
        let input_version = Arc::new(AtomicU64::new(0));
        let writer_version = Arc::clone(&input_version);
        let local_echo_ui = serial_input.as_ref().map(|input| input.ui.clone()).or(local_echo_ui);
        tokio.spawn(async move {
            loop {
                let cmd = tokio::select! {
                    biased;
                    changed = resize_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let (cols, rows) = *resize_rx.borrow_and_update();
                        let current = transport_bg.read().clone();
                        if !closed_bg.load(Ordering::Acquire) {
                            if let Some(t) = current {
                                let _ = t.resize(cols, rows).await;
                            }
                        }
                        continue;
                    }
                    cmd = write_rx.recv() => {
                        let Ok(cmd) = cmd else { break };
                        cmd
                    }
                };
                if closed_bg.load(Ordering::Acquire) {
                    break;
                }
                let current = transport_bg.read().clone();
                let Some(t) = current else {
                    continue;
                };
                match cmd {
                    AdapterCommand::BinaryMouse(bytes) => {
                        // Keep ordering with normal keys but bypass text encoding and logs.
                        let _ = t.write_classified(bytes).await;
                    }
                    AdapterCommand::Visible(write) => {
                        write.submit(t, &log, &context_bg).await;
                    }
                    AdapterCommand::Write { bytes, per_character, rewrites, local_echo, startup, on_written, completed, paced_version } => {
                        // A line may still be queued behind a slow write when the
                        // user types or interrupts. Cancel only paced input.
                        let superseded = || paced_version.is_some_and(|version| {
                            version != writer_version.load(Ordering::Acquire)
                        });
                        if superseded() {
                            if let Some(done) = completed {
                                let _ = done.try_send(false);
                            }
                            continue;
                        }
                        if let Some((echo, sensitive)) = local_echo {
                            if !sensitive {
                                log.append_output(&echo, now_millis()).await;
                            }
                            if let Some(ui) = &local_echo_ui {
                                let _ = ui.send(TerminalByteEvent::LocalEcho(Bytes::from(echo))).await;
                            }
                        }
                        let cancelled = startup && t.login_startup().is_some_and(|state| {
                            *state.borrow() == LoginStartup::Cancelled
                        });
                        let wrote = if cancelled {
                            false
                        } else if bytes.is_empty() {
                            true
                        } else {
                            log.before_write(&bytes, &rewrites).await;
                            !superseded() && write_terminal_input(t.as_ref(), &log, bytes, per_character).await
                        };
                        if wrote {
                            if let Some(notify) = on_written {
                                notify();
                            }
                        }
                        if let Some(completed) = completed {
                            let _ = completed.try_send(wrote);
                        }
                    }
                    AdapterCommand::PowerShellDirectory { target, current, result } => {
                        let local = context_bg.local.read().clone();
                        let wrote = if let Some(pty) = local {
                            let live: Arc<dyn TerminalTransport> = pty.clone();
                            Arc::ptr_eq(&live, &t)
                                && pty.win32_cwd(&context_bg.session_id).is_some()
                                && current()
                                && pty.write(compose_context::powershell_directory(&target)).await.is_ok()
                        } else { false };
                        let _ = result.try_send(wrote);
                    }
                    AdapterCommand::Context { cwd, bytes, revision, result } => {
                        let wrote = context_bg.matches_directory(&cwd).await
                            && context_bg.can_write(revision) && t.write(log.encode_input(bytes)).await.is_ok();
                        let _ = result.try_send(wrote);
                    }
                }
            }
        });

        Arc::new(Self {
            recording,
            serial_input,
            telnet_local_echo,
            input_write_policy,
            configurable_encoding: AtomicBool::new(false),
            input_version,
            upload: Mutex::new(None),
            tokio,
            transport,
            ssh_connection,
            compose_source,
            stats_control: Default::default(),
            script_recording_paused: AtomicBool::new(false),
            write_tx,
            closed,
            resize_tx,
            session_id,
            on_input_bytes,
        })
    }

    pub(super) fn enqueue_write(&self, bytes: Bytes, rewrite: Option<(String, String)>, kind: TerminalWrite, completed: Option<async_channel::Sender<bool>>) {
        self.enqueue_write_inner(bytes, rewrite, kind, completed, None, None);
    }

    fn enqueue_paced(&self, data: Bytes, kind: TerminalWrite, receipt: Option<async_channel::Sender<bool>>) {
        self.enqueue_write_inner(data, None, kind, receipt, None, Some(self.input_version()));
    }

    // ConPTY records carry key state for Windows, while the command tracker and
    // script recorder need logical bytes. Substitute only at the transport boundary.
    fn enqueue_write_inner(&self, mut bytes: Bytes, rewrite: Option<(String, String)>, mut kind: TerminalWrite, completed: Option<async_channel::Sender<bool>>, wire: Option<Bytes>, paced_version: Option<u64>) {
        if !self.closed.load(Ordering::Acquire) && !bytes.is_empty() && self.upload.lock().is_none() {
            self.compose_source.invalidate_input();
            if !matches!(kind, TerminalWrite::Untracked) {
                visible_command::note_input(&self.recording, &bytes);
            }
            if matches!(kind, TerminalWrite::User { .. }) {
                if let Some(transport) = self.transport.read().as_ref() {
                    transport.notify_user_input(&bytes);
                }
            }
            let mut local_echo = None;
            if let (Some(input), Ok(text)) = (&self.serial_input, std::str::from_utf8(&bytes)) {
                match (&mut *input.editor.lock(), kind) {
                    (SerialEditor::Line(editor), TerminalWrite::User { sensitive, recorded, .. }) => {
                        let (wire, echo, private) = editor.feed(text, input.local_echo, sensitive);
                        bytes = Bytes::from(wire);
                        local_echo = (!echo.is_empty()).then_some((echo, private));
                        kind = TerminalWrite::User { sensitive: private, per_character: false, recorded };
                    }
                    (SerialEditor::Character(editor), TerminalWrite::User { sensitive, .. }) => {
                        let (wire, echo) = editor.feed(text, input.local_echo, input.ctrl_h_backspace, |erased| {
                            if input.byte_oriented_backspace {
                                self.recording.encode_input(Bytes::copy_from_slice(erased.as_bytes())).len()
                            } else {
                                1
                            }
                        });
                        bytes = Bytes::from(wire);
                        local_echo = (!echo.is_empty()).then_some((echo, sensitive));
                    }
                    (SerialEditor::Character(editor), TerminalWrite::Editable { sensitive }) => {
                        let echo = editor.insert_editable(text, input.local_echo);
                        local_echo = (!echo.is_empty()).then_some((echo, sensitive));
                    }
                    _ => {}
                }
            } else if self
                .telnet_local_echo
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire))
            {
                if let (Some(sensitive), Ok(text)) = (
                    match kind {
                        TerminalWrite::User { sensitive, .. }
                        | TerminalWrite::Editable { sensitive } => Some(sensitive),
                        _ => None,
                    },
                    std::str::from_utf8(&bytes),
                ) {
                    let echo =
                        netcatty_terminal::input::telnet_local_echo::format_telnet_local_echo(text);
                    if !echo.is_empty() {
                        local_echo = Some((echo, sensitive));
                    }
                }
            }
            if bytes.is_empty() && local_echo.is_none() {
                if let Some(completed) = completed {
                    let _ = completed.try_send(true);
                }
                return;
            }
            let recording_paused = self.script_recording_paused.load(Ordering::Acquire);
            let on_written = if recording_paused {
                None
            } else {
                match kind {
                    TerminalWrite::User { sensitive, recorded, .. } if !bytes.is_empty() => {
                        // A broadcast never contributes text. Preserve a protected Enter
                        // so a peer recording can replay the missing prompt as a secret.
                        let recorded = recorded || (sensitive && matches!(bytes.as_ref(), b"\r" | b"\n"));
                        self.on_input_bytes.as_ref().and_then(|observe| observe(&self.session_id, &bytes, sensitive, recorded))
                    }
                    TerminalWrite::Automated { sensitive } | TerminalWrite::Editable { sensitive }
                        if !bytes.is_empty() =>
                    {
                        self.on_input_bytes.as_ref().and_then(|observe| observe(&self.session_id, &bytes, sensitive, false))
                    }
                    _ => None,
                }
            };
            // PTYs may echo LF as CRLF and consume bracketed-paste framing.
            // Register each visible line separately for replay and file logs.
            let rewrites = match kind {
                TerminalWrite::Editable { sensitive: true } | TerminalWrite::Automated { sensitive: true } => {
                    let text = std::str::from_utf8(&bytes).unwrap_or_default().trim_end_matches(['\r', '\n']);
                    let visible = text.strip_prefix("\x1b[200~")
                        .and_then(|body| body.strip_suffix("\x1b[201~"))
                        .unwrap_or(text);
                    visible.split(['\r', '\n'])
                        .filter(|line| !line.is_empty())
                        .map(|line| (line.to_owned(), "[sensitive]".to_owned()))
                        .collect()
                }
                _ => rewrite.into_iter().collect(),
            };
            let _ = self.write_tx.try_send(AdapterCommand::Write {
                paced_version,
                bytes: wire.unwrap_or(bytes),
                per_character: matches!(kind, TerminalWrite::User { per_character: true, .. }),
                rewrites,
                local_echo,
                startup: matches!(kind, TerminalWrite::Startup),
                on_written,
                completed,
            });
        }
    }

    pub(super) fn enqueue_user_input(&self, data: Bytes, sensitive: bool, per_character: bool, recorded: bool) {
        self.advance_input_version();
        if data.as_ref() == [3] {
            if let Some(stop) = self.upload.lock().as_ref().map(|job| job.abort.clone()) {
                stop.cancel();
                return;
            }
        }
        self.enqueue_write(data, None, TerminalWrite::User { sensitive, per_character, recorded }, None);
    }

    /// Attach or replace the active transport (used on initial connect and reconnect).
    pub fn attach_transport(&self, next: Arc<dyn TerminalTransport>) {
        self.closed.store(false, Ordering::Release);
        {
            let mut current = self.transport.write();
            if current.as_ref().is_some_and(|old| !Arc::ptr_eq(old, &next)) {
                self.advance_input_version();
            }
            if self.configurable_encoding.load(Ordering::Acquire) {
                next.set_text_encoding(self.recording.encoding());
            }
            *current = Some(Arc::clone(&next));
        }
        // Let the writer send the latest size to the new transport. A separate
        // attach-time resize can finish after a newer layout resize.
        self.resize_tx.send_modify(|_| {});
    }

    /// Record the underlying `SshClientConnection` so SFTP, Port Forwarding, and System Manager
    /// can open auxiliary channels over the live SSH session without reconnecting.
    pub fn attach_ssh_connection(&self, conn: Arc<SshClientConnection>) {
        *self.ssh_connection.write() = Some(conn);
    }

    /// Current active transport, if connected.
    pub fn current_transport(&self) -> Option<Arc<dyn TerminalTransport>> {
        self.transport.read().clone()
    }

    /// Current underlying SSH client connection, if this is an active SSH session.
    pub fn current_ssh_connection(&self) -> Option<Arc<SshClientConnection>> {
        self.ssh_connection.read().clone()
    }

    pub(super) fn stats_control(
        &self,
    ) -> &tokio::sync::watch::Sender<super::manager_transport::ServerStatsControl> {
        self.stats_control.get_or_init(|| {
            tokio::sync::watch::Sender::new(
                super::manager_transport::ServerStatsControl::default(),
            )
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

impl TerminalByteSink for LiveTerminalAdapter {
    fn set_server_stats_interval(&self, seconds: Option<u32>) {
        if seconds.is_none() && self.stats_control.get().is_none() {
            return;
        }
        self.stats_control().send_if_modified(|current| {
            // Only a visible toolbar requests an interval. After a remount the
            // new view may never have received the old window's show event.
            let resume = seconds.is_some() && current.hidden;
            if current.interval_secs == seconds && !resume {
                return false;
            }
            if resume {
                current.hidden = false;
            }
            current.interval_secs = seconds;
            true
        });
    }

    fn set_server_stats_visibility(&self, visible: bool) {
        let hidden = !visible;
        if !hidden && self.stats_control.get().is_none() {
            return;
        }
        self.stats_control().send_if_modified(|current| {
            if current.hidden == hidden {
                return false;
            }
            current.hidden = hidden;
            true
        });
    }

    fn request_server_stats_refresh(&self) {
        self.stats_control().send_modify(|current| {
            current.manual_refresh_seq = current.manual_refresh_seq.wrapping_add(1);
        });
    }

    fn set_script_recording_paused(&self, paused: bool) {
        self.script_recording_paused.store(paused, Ordering::Release);
    }

    fn encoding_change_blocked(&self) -> bool {
        self.serial_input.as_ref().is_some_and(|input| {
            input.byte_oriented_backspace &&
                matches!(&*input.editor.lock(), SerialEditor::Character(editor) if editor.has_pending_input())
        })
    }

    fn set_text_encoding(&self, charset: &str) {
        if self.configurable_encoding.load(Ordering::Acquire) {
            let current = self.transport.read();
            self.recording.set_encoding(charset);
            if let Some(transport) = current.as_ref() {
                transport.set_text_encoding(charset);
            }
        }
    }

    fn send_programmatic_command(&self, data: Bytes, sent: String, display: String) -> Option<async_channel::Receiver<bool>> {
        let (done, result) = async_channel::bounded(1);
        self.enqueue_write(data, Some((sent, display)), TerminalWrite::Untracked, Some(done));
        Some(result)
    }

    fn completion_shell_active(&self)->bool{
        !cfg!(unix) || self.compose_source.local.read().as_ref().is_none_or(|local|local.shell_foreground())
    }
    fn completion_paths(
        &self,
        request: netcatty_terminal::autocomplete::PathListingRequest,
    ) -> Option<async_channel::Receiver<Vec<(String, netcatty_terminal::autocomplete::PathEntryKind)>>> {
        self.compose_source.completion_paths(&self.tokio, request)
    }
    fn completion_rewrite_allowed(&self)->bool{
        self.ssh_connection.read().as_ref().is_none_or(|ssh|ssh.allows_line_replacement())
    }
    fn request_git_changes(&self, cwd: String, root: String) -> Option<async_channel::Receiver<Option<(usize, usize, usize)>>> {
        self.compose_source.read_local_worktree(&self.tokio, cwd, root, |cwd, root| async move {
            netcatty_transport::local_pty::probe_git_changes(&cwd, &root).await
        })
    }

    fn request_git_branches(&self, cwd: String, root: String) -> Option<async_channel::Receiver<Option<Vec<String>>>> {
        self.compose_source.read_local_worktree(&self.tokio, cwd, root, |cwd, root| async move {
            netcatty_transport::local_pty::probe_git_branches(&cwd, &root).await
        })
    }
    fn request_local_shell_cwd(&self) -> Option<async_channel::Receiver<Option<String>>> {
        let local_pid = self.compose_source.local.read().as_ref().and_then(|pty| pty.pid());
        let ssh = self.compose_source.ssh.read().clone().filter(|ssh| ssh.allows_directory_probe());
        if local_pid.is_none() && ssh.is_none() {return None}
        let id = self.compose_source.session_id.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.tokio.spawn(async move {
            let cwd = if let Some(pid)=local_pid {netcatty_transport::local_pty::probe_local_cwd(pid).await}
                else if let Some(ssh)=ssh {ssh.terminal_cwd_for_session(&id).await} else {None};
            let _ = tx.send(cwd).await;
        });
        Some(rx)
    }

    fn request_compose_context(&self, cwd: Option<String>, directories: bool) -> Option<async_channel::Receiver<netcatty_terminal::compose_context::ComposeContext>> {
        self.compose_source.request(&self.tokio, cwd, directories)
    }

    fn shell_foreground(&self) -> bool { self.compose_source.shell_foreground() && !self.is_closed() }


    fn change_powershell_directory(&self, target: String, current: netcatty_terminal::compose_context::CurrentPrompt) -> Option<async_channel::Receiver<bool>> {
        if self.is_closed() || !current() { return None; }
        let (result, rx) = async_channel::bounded(1);
        self.write_tx.try_send(AdapterCommand::PowerShellDirectory { target, current, result }).ok()?;
        Some(rx)
    }

    fn send_context_command(&self, cwd: String, bytes: Bytes) -> Option<async_channel::Receiver<bool>> {
        let revision = self.compose_source.revision.load(Ordering::Acquire);
        if !self.shell_foreground() {return None}
        let (tx,rx)=async_channel::bounded(1);
        self.write_tx.try_send(AdapterCommand::Context { cwd, bytes, revision, result:tx }).ok()?;
        Some(rx)
    }

    fn send_bytes(&self, data: Bytes) {
        // Terminal protocol replies are not user keystrokes.
        self.enqueue_write(data, None, TerminalWrite::Untracked, None);
    }

    fn send_binary_mouse(&self, data: Bytes) {
        if !self.closed.load(Ordering::Acquire) && !data.is_empty() && self.upload.lock().is_none() {
            let _ = self.write_tx.try_send(AdapterCommand::BinaryMouse(data));
        }
    }

    fn send_bytes_sensitive(&self, data: Bytes) {
        self.enqueue_write(data, None, TerminalWrite::Untracked, None);
    }

    fn send_user_input(&self, data: Bytes, sensitive: bool) {
        self.enqueue_user_input(data, sensitive, false, true);
    }

    fn send_key_record(&self, record: Bytes, logical: Bytes, sensitive: bool, recorded: bool) {
        if logical.is_empty() {
            self.enqueue_write(record, None, TerminalWrite::Untracked, None);
        } else {
            self.advance_input_version();
            let kind = TerminalWrite::User { sensitive, per_character: false, recorded };
            self.enqueue_write_inner(logical, None, kind, None, Some(record), None);
        }
    }

    fn send_broadcast_input(&self, data: Bytes, sensitive: bool) {
        self.enqueue_user_input(data, sensitive, false, false);
    }

    fn send_user_text(&self, data: Bytes, sensitive: bool, kind: TextInputKind) {
        let per_character = !matches!(self.input_write_policy, InputWritePolicy::Whole)
            && std::str::from_utf8(&data).is_ok_and(|text|
                kind.should_split(text, matches!(self.input_write_policy, InputWritePolicy::SshCompatible)));
        self.enqueue_user_input(data, sensitive, per_character, true);
    }

    fn advance_input_version(&self) -> u64 {
        self.input_version.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    fn input_version(&self) -> u64 {
        self.input_version.load(Ordering::Acquire)
    }

    fn write_compose(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        self.advance_input_version();
        let (completed, result) = async_channel::bounded(1);
        self.enqueue_write(data, None, TerminalWrite::Automated { sensitive }, Some(completed));
        result
    }

    fn write_editable_command(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        self.advance_input_version();
        let (completed, result) = async_channel::bounded(1);
        self.enqueue_write(data, None, TerminalWrite::Editable { sensitive }, Some(completed));
        result
    }

    fn write_paced_line(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        let (completed, result) = async_channel::bounded(1);
        self.enqueue_paced(data, TerminalWrite::User { sensitive, per_character: false, recorded: true }, Some(completed));
        result
    }

    fn send_paced_broadcast_line(&self, data: Bytes, sensitive: bool) {
        self.enqueue_paced(data, TerminalWrite::User { sensitive, per_character: false, recorded: false }, None);
    }

    fn write_paced_automated_line(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        let (completed, result) = async_channel::bounded(1);
        self.enqueue_paced(data, TerminalWrite::Automated { sensitive }, Some(completed));
        result
    }

    fn write_startup(&self, data: Bytes) -> async_channel::Receiver<bool> {
        let (done, result) = async_channel::bounded(1);
        self.enqueue_write(data, None, TerminalWrite::Startup, Some(done));
        result
    }

    fn send_interrupt(&self) {
        self.advance_input_version();
        if let Some(stop) = self.upload.lock().as_ref().map(|job| job.abort.clone()) {
            stop.cancel();
            return;
        }
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        self.compose_source.invalidate_input();
        visible_command::note_input(&self.recording, &[3]);
        if let Some(input) = &self.serial_input {
            input.clear();
        }
        // Out-of-band priority interrupt bypassing the normal write queue (#15 #2).
        if let Some(t) = self.transport.read().clone() {
            t.notify_user_input(&[3]);
            self.tokio.spawn(async move {
                let _ = t.interrupt().await;
            });
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        // Retain the final layout even while the input queue is full.
        self.resize_tx.send_replace((cols, rows));
    }

    fn close(&self) {
        self.advance_input_version();
        self.recording.retire();
        self.compose_source.invalidate_input();
        self.closed.store(true, Ordering::Release);
        let _ = self.ssh_connection.write().take();
        let prev = self.transport.write().take();
        if let Some(t) = prev {
            self.tokio.spawn(async move {
                let _ = t.close().await;
            });
        }
    }
}


#[cfg(test)]
#[path = "adapter_mouse_tests.rs"]
mod adapter_mouse_tests;
