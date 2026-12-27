use super::*;
use crate::shell::ui_test_support::{click, offline_window, scroll_click};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::MultiLineRunMode;
use serde_json::json;

fn fixture(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, extra: serde_json::Value) {
    ui.update(|w,cx| shell.update(cx, |s,cx| {
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();
        payload.identities.push(serde_json::from_value(json!({"id":"shared","label":"shared","username":"relay","password":"fixture","authMethod":"password","created":1})).unwrap());
        payload.group_configs.push(serde_json::from_value(json!({
            "path":"Ops","hostChain":{"hostIds":["east"]},"startupCommand":"echo inherited","startupCommandRunMode":"lineDelay",
            "proxyConfig":{"type":"http","host":"proxy.invalid","port":8080,"identityId":"shared"},
            "rdpConfig":{"identityId":"shared"},"vncConfig":{"identityId":"shared"}
        })).unwrap());
        for id in ["east","west","target"] {
            let mut value=json!({"id":id,"label":id,"hostname":format!("{id}.invalid"),"protocol":"ssh"});
            if id=="target" {
                value["group"]=json!("Ops/Edge");
                value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            }
            payload.hosts.push(serde_json::from_value(value).unwrap());
        }
        vault.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        s.open_edit_host_aside("target",w,cx);
    }));
    frame(ui);
}

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn save_reopen(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) -> Host {
    click(ui, "host-aside-save-check");
    let saved = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let saved = vault.find_domain_host("target").unwrap().clone();
            s.vault_runtime = Some(vault);
            s.refresh_named_rows();
            s.open_edit_host_aside("target", w, cx);
            saved
        })
    });
    frame(ui);
    saved
}

