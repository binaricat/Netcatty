use super::super::tests::open_host;
use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use std::{env, fs, process::Command};

#[::core::prelude::v1::test]
fn portable_bookmark_recovery_drawer() {
    // Resolve the packaged profile once in a fresh process, never in the test runner.
    let exe = env::current_exe().unwrap();
    if exe.file_name().unwrap() != "portable-bookmark-test.exe" {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir(base.join("data")).unwrap();
        fs::create_dir(base.join("resources")).unwrap();
        fs::write(base.join("resources/netcatty-package"), b"fixture").unwrap();
        let child = base.join("portable-bookmark-test.exe");
        fs::copy(exe, &child).unwrap();
        let mut command = Command::new(child);
        for key in [
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
            "TMP",
            "PORTABLE_EXECUTABLE_DIR",
        ] {
            command.env(key, base);
        }
        let output = command
            .current_dir(base)
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return;
    }
    let base = exe.parent().unwrap();
    assert_eq!(
        fs::read(base.join("resources/netcatty-package")).unwrap(),
        b"fixture"
    );
    let source = base.join("data");
    assert_eq!(fs::read_dir(&source).unwrap().count(), 0);
    let local = source.join("netcatty-gpui");
    assert_eq!(
        netcatty_domain::profile_directory::profile_directory().unwrap(),
        local
    );
    let (app, shell, mut ui) = offline_window(&local);
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "west");
    click(&mut ui, "hb-bookmarks-toggle");
    let target = local.join("vault.json");
    let receipt = local.join(".electron-first-window");
    let lock = source.join("app-lock-settings.json");
    let file = source.join("host-browser-bookmarks.json");
    let input = br#"[{"id":"one","hostId":"west","url":"https://lab.invalid"},
        {"id":"two","hostId":"west","url":"https://LAB.invalid:443/"},
        {"id":"other","hostId":"missing","url":"https://other.invalid"}]"#;
    fs::write(&file, input).unwrap();
    let before = fs::read(&target).unwrap();
    let labels = ui.read(|cx| Messages::current(cx));
    for case in ["cancel", "lock", "receipt", "confirm"] {
        fs::write(&lock, br#"{"enabled":false}"#).unwrap();
        click(&mut ui, "hb-recover-bookmarks");
        wait(&mut ui, "portable bookmark preview", |_| {
            app.has_pending_prompt()
        });
        assert_eq!(fs::read(&target).unwrap(), before);
        match case {
            "lock" => fs::write(&lock, br#"{"enabled":true}"#).unwrap(),
            "receipt" => fs::write(&receipt, b"pending").unwrap(),
            _ => (),
        }
        app.simulate_prompt_answer(if case == "cancel" {
            labels.text("common.cancel")
        } else if labels.locale().starts_with("zh") {
            "追加书签"
        } else {
            "Add bookmarks"
        });
        ui.run_until_parked();
        assert_eq!(
            ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks.len()),
            usize::from(case == "confirm"),
            "{case}"
        );
        if case != "confirm" {
            assert_eq!(fs::read(&target).unwrap(), before, "{case}");
        }
        if case == "receipt" {
            assert_eq!(fs::read(&receipt).unwrap(), b"pending");
            fs::remove_file(&receipt).unwrap();
        }
    }
    let saved = fs::read(&target).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let rows = doc["payload"]["browserBookmarks"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "one");
    click(&mut ui, "hb-recover-bookmarks");
    ui.run_until_parked();
    assert!(!app.has_pending_prompt());
    let store = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .bookmark_store()
    });
    assert!(store
        .preview_browser_bookmarks()
        .unwrap()
        .additions()
        .is_empty());
    assert_eq!(fs::read(&target).unwrap(), saved);
    assert_eq!(fs::read(file).unwrap(), input);
    app.quit();
}
