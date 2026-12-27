use super::super::ui_test_support::{click, connection_action, window};
use super::super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_terminal::{
    HostInfoBarTitleMode, LinkModifier, Osc52Policy, OscNotificationMode,
};
use std::time::{Duration, Instant};

fn wait(
    ui: &mut VisualTestContext,
    description: &str,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(15));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ready(ui) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
}

#[::core::prelude::v1::test]
fn completion_profile_tracks_each_session_and_resets_unknown_hosts() {
    use netcatty_terminal::{RecordingByteSink, TerminalConfig, TerminalSessionEntity};
    let mut test = gpui_kit::TestAppContext::single();
    test.update(|cx| {
        gpui_kit::init(cx);
        let [a, b] = ["a", "b"].map(|id| cx.new(|cx| {
            TerminalSessionEntity::new(id, id, id, "ssh", RecordingByteSink::new(),
                None, None, TerminalConfig::default(), cx)
        }));
        let mut host: Host = serde_json::from_value(serde_json::json!({
            "id":"test", "label":"Test", "hostname":"test.invalid", "protocol":"ssh"
        })).unwrap();
        host.backspace_behavior = Some("ctrl-h".into());
        host.os_override = Some("windows".into());
        a.update(cx, |s, _| NetcattyShell::apply_terminal_device_profile(s, Some(&host)));
        assert!(a.read(cx).ctrl_h_backspace);
        host.backspace_behavior = Some("default".into());
        host.os_override = Some("auto".into());
        host.distro = Some("macos".into());
        b.update(cx, |s, _| NetcattyShell::apply_terminal_device_profile(s, Some(&host)));
        assert_eq!(a.read(cx).completion_os, "windows");
        assert!(!a.read(cx).completion_block_rewrites);
        a.update(cx, |s, _| NetcattyShell::apply_terminal_device_profile(s, None));
        assert!(!a.read(cx).ctrl_h_backspace && !b.read(cx).ctrl_h_backspace);
        assert_eq!(a.read(cx).completion_os, "linux");
        assert!(a.read(cx).completion_block_rewrites);
        assert_eq!(b.read(cx).completion_os, "macos");
        assert!(!b.read(cx).completion_block_rewrites);
        assert!(!a.read(cx).archive_links_eligible && !b.read(cx).archive_links_eligible);
        host.distro = Some("ubuntu".into());
        a.update(cx, |s, _| NetcattyShell::apply_terminal_device_profile(s, Some(&host)));
        assert!(a.read(cx).archive_links_eligible);
        assert!(!b.read(cx).archive_links_eligible);
        for change in [serde_json::json!({"deviceType":"network"}), serde_json::json!({"protocol":"telnet"})] {
            let mut raw = serde_json::to_value(&host).unwrap();
            raw.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let excluded = serde_json::from_value(raw).unwrap();
            a.update(cx, |s, _| NetcattyShell::apply_terminal_device_profile(s, Some(&excluded)));
            assert!(!a.read(cx).archive_links_eligible);
        }
    });
}

