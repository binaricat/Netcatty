use super::*;
use netcatty_terminal::SessionStatus;

#[::core::prelude::v1::test]
fn disconnected_terminal_lists_and_refreshes_standalone_hosts_but_waits_for_matching_ssh() {
    exercise_ssh_sidebar(Scenario::Offline);
}

pub(super) fn open(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, tab: &str) -> String {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(tab.to_owned(), w, cx);
            s.sftp_toolbar_layout =
                crate::chrome::sftp::sidebar_toolbar::Layout::load(&serde_json::json!({"order": [
                    "goToTerminalCwd", "followTerminalCwd", "locatePathInTerminal"
                ]}));
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            s.workspace_controller.focused_session_id(tab, cx).unwrap()
        })
    })
}

pub(super) fn after_disconnect(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    sid: &str,
    beta_tab: &str,
    alpha: &async_channel::Receiver<String>,
    beta: &async_channel::Receiver<String>,
) {
    let (terminal, peer_id, old) = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let peer = s.workspace_controller.focused_session_id(beta_tab, cx).unwrap();
        let sessions = &mut s.workspace_controller.sessions;
        let terminal = sessions.get_session(sid).unwrap();
        let old = sessions.get_ssh_connection(sid).unwrap();
        sessions.disconnect_session(sid, cx);
        assert_eq!(sessions.get_session(sid).unwrap().entity_id(), terminal.entity_id());
        assert_eq!(terminal.read(cx).status, SessionStatus::Disconnected);
        s.sftp_toolbar_layout = crate::chrome::sftp::sidebar_toolbar::Layout::load(
            &serde_json::json!({"order": ["refresh", "goToTerminalCwd", "followTerminalCwd", "locatePathInTerminal"]}),
        );
        s.sync_sidebar_files(cx);
        (terminal, peer, old)
    }));
    let listed =
        |ui: &mut VisualTestContext, host: &str, paths: &async_channel::Receiver<String>| {
            until(ui, &format!("independent listing for {host}"), |ui| {
                ui.read(|cx| {
                    let s = shell.read(cx);
                    assert_eq!(terminal.read(cx).status, SessionStatus::Disconnected);
                    s.sidebar_files.tabs.get(sid).is_some_and(|tab| {
                        tab.host_id == host
                            && tab.attached
                            && !tab.follow_loading
                            && tab.folder == "/home"
                            && !paths.is_empty()
                    })
                })
            });
            assert_eq!(paths.try_recv().unwrap(), "/home");
            assert!(alpha.is_empty() && beta.is_empty());
            ui.read(|cx| {
                let s = shell.read(cx);
                let listing = &s.sidebar_files.tabs[sid];
                assert!(listing.standalone.is_some());
                let files = s.sftp_controller.session(&listing.key).unwrap();
                assert!(!Arc::ptr_eq(&old, &files.ssh_connection().unwrap()));
                assert_eq!(s.sidebar_files.active.as_deref(), Some(sid));
                assert!(s.sidebar_source_available(sid, cx));
                assert_eq!(s.side_panel_state.sftp.cwd, "/home");
                assert_eq!(s.sidebar_terminal_controls(cx), (false, None));
                assert!(s.sidebar_location(cx).is_none());
                assert!(s.sidebar_terminal_path_owner(cx).is_none());
            });
        };
    let switch = |ui: &mut VisualTestContext, target: Option<&str>| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                assert!(s.handle_sidebar_file_action(
                    &SidePanelAction::SftpSwitchHost(target.map(str::to_owned)),
                    cx,
                ));
            })
        });
    };

    // The owner remains disconnected even when returning to its own host.
    listed(ui, "alpha", alpha);
    switch(ui, Some("beta"));
    listed(ui, "beta", beta);
    click(ui, "sp-sftp-refresh");
    listed(ui, "beta", beta);
    switch(ui, None);
    listed(ui, "alpha", alpha);

    // Only an in-progress login to the selected endpoint may delay the new
    // SFTP connection. Settling that peer must wake the waiting panel.
    let peer = ui.update(|_, cx| {
        let peer = shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(&peer_id)
            .unwrap();
        peer.update(cx, |t, cx| {
            t.status = SessionStatus::Reconnecting;
            cx.notify();
        });
        peer
    });
    switch(ui, Some("beta"));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for _ in 0..3 {
                s.sync_sidebar_files(cx);
                assert_eq!(
                    s.sidebar_files.pending_login.as_ref().map(|p| p.0),
                    Some(peer.entity_id())
                );
                assert!(
                    !s.sidebar_files
                        .tabs
                        .get(sid)
                        .is_some_and(|t| t.host_id == "beta" && t.attached)
                );
            }
            assert!(beta.is_empty());
            s.workspace_controller
                .sessions
                .disconnect_session(&peer_id, cx);
        })
    });
    listed(ui, "beta", beta);
    // A saved host ID alone cannot authorize a new route for the old terminal.
    let original = ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let original = vault.find_domain_host("alpha").unwrap().clone();
            let mut changed = original.clone();
            changed.port = vault.find_domain_host("beta").unwrap().port;
            vault.upsert_host(changed).unwrap();
            original
        })
    });
    switch(ui, None);
    until(ui, "reject changed offline route", |ui| ui.read(|cx| {
        let tab = &shell.read(cx).sidebar_files.tabs[sid];
        !tab.attached && tab.state.status_notice.as_deref().is_some_and(|notice| {
            notice.contains("The SSH route changed after the terminal disconnected")
        })
    }));
    assert!(alpha.is_empty() && beta.is_empty());
    until(ui, "show login error with retry", |ui| {
        ui.debug_bounds("sp-sftp-open-error").is_some()
            && ui.debug_bounds("sp-sftp-open-retry").is_some()
            && ui.debug_bounds("sp-sftp-opening").is_none()
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.vault_runtime.as_mut().unwrap().upsert_host(original).unwrap();
        })
    });
    click(ui, "sp-sftp-open-retry");
    listed(ui, "alpha", alpha);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.sidebar_files.pending_login.is_none());
            assert_eq!(peer.read(cx).status, SessionStatus::Disconnected);
            s.workspace_controller.close_all(cx);
        })
    });
}

