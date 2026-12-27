use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::{
    FileVaultStore,
    models::{Host, SETTINGS_FILE_NAME},
};
use std::{env, fs, process::Command};

#[::core::prelude::v1::test]
fn native_protective_restore_defaults() {
    exercise(false);
}

#[::core::prelude::v1::test]
fn attached_protective_restore_defaults() {
    exercise(true);
}

fn exercise(attached: bool) {
    const STEP: &str = "NETCATTY_TEST_PROTECTIVE_RESTORE_STEP";
    // Desktop attachment and preference caches are process-wide. Reopen the
    // same files in a fresh process without carrying the in-memory backup key.
    let Ok(step) = env::var(STEP) else {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("fixture-only"), b"Netcatty").unwrap();
        let name = std::thread::current().name().unwrap().to_owned();
        for step in ["restore", "cold"] {
            let output = Command::new(env::current_exe().unwrap())
                .args(["--exact", &name, "--nocapture"])
                .env(STEP, step)
                .env("HOME", root.path())
                .env("TMPDIR", root.path())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{step}: {stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    };
    let root = std::path::PathBuf::from(env::var_os("HOME").unwrap());
    assert_eq!(fs::read(root.join("fixture-only")).unwrap(), b"Netcatty");
    let dir = root.join("native");
    if attached {
        let rows = [(
            "netcatty_hosts_v1",
            r#"[{"id":"electron","label":"Shared","hostname":"shared.invalid"}]"#,
        )];
        FileVaultStore::connect_update_fixture(
            &root,
            &dir,
            (step == "restore").then_some(&rows[..]),
        )
        .unwrap();
    }
    assert_eq!(FileVaultStore::desktop_profile_attached(&dir), attached);
    let open = || SettingsRuntime::open_in_dir(dir.clone()).unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.clone(), true).unwrap();
    if step == "restore" && !attached {
        vault
            .upsert_host(Host {
                id: "native".into(),
                label: "Local".into(),
                hostname: "local.invalid".into(),
                ..Default::default()
            })
            .unwrap();
    }
    assert_eq!(vault.payload().hosts.len(), 1);
    let values = || {
        let settings = open();
        let s = settings.settings();
        (
            s.show_recent_hosts,
            s.show_only_ungrouped_hosts_in_root,
            s.host_click_behavior.clone(),
            s.show_sftp_tab,
        )
    };
    let defaults = (true, false, "connect".to_owned(), true);
    if step == "restore" {
        let path = dir.join(SETTINGS_FILE_NAME);
        open().update_settings(|s| s.theme = "dark".into()).unwrap();
        // Preserve the original explicit-field set. Toggling the four fields
        // back via update_settings would mark their defaults as user edits.
        let original = fs::read(&path).unwrap();
        open()
            .update_settings(|s| {
                s.show_recent_hosts = false;
                s.show_only_ungrouped_hosts_in_root = true;
                s.host_click_behavior = "select".into();
                s.show_sftp_tab = false;
                s.theme = "light".into();
            })
            .unwrap();
        let backup = vault.create_local_backup("manual").unwrap().unwrap();
        fs::write(path, original).unwrap();
        assert_eq!(values(), defaults);
        assert_eq!(open().settings().theme, "dark");
        vault.restore_local_backup(&backup).unwrap();
        assert_eq!(values(), (false, true, "select".into(), false));
        assert_eq!(open().settings().theme, "light");
        let protective = vault
            .list_local_backups()
            .unwrap()
            .into_iter()
            .find(|b| b.reason == "before_restore")
            .unwrap();
        vault.restore_local_backup(&protective.path).unwrap();
        return;
    }
    assert_eq!(step, "cold");
    assert_eq!(open().settings().theme, "dark");
    let cold = values();
    let (app, shell, mut ui) = offline_window(&dir);
    app.background_executor.allow_parking();
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let navigation = ui.read(|cx| {
        let p = cx.global::<HostListPreferences>();
        (
            p.recent,
            p.only_ungrouped,
            p.select_before_connect,
            p.show_sftp_tab,
            shell.read(cx).show_sftp_tab,
        )
    });
    app.quit();
    assert_eq!(
        (cold, navigation),
        (defaults, (true, false, false, true, true)),
        "cold settings and Vault navigation (including SFTP preference and tab visibility)"
    );
}
