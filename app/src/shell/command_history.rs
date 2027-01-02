//! The host tab reads remote shell files, while the global tab reads this installation's vault.
use super::*;
use netcatty_terminal::SessionStatus as LiveStatus;
use crate::chrome::side_panel::state::{HistoryEntry, HistoryPanelState, HistoryScope};
use crate::runtime::command_history::{history_command, parse_remote, HISTFILE_SCRIPT};
use netcatty_domain::{
    completion_history::Entry,
    models::{ShellHistoryEntry, VaultSnapshot},
    DomainError, FileVaultStore,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc};

type Record = Arc<dyn Fn(&str, &str, Option<&str>, &str) + Send + Sync>;
#[derive(Default)]
pub(super) struct CommandHistory {
    pub(super) completions:
        std::rc::Rc<std::cell::RefCell<Vec<netcatty_domain::completion_history::Entry>>>,
    generation: Arc<AtomicU64>,
    isolated_requests: Option<async_channel::Sender<HistoryEdit>>,
    desktop: Option<(DesktopHistoryQueue, DesktopHistoryInput)>,
    // A session can be retargeted. The outer session bucket lets teardown
    // drop all hosts at once. Unsaved sessions still get a private None slot.
    pub(super) remote: HashMap<String, HashMap<Option<String>, RemoteRows>>,
    projected: bool,
    next_request: u64,
    seeding: std::collections::HashSet<String>,
    seed_home: Option<std::path::PathBuf>,
    inactive_panels: HashMap<String, HistoryView>,
    active_host: Option<String>,
}

enum HistoryRequest {
    Edit(HistoryEdit),
    Seed { host: String, commands: Vec<String> },
}

enum HistoryEdit {
    Record(u64, ShellHistoryEntry),
    Clear,
    Delete(String),
}

#[derive(Default)]
struct DesktopHistoryProfiles(HashMap<PathBuf, DesktopHistoryQueue>);

impl Global for DesktopHistoryProfiles {}

#[derive(Clone)]
struct DesktopHistoryQueue {
    requests: async_channel::Sender<DesktopHistorySubmission>,
    pending: async_channel::Receiver<DesktopHistorySubmission>,
    jobs: async_channel::Sender<DesktopHistoryWork>,
    owners: Rc<RefCell<Vec<WeakEntity<NetcattyShell>>>>,
}

#[derive(Clone)]
struct DesktopHistoryInput {
    owner: WeakEntity<NetcattyShell>,
    requests: Arc<Mutex<Option<async_channel::Sender<DesktopHistorySubmission>>>>,
}

impl DesktopHistoryInput {
    fn submit(&self, request: HistoryRequest) -> bool {
        self.requests.lock().as_ref().is_some_and(|tx| {
            tx.try_send(DesktopHistorySubmission { owner: self.owner.clone(), request }).is_ok()
        })
    }

    fn close(&self) {
        self.requests.lock().take();
    }
}

struct DesktopHistorySubmission {
    owner: WeakEntity<NetcattyShell>,
    request: HistoryRequest,
}

enum DesktopHistoryWork {
    Save(DesktopHistoryJob),
    Flush(std::sync::mpsc::Sender<()>),
}

struct DesktopHistoryJob {
    origin: EntityId,
    request: HistoryRequest,
    completion_os: Option<String>,
}

struct DesktopHistoryResult {
    origin: EntityId,
    cleared: bool,
    deleted: bool,
    importing: bool,
    snapshot: Result<VaultSnapshot, DomainError>,
}

impl DesktopHistoryJob {
    fn persist(self, store: &FileVaultStore) -> DesktopHistoryResult {
        let Self { origin, request, completion_os } = self;
        let cleared = matches!(request, HistoryRequest::Edit(HistoryEdit::Clear));
        let deleted = matches!(request, HistoryRequest::Edit(HistoryEdit::Delete(_)));
        let importing = matches!(request, HistoryRequest::Seed { .. });
        let snapshot = match request {
            HistoryRequest::Edit(edit) => store.edit_desktop_commands(cleared, |rows, frequencies| {
                edit.edit(rows, frequencies, completion_os.as_deref());
            }),
            HistoryRequest::Seed { host, commands } => store.seed_desktop_completions(host, commands),
        };
        DesktopHistoryResult { origin, cleared, deleted, importing, snapshot }
    }
}

