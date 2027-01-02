use super::{ui_test_support::window, *};
use crate::chrome::side_panel::{domain_tool_id, MagnifiedSidePanelPane, SidePanelPluginPage};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::side_panel::{BuiltinSidePanelTool, SidePanelTool as DomainSidePanelTool};
use netcatty_terminal::{SplitDirection, SplitWorkspaceNode};

fn tool_on(shell: &NetcattyShell, tab: &str) -> Option<String> {
    shell
        .side_panel_state
        .tab_open_tools
        .get(tab)
        .map(|tool| domain_tool_id(tool).to_owned())
}

fn relocate_side_panel(shell: &mut NetcattyShell, from: &str, to: &str) {
    let state = &mut shell.side_panel_state;
    if let Some(value) = state.tab_layouts.remove(from) {
        state.tab_layouts.insert(to.to_owned(), value);
    }
    if let Some(value) = state.tab_open_tools.remove(from) {
        state.tab_open_tools.insert(to.to_owned(), value);
    }
    if let Some(value) = state.tab_last_tool.remove(from) {
        state.tab_last_tool.insert(to.to_owned(), value);
    }
    if let Some(note) = state.notes.open_by_tab.remove(from) {
        state.notes.open_by_tab.insert(to.to_owned(), note);
    }
    if let Some(pane) = state.tab_magnified_pane.remove(from) {
        state.tab_magnified_pane.insert(to.to_owned(), pane);
    }
    for mounted in state.mounted_tabs_by_tool.values_mut() {
        if let Some(slot) = mounted.iter().position(|id| id == from) {
            mounted[slot] = to.to_owned();
        }
    }
}

fn host_entry(id: &str, protocol: HostProtocol) -> HostEntry {
    HostEntry {
        group: None,
        companion_rdp: false,
        companion_vnc: false,
        vault_index: 0,
        notes: None,
        avatar: None,
        id: id.into(),
        label: id.into(),
        hostname: "10.1.2.3".into(),
        username: "root".into(),
        port: protocol.default_port(),
        distro: "linux".into(),
        protocol,
        domain: None,
        local_shell_name: None,
        tags: Vec::new(),
        created_at: 0,
    }
}

