use super::*;

#[::core::prelude::v1::test]
fn scoped_replace_all_maps_captures_and_selection_across_crlf_segments() {
    let mut editor = CodeEditorState::default();
    let input = "猫🐾\r\n河";
    let gap = format!("|{input}|");
    let second = input.len() + gap.len();
    let text = format!("{input}{gap}{input}!");
    editor.open_file("a".into(), "/a".into(), "local".into(), text);
    editor.set_find_scope(Some(vec![0..input.len(), second..second + input.len()]));
    editor.apply(EditorAction::ToggleFindRegex);
    editor.apply(EditorAction::SetFindQuery(r"(猫🐾)\n(河)".into()));
    editor.apply(EditorAction::SetReplaceQuery(r"$2\n$1$1".into()));
    editor.apply(EditorAction::FindNext);
    editor.apply(EditorAction::ReplaceAll);

    let tab = editor.active_tab().unwrap();
    let output = "河\r\n猫🐾猫🐾";
    let shifted = output.len() + gap.len();
    let selected = shifted..shifted + output.len();
    assert_eq!(tab.content, format!("{output}{gap}{output}!"));
    assert_eq!(tab.find_scope, Some(vec![0..output.len(), selected.clone()]));
    assert_eq!(tab.find.replacement_selection, Some(selected));
    assert_eq!(editor.status_notice.as_deref(), Some("Replaced 2 occurrences"));
}

#[::core::prelude::v1::test]
fn scoped_replace_current_shifts_later_segments_and_keeps_deleted_scopes_empty() {
    let mut editor = CodeEditorState::default();
    editor.open_modal("local", "owner", "host", "lab", "a", "/a", "猫 猫 猫", None).unwrap();
    editor.set_find_scope(Some(vec![0..3, 8..11]));
    editor.apply(EditorAction::SetFindQuery("猫".into()));
    editor.apply(EditorAction::SetReplaceQuery("🐾".into()));
    editor.apply(EditorAction::ReplaceCurrent);
    let modal = editor.modal.as_ref().unwrap();
    assert_eq!(modal.content, "🐾 猫 猫");
    assert_eq!(modal.find_scope, Some(vec![0..4, 9..12]));
    assert_eq!(modal.find.replacement_selection, Some(9..12));

    editor.apply(EditorAction::SetReplaceQuery(String::new()));
    editor.apply(EditorAction::ReplaceCurrent);
    let modal = editor.modal.as_ref().unwrap();
    assert_eq!(modal.content, "🐾 猫 ");
    assert_eq!(modal.find_scope, Some(vec![0..4, 9..9]));
    editor.apply(EditorAction::ReplaceAll);
    assert_eq!(editor.modal.as_ref().unwrap().content, "🐾 猫 ");
}
