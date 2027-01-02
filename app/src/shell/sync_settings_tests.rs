use super::ui_test_support::{click, window};
mod replica_review;
mod plugin_cloud;
#[cfg(target_os = "macos")]
mod electron_backups;
use super::*;
use gpui_kit::test::TestWindowExt;

fn credentials(ui: &mut VisualTestContext, password: &str, confirm: &str) {
    ui.update(|w, cx| {
        UiInputRegistry::set_value("settings.sync.master_key", password, w, cx);
        UiInputRegistry::set_value("settings.sync.master_key_confirm", confirm, w, cx);
        w.render_frame(cx);
    });
}

fn wait_for_control(ui: &mut VisualTestContext, id: &'static str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds(id).is_some() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "missing {id}");
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
}

/// Electron's dashboard has no lock control, so the settings UI renders none. Tests drive the
/// retained action on the view instead.
fn lock_master_key(ui: &mut VisualTestContext) {
    let handle = ui.update(|window, _| window.window_handle());
    let _ = ui.cx.update_window(handle, |root, _, cx| {
        let root = root.downcast::<gpui_kit::base::Root>().expect("settings window root");
        let view = root
            .read(cx)
            .view()
            .clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>()
            .expect("settings view");
        view.update(cx, |settings, cx| settings.lock_master_key(cx));
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn sync_settings_click_setup_lock_and_unlock_with_saved_verifier() {
    let root = std::env::temp_dir().join(format!("netcatty-sync-ui-{}", uuid::Uuid::new_v4()));
    let (app, shell, mut main) = window(&root);
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    assert!(settings.debug_bounds("sync-backups-toggle").is_none());
    credentials(&mut settings, "cancelled draft", "cancelled draft");
    click(&mut settings, "sync-setup-cancel");
    wait_for_control(&mut settings, "sync-backups-toggle");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    settings.update(|w, cx| {
        for key in ["settings.sync.master_key", "settings.sync.master_key_confirm"] {
            assert!(UiInputRegistry::value(w.window_handle().window_id(), key, cx).is_empty());
        }
    });
    credentials(&mut settings, "testing fixture password", "does not match");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    assert!(settings.debug_bounds("sync-change-master-key").is_none());
    credentials(
        &mut settings,
        "testing fixture password",
        "testing fixture password",
    );
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    let raw = std::fs::read_to_string(root.join("checkpoints/sync-runtime-state.json")).unwrap();
    assert!(raw.contains("verificationHash"));
    assert!(!raw.contains("testing fixture password"));
    lock_master_key(&mut settings);
    wait_for_control(&mut settings, "sync-toggle-master-key");
    assert!(settings.debug_bounds("sync-master-ack-box").is_none());
    credentials(&mut settings, "testing fixture password", "");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    click(&mut settings, "sync-change-master-key");
    wait_for_control(&mut settings, "sync-change-submit");
    settings.update(|w, cx| {
        for (key, val) in [
            ("current", "wrong old password"),
            ("new", "revised fixture password"),
            ("confirm", "revised fixture password"),
        ] {
            UiInputRegistry::set_value(&format!("settings.sync.rotate.{key}"), val, w, cx);
        }
    });
    click(&mut settings, "sync-change-submit");
    wait_for_control(&mut settings, "sync-change-error");
    let unchanged = std::fs::read(root.join("checkpoints/sync-runtime-state.json")).unwrap();
    assert_eq!(raw.as_bytes(), unchanged);
    settings.update(|w, cx| {
        UiInputRegistry::set_value(
            "settings.sync.rotate.current",
            "testing fixture password",
            w,
            cx,
        )
    });
    click(&mut settings, "sync-change-submit");
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while settings.debug_bounds("sync-change-submit").is_some() {
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        assert!(
            std::time::Instant::now() < limit,
            "change-key dialog did not close"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    lock_master_key(&mut settings);
    credentials(&mut settings, "revised fixture password", "");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    std::fs::remove_dir_all(root).unwrap();
}

fn wait_until_missing(ui: &mut VisualTestContext, id: &'static str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ui.debug_bounds(id).is_none() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "still present: {id}");
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
}

#[::core::prelude::v1::test]
fn offline_local_restore_from_history_row() {
    let root = tempfile::tempdir().unwrap();
    exercise_local_restore(root.path(), false);
}

#[::core::prelude::v1::test]
fn backup_refresh_across_windows_and_process_exit() {
    const PHASE: &str = "NETCATTY_TEST_BACKUP_REFRESH_PHASE";
    let Ok(phase) = std::env::var(PHASE) else {
        let sandbox = tempfile::tempdir().unwrap();
        for stage in ["restore", "read-restored", "clear", "read-cleared"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "shell::sync_settings_tests::backup_refresh_across_windows_and_process_exit", "--nocapture"])
                .current_dir(sandbox.path())
                .env(PHASE, stage)
                .output().unwrap();
            assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
                "{stage}: {output:?}");
        }
        return;
    };

    // Each writer owns a fresh vault. The next process opens it only after the writer exits.
    let sandbox = std::env::current_dir().unwrap();
    let name = match phase.as_str() {
        "restore" | "read-restored" => "restored",
        "clear" | "read-cleared" => "cleared",
        _ => panic!("unexpected backup test phase"),
    };
    let root = sandbox.join(name);
    if phase.starts_with("read-") {
        assert!(root.join("vault.json").is_file());
        let (app, shell, mut main) = super::ui_test_support::offline_window(&root);
        main.update(|_, cx| {
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
            assert_eq!(vault.find_domain_host("restore-target").unwrap().label, "original");
            assert_eq!(vault.list_local_backups().unwrap().len(), if name == "restored" { 3 } else { 0 });
        });
        app.quit();
    } else {
        std::fs::create_dir(&root).unwrap();
        exercise_local_restore(&root, phase == "clear");
    }
}

fn exercise_local_restore(root: &std::path::Path, clear: bool) {
    use super::ui_test_support::scroll_click;
    use netcatty_domain::models::Host;
    assert_eq!(root.read_dir().unwrap().count(), 0);
    let (app, shell, mut main) = super::ui_test_support::offline_window(root);
    let (handle, backup, vault) = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let host = |label: &str| Host {
                id: "restore-target".into(), label: label.into(), hostname: "offline.invalid".into(),
                ..Host::default()
            };
            vault.upsert_host(host("original")).unwrap();
            let backup = vault.create_local_backup("manual").unwrap().unwrap();
            vault.upsert_host(host("decoy")).unwrap();
            vault.create_local_backup("manual").unwrap().unwrap();
            vault.upsert_host(host("replacement")).unwrap();
            s.open_settings(w, cx);
            (s.settings_window(cx).unwrap(), backup, vault)
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let file = netcatty_domain::FileVaultStore::with_dir(root.to_owned()).vault_file_path();
    let read = || std::fs::read(&file).unwrap();
    let before = read();
    let count = vault.list_local_backups().unwrap().len();
    let peer = main.update(|_, cx| {
        let appearance = shell.read(cx).appearance.clone();
        let snapshot = vault.reopen().unwrap();
        let settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
        let (_, peer) = gpui_kit::open_window(Default::default(), cx, |w, cx| {
            cx.new(|cx| NetcattyShell::with_storage(appearance, Some(snapshot), Some(settings), w, cx))
        }).unwrap();
        assert_eq!(peer.read(cx).settings_window(cx).unwrap().window_id(), handle.window_id());
        assert_eq!(peer.read(cx).vault_runtime.as_ref().unwrap().find_domain_host("restore-target").unwrap().label, "replacement");
        peer
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-backups-toggle");
    wait_for_control(&mut ui, "sync-backup-row-1");
    assert!(ui.debug_bounds("sync-restore-1").is_none());
    let view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
    }).unwrap());
    ui.update(|_, cx| {
        let settings = view.read(cx);
        assert!(settings.sidepanel_controller.is_none());
        assert_eq!(settings.state.sync_backups[1].path, backup);
    });
    assert!(ui.debug_bounds("sync-backups-dialog").is_some());
    ui.simulate_keystrokes("escape");
    wait_until_missing(&mut ui, "sync-backups-dialog");
    assert!(ui.debug_bounds("sync-backups-refresh").is_none());
    click(&mut ui, "sync-setup-start");
    credentials(&mut ui, "offline restore fixture", "offline restore fixture");
    click(&mut ui, "sync-master-ack-box");
    click(&mut ui, "sync-toggle-master-key");
    wait_for_control(&mut ui, "sync-change-master-key");
    scroll_click(&mut ui, "sync-subtab-seg-status");
    use crate::chrome::settings::SyncSubTab;
    for (stroke, tab) in [
        ("right", SyncSubTab::Providers),
        ("pagedown", SyncSubTab::Status),
        ("pageup", SyncSubTab::Providers),
        ("left", SyncSubTab::Status),
    ] {
        ui.update(|w, cx| {
            w.press(stroke, cx);
            w.render_frame(cx);
            assert_eq!(view.read(cx).state.sync_sub_tab, tab, "{stroke}");
        });
    }
    for dismiss in ["enter", "escape", "space"] {
        scroll_click(&mut ui, "sync-restore-1");
        wait_for_control(&mut ui, "sync-restore-cancel");
        let check = |ui: &mut VisualTestContext, expected: &str| ui.update(|w, cx| {
            let controls = &view.read(cx).backup_controls;
            let target = match expected {
                "cancel" => &controls.restore_cancel,
                "apply" => &controls.restore_apply,
                _ => &controls.restore_close,
            };
            assert!(target.is_focused(w), "{expected} should have focus");
        });
        check(&mut ui, "cancel");
        for (key, expected) in [("shift-tab", "close"), ("tab", "cancel"), ("tab", "apply")] {
            ui.simulate_keystrokes(key);
            ui.run_until_parked();
            check(&mut ui, expected);
        }
        if dismiss != "escape" {
            ui.simulate_keystrokes("tab");
            ui.run_until_parked();
            check(&mut ui, "close");
            if dismiss == "enter" {
                ui.simulate_keystrokes("tab");
                ui.run_until_parked();
                check(&mut ui, "cancel");
            }
        }
        ui.simulate_keystrokes(dismiss);
        wait_until_missing(&mut ui, "sync-restore-cancel");
        ui.update(|w, cx| {
            let controls = &view.read(cx).backup_controls;
            assert!(controls.restore_rows.borrow()[&backup].is_focused(w));
        });
        assert_eq!(read(), before);
    }
    let original = std::fs::read(&backup).unwrap();
    let decoy = std::fs::read(&vault.list_local_backups().unwrap()[0].path).unwrap();
    assert_ne!(original, decoy);
    let reload = |ui: &mut VisualTestContext| {
        let expected = vault.list_local_backups().unwrap().into_iter().find(|b| b.path == backup).unwrap();
        ui.update(|_, cx| cx.set_global(crate::chrome::settings::sync_overview::VaultBackupsChanged));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.update(|_, cx| view.read(cx).state.sync_backups.contains(&expected)) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "backup reload timed out");
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    };
    for refresh in [false, true] {
        scroll_click(&mut ui, "sync-restore-1");
        wait_for_control(&mut ui, "sync-restore-cancel");
        std::fs::write(&backup, &decoy).unwrap();
        if refresh {
            reload(&mut ui);
            ui.update(|_, cx| {
                let state = &view.read(cx).state;
                assert!(!state.sync_backups.contains(state.pending_restore.as_ref().unwrap()));
            });
        }
        if refresh {
            click(&mut ui, "sync-restore-confirm");
        } else {
            ui.simulate_keystrokes("tab");
            ui.run_until_parked();
            ui.update(|w, cx| assert!(view.read(cx).backup_controls.restore_apply.is_focused(w)));
            ui.simulate_keystrokes("enter");
        }
        assert!(ui.update(|_, cx| view.read(cx).state.pending_restore.is_none()), "unchanged dialog after confirmation: refresh={refresh}");
        wait_until_missing(&mut ui, "sync-restore-cancel");
        // Stacked notices can cover the next Restore row. Verify each rejection independently.
        let hub = crate::chrome::overlays::ToastHub::global();
        let notice = hub.snapshot().into_iter().find(|t| t.message.contains("Backup changed"))
            .expect("replacing the selected backup must be reported");
        hub.dismiss(&notice.id);
        assert_eq!(read(), before);
        assert_eq!(std::fs::read(&backup).unwrap(), decoy);
        assert_eq!(vault.list_local_backups().unwrap().len(), count);
        std::fs::write(&backup, &original).unwrap();
        if refresh { reload(&mut ui); }
    }
    for action in ["sync-restore-cancel", "sync-restore-confirm"] {
        wait_for_control(&mut ui, "sync-restore-1");
        assert!(ui.update(|_, cx| view.read(cx).state.pending_restore.is_none()));
        scroll_click(&mut ui, "sync-restore-1");
        wait_for_control(&mut ui, "sync-restore-cancel");
        ui.update(|_, cx| assert_eq!(view.read(cx).state.pending_restore.as_ref().map(|b| &b.path), Some(&backup)));
        assert_eq!(read(), before);
        click(&mut ui, action);
        assert!(ui.update(|_, cx| view.read(cx).state.pending_restore.is_none()), "unchanged dialog after {action}");
        wait_until_missing(&mut ui, "sync-restore-cancel");
        let reopened = vault.reopen().unwrap();
        let saved = reopened.find_domain_host("restore-target").unwrap();
        if action == "sync-restore-cancel" {
            assert_eq!(read(), before);
            assert_eq!(saved.label, "replacement");
            assert_eq!(reopened.list_local_backups().unwrap().len(), count);
        } else {
            assert_eq!(saved.label, "original");
            assert!(reopened.list_local_backups().unwrap().iter().any(|b| b.reason == "before_restore"));
        }
    }
    ui.update(|_, cx| {
        assert_eq!(view.read(cx).state.sync_backups.len(), count + 1);
        for window in [&shell, &peer] {
            let live = window.read(cx).vault_runtime.as_ref().unwrap();
            assert_eq!(live.root_dir(), root);
            assert_eq!(live.find_domain_host("restore-target").unwrap().label, "original");
        }
    });
    if clear {
        let restored = read();
        for (action, expected) in [("sync-clear-backups-cancel", count + 1), ("sync-clear-backups-confirm", 0)] {
            let dir = root.canonicalize().unwrap().join("backups");
            assert_eq!(dir.canonicalize().unwrap(), dir);
            let list = vault.list_local_backups().unwrap();
            assert_eq!(list.len(), count + 1);
            assert!(list.iter().all(|b| b.path.canonicalize().unwrap().parent() == Some(dir.as_path())));
            scroll_click(&mut ui, "sync-backups-clear");
            wait_for_control(&mut ui, "sync-clear-backups-cancel");
            click(&mut ui, action);
            wait_until_missing(&mut ui, "sync-clear-backups-cancel");
            assert_eq!(read(), restored);
            assert_eq!(vault.list_local_backups().unwrap().len(), expected);
            ui.update(|_, cx| assert_eq!(view.read(cx).state.sync_backups.len(), expected));
        }
        wait_until_missing(&mut ui, "sync-backup-row-0");
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn external_backup_changes_refresh_the_settings_backup_list() {
    let root = std::env::temp_dir().join(format!("netcatty-sync-ui-{}", uuid::Uuid::new_v4()));
    let (app, shell, mut main) = window(&root);
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    assert!(settings.debug_bounds("sync-backups-refresh").is_none());
    click(&mut settings, "sync-backups-toggle");
    wait_for_control(&mut settings, "sync-backups-refresh");
    assert!(settings.debug_bounds("sync-backups-retention-save").is_none());
    let read_retention = || main.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().local_backup_retention());
    let current = read_retention();
    for (value, action) in [("12", "cancel"), ("101", "save"), ("13", "save")] {
        if settings.debug_bounds("sync-backups-retention").is_none() {
            click(&mut settings, "sync-backups-retention-open");
        }
        wait_for_control(&mut settings, "sync-backups-retention-save");
        assert!(settings.debug_bounds("sync-backups-dialog").is_none());
        assert!(settings.debug_bounds("sync-backups-refresh").is_none());
        if value == "12" {
            settings.update(|w, cx| {
                let input = UiInputRegistry::input(w.window_handle().window_id(), "settings.sync.backup_retention", cx).unwrap();
                assert_eq!(input.read(cx).selected_range(), 0..current.to_string().len());
            });
            settings.simulate_keystrokes("up up down");
            settings.update(|w, cx| assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), "settings.sync.backup_retention", cx),
                (current + 1).to_string(),
            ));
        }
        settings.update(|w,cx| {
            let key = "settings.sync.backup_retention";
            if value == "101" {
                assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), key, cx), current.to_string());
            }
            UiInputRegistry::set_value(key, value, w, cx);
            w.render_frame(cx);
        });
        if value == "13" {
            settings.simulate_keystrokes("enter");
        } else {
            click(&mut settings, if action == "save" { "sync-backups-retention-save" } else { "sync-backups-retention-cancel" });
        }
        if value == "101" {
            assert!(settings.debug_bounds("sync-backups-retention-save").is_some());
        } else {
            wait_for_control(&mut settings, "sync-backups-dialog");
        }
        assert_eq!(read_retention(), if value == "13" { 13 } else { current });
    }
    assert!(settings.debug_bounds("sync-backups-clear").is_none());
    assert!(main.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap()
        .load_secret("local-vault-backup-key").unwrap().is_none()));
    assert!(settings.debug_bounds("sync-backup-row-0").is_none());

    // Another actor writes a backup on disk and broadcasts the change.
    let backup = root.join("backups/backup-20260101-000000-app_version_change.json");
    std::fs::create_dir_all(root.join("backups")).unwrap();
    std::fs::write(&backup, "{}").unwrap();
    settings.update(|_, cx| {
        cx.set_global(crate::chrome::settings::sync_overview::VaultBackupsChanged);
    });
    wait_for_control(&mut settings, "sync-backup-row-0");
    click(&mut settings, "sync-backups-clear");
    wait_for_control(&mut settings, "sync-clear-backups-confirm");
    settings.simulate_keystrokes("escape");
    wait_until_missing(&mut settings, "sync-clear-backups-confirm");
    assert!(settings.debug_bounds("sync-backups-dialog").is_some());
    assert!(backup.exists());

    // A vault-wide apply (sync pull) refreshes the list as well.
    std::fs::remove_file(&backup).unwrap();
    settings.update(|_, cx| {
        cx.set_global(crate::chrome::settings::sync_overview::VaultSyncApplied(
            root.clone().into(),
        ));
    });
    wait_until_missing(&mut settings, "sync-backup-row-0");
}

