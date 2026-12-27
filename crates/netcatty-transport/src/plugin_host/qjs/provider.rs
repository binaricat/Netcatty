//! Private host dispatch. The guest only gets registration and a capability
//! for the current operation. Keeping a JS stream cannot keep its file alive.
use super::*;
mod duplex;
use crate::plugin_host::sync_credentials::SyncCredentialUse;
use duplex::Duplex;
use tokio::sync::oneshot;
type Outcome<T> = std::result::Result<T, TransportError>;

pub(in crate::plugin_host) trait Streams: Send {
    fn read(&mut self) -> Outcome<Option<Vec<u8>>>;
    fn write(&mut self, bytes: &[u8]) -> Outcome<()>;
    fn end(&mut self) -> Outcome<()>;
}

#[derive(Clone)]
pub(in crate::plugin_host) struct Session {
    duplex: Arc<std::sync::OnceLock<Arc<Duplex>>>,
    schema: Option<Json>,
    began: Arc<AtomicBool>,
    worker: Arc<Worker>,
    id: String,
    kind: &'static str,
    permission: &'static str,
}

pub(super) struct Invocation {
    payload: Json,
    duplex: Option<std::sync::Weak<Duplex>>,
    authorized: bool,
    credential: Option<std::sync::Weak<SyncCredentialUse>>,
    began: Option<Arc<AtomicBool>>,
    permission: &'static str,
    result: oneshot::Sender<Outcome<Json>>,
    streams: Option<std::sync::Weak<Mutex<dyn Streams>>>,
    stop: CancellationToken,
    deadline: Instant,
}

impl Pool {
    pub(in crate::plugin_host) fn provider_session(
        &self,
        plugin: &str,
        root: PathBuf,
        manifest: Json,
        id: &str,
        kind: &'static str,
        permission: &'static str,
    ) -> Outcome<Session> {
        if manifest["id"] != plugin
            || !placement::owned(plugin, id)
            || !manifest["contributes"]["providers"]
                .as_array()
                .is_some_and(|rows| {
                    rows.iter()
                        .any(|row| row["id"] == id && row["kind"] == kind)
                })
        {
            return Err(invalid("Provider not declared by this package"));
        }
        Ok(Session {
            duplex: Default::default(),
            began: Default::default(),
            schema: manifest["contributes"]["providers"]
                .as_array()
                .and_then(|v| v.iter().find(|r| r["id"] == id))
                .and_then(|r| r.get("configurationSchema"))
                .cloned(),
            worker: self.contribution_worker(plugin, root, manifest)?,
            id: id.to_owned(),
            kind,
            permission,
        })
    }
}

struct Pending<'a>(&'a Worker, CancellationToken);
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.1.cancel();
        // A full queue already wakes the worker. It checks cancelled leases
        // before servicing the next item, even under continuous view traffic.
        let _ = self.0.tx.try_send(Command::Wake);
    }
}

impl Session {
    pub(in crate::plugin_host) async fn invoke(
        &self,
        operation: &str,
        payload: Json,
        streams: Option<Arc<Mutex<dyn Streams>>>,
        stop: &CancellationToken,
    ) -> Outcome<Json> {
        self.request(operation, payload, streams, stop, false, None)
            .await
    }

    pub(in crate::plugin_host) async fn connect_sync(
        &self,
        payload: Json,
        credential: &Arc<SyncCredentialUse>,
        stop: &CancellationToken,
    ) -> Outcome<Json> {
        if self.kind != "sync" {
            return Err(invalid("Wrong provider kind"));
        }
        self.request(
            "connect",
            payload,
            None,
            stop,
            false,
            Some(Arc::downgrade(credential)),
        )
        .await
    }

    pub(in crate::plugin_host) fn leases(&self) -> &crate::plugin_host::CredentialLeases {
        &self.worker.leases
    }
    pub(in crate::plugin_host) fn stopped(&self) -> CancellationToken {
        self.worker.stop.child_token()
    }

