use super::paste_tests::{wait_for_auto_copy, with_window};
use super::*;
use gpui_kit::{Modifiers, VisualTestContext, test::TestWindowExt};
use std::time::Duration;

fn frame(ui: &mut VisualTestContext) {
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

fn tick(ui: &mut VisualTestContext) {
    ui.cx
        .background_executor
        .advance_clock(Duration::from_millis(51));
    frame(ui);
}

#[::core::prelude::v1::test]
fn release_above_grid_finalizes_copy_and_stops_dragging() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            session
                .read(cx)
                .engine
                .feed_bytes(b"first line\r\nsecond line\r\nthird");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = m.cell_bounds(6, 1).center();
        let above = gpui_kit::point(at.x, m.origin.y - px(10.));
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        frame(ui);
        ui.simulate_mouse_move(above, Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(above, MouseButton::Left, Default::default());
        frame(ui);
        assert!(!ui.read(|cx| view.read(cx).selecting));
        let selected = ui.read(|cx| session.read(cx).copy_selection().unwrap());
        wait_for_auto_copy(ui);
        assert!(selected.starts_with("first line\nsecond"), "{selected:?}");
        assert_eq!(
            ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
            Some(selected.clone())
        );
        ui.simulate_mouse_move(m.cell_bounds(2, 2).center(), None, Default::default());
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection()),
            Some(selected)
        );
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn drag_past_viewport_scrolls_until_release_and_preserves_column_width() {
    for column in [false, true] {
        with_window(|ui, view, session, sink| {
            let m = ui.update(|w, cx| {
                cx.set_global(crate::input::KeyboardPreferences {
                    alt_as_meta: false,
                    ..Default::default()
                });
                let engine = &session.read(cx).engine;
                engine.feed_bytes("abcdefghij\r\n".repeat(210).as_bytes());
                w.render_frame(cx);
                *view.read(cx).metrics.lock()
            });
            let mods = Modifiers {
                alt: column,
                ..Default::default()
            };
            let at = m.cell_bounds(2, 3).center();
            let above = gpui_kit::point(m.cell_bounds(6, 0).center().x, m.origin.y - px(50.));
            ui.simulate_mouse_down(at, MouseButton::Left, mods);
            frame(ui);
            ui.simulate_mouse_move(above, Some(MouseButton::Left), mods);
            frame(ui);
            let offset = |ui: &mut VisualTestContext| {
                ui.read(|cx| session.read(cx).engine.scroll_position().0)
            };
            tick(ui);
            assert_eq!(offset(ui), 15);
            tick(ui);
            assert_eq!(offset(ui), 30);
            let selected = ui.read(|cx| session.read(cx).copy_selection().unwrap());
            assert!(selected.lines().count() >= 33);
            if column {
                assert!(
                    selected.lines().all(|line| line.chars().count() == 4),
                    "{selected:?}"
                );
            } else {
                assert!(selected.starts_with("abcdefghij\n"));
            }
            ui.simulate_mouse_move(at, Some(MouseButton::Left), mods);
            tick(ui);
            assert_eq!(offset(ui), 30);
            let below = gpui_kit::point(
                above.x,
                m.origin.y + m.line_height * m.rows as f32 + px(50.),
            );
            ui.simulate_mouse_move(below, Some(MouseButton::Left), mods);
            tick(ui);
            assert_eq!(offset(ui), 15);
            ui.simulate_mouse_up(below, MouseButton::Left, mods);
            tick(ui);
            assert_eq!(offset(ui), 15);
            assert!(!ui.read(|cx| view.read(cx).selecting));
            assert!(sink.written_utf8().is_empty());
        });
    }
}