impl DesktopHistoryQueue {
    fn for_profile(store: FileVaultStore, cx: &mut App) -> Self {
        let root = store.root_dir().to_owned();
        if let Some(queue) = cx.try_global::<DesktopHistoryProfiles>()
            .and_then(|profiles| profiles.0.get(&root))
        {
            return queue.clone();
        }

        let (requests, pending) = async_channel::unbounded();
        let (jobs, queued) = async_channel::unbounded();
        let (results, persisted) = async_channel::unbounded();
        let queue = Self { requests, pending, jobs, owners: Rc::default() };

        // Share both stages so a window cannot overtake submissions from a peer.
        // The storage worker can finish writes without the UI dispatcher during shutdown.
        TokioRuntime::handle(cx).spawn(async move {
            while let Ok(work) = queued.recv().await {
                match work {
                    DesktopHistoryWork::Save(job) => {
                        let result = tokio::task::block_in_place(|| job.persist(&store));
                        let _ = results.try_send(result);
                    }
                    DesktopHistoryWork::Flush(done) => { let _ = done.send(()); }
                }
            }
        });

        let pending = queue.pending.clone();
        let jobs = queue.jobs.clone();
        cx.spawn(async move |cx| {
            while let Ok(submission) = pending.recv().await {
                let _ = cx.update(|app| {
                    Self::forward(&jobs, submission, app, |owner, host| {
                        owner.read_with(app, |shell, _| shell.history_host_os(host)).ok().flatten()
                    });
                });
            }
        }).detach();

        let owners = queue.owners.clone();
        let result_root = root.clone();
        cx.spawn(async move |cx| {
            while let Ok(result) = persisted.recv().await {
                let targets = owners.borrow().clone();
                for owner in targets {
                    let _ = owner.update(cx, |shell, cx| shell.apply_history_result(&result_root, &result, cx));
                }
            }
        }).detach();

        if !cx.has_global::<DesktopHistoryProfiles>() {
            cx.set_global(DesktopHistoryProfiles::default());
        }
        cx.global_mut::<DesktopHistoryProfiles>().0.insert(root, queue.clone());
        queue
    }

    fn register(&self, owner: WeakEntity<NetcattyShell>) -> DesktopHistoryInput {
        let mut owners = self.owners.borrow_mut();
        owners.retain(|other| other.is_upgradable() && *other != owner);
        owners.push(owner.clone());
        DesktopHistoryInput {
            owner,
            requests: Arc::new(Mutex::new(Some(self.requests.clone()))),
        }
    }

    fn forward(
        jobs: &async_channel::Sender<DesktopHistoryWork>,
        submission: DesktopHistorySubmission,
        cx: &App,
        host_os: impl FnOnce(&WeakEntity<NetcattyShell>, &str) -> Option<String>,
    ) {
        let completion_os = match &submission.request {
            HistoryRequest::Edit(HistoryEdit::Record(_, entry)) if record_completions(cx) => {
                Some(host_os(&submission.owner, &entry.host_id)
                    .unwrap_or_else(|| std::env::consts::OS.to_owned()))
            }
            _ => None,
        };
        let _ = jobs.try_send(DesktopHistoryWork::Save(DesktopHistoryJob {
            origin: submission.owner.entity_id(),
            request: submission.request,
            completion_os,
        }));
    }
}

fn record_completions(cx: &App) -> bool {
    cx.try_global::<netcatty_terminal::autocomplete::Preferences>()
        .is_none_or(|prefs| prefs.enabled)
}

