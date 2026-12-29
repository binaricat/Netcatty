use super::*;
use crate::chrome::vault::port_forwarding::PortForwardSortMode;
use crate::shell::ui_test_support::{drag, offline_window, wait};

fn grid_drag(ui: &mut VisualTestContext, source: &'static str, dest: &'static str, after: bool) {
    let bounds = ui.debug_bounds(dest).unwrap();
    let end = point(
        if after {
            bounds.right() - px(8.)
        } else {
            bounds.left() + px(8.)
        },
        bounds.center().y,
    );
    hover(ui, source, end);
    release(ui, end);
}

fn hover(ui: &mut VisualTestContext, source: &'static str, end: Point<Pixels>) {
    let start = ui.debug_bounds(source).unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    for position in [
        start + point(px(8.), px(1.)),
        end - point(px(1.), px(1.)),
        end,
    ] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
}

fn release(ui: &mut VisualTestContext, end: Point<Pixels>) {
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn port_forward_drop_halves_and_manual_sort_persist_across_reopen() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1200.), px(800.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            s.vault_subpages.port_forwarding.sort_mode = PortForwardSortMode::Newest;
        });
        w.render_frame(cx);
    });
    let order = || {
        VaultRuntime::open_in_dir(root.path().to_owned(), true)
            .unwrap()
            .payload()
            .port_forwarding_rules
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>()
    };
    grid_drag(&mut ui, "pf-row-pf0", "pf-row-pf2", false);
    assert_eq!(order(), ["pf1", "pf0", "pf2"]);
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.port_forwarding.sort_mode),
        PortForwardSortMode::Manual
    );
    grid_drag(&mut ui, "pf-row-pf2", "pf-row-pf1", true);
    assert_eq!(order(), ["pf1", "pf2", "pf0"]);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.port_forwarding.list_mode = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    drag(&mut ui, "pf-row-pf1", "pf-row-pf0", Some(false));
    assert_eq!(order(), ["pf2", "pf1", "pf0"]);
    drag(&mut ui, "pf-row-pf0", "pf-row-pf2", Some(true));
    assert_eq!(order(), ["pf2", "pf0", "pf1"]);
    // A filter may become active while the pointer is held down.
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let state = &mut s.vault_subpages.port_forwarding;
            state.apply(PortForwardAction::SetSearchQuery("Analytics".into()));
            state.apply(PortForwardAction::MoveRule {
                source: "pf1".into(),
                target: "pf2".into(),
                after: false,
            });
            assert_eq!(state.rules[0].id, "pf2");
        })
    });
}

#[::core::prelude::v1::test]
fn port_forward_bulk_start_skips_backoff_and_stop_cancels_orphan() {
    use netcatty_transport::types::{PortForwardKind, PortForwardRule};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = probe.local_addr().unwrap().port();
    drop(probe);
    let service = ui.update(|w, cx| {
        let service = shell.update(cx, |s, cx| {
            seed(s, cx);
            for rule in &mut s.vault_subpages.port_forwarding.rules {
                rule.host_id = None;
            }
            let service = s.saved_forwards.read(cx).service.clone();
            let (events, _rx) = async_channel::unbounded();
            let runtime = TokioRuntime::handle(cx);
            let _enter = runtime.enter();
            let _ready = service.begin_interactive(
                &PortForwardRule {
                    id: "pf0".into(),
                    label: "local only".into(),
                    kind: PortForwardKind::Local,
                    local_port: 0,
                    bind_address: "127.0.0.1".into(),
                    remote_host: Some("127.0.0.1".into()),
                    remote_port: Some(80),
                    auto_reconnect: true,
                },
                &SshConnectConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    username: "nobody".into(),
                    connect_timeout_secs: 1,
                    ..Default::default()
                },
                None,
                events,
            );
            service
        });
        w.render_frame(cx);
        service
    });
    wait(&mut ui, "first reconnect", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .vault_subpages
                .port_forwarding
                .live
                .get("pf0")
                .is_some_and(|r| r.status == PortForwardStatus::Reconnecting)
        })
    });
    // Simulate a batch in flight for another row. A click or a freshly
    // opened menu must not cancel a reconnect or start an unrelated rule.
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            use PortForwardAction::{ToggleFromMenu, ToggleRule};
            let generation = service.rule_state("pf0").unwrap().generation;
            s.vault_subpages.port_forwarding.bulk_pending.insert("pf2".into());
            for action in [
                ToggleRule("pf0".into()),
                ToggleFromMenu("pf0".into(), Some(generation), true),
                ToggleRule("pf1".into()),
                ToggleFromMenu("pf1".into(), None, false),
            ] {
                assert!(s.execute_port_action(&action, cx));
                assert!(!s.stopping_forwards.contains_key("pf0"));
                assert!(!s.vault_subpages.port_forwarding.live.contains_key("pf1"));
            }
            s.vault_subpages.port_forwarding.bulk_pending.clear();
        });
    });
    click(&mut ui, "pf-start-all");
    wait(&mut ui, "missing host failures", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).vault_subpages.port_forwarding;
            state.bulk_pending.is_empty()
                && ["pf1", "pf2"].iter().all(|id| {
                    state
                        .live
                        .get(*id)
                        .is_some_and(|r| r.status == PortForwardStatus::Error)
                })
        })
    });
    assert!(
        service
            .rule_state("pf0")
            .unwrap()
            .error
            .unwrap()
            .contains("attempt #1")
    );
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages
                .port_forwarding
                .rules
                .retain(|r| r.id != "pf0");
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "pf-stop-all");
    wait(&mut ui, "cancel orphan", |ui| {
        service.tracked_rule_ids().is_empty()
            && ui.read(|cx| {
                let state = &shell.read(cx).vault_subpages.port_forwarding;
                state.bulk_pending.is_empty() && !state.stoppable("pf0")
            })
    });
}

