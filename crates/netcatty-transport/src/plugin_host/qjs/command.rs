//! Run browser-plugin commands on the exact same worker as its views. Neither
//! handler registrations nor JS values are copied into host-side state.
use super::*;
use crate::plugin_host::{commands::validate_invocation, host_view_entry};

type Outcome = std::result::Result<Json, TransportError>;

pub(super) struct Invocation {
    pub(super) payload: String,
    pub(super) result: SyncSender<Outcome>,
    pub(super) deadline: Instant,
    pub(super) cancelled: CancellationToken,
}

/// Keep the worker alive while a command is the only open contribution.
/// The caller releases the package generation guard before waiting.
pub(in crate::plugin_host) struct CommandPending {
    worker: Arc<Worker>,
    result: Receiver<Outcome>,
    deadline: Instant,
    cancelled: CancellationToken,
}

impl CommandPending {
    pub(in crate::plugin_host) fn wait(self) -> Outcome {
        let result = self
            .result
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()));
        if self.worker.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        match result {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => Err(TransportError::Timeout("Plugin command".into())),
            Err(RecvTimeoutError::Disconnected) => Err(invalid("Plugin command unavailable")),
        }
    }
}

impl Drop for CommandPending {
    fn drop(&mut self) {
        self.cancelled.cancel();
    }
}

impl Pool {
    pub(super) fn contribution_worker(
        &self,
        plugin: &str,
        root: PathBuf,
        manifest: Json,
    ) -> std::result::Result<Arc<Worker>, TransportError> {
        let root = root.canonicalize()?;
        let entry = host_view_entry(&root, &manifest)?.canonicalize()?;
        let module = entry
            .strip_prefix(&root)
            .map_err(invalid)?
            .to_str()
            .ok_or_else(|| invalid("Invalid module name"))?
            .replace('\\', "/");
        let directory = self.plugins_root.lock().join("data").join(plugin);
        std::fs::create_dir_all(&directory)?;
        let version = manifest["version"]
            .as_str()
            .ok_or_else(|| invalid("Missing plugin version"))?;
        self.policy
            .sync(plugin, version, true, &manifest["permissions"]);
        self.worker(plugin, root, module, directory, manifest)
    }

    pub(in crate::plugin_host) fn start_command(
        &self,
        plugin: &str,
        root: PathBuf,
        manifest: Json,
        id: &str,
        args: Option<Json>,
        invocation: Json,
    ) -> std::result::Result<CommandPending, TransportError> {
        if manifest["id"] != plugin || !invocation["context"].is_object() {
            return Err(invalid("Invalid command invocation"));
        }
        let interactive = validate_invocation(
            &mut self.conditions(),
            &manifest,
            plugin,
            id,
            &invocation["context"],
        )?;
        let mut payload = json!({"command":id, "invocation":invocation});
        if let Some(args) = args {
            payload["args"] = args;
        }
        let payload = payload.to_string();
        if payload.len() > MAX_FRAME {
            return Err(invalid("Command arguments exceed limit"));
        }
        let worker = self.contribution_worker(plugin, root, manifest)?;
        let deadline = Instant::now() + Duration::from_secs(if interactive { 180 } else { 30 });
        let cancelled = CancellationToken::new();
        let (tx, result) = mpsc::sync_channel(1);
        worker
            .tx
            .try_send(Command::Execute(Invocation {
                payload,
                result: tx,
                deadline,
                cancelled: cancelled.clone(),
            }))
            .map_err(|_| invalid("Plugin command queue unavailable"))?;
        Ok(CommandPending {
            worker,
            result,
            deadline,
            cancelled,
        })
    }
}

pub(super) fn install<'js>(
    cx: &Ctx<'js>,
    api: &Object<'js>,
    bridge: &Rc<rpc::Bridge<'js>>,
    manifest: &Json,
) -> Result<Function<'js>> {
    // Only retain the manifest fields needed by host validation.
    let owned = json!({
        "id":manifest["id"],
        "version":manifest["version"],
        "features":manifest["features"],
        "contributes":{"commands":manifest["contributes"]["commands"]},
        "activationEvents":manifest["activationEvents"],
    });
    let interactive: Vec<String> = owned["contributes"]["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["interactive"] == true)
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    let weak = Rc::downgrade(bridge);
    let begin = Function::new(
        cx.clone(),
        move |cx: Ctx<'js>, id: String, remaining: u32| {
            let bridge = weak.upgrade().ok_or(Error::Unknown)?;
            let limit = if interactive.contains(&id) {
                180_000
            } else {
                30_000
            };
            bridge.begin_command(&cx, Duration::from_millis(remaining.min(limit).into()))
        },
    )?;
    let weak = Rc::downgrade(bridge);
    let finish = Function::new(
        cx.clone(),
        move |cx: Ctx<'js>, ticket: u64, success: bool| {
            weak.upgrade()
                .ok_or(Error::Unknown)?
                .finish_command(&cx, ticket, success, false)
        },
    )?;
    let plugin = bridge.link.plugin.clone();
    let weak = Rc::downgrade(bridge);
    let authorize = Function::new(cx.clone(), move |cx: Ctx<'js>, id: String, text: String| {
        let bridge = weak.upgrade().ok_or(Error::Unknown)?;
        if text.len() > MAX_FRAME
            || validate_invocation(
                &mut bridge.link.keys.evaluator(),
                &owned,
                &bridge.link.plugin,
                &id,
                &json!({}),
            )
            .is_err()
        {
            return Err(Exception::throw_type(&cx, "Plugin command unavailable"));
        }
        bridge.start(&cx, "commands.execute", "commands", "", "[]".into())
    })?;
    let factory: Function = cx.eval(include_str!("command.js"))?;
    factory.call((api.clone(), plugin, authorize, begin, finish, MAX_FRAME))
}

