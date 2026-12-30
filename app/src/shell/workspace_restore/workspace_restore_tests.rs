use super::*;

#[cfg(feature = "ui-tests")]
#[::core::prelude::v1::test]
fn blocked_restore_never_uses_a_recorded_address_or_local_shell() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            let mut host = netcatty_domain::models::Host {
                id: "blocked".into(), label: "Blocked".into(), hostname: "localhost".into(),
                ..Default::default()
            };
            host.extras.insert("gpuiUnverifiedHost".into(), true.into());
            data.hosts.push(host);
            vault.replace_payload(data).unwrap();
            let mut pane: SessionRestoreTab = serde_json::from_value(serde_json::json!({
                "tabId":"pane", "title":"snapshot", "protocol":"ssh", "hostId":"blocked",
                "address":"ops@recorded.invalid", "selectedPort":22
            })).unwrap();
            assert!(s.pane_launch_from_restore("workspace", &pane).is_none());
            pane.protocol = "local".into();
            assert!(s.pane_launch_from_restore("workspace", &pane).is_none());
            pane.protocol = "ssh".into();
            pane.host_id = Some("deleted".into());
            assert!(matches!(s.pane_launch_from_restore("workspace", &pane), Some(TerminalLaunchSpec::Ssh(_))));
        });
    });
}

#[::core::prelude::v1::test]
fn local_copy_prefers_live_shell_over_pty_leader_and_saved_hint() {
    use snapshot::local_copy_directory;
    let saved = Some("/saved");
    let live = local_copy_directory(Some("/nested"), saved, || panic!("unexpected PID probe"));
    assert_eq!(live.as_deref(), Some("/nested"));
    let probed = local_copy_directory(None, saved, || Some("/leader".into()));
    assert_eq!(probed.as_deref(), Some("/leader"));
    assert_eq!(local_copy_directory(None, saved, || None).as_deref(), saved);
}

#[::core::prelude::v1::test]
fn restored_directory_uses_resolved_pty_and_fallback_device_type() {
    for (program, expected) in [
        (Some("/bin/zsh"), true),
        (Some("pwsh"), false),
        (Some(r"C:\Windows\SYSTEM32\cmd.EXE"), false),
        (Some(r"C:\PowerShell\PowerShell.exe"), false),
        (Some("/usr/local/bin/pwsh"), false),
        (None, false),
    ] {
        let launch = TerminalLaunchSpec::Local(LocalPtyConfig {
            program: program.map(str::to_owned),
            ..Default::default()
        });
        assert_eq!(restore::supports_restored_directory(&launch), expected, "{program:?}");
    }
    for is_network_device in [false, true] {
        let launch = TerminalLaunchSpec::Ssh(SshConnectConfig {
            is_network_device,
            ..Default::default()
        });
        assert_eq!(restore::supports_restored_directory(&launch), !is_network_device);
    }
}


#[cfg(all(test, feature = "ui-tests", unix))]
mod tests {
    use super::super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_terminal::backend::SessionStatus;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn workspace_focus_sidebar_width_reads_legacy_local_storage_and_bounds() {
        use netcatty_terminal::workspace::FocusSidebarWidth;
        use serde_json::json;
        assert_eq!(FocusSidebarWidth::from_saved(None).0, 224.);
        for (saved, expected) in [
            (json!(308), 308.), (json!("  +289.75px"), 289.),
            (json!("-15"), 160.), (json!(1002), 480.),
            (json!("bad"), 224.), (json!(false), 224.), (json!(""), 224.),
        ] {
            assert_eq!(FocusSidebarWidth::from_saved(Some(&saved)).0, expected, "{saved}");
        }
    }