#[::core::prelude::v1::test]
fn host_inheritance_jump_append_direct_restore_and_change_group() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    let state = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx))
    };
    assert_eq!(state(&mut ui).jump_hops, ["east"]);
    assert!(save_reopen(&mut ui, &shell).host_chain.is_none());
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    assert!(ui.debug_bounds("jump-quick-east").is_none());
    for (query, visible) in [("absent", false), ("WEST.INV", true)] {
        ui.update(|w, cx| UiInputRegistry::set_value(KEY_SUB_JUMP_NEW, query, w, cx));
        frame(&mut ui);
        assert_eq!(ui.debug_bounds("jump-quick-west").is_some(), visible);
    }
    click(&mut ui, "jump-quick-west");
    click(&mut ui, "host-jump-save");
    assert_eq!(
        save_reopen(&mut ui, &shell).host_chain.unwrap().host_ids,
        ["east", "west"]
    );
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    ui.update(|w, cx| {
        assert!(UiInputRegistry::value(w.window_handle().window_id(), KEY_SUB_JUMP_NEW, cx).is_empty());
    });
    click(&mut ui, "jump-clear");
    let reset = ui.debug_bounds("jump-inherit").unwrap().size;
    assert_eq!((reset.width, reset.height), (px(28.), px(28.)));
    click(&mut ui, "jump-inherit");
    assert_eq!(state(&mut ui).jump_hops, ["east"]);
    click(&mut ui, "jump-del-0");
    click(&mut ui, "host-details-sub-panel-back");
    assert!(save_reopen(&mut ui, &shell)
        .host_chain
        .unwrap()
        .host_ids
        .is_empty());
    scroll_click(&mut ui, "host-jump-inherit");
    assert_eq!(state(&mut ui).jump_hops, ["east"]);
    assert!(save_reopen(&mut ui, &shell).host_chain.is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.aside_group.clear();
            s.refresh_host_group_previews(w, cx);
        })
    });
    assert!(state(&mut ui).jump_hops.is_empty());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inheritance_proxy_type_keeps_identity() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    scroll_click(&mut ui, "host-aside-open-proxy");
    click(&mut ui, "host-proxy-type");
    click(&mut ui, "host-proxy-type-list-option-1");
    click(&mut ui, "host-details-sub-panel-back");
    let proxy = save_reopen(&mut ui, &shell).proxy_config.unwrap();
    assert_eq!(proxy.kind, ProxyType::Socks5);
    assert_eq!(proxy.identity_id.as_deref(), Some("shared"));
    assert_eq!(proxy.host, "proxy.invalid");
    assert!(proxy.password.is_none() && proxy.username.is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inheritance_startup_hint_mode_and_restore() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    ui.update(|w, cx| {
        let field = UiInputRegistry::ensure_textarea(KEY_HOST_STARTUP_CMD, "", "", w, cx);
        assert_eq!(
            field.read(cx).presentation().placeholder().as_ref(),
            "echo inherited"
        );
        assert!(field.read(cx).value().is_empty());
    });
    scroll_click(&mut ui, "host-aside-multiline-run");
    click(&mut ui, "host-aside-multiline-run-list-option-1");
    ui.update(|w, cx| {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        assert_eq!(draft.multiline_run_mode, Some(MultiLineRunMode::Paste));
    });
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(
        saved.startup_command_run_mode,
        Some(MultiLineRunMode::Paste)
    );
    assert!(saved.startup_command.is_none());
    scroll_click(&mut ui, "host-aside-multiline-run");
    click(&mut ui, "host-aside-multiline-run-list-option-0");
    assert!(save_reopen(&mut ui, &shell)
        .startup_command_run_mode
        .is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inheritance_clear_companion_identity_creates_separate_credentials() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(
        &mut ui,
        &shell,
        json!({
            "rdpConfig":{"enabled":true,"useHostCredentials":false},
            "vncConfig":{"enabled":true,"useHostCredentials":false}
        }),
    );
    ui.update(|w, cx| {
        for (id, user, password, name) in [
            (KEY_RDP_IDENTITY, KEY_RDP_USER, KEY_RDP_PASSWORD, "rdp"),
            (KEY_VNC_IDENTITY, KEY_VNC_USER, KEY_VNC_PASSWORD, "vnc"),
        ] {
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), id, cx),
                "shared"
            );
            UiInputRegistry::set_value(id, "", w, cx);
            UiInputRegistry::set_value(user, name, w, cx);
            UiInputRegistry::set_value(password, "synthetic", w, cx);
        }
    });
    let saved = save_reopen(&mut ui, &shell);
    shell.read_with(&ui, |s, _| {
        let vault = s.vault_runtime.as_ref().unwrap();
        for (id, name) in [
            (saved.rdp_config.unwrap().identity_id, "rdp"),
            (saved.vnc_config.unwrap().identity_id, "vnc"),
        ] {
            let id = id.unwrap();
            assert!(!id.is_empty() && id != "shared");
            let identity = vault
                .payload()
                .identities
                .iter()
                .find(|i| i.id == id)
                .unwrap();
            assert_eq!(identity.username, name);
            assert!(vault.identity_password(identity).unwrap().as_deref() == Some("synthetic"));
        }
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_jump_chain_search_reorder_cancel_and_restore_parent() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Ops".into(), "Ops/Edge".into()];
            payload.group_configs.push(
                serde_json::from_value(json!({
                    "path":"Ops/Edge","port":2222,"hostChain":{"hostIds":["west"]},
                    "rdpConfig":{"port":3390},"telnetPort":23
                }))
                .unwrap(),
            );
            payload.hosts.push(
                serde_json::from_value(json!({
                    "id":"other","label":"other","hostname":"other.invalid","protocol":"telnet"
                }))
                .unwrap(),
            );
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Ops/Edge", w, cx);
        })
    });
    frame(&mut ui);
    let reopen = |ui: &mut VisualTestContext| {
        let chain = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let g = vault
                    .payload()
                    .group_configs
                    .iter()
                    .find(|g| g.path == "Ops/Edge")
                    .unwrap();
                assert!(g.font_size.is_none() && g.theme.is_none() && g.font_family.is_none());
                let chain = g.host_chain.as_ref().map(|c| c.host_ids.clone());
                s.vault_runtime = Some(vault);
                s.refresh_named_rows();
                s.open_group_form("Ops/Edge", w, cx);
                chain
            })
        });
        frame(ui);
        chain
    };
    assert!(ui.debug_bounds("group-ssh-port").unwrap().size.width > px(75.));
    scroll_click(&mut ui, "group-aside-open-theme");
    click(&mut ui, "host-details-sub-panel-back");
    scroll_click(&mut ui, "group-font-inc");
    scroll_click(&mut ui, "group-font-size-reset");
    scroll_click(&mut ui, "group-protocol-telnet");
    assert!(ui.debug_bounds("host-aside-open-jump-hosts").is_none());
    scroll_click(&mut ui, "group-protocol-rdp");
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    assert!(ui.debug_bounds("jump-quick-west").is_none());
    assert!(ui.debug_bounds("jump-quick-other").is_none());
    ui.update(|w, cx| UiInputRegistry::set_value(KEY_SUB_JUMP_NEW, "EAST.INV", w, cx));
    frame(&mut ui);
    click(&mut ui, "jump-quick-east");
    click(&mut ui, "jump-up-1");
    click(&mut ui, "host-jump-save");
    click(&mut ui, "group-aside-save-check");
    assert_eq!(reopen(&mut ui).unwrap(), ["east", "west"]);
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    click(&mut ui, "jump-clear");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::CloseAside, w, cx)
        })
    });
    assert_eq!(reopen(&mut ui).unwrap(), ["east", "west"]);
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    click(&mut ui, "jump-del-1");
    click(&mut ui, "jump-del-0");
    click(&mut ui, "host-details-sub-panel-back");
    click(&mut ui, "group-details-save-btn");
    assert!(reopen(&mut ui).is_none());
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside("target", w, cx)));
    frame(&mut ui);
    ui.update(|w, cx| {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        assert_eq!(draft.jump_hops, ["east"]);
        assert!(!draft.jump_overridden);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn host_companion_sharing_discards_secrets_and_resumes_group_login_without_pinning() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({
        "rdpConfig":{"enabled":true,"username":"old","domain":"LAB","useHostCredentials":false},
        "vncConfig":{"enabled":true,"identityId":"","useHostCredentials":false}
    }));
    for (tab, toggle, key, user, password) in [
        ("host-aside-protocol-bar-rdp","rdp-host-credentials",KEY_RDP_IDENTITY,KEY_RDP_USER,KEY_RDP_PASSWORD),
        ("host-aside-protocol-bar-vnc","vnc-host-credentials",KEY_VNC_IDENTITY,KEY_VNC_USER,KEY_VNC_PASSWORD),
    ] {
        scroll_click(&mut ui, tab);
        ui.update(|w, cx| {
            UiInputRegistry::set_value(user, "obsolete", w, cx);
            UiInputRegistry::set_value(password, "fixture-password", w, cx);
        });
        scroll_click(&mut ui, toggle);
        scroll_click(&mut ui, toggle);
        ui.update(|w, cx| {
            let value = |k| UiInputRegistry::value(w.window_handle().window_id(), k, cx);
            assert!(value(user).is_empty() && value(password).is_empty());
            assert_eq!(value(key), "shared");
        });
    }
    let saved = save_reopen(&mut ui, &shell);
    let rdp = saved.rdp_config.unwrap();
    let vnc = saved.vnc_config.unwrap();
    assert!(rdp.username.is_none() && rdp.identity_id.is_none());
    assert_eq!(rdp.domain.as_deref(), Some("LAB"));
    assert!(vnc.username.is_none() && vnc.identity_id.is_none());
    assert_eq!(rdp.use_host_credentials, Some(false));
    assert_eq!(vnc.use_host_credentials, Some(false));
    ui.update(|w, cx| {
        let value = |key| UiInputRegistry::value(w.window_handle().window_id(), key, cx);
        assert_eq!(value(KEY_RDP_IDENTITY), "shared");
        assert_eq!(value(KEY_VNC_IDENTITY), "shared");
        assert_eq!(shell.read(cx).vault_runtime.as_ref().unwrap().payload().identities.len(), 1);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn host_device_os_override_and_network_mode_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| cx.set_reduce_motion(true));
    fixture(
        &mut ui,
        &shell,
        json!({
            "os":"windows", "distro":"ubuntu", "manualDistro":"macos", "distroMode":"manual"
        }),
    );
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload
                .group_configs
                .iter_mut()
                .find(|group| group.path == "Ops")
                .unwrap()
                .device_type = Some("network".into());
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside("target", w, cx);
        })
    });
    frame(&mut ui);
    scroll_click(&mut ui, "host-os-toggle");
    assert!(ui.debug_bounds("host-os-current-windows").is_some());
    assert!(ui.debug_bounds("host-network-warning").is_some());
    assert!(ui.debug_bounds("host-network-inherited").is_some());
    scroll_click(&mut ui, "host-os-selection");
    click(&mut ui, "host-os-selection-list-option-0");
    assert!(ui.debug_bounds("host-os-current-unknown").is_some());
    scroll_click(&mut ui, "host-aside-device-type");
    assert!(ui.debug_bounds("host-os-current-linux").is_some());
    let host = save_reopen(&mut ui, &shell);
    assert_eq!(host.os_override.as_deref(), Some("auto"));
    assert_eq!(host.device_type.as_deref(), Some("general"));
    assert_eq!(netcatty_domain::host_tree::resolve_host_os(&host), "linux");
    scroll_click(&mut ui, "host-network-reset");
    assert!(ui.debug_bounds("host-network-warning").is_some());
    scroll_click(&mut ui, "host-os-toggle");
    scroll_click(&mut ui, "host-os-selection");
    click(&mut ui, "host-os-selection-list-option-3");
    let host = save_reopen(&mut ui, &shell);
    assert_eq!(host.os_override.as_deref(), Some("macos"));
    assert_eq!(host.os, "macos");
    assert_eq!(host.device_type, None);
    assert_eq!(host.distro.as_deref(), Some("ubuntu"));
    assert_eq!(netcatty_domain::host_tree::resolve_host_os(&host), "macos");
    scroll_click(&mut ui, "host-os-toggle");
    assert!(ui.debug_bounds("host-os-current-macos").is_some());
    assert!(ui.debug_bounds("host-network-inherited").is_some());
}

