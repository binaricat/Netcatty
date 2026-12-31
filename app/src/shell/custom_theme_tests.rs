use super::ui_test_support::{click, scroll_click, window};
use super::*;
use crate::chrome::settings::SettingsWindowView;
use gpui_kit::test::TestWindowExt;
fn type_field(ui: &mut VisualTestContext, id: &'static str, text: &str) {
    click(ui, id);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input(text);
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}
fn wait(ui: &mut VisualTestContext, predicate: impl Fn(&App) -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        ui.run_until_parked();
        if ui.update(|w, cx| {
            w.render_frame(cx);
            predicate(cx)
        }) {
            return;
        }
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
#[::core::prelude::v1::test]
fn desktop_appearance_updates_the_live_terminal_from_main_and_settings_windows() {
    use crate::theme::{ResolvedThemeMode, ThemeModePreference};
    let profile = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(profile.path().into()).unwrap().update_settings(|s| {
        s.theme = "system".into();
        s.follow_app_terminal_theme = true;
        s.accent_mode = "custom".into();
        s.custom_accent = Some("120 100% 50%".into());
    }).unwrap();
    #[cfg(windows)]
    let (program, args) = (std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()), vec!["/D", "/Q"]);
    #[cfg(not(windows))]
    let (program, args) = (String::from("/bin/sh"), vec!["-i"]);
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"desktop-palette","label":"Desktop theme","protocol":"local","hostname":"localhost",
        "theme":"dracula","themeOverride":true,"localShell":program,"localShellArgs":args,
        "localStartDir":profile.path()
    })).unwrap()).unwrap();
    let (app, shell, mut main) = window(profile.path());
    let (workspace, store, settings_handle) = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.activate_vault_host("desktop-palette".into(), w, cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        s.open_settings(w, cx);
        (workspace, s.appearance.clone(), s.settings_window(cx).unwrap())
    }));
    let main_handle = main.update(|w, _| w.window_handle());
    let current = |ui: &mut VisualTestContext| ui.update(|w, cx| {
        w.render_frame(cx);
        workspace.read(cx).resolve_focused_visual(cx).theme
    });
    wait(&mut main, |cx| workspace.read(cx).panes.values().all(|v| {
        v.read(cx).session.read(cx).status == netcatty_terminal::SessionStatus::Connected
    }));
    let check = |main: &mut VisualTestContext, id: &str| {
        let theme = current(main);
        let base = netcatty_terminal::themes::theme_by_id(id).unwrap();
        assert_eq!(theme.id, base.id);
        assert_eq!(theme.background, base.background);
        assert_eq!(theme.cursor.to_ascii_lowercase(), "#00ff00");
        let bg = base.palette().background;
        main.update(|w, cx| {
            w.render_frame(cx);
            let scale = w.scale_factor();
            assert!(w.painted_quads().iter().any(|q| q.bounds.size.width.0 / scale > 400.
                && q.bounds.size.height.0 / scale > 200. && q.background.as_solid() == Some(bg)));
        });
    };
    // GPUI's test desktop reports Light. Simulate its native appearance notification after a
    // Dark observation, first to the main window and then to the separate settings window.
    for window in [main_handle, settings_handle] {
        main.update(|_,cx| store.update(cx,|s,cx| s.sync_system_mode(ResolvedThemeMode::Dark,cx)));
        check(&mut main, "ui-midnight");
        app.simulate_window_decorations_change(window, gpui_kit::Decorations::Server);
        main.run_until_parked();
        check(&mut main, "ui-snow");
    }
    main.update(|_,cx| store.update(cx,|s,cx| {
        s.set_theme_mode(ThemeModePreference::Dark, cx);
        s.sync_system_mode(ResolvedThemeMode::Dark, cx);
    }));
    app.simulate_window_decorations_change(main_handle, gpui_kit::Decorations::Server);
    main.run_until_parked();
    check(&mut main, "ui-midnight");
    main.update(|_,cx| store.update(cx,|s,cx| {
        s.set_theme_mode(ThemeModePreference::System, cx);
        s.set_follow_app_terminal_theme(false, cx);
    }));
    check(&mut main, "dracula");
}

#[::core::prelude::v1::test]
fn active_terminal_colors_the_side_panel_frame_and_readable_notes_controls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    SettingsRuntime::open_in_dir(path.into()).unwrap().update_settings(|s| {
        s.follow_app_terminal_theme = false;
        s.theme = "dark".into();
    }).unwrap();
    let mut vault = VaultRuntime::open_in_dir(path.into(), true).unwrap();
    for theme in ["dracula", "solarized-light"] {
        vault.upsert_host(serde_json::from_value(serde_json::json!({
            "id": theme, "label": theme, "hostname": "localhost", "protocol": "local",
            "theme": theme, "themeOverride": true, "localShell": "/bin/sh",
            "localShellArgs": ["-i"], "localStartDir": path
        })).unwrap()).unwrap();
    }
    let (_app, shell, mut ui) = window(path);
    let open = |ui: &mut VisualTestContext, host: &str| {
        let tab = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.activate_vault_host(host.into(), w, cx);
            s.handle_side_panel_action(SidePanelAction::OpenTool(SidePanelTool::Notes), w, cx);
            s.active_tab_id.clone()
        }));
        // Each terminal owns its search state. Only an active search paints the button fill.
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("notes-tree-search-row").is_none());
        click(ui, "notes-tree-search-toggle");
        tab
    };
    let assert_palette = |ui: &mut VisualTestContext, expected: &netcatty_terminal::themes::TerminalTheme| {
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("notes-tree-search-row").is_some());
        let toolbar = ui.debug_bounds("terminal-side-panel-toolbar").unwrap();
        let button = ui.debug_bounds("notes-tree-search-toggle").unwrap();
        let toolbar_palette = expected.surface_colors();
        let control_palette = crate::theme::terminal_appearance::TerminalSidePanelHslaTokens::from_domain_theme(
            &crate::theme::renderer_to_domain_theme(expected));
        ui.update(|w, _| {
            let scale = w.scale_factor();
            let paints = w.painted_quads();
            // GPUI paints a solid fill and the stroke as separate primitives.
            let at = |bounds: Bounds<Pixels>, color: Hsla, stroke: bool| {
                paints.iter().any(|q| {
                    (q.bounds.origin.x.0 / scale - f32::from(bounds.left())).abs() < 1. &&
                    (q.bounds.origin.y.0 / scale - f32::from(bounds.top())).abs() < 1. &&
                    (q.bounds.size.width.0 / scale - f32::from(bounds.size.width)).abs() < 1. &&
                    (q.bounds.size.height.0 / scale - f32::from(bounds.size.height)).abs() < 1. &&
                    if stroke { q.border_color == color }
                    else { q.background.as_solid() == Some(color) }
                })
            };
            assert!(at(toolbar,toolbar_palette.panel_bg,false), "toolbar background for {}", expected.id);
            assert!(at(toolbar,toolbar_palette.panel_border,true), "toolbar outline for {}", expected.id);
            assert!(at(button,control_palette.secondary,false), "readable note button for {}", expected.id);
        });
    };
    let dark=netcatty_terminal::themes::theme_by_id("dracula").unwrap();
    let light=netcatty_terminal::themes::theme_by_id("solarized-light").unwrap();
    let first = open(&mut ui, "dracula");
    assert_palette(&mut ui, &dark);
    open(&mut ui, "solarized-light"); assert_palette(&mut ui, &light);
    let tab: &'static str = Box::leak(format!("work-tab-{first}").into_boxed_str());
    click(&mut ui,tab); assert_palette(&mut ui, &dark);
    let followed = ui.update(|_,cx| {
        shell.update(cx,|s,cx|s.apply_terminal_appearance_action(&SidePanelAction::ThemeToggleFollowApp,cx));
        netcatty_terminal::themes::GlobalTerminalAppearance::current(cx).global.theme
    });
    assert_palette(&mut ui, &followed);
}

