mod credentials;
use super::*;
use crate::chrome::plugins::contribution_hosts::MAX_HOST_ACTION_SELECTION;
use std::collections::HashSet;

pub(super) fn shareable(host: &HostEntry) -> bool {
    matches!(host.protocol, HostProtocol::Ssh | HostProtocol::Vnc | HostProtocol::Rdp)
}

// Reflect only the current selection, never the vault's complete hierarchy.
fn selected_groups(items: &[Json]) -> Vec<Json> {
    let mut seen = HashSet::new();
    items.iter().filter_map(|item| {
        let path = item["metadata"]["group"].as_str()?;
        if path.is_empty() || !seen.insert(path) {
            return None;
        }
        let members: Vec<_> = items.iter()
            .filter(|host| host["metadata"]["group"] == path)
            .map(|host| &host["target"])
            .collect();
        Some(json!({"path":path, "members":members}))
    }).collect()
}

pub(super) fn endpoint(host: &HostEntry) -> String {
    json!([
        host.protocol.as_str(),
        host.hostname,
        host.port,
        host.username
    ])
    .to_string()
}
fn metadata(host: &HostEntry) -> Json {
    // Always project an allowlist. Do not serialize a Vault or SSH record.
    json!({"label":host.label,"hostname":host.hostname,"port":host.port,"username":host.username,
        "protocol":host.protocol.as_str(),"group":host.group.as_deref().unwrap_or(""),
        "tags":host.tags,"os":host.distro})
}

// Check the entire approved batch before issuing even the first handle.
// Never search unselected vault entries or reveal which field failed.
fn matches_expected_hosts(expected: &Json, hosts: &[Json]) -> bool {
    let Some(items) = expected.as_array() else { return false };
    let mut used = HashSet::new();
    hosts.iter().all(|host| {
        let label = host["label"].as_str().unwrap_or_default().trim();
        let label = if label.is_empty() {
            host["hostname"].as_str().unwrap_or_default().trim()
        } else {
            label
        };
        items.iter().position(|item| {
            item["label"] == label && ["hostname", "port", "protocol", "username", "group"]
                .iter().all(|&key| item[key] == host[key])
        }).is_some_and(|index| used.insert(index))
    })
}

impl NetcattyShell {
    pub(super) fn toggle_plugin_hosts(&mut self, id: uuid::Uuid, ids: Vec<String>) {
        let Some(prompt) = self.plugin_prompts.front_mut().filter(|p| {
            p.id == id && p.host_picker.is_some() && !p.request.cancellation.is_cancelled()
        }) else { return };
        let mut pending: HashSet<_> = ids.into_iter().collect();
        let selected: HashSet<_> = prompt.selected.iter().map(|(key, _)| key.as_str()).collect();
        if pending.iter().all(|key| selected.contains(key.as_str())) {
            prompt.selected.retain(|(key, _)| !pending.contains(key));
            return;
        }
        pending.retain(|key| !selected.contains(key.as_str()));
        // A group can exceed the limit. Never silently approve a partial group.
        for host in self.groups.iter().flat_map(|group| &group.hosts).chain(&self.ungrouped_hosts) {
            if shareable(host) && pending.remove(&host.id) {
                prompt.selected.push((host.id.clone(), endpoint(host)));
            }
        }
    }

    pub(super) fn connection_host(&self, request: &PluginRequest) -> Option<&HostEntry> {
        let args = &request.args[0];
        if let Some(token) = args.get("hostBindingToken") {
            if args.get("target").is_some() || args.get("expectedRevision").is_some() {
                return None;
            }
            let token = token.as_str()?;
            let id = request.bindings.review_host(token)?;
            return self.host_by_id(&id)
                .filter(|h| request.bindings.matches(token, &id, &endpoint(h)));
        }
        let target = &args["target"];
        if !request.bindings.valid_selection(target, &args["expectedRevision"]) {
            return None;
        }
        self.bound_host(request, target["handle"].as_str()?, false)
    }