impl HistoryEdit {
    fn edit(
        self,
        rows: &mut Vec<ShellHistoryEntry>,
        frequencies: &mut Vec<Entry>,
        completion_os: Option<&str>,
    ) {
        match self {
            Self::Record(_, entry) => {
                if let Some(os) = completion_os {
                    netcatty_domain::completion_history::record(
                        frequencies,
                        &entry.command,
                        &entry.host_id,
                        os,
                        entry.timestamp,
                    );
                }
                if let Some(first) = rows.first_mut().filter(|row| row.command == entry.command) {
                    let id = first.id.clone();
                    *first = entry;
                    first.id = id;
                } else {
                    rows.insert(0, entry);
                }
                rows.truncate(1000);
            }
            Self::Clear => {
                rows.clear();
                frequencies.clear();
            }
            Self::Delete(id) => {
                if let Some(index) = rows.iter().position(|row| row.id == id) {
                    // Imported history can contain multiple copies of the same stable ID.
                    let removed = rows.remove(index);
                    rows.retain(|row| row.id != id);
                    if !removed.host_id.is_empty()
                        && !rows.iter().any(|row| {
                            row.command == removed.command && row.host_id == removed.host_id
                        })
                    {
                        frequencies.retain(|row| {
                            row.command != removed.command || row.host_id != removed.host_id
                        });
                    }
                }
            }
        }
    }
}

// Electron keeps one HistorySidePanel mounted per terminal tab. Preserve the
// controls without retaining another copy of either command list.
#[derive(Default)]
struct HistoryView {
    scroll_anchor: std::rc::Rc<std::cell::Cell<Option<(usize, gpui_kit::Pixels)>>>,
    scope: HistoryScope,
    query: String,
    selected: Option<String>,
    session: Option<String>,
    host: Option<String>,
}
#[derive(Default)]
pub(super) struct RemoteRows {
    id: u64,
    entries: Vec<HistoryEntry>,
    error: Option<String>,
    loading: bool,
}
// sshBridge/sessionOps.cjs bounds opening and running separately. A slow
// history channel must not tear down the user's interactive SSH connection.
fn history_options(companion: bool) -> netcatty_transport::types::ExecOneShotOptions {
    netcatty_transport::types::ExecOneShotOptions {
        opening_timeout_ms: Some(8_000),
        run_timeout_ms: Some(8_000),
        max_output_bytes: Some(10 * 1024 * 1024),
        invalidate_on_open_timeout: companion,
        guard_single_channel_ssh: true,
        ..Default::default()
    }
}

impl CommandHistory {
    pub(super) fn prune(
        &mut self,
        valid_tab_ids: &std::collections::HashSet<String>,
        valid_session_ids: &std::collections::HashSet<String>,
    ) {
        self.remote.retain(|sid, _| valid_session_ids.contains(sid));
        self.inactive_panels.retain(|tab_id, _| valid_tab_ids.contains(tab_id));
    }

    pub(super) fn install(
        vault: Option<&VaultRuntime>,
        cx: &mut Context<NetcattyShell>,
    ) -> (Self, Record) {
        let desktop = vault.and_then(VaultRuntime::desktop_command_history_store).map(|store| {
            let queue = DesktopHistoryQueue::for_profile(store, cx);
            let input = queue.register(cx.weak_entity());
            (queue, input)
        });
        let (tx, rx) = async_channel::unbounded();
        let desktop_input = desktop.as_ref().map(|(_, input)| input.clone());
        if desktop_input.is_none() {
            cx.spawn(async move |this, cx| {
                while let Ok(edit) = rx.recv().await {
                    if this.update(cx, |shell, cx| shell.handle_isolated_history_edit(edit, cx)).is_err() {
                        break;
                    }
                }
            }).detach();
        }
        // Isolated window harnesses supply a fixture directory explicitly.
        let state = Self {
            seed_home: if cfg!(test) { None } else { dirs::home_dir() },
            isolated_requests: desktop.is_none().then(|| tx.clone()),
            desktop,
            ..Default::default()
        };
        let gen = state.generation.clone();
        let record: Record = Arc::new(move |sid, label, host, command| {
            let Some(command) = history_command(command) else {
                return;
            };
            let entry = ShellHistoryEntry {
                id: uuid::Uuid::new_v4().to_string(),
                command: command.into(),
                session_id: sid.into(),
                host_label: label.into(),
                host_id: host.unwrap_or_default().into(),
                timestamp: chrono::Utc::now().timestamp_millis(),
                extras: Default::default(),
            };
            let edit = HistoryEdit::Record(gen.load(Ordering::Acquire), entry);
            if let Some(input) = &desktop_input {
                input.submit(HistoryRequest::Edit(edit));
            } else {
                let _ = tx.try_send(edit);
            }
        });
        (state, record)
    }
    pub(super) fn project(rows: &[ShellHistoryEntry], panel: &mut HistoryPanelState) {
        panel.global_entries = rows
            .iter()
            .map(|r| HistoryEntry {
                id: r.id.clone(),
                command: r.command.clone(),
                host_label: r.host_label.clone(),
                timestamp: Some(r.timestamp),
            })
            .collect();
    }
}
impl NetcattyShell {
    fn history_host_os(&self, host: &str) -> Option<String> {
        self.vault_runtime.as_ref()?.find_domain_host(host).map(|host| host.os.clone())
    }

