use super::ui_test_support::{click, offline_window, scroll_click, wait};
use super::*;
use crate::chrome::editor::file_utils::saved_file_opener;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn sftp_associations_legacy_dots_and_canonical_keys() {
    let mut settings = std::collections::BTreeMap::from([(
        "fileAssociations".to_owned(),
        serde_json::json!([
            {"extension":".YAML","opener":"legacy"},
            {"extension":"file","opener":"no-ext"},
        ]),
    )]);
    assert_eq!(saved_file_opener("run.yaml", &settings), Some("legacy"));
    assert_eq!(saved_file_opener(".env", &settings), Some("no-ext"));
    settings
        .get_mut("fileAssociations")
        .unwrap()
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"extension":"yaml","opener":"canonical"}));
    assert_eq!(saved_file_opener("RUN.YAML", &settings), Some("canonical"));
}

#[::core::prelude::v1::test]
fn sftp_associations_create_edit_confirm_remove_and_sync_default() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(980.), px(600.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    let read = || {
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .settings()
            .extras
            .clone()
    };
    ui.simulate_keystrokes("ctrl-f");
    ui.simulate_input("SFTP File Associations");
    wait(&mut ui, "associations search", |ui| {
        ui.debug_bounds("settings-search-hit-sftp-file-associations-list")
            .is_some()
    });
    click(&mut ui, "settings-search-hit-sftp-file-associations-list");
    wait(&mut ui, "empty list", |ui| {
        ui.debug_bounds("sftp-assoc-empty").is_some()
    });
    scroll_click(&mut ui, "sftp-ext-editor-trust-policy");
    click(&mut ui, "sftp-ext-editor-trust-policy-popover-option-2");
    assert_eq!(read()["externalEditor"]["defaultTrustPolicy"], "deny");
    // The desktop reader omits empty associations on the next read.
    SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap()
        .update_settings(|s| { s.extras.remove("fileAssociations"); }).unwrap();
    scroll_click(&mut ui, "sftp-assoc-toggle");
    scroll_click(&mut ui, "sftp-assoc-add-btn");
    assert!(ui.debug_bounds("sftp-assoc-error").is_some());
    scroll_click(&mut ui, "sftp-assoc-ext");
    ui.simulate_input("*.YAML");
    scroll_click(&mut ui, "sftp-assoc-opener");
    ui.simulate_input("Built-in Editor");
    scroll_click(&mut ui, "sftp-assoc-add-btn");
    assert_eq!(
        saved_file_opener("a.yaml", &read()),
        Some("Built-in Editor")
    );
    let path = root.path().join("Example Editor.app");
    // The optional GPUI add form also supports choosing an app without typing its path.
    scroll_click(&mut ui, "sftp-assoc-toggle");
    scroll_click(&mut ui, "sftp-assoc-ext");
    ui.simulate_input(".log");
    scroll_click(&mut ui, "sftp-assoc-browse");
    app.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    ui.run_until_parked();
    scroll_click(&mut ui, "sftp-assoc-add-btn");
    assert_eq!(saved_file_opener("sample.log", &read()), path.to_str());
    scroll_click(&mut ui, "sftp-assoc-rm-1");
    app.simulate_prompt_answer(
        ui.read(|cx| crate::chrome::i18n::Messages::current(cx).text("action.remove")),
    );
    ui.run_until_parked();
    assert_eq!(saved_file_opener("sample.log", &read()), None);
    scroll_click(&mut ui, "sftp-assoc-edit-0");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(
        saved_file_opener("a.yaml", &read()),
        Some("Built-in Editor")
    );
    scroll_click(&mut ui, "sftp-assoc-edit-0");
    app.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    ui.run_until_parked();
    assert_eq!(saved_file_opener("a.YAML", &read()), path.to_str());
    main.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sync_settings_from_disk(cx);
            assert_eq!(
                saved_file_opener(
                    "a.yaml",
                    &s.settings_runtime.as_ref().unwrap().settings().extras
                ),
                path.to_str()
            );
        })
    });
    scroll_click(&mut ui, "sftp-assoc-rm-0");
    app.simulate_prompt_answer(
        ui.read(|cx| crate::chrome::i18n::Messages::current(cx).text("common.cancel")),
    );
    ui.run_until_parked();
    assert_eq!(saved_file_opener("a.yaml", &read()), path.to_str());
    scroll_click(&mut ui, "sftp-assoc-rm-0");
    app.simulate_prompt_answer(
        ui.read(|cx| crate::chrome::i18n::Messages::current(cx).text("action.remove")),
    );
    wait(&mut ui, "removed", |ui| {
        ui.debug_bounds("sftp-assoc-empty").is_some()
    });
    assert_eq!(saved_file_opener("a.yaml", &read()), None);
    assert!(!read().contains_key("fileAssociations"));
    scroll_click(&mut ui, "sftp-default-opener");
    click(&mut ui, "sftp-default-opener-popover-option-2");
    app.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    wait(&mut ui, "selected application", |ui| {
        ui.debug_bounds("sftp-default-reselect").is_some()
    });
    assert_eq!(saved_file_opener("b.yaml", &read()), path.to_str());
    scroll_click(&mut ui, "sftp-default-reselect");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(saved_file_opener("b.yaml", &read()), path.to_str());
    scroll_click(&mut ui, "sftp-default-opener");
    click(&mut ui, "sftp-default-opener-popover-option-1");
    assert_eq!(saved_file_opener("b.yaml", &read()), Some("builtin-editor"));
    scroll_click(&mut ui, "sftp-default-opener");
    click(&mut ui, "sftp-default-opener-popover-option-0");
    assert_eq!(saved_file_opener("b.yaml", &read()), None);
}