#[::core::prelude::v1::test]
fn two_open_settings_windows_save_distinct_controls_and_keep_unknown_preferences() {
    use super::ui_test_support::scroll_click;
    let dir = tempfile::tempdir().unwrap();
    let mut seed = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    seed.update_settings(|s| {
        s.extras.insert(
            "systemPrefs".into(),
            serde_json::json!({"futurePreference":"preserved"}),
        );
    })
    .unwrap();
    let initial = seed.settings().clone();
    let (app1, shell1, mut main1) = window(dir.path());
    let (app2, shell2, mut main2) = window(dir.path());
    let handle1 = main1.update(|w, cx| {
        shell1.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let handle2 = main2.update(|w, cx| {
        shell2.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut first = VisualTestContext::from_window(handle1, &app1);
    let mut second = VisualTestContext::from_window(handle2, &app2);
    for ui in [&mut first, &mut second] {
        ui.update(|w, cx| w.render_frame(cx));
        click(ui, "settings-tab-appearance");
    }
    scroll_click(&mut first, "appearance-show-recent");
    scroll_click(&mut second, "appearance-ungrouped-root");
    let result = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_eq!(
        result.settings().show_recent_hosts,
        !initial.show_recent_hosts
    );
    assert_eq!(
        result.settings().show_only_ungrouped_hosts_in_root,
        !initial.show_only_ungrouped_hosts_in_root
    );
    assert_eq!(
        result.settings().extras["systemPrefs"]["futurePreference"],
        "preserved"
    );
}

#[::core::prelude::v1::test]
fn app_lock_configured_in_settings_covers_the_open_editor_and_unlocks_from_settings() {
    use super::ui_test_support::scroll_click;
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(profile.path());
    main.update(|window,cx| window.render_frame(cx));
    assert!(main.debug_bounds("top-tabs-lock").is_none());
    let settings_handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(settings_handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-system");
    scroll_click(&mut settings, "sys-applock-setup-btn");
    settings.update(|w, cx| {
        for field in ["settings.applock.new", "settings.applock.confirm"] {
            UiInputRegistry::set_value(field, "local test passphrase", w, cx);
        }
        w.render_frame(cx);
    });
    click(&mut settings, "applock-dialog-submit");
    let wait = |ui: &mut VisualTestContext, id: &'static str, visible: bool| {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(110);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds(id).is_some() == visible {
                return;
            }
            assert!(
                std::time::Instant::now() < limit,
                "Timed out waiting for {id} (visible={visible})"
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    };
    wait(&mut settings, "applock-dialog-submit", false);
    wait(&mut main, "top-tabs-lock", true);
    main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.editor_state.open_file(
                "draft.txt".into(),
                "/draft.txt".into(),
                "test".into(),
                "kept in editor".into(),
            );
            let tab = s.editor_state.active_tab_id.clone().unwrap();
            s.handle_editor_action(EditorAction::PopOutTab(tab), cx);
        })
    });
    main.run_until_parked();
    let editor_handle = main.update(|_, cx| shell.read(cx).editor_window.unwrap());
    let mut editor = VisualTestContext::from_window(editor_handle, &app);
    click(&mut main, "top-tabs-lock");
    wait(&mut main, "app-lock-overlay", true);
    let overlay = main.debug_bounds("app-lock-overlay").unwrap();
    let form = main.debug_bounds("app-lock-form").unwrap();
    assert_eq!(overlay.size, main.update(|w,_| w.viewport_size()));
    assert_eq!(form.size.width,px(360.));
    assert!((form.center().x - overlay.center().x).abs() <= px(0.5));
    assert!((form.center().y - overlay.center().y).abs() <= px(0.5));
    wait(&mut editor, "secondary-lock-screen", true);
    wait(&mut settings, "secondary-lock-screen", true);
    assert!(settings.debug_bounds("settings-tab-system").is_none());
    // Each mounted overlay owns its own reveal sequence, cancellation and error.
    let logo = "app-lock-logo-easter-egg";
    let card = "app-lock-reset-card";
    for _ in 0..4 {
        click(&mut main, logo);
    }
    click(&mut settings, logo);
    assert!(settings.debug_bounds(card).is_none());
    click(&mut main, logo);
    wait(&mut main, card, true);
    for _ in 0..4 {
        click(&mut settings, logo);
    }
    wait(&mut settings, card, true);
    click(&mut settings, "app-lock-reset-confirm");
    wait(&mut settings, "app-lock-reset-error", true);
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("app-lock-reset-error").is_none());
    click(&mut settings, "app-lock-reset-cancel");
    wait(&mut settings, card, false);
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds(card).is_some());
    editor.update(|w, cx| w.render_frame(cx));
    assert!(editor.debug_bounds(card).is_none());
    click(&mut main, "app-lock-reset-cancel");
    click(&mut settings, "app-lock-password");
    settings.simulate_input("local test passphrase");
    settings.simulate_keystrokes("enter");
    wait(&mut settings, "secondary-lock-screen", false);
    wait(&mut main, "app-lock-overlay", false);
    wait(&mut editor, "secondary-lock-screen", false);
    assert!(settings.debug_bounds("settings-tab-system").is_some());
    main.update(|_, cx| {
        assert_eq!(
            shell
                .read(cx)
                .editor_state
                .active_detached_tab()
                .unwrap()
                .content,
            "kept in editor"
        )
    });
}

#[::core::prelude::v1::test]
fn toolbar_stop_stalled_read_keeps_pending_and_can_sync_again() {
    use crate::chrome::settings::sync_overview::{header, set_pending};
    use crate::runtime::cloud_connections::{self, Connection, SyncProviderCredentials};
    use std::{sync::atomic::Ordering, time::{Duration, Instant}};
    let dir = tempfile::tempdir().unwrap();
    let io = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (endpoint, stored, stalled) = io.block_on(crate::runtime::sync_runtime::tests::mock_stalled_gist());
    let (app, shell, mut main) = super::ui_test_support::offline_window(dir.path());
    app.background_executor.allow_parking();
    main.update(|_, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.portable_payload().unwrap();
        data.custom_groups.push("disposable-stop-fixture".into());
        vault.replace_payload(data).unwrap();
        let settings = s.settings_runtime.as_mut().unwrap();
        cloud_connections::remember(settings, vault, "github", &SyncProviderCredentials {
            github_token: "test-only".into(), github_gist_id: "gist-mock-1".into(), github_api_base: endpoint,
            ..Default::default()
        }, Connection { name: "GitHub".into(), ..Default::default() }).unwrap();
        s.sync_runtime.try_lock().unwrap().unlock_master_key("stop fixture").unwrap();
        set_pending(settings, true, cx);
    }));
    let read = |ui: &mut VisualTestContext| ui.update(|_, cx| header(shell.read(cx).settings_runtime.as_ref(), None, cx));
    let wait = |ui: &mut VisualTestContext, predicate: &dyn Fn(&crate::chrome::overlays::SyncPopoverSummary) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if predicate(&read(ui)) { break; }
            assert!(Instant::now() < deadline, "status: {:?}", read(ui));
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    click(&mut main, "top-tabs-sync");
    click(&mut main, "sync-popover-sync-now-btn");
    wait(&mut main, &|s| s.stop == Some(false) && stalled.load(Ordering::SeqCst));
    click(&mut main, "sync-popover-sync-now-btn");
    wait(&mut main, &|s| !s.is_syncing);
    let stopped = read(&mut main);
    assert!(stopped.pending_edits); assert!(stopped.error_message.is_none()); assert!(stored.lock().is_none());
    click(&mut main, "sync-popover-sync-now-btn");
    wait(&mut main, &|s| !s.is_syncing && s.remote_version == Some(1));
    assert!(read(&mut main).error_message.is_none());
    assert!(stored.lock().as_ref().is_some_and(|file| !file.contains("disposable-stop-fixture")));
    app.quit();
}

