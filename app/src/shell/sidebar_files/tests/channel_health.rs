use super::*;
use crate::chrome::sftp::state::ConnectionStatus;

pub(super) fn reject_failed_split(
    shell: &mut NetcattyShell,
    first: &str,
    second: &str,
    workspace: &str,
    attempt: &Arc<ScriptOutputBuffer>,
    cx: &mut Context<NetcattyShell>,
) {
    shell
        .sftp_state
        .sidebar
        .active_tab_mut()
        .unwrap()
        .connection_status = ConnectionStatus::Failed;
    shell.move_split_listing(workspace, second, attempt, cx);
    assert!(shell.sidebar_files.tabs.contains_key(first));
    shell
        .sftp_state
        .sidebar
        .active_tab_mut()
        .unwrap()
        .connection_status = ConnectionStatus::Connected;
}

pub(super) fn recover_closed_subsystem(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    id: &str,
) {
    let (rt, old) = ui.read(|cx| {
        let s = shell.read(cx);
        let listing = &s.sidebar_files.tabs[id];
        (
            TokioRuntime::handle(cx),
            s.sftp_controller.session(&listing.key).unwrap(),
        )
    });
    let ssh = old.ssh_connection().unwrap();
    rt.block_on(old.close()).unwrap();
    assert!(!ssh.is_disconnected());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sidebar_file_action(&SidePanelAction::SftpRefresh, cx);
        })
    });
    until(ui, "closed SFTP channel retired", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            let listing = &s.sidebar_files.tabs[id];
            !listing.attached && s.sftp_controller.session(&listing.key).is_err()
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let failed = s.sidebar_files.tabs[id].request;
            assert_eq!(
                s.sftp_state.sidebar.active_tab().unwrap().connection_status,
                ConnectionStatus::Failed
            );
            for _ in 0..3 {
                s.sync_sidebar_files(cx);
                assert_eq!(s.sidebar_files.tabs[id].request, failed);
            }
            s.handle_sidebar_file_action(&SidePanelAction::SftpRefresh, cx);
            assert_ne!(s.sidebar_files.tabs[id].request, failed);
        })
    });
    until(
        ui,
        "manual refresh restores confirmed folder on a fresh channel",
        |ui| {
            ui.read(|cx| {
                let s = shell.read(cx);
                let listing = &s.sidebar_files.tabs[id];
                listing.attached
                    && !listing.follow_loading
                    && listing.folder == "/browse"
                    && s.sftp_controller
                        .session(&listing.key)
                        .is_ok_and(|new| !Arc::ptr_eq(&old, &new))
            })
        },
    );

    // Unlike a failed list, losing the terminal must rebind on the next
    // connected notification even if the terminal object did not change.
    let previous = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            use netcatty_terminal::SessionStatus;
            let listing = &s.sidebar_files.tabs[id];
            let key = listing.key.clone();
            let host = listing.host_id.clone();
            s.editor_state
                .begin_open_modal_loading(&key, id, &host, &host, "note", "/browse/note", None)
                .unwrap();
            let terminal = s.workspace_controller.sessions.get_session(id).unwrap();
            terminal.update(cx, |t, _| t.status = SessionStatus::Disconnected);
            s.sync_sidebar_files(cx);
            assert!(!s.sidebar_files.tabs[id].attached);
            assert!(s.sftp_controller.session(&key).is_err());
            assert_eq!(
                s.sidebar_files.editor_owner(id, &key),
                Some((host.as_str(), key.as_str()))
            );
            assert!(s.sidebar_files.retained_editor_source(id, &key).is_some());
            terminal.update(cx, |t, _| t.status = SessionStatus::Connected);
            s.sync_sidebar_files(cx);
            assert_ne!(s.sidebar_files.tabs[id].key, key);
            key
        })
    });
    until(ui, "same terminal restores an independent browser", |ui| {
        ui.read(|cx| {
            let listing = &shell.read(cx).sidebar_files.tabs[id];
            listing.attached && !listing.follow_loading && listing.key != previous
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s
                .sidebar_files
                .retained_editor_source(id, &previous)
                .is_some());
            s.editor_state.modal = None;
            s.sync_sidebar_files(cx);
            assert!(!s.sidebar_files.editor_key_reserved(&previous));
        })
    });
}
