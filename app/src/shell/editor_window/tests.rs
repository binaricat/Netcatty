use super::*;
use crate::shell::ui_test_support::{click, wait, window};
use gpui_kit::test::TestWindowExt;

const TABS: [&str; 3] = ["editor-window-tab-0", "editor-window-tab-1", "editor-window-tab-2"];
const CLOSE: [&str; 3] = ["editor-window-tab-close-0", "editor-window-tab-close-1", "editor-window-tab-close-2"];

fn tab_click(ui: &mut VisualTestContext, selector: &'static str) {
    let position = ui.debug_bounds(selector).expect("window tab target").center();
    ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_event(MouseDownEvent {
        position, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn detached_window_serializes_confirmation_and_closes_only_the_requested_document() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let ids = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let ids = ["a.txt", "b.txt", "c.txt"].map(|name| {
            s.editor_state.open_modal("remote", "owner", "host", "lab", name,
                format!("/{name}"), "original", None).unwrap();
            if name == "a.txt" {
                s.editor_state.modal.as_mut().unwrap().content = "draft".into();
            }
            s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
        });
        s.show_editor_window(cx);
        ids
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    assert_eq!(detached.debug_bounds("editor-window-header").unwrap().size.height, px(40.));
    assert_eq!(detached.debug_bounds("editor-window-tab-bar").unwrap().size.height, px(32.));
    if cfg!(target_os = "macos") {
        assert_eq!(detached.debug_bounds("editor-traffic-space").unwrap().size.width, px(72.));
    }
    for i in 0..ids.len() {
        let tab = detached.debug_bounds(TABS[i]).unwrap();
        assert_eq!(tab.size.height, px(28.));
        assert!((px(120.)..=px(220.)).contains(&tab.size.width));
        let button = detached.debug_bounds(CLOSE[i]).unwrap();
        assert_eq!(button.size, size(px(15.), px(15.)));
    }
    tab_click(&mut detached, TABS[1]);
    tab_click(&mut detached, CLOSE[0]);
    wait(&mut detached, "background close", |ui| ui.debug_bounds("editor-unsaved-cancel").is_some());
    detached.update(|_, cx| shell.update(cx, |s, cx| {
        let first = s.editor_state.detached_unsaved_prompt.pending.as_ref().unwrap().id;
        for id in &ids {
            s.handle_editor_action(EditorAction::RequestCloseDetachedTab(id.clone()), cx);
        }
        assert_eq!(s.editor_state.detached_unsaved_prompt.pending.as_ref().unwrap().id, first);
        assert_eq!(s.editor_state.tabs.len(), 3);
        assert_eq!(s.editor_state.active_detached_tab_id.as_ref(), Some(&ids[1]));
    }));
    click(&mut detached, "editor-unsaved-cancel");
    tab_click(&mut detached, CLOSE[0]);
    click(&mut detached, "editor-unsaved-discard");
    detached.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.active_detached_tab_id.as_ref(), Some(&ids[1]));
    });
    tab_click(&mut detached, CLOSE[0]);
    detached.read(|cx| assert_eq!(shell.read(cx).editor_state.active_detached_tab_id.as_ref(), Some(&ids[2])));
    detached.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-w" } else { "ctrl-w" });
    wait(&mut ui, "last editor closes its window", |ui| ui.read(|cx| {
        let s = shell.read(cx);
        s.editor_window.is_none() && !s.editor_state.has_detached_tabs()
    }));
}

