use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{
    BuiltInHostProtocol, Host, HostProtocol as Protocol, RdpConfig, RdpSecurityMode,
};
use netcatty_terminal::WorkspaceViewMode;

fn add(s: &mut NetcattyShell, rdp: bool, real: bool) -> String {
    let name = if rdp { "rdp" } else { "vnc" };
    let prefix = format!("NETCATTY_{}_TEST_", name.to_uppercase());
    let port = if real {
        std::env::var(format!("{prefix}PORT"))
            .unwrap()
            .parse()
            .unwrap()
    } else {
        13389
    };
    let id = format!("lab-{name}");
    let host = Host {
        id: id.clone(),
        label: name.to_owned(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "rdpfixture".into(),
        protocol: Some(Protocol::BuiltIn(if rdp {
            BuiltInHostProtocol::Rdp
        } else {
            BuiltInHostProtocol::Vnc
        })),
        rdp_config: rdp.then_some(RdpConfig {
            security_mode: Some(RdpSecurityMode::Tls),
            width: Some(800),
            height: Some(600),
            ..Default::default()
        }),
        ..Default::default()
    };
    s.insert_host_in_group(
        crate::runtime::vault_runtime::domain_host_to_ui(&host),
        "Lab",
    );
    let vault = s.vault_runtime.as_mut().unwrap();
    if real {
        vault
            .store_secret(
                &format!("host:password:{id}"),
                &std::env::var(format!("{prefix}PASSWORD")).unwrap(),
            )
            .unwrap();
    }
    vault.upsert_host(host).unwrap();
    id
}

fn split(s: &mut NetcattyShell, id: &str, cx: &mut Context<NetcattyShell>) -> Vec<String> {
    let ws = s.workspace_controller.get_workspace(id).unwrap();
    ws.update(cx, |ws, cx| {
        ws.view_mode = WorkspaceViewMode::Split;
        cx.notify();
        ws.root.collect_session_ids()
    })
}

#[::core::prelude::v1::test]
fn desktop_first_workspace_survives_restart_append_and_close_without_a_pty() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let (id, ids) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = add(s, true, false);
            let id = s
                .create_workspace_targets(false, &[host], cx)
                .unwrap()
                .unwrap();
            s.select_tab(id.clone(), w, cx);
            s.append_workspace_targets(&id, true, &[], cx).unwrap();
            let ids = split(s, &id, cx);
            assert_eq!(ids.len(), 2);
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[0])
                .is_none());
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[1])
                .is_some());
            assert!(s.desktop_targets.contains_key(&ids[0]));
            s.persist_session_tabs(cx);
            let saved = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            assert_eq!(saved.workspaces[&id].panes[&ids[0]].protocol, "rdp");
            assert_eq!(
                saved.workspaces[&id].panes[&ids[0]].selected_port,
                Some(13389)
            );
            (id, ids)
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let selector: &'static str =
        Box::leak(format!("workspace-desktop-{}", ids[0]).into_boxed_str());
    let pane = ui.debug_bounds(selector).unwrap();
    let dialog = Box::leak(format!("rd-auth-dialog-{}", ids[0]).into_boxed_str());
    let overlay = ui.debug_bounds(dialog).unwrap();
    assert_eq!(overlay.size.width, pane.size.width);
    assert_eq!(overlay.origin.x, pane.origin.x);
    assert!(overlay.origin.y > pane.origin.y);
    assert!(pane.contains(&ui.debug_bounds("rd-auth-submit").unwrap().center()));
    click(&mut ui, "rd-auth-cancel");
    assert!(ui.debug_bounds(dialog).is_none());
    ui.read(|cx| {
        assert!(!crate::ui_bridge::UiInputRegistry::contains(
            shell.read(cx).input_owner,
            &format!("rd.auth.{}.password", ids[0]),
            cx,
        ))
    });
    app.quit();
    drop(ui);
    drop(shell);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.mount_restored_terminals(cx);
            s.select_tab(id.clone(), w, cx);
            assert_eq!(split(s, &id, cx), ids);
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[0])
                .is_none());
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds(selector).is_some());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let target = s.workspace_desktop_tab(&ids[0], cx).unwrap();
            s.handle_desktop_tab_action(&target, RemoteDesktopAction::CloseSession(ids[1].clone()), cx);
            assert_eq!(split(s, &id, cx), ids);
            s.handle_desktop_tab_action(&target, RemoteDesktopAction::CloseSession(ids[0].clone()), cx);
            assert!(!s.desktop_targets.contains_key(&ids[0]));
            assert_eq!(split(s, &id, cx), [ids[1].clone()]);
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[1])
                .is_some());
        })
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires isolated xrdp and VNC fixtures"]
fn mixed_workspace_streams_two_desktops_next_to_local_terminal() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let (id, ids) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let rdp = add(s, true, true);
            let vnc = add(s, false, true);
            let id = s
                .create_workspace_targets(true, &[rdp], cx)
                .unwrap()
                .unwrap();
            s.select_tab(id.clone(), w, cx);
            s.append_workspace_targets(&id, false, &[vnc], cx).unwrap();
            let ids = split(s, &id, cx);
            assert_eq!(ids.len(), 3);
            let ws = s.workspace_controller.get_workspace(&id).unwrap();
            ws.update(cx, |ws, cx| ws.set_focused(ids[1].clone(), cx));
            (id, ids)
        })
    });
    let start = std::time::Instant::now();
    let mut accepted = false;
    loop {
        ui.run_until_parked();
        let states = ui.update(|w, cx| {
            w.render_frame(cx);
            let ctrl = &shell.read(cx).rdp_vnc_controller;
            ids.iter()
                .skip(1)
                .map(|sid| {
                    ctrl.snapshot(sid).map(|s| {
                        (
                            s.status,
                            s.render_image.is_some(),
                            s.pending_cert.is_some(),
                            s.stage,
                            s.last_error,
                        )
                    })
                })
                .collect::<Vec<_>>()
        });
        if !accepted && states[0].as_ref().is_some_and(|s| s.2) {
            let pane = ui
                .debug_bounds(Box::leak(
                    format!("workspace-desktop-{}", ids[1]).into_boxed_str(),
                ))
                .unwrap();
            let cert = ui
                .debug_bounds(Box::leak(
                    format!("rd-tls-cert-prompt-{}", ids[1]).into_boxed_str(),
                ))
                .unwrap();
            assert_eq!(cert.size.width, pane.size.width);
            assert!(
                cert.contains(&ui.debug_bounds("rd-cert-accept-once").unwrap().center()),
                "{cert:?}"
            );
            click(&mut ui, "rd-cert-accept-once");
            accepted = true;
        }
        if states.iter().all(|s| {
            s.as_ref()
                .is_some_and(|s| s.0 == SessionStatus::Connected && s.1)
        }) {
            break;
        }
        assert!(start.elapsed().as_secs() < 30, "desktop states {states:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(accepted);
    for sid in &ids[1..] {
        assert!(ui
            .debug_bounds(Box::leak(
                format!("workspace-desktop-{sid}").into_boxed_str()
            ))
            .is_some());
    }
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let ctrl = s.rdp_vnc_controller.clone();
            assert!(s.desktop_is_focused(&ids[1], cx));
            assert!(!s.desktop_is_focused(&ids[2], cx));
            let ws = s.workspace_controller.get_workspace(&id).unwrap();
            ws.update(cx, |ws, cx| {
                ws.view_mode = WorkspaceViewMode::Focus;
                cx.notify();
            });
            s.sync_desktop_visibility(false, cx);
            assert_eq!(ctrl.desktop_background(&ids[1]), Some(false));
            assert_eq!(ctrl.desktop_background(&ids[2]), Some(true));
            split(s, &id, cx);
            s.sync_desktop_visibility(false, cx);
            assert_eq!(ctrl.desktop_background(&ids[2]), Some(false));
            s.close_terminal_pane(&id, &ids[1], cx);
            assert!(ctrl.snapshot(&ids[1]).is_none());
            assert_eq!(
                ctrl.snapshot(&ids[2]).unwrap().status,
                SessionStatus::Connected
            );
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[0])
                .is_some());
            s.detach_terminal_pane(&id, &ids[2], cx);
            assert_eq!(s.active_tab_id, ids[2]);
            assert_eq!(s.active_work_tab().unwrap().kind, WorkTabKind::Vnc);
            s.set_active_tab_id(id.clone());
            s.update_tab_drag_over_workspace(&ids[2], point(px(200.), px(150.)), cx);
            ws.update(cx, |ws, _| {
                ws.drop_hint = Some(netcatty_terminal::SplitDropHint {
                    target_session_id: ids[0].clone(),
                    position: netcatty_terminal::SplitDropPosition::Right,
                })
            });
            s.drop_tab_on_workspace(&ids[2], cx);
            assert!(s.tabs.iter().all(|t| t.id != ids[2]));
            assert!(ws.read(cx).has_session(&ids[2]));
            assert_eq!(
                s.snapshot_terminal_workspace(&id, cx).unwrap().panes[&ids[2]].protocol,
                "vnc"
            );
            assert_eq!(
                ctrl.snapshot(&ids[2]).unwrap().status,
                SessionStatus::Connected
            );
            s.detach_terminal_pane(&id, &ids[2], cx);
            s.close_tab(&id, cx);
            assert_eq!(
                ctrl.snapshot(&ids[2]).unwrap().status,
                SessionStatus::Connected
            );
            s.close_tab(&ids[2], cx);
            assert!(ctrl.snapshot(&ids[2]).is_none());
            assert!(s
                .workspace_controller
                .sessions
                .get_session(&ids[0])
                .is_none());
        })
    });
}

