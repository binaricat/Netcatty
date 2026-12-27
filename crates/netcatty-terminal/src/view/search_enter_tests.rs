use super::super::paste_tests::with_window;
use super::*;

#[::core::prelude::v1::test]
fn modified_enter_navigates_wrapped_search_selection_in_both_directions() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            let engine = &session.read(cx).engine;
            let cols = engine.dimensions().0;
            engine.feed_bytes(&vec![b'.'; cols - 2]);
            engine.feed_bytes("Ro界ad\r\nro\r\n界ad\r\nRO界AD\r\nro界ad".as_bytes());
            w.input("ro界ad", cx);
            w.render_frame(cx);
        });
        let check = |ui: &mut VisualTestContext, expected: &str, key: &str| {
            ui.update(|w, cx| {
                w.render_frame(cx);
                let s = session.read(cx);
                assert_eq!(s.search.match_count(), 3);
                assert_eq!(s.copy_selection().as_deref(), Some(expected), "{key}");
                let search = view.read(cx).search_input.as_ref().unwrap().read(cx);
                assert!(search.focus_handle(cx).is_focused(w));
                assert_eq!(search.value().as_str(), "ro界ad");
            });
            assert!(sink.written_utf8().is_empty());
        };
        check(ui, "Ro界ad", "initial");
        for key in [
            "alt-enter",
            "ctrl-enter",
            "cmd-enter",
            "ctrl-alt-enter",
            "cmd-alt-enter",
            "ctrl-cmd-enter",
            "ctrl-cmd-alt-enter",
            "enter",
        ] {
            ui.simulate_keystrokes(key);
            check(ui, "RO界AD", key);
            let prev = format!("shift-{key}");
            ui.simulate_keystrokes(&prev);
            check(ui, "Ro界ad", &prev);
        }
    });
}

#[::core::prelude::v1::test]
fn search_mounted_over_active_grid_and_field_padding_keep_input_out_of_pty() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            session.update(cx, |s, cx| s.set_search_open(true, cx));
            w.render_frame(cx);
            w.render_frame(cx);
            let field = view.read(cx).search_input.as_ref().unwrap().read(cx);
            assert!(field.focus_handle(cx).is_focused(w));
            w.input("abc", cx);
        });
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(session.read(cx).search.query, "abc");
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
            assert!(view.read(cx).focus_handle.is_focused(w));
        });
        let bar = ui.debug_bounds("terminal-search-bar").unwrap();
        let text = ui.debug_bounds("terminal-search-text").unwrap();
        // 8px strip padding + 28px field padding (pl-7).
        assert_eq!(text.origin.x - bar.origin.x, px(36.));
        let position = bar.origin + gpui_kit::point(px(11.), px(12.));
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| {
            w.render_frame(cx);
            let field = view.read(cx).search_input.as_ref().unwrap().read(cx);
            assert!(field.focus_handle(cx).is_focused(w));
            w.input("z", cx);
        });
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert!(session.read(cx).search.query.contains('z'));
        });
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn search_paste_preserves_line_boundaries_like_chromium_single_line_input() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            session.read(cx).engine.feed_bytes(b"ab\r\nA B\r\na  B");
            w.input("previous", cx);
            w.render_frame(cx);
        });
        for (text, query, selected) in [
            ("a\nb", "a b", "A B"),
            ("a\rb", "a b", "A B"),
            ("a\r\nb\n", "a b", "A B"),
            ("a\n\nb\r\n", "a  b", "a  B"),
            ("\nb", " b", " B"),
            ("ab\n", "ab", "ab"),
            ("\r\n\r\n", "", ""),
        ] {
            ui.update(|w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
                view.update(cx, |v, cx| v.request_search_focus(cx));
                w.render_frame(cx);
                w.render_frame(cx);
            });
            ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            });
            ui.update(|w, cx| {
                w.render_frame(cx);
                let s = session.read(cx);
                assert_eq!(s.search.query, query, "{text:?}");
                assert_eq!(
                    s.copy_selection().as_deref(),
                    (!selected.is_empty()).then_some(selected),
                    "{text:?}"
                );
                assert!(view
                    .read(cx)
                    .search_input
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(w));
            });
            assert!(sink.written_utf8().is_empty());
        }
    });
}

#[::core::prelude::v1::test]
fn search_arrow_owns_click_and_repeat_keys_after_grid_focus() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            session.read(cx).engine.feed_bytes(b"red RED Red");
            w.input("red", cx);
            w.render_frame(cx);
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        for (button, first, second, third) in [
            ("terminal-search-next", "RED", "Red", "red"),
            ("terminal-search-previous", "Red", "RED", "red"),
        ] {
            super::super::wave2_ui_tests::click_selector(ui, button);
            for (key, expected) in [
                ("k", first),
                ("enter", second),
                ("space", third),
                ("f3", third),
                ("escape", third),
            ] {
                let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
                ui.simulate_event(gpui_kit::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                ui.simulate_event(gpui_kit::KeyUpEvent { keystroke });
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    assert_eq!(sink.written_utf8(), "", "{button} {key}");
                    let s = session.read(cx);
                    assert_eq!(s.search.query, "red", "{button} {key}");
                    assert_eq!(
                        s.copy_selection().as_deref(),
                        Some(expected),
                        "{button} {key}"
                    );
                    assert!(!view.read(cx).focus_handle.is_focused(w));
                });
            }
        }
    });
}

#[::core::prelude::v1::test]
fn search_session_focus_token_reselects_a_mounted_query_once() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            w.input("old", cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
            session.update(cx, |s, cx| s.set_search_open(true, cx));
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let input = view.read(cx).search_input.as_ref().unwrap().read(cx);
            assert!(input.focus_handle(cx).is_focused(w));
            w.input("new", cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| {
            assert_eq!(session.read(cx).search.query, "new");
            session.update(cx, |_, cx| cx.notify());
            w.render_frame(cx);
            w.input("!", cx);
        });
        ui.run_until_parked();
        ui.update(|_, cx| assert_eq!(session.read(cx).search.query, "new!"));
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn search_field_padding_moves_caret_and_extends_selection_from_original_anchor() {
    with_window(|ui, view, session, sink| {
        let field = ui.update(|w, cx| {
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            w.input("abc界", cx);
            w.render_frame(cx);
            view.read(cx).search_input.clone().unwrap()
        });
        let text = ui.debug_bounds("terminal-search-text").unwrap();
        let left = text.left() - px(12.);
        let right = text.right() + px(4.);
        ui.update(|_, cx| field.update(cx, |f, cx| f.set_selected_range(2..2, cx)));
        for (x, click_count, shift, selection, caret) in [
            (left, 1, true, 0..2, 0),
            (right, 1, true, 2..6, 6),
            (left, 1, false, 0..0, 0),
            (right, 1, false, 6..6, 6),
            (left, 2, false, 0..3, 3),
            (right, 2, false, 3..6, 6),
            (left, 3, false, 0..6, 6),
            (right, 1, false, 6..6, 6),
            (right, 3, false, 0..6, 6),
        ] {
            let position = gpui_kit::point(x, text.center().y);
            let modifiers = gpui_kit::Modifiers {
                shift,
                ..Default::default()
            };
            ui.simulate_event(MouseDownEvent {
                position,
                modifiers,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position,
                modifiers,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(field.read(cx).focus_handle(cx).is_focused(w));
                assert_eq!(field.read(cx).selected_range(), selection);
                assert_eq!(field.read(cx).cursor(), caret);
                assert_eq!(session.read(cx).search.query, "abc界");
            });
        }
        assert!(sink.written_utf8().is_empty());
    });
}
