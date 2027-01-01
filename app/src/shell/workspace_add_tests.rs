use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as SavedProtocol};
use netcatty_terminal::SplitWorkspaceNode;
use std::io::Read;
use std::net::TcpListener;
use std::time::{Duration, Instant};

fn wait(ui: &mut VisualTestContext, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while !ready(ui) {
        assert!(
            Instant::now() < deadline,
            "new workspace did not become ready"
        );
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[::core::prelude::v1::test]
fn create_workspace_targets_opens_only_the_selected_panes_and_restores_first_focus() {
    use netcatty_terminal::WorkspaceViewMode;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let explicit_startup = profile.path().join("explicit-startup");
    let saved = Host {
        id: "saved-local".into(),
        label: "Lab shell".into(),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Local)),
        hostname: "localhost".into(),
        local_shell: Some("/bin/sh".into()),
        startup_command: Some(format!("printf x >> '{}'", explicit_startup.display())),
        ..Default::default()
    };
    let telnet = Host {
        id: "loopback".into(),
        label: "Telnet".into(),
        hostname: "127.0.0.1".into(),
        port: Some(server.local_addr().unwrap().port()),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
        ..Default::default()
    };
    let (single, mixed, focused, live_ids) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let old_tab = s.active_tab_id.clone();
            let old_len = s.tabs.len();
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts.extend([
                saved,
                telnet,
                Host {
                    id: "desktop".into(),
                    label: "Desktop".into(),
                    protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
                    ..Default::default()
                },
            ]);
            vault.replace_payload(payload).unwrap();
            assert_eq!(s.create_workspace_targets(false, &[], cx).unwrap(), None);
            assert_eq!(
                s.create_workspace_targets(false, &["removed".into()], cx)
                    .unwrap(),
                None
            );
            assert!(
                s.create_workspace_targets(true, &["loopback".into(), "desktop".into()], cx)
                    .is_err()
            );
            assert_eq!(s.tabs.len(), old_len);
            assert_eq!(s.active_tab_id, old_tab);

            let single = s
                .create_workspace_targets(false, &["saved-local".into()], cx)
                .unwrap()
                .unwrap();
            assert!(uuid::Uuid::parse_str(single.strip_prefix("ws-").unwrap()).is_ok());
            assert!(s.is_workspace_add_target(&single, cx));
            assert_eq!(s.active_tab_id, old_tab);
            let ws = s.workspace_controller.get_workspace(&single).unwrap();
            let one = ws.read(cx);
            assert_eq!(one.view_mode, WorkspaceViewMode::Focus);
            assert!(one.custom_name.is_none());
            assert_eq!(
                one.root.collect_session_ids(),
                [one.focused_session_id.clone()]
            );
            assert_eq!(
                one.panes[&one.focused_session_id]
                    .read(cx)
                    .session
                    .read(cx)
                    .host_id
                    .as_deref(),
                Some("saved-local")
            );
            let single_session = one.focused_session_id.clone();
            let presented = s.presented_terminal_tabs(cx);
            assert_eq!(
                presented.iter().find(|t| t.id == single).unwrap().title,
                "Lab shell"
            );
            s.select_tab(single.clone(), w, cx);

            let mixed = s
                .create_workspace_targets(true, &["loopback".into(), "saved-local".into()], cx)
                .unwrap()
                .unwrap();
            assert_ne!(single, mixed);
            assert_eq!(s.active_tab_id, single);
            assert_eq!(s.tabs.len(), old_len + 2);
            let ws = s.workspace_controller.get_workspace(&mixed).unwrap();
            let ws = ws.read(cx);
            assert_eq!(ws.view_mode, WorkspaceViewMode::Focus);
            assert!(ws.custom_name.is_none());
            let ids = ws.root.collect_session_ids();
            assert!(
                matches!(&ws.root, SplitWorkspaceNode::Split {direction, sizes, ..}
            if *direction == TermSplitDirection::Horizontal && sizes == &vec![1.0/3.0;3])
            );
            assert_eq!(ws.focused_session_id, ids[0]);
            let hosts: Vec<_> = ids
                .iter()
                .map(|id| ws.panes[id].read(cx).session.read(cx).host_id.clone())
                .collect();
            assert_eq!(
                hosts,
                [None, Some("saved-local".into()), Some("loopback".into())]
            );
            assert_ne!(ids[1], single_session);
            assert_eq!(
                s.tabs.iter().find(|t| t.id == mixed).unwrap().title,
                "Workspace"
            );
            let tabs = s.presented_terminal_tabs(cx);
            assert_eq!(
                tabs.iter().find(|t| t.id == mixed).unwrap().title,
                "Local Terminal +2"
            );
            s.select_tab(mixed.clone(), w, cx);
            assert_eq!(s.active_tab_id, mixed);
            let mut live = ids.clone();
            live.push(single_session);
            (single, mixed, ids[0].clone(), live)
        })
    });

    // Selection is immediate, but rapid tab switches coalesce into one disk update.
    ui.cx.background_executor.advance_clock(Duration::from_millis(100));
    ui.run_until_parked();
    ui.update(|_, cx| {
        let snap = shell.read(cx).settings_runtime.as_ref().unwrap()
            .load_session_restore().unwrap();
        assert_eq!(snap.active_tab_id.as_deref(), Some(mixed.as_str()));
        assert!(snap.workspaces[&single].explicit_workspace);
        assert_eq!(snap.workspaces[&mixed].focused_session_id, focused);
        // The last live ID belongs to the original single-pane workspace.
        assert_eq!(snap.workspaces[&mixed].root.collect_session_ids(), &live_ids[..3]);
    });

    wait(&mut ui, |ui| {
        ui.update(|_, cx| {
            live_ids.iter().all(|id| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session(id)
                    .unwrap()
                    .read(cx)
                    .status
                    == netcatty_terminal::SessionStatus::Connected
            })
        })
    });
    let (mut connection, _) = server.accept().unwrap();
    connection.set_nonblocking(true).unwrap();
    let output = profile.path().join("create-focus");
    ui.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller.sessions;
        sessions
            .get_session(&focused)
            .unwrap()
            .read(cx)
            .sink
            .send_user_input(
                format!("echo first > '{}'\r", output.display()).into(),
                false,
            );
        sessions
            .get_session(&live_ids[2])
            .unwrap()
            .read(cx)
            .sink
            .send_user_input("CREATED-TELNET\r".as_bytes().into(), false);
    });
    let mut wire = Vec::new();
    wait(&mut ui, |_| {
        let mut buf = [0; 128];
        match connection.read(&mut buf) {
            Ok(n) => wire.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("Telnet read: {e}"),
        }
        std::fs::read_to_string(&output).ok().as_deref() == Some("first\n")
            && std::fs::read_to_string(&explicit_startup).ok().as_deref() == Some("xx")
            && wire
                .windows(b"CREATED-TELNET".len())
                .any(|b| b == b"CREATED-TELNET")
    });
    assert!(matches!(server.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    let (reopened_app, reopened_shell, mut reopened) = window(profile.path());
    reopened.update(|w, cx| {
        reopened_shell.update(cx, |s, cx| {
            assert_eq!(s.active_tab_id, mixed);
            s.select_tab(mixed.clone(), w, cx);
            let ws = s.workspace_controller.get_workspace(&mixed).unwrap();
            assert_eq!(ws.read(cx).focused_session_id, focused);
            assert_eq!(ws.read(cx).view_mode, WorkspaceViewMode::Focus);
            assert!(s.is_workspace_add_target(&single, cx));
            s.select_tab(single, w, cx);
            let ws = s
                .workspace_controller
                .get_workspace(&s.active_tab_id)
                .unwrap();
            assert_eq!(ws.read(cx).root.pane_count(), 1);
            assert_eq!(ws.read(cx).view_mode, WorkspaceViewMode::Focus);
            s.workspace_controller.close_all(cx);
        })
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    reopened.run_until_parked();
    ui.run_until_parked();
    reopened_app.quit();
    app.quit();
}

#[::core::prelude::v1::test]
fn workspace_create_and_append_resolve_local_launch_targets_before_startup_commands() {
    let profile = tempfile::tempdir().unwrap();
    let marker = profile.path().join("startup");
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let system =
        netcatty_transport::local_pty::resolve_shell_program(&LocalPtyConfig::default()).0;
    let configured = if std::fs::canonicalize(&system).unwrap()
        == std::fs::canonicalize("/bin/sh").unwrap()
    {
        "/bin/bash"
    } else {
        "/bin/sh"
    };
    let dir = profile.path().to_str().unwrap();
    let ids = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|state| {
                    state.terminal_settings.local_shell = configured.into();
                    state.terminal_settings.local_shell_args = vec!["-i".into()];
                    state.terminal_settings.local_start_dir = dir.into();
                })
                .unwrap();
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(Host {
                    id: "saved".into(),
                    label: "Saved".into(),
                    hostname: "localhost".into(),
                    protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                    startup_command: Some(format!("printf 'x' >> '{}'", marker.display())),
                    ..Default::default()
                })
                .unwrap();
            let hosts = ["saved".to_string()];
            let ws = s
                .create_workspace_targets(true, &hosts, cx)
                .unwrap()
                .unwrap();
            let mut ids = s
                .workspace_controller
                .get_workspace(&ws)
                .unwrap()
                .read(cx)
                .root
                .collect_session_ids();
            ids.extend(s.append_workspace_targets(&ws, true, &hosts, cx).unwrap());
            assert_eq!(ids.len(), 4);
            for (i, id) in ids.iter().enumerate() {
                let Some(TerminalLaunchSpec::Local(cfg)) =
                    s.workspace_controller.sessions.session_launch_spec(id)
                else {
                    panic!("expected a local PTY")
                };
                assert_eq!(
                    cfg.program.as_deref(),
                    Some(if i == 1 { system.as_str() } else { configured })
                );
                assert_eq!(cfg.startup_command.is_some(), i == 3);
                if i != 1 {
                    assert_eq!(cfg.args, ["-i"]);
                }
            }
            ids
        })
    });
    wait(&mut ui, |ui| {
        ui.update(|_, cx| {
            ids.iter().all(|id| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session(id)
                    .unwrap()
                    .read(cx)
                    .status
                    == netcatty_terminal::SessionStatus::Connected
            })
        })
    });
    let paths = [
        "create-temporary",
        "create-saved",
        "append-temporary",
        "append-saved",
    ]
    .map(|name| profile.path().join(name));
    ui.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller.sessions;
        for (id, path) in ids.iter().zip(&paths) {
            let command = format!("{{ echo $$; pwd -P; }} > '{}'\r", path.display());
            sessions
                .get_session(id)
                .unwrap()
                .read(cx)
                .sink
                .send_user_input(command.into(), false);
        }
    });
    wait(&mut ui, |_| {
        paths
            .iter()
            .all(|p| std::fs::read_to_string(p).is_ok_and(|text| text.lines().count() == 2))
            && std::fs::read_to_string(&marker).ok().as_deref() == Some("x")
    });
    for (index, path) in paths.iter().enumerate() {
        let output = std::fs::read_to_string(path).unwrap();
        let (pid, cwd) = output.trim_end().split_once('\n').unwrap();
        let home = dirs::home_dir().unwrap();
        assert_eq!(
            std::fs::canonicalize(cwd).unwrap(),
            std::fs::canonicalize(if index == 1 {
                home.as_path()
            } else {
                profile.path()
            })
            .unwrap()
        );
        let pid = pid.parse::<u32>().unwrap();
        assert!(pid > 0);
        #[cfg(target_os = "linux")]
        assert_eq!(
            std::fs::read_link(format!("/proc/{pid}/exe")).unwrap(),
            std::fs::canonicalize(if index == 1 {
                system.as_str()
            } else {
                configured
            })
            .unwrap()
        );
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    ui.run_until_parked();
    app.quit();
}