#[::core::prelude::v1::test]
fn drag_unsaved_desktop_into_workspace_keeps_only_live_launch() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let (id, quick) = ui.update(|w, cx| {
        let result = shell.update(cx, |s, cx| {
            let id = s.create_workspace_targets(true, &[], cx).unwrap().unwrap();
            s.quick_connect.protocol = HostProtocol::Rdp;
            s.quick_connect.port = 13579;
            s.launch_quick_target(
                "tempdesk.invalid".into(),
                "guest".into(),
                String::new(),
                "TEMP".into(),
                false,
                cx,
            )
            .unwrap();
            let quick = s.active_tab_id.clone();
            assert!(s.desktop_targets.contains_key(&quick));
            s.select_tab(id.clone(), w, cx);
            split(s, &id, cx);
            (id, quick)
        });
        w.render_frame(cx);
        result
    });
    let src = Box::leak(format!("work-tab-{quick}").into_boxed_str());
    crate::shell::ui_test_support::drag(&mut ui, src, "terminal-workspace-row", Some(true));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let pane = s
                .workspace_desktop_tab(&quick, cx)
                .expect("dragged RDP pane");
            assert!(s.tabs.iter().all(|t| t.id != quick));
            let host = s.desktop_hosts(&pane).unwrap().1.unwrap();
            assert_eq!(host.hostname, "tempdesk.invalid");
            assert_eq!(host.port, Some(13579));
            assert_eq!(host.rdp_config.unwrap().domain.as_deref(), Some("TEMP"));
            assert!(s.snapshot_terminal_workspace(&id, cx).unwrap().panes[&quick].ephemeral_host);
            let saved = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            assert_eq!(saved.workspaces[&id].panes.len(), 1);
            assert!(!saved.workspaces[&id].panes.contains_key(&quick));
            let history = s.closed_tab_history.len();
            s.copy_desktop_tab(pane, TerminalCopyAction::Duplicate, w, cx);
            let duplicate = s.active_tab_id.clone();
            assert_ne!(duplicate, id);
            assert_eq!(s.transient_hosts[&duplicate].hostname, "tempdesk.invalid");
            assert!(s.desktop_targets.contains_key(&duplicate));
            s.close_tab(&duplicate, cx);
            assert!(!s.transient_hosts.contains_key(&duplicate));
            assert_eq!(s.closed_tab_history.len(), history);
            s.select_tab(id.clone(), w, cx);
            s.copy_workspace(&id, w, cx);
            let copy = s.active_tab_id.clone();
            assert_ne!(copy, id);
            let other = split(s, &copy, cx)
                .into_iter()
                .find(|sid| s.transient_hosts.contains_key(sid))
                .unwrap();
            assert_ne!(other, quick);
            assert_eq!(s.transient_hosts[&other].hostname, "tempdesk.invalid");
            s.close_tab(&copy, cx);
            assert!(!s.transient_hosts.contains_key(&other));
            s.detach_terminal_pane(&id, &quick, cx);
            assert_eq!(s.active_tab_id, quick);
            assert!(s.transient_hosts.contains_key(&quick));
            s.close_tab(&quick, cx);
            assert!(!s.transient_hosts.contains_key(&quick));
        })
    });
}

