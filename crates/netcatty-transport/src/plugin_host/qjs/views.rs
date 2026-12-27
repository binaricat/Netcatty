use super::super::audit_log::PluginLogWriter;
use super::*;
use rquickjs::function::{Rest, This};

use super::super::store::HOST_DRAWN_BROWSER_FEATURES;

// Keep applying and validating updates while hidden. Only the latest
// snapshot is needed on return, even when the plugin keeps running alarms.
enum Delivery {
    Visible,
    Hidden,
    HiddenDirty,
}

struct View {
    id: String,
    event: u64,
    tree: Arc<SemanticView>,
    delivery: Delivery,
    notify_visibility: bool,
}

pub(super) struct State<'js> {
    channels: Rc<RefCell<HashMap<String, Updates>>>,
    views: RefCell<HashMap<String, View>>,
    listeners: RefCell<std::collections::BTreeMap<u64, (String, Function<'js>)>>,
    next_listener: Cell<u64>,
    subscriptions: RefCell<Vec<Object<'js>>>,
}

impl<'js> State<'js> {
    pub fn new(channels: Rc<RefCell<HashMap<String, Updates>>>) -> Self {
        Self {
            channels,
            views: RefCell::default(),
            listeners: RefCell::default(),
            next_listener: Cell::new(1),
            subscriptions: RefCell::default(),
        }
    }
    pub fn dispose(&self) {
        for obj in self.subscriptions.take().into_iter().rev() {
            if let Ok(f) = obj.get::<_, Function>("dispose") {
                let _: Result<()> = f.call((This(obj),));
            }
        }
        self.listeners.borrow_mut().clear();
    }

    pub(super) fn setting_changed(&self, cx: &Ctx<'js>, event: &Json) {
        let callbacks: Vec<_> = self.listeners.borrow().values()
            .filter(|(name, _)| name == "~settings")
            .map(|(_, f)| f.clone())
            .collect();
        for callback in callbacks {
            // Listeners can unsubscribe or throw after the write has committed.
            if let Ok(value) = cx.json_parse(event.to_string()) {
                if let Err(Error::Exception) = callback.call::<_, ()>((value,)) {
                    let _ = cx.catch();
                }
            }
        }
    }

    pub(super) fn terminal_event(&self, cx: &Ctx<'js>, event: &Json) {
        let callbacks: Vec<_> = self
            .listeners
            .borrow()
            .values()
            .filter(|(name, _)| name == "~terminals")
            .map(|(_, f)| f.clone())
            .collect();
        for callback in callbacks {
            if let Ok(value) = cx.json_parse(event.to_string()) {
                if let Err(Error::Exception) = callback.call::<_, ()>((value,)) {
                    let _ = cx.catch();
                }
            }
        }
    }

    fn listen(
        self: &Rc<Self>,
        ctx: Ctx<'js>,
        name: String,
        f: Function<'js>,
    ) -> Result<Object<'js>> {
        if self.listeners.borrow().len() >= 256 {
            return Err(Exception::throw_range(&ctx, "listener limit"));
        }
        let index = self.next_listener.get();
        self.next_listener.set(index + 1);
        self.listeners.borrow_mut().insert(index, (name, f));
        let obj = Object::new(ctx.clone())?;
        let weak = Rc::downgrade(self);
        // Do not capture JS values in native functions: a callback may itself
        // retain its disposer. Only keep an opaque registration number.

