use super::*;

const TAB: &str = "tab-local-lab";
const SID: &str = "sess-tab-local-lab";

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn move_tab(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_overlay_action(OverlayAction::TabMoveToNewWindow(TAB.into()), w, cx);
        })
    });
    frame(ui);
}

#[::core::prelude::v1::test]
fn moved_popup_restores_parked_background_pane_and_tray_keeps_one_window() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let main = ui.update(|w, _| w.window_handle());
    app.update(|cx| tray::install(main, shell.clone(), cx));
    let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    frame(&mut ui);
    let session = ui.read(|cx| pane.read(cx).session.clone());
    let sink = netcatty_terminal::RecordingByteSink::new();
    ui.update(|_, cx| session.update(cx, |s, _| s.replace_sink(sink.clone())));
    let old = pane.downgrade();
    drop(pane);
    ui.update(|w, cx| {
        netcatty_terminal::view::HiddenTabs::publish(
            &netcatty_domain::models::TerminalSettings {
                hibernate_hidden_tabs: true,
                hibernate_keep_renderer_count: 0,
                hibernate_hidden_tabs_delay_sec: 5,
                ..Default::default()
            },
            cx,
        );
        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
    });
    frame(&mut ui);
    ui.cx
        .background_executor
        .advance_clock(Duration::from_secs(6));
    ui.run_until_parked();
    assert!(
        old.upgrade().is_none(),
        "the background renderer should be parked"
    );
    move_tab(&mut ui, &shell);
    let record = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert!(s.ordered_work_tab_ids().is_empty());
        s.terminal_popups
            .get_by_attach_session(SID)
            .unwrap()
            .clone()
    });
    let handle = record.handle.unwrap();
    let mut popup = VisualTestContext::from_window(handle, &app);
    frame(&mut popup);
    assert!(popup.debug_bounds("terminal-popup-dock-btn").is_some());
    app.update(|cx| {
        main.update(cx, |_, w, _| w.activate_window()).unwrap();
        tray::jump(&shell, main, TAB.into(), SID.into(), cx);
    });
    frame(&mut popup);
    app.update(|cx| {
        assert_eq!(cx.active_window(), Some(handle));
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, VAULT_TAB_ID);
        assert_eq!(s.terminal_popups.moved_tab_handle(TAB), Some(handle));
        assert_eq!(
            s.workspace_controller.sessions.get_session(SID),
            Some(session.clone())
        );
        s.persist_session_tabs(cx);
        assert_eq!(
            s.settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap()
                .tabs[0]
                .tab_id,
            TAB
        );
    });
    popup.simulate_keystrokes("x");
    frame(&mut popup);
    assert_eq!(sink.written_utf8(), "x");
    click(&mut popup, "terminal-popup-dock-btn");
    frame(&mut ui);
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, TAB);
        assert_eq!(s.ordered_work_tab_ids(), vec![TAB]);
        assert_eq!(
            s.workspace_controller.sessions.get_session(SID),
            Some(session.clone())
        );
        assert!(s.terminal_popups.moved_tab_handle(TAB).is_none());
    });
    ui.simulate_keystrokes("y");
    frame(&mut ui);
    assert_eq!(sink.written_utf8(), "xy");
    move_tab(&mut ui, &shell);
    let second = ui.read(|cx| {
        shell
            .read(cx)
            .terminal_popups
            .moved_tab_handle(TAB)
            .unwrap()
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.dock_terminal_popup(&record.popup_id, TAB, w, cx);
            assert_eq!(s.terminal_popups.moved_tab_handle(TAB), Some(second));
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            s.close_terminal_pane(TAB, SID, cx);
            assert!(s.terminal_popups.moved_tab_handle(TAB).is_none());
            assert!(s.workspace_controller.sessions.get_session(SID).is_none());
        })
    });
    frame(&mut ui);
    app.update(|cx| assert!(second.update(cx, |_, _, _| ()).is_err()));
    app.quit();
}

