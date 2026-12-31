mod navigation;

use crate::shell::ui_test_support::{click, drag, offline_window};
use crate::shell::*;
use gpui_kit::test::TestWindowExt;

fn tree_fixture() -> (
    tempfile::TempDir,
    TestAppContext,
    Entity<NetcattyShell>,
    VisualTestContext,
) {
    tree_fixture_in(tempfile::tempdir().unwrap())
}

fn tree_fixture_in(dir: tempfile::TempDir) -> (
    tempfile::TempDir,
    TestAppContext,
    Entity<NetcattyShell>,
    VisualTestContext,
) {
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w,cx|{
        w.activate_window();
        shell.update(cx,|s,cx|{
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut data=vault.payload().clone();
            data.notes=serde_json::from_value(serde_json::json!([
                {"id":"b","title":"Beta","content":"two","createdAt":1,"updatedAt":2,"order":20},
                {"id":"a","title":"Alpha","content":"one","createdAt":1,"updatedAt":1,"order":10},
                {"id":"c","title":"Delta","content":"three","createdAt":1,"updatedAt":3,"group":"Systems","order":30}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.vault_subpages.notes=vault.to_ui_subpages().notes;
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_nav_section=VaultNavSection::Notes;
            cx.notify();
        });
        w.render_frame(cx);
    });
    (dir, app, shell, ui)
}

#[::core::prelude::v1::test]
fn notes_drag_reorders_and_moves_to_existing_folder_on_disk() {
    let (dir, app, shell, mut ui) = tree_fixture();
    let read = || {
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages()
            .notes
            .notes
    };
    assert_eq!(read()[0].id, "a");
    click(&mut ui, "notes-collapse-all");
    assert!(ui.debug_bounds("note-item-c").is_none());
    click(&mut ui, "notes-expand-all");
    assert!(ui.debug_bounds("note-item-c").is_some());
    drag(&mut ui, "note-item-a", "note-item-b", Some(true));
    let notes = read();
    assert_eq!(
        notes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["b", "a", "c"]
    );
    drag(&mut ui, "note-item-b", "note-group-Systems", None);
    let notes = read();
    assert_eq!(notes[0].group, "Systems");
    assert_eq!(notes[0].markdown, "two");
    drag(&mut ui, "note-item-c", "note-item-a", Some(false));
    let notes = read();
    assert_eq!(notes[1].id, "c");
    assert_eq!(notes[1].group, "");
    // Keep the body read-only but let the title be changed in Reading mode.
    use crate::chrome::vault::notes::{NoteEditorMode, NotesAction};
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages
                .notes
                .apply(NotesAction::SelectNote("a".into()));
            s.vault_subpages
                .notes
                .apply(NotesAction::SetEditorMode(NoteEditorMode::Reading));
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "note-title-input-wrap");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("Renamed");
    ui.run_until_parked();
    app.quit();
    let notes = read();
    assert_eq!(notes[2].title, "Renamed");
    assert_eq!(notes[2].markdown, "one");
}

#[::core::prelude::v1::test]
fn notes_tree_inline_rename_and_filter_preserve_active_markdown_and_selection() {
    use crate::chrome::vault::notes::NoteEditorMode;
    use crate::shell::ui_test_support::menu;
    let (dir, app, shell, mut ui) = tree_fixture();
    let read = || {
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages()
            .notes
            .notes
    };

    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    frame(&mut ui);
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Source Mode");
    frame(&mut ui);
    click(&mut ui, "note-source-canvas");
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("Body edited before rename");
    frame(&mut ui);
    assert_eq!(read()[0].markdown, "Body edited before rename");
    menu(&mut ui, "note-item-a");
    click(&mut ui, "note-row-act-rename");
    frame(&mut ui);
    assert!(ui.debug_bounds("notes-note-inline-rename").is_some());
    ui.simulate_input("  \u{feff}脚本 A\u{feff}  ");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert_eq!(read()[0].title, "脚本 A");
    assert_eq!(read()[0].markdown, "Body edited before rename");
    click(&mut ui, "note-row-menu-b");
    click(&mut ui, "note-row-act-rename");
    frame(&mut ui);
    ui.simulate_input("discard");
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("notes-note-inline-rename").is_none());
    assert_eq!(read()[1].title, "Beta");
    menu(&mut ui, "note-item-b");
    click(&mut ui, "note-row-act-rename");
    frame(&mut ui);
    ui.simulate_input("Server notes");
    ui.update(|w, cx| w.blur(cx));
    frame(&mut ui);
    assert_eq!(read()[1].title, "Server notes");
    ui.read(|cx| assert_eq!(shell.read(cx).vault_subpages.notes.selected_note_id, "a"));
    click(&mut ui, "notes-tree-search-toggle");
    frame(&mut ui);
    ui.simulate_input("SERVER\u{85}");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-b").is_none());
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("\u{feff}SERVER\u{feff}");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-a").is_none());
    assert!(ui.debug_bounds("note-item-b").is_some());
    click(&mut ui, "notes-tree-search-toggle");
    assert!(ui.debug_bounds("notes-tree-search-row").is_none());
    assert!(ui.debug_bounds("note-item-a").is_none());
    click(&mut ui, "notes-tree-search-toggle");
    frame(&mut ui);
    ui.simulate_keystrokes(select_all);
    ui.simulate_keystrokes("backspace");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-a").is_some());
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Reading Mode");
    frame(&mut ui);
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.editor_mode,
            NoteEditorMode::Reading
        )
    });
    click(&mut ui, "note-title-input-wrap");
    ui.simulate_keystrokes("end");
    ui.simulate_input("!");
    click(&mut ui, "note-item-b");
    frame(&mut ui);
    app.quit();
    let notes = read();
    assert_eq!(notes[0].title, "脚本 A!");
    assert_eq!(notes[0].markdown, "Body edited before rename");
    assert_eq!(notes[1].title, "Server notes");
    assert_eq!(notes[1].markdown, "two");
}