#[::core::prelude::v1::test]
fn root_append_preserves_nested_direction_and_divider_sizes() {
    let mut nested = SplitWorkspaceNode::pane("a");
    nested.split_session("a", "b", TermSplitDirection::Horizontal, false);
    let SplitWorkspaceNode::Split { sizes, .. } = &mut nested else {
        unreachable!()
    };
    *sizes = vec![0.25, 0.75];
    let mut root = SplitWorkspaceNode::Split {
        id: "root".into(),
        direction: TermSplitDirection::Vertical,
        children: vec![nested.clone(), SplitWorkspaceNode::pane("c")],
        sizes: vec![0.8, 0.2],
    };
    root.append_root_pane("d");
    root.append_root_pane("d");
    assert!(
        matches!(&root, SplitWorkspaceNode::Split { direction, children, sizes, .. }
        if *direction == TermSplitDirection::Vertical && children[0] == nested
            && sizes == &vec![1.0 / 3.0; 3])
    );
    assert_eq!(root.collect_session_ids(), ["a", "b", "c", "d"]);
}

#[::core::prelude::v1::test]
fn appends_ordered_mixed_targets_to_a_single_workspace_with_real_connections() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (workspace, original, ids) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let workspace = s.active_tab_id.clone();
            s.workspace_tab_ids.insert(workspace.clone());
            let ws = s.workspace_controller.get_workspace(&workspace).unwrap();
            let original = ws.read(cx).focused_session_id.clone();
            let old_session = s
                .workspace_controller
                .sessions
                .get_session(&original)
                .unwrap();
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload
                .group_configs
                .push(netcatty_domain::models::GroupConfig {
                    path: "Lab".into(),
                    username: Some("group-user".into()),
                    port: Some(2209),
                    ..Default::default()
                });
            payload.hosts.extend([
                Host {
                    id: "group-ssh".into(),
                    label: "Group SSH".into(),
                    group: Some("Lab/Child".into()),
                    hostname: "group.invalid".into(),
                    ..Default::default()
                },
                Host {
                    id: "shell-a".into(),
                    label: "Shell A".into(),
                    hostname: "localhost".into(),
                    protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                    local_shell: Some("/bin/sh".into()),
                    local_start_dir: Some(dir.path().display().to_string()),
                    ..Default::default()
                },
                Host {
                    id: "telnet-b".into(),
                    label: "Telnet B".into(),
                    hostname: "127.0.0.1".into(),
                    protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
                    port: Some(port),
                    ..Default::default()
                },
                Host {
                    id: "plugin".into(),
                    label: "Plugin host".into(),
                    protocol: Some(SavedProtocol::Plugin("plugin:provider".into())),
                    ..Default::default()
                },
                Host {
                    id: "desktop".into(),
                    label: "Desktop".into(),
                    protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
                    ..Default::default()
                },
            ]);
            vault.replace_payload(payload).unwrap();
            let resolved = s.resolved_session_host("", "group-ssh").unwrap();
            assert_eq!(resolved.username, "group-user");
            assert_eq!(resolved.port, Some(2209));
            let grouped = s
                .workspace_target_launches(
                    &workspace,
                    WorkspaceOperation::Append,
                    false,
                    &[],
                    &["group-ssh".into()],
                )
                .unwrap();
            assert!(matches!(&grouped[0].spec, Surface::Terminal(TerminalLaunchSpec::Ssh(cfg))
                if cfg.username == "group-user" && cfg.port == 2209));
            s.set_active_tab_id(VAULT_TAB_ID.into());
            // Reject the complete selection before starting even a valid earlier target.
            for rejected in ["desktop", "plugin"] {
                assert!(
                    s.append_workspace_targets(
                        &workspace,
                        true,
                        &["telnet-b".into(), rejected.into()],
                        cx
                    )
                    .is_err()
                );
            }
            assert!(
                s.append_workspace_targets(&workspace, false, &["deleted-id".into()], cx)
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(ws.read(cx).root.collect_session_ids(), [original.clone()]);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            let reverse = vec!["telnet-b".into(), "shell-a".into(), "shell-a".into()];
            let ids = s
                .append_workspace_targets(&workspace, true, &reverse, cx)
                .unwrap();
            let w = ws.read(cx);
            assert_eq!(w.focused_session_id, ids[2]);
            assert!(
                matches!(&w.root, SplitWorkspaceNode::Split { direction, sizes, .. }
            if *direction == TermSplitDirection::Horizontal && sizes == &vec![0.25; 4])
            );
            assert_eq!(
                w.root.collect_session_ids(),
                [
                    original.clone(),
                    ids[0].clone(),
                    ids[1].clone(),
                    ids[2].clone()
                ]
            );
            let host_ids: Vec<_> = ids
                .iter()
                .map(|id| w.panes[id].read(cx).session.read(cx).host_id.clone())
                .collect();
            assert_eq!(
                host_ids,
                [None, Some("shell-a".into()), Some("telnet-b".into())]
            );
            assert_eq!(old_session, w.panes[&original].read(cx).session);
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            (workspace, original, ids)
        })
    });
    let tick = |ui: &mut VisualTestContext| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    };
    let deadline = Instant::now() + Duration::from_secs(12);
    while !ui.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller.sessions;
        ids.iter().chain([&original]).all(|id| {
            sessions.get_session(id).unwrap().read(cx).status
                == netcatty_terminal::SessionStatus::Connected
        })
    }) {
        assert!(Instant::now() < deadline, "PTY/Telnet connection startup");
        tick(&mut ui);
    }
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_nonblocking(true).unwrap();
    let temporary = dir.path().join("temporary");
    let saved = dir.path().join("saved");
    ui.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller.sessions;
        for (id, input) in [
            (&ids[0], format!("echo $$ > '{}'\r", temporary.display())),
            (&ids[1], "echo $$ > saved\r".to_owned()),
            (&ids[2], "NETCATTY-APPEND\r".to_owned()),
        ] {
            sessions
                .get_session(id)
                .unwrap()
                .read(cx)
                .sink
                .send_user_input(input.into(), false);
        }
    });
    let mut wire = Vec::new();
    let (temp_pid, saved_pid) = loop {
        let mut buffer = [0; 512];
        match peer.read(&mut buffer) {
            Ok(n) => wire.extend_from_slice(&buffer[..n]),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => panic!("Telnet read: {error}"),
        }
        let pid =
            |p: &std::path::Path| std::fs::read_to_string(p).ok()?.trim().parse::<u32>().ok();
        if let (Some(a), Some(b), true) = (
            pid(&temporary),
            pid(&saved),
            wire.windows(b"NETCATTY-APPEND".len())
                .any(|w| w == b"NETCATTY-APPEND"),
        ) {
            break (a, b);
        }
        assert!(
            Instant::now() < deadline,
            "missing output from an appended live connection"
        );
        tick(&mut ui);
    };
    assert_ne!(temp_pid, saved_pid);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.workspace_controller.close_workspace(&workspace, cx);
            s.tabs.retain(|tab| tab.id != workspace);
            s.set_active_tab_id(VAULT_TAB_ID.into());
            assert!(
                s.append_workspace_targets(&workspace, true, &["telnet-b".into()], cx)
                    .is_err()
            );
            assert_eq!(s.active_tab_id, VAULT_TAB_ID);
            assert!(s.workspace_controller.get_workspace(&workspace).is_none());
            s.workspace_controller.close_all(cx);
        })
    });
    ui.run_until_parked();
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    app.quit();
}
#[::core::prelude::v1::test]
fn restored_panes_for_one_host_reconnect_to_their_own_telnet_ports() {
    cold_workspace(false);
}

