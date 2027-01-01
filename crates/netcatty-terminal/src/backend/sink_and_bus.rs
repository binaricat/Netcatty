use super::*;

/// Outbound write/control sink implemented by any transport adapter.
pub trait TerminalByteSink: Send + Sync {
    /// Only a visible SSH or local toolbar needs samples. None pauses without disconnecting.
    fn set_server_stats_interval(&self, _seconds: Option<u32>) {}
    /// Pause SSH server stats polling while window is hidden and catch up at 0ms on visible (`10e2-098`).
    fn set_server_stats_visibility(&self, _visible: bool) {}
    /// Cancel server stats backoff and force an immediate probe (`10e2-096`).
    fn request_server_stats_refresh(&self) {}
    /// Notify the backend input observer when interactive script recording is paused/resumed (`10e2-153`).
    fn set_script_recording_paused(&self, _paused: bool) {}
    fn encoding_change_blocked(&self) -> bool { false }
    fn set_text_encoding(&self, _charset: &str) {}
    /// A prepared command may have a safe display spelling for an active session log.
    fn send_programmatic_command(&self, _data: Bytes, _sent: String, _display: String) -> Option<async_channel::Receiver<bool>> {
        None
    }
    fn completion_shell_active(&self)->bool { true }
    fn completion_paths(
        &self,
        _request: PathListingRequest,
    ) -> Option<async_channel::Receiver<Vec<(String, PathEntryKind)>>> {
        None
    }
    fn completion_rewrite_allowed(&self) -> bool { true }
    /// Enqueue unclassified terminal bytes, including replies to terminal queries.
    fn send_bytes(&self, data: Bytes);
    /// Legacy CSI M coordinates are binary, even if they happen to decode as UTF-8.
    fn send_binary_mouse(&self, data: Bytes) {
        self.send_bytes(data);
    }
    /// Enqueue terminal-generated sensitive replies (e.g. OSC 52 clipboard read) without logging plaintext.
    fn send_bytes_sensitive(&self, data: Bytes) {
        self.send_bytes(data);
    }
    /// Pass the prompt classification to observers of user input.
    fn send_user_input(&self, data: Bytes, _sensitive: bool) {
        self.send_bytes(data);
    }
    /// A ConPTY record is transport data. Only its logical keydown may be recorded.
    fn send_key_record(&self, record: Bytes, _logical: Bytes, sensitive: bool, _recorded: bool) {
        if sensitive { self.send_bytes_sensitive(record); } else { self.send_bytes(record); }
    }
    /// Input fanned out from another terminal's keyboard. The receiving session's
    /// script recorder must not capture it: each recording holds only its own typing.
    fn send_broadcast_input(&self, data: Bytes, sensitive: bool) {
        self.send_user_input(data, sensitive);
    }
    /// Classify a text commit without changing its history or broadcast payload.
    fn send_user_text(&self, data: Bytes, sensitive: bool, _kind: crate::input::TextInputKind) {
        self.send_user_input(data, sensitive);
    }
    /// Completes when a programmatically submitted command block has been written.
    fn write_compose(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool>;
    /// Inserts a programmatically submitted draft for the user to edit.
    fn write_editable_command(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        self.write_compose(data, sensitive)
    }
    /// User input supersedes paced work. Terminal-generated reports leave this version alone.
    fn advance_input_version(&self) -> u64 { 0 }
    fn input_version(&self) -> u64 { 0 }
    /// A line from the current paced operation does not supersede that operation.
    fn write_paced_line(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        self.write_compose(data, sensitive)
    }
    /// A peer's paced paste must neither record local typing nor supersede its next line.
    fn send_paced_broadcast_line(&self, data: Bytes, sensitive: bool) {
        self.send_broadcast_input(data, sensitive);
    }
    /// A paced command does not count as user input to a transport's login handler.
    fn write_paced_automated_line(&self, data: Bytes, sensitive: bool) -> async_channel::Receiver<bool> {
        self.write_paced_line(data, sensitive)
    }
    fn write_startup(&self, data: Bytes) -> async_channel::Receiver<bool> {
        self.write_compose(data, true)
    }
    /// Read the cwd of this PTY's shell without writing to the terminal.
    fn request_local_shell_cwd(&self) -> Option<async_channel::Receiver<Option<String>>> {
        None
    }

    fn request_git_changes(&self, _cwd: String, _worktree: String)
        -> Option<async_channel::Receiver<Option<(usize, usize, usize)>>> { None }

    fn request_git_branches(&self, _cwd: String, _worktree: String)
        -> Option<async_channel::Receiver<Option<Vec<String>>>> { None }

    fn request_compose_context(
        &self,
        _cwd: Option<String>,
        _directories: bool,
    ) -> Option<async_channel::Receiver<crate::compose_context::ComposeContext>> {
        None
    }
    fn shell_foreground(&self) -> bool {
        false
    }
    fn change_powershell_directory(
        &self,
        _target: String,
        _current: crate::compose_context::CurrentPrompt,
    ) -> Option<async_channel::Receiver<bool>> {
        None
    }
    /// Revalidate the originating shell directory immediately before a Compose action is written.
    fn send_context_command(
        &self,
        _cwd: String,
        _data: Bytes,
    ) -> Option<async_channel::Receiver<bool>> {
        None
    }

    /// Priority out-of-band interrupt (Ctrl-C / `0x03` / SSH SIGINT) bypassing queued writes (#1711).
    fn send_interrupt(&self);
    /// Notify backend of grid size changes (cols, rows).
    fn resize(&self, cols: u16, rows: u16);
    /// Request graceful transport shutdown.
    fn close(&self);
}

/// Inbound event stream from a backend transport.
pub type TerminalByteStream = async_channel::Receiver<TerminalByteEvent>;

/// Outbound command emitted by `ChannelTerminalSink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalOutboundCommand {
    Write(Bytes),
    Interrupt,
    Resize { cols: u16, rows: u16 },
    Close,
}

