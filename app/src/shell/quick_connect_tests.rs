use super::super::ui_test_support::{click, wait, window};
use super::*;
use gpui_kit::test::TestWindowExt;
#[::core::prelude::v1::test]
fn quick_wizard_port_edits_switches_and_launch_use_the_same_endpoint() {
    use HostProtocol::*;
    fn edit(ui: &mut VisualTestContext, id: &'static str, value: &str) {
        click(ui, id);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned())));
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
        ui.run_until_parked();
    }

    let root = tempfile::tempdir().unwrap();
    let (test, shell, mut ui) = window(root.path());
    let telnet_listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    telnet_listener.set_nonblocking(true).unwrap();
    ui.simulate_resize(size(px(1200.), px(1100.)));
    for (proto, button, field) in [
        (Ssh, "qc-ssh", "qc-port-ssh"), (Rdp, "qc-rdp", "qc-port-rdp"),
        (Vnc, "qc-vnc", "qc-port-vnc"), (Mosh, "qc-mosh", "qc-port-mosh"),
        (Et, "qc-et", "qc-port-et"), (Telnet, "qc-telnet", "qc-port-telnet"),
    ] {
        ui.update(|w, cx| {
            w.activate_window();
            shell.update(cx, |s,cx| {
                s.open_quick_connect_from_input("ssh://tester@127.0.0.1", w, cx);
            });
            w.render_frame(cx);
        });
        edit(&mut ui, "qc-port-ssh", "80");
        assert_eq!(ui.read(|cx| shell.read(cx).quick_connect.port), 80);
        click(&mut ui, button);
        ui.read(|cx| {
            let state = &shell.read(cx).quick_connect;
            assert_eq!((state.protocol, state.port), (proto, 80));
        });
        // Switching into VNC with a custom TCP port retains that TCP port,
        // including on Continue. Typing the same digits in the VNC row is a display.
        click(&mut ui, "qc-next");
        assert_eq!(ui.read(|cx| shell.read(cx).quick_connect.port), 80);
        click(&mut ui, "qc-back");
        if proto != Ssh {
            click(&mut ui, "qc-ssh");
            click(&mut ui, field);
            assert_eq!(ui.read(|cx| shell.read(cx).quick_connect.protocol), Ssh);
        }
        edit(&mut ui, field, "71");
        let port = if proto == Vnc { 5971 } else { 71 };
        ui.read(|cx| {
            let state = &shell.read(cx).quick_connect;
            assert_eq!((state.protocol, state.port), (proto, port));
        });
        let port = if proto == Telnet {
            let port = telnet_listener.local_addr().unwrap().port();
            edit(&mut ui, field, &port.to_string());
            port
        } else { port };
        click(&mut ui, "qc-next");
        if proto != Vnc { click(&mut ui, "qc-next"); }
        ui.update(|w,cx| {
            let password = shell.read(cx).quick_connect_password_input.clone();
            password.update(cx, |i,cx| i.set_value("wizard-port-test",w,cx));
            w.render_frame(cx);
        });
        click(&mut ui, "qc-save-menu");
        click(&mut ui, "qc-save");
        if proto == Telnet {
            ui.update(|w, cx| {
                let s = shell.read(cx);
                let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
                let pane = ws.read(cx).target_pane().unwrap();
                assert!(pane.read(cx).focus_handle.is_focused(w));
            });
        }
        ui.read(|cx| {
            let s = shell.read(cx);
            assert!(!s.quick_connect.open, "wizard did not finish {proto:?}");
            let tab = s.tabs.last().unwrap();
            let record = s.vault_runtime.as_ref().unwrap().find_domain_host(tab.host_id.as_deref().unwrap()).unwrap();
            assert_eq!(record.hostname, "127.0.0.1");
            let stored = if matches!(proto, Mosh | Et) { Ssh } else { proto };
            assert_eq!(record.protocol, Some(ui_proto_to_domain(stored)));
            if matches!(proto, Ssh | Mosh | Et | Telnet) {
                assert_eq!(record.mosh_enabled, Some(proto == Mosh));
                assert_eq!(record.et_enabled, Some(proto == Et));
                assert_eq!(record.telnet_enabled, Some(proto == Telnet));
                assert_eq!(record.et_port, (proto == Et).then_some(2022));
                let resolved = netcatty_domain::protocol::resolve_terminal_protocol(record);
                assert_eq!(resolved, ui_proto_to_domain(proto));
            }
            assert_eq!(record.port, Some(port));
            match proto {
                Vnc => assert_eq!(record.vnc_config.as_ref().unwrap().port, Some(port)),
                Rdp => assert_eq!(record.rdp_config.as_ref().unwrap().port, Some(port)),
                Telnet => assert_eq!(record.telnet_port, Some(port)),
                _ => {}
            }
        });
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(25));
        ui.run_until_parked();
        match telnet_listener.accept() {
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {},
            Err(e) => panic!("Telnet listener failed: {e}"),
        }
        assert!(std::time::Instant::now() < deadline, "wizard did not connect to the selected Telnet port");
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    test.quit();
}

