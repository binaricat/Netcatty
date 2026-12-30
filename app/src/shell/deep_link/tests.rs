use super::*;
use crate::shell::ui_test_support::window;
use base64::Engine as _;

fn encode_jms(value: &serde_json::Value) -> String {
    format!(
        "jms://{}",
        base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(value).unwrap())
    )
}

#[::core::prelude::v1::test]
fn forwarded_launch_intents_wait_for_unlock_and_dispatch_once() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.pending_deep_links.clear();
            shell.app_locked = true;
            // Explicit CLI launches must still bypass the disabled scheme switch.
            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({"sshDeepLinkEnabled": false}),
                );
            shell.enqueue_launch_intents(
                vec![LaunchIntent {
                    raw_url: "ssh://guest:fixture@127.0.0.1:1".into(),
                    tab_name: Some("Forwarded tab".into()),
                    via_command_line: true,
                }],
                cx,
            );
            shell.enqueue_launch_intents(
                vec![LaunchIntent {
                    raw_url: "telnet://fixture.invalid:2323".into(),
                    tab_name: None,
                    via_command_line: false,
                }],
                cx,
            );
            shell.schedule_pending_deep_links(window, cx);
            assert_eq!(shell.pending_deep_links.len(), 2);
            assert_eq!(
                shell.pending_deep_links[0].tab_name.as_deref(),
                Some("Forwarded tab")
            );
            assert!(shell.pending_deep_links[0].via_command_line);
            assert_eq!(
                shell.pending_deep_links[1].raw_url,
                "telnet://fixture.invalid:2323"
            );
            assert!(shell.vault_aside.is_none());
            shell.app_locked = false;
            shell.schedule_pending_deep_links(window, cx);
            assert!(shell.pending_deep_links.is_empty());
            shell.schedule_pending_deep_links(window, cx);
        });
    });
    ui.run_until_parked();
    ui.update(|_, cx| {
        let shell = shell.read(cx);
        assert!(shell.pending_deep_links.is_empty());
        let tabs: Vec<_> = shell
            .tabs
            .iter()
            .filter(|tab| tab.kind == WorkTabKind::Ssh)
            .collect();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].title, "Forwarded tab");
        assert!(tabs[0].host_id.is_none());
        assert_eq!(
            shell.transient_hosts[&tabs[0].id].password.as_deref(),
            Some("fixture")
        );
    });
}