/// Non-blocking channel-backed `TerminalByteSink` with an urgent interrupt lane (#1711).
pub struct ChannelTerminalSink {
    pub(super) normal_tx: async_channel::Sender<TerminalOutboundCommand>,
    pub(super) urgent_tx: async_channel::Sender<TerminalOutboundCommand>,
}

impl ChannelTerminalSink {
    pub fn pair(
        capacity: usize,
    ) -> (
        Arc<Self>,
        async_channel::Receiver<TerminalOutboundCommand>,
        async_channel::Receiver<TerminalOutboundCommand>,
    ) {
        let (normal_tx, normal_rx) = async_channel::bounded(capacity.max(64));
        let (urgent_tx, urgent_rx) = async_channel::bounded(64);
        (
            Arc::new(Self {
                normal_tx,
                urgent_tx,
            }),
            normal_rx,
            urgent_rx,
        )
    }
}

impl TerminalByteSink for ChannelTerminalSink {
    fn send_bytes(&self, data: Bytes) {
        let _ = self.normal_tx.try_send(TerminalOutboundCommand::Write(data));
    }

    fn write_compose(&self, data: Bytes, _sensitive: bool) -> async_channel::Receiver<bool> {
        let (tx, rx) = async_channel::bounded(1);
        let accepted = self.normal_tx.try_send(TerminalOutboundCommand::Write(data)).is_ok();
        let _ = tx.try_send(accepted);
        rx
    }

    fn send_interrupt(&self) {
        // Urgent lane ensures Ctrl-C is never blocked behind bulk paste/output (#1711).
        let _ = self.urgent_tx.try_send(TerminalOutboundCommand::Interrupt);
    }

    fn resize(&self, cols: u16, rows: u16) {
        let _ = self
            .normal_tx
            .try_send(TerminalOutboundCommand::Resize { cols, rows });
    }

