use super::*;

#[::core::prelude::v1::test]
fn settings_system_sync_search_visible_targets_offline() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = crate::shell::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    let jump = |ui: &mut VisualTestContext, query: &'static str, target: &'static str| {
        click(ui, "settings-search-open");
        ui.simulate_input(query);
        let hit = Box::leak(format!("settings-search-hit-{target}").into_boxed_str());
        wait(ui, query, |ui| ui.debug_bounds(hit).is_some());
        click(ui, hit);
        wait(ui, target, |ui| {
            ui.debug_bounds(target)
                .zip(ui.debug_bounds("settings-scroll-pane"))
                .is_some_and(|(row, pane)| {
                    row.top() >= pane.top() && row.top() < pane.bottom() && row.size.height > px(0.)
                })
        });
        assert_eq!(
            ui.read(|cx| view.read(cx).highlighted_anchor_id),
            Some(target)
        );
    };
    for (query, target) in [
        ("Software Update", "system-update"),
        ("Credential Protection", "system-credentials"),
        ("Temporary Files", "system-temp-directory"),
        ("Crash Logs", "system-crash-logs"),
        (
            "Auto-record remote desktop sessions",
            "system-remote-desktop-recordings-auto",
        ),
        (
            "Recording frame rate",
            "system-remote-desktop-recordings-fps",
        ),
        (
            "Include RDP audio",
            "system-remote-desktop-recordings-audio",
        ),
        (
            "Maximum storage cap",
            "system-remote-desktop-recordings-max-mb",
        ),
        (
            "Retention period",
            "system-remote-desktop-recordings-retention",
        ),
        ("Handle jms:// links", "system-jms-deep-link"),
        ("Enable SSH debug logs", "system-ssh-debug-logs"),
    ] {
        jump(&mut ui, query, target);
    }
    let enabled = || {
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .ssh_debug_enabled()
    };
    assert!(!enabled());
    click(&mut ui, "sys-ssh-debug");
    assert!(enabled());
    wait(&mut ui, "loaded SSH log details", |ui| {
        ui.read(|cx| view.read(cx).state.ssh_debug_log_size.is_some())
    });
    click(&mut ui, "sys-ssh-log-refresh");
    wait(&mut ui, "refreshed SSH log details", |ui| {
        ui.read(|cx| view.read(cx).state.ssh_debug_log_size.is_some())
    });
    click(&mut ui, "sys-ssh-debug");
    assert!(!enabled());
    let check_sync = |ui: &mut VisualTestContext, unlocked| {
        jump(ui, "Cloud Providers", "sync-providers");
        jump(ui, "Local Backup History", "sync-local-backups");
        jump(ui, "Clear Local Data", "sync-clear-local");
        assert_eq!(
            ui.read(|cx| view.read(cx).state.sync_master_key_unlocked),
            unlocked
        );
        assert!(!ui.read(|cx| view.read(cx).state.sync_backup_history_open));
    };
    ui.simulate_resize(gpui_kit::size(px(1070.), px(940.)));
    check_sync(&mut ui, false);
    // Unlock the isolated test vault through the real gate. A synthetic flag
    // alone is reset on the next refresh from SyncRuntime.
    click(&mut ui, "sync-setup-start");
    wait(&mut ui, "setup form replaces welcome", |ui| {
        ui.debug_bounds("sync-master-ack-box").is_some() && ui.debug_bounds("sync-backups-toggle").is_none()
    });
    jump(&mut ui, "Local Backup History", "sync-local-backups");
    assert!(ui.debug_bounds("sync-backups-toggle").is_some());
    assert!(ui.debug_bounds("sync-master-ack-box").is_none());
    click(&mut ui, "sync-setup-start");
    wait(&mut ui, "setup form", |ui| {
        ui.debug_bounds("sync-master-ack-box").is_some()
    });
    ui.update(|w, cx| {
        for key in [
            "settings.sync.master_key",
            "settings.sync.master_key_confirm",
        ] {
            UiInputRegistry::set_value(key, "isolated test fixture", w, cx);
        }
        w.render_frame(cx);
    });
    click(&mut ui, "sync-master-ack-box");
    click(&mut ui, "sync-toggle-master-key");
    wait(&mut ui, "unlocked", |ui| {
        ui.debug_bounds("sync-change-master-key").is_some()
    });
    check_sync(&mut ui, true);
    ui.update(|_, cx| view.update(cx, |v, cx| v.lock_master_key(cx)));
    wait(&mut ui, "locked", |ui| {
        ui.debug_bounds("sync-toggle-master-key").is_some()
    });
    check_sync(&mut ui, false);
    app.quit();
}

