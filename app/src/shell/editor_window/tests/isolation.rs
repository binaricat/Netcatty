use super::*;
use crate::chrome::editor::CodeEditorState;

#[::core::prelude::v1::test]
fn detached_window_independent_stores_never_share_an_editor_identity() {
    let promote = || {
        let mut state = CodeEditorState::default();
        state
            .open_modal(
                "session",
                "pane",
                "host",
                "lab",
                "file.txt",
                "/file.txt",
                "original",
                None,
            )
            .unwrap();
        state.modal.as_mut().unwrap().content = "edits".into();
        let first = state.pop_out_modal().unwrap().unwrap().editor_id;
        let uuid = uuid::Uuid::parse_str(first.strip_prefix("edt_").unwrap()).unwrap();
        assert_eq!(uuid.get_version_num(), 4);
        let id = state.open_file_scoped(
            "session".into(),
            "pane".into(),
            "host".into(),
            "lab".into(),
            "file.txt".into(),
            "/./file.txt".into(),
            "replacement".into(),
        );
        assert_eq!(first, id);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_detached_tab().unwrap().content, "edits");
        first
    };
    assert_ne!(promote(), promote());
}

#[::core::prelude::v1::test]
fn detached_window_typing_only_renders_the_active_document_and_reuses_all_inputs() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let ids = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let ids = (0..10)
                .map(|i| {
                    let name = format!("file-{i}.txt");
                    s.editor_state
                        .open_modal(
                            "session",
                            "pane",
                            "host",
                            "lab",
                            name.clone(),
                            format!("/{name}"),
                            "original",
                            None,
                        )
                        .unwrap();
                    s.editor_state.pop_out_modal().unwrap().unwrap().editor_id
                })
                .collect::<Vec<_>>();
            s.show_editor_window(cx);
            ids
        })
    });
    wait(&mut ui, "editor window", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_some())
    });
    let mut detached =
        VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    let cycle = |ui: &mut VisualTestContext| {
        for id in &ids {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_editor_action(EditorAction::SelectDetachedTab(id.clone()), cx)
                });
                w.render_frame(cx);
            });
            ui.run_until_parked();
        }
    };
    let stats = |ui: &VisualTestContext| {
        ui.read(|cx| {
            let state = &shell.read(cx).editor_state;
            ids.iter()
                .map(|id| state.mounted_surface_stats(id, cx))
                .collect::<Vec<_>>()
        })
    };
    cycle(&mut detached);
    let before = stats(&detached);
    detached.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    for _ in 0..20 {
        detached.simulate_input("x");
        detached.update(|w, cx| w.render_frame(cx));
    }
    let after = stats(&detached);
    assert_eq!(before[..9], after[..9]);
    assert!(after[9].1 > before[9].1);
    cycle(&mut detached);
    for (old, new) in before.iter().zip(stats(&detached)) {
        assert_eq!(old.0, new.0);
    }
    detached.read(|cx| {
        let state = &shell.read(cx).editor_state;
        assert_eq!(state.active_detached_tab().unwrap().content, "x".repeat(20));
        assert!(
            state.tabs[..9]
                .iter()
                .all(|tab| !tab.is_dirty() && tab.content == "original")
        );
    });
}