#[::core::prelude::v1::test]
fn host_device_telnet_exposes_system_only_and_preserves_ssh_network_flag() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| cx.set_reduce_motion(true));
    fixture(
        &mut ui,
        &shell,
        json!({"protocol":"telnet","port":23,"deviceType":"network"}),
    );
    scroll_click(&mut ui, "host-os-toggle");
    assert!(ui.debug_bounds("host-aside-device-type").is_none());
    scroll_click(&mut ui, "host-os-selection");
    click(&mut ui, "host-os-selection-list-option-4");
    let host = save_reopen(&mut ui, &shell);
    assert_eq!(host.os_override.as_deref(), Some("freebsd"));
    assert_eq!(host.device_type.as_deref(), Some("network"));
    assert_eq!(
        netcatty_domain::host_tree::resolve_host_os(&host),
        "freebsd"
    );
}

fn pick_backspace(ui: &mut VisualTestContext, ctrl_h: bool) {
    scroll_click(ui, "host-aside-backspace-mode");
    click(
        ui,
        if ctrl_h {
            "host-aside-backspace-mode-list-option-1"
        } else {
            "host-aside-backspace-mode-list-option-0"
        },
    );
}

#[::core::prelude::v1::test]
fn host_backspace_inherits_del_override_ctrl_h_and_use_group_reach_session() {
    use netcatty_terminal::{RecordingByteSink, TerminalConfig, TerminalSessionEntity};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload
                .group_configs
                .iter_mut()
                .find(|g| g.path == "Ops")
                .unwrap()
                .backspace_behavior = Some("ctrl-h".into());
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside("target", w, cx);
        })
    });
    frame(&mut ui);
    let assert_session = |ui: &mut VisualTestContext, expected: bool| {
        ui.update(|_, cx| {
            let resolved = shell
                .read(cx)
                .resolved_session_host("test", "target")
                .unwrap();
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "test",
                    "Test",
                    "Test",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |session, _| {
                NetcattyShell::apply_terminal_device_profile(session, Some(&resolved))
            });
            assert_eq!(session.read(cx).ctrl_h_backspace, expected);
        });
    };
    assert!(ui.debug_bounds("host-backspace-current-ctrl-h").is_some());
    assert!(ui.debug_bounds("host-backspace-inherited").is_some());
    pick_backspace(&mut ui, true);
    assert!(save_reopen(&mut ui, &shell).backspace_behavior.is_none());
    assert_session(&mut ui, true);
    pick_backspace(&mut ui, false);
    assert_eq!(
        save_reopen(&mut ui, &shell).backspace_behavior.as_deref(),
        Some("default")
    );
    assert!(ui.debug_bounds("host-backspace-current-default").is_some());
    assert!(ui.debug_bounds("host-backspace-reset").is_some());
    assert_session(&mut ui, false);
    pick_backspace(&mut ui, true);
    assert_eq!(
        save_reopen(&mut ui, &shell).backspace_behavior.as_deref(),
        Some("ctrl-h")
    );
    assert_session(&mut ui, true);
    scroll_click(&mut ui, "host-backspace-reset");
    assert!(save_reopen(&mut ui, &shell).backspace_behavior.is_none());
    assert!(ui.debug_bounds("host-backspace-inherited").is_some());
    assert_session(&mut ui, true);
    ui.update(|_, cx| shell.update(cx, |s, _| s.aside_group.clear()));
    frame(&mut ui);
    assert!(ui.debug_bounds("host-backspace-current-default").is_some());
    assert!(ui.debug_bounds("host-backspace-inherited").is_none());
    assert!(save_reopen(&mut ui, &shell).backspace_behavior.is_none());
    assert_session(&mut ui, false);
}