#[::core::prelude::v1::test]
fn option_double_and_triple_click_use_word_and_line_selection() {
    with_window(|ui, view, session, sink| {
        let at = ui.update(|w, cx| {
            cx.set_global(crate::input::KeyboardPreferences {
                alt_as_meta: false,
                ..Default::default()
            });
            session.read(cx).engine.feed_bytes(b"abcdef ghi\r\n");
            w.render_frame(cx);
            view.read(cx).metrics.lock().cell_bounds(2, 0).center()
        });
        let modifiers = Modifiers {
            alt: true,
            ..Default::default()
        };
        for (click_count, expected) in [(2, "abcdef"), (3, "abcdef ghi")] {
            ui.simulate_event(MouseDownEvent {
                position: at,
                button: MouseButton::Left,
                modifiers,
                click_count,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position: at,
                button: MouseButton::Left,
                modifiers,
                click_count,
                ..Default::default()
            });
            frame(ui);
            assert_eq!(
                ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
                Some(expected)
            );
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn double_click_on_tabular_output_copies_just_the_clicked_field() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            session.read(cx).engine.feed_bytes(b"abcdefg\tdata");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        for (col, expected) in [(2, "abcdefg"), (8, "data")] {
            let position = m.cell_bounds(col, 0).center();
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
            frame(ui);
            wait_for_auto_copy(ui);
            assert_eq!(
                ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
                Some(expected)
            );
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
                    .as_deref(),
                Some(expected)
            );
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn shift_click_after_word_or_line_selection_copies_the_anchored_range() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            session
                .read(cx)
                .engine
                .feed_bytes(b"first line\r\nabc target xyz\r\nnext line");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        for (col, row, click_count, expected) in [
            (5, 1, 2, "target"),
            (6, 1, 1, "target"),
            (1, 1, 1, "bc target"),
            (3, 2, 1, "target xyz\nnex"),
            (5, 1, 3, "abc target xyz"),
            (5, 0, 1, " line\nabc target xyz"),
            (3, 2, 1, "abc target xyz\nnex"),
        ] {
            let mut position = m.cell_bounds(col, row).center();
            position.x -= m.cell_width * 0.35;
            let modifiers = Modifiers {
                shift: click_count == 1,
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
            frame(ui);
            wait_for_auto_copy(ui);
            let clip = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
            assert_eq!(clip.replace("\r\n", "\n"), expected);
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn option_drag_tracks_live_meta_preference_in_normal_and_mouse_tracking_modes() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(
                b"ABCDEFGHIJKLMNOPQRST\r\nabcdefghijklmnopqrst\r\n01234567890123456789",
            );
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = |col, row| {
            let mut pos = m.cell_bounds(col, row).center();
            pos.x -= m.cell_width * 0.35;
            pos
        };
        let mods = Modifiers {
            alt: true,
            ..Default::default()
        };
        for (meta, tracking) in [
            (false, false),
            (false, true),
            (true, false),
            (true, true),
            (false, false),
        ] {
            ui.update(|_, cx| {
                crate::input::KeyboardPreferences {
                    alt_as_meta: meta,
                    ..Default::default()
                }
                .publish(cx);
                session.read(cx).engine.feed_bytes(if tracking {
                    b"\x1b[?1002h\x1b[?1006h"
                } else {
                    b"\x1b[?1002l\x1b[?1006l"
                });
            });
            frame(ui);
            ui.simulate_mouse_down(at(1, 0), MouseButton::Left, mods);
            ui.simulate_mouse_move(at(6, 2), Some(MouseButton::Left), mods);
            ui.simulate_mouse_up(at(6, 2), MouseButton::Left, mods);
            frame(ui);
            let selected = ui.read(|cx| session.read(cx).engine.copy_selection(false).unwrap());
            assert_eq!(
                selected,
                if meta {
                    "BCDEFGHIJKLMNOPQRST\nabcdefghijklmnopqrst\n012345"
                } else {
                    "BCDEF\nbcdef\n12345"
                },
                "meta={meta}, tracking={tracking}"
            );
            assert!(sink.written_utf8().is_empty());
        }
    });
}

#[::core::prelude::v1::test]
fn pointer_cursor_motion_via_window_respects_pending_wrap_and_meta() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            w.render_frame(cx);
            let m = *view.read(cx).metrics.lock();
            let engine = &session.read(cx).engine;
            engine.feed_bytes(&vec![b'a'; engine.dimensions().0]);
            m
        });
        let at = m.cell_bounds(m.cols - 3, 0).center();
        let mods = Modifiers {
            alt: true,
            ..Default::default()
        };
        for meta in [true, false] {
            ui.update(|_, cx| {
                crate::input::KeyboardPreferences {
                    alt_as_meta: meta,
                    ..Default::default()
                }
                .publish(cx)
            });
            frame(ui);
            ui.simulate_mouse_down(at, MouseButton::Left, mods);
            ui.simulate_mouse_up(at, MouseButton::Left, mods);
            frame(ui);
            assert_eq!(
                sink.written_utf8(),
                if meta {
                    String::new()
                } else {
                    "\x1b[D".repeat(3)
                }
            );
        }
    });
}