#[::core::prelude::v1::test]
fn toolbar_cloud_account_contacts_provider_syncs_reopens_and_disconnects() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::settings::sync_overview::header;
    use crate::chrome::settings::{SettingsTab, SettingsWindowView};
    let dir = tempfile::tempdir().unwrap();
    let io = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (endpoint, stored) =
        io.block_on(crate::runtime::sync_runtime::tests::spawn_mock_gist_server());
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    click(&mut main, "top-tabs-sync");
    let trigger = main.debug_bounds("top-tabs-sync").unwrap();
    let pop = main.debug_bounds("top-tabs-sync-popover").unwrap();
    assert_eq!(pop.size.width, px(320.));
    assert!(main.debug_bounds("top-tabs-sync-indicator").is_none());
    assert_eq!(main.debug_bounds("sync-popover-settings-icon").unwrap().size.width, px(22.));
    assert_eq!(main.debug_bounds("sync-popover-open-settings-btn").unwrap().size.height, px(36.));
    assert_eq!(main.debug_bounds("sync-disconnected-icon").unwrap().size.width, px(32.));
    assert_eq!(
        pop.top_right(),
        trigger.bottom_right() + point(px(0.), px(8.))
    );
    click(&mut main, "top-tabs-sync");
    assert!(main.debug_bounds("top-tabs-sync-popover").is_none());
    click(&mut main, "top-tabs-sync");
    click(&mut main, "sync-popover-open-settings-btn");
    let handle = main.update(|_, cx| shell.read(cx).settings_window(cx).unwrap());
    let get_view = |handle: AnyWindowHandle, ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            handle
                .update(cx, |root, _, cx| {
                    root.downcast::<gpui_kit::base::Root>()
                        .unwrap()
                        .read(cx)
                        .view()
                        .clone()
                        .downcast::<SettingsWindowView>()
                        .unwrap()
                })
                .unwrap()
        })
    };
    // Resolve the Settings entity from the other window to avoid reentering the window being updated.
    let view = get_view(handle, &mut main);
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| {
        assert_eq!(view.read(cx).active_tab, SettingsTab::SyncCloud);
        w.render_frame(cx);
    });
    click(&mut settings, "sync-setup-start");
    credentials(&mut settings, "test cloud fixture", "test cloud fixture");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    scroll_click(&mut settings, "sync-provider-oauth-github");
    // Empty credentials fail locally. Closing the form must not hide the reason.
    click(&mut settings, "sync-provider-test-github");
    wait_for_control(&mut settings, "sync-provider-error");
    click(&mut settings, "sync-provider-cancel");
    wait_until_missing(&mut settings, "sync-provider-test-github");
    assert!(settings.debug_bounds("sync-provider-error").is_some());
    scroll_click(&mut settings, "sync-provider-oauth-github");
    settings.update(|w, cx| {
        for (id, value) in [
            (
                "settings.sync.github.token",
                "fixture-token-only-in-secret-store",
            ),
            ("settings.sync.github.gist_id", "gist-mock-1"),
            ("settings.sync.github.api_base", endpoint.as_str()),
        ] {
            UiInputRegistry::set_value(id, value, w, cx);
        }
    });
    click(&mut settings, "sync-provider-test-github");
    wait_for_control(&mut settings, "sync-provider-disconnect-github");
    wait_until_missing(&mut settings, "sync-provider-error");
    let status = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| header(shell.read(cx).settings_runtime.as_ref(), None, cx))
    };
    let connected = status(&mut main);
    assert_eq!(connected.account_label.as_deref(), Some("test-user"));
    assert_eq!(connected.remote_version, None);
    settings.update(|_, cx| {
        view.update(cx, |v, _| {
            let vault = v.vault_runtime.as_mut().unwrap();
            let mut payload = vault.portable_payload().unwrap();
            payload
                .custom_groups
                .push("only in encrypted cloud content".into());
            vault.replace_payload(payload).unwrap();
        })
    });
    main.update(|w, cx| w.render_frame(cx));
    click(&mut main, "top-tabs-sync");
    assert!(main.debug_bounds("sync-activity-0").is_none());
    click(&mut main, "sync-popover-sync-now-btn");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        main.run_until_parked();
        let current = status(&mut main);
        assert!(
            current.error_message.is_none(),
            "{:?}",
            current.error_message
        );
        if current.remote_version == Some(1) {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    main.update(|w, cx| w.render_frame(cx));
    assert!(main.debug_bounds("top-tabs-sync-popover").is_some());
    assert!(main.debug_bounds("sync-activity-0").is_some());
    assert_eq!(status(&mut main).provider_id.as_deref(), Some("github"));
    assert_eq!(main.debug_bounds("sync-popover-sync-now-btn").unwrap().size.height, px(36.));
    assert_eq!(main.debug_bounds("sync-provider-status").unwrap().size.width, px(8.));
    assert_eq!(main.debug_bounds("sync-provider-badge").unwrap().size.width, px(40.));
    click(&mut main, "top-tabs-sync");
    let encrypted = stored.lock().clone().expect("real HTTP upload");
    assert!(!encrypted.contains("only in encrypted cloud content"));
    // The connected card exposes history with credentials collapsed. A
    // revision must be previewed before a restore action can be invoked.
    wait_until_missing(&mut settings, "sync-provider-test-github");
    scroll_click(&mut settings, "sync-provider-history-github");
    wait_for_control(&mut settings, "sync-gist-preview-abcdef12");
    assert!(settings.debug_bounds("sync-gist-restore-abcdef12").is_none());
    assert_eq!(settings.debug_bounds("sync-gist-preview-abcdef12").unwrap().size.height, px(58.));
    scroll_click(&mut settings, "sync-gist-preview-abcdef12");
    wait_for_control(&mut settings, "sync-gist-restore-abcdef12");
    for button in ["sync-gist-history-back", "sync-gist-restore-abcdef12"] {
        assert_eq!(settings.debug_bounds(button).unwrap().size.height, px(40.));
    }
    // A lock or key rotation invalidates the prior preview.
    settings.read(|cx| {
        view.read(cx).sync_runtime.try_lock().unwrap().bump_security_generation();
    });
    scroll_click(&mut settings, "sync-gist-restore-abcdef12");
    wait_for_control(&mut settings, "sync-gist-history-error");
    scroll_click(&mut settings, "sync-gist-history-back");
    wait_until_missing(&mut settings, "sync-gist-restore-abcdef12");
    scroll_click(&mut settings, "sync-gist-history-close");
    wait_until_missing(&mut settings, "sync-gist-history-panel");
    scroll_click(&mut settings, "sync-provider-history-github");
    wait_for_control(&mut settings, "sync-gist-preview-abcdef12");
    scroll_click(&mut settings, "sync-gist-preview-abcdef12");
    wait_for_control(&mut settings, "sync-gist-restore-abcdef12");
    // The reviewed revision must remain usable if the provider disappears.
    *stored.lock() = None;
    settings.update(|_, cx| view.update(cx, |v, _| {
        let vault = v.vault_runtime.as_mut().unwrap();
        let mut data = vault.portable_payload().unwrap();
        data.custom_groups.clear();
        vault.replace_payload(data).unwrap();
    }));
    scroll_click(&mut settings, "sync-gist-restore-abcdef12");
    wait_until_missing(&mut settings, "sync-gist-history-panel");
    settings.read(|cx| {
        let vault = view.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert!(vault.payload().custom_groups.iter().any(|g| g == "only in encrypted cloud content"));
    });
    *stored.lock() = Some(encrypted.clone());
    settings.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.state.sync_last_status = "pending click".into();
            v.state.sync_providers[1].connected = true;
            v.state.sync_providers[1].last_error = Some("untouched fixture".into());
            cx.notify();
        })
    });
    wait_for_control(&mut settings, "sync-history-pause");
    assert!(settings.debug_bounds("sync-history-resume").is_none());
    scroll_click(&mut settings, "sync-provider-sync-github");
    wait_for_control(&mut settings, "sync-conflict-use-cloud");
    assert_eq!(stored.lock().as_ref(), Some(&encrypted));
    click(&mut settings, "sync-conflict-use-cloud");
    wait_for_control(&mut settings, "sync-history-resume");
    assert!(settings.debug_bounds("sync-history-pause").is_some());
    scroll_click(&mut settings, "sync-history-resume");
    wait_until_missing(&mut settings, "sync-history-pause");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        settings.run_until_parked();
        if settings.read(|cx| {
            let s = &view.read(cx).state;
            assert!(!s.sync_providers[1].busy);
            assert_eq!(s.sync_providers[1].last_error.as_deref(), Some("untouched fixture"));
            assert!(s.sync_providers[0].last_error.is_none(), "{:?}", s.sync_providers[0].last_error);
            s.sync_last_status != "pending click" && !s.sync_providers[0].busy
        }) {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    settings.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.state.sync_providers[1].connected = false;
            v.state.sync_providers[1].last_error = None;
            cx.notify();
        })
    });

    let raw = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let saved = crate::runtime::cloud_connections::list(&raw);
    assert_eq!(saved["github"].last_version, Some(1));
    for file in std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
    {
        let contents = std::fs::read_to_string(file.path()).unwrap();
        assert!(!contents.contains("fixture-token-only-in-secret-store"));
        assert!(!contents.contains(&endpoint));
    }
    scroll_click(&mut settings, "sync-provider-history-github");
    wait_for_control(&mut settings, "sync-gist-preview-abcdef12");
    scroll_click(&mut settings, "sync-gist-preview-abcdef12");
    wait_for_control(&mut settings, "sync-gist-restore-abcdef12");
    lock_master_key(&mut settings);
    settings.read(|cx| {
        let v = view.read(cx);
        assert!(v.state.gist_history.is_none());
        v.sync_runtime.try_lock().unwrap().unlock_master_key("test cloud fixture").unwrap();
    });
    settings.update(|w, _| w.remove_window());
    main.run_until_parked();
    main.update(|w, cx| {
        shell.update(cx, |s,_| {
            let mut vault=s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let mut payload=vault.portable_payload().unwrap();
            payload.custom_groups.push("edited after closing settings".into());
            vault.replace_payload(payload).unwrap();
        });
        w.render_frame(cx);
    });
    click(&mut main, "top-tabs-sync");
    click(&mut main, "sync-popover-sync-now-btn");
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(25);
    loop {
        main.run_until_parked();
        let current=status(&mut main);
        assert!(current.error_message.is_none(),"{:?}",current.error_message);
        if current.remote_version==Some(2) {break;}
        assert!(std::time::Instant::now()<deadline,"The closed settings window prevented synchronization");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(main.update(|_,cx|handle.update(cx,|_,_,_|()).is_err()));
    main.update(|w,cx|w.render_frame(cx));
    click(&mut main, "sync-popover-settings-icon");
    let next = main.update(|_, cx| shell.read(cx).settings_window(cx).unwrap());
    let mut reopened = VisualTestContext::from_window(next, &app);
    reopened.update(|w, cx| w.render_frame(cx));
    assert!(reopened.debug_bounds("sync-change-master-key").is_some());
    scroll_click(&mut reopened, "sync-provider-disconnect-github");
    click(&mut reopened, "sync-disconnect-cancel");
    assert!(status(&mut main).provider_name.is_some());
    scroll_click(&mut reopened, "sync-provider-disconnect-github");
    click(&mut reopened, "sync-disconnect-confirm");
    assert!(status(&mut main).provider_name.is_none());
    let remaining = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert!(crate::runtime::cloud_connections::list(&remaining).is_empty());
    assert!(main.update(|_, cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .cloud_credentials::<serde_json::Value>(&saved["github"].credential_slot)
            .unwrap()
            .is_none()
    }));
}

