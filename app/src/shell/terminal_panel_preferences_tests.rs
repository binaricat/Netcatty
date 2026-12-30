use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, VisualTestContext, px};

#[::core::prelude::v1::test]
fn terminal_panel_preferences_relocate_and_persist_offline() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    macro_rules! jump {
        ($query:literal, $id:literal) => {{
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            });
            ui.run_until_parked();
            click(&mut ui, "settings-search-open");
            ui.simulate_input($query);
            let hit = concat!("settings-search-hit-terminal-", $id);
            let row = concat!("terminal-", $id);
            wait(&mut ui, $query, |ui| ui.debug_bounds(hit).is_some());
            ui.update(|w, cx| w.render_frame(cx));
            click(&mut ui, hit);
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            });
            // Assert on the rendered frame, before advancing the highlight timer.
            let pane = ui.debug_bounds("settings-scroll-pane").unwrap();
            let bounds = ui
                .debug_bounds(row)
                .unwrap_or_else(|| panic!("missing {row}"));
            assert!(
                bounds.size.height > px(0.) && pane.contains(&bounds.center()),
                "{row}: {bounds:?} {pane:?}"
            );
            assert!(ui.debug_bounds(hit).is_none());
        }};
    }
    jump!("CJK font", "font-cjk");
    jump!("Context Chips", "context-chips");
    click(&mut ui, "term-context-chips");
    jump!("Render inline images", "inline-images-enabled");
    assert!(ui.debug_bounds("term-image-cache_mb").is_none());
    // A search result focuses the first enabled control. The focus must
    // survive the 1.6s search highlight disappearing.
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1700));
    ui.run_until_parked();
    ui.update(|w,cx| w.render_frame(cx));
    let keystroke = gpui_kit::Keystroke::parse("space").unwrap();
    ui.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(), is_held: false, prefer_character_input: false,
    });
    ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    ui.run_until_parked();
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("term-image-cache_mb").is_some(), "Space should switch on inline images after a search");
    for (id, key) in [("term-image-cache_mb", "down"), ("term-image-megapixels", "up"), ("term-image-sequence_mb", "down")] {
        crate::shell::ui_test_support::scroll_click(&mut ui, id);
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
    }
    click(&mut ui, "term-image-sequence_mb-up");
    click(&mut ui, "term-image-sequence_mb-down");
    jump!("Render inline images", "inline-images-enabled");
    click(&mut ui, "term-inline-images");
    jump!("Hibernate hidden tabs", "hibernate-hidden-tabs");
    click(&mut ui, "term-hibernate-hidden-tabs");
    jump!("Wake replay chunk size", "hibernate-replay-chunk-bytes");
    ui.simulate_keystrokes("down");
    ui.run_until_parked();
    jump!("OSC-52 clipboard", "osc52-clipboard");
    click(&mut ui, "term-osc52-clipboard");
    click(&mut ui, "term-osc52-clipboard-popover-option-0");
    jump!("Link modifier key", "link-modifier");
    click(&mut ui, "term-link-modifier");
    click(&mut ui, "term-link-modifier-popover-option-0");
    let saved = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let terminal = &saved.settings().terminal_settings;
    assert_eq!(terminal.extras["inlineImageStorageLimitMb"], 127);
    assert_eq!(terminal.extras["inlineImageMaxMegapixels"], 17);
    assert_eq!(terminal.extras["inlineImageSequenceLimitMb"], 23);
    assert_eq!(terminal.extras["inlineImagesEnabled"], false);
    assert_eq!(terminal.link_modifier, "none");
    assert_eq!(terminal.osc52_clipboard, "off");
    assert_eq!(terminal.extras["hibernateReplayChunkBytes"], 15360);
    jump!("Open terminal links in", "link-browser");
    click(&mut ui, "term-link-browser");
    click(&mut ui, "term-link-browser-popover-option-1");
    jump!("Show host information bar", "host-info-bar-show");
    click(&mut ui, "term-show-host-info-bar");
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("term-host-info-bar-title-mode").is_none());
    click(&mut ui, "term-show-host-info-bar");
    jump!("Show Server Stats", "server-stats-show");
    click(&mut ui, "term-server-stats-interval-up");
    click(&mut ui, "term-server-stats");
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("term-server-stats-interval").is_none());
    click(&mut ui, "term-server-stats");
    jump!(
        "Process list refresh",
        "system-manager-process-refresh-interval"
    );
    click(&mut ui, "term-system-process-up");
    jump!(
        "tmux session refresh",
        "system-manager-tmux-refresh-interval"
    );
    click(&mut ui, "term-system-tmux-down");
    jump!(
        "Container list refresh",
        "system-manager-docker-list-refresh-interval"
    );
    click(&mut ui, "term-system-docker-list-up");
    jump!(
        "Docker stats refresh",
        "system-manager-docker-stats-refresh-interval"
    );
    click(&mut ui, "term-system-docker-stats-down");
    jump!("Enable autocomplete", "autocomplete-enabled");
    jump!("Ghost text", "autocomplete-ghost-text");
    jump!("Popup menu", "autocomplete-popup-menu");
    jump!("History suggestion scope", "autocomplete-history-scope");
    jump!("Show code snippets", "autocomplete-show-snippets");
    let runtime =
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let ts = &runtime.settings().terminal_settings;
    assert_eq!(ts.extras["contextChipsEnabled"], false);
    assert_eq!(ts.extras["linkBrowser"], "system");
    assert!(ts.show_host_info_bar && ts.show_server_stats);
    assert_eq!(ts.server_stats_refresh_interval, 6);
    assert_eq!(ts.extras["systemManagerProcessRefreshInterval"], 4);
    assert_eq!(ts.extras["systemManagerTmuxRefreshInterval"], 2);
    assert_eq!(ts.extras["systemManagerDockerListRefreshInterval"], 6);
    assert_eq!(ts.extras["systemManagerDockerStatsRefreshInterval"], 2);

    let cfg = build_terminal_config(Some(runtime.settings()), None, None);
    assert!(!cfg.link_browser_internal && !cfg.context_chips_enabled);
    ui.update(|_, cx| {
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "test",
                "test",
                "test",
                "ssh",
                netcatty_terminal::RecordingByteSink::new(),
                None,
                None,
                cfg,
                cx,
            )
        });
        session.update(cx, |s, _| {
            NetcattyShell::apply_terminal_device_profile(s, None);
            assert!(!s.compose.context_chips_enabled);
            s.config.context_chips_enabled = true;
            NetcattyShell::apply_terminal_device_profile(s, None);
            assert!(s.compose.context_chips_enabled);
        });
    });
}