#[::core::prelude::v1::test]
fn drop_local_tab_onto_standalone_desktop_keeps_both_session_ids() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let (local, sid, middle, desk) = ui.update(|w, cx| {
        let ids = shell.update(cx, |s, cx| {
            let anchor = s.create_workspace_targets(true, &[], cx).unwrap().unwrap();
            s.select_tab(anchor.clone(), w, cx);
            let sid = split(s, &anchor, cx).remove(0);
            s.detach_terminal_pane(&anchor, &sid, cx);
            let local = s.active_tab_id.clone();
            // The merged tab replaces the earlier slot, even across unrelated tabs.
            let other = add(s, false, false);
            s.activate_vault_host(other, w, cx);
            let middle = s.active_tab_id.clone();
            let host = add(s, true, false);
            s.activate_vault_host(host, w, cx);
            (local, sid, middle, s.active_tab_id.clone())
        });
        w.render_frame(cx);
        ids
    });
    let src = Box::leak(format!("work-tab-{local}").into_boxed_str());
    crate::shell::ui_test_support::drag(&mut ui, src, "terminal-workspace-row", Some(false));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let id = s.active_tab_id.clone();
            assert_ne!(id, desk);
            assert!(s.tabs.iter().all(|t| t.id != desk && t.id != local));
            assert_eq!(split(s, &id, cx), [sid.clone(), desk.clone()]);
            assert!(s.workspace_controller.sessions.get_session(&sid).is_some());
            assert!(s.workspace_controller.sessions.get_session(&desk).is_none());
            assert!(s.desktop_targets.contains_key(&desk));
            let saved = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            assert_eq!(saved.workspaces[&id].panes[&desk].protocol, "rdp");
            let live = s.ordered_work_tab_ids();
            let persisted: Vec<_> = saved.tabs.iter().map(|t| t.tab_id.clone()).collect();
            for order in [&live, &persisted] {
                assert!(order.iter().position(|t| t == &id).unwrap()
                    < order.iter().position(|t| t == &middle).unwrap());
            }
            // Left drop changes the tree, but Focus mode keeps the base pane first.
            assert_eq!(saved.workspaces[&id].focused_session_id, desk);
            assert_eq!(saved.workspaces[&id].focus_session_order, [desk.clone(), sid.clone()]);
            s.detach_terminal_pane(&id, &desk, cx);
            assert_eq!(s.active_tab_id, desk);
            s.close_tab(&id, cx);
            assert!(s.desktop_targets.contains_key(&desk));
        });
        w.render_frame(cx);
    });
}