#[::core::prelude::v1::test]
fn local_reset_dialog_cancel_confirm_and_refresh_offline() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = crate::shell::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(970.), px(540.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    use crate::runtime::vault_runtime::VaultRuntime;
    use crate::shell::ui_test_support::scroll_click;
    let read = || {
        VaultRuntime::open_in_dir(root.path().into(), true)
            .unwrap()
            .payload()
            .custom_groups
            .clone()
    };
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut initial = vault.payload().clone();
    initial.custom_groups = vec!["local only".into()];
    initial.known_hosts = serde_json::from_value(serde_json::json!([{
        "id": "fixture", "hostname": "bastion.example.com","port":22,"keyType":"ssh-ed25519",
        "publicKey":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl",
        "discoveredAt":1000
    }])).unwrap();
    vault.replace_payload(initial).unwrap();
    use netcatty_transport::ssh::HostKeyStore;
    main.update(|_, cx| {
        cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(
            root.path().into(),
        ));
    });
    let trusted = |ui: &VisualTestContext| {
        ui.read(|cx| {
            let s = shell.read(cx);
            (
                s.trusted_host_keys.records_for_reuse().len(),
                s.vault_subpages.known_hosts.ssh_hosts.len(),
            )
        })
    };
    assert_eq!(trusted(&ui), (1, 1));
    ui.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.sync_runtime
                .try_lock()
                .unwrap()
                .unlock_master_key("local test password")
                .unwrap();
            v.capture_search_target("sync-clear-local", w, cx);
        })
    });
    wait(&mut ui, "reset available", |ui| {
        ui.debug_bounds("sync-reset-open").is_some()
    });
    for dismiss in ["escape", "cancel", "confirm"] {
        scroll_click(&mut ui, "sync-reset-open");
        wait(&mut ui, "confirm visible", |ui| {
            ui.debug_bounds("sync-reset-confirm").is_some()
        });
        assert_eq!(read(), ["local only"]);
        match dismiss {
            "escape" => ui.simulate_keystrokes("escape"),
            "cancel" => click(&mut ui, "sync-reset-cancel"),
            _ => click(&mut ui, "sync-reset-confirm"),
        }
        wait(&mut ui, "dialog dismissed", |ui| {
            ui.debug_bounds("sync-reset-confirm").is_none()
        });
    }
    assert!(read().is_empty());
    assert_eq!(trusted(&ui), (0, 0));
    ui.read(|cx| {
        let v = view.read(cx);
        assert!(v.state.sync_master_key_unlocked);
        assert!(
            v.vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .custom_groups
                .is_empty()
        );
        assert!(
            shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .custom_groups
                .is_empty()
        );
    });
}

#[::core::prelude::v1::test]
fn settings_folder_actions_and_download_insets_at_two_widths() {
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    for (locale, width) in [("en", 980.), ("zh-CN", 800.)] {
        ui.simulate_resize(gpui_kit::size(px(width), px(720.)));
        ui.update(|w, cx| {
            cx.set_global(crate::chrome::i18n::Messages::for_locale(locale));
            w.render_frame(cx);
        });
        scroll_click(&mut ui, "settings-tab-system");
        wait(&mut ui, "folder controls", |ui| {
            ui.debug_bounds("sys-temp-change").is_some()
        });
        for (group, action, folder) in [
            ("sys-crash-card", "sys-crash-logs-clear", "sys-crash-logs-open-dir"),
            ("sys-temp-card", "sys-temp-change", "sys-temp-open-folder"),
        ] {
            let outer = ui.debug_bounds(group).unwrap();
            let button = ui.debug_bounds(action).unwrap();
            let open = ui.debug_bounds(folder).unwrap();
            assert!(outer.contains(&button.center()) && outer.contains(&open.center()));
            assert!(button.right() <= open.left(), "{locale} {group}: {button:?}, {open:?}");
        }
        scroll_click(&mut ui, "settings-tab-file-associations");
        wait(&mut ui, "download controls", |ui| {
            ui.debug_bounds("sftp-download-dir-browse").is_some()
        });
        let row = ui.debug_bounds("sftp-download-content").unwrap();
        let browse = ui.debug_bounds("sftp-download-dir-browse").unwrap();
        assert!(row.bottom() - browse.bottom() >= px(12.), "{locale}: {row:?} {browse:?}");
        assert!(browse.right() <= row.right());
    }
}