#[::core::prelude::v1::test]
fn hovered_link_selection_delays_copy_rechecks_active_text_and_cancels_superseded_writes() {
    with_window(|ui, view, session, sink| {
        let m=ui.update(|w,cx|{
            crate::input::MousePreferences{copy_on_select:true,..Default::default()}.publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("initial".into()));
            session.read(cx).engine.feed_bytes(b"See https://abc.test/foo, here\r\nabc \x1b]8;;https://hidden.invalid\x07open this label\x1b]8;;\x07 end");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let click = |ui: &mut VisualTestContext, row, button| {
            let position = m.cell_bounds(8, row).center();
            ui.simulate_mouse_move(position, None, Default::default());
            let click_count = if button == MouseButton::Left { 2 } else { 1 };
            ui.simulate_event(MouseDownEvent {
                position,
                button,
                click_count,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position,
                button,
                click_count,
                ..Default::default()
            });
            frame(ui);
        };
        let after = |ui: &mut VisualTestContext, ms| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(ms));
            frame(ui);
            ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
        };
        click(ui, 0, MouseButton::Left);
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection().unwrap()),
            "https://abc.test/foo"
        );
        assert_eq!(after(ui, 79), "initial");
        click(ui, 1, MouseButton::Left);
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection().unwrap()),
            "open this label"
        );
        assert_eq!(after(ui, 79), "initial");
        assert_eq!(after(ui, 1), "open this label");
        click(ui, 0, MouseButton::Left);
        ui.read(|cx| session.read(cx).engine.clear_selection());
        assert_eq!(after(ui, 81), "open this label");
        click(ui, 0, MouseButton::Left);
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.set_search_query("https://abc.test/foo".into(), cx)
            })
        });
        assert_eq!(after(ui, 81), "open this label");
        click(ui, 0, MouseButton::Left);
        ui.update(|_, cx| view.update(cx, |v, cx| v.schedule_hidden_release(None, cx)));
        assert_eq!(after(ui, 81), "open this label");
        click(ui, 0, MouseButton::Left);
        ui.update(|_, cx| {
            crate::input::MousePreferences {
                copy_on_select: false,
                ..Default::default()
            }
            .publish(cx)
        });
        assert_eq!(after(ui, 81), "open this label");
        ui.update(|_, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx)
        });
        ui.read(|cx| session.read(cx).engine.clear_selection());
        if cfg!(target_os = "macos") {
            click(ui, 0, MouseButton::Right);
            assert_eq!(after(ui, 79), "open this label");
            assert_eq!(after(ui, 1), "https://abc.test/foo");
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn shift_without_anchor_does_not_start_drag_and_fourth_click_keeps_the_line() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
            session.read(cx).engine.feed_bytes(b"first line\r\nabc target xyz");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = |col| {
            let mut p = m.cell_bounds(col, 1).center();
            p.x -= m.cell_width * 0.35;
            p
        };
        for (from, to, click_count, shift, expected, clipboard) in [
            (2, 2, 1, true, None, "untouched"),
            (5, 5, 2, true, None, "untouched"),
            (2, 9, 1, true, None, "untouched"),
            (1, 1, 1, false, None, "untouched"),
            (8, 8, 1, true, Some("bc targ"), "bc targ"),
            (5, 5, 3, false, Some("abc target xyz"), "abc target xyz"),
            (5, 5, 4, false, Some("abc target xyz"), "external"),
            (5, 5, 5, false, Some("abc target xyz"), "external"),
            (5, 5, 1, false, None, "external"),
        ] {
            if click_count == 4 {
                ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("external".into())));
            }
            let modifiers = Modifiers { shift, ..Default::default() };
            ui.simulate_event(MouseDownEvent {
                position: at(from),
                modifiers,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            frame(ui);
            if from != to {
                ui.simulate_mouse_move(at(to), Some(MouseButton::Left), modifiers);
            }
            ui.simulate_event(MouseUpEvent {
                position: at(to),
                modifiers,
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            });
            frame(ui);
            wait_for_auto_copy(ui);
            assert_eq!(ui.read(|cx| session.read(cx).copy_selection()).as_deref(), expected, "{from}→{to}, {click_count}, shift={shift}");
            let copied = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
            assert_eq!(copied, clipboard);
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn search_shift_click_then_drag_copies_exact_extension_without_word_snapping() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            session
                .read(cx)
                .engine
                .feed_bytes(b"first line\r\nabc target xyz");
            w.input("target", cx);
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = |col| {
            let mut pos = m.cell_bounds(col, 1).center();
            pos.x -= m.cell_width * 0.35;
            pos
        };
        let mods = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
            Some("target")
        );
        for (from, to, expected) in [
            (6, 6, "target"),
            (1, 1, "bc target"),
            (12, 12, "target x"),
            (3, 3, " target"),
            (3, 12, "target x"),
        ] {
            ui.simulate_mouse_down(at(from), MouseButton::Left, mods);
            frame(ui);
            if from != to {
                ui.simulate_mouse_move(at(to), Some(MouseButton::Left), mods);
            }
            ui.simulate_mouse_up(at(to), MouseButton::Left, mods);
            frame(ui);
            wait_for_auto_copy(ui);
            assert_eq!(
                ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
                Some(expected)
            );
            let clip = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
            assert_eq!(clip, if from == 6 { "untouched" } else { expected });
        }
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn select_all_live_output_is_available_for_explicit_copy_without_background_writes() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                copy_on_select: true,
                ..Default::default()
            }
            .publish(cx);
            let engine = &session.read(cx).engine;
            let rows = engine.dimensions().1;
            engine.feed_bytes(b"old\r\n");
            engine.feed_bytes(&b"line\r\n".repeat(rows - 1));
            engine.feed_bytes(b"initial");
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::SelectAll, w, cx);
            });
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let clipboard = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
                .replace("\r\n", "\n")
        };
        wait_for_auto_copy(ui);
        let selected = clipboard(ui);
        assert!(selected.starts_with("old\n"));
        assert!(selected.ends_with("\ninitial"));
        let mods = Modifiers { shift: true, ..Default::default() };
        let at = |col, row| m.cell_bounds(col, row).center();
        ui.simulate_mouse_down(at(1, 0), MouseButton::Left, mods);
        frame(ui);
        ui.simulate_mouse_move(at(3, 1), Some(MouseButton::Left), mods);
        ui.simulate_mouse_up(at(3, 1), MouseButton::Left, mods);
        frame(ui);
        ui.read(|cx| session.read(cx).engine.feed_bytes(b"\r\nlatest"));
        frame(ui);
        wait_for_auto_copy(ui);
        assert_eq!(clipboard(ui), selected);
        ui.update(|w, cx| {
            view.update(cx, |v, cx| {
                v.handle_chrome_action(TerminalChromeAction::CopySelection, w, cx);
            });
        });
        assert_eq!(clipboard(ui), format!("{selected}\nlatest"));
        assert!(sink.written_utf8().is_empty());
    });
}