    fn close(&self) {
        let _ = self.urgent_tx.try_send(TerminalOutboundCommand::Close);
    }
}

/// In-memory mock sink recording all outbound writes, interrupts, and resizes for unit tests.
#[derive(Default)]
pub struct RecordingByteSink {
    pub writes: Mutex<Vec<Bytes>>,
    pub interrupts: Mutex<usize>,
    pub resizes: Mutex<Vec<(u16, u16)>>,
    pub text_encodings: Mutex<Vec<String>>,
    pub closed: Mutex<bool>,
}

impl RecordingByteSink {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn written_utf8(&self) -> String {
        let guard = self.writes.lock();
        let mut all = Vec::new();
        for chunk in guard.iter() {
            all.extend_from_slice(chunk);
        }
        String::from_utf8_lossy(&all).into_owned()
    }
}

impl TerminalByteSink for RecordingByteSink {
    fn set_text_encoding(&self, charset: &str) {
        self.text_encodings.lock().push(charset.to_owned());
    }

    fn send_bytes(&self, data: Bytes) {
        self.writes.lock().push(data);
    }

    fn write_compose(&self, data: Bytes, _sensitive: bool) -> async_channel::Receiver<bool> {
        let (tx, rx) = async_channel::bounded(1);
        let accepted = !*self.closed.lock();
        if accepted { self.send_bytes(data); }
        let _ = tx.try_send(accepted);
        rx
    }

    fn send_interrupt(&self) {
        *self.interrupts.lock() += 1;
        self.writes.lock().push(Bytes::from_static(&[0x03]));
    }

    fn resize(&self, cols: u16, rows: u16) {
        self.resizes.lock().push((cols, rows));
    }

    fn close(&self) {
        *self.closed.lock() = true;
    }
}

/// Broadcast mode scope: disabled, active split workspace, or all eligible tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BroadcastScope {
    #[default]
    Off,
    Workspace,
    Global,
}

pub(crate) enum KeyboardPeer {
    Session(gpui_kit::WeakEntity<crate::engine::TerminalSessionEntity>),
    Sink(Arc<dyn TerminalByteSink>,bool),
}

pub(crate) struct PacedInputTarget {
    pub(super) id: String,
    pub(super) sink: Arc<dyn TerminalByteSink>,
    pub(super) version: u64,
    completion_peer: Option<gpui_kit::WeakEntity<crate::engine::TerminalSessionEntity>>,
}

/// Input broadcast fan-out across terminal sinks (workspace or global broadcast).
#[derive(Default)]
pub struct BroadcastBus {
    pub(super) scope: RwLock<BroadcastScope>,
    pub(super) compose_target: RwLock<Option<bool>>,
    pub(super) keyboard: RwLock<HashMap<String,gpui_kit::WeakEntity<crate::engine::TerminalSessionEntity>>>,
    pub(super) sensitive: RwLock<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    pub(super) meta: RwLock<HashMap<String, crate::broadcast_policy::BroadcastSessionMeta>>,
    pub(super) sinks: RwLock<HashMap<String, Arc<dyn TerminalByteSink>>>,
}

impl BroadcastBus {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn scope(&self) -> BroadcastScope {
        *self.scope.read()
    }

    pub fn has_multiple_members(&self) -> bool {
        self.sinks.read().len() >= 2
    }

    pub fn compose_target(&self) -> bool {
        self.compose_target.read().unwrap_or_else(|| self.scope() != BroadcastScope::Off)
    }

    pub fn set_compose_target(&self, all: bool) {
        *self.compose_target.write() = Some(all);
    }

    pub fn flip_compose_target(&self) -> bool {
        let current = if self.compose_target() {
            crate::broadcast_policy::ComposeSendTarget::All
        } else {
            crate::broadcast_policy::ComposeSendTarget::Active
        };
        let next = crate::broadcast_policy::flip_compose_send_target(current)
            == crate::broadcast_policy::ComposeSendTarget::All;
        self.set_compose_target(next);
        next
    }

