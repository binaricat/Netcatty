use crate::shell::ui_test_support::{click, offline_window};
use crate::shell::*;
use gpui_kit::test::TestWindowExt;

const URL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAECAIAAAA8r+mnAAAAEUlEQVR4nGN4y7scK2KgngQAN/o0IVbMUcUAAAAASUVORK5CYII=";

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
    });
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn notes_image_hover_edit_cancel_delete_and_undo_only_target_second_occurrence() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let tag = |alt: &str, w: u32| {
        format!(r#"<img height="40" width="{w}" alt="{alt}" title="Sample" src="{URL}" />"#)
    };
    let first = tag("First", 80);
    let second = tag("Second", 80);
    let initial = format!("{first}\n\n{second}");
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|w, cx| {
        w.activate_window();
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.notes = serde_json::from_value(serde_json::json!([
                {"id":"a","title":"Pictures","content":initial,"createdAt":1,"updatedAt":2,"order":10}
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
        frame(ui);
        VaultRuntime::open_in_dir(dir.path().to_owned(), true)
            .unwrap()
            .to_ui_subpages()
            .notes
            .notes[0]
            .markdown
            .clone()
    };
    click(&mut ui, "note-item-a");
    frame(&mut ui);
    let canvas = ui.debug_bounds("note-live-preview-canvas").unwrap();
    let hover = |ui: &mut VisualTestContext| {
        ui.simulate_mouse_move(
            canvas.origin + point(px(60.), px(114.)),
            None,
            Modifiers::default(),
        );
        frame(ui);
        assert!(ui.debug_bounds("note-image-delete").is_some(), "{canvas:?}");
        assert!(ui.debug_bounds("note-image-edit").is_some());
    };
    let edit = |ui: &mut VisualTestContext| {
        hover(ui);
        click(ui, "note-image-edit");
        frame(ui);
        assert!(
            ui.debug_bounds("note-insert-dialog").is_some(),
            "edit click did not open dialog"
        );
        ui.update(|w, cx| {
            let owner = w.window_handle().window_id();
            for (field, expected) in [
                ("text", "Second"),
                ("url", URL),
                ("title", "Sample"),
                ("width", "80"),
                ("height", "40"),
            ] {
                assert_eq!(
                    UiInputRegistry::value(owner, &format!("vault.notes.insert.{field}"), cx),
                    expected,
                    "{field}"
                );
            }
            UiInputRegistry::set_value("vault.notes.insert.text", "Changed", w, cx);
            UiInputRegistry::set_value("vault.notes.insert.width", "96", w, cx);
        });
    };
    edit(&mut ui);
    click(&mut ui, "note-insert-cancel");
    assert_eq!(saved(&mut ui), initial);
    edit(&mut ui);
    click(&mut ui, "note-insert-save");
    assert_eq!(
        saved(&mut ui).trim(),
        format!("{first}\n\n{}", tag("Changed", 96))
    );
    click(&mut ui, "note-fmt-undo");
    assert_eq!(saved(&mut ui).trim(), initial);
    hover(&mut ui);
    click(&mut ui, "note-image-delete");
    assert_eq!(saved(&mut ui).trim(), first);
    click(&mut ui, "note-fmt-undo");
    assert_eq!(saved(&mut ui).trim(), initial);

    let press = canvas.origin + point(px(45.), px(114.));
    let button = MouseButton::Left;
    ui.simulate_mouse_down(press, button, Default::default());
    ui.simulate_mouse_up(press, button, Default::default());
    frame(&mut ui);
    for handle in [
        "note-image-resize-n",
        "note-image-resize-ne",
        "note-image-resize-e",
        "note-image-resize-se",
        "note-image-resize-s",
        "note-image-resize-sw",
        "note-image-resize-w",
        "note-image-resize-nw",
    ] {
        assert!(ui.debug_bounds(handle).is_some(), "{handle}");
    }
    let start = ui.debug_bounds("note-image-resize-se").unwrap().center();
    let end = start + point(px(64.), px(16.));
    ui.simulate_mouse_down(start, button, Default::default());
    ui.simulate_mouse_move(end, Some(button), Default::default());
    assert_eq!(saved(&mut ui).trim(), initial);
    let preview = ui.debug_bounds("note-image-resize-se").unwrap().center();
    assert!(
        (preview.x - end.x).abs() < px(1.),
        "{start:?} -> {preview:?}"
    );
    ui.simulate_mouse_up(end, button, Default::default());
    let resized = tag("Second", 144).replace("height=\"40\"", "height=\"72\"");
    assert_eq!(saved(&mut ui).trim(), format!("{first}\n\n{resized}"));
    click(&mut ui, "note-fmt-undo");
    assert_eq!(saved(&mut ui).trim(), initial);
}