#[::core::prelude::v1::test]
fn native_migration_preview_can_be_cancelled_confirmed_paused_and_resumed(){
    use super::ui_test_support::scroll_click;
    use crate::chrome::settings::SettingsWindowView;
    let root=tempfile::tempdir().unwrap();
    let (app,shell,mut main)=window(root.path());
    app.background_executor.allow_parking();
    let handle=main.update(|w,cx|shell.update(cx,|s,cx|{s.open_settings(w,cx);s.settings_window(cx).unwrap()}));
    let view=main.update(|_,cx|handle.update(cx,|root,_,cx|root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone().downcast::<SettingsWindowView>().unwrap()).unwrap());
    let mut settings=VisualTestContext::from_window(handle,&app);
    settings.update(|w,cx|w.render_frame(cx));
    click(&mut settings,"settings-tab-sync");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings,"sync-master-ack-box");
    credentials(&mut settings,"native migration fixture","native migration fixture");
    click(&mut settings,"sync-master-ack-box");click(&mut settings,"sync-toggle-master-key");
    wait_for_control(&mut settings,"sync-change-master-key");
    scroll_click(&mut settings,"sync-subtab-seg-status");
    scroll_click(&mut settings,"sync-convergent");
    wait_for_control(&mut settings,"sync-replica-preview");
    assert!(!settings.update(|_,cx|view.read(cx).state.sync_convergent_enabled));
    let mut peer = main.update(|_,cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    peer.upsert_host(netcatty_domain::models::Host {
        id:"after-preview".into(), label:"New edit".into(), hostname:"local.invalid".into(),
        ..Default::default()
    }).unwrap();
    scroll_click(&mut settings,"sync-replica-confirm");
    wait_for_control(&mut settings,"sync-replica-error");
    assert!(settings.debug_bounds("sync-replica-preview").is_some());
    assert!(!settings.update(|_,cx|view.read(cx).state.sync_convergent_enabled));
    assert!(peer.reopen().unwrap().find_domain_host("after-preview").is_some());
    scroll_click(&mut settings,"sync-replica-cancel");
    assert!(settings.debug_bounds("sync-replica-error").is_none());
    assert!(settings.debug_bounds("sync-replica-preview").is_none());
    scroll_click(&mut settings,"sync-convergent");
    wait_for_control(&mut settings,"sync-replica-preview");
    scroll_click(&mut settings,"sync-convergent");
    wait_for_control(&mut settings,"sync-replica-preview");
    scroll_click(&mut settings,"sync-replica-confirm");
    let wait_mode=|ui:&mut VisualTestContext,wanted:bool|{
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(35);
        loop {
            ui.run_until_parked();ui.update(|w,cx|w.render_frame(cx));
            if ui.update(|_,cx|view.read(cx).state.sync_convergent_enabled)==wanted{break;}
            assert!(std::time::Instant::now()<deadline,"{}",ui.update(|_,cx|view.read(cx).state.sync_last_status.clone()));
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    };
    wait_mode(&mut settings,true);
    assert!(settings.debug_bounds("sync-replica-preview").is_none());
    scroll_click(&mut settings,"sync-convergent");wait_mode(&mut settings,false);
    scroll_click(&mut settings,"sync-convergent");wait_mode(&mut settings,true);
    lock_master_key(&mut settings);
    wait_for_control(&mut settings,"sync-toggle-master-key");
    credentials(&mut settings,"native migration fixture","");click(&mut settings,"sync-toggle-master-key");
    wait_for_control(&mut settings,"sync-change-master-key");
    assert!(settings.update(|_,cx|view.read(cx).state.sync_convergent_enabled));
}

pub(super) struct LoopbackTimer;
impl gpui::Global for LoopbackTimer {}

#[::core::prelude::v1::test]
fn chat_sync_reads_saved_drive_before_opt_in_without_crdt() {
    use super::ui_test_support::{scroll_click, wait};
    use crate::runtime::cloud_connections::{self, Connection, SyncProviderCredentials};
    use crate::runtime::sync_runtime::tests::read_only_snapshots;
    use netcatty_domain::crypto::{CryptoService, EncryptMeta, WebCryptoCompatibleCrypto};
    use netcatty_domain::models::SyncPayload;

    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let io = tokio::runtime::Runtime::new().unwrap();
    let key = main.update(|_, cx| shell.read(cx).sync_runtime.try_lock().unwrap().unlock_master_key("fixture").unwrap());
    let payload = SyncPayload {
        ai_sessions: Some(vec![serde_json::json!({"id":"peer","title":"Peer","createdAt":1,"updatedAt":2,"messages":[]})]),
        ..Default::default()
    };
    let file = WebCryptoCompatibleCrypto.encrypt_sync_payload(&payload, &key, EncryptMeta {
        version: 1, updated_at: 2, device_id: "peer".into(), device_name: None,
        app_version: "fixture".into(), sync_schema_version: None,
    }).unwrap();
    let path = "/v1.0/me/drive/special/approot:/vault.json";
    let (base, server) = io.block_on(read_only_snapshots(vec![
        (path, "not a snapshot".into()), (path, serde_json::to_string(&file).unwrap()),
    ]));
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        let settings = s.settings_runtime.as_mut().unwrap();
        settings.update_settings(|s| {
            s.extras.insert("syncPrefs".into(), serde_json::json!({"autoSyncEnabled":true}));
        }).unwrap();
        cloud_connections::remember(settings, s.vault_runtime.as_ref().unwrap(), "onedrive", &SyncProviderCredentials {
            drive_loopback_port: url::Url::parse(&base).unwrap().port(),
            onedrive_access_token: "fixture".into(), onedrive_folder_or_file: "vault.json".into(),
            ..Default::default()
        }, Connection { name: "OneDrive".into(), ..Default::default() }).unwrap();
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
    }).unwrap());
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    scroll_click(&mut ui, "sync-subtab-seg-status");
    let enabled = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap().settings().extras["syncPrefs"]["chatHistory"].as_bool().unwrap_or(false);
    assert!(!enabled());
    ui.update(|_, cx| {
        let state = &view.read(cx).state;
        assert!(state.sync_auto_enabled && !state.sync_convergent_enabled && !state.sync_chat_history);
    });
    scroll_click(&mut ui, "sync-chat-history");
    wait_for_control(&mut ui, "sync-chat-error");
    ui.update(|_, cx| assert_eq!(view.read(cx).state.sync_last_status,
        crate::chrome::i18n::Messages::current(cx).text("cloudSync.task.invalidResponse")));
    assert!(!enabled());
    scroll_click(&mut ui, "sync-chat-history");
    wait(&mut ui, "saved Drive credentials should allow opt-in", |ui| ui.update(|_, cx| view.read(cx).state.sync_chat_history));
    assert!(ui.debug_bounds("sync-chat-error").is_none());
    assert!(server.is_finished() && enabled());
    io.block_on(server).unwrap();
    let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    assert_eq!(vault.payload().ai_sessions.as_ref().unwrap()[0]["id"], "peer");
    scroll_click(&mut ui, "sync-chat-history");
    assert!(!enabled());
}

#[::core::prelude::v1::test]
fn drive_background_and_manual_sync_share_the_applied_revision_after_reopen() {
    use crate::runtime::cloud_connections::{self, Connection, SyncProviderCredentials};
    use crate::runtime::sync_runtime::{tests::read_only_snapshots, SyncRuntime};
    use netcatty_domain::crypto::{CryptoService, EncryptMeta, WebCryptoCompatibleCrypto};
    use netcatty_domain::models::SyncPayload;
    use std::time::{Duration, Instant};

    let io = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let host = |id: &str| serde_json::from_value(serde_json::json!({
        "id":id, "label":id, "hostname":"fixture.invalid", "username":"fixture"
    })).unwrap();
    for (id, path) in [
        ("google", "/drive/v3/files/fixture?alt=media"),
        ("onedrive", "/v1.0/me/drive/special/approot:/vault.json:/content"),
    ] {
        // Background inspection uses Graph item metadata. Manual sync and the
        // fresh read before a possible write need the content endpoint's ETag.
        let inspect_path = path.strip_suffix(":/content").unwrap_or(path);
        const CHILD: &str = "NETCATTY_DRIVE_TIMER_CHILD";
        let child = std::env::var(CHILD).ok();
        if child.as_deref().is_some_and(|provider| provider != id) { continue; }
        let sandbox = tempfile::tempdir().unwrap();
        let root = if child.is_some() { std::env::current_dir().unwrap() } else { sandbox.path().to_owned() };
        let (app, shell, mut ui) = super::ui_test_support::offline_window(&root);
        app.background_executor.allow_parking();
        if child.is_some() {
            let body = std::fs::read_to_string(root.join("peer.json")).unwrap();
            let (base, server) = io.block_on(read_only_snapshots(vec![(inspect_path, body)]));
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                let saved = cloud_connections::list(s.settings_runtime.as_ref().unwrap());
                assert_eq!(saved[id].last_version, Some(9));
                let vault = s.vault_runtime.as_mut().unwrap();
                assert_eq!(vault.cloud_payload().unwrap().hosts.len(), 3);
                vault.store_cloud_credentials(&saved[id].credential_slot, &SyncProviderCredentials {
                    drive_loopback_port: Some(url::Url::parse(&base).unwrap().port().unwrap()),
                    google_access_token: "fixture".into(), google_file_id: "fixture".into(),
                    onedrive_access_token: "fixture".into(), onedrive_folder_or_file: "vault.json".into(),
                    ..Default::default()
                }).unwrap();
                s.sync_runtime.try_lock().unwrap().unlock_master_key("fixture").unwrap();
                cx.set_global(LoopbackTimer);
            }));
            ui.run_until_parked();
            let start = Instant::now();
            for ms in [249, 1] {
                let delay = Duration::from_millis(ms);
                io.block_on(async { tokio::time::sleep(delay).await });
                ui.cx.background_executor.advance_clock(delay);
                ui.run_until_parked();
                assert_eq!(ui.update(|_, cx| shell.read(cx).auto_sync_prefs.is_some()), ms == 1);
            }
            loop {
                ui.run_until_parked();
                if server.is_finished() && ui.update(|_, cx| {
                    let s = shell.read(cx);
                    let Ok(sync) = s.sync_runtime.try_lock() else { return false };
                    let status = crate::chrome::settings::sync_overview::header(s.settings_runtime.as_ref(), None, cx);
                    if status.is_syncing { return false; }
                    assert_eq!(status.error_message, None);
                    assert!(sync.state().pending_conflict.is_none());
                    assert_eq!(sync.state().local_version, 9);
                    true
                }) { break; }
                assert!(start.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(10));
            }
            io.block_on(server).unwrap();
            eprintln!("{id} pid={} timer 249+1ms GET v9 {:?}", std::process::id(), start.elapsed());
            return;
        }
        let (runtime, mut cloud) = ui.update(|_, cx| shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut local = SyncPayload::default();
            local.hosts.push(host("shared"));
            local.monitor_panels = Some(vec![]);
            local.browser_bookmarks = Some(vec![]);
            vault.replace_payload(local).unwrap();
            (s.sync_runtime.clone(), vault.cloud_payload().unwrap())
        }));
        let key = runtime.try_lock().unwrap().unlock_master_key("fixture").unwrap();
        let encrypt = |payload: &SyncPayload, version| {
            let file = WebCryptoCompatibleCrypto.encrypt_sync_payload(payload, &key, EncryptMeta {
                version, updated_at: 1_700_000_000_000, device_id: "peer".into(),
                device_name: None, app_version: "fixture".into(), sync_schema_version: None,
            }).unwrap();
            serde_json::to_string(&file).unwrap()
        };
        cloud.hosts.push(host("background"));
        let eight = encrypt(&cloud, 8);
        cloud.hosts.push(host("manual"));
        let nine = encrypt(&cloud, 9);
        cloud.hosts[2] = host("concurrent");
        let changed = encrypt(&cloud, 9);
        let ten = encrypt(&cloud, 10);

        // A new revision and a settled local edit both trigger a second read.
        // Replace the file after inspection but before that fresh read.
        for (phase, bodies, expected) in [
            ("initial", vec![(inspect_path, eight.clone()), (path, eight.clone())], 8),
            ("manual-repeat", vec![(path, eight)], 8),
            ("manual-advance", vec![(path, nine.clone())], 9),
            ("cold-inspect", vec![(inspect_path, nine.clone())], 9),
            ("edit-conflict", vec![(inspect_path, nine.clone()), (path, changed.clone())], 9),
            ("manual-conflict", vec![(path, changed.clone())], 9),
            ("cold-conflict", vec![(inspect_path, changed.clone())], 9),
            ("cold-race-conflict", vec![(inspect_path, ten), (path, changed.clone())], 9),
            ("manual-write-conflict", vec![], 9),
        ] {
            let (base, server) = if phase == "manual-write-conflict" {
                io.block_on(crate::runtime::sync_runtime::tests::drive_write_server(
                    path, nine.clone(), Some(changed.clone()),
                ))
            } else {
                io.block_on(read_only_snapshots(bodies))
            };
            let creds = SyncProviderCredentials {
                drive_loopback_port: Some(url::Url::parse(&base).unwrap().port().unwrap()),
                google_access_token: "fixture".into(), google_file_id: "fixture".into(),
                onedrive_access_token: "fixture".into(), onedrive_folder_or_file: "vault.json".into(),
                ..Default::default()
            };
            ui.update(|_, cx| shell.update(cx, |s, cx| {
                if phase.starts_with("cold-") {
                    // The process-wide runtime map otherwise survives recreating a test window.
                    let mut sync = runtime.try_lock().unwrap();
                    *sync = SyncRuntime::new(root.join("checkpoints"));
                    sync.unlock_master_key("fixture").unwrap();
                    s.settings_runtime = Some(SettingsRuntime::open_in_dir(root.clone()).unwrap());
                    s.vault_runtime = Some(VaultRuntime::open_in_dir(root.clone(), true).unwrap());
                    s.auto_sync_prefs = None;
                }
                let settings = s.settings_runtime.as_mut().unwrap();
                let vault = s.vault_runtime.as_mut().unwrap();
                if phase == "initial" {
                    settings.update_settings(|s| {
                        s.extras.insert("syncPrefs".into(), serde_json::json!({"autoSyncEnabled":true}));
                    }).unwrap();
                    cloud_connections::remember(settings, vault, id, &creds, Connection {
                        name: id.into(), ..Default::default()
                    }).unwrap();
                } else {
                    let saved = cloud_connections::list(&SettingsRuntime::open_in_dir(root.clone()).unwrap());
                    vault.store_cloud_credentials(&saved[id].credential_slot, &creds).unwrap();
                }
                if phase.starts_with("manual-") {
                    assert!(s.sync_from_main_window(cx));
                } else if phase == "edit-conflict" {
                    let mut edit = vault.portable_payload().unwrap();
                    edit.hosts[0].label = "unsynced edit".into();
                    vault.replace_payload(edit).unwrap();
                    let now = Instant::now();
                    s.tick_auto_sync(now, cx);
                    s.tick_auto_sync(now + Duration::from_secs(4), cx);
                } else {
                    s.tick_auto_sync(Instant::now(), cx);
                }
            }));
            let deadline = Instant::now() + Duration::from_secs(60);
            let conflict = phase.ends_with("conflict");
            loop {
                ui.run_until_parked();
                let status = ui.update(|_, cx| crate::chrome::settings::sync_overview::header(
                    shell.read(cx).settings_runtime.as_ref(), None, cx,
                ));
                if server.is_finished() && !status.is_syncing && runtime.try_lock().is_ok() {
                    if !conflict {
                        assert_eq!(status.error_message, None, "{id} {phase}");
                    } else if phase == "manual-write-conflict" {
                        let message = status.error_message.expect("main window must surface the rejected write");
                        eprintln!("{id} main window: {message}");
                        assert!(message.contains("412") && message.contains("Review both copies"));
                    }
                    break;
                }
                assert!(Instant::now() < deadline, "{id} {phase}: {:?}", status.error_message);
                std::thread::sleep(Duration::from_millis(15));
            }
            io.block_on(server).unwrap();
            let sync = runtime.try_lock().unwrap();
            assert_eq!(sync.state().pending_conflict.is_some(), conflict, "{id} {phase}");
            if !conflict {
                assert!(sync.schedule.is_ready(), "{id} {phase}");
            }
            assert_eq!(sync.state().local_version, expected, "{id} {phase}");
            let disk = SettingsRuntime::open_in_dir(root.clone()).unwrap();
            assert_eq!(cloud_connections::list(&disk)[id].last_version, Some(expected));
            let saved = VaultRuntime::open_in_dir(root.clone(), true).unwrap().cloud_payload().unwrap();
            if phase == "manual-advance" {
                std::fs::write(root.join("peer.json"), &nine).unwrap();
                for _ in 0..2 {
                    let output = std::process::Command::new(std::env::current_exe().unwrap())
                        .args(["--exact", "shell::sync_settings_tests::drive_background_and_manual_sync_share_the_applied_revision_after_reopen", "--nocapture"])
                        .current_dir(&root).env_clear().env("HOME", &root).env("TMPDIR", &root)
                        .env("TMP", &root).env("TEMP", &root).env("USERPROFILE", &root)
                        .env("APPDATA", &root).env("LOCALAPPDATA", &root).env("NETCATTY_UI_TEST_PROFILE", &root)
                        // Winsock needs SystemRoot to load the loopback provider after env_clear.
                        .envs(std::env::var_os("SystemRoot").map(|path| ("SystemRoot", path)))
                        .env(CHILD, id).output().unwrap();
                    eprint!("{}", String::from_utf8_lossy(&output.stderr));
                    assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"), "{output:?}");
                }
            }
            if conflict {
                assert_eq!(saved.hosts[0].label, "unsynced edit");
            }
            let ids: Vec<_> = saved.hosts.iter().map(|h| h.id.as_str()).collect();
            assert_eq!(ids, &["shared", "background", "manual"][..if expected == 8 { 2 } else { 3 }]);
            eprintln!("{id} {phase}: v{expected}, conflict={conflict}, hosts={ids:?}");
        }
    }
}