        obj.set(
            "dispose",
            Function::new(ctx, move || {
                if let Some(state) = weak.upgrade() {
                    state.listeners.borrow_mut().remove(&index);
                }
            })?,
        )?;
        Ok(obj)
    }

    pub fn install(
        self: &Rc<Self>,
        ctx: &Ctx<'js>,
        manifest: &Json,
        logger: Option<Arc<PluginLogWriter>>,
    ) -> Result<Object<'js>> {
        let api = Object::new(ctx.clone())?;
        let plugin_id = manifest["id"].as_str().unwrap_or_default().to_owned();
        api.set("pluginId", plugin_id.as_str())?;
        api.set("apiVersion", "0.2.0")?;
        api.set("netcattyVersion", env!("CARGO_PKG_VERSION"))?;

        let mut negotiated: Vec<String> = Vec::new();
        for list_key in ["required", "optional"] {
            if let Some(arr) = manifest["features"][list_key].as_array() {
                for item in arr {
                    if let Some(feat) = item.as_str() {
                        if HOST_DRAWN_BROWSER_FEATURES.contains(&feat)
                            && !negotiated.iter().any(|f| f == feat)
                        {
                            negotiated.push(feat.to_owned());
                        }
                    }
                }
            }
        }
        let features_json = serde_json::to_string(&negotiated).unwrap_or_else(|_| "[]".into());
        let build_set: Function = ctx.eval("(arr) => new Set(arr)")?;
        let enabled_features: Value = build_set.call((ctx.json_parse(features_json)?,))?;
        api.set("enabledFeatures", enabled_features)?;

        let subscriptions = Object::new(ctx.clone())?;
        let weak = Rc::downgrade(self);
        subscriptions.set(
            "add",
            Function::new(ctx.clone(), move |cx: Ctx<'js>, obj: Object<'js>| {
                let state = weak.upgrade().ok_or(Error::Unknown)?;
                if state.subscriptions.borrow().len() >= 512 {
                    return Err(Exception::throw_range(&cx, "subscription limit"));
                }
                state.subscriptions.borrow_mut().push(obj.clone());
                Ok(obj)
            })?,
        )?;
        api.set("subscriptions", subscriptions)?;
        // Consumed and removed by the stream facade before plugin code runs.
        let weak = Rc::downgrade(self);
        api.set(
            "__releaseByteSubscription",
            Function::new(ctx.clone(), move |obj: Object<'js>| {
                if let Some(state) = weak.upgrade() {
                    let mut entries = state.subscriptions.borrow_mut();
                    if let Some(index) = entries.iter().position(|entry| entry == &obj) {
                        entries.remove(index);
                    }
                }
            })?,
        )?;

        let prefix = format!("{}.", manifest["id"].as_str().unwrap_or_default());
        let permitted = |name: &str| {
            manifest["permissions"]["required"]
                .as_array()
                .is_some_and(|a| a.iter().any(|p| p == name))
        };
        let settings = Object::new(ctx.clone())?;
        let weak = Rc::downgrade(self);
        settings.set(
            "onDidChange",
            Function::new(ctx.clone(), move |cx: Ctx<'js>, f: Function<'js>| {
                weak.upgrade()
                    .ok_or(Error::Unknown)?
                    .listen(cx, "~settings".into(), f)
            })?,
        )?;
        api.set("settings", settings)?;
        let terminals = Object::new(ctx.clone())?;
        let weak = Rc::downgrade(self);
        terminals.set(
            "onDidChange",
            Function::new(ctx.clone(), move |cx: Ctx<'js>, f: Function<'js>| {
                weak.upgrade()
                    .ok_or(Error::Unknown)?
                    .listen(cx, "~terminals".into(), f)
            })?,
        )?;
        api.set("terminals", terminals)?;
        // A command-only browser package need not have view permissions.
        // Keep subscriptions unavailable until the package declares views.
        let allow_views = permitted("views");
        let views = Object::new(ctx.clone())?;
        let ids: Vec<String> = manifest["contributes"]["views"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                v["id"]
                    .as_str()
                    .filter(|id| allow_views && id.starts_with(&prefix))
                    .map(str::to_owned)
            })
            .collect();
        let weak = Rc::downgrade(self);
        views.set(
            "onDidReceiveMessage",
            Function::new(
                ctx.clone(),
                move |cx: Ctx<'js>, name: String, f: Function<'js>| {
                    if !ids.contains(&name) {
                        return Err(Exception::throw_type(&cx, "undeclared view"));
                    }
                    weak.upgrade().ok_or(Error::Unknown)?.listen(cx, name, f)
                },
            )?,
        )?;
        let weak = Rc::downgrade(self);
        views.set(
            "postMessage",
            Function::new(
                ctx.clone(),
                move |cx: Ctx<'js>, name: String, body: Value<'js>| {
                    let state = weak.upgrade().ok_or(Error::Unknown)?;
                    let message = cx
                        .json_stringify(body)?
                        .ok_or(Error::Unknown)?
                        .to_string()?;
                    timing::nested(timing::Activity::Host, || state.post(&cx, &name, &message))
                },
            )?,
        )?;
        api.set("views", views)?;
        let console = Object::new(ctx.clone())?;
        for level in ["debug", "info", "log", "warn", "error"] {
            let log_writer = logger.clone();
            let pid = plugin_id.clone();
            console.set(
                level,
                Function::new(ctx.clone(), move |cx: Ctx<'js>, args: Rest<Value<'js>>| {
                    tracing::debug!(
                        level,
                        count = args.0.len(),
                        "plugin log (arguments redacted)"
                    );
                    if let Some(writer) = &log_writer {
                        if writer.is_enabled() {
                            let mut parts = Vec::new();
                            for val in args.0.iter().take(6) {
                                if let Some(s) = val.as_string().and_then(|s| s.to_string().ok()) {
                                    parts.push(s);
                                } else if let Ok(Some(s)) = cx.json_stringify(val.clone()) {
                                    if let Ok(text) = s.to_string() {
                                        parts.push(text);
                                    }
                                }
                            }
                            let msg = parts.join(" ");
                            writer.write_plugin_message(&pid, level, &msg);
                        }
                    }
                })?,
            )?;
        }
        api.set("logger", console.clone())?;
        ctx.globals().set("console", console)?;
        let perf = Object::new(ctx.clone())?;
        let start = Instant::now();
        perf.set(
            "now",
            Function::new(ctx.clone(), move || start.elapsed().as_secs_f64() * 1000.)?,
        )?;
        ctx.globals().set("performance", perf)?;
        Ok(api)
    }

    pub fn environment(
        self: &Rc<Self>,
        ctx: &Ctx<'js>,
        api: &Object<'js>,
        value: &Json,
    ) -> Result<()> {
        let env: Object = ctx.json_parse(value.to_string())?.get()?;
        let weak = Rc::downgrade(self);
        env.set(
            "onDidChange",
            Function::new(ctx.clone(), move |cx: Ctx<'js>, f: Function<'js>| {
                weak.upgrade()
                    .ok_or(Error::Unknown)?
                    .listen(cx, "~environment".into(), f)
            })?,
        )?;
        api.set("environment", env)
    }

    pub fn change_environment(
        &self,
        ctx: &Ctx<'js>,
        api: &Object<'js>,
        value: &Json,
    ) -> Result<()> {
        let env: Object = api.get("environment")?;
        let payload: Object = ctx.json_parse(value.to_string())?.get()?;
        for k in [
            "locale",
            "theme",
            "reducedMotion",
            "highContrast",
            "themeTokens",
        ] {
            env.set(k, payload.get::<_, Value>(k)?)?;
        }
        let callbacks: Vec<_> = self
            .listeners
            .borrow()
            .values()
            .filter(|(name, _)| name == "~environment")
            .map(|(_, f)| f.clone())
            .collect();
        for callback in callbacks {
            callback.call::<_, ()>((payload.clone(),))?;
        }
        Ok(())
    }

    fn post(&self, ctx: &Ctx, name: &str, message: &str) -> Result<()> {
        #[derive(serde::Deserialize)]
        struct Header {
            #[serde(rename = "instanceId")]
            id: String,
        }
        if message.len() > MAX_FRAME {
            return Err(Exception::throw_range(ctx, "view update too big"));
        }
        let header: Header = serde_json::from_str(message)
            .map_err(|_| Exception::throw_type(ctx, "invalid message"))?;
        let mut views = self.views.borrow_mut();
        let view = views
            .get_mut(&header.id)
            .filter(|v| v.id == name)
            .ok_or(Error::Unknown)?;
        Arc::make_mut(&mut view.tree)
            .apply(message.as_bytes(), Instant::now(), view.event)
            .map_err(|_| Exception::throw_type(ctx, "invalid semantic tree"))?;
        if matches!(view.delivery, Delivery::Visible) {
            self.publish(&header.id, view);
        } else {
            view.delivery = Delivery::HiddenDirty;
        }
        Ok(())
    }

    fn publish(&self, id: &str, view: &View) {
        if let Some(tx) = self.channels.borrow().get(id) {
            let _ = tx.force_send(HostViewUpdate::Semantic(view.tree.clone()));
        }
    }

    pub fn process(&self, ctx: &Ctx<'js>, command: Command) -> Result<()> {
        let resuming = matches!(command, Command::Visibility(_, true));
        let (id, body, closing) = match command {
            Command::Open {
                id,
                view,
                params,
                updates,
                notify_visibility,
            } => {
                if self.views.borrow().contains_key(&id) || self.views.borrow().len() >= 32 {
                    let _ =
                        updates.force_send(HostViewUpdate::Failed("invalid view instance".into()));
                    return Ok(());
                }
                self.channels.borrow_mut().insert(id.clone(), updates);
                self.views.borrow_mut().insert(
                    id.clone(),
                    View {
                        id: view,
                        event: 0,
                        tree: Arc::new(SemanticView::new(id.clone())),
                        delivery: Delivery::Visible,
                        notify_visibility,
                    },
                );
                let mut body = json!({"kind":"host-ui.open","instanceId":id});
                if let Some(params) = params {
                    body["params"] = params;
                }
                (id, body, false)
            }
            Command::Activate(id, params) => {
                let mut body = json!({"kind":"host-ui.activate","instanceId":id});
                if let Some(params) = params {
                    body["params"] = params;
                }
                (id, body, false)
            }
            Command::Viewport(id, viewport) => {
                let (width, height) = {
                    let mut state = viewport.lock();
                    state.queued = false;
                    state.size
                };
                let body = json!({
                    "kind":"host-ui.viewport", "instanceId":id,
                    "width":width, "height":height
                });
                (id, body, false)
            }
            Command::Visibility(id, visible) => {
                let notify_visibility = {
                    let mut views = self.views.borrow_mut();
                    let Some(view) = views.get_mut(&id) else {
                        return Ok(());
                    };
                    if !visible {
                        if matches!(view.delivery, Delivery::Visible) {
                            view.delivery = Delivery::Hidden;
                        }
                    } else if !view.notify_visibility {
                        let previous = std::mem::replace(&mut view.delivery, Delivery::Visible);
                        if matches!(previous, Delivery::HiddenDirty) {
                            self.publish(&id, view);
                        }
                    }
                    view.notify_visibility
                };
                if !notify_visibility {
                    return Ok(());
                }
                let body = json!({"kind":"host-ui.visibility","instanceId":id,"visible":visible});
                (id, body, false)
            }
            Command::Event(id, event) => {
                if let Some(view) = self.views.borrow_mut().get_mut(&id) {
                    view.event = event["eventId"].as_u64().ok_or(Error::Unknown)?;
                }
                let body = json!({"kind":"host-ui.event","instanceId":id,"event":event});
                (id, body, false)
            }
            Command::Close(id) => {
                let body = json!({"kind":"host-ui.close","instanceId":id});
                (id, body, true)
            }
            Command::SettingChanged(_) | Command::TerminalEvent(_) | Command::Wake | Command::Challenge(_) | Command::Provider(_) | Command::Execute(_) | Command::Tool(_) | Command::Environment(_) | Command::Reply(..) | Command::Stop => return Ok(()),
        };
        let Some(name) = self.views.borrow().get(&id).map(|v| v.id.clone()) else {
            return Ok(());
        };
        let callbacks: Vec<_> = self
            .listeners
            .borrow()
            .values()
            .filter(|(k, _)| *k == name)
            .map(|(_, f)| f.clone())
            .collect();
        if callbacks.is_empty() {
            return Err(Exception::throw_type(ctx, "missing view handler"));
        }
        let value = ctx.json_parse(body.to_string())?;
        for f in callbacks {
            f.call::<_, ()>((value.clone(),))?;
        }
        // A synchronous show handler may change the UI. Include that change
        // in the first resumed frame instead of briefly replaying stale data.
        if resuming {
            if let Some(view) = self.views.borrow_mut().get_mut(&id) {
                let previous = std::mem::replace(&mut view.delivery, Delivery::Visible);
                if matches!(previous, Delivery::HiddenDirty) {
                    self.publish(&id, view);
                }
            }
        }
        if closing {
            self.channels.borrow_mut().remove(&id);
            self.views.borrow_mut().remove(&id);
        }
        Ok(())
    }
}
