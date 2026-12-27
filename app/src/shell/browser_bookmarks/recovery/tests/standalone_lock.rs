use super::*;
use crate::runtime::settings_runtime::SettingsRuntime;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn bookmark_recovery_standalone_locks_are_independent() {
    const STEP: &str = "NETCATTY_TEST_STANDALONE_BOOKMARK_STEP";
    let Ok(step) = env::var(STEP) else {
        let dir = tempfile::tempdir().unwrap();
        for phase in [
            "first",
            "reopen",
            "cancel",
            "copy",
            "cold",
            "relock",
            "protected",
            "control",
        ] {
            let root = dir
                .path()
                .canonicalize()
                .unwrap()
                .join(if phase == "control" {
                    "fresh"
                } else {
                    "existing"
                });
            fs::create_dir_all(root.join("netcatty")).unwrap();
            fs::write(root.join("netcatty/fixture-only"), b"Netcatty").unwrap();
            let out = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env("HOME", &root)
                .env("TMPDIR", &root)
                .env(STEP, phase)
                .output()
                .unwrap();
            assert!(
                out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
                "{phase}: {out:?}"
            );
            eprintln!("{phase}: ok");
        }
        return;
    };
    let root = std::path::PathBuf::from(env::var_os("HOME").unwrap());
    let source = root.join("netcatty");
    assert_eq!(fs::read(source.join("fixture-only")).unwrap(), b"Netcatty");
    let local = root.join("native");
    let lock = source.join("app-lock-settings.json");
    let file = source.join("host-browser-bookmarks.json");
    let input = r#"[{"id":"only","scope":"all-hosts","title":"Private sample","url":"https://hidden.invalid"}]"#;
    if step == "control" {
        // Electron does not create a lock file until settings are saved.
        fs::write(&file, input).unwrap();
        FileVaultStore::connect_update_fixture(&source, &local, None).unwrap();
        let (app, shell, mut ui) = offline_window(&local);
        open_host(&shell, &mut ui, "west");
        click(&mut ui, "hb-bookmarks-toggle");
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.side_panel_state.browser.bookmarks.len(), 1);
            let store = s.vault_runtime.as_ref().unwrap().bookmark_store();
            assert!(store.preview_browser_bookmarks().is_err());
        });
        app.quit();
        assert!(!lock.exists());
        assert_eq!(fs::read_to_string(file).unwrap(), input);
        return;
    }
    if step == "first" {
        fs::write(&file, input).unwrap();
        let verifier = netcatty_domain::crypto::WebCryptoCompatibleCrypto
            .create_app_lock_verifier("source-only", 100000)
            .unwrap();
        fs::write(&lock, serde_json::json!({"enabled":true, "passwordVerifier":verifier, "timeoutMinutes":15, "systemUnlockEnabled":false, "systemUnlockAutoPromptEnabled":false}).to_string()).unwrap();
    }
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
    if matches!(step.as_str(), "cancel" | "relock") {
        record["enabled"] = (step == "relock").into();
        fs::write(&lock, record.to_string()).unwrap();
    }
    let original_lock = fs::read(&lock).unwrap();
    FileVaultStore::connect_update_fixture(&source, &local, None).unwrap();
    assert!(FileVaultStore::desktop_lock_path(&local).is_none());
    let (app, shell, mut ui) = offline_window(&local);
    app.background_executor.allow_parking();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!app.has_pending_prompt());
    if step == "protected" {
        assert!(ui.debug_bounds("app-lock-overlay").is_some());
        assert!(ui.debug_bounds("netcatty-shell-content").is_none());
        assert!(ui.debug_bounds("hb-recover-bookmarks").is_none());
        ui.simulate_input("current-only");
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "current vault unlock", |ui| {
            ui.debug_bounds("app-lock-overlay").is_none()
        });
    }
    let store = ui.read(|cx| {
        shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .bookmark_store()
    });
    open_host(&shell, &mut ui, "west");
    click(&mut ui, "hb-bookmarks-toggle");
    let count = |ui: &mut gpui_kit::VisualTestContext| {
        ui.read(|cx| shell.read(cx).side_panel_state.browser.bookmarks.len())
    };
    let copied = matches!(step.as_str(), "cold" | "relock" | "protected");
    assert_eq!(count(&mut ui), usize::from(copied));
    let before = fs::read(store.vault_file_path()).unwrap();
    if record["enabled"] == true {
        assert!(store.preview_browser_bookmarks().is_err());
        click(&mut ui, "hb-recover-bookmarks");
        ui.run_until_parked();
        assert!(!app.has_pending_prompt());
        if !copied {
            assert!(!String::from_utf8_lossy(&before).contains("hidden.invalid"));
        }
    } else if !copied {
        let plan = store.preview_browser_bookmarks().unwrap();
        assert!(summary(&plan, true).contains("当前资料库单独启用应用锁"));
        assert!(summary(&plan, false).contains("Enable App Lock separately"));
        let labels = ui.read(|cx| Messages::current(cx));
        let zh = labels.locale().starts_with("zh");
        if step == "cancel" {
            click(&mut ui, "hb-recover-bookmarks");
            wait(&mut ui, "review", |_| app.has_pending_prompt());
            record["enabled"] = true.into();
            fs::write(&lock, record.to_string()).unwrap();
            app.simulate_prompt_answer(if zh { "查看详情" } else { "View details" });
            ui.run_until_parked();
            assert!(!app.has_pending_prompt());
            fs::write(&lock, &original_lock).unwrap();
        }
        click(&mut ui, "hb-recover-bookmarks");
        wait(&mut ui, "review", |_| app.has_pending_prompt());
        app.simulate_prompt_answer(if step == "cancel" {
            labels.text("common.cancel")
        } else if zh {
            "追加书签"
        } else {
            "Add bookmarks"
        });
        ui.run_until_parked();
    }
    if step != "copy" {
        assert_eq!(before, fs::read(store.vault_file_path()).unwrap());
    }
    assert_eq!(count(&mut ui), usize::from(copied || step == "copy"));
    if step == "relock" {
        let mut settings = SettingsRuntime::open_in_dir(local).unwrap();
        assert!(!settings.is_app_lock_configured());
        settings
            .set_app_lock_password_with_iterations("current-only", 100000)
            .unwrap();
        assert!(!settings.verify_app_lock_password("source-only"));
    }
    app.quit();
    assert_eq!(fs::read_to_string(file).unwrap(), input);
    assert_eq!(fs::read(lock).unwrap(), original_lock);
    assert!(!source.join("Local Storage").exists());
}
