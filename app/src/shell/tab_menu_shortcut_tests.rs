use super::{
    ui_test_support::{click, menu, window},
    *,
};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::AppSettings;

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn global_hotkey_rebind_preserves_last_working_chord() {
    use super::global_hotkey::{GlobalHotkeyManager, OsGlobalHotkeyBackend, ParsedGlobalHotkey};
    use super::ui_test_support::scroll_click;
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    struct Backend(Arc<AtomicBool>);
    impl OsGlobalHotkeyBackend for Backend {
        fn register(&mut self, parsed: &ParsedGlobalHotkey) -> Result<(), String> {
            if parsed.key == "F9" || (parsed.key == "F8" && self.0.load(Ordering::SeqCst)) {
                return Err(format!("Busy: {}", parsed.key));
            }
            Ok(())
        }
        fn unregister(&mut self) {}
    }
    let root = tempfile::tempdir().unwrap();
    let saved = || SettingsRuntime::open_in_dir(root.path().into()).unwrap()
        .settings().extras["systemPrefs"].clone();
    let (app, shell, mut ui) = window(root.path());
    let busy = Arc::new(AtomicBool::new(false));
    let handle = ui.update(|w, cx| shell.update(cx, |s, cx| {
        cx.set_global(GlobalHotkeyManager::with_backend(Box::new(Backend(busy.clone()))));
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut panel = VisualTestContext::from_window(handle, &app);
    panel.simulate_resize(size(px(980.), px(720.)));
    scroll_click(&mut panel, "settings-tab-system");
    // Fresh profiles start enabled, including after turning the binding off and on.
    scroll_click(&mut panel, "sys-global-hotkey");
    assert_eq!(saved()["globalHotkeyEnabled"], false);
    assert_eq!(saved()["closeToTray"], true);
    scroll_click(&mut panel, "sys-global-hotkey");
    for key in ["a ctrl-f8", "escape", "cmd-c", "ctrl-f9"] {
        scroll_click(&mut panel, "sys-record-global");
        panel.simulate_keystrokes(key);
        panel.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(cx.global::<GlobalHotkeyManager>().status().hotkey.as_deref(), Some("⌃ + F8"));
        });
        assert_eq!(saved()["globalHotkey"], "⌃ + F8");
        assert_eq!(panel.debug_bounds("sys-global-error").is_some(), matches!(key, "cmd-c" | "ctrl-f9"));
        assert!(panel.debug_bounds("sys-global-retry").is_none());
    }
    let before = saved();
    assert_eq!(before["globalHotkeyEnabled"], true);
    busy.store(true, Ordering::SeqCst);
    scroll_click(&mut panel, "sys-record-global");
    panel.simulate_keystrokes("ctrl-f9");
    panel.update(|w, cx| {
        w.render_frame(cx);
        let status = cx.global::<GlobalHotkeyManager>().status();
        assert!(!status.enabled && status.hotkey.is_none());
    });
    assert!(panel.debug_bounds("sys-global-error").is_some());
    assert!(panel.debug_bounds("sys-global-unregistered").is_some());
    assert_eq!(saved(), before);
    panel.simulate_keystrokes("cmd-w");
    panel.run_until_parked();
    let reopened = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    assert_ne!(handle.window_id(), reopened.window_id());
    let mut panel = VisualTestContext::from_window(reopened, &app);
    scroll_click(&mut panel, "settings-tab-system");
    assert!(panel.debug_bounds("sys-global-unregistered").is_some());
    scroll_click(&mut panel, "sys-global-retry");
    assert!(panel.debug_bounds("sys-global-error").is_some());
    assert_eq!(saved(), before);
    busy.store(false, Ordering::SeqCst);
    scroll_click(&mut panel, "sys-global-retry");
    panel.update(|w, cx| {
        w.render_frame(cx);
        let status = cx.global::<GlobalHotkeyManager>().status();
        assert!(status.enabled);
        assert_eq!(status.hotkey.as_deref(), Some("⌃ + F8"));
    });
    for id in ["sys-global-unregistered", "sys-global-retry", "sys-global-error"] {
        assert!(panel.debug_bounds(id).is_none(), "stale {id}");
    }
    assert_eq!(saved(), before);
    scroll_click(&mut panel, "sys-global-hotkey");
    assert_eq!(saved()["globalHotkeyEnabled"], false);
    assert_eq!(saved()["globalHotkey"], "⌃ + F8");
    scroll_click(&mut panel, "sys-global-hotkey");
    assert_eq!(saved()["globalHotkey"], "⌃ + F8");
    scroll_click(&mut panel, "sys-reset-global");
    assert_eq!(saved()["globalHotkey"], "⌃ + `");
    app.quit();
}

#[cfg(not(target_os = "macos"))]
#[::core::prelude::v1::test]
fn mac_conflict_hints_stay_hidden_on_other_platforms() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    open().update_settings(|settings| {
        settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
            "next-tab": {"mac": "⌘ + Shift + [", "pc": "Ctrl + F9"},
            "prev-tab": {"mac": "⌘ + Shift + ]"},
            "quick-switch": {"mac": "⌘ + {", "extra": [{"mac": "⌘ + }"}]},
            "copy": {"mac": "⌘ + Shift + {", "pc": "Ctrl + F9"},
            "paste": {"mac": "⌘ + Shift + }"},
            "sftp-rename": {"mac": "⌘ + }"}
        })).unwrap();
    }).unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let handle = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut panel = VisualTestContext::from_window(handle, &app);
    panel.simulate_resize(size(px(820.), px(600.)));
    panel.update(|w, cx| {
        assert_eq!(w.viewport_size(), size(px(820.), px(600.)));
        w.render_frame(cx)
    });
    click(&mut panel, "settings-tab-shortcuts");
    let next = "shortcut-rerecord-next-tab";
    let prev = "shortcut-rerecord-prev-tab";
    let quick = "shortcut-rerecord-quick-switch";
    let extra = "shortcut-rerecord-quick-switch-0";
    for option in ["shortcuts-scheme-popover-option-2", "shortcuts-scheme-popover-option-1"] {
        scroll_click(&mut panel, "shortcuts-scheme");
        click(&mut panel, option);
        assert!(panel.debug_bounds("shortcut-reset-next-tab").is_some());
        for id in [next, prev, quick, extra, "shortcut-rerecord-copy"] {
            assert!(panel.debug_bounds(id).is_none(), "unexpected {id}");
        }
    }
    app.quit();
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn mac_shortcut_conflicts_are_read_only_until_rerecorded_or_reset() {
    use super::ui_test_support::scroll_click;
    const PHASE: &str = "NETCATTY_TEST_SHORTCUT_PHASE";
    let Ok(phase) = std::env::var(PHASE) else {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("settings.json");
        let mut written = None;
        for phase in ["edit", "reopen"] {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "shell::tab_menu_shortcut_tests::mac_shortcut_conflicts_are_read_only_until_rerecorded_or_reset"])
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", root.path())
                .env("CFFIXED_USER_HOME", root.path())
                .env("TMPDIR", root.path())
                .env(PHASE, phase)
                .output().unwrap();
            assert!(result.status.success(), "{phase}: {result:?}");
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            let bytes = std::fs::read(&file).unwrap();
            if let Some(expected) = written {
                assert_eq!(bytes, expected);
            }
            written = Some(bytes);
        }
        return;
    };
    let root = std::env::var_os("HOME").unwrap();
    let root = std::path::Path::new(&root);
    let open = || SettingsRuntime::open_in_dir(root.into()).unwrap();
    if phase == "edit" {
        assert!(!root.join("settings.json").exists());
        open().update_settings(|settings| {
            settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
                "next-tab": {"mac": "⌘ + Shift + [", "pc": "Ctrl + F9"},
                "prev-tab": {"mac": "⌘ + Shift + ]"},
                "quick-switch": {"mac": "⌘ + {", "extra": [{"mac": "⌘ + }"}]},
                "copy": {"mac": "⌘ + Shift + {", "pc": "Ctrl + F9"},
                "paste": {"mac": "⌘ + Shift + }"},
                "sftp-rename": {"mac": "⌘ + }"}
            })).unwrap();
        }).unwrap();
    }
    let (app, shell, mut ui) = window(root);
    let read = || std::fs::read(root.join("settings.json")).unwrap();
    let before = read();
    let handle = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut panel = VisualTestContext::from_window(handle, &app);
    panel.simulate_resize(size(px(820.), px(600.)));
    panel.update(|w, cx| {
        assert_eq!(w.viewport_size(), size(px(820.), px(600.)));
        w.render_frame(cx)
    });
    click(&mut panel, "settings-tab-shortcuts");
    let next = "shortcut-rerecord-next-tab";
    let prev = "shortcut-rerecord-prev-tab";
    let quick = "shortcut-rerecord-quick-switch";
    let extra = "shortcut-rerecord-quick-switch-0";
    if phase == "edit" {
        for id in [next, prev, quick, extra] {
            assert!(panel.debug_bounds(id).is_some(), "missing {id}");
        }
        assert!(panel.debug_bounds("shortcut-rerecord-copy").is_none());
        assert!(panel.debug_bounds("shortcut-rerecord-paste").is_none());
        assert!(panel.debug_bounds("shortcut-rerecord-sftp-rename").is_none());
        assert_eq!(before, read());
        scroll_click(&mut panel, "shortcuts-scheme");
        click(&mut panel, "shortcuts-scheme-popover-option-2");
        assert!(panel.debug_bounds(next).is_none() && panel.debug_bounds(quick).is_none());
        scroll_click(&mut panel, "shortcuts-scheme");
        click(&mut panel, "shortcuts-scheme-popover-option-1");
        scroll_click(&mut panel, next);
        panel.simulate_keystrokes("cmd-f8");
        panel.update(|w, cx| w.render_frame(cx));
        assert!(panel.debug_bounds(next).is_none() && panel.debug_bounds(quick).is_none());
        assert!(panel.debug_bounds(prev).is_some() && panel.debug_bounds(extra).is_some());
        scroll_click(&mut panel, "shortcut-reset-prev-tab");
    }
    assert!(panel.debug_bounds("shortcut-reset-prev-tab").is_some());
    for id in [next, prev, quick, extra] {
        assert!(panel.debug_bounds(id).is_none(), "stale conflict: {id}");
    }
    let runtime = open();
    let saved = &runtime.settings().custom_key_bindings;
    assert_eq!(saved["next-tab"].mac.as_deref(), Some("⌘ + F8"));
    assert_eq!(saved["next-tab"].pc.as_deref(), Some("Ctrl + F9"));
    assert_eq!(saved["quick-switch"].extra[0].mac.as_deref(), Some("⌘ + }"));
    assert!(!saved.contains_key("prev-tab"));
    for (key, expected) in [("cmd-f8", "next-tab"), ("cmd-{", "quick-switch"), ("cmd-}", "quick-switch")] {
        let event = Keystroke::parse(key).unwrap();
        let action = crate::chrome::settings::active_shortcut_for_keystroke(Some(runtime.settings()), &event);
        assert_eq!(action.map(|(id, _)| id), Some(expected));
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn tab_menu_shortcuts_follow_target_placement_and_current_scheme() {
    const WORKSPACE: &str = "workspace-tab-shortcut-workspace";
    const SESSION: &str = "work-tab-shortcut-session";
    const EDITOR: &str = "editor-top-tab-shortcut-editor";
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for id in ["shortcut-session", "shortcut-workspace"] {
                s.tabs.push(WorkTabItem {
                    id: id.into(),
                    title: id.into(),
                    kind: WorkTabKind::Local,
                    distro: None,
                    host_id: None,
                    address: None,
                    status: SessionStatus::Disconnected,
                });
            }
            s.workspace_tab_ids.insert("shortcut-workspace".into());
            s.editor_state.open_file(
                "fixture.txt".into(),
                "/fixture.txt".into(),
                "local".into(),
                String::new(),
            );
            s.editor_state.tabs[0].id = "shortcut-editor".into();
            s.editor_state.active_tab_id = Some("shortcut-editor".into());
            s.select_tab("shortcut-workspace".into(), w, cx);
        })
    });
    let hints = |ui: &mut VisualTestContext, target, add: Option<&str>, close: Option<&str>| {
        menu(ui, target);
        assert!(ui.debug_bounds("tab-ctx-close").is_some());
        for (which, expected) in [
            ("tab-ctx-add-session-shortcut", add),
            ("tab-ctx-close-shortcut", close),
        ] {
            assert_eq!(
                ui.debug_bounds(which).is_some(),
                expected.is_some(),
                "{target}: {which}"
            );
            if let Some(expected) = expected {
                ui.update(|w, _| {
                    assert_eq!(w.find(which).value(), Some(expected), "{target}: {which}")
                });
            }
        }
        ui.simulate_click(point(px(20.), px(620.)), Modifiers::default());
        ui.update(|w, cx| w.render_frame(cx));
    };
    let configure = |ui: &mut VisualTestContext, scheme: &str, overrides| {
        let mut settings = AppSettings::default();
        settings.extras.insert("hotkeyScheme".into(), scheme.into());
        settings.custom_key_bindings = serde_json::from_value(overrides).unwrap();
        ui.update(|w, cx| {
            crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
            w.render_frame(cx);
        });
    };
    configure(&mut ui, "pc", serde_json::json!({}));
    hints(&mut ui, WORKSPACE, Some("Ctrl+Shift+N"), Some("Ctrl+W"));
    hints(&mut ui, SESSION, None, None);
    // The active tab can change while the original menu remains mounted.
    menu(&mut ui, WORKSPACE);
    for (active, visible) in [("shortcut-session", false), ("shortcut-workspace", true)] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(active.into());
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("tab-ctx-add-session").is_some());
        for hint in ["tab-ctx-add-session-shortcut", "tab-ctx-close-shortcut"] {
            assert_eq!(ui.debug_bounds(hint).is_some(), visible, "{active}: {hint}");
        }
    }
    ui.simulate_click(point(px(20.), px(620.)), Modifiers::default());
    hints(&mut ui, EDITOR, None, None);
    click(&mut ui, SESSION);
    hints(&mut ui, SESSION, Some("Ctrl+Shift+N"), Some("Ctrl+W"));
    hints(&mut ui, WORKSPACE, None, None);
    click(&mut ui, EDITOR);
    hints(&mut ui, EDITOR, None, Some("Ctrl+W"));
    menu(&mut ui, EDITOR);
    assert!(ui.debug_bounds("tab-ctx-close-shortcut").is_some());
    assert!(ui.debug_bounds("tab-ctx-editor-reload").is_some());
    // A detached editor can still be marked active as its separate window gains focus.
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.editor_state.tabs[0].placement = crate::chrome::editor::EditorTabPlacement::Window;
            cx.notify();
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("tab-ctx-editor-window").is_some());
    assert!(ui.debug_bounds("tab-ctx-editor-reload").is_none());
    assert!(ui.debug_bounds("tab-ctx-close-shortcut").is_none());
    ui.simulate_click(point(px(20.), px(620.)), Modifiers::default());
    hints(&mut ui, EDITOR, None, None);
    click(&mut ui, WORKSPACE);
    configure(&mut ui, "mac", serde_json::json!({}));
    hints(&mut ui, WORKSPACE, Some("⇧⌘N"), Some("⌘W"));
    let overrides = serde_json::json!({
        "add-session-to-workspace":{"pc":"Shift + Ctrl + Y","mac":"⌘ + Ctrl + Alt + Y"},
        "close-tab":{"pc":"Disabled","mac":"Disabled","extra":[{"pc":"Ctrl + F4","mac":"⌘ + ⌥ + Z"},{"pc":"F9","mac":"F10"}]}
    });
    configure(&mut ui, "pc", overrides.clone());
    hints(&mut ui, WORKSPACE, Some("Shift+Ctrl+Y"), Some("Ctrl+F4"));
    configure(&mut ui, "mac", overrides.clone());
    hints(&mut ui, WORKSPACE, Some("⌃⌥⌘Y"), Some("⌥⌘Z"));
    configure(&mut ui, "disabled", overrides);
    hints(&mut ui, WORKSPACE, None, None);
    configure(
        &mut ui,
        "pc",
        serde_json::json!({"add-session-to-workspace":{"pc":"Disabled"},"copy":{"pc":"Ctrl + W"}}),
    );
    hints(&mut ui, WORKSPACE, None, None);
}