    fn handle_isolated_history_edit(&mut self, edit: HistoryEdit, cx: &mut Context<Self>) {
        let completion_os = match &edit {
            HistoryEdit::Record(generation, entry) => {
                if self.command_history.generation.load(Ordering::Acquire) != *generation {
                    return;
                }
                record_completions(cx).then(|| self.history_host_os(&entry.host_id)
                    .unwrap_or_else(|| std::env::consts::OS.to_owned()))
            }
            _ => None,
        };
        let cleared = matches!(edit, HistoryEdit::Clear);
        let deleted = matches!(edit, HistoryEdit::Delete(_));
        if self.change_global_history(cx, cleared, |rows, frequencies| {
            edit.edit(rows, frequencies, completion_os.as_deref());
        }) {
            self.finish_history_edit(cleared, deleted, cx);
        }
    }

    fn apply_history_result(
        &mut self,
        root: &Path,
        result: &DesktopHistoryResult,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault_runtime.as_mut().filter(|vault| vault.root_dir() == root) else {
            return;
        };
        let is_origin = cx.entity_id() == result.origin;
        match &result.snapshot {
            Ok(latest) => {
                vault.apply_desktop_command_history(latest);
                self.project_global_history(cx);
                self.finish_history_selection(result.cleared, result.deleted && is_origin);
            }
            Err(error) if is_origin => {
                let title = if result.importing {
                    "Could not import shell history"
                } else {
                    "Could not save command history"
                };
                toast_error(error.to_string(), Some(title.into()));
            }
            Err(_) => {}
        }
    }

    pub(super) fn finish_command_history(&mut self, cx: &App) {
        if let Some(tx) = self.command_history.isolated_requests.take() {
            tx.close();
        }
        let Some((queue, input)) = self.command_history.desktop.take() else {
            return;
        };
        input.close();
        queue.owners.borrow_mut().retain(|owner| *owner != input.owner);

        // Forward all earlier submissions before the barrier so closing one
        // window does not stop or reorder the shared writer.
        for _ in 0..queue.pending.len() {
            let Ok(submission) = queue.pending.try_recv() else { break };
            DesktopHistoryQueue::forward(&queue.jobs, submission, cx, |_, host| {
                self.history_host_os(host)
            });
        }
        let (done, flushed) = std::sync::mpsc::channel();
        if queue.jobs.try_send(DesktopHistoryWork::Flush(done)).is_ok() {
            // GPUI's quit timeout is shorter than a history write on some profiles.
            if let Err(error) = flushed.recv() {
                eprintln!("Command history writer failed during close: {error}");
            }
        }
    }