#[::core::prelude::v1::test]
fn notes_source_tab_and_toolbar_share_keyboard_undo() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    let check = |ui: &mut VisualTestContext, expected: &str| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).vault_subpages.notes.notes[0].markdown,
                expected
            )
        });
    };
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    let redo = if cfg!(target_os = "macos") {
        "cmd-shift-z"
    } else {
        "ctrl-y"
    };
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Source Mode");
    click(&mut ui, "note-source-canvas");
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("猫猫");
    check(&mut ui, "猫猫");
    ui.simulate_keystrokes(select_all);
    click(&mut ui, "note-fmt-bold");
    check(&mut ui, "**猫猫**");
    ui.simulate_keystrokes(undo);
    check(&mut ui, "猫猫");
    click(&mut ui, "note-fmt-redo");
    check(&mut ui, "**猫猫**");
    click(&mut ui, "note-fmt-undo");
    check(&mut ui, "猫猫");
    ui.simulate_keystrokes(redo);
    check(&mut ui, "**猫猫**");
    // Source mode accepts Control shortcuts even when Command is native.
    for redo_key in ["ctrl-shift-z", "ctrl-y"] {
        ui.simulate_keystrokes("ctrl-z");
        check(&mut ui, "猫猫");
        ui.simulate_keystrokes(redo_key);
        check(&mut ui, "**猫猫**");
    }
    // The redo snapshot selects the original text inside the Markdown markers.
    ui.simulate_input("新");
    check(&mut ui, "**新**");
    ui.simulate_keystrokes(undo);
    check(&mut ui, "**猫猫**");
    for key in ["tab", "shift-tab"] {
        ui.simulate_keystrokes(select_all);
        ui.simulate_keystrokes(key);
        check(&mut ui, "  ");
        ui.simulate_keystrokes(undo);
        check(&mut ui, "**猫猫**");
    }
    ui.simulate_keystrokes(select_all);
    ui.simulate_input("(");
    check(&mut ui, "(");
}

#[::core::prelude::v1::test]
fn notes_format_overflow_tracks_actual_row_and_preserves_the_source_selection() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    let resize = |ui: &mut VisualTestContext, width| {
        ui.simulate_resize(gpui_kit::size(px(width), px(920.)));
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            });
        }
    };
    resize(&mut ui, 1350.);
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Source Mode");
    let wide = ui.debug_bounds("note-format-row").unwrap();
    let chrome = 1350. - f32::from(wide.size.width);
    assert!(ui.debug_bounds("note-fmt-image").is_some());
    assert!(ui.debug_bounds("note-fmt-more").is_none());
    resize(&mut ui, chrome + 320.);
    let row = ui.debug_bounds("note-format-row").unwrap();
    let title = ui.debug_bounds("note-title-input-wrap").unwrap();
    assert!(title.size.width > px(64.), "{title:?}");
    assert!(ui.debug_bounds("note-tree-toggle").unwrap().right() <= title.left());
    assert!(ui.debug_bounds("note-width-toggle").unwrap().right() < row.right());
    let more = ui.debug_bounds("note-fmt-more").unwrap();
    assert!(more.right() <= row.right(), "{more:?} {row:?}");
    assert!(ui.debug_bounds("note-fmt-code").is_some());
    assert!(ui.debug_bounds("note-fmt-bullet").is_none(), "{row:?}");
    click(&mut ui, "note-source-canvas");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    click(&mut ui, "note-fmt-more");
    let menu = ui.debug_bounds("note-format-options").unwrap();
    for tool in [
        "note-fmt-bullet",
        "note-fmt-number",
        "note-fmt-task",
        "note-fmt-quote",
        "note-fmt-codeblock",
        "note-fmt-math",
        "note-fmt-table",
        "note-fmt-divider",
        "note-fmt-link",
        "note-fmt-image",
    ] {
        let item = ui.debug_bounds(tool).unwrap();
        assert!(menu.contains(&item.center()), "{menu:?} {item:?}");
    }
    click(&mut ui, "note-fmt-image");
    assert!(ui.debug_bounds("note-format-options").is_none());
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].markdown,
            "![one](https://)"
        )
    });
    click(&mut ui, "note-fmt-undo");
    click(&mut ui, "note-fmt-more");
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("note-format-options").is_none());
    click(&mut ui, "note-fmt-more");
    resize(&mut ui, chrome + 26.);
    let narrow = ui.debug_bounds("note-format-row").unwrap();
    assert!(narrow.size.width <= px(27.), "{narrow:?}");
    assert!(ui.debug_bounds("note-fmt-undo").unwrap().top() > narrow.bottom());
    click(&mut ui, "note-fmt-heading");
    assert!(ui.debug_bounds("note-format-options").is_some());
    click(&mut ui, "note-heading-opt-h1");
    assert!(ui.debug_bounds("note-format-options").is_none());
    ui.read(|cx| {
        assert!(
            shell.read(cx).vault_subpages.notes.notes[0]
                .markdown
                .contains("\n# ")
        )
    });
    click(&mut ui, "note-fmt-more");
    click(&mut ui, "note-fmt-typography");
    assert!(ui.debug_bounds("note-format-options").is_some());
    click(&mut ui, "note-body-size-12");
    assert!(ui.debug_bounds("note-format-options").is_none());
    ui.read(|cx| assert_eq!(shell.read(cx).vault_subpages.notes.editor_font_size_px, 12.));
    click(&mut ui, "note-fmt-more");
    resize(&mut ui, 1350.);
    assert!(ui.debug_bounds("note-fmt-image").is_some());
    assert!(ui.debug_bounds("note-fmt-more").is_none());
    assert!(ui.debug_bounds("note-format-options").is_none());
    ui.read(|cx| assert!(!shell.read(cx).vault_subpages.notes.format_menu_open));
}