#[::core::prelude::v1::test]
fn grid_preview_survives_cancel_but_list_waits_for_drop() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1200.), px(800.)));
    ui.update(|w, cx| {
        shell.update(cx, seed);
        w.render_frame(cx);
    });
    let order = || {
        VaultRuntime::open_in_dir(root.path().to_owned(), true)
            .unwrap()
            .payload()
            .port_forwarding_rules
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>()
    };
    let expected = ["pf1", "pf0", "pf2"];
    let target = ui.debug_bounds("pf-row-pf2").unwrap();
    let end = point(target.left() + px(8.), target.center().y);
    hover(&mut ui, "pf-row-pf0", end);
    assert_eq!(order(), expected);
    assert!(ui.read(|cx| cx.has_active_drag()));
    ui.simulate_keystrokes("escape");
    assert!(!ui.read(|cx| cx.has_active_drag()));
    let other = ui.debug_bounds("pf-row-pf1").unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position: other - point(px(10.), px(0.)),
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    assert!(!ui.read(|cx| cx.has_active_drag()));
    release(&mut ui, other);
    assert_eq!(order(), expected);
    // Reorder in both directions on the same target, then release outside.
    let target = ui.debug_bounds("pf-row-pf2").unwrap();
    hover(
        &mut ui,
        "pf-row-pf0",
        point(target.right() - px(8.), target.center().y),
    );
    assert_eq!(order(), ["pf1", "pf2", "pf0"]);
    release(&mut ui, point(px(5.), px(5.)));
    assert!(!ui.read(|cx| cx.has_active_drag()));
    assert_eq!(order(), ["pf1", "pf2", "pf0"]);
    grid_drag(&mut ui, "pf-row-pf0", "pf-row-pf2", false);
    assert_eq!(order(), expected);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.port_forwarding.list_mode = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let target = ui.debug_bounds("pf-row-pf2").unwrap();
    let end = point(target.center().x, target.bottom() - px(8.));
    hover(&mut ui, "pf-row-pf1", end);
    assert!(ui.read(|cx| cx.has_active_drag()));
    assert_eq!(order(), expected);
    ui.simulate_keystrokes("escape");
    assert!(!ui.read(|cx| cx.has_active_drag()));
    release(&mut ui, end);
    assert_eq!(order(), expected);
    hover(&mut ui, "pf-row-pf1", end);
    release(&mut ui, point(px(5.), px(5.)));
    assert!(!ui.read(|cx| cx.has_active_drag()));
    assert_eq!(order(), expected);
    hover(&mut ui, "pf-row-pf1", end);
    release(&mut ui, end);
    assert_eq!(order(), ["pf0", "pf2", "pf1"]);
}

