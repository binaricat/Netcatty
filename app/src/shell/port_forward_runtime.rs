use super::*;
use futures::future::Shared;
use futures::FutureExt;
use netcatty_transport::port_forward::SshPortForwardService;
use netcatty_transport::types::{PortForwardRuntimeState, PortForwardStatus};
use netcatty_transport::PortForwardService;

#[derive(Default)]
struct VaultForwardServices(HashMap<PathBuf, Entity<SavedForwardRuntime>>);
impl Global for VaultForwardServices {}

pub(super) struct ForwardChanged {
    pub state: PortForwardRuntimeState,
    pub record_connection: Cell<bool>,
}

type StopResult = Shared<Task<Result<(), String>>>;

pub(super) struct SavedForwardRuntime {
    pub service: Arc<SshPortForwardService>,
    live: HashMap<String, PortForwardRuntimeState>,
    stopping: HashMap<String, StopResult>,
    visible_windows: HashMap<gpui_kit::EntityId, bool>,
    heartbeat: Option<Task<()>>,
}
impl EventEmitter<ForwardChanged> for SavedForwardRuntime {}

// A failed remote cancellation may succeed during the final sweep. Count a
// given listener once, even when both attempts report the same failure.
#[derive(Default)]
struct BatchStops {
    stopped: usize,
    failures: std::collections::HashSet<String>,
}

impl BatchStops {
    fn direct(&mut self, id: String, ok: bool) {
        if ok {
            self.stopped += 1;
        } else {
            self.failures.insert(id);
        }
    }

    fn cleanup(&mut self, id: String, ok: bool) {
        if !ok {
            self.failures.insert(id);
        } else if self.failures.remove(&id) {
            self.stopped += 1;
        }
    }
}

impl SavedForwardRuntime {
    fn sync_rule(
        ui: &mut crate::chrome::vault::port_forwarding::PortForwardingState,
        state: &PortForwardRuntimeState,
    ) -> bool {
        if ui.rules.iter().any(|rule| rule.id == state.rule_id) {
            LiveSidePanelController::sync_port_forwarding_ui(ui, std::slice::from_ref(state));
            return true;
        }
        // Retain orphan listeners for Stop All without recreating a saved rule,
        // both on initial window subscription and on subsequent events.
        if matches!(state.status, PortForwardStatus::Active | PortForwardStatus::Connecting | PortForwardStatus::Reconnecting) {
            ui.live.insert(state.rule_id.clone(), state.clone());
        } else {
            ui.live.remove(&state.rule_id);
        }
        false
    }

