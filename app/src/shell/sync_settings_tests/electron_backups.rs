use super::*;
use crate::runtime::vault_runtime::desktop_tests;
use crate::shell::ui_test_support::{OfflineHome, scroll_click, test_app, window_with_vault};

#[::core::prelude::v1::test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON and NETCATTY_TEST_ELECTRON_SOURCE"]
fn electron_backup_history_through_settings() {
    let profile = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let root = profile.path();
    std::fs::write(root.join("fixture-only"), "Netcatty").unwrap();
    desktop_tests::run(root, "seed-backup", 1);
    let vault = desktop_tests::open(root, local.path());
    let test = test_app();
    test.update(|cx| cx.set_global(OfflineHome(local.path().to_owned())));
    let (app, shell, mut main) = window_with_vault(local.path(), test, vault);
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-sync");
    click(&mut ui, "sync-backups-toggle");
    wait_for_control(&mut ui, "sync-backup-row-0");
    assert!(ui.debug_bounds("sync-restore-0").is_none());
    assert!(ui.debug_bounds("sync-backups-clear").is_none());
    ui.simulate_keystrokes("escape");
    wait_until_missing(&mut ui, "sync-backups-dialog");
    click(&mut ui, "sync-setup-start");
    credentials(
        &mut ui,
        "offline restore fixture",
        "offline restore fixture",
    );
    click(&mut ui, "sync-master-ack-box");
    click(&mut ui, "sync-toggle-master-key");
    wait_for_control(&mut ui, "sync-change-master-key");
    scroll_click(&mut ui, "sync-subtab-seg-status");
    for action in ["sync-restore-cancel", "sync-restore-confirm"] {
        wait_for_control(&mut ui, "sync-restore-0");
        scroll_click(&mut ui, "sync-restore-0");
        wait_for_control(&mut ui, action);
        click(&mut ui, action);
        wait_until_missing(&mut ui, "sync-restore-cancel");
        main.read(|cx| {
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
            let settings = shell.read(cx).settings_runtime.as_ref().unwrap().settings();
            if action == "sync-restore-confirm" {
                assert_eq!(settings.terminal_font_size, 22.);
                assert_eq!(settings.terminal_settings.scrollback, 12345);
                assert_eq!(settings.theme, "light");
            } else {
                assert_ne!(settings.terminal_font_size, 22.);
            }
            assert_eq!(
                vault.find_domain_host("h0").unwrap().label,
                if action == "sync-restore-cancel" {
                    "旧版"
                } else {
                    "恢复"
                }
            );
        });
    }
    wait_for_control(&mut ui, "sync-backup-row-1");
    scroll_click(&mut ui, "sync-backups-clear");
    wait_for_control(&mut ui, "sync-clear-backups-confirm");
    click(&mut ui, "sync-clear-backups-confirm");
    wait_until_missing(&mut ui, "sync-backup-row-1");
    wait_for_control(&mut ui, "sync-backup-row-0");
    assert!(ui.debug_bounds("sync-backups-clear").is_none());
    assert_eq!(
        std::fs::read_dir(root.join("vault-backups"))
            .unwrap()
            .count(),
        1
    );
    app.quit();
}