#[::core::prelude::v1::test]
fn convert_and_detach_remap_side_panel_and_close_prunes_it() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();

    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            let session = s
                .workspace_controller
                .focused_session_id(&tab, cx)
                .expect("local session");
            s.side_panel_state.switch_active_tab(tab.clone());
            s.side_panel_state.open_tool(SidePanelTool::Notes);
            s.side_panel_state
                .notes
                .open_by_tab
                .insert(tab.clone(), "note-1".into());
            s.side_panel_state.tab_magnified_pane.insert(
                tab.clone(),
                MagnifiedSidePanelPane {
                    pane_id: "notes-pane".into(),
                    tool: DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Notes),
                },
            );
            relocate_side_panel(s, &tab, &session);
            assert!(s.side_panel_state.tab_layouts.contains_key(&session));
            assert!(!s.side_panel_state.tab_layouts.contains_key(&tab));

            s.handle_overlay_action(
                OverlayAction::TabConvertToWorkspace(tab.clone()),
                window,
                cx,
            );
            assert!(s.workspace_tab_ids.contains(&tab));
            assert_eq!(tool_on(s, &tab).as_deref(), Some("notes"));
            assert_eq!(tool_on(s, &session).as_deref(), Some("notes"));
            assert_eq!(
                s.side_panel_state
                    .notes
                    .open_by_tab
                    .get(&tab)
                    .map(String::as_str),
                Some("note-1")
            );
            assert_eq!(
                s.side_panel_state
                    .notes
                    .open_by_tab
                    .get(&session)
                    .map(String::as_str),
                Some("note-1")
            );
            assert!(s.side_panel_state.tab_magnified_pane.contains_key(&tab));
            assert!(!s.side_panel_state.tab_magnified_pane.contains_key(&session));
            assert!(s
                .side_panel_state
                .mounted_tabs_by_tool
                .get(&SidePanelTool::Notes)
                .is_some_and(|ids| ids.iter().any(|id| id == &tab)));
        });
    });

    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            assert!(!s.workspace_tab_ids.contains(&tab));
            let session = s
                .workspace_controller
                .focused_session_id(&tab, cx)
                .expect("implicit session");
            s.side_panel_state.switch_active_tab(tab.clone());
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.side_panel_state.tab_magnified_pane.insert(
                tab.clone(),
                MagnifiedSidePanelPane {
                    pane_id: "sftp-pane".into(),
                    tool: DomainSidePanelTool::Builtin(BuiltinSidePanelTool::Sftp),
                },
            );
            let before: Vec<String> = s.tabs.iter().map(|item| item.id.clone()).collect();
            s.handle_overlay_action(
                OverlayAction::TabDetachSession {
                    tab_id: tab.clone(),
                    session_id: session,
                },
                window,
                cx,
            );
            assert!(s.tabs.iter().all(|item| item.id != tab));
            assert!(!s.side_panel_state.tab_layouts.contains_key(&tab));
            assert!(!s.side_panel_state.tab_magnified_pane.contains_key(&tab));
            let detached = s
                .tabs
                .iter()
                .map(|item| item.id.clone())
                .find(|id| !before.iter().any(|old| old == id))
                .expect("detached orphan tab");
            assert_eq!(tool_on(s, &detached).as_deref(), Some("sftp"));
            assert!(s
                .side_panel_state
                .tab_magnified_pane
                .contains_key(&detached));

            s.close_tab(&detached, cx);
            assert!(s.tabs.iter().all(|item| item.id != detached));
            assert!(!s.side_panel_state.tab_layouts.contains_key(&detached));
            assert!(!s.side_panel_state.tab_open_tools.contains_key(&detached));
            assert!(!s
                .side_panel_state
                .tab_magnified_pane
                .contains_key(&detached));
            assert!(s
                .side_panel_state
                .mounted_tabs_by_tool
                .values()
                .all(|ids| ids.iter().all(|id| id != &detached)));
        });
    });

    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            s.on_split_action(true, cx);
            s.on_split_action(true, cx);
            let workspace = s
                .workspace_controller
                .get_workspace(&tab)
                .expect("workspace");
            let ids = workspace.read(cx).root.collect_session_ids();
            assert_eq!(ids.len(), 3, "two splits should leave three live panes");
            workspace.update(cx, |view, cx| {
                view.root = SplitWorkspaceNode::Split {
                    id: "flat-root".into(),
                    direction: SplitDirection::Horizontal,
                    sizes: vec![0.5, 0.3, 0.2],
                    children: ids
                        .iter()
                        .map(|id| SplitWorkspaceNode::pane(id.clone()))
                        .collect(),
                };
                view.focus_session_order = ids.clone();
                view.focused_session_id = ids[1].clone();
                cx.notify();
            });
            s.side_panel_state.switch_active_tab(tab.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            let before: Vec<String> = s.tabs.iter().map(|item| item.id.clone()).collect();
            s.handle_overlay_action(
                OverlayAction::TabDetachSession {
                    tab_id: tab.clone(),
                    session_id: ids[1].clone(),
                },
                window,
                cx,
            );
            let view = s
                .workspace_controller
                .get_workspace(&tab)
                .expect("workspace survives")
                .read(cx);
            match &view.root {
                SplitWorkspaceNode::Split { id, sizes, .. } => {
                    assert_eq!(id, "flat-root");
                    assert_eq!(sizes, &vec![0.5, 0.5]);
                }
                SplitWorkspaceNode::Pane { .. } => {
                    panic!("removing one of three panes must stay a split")
                }
            }
            assert_eq!(view.focused_session_id, ids[0]);
            assert_eq!(
                view.focus_session_order,
                vec![ids[0].clone(), ids[2].clone()]
            );
            assert_eq!(tool_on(s, &tab).as_deref(), Some("history"));
            let detached = s
                .tabs
                .iter()
                .map(|item| item.id.clone())
                .find(|id| !before.iter().any(|old| old == id))
                .expect("detached member tab");
            assert!(tool_on(s, &detached).is_none());
            assert!(s.workspace_tab_ids.contains(&tab));
        });
    });

    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    ui.run_until_parked();
    app.quit();
}

