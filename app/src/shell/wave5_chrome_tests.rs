use super::ui_test_support::window;
use super::*;
use crate::chrome::side_panel::state::HistoryScope;
use crate::model::VaultViewMode;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, ShellHistoryEntry};

fn frame(ui: &mut VisualTestContext) {
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn top_bar_agent_stays_closed_after_a_tab_round_trip() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id("workspace-a".into());
            s.handle_top_tabs_action(TopTabsAction::ToggleAiPanel, w, cx);
            assert_eq!(s.side_panel_state.focused_tool(), Some(SidePanelTool::AiCatty));
            s.handle_top_tabs_action(TopTabsAction::ToggleAiPanel, w, cx);
            assert!(!s.side_panel_state.open);
            s.set_active_tab_id("workspace-b".into());
            s.set_active_tab_id("workspace-a".into());
            assert!(!s.side_panel_state.open);
        });
    });
}

#[::core::prelude::v1::test]
fn side_panel_keeps_one_child_order_across_left_right_and_bottom_docks() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.side_panel_state.dock, SidePanelDock::Right);
            s.tabs.push(WorkTabItem {
                id: "dock-tab".into(),
                title: "Dock".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: Some("local".into()),
                status: SessionStatus::Connecting,
            });
            s.set_active_tab_id("dock-tab".into());
            s.side_panel_state.open_tool(SidePanelTool::History);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let place = |ui: &mut VisualTestContext, dock: SidePanelDock| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_side_panel_action(SidePanelAction::SetDock(dock), w, cx);
                cx.notify();
            });
            w.render_frame(cx);
        });
        let disk = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        assert_eq!(disk.panel_position().unwrap().as_deref(), Some(dock.id()));
        let panel = ui.debug_bounds("terminal-side-panel-root").unwrap();
        let row = ui.debug_bounds("terminal-workspace-row").unwrap();
        (panel, row)
    };
    let (panel, row) = place(&mut ui, SidePanelDock::Right);
    assert!(
        panel.left() + px(2.) >= row.right() && panel.top() <= row.top() + px(2.),
        "right dock panel {panel:?} row {row:?}"
    );
    let (panel, row) = place(&mut ui, SidePanelDock::Left);
    assert!(
        row.left() + px(2.) >= panel.right() && panel.top() <= row.top() + px(2.),
        "left dock panel {panel:?} row {row:?}"
    );
    let (panel, row) = place(&mut ui, SidePanelDock::Bottom);
    assert!(
        panel.top() + px(2.) >= row.bottom() && panel.left() <= row.left() + px(2.),
        "bottom dock panel {panel:?} row {row:?}"
    );
    assert!(ui.debug_bounds("terminal-workspace").is_some());
    let (_reopened, next, next_ui) = window(root.path());
    assert_eq!(next_ui.read(|cx| next.read(cx).side_panel_state.dock), SidePanelDock::Bottom);
}