#[::core::prelude::v1::test]
fn copy_on_select_tracks_the_same_text_through_live_output_and_full_history() {
    for history in [0, 10, 100] {
        with_window(|ui, view, session, sink| {
            let m = ui.update(|w, cx| {
                crate::input::MousePreferences {
                    copy_on_select: true,
                    ..Default::default()
                }
                .publish(cx);
                cx.write_to_clipboard(ClipboardItem::new_string("original".into()));
                let m = *view.read(cx).metrics.lock();
                let engine = &session.read(cx).engine;
                engine.set_scrollback(50);
                let data = format!(
                    "{}header\r\nselected value{}",
                    "old\r\n".repeat(history),
                    "\r\nplain".repeat(m.rows - 2)
                );
                engine.feed_bytes(data.as_bytes());
                w.render_frame(cx);
                m
            });
            let from = m.cell_bounds(0, 1).origin + gpui_kit::point(px(1.), px(3.));
            let to = m.cell_bounds(8, 1).origin + gpui_kit::point(px(1.), px(3.));
            ui.simulate_mouse_down(from, MouseButton::Left, Default::default());
            ui.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
            ui.simulate_mouse_up(to, MouseButton::Left, Default::default());
            frame(ui);
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(20));
            ui.update(|_, cx| {
                assert_eq!(
                    cx.read_from_clipboard().unwrap().text().as_deref(),
                    Some("original")
                );
                let s = session.read(cx);
                assert_eq!(s.copy_selection().as_deref(), Some("selected"));
                s.engine.feed_bytes(b"\r\nnew");
                assert_eq!(s.copy_selection().as_deref(), Some("selected"));
            });
            wait_for_auto_copy(ui);
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                    .as_deref(),
                Some("selected"),
                "history={history}"
            );
            assert!(sink.written_utf8().is_empty());
        });
    }
}