    pub(in crate::plugin_host) async fn challenge(
        &self,
        method: &'static str,
        args: Json,
        stop: &CancellationToken,
    ) -> Outcome<Json> {
        if self.kind != "authentication" {
            return Err(invalid("Wrong provider kind"));
        }
        let (result, rx) = oneshot::channel();
        let cancel = stop.child_token();
        let _guard = cancel.clone().drop_guard();
        self.worker
            .tx
            .try_send(Command::Challenge(rpc::Challenge {
                method,
                args,
                cancel,
                result,
            }))
            .map_err(|_| invalid("Plugin dialog unavailable"))?;
        tokio::select! {
            biased;
            _=stop.cancelled()=>Err(TransportError::Cancelled),
            _=self.worker.stop.cancelled()=>Err(TransportError::Cancelled),
            _=tokio::time::sleep(Duration::from_secs(300))=>Err(TransportError::Timeout("Authentication prompt".into())),
            outcome=rx=>outcome.ok().and_then(|r|r.ok()).flatten().ok_or(TransportError::Cancelled)
        }
    }

    pub(in crate::plugin_host) async fn invoke_control(
        &self,
        operation: &str,
        payload: Json,
        stop: &CancellationToken,
    ) -> Outcome<Json> {
        match (self.kind, operation) {
            ("connection", "resize" | "signal" | "reconnect" | "close" | "getStatus")
                if self.duplex.get().is_some() => {}
            ("authentication", "respond" | "cancel") if self.began.load(Ordering::Acquire) => {}
            _ => return Err(invalid("Invalid provider control")),
        }
        self.request(operation, payload, None, stop, true, None)
            .await
    }

    async fn request(
        &self,
        operation: &str,
        payload: Json,
        streams: Option<Arc<Mutex<dyn Streams>>>,
        stop: &CancellationToken,
        authorized: bool,
        credential: Option<std::sync::Weak<SyncCredentialUse>>,
    ) -> Outcome<Json> {
        if let Some(value) = payload.get("configuration") {
            let valid = if self.kind == "sync" {
                netcatty_domain::plugin_sync::valid_sync_configuration(value, self.schema.as_ref())
            } else {
                self.schema.as_ref().is_none_or(|schema| {
                    netcatty_domain::plugin_connection::configuration_matches_schema(schema, value)
                })
            };
            if !valid {
                return Err(invalid("Provider configuration does not match its schema"));
            }
        }
        let deadline = Duration::from_secs(30);
        let (result, rx) = oneshot::channel();
        let pending = Pending(&self.worker, stop.child_token());
        if pending.1.is_cancelled() || self.worker.stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        self.worker
            .tx
            .try_send(Command::Provider(Invocation {
                payload: json!({"providerId":self.id,"kind":self.kind,"operation":operation,
                "requestId":format!("provider-{}",uuid::Uuid::new_v4()),"payload":payload,
                "deadlineMs":deadline.as_millis()}),
                permission: self.permission,
                duplex: self
                    .duplex
                    .get()
                    .filter(|_| operation == "open")
                    .map(Arc::downgrade),
                authorized,
                credential,
                began: (self.kind == "authentication" && operation == "begin")
                    .then(|| self.began.clone()),
                result,
                streams: streams.as_ref().map(Arc::downgrade),
                stop: pending.1.clone(),
                deadline: Instant::now() + deadline,
            }))
            .map_err(|_| invalid("Provider queue unavailable"))?;
        let outcome = tokio::select! {
            biased;
            _ = stop.cancelled() => Err(TransportError::Cancelled),
            _ = self.worker.stop.cancelled() => Err(TransportError::Cancelled),
            _ = tokio::time::sleep(deadline) => Err(TransportError::Timeout("Plugin provider".into())),
            response = rx => response.unwrap_or_else(|_|Err(invalid("Provider unavailable"))),
        };
        drop(streams);
        outcome
    }
}

pub(super) fn install<'js>(
    cx: &Ctx<'js>,
    api: &Object<'js>,
    manifest: &Json,
) -> Result<Function<'js>> {
    let factory: Function = cx.eval(include_str!("provider.js"))?;
    let rows = manifest["contributes"]["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| json!([item["id"], item["kind"]]))
        .collect::<Vec<_>>();
    factory.call((api.clone(), cx.json_parse(json!(rows).to_string())?))
}

