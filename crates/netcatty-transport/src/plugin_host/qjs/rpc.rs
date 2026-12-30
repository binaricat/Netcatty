//! One bounded bridge per application. Only the worker creates request identity,
//! chooses permissions and resolves promises. The plugin supplies arguments.
mod credentials;
mod methods;
use super::super::{HostBindings, PluginFiles};
use super::super::ai_broker::PluginAiBroker;
use super::super::audit_log::PluginLogWriter;
use super::super::byte_streams::ByteStreamBroker;
use super::super::policy::Policy;
use super::*;
use netcatty_domain::plugin_permission_panel::Access;
use rquickjs::{Array, Promise, TypedArray, function::Rest};

pub(super) const DENIED: &str = "Permission denied";
pub(super) const UNAVAILABLE: &str = "Host unavailable";
pub(super) const OVERLOAD: &str = "Too many pending requests";
const NETWORK_RPC_LIMIT: usize = 34 << 20;

pub(super) type Outcome = std::result::Result<Option<Json>, &'static str>;

pub(super) enum ReplyValue {
    Json(Option<Json>),
    Bytes(Option<Vec<u8>>),
}

pub(super) type RpcReply = std::result::Result<ReplyValue, &'static str>;

pub(super) struct Challenge {
    pub method: &'static str,
    pub args:Json,
    pub cancel:CancellationToken,
    pub result:tokio::sync::oneshot::Sender<Outcome>,
}

pub struct PluginRequest {
    pub leases:super::super::CredentialLeases,
    prompt_sink:tokio::sync::mpsc::WeakSender<PluginRequest>,
    credential_reply:Option<tokio::sync::oneshot::Sender<super::super::leases::Secret>>,
    host_reply:Option<tokio::sync::oneshot::Sender<Outcome>>,
    pub plugin_id: String,
    pub plugin_name: String,
    pub runtime_id: u64,
    pub version: String,
    pub permission: &'static str,
    pub resource: String,
    pub allow_session_scope: bool,
    pub ask: bool,
    pub method: &'static str,
    pub args: Json,
    pub payload_bytes: Option<Vec<u8>>,
    pub bindings: Arc<HostBindings>,
    pub files: std::sync::Weak<PluginFiles>,
    pub cancellation: CancellationToken,
    response: Option<(u64, SyncSender<Command>, CancellationToken)>,
}

impl PluginRequest {
    pub(in crate::plugin_host) fn belongs_to(
        &self,
        sink: &tokio::sync::mpsc::Sender<PluginRequest>,
    ) -> bool {
        self.prompt_sink.upgrade().is_some_and(|owner| owner.same_channel(sink))
    }

    fn send_raw(&mut self, value: RpcReply) {
        if let Some(host)=self.host_reply.take() {
            let _=host.send(match value {
                Ok(ReplyValue::Json(value))=>Ok(value),
                Err(e)=>Err(e),
                _=>Err(UNAVAILABLE),
            });
            return;
        }
        if let Some((id, tx, stop)) = self.response.take() {
            if !self.cancellation.is_cancelled() && tx.try_send(Command::Reply(id, value)).is_err()
            {
                stop.cancel();
            }
        }
    }
    pub fn respond(mut self, value: Outcome) {
        self.send_raw(value.map(ReplyValue::Json));
    }
    pub fn respond_bytes(mut self, value: std::result::Result<Option<Vec<u8>>, &'static str>) {
        self.send_raw(value.map(ReplyValue::Bytes));
    }
    pub fn deny(mut self) {
        self.send_raw(Err(DENIED));
    }
}

impl Drop for PluginRequest {
    fn drop(&mut self) {
        self.send_raw(Err(UNAVAILABLE));
    }
}

pub(super) struct Link {
    pub leases:super::super::CredentialLeases,
    pub(super) keys: Arc<super::context::Keys>,
    pub(super) editors: Arc<settings::Editors>,
    pub plugin: String,
    pub plugin_name: String,
    pub runtime_id: u64,
    pub directory: PathBuf,
    pub sync_pending: Arc<super::super::sync_credentials::SyncPending>,
    pub device: Option<Arc<netcatty_domain::storage::Device>>,
    pub plugins_root: PathBuf,
    pub sink: Option<tokio::sync::mpsc::Sender<PluginRequest>>,
    pub reply: SyncSender<Command>,
    pub policy: Arc<Policy>,
    pub logger: Option<Arc<PluginLogWriter>>,
    pub byte_streams: Arc<ByteStreamBroker>,
    pub ai_broker: Arc<PluginAiBroker>,
    pub tokio: Option<tokio::runtime::Handle>,
    pub stop: CancellationToken,
}

