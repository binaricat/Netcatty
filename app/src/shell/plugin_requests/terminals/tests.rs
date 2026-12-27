use super::*;

#[::core::prelude::v1::test]
fn terminal_and_workspace_approvals_are_distinct_and_host_owned() {
    for locale in ["en", "zh-CN", "zh-TW", "es", "ru"] {
        let mut titles = std::collections::HashSet::new();
        let mut bodies = std::collections::HashSet::new();
        for method in [
            "terminals.listSessions",
            "terminals.readScreen",
            "terminals.sendInput",
            "terminals.openLocal",
            "workspace.listTabs",
            "workspace.focusTab",
        ] {
            let (title, body) = approval(locale, method).unwrap();
            assert!(titles.insert(title), "duplicate title for {method}");
            assert!(bodies.insert(body), "duplicate body for {method}");
            assert!(!body.is_empty());
        }
        assert!(approval(locale, "terminals.untrusted").is_none());
        assert!(approval(locale, "workspace.untrusted").is_none());
    }
}

#[cfg(all(feature = "ui-tests", unix))]
mod window {
    use super::*;
    use crate::shell::ui_test_support::{
        advance_between_actions, click, test_app, wait, window, window_with_vault,
    };
    use gpui_kit::test::TestWindowExt;
    use netcatty_transport::{plugin_host::CommandSelection, traits::PluginHostService};
    use std::io::Write;

    const OWNER: &str = "example.terminals";