#[::core::prelude::v1::test]
fn appearance_settings_and_saved_host_remain_live_across_remote_split() {
    let root =
        std::env::temp_dir().join(format!("netcatty-host-font-ui-{}", uuid::Uuid::new_v4()));
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let lab = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab");
    let key=serde_json::from_value(serde_json::json!({"id":"test-key","label":"Key","type":"ED25519","privateKey":"","filePath":lab.join("id_ed25519"),"created":0,"source":"reference","category":"key"})).unwrap();
    let host = Host {
        id: "theme-host".into(),
        label: "Saved host".into(),
        hostname: "127.0.0.1".into(),
        port: Some(22222),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Key),
        identity_file_id: Some("test-key".into()),
        ..Default::default()
    };
    let mut payload = vault.payload().clone();
    payload.hosts.push(host);
    payload.keys.push(key);
    vault.replace_payload(payload).unwrap();
    let (app, shell, mut ui) = window(&root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("theme-host".into(), w, cx)
        })
    });
    let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    wait(&mut ui, "new key prompt", |ui| ui.debug_bounds(add).is_some());
    click(&mut ui, add);
    let get_focused = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap()
        })
    };
    let first = get_focused(&mut ui);
    let ready = |id: &str, ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_ssh_connection(id)
                .is_some()
        })
    };
    wait(&mut ui, "authenticated terminal", |ui| ready(&first, ui));
    // The first handshake changed host trust. Only a subsequent connection
    // starts with the saved key and is eligible for shared shell channels.
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.workspace_controller.reconnect_focused(&s.active_tab_id, cx));
        });
    });
    wait(&mut ui, "authenticated with saved host key", |ui| ready(&first, ui));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let connection = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_ssh_connection(&first)
            .unwrap()
    });
    let send = |ui: &mut VisualTestContext, id: &str, input: &'static [u8]| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(id)
                .unwrap()
                .update(cx, |p, cx| {
                    p.send_input_local_only(bytes::Bytes::from_static(input), cx)
                })
        })
    };
    wait(&mut ui, "source shell prompt", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(&first)
                .unwrap()
                .read(cx)
                .engine
                .idle_prompt_visible()
        })
    });
    send(
        &mut ui,
        &first,
        b"cd -- /tmp && printf '\\033]7;file://localhost/tmp\\007'\r",
    );
    wait(&mut ui, "source directory from the live shell", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(&first)
                .unwrap()
                .read(cx)
                .cwd
                .as_deref()
                == Some("/tmp")
        })
    });

    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            if s.appearance.read(cx).follow_app_terminal_theme {
                s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
            }
            cx.notify();
        })
    });
    wait(&mut ui, "theme panel", |ui| {
        ui.debug_bounds("sp-theme-tab-Font").is_some()
    });
    click(&mut ui, "sp-theme-builtin-1");
    let picked = netcatty_terminal::themes::user_visible_themes()[1]
        .id
        .clone();
    ui.update(|_,cx|{
        let s=shell.read(cx);
        assert_eq!(s.vault_runtime.as_ref().unwrap().find_domain_host("theme-host").unwrap().theme.as_deref(),Some(picked.as_str()));
        assert!(matches!(s.appearance.read(cx).theme_user_intent(),netcatty_domain::appearance::ThemeUserIntent::Picking{scope_host_id:Some(id),..} if id=="theme-host"));
    });
    click(&mut ui, "sp-theme-tab-Font");
    click(&mut ui, "sp-font-item-fira-code");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeSetFontWeight(600), cx);
            s.on_split_action(true, cx);
        })
    });
    let workspace = ui.read(|cx| {
        let s = shell.read(cx);
        s.workspace_controller.get_workspace(&s.active_tab_id).unwrap().clone()
    });
    // Remote splits capture the source directory before adding a pane.
    wait(&mut ui, "remote split pane", |ui| {
        ui.read(|cx| workspace.read(cx).panes.len() == 2)
    });
    assert_eq!(get_focused(&mut ui), first);
    let second = ui.read(|cx| {
        workspace.read(cx).panes.keys().find(|id| **id != first).unwrap().clone()
    });
    assert_ne!(first, second);
    wait(&mut ui, "new remote shell", |ui| ready(&second, ui));
    wait(&mut ui, "split inherits remote directory", |_| {
        runtime
            .block_on(connection.terminal_cwd_for_session(&second))
            .as_deref()
            == Some("/tmp")
    });
    send(&mut ui, &second, b"cd -- /\r");
    wait(&mut ui, "different remote working directories", |_| {
        runtime
            .block_on(connection.terminal_cwd_for_session(&first))
            .as_deref()
            == Some("/tmp")
            && runtime
                .block_on(connection.terminal_cwd_for_session(&second))
                .as_deref()
                == Some("/")
    });

    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let conn = |id| {
                s.workspace_controller
                    .sessions
                    .get_ssh_connection(id)
                    .unwrap()
            };
            assert!(std::sync::Arc::ptr_eq(&conn(&first), &conn(&second)));
            workspace.update(cx, |ws, cx| ws.set_focused(second.clone(), cx));
            assert_eq!(workspace.read(cx).focused_session_id, second);
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeFontSizeDelta(2.0), cx);
            let get = |id| s.workspace_controller.sessions.get_session(id).unwrap();
            assert_eq!(get(&first).read(cx).session_font_size, None);
            assert!(get(&second).read(cx).session_font_size.is_some());
            for id in [&first, &second] {
                let entity = get(id);
                let pane = entity.read(cx);
                assert_eq!(pane.host_id.as_deref(), Some("theme-host"));
                let appearance =
                    cx.global::<netcatty_terminal::themes::GlobalTerminalAppearance>();
                assert_eq!(
                    appearance
                        .resolve_for_host(
                            pane.host_id.as_deref(),
                            pane.host_theme_override,
                            pane.host_theme_id.as_deref(),
                            pane.is_ephemeral
                        )
                        .theme_id,
                    picked
                );
                assert_eq!(pane.resolved_config(cx).font_family, "Fira Code");
                assert_eq!(pane.resolved_config(cx).font_weight, 600);
            }
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    app.simulate_window_resize(handle, size(px(1040.), px(2300.)));
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-terminal");
    let config = |id: &str, ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(id)
                .unwrap()
                .read(cx)
                .resolved_config(cx)
        })
    };
    let original = config(&first, &mut ui);
    let split = config(&second, &mut ui);
    click(&mut settings, "term-font-size-inc");
    super::super::ui_test_support::scroll_click(&mut settings, "term-line-padding");
    settings.simulate_keystrokes("end");
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(config(&first, &mut ui).font_size, original.font_size + 1.0);
    assert_eq!(config(&second, &mut ui).font_size, split.font_size);
    assert_eq!(config(&second, &mut ui).line_padding, 10.0);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeResetFontSize, cx);
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeResetFontFamily, cx);
            s.apply_terminal_appearance_action(&SidePanelAction::ThemeResetFontWeight, cx);
            assert!(s
                .workspace_controller
                .close_pane(&s.active_tab_id, &first, cx));
        })
    });
    assert_eq!(config(&second, &mut ui).font_size, original.font_size + 1.0);
    assert_ne!(config(&second, &mut ui).font_family, "Fira Code");
    let active = ui.update(|_, cx| {
        shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_ssh_connection(&second)
            .unwrap()
    });
    let out = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(active.exec_one_shot("printf still-connected"))
        .unwrap();
    assert_eq!(out.stdout, "still-connected");
    let settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    assert_eq!(settings.settings().terminal_settings.line_padding, 10.0);
    assert_eq!(
        settings.settings().terminal_font_size,
        original.font_size + 1.0
    );
    let persisted = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let raw = persisted.find_domain_host("theme-host").unwrap();
    assert!(!netcatty_domain::appearance::has_host_font_family_override(
        Some(raw)
    ));
    assert!(!netcatty_domain::appearance::has_host_font_weight_override(
        Some(raw)
    ));
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn live_settings_refresh_propagates_terminal_config_and_highlights_across_tabs_and_splits() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.scrollback = 6543;
            s.terminal_settings.word_separators = " /".into();
            s.terminal_settings.link_modifier = "ctrl".into();
            s.terminal_settings
                .extras
                .insert("linkBrowser".into(), serde_json::json!("system"));
            s.terminal_settings.osc52_clipboard = "read-write".into();
            s.terminal_settings.osc_notifications = "unfocused".into();
            s.terminal_settings.show_host_info_bar = false;
            s.terminal_settings.host_info_bar_title_mode = "label".into();
            s.terminal_settings.show_server_stats = false;
            s.terminal_settings.normalize_text_on_copy = false;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    let mut host = Host {
        id: "cfg-host".into(),
        label: "Cfg Host".into(),
        hostname: "localhost".into(),
        protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
            netcatty_domain::models::BuiltInHostProtocol::Local,
        )),
        #[cfg(not(windows))]
        local_shell: Some("/bin/sh".into()),
        #[cfg(not(windows))]
        local_shell_args: Some(vec!["-i".into()]),
        #[cfg(windows)]
        local_shell: Some("cmd.exe".into()),
        #[cfg(windows)]
        local_shell_args: Some(vec!["/d".into()]),
        show_line_timestamps: Some(true),
        ..Default::default()
    };
    host.extras
        .insert("keywordHighlightEnabled".into(), serde_json::json!(true));
    host.extras.insert(
        "keywordHighlightRules".into(),
        serde_json::json!([{
            "id": "host-custom",
            "label": "Panic",
            "patterns": ["\\bpanic\\b"],
            "color": "#EF4444",
            "enabled": true
        }]),
    );
    vault.upsert_host(host).unwrap();

    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.activate_vault_host("cfg-host".into(), w, cx));
    });
    let first = ui.read(|cx| {
        let s = shell.read(cx);
        let sid = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    });
    ui.update(|_, cx| {
        let s = first.read(cx);
        assert_eq!(s.config.scrollback, 6543);
        assert_eq!(s.config.word_separators, " /");
        assert_eq!(s.config.link_modifier, LinkModifier::Ctrl);
        assert!(!s.config.link_browser_internal);
        assert_eq!(s.config.osc52_clipboard, Osc52Policy::ReadWrite);
        assert_eq!(s.config.osc_notifications, OscNotificationMode::Unfocused);
        assert!(!s.config.show_host_info_bar);
        assert_eq!(
            s.config.host_info_bar_title_mode,
            HostInfoBarTitleMode::Label
        );
        assert!(!s.config.show_server_stats);
        assert!(s.config.show_line_timestamps);
        assert!(!s.config.normalize_text_on_copy);
        assert!(s.highlight_rules.iter().any(|r| r.id == "host-custom"));
        assert!(s.highlight_rules.iter().any(|r| r.id == "error"));
    });

    // In-session popover toggle is preserved by timestamp toggling, but updated on settings reload.
    ui.update(|_, cx| {
        first.update(cx, |s, cx| {
            s.add_highlight_rule("Temp", "TEMP_TOKEN", "#34D399", cx)
                .unwrap();
        });
        shell.update(cx, |s, cx| {
            s.set_host_line_timestamps("cfg-host", false, cx);
        });
        let s = first.read(cx);
        assert!(!s.config.show_line_timestamps);
        assert!(s.highlight_rules.iter().any(|r| r.label == "Temp"));
    });

    // Split pane inherits the shared config + merged highlight rules.
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| s.on_split_action(true, cx));
    });
    let second = ui.read(|cx| {
        let s = shell.read(cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let ws = workspace.read(cx);
        // Splitting keeps focus on the source, unlike appending a root pane.
        assert_eq!(ws.focused_session_id, first.read(cx).session_id);
        assert_eq!(ws.panes.len(), 2);
        assert!(ws.panes.contains_key(&ws.focused_session_id));
        let sid = ws.panes.keys().find(|id| **id != ws.focused_session_id).unwrap();
        s.workspace_controller.sessions.get_session(sid).unwrap()
    });
    assert_ne!(first.entity_id(), second.entity_id());
    ui.read(|cx| {
        let s = second.read(cx);
        assert_eq!(s.config.scrollback, 6543);
        assert_eq!(s.config.link_modifier, LinkModifier::Ctrl);
        assert_eq!(s.config.osc_notifications, OscNotificationMode::Unfocused);
        assert!(s.highlight_rules.iter().any(|r| r.id == "host-custom"));
    });

    let check_split = |ui: &mut VisualTestContext, expected: [bool; 2]| {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            // Isolate focus policy from the per-session 400 ms cooldown.
            s.osc_notification_limiter = Default::default();
            for (pane, show) in [&first, &second].into_iter().zip(expected) {
                let id = pane.read(cx).session_id.clone();
                let mode = pane.read(cx).config.osc_notifications;
                let body = format!("split-{id}-{expected:?}");
                s.handle_osc_notification(
                    &id,
                    netcatty_terminal::OscNotification {
                        title: Some("Split".into()),
                        body: body.clone(),
                    },
                    mode,
                    true,
                    Some(w.window_handle().window_id()),
                    cx,
                );
                let hub = ToastHub::global();
                let toast = hub.snapshot().into_iter().find(|t| t.message == body);
                assert_eq!(toast.is_some(), show, "{body}");
                if let Some(t) = toast {
                    hub.dismiss(&t.id);
                }
            }
        }));
    };
    check_split(&mut ui, [false, true]);
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let id = second.read(cx).session_id.clone();
        ws.update(cx, |ws, cx| ws.set_focused(id, cx));
    });
    check_split(&mut ui, [true, false]);

    // Cross-window settings update refreshes both live panes + DefaultHostTerminalConfig.
    std::thread::sleep(Duration::from_millis(15));
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.scrollback = 9123;
            s.terminal_settings.word_separators = " ,".into();
            s.terminal_settings.link_modifier = "alt".into();
            s.terminal_settings.extras.remove("linkBrowser");
            s.terminal_settings.osc52_clipboard = "off".into();
            s.terminal_settings.osc_notifications = "always".into();
            s.terminal_settings.show_host_info_bar = true;
            s.terminal_settings.host_info_bar_title_mode = "address".into();
            s.terminal_settings.show_server_stats = true;
            s.terminal_settings.normalize_text_on_copy = true;
            s.terminal_settings.keyword_highlight_enabled = false;
        })
        .unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| s.sync_settings_from_disk(cx));
    });
    for pane in [&first, &second] {
        ui.read(|cx| {
            let s = pane.read(cx);
            assert_eq!(s.config.scrollback, 9123);
            assert_eq!(s.config.word_separators, " ,");
            assert_eq!(s.config.link_modifier, LinkModifier::Alt);
            assert!(s.config.link_browser_internal);
            assert_eq!(s.config.osc52_clipboard, Osc52Policy::Off);
            assert_eq!(s.config.osc_notifications, OscNotificationMode::Always);
            assert!(s.config.show_host_info_bar);
            assert_eq!(
                s.config.host_info_bar_title_mode,
                HostInfoBarTitleMode::Address
            );
            assert!(s.config.show_server_stats);
            assert!(s.config.normalize_text_on_copy);
            // Host rule still keeps highlight enabled even when global keywordHighlightEnabled is false.
            assert!(s.highlight_enabled);
            assert!(!s.highlight_rules.iter().any(|r| r.id == "error"));
            assert!(s.highlight_rules.iter().any(|r| r.id == "host-custom"));
        });
    }
    check_split(&mut ui, [true, true]);
    #[cfg(target_os = "macos")]
    {
        let notes = app.shown_system_notifications();
        assert_eq!(notes.len(), 4);
        app.simulate_system_notification_response(gpui_kit::SystemNotificationResponse {
            tag: notes[2].tag.clone(), action_id: None,
        });
        ui.run_until_parked();
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap(), first.read(cx).session_id);
        });
    }
    #[cfg(windows)]
    {
        let id = ui.read(|cx| first.read(cx).session_id.clone());
        for (source, expected) in [(&second, &second), (&first, &first)] {
            app.update(|cx| shell.update(cx, |s, cx| s.activate_osc_source(&id, source.entity_id(), cx)));
            ui.read(|cx| {
                let s = shell.read(cx);
                assert_eq!(s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap(), expected.read(cx).session_id);
            });
        }
    }
    app.quit();
}

