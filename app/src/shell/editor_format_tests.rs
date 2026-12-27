use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

use super::tests::until;
#[::core::prelude::v1::test]
fn multiline_queries_keep_unfocused_unicode_selection_and_save_crlf() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    let original = "猫🐾\r\n河\r\n猫🐾\r\n河\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    let key = ui.update(|_, cx| {
        format!(
            "modal-{}",
            shell
                .read(cx)
                .editor_state
                .modal
                .as_ref()
                .unwrap()
                .instance_id
        )
    });
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫🐾");
    ui.simulate_keystrokes("ctrl-enter");
    ui.simulate_input("河");
    ui.run_until_parked();
    let selection = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(
                shell
                    .read(cx)
                    .editor_state
                    .modal
                    .as_ref()
                    .unwrap()
                    .find
                    .query(),
                "猫🐾\n河"
            );
            let (body, _, range) = crate::chrome::editor::mounted_find_ranges(&key, cx);
            assert_eq!(body.len(), 2);
            assert_eq!(&original[range.clone()], "猫🐾\r\n河");
            assert!(crate::chrome::editor::shows_unfocused_selection(
                &key, w, cx
            ));
            range
        })
    };
    let first = selection(&mut ui);
    click(&mut ui, "editor-find-next");
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.replace");
    assert_ne!(selection(&mut ui), first);
    ui.simulate_input("🌅");
    ui.simulate_keystrokes("ctrl-enter");
    ui.simulate_input("草");
    ui.run_until_parked();
    click(&mut ui, "editor-btn-replace-all");
    let expected = "🌅\r\n草\r\n🌅\r\n草\r\n";
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            expected
        )
    });
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), expected);
}

#[::core::prelude::v1::test]
fn editor_native_enter_and_multiline_input_keep_crlf_when_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("native.txt");
    std::fs::write(&path, "\u{feff}begin\r\nend").unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-code-surface");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a right enter"
    } else {
        "ctrl-a right enter"
    });
    ui.simulate_input("猫🐾\n河");
    ui.run_until_parked();
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "\u{feff}begin\r\nend\r\n猫🐾\r\n河"
    );
}

#[::core::prelude::v1::test]
fn editor_encoding_only_conversion_protects_unsaved_changes_and_writes_exact_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("cafe.txt");
    std::fs::write(&path, "\u{feff}café\r\n").unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-encoding");
    click(&mut ui, "editor-encoding-ISO-8859-1");
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .editor_state
            .modal
            .as_ref()
            .unwrap()
            .is_dirty())
    });
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read(&path).unwrap(), b"caf\xe9\r\n");
}

#[::core::prelude::v1::test]
fn editor_unrepresentable_conversion_keeps_original_and_dirty_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("unicode.txt");
    let original = "\u{feff}猫🐾\r\n";
    std::fs::write(&path, original).unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-encoding");
    click(&mut ui, "editor-encoding-ISO-8859-1");
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| m.save_error.is_some() && m.is_dirty() && !m.is_saving())
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    click(&mut ui, "editor-btn-modal-close");
    until(&mut ui, &shell, |s| s.editor_state.unsaved_prompt.is_open());
}

#[::core::prelude::v1::test]
fn finder_tab_and_shift_tab_switch_fields_and_primary_down_keeps_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.rs");
    std::fs::write(&path, "猫🐾\r\n河\r\n猫🐾\r\n河\r\n").unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-find");
    ui.simulate_input("猫🐾");
    ui.simulate_keystrokes("ctrl-enter");
    ui.simulate_input("河");
    click(&mut ui, "editor-find-toggle-rep");
    click(&mut ui, "editor.find");
    let focus = |ui: &mut VisualTestContext, expected| {
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let editor = &shell.read(cx).editor_state;
            let focused = [false, true].map(|replace| {
                editor
                    .modal_query_input(replace, cx)
                    .focus_handle(cx)
                    .is_focused(w)
            });
            assert_eq!(focused, expected);
            assert_eq!(editor.modal.as_ref().unwrap().find.query(), "猫🐾\n河");
        });
    };
    ui.simulate_keystrokes("tab");
    focus(&mut ui, [false, true]);
    ui.simulate_input("🌅");
    ui.simulate_keystrokes("ctrl-enter");
    ui.simulate_input("草");
    ui.simulate_keystrokes("shift-tab");
    focus(&mut ui, [true, false]);
    ui.simulate_keystrokes("tab");
    focus(&mut ui, [false, true]);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-down"
    } else {
        "ctrl-down"
    });
    focus(&mut ui, [false, false]);
    ui.update(|w, cx| {
        let editor = &shell.read(cx).editor_state;
        let key = format!("modal-{}", editor.modal.as_ref().unwrap().instance_id);
        assert!(!crate::chrome::editor::shows_unfocused_selection(
            &key, w, cx
        ));
        assert_eq!(
            crate::chrome::editor::mounted_find_ranges(&key, cx).0.len(),
            2
        );
    });
    click(&mut ui, "editor-btn-replace-all");
    click(&mut ui, "editor-btn-save");
    until(&mut ui, &shell, |s| {
        s.editor_state
            .modal
            .as_ref()
            .is_some_and(|m| !m.is_dirty() && !m.is_saving())
    });
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "🌅\r\n草\r\n🌅\r\n草\r\n"
    );
}

