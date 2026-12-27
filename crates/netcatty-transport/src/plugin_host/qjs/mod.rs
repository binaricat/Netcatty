//! One thread per active package. JS objects never leave their owning context.
mod codecs;
mod context;
mod command;
pub(super) mod provider;
#[cfg(test)]
use command::CommandPending;
#[cfg(test)]
mod command_tests;
mod crypto;
mod fast_path;
mod history_view;
pub use history_view::historical_tool_view;
mod host_sftp;
pub use host_sftp::HOST_SFTP_RPC_LIMIT;
mod intl;
mod modules;
mod platform;
pub use platform::register_canvas_fonts;
mod port_forward;
mod rpc;
pub(super) mod secrets;
pub mod selected_context;
mod settings;
mod snippets;
pub use snippets::SNIPPETS_REPLY_LIMIT;
pub use settings::SettingsEditor;
mod storage;
mod streams;
pub mod terminals;
mod tools;
pub use tools::SidebarTools;
pub use selected_context::{
    CONTENT_BYTES as SELECTED_CONTEXT_CONTENT_BYTES, SelectedContextAuthority,
    SelectedContextCandidate, TITLE_MAX_CHARS as SELECTED_CONTEXT_TITLE_MAX_CHARS,
    validate_content_text as validate_selected_context_text,
};
pub use terminals::selection::{
    ActiveTerminalTarget, CapturedTerminalTarget, MAX_SELECTION_TEXT_BYTES,
    TerminalSelectionAuthority,
};
pub use rpc::PluginRequest;
mod timers;
mod timing;
mod urls;
mod views;

