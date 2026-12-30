use super::*;
use fence_spelling::FenceSpelling;
use netcatty_ui::markdown_editor::{EditOrigin, EditorCommand};

fn edit(source: &'static str) -> (BlockEditorModel, FenceSpelling) {
    let model = BlockEditorModel::from_markdown(source, Default::default()).unwrap();
    let spelling = FenceSpelling::capture(source.into(), &model).unwrap();
    (model, spelling)
}

fn first(model: &mut BlockEditorModel, offset: usize) {
    let id = model.document().leaves().next().unwrap().id();
    model
        .set_selection(BlockSelection::caret(BlockPosition::new(id, offset)))
        .unwrap();
}

fn restored(model: &BlockEditorModel, spelling: &FenceSpelling) -> String {
    let value = model.source();
    spelling.restore(model, &value).unwrap_or(value)
}

#[::core::prelude::v1::test]
fn notes_dollar_math_typing_heading_and_undo_keep_same_text_fences_distinct() {
    let raw = "Start\n\n$$\nx^2\n$$\n\n~~~~\nx^2\n~~~~\n\nEnd";
    let (mut model, spelling) = edit(raw);
    assert!(!model.source().contains("$$"));
    first(&mut model, 5);
    model.insert_text("β", EditOrigin::Typing).unwrap();
    let typed = raw.replace("Start", "Startβ");
    assert_eq!(restored(&model, &spelling).trim_end(), typed);
    model
        .run(EditorCommand::SetBlockKind(BlockKind::Heading { level: 2 }))
        .unwrap();
    let heading = format!("## {typed}");
    assert_eq!(restored(&model, &spelling).trim_end(), heading);
    assert!(model.undo());
    assert_eq!(restored(&model, &spelling).trim_end(), typed);
    assert!(model.undo());
    assert_eq!(restored(&model, &spelling), raw);
    assert!(model.redo());
    assert_eq!(restored(&model, &spelling).trim_end(), typed);
}

#[::core::prelude::v1::test]
fn notes_dollar_math_insert_duplicate_fence_and_edit_body() {
    let raw = "$$\nx\n$$\n\nEnd";
    let (mut model, spelling) = edit(raw);
    first(&mut model, 1);
    model.insert_text("+1", EditOrigin::Typing).unwrap();
    assert_eq!(restored(&model, &spelling).trim_end(), "$$\nx+1\n$$\n\nEnd");
    assert!(model.undo());
    let last = model.document().last_caret();
    model.set_selection(BlockSelection::caret(last)).unwrap();
    assert!(model.paste_blocks("```\nx\n```").unwrap());
    let saved = restored(&model, &spelling);
    assert!(saved.starts_with("$$\nx\n$$"), "{saved}");
    assert!(saved.contains("```\nx\n```"), "{saved}");
    assert_eq!(saved.matches("$$").count(), 2);
    assert!(model.undo());
    assert_eq!(restored(&model, &spelling), raw);
}

#[::core::prelude::v1::test]
fn notes_dollar_math_ignores_literal_dollars_inside_code_and_language_edits() {
    let raw = "~~~~text\n$$\nx\n$$\n~~~~\n\n$$\ny\n$$";
    let (mut model, spelling) = edit(raw);
    first(&mut model, 0);
    model
        .run(EditorCommand::SetCodeBlock {
            lang: Some("tex".into()),
        })
        .unwrap();
    let saved = restored(&model, &spelling);
    assert_eq!(saved, raw.replace("text", "tex"));
    assert!(model.undo());
    assert_eq!(restored(&model, &spelling), raw);
}