#[::core::prelude::v1::test]
fn terminal_scrollback_persists_zero_and_commits_exact_limits_to_existing_sessions() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    use crate::shell::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let saved = || {
        SettingsRuntime::open_in_dir(root.path().into())
            .unwrap()
            .settings()
            .terminal_settings
            .scrollback
    };
    for (initial, draft, limit) in [
        (3000, "0", 50_000usize),
        (0, "17", 17),
        (17, "100000", 100_000),
    ] {
        let (app, shell, mut main) = offline_window(root.path());
        let (handle, session) = main.update(|w, cx| {
            let rt = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
            assert_eq!(rt.settings().terminal_settings.scrollback, initial);
            let config = build_terminal_config(Some(rt.settings()), None, None);
            assert_eq!(
                config.scrollback,
                if initial == 0 {
                    50_000
                } else {
                    initial as usize
                }
            );
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    "fixture",
                    "fixture",
                    "fixture",
                    "ssh",
                    netcatty_terminal::RecordingByteSink::new(),
                    None,
                    None,
                    config,
                    cx,
                )
            });
            session
                .read(cx)
                .engine
                .feed_bytes(&b"history\r\n".repeat(200));
            shell.update(cx, |s, cx| s.open_settings(w, cx));
            (shell.read(cx).settings_window(cx).unwrap(), session)
        });
        let mut ui = VisualTestContext::from_window(handle, &app);
        scroll_click(&mut ui, "settings-tab-terminal");
        scroll_click(&mut ui, "term-scrollback");
        let card = ui.debug_bounds("terminal-scrollback-rows").unwrap();
        let input = ui.debug_bounds("term-scrollback").unwrap();
        assert_eq!(input.size.width, card.size.width - px(34.));
        assert_eq!(input.size.height, px(40.));
        assert_eq!(input.bottom(), card.bottom() - px(17.));
        let startup = ui.debug_bounds("terminal-startup-command-delay").unwrap();
        assert_eq!(startup.top() - card.bottom(), px(56.));
        let rows = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
                let view = root
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap();
                view.read(cx).state.terminal_scrollback
            })
        };
        assert_eq!(rows(&mut ui), initial);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(draft);
        ui.run_until_parked();
        let typed = draft.parse::<u32>().unwrap();
        assert_eq!(rows(&mut ui), typed);
        if typed == 17 {
            ui.simulate_keystrokes("down");
            ui.run_until_parked();
            assert_eq!(rows(&mut ui), 16);
            ui.simulate_keystrokes("up");
            ui.run_until_parked();
            assert_eq!(rows(&mut ui), 17);
        }
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        assert_eq!(saved(), draft.parse::<u32>().unwrap());
        ui.update(|_, cx| {
            let s = session.read(cx);
            assert_eq!(s.config.scrollback, limit);
            s.engine.feed_bytes(&b"rows\r\n".repeat(220));
            assert_eq!(
                s.engine.snapshot(false).history_size,
                if limit == 17 {
                    17
                } else if initial == 17 {
                    237
                } else {
                    397
                }
            );
        });
    }
}

