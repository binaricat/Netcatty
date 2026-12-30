use super::*;
use crate::shell::ui_test_support::{click, menu, offline_window, wait};
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol as Protocol};
use netcatty_terminal::WorkspaceViewMode;

#[::core::prelude::v1::test]
fn desktop_focus_row_actions_target_the_pane_not_the_workspace() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let peer = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    peer.set_nonblocking(true).unwrap();
    let port = peer.local_addr().unwrap().port();
    let (id, sid) = ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let host = Host {
                id: "screen".into(),
                label: "Screen".into(),
                hostname: "127.0.0.1".into(),
                port: Some(port),
                protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Vnc)),
                ..Default::default()
            };
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                "Lab",
            );
            s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
            let id = s
                .create_workspace_targets(false, &["screen".into()], cx)
                .unwrap()
                .unwrap();
            s.select_tab(id.clone(), window, cx);
            let ws = s.workspace_controller.get_workspace(&id).unwrap();
            let sid = ws.update(cx, |ws, cx| {
                ws.view_mode = WorkspaceViewMode::Focus;
                cx.notify();
                ws.focused_session_id.clone()
            });
            (id, sid)
        })
    });
    let row = Box::leak(format!("focus-session-{sid}").into_boxed_str()) as &'static str;
    // Leave the greeting pending. Reconnect must be disabled for this specific pane.
    let mut greeting = None;
    wait(&mut ui, "initial connection", |_| {
        greeting = peer.accept().ok();
        greeting.is_some()
    });
    menu(&mut ui, row);
    click(&mut ui, "focus-row-terminal.menu.reconnect");
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).tab_context_menu.is_some()));
    ui.simulate_keystrokes("escape");
    drop(greeting);
    wait(&mut ui, "desktop disconnected", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .workspace_desktop_tab(&sid, cx)
                .unwrap()
                .status
                == SessionStatus::Disconnected
        })
    });
    menu(&mut ui, row);
    click(&mut ui, "focus-row-terminal.menu.reconnect");
    wait(&mut ui, "reconnect original desktop", |_| {
        peer.accept().is_ok()
    });
    menu(&mut ui, row);
    click(&mut ui, "focus-row-common.rename");
    ui.simulate_input("Worker");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    for (key, fresh) in [
        ("focus-row-tabs.copyTab", false),
        ("focus-row-tabs.duplicateSession", true),
    ] {
        menu(&mut ui, row);
        click(&mut ui, key);
        wait(&mut ui, "copy desktop", |_| peer.accept().is_ok());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let copy = s.active_work_tab().unwrap();
                assert_eq!(copy.kind, WorkTabKind::Vnc);
                assert_eq!(copy.title, "Worker");
                assert_ne!(copy.id, sid);
                let target = s.desktop_targets[&copy.id].clone_source().unwrap();
                assert_eq!(target.target.port, Some(port));
                assert_eq!(target.require_fresh_connection, fresh);
                assert!(
                    s.workspace_controller
                        .sessions
                        .get_session(&copy.id)
                        .is_none()
                );
                s.select_tab(id.clone(), w, cx);
            })
        });
    }
    menu(&mut ui, row);
    click(&mut ui, "focus-row-tabs.copyTabToNewWindow");
    wait(&mut ui, "popup desktop", |_| peer.accept().is_ok());
    ui.read(|cx| assert_eq!(shell.read(cx).terminal_popups.len(), 1));
    menu(&mut ui, row);
    click(&mut ui, "focus-row-common.close");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.desktop_targets.contains_key(&sid));
        assert_eq!(s.workspace_controller.pane_count(&id, cx), 0);
        assert_eq!(s.desktop_targets.len(), 3);
    });
    app.quit();
}
