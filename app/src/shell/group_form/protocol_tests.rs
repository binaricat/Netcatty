use super::super::ui_test_support::{click, scroll_click, window};
use super::*;
use crate::chrome::vault::aside::group_protocols::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
fn four_group_protocol_tabs_save_reopen_and_remove_independently() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Team".into(), "Team/Child".into()];
            payload.hosts = vec![Host {
                id: "child".into(),
                label: "Child".into(),
                hostname: "localhost".into(),
                group: Some("Team/Child".into()),
                username: String::new(),
                ..Default::default()
            }];
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-group-edit-Team");
    ui.update(|w, cx| {
        for key in [SSH_PASS, TEL_PASS, VNC_PASS, RDP_PASS] {
            assert!(UiInputRegistry::ensure_masked(key, "", "", w, cx)
                .read(cx)
                .presentation()
                .is_masked());
        }
        let notes = UiInputRegistry::ensure_textarea(KEY_GROUP_NOTES, "", "", w, cx);
        notes.update(cx, |field, cx| {
            field.set_value("first line\nnext line", w, cx)
        });
    });
    for (id, fields) in [
        (
            "group-protocol-ssh",
            vec![
                (KEY_GROUP_PORT, "2222"),
                (KEY_GROUP_USER, "team-ssh"),
                (SSH_PASS, "group-fixture-ssh"),
            ],
        ),
        (
            "group-protocol-rdp",
            vec![
                (RDP_PORT, "3391"),
                (RDP_USER, "team-rdp"),
                (RDP_PASS, "group-fixture-rdp"),
                (RDP_DOMAIN, "LAB"),
                ("group-aside.rdp.resolutionMode", "fixed"),
                ("group-aside.rdp.width", "1440"),
                ("group-aside.rdp.height", "900"),
                ("group-aside.rdp.audioEnabled", "false"),
            ],
        ),
        (
            "group-protocol-vnc",
            vec![
                (VNC_PORT, ":2"),
                (VNC_USER, "team-vnc"),
                (VNC_PASS, "group-fixture-vnc"),
                ("group-aside.vnc.quality", "8"),
                ("group-aside.vnc.scalingMode", "actual"),
            ],
        ),
        (
            "group-protocol-telnet",
            vec![
                (TEL_PORT, "2323"),
                (TEL_USER, "team-telnet"),
                (TEL_PASS, "group-fixture-telnet"),
            ],
        ),
    ] {
        scroll_click(&mut ui, id);
        assert!(ui.debug_bounds("group-protocol-remove").is_none());
        scroll_click(&mut ui, "group-protocol-add");
        ui.update(|w, cx| {
            for (k, v) in fields {
                UiInputRegistry::set_value(k, v, w, cx);
            }
            w.render_frame(cx);
        });
    }
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.vault_aside.is_none());
        let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let team = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Team")
            .unwrap();
        let raw = serde_json::to_string(vault.payload()).unwrap();
        assert!(!raw.contains("group-fixture-"));
        let group = vault.group_for_edit(team).unwrap();
        assert_eq!(group.notes.as_deref(), Some("first line\nnext line"));
        assert!(GroupProtocols::from_config(&group)
            .enabled
            .into_iter()
            .all(|v| v));
        assert_eq!(group.port, Some(2222));
        assert_eq!(group.telnet_port, Some(2323));
        let desktop = [
            (
                group.rdp_config.as_ref().unwrap().identity_id.as_ref(),
                "team-rdp",
                "group-fixture-rdp",
            ),
            (
                group.vnc_config.as_ref().unwrap().identity_id.as_ref(),
                "team-vnc",
                "group-fixture-vnc",
            ),
        ];
        for (id, user, pw) in desktop {
            let identity = vault
                .payload()
                .identities
                .iter()
                .find(|i| Some(&i.id) == id)
                .unwrap();
            assert_eq!(identity.username, user);
            assert!(vault.identity_password(identity).unwrap().as_deref() == Some(pw));
        }
        assert_eq!(group.vnc_config.as_ref().unwrap().port, Some(5902));
        assert_eq!(group.vnc_config.as_ref().unwrap().quality, Some(8));
        assert_eq!(group.rdp_config.as_ref().unwrap().width, Some(1440));
        assert_eq!(
            group.rdp_config.as_ref().unwrap().audio_enabled,
            Some(false)
        );
        let effective = s.resolved_session_host("", "child").unwrap();
        assert_eq!(effective.username, "team-ssh");
        assert!(s.quick_session_password("", "child").as_deref() == Some("group-fixture-ssh"));
        assert_eq!(effective.telnet_username.as_deref(), Some("team-telnet"));
        assert!(effective.telnet_password.as_deref() == Some("group-fixture-telnet"));
        let portable = vault.portable_payload().unwrap();
        assert!(portable.group_configs[0].password.as_deref() == Some("group-fixture-ssh"));
    });
    click(&mut ui, "vault-breadcrumb-all-hosts");
    click(&mut ui, "vault-group-edit-Team");
    ui.update(|window, cx| {
        assert_eq!(
            HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).group_protocols.tab,
            Protocol::Ssh
        )
    });
    scroll_click(&mut ui, "group-protocol-vnc");
    scroll_click(&mut ui, "group-protocol-remove");
    assert!(ui.debug_bounds("group-protocol-add").is_some());
    click(&mut ui, "group-details-save-btn");
    click(&mut ui, "vault-breadcrumb-all-hosts");
    click(&mut ui, "vault-group-edit-Team");
    ui.update(|window, cx| {
        assert_eq!(
            HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
                .group_protocols
                .enabled,
            [true, true, false, true]
        );
        let p = shell.read(cx).vault_runtime.as_ref().unwrap().payload();
        assert_eq!(
            p.identities.len(),
            2,
            "removing a protocol preserves its saved identity"
        );
        assert!(p.group_configs[0].vnc_config.is_none());
    });
    app.quit();
}