#[::core::prelude::v1::test]
fn detached_window_awaits_save_before_another_close_and_releases_on_failure() {
    use crate::chrome::editor::UnsavedChoice;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let [draft, clean] = ["draft.txt", "clean.txt"].map(|name| {
            s.editor_state.open_modal("remote", "owner", "host", "lab", name,
                format!("/{name}"), "original", None).unwrap();
            if name == "draft.txt" {
                s.editor_state.modal.as_mut().unwrap().content = "unsaved".into();
            }
            s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
        });
        for fail in [true, false] {
            s.handle_editor_action(EditorAction::RequestCloseDetachedTab(draft.clone()), cx);
            s.editor_state.apply(EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Save));
            let ticket = s.editor_state.drain_save_tickets().pop().unwrap();
            assert_eq!(ticket.tab_id, draft);
            s.handle_editor_action(EditorAction::RequestCloseDetachedTab(clean.clone()), cx);
            assert_eq!(s.editor_state.tabs.len(), 2);
            if fail {
                s.editor_state.complete_save_error(&draft, ticket.generation, "permission denied".into());
                let tab = s.editor_state.tabs.iter().find(|t| t.id == draft).unwrap();
                assert_eq!(tab.content, "unsaved");
                assert_eq!(tab.save_error.as_deref(), Some("permission denied"));
                assert!(tab.is_dirty());
            } else {
                s.editor_state.complete_save_success(&draft, ticket.generation, None);
            }
        }
        assert_eq!(s.editor_state.tabs.len(), 1);
        assert_eq!(s.editor_state.active_detached_tab().unwrap().id, clean);
    }));
}

#[::core::prelude::v1::test]
fn detached_window_rejected_dock_preserves_save_focus_and_pending_transfer() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.editor_state.open_modal("remote", "owner", "host", "lab", "a", "/a", "a", None).unwrap();
        let main = s.editor_state.promote_modal_to_tab().unwrap().unwrap();
        let foreground = s.active_tab_id.clone();
        s.editor_state.open_modal("remote", "owner", "host", "lab", "b", "/b", "b", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "draft".into();
        let id = s.editor_state.pop_out_modal().unwrap().unwrap().editor_id;

        let ticket = s.editor_state.begin_save_tab(&id).unwrap();
        s.editor_state.drain_save_tickets();
        s.handle_editor_action(EditorAction::DockDetachedTab(id.clone()), cx);
        assert_eq!(s.active_tab_id, foreground);
        assert!(s.editor_state.active_detached_tab().unwrap().is_saving());
        s.editor_state.complete_save_error(&id, ticket.generation, "denied".into());

        let state = &mut s.editor_state;
        assert!(state.begin_dock_detached_tab(&main).is_err());
        state.begin_dock_detached_tab(&id).unwrap();
        assert!(!state.dock_detached_tab(&id));
        assert!(state.active_detached_tab().unwrap().is_saving());
        state.finish_dock_detached_tab(&id, false, None);
        state.finish_dock_detached_tab(&id, true, None);
        let draft = state.active_detached_tab().unwrap();
        assert_eq!(draft.save_error.as_deref(), Some("denied"));
        assert_eq!(draft.content, "draft");
        assert!(draft.is_dirty() && !draft.is_saving());
        state.begin_dock_detached_tab(&id).unwrap();
        assert!(state.force_close_tab(&id));
        state.finish_dock_detached_tab(&id, true, None);
        assert_eq!(state.active_tab_id.as_ref(), Some(&main));
        assert!(!state.has_detached_tabs());
    }));
}

#[::core::prelude::v1::test]
fn detached_window_dock_button_returns_dirty_document_and_closes_empty_window() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let id = ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.editor_state.open_modal("remote", "owner", "host", "lab", "a", "/a", "original", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "draft".into();
        let id = s.editor_state.pop_out_modal().unwrap().unwrap().editor_id;
        s.show_editor_window(cx);
        id
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    click(&mut detached, "editor-btn-dock");
    wait(&mut ui, "dock closes window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_none()));
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.active_tab_id, format!("{EDITOR_TAB_ID_PREFIX}{id}"));
        assert_eq!(s.editor_state.tabs.len(), 1);
        let tab = s.editor_state.active_tab().unwrap();
        assert_eq!(tab.content, "draft");
        assert_eq!(tab.saved_content, "original");
        assert!(tab.is_dirty() && !tab.is_saving());
    });
}

