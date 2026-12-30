use super::*;

#[::core::prelude::v1::test]
fn editor_document_preferences_follow_the_document_not_the_window() {
    let mut state = CodeEditorState::default();
    for name in ["one.txt", "two.txt"] {
        state.open_modal("s", "owner", "host", "lab", name, name, "disk", None).unwrap();
        state.promote_modal_to_tab().unwrap().unwrap();
    }
    let first = state.tabs[0].id.clone();
    let second = state.tabs[1].id.clone();
    state.apply(EditorAction::SelectTab(first.clone()));
    state.apply(EditorAction::ToggleWordWrap);
    state.apply(EditorAction::SetLanguageId("rust".into()));
    assert!(!state.word_wrap);
    assert!(state.tabs[0].word_wrap);
    assert!(!state.tabs[1].word_wrap);
    state.pop_out_tab(&first).unwrap();
    assert_eq!(state.active_tab().unwrap().id, second);
    state.apply(EditorAction::ToggleLanguagePicker);
    state.dispatch_to_detached = true;
    state.apply(EditorAction::ToggleEncodingPicker);
    assert_eq!(state.picker_for(EditorChromeMode::Tab, &second), Some(EditorPicker::Language));
    assert_eq!(state.picker_for(EditorChromeMode::Window, &first), Some(EditorPicker::Encoding));
    assert_eq!(state.picker_for(EditorChromeMode::Window, &second), None);
    state.apply(EditorAction::ToggleLanguagePicker);
    state.apply(EditorAction::SetLanguageId("python".into()));
    state.apply(EditorAction::ToggleWordWrap);
    assert_eq!(state.picker_for(EditorChromeMode::Window, &first), None);
    assert_eq!(state.picker_for(EditorChromeMode::Tab, &second), Some(EditorPicker::Language));
    state.dispatch_to_detached = false;
    state.apply(EditorAction::SetLanguageId("javascript".into()));
    assert_eq!(state.active_tab().unwrap().language_id, "javascript");
    assert!(state.dock_detached_tab(&first));
    let tab = state.active_tab().unwrap();
    assert_eq!(tab.language_id, "python");
    assert!(!tab.word_wrap);
    assert!(state.tabs.iter().all(|t| !t.is_dirty()));
    state.open_modal("s", "owner", "host", "lab", "three", "/three", "", None).unwrap();
    state.apply(EditorAction::ToggleModalWordWrap);
    assert!(state.word_wrap);
    state.open_modal("s", "owner", "host", "lab", "four", "/four", "", None).unwrap();
    assert!(state.modal.as_ref().unwrap().word_wrap);
    assert!(state.tabs.iter().all(|t| !t.word_wrap));
}
