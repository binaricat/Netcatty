use super::*;
use gpui_kit::Modifiers;

#[::core::prelude::v1::test]
fn only_matching_wrapped_occurrences_activate_and_osc8_still_requires_confirmation() {
    with_window(|ui, view, session, sink| {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let cb = opened.clone();
        let m = ui.update(|w, cx| {
            view.update(cx, |v, _| {
                v.callbacks.on_open_url = Some(Arc::new(move |url| cb.lock().push(url)))
            });
            let m = *view.read(cx).metrics.lock();
            let link = format!("https://example.org/{}", "a".repeat(m.cols));
            let osc = format!(
                "\x1b]8;;https://osc.example/\x1b\\{}\x1b]8;;\x1b\\",
                "B".repeat(m.cols + 12)
            );
            session
                .read(cx)
                .engine
                .feed_bytes(format!("{link}\r\n{link}\r\n{osc}").as_bytes());
            w.render_frame(cx);
            m
        });
        let drag = |ui: &mut VisualTestContext, row| {
            let from = m.cell_bounds(3, row).center();
            let to = m.cell_bounds(6, row + 1).center();
            ui.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
            ui.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
            ui.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        };
        drag(ui, 0);
        assert_eq!(
            &*opened.lock(),
            &[format!("https://example.org/{}", "a".repeat(m.cols))]
        );
        drag(ui, 1);
        assert_eq!(opened.lock().len(), 1);
        assert!(ui.read(|cx| session.read(cx).engine.has_selection()));
        drag(ui, 4);
        assert_eq!(opened.lock().len(), 1);
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_some());
        ui.simulate_keystrokes("escape");
        assert_eq!(opened.lock().len(), 1);
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn reporting_link_click_uses_release_modifiers_without_losing_the_pty_release() {
    with_window(|ui, view, session, sink| {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let cb = opened.clone();
        let m=ui.update(|w,cx|{
            view.update(cx,|v,_|v.callbacks.on_open_url=Some(Arc::new(move|url|cb.lock().push(url))));
            session.read(cx).engine.feed_bytes(b"https://example.org/path/abcd\r\n\x1b]8;;https://osc.example/\x1b\\ClickHere\x1b]8;;\x1b\\\x1b[?1002;1006h");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let none = Modifiers::none();
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        let mut reports = String::new();
        for (modifier, down, up, count, row, wire) in [
            (
                LinkModifier::None,
                none,
                none,
                1,
                0,
                "\x1b[<0;3;1M\x1b[<32;9;1M\x1b[<0;9;1m",
            ),
            (
                LinkModifier::Ctrl,
                none,
                none,
                1,
                0,
                "\x1b[<0;3;1M\x1b[<32;9;1M\x1b[<0;9;1m",
            ),
            (
                LinkModifier::Ctrl,
                ctrl,
                ctrl,
                2,
                0,
                "\x1b[<16;3;1M\x1b[<48;9;1M\x1b[<16;9;1m",
            ),
            (
                LinkModifier::Ctrl,
                none,
                ctrl,
                3,
                0,
                "\x1b[<0;3;1M\x1b[<48;9;1M\x1b[<16;9;1m",
            ),
            (
                LinkModifier::Ctrl,
                ctrl,
                none,
                3,
                0,
                "\x1b[<16;3;1M\x1b[<32;9;1M\x1b[<0;9;1m",
            ),
            (
                LinkModifier::None,
                none,
                none,
                3,
                1,
                "\x1b[<0;3;2M\x1b[<32;9;2M\x1b[<0;9;2m",
            ),
        ] {
            ui.update(|_, cx| session.update(cx, |s, _| s.config.link_modifier = modifier));
            let from = m.cell_bounds(2, row).center();
            let to = m.cell_bounds(8, row).center();
            ui.simulate_mouse_down(from, MouseButton::Left, down);
            ui.simulate_mouse_move(to, Some(MouseButton::Left), up);
            ui.simulate_mouse_up(to, MouseButton::Left, up);
            reports.push_str(wire);
            assert_eq!(sink.written_utf8(), reports);
            assert_eq!(opened.lock().len(), count);
            assert!(!ui.read(|cx| view.read(cx).left_reported));
        }
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_some());
    });
}

#[::core::prelude::v1::test]
fn wrapped_hover_spans_all_rows_without_granting_click_or_osc_approval() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            view.update(cx, |v, _| {
                v.callbacks.on_open_url = Some(Arc::new(|_| panic!("unmodified click opened URL")))
            });
            session.update(cx, |s, _| s.config.link_modifier = LinkModifier::Ctrl);
            let m = *view.read(cx).metrics.lock();
            let base = "https://example.org/";
            let suffix = "a".repeat(m.cols + 5 - base.len());
            let label = "B".repeat(m.cols + 6);
            session.read(cx).engine.feed_bytes(
                format!(
                    "{base}{suffix}\r\n\x1b]8;;https://osc.example/\x1b\\{label}\x1b]8;;\x1b\\"
                )
                .as_bytes(),
            );
            w.render_frame(cx);
            m
        });
        for (row, end_col) in [(0, 5), (2, 6)] {
            let span = HoverSpan {
                first_row: row,
                last_row: row + 1,
                first_col: 0,
                end_col,
            };
            for (col, line, want) in [
                (2, row, Some(span)),
                (3, row + 1, Some(span)),
                (end_col, row + 1, None),
            ] {
                let pt = m.cell_bounds(col, line).center();
                ui.simulate_mouse_move(pt, None, Modifiers::none());
                ui.update(|w, cx| w.render_frame(cx));
                assert_eq!(ui.read(|cx| view.read(cx).hovered_link), want);
            }
            let pt = m.cell_bounds(3, row + 1).center();
            ui.simulate_mouse_down(pt, MouseButton::Left, Modifiers::none());
            ui.simulate_mouse_up(pt, MouseButton::Left, Modifiers::none());
            assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_none());
        }
        assert_eq!(sink.written_utf8(), "");
    });
}