#[::core::prelude::v1::test]
fn set01_all_twelve_configurable_app_and_tab_shortcuts_respect_rebinds_and_disabled_scheme() {
    let root = tempfile::tempdir().unwrap();
    // Exercise real PID-based close checks with a predictable foreground
    // program that does not load the user's shell profile or spawn children.
    let mut runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    runtime.update_settings(|s| {
        s.terminal_settings.local_start_dir = root.path().to_string_lossy().into_owned();
        #[cfg(unix)]
        {
            s.terminal_settings.local_shell = "/bin/cat".into();
            s.terminal_settings.local_shell_args = vec!["-u".into()];
        }
        #[cfg(windows)]
        {
            s.terminal_settings.local_shell = "cmd.exe".into();
            s.terminal_settings.local_shell_args = vec!["/D".into(), "/Q".into()];
        }
    }).unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let settle_close = |ui: &mut VisualTestContext| {
        super::ui_test_support::wait(ui, "local process probe", |ui| {
            ui.read(|cx| !shell.read(cx).checking_busy_tabs)
        });
    };
    let mut configure = |ui: &mut VisualTestContext, scheme: &str, overrides| {
        runtime.update_settings(|settings| {
            settings.extras.insert("hotkeyScheme".into(), scheme.into());
            settings.custom_key_bindings = serde_json::from_value(overrides).unwrap();
        }).unwrap();
        ui.update(|w, cx| {
            crate::chrome::settings::font_zoom::publish(Some(runtime.settings()), cx);
            w.render_frame(cx);
        });
    };

    // 1. Default PC scheme: Ctrl+T opens local tab, Ctrl+W closes it, Ctrl+Shift+T reopens it.
    configure(&mut ui, "pc", serde_json::json!({}));
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 0);
    ui.simulate_keystrokes("ctrl-t");
    ui.run_until_parked();
    let opened_id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    assert!(opened_id.starts_with("tab-local-"), "Ctrl+T must open a local tab: {opened_id}");
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 1);

    #[cfg(unix)]
    super::ui_test_support::wait(&mut ui, "local test process started", |ui| {
        ui.read(|cx| {
            let controller = &shell.read(cx).workspace_controller;
            controller.focused_session_id(&opened_id, cx)
                .and_then(|sid| controller.sessions.local_shell_pid(&sid))
                .is_some()
        })
    });
    let bound = |ui: &mut VisualTestContext, chord: &'static str| {
        let key = Keystroke::parse(chord).unwrap();
        ui.read(|cx| cx.global::<netcatty_terminal::input::font_zoom::Bindings>().application_action(&key))
    };
    assert_eq!(bound(&mut ui, "ctrl-w"), Some("close-tab"));
    assert_ne!(bound(&mut ui, "cmd-w"), Some("close-tab"));
    ui.simulate_keystrokes("ctrl-w");
    settle_close(&mut ui);
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 0, "Ctrl+W must close the active tab in the PC scheme");

    ui.simulate_keystrokes("ctrl-shift-t");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 1, "Ctrl+Shift+T must reopen closed tab");

    // 2. Toggle side panel, host tree, snippets (side panel on terminal tab), broadcast (2 standalone tabs), opacity.
    let before_panel = ui.read(|cx| shell.read(cx).side_panel_state.open);
    ui.simulate_keystrokes("ctrl-\\");
    ui.run_until_parked();
    assert_ne!(ui.read(|cx| shell.read(cx).side_panel_state.open), before_panel, "toggle-side-panel must flip side_panel_state.open");

    let before_tree = ui.read(|cx| shell.read(cx).sidebar_open);
    ui.simulate_keystrokes("ctrl-shift-b");
    ui.run_until_parked();
    assert_ne!(ui.read(|cx| shell.read(cx).sidebar_open), before_tree, "toggle-host-tree must flip sidebar_open");

    ui.simulate_keystrokes("ctrl-shift-u");
    ui.run_until_parked();
    let translucent = ui.read(|cx| shell.read(cx).appearance.read(cx).window_opacity);
    assert!(translucent < 0.99, "toggle-opacity from 1.0 must switch to translucent ({translucent})");
    ui.simulate_keystrokes("ctrl-shift-u");
    ui.run_until_parked();
    let opaque = ui.read(|cx| shell.read(cx).appearance.read(cx).window_opacity);
    assert!((opaque - 1.0).abs() < 1e-4, "toggle-opacity again must restore 1.0 ({opaque})");

    // Open a 2nd local tab so standalone global broadcast is eligible, then toggle broadcast.
    ui.simulate_keystrokes("ctrl-t");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), 2);
    ui.simulate_keystrokes("ctrl-b");
    ui.run_until_parked();

    // 3. Navigation shortcuts: open-sftp, port-forwarding, snippets (from Vault), custom-rebound open-hosts & open-local.
    ui.simulate_keystrokes("ctrl-shift-o");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), SFTP_TAB_ID);

    ui.simulate_keystrokes("ctrl-p");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), VAULT_TAB_ID);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_nav_section), VaultNavSection::PortForwarding);

    ui.simulate_keystrokes("ctrl-shift-s");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), VAULT_TAB_ID);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_nav_section), VaultNavSection::Scripts);

    // Custom rebinds for open-hosts and open-local (both disabled by default in PC scheme)
    configure(
        &mut ui,
        "pc",
        serde_json::json!({
            "open-hosts": {"pc": "Ctrl + Shift + H"},
            "open-local": {"pc": "Ctrl + Shift + L"},
            "close-tab": {"pc": "Ctrl + F4"}
        }),
    );
    // AppHandlers.openHosts only activates Vault. Unlike port-forwarding and
    // snippets it leaves the section alone, including when Vault is already active.
    ui.simulate_keystrokes("ctrl-shift-h");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).vault_nav_section), VaultNavSection::Scripts);
    ui.simulate_keystrokes("ctrl-shift-o");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), SFTP_TAB_ID);
    ui.simulate_keystrokes("ctrl-shift-h");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), VAULT_TAB_ID);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_nav_section), VaultNavSection::Scripts);

    let tabs_before_local = ui.read(|cx| shell.read(cx).tabs.len());
    ui.simulate_keystrokes("ctrl-shift-l");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_before_local + 1, "rebound open-local must open a local tab");

    // Old default Ctrl+W must no longer close; rebound Ctrl+F4 must close.
    ui.simulate_keystrokes("ctrl-w");
    settle_close(&mut ui);
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_before_local + 1, "overridden Ctrl+W must not fire");
    ui.simulate_keystrokes("ctrl-f4");
    settle_close(&mut ui);
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_before_local, "rebound close-tab Ctrl+F4 must close tab");

    // Scheme selection is independent of the platform running the test.
    configure(&mut ui, "mac", serde_json::json!({}));
    assert_eq!(bound(&mut ui, "cmd-w"), Some("close-tab"));
    assert_ne!(bound(&mut ui, "ctrl-w"), Some("close-tab"));
    ui.simulate_keystrokes("cmd-t");
    ui.run_until_parked();
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_before_local + 1);
    ui.simulate_keystrokes("cmd-w");
    settle_close(&mut ui);
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_before_local);

    // 4. Disabled scheme suppresses all 12 shortcuts including new-tab / close-tab / reopen-closed-tab / open-sftp.
    configure(&mut ui, "disabled", serde_json::json!({}));
    assert_eq!(bound(&mut ui, "cmd-w"), None);
    assert_eq!(bound(&mut ui, "ctrl-w"), None);
    let tabs_snapshot = ui.read(|cx| shell.read(cx).tabs.len());
    let active_snapshot = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    for chord in ["ctrl-t", "ctrl-w", "ctrl-shift-t", "ctrl-shift-o", "ctrl-p", "ctrl-shift-u"] {
        ui.simulate_keystrokes(chord);
        ui.run_until_parked();
    }
    assert_eq!(ui.read(|cx| shell.read(cx).tabs.len()), tabs_snapshot, "disabled scheme must suppress tab shortcuts");
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), active_snapshot, "disabled scheme must suppress nav shortcuts");
    app.quit();
}

