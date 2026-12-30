use super::super::ui_test_support::{click, offline_window};
use super::tests::until;
use super::*;
use crate::chrome::editor::SaveCompletionOutcome;

const KEYS: [&str; 4] = if cfg!(target_os = "macos") {
    ["cmd-a", "cmd-v", "cmd-s", "cmd-w"]
} else {
    ["ctrl-a", "ctrl-v", "ctrl-s", "ctrl-w"]
};

#[::core::prelude::v1::test]
fn editor_tab_shortcuts_paste_save_and_confirm_only_the_focused_document() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    click(&mut ui, "root-tab-sftp");
    let [all, paste, save, close] = KEYS;
    let first = root.path().join("first.txt");
    let second = root.path().join("second.txt");
    for path in [&first, &second] {
        std::fs::write(path, "original").unwrap();
        super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, path);
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_editor_action(EditorAction::PromoteModalToTab, cx);
            })
        });
        until(&mut ui, &shell, |s| s.editor_state.modal.is_none());
    }
    click(&mut ui, "editor-code-surface");
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("粘贴".to_owned())));
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes(paste);
    ui.simulate_input("!");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| t.content == "粘贴!")
    });
    ui.simulate_keystrokes(close);
    until(&mut ui, &shell, |s| s.editor_state.unsaved_prompt.is_open());
    ui.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(
            state
                .unsaved_prompt
                .pending
                .as_ref()
                .unwrap()
                .target
                .current_tab_id(),
            state.active_tab_id.as_deref()
        );
    });
    click(&mut ui, "editor-unsaved-cancel");
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(save);
    until(&mut ui, &shell, |s| {
        s.editor_state
            .active_tab()
            .is_some_and(|t| !t.is_dirty() && !t.is_saving())
    });
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "original");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "粘贴!");
    ui.simulate_keystrokes(close);
    until(&mut ui, &shell, |s| s.editor_state.tabs.len() == 1);
    ui.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.tabs[0].title, "first.txt");
        assert!(!state.has_unsaved_prompt());
    });
}

#[::core::prelude::v1::test]
fn editor_tab_shortcuts_ignore_paste_and_repeat_save_during_a_pending_write() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    let [all, paste, save, _] = KEYS;
    let ticket = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.editor_state
                .open_modal(
                    "remote", "owner", "host", "lab", "a.txt", "/a.txt", "original", None,
                )
                .unwrap();
            s.handle_editor_action(EditorAction::PromoteModalToTab, cx);
            let state = &mut s.editor_state;
            state.begin_save_active().unwrap();
            // Hold the receipt and model a newer snapshot arriving during the write.
            state.active_tab_mut().unwrap().content = "newer".into();
            state.drain_save_tickets().pop().unwrap()
        })
    });
    until(&mut ui, &shell, |s| {
        s.editor_state.active_tab().is_some_and(|t| t.is_saving())
    });
    click(&mut ui, "editor-code-surface");
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("ignored\ntext".to_owned())));
    ui.simulate_keystrokes(all);
    ui.simulate_keystrokes(paste);
    ui.simulate_keystrokes(save);
    ui.run_until_parked();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let state = &mut s.editor_state;
            assert_eq!(state.active_tab().unwrap().content, "newer");
            assert!(matches!(
                state.complete_save_success(&ticket.tab_id, ticket.generation, None),
                SaveCompletionOutcome::SavedIdle {
                    closed_after_save: false
                }
            ));
            assert!(state.active_tab().unwrap().is_dirty());
            assert!(state.drain_save_tickets().is_empty());
        })
    });
}
