use super::super::tests::open_host;
use super::*;
use crate::shell::ui_test_support::{click, offline_window, wait};
use netcatty_domain::{FileVaultStore, VaultStore};
use std::fs;

#[::core::prelude::v1::test]
fn bookmark_file_import_requires_confirmation_and_an_unlocked_window() {
    let root = tempfile::tempdir().unwrap();
    let local = root.path().canonicalize().unwrap();
    let (app, shell, mut ui) = offline_window(&local);
    app.background_executor.allow_parking();
    open_host(&shell, &mut ui, "west");
    click(&mut ui, "hb-bookmarks-toggle");
    assert!(ui.debug_bounds("hb-recover-bookmarks").is_none());
    let file = local.join("selected.json");
    let input =
        r#"[{"id":"one","hostId":"west","title":"private-title","url":"https://private.invalid"}]"#;
    fs::write(&file, input).unwrap();
    let target = local.join("vault.json");
    let before = fs::read(&target).unwrap();
    click(&mut ui, "hb-import-bookmarks-file");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert!(!app.has_pending_prompt());
    let labels = ui.read(|cx| Messages::current(cx));
    for action in ["cancel", "lock", "confirm"] {
        click(&mut ui, "hb-import-bookmarks-file");
        app.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
        wait(&mut ui, "bookmark preview", |_| app.has_pending_prompt());
        let prompt = app.pending_prompt().unwrap();
        assert!(!prompt.0.contains("private") && !prompt.1.contains("private"));
        assert_eq!(fs::read(&target).unwrap(), before);
        if action == "lock" {
            ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = true));
        }
        app.simulate_prompt_answer(if action == "cancel" {
            labels.text("common.cancel")
        } else if labels.locale().starts_with("zh") {
            "追加书签"
        } else {
            "Add bookmarks"
        });
        ui.run_until_parked();
        if action == "lock" {
            ui.update(|_, cx| shell.update(cx, |s, _| s.app_locked = false));
        }
        if action != "confirm" {
            assert_eq!(fs::read(&target).unwrap(), before);
        }
    }
    assert_eq!(fs::read_to_string(file).unwrap(), input);
    app.quit();
    let cold = FileVaultStore::with_dir(local).load_snapshot().unwrap();
    let rows = cold.payload.browser_bookmarks.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].host_id.as_deref(), Some("west"));
}