#[::core::prelude::v1::test]
fn restored_panes_for_one_host_reconnect_to_their_own_ssh_ports() {
    cold_workspace(true);
}

fn cold_workspace(ssh: bool) {
    const WRITER: &str = "NETCATTY_TEST_WORKSPACE_WRITER";
    let tick = |ui: &mut VisualTestContext| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    };
    let accept = |ui: &mut VisualTestContext, listener: &TcpListener| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            match listener.accept() {
                Ok((client, _)) => break client,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("accept Telnet: {e}"),
            }
            assert!(Instant::now() < deadline, "missing connection at {:?}", listener.local_addr());
            tick(ui);
        }
    };
    if let Some(profile) = std::env::var_os(WRITER) {
        write_workspace(std::path::Path::new(&profile), ssh, accept);
        return;
    }
    const READER: &str = "NETCATTY_TEST_WORKSPACE_READER";
    let Some(path) = std::env::var_os(READER) else {
        let dir = tempfile::tempdir().unwrap();
        let name = std::thread::current().name().unwrap().to_owned();
        for phase in [WRITER, READER] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture", "--test-threads=1"])
                .env(phase, dir.path())
                .spawn().unwrap();
            assert!(child.wait().unwrap().success());
            eprintln!("{phase} {} exited successfully", child.id());
        }
        assert!(dir.path().join("verified").exists());
        return;
    };
    let profile = std::path::Path::new(&path);
    let (workspace, ids, ports): (String, [String; 2], [u16; 2]) = serde_json::from_slice(
        &std::fs::read(profile.join("expected.json")).unwrap()).unwrap();
    eprintln!("reader {} opening override/saved {ports:?}", std::process::id());
    let saved = TcpListener::bind(("127.0.0.1", ports[1])).unwrap();
    saved.set_nonblocking(true).unwrap();
    check_restore(profile, workspace, ids, ports, saved, ssh, tick, accept);
    std::fs::write(profile.join("verified"), b"ok").unwrap();
}