#[::core::prelude::v1::test]
fn ssh_deep_link_opens_a_vault_draft_and_waits_for_unlock() {
    let root = std::env::temp_dir().join(format!("netcatty-deeplink-{}", uuid::Uuid::new_v4()));
    let (_app, shell, mut ui) = window(&root);
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.app_locked = true;
            shell.dispatch_deep_link_url("ssh://alice@example.com:2200", window, cx);
            assert_eq!(shell.pending_deep_links.len(), 1);
            assert_eq!(
                shell.pending_deep_links[0].raw_url,
                "ssh://alice@example.com:2200"
            );
            assert!(shell.vault_aside.is_none());
            shell.app_locked = false;
            let urls = std::mem::take(&mut shell.pending_deep_links);
            shell.drain_deep_links(urls, window, cx);
            assert_eq!(shell.active_tab_id, VAULT_TAB_ID);
            assert_eq!(shell.vault_aside, Some(VaultAsideKind::Host));
            assert!(shell.vault_selected_group_path.is_none());
            assert_eq!(shell.aside_hostname_input.read(cx).value(), "example.com");
            assert_eq!(shell.aside_username_input.read(cx).value(), "alice");
            assert_eq!(shell.aside_port_input.read(cx).value(), "2200");
            assert_eq!(
                shell.aside_label_input.read(cx).value(),
                "alice@example.com"
            );
            assert!(shell.aside_password_input.read(cx).value().is_empty());
            assert!(shell.aside_editing_host_id.is_none());
            assert!(shell.tabs.iter().all(|tab| tab.kind != WorkTabKind::Ssh));

            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({ "sshDeepLinkEnabled": false, "jmsDeepLinkEnabled": false }),
                );
            let tabs = shell.tabs.len();
            shell.dispatch_deep_link_url("ssh://bob@example.com", window, cx);
            shell.dispatch_deep_link_url(
                &encode_jms(&serde_json::json!({
                    "protocol": "ssh",
                    "token": { "id": "tok", "value": "secret" },
                    "endpoint": { "host": "127.0.0.1", "port": 1 }
                })),
                window,
                cx,
            );
            assert_eq!(shell.tabs.len(), tabs);
            assert_eq!(shell.aside_hostname_input.read(cx).value(), "example.com");
        });
    });
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn deep_link_explicit_arguments_wait_for_unlock_and_keep_the_tab_name() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    let parse = |args: &[&str]| {
        let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
        let mut intents = collect_launch_intents(&args);
        assert_eq!(intents.len(), 1);
        intents.remove(0)
    };
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({"sshDeepLinkEnabled":false}),
                );
            let before = shell.tabs.len();
            shell.app_locked = true;
            shell.dispatch_intent(
                parse(&[
                    "app.exe",
                    "/T",
                    "/N",
                    "Device",
                    "/SSH2",
                    "/L",
                    "guest",
                    "127.0.0.1",
                    "/P",
                    "1",
                ]),
                window,
                cx,
            );
            assert!(shell.vault_aside.is_none());
            assert_eq!(shell.pending_deep_links.len(), 1);
            shell.app_locked = false;
            let queue = std::mem::take(&mut shell.pending_deep_links);
            shell.drain_deep_links(queue, window, cx);
            assert_eq!(shell.aside_label_input.read(cx).value(), "Device");
            assert_eq!(shell.aside_hostname_input.read(cx).value(), "127.0.0.1");
            assert_eq!(shell.tabs.len(), before);
            shell.dispatch_intent(
                parse(&[
                    "app.exe",
                    "-newtab",
                    "Example",
                    "-ssh",
                    "guest@127.0.0.1",
                    "-P",
                    "1",
                    "-pw",
                    "temporary",
                ]),
                window,
                cx,
            );
            let tab = shell.tabs.last().unwrap();
            assert_eq!(tab.title, "Example");
            assert!(tab.host_id.is_none());
            let host = &shell.transient_hosts[&tab.id];
            assert!(netcatty_domain::deep_link::host_is_ephemeral(host));
            assert_eq!(host.password.as_deref(), Some("temporary"));
            assert!(shell
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .hosts
                .iter()
                .all(|h| h.id != host.id));
            shell.dispatch_intent(
                parse(&["app.exe", "-telnet", "127.0.0.1", "-P", "1"]),
                window,
                cx,
            );
            assert_eq!(shell.tabs.len(), before + 2);
            let telnet = &shell.transient_hosts[&shell.tabs.last().unwrap().id];
            assert_eq!(telnet.protocol.as_ref().unwrap().as_str(), "telnet");
            assert_eq!(telnet.telnet_port, Some(1));
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn telnet_deep_link_respects_shared_switch_and_legacy_opt_out() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            for flags in [
                serde_json::json!({"sshDeepLinkEnabled":false}),
                serde_json::json!({"sshDeepLinkEnabled":false,"telnetDeepLinkEnabled":true}),
                serde_json::json!({"sshDeepLinkEnabled":true,"telnetDeepLinkEnabled":false}),
            ] {
                shell
                    .settings_runtime
                    .as_mut()
                    .unwrap()
                    .settings_mut()
                    .extras
                    .insert("systemPrefs".into(), flags);
                let before = (shell.tabs.len(), shell.transient_hosts.len());
                shell.dispatch_deep_link_url("telnet://fixture.invalid:2323", window, cx);
                assert_eq!((shell.tabs.len(), shell.transient_hosts.len()), before);
            }
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn telnet_deep_link_matches_saved_and_uses_only_the_requested_password() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let saved = Host {
                id: "telnet-enabled".into(),
                label: "Router".into(),
                hostname: "127.0.0.1".into(),
                username: "other".into(),
                telnet_enabled: Some(true),
                telnet_port: Some(1),
                telnet_username: Some("operator".into()),
                charset: Some("GBK".into()),
                ..Default::default()
            };
            shell
                .vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(saved)
                .unwrap();
            shell.dispatch_deep_link_url("telnet://operator@127.0.0.1:1", window, cx);
            let saved_tab = shell.tabs.last().unwrap();
            assert_eq!(saved_tab.host_id.as_deref(), Some("telnet-enabled"));
            let saved_id = saved_tab.id.clone();
            shell.dispatch_deep_link_url("telnet://guest:temporary@127.0.0.1:1", window, cx);
            let tab = shell.tabs.last().unwrap();
            assert_ne!(tab.id, saved_id);
            assert!(tab.host_id.is_none());
            let host = &shell.transient_hosts[&tab.id];
            assert_eq!(host.charset.as_deref(), Some("GBK"));
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(host);
            let Some(TerminalLaunchSpec::Telnet(config)) =
                shell.terminal_destination_launch(&tab.id, &entry, Some(host))
            else {
                panic!("expected a Telnet session");
            };
            assert_eq!(config.port, 1);
            assert_eq!(config.username.as_deref(), Some("guest"));
            assert_eq!(config.password.as_deref(), Some("temporary"));
            let vault = shell.vault_runtime.as_ref().unwrap();
            assert!(vault.find_domain_host(&host.id).is_none());
            assert_eq!(
                vault
                    .find_domain_host("telnet-enabled")
                    .unwrap()
                    .telnet_username
                    .as_deref(),
                Some("operator")
            );
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn saved_ssh_and_enabled_jms_deep_links_open_sessions() {
    let root =
        std::env::temp_dir().join(format!("netcatty-deeplink-open-{}", uuid::Uuid::new_v4()));
    let (_app, shell, mut ui) = window(&root);
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let saved = netcatty_domain::models::Host {
                id: "saved-deep".into(),
                label: "Lab".into(),
                hostname: "127.0.0.1".into(),
                username: "tester".into(),
                port: Some(1),
                protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                    netcatty_domain::models::BuiltInHostProtocol::Ssh,
                )),
                mosh_enabled: Some(true),
                et_enabled: Some(true),
                ..netcatty_domain::models::Host::default()
            };
            shell
                .vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(saved)
                .unwrap();
            shell.dispatch_deep_link_url("ssh://tester@127.0.0.1:1", window, cx);
            let tab = shell
                .tabs
                .iter()
                .find(|tab| tab.host_id.as_deref() == Some("saved-deep"))
                .unwrap();
            assert_eq!(tab.kind, WorkTabKind::Ssh);
            let launched = shell.transient_hosts.get(&tab.id).unwrap();
            assert_eq!(launched.mosh_enabled, Some(false));
            assert_eq!(launched.et_enabled, Some(false));
            assert_eq!(
                launched.protocol,
                Some(netcatty_domain::models::HostProtocol::BuiltIn(
                    netcatty_domain::models::BuiltInHostProtocol::Ssh
                ))
            );

            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({ "sshDeepLinkEnabled": true, "jmsDeepLinkEnabled": true }),
                );
            shell.dispatch_deep_link_url(
                &encode_jms(&serde_json::json!({
                    "protocol": "sftp",
                    "token": { "id": "tok", "value": "secret" },
                    "asset": { "name": "Gateway" },
                    "endpoint": { "host": "127.0.0.1", "port": 1 }
                })),
                window,
                cx,
            );
            let jms = shell
                .transient_hosts
                .values()
                .find(|host| host.username == "JMS-tok")
                .unwrap();
            assert_eq!(jms.hostname, "127.0.0.1");
            assert_eq!(jms.password.as_deref(), Some("secret"));
            assert!(netcatty_domain::deep_link::host_is_ephemeral(jms));
            assert!(netcatty_domain::deep_link::host_opens_sftp_panel(jms));
            assert!(
                shell.side_panel_state.open || shell.side_panel_state.has_tool(SidePanelTool::Sftp)
            );

            let tabs_before_telnet_disabled = shell.tabs.len();
            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({ "telnetDeepLinkEnabled": false }),
                );
            shell.dispatch_deep_link_url("telnet://127.0.0.1:2323", window, cx);
            assert_eq!(
                shell.tabs.len(),
                tabs_before_telnet_disabled,
                "telnet:// must be ignored when telnetDeepLinkEnabled is false"
            );
            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .settings_mut()
                .extras
                .insert(
                    "systemPrefs".into(),
                    serde_json::json!({ "telnetDeepLinkEnabled": true }),
                );
            shell.dispatch_deep_link_url("telnet://127.0.0.1:2323", window, cx);
            assert_eq!(
                shell.tabs.len(),
                tabs_before_telnet_disabled + 1,
                "telnet:// must launch when telnetDeepLinkEnabled is true"
            );
        });
    });
    let _ = std::fs::remove_dir_all(root);
}
