use crate::chrome::vault::notes::note_block_editor_text_point;
use crate::shell::ui_test_support::{click, offline_window};
use crate::shell::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn notes_dollar_math_saved_through_toolbar_insert_and_undo_redo() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let raw = "body\n\n$$\nx^2\n$$\n\n~~~~\nx^2\n~~~~";
    ui.simulate_resize(gpui_kit::size(px(1350.), px(920.)));
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.notes = serde_json::from_value(serde_json::json!([
                {"id":"a","title":"Math fixture","content":raw,"createdAt":1,"updatedAt":2,"order":10}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.vault_subpages.notes = vault.to_ui_subpages().notes;
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_nav_section = VaultNavSection::Notes;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let saved = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
        ui.run_until_parked();
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages()
            .notes
            .notes[0]
            .markdown
            .clone()
    };
    click(&mut ui, "note-item-a");
    click(&mut ui, "note-live-preview-canvas");
    assert_eq!(saved(&mut ui), raw);
    assert!(ui.debug_bounds("note-dollar-block").is_some());
    assert!(ui.debug_bounds("note-formula-preview").is_none());
    ui.update(|w, cx| {
        let rev = shell.read(cx).vault_subpages.notes.editor_rev;
        note_block_editor_text_point(
            w.window_handle().window_id(),
            "a",
            rev,
            "live",
            "body",
            w,
            cx,
        )
        .unwrap();
    });
    ui.simulate_input("Z");
    let typed = raw.replace("body", "boZdy");
    assert_eq!(saved(&mut ui), typed);
    ui.simulate_keystrokes("shift-left");
    click(&mut ui, "note-fmt-math");
    let inserted = saved(&mut ui);
    assert!(ui.debug_bounds("note-dollar-block").is_some());
    assert!(ui.debug_bounds("note-formula-preview").is_some());
    assert!(inserted.contains("```latex\nZ\n```"), "{inserted:?}");
    assert!(
        inserted.contains("$$\nx^2\n$$\n\n~~~~\nx^2\n~~~~"),
        "{inserted:?}"
    );
    click(&mut ui, "note-fmt-undo");
    assert_eq!(saved(&mut ui).trim_end(), typed);
    click(&mut ui, "note-fmt-redo");
    assert_eq!(saved(&mut ui), inserted);
    click(&mut ui, "note-fmt-undo");
    click(&mut ui, "note-fmt-undo");
    assert_eq!(saved(&mut ui), raw);
    assert!(ui.debug_bounds("note-dollar-block").is_some());
    assert!(ui.debug_bounds("note-formula-preview").is_none());
    click(&mut ui, "note-toggle-preview");
    click(&mut ui, "note-mode-opt-Reading Mode");
    assert_eq!(saved(&mut ui), raw);
    assert!(ui.debug_bounds("note-dollar-block").is_some());
    assert!(ui.debug_bounds("note-fence-copy").is_some());
}
