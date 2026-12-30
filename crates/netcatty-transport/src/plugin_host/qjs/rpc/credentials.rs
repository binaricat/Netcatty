//! The JS reply is only a short-lived handle. Re-resolve the exact record at
//! consumption, including after an intervening edit, lock or deletion.
use super::*;
use zeroize::Zeroizing;

fn scope(args: &Json) -> (&str, u64) {
    (
        args[1]["operationId"].as_str().unwrap_or_default(),
        args[1]["ttlMs"].as_u64().unwrap_or(30000),
    )
}

impl Bridge<'_> {
    pub(super) fn issue_secret(&self, args: &Json) -> std::result::Result<Json, &'static str> {
        let (operation, ttl) = scope(args);
        let reference = &args[0];
        let dir = self.link.directory.clone();
        let plugin = self.link.plugin.clone();
        let device = self.link.device.clone();
        let stop = self.link.stop.clone();
        let key = reference["key"].clone();
        let id = reference["id"].clone();
        let pending = self.link.sync_pending.clone();
        let current = secrets::invoke_pending(
            Some(&pending),
            &dir,
            &plugin,
            device.as_deref(),
            "secrets.get",
            &json!([key]),
            &stop,
        )?;
        if !current.is_some_and(|r| r["id"] == id) {
            return Err(DENIED);
        }
        self.link.leases.defer(operation, ttl, move |_| async move {
            tokio::task::spawn_blocking(move || {
                match secrets::invoke_pending(
                    Some(&pending),
                    &dir,
                    &plugin,
                    device.as_deref(),
                    "resolveReference",
                    &json!([key, id]),
                    &stop,
                )? {
                    Some(Json::String(v)) => Ok(Zeroizing::new(v)),
                    _ => Err(DENIED),
                }
            })
            .await
            .map_err(|_| UNAVAILABLE)?
        })
    }
}

impl PluginRequest {
    pub fn authorize_credential(self) {
        if self.method != "credentials.createLease"
            || self.ask
            || self.permission != "vault.credentials"
            || self.cancellation.is_cancelled()
        {
            return self.deny();
        }
        // Never capture the request, worker or a strong sender in a lease.
        let sink = self.prompt_sink.clone();
        let (plugin_id, plugin_name, version, runtime_id) = (
            self.plugin_id.clone(),
            self.plugin_name.clone(),
            self.version.clone(),
            self.runtime_id,
        );
        let files = self.files.clone();
        let bindings = self.bindings.clone();
        let args = self.args.clone();
        let (operation, ttl) = scope(&self.args);
        let result = self.leases.defer(operation, ttl, move |leases| async move {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let cancellation = CancellationToken::new();
            let _guard = cancellation.clone().drop_guard();
            sink.upgrade()
                .ok_or(UNAVAILABLE)?
                .try_send(PluginRequest {
                    leases,
                    prompt_sink: sink,
                    plugin_id,
                    plugin_name,
                    version,
                    runtime_id,
                    bindings,
                    files,
                    args,
                    permission: "vault.credentials",
                    resource: "*".into(),
                    allow_session_scope: false,
                    ask: false,
                    method: "credentials.resolveLease",
                    payload_bytes: None,
                    cancellation,
                    host_reply: None,
                    response: None,
                    credential_reply: Some(tx),
                })
                .map_err(|_| UNAVAILABLE)?;
            rx.await.map_err(|_| DENIED)
        });
        self.respond(result.map(Some));
    }

    pub fn respond_credential(mut self, value: String) {
        let value = Zeroizing::new(value);
        if !self.cancellation.is_cancelled() && value.len() <= 65536 {
            if let Some(tx) = self.credential_reply.take() {
                let _ = tx.send(value);
            }
        }
    }
}
