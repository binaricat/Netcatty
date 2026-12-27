use super::*;

#[::core::prelude::v1::test]
fn snippet_draft_semantic_completion_definition_warning_and_save() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    let editor = ui.update(|w, cx| {
        let key = format!(
            "{}code",
            shell.read(cx).quick_script_editor.as_ref().unwrap().prefix
        );
        UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx)
    });
    let code = "const 输出 = await nct.screen.getText();\n输出.spli";
    type_in(&mut ui, "quick-script-code", code);
    ui.simulate_keystrokes("ctrl-space");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(editor.read(cx).value().to_string(), format!("{code}t")));
    type_in(&mut ui, "quick-script-code", "const 输出 = 1;\n输出++");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_secs(1));
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(editor.read(cx).diagnostics().unwrap().len(), 1));
    let valid = "const 输出 = 1;\nreturn 输出";
    type_in(&mut ui, "quick-script-code", valid);
    ui.simulate_keystrokes("f12");
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(editor.read(cx).selected_range(), 6..12));
    click(&mut ui, "quick-script-save");
    assert_eq!(
        disk(dir.path())
            .iter()
            .find(|s| s.id == "js")
            .unwrap()
            .command,
        valid
    );
}

#[::core::prelude::v1::test]
fn snippet_grid_reorders_with_motion_and_respects_reduced_motion() {
    for reduced in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = arrange(dir.path());
        ui.update(|w, cx| {
            cx.set_reduce_motion(reduced);
            w.render_frame(cx);
        });
        let painted = |ui: &VisualTestContext| {
            ui.read(|cx| shell.read(cx).vault_subpages.snippets.painted_card("js"))
        };
        let first = ui.debug_bounds("snip-item-disk").unwrap();
        let start = ui.debug_bounds("snip-item-js").unwrap().center();
        let end = point(first.left() + px(15.), first.center().y);
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(
            start + point(px(9.), px(0.)),
            Some(MouseButton::Left),
            Default::default(),
        );
        // Reordering starts from the last painted drag frame, including hover lift.
        let (before, _) = painted(&ui);
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        let (initial, active) = painted(&ui);
        assert!(active);
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(45));
        ui.update(|w, cx| w.render_frame(cx));
        let (middle, _) = painted(&ui);
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_millis(150));
        ui.update(|w, cx| w.render_frame(cx));
        let (after, active) = painted(&ui);
        assert!(!active);
        // At 1250px there are two columns. JS moves up one row and right
        // one column. Mouse-up adds the independent 2px hover lift.
        assert_eq!(after.x, first.left());
        assert_ne!(before.x, after.x);
        assert!(
            (first.top() - after.y).abs() <= px(2.),
            "{first:?} {after:?}"
        );
        if reduced {
            assert_eq!(initial, middle);
            assert_eq!(initial, first.origin);
        } else {
            assert_eq!(initial, before);
            assert!(middle.y < before.y && middle.y > first.top());
            assert!(middle.x > after.x.min(before.x) && middle.x < after.x.max(before.x));
        }
    }
}

#[::core::prelude::v1::test]
fn snippet_draft_form_member_completes_in_aside_and_drag_escape_clears_indicator() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    let original = disk(dir.path());
    click(&mut ui, "snippets-view-mode-btn");
    click(&mut ui, "snippet-choice-snippets.view.list");
    let start = ui.debug_bounds("snip-item-js").unwrap().center();
    let end = ui.debug_bounds("snip-item-disk").unwrap().center();
    ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(
        start + point(px(9.), px(0.)),
        Some(MouseButton::Left),
        Default::default(),
    );
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    let track = ui.debug_bounds("snippet-drop-line").unwrap();
    let ink = ui.debug_bounds("snippet-drop-ink").unwrap();
    assert!((ink.size.width - track.size.width * 0.96).abs() <= px(1.));
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(150));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.debug_bounds("snippet-drop-ink").unwrap().size.width,
        track.size.width
    );
    ui.simulate_keystrokes("escape");
    ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-drop-line").is_none());
    assert_eq!(disk(dir.path()), original);
    click(&mut ui, "snip-item-js");
    let code="const config = await nct.dialog.form({fields:[{name:'retries',type:'number'}]});\nconfig.retr";
    type_in(&mut ui, "snippet-command-surface", code);
    ui.simulate_keystrokes("ctrl-space");
    ui.run_until_parked();
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    click(&mut ui, "snippets-aside-open-editor");
    let value = ui.update(|w, cx| {
        let key = format!(
            "{}code",
            shell.read(cx).quick_script_editor.as_ref().unwrap().prefix
        );
        UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx)
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(value, format!("{code}ies"));
    assert_eq!(disk(dir.path()), original);
}
#[::core::prelude::v1::test]
fn snippet_draft_parameter_hint_and_scoped_rename_in_the_live_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    type_in(
        &mut ui,
        "quick-script-code",
        "await nct.dialog.prompt('A,B', ",
    );
    assert!(ui.debug_bounds("script-parameter-hint").is_some());
    let src = "const 名称=42; function f(名称){return 名称;} // 名称\nreturn 名称";
    type_in(&mut ui, "quick-script-code", src);
    assert!(ui.debug_bounds("script-parameter-hint").is_none());
    ui.simulate_keystrokes("f2");
    ui.run_until_parked();
    ui.simulate_input("answer");
    ui.run_until_parked();
    click(&mut ui, "quick-script-save");
    assert_eq!(
        disk(dir.path())
            .iter()
            .find(|s| s.id == "js")
            .unwrap()
            .command,
        "const answer=42; function f(名称){return 名称;} // 名称\nreturn answer"
    );
}