#[::core::prelude::v1::test]
fn detached_window_and_main_modal_resolve_simultaneous_prompts_independently() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.editor_state.open_modal("remote", "owner", "host", "lab", "a", "/a", "a", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "window draft".into();
        s.editor_state.pop_out_modal().unwrap().unwrap();
        s.show_editor_window(cx);
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(SFTP_TAB_ID.into());
        s.request_close_editor_window(cx);
        s.editor_state.open_modal("remote", "owner", "host", "lab", "b", "/b", "b", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "modal draft".into();
        s.handle_editor_action(EditorAction::RequestCloseModal, cx);
    }));
    let activate = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
        wait(ui, "unsaved changes", |ui| ui.debug_bounds("editor-unsaved-cancel").is_some());
    };
    activate(&mut detached);
    activate(&mut ui);
    click(&mut ui, "editor-unsaved-cancel");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.closing_editor_window && s.editor_state.detached_unsaved_prompt.is_open());
        assert!(!s.editor_state.unsaved_prompt.is_open());
        assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "modal draft");
    });
    click(&mut ui, "editor-btn-modal-close");
    activate(&mut detached);
    detached.simulate_keystrokes("escape");
    detached.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.closing_editor_window && !s.editor_state.detached_unsaved_prompt.is_open());
        assert!(s.editor_state.unsaved_prompt.is_open());
        assert_eq!(s.editor_state.active_detached_tab().unwrap().content, "window draft");
    });

    // A main prompt must not block a new request from the detached tab strip.
    tab_click(&mut detached, CLOSE[0]);
    activate(&mut ui);
    click(&mut ui, "editor-unsaved-discard");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.editor_state.modal.is_none() && !s.editor_state.unsaved_prompt.is_open());
        assert!(s.editor_state.detached_unsaved_prompt.is_open());
        assert_eq!(s.editor_state.active_detached_tab().unwrap().content, "window draft");
    });
    activate(&mut detached);
    click(&mut detached, "editor-unsaved-discard");
    wait(&mut ui, "independent window close", |ui| ui.read(|cx| {
        let s = shell.read(cx);
        s.editor_window.is_none() && !s.editor_state.has_detached_tabs()
            && !s.editor_state.detached_unsaved_prompt.is_open()
    }));
}

#[::core::prelude::v1::test]
fn detached_window_owner_close_survives_unrelated_cancel_and_rejects_replacement() {
    use crate::chrome::editor::UnsavedChoice;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let side = SftpPaneSide::Left;
        s.sftp_state.apply(SftpAction::OpenLocalTab(side));
        let owner = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
        s.handle_sftp_action(SftpAction::OpenLocalTab(side), cx);
        let other = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
        assert_ne!(owner, other);
        s.editor_state.open_modal("remote", &owner, "host", "lab", "a", "/a", "a", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "detached".into();
        let id = s.editor_state.pop_out_modal().unwrap().unwrap().editor_id;
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: owner.clone() }, cx);
        assert!(s.editor_state.detached_unsaved_prompt.is_open());
        assert!(!s.editor_state.dock_detached_tab(&id));

        s.editor_state.open_modal("remote", &other, "host", "lab", "b", "/b", "b", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "inline".into();
        s.handle_editor_action(EditorAction::RequestCloseModal, cx);
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: other.clone() }, cx);
        s.handle_editor_action(EditorAction::ResolveUnsavedPrompt(UnsavedChoice::Cancel), cx);
        assert_eq!(s.editor_close_owner.as_ref().unwrap().owner_tab_id(), owner);
        assert!(s.editor_state.detached_unsaved_prompt.is_open());
        s.handle_editor_action(EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Discard), cx);
        assert!(s.editor_close_owner.is_none());
        assert!(!s.sftp_state.pane(side).tabs.iter().any(|t| t.id == owner));
        assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "inline");

        s.editor_state.modal.as_mut().unwrap().loading = true;
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: other.clone() }, cx);
        assert!(s.editor_close_owner.is_none());
        assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "inline");
        assert!(s.sftp_state.pane(side).tabs.iter().any(|t| t.id == other));
    }));
}

