use super::port_forward::ForwardStart;
use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::side_panel::state::{
    ForwardEditor, ListeningPortRow, SystemManagerPanelState, SystemManagerTab,
};
use crate::chrome::side_panel::system_manager::port_forward_quick::*;
use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};
use crate::ui_bridge::UiInputRegistry;
use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};
use uuid::Uuid;

impl ListeningPortRow {
    pub(crate) fn forward_target(&self) -> QuickForwardPortTarget {
        QuickForwardPortTarget {
            protocol: self.proto.clone(),
            address: self.bind_addr.clone(),
            port: self.port,
            process_name: (!self.process.is_empty()).then(|| self.process.clone()),
        }
    }
}

fn owns_row(system: &SystemManagerPanelState, attempt: Uuid, row: &ListeningPortRow) -> bool {
    system.source_attempt == Some(attempt)
        && system.active_tab == SystemManagerTab::Ports
        && system.can_forward_ports
        && is_forwardable_listening_port(&row.proto, row.port)
        && system.listening_ports.contains(row)
}

fn finish_start(
    system: &mut SystemManagerPanelState,
    current: Option<Uuid>,
    editor: &ForwardEditor,
    local: (&str, u16),
    remote: &str,
    result: &Result<(), String>,
    messages: Messages,
) -> bool {
    if current != Some(editor.attempt) || system.source_attempt != current {
        return false;
    }
    let Some(draft) = system.forward_editor.as_mut().filter(|d| d.id == editor.id) else {
        return false;
    };
    match result {
        Ok(()) => {
            system.forward_editor = None;
            let local = format_copyable_local_endpoint(local.0, local.1);
            let remote = format_host_port(remote, editor.row.port);
            toast_success(messages.format("systemManager.ports.forwardStarted",
                &[("local", &local), ("remote", &remote)]), None);
        }
        Err(error) => {
            draft.busy = false;
            draft.error = Some(error.clone());
        }
    }
    true
}

fn finish_stop(
    system: &mut SystemManagerPanelState,
    current: Option<Uuid>,
    attempt: Uuid,
    id: &str,
    result: Result<(), String>,
    local: (&str, u16),
    messages: Messages,
) -> bool {
    if system.source_attempt != Some(attempt)
        || !system.stopping_ports.remove(id)
        || current != Some(attempt)
        || system.active_tab != SystemManagerTab::Ports
    {
        return false;
    }
    system.action_error = result.err();
    if system.action_error.is_none() {
        let local = format_copyable_local_endpoint(local.0, local.1);
        toast_info(messages.format("systemManager.ports.forwardStopped", &[("local", &local)]), None);
    }
    true
}

#[cfg(test)]
mod forward_receipts;

#[cfg(test)]
mod tests {
    use super::*;

    #[std::prelude::v1::test]
    fn stop_failure_is_inline_only_for_the_pending_rule_and_attempt() {
        let attempt = Uuid::new_v4();
        let mut state = SystemManagerPanelState {
            source_attempt: Some(attempt),
            active_tab: SystemManagerTab::Ports,
            stopping_ports: ["first".into()].into(),
            ..Default::default()
        };
        for (source, id) in [(Uuid::new_v4(), "first"), (attempt, "second")] {
            assert!(!finish_stop(
                &mut state,
                Some(attempt),
                source,
                id,
                Err("stale".into()),
                ("127.0.0.1", 8181), Messages::for_locale("en"),
            ));
            assert!(state.action_error.is_none());
            assert!(state.stopping_ports.contains("first"));
        }
        assert!(finish_stop(
            &mut state,
            Some(attempt),
            attempt,
            "first",
            Err("stop failed".into()),
            ("127.0.0.1", 8181), Messages::for_locale("en"),
        ));
        assert!(state.stopping_ports.is_empty());
        assert_eq!(state.action_error.as_deref(), Some("stop failed"));
        assert!(!finish_stop(
            &mut state,
            Some(attempt),
            attempt,
            "first",
            Ok(()),
            ("127.0.0.1", 8181), Messages::for_locale("en"),
        ));
        assert_eq!(state.action_error.as_deref(), Some("stop failed"));
    }

