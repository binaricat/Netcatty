use super::*;
mod stop;
use crate::chrome::vault::port_forwarding::PF_FORM_PREFIX;
use netcatty_domain::host_tree::forward_autostart;
#[cfg(all(test, feature = "ui-tests"))]
mod autostart_tests;
use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};

pub(super) enum ForwardStart {
    Skipped,
    Failed,
    Pending(tokio::sync::oneshot::Receiver<Result<PortForwardRuntimeState, netcatty_transport::types::TransportError>>),
}

impl NetcattyShell {
    pub(super) fn start_saved_forwards(&mut self, cx: &mut Context<Self>) {
        if crate::upgrade_pending() || self.app_locked || !self.forward_autostart_pending {
            return;
        }
        self.forward_autostart_pending = false;
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        if crate::upgrade_startup::probe::event("forwards") { return; }
        let ids = self
            .vault_subpages
            .port_forwarding
            .rules
            .iter()
            .filter(|r| r.auto_start)
            .map(|r| r.id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.begin_forward_rule(&id, true, cx);
        }
    }

    pub(super) fn refresh_forward_hosts(&mut self) {
        let hosts = self
            .groups
            .iter()
            .flat_map(|g| &g.hosts)
            .chain(&self.ungrouped_hosts)
            .filter(|h| !matches!(h.protocol, HostProtocol::Serial | HostProtocol::Local | HostProtocol::Plugin))
            .collect::<Vec<_>>();
        let mut label_counts = std::collections::HashMap::new();
        for host in &hosts {
            *label_counts.entry(host.label.as_str()).or_insert(0usize) += 1;
        }
        self.vault_subpages.port_forwarding.hosts = hosts.iter()
            .map(|h| {
                let label = if label_counts[h.label.as_str()] > 1
                {
                    format!("{} · {}@{}:{}", h.label, h.username, h.hostname, h.port)
                } else {
                    h.label.clone()
                };
                (h.id.clone(), label)
            })
            .collect();
    }

    pub(super) fn execute_port_action(
        &mut self,
        action: &PortForwardAction,
        cx: &mut Context<Self>,
    ) -> bool {
        use PortForwardAction::*;
        let state = &mut self.vault_subpages.port_forwarding;
        // Both the card and its context menu dispatch ToggleRule. Electron
        // blocks individual start/stop even on rows excluded from the batch.
        if !state.bulk_pending.is_empty() && matches!(action, StartAll | StopAll | ToggleRule(_)) {
            return true;
        }
        if matches!(action, ToggleRule(id) if state.pending(id)) {
            return true;
        }
        match action {
            PreferForm(_) | ToggleListMode | SelectView(_) => {
                state.apply(action.clone());
                if let Some(settings) = self.settings_runtime.as_mut() {
                    let prefer = state.prefer_form;
                    let list = state.list_mode;
                    if let Err(err) = settings.update_settings(|s| {
                        s.extras
                            .insert("netcatty_pf_prefer_form_mode_v1".into(), prefer.into());
                        s.extras.insert(
                            "netcatty_pf_view_mode_v1".into(),
                            (if list { "list" } else { "grid" }).into(),
                        );
                    }) {
                        state.form_error = Some(err.to_string());
                    }
                }
            }
            ToggleRule(id) => {
                state.new_menu_open = false;
                if state.stoppable(id) {
                    let current = self.saved_forwards.read(cx).service.rule_state(id);
                    if current.as_ref().map(|s| s.generation) != state.live.get(id).map(|s| s.generation) {
                        return true;
                    }
                    self.stop_forward(id, false, cx)
                } else {
                    self.start_forward(id, cx)
                }
            }
            StartAll | StopAll => {
                state.new_menu_open = false;
                let start = matches!(action, StartAll);
                // Start-all must not override the backoff of unrelated reconnects.
                let mut ids = state
                    .rules
                    .iter()
                    .filter(|r| state.stoppable(&r.id) != start)
                    .map(|r| r.id.clone())
                    .collect::<Vec<_>>();
                if !start {
                    // A different window can remove a rule while its listener is still live.
                    ids.extend(state.live.keys().filter(|id| state.stoppable(id)
                        && !state.rules.iter().any(|rule| &rule.id == *id)).cloned());
                }
                if ids.is_empty() {
                    return true;
                }
                state.bulk_pending = ids.iter().cloned().collect();
                if start {
                    self.start_forward_batch(ids, cx);
                } else {
                    let result = self.saved_forwards.update(cx, |runtime, cx| runtime.stop_batch(ids, cx));
                    cx.spawn(async move |shell, cx| {
                        let (succeeded, failed) = result.await;
                        let _ = shell.update(cx, |s, cx| {
                            Self::show_forward_batch_result(false, succeeded, failed, cx);
                            s.vault_subpages.port_forwarding.bulk_pending.clear();
                            cx.notify();
                        });
                    }).detach();
                }
            }
            Delete(id) => {
                state.deleting = true;
                self.stop_forward(id, true, cx);
            }
            SaveDraftWith { auto_reconnect, .. } => {
                let old = state
                    .editing_id
                    .as_ref()
                    .and_then(|id| state.rules.iter().find(|r| r.id == *id))
                    .cloned();
                state.apply(action.clone());
                if state.form_error.is_some() {
                    return true;
                }
                UiInputRegistry::remove_prefix(self.input_owner, PF_FORM_PREFIX, cx);
                if let Some(old) = old {
                    let changed = state
                        .rules
                        .iter()
                        .find(|r| r.id == old.id)
                        .is_some_and(|new| {
                            new.host_id != old.host_id
                                || new.rule_type != old.rule_type
                                || new.bind_addr != old.bind_addr
                                || new.local_port != old.local_port
                                || new.remote_target != old.remote_target
                        });
                    if changed && state.stoppable(&old.id) {
                        self.stop_forward(&old.id, false, cx);
                    } else if !changed {
                        self.saved_forwards.read(cx).service.set_auto_reconnect(&old.id, *auto_reconnect);
                    }
                }
                self.persist_vault();
            }
            Duplicate(id) => {
                if state.rules.iter().any(|r| r.id == *id) {
                    state.apply(action.clone());
                    self.persist_vault();
                }
            }
            ToggleFromMenu(id, generation, stop) => {
                state.rule_menu = None;
                // A menu opened for an older listener must never operate on its replacement.
                if !state.pending(id) && state.rules.iter().any(|r| r.id == *id)
                    && state.stoppable(id) == *stop
                    && state.live.get(id).map(|r| r.generation) == *generation
                    && self.saved_forwards.read(cx).service.rule_state(id).map(|r| r.generation) == *generation
                {
                    self.execute_port_action(&ToggleRule(id.clone()), cx);
                }
            }
            // Only a drag still needs the generic subpage save. Opening a menu
            // or editing a draft must not materialize missing rule ranks.
            MoveRule { .. } => return false,
            _ => state.apply(action.clone()),
        }
        true
    }

