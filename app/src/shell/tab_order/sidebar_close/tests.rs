use super::*;
use crate::chrome::editor::{EditorAction, UnsavedChoice};
use crate::shell::tab_order::tests::local;
use crate::shell::ui_test_support::window;

#[::core::prelude::v1::test]
fn sidebar_owner_close_keeps_split_sibling_and_cancels_before_releasing_clean_tabs() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let workspace = local(&mut ui, &shell);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.on_split_action(true, cx);
            let owners = s.sidebar_owners(&workspace, None, cx);
            assert_eq!(owners.len(), 2);
            let [a, b] = [owners[0].clone(), owners[1].clone()];
            let [clean, draft, sibling] =
                [(&a, "first"), (&a, "second"), (&b, "third")].map(|(owner, name)| {
                    s.editor_state
                        .open_modal(
                            "shared",
                            owner,
                            "host",
                            "lab",
                            name,
                            format!("/{name}"),
                            "original",
                            None,
                        )
                        .unwrap();
                    if name != "first" {
                        s.editor_state.modal.as_mut().unwrap().content = "draft".into();
                    }
                    if name == "second" {
                        s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
                    } else {
                        s.editor_state.promote_modal_to_tab().unwrap().unwrap()
                    }
                });
            s.close_terminal_pane(&workspace, &a, cx);
            assert!(s.editor_state.detached_unsaved_prompt.is_open());
            s.handle_editor_action(
                EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel),
                cx,
            );
            assert!(s.tab_close_batch.is_none());
            assert_eq!(s.sidebar_owners(&workspace, None, cx), owners);
            assert_eq!(
                s.editor_state.tabs_by_owner(None, Some(&a)),
                vec![clean, draft]
            );
            s.close_terminal_pane(&workspace, &a, cx);
            s.handle_editor_action(
                EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Discard),
                cx,
            );
            assert!(s.tab_close_batch.is_none());
            assert_eq!(s.sidebar_owners(&workspace, None, cx), vec![b.clone()]);
            assert!(s.editor_state.tabs_by_owner(None, Some(&a)).is_empty());
            assert_eq!(s.editor_state.tabs_by_owner(None, Some(&b)), vec![sibling]);
            assert_eq!(s.editor_state.active_tab().unwrap().content, "draft");
        })
    });
}

#[::core::prelude::v1::test]
fn sidebar_owner_close_waits_for_modal_and_keeps_terminal_after_save_error() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let tab = local(&mut ui, &shell);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let owner = s.sidebar_owners(&tab, None, cx).remove(0);
            s.editor_state
                .open_modal("old", &owner, "host", "lab", "a", "/a", "disk", None)
                .unwrap();
            s.editor_state.modal.as_mut().unwrap().content = "unsaved".into();
            s.close_with_sidebar_editors(tab.clone(), None, cx);
            assert!(s.editor_state.unsaved_prompt.is_open());
            s.editor_state.resolve_unsaved_prompt(UnsavedChoice::Save);
            let ticket = s.editor_state.drain_save_tickets().pop().unwrap();
            s.advance_tab_close_batch(cx);
            assert!(s.tab_close_batch.is_some());
            s.editor_state
                .complete_modal_save_error(ticket.generation, "denied".into());
            s.flush_editor_actions(cx);
            assert!(s.tab_close_batch.is_none());
            assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "unsaved");
            assert_eq!(s.sidebar_owners(&tab, None, cx), vec![owner]);
            s.close_with_sidebar_editors(tab.clone(), None, cx);
            s.handle_editor_action(
                EditorAction::ResolveUnsavedPrompt(UnsavedChoice::Discard),
                cx,
            );
            assert!(s.workspace_controller.get_workspace(&tab).is_none());
            assert!(s.editor_state.modal.is_none());
        })
    });
}

#[::core::prelude::v1::test]
fn sidebar_owner_close_batch_keeps_detached_and_modal_owners_only() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let tabs = [0, 1, 2].map(|_| local(&mut ui, &shell));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            for (i, tab) in tabs[..2].iter().enumerate() {
                let id = s.sidebar_owners(tab, None, cx).remove(0);
                let name = format!("file-{i}");
                s.editor_state
                    .open_modal(
                        "shared",
                        id,
                        "host",
                        "lab",
                        &name,
                        format!("/{name}"),
                        "disk",
                        None,
                    )
                    .unwrap();
                s.editor_state.modal.as_mut().unwrap().content = "draft".into();
                if i == 0 {
                    s.editor_state.pop_out_modal().unwrap().unwrap();
                }
            }
            s.tab_close_batch = Some(CloseBatch::Bulk(BulkClose {
                order: s.ordered_work_tab_ids(),
                active: s.active_tab_id.clone(),
                editors: VecDeque::new(),
                regular: tabs.to_vec(),
                waiting_for: None,
            }));
            s.advance_tab_close_batch(cx);
            assert!(s.tab_close_batch.is_none());
            assert!(s.workspace_controller.get_workspace(&tabs[0]).is_some());
            assert!(s.workspace_controller.get_workspace(&tabs[1]).is_some());
            assert!(s.workspace_controller.get_workspace(&tabs[2]).is_none());
            assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "draft");
            assert_eq!(
                s.editor_state.active_detached_tab().unwrap().content,
                "draft"
            );
        })
    });
}