#[::core::prelude::v1::test]
fn custom_accent_never_overwrites_the_palette_created_or_edited_in_settings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let base = netcatty_terminal::themes::theme_by_id("dracula").unwrap();
    let persisted = || SettingsRuntime::open_in_dir(path.into()).unwrap().settings().clone();
    SettingsRuntime::open_in_dir(path.into()).unwrap().update_settings(|s| {
        s.theme = "dark".into();
        s.follow_app_terminal_theme = false;
        s.terminal_theme = "dracula".into();
        s.terminal_theme_dark = Some("dracula".into());
        s.accent_mode = "custom".into();
        s.custom_accent = Some("120 100% 50%".into());
        s.terminal_settings.local_start_dir = path.to_string_lossy().into_owned();
        #[cfg(unix)]
        { s.terminal_settings.local_shell = "/bin/sh".into(); }
    }).unwrap();
    let (app, shell, mut main) = window(path);
    let (workspace, handle) = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.start_local_tab(None, cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        s.open_settings(w, cx);
        (workspace, s.settings_window(cx).unwrap())
    }));
    let live = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            workspace.read(cx).resolve_focused_visual(cx).theme
        })
    };
    let accent = live(&mut main);
    assert_ne!(accent.cursor, base.cursor);
    assert_ne!(accent.selection, base.selection);
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "terminal-new-custom");
    type_field(&mut settings, "custom-theme-name", "Original palette");
    click(&mut settings, "custom-theme-modal-save");
    let saved = persisted();
    let colors = &saved.custom_terminal_themes[0]["colors"];
    assert_eq!(colors["cursor"], base.cursor);
    assert_eq!(colors["selection"], base.selection);
    assert_eq!(live(&mut main).cursor, accent.cursor);
    scroll_click(&mut settings, "settings-tab-appearance");
    scroll_click(&mut settings, "appearance-custom-accent-toggle");
    let unaccented = live(&mut main);
    assert_eq!(unaccented.cursor, base.cursor);
    assert_eq!(unaccented.selection, base.selection);
    scroll_click(&mut settings, "appearance-custom-accent-toggle");
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "terminal-edit-custom");
    type_field(&mut settings, "custom-hex-Cursor", "#123456");
    type_field(&mut settings, "custom-hex-Selection", "#456789");
    click(&mut settings, "custom-theme-modal-save");
    assert!(settings.debug_bounds("custom-theme-modal-save").is_none());
    assert_eq!(live(&mut main).cursor, accent.cursor);
    let edited = persisted();
    assert_eq!(edited.custom_terminal_themes[0]["colors"]["cursor"], "#123456");
    assert_eq!(edited.custom_terminal_themes[0]["colors"]["selection"], "#456789");
    scroll_click(&mut settings, "settings-tab-appearance");
    scroll_click(&mut settings, "appearance-custom-accent-toggle");
    let restored = live(&mut main);
    assert_eq!(restored.id, saved.terminal_theme);
    assert_eq!(restored.cursor, "#123456");
    assert_eq!(restored.selection, "#456789");
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-follow-app-theme");
    assert_ne!(live(&mut main).id, restored.id);
    scroll_click(&mut settings, "term-follow-app-theme");
    assert_eq!(live(&mut main), restored);
}

#[::core::prelude::v1::test]
fn custom_theme_editor_applies_live_hex_previews_and_persists_import_and_delete() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    SettingsRuntime::open_in_dir(path.clone())
        .unwrap()
        .update_settings(|s| {
            s.theme = "dark".into();
            s.follow_app_terminal_theme = false
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"theme-test","label":"Theme shell","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":path})).unwrap()).unwrap();
    let (app, shell, mut main) = window(&path);
    let (workspace, store, h, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("theme-test".into(), w, cx)
        });
        let workspace = shell
            .read(cx)
            .workspace_controller
            .get_workspace(&shell.read(cx).active_tab_id)
            .unwrap();
        let store = shell.read(cx).appearance.clone();
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let h = shell.read(cx).settings_window(cx).unwrap();
        let view = h
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (workspace, store, h, view)
    });
    let mut ui = VisualTestContext::from_window(h, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-terminal");
    scroll_click(&mut ui, "terminal-new-custom");
    type_field(&mut ui, "custom-theme-name", "Fixture palette");
    let palette_swatch = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            use gpui_kit::component::ActiveTheme as _;
            let red = cx.theme().red;
            w.painted_quads()
                .into_iter()
                .find(|q| {
                    let width = q.bounds.size.width.0 / w.scale_factor();
                    q.background.as_solid() == Some(red) && (12.0..=24.).contains(&width)
                })
                .map(|q| {
                    point(
                        px(q.bounds.center().x.0 / w.scale_factor()),
                        px(q.bounds.center().y.0 / w.scale_factor()),
                    )
                })
        })
    };
    click(&mut ui, "custom-swatch-Background");
    assert!(
        palette_swatch(&mut ui).is_some(),
        "palette should open above the editor, trigger {:?}, red rectangles {:?}",
        ui.debug_bounds("custom-swatch-Background"),
        ui.update(|w, cx| {
            use gpui_kit::component::ActiveTheme as _;
            w.painted_quads()
                .into_iter()
                .filter(|q| q.background.as_solid() == Some(cx.theme().red))
                .map(|q| q.bounds)
                .collect::<Vec<_>>()
        })
    );
    click(&mut ui, "custom-swatch-Background");
    assert!(
        palette_swatch(&mut ui).is_none(),
        "second click must close palette"
    );
    click(&mut ui, "custom-swatch-Background");
    let position = palette_swatch(&mut ui).unwrap();
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| {
        w.render_frame(cx);
        let value = &view
            .read(cx)
            .state
            .custom_theme_editor
            .as_ref()
            .unwrap()
            .editing_theme
            .colors
            .background;
        use gpui_kit::component::ActiveTheme as _;
        let red = cx.theme().red.to_rgb();
        assert_eq!(
            value,
            &format!(
                "#{:02x}{:02x}{:02x}",
                (red.r * 255.).round() as u8,
                (red.g * 255.).round() as u8,
                (red.b * 255.).round() as u8
            )
        );
    });
    let swatch = ui.debug_bounds("custom-swatch-Background").unwrap();
    let hex = ui.debug_bounds("custom-hex-Background").unwrap();
    assert_eq!(swatch.size, size(px(24.), px(24.)));
    assert_eq!(hex.size, size(px(68.), px(21.)));
    assert_eq!(ui.debug_bounds("custom-theme-name").unwrap().size.height, px(30.));
    type_field(&mut ui, "custom-hex-Background", "#aBc");
    ui.update(|_, cx| {
        assert_eq!(view.read(cx).state.custom_theme_editor.as_ref().unwrap().editing_theme.colors.background, "#aaBBcc");
    });
    type_field(&mut ui, "custom-hex-Background", "#123");
    ui.update(|w, cx| {
        let draft = &view
            .read(cx)
            .state
            .custom_theme_editor
            .as_ref()
            .unwrap()
            .editing_theme;
        assert_eq!(draft.name, "Fixture palette");
        assert_eq!(draft.colors.background, "#112233");
        let expected: Hsla = rgb(0x112233).into();
        assert!(w
            .painted_quads()
            .iter()
            .any(|q| q.background.as_solid() == Some(expected) && q.bounds.size.width.0 > 200.));
        assert!(store.read(cx).custom_themes().is_empty());
    });
    click(&mut ui, "custom-theme-modal-save");
    let saved = ui.update(|_, cx| store.read(cx).terminal_theme_id.clone());
    let live = main.update(|_, cx| {
        workspace
            .read(cx)
            .resolve_focused_visual(cx)
            .theme
            .background
            .clone()
    });
    assert_eq!(live, "#112233");
    let disk = || {
        SettingsRuntime::open_in_dir(path.clone())
            .unwrap()
            .settings()
            .custom_terminal_themes
            .clone()
    };
    assert_eq!(disk()[0]["name"], "Fixture palette");
    assert_eq!(disk()[0]["colors"]["background"], "#112233");
    scroll_click(&mut ui, "terminal-edit-custom");
    type_field(&mut ui, "custom-hex-Background", "#f");
    type_field(&mut ui, "custom-theme-name", "Discard");
    click(&mut ui, "custom-theme-modal-cancel");
    scroll_click(&mut ui, "terminal-edit-custom");
    ui.update(|_, cx| {
        assert_eq!(
            view.read(cx)
                .state
                .custom_theme_editor
                .as_ref()
                .unwrap()
                .editing_theme
                .name,
            "Fixture palette"
        )
    });
    type_field(&mut ui, "custom-hex-Background", "#334455");
    click(&mut ui, "custom-theme-modal-save");
    assert_eq!(disk()[0]["colors"]["background"], "#334455");
    let xml = path.join("Fixture imported.itermcolors");
    std::fs::write(&xml,r#"<?xml version="1.0"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>
    <key>Background Color</key><dict><key>Red Component</key><integer>18</integer><key>Green Component</key><integer>52</integer><key>Blue Component</key><integer>86</integer></dict>
    <key>Foreground Color</key><dict><key>Red Component</key><real>1</real><key>Green Component</key><real>1</real><key>Blue Component</key><real>1</real></dict></dict></plist>"#).unwrap();
    let palette = std::fs::read_to_string(&xml).unwrap();
    let le: Vec<_> = std::iter::once(0xfeff).chain(palette.encode_utf16())
        .flat_map(u16::to_le_bytes).collect();
    std::fs::write(&xml, le).unwrap();
    scroll_click(&mut ui, "terminal-import-colors");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files);
        Some(vec![xml.clone()])
    });
    wait(&mut ui, |cx| store.read(cx).custom_themes().len() == 2);
    let imported = ui.update(|_, cx| store.read(cx).terminal_theme_id.clone());
    assert_ne!(saved, imported);
    assert_eq!(disk()[1]["name"], "Fixture imported");
    assert_eq!(disk()[1]["colors"]["background"], "#123456");
    let invalid = path.join("broken.xml");
    std::fs::write(
        &invalid,
        palette.replace("</plist>", "</oops>"),
    )
    .unwrap();
    scroll_click(&mut ui, "terminal-import-colors");
    app.simulate_path_prompt_response(|_| Some(vec![invalid]));
    wait(&mut ui, |_| app.has_pending_prompt());
    app.simulate_prompt_answer("OK");
    assert_eq!(disk().len(), 2);
    scroll_click(&mut ui, "terminal-delete-custom");
    assert_eq!(disk().len(), 1);
    ui.update(|_, cx| assert!(!store.read(cx).terminal_theme_id.starts_with("custom-")));
    main.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            cx.notify();
        });
        window.render_frame(cx)
    });
    let count = disk().len();
    click(&mut main, "sp-theme-tab-Custom");
    click(&mut main, "sp-custom-new-theme");
    type_field(&mut main, "custom-theme-name", "Sidebar palette");
    click(&mut main, "custom-theme-modal-save");
    assert_eq!(disk().len(), count + 1);
    assert!(disk().iter().any(|t| t["name"] == "Sidebar palette"));
    click(&mut main, "sp-custom-import-toggle");
    app.simulate_path_prompt_response(|_| Some(vec![path.join("broken.xml")]));
    wait(&mut main, |_| app.has_pending_prompt());
    assert_eq!(disk().len(), count + 1);
    app.simulate_prompt_answer("OK");
    let import_path = path.join("Night.colors.backup");
    let be: Vec<_> = std::iter::once(0xfeff).chain(palette.encode_utf16())
        .flat_map(u16::to_be_bytes).collect();
    std::fs::write(&import_path, be).unwrap();
    click(&mut main, "sp-custom-import-toggle");
    app.simulate_path_prompt_response(|_| Some(vec![import_path]));
    wait(&mut main, |cx| {
        store
            .read(cx)
            .custom_themes()
            .iter()
            .any(|t| t.name == "Night.colors.backup")
    });
    assert!(main.debug_bounds("sp-custom-import-toggle").is_none());
    assert!(main.debug_bounds("sp-theme-builtin-0").is_some());
}