#[::core::prelude::v1::test]
fn port_forward_disable_during_backoff_releases_the_rule_on_wake() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let service = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            let mut rule = LiveSidePanelController::to_transport_rule(
                &s.vault_subpages.port_forwarding.rules[2],
            );
            rule.auto_reconnect = true;
            let config = SshConnectConfig {
                hostname: "127.0.0.1".into(),
                port,
                username: "fixture".into(),
                connect_timeout_secs: 1,
                ..Default::default()
            };
            let _ready = s.launch_saved_forward("c", rule, config, cx);
            s.saved_forwards.read(cx).service.clone()
        })
    });
    wait(&mut ui, "first reconnect", |ui| {
        ui.read(|cx| {
            shell.read(cx).vault_subpages.port_forwarding.live.get("pf2")
                .is_some_and(|r| r.status == PortForwardStatus::Reconnecting)
        })
    });
    click(&mut ui, "pf-row-pf2");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.port_forwarding.apply(PortForwardAction::SetDraftAutoReconnect(false));
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "pf-aside-save");
    service.nudge_reconnecting();
    wait(&mut ui, "inactive after editing reconnect", |ui| {
        service.rule_state("pf2").is_none() && ui.read(|cx| {
            !shell.read(cx).vault_subpages.port_forwarding.stoppable("pf2")
        })
    });
}

#[::core::prelude::v1::test]
fn port_forward_online_edge_resets_backoff_only_after_unlock_without_cloud_sync() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let service = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            seed(s, cx);
            let state = &s.vault_subpages.port_forwarding;
            let mut rule = LiveSidePanelController::to_transport_rule(&state.rules[2]);
            rule.auto_reconnect = state.rule_auto_reconnect["pf2"];
            let config = SshConnectConfig {
                hostname: "127.0.0.1".into(),
                port,
                username: "fixture".into(),
                connect_timeout_secs: 1,
                ..Default::default()
            };
            let _ready = s.launch_saved_forward("c", rule, config, cx);
            s.saved_forwards.read(cx).service.clone()
        })
    });
    let pending = |message: &str| {
        service.rule_state("pf2").is_some_and(|state| {
            state.status == PortForwardStatus::Reconnecting
                && state.error.as_deref().is_some_and(|e| e.contains(message))
        })
    };
    wait(&mut ui, "initial backoff", |_| pending("attempt #1, next in 3s"));
    service.nudge_reconnecting();
    wait(&mut ui, "manual retry", |_| pending("attempt #2, next in 6s"));
    let online = |ui: &mut VisualTestContext, locked| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.app_locked = locked;
                s.tick_with_online(std::time::Instant::now(), cx, || true);
            })
        });
    };
    online(&mut ui, true);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(pending("attempt #2, next in 6s"));
    let start = std::time::Instant::now();
    online(&mut ui, false);
    wait(&mut ui, "online recovery", |_| {
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        pending("attempt #1, next in 3s")
    });
    ui.read(TokioRuntime::handle)
        .block_on(service.stop_generation("pf2", service.rule_state("pf2").map(|r| r.generation)))
        .unwrap();
}

#[::core::prelude::v1::test]
fn forward_sparse_order_survives_unrelated_save_and_quick_append() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        seed(s, cx);
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        for (rule, rank) in data.port_forwarding_rules.iter_mut().zip([None, Some(1000), Some(9000)]) {
            rule.order = rank;
        }
        vault.replace_payload(data).unwrap();
        let pages = vault.to_ui_subpages();
        assert_eq!(pages.port_forwarding.rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
                   ["pf1", "pf0", "pf2"]);
        vault.sync_from_ui_subpages(&pages).unwrap();
        let mut added = vault.payload().port_forwarding_rules[0].clone();
        added.id = "quick".into();
        vault.save_quick_forward(added).unwrap();
        let mut reopened = vault.reopen().unwrap();
        let ranks = |v: &VaultRuntime| v.payload().port_forwarding_rules.iter()
            .map(|r| r.order).collect::<Vec<_>>();
        assert_eq!(ranks(&reopened), [None, Some(1000), Some(9000), Some(10000)]);
        let mut pages = reopened.to_ui_subpages();
        assert_eq!(pages.port_forwarding.rules.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
                   ["pf1", "pf0", "pf2", "quick"]);
        pages.port_forwarding.rules.swap(1, 2);
        reopened.sync_from_ui_subpages(&pages).unwrap();
        assert_eq!(ranks(&reopened.reopen().unwrap()), [1000, 2000, 3000, 4000].map(Some));
    }));
}