use super::{HostViewLaunch, HostViewUpdate, package::invalid, placement::{self, Placement}};
use crate::types::TransportError;
use netcatty_domain::plugin_semantic::SemanticView;
use parking_lot::Mutex;
use rquickjs::{Context, Ctx, Error, Exception, Function, Module, Object, Result, Runtime, Value};
use serde_json::{Value as Json, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

type Updates = async_channel::Sender<HostViewUpdate>;
const SLICE: Duration = Duration::from_secs(2);
const MAX_FRAME: usize = 1 << 20;

#[derive(Default)]
pub(super) struct Pool {
    changes: context::Changes,
    pub(super) sync_pending: Arc<super::sync_credentials::SyncPending>,
    pub(super) device: Option<Arc<netcatty_domain::storage::Device>>,
    editors: Arc<settings::Editors>,
    environment: Mutex<Option<Json>>,
    workers: Mutex<HashMap<String, std::sync::Weak<Worker>>>,
    next_runtime_id: AtomicU64,
    pub(super) sink: Mutex<Option<tokio::sync::mpsc::Sender<PluginRequest>>>,
    pub(super) policy: Arc<super::policy::Policy>,
    pub(super) plugins_root: Mutex<PathBuf>,
    pub(super) logger: Mutex<Option<Arc<super::audit_log::PluginLogWriter>>>,
    pub(super) byte_streams: Arc<super::byte_streams::ByteStreamBroker>,
    pub(super) ai_broker: Arc<super::ai_broker::PluginAiBroker>,
    pub(super) terminal_selection: Arc<terminals::selection::TerminalSelectionAuthority>,
    pub(super) selected_context: Arc<selected_context::SelectedContextAuthority>,
    pub(super) tokio: Mutex<Option<tokio::runtime::Handle>>,
}

struct Worker {
    leases:super::CredentialLeases,
    keys: Arc<context::Keys>,
    plugin: String,
    version: String,
    runtime_id: u64,
    instances: Mutex<std::collections::HashSet<String>>,
    root: PathBuf,
    tx: SyncSender<Command>,
    stop: CancellationToken,
    stopped: Arc<AtomicBool>,
}

enum Command {
    Open {
        id: String,
        view: String,
        params: Option<Json>,
        updates: Updates,
        notify_visibility: bool,
    },
    Environment(Json),
    SettingChanged(Json),
    TerminalEvent(Json),
    Viewport(String, Arc<Mutex<Viewport>>),
    Visibility(String, bool),
    Activate(String, Option<Json>),
    Event(String, Json),
    Tool(tools::Invocation),
    Execute(command::Invocation),
    Provider(provider::Invocation),
    Challenge(rpc::Challenge),
    Wake,
    Close(String),
    Reply(u64, rpc::RpcReply),
    Stop,
}

impl Worker {
    fn cancel(&self) {
        self.stop.cancel();
        self.leases.clear();
        self.keys.clear();
        let _ = self.tx.try_send(Command::Stop);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.clear();
    }
}

// One queued notification at most per view, even during continuous live resizing.
#[derive(Default)]
struct Viewport {
    size: (u16, u16),
    queued: bool,
}

pub(super) struct Handle {
    id: String,
    viewport: Option<Arc<Mutex<Viewport>>>,
    visible: Mutex<bool>,
    worker: Arc<Worker>,
    pub(super) tools: SidebarTools,
}

impl Handle {
    pub(super) fn set_visible(&self, visible: bool) -> bool {
        let mut previous = self.visible.lock();
        if *previous == visible || self.worker.stop.is_cancelled() {
            return true;
        }
        match self.worker.tx.try_send(Command::Visibility(self.id.clone(), visible)) {
            Ok(()) => {
                *previous = visible;
                true
            }
            Err(mpsc::TrySendError::Full(_)) => false,
            Err(mpsc::TrySendError::Disconnected(_)) => true,
        }
    }

    pub(super) fn set_viewport(&self, width: u16, height: u16) {
        let Some(viewport) = &self.viewport else { return };
        if width == 0 || height == 0 || self.worker.stop.is_cancelled() {
            return;
        }
        let mut state = viewport.lock();
        if state.size == (width, height) {
            return;
        }
        if !state.queued {
            let command = Command::Viewport(self.id.clone(), Arc::clone(viewport));
            if self.worker.tx.try_send(command).is_err() {
                return;
            }
            state.queued = true;
        }
        state.size = (width, height);
    }

    pub(super) fn activate(&self, params: Option<Json>) -> bool {
        !self.worker.stop.is_cancelled()
            && self.worker.tx.try_send(Command::Activate(self.id.clone(), params)).is_ok()
    }

    pub(super) fn send(&self, event: Json) -> bool {
        !self.worker.stop.is_cancelled()
            && self
                .worker
                .tx
                .try_send(Command::Event(self.id.clone(), event))
                .is_ok()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        self.tools.close();
        let mut instances = self.worker.instances.lock();
        instances.remove(&self.id);
        if self
            .worker
            .tx
            .try_send(Command::Close(self.id.clone()))
            .is_err()
        {
            self.worker.cancel();
        }
    }
}

impl Pool {
    pub(super) fn set_environment(&self, value: Json) {
        let workers = self.workers.lock();
        *self.environment.lock() = Some(value.clone());
        for worker in workers.values().filter_map(|w| w.upgrade()) {
            if !worker.stop.is_cancelled() && !worker.stopped.load(Ordering::Acquire) {
                let _ = worker.tx.try_send(Command::Environment(value.clone()));
            }
        }
    }

    pub(super) fn publish_terminal_event(&self, event: Json) -> std::result::Result<(), &'static str> {
        let normalized = terminals::events::normalize_terminal_event(&event)?;
        let active: Vec<Arc<Worker>> = self
            .workers
            .lock()
            .values()
            .filter_map(|w| w.upgrade())
            .filter(|w| !w.stop.is_cancelled() && !w.stopped.load(Ordering::Acquire))
            .collect();
        for worker in active {
            let allowed = self.policy.access(&worker.plugin, &worker.version, "terminal.metadata")
                == netcatty_domain::plugin_permission_panel::Access::Allow
                || self.policy.access(&worker.plugin, &worker.version, "provider.terminal")
                    == netcatty_domain::plugin_permission_panel::Access::Allow;
            if allowed {
                let _ = worker.tx.try_send(Command::TerminalEvent(normalized.clone()));
            }
        }
        Ok(())
    }

    pub fn stop(&self, plugin: &str) {
        self.editors.invalidate(Some(plugin));
        if let Some(worker) = self.workers.lock().remove(plugin).and_then(|w| w.upgrade()) {
            worker.cancel();
        }
        self.byte_streams.release_plugin(plugin);
        self.ai_broker.release_plugin(plugin);
        self.terminal_selection.release_plugin(plugin);
        self.selected_context.release_plugin(plugin);
    }
    pub fn clear(&self) {
        self.editors.invalidate(None);
        for (_, worker) in self.workers.lock().drain() {
            if let Some(w) = worker.upgrade() {
                w.cancel()
            }
        }
        self.byte_streams.release_all();
        self.ai_broker.release_all();
        self.terminal_selection.clear_all();
        self.selected_context.release_all();
    }
    pub fn open(
        &self,
        plugin: &str,
        launch: HostViewLaunch,
        manifest: Json,
        updates: Updates,
    ) -> std::result::Result<Handle, TransportError> {
        let root = launch.root.canonicalize()?;
        let entry = launch
            .entry
            .canonicalize()?
            .strip_prefix(&root)
            .map_err(invalid)?
            .to_str()
            .ok_or_else(|| invalid("invalid module name"))?
            .replace('\\', "/");
        let overlay = manifest["contributes"]["views"]
            .as_array()
            .and_then(|vs| vs.iter().find(|v| v["id"] == launch.view_id))
            .and_then(|v| v["location"].as_str())
            .and_then(Placement::resolve)
            .is_some_and(|place| matches!(place, Placement::Overlay));
        let opted_in = |feature: &str| placement::has_feature(&manifest["features"], feature);
        let viewport = opted_in("views.viewport").then(|| Arc::new(Mutex::new(Viewport::default())));
        let notify_visibility = opted_in("views.visibility");
        let visible = Mutex::new(true);
        let version = manifest["version"].as_str().unwrap_or_default().to_owned();
        self.policy
            .sync(plugin, &version, true, &manifest["permissions"]);
        if !manifest["permissions"]["required"].as_array().is_some_and(|a| a.iter().any(|p| p == "views"))
            || self.policy.access(plugin, &version, "views")
                == netcatty_domain::plugin_permission_panel::Access::Deny
        {
            return Err(invalid("view permission required"));
        }
        let worker = self.worker(plugin, root, entry, launch.storage_dir, manifest)?;
        let tools = SidebarTools::new(self, &worker, plugin, version, &launch.view_id);
        let id = launch.instance_id;
        let mut instances = worker.instances.lock();
        if instances.len() >= 32 || instances.contains(&id) {
            return Err(invalid("invalid view instance"));
        }
        worker
            .tx
            .try_send(Command::Open {
                id: id.clone(),
                view: launch.view_id,
                // The overlay host sends user parameters via activation,
                // independently of creating or reusing the instance.
                params: (!overlay).then_some(launch.params),
                updates,
                notify_visibility,
            })
            .map_err(|_| invalid("plugin unavailable"))?;
        instances.insert(id.clone());
        drop(instances);
        Ok(Handle {
            id,
            worker,
            tools,
            viewport,
            visible,
        })
    }

    fn worker(
        &self,
        plugin: &str,
        root: PathBuf,
        entry: String,
        directory: PathBuf,
        manifest: Json,
    ) -> std::result::Result<Arc<Worker>, TransportError> {
        let mut pool = self.workers.lock();
        pool.retain(|_, w| w.strong_count() > 0);
        let worker = match pool.get(plugin).and_then(|w| w.upgrade()) {
            Some(w)
                if w.root == root
                    && !w.stopped.load(Ordering::Acquire)
                    && !w.stop.is_cancelled() =>
            {
                w
            }
            previous => {
                if let Some(w) = previous {
                    w.cancel();
                }

                let (tx, rx) = mpsc::sync_channel(64);
                let stop = CancellationToken::new();
                let stopped = Arc::new(AtomicBool::new(false));
                let runtime_id = self.next_runtime_id.fetch_add(1, Ordering::Relaxed) + 1;
                let worker_version = manifest["version"].as_str().unwrap_or_default().to_owned();
                let worker = Arc::new(Worker {
                    leases:super::CredentialLeases::new(stop.clone()),
                    keys: Arc::new(context::Keys::new(&self.changes, plugin)),
                    plugin: plugin.to_owned(),
                    version: worker_version,
                    runtime_id,
                    instances: Mutex::default(),
                    root: root.clone(),
                    tx,
                    stop: stop.clone(),
                    stopped: stopped.clone(),
                });
                let tokio_handle = self
                    .tokio
                    .lock()
                    .clone()
                    .or_else(|| tokio::runtime::Handle::try_current().ok());
                let plugin_name = manifest["displayName"]["en"]
                    .as_str()
                    .or_else(|| manifest["displayName"].as_str())
                    .or_else(|| manifest["name"].as_str())
                    .unwrap_or(plugin)
                    .to_owned();
                let byte_streams = Arc::clone(&self.byte_streams);
                let ai_broker = Arc::clone(&self.ai_broker);
                let terminal_selection = Arc::clone(&self.terminal_selection);
                let selected_context = Arc::clone(&self.selected_context);
                let link = rpc::Link {
                    leases:worker.leases.clone(),
                    keys: Arc::clone(&worker.keys),
                    editors: self.editors.clone(),
                    plugin: plugin.into(),
                    plugin_name,
                    runtime_id,
                    directory,
                    device: self.device.clone(),
                    sync_pending: self.sync_pending.clone(),
                    plugins_root: self.plugins_root.lock().clone(),
                    policy: self.policy.clone(),
                    logger: self.logger.lock().clone(),
                    byte_streams: Arc::clone(&byte_streams),
                    ai_broker: Arc::clone(&ai_broker),
                    tokio: tokio_handle,
                    stop: stop.clone(),
                    reply: worker.tx.clone(),
                    sink: self.sink.lock().clone(),
                };
                let plugin_cleanup = plugin.to_owned();
                let environment=self.environment.lock().clone().unwrap_or_else(||json!({
                    "locale":"en", "theme":"light", "reducedMotion":false, "highContrast":false,"themeTokens":{}
                }));
                std::thread::Builder::new()
                    .name(format!("plugin-{plugin}"))
                    .stack_size(8 << 20)
                    .spawn(move || {
                        let keys = Arc::clone(&link.keys);
                        run(root, entry, manifest, rx, stop.clone(), link, environment);
                        stop.cancel();
                        keys.clear();
                        byte_streams.release_runtime(&plugin_cleanup, runtime_id);
                        ai_broker.release_runtime(&plugin_cleanup, runtime_id);
                        terminal_selection.release_runtime(runtime_id);
                        selected_context.release_runtime(runtime_id);
                        stopped.store(true, Ordering::Release);
                    })
                    .map_err(invalid)?;
                pool.insert(plugin.into(), Arc::downgrade(&worker));
                worker
            }
        };
        Ok(worker)
    }
}

