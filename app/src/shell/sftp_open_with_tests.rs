use super::ui_test_support::{click, offline_window};
use super::*;
use crate::chrome::sftp::state::OpenEditorRequest;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn open_with_resizes_across_the_small_breakpoint_without_resetting_choice() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.editor_state
                .open_file_opener_dialog("notes.txt", "/notes.txt", "local", "Local");
            cx.notify();
        });
        window.render_frame(cx);
    });
    click(&mut ui, "file-opener-remember-row");
    for (width, expected) in [(390., 390.), (560., 512.), (640., 400.), (639., 512.)] {
        ui.simulate_resize(gpui_kit::size(px(width), px(760.)));
        ui.run_until_parked();
        ui.update(|window, cx| window.render_frame(cx));
        let dialog = ui.debug_bounds("file-opener-dialog").unwrap();
        let cancel = ui.debug_bounds("file-opener-cancel-btn").unwrap();
        assert_eq!(dialog.size.width, px(expected), "viewport {width}");
        assert_eq!(cancel.right(), dialog.right() - px(25.));
        if width < 640. {
            assert_eq!(cancel.left(), dialog.left() + px(25.));
        } else {
            assert!(cancel.left() > dialog.left() + px(25.));
        }
        ui.read(|cx| {
            let opener = shell.read(cx).editor_state.file_opener.as_ref().unwrap();
            assert!(!opener.remember_choice);
        });
    }
    click(&mut ui, "file-opener-cancel-btn");
    ui.read(|cx| assert!(shell.read(cx).editor_state.file_opener.is_none()));
}

#[::core::prelude::v1::test]
fn open_with_resets_choices_and_releases_cancelled_requests() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| s.set_active_tab_id(SFTP_TAB_ID.into()));
    });
    for (name, editable, remember) in [
        ("notes.txt", true, true),
        ("README", true, false),
        ("image.PNG", false, true),
    ] {
        ui.update(|window, cx| {
            shell.update(cx, |s, cx| {
                let request = OpenEditorRequest {
                    title: name.into(),
                    path: format!("/fixture/{name}"),
                    host_label: "Fixture".into(),
                    fs_key: "offline".into(),
                    owner_tab_id: "fixture".into(),
                    host_id: "fixture".into(),
                    size: 12,
                    encoding: "utf-8".into(),
                };
                s.open_sftp_editor(request, true, cx);
                let dialog = s.editor_state.file_opener.as_ref().unwrap();
                assert_eq!(dialog.file_name, name);
                assert_eq!(dialog.remember_choice, remember, "{name}");
                cx.notify();
            });
            window.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("file-opener-builtin-btn").is_some(), editable, "{name}");
        assert_eq!(ui.debug_bounds("file-opener-dialog").unwrap().size.width, px(400.0));
        assert_eq!(ui.debug_bounds("file-opener-system-app-btn").unwrap().size.height, px(48.0));
        click(&mut ui, "file-opener-system-app-btn");
        ui.update(|window, cx| window.render_frame(cx));
        click(&mut ui, "file-opener-remember-row");
        click(&mut ui, "file-opener-close-x");
        ui.update(|_, cx| {
            assert!(shell.read(cx).editor_state.file_opener.as_ref().unwrap().pending_picker.is_some());
        });
        app.simulate_path_prompt_response(|_| None);
        ui.run_until_parked();
        ui.update(|window, cx| {
            let s = shell.read(cx);
            let dialog = s.editor_state.file_opener.as_ref().unwrap();
            assert!(dialog.pending_picker.is_none());
            assert_eq!(dialog.remember_choice, remember);
            assert_eq!(s.editor_open_request.as_ref().unwrap().title, name);
            window.render_frame(cx);
        });
        click(&mut ui, "file-opener-cancel-btn");
        ui.update(|_, cx| {
            let s = shell.read(cx);
            assert!(s.editor_state.file_opener.is_none());
            assert!(s.editor_open_request.is_none());
            assert!(s.editor_state.last_file_opener_selection.is_none());
            assert!(s.settings_runtime.as_ref().unwrap().settings().extras.get("fileAssociations").is_none());
        });
    }
}

#[::core::prelude::v1::test]
fn open_with_remember_updates_live_settings_and_allows_immediate_removal() {
    use super::ui_test_support::{scroll_click, wait};
    use crate::chrome::editor::file_utils::saved_file_opener;
    use crate::chrome::sftp::state::LOCAL_FS_KEY;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.open_settings(w, cx);
        });
        shell.read(cx).settings_window(cx).unwrap()
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.simulate_resize(gpui_kit::size(px(980.), px(600.)));
    settings.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        w.render_frame(cx);
    });
    settings.simulate_keystrokes("ctrl-f");
    settings.simulate_input("SFTP File Associations");
    wait(&mut settings, "associations search", |ui| {
        ui.debug_bounds("settings-search-hit-sftp-file-associations-list").is_some()
    });
    click(&mut settings, "settings-search-hit-sftp-file-associations-list");
    wait(&mut settings, "empty list", |ui| ui.debug_bounds("sftp-assoc-empty").is_some());

    let open = |ui: &mut VisualTestContext, name: &str| {
        let path = root.path().join(name);
        std::fs::write(&path, "fixture").unwrap();
        ui.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.open_sftp_editor(OpenEditorRequest {
                    title: name.into(),
                    path: path.to_str().unwrap().into(),
                    host_label: "Local".into(),
                    fs_key: LOCAL_FS_KEY.into(),
                    owner_tab_id: "fixture".into(),
                    host_id: "fixture".into(),
                    size: 7,
                    encoding: "utf-8".into(),
                }, true, cx);
                cx.notify();
            });
            window.render_frame(cx);
        });
    };
    let close = |ui: &mut VisualTestContext| {
        wait(ui, "read real local file", |ui| {
            ui.read(|cx| shell.read(cx).editor_state.modal.as_ref()
                .is_some_and(|m| !m.loading && m.content == "fixture"))
        });
        click(ui, "editor-btn-modal-close");
    };
    let read = || SettingsRuntime::open_in_dir(root.path().into()).unwrap().settings().extras.clone();
    open(&mut main, "draft.TXT");
    click(&mut main, "file-opener-remember-row");
    click(&mut main, "file-opener-builtin-btn");
    close(&mut main);
    assert_eq!(saved_file_opener("draft.txt", &read()), None);

    open(&mut main, "draft.TXT");
    click(&mut main, "file-opener-builtin-btn");
    close(&mut main);
    assert_eq!(saved_file_opener("next.txt", &read()), Some("builtin-editor"));
    open(&mut main, "next.txt");
    close(&mut main);
    wait(&mut settings, "remembered association", |ui| ui.debug_bounds("sftp-assoc-rm-0").is_some());
    scroll_click(&mut settings, "sftp-assoc-rm-0");
    app.simulate_prompt_answer(
        settings.read(|cx| crate::chrome::i18n::Messages::current(cx).text("action.remove")),
    );
    wait(&mut settings, "removed", |ui| ui.debug_bounds("sftp-assoc-empty").is_some());
    assert_eq!(saved_file_opener("next.txt", &read()), None);
    open(&mut main, "next.txt");
    click(&mut main, "file-opener-cancel-btn");
}
