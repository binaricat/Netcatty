use super::super::ui_test_support::{click, offline_window, scroll_click};
use super::*;
use gpui_kit::test::TestWindowExt;
use serde_json::json;

#[::core::prelude::v1::test]
fn group_proxy_panel_manual_password_roundtrip_identity_profile_command_and_clear() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut data=vault.payload().clone();
            data.custom_groups=vec!["Parent".into(),"Parent/Team".into()];
            data.hosts = vec![netcatty_domain::models::Host {
                id:"child".into(),hostname:"node.invalid".into(), username:"fixture".into(),
                label:"Team node".into(), group: Some("Parent/Team".into()), ..Default::default()
            }];
            data.identities=serde_json::from_value(json!([
                {"id":"identity","username":"operator","label":"Operator","authMethod":"password","password":"test-password","created":1}
            ])).unwrap();
            data.group_configs=serde_json::from_value(json!([
                {"path":"Parent","protocol":"ssh","proxyProfileId":"profile"},
                {"path":"Parent/Team","protocol":"ssh"}
            ])).unwrap();
            data.proxy_profiles=serde_json::from_value(json!([
                {"id":"profile","label":"Relay","createdAt":1,"config":{"type":"http","host":"relay.invalid","port":8091}}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Parent/Team",w,cx);
        });
        w.render_frame(cx);
    });
    const CHILD: &str = "Parent/Team";
    for step in 0..5 {
        if step > 0 {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.open_group_form(CHILD, w, cx));
                w.render_frame(cx);
            });
            assert!(ui.debug_bounds("group-aside-clear-proxy").is_some());
        }
        if step == 4 {
            scroll_click(&mut ui, "group-aside-clear-proxy");
        } else {
            scroll_click(&mut ui, "group-aside-open-proxy");
            match step {
                0 => {
                    assert!(ui.debug_bounds("host-proxy-profile-summary").is_none());
                    click(&mut ui, "host-proxy-type");
                    click(&mut ui, "host-proxy-type-list-option-1");
                    ui.update(|w, cx| {
                        for (key, value) in [
                            (KEY_SUB_PROXY_HOST, "manual.invalid"),
                            (KEY_SUB_PROXY_PORT, "1081"),
                            (KEY_SUB_PROXY_USER, "test"),
                            (KEY_SUB_PROXY_PASS, "  mock-only  "),
                        ] {
                            UiInputRegistry::set_value(key, value, w, cx);
                        }
                        w.render_frame(cx);
                    });
                }
                1 => {
                    ui.update(|w, cx| {
                        assert!(
                            UiInputRegistry::value(
                                w.window_handle().window_id(),
                                KEY_SUB_PROXY_PASS,
                                cx
                            ) == "  mock-only  "
                        )
                    });
                    scroll_click(&mut ui, "host-proxy-credentials");
                    click(&mut ui, "host-proxy-credentials-list-option-1");
                }
                2 => {
                    click(&mut ui, "host-proxy-source");
                    click(&mut ui, "host-proxy-source-list-option-2");
                    assert!(ui.debug_bounds("host-proxy-profile-summary").is_some());
                }
                _ => {
                    click(&mut ui, "host-proxy-source");
                    click(&mut ui, "host-proxy-source-list-option-1");
                    click(&mut ui, "host-proxy-type");
                    click(&mut ui, "host-proxy-type-list-option-2");
                    ui.update(|w, cx| {
                        UiInputRegistry::set_value(KEY_SUB_PROXY_CMD, "mock-command %h %p", w, cx);
                        w.render_frame(cx);
                    });
                }
            }
            click(&mut ui, "host-proxy-save");
        }
        click(&mut ui, "group-aside-save-check");
        ui.update(|_, cx| {
            let vault = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap();
            let g = vault
                .payload()
                .group_configs
                .iter()
                .find(|g| g.path == CHILD)
                .unwrap();
            let proxy = g.proxy_config.as_ref();
            let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(
                vault.find_domain_host("child").unwrap(),
            );
            entry.protocol = HostProtocol::Ssh;
            let Some(TerminalLaunchSpec::Ssh(ssh)) =
                shell.read(cx).terminal_launch_for_host("", &entry, None)
            else {
                panic!("expected child SSH launch")
            };
            let launch = ssh.proxy.expect("group proxy should be inherited");
            let desktop = shell.read(cx).direct_desktop_proxy("", "child").unwrap();
            assert!(desktop.as_ref() == Some(&launch));
            match step {
                0 => {
                    assert_eq!(launch.host, "manual.invalid");
                    assert!(launch.password.as_deref() == Some("  mock-only  "));
                    assert!(proxy.unwrap().password.is_none());
                    assert!(!serde_json::to_string(g).unwrap().contains("mock-only"));
                    let live = vault
                        .connection_groups(CHILD)
                        .unwrap()
                        .into_iter()
                        .find(|g| g.path == CHILD)
                        .unwrap()
                        .proxy_config
                        .unwrap();
                    assert_eq!(live.kind, ProxyType::Socks5);
                    assert_eq!(live.port, 1081);
                    assert!(live.password.as_deref() == Some("  mock-only  "));
                    let portable = vault.portable_payload().unwrap();
                    let config = portable
                        .group_configs
                        .iter()
                        .find(|g| g.path == CHILD)
                        .unwrap();
                    assert!(
                        config.proxy_config.as_ref().unwrap().password.as_deref()
                            == Some("  mock-only  ")
                    );
                }
                1 => {
                    assert_eq!(launch.username.as_deref(), Some("operator"));
                    assert!(launch.password.as_deref() == Some("test-password"));
                    assert_eq!(proxy.unwrap().identity_id.as_deref(), Some("identity"));
                    assert!(proxy.unwrap().username.is_none());
                    assert!(vault
                        .group_for_edit(g)
                        .unwrap()
                        .proxy_config
                        .unwrap()
                        .password
                        .is_none());
                }
                2 => {
                    assert!(proxy.is_none());
                    assert_eq!(g.proxy_profile_id.as_deref(), Some("profile"));
                }
                3 => {
                    assert_eq!(launch.command.as_deref(), Some("mock-command %h %p"));
                    assert_eq!(proxy.unwrap().kind, ProxyType::Command);
                    assert_eq!(
                        proxy.unwrap().command.as_deref(),
                        Some("mock-command %h %p")
                    );
                    assert!(g.proxy_profile_id.is_none());
                }
                _ => {
                    assert!(
                        proxy.is_none() && g.proxy_profile_id.is_none() && g.direct_proxy.is_none()
                    );
                    assert_eq!(launch.host, "relay.invalid");
                    let inherited = netcatty_domain::host_tree::inherited_group_config(
                        CHILD,
                        &vault.payload().group_configs,
                    );
                    assert_eq!(inherited.proxy_profile_id.as_deref(), Some("profile"));
                }
            }
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn group_proxy_starts_blank_then_defaults_on_edit_and_startup_mode_restores_inheritance() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Parent".into(), "Parent/Child".into()];
            data.group_configs = serde_json::from_value(json!([
                {"path":"Parent","protocol":"ssh","startupCommandRunMode":"lineDelay"},
                {"path":"Parent/Child","protocol":"ssh","startupCommandRunMode":"paste"}
            ]))
            .unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Parent/Child", w, cx);
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, KEY_GROUP_START_MODE);
    click(&mut ui, "group-aside.start-mode-list-option-0");
    scroll_click(&mut ui, "group-aside-open-proxy");
    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(owner, KEY_SUB_PROXY_PORT, cx), "");
        assert_eq!(UiInputRegistry::value(owner, KEY_GROUP_START_MODE, cx), "");
        UiInputRegistry::focus(KEY_SUB_PROXY_HOST, w, cx);
    });
    ui.simulate_input("relay.invalid");
    ui.run_until_parked();
    ui.update(|w, cx| {
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_PROXY_PORT, cx),
            "8080"
        );
        UiInputRegistry::focus(KEY_SUB_PROXY_PORT, w, cx);
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    });
    ui.update(|w, cx| UiInputRegistry::focus(KEY_SUB_PROXY_USER, w, cx));
    ui.simulate_input("operator");
    ui.run_until_parked();
    ui.update(|w, cx| {
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_PROXY_PORT, cx),
            ""
        );
        w.render_frame(cx);
    });
    click(&mut ui, "host-proxy-save");
    assert!(ui
        .debug_bounds("host-proxy-issue-proxyProfiles.error.port")
        .is_some());
    ui.update(|w, cx| UiInputRegistry::focus(KEY_SUB_PROXY_PORT, w, cx));
    ui.simulate_input("3128");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-proxy-save");
    click(&mut ui, "group-aside-save-check");
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let group = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Parent/Child")
            .unwrap();
        assert!(group.startup_command_run_mode.is_none());
        let proxy = group.proxy_config.as_ref().unwrap();
        assert_eq!(proxy.port, 3128);
        assert_eq!(proxy.host, "relay.invalid");
        assert_eq!(proxy.username.as_deref(), Some("operator"));
        let effective = netcatty_domain::host_tree::inherited_group_config(
            &group.path,
            &vault.payload().group_configs,
        );
        assert_eq!(
            effective.startup_command_run_mode,
            Some(netcatty_domain::models::MultiLineRunMode::LineDelay)
        );
    });
    app.quit();
}