pub(super) struct Pending<'js> {
    pub(super) resolve: Function<'js>,
    pub(super) reject: Function<'js>,
    // File chunks have a separate four-slot budget. They must not make a
    // concurrent small settings, storage or UI request exceed its frame limit.
    pub(super) frame_bytes: Option<usize>,
    pub(super) max_reply: usize,
    pub(super) local: Option<(&'static str, Json)>,
}

pub(super) struct Bridge<'js> {
    pub(super) link: Link,
    bindings: Arc<HostBindings>,
    pub(super) files: Arc<PluginFiles>,
    version: String,
    views: HashMap<String, (Option<Placement>, Json)>,
    features: Vec<String>,
    revoke_binding_permission: &'static str,
    settings: HashMap<String, Json>,
    view_state: std::rc::Weak<views::State<'js>>,
    counter: Cell<u64>,
    pub(super) commands: command::Active<'js>,
    pub(super) pending: RefCell<HashMap<u64, Pending<'js>>>,
    cancel_disposers: RefCell<HashMap<u64, Object<'js>>>,
}

impl<'js> Bridge<'js> {
    pub fn new(link: Link, manifest: &Json, generation: &str, view_state: std::rc::Weak<views::State<'js>>) -> Rc<Self> {
        let prefix = format!("{}.", link.plugin);
        let mut features: Vec<String> = manifest["features"]["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        for opt in manifest["features"]["optional"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
        {
            if !features.contains(&opt) {
                features.push(opt);
            }
        }
        let declared = netcatty_domain::plugin_permission_panel::declared_permissions(
            &manifest["permissions"],
        );
        let revoke_binding_permission = ["vault.hostExec", "network.hostStream"]
            .into_iter()
            .find(|name| declared.contains_key(*name))
            .unwrap_or("vault.metadata");
        let bindings = Arc::new(HostBindings::load(&link.directory, generation, link.stop.clone()));
        let files = Arc::new(PluginFiles::new(&link.directory, &link.plugin, generation, link.stop.clone()));
        if let Some(runtime) = link.tokio.as_ref() {
            if declared.keys().any(|key| key.starts_with("vault.") || key == "network.hostStream" || key.starts_with("sftp.")) {
                bindings.observe_revocations(runtime);
            }
            if declared.contains_key("ui.interact") {
                files.observe_revocations(runtime);
            }
        }
        Rc::new(Self {
            files,
            bindings,
            version: manifest["version"].as_str().unwrap_or_default().into(),
            views: manifest["contributes"]["views"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let id = v["id"].as_str().filter(|id| placement::owned(&link.plugin, id))?;
                    let location = v["location"].as_str().and_then(Placement::resolve);
                    Some((id.to_owned(), (location, v["when"].clone())))
                })
                .collect(),
            link,
            view_state,
            settings: manifest["contributes"]["settings"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let id = v["id"].as_str()?;
                    id.starts_with(&prefix).then(|| (id.to_owned(), v.clone()))
                })
                .collect(),
            features,
            revoke_binding_permission,
            counter: Cell::default(),
            commands: command::Active::default(),
            pending: RefCell::default(),
            cancel_disposers: RefCell::default(),
        })
    }

    pub fn install(self: &Rc<Self>, ctx: &Ctx<'js>, api: &Object<'js>) -> Result<()> {
        for &(method, permission, feature) in methods::RPC_METHODS {
            let permission = if method == "vault.revokeHostBinding" {
                self.revoke_binding_permission
            } else {
                permission
            };
            let mut segments = method.split('.').peekable();
            let mut target = api.clone();
            let mut leaf = "";
            while let Some(seg) = segments.next() {
                if segments.peek().is_none() {
                    leaf = seg;
                } else if target.contains_key(seg)? {
                    target = target.get::<_, Object>(seg)?;
                } else {
                    let obj = Object::new(ctx.clone())?;
                    target.set(seg, obj.clone())?;
                    target = obj;
                }
            }
            let accepts_cancel = method.starts_with("vault.sftp.")
                || matches!(method, "vault.execHostCommand" | "vault.probeHost");
            let bridge = Rc::downgrade(self);
            target.set(
                leaf,
                Function::new(ctx.clone(), move |cx: Ctx<'js>, args: Rest<Value<'js>>| {
                    let bridge = bridge.upgrade().ok_or(Error::Unknown)?;
                    let array = Array::new(cx.clone())?;
                    if args.0.len() > 4 {
                        return Err(Exception::throw_range(&cx, "invalid arguments"));
                    }
                    let cancel_token = if accepts_cancel {
                        args.0.get(1).and_then(|v| v.as_object().cloned())
                    } else {
                        None
                    };
                    let limit_args = if accepts_cancel {
                        args.0.len().min(1)
                    } else {
                        args.0.len()
                    };
                    for (i, v) in args.0.into_iter().take(limit_args).enumerate() {
                        array.set(i, v)?;
                    }
                    let body = cx
                        .json_stringify(array)?
                        .ok_or(Error::Unknown)?
                        .to_string()?;
                    bridge.start_with_cancel(&cx, method, permission, feature, body, None, cancel_token)
                })?,
            )?;
        }
        streams::install(self, ctx, api)?;
        Ok(())
    }

    fn local(&self, ctx: &Ctx<'js>, method: &str, args: &Json) -> Outcome {
        if matches!(method, "views.activate" | "commands.execute" | "providers.invoke") {
            return Ok(None);
        }
        if method.starts_with("settings.") {
            return settings::invoke(&self.link, &self.settings, method, args, |event| {
                self.link.editors.changed(&self.link.plugin, None);
                if let Some(state) = self.view_state.upgrade() {
                    state.setting_changed(ctx, &event);
                }
            });
        }
        if method=="credentials.createLease" {
            return self.issue_secret(args).map(Some);
        }
        if method.starts_with("secrets.") {
            return secrets::invoke_pending(
                Some(&self.link.sync_pending),
                &self.link.directory,
                &self.link.plugin,
                self.link.device.as_deref(),
                method,
                args,
                &self.link.stop,
            );
        }
        if method.starts_with("filesystem.") {
            return self.invoke_filesystem(method, args);
        }
        storage::invoke(&self.link.directory, method, args, &self.link.stop)
    }

    fn invoke_filesystem(&self, method: &str, args: &Json) -> Outcome {
        use super::super::file_handles::filesystem_broker::{
            normalize_absolute_path, FilesystemAuthContext, FilesystemResourceKind,
            PluginFilesystemBroker,
        };
        let params = args.get(0).ok_or("Invalid filesystem request")?;
        let raw_path = params
            .get("path")
            .and_then(Json::as_str)
            .ok_or("Invalid filesystem path")?;
        let normalized =
            normalize_absolute_path(raw_path).map_err(|_| "Invalid filesystem path")?;
        let (permission, resource_kind) = match method {
            "filesystem.writeFile" => ("filesystem.write", FilesystemResourceKind::Exact),
            "filesystem.readDirectory" => ("filesystem.read", FilesystemResourceKind::Directory),
            _ => ("filesystem.read", FilesystemResourceKind::Exact),
        };
        let broker =
            PluginFilesystemBroker::for_plugins_root(&self.link.plugins_root).with_os_directory_adapter();
        let ctx = FilesystemAuthContext::new(
            permission,
            resource_kind,
            normalized,
            None,
            self.link.stop.clone(),
        );
        broker
            .dispatch_rpc(method, params, &ctx)
            .map(|value| (!value.is_null()).then_some(value))
            .map_err(|err| match err {
                TransportError::PermissionDenied(_) => DENIED,
                TransportError::Cancelled => "Cancelled",
                TransportError::Unsupported(_) => "Unsupported filesystem operation",
                _ => "Filesystem operation failed",
            })
    }

    pub(super) fn authorize_view(&self, cx: &Ctx<'js>, view: &str) -> Result<Promise<'js>> {
        self.start(cx, "views.activate", "views", "", json!([view]).to_string())
    }

    // Host-only continuation of an authorized authentication. In particular,
    // password responses never enter the worker's JS promise table.
    pub(super) fn challenge(&self,p:Challenge){
        let Some(sink)=self.link.sink.as_ref() else{return};
        if p.cancel.is_cancelled() || self.link.stop.is_cancelled(){return}
        let _=sink.try_send(PluginRequest{
            leases:self.link.leases.clone(),prompt_sink:sink.downgrade(),credential_reply:None,
            bindings:self.bindings.clone(),files:Arc::downgrade(&self.files),
            plugin_id:self.link.plugin.clone(),plugin_name:self.link.plugin_name.clone(),
            runtime_id:self.link.runtime_id,version:self.version.clone(),
            permission:"provider.authentication",resource:"*".into(),allow_session_scope:false,ask:false,method:p.method,args:p.args,
            payload_bytes:None,cancellation:p.cancel,response:None,host_reply:Some(p.result)
        });
    }

    pub(super) fn next_id(&self) -> u64 {
        let id = self.counter.get();
        self.counter.set(id + 1);
        id
    }

    pub(super) fn audit_decision(&self, permission: &str, method: &str, allowed: bool) {
        if method == "views.activate" || method.starts_with("storage.") {
            return;
        }
        self.link.policy.record_rpc_decision(
            &self.link.plugins_root,
            self.link.logger.as_deref(),
            &self.link.plugin,
            permission,
            method,
            allowed,
        );
    }

    fn max_frame_for(method: &str) -> usize {
        if method == "network.request" {
            NETWORK_RPC_LIMIT
        } else if method == "vault.sftp.writeFile" {
            HOST_SFTP_RPC_LIMIT
        } else if matches!(method, "clipboard.readText" | "clipboard.writeText") {
            // The dialog checks the decoded 4 MiB UTF-8 limit separately.
            (4 << 20) + (64 << 10)
        } else {
            MAX_FRAME
        }
    }

    fn valid_view_request(&self, method: &str, args: &Json) -> bool {
        let Some((place, when)) = args[0]
            .as_str()
            .or_else(|| args[0]["viewId"].as_str())
            .and_then(|id| self.views.get(id))
        else {
            return false;
        };
        match method {
            "views.open" => {
                place.is_some_and(|p| {
                    self.features.iter().any(|f| {
                        f == p.feature()
                            || (p.feature() == "views.host-drawn" && f == "views.host-drawn.v2")
                    }) && p.visible(&mut self.link.keys.evaluator(), when)
                })
                    && args[0].as_object().is_some_and(|o| {
                        o.keys().all(|key| matches!(key.as_str(), "viewId" | "params"))
                            && o.get("params").is_none_or(|v| v.to_string().len() <= placement::MAX_PARAMS_BYTES)
                    })
            }
            "views.setBadge" => place.is_some_and(Placement::accepts_badge),
            _ => true,
        }
    }

    pub(super) fn start(
        &self,
        cx: &Ctx<'js>,
        method: &'static str,
        permission: &'static str,
        feature: &str,
        body: String,
    ) -> Result<Promise<'js>> {
        self.start_scoped(cx, method, permission, feature, body, None)
    }

    pub(super) fn start_scoped(
        &self,
        cx: &Ctx<'js>,
        method: &'static str,
        permission: &'static str,
        feature: &str,
        body: String,
        scope: Option<(&str, u64)>,
    ) -> Result<Promise<'js>> {
        self.start_with_cancel(cx, method, permission, feature, body, scope, None)
    }

    fn start_with_cancel(
        &self,
        cx: &Ctx<'js>,
        method: &'static str,
        permission: &'static str,
        feature: &str,
        body: String,
        scope: Option<(&str, u64)>,
        cancel_token: Option<Object<'js>>,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        let limit = Self::max_frame_for(method);
        let max_reply = if method == "snippets.list" {
            SNIPPETS_REPLY_LIMIT
        } else if super::host_sftp::uses_large_reply(method) {
            HOST_SFTP_RPC_LIMIT
        } else {
            limit
        };
        let pending = Pending {
            resolve,
            reject,
            frame_bytes: Some(body.len()),
            max_reply,
            local: None,
        };
        if cancel_token
            .as_ref()
            .and_then(|t| t.get::<_, bool>("isCancellationRequested").ok())
            == Some(true)
        {
            pending.reject.call::<_, ()>(("Cancelled",))?;
            return Ok(promise);
        }
        let link = &self.link;
        let used = self
            .pending
            .borrow()
            .values()
            .filter_map(|v| v.frame_bytes)
            .sum::<usize>();
        if body.len() > limit
            || used + body.len() > 2 * limit
            || self.pending.borrow().len() >= 64
            // Bound queued large replies independently of their tiny request payloads.
            || (max_reply > MAX_FRAME
                && self.pending.borrow().values()
                    .filter(|item| item.max_reply > MAX_FRAME).count() >= 4)
        {
            pending.reject.call::<_, ()>((OVERLOAD,))?;
            return Ok(promise);
        }
        let mut args: Json = serde_json::from_str(&body)
            .map_err(|_| Exception::throw_type(cx, "Invalid request"))?;
        if feature == "vault.snippets" && !snippets::validate(method, &mut args) {
            pending.reject.call::<_, ()>(("Invalid snippet request",))?;
            return Ok(promise);
        }
        if super::terminals::handles(method) && !super::terminals::validate(method, &mut args) {
            pending.reject.call::<_, ()>(("Invalid terminal or workspace request",))?;
            return Ok(promise);
        }
        if super::selected_context::handles(method)
            && !super::selected_context::validate_params(method, &mut args)
        {
            pending.reject.call::<_, ()>(("Invalid selected context request",))?;
            return Ok(promise);
        }
        if super::host_sftp::handles(method) && !super::host_sftp::validate(method, &mut args) {
            pending.reject.call::<_, ()>(("Invalid host SFTP or vault request",))?;
            return Ok(promise);
        }
        if super::port_forward::handles(method) && !super::port_forward::validate(method, &mut args) {
            pending.reject.call::<_, ()>(("Invalid port forwarding request",))?;
            return Ok(promise);
        }
        let mut local_network = false;
        let scoped = match method {
            "credentials.createLease" => super::super::leases::validate(&mut args).ok(),
            method if method.starts_with("secrets.") => args[0]
                .as_str()
                .filter(|key| secrets::valid_key(key))
                .map(|key| (permission, format!("secret:{key}"))),
            "network.request" => args[0]["url"].as_str()
                .and_then(|s|url::Url::parse(s).ok())
                .filter(|u|matches!(u.scheme(),"http"|"https")&&u.has_host())
                .map(|u| {
                    let host = u.host_str().unwrap_or_default().trim_matches(['[', ']']);
                    local_network = super::super::byte_streams::endpoint::is_local_host_literal(host);
                    (permission, u.origin().ascii_serialization())
                }),
            "network.stream.connect" => args[0]["endpoint"].as_str()
                .and_then(|s|super::super::byte_streams::endpoint::canonicalize_stream_endpoint(s).ok())
                .map(|e| {
                    local_network = args[0]["allowLocal"] == true
                        || super::super::byte_streams::endpoint::is_local_host_literal(&e.host);
                    (permission, e.endpoint)
                }),
            "selectedContext.read" | "context.selected.read" => args[0]["handle"].as_str()
                .zip(args[0]["version"].as_str())
                .map(|(handle, ver)| (permission, format!("selected:{handle}:{ver}"))),
            "filesystem.readFile" | "filesystem.stat" | "filesystem.readDirectory" => args[0]["path"]
                .as_str()
                .and_then(|raw| super::super::file_handles::filesystem_broker::normalize_absolute_path(raw).ok())
                .map(|path| (permission, path)),
            "filesystem.writeFile" => args[0]["path"]
                .as_str()
                .filter(|_| args[0]["overwrite"].as_bool() == Some(true))
                .and_then(|raw| super::super::file_handles::filesystem_broker::normalize_absolute_path(raw).ok())
                .map(|path| (permission, path)),
            _=>Some((permission,scope.map_or("*",|(resource,_)|resource).to_owned())),
        };
        let Some((permission,resource))=scoped else {
            pending.reject.call::<_,()>((DENIED,))?;
            return Ok(promise)
        };
        let access = if local_network {
            link.policy.panel.read().local_endpoint_access(&link.plugin, &self.version, permission, &resource)
        } else {
            link.policy.panel.read().access(&link.plugin, &self.version, permission, &resource)
        };
        if access == Access::Deny
            || link.stop.is_cancelled()
            || (!feature.is_empty() && !self.features.iter().any(|f| f == feature))
            || (method == "network.stream.connectViaHost"
                && !self.features.iter().any(|f| f == "network.byte-streams"))
        {
            self.audit_decision(permission, method, false);
            pending.reject.call::<_, ()>((DENIED,))?;
            return Ok(promise);
        }
        if permission == "views" && !self.valid_view_request(method, &args) {
            self.audit_decision(permission, method, false);
            pending.reject.call::<_, ()>((DENIED,))?;
            return Ok(promise);
        }
        let local = (method=="credentials.createLease" && permission=="secrets") || method.starts_with("storage.")
            || method.starts_with("secrets.")
            || method.starts_with("filesystem.")
            || matches!(
                method,
                "views.activate" | "commands.execute" | "providers.invoke" | "settings.get" | "settings.update" | "views.getState" | "views.setState"
            );
        if local && access == Access::Allow {
            let result = super::timing::nested(super::timing::Activity::Host, || self.local(cx, method, &args));
            Self::finish(cx, pending, result.map(ReplyValue::Json))?;
            return Ok(promise);
        }

        if method=="credentials.createLease" {
            self.enqueue_host_request(method,permission,access==Access::Ask,args,None,pending);
            return Ok(promise)
        }
        // Fast-path async operations that belong directly to netcatty-transport brokers
        // when permission is already granted (`Access::Allow`), avoiding UI-thread hops.
        if access == Access::Allow
            && cancel_token.is_none()
            && !matches!(
                method,
                "terminals.shareSelection" | "terminals.readSelection" | "terminals.proposeInput"
            )
        {
            let _ = self.try_broker_fast_path(cx, method, permission, args, pending, local_network)?;
            return Ok(promise);
        }
        self.enqueue_scoped_with_cancel(
            cx,
            method,
            permission,
            resource,
            // These operations already require the host picker or a target
            // review. Revocation only removes this plugin's own authority.
            // Explicit denials were checked before reaching this point.
            access == Access::Ask && !matches!(
                method, "vault.selectHosts" | "vault.requestConnect" | "vault.revokeHostBinding"
            ),
            args,
            None,
            pending,
            scope.map(|(_, ticket)| ticket),
            cancel_token,
        )?;
        Ok(promise)
    }

    fn allows_session_scope(method: &str, permission: &str) -> bool {
        !matches!(
            method,
            "clipboard.readText"
                | "clipboard.writeText"
                | "terminals.shareSelection"
                | "terminals.readSelection"
                | "terminals.proposeInput"
                | "selectedContext.read"
                | "context.selected.read"
                | "credentials.createLease"
                | "providers.invoke"
        ) && !matches!(
            permission,
            "clipboard.read"
                | "clipboard.write"
                | "terminal.selection.read"
                | "terminal.input.propose"
                | "context.selected.read"
                | "provider.authentication"
        )
    }

    fn derive_resource(method: &str, args: &Json) -> String {
        match method {
            "network.request" => args[0]["url"]
                .as_str()
                .and_then(|s| url::Url::parse(s).ok())
                .map(|u| u.origin().ascii_serialization())
                .unwrap_or_else(|| "*".into()),
            "network.stream.connect" => args[0]["endpoint"]
                .as_str()
                .and_then(|s| super::super::byte_streams::endpoint::canonicalize_stream_endpoint(s).ok())
                .map(|e| e.endpoint)
                .unwrap_or_else(|| "*".into()),
            m if m.starts_with("secrets.") => args[0]
                .as_str()
                .map(|key| format!("secret:{key}"))
                .unwrap_or_else(|| "*".into()),
            "selectedContext.read" | "context.selected.read" => args[0]["handle"]
                .as_str()
                .zip(args[0]["version"].as_str())
                .map(|(h, v)| format!("selected:{h}:{v}"))
                .unwrap_or_else(|| "*".into()),
            m if m.starts_with("filesystem.") => args[0]["path"]
                .as_str()
                .and_then(|raw| super::super::file_handles::filesystem_broker::normalize_absolute_path(raw).ok())
                .unwrap_or_else(|| "*".into()),
            _ => "*".into(),
        }
    }

    pub(super) fn enqueue_host_request(
        &self,
        method: &'static str,
        permission: &'static str,
        ask: bool,
        args: Json,
        payload_bytes: Option<Vec<u8>>,
        pending: Pending<'js>,
    ) {
        let resource = Self::derive_resource(method, &args);
        self.enqueue_scoped(method, permission, resource, ask, args, payload_bytes, pending, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_scoped(
        &self,
        method: &'static str,
        permission: &'static str,
        resource: String,
        ask: bool,
        args: Json,
        payload_bytes: Option<Vec<u8>>,
        mut pending: Pending<'js>,
        owner: Option<u64>,
    ) {
        let local = (method=="credentials.createLease" && permission=="secrets") || method.starts_with("storage.")
            || method.starts_with("secrets.")
            || method.starts_with("filesystem.")
            || matches!(
                method,
                "views.activate" | "commands.execute" | "providers.invoke" | "settings.get" | "settings.update" | "views.getState" | "views.setState"
            );
        let id = self.next_id();
        let args = if local {
            let prompt = if matches!(method,"providers.invoke"|"credentials.createLease") { args.clone() } else { Json::Null };
            pending.local = Some((method, args));
            prompt
        } else {
            args
        };
        if let Some(sink) = self.link.sink.as_ref() {
            let request = PluginRequest {
                leases:self.link.leases.clone(),prompt_sink:sink.downgrade(),credential_reply:None,
                bindings: self.bindings.clone(),
                files: Arc::downgrade(&self.files),
                plugin_id: self.link.plugin.clone(),
                plugin_name: self.link.plugin_name.clone(),
                runtime_id: self.link.runtime_id,
                version: self.version.clone(),
                permission,
                resource,
                allow_session_scope: Self::allows_session_scope(method, permission),
                ask,
                method,
                args,
                payload_bytes,
                cancellation: self.commands.request_token(&self.link.stop, id, method, ask, owner),
                response: Some((id, self.link.reply.clone(), self.link.stop.clone())),
                host_reply:None,
            };
            self.pending.borrow_mut().insert(id, pending);
            // Dropped requests reject their Promise even on queue saturation.
            let _ = sink.try_send(request);
        } else {
            let _ = pending.reject.call::<_, ()>((UNAVAILABLE,));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_scoped_with_cancel(
        &self,
        cx: &Ctx<'js>,
        method: &'static str,
        permission: &'static str,
        resource: String,
        ask: bool,
        args: Json,
        payload_bytes: Option<Vec<u8>>,
        mut pending: Pending<'js>,
        owner: Option<u64>,
        cancel_token: Option<Object<'js>>,
    ) -> Result<()> {
        let Some(token_obj) = cancel_token else {
            self.enqueue_scoped(method, permission, resource, ask, args, payload_bytes, pending, owner);
            return Ok(());
        };
        let Some(sink) = self.link.sink.as_ref() else {
            let _ = pending.reject.call::<_, ()>((UNAVAILABLE,));
            return Ok(());
        };
        let id = self.next_id();
        let base_cancel = self.commands.request_token(&self.link.stop, id, method, ask, owner);
        let req_cancel = base_cancel.child_token();
        if let Ok(on_cancel) = token_obj.get::<_, Function>("onCancellationRequested") {
            let cancel_for_cb = req_cancel.clone();
            let reply_for_cb = self.link.reply.clone();
            let cb = Function::new(cx.clone(), move || {
                cancel_for_cb.cancel();
                let _ = reply_for_cb.try_send(Command::Reply(id, Err("Cancelled")));
            })?;
            if let Ok(disposer) =
                on_cancel.call::<_, Value>((rquickjs::function::This(token_obj), cb))
            {
                if let Some(obj) = disposer.into_object() {
                    self.cancel_disposers.borrow_mut().insert(id, obj);
                }
            }
        }
        let _ = &mut pending;
        let request = PluginRequest {
            leases: self.link.leases.clone(),
            prompt_sink: sink.downgrade(),
            credential_reply: None,
            bindings: self.bindings.clone(),
            files: Arc::downgrade(&self.files),
            plugin_id: self.link.plugin.clone(),
            plugin_name: self.link.plugin_name.clone(),
            runtime_id: self.link.runtime_id,
            version: self.version.clone(),
            permission,
            resource,
            allow_session_scope: Self::allows_session_scope(method, permission),
            ask,
            method,
            args,
            payload_bytes,
            cancellation: req_cancel.clone(),
            response: Some((id, self.link.reply.clone(), self.link.stop.clone())),
            host_reply: None,
        };
        self.pending.borrow_mut().insert(id, pending);
        if !req_cancel.is_cancelled() {
            let _ = sink.try_send(request);
        }
        Ok(())
    }

    // Continuation of one approved file operation. Private JS binding only.
    // The file table verifies the transfer token and direction on every chunk.
    pub(super) fn start_file_chunk(
        &self,
        cx: &Ctx<'js>,
        handle_id: String,
        transfer: String,
        bytes: Option<Vec<u8>>,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        let link = &self.link;
        if link
            .policy
            .access(&link.plugin, &self.version, "ui.interact")
            == Access::Deny
            || link.stop.is_cancelled()
            || !self.features.iter().any(|f| f == "host.interactions")
        {
            reject.call::<_, ()>((DENIED,))?;
            return Ok(promise);
        }
        let method = if bytes.is_some() {
            "ui.writeFileHandle"
        } else {
            "ui.readFileHandle"
        };
        let size = super::super::file_handles::CHUNK;
        let in_flight = self.pending.borrow().values().filter(|v| v.frame_bytes.is_none()).count();
        if bytes.as_ref().is_some_and(|b| b.len() > size)
            || in_flight >= 4
            || self.pending.borrow().len() >= 64
        {
            reject.call::<_, ()>((OVERLOAD,))?;
            return Ok(promise);
        }
        let pending = Pending {
            resolve,
            reject,
            frame_bytes: None,
            max_reply: size,
            local: None,
        };
        self.enqueue_host_request(
            method,
            "ui.interact",
            false,
            json!([{ "handleId":handle_id, "transfer":transfer }]),
            bytes,
            pending,
        );
        Ok(promise)
    }

    pub fn reply(&self, ctx: &Ctx<'js>, id: u64, mut outcome: RpcReply) -> Result<()> {
        self.commands.replied(id);
        if let Some(disposer) = self.cancel_disposers.borrow_mut().remove(&id) {
            if let Ok(dispose) = disposer.get::<_, Function>("dispose") {
                if let Err(Error::Exception) =
                    dispose.call::<_, ()>((rquickjs::function::This(disposer),))
                {
                    let _ = ctx.catch();
                }
            }
        }
        let Some(mut pending) = self.pending.borrow_mut().remove(&id) else {
            return Ok(());
        };
        if let Some((method, args)) = pending.local.take() {
            if outcome.is_ok() {
                outcome = super::timing::nested(super::timing::Activity::Host, || self.local(ctx, method, &args)).map(ReplyValue::Json);
            }
        }
        Self::finish(ctx, pending, outcome)
    }

    pub(super) fn finish(ctx: &Ctx<'js>, pending: Pending<'js>, outcome: RpcReply) -> Result<()> {
        match outcome {
            Ok(ReplyValue::Json(Some(value))) => {
                let body = value.to_string();
                if body.len() > pending.max_reply {
                    return pending.reject.call(("Response exceeds limit",));
                }
                pending.resolve.call((ctx.json_parse(body)?,))
            }
            Ok(ReplyValue::Json(None)) => pending.resolve.call(()),
            Ok(ReplyValue::Bytes(Some(bytes))) => {
                let arr = TypedArray::<u8>::new_copy(ctx.clone(), &bytes)?;
                pending.resolve.call((arr,))
            }
            Ok(ReplyValue::Bytes(None)) => pending.resolve.call((rquickjs::Null,)),
            Err(error) => pending.reject.call((error,)),
        }
    }
}
