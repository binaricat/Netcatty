use super::*;
use crate::runtime::terminal_runtime::TerminalRuntimeCallbacks;
use crate::shell::ui_test_support::window;
use netcatty_domain::{BuiltInHostProtocol, Host};
use netcatty_terminal::TerminalConfig;
use netcatty_transport::{MoshConfig, SshConnectConfig};

#[::core::prelude::v1::test]
fn mosh_terminal_resolves_ssh_config_and_projects_browser_route() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    app.background_executor.allow_parking();

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = Host {
                id: "mosh-host".into(),
                label: "Mosh Lab".into(),
                hostname: "127.0.0.1".into(),
                port: Some(2222),
                username: "ops".into(),
                protocol: Some(netcatty_domain::HostProtocol::BuiltIn(
                    BuiltInHostProtocol::Ssh,
                )),
                mosh_enabled: Some(true),
                ..Default::default()
            };
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(host.clone())
                .unwrap();
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");

            let owner = "sess-mosh-1".to_string();
            let mut ssh_cfg = SshConnectConfig::default();
            ssh_cfg.hostname = "127.0.0.1".into();
            ssh_cfg.port = 2222;
            ssh_cfg.username = "ops".into();

            let mosh_with_ssh = MoshConfig {
                ssh: Some(Box::new(ssh_cfg)),
                session_id: owner.clone(),
                hostname: "127.0.0.1".into(),
                port: 2222,
                username: "ops".into(),
                mosh_binary: Some("/nonexistent/netcatty-mosh-fixture".into()),
                mosh_server_path: None,
                ssh_identity_file: None,
                extra_args: Vec::new(),
                cols: 80,
                rows: 24,
            };

            let resolved = s
                .mosh_browser_ssh_config(&owner, &mosh_with_ssh, cx)
                .expect("mosh ssh config from launch spec");
            assert_eq!(resolved.session_id, owner);
            assert_eq!(resolved.hostname, "127.0.0.1");
            assert_eq!(resolved.port, 2222);
            assert_eq!(resolved.username, "ops");

            let mosh_without_ssh = MoshConfig {
                ssh: None,
                ..mosh_with_ssh
            };
            let session = s.workspace_controller.sessions.spawn_session(
                owner.clone(),
                "Mosh Lab",
                "127.0.0.1:2222",
                TerminalLaunchSpec::Mosh(mosh_without_ssh.clone()),
                None,
                TerminalConfig::default(),
                TerminalRuntimeCallbacks::default(),
                cx,
            );
            session.update(cx, |sess, _| {
                sess.host_id = Some("mosh-host".into());
            });

            let fallback = s
                .mosh_browser_ssh_config(&owner, &mosh_without_ssh, cx)
                .expect("mosh ssh config fallback from vault host");
            assert_eq!(fallback.session_id, owner);
            assert_eq!(fallback.hostname, "127.0.0.1");
            assert_eq!(fallback.port, 2222);

            s.side_panel_state.open = true;
            s.side_panel_state.open_tool(SidePanelTool::HostBrowser);
            s.host_browsers.current = Some(owner.clone());

            session.update(cx, |sess, _| {
                sess.status = netcatty_terminal::SessionStatus::Connected;
            });
            s.host_browsers.routed_webview = Some(false);
            s.project_browser_route(cx);
            assert_eq!(s.side_panel_state.browser.route, BrowserRouteStatus::Unsupported);
            for action in [
                SidePanelAction::BrowserNavigateUrl("http://localhost:8080".into()),
                SidePanelAction::BrowserOpenBookmark("https://example.org".into()),
            ] {
                assert!(s.handle_live_browser_action(&action, w, cx));
                assert!(s.side_panel_state.browser.status_notice.is_none());
                assert!(s.side_panel_state.browser.url.is_empty());
            }
            s.host_browsers.routed_webview = Some(true);
            session.update(cx, |sess, _| {
                sess.status = netcatty_terminal::SessionStatus::Connecting;
            });
            s.project_browser_route(cx);
            assert_eq!(
                s.side_panel_state.browser.route,
                BrowserRouteStatus::Connecting
            );

            session.update(cx, |sess, _| {
                sess.status = netcatty_terminal::SessionStatus::Connected;
            });
            s.host_browsers.live.pending_route = Some(uuid::Uuid::new_v4());
            s.host_browsers.live.route_requested = true;
            s.project_browser_route(cx);
            assert_eq!(
                s.side_panel_state.browser.route,
                BrowserRouteStatus::Connecting
            );

            s.host_browsers.live.pending_route = None;
            s.project_browser_route(cx);
            assert_eq!(
                s.side_panel_state.browser.route,
                BrowserRouteStatus::Disconnected
            );

            session.update(cx, |sess, _| {
                sess.status = netcatty_terminal::SessionStatus::Disconnected;
            });
            s.host_browsers.live.route_requested = false;
            s.project_browser_route(cx);
            assert_eq!(
                s.side_panel_state.browser.route,
                BrowserRouteStatus::Disconnected
            );

            s.workspace_controller.sessions.close_session(&owner);
            let _ = w;
        });
    });

    app.quit();
}

