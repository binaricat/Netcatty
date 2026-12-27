use super::*;
use crate::shell::ui_test_support::scroll_click;

fn flags(ui: &mut VisualTestContext, keys: &str) {
    let modifiers = if keys.is_empty() {
        Modifiers::default()
    } else {
        Keystroke::parse_with_os(&format!("{keys}-a"), ui.read(|cx| cx.platform_info().os))
            .unwrap()
            .modifiers
    };
    ui.simulate_event(ModifiersChangedEvent {
        modifiers,
        capslock: Default::default(),
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn shortcut_recording_native_modifiers_switch_tabs_and_move_focus_between_live_panes() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let handle = ui.update(|w, cx| {
        mount_fixture(&shell, true, w, cx);
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut settings, "settings-tab-shortcuts");
    let scheme = |s: &mut VisualTestContext, id| {
        scroll_click(s, "shortcuts-scheme");
        click(s, id)
    };
    let read = || {
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .settings()
            .custom_key_bindings
            .clone()
    };
    scheme(&mut settings, "shortcuts-scheme-popover-option-2");
    scroll_click(&mut settings, "shortcut-pill-switch-tab-1-9");
    flags(&mut settings, "alt");
    flags(&mut settings, "");
    assert_eq!(
        read().get("switch-tab-1-9").and_then(|b| b.pc.as_deref()),
        Some("Alt + [1...9]")
    );
    scroll_click(&mut settings, "shortcut-reset-switch-tab-1-9");
    scroll_click(&mut settings, "shortcut-pill-switch-tab-1-9");
    flags(&mut settings, "ctrl");
    flags(&mut settings, "ctrl-alt");
    flags(&mut settings, "alt");
    assert!(!read().contains_key("switch-tab-1-9"));
    flags(&mut settings, "");
    assert_eq!(
        read().get("switch-tab-1-9").and_then(|b| b.pc.as_deref()),
        Some("Ctrl + Alt + [1...9]")
    );
    scroll_click(&mut settings, "shortcut-pill-move-focus");
    flags(&mut settings, "ctrl");
    flags(&mut settings, "ctrl-shift");
    flags(&mut settings, "shift");
    flags(&mut settings, "");
    assert_eq!(
        read()["move-focus"].pc.as_deref(),
        Some("Ctrl + Shift + arrows")
    );
    let focused = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .workspace_controller
                .get_workspace("tab-local-lab")
                .unwrap()
                .read(cx)
                .focused_session_id
                .clone()
        })
    };
    let press = |ui: &mut VisualTestContext, key: &'static str| {
        ui.update(|w, cx| {
            w.activate_window();
            w.render_frame(cx)
        });
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    press(&mut ui, "ctrl-shift-right");
    assert_eq!(focused(&mut ui), "sess-other");
    scheme(&mut settings, "shortcuts-scheme-popover-option-1");
    scroll_click(&mut settings, "shortcut-pill-move-focus");
    flags(&mut settings, "cmd");
    flags(&mut settings, "cmd-ctrl");
    flags(&mut settings, "ctrl");
    flags(&mut settings, "");
    let binding = read();
    assert_eq!(binding["move-focus"].mac.as_deref(), Some("⌘ + ⌃ + arrows"));
    assert_eq!(
        binding["move-focus"].pc.as_deref(),
        Some("Ctrl + Shift + arrows")
    );
    // The earlier PC shortcut started the 200 ms move-focus guard.
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(200));
    press(&mut ui, "cmd-ctrl-left");
    assert_eq!(focused(&mut ui), "sess-tab-local-lab");
    scroll_click(&mut settings, "shortcut-pill-move-focus");
    flags(&mut settings, "alt");
    settings.simulate_keystrokes("escape");
    flags(&mut settings, "");
    assert_eq!(read()["move-focus"].mac, binding["move-focus"].mac);
    scheme(&mut settings, "shortcuts-scheme-popover-option-2");
    press(&mut ui, "ctrl-alt-2");
    assert_eq!(
        ui.read(|cx| shell.read(cx).active_tab_id.clone()),
        SFTP_TAB_ID
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn shortcut_recording_live_terminal_search_shadows_default_then_keeps_extra_after_disable() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let (pane, handle) = ui.update(|w, cx| {
        let pane = mount_fixture(&shell, false, w, cx);
        let handle = shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        });
        (pane, handle)
    });
    let session = ui.read(|cx| pane.read(cx).session.clone());
    let sink = netcatty_terminal::RecordingByteSink::new();
    ui.update(|_, cx| session.update(cx, |s, _| s.replace_sink(sink.clone())));
    let mut settings = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut settings, "settings-tab-shortcuts");
    scroll_click(&mut settings, "shortcuts-scheme");
    click(&mut settings, "shortcuts-scheme-popover-option-2");
    let record = |settings: &mut VisualTestContext, id, key: &'static str| {
        scroll_click(settings, id);
        settings.simulate_keystrokes(key);
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
    };
    let press = |ui: &mut VisualTestContext, key: &'static str, expected| {
        ui.update(|w, cx| {
            w.activate_window();
            w.focus(&pane.read(cx).focus_handle.clone(), cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(
            ui.read(|cx| session.read(cx).search.open),
            expected,
            "{key}"
        );
        if expected {
            ui.simulate_keystrokes("escape");
            ui.run_until_parked();
            assert!(!ui.read(|cx| session.read(cx).search.open));
        }
    };
    scroll_click(&mut settings, "shortcut-pill-search-terminal");
    flags(&mut settings, "alt");
    flags(&mut settings, "");
    settings.simulate_keystrokes("ctrl-shift-k");
    settings.run_until_parked();
    press(&mut ui, "ctrl-shift-k", true);
    record(&mut settings, "shortcut-add-search-terminal", "ctrl-f8");
    press(&mut ui, "ctrl-f8", true);
    scroll_click(&mut settings, "shortcut-toggle-search-terminal");
    press(&mut ui, "ctrl-f8", true);
    press(&mut ui, "ctrl-f", false);
    scroll_click(&mut settings, "shortcut-reset-search-terminal");
    press(&mut ui, "ctrl-f", true);
    press(&mut ui, "ctrl-f8", true);
    scroll_click(&mut settings, "shortcut-remove-search-terminal-0");
    press(&mut ui, "ctrl-f8", false);
    scroll_click(&mut settings, "shortcuts-scheme");
    click(&mut settings, "shortcuts-scheme-popover-option-0");
    press(&mut ui, "ctrl-f", false);
    assert!(sink.written_utf8().contains('\u{6}'));
    app.quit();
}

#[::core::prelude::v1::test]
fn shortcut_recording_shifted_punctuation_is_portable_and_opens_live_search() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = ui_test_support::offline_window(root.path());
    let (pane, handle) = ui.update(|w, cx| {
        let pane = mount_fixture(&shell, false, w, cx);
        let handle = shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        });
        (pane, handle)
    });
    let session = ui.read(|cx| pane.read(cx).session.clone());
    let sink = netcatty_terminal::RecordingByteSink::new();
    ui.update(|_, cx| session.update(cx, |s, _| s.replace_sink(sink.clone())));
    let mut settings = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut settings, "settings-tab-shortcuts");
    for (option, modifiers, key, expected) in [
        ("shortcuts-scheme-popover-option-2", "ctrl-shift", "ctrl-?", "Ctrl + Shift + ?"),
        ("shortcuts-scheme-popover-option-1", "cmd-shift", "cmd-!", "⌘ + Shift + !"),
    ] {
        scroll_click(&mut settings, "shortcuts-scheme");
        click(&mut settings, option);
        scroll_click(&mut settings, "shortcut-pill-search-terminal");
        flags(&mut settings, modifiers);
        settings.simulate_keystrokes(key);
        flags(&mut settings, "");
        let runtime = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
        let binding = &runtime.settings().custom_key_bindings["search-terminal"];
        let saved = if modifiers == "ctrl-shift" { &binding.pc } else { &binding.mac };
        assert_eq!(saved.as_deref(), Some(expected));
        ui.update(|w, cx| {
            w.activate_window();
            w.focus(&pane.read(cx).focus_handle.clone(), cx);
            w.render_frame(cx);
        });
        // Finish window activation before simulating the platform flags.
        ui.run_until_parked();
        flags(&mut ui, modifiers);
        ui.update(|w, cx| {
            assert!(w.modifiers().shift, "Shift not held for {key}");
            assert!(pane.read(cx).focus_handle.is_focused(w), "lost terminal focus for {key}");
            let bindings = cx.global::<netcatty_terminal::input::font_zoom::Bindings>();
            let stroke = Keystroke::parse(key).unwrap();
            let chord = bindings.event_chord(&stroke, w.modifiers().shift);
            assert_eq!(bindings.application_action(&chord), Some("search-terminal"), "{key}");
        });
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        assert!(ui.read(|cx| session.read(cx).search.open), "{key}");
        flags(&mut ui, "");
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        assert!(!ui.read(|cx| session.read(cx).search.open));
        assert_eq!(sink.written_utf8(), "");
    }
    app.quit();
}
