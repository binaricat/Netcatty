use super::super::ui_test_support;
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn completion_popup_uses_real_keyboard_mouse_and_shell_echo() {
    use std::time::{Duration, Instant};
    let root =
        std::env::temp_dir().join(format!("netcatty-completion-test-{}", uuid::Uuid::new_v4()));
    let (_test, shell, mut ui) = ui_test_support::window(&root);
    std::fs::write(root.join("example file"), "fixture").unwrap();
    std::fs::create_dir_all(root.join("child/again")).unwrap();
    std::fs::create_dir_all(root.join("child/nested")).unwrap();
    let rc = root.join("isolated-bashrc");
    std::fs::write(
        &rc,
        r#"PS1='test$ '
HISTFILE=/dev/null
bind '"\C-i":"-native"'
"#,
    )
    .unwrap();
    let (session, ws) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let name = "test-completion";
            s.tabs.push(WorkTabItem {
                id: name.into(),
                title: "Completion".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: Some("local".into()),
                status: SessionStatus::Connecting,
            });
            let config = s.terminal_config_for_host(None, cx);
            s.workspace_controller.open_workspace_session(
                name,
                name,
                "Autocomplete",
                "local",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    #[cfg(windows)]
                    program: Some(std::path::PathBuf::from(std::env::var_os("ProgramFiles").unwrap())
                        .join(r"Git\usr\bin\bash.exe").display().to_string()),
                    #[cfg(windows)]
                    env: ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "XDG_CONFIG_HOME"]
                        .into_iter().map(|key| (key.into(), root.display().to_string()))
                        .chain([("PATH".into(), "/usr/bin:/bin".into()), ("INPUTRC".into(), "/dev/null".into()),
                            ("HISTFILE".into(), "/dev/null".into()), ("TERM".into(), "xterm-256color".into())])
                        .collect(),
                    #[cfg(not(windows))]
                    program: Some("/bin/bash".into()),
                    args: vec![
                        "--noprofile".into(),
                        "--rcfile".into(),
                        "./isolated-bashrc".into(),
                        "-i".into(),
                    ],
                    cwd: Some(root.clone()),
                    ..Default::default()
                }),
                None,
                config,
                cx,
            );
            s.set_active_tab_id(name.into());
            (
                s.workspace_controller.sessions.get_session(name).unwrap(),
                s.workspace_controller.get_workspace(name).unwrap(),
            )
        })
    });
    let wait = |
        ui: &mut VisualTestContext,
        label: &str,
        ready: &mut dyn FnMut(&mut VisualTestContext) -> bool,
    | {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(30));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ready(ui) {
                return;
            }
            if Instant::now() >= deadline {
                let (line,screen)=ui.update(|_,cx|{
                    let engine=&session.read(cx).engine;
                    (engine.completion_line(),engine.read_screen_context("viewport",0,300).content.trim_end().to_string())
                });
                panic!("timed out waiting for {label}: echoed={line:?}; shell screen={screen:?}; menu={}; candidate0={}",
                    ui.debug_bounds("terminal-completion-menu").is_some(),ui.debug_bounds("terminal-completion-0").is_some());
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    let line = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .completion_line()
                .map(|x| x.0)
                .unwrap_or_default()
        })
    };
    let mut menu =
        |ui: &mut VisualTestContext| ui.debug_bounds("terminal-completion-menu").is_some();
    wait(&mut ui, "shell", &mut |ui| {
        ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
    });
    ui.update(|w, cx| {
        ws.update(cx, |ws, cx| ws.focus_active_pane(w, cx));
        w.render_frame(cx)
    });
    ui.simulate_input("printf example");
    wait(
        &mut ui,
        "PTY received the typed command exactly once",
        &mut |ui| line(ui) == "printf example",
    );
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "recorded frequency", &mut |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .command_history
                .completions
                .borrow()
                .iter()
                .any(|r| r.command == "printf example")
        })
    });
    // The command is recorded on Enter. Bash may still be printing its output and
    // the next prompt; key sequences are eligible for suggestions only at that prompt.
    wait(&mut ui,"bash redraw after command execution",&mut |ui|ui.update(|_,cx|{
        let engine=&session.read(cx).engine;
        engine.idle_prompt_visible() && engine.read_screen_context("viewport",0,300).content.contains("exampletest$")
    }));
    ui.simulate_input("prin");
    wait(&mut ui, "history menu", &mut menu);
    let bounds = ui.debug_bounds("terminal-completion-menu").unwrap();
    assert!(f32::from(bounds.size.width) <= 400. && f32::from(bounds.size.height) <= 240.);
    ui.simulate_keystrokes("down");
    wait(&mut ui, "down previews history", &mut |ui| {
        line(ui) == "printf example"
    });
    ui.simulate_keystrokes("up");
    wait(&mut ui, "up restores input", &mut |ui| line(ui) == "prin");
    // Bash 3 may repaint its command over a previous unterminated output line and
    // lose the prompt marker entirely. Resume the positive keyboard cases at a fresh prompt.
    let at_prompt = |ui: &mut VisualTestContext, typed: &str| ui.update(|_, cx| {
        session.read(cx).engine.aligned_prompt(typed, true, None).prompt.is_at_prompt
    });
    if !at_prompt(&mut ui, "prin") {
        ui.cx.background_executor.advance_clock(Duration::from_millis(500));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(!menu(&mut ui), "a suggestion with no live prompt cannot be accepted");
        ui.simulate_keystrokes("ctrl-c");
        wait(&mut ui, "fresh shell prompt", &mut |ui| at_prompt(ui, "") && line(ui).is_empty());
        ui.simulate_input("prin");
        wait(&mut ui, "history at the fresh prompt", &mut menu);
    }
    ui.simulate_keystrokes("down");
    wait(&mut ui, "down again", &mut |ui| line(ui) == "printf example");
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "escape restores input", &mut |ui| {
        line(ui) == "prin" && !menu(ui)
    });
    // Popup and ghost modes are exclusive. Exercise real prompt history in
    // each mode instead of depending on a hidden ghost behind the popup.
    let popup = ui.update(|_, cx| {
        let mut prefs = netcatty_terminal::autocomplete::Preferences::default();
        assert!(prefs.popup && !prefs.ghost);
        let original = prefs.clone();
        prefs.popup = false;
        prefs.ghost = true;
        cx.set_global(prefs);
        original
    });
    ui.simulate_input("t");
    wait(&mut ui, "inline history hint", &mut |ui| {
        ui.debug_bounds("terminal-completion-ghost").is_some() && !menu(ui)
    });
    ui.simulate_keystrokes("right");
    wait(&mut ui, "ghost accepts", &mut |ui| {
        line(ui) == "printf example" && !menu(ui)
    });
    ui.simulate_keystrokes("ctrl-u");
    wait(&mut ui, "cleared shell", &mut |ui| line(ui).is_empty());
    ui.update(|_, cx| cx.set_global(popup));
    for (typed, expected) in [
        ("git", "git archive"),
        ("git a", "git archive"),
        ("aw", "aws-vault"),
        ("git commit", "git commit -m"),
        ("date -Is", "date -Iseconds"),
    ] {
        ui.simulate_input(typed);
        wait(&mut ui, "Fig preview", &mut menu);
        ui_test_support::click(&mut ui, "terminal-completion-0");
        wait(&mut ui, expected, &mut |ui| line(ui) == expected && !menu(ui));
        ui.simulate_keystrokes("ctrl-u");
        wait(&mut ui, "clear Fig preview", &mut |ui| line(ui).is_empty());
    }
    ui.simulate_input("git sta");
    wait(&mut ui, "static spec menu", &mut menu);
    ui_test_support::click(&mut ui, "terminal-completion-0");
    wait(&mut ui, "clicked candidate", &mut |ui| {
        line(ui).starts_with("git sta") && line(ui) != "git sta" && !menu(ui)
    });
    ui.simulate_keystrokes("ctrl-u");
    wait(&mut ui, "cleared selection", &mut |ui| line(ui).is_empty());
    ui.simulate_input("cat ./examp");
    wait(&mut ui, "actual local directory listing", &mut menu);
    ui_test_support::click(&mut ui, "terminal-completion-0");
    wait(&mut ui, "file name with space inserted literally", &mut |ui| {
        line(ui) == r"cat ./example\ file"
    });
    ui.simulate_keystrokes("ctrl-u");
    wait(&mut ui, "clear path candidate", &mut |ui| line(ui).is_empty());
    ui.simulate_input("cd ./chi");
    wait(&mut ui, "directory candidate", &mut menu);
    ui.simulate_keystrokes("down");
    wait(&mut ui, "preview folder", &mut |ui| line(ui) == "cd ./child/");
    wait(&mut ui, "subdirectory panel", &mut |ui| {
        ui.debug_bounds("terminal-completion-folder-0").is_some()
    });
    // Electron focuses the first child on Right. Only a subsequent selection
    // change previews its path. Give Bash a chance to echo an unwanted edit.
    ui.simulate_keystrokes("right");
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(8));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(line(&mut ui), "cd ./child/");
        assert!(ui.debug_bounds("terminal-completion-folder-0").is_some());
    }
    ui.simulate_keystrokes("down");
    wait(&mut ui, "nested preview", &mut |ui| {
        line(ui) == "cd ./child/nested/"
    });
    ui.simulate_keystrokes("tab");
    wait(&mut ui, "tab accepts subdirectory", &mut |ui| {
        line(ui) == "cd ./child/nested/" && !menu(ui)
    });
    ui.simulate_keystrokes("ctrl-u");
    wait(&mut ui, "cleared folder", &mut |ui| line(ui).is_empty());
    #[cfg(windows)]
    {
        ui.simulate_input("cat dir/two");
        wait(&mut ui, "before Windows rewrite", &mut |ui| line(ui) == "cat dir/two");
        for (from, to) in [("cat dir/two", "cat dir/one"), ("cat dir/one", "cat dir/")] {
            ui.update(|_, cx| session.update(cx, |s, cx| {
                assert!(s.replace_completion_line(from, to, cx));
            }));
            wait(&mut ui, "Windows full-line replacement", &mut |ui| line(ui) == to);
        }
        ui.simulate_keystrokes("ctrl-u");
        wait(&mut ui, "cleared rewrite", &mut |ui| line(ui).is_empty());
    }
    ui.simulate_input("prin");
    wait(&mut ui, "before native tab", &mut menu);
    ui.simulate_keystrokes("tab");
    wait(&mut ui, "shell owns tab", &mut |ui| line(ui) == "prin-native");
    ui.simulate_keystrokes("ctrl-u");
    wait(&mut ui, "cleared before fullscreen", &mut |ui| {
        line(ui).is_empty()
    });
    ui.simulate_input(r#"printf '\033[?1049h'; IFS= read -r value; printf '\033[?1049l'"#);
    wait(&mut ui, "fullscreen command echo", &mut |ui| {
        line(ui).contains("1049l")
    });
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "alternate screen", &mut |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .read_screen_context("tail", 0, 1)
                .alternate_screen
        })
    });
    ui.simulate_input("prin");
    wait(&mut ui, "full screen accepts literal input", &mut |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .screen_snapshot_text(100)
                .contains("prin")
        })
    });
    assert!(!menu(&mut ui));
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "back to shell", &mut |ui| {
        ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
    });
    ui.simulate_input(
        r#"stty -echo; printf 'Pass%s: ' word; IFS= read -r secret; stty echo; printf '\n'"#,
    );
    wait(&mut ui, "password command echo", &mut |ui| {
        line(ui).contains("stty echo")
    });
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "sensitive prompt", &mut |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .screen_snapshot_text(100)
                .trim_end()
                .ends_with("Password:")
        })
    });
    ui.simulate_input("prin");
    assert!(!menu(&mut ui));
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "shell resumed", &mut |ui| {
        ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
    });
    assert!(ui.update(|_, cx| shell
        .read(cx)
        .command_history
        .completions
        .borrow()
        .iter()
        .all(|r| r.command != "prin")));
    // Import fixture histfiles once, and preserve the clear tombstone across re-open.
    std::fs::write(root.join(".bash_history"), "printf seed-value\n").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.command_history.seed_home = Some(root.clone());
            s.seed_local_completions("seed-host".into(), cx)
        })
    });
    wait(&mut ui, "seed persisted", &mut |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .command_history
                .completions
                .borrow()
                .iter()
                .any(|r| r.command == "printf seed-value" && r.host_id == "seed-host")
        })
    });
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.change_global_history(cx, true, |rows, freq| {
                rows.clear();
                freq.clear()
            }));
            s.seed_local_completions("another-host".into(), cx)
        })
    });
    let reopened = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    assert!(
        reopened.snapshot().completion_history_cleared
            && reopened.snapshot().completion_history.is_empty()
    );
    drop(ui);
    let _ = std::fs::remove_dir_all(root);
}
#[::core::prelude::v1::test]
fn native_history_records_persists_reruns_and_excludes_passwords() {
    let root =
        std::env::temp_dir().join(format!("netcatty-history-test-{}", uuid::Uuid::new_v4()));
    let (_test, shell, mut ui) = ui_test_support::window(&root);
    let ws_id = "test-history-local";
    let sid = "test-history-pty";
    let session = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: ws_id.into(),
                title: "History test".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: Some("local".into()),
                status: SessionStatus::Connecting,
            });
            let config = s.terminal_config_for_host(None, cx);
            s.workspace_controller.open_workspace_session(
                ws_id,
                sid,
                "History test",
                "local",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    #[cfg(windows)]
                    program: Some(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe").display().to_string()),
                    #[cfg(windows)]
                    args: vec!["-NoProfile".into(), "-NoExit".into(), "-Command".into(),
                        "Remove-Module PSReadLine -ErrorAction SilentlyContinue; function global:prompt { 'history$ ' }".into()],
                    #[cfg(windows)]
                    env: ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "XDG_CONFIG_HOME"]
                        .into_iter().map(|key| (key.into(), root.display().to_string()))
                        .chain(std::iter::once(("PSModuleAnalysisCachePath".into(), root.join("ModuleAnalysisCache").display().to_string())))
                        .collect(),
                    #[cfg(not(windows))]
                    program: Some("/bin/sh".into()),
                    #[cfg(not(windows))]
                    args: vec!["-i".into()],
                    cwd: Some(root.clone()),
                    #[cfg(not(windows))]
                    env: vec![
                        ("PS1".into(), "history$ ".into()),
                        ("ENV".into(), "/dev/null".into()),
                        ("HISTFILE".into(), "/dev/null".into()),
                    ],
                    ..Default::default()
                }),
                None,
                config,
                cx,
            );
            s.set_active_tab_id(ws_id.into());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.workspace_controller.sessions.get_session(sid).unwrap()
        })
    });
    let wait = |ui: &mut VisualTestContext, predicate: &mut dyn FnMut(&mut App) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            ui.cx
                .background_executor
                .advance_clock(std::time::Duration::from_millis(10));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.update(|_, cx| predicate(cx)) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for the history window or PTY: status={:?} idle={}",
                ui.update(|_, cx| session.read(cx).status),
                ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible()),
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    let write = |ui: &mut VisualTestContext, bytes: &[u8]| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.send_input_local_only(bytes::Bytes::copy_from_slice(bytes), cx)
            })
        })
    };
    let screen = |cx: &App| session.read(cx).engine.screen_snapshot_text(100);
    wait(&mut ui, &mut |cx| {
        session.read(cx).status == netcatty_terminal::SessionStatus::Connected
            && session.read(cx).engine.idle_prompt_visible()
    });
    let observed = Arc::new(parking_lot::Mutex::new(Vec::new()));
    ui.update(|_, cx| {
        session.update(cx, |s, _| {
            let original = s
                .on_history_command
                .take()
                .expect("live terminal has command recorder");
            let observed = observed.clone();
            s.on_history_command = Some(Arc::new(move |sid, label, host, cmd| {
                observed.lock().push(cmd.to_owned());
                original(sid, label, host, cmd);
            }));
        })
    });
    ui_test_support::click(&mut ui, "sp-history-global");
    #[cfg(windows)]
    let command = "[IO.File]::AppendAllText(\"$pwd\\proof\",\"ok`n\")";
    #[cfg(not(windows))]
    let command = "printf 'ok\\n' >> proof";
    write(&mut ui, command.as_bytes());
    wait(&mut ui, &mut |cx| screen(cx).contains(command));
    let at_enter = ui.update(|_, cx| screen(cx));
    write(&mut ui, b"\r");
    assert_eq!(
        observed.lock().as_slice(),
        &[command],
        "visible terminal at Enter: {at_enter:?}"
    );
    wait(&mut ui, &mut |cx| {
        shell
            .read(cx)
            .side_panel_state
            .history
            .global_entries
            .iter()
            .any(|r| r.command == command)
            && session.read(cx).engine.idle_prompt_visible()
    });
    assert_eq!(
        VaultRuntime::open_in_dir(root.clone(), true)
            .unwrap()
            .snapshot()
            .shell_history[0]
            .command,
        command
    );
    ui_test_support::click(&mut ui, "sp-history-run-0");
    wait(&mut ui, &mut |cx| {
        std::fs::read_to_string(root.join("proof")).is_ok_and(|t| t == "ok\nok\n")
            && session.read(cx).engine.idle_prompt_visible()
    });
    ui_test_support::click(&mut ui, "sp-history-paste-0");
    wait(&mut ui, &mut |cx| {
        screen(cx)
            .lines()
            .last()
            .is_some_and(|line| line.contains(command))
    });
    assert_eq!(
        std::fs::read_to_string(root.join("proof")).unwrap(),
        "ok\nok\n"
    );
    write(&mut ui, b"\x03");
    wait(&mut ui, &mut |cx| {
        session.read(cx).engine.idle_prompt_visible()
    });
    ui_test_support::click(&mut ui, "sp-history-save-0");
    ui.update(|w, cx| {
        UiInputRegistry::set_value("sp.library.command.name", "Saved test", w, cx);
    });
    ui_test_support::click(&mut ui, "sp-library-save");
    assert!(VaultRuntime::open_in_dir(root.clone(), true)
        .unwrap()
        .payload()
        .snippets
        .iter()
        .any(|s| s.label == "Saved test" && s.command == command));
    #[cfg(windows)]
    let ask = "$null=Read-Host Password -AsSecureString";
    #[cfg(not(windows))]
    let ask = "stty -echo; printf 'Password: '; read -r value; stty echo; printf '\\n'";
    write(&mut ui, ask.as_bytes());
    #[cfg(windows)]
    wait(&mut ui, &mut |cx| screen(cx).contains(ask));
    #[cfg(not(windows))]
    wait(&mut ui, &mut |cx| screen(cx).contains("stty -echo"));
    write(&mut ui, b"\r");
    wait(&mut ui, &mut |cx| {
        screen(cx)
            .lines()
            .last()
            .is_some_and(|s| s.trim() == "Password:")
    });
    write(&mut ui, b"sample-not-a-real-password");
    write(&mut ui, b"\r");
    wait(&mut ui, &mut |cx| {
        session.read(cx).engine.idle_prompt_visible()
    });
    assert!(!VaultRuntime::open_in_dir(root.clone(), true)
        .unwrap()
        .snapshot()
        .shell_history
        .iter()
        .any(|r| r.command.contains("sample-not-a-real-password")));
    ui.update(|w, cx| {
        UiInputRegistry::set_value("sp.history.search.test-history-local", "no-match", w, cx)
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sp-history-run-0").is_none());
    ui.update(|w, cx| {
        UiInputRegistry::set_value("sp.history.search.test-history-local", "", w, cx)
    });
    ui.update(|w, cx| w.render_frame(cx));
    ui_test_support::click(&mut ui, "sp-history-delete-0");
    ui_test_support::click(&mut ui, "sp-history-clear");
    ui_test_support::click(&mut ui, "sp-history-cancel-clear");
    ui_test_support::click(&mut ui, "sp-history-clear");
    ui_test_support::click(&mut ui, "sp-history-confirm-clear");
    assert!(VaultRuntime::open_in_dir(root.clone(), true)
        .unwrap()
        .snapshot()
        .shell_history
        .is_empty());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(ws_id, cx)));
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn history_tabs_keep_live_search_and_expanded_command_separate() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault
        .update_shell_history(false, |rows, _| {
            rows.extend((0..75).map(|i| ShellHistoryEntry {
                id: format!("cmd-{i}"),
                command: format!("echo alpha {i}"),
                host_id: "host".into(),
                host_label: "server".into(),
                session_id: "session".into(),
                timestamp: 1_700_000_000_000 + i,
                extras: Default::default(),
            }));
        })
        .unwrap();
    drop(vault);
    let (mut app, shell, mut ui) = ui_test_support::window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            for id in ["first", "second"] {
                s.tabs.push(WorkTabItem {
                    id: id.into(),
                    title: id.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: Some("local".into()),
                    status: SessionStatus::Connecting,
                });
            }
        });
    });
    let switch = |ui: &mut gpui_kit::VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(id.into());
                s.side_panel_state.open_tool(SidePanelTool::History);
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            let key = shell.read(cx).side_panel_state.history.search_key();
            UiInputRegistry::focus(&key, w, cx);
            UiInputRegistry::value(w.window_handle().window_id(), &key, cx)
        })
    };
    assert_eq!(switch(&mut ui, "first"), "");
    ui_test_support::click(&mut ui, "sp-history-global");
    ui.update(|w, cx| UiInputRegistry::focus("sp.history.search.first", w, cx));
    ui.simulate_input("alpha");
    ui.run_until_parked();
    ui_test_support::click(&mut ui, "sp-history-select-0");
    assert_eq!(switch(&mut ui, "second"), "");
    ui.simulate_input("pwd");
    ui.run_until_parked();
    assert_eq!(switch(&mut ui, "first"), "alpha");
    assert!(ui.debug_bounds("sp-history-detail-0").is_some());
    let position = ui.debug_bounds("sp-history-entry-4").unwrap().center();
    ui.simulate_event(gpui_kit::ScrollEvent {
        position,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-223.))),
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    let scrolled = ui.debug_bounds("sp-history-entry-4").unwrap();
    assert!(scrolled.center().y < position.y);
    assert_eq!(switch(&mut ui, "second"), "pwd");
    assert_eq!(switch(&mut ui, "first"), "alpha");
    assert_eq!(ui.debug_bounds("sp-history-entry-4").unwrap().top(), scrolled.top());
    ui_test_support::click(&mut ui, "sp-history-host");
    assert_eq!(switch(&mut ui, "second"), "pwd");
    assert_eq!(switch(&mut ui, "first"), "");
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn history_host_filter_follows_the_host_not_the_split_session() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::window(root.path());
    let local = || TerminalLaunchSpec::Local(LocalPtyConfig {
        program: Some("/bin/cat".into()),
        ..Default::default()
    });
    let ws = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "split".into(),
                title: "Split".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            let config = s.terminal_config_for_host(None, cx);
            let ws = s.workspace_controller.open_workspace_session(
                "split", "a", "First", "local", local(), None, config, cx,
            );
            let config = s.terminal_config_for_host(None, cx);
            s.workspace_controller.split_focused_pane(
                "split", "b", "Second", "local", local(),
                netcatty_terminal::SplitDirection::Horizontal, None, config, cx,
            ).unwrap();
            for sid in ["a", "b"] {
                let session = s.workspace_controller.sessions.get_session(sid).unwrap();
                session.update(cx, |session, _| {
                    session.host_id = Some("server".into());
                    session.protocol = "ssh".into();
                });
                for host in ["server", "other"] {
                    let command = format!("echo 12 {sid} {host}");
                    s.command_history.remote.entry(sid.into()).or_default().insert(
                        Some(host.into()),
                        RemoteRows {
                            entries: vec![HistoryEntry {
                                id: command.clone(),
                                command,
                                timestamp: None,
                                host_label: String::new(),
                            }],
                            ..Default::default()
                        },
                    );
                }
            }
            s.set_active_tab_id("split".into());
            s.side_panel_state.open_tool(SidePanelTool::History);
            cx.notify();
            ws
        })
    });
    let focus = |ui: &mut gpui_kit::VisualTestContext, sid: &str| {
        ui.update(|w, cx| {
            ws.update(cx, |ws, cx| ws.set_focused(sid.into(), cx));
            w.render_frame(cx);
            let history = &shell.read(cx).side_panel_state.history;
            assert_eq!(history.session.as_deref(), Some(sid));
            let session = shell.read(cx).workspace_controller.sessions.get_session(sid).unwrap();
            let host = session.read(cx).host_id.as_deref().unwrap();
            assert_eq!(history.entries.len(), 1);
            assert_eq!(history.entries[0].command, format!("echo 12 {sid} {host}"));
            UiInputRegistry::value(w.window_handle().window_id(), &history.search_key(), cx)
        })
    };
    assert_eq!(focus(&mut ui, "a"), "");
    ui.update(|w, cx| UiInputRegistry::focus("sp.history.search.split", w, cx));
    ui.simulate_input("echo 12");
    ui.run_until_parked();
    assert_eq!(focus(&mut ui, "b"), "echo 12");
    ui.update(|_, cx| {
        let session = shell.read(cx).workspace_controller.sessions.get_session("a").unwrap();
        session.update(cx, |session, _| session.host_id = Some("other".into()));
    });
    assert_eq!(focus(&mut ui, "a"), "");
    ui.update(|_, cx| {
        let session = shell.read(cx).workspace_controller.sessions.get_session("a").unwrap();
        session.update(cx, |session, _| session.host_id = Some("server".into()));
    });
    assert_eq!(focus(&mut ui, "a"), "");
    app.quit();
}

