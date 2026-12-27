use super::*;

#[::core::prelude::v1::test]
fn bookmark_collision_move_rename_and_remove_only_the_selected_scope() {
    use netcatty_domain::models::SftpBookmark;
    let root = tempfile::tempdir().unwrap();
    let mut prefs = SettingsRuntime::open_in_dir(root.path().join("profile")).unwrap();
    prefs.update_local_ui("netcatty_sftp_local_bookmarks_v1", |raw: &mut serde_json::Value| {
        *raw = serde_json::json!([
            {"id":"same","label":"Local","path":"/local"},
            {"id":"other","label":"Other","path":"/other"}
        ]);
    }).unwrap();
    prefs.update_settings(|s| {
        s.sftp_global_bookmarks = vec![SftpBookmark {
            id: "same".into(),
            label: "Global".into(),
            path: "/global".into(),
            global: Some(true),
        }];
    }).unwrap();
    drop(prefs);
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-manage-left");
    assert!(ui.debug_bounds("sftp-bm-down-left-0").is_none());
    assert!(ui.debug_bounds("sftp-bm-up-left-1").is_none());
    click(&mut ui, "sftp-bm-down-left-1");
    click(&mut ui, "sftp-bm-rename-left-2");
    assert!(ui.debug_bounds("sftp-bm-editor-left-0").is_none());
    assert!(ui.debug_bounds("sftp-bm-editor-left-2").is_some());
    ui.simulate_keystrokes("w o r k enter");
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.local_bookmarks[1].label, "work");
        assert_eq!(state.global_bookmarks[0].label, "Global");
    });
    click(&mut ui, "sftp-bm-del-left-0");
    click(&mut ui, "sftp-bm-confirm");
    let (_again, reopened, ui2) = fixture(root.path(), false);
    ui2.read(|cx| {
        let state = &reopened.read(cx).sftp_state;
        assert!(state.global_bookmarks.is_empty());
        assert_eq!(state.left.bookmarks.len(), 2);
        assert_eq!(state.left.bookmarks[1].id, "same");
        assert_eq!(state.left.bookmarks[1].label, "work");
        assert_eq!(state.left.bookmarks[1].path, "/local");
    });
}

#[::core::prelude::v1::test]
fn bookmark_renaming_does_not_inherit_an_earlier_ime_session() {
    use crate::ui_bridge::UiInputRegistry;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-manage-left");
    click(&mut ui, "sftp-bm-rename-left-0");
    let bounds = ui.debug_bounds("sftp-bm-editor-left-0").unwrap();
    let first = ui.update(|w, cx| {
        let field = UiInputRegistry::input(w.window_handle().window_id(), "sftp.bookmark.left", cx).unwrap();
        let mut ime = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, field.clone()), w);
        ime.compose_text(None, "mao", Some(3..3), cx);
        assert!(ime.marked_text_range(cx).is_some());
        field
    });
    let assert_editing = |ui: &mut VisualTestContext, key: &str| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let state = &shell.read(cx).sftp_state;
            assert!(matches!(&state.bookmark_menu, crate::chrome::sftp::state::BookmarkMenu::Rename { .. }),
                "{key}: {:?}, popup {:?}, marked {}", state.bookmark_menu, state.active_popover, first.read(cx).is_composing());
        });
        assert!(ui.debug_bounds("sftp-bm-editor-left-0").is_some(), "{key}");
    };
    ui.simulate_keystrokes("escape");
    assert_editing(&mut ui, "escape");
    // Escape can end the marked range. Exercise Enter with an active
    // composition, just as when the user selects a new IME candidate.
    ui.update(|w, cx| {
        let mut ime = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, first.clone()), w);
        ime.compose_text(None, "mao", Some(3..3), cx);
        assert!(ime.marked_text_range(cx).is_some());
    });
    ui.simulate_keystrokes("enter");
    assert_editing(&mut ui, "enter");
    ui.update(|w, cx| {
        let mut ime = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, first.clone()), w);
        ime.commit_text("猫", cx);
    });
    ui.run_until_parked();
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    click(&mut ui, "sftp-bm-rename-left-0");
    ui.update(|w, cx| {
        let next = UiInputRegistry::input(w.window_handle().window_id(), "sftp.bookmark.left", cx).unwrap();
        assert_ne!(first.entity_id(), next.entity_id());
        let mut ime = gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, first.clone()), w);
        ime.commit_text("旧", cx);
    });
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(shell.read(cx).sftp_state.local_bookmarks[0].label, "source");
    });
}

#[::core::prelude::v1::test]
fn bookmark_queued_change_cannot_start_or_replace_a_rename() {
    use crate::chrome::sftp::state::BookmarkMenu;
    let mut state = SftpWorkspaceState::seeded_for_test();
    let stale = uuid::Uuid::new_v4();
    let late = SftpAction::SetBookmarkDraft { edit: stale, draft: "old".into() };
    state.apply(SftpAction::BookmarkMenu(BookmarkMenu::Manage));
    state.apply(late.clone());
    assert!(matches!(state.bookmark_menu, BookmarkMenu::Manage));
    let current = uuid::Uuid::new_v4();
    state.apply(SftpAction::BookmarkMenu(BookmarkMenu::Rename {
        global: false,
        id: "same".into(),
        draft: "new".into(),
        edit: current,
    }));
    state.apply(late);
    assert!(matches!(&state.bookmark_menu,
        BookmarkMenu::Rename { draft, edit, .. } if *edit == current && draft == "new"));
}