    pub fn for_vault(vault: Option<&VaultRuntime>, cx: &mut App) -> Entity<Self> {
        let root = vault.map(|v| {
            v.root_dir()
                .canonicalize()
                .unwrap_or_else(|_| v.root_dir().to_owned())
        });
        if let Some(existing) = root.as_ref().and_then(|dir| {
            cx.try_global::<VaultForwardServices>()
                .and_then(|services| services.0.get(dir))
        }) {
            return existing.clone();
        }
        let runtime = cx.new(|cx| {
            let service = Arc::new(SshPortForwardService::default());
            let updates = service.subscribe();
            cx.spawn(async move |this, cx| {
                while let Ok(state) = updates.recv().await {
                    if this
                        .update(cx, |runtime: &mut Self, cx| {
                            // A late update from a closed listener can arrive after the rule was restarted.
                            if let Some(current) = runtime.service.rule_state(&state.rule_id) {
                                runtime.publish(current, cx);
                            } else if state.status == PortForwardStatus::Inactive
                                && runtime.live.get(&state.rule_id).is_some_and(|old| old.generation == state.generation)
                            {
                                runtime.publish(state, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            cx.on_app_quit(|runtime: &mut Self, cx| {
                let pending = runtime.stopping.values().cloned().collect::<Vec<_>>();
                let service = runtime.service.clone();
                let cleanup =
                    TokioRuntime::handle(cx).spawn(async move { service.stop_all().await });
                async move {
                    let _ = futures::future::join_all(pending).await;
                    let _ = cleanup.await;
                }
            })
            .detach();
            Self {
                service,
                live: HashMap::new(),
                stopping: HashMap::new(),
                visible_windows: HashMap::new(),
                heartbeat: None,
            }
        });
        if let Some(root) = root {
            if !cx.has_global::<VaultForwardServices>() {
                cx.set_global(VaultForwardServices::default());
            }
            cx.global_mut::<VaultForwardServices>()
                .0
                .insert(root, runtime.clone());
        }
        runtime
    }

    pub fn subscribe_window(
        runtime: &Entity<Self>,
        ui: &mut crate::chrome::vault::port_forwarding::PortForwardingState,
        window: &mut Window,
        cx: &mut Context<NetcattyShell>,
    ) -> Subscription {
        let owner = cx.entity_id();
        let mut has_rules = !ui.rules.is_empty();
        if window.visibility().is_visible() {
            runtime.update(cx, |rt, cx| {
                rt.visible_windows.insert(owner, has_rules);
                rt.reconcile(cx);
            });
        }
        cx.observe_self(move |shell, cx| {
            let enabled = !shell.vault_subpages.port_forwarding.rules.is_empty();
            if enabled != has_rules {
                has_rules = enabled;
                shell.saved_forwards.update(cx, |rt, cx| {
                    if let Some(rules) = rt.visible_windows.get_mut(&owner) {
                        *rules = enabled;
                        rt.refresh_heartbeat(cx);
                    }
                });
            }
        }).detach();
        cx.observe_window_visibility(window, move |shell, visibility, _, cx| {
            let enabled = !shell.vault_subpages.port_forwarding.rules.is_empty();
            shell.saved_forwards.update(cx, |rt, cx| {
                if visibility.is_visible() {
                    rt.visible_windows.insert(owner, enabled);
                    rt.reconcile(cx);
                } else {
                    rt.visible_windows.remove(&owner);
                    rt.refresh_heartbeat(cx);
                }
            });
        }).detach();
        cx.on_release(move |shell, cx| {
            shell.saved_forwards.update(cx, |rt, cx| {
                rt.visible_windows.remove(&owner);
                rt.refresh_heartbeat(cx);
            });
        }).detach();
        for state in runtime.read(cx).live.values() {
            Self::sync_rule(ui, state);
        }
        cx.subscribe(runtime, |shell, _, event: &ForwardChanged, cx| {
            let state = &event.state;
            let ui = &mut shell.vault_subpages.port_forwarding;
            if !Self::sync_rule(ui, state) {
                cx.notify();
                return;
            }
            if event.record_connection.replace(false) {
                if let Some(vault) = shell.vault_runtime.as_mut() {
                    if let Err(error) = vault.note_port_forward_connected(&state.rule_id) {
                        toast_error(error.to_string(), None);
                    }
                }
            }
            cx.notify();
        })
    }

    // The service sends best-effort updates through a bounded channel. One
    // timer per profile repairs dropped transitions, even for orphan listeners.
    fn refresh_heartbeat(&mut self, cx: &mut Context<Self>) {
        let needed = !self.visible_windows.is_empty()
            && (self.visible_windows.values().any(|has_rules| *has_rules)
                || self.live.values().any(|state| matches!(state.status,
                    PortForwardStatus::Active | PortForwardStatus::Connecting | PortForwardStatus::Reconnecting)));
        if !needed {
            self.heartbeat = None;
        } else if self.heartbeat.is_none() {
            self.heartbeat = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
                    if this.update(cx, |rt, cx| rt.reconcile(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
    }

    fn reconcile(&mut self, cx: &mut Context<Self>) {
        let mut ids = self.service.tracked_rule_ids();
        ids.extend(self.live.keys().cloned());
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            if self.is_stopping(&id) {
                continue;
            }
            let old = self.live.get(&id);
            // A local validation error has no listener. Preserve it until retry.
            if let Some(current) = self.service.rule_state(&id) {
                if old.is_none_or(|s| s.generation != current.generation || s.status != current.status
                    || s.error != current.error || s.bound_port != current.bound_port
                    || s.active_connections != current.active_connections
                    || s.bytes_sent != current.bytes_sent || s.bytes_received != current.bytes_received)
                {
                    self.publish(current, cx);
                }
            } else if let Some(old) = old.filter(|s| s.generation != 0 || s.status != PortForwardStatus::Error) {
                let mut gone = old.clone();
                gone.status = PortForwardStatus::Inactive;
                gone.active_connections = 0;
                gone.bound_port = None;
                gone.error = None;
                self.publish(gone, cx);
            }
        }
        self.refresh_heartbeat(cx);
    }

    pub fn publish(&mut self, state: PortForwardRuntimeState, cx: &mut Context<Self>) {
        let record_connection = state.status == PortForwardStatus::Active
            && self
                .live
                .get(&state.rule_id)
                .is_none_or(|old| old.status != PortForwardStatus::Active);
        if state.status == PortForwardStatus::Inactive {
            self.live.remove(&state.rule_id);
        } else {
            self.live.insert(state.rule_id.clone(), state.clone());
        }
        self.refresh_heartbeat(cx);
        cx.emit(ForwardChanged {
            state,
            record_connection: Cell::new(record_connection),
        });
    }

    pub fn is_stopping(&self, id: &str) -> bool {
        self.stopping.contains_key(id)
    }

    pub fn stop(&mut self, id: &str, cx: &mut Context<Self>) -> StopResult {
        if let Some(pending) = self.stopping.get(id) {
            return pending.clone();
        }
        let service = self.service.clone();
        let rule_id = id.to_owned();
        let expected = self.live.get(id).map(|state| state.generation);
        let job = TokioRuntime::handle(cx).spawn(async move { service.stop_generation(&rule_id, expected).await });
        let rule_id = id.to_owned();
        let wait = cx
            .spawn(async move |this, cx| {
                let result = match job.await {
                    Ok(result) => result.map_err(|error| error.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                let _ = this.update(cx, |runtime, cx| {
                    runtime.stopping.remove(&rule_id);
                    if let Some(current) = runtime.service.rule_state(&rule_id) {
                        runtime.publish(current, cx);
                    } else if let Some(mut state) = runtime.live.get(&rule_id).cloned() {
                        state.status = if result.is_ok() {
                            PortForwardStatus::Inactive
                        } else {
                            PortForwardStatus::Error
                        };
                        state.error = result.as_ref().err().cloned();
                        state.bound_port = None;
                        state.active_connections = 0;
                        runtime.publish(state, cx);
                    }
                });
                result
            })
            .shared();
        self.stopping.insert(id.to_owned(), wait.clone());
        wait
    }

    pub fn stop_batch(&mut self, ids: Vec<String>, cx: &mut Context<Self>) -> Task<(usize, usize)> {
        let runtime = cx.entity();
        cx.spawn(async move |_, cx| {
            let mut results = BatchStops::default();
            for id in ids {
                let wait = runtime.update(cx, |r, cx| r.stop(&id, cx));
                results.direct(id, wait.await.is_ok());
            }
            // Another window can start a rule while an earlier remote cancellation is awaiting its SSH reply.
            let pending = runtime.update(cx, |r, cx| {
                let mut remaining = r.service.tracked_rule_ids();
                remaining.extend(r.stopping.keys().cloned());
                remaining.sort_unstable();
                remaining.dedup();
                remaining
                    .into_iter()
                    .map(|id| {
                        let stop = r.stop(&id, cx);
                        async move { (id, stop.await.is_ok()) }
                    })
                    .collect::<Vec<_>>()
            });
            for (id, ok) in futures::future::join_all(pending).await {
                results.cleanup(id, ok);
            }
            (results.stopped, results.failures.len())
        })
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn saved_forwarding_stop_cleanup_reconciles_per_rule() {
        let mut results = BatchStops::default();
        results.direct("first".into(), true);
        results.direct("recovered".into(), false);
        results.direct("failed".into(), false);
        results.cleanup("failed".into(), false);
        results.cleanup("recovered".into(), true);
        results.cleanup("other".into(), false);
        assert_eq!(results.stopped, 2);
        assert_eq!(results.failures.len(), 2);
        assert!(results.failures.contains("failed") && results.failures.contains("other"));
    }

    #[::core::prelude::v1::test]
    fn saved_forwarding_shares_only_windows_with_the_same_vault() {
        let root = std::env::temp_dir().join(format!(
            "netcatty-forward-profiles-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        let a = VaultRuntime::open_in_dir(root.join("a"), true).unwrap();
        let alias = VaultRuntime::open_in_dir(root.join("b/../a"), true).unwrap();
        let b = VaultRuntime::open_in_dir(root.join("b"), true).unwrap();
        let mut app = TestAppContext::single();
        app.update(|cx| {
            TokioRuntime::init(cx);
            let primary = SavedForwardRuntime::for_vault(Some(&a), cx).entity_id();
            let peer = SavedForwardRuntime::for_vault(Some(&alias), cx).entity_id();
            let other = SavedForwardRuntime::for_vault(Some(&b), cx).entity_id();
            let temporary = SavedForwardRuntime::for_vault(None, cx);
            let independent = SavedForwardRuntime::for_vault(None, cx);
            assert_eq!(primary, peer);
            assert_ne!(primary, other);
            assert_ne!(temporary.entity_id(), independent.entity_id());
        });
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[::core::prelude::v1::test]
    fn saved_forwarding_heartbeat_repairs_dropped_updates_and_pauses_while_hidden() {
        use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};
        use gpui_kit::WindowVisibility::{Hidden, Visible};
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
        let runtime = ui.read(|cx| shell.read(cx).saved_forwards.clone());
        let armed = |ui: &mut VisualTestContext| ui.read(|cx| runtime.read(cx).heartbeat.is_some());
        let stale = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| runtime.update(cx, |rt, cx| {
                rt.publish(PortForwardRuntimeState {
                    rule_id: "stale".into(), generation: 1, status: PortForwardStatus::Reconnecting,
                    error: Some("retry".into()), bound_port: None, active_connections: 0,
                    bytes_sent: 0, bytes_received: 0,
                }, cx);
            }));
            ui.run_until_parked();
        };
        let pending = |ui: &mut VisualTestContext| ui.read(|cx| runtime.read(cx).live.contains_key("stale"));
        let advance = |ui: &mut VisualTestContext, ms| {
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
            ui.run_until_parked();
        };
        ui.simulate_visibility_change(Visible);
        ui.run_until_parked();
        assert!(!armed(&mut ui));
        stale(&mut ui);
        assert!(armed(&mut ui));
        advance(&mut ui, 3999);
        assert!(pending(&mut ui));
        advance(&mut ui, 1);
        assert!(!pending(&mut ui));
        assert!(!armed(&mut ui));

        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.vault_subpages.port_forwarding.rules.push(PortForwardRuleItem {
                id: "stale".into(), label: "stale".into(), rule_type: ForwardRuleType::Dynamic,
                host_label: String::new(), host_id: None, bind_addr: "127.0.0.1".into(),
                local_port: 9090, created_at: 0, remote_target: None, active: false, auto_start: false,
            });
            cx.notify();
        }));
        ui.run_until_parked();
        assert!(armed(&mut ui));
        ui.simulate_visibility_change(Hidden);
        ui.run_until_parked();
        stale(&mut ui);
        assert!(!armed(&mut ui));
        advance(&mut ui, 8000);
        assert!(pending(&mut ui));
        ui.simulate_visibility_change(Visible);
        ui.run_until_parked();
        assert!(!pending(&mut ui));
        assert!(armed(&mut ui));
        ui.read(|cx| {
            let state = &shell.read(cx).vault_subpages.port_forwarding.live["stale"];
            assert_eq!(state.status, PortForwardStatus::Inactive);
            assert!(state.error.is_none());
        });
        // Only errors associated with a vanished tunnel should be cleared.
        for generation in [1, 0] {
            ui.update(|_, cx| runtime.update(cx, |rt, cx| {
                rt.publish(PortForwardRuntimeState {
                    rule_id: "stale".into(), generation, status: PortForwardStatus::Error,
                    error: Some("failure".into()), bound_port: None, active_connections: 0,
                    bytes_sent: 0, bytes_received: 0,
                }, cx);
            }));
            advance(&mut ui, 4000);
            assert_eq!(pending(&mut ui), generation == 0);
        }
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.vault_subpages.port_forwarding.rules.clear();
            cx.notify();
        }));
        ui.run_until_parked();
        assert!(!armed(&mut ui));
    }
}