    pub(super) fn recover_port_forwards_on_network_restore(&self, cx: &App) {
        self.saved_forwards.read(cx).service.network_restored();
        if let Some(sp) = self.sidepanel_controller.as_ref() {
            sp.port_forward_service().network_restored();
        }
    }

    pub(super) fn nudge_reconnecting_port_forwards(&self, cx: &App) {
        self.saved_forwards.read(cx).service.nudge_reconnecting();
        if let Some(sp) = self.sidepanel_controller.as_ref() {
            sp.port_forward_service().nudge_reconnecting();
        }
    }

    fn set_forward_phase(
        &mut self,
        id: &str,
        status: PortForwardStatus,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = PortForwardRuntimeState {
            rule_id: id.to_owned(),
            generation: 0,
            status,
            error,
            bound_port: None,
            active_connections: 0,
            bytes_sent: 0,
            bytes_received: 0,
        };
        LiveSidePanelController::sync_port_forwarding_ui(&mut self.vault_subpages.port_forwarding, std::slice::from_ref(&state));
        self.saved_forwards.update(cx, |runtime, cx| runtime.publish(state, cx));
    }

    fn show_forward_batch_result(start: bool, succeeded: usize, failed: usize, cx: &App) {
        let messages = crate::chrome::i18n::Messages::current(cx);
        let key = match (start, failed != 0, succeeded != 0) {
            (true, false, _) => "pf.toast.startAll.success",
            (false, false, _) => "pf.toast.stopAll.success",
            (true, true, false) => "pf.toast.startAll.failed",
            (false, true, false) => "pf.toast.stopAll.failed",
            (true, true, true) => "pf.toast.startAll.partial",
            (false, true, true) => "pf.toast.stopAll.partial",
        };
        let message = messages.format(
            key,
            &[
                ("count", &(succeeded + failed).to_string()),
                ("started", &succeeded.to_string()),
                ("stopped", &succeeded.to_string()),
                ("failed", &failed.to_string()),
            ],
        );
        if failed == 0 {
            toast_success(message, None);
        } else if succeeded == 0 {
            toast_error(message, None);
        } else {
            crate::chrome::overlays::toast_warning(message, None);
        }
    }