#[::core::prelude::v1::test]
fn notes_linked_hosts_are_scoped_to_the_note_row_menu() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.notes.notes[0]
                .linked_host_ids
                .push(("atlas".into(), "Atlas".into()));
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "note-item-a");
    assert!(ui.debug_bounds("note-link-atlas").is_none());
    click(&mut ui, "note-row-menu-a");
    assert!(ui.debug_bounds("note-link-atlas").is_some());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "note-row-menu-b");
    assert!(ui.debug_bounds("note-row-act-rename").is_some());
    assert!(ui.debug_bounds("note-link-atlas").is_none());
}

#[::core::prelude::v1::test]
fn notes_live_marks_and_math_follow_selection_and_undo() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1350.), px(920.)));
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
    };
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    let all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    for (id, marked) in [
        ("note-fmt-bold", "note-fmt-bold-active"),
        ("note-fmt-italic", "note-fmt-italic-active"),
        ("note-fmt-strike", "note-fmt-strike-active"),
        ("note-fmt-underline", "note-fmt-underline-active"),
        ("note-fmt-code", "note-fmt-code-active"),
    ] {
        ui.simulate_keystrokes(all);
        click(&mut ui, id);
        frame(&mut ui);
        assert!(ui.debug_bounds(marked).is_some(), "{id}");
        click(&mut ui, id);
        frame(&mut ui);
        assert!(ui.debug_bounds(marked).is_none(), "{id}");
    }
    ui.simulate_keystrokes(all);
    ui.simulate_input("猫尾");
    ui.simulate_keystrokes("shift-left");
    frame(&mut ui);
    click(&mut ui, "note-fmt-math");
    frame(&mut ui);
    let body = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell.read(cx).vault_subpages.notes.notes[0]
                .markdown
                .clone()
        })
    };
    let math = body(&mut ui);
    assert!(
        math.contains("```latex\n尾\n```") && math.starts_with('猫'),
        "{math:?}"
    );
    click(&mut ui, "note-fmt-undo");
    frame(&mut ui);
    assert_eq!(body(&mut ui).trim(), "猫尾");
}

#[::core::prelude::v1::test]
fn notes_live_link_and_image_confirm_cancel_and_preserve_selection() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1350.), px(920.)));
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
    };
    let body = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell.read(cx).vault_subpages.notes.notes[0]
                .markdown
                .clone()
        })
    };
    let all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    ui.simulate_keystrokes(all);
    click(&mut ui, "note-fmt-link");
    frame(&mut ui);
    assert_eq!(body(&mut ui).trim(), "one");
    click(&mut ui, "note-insert-cancel");
    assert_eq!(body(&mut ui).trim(), "one");
    for (button, expected) in [
        ("note-fmt-link", "[one](https://example.invalid/x)"),
        ("note-fmt-image", "![one](https://example.invalid/x)"),
    ] {
        click(&mut ui, "note-live-preview-canvas");
        ui.simulate_keystrokes(all);
        click(&mut ui, button);
        frame(&mut ui);
        ui.simulate_input("https://example.invalid/x");
        frame(&mut ui);
        ui.update(|w, cx| {
            if button == "note-fmt-image" {
                assert_eq!(
                    UiInputRegistry::value(
                        w.window_handle().window_id(),
                        "vault.notes.insert.text",
                        cx
                    ),
                    "one"
                );
            } else {
                assert!(
                    UiInputRegistry::input(
                        w.window_handle().window_id(),
                        "vault.notes.insert.text",
                        cx
                    )
                    .is_none()
                );
            }
            assert_eq!(
                UiInputRegistry::value(w.window_handle().window_id(), "vault.notes.insert.url", cx),
                "https://example.invalid/x"
            );
        });
        click(&mut ui, "note-insert-save");
        frame(&mut ui);
        assert_eq!(body(&mut ui).trim(), expected);
        click(&mut ui, "note-fmt-undo");
        frame(&mut ui);
        assert_eq!(body(&mut ui).trim(), "one");
    }
}

