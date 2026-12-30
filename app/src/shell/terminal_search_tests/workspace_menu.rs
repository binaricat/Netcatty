//! Actual pointer menus with restored mock sessions and a synthetic title stream.
use super::*;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn right(ui: &mut VisualTestContext, id: &'static str) {
    frame(ui);
    let pos = ui
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
    frame(ui);
}

#[::core::prelude::v1::test]
fn workspace_menu_resolves_live_detach_titles_without_retargeting() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1100.), px(830.)));
    let first = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let (tx, rx) = async_channel::unbounded();
    let second = ui.update(|_, cx| {
        netcatty_terminal::session_title::Mode::All.publish(cx);
        let session = shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session("sess-other")
            .unwrap();
        session.update(cx, |s, cx| s.attach_stream(rx, cx));
        session
    });
    right(&mut ui, "workspace-tab-tab-local-lab");
    let menu_width =
        |ui: &mut VisualTestContext| ui.debug_bounds("top-tab-context-menu").unwrap().size.width;
    let before = menu_width(&mut ui);
    let title = "Nightly background worker on the staging host";
    tx.try_send(netcatty_terminal::TerminalByteEvent::Title(title.into()))
        .unwrap();
    frame(&mut ui);
    assert_eq!(
        ui.read(|cx| second.read(cx).display_title(cx).to_owned()),
        title
    );
    assert!(menu_width(&mut ui) > before);
    tx.try_send(netcatty_terminal::TerminalByteEvent::Title(
        "worker".repeat(160),
    ))
    .unwrap();
    frame(&mut ui);
    assert!(menu_width(&mut ui) <= px(1076.));
    let a = ui
        .debug_bounds("tab-ctx-detach-sess-tab-local-lab")
        .unwrap();
    let b = ui.debug_bounds("tab-ctx-detach-sess-other").unwrap();
    assert!(a.top() < b.top());
    click(&mut ui, "tab-ctx-detach-sess-other");
    frame(&mut ui);
    ui.read(|cx| {
        let ws = &shell.read(cx).workspace_controller;
        assert_eq!(
            ws.workspace_for_session(&first.read(cx).session.read(cx).session_id, cx),
            Some("tab-local-lab")
        );
        assert_ne!(
            ws.workspace_for_session("sess-other", cx).unwrap(),
            "tab-local-lab"
        );
        assert_eq!(ws.sessions.get_session("sess-other").unwrap(), second);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_menu_focus_row_right_click_selects_target_and_blocks_click_through() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1100.), px(830.)));
    ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let view = ui.read(|cx| {
        shell
            .read(cx)
            .workspace_controller
            .get_workspace("tab-local-lab")
            .unwrap()
    });
    ui.update(|_, cx| view.update(cx, |ws, cx| ws.toggle_view_mode(cx)));
    right(&mut ui, "focus-session-sess-other");
    assert_eq!(
        ui.read(|cx| view.read(cx).focused_session_id.clone()),
        "sess-other"
    );
    for key in [
        "focus-row-tabs.copyTab",
        "focus-row-tabs.copyTabToNewWindow",
        "focus-row-tabs.duplicateSession",
        "focus-row-terminal.menu.detach",
        "focus-row-common.rename",
        "focus-row-terminal.menu.reconnect",
        "focus-row-common.close",
    ] {
        assert!(ui.debug_bounds(key).is_some(), "missing {key}");
    }
    right(&mut ui, "terminal-file-drop-target");
    assert!(ui.debug_bounds("top-tab-context-menu").is_none());
    assert!(ui.read(|cx| view.read(cx).panes["sess-other"]
        .read(cx)
        .active_context_menu()
        .is_none()));
    right(&mut ui, "focus-session-sess-other");
    click(&mut ui, "focus-row-common.rename");
    ui.simulate_input("Worker");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.read(|cx| {
        let ws = view.read(cx);
        assert_eq!(
            ws.session("sess-other", cx)
                .unwrap()
                .read(cx)
                .custom_name
                .as_deref(),
            Some("Worker")
        );
        assert!(ws
            .session("sess-tab-local-lab", cx)
            .unwrap()
            .read(cx)
            .custom_name
            .is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_menu_split_right_click_detaches_only_the_other_live_session() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    let first = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let ws = ui.read(|cx| {
        shell
            .read(cx)
            .workspace_controller
            .get_workspace("tab-local-lab")
            .unwrap()
    });
    let other = ui.read(|cx| ws.read(cx).panes["sess-other"].clone());
    let other_session = ui.read(|cx| other.read(cx).session.clone());
    assert_eq!(
        ui.read(|cx| ws.read(cx).focused_session_id.clone()),
        "sess-tab-local-lab"
    );
    right(&mut ui, "workspace-terminal-pane-sess-other");
    ui.read(|cx| {
        assert_eq!(ws.read(cx).focused_session_id, "sess-other");
        assert!(first.read(cx).active_context_menu().is_none());
        assert!(other.read(cx).active_context_menu().is_some());
    });
    assert!(ui.debug_bounds("terminal-context-Close terminal").is_some());
    click(&mut ui, "terminal-context-Detach from workspace");
    frame(&mut ui);
    ui.read(|cx| {
        let controller = &shell.read(cx).workspace_controller;
        assert_eq!(controller.pane_count("tab-local-lab", cx), 1);
        assert_eq!(ws.read(cx).focused_session_id, "sess-tab-local-lab");
        assert_ne!(
            controller.workspace_for_session("sess-other", cx).unwrap(),
            "tab-local-lab"
        );
        assert_eq!(
            controller.sessions.get_session("sess-other").unwrap(),
            other_session
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn terminal_close_shortcuts_distinguish_tab_and_focused_split_by_scheme() {
    for (scheme, close_tab, close_pane) in [
        ("pc", "ctrl-w", "ctrl-shift-w"),
        ("mac", "cmd-w", "cmd-shift-w"),
    ] {
        for whole_tab in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
            ui.update(|w, cx| {
                let first = mount_fixture(&shell, true, w, cx);
                first.read(cx).focus_handle(cx).focus(w, cx);
                let mut settings = netcatty_domain::models::AppSettings::default();
                settings.extras.insert("hotkeyScheme".into(), scheme.into());
                crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
                w.render_frame(cx);
            });
            ui.simulate_keystrokes(if whole_tab { close_tab } else { close_pane });
            frame(&mut ui);
            ui.read(|cx| {
                let s = shell.read(cx);
                assert!(s
                    .workspace_controller
                    .sessions
                    .get_session("sess-tab-local-lab")
                    .is_none());
                assert_eq!(
                    s.workspace_controller
                        .sessions
                        .get_session("sess-other")
                        .is_none(),
                    whole_tab
                );
                assert_eq!(s.tabs.is_empty(), whole_tab);
            });
            app.quit();
        }
    }
}

#[::core::prelude::v1::test]
fn workspace_broadcast_single_restored_pane_keeps_compose_bar_after_sibling_closes() {
    use netcatty_terminal::BroadcastScope;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1100.), px(830.)));
    let pane = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let session = ui.update(|_, cx| {
        let session = pane.read(cx).session.clone();
        session.update(cx, |s, cx| s.set_compose_open(true, cx));
        session
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("workspace-compose-panel").is_some());
    click(&mut ui, "compose-command-input");
    ui.simulate_input("saved draft");
    frame(&mut ui);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.close_terminal_pane("tab-local-lab", "sess-other", cx);
            let tabs = &s.workspace_controller;
            assert!(tabs.is_explicit_workspace("tab-local-lab"));
            assert_eq!(tabs.pane_count("tab-local-lab", cx), 1);
        });
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("workspace-compose-panel").is_some());
    assert!(ui.debug_bounds("compose-command-input").is_some());
    let group = ui.read(|cx| {
        let s = session.read(cx);
        assert_eq!(s.compose.draft, "saved draft");
        s.compose_group().unwrap().clone()
    });
    assert!(!group.has_multiple_members());
    assert!(!group.compose_target());
    click(&mut ui, "compose-send-target");
    assert!(group.compose_target());
    assert_eq!(group.scope(), BroadcastScope::Off);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tabs = &s.workspace_controller;
            tabs.set_broadcast_scope("tab-local-lab", BroadcastScope::Off, cx);
            assert!(!group.compose_target());
            assert!(tabs.toggle_broadcast("tab-local-lab", cx));
        });
    });
    assert_eq!(group.scope(), BroadcastScope::Workspace);
    assert!(group.compose_target());
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_broadcast_restore_omits_external_tab_and_keeps_mixed_and_empty_workspace() {
    for split in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
        ui.update(|w, cx| mount_fixture(&shell, split, w, cx));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let id = "tab-local-lab";
                let agent = "sess-tab-local-lab";
                let tab = s.tabs.iter_mut().find(|t| t.id == id).unwrap();
                tab.title = "mock-agent".into();
                tab.address = Some("mock-agent".into());
                tab.host_id = Some("mock-agent".into());
                s.local_sessions
                    .entry(id.into())
                    .or_default()
                    .local_shell_name = Some("mock-agent".into());
                let ws = s.workspace_controller.get_workspace(id).unwrap();
                if split {
                    ws.update(cx, |w, _| {
                        w.custom_name = Some("Pinned".into());
                        w.anchor_chat_id = Some("anchor".into());
                    });
                }
                let session = s.workspace_controller.sessions.get_session(agent).unwrap();
                session.update(cx, |p, _| {
                    p.custom_name = Some("mock-agent".into());
                    p.session_font_size = Some(17.);
                    p.cwd = Some("/mock-agent".into());
                });
                s.workspace_controller.mark_external_mcp_owned(agent, cx);
                let save = |cx: &App| {
                    s.persist_session_tabs(cx);
                    let saved = s
                        .settings_runtime
                        .as_ref()
                        .unwrap()
                        .load_session_restore()
                        .unwrap();
                    let raw = serde_json::to_string(&saved).unwrap();
                    assert!(!raw.contains("mock-agent"), "{raw}");
                    assert!(!raw.contains(agent), "{raw}");
                    saved
                };
                let mixed = save(cx);
                if !split {
                    assert!(mixed.tabs.is_empty());
                    assert!(mixed.workspaces.is_empty());
                    assert_eq!(mixed.active_tab_id.as_deref(), Some(VAULT_TAB_ID));
                    return;
                }
                let layout = &mixed.workspaces[id];
                assert_eq!(layout.root.collect_session_ids(), vec!["sess-other"]);
                assert_eq!(layout.focused_session_id, "sess-other");
                assert_eq!(layout.anchor_chat_id.as_deref(), Some("anchor"));
                assert_eq!(mixed.tabs[0].protocol, "local");
                s.workspace_controller
                    .mark_external_mcp_owned("sess-other", cx);
                let empty = save(cx);
                let layout = &empty.workspaces[id];
                assert_eq!(empty.active_tab_id.as_deref(), Some(id));
                assert_eq!(empty.tabs[0].title, "Pinned");
                assert!(layout.explicit_workspace && layout.panes.is_empty());
                assert!(layout.focus_session_order.is_empty());
                assert!(layout.focused_session_id.is_empty());
                assert_eq!(layout.root.pane_count(), 0);
                assert_eq!(layout.anchor_chat_id.as_deref(), Some("anchor"));
                assert_eq!(layout.custom_name.as_deref(), Some("Pinned"));
                assert_eq!(ws.read(cx).root.pane_count(), 2);
                assert_eq!(save(cx).workspaces[id], *layout);

                // Remount the read-back files into independent controllers.
                // Restored local sessions are dormant until an explicit reconnect.
                for data in [&mixed, &empty] {
                    let mut next =
                        crate::runtime::workspace_runtime::LiveWorkspaceController::default();
                    let saved = &data.workspaces[id];
                    let specs = saved
                        .panes
                        .keys()
                        .map(|sid| {
                            (
                                sid.clone(),
                                TerminalLaunchSpec::Local(LocalPtyConfig::default()),
                            )
                        })
                        .collect();
                    let reopened = next
                        .open_workspace_layout(
                            id,
                            saved,
                            specs,
                            None,
                            s.current_terminal_theme(cx),
                            cx,
                        )
                        .unwrap();
                    assert!(next.is_explicit_workspace(id));
                    assert!(next.sessions.get_session(agent).is_none());
                    assert_eq!(
                        reopened.read(cx).root.collect_session_ids(),
                        saved.root.collect_session_ids()
                    );
                    assert_eq!(reopened.read(cx).anchor_chat_id.as_deref(), Some("anchor"));
                    assert_eq!(
                        reopened.read(cx).focused_session_id,
                        saved.focused_session_id
                    );
                    if let Some(remaining) = next.sessions.get_session("sess-other") {
                        assert!(remaining.read(cx).restore_disconnected);
                        assert!(!remaining.read(cx).is_external_mcp_owned());
                    }
                    next.close_all(cx);
                }
            });
        });
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn workspace_reopen_preserves_standalone_name_zoom_and_dynamic_workspace_title() {
    for (split, generated, fixed, before, after) in [
        (false, false, None, "Build", "Changed"),
        (true, true, None, "Build/Logs", "Changed/Logs"),
        (true, false, None, "Build", "Changed"),
        (true, false, Some("Workspace"), "Workspace", "Workspace"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
        ui.update(|w, cx| mount_fixture(&shell, split, w, cx));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let id = "tab-local-lab";
                let ws = s.workspace_controller.get_workspace(id).unwrap();
                if split {
                    ws.update(cx, |w, _| {
                        w.generated_title = generated;
                        w.custom_name = fixed.map(str::to_owned);
                    });
                }
                for (sid, name) in [("sess-tab-local-lab", "Build"), ("sess-other", "Logs")] {
                    if let Some(session) = s.workspace_controller.sessions.get_session(sid) {
                        session.update(cx, |p, _| {
                            p.custom_name = Some(name.into());
                            p.session_font_size = Some(19.);
                        });
                    }
                }
                assert_eq!(s.presented_terminal_tabs(cx)[0].title, before);
                s.close_tab(id, cx);
                // Defer transport startup until Vault hydration and mount the
                // reopened layout on paused local sessions without a shell.
                let _vault = s.vault_runtime.take();
                assert!(s.reopen_last_closed_tab(cx));
                assert_ne!(s.active_tab_id, id);
                let saved = s.restored_workspaces.remove(&s.active_tab_id).unwrap();
                let specs = saved
                    .panes
                    .keys()
                    .map(|sid| {
                        (
                            sid.clone(),
                            TerminalLaunchSpec::Local(LocalPtyConfig::default()),
                        )
                    })
                    .collect();
                let reopened = s
                    .workspace_controller
                    .open_workspace_layout(
                        &s.active_tab_id,
                        &saved,
                        specs,
                        None,
                        s.current_terminal_theme(cx),
                        cx,
                    )
                    .unwrap();
                let view = reopened.read(cx);
                assert_eq!(view.generated_title, generated);
                assert_eq!(view.custom_name.as_deref(), fixed);
                let sid = view.root.collect_session_ids()[0].clone();
                let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
                assert!(session.read(cx).restore_disconnected);
                assert_eq!(session.read(cx).custom_name.as_deref(), Some("Build"));
                assert_eq!(session.read(cx).session_font_size, Some(19.));
                assert_eq!(s.presented_terminal_tabs(cx)[0].title, before);
                session.update(cx, |p, _| p.custom_name = Some("Changed".into()));
                assert_eq!(s.presented_terminal_tabs(cx)[0].title, after);
                if generated {
                    let tabs = s.presented_terminal_tabs(cx);
                    assert!(s.quick_switcher_items(&[], &tabs, cx).iter().any(|row| matches!(
                        row, QuickSwitcherItem::SelectTab { tab_id, title, workspace: true, .. }
                            if tab_id == &s.active_tab_id && title == after
                    )));
                }
            });
        });
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn workspace_menu_external_mcp_tab_label_survives_live_title_rename_and_mode_changes() {
    use netcatty_terminal::session_title::Mode;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
    let (tx, rx) = async_channel::unbounded();
    let session = ui.update(|_, cx| {
        Mode::All.publish(cx);
        let session = pane.read(cx).session.clone();
        session.update(cx, |s, cx| s.attach_stream(rx, cx));
        session
    });
    tx.try_send(netcatty_terminal::TerminalByteEvent::Title("htop".into()))
        .unwrap();
    frame(&mut ui);
    ui.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.presented_terminal_tabs(cx)[0].title, "htop");
            shell
                .workspace_controller
                .mark_external_mcp_owned("sess-tab-local-lab", cx);
            assert_eq!(shell.presented_terminal_tabs(cx)[0].title, "[AI] Lab");
            session.update(cx, |s, _| s.custom_name = Some("Renamed".into()));
            Mode::Off.publish(cx);
            assert_eq!(shell.presented_terminal_tabs(cx)[0].title, "[AI] Renamed");
            assert_eq!(session.read(cx).custom_name.as_deref(), Some("Renamed"));
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_menu_explicit_single_pane_tab_cannot_be_dragged_out_of_its_anchor() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let source = "tab-local-lab";
            let ws = s.workspace_controller.get_workspace(source).unwrap();
            ws.update(cx, |w, _| w.anchor_chat_id = Some("pinned".into()));
            s.detach_terminal_pane(source, "sess-other", cx);
            let detached = s.active_tab_id.clone();
            let tabs = s.presented_terminal_tabs(cx);
            let items = s.quick_switcher_items(&[], &tabs, cx);
            for (id, expected) in [(source, true), (detached.as_str(), false)] {
                assert!(items.iter().any(|row| matches!(
                    row, QuickSwitcherItem::SelectTab { tab_id, workspace, .. }
                        if tab_id == id && *workspace == expected
                )));
            }
            let target = s.workspace_controller.get_workspace(&detached).unwrap();
            let hint = |sid: &str| SplitDropHint {
                target_session_id: sid.into(),
                position: SplitDropPosition::Right,
            };
            s.update_tab_drag_over_workspace(source, point(px(200.), px(200.)), cx);
            assert!(target.read(cx).external_drag_source().is_none());
            target.update(cx, |w, _| w.drop_hint = Some(hint("sess-other")));
            s.drop_tab_on_workspace(source, cx);
            assert!(target.read(cx).drop_hint.is_none());
            assert_eq!(
                ws.read(cx).root.collect_session_ids(),
                vec!["sess-tab-local-lab"]
            );
            assert_eq!(
                target.read(cx).root.collect_session_ids(),
                vec!["sess-other"]
            );
            assert_eq!(ws.read(cx).anchor_chat_id.as_deref(), Some("pinned"));
            // Reversing the gesture is valid: the detached tab is an orphan.
            s.set_active_tab_id(source.into());
            ws.update(cx, |w, _| w.drop_hint = Some(hint("sess-tab-local-lab")));
            s.drop_tab_on_workspace(&detached, cx);
            assert_eq!(s.active_tab_id, source);
            assert!(s.workspace_controller.get_workspace(&detached).is_none());
            assert_eq!(ws.read(cx).root.pane_count(), 2);
            assert_eq!(ws.read(cx).anchor_chat_id.as_deref(), Some("pinned"));
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_tab_badge_and_activity_slot_keep_electron_dimensions() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1100.), px(830.)));
    ui.update(|w, cx| {
        mount_fixture(&shell, true, w, cx);
        shell.update(cx, |s, cx| {
            // The active workspace consumes its notifications on every render.
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.session_activity.insert("sess-other".into());
            cx.notify();
        });
    });
    for ms in [0, 350, 350] {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
        frame(&mut ui);
        let tab = ui.debug_bounds("workspace-tab-tab-local-lab").unwrap();
        assert!((px(150.)..=px(260.)).contains(&tab.size.width));
        assert_eq!(tab.size.height, px(28.));
        let count = ui.debug_bounds("workspace-tab-pane-count-tab-local-lab").unwrap();
        assert_eq!(count.size.width, px(22.));
        assert!((count.size.height - px(19.33)).abs() < px(1.));
        let dot = ui.debug_bounds("tab-activity-dot-tab-local-lab").unwrap();
        assert_eq!(dot.size, size(px(8.), px(8.)));
        assert_eq!(count.left() - dot.right(), px(6.));
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id("tab-local-lab".into());
        cx.notify();
    }));
    frame(&mut ui);
    assert!(ui.debug_bounds("tab-activity-dot-tab-local-lab").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_generated_title_follows_vault_rename_except_custom_panes() {
    use crate::chrome::vault::VaultListItem;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = vec![netcatty_domain::models::Host {
                id: "h".into(),
                hostname: "example.invalid".into(),
                label: "Before".into(),
                ..Default::default()
            }];
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            let ws = s.workspace_controller.get_workspace("tab-local-lab").unwrap();
            ws.update(cx, |ws, _| {
                ws.generated_title = true;
                ws.custom_name = None;
            });
            for id in ["sess-tab-local-lab", "sess-other"] {
                let pane = s.workspace_controller.sessions.get_session(id).unwrap();
                pane.update(cx, |p, _| {
                    p.host_id = Some("h".into());
                    p.custom_name = (id == "sess-other").then(|| "Logs".to_owned());
                    p.label = p.custom_name.clone().unwrap_or_else(|| "Before".into());
                });
            }
            assert_eq!(s.presented_terminal_tabs(cx)[0].title, "Before/Logs");
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.begin_vault_name(VaultListItem::Host("h".into()), w, cx);
        });
    });
    frame(&mut ui);
    ui.simulate_input("After");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.presented_terminal_tabs(cx)[0].title, "After/Logs");
            let other = s.workspace_controller.sessions.get_session("sess-other").unwrap();
            assert_eq!(other.read(cx).label, "Logs");
            let store = s.vault_runtime.as_mut().unwrap();
            store.rename_host("h", "Synced").unwrap();
            s.refresh_all_terminal_configs(cx);
            assert_eq!(s.presented_terminal_tabs(cx)[0].title, "Synced/Logs");
        });
    });
    drop(app);
}