    pub fn notify_members(&self, cx: &mut gpui_kit::App) {
        for member in self.keyboard.read().values() {
            if let Some(member) = member.upgrade() {
                cx.notify(member.entity_id());
            }
        }
    }

    pub fn set_scope(&self, scope: BroadcastScope) {
        *self.scope.write() = scope;
        let synced = crate::broadcast_policy::compose_send_target_after_toolbar_toggle(
            scope != BroadcastScope::Off,
        ) == crate::broadcast_policy::ComposeSendTarget::All;
        *self.compose_target.write() = Some(synced);
    }

    pub fn register(&self, session_id: impl Into<String>, sink: Arc<dyn TerminalByteSink>) {
        let id = session_id.into();
        self.meta
            .write()
            .entry(id.clone())
            .or_insert_with(|| crate::broadcast_policy::BroadcastSessionMeta::new(id.clone()));
        self.sinks.write().insert(id, sink);
    }

    pub fn register_with_meta(
        &self,
        meta: crate::broadcast_policy::BroadcastSessionMeta,
        sink: Arc<dyn TerminalByteSink>,
        sensitive: Option<Arc<std::sync::atomic::AtomicBool>>,
    ) {
        let id = meta.id.clone();
        self.meta.write().insert(id.clone(), meta);
        if let Some(flag) = sensitive {
            self.sensitive.write().insert(id.clone(), flag);
        }
        self.sinks.write().insert(id, sink);
    }

    pub fn set_session_workspace(&self, session_id: &str, workspace_id: Option<String>) {
        let mut meta = self.meta.write();
        let entry = meta
            .entry(session_id.to_owned())
            .or_insert_with(|| crate::broadcast_policy::BroadcastSessionMeta::new(session_id));
        entry.workspace_id = workspace_id;
    }

    pub(crate) fn mark_external_mcp_owned(&self, session_id: &str) {
        self.meta.write().entry(session_id.to_owned())
            .or_insert_with(|| crate::broadcast_policy::BroadcastSessionMeta::new(session_id))
            .external_mcp_owned = true;
    }

    pub fn set_session_hidden(&self, session_id: &str, hidden_from_tabs: bool) {
        let mut meta = self.meta.write();
        let entry = meta
            .entry(session_id.to_owned())
            .or_insert_with(|| crate::broadcast_policy::BroadcastSessionMeta::new(session_id));
        entry.hidden_from_tabs = hidden_from_tabs;
    }

    pub fn register_guarded(
        &self,
        id: String,
        sink: Arc<dyn TerminalByteSink>,
        sensitive: Arc<std::sync::atomic::AtomicBool>,
    ) {
        self.sensitive.write().insert(id.clone(), sensitive);
        self.register(id, sink);
    }

    pub(crate) fn register_keyboard(&self,id:&str,session:gpui_kit::WeakEntity<crate::engine::TerminalSessionEntity>){
        self.keyboard.write().insert(id.into(),session);
    }

    pub(super) fn resolved_peer_ids(
        &self,
        origin: &str,
        include_global_peers_without_toolbar: bool,
    ) -> Vec<String> {
        let scope = self.scope();
        let meta_guard = self.meta.read();
        let sinks = self.sinks.read();
        // A queued action can outlive the pane that produced it. An unknown
        // source has no broadcast group, even when another group is active.
        if !meta_guard.contains_key(origin) || !sinks.contains_key(origin) {
            return Vec::new();
        }
        let sessions: Vec<_> = sinks
            .keys()
            // Unregistration can remove metadata before the sink. A partially
            // removed recipient must never become a visible standalone peer.
            .filter_map(|id| meta_guard.get(id).cloned())
            .collect();
        let global_enabled = scope != BroadcastScope::Off;
        crate::broadcast_policy::resolve_terminal_broadcast_target_ids(
            &sessions,
            origin,
            global_enabled,
            None,
            include_global_peers_without_toolbar,
        )
    }

