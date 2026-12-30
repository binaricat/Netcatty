use super::*;
use netcatty_terminal::SessionStatus;

pub(super) fn check_retarget_during_login(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    first: &str,
    second: &str,
) {
    let terminal = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let source = s.workspace_controller.focused_session_id(first, cx).unwrap();
        let other = s.workspace_controller.focused_session_id(second, cx).unwrap();
        let terminal = s.workspace_controller.sessions.get_session(&source).unwrap();
        let saved = s.resolved_session_host(second, "alpha").unwrap();
        let endpoint = s.file_panel_endpoint(&other, "alpha", "ssh", Some(&saved), false);
        terminal.update(cx, |t, _| t.status = SessionStatus::Disconnected);
        assert!(!s.wait_for_matching_ssh(&endpoint, cx));
        terminal.update(cx, |t, _| t.status = SessionStatus::Reconnecting);
        assert!(s.wait_for_matching_ssh(&endpoint, cx));
        terminal
    }));
    ui.update(|_, cx| {
        assert!(shell.read(cx).sidebar_files.pending_login.is_some());
        // The same entity remains busy, but is no longer opening SSH for alpha.
        terminal.update(cx, |t, cx| {
            t.host_id = Some("beta".into());
            cx.notify();
        });
    });
    ui.update(|_, cx| {
        assert!(shell.read(cx).sidebar_files.pending_login.is_none());
        terminal.update(cx, |t, _| {
            t.host_id = Some("alpha".into());
            t.status = SessionStatus::Connected;
        });
    });
}
