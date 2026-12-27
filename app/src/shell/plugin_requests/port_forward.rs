//! App-layer routing for `vault.port-forwarding` (`portForward.*`).
//!
//! Reuses `self.vault_subpages.port_forwarding`, `self.saved_forwards`,
//! `self.begin_forward`, and `self.persist_vault` directly without duplicating
//! tunnel or persistence logic.

use super::*;
use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};
use crate::shell::port_forward::ForwardStart;
use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};
use std::time::Duration;

const MAX_RULES: usize = 500;
const START_TIMEOUT_SECS: u64 = 30;

fn bounded_text(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        value.to_owned()
    } else {
        value.chars().take(max_chars).collect()
    }
}

fn is_loopback_bind(address: &str) -> bool {
    matches!(
        address.trim().to_ascii_lowercase().as_str(),
        "127.0.0.1" | "::1" | "localhost"
    )
}

fn status_str(status: PortForwardStatus) -> &'static str {
    match status {
        PortForwardStatus::Active => "active",
        PortForwardStatus::Connecting | PortForwardStatus::Reconnecting => "connecting",
        PortForwardStatus::Error => "error",
        PortForwardStatus::Inactive => "inactive",
    }
}

fn rule_type_str(rule_type: ForwardRuleType) -> &'static str {
    match rule_type {
        ForwardRuleType::Local => "local",
        ForwardRuleType::Remote => "remote",
        ForwardRuleType::Dynamic => "dynamic",
    }
}

fn split_remote_host_port(target: Option<&str>) -> (Option<String>, Option<u16>) {
    let Some(raw) = target.map(str::trim).filter(|s| !s.is_empty()) else {
        return (None, None);
    };
    if let Some((host, port_str)) = raw.rsplit_once(':') {
        if !host.is_empty() {
            if let Ok(port) = port_str.parse::<u16>() {
                if port >= 1 {
                    return (Some(bounded_text(host, 512)), Some(port));
                }
            }
        }
    }
    (Some(bounded_text(raw, 512)), None)
}

enum StartWaitOutcome {
    Ready(Result<PortForwardRuntimeState, String>),
    Cancelled,
    TimedOut,
}

impl NetcattyShell {
    fn summarize_port_forward_rule(
        &self,
        rule: &PortForwardRuleItem,
        live_override: Option<&PortForwardRuntimeState>,
        cx: &App,
    ) -> Json {
        let service_state = self.saved_forwards.read(cx).service.rule_state(&rule.id);
        let live = live_override
            .or(service_state.as_ref())
            .or_else(|| self.vault_subpages.port_forwarding.live.get(&rule.id));
        let (status, error) = if let Some(rt) = live {
            let status = status_str(rt.status);
            let err = if rt.status == PortForwardStatus::Active {
                None
            } else {
                rt.error.as_deref().map(|e| bounded_text(e, 512))
            };
            (status, err)
        } else {
            (if rule.active { "active" } else { "inactive" }, None)
        };
        let host = rule.host_id.as_deref().and_then(|id| self.host_by_id(id));
        let bind_address = if rule.bind_addr.trim().is_empty() {
            "127.0.0.1".to_owned()
        } else {
            bounded_text(rule.bind_addr.trim(), 256)
        };
        let mut summary = json!({
            "id": bounded_text(&rule.id, 128),
            "label": bounded_text(&rule.label, 256),
            "type": rule_type_str(rule.rule_type),
            "localPort": rule.local_port,
            "bindAddress": bind_address,
            "status": status,
        });
        let (remote_host, remote_port) = split_remote_host_port(rule.remote_target.as_deref());
        if let Some(rh) = remote_host {
            summary["remoteHost"] = json!(rh);
        }
        if let Some(rp) = remote_port {
            summary["remotePort"] = json!(rp);
        }
        if let Some(host) = host {
            if !host.label.is_empty() {
                summary["hostLabel"] = json!(bounded_text(&host.label, 512));
            }
            if !host.hostname.is_empty() {
                summary["hostname"] = json!(bounded_text(&host.hostname, 1024));
            }
        }
        if let Some(err) = error {
            summary["error"] = json!(err);
        }
        summary
    }