    pub(crate) fn keyboard_peers(&self,origin:&str)->Vec<KeyboardPeer>{
        if self.scope()==BroadcastScope::Off {return Vec::new();}
        let peer_ids = self.resolved_peer_ids(origin, false);
        let keyboard=self.keyboard.read();
        let guards=self.sensitive.read();
        let sinks = self.sinks.read();
        peer_ids.into_iter().filter_map(|id|{
            let sink = sinks.get(&id)?;
            if let Some(entity)=keyboard.get(&id){Some(KeyboardPeer::Session(entity.clone()))}else{
                let private=guards.get(&id).is_some_and(|guard|guard.load(std::sync::atomic::Ordering::Acquire));
                Some(KeyboardPeer::Sink(sink.clone(),private))
            }
        }).collect()
    }

    pub fn unregister(&self, session_id: &str) {
        self.keyboard.write().remove(session_id);
        self.sensitive.write().remove(session_id);
        self.meta.write().remove(session_id);
        self.sinks.write().remove(session_id);
    }

    /// Fan out bytes to all eligible peers (excluding `origin_id` which already received input).
    /// Returns the number of peer sinks written to.
    pub fn fan_out_bytes(&self, origin_id: &str, data: &Bytes) -> usize {
        self.fan_out_protected(origin_id, data, false)
    }

    pub fn fan_out_protected(&self, origin_id: &str, data: &Bytes, bypass: bool) -> usize {
        self.fan_out_user_input(origin_id, data, false, bypass)
    }

    pub fn fan_out_user_input(&self, origin_id: &str, data: &Bytes, source_sensitive: bool, bypass: bool) -> usize {
        if data.is_empty() { return 0; }
        let targets = self.input_targets(origin_id, source_sensitive, bypass);
        for (_, sink, private) in &targets {
            sink.send_broadcast_input(data.clone(), source_sensitive || *private);
        }
        targets.len()
    }

    pub(super) fn allows_user_input(sensitive: bool, bypass: bool) -> bool {
        crate::broadcast_policy::should_broadcast_during_sensitive_prompt(
            crate::broadcast_policy::BroadcastSensitivePromptInput {
                sensitive_prompt_active: sensitive,
                broadcast_password_bypass: bypass,
                ..Default::default()
            }
        )
    }

    pub(super) fn input_targets(&self, origin: &str, sensitive: bool, bypass: bool) -> Vec<(String, Arc<dyn TerminalByteSink>, bool)> {
        if self.scope() == BroadcastScope::Off || !Self::allows_user_input(sensitive, bypass) { return Vec::new(); }
        let ids = self.resolved_peer_ids(origin, false);
        let guards = self.sensitive.read();
        let sinks = self.sinks.read();
        ids.into_iter().filter_map(|id| {
            let sink = sinks.get(&id)?;
            let private = guards.get(&id).is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
                || crate::broadcast_policy::is_terminal_sensitive_input_active(&id);
            Self::allows_user_input(private, bypass).then(|| (id, Arc::clone(sink), private))
        }).collect()
    }

    pub(crate) fn begin_paced_targets(&self, origin: &str, sensitive: bool, bypass: bool, approved: Option<&[String]>) -> Vec<PacedInputTarget> {
        self.input_targets(origin, sensitive, bypass).into_iter()
            .filter(|(id, _, _)| approved.is_none_or(|ids| ids.contains(id)))
            .map(|(id, sink, _)| {
                let version = sink.advance_input_version();
                let completion_peer = approved.and_then(|_| self.keyboard.read().get(&id).cloned());
                PacedInputTarget { id, sink, version, completion_peer }
            }).collect()
    }