#[::core::prelude::v1::test]
#[ignore = "requires isolated VNC fixture"]
fn drag_live_quick_vnc_onto_rdp_moves_stream_without_persisting_temp_host() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let vnc = ui.update(|w, cx| {
        let id = shell.update(cx, |s, cx| {
            s.quick_connect.protocol = HostProtocol::Vnc;
            s.quick_connect.port = std::env::var("NETCATTY_VNC_TEST_PORT")
                .unwrap()
                .parse()
                .unwrap();
            s.launch_quick_target(
                "127.0.0.1".into(),
                String::new(),
                std::env::var("NETCATTY_VNC_TEST_PASSWORD").unwrap(),
                String::new(),
                false,
                cx,
            )
            .unwrap();
            s.active_tab_id.clone()
        });
        w.render_frame(cx);
        id
    });
    let start = std::time::Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.read(|cx| {
            shell
                .read(cx)
                .rdp_vnc_controller
                .snapshot(&vnc)
                .is_some_and(|p| p.status == SessionStatus::Connected && p.render_image.is_some())
        }) {
            break;
        }
        assert!(start.elapsed().as_secs() < 18, "no first frame");
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let desk = ui.update(|w, cx| {
        let id = shell.update(cx, |s, cx| {
            let host = add(s, true, false);
            s.activate_vault_host(host, w, cx);
            s.active_tab_id.clone()
        });
        w.render_frame(cx);
        id
    });
    let source = Box::leak(format!("work-tab-{vnc}").into_boxed_str());
    crate::shell::ui_test_support::drag(&mut ui, source, "terminal-workspace-row", Some(true));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let joined = s.active_tab_id.clone();
            assert_ne!(joined, desk, "pending hint {:?}, standalone target {}, source {}", s.desktop_drop,
                s.desktop_targets.contains_key(&desk),s.desktop_targets.contains_key(&vnc));
            assert_eq!(split(s, &joined, cx), [desk.clone(), vnc.clone()]);
            let ctrl = s.rdp_vnc_controller.clone();
            assert_eq!(
                ctrl.snapshot(&vnc).unwrap().status,
                SessionStatus::Connected
            );
            let saved = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            assert_eq!(saved.workspaces[&joined].root.collect_session_ids(), [desk]);
            assert!(!saved.workspaces[&joined].panes.contains_key(&vnc));
            s.detach_terminal_pane(&joined, &vnc, cx);
            s.close_tab(&joined, cx);
            assert_eq!(
                ctrl.snapshot(&vnc).unwrap().status,
                SessionStatus::Connected
            );
            assert!(s.transient_hosts.contains_key(&vnc));
            s.close_tab(&vnc, cx);
            assert!(ctrl.snapshot(&vnc).is_none());
            assert!(!s.transient_hosts.contains_key(&vnc));
        })
    });
}