#[::core::prelude::v1::test]
fn automatic_sync_refreshes_an_applied_download_and_reports_the_failing_mirror() {
    use super::ui_test_support::scroll_click;
    use crate::runtime::cloud_connections::{self, Connection, SyncProviderCredentials};
    use crate::runtime::sync_runtime::tests::spawn_mock_gist_server;
    use netcatty_domain::crypto::{CryptoService, EncryptMeta, WebCryptoCompatibleCrypto};
    use netcatty_domain::models::SyncPayload;
    use netcatty_domain::sync::CloudSyncStrategy;
    use std::time::{Duration, Instant};

    let io = tokio::runtime::Runtime::new().unwrap();
    let (gist_url, gist) = io.block_on(spawn_mock_gist_server());
    let (dav_url, dav) = io.block_on(spawn_mock_gist_server());
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let host = |id: &str| serde_json::from_value(serde_json::json!({
        "id":id,"label":id,"hostname":"fixture.invalid","username":"fixture"
    })).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("first"));
    let runtime = main.update(|_, cx| shell.update(cx, |s, _| {
        let vault = s.vault_runtime.as_mut().unwrap();
        vault.replace_payload(local.clone()).unwrap();
        let settings = s.settings_runtime.as_mut().unwrap();
        let github = SyncProviderCredentials {
            github_api_base: gist_url, github_gist_id: "gist-mock-1".into(),
            github_token: "fixture".into(), ..Default::default()
        };
        let webdav = SyncProviderCredentials {
            webdav_url: dav_url, webdav_path: "dav/vault".into(),
            webdav_auth: netcatty_domain::models::WebDavAuthType::Token, webdav_token: "fixture".into(), ..Default::default()
        };
        for (id, name, credentials) in [("github", "Gist", github), ("webdav", "WebDAV", webdav)] {
            cloud_connections::remember(settings, vault, id, &credentials, Connection {
                name: name.into(), last_version: Some(8), ..Default::default()
            }).unwrap();
        }
        s.sync_runtime.clone()
    }));
    let key = io.block_on(async {
        let mut rt = runtime.lock().await;
        let key = rt.unlock_master_key("isolated mirror fixture").unwrap();
        rt.set_strategy(CloudSyncStrategy::PreferCloud).unwrap();
        key
    });
    let encrypt = |payload: &SyncPayload, version, updated_at| {
        let file = WebCryptoCompatibleCrypto.encrypt_sync_payload(payload, &key, EncryptMeta {
            version, updated_at, device_id: "peer".into(), device_name: None,
            app_version: "fixture".into(), sync_schema_version: None,
        }).unwrap();
        serde_json::to_string(&file).unwrap()
    };
    local.hosts.push(host("second"));
    let downloaded = encrypt(&local, 12, 1_780_000_000_000);
    *gist.lock() = Some(downloaded.clone());
    local.hosts[1] = host("different");
    let conflict = encrypt(&local, 8, 1_770_000_000_000);
    *dav.lock() = Some(conflict.clone());
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx).view().clone()
            .downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
    }).unwrap());
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    scroll_click(&mut settings, "sync-provider-edit-webdav");
    wait_for_control(&mut settings, "sync-provider-dialog-webdav");
    let owner = settings.update(|w, cx| {
        UiInputRegistry::set_value("settings.sync.webdav.path", "unsaved", w, cx);
        w.window_handle().window_id()
    });
    main.update(|_, cx| shell.update(cx, |s, cx| s.tick_auto_sync(Instant::now(), cx)));
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        main.run_until_parked();
        let status = main.update(|_, cx| crate::chrome::settings::sync_overview::header(
            shell.read(cx).settings_runtime.as_ref(), None, cx,
        ));
        if let Some(error) = status.error_message {
            assert!(error.contains("WebDAV snapshot changed"), "{error}");
            assert_eq!(status.provider_name.as_deref(), Some("WebDAV"));
            assert_eq!((status.local_version, status.remote_version), (12, Some(8)));
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(main.update(|_, cx| shell.read(cx).ungrouped_hosts.len()), 2);
    let rt = runtime.try_lock().unwrap();
    let info = rt.state().pending_conflict.as_ref().unwrap();
    assert_eq!((info.local_updated_at, info.remote_updated_at), (1_780_000_000_000, 1_770_000_000_000));
    assert_eq!(gist.lock().as_ref(), Some(&downloaded));
    assert_eq!(dav.lock().as_ref(), Some(&conflict));
    drop(rt);

    // Even a broken primary probe must reach the repaired secondary. Then a healthy
    // unchanged primary must not hide a new secondary snapshot.
    for (delay, broken, version) in [(31, true, 12), (61, false, 13)] {
        *gist.lock() = Some(if broken { "invalid".into() } else { downloaded.clone() });
        local.hosts[1] = host("second");
        if version == 13 { local.hosts.push(host("third")); }
        let repaired = encrypt(&local, version, 1_780_000_000_000 + version as i64);
        *dav.lock() = Some(repaired.clone());
        main.update(|_, cx| shell.update(cx, |s, cx| {
            s.tick_auto_sync(Instant::now() + Duration::from_secs(delay), cx);
        }));
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            main.run_until_parked();
            let observed = main.update(|_, cx| {
                let cards = &view.read(cx).state.sync_providers;
                let dav = cards.iter().find(|p| p.id == "webdav").unwrap();
                let gh = cards.iter().find(|p| p.id == "github").unwrap();
                assert_eq!(view.read(cx).state.sync_provider_dialog.as_deref(), Some("webdav"));
                assert_eq!(UiInputRegistry::value(owner, "settings.sync.webdav.path", cx), "unsaved");
                assert_eq!(dav.creds.webdav_path, "dav/vault");
                let saved = cloud_connections::list(shell.read(cx).settings_runtime.as_ref().unwrap());
                (saved["webdav"].last_version, dav.last_error.clone(), gh.last_error.is_some(),
                    shell.read(cx).ungrouped_hosts.len())
            });
            if observed == (Some(version), None, broken, local.hosts.len()) { break; }
            assert!(Instant::now() < deadline, "missed WebDAV v{version}: {observed:?}");
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(dav.lock().as_ref(), Some(&repaired));
    }
    assert_eq!(gist.lock().as_ref(), Some(&downloaded));
}

#[::core::prelude::v1::test]
fn automatic_sync_recovers_only_after_confirmation_and_sends_settled_changes() {
    use crate::runtime::cloud_connections::{self, Connection, SyncProviderCredentials};
    use crate::runtime::sync_runtime::{SyncProviderConfig,SyncRuntime};
    use netcatty_domain::{crypto::WebCryptoCompatibleCrypto,models::SyncPayload};
    use std::time::{Duration,Instant};
    let io=tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (endpoint,stored)=io.block_on(crate::runtime::sync_runtime::tests::spawn_mock_gist_server());
    let provider=SyncRuntime::build_provider(&SyncProviderConfig::GithubGist{token:"test".into(),gist_id:Some("gist-mock-1".into()),filename:None,api_base:Some(endpoint.clone())}).unwrap();
    let seed=tempfile::tempdir().unwrap();
    let mut peer=SyncRuntime::new(seed.path().join("checkpoints"));
    let pass="isolated recovery fixture";
    let key=peer.unlock_master_key(pass).unwrap();
    let mut initial=SyncPayload::default();
    initial.custom_groups=vec!["remote group".into()];
    initial.hosts.push(serde_json::from_value(serde_json::json!({"id":"cloud-host","label":"Recovered host","hostname":"fixture.invalid","username":"fixture"})).unwrap());
    use crate::runtime::{settings_runtime::SettingsRuntime,vault_runtime::VaultRuntime};
    let mut original_preferences=SettingsRuntime::open_in_dir(seed.path().into()).unwrap();
    original_preferences.update_settings(|s|{
        s.theme="light".into();
        s.terminal_font_size=19.;
        s.terminal_settings.scrollback=8765;
        s.window_opacity=0.63;
        s.extras.insert("localOnlyFixture".into(),serde_json::json!("private"));
    }).unwrap();
    let mut original_vault=VaultRuntime::open_in_dir(seed.path().into(),true).unwrap();
    let search_key="fixture-only-cross-device-search";
    let search=crate::runtime::web_search::config(original_preferences.settings());
    crate::runtime::web_search::update(&mut original_preferences,&original_vault,&search,crate::runtime::web_search::Edit::Key(search_key.into())).unwrap();
    original_vault.replace_payload(initial).unwrap();
    let initial=original_vault.cloud_payload().unwrap();
    let portable=initial.raw_settings_json.as_ref().unwrap();
    assert_eq!(portable["terminalSettings"]["scrollback"],8765);
    assert_eq!(portable["terminalFontSize"],19.);
    assert!(portable.get("windowOpacity").is_none());
    assert!(portable.get("localOnlyFixture").is_none());
    io.block_on(peer.push_payload(provider,&initial,&key,None,None,false)).unwrap();
    let untouched=stored.lock().clone().unwrap();
    assert!(!untouched.contains(search_key));
    let dir=tempfile::tempdir().unwrap();
    let (app,shell,mut main)=window(dir.path());
    app.background_executor.allow_parking();
    let runtime=main.update(|_,cx|shell.update(cx,|s,_|{
        let vault=s.vault_runtime.as_mut().unwrap();
        vault.replace_payload(SyncPayload::default()).unwrap();
        let settings=s.settings_runtime.as_mut().unwrap();
        settings.update_settings(|s|s.window_opacity=0.82).unwrap();
        cloud_connections::remember(settings,vault,"github",&SyncProviderCredentials{
            github_api_base:endpoint.clone(),github_token:"fixture".into(),github_gist_id:"gist-mock-1".into(),..Default::default()
        },Connection{name:"GitHub".into(),..Default::default()}).unwrap();
        s.sync_runtime.clone()
    }));
    io.block_on(async{runtime.lock().await.unlock_master_key(pass).unwrap();});
    let tick=|ui:&mut VisualTestContext,after:u64|ui.update(|_,cx|shell.update(cx,|s,cx|s.tick_auto_sync(Instant::now()+Duration::from_secs(after),cx)));
    let wait=|stage:&str,ui:&mut VisualTestContext,f:&mut dyn FnMut(&mut VisualTestContext)->bool|{
        let end=Instant::now()+Duration::from_secs(25);
        loop{
            ui.run_until_parked();ui.update(|w,cx|w.render_frame(cx));
            if f(ui){return;}
            assert!(Instant::now()<end,"{stage}: {:?}",ui.update(|_,cx|crate::chrome::settings::sync_overview::header(shell.read(cx).settings_runtime.as_ref(),None,cx).error_message));
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    tick(&mut main,0);
    wait("startup dialog",&mut main,&mut |ui|ui.debug_bounds("cloud-recovery-keep").is_some());
    let warning=main.debug_bounds("cloud-recovery-warning").unwrap();
    assert_eq!(warning.size.width,px(20.));
    let restore=main.debug_bounds("cloud-recovery-restore").unwrap();
    let keep=main.debug_bounds("cloud-recovery-keep").unwrap();
    let restore_icon=main.debug_bounds("cloud-recovery-restore-icon").unwrap();
    let keep_icon=main.debug_bounds("cloud-recovery-keep-icon").unwrap();
    assert_eq!(restore.size.width,keep.size.width);
    assert!(restore.bottom()<=keep.top() && restore.size.width>px(300.));
    assert!((keep_icon.left()-restore_icon.left()).abs()<=px(1.),"the outline adds one border pixel");
    assert_eq!(restore_icon.size.width,px(16.));
    assert!(restore_icon.left()-restore.left()<px(24.));
    main.simulate_keystrokes("escape");
    assert!(main.debug_bounds("cloud-recovery-restore").is_some());
    assert_eq!(stored.lock().as_ref(),Some(&untouched));
    click(&mut main,"cloud-recovery-keep");
    assert!(main.debug_bounds("cloud-recovery-restore").is_none());
    assert!(main.update(|_,cx|shell.read(cx).vault_runtime.as_ref().unwrap().portable_payload().unwrap().hosts.is_empty()));
    assert_eq!(stored.lock().as_ref(),Some(&untouched));
    io.block_on(async{
        let mut rt=runtime.lock().await;rt.lock_master_key();rt.unlock_master_key(pass).unwrap();
    });
    tick(&mut main,1);
    wait("second dialog",&mut main,&mut |ui|ui.debug_bounds("cloud-recovery-restore").is_some());
    let before=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_ne!(before.settings().terminal_font_size,19.);
    click(&mut main,"cloud-recovery-restore");
    wait("apply cloud",&mut main,&mut |ui|ui.update(|_,cx|shell.read(cx).vault_runtime.as_ref().unwrap().portable_payload().unwrap().hosts.len()==1));
    let restored=SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert_eq!(restored.settings().terminal_font_size,19.);
    assert_eq!(restored.settings().theme,"light");
    assert_eq!(restored.settings().terminal_settings.scrollback,8765);
    assert_eq!(restored.settings().window_opacity,0.82);
    wait("apply theme to live window",&mut main,&mut |ui| ui.update(|_,cx|shell.read(cx).appearance.read(cx).terminal_font_size==19.));
    let imported_search=crate::runtime::web_search::config(restored.settings());
    assert_eq!(main.update(|_,cx|crate::runtime::web_search::key(shell.read(cx).vault_runtime.as_ref().unwrap(),&imported_search).unwrap()),Some(search_key.into()));
    wait("finish recovery",&mut main,&mut |_|runtime.try_lock().is_ok());
    assert_eq!(stored.lock().as_ref(),Some(&untouched));
    main.update(|_,cx|shell.update(cx,|s,_|{
        s.settings_runtime.as_mut().unwrap().update_settings(|s|{s.extras.insert("syncPrefs".into(),serde_json::json!({"autoSyncEnabled":false}));}).unwrap();
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut local=vault.portable_payload().unwrap();local.custom_groups.push("new local group".into());vault.replace_payload(local).unwrap();
    }));
    tick(&mut main,2);
    tick(&mut main,3);
    wait("pending local edits",&mut main,&mut |ui|ui.debug_bounds("top-tabs-sync-indicator").is_some());
    assert_eq!(main.debug_bounds("top-tabs-sync-indicator").unwrap().size, size(px(12.),px(12.)));
    assert_eq!(stored.lock().as_ref(),Some(&untouched));
    main.update(|_,cx|shell.update(cx,|s,_|{
        s.settings_runtime.as_mut().unwrap().update_settings(|settings|{
            settings.extras.insert("syncPrefs".into(),serde_json::json!({"autoSyncEnabled":true}));
        }).unwrap();
    }));
    // Time spent disabled cannot count against the new three-second timer.
    let enabled = Instant::now() + Duration::from_secs(6);
    let since_resume = |ui: &mut VisualTestContext, ms| {
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.tick_auto_sync(enabled + Duration::from_millis(ms), cx);
        }));
    };
    main.update(|_, cx| shell.update(cx, |s, _| s.pending_sync.capture_actions = Some(Vec::new())));
    since_resume(&mut main, 0);
    since_resume(&mut main, 2999);
    let premature = main.update(|_, cx| shell.update(cx, |s, _| s.pending_sync.capture_actions.take().unwrap()));
    assert!(premature.is_empty(), "unexpected action before debounce: {premature:?}");
    assert_eq!(stored.lock().as_ref(), Some(&untouched));
    wait("debounced upload",&mut main,&mut |ui| {
        since_resume(ui, 3000);
        stored.lock().as_ref()!=Some(&untouched)
    });
    let wire=serde_json::from_str(&stored.lock().clone().unwrap()).unwrap();
    let result=WebCryptoCompatibleCrypto.decrypt_cloud_payload(&wire,pass).unwrap();
    assert_eq!(result.custom_groups,vec!["remote group","new local group"]);
    assert_eq!(result.hosts[0].id,"cloud-host");
    wait("finish group upload",&mut main,&mut |_|runtime.try_lock().is_ok());
    let uploaded=stored.lock().clone().unwrap();
    let default_font=netcatty_domain::models::AppSettings::default().terminal_font_size;
    main.update(|_,cx|shell.update(cx,|s,_|{
        s.settings_runtime.as_mut().unwrap().update_settings(|settings|settings.terminal_font_size=default_font).unwrap();
    }));
    tick(&mut main,9);
    wait("settings-only upload",&mut main,&mut |ui|{
        tick(ui,15);
        stored.lock().as_ref()!=Some(&uploaded)
    });
    let wire=serde_json::from_str(&stored.lock().clone().unwrap()).unwrap();
    let final_payload=WebCryptoCompatibleCrypto.decrypt_cloud_payload(&wire,pass).unwrap();
    assert_eq!(final_payload.raw_settings_json.unwrap()["terminalFontSize"],serde_json::json!(default_font));
    assert_eq!(final_payload.custom_groups,result.custom_groups);
}