#[::core::prelude::v1::test]
fn log_custom_theme_preview_cancel_save_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().to_owned();
    SettingsRuntime::open_in_dir(path.clone())
        .unwrap()
        .update_settings(|s| s.terminal_font_family = "monaco".to_owned())
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    for (id, protocol) in [("fixture", "ssh"), ("desktop", "vnc")] {
        let log=serde_json::from_value(serde_json::json!({"id":id,"hostId":"fixture","hostLabel":"Replay fixture","hostname":"fixture","username":"tester","protocol":protocol,"startTime":1740000000000_i64,"localUsername":"user","localHostname":"local","saved":true,"terminalData":"echo hello\r\n\x1b[48;2;19;109;127mhello\x1b[0m\r\n","themeId":"missing-theme"})).unwrap();
        vault.record_connection_log(log).unwrap();
    }
    let metadata = || {
        let db = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
        let log = db
            .snapshot()
            .connection_logs
            .iter()
            .find(|log| log.id == "fixture")
            .unwrap();
        (log.theme_id.clone(), log.font_size)
    };
    let (_app, shell, mut ui) = window(&path);
    let open_logs = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        ui.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::SelectNavSection(VaultNavSection::Logs),
                    window,
                    cx,
                )
            });
            window.render_frame(cx);
        });
    };
    open_logs(&mut ui, &shell);
    click(&mut ui, "log-row-fixture");
    assert_eq!(metadata(), (None, None));
    ui.update(|w, cx| {
        w.render_frame(cx);
        let ansi: Hsla = rgb(0x136d7f).into();
        assert!(
            w.painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(ansi)),
            "the captured ANSI cell background should be drawn by the terminal"
        );
    });
    click(&mut ui, "log-open-appearance");
    assert_eq!(metadata(), (None, None));
    ui.update(|_, cx| {
        assert_eq!(
            shell
                .read(cx)
                .log_replays
                .get("log-fixture")
                .unwrap()
                .appearance
                .as_ref()
                .unwrap()
                .selected_font_id,
            "menlo"
        )
    });
    let size = ui.update(|_, cx| shell.read(cx).appearance.read(cx).terminal_font_size);
    let theme = netcatty_terminal::themes::user_visible_themes()[1].clone();
    for save in [false, true] {
        if save {
            click(&mut ui, "log-open-appearance");
        }
        click(&mut ui, "tcm-theme-row-1");
        click(&mut ui, "tcm-tab-Font");
        click(&mut ui, "tcm-font-row-0");
        let first = ui.update(|_, cx| {
            shell
                .read(cx)
                .log_replays
                .get("log-fixture")
                .unwrap()
                .appearance
                .as_ref()
                .unwrap()
                .selected_font_id
                .clone()
        });
        ui.update(|window, cx| window.focus_next(cx));
        ui.simulate_keystrokes("space");
        ui.update(|window, cx| window.render_frame(cx));
        let second = ui.update(|_, cx| {
            shell
                .read(cx)
                .log_replays
                .get("log-fixture")
                .unwrap()
                .appearance
                .as_ref()
                .unwrap()
                .selected_font_id
                .clone()
        });
        assert_ne!(
            first, second,
            "Space on the next focused font must update the preview"
        );
        let plus = ui.debug_bounds("tcm-font-inc").unwrap();
        assert_eq!(plus.size, gpui_kit::size(px(32.), px(32.)));
        assert_eq!(ui.debug_bounds("tcm-font-dec").unwrap().size, plus.size);
        let command = ui.debug_bounds("log-theme-preview-command").unwrap();
        assert_eq!(
            ui.debug_bounds("log-theme-preview-swatch").unwrap().size,
            gpui_kit::size(px(16.), px(12.))
        );
        click(&mut ui, "tcm-font-inc");
        let enlarged = ui.debug_bounds("log-theme-preview-command").unwrap();
        assert!(
            enlarged.size.height > command.size.height,
            "preview font did not change line height: {command:?}, {enlarged:?}"
        );
        assert_eq!(metadata(), (Some(theme.id.clone()), Some(size + 1.)));
        click(
            &mut ui,
            if save {
                "tcm-save-btn"
            } else {
                "tcm-cancel-btn"
            },
        );
        if !save {
            assert_eq!(metadata(), (None, None));
        }
    }
    let disk = || {
        SettingsRuntime::open_in_dir(path.clone())
            .unwrap()
            .settings()
            .custom_terminal_themes
            .clone()
    };
    let count = disk().len();
    for save in [false, true] {
        click(&mut ui, "log-open-appearance");
        click(&mut ui, "tcm-tab-Custom");
        let large_line = ui
            .debug_bounds("log-theme-preview-command")
            .unwrap()
            .size
            .height;
        click(&mut ui, "tcm-new-custom");
        assert_eq!(
            ui.debug_bounds("editor-theme-preview-swatch").unwrap().size,
            gpui_kit::size(px(14.), px(10.))
        );
        assert!(
            ui.debug_bounds("editor-theme-preview-command")
                .unwrap()
                .size
                .height
                < large_line
        );
        if !save {
            let position = point(px(4.), px(4.));
            ui.simulate_event(MouseMoveEvent {
                position,
                ..Default::default()
            });
            ui.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("custom-theme-modal-save").is_some());
            ui.simulate_event(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("custom-theme-modal-save").is_none());
            assert!(ui.debug_bounds("tcm-save-btn").is_some());
            click(&mut ui, "tcm-new-custom");
        }
        type_field(&mut ui, "custom-theme-name", "Log draft");
        click(&mut ui, "custom-theme-modal-save");
        assert_eq!(disk().len(), count);
        if save {
            click(&mut ui, "tcm-save-btn")
        } else {
            ui.simulate_keystrokes("escape");
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert!(ui.debug_bounds("tcm-save-btn").is_none());
        assert_eq!(disk().len(), count + usize::from(save));
    }
    let saved = disk()
        .into_iter()
        .find(|t| t["name"] == "Log draft")
        .unwrap();
    let saved_theme_id = saved["id"].as_str().unwrap();
    let background =
        netcatty_terminal::themes::parse_hex_hsla(saved["colors"]["background"].as_str().unwrap())
            .unwrap();
    let (_app2, reopened, mut fresh) = window(&path);
    open_logs(&mut fresh, &reopened);
    click(&mut fresh, "log-row-fixture");
    assert!(fresh.update(|w, _| w
        .painted_quads()
        .iter()
        .any(|q| q.bounds.size.width.0 > 300. && q.background.as_solid() == Some(background))));
    click(&mut fresh, "log-open-appearance");
    fresh.update(|_, cx| {
        let modal = reopened
            .read(cx)
            .log_replays
            .get("log-fixture")
            .unwrap()
            .appearance
            .as_ref()
            .unwrap();
        assert_eq!(modal.original_theme_id.as_deref(), Some(saved_theme_id));
        assert_eq!(modal.original_font_size, size + 1.);
    });
    click(&mut fresh, "tcm-theme-row-1");
    click(&mut fresh, "tcm-tab-Custom");
    click(&mut fresh, "tcm-custom-edit-0");
    assert!(fresh.debug_bounds("custom-theme-modal-cancel").is_some());
    assert_eq!(metadata().0.as_deref(), Some(theme.id.as_str()));
    click(&mut fresh, "custom-theme-modal-cancel");
    click(&mut fresh, "tcm-custom-row-0");
    assert_eq!(metadata().0.as_deref(), Some(saved_theme_id));
    fresh.update(|window, cx| window.focus_next(cx));
    fresh.simulate_keystrokes("enter");
    fresh.update(|window, cx| window.render_frame(cx));
    assert!(fresh.debug_bounds("custom-theme-modal-cancel").is_some());
    click(&mut fresh, "custom-theme-modal-cancel");
    click(&mut fresh, "tcm-cancel-btn");
    fresh.update(|window, cx| {
        reopened.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Logs(
                    crate::chrome::vault::logs::ConnectionLogsAction::CloseReplay,
                )),
                window,
                cx,
            )
        });
        window.render_frame(cx);
    });
    click(&mut fresh, "log-row-desktop");
    assert!(fresh.debug_bounds("log-open-appearance").is_none());
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn installed_local_font_can_be_selected_and_identified_by_the_native_family() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().to_owned();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"font-host","label":"Font shell","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":path})).unwrap()).unwrap();
    let app = TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let (_app, shell, mut ui) = super::ui_test_support::window_with_app(&path, app);
    ui.update(|window, cx| {
        crate::assets::register_bundled_fonts(cx);
        let available = crate::theme::terminal_appearance::available_fonts(cx);
        assert!(
            available
                .iter()
                .any(|f| f.id == "local-Symbols Nerd Font Mono"),
            "font system returned {:?}",
            cx.text_system().all_font_names()
        );
        shell.update(cx, |s, cx| {
            s.activate_vault_host("font-host".into(), window, cx);
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            cx.notify();
        });
        window.render_frame(cx);
    });
    click(&mut ui, "sp-theme-tab-Font");
    let target = "sp-font-item-local-Symbols Nerd Font Mono";
    for _ in 0..70 {
        let list = ui.debug_bounds("sp-theme-scroll-area").unwrap();
        let target_bounds = ui.debug_bounds(target);
        if target_bounds.is_some_and(|bounds| list.contains(&bounds.center())) {
            break;
        }
        let delta = target_bounds
            .map(|bounds| f32::from(list.center().y - bounds.center().y).clamp(-380., 380.))
            .unwrap_or(-300.);
        ui.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    click(&mut ui, target);
    ui.update(|_, cx| {
        let s = shell.read(cx);
        let sid = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        let session = s.workspace_controller.sessions.get_session(&sid).unwrap();
        assert_eq!(
            session.read(cx).resolved_config(cx).font_family,
            "Symbols Nerd Font Mono"
        );
    });
    assert_eq!(
        SettingsRuntime::open_in_dir(path.clone())
            .unwrap()
            .settings()
            .terminal_font_family,
        "local-Symbols Nerd Font Mono"
    );
    let handle = ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &_app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "term-font-family-chevron");
    settings.update(|w, cx| {
        w.render_frame(cx);
        let root = w.root::<gpui_kit::base::Root>().unwrap().unwrap();
        let view_ref = root
            .read(cx)
            .view()
            .clone()
            .downcast::<SettingsWindowView>()
            .unwrap();
        assert_eq!(
            view_ref.read(cx).state.terminal_font,
            "local-Symbols Nerd Font Mono"
        );
    });
    scroll_click(&mut settings, "term-font-family-trigger");
    settings.simulate_keystrokes("cmd-a");
    settings.simulate_input("Menlo");
    settings.run_until_parked();
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("term-font-family-opt-0").is_some());
    settings.simulate_keystrokes("enter");
    settings.run_until_parked();
    assert_eq!(
        SettingsRuntime::open_in_dir(path.clone())
            .unwrap()
            .settings()
            .terminal_font_family,
        "menlo"
    );
    ui.update(|w, cx| {
        w.render_frame(cx);
        let shell = shell.read(cx);
        let sid = shell
            .workspace_controller
            .focused_session_id(&shell.active_tab_id, cx)
            .unwrap();
        let session = shell
            .workspace_controller
            .sessions
            .get_session(&sid)
            .unwrap();
        assert_eq!(session.read(cx).resolved_config(cx).font_family, "Menlo");
    });
}