    pub(super) fn plugin_port_forward_request(
        &mut self,
        request: PluginRequest,
        cx: &mut Context<Self>,
    ) {
        let expected = match request.method {
            "portForward.list" => "portForward.read",
            "portForward.create"
            | "portForward.start"
            | "portForward.stop"
            | "portForward.delete" => "portForward.manage",
            _ => {
                request.deny();
                return;
            }
        };
        if request.permission != expected
            || request.ask
            || self.app_locked
            || self.app_lock_runtime.read(cx).is_locked()
            || request.cancellation.is_cancelled()
        {
            request.deny();
            return;
        }
        match request.method {
            "portForward.list" => self.plugin_port_forward_list(request, cx),
            "portForward.create" => self.plugin_port_forward_create(request, cx),
            "portForward.start" => self.plugin_port_forward_start(request, cx),
            "portForward.stop" => self.plugin_port_forward_stop(request, cx),
            "portForward.delete" => self.plugin_port_forward_delete(request, cx),
            _ => request.deny(),
        }
    }

    fn plugin_port_forward_list(&self, request: PluginRequest, cx: &App) {
        let rules: Vec<Json> = self
            .vault_subpages
            .port_forwarding
            .rules
            .iter()
            .take(MAX_RULES)
            .map(|rule| self.summarize_port_forward_rule(rule, None, cx))
            .collect();
        request.respond(Ok(Some(json!({ "rules": rules }))));
    }

    fn plugin_port_forward_create(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let params = &request.args[0];
        let token = params["hostBindingToken"].as_str().unwrap_or_default();
        let Some(host) = self.bound_host(&request, token, true) else {
            request.respond(Err("Bound host no longer exists"));
            return;
        };
        let host_id = host.id.clone();
        let host_label = host.label.clone();

        let bind_address = params
            .get("bindAddress")
            .and_then(Json::as_str)
            .unwrap_or("127.0.0.1")
            .trim()
            .to_ascii_lowercase();
        if !is_loopback_bind(&bind_address) {
            request.respond(Err(
                "Plugin port forwarding bindAddress must be a loopback address (127.0.0.1, ::1, or localhost)",
            ));
            return;
        }
        let Some(label) = params["label"]
            .as_str()
            .filter(|s| !s.is_empty() && s.chars().count() <= 256)
        else {
            request.respond(Err("Invalid port forwarding label"));
            return;
        };
        let rule_type = match params["type"].as_str() {
            Some("local") => ForwardRuleType::Local,
            Some("remote") => ForwardRuleType::Remote,
            Some("dynamic") => ForwardRuleType::Dynamic,
            _ => {
                request.respond(Err("Invalid port forwarding type"));
                return;
            }
        };
        let Some(local_port) = params["localPort"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p >= 1)
        else {
            request.respond(Err("Invalid port forwarding localPort"));
            return;
        };
        let remote_host = params
            .get("remoteHost")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let remote_port = params
            .get("remotePort")
            .and_then(Json::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p >= 1);
        let remote_target = match (rule_type, remote_host, remote_port) {
            (ForwardRuleType::Dynamic, _, _) => None,
            (_, Some(rh), Some(rp)) => Some(format!("{rh}:{rp}")),
            (_, Some(rh), None) => Some(rh.to_owned()),
            _ => None,
        };
        let rule = PortForwardRuleItem {
            id: uuid::Uuid::new_v4().to_string(),
            label: bounded_text(label, 256),
            rule_type,
            host_label,
            host_id: Some(host_id),
            bind_addr: bind_address,
            local_port,
            created_at: chrono::Utc::now().timestamp_millis(),
            remote_target,
            active: false,
            auto_start: false,
        };
        let summary = self.summarize_port_forward_rule(&rule, None, cx);
        self.vault_subpages.port_forwarding.rules.push(rule);
        self.persist_vault();
        cx.notify();
        request.respond(Ok(Some(json!({ "ok": true, "rule": summary }))));
    }

