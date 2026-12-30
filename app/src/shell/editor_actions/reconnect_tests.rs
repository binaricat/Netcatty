use super::*;
use crate::chrome::editor::{CodeEditorState, SaveCompletionOutcome};
use crate::shell::ui_test_support::offline_window;

fn open(state: &mut CodeEditorState, owner: &str, name: &str) -> String {
    state.open_file_scoped(
        "old".into(),
        owner.into(),
        "host".into(),
        "lab".into(),
        name.into(),
        format!("/{name}"),
        "original".into(),
    )
}

#[::core::prelude::v1::test]
fn editor_reconnect_followup_uses_live_route_and_never_rewinds_a_newer_reconnect() {
    let mut state = CodeEditorState::default();
    let id = open(&mut state, "left", "a");
    let sibling = open(&mut state, "left", "b");
    let other = open(&mut state, "right", "c");
    state
        .open_modal("old", "left", "host", "lab", "d", "/d", "original", None)
        .unwrap();
    state.modal.as_mut().unwrap().content = "modal draft".into();
    let edit = |text: &str| EditorAction::UpdateContent {
        tab_id: id.clone(),
        content: text.into(),
    };
    state.apply(edit("first"));
    let first = state.begin_save_tab(&id).unwrap();
    state.drain_save_tickets();
    state.apply(EditorAction::PopOutTabFromMenu(id.clone()));
    state.apply(edit("second"));
    assert!(state.begin_save_tab(&id).is_none());
    let session = |state: &CodeEditorState, id: &str| {
        state
            .tabs
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .session_id
            .clone()
    };
    let remap = Some((first.session_id.clone(), "live".to_owned()));
    assert!(matches!(
        state.complete_save_success(&id, first.generation + 1, remap.clone()),
        SaveCompletionOutcome::StaleDropped
    ));
    assert_eq!(session(&state, &id), "old");
    state.complete_save_success(&id, first.generation, remap);
    let queued = state.drain_save_tickets().pop().unwrap();
    assert_eq!(queued.session_id, "live");
    assert_eq!(queued.content, "second");
    assert_eq!(session(&state, &sibling), "live");
    assert_eq!(session(&state, &other), "old");
    assert_eq!(state.modal.as_ref().unwrap().session_id, "live");
    assert_eq!(state.modal.as_ref().unwrap().content, "modal draft");
    let detached = state.active_detached_tab().unwrap();
    assert_eq!(detached.content, "second");
    assert_eq!(detached.saved_content, "first");
    assert!(detached.is_dirty());
    assert_eq!(state.remap_session_id("live", "newest"), 3);
    state.complete_save_success(
        &id,
        queued.generation,
        Some((queued.session_id, "late".into())),
    );
    assert_eq!(session(&state, &id), "newest");
    assert_eq!(session(&state, &sibling), "newest");
    assert!(!state.active_detached_tab().unwrap().is_dirty());
    state.force_close_tab(&id);
    assert!(matches!(
        state.complete_save_success(
            &id,
            queued.generation,
            Some(("newest".into(), "late".into()))
        ),
        SaveCompletionOutcome::StaleDropped
    ));
    assert_eq!(session(&state, &sibling), "newest");
}

#[::core::prelude::v1::test]
fn editor_reconnect_reopen_focuses_detached_draft_and_owner_closes_window_first() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            let side = SftpPaneSide::Left;
            let owner = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
            let main = open(&mut s.editor_state, &owner, "main");
            let id = open(&mut s.editor_state, &owner, "draft");
            s.editor_state.apply(EditorAction::UpdateContent {
                tab_id: id.clone(),
                content: "edited".into(),
            });
            s.editor_state.pop_out_tab(&id).unwrap();
            let other = open(&mut s.editor_state, "other", "other");
            s.editor_state.pop_out_tab(&other).unwrap();
            s.editor_state.remap_session_id("old", "live");
            s.open_builtin_editor(
                OpenEditorRequest {
                    title: "draft".into(),
                    path: "/./draft".into(),
                    host_label: "lab".into(),
                    fs_key: "live".into(),
                    owner_tab_id: owner.clone(),
                    host_id: "host".into(),
                    size: 8,
                    encoding: "UTF-8".into(),
                },
                cx,
            );
            assert!(s.editor_state.modal.is_none());
            let tab = s.editor_state.active_detached_tab().unwrap();
            assert_eq!(tab.id, id);
            assert_eq!(tab.content, "edited");
            assert_eq!(tab.saved_content, "original");
            s.handle_sftp_action(
                SftpAction::CloseTab {
                    side,
                    tab_id: owner,
                },
                cx,
            );
            assert!(s.editor_state.detached_unsaved_prompt.is_open());
            s.handle_editor_action(
                EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel),
                cx,
            );
            assert!(s.editor_close_owner.is_none());
            assert_eq!(s.editor_state.tabs.len(), 3);
            assert_eq!(s.editor_state.active_tab().unwrap().id, main);
            assert_eq!(s.editor_state.active_detached_tab().unwrap().id, id);
        })
    });
}