#[::core::prelude::v1::test]
fn copy_on_select_ignores_unchanged_shift_endpoints_even_during_output() {
    for history in [0, 10, 100] {
        with_window(|ui, view, session, sink| {
            let m = ui.update(|w, cx| {
                crate::input::MousePreferences {
                    copy_on_select: true,
                    ..Default::default()
                }
                .publish(cx);
                let m = *view.read(cx).metrics.lock();
                let engine = &session.read(cx).engine;
                engine.set_scrollback(50);
                let data = format!(
                    "{}header\r\nselected value{}",
                    "old\r\n".repeat(history),
                    "\r\nplain".repeat(m.rows - 2)
                );
                engine.feed_bytes(data.as_bytes());
                w.render_frame(cx);
                m
            });
            let point = |col, row| m.cell_bounds(col, row).origin + gpui_kit::point(px(1.), px(3.));
            let start = point(3, 1);
            ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
            ui.simulate_mouse_up(start, MouseButton::Left, Default::default());
            frame(ui);
            let shift = Modifiers {
                shift: true,
                ..Default::default()
            };
            for (col, row, scroll, selection, expected) in [
                (8, 1, false, "ected", "ected"),
                (8, 1, false, "ected", "external"),
                (1, 1, false, "el", "el"),
                // Eviction in a full buffer changes xterm's selection coordinates.
                (
                    1,
                    1,
                    true,
                    "el",
                    if history > 50 { "el" } else { "external" },
                ),
                (8, 0, false, "ected", "ected"),
            ] {
                ui.update(|_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string("external".into()))
                });
                let at = point(col, row);
                ui.simulate_mouse_down(at, MouseButton::Left, shift);
                if scroll {
                    ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\r\nnew"));
                    frame(ui);
                }
                ui.simulate_mouse_up(at, MouseButton::Left, shift);
                frame(ui);
                wait_for_auto_copy(ui);
                assert_eq!(
                    ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
                    Some(selection)
                );
                assert_eq!(
                    ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                        .as_deref(),
                    Some(expected),
                    "history={history} col={col} row={row} scroll={scroll}"
                );
            }
            // A second Shift-click during the delay cannot cancel the first copy.
            let end = point(1, 0);
            for pause in [20, 60] {
                ui.simulate_mouse_down(end, MouseButton::Left, shift);
                ui.simulate_mouse_up(end, MouseButton::Left, shift);
                frame(ui);
                ui.run_until_parked();
                ui.cx
                    .background_executor
                    .advance_clock(Duration::from_millis(pause));
            }
            ui.run_until_parked();
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().unwrap().text())
                    .as_deref(),
                Some("el")
            );
            assert!(sink.written_utf8().is_empty());
        });
    }
}