#[::core::prelude::v1::test]
fn quick_wizard_clicks_use_temporary_and_saved_hosts() {
    let root =
        std::env::temp_dir().join(format!("netcatty-quick-wizard-{}", uuid::Uuid::new_v4()));
    let (mut test, shell, mut ui) = window(&root);
    for save in [false, true] {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_overlay_action(
                    OverlayAction::QuickSwitcherDirectConnect(format!(
                        "vnc://127.0.0.1:{port}"
                    )),
                    w,
                    cx,
                )
            });
            w.render_frame(cx);
        });
        click(&mut ui, "qc-next");
        let password_button = ui.debug_bounds("qc-show-password").expect("password control");
        let optional_username = ui.debug_bounds("qc-vnc-username").expect("optional VNC username");
        assert!(optional_username.top() >= password_button.bottom());
        click(&mut ui, "qc-vnc-username");
        assert!(ui.debug_bounds("qc-optional-username-input").is_some());
        click(&mut ui, "qc-vnc-username");
        assert!(ui.debug_bounds("qc-optional-username-input").is_none());
        click(&mut ui, "qc-show-password");
        click(&mut ui, "qc-show-password");
        click(&mut ui, "qc-save-menu");
        assert!(ui.debug_bounds("qc-save").is_some());
        click(&mut ui, "qc-save-menu");
        assert!(ui.debug_bounds("qc-save").is_none());
        if save {
            click(&mut ui, "qc-save-menu");
            click(&mut ui, "qc-save");
        } else {
            click(&mut ui, "qc-next");
        }
        let id = ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(!s.quick_connect.open);
            assert_eq!(
                s.vault_runtime.as_ref().unwrap().payload().hosts.len(),
                usize::from(save)
            );
            let tab = s.tabs.last().unwrap();
            assert_eq!(tab.host_id.is_some(), save);
            assert_eq!(tab.kind, WorkTabKind::Vnc);
            assert_eq!(s.transient_hosts.contains_key(&tab.id), !save);
            assert!(s.desktop_targets.contains_key(&tab.id));
            let snapshot = s.rdp_vnc_controller.snapshot(&tab.id).expect("VNC dispatched");
            assert_eq!(snapshot.session_id, tab.id);
            tab.id.clone()
        });
        wait(&mut ui, "VNC reached the selected loopback port", |_| match listener.accept() {
            Ok(_) => true,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
            Err(e) => panic!("{e}"),
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&id, cx)));
        wait(&mut ui, "closed VNC session released", |ui| {
            ui.read(|cx| {
                let s = shell.read(cx);
                !s.transient_hosts.contains_key(&id) && !s.desktop_targets.contains_key(&id)
                    && s.rdp_vnc_controller.snapshot(&id).is_none()
            })
        });
    }
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}
#[::core::prelude::v1::test]
fn detached_quick_telnet_pane_keeps_its_endpoint_and_stays_temporary() {
    use super::super::ui_test_support::menu;
    use std::io::ErrorKind;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(dir.path());
    app.background_executor.allow_parking();
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();
    let workspace = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.quick_connect.protocol = HostProtocol::Telnet;
            s.quick_connect.port = port;
            s.launch_quick_target(
                "127.0.0.1".into(),
                "netcatty".into(),
                String::new(),
                String::new(),
                false,
                cx,
            )
            .unwrap();
            s.active_tab_id.clone()
        })
    });
    let accept = |ui: &mut VisualTestContext| {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(25));
            ui.run_until_parked();
            match server.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                other => panic!("accepting test Telnet connection: {other:?}"),
            }
            assert!(Instant::now() < deadline, "expected a connection on {port}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let _first_connection = accept(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, cx| s.on_split_action(true, cx)));
    let _second_connection = accept(&mut ui);
    let pane = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .focused_session_id(&workspace, cx)
            .unwrap()
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    while !ui.update(|_, cx| {
        let s = shell.read(cx);
        s.workspace_controller
            .sessions
            .get_session(&pane)
            .unwrap()
            .read(cx)
            .status
            == netcatty_terminal::SessionStatus::Connected
    }) {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(25));
        ui.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "split Telnet connection did not become ready"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    menu(
        &mut ui,
        Box::leak(format!("workspace-tab-{workspace}").into_boxed_str()),
    );
    click(
        &mut ui,
        Box::leak(format!("tab-ctx-detach-{pane}").into_boxed_str()),
    );
    let detached = ui.update(|_, cx| {
        let s = shell.read(cx);
        let tab = s.tabs.iter().find(|tab| tab.id == s.active_tab_id).unwrap();
        assert!(tab.host_id.is_none());
        assert_eq!(
            s.workspace_controller
                .focused_session_id(&tab.id, cx)
                .as_deref(),
            Some(pane.as_str())
        );
        assert_eq!(
            s.transient_hosts[&tab.id].id,
            s.transient_hosts[&workspace].id
        );
        assert_eq!(
            s.selected_protocol_ports[&tab.id],
            (HostProtocol::Telnet, port)
        );
        assert!(s.vault_runtime.as_ref().unwrap().payload().hosts.is_empty());
        tab.id.clone()
    });
    menu(
        &mut ui,
        Box::leak(format!("work-tab-{detached}").into_boxed_str()),
    );
    assert!(ui.debug_bounds("tab-ctx-edit-host").is_none());
    assert!(matches!(server.accept(), Err(error) if error.kind() == ErrorKind::WouldBlock));
    click(&mut ui, "tab-ctx-reconnect");
    let _reconnected = accept(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, cx| s.workspace_controller.close_all(cx)));
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore="requires the packaged clients and isolated Mosh and ET services"]
fn native_window_roaming_progress_and_remote_shell(){
    use netcatty_domain::models::{BuiltInHostProtocol,HostAuthMethod,HostProtocol as Stored};
    use netcatty_terminal::backend::SessionStatus;
    let root=std::env::temp_dir().join(format!("netcatty-roaming-window-{}",uuid::Uuid::new_v4()));
    let (mut test,shell,mut ui)=window(&root);
    let password=std::env::var("NETCATTY_ET_TEST_PASSWORD").unwrap();
    for (protocol,port,bad) in [(BuiltInHostProtocol::Et,24272,false),(BuiltInHostProtocol::Et,24272,true),(BuiltInHostProtocol::Mosh,24274,false),(BuiltInHostProtocol::Mosh,24274,true)]{
        let id=uuid::Uuid::new_v4().to_string();
        let host=Host{id:id.clone(),hostname:"127.0.0.1".into(),label:format!("Roaming {protocol:?}"),username:"roamingfixture".into(),port:Some(port),
            protocol:Some(Stored::BuiltIn(protocol)),auth_method:Some(HostAuthMethod::Password),et_port:Some(if bad{1}else{24273}),
            startup_command:Some("printf 'roaming-startup-%s\\n' $((80+31))".into()),
            mosh_server_path:Some(if bad{"/missing/fixture"}else{"/usr/local/bin/netcatty-test-mosh-server"}.into()),..Default::default()};
        let session=ui.update(|w,cx|shell.update(cx,|s,cx|{
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"Roaming lab");
            let vault=s.vault_runtime.as_mut().unwrap();
            vault.store_secret(&format!("host:password:{id}"),&password).unwrap();
            vault.upsert_host(host).unwrap();
            s.handle_vault_action(VaultAction::ActivateHost(id),w,cx);
            let sid=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
            s.workspace_controller.sessions.get_session(&sid).unwrap()
        }));
        let mut accepted=false;
        let mut sent=false;
        let start=std::time::Instant::now();
        loop{
            ui.run_until_parked();
            let (status,prompt,screen,log,detail)=ui.update(|w,cx|{
                w.render_frame(cx);
                let state=session.read(cx);
                (state.status,state.active_prompt.is_some(),state.screen_snapshot_text(300),state.connection_logs.clone(),state.last_error.clone())
            });
            if prompt && !accepted{
                assert_ne!(status,SessionStatus::Connected);
                click(&mut ui,"connection-action-Continue");
                accepted=true;
            }
            if status==SessionStatus::Connected && !sent{
                assert!(!bad,"failed protocol reached Connected");
                assert!(accepted);
                assert!(log.iter().any(|line|line.contains("waiting for the")));
                ui.update(|_,cx|session.update(cx,|s,cx|s.send_input(bytes::Bytes::from_static(b"printf 'remote-window-%s\\n' $((412+907))\r"),cx)));
                sent=true;
            }
            if bad && detail.is_some(){assert!(!sent);break;}
            if !bad && sent {
                ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(30));
                if screen.contains("remote-window-1319") && screen.contains("roaming-startup-111") {break;}
            }
            assert!(start.elapsed()<std::time::Duration::from_secs(45),"timeout {protocol:?} bad={bad} status={status:?} details={detail:?} screen={screen:?} logs={log:?}");
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        ui.update(|_,cx|shell.update(cx,|s,cx|{
            let sid=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
            s.workspace_controller.sessions.disconnect_session(&sid,cx);
        }));
    }
    test.quit();
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn switcher_opens_the_shared_wizard_with_warnings_and_clears_them_for_the_next_host() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.appearance.update(cx, |store, cx| store.set_ui_language("zh-CN", cx));
            cx.notify();
        });
        w.render_frame(cx);
    });
    let warning = "部分 SSH 参数已被忽略: -o ServerAliveInterval, -J";

    click(&mut ui, "vault-connect-btn");
    ui.simulate_input("ssh -o ServerAliveInterval=15 -J relay -p 2222 dev@example.test");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("qs-direct-connect").is_some());
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        assert!(!s.quick_switcher_open);
        assert_eq!(s.quick_connect.port, 2222);
        assert_eq!(s.quick_connect_endpoint_input.read(cx).value(), "example.test");
        assert_eq!(s.quick_connect_username_input.read(cx).value(), "dev");
    });
    let banner = ui.debug_bounds(warning).expect("visible, translated warning");
    assert!(banner.bottom() <= ui.debug_bounds("qc-ssh").unwrap().top());
    click(&mut ui, "qc-next");
    assert!(ui.debug_bounds(warning).is_some());
    click(&mut ui, "qc-close");
    ui.update(|w, cx| assert!(!shell.read(cx).vault_search_input.focus_handle(cx).is_focused(w)));

    click(&mut ui, "vault-connect-btn");
    ui.simulate_input(r"rdp://CORP\Admin@10.0.0.5:3390");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "qs-direct-connect");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.quick_connect.protocol, HostProtocol::Rdp);
        assert_eq!(s.quick_connect.port, 3390);
        assert_eq!(s.quick_connect_username_input.read(cx).value(), "Admin");
        assert_eq!(s.quick_connect_domain_input.read(cx).value(), "CORP");
        assert!(s.quick_connect.warnings.is_empty());
    });
    assert!(ui.debug_bounds(warning).is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_search_quick_connect_button_enter_warnings_clear_and_switcher_fallback() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_search_input
                .update(cx, |i, cx| i.set_value("prod server", w, cx));
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-search-quick-connect-zap").is_none());
    let idle = ui.debug_bounds("vault-connect-btn").unwrap();
    assert_eq!(idle.size.height, px(40.));
    click(&mut ui, "vault-connect-btn");
    ui.update(|w, cx| {
        assert!(shell.read(cx).quick_switcher_open);
        assert!(!shell.read(cx).quick_connect.open);
        shell.update(cx, |s, cx| {
            s.quick_switcher_open = false;
            s.vault_search_input.update(cx, |i, cx| {
                i.set_value("ssh -A -i ~/.ssh/id_rsa deploy@10.2.0.8", w, cx);
            });
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-search-quick-connect-zap").is_some());
    let quick = ui.debug_bounds("vault-connect-btn").unwrap();
    assert_eq!(quick.size.width - idle.size.width, px(8.));
    assert!(ui.debug_bounds("vault-search-clear").is_some());
    click(&mut ui, "vault-search-clear");
    ui.update(|w, cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_search_input.read(cx).value(), "");
        assert!(s.vault_search_input.read(cx).focus_handle(cx).is_focused(w));
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-search-quick-connect-zap").is_none());

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_search_input.update(cx, |i, cx| {
                i.set_value("ssh -A -i ~/.ssh/id_rsa deploy@10.2.0.8", w, cx);
            });
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-connect-btn");
    ui.update(|w, cx| {
        let s = shell.read(cx);
        assert!(s.quick_connect.open);
        assert!(!s.quick_switcher_open);
        assert_eq!(s.quick_connect.protocol, HostProtocol::Ssh);
        assert_eq!(s.quick_connect_endpoint_input.read(cx).value(), "10.2.0.8");
        assert_eq!(s.quick_connect_username_input.read(cx).value(), "deploy");
        assert!(s.quick_connect.warnings.iter().any(|w| w == "-A"));
        assert!(s.quick_connect.warnings.iter().any(|w| w == "-i"));
    });
    click(&mut ui, "qc-back");
    ui.update(|w, cx| {
        assert!(shell.read(cx).vault_search_input.focus_handle(cx).is_focused(w));
        shell.update(cx, |s, cx| {
            s.vault_search_input.update(cx, |i, cx| {
                i.set_value("rdp://CORP\\Admin@10.0.0.5:3390", w, cx);
            });
        });
        w.render_frame(cx);
    });
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        assert!(s.quick_connect.open);
        assert_eq!(s.quick_connect.protocol, HostProtocol::Rdp);
        assert_eq!(s.quick_connect.port, 3390);
        assert_eq!(s.quick_connect_endpoint_input.read(cx).value(), "10.0.0.5");
        assert_eq!(s.quick_connect_username_input.read(cx).value(), "Admin");
        assert_eq!(s.quick_connect_domain_input.read(cx).value(), "CORP");
    });
    click(&mut ui, "qc-next");
    click(&mut ui, "qc-close");
    ui.update(|w, cx| assert!(shell.read(cx).vault_search_input.focus_handle(cx).is_focused(w)));
    app.quit();
}

#[::core::prelude::v1::test]
fn et_server_port_is_independent_of_saved_ssh_port() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    for (id, port, et_port) in [("custom", Some(24491), Some(24492)), ("defaults", None, None)] {
        vault.upsert_host(Host {
            id: id.into(), label: id.into(), hostname: "127.0.0.1".into(),
            username: "lab".into(), port, et_port,
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Et)),
            ..Default::default()
        }).unwrap();
    }
    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        for (id, ssh, et) in [("custom", 24491, 24492), ("defaults", 22, 2022)] {
            let entry = s.find_host_with_group(id).unwrap().0;
            let TerminalLaunchSpec::EternalTerminal(cfg) = s.terminal_launch_for_host("", entry, None).unwrap() else {
                panic!("expected ET launch");
            };
            assert_eq!(cfg.et_port, et);
            assert_eq!(cfg.ssh.unwrap().port, ssh);
        }
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_network_device_forwarding_respects_roaming_suppression_and_temporary_defaults() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.temporary_connections_network_device_mode = true;
            s.terminal_settings.temporary_connections_allow_legacy_algorithms = true;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault
        .upsert_host(Host {
            id: "cisco-ssh".into(),
            label: "Core Switch".into(),
            hostname: "10.0.0.1".into(),
            username: "admin".into(),
            device_type: Some("network".into()),
            ..Default::default()
        })
        .unwrap();
    vault
        .upsert_host(Host {
            id: "mosh-with-device-type".into(),
            label: "Mosh Override".into(),
            hostname: "10.0.0.2".into(),
            username: "ops".into(),
            device_type: Some("network".into()),
            mosh_enabled: Some(true),
            ..Default::default()
        })
        .unwrap();

    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let entry = s.find_host_with_group("cisco-ssh").unwrap().0;
        let host = s.resolved_session_host("", "cisco-ssh");
        let TerminalLaunchSpec::Ssh(ssh_cfg) =
            s.terminal_destination_launch("", entry, host.as_ref()).unwrap()
        else {
            panic!("expected SSH launch");
        };
        assert!(ssh_cfg.is_network_device);

        let entry_mosh = s.find_host_with_group("mosh-with-device-type").unwrap().0;
        let host_mosh = s.resolved_session_host("", "mosh-with-device-type");
        let TerminalLaunchSpec::Mosh(mosh_cfg) =
            s.terminal_destination_launch("", entry_mosh, host_mosh.as_ref()).unwrap()
        else {
            panic!("expected Mosh launch");
        };
        assert!(!mosh_cfg.ssh.unwrap().is_network_device);
    });

    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.quick_connect.protocol = HostProtocol::Ssh;
            s.quick_connect.port = 22;
            s.launch_quick_target(
                "10.0.0.9".into(),
                "netops".into(),
                String::new(),
                String::new(),
                false,
                cx,
            )
            .unwrap();
        });
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        let tab = s.tabs.last().unwrap();
        let sid = s.workspace_controller.focused_session_id(&tab.id, cx).unwrap();
        let TerminalLaunchSpec::Ssh(cfg) = s
            .workspace_controller
            .sessions
            .session_launch_spec(&sid)
            .unwrap()
        else {
            panic!("expected temporary SSH spec");
        };
        assert!(cfg.is_network_device);
        assert!(cfg.legacy_algorithms);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn p4_01_and_p4_02_sync_default_proxy_and_sftp_bookmarks_end_to_end() {
    use crate::shell::ui_test_support::offline_window as window;
    use netcatty_domain::models::{ProxyConfig, ProxyProfile, ProxyType, SftpBookmark};

    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_path_buf(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.hosts.push(Host {
        id: "h1".into(),
        label: "Prod".into(),
        hostname: "10.0.0.10".into(),
        username: "ops".into(),
        ..Default::default()
    });
    payload.proxy_profiles = vec![
        ProxyProfile {
            id: "p1".into(),
            label: "Proxy One".into(),
            config: ProxyConfig {
                kind: ProxyType::Socks5,
                host: "proxy1.local".into(),
                port: 1080,
                username: None,
                password: None,
                identity_id: None,
                command: None,
                extras: Default::default(),
            },
            created_at: 1,
            updated_at: None,
            order: None,
            extras: Default::default(),
        },
        ProxyProfile {
            id: "p2".into(),
            label: "Proxy Two".into(),
            config: ProxyConfig {
                kind: ProxyType::Http,
                host: "proxy2.local".into(),
                port: 8080,
                username: None,
                password: None,
                identity_id: None,
                command: None,
                extras: Default::default(),
            },
            created_at: 2,
            updated_at: None,
            order: None,
            extras: Default::default(),
        },
    ];
    vault.replace_payload(payload).unwrap();

    let (app, shell, mut ui) = window(root.path());

    // 1. Vault > Proxies sets p1 as global default -> SettingsRuntime, SSH, and RDP/VNC all see p1.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Proxies(
                    crate::chrome::vault::proxies::ProxiesAction::SetGlobalDefault("p1".into()),
                )),
                w,
                cx,
            );
        });
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(
            s.settings_runtime
                .as_ref()
                .unwrap()
                .settings()
                .default_proxy_profile_id
                .as_deref(),
            Some("p1")
        );
        assert_eq!(s.effective_default_proxy_profile_id(), Some("p1"));
        assert_eq!(
            s.resolved_session_host("", "h1")
                .unwrap()
                .proxy_profile_id
                .as_deref(),
            Some("p1")
        );
        assert_eq!(
            s.direct_desktop_proxy("", "h1").unwrap().unwrap().host,
            "proxy1.local"
        );
    });

    // 2. Settings > Network updates settings.json to p2 -> sync_settings_from_disk propagates to
    //    SSH/Telnet, RDP/VNC, Vault > Proxies badge, and vault.payload.settings (no split-brain).
    SettingsRuntime::open_in_dir(root.path().to_path_buf())
        .unwrap()
        .update_settings(|s| s.default_proxy_profile_id = Some("p2".into()))
        .unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.last_settings_mtime = None;
            s.sync_settings_from_disk(cx);
        });
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.effective_default_proxy_profile_id(), Some("p2"));
        assert_eq!(
            s.resolved_session_host("", "h1")
                .unwrap()
                .proxy_profile_id
                .as_deref(),
            Some("p2")
        );
        assert_eq!(
            s.direct_desktop_proxy("", "h1").unwrap().unwrap().host,
            "proxy2.local"
        );
        assert!(s
            .vault_subpages
            .proxies
            .profiles
            .iter()
            .find(|p| p.id == "p2")
            .unwrap()
            .is_global_default);
        assert!(!s
            .vault_subpages
            .proxies
            .profiles
            .iter()
            .find(|p| p.id == "p1")
            .unwrap()
            .is_global_default);
    });

    // 3. Cloud merge updates sftpGlobalBookmarks, host.sftp_bookmarks, and defaultProxyProfileId ->
    //    reload_after_cloud_merge refreshes live SftpState bookmarks and Proxies badge.
    let mut merged_vault = VaultRuntime::open_in_dir(root.path().to_path_buf(), true).unwrap();
    let mut merged_payload = merged_vault.payload().clone();
    merged_payload.proxy_profiles.push(ProxyProfile {
        id: "p3".into(),
        label: "Proxy Three".into(),
        config: ProxyConfig {
            kind: ProxyType::Socks5,
            host: "proxy3.local".into(),
            port: 1081,
            username: None,
            password: None,
            identity_id: None,
            command: None,
            extras: Default::default(),
        },
        created_at: 3,
        updated_at: None,
        order: None,
        extras: Default::default(),
    });
    merged_payload.hosts[0].sftp_bookmarks = Some(vec![SftpBookmark {
        id: "host-bm-1".into(),
        path: "/srv/app".into(),
        label: "App".into(),
        global: None,
    }]);
    merged_payload.settings = None;
    merged_payload.raw_settings_json = Some(serde_json::json!({
        "defaultProxyProfileId": "p3",
        "sftpGlobalBookmarks": [
            { "id": "glob-bm-1", "path": "/etc/nginx", "label": "Nginx", "global": true }
        ]
    }));
    merged_vault.replace_payload(merged_payload).unwrap();

    ui.update(|_, cx| {
        cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(
            root.path().to_path_buf(),
        ));
        shell.update(cx, |s, cx| s.reload_after_cloud_merge(cx));
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.sftp_state.global_bookmarks.len(), 1);
        assert_eq!(s.sftp_state.global_bookmarks[0].path, "/etc/nginx");
        assert_eq!(s.sftp_state.host_bookmarks.get("h1").unwrap().len(), 1);
        assert_eq!(s.sftp_state.host_bookmarks.get("h1").unwrap()[0].path, "/srv/app");
        assert!(s
            .vault_subpages
            .proxies
            .profiles
            .iter()
            .find(|p| p.id == "p3")
            .unwrap()
            .is_global_default);
    });

    app.quit();
}
#[::core::prelude::v1::test]
fn quick_roaming_preserves_ssh_bootstrap_and_explicit_flags_after_group_move() {
    use crate::shell::ui_test_support::offline_window;
    use HostProtocol::*;
    let root = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings
                .temporary_connections_network_device_mode = true;
            s.terminal_settings
                .temporary_connections_allow_legacy_algorithms = true;
        })
        .unwrap();
    let (_test, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut data = v.payload().clone();
            data.custom_groups.push("Roaming".into());
            data.group_configs.push(
                serde_json::from_value(serde_json::json!({
                    "path":"Roaming","moshEnabled":true,"telnetEnabled":true,"telnetPort":2323
                }))
                .unwrap(),
            );
            v.replace_payload(data).unwrap();
            s.refresh_named_rows();
            let check = |spec: &TerminalLaunchSpec, proto: HostProtocol, temporary: bool| {
                let ssh = match (spec, proto) {
                    (TerminalLaunchSpec::Ssh(cfg), Ssh) => cfg,
                    (TerminalLaunchSpec::Mosh(cfg), Mosh) => {
                        assert_eq!(cfg.port, port);
                        cfg.ssh.as_deref().unwrap()
                    }
                    (TerminalLaunchSpec::EternalTerminal(cfg), Et) => {
                        assert_eq!(cfg.ssh_port, Some(port));
                        assert_eq!(cfg.et_port, 2022);
                        cfg.ssh.as_deref().unwrap()
                    }
                    _ => panic!("wrong quick transport for {proto:?}"),
                };
                assert_eq!(ssh.port, port);
                assert_eq!(ssh.legacy_algorithms, temporary);
                assert_eq!(ssh.is_network_device, temporary && proto == Ssh);
            };
            for proto in [Ssh, Mosh, Et] {
                for save in [false, true] {
                    s.quick_connect.protocol = proto;
                    s.quick_connect.port = port;
                    s.launch_quick_target(
                        "127.0.0.1".into(),
                        "fixture".into(),
                        "synthetic".into(),
                        String::new(),
                        save,
                        cx,
                    )
                    .unwrap();
                    let tab = s.tabs.last().unwrap();
                    let sid = s
                        .workspace_controller
                        .focused_session_id(&tab.id, cx)
                        .unwrap();
                    let spec = s
                        .workspace_controller
                        .sessions
                        .session_launch_spec(&sid)
                        .unwrap();
                    check(spec, proto, !save);
                    if !save {
                        let raw = s.transient_hosts.get(&tab.id).unwrap();
                        assert_eq!(raw.protocol, Some(ui_proto_to_domain(Ssh)));
                        assert_eq!(raw.mosh_enabled, Some(proto == Mosh));
                        assert_eq!(raw.et_enabled, Some(proto == Et));
                        continue;
                    }
                    let id = tab.host_id.clone().unwrap();
                    let v = s.vault_runtime.as_mut().unwrap();
                    assert_eq!(
                        v.move_hosts_to_group(
                            &std::collections::HashSet::from([id.clone()]),
                            "Roaming"
                        )
                        .unwrap(),
                        1
                    );
                    s.vault_runtime = Some(v.reopen().unwrap());
                    s.refresh_named_rows();
                    let effective = s.resolved_session_host("", &id).unwrap();
                    assert_eq!(effective.group.as_deref(), Some("Roaming"));
                    assert_eq!(effective.telnet_enabled, Some(false));
                    let entry = s.host_by_id(&id).unwrap();
                    let spec = s
                        .terminal_destination_launch("", entry, Some(&effective))
                        .unwrap();
                    check(&spec, proto, false);
                }
            }
        })
    });
}