#[::core::prelude::v1::test]
fn webdav_settings_send_only_the_selected_token_and_restore_it_from_the_vault() {
    exercise_webdav_auth(false);
}

#[::core::prelude::v1::test]
fn webdav_settings_digest_survives_reopen_without_token() {
    exercise_webdav_auth(true);
}

fn exercise_webdav_auth(digest: bool) {
    use netcatty_domain::models::WebDavAuthType;
    use super::ui_test_support::scroll_click;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/cloud", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for attempt in 0..=usize::from(digest) {
            let (mut peer, _) = listener.accept().unwrap();
            let mut input = BufReader::new(&peer).lines();
            assert_eq!(input.next().unwrap().unwrap(), "PROPFIND /cloud/netcatty-vault.json HTTP/1.1");
            let headers = input.map_while(Result::ok).take_while(|line| !line.is_empty()).collect::<Vec<_>>();
            let auth: Vec<_> = headers.iter().filter_map(|line| line.split_once(": "))
                .filter(|(key, _)| key.eq_ignore_ascii_case("Authorization")).map(|(_, value)| value).collect();
            if digest && attempt == 0 {
                assert!(auth.is_empty());
                peer.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"test\", nonce=\"abc\", algorithm=SHA-256, qop=\"auth\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                continue;
            }
            if digest {
                assert_eq!(auth.len(), 1);
                assert!(auth[0].starts_with("Digest ") && auth[0].contains("username=\"fixture\""));
                assert!(!auth[0].contains("local-webdav-fixture") && !auth[0].contains("fixture-password"));
            } else {
                assert_eq!(auth, ["Bearer local-webdav-fixture"]);
            }
            peer.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        }
    });
    let (app, shell, mut main) = window(dir.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    credentials(&mut settings, "test cloud fixture", "test cloud fixture");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    scroll_click(&mut settings, "sync-provider-connect-webdav");
    wait_for_control(&mut settings, "sync-provider-test-webdav");
    let modal = settings.debug_bounds("sync-provider-dialog-webdav").unwrap();
    assert_eq!(modal.size.width, px(460.));
    let viewport = settings.update(|w, _| w.viewport_size());
    assert!((modal.center().x - viewport.width * 0.5).abs() <= px(0.5));
    assert!((modal.center().y - viewport.height * 0.5).abs() <= px(0.5));
    settings.simulate_keystrokes("escape");
    wait_until_missing(&mut settings, "sync-provider-dialog-webdav");
    scroll_click(&mut settings, "sync-provider-connect-webdav");
    wait_for_control(&mut settings, "sync-provider-dialog-webdav");
    settings.update(|w, cx| UiInputRegistry::set_value("settings.sync.webdav.url", "http://192.0.2.10/dav", w, cx));
    wait_for_control(&mut settings, "sync-webdav-http-notice");
    settings.update(|w, cx| UiInputRegistry::set_value("settings.sync.webdav.url", "https://192.0.2.10/dav", w, cx));
    wait_until_missing(&mut settings, "sync-webdav-http-notice");
    // Closing must discard unsaved credentials and the selected auth scheme.
    settings.update(|w, cx| UiInputRegistry::set_value("settings.sync.webdav.username", "discard", w, cx));
    click(&mut settings, "sync-webdav-auth");
    click(&mut settings, "sync-webdav-auth-popover-option-2");
    click(&mut settings, "sync-provider-cancel");
    wait_until_missing(&mut settings, "sync-provider-test-webdav");
    scroll_click(&mut settings, "sync-provider-connect-webdav");
    wait_for_control(&mut settings, "sync-provider-test-webdav");
    settings.update(|w, cx| {
        assert!(UiInputRegistry::value(w.window_handle().window_id(), "settings.sync.webdav.username", cx).is_empty());
        UiInputRegistry::set_value("settings.sync.webdav.url", &endpoint, w, cx);
        UiInputRegistry::set_value("settings.sync.webdav.username", "fixture", w, cx);
        UiInputRegistry::set_value("settings.sync.webdav.password", " fixture-password ", w, cx);
    });
    click(&mut settings, "sync-webdav-auth");
    click(&mut settings, "sync-webdav-auth-popover-option-2");
    settings.update(|w, cx| UiInputRegistry::set_value("settings.sync.webdav.token", " local-webdav-fixture ", w, cx));
    if digest {
        click(&mut settings, "sync-webdav-auth");
        click(&mut settings, "sync-webdav-auth-popover-option-1");
    }
    click(&mut settings, "sync-provider-test-webdav");
    wait_for_control(&mut settings, "sync-provider-disconnect-webdav");
    wait_until_missing(&mut settings, "sync-provider-test-webdav");
    server.join().unwrap();
    let state = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let saved = crate::runtime::cloud_connections::list(&state);
    if digest {
        // A failed replacement must keep the previously verified connection.
        let rejected = TcpListener::bind("127.0.0.1:0").unwrap();
        let invalid = format!("http://{}/cloud", rejected.local_addr().unwrap());
        let responder = std::thread::spawn(move || {
            let (mut peer, _) = rejected.accept().unwrap();
            let input = BufReader::new(&peer).lines();
            for line in input.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
            }
            peer.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"other\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        scroll_click(&mut settings, "sync-provider-edit-webdav");
        wait_for_control(&mut settings, "sync-provider-test-webdav");
        settings.update(|w, cx| {
            UiInputRegistry::set_value("settings.sync.webdav.url", &invalid, w, cx);
            UiInputRegistry::set_value("settings.sync.webdav.password", "wrong", w, cx);
        });
        click(&mut settings, "sync-provider-test-webdav");
        wait_for_control(&mut settings, "sync-provider-error-webdav");
        responder.join().unwrap();
        let disk = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert_eq!(crate::runtime::cloud_connections::list(&disk)["webdav"].credential_slot,
            saved["webdav"].credential_slot);
    }
    // Each isolated app has a private substitute for the OS keychain. Reopen the
    // same one as an actual settings window does when it reloads the account.
    let vault = main.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    let creds = vault.cloud_credentials::<crate::runtime::cloud_connections::SyncProviderCredentials>(&saved["webdav"].credential_slot).unwrap().unwrap();
    settings.update(|w, _| w.remove_window());
    main.run_until_parked();
    let restored_handle = main.update(|w, cx| shell.update(cx, |s, cx| {
        s.open_settings(w, cx);
        s.settings_window(cx).unwrap()
    }));
    let restored = main.update(|_, cx| restored_handle.update(cx, |root, _, cx| {
        root.downcast::<gpui_kit::base::Root>().unwrap().read(cx)
            .view().clone().downcast::<crate::chrome::settings::SettingsWindowView>().unwrap()
    }).unwrap());
    let expected = if digest { WebDavAuthType::Digest } else { WebDavAuthType::Token };
    main.read(|cx| {
        let provider = restored.read(cx).state.sync_providers.iter().find(|provider| provider.id == "webdav").unwrap();
        assert!(provider.connected);
        assert_eq!(provider.creds.webdav_auth, expected);
    });
    assert_eq!(creds.webdav_auth, expected);
    if digest {
        assert_eq!(creds.webdav_username, "fixture");
        assert_eq!(creds.webdav_password, " fixture-password ");
        assert!(creds.webdav_token.is_empty() && creds.webdav_bearer_scope.is_none());
    } else {
        assert_eq!(creds.webdav_token.trim(), "local-webdav-fixture");
        assert!(creds.webdav_password.is_empty() && creds.webdav_username.is_empty());
    }
}

#[::core::prelude::v1::test]
fn s3_settings_back_up_and_reopen_the_nested_file_with_temporary_credentials() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::settings::SettingsWindowView;
    use crate::runtime::{cloud_connections, sync_runtime::SyncRuntime};
    let profile = tempfile::tempdir().unwrap();
    let io = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (base, remote) = io.block_on(crate::runtime::sync_runtime::tests::spawn_mock_gist_server());
    let (app, shell, mut main) = window(profile.path());
    app.background_executor.allow_parking();
    let open_settings = |main: &mut VisualTestContext| {
        let handle = main.update(|w, cx| shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        }));
        let view = main.update(|_, cx| handle.update(cx, |root, _, cx| {
            root.downcast::<gpui_kit::base::Root>().unwrap().read(cx)
                .view().clone().downcast::<SettingsWindowView>().unwrap()
        }).unwrap());
        let mut settings = VisualTestContext::from_window(handle, &app);
        settings.update(|w, cx| w.render_frame(cx));
        click(&mut settings, "settings-tab-sync");
        (view, settings)
    };
    let (view, mut settings) = open_settings(&mut main);
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    credentials(&mut settings, "test cloud fixture", "test cloud fixture");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    scroll_click(&mut settings, "sync-provider-connect-s3");
    wait_for_control(&mut settings, "sync-provider-dialog-s3");
    let modal = settings.debug_bounds("sync-provider-dialog-s3").unwrap();
    assert_eq!(modal.size.width, px(520.));
    assert!(modal.size.height <= settings.update(|w, _| w.viewport_size().height * 0.8) + px(1.));
    settings.update(|w,cx| {
        for (field, value) in [
            ("endpoint", format!("{base}/gateway")), ("region", "local".into()), ("bucket", "netcatty-bucket".into()),
            ("access_key", "fixture-id".into()), ("secret_key", " fixture secret ".into()),
            ("session_token", " fixture-session-token ".into()), ("prefix", " /同步 A/#?%/ ".into()),
        ] {
            UiInputRegistry::set_value(&format!("settings.sync.s3.{field}"), &value, w, cx);
        }
        view.update(cx, |settings, _| {
            let vault = settings.vault_runtime.as_mut().unwrap();
            let mut data = vault.portable_payload().unwrap();
            data.custom_groups.push("test-only private folder".into());
            vault.replace_payload(data).unwrap();
        });
    });
    click(&mut settings, "sync-provider-test-s3");
    wait_for_control(&mut settings, "sync-provider-disconnect-s3");
    wait_until_missing(&mut settings, "sync-provider-test-s3");
    scroll_click(&mut settings, "sync-provider-edit-s3");
    wait_for_control(&mut settings, "sync-provider-dialog-s3");
    click(&mut settings, "sync-provider-cancel");
    wait_until_missing(&mut settings, "sync-provider-dialog-s3");
    scroll_click(&mut settings, "sync-subtab-seg-status");
    scroll_click(&mut settings, "sync-provider-push-s3");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(25);
    loop {
        settings.run_until_parked();
        let saved = settings.read(|cx| {
            let view = view.read(cx);
            let provider = view.state.sync_providers.iter().find(|p| p.id=="s3").unwrap();
            assert!(provider.last_error.is_none(), "{:?}", provider.last_error);
            !provider.busy && remote.lock().is_some()
        });
        if saved { break; }
        assert!(std::time::Instant::now() < end, "no uploaded file");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!remote.lock().as_ref().unwrap().contains("test-only private folder"));
    wait_for_control(&mut settings, "sync-history-rows");
    settings.update(|w, _| w.remove_window());
    main.run_until_parked();
    let (reopened, mut reopened_ui) = open_settings(&mut main);
    let restored_credentials = reopened_ui.read(|cx| {
        let provider = reopened.read(cx).state.sync_providers.iter().find(|p| p.id == "s3").unwrap();
        assert!(provider.connected);
        assert_eq!(provider.account.as_deref(), Some("netcatty-bucket (local)"));
        assert_eq!(provider.creds.s3_prefix.as_deref(), Some("/同步 A/#?%/"));
        assert_eq!(provider.creds.s3_session_token, "fixture-session-token");
        provider.creds.clone()
    });
    let uploaded = remote.lock().clone().unwrap();
    let meta = serde_json::from_str::<serde_json::Value>(&uploaded).unwrap()["meta"].clone();
    let version = meta["version"].as_u64().unwrap();
    let timestamp = meta["updatedAt"].as_i64().unwrap();
    reopened_ui.update(|w, cx| {
        reopened.update(cx, |view, _| {
            let mut rt = view.sync_runtime.try_lock().unwrap();
            *rt = SyncRuntime::new(rt.state().checkpoints_dir.clone());
            rt.unlock_master_key("test cloud fixture").unwrap();
            assert_eq!((rt.state().remote_version, rt.state().remote_updated_at_ms), (0, None));
            rt.state_mut().local_version = version + 5;
            view.state.sync_remote_version = 0;
            view.state.sync_remote_updated_at_ms = None;
            let vault = view.vault_runtime.as_ref().unwrap();
            let settings = view.settings_runtime.as_ref().unwrap();
            let mut damaged = serde_json::from_str::<serde_json::Value>(&uploaded).unwrap();
            damaged["meta"]["version"] = 99.into();
            damaged["payload"] = "invalid".into();
            *remote.lock() = Some(damaged.to_string());
            assert!(io.block_on(rt.inspect_profile(vault, settings)).is_err());
            assert_eq!((rt.state().remote_version, rt.state().remote_updated_at_ms), (0, None));
            *remote.lock() = Some(uploaded.clone());
            io.block_on(rt.inspect_profile(vault, settings)).unwrap();
            assert_eq!((rt.state().remote_version, rt.state().remote_updated_at_ms), (version, Some(timestamp)));
            assert_eq!(rt.state().local_version, version + 5);
        });
        w.refresh();
        w.render_frame(cx);
    });
    reopened_ui.read(|cx| {
        let state = &reopened.read(cx).state;
        assert_eq!((state.sync_remote_version, state.sync_remote_updated_at_ms), (version, Some(timestamp)));
    });
    assert_eq!(remote.lock().as_deref(), Some(uploaded.as_str()));
    let service = SyncRuntime::build_provider(&cloud_connections::build_sync_provider_config("s3", &restored_credentials).unwrap()).unwrap();
    let other_profile = tempfile::tempdir().unwrap();
    let mut reader = SyncRuntime::new(other_profile.path().into());
    let key = reader.unlock_master_key("test cloud fixture").unwrap();
    let result = io.block_on(reader.pull_and_merge(service, &Default::default(), "test cloud fixture", &key)).unwrap().unwrap();
    assert!(result.merged_payload.custom_groups.iter().any(|g| g == "test-only private folder"));
}