fn write_workspace(profile: &std::path::Path, ssh: bool, accept: impl Fn(&mut VisualTestContext, &TcpListener) -> std::net::TcpStream) {
    let listeners = [
        TcpListener::bind(("127.0.0.1", 0)).unwrap(),
        TcpListener::bind(("127.0.0.1", 0)).unwrap(),
    ];
    for listener in &listeners {
        listener.set_nonblocking(true).unwrap();
    }
    let ports = listeners
        .each_ref()
        .map(|listener| listener.local_addr().unwrap().port());
    let mut saved = Host {
        id: "same-host".into(),
        label: "Loopback host".into(),
        hostname: "127.0.0.1".into(),
        port: Some(ports[1]),
        protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Telnet)),
        ..Default::default()
    };
    let (first_app, first, mut ui) = window(profile);
    first_app.background_executor.allow_parking();
    ui.update(|w, cx| {
        first.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            if ssh {
                s.settings_runtime.as_mut().unwrap().update_settings(|settings| {
                    settings.terminal_settings.verify_host_keys = false;
                }).unwrap();
                saved.protocol = Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Ssh));
                saved.username = "fixture".into();
                saved.auth_method = Some(netcatty_domain::models::HostAuthMethod::Password);
                saved.save_password = Some(true);
                vault.save_host_form_with_password(saved.clone(), Some("fixture-password".into())).unwrap();
            } else {
                vault.upsert_host(saved.clone()).unwrap();
            }
            let choice = super::super::host_protocol::session_override(
                saved,
                if ssh { HostProtocol::Ssh } else { HostProtocol::Telnet },
                ports[0],
            );
            s.open_protocol_dialog(choice, w, cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "host-protocol-connect");
    let (workspace, ids) = ui.update(|_, cx| {
        first.update(cx, |s, cx| {
            let workspace = s.active_tab_id.clone();
            s.workspace_tab_ids.insert(workspace.clone());
            let original = s
                .workspace_controller
                .get_workspace(&workspace)
                .unwrap()
                .read(cx)
                .focused_session_id
                .clone();
            let added = s
                .append_workspace_targets(&workspace, false, &["same-host".into()], cx)
                .unwrap();
            let saved = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            for (sid, port) in [(&original, ports[0]), (&added[0], ports[1])] {
                assert_eq!(
                    saved.workspaces[&workspace].panes[sid].selected_port,
                    Some(port)
                );
            }
            (workspace, [original, added[0].clone()])
        })
    });
    let _original_clients = listeners.each_ref().map(|listener| {
        let socket = accept(&mut ui, listener);
        if ssh {
            super::super::ssh_startup_tests::record_cold_shell(&mut ui, socket);
            None
        } else {
            Some(socket)
        }
    });
    std::fs::write(profile.join("expected.json"), serde_json::to_vec(&(workspace, ids, ports)).unwrap()).unwrap();
    // Let the shell's quit handler mark shutdown before it closes sessions.
    first_app.quit();
}

