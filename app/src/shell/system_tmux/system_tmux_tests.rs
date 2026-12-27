use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::super::ui_test_support::{click, window};
    use super::*;
    use crate::chrome::side_panel::state::SystemManagerTab;
    use gpui_kit::test::TestWindowExt;
    use std::process::{Command, Output};
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    fn system_list_confirmation_belongs_to_the_connection_attempt() {
        use crate::chrome::side_panel::state::SystemConfirmAction;
        use netcatty_transport::{system_manager::ServiceScope, types::SystemdAction};

        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        ui.update(|_, cx| shell.update(cx, |shell, cx| {
            for action in [
                SystemConfirmAction::SignalProcess { pid: 71121, signal: "TERM" },
                SystemConfirmAction::ServiceAction {
                    unit: "A121.service".into(), scope: ServiceScope::User, action: SystemdAction::Start,
                },
            ] {
                let attempt = Some(uuid::Uuid::new_v4());
                shell.bind_system_source(attempt, cx);
                shell.side_panel_state.system.confirm_action = Some(action.clone());
                shell.bind_system_source(attempt, cx);
                assert_eq!(shell.side_panel_state.system.confirm_action, Some(action));
                shell.bind_system_source(Some(uuid::Uuid::new_v4()), cx);
                assert!(shell.side_panel_state.system.confirm_action.is_none());
            }
        }));
    }

    fn fixture(args: &[&str]) -> Output {
        Command::new("docker")
            .args([
                "exec",
                "--user",
                "testuser",
                "netcatty-gpui-test-host",
                "/usr/bin/tmux",
            ])
            .args(args)
            .output()
            .unwrap()
    }
    fn run(args: &[&str]) {
        let out = fixture(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    fn until(
        ui: &mut VisualTestContext,
        what: &str,
        mut condition: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let start = Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if condition(ui) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires the isolated SSH server with tmux"]
    fn native_tmux_cards_load_real_windows_and_isolate_reconnections() {
        let unique = uuid::Uuid::new_v4().simple().to_string();
        let a = format!("nct-ca-{}", &unique[..8]);
        let b = format!("nct-cb-{}", &unique[..8]);
        let c = format!("nct-cc-{}", &unique[..8]);
        let d = format!("nct-cd-{}", &unique[..8]);
        struct Owned(Vec<String>);
        impl Drop for Owned {
            fn drop(&mut self) {
                for name in &self.0 {
                    let _ = fixture(&["kill-session", "-t", &format!("={name}")]);
                }
            }
        }
        let _owned = Owned(vec![a.clone(), b.clone(), c.clone(), d.clone()]);
        for name in [&a, &b] {
            run(&["new-session", "-d", "-s", name, "-n", "log"]);
        }
        run(&["new-window", "-t", &format!("{a}:7"), "-n", "release notes"]);
        run(&["select-window", "-t", &format!("{a}:7")]);
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = window(root.path());
        let open = |ui: &mut VisualTestContext, id: &str| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let host = netcatty_domain::models::Host {
                        id: id.into(),
                        hostname: "127.0.0.1".into(),
                        username: "testuser".into(),
                        port: Some(22222),
                        label: id.into(),
                        ..Default::default()
                    };
                    s.vault_runtime
                        .as_mut()
                        .unwrap()
                        .save_host_form_with_password(
                            host.clone(),
                            Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()),
                        )
                        .unwrap();
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&host),
                        "",
                    );
                    s.activate_vault_host(id.into(), w, cx);
                })
            });
            until(ui, "authenticated fixture", |ui| {
                if ui
                    .debug_bounds("connection-action-Add and continue")
                    .is_some()
                {
                    click(ui, "connection-action-Add and continue");
                }
                ui.update(|_, cx| {
                    let s = shell.read(cx);
                    s.workspace_controller
                        .focused_session_id(&s.active_tab_id, cx)
                        .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                        .is_some_and(|t| {
                            t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                        })
                })
            });
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    if !s.side_panel_state.open
                        || !s.side_panel_state.has_tool(SidePanelTool::SystemManager)
                    {
                        s.side_panel_state
                            .toggle_tool_from_external_trigger(SidePanelTool::SystemManager);
                    }
                    s.handle_side_panel_action(
                        SidePanelAction::SystemSelectTab(SystemManagerTab::Tmux),
                        w,
                        cx,
                    );
                    s.trigger_live_system_manager_refresh(cx);
                })
            });
        };
        let card = |name: &str| -> &'static str {
            Box::leak(format!("sp-tmux-card-{name}").into_boxed_str())
        };
        let card_a = card(&a);
        let card_b = card(&b);
        open(&mut ui, "host-a");
        until(&mut ui, "both real tmux session cards", |ui| {
            ui.debug_bounds(card_a).is_some() && ui.debug_bounds(card_b).is_some()
        });
        click(&mut ui, card_a);
        click(&mut ui, card_b);
        let win_a: &'static str = Box::leak(format!("sp-tmux-window-{a}-7").into_boxed_str());
        until(
            &mut ui,
            "real nonsequential window and sibling details",
            |ui| {
                ui.debug_bounds(win_a).is_some()
                    && ui.update(|_, cx| {
                        shell
                            .read(cx)
                            .side_panel_state
                            .system
                            .tmux_details
                            .get(&b)
                            .is_some_and(|r| !r.loading && !r.windows.is_empty())
                    })
            },
        );
        ui.update(|_, cx| {
            let state = &shell.read(cx).side_panel_state.system;
            assert_eq!(state.expanded_tmux.len(), 2);
            assert!(state.tmux_details[&a]
                .windows
                .iter()
                .any(|w| w.index == 7 && w.active && w.name == "release notes"));
            assert!(state.tmux_details[&a]
                .windows
                .iter()
                .any(|w| !w.active && w.name == "log"));
        });
        click(&mut ui, card_a);
        assert!(ui.debug_bounds(win_a).is_none());
        assert!(ui.update(|_, cx| shell
            .read(cx)
            .side_panel_state
            .system
            .expanded_tmux
            .contains(&b)));
        run(&["rename-window", "-t", &format!("{a}:7"), "renamed remotely"]);
        click(&mut ui, card_a);
        until(
            &mut ui,
            "expanded card refreshed renamed remote window",
            |ui| {
                ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .side_panel_state
                        .system
                        .tmux_details
                        .get(&a)
                        .is_some_and(|r| r.windows.iter().any(|w| w.name == "renamed remotely"))
                })
            },
        );
        click(&mut ui, card_b);
        run(&["kill-session", "-t", &format!("={b}")]);
        click(&mut ui, card_b);
        let error: &'static str = Box::leak(format!("sp-tmux-error-{b}").into_boxed_str());
        until(
            &mut ui,
            "deleted remote session reports the query failure",
            |ui| ui.debug_bounds(error).is_some(),
        );
        assert!(ui.update(
            |_, cx| shell.read(cx).side_panel_state.system.tmux_details[&b]
                .error
                .is_some()
        ));
        let id = |v: String| -> &'static str { Box::leak(v.into_boxed_str()) };
        let new_window = id(format!("sp-tmux-add-window-{a}"));
        click(&mut ui, new_window);
        click(&mut ui, "sp-tmux-name");
        ui.simulate_input("managed window");
        click(&mut ui, "sp-tmux-submit");
        until(&mut ui, "new window came back from the server", |ui| {
            ui.update(|_, cx| {
                shell.read(cx).side_panel_state.system.tmux_details[&a]
                    .windows
                    .iter()
                    .any(|w| w.name == "managed window")
            })
        });
        let idx = ui.update(|_, cx| {
            shell.read(cx).side_panel_state.system.tmux_details[&a]
                .windows
                .iter()
                .find(|w| w.name == "managed window")
                .unwrap()
                .index
        });
        let rename = id(format!("sp-tmux-rename-window-{a}-{idx}"));
        click(&mut ui, rename);
        click(&mut ui, "sp-tmux-name");
        ui.simulate_keystrokes("cmd-a");
        ui.simulate_input("renamed by user");
        click(&mut ui, "sp-tmux-submit");
        until(&mut ui, "server reports manually renamed window", |ui| {
            ui.update(|_, cx| {
                shell.read(cx).side_panel_state.system.tmux_details[&a]
                    .windows
                    .iter()
                    .any(|w| w.name == "renamed by user")
            })
        });
        let kill = id(format!("sp-tmux-kill-window-{a}-{idx}"));
        click(&mut ui, kill);
        click(&mut ui, "sp-tmux-cancel");
        assert!(fixture(&[
            "display-message",
            "-p",
            "-t",
            &format!("{a}:{idx}"),
            "#{window_name}"
        ])
        .stdout
        .starts_with(b"renamed by user"));
        click(&mut ui, kill);
        click(&mut ui, "sp-tmux-submit");
        until(&mut ui, "confirmed removal reads the server result", |ui| {
            ui.update(|_, cx| {
                shell.read(cx).side_panel_state.system.tmux_details[&a]
                    .windows
                    .iter()
                    .all(|w| w.index != idx)
            })
        });
        let attach = id(format!("sp-tmux-attach-window-{a}-7"));
        click(&mut ui, attach);
        until(
            &mut ui,
            "real separate tmux client attached to the chosen window",
            |_| {
                let r = fixture(&[
                    "list-clients",
                    "-t",
                    &format!("={a}"),
                    "-F",
                    "#{client_session}:#{window_index}",
                ]);
                String::from_utf8_lossy(&r.stdout)
                    .lines()
                    .any(|l| l == format!("{a}:7"))
            },
        );
        ui.update(|_, cx| shell.update(cx, |s, cx| s.trigger_live_system_manager_refresh(cx)));
        let detach = id(format!("sp-tmux-detach-{a}"));
        until(&mut ui, "attached badge and live client name", |ui| {
            ui.debug_bounds(detach).is_some()
                && ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .side_panel_state
                        .system
                        .tmux_details
                        .get(&a)
                        .is_some_and(|r| !r.clients.is_empty())
                })
        });
        click(&mut ui, detach);
        click(&mut ui, "sp-tmux-submit");
        until(&mut ui, "server confirms detach", |ui| {
            ui.debug_bounds(detach).is_none()
        });
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                use crate::chrome::vault::snippets::{ScriptTrigger, SnippetItem, SnippetKind};
                s.vault_subpages.snippets.items.push(SnippetItem {
                    id: "tmux-live-fixture".into(),
                    name: c.clone(),
                    package_path: String::new(),
                    kind: SnippetKind::Snippet,
                    trigger: ScriptTrigger::Manual,
                    code: "tmux set-option @nct_created saved-snippet".into(),
                    variables: vec![],
                });
            })
        });
        click(&mut ui, "sp-tmux-create");
        click(&mut ui, "sp-tmux-snippets");
        click(&mut ui, "sp-tmux-snippet-tmux-live-fixture");
        click(&mut ui, "sp-tmux-submit");
        let created_card = card(&c);
        until(
            &mut ui,
            "saved command created the requested session",
            |ui| {
                ui.debug_bounds(created_card).is_some()
                    && fixture(&["show-options", "-qv", "-t", &c, "@nct_created"])
                        .stdout
                        .starts_with(b"saved-snippet")
            },
        );
        let rename_session = id(format!("sp-tmux-rename-{c}"));
        click(&mut ui, rename_session);
        click(&mut ui, "sp-tmux-name");
        ui.simulate_keystrokes("cmd-a");
        ui.simulate_input(&d);
        click(&mut ui, "sp-tmux-submit");
        let kill_session = id(format!("sp-tmux-kill-{d}"));
        until(&mut ui, "session rename read back from server", |ui| {
            ui.debug_bounds(kill_session).is_some() && ui.debug_bounds(created_card).is_none()
        });
        click(&mut ui, kill_session);
        click(&mut ui, "sp-tmux-cancel");
        assert!(fixture(&["has-session", "-t", &format!("={d}")])
            .status
            .success());
        click(&mut ui, kill_session);
        click(&mut ui, "sp-tmux-submit");
        until(&mut ui, "confirmed session termination", |ui| {
            ui.debug_bounds(kill_session).is_none()
                && !fixture(&["has-session", "-t", &format!("={d}")])
                    .status
                    .success()
        });
        click(&mut ui, "sp-tmux-create");
        click(&mut ui, "sp-tmux-submit");
        assert!(ui.debug_bounds("sp-tmux-name").is_some());
        click(&mut ui, "sp-tmux-name");
        ui.simulate_input(&c);
        click(&mut ui, "sp-tmux-command");
        ui.simulate_input("tmux set-option @nct_created typed-command");
        click(&mut ui, "sp-tmux-name");
        ui.update(|window, cx| {
            let state = &shell.read(cx).side_panel_state.system;
            let pre = format!("sp.tmux.{}.", state.source_attempt.unwrap());
            assert_eq!(
                crate::ui_bridge::UiInputRegistry::value(window.window_handle().window_id(), &format!("{pre}name"), cx),
                c
            );
            assert_eq!(
                crate::ui_bridge::UiInputRegistry::value(window.window_handle().window_id(), &format!("{pre}command"), cx),
                "tmux set-option @nct_created typed-command"
            );
        });
        ui.simulate_keystrokes("cmd-enter");
        until(
            &mut ui,
            "keyboard submits a custom tmux startup command",
            |ui| {
                ui.debug_bounds(created_card).is_some()
                    && fixture(&["show-options", "-qv", "-t", &c, "@nct_created"])
                        .stdout
                        .starts_with(b"typed-command")
            },
        );
        let previous_requests = ui.update(|_, cx| {
            shell
                .read(cx)
                .side_panel_state
                .system
                .tmux_details
                .values()
                .map(|r| r.request)
                .collect::<std::collections::HashSet<_>>()
        });
        let first = ui.update(|_, cx| shell.read(cx).side_panel_state.system.source_attempt);
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                s.settings_runtime
                    .as_mut()
                    .unwrap()
                    .settings_mut()
                    .terminal_settings
                    .server_stats_refresh_interval = 2
            })
        });
        open(&mut ui, "host-b");
        until(&mut ui, "new owning connection", |ui| {
            let visible = ui.debug_bounds(card_a).is_some();
            ui.update(|_, cx| {
                let state = &shell.read(cx).side_panel_state.system;
                visible
                    && state.source_attempt.is_some()
                    && state.source_attempt != first
                    && state
                        .tmux_details
                        .values()
                        .all(|r| !previous_requests.contains(&r.request))
                    && state.expanded_tmux.is_empty()
            })
        });
        click(&mut ui, card_a);
        until(&mut ui, "fresh connection reads its real windows", |ui| {
            ui.debug_bounds(win_a).is_some()
        });
        run(&["new-window", "-t", &format!("{a}:9"), "-n", "polled"]);
        let new_row = id(format!("sp-tmux-window-{a}-9"));
        until(
            &mut ui,
            "visible tab polls changed remote summaries and refreshes the expanded card",
            |ui| ui.debug_bounds(new_row).is_some(),
        );
    }
}