#[::core::prelude::v1::test]
fn workspace_focus_corners_follow_nested_split_edges() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let focused = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .expect("local tab mounts a workspace");
            let sid = ws.read(cx).focused_session_id.clone();
            ws.update(cx, |ws, cx| {
                ws.root = netcatty_terminal::SplitWorkspaceNode::Split {
                    id: "root".into(),
                    direction: netcatty_terminal::SplitDirection::Horizontal,
                    sizes: vec![1., 1.],
                    children: vec![
                        netcatty_terminal::SplitWorkspaceNode::pane("left-pane"),
                        netcatty_terminal::SplitWorkspaceNode::Split {
                            id: "right-col".into(),
                            direction: netcatty_terminal::SplitDirection::Vertical,
                            sizes: vec![1., 1.],
                            children: vec![
                                netcatty_terminal::SplitWorkspaceNode::pane("top-right"),
                                netcatty_terminal::SplitWorkspaceNode::pane(sid.clone()),
                            ],
                        },
                    ],
                };
                ws.focused_session_id = sid.clone();
                cx.notify();
            });
            netcatty_terminal::WorkspaceFocusStyle::publish("border", cx);
            cx.notify();
            sid
        });
        w.render_frame(cx);
        shell.read(cx).workspace_controller.get_workspace(&shell.read(cx).active_tab_id)
    });
    let _ = focused;
    frame(&mut ui);
    assert!(ui.debug_bounds("workspace-corner-bl-left-pane").is_some());
    assert!(ui.debug_bounds("workspace-corner-br-left-pane").is_none());
    assert!(ui.debug_bounds("workspace-corner-bl-top-right").is_none());
    assert!(ui.debug_bounds("workspace-corner-br-top-right").is_none());
    let sid = ui.read(|cx| {
        shell
            .read(cx)
            .workspace_controller
            .get_workspace(&shell.read(cx).active_tab_id)
            .unwrap()
            .read(cx)
            .focused_session_id
            .clone()
    });
    let br: &'static str = Box::leak(format!("workspace-corner-br-{sid}").into_boxed_str());
    let bl: &'static str = Box::leak(format!("workspace-corner-bl-{sid}").into_boxed_str());
    assert!(ui.debug_bounds(br).is_some(), "bottom-right pane keeps the right corner");
    assert!(ui.debug_bounds(bl).is_none());
    let border: &'static str = Box::leak(format!("workspace-focus-border-{sid}").into_boxed_str());
    let border_bounds = ui.debug_bounds(border).expect("focused border");
    ui.update(|w, cx| {
        let radius = if cfg!(target_os = "macos") && !w.is_fullscreen() { 10. } else { 0. };
        let radii = cx.global::<netcatty_terminal::WorkspaceCornerRadii>();
        assert_eq!(radii.bottom_left, px(radius));
        assert_eq!(radii.bottom_right, px(radius));
        let scale = w.scale_factor();
        assert!(w.painted_quads().iter().any(|quad| {
            quad.bounds == border_bounds.scale(scale)
                && quad.corner_radii.bottom_left.0 == 0.
                && quad.corner_radii.bottom_right.0 == radius * scale
        }));
    });
}

#[::core::prelude::v1::test]
fn history_rows_use_flat_36_and_46_pixel_density() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let long = "LongToken".repeat(28);
    vault
        .update_shell_history(false, |rows, _| {
            for (id, command, host) in [
                ("h-plain", "echo plain", ""),
                ("h-host", long.as_str(), "alpha.example"),
                ("h-next", "echo next", "beta.example"),
            ] {
                rows.push(ShellHistoryEntry {
                    id: id.into(),
                    command: command.into(),
                    host_id: "host".into(),
                    host_label: host.into(),
                    session_id: "session".into(),
                    timestamp: 1_700_000_000_000,
                    extras: Default::default(),
                });
            }
        })
        .unwrap();
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "history-tab".into(),
                title: "History".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: Some("local".into()),
                status: SessionStatus::Connecting,
            });
            s.set_active_tab_id("history-tab".into());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.history.scope = HistoryScope::Global;
            cx.notify();
        });
        w.render_frame(cx);
    });
    frame(&mut ui);
    let plain = ui.debug_bounds("sp-history-entry-0").unwrap();
    let labeled = ui.debug_bounds("sp-history-entry-1").unwrap();
    let next = ui.debug_bounds("sp-history-entry-2").unwrap();
    assert_eq!(plain.size.height, px(36.), "plain {plain:?}");
    assert_eq!(labeled.size.height, px(46.), "labeled {labeled:?}");
    assert_eq!(next.size.height, px(46.), "next {next:?}");
    assert!((labeled.top() - (plain.top() + px(36.))).abs() < px(1.));
    assert!((next.top() - (labeled.top() + px(46.))).abs() < px(1.));
    let row = ui.debug_bounds("sp-history-select-1").unwrap();
    ui.simulate_mouse_move(row.center(), None, Modifiers::default());
    for _ in 0..12 {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(60));
        ui.run_until_parked();
        frame(&mut ui);
        if ui.debug_bounds("history-command-tooltip").is_some() { break; }
    }
    let tip = ui.debug_bounds("history-command-tooltip").unwrap();
    assert!(tip.size.width <= px(384.) && tip.size.height > labeled.size.height, "{tip:?}");
}

