use super::paste_tests::with_window;
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn ime_preedit_candidate_bounds_cover_visible_text_and_stop_at_the_last_cell() {
    with_window(|ui, view, session, sink| {
        for (prefix, text, remaining) in [
            ("\x1b[H", "nihao", None),
            ("\x1b[2;1H", "changchengzhongwen", Some(2)),
            ("\x1b[?1049h\x1b[3;1H", "中文标点，", Some(2)),
            ("\x1b[4;1H", "jianding", Some(1)),
        ] {
            ui.update(|w, cx| {
                view.read(cx).focus_handle.clone().focus(w, cx);
                w.render_frame(cx);
                let engine = &session.read(cx).engine;
                let cols = engine.dimensions().0;
                engine.feed_bytes(prefix.as_bytes());
                let n = match remaining {
                    None => 3,
                    Some(1) => cols,
                    Some(n) => cols - n,
                };
                engine.feed_bytes(&vec![b'a'; n]);
                let snap = engine.snapshot(false);
                let immediate = view.update(cx, |v, cx| {
                    v.replace_and_mark_text_in_range(None, text, None, w, cx);
                    v.bounds_for_range(0..0, Bounds::default(), w, cx)
                });
                w.render_frame(cx);
                let m = *view.read(cx).metrics.lock();
                let start = m.cell_bounds(snap.cursor_col, snap.cursor_row);
                let bounds = view
                    .update(cx, |v, cx| {
                        v.bounds_for_range(0..text.encode_utf16().count(), m.bounds, w, cx)
                    })
                    .unwrap();
                assert_eq!(immediate, Some(bounds));
                assert_eq!(bounds.origin, start.origin);
                assert_eq!(bounds.size.height, m.line_height);
                if let Some(n) = remaining {
                    assert_eq!(bounds.size.width, m.cell_width * n as f32);
                } else {
                    assert!(bounds.size.width > m.cell_width * 3., "{bounds:?}");
                }
                view.update(cx, |v, cx| v.unmark_text(w, cx));
            });
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn ime_preedit_rejects_invalid_utf16_and_commits_punctuation_exactly_once() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.replace_and_mark_text_in_range(None, "a😀中", Some(40..44), w, cx);
                assert_eq!(v.selected_text_range(false, w, cx).unwrap().range, 4..4);
                assert_eq!(
                    v.text_for_range(1..3, &mut None, w, cx).as_deref(),
                    Some("😀")
                );
                assert_eq!(v.text_for_range(2..3, &mut None, w, cx), None);
                assert!(v
                    .text_for_range(std::ops::Range { start: 3, end: 1 }, &mut None, w, cx)
                    .is_none());
                v.replace_text_in_range(None, "中，\u{200b}😀", w, cx);
                assert_eq!(v.marked_text_range(w, cx), None);
            })
        });
        ui.run_until_parked();
        assert_eq!(sink.written_utf8(), "中，😀");
    });
}

fn down(key: &'static str) -> KeyDownEvent {
    let mut stroke = gpui_kit::Keystroke::parse(key).unwrap();
    stroke.key_char = Some(key.to_owned());
    KeyDownEvent {
        keystroke: stroke,
        is_held: false,
        prefer_character_input: false,
    }
}

fn up(key: &str) -> gpui_kit::KeyUpEvent {
    let mut stroke = gpui_kit::Keystroke::parse("a").unwrap();
    stroke.key = key.to_owned();
    stroke.key_char = None;
    gpui_kit::KeyUpEvent { keystroke: stroke }
}

#[::core::prelude::v1::test]
fn deferred_win32_ime_keeps_ascii_physical_pairs_and_sends_only_remapped_text() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            let engine = &session.read(cx).engine;
            engine.set_conpty_supported(true);
            engine.feed_bytes(b"\x1b[?9001h");
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        let commit = |ui: &mut gpui_kit::VisualTestContext, text: &str| {
            ui.update(|w, cx| view.update(cx, |v, cx| v.replace_text_in_range(None, text, w, cx)));
        };
        let dollar = "\x1b[52;5;36;1;16;1_\x1b[52;5;36;0;16;1_";
        let underscore = "\x1b[189;12;95;1;16;1_\x1b[189;12;95;0;16;1_";
        ui.simulate_event(down("$"));
        assert_eq!(sink.written_utf8(), "");
        commit(ui, "$");
        assert_eq!(sink.written_utf8(), dollar);
        ui.simulate_event(up("4"));
        ui.simulate_event(down("_"));
        ui.simulate_event(up("-"));
        assert_eq!(sink.written_utf8(), format!("{dollar}{underscore}"));
        ui.simulate_event(down("$"));
        commit(ui, "￥");
        ui.simulate_event(up("Process"));
        ui.simulate_event(down(","));
        commit(ui, "\u{200b}");
        ui.simulate_event(up("Process"));
        ui.simulate_event(down("_"));
        ui.simulate_event(up("Process"));
        assert_eq!(
            sink.written_utf8(),
            format!("{dollar}{underscore}￥{underscore}")
        );
    });
}

#[::core::prelude::v1::test]
fn deferred_win32_ime_does_not_leak_across_focus_mode_or_composition() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            let engine = &session.read(cx).engine;
            engine.set_conpty_supported(true);
            engine.feed_bytes(b"\x1b[?9001h");
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_event(down(","));
        ui.update(|_, cx| view.update(cx, |v, cx| v.release_keyboard(cx)));
        ui.simulate_event(up(","));
        ui.simulate_event(down("$"));
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?9001l\x1b[?9001h")
        });
        ui.simulate_event(up("4"));
        ui.simulate_event(down(","));
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.replace_and_mark_text_in_range(None, "ni", None, w, cx)
            })
        });
        ui.simulate_event(up("Process"));
        ui.update(|w, cx| view.update(cx, |v, cx| v.replace_text_in_range(None, "你", w, cx)));
        assert_eq!(sink.written_utf8(), "你");
    });
}

#[::core::prelude::v1::test]
fn native_remapped_ime_candidates_do_not_emit_ascii_kitty_events() {
    for enhanced in [false, true] {
        super::paste_tests::with_keyboard_window(enhanced, |ui, view, session, sink| {
            ui.update(|w, cx| {
                session.read(cx).engine.feed_bytes(b"\x1b[>31u");
                view.read(cx).focus_handle.clone().focus(w, cx);
                w.render_frame(cx);
            });
            for (key, text) in [(",", "，"), ("2", "你"), ("space", "好")] {
                let mut event = down(key);
                event.keystroke.key_char = Some(text.to_string());
                ui.simulate_event(event);
                ui.simulate_event(up(key));
            }
            let expected = if enhanced {
                "\x1b[0;;65292u\x1b[0;;20320u\x1b[0;;22909u"
            } else {
                "，你好"
            };
            assert_eq!(sink.written_utf8(), expected);
        });
    }
}

#[::core::prelude::v1::test]
fn deferred_win32_ime_lost_release_flushes_before_text_and_discards_before_control() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            let engine = &session.read(cx).engine;
            engine.set_conpty_supported(true);
            engine.feed_bytes(b"\x1b[?9001h");
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_event(down("$"));
        ui.simulate_event(down("_"));
        let mut ctrl = down("a");
        ctrl.keystroke.modifiers.control = true;
        ctrl.keystroke.key_char = None;
        ui.simulate_event(ctrl);
        assert_eq!(
            sink.written_utf8(),
            "\x1b[52;5;36;1;16;1_\x1b[52;5;36;0;16;1_\x1b[65;30;1;1;8;1_"
        );
    });
}