#[::core::prelude::v1::test]
fn detached_window_transfers_live_selection_scroll_and_folds_without_typing() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let prefix = format!(
        "function first() {{\n  return 1;\n}}\n{}",
        "// line\n".repeat(160)
    );
    let content = format!("{prefix}// 猫🐾\n{}", "// tail\n".repeat(150));
    let modal = ui.update(|w, cx| {
        let key = shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.editor_state
                .open_modal(
                    "session",
                    "pane",
                    "host",
                    "lab",
                    "a.js",
                    "/a.js",
                    content.clone(),
                    None,
                )
                .unwrap();
            cx.notify();
            format!(
                "modal-{}",
                s.editor_state.modal.as_ref().unwrap().instance_id
            )
        });
        w.render_frame(cx);
        key
    });
    let range = prefix.len() + 3..prefix.len() + 10;
    let settle = |ui: &mut VisualTestContext| {
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
    };
    settle(&mut ui);
    ui.update(|_, cx| {
        let editor = shell.read(cx).editor_state.transfer_input(&modal, cx);
        editor.update(cx, |input, cx| {
            assert!(input.set_folded(0, true, cx));
            input.set_selected_range_with_direction(range.clone(), true, cx);
            input.set_scroll_y_f64(-2900., cx);
        });
    });
    settle(&mut ui);
    let check = |ui: &VisualTestContext, key: &str| {
        ui.read(|cx| {
            let editor = shell.read(cx).editor_state.transfer_input(key, cx);
            let input = editor.read(cx);
            assert_eq!(input.selected_range(), range, "{key}");
            assert!(input.is_selection_reversed(), "{key}");
            assert!(input.display_map().is_folded_at(0), "{key}");
            assert!(
                input.scroll_y_f64() < -1000.,
                "{key}: {}",
                input.scroll_y_f64()
            );
            input.scroll_y_f64()
        })
    };
    let scroll = check(&ui, &modal);
    click(&mut ui, "editor-btn-promote");
    settle(&mut ui);
    let id = ui.read(|cx| shell.read(cx).editor_state.active_tab().unwrap().id.clone());
    assert_eq!(check(&ui, &id), scroll);
    click(&mut ui, "editor-btn-popout");
    wait(&mut ui, "editor window", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_some())
    });
    let mut detached =
        VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    detached.update(|w, cx| {
        w.activate_window();
        w.render_frame(cx);
    });
    settle(&mut detached);
    assert_eq!(check(&detached, &id), scroll);
    click(&mut detached, "editor-btn-dock");
    wait(&mut ui, "dock closes window", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_none())
    });
    settle(&mut ui);
    assert_eq!(check(&ui, &id), scroll);
    ui.read(|cx| {
        let tab = shell.read(cx).editor_state.active_tab().unwrap();
        assert_eq!(tab.content, content);
        assert!(!tab.is_dirty());
    });
}

#[::core::prelude::v1::test]
fn detached_window_keeps_disjoint_selections_and_edited_carets_when_docked() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("multicursor.txt");
    std::fs::write(&path, "cat cat cat\r\ncat").unwrap();
    let (app, shell, mut ui) = window(root.path());
    click(&mut ui, "root-tab-sftp");
    crate::shell::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    let p = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    ui.simulate_keystrokes(&format!("{p}-a left {p}-d {p}-d {p}-k {p}-d"));
    ui.run_until_parked();
    click(&mut ui, "editor-btn-promote");
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        let tab = shell.read(cx).editor_state.active_tab().unwrap();
        let view = tab.view_state.as_ref().unwrap();
        assert_eq!(view.selection_start..view.selection_end, 0..3);
        assert_eq!(view.extra_selections.as_slice(), &[8..11]);
    });
    click(&mut ui, "editor-btn-popout");
    wait(&mut ui, "pop out selections", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_some())
    });
    let mut detached =
        VisualTestContext::from_window(ui.read(|cx| shell.read(cx).editor_window.unwrap()), &app);
    let activate = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.activate_window();
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    activate(&mut detached);
    // Do not click the body after either handoff. That would clear the
    // restored secondary selection before we can exercise the native input.
    for (key, expected) in [
        ("x", "x cat x\r\ncat"),
        (".", "x. cat x.\r\ncat"),
        ("y", "x.y cat x.y\r\ncat"),
        ("backspace", "x. cat x.\r\ncat"),
    ] {
        detached.simulate_keystrokes(key);
        detached.run_until_parked();
        detached.update(|w, cx| w.render_frame(cx));
        detached.read(|cx| {
            let tab = shell.read(cx).editor_state.active_detached_tab().unwrap();
            assert_eq!(tab.content, expected, "after {key}");
        });
    }
    click(&mut detached, "editor-btn-dock");
    wait(&mut ui, "dock edited carets", |ui| {
        ui.read(|cx| shell.read(cx).editor_window.is_none())
    });
    activate(&mut ui);
    ui.read(|cx| {
        let tab = shell.read(cx).editor_state.active_tab().unwrap();
        let view = tab.view_state.as_ref().unwrap();
        assert_eq!(view.selection_start..view.selection_end, 2..2);
        assert_eq!(view.extra_selections.as_slice(), &[9..9]);
    });
    ui.simulate_keystrokes("z");
    ui.run_until_parked();
    ui.read(|cx| {
        let tab = shell.read(cx).editor_state.active_tab().unwrap();
        assert_eq!(tab.content, "x.z cat x.z\r\ncat");
        assert!(tab.is_dirty());
    });
}