#[::core::prelude::v1::test]
fn host_backspace_without_group_value_preserves_stored_del_and_clears_on_default() {
    for protocol in ["ssh", "telnet"] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = offline_window(root.path());
        fixture(
            &mut ui,
            &shell,
            json!({"protocol":protocol,"backspaceBehavior":"default"}),
        );
        assert!(ui.debug_bounds("host-backspace-reset").is_none());
        assert_eq!(
            save_reopen(&mut ui, &shell).backspace_behavior.as_deref(),
            Some("default")
        );
        pick_backspace(&mut ui, true);
        assert_eq!(
            save_reopen(&mut ui, &shell).backspace_behavior.as_deref(),
            Some("ctrl-h")
        );
        pick_backspace(&mut ui, false);
        assert!(save_reopen(&mut ui, &shell).backspace_behavior.is_none());
    }
}

#[::core::prelude::v1::test]
fn host_external_editor_override_round_trips_and_reaches_resolved_ssh() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    let check = |ui: &mut VisualTestContext, expected: Option<bool>| {
        let host = save_reopen(ui, &shell);
        assert_eq!(host.external_editor_shell_integration, expected);
        let raw = serde_json::to_value(host).unwrap();
        assert_eq!(
            raw.get("externalEditorShellIntegration").cloned(),
            expected.map(serde_json::Value::Bool)
        );
        let resolved = ui.read(|cx| {
            shell
                .read(cx)
                .resolved_session_host("test", "target")
                .unwrap()
        });
        assert_eq!(resolved.external_editor_shell_integration, expected);
    };
    assert!(ui.debug_bounds("host-editor-default-disabled").is_some());
    check(&mut ui, None);
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|settings| {
                    settings.extras.insert(
                        "externalEditor".into(),
                        json!({"autoSetupShellIntegration":true,"terminalRequestsEnabled":false}),
                    );
                })
                .unwrap();
        })
    });
    frame(&mut ui);
    assert!(ui.debug_bounds("host-editor-default-enabled").is_some());
    check(&mut ui, None);
    for (key, marker, value) in [
        (
            "host-external-editor-list-option-2",
            "host-editor-override-disabled",
            Some(false),
        ),
        (
            "host-external-editor-list-option-1",
            "host-editor-override-enabled",
            Some(true),
        ),
        (
            "host-external-editor-list-option-0",
            "host-editor-default-enabled",
            None,
        ),
    ] {
        scroll_click(&mut ui, "host-external-editor");
        click(&mut ui, key);
        check(&mut ui, value);
        assert!(ui.debug_bounds(marker).is_some());
    }
    ui.read(|cx| {
        let editor = &shell
            .read(cx)
            .settings_runtime
            .as_ref()
            .unwrap()
            .settings()
            .extras["externalEditor"];
        assert_eq!(editor["terminalRequestsEnabled"], false);
        assert_eq!(editor["autoSetupShellIntegration"], true);
    });
}

