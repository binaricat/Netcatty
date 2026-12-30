use super::*;

#[::core::prelude::v1::test]
fn tracked_right_click_keeps_mouse_pair_and_runs_only_the_assigned_action() {
    for (right, text) in [
        ("paste", "safe-text"),
        ("paste", "first\nsecond"),
        ("select-word", ""),
        ("context-menu", ""),
    ] {
        with_window(|ui, view, session, sink| {
            let at = ui.update(|w, cx| {
                crate::input::MousePreferences {
                    right,
                    long_press: true,
                    copy_on_select: false,
                    fullscreen_menu: false,
                    ..Default::default()
                }
                .publish(cx);
                cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
                session
                    .read(cx)
                    .engine
                    .feed_bytes(b"tracked\x1b[?1000h\x1b[?1006h");
                w.render_frame(cx);
                view.read(cx).metrics.lock().cell_bounds(2, 0).center()
            });
            ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
            ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert!(view.read(cx).context_menu.is_none());
                let s = session.read(cx);
                assert_eq!(s.active_prompt.is_some(), text.contains('\n'));
                assert_eq!(
                    s.copy_selection().is_some_and(|s| s.contains("tracked")),
                    right == "select-word"
                );
            });
            let payload = if text == "safe-text" { text } else { "" };
            assert_eq!(
                sink.written_utf8(),
                format!("\x1b[<2;3;1M\x1b[<2;3;1m{payload}")
            );
        });
    }
}

#[::core::prelude::v1::test]
fn tracked_right_click_does_not_paste_after_drag_or_shift_menu() {
    with_window(|ui, view, session, sink| {
        let (at, drag) = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "paste",
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("never".into()));
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1000h\x1b[?1006h");
            w.render_frame(cx);
            let m = *view.read(cx).metrics.lock();
            (m.cell_bounds(2, 0).center(), m.cell_bounds(7, 0).center())
        });
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.simulate_mouse_move(drag, Some(MouseButton::Right), Default::default());
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        let shift = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        ui.simulate_mouse_down(at, MouseButton::Right, shift);
        ui.simulate_mouse_up(at, MouseButton::Right, shift);
        assert!(ui.read(|cx| view.read(cx).context_menu.is_some()));
        assert_eq!(sink.written_utf8(), "\x1b[<2;3;1M\x1b[<2;3;1m");
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn mac_canvas_right_click_selects_words_without_replacing_existing_ranges_or_copying_twice() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            session
                .read(cx)
                .engine
                .feed_bytes("alpha bravo\r\ncharlie delta\r\n中文123 test".as_bytes());
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let click =
            |ui: &mut VisualTestContext, col, row, shift, copy, expected: &str, clipboard: &str| {
                ui.update(|w, cx| {
                    crate::input::MousePreferences {
                        right: "context-menu",
                        copy_on_select: copy,
                        ..Default::default()
                    }
                    .publish(cx);
                    cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                    view.update(cx, |v, cx| {
                        v.context_menu = None;
                        cx.notify();
                    });
                    w.render_frame(cx);
                });
                let pos = m.cell_bounds(col, row).center();
                let mods = gpui_kit::Modifiers {
                    shift,
                    ..Default::default()
                };
                ui.simulate_mouse_down(pos, MouseButton::Right, mods);
                ui.simulate_mouse_up(pos, MouseButton::Right, mods);
                wait_for_auto_copy(ui);
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    assert!(view.read(cx).context_menu.is_some());
                    assert_eq!(
                        session.read(cx).copy_selection().unwrap_or_default(),
                        expected
                    );
                    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), clipboard);
                });
            };
        click(ui, 2, 0, false, false, "alpha", "keep");
        click(ui, 4, 0, false, true, "alpha", "keep");
        click(ui, 7, 0, false, true, "bravo", "bravo");
        click(ui, 5, 0, false, true, "bravo", "keep");
        click(ui, 18, 1, false, true, "bravo", "keep");
        click(ui, 2, 1, true, true, "charlie", "charlie");
        click(ui, 1, 2, false, true, "中文123", "中文123");
        ui.read(|cx| {
            let e = &session.read(cx).engine;
            e.start_selection(SelectionType::Simple, 0, 0, Side::Left);
            e.update_selection(9, 0, Side::Right);
        });
        click(ui, 6, 0, false, true, "alpha brav", "keep");
        click(ui, 9, 1, false, true, "delta", "delta");
        ui.read(|cx| session.read(cx).engine.clear_selection());
        click(ui, 18, 0, false, true, "", "keep");
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn paste_binding_on_a_word_uses_original_clipboard_instead_of_auto_copying_the_word() {
    with_window(|ui, view, session, sink| {
        let at = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "paste",
                long_press: false,
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("original".into()));
            session.read(cx).engine.feed_bytes(b"do-not-copy");
            w.render_frame(cx);
            view.read(cx).metrics.lock().cell_bounds(2, 0).center()
        });
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        ui.run_until_parked();
        assert_eq!(sink.written_utf8(), "original");
        ui.update(|_, cx| {
            assert!(view.read(cx).context_menu.is_none());
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "original"
            );
        });
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn mac_right_click_link_preserves_partial_selection_at_rounded_pointer_edge() {
    with_window(|ui, view, session, sink| {
        let url = "https://abc.test/full-path";
        let metrics = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "context-menu",
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            let engine = &session.read(cx).engine;
            engine.feed_bytes(url.as_bytes());
            engine.feed_bytes(b"\r\n\x1b]8;;https://hidden.invalid\x07label---abc-more\x1b]8;;\x07");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        for (row, label) in [(0, url), (1, "label---abc-more")] {
            for (col, right, keep) in [
                (7, false, false),
                (7, true, true),
                (8, false, true),
                (10, false, true),
                (10, true, false),
                (11, false, false),
            ] {
                ui.update(|w, cx| {
                    view.update(cx, |v, cx| {
                        v.context_menu = None;
                        cx.notify();
                    });
                    let engine = &session.read(cx).engine;
                    engine.start_selection(SelectionType::Simple, 8, row, Side::Left);
                    engine.update_selection(10, row, Side::Right);
                    cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                    w.render_frame(cx);
                });
                let mut pos = metrics.cell_bounds(col, row).center();
                pos.x += metrics.cell_width * if right { 0.3 } else { -0.3 };
                ui.simulate_mouse_move(pos, None, Default::default());
                ui.simulate_mouse_down(pos, MouseButton::Right, Default::default());
                ui.simulate_mouse_up(pos, MouseButton::Right, Default::default());
                wait_for_auto_copy(ui);
                ui.read(|cx| {
                    assert!(view.read(cx).context_menu.is_some());
                    assert_eq!(
                        session.read(cx).copy_selection().as_deref(),
                        Some(if keep { "abc" } else { label }),
                        "row={row} col={col} right={right}"
                    );
                    assert_eq!(
                        cx.read_from_clipboard().unwrap().text().unwrap(),
                        if keep { "keep" } else { label }
                    );
                });
            }
        }
        assert!(sink.written_utf8().is_empty());
    });
}