#[::core::prelude::v1::test]
fn history_delete_only_drops_last_known_host_completion() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.history.scope = HistoryScope::Global;
            assert!(s.change_global_history(cx, false, |rows, freq| {
                for (id, host) in [("first", "a"), ("second", "a"), ("other", "b"), ("unknown", ""), ("second", "a")] {
                    rows.push(ShellHistoryEntry {
                        id: id.into(),
                        command: "echo alpha".into(),
                        host_id: host.into(),
                        host_label: host.into(),
                        session_id: "session".into(),
                        timestamp: 1_700_000_000_000,
                        extras: Default::default(),
                    });
                    netcatty_domain::completion_history::record(freq, "echo alpha", host, "linux", 1_700_000_000_000);
                }
            }));
            for (id, count) in [("stale", 5), ("first", 4), ("unknown", 3), ("second", 1)] {
                s.side_panel_state.history.selected_id = Some("other".into());
                s.handle_history_action(&SidePanelAction::HistoryDelete(id.into()), w, cx);
                let history = &s.side_panel_state.history;
                assert_eq!(history.global_entries.len(), count);
                assert_eq!(history.selected_id.is_some(), id == "stale");
                let freq = s.command_history.completions.borrow();
                assert_eq!(freq.iter().any(|r| r.host_id == "a"), id != "second");
                assert!(freq.iter().any(|r| r.host_id == "b"));
                assert!(freq.iter().any(|r| r.host_id.is_empty()));
            }
        });
    });
}