#[::core::prelude::v1::test]
fn settings_css_guide_stays_in_view_and_restores_focus() {
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(800.), px(560.)));
    scroll_click(&mut ui, "settings-tab-appearance");
    scroll_click(&mut ui, "appearance-css-help");
    wait(&mut ui, "CSS guide", |ui| ui.debug_bounds("appearance-css-guide").is_some());
    let guide = ui.debug_bounds("appearance-css-guide").unwrap();
    assert!(guide.size.width <= px(601.) && guide.size.height <= px(449.), "{guide:?}");
    let before = ui.debug_bounds("appearance-css-help").unwrap();
    ui.simulate_event(ScrollEvent {
        position: guide.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
        ..Default::default()
    });
    ui.simulate_keystrokes("tab escape");
    wait(&mut ui, "dismiss CSS guide", |ui| ui.debug_bounds("appearance-css-guide").is_none());
    assert_eq!(ui.debug_bounds("appearance-css-help").unwrap(), before);
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "reopen CSS guide", |ui| ui.debug_bounds("appearance-css-guide").is_some());
    ui.simulate_keystrokes("space");
    wait(&mut ui, "close CSS guide", |ui| ui.debug_bounds("appearance-css-guide").is_none());
}

#[::core::prelude::v1::test]
fn settings_extra_shortcut_recording_expands_beyond_the_add_icon() {
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(800.), px(580.)));
    scroll_click(&mut ui, "settings-tab-shortcuts");
    scroll_click(&mut ui, "shortcuts-scheme");
    click(&mut ui, "shortcuts-scheme-popover-option-2");
    let add = "shortcut-add-search-terminal";
    scroll_click(&mut ui, add);
    wait(&mut ui, "recording label", |ui| {
        ui.debug_bounds(add).is_some_and(|b| b.size.width > px(40.))
    });
    let button = ui.debug_bounds(add).unwrap();
    assert!(button.right() <= ui.debug_bounds("shortcut-reset-search-terminal").unwrap().left());
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "restored add icon", |ui| {
        ui.debug_bounds(add).is_some_and(|b| b.size.width == px(20.))
    });
}

#[::core::prelude::v1::test]
fn settings_temp_path_cancel_preserves_draft_and_invalid_path_shows_inline() {
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    use crate::ui_bridge::UiInputRegistry;
    const FIELD: &str = "settings.system.tempDirManual";
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut ui, "settings-tab-system");
    let current = ui.update(|w, cx| {
        let original = UiInputRegistry::value(w.window_handle().window_id(), FIELD, cx);
        UiInputRegistry::set_value(FIELD, "relative/folder", w, cx);
        original
    });
    scroll_click(&mut ui, "sys-temp-change");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        None
    });
    ui.run_until_parked();
    let read = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), FIELD, cx))
    };
    assert_eq!(read(&mut ui), "relative/folder");
    scroll_click(&mut ui, "sys-temp-apply");
    wait(&mut ui, "invalid path", |ui| ui.debug_bounds("sys-temp-path-error").is_some());
    ui.update(|w, cx| UiInputRegistry::set_value(FIELD, "", w, cx));
    wait(&mut ui, "cleared path", |ui| ui.debug_bounds("sys-temp-path-error").is_none());
    scroll_click(&mut ui, "sys-temp-apply");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sys-temp-path-error").is_none());
    scroll_click(&mut ui, "sys-temp-refresh");
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(read(&mut ui), current);
}

#[::core::prelude::v1::test]
fn settings_notes_font_search_reset_and_size_sliders() {
    use crate::shell::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = crate::shell::ui_test_support::offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(800.), px(580.)));
    scroll_click(&mut ui, "settings-tab-appearance");
    scroll_click(&mut ui, "appearance-notes-font-trigger");
    ui.simulate_input("Fira Code");
    wait(&mut ui, "filtered notes font", |ui| {
        ui.debug_bounds("appearance-notes-font-opt-0").is_some()
            && ui.debug_bounds("appearance-notes-font-opt-1").is_none()
    });
    click(&mut ui, "appearance-notes-font-opt-0");
    assert_eq!(
        ui.read(|cx| view.read(cx).state.notes_font.clone()).as_deref(),
        Some("\"Fira Code\", monospace")
    );
    scroll_click(&mut ui, "appearance-notes-font-trigger");
    click(&mut ui, "appearance-notes-font-opt-0");
    assert!(ui.read(|cx| view.read(cx).state.notes_font.is_none()));
    scroll_click(&mut ui, "appearance-notes-font-size");
    scroll_click(&mut ui, "appearance-notes-code-font-size");
    assert_eq!(ui.read(|cx| {
        let s = &view.read(cx).state;
        (s.notes_font_size, s.notes_code_font_size)
    }), (17, 16));
}