#[::core::prelude::v1::test]
fn sftp_associations_editor_picker_custom_args_and_inactive_trust() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(980.), px(640.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    let saved = || {
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .settings()
            .extras.get("externalEditor").cloned().unwrap_or_default()
    };
    ui.simulate_keystrokes("ctrl-f");
    ui.simulate_input("Preferred editor");
    wait(&mut ui, "preferred editor", |ui| {
        ui.debug_bounds("settings-search-hit-external-editor-default")
            .is_some()
    });
    click(&mut ui, "settings-search-hit-external-editor-default");
    wait(&mut ui, "status", |ui| {
        ui.debug_bounds("sftp-editor-status").is_some()
    });
    let bundle = root.path().join("Example Editor.app");
    #[cfg(target_os = "macos")]
    std::fs::create_dir(&bundle).unwrap();
    #[cfg(not(target_os = "macos"))]
    std::fs::File::create_new(&bundle).unwrap();
    scroll_click(&mut ui, "sftp-editor-edit");
    let before = saved();
    assert!(before.is_null());
    ui.simulate_input("/tmp/discard");
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert_eq!(saved(), before);
    ui.simulate_keystrokes("enter");
    scroll_click(&mut ui, "sftp-editor-browse");
    app.simulate_path_prompt_response(|_| Some(vec![bundle.clone()]));
    ui.run_until_parked();
    assert_eq!(saved(), before);
    click(&mut ui, "sftp-editor-save");
    assert_eq!(
        saved()["editors"]["zed"]["executablePath"],
        bundle.to_str().unwrap()
    );
    scroll_click(&mut ui, "sftp-editor-edit");
    scroll_click(&mut ui, "sftp-editor-browse");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    click(&mut ui, "sftp-cancel");
    assert_eq!(
        saved()["editors"]["zed"]["executablePath"],
        bundle.to_str().unwrap()
    );
    scroll_click(&mut ui, "sftp-external-editor-preset");
    click(&mut ui, "sftp-external-editor-preset-popover-option-4");
    assert!(ui.debug_bounds("sftp-editor-status").is_none());
    scroll_click(&mut ui, "sftp-editor-edit");
    assert!(ui.debug_bounds("sftp-editor-custom-args").is_some());
    assert!(ui.debug_bounds("sftp-editor-reset").is_none());
    ui.update(|w, cx| UiInputRegistry::focus("settings.sftp.external_editor.args", w, cx));
    ui.simulate_keystrokes(super::ui_test_support::SELECT_ALL);
    ui.simulate_input("--path   {remotePath}");
    click(&mut ui, "sftp-editor-save");
    ui.run_until_parked();
    assert_eq!(
        saved()["editors"]["custom"]["customArgs"],
        serde_json::json!(["--path", "{remotePath}"])
    );
    scroll_click(&mut ui, "sftp-external-editor-preset");
    click(&mut ui, "sftp-external-editor-preset-popover-option-0");
    scroll_click(&mut ui, "sftp-editor-edit");
    scroll_click(&mut ui, "sftp-editor-reset");
    click(&mut ui, "sftp-editor-save");
    assert_eq!(saved()["editors"]["zed"]["executablePath"], "");
    scroll_click(&mut ui, "sftp-ext-editor-osc");
    assert_eq!(saved()["terminalRequestsEnabled"], false);
    scroll_click(&mut ui, "sftp-ext-editor-trust-policy");
    assert!(ui
        .debug_bounds("sftp-ext-editor-trust-policy-popover-option-1")
        .is_none());
    scroll_click(&mut ui, "sftp-ext-editor-osc");
    scroll_click(&mut ui, "sftp-ext-editor-trust-policy");
    click(&mut ui, "sftp-ext-editor-trust-policy-popover-option-1");
    assert_eq!(saved()["defaultTrustPolicy"], "allow");
}