    pub(super) fn bound_host(
        &self,
        request: &PluginRequest,
        token: &str,
        durable: bool,
    ) -> Option<&HostEntry> {
        let id = if request.method == "vault.resolveHostBindings" {
            request.bindings.review_host(token)?
        } else {
            request.bindings.resolve(token, durable)?
        };
        self.host_by_id(&id)
            .filter(|h| request.bindings.matches(token, &id, &endpoint(h)))
    }

    pub(super) fn share_plugin_hosts(
        &self,
        request: PluginRequest,
        selected: Vec<(String, String)>,
        approval: std::sync::Arc<HostPicker>,
        cx: &mut Context<Self>,
    ) {
        let mut seen = HashSet::new();
        if !(1..=MAX_HOST_ACTION_SELECTION).contains(&selected.len())
            || selected.iter().any(|(id, _)| !seen.insert(id))
        {
            request.respond(Err("Invalid host selection"));
            return;
        }
        let hosts = selected
            .iter()
            .map(|(id, shown)| {
                self.host_by_id(id)
                    .filter(|h| shareable(h) && endpoint(h) == *shown)
                    .map(metadata)
            })
            .collect::<Option<Vec<_>>>();
        let Some(hosts) = hosts else {
            request.respond(Err("Host selection changed"));
            return;
        };
        let durable = request.args[0]["durable"] == true;
        if let Some(expected) = request.args[0].get("expectedHostMetadata") {
            if !durable || !matches_expected_hosts(expected, &hosts) {
                request.respond(Ok(Some(json!({
                    "cancelled": true, "reason": "selectionMismatch", "hosts": [], "groups": []
                }))));
                return;
            }
        }
        cx.background_executor().spawn(async move {
            let reuse = request.args[0]["reuseHostBindingTokens"]
                .as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect::<Vec<_>>();
            let handles = match request.bindings.select_for_picker(&selected, durable, &reuse, &approval) {
                Ok(h) => h,
                Err(e) => { request.respond(Err(e)); return; }
            };
            let items=hosts.into_iter().zip(handles).map(|(metadata,(handle,expires,token))|{
                let mut item=json!({"metadata":metadata,"target":{"kind":"host.selection","scope":"metadata","handle":handle,"revision":handle,"expiresAt":expires}});
                if let Some(token)=token{item["hostBindingToken"]=json!(token);}
                item
            }).collect::<Vec<_>>();
            let groups = selected_groups(&items);
            request.respond(Ok(Some(json!({"cancelled":false,"hosts":items,"groups":groups}))));
        }).detach();
    }

    pub(super) fn plugin_connect(
        &mut self,
        request: PluginRequest,
        shown: Option<connection_review::ConnectionReview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = request.args[0]["target"]["handle"].as_str() {
            let handle = handle.to_owned();
            let bindings = request.bindings.clone();
            let check = cx.background_executor().spawn(async move {
                bindings.verified_selection(&handle)
            });
            cx.spawn_in(window, async move |weak, cx| {
                let Ok(approval) = check.await else {
                    request.respond(Err("Host selection expired"));
                    return;
                };
                let _ = weak.update_in(cx, |shell, window, cx| {
                    if shell.plugin_access_locked(cx) || request.cancellation.is_cancelled()
                        || approval.cancellation().is_cancelled()
                    {
                        request.deny();
                        return;
                    }
                    shell.start_reviewed_connection(request, shown, window, cx);
                });
            }).detach();
            return;
        }
        self.start_reviewed_connection(request, shown, window, cx);
    }

    fn start_reviewed_connection(
        &mut self,
        request: PluginRequest,
        shown: Option<connection_review::ConnectionReview>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.connection_review(&request) else {
            request.respond(Err("Host unavailable"));
            return;
        };
        if shown.as_ref() != Some(&current) {
            request.respond(Err("Host connection details changed"));
            return;
        }
        let opts = &request.args[0];
        let id = current.host_id;
        match opts["mode"].as_str().unwrap_or("terminal") {
            "terminal" => {
                self.activate_vault_host_protocol(id, HostProtocol::Ssh, cx)
            }
            "sftp" => {
                self.open_dual_pane_sftp(&id, window, cx)
            }
            "remoteDesktop" => {
                self.activate_vault_host(id, window, cx)
            }
            _ => {
                request.respond(Err("Unavailable connection mode"));
                return;
            }
        }
        request.respond(Ok(Some(json!({"cancelled":false,"status":"requested"}))));
    }