    pub(crate) fn send_paced_to_targets(&self, targets: &mut Vec<PacedInputTarget>, origin: &str, bytes: &Bytes, sensitive: bool, bypass: bool, automated: bool,
        mut on_completion_line: impl FnMut(gpui_kit::Entity<crate::engine::TerminalSessionEntity>),
    ) {
        if targets.is_empty() || self.scope() == BroadcastScope::Off || !Self::allows_user_input(sensitive, bypass) { return; }
        let eligible = self.resolved_peer_ids(origin, false);
        let mut writes = Vec::new();
        {
            let guards = self.sensitive.read();
            let sinks = self.sinks.read();
            targets.retain(|target| {
                let private = guards.get(&target.id).is_some_and(|flag|flag.load(std::sync::atomic::Ordering::Acquire))
                    || crate::broadcast_policy::is_terminal_sensitive_input_active(&target.id);
                if target.sink.input_version() != target.version || !Self::allows_user_input(private, bypass) {
                    return false;
                }
                if eligible.contains(&target.id) {
                    let Some(current) = sinks.get(&target.id) else { return false };
                    if !Arc::ptr_eq(current, &target.sink) { return false; }
                    writes.push((Arc::clone(current), sensitive || private, target.completion_peer.clone()));
                }
                true
            });
        }
        for (sink, private, peer) in writes {
            if let Some(peer) = peer.filter(|_| !private).and_then(|weak| weak.upgrade()) {
                on_completion_line(peer);
            }
            if automated {
                sink.write_paced_automated_line(bytes.clone(), private);
            } else {
                sink.send_paced_broadcast_line(bytes.clone(), private);
            }
        }
    }

    /// A compose target may explicitly include peers even if keystroke broadcast is off.
    pub fn compose_peers(
        &self,
        origin: &str,
        data: &Bytes,
        source_sensitive: bool,
        bypass: bool,
    ) -> Vec<(
        bool,
        Option<Arc<std::sync::atomic::AtomicBool>>,
        async_channel::Receiver<bool>,
    )> {
        use std::sync::atomic::Ordering;
        if !crate::broadcast_policy::should_broadcast_during_sensitive_prompt(
            crate::broadcast_policy::BroadcastSensitivePromptInput {
                sensitive_prompt_active: source_sensitive,
                broadcast_password_bypass: bypass,
                ..Default::default()
            },
        ) {
            return Vec::new();
        }
        let peer_ids = self.resolved_peer_ids(origin, true);
        let guards = self.sensitive.read();
        let sinks = self.sinks.read();
        peer_ids
            .into_iter()
            .filter_map(|id| {
                let sink = sinks.get(&id)?;
                let guard = guards.get(&id).cloned();
                let sensitive = guard
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Acquire))
                    || crate::broadcast_policy::is_terminal_sensitive_input_active(&id);
                if !crate::broadcast_policy::should_broadcast_during_sensitive_prompt(
                    crate::broadcast_policy::BroadcastSensitivePromptInput {
                        sensitive_prompt_active: sensitive,
                        broadcast_password_bypass: bypass,
                        ..Default::default()
                    },
                ) {
                    return None;
                }
                Some((
                    sensitive,
                    guard,
                    sink.write_compose(data.clone(), source_sensitive || sensitive),
                ))
            })
            .collect()
    }

    /// Fan out priority Ctrl-C interrupt to broadcast peers.
    pub fn fan_out_interrupt(&self, origin_id: &str) -> usize {
        if *self.scope.read() == BroadcastScope::Off {
            return 0;
        }
        let peer_ids = self.resolved_peer_ids(origin_id, false);
        let sinks: Vec<Arc<dyn TerminalByteSink>> = {
            let sink_map = self.sinks.read();
            peer_ids
                .into_iter()
                .filter_map(|id| sink_map.get(&id).cloned())
                .collect()
        };
        for sink in &sinks {
            sink.send_interrupt();
        }
        sinks.len()
    }
}