#[::core::prelude::v1::test]
fn finder_redraw_preserves_uncommitted_composition_in_both_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.txt");
    std::fs::write(&path, "猫 and 猫").unwrap();
    let (_app, shell, mut ui) = window(tmp.path());
    click(&mut ui, "root-tab-sftp");
    super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
    click(&mut ui, "editor-btn-find");
    click(&mut ui, "editor-find-toggle-rep");
    for (id, replace, draft, commit) in [
        ("editor.find", false, "mao", "猫"),
        ("editor.replace", true, "niao", "鳥"),
    ] {
        click(&mut ui, id);
        let bounds = ui.debug_bounds(id).unwrap();
        let input = ui.read(|cx| shell.read(cx).editor_state.modal_query_input(replace, cx));
        ui.update(|w, cx| {
            let mut ime =
                gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, input.clone()), w);
            ime.compose_text(None, draft, Some(draft.len()..draft.len()), cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            shell.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
            assert_eq!(input.read(cx).value().as_ref(), draft);
            assert!(input.read(cx).is_composing());
            let mut ime =
                gpui_kit::test::TestInput::new(ElementInputHandler::new(bounds, input.clone()), w);
            ime.commit_text(commit, cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(input.read(cx).value().as_ref(), commit);
            let modal = shell.read(cx).editor_state.modal.as_ref().unwrap();
            assert_eq!(modal.find.query(), "猫");
            assert_eq!(modal.content, "猫 and 猫");
        });
    }
    click(&mut ui, "editor-btn-replace-all");
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).editor_state.modal.as_ref().unwrap().content,
            "鳥 and 鳥"
        );
    });
}

#[::core::prelude::v1::test]
fn editor_scoped_close_beats_bound_find_and_select_all_in_modal_and_tab() {
    for promoted in [false, true] {
        for find_field in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("sample.txt");
            std::fs::write(&path, "alpha beta").unwrap();
            let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
            ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
            click(&mut ui, "root-tab-sftp");
            super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, &path);
            if promoted {
                click(&mut ui, "editor-btn-promote");
                until(&mut ui, &shell, |s| s.editor_state.active_tab().is_some());
            }
            click(&mut ui, "editor-code-surface");
            if find_field {
                click(&mut ui, "editor-btn-find");
                ui.simulate_input("beta");
            }
            let mac = cfg!(target_os = "macos");
            let mut settings = netcatty_domain::models::AppSettings::default();
            settings.extras.insert("hotkeyScheme".into(), if mac { "mac" } else { "pc" }.into());
            settings.custom_key_bindings = serde_json::from_value(serde_json::json!({
                "close-tab":{"mac":"⌘ + F","pc":"Ctrl + F","extra":[{"mac":"⌘ + A","pc":"Ctrl + A"}]}
            })).unwrap();
            ui.update(|w, cx| {
                crate::chrome::settings::font_zoom::publish(Some(&settings), cx);
                w.render_frame(cx);
            });
            let key = match (mac, find_field) {
                (true, false) => "cmd-f", (false, false) => "ctrl-f",
                (true, true) => "cmd-a", (false, true) => "ctrl-a",
            };
            ui.simulate_keystrokes(key);
            ui.run_until_parked();
            ui.read(|cx| {
                let state = &shell.read(cx).editor_state;
                assert!(state.modal.is_none() && state.tabs.is_empty(), "promoted={promoted} key={key}");
            });
        }
    }
}

#[::core::prelude::v1::test]
fn editor_scoped_save_paste_and_find_follow_the_current_document_and_field() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| crate::shell::bind_global_keybindings(cx));
    click(&mut ui, "root-tab-sftp");
    let (all, find, paste, save, modified) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-f", "cmd-v", "cmd-s", "cmd-shift-s cmd-alt-s ctrl-s")
    } else {
        ("ctrl-a", "ctrl-f", "ctrl-v", "ctrl-s", "ctrl-shift-s ctrl-alt-s cmd-s")
    };
    let first = root.path().join("one.txt");
    let second = root.path().join("two.txt");
    for (path, text) in [(&first, "first"), (&second, "second")] {
        std::fs::write(path, "before").unwrap();
        super::super::active_chrome::tests::open_local_editor(&mut ui, &shell, path);
        click(&mut ui, "editor-code-surface");
        ui.simulate_keystrokes(all);
        ui.simulate_input(text);
        ui.simulate_keystrokes(modified);
        ui.run_until_parked();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "before");
        ui.simulate_keystrokes(save);
        until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().is_some_and(|m| !m.is_dirty() && !m.is_saving()));
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
        ui.simulate_keystrokes(all);
        ui.simulate_keystrokes(find);
        until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().is_some_and(|m| m.find.query() == text));
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("needle".to_owned())));
        ui.simulate_keystrokes(all);
        ui.simulate_keystrokes(paste);
        until(&mut ui, &shell, |s| s.editor_state.modal.as_ref().is_some_and(|m| m.find.query() == "needle"));
        ui.read(|cx| assert_eq!(shell.read(cx).editor_state.modal.as_ref().unwrap().content, text));
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        ui.simulate_keystrokes("escape");
        until(&mut ui, &shell, |s| s.editor_state.modal.is_none());
    }
    assert_eq!(std::fs::read_to_string(first).unwrap(), "first");
}