    pub(super) fn plugin_vault_request(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let params = &request.args[0];
        match request.method {
            "vault.listGroups" => {
                if request.permission != "vault.metadata"
                    || request.ask
                    || self.app_locked
                    || self.app_lock_runtime.read(cx).is_locked()
                    || request.cancellation.is_cancelled()
                {
                    request.deny();
                    return;
                }
                let mut counts = std::collections::BTreeMap::<String, usize>::new();
                if let Some(vault) = self.vault_runtime.as_ref() {
                    let payload = vault.payload();
                    for group_path in &payload.custom_groups {
                        let trimmed = group_path.trim();
                        if !trimmed.is_empty() {
                            counts.entry(trimmed.to_owned()).or_insert(0);
                        }
                    }
                    for host in &payload.hosts {
                        if let Some(group_path) = host
                            .group
                            .as_deref()
                            .map(str::trim)
                            .filter(|g| !g.is_empty())
                        {
                            *counts.entry(group_path.to_owned()).or_insert(0) += 1;
                        }
                    }
                } else {
                    for group in &self.groups {
                        let trimmed = group.path.trim();
                        if !trimmed.is_empty() {
                            counts.insert(trimmed.to_owned(), group.hosts.len());
                        }
                    }
                }
                let groups: Vec<Json> = counts
                    .into_iter()
                    .take(1000)
                    .map(|(path, host_count)| {
                        let bounded_path: String = path.chars().take(512).collect();
                        json!({ "path": bounded_path, "hostCount": host_count })
                    })
                    .collect();
                request.respond(Ok(Some(json!({ "groups": groups }))));
            }
            "vault.updateHostNotes" => {
                if request.permission != "vault.write"
                    || request.ask
                    || self.app_locked
                    || self.app_lock_runtime.read(cx).is_locked()
                    || request.cancellation.is_cancelled()
                {
                    request.deny();
                    return;
                }
                let token = params["hostBindingToken"].as_str().unwrap_or_default();
                let Some(notes_raw) = params["notes"]
                    .as_str()
                    .filter(|s| s.chars().count() <= 4096 && !s.contains('\0'))
                else {
                    request.respond(Err("Invalid host notes"));
                    return;
                };
                let notes = notes_raw.to_owned();
                let Some(host_id) = self.bound_host(&request, token, true).map(|h| h.id.clone()) else {
                    request.respond(Err("Saved host no longer exists"));
                    return;
                };
                let Some(vault) = self.vault_runtime.as_mut() else {
                    request.respond(Err("Vault unavailable"));
                    return;
                };
                let Some(mut domain_host) = vault.find_domain_host(&host_id).cloned() else {
                    request.respond(Err("Saved host no longer exists"));
                    return;
                };
                if domain_host.managed_source_id.is_some() {
                    request.respond(Err("Managed SSH config hosts cannot be edited directly"));
                    return;
                }
                if request.cancellation.is_cancelled() {
                    request.deny();
                    return;
                }
                domain_host.notes = (!notes.is_empty()).then_some(notes);
                let updated_notes = domain_host.notes.clone();
                if vault.save_edited_host(domain_host, None).is_err() {
                    request.respond(Err("Failed to save host notes"));
                    return;
                }
                for entry in self
                    .groups
                    .iter_mut()
                    .flat_map(|g| g.hosts.iter_mut())
                    .chain(self.ungrouped_hosts.iter_mut())
                {
                    if entry.id == host_id {
                        entry.notes = updated_notes.clone();
                    }
                }
                cx.notify();
                request.respond(Ok(Some(json!({ "updated": true }))));
            }
            "vault.updateHostTags" => {
                if request.permission != "vault.write"
                    || request.ask
                    || self.app_locked
                    || self.app_lock_runtime.read(cx).is_locked()
                    || request.cancellation.is_cancelled()
                {
                    request.deny();
                    return;
                }
                let token = params["hostBindingToken"].as_str().unwrap_or_default();
                let Some(raw_tags) = params["tags"].as_array().filter(|arr| arr.len() <= 128) else {
                    request.respond(Err("Invalid host tags"));
                    return;
                };
                let mut seen = HashSet::new();
                let mut tags = Vec::with_capacity(raw_tags.len());
                for item in raw_tags {
                    let Some(tag) = item.as_str().filter(|s| {
                        !s.is_empty()
                            && s.chars().count() <= 256
                            && !s.chars().any(|c| c.is_ascii_control())
                    }) else {
                        request.respond(Err("Invalid host tags"));
                        return;
                    };
                    if !seen.insert(tag) {
                        request.respond(Err("Duplicate host tags"));
                        return;
                    }
                    tags.push(tag.to_owned());
                }
                let Some(host_id) = self.bound_host(&request, token, true).map(|h| h.id.clone()) else {
                    request.respond(Err("Saved host no longer exists"));
                    return;
                };
                let Some(vault) = self.vault_runtime.as_mut() else {
                    request.respond(Err("Vault unavailable"));
                    return;
                };
                let Some(mut domain_host) = vault.find_domain_host(&host_id).cloned() else {
                    request.respond(Err("Saved host no longer exists"));
                    return;
                };
                if domain_host.managed_source_id.is_some() {
                    request.respond(Err("Managed SSH config hosts cannot be edited directly"));
                    return;
                }
                if request.cancellation.is_cancelled() {
                    request.deny();
                    return;
                }
                domain_host.tags = tags.clone();
                if vault.save_edited_host(domain_host, None).is_err() {
                    request.respond(Err("Failed to save host tags"));
                    return;
                }
                for entry in self
                    .groups
                    .iter_mut()
                    .flat_map(|g| g.hosts.iter_mut())
                    .chain(self.ungrouped_hosts.iter_mut())
                {
                    if entry.id == host_id {
                        entry.tags = tags.clone();
                    }
                }
                cx.notify();
                request.respond(Ok(Some(json!({ "updated": true }))));
            }
            "vault.resolveHostBindings" => {
                #[cfg(all(test, feature = "ui-tests"))]
                if let Some(attempts) = cx.try_global::<crate::shell::plugin_settings_tests::MonitorLookupAttempts>() {
                    attempts.0.set(attempts.0.get() + 1);
                    if attempts.0.get() <= 2 {
                        request.respond(Err("Host lookup temporarily unavailable"));
                        return;
                    }
                }
                let Some(tokens) = params["hostBindingTokens"]
                    .as_array()
                    .filter(|t| t.len() <= 100)
                else {
                    request.respond(Err("Invalid host list"));
                    return;
                };
                let mut hosts = vec![];
                for value in tokens {
                    let Some(token) = value.as_str().filter(|s| s.len() <= 256) else {
                        request.respond(Err("Invalid binding"));
                        return;
                    };
                    hosts.push(if let Some(h)=self.bound_host(&request,token,true){
                        json!({"hostBindingToken":token,"status":"available","metadata":metadata(h)})
                    }else{
                        let status=if request.bindings.review_host(token).is_some(){"missing"}else{"revoked"};
                        json!({"hostBindingToken":token,"status":status})
                    });
                }
                request.respond(Ok(Some(json!({"hosts":hosts}))));
            }
            "vault.revokeHostBinding" => {
                cx.background_executor()
                    .spawn(async move {
                        let revoked = request
                            .bindings
                            .revoke(request.args[0].as_str().unwrap_or_default());
                        request.respond(revoked.map(|v| Some(json!({"revoked":v}))));
                    })
                    .detach();
            }
            "vault.metadata" => {
                let token = params["handle"]
                    .as_str()
                    .or_else(|| params["hostBindingToken"].as_str())
                    .unwrap_or_default();
                let output = self
                    .bound_host(&request, token, false)
                    .map(metadata)
                    .ok_or("Select a saved host first");
                request.respond(output.map(Some));
            }
            "vault.execHostCommand" | "vault.probeHost" => {
                let token = params["hostBindingToken"].as_str().unwrap_or_default();
                let Some(host) = self.bound_host(&request, token, true) else {
                    request.respond(Err("Select a saved host first"));
                    return;
                };
                if request.method == "vault.probeHost" {
                    let protocol = host.protocol.as_str();
                    let port = host.port;
                    if params["port"]
                        .as_u64()
                        .is_some_and(|p| p != u64::from(port))
                        || params["protocol"].as_str().is_some_and(|v| v != protocol)
                    {
                        request.respond(Err("Probe target differs from selection"));
                        return;
                    }
                    let hostname = host.hostname.clone();
                    let token = token.to_owned();
                    let ms = params["timeoutMs"]
                        .as_u64()
                        .unwrap_or(5000)
                        .clamp(1000, 10000);
                    TokioRuntime::handle(cx).spawn(async move {
                        let result = request.bindings.probe_host(
                            &token, hostname, port, protocol, ms, &request.cancellation,
                        ).await;
                        request.respond(result.map(Some));
                    });
                    return;
                }
                if host.protocol != HostProtocol::Ssh {
                    request.respond(Err("Select an SSH host"));
                    return;
                }
                let Some(mut cfg) = self.sftp_ssh_config(host, "") else {
                    request.respond(Err("SSH configuration unavailable"));
                    return;
                };
                cfg.session_id = format!("plugin-{}", uuid::Uuid::new_v4());
                cfg.agent_forwarding = false;
                let keys = self.workspace_controller.sessions.host_key_store();
                TokioRuntime::handle(cx).spawn(async move {
                    let result = request.bindings
                        .execute_host(cfg, keys, &request.args[0], &request.cancellation)
                        .await;
                    request.respond(result.map(Some));
                });
            }
            _ => request.deny(),
        }
    }
}