#[::core::prelude::v1::test]
fn theme_pickers_use_host_drafts_and_separate_dark_and_light_settings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({
        "id":"colors","label":"Color settings","hostname":"example.invalid","theme":"deleted-palette","themeOverride":true
    })).unwrap()).unwrap();
    let mut payload = vault.payload().clone();
    payload.group_configs = serde_json::from_value(serde_json::json!([
        {"path":"Theme group","theme":"netcatty-dark"},
        {"path":"Theme group/Child","theme":"netcatty-light","themeOverride":false}
    ]))
    .unwrap();
    payload.hosts.push(serde_json::from_value(serde_json::json!({
        "id":"inherited","label":"Inherited","hostname":"inherited.invalid","group":"Theme group/Child",
        "protocols":[{"protocol":"telnet","port":1234,"enabled":true,"theme":"netcatty-light","customProperty":47}]
    })).unwrap());
    vault.replace_payload(payload).unwrap();
    SettingsRuntime::open_in_dir(path.clone())
        .unwrap()
        .update_settings(|s| {
            s.follow_app_terminal_theme = false;
            s.theme = "dark".into();
            s.terminal_theme_dark = Some("ui-obsidian".into());
            s.terminal_theme_light = Some("ui-snow".into());
        })
        .unwrap();
    let (app, shell, mut main) = window(&path);
    let open_form = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::EditHost(id.into()), w, cx)
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    let scroll_host = |ui: &mut VisualTestContext, id: &'static str| {
        for _ in 0..30 {
            let b = ui.debug_bounds(id).expect("appearance on host form");
            let height = ui.update(|w, _| w.viewport_size().height);
            if (px(120.)..height - px(80.)).contains(&b.center().y) {
                break;
            }
            ui.simulate_event(ScrollEvent {
                position: point(b.center().x, height * 0.6),
                delta: ScrollDelta::Pixels(point(
                    px(0.),
                    (height * 0.5 - b.center().y).clamp(px(-480.), px(480.)),
                )),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        click(ui, id);
    };
    open_form(&mut main, "colors");
    scroll_host(&mut main, "host-aside-open-theme");
    assert!(main.debug_bounds("host-color-theme-missing").is_some());
    click(&mut main, "host-details-sub-panel-back");
    assert!(main.update(|_, cx| shell.read(cx).aside_sub_panel.is_none()));
    scroll_host(&mut main, "host-aside-open-theme");
    click(&mut main, "host-color-theme-theme-netcatty-dark");
    assert!(main.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
        .terminal_theme
        .as_deref()
        == Some("netcatty-dark")));
    scroll_host(&mut main, "host-aside-open-theme");
    click(&mut main, "host-details-sub-panel-close");
    assert!(main.update(|_, cx| shell.read(cx).vault_aside.is_none()));
    let persisted = || {
        VaultRuntime::open_in_dir(path.clone(), true)
            .unwrap()
            .payload()
            .hosts
            .iter()
            .find(|h| h.id == "colors")
            .unwrap()
            .theme
            .clone()
    };
    assert_eq!(persisted().as_deref(), Some("deleted-palette"));
    open_form(&mut main, "colors");
    scroll_host(&mut main, "host-aside-open-theme");
    click(&mut main, "host-color-theme-theme-netcatty-dark");
    click(&mut main, "host-aside-save-footer");
    assert_eq!(persisted().as_deref(), Some("netcatty-dark"));
    open_form(&mut main, "inherited");
    scroll_host(&mut main, "host-aside-open-theme");
    click(&mut main, "host-color-theme-theme-netcatty-dark");
    assert!(main.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
        .terminal_theme
        .is_none()));
    scroll_host(&mut main, "host-aside-protocol-bar-telnet");
    scroll_host(&mut main, "host-aside-telnet-theme");
    click(&mut main, "host-color-theme-theme-netcatty-dark");
    click(&mut main, "host-aside-save-footer");
    let vault_again = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    let host = vault_again
        .payload()
        .hosts
        .iter()
        .find(|h| h.id == "inherited")
        .unwrap();
    assert_eq!(host.theme, None);
    let protocol = &host.extras["protocols"][0];
    assert_eq!(protocol["theme"], "netcatty-dark");
    assert_eq!(protocol["port"], 1234);
    assert_eq!(protocol["customProperty"], 47);
    let (handle, store) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        (
            shell.read(cx).settings_window(cx).unwrap(),
            shell.read(cx).appearance.clone(),
        )
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-terminal");
    scroll_click(&mut settings, "terminal-dark-theme");
    assert!(settings
        .debug_bounds("settings-terminal-themes-hidden")
        .is_some());
    assert!(settings
        .debug_bounds("settings-terminal-themes-theme-netcatty-light")
        .is_none());
    settings.simulate_keystrokes("escape");
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("terminal-theme-cancel").is_none());
    // Native buttons activate on key release. Focus without clicking by
    // pressing on the button and releasing clear of it.
    let activate = |ui: &mut VisualTestContext, id: &'static str, key: &'static str| {
        let position = ui.debug_bounds(id).unwrap().center();
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent {
            position, button: MouseButton::Left, click_count: 1, ..Default::default()
        });
        let dialog = ui.debug_bounds("terminal-theme-dialog");
        let position = dialog.map_or(point(px(4.), px(4.)), |d| d.origin + point(px(8.), px(24.)));
        ui.simulate_event(MouseMoveEvent {
            position, pressed_button: Some(MouseButton::Left), ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position, button: MouseButton::Left, click_count: 1, ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds("terminal-theme-dialog").is_some(), dialog.is_some());
        let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
        ui.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(), is_held: false, prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    activate(&mut settings, "terminal-dark-theme", "enter");
    let close = settings.debug_bounds("terminal-theme-dismiss").unwrap();
    assert_eq!(close.size, gpui_kit::size(px(32.), px(32.)));
    activate(&mut settings, "terminal-theme-dismiss", "space");
    assert!(settings.debug_bounds("terminal-theme-dialog").is_none());
    activate(&mut settings, "terminal-dark-theme", "space");
    activate(&mut settings, "terminal-theme-cancel", "enter");
    assert!(settings.debug_bounds("terminal-theme-dialog").is_none());
    scroll_click(&mut settings, "terminal-light-theme");
    assert!(settings
        .debug_bounds("settings-terminal-themes-theme-netcatty-dark")
        .is_none());
    // Press on the choice to focus it, release in a different part of the dialog, then use Enter.
    let row = settings
        .debug_bounds("settings-terminal-themes-theme-netcatty-light")
        .unwrap()
        .center();
    let elsewhere = settings
        .debug_bounds("terminal-theme-cancel")
        .unwrap()
        .center();
    settings.simulate_event(MouseMoveEvent {
        position: row,
        ..Default::default()
    });
    settings.simulate_event(MouseDownEvent {
        position: row,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    settings.simulate_event(MouseMoveEvent {
        position: elsewhere,
        pressed_button: Some(MouseButton::Left),
        ..Default::default()
    });
    settings.simulate_event(MouseUpEvent {
        position: elsewhere,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("terminal-theme-cancel").is_some());
    settings.simulate_keystrokes("enter");
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("terminal-theme-cancel").is_none());
    let saved = SettingsRuntime::open_in_dir(path.clone()).unwrap();
    assert_eq!(
        saved.settings().terminal_theme_dark.as_deref(),
        Some("ui-obsidian")
    );
    assert_eq!(
        saved.settings().terminal_theme_light.as_deref(),
        Some("netcatty-light")
    );
    assert_eq!(
        settings.update(|_, cx| store
            .read(cx)
            .manual_theme_id(crate::theme::ResolvedThemeMode::Light)
            .to_owned()),
        "netcatty-light"
    );
}

#[::core::prelude::v1::test]
fn cursor_changes_apply_in_a_live_shell_and_persist_when_settings_reopen() {
    use netcatty_terminal::engine::CursorShape;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"cursor-shell","label":"Cursor shell","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":root})).unwrap()).unwrap();
    let (mut app, shell, mut main) = window(&root);
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, "vault-host-card-cursor-shell");
    let session = main.update(|_, cx| {
        let s = shell.read(cx);
        let id = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        s.workspace_controller.sessions.get_session(&id).unwrap()
    });
    wait(&mut main, |cx| {
        session.read(cx).status == netcatty_terminal::backend::SessionStatus::Connected
    });
    let settings = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-terminal");
    scroll_click(&mut ui, "term-cursor-style");
    click(&mut ui, "term-cursor-style-popover-option-1");
    main.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        main.update(|_, cx| session.read(cx).engine.snapshot(false).cursor_shape),
        CursorShape::Bar
    );
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"printf '\\033[3 q'\r"), cx)
        })
    });
    wait(&mut main, |cx| {
        session.read(cx).engine.snapshot(false).cursor_shape == CursorShape::Underline
    });
    scroll_click(&mut ui, "term-cursor-width");
    let bounds = ui.debug_bounds("term-cursor-width").unwrap();
    let p = point(bounds.right() - px(2.), bounds.center().y);
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: p,
        click_count: 1,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: p,
        click_count: 1,
        ..Default::default()
    });
    main.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        main.update(|_, cx| session.read(cx).resolved_config(cx).cursor_bar_width),
        4.
    );
    assert_eq!(
        main.update(|_, cx| session.read(cx).engine.snapshot(false).cursor_shape),
        CursorShape::Underline
    );
    ui.simulate_keystrokes("left");
    assert_eq!(
        main.update(|_, cx| session.read(cx).resolved_config(cx).cursor_bar_width),
        3.
    );
    ui.simulate_keystrokes("end");
    scroll_click(&mut ui, "term-cursor-blink");
    main.update(|w, cx| w.render_frame(cx));
    assert!(!main.update(|_, cx| session.read(cx).resolved_config(cx).cursor_blink));
    assert_eq!(
        main.update(|_, cx| session.read(cx).engine.snapshot(false).cursor_shape),
        CursorShape::Bar
    );
    scroll_click(&mut ui, "term-cursor-highlight-line");
    assert!(main.update(|_, cx| session.read(cx).resolved_config(cx).highlight_cursor_line));
    scroll_click(&mut ui, "term-min-contrast");
    ui.simulate_keystrokes("end");
    assert_eq!(
        main.update(|_, cx| session.read(cx).resolved_config(cx).minimum_contrast),
        21
    );
    let saved = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    assert_eq!(
        saved.settings().terminal_settings.minimum_contrast_ratio,
        21.
    );
    assert!(saved.settings().terminal_settings.highlight_cursor_line);
    assert_eq!(saved.settings().terminal_settings.cursor_bar_width, 4.);
    assert_eq!(saved.settings().terminal_settings.cursor_shape, "bar");
    assert!(!saved.settings().terminal_settings.cursor_blink);
    ui.update(|w, _| w.remove_window());
    app.run_until_parked();
    let reopened = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    reopened
        .update(&mut app, |root, _, cx| {
            let settings = root
                .downcast::<gpui_kit::base::Root>()
                .unwrap()
                .read(cx)
                .view()
                .clone()
                .downcast::<SettingsWindowView>()
                .unwrap();
            let state = &settings.read(cx).state;
            assert_eq!(state.terminal_cursor_width, 4);
            assert!(state.terminal_highlight_cursor_line);
            assert_eq!(state.terminal_cursor_style, "bar");
            assert!(!state.terminal_cursor_blink);
        })
        .unwrap();
}

