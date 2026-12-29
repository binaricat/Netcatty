use super::*;
use crate::chrome::sftp::sidebar_toolbar::{Layout, KEY};

#[cfg(unix)]
#[::core::prelude::v1::test]
fn sidebar_toolbar_locates_confirmed_local_path_and_copies_from_overflow() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("资料 'a $b");
    std::fs::create_dir_all(home.join("child")).unwrap();
    let profile = root.path().join("profile");
    let mut settings = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    settings
        .update_settings(|s| s.sftp_default_view_mode = "list".into())
        .unwrap();
    settings
        .update_local_ui(KEY, |value: &mut serde_json::Value| {
            *value = serde_json::json!({
                "order":["locatePathInTerminal","listDensity","viewMode","copyPath"],
                "placement":{"copyPath":"collapse"}
            });
        })
        .unwrap();
    let (app, shell, mut ui) = window(&profile);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "local",
                Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                    home.clone(),
                ))),
            );
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        })
    });
    until(&mut ui, "connected local PTY", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.sidebar_terminal_id(cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        })
    });
    click(&mut ui, "terminal-toolbar-Sftp");
    until(&mut ui, "confirmed directory", |ui| {
        ui.debug_bounds("sp-sftp-entry-child").is_some()
    });
    use crate::chrome::sftp::state::{SftpSortField, SftpSortOrder};
    assert_eq!(ui.debug_bounds("sp-sftp-entry-child").unwrap().size.height, px(44.));
    for (header, field) in [
        ("sftp-col-mod-sidebar", SftpSortField::Modified),
        ("sftp-col-size-sidebar", SftpSortField::Size),
        ("sftp-col-kind-sidebar", SftpSortField::Kind),
        ("sftp-col-owner-sidebar", SftpSortField::Owner),
        ("sftp-col-name-sidebar", SftpSortField::Name),
    ] {
        for order in [SftpSortOrder::Asc, SftpSortOrder::Desc] {
            click(&mut ui, header);
            ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
                assert_eq!((tab.sort_field, tab.sort_order), (field, order));
            });
        }
    }
    let (id, terminal, pid, density) = ui.read(|cx| {
        let s = shell.read(cx);
        let (id, path) = s.sidebar_location(cx).expect("paired local browser");
        assert_eq!(std::path::Path::new(path), home);
        let sessions = &s.workspace_controller.sessions;
        (
            id.to_owned(),
            sessions.get_session(id).unwrap(),
            sessions.local_shell_pid(id).unwrap(),
            s.sftp_state.sidebar.active_tab().unwrap().density,
        )
    });
    click(&mut ui, "sp-sftp-density");
    assert_eq!(ui.debug_bounds("sp-sftp-entry-child").unwrap().size.height, px(24.));
    ui.read(|cx| {
        assert_ne!(
            shell
                .read(cx)
                .sftp_state
                .sidebar
                .active_tab()
                .unwrap()
                .density,
            density
        )
    });
    click(&mut ui, "sp-sftp-view");
    let saved = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    let mut restored = crate::chrome::sftp::state::SftpWorkspaceState::unmounted(false);
    crate::shell::sftp_actions::load_display(&mut restored, &saved);
    restored.connect_initial_local_if_empty();
    let reopened = restored.left.active_tab().unwrap();
    ui.read(|cx| {
        let current = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
        assert_eq!(
            current.view_mode,
            crate::chrome::sftp::state::SftpViewMode::Tree
        );
        assert_eq!(reopened.view_mode, current.view_mode);
        assert_eq!(reopened.density, current.density);
    });
    click(&mut ui, "sp-sftp-view");
    assert!(ui.debug_bounds("sp-sftp-copy-path").is_none());
    click(&mut ui, "sp-sftp-more");
    click(&mut ui, "sp-sftp-copy-path");
    ui.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            home.to_str()
        );
        terminal.update(cx, |t, cx| {
            t.send_input(bytes::Bytes::from_static(b"PS1='netcatty$ '\r"), cx)
        });
    });
    until(&mut ui, "shell prompt", |ui| {
        ui.read(|cx| terminal.read(cx).ready_for_context_command())
    });
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.sidebar.active_tab_mut().unwrap();
            tab.navigate_to("child");
            tab.loading = true;
            assert_ne!(tab.current_path, home.to_str().unwrap());
            assert_eq!(s.sidebar_location(cx).unwrap().1, home.to_str().unwrap());
            let tab = s.sftp_state.sidebar.active_tab_mut().unwrap();
            tab.restore_directory();
            tab.loading = false;

            for program in ["cmd.exe", "/opt/bin/pwsh", "opt-homebrew-bin-PWSH", "powershell"] {
                terminal.update(cx, |t, _| t.set_local_file_shell(program));
                assert!(s.sidebar_location(cx).is_none(), "{program}");
            }
            terminal.update(cx, |t, _| {
                t.set_local_file_shell("/bin/sh");
                t.is_network_device = true;
            });
            assert!(s.sidebar_location(cx).is_none());
            terminal.update(cx, |t, _| t.is_network_device = false);
            assert_eq!(s.sidebar_location(cx), Some((id.as_str(), home.to_str().unwrap())));

            // A sensitive prompt can close before GPUI flushes its deferred
            // actions. The click must never be replayed into the idle shell.
            terminal.read(cx).engine.set_explicit_sensitive_input(true);
            use crate::shell::sidebar_files::navigation::TerminalPathAction;
            for action in [TerminalPathAction::ChangeDirectory, TerminalPathAction::Insert] {
                s.send_sidebar_terminal_path(&id, home.to_str().unwrap(), action, window, cx);
            }
            terminal.read(cx).engine.set_explicit_sensitive_input(false);
        });
    });
    let runtime = ui.read(TokioRuntime::handle);
    let marker = root.path().join("cwd-after-blocked-locate");
    ui.update(|_, cx| {
        terminal.update(cx, |t, cx| {
            let escaped = marker.to_str().unwrap().replace('\'', "'\\''");
            t.send_input(bytes::Bytes::from(format!("pwd -P > '{escaped}'\r")), cx);
        });
    });
    until(&mut ui, "blocked locate followed by shell prompt", |ui| {
        std::fs::metadata(&marker).is_ok_and(|m| m.len() > 0)
            && ui.read(|cx| terminal.read(cx).ready_for_context_command())
    });
    let cwd = std::fs::read_to_string(&marker).unwrap();
    assert_ne!(
        std::path::Path::new(cwd.trim_end()),
        home.canonicalize().unwrap()
    );
    click(&mut ui, "sp-sftp-locate-terminal");
    until(&mut ui, "terminal moved to quoted local directory", |_| {
        runtime
            .block_on(netcatty_transport::local_pty::probe_local_cwd(pid))
            .is_some_and(|path| std::fs::canonicalize(path).ok() == home.canonicalize().ok())
    });
    ui.update(|w, cx| {
        let s = shell.read(cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        assert!(workspace.read(cx).panes[&id].read(cx).focus_handle.is_focused(w));
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_toolbar_layout = Layout::load(&serde_json::json!({
                "placement":{"locatePathInTerminal":"collapse","goToTerminalCwd":"collapse"}
            }));
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sp-sftp-more");
    assert!(ui.debug_bounds("sp-sftp-locate-terminal").is_some());
    assert!(ui.debug_bounds("sp-sftp-go-terminal").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sidebar_files
                .tabs
                .get_mut(&id)
                .unwrap()
                .same_terminal_host = false;
            assert!(s.sidebar_location(cx).is_none());
            // sync_sidebar_files recomputes host equality at paint. Keep the
            // session paired and present an ineligible path for the next frame.
            s.sidebar_files
                .tabs
                .get_mut(&id)
                .unwrap()
                .same_terminal_host = true;
            s.sftp_state.sidebar.active_tab_mut().unwrap().current_path =
                "/tmp/name\nwith-control".into();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sp-sftp-locate-terminal").is_none());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
    app.quit();
}
