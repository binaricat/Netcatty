//! One embedded runtime per run. QuickJS values stay on the blocking worker.
//! Awaiting terminal I/O does not consume the JavaScript execution budget.
use super::*;
use futures::{stream::FuturesUnordered, StreamExt};
use rquickjs::{Context, Function, Object, Promise, Runtime};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Deserialize)]
struct Request {
    method: String,
    #[serde(default)]
    params: Value,
}

pub(super) fn execute(
    request: ScriptRunRequest,
    transport: Arc<dyn TerminalTransport>,
    output_buffer: Arc<ScriptOutputBuffer>,
    shared: Arc<ScriptRunShared>,
) -> Result<(), String> {
    shared.push_log(
        "info",
        format!(
            "Starting JavaScript script '{}' on {}",
            request.script_label, request.host.hostname
        ),
    );
    let (output_buffer, snapshot) = if let Some(read) = &shared.hooks.get_screen_snapshot {
        output_buffer.script_view(shared.host.protocol == "local", || read(&shared.session_id))
    } else {
        (output_buffer, None)
    };
    let initial_screen = snapshot.unwrap_or(ScriptScreenSnapshot {
        lines: Vec::new(),
        rows: 24,
        cols: 80,
        current_row: 0,
    });
    let app_version = shared
        .hooks
        .app_version
        .as_deref()
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    let bootstrap = json!({
        "source": request.source,
        "connected": !output_buffer.is_closed(),
        "version": app_version,
        "screen": {
            "rows": initial_screen.rows,
            "cols": initial_screen.cols,
            "currentRow": initial_screen.current_row,
        },
        "host": {
            "label": request.host.label,
            "hostname": request.host.hostname,
            "username": request.host.username,
            "port": request.host.port,
            "protocol": request.host.protocol,
        }
    });
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(64 << 20);
    runtime.set_max_stack_size(512 << 10);
    // Electron SCRIPT_SYNC_EXECUTION_TIMEOUT_MS, excluding host waits.
    let budget = Duration::from_secs(1);
    let deadline = Rc::new(Cell::new(Instant::now() + budget));
    let limit = deadline.clone();
    let cancel = shared.cancel.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        cancel.is_cancelled() || Instant::now() > limit.get()
    })));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    context.with(|ctx| {
        let error = |e: rquickjs::Error| {
            if Instant::now() > deadline.get() {
                return "JavaScript execution time limit exceeded".to_owned();
            }
            let caught = rquickjs::CaughtError::from_error(&ctx, e);
            // rquickjs Display otherwise labels even syntax errors as "Error".
            if let rquickjs::CaughtError::Exception(ex) = &caught {
                if let Ok(name) = ex.as_object().get::<_, String>("name") {
                    return caught
                        .to_string()
                        .replacen("Error:", &format!("{name}:"), 1);
                }
            }
            caught.to_string()
        };
        let factory: Function = ctx.eval(include_str!("automation.js")).map_err(error)?;
        let bridge: Object = factory.call((bootstrap.to_string(),)).map_err(error)?;
        let next: Function = bridge.get("next").map_err(error)?;
        let reply: Function = bridge.get("reply").map_err(error)?;
        let run: Function = bridge.get("run").map_err(error)?;
        let promise: Promise = run.call(()).map_err(error)?;
        let handle = tokio::runtime::Handle::current();
        // Pending host futures stay local to this worker. Dropping the collection on
        // exit cancels outstanding waits, including losers of Promise.race.
        let waiting = RefCell::new(BTreeMap::new());
        let mut pending = FuturesUnordered::new();
        loop {
            if shared.cancel.is_cancelled() {
                return Err(STOP_REASON.into());
            }
            let done = match promise.finish::<()>() {
                Ok(()) => true,
                Err(rquickjs::Error::WouldBlock) => false,
                Err(e) => return Err(error(e)),
            };
            while let Some(frame) = next.call::<_, Option<rquickjs::Array>>(()).map_err(error)? {
                let id: u32 = frame.get(0).map_err(error)?;
                let payload: String = frame.get(1).map_err(error)?;
                let req: Request = serde_json::from_str(&payload).map_err(|e| e.to_string())?;
                let notify = req.method == "log" || req.method.starts_with("progress.");
                let future = dispatch(id, &waiting, req, &transport, &output_buffer, &shared);
                if notify {
                    handle.block_on(future)?;
                } else {
                    pending.push(async move { (id, future.await) });
                }
            }
            if done {
                return Ok(());
            }
            let Some((id, response)) = handle.block_on(pending.next()) else {
                return Err("Unresolved JavaScript promise".into());
            };
            deadline.set(Instant::now() + budget);
            reply
                .call::<_, ()>((id, response?.to_string()))
                .map_err(error)?;
        }
    })
}

async fn dispatch(
    id: u32,
    waiting: &RefCell<BTreeMap<u32, String>>,
    req: Request,
    transport: &Arc<dyn TerminalTransport>,
    output: &Arc<ScriptOutputBuffer>,
    shared: &Arc<ScriptRunShared>,
) -> Result<Value, String> {
    shared
        .wait_if_paused()
        .await
        .map_err(|_| STOP_REASON.to_owned())?;
    let is_wait = req.method.starts_with("terminal.waitFor");
    if !req.method.starts_with("progress.")
        && shared.activity.lock().begin(&req.method, &req.params)
    {
        if is_wait {
            if let Some(pattern) = shared.activity.lock().waiting_for.clone() {
                waiting.borrow_mut().insert(id, pattern);
            }
        }
        shared.publish();
    }
    let result = handle_script_rpc(&req.method, &req.params, transport, output, shared).await;
    if is_wait {
        waiting.borrow_mut().remove(&id);
        shared.activity.lock().waiting_for = waiting.borrow().values().next_back().cloned();
        shared.publish();
    }
    let mut response = match result {
        Ok(val) => json!({"ok":true, "result":val}),
        Err(TransportError::Cancelled) => {
            shared.cancel.cancel();
            return Err(STOP_REASON.into());
        }
        Err(e) => json!({"ok":false, "error":e.to_string()}),
    };
    let connected = !output.is_closed();
    let mut snapshot = json!({ "connected": connected });
    if connected
        && !matches!(req.method.as_str(), "screen.getText" | "log" | "notify")
        && !req.method.starts_with("progress.")
    {
        if let Some(screen) = shared
            .hooks
            .get_screen_snapshot
            .as_ref()
            .and_then(|read| read(&shared.session_id))
        {
            snapshot["screen"] = json!({
                "rows": screen.rows,
                "cols": screen.cols,
                "currentRow": screen.current_row,
            });
        }
    }
    response["snapshot"] = snapshot;
    Ok(response)
}