#[::core::prelude::v1::test]
fn cjk_picker_previews_uninstalled_names_without_saving_until_selected() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    let (app, shell, mut main) = window(&root);
    let settings = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-terminal");
    scroll_click(&mut ui, "term-cjk-refresh");
    scroll_click(&mut ui, "term-cjk-font-trigger");
    ui.simulate_input("Netcatty CJK test family");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("term-cjk-missing").is_some());
    assert!(ui.debug_bounds("term-cjk-preview").is_some());
    assert!(SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .settings()
        .terminal_settings
        .fallback_font
        .is_empty());
    click(&mut ui, "term-cjk-font-create");
    assert_eq!(
        SettingsRuntime::open_in_dir(root.clone())
            .unwrap()
            .settings()
            .terminal_settings
            .fallback_font,
        "Netcatty CJK test family"
    );
    assert!(
        ui.debug_bounds("term-cjk-font-opt-0").is_none(),
        "create did not dismiss"
    );
    scroll_click(&mut ui, "term-cjk-font-chevron");
    assert!(
        ui.debug_bounds("term-cjk-font-opt-0").is_some(),
        "first chevron did not open"
    );
    scroll_click(&mut ui, "term-cjk-font-chevron");
    assert!(ui.debug_bounds("term-cjk-font-opt-0").is_none());
    scroll_click(&mut ui, "term-cjk-font-clear");
    assert!(SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .settings()
        .terminal_settings
        .fallback_font
        .is_empty());
    assert!(ui.debug_bounds("term-cjk-preview").is_none());
    scroll_click(&mut ui, "term-cjk-font-chevron");
    click(&mut ui, "term-cjk-font-opt-0");
    assert!(SettingsRuntime::open_in_dir(root)
        .unwrap()
        .settings()
        .terminal_settings
        .fallback_font
        .is_empty());
    assert!(ui.debug_bounds("term-cjk-preview").is_none());
}