#[::core::prelude::v1::test]
fn workspace_generated_title_separates_live_labels_from_search_and_rename() {
    use netcatty_terminal::session_title::Mode;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let first = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    let (tx, rx) = async_channel::unbounded();
    ui.update(|_, cx| {
        Mode::All.publish(cx);
        let sessions = &shell.read(cx).workspace_controller;
        let ws = sessions.get_workspace("tab-local-lab").unwrap();
        let other = sessions.sessions.get_session("sess-other").unwrap();
        ws.update(cx, |view, _| {
            view.generated_title = true;
            view.custom_name = None;
        });
        let session = first.read(cx).session.clone();
        session.update(cx, |s, cx| {
            s.label = "Build".into();
            s.attach_stream(rx, cx);
        });
        other.update(cx, |s, _| s.custom_name = Some("Logs".into()));
    });
    tx.try_send(netcatty_terminal::TerminalByteEvent::Title("htop".into())).unwrap();
    frame(&mut ui);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tabs = s.presented_terminal_tabs(cx);
            assert_eq!(tabs[0].title, "htop/Logs");
            assert!(s.quick_switcher_items(&[], &tabs, cx).iter().any(|row| matches!(
                row, QuickSwitcherItem::SelectTab { title, workspace: true, .. }
                    if title == "Build/Logs"
            )));
            for mode in [Mode::Off, Mode::Agent] {
                mode.publish(cx);
                assert_eq!(s.presented_terminal_tabs(cx)[0].title, "Build/Logs");
            }
        });
    });
    tx.try_send(netcatty_terminal::TerminalByteEvent::Title(
        "⠋ [!] Action Required · Codex waiting".into(),
    ))
    .unwrap();
    frame(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.presented_terminal_tabs(cx)[0].title, "Codex waiting/Logs");
            s.begin_session_name("tab-local-lab", w, cx);
            let input = s.inline_rename_field_for_tab("tab-local-lab").unwrap();
            assert_eq!(input.read(cx).value().as_str(), "Build/Logs");
            input.update(cx, |i, cx| i.set_value("Release", w, cx));
            s.save_session_name(cx);
            assert_eq!(s.presented_terminal_tabs(cx)[0].title, "Release");
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_sibling_click_keeps_the_first_panes_history_preview() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    let first = ui.update(|w, cx| mount_fixture(&shell, true, w, cx));
    frame(&mut ui);
    ui.update(|w, cx| {
        first.read(cx).focus_handle(cx).focus(w, cx);
        let engine = &first.read(cx).session.read(cx).engine;
        engine.feed_bytes(&b"build step complete\r\n".repeat(200));
        engine.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006hlive");
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("shift-pageup");
    frame(&mut ui);
    let preview = ui.debug_bounds("terminal-history-preview").unwrap();
    click(&mut ui, "workspace-terminal-pane-sess-other");
    frame(&mut ui);
    ui.read(|cx| {
        let ws = shell.read(cx).workspace_controller.get_workspace("tab-local-lab").unwrap();
        assert_eq!(ws.read(cx).focused_session_id, "sess-other");
    });
    assert_eq!(ui.debug_bounds("terminal-history-preview"), Some(preview));
    click(&mut ui, "terminal-history-preview");
    frame(&mut ui);
    assert!(ui.debug_bounds("terminal-history-preview").is_none());
    app.quit();
}