#[::core::prelude::v1::test]
fn vault_list_drag_draws_a_two_pixel_primary_indicator() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for (id, label) in [("drag-a", "Alpha"), ("drag-b", "Beta")] {
        vault
            .upsert_host(Host {
                id: id.into(),
                label: label.into(),
                hostname: format!("{id}.invalid"),
                ..Default::default()
            })
            .unwrap();
    }
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List), w, cx);
        });
        w.render_frame(cx);
    });
    let start = ui.debug_bounds("vault-host-card-drag-a").unwrap().center();
    let target = ui.debug_bounds("vault-host-card-drag-b").unwrap();
    let end = point(target.center().x, target.top() + px(4.));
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
    for pos in [start + point(px(0.), px(8.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position: pos,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        frame(&mut ui);
    }
    let line = ui
        .debug_bounds("vault-drop-indicator-before-host-drag-b")
        .expect("before indicator");
    assert_eq!(line.size.height, px(2.), "{line:?}");
    assert!((line.size.width - (target.size.width - px(16.))).abs() < px(2.), "{line:?} {target:?}");
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("vault-drop-indicator-before-host-drag-b").is_none());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn stats_follow_session_controls_and_system_shell_has_no_extra_header() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let sid = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        let id = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        let session = s.workspace_controller.sessions.get_session(&id).unwrap();
        session.update(cx, |session, cx| {
            session.config.show_host_info_bar = true;
            session.config.show_server_stats = true;
            session.stats = Some(netcatty_terminal::ServerStats::default());
            cx.notify();
        });
        id
    }));
    let stats_id = Box::leak(format!("terminal-server-stats-{sid}").into_boxed_str());
    super::ui_test_support::wait(&mut ui, "inline stats", |ui| ui.debug_bounds(stats_id).is_some());
    let controls = ui.debug_bounds(Box::leak(format!("terminal-host-controls-{sid}").into_boxed_str())).unwrap();
    let stats = ui.debug_bounds(stats_id).unwrap();
    assert!((0.0..=16.0).contains(&(stats.left() - controls.right()).as_f32()));
    assert!(ui.debug_bounds("terminal-toolbar-Sftp").unwrap().left() >= stats.right());
    let handle = ui.update(|_, cx| {
        let terminal = shell.update(cx, |s, cx| {
            s.workspace_controller.spawn_tmux_popup(&sid, "popup-test", "shell", "pwd".into(), cx).unwrap()
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| super::system_actions::SystemCommandPopup {
                lock: SecondaryWindowLock::new(shell.clone(), shell.read(cx).lock_screen_snapshot(cx), w, cx),
                terminal,
                title: "shell".into(),
            })
        }).unwrap().0
    });
    let mut popup = VisualTestContext::from_window(handle, &app);
    frame(&mut popup);
    let grid = popup.debug_bounds("terminal-grid-popup-test").unwrap();
    assert!(grid.top() < px(5.), "{grid:?}");
    assert!(popup.debug_bounds("terminal-toolbar-Sftp").is_none());
    assert!(popup.debug_bounds("terminal-topbar-title-popup-test").is_none());
    assert!(popup.debug_bounds("terminal-compact-toggle-popup-test").is_none());

    super::ui_test_support::wait(&mut ui, "connected", |ui| {
        ui.read(|cx| shell.read(cx).tabs[0].status == SessionStatus::Connected)
    });
    let moved = ui.update(|w, cx| shell.update(cx, |s, cx| {
        let tab = s.active_tab_id.clone();
        s.handle_overlay_action(OverlayAction::TabMoveToNewWindow(tab), w, cx);
        s.terminal_popups.get_by_attach_session(&sid).unwrap().clone()
    }));
    let moved_handle = moved.handle.unwrap();
    let mut detached = VisualTestContext::from_window(moved_handle, &app);
    frame(&mut detached);
    assert!(detached.debug_bounds("terminal-popup-dock-btn").is_some());
    assert!(detached.debug_bounds("terminal-toolbar-Sftp").is_none());
    super::ui_test_support::click(&mut detached, "terminal-popup-dock-btn");
    frame(&mut ui);
    assert!(ui.debug_bounds("terminal-toolbar-Sftp").is_some());
    assert!(ui.debug_bounds(stats_id).is_some());
}