#[::core::prelude::v1::test]
fn host_external_editor_malformed_value_inherits_and_hidden_protocol_retains_override() {
    for bad in [json!(null), json!("true"), json!(1)] {
        let host:Host = serde_json::from_value(json!({"id":"bad","label":"bad","hostname":"bad.invalid","externalEditorShellIntegration":bad})).unwrap();
        assert_eq!(host.external_editor_shell_integration, None);
        assert!(serde_json::to_value(host)
            .unwrap()
            .get("externalEditorShellIntegration")
            .is_none());
    }
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(
        &mut ui,
        &shell,
        json!({"protocol":"telnet","externalEditorShellIntegration":true}),
    );
    assert!(ui.debug_bounds("host-external-editor").is_none());
    let host = save_reopen(&mut ui, &shell);
    assert_eq!(host.external_editor_shell_integration, Some(true));
}

#[path = "sftp_options_tests.rs"]
mod sftp_options_tests;

#[::core::prelude::v1::test]
fn host_proxy_summary_clears_inline_override_and_restores_group_without_copying() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({
        "proxyConfig":{"type":"socks5","host":"manual.invalid","port":1080}
    }));
    assert!(ui.debug_bounds("host-proxy-summary-local").is_some());
    scroll_click(&mut ui, "host-aside-clear-proxy");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-aside-clear-proxy").is_none());
    assert!(ui.debug_bounds("host-proxy-summary-inherited").is_some());
    ui.update(|w, cx| {
        let owner = w.window_handle().window_id();
        assert_eq!(UiInputRegistry::value(owner, KEY_SUB_PROXY_HOST, cx), "proxy.invalid");
        assert_eq!(UiInputRegistry::value(owner, KEY_SUB_PROXY_PORT, cx), "8080");
        assert_eq!(HostAsideInteractiveState::snapshot(owner, cx).inherited_proxy_identity.as_deref(), Some("shared"));
    });
    let saved = save_reopen(&mut ui, &shell);
    assert!(saved.direct_proxy.is_none() && saved.proxy_config.is_none() && saved.proxy_profile_id.is_none());
    assert!(ui.debug_bounds("host-proxy-summary-inherited").is_some());
    scroll_click(&mut ui, "host-aside-open-proxy");
    assert!(ui.debug_bounds("host-proxy-remove").is_none());
    assert!(ui.debug_bounds("host-proxy-source").is_some());
}