#[::core::prelude::v1::test]
fn terminal_scene_draws_colored_decorations_and_blinks_the_focused_cursor() {
    use std::time::Duration;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_owned();
    SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .update_settings(|s| {
            s.terminal_settings.highlight_cursor_line = true;
            s.terminal_settings.minimum_contrast_ratio = 7.;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"term-paint","label":"Terminal paint","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":root})).unwrap()).unwrap();
    let (_app, shell, mut main) = window(&root);
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, "vault-host-card-term-paint");
    let (session, pane, cursor, line_background) = main.update(|w, cx| {
        let shell = shell.read(cx);
        let id = shell
            .workspace_controller
            .focused_session_id(&shell.active_tab_id, cx)
            .unwrap();
        let pane = shell
            .workspace_controller
            .get_workspace(&shell.active_tab_id)
            .unwrap()
            .read(cx)
            .panes[&id]
            .clone();
        let palette = shell
            .appearance
            .read(cx)
            .resolved_global_terminal_appearance()
            .palette;
        let session = shell
            .workspace_controller
            .sessions
            .get_session(&id)
            .unwrap();
        w.activate_window();
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        (session, pane, palette.cursor, palette.cursor_line)
    });
    wait(&mut main, |cx| {
        session.read(cx).status == netcatty_terminal::backend::SessionStatus::Connected
    });
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(
                bytes::Bytes::from_static(
                    b"printf '\\033[58;2;19;117;207m\\033[4:2m \\033[4:3m \\033[0m\\033[4;38;2;81;81;81;48;2;80;80;80mA\\033[0m\\n'\r",
                ),
                cx,
            )
        })
    });
    let ink: Hsla = rgb(0x1375cf).into();
    let contrasting_ink: Hsla = rgb(0xf0f0f0).into();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        main.run_until_parked();
        let painted = main.update(|w, cx| {
            w.render_frame(cx);
            w.painted_quads()
                .iter()
                .filter(|q| q.background.as_solid() == Some(ink))
                .count()
                >= 2
                && w.painted_underlines().iter().any(|u| u.color == ink)
                && w.painted_underlines()
                    .iter()
                    .any(|u| u.color == contrasting_ink)
        });
        if painted {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "colored marks on spaces missing from the paint scene"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
    main.update(|w, cx| {
        let focus = pane.read(cx).focus_handle.clone();
        w.focus(&focus, cx);
        assert!(w.is_window_active() && pane.read(cx).focus_handle.is_focused(w));
    });
    let has_cursor = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(cursor))
        })
    };
    assert!(has_cursor(&mut main));
    main.cx
        .background_executor
        .advance_clock(Duration::from_millis(600));
    main.run_until_parked();
    assert!(
        !has_cursor(&mut main),
        "cursor should be hidden after one half-period"
    );
    main.cx
        .background_executor
        .advance_clock(Duration::from_millis(600));
    main.run_until_parked();
    assert!(
        has_cursor(&mut main),
        "cursor should reappear after the next half-period"
    );
    let has_line = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.painted_quads()
                .iter()
                .any(|q| q.background.as_solid() == Some(line_background))
        })
    };
    assert!(has_line(&mut main));
    main.update(|_, cx| session.update(cx, |s, cx| s.select_all(cx)));
    assert!(
        !has_line(&mut main),
        "selection should hide the row highlight"
    );
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.engine.clear_selection();
            cx.notify();
        })
    });
    assert!(has_line(&mut main));
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"printf '\\033[?1049h'\r"), cx)
        })
    });
    wait(&mut main, |cx| {
        session.read(cx).engine.snapshot(false).alt_screen
    });
    assert!(
        !has_line(&mut main),
        "alternate screen must own its backgrounds"
    );
    main.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"printf '\\033[?1049l'\r"), cx)
        })
    });
    wait(&mut main, |cx| {
        !session.read(cx).engine.snapshot(false).alt_screen
    });
    assert!(has_line(&mut main));
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn live_program_can_query_change_and_restore_its_terminal_colors() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_owned();
    std::fs::write(dir.join("palette.py"),r#"import os,select,termios,tty,pathlib,time,json
fd=os.open('/dev/tty',os.O_RDWR)
previous=termios.tcgetattr(fd)
def send(s): os.write(fd,s)
def read(end=b'\a'):
    data=b''
    deadline=time.monotonic()+12
    while not data.endswith(end):
        remaining=deadline-time.monotonic()
        if remaining<=0 or not select.select([fd],[],[],remaining)[0]: raise RuntimeError(repr(data))
        data+=os.read(fd,1)
    return data.decode()
def ask(k):
    global last_request
    last_request=k
    send(b'\x1b]'+k+b';?\a')
    return read()
def record(name,data):
    dest=pathlib.Path(name)
    tmp=dest.with_suffix('.tmp')
    tmp.write_text(json.dumps(data))
    tmp.replace(dest)
try:
    tty.setraw(fd)
    keys=[b'10',b'11',b'12',b'4;234']
    base=[ask(k) for k in keys]
    for k,color in zip(keys,[b'#114477',b'#350719',b'#a1b203',b'#c62072']):
        send(b'\x1b]'+k+b';'+color+b'\a')
    changed=[ask(k) for k in keys]
    send(b'\x1b[4;38;5;234mX\x1b[0m')
    # The file and PTY have independent clocks. Wait for an answer *after* the
    # underlined glyph so the renderer has parsed it before publishing the checkpoint.
    assert ask(b'4;234') == changed[-1]
    record('during.json',[base,changed])
    start=time.monotonic()
    while not pathlib.Path('resume-color-probe').exists():
        if time.monotonic()-start>15: raise RuntimeError('window did not check changed colors')
        time.sleep(.01)
    send(b'\x1b]110\a\x1b]111\a\x1b]112\a\x1b]104;234\a')
    restored=[ask(k) for k in keys]
    send(b'\x1b]4;234;#325467\a\x1b]4;234;?\x1b\\\x1b]104;234\a')
    in_packet=read(b'\x1b\\')
    record('after.json',[restored,in_packet])
except BaseException as e:
    record('problem.json',str((globals().get('last_request'),e)))
finally:
    termios.tcsetattr(fd,termios.TCSANOW,previous)
    os.close(fd)
"#).unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"palette","label":"Palette","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localShellArgs":["-i"],"localStartDir":dir})).unwrap()).unwrap();
    let (_app, shell, mut ui) = window(&dir);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-palette");
    let session = ui.update(|_, cx| {
        let s = shell.read(cx);
        let sid = s
            .workspace_controller
            .focused_session_id(&s.active_tab_id, cx)
            .unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    });
    wait(&mut ui, |cx| {
        session.read(cx).status == netcatty_terminal::backend::SessionStatus::Connected
    });
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(bytes::Bytes::from_static(b"python3 ./palette.py\r"), cx)
        })
    });
    let read_file = |ui: &mut VisualTestContext, file: &str| {
        let start = Instant::now();
        loop {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(20));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if let Ok(err) = std::fs::read_to_string(dir.join("problem.json")) {
                panic!("program reported {err}");
            }
            if let Ok(text) = std::fs::read_to_string(dir.join(file)) {
                return serde_json::from_str::<serde_json::Value>(&text).unwrap();
            }
            assert!(
                start.elapsed() < Duration::from_secs(18),
                "no {file} from running program"
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    let during = read_file(&mut ui, "during.json");
    let expected = [
        "10;rgb:1111/4444/7777",
        "11;rgb:3535/0707/1919",
        "12;rgb:a1a1/b2b2/0303",
        "4;234;rgb:c6c6/2020/7272",
    ];
    for (i, answer) in expected.iter().enumerate() {
        assert_eq!(during[1][i], format!("\x1b]{answer}\x07"));
    }
    let bg: Hsla = rgb(0x350719).into();
    let ink: Hsla = rgb(0xc62072).into();
    let paint_deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        let (background, underline) = ui.update(|w, cx| {
            w.render_frame(cx);
            (
                w.painted_quads()
                    .iter()
                    .any(|q| q.background.as_solid() == Some(bg)),
                w.painted_underlines().iter().any(|u| u.color == ink),
            )
        });
        if background && underline {
            break;
        }
        assert!(Instant::now()<paint_deadline,"queried colors never reached the live window (background={background}, underline={underline})");
        std::thread::sleep(Duration::from_millis(8));
    }
    std::fs::write(dir.join("resume-color-probe"), "").unwrap();
    let after = read_file(&mut ui, "after.json");
    assert_eq!(after[0], during[0]);
    assert_eq!(after[1], "\x1b]4;234;rgb:3232/5454/6767\x1b\\");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(!w
            .painted_quads()
            .iter()
            .any(|q| q.background.as_solid() == Some(bg)));
    });
}