#[cfg(windows)]
fn drain_osc_frame(ui: &mut VisualTestContext) {
    // The background pump updates the screen before the 16 ms UI tick drains side events.
    ui.cx.background_executor.advance_clock(Duration::from_millis(16));
    ui.run_until_parked();
}

#[cfg(windows)]
#[::core::prelude::v1::test]
fn windows_conpty_locked_osc_is_not_replayed_on_unlock() {
    use super::super::{ui_test_support::offline_window, windows_osc::Capture};
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for id in ["source", "other"] {
        vault.upsert_host(Host {
            id: id.into(), label: id.into(), hostname: "localhost".into(),
            protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                netcatty_domain::models::BuiltInHostProtocol::Local,
            )),
            local_shell: Some("cmd.exe".into()),
            local_shell_args: Some(vec!["/d".into()]),
            ..Default::default()
        }).unwrap();
    }
    drop(vault);
    let (app, shell, mut ui) = offline_window(root.path());
    let (tab, id, session) = ui.update(|w, cx| {
        cx.set_global(Capture::default());
        shell.update(cx, |s, cx| {
            s.activate_vault_host("source".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            let session = s.workspace_controller.sessions.get_session(&id).unwrap();
            s.activate_vault_host("other".into(), w, cx);
            assert_ne!(s.active_tab_id, tab);
            (tab, id, session)
        })
    });
    wait(&mut ui, "source connected", |ui| ui.read(|cx| {
        session.read(cx).status == netcatty_terminal::SessionStatus::Connected
    }));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        // The initial ConPTY prompt can mark its now-background tab.
        s.clear_tab_session_activity(&tab, cx);
        s.lock_profile(AppLockReason::Manual, cx);
    }));
    for (locked, body) in [(true, "locked-osc"), (false, "fresh-osc")] {
        ui.update(|_, cx| {
            assert_eq!(shell.read(cx).app_locked, locked);
            assert!(cx.global::<Capture>().0.is_empty());
            let command = format!(r#"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive -Command "[Console]::Write([char]27 + ']777;notify;LockCheck;{body}' + [char]7); [Console]::WriteLine('Done' + '{body}')""#);
            session.update(cx, |s, cx| {
                assert_eq!(s.config.osc_notifications, OscNotificationMode::Always);
                s.send_input_local_only(bytes::Bytes::from(format!("{command}\r")), cx);
            });
        });
        wait(&mut ui, "output after OSC", |ui| ui.read(|cx| {
            session.read(cx).screen_snapshot_text(100).contains(&format!("Done{body}"))
        }));
        drain_osc_frame(&mut ui);
        ui.read(|cx| {
            assert!(session.read(cx).notifications.iter().any(|note| note.body == body));
            assert!(shell.read(cx).tab_has_session_activity(&tab, cx));
            let calls = &cx.global::<Capture>().0;
            if locked {
                assert!(calls.is_empty());
            } else {
                assert_eq!(calls, &[(id.clone(), "LockCheck".into(), body.into())]);
            }
        });
        let toasts = ToastHub::global().snapshot();
        assert!(!toasts.iter().any(|t| t.message == "locked-osc"));
        assert_eq!(toasts.iter().any(|t| t.message == "fresh-osc"), !locked);
        if locked {
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                let snapshot = s.app_lock_runtime.update(cx, |rt, cx| {
                    let snapshot = rt.unlock(app_lock_runtime::now_epoch_ms());
                    cx.notify();
                    snapshot
                });
                s.apply_profile_lock(snapshot, cx);
            }));
            ui.run_until_parked();
            assert!(!ToastHub::global().snapshot().iter().any(|t| t.message == "locked-osc"));
        }
    }
    app.quit();
}