    pub(super) fn seed_local_completions(&mut self, host: String, cx: &mut Context<Self>) {
        let Some(home) = self.command_history.seed_home.clone() else {
            return;
        };
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        if vault.snapshot().completion_history_cleared
            || vault.snapshot().completion_seeded_hosts.contains(&host)
            || !self.command_history.seeding.insert(host.clone())
        {
            return;
        }
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { crate::runtime::command_history::read_local_seed(&home) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.command_history.seeding.remove(&host);
                if rows.is_empty() {
                    return;
                }
                if let Some((_, input)) = &s.command_history.desktop {
                    input.submit(HistoryRequest::Seed { host, commands: rows });
                } else if let Some(v) = s.vault_runtime.as_mut() {
                    match v.seed_completion_history(host, rows) {
                        Ok(()) => {
                            s.command_history
                                .completions
                                .borrow_mut()
                                .clone_from(&v.snapshot().completion_history);
                            cx.notify()
                        }
                        Err(e) => {
                            toast_error(
                                e.to_string(),
                                Some("Could not import shell history".into()),
                            );
                        }
                    }
                }
            });
        })
        .detach();
    }
    fn change_global_history(
        &mut self,
        cx: &mut Context<Self>,
        cleared: bool,
        update: impl FnOnce(
            &mut Vec<ShellHistoryEntry>,
            &mut Vec<netcatty_domain::completion_history::Entry>,
        ),
    ) -> bool {
        let Some(v) = self.vault_runtime.as_mut() else {
            return false;
        };
        if let Err(e) = v.update_shell_history(cleared, update) {
            toast_error(e.to_string(), Some("Could not save command history".into()));
            return false;
        }
        self.project_global_history(cx);
        true
    }

    fn project_global_history(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.vault_runtime.as_ref() else {
            return;
        };
        self.command_history
            .completions
            .borrow_mut()
            .clone_from(&v.snapshot().completion_history);
        let rows = &v.snapshot().shell_history;
        self.command_history.projected = true;
        CommandHistory::project(rows, &mut self.side_panel_state.history);
        self.vault_subpages.snippets.shell_history = rows
            .iter()
            .map(
                |r| crate::chrome::vault::snippets::ShellHistoryPreviewItem {
                    id: r.id.clone(),
                    command: r.command.clone(),
                    host_label: r.host_label.clone(),
                    timestamp: r.timestamp,
                },
            )
            .collect();
        cx.notify();
    }

    fn submit_history_edit(&mut self, request: HistoryEdit, cx: &mut Context<Self>) {
        let cleared = matches!(request, HistoryEdit::Clear);
        if let Some((queue, input)) = &self.command_history.desktop {
            if input.submit(HistoryRequest::Edit(request)) && cleared {
                // Only receipts from before the clear belong to the deleted history.
                let peers = queue.owners.borrow().clone();
                self.workspace_controller.sessions.clear_compose_histories(cx);
                self.side_panel_state.history.confirm_clear = false;
                let origin = cx.entity_id();
                for owner in peers.into_iter().filter(|owner| owner.entity_id() != origin) {
                    let _ = owner.update(cx, |shell, cx| {
                        shell.workspace_controller.sessions.clear_compose_histories(cx);
                    });
                }
            }
            return;
        }
        let deleted = matches!(request, HistoryEdit::Delete(_));
        if self.change_global_history(cx, cleared, |rows, frequencies| {
            request.edit(rows, frequencies, None);
        }) {
            self.finish_history_edit(cleared, deleted, cx);
        }
    }

    fn finish_history_edit(&mut self, cleared: bool, deleted: bool, cx: &mut Context<Self>) {
        if cleared {
            self.command_history.generation.fetch_add(1, Ordering::AcqRel);
            self.workspace_controller.sessions.clear_compose_histories(cx);
        }
        self.finish_history_selection(cleared, deleted);
    }

    fn finish_history_selection(&mut self, cleared: bool, deleted: bool) {
        if cleared {
            self.side_panel_state.apply(SidePanelAction::HistoryClear);
        } else if deleted {
            self.side_panel_state.history.selected_id = None;
        }
    }

    pub(super) fn sync_history_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.side_panel_state.open || !self.side_panel_state.has_tool(SidePanelTool::History) {
            return;
        }
        if !self.command_history.projected {
            if let Some(vault) = &self.vault_runtime {
                CommandHistory::project(&vault.snapshot().shell_history, &mut self.side_panel_state.history);
                self.command_history.projected = true;
            }
        }
        let manager = &self.workspace_controller.sessions;
        let id = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx);
        let entity = id.as_deref().and_then(|s| manager.get_session(s));
        let history = &mut self.side_panel_state.history;
        if history.workspace.is_empty() {
            history.workspace = self.active_tab_id.clone();
        } else if history.workspace != self.active_tab_id {
            // The search field filters directly from the live registry. Snapshot
            // the typed text before switching to the destination's input key.
            let query = UiInputRegistry::input(self.input_owner, &history.search_key(), cx)
                .map(|input| input.read(cx).value().to_string())
                .unwrap_or_else(|| std::mem::take(&mut history.search_query));
            let previous = std::mem::replace(&mut history.workspace, self.active_tab_id.clone());
            self.command_history.inactive_panels.insert(
                previous,
                HistoryView {
                    scroll_anchor: std::mem::take(&mut history.scroll_anchor),
                    scope: history.scope,
                    query,
                    selected: history.selected_id.take(),
                    session: history.session.take(),
                    host: self.command_history.active_host.take(),
                },
            );
            let view = self
                .command_history
                .inactive_panels
                .remove(&history.workspace)
                .unwrap_or_default();
            history.scroll_anchor = view.scroll_anchor;
            history.scope = view.scope;
            history.search_query = view.query;
            history.selected_id = view.selected;
            history.session = view.session;
            self.command_history.active_host = view.host;
            history.confirm_clear = false;
            UiInputRegistry::set_value(&history.search_key(), &history.search_query, window, cx);
        }
        // HistorySidePanel resets the host filter on focusedHost.id, not
        // focusedSessionId. Cache and command routing still follow the pane.
        let host = entity.as_ref().and_then(|session| session.read(cx).host_id.as_deref());
        let changed_host = self.command_history.active_host.as_deref() != host;
        let changed_session = history.session != id;
        if changed_session || changed_host {
            history.confirm_clear = false;
            if changed_host {
                self.command_history.active_host = host.map(str::to_owned);
            }
            if history.scope == HistoryScope::Host && (changed_host || host.is_none()) {
                history.scroll_anchor.set(None);
                history.selected_id = None;
                history.search_query.clear();
                UiInputRegistry::set_value(&history.search_key(), "", window, cx);
            }
        }
        history.session = id.clone();
        history.host_label = entity
            .as_ref()
            .map(|s| s.read(cx).label.clone())
            .unwrap_or_default();
        history.supported = entity
            .as_ref()
            .is_some_and(|s| matches!(s.read(cx).protocol.as_str(), "ssh" | "mosh" | "et"));
        if history.scope != HistoryScope::Host {
            return;
        }
        let cached = id.as_ref()
            .and_then(|s| self.command_history.remote.get(s))
            .and_then(|hosts| hosts.get(&self.command_history.active_host));
        if let Some(cached) = cached {
            if history.entries != cached.entries {
                history.entries.clone_from(&cached.entries);
            }
            history.status_notice = cached.error.clone();
            history.loading = cached.loading;
            return;
        }
        history.entries.clear();
        history.loading = false;
        history.status_notice = None;
        if !history.supported {
            return;
        }
        if entity
            .as_ref()
            .is_none_or(|s| {
                let session = s.read(cx);
                session.status != LiveStatus::Connected
                    && !(session.protocol == "mosh"
                        && matches!(session.status, LiveStatus::Connecting | LiveStatus::Reconnecting))
            })
        {
            history.status_notice = Some("Waiting for the remote session to connect.".into());
            return;
        }
        if let Some(id) = id {
            self.fetch_host_history(id, cx);
        }
    }

    fn fetch_host_history(&mut self, sid: String, cx: &mut Context<Self>) {
        let Some(session) = self.workspace_controller.sessions.get_session(&sid) else {
            return;
        };
        let host_id = session.read(cx).host_id.clone();
        let row = self.command_history.remote.entry(sid.clone()).or_default()
            .entry(host_id.clone()).or_default();
        if row.loading {
            return;
        }
        self.command_history.next_request += 1;
        row.id = self.command_history.next_request;
        row.loading = true;
        row.error = None;
        self.read_host_history(sid, host_id, self.command_history.next_request, 0, cx);
    }

    fn read_host_history(
        &mut self,
        sid: String,
        host_id: Option<String>,
        request: u64,
        attempt: u8,
        cx: &mut Context<Self>,
    ) {
        let Some(hosts) = self.command_history.remote.get_mut(&sid) else {
            return;
        };
        let Some(row) = hosts.get_mut(&host_id).filter(|r| r.id == request && r.loading) else {
            return;
        };
        let manager = &self.workspace_controller.sessions;
        let Some(session) = manager.get_session(&sid)
            .filter(|s| s.read(cx).host_id == host_id)
        else {
            // A retry must never execute against a newly targeted host.
            hosts.remove(&host_id);
            return;
        };
        let session = session.read(cx);
        let transport = manager.get_transport(&sid);
        // Mosh can report connected before the companion transport is installed.
        if session.protocol == "mosh"
            && (matches!(session.status, LiveStatus::Connecting | LiveStatus::Reconnecting)
                || (session.status == LiveStatus::Connected && transport.is_none()))
        {
            if attempt >= 12 {
                row.loading = false;
                row.error = Some("Remote history is not ready yet. Try again shortly.".into());
                cx.notify();
                return;
            }
            let timer = cx.background_executor().timer(std::time::Duration::from_millis(1500));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |s, cx| {
                    s.read_host_history(sid, host_id, request, attempt + 1, cx);
                });
            }).detach();
            return;
        }
        let spec = manager.session_launch_spec(&sid);
        let companion = matches!(spec, Some(TerminalLaunchSpec::Mosh(_) | TerminalLaunchSpec::EternalTerminal(_)));
        let remote = companion || matches!(spec, Some(TerminalLaunchSpec::Ssh(_)));
        // Channel limits belong to this connection, not to saved host metadata.
        let limited = matches!(spec, Some(TerminalLaunchSpec::Ssh(cfg)) if cfg.single_channel_ssh);
        let task = TokioRuntime::handle(cx).spawn(async move {
            if limited {
                return Err("This connection permits only one SSH channel.".to_string());
            }
            let work = async {
                if !remote {
                    return Err("Unsupported terminal protocol.".into());
                }
                let transport = transport.ok_or("The remote session is not connected.")?;
                let output = transport
                    .exec_one_shot_with_options(HISTFILE_SCRIPT, history_options(companion))
                    .await
                    .map_err(|error| error.to_string())?;
                if output.exit_code != 0 {
                    return Err(output.stderr);
                }
                Ok(parse_remote(&output.stdout))
            };
            if companion {
                // Also bound waiting for the companion's SSH connection and queue.
                tokio::time::timeout(std::time::Duration::from_secs(16), work)
                    .await
                    .map_err(|_| "Reading remote history timed out.".to_owned())?
            } else {
                work.await
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |s, cx| {
                let Some(entry) = s
                    .command_history
                    .remote
                    .get_mut(&sid)
                    .and_then(|hosts| hosts.get_mut(&host_id))
                    .filter(|e| e.id == request)
                else {
                    return;
                };
                entry.loading = false;
                match result {
                    Ok(rows) => entry.entries = rows,
                    Err(error) => entry.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn handle_history_action(
        &mut self,
        action: &SidePanelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use SidePanelAction as A;
        match action {
            A::HistorySetSearch(query) => {
                UiInputRegistry::set_value(
                    &self.side_panel_state.history.search_key(),
                    query,
                    window,
                    cx,
                );
                self.side_panel_state.apply(action.clone());
            }
            A::HistorySetScope(scope) => {
                let history = &mut self.side_panel_state.history;
                if history.scope != *scope {
                    history.scroll_anchor.set(None);
                }
                if *scope == HistoryScope::Host && history.scope != *scope {
                    history.search_query.clear();
                    UiInputRegistry::set_value(&history.search_key(), "", window, cx);
                }
                self.side_panel_state.apply(action.clone());
            }
            A::HistoryRefresh => {
                let history = &self.side_panel_state.history;
                if history.scope == HistoryScope::Host && history.supported && !history.loading {
                    if let Some(sid) = history.session.clone() {
                        self.fetch_host_history(sid, cx);
                    }
                }
            }
            A::HistoryClear => {
                if !self.side_panel_state.history.confirm_clear
                    || self.side_panel_state.history.scope != HistoryScope::Global
                {
                    return true;
                }
                self.submit_history_edit(HistoryEdit::Clear, cx);
            }
            A::HistoryDelete(id) => {
                if self.side_panel_state.history.scope == HistoryScope::Global
                    && self.side_panel_state.history.global_entries.iter().any(|row| &row.id == id)
                {
                    self.submit_history_edit(HistoryEdit::Delete(id.clone()), cx);
                }
            }
            A::HistoryRunEntry(id) | A::HistoryInsertEntry(id) | A::HistorySaveSnippet(id) => {
                let Some(row) = self
                    .side_panel_state
                    .history
                    .rows()
                    .iter()
                    .find(|e| &e.id == id)
                    .cloned()
                else {
                    return true;
                };
                if matches!(action, A::HistorySaveSnippet(_)) {
                    self.new_library_command(row.command, window, cx);
                    return true;
                }
                let Some(ws) = self.workspace_controller.get_workspace(&self.active_tab_id) else {
                    return true;
                };
                let sid = &ws.read(cx).focused_session_id;
                if self.side_panel_state.history.session.as_ref() != Some(sid) {
                    return true;
                }
                if let Some(entity) = self.workspace_controller.sessions.get_session(sid) {
                    // A retarget may have happened since the row was rendered.
                    if self.side_panel_state.history.scope == HistoryScope::Host
                        && entity.read(cx).host_id != self.command_history.active_host
                    {
                        return true;
                    }
                    entity.update(cx, |session, cx| {
                        if session.status != netcatty_terminal::SessionStatus::Connected {
                            return;
                        }
                        session.insert_history_command(
                            &row.command,
                            matches!(action, A::HistoryRunEntry(_)),
                            cx,
                        );
                    });
                    ws.update(cx, |ws, cx| ws.focus_active_pane(window, cx));
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[path = "command_history_tests.rs"]
mod tests;

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
#[ignore = "requires the isolated Netcatty test SSH service with a synthetic .bash_history"]
fn host_history_reads_the_focused_ssh_session_and_stays_out_of_the_vault() {
    use gpui_kit::test::TestWindowExt;
    let port: u16 = std::env::var("NETCATTY_HISTORY_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let root = std::env::temp_dir().join(format!("netcatty-host-history-{}", uuid::Uuid::new_v4()));
    let (_test, shell, mut ui) = super::ui_test_support::window(&root);
    let ws_id = "history-remote";
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: ws_id.into(),
                title: "SSH fixture".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: Some("127.0.0.1".into()),
                status: SessionStatus::Connecting,
            });
            let config = s.terminal_config_for_host(None, cx);
            s.workspace_controller.open_workspace_session(
                ws_id,
                "history-ssh-session",
                "SSH fixture",
                "127.0.0.1",
                TerminalLaunchSpec::Ssh(netcatty_transport::SshConnectConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    username: "testuser".into(),
                    password: Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").expect("isolated guest password")),
                    auth_method: netcatty_transport::SshAuthMethod::Password,
                    host_key_policy: netcatty_transport::types::HostKeyPolicy::AcceptAll,
                    ..Default::default()
                }),
                None,
                config,
                cx,
            );
            s.set_active_tab_id(ws_id.into());
            s.side_panel_state.open_tool(SidePanelTool::History);
        })
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.update(|_, cx| {
            shell
                .read(cx)
                .side_panel_state
                .history
                .rows()
                .iter()
                .any(|r| r.command == "printf fixture-history")
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "SSH history did not arrive"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ui.update(|_, cx| {
        let history = &shell.read(cx).side_panel_state.history;
        assert_eq!(history.scope, HistoryScope::Host);
        assert_eq!(
            history.rows().first().unwrap().command,
            "printf second-fixture"
        );
        assert_eq!(
            history.rows().first().unwrap().timestamp,
            Some(1700000001000)
        );
    });
    // The empty-prefix SSH listing must include dotfiles. A subsequent
    // narrower request can reuse that listing without changing its meaning.
    for prefix in ["", ".bash_history"] {
        let names = ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session("history-ssh-session")
                .unwrap()
                .read(cx)
                .sink
                .completion_paths(netcatty_terminal::autocomplete::PathListingRequest {
                    directory: "/home/testuser/".into(),
                    cwd: None,
                    prefix: prefix.into(),
                    folders_only: false,
                    limit: 100,
                })
                .unwrap()
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let entries = loop {
            ui.run_until_parked();
            if let Ok(entries) = names.try_recv() {
                break entries;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "remote completion file listing"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert!(entries.iter().any(|(name, _)| name == ".bash_history"));
        assert!(entries.iter().all(|(name, _)| name.starts_with(prefix)));
    }
    super::ui_test_support::click(&mut ui, "sp-history-global");
    ui.update(|_, cx| assert!(shell.read(cx).side_panel_state.history.rows().is_empty()));
    super::ui_test_support::click(&mut ui, "sp-history-host");
    super::ui_test_support::click(&mut ui, "sp-history-refresh");
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(ws_id, cx)));
    assert!(VaultRuntime::open_in_dir(root.clone(), true)
        .unwrap()
        .snapshot()
        .shell_history
        .is_empty());
    let _ = std::fs::remove_dir_all(root);
}