#[::core::prelude::v1::test]
fn snippet_draft_reference_selection_distributes_multiline_paste_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    let editor = ui.update(|w, cx| {
        let key = format!(
            "{}code",
            shell.read(cx).quick_script_editor.as_ref().unwrap().prefix
        );
        UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx)
    });
    let src = "let port=22; return port";
    type_in(&mut ui, "quick-script-code", src);
    ui.simulate_keystrokes("shift-f12");
    ui.run_until_parked();
    ui.update(|_, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("ssh\nhttps".into()))
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    });
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            editor.read(cx).value().to_string(),
            "let ssh=22; return https"
        )
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(editor.read(cx).value().to_string(), src));
}
#[::core::prelude::v1::test]
fn snippet_draft_format_and_signature_survive_language_theme_and_scale_changes() {
    use crate::theme::ThemeModePreference;
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    click(&mut ui, "snip-item-js");
    click(&mut ui, "snippets-aside-open-editor");
    let editor = ui.update(|w, cx| {
        let key = format!(
            "{}code",
            shell.read(cx).quick_script_editor.as_ref().unwrap().prefix
        );
        UiInputRegistry::ensure_code_editor(&key, "", "javascript", true, w, cx)
    });
    for (lang, theme, scale) in [
        ("zh-CN", ThemeModePreference::Dark, 2.),
        ("en", ThemeModePreference::Light, 1.),
    ] {
        ui.simulate_scale_factor_change(scale);
        ui.update(|w, cx| {
            let appearance = shell.read(cx).appearance.clone();
            appearance.update(cx, |s, cx| {
                s.set_ui_language(lang, cx);
                s.set_theme_mode(theme, cx);
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        type_in(&mut ui, "quick-script-code", "nct.dialog.prompt('主机', ");
        let body = ui.debug_bounds("quick-script-code").unwrap();
        let hint = ui.debug_bounds("script-parameter-hint").unwrap();
        assert!(
            hint.left() >= body.left()
                && hint.right() <= body.right()
                && hint.bottom() <= body.bottom()
        );
    }
    let input = "if(ok){const a=1;log(a);}";
    type_in(&mut ui, "quick-script-code", input);
    ui.simulate_keystrokes("alt-shift-f");
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            editor.read(cx).value().to_string(),
            "if (ok) {\n  const a = 1;\n  log(a);\n}"
        )
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    ui.run_until_parked();
    ui.read(|cx| assert_eq!(editor.read(cx).value().to_string(), input));
}

#[::core::prelude::v1::test]
fn snippet_draft_multiline_hover_and_large_library_preserve_source() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = arrange(dir.path());
    let saved = disk(dir.path());
    ui.update(|w, _| w.activate_window());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let state = &mut s.vault_subpages.snippets;
            let sample = state.items.iter().find(|s| s.id == "js").unwrap().clone();
            for index in 0..2048 {
                let mut item = sample.clone();
                item.id = format!("extra-{index}");
                item.name = format!("Zzz {index:04}");
                item.code = format!(
                    "// {}\nreturn 'needle-{index:04}'",
                    "long source ".repeat(300)
                );
                state.items.push(item);
            }
            state.search_query = "needle-2047".into();
            let found = state.visible_items();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].id, "extra-2047");
            state.search_query.clear();
            cx.notify();
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    let preview = ui.debug_bounds("snip-preview-js").unwrap();
    assert!(ui.debug_bounds("snip-preview-extra-2047").is_none());
    ui.simulate_mouse_move(point(px(2.), px(2.)), None, Default::default());
    ui.run_until_parked();
    ui.update(|w,cx| w.render_frame(cx));
    ui.simulate_mouse_move(preview.center(), None, Default::default());
    for _ in 0..12 {
        ui.update(|w,cx| w.render_frame(cx));
        ui.run_until_parked();
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(80));
        ui.run_until_parked();
        if ui.debug_bounds("snippet-command-tooltip").is_some() { break; }
    }
    ui.update(|w,cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-command-tooltip").is_some(), "hover target {:?}, window state {:?}",preview,
        ui.update(|w,_| (w.mouse_position(),w.is_window_active(),w.painted_quads().len())));
    ui.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("snippet-command-tooltip").is_none());
    assert_eq!(disk(dir.path()), saved);
}