#[cfg(windows)]
#[::core::prelude::v1::test]
fn windows_conpty_osc_settings_matrix() {
    use super::super::{ui_test_support::{offline_window, scroll_click}, windows_osc::Capture};
    for (mode, option) in [
        ("unfocused", "term-osc-notifications-popover-option-1"),
        ("off", "term-osc-notifications-popover-option-2"),
        ("always", "term-osc-notifications-popover-option-0"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        for id in ["background", "foreground"] {
            vault.upsert_host(Host {
                id: id.into(), label: id.into(), hostname: "localhost".into(),
                protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                    netcatty_domain::models::BuiltInHostProtocol::Local,
                )),
                local_shell: Some("cmd.exe".into()),
                local_shell_args: Some(vec!["/d".into()]),
                ..Default::default()
            }).unwrap();
        }
        drop(vault);
        {
            let (app, shell, mut ui) = offline_window(root.path());
            let handle = ui.update(|w, cx| {
                shell.update(cx, |s, cx| s.open_settings(w, cx));
                shell.read(cx).settings_window(cx).unwrap()
            });
            let mut settings = VisualTestContext::from_window(handle, &app);
            scroll_click(&mut settings, "settings-tab-terminal");
            scroll_click(&mut settings, "term-osc-notifications");
            click(&mut settings, option);
            app.quit();
        }
        let (app, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| {
            cx.set_global(Capture::default());
            w.activate_window();
        });
        let tabs = ["background", "foreground"].map(|host| ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.activate_vault_host(host.into(), w, cx));
            w.render_frame(cx);
            shell.read(cx).active_tab_id.clone()
        }));
        assert_ne!(tabs[0], tabs[1]);
        for (index, tab) in [&tabs[0], &tabs[1], &tabs[1]].into_iter().enumerate() {
            let active = index != 1;
            let focused = index == 2;
            if !active {
                ui.deactivate_window();
            } else if focused {
                ui.update(|w, _| w.activate_window());
                // The same session's real-time notification limiter has a 400 ms gap.
                std::thread::sleep(Duration::from_millis(450));
            }
            let (id, session) = ui.read(|cx| {
                let wc = &shell.read(cx).workspace_controller;
                let id = wc.focused_session_id(tab, cx).unwrap();
                let session = wc.sessions.get_session(&id).unwrap();
                (id, session)
            });
            wait(&mut ui, "connected and focus settled", |ui| ui.read(|cx| {
                let s = session.read(cx);
                s.status == netcatty_terminal::SessionStatus::Connected
                    && s.pane_focused_in_active_window == focused
                    && cx.active_window().map(|w| w.window_id()) == active.then_some(shell.read(cx).input_owner)
            }));
            let body = format!("matrix-{mode}-{index}");
            let command = format!(r#"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive -Command "[Console]::Write([char]27 + ']777;notify;Matrix;{body}' + [char]7); [Console]::WriteLine('OSC' + 'Complete{index}')""#);
            ui.update(|w, cx| {
                assert_eq!(w.is_window_active(), active);
                assert_eq!(shell.read(cx).active_tab_id, tabs[1]);
            });
            ui.update(|_, cx| session.update(cx, |s, cx| {
                assert_eq!(s.config.osc_notifications, OscNotificationMode::parse(mode));
                s.send_input_local_only(bytes::Bytes::from(format!("{command}\r")), cx);
            }));
            wait(&mut ui, "output after OSC", |ui| ui.read(|cx| {
                session.read(cx).screen_snapshot_text(100).contains(&format!("OSCComplete{index}"))
            }));
            drain_osc_frame(&mut ui);
            assert_eq!(ui.read(|cx| session.read(cx).notifications.iter().any(|note| note.body == body)), mode != "off", "{body}");
            let deliver = mode == "always" || (mode == "unfocused" && !focused);
            assert_eq!(ToastHub::global().snapshot().iter().any(|t| t.message == body), deliver, "{body}");
            ui.update(|w, cx| {
                w.render_frame(cx);
                let calls = std::mem::take(&mut cx.global_mut::<Capture>().0);
                assert_eq!(calls, if deliver { vec![(id, "Matrix".into(), body.clone())] } else { vec![] }, "{body}");
                assert_eq!(cx.active_window().is_some(), active);
                assert_eq!(shell.read(cx).active_tab_id, tabs[1]);
                assert_eq!(session.read(cx).pane_focused_in_active_window, focused);
                // OSCComplete is ordinary visible output, independent of OSC delivery settings.
                assert_eq!(shell.read(cx).tab_has_session_activity(tab, cx), index == 0, "{body}");
            });
        }
        app.quit();
    }
}