    fn plugin_port_forward_start(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let rule_id = request.args[0]["ruleId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Some(rule_snapshot) = self
            .vault_subpages
            .port_forwarding
            .rules
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
        else {
            request.respond(Ok(Some(
                json!({ "ok": false, "error": "Port forwarding rule not found" }),
            )));
            return;
        };
        if rule_snapshot
            .host_id
            .as_deref()
            .and_then(|id| self.host_by_id(id))
            .is_none()
        {
            request.respond(Ok(Some(
                json!({ "ok": false, "error": "Target host for port forwarding rule not found" }),
            )));
            return;
        }
        if let Some(current) = self.saved_forwards.read(cx).service.rule_state(&rule_id) {
            if current.status == PortForwardStatus::Active {
                let summary =
                    self.summarize_port_forward_rule(&rule_snapshot, Some(&current), cx);
                request.respond(Ok(Some(json!({ "ok": true, "rule": summary }))));
                return;
            }
        }
        match self.begin_forward(&rule_id, cx) {
            ForwardStart::Failed => {
                let latest = self
                    .vault_subpages
                    .port_forwarding
                    .rules
                    .iter()
                    .find(|r| r.id == rule_id)
                    .unwrap_or(&rule_snapshot);
                let summary = self.summarize_port_forward_rule(latest, None, cx);
                let err = summary["error"]
                    .as_str()
                    .unwrap_or("Failed to start port forwarding rule")
                    .to_owned();
                request.respond(Ok(Some(
                    json!({ "ok": false, "rule": summary, "error": err }),
                )));
            }
            ForwardStart::Skipped => {
                let latest = self
                    .vault_subpages
                    .port_forwarding
                    .rules
                    .iter()
                    .find(|r| r.id == rule_id)
                    .unwrap_or(&rule_snapshot);
                let summary = self.summarize_port_forward_rule(latest, None, cx);
                let ok = summary["status"] == "active";
                request.respond(Ok(Some(json!({ "ok": ok, "rule": summary }))));
            }
            ForwardStart::Pending(ready) => {
                let cancel = request.cancellation.clone();
                let waiter = TokioRuntime::handle(cx).spawn(async move {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => StartWaitOutcome::Cancelled,
                        _ = tokio::time::sleep(Duration::from_secs(START_TIMEOUT_SECS)) => StartWaitOutcome::TimedOut,
                        res = ready => match res {
                            Ok(Ok(state)) => StartWaitOutcome::Ready(Ok(state)),
                            Ok(Err(err)) => StartWaitOutcome::Ready(Err(err.to_string())),
                            Err(_) => StartWaitOutcome::Ready(Err("Port forwarding startup aborted".into())),
                        }
                    }
                });
                cx.spawn(async move |this, cx| {
                    let outcome = waiter
                        .await
                        .unwrap_or_else(|_| StartWaitOutcome::Ready(Err("Port forwarding task failed".into())));
                    let _ = this.update(cx, |shell, cx| {
                        let locked = shell.app_locked || shell.app_lock_runtime.read(cx).is_locked();
                        match outcome {
                            StartWaitOutcome::Cancelled => {
                                let _ = shell.saved_forwards.update(cx, |rt, cx| rt.stop(&rule_id, cx));
                                request.deny();
                            }
                            StartWaitOutcome::TimedOut => {
                                let _ = shell.saved_forwards.update(cx, |rt, cx| rt.stop(&rule_id, cx));
                                if locked || request.cancellation.is_cancelled() {
                                    request.deny();
                                    return;
                                }
                                let latest = shell
                                    .vault_subpages
                                    .port_forwarding
                                    .rules
                                    .iter()
                                    .find(|r| r.id == rule_id)
                                    .unwrap_or(&rule_snapshot);
                                let err_state = PortForwardRuntimeState {
                                    rule_id: rule_id.clone(),
                                    generation: 0,
                                    status: PortForwardStatus::Error,
                                    error: Some("Port forwarding start timed out".into()),
                                    bound_port: None,
                                    active_connections: 0,
                                    bytes_sent: 0,
                                    bytes_received: 0,
                                };
                                let summary =
                                    shell.summarize_port_forward_rule(latest, Some(&err_state), cx);
                                request.respond(Ok(Some(json!({
                                    "ok": false,
                                    "rule": summary,
                                    "error": "Port forwarding start timed out",
                                }))));
                            }
                            StartWaitOutcome::Ready(Ok(rt_state)) => {
                                if locked || request.cancellation.is_cancelled() {
                                    let _ = shell.saved_forwards.update(cx, |rt, cx| rt.stop(&rule_id, cx));
                                    request.deny();
                                    return;
                                }
                                LiveSidePanelController::sync_port_forwarding_ui(
                                    &mut shell.vault_subpages.port_forwarding,
                                    std::slice::from_ref(&rt_state),
                                );
                                cx.notify();
                                let latest = shell
                                    .vault_subpages
                                    .port_forwarding
                                    .rules
                                    .iter()
                                    .find(|r| r.id == rule_id)
                                    .unwrap_or(&rule_snapshot);
                                let summary =
                                    shell.summarize_port_forward_rule(latest, Some(&rt_state), cx);
                                request.respond(Ok(Some(json!({ "ok": true, "rule": summary }))));
                            }
                            StartWaitOutcome::Ready(Err(err)) => {
                                if locked || request.cancellation.is_cancelled() {
                                    request.deny();
                                    return;
                                }
                                let err_bounded = bounded_text(&err, 512);
                                let err_state = PortForwardRuntimeState {
                                    rule_id: rule_id.clone(),
                                    generation: 0,
                                    status: PortForwardStatus::Error,
                                    error: Some(err_bounded.clone()),
                                    bound_port: None,
                                    active_connections: 0,
                                    bytes_sent: 0,
                                    bytes_received: 0,
                                };
                                LiveSidePanelController::sync_port_forwarding_ui(
                                    &mut shell.vault_subpages.port_forwarding,
                                    std::slice::from_ref(&err_state),
                                );
                                cx.notify();
                                let latest = shell
                                    .vault_subpages
                                    .port_forwarding
                                    .rules
                                    .iter()
                                    .find(|r| r.id == rule_id)
                                    .unwrap_or(&rule_snapshot);
                                let summary =
                                    shell.summarize_port_forward_rule(latest, Some(&err_state), cx);
                                request.respond(Ok(Some(json!({
                                    "ok": false,
                                    "rule": summary,
                                    "error": err_bounded,
                                }))));
                            }
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn plugin_port_forward_stop(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let rule_id = request.args[0]["ruleId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let Some(rule_snapshot) = self
            .vault_subpages
            .port_forwarding
            .rules
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
        else {
            request.respond(Ok(Some(
                json!({ "ok": false, "error": "Port forwarding rule not found" }),
            )));
            return;
        };
        let wait = self.saved_forwards.update(cx, |rt, cx| rt.stop(&rule_id, cx));
        cx.spawn(async move |this, cx| {
            let stop_res = wait.await;
            let _ = this.update(cx, |shell, cx| {
                if shell.app_locked
                    || shell.app_lock_runtime.read(cx).is_locked()
                    || request.cancellation.is_cancelled()
                {
                    request.deny();
                    return;
                }
                let inactive = PortForwardRuntimeState {
                    rule_id: rule_id.clone(),
                    generation: 0,
                    status: PortForwardStatus::Inactive,
                    error: None,
                    bound_port: None,
                    active_connections: 0,
                    bytes_sent: 0,
                    bytes_received: 0,
                };
                LiveSidePanelController::sync_port_forwarding_ui(
                    &mut shell.vault_subpages.port_forwarding,
                    std::slice::from_ref(&inactive),
                );
                cx.notify();
                let latest = shell
                    .vault_subpages
                    .port_forwarding
                    .rules
                    .iter()
                    .find(|r| r.id == rule_id)
                    .unwrap_or(&rule_snapshot);
                let summary = shell.summarize_port_forward_rule(latest, Some(&inactive), cx);
                match stop_res {
                    Ok(()) => request.respond(Ok(Some(json!({ "ok": true, "rule": summary })))),
                    Err(err) => request.respond(Ok(Some(json!({
                        "ok": false,
                        "rule": summary,
                        "error": bounded_text(&err, 512),
                    })))),
                }
            });
        })
        .detach();
    }

    fn plugin_port_forward_delete(&mut self, request: PluginRequest, cx: &mut Context<Self>) {
        let rule_id = request.args[0]["ruleId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !self
            .vault_subpages
            .port_forwarding
            .rules
            .iter()
            .any(|r| r.id == rule_id)
        {
            request.respond(Ok(Some(
                json!({ "ok": false, "error": "Port forwarding rule not found" }),
            )));
            return;
        }
        let wait = self.saved_forwards.update(cx, |rt, cx| rt.stop(&rule_id, cx));
        cx.spawn(async move |this, cx| {
            let _ = wait.await;
            let _ = this.update(cx, |shell, cx| {
                if shell.app_locked
                    || shell.app_lock_runtime.read(cx).is_locked()
                    || request.cancellation.is_cancelled()
                {
                    request.deny();
                    return;
                }
                shell
                    .vault_subpages
                    .port_forwarding
                    .apply(PortForwardAction::Delete(rule_id.clone()));
                shell.persist_vault();
                cx.notify();
                request.respond(Ok(Some(json!({ "ok": true }))));
            });
        })
        .detach();
    }
}

/// Host-owned localized approval copy for `portForward.*` operations.
/// Never interpolates untrusted plugin labels or addresses into the prompt title.
pub(super) fn approval(locale: &str, method: &str) -> Option<(&'static str, &'static str)> {
    let index = match method {
        "portForward.list" => 0,
        "portForward.create" => 1,
        "portForward.start" => 2,
        "portForward.stop" => 3,
        "portForward.delete" => 4,
        _ => return None,
    };
    let (titles, read_body, manage_body) = match locale {
        "zh-CN" => (
            [
                "允许列出保存的端口转发规则？",
                "允许在已绑定主机上创建端口转发规则？",
                "允许启动一条端口转发隧道？",
                "允许停止一条端口转发隧道？",
                "允许删除一条保存的端口转发规则？",
            ],
            "插件将查看已保存的端口转发规则和状态，不会获得任何主机凭据。",
            "这会创建、启动、停止或删除端口转发隧道，仅允许绑定本地回环地址。",
        ),
        "zh-TW" => (
            [
                "允許列出儲存的連接埠轉發規則？",
                "允許在已綁定主機上建立連接埠轉發規則？",
                "允許啟動一條連接埠轉發通道？",
                "允許停止一條連接埠轉發通道？",
                "允許刪除一條儲存的連接埠轉發規則？",
            ],
            "外掛將檢視已儲存的連接埠轉發規則與狀態，不會取得任何主機憑證。",
            "這會建立、啟動、停止或刪除連接埠轉發通道，僅允許綁定本機回環位址。",
        ),
        "es" => (
            [
                "¿Permitir listar las reglas de reenvío de puertos guardadas?",
                "¿Permitir crear una regla de reenvío de puertos en un servidor vinculado?",
                "¿Permitir iniciar un túnel de reenvío de puertos?",
                "¿Permitir detener un túnel de reenvío de puertos?",
                "¿Permitir eliminar una regla de reenvío de puertos guardada?",
            ],
            "El complemento verá las reglas de reenvío de puertos y su estado sin recibir credenciales del servidor.",
            "Esto crea, inicia, detiene o elimina túneles de reenvío de puertos limitados a direcciones de bucle local.",
        ),
        "ru" => (
            [
                "Разрешить получить список правил переадресации портов?",
                "Разрешить создать правило переадресации портов на привязанном сервере?",
                "Разрешить запустить туннель переадресации портов?",
                "Разрешить остановить туннель переадресации портов?",
                "Разрешить удалить сохранённое правило переадресации портов?",
            ],
            "Плагин увидит сохранённые правила переадресации портов и их статус без доступа к учётным данным.",
            "Это создаёт, запускает, останавливает или удаляет туннели переадресации портов с привязкой только к loopback.",
        ),
        _ => (
            [
                "Allow listing saved port-forwarding rules?",
                "Allow creating a port-forwarding rule on a bound server?",
                "Allow starting a port-forwarding tunnel?",
                "Allow stopping a port-forwarding tunnel?",
                "Allow deleting a saved port-forwarding rule?",
            ],
            "The plugin will inspect saved port-forwarding rules and status without receiving host credentials.",
            "This creates, starts, stops, or deletes port-forwarding tunnels restricted to loopback bind addresses.",
        ),
    };
    Some((titles[index], if index == 0 { read_body } else { manage_body }))
}

#[cfg(test)]
#[path = "port_forward_tests.rs"]
mod tests;