#[::core::prelude::v1::test]
fn notes_insert_rejects_stale_selection_and_dismisses_on_note_change() {
    use crate::chrome::vault::notes::{NotesAction, note_block_editor_text_point};
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1350.), px(920.)));
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    click(&mut ui, "note-fmt-link");
    ui.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        UiInputRegistry::set_value("vault.notes.insert.url", "https://example.invalid", w, cx);
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        note_block_editor_text_point(
            w.window_handle().window_id(),
            "a",
            rev,
            "live",
            "one",
            w,
            cx,
        );
    });
    click(&mut ui, "note-insert-save");
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
            "one"
        )
    });
    click(&mut ui, "note-fmt-image");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let notes = &mut s.vault_subpages.notes;
            assert!(notes.insert_dialog.is_some());
            notes.apply(NotesAction::SelectNote("b".into()));
            assert!(notes.insert_dialog.is_none());
            assert_eq!(notes.notes[1].markdown, "two");
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("note-insert-save").is_none());
}

#[::core::prelude::v1::test]
fn notes_dialog_titles_and_explicit_image_dimensions_survive_editor_serialization() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "note-item-a");
    for (button, sized, expected) in [
        (
            "note-fmt-link",
            false,
            r#"[one](https://example.invalid/x "Sample")"#,
        ),
        (
            "note-fmt-image",
            false,
            r#"![one](https://example.invalid/x "Sample")"#,
        ),
        (
            "note-fmt-image",
            true,
            r#"<img height="40" width="80" alt="one" title="Sample" src="https://example.invalid/x" />"#,
        ),
    ] {
        click(&mut ui, "note-live-preview-canvas");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        click(&mut ui, button);
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
            UiInputRegistry::set_value(
                "vault.notes.insert.url",
                "https://example.invalid/x",
                w,
                cx,
            );
            UiInputRegistry::set_value("vault.notes.insert.title", "Sample", w, cx);
            if sized {
                UiInputRegistry::set_value("vault.notes.insert.width", "80", w, cx);
                UiInputRegistry::set_value("vault.notes.insert.height", "40", w, cx);
            }
            w.render_frame(cx);
        });
        let panel = ui.debug_bounds("note-insert-dialog").unwrap();
        if button == "note-fmt-image" {
            assert!((f32::from(panel.center().x) - 625.).abs() < 2., "{panel:?}");
            assert!((f32::from(panel.center().y) - 450.).abs() < 6., "{panel:?}");
        }
        click(&mut ui, "note-insert-save");
        ui.run_until_parked();
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
                expected
            )
        });
        let model = netcatty_ui::markdown_editor::BlockEditorModel::from_markdown(
            expected,
            Default::default(),
        )
        .unwrap();
        assert_eq!(model.source().trim(), expected);
        if sized {
            let leaf = model.document().leaves().next().unwrap();
            assert_eq!(leaf.kind(), netcatty_ui::markdown_editor::BlockKind::Paragraph);
            assert_eq!(leaf.text(), Some("\u{fffc}"));
        }
        click(&mut ui, "note-fmt-undo");
        ui.run_until_parked();
        ui.read(|cx| {
            assert_eq!(
                shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
                "one"
            )
        });
    }
}

#[::core::prelude::v1::test]
fn notes_link_shortcut_edits_the_link_at_the_caret() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.notes.notes[0].markdown =
                r#"[earlier](https://old.invalid "Other") 猫 [site](https://old.invalid "Old") after"#.into();
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        crate::chrome::vault::notes::note_block_editor_text_point(
            w.window_handle().window_id(),
            "a",
            rev,
            "live",
            "site",
            w,
            cx,
        )
        .unwrap();
        w.render_frame(cx);
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-k"
    } else {
        "ctrl-k"
    });
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        assert!(
            shell.read(cx).vault_subpages.notes.insert_dialog.is_some(),
            "missing shortcut dialog, palette open = {}", shell.read(cx).quick_switcher_open
        );
        let owner = w.window_handle().window_id();
        for (key, expected) in [
            ("url", "https://old.invalid"),
            ("title", "Old"),
            ("text", "site"),
        ] {
            assert_eq!(
                UiInputRegistry::value(owner, &format!("vault.notes.insert.{key}"), cx),
                expected,
                "{key}"
            );
        }
        UiInputRegistry::set_value("vault.notes.insert.url", "https://new.invalid", w, cx);
        UiInputRegistry::set_value("vault.notes.insert.title", "New", w, cx);
    });
    click(&mut ui, "note-insert-save");
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
            r#"[earlier](https://old.invalid "Other") 猫 [site](https://new.invalid "New") after"#
        )
    });
}

#[::core::prelude::v1::test]
fn notes_html_paste_keeps_the_clipboard_and_selection_undo() {
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    let raw = "<strong>猫</strong>";
    ui.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(raw.to_owned())));
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a cmd-v"
    } else {
        "ctrl-a ctrl-v"
    });
    ui.run_until_parked();
    ui.update(|_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(raw)
        );
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
            "**猫**"
        );
    });
    click(&mut ui, "note-fmt-undo");
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].markdown.trim(),
            "one"
        )
    });
}