#[cfg(windows)]
#[::core::prelude::v1::test]
#[ignore = "requires clicking a real synthetic Windows toast"]
fn windows_conpty_osc_activation_returns_to_source() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().into()).unwrap().update_settings(|s| {
        s.terminal_settings.osc_notifications = "unfocused".into();
    }).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(Host {
        id: "osc-local".into(), label: "Local".into(), hostname: "localhost".into(),
        protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
            netcatty_domain::models::BuiltInHostProtocol::Local,
        )),
        local_shell: Some("cmd.exe".into()),
        local_shell_args: Some(vec!["/d".into()]),
        ..Default::default()
    }).unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        cx.set_global(super::super::windows_osc::NativeProbe);
        shell.update(cx, |s, cx| {
            s.activate_vault_host("osc-local".into(), w, cx);
            s.on_split_action(true, cx);
        });
        w.render_frame(cx);
    });
    let ws = ui.read(|cx| {
        let s = shell.read(cx);
        s.workspace_controller.get_workspace(&s.active_tab_id).unwrap()
    });
    let (id, target) = ui.read(|cx| {
        let state = ws.read(cx);
        assert_eq!(state.panes.len(), 2);
        let id = state.panes.keys().find(|id| **id != state.focused_session_id).unwrap().clone();
        let target = shell.read(cx).workspace_controller.sessions.get_session(&id).unwrap();
        (id, target)
    });
    wait(&mut ui, "local ConPTY", |ui| ui.read(|cx| target.read(cx).status == netcatty_terminal::SessionStatus::Connected));
    ui.update(|_, cx| target.update(cx, |s, cx| {
        s.send_input_local_only(bytes::Bytes::from_static(br#"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe -NoProfile -NonInteractive -Command "[Console]::Write([char]27 + ']777;notify;Netcatty OSC 04d42;Return to synthetic pane' + [char]7)""#), cx);
        s.send_input_local_only(bytes::Bytes::from_static(b"\r"), cx);
    }));
    wait(&mut ui, "OSC777 from ConPTY", |_| ToastHub::global().snapshot().iter().any(|t| t.message == "Return to synthetic pane"));
    wait(&mut ui, "Windows toast click", |ui| ui.read(|cx| ws.read(cx).focused_session_id == id));
    app.quit();
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn locked_osc_pty_drops_private_messages_without_replay() {
    for mode in ["off", "unfocused", "always"] {
        let root = tempfile::tempdir().unwrap();
        SettingsRuntime::open_in_dir(root.path().into()).unwrap()
            .update_settings(|s| s.terminal_settings.osc_notifications = mode.into()).unwrap();
        let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
        let (tab, session) = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            let tab = s.tabs[0].id.clone();
            let id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, s.workspace_controller.sessions.get_session(&id).unwrap())
        }));
        wait(&mut ui, "local PTY", |ui| ui.read(|cx| {
            session.read(cx).status == netcatty_terminal::SessionStatus::Connected
        }));
        ui.deactivate_window();
        let before = ToastHub::global().snapshot().len();
        for (locked, body) in [(true, "Private"), (false, "Fresh")] {
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.app_locked = locked;
                s.clear_tab_session_activity(&tab, cx);
                cx.notify();
            }));
            ui.run_until_parked();
            assert!(ui.read(|cx| cx.active_window().is_none()));
            assert_eq!(ToastHub::global().snapshot().len(), before);
            assert!(app.shown_system_notifications().is_empty());
            // Split the completion marker so command echo cannot satisfy the wait.
            let command = format!("printf '\\033]777;notify;Lab;{body}\\aDONE%s\\n' {body}\r");
            ui.update(|_, cx| session.update(cx, |p, cx| {
                p.send_input_local_only(bytes::Bytes::from(command), cx);
            }));
            wait(&mut ui, body, |ui| ui.read(|cx| {
                session.read(cx).engine.screen_snapshot_text(24).contains(&format!("DONE{body}"))
            }));
            ui.run_until_parked();
            // The DONE marker remains visible output even with OSC delivery disabled.
            assert!(ui.read(|cx| shell.read(cx).tab_has_session_activity(&tab, cx)), "{mode} {body}");
            let notify = !locked && mode != "off";
            let toasts = ToastHub::global().snapshot();
            assert_eq!(toasts.len(), before + usize::from(notify), "{mode} {body}");
            if notify {
                assert_eq!(toasts.last().unwrap().message, "Fresh");
            }
            let out = app.shown_system_notifications();
            assert_eq!(out.len(), usize::from(notify), "{mode} {body}");
            if notify {
                assert_eq!(out[0].title.as_ref(), "Lab");
                assert_eq!(out[0].body.as_ref(), "Fresh");
                app.simulate_system_notification_response(gpui_kit::SystemNotificationResponse {
                    tag: out[0].tag.clone(), action_id: None,
                });
                ui.run_until_parked();
                assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), tab);
            }
        }
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn bell_and_osc_notifications_badge_background_tabs_and_gate_unfocused_toasts() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.osc_notifications = "unfocused".into();
        })
        .unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        });
        w.render_frame(cx);
    });
    let (tab1, sid1, tab2, sid2, sess1, sess2) = ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.tabs.len(), 2);
        let t1 = s.tabs[0].id.clone();
        let t2 = s.tabs[1].id.clone();
        let s1 = s.workspace_controller.focused_session_id(&t1, cx).unwrap();
        let s2 = s.workspace_controller.focused_session_id(&t2, cx).unwrap();
        (
            t1,
            s1.clone(),
            t2,
            s2.clone(),
            s.workspace_controller.sessions.get_session(&s1).unwrap(),
            s.workspace_controller.sessions.get_session(&s2).unwrap(),
        )
    });
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), tab2);
    wait(&mut ui, "both shells connected", |ui| {
        ui.read(|cx| {
            sess1.read(cx).status == netcatty_terminal::SessionStatus::Connected
                && sess2.read(cx).status == netcatty_terminal::SessionStatus::Connected
        })
    });

    // ConPTY can consume control sequences, so inject terminal output on Windows.
    ui.update(|_, cx| {
        for session in [&sess2, &sess1] {
            session.update(cx, |s, _cx| {
                #[cfg(windows)]
                s.engine.feed_bytes(b"\x07");
                #[cfg(not(windows))]
                s.send_input_local_only(bytes::Bytes::from_static(b"printf '\\a'\r"), _cx);
            });
        }
    });
    let dot1: &'static str = Box::leak(format!("tab-activity-dot-{tab1}").into_boxed_str());
    let dot2: &'static str = Box::leak(format!("tab-activity-dot-{tab2}").into_boxed_str());
    wait(&mut ui, "background tab1 receives bell activity badge", |ui| {
        ui.read(|cx| shell.read(cx).tab_has_session_activity(&tab1, cx))
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.tab_has_session_activity(&tab1, cx));
        assert!(!s.tab_has_session_activity(&tab2, cx));
    });
    assert!(ui.debug_bounds(dot1).is_some());
    assert!(ui.debug_bounds(dot2).is_none());

    // Switching to tab1 clears tab1's activity badge.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.select_tab(tab1.clone(), w, cx));
        w.render_frame(cx);
    });
    assert!(!ui.read(|cx| shell.read(cx).tab_has_session_activity(&tab1, cx)));
    assert!(ui.debug_bounds(dot1).is_none());

    // Unfocused OSC notification: suppressed on active focused pane (sess1), shown for background tab2.
    let before_toasts = ToastHub::global().snapshot().len();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_osc_notification(
                &sid1,
                netcatty_terminal::OscNotification {
                    title: Some("Active".into()),
                    body: "Suppressed".into(),
                },
                OscNotificationMode::Unfocused,
                true,
                Some(w.window_handle().window_id()),
                cx,
            );
        });
    });
    assert_eq!(ToastHub::global().snapshot().len(), before_toasts);

    ui.update(|_, cx| {
        sess2.update(cx, |s, _cx| {
            #[cfg(windows)]
            s.engine.feed_bytes(b"\x1b]777;notify;Build;Background Ready\x07");
            #[cfg(not(windows))]
            s.send_input_local_only(
                bytes::Bytes::from_static(b"printf '\\033]777;notify;Build;Background Ready\\a'\r"),
                _cx,
            );
        });
    });
    wait(&mut ui, "background OSC 777 toast delivered", |ui| {
        let _ = ui;
        ToastHub::global().snapshot().len() > before_toasts
    });
    let after_toasts = ToastHub::global().snapshot();
    assert_eq!(after_toasts.len(), before_toasts + 1);
    assert_eq!(after_toasts.last().unwrap().title.as_deref(), Some("Build"));
    assert_eq!(after_toasts.last().unwrap().message, "Background Ready");
    assert!(ui.read(|cx| shell.read(cx).tab_has_session_activity(&tab2, cx)));

    ui.update(|_, cx| shell.update(cx, |s, cx| {
        for locked in [true, false] {
            s.app_locked = locked;
            for mode in [OscNotificationMode::Off, OscNotificationMode::Unfocused, OscNotificationMode::Always] {
                s.clear_tab_session_activity(&tab2, cx);
                s.osc_notification_limiter = Default::default();
                let before = ToastHub::global().snapshot().len();
                s.handle_osc_notification(
                    &sid2,
                    netcatty_terminal::OscNotification { title: Some("Lab".into()), body: "Synthetic".into() },
                    mode, false, None, cx,
                );
                let enabled = mode != OscNotificationMode::Off;
                assert_eq!(s.tab_has_session_activity(&tab2, cx), enabled);
                assert_eq!(ToastHub::global().snapshot().len(), before + usize::from(enabled && !locked));
            }
        }
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn open_url_for_session_routes_internal_host_browser_or_external_opener() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let external_urls = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let external_rec = std::sync::Arc::clone(&external_urls);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_external_url = Some(std::sync::Arc::new(move |url| {
                external_rec.lock().push(url.to_owned());
                Ok(())
            }));
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        });
        w.render_frame(cx);
    });
    let sid = ui.read(|cx| {
        let s = shell.read(cx);
        s.workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap()
    });

    let cb = ui.read(|cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        ws.read(cx).panes[&sid]
            .read(cx)
            .callbacks
            .on_open_url_for_session
            .clone()
            .expect("TerminalViewCallbacks::on_open_url_for_session must be wired")
    });

    // open_internal = true via wired TerminalViewCallbacks -> opens SidePanelTool::HostBrowser and navigates.
    ui.update(|_, cx| cb(&sid, "https://example.test/docs".into(), true, cx));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.side_panel_state.open);
        assert_eq!(
            s.side_panel_state.focused_tool(),
            Some(SidePanelTool::HostBrowser)
        );
        assert_eq!(s.side_panel_state.browser.url, "https://example.test/docs");
        assert_eq!(s.side_panel_state.browser.tabs.len(), 1);
        assert_eq!(
            s.browser_address_input.read(cx).value(),
            "https://example.test/docs"
        );
    });

    // Second distinct URL opens a second HostBrowser tab.
    ui.update(|_, cx| cb(&sid, "https://example.test/next".into(), true, cx));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.side_panel_state.browser.url, "https://example.test/next");
        assert_eq!(s.side_panel_state.browser.tabs.len(), 2);
        assert_eq!(
            s.browser_address_input.read(cx).value(),
            "https://example.test/next"
        );
    });

    // open_internal = false (linkBrowser = system) -> invokes external opener without adding tabs.
    ui.update(|_, cx| cb(&sid, "https://external.example/open".into(), false, cx));
    ui.run_until_parked();
    assert_eq!(
        external_urls.lock().as_slice(),
        &["https://external.example/open".to_string()]
    );
    assert_eq!(
        ui.read(|cx| shell.read(cx).side_panel_state.browser.tabs.len()),
        2
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn sibling_terminal_entry_points_sync_custom_terminal_config() {
    let root = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(root.path().to_owned())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.scrollback = 4321;
            s.terminal_settings.link_modifier = "ctrl".into();
            s.terminal_settings.osc52_clipboard = "prompt".into();
            s.terminal_settings.host_info_bar_title_mode = "label".into();
            s.terminal_settings.keyword_highlight_enabled = true;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    for id in ["local-a", "local-b"] {
        vault
            .upsert_host(Host {
                id: id.into(),
                label: id.into(),
                hostname: "localhost".into(),
                protocol: Some(netcatty_domain::models::HostProtocol::BuiltIn(
                    netcatty_domain::models::BuiltInHostProtocol::Local,
                )),
                local_shell: Some("/bin/sh".into()),
                local_shell_args: Some(vec!["-i".into()]),
                ..Default::default()
            })
            .unwrap();
    }
    let mut payload = vault.payload().clone();
    payload.snippets.push(
        serde_json::from_value(serde_json::json!({
            "id": "snip-a",
            "label": "Snippet A",
            "command": "echo ok",
            "targets": ["local-a"]
        }))
        .unwrap(),
    );
    vault.replace_payload(payload).unwrap();

    let assert_cfg = |session: &Entity<netcatty_terminal::TerminalSessionEntity>, cx: &App, label: &str| {
        let s = session.read(cx);
        assert_eq!(s.config.scrollback, 4321, "{label}: scrollback");
        assert_eq!(s.config.link_modifier, LinkModifier::Ctrl, "{label}: link_modifier");
        assert_eq!(s.config.osc52_clipboard, Osc52Policy::Prompt, "{label}: osc52");
        assert_eq!(
            s.config.host_info_bar_title_mode,
            HostInfoBarTitleMode::Label,
            "{label}: host_info_bar_title_mode"
        );
        assert!(s.highlight_enabled, "{label}: highlight_enabled");
    };

    let (app, shell, mut ui) = window(root.path());
    let ws_id = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            // 1. create_workspace_targets (`workspace_add.rs`)
            let ws_id = s
                .create_workspace_targets(false, &["local-a".into()], cx)
                .unwrap()
                .unwrap();
            let ws_sid = s.workspace_controller.focused_session_id(&ws_id, cx).unwrap();
            assert_cfg(
                &s.workspace_controller.sessions.get_session(&ws_sid).unwrap(),
                cx,
                "create_workspace_targets",
            );

            // 2. run_vault_snippet (`vault_snippet_run.rs`)
            s.run_vault_snippet("snip-a", cx).unwrap();
            let snip_tab = s.active_tab_id.clone();
            let snip_sid = s
                .workspace_controller
                .focused_session_id(&snip_tab, cx)
                .unwrap();
            assert_cfg(
                &s.workspace_controller.sessions.get_session(&snip_sid).unwrap(),
                cx,
                "run_vault_snippet",
            );

            // 3. single-tab activate (`shell.rs`)
            s.activate_vault_host("local-b".into(), w, cx);
            let single_tab = s.active_tab_id.clone();
            let single_sid = s
                .workspace_controller
                .focused_session_id(&single_tab, cx)
                .unwrap();
            assert_cfg(
                &s.workspace_controller.sessions.get_session(&single_sid).unwrap(),
                cx,
                "activate_vault_host",
            );
            ws_id
        })
    });
    app.quit();

    // 4. restore_terminal_workspace (`workspace_restore.rs` / `restore.rs`)
    let (app2, shell2, mut ui2) = window(root.path());
    ui2.update(|w, cx| {
        shell2.update(cx, |s, cx| {
            s.select_tab(ws_id.clone(), w, cx);
            let sid = s.workspace_controller.focused_session_id(&ws_id, cx).unwrap();
            assert_cfg(
                &s.workspace_controller.sessions.get_session(&sid).unwrap(),
                cx,
                "restore_terminal_workspace",
            );
        });
    });
    app2.quit();
}