#[::core::prelude::v1::test]
fn shortcut_recording_uses_current_scheme_and_resolved_primary() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    open().update_settings(|s| {
        s.show_tab_number_badges = true;
        s.extras.insert("hotkeyScheme".into(), "pc".into());
        s.custom_key_bindings = serde_json::from_value(serde_json::json!({
            "switch-tab-1-9": {"extra": [{"pc": "Alt + [1...9]"}]},
            "next-tab": {"pc": "Ctrl + [1...9]"},
            "move-focus": {"pc": "Disabled"}
        })).unwrap();
    }).unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut ui, "settings-tab-shortcuts");
    ui.read(|cx| {
        let prefs = cx.global::<crate::chrome::top_tabs::shortcuts::NumberShortcuts>();
        let ctrl = gpui_kit::Keystroke::parse("ctrl-2").unwrap();
        assert_eq!(prefs.slot(&ctrl), None);
        assert!(!prefs.show_badges(ctrl.modifiers));
        assert_eq!(prefs.slot(&gpui_kit::Keystroke::parse("alt-2").unwrap()), Some(2));
    });
    // Another action owns the default digit chord. Rebinding the shadowed row
    // must accept an ordinary key, as must an explicitly disabled arrow row.
    for (id, pill, add, key, label, special) in [
        ("switch-tab-1-9", "shortcut-pill-switch-tab-1-9", "shortcut-add-switch-tab-1-9", "alt-k", "Alt + K", false),
        ("move-focus", "shortcut-pill-move-focus", "shortcut-add-move-focus", "alt-b", "Alt + B", false),
        ("next-tab", "shortcut-pill-next-tab", "shortcut-add-next-tab", "alt-f", "Alt + [1...9]", true),
    ] {
        scroll_click(&mut ui, pill);
        assert_eq!(ui.debug_bounds(add).is_some(), !special);
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        assert_eq!(open().settings().custom_key_bindings[id].pc.as_deref(), Some(label), "{id}");
    }
    scroll_click(&mut ui, "shortcuts-scheme");
    click(&mut ui, "shortcuts-scheme-popover-option-1");
    scroll_click(&mut ui, "shortcut-pill-switch-tab-1-9");
    assert!(ui.debug_bounds("shortcut-add-switch-tab-1-9").is_none());
    ui.simulate_keystrokes("alt-k");
    ui.run_until_parked();
    let prefs = open();
    let saved = &prefs.settings().custom_key_bindings["switch-tab-1-9"];
    assert_eq!(saved.mac.as_deref(), Some("⌥ + [1...9]"));
    assert_eq!(saved.pc.as_deref(), Some("Alt + K"));
}

#[::core::prelude::v1::test]
fn shortcut_recording_sftp_shifted_symbols_match_file_pane_events() {
    use crate::chrome::settings::active_shortcut_for_keystroke;
    use crate::runtime::settings_runtime::SettingsRuntime;
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    use netcatty_terminal::input::shortcut_chord::shortcut_event;

    let root = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    open().update_settings(|s| {
        s.extras.insert("hotkeyScheme".into(), "pc".into());
    }).unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    scroll_click(&mut ui, "settings-tab-shortcuts");
    scroll_click(&mut ui, "shortcut-pill-sftp-refresh");
    ui.simulate_keystrokes("ctrl-shift-/");
    ui.run_until_parked();
    scroll_click(&mut ui, "shortcut-add-sftp-refresh");
    ui.simulate_keystrokes("ctrl-shift-;");
    ui.run_until_parked();

    let runtime = open();
    let prefs = runtime.settings();
    let saved = &prefs.custom_key_bindings["sftp-refresh"];
    assert_eq!(saved.pc.as_deref(), Some("Ctrl + Shift + ?"));
    assert_eq!(saved.extra[0].pc.as_deref(), Some("Ctrl + Shift + :"));
    // Platform backends may report the base key with Shift or the folded symbol.
    for key in ["ctrl-shift-/", "ctrl-?", "ctrl-shift-;", "ctrl-:"] {
        let raw = gpui_kit::Keystroke::parse(key).unwrap();
        let chord = shortcut_event(&raw, true);
        assert_eq!(
            active_shortcut_for_keystroke(Some(prefs), &chord).map(|(id, _)| id),
            Some("sftp-refresh"),
            "{key}"
        );
    }
}