#[::core::prelude::v1::test]
fn sync_gatekeeper_gates_dashboard_shows_mismatch_unlocks_via_dialog_and_strategy_persists() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::settings::SettingsWindowView;
    use netcatty_domain::sync::CloudSyncStrategy;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    wait_for_control(&mut settings, "sync-gatekeeper-screen");

    // Gatekeeper MUST hide provider/status tabs while unconfigured (`settings-925`)
    assert!(settings.debug_bounds("sync-subtab-seg-providers").is_none());
    assert!(settings.debug_bounds("sync-provider-oauth-github").is_none());

    assert!(settings.debug_bounds("sync-toggle-master-key").is_none());
    assert!(settings.debug_bounds("sync-backups-retention-save").is_none());
    click(&mut settings, "sync-setup-start");
    credentials(&mut settings, "draft-password", "draft-password");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-master-eye");
    click(&mut settings, "sync-setup-cancel");
    wait_for_control(&mut settings, "sync-setup-start");
    click(&mut settings, "sync-setup-start");
    settings.update(|w, cx| {
        for field in ["settings.sync.master_key", "settings.sync.master_key_confirm"] {
            assert!(UiInputRegistry::value(w.window_handle().window_id(), field, cx).is_empty());
        }
    });

    // Live inline mismatch error (`settings-927`)
    credentials(&mut settings, "strong-pass-123!", "mismatch-pass");
    wait_for_control(&mut settings, "sync-master-mismatch-error");

    // Matching passwords + ack unlocks dashboard
    credentials(&mut settings, "strong-pass-123!", "strong-pass-123!");
    assert!(settings.debug_bounds("sync-master-mismatch-error").is_none());
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    wait_for_control(&mut settings, "sync-subtab-seg-providers");

    // Lock -> the gate has no unlock button; the Unlock Master Key Dialog opens by itself once a
    // provider is connected or auto-sync is enabled (`settings-962`, `CloudSyncSettings.tsx:453-464`).
    lock_master_key(&mut settings);
    wait_for_control(&mut settings, "sync-toggle-master-key");
    assert!(settings.debug_bounds("sync-open-unlock-dialog").is_none());
    assert!(settings.debug_bounds("sync-subtab-seg-providers").is_none());
    assert!(settings.debug_bounds("sync-unlock-submit").is_none());
    settings.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.state.sync_auto_enabled = true;
            cx.notify();
        });
    });
    wait_for_control(&mut settings, "sync-unlock-submit");
    // Empty submit shows inline error
    click(&mut settings, "sync-unlock-submit");
    wait_for_control(&mut settings, "sync-unlock-error");
    // Correct password unlocks and closes dialog
    settings.update(|w, cx| {
        UiInputRegistry::set_value("settings.sync.unlock_dialog.key", "strong-pass-123!", w, cx);
        w.render_frame(cx);
    });
    click(&mut settings, "sync-unlock-submit");
    wait_for_control(&mut settings, "sync-change-master-key");
    // "Not now" dismisses the prompt and it does not come back for this lock episode
    lock_master_key(&mut settings);
    wait_for_control(&mut settings, "sync-unlock-submit");
    click(&mut settings, "sync-unlock-not-now");
    settings.update(|w, cx| w.render_frame(cx));
    assert!(settings.debug_bounds("sync-unlock-submit").is_none());
    assert!(!view.read_with(&settings, |v, _| v.state.sync_master_key_unlocked));
    assert!(settings.debug_bounds("sync-subtab-seg-providers").is_none());
    let security = || main.read(|cx| {
        shell.read(cx).sync_runtime.try_lock().unwrap().state().security_state.clone()
    });
    assert_eq!(security(), netcatty_domain::models::SecurityState::Locked);
    click(&mut settings, "settings-tab-ai");
    click(&mut settings, "settings-tab-sync");
    wait_for_control(&mut settings, "sync-toggle-master-key");
    assert!(settings.debug_bounds("sync-unlock-submit").is_none());
    credentials(&mut settings, "strong-pass-123!", "");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");
    assert_eq!(security(), netcatty_domain::models::SecurityState::Unlocked);
    settings.update(|_, cx| {
        view.update(cx, |v, cx| {
            v.state.sync_auto_enabled = false;
            cx.notify();
        });
    });

    // Status tab: Sync Strategy persists (`settings-948`) & Auto-Sync disabled while disconnected (`settings-947`)
    scroll_click(&mut settings, "sync-subtab-seg-status");
    wait_for_control(&mut settings, "sync-strategy-select");
    // Electron's 70px card includes its 1px top and bottom borders.
    assert_eq!(settings.debug_bounds("sync-auto-row").unwrap().size.height, px(68.));
    scroll_click(&mut settings, "sync-strategy-select");
    click(&mut settings, "sync-strategy-select-popover-option-1");
    settings.read(|cx| {
        assert_eq!(
            view.read(cx).state.sync_strategy,
            CloudSyncStrategy::SmartMergePreserve
        );
    });
    let persisted = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(
        persisted.settings().extras["syncPrefs"]["syncStrategy"],
        "smartMergePreserve"
    );
}

#[::core::prelude::v1::test]
fn offline_ai_provider_dropdown_and_managed_agent_cards() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("isolated-agent-bin")).unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-search");
    assert_eq!(ui.debug_bounds("select-art-ai/search/tavily.svg").unwrap().size.width, px(16.));
    scroll_click(&mut ui, "ai-web-search-provider");
    assert!(ui.debug_bounds("select-art-ai/search/zhipu.png").is_some());
    scroll_click(&mut ui, "ai-web-search-provider-popover-option-1");
    assert!(ui.debug_bounds("ai-web-search-provider-popover-option-1").is_none());
    let saved = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    assert_eq!(crate::runtime::web_search::config(saved.settings()).provider_id.id(), "exa");
    scroll_click(&mut ui, "settings-ai-subtabs-agents");
    for row in ["ai-agent-row-codex", "ai-agent-row-claude", "ai-agent-row-copilot",
        "ai-agent-row-agy", "ai-agent-row-cursor", "ai-agent-row-opencode",
        "ai-agent-row-grok", "ai-agent-row-codebuddy", "ai-agent-row-mimo"] {
        assert!(ui.debug_bounds(row).is_some(), "missing {row}");
    }
    assert!(ui.debug_bounds("ai-agent-card-codex").is_none());
    ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(3));
    scroll_click(&mut ui, "ai-agent-row-mimo");
    wait_for_control(&mut ui, "ai-agent-check-mimo");
    ui.simulate_keystrokes("escape");
    scroll_click(&mut ui, "ai-agent-row-cursor");
    wait_for_control(&mut ui, "ai-agent-check-cursor");
    assert!(ui.debug_bounds("ai-agent-check-mimo").is_none());
    assert!(ui.debug_bounds("ai-agent-reset-cursor").is_none());
}