#[::core::prelude::v1::test]
fn vault_browser_reuses_matching_workspace_pane_and_skips_hidden_tabs() {
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(profile.path());
    app.background_executor.allow_parking();

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let hosts = ["west", "east"].map(|id| Host {
                id: id.into(),
                label: id.into(),
                hostname: "localhost".into(),
                protocol: Some(netcatty_domain::HostProtocol::BuiltIn(
                    BuiltInHostProtocol::Local,
                )),
                local_shell: Some("/bin/sh".into()),
                ..Default::default()
            });
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts.extend(hosts);
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();

            let hidden = s
                .create_workspace_targets(false, &["east".into()], cx)
                .unwrap()
                .unwrap();
            s.catty_opened_sessions.silent_tabs.insert(hidden.clone());
            let visible = s
                .create_workspace_targets(false, &["west".into(), "east".into()], cx)
                .unwrap()
                .unwrap();
            let workspace = s.workspace_controller.get_workspace(&visible).unwrap();
            let ids = workspace.read(cx).root.collect_session_ids();
            assert_eq!(workspace.read(cx).focused_session_id, ids[0]);
            let count = s.tabs.len();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.open_vault_browser("east", w, cx);
            assert_eq!(s.tabs.len(), count);
            assert_eq!(s.active_tab_id, visible);
            assert_eq!(workspace.read(cx).focused_session_id, ids[1]);
            assert_eq!(s.host_browsers.current.as_ref(), Some(&ids[1]));
            assert!(s.side_panel_state.has_tool(SidePanelTool::HostBrowser));
            s.open_vault_browser("west", w, cx);
            assert_eq!(s.host_browsers.current.as_ref(), Some(&ids[0]));
            assert_eq!(s.tabs.len(), count);
            let panel = &mut s.side_panel_state;
            panel.browser.url = "https://preserve.invalid/".into();
            panel.apply(SidePanelAction::SplitPaneWithTool {
                direction: SplitDirection::Vertical,
                tool: SidePanelTool::Notes,
            });
            let notes = panel.panes.iter().find(|p| p.tool == SidePanelTool::Notes).unwrap().id.clone();
            panel.apply(SidePanelAction::ClosePane(notes));
            s.select_browser_session(w, cx);
            assert_eq!(s.side_panel_state.browser.url, "https://preserve.invalid/");
            let panel = &mut s.side_panel_state;
            panel.apply(SidePanelAction::SplitPaneWithTool {
                direction: SplitDirection::Vertical,
                tool: SidePanelTool::Notes,
            });
            let browser = panel.panes.iter().find(|p| p.tool == SidePanelTool::HostBrowser).unwrap().id.clone();
            panel.apply(SidePanelAction::ClosePane(browser));
            s.select_browser_session(w, cx);
            assert!(s.side_panel_state.has_tool(SidePanelTool::Notes));
            assert!(s.side_panel_state.browser.url.is_empty());
            assert!(!s.host_browsers.parked.contains_key(&ids[1]));
            s.close_tab(&hidden, cx);
            s.close_tab(&visible, cx);
        })
    });
    app.quit();
}
