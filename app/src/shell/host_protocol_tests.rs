use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
#[::core::prelude::v1::test]
fn host_menu_copies_real_saved_fields_and_respects_protocol() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        data.hosts = vec![
            Host { id: "ssh".into(), label: "SSH".into(), hostname: "2001:db8::1".into(), port: Some(222), username: " alice ".into(), password: Some("fixture-ssh".into()), ..Default::default() },
            Host { id: "tel".into(), label: "Tel".into(), hostname: "tel.example".into(), protocol: Some(stored(HostProtocol::Telnet)), username: "fallback".into(), password: Some("fixture-host".into()), telnet_username: Some("operator".into()), telnet_password: Some("fixture-tel".into()), ..Default::default() },
            Host { id: "local".into(), label: "Local".into(), protocol: Some(stored(HostProtocol::Local)), ..Default::default() },
            Host { id: "vnc".into(), label: "VNC".into(), hostname: "vnc.example".into(), protocol: Some(stored(HostProtocol::Vnc)), ..Default::default() },
        ];
        vault.replace_payload(data).unwrap();
        s.ungrouped_hosts = vault.to_ui_host_groups().into_iter().find(|g|g.path.is_empty()).unwrap().hosts;
        s.groups.clear();
        s.set_active_tab_id(VAULT_TAB_ID.into());
        s.vault_view_mode = VaultViewMode::Grid;
    }));
    let open = |ui: &mut VisualTestContext, selector| {
        ui.update(|w, cx| w.render_frame(cx));
        let position = ui.debug_bounds(selector).expect("host card").center();
        ui.simulate_event(MouseMoveEvent {position, ..Default::default()});
        ui.simulate_event(MouseDownEvent {button:MouseButton::Right, position, click_count:1, ..Default::default()});
        ui.simulate_event(MouseUpEvent {button:MouseButton::Right, position, click_count:1, ..Default::default()});
        ui.update(|w,cx|w.render_frame(cx));
    };
    let clipboard = |ui: &mut VisualTestContext| ui.update(|_,cx|cx.read_from_clipboard().and_then(|i|i.text()));
    // A standard host menu can overflow a short window even without extensions.
    ui.simulate_resize(size(px(1050.), px(300.)));
    open(&mut ui, "vault-host-card-ssh");
    ui.simulate_keystrokes("end");
    ui.update(|w, cx| w.render_frame(cx));
    let menu = ui.debug_bounds("host-context-menu").unwrap();
    let delete = ui.debug_bounds("host-ctx-del").unwrap();
    assert!(menu.size.height <= px(252.));
    assert!(menu.contains(&delete.center()));
    ui.simulate_keystrokes("escape");
    ui.simulate_resize(size(px(1050.), px(800.)));
    open(&mut ui, "vault-host-card-ssh");
    let connect = ui.debug_bounds("host-ctx-connect").unwrap();
    let sftp = ui.debug_bounds("host-ctx-sftp").unwrap();
    assert_eq!(connect.size.height, px(32.));
    assert_eq!(connect.bottom(), sftp.top());
    assert!(ui.debug_bounds("host-ctx-browser").is_some());
    click(&mut ui, "host-ctx-copy-address");
    assert_eq!(clipboard(&mut ui).as_deref(), Some("2001:db8::1"));
    open(&mut ui, "vault-host-card-ssh");
    click(&mut ui, "host-ctx-copy-credentials");
    assert_eq!(clipboard(&mut ui).as_deref(), Some("host: [2001:db8::1]:222\nusername: alice\npassword: fixture-ssh"));
    open(&mut ui, "vault-host-card-tel");
    assert!(ui.debug_bounds("host-ctx-browser").is_none());
    click(&mut ui, "host-ctx-copy-credentials");
    let tel = "host: tel.example\nusername: operator\npassword: fixture-tel";
    assert_eq!(clipboard(&mut ui).as_deref(), Some(tel));
    open(&mut ui,"vault-host-card-local");
    app.background_executor.allow_parking();
    click(&mut ui,"host-ctx-browser");
    ui.update(|w,cx| {
        w.render_frame(cx);
        shell.update(cx,|s,cx|{
            let tab = s.active_tab_id.clone();
            assert_ne!(tab, VAULT_TAB_ID);
            assert_eq!(s.active_work_tab().unwrap().host_id.as_deref(), Some("local"));
            let owner = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            assert!(s.workspace_controller.sessions.get_session(&owner).is_some());
            assert!(s.side_panel_state.has_tool(SidePanelTool::HostBrowser));
            s.side_panel_state.apply(SidePanelAction::ClosePanel);
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.open_vault_browser("local", w, cx);
            assert_eq!(s.active_tab_id, tab);
            assert_eq!(s.workspace_controller.focused_session_id(&tab, cx), Some(owner));
            assert!(s.forwarded_browser_tab().is_none());
            s.close_tab(&tab, cx);
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
        });
    });
    open(&mut ui, "vault-host-card-vnc");
    assert!(ui.debug_bounds("host-ctx-browser").is_none());
    assert!(ui.debug_bounds("host-ctx-sftp").is_none());
    assert!(ui.debug_bounds("host-ctx-vnc").is_none());
    assert!(ui.debug_bounds("host-ctx-system-vnc").is_some());
    click(&mut ui,"host-ctx-copy-credentials");
    assert_eq!(clipboard(&mut ui).as_deref(), Some(tel));
    open(&mut ui, "vault-host-card-vnc");
    click(&mut ui,"host-ctx-del");
    assert!(ui.update(|_,cx|shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap().find_domain_host("vnc").is_some()));
    click(&mut ui,"vault-delete-confirm-dialog-cancel");
    assert!(ui.debug_bounds("vault-host-card-vnc").is_some());
    open(&mut ui, "vault-host-card-vnc");
    click(&mut ui,"host-ctx-del");
    click(&mut ui,"vault-delete-confirm-dialog-confirm");
    assert!(ui.debug_bounds("vault-host-card-vnc").is_none());
    assert!(ui.update(|_,cx|shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap().find_domain_host("vnc").is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn number_binding_respects_live_scheme_and_only_shows_hints_while_held() {
    use crate::shell::ui_test_support::scroll_click;
    let root=tempfile::tempdir().unwrap();
    let (app,shell,mut ui)=window(root.path());
    let settings=ui.update(|w,cx|shell.update(cx,|s,cx|{
        s.tabs.push(WorkTabItem {
            id: "badge-session".into(), title: "Lab".into(), kind: WorkTabKind::Ssh,
            distro: Some("debian".into()), host_id: None, address: None,
            status: SessionStatus::Disconnected,
        });
        s.select_tab(VAULT_TAB_ID.into(),w,cx);s.open_settings(w,cx);s.settings_window(cx).unwrap()
    }));
    let mut panel=VisualTestContext::from_window(settings,&app);
    panel.update(|w,cx|w.render_frame(cx));
    click(&mut panel,"settings-tab-shortcuts");
    if !SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap().settings().show_tab_number_badges {
        scroll_click(&mut panel,"shortcuts-show-badges");
    }
    let shortcut=if cfg!(target_os="macos"){"cmd-2"}else{"ctrl-2"};
    ui.update(|w,cx|{shell.read(cx).focus_handle.clone().focus(w,cx);w.render_frame(cx);});
    assert!(ui.debug_bounds("tab-shortcut-2").is_none());
    let modifiers=Modifiers{platform:cfg!(target_os="macos"),control:!cfg!(target_os="macos"),..Default::default()};
    ui.simulate_event(ModifiersChangedEvent{modifiers,capslock:Default::default()});
    ui.update(|w,cx|w.render_frame(cx));
    // The 14px folder and 16px distro icon must share a badge center.
    let folder = ui.debug_bounds("tab-shortcut-2").unwrap();
    let session = ui.debug_bounds("tab-shortcut-3").unwrap();
    assert_eq!(folder.center().y, session.center().y);
    ui.simulate_event(ModifiersChangedEvent{modifiers:Default::default(),capslock:Default::default()});
    ui.update(|w,cx|w.render_frame(cx));
    assert!(ui.debug_bounds("tab-shortcut-2").is_none());
    ui.simulate_keystrokes(shortcut);
    assert_eq!(ui.update(|_,cx|shell.read(cx).active_tab_id.clone()),SFTP_TAB_ID);
    app.quit();
}

#[::core::prelude::v1::test]
fn settings_window_changes_current_host_list_and_activation() {
    use crate::chrome::vault::VaultListItem;
    use crate::shell::ui_test_support::scroll_click;
    use netcatty_domain::models::Host;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    let settings_window = main.update(|w, cx| shell.update(cx, |s, cx| {
        let v = s.vault_runtime.as_mut().unwrap();
        let mut payload = v.payload().clone();
        let recent = Host {
            id: "recent".into(), label: "Recent".into(), hostname: "recent.invalid".into(),
            last_connected_at: Some(100), ..Default::default()
        };
        let grouped = Host {
            id: "site".into(), label: "Site".into(), hostname: "site.invalid".into(),
            group: Some("Lab".into()), telnet_enabled: Some(true),
            ..Default::default()
        };
        payload.hosts = vec![recent, grouped];
        payload.custom_groups = vec!["Lab".into()];
        v.replace_payload(payload).unwrap();
        s.groups = v.to_ui_host_groups();
        s.ungrouped_hosts = s.groups.iter().find(|g| g.path.is_empty()).map(|g| g.hosts.clone()).unwrap_or_default();
        s.groups.retain(|g| !g.path.is_empty());
        s.set_active_tab_id(VAULT_TAB_ID.into());
        s.vault_view_mode = VaultViewMode::Grid;
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut settings = VisualTestContext::from_window(settings_window, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-appearance");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("vault-hosts-recent").is_some());
    assert!(main.debug_bounds("vault-host-card-site").is_some());

    click(&mut main,"root-tab-sftp");
    main.update(|_,cx|assert_eq!(shell.read(cx).active_tab_id,SFTP_TAB_ID));
    scroll_click(&mut settings,"appearance-show-sftp-tab");
    main.update(|w,cx|w.render_frame(cx));
    assert!(main.debug_bounds("root-tab-sftp").is_none());
    main.update(|w,cx|shell.update(cx,|s,cx|{
        assert_eq!(s.active_tab_id,VAULT_TAB_ID);
        s.handle_vault_action(VaultAction::OpenHostContextMenu("site".into()), w, cx);
    }));
    main.update(|w,cx|w.render_frame(cx));
    assert!(main.debug_bounds("host-ctx-connect").is_some());
    assert!(main.debug_bounds("host-ctx-sftp").is_none());
    main.update(|w,cx|shell.update(cx,|s,cx|s.handle_overlay_action(OverlayAction::CloseAll,w,cx)));
    main.update(|w,cx|shell.update(cx,|s,cx|s.handle_overlay_action(OverlayAction::OpenQuickSwitcher,w,cx)));
    main.update(|w,cx|w.render_frame(cx));
    assert!(main.debug_bounds("qs-tab-vault").is_some());
    assert!(main.debug_bounds("qs-tab-sftp").is_none());
    click(&mut main,"qs-tab-vault");
    assert!(!SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap().settings().show_sftp_tab);
    scroll_click(&mut settings,"appearance-show-sftp-tab");
    main.update(|w,cx|w.render_frame(cx));
    assert!(main.debug_bounds("root-tab-sftp").is_some());
    main.update(|w,cx|shell.update(cx,|s,cx|s.handle_overlay_action(OverlayAction::OpenQuickSwitcher,w,cx)));
    main.update(|w,cx|w.render_frame(cx));
    click(&mut main,"qs-tab-sftp");
    main.update(|_,cx|assert_eq!(shell.read(cx).active_tab_id,SFTP_TAB_ID));
    click(&mut main,"root-tab-vault");
    scroll_click(&mut settings, "appearance-show-recent");
    scroll_click(&mut settings, "appearance-select-before-connect");
    scroll_click(&mut settings, "appearance-ungrouped-root");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("vault-hosts-recent").is_none());
    assert!(main.debug_bounds("vault-host-card-site").is_none());
    assert!(main.debug_bounds("vault-host-card-recent").is_some());
    let disk = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    assert!(!disk.settings().show_recent_hosts);
    assert!(disk.settings().show_only_ungrouped_hosts_in_root);
    assert_eq!(disk.settings().host_click_behavior, "select");

    click(&mut main, "vault-group-card-Lab");
    main.update(|_, cx| {
        assert_eq!(shell.read(cx).vault_focused_item, Some(VaultListItem::Group("Lab".into())));
        assert!(shell.read(cx).vault_selected_group_path.is_none());
    });
    main.simulate_keystrokes("enter");
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("vault-host-card-site").is_some());
    click(&mut main, "vault-host-card-site");
    main.update(|_, cx| assert!(shell.read(cx).protocol_dialog.is_none()));
    click(&mut main, "vault-host-card-site");
    main.update(|_, cx| assert!(shell.read(cx).protocol_dialog.is_some()));
    click(&mut main, "host-protocol-cancel");

    scroll_click(&mut settings, "appearance-select-before-connect");
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, "vault-host-card-site");
    main.update(|_, cx| assert!(shell.read(cx).protocol_dialog.is_some()));
    app.quit();
}
#[::core::prelude::v1::test]
fn host_protocol_choice_uses_temporary_port_and_remembers_only_the_default() {
    use std::io::{Read, Write};
    use crate::shell::ui_test_support::scroll_click;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = std::thread::spawn(move || {
        let start = std::time::Instant::now();
        loop {
            match listener.accept() {
                Ok((mut client, _)) => {
                    client.set_nonblocking(false).unwrap();
                    client
                        .set_read_timeout(Some(std::time::Duration::from_secs(8)))
                        .unwrap();
                    for (prompt, expected) in [
                        ("login:", "telnet-fixture-user"),
                        ("Password:", "telnet-fixture-password"),
                    ] {
                        client.write_all(prompt.as_bytes()).unwrap();
                        let mut response = Vec::new();
                        let mut byte = [0u8; 1];
                        while response.len() < 1024 && !response.ends_with(b"\n") {
                            client.read_exact(&mut byte).unwrap_or_else(|e| {
                                panic!(
                                    "No reply to {prompt} after {} bytes: {e}",
                                    response.len()
                                )
                            });
                            response.push(byte[0]);
                        }
                        assert!(
                            response.ends_with(format!("{expected}\r\n").as_bytes()),
                            "Incorrect credential for prompt"
                        );
                    }
                    client
                        .write_all(b"\r\nverified-secondary-protocol\r\n")
                        .unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(350));
                    return;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("{e}"),
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(25),
                "Telnet never connected on selected port"
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    });
    let root =
        std::env::temp_dir().join(format!("netcatty-protocol-dialog-{}", uuid::Uuid::new_v4()));
    let (app, shell, mut ui) = window(&root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            s.aside_label_input
                .update(cx, |i, cx| i.set_value("Multiple protocols", w, cx));
            s.aside_hostname_input
                .update(cx, |i, cx| i.set_value("127.0.0.1", w, cx));
            s.aside_port_input
                .update(cx, |i, cx| i.set_value("2222", w, cx));
            use crate::chrome::vault::aside::{KEY_TELNET_PASSWORD, KEY_TELNET_USER};
            UiInputRegistry::set_value(KEY_TELNET_USER, "telnet-fixture-user", w, cx);
            UiInputRegistry::set_value(KEY_TELNET_PASSWORD, "telnet-fixture-password", w, cx);
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside-protocol-bar-telnet");
    scroll_click(&mut ui, "host-protocol-add");
    scroll_click(&mut ui, "host-aside-protocol-bar-vnc");
    scroll_click(&mut ui, "host-protocol-add");
    ui.update(|_, cx| {
        // Legacy SSH+Telnet hosts already ask until a choice is explicitly saved.
        let host = shell.read(cx).host_form_value(cx).unwrap();
        assert!(should_ask(&host));
        assert!(host.connect_protocol_behavior.is_none());
    });
    scroll_click(&mut ui, "host-aside-connect-action");
    click(&mut ui, "host-aside-connect-action-list-option-3");
    ui.update(|_, cx| {
        assert!(shell.read(cx).host_form_value(cx).unwrap().connect_protocol_behavior.is_none());
    });
    scroll_click(&mut ui, "host-aside-connect-action");
    click(&mut ui, "host-aside-connect-action-list-option-0");
    scroll_click(&mut ui, "host-aside-connect-action");
    click(&mut ui, "host-aside-connect-action-list-option-3");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            let id = s.ungrouped_hosts.last().unwrap().id.clone();
            s.activate_vault_host(id.clone(), w, cx);
            assert!(s.protocol_dialog.is_some());
            let record = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host(&id)
                .unwrap();
            assert_eq!(record.connect_protocol_behavior.as_deref(), Some("ask"));
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-protocol-cancel");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.protocol_dialog.is_none());
            let id = s.ungrouped_hosts.last().unwrap().id.clone();
            s.activate_vault_host(id, w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-protocol-telnet");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let d = s.protocol_dialog.as_mut().unwrap();
            assert_eq!(d.selected, HostProtocol::Telnet);
            let item = d
                .choices
                .iter()
                .find(|(p, _)| *p == HostProtocol::Telnet)
                .unwrap();
            item.1
                .update(cx, |i, cx| i.set_value(port.to_string(), w, cx));
        })
    });
    click(&mut ui, "host-protocol-remember");
    click(&mut ui, "host-protocol-connect");
    let session = ui.update(|_, cx| {
        shell.update(cx, |s, _cx| {
            assert!(s.protocol_dialog.is_none());
            let id = s.active_tab_id.clone();
            let effective = s.transient_hosts.get(&id).unwrap();
            assert_eq!(effective.telnet_port, Some(port));
            let raw = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host(&effective.id)
                .unwrap();
            assert_eq!(raw.telnet_username.as_deref(), Some("telnet-fixture-user"));
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(effective);
            let Some(TerminalLaunchSpec::Telnet(config)) =
                s.terminal_launch_for_host(&id, &entry, None)
            else {
                panic!("Telnet configuration missing")
            };
            assert_eq!(config.username.as_deref(), Some("telnet-fixture-user"));
            assert_eq!(config.password.as_deref(), Some("telnet-fixture-password"));
            assert!(raw.telnet_password.is_none());
            assert!(raw.extras.get("gpuiTelnetPassword").is_some());
            let v = s.vault_runtime.as_ref().unwrap();
            assert_eq!(
                v.portable_payload()
                    .unwrap()
                    .hosts
                    .iter()
                    .find(|h| h.id == raw.id)
                    .unwrap()
                    .telnet_password
                    .as_deref(),
                Some("telnet-fixture-password")
            );
            let restored = s
                .settings_runtime
                .as_ref()
                .unwrap()
                .load_session_restore()
                .unwrap();
            let saved = restored.tabs.iter().find(|t| t.tab_id == id).unwrap();
            assert_eq!(saved.protocol, "telnet");
            assert_eq!(saved.selected_port, Some(port));
            assert_eq!(main_protocol(raw), "telnet");
            assert_eq!(raw.port, Some(2222));
            assert!(raw.telnet_port != Some(port));
            assert!(!should_ask(raw));
            assert_eq!(protocol_entry(raw, "ssh").unwrap()["port"], 2222);
            assert!(raw.vnc_config.as_ref().unwrap().enabled.unwrap());
            s.workspace_controller
                .sessions
                .get_session(&format!("sess-{id}"))
                .unwrap()
        })
    });
    let start = std::time::Instant::now();
    loop {
        ui.run_until_parked();
        if ui.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(100)
                .contains("verified-secondary-protocol")
        }) {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "Telnet fixture marker missing"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    peer.join().unwrap();
    let source_id = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let id = s
                .tabs
                .iter()
                .find(|t| t.id == s.active_tab_id)
                .unwrap()
                .host_id
                .clone()
                .unwrap();
            assert!(s
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap()
                .find_domain_host(&id)
                .unwrap()
                .last_connected_at
                .is_some());
            if s.appearance.read(cx).follow_app_terminal_theme {
                s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
            }
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeSelect("solarized-light".into()), cx);
            let effective = s.resolved_session_host(&s.active_tab_id, &id).unwrap();
            assert_eq!(effective.telnet_port, Some(port));
            assert_eq!(effective.theme.as_deref(), Some("solarized-light"));
            assert_eq!(session.read(cx).host_theme_id.as_deref(), Some("solarized-light"));
            assert!(s.resolved_session_host(&s.active_tab_id, "different-host").is_none());
            s.close_tab(&s.active_tab_id.clone(), cx);
            s.vault_selected_group_path = None;
            id
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-hosts-recent").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::OpenHostContextMenu(source_id.clone()), w, cx)
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let pin_button = ui.debug_bounds("host-ctx-pin").expect("pin host action");
    let menu_bounds = ui.debug_bounds("host-context-menu").expect("visible host menu");
    let viewport = ui.update(|w, _| w.viewport_size());
    assert!(menu_bounds.top() >= px(0.) && menu_bounds.left() >= px(0.) &&
        menu_bounds.bottom() <= viewport.height && menu_bounds.right() <= viewport.width,
        "menu at {menu_bounds:?} must fit the viewport {viewport:?}");
    click(&mut ui, "host-ctx-pin");
    let saved_pin = ui.update(|_, cx| shell.read(cx).vault_runtime.as_ref().unwrap().find_domain_host(&source_id).unwrap().pinned);
    assert_eq!(saved_pin, Some(true), "pin action at {pin_button:?} within {menu_bounds:?}, viewport {viewport:?}");
    assert!(ui.debug_bounds("vault-hosts-pinned").is_some());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .reopen()
                    .unwrap()
                    .find_domain_host(&source_id)
                    .unwrap()
                    .pinned,
                Some(true)
            );
            s.handle_vault_action(VaultAction::OpenHostContextMenu(source_id.clone()), w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-ctx-pin");
    ui.update(|_, cx| {
        assert_ne!(
            shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host(&source_id)
                .unwrap()
                .pinned,
            Some(true)
        )
    });
    drop(session);
    for _ in 0..10 {
        ui.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.quit();
    std::fs::remove_dir_all(root).unwrap();
}
#[::core::prelude::v1::test]
#[ignore = "requires the isolated TigerVNC service"]
fn saved_companion_password_connects_after_reopening_vault() {
    use crate::chrome::vault::aside::*;
    let root =
        std::env::temp_dir().join(format!("netcatty-companion-{}", uuid::Uuid::new_v4()));
    let (app, shell, mut ui) = window(&root);
    let secret = std::env::var("NETCATTY_VNC_TEST_PASSWORD").expect("fixture password");
    let tab = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            s.aside_label_input
                .update(cx, |i, cx| i.set_value("Companion lab", w, cx));
            s.aside_hostname_input
                .update(cx, |i, cx| i.set_value("127.0.0.1", w, cx));
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |d| {
                d.companion_vnc = true;
                d.companion_rdp = true;
                d.vnc_tunnel = false;
                d.default_connect_action = "VNC";
            });
            for (k, v) in [
                (KEY_VNC_PORT, "15900"),
                (KEY_VNC_USER, "viewer"),
                (KEY_VNC_PASSWORD, secret.as_str()),
                (KEY_RDP_USER, "desk"),
                (KEY_RDP_DOMAIN, "LAB"),
                (KEY_RDP_PASSWORD, "fixture-companion-rdp-secret"),
            ] {
                UiInputRegistry::set_value(k, v, w, cx);
            }
            s.save_host_form(cx).unwrap();
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let host = vault
                .payload()
                .hosts
                .iter()
                .find(|h| h.label == "Companion lab")
                .unwrap();
            let id = host.id.clone();
            let rdp = host.rdp_config.as_ref().unwrap();
            let rdp_login = vault
                .payload()
                .identities
                .iter()
                .find(|i| Some(&i.id) == rdp.identity_id.as_ref())
                .unwrap();
            assert_eq!(rdp_login.domain.as_deref(), Some("LAB"));
            assert_eq!(rdp_login.username, "desk");
            assert!(rdp_login.password.is_none());
            assert_eq!(
                vault.identity_password(rdp_login).unwrap().as_deref(),
                Some("fixture-companion-rdp-secret")
            );
            assert!(!std::fs::read_to_string(root.join("vault.json"))
                .unwrap()
                .contains("fixture-companion-rdp-secret"));
            let portable = vault.portable_payload().unwrap();
            assert_eq!(
                portable
                    .identities
                    .iter()
                    .find(|i| i.label == "Companion lab VNC")
                    .unwrap()
                    .password
                    .as_deref(),
                Some(secret.as_str())
            );
            let mut imported = vault.reopen().unwrap();
            imported.replace_payload(portable).unwrap();
            s.vault_runtime = Some(imported);
            s.activate_vault_host(id, w, cx);
            assert!(s.protocol_dialog.is_none());
            s.active_tab_id.clone()
        })
    });
    let start = std::time::Instant::now();
    loop {
        ui.run_until_parked();
        let snapshot = ui.update(|w, cx| {
            w.render_frame(cx);
            shell.read(cx).rdp_vnc_controller.snapshot(&tab)
        });
        if snapshot
            .as_ref()
            .is_some_and(|s| s.status == SessionStatus::Connected && s.render_image.is_some())
        {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "No desktop frame: {:?}",
            snapshot.map(|s| (s.status, s.stage, s.last_error))
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&tab, cx)));
    for _ in 0..10 {
        ui.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.quit();
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn protocol_defaults_and_override_rules_match_official_spec() {
    let mut telnet_with_stray_mosh = Host {
        id: "h-telnet".into(),
        hostname: "10.0.0.1".into(),
        protocol: Some(stored(HostProtocol::Telnet)),
        telnet_enabled: Some(true),
        mosh_enabled: Some(true),
        ..Default::default()
    };
    assert_eq!(default_protocol(&telnet_with_stray_mosh), HostProtocol::Telnet);
    assert!(!should_ask(&telnet_with_stray_mosh));

    let mosh_host = Host {
        id: "h-mosh".into(),
        hostname: "10.0.0.2".into(),
        protocol: Some(stored(HostProtocol::Ssh)),
        mosh_enabled: Some(true),
        ..Default::default()
    };
    assert_eq!(default_protocol(&mosh_host), HostProtocol::Mosh);

    let et_host = Host {
        id: "h-et".into(),
        hostname: "10.0.0.3".into(),
        protocol: Some(stored(HostProtocol::Ssh)),
        et_enabled: Some(true),
        mosh_enabled: Some(true),
        ..Default::default()
    };
    assert_eq!(default_protocol(&et_host), HostProtocol::Et);

    let mut ssh_rdp = Host {
        id: "h-rdp".into(),
        hostname: "10.0.0.4".into(),
        protocol: Some(stored(HostProtocol::Ssh)),
        rdp_config: Some(netcatty_domain::models::RdpConfig {
            enabled: Some(true),
            default_connect: Some(true),
            port: Some(3389),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(default_protocol(&ssh_rdp), HostProtocol::Rdp);
    assert!(!should_ask(&ssh_rdp));
    let ssh_override = session_override(ssh_rdp.clone(), HostProtocol::Ssh, 2222);
    assert_eq!(ssh_override.port, Some(2222));
    assert_eq!(
        ssh_override.rdp_config.as_ref().and_then(|r| r.default_connect),
        None
    );
    remember(&mut ssh_rdp, HostProtocol::Ssh);
    assert_eq!(ssh_rdp.connect_protocol_behavior.as_deref(), Some("default"));
    assert_eq!(default_protocol(&ssh_rdp), HostProtocol::Ssh);

    remember(&mut telnet_with_stray_mosh, HostProtocol::Mosh);
    assert_eq!(telnet_with_stray_mosh.mosh_enabled, Some(true));
    assert_eq!(telnet_with_stray_mosh.et_enabled, Some(false));
    assert_eq!(default_protocol(&telnet_with_stray_mosh), HostProtocol::Mosh);
}

#[::core::prelude::v1::test]
fn host_new_profile_defaults_preserve_inheritance() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        let v = s.vault_runtime.as_mut().unwrap();
        let mut payload = v.payload().clone();
        payload.group_configs.push(serde_json::from_value(serde_json::json!({
            "path":"Lab", "username":"maint", "port":2222,
            "rdpConfig":{"port":3333}, "vncConfig":{"port":5999}
        })).unwrap());
        v.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        for protocol in [HostProtocol::Ssh, HostProtocol::Rdp, HostProtocol::Vnc] {
            s.vault_selected_group_path = Some("Lab".into());
            s.open_new_host_aside(protocol, w, cx);
            assert!(s.aside_port_input.read(cx).value().is_empty(), "{protocol:?}");
            assert!(s.aside_username_input.read(cx).value().is_empty());
            s.aside_hostname_input.update(cx, |i, cx| i.set_value("demo.invalid", w, cx));
            let h = s.host_form_value(cx).unwrap();
            assert!(h.port.is_none());
            assert!(h.rdp_config.and_then(|r| r.port).is_none());
            assert!(h.vnc_config.and_then(|r| r.port).is_none());
            s.vault_selected_group_path = None;
            s.open_new_host_aside(protocol, w, cx);
            assert_eq!(s.aside_username_input.read(cx).value().is_empty(), protocol != HostProtocol::Ssh);
            s.aside_hostname_input.update(cx, |i, cx| i.set_value("demo.invalid", w, cx));
            s.aside_port_input.update(cx, |i, cx| i.set_value("", w, cx));
            let saved = s.host_form_value(cx).unwrap();
            assert_eq!(saved.port, Some(protocol.default_port()), "{protocol:?}");
            if protocol == HostProtocol::Rdp {
                assert_eq!(saved.rdp_config.unwrap().port, Some(3389));
            }
        }
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn host_new_profile_local_shell_cancel_discards_input() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        s.open_new_local_shell_aside(w, cx);
        s.local_shell_input.update(cx, |i, cx| i.set_value("/tmp/demo-shell", w, cx));
    }));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "local-shell-cancel-btn");
    assert!(ui.debug_bounds("local-shell-cancel-btn").is_none());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_new_local_shell_aside(w, cx);
        assert!(s.local_shell_input.read(cx).value().is_empty());
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inherited_port_edit_and_duplicate_preserve_override_intent() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        let v = s.vault_runtime.as_mut().unwrap();
        let mut payload = v.payload().clone();
        payload.group_configs.push(serde_json::from_value(serde_json::json!({
            "path":"Lab", "port":2222, "rdpConfig":{"port":3333}
        })).unwrap());
        for (id, protocol) in [("ssh", HostProtocol::Ssh), ("rdp", HostProtocol::Rdp), ("custom", HostProtocol::Rdp)] {
            payload.hosts.push(Host {
                id: id.into(), label: id.into(), hostname: "demo.invalid".into(),
                group: Some("Lab".into()), protocol: Some(stored(protocol)),
                rdp_config: (id == "custom").then(|| netcatty_domain::models::RdpConfig {
                    port: Some(3399), ..Default::default()
                }),
                ..Default::default()
            });
        }
        v.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        for (id, default) in [("ssh", 22), ("rdp", 3389)] {
            s.duplicate_host_by_id(id, w, cx);
            assert_eq!(s.aside_port_input.read(cx).value().as_ref(), "", "{id} copy");
            assert_eq!(s.host_form_value(cx).unwrap().port, None);
            s.open_edit_host_aside(id, w, cx);
            assert_eq!(s.aside_port_input.read(cx).value().as_ref(), "", "{id} edit");
            assert_eq!(s.host_form_value(cx).unwrap().port, None);
            s.aside_port_input.update(cx, |i, cx| i.set_value(default.to_string(), w, cx));
            s.save_host_form(cx).unwrap();
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert_eq!(reopened.find_domain_host(id).unwrap().port, Some(default));
        }
        s.open_edit_host_aside("custom", w, cx);
        assert_eq!(s.aside_port_input.read(cx).value().as_ref(), "3399");
        s.save_host_form(cx).unwrap();
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let h = reopened.find_domain_host("custom").unwrap();
        assert_eq!(h.rdp_config.as_ref().and_then(|r| r.port), Some(3399));
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inherited_port_copy_changes_group_with_rdp_and_telnet_companions() {
    use crate::chrome::vault::aside::{KEY_RDP_PORT, KEY_TELNET_PORT};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        let v = s.vault_runtime.as_mut().unwrap();
        let mut payload = v.payload().clone();
        for (path, ssh, rdp, telnet) in [("Lab", 2222, 3333, 2323), ("Office", 2244, 3344, 2345)] {
            payload.group_configs.push(serde_json::from_value(serde_json::json!({
                "path":path, "port":ssh, "rdpConfig":{"port":rdp}, "telnetPort":telnet
            })).unwrap());
        }
        payload.hosts.push(Host {
            id: "origin".into(), label: "Lab Host".into(), hostname: "demo.invalid".into(),
            group: Some("Lab".into()), protocol: Some(stored(HostProtocol::Ssh)),
            ..Default::default()
        });
        v.replace_payload(payload).unwrap();
        s.refresh_named_rows();
        s.duplicate_host_by_id("origin", w, cx);
        s.handle_vault_action(VaultAction::SelectAsideGroup("Office".into()), w, cx);
        s.enable_host_protocol(HostProtocol::Rdp, w, cx);
        assert_eq!(UiInputRegistry::value(s.input_owner, KEY_RDP_PORT, cx), "");
        s.enable_host_protocol(HostProtocol::Telnet, w, cx);
        assert_eq!(UiInputRegistry::value(s.input_owner, KEY_TELNET_PORT, cx), "");
        s.save_host_form(cx).unwrap();
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let h = reopened.payload().hosts.iter().find(|h| h.group.as_deref() == Some("Office")).unwrap();
        assert_ne!(h.id, "origin");
        assert_eq!(h.port, None);
        assert_eq!(h.rdp_config.as_ref().unwrap().port, None);
        assert_eq!(h.telnet_port, None);
        let effective = netcatty_domain::host_tree::resolve_effective_host(
            h, &reopened.payload().group_configs, None,
        ).host;
        assert_eq!(effective.port, Some(2244));
        assert_eq!(effective.rdp_config.unwrap().port, Some(3344));
        assert_eq!(effective.telnet_port, Some(2345));
        let origin = reopened.find_domain_host("origin").unwrap();
        assert_eq!(origin.group.as_deref(), Some("Lab"));
        assert!(origin.rdp_config.is_none());
        assert!(origin.telnet_enabled.is_none());
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn host_inherited_port_telnet_keyboard_clear_and_retype_follow_group() {
    use crate::chrome::vault::aside::KEY_TELNET_PORT;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let clear = if cfg!(target_os = "macos") { "cmd-a backspace" } else { "ctrl-a backspace" };
    ui.update(|_, cx| shell.update(cx, |s, _| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        let v = s.vault_runtime.as_mut().unwrap();
        let mut payload = v.payload().clone();
        payload.group_configs.push(serde_json::from_value(serde_json::json!({
            "path": "Network", "port": 2201, "telnetPort": 2323
        })).unwrap());
        for (id, protocol, group) in [
            ("standalone", HostProtocol::Telnet, None),
            ("inherited", HostProtocol::Telnet, Some("Network")),
            ("companion", HostProtocol::Ssh, Some("Network")),
        ] {
            payload.hosts.push(Host {
                id: id.into(), label: id.into(), hostname: "demo.invalid".into(),
                group: group.map(str::to_owned), protocol: Some(stored(protocol)),
                telnet_enabled: Some(true), telnet_port: Some(2300),
                port: Some(if protocol == HostProtocol::Ssh { 2222 } else { 2300 }),
                ..Default::default()
            });
        }
        v.replace_payload(payload).unwrap();
        s.refresh_named_rows();
    }));
    for (id, saved_port) in [("standalone", Some(23)), ("inherited", None), ("companion", Some(2222))] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_edit_host_aside(id, w, cx);
                s.select_host_protocol_tab(HostProtocol::Telnet, w, cx);
                assert_eq!(UiInputRegistry::value(s.input_owner, KEY_TELNET_PORT, cx), "2300");
            });
            w.render_frame(cx);
        });
        click(&mut ui, "host-port-input");
        ui.simulate_keystrokes(clear);
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                assert_eq!(UiInputRegistry::value(s.input_owner, KEY_TELNET_PORT, cx), "", "{id}");
                let field = UiInputRegistry::input(s.input_owner, KEY_TELNET_PORT, cx).unwrap();
                assert_eq!(field.read(cx).presentation().placeholder().as_ref(),
                    if id == "standalone" { "23" } else { "2323" });
                s.save_host_form(cx).unwrap();
                let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                let h = reopened.find_domain_host(id).unwrap();
                assert_eq!(h.port, saved_port, "{id}");
                assert_eq!(h.telnet_port, None, "{id}");
                if id != "standalone" {
                    let effective = netcatty_domain::host_tree::resolve_effective_host(
                        h, &reopened.payload().group_configs, None,
                    ).host;
                    assert_eq!(effective.telnet_port, Some(2323));
                    s.open_edit_host_aside(id, w, cx);
                    s.select_host_protocol_tab(HostProtocol::Telnet, w, cx);
                    assert_eq!(UiInputRegistry::value(s.input_owner, KEY_TELNET_PORT, cx), "");
                }
            });
            w.render_frame(cx);
        });
        if id == "standalone" { continue; }
        click(&mut ui, "host-port-input");
        ui.simulate_input("2323");
        ui.run_until_parked();
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectAsideGroup(String::new()), w, cx);
            assert_eq!(UiInputRegistry::value(s.input_owner, KEY_TELNET_PORT, cx), "2323");
            s.save_host_form(cx).unwrap();
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let h = reopened.find_domain_host(id).unwrap();
            assert_eq!(h.telnet_port, Some(2323));
            assert_eq!(h.port, Some(if id == "inherited" { 2323 } else { 2222 }));
        }));
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn host_protocol_picker_starts_on_ssh_without_changing_direct_launch() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    for protocol in [HostProtocol::Mosh, HostProtocol::Et] {
        let host = Host {
            id: "host-1".into(),
            label: "lab".into(),
            hostname: "lab.invalid".into(),
            protocol: Some(stored(HostProtocol::Ssh)),
            telnet_enabled: Some(true),
            mosh_enabled: Some(protocol == HostProtocol::Mosh),
            et_enabled: Some(protocol == HostProtocol::Et),
            ..Default::default()
        };
        assert_eq!(default_protocol(&host), protocol);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.open_protocol_dialog(host, w, cx);
                assert_eq!(s.protocol_dialog.as_ref().unwrap().selected, HostProtocol::Ssh);
            });
            w.render_frame(cx);
        });
        let field = ui.debug_bounds("host-protocol-port-ssh").unwrap();
        assert_eq!(field.size.height, px(28.));
        click(&mut ui, "host-protocol-cancel");
        assert!(ui.update(|_, cx| shell.read(cx).protocol_dialog.is_none()));
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn protocol_port_input_selects_its_card_and_enter_uses_its_ipv6_endpoint() {
    let listener = std::net::TcpListener::bind(("::1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let endpoint = format!("[::1]:{port}");
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    let host = Host {
        id: "protocol-input".into(),
        label: "test".into(),
        hostname: "::1".into(),
        protocol: Some(stored(HostProtocol::Ssh)),
        telnet_enabled: Some(true),
        ..Default::default()
    };
    let count = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_protocol_dialog(host, w, cx));
        w.render_frame(cx);
        shell.read(cx).tabs.len()
    });
    click(&mut ui, "host-protocol-port-telnet");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input(&port.to_string());
    ui.update(|_, cx| {
        let d = shell.read(cx).protocol_dialog.as_ref().unwrap();
        assert_eq!(d.selected, HostProtocol::Telnet);
        assert_eq!(d.choices[1].1.read(cx).value().to_string(), port.to_string());
    });
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.protocol_dialog.is_none());
        assert_eq!(s.tabs.len(), count + 1);
        assert_eq!(s.tabs.last().unwrap().address.as_deref(), Some(endpoint.as_str()));
        assert_eq!(s.selected_protocol_ports[&s.active_tab_id], (HostProtocol::Telnet, port));
    });
    app.quit();
}