/// Host-owned localized approval copy for `vault.{listGroups,updateHostNotes,updateHostTags}`.
/// Never interpolates untrusted plugin notes or tags into the prompt title.
pub(super) fn approval(locale: &str, method: &str) -> Option<(&'static str, &'static str)> {
    let index = match method {
        "vault.listGroups" => 0,
        "vault.updateHostNotes" => 1,
        "vault.updateHostTags" => 2,
        _ => return None,
    };
    let (titles, read_body, write_body) = match locale {
        "zh-CN" => (
            [
                "允许列出主机库分组列表？",
                "允许更新已绑定主机的备注？",
                "允许更新已绑定主机的标签？",
            ],
            "插件仅会看到分组路径和主机数量，不会收到主机凭据或私密信息。",
            "这会修改已绑定保存主机的非敏感备注或标签并写入主机库。",
        ),
        "zh-TW" => (
            [
                "允許列出主機庫分組列表？",
                "允許更新已綁定主機的備註？",
                "允許更新已綁定主機的標籤？",
            ],
            "外掛只會看到分組路徑與主機數量，不會取得主機憑證或私密資訊。",
            "這會修改已綁定儲存主機的非敏感備註或標籤並寫入主機庫。",
        ),
        "es" => (
            [
                "¿Permitir listar los grupos de servidores del almacén?",
                "¿Permitir actualizar las notas de un servidor vinculado?",
                "¿Permitir actualizar las etiquetas de un servidor vinculado?",
            ],
            "El complemento solo verá las rutas de grupo y el número de servidores, sin credenciales.",
            "Esto modifica las notas o etiquetas no confidenciales del servidor vinculado en tu almacén.",
        ),
        "ru" => (
            [
                "Разрешить получить список групп хостов из хранилища?",
                "Разрешить обновить заметки привязанного хоста?",
                "Разрешить обновить теги привязанного хоста?",
            ],
            "Плагин увидит только пути групп и количество хостов, без учётных данных.",
            "Это изменит несекретные заметки или теги привязанного хоста в вашем хранилище.",
        ),
        _ => (
            [
                "Allow listing Vault host groups?",
                "Allow updating notes on a bound host?",
                "Allow updating tags on a bound host?",
            ],
            "The plugin will only see group paths and host counts, never credentials or secrets.",
            "This modifies non-secret notes or tags on a bound saved host in your Vault.",
        ),
    };
    Some((titles[index], if index == 0 { read_body } else { write_body }))
}
