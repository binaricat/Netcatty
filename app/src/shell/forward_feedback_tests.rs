use super::ui_test_support::offline_window;
use super::*;
use crate::chrome::i18n::Messages;
use crate::chrome::side_panel::state::{ForwardEditor, ListeningPortRow, SystemManagerTab};
use uuid::Uuid;

#[::core::prelude::v1::test]
fn quick_forward_feedback_stays_with_the_originating_session_and_draft() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let first = Uuid::new_v4();
            let second = Uuid::new_v4();
            let draft = |attempt| ForwardEditor {
                id: Uuid::new_v4(),
                attempt,
                row: ListeningPortRow {
                    proto: "tcp".into(),
                    bind_addr: "127.0.0.1".into(),
                    port: 8080,
                    process: "fixture".into(),
                    pid: 42,
                    forwarded: false,
                },
                host_id: "fixture".into(),
                host_label: "Fixture".into(),
                local: 8181,
                bind: "127.0.0.1".into(),
                busy: false,
                validation: None,
                error: None,
            };
            s.bind_system_source(Some(first), cx);
            let system = &mut s.side_panel_state.system;
            system.active_tab = SystemManagerTab::Ports;
            let old = draft(first);
            let old_id = old.id;
            system.listening_ports.push(old.row.clone());
            system.can_forward_ports = true;
            system.forward_editor = Some(old);

            // The SSH transport disappeared after the dialog opened.
            assert!(s.system_attempt(cx).is_none());
            s.submit_system_port(old_id, cx);
            let system = &s.side_panel_state.system;
            assert_eq!(system.action_error.as_deref(),
                Some(Messages::current(cx).text("systemManager.ports.forwardFailed")));
            assert!(system.forward_editor.is_none());
            assert!(system.starting_ports.is_empty());

            s.bind_system_source(Some(second), cx);
            let system = &mut s.side_panel_state.system;
            assert!(system.action_error.is_none());
            assert!(system.listening_ports.is_empty());
            let mut current = draft(second);
            let id = current.id;
            current.validation = Some("invalid port".into());
            current.error = Some("fixture failure".into());
            system.forward_editor = Some(current.clone());
            for action in [
                SidePanelAction::SystemForwardEdited(old_id),
                SidePanelAction::SystemForwardCancel(old_id),
                SidePanelAction::SystemForwardSubmit(old_id),
            ] {
                assert!(s.handle_system_manager_action(&action, window, cx));
                let system = &s.side_panel_state.system;
                assert_eq!(system.forward_editor.as_ref(), Some(&current));
                assert!(system.action_error.is_none());
            }
            s.handle_system_manager_action(&SidePanelAction::SystemForwardEdited(id), window, cx);
            let editor = s.side_panel_state.system.forward_editor.as_ref().unwrap();
            assert!(editor.validation.is_none());
            assert_eq!(editor.error.as_deref(), Some("fixture failure"));
            s.handle_system_manager_action(&SidePanelAction::SystemForwardCancel(id), window, cx);
            assert!(s.side_panel_state.system.forward_editor.is_none());
            assert!(s.vault_runtime.as_ref().unwrap().payload().port_forwarding_rules.is_empty());
        });
    });
}