#[::core::prelude::v1::test]
fn notes_tag_inline_focus_blur_exact_values_cancel_and_remove_survive_reopen() {
    let (dir, app, _shell, mut ui) = tree_fixture();
    let tags = || {
        let page = VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages();
        assert!(page.notes.notes[1].tags.is_empty());
        page.notes.notes[0].tags.clone()
    };
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    frame(&mut ui);
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-add-tag-pill");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-add-tag-inline").is_some());
    assert!(tags().is_empty());
    ui.simulate_input("\u{feff}");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-add-tag-inline").is_some());
    assert!(tags().is_empty());
    ui.simulate_input("  #Ops  \u{feff}");
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert_eq!(tags(), ["#Ops"]);
    for raw in ["OPS", "ops", " ops "] {
        click(&mut ui, "note-add-tag-pill");
        ui.simulate_input(raw);
        ui.update(|w, cx| w.blur(cx));
        frame(&mut ui);
        assert!(ui.debug_bounds("note-add-tag-inline").is_none());
    }
    assert_eq!(tags(), ["#Ops", "OPS", "ops"]);
    click(&mut ui, "note-add-tag-pill");
    ui.simulate_input("discard");
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-add-tag-inline").is_none());
    click(&mut ui, "note-rm-tag-a-OPS");
    frame(&mut ui);
    assert_eq!(tags(), ["#Ops", "ops"]);
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_new_folder_selects_localized_name_and_commits_nested_paths_on_blur() {
    let dir = tempfile::tempdir().unwrap();
    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().to_owned())
        .unwrap()
        .update_settings(|s| s.ui_language = "zh-CN".into())
        .unwrap();
    let (dir, app, shell, mut ui) = tree_fixture_in(dir);
    let groups = || {
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .payload()
            .note_groups
            .clone()
    };
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    frame(&mut ui);
    click(&mut ui, "note-item-a");
    let initial = groups();
    for (text, key) in [("cancel", "escape"), ("  / / ", "enter"), ("   ", "enter")] {
        click(&mut ui, "notes-new-folder");
        frame(&mut ui);
        assert!(ui.debug_bounds("notes-new-folder-input").is_some());
        ui.simulate_input(text);
        ui.simulate_keystrokes(key);
        frame(&mut ui);
        assert!(ui.debug_bounds("notes-new-folder-input").is_none());
        assert_eq!(groups(), initial);
    }
    click(&mut ui, "notes-new-folder");
    frame(&mut ui);
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.folder_rev;
        let key = format!("vault.notes.folder.{rev}.name");
        assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), &key, cx), "新建文件夹");
    });
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(groups().iter().any(|p| p == "新建文件夹"), "{:?}", groups());
    click(&mut ui, "notes-expand-all");
    click(&mut ui, "note-item-c");
    click(&mut ui, "notes-new-folder");
    frame(&mut ui);
    ui.simulate_input(" 子组 / 详情 ");
    ui.update(|w, cx| w.blur(cx));
    frame(&mut ui);
    let saved = groups();
    for expected in ["Systems", "Systems/子组", "Systems/子组/详情"] {
        assert_eq!(saved.iter().filter(|p| p.as_str() == expected).count(), 1);
    }
    assert!(ui.debug_bounds("notes-new-folder-input").is_none());
    ui.read(|cx| {
        let notes = &shell.read(cx).vault_subpages.notes;
        assert_eq!(notes.selected_group.as_deref(), Some("Systems/子组/详情"));
        assert!(notes.selected_note_id.is_empty());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_tree_enter_preserves_selected_titles_and_group_names() {
    use crate::shell::ui_test_support::menu;
    let (dir, app, _shell, mut ui) = tree_fixture();
    let read = || {
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages()
            .notes
            .notes
    };
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    frame(&mut ui);
    for (typed, expected) in [(None, "Alpha"), (Some("名称 Beta"), "名称 Beta")] {
        menu(&mut ui, "note-item-a");
        click(&mut ui, "note-row-act-rename");
        frame(&mut ui);
        assert!(ui.debug_bounds("notes-note-inline-rename").is_some());
        if let Some(name) = typed {
            ui.simulate_input(name);
            ui.simulate_keystrokes("shift-left");
        }
        ui.simulate_keystrokes("enter");
        frame(&mut ui);
        assert!(ui.debug_bounds("notes-note-inline-rename").is_none());
        assert_eq!(read()[0].title, expected);
        assert_eq!(read()[0].markdown, "one");
    }

    menu(&mut ui, "note-group-Systems");
    click(&mut ui, "notes-group-rename");
    frame(&mut ui);
    assert!(ui.debug_bounds("notes-group-inline-rename").is_some());
    ui.simulate_input("Systems updated");
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert_eq!(read()[2].group, "Systems updated");
    assert!(ui.debug_bounds("notes-group-inline-rename").is_none());

    click(&mut ui, "note-item-a");
    click(&mut ui, "note-add-tag-pill");
    ui.simulate_input("Ops");
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert_eq!(read()[0].tags, ["Ops"]);
    assert!(ui.debug_bounds("note-add-tag-inline").is_none());
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_drag_last_note_to_root_and_release_folder_on_opposite_edge() {
    let (dir, app, shell, mut ui) = tree_fixture();
    let read = || VaultRuntime::open_in_dir(dir.path().to_owned(), true).unwrap();
    click(&mut ui, "notes-expand-all");
    drag(&mut ui, "note-item-c", "note-item-a", Some(false));
    let after = read();
    assert!(after.payload().note_groups.is_empty());
    assert_eq!(after.to_ui_subpages().notes.notes[0].id, "c");
    assert!(ui.debug_bounds("note-group-Systems").is_none());

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.note_groups = vec!["Alpha".into(), "Beta".into()];
            vault.replace_payload(data).unwrap();
            s.vault_subpages.notes = vault.to_ui_subpages().notes;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let start = ui.debug_bounds("note-group-Alpha").unwrap().center();
    let target = ui.debug_bounds("note-group-Beta").unwrap();
    ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
    ui.simulate_event(MouseDownEvent {
        position: start, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    for position in [start + point(px(8.), px(1.)), target.center()] {
        ui.simulate_event(MouseMoveEvent {
            position, pressed_button: Some(MouseButton::Left), ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    // No final MouseMove: releasing on the lower edge must not nest Alpha.
    ui.simulate_event(MouseUpEvent {
        position: point(target.center().x, target.bottom() - px(8.)),
        button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    ui.run_until_parked();
    assert_eq!(read().payload().note_groups, ["Beta", "Alpha"]);
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_tree_search_enter_preserves_filter_and_live_title_selection() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    click(&mut ui, "notes-collapse-all");
    click(&mut ui, "notes-tree-search-toggle");
    frame(&mut ui);
    ui.simulate_input("Systems");
    frame(&mut ui);
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-c").is_some());
    assert!(ui.debug_bounds("note-item-a").is_none());
    ui.simulate_input("Alpha");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-a").is_some());
    assert!(ui.debug_bounds("note-item-c").is_none());

    click(&mut ui, "notes-tree-search-clear");
    frame(&mut ui);
    assert!(ui.debug_bounds("notes-tree-search-clear").is_none());
    ui.read(|cx| assert!(shell.read(cx).vault_subpages.notes.search_query.is_empty()));
    ui.simulate_input("Alpha");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-item-a").is_some());
    assert!(ui.debug_bounds("note-item-c").is_none());

    click(&mut ui, "note-item-a");
    click(&mut ui, "note-title-input-wrap");
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes("enter");
    frame(&mut ui);
    ui.read(|cx| assert_eq!(shell.read(cx).vault_subpages.notes.notes[0].title, "Alpha"));
    ui.simulate_input("Alpha replacement");
    frame(&mut ui);
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).vault_subpages.notes.notes[0].title,
            "Alpha replacement"
        )
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_live_host_picker_handles_navigation_before_block_editor() {
    use crate::chrome::vault::notes::NoteHostCandidate;
    let (_dir, _app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1350.), px(920.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_subpages.notes.hosts = (0..8)
                .map(|i| NoteHostCandidate {
                    id: format!("id{i}"),
                    label: format!("Étage{i}"),
                    hostname: format!("host{i}.invalid"),
                    username: String::new(),
                    port: 22,
                    protocol: "ssh".into(),
                    tags: vec![],
                })
                .collect();
            cx.notify();
        });
        w.render_frame(cx);
    });
    let frame = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
    };
    let body = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).vault_subpages.notes.notes[0].markdown.clone())
    };
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    for (query, navigate, accept, index) in [("猫 @", "up", "enter", 7), ("猫 /ét", "down", "tab", 1)] {
        ui.simulate_keystrokes(all);
        ui.simulate_input(query);
        frame(&mut ui);
        assert!(ui.debug_bounds("note-host-picker-item-0").is_some(), "{query}");
        ui.simulate_keystrokes(navigate);
        frame(&mut ui);
        frame(&mut ui);
        let list = ui.debug_bounds("note-host-picker-list").unwrap();
        let item = if index == 7 { "note-host-picker-item-7" } else { "note-host-picker-item-1" };
        let row = ui.debug_bounds(item).unwrap();
        assert!(row.top() >= list.top() && row.bottom() <= list.bottom(), "{row:?} {list:?}");
        ui.simulate_keystrokes(accept);
        frame(&mut ui);
        assert_eq!(body(&mut ui).trim(), format!("猫 [Étage{index}](ssh://host{index}.invalid)"));
        assert!(ui.debug_bounds("note-host-picker-item-0").is_none());
    }
    ui.simulate_keystrokes(all);
    ui.simulate_input("@host");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-host-picker-item-0").is_some());
    ui.simulate_keystrokes("escape");
    frame(&mut ui);
    assert!(ui.debug_bounds("note-host-picker-item-0").is_none());
    assert_eq!(body(&mut ui).trim(), "@host");
}

#[::core::prelude::v1::test]
fn notes_layout_controls_preserve_document_and_restore_preferences() {
    use crate::chrome::vault::notes::NotesLayout;
    let (dir, app, shell, mut ui) = tree_fixture();
    ui.simulate_resize(gpui_kit::size(px(1800.), px(960.)));
    ui.run_until_parked();
    click(&mut ui, "note-item-a");
    let rev = ui.read(|cx| shell.read(cx).vault_subpages.notes.editor_rev);
    let canvas = "note-live-preview-canvas";
    let search = ui.debug_bounds("notes-tree-search-toggle").unwrap();
    let close = ui.debug_bounds("note-tree-toggle").unwrap();
    assert_eq!(search.top(), close.top());
    assert!(close.left() >= ui.debug_bounds("notes-collapse-all").unwrap().right());
    let wide = ui.debug_bounds(canvas).unwrap();
    assert!(close.right() <= wide.left());
    assert!(wide.size.width > px(864.));
    click(&mut ui, "note-width-toggle");
    let column = ui.debug_bounds(canvas).unwrap();
    assert_eq!(column.size.width, px(864.));
    assert!((wide.center().x - column.center().x).abs() <= px(1.));
    click(&mut ui, "note-tree-toggle");
    assert!(ui.debug_bounds("notes-tree-search-toggle").is_none());
    let restore = ui.debug_bounds("note-tree-toggle").unwrap();
    assert_eq!(restore.size, gpui_kit::size(px(36.), px(36.)));
    assert_eq!(wide.right() - restore.right(), px(20.));
    assert_eq!(wide.bottom() - restore.bottom(), px(20.));
    let hidden = ui.debug_bounds(canvas).unwrap();
    assert_eq!(hidden.size.width, column.size.width);
    assert!(hidden.left() < column.left());
    click(&mut ui, "note-outline-toggle");
    assert!(ui.debug_bounds("note-outline").is_some());
    assert_eq!(ui.debug_bounds(canvas).unwrap().right() - ui.debug_bounds("note-tree-toggle").unwrap().right(), px(20.));
    assert_eq!(ui.debug_bounds(canvas).unwrap().size.width, column.size.width);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.notes.editor_rev), rev);
    click(&mut ui, "note-outline-close");
    for (label, id) in [
        ("note-mode-opt-Reading Mode", "note-reading-canvas"),
        ("note-mode-opt-Source Mode", "note-source-canvas"),
    ] {
        let mode = ui.debug_bounds("note-toggle-preview").unwrap();
        assert_eq!(mode.size, gpui_kit::size(px(32.), px(32.)));
        click(&mut ui, "note-toggle-preview");
        let option = ui.debug_bounds(label).unwrap();
        assert!(option.top() >= mode.bottom());
        assert!(option.left() <= mode.center().x && option.right() >= mode.center().x);
        click(&mut ui, label);
        assert_eq!(ui.debug_bounds("note-toggle-preview").unwrap(), mode);
        assert_eq!(ui.debug_bounds("note-tree-toggle").unwrap(), restore);
        assert_eq!(ui.debug_bounds(id).unwrap().size.width, column.size.width);
    }
    let saved = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
        .local_ui::<NotesLayout>(NotesLayout::STORAGE_KEY).unwrap();
    assert_eq!(saved(), NotesLayout { centered: true, tree_hidden: true });
    click(&mut ui, "note-tree-toggle");
    assert!(ui.debug_bounds("notes-tree-search-toggle").is_some());
    click(&mut ui, "note-width-toggle");
    assert_eq!(saved(), NotesLayout::default());
    assert_eq!(ui.debug_bounds("note-source-canvas").unwrap().size.width, wide.size.width);
    assert_eq!(ui.read(|cx| shell.read(cx).vault_subpages.notes.selected_note_id.clone()), "a");
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_tree_can_reopen_without_an_active_document_at_minimum_width() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    ui.update(|w, cx| {
        crate::ui_bridge::ResizeLayoutGlobal::set_notes_sidebar_width(160., cx);
        shell.update(cx, |s, cx| {
            s.vault_subpages.notes.notes.clear();
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    assert!(ui.debug_bounds("note-title-input-wrap").is_none());
    let search = ui.debug_bounds("notes-tree-search-toggle").unwrap();
    let close = ui.debug_bounds("note-tree-toggle").unwrap();
    assert!(close.right() - search.left() <= px(160.));
    assert!(close.left() >= ui.debug_bounds("notes-collapse-all").unwrap().right());
    click(&mut ui, "note-tree-toggle");
    assert!(ui.debug_bounds("notes-new").is_none());
    click(&mut ui, "note-tree-toggle");
    assert!(ui.debug_bounds("notes-new").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_title_wraps_away_from_actions_and_shrinks_after_editing() {
    let (_dir, app, shell, mut ui) = tree_fixture();
    let settle = |ui: &mut VisualTestContext| {
        for _ in 0..4 {
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            });
        }
    };
    ui.simulate_resize(gpui_kit::size(px(1040.), px(900.)));
    click(&mut ui, "note-item-a");
    settle(&mut ui);
    let title = "note-title-input-wrap";
    let single = ui.debug_bounds(title).unwrap();
    let top = ui.debug_bounds("note-width-toggle").unwrap().top();
    let tag = ui.debug_bounds("note-add-tag-pill").unwrap();
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    click(&mut ui, title);
    ui.simulate_keystrokes(all);
    let long = "阅读体验 · 中文与 English 混排时的字距、行高和段落节奏，标题也可以自然换行";
    ui.simulate_input(long);
    settle(&mut ui);
    let wrapped = ui.debug_bounds(title).unwrap();
    let button = ui.debug_bounds("note-width-toggle").unwrap();
    assert!(wrapped.size.height > single.size.height, "{wrapped:?} {single:?}");
    assert!(wrapped.right() + px(10.) <= button.left());
    assert_eq!(button.top(), top);
    assert!(ui.debug_bounds("note-add-tag-pill").unwrap().top() > tag.top());
    ui.read(|cx| assert_eq!(shell.read(cx).vault_subpages.notes.notes[0].title, long));
    ui.simulate_keystrokes(all);
    ui.simulate_input("Short");
    settle(&mut ui);
    assert_eq!(ui.debug_bounds(title).unwrap().size.height, single.size.height);
    app.quit();
}

#[::core::prelude::v1::test]
fn notes_header_tracks_body_scroll_and_returns_to_top_in_all_modes() {
    use crate::chrome::vault::notes::{NoteEditorMode, NotesAction};
    let (_dir, app, shell, mut ui) = tree_fixture();
    let settle = |ui: &mut VisualTestContext| {
        for _ in 0..4 {
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
            });
        }
    };
    let scroll = |ui: &mut VisualTestContext, canvas: &'static str, dy| {
        let position = ui.debug_bounds(canvas).unwrap().center();
        ui.simulate_event(gpui_kit::ScrollEvent {
            position,
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
        settle(ui);
    };
    ui.update(|_, cx| cx.set_reduce_motion(false));
    let finish_fade = |ui: &mut VisualTestContext| {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
        settle(ui);
    };
    let button = "note-back-to-top";
    let header = "note-header";
    let text = "# Heading\n\nA paragraph for scrolling.\n\n".repeat(60);
    for (mode, canvas) in [
        (NoteEditorMode::Reading, "note-reading-canvas"),
        (NoteEditorMode::LivePreview, "note-live-preview-canvas"),
        (NoteEditorMode::Source, "note-source-canvas"),
    ] {
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            let notes = &mut s.vault_subpages.notes;
            notes.apply(NotesAction::SelectNote("a".into()));
            notes.apply(NotesAction::UpdateNoteMarkdown("a".into(), text.clone()));
            notes.apply(NotesAction::SetEditorMode(mode));
            cx.notify();
        }));
        settle(&mut ui);
        let positions = |ui: &mut VisualTestContext| {
            [header, "note-title-input-wrap", "note-toggle-preview", "note-add-tag-pill"]
                .map(|id| ui.debug_bounds(id).unwrap())
        };
        let original = positions(&mut ui);
        let height = original[0].size.height;
        assert!(height > px(0.));
        assert!(ui.debug_bounds(button).is_none());
        let top = ui.debug_bounds(canvas).unwrap().top();
        scroll(&mut ui, canvas, -40.);
        finish_fade(&mut ui);
        assert_eq!(ui.debug_bounds(canvas).unwrap().top(), top);
        assert_eq!(positions(&mut ui), original, "the header must fade in place in {mode:?}");
        let body = ui.debug_bounds(canvas).unwrap();
        let back = ui.debug_bounds(button).unwrap();
        assert!(body.contains(&back.center()));
        assert_eq!(body.right() - back.right(), px(20.));
        assert_eq!(body.bottom() - back.bottom(), px(20.));
        click(&mut ui, "note-tree-toggle");
        settle(&mut ui);
        let restore = ui.debug_bounds("note-tree-toggle").unwrap();
        let raised = ui.debug_bounds(button).unwrap();
        assert_eq!(restore, back);
        assert_eq!(raised.left(), restore.left());
        assert_eq!(restore.top() - raised.bottom(), px(8.));
        let collapsed = positions(&mut ui);
        scroll(&mut ui, canvas, -450.);
        assert_eq!(positions(&mut ui), collapsed);
        finish_fade(&mut ui);
        assert_eq!(ui.debug_bounds(canvas).unwrap().top(), top - height, "{mode:?}");
        assert!(ui.debug_bounds(button).is_some());
        click(&mut ui, button);
        settle(&mut ui);
        finish_fade(&mut ui);
        assert_eq!(ui.debug_bounds(canvas).unwrap().top(), top);
        assert!(ui.debug_bounds(button).is_none(), "{mode:?}");
        assert_eq!(ui.debug_bounds("note-tree-toggle").unwrap(), restore);
        click(&mut ui, "note-tree-toggle");
        settle(&mut ui);
        assert_eq!(positions(&mut ui), original);
        scroll(&mut ui, canvas, -250.);
        click(&mut ui, "note-item-b");
        settle(&mut ui);
        scroll(&mut ui, canvas, -250.);
        assert!(ui.debug_bounds(button).is_none(), "short note in {mode:?}");
        assert_eq!(ui.debug_bounds(header).unwrap().size.height, height);
    }
    app.quit();
}
