use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{BuiltInHostProtocol, EnvVar, HostProtocol as Stored};
    use netcatty_transport::types::{ProxyKind, SshAuthMethod};

    #[::core::prelude::v1::test]
    fn clearing_the_last_host_variable_restores_group_environment() {
        use serde_json::json;

        let profile = tempfile::tempdir().unwrap();
        let root = profile.path();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let mut payload = vault.payload().clone();
        payload.group_configs.push(
            serde_json::from_value(json!({
                "path": "Lab", "environmentVariables": [{"name": "EXAMPLE", "value": " from group "}]
            }))
            .unwrap(),
        );
        for (id, variables) in [
            ("override", json!([{"name": "EXAMPLE", "value": "host"}])),
            ("explicit-empty", json!([])),
            ("explicitly-cleared", json!([])),
        ] {
            payload.hosts.push(
                serde_json::from_value(json!({
                    "id": id, "label": id, "hostname": "127.0.0.1", "username": "fixture",
                    "protocol": "ssh", "port": 2222, "group": "Lab", "environmentVariables": variables
                }))
                .unwrap(),
            );
        }
        payload.custom_groups.push("Lab".to_owned());
        vault.replace_payload(payload).unwrap();

        let (app, shell, mut ui) = window(root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("override", w, cx);
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        click(&mut ui, "env-del-0");
        ui.update(|w, cx| {
            UiInputRegistry::set_value(KEY_SUB_ENV_KEY, " EXAMPLE ", w, cx);
            UiInputRegistry::set_value(KEY_SUB_ENV_VAL, " from editor ", w, cx);
        });
        click(&mut ui, "sub-env-add-btn");
        ui.update(|_, cx| {
            let draft = HostAsideInteractiveState::snapshot(shell.read(cx).input_owner, cx);
            assert_eq!(
                draft.env_vars,
                Some(vec![EnvVar {
                    name: "EXAMPLE".to_owned(),
                    value: " from editor ".to_owned(),
                }])
            );
        });
        click(&mut ui, "env-del-0");
        click(&mut ui, "host-details-sub-panel-back");
        click(&mut ui, "host-aside-save-footer");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_edit_host_aside("explicit-empty", w, cx));
            w.render_frame(cx);
        });
        click(&mut ui, "host-aside-save-footer");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("explicitly-cleared", w, cx);
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
            UiInputRegistry::set_value(KEY_SUB_ENV_KEY, "EXAMPLE", w, cx);
        });
        click(&mut ui, "sub-env-add-btn");
        click(&mut ui, "env-del-0");
        click(&mut ui, "host-details-sub-panel-back");
        click(&mut ui, "host-aside-save-footer");

        let stored = vault.reopen().unwrap();
        let edited = stored.find_domain_host("override").unwrap();
        assert_eq!(edited.port, Some(2222));
        assert!(edited.environment_variables.is_none());
        let effective =
            netcatty_domain::host_tree::resolve_effective_host(edited, &stored.payload().group_configs, None);
        assert_eq!(
            effective.host.environment_variables,
            Some(vec![EnvVar {
                name: "EXAMPLE".to_owned(),
                value: " from group ".to_owned(),
            }])
        );
        assert_eq!(
            stored.find_domain_host("explicit-empty").unwrap().environment_variables,
            Some(Vec::new())
        );
        assert!(
            stored.find_domain_host("explicitly-cleared").unwrap().environment_variables.is_none()
        );
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn host_and_group_environment_editors_keep_rows_and_pending_inputs_until_save() {
        use super::super::ui_test_support::scroll_click;
        use netcatty_domain::models::GroupConfig;

        let profile = tempfile::tempdir().unwrap();
        let root = profile.path();
        let variable = |name: &str, value: &str| EnvVar {
            name: name.to_owned(),
            value: value.to_owned(),
        };
        let original = vec![
            variable("DUP", "first"),
            variable("DUP", "second"),
            variable("THIRD", "third"),
        ];
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let mut payload = vault.payload().clone();
        payload.custom_groups.push("Lab".to_owned());
        payload.group_configs.push(GroupConfig {
            path: "Lab".to_owned(),
            environment_variables: Some(original.clone()),
            ..GroupConfig::default()
        });
        payload.hosts.push(Host {
            id: "fixture".to_owned(),
            label: "Environment fixture".to_owned(),
            hostname: "example.invalid".to_owned(),
            environment_variables: Some(original.clone()),
            ..Host::default()
        });
        vault.replace_payload(payload).unwrap();
        let (app, shell, mut ui) = window(root);
        let field = |ui: &mut VisualTestContext, key| {
            ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), key, cx))
        };
        let edit = |ui: &mut VisualTestContext, key, value| {
            ui.update(|w, cx| UiInputRegistry::focus(key, w, cx));
            ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
            ui.simulate_input(value);
            ui.update(|w, cx| w.render_frame(cx));
        };

        for (group, trigger, clear, save) in [
            (false, "host-aside-open-env", "host-aside-open-env-clear", "host-aside-save-footer"),
            (true, "group-aside-env", "group-aside-env-clear", "group-details-save-btn"),
        ] {
            let open = |ui: &mut VisualTestContext| {
                ui.update(|w, cx| {
                    shell.update(cx, |s, cx| {
                        if group {
                            s.open_group_form("Lab", w, cx);
                        } else {
                            s.open_edit_host_aside("fixture", w, cx);
                        }
                    });
                    w.render_frame(cx);
                });
            };
            let stored = || {
                let reopened = vault.reopen().unwrap();
                if group {
                    reopened.payload().group_configs[0].environment_variables.clone()
                } else {
                    reopened.find_domain_host("fixture").unwrap().environment_variables.clone()
                }
            };

            open(&mut ui);
            scroll_click(&mut ui, trigger);
            assert_eq!(ui.debug_bounds("sub-env-add-btn").unwrap().size.height, px(40.));
            assert_eq!(ui.debug_bounds("env-del-0").unwrap().size, size(px(24.), px(24.)));
            assert_eq!(ui.debug_bounds("host-aside.sub.env_row.0.name").unwrap().size.height, px(40.));
            click(&mut ui, "sub-env-add-btn");
            assert!(ui.debug_bounds("env-del-3").is_none());
            edit(&mut ui, "host-aside.sub.env_row.1.name", " EDITED ");
            edit(&mut ui, "host-aside.sub.env_row.1.value", " second edited ");
            click(&mut ui, "env-del-0");
            assert_eq!(field(&mut ui, "host-aside.sub.env_row.0.name"), " EDITED ");
            assert_eq!(field(&mut ui, "host-aside.sub.env_row.0.value"), " second edited ");
            edit(&mut ui, KEY_SUB_ENV_KEY, " NEW ");
            edit(&mut ui, KEY_SUB_ENV_VAL, " added value ");
            click(&mut ui, "host-details-sub-panel-back");
            assert_eq!(
                ui.update(|w, cx| HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                    .env_vars.unwrap().len()),
                2
            );
            assert_eq!(stored(), Some(original.clone()));

            scroll_click(&mut ui, trigger);
            assert_eq!(field(&mut ui, KEY_SUB_ENV_KEY), " NEW ");
            assert_eq!(field(&mut ui, KEY_SUB_ENV_VAL), " added value ");
            click(&mut ui, "host-env-save");
            assert_eq!(stored(), Some(original.clone()));
            click(&mut ui, save);
            let expected = vec![
                variable(" EDITED ", " second edited "),
                variable("THIRD", "third"),
                variable("NEW", " added value "),
            ];
            assert_eq!(stored(), Some(expected.clone()));

            open(&mut ui);
            scroll_click(&mut ui, trigger);
            edit(&mut ui, "host-aside.sub.env_row.0.value", "discarded");
            edit(&mut ui, KEY_SUB_ENV_KEY, "DISCARDED");
            click(&mut ui, "host-details-sub-panel-close");
            assert_eq!(stored(), Some(expected));
            open(&mut ui);
            scroll_click(&mut ui, clear);
            assert!(ui.debug_bounds("host-details-sub-panel-back").is_none());
            click(&mut ui, save);
            assert_eq!(stored(), None);
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn host_form_control_geometry_matches_electron() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
            w.render_frame(cx);
        });
        let bounds = |ui: &mut VisualTestContext, id: &'static str| {
            ui.debug_bounds(id)
                .unwrap_or_else(|| panic!("Missing {id}"))
        };
        for tags in [
            vec![],
            vec!["homelab".to_string()],
            (1..10).map(|i| format!("homelab-{i}")).collect(),
        ] {
            let wrapped = tags.len() > 1;
            ui.update(|w, cx| {
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |draft| draft.tags = tags);
                w.render_frame(cx);
            });
            for (icon, field) in [
                ("host-group-icon", "host-aside-group-trigger"),
                ("host-tags-icon", "host-aside-tags-combo"),
            ] {
                let icon = bounds(&mut ui, icon);
                let field_bounds = bounds(&mut ui, field);
                assert_eq!(icon.size, size(px(40.), px(40.)));
                assert_eq!(field_bounds.left() - icon.right(), px(8.));
                assert!((icon.center().y - field_bounds.center().y).abs() <= px(1.));
                if field == "host-aside-tags-combo" && wrapped {
                    assert!(field_bounds.size.height > px(40.));
                } else {
                    assert_eq!(field_bounds.size.height, px(40.));
                }
            }
        }
        ui.update(|w, cx| {
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |draft| draft.tags.clear());
            w.render_frame(cx);
        });
        let login = bounds(&mut ui, "host-aside-login-method");
        let toggle = bounds(&mut ui, "host-aside-prefer-interactive");
        assert_eq!(login.size, size(px(128.), px(32.)));
        assert_eq!(toggle.size, size(px(44.), px(24.)));
        assert_eq!(login.right(), toggle.right());
        assert_eq!(toggle.center().y - login.center().y, px(48.));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                // Existing credentials cause a tab click to preview disabled protocols.
                s.aside_password_input.update(cx, |field, cx| field.set_value("fixture", w, cx));
            });
            w.render_frame(cx);
        });
        for (id, protocol) in [
            ("host-aside-protocol-bar-ssh", HostProtocol::Ssh),
            ("host-aside-protocol-bar-rdp", HostProtocol::Rdp),
            ("host-aside-protocol-bar-vnc", HostProtocol::Vnc),
            ("host-aside-protocol-bar-telnet", HostProtocol::Telnet),
        ] {
            let bar = bounds(&mut ui, "host-aside-protocol-bar");
            let tab = bounds(&mut ui, id);
            assert_eq!(bar.size.height, px(40.));
            assert_eq!(tab.center().y, bar.center().y);
            assert_eq!(tab.size.height, px(32.));
            assert!((tab.size.width - (bar.size.width - px(20.)) / 4.).abs() <= px(1.));
            click(&mut ui, id);
            ui.update(|w, cx| {
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(draft.active_protocol_tab.unwrap_or(HostProtocol::Ssh), protocol);
                assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Ssh);
                w.render_frame(cx);
            });
            if protocol != HostProtocol::Ssh {
                assert!(ui.debug_bounds("host-port-input").is_none());
            }
            assert_eq!(
                ui.debug_bounds("host-show-line-timestamps").is_some(),
                protocol == HostProtocol::Ssh,
                "timestamp switch requires an enabled shell protocol"
            );
        }
        for protocol in [HostProtocol::Ssh, HostProtocol::Rdp, HostProtocol::Vnc, HostProtocol::Telnet] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.open_new_host_aside(protocol, w, cx));
                w.render_frame(cx);
            });
            let row = bounds(&mut ui, "host-port-row");
            let port = bounds(&mut ui, "host-port-input");
            assert_eq!(row.size.height, px(40.));
            assert_eq!(port.size.height, px(32.));
            assert_eq!(row.center().y, port.center().y);
            let timestamps = ui.debug_bounds("host-show-line-timestamps");
            if matches!(protocol, HostProtocol::Ssh | HostProtocol::Telnet) {
                assert_eq!(timestamps.unwrap().size, size(px(44.), px(24.)));
            } else {
                assert!(timestamps.is_none());
            }
        }
    }

    #[::core::prelude::v1::test]
    fn protocol_tabs_preserve_saved_defaults_and_independent_ports() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let mut legacy = Host {
                    id: "protocol-roundtrip".into(),
                    label: "Telnet default".into(),
                    hostname: "example.invalid".into(),
                    protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)),
                    port: Some(2323),
                    telnet_port: Some(2323),
                    telnet_enabled: Some(true),
                    connect_protocol_behavior: Some("ask".into()),
                    ..Default::default()
                };
                legacy.extras.insert("protocols".into(), serde_json::json!([
                    {"protocol":"ssh","enabled":true,"port":2207},
                    {"protocol":"telnet","enabled":true,"port":2323,"theme":"original"}
                ]));
                shell.vault_runtime.as_mut().unwrap().upsert_host(legacy.clone()).unwrap();
                shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&legacy), "");
                shell.open_edit_host_aside(&legacy.id, window, cx);
                assert_eq!(shell.aside_port_input.read(cx).value().to_string(), "2207");
                assert_eq!(HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).active_protocol_tab, Some(HostProtocol::Telnet));
            });
            window.render_frame(cx);
        });
        click(&mut ui, "host-aside-protocol-bar-vnc");
        ui.update(|_, cx| {
            let value = shell.read(cx).host_form_value(cx).unwrap();
            assert_eq!(value.port, Some(2323));
            assert_eq!(value.protocol, Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)));
            assert_eq!(value.connect_protocol_behavior.as_deref(), Some("ask"));
            assert!(value.vnc_config.is_none());
        });
        click(&mut ui, "host-protocol-add");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                UiInputRegistry::set_value(KEY_VNC_PORT, ":2", w, cx);
                s.aside_port_input.update(cx, |field, cx| field.set_value("2208", w, cx));
                UiInputRegistry::set_value(KEY_TELNET_PORT, "2324", w, cx);
                s.save_host_form(cx).unwrap();
                s.open_edit_host_aside("protocol-roundtrip", w, cx);
                let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("protocol-roundtrip").unwrap();
                assert_eq!(super::super::host_protocol::options(saved), vec![
                    (HostProtocol::Ssh, 2208), (HostProtocol::Vnc, 5902), (HostProtocol::Telnet, 2324),
                ]);
                assert_eq!(saved.connect_protocol_behavior.as_deref(), Some("ask"));
                assert_eq!(saved.protocol, Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)));
                assert_eq!(saved.extras["protocols"][1]["theme"], "original");
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_VNC_PORT, cx), "5902");
            });
            w.render_frame(cx);
        });
        click(&mut ui, "host-aside-protocol-bar-rdp");
        click(&mut ui, "host-protocol-only");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.save_host_form(cx).unwrap();
                let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("protocol-roundtrip").unwrap();
                let options = super::super::host_protocol::options(saved);
                assert_eq!(options.len(), 1);
                assert_eq!(options[0].0, HostProtocol::Rdp);
                assert!(saved.vnc_config.is_none());
                assert!(saved.connect_protocol_behavior.is_none());
                assert_ne!(saved.rdp_config.as_ref().unwrap().enabled, Some(true));
            });
        });
    }

    #[::core::prelude::v1::test]
    fn inherited_telnet_credentials_follow_group_and_stay_out_of_host_storage() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let vault = shell.vault_runtime.as_mut().unwrap();
                for (path, port) in [("one", 2324), ("two", 2325)] {
                    vault.create_group(path).unwrap();
                    let group = netcatty_domain::models::GroupConfig {
                        path: path.into(), telnet_port: Some(port), telnet_username: Some(path.into()),
                        telnet_password: Some(format!("fixture-{path}")), ..Default::default()
                    };
                    vault.save_group_with_identities(path, path, Some(group), vec![]).unwrap();
                }
                shell.open_new_host_aside(HostProtocol::Ssh, window, cx);
                shell.handle_vault_action(VaultAction::SelectAsideGroup("one".into()), window, cx);
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_PORT, cx), "");
                assert_eq!(UiInputRegistry::input(window.window_handle().window_id(), KEY_TELNET_PORT, cx)
                    .unwrap().read(cx).presentation().placeholder().as_ref(), "2324");
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_USER, cx), "one");
                assert!(!shell.has_explicit_telnet_password(cx));
                shell.handle_vault_action(VaultAction::SelectAsideGroup("two".into()), window, cx);
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_PASSWORD, cx), "fixture-two");
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_PORT, cx), "");
                assert_eq!(UiInputRegistry::input(window.window_handle().window_id(), KEY_TELNET_PORT, cx)
                    .unwrap().read(cx).presentation().placeholder().as_ref(), "2325");
                shell.handle_vault_action(VaultAction::SelectAsideProtocol(HostProtocol::Telnet), window, cx);
                assert_eq!(shell.aside_protocol, HostProtocol::Telnet);
                shell.aside_hostname_input.update(cx, |field, cx| field.set_value("group.invalid", window, cx));
                let host = shell.host_form_value(cx).unwrap();
                assert!(host.telnet_username.is_none() && host.telnet_password.is_none());
                UiInputRegistry::set_value(KEY_TELNET_USER, "manual", window, cx);
                shell.handle_vault_action(VaultAction::SelectAsideGroup("one".into()), window, cx);
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_USER, cx), "manual");
                assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), KEY_TELNET_PASSWORD, cx), "fixture-one");
            });
        });
    }

    #[::core::prelude::v1::test]
    fn host_form_secure_roundtrip_reopen_and_launch() {
        let root =
            std::env::temp_dir().join(format!("netcatty-host-form-{}", uuid::Uuid::new_v4()));
        let (test, shell, mut ui) = window(&root);
        let id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let v = s.vault_runtime.as_mut().unwrap();
                for id in ["bastion-a", "bastion-b"] {
                    let host = Host {
                        id: id.into(),
                        hostname: "127.0.0.1".into(),
                        label: "same label".into(),
                        username: "jump".into(),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
                        ..Default::default()
                    };
                    v.upsert_host(host.clone()).unwrap();
                }
                let saved = s.vault_runtime.as_ref().unwrap().payload().hosts.clone();
                for h in saved {
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&h),
                        "",
                    );
                }
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.aside_hostname_input
                    .update(cx, |i, cx| i.set_value("example.invalid", w, cx));
                s.aside_label_input
                    .update(cx, |i, cx| i.set_value("Test profile", w, cx));
                s.aside_username_input
                    .update(cx, |i, cx| i.set_value("alice", w, cx));
                s.aside_password_input
                    .update(cx, |i, cx| i.set_value("isolated-test-ssh-password", w, cx));
                for (key, value) in [
                    (KEY_HOST_NOTES, "notes"),
                    (KEY_HOST_STARTUP_CMD, "pwd"),
                    (KEY_HOST_ET_PORT, "2300"),
                    (KEY_SUB_PROXY_HOST, "127.0.0.1"),
                    (KEY_SUB_PROXY_PORT, "1180"),
                    (KEY_SUB_PROXY_USER, "proxy-user"),
                    (KEY_SUB_PROXY_PASS, "isolated-test-proxy-password"),
                    (KEY_HOST_CONNECT_TIMEOUT, "11"),
                ] {
                    UiInputRegistry::set_value(key, value, w, cx);
                }
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.login_method = "Password";
                    d.proxy_kind = "SOCKS5";
                    d.tags = vec!["lab".into()];
                    d.jump_hops = vec!["bastion-b".into()];
                    d.et_enabled = Some(true);
                    d.env_vars = Some(vec![EnvVar {
                        name: "NETCATTY_TEST".into(),
                        value: "one".into(),
                    }]);
                });
                s.save_host_form(cx).unwrap();
                let v = s.vault_runtime.as_ref().unwrap();
                let host = v
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.label == "Test profile")
                    .unwrap()
                    .clone();
                assert!(uuid::Uuid::parse_str(&host.id).is_ok());
                assert!(host.password.is_none());
                assert!(host.proxy_config.as_ref().unwrap().password.is_none());
                assert_eq!(
                    v.host_proxy_password(&host.id, host.proxy_config.as_ref().unwrap())
                        .unwrap()
                        .as_deref(),
                    Some("isolated-test-proxy-password")
                );
                let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
                let TerminalLaunchSpec::Ssh(config) = s
                    .terminal_launch_for_host("", &entry, s.quick_session_password("", &host.id))
                    .unwrap()
                else {
                    panic!()
                };
                assert_eq!(config.auth_method, SshAuthMethod::Password);
                assert_eq!(
                    config.password.as_deref(),
                    Some("isolated-test-ssh-password")
                );
                assert_eq!(config.jump_chain.len(), 1);
                let proxy = config.proxy.unwrap();
                assert_eq!(proxy.kind, ProxyKind::Socks5);
                assert_eq!(
                    proxy.password.as_deref(),
                    Some("isolated-test-proxy-password")
                );
                assert_eq!(config.env, vec![("NETCATTY_TEST".into(), "one".into())]);
                assert_eq!(config.startup_command.as_deref(), Some("pwd"));
                assert_eq!(config.connect_timeout_secs, 11);
                assert_eq!(host.et_port, Some(2300));
                let disk = v.reopen().unwrap();
                assert_eq!(disk.find_domain_host(&host.id).unwrap(), &host);
                let portable = v.portable_payload().unwrap();
                let ph = portable.hosts.iter().find(|h| h.id == host.id).unwrap();
                assert_eq!(ph.password.as_deref(), Some("isolated-test-ssh-password"));
                assert_eq!(
                    ph.proxy_config.as_ref().unwrap().password.as_deref(),
                    Some("isolated-test-proxy-password")
                );
                let mut peer = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(
                    root.join("peer"),
                    true,
                )
                .unwrap();
                peer.replace_payload(portable).unwrap();
                let imported = peer.find_domain_host(&host.id).unwrap();
                assert!(imported.password.is_none());
                assert!(imported.proxy_config.as_ref().unwrap().password.is_none());
                assert_eq!(
                    peer.host_proxy_password(&host.id, imported.proxy_config.as_ref().unwrap())
                        .unwrap()
                        .as_deref(),
                    Some("isolated-test-proxy-password")
                );
                s.open_edit_host_aside(&host.id, w, cx);
                assert_eq!(
                    s.aside_password_input.read(cx).value().as_ref(),
                    "isolated-test-ssh-password"
                );
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_HOST_NOTES, cx), "notes");
                assert_eq!(
                    HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).jump_hops,
                    vec!["bastion-b"]
                );
                s.aside_port_input
                    .update(cx, |i, cx| i.set_value("bad", w, cx));
                assert!(s.save_host_form(cx).is_err());
                assert!(s.aside_editing_host_id.is_some());
                assert_eq!(
                    s.vault_runtime
                        .as_ref()
                        .unwrap()
                        .find_domain_host(&host.id)
                        .unwrap(),
                    &host
                );
                s.aside_port_input
                    .update(cx, |i, cx| i.set_value("2200", w, cx));
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| d.save_password = false);
                s.save_host_form(cx).unwrap();
                assert!(s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .load_secret(&format!("host:password:{}", host.id))
                    .unwrap()
                    .is_none());
                assert_eq!(
                    s.vault_runtime
                        .as_ref()
                        .unwrap()
                        .find_domain_host(&host.id)
                        .unwrap()
                        .created_at,
                    host.created_at
                );
                host.id
            })
        });
        test.quit();
        let (second, shell, mut ui) = window(&root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.aside_hostname_input
                    .update(cx, |i, cx| i.set_value("another.invalid", w, cx));
                s.save_host_form(cx).unwrap();
                let v = s.vault_runtime.as_ref().unwrap();
                assert!(v.find_domain_host(&id).is_some());
                assert_eq!(v.payload().hosts.len(), 4);
            })
        });
        second.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod device_tests {
    use super::super::ui_test_support::window;
    use super::*;
    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn global_local_shell_preferences_launch_the_program_and_display_its_original_icon(){
        use gpui_kit::test::TestWindowExt;
        use std::time::{Instant,Duration};
        let dir=tempfile::tempdir().unwrap();
        let working=dir.path().join("directory with spaces");
        std::fs::create_dir(&working).unwrap();
        let (test,shell,mut ui)=window(dir.path());
        let mut settings=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        settings.update_settings(|s|{
            s.terminal_settings.local_shell="/bin/bash".into();
            s.terminal_settings.local_shell_args=vec!["-c".into(),r#"pwd > shell-cwd; printf '%s' "$BASH_VERSION" > shell-version"#.into()];
            s.terminal_settings.local_start_dir=working.to_string_lossy().into_owned();
        }).unwrap();
        ui.update(|w,cx|shell.update(cx,|s,cx|s.on_new_local_shell_action(&NewLocalShellAction,w,cx)));
        let deadline=Instant::now()+Duration::from_secs(12);
        loop {
            ui.run_until_parked();ui.update(|w,cx|w.render_frame(cx));
            if working.join("shell-version").metadata().is_ok_and(|m|m.len()>0) && ui.debug_bounds("shell-icon-shells/bash.svg").is_some(){break;}
            assert!(Instant::now()<deadline,"Bash did not produce its actual version and tab icon");
            std::thread::sleep(Duration::from_millis(12));
        }
        let reported=std::fs::read_to_string(working.join("shell-cwd")).unwrap();
        assert_eq!(std::fs::canonicalize(reported.trim()).unwrap(),working.canonicalize().unwrap());
        assert_eq!(ui.debug_bounds("shell-icon-shells/bash.svg").unwrap().size,gpui_kit::size(px(16.),px(16.)));
        ui.update(|_, cx| {
            let shell = shell.read(cx);
            let tab = shell.tabs.iter().find(|tab| tab.id == shell.active_tab_id).unwrap();
            assert!(tab.title.to_ascii_lowercase().starts_with("bash"));
        });
        test.quit();
    }

    #[cfg(unix)]
    #[::core::prelude::v1::test]
    fn quick_switcher_launches_the_selected_shell_and_restores_its_original_args(){
        use gpui_kit::test::TestWindowExt;
        use super::super::ui_test_support::click;
        let dir=tempfile::tempdir().unwrap();
        let mut prefs=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        prefs.update_settings(|s|{
            s.terminal_settings.local_shell="bash".into();
            s.terminal_settings.local_start_dir=dir.path().to_string_lossy().into_owned();
            s.terminal_settings.local_shell_args=vec!["-c".into(),r#"printf '%s\n' "$BASH_VERSION" >> real-launches"#.into()];
        }).unwrap();
        let (app,shell,mut ui)=window(dir.path());
        ui.update(|w,cx|shell.update(cx,|s,cx|s.handle_overlay_action(OverlayAction::OpenQuickSwitcher,w,cx)));
        ui.run_until_parked();
        ui.update(|w,cx|{shell.read(cx).quick_switcher_input.clone().update(cx,|i,cx|i.set_value("bash",w,cx));w.render_frame(cx);});
        assert!(ui.debug_bounds("qs-shell-bash").is_some());
        click(&mut ui,"qs-shell-bash");
        assert!(ui.update(|_,cx|!shell.read(cx).quick_switcher_open));
        let file=dir.path().join("real-launches");
        let wait=|count,ui:&mut VisualTestContext|{
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(15);
            loop{
                ui.run_until_parked();ui.update(|w,cx|w.render_frame(cx));
                if std::fs::read_to_string(&file).is_ok_and(|v|v.lines().filter(|line|!line.is_empty()).count()>=count){break;}
                assert!(std::time::Instant::now()<deadline,"waiting for saved Bash launch {count}");
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        };
        wait(1,&mut ui);
        let saved=prefs.load_session_restore().unwrap();
        let id=saved.active_tab_id.unwrap();
        let saved=saved.tabs.iter().find(|r|r.tab_id==id).unwrap();
        assert_eq!(saved.local.local_shell.as_deref(),Some("/bin/bash"));
        assert_eq!(saved.local.local_shell_args.as_ref().unwrap()[0],"-c");
        app.quit();
        prefs.update_settings(|s|{s.terminal_settings.local_shell="/bin/sh".into();s.terminal_settings.local_shell_args.clear();}).unwrap();
        let (other,restored,mut ui)=window(dir.path());
        ui.run_until_parked();
        wait(2,&mut ui);
        ui.update(|w,cx|{
            w.render_frame(cx);
            let shell=restored.read(cx);
            let sid=shell.workspace_controller.focused_session_id(&id,cx).unwrap();
            assert!(!shell.workspace_controller.sessions.get_session(&sid).unwrap().read(cx).restore_disconnected);
        });
        assert!(ui.debug_bounds("shell-icon-shells/bash.svg").is_some());
        other.quit();
    }

    #[::core::prelude::v1::test]
    fn local_and_serial_profiles_launch_with_saved_parameters() {
        let root = std::env::temp_dir().join(format!("netcatty-devices-{}", uuid::Uuid::new_v4()));
        let (test, shell, mut ui) = window(&root);
        let work = root.join("space in directory");
        std::fs::create_dir_all(&work).unwrap();
        let session = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_local_shell_aside(w, cx);
                for (input, value) in [
                    (&s.local_label_input, "Local test"),
                    (&s.local_shell_input, "/bin/sh"),
                    (&s.local_start_dir_input, work.to_str().unwrap()),
                ] {
                    input.update(cx, |i, cx| i.set_value(value, w, cx));
                }
                s.local_startup_cmd_input.update(cx, |input, cx| {
                    input.set_value("printf 'startup-workdir-%s\\n' \"${PWD##*/}\"", w, cx);
                });
                s.save_device_form(false, true, cx).unwrap();
                let sid = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                let entity = s.workspace_controller.sessions.get_session(&sid).unwrap();
                let saved = s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.label == "Local test")
                    .unwrap()
                    .clone();
                assert_ne!(s.active_tab_id, "tab-local");
                assert_eq!(saved.local_shell.as_deref(), Some("/bin/sh"));
                s.open_edit_host_aside(&saved.id, w, cx);
                assert_eq!(
                    s.local_start_dir_input.read(cx).value().as_ref(),
                    work.to_str().unwrap()
                );
                s.open_new_serial_form(w, cx);
                UiInputRegistry::set_value(KEY_SERIAL_DEVICE, "/dev/tty-fixture", w, cx);
                UiInputRegistry::ensure(KEY_SERIAL_LABEL, "Serial test", "", w, cx);
                s.aside_serial_baud = 38400;
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.serial_aside_options.data_bits = 7;
                    d.serial_aside_options.parity = "Even";
                    d.serial_aside_options.stop_bits = "2";
                    d.serial_aside_options.flow_control = "RTS/CTS";
                    d.serial_aside_options.local_echo = true;
                });
                s.save_device_form(true, false, cx).unwrap();
                let serial = s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.label == "Serial test")
                    .unwrap()
                    .clone();
                s.open_edit_host_aside(&serial.id, w, cx);
                assert_eq!(s.aside_serial_baud, 38400);
                assert_eq!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).serial_aside_options.data_bits, 7);
                let entry = crate::runtime::vault_runtime::domain_host_to_ui(&serial);
                let TerminalLaunchSpec::Serial(cfg) =
                    s.terminal_launch_for_host("", &entry, None).unwrap()
                else {
                    panic!()
                };
                assert_eq!(cfg.port_name, "/dev/tty-fixture");
                assert_eq!(cfg.data_bits, 7);
                assert_eq!(cfg.baud_rate, 38400);
                assert_eq!(
                    cfg.flow_control,
                    netcatty_transport::types::SerialFlowControl::Hardware
                );
                assert!(cfg.local_echo);
                entity
            })
        });
        let start = std::time::Instant::now();
        loop {
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(40));
            ui.run_until_parked();
            if ui
                .update(|_, cx| session.read(cx).screen_snapshot_text(300))
                .contains("startup-workdir-space in directory")
            {
                break;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "local screen {:?}",
                ui.update(|_, cx| session.read(cx).screen_snapshot_text(300))
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod live_tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use gpui_kit::test::TestWindowExt;
    #[::core::prelude::v1::test]
    #[ignore = "requires two isolated SSH servers and their fixture passwords"]
    fn saved_host_connection_test_and_then_normal_terminal_via_jump() {
        let root =
            std::env::temp_dir().join(format!("netcatty-connection-form-{}", uuid::Uuid::new_v4()));
        let (test, shell, mut ui) = window(&root);
        use crate::shell::ui_test_support::connection_action;
        let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        let show = connection_action(&mut ui, "terminal.connection.showLogs");
        let hide = connection_action(&mut ui, "terminal.connection.hideLogs");
        let close = connection_action(&mut ui, "common.close");
        let jump_password = std::env::var("NETCATTY_ET_TEST_PASSWORD").unwrap();
        let target_password = std::env::var("NETCATTY_ET_TARGET_PASSWORD").unwrap();
        let remote = std::env::var("NETCATTY_ET_TARGET_HOST").unwrap();
        let jump_port = std::env::var("NETCATTY_HOST_FORM_JUMP_PORT").unwrap_or_else(|_| "24272".into());
        let user = std::env::var("NETCATTY_HOST_FORM_USERNAME").unwrap_or_else(|_| "roamingfixture".into());
        let id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut jump_id = None;
                for (label, address, port, password) in [
                    ("Bastion", "127.0.0.1", jump_port.as_str(), jump_password.as_str()),
                    (
                        "Through bastion",
                        remote.as_str(),
                        "22",
                        target_password.as_str(),
                    ),
                ] {
                    s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                    for (input, value) in [
                        (&s.aside_label_input, label),
                        (&s.aside_hostname_input, address),
                        (&s.aside_port_input, port),
                        (&s.aside_username_input, user.as_str()),
                        (&s.aside_password_input, password),
                    ] {
                        input.update(cx, |i, cx| i.set_value(value, w, cx));
                    }
                    if jump_id.is_none() {
                        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| d.proxy_kind = "ProxyCommand");
                        UiInputRegistry::set_value(KEY_SUB_PROXY_CMD, "nc %h %p", w, cx);
                    }
                    HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                        d.login_method = "Password";
                        d.ssh_algorithms.value = Some(netcatty_domain::models::HostAlgorithmOverrides {
                            cipher: Some(vec![if jump_id.is_some() { "aes128-ctr" } else { "aes256-ctr" }.into()]),
                            compress: Some(vec!["none".into()]),
                            ..Default::default()
                        });
                        if let Some(id) = jump_id.clone() {
                            d.jump_hops = vec![id];
                        }
                    });
                    s.save_host_form(cx).unwrap();
                    jump_id = s
                        .vault_runtime
                        .as_ref()
                        .unwrap()
                        .payload()
                        .hosts
                        .iter()
                        .find(|h| h.label == label)
                        .map(|h| h.id.clone());
                }
                let id = jump_id.unwrap();
                s.open_edit_host_aside(&id, w, cx);
                s.run_host_aside_connection_test(cx);
                let cancelled = s.host_probe_cancel.clone().unwrap();
                s.cancel_host_probe();
                assert!(cancelled.is_cancelled());
                assert!(s.host_probe_auth.visible_modal().is_none());
                cx.notify();
                id
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "host-aside-test-btn");
        let start = std::time::Instant::now();
        let mut accepted = 0;
        loop {
            ui.run_until_parked();
            let report = ui.update(|w, cx| {
                w.render_frame(cx);
                shell.read(cx).host_probe.as_ref().and_then(|probe| probe.report.clone())
            });
            if ui.debug_bounds(add).is_some() {
                click(&mut ui, add);
                accepted += 1;
            }
            if let Some(report) = report {
                assert!(report.ok, "{:?}", report.error);
                assert!(report.auth_ok);
                // The editor stops at authentication, including via a jump host.
                assert!(report.ssh_banner.as_deref().is_some_and(|s| s.starts_with("SSH-")));
                assert!(report.handshake_ms.is_some());
                assert_eq!(report.remote_uname, None);
                assert_eq!(report.distro, None);
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(accepted, 2);
        click(&mut ui, show);
        assert!(ui.debug_bounds("connection-log-row-0").is_some());
        ui.update(|_, cx| {
            let probe = shell.read(cx).host_probe.as_ref().unwrap();
            assert!(probe.logs.iter().any(|l| l.contains("1/2")), "{:?}", probe.logs);
            assert!(probe.logs.iter().any(|l| l.contains("2/2")), "{:?}", probe.logs);
        });
        click(&mut ui, hide);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        click(&mut ui, close);
        let session = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_vault_aside(None);
                s.handle_vault_action(VaultAction::ActivateHost(id), w, cx);
                let sid = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                s.workspace_controller.sessions.get_session(&sid).unwrap()
            })
        });
        let start = std::time::Instant::now();
        let mut sent = false;
        loop {
            ui.run_until_parked();
            if ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    if !sent && s.status == netcatty_terminal::backend::SessionStatus::Connected {
                        s.send_input(
                            bytes::Bytes::from_static(
                                b"printf 'verified-form-%s\\n' $((300+725))\r",
                            ),
                            cx,
                        );
                        sent = true;
                    }
                    s.screen_snapshot_text(300).contains("verified-form-1025")
                })
            }) {
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(30));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // Reopening a vault host through the agent must use the exact live
        // transport even after trust prompts and shell output changed its state.
        ui.update(|w, cx| {
            let host_id = session.read(cx).host_id.clone().unwrap();
            let sid = session.read(cx).session_id.clone();
            shell.update(cx, |s, cx| {
                let opened = s.handle_ai_host_open(&serde_json::json!({"hostId": host_id}), cx);
                assert_eq!(opened["reused"], true, "{opened}");
                assert_eq!(opened["connected"], true);
                assert_eq!(opened["sessionId"], sid);

                // Opening the browser from the vault should focus this live
                // jump session without creating another terminal or handshake.
                let count = s.tabs.len();
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.open_vault_browser(&host_id, w, cx);
                assert_eq!(s.tabs.len(), count);
                assert_eq!(
                    s.workspace_controller.focused_session_id(&s.active_tab_id, cx),
                    Some(sid)
                );
                assert!(s.side_panel_state.has_tool(SidePanelTool::HostBrowser));
            });
        });
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
    #[::core::prelude::v1::test]
    fn duplicate_host_opens_an_unsaved_copy_with_independent_credentials() {
        use super::super::ui_test_support::{click, offline_window};
        use gpui_kit::test::TestWindowExt;
        let root =
            std::env::temp_dir().join(format!("netcatty-host-duplicate-{}", uuid::Uuid::new_v4()));
        let (app, shell, mut ui) = offline_window(&root);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut h = Host {
                    id: "origin".into(),
                    label: "Office".into(),
                    hostname: "host.invalid".into(),
                    pinned: Some(true),
                    last_connected_at: Some(10),
                    telnet_username: Some("desk".into()),
                    telnet_password: Some("copy-fixture-telnet".into()),
                    ..Default::default()
                };
                h.extras
                    .insert("preservedImportedOption".into(), "present".into());
                let v = s.vault_runtime.as_mut().unwrap();
                v.save_host_form_with_password(h.clone(), Some("copy-fixture-ssh".into()))
                    .unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&h), "");
                s.handle_vault_action(VaultAction::OpenHostContextMenu("origin".into()), w, cx);
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "host-ctx-dup");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let copy = s.host_form_value(cx).unwrap();
                assert_ne!(copy.id, "origin");
                assert!(uuid::Uuid::parse_str(&copy.id).is_ok());
                assert!(copy.pinned.is_none());
                assert!(copy.last_connected_at.is_none());
                let v = s.vault_runtime.as_ref().unwrap();
                assert!(v.find_domain_host(&copy.id).is_none());
                s.handle_vault_action(VaultAction::CloseAside, w, cx);
                assert!(s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .payload()
                    .hosts
                    .iter()
                    .all(|h| h.id != copy.id));
                s.duplicate_host_by_id("origin", w, cx);
                let next = s.host_form_value(cx).unwrap();
                assert_ne!(copy.id, next.id);
                s.aside_label_input
                    .update(cx, |i, cx| i.set_value("Another office", w, cx));
                s.save_host_form(cx).unwrap();
                let mut v = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                v.delete_host("origin").unwrap();
                let owned = v.portable_payload().unwrap();
                let new = owned.hosts.iter().find(|h| h.id == next.id).unwrap();
                assert_eq!(new.label, "Another office");
                assert_eq!(new.password.as_deref(), Some("copy-fixture-ssh"));
                assert_eq!(new.telnet_password.as_deref(), Some("copy-fixture-telnet"));
                assert_eq!(new.extras["preservedImportedOption"], "present");
            })
        });
        app.quit();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[::core::prelude::v1::test]
    fn local_shell_aside_save_edit_duplicate_concurrent_and_connect() {
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(VAULT_TAB_ID.into());
                // 1. Create new local shell with startupCommand & defaultGroup
                s.vault_selected_group_path = Some("Dev".into());
                s.open_new_local_shell_aside(w, cx);
                assert_eq!(s.aside_group, "Dev");
                assert_eq!(s.host_editor_views(&[], 380., cx).1.editing_label, None);
                s.local_label_input
                    .update(cx, |i, cx| i.set_value("Dev Shell", w, cx));
                s.local_shell_input
                    .update(cx, |i, cx| i.set_value("/bin/sh", w, cx));
                s.local_start_dir_input
                    .update(cx, |i, cx| i.set_value("/tmp", w, cx));
                s.local_startup_cmd_input
                    .update(cx, |i, cx| i.set_value("echo hi", w, cx));
                s.save_device_form(false, false, cx).unwrap();

                let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let created = vault
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.label == "Dev Shell")
                    .unwrap()
                    .clone();
                assert_eq!(created.group.as_deref(), Some("Dev"));
                assert_eq!(created.os, std::env::consts::OS);
                assert_eq!(created.local_start_dir.as_deref(), Some("/tmp"));
                assert_eq!(created.startup_command.as_deref(), Some("echo hi"));

                // 2. Concurrent write lands in another VaultRuntime handle (adds another host
                //    + sets showLineTimestamps/lastConnectedAt on our host) before we edit & save.
                let mut other = vault.reopen().unwrap();
                let mut updated = created.clone();
                updated.last_connected_at = Some(42);
                updated.show_line_timestamps = Some(true);
                other.upsert_host(updated).unwrap();
                other
                    .upsert_host(Host {
                        id: "local-concurrent".into(),
                        label: "Concurrent Shell".into(),
                        hostname: "localhost".into(),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
                        ..Default::default()
                    })
                    .unwrap();

                // 3. Edit existing local shell, clear startupCommand with whitespace, and Save & Connect
                s.open_device_form(&created, w, cx);
                let panel = s.host_editor_views(&[], 380., cx).1;
                assert_eq!(panel.editing_label.as_deref(), Some("Dev Shell"));
                assert_eq!(panel.selected_group, "Dev");
                assert_eq!(panel.shell_input.read(cx).value().as_str(), "/bin/sh");
                assert_eq!(panel.start_dir_input.read(cx).value().as_str(), "/tmp");
                assert_eq!(panel.startup_cmd_input.read(cx).value().as_str(), "echo hi");
                s.local_startup_cmd_input
                    .update(cx, |i, cx| i.set_value("   ", w, cx));
                s.save_device_form(false, true, cx).unwrap();

                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                assert!(reopened
                    .payload()
                    .hosts
                    .iter()
                    .any(|h| h.id == "local-concurrent"));
                let edited = reopened
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.id == created.id)
                    .unwrap()
                    .clone();
                assert_eq!(edited.startup_command, None);
                assert_eq!(edited.last_connected_at, Some(42));
                assert_eq!(edited.show_line_timestamps, Some(true));
                assert!(s
                    .tabs
                    .iter()
                    .any(|t| t.host_id.as_deref() == Some(created.id.as_str())));

                // 4. Duplicate local shell opens with fresh UUID not yet in vault and saves as new entry
                s.duplicate_host_by_id(&created.id, w, cx);
                let initial_label = s.local_label_input.read(cx).value().to_string();
                assert!(initial_label.starts_with("Dev Shell ("));
                let panel = s.host_editor_views(&[], 380., cx).1;
                assert_eq!(panel.editing_label.as_ref(), Some(&initial_label));
                s.local_label_input
                    .update(cx, |i, cx| i.set_value("Dev Shell Copy", w, cx));
                s.save_device_form(false, false, cx).unwrap();
                let after_dup = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let copies: Vec<_> = after_dup
                    .payload()
                    .hosts
                    .iter()
                    .filter(|h| h.label == "Dev Shell Copy")
                    .collect();
                assert_eq!(copies.len(), 1);
                assert_ne!(copies[0].id, created.id);

                s.open_device_form(copies[0], w, cx);
                for (input, value) in [
                    (&s.local_label_input, "\u{feff} "),
                    (&s.local_shell_input, "\u{feff}/custom/program "),
                    (&s.local_start_dir_input, " ~/dev\u{feff}"),
                ] {
                    input.update(cx, |i, cx| i.set_value(value, w, cx));
                }
                s.local_startup_cmd_input.update(cx, |i, cx| i.set_value("  echo hi  ", w, cx));
                s.save_device_form(false, false, cx).unwrap();
                let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let custom = vault.find_domain_host(&copies[0].id).unwrap();
                assert_eq!(custom.label, "Local Shell");
                assert_eq!(custom.local_shell.as_deref(), Some("/custom/program"));
                assert_eq!(custom.local_shell_name, None);
                assert_eq!(custom.local_start_dir.as_deref(), Some("~/dev"));
                assert_eq!(custom.startup_command.as_deref(), Some("  echo hi  "));
            });
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn serial_form_distinguishes_blank_and_removed_credentials_when_saved_and_copied() {
        use super::super::ui_test_support::scroll_click;
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Protocol};

        let profile = tempfile::tempdir().unwrap();
        #[cfg(target_os = "linux")]
        let pty = portable_pty::native_pty_system().openpty(portable_pty::PtySize {
            rows: 24, cols: 80, pixel_width: 0, pixel_height: 0,
        }).unwrap();
        #[cfg(target_os = "linux")]
        let port = pty.master.tty_name().unwrap();
        #[cfg(target_os = "linux")]
        let path = port.to_str().unwrap();
        #[cfg(not(target_os = "linux"))]
        let path = "/dev/ttyUSB0";
        let original = Host {
            id: "serial-credential".into(),
            label: "Serial credential".into(),
            hostname: path.into(),
            protocol: Some(Protocol::BuiltIn(BuiltInHostProtocol::Serial)),
            username: "operator".into(),
            password: Some(" original password ".into()),
            serial_config: Some(serde_json::from_value(serde_json::json!({"path": path, "baudRate": 115200})).unwrap()),
            ..Host::default()
        };
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        vault.upsert_host(original.clone()).unwrap();
        let (app, shell, mut ui) = window(profile.path());
        let open = |ui: &mut VisualTestContext, id: &str| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.open_edit_host_aside(id, w, cx));
                w.render_frame(cx);
            });
        };
        let field = |ui: &mut VisualTestContext, key| {
            ui.read(|cx| UiInputRegistry::value(shell.read(cx).input_owner, key, cx))
        };
        let verify = |ui: &mut VisualTestContext, id: &str, expected: Option<&str>| {
            ui.read(|cx| {
                let s = shell.read(cx);
                let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let raw = vault.find_domain_host(id).unwrap();
                assert!(raw.password.is_none());
                assert_eq!(raw.extras.contains_key("gpuiHostPassword"), expected.is_some());
                assert_eq!(vault.host_serial_password(raw).unwrap().as_deref(), expected);
                assert_eq!(raw.username, "updated operator");
                let entry = crate::runtime::vault_runtime::domain_host_to_ui(raw);
                let Some(TerminalLaunchSpec::Serial(config)) = s.terminal_destination_launch("", &entry, Some(raw)) else {
                    panic!("saved serial host must produce a serial launch");
                };
                assert_eq!(config.auto_login_username.as_deref(), Some("updated operator"));
                assert_eq!(config.auto_login_password.as_deref(), expected);
            });
        };
        #[cfg(target_os = "linux")]
        let mut writer = pty.master.take_writer().unwrap();
        #[cfg(target_os = "linux")]
        let (received, reader) = {
            use std::io::Read;
            let (tx, rx) = std::sync::mpsc::channel();
            let mut reader = pty.master.try_clone_reader().unwrap();
            let task = std::thread::spawn(move || {
                let mut chunk = [0; 128];
                while let Ok(n) = reader.read(&mut chunk) {
                    if n == 0 || tx.send(chunk[..n].to_vec()).is_err() { break; }
                }
            });
            (rx, task)
        };
        #[cfg(target_os = "linux")]
        let mut wire = |ui: &mut VisualTestContext, id: &str, password: Option<&[u8]>| {
            use netcatty_terminal::SessionStatus;
            use std::io::Write;
            use std::time::{Duration, Instant};

            let (tab, session) = ui.update(|w, cx| shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::ActivateHost(id.to_owned()), w, cx);
                let tab = s.active_tab_id.clone();
                let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
                (tab, s.workspace_controller.sessions.get_session(&sid).unwrap())
            }));
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                ui.run_until_parked();
                if ui.read(|cx| session.read(cx).status == SessionStatus::Connected) { break; }
                assert!(Instant::now() < deadline, "serial session did not open: {:?}",
                    ui.read(|cx| session.read(cx).last_error.clone()));
                std::thread::sleep(Duration::from_millis(5));
            }
            let expect = |expected: &[u8]| {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut bytes = Vec::new();
                while bytes.len() < expected.len() {
                    bytes.extend(received.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap());
                }
                assert_eq!(bytes, expected);
            };
            writer.write_all(b"\r\nUsername: ").unwrap();
            expect(b"updated operator\r");
            writer.write_all(b"\r\nPassword: ").unwrap();
            if let Some(expected) = password {
                expect(expected);
            } else {
                assert_eq!(received.recv_timeout(Duration::from_millis(400)), Err(std::sync::mpsc::RecvTimeoutError::Timeout));
            }
            ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&tab, cx)));
            ui.run_until_parked();
        };

        open(&mut ui, &original.id);
        assert_eq!(field(&mut ui, serial_credentials::PASSWORD), " original password ");
        scroll_click(&mut ui, "serial-password-toggle");
        assert!(!ui.read(|cx| UiInputRegistry::input(shell.read(cx).input_owner, serial_credentials::PASSWORD, cx)
            .unwrap().read(cx).context_menu_capabilities().is_masked()));
        ui.update(|w, cx| UiInputRegistry::focus(serial_credentials::USERNAME, w, cx));
        let select_all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
        ui.simulate_keystrokes(select_all);
        ui.simulate_input("  updated operator  ");
        click(&mut ui, "serial-aside-save-btn");
        verify(&mut ui, &original.id, Some(" original password "));
        #[cfg(target_os = "linux")]
        wire(&mut ui, &original.id, Some(b" original password \r"));

        open(&mut ui, &original.id);
        ui.update(|w, cx| UiInputRegistry::focus(serial_credentials::PASSWORD, w, cx));
        ui.simulate_keystrokes(select_all);
        ui.simulate_keystrokes("backspace");
        click(&mut ui, "serial-aside-save-btn");
        verify(&mut ui, &original.id, Some(""));
        #[cfg(target_os = "linux")]
        wire(&mut ui, &original.id, Some(b"\r"));

        let copy = ui.update(|w, cx| {
            let id = shell.update(cx, |s, cx| {
                s.duplicate_host_by_id(&original.id, w, cx);
                s.host_copy_draft.as_ref().unwrap().id.clone()
            });
            w.render_frame(cx);
            id
        });
        assert!(ui.debug_bounds("serial-password-clear").is_some());
        click(&mut ui, "serial-aside-save-btn");
        verify(&mut ui, &copy, Some(""));

        open(&mut ui, &copy);
        scroll_click(&mut ui, "serial-password-clear");
        click(&mut ui, "serial-aside-cancel-btn");
        verify(&mut ui, &copy, Some(""));
        open(&mut ui, &copy);
        scroll_click(&mut ui, "serial-password-clear");
        click(&mut ui, "serial-aside-save-btn");
        verify(&mut ui, &copy, None);
        verify(&mut ui, &original.id, Some(""));
        #[cfg(target_os = "linux")]
        wire(&mut ui, &copy, None);
        app.quit();
        #[cfg(target_os = "linux")]
        {
            drop(writer);
            drop(pty);
            reader.join().unwrap();
        }
    }

    #[::core::prelude::v1::test]
    fn serial_aside_pick_port_and_custom_baud_with_visible_controls() {
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let host = Host {
            id: "lab-serial".into(), label: "Lab".into(), hostname: "/dev/ttyOLD".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
            serial_config: Some(serde_json::from_value(json!({"path":"/dev/ttyOLD","baudRate":9600})).unwrap()),
            ..Default::default()
        };
        vault.upsert_host(host.clone()).unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|w,cx| {
            bind_global_keybindings(cx);
            cx.set_global(SerialPortFixture(vec![serde_json::from_value(json!({
                "portName":"/dev/ttyUSB4","friendlyLabel":"Console","portType":"usb","manufacturer":"ExampleVendor"
            })).unwrap()]));
            shell.update(cx, |s,cx| s.open_edit_host_aside(&host.id, w, cx));
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w,cx| {
            w.render_frame(cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_SERIAL_DEVICE, cx), "/dev/ttyOLD");
        });
        let enter = |ui: &mut VisualTestContext, id, value: &str| {
            click(ui, id);
            ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
            ui.simulate_input(value);
            ui.update(|w,cx| w.render_frame(cx));
        };
        enter(&mut ui, "serial-port-combobox-trigger", "examplevendor");
        click(&mut ui, "serial-port-combobox-opt-0");
        assert_eq!(ui.read(|cx| UiInputRegistry::value(shell.read(cx).input_owner, KEY_SERIAL_DEVICE, cx)), "/dev/ttyUSB4");
        enter(&mut ui, "serial-baud-combobox-trigger", "250000");
        click(&mut ui, "serial-baud-combobox-create");
        // Opening quick connect must leave the uncommitted editor untouched.
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.handle_vault_action(VaultAction::OpenModal(VaultModal::Serial), w, cx));
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_MODAL_DEVICE, cx), "/dev/ttyUSB4");
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_MODAL_LABEL, cx), "Serial: ttyUSB4");
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_MODAL_BAUD, cx), "115200");
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_BAUD, cx), "250000");
            assert_eq!(UiInputRegistry::value(owner, KEY_SERIAL_DEVICE, cx), "/dev/ttyUSB4");
            shell.update(cx, |s, cx| s.handle_vault_action(VaultAction::CloseModal, w, cx));
            w.render_frame(cx);
        });
        click(&mut ui, "serial-aside-save-btn");
        let saved = vault.reopen().unwrap();
        let row = saved.find_domain_host(&host.id).unwrap();
        assert_eq!(row.hostname, "/dev/ttyUSB4");
        let config = row.serial_config.as_ref().unwrap();
        assert_eq!(config.path, row.hostname);
        assert_eq!(config.baud_rate, 250000);
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| s.open_edit_host_aside(&host.id, w, cx));
            w.render_frame(cx);
        });
        assert_eq!(ui.read(|cx| UiInputRegistry::value(shell.read(cx).input_owner, KEY_SERIAL_BAUD, cx)), "250000");
        enter(&mut ui, "serial-port-combobox-trigger", r"\\.\pipe\vm-console");
        click(&mut ui, "serial-port-combobox-create");
        assert!(ui.debug_bounds("serial-baud-combobox-trigger").is_none());
        click(&mut ui, "serial-aside-cancel-btn");
        assert_eq!(vault.reopen().unwrap().find_domain_host(&host.id).unwrap().hostname, "/dev/ttyUSB4");
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn serial_host_aside_escape_dismisses_only_the_framing_menu() {
        use crate::chrome::vault::aside::AsideOpenMenu;
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        app.background_executor.allow_parking();
        ui.update(|w, cx| {
            bind_global_keybindings(cx);
            cx.set_reduce_motion(true);
            shell.update(cx, |s, cx| {
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.open_new_serial_form(w, cx);
            });
            w.render_frame(cx);
        });
        super::super::ui_test_support::scroll_click(&mut ui, "serial-aside-advanced-trigger");
        for (id, menu) in [
            ("serial-data-bits", AsideOpenMenu::SerialDataBits),
            ("serial-parity", AsideOpenMenu::SerialParity),
        ] {
            super::super::ui_test_support::scroll_click(&mut ui, id);
            ui.update(|w, cx| {
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(draft.serial_aside_options.open_menu, Some(menu));
            });
            ui.simulate_keystrokes("escape");
            ui.update(|w, cx| {
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(draft.serial_aside_options.open_menu, None);
                assert_eq!(draft.serial_aside_options.data_bits, 8);
                assert_eq!(shell.read(cx).vault_aside, Some(VaultAsideKind::Serial));
            });
        }
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn serial_host_aside_edits_existing_host_and_persists_settings() {
        use netcatty_domain::models::{
            BuiltInHostProtocol, HostProtocol as Stored, SerialConfig, SerialFlowControl,
            SerialParity,
        };
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let serial = Host {
                    id: "serial-1".into(),
                    label: "Switch Console".into(),
                    hostname: "/dev/ttyUSB0".into(),
                    protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
                    serial_config: Some(SerialConfig {
                        path: "/dev/ttyUSB0".into(),
                        baud_rate: 9600,
                        data_bits: Some(8),
                        stop_bits: Some(1.0),
                        parity: Some(SerialParity::None),
                        flow_control: Some(SerialFlowControl::None),
                        local_echo: Some(false),
                        line_mode: None,
                        backspace_behavior: None,
                        byte_oriented_backspace: None,
                        extras: Default::default(),
                    }),
                    ..Default::default()
                };
                vault.upsert_host(serial.clone()).unwrap();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.open_device_form(&serial, w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Serial));
                assert_eq!(s.aside_serial_baud, 9600);
                UiInputRegistry::set_value(KEY_SERIAL_LABEL, "Core Router Console", w, cx);
                UiInputRegistry::set_value(KEY_SERIAL_DEVICE, "/dev/ttyUSB1", w, cx);
                s.aside_serial_baud = 115200;
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.serial_aside_options.parity = "Even";
                    d.serial_aside_options.flow_control = "RTS/CTS";
                    d.serial_aside_options.local_echo = true;
                });
                s.handle_vault_action(VaultAction::SaveSerialAside, w, cx);
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let saved = reopened
                    .payload()
                    .hosts
                    .iter()
                    .find(|h| h.id == "serial-1")
                    .unwrap();
                assert_eq!(saved.label, "Core Router Console");
                assert_eq!(saved.hostname, "/dev/ttyUSB1");
                let cfg = saved.serial_config.as_ref().unwrap();
                assert_eq!(cfg.path, "/dev/ttyUSB1");
                assert_eq!(cfg.baud_rate, 115200);
                assert_eq!(cfg.parity, Some(SerialParity::Even));
                assert_eq!(cfg.flow_control, Some(SerialFlowControl::RtsCts));
                assert_eq!(cfg.local_echo, Some(true));
                assert!(s.vault_aside.is_none());

                let legacy = Host {
                    id: "serial-legacy".into(),
                    label: "Old console".into(),
                    hostname: "/dev/ttyUSB2".into(),
                    port: Some(9600),
                    protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
                    ..Default::default()
                };
                s.vault_runtime.as_mut().unwrap().upsert_host(legacy.clone()).unwrap();
                s.open_device_form(&legacy, w, cx);
                assert_eq!(s.aside_serial_baud, 9600);
                UiInputRegistry::set_value(KEY_SERIAL_LABEL, "Old console renamed", w, cx);
                s.handle_vault_action(VaultAction::SaveSerialAside, w, cx);
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let saved = reopened.find_domain_host("serial-legacy").unwrap();
                assert_eq!(saved.label, "Old console renamed");
                assert_eq!(saved.serial_config.as_ref().unwrap().baud_rate, 9600);
            });
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn short_window_serial_dialog_keeps_actions_visible_and_last_field_reachable() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, _| s.set_active_tab_id(VAULT_TAB_ID.into()));
            w.render_frame(cx);
        });
        click(&mut ui, "vault-serial-btn");
        let window_handle = ui.update(|w, _| w.window_handle());
        app.simulate_window_resize(window_handle, size(px(600.), px(420.)));
        ui.update(|w, cx| w.render_frame(cx));
        let dialog = ui.debug_bounds("vault-modal-dialog").unwrap();
        let fields = ui.debug_bounds("vault-modal-dialog-body").unwrap();
        let connect = ui.debug_bounds("vault-modal-serial-connect").unwrap();
        let cancel = ui.debug_bounds("vault-modal-cancel").unwrap();
        assert!((dialog.size.width-px(448.)).abs() <= px(1.));
        assert!((dialog.size.height-px(357.)).abs() <= px(1.));
        assert!(dialog.top() > px(0.) && dialog.bottom() < px(420.));
        assert!(fields.bottom() <= connect.top() && cancel.bottom() <= dialog.bottom());
        let scroll_to = |ui: &mut VisualTestContext, selector| {
            for _ in 0..8 {
                if fields.contains(&ui.debug_bounds(selector).unwrap().center()) { return; }
                ui.simulate_event(ScrollEvent {
                    position: fields.center(), delta: ScrollDelta::Pixels(point(px(0.), px(-260.))),
                    ..Default::default()
                });
                ui.update(|w, cx| w.render_frame(cx));
            }
            panic!("Last field {selector} stayed outside the serial dialog");
        };
        ui.update(|w,cx| UiInputRegistry::set_value(KEY_SERIAL_MODAL_DEVICE, "/dev/tty.test-short-window", w,cx));
        scroll_to(&mut ui, "serial-modal-save-config");
        click(&mut ui, "serial-modal-save-config");
        assert!(ui.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).serial_modal_options.save_config));
        scroll_to(&mut ui, "serial-modal-config-label");
        click(&mut ui, "serial-modal-config-label");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.simulate_input("Short window");
        assert_eq!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_SERIAL_MODAL_LABEL, cx)), "Short window");
        let save_and_connect = ui.debug_bounds("vault-modal-serial-connect").unwrap();
        assert_eq!(save_and_connect.bottom(), connect.bottom());
        assert_eq!(save_and_connect.right(), connect.right());
        click(&mut ui, "vault-modal-serial-connect");
        assert!(ui.debug_bounds("vault-modal-dialog").is_none());
        let saved = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
        assert!(saved.payload().hosts.iter().any(|h| h.label == "Short window"));
    }

    #[::core::prelude::v1::test]
    fn serial_connect_modal_connect_and_save_and_multi_select_group_summary() {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, _cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Keep/Alpha".into(), "Keep/Beta".into(), "Keep".into()];
                payload.hosts = vec![Host {
                    id: "h-1".into(),
                    label: "Node 1".into(),
                    hostname: "10.0.0.1".into(),
                    group: Some("Keep".into()),
                    ..Default::default()
                }];
                vault.replace_payload(payload).unwrap();
                s.groups = vault.to_ui_host_groups();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_view_mode = VaultViewMode::Grid;
                s.vault_selected_group_path = Some("Keep".into());
            });
            w.render_frame(cx);
        });

        // Click header Serial button -> opens SerialConnectModal (`02a-075`, `02a-097`)
        assert!(ui.debug_bounds("vault-session-actions").is_some());
        click(&mut ui, "vault-serial-btn");
        ui.update(|w, cx| {
            assert_eq!(shell.read(cx).vault_modal, Some(VaultModal::Serial));
            UiInputRegistry::set_value(KEY_SERIAL_MODAL_DEVICE, "/dev/tty.lab0", w, cx);
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| d.serial_modal_options.baud_edit = Some(57600.));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| d.serial_modal_options.save_config = true);
            w.render_frame(cx);
        });
        ui.update(|w, cx| {
            UiInputRegistry::set_value(KEY_SERIAL_MODAL_LABEL, "Lab Serial", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "vault-modal-serial-connect");
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert!(s.vault_modal.is_none());
            assert!(s
                .tabs
                .iter()
                .any(|t| t.title == "Serial: tty.lab0" && t.address.as_deref() == Some("/dev/tty.lab0")));
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let saved = reopened
                .payload()
                .hosts
                .iter()
                .find(|h| h.label == "Lab Serial")
                .unwrap();
            assert_eq!(saved.hostname, "/dev/tty.lab0");
            assert_eq!(saved.serial_config.as_ref().unwrap().baud_rate, 57600);
            assert!(saved.tags.contains(&"serial".to_string()));
            shell.update(cx, |s, _cx| {
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_multi_select = true;
                s.vault_selected_hosts.insert("h-1".into());
            });
            w.render_frame(cx);
        });

        // Multi-select bar shows dynamic summary (`02a-076`), Delete opens bulk group delete (`02a-051`, `02a-092`)
        assert!(ui.debug_bounds("vault-multi-select-summary").is_some());
        click(&mut ui, "vault-group-card-Keep/Alpha");
        click(&mut ui, "vault-group-card-Keep/Beta");
        click(&mut ui, "vault-bulk-delete-btn");
        ui.update(|w, cx| {
            let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
            let del = overlay.delete_group.as_ref().unwrap();
            assert!(del.is_bulk);
            assert_eq!(del.group_paths.len(), 2);
            w.render_frame(cx);
        });
        click(&mut ui, "vault-delete-group-confirm");
        ui.update(|_, cx| {
            let s = shell.read(cx);
            // Deleting both visible children preserves their parent (`02a-035`).
            assert_eq!(s.vault_selected_group_path.as_deref(), Some("Keep"));
            assert!(!s.vault_multi_select);
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert!(reopened.payload().custom_groups.contains(&"Keep".into()));
            assert!(!reopened.payload().custom_groups.contains(&"Keep/Alpha".into()));
            assert!(!reopened.payload().custom_groups.contains(&"Keep/Beta".into()));
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn ssh_credential_picker_three_way_key_cert_local_file_roundtrip() {
        use netcatty_domain::models::{KeyCategory, KeySource, KeyType, SshKey};
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.keys.push(SshKey {
                    id: "k-ed".into(),
                    label: "Prod Key".into(),
                    key_type: KeyType::Ed25519,
                    key_size: Some(256),
                    private_key: "-----BEGIN OPENSSH PRIVATE KEY-----\ntest\n-----END OPENSSH PRIVATE KEY-----".into(),
                    public_key: Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA".into()),
                    certificate: None,
                    passphrase: None,
                    save_passphrase: None,
                    source: KeySource::Generated,
                    file_path: None,
                    category: KeyCategory::Key,
                    created: 1,
                    order: None,
                    extras: Default::default(),
                });
                payload.keys.push(SshKey {
                    id: "c-prod".into(),
                    label: "Prod Cert".into(),
                    key_type: KeyType::Ed25519,
                    key_size: None,
                    private_key: "-----BEGIN OPENSSH PRIVATE KEY-----\ncert\n-----END OPENSSH PRIVATE KEY-----".into(),
                    public_key: Some("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA".into()),
                    certificate: Some("ssh-ed25519-cert-v01@openssh.com AAAA".into()),
                    passphrase: None,
                    save_passphrase: None,
                    source: KeySource::Imported,
                    file_path: None,
                    category: KeyCategory::Certificate,
                    created: 2,
                    order: None,
                    extras: Default::default(),
                });
                vault.replace_payload(payload).unwrap();
                s.vault_subpages.keychain = vault.to_ui_subpages().keychain;
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.aside_hostname_input
                    .update(cx, |i, cx| i.set_value("cred.invalid", w, cx));
            });
            w.render_frame(cx);
        });

        let check_protocol_preview = |ui: &mut VisualTestContext, expected: &str| {
            use super::super::ui_test_support::scroll_click;
            scroll_click(ui, "host-aside-protocol-bar-rdp");
            assert!(ui.debug_bounds("host-protocol-add").is_some());
            ui.update(|w, cx| {
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(shell.read(cx).aside_protocol, HostProtocol::Ssh);
                assert_eq!(draft.active_protocol_tab, Some(HostProtocol::Rdp));
                assert_eq!(draft.credential_picker.selected_key_id.as_deref(), Some(expected));
            });
            scroll_click(ui, "host-aside-protocol-bar-ssh");
        };

        // 1. Trigger 3-way popover (`02a-136`) -> pick Key (`02a-137`)
        click(&mut ui, "host-aside-key-cert-btn");
        assert!(ui.debug_bounds("ssh-cred-type-key").is_some());
        assert!(ui.debug_bounds("ssh-cred-type-cert").is_some());
        assert!(ui.debug_bounds("ssh-cred-type-local-file").is_some());
        click(&mut ui, "ssh-cred-type-key");
        click(&mut ui, "ssh-cred-key-chevron");
        click(&mut ui, "ssh-cred-key-opt-0");
        ui.update(|w, cx| {
            let d = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(d.credential_picker.selected_key_id.as_deref(), Some("k-ed"));
            assert_eq!(d.login_method, "SSH Key");
            assert_eq!(d.known_keys.len(),1);
            assert_eq!(d.known_keys[0].key_size,Some(256));
            w.render_frame(cx);
        });
        check_protocol_preview(&mut ui, "k-ed");
        click(&mut ui, "host-aside-clear-selected-key");

        // 2. Pick Certificate (`02a-138`)
        click(&mut ui, "host-aside-key-cert-btn");
        click(&mut ui, "ssh-cred-type-cert");
        click(&mut ui, "ssh-cred-cert-chevron");
        click(&mut ui, "ssh-cred-cert-opt-0");
        ui.update(|w, cx| {
            let d = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(d.credential_picker.selected_key_id.as_deref(), Some("c-prod"));
            assert_eq!(d.login_method,"Certificate");
            assert_eq!(d.known_certs.len(),1);
            w.render_frame(cx);
        });
        check_protocol_preview(&mut ui, "c-prod");
        click(&mut ui, "host-aside-clear-selected-key");

        // 3. Pick Local Key File (`02a-139`), enter path + save host
        click(&mut ui, "host-aside-key-cert-btn");
        click(&mut ui, "ssh-cred-type-local-file");
        ui.update(|w, cx| {
            let input = UiInputRegistry::input(w.window_handle().window_id(),
                crate::chrome::vault::aside::KEY_HOST_LOCAL_KEY_PATH, cx).unwrap();
            w.focus(&input.read(cx).focus_handle(cx), cx);
        });
        ui.simulate_input("  ~/.ssh/custom_ed25519  ");
        ui.simulate_keystrokes("enter");
        ui.update(|w, cx| {
            assert_eq!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(),cx)
                .credential_picker.pending_reference.as_deref(), Some("~/.ssh/custom_ed25519"));
            assert_eq!(shell.read(cx).vault_runtime.as_ref().unwrap().payload().keys.len(), 2);
            shell.update(cx, |s, cx| s.save_host_form(cx).unwrap());
            let reopened = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap();
            let saved = reopened
                .payload()
                .hosts
                .iter()
                .find(|h| h.hostname == "cred.invalid")
                .unwrap();
            let key_id = saved.identity_file_id.as_deref().unwrap();
            let key = reopened.payload().keys.iter().find(|k| k.id == key_id).unwrap();
            assert_eq!(key.source, KeySource::Reference);
            assert_eq!(key.label, "custom_ed25519");
            assert_eq!(key.file_path.as_deref(),Some("~/.ssh/custom_ed25519"));
            assert!(key.private_key.is_empty() && key.passphrase.is_none());
            assert_eq!(saved.auth_method,Some(netcatty_domain::models::HostAuthMethod::Key));
            assert_eq!(shell.read(cx).vault_subpages.keychain.key_file_paths[key_id], "~/.ssh/custom_ed25519");
            reopened.save_default_key_passphrase("~/.ssh/custom_ed25519", "fixture-only").unwrap();
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(saved);
            let Some(TerminalLaunchSpec::Ssh(config)) = shell.read(cx).terminal_launch_for_host("", &entry, None) else { panic!("missing SSH configuration") };
            assert_eq!(config.auth_method,netcatty_transport::types::SshAuthMethod::Key);
            assert_eq!(config.keys.len(),1);
            assert_eq!(config.keys[0].key_id.as_deref(),Some(key_id));
            assert_eq!(config.keys[0].private_key_path.as_deref(),Some(std::path::Path::new("~/.ssh/custom_ed25519")));
            assert_eq!(config.keys[0].passphrase.as_deref(),Some("fixture-only"));
            assert_eq!(
                saved.identity_file_paths.as_deref(),
                Some(["~/.ssh/custom_ed25519".to_string()].as_slice())
            );
        });
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| s.open_new_host_aside(HostProtocol::Ssh,w,cx));
            w.render_frame(cx);
        });
        click(&mut ui,"host-aside-key-cert-btn");
        click(&mut ui,"ssh-cred-type-local-file");
        click(&mut ui,"ssh-cred-local-browse");
        let unused = root.path().join("Not read or imported");
        app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.directories && !opts.multiple);
            Some(vec![unused.clone()])
        });
        ui.run_until_parked();
        ui.update(|w,cx| {
            let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(),cx);
            assert_eq!(draft.credential_picker.pending_reference.as_deref(),unused.to_str());
            shell.update(cx,|s,cx| s.close_saved_host_editor(cx));
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert_eq!(vault.payload().keys.len(),3);
            assert!(!unused.exists());
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn vault_section_switch_resets_host_group_device_drafts_and_closes_subpage_asides() {
        use super::super::ui_test_support::window;
        use crate::chrome::vault::host_picker::TargetKind;
        use crate::chrome::vault::keychain::{KeychainAction, KeychainAside, PendingKeychainDelete};
        use crate::chrome::vault::known_hosts::KnownHostsTab;
        use crate::chrome::vault::port_forwarding::PortForwardAction;
        use crate::chrome::vault::proxies::ProxiesAction;
        use crate::chrome::vault::snippets::{SnippetsAction, TargetAction};
        use crate::chrome::vault::subpages::VaultSubpageAction;
        use gpui_kit::test::TestWindowExt;
        use netcatty_domain::models::{BuiltInHostProtocol, GroupConfig, HostProtocol as Stored};

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Lab".into()];
                payload.group_configs = vec![GroupConfig {
                    path: "Lab".into(),
                    username: Some("lab-user".into()),
                    notes: Some("saved group notes".into()),
                    ..Default::default()
                }];
                payload.hosts = vec![
                    Host {
                        id: "h-ssh".into(),
                        label: "SSH Box".into(),
                        hostname: "ssh.invalid".into(),
                        group: Some("Lab".into()),
                        tags: vec!["prod".into()],
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
                        ..Default::default()
                    },
                    Host {
                        id: "h-local".into(),
                        label: "Local Box".into(),
                        hostname: "localhost".into(),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
                        local_shell: Some("/bin/sh".into()),
                        local_start_dir: Some("/tmp".into()),
                        startup_command: Some("echo saved".into()),
                        ..Default::default()
                    },
                    Host {
                        id: "h-serial".into(),
                        label: "Serial Box".into(),
                        hostname: "/dev/ttyS0".into(),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
                        serial_config: Some(
                            serde_json::from_value(serde_json::json!({
                                "path": "/dev/ttyS0",
                                "baudRate": 38400
                            }))
                            .unwrap(),
                        ),
                        ..Default::default()
                    },
                ];
                payload.snippets = vec![serde_json::from_value(serde_json::json!({
                    "id": "sn-1",
                    "label": "Check",
                    "command": "uptime"
                }))
                .unwrap()];
                payload.proxy_profiles = vec![serde_json::from_value(serde_json::json!({
                    "id": "px-1",
                    "label": "Corp Proxy",
                    "config": { "type": "http", "host": "proxy.invalid", "port": 8080 },
                    "createdAt": 1
                }))
                .unwrap()];
                payload.port_forwarding_rules = vec![serde_json::from_value(serde_json::json!({
                    "id": "pf-1",
                    "label": "Web Tunnel",
                    "type": "local",
                    "localPort": 8080,
                    "bindAddress": "127.0.0.1",
                    "remoteHost": "127.0.0.1",
                    "remotePort": 80,
                    "hostId": "h-ssh",
                    "createdAt": 1
                }))
                .unwrap()];
                payload.notes = vec![serde_json::from_value(serde_json::json!({
                    "id": "note-1",
                    "title": "Runbook",
                    "content": "Keep me",
                    "createdAt": 1,
                    "updatedAt": 2
                }))
                .unwrap()];
                vault.replace_payload(payload).unwrap();
                s.vault_subpages = vault.to_ui_subpages();
                s.refresh_named_rows();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_nav_section = VaultNavSection::Hosts;
                s.vault_search_input.update(cx, |i, cx| i.set_value("SSH", w, cx));
                s.vault_selected_tags.insert("prod".into());
                cx.notify();
            });
            w.render_frame(cx);
        });

        let switch_section = |ui: &mut VisualTestContext, section: VaultNavSection| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_vault_action(VaultAction::SelectNavSection(section), w, cx);
                    cx.notify();
                });
                w.render_frame(cx);
            });
        };

        // 1. New Host draft resets when leaving Hosts
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.aside_label_input.update(cx, |i, cx| i.set_value("Unsaved New", w, cx));
                s.aside_hostname_input.update(cx, |i, cx| i.set_value("dirty.invalid", w, cx));
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::Proxy),
                    w,
                    cx,
                );
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.tags.push("dirty-tag".into());
                });
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("host-details-sub-panel-close").is_some());
        switch_section(&mut ui, VaultNavSection::Keychain);
        assert!(ui.debug_bounds("host-details-panel-close").is_none());
        assert!(ui.debug_bounds("host-details-sub-panel-close").is_none());
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Host));
            assert!(s.aside_editing_host_id.is_none());
            assert!(s.aside_sub_panel.is_none());
            assert_eq!(s.aside_label_input.read(cx).value().as_ref(), "");
            assert_eq!(s.aside_hostname_input.read(cx).value().as_ref(), "");
            assert!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).tags.is_empty());
        });

        // 2. Edit Host draft resets back to saved values when leaving Hosts
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("h-ssh", w, cx);
                s.aside_label_input.update(cx, |i, cx| i.set_value("Dirty SSH", w, cx));
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                    w,
                    cx,
                );
                UiInputRegistry::set_value(KEY_SUB_ENV_KEY, "DIRTY_ENV", w, cx);
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.tags.push("unsaved".into());
                });
            });
            w.render_frame(cx);
        });
        switch_section(&mut ui, VaultNavSection::Proxies);
        assert!(ui.debug_bounds("host-details-panel-close").is_none());
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Host));
            assert_eq!(s.aside_editing_host_id.as_deref(), Some("h-ssh"));
            assert!(s.aside_sub_panel.is_none());
            assert_eq!(s.aside_label_input.read(cx).value().as_ref(), "SSH Box");
            assert_eq!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).tags,
                vec!["prod".to_string()]
            );
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_ENV_KEY, cx),
                ""
            );
        });

        // 3. Duplicate Host copy draft resets dirty typing back to copy baseline
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.duplicate_host_by_id("h-ssh", w, cx);
                s.aside_label_input.update(cx, |i, cx| i.set_value("Dirty Copy", w, cx));
            });
        });
        let expected_copy_label = ui.update(|_, cx| {
            shell
                .read(cx)
                .host_copy_draft
                .as_ref()
                .unwrap()
                .label
                .clone()
        });
        switch_section(&mut ui, VaultNavSection::Logs);
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.aside_editing_host_id.is_none());
            assert!(s.host_copy_draft.is_some());
            assert_eq!(s.aside_label_input.read(cx).value().as_ref(), expected_copy_label);
        });

        // 4. Group aside draft resets back to saved group config when leaving Hosts
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_group_form("Lab", w, cx);
                UiInputRegistry::set_value(KEY_GROUP_NOTES, "dirty group notes", w, cx);
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                    w,
                    cx,
                );
            });
            w.render_frame(cx);
        });
        switch_section(&mut ui, VaultNavSection::Scripts);
        assert!(ui.debug_bounds("group-details-panel-close").is_none());
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Group));
            assert_eq!(s.aside_editing_group_path.as_deref(), Some("Lab"));
            assert!(s.aside_sub_panel.is_none());
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_NOTES, cx),
                "saved group notes"
            );
        });

        // 5. New & Edit LocalShell drafts reset cleanly when leaving Hosts
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_local_shell_aside(w, cx);
                s.local_label_input.update(cx, |i, cx| i.set_value("Dirty Local", w, cx));
                s.local_shell_input.update(cx, |i, cx| i.set_value("/bin/zsh", w, cx));
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.open_menu = Some(AsideOpenMenu::LocalShellGroup);
                });
            });
        });
        switch_section(&mut ui, VaultNavSection::Keychain);
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::LocalShell));
            assert!(s.aside_editing_host_id.is_none());
            assert_eq!(s.local_label_input.read(cx).value().as_ref(), "");
            assert_eq!(s.local_shell_input.read(cx).value().as_ref(), "");
            assert!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).open_menu.is_none());
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("h-local", w, cx);
                s.local_label_input.update(cx, |i, cx| i.set_value("Dirty Edit Local", w, cx));
            });
        });
        switch_section(&mut ui, VaultNavSection::Keychain);
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::LocalShell));
            assert_eq!(s.aside_editing_host_id.as_deref(), Some("h-local"));
            assert_eq!(s.local_label_input.read(cx).value().as_ref(), "Local Box");
            assert_eq!(s.local_startup_cmd_input.read(cx).value().as_ref(), "echo saved");
        });

        // 6. New & Edit Serial drafts reset cleanly when leaving Hosts
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_serial_form(w, cx);
                UiInputRegistry::set_value(KEY_SERIAL_LABEL, "Dirty Serial", w, cx);
                s.aside_serial_baud = 9600;
            });
        });
        switch_section(&mut ui, VaultNavSection::Keychain);
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Serial));
            assert!(s.aside_editing_host_id.is_none());
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), KEY_SERIAL_LABEL, cx),
                ""
            );
            assert_eq!(s.aside_serial_baud, 115200);
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("h-serial", w, cx);
                UiInputRegistry::set_value(KEY_SERIAL_LABEL, "Dirty Edit Serial", w, cx);
                s.aside_serial_baud = 4800;
            });
        });
        switch_section(&mut ui, VaultNavSection::Keychain);
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Serial));
            assert_eq!(s.aside_editing_host_id.as_deref(), Some("h-serial"));
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), KEY_SERIAL_LABEL, cx),
                "Serial Box"
            );
            assert_eq!(s.aside_serial_baud, 38400);
            shell.update(cx, |s, _| s.set_vault_aside(None));
        });

        // 7. Subpages close their asides/editors/pickers/inputs on leave
        // Keychain
        switch_section(&mut ui, VaultNavSection::Keychain);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Keychain(KeychainAction::OpenAside(
                        KeychainAside::Generate,
                    ))),
                    w,
                    cx,
                );
                s.vault_subpages.keychain.new_key_menu_open = true;
                s.vault_subpages.keychain.pending_delete = Some(PendingKeychainDelete::Key {
                    id: "k1".into(),
                    label: "K1".into(),
                });
                UiInputRegistry::set_value("vault.keychain.form.label", "Temp Key", w, cx);
            });
        });
        switch_section(&mut ui, VaultNavSection::Proxies);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert!(s.vault_subpages.keychain.aside.is_none());
            assert!(!s.vault_subpages.keychain.new_key_menu_open);
            assert!(s.vault_subpages.keychain.pending_delete.is_none());
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), "vault.keychain.form.label", cx),
                ""
            );
        });

        // Proxies
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Proxies(ProxiesAction::OpenCreate)),
                    w,
                    cx,
                );
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Proxies(
                        ProxiesAction::RequestDelete("px-1".into()),
                    )),
                    w,
                    cx,
                );
                UiInputRegistry::set_value("vault.proxies.form.label", "Temp Proxy", w, cx);
            });
        });
        switch_section(&mut ui, VaultNavSection::PortForwarding);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert!(!s.vault_subpages.proxies.aside_open);
            assert!(s.vault_subpages.proxies.editing_id.is_none());
            assert!(s.vault_subpages.proxies.pending_delete.is_none());
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), "vault.proxies.form.label", cx),
                ""
            );
        });

        // PortForwarding
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::PortForward(
                        PortForwardAction::OpenCreate,
                    )),
                    w,
                    cx,
                );
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::PortForward(
                        PortForwardAction::OpenHostPicker,
                    )),
                    w,
                    cx,
                );
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::PortForward(
                        PortForwardAction::RequestDelete("pf-1".into()),
                    )),
                    w,
                    cx,
                );
                UiInputRegistry::set_value("vault.pf.form.label", "Temp Forward", w, cx);
            });
        });
        switch_section(&mut ui, VaultNavSection::Scripts);
        ui.update(|w, cx| {
            let s = shell.read(cx);
            assert!(!s.vault_subpages.port_forwarding.aside_open);
            assert!(s.vault_subpages.port_forwarding.host_picker.is_none());
            assert!(s.vault_subpages.port_forwarding.delete_target.is_none());
            assert_eq!(s.vault_subpages.port_forwarding.rules.len(), 1);
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), "vault.pf.form.label", cx),
                ""
            );
        });

        // Scripts (Snippets)
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Snippets(SnippetsAction::OpenEditor(
                        "sn-1".into(),
                    ))),
                    w,
                    cx,
                );
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Snippets(SnippetsAction::Target(
                        TargetAction::Open("sn-1".into(), TargetKind::Hosts, false),
                    ))),
                    w,
                    cx,
                );
                s.vault_subpages.snippets.new_menu_open = true;
            });
        });
        switch_section(&mut ui, VaultNavSection::Notes);
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.vault_subpages.snippets.editing_id.is_none());
            assert!(s.vault_subpages.snippets.target_picker.is_none());
            assert!(!s.vault_subpages.snippets.new_menu_open);
        });

        // 8. Hosts list, NotesManager, and KnownHostsManager stay intact across section switches
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.vault_subpages.notes.selected_note_id = "note-1".into();
                s.vault_subpages.notes.search_query = "runbook".into();
            });
        });
        switch_section(&mut ui, VaultNavSection::KnownHosts);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::KnownHosts(
                        KnownHostsAction::SelectTab(KnownHostsTab::RemoteDesktopCerts),
                    )),
                    w,
                    cx,
                );
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::KnownHosts(
                        KnownHostsAction::SetSearchQuery("prod".into()),
                    )),
                    w,
                    cx,
                );
            });
        });
        switch_section(&mut ui, VaultNavSection::Hosts);
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_search_input.read(cx).value().as_ref(), "SSH");
            assert!(s.vault_selected_tags.contains("prod"));
            assert_eq!(s.vault_subpages.notes.selected_note_id, "note-1");
            assert_eq!(s.vault_subpages.notes.search_query, "runbook");
            assert_eq!(
                s.vault_subpages.known_hosts.active_tab,
                KnownHostsTab::RemoteDesktopCerts
            );
            assert_eq!(s.vault_subpages.known_hosts.search_query, "prod");
        });
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn deleted_host_and_group_close_open_vault_and_parked_editors_while_keeping_unsaved_copies() {
        use super::super::ui_test_support::window;
        use gpui_kit::test::TestWindowExt;
        use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Lab".into(), "KeepGroup".into()];
                payload.hosts = vec![
                    Host {
                        id: "h-single".into(),
                        label: "Single".into(),
                        hostname: "single.invalid".into(),
                        ..Default::default()
                    },
                    Host {
                        id: "h-bulk".into(),
                        label: "Bulk".into(),
                        hostname: "bulk.invalid".into(),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
                        ..Default::default()
                    },
                    Host {
                        id: "h-group-serial".into(),
                        label: "Group Serial".into(),
                        hostname: "/dev/ttyS0".into(),
                        group: Some("Lab".into()),
                        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Serial)),
                        serial_config: Some(
                            serde_json::from_value(serde_json::json!({
                                "path": "/dev/ttyS0",
                                "baudRate": 115200
                            }))
                            .unwrap(),
                        ),
                        ..Default::default()
                    },
                    Host {
                        id: "h-origin".into(),
                        label: "Origin".into(),
                        hostname: "origin.invalid".into(),
                        ..Default::default()
                    },
                    Host {
                        id: "h-parked".into(),
                        label: "Parked".into(),
                        hostname: "parked.invalid".into(),
                        ..Default::default()
                    },
                ];
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_nav_section = VaultNavSection::Hosts;
                cx.notify();
            });
            w.render_frame(cx);
        });

        // 1. Single delete closes open Vault host editor
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_edit_host_aside("h-single", w, cx));
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("host-details-panel-close").is_some());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.delete_hosts_by_id(&["h-single".into()]).unwrap();
                assert!(s.vault_aside.is_none());
                assert!(s.aside_editing_host_id.is_none());
                cx.notify();
            });
            // Render check
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("host-details-panel-close").is_none());

        // 2. Bulk delete closes open Vault LocalShell editor
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("h-bulk", w, cx);
                s.vault_selected_hosts.insert("h-bulk".into());
                s.handle_vault_action(VaultAction::BulkDeleteSelected, w, cx);
                assert!(s.vault_aside.is_none());
                assert!(s.aside_editing_host_id.is_none());
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("local-shell-host-details-panel-close").is_none());

        // 3. Group delete with delete_hosts=true closes open Vault Serial editor
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside("h-group-serial", w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Serial));
                s.handle_vault_action(
                    VaultAction::RemoveGroups(vec!["Lab".into()], true, false, vec![]),
                    w,
                    cx,
                );
                assert!(s.vault_aside.is_none());
                assert!(s.aside_editing_host_id.is_none());
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("serial-aside-cancel-btn").is_none());

        // 4. Deleting a group also closes an open Group aside for that group
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_group_form("KeepGroup", w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Group));
                s.handle_vault_action(
                    VaultAction::RemoveGroups(vec!["KeepGroup".into()], false, false, vec![]),
                    w,
                    cx,
                );
                assert!(s.vault_aside.is_none());
                assert!(s.aside_editing_group_path.is_none());
            });
        });

        // 5. Deleting the source host does NOT close an unsaved duplicate copy
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.duplicate_host_by_id("h-origin", w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Host));
                assert!(s.host_copy_draft.is_some());
                s.delete_hosts_by_id(&["h-origin".into()]).unwrap();
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Host));
                assert!(s.host_copy_draft.is_some());
                s.set_vault_aside(None);
            });
        });

        // 6. Deleting a host from Vault view also closes a parked work-surface editor for that host
        let work_tab = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                let tab = s.active_tab_id.clone();
                s.edit_host_from_overlay("h-parked", w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Host));
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                tab
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.delete_hosts_by_id(&["h-parked".into()]).unwrap();
                s.select_tab(work_tab.clone(), w, cx);
            });
            w.render_frame(cx);
        });
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.vault_aside.is_none());
            assert!(s.aside_editing_host_id.is_none());
        });
        assert!(ui.debug_bounds("work-host-editor").is_none());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&work_tab, cx)));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn open_new_local_shell_and_serial_asides_reset_interactive_draft_state() {
        use super::super::ui_test_support::window;


        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_new_host_aside(HostProtocol::Ssh, w, cx);
                s.handle_vault_action(
                    VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::Proxy),
                    w,
                    cx,
                );
                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.open_menu = Some(AsideOpenMenu::ParentGroup);
                    d.tags = vec!["stale".into()];
                    d.ssh_algorithms.legacy = Some(true);
                });
                assert!(s.host_form_initial.is_some());

                s.open_new_local_shell_aside(w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::LocalShell));
                assert!(s.aside_sub_panel.is_none());
                assert!(s.host_form_initial.is_none());
                assert!(s.plugin_host_draft.is_none());
                assert!(s.aside_editing_host_id.is_none());
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert!(draft.open_menu.is_none());
                assert!(draft.tags.is_empty());
                assert!(draft.ssh_algorithms.legacy.is_none());

                HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                    d.open_menu = Some(AsideOpenMenu::LocalShellGroup);
                    d.tags = vec!["stale-serial".into()];
                });
                s.open_new_serial_form(w, cx);
                assert_eq!(s.vault_aside, Some(VaultAsideKind::Serial));
                assert!(s.aside_sub_panel.is_none());
                assert!(s.host_form_initial.is_none());
                assert!(s.plugin_host_draft.is_none());
                let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
                assert!(draft.open_menu.is_none());
                assert!(draft.tags.is_empty());
            });
        });
        app.quit();
    }
}