    #[cfg(target_os = "macos")]
    #[::core::prelude::v1::test]
    #[ignore = "requires a disposable Electron profile"]
    fn desktop_session_window_mounts_focus_order_and_reopens_empty_chat_workspace() {
        use crate::shell::ui_test_support::offline_window;
        use netcatty_terminal::workspace::WorkspaceViewMode;
        let root = tempfile::tempdir().unwrap();
        let profile = tempfile::tempdir().unwrap();
        let _guard = crate::runtime::vault_runtime::desktop_session_fixture(profile.path(), root.path());
        for _ in 0..2 {
            let (app, shell, mut ui) = offline_window(root.path());
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.mount_restored_terminals(cx);
                    assert_eq!(s.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["empty", "grid"]);
                    assert_eq!(s.active_tab_id, "grid");
                    let grid = s.workspace_controller.get_workspace("grid").unwrap();
                    let grid = grid.read(cx);
                    assert_eq!(grid.view_mode, WorkspaceViewMode::Focus);
                    assert_eq!(grid.root.collect_session_ids(), ["a", "b"]);
                    assert_eq!(grid.focused_session_id, "b");
                    assert_eq!(grid.resolved_focus_session_order(), ["b", "a"]);
                    assert_eq!(grid.anchor_chat_id.as_deref(), Some("chat-grid"));
                    assert_eq!(grid.custom_name.as_deref(), Some("实验室"));
                    let a = s.workspace_controller.sessions.get_session("a").unwrap();
                    assert_eq!(a.read(cx).session_font_size, Some(19.));
                    assert_eq!(a.read(cx).encoding, "gb18030");
                    assert_eq!(s.workspace_controller.sessions.get_session("b").unwrap().read(cx).protocol, "local");
                    assert_eq!(a.read(cx).custom_name.as_deref(), Some("研发"));
                    s.persist_session_tabs(cx);
                    let saved = s.settings_runtime.as_ref().unwrap().load_session_restore().unwrap();
                    assert_eq!(saved.workspaces["empty"].anchor_chat_id.as_deref(), Some("chat-empty"));
                    assert!(saved.workspaces["empty"].panes.is_empty());
                });
                w.render_frame(cx);
            });
            app.quit();
        }
    }

    #[::core::prelude::v1::test]
    fn restored_roaming_drop_policy_uses_declaration_after_host_edits() {
        use netcatty_domain::protocol::TerminalDropMode;
        use serde_json::json;
        use std::net::TcpListener;

        let profile = tempfile::tempdir().unwrap();
        let root = profile.path();
        let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
        let ssh_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let et_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let ssh_port = ssh_listener.local_addr().unwrap().port();
        let et_port = et_listener.local_addr().unwrap().port();
        drop((ssh_listener, et_listener));
        let legacy_choice = format!("tab-{}", uuid::Uuid::new_v4());
        let cases = [
            ("bare-mosh", "mosh", ssh_port, None, TerminalDropMode::RemoteFiles),
            ("bare-et", "et", et_port, None, TerminalDropMode::RemoteFiles),
            (legacy_choice.as_str(), "mosh", ssh_port, None, TerminalDropMode::Zmodem),
            ("chosen-et", "et", et_port, Some(json!({"protocol":"ssh","etEnabled":true})), TerminalDropMode::Zmodem),
        ];
        let mut tabs = Vec::new();
        for (id, protocol, port, transport, _) in &cases {
            let stored_protocol = if transport.is_some() { "ssh" } else { *protocol };
            vault.upsert_host(serde_json::from_value(json!({
                "id": format!("{id}-host"), "label": id, "protocol": stored_protocol,
                "hostname": "127.0.0.1", "username": "fixture", "port": ssh_port, "etPort": et_port,
            })).unwrap()).unwrap();
            let mut tab = json!({
                "tabId": id, "hostId": format!("{id}-host"), "title": id,
                "protocol": protocol, "address": "127.0.0.1", "selectedPort": port,
            });
            if let Some(selection) = transport {
                tab["sshTransport"] = selection.clone();
                tab["networkTarget"] = json!({"hostname":"127.0.0.1","username":"fixture","port":ssh_port});
            }
            tabs.push(tab);
        }
        SettingsRuntime::open_in_dir(root.to_owned()).unwrap().update_settings(|settings| {
            settings.extras.insert("systemPrefs".into(), json!({"restorePreviousSession":true}));
        }).unwrap();
        std::fs::write(root.join("session-restore.json"),
                       json!({"tabs":tabs,"activeTabId":"bare-mosh","savedAtMs":0}).to_string()).unwrap();
        let (_app, shell, mut ui) = window(root);
        ui.update(|_, cx| shell.update(cx, |shell, cx| {
            shell.mount_restored_terminals(cx);
            for (id, protocol, _, _, mode) in cases {
                let host = shell.vault_runtime.as_ref().unwrap()
                    .find_domain_host(&format!("{id}-host")).unwrap().clone();
                let sid = shell.workspace_controller.focused_session_id(id, cx).unwrap();
                let entity = shell.workspace_controller.sessions.get_session(&sid).unwrap();
                let spec = shell.workspace_controller.sessions.session_launch_spec(&sid).unwrap();
                assert_eq!(spec.protocol_badge(), protocol);
                assert_eq!(spec.ssh_config().unwrap().port, ssh_port);
                assert_eq!(entity.read(cx).file_drop_policy.mode, mode, "{id} after restore");
                shell.refresh_host_terminal_appearance(&host, cx);
                assert_eq!(entity.read(cx).file_drop_policy.mode, mode, "{id} after refreshing the host");
            }
        }));
    }

    #[cfg(target_os = "macos")]
    #[::core::prelude::v1::test]
    fn cold_restored_terminal_uses_monospace_before_a_second_tab_opens() {
        let profile = tempfile::tempdir().unwrap();
        let root = profile.path();
        SettingsRuntime::open_in_dir(root.into())
            .unwrap()
            .update_settings(|settings| {
                settings.terminal_font_family = "jetbrains-mono".into();
                settings.terminal_font_size = 13.;
            })
            .unwrap();
        std::fs::write(
            root.join("session-restore.json"),
            serde_json::to_vec(&serde_json::json!({
                "savedAtMs": 0, "activeTabId": "restored", "tabs": [{
                    "tabId": "restored", "title": "Restored", "protocol": "local",
                    "localShell": "/bin/sh", "localShellArgs": ["-i"], "localStartDir": root
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let test = TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        );
        test.update(|cx| crate::assets::register_startup_fonts(cx));
        let (app, shell, mut ui) = crate::shell::ui_test_support::window_with_app(root, test);
        until(&mut ui, "restore the first terminal", |ui| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session("sess-restored")
                    .is_some()
            })
        });
        let measure = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                w.render_frame(cx);
                let session = shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session("sess-restored")
                    .unwrap();
                let config = session.read(cx).resolved_config(cx);
                assert_eq!(config.font_family, "JetBrains Mono");
                let text = w.text_system();
                let face = text.resolve_font(&font(config.font_family));
                let size = px(config.font_size);
                let width = |ch| text.advance(face, size, ch).unwrap().width;
                (
                    width('M'),
                    width('i'),
                    text.ascent(face, size).abs() + text.descent(face, size).abs(),
                )
            })
        };
        let first = measure(&mut ui);
        ui.update(|_, cx| shell.update(cx, |s, cx| s.start_local_tab(None, cx)));
        let second = measure(&mut ui);
        app.quit();
        eprintln!(
            "Restored glyph metrics before and after opening another tab: {first:?} -> {second:?}"
        );
        assert_eq!(
            first, second,
            "a new tab changed the restored terminal's glyph measurements"
        );
        assert_eq!(
            first.0, first.1,
            "the first terminal must have equal-width letters"
        );
    }

    #[::core::prelude::v1::test]
    fn restored_local_startup_uses_current_command_and_restores_cwd_before_its_first_write() {
        let profile = tempfile::tempdir().unwrap();
        // pwd -P resolves aliases such as macOS /var -> /private/var.
        let physical = profile.path().canonicalize().unwrap();
        let root = physical.as_path();
        let start = root.join("launch");
        let moved = root.join("changed 'directory");
        std::fs::create_dir(&start).unwrap();
        std::fs::create_dir(&moved).unwrap();
        let marker = root.join("runs");
        let mut host: netcatty_domain::models::Host = serde_json::from_value(serde_json::json!({
            "id":"saved","label":"Saved","hostname":"localhost","protocol":"local",
            "localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir": start,
            "startupCommand": format!("echo initial >> '{}'", marker.display()),
        }))
        .unwrap();
        let (app, shell, mut ui) = window(root);
        let id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.settings_runtime
                    .as_mut()
                    .unwrap()
                    .update_settings(|state| {
                        state.terminal_settings.startup_command_delay_ms = 0;
                        state.extras.insert(
                            "systemPrefs".into(),
                            serde_json::json!({"restoreTerminalCwd":true}),
                        );
                    })
                    .unwrap();
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .upsert_host(host.clone())
                    .unwrap();
                let id = s
                    .create_workspace_targets(false, &["saved".into()], cx)
                    .unwrap()
                    .unwrap();
                s.select_tab(id.clone(), w, cx);
                id
            })
        });
        until(&mut ui, "initial saved command", |_| {
            std::fs::read_to_string(&marker).is_ok_and(|text| text == "initial\n")
        });
        ui.update(|_, cx| shell.read(cx).persist_session_tabs(cx));
        app.quit();
        let file = root.join("session-restore.json");
        let original: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        host.startup_command = Some(format!("pwd -P >> '{}'", marker.display()));
        VaultRuntime::open_in_dir(root.into(), true)
            .unwrap()
            .upsert_host(host.clone())
            .unwrap();
        for (legacy, restore) in [(false, true), (true, true), (false, false)] {
            SettingsRuntime::open_in_dir(root.into()).unwrap().update_settings(|s| {
                s.extras.insert("systemPrefs".into(), serde_json::json!({"restoreTerminalCwd":restore}));
            }).unwrap();
            let first_dir = if restore { &moved } else { &start };
            let mut disk = original.clone();
            // The background shell should start even when the Vault tab is selected on launch.
            disk["activeTabId"] = serde_json::json!(VAULT_TAB_ID);
            let panes = disk["workspaces"][&id]["panes"].as_object_mut().unwrap();
            let (sid, pane) = panes.iter_mut().next().unwrap();
            let sid = sid.clone();
            pane["lastCwd"] = if legacy {
                // Electron trims a BOM from imported directory hints before cd.
                serde_json::json!(format!("\u{feff}{}\u{feff}", moved.display()))
            } else {
                serde_json::json!(moved)
            };
            if legacy {
                pane.as_object_mut()
                    .unwrap()
                    .remove("launchTarget")
                    .unwrap();
            }
            std::fs::write(&file, serde_json::to_vec(&disk).unwrap()).unwrap();
            std::fs::write(&marker, "").unwrap();
            let (app, shell, mut ui) = window(root);
            until(&mut ui, "restored cwd changed before startup", |_| {
                std::fs::read_to_string(&marker)
                    .is_ok_and(|text| text == format!("{}\n", first_dir.display()))
            });
            ui.read(|cx| assert_eq!(shell.read(cx).active_tab_id, VAULT_TAB_ID));
            // An ordinary second reconnect starts in the saved directory without replaying the restore cd.
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| assert!(s.reconnect_terminal_session(&sid, cx)))
            });
            until(
                &mut ui,
                "second PTY used the original launch directory",
                |_| {
                    std::fs::read_to_string(&marker).is_ok_and(|text| {
                        text == format!("{}\n{}\n", first_dir.display(), start.display())
                    })
                },
            );
            app.quit();
        }
    }

    #[::core::prelude::v1::test]
    fn failed_local_restore_does_not_replay_the_old_directory_on_manual_retry() {
        use std::os::unix::fs::symlink;
        let profile = tempfile::tempdir().unwrap();
        // pwd -P resolves aliases such as macOS /var -> /private/var.
        let physical = profile.path().canonicalize().unwrap();
        let root = physical.as_path();
        let marker = root.join("pwd");
        let program = root.join("saved-shell");
        let moved = root.join("moved");
        std::fs::create_dir(&moved).unwrap();
        let host: netcatty_domain::models::Host = serde_json::from_value(serde_json::json!({
            "id":"saved","label":"Saved","hostname":"localhost","protocol":"local",
            "localShell":program,"localShellArgs":["-i"],"localStartDir":root,
            "startupCommand": format!("pwd -P > '{}'", marker.display()),
        }))
        .unwrap();
        VaultRuntime::open_in_dir(root.into(), true)
            .unwrap()
            .upsert_host(host)
            .unwrap();
        SettingsRuntime::open_in_dir(root.into())
            .unwrap()
            .update_settings(|s| {
                s.extras.insert(
                    "systemPrefs".into(),
                    serde_json::json!({"restoreTerminalCwd":true}),
                );
                s.terminal_settings.startup_command_delay_ms = 0;
            })
            .unwrap();
        std::fs::write(root.join("session-restore.json"), serde_json::to_vec(&serde_json::json!({
            "savedAtMs":0,"activeTabId":"saved-tab","tabs":[{"tabId":"saved-tab","hostId":"saved",
            "title":"Saved","protocol":"local","localShell":program,"localShellArgs":["-i"],
            "localStartDir":root,"lastCwd":moved}]
        })).unwrap()).unwrap();
        let (app, shell, mut ui) = window(root);
        let sid = "sess-saved-tab";
        until(&mut ui, "initial PTY spawn failed", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session(sid)
                    .is_some_and(|s| s.read(cx).status == SessionStatus::Error)
            })
        });
        assert!(!marker.exists());
        symlink("/bin/sh", program).unwrap();
        ui.update(|_, cx| shell.update(cx, |s, cx| assert!(s.reconnect_terminal_session(sid, cx))));
        until(
            &mut ui,
            "regular retry used the original working directory",
            |_| {
                std::fs::read_to_string(&marker)
                    .is_ok_and(|s| s.trim_end() == root.to_str().unwrap())
            },
        );
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn local_startup_resolves_vault_edits_before_attachment_without_switching_dial_targets() {
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        let marker = profile.path().join("startup");
        let mut sessions = Vec::new();
        for (id, args, edited_args, old_command, expected) in [
            (
                "command-added",
                Some(vec!["-i"]),
                vec!["-i"],
                false,
                Some("new"),
            ),
            (
                "changed-known-args",
                Some(vec!["-i"]),
                vec!["-l"],
                true,
                None,
            ),
            ("empty-args", Some(vec![]), vec!["-i"], true, None),
            ("changed-unknown-args", None, vec!["-i"], true, Some("old")),
            ("unknown-no-command", None, vec!["-i"], false, None),
        ] {
            let sid = ui.update(|_, cx| shell.update(cx, |s, cx| {
                s.settings_runtime.as_mut().unwrap().update_settings(|cfg| cfg.terminal_settings.startup_command_delay_ms=0).unwrap();
                let command = |label| format!("echo {id}-{label} >> '{}'", marker.display());
                let mut host: netcatty_domain::models::Host = serde_json::from_value(serde_json::json!({
                    "id":id,"label":id,"hostname":"localhost","protocol":"local","localShell":"/bin/sh",
                    "localStartDir":profile.path(),"localShellArgs":args,"startupCommand":old_command.then(||command("old")),
                })).unwrap();
                s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
                let ws = s.create_workspace_targets(false, &[id.to_owned()], cx).unwrap().unwrap();
                // GPUI has not delivered the attachment to the renderer yet.
                host.local_shell_args = Some(edited_args.into_iter().map(str::to_owned).collect());
                host.startup_command = Some(command("new"));
                s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                s.workspace_controller.focused_session_id(&ws, cx).unwrap()
            }));
            sessions.push((id, sid, expected));
        }
        until(&mut ui, "all five PTYs attached", |ui| {
            ui.read(|cx| {
                sessions.iter().all(|(_, id, _)| {
                    shell
                        .read(cx)
                        .workspace_controller
                        .sessions
                        .get_session(id)
                        .is_some_and(|s| s.read(cx).status == SessionStatus::Connected)
                })
            })
        });
        until(
            &mut ui,
            "both matching and fallback commands executed",
            |_| std::fs::read_to_string(&marker).is_ok_and(|s| s.lines().count() >= 2),
        );
        // Every new shell must accept independent input, including the cases with no command.
        for (name, sid, _) in &sessions {
            let barrier = profile.path().join(name);
            ui.update(|_, cx| {
                let session = shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .get_session(sid)
                    .unwrap();
                session.update(cx, |s, cx| {
                    s.send_input_local_only(
                        bytes::Bytes::from(format!("tty > '{}'\r", barrier.display())),
                        cx,
                    )
                });
            });
            until(&mut ui, "live PTY accepted input after startup", |_| {
                std::fs::read_to_string(&barrier).is_ok_and(|s| s.trim().starts_with("/dev/"))
            });
        }
        let records = std::fs::read_to_string(marker).unwrap();
        let mut records: Vec<_> = records.lines().collect();
        records.sort_unstable();
        let mut expected: Vec<_> = sessions
            .iter()
            .filter_map(|(name, _, cmd)| cmd.map(|c| format!("{name}-{c}")))
            .collect();
        expected.sort_unstable();
        assert_eq!(records, expected);
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn unresolved_saved_host_never_restores_or_copies_a_direct_route() {
        use netcatty_domain::{FileVaultStore, VaultStore};
        let root = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id":"saved","label":"Saved","protocol":"telnet","hostname":"127.0.0.1",
            "port":port,"telnetPort":port,"group":"Team"
        })).unwrap()).unwrap();
        let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host("saved".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            s.workspace_controller.sessions.disconnect_session(&sid, cx);

            // Simulate opening a profile on a device lacking its group credentials.
            let store = FileVaultStore::with_dir(root.path().into());
            let mut data = store.load_snapshot().unwrap();
            data.payload.group_configs = serde_json::from_value(serde_json::json!([{
                "path":"Team","hostChain":{"hostIds":["gateway"]},
                "gpuiSealedGroupPassword":"fixture-unreadable"
            }])).unwrap();
            store.save_snapshot(&data).unwrap();
            s.vault_runtime = Some(vault.reopen().unwrap());
            assert!(s.vault_runtime.as_ref().unwrap().connection_groups("Team").is_err());
            assert!(s.cloned_pane_for_workspace(&tab, &sid, TerminalCopyAction::Copy, cx).is_none());
            assert!(!s.reconnect_terminal_session(&sid, cx));

            let mut pane: SessionRestoreTab = serde_json::from_value(serde_json::json!({
                "tabId":"pane","hostId":"saved","protocol":"ssh","title":"Saved",
                "networkTarget":{"hostname":"127.0.0.1","username":"fixture","port":2222}
            })).unwrap();
            assert!(s.pane_launch_from_restore("workspace", &pane).is_none());
            pane.host_id = Some("removed".into());
            assert!(matches!(s.pane_launch_from_restore("workspace", &pane),
                Some(TerminalLaunchSpec::Ssh(c)) if c.port == 2222 && c.password.is_none()));
        }));
    }

    #[::core::prelude::v1::test]
    fn saved_workspace_pane_protocols_use_their_endpoints_and_login_settings() {
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        ui.update(|_, cx| shell.update(cx, |s, _| {
            let host: netcatty_domain::models::Host = serde_json::from_value(serde_json::json!({
                "id": "mixed-host", "label": "Mixed", "hostname": "127.0.0.1", "protocol":"ssh",
                "port": 2202, "username":"ssh-user", "telnetUsername":"telnet-user"
            })).unwrap();
            s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
            s.transient_hosts.insert("ws".into(), super::super::host_protocol::session_override(host, HostProtocol::Telnet, 2309));
            s.selected_protocol_ports.insert("ws".into(), (HostProtocol::Telnet, 2309));
            let restore = |protocol: &str, port: Option<u16>| {
                let pane: SessionRestoreTab = serde_json::from_value(serde_json::json!({
                    "tabId":"pane", "hostId":"mixed-host", "title":"Mixed", "protocol":protocol, "selectedPort":port
                })).unwrap();
                s.pane_launch_from_restore("ws", &pane)
            };
            assert!(matches!(restore("ssh", Some(2212)), Some(TerminalLaunchSpec::Ssh(c))
                if c.port == 2212 && c.username == "ssh-user"));
            assert!(matches!(restore("telnet", Some(2322)), Some(TerminalLaunchSpec::Telnet(c))
                if c.port == 2322 && c.username.as_deref() == Some("telnet-user")));
            assert!(matches!(restore("telnet", None), Some(TerminalLaunchSpec::Telnet(c)) if c.port == 2309));
            assert!(matches!(restore("mosh", Some(2221)), Some(TerminalLaunchSpec::Mosh(c))
                if c.port == 2221 && c.ssh.as_ref().is_some_and(|ssh| ssh.port == 2221)));
            assert!(matches!(restore("et", Some(2029)), Some(TerminalLaunchSpec::EternalTerminal(c))
                if c.et_port == 2022 && c.ssh.as_ref().is_some_and(|ssh| ssh.port == 2202)));
            assert!(restore("plugin:unknown", Some(22)).is_none());
            let mut edited = s.vault_runtime.as_ref().unwrap().find_domain_host("mixed-host").unwrap().clone();
            edited.telnet_port = Some(2444);
            edited.et_port = Some(2445);
            s.vault_runtime.as_mut().unwrap().upsert_host(edited).unwrap();
            let mut snapshot: SessionRestoreTab = serde_json::from_value(serde_json::json!({
                "tabId":"remote", "title":"Server", "protocol":"telnet", "hostId":"mixed-host",
                "address":"legacy-user@localhost", "selectedPort":2333,
                "networkTarget":{"hostname":"localhost","username":"legacy-user","port":2202}
            })).unwrap();
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::Telnet(c)) if c.port == 2444));
            snapshot.protocol = "et".into();
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::EternalTerminal(c)) if c.et_port == 2445
                    && c.ssh_port == Some(2202) && c.ssh.as_ref().unwrap().port == 2202));
            snapshot.host_id = Some("removed".into());
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::EternalTerminal(c)) if c.hostname == "localhost" && c.username == "legacy-user"
                    && c.et_port == 2022 && c.ssh_port == Some(2202) && c.jump_et_port.is_none()
                    && c.ssh.as_ref().is_some_and(|ssh| ssh.password.is_none() && ssh.keys.is_empty() && ssh.startup_command.is_none())));
            snapshot.network_target = None;
            assert!(s.pane_launch_from_restore("ws", &snapshot).is_none());
            snapshot.protocol = "telnet".into();
            snapshot.network_target = None;
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::Telnet(c)) if c.port == 2333 && c.username.as_deref() == Some("legacy-user")
                    && c.startup_command.is_none()));
            snapshot.protocol = "ssh".into();
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::Local(c)) if c.startup_command.is_none()));
            snapshot.address = Some("legacy-user@127.0.0.1".into());
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::Ssh(c)) if c.port == 2333 && c.hostname == "127.0.0.1" && c.username == "legacy-user"
                    && c.password.is_none() && c.keys.is_empty() && c.startup_command.is_none()));
            snapshot.address = Some("legacy-user@localhost".into());
            snapshot.protocol = "mosh".into();
            assert!(matches!(s.pane_launch_from_restore("ws", &snapshot),
                Some(TerminalLaunchSpec::Mosh(c)) if c.port == 2333 && c.hostname == "localhost" && c.username == "legacy-user"
                    && c.ssh.as_ref().is_some_and(|ssh| ssh.port == 2333 && ssh.username == "legacy-user"
                        && ssh.password.is_none() && ssh.keys.is_empty() && ssh.startup_command.is_none())
                    && c.mosh_server_path.is_none() && c.ssh_identity_file.is_none()));
            snapshot.address = Some("localhost".into());
            assert!(s.pane_launch_from_restore("ws", &snapshot).is_none());
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn magnified_toolbar_close_restores_the_two_running_shells_in_both_toolbar_modes() {
        let profile = tempfile::tempdir().unwrap();
        let root = profile.path();
        let (_app, shell, mut ui) = window(root);
        let ws = ui.update(|w, cx| {
            w.activate_window();
            shell.update(cx, |s, cx| {
                s.start_local_tab(
                    Some(netcatty_transport::LocalShellInfo {
                        id: "sh".into(),
                        name: "Shell".into(),
                        path: "/bin/sh".into(),
                        args: vec!["-i".into()],
                        is_default: false,
                    }),
                    cx,
                );
                s.on_split_action(true, cx);
                s.workspace_controller
                    .get_workspace(&s.active_tab_id)
                    .unwrap()
            })
        });
        until(&mut ui, "both real shells connected", |ui| {
            ui.read(|cx| {
                ws.read(cx).panes.len() == 2
                    && ws
                        .read(cx)
                        .panes
                        .values()
                        .all(|v| v.read(cx).session.read(cx).status == SessionStatus::Connected)
            })
        });
        let sessions = ui.read(|cx| {
            let model = ws.read(cx);
            model
                .root
                .collect_session_ids()
                .into_iter()
                .map(|id| {
                    let session = model.panes[&id].read(cx).session.clone();
                    (id, session)
                })
                .collect::<Vec<_>>()
        });
        let ids = |key: &str, sid: &str| -> &'static str {
            Box::leak(format!("terminal-{key}-{sid}").into_boxed_str())
        };
        let current = &sessions[1].0;
        let zoom = ids("pane-zoom", current);
        let close = ids("pane-close", current);
        let floating = ids("compact-toggle", current);
        let other_zoom = ids("pane-zoom", &sessions[0].0);
        for (i, (_, session)) in sessions.iter().enumerate() {
            let command = format!(
                "NCT_KEEP=original-{i}; printf '%s' \"$$\" > '{}'\r",
                root.join(format!("before-{i}")).display()
            );
            ui.update(|_, cx| {
                session.update(cx, |s, cx| s.send_input(bytes::Bytes::from(command), cx))
            });
        }
        until(&mut ui, "shell identities written", |_| {
            (0..2).all(|i| {
                std::fs::read_to_string(root.join(format!("before-{i}")))
                    .is_ok_and(|s| !s.is_empty())
            })
        });
        let focus_left = if cfg!(target_os = "macos") { "cmd-alt-left" } else { "ctrl-alt-left" };
        for compact in [false, true] {
            ui.update(|_, cx| {
                sessions[1].1.update(cx, |s, cx| {
                    s.config.show_host_info_bar = !compact;
                    cx.notify();
                })
            });
            if compact {
                until(&mut ui, "floating toggle visible", |ui| {
                    ui.debug_bounds(floating).is_some()
                });
                click(&mut ui, floating);
            }
            until(&mut ui, "magnification in the toolbar", |ui| {
                ui.debug_bounds(zoom).is_some()
            });
            ui.update(|w, cx| {
                let button = w.find(close);
                assert_eq!(button.role(), Some(gpui_kit::Role::Button));
                assert_eq!(
                    button.label(),
                    Some(
                        netcatty_ui::i18n::Messages::current(cx)
                            .text("terminal.toolbar.closeSession")
                    )
                );
            });
            click(&mut ui, zoom);
            until(&mut ui, "one pane enlarged", |ui| {
                ui.debug_bounds("pane-magnification-surface").is_some()
                    && ui.update(|w, cx| {
                        let model = ws.read(cx);
                        model.magnified_session_id.as_ref() == Some(current)
                            && model.panes[current].read(cx).focus_handle.is_focused(w)
                    })
            });
            ui.simulate_keystrokes(focus_left);
            ui.update(|w, cx| {
                let model = ws.read(cx);
                assert_eq!(&model.focused_session_id, current);
                assert_eq!(model.magnified_session_id.as_ref(), Some(current));
                assert!(model.panes[current].read(cx).focus_handle.is_focused(w));
                let button = w.find(close);
                assert_eq!(button.bounds().size, size(px(24.), px(24.)));
                assert_eq!(
                    button.label(),
                    Some(
                        netcatty_ui::i18n::Messages::current(cx)
                            .text("terminal.paneMagnification.restore")
                    )
                );
            });
            assert!(ui.debug_bounds("pane-magnification-hint").is_some());
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(1810));
            until(&mut ui, "restore hint expired", |ui| {
                ui.debug_bounds("pane-magnification-hint").is_none()
            });
            assert!(ui.debug_bounds(close).is_some(), "restore remains after the hint expires");
            click(&mut ui, close);
            until(&mut ui, "full split restored", |ui| {
                ui.debug_bounds(other_zoom).is_some()
                    && ui.read(|cx| {
                        let model = ws.read(cx);
                        model.magnified_session_id.is_none() && model.panes.len() == 2
                    })
            });
        }
        ui.simulate_keystrokes(focus_left);
        until(&mut ui, "restored layout accepts focus movement", |ui| {
            ui.update(|w, cx| {
                let model = ws.read(cx);
                model.focused_session_id == sessions[0].0
                    && model.panes[&sessions[0].0].read(cx).focus_handle.is_focused(w)
            })
        });
        ui.simulate_keystrokes("alt-m");
        until(&mut ui, "keyboard enlargement offers the restore hint", |ui| {
            ui.debug_bounds("pane-magnification-hint").is_some()
        });
        click(&mut ui, "pane-magnification-hint");
        until(&mut ui, "clicking the hint restores the split", |ui| {
            ui.debug_bounds(other_zoom).is_some() && ui.debug_bounds("pane-magnification-hint").is_none()
        });
        for (i, (_, session)) in sessions.iter().enumerate() {
            let command = format!(
                "printf '%s:%s' \"$$\" \"$NCT_KEEP\" > '{}'\r",
                root.join(format!("after-{i}")).display()
            );
            ui.update(|_, cx| {
                session.update(cx, |s, cx| s.send_input(bytes::Bytes::from(command), cx))
            });
        }
        until(
            &mut ui,
            "original programs and their variables survived",
            |_| {
                (0..2).all(|i| {
                    let pid = std::fs::read_to_string(root.join(format!("before-{i}"))).unwrap();
                    std::fs::read_to_string(root.join(format!("after-{i}")))
                        .is_ok_and(|s| s == format!("{pid}:original-{i}"))
                })
            },
        );
        // The restore hint is outside the compact toolbar. Like Electron's
        // document pointerdown handler, that click dismisses the floating actions.
        assert!(ui.debug_bounds(close).is_none());
        click(&mut ui, floating);
        until(&mut ui, "compact actions reopened", |ui| ui.debug_bounds(close).is_some());
        click(&mut ui, close);
        until(
            &mut ui,
            "ordinary close still removes only its session",
            |ui| {
                ui.read(|cx| {
                    let model = ws.read(cx);
                    model.panes.len() == 1 && model.panes.contains_key(&sessions[0].0)
                })
            },
        );
    }

    #[::core::prelude::v1::test]
    fn workspace_focus_preference_updates_both_real_panes_without_resizing_them() {
        use crate::shell::ui_test_support::scroll_click;
        let profile = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = window(profile.path());
        let workspace = ui.update(|_,cx|shell.update(cx,|s,cx|{
            s.start_local_tab(Some(netcatty_transport::LocalShellInfo{
                id:"sh".into(),name:"Local".into(),path:"/bin/sh".into(),args:vec!["-i".into()],is_default:false
            }),cx);
            s.on_split_action(true,cx);
            s.workspace_controller.get_workspace(&s.active_tab_id).unwrap()
        }));
        until(&mut ui,"both shells connected",|ui|ui.read(|cx|{
            let ws=workspace.read(cx);
            ws.panes.len()==2 && ws.panes.values().all(|v|v.read(cx).session.read(cx).status==SessionStatus::Connected)
        }));
        let (current,other)=ui.read(|cx|{
            let ws=workspace.read(cx);
            let current=ws.focused_session_id.clone();
            let other=ws.panes.keys().find(|k|**k!=current).unwrap().clone();
            assert!(ws.panes[&other].read(cx).dimmed);
            (current,other)
        });
        let pane: &'static str=Box::leak(format!("workspace-terminal-pane-{current}").into_boxed_str());
        let border: &'static str=Box::leak(format!("workspace-focus-border-{current}").into_boxed_str());
        let bounds=ui.debug_bounds(pane).unwrap();
        let settings=ui.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
        let mut settings=VisualTestContext::from_window(settings,&app);
        settings.update(|w,cx|w.render_frame(cx));
        scroll_click(&mut settings,"settings-tab-terminal");
        scroll_click(&mut settings,"term-workspace-focus");
        click(&mut settings,"term-workspace-focus-popover-option-1");
        until(&mut ui,"border style applied to open split",|ui|ui.debug_bounds(border).is_some());
        assert_eq!(ui.debug_bounds(border),Some(bounds));
        ui.read(|cx|assert!(workspace.read(cx).panes.values().all(|v|!v.read(cx).dimmed)));
        assert_eq!(crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(profile.path().into()).unwrap().settings().workspace_focus_style,"border");
        click(&mut ui,Box::leak(format!("workspace-terminal-pane-{other}").into_boxed_str()));
        let other_border: &'static str=Box::leak(format!("workspace-focus-border-{other}").into_boxed_str());
        until(&mut ui,"border follows selected pane",|ui|ui.debug_bounds(other_border).is_some() && ui.debug_bounds(border).is_none());
        ui.update(|_,cx|workspace.update(cx,|ws,cx|ws.toggle_magnify_focused(cx)));
        until(&mut ui,"no focus border when magnified",|ui|ui.debug_bounds(other_border).is_none());
        ui.update(|_,cx|workspace.update(cx,|ws,cx|ws.toggle_magnify_focused(cx)));
        scroll_click(&mut settings,"term-workspace-focus");
        click(&mut settings,"term-workspace-focus-popover-option-0");
        until(&mut ui,"dim unfocused pane again",|ui|ui.read(|cx|workspace.read(cx).panes[&current].read(cx).dimmed));
        assert!(ui.debug_bounds(other_border).is_none());

        let grid = ui.read(|cx| workspace.read(cx).panes[&current].read(cx).pane_bounds());
        let opacity = |ui: &VisualTestContext| ui.read(|cx| {
            workspace.read(cx).panes[&current].read(cx).screen_opacity()
        });
        assert_eq!(opacity(&ui), 0.82);
        let modifiers = gpui_kit::Modifiers { shift: true, ..Default::default() };
        ui.simulate_mouse_down(grid.center(), gpui_kit::MouseButton::Right, modifiers);
        ui.simulate_mouse_up(grid.center(), gpui_kit::MouseButton::Right, modifiers);
        until(&mut ui, "context menu keeps its pane fully visible", |ui| {
            ui.debug_bounds("terminal-context-Broadcast Input").is_some() && opacity(ui) == 1.0
        });
        ui.simulate_keystrokes("escape");
        until(&mut ui, "Escape returns input to the right-clicked pane", |ui| {
            ui.debug_bounds("terminal-context-Broadcast Input").is_none()
                && ui.update(|w, cx| {
                    let ws = workspace.read(cx);
                    ws.focused_session_id == current
                        && ws.panes[&current].read(cx).focus_handle.is_focused(w)
                        && ws.panes[&current].read(cx).screen_opacity() == 1.0
                        && ws.panes[&other].read(cx).screen_opacity() == 0.82
                })
        });
    }

    fn until(
        ui: &mut VisualTestContext,
        label: &str,
        mut ready: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(20));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ready(ui) {
                return;
            }
            assert!(Instant::now() < end, "{label}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    struct RemoteProgram {
        listener: std::net::TcpListener,
        stream: Option<std::net::TcpStream>,
    }

    fn read_backgrounds(
        ui: &mut VisualTestContext,
        shell: &Entity<NetcattyShell>,
        id: &str,
        programs: &mut BTreeMap<String, RemoteProgram>,
    ) -> BTreeMap<String, String> {
        use std::io::{Read, Write};
        let mut result = BTreeMap::new();
        for (host, program) in programs.iter_mut() {
            until(ui, "remote terminal connected", |ui| {
                ui.update(|_, cx| {
                    let s = shell.read(cx);
                    let ws = s.workspace_controller.get_workspace(id).unwrap();
                    ws.read(cx).panes.values().any(|v| {
                        let t = v.read(cx).session.read(cx);
                        t.host_id.as_ref() == Some(host) && t.status == SessionStatus::Connected
                    })
                })
            });
            while let Ok((stream, _)) = program.listener.accept() {
                stream.set_nonblocking(true).unwrap();
                program.stream = Some(stream);
            }
            let stream = program
                .stream
                .as_mut()
                .expect("authenticated remote terminal socket");
            stream.write_all(b"\x1b]11;?\x07").unwrap();
            let mut data = Vec::new();
            until(ui, "remote terminal answers OSC 11", |_| {
                let mut part = [0u8; 2048];
                if let Ok(n) = stream.read(&mut part) {
                    data.extend_from_slice(&part[..n]);
                }
                data.windows(4)
                    .position(|w| w == b"rgb:")
                    .is_some_and(|i| data[i..].contains(&7))
            });
            let raw = String::from_utf8_lossy(&data);
            let rgb = raw
                .split("rgb:")
                .nth(1)
                .unwrap()
                .split('\x07')
                .next()
                .unwrap()
                .split('/')
                .map(|v| &v[..2])
                .collect::<String>();
            result.insert(host.clone(), format!("#{rgb}").to_lowercase());
        }
        result
    }

    #[::core::prelude::v1::test]
    fn local_copy_prefers_live_osc7_from_nested_shell() {
        let profile = tempfile::tempdir().unwrap();
        let root = profile.path().canonicalize().unwrap();
        let nested = root.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id":"nested-shell","label":"Nested","protocol":"local","hostname":"localhost",
            "localShell":"/bin/sh","localStartDir":root,
            "localShellArgs":["-c",r#"(cd nested && printf '\033]7;file://localhost%s\007' "$PWD" && read line); :"#]
        })).unwrap()).unwrap();
        let (_app, shell, mut ui) = window(&root);
        let (tab, sid) = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host("nested-shell".into(), w, cx);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (tab, sid)
        }));
        until(&mut ui, "nested shell emits OSC 7", |ui| ui.update(|_, cx| {
            let source = shell.read(cx).workspace_controller.sessions.get_session(&sid).unwrap();
            source.read(cx).live_cwd() == nested.to_str()
        }));
        ui.update(|_, cx| {
            for action in [TerminalCopyAction::Copy, TerminalCopyAction::Duplicate] {
                let spec = shell.read(cx).cloned_pane_for_workspace(&tab, &sid, action, cx);
                assert!(matches!(spec, Some(TerminalLaunchSpec::Local(c))
                    if c.cwd.as_deref() == Some(nested.as_path())));
            }
        });
    }

    #[::core::prelude::v1::test]
    fn saved_serial_reconnect_refreshes_login_but_keeps_the_opened_device() {
        let root = tempfile::tempdir().unwrap();
        // Neither endpoint exists. Inspect the retry launch without touching actual hardware.
        let original = root.path().join("original-device");
        let edited = root.path().join("edited-device");
        let profile = |path: &std::path::Path, baud: u32, user: &str, charset: &str| {
            serde_json::from_value(serde_json::json!({
                "id":"saved-serial","label":"Saved Serial","protocol":"serial",
                "hostname":path,"username":user,"charset":charset,
                "serialConfig":{"path":path,"baudRate":baud}
            })).unwrap()
        };
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        vault.upsert_host(profile(&original, 9600, "first", "UTF-8")).unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host("saved-serial".into(), w, cx);
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            assert!(matches!(s.workspace_controller.sessions.session_launch_spec(&sid),
                Some(TerminalLaunchSpec::Serial(c)) if c.auto_login_username.as_deref() == Some("first")));
            s.workspace_controller.sessions.disconnect_session(&sid, cx);
            s.vault_runtime.as_mut().unwrap()
                .upsert_host(profile(&edited, 115200, "second", "GBK")).unwrap();
            assert!(s.reconnect_terminal_session(&sid, cx));
            let Some(TerminalLaunchSpec::Serial(config)) =
                s.workspace_controller.sessions.session_launch_spec(&sid) else {
                    panic!("expected a serial retry");
                };
            assert_eq!(config.port_name, original.to_str().unwrap());
            assert_eq!(config.baud_rate, 9600);
            assert_eq!(config.auto_login_username.as_deref(), Some("second"));
            assert_eq!(config.terminal_charset.as_deref(), Some("GBK"));
        }));
    }

    #[::core::prelude::v1::test]
    fn restored_telnet_waits_only_for_panes_requiring_explicit_reconnect() {
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        let listen = || {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            listener
        };
        let (automatic, waiting, edited) = (listen(), listen(), listen());
        let profile = |id: &str, listener: &std::net::TcpListener, user: &str| {
            serde_json::from_value(json!({
                "id":id,"label":id,"protocol":"telnet","hostname":"127.0.0.1",
                "telnetPort":listener.local_addr().unwrap().port(),"telnetUsername":user
            })).unwrap()
        };
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let mut tabs = Vec::new();
        let mut layouts = BTreeMap::new();
        for (id, listener) in [("automatic", &automatic), ("waiting", &waiting)] {
            vault.upsert_host(profile(id, listener, "before")).unwrap();
            let tab = serde_json::from_value(json!({
                "tabId":id,"hostId":id,"title":id,"protocol":"telnet",
                "networkTarget":{"hostname":"127.0.0.1","username":"historical","port":listener.local_addr().unwrap().port()}
            })).unwrap();
            let mut layout = RestoredWorkspace::from_single_tab(&tab);
            if id == "waiting" {
                layout.awaiting_reconnect.push(layout.focused_session_id.clone());
            }
            layouts.insert(id, layout);
            tabs.push(tab);
        }
        SettingsRuntime::open_in_dir(root.path().into()).unwrap().update_settings(|settings| {
            settings.extras.insert("systemPrefs".into(), json!({"restorePreviousSession":true}));
        }).unwrap();
        std::fs::write(root.path().join("session-restore.json"), json!({
            "tabs":tabs,"workspaces":layouts,"activeTabId":"waiting","savedAtMs":0
        }).to_string()).unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.mount_restored_terminals(cx)));
        until(&mut ui, "ordinary Telnet restore", |_| automatic.accept().is_ok());
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let sid = s.workspace_controller.focused_session_id("waiting", cx).unwrap();
            assert!(s.workspace_controller.sessions.get_session(&sid).unwrap().read(cx).restore_disconnected);
            assert_eq!(waiting.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
            s.vault_runtime.as_mut().unwrap().upsert_host(profile("waiting", &edited, "current")).unwrap();
            assert!(s.reconnect_terminal_session(&sid, cx));
            assert!(matches!(s.workspace_controller.sessions.session_launch_spec(&sid),
                Some(TerminalLaunchSpec::Telnet(c)) if c.username.as_deref() == Some("current")));
        }));
        until(&mut ui, "explicit Telnet reconnect", |_| edited.accept().is_ok());
        assert_eq!(waiting.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }

    #[::core::prelude::v1::test]
    fn saved_telnet_reconnect_uses_the_updated_port_and_login() {
        let root = tempfile::tempdir().unwrap();
        let first = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let second = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        first.set_nonblocking(true).unwrap();
        second.set_nonblocking(true).unwrap();
        let first_port = first.local_addr().unwrap().port();
        let next_port = second.local_addr().unwrap().port();
        let profile = |port: u16, user: &str| {
            serde_json::from_value(serde_json::json!({
                "id":"saved-telnet","label":"Saved Telnet","protocol":"telnet",
                "hostname":"127.0.0.1","port":first_port,"telnetPort":port,"telnetUsername":user
            })).unwrap()
        };
        let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        vault.upsert_host(profile(first_port, "first")).unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host("saved-telnet".into(), w, cx);
        }));
        let mut initial = None;
        until(&mut ui, "original Telnet connection", |_| {
            initial = first.accept().ok();
            initial.is_some()
        });
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            s.workspace_controller.sessions.disconnect_session(&sid, cx);
            s.vault_runtime.as_mut().unwrap().upsert_host(profile(next_port, "second")).unwrap();
            assert!(s.reconnect_terminal_session(&sid, cx));
            assert!(matches!(s.workspace_controller.sessions.session_launch_spec(&sid),
                Some(TerminalLaunchSpec::Telnet(c)) if c.port == next_port
                    && c.username.as_deref() == Some("second")));
        }));
        until(&mut ui, "updated Telnet connection", |_| second.accept().is_ok());
    }

    #[::core::prelude::v1::test]
    fn temporary_terminal_hosts_are_excluded_from_the_saved_layout() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.quick_connect.protocol = HostProtocol::Telnet;
                s.quick_connect.port = 23;
                s.launch_quick_target(
                    "127.0.0.1".into(),
                    "temporary".into(),
                    String::new(),
                    String::new(),
                    false,
                    cx,
                )
                .unwrap();
                let store = s.settings_runtime.as_ref().unwrap();
                let saved = store.load_session_restore().unwrap();
                assert!(saved.tabs.is_empty());
                assert!(saved.workspaces.is_empty());
                assert_eq!(saved.active_tab_id.as_deref(), Some(VAULT_TAB_ID));
            })
        });
    }

    #[::core::prelude::v1::test]
    fn saved_local_shell_uses_its_own_palette_and_edits_global_preferences() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        std::fs::write(
            path.join("local-palette.py"),
            r#"
import os, select, tty
from pathlib import Path
tty.setraw(0)
os.write(1, b'\033]11;?\007')
raw = b''
while b'rgb:' not in raw or not raw.endswith(b'\007'):
    if not select.select([0], [], [], 12)[0]: raise TimeoutError('terminal color reply')
    raw += os.read(0, 256)
rgb = raw.split(b'rgb:')[1].split(b'\007')[0].split(b'/')
Path('terminal-background').write_bytes(b'#' + b''.join(v[:2] for v in rgb))
while os.read(0, 128): pass
"#,
        )
        .unwrap();
        let mut vault = VaultRuntime::open_in_dir(path.into(), true).unwrap();
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id":"local-palette-fixture","protocol":"local","label":"Saved local shell",
            "hostname":"localhost","theme":"dracula","themeOverride":true,"fontSize":22,"fontSizeOverride":true,
            "localShell":"/bin/sh","localShellArgs":["-c","exec python3 local-palette.py"],"localStartDir":path
        })).unwrap()).unwrap();
        let (_app, shell, mut ui) = window(path);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                if s.appearance.read(cx).follow_app_terminal_theme {
                    s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
                }
                s.activate_vault_host("local-palette-fixture".into(), w, cx);
            })
        });
        let palette = netcatty_terminal::themes::theme_by_id("dracula")
            .unwrap()
            .background
            .to_lowercase();
        until(
            &mut ui,
            "local program reads its saved host palette",
            |_| {
                std::fs::read_to_string(path.join("terminal-background"))
                    .ok()
                    .as_ref()
                    == Some(&palette)
            },
        );
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let sid = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                let entity = s.workspace_controller.sessions.get_session(&sid).unwrap();
                assert_eq!(entity.read(cx).resolved_config(cx).font_size, 22.);
                s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
                s.sync_theme_panel(cx);
                cx.notify();
            })
        });
        until(&mut ui, "local theme panel", |ui| {
            ui.debug_bounds("sp-theme-builtin-1").is_some()
        });
        click(&mut ui, "sp-theme-builtin-1");
        let picked = &netcatty_terminal::themes::user_visible_themes()[1];
        let settings = SettingsRuntime::open_in_dir(path.into()).unwrap();
        assert_eq!(settings.settings().terminal_theme, picked.id);
        assert_eq!(
            VaultRuntime::open_in_dir(path.into(), true)
                .unwrap()
                .find_domain_host("local-palette-fixture")
                .unwrap()
                .theme
                .as_deref(),
            Some("dracula")
        );
    }

    fn check_split_toolbar_colors(
        ui: &mut VisualTestContext,
        saved: &RestoredWorkspace,
        pane_selectors: &BTreeMap<String, &'static str>,
    ) {
        // Captured with getComputedStyle on both mounted Electron toolbars.
        let samples = [
            ("dracula", [0.793098, 0.794824, 0.786824]),
            ("solarized-light", [0.527216, 0.588471, 0.596549]),
        ];
        for item in ["Compose", "Search"] {
            let buttons = samples.map(|(host, rgb)| {
                let sid = saved.panes.iter().find(|(_, pane)| pane.host_id.as_deref() == Some(host)).unwrap().0;
                let id = SharedString::from(format!("terminal-toolbar-{item}-{sid}"));
                (pane_selectors[sid], id, rgb)
            });
            let assert_buttons = |ui: &mut VisualTestContext, pressed: bool| {
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    let scale = w.scale_factor();
                    for (_, id, expected) in &buttons {
                        let button = w.find(id.clone());
                        assert_eq!(button.checked(), Some(pressed), "{id}");
                        let bounds = button.bounds();
                        assert_eq!(bounds.size, size(px(24.), px(24.)));
                        let fills = w.painted_quads().iter().filter_map(|q| {
                            let native = q.bounds;
                            let exact_bounds = (native.origin.x.0 / scale - f32::from(bounds.origin.x)).abs() < 1.
                                && (native.origin.y.0 / scale - f32::from(bounds.origin.y)).abs() < 1.
                                && (native.size.width.0 / scale - 24.).abs() < 1.
                                && (native.size.height.0 / scale - 24.).abs() < 1.;
                            exact_bounds.then(|| q.background.as_solid()).flatten()
                        }).map(|color| Rgba::from(color)).filter(|c| c.a > 0.).collect::<Vec<_>>();
                        if pressed {
                            assert!(fills.iter().any(|c| [c.r, c.g, c.b].into_iter().zip(expected)
                                .all(|(actual, expected)| (actual - expected).abs() < 0.00002)
                                && (c.a - 1.).abs() < 0.00002), "{id} {fills:?} should contain {expected:?}");
                        } else {
                            assert!(fills.is_empty(), "{id} is closed, got {fills:?}");
                        }
                    }
                });
            };
            // Both tools use a shared open preference, but each button paints its own host.
            // Click the first host to open and the other host to close, with focus on each.
            for (index, pressed) in [true, false].into_iter().enumerate() {
                let (pane, id, _) = &buttons[index];
                click(ui, pane);
                let center = ui.update(|w, _| w.find(id.clone()).bounds().center());
                ui.simulate_mouse_move(center, None, Modifiers::default());
                assert_buttons(ui, !pressed);
                ui.simulate_click(center, Modifiers::default());
                ui.run_until_parked();
                assert_buttons(ui, pressed);
                ui.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::default());
                assert_buttons(ui, pressed);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn split_hosts_keep_independent_terminal_palettes_when_following_switching_and_reopening() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let mut programs = BTreeMap::new();
        let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let mut data = vault.payload().clone();
        let mut expected=["dracula","solarized-light"].into_iter().map(|theme|{
            let listener=std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let port=listener.local_addr().unwrap().port();
            programs.insert(theme.to_string(),RemoteProgram{listener,stream:None});
            data.hosts.push(serde_json::from_value(serde_json::json!({"id":theme,"label":theme,"protocol":"telnet","hostname":"127.0.0.1","port":port,"telnetPort":port,"theme":theme,"themeOverride":true,"fontSize":31,"fontSizeOverride":true})).unwrap());
            (theme.to_owned(),netcatty_terminal::themes::theme_by_id(theme).unwrap().background.to_lowercase())
        }).collect::<BTreeMap<_,_>>();
        assert_ne!(expected["dracula"], expected["solarized-light"]);
        data.snippets.push(serde_json::from_value(serde_json::json!({"id":"window-probe","label":"Two hosts","command":"true","targets":["dracula","solarized-light"]})).unwrap());
        vault.replace_payload(data).unwrap();
        let (_app, shell, mut ui) = window(dir);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                if s.appearance.read(cx).follow_app_terminal_theme {
                    s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
                }
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.vault_nav_section = VaultNavSection::Scripts;
                s.vault_subpages
                    .snippets
                    .apply(SnippetsAction::OpenRunModal("window-probe".into()));
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "snippets-run-confirm");
        let id = ui.update(|_, cx| shell.read(cx).active_tab_id.clone());
        let snapshot = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
            ui.update(|_, cx| shell.read(cx).snapshot_terminal_workspace(&id, cx).unwrap())
        };
        click(&mut ui, "workspace-show-split-panes");
        let first = snapshot(&mut ui, &shell);
        assert_eq!(first.root.pane_count(), 2);
        let selectors = first
            .root
            .collect_session_ids()
            .into_iter()
            .map(|sid| {
                let selector: &'static str =
                    Box::leak(format!("workspace-terminal-pane-{sid}").into_boxed_str());
                (sid, selector)
            })
            .collect::<BTreeMap<_, _>>();
        let bounds = selectors
            .values()
            .map(|id| ui.debug_bounds(id).expect("visible tiled terminal"))
            .collect::<Vec<_>>();
        assert!(bounds
            .iter()
            .all(|b| b.size.width > px(100.) && b.size.height > px(100.)));
        assert_ne!(bounds[0].origin, bounds[1].origin);
        assert_eq!(
            read_backgrounds(&mut ui, &shell, &id, &mut programs),
            expected
        );
        check_split_toolbar_colors(&mut ui, &first, &selectors);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx)
            })
        });
        let followed = read_backgrounds(&mut ui, &shell, &id, &mut programs);
        assert_eq!(followed["dracula"], followed["solarized-light"]);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp, cx);
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.select_tab(id.clone(), w, cx);
            })
        });
        assert_eq!(
            read_backgrounds(&mut ui, &shell, &id, &mut programs),
            expected
        );
        let (_, other_pane) = selectors
            .iter()
            .find(|(sid, _)| **sid != first.focused_session_id)
            .unwrap();
        click(&mut ui, other_pane);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
                s.sync_theme_panel(cx);
                cx.notify();
            })
        });
        until(&mut ui, "pane appearance panel opens", |ui| {
            ui.debug_bounds("sp-theme-builtin-1").is_some()
        });
        click(&mut ui, "sp-theme-builtin-1");
        let picked = &netcatty_terminal::themes::user_visible_themes()[1];
        click(&mut ui, "sp-theme-tab-Font");
        crate::shell::ui_test_support::scroll_click(&mut ui, "sp-font-size-inc");
        let upper = snapshot(&mut ui, &shell);
        assert_eq!(upper.session_font_sizes[&upper.focused_session_id], 32.);
        click(&mut ui, "sp-font-size-inc");
        assert_eq!(
            snapshot(&mut ui, &shell).session_font_sizes,
            upper.session_font_sizes
        );
        let trigger = ui.debug_bounds("sp-font-weight-trigger").unwrap();
        click(&mut ui, "sp-font-weight-trigger");
        let menu = ui.debug_bounds("sp-font-weight-menu").unwrap();
        assert_eq!(ui.debug_bounds("sp-font-weight-trigger"), Some(trigger));
        assert!(menu.bottom() <= trigger.top() && menu.size.width == trigger.size.width,"menu {menu:?}, trigger {trigger:?}");
        click(&mut ui, "sp-font-weight-trigger");
        assert!(ui.debug_bounds("sp-font-weight-menu").is_none());
        click(&mut ui, "sp-font-weight-trigger");
        ui.simulate_keystrokes("end enter");
        ui.run_until_parked();
        assert!(ui.debug_bounds("sp-font-weight-menu").is_none());
        let saved = snapshot(&mut ui, &shell);
        assert_ne!(saved.focused_session_id, first.focused_session_id);
        assert_eq!(saved.session_font_sizes.len(), 1);
        assert!(saved
            .session_font_sizes
            .contains_key(&saved.focused_session_id));
        let updated_host = saved.panes[&saved.focused_session_id]
            .host_id
            .as_deref()
            .unwrap();
        let disk = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        assert_eq!(
            disk.find_domain_host(updated_host).unwrap().font_weight,
            Some(900)
        );
        for id in expected.keys().filter(|id| id.as_str() != updated_host) {
            assert!(disk.find_domain_host(id).unwrap().font_weight.is_none());
        }
        expected.insert(updated_host.to_owned(), picked.background.to_lowercase());
        assert_eq!(
            read_backgrounds(&mut ui, &shell, &id, &mut programs),
            expected
        );
        let (new_app, new_shell, mut reopened) = window(dir);
        until(
            &mut reopened,
            "restored tab is shown on the first frame",
            |ui| {
                ui.update(|_, cx| {
                    new_shell
                        .read(cx)
                        .workspace_controller
                        .get_workspace(&id)
                        .is_some()
                })
            },
        );
        let restored = snapshot(&mut reopened, &new_shell);
        assert_eq!(restored.root, saved.root);
        assert_eq!(restored.session_font_sizes, saved.session_font_sizes);
        assert_eq!(restored.focused_session_id, saved.focused_session_id);
        until(&mut reopened, "both restored Telnet panes connected automatically", |ui| {
            ui.update(|_, cx| {
                let shell = new_shell.read(cx);
                restored.root.collect_session_ids().iter().all(|sid| {
                    shell.workspace_controller.sessions.get_session(sid)
                        .is_some_and(|t| t.read(cx).status == SessionStatus::Connected && !t.read(cx).restore_disconnected)
                })
            })
        });
        assert_eq!(
            read_backgrounds(&mut reopened, &new_shell, &id, &mut programs),
            expected
        );
        reopened.update(|_, cx| {
            let s = new_shell.read(cx);
            let focused = s
                .workspace_controller
                .sessions
                .get_session(&restored.focused_session_id)
                .unwrap();
            assert_eq!(focused.read(cx).resolved_config(cx).font_weight, 900);
        });
        let global_bg = reopened.update(|_, cx| {
            new_shell.update(cx, |s, cx| {
                s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
                s.sync_theme_panel(cx);
                cx.notify();
                s.current_terminal_theme(cx).background.to_lowercase()
            })
        });
        until(&mut reopened, "reopened theme panel", |ui| {
            ui.debug_bounds("sp-theme-tab-Font").is_some()
        });
        until(
            &mut reopened,
            "global theme row is visible in the theme list",
            |ui| {
                let list = ui.debug_bounds("sp-theme-scroll-area").unwrap();
                let row = ui.debug_bounds("sp-theme-reset-global").unwrap();
                if list.contains(&row.center()) {
                    return true;
                }
                ui.simulate_event(ScrollEvent {
                    position: list.center(),
                    delta: ScrollDelta::Pixels(point(
                        px(0.),
                        (list.center().y - row.center().y).clamp(px(-380.), px(380.)),
                    )),
                    ..Default::default()
                });
                false
            },
        );
        click(&mut reopened, "sp-theme-reset-global");
        expected.insert(updated_host.to_owned(), global_bg);
        assert_eq!(
            read_backgrounds(&mut reopened, &new_shell, &id, &mut programs),
            expected
        );
        let disk = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let host = disk.find_domain_host(updated_host).unwrap();
        assert_eq!(host.theme_override, Some(false));
        assert!(host.theme.is_none());
        click(&mut reopened, "sp-theme-tab-Font");
        click(&mut reopened, "sp-font-size-reset");
        let cleared = snapshot(&mut reopened, &new_shell);
        assert!(cleared.session_font_sizes.is_empty());
        reopened.update(|_, cx| {
            let shell = new_shell.read(cx);
            let t = shell
                .workspace_controller
                .sessions
                .get_session(&cleared.focused_session_id)
                .unwrap();
            assert_eq!(t.read(cx).resolved_config(cx).font_size, 31.);
        });
        click(&mut reopened, "sp-font-weight-reset");
        let edited = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
        let h = edited.find_domain_host(updated_host).unwrap();
        assert_eq!(h.font_weight_override, Some(false));
        assert!(h.font_weight.is_none());
        let handle = reopened.update(|w, cx| {
            new_shell.update(cx, |s, cx| s.open_settings(w, cx));
            new_shell.read(cx).settings_window(cx).unwrap()
        });
        let mut settings = VisualTestContext::from_window(handle, &new_app);
        settings.update(|w, cx| w.render_frame(cx));
        crate::shell::ui_test_support::scroll_click(&mut settings, "settings-tab-system");
        crate::shell::ui_test_support::scroll_click(&mut settings, "sys-restore-session");
        let prefs = SettingsRuntime::open_in_dir(dir.into()).unwrap();
        assert!(!prefs.restore_previous_session());
        assert!(prefs.load_session_restore().unwrap().tabs.is_empty());
        let (_app, after, mut empty) = window(dir);
        empty.update(|_, cx| assert!(after.read(cx).tabs.is_empty()));
    }

    #[::core::prelude::v1::test]
    fn missing_host_restore_preserves_network_device_flag() {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, ui) = window(dir.path());
        ui.read(|cx| {
            let s = shell.read(cx);
            let mut pane = SessionRestoreTab {
                desktop_companion: None,
                tab_id: "net-1".into(),
                host_id: Some("deleted-host".into()),
                title: "Router".into(),
                protocol: "ssh".into(),
                address: Some("10.0.0.5".into()),
                distro: Some("cisco".into()),
                selected_port: None,
                last_cwd: None,
                network_target: Some(SessionNetworkTarget {
                    hostname: "10.0.0.5".into(),
                    username: "admin".into(),
                    port: Some(22),
                }),
                ssh_transport: None,
                require_fresh_connection: false,
                ephemeral_host: false,
                local: Default::default(),
                serial_config: None,
            };
            let TerminalLaunchSpec::Ssh(cfg) = s.missing_host_launch(&pane).unwrap() else {
                panic!("expected SSH fallback");
            };
            assert!(cfg.is_network_device);

            pane.distro = Some("ubuntu".into());
            let TerminalLaunchSpec::Ssh(linux_cfg) = s.missing_host_launch(&pane).unwrap() else {
                panic!("expected SSH fallback");
            };
            assert!(!linux_cfg.is_network_device);
        });
        app.quit();
    }
}