fn check_restore(profile: &std::path::Path, workspace: String, ids: [String; 2], ports: [u16; 2], saved: TcpListener, ssh: bool,
    tick: impl Fn(&mut VisualTestContext), accept: impl Fn(&mut VisualTestContext, &TcpListener) -> std::net::TcpStream) {
    // Restore starts both connections. Refuse only the overridden port;
    // the other pane must stay on its first connection throughout retry.
    use super::super::ui_test_support::{test_app, window_with_vault};
    let vault = VaultRuntime::open_in_dir(profile.into(), true).unwrap();
    // Restore reads credentials during shell construction, before the first frame.
    if ssh {
        let id = "same-host";
        vault.store_secret(&format!("host:password:{id}"), "fixture-password").unwrap();
    }
    let (app, shell, mut reopened) = window_with_vault(profile, test_app(), vault);
    app.background_executor.allow_parking();
    reopened.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_ref().unwrap();
        let hosts = &vault.payload().hosts;
        assert_eq!(hosts.iter().find(|h| h.id == "same-host").unwrap().port, Some(ports[1]));
        s.select_tab(workspace.clone(), w, cx);
        let ws = s.workspace_controller.get_workspace(&workspace).unwrap();
        assert_eq!(ws.read(cx).root.collect_session_ids(), ids);
        for (id, port) in ids.iter().zip(ports) {
            let sessions = &s.workspace_controller.sessions;
            match sessions.session_launch_spec(id) {
                Some(TerminalLaunchSpec::Telnet(c)) if !ssh => assert_eq!(c.port, port),
                Some(TerminalLaunchSpec::Ssh(c)) if ssh => assert_eq!(c.port, port),
                _ => panic!("wrong restored protocol"),
            }
        }
    }));
    use netcatty_terminal::SessionStatus::{Connected, Error};
    let wait_for_panes = |ui: &mut VisualTestContext, expected| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let states = ui.read(|cx| {
                let sessions = &shell.read(cx).workspace_controller.sessions;
                ids.each_ref().map(|id| sessions.get_session(id).unwrap().read(cx).status)
            });
            if states == expected {
                break;
            }
            assert!(Instant::now() < deadline, "restore states: {states:?}");
            tick(ui);
        }
    };
    enum Peer {
        Ssh(async_channel::Receiver<Vec<u8>>),
        Telnet(std::net::TcpStream),
    }
    let connect = |ui: &mut VisualTestContext, listener: &TcpListener| {
        let socket = accept(ui, listener);
        socket.set_nonblocking(true).unwrap();
        if ssh {
            Peer::Ssh(super::super::ssh_startup_tests::record_cold_shell(ui, socket))
        } else {
            Peer::Telnet(socket)
        }
    };
    let saved_client = connect(&mut reopened, &saved);
    wait_for_panes(&mut reopened, [Error, Connected]);
    let overridden = TcpListener::bind(("127.0.0.1", ports[0])).unwrap();
    overridden.set_nonblocking(true).unwrap();
    reopened.update(|_, cx| shell.update(cx, |s, cx| {
        assert!(s.reconnect_terminal_session(&ids[0], cx));
        assert!(!s.reconnect_terminal_session(&ids[0], cx));
    }));
    let mut clients = [connect(&mut reopened, &overridden), saved_client];
    wait_for_panes(&mut reopened, [Connected, Connected]);
    let deadline = Instant::now() + Duration::from_secs(12);
    reopened.update(|_, cx| {
        let sessions = &shell.read(cx).workspace_controller.sessions;
        for (id, msg) in ids.iter().zip(["OVERRIDDEN", "SAVED"]) {
            sessions
                .get_session(id)
                .unwrap()
                .read(cx)
                .sink
                .send_user_input(format!("{msg}\r").into(), false);
        }
    });
    for (client, expected) in clients.iter_mut().zip(["OVERRIDDEN", "SAVED"]) {
        let mut wire = Vec::new();
        while !wire
            .windows(expected.len())
            .any(|b| b == expected.as_bytes())
        {
            let mut buffer = [0; 128];
            match client {
                Peer::Ssh(rx) => while let Ok(bytes) = rx.try_recv() { wire.extend(bytes); },
                Peer::Telnet(socket) => match socket.read(&mut buffer) {
                    Ok(0) => panic!("EOF {expected} {wire:?}"),
                    Ok(n) => wire.extend_from_slice(&buffer[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => panic!("Telnet marker: {e}"),
                },
            }
            assert!(
                Instant::now() < deadline,
                "wrong restored pane for {expected}"
            );
            tick(&mut reopened);
        }
    }
    reopened.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    reopened.run_until_parked();
    app.quit();
}

#[::core::prelude::v1::test]
fn host_tree_drop_on_background_workspace_tab_appends_once_and_activates_it() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();
    let (source, target) = ui.update(|w, cx| {
        let tabs = shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts.push(Host {
                id: "drag-local".into(),
                label: "Dragged local".into(),
                hostname: "localhost".into(),
                local_shell: Some("/bin/sh".into()),
                protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                ..Default::default()
            });
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.ungrouped_hosts = s.groups.iter().find(|g| g.path.is_empty()).unwrap().hosts.clone();
            let source = s.create_workspace_targets(true, &[], cx).unwrap().unwrap();
            let target = s.create_workspace_targets(true, &[], cx).unwrap().unwrap();
            s.select_tab(source.clone(), w, cx);
            if !s.sidebar_open { s.toggle_sidebar(w, cx); }
            (source, target)
        });
        w.render_frame(cx);
        tabs
    });
    ui.cx.background_executor.advance_clock(Duration::from_millis(350));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let start = ui.debug_bounds("sidebar-host-drag-local").expect("saved host").center();
    let end = ui.debug_bounds(format!("workspace-tab-{target}").leak()).expect("background workspace").center();
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(start + point(px(12.), px(0.)), Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.workspace_controller.pane_count(&source, cx), 1);
        assert_eq!(s.workspace_controller.pane_count(&target, cx), 2);
        assert_eq!(s.active_tab_id, target);
        let ws = s.workspace_controller.get_workspace(&target).unwrap();
        let ws = ws.read(cx);
        let pane = ws.panes[&ws.focused_session_id].read(cx);
        assert_eq!(pane.session.read(cx).host_id.as_deref(), Some("drag-local"));
    });
}

