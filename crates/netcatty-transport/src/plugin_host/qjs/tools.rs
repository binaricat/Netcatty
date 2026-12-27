//! A sidebar can call only its own live view. Never pin a JS worker from a chat.
use super::super::{
    ai_broker::{PluginAiBroker, PluginAiSidebarSnapshot},
    policy::Policy,
};
use super::*;
use netcatty_domain::plugin_permission_panel::Access;
use std::sync::Weak;
use tokio::sync::oneshot;

type Output = std::result::Result<Json, &'static str>;
const UNAVAILABLE: &str = "Plugin tool is no longer available";
const INVALID: &str = "Plugin tool failed or returned invalid data";

#[derive(Clone)]
pub struct SidebarTools {
    worker: Weak<Worker>,
    plugin: String,
    version: String,
    view: String,
    runtime: u64,
    policy: Arc<Policy>,
    broker: Arc<PluginAiBroker>,
    closed: CancellationToken,
}

impl SidebarTools {
    pub(super) fn new(
        pool: &Pool,
        worker: &Arc<Worker>,
        plugin: &str,
        version: String,
        view: &str,
    ) -> Self {
        Self {
            worker: Arc::downgrade(worker),
            plugin: plugin.into(),
            version,
            view: view.into(),
            runtime: worker.runtime_id,
            policy: pool.policy.clone(),
            broker: pool.ai_broker.clone(),
            closed: worker.stop.child_token(),
        }
    }
    pub(super) fn close(&self) {
        self.closed.cancel();
    }
    pub fn runtime_id(&self) -> u64 {
        self.runtime
    }
    pub fn plugin_id(&self) -> &str {
        &self.plugin
    }
    pub fn view_id(&self) -> &str {
        &self.view
    }
    pub fn cancellation(&self) -> CancellationToken {
        self.closed.child_token()
    }
    pub fn snapshot(&self) -> Option<PluginAiSidebarSnapshot> {
        if self.closed.is_cancelled()
            || self.worker.upgrade()?.stopped.load(Ordering::Acquire)
            || ["views", "ai.invoke"]
                .iter()
                .any(|p| self.policy.access(&self.plugin, &self.version, p) == Access::Deny)
        {
            return None;
        }
        Some(
            self.broker
                .scoped_sidebar(&self.plugin, self.runtime, &self.view),
        )
    }
    fn registration(&self, name: &str) -> Option<uuid::Uuid> {
        self.snapshot()?
            .tools
            .iter()
            .find(|t| t.name == name)
            .map(|t| t.registration)
    }

    pub async fn call(&self, name: String, args: Json) -> Output {
        let registration = self.registration(&name).ok_or(UNAVAILABLE)?;
        self.call_registered(name, registration, args).await
    }

    pub async fn call_registered(
        &self,
        name: String,
        registration: uuid::Uuid,
        args: Json,
    ) -> Output {
        if self.registration(&name) != Some(registration) {
            return Err(UNAVAILABLE);
        }
        if !args.is_object() || args.to_string().len() > 64 * 1024 {
            return Err("Invalid tool arguments");
        }
        let (tx, rx) = oneshot::channel();
        self.worker
            .upgrade()
            .ok_or(UNAVAILABLE)?
            .tx
            .try_send(Command::Tool(Invocation {
                scope: self.clone(),
                registration,
                name: name.clone(),
                args,
                tx,
            }))
            .map_err(|_| UNAVAILABLE)?;
        let result = tokio::select! {
            _ = self.closed.cancelled() => return Err(UNAVAILABLE),
            r = tokio::time::timeout(Duration::from_secs(45),rx) =>
                r.map_err(|_|"Plugin tool timed out")?.map_err(|_|UNAVAILABLE)?,
        };
        if self.registration(&name) != Some(registration) {
            return Err(UNAVAILABLE);
        }
        result
    }
}

pub(super) struct Invocation {
    scope: SidebarTools,
    registration: uuid::Uuid,
    name: String,
    args: Json,
    tx: oneshot::Sender<Output>,
}

pub(super) fn execute<'js>(cx: &Ctx<'js>, invoke: &Function<'js>, call: Invocation) {
    let Invocation {
        scope,
        registration,
        name,
        args,
        tx,
    } = call;
    if tx.is_closed() || scope.registration(&name) != Some(registration) {
        let _ = tx.send(Err(UNAVAILABLE));
        return;
    }
    // Do not block the event loop: network replies and timers must continue
    // running while the plugin awaits the query. No retained JS promise map.
    let result = (|| -> Result<()> {
        let reply = RefCell::new(Some(tx));
        let done = Function::new(cx.clone(), move |ok: bool, text: String| {
            if let Some(tx) = reply.take() {
                if tx.is_closed() {
                    return;
                }
                let result = if ok && text.len() <= 512 * 1024 {
                    serde_json::from_str::<Json>(&text).map_err(|_| INVALID)
                } else {
                    Err(INVALID)
                };
                let _ = tx.send(result);
            }
        })?;
        let args = cx.json_parse(args.to_string())?;
        let meta = cx.json_parse(json!({"viewId":scope.view}).to_string())?;
        invoke.call((name, args, meta, done))
    })();
    if result.is_err() {
        let _ = cx.catch();
    }
}