#[::core::prelude::v1::test]
fn moved_popup_rechecks_source_before_transfer() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    let session = ui.read(|cx| pane.read(cx).session.clone());
    for state in ["plugin:fixture", "disconnected", "workspace"] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.tabs[0].status = SessionStatus::Connected;
                session.update(cx, |t, _| {
                    t.protocol = if state.starts_with("plugin:") {
                        state.into()
                    } else {
                        "local".into()
                    };
                    t.status = if state == "disconnected" {
                        netcatty_terminal::SessionStatus::Disconnected
                    } else {
                        netcatty_terminal::SessionStatus::Connected
                    };
                });
                if state == "workspace" {
                    s.workspace_controller.promote_to_workspace(TAB, cx);
                }
                s.handle_overlay_action(OverlayAction::TabMoveToNewWindow(TAB.into()), w, cx);
                assert!(s.terminal_popups.get_by_attach_session(SID).is_none());
                assert_eq!(s.active_tab_id, TAB);
            })
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn moved_popup_close_reveals_only_an_ordinary_tab_without_stealing_focus() {
    for silent in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
        let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
        let session = ui.read(|cx| pane.read(cx).session.clone());
        if silent {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.select_tab(VAULT_TAB_ID.into(), w, cx);
                    s.catty_opened_sessions.silent_tabs.insert(TAB.into());
                    s.open_attached_popup(TAB, SID, w, cx);
                })
            });
        } else {
            move_tab(&mut ui, &shell);
        }
        let record = ui.read(|cx| {
            shell
                .read(cx)
                .terminal_popups
                .get_by_attach_session(SID)
                .unwrap()
                .clone()
        });
        let handle = record.handle.unwrap();
        let mut popup = VisualTestContext::from_window(handle, &app);
        frame(&mut popup);
        assert_eq!(
            popup.debug_bounds("terminal-popup-dock-btn").is_some(),
            !silent
        );
        app.update(|cx| {
            shell.update(cx, |s, cx| {
                s.handle_terminal_popup_closed(&record.popup_id, TAB, true, cx)
            });
            handle.update(cx, |_, w, _| w.remove_window()).unwrap();
        });
        frame(&mut ui);
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            assert_eq!(s.ordered_work_tab_ids().is_empty(), silent);
            assert!(!pane.read(cx).standalone_popup);
            assert_eq!(
                s.workspace_controller.sessions.get_session(SID),
                Some(session.clone())
            );
        });
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn moved_popup_attached_disconnect_has_no_retry_until_docked() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    frame(&mut ui);
    move_tab(&mut ui, &shell);
    let handle = ui.read(|cx| {
        shell
            .read(cx)
            .terminal_popups
            .moved_tab_handle(TAB)
            .unwrap()
    });
    let mut popup = VisualTestContext::from_window(handle, &app);
    frame(&mut popup);
    let retries = Arc::new(AtomicUsize::new(0));
    let count = retries.clone();
    popup.update(|_, cx| {
        netcatty_terminal::view::DisconnectedNoticeMode::publish("dialog", cx);
        pane.update(cx, |v, cx| {
            v.callbacks.on_reconnect = Some(Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
            }));
            v.callbacks.on_enter_reconnect = v.callbacks.on_reconnect.clone();
            v.session.update(cx, |s, cx| {
                s.set_status(netcatty_terminal::SessionStatus::Disconnected, cx)
            });
            cx.notify();
        });
    });
    frame(&mut popup);
    assert!(popup.debug_bounds("terminal-connection-dialog").is_some());
    assert!(popup.debug_bounds("connection-action-Reconnect").is_none());
    popup.update(|w, cx| {
        netcatty_terminal::view::DisconnectedNoticeMode::publish("terminal", cx);
        w.refresh();
    });
    frame(&mut popup);
    assert!(popup
        .debug_bounds("terminal-disconnected-enter-hint")
        .is_none());
    click(&mut popup, "terminal-disconnected-notice");
    popup.simulate_keystrokes("enter");
    frame(&mut popup);
    assert_eq!(retries.load(Ordering::SeqCst), 0);
    let at = popup
        .debug_bounds("terminal-file-drop-target")
        .unwrap()
        .center();
    popup.simulate_mouse_down(at, MouseButton::Right, Default::default());
    popup.simulate_mouse_up(at, MouseButton::Right, Default::default());
    frame(&mut popup);
    assert!(popup.debug_bounds("terminal-context-Paste").is_some());
    assert!(popup.debug_bounds("terminal-context-Reconnect").is_none());
    popup.simulate_keystrokes("escape");
    frame(&mut popup);
    click(&mut popup, "terminal-popup-dock-btn");
    frame(&mut ui);
    assert!(ui
        .debug_bounds("terminal-disconnected-enter-hint")
        .is_some());
    click(&mut ui, "terminal-disconnected-notice");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert_eq!(retries.load(Ordering::SeqCst), 1);
    app.quit();
}
