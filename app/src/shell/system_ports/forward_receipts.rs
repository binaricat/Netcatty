use super::*;
use crate::chrome::overlays::{ToastHub, ToastKind};

fn pending_editor(attempt: Uuid) -> ForwardEditor {
    ForwardEditor {
        id: Uuid::new_v4(),
        attempt,
        host_id: "fixture".into(),
        host_label: "Fixture".into(),
        row: ListeningPortRow {
            proto: "tcp".into(),
            bind_addr: "127.0.0.1".into(),
            port: 38413,
            process: "fixture".into(),
            pid: 42,
            forwarded: false,
        },
        local: 38413,
        bind: "127.0.0.1".into(),
        busy: true,
        error: None,
        validation: None,
    }
}

#[std::prelude::v1::test]
fn quick_forward_receipts_only_notify_the_current_session_once() {
    let messages = Messages::for_locale("en");
    let attempt = Uuid::new_v4();
    let other = Uuid::new_v4();
    let request = pending_editor(attempt);
    let mut state = SystemManagerPanelState {
        active_tab: SystemManagerTab::Ports,
        source_attempt: Some(attempt),
        forward_editor: Some(request.clone()),
        ..Default::default()
    };
    let local = ("127.0.0.1", 48137);
    let hub = ToastHub::global();
    let notices = || hub.snapshot().into_iter()
        .filter(|t| t.message.contains("127.0.0.1:48137"))
        .collect::<Vec<_>>();
    let start = |state: &mut SystemManagerPanelState, current, result| {
        finish_start(state, Some(current), &request, local, "127.0.0.1", &result, messages)
    };
    let (tx, rx) = futures::channel::oneshot::channel();
    state.source_attempt = Some(other);
    tx.send(Ok(())).unwrap();
    let late = futures::executor::block_on(rx).unwrap();
    assert!(!start(&mut state, other, late));
    assert!(!start(&mut state, attempt, Err("late".into())));
    state.source_attempt = Some(attempt);
    state.forward_editor.as_mut().unwrap().id = Uuid::new_v4();
    assert!(!start(&mut state, attempt, Ok(())));
    assert!(state.forward_editor.as_ref().unwrap().busy);
    state.forward_editor = Some(request.clone());
    assert!(start(&mut state, attempt, Err("fixture failure".into())));
    let draft = state.forward_editor.as_mut().unwrap();
    assert_eq!(draft.error.as_deref(), Some("fixture failure"));
    assert!(!draft.busy);
    draft.busy = true;
    assert!(notices().is_empty());
    assert!(start(&mut state, attempt, Ok(())));
    assert!(!start(&mut state, attempt, Ok(())));
    assert!(state.forward_editor.is_none());
    let started = notices();
    assert_eq!(started.len(), 1);
    hub.dismiss(&started[0].id);
    assert_eq!(started[0].kind, ToastKind::Success);
    assert_eq!(started[0].message, "Forwarding 127.0.0.1:48137 → 127.0.0.1:38413");

    state.stopping_ports.insert("fixture".into());
    let stop = |state: &mut SystemManagerPanelState, source| {
        finish_stop(state, Some(attempt), source, "fixture", Ok(()), local, messages)
    };
    assert!(!stop(&mut state, other));
    assert!(notices().is_empty());
    assert!(stop(&mut state, attempt));
    assert!(!stop(&mut state, attempt));
    let stopped = notices();
    assert_eq!(stopped.len(), 1);
    hub.dismiss(&stopped[0].id);
    assert_eq!(stopped[0].kind, ToastKind::Info);
    assert_eq!(stopped[0].message, "Stopped forwarding 127.0.0.1:48137");
}

#[cfg(all(unix, feature = "ui-tests"))]
#[std::prelude::v1::test]
fn late_forward_failures_after_tab_switch_and_same_session_reconnect() {
    use crate::shell::ui_test_support::{offline_window, wait};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        for id in ["source", "next"] {
            s.tabs.push(WorkTabItem {
                id: id.into(), title: id.into(), kind: WorkTabKind::Local,
                distro: None, host_id: None, address: None, status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                id, id, id, "local",
                TerminalLaunchSpec::Local(netcatty_transport::LocalPtyConfig {
                    program: Some("/bin/cat".into()), ..Default::default()
                }), None, TerminalConfig::default(), cx,
            );
        }
        s.set_active_tab_id("source".into());
    }));
    let connected = |ui: &mut VisualTestContext, old| {
        wait(ui, "new connected attempt", |ui| ui.update(|_, cx| {
            let current = shell.read(cx).system_attempt(cx);
            current.is_some() && current != old
        }));
    };
    connected(&mut ui, None);
    for reconnect in [false, true] {
        let old = ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.sync_system_source(cx);
            let state = &mut s.side_panel_state.system;
            let old = pending_editor(state.source_attempt.unwrap());
            state.active_tab = SystemManagerTab::Ports;
            state.forward_editor = Some(old.clone());
            state.stopping_ports.insert("same-rule".into());
            if reconnect {
                assert!(s.workspace_controller.sessions.reconnect_session("next", cx));
            } else {
                s.set_active_tab_id("next".into());
            }
            old
        }));
        connected(&mut ui, Some(old.attempt));
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.sync_system_source(cx);
            let current = s.system_attempt(cx);
            let state = &mut s.side_panel_state.system;
            assert_eq!(state.source_attempt, current);
            assert!(state.forward_editor.is_none() && state.stopping_ports.is_empty());
            let new = pending_editor(current.unwrap());
            state.active_tab = SystemManagerTab::Ports;
            state.forward_editor = Some(new.clone());
            state.stopping_ports.insert("same-rule".into());
            let local = ("127.0.0.1", 48139);
            let m = Messages::for_locale("en");
            // Use synthetic drafts and receipts with connection identities from live PTYs.
            for result in [Err("old failure".into()), Ok(())] {
                assert!(!finish_start(state, current, &old, local, "localhost", &result, m));
                assert!(!finish_stop(state, current, old.attempt, "same-rule", result, local, m));
                assert!(state.stopping_ports.contains("same-rule"));
                assert_eq!(state.forward_editor.as_ref(), Some(&new));
                assert!(state.action_error.is_none());
            }
            assert!(finish_stop(state, current, new.attempt, "same-rule",
                Err("current failure".into()), local, m));
            assert_eq!(state.action_error.as_deref(), Some("current failure"));
            assert!(state.stopping_ports.is_empty());
            assert_eq!(state.forward_editor.as_ref(), Some(&new));
        }));
    }
}