#[::core::prelude::v1::test]
fn stationary_hover_tracks_output_history_and_link_removal_without_activation() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            view.update(cx, |v, _| {
                v.callbacks.on_open_url = Some(Arc::new(|_| panic!("hover activated link")));
            });
            let m = *view.read(cx).metrics.lock();
            let output = format!(
                "https://original.org\r\nhttps://new.io{}",
                "\r\nplain".repeat(m.rows - 2)
            );
            session.read(cx).engine.feed_bytes(output.as_bytes());
            w.render_frame(cx);
            m
        });
        ui.simulate_mouse_move(m.cell_bounds(3, 0).center(), None, Modifiers::none());
        for (output, delta, expected) in [
            ("", 0, Some(20)),
            ("\r\nplain", 0, Some(14)),
            ("", 1, Some(20)),
            ("", -1, Some(14)),
            ("\x1b[1;1H\x1b[2Khttps://a.b", 0, Some(11)),
            ("\x1b[1;1H\x1b[2Kplain", 0, None),
            (
                "\x1b[1;1H\x1b[2K\x1b]8;;https://hidden.test/\x07open new label\x1b]8;;\x07",
                0,
                None,
            ),
        ] {
            ui.update(|w, cx| {
                let engine = &session.read(cx).engine;
                if !output.is_empty() {
                    engine.feed_bytes(output.as_bytes());
                }
                if delta != 0 {
                    engine.scroll_display(delta);
                }
                view.update(cx, |_, cx| cx.notify());
                w.render_frame(cx);
            });
            assert_eq!(
                ui.read(|cx| view.read(cx).hovered_link),
                expected.map(|end| HoverSpan::single(0, 0..end)),
                "{output:?}, scroll {delta}"
            );
        }
        // A new link after a non-link is not hovered until the next pointer move.
        let position = m.cell_bounds(3, 0).center();
        ui.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection().unwrap()),
            "open"
        );
        assert!(ui.debug_bounds("osc8-link-confirm-dialog").is_none());
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn link_activation_tracks_buffer_occurrence_when_live_output_scrolls_between_press_and_release() {
    for osc8 in [false, true] {
        for (pinned, release_row) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
            with_window(|ui, view, session, sink| {
                let opened = Arc::new(Mutex::new(Vec::new()));
                let cb = opened.clone();
                let m = ui.update(|w, cx| {
                    view.update(cx, |v, _| {
                        v.callbacks.on_open_url = Some(Arc::new(move |url| cb.lock().push(url)))
                    });
                    let m = *view.read(cx).metrics.lock();
                    let link = if osc8 {
                        "\x1b]8;;https://osc.test/\x07open here\x1b]8;;\x07"
                    } else {
                        "https://example.test/"
                    };
                    let output = format!(
                        "header\r\n{link}\r\n{link}{}",
                        "\r\nplain".repeat(m.rows - 3)
                    );
                    let engine = &session.read(cx).engine;
                    engine.feed_bytes(output.as_bytes());
                    if pinned {
                        engine.feed_bytes(b"\r\nextra\r\nextra");
                        engine.scroll_display(2);
                    }
                    w.render_frame(cx);
                    m
                });
                let from = m.cell_bounds(2, 1).center();
                let to = m.cell_bounds(3, release_row).center();
                ui.simulate_mouse_move(from, None, Modifiers::none());
                ui.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
                ui.update(|w, cx| {
                    session.read(cx).engine.feed_bytes(b"\r\nnew");
                    view.update(cx, |_, cx| cx.notify());
                    w.render_frame(cx);
                });
                ui.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
                ui.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
                ui.update(|w, cx| w.render_frame(cx));
                // The original instance moves up unless reading history.
                let same_link = release_row == usize::from(pinned);
                assert_eq!(
                    opened.lock().len(),
                    usize::from(!osc8 && same_link),
                    "osc8={osc8} pinned={pinned} row={release_row}"
                );
                assert_eq!(
                    ui.debug_bounds("osc8-link-confirm-dialog").is_some(),
                    osc8 && same_link,
                    "osc8={osc8} pinned={pinned} row={release_row}"
                );
                assert!(sink.written_utf8().is_empty());
            });
        }
    }
}