pub(super) fn execute<'js>(cx: &Ctx<'js>, dispatch: &Function<'js>, call: Invocation) {
    let Invocation {
        payload,
        result,
        deadline,
        cancelled,
    } = call;
    if cancelled.is_cancelled() || Instant::now() >= deadline {
        return;
    }
    // Let the worker keep servicing timers, view messages and host replies.
    let outcome = (|| -> Result<()> {
        let done = Function::new(cx.clone(), move |success: bool, text: String| {
            if cancelled.is_cancelled() || Instant::now() >= deadline {
                return;
            }
            let outcome = if success && text.len() <= MAX_FRAME {
                serde_json::from_str(&text).map_err(|_| invalid("Invalid plugin command result"))
            } else {
                Err(invalid("Plugin command failed"))
            };
            let _ = result.try_send(outcome);
        })?;
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        dispatch.call((cx.json_parse(payload)?, remaining, done))
    })();
    if outcome.is_err() {
        let _ = cx.catch();
    }
}

// Runtime-scoped host interactions. A command can race a view or another
// command, so cancelling the runtime itself would close unrelated content.
// The monotonically allocated RPC ticket also marks the earliest prompt the
// command can own. Never adopt a dialog already open before the first command.
#[derive(Default)]
pub(super) struct Active<'js> {
    deadlines: RefCell<HashMap<u64, (Instant, Function<'js>, Option<CancellationToken>)>>,
    prompts: RefCell<HashMap<u64, (CancellationToken, Option<u64>)>>,
}

impl Active<'_> {
    pub(super) fn wait(&self) -> Option<Duration> {
        let now = Instant::now();
        self.deadlines
            .borrow()
            .values()
            .map(|(end, _, token)| {
                if token.as_ref().is_some_and(CancellationToken::is_cancelled) {
                    Duration::ZERO
                } else {
                    end.saturating_duration_since(now)
                }
            })
            .min()
    }

    pub(super) fn request_token(
        &self,
        stop: &CancellationToken,
        id: u64,
        method: &str,
        ask: bool,
        owner: Option<u64>,
    ) -> CancellationToken {
        if !self.deadlines.borrow().is_empty()
            && method != "views.activate"
            && (ask
                || matches!(
                    method,
                    "ui.confirm"
                        | "ui.input"
                        | "ui.quickPick"
                        | "ui.openExternalUrl"
                        | "ui.saveFile"
                        | "ui.openFile"
                        | "vault.selectHosts"
                        | "vault.requestConnect"
                        | "network.stream.connectViaHost"
                        | "clipboard.writeText"
                        | "clipboard.readText"
                ))
        {
            let token = stop.child_token();
            self.prompts.borrow_mut().insert(id, (token.clone(), owner));
            return token;
        }
        stop.clone()
    }

    pub(super) fn replied(&self, id: u64) {
        self.prompts.borrow_mut().remove(&id);
    }
}

impl<'js> rpc::Bridge<'js> {
    fn begin_command(&self, cx: &Ctx<'js>, remaining: Duration) -> Result<Object<'js>> {
        self.begin_operation(cx, remaining, None)
    }

    pub(super) fn begin_operation(
        &self,
        cx: &Ctx<'js>,
        remaining: Duration,
        stop: Option<CancellationToken>,
    ) -> Result<Object<'js>> {
        if self.commands.deadlines.borrow().len() >= 64 {
            return Err(Exception::throw_range(cx, rpc::OVERLOAD));
        }
        let ticket = self.next_id();
        let (expired, _, reject) = cx.promise()?;
        let lease = Object::new(cx.clone())?;
        lease.set("ticket", ticket)?;
        lease.set("expired", expired)?;
        self.commands
            .deadlines
            .borrow_mut()
            .insert(ticket, (Instant::now() + remaining, reject, stop));
        Ok(lease)
    }

    pub(super) fn expire_commands(&self, cx: &Ctx<'js>) -> Result<bool> {
        let now = Instant::now();
        let expired = self
            .commands
            .deadlines
            .borrow()
            .iter()
            .filter_map(|(&id, (end, _, stop))| {
                (*end <= now || stop.as_ref().is_some_and(CancellationToken::is_cancelled))
                    .then_some(id)
            })
            .collect::<Vec<_>>();
        for &ticket in &expired {
            self.finish_command(cx, ticket, false, true)?;
        }
        Ok(!expired.is_empty())
    }

    pub(super) fn finish_command(
        &self,
        cx: &Ctx<'js>,
        ticket: u64,
        success: bool,
        timed_out: bool,
    ) -> Result<()> {
        let Some((_, reject, provider)) = self.commands.deadlines.borrow_mut().remove(&ticket)
        else {
            return Ok(());
        };
        if timed_out {
            reject.call::<_, ()>(("Command timed out",))?;
        }
        let last = self.commands.deadlines.borrow().is_empty();
        if !success || last {
            let orphans = self
                .commands
                .prompts
                .borrow()
                .iter()
                // Explicit provider grants belong solely to their request.
                // An unrelated command, preview or page can still be live.
                .filter(|(id, (_, owner))| match owner {
                    Some(owner) => *owner == ticket,
                    None => last || (provider.is_none() && **id > ticket),
                })
                .map(|(&id, (token, _))| (id, token.clone()))
                .collect::<Vec<_>>();
            for (id, token) in orphans {
                token.cancel();
                self.reply(cx, id, Err("Command ended"))?;
            }
        }
        Ok(())
    }
}