#[::core::prelude::v1::test]
fn host_proxy_summary_direct_can_be_removed_without_opening_the_subpanel() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({"directProxy":true}));
    scroll_click(&mut ui, "host-aside-clear-proxy");
    frame(&mut ui);
    assert!(ui.debug_bounds("host-proxy-summary-inherited").is_some());
    let saved = save_reopen(&mut ui, &shell);
    assert!(saved.direct_proxy.is_none() && saved.proxy_config.is_none());
}

#[::core::prelude::v1::test]
fn host_startup_command_telnet_shares_ssh_run_mode_order_and_preserves_whitespace() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({"protocol":"telnet"}));
    assert!(ui.debug_bounds("host-aside-open-proxy").is_some());
    assert!(ui.debug_bounds("host-aside-open-jump-hosts").is_none());
    let command = " echo ready\n  echo next ";
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_HOST_STARTUP_CMD, command, w, cx);
    });
    scroll_click(&mut ui, "host-aside-multiline-run");
    click(&mut ui, "host-aside-multiline-run-list-option-1");
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.startup_command.as_deref(), Some(command));
    assert_eq!(saved.startup_command_run_mode, Some(MultiLineRunMode::Paste));
    scroll_click(&mut ui, "host-aside-multiline-run");
    click(&mut ui, "host-aside-multiline-run-list-option-0");
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.startup_command.as_deref(), Some(command));
    assert!(saved.startup_command_run_mode.is_none());
}