#[::core::prelude::v1::test]
fn workspace_close_keeps_unpinned_focus_rows_in_tree_order_after_a_move() {
    use netcatty_terminal::{SplitDropHint, SplitDropPosition};

    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for pinned in 0..=3 {
                s.start_local_tab(None, cx);
                let tab = s.active_tab_id.clone();
                s.on_split_action(true, cx);
                s.on_split_action(true, cx);
                let workspace = s.workspace_controller.get_workspace(&tab).unwrap();
                let ids = workspace.read(cx).root.collect_session_ids();
                assert_eq!(ids.len(), 3);
                workspace.update(cx, |view, _| {
                    view.focus_session_order = ids[..pinned].to_vec();
                });
                s.close_terminal_pane(&tab, &ids[1], cx);
                let saved = s.snapshot_terminal_workspace(&tab, cx).unwrap();
                let expected: Vec<_> = ids[..pinned].iter().filter(|id| *id != &ids[1]).cloned().collect();
                assert_eq!(saved.focus_session_order, expected);
                workspace.update(cx, |view, _| {
                    view.root = view.root.move_session_to_hint(&ids[2], &SplitDropHint {
                        target_session_id: ids[0].clone(),
                        position: SplitDropPosition::Left,
                    }).unwrap();
                    let order = if pinned == 0 { [2, 0] } else { [0, 2] };
                    assert_eq!(view.resolved_focus_session_order(), order.map(|i| ids[i].clone()));
                });
                s.close_tab(&tab, cx);
            }
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}