    #[std::prelude::v1::test]
    fn stale_rows_never_turn_into_a_different_hosts_start_or_stop() {
        let attempt = Uuid::new_v4();
        let row = ListeningPortRow {
            proto: "tcp".into(),
            bind_addr: "127.0.0.1".into(),
            port: 8080,
            process: "echo".into(),
            pid: 42,
            forwarded: false,
        };
        let mut state = SystemManagerPanelState {
            source_attempt: Some(attempt),
            active_tab: SystemManagerTab::Ports,
            can_forward_ports: true,
            listening_ports: vec![row.clone()],
            ..Default::default()
        };
        assert!(owns_row(&state, attempt, &row));
        assert!(!owns_row(&state, Uuid::new_v4(), &row));
        state.listening_ports[0].forwarded = true;
        assert!(!owns_row(&state, attempt, &row));
        state.listening_ports[0].forwarded = false;
        state.listening_ports[0].pid += 1;
        assert!(!owns_row(&state, attempt, &row));
        state.listening_ports[0].pid -= 1;
        state.active_tab = SystemManagerTab::Processes;
        assert!(!owns_row(&state, attempt, &row));
    }
}

impl NetcattyShell {
    fn system_port_host(&self, cx: &App) -> Option<String> {
        let sid = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)?;
        self.workspace_controller
            .sessions
            .get_session(&sid)?
            .read(cx)
            .host_id
            .clone()
            .or_else(|| self.active_work_tab().and_then(|t| t.host_id.clone()))
    }

    fn system_port_rules(&self, cx: &App) -> Vec<QuickForwardRuleSnapshot> {
        let runtime = self.saved_forwards.read(cx);
        self.vault_runtime
            .iter()
            .flat_map(|v| &v.payload().port_forwarding_rules)
            .map(|rule| {
                let live = runtime.service.rule_state(&rule.id);
                let status = match live.as_ref().map(|s| s.status) {
                    Some(PortForwardStatus::Active) => QuickForwardRuleStatus::Active,
                    Some(PortForwardStatus::Connecting | PortForwardStatus::Reconnecting) => {
                        QuickForwardRuleStatus::Connecting
                    }
                    _ if runtime.is_stopping(&rule.id) => QuickForwardRuleStatus::Connecting,
                    _ => QuickForwardRuleStatus::Inactive,
                };
                let mut snapshot = QuickForwardRuleSnapshot::from_domain_rule(rule, status);
                snapshot.local_port = live.and_then(|s| s.bound_port).unwrap_or(rule.local_port);
                snapshot
            })
            .collect()
    }

    pub(super) fn update_system_port_endpoints(&mut self, cx: &App) {
        let rules = self.system_port_rules(cx);
        let host = self.system_port_host(cx);
        let state = &mut self.side_panel_state.system;
        state.port_endpoints.clear();
        for row in &mut state.listening_ports {
            let endpoint =
                listening_port_endpoint(&row.forward_target(), host.as_deref(), &rules, &[]);
            row.forwarded = endpoint.is_some();
            if let Some(endpoint) = endpoint {
                state.port_endpoints.insert(
                    (row.proto.clone(), row.bind_addr.clone(), row.port),
                    endpoint,
                );
            }
        }
    }

    pub(super) fn select_system_port(
        &mut self,
        attempt: Option<Uuid>,
        row: &ListeningPortRow,
        stop: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(attempt) = attempt.filter(|a| self.system_attempt(cx) == Some(*a)) else {
            return;
        };
        let system = &self.side_panel_state.system;
        if !owns_row(system, attempt, row) || system.forward_editor.is_some() {
            return;
        }
        let Some(host_id) = self.system_port_host(cx) else {
            return;
        };
        let target = row.forward_target();
        let rules = self.system_port_rules(cx);
        let matching = match_listening_port_forward_rules(&target, Some(&host_id), &rules);
        if row.forwarded != stop.is_some()
            || matching.primary_active_rule.as_ref().map(|r| r.id.as_str()) != stop
            || system
                .starting_ports
                .contains(&quick_listener_id(&host_id, &target))
        {
            return;
        }
        if let Some(rule) = matching.primary_active_rule {
            if self.saved_forwards.read(cx).is_stopping(&rule.id)
                || !self
                    .side_panel_state
                    .system
                    .stopping_ports
                    .insert(rule.id.clone())
            {
                return;
            }
            let wait = self
                .saved_forwards
                .update(cx, |runtime, cx| runtime.stop(&rule.id, cx));
            self.side_panel_state.system.action_error = None;
            cx.spawn(async move |this, cx| {
                let result = wait.await;
                let _ = this.update(cx, |s, cx| {
                    let current = s.system_attempt(cx);
                    if !finish_stop(
                        &mut s.side_panel_state.system,
                        current,
                        attempt,
                        &rule.id,
                        result,
                        (&rule.bind_address, rule.local_port),
                        Messages::current(cx),
                    ) {
                        return;
                    }
                    s.update_system_port_endpoints(cx);
                    cx.notify();
                });
            })
            .detach();
        } else {
            let Some(host) = self.host_by_id(&host_id) else {
                return;
            };
            let host_label = if host.label.is_empty() {
                host.hostname.clone()
            } else {
                host.label.clone()
            };
            let (local, bind) = matching
                .reusable_inactive_rule
                .map(|r| (r.local_port, r.bind_address))
                .unwrap_or_else(|| {
                    (
                        suggest_quick_forward_local_port(row.port, &rules),
                        DEFAULT_QUICK_FORWARD_BIND_ADDRESS.into(),
                    )
                });
            UiInputRegistry::remove_prefix(self.input_owner, "sp.sys.forward.", cx);
            self.side_panel_state.system.action_error = None;
            self.side_panel_state.system.forward_editor = Some(ForwardEditor {
                id: Uuid::new_v4(),
                attempt,
                host_id,
                host_label,
                row: row.clone(),
                local,
                bind,
                busy: false,
                error: None,
                validation: None,
            });
        }
        cx.notify();
    }

    pub(super) fn submit_system_port(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let system = &self.side_panel_state.system;
        let Some(editor) = system
            .forward_editor
            .clone()
            .filter(|e| e.id == id && !e.busy)
        else {
            return;
        };
        let m = Messages::current(cx);
        let failed = m.text("systemManager.ports.forwardFailed");
        let target = editor.row.forward_target();
        let host_id = &editor.host_id;
        let key = quick_listener_id(host_id, &target);
        let rules = self.system_port_rules(cx);
        if self.system_attempt(cx) != Some(editor.attempt)
            || self.system_port_host(cx).as_ref() != Some(host_id)
            || !owns_row(system, editor.attempt, &editor.row)
            || system.starting_ports.contains(&key)
            || match_listening_port_forward_rules(&target, Some(host_id), &rules)
                .primary_active_rule
                .is_some()
        {
            self.side_panel_state.system.forward_editor = None;
            self.side_panel_state.system.action_error = Some(failed.into());
            cx.notify();
            return;
        }
        let port = UiInputRegistry::value(self.input_owner, "sp.sys.forward.port", cx);
        let address = UiInputRegistry::value(self.input_owner, "sp.sys.forward.bind", cx);
        let (local, bind) = match validate_quick_forward_input(&port, &address, &rules, None) {
            Ok(value) => value,
            Err(error) => {
                let message = match error {
                    QuickForwardValidationError::InvalidPort => {
                        m.text("systemManager.ports.forwardInvalidPort").into()
                    }
                    QuickForwardValidationError::InvalidBindAddress => m
                        .text("systemManager.ports.forwardInvalidBindAddress")
                        .into(),
                    QuickForwardValidationError::LocalPortInUse { conflict_label } => m.format(
                        "systemManager.ports.forwardPortInUse",
                        &[("port", port.trim()), ("label", &conflict_label)],
                    ),
                };
                self.side_panel_state
                    .system
                    .forward_editor
                    .as_mut()
                    .unwrap()
                    .validation = Some(message);
                cx.notify();
                return;
            }
        };
        let remote = resolve_forward_remote_host(&target.protocol, &target.address);
        let existing =
            find_exact_reusable_forward_rule(&rules, host_id, &remote, target.port, local, &bind);
        let (launch, new_rule) = if let Some(rule) = existing {
            (self.begin_forward(&rule.id, cx), None)
        } else {
            let item = PortForwardRuleItem {
                id: Uuid::new_v4().to_string(),
                label: build_quick_forward_rule_label(
                    Some(&editor.host_label),
                    &target,
                    local,
                    &remote,
                ),
                rule_type: ForwardRuleType::Local,
                host_label: editor.host_label.clone(),
                host_id: Some(host_id.clone()),
                bind_addr: bind.clone(),
                local_port: local,
                created_at: chrono::Utc::now().timestamp_millis(),
                remote_target: Some(format!("{remote}:{}", target.port)),
                active: false,
                auto_start: false,
            };
            let launch = match self
                .host_by_id(host_id)
                .and_then(|host| self.forward_host_config(host))
            {
                Some(cfg) => self.launch_saved_forward(
                    host_id,
                    LiveSidePanelController::to_transport_rule(&item),
                    cfg,
                    cx,
                ),
                None => ForwardStart::Failed,
            };
            (launch, Some(item))
        };
        let state = &mut self.side_panel_state.system;
        let draft = state.forward_editor.as_mut().unwrap();
        draft.validation = None;
        let ForwardStart::Pending(ready) = launch else {
            draft.error = Some(failed.into());
            cx.notify();
            return;
        };
        draft.busy = true;
        draft.error = None;
        state.starting_ports.insert(key.clone());
        cx.notify();
        let runtime = self.saved_forwards.clone();
        cx.spawn(async move |this, cx| {
            let result = ready
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let cleanup = new_rule.as_ref().map(|item| item.id.clone());
            let started = this
                .update(cx, |s, cx| {
                    s.side_panel_state.system.starting_ports.remove(&key);
                    let result = result.and_then(|live| {
                        if live.status != PortForwardStatus::Active || runtime != s.saved_forwards {
                            return Err(failed.into());
                        }
                        if let Some(item) = new_rule {
                            s.remember_system_port(item, &live, failed)?;
                        }
                        Ok(())
                    });
                    let current = s.system_attempt(cx);
                    if finish_start(&mut s.side_panel_state.system, current, &editor,
                        (&bind, local), &remote, &result, m) {
                        s.update_system_port_endpoints(cx);
                    }
                    cx.notify();
                    result.is_ok()
                })
                .unwrap_or(false);
            if let Some(id) = cleanup.filter(|_| !started) {
                let wait = runtime.update(cx, |rt, cx| rt.stop(&id, cx));
                let _ = wait.await;
            }
        })
        .detach();
    }

    fn remember_system_port(
        &mut self,
        item: PortForwardRuleItem,
        live: &PortForwardRuntimeState,
        failed: &str,
    ) -> Result<(), String> {
        use netcatty_domain::models::{PortForwardRule, PortForwardType};
        let vault = self.vault_runtime.as_mut().ok_or(failed)?;
        if item
            .host_id
            .as_deref()
            .and_then(|id| vault.find_domain_host(id))
            .is_none()
        {
            return Err(failed.into());
        }
        let transport = LiveSidePanelController::to_transport_rule(&item);
        let now = chrono::Utc::now().timestamp_millis();
        vault
            .save_quick_forward(PortForwardRule {
                id: transport.id,
                label: transport.label,
                kind: PortForwardType::Local,
                bind_address: transport.bind_address,
                local_port: transport.local_port,
                remote_host: transport.remote_host,
                remote_port: transport.remote_port,
                host_id: item.host_id.clone(),
                order: None,
                auto_start: Some(false),
                auto_reconnect: Some(false),
                status: Default::default(),
                error: None,
                created_at: item.created_at,
                last_used_at: Some(now),
                extras: Default::default(),
            })
            .map_err(|e| e.to_string())?;
        let ui = &mut self.vault_subpages.port_forwarding;
        ui.rules.push(item);
        LiveSidePanelController::sync_port_forwarding_ui(ui, std::slice::from_ref(live));
        Ok(())
    }
}