#[::core::prelude::v1::test]
fn history_channels_bound_open_and_run_without_invalidating_interactive_ssh_on_open_timeout() {
    let options = history_options(false);
    assert_eq!(options.opening_timeout_ms, Some(8_000));
    assert_eq!(options.run_timeout_ms, Some(8_000));
    assert_eq!(options.max_output_bytes, Some(10 * 1024 * 1024));
    assert!(options.guard_single_channel_ssh);
    assert!(!options.invalidate_on_open_timeout);
    assert!(history_options(true).invalidate_on_open_timeout);
}

#[::core::prelude::v1::test]
fn pending_mosh_history_retries_twelve_times_and_stops_after_retarget() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::window(root.path());
    let session = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "fixture".into(),
                title: "Pending".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            let config = s.terminal_config_for_host(None, cx);
            s.workspace_controller.open_workspace_session(
                "fixture", "pending", "Pending", "local",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    #[cfg(windows)]
                    program: Some(std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe").display().to_string()),
                    #[cfg(windows)]
                    args: vec!["-NoProfile".into(), "-NoExit".into()],
                    #[cfg(windows)]
                    env: ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "XDG_CONFIG_HOME"]
                        .into_iter().map(|key| (key.into(), root.path().display().to_string()))
                        .chain(std::iter::once(("PSModuleAnalysisCachePath".into(), root.path().join("ModuleAnalysisCache").display().to_string())))
                        .collect(),
                    #[cfg(not(windows))]
                    program: Some("/bin/cat".into()),
                    ..Default::default()
                }),
                None, config, cx,
            );
            s.workspace_controller.sessions.get_session("pending").unwrap()
        })
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !ui.update(|_, cx| session.read(cx).status == LiveStatus::Connected) {
        assert!(std::time::Instant::now() < deadline);
        ui.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let key = Some("server".to_string());
    ui.update(|_, cx| {
        session.update(cx, |session, _| {
            session.host_id = key.clone();
            session.protocol = "mosh".into();
            session.status = LiveStatus::Connecting;
        });
        shell.update(cx, |s, cx| s.fetch_host_history("pending".into(), cx));
    });
    ui.run_until_parked();
    for _ in 0..12 {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1499));
        ui.run_until_parked();
        ui.update(|_, cx| assert!(shell.read(cx).command_history.remote["pending"][&key].loading));
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1));
        ui.run_until_parked();
    }
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let row = &s.command_history.remote["pending"][&key];
            assert!(!row.loading);
            assert_eq!(row.error.as_deref(), Some("Remote history is not ready yet. Try again shortly."));
            s.fetch_host_history("pending".into(), cx);
            assert!(s.command_history.remote["pending"][&key].loading);
        });
        session.update(cx, |session, _| session.host_id = Some("other".into()));
    });
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1500));
    ui.run_until_parked();
    ui.update(|_, cx| assert!(shell.read(cx).command_history.remote["pending"].is_empty()));
    app.quit();
}

