use super::paste_tests::with_window;
use super::wave2_ui_tests::click_selector;
use super::*;
use gpui_kit::{test::TestWindowExt, VisualTestContext};

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn drag(
    ui: &mut VisualTestContext,
    m: &TerminalLayoutMetrics,
    start: (f32, usize),
    end: (f32, usize),
) {
    let at = |(x, y): (f32, usize)| {
        gpui_kit::point(
            m.origin.x + m.cell_width * x,
            m.cell_bounds(0, y).center().y,
        )
    };
    ui.simulate_mouse_down(at(start), MouseButton::Left, Default::default());
    ui.simulate_mouse_move(at(end), Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(at(end), MouseButton::Left, Default::default());
    frame(ui);
}

#[::core::prelude::v1::test]
fn history_drag_uses_nearest_text_boundaries_in_both_directions() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            view.read(cx).focus_handle.clone().focus(w, cx);
            let engine = &session.read(cx).engine;
            engine.feed_bytes(&b"abcdefghij\r\n".repeat(200));
            engine.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006hlive");
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("shift-pageup");
        frame(ui);
        let m = ui.read(|cx| *view.read(cx).metrics.lock());
        for (start, end, expected) in [
            ((2.2, 0), (6.2, 0), "cdef"),
            ((6.2, 0), (2.2, 0), "cdef"),
            ((2.8, 0), (6.8, 0), "defg"),
            ((6.8, 0), (2.8, 0), "defg"),
            ((3.2, 0), (0.2, 1), "defghij\n"),
            ((0.2, 1), (3.2, 0), "defghij\n"),
            ((2.2, 0), (6.2, 1), "cdefghij\nabcdef"),
            ((6.2, 1), (2.2, 0), "cdefghij\nabcdef"),
        ] {
            drag(ui, &m, start, end);
            assert_eq!(
                ui.read(|cx| view.read(cx).display_selection(cx)).as_deref(),
                Some(expected),
                "{start:?} -> {end:?}"
            );
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                    .as_deref(),
                Some(expected)
            );
        }
        let point = m.cell_bounds(3, 0).center();
        ui.simulate_mouse_down(point, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(point, MouseButton::Right, Default::default());
        frame(ui);
        click_selector(ui, "terminal-context-Paste Selection");
        frame(ui);
        assert!(ui.read(|cx| view.read(cx).history_preview.is_none()));
        assert!(sink.written_utf8().is_empty());
        click_selector(ui, "connection-action-Send");
        assert_eq!(sink.written_utf8(), "cdefghij\rabcdef");
    });
}

#[::core::prelude::v1::test]
fn history_drag_preserves_graphemes_and_skips_soft_break_at_row_start() {
    with_window(|ui, view, session, sink| {
        frame(ui);
        let cols = ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            let engine = &session.read(cx).engine;
            let cols = engine.dimensions().0;
            let text = format!(
                "中e\u{301}abcd\r\n{}continue\r\n{}",
                "Z".repeat(cols),
                "filler\r\n".repeat(200)
            );
            engine.feed_bytes(text.as_bytes());
            engine.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006hlive");
            w.render_frame(cx);
            cols
        });
        let position = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .center();
        ui.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(gpui_kit::point(0., 1000.)),
            modifiers: gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Default::default()
        });
        frame(ui);
        let m = ui.read(|cx| *view.read(cx).metrics.lock());
        assert_eq!(m.cols, cols);
        let before_wrap = cols as f32 - 3.;
        for (start, end, expected) in [
            ((0.7, 0), (2.8, 0), "中e\u{301}"),
            ((2.8, 0), (0.7, 0), "中e\u{301}"),
            ((before_wrap, 1), (0.2, 2), "ZZZ"),
            ((0.2, 2), (before_wrap, 1), "ZZZ"),
            ((before_wrap, 1), (4.2, 2), "ZZZcont"),
        ] {
            drag(ui, &m, start, end);
            assert_eq!(
                ui.read(|cx| view.read(cx).display_selection(cx)).as_deref(),
                Some(expected),
                "{start:?} -> {end:?}"
            );
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn history_drag_released_outside_does_not_capture_the_next_drag_from_another_pane() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("original".into()));
            view.read(cx).focus_handle.clone().focus(w, cx);
            let engine = &session.read(cx).engine;
            engine.feed_bytes(&b"abcdefghij\r\n".repeat(200));
            engine.feed_bytes(b"\x1b[?1049h\x1b[?1000h\x1b[?1006hlive");
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("shift-pageup");
        frame(ui);
        let m = ui.read(|cx| *view.read(cx).metrics.lock());
        let at = |x, row| {
            gpui_kit::point(
                m.origin.x + m.cell_width * x,
                m.cell_bounds(0, row).center().y,
            )
        };
        let outside = ui
            .debug_bounds("terminal-file-drop-target")
            .unwrap()
            .bottom_right()
            + gpui_kit::point(px(12.), px(10.));
        ui.simulate_mouse_down(at(2.2_f32, 0), MouseButton::Left, Default::default());
        ui.simulate_mouse_move(at(6.2, 0), Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_move(outside, Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(outside, MouseButton::Left, Default::default());
        frame(ui);
        let selection =
            |ui: &mut VisualTestContext| ui.read(|cx| view.read(cx).display_selection(cx));
        assert_eq!(selection(ui).as_deref(), Some("cdef"));
        ui.simulate_mouse_down(outside, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(at(6.2, 1), Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(at(6.2, 1), MouseButton::Left, Default::default());
        frame(ui);
        assert_eq!(selection(ui).as_deref(), Some("cdef"));
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                .as_deref(),
            Some("original")
        );
        drag(ui, &m, (0.1, 0), (4.2, 0));
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                .as_deref(),
            Some("abcd")
        );
        assert!(sink.written_utf8().is_empty());
    });
}