#[::core::prelude::v1::test]
fn sync_github_device_flow_and_browser_oauth_loopback_connect_refresh_and_cancel() {
    use crate::chrome::settings::SettingsWindowView;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    // Mock GitHub Device Flow server (start + poll pending -> authorized)
    let gh_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let gh_base = format!("http://{}", gh_listener.local_addr().unwrap());
    let poll_hits = Arc::new(AtomicUsize::new(0));
    let poll_hits_srv = poll_hits.clone();
    std::thread::spawn(move || {
        for stream in gh_listener.incoming().flatten().take(4) {
            let mut s = stream;
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.starts_with("POST /login/device/code ") {
                r#"{"device_code":"dev-xyz","user_code":"ABCD-1234","verification_uri":"https://github.com/login/device","expires_in":900,"interval":1}"#
            } else {
                let hit = poll_hits_srv.fetch_add(1, Ordering::SeqCst);
                if hit == 0 {
                    r#"{"access_token":"gho_live_device_token","token_type":"bearer","scope":"gist read:user"}"#
                } else {
                    r#"{"error":"authorization_pending"}"#
                }
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    // Mock Google/OneDrive OAuth token endpoint (exchange + refresh)
    let oauth_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let oauth_token_url = format!("http://{}/token", oauth_listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in oauth_listener.incoming().flatten().take(4) {
            let mut s = stream;
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if req.contains("grant_type=refresh_token") {
                r#"{"access_token":"refreshed-tok-2","refresh_token":"rotated-rt-2","expires_in":3600,"token_type":"Bearer"}"#
            } else {
                r#"{"access_token":"initial-tok-1","refresh_token":"initial-rt-1","expires_in":3600,"token_type":"Bearer"}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let (app, shell, mut main) = window(root.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    credentials(&mut settings, "oauth-fixture-key", "oauth-fixture-key");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");

    // 1. GitHub Device Flow connects & stores token (`11a2-028`, `11a2-029`, `settings-935`, `settings-941`)
    settings.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.start_github_device_flow(0, Some(gh_base.clone()), Some("gh-client".into()), w, cx);
        });
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        let done = settings.read(|cx| {
            let p = &view.read(cx).state.sync_providers[0];
            p.connected && p.creds.github_token == "gho_live_device_token"
        });
        if done {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "GitHub Device Flow did not authorize");
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    // 2. Google OAuth loopback PKCE cancel (`settings-942`, `11a2-042`, `11a2-043`, `11a2-045`)
    let google_idx = settings.read(|cx| {
        view.read(cx)
            .state
            .sync_providers
            .iter()
            .position(|p| p.id == "google")
            .unwrap()
    });
    settings.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.start_browser_oauth_connect(
                google_idx,
                "google",
                Some(0),
                Some(oauth_token_url.clone()),
                Some("google-client".into()),
                false,
                w,
                cx,
            );
        });
    });
    wait_for_control(&mut settings, "sync-provider-cancel-oauth-google");
    click(&mut settings, "sync-provider-cancel-oauth-google");
    settings.read(|cx| {
        assert!(view.read(cx).state.sync_browser_oauth.is_none());
        assert!(!view.read(cx).state.sync_providers[google_idx].busy);
    });

    // 3. OneDrive token refresh via UI helper (`11a2-056`, `11a2-057`, `settings-943`)
    let od_idx = settings.read(|cx| {
        view.read(cx)
            .state
            .sync_providers
            .iter()
            .position(|p| p.id == "onedrive")
            .unwrap()
    });
    settings.update(|w, cx| {
        view.update(cx, |v, cx| {
            let p = &mut v.state.sync_providers[od_idx];
            p.connected = true;
            p.creds.onedrive_access_token = "old-od-tok".into();
            p.creds.onedrive_refresh_token = "initial-rt-1".into();
            v.refresh_oauth_provider_token(
                od_idx,
                Some(oauth_token_url.clone()),
                Some("od-client".into()),
                w,
                cx,
            );
        });
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        settings.run_until_parked();
        settings.update(|w, cx| w.render_frame(cx));
        let refreshed = settings.read(|cx| {
            let p = &view.read(cx).state.sync_providers[od_idx];
            p.creds.onedrive_access_token == "refreshed-tok-2"
                && p.creds.onedrive_refresh_token == "rotated-rt-2"
        });
        if refreshed {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "OneDrive refresh did not update tokens");
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

#[::core::prelude::v1::test]
fn sync_blocked_banner_force_push_modal_and_conflict_modal_resolve_end_to_end() {
    use crate::chrome::settings::{sync_dialogs::ActiveConflictState, SettingsWindowView};
    use netcatty_domain::models::{
        CloudSyncPayloadEntityKey, Host, SyncFileMeta, SyncPayload, SyncState,
    };
    use netcatty_domain::sync::{ShrinkFinding, ShrinkReason};

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(root.path());
    app.background_executor.allow_parking();
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let view = main.update(|_, cx| {
        handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings, "settings-tab-sync");
    click(&mut settings, "sync-setup-start");
    wait_for_control(&mut settings, "sync-master-ack-box");
    credentials(&mut settings, "banner-conflict-key", "banner-conflict-key");
    click(&mut settings, "sync-master-ack-box");
    click(&mut settings, "sync-toggle-master-key");
    wait_for_control(&mut settings, "sync-change-master-key");

    // 1. SyncBlockedBanner + Force-Push Confirmation Modal (`settings-979`, `settings-981`, `settings-964`)
    settings.update(|w, cx| {
        view.update(cx, |v, cx| {
            v.state.sync_blocked_finding = Some(ShrinkFinding {
                suspicious: true,
                reason: Some(ShrinkReason::BulkShrink),
                entity_type: Some(CloudSyncPayloadEntityKey::Hosts),
                base_count: 10,
                outgoing_count: 2,
                lost: 8,
                via_remote: false,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    wait_for_control(&mut settings, "sync-blocked-banner");
    wait_for_control(&mut settings, "sync-blocked-restore-btn");
    click(&mut settings, "sync-blocked-force-push-btn");
    wait_for_control(&mut settings, "sync-force-push-confirm");
    click(&mut settings, "sync-force-push-cancel");
    assert!(settings.debug_bounds("sync-force-push-confirm").is_none());

    // 2. ConflictModal + SyncState::Conflict + ConflictResolution::UseRemote (`10b-004`, `settings-936`, `settings-956`)
    let mut remote_payload = SyncPayload::default();
    remote_payload.hosts.push(Host {
        id: "h-cloud-win".into(),
        label: "Cloud Winner".into(),
        hostname: "10.99.0.1".into(),
        ..Host::default()
    });
    let remote_meta = SyncFileMeta {
        version: 4,
        updated_at: 1_700_000_000_000,
        device_id: "remote-dev".into(),
        device_name: Some("Remote Mac".into()),
        app_version: "1.0.0".into(),
        iv: String::new(),
        salt: String::new(),
        algorithm: "AES-256-GCM".into(),
        kdf: "PBKDF2".into(),
        kdf_iterations: Some(600_000),
        sync_schema_version: None,
        extras: Default::default(),
    };
    settings.update(|w, cx| {
        view.update(cx, |v, cx| {
            let local_payload = v
                .vault_runtime
                .as_ref()
                .and_then(|vr| vr.cloud_payload().ok())
                .unwrap_or_default();
            let info = {
                let mut rt = v.sync_runtime.try_lock().unwrap();
                let info = rt.record_conflict("github", &local_payload, &remote_payload, &remote_meta);
                assert_eq!(rt.state().sync_state, SyncState::Conflict);
                info
            };
            v.state.sync_active_conflict = Some(ActiveConflictState {
                provider_idx: 0,
                info,
                remote_payload: remote_payload.clone(),
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    wait_for_control(&mut settings, "sync-conflict-keep-local");
    wait_for_control(&mut settings, "sync-conflict-use-cloud");
    // A busy runtime must not bypass resolve_conflict and replace the vault.
    let runtime = settings.read(|cx| view.read(cx).sync_runtime.clone());
    let lock = runtime.try_lock().unwrap();
    click(&mut settings, "sync-conflict-use-cloud");
    assert!(settings.debug_bounds("sync-conflict-use-cloud").is_some());
    settings.read(|cx| {
        let applied = view.read(cx).vault_runtime.as_ref().unwrap().portable_payload().unwrap();
        assert!(!applied.hosts.iter().any(|h| h.id == "h-cloud-win"));
    });
    drop(lock);
    click(&mut settings, "sync-conflict-use-cloud");
    assert!(settings.debug_bounds("sync-conflict-use-cloud").is_none());
    settings.read(|cx| {
        let v = view.read(cx);
        let rt = v.sync_runtime.try_lock().unwrap();
        assert_eq!(rt.state().sync_state, SyncState::Idle);
        let applied = v.vault_runtime.as_ref().unwrap().portable_payload().unwrap();
        assert!(applied.hosts.iter().any(|h| h.id == "h-cloud-win"));
    });
}

#[::core::prelude::v1::test]
fn sync_setup_focus_discard_draft_and_submit_by_enter() {
    const PW: &str = "settings.sync.master_key";
    const CONFIRM: &str = "settings.sync.master_key_confirm";
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-setup-start");
    wait_for_control(&mut ui, "sync-master-ack-box");
    let original = ui.update(|w, cx| {
        let input = UiInputRegistry::input(w.window_handle().window_id(), PW, cx).unwrap();
        assert!(input.read(cx).focus_handle(cx).is_focused(w));
        input.entity_id()
    });
    credentials(&mut ui, "example-pass", "example-pass");
    click(&mut ui, "sync-master-eye");
    click(&mut ui, "sync-master-ack-box");
    click(&mut ui, "settings-tab-system");
    ui.update(|w, cx| {
        for key in [PW, CONFIRM] {
            assert!(!UiInputRegistry::contains(w.window_handle().window_id(), key, cx));
        }
    });
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-setup-start");
    wait_for_control(&mut ui, "sync-master-ack-box");
    ui.update(|w, cx| {
        for key in [PW, CONFIRM] {
            let input = UiInputRegistry::input(w.window_handle().window_id(), key, cx).unwrap();
            assert_ne!(input.entity_id(), original);
            assert!(input.read(cx).value().is_empty());
            assert!(input.read(cx).context_menu_capabilities().is_masked());
        }
    });
    credentials(&mut ui, "example-pass", "example-pass");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(ui.debug_bounds("sync-master-ack-box").is_some());
    click(&mut ui, "sync-master-ack-box");
    ui.update(|w, cx| UiInputRegistry::focus(CONFIRM, w, cx));
    ui.simulate_keystrokes("enter");
    wait_for_control(&mut ui, "sync-change-master-key");
}

#[::core::prelude::v1::test]
fn backup_history_restores_focus_and_scroll_after_editing_retention() {
    use netcatty_domain::models::Host;
    let tmp = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = super::ui_test_support::offline_window(tmp.path());
    let (handle, view, vault) = main.update(|w, cx| {
        let mut vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        for i in 0..12 {
            vault
                .upsert_host(Host {
                    id: "test".into(),
                    label: format!("Test {i}"),
                    hostname: "offline.invalid".into(),
                    ..Host::default()
                })
                .unwrap();
            vault.create_local_backup("manual").unwrap().unwrap();
        }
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
        (handle, view, vault)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(980.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-backups-toggle");
    wait_for_control(&mut ui, "sync-backup-row-0");
    let scroll = ui.update(|w, cx| {
        let controls = &view.read(cx).backup_controls;
        assert!(controls.title.is_focused(w));
        controls.scroll.clone()
    });
    let initial = vault.local_backup_retention();
    let key = "settings.sync.backup_retention";
    let position = ui
        .debug_bounds("sync-backups-dialog-body")
        .unwrap()
        .center();
    ui.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-246.))),
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(scroll.offset().y, px(-246.));
    ui.simulate_keystrokes("tab tab tab enter");
    wait_for_control(&mut ui, "sync-backups-retention-save");
    click(&mut ui, "sync-retention-count-up");
    ui.update(|w, cx| {
        let id = w.window_handle().window_id();
        assert_eq!(
            UiInputRegistry::value(id, key, cx),
            (initial + 1).to_string()
        );
        UiInputRegistry::set_value(key, "101", w, cx);
        w.press("up", cx);
        assert_eq!(UiInputRegistry::value(id, key, cx), "101");
        w.press("down", cx);
        assert_eq!(UiInputRegistry::value(id, key, cx), "100");
        w.press("escape", cx);
    });
    for action in ["cancel", "save", "done"] {
        wait_for_control(&mut ui, "sync-backups-dialog");
        ui.update(|w, cx| {
            assert!(view.read(cx).backup_controls.edit.is_focused(w), "{action}");
            assert_eq!(scroll.offset().y, px(-246.));
        });
        if action == "done" {
            break;
        }
        assert_eq!(vault.local_backup_retention(), initial);
        ui.simulate_keystrokes("enter");
        wait_for_control(&mut ui, "sync-backups-retention-save");
        click(&mut ui, "sync-retention-count-down");
        ui.simulate_keystrokes(if action == "cancel" {
            "tab enter"
        } else {
            "tab tab enter"
        });
    }
    assert_eq!(vault.local_backup_retention(), initial - 1);
    let before = vault.list_local_backups().unwrap();
    assert_eq!(before.len(), 12);
    // Shift+Tab from Edit passes Folder and lands on Clear. Opening the
    // confirmation must default to Cancel and preserve the scroll offset.
    ui.simulate_keystrokes("shift-tab shift-tab enter");
    wait_for_control(&mut ui, "sync-clear-backups-cancel");
    ui.simulate_keystrokes("enter");
    wait_until_missing(&mut ui, "sync-clear-backups-cancel");
    assert_eq!(vault.list_local_backups().unwrap(), before);
    assert_eq!(scroll.offset().y, px(-246.));
    ui.simulate_keystrokes("enter");
    wait_for_control(&mut ui, "sync-clear-backups-cancel");
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(tmp.path().join("vault.lock"))
        .unwrap();
    lock.lock().unwrap();
    ui.simulate_keystrokes("tab enter");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sync-clear-backups-cancel").is_some());
    assert_eq!(vault.list_local_backups().unwrap(), before);
    drop(lock);
    ui.simulate_keystrokes("tab enter");
    wait_until_missing(&mut ui, "sync-clear-backups-cancel");
    assert!(vault.list_local_backups().unwrap().is_empty());
    ui.simulate_keystrokes("escape");
    wait_until_missing(&mut ui, "sync-backups-dialog");
    ui.update(|w, cx| assert!(view.read(cx).backup_controls.opener.is_focused(w)));
    click(&mut ui, "sync-backups-toggle");
    wait_for_control(&mut ui, "sync-backups-refresh");
    assert_eq!(scroll.offset().y, px(0.));
    app.quit();
}

#[::core::prelude::v1::test]
fn sync_toolbar_status_prioritizes_sync_over_errors_and_pending_edits() {
    use crate::chrome::overlays::SyncPopoverSummary;
    let mut status = SyncPopoverSummary {
        provider_name: Some("GitHub".into()),
        remote_version: Some(0),
        ..Default::default()
    };
    assert_eq!(status.indicator(), None);
    status.pending_edits = true;
    assert_eq!(status.indicator(), Some(gpui_kit::rgb(0x22c55e).into()));
    status.pending_edits = false;
    status.local_version = 1;
    assert_eq!(status.indicator(), Some(gpui_kit::rgb(0x22c55e).into()));
    status.error_message = Some("offline".into());
    assert_eq!(status.indicator(), Some(gpui_kit::rgb(0xef4444).into()));
    status.is_syncing = true;
    assert_eq!(status.indicator(), Some(gpui_kit::rgb(0x3b82f6).into()));
}
