use super::*;
use crate::shell::ui_test_support::{wait, window};
use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::types::KnownHostRecord;

#[::core::prelude::v1::test]
#[ignore = "isolated SSH fixture with HTTP forwarding and forced browser disconnect"]
fn browser_independent_ssh_route_survives_terminal_disconnect_and_retries() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let (runtime, owner) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            install_route_host(s);
            s.open_vault_browser("route", w, cx);
            (
                TokioRuntime::handle(cx),
                s.host_browsers.current.clone().unwrap(),
            )
        })
    });
    let connected = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.host_browsers
                .live
                .tunnel
                .as_ref()
                .is_some_and(|t| t.is_active())
        })
    };
    wait(&mut ui, "browser SSH connection", connected);
    let get = |ui: &mut VisualTestContext| {
        let tunnel = ui.read(|cx| shell.read(cx).host_browsers.live.tunnel.clone().unwrap());
        let page = runtime.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(6),
                tunnel.fetch_http_via_tunnel("127.0.0.1", 8080, "/health"),
            )
            .await
            .unwrap()
            .unwrap()
        });
        assert!(page.contains("dedicated-browser"));
        tunnel.socks_port()
    };
    let first = get(&mut ui);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(
                s.workspace_controller
                    .sessions
                    .get_ssh_connection(&owner)
                    .is_some()
            );
            s.workspace_controller
                .sessions
                .disconnect_session(&owner, cx);
            s.start_browser_route(cx);
        })
    });
    ui.run_until_parked();
    assert_eq!(get(&mut ui), first);
    // Drop only the SSH transport carrying HTTP, with the panel parked.
    ui.update(|w, cx| shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx)));
    std::fs::write(std::env::var("NETCATTY_BROWSER_DROP").unwrap(), []).unwrap();
    wait(&mut ui, "parked browser disconnect", |ui| {
        ui.read(|cx| {
            shell
                .read(cx)
                .host_browsers
                .parked
                .get(&owner)
                .is_some_and(|(panel, live)| {
                    live.tunnel.is_none()
                        && !panel.socks5_proxy_active
                        && panel.socks5_proxy_addr.is_empty()
                        && panel.route == BrowserRouteStatus::Disconnected
                })
        })
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_vault_browser("route", w, cx);
            assert_eq!(s.host_browsers.current.as_ref(), Some(&owner));
            s.start_browser_route(cx);
            let pending = s.host_browsers.live.pending_route.unwrap();
            s.start_browser_route(cx);
            assert_eq!(s.host_browsers.live.pending_route, Some(pending));
        })
    });
    wait(&mut ui, "browser manual retry", connected);
    let second = get(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.select_browser_session(w, cx);
            assert!(
                s.workspace_controller
                    .sessions
                    .get_session(&owner)
                    .is_some()
            );
            assert!(s.host_browsers.live.tunnel.is_none());
        })
    });
    wait(&mut ui, "browser listener released", |_| {
        std::net::TcpStream::connect(("127.0.0.1", second)).is_err()
    });
    app.quit();
}

fn install_route_host(s: &mut NetcattyShell) {
    let env = |key| std::env::var(key).unwrap();
    let port = env("NETCATTY_BROWSER_PORT").parse().unwrap();
    s.workspace_controller
        .sessions
        .host_key_store()
        .save(KnownHostRecord {
            hostname: "127.0.0.1".into(),
            port,
            key_type: "ssh-ed25519".into(),
            public_key_openssh: env("NETCATTY_BROWSER_SERVER_KEY"),
            fingerprint_sha256: env("NETCATTY_BROWSER_SERVER_FP"),
        });
    let host = Host {
        id: "route".into(),
        label: "Browser test".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Password),
        auth_policy_version: Some(1),
        ..Default::default()
    };
    s.vault_runtime
        .as_mut()
        .unwrap()
        .save_host_form_with_password(host, Some(env("NETCATTY_BROWSER_PASSWORD")))
        .unwrap();
    s.refresh_named_rows();
}

#[::core::prelude::v1::test]
#[ignore = "isolated SSH fixture advertising a Cisco server identification"]
fn browser_auto_open_respects_live_network_banner() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let (tab, session) = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            install_route_host(s);
            let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
            prefs.terminal_side_panel_auto_open = true;
            prefs.terminal_side_panel_auto_open_tab = Some("sftp".into());
            s.activate_vault_host("route".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, sid)
        })
    });
    wait(&mut ui, "vendor SSH connection", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .sessions
                .get_session(&session)
                .unwrap()
                .read(cx)
                .status
                == netcatty_terminal::SessionStatus::Connected
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(
                s.workspace_controller
                    .sessions
                    .get_ssh_connection(&session)
                    .unwrap()
                    .remote_ssh_version_banner()
                    .contains("Cisco-")
            );
            assert_eq!(s.owning_tab_for_session(&session, cx).as_ref(), Some(&tab));
            assert!(!s.side_panel_state.tab_layouts.contains_key(&tab));
            let tool = |s: &NetcattyShell| s.side_panel_state.tab_open_tools.get(&tab).cloned();
            assert_eq!(tool(s), None);
            // Rendering the window may reload the settings snapshot. Reapply
            // both values before exercising the decision synchronously.
            let prefs = s.settings_runtime.as_mut().unwrap().settings_mut();
            prefs.terminal_side_panel_auto_open = true;
            prefs.terminal_side_panel_auto_open_tab = Some("sftp".into());
            s.maybe_auto_open_side_panel_on_connect(&session, Some("route"), cx);
            assert_eq!(tool(s), None);
            s.settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .terminal_side_panel_auto_open_tab = Some("browser".into());
            s.maybe_auto_open_side_panel_on_connect(&session, Some("route"), cx);
            assert_eq!(tool(s), Some(SidePanelTool::HostBrowser.into()));
            assert!(
                s.side_panel_state.mounted_tabs_by_tool[&SidePanelTool::HostBrowser].contains(&tab)
            );
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            let v = s.vault_runtime.as_mut().unwrap();
            let mut h = v.find_domain_host("route").unwrap().clone();
            h.auto_open_sftp_panel = Some(true);
            v.upsert_host(h).unwrap();
            s.maybe_auto_open_side_panel_on_connect(&session, Some("route"), cx);
            assert_eq!(tool(s), Some(SidePanelTool::Sftp.into()));
            s.close_tab(&tab, cx);
        })
    });
    app.quit();
}
