use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::Host;
use netcatty_transport::sftp::LocalFsSession;

#[::core::prelude::v1::test]
fn command_cwd_gate_uses_visible_target_and_latest_matching_follow_setting() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "local",
                Arc::new(LocalFsSession::new(Some(root.path().to_owned()))),
            );
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|prefs| {
                    prefs.sftp_follow_terminal_cwd = true;
                    prefs.extras.insert(
                        "systemPrefs".into(),
                        serde_json::json!({"restoreTerminalCwd": false}),
                    );
                })
                .unwrap();
            s.start_local_tab(None, cx);
            let owner = s.active_tab_id.clone();
            let id = s
                .workspace_controller
                .focused_session_id(&owner, cx)
                .unwrap();
            let terminal = s.workspace_controller.sessions.get_session(&id).unwrap();
            terminal.update(cx, |session, cx| {
                session.set_status(netcatty_terminal::SessionStatus::Connected, cx);
            });
            s.side_panel_state.switch_active_tab(owner.clone());
            assert!(!s.should_probe_command_cwd(cx));
            s.side_panel_state.open_tool(SidePanelTool::Sftp);
            s.sync_sidebar_files(cx);
            assert!(s.should_probe_command_cwd(cx));

            let visible = Host {
                id: "visible".into(),
                label: "Files".into(),
                hostname: "files.invalid".into(),
                sftp_follow_terminal_cwd: Some(false),
                ..Host::default()
            };
            let listing = s.sidebar_files.tabs.get_mut(&id).unwrap();
            listing.host_id = visible.id.clone();
            listing.pinned_follow = Some(false);
            let other = Host {
                id: "other".into(),
                sftp_follow_terminal_cwd: Some(true),
                ..visible.clone()
            };
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(other)
                .unwrap();
            assert!(!s.should_probe_command_cwd(cx));
            s.transient_hosts.insert(
                owner.clone(),
                Host {
                    sftp_follow_terminal_cwd: Some(true),
                    ..visible.clone()
                },
            );
            assert!(s.should_probe_command_cwd(cx));
            for (follow, expected) in [(Some(false), false), (Some(true), true), (None, true)] {
                let host = Host {
                    sftp_follow_terminal_cwd: follow,
                    ..visible.clone()
                };
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                assert_eq!(s.should_probe_command_cwd(cx), expected, "{follow:?}");
            }
            // Model a picker connection. The vault has no explicit preference
            // and the global default is on, but the launch protocol still wins.
            let listing = s.sidebar_files.tabs.get_mut(&id).unwrap();
            let previous = (listing.key.clone(), listing.attached, listing.accepts_terminal_cwd);
            listing.key = "host:visible".into();
            listing.attached = true;
            listing.accepts_terminal_cwd = true;
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(true)));
            s.transient_hosts.get_mut(&owner).unwrap().protocol = Some(
                netcatty_domain::models::HostProtocol::BuiltIn(netcatty_domain::models::BuiltInHostProtocol::Serial),
            );
            assert_eq!(s.sidebar_terminal_controls(cx), (true, None));
            s.toggle_sidebar_follow(&id, cx);
            assert_eq!(s.vault_runtime.as_ref().unwrap().find_domain_host("visible").unwrap().sftp_follow_terminal_cwd, None);
            assert!(s.settings_runtime.as_ref().unwrap().settings().sftp_follow_terminal_cwd);
            s.transient_hosts.get_mut(&owner).unwrap().protocol = None;
            assert_eq!(s.sidebar_terminal_controls(cx), (true, Some(true)));
            let listing = s.sidebar_files.tabs.get_mut(&id).unwrap();
            (listing.key, listing.attached, listing.accepts_terminal_cwd) = previous;
            s.start_local_tab(None, cx);
            s.side_panel_state
                .switch_active_tab(s.active_tab_id.clone());
            assert!(s.side_panel_state.tab_layouts.contains_key(&owner));
            assert!(!s.should_probe_command_cwd(cx));
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|prefs| {
                    prefs.extras.insert(
                        "systemPrefs".into(),
                        serde_json::json!({"restoreTerminalCwd": true}),
                    );
                })
                .unwrap();
            assert!(s.should_probe_command_cwd(cx));
            s.workspace_controller.close_all(cx);
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn sidebar_follow_checks_display_host_and_preserves_wsl_exception() {
    use super::follow::sidebar_follow_host_allowed;
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol};
    for id in ["local-terminal", "serial-port"] {
        assert!(!sidebar_follow_host_allowed(id, None, false));
    }
    for protocol in [BuiltInHostProtocol::Local, BuiltInHostProtocol::Serial] {
        let host = Host {
            id: "target".into(),
            protocol: Some(HostProtocol::BuiltIn(protocol)),
            ..Host::default()
        };
        assert!(!sidebar_follow_host_allowed(&host.id, Some(&host), false));
    }
    let wsl = Host {
        id: "local-wsl".into(),
        protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
        ..Host::default()
    };
    assert!(sidebar_follow_host_allowed(&wsl.id, Some(&wsl), true));
    assert!(sidebar_follow_host_allowed("unsaved-ssh", None, false));
}