#[::core::prelude::v1::test]
fn font_sizes_and_weights_apply_to_live_shells_and_bound_buttons_do_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let mut store = SettingsRuntime::open_in_dir(root.clone()).unwrap();
    store
        .update_settings(|s| s.terminal_font_size = 10.)
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    vault.upsert_host(serde_json::from_value(serde_json::json!({"id":"font-size","label":"Font","protocol":"local","hostname":"localhost","localShell":"/bin/sh","localStartDir":root})).unwrap()).unwrap();
    let (app, shell, mut main) = window(&root);
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, "vault-host-card-font-size");
    let (session, handle) = main.update(|w, cx| {
        let session = {
            let shell = shell.read(cx);
            let sid = shell
                .workspace_controller
                .focused_session_id(&shell.active_tab_id, cx)
                .unwrap();
            shell
                .workspace_controller
                .sessions
                .get_session(&sid)
                .unwrap()
        };
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        (session, shell.read(cx).settings_window(cx).unwrap())
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-terminal");
    let saved = || SettingsRuntime::open_in_dir(root.clone()).unwrap();
    let before = saved().revision();
    scroll_click(&mut ui, "term-font-size-dec");
    assert_eq!(saved().revision(), before);
    assert_eq!(
        ui.debug_bounds("term-font-size-dec").unwrap().size,
        size(px(40.), px(40.))
    );
    for _ in 10..32 {
        click(&mut ui, "term-font-size-inc");
    }
    assert_eq!(saved().settings().terminal_font_size, 32.);
    let before = saved().revision();
    click(&mut ui, "term-font-size-inc");
    assert_eq!(saved().revision(), before);
    click(&mut ui, "term-font-size-dec");
    scroll_click(&mut ui, "term-font-weight");
    click(&mut ui, "term-font-weight-popover-option-2");
    scroll_click(&mut ui, "term-font-weight-bold");
    let last = ui
        .debug_bounds("term-font-weight-bold-popover-option-8")
        .unwrap();
    let height = ui.update(|w, _| w.viewport_size().height);
    assert!(
        last.bottom() <= height,
        "last weight row at {last:?} outside {height:?}"
    );
    click(&mut ui, "term-font-weight-bold-popover-option-8");
    assert_eq!(
        saved().settings().terminal_settings.font_weight_bold,
        900,
        "button did not save bold weight"
    );
    main.update(|w, cx| {
        w.render_frame(cx);
        let resolved = session.read(cx).resolved_config(cx);
        assert_eq!(
            (
                resolved.font_size,
                resolved.font_weight,
                resolved.font_weight_bold
            ),
            (31., 300, 900)
        );
    });
    let saved = saved();
    assert_eq!(
        (
            saved.settings().terminal_font_size,
            saved.settings().terminal_settings.font_weight,
            saved.settings().terminal_settings.font_weight_bold
        ),
        (31., 300, 900)
    );
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn interface_font_picker_applies_system_families_and_reopens_the_original_ids() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().to_owned();
    let native_app = || {
        TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            None,
            std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
        )
    };
    let (app, shell, mut main) = super::ui_test_support::window_with_app(&dir, native_app());
    main.update(|w, cx| {
        crate::assets::register_bundled_fonts(cx);
        w.render_frame(cx);
    });
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut settings, "settings-tab-appearance");
    scroll_click(&mut settings, "appearance-ui-font-trigger");
    assert!(settings.debug_bounds("appearance-ui-font-opt-0").is_some());
    assert!(
        settings.debug_bounds("appearance-ui-font-opt-59").is_none(),
        "viewport-virtualized combobox should only mount visible rows on open"
    );
    let last = settings.update(|w, _| {
        crate::theme::ui_fonts::choices(&w.text_system().all_font_names()).len() - 1
    });
    assert!(last > 60);
    settings.simulate_keystrokes("up");
    settings.run_until_parked();
    settings.update(|w, cx| w.render_frame(cx));
    static LAST_FONT_SELECTOR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let id = LAST_FONT_SELECTOR.get_or_init(|| format!("appearance-ui-font-opt-{last}"));
    assert!(
        settings.debug_bounds(id.as_str()).is_some(),
        "last font should be mounted after ArrowUp wraps"
    );
    assert!(settings.debug_bounds("appearance-ui-font-opt-0").is_none());
    settings.simulate_keystrokes("down");
    settings.run_until_parked();
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("appearance-ui-font-opt-0").is_some());
    assert!(settings.debug_bounds(id.as_str()).is_none());
    let first = settings
        .debug_bounds("appearance-ui-font-opt-0")
        .unwrap()
        .center();
    settings.simulate_event(ScrollEvent {
        position: first,
        delta: ScrollDelta::Pixels(point(px(0.), px(-2400.))),
        ..Default::default()
    });
    settings.run_until_parked();
    settings.update(|w, cx| w.render_frame(cx));
    assert!(
        settings.debug_bounds("appearance-ui-font-opt-60").is_some(),
        "scrolling down into the virtualized list mounts rows past index 60"
    );
    assert!(settings.debug_bounds("appearance-ui-font-opt-0").is_none());
    settings.simulate_keystrokes("escape");
    settings.run_until_parked();
    settings.update(|w, cx| w.render_frame(cx));
    let choose = |settings: &mut VisualTestContext, name: &str| {
        scroll_click(settings, "appearance-ui-font-trigger");
        settings.simulate_keystrokes("cmd-a");
        settings.simulate_input(name);
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        assert!(settings.debug_bounds("appearance-ui-font-opt-0").is_some());
        settings.simulate_keystrokes("enter");
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
    };
    choose(&mut settings, "System UI");
    assert_eq!(
        SettingsRuntime::open_in_dir(dir.clone())
            .unwrap()
            .settings()
            .ui_font_family_id,
        "system-ui"
    );
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            shell
                .read(cx)
                .appearance
                .read(cx)
                .effective_ui_font_family()
                .as_ref(),
            ".SystemUIFont"
        );
    });
    choose(&mut settings, "Symbols Nerd Font Mono");
    let expected = "local-symbols-nerd-font-mono";
    assert_eq!(
        SettingsRuntime::open_in_dir(dir.clone())
            .unwrap()
            .settings()
            .ui_font_family_id,
        expected
    );
    main.update(|w, cx| {
        w.render_frame(cx);
        assert_eq!(
            shell
                .read(cx)
                .appearance
                .read(cx)
                .effective_ui_font_family()
                .as_ref(),
            "Symbols Nerd Font Mono"
        );
    });
    let app = native_app();
    let (_app, shell, mut reopened) = super::ui_test_support::window_with_app(&dir, app);
    reopened.update(|w, cx| {
        w.render_frame(cx);
        let store = shell.read(cx).appearance.read(cx);
        assert_eq!(store.ui_font_family_id, expected);
        assert_eq!(
            store.effective_ui_font_family().as_ref(),
            "Symbols Nerd Font Mono"
        );
    });
}

#[::core::prelude::v1::test]
fn active_chrome_switches_instantly_preserving_system_mode_and_restores_app_theme() {
    use crate::theme::{ResolvedThemeMode, ThemeModePreference};
    let profile = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(profile.path().into())
        .unwrap()
        .update_settings(|s| {
            s.theme = "system".into();
            s.dark_ui_theme_id = "midnight".into();
            s.follow_app_terminal_theme = false;
            s.terminal_theme = "dracula".into();
        })
        .unwrap();
    #[cfg(windows)]
    let (program, args) = (
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()),
        vec!["/D", "/Q"],
    );
    #[cfg(not(windows))]
    let (program, args) = (String::from("/bin/sh"), vec!["-i"]);
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id": "light-host",
                "label": "Light Host",
                "hostname": "localhost",
                "protocol": "local",
                "localShell": program,
                "localShellArgs": args,
                "localStartDir": profile.path(),
                "theme": "netcatty-light",
                "themeOverride": true,
                "group": "Prod"
            }))
            .unwrap(),
        )
        .unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        let appearance = shell.read(cx).appearance.clone();
        appearance.update(cx, |s, cx| {
            s.sync_system_mode(ResolvedThemeMode::Dark, cx);
        });
        w.render_frame(cx);
        let store = shell.read(cx).appearance.read(cx);
        assert_eq!(store.theme_mode, ThemeModePreference::System);
        assert_eq!(store.resolved_mode(), ResolvedThemeMode::Dark);
    });
    let app_dark_tokens = ui.update(|_, cx| shell.read(cx).appearance.read(cx).tokens());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("light-host".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let light_theme = netcatty_terminal::themes::theme_by_id("netcatty-light").unwrap();
    let expected_light = crate::theme::netcatty_tokens_from_terminal_theme(
        &crate::theme::renderer_to_domain_theme(&light_theme),
    );
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        // 04a-069: root chrome switches instantly to light without mutating System mode
        assert_eq!(s.appearance.read(cx).theme_mode, ThemeModePreference::System);
        assert_eq!(s.theme_transition.last_painted, Some(expected_light));
        assert_eq!(expected_light.resolved_mode, ResolvedThemeMode::Light);
        // 04a-043 + 04a-047: chrome palette cache holds light theme and supplies all 8 host-tree tokens
        let cached = s.chrome_palette_cache.as_ref().expect("chrome cache populated");
        assert_eq!(cached.0.id, "netcatty-light");
        assert_eq!(cached.1.host_tree_bg, expected_light.host_tree_bg);
        assert_eq!(cached.1.host_tree_row_drop, expected_light.host_tree_row_drop);
        assert_eq!(cached.1.host_tree_folder_fg, expected_light.host_tree_folder_fg);
        // Top tabs painted in active terminal theme color
        assert!(w
            .painted_quads()
            .iter()
            .any(|q| q.background.as_solid() == Some(expected_light.top_tabs_bg)));
    });
    // Returning to Vault clears active chrome theme and restores dark app theme instantly
    click(&mut ui, "root-tab-vault");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        assert_eq!(s.appearance.read(cx).theme_mode, ThemeModePreference::System);
        assert_eq!(s.theme_transition.last_painted, Some(app_dark_tokens));
    });
}

#[::core::prelude::v1::test]
fn cloud_sync_rehydrate_updates_follow_app_and_terminal_theme_atomically() {
    let profile = tempfile::tempdir().unwrap();
    let dir = profile.path().to_path_buf();
    SettingsRuntime::open_in_dir(dir.clone())
        .unwrap()
        .update_settings(|s| {
            s.theme = "dark".into();
            s.follow_app_terminal_theme = true;
            s.terminal_theme = "netcatty-dark".into();
        })
        .unwrap();
    #[cfg(windows)]
    let (program, args) = (
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()),
        vec!["/D", "/Q"],
    );
    #[cfg(not(windows))]
    let (program, args) = (String::from("/bin/sh"), vec!["-i"]);
    let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id": "sync-rehydrate-local",
                "label": "Sync Local",
                "hostname": "localhost",
                "protocol": "local",
                "localShell": program,
                "localShellArgs": args,
                "localStartDir": dir
            }))
            .unwrap(),
        )
        .unwrap();
    let (_app, shell, mut ui) = window(&dir);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("sync-rehydrate-local".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            s.sync_theme_panel(cx);
            cx.notify();
        });
        w.render_frame(cx);
        assert!(shell.read(cx).appearance.read(cx).follow_app_terminal_theme);
        assert!(shell.read(cx).side_panel_state.theme_font.follow_app_theme);
    });
    // Simulate cloud sync applying followAppTerminalTheme=false + solarized-light
    SettingsRuntime::open_in_dir(dir.clone())
        .unwrap()
        .update_settings(|s| {
            s.follow_app_terminal_theme = false;
            s.terminal_theme = "solarized-light".into();
            s.terminal_theme_dark = Some("solarized-light".into());
        })
        .unwrap();
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(
            dir.clone(),
        ));
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = shell.read(cx);
        let store = s.appearance.read(cx);
        assert!(!store.follow_app_terminal_theme);
        assert_eq!(store.terminal_theme_id, "solarized-light");
        let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
        assert!(!global.follow_app_terminal_theme);
        assert_eq!(global.global.theme_id, "solarized-light");
        assert!(!s.side_panel_state.theme_font.follow_app_theme);
        assert_eq!(s.side_panel_state.theme_font.selected_theme_id, "solarized-light");
    });
}