#[path = "roaming_tests.rs"]
mod roaming_tests;

#[::core::prelude::v1::test]
fn host_inheritance_jump_search_matches_visible_fields_and_caps_viewport() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    ui.update(|w, cx| {
        HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |s| {
            let west = s.host_choices.iter().find(|h| h.id == "west").unwrap().clone();
            for i in 0..4 {
                let mut choice = west.clone();
                choice.id = format!("opaque-{i}");
                choice.label = format!("Gateway {i}");
                choice.hostname = format!("bastion{i}.invalid");
                s.host_choices.push(choice);
            }
        });
    });
    scroll_click(&mut ui, "host-aside-open-jump-hosts");
    for (query, height) in [
        ("   ", Some(256.)),
        ("opaque-0", None),
        (" gateway", None),
        ("GATEWAY ", Some(208.)),
        ("BASTION0.", Some(52.)),
    ] {
        ui.update(|w, cx| UiInputRegistry::set_value(KEY_SUB_JUMP_NEW, query, w, cx));
        frame(&mut ui);
        assert_eq!(
            ui.debug_bounds("jump-host-candidates").map(|b| b.size.height),
            height.map(px),
            "query {query:?}"
        );
    }
    click(&mut ui, "jump-quick-opaque-0");
    ui.update(|w, cx| {
        let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
        assert_eq!(draft.jump_hops, ["east", "opaque-0"]);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inheritance_proxy_port_alone_can_be_saved_or_reset_before_closing() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({}));
    for reset in [true, false] {
        scroll_click(&mut ui, "host-aside-open-proxy");
        assert!(ui.debug_bounds("host-proxy-remove").is_none());
        ui.update(|w, cx| {
            let input = UiInputRegistry::input(w.window_handle().window_id(), KEY_SUB_PROXY_PORT, cx).unwrap();
            w.focus(&input.read(cx).focus_handle(cx), cx);
        });
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.simulate_input("3128");
        frame(&mut ui);
        assert!(ui.debug_bounds("host-proxy-remove").is_some());
        click(&mut ui, "host-proxy-save");
        frame(&mut ui);
        assert!(ui.debug_bounds("host-proxy-summary-local").is_some());
        if reset {
            scroll_click(&mut ui, "host-aside-clear-proxy");
            frame(&mut ui);
            assert!(ui.debug_bounds("host-proxy-summary-inherited").is_some());
            assert!(save_reopen(&mut ui, &shell).proxy_config.is_none());
        } else {
            let proxy = save_reopen(&mut ui, &shell).proxy_config.unwrap();
            assert_eq!(proxy.port, 3128);
            assert_eq!(proxy.host, "proxy.invalid");
            assert_eq!(proxy.identity_id.as_deref(), Some("shared"));
            assert!(proxy.password.is_none() && proxy.username.is_none());
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn host_group_login_preview_respects_unsaved_credentials() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    fixture(&mut ui, &shell, json!({"username":"root"}));
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut payload = vault.payload().clone();
        payload.group_configs.push(serde_json::from_value(json!({
            "path":"Team", "identityId":"shared"
        })).unwrap());
        vault.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        s.aside_username_input.update(cx, |field, cx| field.set_value("manual", w, cx));
    }));
    let select = |ui: &mut VisualTestContext, group: &str| {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectAsideGroup(group.into()), w, cx);
        }));
        frame(ui);
        ui.update(|w, cx| HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx))
    };
    let manual = select(&mut ui, "Team");
    assert!(manual.selected_identity_id.is_none());
    assert_eq!(manual.effective_login_username, "manual");
    select(&mut ui, "Ops");
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.aside_username_input.update(cx, |field, cx| field.set_value("root", w, cx));
    }));
    assert_eq!(select(&mut ui, "Team").selected_identity_id.as_deref(), Some("shared"));
    select(&mut ui, "Ops");
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.aside_password_input.update(cx, |field, cx| field.set_value("fixture-only", w, cx));
    }));
    assert!(select(&mut ui, "Team").selected_identity_id.is_none());
    let saved = save_reopen(&mut ui, &shell);
    assert_eq!(saved.group.as_deref(), Some("Team"));
    assert!(saved.identity_id.is_none());
    assert!(netcatty_domain::ssh_auth::has_direct_password(&saved));
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inheritance_context_target_seeds_fields_before_preview_and_preserves_missing_profile() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut payload = vault.payload().clone();
        payload.custom_groups = vec!["Ops".into(), "Ops/Edge".into(), "Empty".into()];
        payload.group_configs.push(serde_json::from_value(json!({
            "path": "Ops", "username": "relay", "port": 2201, "proxyProfileId": "gone"
        })).unwrap());
        vault.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        s.vault_selected_group_path = Some("Empty".into());
        s.handle_vault_action(VaultAction::NewHostInGroup("Ops/Edge".into()), w, cx);
        assert_eq!(s.aside_group, "Ops/Edge");
        assert!(s.aside_username_input.read(cx).value().is_empty());
        assert!(s.aside_port_input.read(cx).value().is_empty());
        let preview = HostAsideInteractiveState::snapshot(s.input_owner, cx);
        assert_eq!(preview.proxy_kind, "Inherit");
        assert_eq!(preview.inherited_proxy_kind, Some("Profile"));
        assert_eq!(preview.inherited_proxy_profile.as_deref(), Some("gone"));
        s.aside_hostname_input.update(cx, |field, cx| field.set_value("edge.invalid", w, cx));
        let host = s.host_form_value(cx).unwrap();
        assert_eq!(host.group.as_deref(), Some("Ops/Edge"));
        assert!(host.username.is_empty());
        assert_eq!(host.port, None);
        assert_eq!(host.proxy_profile_id, None);
        let resolved = netcatty_domain::host_tree::resolve_effective_host(
            &host, &s.vault_runtime.as_ref().unwrap().payload().group_configs, None,
        );
        assert_eq!(resolved.host.username, "relay");
        assert_eq!(resolved.host.port, Some(2201));

        s.handle_vault_action(VaultAction::CloseAside, w, cx);
        s.vault_selected_group_path = Some("Ops/Edge".into());
        s.handle_vault_action(VaultAction::NewHostInGroup("Empty".into()), w, cx);
        assert_eq!(s.aside_username_input.read(cx).value().as_ref(), "root");
        assert_eq!(s.aside_port_input.read(cx).value().as_ref(), "22");
        let preview = HostAsideInteractiveState::snapshot(s.input_owner, cx);
        assert!(preview.inherited_proxy_profile.is_none());
        assert_eq!(s.vault_selected_group_path.as_deref(), Some("Ops/Edge"));
    }));
    app.quit();
}