pub(super) fn wait_for_listing(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    sid: &str,
    host: &str,
    path: &str,
) {
    until(ui, "selected file host and directory", |ui| {
        ui.read(|cx| {
            let files = &shell.read(cx).sidebar_files;
            files.active.as_deref() == Some(sid)
                && files.tabs.get(sid).is_some_and(|tab| {
                    tab.host_id == host
                        && tab.attached
                        && tab.folder == path
                        && tab.pending_follow_probe.is_none()
                        && !tab.follow_loading
                })
        })
    });
}

#[::core::prelude::v1::test]
fn terminal_disconnect_during_sidebar_open_replaces_only_the_pending_borrowed_login() {
    exercise_ssh_sidebar(Scenario::PendingDisconnect);
}

pub(super) fn disconnect_during_open(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    tab: &str,
    paths: &async_channel::Receiver<String>,
) {
    // Keep both changes inside one shell update. Even a fast server cannot
    // deliver the first open's completion before the disconnect here.
    let (sid, old_key, independent_key) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let sid = s.workspace_controller.focused_session_id(tab, cx).unwrap();
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            let pending = &s.sidebar_files.tabs[&sid];
            assert!(!pending.attached && pending.standalone.is_none());
            let old_key = pending.key.clone();
            let request = pending.request;
            s.workspace_controller.sessions.disconnect_session(&sid, cx);
            s.sync_sidebar_files(cx);
            let replacement = &s.sidebar_files.tabs[&sid];
            assert_ne!(replacement.request, request);
            assert!(!replacement.attached && replacement.standalone.is_some());
            let independent_key = replacement.key.clone();
            assert_ne!(independent_key, old_key);
            let independent_request = replacement.request;
            for _ in 0..3 {
                s.sync_sidebar_files(cx);
                assert_eq!(s.sidebar_files.tabs[&sid].request, independent_request);
            }
            (sid, old_key, independent_key)
        })
    });
    wait_for_listing(ui, shell, &sid, "alpha", "/home");
    assert_eq!(paths.try_recv().unwrap(), "/home");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let terminal = s.workspace_controller.sessions.get_session(&sid).unwrap();
            assert_eq!(terminal.read(cx).status, SessionStatus::Disconnected);
            assert!(s.sftp_controller.session(&old_key).is_err());
            let live = s.sftp_controller.session(&independent_key).unwrap();
            for _ in 0..3 {
                s.sync_sidebar_files(cx);
                let current = &s.sidebar_files.tabs[&sid];
                assert!(current.attached && current.standalone.is_some());
                assert_eq!(current.key, independent_key);
                assert!(Arc::ptr_eq(
                    &live,
                    &s.sftp_controller.session(&current.key).unwrap()
                ));
            }
            assert_eq!(s.side_panel_state.sftp.cwd, "/home");
            assert!(paths.is_empty());
            s.workspace_controller.close_all(cx);
        })
    });
}