#[::core::prelude::v1::test]
fn remote_desktop_toolbar_follows_protocol_and_keeps_plugin_tools() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let plugin = DomainSidePanelTool::PluginView("plugin-view:db-inspector".into());

    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.ungrouped_hosts
                .push(host_entry("ssh-host", HostProtocol::Ssh));
            s.ungrouped_hosts
                .push(host_entry("rdp-host", HostProtocol::Rdp));
            s.ungrouped_hosts
                .push(host_entry("vnc-host", HostProtocol::Vnc));
            s.tabs.push(WorkTabItem {
                id: "tab-companion-rdp".into(),
                title: "Companion".into(),
                kind: WorkTabKind::Rdp,
                distro: None,
                host_id: Some("ssh-host".into()),
                address: Some("10.1.2.3".into()),
                status: SessionStatus::Connected,
            });
            s.tabs.push(WorkTabItem {
                id: "tab-native-rdp".into(),
                title: "Native RDP".into(),
                kind: WorkTabKind::Rdp,
                distro: None,
                host_id: Some("rdp-host".into()),
                address: Some("10.1.2.3".into()),
                status: SessionStatus::Connected,
            });
            s.tabs.push(WorkTabItem {
                id: "tab-native-vnc".into(),
                title: "Native VNC".into(),
                kind: WorkTabKind::Vnc,
                distro: None,
                host_id: Some("vnc-host".into()),
                address: Some("10.1.2.3".into()),
                status: SessionStatus::Connected,
            });
            s.side_panel_state.plugin_pages.push(SidePanelPluginPage {
                tool: plugin.clone(),
                plugin_id: "db".into(),
                view_id: "inspector".into(),
                plugin_name: "DB".into(),
                title: "Inspector".into(),
            });
            s.side_panel_state
                .tab_layout
                .sync_plugin_tools(&[plugin.clone()]);
        });
    });

    let show = |ui: &mut VisualTestContext, tab: &str| {
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.set_active_tab_id(tab.to_owned());
                s.side_panel_state.switch_active_tab(tab.to_owned());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            });
        });
        ui.update(|window, cx| window.render_frame(cx));
    };

    show(&mut ui, "tab-companion-rdp");
    ui.update(|_, cx| {
        let shell = shell.read(cx);
        let state = &shell.side_panel_state;
        assert_eq!(state.focused_session_protocol.as_deref(), Some("rdp"));
        assert!(state.remote_desktop_companion_sftp);
        assert!(
            state.open,
            "side panel closed; active={} tools={:?}",
            shell.active_tab_id,
            state
                .available_domain_tools()
                .iter()
                .map(domain_tool_id)
                .collect::<Vec<_>>()
        );
    });
    assert!(
        ui.debug_bounds("terminal-side-panel-root").is_some(),
        "side panel root missing; ai={:?} sftp={:?}",
        ui.debug_bounds("sp-toolbar-tool-ai"),
        ui.debug_bounds("sp-toolbar-tool-sftp")
    );
    assert!(ui.debug_bounds("sp-toolbar-tool-ai").is_some());
    assert!(ui.debug_bounds("sp-toolbar-tool-notes").is_some());
    assert!(ui.debug_bounds("sp-toolbar-tool-sftp").is_some());
    assert!(ui
        .debug_bounds("sp-toolbar-tool-plugin-view:db-inspector")
        .is_some());
    assert!(ui.debug_bounds("sp-toolbar-tool-browser").is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-scripts").is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-system").is_none());
    ui_test_support::click(&mut ui, "sp-toolbar-tool-plugin-view:db-inspector");
    ui.update(|_, cx| {
        assert_eq!(
            shell.read(cx).side_panel_state.focused_domain_tool(),
            Some(plugin.clone())
        );
    });

    show(&mut ui, "tab-native-rdp");
    ui.update(|_, cx| {
        let state = &shell.read(cx).side_panel_state;
        assert_eq!(state.focused_session_protocol.as_deref(), Some("rdp"));
        assert!(!state.remote_desktop_companion_sftp);
    });
    assert!(ui.debug_bounds("sp-toolbar-tool-ai").is_some());
    assert!(ui
        .debug_bounds("sp-toolbar-tool-plugin-view:db-inspector")
        .is_some());
    assert!(ui.debug_bounds("sp-toolbar-tool-sftp").is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-history").is_none());

    show(&mut ui, "tab-native-vnc");
    ui.update(|_, cx| {
        let state = &shell.read(cx).side_panel_state;
        assert_eq!(state.focused_session_protocol.as_deref(), Some("vnc"));
        assert!(!state.remote_desktop_companion_sftp);
        assert!(state.available_domain_tools().contains(&plugin));
    });
    assert!(ui
        .debug_bounds("sp-toolbar-tool-plugin-view:db-inspector")
        .is_some());
    assert!(ui.debug_bounds("sp-toolbar-tool-sftp").is_none());
    assert!(ui.debug_bounds("sp-toolbar-tool-theme").is_none());
}