#[::core::prelude::v1::test]
fn detached_window_native_close_blocks_incoming_transfers_until_cancel_and_releases_clean_handle() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.editor_state.open_modal("remote", "owner", "host", "lab", "a", "/a", "disk", None).unwrap();
        s.editor_state.modal.as_mut().unwrap().content = "draft".into();
        s.editor_state.pop_out_modal().unwrap().unwrap();
        s.show_editor_window(cx);
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    assert!(!detached.simulate_close());
    assert!(!detached.simulate_close());
    wait(&mut detached, "native confirmation", |ui| ui.debug_bounds("editor-unsaved-cancel").is_some());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        assert!(s.closing_editor_window);
        assert!(s.editor_state.detached_unsaved_prompt.cancelled_prior_ids.is_empty());
        s.editor_state.open_modal("remote", "owner", "host", "lab", "b", "/b", "new", None).unwrap();
        s.handle_editor_action(EditorAction::PopOutModal, cx);
        assert_eq!(s.editor_state.modal.as_ref().unwrap().content, "new");
        assert_eq!(s.editor_state.tabs.len(), 1);
    }));
    click(&mut detached, "editor-unsaved-cancel");
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        assert!(!s.closing_editor_window);
        let id = s.editor_state.active_detached_tab_id.clone().unwrap();
        assert_eq!(s.editor_state.active_detached_tab().unwrap().content, "draft");
        s.editor_state.apply(EditorAction::UpdateContent { tab_id: id, content: "disk".into() });
        s.handle_editor_action(EditorAction::PopOutModal, cx);
        assert_eq!(s.editor_state.tabs.len(), 2);
    }));
    ui.run_until_parked();
    assert!(detached.simulate_close());
    detached.update(|w, _| w.remove_window());
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(s.editor_window.is_none());
        assert!(!s.editor_state.has_detached_tabs() && !s.closing_editor_window);
    });
}

#[::core::prelude::v1::test]
fn detached_window_switch_preserves_input_selection_scroll_and_undo_per_document() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let long = "unchanged line\n".repeat(600);
    let [a, b] = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let ids = [("a.txt", "first"), ("b.txt", long.as_str())].map(|(name, text)| {
            s.editor_state.open_modal("remote", "owner", "host", "lab", name,
                format!("/{name}"), text, None).unwrap();
            s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
        });
        s.show_editor_window(cx);
        ids
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    let mut detached = VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| { w.activate_window(); w.render_frame(cx); });
    let viewport = |ui: &mut VisualTestContext| {
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        let (y, selection, ..) = ui.read(|cx| crate::chrome::editor::mounted_minimap(&b, cx));
        (y, selection)
    };
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let undo = if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" };
    detached.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-down" } else { "ctrl-end" });
    detached.simulate_input("tail");
    detached.simulate_keystrokes("shift-left");
    let before = viewport(&mut detached);
    assert!(before.0 < -1000.);
    assert_eq!(before.1, long.len() + 3..long.len() + 4);

    tab_click(&mut detached, TABS[0]);
    detached.simulate_keystrokes(all);
    detached.simulate_input("A");
    tab_click(&mut detached, TABS[1]);
    assert_eq!(viewport(&mut detached), before);
    // No extra click in the text area. The restored document must receive Undo.
    detached.simulate_keystrokes(undo);
    tab_click(&mut detached, TABS[0]);
    detached.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.active_detached_tab().unwrap().id, a);
        assert_eq!(state.active_detached_tab().unwrap().content, "A");
        assert_eq!(state.tabs.iter().find(|t| t.id == b).unwrap().content, long);
    });
    detached.simulate_keystrokes(undo);
    detached.run_until_parked();
    detached.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.active_detached_tab().unwrap().content, "first");
        assert!(!state.has_unsaved_editors());
    });
}