#[::core::prelude::v1::test]
fn terminal_panel_preferences_disable_default_pane_until_auto_open() {
    use crate::shell::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut ui, "settings-tab-terminal");
    for (toggle, menu, option) in [
        ("term-side-panel-auto", "term-side-panel-tab", "term-side-panel-tab-popover-option-1"),
        ("term-local-side-panel-auto", "term-local-side-panel-tab", "term-local-side-panel-tab-popover-option-1"),
    ] {
        scroll_click(&mut ui, menu);
        assert!(ui.debug_bounds(option).is_none(), "{menu}");
        scroll_click(&mut ui, toggle);
        scroll_click(&mut ui, menu);
        click(&mut ui, option);
        scroll_click(&mut ui, toggle);
        scroll_click(&mut ui, menu);
        assert!(ui.debug_bounds(option).is_none(), "{menu}");
    }
    let saved = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let settings = saved.settings();
    assert!(!settings.terminal_side_panel_auto_open && !settings.local_shell_side_panel_auto_open);
    assert_eq!(settings.terminal_side_panel_auto_open_tab.as_deref(), Some("browser"));
    assert_eq!(settings.local_shell_side_panel_auto_open_tab.as_deref(), Some("browser"));
}

#[::core::prelude::v1::test]
fn custom_shell_quoted_arguments_survive_cancel_reopen_and_reset() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    use crate::shell::ui_test_support::scroll_click;
    use netcatty_transport::local_pty::cached_local_shells;
    let root = tempfile::tempdir().unwrap();
    let load = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut ui, "settings-tab-terminal");
    wait(&mut ui, "shell list ready", |_| {
        cached_local_shells().is_some()
    });
    let option: &'static str = Box::leak(
        format!(
            "term-local-shell-popover-option-{}",
            cached_local_shells().unwrap().len() + 1
        )
        .into_boxed_str(),
    );
    scroll_click(&mut ui, "term-local-shell");
    wait(&mut ui, "custom shell option", |ui| {
        ui.debug_bounds(option).is_some()
    });
    click(&mut ui, option);
    wait(&mut ui, "shell editor", |ui| {
        ui.debug_bounds("custom-shell-path").is_some()
    });
    let replace = |ui: &mut VisualTestContext, id: &'static str, value: &str| {
        click(ui, id);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(value);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    // Use an executable with deterministic argv output. No shell expansion
    // or startup scripts are necessary to verify the actual launch contract.
    let program = if cfg!(windows) {
        r"C:\Fixtures\fake-shell.exe"
    } else {
        "/usr/bin/printf"
    };
    replace(&mut ui, "custom-shell-path", program);
    replace(
        &mut ui,
        "custom-shell-args",
        r#""<%s>" "two words" "three words""#,
    );
    click(&mut ui, "custom-shell-save");
    wait(&mut ui, "saved custom shell", |ui| {
        ui.debug_bounds("custom-shell-edit").is_some()
    });
    let saved = || {
        let runtime = load();
        let settings = &runtime.settings().terminal_settings;
        assert_eq!(settings.local_shell, program);
        assert_eq!(
            settings.local_shell_args,
            ["<%s>", "two words", "three words"]
        );
    };
    saved();
    scroll_click(&mut ui, "custom-shell-edit");
    replace(&mut ui, "custom-shell-path", "discarded");
    replace(&mut ui, "custom-shell-args", "ignored");
    click(&mut ui, "custom-shell-cancel");
    wait(&mut ui, "cancelled draft", |ui| {
        ui.debug_bounds("custom-shell-path").is_none()
    });
    saved();
    scroll_click(&mut ui, "custom-shell-edit");
    click(&mut ui, "custom-shell-path-0");
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "escape discards common path", |ui| {
        ui.debug_bounds("custom-shell-path").is_none()
    });
    saved();
    scroll_click(&mut ui, "custom-shell-edit");
    // Saving without editing must restore the persisted argv, not the
    // cancelled draft or whitespace-split fragments of the summary.
    click(&mut ui, "custom-shell-save");
    wait(&mut ui, "saved reopened shell", |ui| {
        ui.debug_bounds("custom-shell-path").is_none()
    });
    saved();
    #[cfg(unix)]
    {
        use netcatty_transport::local_pty::LocalPtyTransport;
        use netcatty_transport::{LocalPtyConfig, TerminalTransport, TransportEvent};
        let mut config = LocalPtyConfig::default();
        crate::runtime::local_shell::configure(&mut config, None, Some(&load()));
        assert_eq!(config.program.as_deref(), Some(program));
        assert_eq!(config.args, ["<%s>", "two words", "three words"]);
        config.cwd = Some(root.path().into());
        config
            .env
            .push(("HOME".into(), root.path().display().to_string()));
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let pty = LocalPtyTransport::spawn_local_session(config).unwrap();
            let events = pty.events();
            let mut bytes = Vec::new();
            tokio::time::timeout(std::time::Duration::from_secs(8), async {
                loop {
                    match events.recv().await.unwrap() {
                        TransportEvent::Output(chunk) => bytes.extend_from_slice(&chunk),
                        TransportEvent::Exited(status) => {
                            assert_eq!(status.code(), Some(0));
                            break;
                        }
                        _ => {}
                    }
                }
            })
            .await
            .expect("printf exited");
            assert_eq!(bytes, b"<two words><three words>");
        });
    }
    scroll_click(&mut ui, "term-local-shell");
    click(&mut ui, "term-local-shell-popover-option-0");
    wait(&mut ui, "system shell restored", |ui| {
        ui.debug_bounds("custom-shell-edit").is_none()
    });
    let runtime = load();
    let settings = &runtime.settings().terminal_settings;
    assert!(settings.local_shell.is_empty() && settings.local_shell_args.is_empty());
}