fn io<'js>(cx: &Ctx<'js>, call: &Invocation) -> Result<Object<'js>> {
    let io = Object::new(cx.clone())?;
    let Some(weak) = call.streams.clone() else {
        return Ok(io);
    };
    let stop = call.stop.clone();
    let access = move || {
        if stop.is_cancelled() {
            return Err(Error::Unknown);
        }
        weak.upgrade().ok_or(Error::Unknown)
    };
    let input = access.clone();
    io.set(
        "read",
        Function::new(cx.clone(), move |cx: Ctx<'js>| {
            let data = input()?
                .lock()
                .read()
                .map_err(|_| Exception::throw_type(&cx, "Input stream failed"))?;
            data.map(|bytes| rquickjs::TypedArray::<u8>::new(cx, bytes))
                .transpose()
        })?,
    )?;
    let output = access.clone();
    io.set(
        "write",
        Function::new(
            cx.clone(),
            move |cx: Ctx<'js>, data: rquickjs::TypedArray<'js, u8>| {
                // SAFETY: the synchronous sink never enters JS or keeps this slice.
                let bytes = unsafe { data.as_bytes() }.ok_or(Error::Unknown)?;
                output()?
                    .lock()
                    .write(bytes)
                    .map_err(|_| Exception::throw_type(&cx, "Invalid provider output"))
            },
        )?,
    )?;
    io.set(
        "end",
        Function::new(cx.clone(), move |cx: Ctx<'js>| {
            access()?
                .lock()
                .end()
                .map_err(|_| Exception::throw_type(&cx, "Output stream failed"))
        })?,
    )?;
    Ok(io)
}

pub(super) fn execute<'js>(
    cx: &Ctx<'js>,
    bridge: &Rc<rpc::Bridge<'js>>,
    dispatch: &Function<'js>,
    call: Invocation,
) {
    let run = || -> Result<()> {
        if call.stop.is_cancelled() {
            return Ok(());
        }
        let streams = match &call.duplex {
            Some(d) => duplex::handles(cx, bridge, d)?,
            None => io(cx, &call)?,
        };
        if let Some(credential) = call.credential {
            // The worker can service unrelated requests while the prompt is
            // pending. Make staged secrets readable only after its grant.
            let stop = call.stop.clone();
            streams.set(
                "authorized",
                Function::new(cx.clone(), move |cx: Ctx<'js>| {
                    if !stop.is_cancelled()
                        && credential.upgrade().is_some_and(|c| c.authorize().is_ok())
                    {
                        return Ok(());
                    }
                    Err(Exception::throw_type(&cx, "Sync credential unavailable"))
                })?,
            )?;
        }
        if let Some(began) = call.began {
            streams.set(
                "authorized",
                Function::new(cx.clone(), move || began.store(true, Ordering::Release))?,
            )?;
        }
        let resource = call.payload["providerId"].as_str().ok_or(Error::Unknown)?;
        let lease = bridge.begin_operation(
            cx,
            call.deadline.saturating_duration_since(Instant::now()),
            Some(call.stop.clone()),
        )?;
        let ticket = lease.get("ticket")?;
        // Only host-initiated follow-ups on the same pinned worker. A
        // permission change cancels the worker, including any open streams.
        let grant = if call.authorized {
            Value::new_undefined(cx.clone())
        } else {
            bridge
                .start_scoped(
                    cx,
                    "providers.invoke",
                    call.permission,
                    "",
                    json!([resource, call.payload["operation"]]).to_string(),
                    Some((resource, ticket)),
                )?
                .into_value()
        };
        let weak = Rc::downgrade(bridge);
        let sync = call.payload["kind"] == "sync";
        let tx = RefCell::new(Some(call.result));
        let done = Function::new(cx.clone(), move |cx: Ctx<'js>, ok: bool, data: String| {
            let Some(tx) = tx.borrow_mut().take() else {
                return Ok(());
            };
            let outcome = if ok && data.len() <= 128 * 1024 && !call.stop.is_cancelled() {
                serde_json::from_str(&data).map_err(|_| invalid("Invalid provider reply"))
            } else if sync && !ok && data == "conditionalWriteConflict" {
                Err(TransportError::CloudConflict(412))
            } else {
                Err(invalid("Provider request denied or failed"))
            };
            call.stop.cancel();
            weak.upgrade().ok_or(Error::Unknown)?.finish_command(
                &cx,
                ticket,
                outcome.is_ok(),
                false,
            )?;
            let _ = tx.send(outcome);
            Ok::<(), Error>(())
        })?;
        dispatch.call((
            grant,
            lease,
            cx.json_parse(call.payload.to_string())?,
            streams,
            done,
        ))
    };
    if run().is_err() {
        let _ = cx.catch();
    }
}