fn wait(
    ui: &mut VisualTestContext,
    description: &str,
    mut condition: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if condition(ui) {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "{description}"
        );
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[::core::prelude::v1::test]
fn saved_telnet_group_account_reaches_interactive_loopback_login() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let password = uuid::Uuid::new_v4().to_string();
    let expected = password.clone();
    let (result, received) = std::sync::mpsc::channel();
    let srv = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        for (prompt, reply) in [
            ("login: ", "team-telnet"),
            ("\r\nPassword: ", expected.as_str()),
        ] {
            socket.write_all(prompt.as_bytes()).unwrap();
            let mut current = vec![];
            loop {
                let mut bytes = [0; 128];
                let n = socket.read(&mut bytes).unwrap();
                assert!(n > 0);
                current.extend_from_slice(&bytes[..n]);
                if current.windows(reply.len()).any(|v| v == reply.as_bytes()) {
                    break;
                }
            }
        }
        socket.write_all(b"\r\nGroup account accepted\r\n").unwrap();
        result.send(()).unwrap();
    });
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Office".into(), "Office/Child".into()];
            payload.hosts = vec![Host {
                id: "telnet-child".into(),
                label: "Team Telnet".into(),
                hostname: "127.0.0.1".into(),
                username: String::new(),
                protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)),
                group: Some("Office/Child".into()),
                ..Default::default()
            }];
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
            s.open_group_form("Office", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-protocol-telnet");
    scroll_click(&mut ui, "group-protocol-add");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(TEL_PORT, &port.to_string(), w, cx);
        UiInputRegistry::set_value(TEL_USER, "team-telnet", w, cx);
        UiInputRegistry::set_value(TEL_PASS, &password, w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.vault_aside.is_none());
            s.vault_runtime = Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
            s.handle_vault_action(VaultAction::ActivateHost("telnet-child".into()), w, cx);
        })
    });
    wait(
        &mut ui,
        "loopback server received the inherited Telnet credentials",
        |_| received.try_recv().is_ok(),
    );
    srv.join().unwrap();
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires isolated XRDP and TigerVNC fixtures"]
fn group_desktop_form_identities_open_each_real_remote_desktop() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.custom_groups = vec!["Office".into(), "Office/Child".into()];
            p.hosts = [
                ("rdp", BuiltInHostProtocol::Rdp),
                ("vnc", BuiltInHostProtocol::Vnc),
            ]
            .into_iter()
            .map(|(id, proto)| Host {
                id: id.into(),
                label: id.into(),
                hostname: "127.0.0.1".into(),
                username: String::new(),
                protocol: Some(Stored::BuiltIn(proto)),
                group: Some("Office/Child".into()),
                ..Default::default()
            })
            .collect();
            vault.replace_payload(p).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
            s.open_group_form("Office", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    for (tab, port, user, pw, port_env, pw_env) in [
        (
            "group-protocol-rdp",
            RDP_PORT,
            RDP_USER,
            RDP_PASS,
            "NETCATTY_RDP_TEST_PORT",
            "NETCATTY_RDP_TEST_PASSWORD",
        ),
        (
            "group-protocol-vnc",
            VNC_PORT,
            VNC_USER,
            VNC_PASS,
            "NETCATTY_VNC_TEST_PORT",
            "NETCATTY_VNC_TEST_PASSWORD",
        ),
    ] {
        scroll_click(&mut ui, tab);
        scroll_click(&mut ui, "group-protocol-add");
        ui.update(|w, cx| {
            let number = std::env::var(port_env).unwrap_or_else(|_| {
                if port == RDP_PORT {
                    "13389".into()
                } else {
                    "15900".into()
                }
            });
            let account = if port == RDP_PORT {
                std::env::var("NETCATTY_RDP_TEST_USER").unwrap_or_else(|_| "rdpfixture".into())
            } else {
                "vnconly".into()
            };
            UiInputRegistry::set_value(port, &number, w, cx);
            UiInputRegistry::set_value(user, &account, w, cx);
            UiInputRegistry::set_value(pw, &std::env::var(pw_env).unwrap(), w, cx);
            if port == RDP_PORT {
                UiInputRegistry::set_value("group-aside.rdp.securityMode", "tls", w, cx);
            }
            w.render_frame(cx);
        });
    }
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            assert!(s.vault_aside.is_none());
            let vault = s.vault_runtime.as_ref().unwrap();
            let identities = &s.vault_subpages.keychain.identities;
            assert_eq!(identities.len(), 2);
            for label in ["Office RDP", "Office VNC"] {
                let identity = identities.iter().find(|identity| identity.label == label).unwrap();
                assert!(vault.payload().identities.iter().any(|saved| saved.id == identity.id));
            }
            s.vault_runtime = Some(vault.reopen().unwrap());
        })
    });
    for id in ["rdp", "vnc"] {
        let tab = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::ActivateHost(id.into()), w, cx);
                s.active_tab_id.clone()
            })
        });
        if id == "rdp" {
            wait(&mut ui, "server certificate shown", |ui| {
                ui.debug_bounds("rd-cert-accept-once").is_some()
            });
            click(&mut ui, "rd-cert-accept-once");
        }
        wait(
            &mut ui,
            "group credential accepted and real desktop frame delivered",
            |ui| {
                ui.update(|_, cx| {
                    let snap = shell.read(cx).rdp_vnc_controller.snapshot(&tab);
                    if let Some(error) = snap.as_ref().and_then(|s| s.last_error.as_ref()) {
                        panic!("desktop {id} failed: {error}");
                    }
                    snap.as_ref().is_some_and(|s| {
                        s.render_image.is_some()
                            && s.connection_log.iter().any(|s| s == "Desktop ready")
                    })
                })
            },
        );
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_remote_desktop_action(RemoteDesktopAction::Disconnect, cx)
            })
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn group_key_picker_toggles_and_uses_or_cancels_native_file_selection() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let selected = root.path().join("test key");
    std::fs::write(&selected, b"ordinary fixture path").unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group("Keys").unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
            s.open_group_form("Keys", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-protocol-add");
    scroll_click(&mut ui, "group-aside.ssh.auth");
    assert!(ui
        .debug_bounds("group-aside.ssh.auth-list-option-2")
        .is_some());
    scroll_click(&mut ui, "group-aside.ssh.auth");
    assert!(ui
        .debug_bounds("group-aside.ssh.auth-list-option-2")
        .is_none());
    scroll_click(&mut ui, "group-aside.ssh.auth");
    scroll_click(&mut ui, "group-aside.ssh.auth-list-option-2");
    scroll_click(&mut ui, "group-ssh-path-browse");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-ssh-path-browse");
    app.simulate_path_prompt_response(|_| Some(vec![selected.clone()]));
    wait(&mut ui, "selected file was added", |ui| {
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_PATHS, cx).contains("test key"))
    });
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let group = &shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap()
            .payload()
            .group_configs[0]
            .clone();
        assert_eq!(group.auth_method, Some(HostAuthMethod::Key));
        assert_eq!(
            group.identity_file_paths,
            Some(vec![selected.to_string_lossy().into_owned()])
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_identity_suggestion_filters_by_domain_and_limits_password_protocols() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();let mut data=vault.payload().clone();
        data.custom_groups=vec!["Root".into(),"Root/Child".into()];
        data.identities=serde_json::from_value(serde_json::json!([
            {"id":"desktop-id","label":"Front Desk","username":"operator","domain":"LAB","authMethod":"password","password":"fixture","created":1},
            {"id":"key-only","label":"LAB Key","username":"ssh-user","authMethod":"key","created":2}
        ])).unwrap();
        data.group_configs=serde_json::from_value(serde_json::json!([{"path":"Root","rdpConfig":{"identityId":"desktop-id"}}])).unwrap();
        vault.replace_payload(data).unwrap();s.groups=vault.to_ui_host_groups();s.set_active_tab_id(VAULT_TAB_ID.into());s.vault_view_mode=VaultViewMode::Grid;
        s.open_group_form("Root/Child",w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-protocol-telnet");
    scroll_click(&mut ui, "group-protocol-add");
    scroll_click(&mut ui, "group-aside.telnet.user-suggest-chevron");
    ui.simulate_input("\u{feff}lab");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("group-aside.telnet.user-suggest-opt-0")
        .is_some());
    assert!(ui
        .debug_bounds("group-aside.telnet.user-suggest-opt-1")
        .is_none());
    let row = ui.debug_bounds("group-aside.telnet.user-suggest-opt-0").unwrap();
    assert_eq!(row.size.height, gpui_kit::px(56.));
    ui.simulate_mouse_down(row.center(), gpui_kit::MouseButton::Left, Default::default());
    ui.update(|window, cx| assert_eq!(UiInputRegistry::value(window.window_handle().window_id(), TEL_ID, cx), "desktop-id"));
    ui.simulate_mouse_up(row.center(), gpui_kit::MouseButton::Left, Default::default());
    scroll_click(&mut ui, "group-protocol-rdp");
    scroll_click(&mut ui, "group-protocol-add");
    assert!(
        ui.debug_bounds("group-aside.rdp.user-suggest-trigger")
            .is_none(),
        "parent identity is visible"
    );
    scroll_click(&mut ui, "group-aside.rdp.identity");
    scroll_click(&mut ui, "group-aside.rdp.identity-list-option-1");
    assert!(
        ui.debug_bounds("group-aside.rdp.user-suggest-trigger")
            .is_some(),
        "manual login overrides the parent"
    );
    click(&mut ui, "group-details-save-btn");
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
            .find(|g| g.path == "Root/Child")
            .unwrap();
        assert_eq!(g.telnet_identity_id.as_deref(), Some("desktop-id"));
        assert_eq!(
            g.rdp_config.as_ref().unwrap().identity_id.as_deref(),
            Some("")
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_desktop_passwords_use_inherited_names_and_strip_imported_fields() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Team".into(), "Team/Child".into()];
            data.group_configs = serde_json::from_value(serde_json::json!([
                {"path":"Team",
                 "rdpConfig":{"enabled":true,"username":" operator ","domain":"LAB"},
                 "vncConfig":{"enabled":true,"username":" viewer "}},
                {"path":"Team/Child",
                 "rdpConfig":{"enabled":true,"username":"","domain":"","password":"old",
                              "sharedFolders":["/local"],"port":3390},
                 "vncConfig":{"enabled":true,"username":"","password":"old","port":5901}}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.open_group_form("Team/Child", w, cx);
            for key in [RDP_PASS, VNC_PASS] {
                UiInputRegistry::set_value(key, "fixture", w, cx);
            }
            s.save_group_form(cx).unwrap();
        });
    });
    ui.update(|_, cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let data = vault.payload();
        let child = data.group_configs.iter().find(|g| g.path == "Team/Child").unwrap();
        let rdp = child.rdp_config.as_ref().unwrap();
        let vnc = child.vnc_config.as_ref().unwrap();
        assert_eq!(rdp.port, Some(3390));
        assert_eq!(vnc.port, Some(5901));
        assert!(rdp.extras.is_empty() && vnc.extras.is_empty());
        for (id, username, domain) in [
            (&rdp.identity_id, "operator", Some("LAB")),
            (&vnc.identity_id, "viewer", None),
        ] {
            let identity = data.identities.iter().find(|i| Some(&i.id) == id.as_ref()).unwrap();
            assert_eq!(identity.username, username);
            assert_eq!(identity.domain.as_deref(), domain);
            assert!(vault.identity_password(identity).unwrap().as_deref() == Some("fixture"));
        }
    });
    app.quit();
}
