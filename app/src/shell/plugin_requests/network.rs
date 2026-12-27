//! App-layer routing for plugin `network.stream.connect`, `network.stream.connectViaHost`,
//! and `network.request`. Vault SSH credentials never leave the host process.

use super::*;
use netcatty_transport::plugin_host::byte_streams;

impl NetcattyShell {
    pub(super) fn plugin_network_request(&self, request: PluginRequest, cx: &mut Context<Self>) {
        let Some(controller) = crate::runtime::plugin_host_views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            request.respond(Err("Plugin host unavailable"));
            return;
        };
        let host_service = controller.plugin_host_service();
        let broker = host_service.byte_streams();
        let params = request.args[0].clone();

        match request.method {
            "network.stream.connect" => {
                let plugin_id = request.plugin_id.clone();
                let runtime_id = request.runtime_id;
                let cancel = request.cancellation.clone();
                let raw_endpoint = params["endpoint"].as_str().unwrap_or_default();
                let Ok(target) = byte_streams::endpoint::canonicalize_stream_endpoint(raw_endpoint)
                else {
                    request.respond(Err("Byte stream endpoint is invalid"));
                    return;
                };
                // Reached here only after user confirmation (or host approval).
                let wants_local = params["allowLocal"].as_bool().unwrap_or(false)
                    || byte_streams::endpoint::is_local_host_literal(&target.host);
                TokioRuntime::handle(cx).spawn(async move {
                    let result = broker
                        .connect_direct(&plugin_id, runtime_id, &params, wants_local, cancel)
                        .await
                        .map(|o| {
                            Some(json!({
                                "handleId": o.handle_id,
                                "endpoint": o.endpoint,
                                "windowBytes": o.window_bytes,
                            }))
                        });
                    request.respond(result);
                });
            }
            "network.stream.connectViaHost" => {
                let Some(review) = self.connection_review(&request) else {
                    request.respond(Err("Select a saved SSH host first"));
                    return;
                };
                let Some(host) = self.host_by_id(&review.host_id) else {
                    request.deny();
                    return;
                };
                let scope = review.tunnel_scope().expect("validated SSH destination");
                let bindings = request.bindings.clone();
                let issued_token = params["hostBindingToken"].as_str().map(str::to_owned);
                let Some(mut cfg) = self.sftp_ssh_config(host, "") else {
                    request.respond(Err("SSH configuration unavailable"));
                    return;
                };
                cfg.session_id = format!("plugin-tunnel-{}", uuid::Uuid::new_v4());
                cfg.agent_forwarding = false;
                let keys = self.workspace_controller.sessions.host_key_store();
                let plugin_id = request.plugin_id.clone();
                let runtime_id = request.runtime_id;
                let cancel = request.cancellation.clone();

                TokioRuntime::handle(cx).spawn(async move {
                    let handle = params["target"]["handle"].as_str().unwrap_or_default();
                    let temporary = if issued_token.is_none() {
                        bindings.verified_selection(handle).ok()
                    } else {
                        None
                    };
                    let watch = match issued_token.as_deref() {
                        Some(token) => bindings.watch_tunnel(token, &scope),
                        None => temporary.as_ref().map(|p| p.cancellation()),
                    };
                    let Some(watch) = watch else {
                        request.respond(Err("Tunnel binding revoked"));
                        return;
                    };
                    let dial = broker.connect_via_ssh(
                        &plugin_id, runtime_id, cfg, keys, &params, issued_token, cancel.clone(),
                    );
                    let opened = tokio::select! {
                        biased;
                        _ = watch.cancelled() => Err("Tunnel binding revoked"),
                        result = dial => result,
                    };
                    let result = opened.and_then(|o| {
                        let token = if cancel.is_cancelled() {
                            Err("Cancelled SSH connection")
                        } else if let Some(token) = o.host_binding_token {
                            bindings
                                .resolve_tunnel(&token, &scope)
                                .filter(|id| *id == review.host_id)
                                .map(|_| Some(token))
                                .ok_or("Tunnel binding revoked")
                        } else if !bindings
                            .valid_selection(&params["target"], &params["expectedRevision"])
                        {
                            Err("Host selection expired")
                        } else if params["durable"] == true {
                            params["target"]["handle"]
                                .as_str()
                                .ok_or("Invalid host selection")
                                .and_then(|handle| bindings.remember_tunnel(handle, &scope))
                                .map(Some)
                        } else {
                            Ok(None)
                        };
                        let token = token.and_then(|token| {
                            if let Some(value) = &token {
                                let revoked = bindings.watch_tunnel(value, &scope)
                                    .ok_or("Tunnel binding revoked")?;
                                broker.bind_revocation(&plugin_id, runtime_id, &o.handle_id, revoked)?;
                            } else {
                                let authority = bindings.verified_selection(handle)?;
                                broker.bind_selection(&plugin_id, runtime_id, &o.handle_id, authority)?;
                            }
                            Ok(token)
                        }).inspect_err(|_| {
                            broker.close(&plugin_id, runtime_id, &o.handle_id)
                        })?;
                        let mut payload = json!({
                            "handleId": o.handle_id,
                            "endpoint": o.endpoint,
                            "windowBytes": o.window_bytes,
                        });
                        if let Some(tok) = token {
                            payload["hostBindingToken"] = json!(tok);
                        }
                        Ok(Some(payload))
                    });
                    request.respond(result);
                });
            }
            "network.request" => {
                let cancel = request.cancellation.clone();
                let raw_url = params["url"].as_str().unwrap_or_default();
                let Ok(parsed) = url::Url::parse(raw_url) else {
                    request.respond(Err("Invalid HTTP request URL"));
                    return;
                };
                let host = parsed
                    .host_str()
                    .unwrap_or_default()
                    .trim_matches(['[', ']'])
                    .to_ascii_lowercase();
                let is_local = byte_streams::endpoint::is_local_host_literal(&host);
                TokioRuntime::handle(cx).spawn(async move {
                    let result =
                        byte_streams::http::execute_http_request_with_leases(&params, is_local, cancel,Some(&request.leases))
                            .await
                            .map(Some);
                    request.respond(result);
                });
            }
            _ => request.respond(Err("Unsupported network request")),
        }
    }
}