fn run(
    root: PathBuf,
    entry: String,
    manifest: Json,
    rx: Receiver<Command>,
    stop: CancellationToken,
    link: rpc::Link,
    environment: Json,
) {
    let trace = timing::Trace::default();
    trace.step("initial_wait");
    // Register the first response channel before activation so startup failures
    // are visible to the caller even if no update was emitted.
    // Environment notifications can race the first request after publication
    // in the pool. The plugin has no active listeners yet.
    let mut environment = environment;
    let first = loop {
        match rx.recv() {
            Ok(first @ (Command::Open { .. } | Command::Execute(_) | Command::Provider(_))) => break first,
            Ok(Command::Environment(current)) if !stop.is_cancelled() => environment = current,
            Ok(Command::SettingChanged(_)) | Ok(Command::TerminalEvent(_)) => continue,
            _ => return,
        }
    };
    trace.step("host_setup");
    let channels = Rc::new(RefCell::new(HashMap::<String, Updates>::new()));
    if let Command::Open { id, updates, .. } = &first {
        channels.borrow_mut().insert(id.clone(), updates.clone());
    }
    // The host still has to load bindings and authorize the view. Cancellation
    // is active throughout setup, but no package code can run yet.
    let deadline = Rc::new(Cell::new(None::<Instant>));
    let activation_failed = Cell::new(false);
    let cleanup = Rc::new(Cell::new(false));
    let execute = || -> Result<()> {
        let rt = Runtime::new()?;
        // A 64 MiB file and its text decoding can coexist. This is a limit,
        // not an upfront allocation. Ordinary plugins keep the lower ceiling.
        let is_heavy = ["required", "optional"].iter().any(|key| {
            manifest["features"][*key].as_array().is_some_and(|arr| {
                arr.iter().any(|f| f == "network.byte-streams" || f == "host.interactions")
            })
        });
        rt.set_memory_limit(if is_heavy { 192 << 20 } else { 64 << 20 });
        rt.set_max_stack_size(2 << 20);
        let generation = root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let package = modules::Package(root);
        rt.set_loader(package.clone(), package.clone());
        let due = deadline.clone();
        let cancelled = stop.clone();
        let closing = cleanup.clone();
        let interrupted = move || {
            due.get().is_some_and(|end| Instant::now() >= end)
                || (!closing.get() && cancelled.is_cancelled())
        };
        rt.set_interrupt_handler(Some(Box::new(interrupted.clone())));
        let context = Context::full(&rt)?;
        context.with(|ctx| {
            let logger = link.logger.clone();
            let timers = Rc::new(timers::Timers::default());
            let state = Rc::new(views::State::new(channels.clone()));
            let bridge = rpc::Bridge::new(link, &manifest, &generation, Rc::downgrade(&state));
            let result = (|| -> Result<()> {
                codecs::install(&ctx)?;
                crypto::install(&ctx)?;
                platform::install(&ctx, interrupted)?;
                intl::install(&ctx)?;
                urls::install(&ctx)?;
                timers.install(&ctx)?;
                let api = state.install(&ctx, &manifest, logger)?;
                state.environment(&ctx, &api, &environment)?;
                bridge.install(&ctx, &api)?;
                context::install(&ctx, &api, &bridge)?;
                let invoke: Function = api.get("__invokeAiTool")?;
                api.remove("__invokeAiTool")?;
                let provide = provider::install(&ctx, &api, &manifest)?;
                let dispatch = command::install(&ctx, &api, &bridge, &manifest)?;
                let mut queue = std::collections::VecDeque::new();
                // Service RPC completions and timers while activation awaits the host.
                // Hold view traffic until registration has finished.
                let next_timeout = || timers.wait().into_iter().chain(bridge.commands.wait()).min();
                // recv_timeout(0) consumes queued messages before reporting a
                // timeout. Give a due timer a turn after a bounded message burst.
                // Yield back to messages after one timer, even for busy intervals.
                let due = |burst: u8| {
                    bridge.commands.wait() == Some(Duration::ZERO)
                        || (burst >= 8 && timers.wait() == Some(Duration::ZERO))
                };
                let settle = |promise: &rquickjs::Promise, queue: &mut std::collections::VecDeque<Command>| -> Result<()> {
                    let expires = Instant::now() + Duration::from_secs(45);
                    let mut burst = 0u8;
                    loop {
                        if let Some(result) = promise.result::<()>() {
                            return result;
                        }
                        if stop.is_cancelled() || Instant::now() >= expires {
                            return Err(Error::WouldBlock);
                        }
                        let timeout = next_timeout()
                            .unwrap_or(Duration::MAX)
                            .min(expires.saturating_duration_since(Instant::now()));
                        trace.step("host_wait");
                        let command = if due(burst) {
                            Err(RecvTimeoutError::Timeout)
                        } else {
                            rx.recv_timeout(timeout)
                        };
                        burst = if command.is_ok() { burst.saturating_add(1) } else { 0 };
                        trace.step("activation_reply");
                        deadline.set(Some(Instant::now() + SLICE));
                        match command {
                            Ok(Command::Reply(id, value)) => bridge.reply(&ctx, id, value)?,
                            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => {
                                return Err(Error::WouldBlock);
                            }
                            Ok(cmd) if queue.len() < 64 => queue.push_back(cmd),
                            Ok(_) => return Err(Error::Unknown),
                            Err(RecvTimeoutError::Timeout)
                                if next_timeout() == Some(Duration::ZERO) =>
                            {
                                if !bridge.expire_commands(&ctx)? {
                                    timers.fire(&ctx)?
                                }
                            }
                            Err(_) => return Err(Error::WouldBlock),
                        }
                        drain(&ctx, deadline.get(), &stop)?;
                    }
                };
                // User-initiated commands need no view permission. A command-first
                // worker must still request it before delivering the first view.
                let mut authorized = false;
                if let Command::Open { ref view, .. } = first {
                    trace.step("authorize");
                    let authorization = bridge.authorize_view(&ctx, view)?;
                    if let Err(error) = settle(&authorization, &mut queue) {
                        activation_failed.set(true);
                        return Err(error);
                    }
                    authorized = true;
                }
                queue.push_front(first);
                trace.step("entry_read");
                let source = package.source(&entry)?;
                if stop.is_cancelled() {
                    return Err(Error::WouldBlock);
                }
                trace.step("compile");
                // Compilation, imported modules and synchronous activation share
                // one slice. Slow host setup must not spend that slice.
                deadline.set(Some(Instant::now() + SLICE));
                let module = Module::declare(ctx.clone(), entry.as_str(), source)?;
                trace.step("evaluate");
                let (module, loaded) = module.eval()?;
                trace.step("evaluate_jobs");
                drain(&ctx, deadline.get(), &stop)?;
                settle(&loaded, &mut queue)?;
                trace.step("activate");
                let plugin: Object = module.get("default")?;
                let activate: Function = plugin.get("activate")?;
                let started: Value =
                    activate.call((rquickjs::function::This(plugin.clone()), api.clone()))?;
                trace.step("activate_jobs");
                drain(&ctx, deadline.get(), &stop)?;
                if let Some(promise) = started.as_promise() {
                    settle(promise, &mut queue)?;
                }

                let mut burst = 0u8;
                while !stop.is_cancelled() {
                    trace.step("idle");
                    // A steady stream of view events must not starve command timeouts.
                    let command = if due(burst) {
                        None
                    } else if let Some(cmd) = queue.pop_front() {
                        Some(cmd)
                    } else {
                        match next_timeout() {
                            Some(timeout) => match rx.recv_timeout(timeout) {
                                Ok(c) => Some(c),
                                Err(RecvTimeoutError::Timeout) => None,
                                Err(RecvTimeoutError::Disconnected) => break,
                            },
                            None => match rx.recv() {
                                Ok(c) => Some(c),
                                Err(_) => break,
                            },
                        }
                    };
                    burst = if command.is_some() { burst.saturating_add(1) } else { 0 };
                    trace.step(match &command {
                        Some(Command::Open { .. }) => "open",
                        Some(Command::Close(_)) => "close",
                        Some(Command::Environment(_)) => "environment",
                        Some(Command::SettingChanged(_)) => "setting",
                        Some(Command::TerminalEvent(_)) => "terminal.event",
                        Some(Command::Viewport(..)) => "viewport",
                        Some(Command::Visibility(..)) => "visibility",
                        Some(Command::Activate(..)) => "view.activate",
                        Some(Command::Event(..)) => "event",
                        Some(Command::Reply(..)) => "reply",
                        Some(Command::Tool(_)) => "tool",
                        Some(Command::Execute(_)) => "command",
                        Some(Command::Provider(_)) => "provider",
                        Some(Command::Challenge(_)) => "challenge",
                        Some(Command::Wake) => "wake",
                        Some(Command::Stop) => "stop",
                        None => "timer",
                    });
                    deadline.set(Some(Instant::now() + SLICE));
                    match command {
                        Some(Command::Stop) => break,
                        Some(Command::Reply(id, value)) => bridge.reply(&ctx, id, value)?,
                        Some(Command::SettingChanged(event)) => state.setting_changed(&ctx, &event),
                        Some(Command::TerminalEvent(event)) => state.terminal_event(&ctx, &event),
                        Some(Command::Environment(env)) => {
                            // Shutdown can start while recv() is waiting on the queue.
                            if stop.is_cancelled() {
                                break;
                            }
                            state.change_environment(&ctx, &api, &env)?
                        }
                        Some(Command::Tool(call)) => tools::execute(&ctx, &invoke, call),
                        Some(Command::Execute(call)) => command::execute(&ctx, &dispatch, call),
                        Some(Command::Provider(call)) => provider::execute(&ctx, &bridge, &provide, call),
                        Some(Command::Challenge(prompt)) => bridge.challenge(prompt),
                        Some(Command::Wake) => {},
                        Some(command) => {
                            if !authorized {
                                if let Command::Open { view, updates, .. } = &command {
                                    let authorization = bridge.authorize_view(&ctx, view)?;
                                    if let Err(err) = settle(&authorization, &mut queue) {
                                        let _ = ctx.catch();
                                        let _ = updates.force_send(HostViewUpdate::Failed(
                                            "Permission to open this plugin was not granted.".into(),
                                        ));
                                        if !matches!(err, Error::Exception) {
                                            return Err(err);
                                        }
                                        continue;
                                    }
                                    authorized = true;
                                }
                            }
                            state.process(&ctx, command)?;
                        }
                        None => {
                            if !bridge.expire_commands(&ctx)? {
                                timers.fire(&ctx)?
                            }
                        }
                    }
                    if stop.is_cancelled() {
                        break;
                    }
                    trace.step("jobs");
                    drain(&ctx, deadline.get(), &stop)?;
                }
                trace.step("deactivate");
                cleanup.set(true);
                deadline.set(Some(Instant::now() + Duration::from_millis(250)));
                if let Ok(f) = plugin.get::<_, Function>("deactivate") {
                    let _: Result<()> = f.call((rquickjs::function::This(plugin.clone()),));
                }
                state.dispose();
                drain(&ctx, deadline.get(), &CancellationToken::new())?;
                Ok(())
            })();
            trace.step("release");
            if result.is_err() {
                let _ = ctx.catch();
            }
            result
        })
    };
    let failure = execute().err().map(|_| {
        if activation_failed.get() {
            "Permission to open this plugin was not granted. Retry to request access."
        } else if deadline.get().is_some_and(|end| Instant::now() >= end) {
            "Plugin execution timed out"
        } else {
            "Plugin execution failed or exceeded its resource limits"
        }
    });
    if let Some(reason) = failure.filter(|_| !stop.is_cancelled()) {
        for channel in channels.borrow().values() {
            let _ = channel.force_send(HostViewUpdate::Failed(reason.into()));
        }
        while let Ok(cmd) = rx.try_recv() {
            if let Command::Open { updates, .. } = cmd {
                let _ = updates.force_send(HostViewUpdate::Failed(reason.into()));
            }
        }
    }
}

// Bound promise chains too. A JavaScript interrupt is not guaranteed between
// short promise callbacks that requeue themselves forever.
fn drain(ctx: &Ctx, deadline: Option<Instant>, stop: &CancellationToken) -> Result<()> {
    let deadline = deadline.ok_or(Error::Unknown)?;
    for _ in 0..16384 {
        if Instant::now() >= deadline || stop.is_cancelled() {
            return Err(Error::Unknown);
        }
        // SAFETY: our single live context owns the runtime lock for the whole
        // call. JS_ExecutePendingJob borrows the context and does not free it.
        let status = unsafe {
            let rt = rquickjs::qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
            rquickjs::qjs::JS_ExecutePendingJob(rt, &mut std::ptr::null_mut())
        };
        if status == 0 {
            return Ok(());
        }
        if status < 0 {
            return Err(Error::Exception);
        }
    }
    Err(Error::Unknown)
}

#[cfg(test)]
mod phase4_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod tool_tests;

#[cfg(test)]
mod viewport_tests;