#[::core::prelude::v1::test]
fn detached_window_switch_main_tabs_restores_keyboard_to_the_visible_file() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let [a, b] = ui.update(|w, cx| {
        let ids = shell.update(cx, |s, cx| {
            ["first.txt", "second.txt"].map(|name| {
                s.editor_state.open_modal("remote", "owner", "host", "lab", name,
                    format!("/{name}"), name, None).unwrap();
                s.handle_editor_action(EditorAction::PromoteModalToTab, cx);
                let id = s.editor_state.active_tab_id.as_ref().unwrap();
                Box::leak(format!("editor-top-tab-{id}").into_boxed_str()) as &'static str
            })
        });
        w.activate_window();
        w.render_frame(cx);
        ids
    });
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let undo = if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" };
    ui.simulate_keystrokes(all);
    ui.simulate_input("B");
    tab_click(&mut ui, a);
    ui.simulate_keystrokes(all);
    ui.simulate_input("A");
    tab_click(&mut ui, b);
    ui.simulate_keystrokes(undo);
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.active_tab().unwrap().content, "second.txt");
        assert_eq!(state.tabs[0].content, "A");
    });
    tab_click(&mut ui, a);
    ui.simulate_keystrokes(undo);
    ui.run_until_parked();
    ui.read(|cx| assert!(!shell.read(cx).editor_state.has_unsaved_editors()));
}

#[::core::prelude::v1::test]
fn detached_window_owner_close_retires_last_clean_window_without_editor_action() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    let side = SftpPaneSide::Left;
    let owner = ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.sftp_state.apply(SftpAction::OpenLocalTab(side));
        let owner = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
        s.editor_state.open_modal("remote", &owner, "host", "lab", "a", "/a", "a", None).unwrap();
        s.editor_state.pop_out_modal().unwrap().unwrap();
        s.show_editor_window(cx);
        owner
    }));
    wait(&mut ui, "editor window", |ui| ui.read(|cx| shell.read(cx).editor_window.is_some()));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: owner }, cx);
        assert!(s.editor_window.is_none());
        assert!(!s.editor_state.has_detached_tabs());
        assert!(s.editor_close_owner.is_none());
    }));
}

#[::core::prelude::v1::test]
fn detached_window_owner_close_keeps_inline_modal_on_cancel_and_selects_first_survivor() {
    use crate::chrome::editor::UnsavedChoice;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let side = SftpPaneSide::Left;
        s.sftp_state.apply(SftpAction::OpenLocalTab(side));
        let owner = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
        let [first, clean, dirty, last] = ["first", "clean", "dirty", "last"].map(|name| {
            let own = matches!(name, "clean" | "dirty");
            let tab = if own { owner.as_str() } else { "other" };
            s.editor_state.open_modal("remote", tab, "host", "lab", name,
                format!("/{name}"), "original", None).unwrap();
            if name == "dirty" {
                s.editor_state.modal.as_mut().unwrap().content = "draft".into();
            }
            s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
        });
        s.editor_state.active_detached_tab_id = Some(clean.clone());
        s.editor_state.open_modal("remote", &owner, "host", "lab", "inline", "/inline", "a", None).unwrap();
        let modal = s.editor_state.modal.as_mut().unwrap();
        modal.content = "inline draft".into();
        let instance = modal.instance_id;
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: owner.clone() }, cx);
        assert!(s.editor_state.detached_unsaved_prompt.is_open());
        s.handle_editor_action(EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Cancel), cx);
        assert!(s.editor_close_owner.is_none());
        assert_eq!(s.editor_state.active_detached_tab_id.as_ref(), Some(&first));
        assert_eq!(s.editor_state.tabs_by_owner(None, Some(&owner)), vec![dirty.clone()]);
        let modal = s.editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.instance_id, instance);
        assert_eq!(modal.content, "inline draft");
        s.editor_state.active_detached_tab_id = Some(dirty);
        s.handle_sftp_action(SftpAction::CloseTab { side, tab_id: owner }, cx);
        s.handle_editor_action(EditorAction::ResolveDetachedUnsavedPrompt(UnsavedChoice::Discard), cx);
        assert_eq!(s.editor_state.active_detached_tab_id.as_ref(), Some(&first));
        assert_eq!(s.editor_state.tabs_by_owner(None, Some("other")), vec![first, last]);
        assert!(s.editor_state.unsaved_prompt.is_open());
    }));
}

mod isolation;