#[::core::prelude::v1::test]
fn tab_numbers_return_from_vault_and_sftp_without_refocusing_a_control() {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    runtime.update_settings(|s| {
        s.extras.insert("hotkeyScheme".into(), "mac".into());
        s.terminal_settings.local_start_dir = root.path().to_string_lossy().into_owned();
        #[cfg(unix)]
        { s.terminal_settings.local_shell = "/bin/cat".into(); }
    }).unwrap();
    let (app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let active = |ui: &mut VisualTestContext| ui.read(|cx| shell.read(cx).active_tab_id.clone());
    ui.simulate_keystrokes("cmd-t");
    ui.run_until_parked();
    let terminal = active(&mut ui);
    assert!(terminal.starts_with("tab-local-"));
    ui.simulate_keystrokes("cmd-3");
    ui.run_until_parked();
    for (key, selector, page) in [
        ("cmd-1", "root-tab-vault", VAULT_TAB_ID),
        ("cmd-2", "root-tab-sftp", SFTP_TAB_ID),
    ] {
        for by_click in [false, true] {
            if by_click { click(&mut ui, selector); } else { ui.simulate_keystrokes(key); }
            ui.run_until_parked();
            assert_eq!(active(&mut ui), page);
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_keystrokes("cmd-3");
            ui.run_until_parked();
            assert_eq!(active(&mut ui), terminal, "return from {page}, click={by_click}");
            ui.update(|w, cx| {
                let ws = shell.read(cx).workspace_controller.get_workspace(&terminal).unwrap();
                assert!(ws.read(cx).target_pane().unwrap().read(cx).focus_handle.is_focused(w));
            });
        }
    }
    ui.simulate_keystrokes("cmd-j");
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).quick_switcher_open));
    ui.simulate_keystrokes("cmd-1");
    ui.run_until_parked();
    assert_eq!(active(&mut ui), terminal);
    app.quit();
}