#[::core::prelude::v1::test]
fn browser_local_auto_open_mounts_and_closing_panel_unmounts_it() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            let session = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            s.side_panel_state.switch_active_tab(tab.clone());
            let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
            prefs.local_shell_side_panel_auto_open = true;
            prefs.local_shell_side_panel_auto_open_tab = Some("browser".into());
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("browser"));
            assert!(s.side_panel_state.mounted_tabs_by_tool[&SidePanelTool::HostBrowser].contains(&tab));
            s.select_browser_session(w, cx);
            s.side_panel_state.browser.url = "https://example.invalid/".into();
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.select_browser_session(w, cx);
            assert!(!s.side_panel_state.mounted_tabs_by_tool[&SidePanelTool::HostBrowser].contains(&tab));
            assert!(s.side_panel_state.browser.url.is_empty());
            s.close_tab(&tab, cx);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn panel_preset_precedes_default_sftp_only_when_auto_open_is_enabled() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let tab = s.active_tab_id.clone();
            let session = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            s.side_panel_state.switch_active_tab(tab.clone());
            s.side_panel_state.open_tool(SidePanelTool::Notes);
            let original = s.side_panel_state.focused_pane_id.clone();
            s.handle_side_panel_action(SidePanelAction::SaveLayoutAsDefault, window, cx);
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert!(s.side_panel_state.active_layout().is_none());

            let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
            prefs.local_shell_side_panel_auto_open = true;
            prefs.local_shell_side_panel_auto_open_tab = Some("sftp".into());
            prefs.terminal_side_panel_auto_open = false;
            prefs.terminal_side_panel_auto_open_tab = Some("sftp".into());
            // Preset writes reload preferences from disk, as in a separate settings window.
            s.settings_runtime.as_ref().unwrap().save().unwrap();
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("notes"));
            assert_ne!(original, s.side_panel_state.focused_pane_id);

            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            let terminal = s.workspace_controller.sessions.get_session(&session).unwrap();
            terminal.update(cx, |t, _| t.protocol = "ssh".into());
            for (auto_open, sftp_auto_open, expected) in [
                (false, false, None),
                (false, true, Some("sftp")),
                (true, true, Some("notes")),
            ] {
                let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
                prefs.terminal_side_panel_auto_open = auto_open;
                prefs.sftp_auto_open_sidebar = sftp_auto_open;
                s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
                assert_eq!(tool_on(s, &tab).as_deref(), expected);
                s.side_panel_state.apply(SidePanelAction::ClosePanel);
            }
            let runtime = s.settings_runtime.as_mut().unwrap();
            runtime.settings_mut().terminal_side_panel_auto_open = true;
            runtime.settings_mut().sftp_auto_open_sidebar = false;
            runtime.save().unwrap();
            s.vault_runtime.as_mut().unwrap().upsert_host(netcatty_domain::models::Host {
                id: "transfer".into(),
                hostname: "localhost".into(),
                auto_open_sftp_panel: Some(true),
                ..Default::default()
            }).unwrap();
            s.maybe_auto_open_side_panel_on_connect(&session, Some("transfer"), cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("sftp"));
            // Reconnecting with an existing layout must not replace it with the preset.
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("sftp"));
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("notes"));

            s.handle_side_panel_action(SidePanelAction::ClearDefaultLayout, window, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("notes"));
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.maybe_auto_open_side_panel_on_connect(&session, None, cx);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("sftp"));
        });
    });
}