    fn start_forward_batch(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut succeeded = 0;
            let mut failed = 0;
            for id in ids {
                let Ok(start) = this.update(cx, |s, cx| {
                    let start = s.begin_forward(&id, cx);
                    cx.notify();
                    start
                }) else {
                    return;
                };
                match start {
                    ForwardStart::Skipped => continue,
                    ForwardStart::Failed => failed += 1,
                    ForwardStart::Pending(ready) => {
                        if matches!(ready.await, Ok(Ok(_))) {
                            succeeded += 1;
                        } else {
                            failed += 1;
                        }
                    }
                }
            }
            let _ = this.update(cx, |s, cx| {
                Self::show_forward_batch_result(true, succeeded, failed, cx);
                s.vault_subpages.port_forwarding.bulk_pending.clear();
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn start_forward(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(rule) = self.vault_subpages.port_forwarding.rules.iter().find(|r| r.id == id) else { return };
        let title = crate::chrome::i18n::Messages::current(cx)
            .format("pf.toast.titleWithLabel", &[("label", rule.label.as_str())]);
        let ready = match self.begin_forward(id, cx) {
            ForwardStart::Skipped => return,
            ForwardStart::Failed => {
                if let Some(error) = self.vault_subpages.port_forwarding.live.get(id).and_then(|s| s.error.clone()) {
                    toast_error(error, Some(title));
                }
                return;
            }
            ForwardStart::Pending(ready) => ready,
        };
        let state = &mut self.vault_subpages.port_forwarding;
        let Some(generation) = state.live.get(id).map(|s| s.generation) else { return };
        let id = id.to_owned();
        state.pending_start.insert(id.clone(), generation);
        cx.spawn(async move |this, cx| {
            // Only the initiating window reports the one-shot startup result.
            // Runtime events can repeat the same failure across every window.
            let error = match ready.await {
                Ok(Err(netcatty_transport::types::TransportError::Cancelled)) => None,
                Ok(Err(error)) => Some(error.to_string()),
                _ => None,
            };
            let _ = this.update(cx, |shell, cx| {
                let state = &mut shell.vault_subpages.port_forwarding;
                if state.pending_start.get(&id) == Some(&generation) {
                    state.pending_start.remove(&id);
                    if state.live.get(&id).is_some_and(|s| s.generation == generation)
                        && !state.pending_stop.contains_key(&id)
                        && state.rules.iter().any(|r| r.id == id)
                    {
                        if let Some(error) = error {
                            toast_error(error, Some(title));
                        }
                    }
                    cx.notify();
                }
            });
        }).detach();
    }

    pub(super) fn forward_host_config(&self, host: &HostEntry) -> Option<SshConnectConfig> {
        // A tunnel uses the host's SSH endpoint even when its preferred
        // terminal is Mosh or ET. Do not launch either shell transport here.
        let mut target = host.clone();
        if matches!(target.protocol, HostProtocol::Mosh | HostProtocol::Et) {
            target.protocol = HostProtocol::Ssh;
        }
        let password = self.quick_session_password("", &target.id);
        let TerminalLaunchSpec::Ssh(mut config) = self.terminal_launch_for_host("", &target, password)? else {
            return None;
        };
        if let Some(settings) = &self.settings_runtime {
            crate::runtime::terminal_runtime::environment::apply_verify_host_keys(
                &mut config, settings.settings().terminal_settings.verify_host_keys,
            );
        }
        Some(config)
    }

    pub(super) fn begin_forward(&mut self, id: &str, cx: &mut Context<Self>) -> ForwardStart {
        self.begin_forward_rule(id, false, cx)
    }

    fn begin_forward_rule(&mut self, id: &str, automatic: bool, cx: &mut Context<Self>) -> ForwardStart {
        let state = &self.vault_subpages.port_forwarding;
        let runtime = self.saved_forwards.read(cx);
        if state.stoppable(id) || runtime.is_stopping(id) || runtime.service.rule_state(id).is_some_and(|r| {
            matches!(r.status, PortForwardStatus::Connecting | PortForwardStatus::Reconnecting | PortForwardStatus::Active)
        }) {
            return ForwardStart::Skipped;
        }
        let Some(item) = state.rules.iter().find(|r| r.id == id) else {
            return ForwardStart::Skipped;
        };
        if let Some(reason) = item.host_id.as_deref().and_then(|id| self.host_execution_error("", id)) {
            self.set_forward_phase(id, PortForwardStatus::Error, Some(reason.into()), cx);
            return ForwardStart::Failed;
        }
        if automatic {
            let check = forward_autostart::check(item.host_id.as_deref(), self.vault_runtime.as_ref().map(|v| v.payload()));
            if let Err(reason) = check {
                self.set_forward_phase(id, PortForwardStatus::Error, Some(reason.into()), cx);
                return ForwardStart::Failed;
            }
        }
        if item.rule_type != crate::chrome::vault::port_forwarding::ForwardRuleType::Dynamic {
            let (host, port) = item.destination();
            if host.is_none_or(|value| value.trim().is_empty()) || port.unwrap_or(0) == 0 {
                self.set_forward_phase(
                    id,
                    PortForwardStatus::Error,
                    Some("Enter the destination address and a port from 1 to 65535.".into()),
                    cx,
                );
                return ForwardStart::Failed;
            }
        }
        let mut rule = LiveSidePanelController::to_transport_rule(item);
        rule.auto_reconnect = state
            .rule_auto_reconnect
            .get(id)
            .copied()
            .unwrap_or(item.auto_start);
        let Some(host) = item.host_id.as_deref().and_then(|id| self.host_by_id(id)) else {
            self.set_forward_phase(
                id,
                PortForwardStatus::Error,
                Some(
                    crate::chrome::i18n::Messages::current(cx)
                        .text("pf.error.hostNotFound")
                        .into(),
                ),
                cx,
            );
            return ForwardStart::Failed;
        };
        let Some(cfg) = self.forward_host_config(host) else {
            self.set_forward_phase(
                id,
                PortForwardStatus::Error,
                Some("Unable to resolve the SSH host or its jump hosts.".into()),
                cx,
            );
            return ForwardStart::Failed;
        };
        let host_id = host.id.clone();
        self.launch_saved_forward(&host_id, rule, cfg, cx)
    }

    pub(super) fn launch_saved_forward(
        &mut self,
        host_id: &str,
        rule: netcatty_transport::types::PortForwardRule,
        cfg: SshConnectConfig,
        cx: &mut Context<Self>,
    ) -> ForwardStart {
        let service = self.saved_forwards.read(cx).service.clone();
        let existing = self
            .workspace_controller
            .sessions
            .reusable_sftp_connection(host_id, &cfg, cx);
        let (tx, rx) = async_channel::unbounded();
        let (ui_tx, ui_rx) = async_channel::unbounded();
        let rt = TokioRuntime::handle(cx);
        rt.spawn(crate::runtime::sftp_runtime::forward_ssh_challenges(
            rx,
            ui_tx,
            SftpPaneSide::Left,
            host_id.to_owned(),
        ));
        let ready = {
            let _entered = rt.enter();
            // Registration is synchronous so an immediate Stop can cancel the SSH handshake.
            service.begin_interactive_with_store(&rule, &cfg, existing, tx, self.trusted_host_keys.clone())
        };
        if let Some(state) = service.rule_state(&rule.id) {
            LiveSidePanelController::sync_port_forwarding_ui(&mut self.vault_subpages.port_forwarding, std::slice::from_ref(&state));
            self.saved_forwards.update(cx, |runtime, cx| runtime.publish(state, cx));
        }
        cx.spawn(async move |this, cx| {
            while let Ok(event) = ui_rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if let crate::runtime::sftp_runtime::SftpRuntimeEvent::StatusBanner(
                            message,
                        ) = &event
                        {
                            toast_info(message.clone(), None);
                        }
                        LiveSftpController::apply_runtime_event(s.port_auth.state_mut(), event);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        ForwardStart::Pending(ready)
    }

    pub(super) fn stop_forward(&mut self, id: &str, delete: bool, cx: &mut Context<Self>) {
        let expected = self.vault_subpages.port_forwarding.live.get(id).map(|state| state.generation);
        if let Some((generation, pending_delete)) = self.stopping_forwards.get_mut(id) {
            if *generation == expected {
                *pending_delete |= delete;
                return;
            }
            let state = &mut self.vault_subpages.port_forwarding;
            if *pending_delete && !delete && state.delete_target.as_deref() == Some(id) {
                state.deleting = false;
                state.delete_target = None;
            }
        }
        self.stopping_forwards.insert(id.to_owned(), (expected, delete));
        self.vault_subpages.port_forwarding.pending_stop.insert(id.to_owned(), expected);
        let wait = self.saved_forwards.update(cx, |runtime, cx| runtime.stop(id, cx));
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = wait.await;
            let _ = this.update(cx, |s, cx| s.finish_forward_stop(id, expected, result, cx));
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::runtime::vault_runtime::domain_host_to_ui;
    use crate::shell::ui_test_support::{click, scroll_click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{Host, HostAuthMethod};
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn late_delete_completion_preserves_restarted_forward() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        let id = "saved".to_owned();
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let state = &mut s.vault_subpages.port_forwarding;
            state.live.insert(id.clone(), PortForwardRuntimeState {
                rule_id: id.clone(), generation: 1, status: PortForwardStatus::Inactive,
                error: None, bound_port: None, active_connections: 0, bytes_sent: 0, bytes_received: 0,
            });
            state.apply(PortForwardAction::RequestDelete(id.clone()));
            s.execute_port_action(&PortForwardAction::Delete(id.clone()), cx);
            // Another window restarts the listener before the pending UI callback runs.
            let next = s.vault_subpages.port_forwarding.live.get_mut(&id).unwrap();
            next.generation = 2;
            next.status = PortForwardStatus::Active;
        }));
        wait(&mut ui, &shell, "delete completion", |s| !s.stopping_forwards.contains_key(&id));
        ui.read(|cx| {
            let state = &shell.read(cx).vault_subpages.port_forwarding;
            assert_eq!(state.live[&id].generation, 2);
            assert_eq!(state.live[&id].status, PortForwardStatus::Active);
            assert!(!state.deleting && state.delete_target.is_none());
        });
    }

    fn wait(
        ui: &mut VisualTestContext,
        shell: &Entity<NetcattyShell>,
        stage: &str,
        test: impl Fn(&NetcattyShell) -> bool,
    ) {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            if ui.update(|w, cx| {
                w.render_frame(cx);
                test(shell.read(cx))
            }) {
                return;
            }
            if start.elapsed() > Duration::from_secs(12) {
                let diagnostic = ui.update(|_, cx| {
                    let s = shell.read(cx);
                    format!(
                        "rules={:?}, modal={:?}, draft error={:?}",
                        s.vault_subpages.port_forwarding.live,
                        s.port_auth.visible_modal(),
                        s.vault_subpages.port_forwarding.form_error
                    )
                });
                panic!("{stage}: {diagnostic}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[::core::prelude::v1::test]
    #[ignore = "requires disposable OpenSSH on 127.0.0.1:22222 with local forwarding enabled"]
    fn port_forward_window_creates_rule_checks_host_key_retries_bind_and_transports_real_bytes() {
        let keyfile = std::env::var("NETCATTY_SSH_TEST_KEY").expect("SSH fixture key");
        let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").expect("SSH fixture password");
        let root = std::env::temp_dir().join(format!("netcatty-pf-ui-{}", uuid::Uuid::new_v4()));
        let (_app, shell, mut ui) = window(&root);
        let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = occupied.local_addr().unwrap().port();
        ui.update(|w,cx|{shell.update(cx,|s,cx|{
            let key=serde_json::from_value(serde_json::json!({"id":"lab-key","label":"Lab key","type":"ED25519","privateKey":"","filePath":keyfile,"created":0,"source":"reference","category":"key"})).unwrap();
            let bad=Host{id:"bad-relay".into(),label:"Relay".into(),hostname:"127.0.0.1".into(),port:Some(1),..Default::default()};
            let good=Host{id:"lab-relay".into(),label:"Relay".into(),hostname:"127.0.0.1".into(),port:Some(22222),username:"testuser".into(),auth_method:Some(HostAuthMethod::Key),identity_file_id:Some("lab-key".into()),..Default::default()};
            s.insert_host_in_group(domain_host_to_ui(&bad),"");s.insert_host_in_group(domain_host_to_ui(&good),"");
            let vault=s.vault_runtime.as_mut().unwrap();let mut payload=vault.payload().clone();
            payload.hosts.extend([bad,good]);payload.keys.push(key);vault.replace_payload(payload).unwrap();
            s.vault_nav_section=VaultNavSection::PortForwarding;cx.notify();
        });w.render_frame(cx);});
        click(&mut ui, "pf-new-rule");
        click(&mut ui, "pf-menu-Local");
        click(&mut ui, "pf-wizard-skip");
        click(&mut ui, "pf-aside-save");
        assert!(ui.update(|_, cx| shell
            .read(cx)
            .vault_subpages
            .port_forwarding
            .rules
            .is_empty()));
        scroll_click(&mut ui, "pf-select-host");
        click(&mut ui, "vault-choose-host-lab-relay");
        ui.update(|w, cx| {
            let rev = shell.read(cx).vault_subpages.port_forwarding.form_rev;
            for (key, value) in [
                ("label", "SSH lab".into()),
                ("local_port", port.to_string()),
                ("remote_port", "22".into()),
                ("remote_host", "127.0.0.1".into()),
            ] {
                UiInputRegistry::set_value(&format!("vault.pf.form.{rev}.{key}"), &value, w, cx);
            }
            w.render_frame(cx);
        });
        click(&mut ui, "pf-aside-save");
        let id = ui.update(|_, cx| {
            let s = shell.read(cx);
            let rule = &s.vault_subpages.port_forwarding.rules[0];
            assert_eq!(rule.host_id.as_deref(), Some("lab-relay"));
            assert_eq!(rule.label, "SSH lab");
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .port_forwarding_rules[0]
                    .host_id
                    .as_deref(),
                Some("lab-relay")
            );
            rule.id.clone()
        });
        let toggle: &'static str = Box::leak(format!("pf-toggle-{id}").into_boxed_str());
        click(&mut ui, toggle);
        wait(&mut ui, &shell, "host key before any listening", |s| {
            matches!(
                s.port_auth.visible_modal(),
                Some(SftpModalState::HostKeyVerification { .. })
            )
        });
        assert!(ui.read(|cx| shell.read(cx).vault_subpages.port_forwarding.pending(&id)));
        click(&mut ui, "sftp-host-key-reject");
        wait(&mut ui, &shell, "rejection", |s| {
            s.vault_subpages.port_forwarding.live[&id].status == PortForwardStatus::Error
        });
        assert!(ui.update(|_, cx| shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .payload()
            .known_hosts
            .is_empty()));
        click(&mut ui, toggle);
        wait(&mut ui, &shell, "retry asks about untrusted key", |s| {
            s.port_auth.visible_modal().is_some()
        });
        click(&mut ui, "sftp-host-key-save");
        wait(&mut ui, &shell, "bind collision", |s| {
            !s.vault_subpages.port_forwarding.pending_start.contains_key(&id) &&
            s.vault_subpages.port_forwarding.live[&id].status == PortForwardStatus::Error
                && !s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .known_hosts
                    .is_empty()
        });
        ui.read(|cx| {
            let pf = &shell.read(cx).vault_subpages.port_forwarding;
            let label = pf.rules.iter().find(|r| r.id == id).unwrap().label.as_str();
            let title = crate::chrome::i18n::Messages::current(cx).format("pf.toast.titleWithLabel", &[("label", label)]);
            let message = pf.live[&id].error.as_deref().unwrap();
            let alerts = crate::chrome::overlays::ToastHub::global().snapshot();
            assert_eq!(alerts.iter().filter(|t| t.title.as_deref() == Some(title.as_str()) && t.message == message).count(), 1);
        });
        assert!(ui.update(
            |_, cx| shell.read(cx).vault_subpages.port_forwarding.live[&id]
                .error
                .as_ref()
                .unwrap()
                .to_ascii_lowercase()
                .contains("address already in use")
        ));
        drop(occupied);
        click(&mut ui, toggle);
        wait(&mut ui, &shell, "serving", |s| {
            s.vault_subpages.port_forwarding.live[&id].status == PortForwardStatus::Active
        });
        assert!(!ui.read(|cx| shell.read(cx).vault_subpages.port_forwarding.pending(&id)));
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut bytes = [0; 4];
        stream.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"SSH-");
        drop(stream);
        // A label edit must keep the running tunnel. A different endpoint
        // must be committed only after the previous listener has closed.
        let mut update = |args| {
            let rx = ui.read(|cx| shell.read(cx).catalog_tool_request("portforward_rules_update", args));
            crate::shell::ui_test_support::wait(&mut ui, "Catty update", |_| !rx.is_empty());
            let value = rx.try_recv().unwrap();
            assert_eq!(value["ok"], true, "{value}");
            value
        };
        let renamed = update(serde_json::json!({"ruleId":id,"label":"SSH lab renamed"}));
        assert_eq!(renamed["rule"]["status"], "active");
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        let changed = update(serde_json::json!({"ruleId":id,"remotePort":22221}));
        assert_eq!(changed["rule"]["status"], "inactive");
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        update(serde_json::json!({"ruleId":id,"remotePort":22,"label":"SSH lab"}));
        click(&mut ui, toggle);
        wait(&mut ui, &shell, "serving again", |s| {
            s.vault_subpages.port_forwarding.live.get(&id).is_some_and(|r| r.status == PortForwardStatus::Active)
        });
        click(&mut ui, "pf-stop-all");
        wait(&mut ui, &shell, "stopped", |s| {
            s.vault_subpages.port_forwarding.live[&id].status == PortForwardStatus::Inactive
        });
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        let (_app2, shell2, mut ui2) = window(&root);
        ui2.update(|w, cx| {
            shell2.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::PortForwarding;
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                let host = data.hosts.iter_mut().find(|h| h.id == "lab-relay").unwrap();
                host.auth_policy_version = Some(1);
                host.auth_method = Some(HostAuthMethod::Password);
                host.identity_file_id = None;
                vault.replace_payload(data).unwrap();
                cx.notify();
            });
            w.render_frame(cx)
        });
        click(&mut ui2, "pf-start-all");
        wait(
            &mut ui2,
            &shell2,
            "unsaved password on reopened trusted relay",
            |s| {
                matches!(
                    s.port_auth.visible_modal(),
                    Some(SftpModalState::Credentials { .. })
                )
            },
        );
        ui2.simulate_input(&password);
        click(&mut ui2, "sftp-auth-submit");
        wait(
            &mut ui2,
            &shell2,
            "saved host, rule and trust reopened",
            |s| {
                s.vault_subpages
                    .port_forwarding
                    .live
                    .get(&id)
                    .is_some_and(|p| p.status == PortForwardStatus::Active)
            },
        );
        assert!(ui2.update(|_, cx| shell2.read(cx).port_auth.visible_modal().is_none()));
        let row = Box::leak(format!("pf-row-{id}").into_boxed_str());
        click(&mut ui2, row);
        click(&mut ui2, "pf-aside-menu-trigger");
        click(&mut ui2, "pf-aside-delete");
        click(&mut ui2, "vault-delete-confirm-cancel");
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        click(&mut ui2, "pf-aside-menu-trigger");
        click(&mut ui2, "pf-aside-delete");
        click(&mut ui2, "vault-delete-confirm-submit");
        wait(&mut ui2, &shell2, "stop and delete after reopen", |s| {
            s.vault_subpages.port_forwarding.rules.is_empty()
        });
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        assert!(VaultRuntime::open_in_dir(root.clone(), true)
            .unwrap()
            .payload()
            .port_forwarding_rules
            .is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
    #[::core::prelude::v1::test]
    fn port_forward_drawer_resizes_and_restores_type_layout() {
        use crate::shell::ui_test_support::offline_window;
        let root = tempfile::tempdir().unwrap();
        for pass in 0..2 {
            let (_app, shell, mut ui) = offline_window(root.path());
            ui.simulate_resize(gpui_kit::size(px(1400.), px(900.)));
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.vault_nav_section = VaultNavSection::PortForwarding;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            click(&mut ui, "pf-new-rule");
            click(&mut ui, "pf-menu-Local");
            let grip = "pf-aside-resize-handle";
            let measure = |ui: &mut VisualTestContext, kind: &'static str, width: f32| {
                let edge = ui.debug_bounds(grip).unwrap().right();
                let diagram = ui.debug_bounds(kind).unwrap();
                let buttons = ["pf-wizard-type-Local", "pf-wizard-type-Remote", "pf-wizard-type-Dynamic"]
                    .map(|name| ui.debug_bounds(name).unwrap());
                // The diagram fills the drawer inside its 16px padding and left border.
                assert_eq!(diagram.left() - edge, px(17.));
                assert_eq!(diagram.right() + px(16.) - edge, px(width));
                assert_eq!(buttons[0].left(), diagram.left() + px(5.));
                assert_eq!(buttons[2].right(), diagram.right() - px(5.));
                for pair in buttons.windows(2) {
                    assert_eq!(pair[1].left() - pair[0].right(), px(4.));
                    assert!((pair[1].size.width - pair[0].size.width).abs() <= px(1.));
                }
                for button in buttons {
                    assert_eq!(button.size.height, px(36.));
                    assert_eq!(button.top(), buttons[0].top());
                    assert!(button.bottom() <= diagram.top());
                }
            };
            measure(&mut ui, "pf-traffic-diagram-Local", if pass == 0 { 360. } else { 720. });
            if pass == 1 {
                break;
            }
            for (dx, width, kind, id) in [
                (-100., 460., "pf-traffic-diagram-Remote", "pf-wizard-type-Remote"),
                (200., 320., "pf-traffic-diagram-Dynamic", "pf-wizard-type-Dynamic"),
                (-500., 720., "pf-traffic-diagram-Local", "pf-wizard-type-Local"),
            ] {
                let start = ui.debug_bounds(grip).unwrap().center();
                let end = start + gpui_kit::point(px(dx), px(0.));
                ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
                ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
                ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
                ui.update(|w, cx| w.render_frame(cx));
                click(&mut ui, id);
                measure(&mut ui, kind, width);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn port_forward_wizard_follows_three_routes_and_restores_form_preference() {
        use crate::chrome::vault::port_forwarding::ForwardRuleType;
        let root =
            std::env::temp_dir().join(format!("netcatty-pf-wizard-{}", uuid::Uuid::new_v4()));
        let (_app, shell, mut ui) = window(&root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let host = Host {
                    id: "chosen".into(),
                    label: "Relay".into(),
                    hostname: "127.0.0.1".into(),
                    ..Default::default()
                };
                s.insert_host_in_group(domain_host_to_ui(&host), "");
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                data.hosts.push(host);
                vault.replace_payload(data).unwrap();
                s.vault_nav_section = VaultNavSection::PortForwarding;
                cx.notify();
            });
            w.render_frame(cx);
        });
        let field = |ui: &mut VisualTestContext, k: &str, v: &str| {
            ui.update(|w, cx| {
                let rev = shell.read(cx).vault_subpages.port_forwarding.form_rev;
                UiInputRegistry::set_value(&format!("vault.pf.form.{rev}.{k}"), v, w, cx);
                w.render_frame(cx);
            })
        };
        for (kind, menu) in [
            (ForwardRuleType::Remote, "pf-menu-Remote"),
            (ForwardRuleType::Dynamic, "pf-menu-Dynamic"),
            (ForwardRuleType::Local, "pf-menu-Local"),
        ] {
            click(&mut ui, "pf-new-rule");
            let local = ui.debug_bounds("pf-menu-Local").unwrap();
            let remote = ui.debug_bounds("pf-menu-Remote").unwrap();
            let dynamic = ui.debug_bounds("pf-menu-Dynamic").unwrap();
            assert_eq!(local.size.height, px(40.));
            assert_eq!(remote.top(), local.bottom());
            assert_eq!(dynamic.top(), remote.bottom());
            click(&mut ui, menu);
            let diagram=ui.debug_bounds(match kind{
                ForwardRuleType::Remote=>"pf-traffic-diagram-Remote",
                ForwardRuleType::Dynamic=>"pf-traffic-diagram-Dynamic",
                ForwardRuleType::Local=>"pf-traffic-diagram-Local",
            }).expect("selected routing diagram");
            assert_eq!(diagram.size.height,px(192.));
            assert_eq!(ui.debug_bounds("pf-diagram-firewall").unwrap().size,gpui_kit::size(px(56.),px(56.)));
            assert_eq!(ui.debug_bounds("pf-diagram-cloud").is_some(),kind==ForwardRuleType::Dynamic);
            click(&mut ui, "pf-wizard-next");
            if kind == ForwardRuleType::Remote {
                click(&mut ui, "pf-select-host");
                click(&mut ui, "vault-choose-host-chosen");
                click(&mut ui, "pf-wizard-next");
            }
            click(&mut ui, "pf-wizard-next");
            assert!(ui.update(
                |_, cx| shell.read(cx).vault_subpages.port_forwarding.wizard_step
                    == if kind == ForwardRuleType::Remote {
                        2
                    } else {
                        1
                    }
            ));
            field(&mut ui, "local_port", "10222");
            click(&mut ui, "pf-wizard-back");
            click(&mut ui, "pf-wizard-next");
            click(&mut ui, "pf-wizard-next");
            if kind != ForwardRuleType::Dynamic {
                field(&mut ui, "remote_host", "localhost");
                field(&mut ui, "remote_port", "22");
                click(&mut ui, "pf-wizard-next");
            }
            if kind == ForwardRuleType::Remote {
                field(&mut ui, "label", "Reverse");
            } else {
                click(&mut ui, "pf-select-host");
                click(&mut ui, "vault-choose-host-chosen");
            }
            click(&mut ui, "pf-wizard-next");
            ui.update(|_, cx| {
                let state = &shell.read(cx).vault_subpages.port_forwarding;
                assert!(!state.aside_open);
                let r = state.rules.last().unwrap();
                assert_eq!(r.rule_type, kind);
                assert_eq!(r.local_port, 10222);
                assert_eq!(r.host_id.as_deref(), Some("chosen"));
                assert_eq!(
                    r.label,
                    match kind {
                        ForwardRuleType::Local => "Local:10222 -> localhost:22",
                        ForwardRuleType::Remote => "Reverse",
                        ForwardRuleType::Dynamic => "SOCKS:10222",
                    }
                );
            });
        }
        click(&mut ui, "pf-new-rule");
        click(&mut ui, "pf-menu-Local");
        click(&mut ui, "pf-wizard-next");
        field(&mut ui, "local_port", "12345");
        click(&mut ui, "pf-wizard-skip");
        click(&mut ui, "pf-open-wizard");
        click(&mut ui, "pf-wizard-next");
        click(&mut ui, "pf-wizard-next");
        assert_eq!(
            ui.update(|_, cx| shell.read(cx).vault_subpages.port_forwarding.wizard_step),
            2
        );
        click(&mut ui, "pf-wizard-skip");
        let (_app2, shell2, mut ui2) = window(&root);
        ui2.update(|w, cx| {
            shell2.update(cx, |s, cx| {
                s.vault_nav_section = VaultNavSection::PortForwarding;
                cx.notify()
            });
            w.render_frame(cx)
        });
        click(&mut ui2, "pf-new-rule");
        click(&mut ui2, "pf-menu-Remote");
        assert!(ui2.debug_bounds("pf-open-wizard").is_some());
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod menu_tests;