#[::core::prelude::v1::test]
fn tab_numbers_follow_secondary_chords_after_reopen_but_badges_use_the_primary() {
    use crate::chrome::top_tabs::shortcuts::NumberShortcuts;
    use crate::runtime::settings_runtime::SettingsRuntime;
    let root = tempfile::tempdir().unwrap();
    let mut runtime = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    runtime.update_settings(|s| {
        s.show_tab_number_badges = true;
        s.extras.insert("hotkeyScheme".into(),"pc".into());
        s.custom_key_bindings = serde_json::from_value(serde_json::json!({
            "switch-tab-1-9":{"pc":"Alt + [1...9]","mac":"Disabled",
                "extra":[{"pc":"Ctrl + Shift + [1...9]","mac":"⌘ + [1...9]"}]}
        })).unwrap();
    }).unwrap();
    let (_app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let active = |u:&mut VisualTestContext| u.read(|cx|shell.read(cx).active_tab_id.clone());
    let check = |u:&mut VisualTestContext, keystroke:&'static str| {
        u.read(|cx| {
            let key=Keystroke::parse(keystroke).unwrap();
            let prefs=cx.global::<NumberShortcuts>();
            (prefs.slot(&key), prefs.show_badges(key.modifiers))
        })
    };
    assert_eq!(check(&mut ui,"alt-2"),(Some(2),true));
    assert_eq!(check(&mut ui,"ctrl-shift-2"),(Some(2),false));
    assert_eq!(check(&mut ui,"ctrl-shift-@"),(Some(2),false));
    assert_eq!(check(&mut ui,"ctrl-2"),(None,false));
    ui.simulate_keystrokes("ctrl-shift-2");
    ui.run_until_parked();
    assert_eq!(active(&mut ui), SFTP_TAB_ID);
    ui.simulate_keystrokes("alt-1");
    ui.run_until_parked();
    assert_eq!(active(&mut ui), VAULT_TAB_ID);
    for (scheme, slot) in [("mac", Some(2)),("disabled",None)] {
        runtime.update_settings(|s| { s.extras.insert("hotkeyScheme".into(),scheme.into()); }).unwrap();
        ui.update(|_, cx| crate::chrome::settings::font_zoom::publish(Some(runtime.settings()),cx));
        assert_eq!(check(&mut ui,"cmd-2"),(slot,false));
        assert_eq!(check(&mut ui,"ctrl-shift-2"),(None,false));
    }
}