#[::core::prelude::v1::test]
fn log_customize_modal_imports_itermcolors_reimports_and_alerts_on_invalid_xml() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().to_owned();
    let mut vault = VaultRuntime::open_in_dir(path.clone(), true).unwrap();
    let log = serde_json::from_value(serde_json::json!({
        "id": "iterm-log",
        "hostId": "iterm-host",
        "hostLabel": "Import fixture",
        "hostname": "fixture",
        "username": "tester",
        "protocol": "ssh",
        "startTime": 1740000000000_i64,
        "localUsername": "user",
        "localHostname": "local",
        "saved": true,
        "terminalData": "echo import\r\n"
    }))
    .unwrap();
    vault.record_connection_log(log).unwrap();

    let valid_xml = path.join("Ocean Breeze.itermcolors");
    std::fs::write(
        &valid_xml,
        r#"<?xml version="1.0"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict>
        <key>Background Color</key><dict><key>Red Component</key><integer>16</integer><key>Green Component</key><integer>42</integer><key>Blue Component</key><integer>67</integer></dict>
        <key>Foreground Color</key><dict><key>Red Component</key><real>0.95</real><key>Green Component</key><real>0.97</real><key>Blue Component</key><real>1</real></dict></dict></plist>"#,
    )
    .unwrap();
    let mut bytes = std::fs::read(&valid_xml).unwrap();
    bytes.extend_from_slice(b"<!-- legacy comment: \xff -->");
    std::fs::write(&valid_xml, bytes).unwrap();
    let broken_xml = path.join("broken.itermcolors");
    std::fs::write(&broken_xml, "<plist><dict><broken></plist>").unwrap();

    let (app, shell, mut ui) = window(&path);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Logs), w, cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "log-row-iterm-log");
    click(&mut ui, "log-open-appearance");
    click(&mut ui, "tcm-tab-Custom");

    // 1. Invalid XML must keep draftCustomThemes unchanged and surface an error toast
    click(&mut ui, "tcm-import-iterm-btn");
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple);
        Some(vec![broken_xml.clone()])
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let modal = shell
            .read(cx)
            .log_replays
            .get("log-iterm-log")
            .unwrap()
            .appearance
            .as_ref()
            .unwrap();
        assert!(modal.draft_custom_themes.is_empty());
        assert_eq!(modal.active_tab, crate::theme::ThemeCustomizeTab::Custom);
    });

    // 2. Valid XML adds to draftCustomThemes, selects & previews it, and switches to Theme tab
    click(&mut ui, "tcm-import-iterm-btn");
    app.simulate_path_prompt_response(|_| Some(vec![valid_xml.clone()]));
    wait(&mut ui, |cx| {
        shell
            .read(cx)
            .log_replays
            .get("log-iterm-log")
            .and_then(|r| r.appearance.as_ref())
            .is_some_and(|m| m.draft_custom_themes.len() == 1)
    });
    let first_id = ui.update(|_, cx| {
        let modal = shell
            .read(cx)
            .log_replays
            .get("log-iterm-log")
            .unwrap()
            .appearance
            .as_ref()
            .unwrap();
        assert_eq!(modal.active_tab, crate::theme::ThemeCustomizeTab::Theme);
        assert_eq!(modal.draft_custom_themes[0].name, "Ocean Breeze");
        assert_eq!(modal.draft_custom_themes[0].colors.background, "#102a43");
        assert_eq!(modal.selected_theme_id, modal.draft_custom_themes[0].id);
        assert_eq!(modal.current_preview_theme().colors.background, "#102a43");
        modal.selected_theme_id.clone()
    });

    // 3. Re-importing the exact same file works cleanly with a distinct ID
    click(&mut ui, "tcm-tab-Custom");
    click(&mut ui, "tcm-import-iterm-btn");
    app.simulate_path_prompt_response(|_| Some(vec![valid_xml.clone()]));
    wait(&mut ui, |cx| {
        shell
            .read(cx)
            .log_replays
            .get("log-iterm-log")
            .and_then(|r| r.appearance.as_ref())
            .is_some_and(|m| m.draft_custom_themes.len() == 2)
    });
    ui.update(|_, cx| {
        let modal = shell
            .read(cx)
            .log_replays
            .get("log-iterm-log")
            .unwrap()
            .appearance
            .as_ref()
            .unwrap();
        assert_ne!(modal.draft_custom_themes[1].id, first_id);
        assert_eq!(modal.selected_theme_id, modal.draft_custom_themes[1].id);
        assert_eq!(modal.active_tab, crate::theme::ThemeCustomizeTab::Theme);
    });

    // 4. Saving persists both imported custom themes and binds the selected theme to the log
    click(&mut ui, "tcm-save-btn");
    ui.run_until_parked();
    let saved_settings = SettingsRuntime::open_in_dir(path.clone()).unwrap();
    assert_eq!(saved_settings.settings().custom_terminal_themes.len(), 2);
}

#[::core::prelude::v1::test]
fn custom_accent_updates_focused_terminal_appearance_and_panel_snapshot_live() {
    use crate::theme::AccentMode;
    let profile = tempfile::tempdir().unwrap();
    SettingsRuntime::open_in_dir(profile.path().into())
        .unwrap()
        .update_settings(|s| {
            s.follow_app_terminal_theme = false;
            s.terminal_theme = "dracula".into();
            s.terminal_font_family = "menlo".into();
            s.terminal_font_size = 14.0;
            s.terminal_settings.font_weight = 400;
        })
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    vault
        .upsert_host(
            serde_json::from_value(serde_json::json!({
                "id": "accent-host",
                "label": "Accent Host",
                "hostname": "127.0.0.1",
                "port": 1,
                "username": "tester",
                "protocol": "ssh",
                "theme": "nord-dark",
                "themeOverride": true,
                "fontFamily": "jetbrains-mono",
                "fontFamilyOverride": true,
                "fontSize": 18.0,
                "fontSizeOverride": true,
                "fontWeight": 600,
                "fontWeightOverride": true
            }))
            .unwrap(),
        )
        .unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.activate_vault_host("accent-host".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::ThemeFont);
            s.sync_theme_panel(cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    // 04a-187: verify all focused theme/font/override fields are computed for focused saved host
    ui.update(|_, cx| {
        let panel = &shell.read(cx).side_panel_state.theme_font;
        assert_eq!(panel.selected_theme_id, "nord-dark");
        assert_eq!(panel.font_family, "jetbrains-mono");
        assert_eq!(panel.font_size, 18.0);
        assert_eq!(panel.font_weight, 600);
        assert!(panel.theme_overridden);
        assert!(panel.font_family_overridden);
        assert!(panel.font_size_overridden);
        assert!(panel.font_weight_overridden);
    });
    // 04a-186: live custom accent drag ticks recompute focused terminal cursor/selection
    let ticks = [("0 100% 50%", "#ff0000"), ("120 100% 50%", "#00ff00"), ("240 100% 50%", "#0000ff")];
    for (hsl, expected_hex) in ticks {
        ui.update(|w, cx| {
            let appearance = shell.read(cx).appearance.clone();
            appearance.update(cx, |store, cx| {
                store.set_accent_mode(AccentMode::Custom, cx);
                store.set_custom_accent(hsl, cx);
            });
            w.render_frame(cx);
            let global = netcatty_terminal::themes::GlobalTerminalAppearance::current(cx);
            let view = shell.read(cx);
            let workspace = view.workspace_controller.get_workspace(&view.active_tab_id).unwrap();
            let visual = workspace.read(cx).resolve_focused_visual(cx);
            assert_eq!(visual.theme.id, "nord-dark");
            assert_eq!(visual.theme.cursor, expected_hex);
            assert_eq!(global.global.theme.cursor, expected_hex);
        });
    }
}

#[::core::prelude::v1::test]
fn custom_accent_preserves_electron_revision_across_settings_save_and_stale_hydration() {
    let profile = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    open().update_settings(|s| {
        s.custom_accent = Some(r#"{"color":"120 100% 50%","version":17}"#.into());
    }).unwrap();
    let stale = open().settings().clone();
    let (_app, shell, mut main) = window(profile.path());
    main.update(|w, cx| {
        let store = shell.read(cx).appearance.clone();
        assert_eq!(store.read(cx).custom_accent, "120 100% 50%");
        assert_eq!(store.read(cx).custom_accent_version, 17);
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx)
                .view().clone().downcast::<SettingsWindowView>().unwrap()
        }).unwrap();
        store.update(cx, |s, cx| {
            s.set_custom_accent(" 120 100% 50% ", cx);
            assert_eq!(s.custom_accent_version, 17);
            s.set_custom_accent("240 80% 40%", cx);
            assert_eq!(s.custom_accent_version, 18);
            s.sync_from_app_settings(&stale, cx);
            assert_eq!(s.custom_accent, "240 80% 40%");
            assert!(!s.set_custom_accent_versioned("90 60% 30%", 18, cx));
        });
        view.update(cx, |v, cx| v.persist_settings(cx));
    });
    let saved = open();
    let raw = saved.settings().custom_accent.as_deref().unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(raw).unwrap(),
        serde_json::json!({"color":"240 80% 40%", "version":18})
    );
}