    fn package(path: &std::path::Path) {
        if let Some(source) = std::env::var_os("NETCATTY_TEST_TERMINALS_NCPKG") {
            std::fs::copy(source, path).unwrap();
            return;
        }
        let mut archive = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let mut manifest: Json = serde_json::from_str(include_str!(
            "../../../../../crates/netcatty-transport/src/plugin_host/qjs/terminals/fixture/netcatty.plugin.json"
        ))
        .unwrap();
        manifest["engines"]["api"] = json!(">=0.2.0 <0.3.0");
        for (name, contents) in [
            ("netcatty.plugin.json", manifest.to_string()),
            (
                "main.js",
                include_str!(
                    "../../../../../crates/netcatty-transport/src/plugin_host/qjs/terminals/fixture/main.js"
                )
                .to_owned(),
            ),
        ] {
            archive
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
    }

    #[::core::prelude::v1::test]
    fn tabs_sessions_and_screens_match_the_electron_shape() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        // One recorded session log, so the tab list has every Electron kind.
        let mut vault = VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
        vault
            .record_connection_log(
                serde_json::from_value(json!({
                    "id": "session",
                    "hostId": "sample",
                    "hostLabel": "recording",
                    "hostname": "local",
                    "username": "user",
                    "protocol": "ssh",
                    "startTime": 1_740_000_000_000_i64,
                    "localUsername": "user",
                    "localHostname": "local",
                    "saved": true,
                    "terminalData": "recorded line\r\n"
                }))
                .unwrap(),
            )
            .unwrap();
        let (app, shell, mut ui) = window_with_vault(dir.path(), test_app(), vault);
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        let mode = |permission: &str, choice: &str| {
            let revision = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &revision)
                .unwrap();
        };
        mode("commands", "allow");
        for permission in [
            "terminal.metadata",
            "terminal.output",
            "terminal.input",
            "ui.interact",
            "workspace.read",
            "workspace.navigate",
        ] {
            mode(permission, "allow");
        }
        let start = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface":"keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };
        let run = |ui: &mut VisualTestContext, key: &str| {
            let operation = start(key);
            wait(ui, "completed terminal request", |_| operation.is_finished());
            assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
            io.block_on(operation).unwrap().unwrap()
        };

        // A standalone terminal, an explicit workspace and a desktop tab that
        // has no terminal behind it.
        let tab_id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.active_tab_id.clone()
            })
        });
        let standalone = format!("sess-{tab_id}");
        let (workspace_id, member_id) = ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let workspace_id = s.create_workspace_targets(true, &[], cx).unwrap().unwrap();
                let workspace = s.workspace_controller.get_workspace(&workspace_id).unwrap();
                let member = workspace.read(cx).focused_session_id.clone();
                (workspace_id, member)
            })
        });
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.tabs.push(WorkTabItem {
                    id: "tab-desktop".into(),
                    title: "Desktop".into(),
                    kind: WorkTabKind::Vnc,
                    host_id: None,
                    distro: None,
                    address: Some("127.0.0.1:5900".into()),
                    status: SessionStatus::Connecting,
                });
            })
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::SelectNavSection(VaultNavSection::Logs),
                    w,
                    cx,
                );
                s.open_log_replay("session", w, cx);
            })
        });
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            "log-session"
        );

        // A member session focuses its workspace, and the workspace reports
        // itself as the active tab.
        let member = run(&mut ui, "Ctrl+Shift+M");
        assert_eq!(member["focused"], true);
        assert_eq!(member["sessionId"], member_id.as_str());
        assert_eq!(member["workspaceId"], workspace_id.as_str());
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            workspace_id
        );

        let flow = run(&mut ui, "Ctrl+Shift+U");
        let sessions = flow["sessions"]["sessions"].as_array().unwrap();
        let summary = sessions
            .iter()
            .find(|s| s["sessionId"] == member_id.as_str())
            .expect("workspace member listed");
        assert_eq!(summary["workspaceId"], workspace_id.as_str());
        assert_eq!(summary["active"], true);
        assert_eq!(summary["protocol"], "local");
        let standalone_summary = sessions
            .iter()
            .find(|s| s["sessionId"] == standalone.as_str())
            .expect("standalone session listed");
        assert!(standalone_summary.get("workspaceId").is_none());
        assert_eq!(standalone_summary["active"], false);
        let desktop = sessions
            .iter()
            .find(|s| s["sessionId"] == "tab-desktop")
            .expect("desktop session listed");
        assert_eq!(desktop["protocol"], "vnc");
        assert_eq!(desktop["status"], "connecting");
        assert_eq!(flow["tabs"]["activeTabId"], workspace_id.as_str());
        assert_eq!(flow["focused"]["focused"], true);
        let tabs = flow["tabs"]["tabs"].as_array().unwrap();
        assert!(tabs
            .iter()
            .any(|t| t["id"] == workspace_id.as_str() && t["kind"] == "workspace"));
        assert!(tabs
            .iter()
            .any(|t| t["id"] == standalone.as_str() && t["kind"] == "session"));
        assert!(tabs
            .iter()
            .any(|t| t["id"] == "log-session" && t["kind"] == "log"));
        assert!(tabs
            .iter()
            .any(|t| t["id"] == "tab-desktop" && t["kind"] == "session"));

        // The vault reports itself as the active tab, like Electron.
        let after_vault = run(&mut ui, "Ctrl+Shift+Y");
        assert_eq!(after_vault["activeTabId"], "vault");
        assert!(after_vault["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "vault" && t["active"] == true));

        // The workspace, the log and an unknown tab.
        let workspace = run(&mut ui, "Ctrl+Shift+N");
        assert_eq!(workspace["focused"], true);
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            workspace_id
        );
        let log = run(&mut ui, "Ctrl+Shift+L");
        assert_eq!(log["focused"], true);
        assert_eq!(log["tabId"], "log-session");
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            "log-session"
        );
        let unknown = run(&mut ui, "Ctrl+Shift+T");
        assert_eq!(unknown["focused"], false);
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            "log-session"
        );

        // Bounded reads, an unknown session and a log tab that is not a session.
        let member_screen = run(&mut ui, "Ctrl+Shift+R");
        assert_eq!(member_screen["sessionId"], member_id.as_str());
        assert!(member_screen["lines"].as_array().unwrap().len() <= 3);
        assert!(member_screen["rows"].as_u64().unwrap() > 0);
        let missing = run(&mut ui, "Ctrl+Shift+Q");
        assert!(
            missing["error"]
                .as_str()
                .is_some_and(|e| e.contains("Terminal session not found")),
            "{missing}"
        );
        let log_screen = run(&mut ui, "Ctrl+Shift+G");
        assert!(
            log_screen["error"]
                .as_str()
                .is_some_and(|e| e.contains("Terminal session not found")),
            "{log_screen}"
        );

        // A known session without a terminal reads empty and accepts input
        // without an error, exactly like Electron.
        let tab_only = run(&mut ui, "Ctrl+Shift+B");
        assert_eq!(tab_only["sessionId"], "tab-desktop");
        assert_eq!(tab_only["protocol"], "vnc");
        assert_eq!(tab_only["screen"]["rows"], 24);
        assert_eq!(tab_only["screen"]["cols"], 80);
        assert_eq!(tab_only["screen"]["lines"], json!([]));
        assert_eq!(tab_only["sent"]["sent"], true);
    }

    #[::core::prelude::v1::test]
    fn plugin_reads_sessions_and_tabs_and_drives_one_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        let mode = |permission: &str, choice: &str| {
            let revision = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &revision)
                .unwrap();
        };
        mode("commands", "allow");
        for permission in [
            "terminal.metadata",
            "terminal.output",
            "terminal.input",
            "ui.interact",
            "workspace.read",
            "workspace.navigate",
        ] {
            mode(permission, "allow");
        }
        let start = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface":"keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };
        let run = |ui: &mut VisualTestContext, key: &str| {
            let operation = start(key);
            wait(ui, "completed terminal request", |_| operation.is_finished());
            assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
            io.block_on(operation).unwrap().unwrap()
        };

        // One local terminal exists before the plugin asks for anything.
        let tab_id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.active_tab_id.clone()
            })
        });
        let session_id = format!("sess-{tab_id}");
        assert!(
            ui.read(|cx| shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_session(&session_id)
                .is_some())
        );

        let flow = run(&mut ui, "Ctrl+Shift+U");
        let sessions = flow["sessions"]["sessions"].as_array().unwrap();
        let summary = sessions
            .iter()
            .find(|s| s["sessionId"] == session_id.as_str())
            .expect("live session listed");
        assert_eq!(summary["protocol"], "local");
        assert_eq!(summary["hostname"], "");
        assert!(summary["label"].as_str().is_some_and(|l| !l.is_empty()));
        assert!(summary["status"] == "connected" || summary["status"] == "connecting");
        assert_eq!(summary["active"], true);
        assert!(summary.get("username").is_none());
        assert!(summary.get("workspaceId").is_none());

        assert_eq!(flow["screen"]["sessionId"], session_id.as_str());
        assert!(flow["screen"]["rows"].as_u64().unwrap() > 0);
        assert!(flow["screen"]["cols"].as_u64().unwrap() > 0);
        assert!(flow["screen"]["lines"].as_array().is_some());

        let tabs = flow["tabs"]["tabs"].as_array().unwrap();
        assert!(tabs.iter().any(|t| t["id"] == "vault" && t["kind"] == "vault"));
        assert!(tabs
            .iter()
            .any(|t| t["id"] == session_id.as_str() && t["kind"] == "session"));
        assert_eq!(flow["focused"]["focused"], true);
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            VAULT_TAB_ID.to_owned()
        );

        // Input reaches exactly this session and comes back on its own screen.
        let sent = run(&mut ui, "Ctrl+Shift+V");
        assert_eq!(sent["sessionId"], session_id.as_str());
        assert_eq!(sent["result"]["sent"], true);
        wait(&mut ui, "marker echoed by the shell", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .screen_snapshot_text(&session_id, 200, cx)
                    .unwrap_or_default()
                    .contains("netcatty-plugin-marker")
            })
        });
        let verified = run(&mut ui, "Ctrl+Shift+W");
        assert_eq!(verified["sessionId"], session_id.as_str());
        assert!(verified["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("netcatty-plugin-marker")));

        // A standalone session tab is focused through its own session id.
        let focused = run(&mut ui, "Ctrl+Shift+Z");
        assert_eq!(focused["focused"], true);
        assert_eq!(
            ui.read(|cx| shell.read(cx).active_tab_id.clone()),
            tab_id
        );
        let unknown = run(&mut ui, "Ctrl+Shift+T");
        assert_eq!(unknown["focused"], false);

        let opened = run(&mut ui, "Ctrl+Shift+X");
        assert_eq!(opened["opened"], true);
        let new_session = opened["sessionId"].as_str().expect("new session id");
        assert_ne!(new_session, session_id);
        assert!(ui.read(|cx| shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(new_session)
            .is_some()));
        let listed = run(&mut ui, "Ctrl+Shift+Y");
        assert!(listed["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == new_session));

        // A locked application refuses every one of these requests.
        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = true));
        let operation = start("Ctrl+Shift+V");
        wait(&mut ui, "locked refusal", |_| operation.is_finished());
        assert!(io.block_on(operation).unwrap().is_err());
        ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = false));
    }

    #[::core::prelude::v1::test]
    fn ask_mode_shows_the_host_approval_before_any_input_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        let mode = |permission: &str, choice: &str| {
            let revision = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &revision)
                .unwrap();
        };
        mode("commands", "allow");
        for permission in [
            "terminal.metadata",
            "terminal.output",
            "ui.interact",
            "workspace.read",
            "workspace.navigate",
        ] {
            mode(permission, "allow");
        }
        mode("terminal.input", "ask");
        let start = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface":"keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
            })
        });

        // Denying the prompt leaves the terminal untouched.
        let denied = start("Ctrl+Shift+V");
        wait(&mut ui, "input approval", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.asks_terminal("terminals.sendInput"))
            })
        });
        assert!(ui.debug_bounds("plugin-approve").is_some());
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "denied send", |_| denied.is_finished());
        assert!(io.block_on(denied).unwrap().is_err());
        assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));

        // Approving it sends exactly one line to that session.
        let approved = start("Ctrl+Shift+V");
        wait(&mut ui, "input approval again", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.asks_terminal("terminals.sendInput"))
            })
        });
        click(&mut ui, "plugin-approve");
        wait(&mut ui, "approved send", |_| approved.is_finished());
        let result = io.block_on(approved).unwrap().unwrap();
        assert_eq!(result["result"]["sent"], true);
        let session_id = result["sessionId"].as_str().unwrap().to_owned();
        wait(&mut ui, "approved marker echoed", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .screen_snapshot_text(&session_id, 200, cx)
                    .unwrap_or_default()
                    .contains("netcatty-plugin-marker")
            })
        });
    }

    /// Two live terminals: `terminals.sendInput(A)` reaches ONLY A and never broadcasts to B.
    #[::core::prelude::v1::test]
    fn two_live_terminals_isolate_send_input_without_broadcast() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        for permission in [
            "commands",
            "terminal.metadata",
            "terminal.output",
            "terminal.input",
            "ui.interact",
            "workspace.read",
            "workspace.navigate",
        ] {
            let rev = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, "allow", &rev)
                .unwrap();
        }
        let tab_a = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.active_tab_id.clone()
            })
        });
        let tab_b = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.active_tab_id.clone()
            })
        });
        let sess_a = format!("sess-{tab_a}");
        let sess_b = format!("sess-{tab_b}");
        assert_ne!(sess_a, sess_b);

        let binding = host
            .host_contributions("en")
            .unwrap()
            .bindings
            .into_iter()
            .find(|b| b.key == "Ctrl+Shift+V")
            .expect("send shortcut");
        let execute = host
            .prepare_plugin_command(CommandSelection::Shortcut(
                binding,
                json!({"netcatty.surface":"keybinding"}),
            ))
            .unwrap();
        let op = io.spawn_blocking(execute);
        wait(&mut ui, "sendInput to one session finished", |_| op.is_finished());
        let sent = io.block_on(op).unwrap().unwrap();
        assert_eq!(sent["result"]["sent"], true);
        let target_id = sent["sessionId"].as_str().unwrap().to_owned();
        let other_id = if target_id == sess_a {
            sess_b.clone()
        } else {
            sess_a.clone()
        };

        wait(&mut ui, "marker echoed in targeted session", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .workspace_controller
                    .sessions
                    .screen_snapshot_text(&target_id, 200, cx)
                    .unwrap_or_default()
                    .contains("netcatty-plugin-marker")
            })
        });
        let other_screen = ui.read(|cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .screen_snapshot_text(&other_id, 200, cx)
                .unwrap_or_default()
        });
        assert!(
            !other_screen.contains("netcatty-plugin-marker"),
            "input targeted at {target_id} leaked into {other_id}: {other_screen}"
        );
        io.block_on(host.set_enabled(OWNER, false)).unwrap();
        drop(shell);
        app.quit();
    }

    /// Revoking grants while a `terminal.session-control` or `workspace.tabs` prompt is open
    /// dismisses the dialog immediately and cancels the pending call; session grants work
    /// end-to-end via `"Allow for this session"` and disappear on revoke.
    #[::core::prelude::v1::test]
    fn mid_flight_revoke_and_session_grant_work_for_terminal_and_workspace_prompts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        // Exercise the longer English session caption regardless of OS locale.
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().to_owned())
            .unwrap()
            .update_settings(|settings| settings.ui_language = "en".into())
            .unwrap();
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        let set_mode = |permission: &str, choice: &str| {
            let rev = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &rev)
                .unwrap();
        };
        set_mode("commands", "allow");
        set_mode("terminal.metadata", "allow");
        set_mode("terminal.input", "ask");
        set_mode("workspace.read", "ask");
        set_mode("workspace.navigate", "ask");

        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
            })
        });

        let start = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface":"keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };

        // 1. Mid-flight revoke while `terminals.sendInput` prompt is open.
        let pending_send = start("Ctrl+Shift+V");
        wait(&mut ui, "sendInput ask prompt open", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.asks_terminal("terminals.sendInput"))
            })
        });
        host.revoke_grants(OWNER).unwrap();
        wait(&mut ui, "mid-flight sendInput cancelled", |u| {
            pending_send.is_finished() && u.read(|cx| shell.read(cx).plugin_prompts.is_empty())
        });
        assert!(io.block_on(pending_send).unwrap().is_err());

        // 2. Mid-flight revoke while `workspace.focusTab` prompt is open.
        let pending_focus = start("Ctrl+Shift+T");
        wait(&mut ui, "focusTab ask prompt open", |u| {
            u.read(|cx| {
                shell
                    .read(cx)
                    .plugin_prompts
                    .front()
                    .is_some_and(|p| p.asks_terminal("workspace.focusTab"))
            })
        });
        host.revoke_grants(OWNER).unwrap();
        wait(&mut ui, "mid-flight focusTab cancelled", |u| {
            pending_focus.is_finished() && u.read(|cx| shell.read(cx).plugin_prompts.is_empty())
        });
        assert!(io.block_on(pending_focus).unwrap().is_err());

        // At narrow widths every scope must remain clickable, including
        // Cancel. Check the result of each click through the plugin host.
        let request_tabs = |ui: &mut VisualTestContext| {
            let pending = start("Ctrl+Shift+Y");
            wait(ui, "workspace.listTabs ask prompt", |u| {
                u.read(|cx| {
                    shell
                        .read(cx)
                        .plugin_prompts
                        .front()
                        .is_some_and(|p| p.asks_terminal("workspace.listTabs"))
                })
            });
            let dialog = ui.debug_bounds("plugin-operation").unwrap();
            let buttons = ["plugin-cancel", "plugin-approve-session", "plugin-approve"]
                .map(|id| ui.debug_bounds(id).unwrap());
            eprintln!("workspace.read dialog={dialog:?} actions={buttons:?}");
            for (index, button) in buttons.iter().enumerate() {
                assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
                assert!(button.top() >= dialog.top() && button.bottom() <= dialog.bottom());
                assert!(buttons[..index].iter().all(|other| !button.intersects(other)));
            }
            pending
        };
        ui.simulate_resize(gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(640.)));
        for (action, approved) in [("plugin-cancel", false), ("plugin-approve", true)] {
            let pending = request_tabs(&mut ui);
            click(&mut ui, action);
            wait(&mut ui, "scoped listTabs response", |_| pending.is_finished());
            assert_eq!(io.block_on(pending).unwrap().is_ok(), approved);
            assert!(host.permission_snapshot(OWNER, "1.0.0").unwrap().grants.is_empty());
        }

        // 3. "Allow for this session" remembers the grant and skips prompt on second call.
        let first_list = request_tabs(&mut ui);
        click(&mut ui, "plugin-approve-session");
        wait(&mut ui, "first listTabs completed", |_| first_list.is_finished());
        assert!(io.block_on(first_list).unwrap().is_ok());

        let snap = host.permission_snapshot(OWNER, "1.0.0").unwrap();
        assert!(
            snap.grants.iter().any(|g| g.permission == "workspace.read" && g.scope == "session"),
            "session grant should appear in settings permission snapshot: {:?}",
            snap.grants
        );

        let second_list = start("Ctrl+Shift+Y");
        wait(&mut ui, "second listTabs skips prompt", |_| second_list.is_finished());
        assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
        assert!(io.block_on(second_list).unwrap().is_ok());

        // Reading tabs must not grant navigation, even in the same runtime.
        let navigate = start("Ctrl+Shift+T");
        wait(&mut ui, "navigation still prompts after listTabs grant", |u| {
            u.read(|cx| {
                shell.read(cx).plugin_prompts.front()
                    .is_some_and(|p| p.asks_terminal("workspace.focusTab"))
            })
        });
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "navigation denied", |_| navigate.is_finished());
        assert!(io.block_on(navigate).unwrap().is_err());
        let grants = host.permission_snapshot(OWNER, "1.0.0").unwrap().grants;
        assert_eq!(grants.len(), 1);
        assert_eq!(grants[0].permission, "workspace.read");

        host.revoke_grants(OWNER).unwrap();
        assert!(
            host.permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .grants
                .is_empty()
        );
        let after_revoke = request_tabs(&mut ui);
        click(&mut ui, "plugin-cancel");
        wait(&mut ui, "revoked listTabs response", |_| after_revoke.is_finished());
        assert!(io.block_on(after_revoke).unwrap().is_err());
        io.block_on(host.set_enabled(OWNER, false)).unwrap();
        drop(shell);
        app.quit();
    }

    /// Long running resource check: every read, write, focus, cancelled
    /// approval and plugin restart must leave nothing behind.
    #[::core::prelude::v1::test]
    #[ignore = "long resource cycle, run with --ignored"]
    fn terminal_cycles_release_their_resources() {
        let rounds: usize = std::env::var("NETCATTY_TERMINAL_ROUNDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(100);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("terminals.ncpkg");
        package(&path);
        // Optional short history lets the test cross the eviction boundary
        // without changing the normal, full-history workload.
        let scrollback = std::env::var("NETCATTY_TERMINAL_TEST_SCROLLBACK")
            .ok()
            .map(|v| v.parse::<u32>().expect("scrollback rows"));
        if let Some(rows) = scrollback {
            assert!((1..=100_000).contains(&rows));
            crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().to_owned())
                .unwrap()
                .update_settings(|settings| settings.terminal_settings.scrollback = rows)
                .unwrap();
        }
        let (app, shell, mut ui) = window(dir.path());
        app.background_executor.allow_parking();
        let (host, io) = ui.read(|cx| {
            let root = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
            (
                crate::runtime::plugin_host_views::controller(Some(root), cx)
                    .unwrap()
                    .plugin_host_service(),
                TokioRuntime::handle(cx),
            )
        });
        io.block_on(host.install_ncpkg(&path)).unwrap();
        io.block_on(host.set_enabled(OWNER, true)).unwrap();
        let mode = |permission: &str, choice: &str| {
            let revision = host
                .permission_snapshot(OWNER, "1.0.0")
                .unwrap()
                .policy_revision;
            host.set_permission_mode(OWNER, permission, choice, &revision)
                .unwrap();
        };
        mode("commands", "allow");
        for permission in [
            "terminal.metadata",
            "terminal.output",
            "terminal.input",
            "ui.interact",
            "workspace.read",
            "workspace.navigate",
        ] {
            mode(permission, "allow");
        }
        let start = |key: &str| {
            let binding = host
                .host_contributions("en")
                .unwrap()
                .bindings
                .into_iter()
                .find(|b| b.key == key)
                .expect("installed shortcut");
            let execute = host
                .prepare_plugin_command(CommandSelection::Shortcut(
                    binding,
                    json!({"netcatty.surface":"keybinding"}),
                ))
                .unwrap();
            io.spawn_blocking(execute)
        };
        let run = |ui: &mut VisualTestContext, key: &str| {
            let operation = start(key);
            wait(ui, "completed terminal request", |_| operation.is_finished());
            assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
            io.block_on(operation).unwrap().unwrap()
        };
        let tab_id = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.active_tab_id.clone()
            })
        });
        let session_id = format!("sess-{tab_id}");
        let only = std::env::var("NETCATTY_TERMINAL_ONLY").unwrap_or_default();
        let on = |name: &str| only.is_empty() || only.split(',').any(|part| part == name);
        let wants = |name: &str| only.split(',').any(|part| part == name);
        let sessions_before = ui.read(|cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .session_entities()
                .len()
        });

        let mut cycle = |round: usize| {
            if on("flow") {
                let flow = run(&mut ui, "Ctrl+Shift+U");
                assert!(!flow["sessions"]["sessions"].as_array().unwrap().is_empty());
                assert_eq!(flow["focused"]["focused"], true);
            }

            if on("send") || wants("sendonly") {
                let sent = run(&mut ui, "Ctrl+Shift+V");
                assert_eq!(sent["sessionId"], session_id.as_str());
                assert_eq!(sent["result"]["sent"], true);
            }
            if (on("send") || wants("verify")) && !wants("sendonly") {
                let verified = run(&mut ui, "Ctrl+Shift+W");
                assert!(
                    verified["lines"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|line| line.as_str().unwrap().contains("netcatty-plugin-marker")),
                    "round {round} lost the marker"
                );
            }

            if on("focus") {
                let focused = run(&mut ui, "Ctrl+Shift+Z");
                assert_eq!(focused["focused"], true);
                let unknown = run(&mut ui, "Ctrl+Shift+T");
                assert_eq!(unknown["focused"], false);
                let tabs = run(&mut ui, "Ctrl+Shift+Y");
                assert_eq!(tabs["activeTabId"], session_id.as_str());
            }

            // A cancelled approval leaves no prompt and no input behind.
            if on("denied") {
                mode("terminal.input", "ask");
                let denied = start("Ctrl+Shift+V");
                wait(&mut ui, "input approval", |u| {
                    u.read(|cx| {
                        shell
                            .read(cx)
                            .plugin_prompts
                            .front()
                            .is_some_and(|p| p.asks_terminal("terminals.sendInput"))
                    })
                });
                click(&mut ui, "plugin-cancel");
                wait(&mut ui, "denied send", |_| denied.is_finished());
                assert!(io.block_on(denied).unwrap().is_err());
                assert!(ui.read(|cx| shell.read(cx).plugin_prompts.is_empty()));
                mode("terminal.input", "allow");
            }

            if wants("modes") {
                mode("terminal.input", "ask");
                mode("terminal.input", "allow");
            }

            if wants("directwrite") {
                ui.update(|_, cx| {
                    let entity = shell
                        .read(cx)
                        .workspace_controller
                        .sessions
                        .get_session(&session_id)
                        .expect("live session");
                    entity.update(cx, |session, cx| {
                        session.send_input_local_only(
                            bytes::Bytes::from_static(b"echo netcatty-plugin-marker\n"),
                            cx,
                        )
                    });
                });
                wait(&mut ui, "direct write echoed", |u| {
                    u.read(|cx| {
                        shell
                            .read(cx)
                            .workspace_controller
                            .sessions
                            .screen_snapshot_text(&session_id, 200, cx)
                            .unwrap_or_default()
                            .contains("netcatty-plugin-marker")
                    })
                });
            }

            if wants("writenorender") {
                ui.update(|_, cx| {
                    let entity = shell
                        .read(cx)
                        .workspace_controller
                        .sessions
                        .get_session(&session_id)
                        .expect("live session");
                    entity.update(cx, |session, cx| {
                        session.send_input_local_only(
                            bytes::Bytes::from_static(b"echo netcatty-plugin-marker\n"),
                            cx,
                        )
                    });
                });
                ui.run_until_parked();
                std::thread::sleep(std::time::Duration::from_millis(30));
            }

            if wants("rendernowrite") {
                for _ in 0..4 {
                    ui.update(|w, cx| w.render_frame(cx));
                }
            }

            // Restarting the plugin keeps its grants and its next call works.
            if round % 10 == 0 {
                if on("restart") {
                    io.block_on(host.set_enabled(OWNER, false)).unwrap();
                    io.block_on(host.set_enabled(OWNER, true)).unwrap();
                    let after_restart = run(&mut ui, "Ctrl+Shift+U");
                    assert_eq!(after_restart["focused"]["focused"], true);
                }
            }
            if let Some(rows) = scrollback.filter(|_| round % 10 == 0) {
                ui.read(|cx| {
                    let entity = shell
                        .read(cx)
                        .workspace_controller
                        .sessions
                        .get_session(&session_id)
                        .expect("live terminal");
                    let session = entity.read(cx);
                    assert_eq!(session.config.scrollback, rows as usize);
                    let history = session.engine.snapshot(false).history_size;
                    assert!(history <= rows as usize);
                    eprintln!("terminal history {history}/{rows}");
                });
            }
            advance_between_actions(&mut ui);
        };
        for round in 1..=rounds {
            // A headless test has no native event loop to drain temporary
            // Foundation objects between user actions.
            #[cfg(target_os = "macos")]
            objc2::rc::autoreleasepool(|_| cycle(round));
            #[cfg(not(target_os = "macos"))]
            cycle(round);
            if round % 10 == 0 {
                eprintln!("terminals completed {round} cycles");
                #[cfg(all(feature = "ui-tests", target_os = "macos"))]
                crate::runtime::plugin_test_memory::report();
            }
        }

        assert_eq!(
            ui.read(|cx| shell
                .read(cx)
                .workspace_controller
                .sessions
                .session_entities()
                .len()),
            sessions_before,
            "the cycle must not accumulate sessions"
        );
        io.block_on(host.set_enabled(OWNER, false)).unwrap();
        drop(shell);
        app.quit();
    }
}