#[::core::prelude::v1::test]
fn split_history_follows_input_focus_and_secondary_click_without_selecting_close() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            s.side_panel_state.switch_active_tab(s.active_tab_id.clone());
            s.side_panel_state.open_tool(SidePanelTool::History);
            s.side_panel_state.apply(SidePanelAction::SplitPaneWithTool {
                direction: crate::chrome::side_panel::SplitDirection::Horizontal,
                tool: SidePanelTool::Notes,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let focused = |ui: &mut gpui_kit::VisualTestContext| {
        ui.read(|cx| shell.read(cx).side_panel_state.focused_tool())
    };
    assert_eq!(focused(&mut ui), Some(SidePanelTool::Notes));
    assert_eq!(ui.debug_bounds("sp-pane-hdr-history").unwrap().size.height, px(28.));
    assert_eq!(ui.debug_bounds("sp-pane-close-notes").unwrap().size.width, px(20.));
    ui.update(|w, cx| {
        let key = shell.read(cx).side_panel_state.history.search_key();
        let input = UiInputRegistry::input(w.window_handle().window_id(), &key, cx).unwrap();
        UiInputRegistry::focus(&key, w, cx);
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
        w.render_frame(cx);
    });
    ui.run_until_parked();
    assert_eq!(focused(&mut ui), Some(SidePanelTool::History));
    ui.simulate_input("history query");
    ui.run_until_parked();
    ui_test_support::menu(&mut ui, "sp-pane-content-notes");
    assert_eq!(focused(&mut ui), Some(SidePanelTool::Notes));
    ui_test_support::click(&mut ui, "sp-pane-hdr-history");
    assert_eq!(focused(&mut ui), Some(SidePanelTool::History));
    ui_test_support::click(&mut ui, "sp-pane-close-notes");
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let panel = &shell.read(cx).side_panel_state;
        assert_eq!(panel.panes.len(), 1);
        assert_eq!(panel.focused_tool(), Some(SidePanelTool::History));
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), &panel.history.search_key(), cx),
            "history query"
        );
    });
    assert!(ui.debug_bounds("sp-pane-hdr-history").is_none());
    app.quit();
}