#[::core::prelude::v1::test]
fn workspace_member_loss_uses_terminal_chat_recency_only_when_focus_is_lost() {
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for (detach, removed, time, expected) in [
                (false, 0, 9.5, 2),
                (true, 0, 9.5, 2),
                (false, 1, 9.5, 0),
                (true, 1, 9.5, 0),
                (false, 0, 4., 1),
                (true, 0, 4., 1),
            ] {
                s.start_local_tab(None, cx);
                let tab = s.active_tab_id.clone();
                s.on_split_action(true, cx);
                s.on_split_action(true, cx);
                let ws = s.workspace_controller.get_workspace(&tab).unwrap();
                let ids = ws.read(cx).root.collect_session_ids();
                ws.update(cx, |view, cx| {
                    view.set_focused(ids[0].clone(), cx);
                    view.focus_session_order = ids.iter().rev().cloned().collect();
                });
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut data = vault.payload().clone();
                data.ai_sessions = Some(vec![
                    json!({"id":"other","scope":{"type":"terminal","targetId":"unrelated"},"updatedAt":101}),
                    json!({"id":"group","scope":{"type":"workspace","targetId":ids[1]},"updatedAt":99}),
                    json!({"id":"first","scope":{"type":"terminal","targetId":ids[1]},"updatedAt":4}),
                    json!({"id":"latest","scope":{"type":"terminal","targetId":ids[2]},"updatedAt":time}),
                    json!({"id":"old","scope":{"type":"terminal","targetId":ids[2]},"updatedAt":1}),
                ]);
                vault.replace_payload(data).unwrap();
                if detach {
                    s.detach_terminal_pane(&tab, &ids[removed], cx);
                } else {
                    s.close_terminal_pane(&tab, &ids[removed], cx);
                }
                assert_eq!(ws.read(cx).focused_session_id, ids[expected], "detach={detach}, removed={removed}, time={time}");
                assert_eq!(s.snapshot_terminal_workspace(&tab, cx).unwrap().focused_session_id, ids[expected]);
            }
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn dropping_a_tab_preserves_workspace_splits_and_detach_restores_orphan_tools() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let orphan = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&orphan, cx).unwrap();
            s.side_panel_state.switch_active_tab(orphan.clone());
            s.side_panel_state.open_tool(SidePanelTool::Notes);
            s.side_panel_state.notes.open_by_tab.insert(orphan.clone(), "draft".into());
            s.start_local_tab(None, cx);
            let base = s.active_tab_id.clone();
            s.side_panel_state.switch_active_tab(base.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::SystemManager,
            });
            assert_eq!(s.side_panel_state.panes.len(), 2);
            let before = s.side_panel_state.tab_layouts[&base].clone();
            let workspace = s.workspace_controller.get_workspace(&base).unwrap();
            workspace.update(cx, |view, _| {
                view.drop_hint = Some(SplitDropHint {
                    target_session_id: view.focused_session_id.clone(),
                    position: SplitDropPosition::Right,
                });
            });
            s.drop_tab_on_workspace(&orphan, cx);
            assert_eq!(workspace.read(cx).root.pane_count(), 2);
            assert_eq!(s.side_panel_state.tab_layouts[&base], before);
            assert_eq!(tool_on(s, &sid).as_deref(), Some("notes"));
            assert!(!s.side_panel_state.tab_layouts.contains_key(&orphan));
            s.detach_terminal_pane(&base, &sid, cx);
            let detached = &s.active_tab_id;
            assert_ne!(detached, &base);
            assert_eq!(tool_on(s, detached).as_deref(), Some("notes"));
            assert_eq!(s.side_panel_state.notes.open_by_tab[detached], "draft");
            assert_eq!(s.side_panel_state.tab_layouts[&base], before);
            assert!(!s.side_panel_state.tab_layouts.contains_key(&sid));
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn side_panel_divider_captures_drag_and_keeps_keyboard_focus() {
    use netcatty_domain::side_panel::SidePanelNode;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Notes,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let ratio = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let layout = shell.read(cx).side_panel_state.active_layout().unwrap();
            let SidePanelNode::Split { sizes, .. } = &layout.root else { panic!("expected split") };
            sizes[0] / sizes.iter().sum::<f32>()
        })
    };
    let handle = ui.debug_bounds("sp-split-resizer-split-1-0").unwrap();
    assert_eq!(handle.size.height, px(8.));
    let initial = ratio(&mut ui);
    let start = handle.center() - point(px(0.), px(2.));
    ui.simulate_event(gpui_kit::MouseMoveEvent { position: start, ..Default::default() });
    ui.simulate_event(gpui_kit::MouseDownEvent {
        position: start,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    let end = start + point(px(0.), px(60.));
    ui.simulate_event(gpui_kit::MouseMoveEvent {
        position: end,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let preview = ui.debug_bounds("sp-split-resizer-split-1-0").unwrap();
    assert!((preview.center().y - handle.center().y - px(60.)).abs() < px(1.));
    assert_eq!(ratio(&mut ui), initial, "drag preview must not write the layout");
    ui.simulate_event(gpui_kit::MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    let resized = ratio(&mut ui);
    assert!(resized > initial + 0.02, "drag outside hit area must resize");
    for step in 1..=2 {
        ui.simulate_keystrokes("up");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!((ratio(&mut ui) - (resized - step as f32 * 0.04)).abs() < 0.001);
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn side_panel_zoom_hint_expires_without_closing_and_does_not_replay_on_tab_return() {
    use super::ui_test_support::click;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sp-toolbar-magnify");
    for (elapsed, shown) in [(0, true), (1799, true), (1, false)] {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(elapsed));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("sp-magnification-hint").is_some(), shown);
        assert!(ui.debug_bounds("sp-magnified-card").is_some());
    }
    click(&mut ui, "sp-magnified-restore");
    assert!(ui.debug_bounds("sp-magnified-card").is_none());
    click(&mut ui, "sp-toolbar-magnify");
    assert!(ui.debug_bounds("sp-magnification-hint").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.active_tab_id.clone();
            s.select_tab(VAULT_TAB_ID.to_string(), w, cx);
            s.select_tab(tab, w, cx);
            assert!(s.focus_handle.is_focused(w));
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-magnified-card").is_some());
    assert!(ui.debug_bounds("sp-magnification-hint").is_none());
    // Closing the foreground tab uses a different path from selecting the first tab.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.start_local_tab(None, cx));
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-magnified-card").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx));
        w.render_frame(cx);
        assert!(shell.read(cx).focus_handle.is_focused(w));
    });
    assert!(ui.debug_bounds("sp-magnified-card").is_some());
    ui.update(|w, cx| {
        super::bind_global_keybindings(cx);
        shell.update(cx, |s, cx| s.set_quick_switcher_open(true, w, cx));
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!ui.read(|cx| shell.read(cx).quick_switcher_open));
    assert!(ui.debug_bounds("sp-magnified-card").is_some());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sp-magnified-card").is_none());
    assert!(ui.debug_bounds("sp-pane-content-history").is_some());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    app.quit();
}

#[::core::prelude::v1::test]
fn panel_preset_uses_the_focused_pane_when_a_background_split_connects_first() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.on_split_action(true, cx);
            let tab = s.active_tab_id.clone();
            let ws = s.workspace_controller.get_workspace(&tab).unwrap();
            let ids = ws.read(cx).root.collect_session_ids();
            assert_eq!(ids.len(), 2);
            let background = s.workspace_controller.sessions.get_session(&ids[0]).unwrap();
            background.update(cx, |terminal, _| terminal.protocol = "ssh".into());
            ws.update(cx, |view, cx| view.set_focused(ids[1].clone(), cx));
            s.side_panel_state.switch_active_tab(tab.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Scripts,
            });
            let original = s.side_panel_state.focused_pane_id.clone();
            s.handle_side_panel_action(SidePanelAction::SaveLayoutAsDefault, window, cx);
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
            prefs.local_shell_side_panel_auto_open = true;
            prefs.local_shell_side_panel_auto_open_tab = Some("history".into());
            prefs.terminal_side_panel_auto_open = false;
            prefs.sftp_auto_open_sidebar = false;
            s.maybe_auto_open_side_panel_on_connect(&ids[0], None, cx);
            assert_eq!(s.side_panel_state.panes.len(), 2);
            assert_eq!(tool_on(s, &tab).as_deref(), Some("scripts"));
            assert_ne!(s.side_panel_state.focused_pane_id, original);
            for tool in [SidePanelTool::History, SidePanelTool::Scripts] {
                assert!(s.side_panel_state.mounted_tabs_by_tool[&tool].contains(&tab));
            }
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn panel_preset_toolbar_saves_split_and_localizes_invalid_layout_failure() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Scripts,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui_test_support::click(&mut ui, "sp-toolbar-save-default");
    ui_test_support::click(&mut ui, "sp-toolbar-save-default");
    ui_test_support::click(&mut ui, "sp-layout-clear");
    let disk = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert!(disk.panel_preset().unwrap().is_none());
    assert_eq!(ui.read(|cx| shell.read(cx).side_panel_state.active_pane_count()), 2);
    ui_test_support::click(&mut ui, "sp-toolbar-save-default");
    ui_test_support::click(&mut ui, "sp-toolbar-save-default");
    ui_test_support::click(&mut ui, "sp-layout-save");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let saved = s.settings_runtime.as_ref().unwrap().panel_preset().unwrap().unwrap();
            assert_eq!(saved.focused_pane_id, s.side_panel_state.focused_pane_id);
            let messages = crate::chrome::i18n::Messages::current(cx);
            assert!(ToastHub::global().snapshot().iter().any(|t| t.kind == ToastKind::Success
                && t.message == messages.text("terminal.layer.layoutSavedAsDefault")));
            s.side_panel_state.tab_layouts.get_mut(&s.active_tab_id).unwrap().focused_pane_id.clear();
            s.handle_side_panel_action(SidePanelAction::SaveLayoutAsDefault, w, cx);
            assert!(ToastHub::global().snapshot().iter().any(|t| t.kind == ToastKind::Error
                && t.message == messages.text("terminal.layer.layoutSaveFailed")));
            assert_eq!(s.settings_runtime.as_ref().unwrap().panel_preset().unwrap(), Some(saved));
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn terminal_toolbar_reselects_tools_without_discarding_the_split() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Scripts,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    if ui.debug_bounds("terminal-toolbar-Scripts").is_some() {
        ui_test_support::click(&mut ui, "terminal-toolbar-Scripts");
    } else {
        ui_test_support::click(&mut ui, "terminal-toolbar-overflow");
        ui_test_support::click(&mut ui, "terminal-context-Scripts & Snippets");
    }
    ui.run_until_parked();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.side_panel_state.open);
            assert_eq!(s.side_panel_state.active_pane_count(), 2);
            s.handle_terminal_topbar_action(TerminalTopbarAction::OpenScriptsPanel, cx);
            for tool in [SidePanelTool::History, SidePanelTool::ThemeFont, SidePanelTool::SystemManager, SidePanelTool::Scripts] {
                s.open_toolbar_tool(tool, cx);
                let layout = s.side_panel_state.active_layout().unwrap().clone();
                s.open_toolbar_tool(tool, cx);
                assert_eq!(s.side_panel_state.focused_tool(), Some(tool));
                assert_eq!(s.side_panel_state.active_layout(), Some(&layout));
                assert_eq!(s.side_panel_state.active_pane_count(), 2);
            }
            s.side_panel_state.toggle_tool_from_external_trigger(SidePanelTool::Scripts);
            assert!(!s.side_panel_state.open);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn closing_browser_panel_returns_keyboard_focus_once() {
    use gpui_kit::Focusable;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::HostBrowser);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    let (address, terminal) = ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws = ws.read(cx);
        let terminal = ws.panes[&ws.focused_session_id].read(cx).focus_handle.clone();
        let address = s.browser_address_input.read(cx).focus_handle(cx);
        address.focus(w, cx);
        assert!(address.is_focused(w));
        (address, terminal)
    });
    ui_test_support::click(&mut ui, "sp-toolbar-close");
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(!shell.read(cx).side_panel_state.open);
        assert!(terminal.is_focused(w));
        address.focus(w, cx);
        shell.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        assert!(address.is_focused(w));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn side_panel_zoom_moves_only_the_selected_tool_inside_the_terminal_surface() {
    use super::ui_test_support::click;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.sidebar_open = true;
            let state = &mut s.side_panel_state;
            state.switch_active_tab(s.active_tab_id.clone());
            state.open_tool(SidePanelTool::History);
            state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Scripts,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    let settle = |ui: &mut VisualTestContext| {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    settle(&mut ui);
    assert!(ui.debug_bounds("sp-pane-content-scripts").is_some());
    click(&mut ui, "sp-toolbar-magnify");
    settle(&mut ui);
    assert!(ui.debug_bounds("sp-pane-content-scripts").is_none());
    assert!(ui.debug_bounds("sp-pane-content-history").is_some());
    let card = ui.debug_bounds("sp-magnified-card").unwrap();
    let surface = ui.debug_bounds("sp-magnified-overlay").unwrap();
    let body = ui.debug_bounds("sp-magnified-content").unwrap();
    assert!(surface.left() > px(0.));
    assert!(surface.top() > px(0.));
    assert_eq!(card.left(), surface.left() + px(12.));
    assert_eq!(card.top(), surface.top() + px(12.));
    assert_eq!(card.right(), surface.right() - px(12.));
    assert_eq!(card.bottom(), surface.bottom() - px(12.));
    assert_eq!(body.top(), card.top() + px(32.));
    assert_eq!(body.size.width, card.size.width);

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let state = &mut s.side_panel_state;
            state.open_tool(SidePanelTool::Notes);
            let zoom = state.magnified_pane_for_active_tab().unwrap();
            assert_eq!(zoom.tool, SidePanelTool::Notes.into());
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-pane-content-notes").is_none());
    assert!(ui.debug_bounds("sp-pane-content-history").is_some());
    click(&mut ui, "sp-magnified-restore");
    assert!(ui.debug_bounds("sp-magnified-overlay").is_none());
    assert!(ui.debug_bounds("sp-pane-content-notes").is_some());
    assert!(ui.debug_bounds("sp-pane-content-history").is_some());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    app.quit();
}