#[::core::prelude::v1::test]
fn host_highlight_toolbar_edits_saved_rules_without_copying_global_rules() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(Host {
        id: "highlight-host".into(),
        label: "Example".into(),
        hostname: "example.invalid".into(),
        ..Default::default()
    }).unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    let session = ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            s.workspace_controller.sessions.get_session(&sid).unwrap()
        })
    });
    // Exercise the normal toolbar and callback path without a network connection.
    ui.update(|w, cx| {
        session.update(cx, |s, cx| {
            s.protocol = "ssh".into();
            s.host_id = Some("highlight-host".into());
            s.ephemeral_host = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let saved = || VaultRuntime::open_in_dir(root.path().into(), true).unwrap()
        .find_domain_host("highlight-host").unwrap().extras.clone();
    click(&mut ui, "terminal-toolbar-Highlight");
    assert!(ui.debug_bounds("host-highlight-clear").is_none());
    let before = saved();
    click(&mut ui, "host-highlight-name");
    ui.simulate_input("\u{feff} Gateway \u{feff}");
    click(&mut ui, "host-highlight-pattern");
    ui.simulate_input("\u{feff} gateway \u{feff}");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert_eq!(saved(), before);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-highlight-add");
    let fields = saved();
    assert_eq!(fields["keywordHighlightEnabled"], true);
    let rules = fields["keywordHighlightRules"].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["label"], "Gateway");
    assert_eq!(rules[0]["patterns"][0], "gateway");
    assert_eq!(rules[0]["color"], "#F87171");
    let has_rule = |ui: &mut VisualTestContext, label: &str| {
        ui.read(|cx| session.read(cx).highlight_rules.iter().any(|r| r.label == label))
    };
    assert!(has_rule(&mut ui, "Gateway"));
    click(&mut ui, "host-highlight-enabled");
    assert!(!has_rule(&mut ui, "Gateway"));
    assert_eq!(saved()["keywordHighlightRules"].as_array().unwrap().len(), 1);
    click(&mut ui, "host-highlight-clear");
    let fields = saved();
    assert_eq!(fields["keywordHighlightEnabled"], false);
    assert_eq!(fields["keywordHighlightRules"], serde_json::json!([]));
    assert!(ui.debug_bounds("host-highlight-clear").is_none());
    ui.read(|cx| assert!(session.read(cx).highlight_rules.iter().any(|r| r.id == "error")));
    app.quit();
}

#[::core::prelude::v1::test]
fn bell_activity_is_scoped_to_the_whole_workspace_and_cleared_on_return() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.on_split_action(true, cx);
            let tab = s.active_tab_id.clone();
            let workspace = s.workspace_controller.get_workspace(&tab).unwrap();
            let panes = workspace.read(cx).root.collect_session_ids();
            assert_eq!(panes.len(), 2);

            // Even the unfocused pane is visible in the active workspace.
            for id in &panes {
                s.mark_session_activity(id, cx);
            }
            assert!(!s.tab_has_session_activity(&tab, cx));

            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            for id in &panes {
                s.mark_session_activity(id, cx);
                s.mark_session_activity(id, cx);
                assert!(s.tab_has_session_activity(&tab, cx));
            }
            assert_eq!(s.session_activity.len(), 2);
            s.select_tab(tab.clone(), w, cx);
            assert!(!s.tab_has_session_activity(&tab, cx));
            assert!(s.session_activity.is_empty());
            s.workspace_controller.close_all(cx);
        });
    });
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn plain_pty_output_marks_only_the_background_tab_until_selected() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    let (tab, session) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        let tab = s.active_tab_id.clone();
        let id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
        (tab, s.workspace_controller.sessions.get_session(&id).unwrap())
    }));
    wait(&mut ui, "local PTY ready", |ui| ui.read(|cx| {
        session.read(cx).status == netcatty_terminal::SessionStatus::Connected
    }));
    for (marker, background) in [("Front", false), ("Back", true)] {
        ui.update(|w, cx| {
            if background {
                shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            }
            session.update(cx, |s, cx| {
                let command = format!("printf 'Plain%s\\n' {marker}\r");
                s.send_input_local_only(bytes::Bytes::from(command), cx);
            });
        });
        wait(&mut ui, &format!("visible {marker} output without a bell or OSC notification"), |ui| ui.read(|cx| {
            // The active tab can be resized beyond 24 rows before its first prompt.
            session.read(cx).engine.screen_snapshot_text(300).contains(&format!("Plain{marker}"))
                && shell.read(cx).tab_has_session_activity(&tab, cx) == background
        }));
    }
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(tab.clone(), w, cx);
        assert!(!s.tab_has_session_activity(&tab, cx));
        s.workspace_controller.close_all(cx);
    }));
    app.quit();
}
