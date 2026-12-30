use super::*;
use crate::backend::BroadcastBus;

fn wheel(ui: &mut VisualTestContext, position: Point<Pixels>, delta: ScrollDelta) {
    ui.simulate_event(ScrollEvent {
        position,
        delta,
        ..Default::default()
    });
}

fn lines(n: f32) -> ScrollDelta {
    ScrollDelta::Lines(gpui_kit::point(0., n))
}

#[::core::prelude::v1::test]
fn alt_screen_wheel_sends_one_arrow_per_event_and_accumulates_small_pixel_deltas() {
    with_window(|ui, view, session, sink| {
        let metrics = ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\x1b[?1049h");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = metrics.cell_bounds(2, 0).center();
        wheel(ui, at, lines(4.));
        wheel(ui, at, lines(-1.));
        assert_eq!(sink.written_utf8(), "\x1b[A\x1b[B");
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1h"));
        wheel(ui, at, lines(1.));
        wheel(ui, at, lines(-2.));
        let small = ScrollDelta::Pixels(gpui_kit::point(px(0.), metrics.line_height));
        for _ in 0..3 {
            wheel(ui, at, small);
        }
        assert_eq!(sink.written_utf8(), "\x1b[A\x1b[B\x1bOA\x1bOB");
        wheel(ui, at, small);
        assert_eq!(sink.written_utf8(), "\x1b[A\x1b[B\x1bOA\x1bOB\x1bOA");
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1049l"));
        wheel(ui, at, lines(-1.));
        assert_eq!(sink.written_utf8(), "\x1b[A\x1b[B\x1bOA\x1bOB\x1bOA");
    });
}

#[::core::prelude::v1::test]
fn binary_mouse_stays_local_while_sgr_and_keyboard_still_broadcast() {
    with_window(|ui, view, session, sink| {
        let peer = RecordingByteSink::new();
        let metrics = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "context-menu",
                fullscreen_menu: false,
                ..Default::default()
            }
            .publish(cx);
            session.update(cx, |s, _| {
                let bus = BroadcastBus::new();
                bus.register(s.session_id.clone(), sink.clone());
                bus.register("receiver", peer.clone());
                bus.set_scope(BroadcastScope::Global);
                s.broadcast = Some(bus);
                s.engine.feed_bytes(b"\x1b[?1049h\x1b[?1002hselection");
                s.engine
                    .start_selection(SelectionType::Simple, 0, 0, Side::Left);
                s.engine.update_selection(3, 0, Side::Right);
            });
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = metrics.cell_bounds(2, 0).center();
        let end = metrics.cell_bounds(4, 0).center();
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        wheel(ui, at, lines(4.));
        let raw = "\x1b[M #!\x1b[M@%!\x1b[M#%!\x1b[M\"#!\x1b[M##!\x1b[M`#!";
        assert_eq!(sink.written_utf8(), raw);
        assert_eq!(peer.written_utf8(), "");
        assert_eq!(
            ui.read(|cx| session.read(cx).copy_selection()).as_deref(),
            Some("sele")
        );
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1006h"));
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_up(at, MouseButton::Left, Default::default());
        wheel(ui, at, lines(-2.));
        assert!(ui.read(|cx| session.read(cx).copy_selection()).is_none());
        ui.simulate_keystrokes("a");
        let text = "\x1b[<0;3;1M\x1b[<0;3;1m\x1b[<65;3;1Ma";
        assert_eq!(sink.written_utf8(), format!("{raw}{text}"));
        assert_eq!(peer.written_utf8(), text);
    });
}

#[::core::prelude::v1::test]
fn first_wheel_over_history_only_dismisses_then_live_wheel_reaches_the_application() {
    for (mode, expected, broadcast) in [
        ("", "\x1b[A", true),
        ("\x1b[?1000h\x1b[?1006h", "\x1b[<64;3;1M", true),
        ("\x1b[?1000h", "\x1b[M`#!", false),
    ] {
        with_window(|ui, view, session, sink| {
            let peer = RecordingByteSink::new();
            let zooms = std::rc::Rc::new(std::cell::Cell::new(0));
            let at = ui.update(|w, cx| {
                let seen = zooms.clone();
                cx.set_global(crate::input::font_zoom::Bindings {
                    mac_wheel: true,
                    disabled: false,
                    keys: vec![],
                    application_keys: vec![],
                    menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Mac,
                    menu_chords: vec![],
                });
                view.update(cx, |v, cx| {
                    v.callbacks.on_font_zoom =
                        Some(std::rc::Rc::new(move |_, _, _| seen.set(seen.get() + 1)));
                    v.focus_handle.focus(w, cx);
                });
                session.update(cx, |s, _| {
                    let bus = BroadcastBus::new();
                    bus.register(s.session_id.clone(), sink.clone());
                    bus.register("receiver", peer.clone());
                    bus.set_scope(BroadcastScope::Global);
                    s.broadcast = Some(bus);
                    s.engine.feed_bytes(&b"abcdef\r\n".repeat(150));
                    s.engine
                        .feed_bytes(format!("\x1b[?1049h{mode}live").as_bytes());
                });
                w.render_frame(cx);
                view.read(cx).metrics.lock().cell_bounds(2, 0).center()
            });
            let fire =
                |ui: &mut VisualTestContext, modifiers: gpui_kit::Modifiers, preview: bool| {
                    ui.simulate_event(ScrollEvent {
                        position: at,
                        delta: lines(1.),
                        modifiers,
                        ..Default::default()
                    });
                    ui.run_until_parked();
                    ui.update(|w, cx| {
                        w.render_frame(cx);
                        assert_eq!(view.read(cx).history_preview.is_some(), preview);
                    });
                };
            fire(ui, gpui_kit::Modifiers::shift(), true);
            fire(ui, gpui_kit::Modifiers::command(), false);
            assert_eq!(zooms.get(), 1);
            fire(ui, gpui_kit::Modifiers::shift(), true);
            ui.update(|w, cx| w.blur(cx));
            fire(ui, Default::default(), false);
            ui.update(|w, cx| assert!(view.read(cx).focus_handle.is_focused(w)));
            assert_eq!(sink.written_utf8(), "", "closing preview: {mode:?}");
            assert_eq!(peer.written_utf8(), "");
            fire(ui, Default::default(), false);
            assert_eq!(sink.written_utf8(), expected);
            assert_eq!(peer.written_utf8(), if broadcast { expected } else { "" });
        });
    }
}

#[::core::prelude::v1::test]
fn application_drag_tracks_clamped_cells_outside_and_releases_through_preview() {
    for (button, b) in [(MouseButton::Left, 0), (MouseButton::Right, 2)] {
        for protocol in [1002, 1003, 1000] {
            with_window(|ui, view, session, sink| {
                let metrics = ui.update(|w, cx| {
                    crate::input::MousePreferences {
                        right: "context-menu",
                        fullscreen_menu: false,
                        ..Default::default()
                    }
                    .publish(cx);
                    let engine = &session.read(cx).engine;
                    engine.feed_bytes(&b"abcdef\r\n".repeat(150));
                    engine.feed_bytes(
                        format!("\x1b[?1049h\x1b[?{protocol}h\x1b[?1006hlive").as_bytes(),
                    );
                    w.render_frame(cx);
                    *view.read(cx).metrics.lock()
                });
                let at = metrics.cell_bounds(2, 0).center();
                let outside = gpui_kit::point(px(-20.), px(-20.));
                let lower = gpui_kit::point(
                    metrics.bounds.right() + px(100.),
                    metrics.bounds.bottom() + px(100.),
                );
                let mods = gpui_kit::Modifiers::default();
                ui.simulate_mouse_down(at, button, mods);
                ui.update(|w, cx| w.render_frame(cx));
                for p in [outside, outside + gpui_kit::point(px(1.), px(1.)), lower] {
                    ui.simulate_mouse_move(p, Some(button), mods);
                }
                ui.simulate_event(ScrollEvent {
                    position: at,
                    delta: lines(1.),
                    modifiers: gpui_kit::Modifiers::shift(),
                    ..Default::default()
                });
                ui.update(|w, cx| {
                    w.render_frame(cx);
                    assert!(view.read(cx).history_preview.is_some());
                });
                ui.simulate_mouse_move(at, Some(button), mods);
                ui.simulate_mouse_up(at, button, mods);
                let drag = b + 32;
                let moves = if protocol == 1000 {
                    String::new()
                } else {
                    format!(
                        "\x1b[<{drag};1;1M\x1b[<{drag};{};{}M\x1b[<{drag};3;1M",
                        metrics.cols, metrics.rows
                    )
                };
                assert_eq!(
                    sink.written_utf8(),
                    format!("\x1b[<{b};3;1M{moves}\x1b[<{b};3;1m"),
                    "{button:?} {protocol}"
                );
                ui.read(|cx| {
                    let v = view.read(cx);
                    assert!(!v.left_reported && v.right_press.is_none());
                    assert!(v.history_preview.is_some());
                });
            });
        }
    }
}

#[::core::prelude::v1::test]
fn tracked_right_drag_out_and_back_cancels_local_paste_and_keeps_release() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "paste",
                ..Default::default()
            }
            .publish(cx);
            cx.write_to_clipboard(ClipboardItem::new_string("do-not-paste".into()));
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1002h\x1b[?1006h");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = m.cell_bounds(2, 2).center();
        ui.simulate_mouse_down(at, MouseButton::Right, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_mouse_move(
            gpui_kit::point(px(-20.), px(-20.)),
            Some(MouseButton::Right),
            Default::default(),
        );
        ui.simulate_mouse_up(at, MouseButton::Right, Default::default());
        ui.run_until_parked();
        assert_eq!(sink.written_utf8(), "\x1b[<2;3;3M\x1b[<34;1;1M\x1b[<2;3;3m");
    });
}

#[::core::prelude::v1::test]
fn pixel_mouse_reports_zero_based_subcell_drag_release_and_scroll() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(b"\x1b[?1002;1016h");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let pos = |x: f32, y: f32| m.origin + gpui_kit::point(px(x), px(y));
        let left = MouseButton::Left;
        let mods = Default::default();
        ui.simulate_mouse_down(pos(0., 0.), left, mods);
        ui.update(|w, cx| w.render_frame(cx));
        for point in [pos(2., 3.), pos(2.5, 3.), pos(4., 3.), pos(9999., 9999.)] {
            ui.simulate_mouse_move(point, Some(left), mods);
        }
        ui.simulate_mouse_up(pos(4., 5.), left, mods);
        wheel(ui, pos(4., 5.), lines(-1.));
        let right = (m.cell_width.as_f32() * m.cols as f32 - 1.).floor() as usize;
        let bottom = (m.line_height.as_f32() * m.rows as f32 - 1.).floor() as usize;
        let expected = format!(
            "\x1b[<0;0;0M\x1b[<32;2;3M\x1b[<32;4;3M\x1b[<32;{right};{bottom}M\x1b[<0;4;5m\x1b[<65;4;5M"
        );
        assert_eq!(sink.written_utf8(), expected);
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1006h"));
        ui.simulate_mouse_down(pos(2., 3.), left, mods);
        ui.simulate_mouse_up(pos(4., 5.), left, mods);
        assert_eq!(
            sink.written_utf8(),
            format!("{expected}\x1b[<0;1;1M\x1b[<0;1;1m")
        );
    });
}

#[::core::prelude::v1::test]
fn x10_sends_only_unmodified_down_and_preserves_passive_wheel() {
    with_window(|ui, view, session, sink| {
        let m = ui.update(|w, cx| {
            crate::input::MousePreferences {
                right: "context-menu",
                fullscreen_menu: false,
                ..Default::default()
            }
            .publish(cx);
            let engine = &session.read(cx).engine;
            engine.feed_bytes(&b"abcdef\r\n".repeat(160));
            engine.feed_bytes(b"\x1b[?1002;9;1006h");
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let at = m.cell_bounds(2, 0).center();
        let end = m.cell_bounds(4, 0).center();
        let click = |ui: &mut VisualTestContext, button| {
            let ctrl = gpui_kit::Modifiers::control();
            ui.simulate_mouse_down(at, button, ctrl);
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_mouse_move(end, Some(button), ctrl);
            ui.simulate_mouse_up(end, button, ctrl);
        };
        click(ui, MouseButton::Left);
        click(ui, MouseButton::Right);
        wheel(ui, at, lines(2.));
        let expected = "\x1b[<0;3;1M\x1b[<2;3;1M";
        assert_eq!(sink.written_utf8(), expected);
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1049h"));
        wheel(ui, at, lines(2.));
        ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1006l"));
        click(ui, MouseButton::Left);
        wheel(ui, at, lines(2.));
        let expected = format!("{expected}\x1b[A\x1b[M #!\x1b[A");
        assert_eq!(sink.written_utf8(), expected);
        ui.update(|_, cx| {
            session
                .read(cx)
                .engine
                .feed_bytes(b"\x1b[?1003;1006h\x1b[?1000l")
        });
        ui.simulate_mouse_down(at, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        assert_eq!(sink.written_utf8(), expected);
        assert!(ui.read(|cx| session.read(cx).engine.has_selection()));
    });
}

#[::core::prelude::v1::test]
fn passive_history_wheel_uses_alt_speed_and_ignores_horizontal_trackpad_noise() {
    with_window(|ui, view, session, sink| {
        let metrics = ui.update(|w, cx| {
            session.read(cx).engine.feed_bytes(&b"line\r\n".repeat(400));
            w.render_frame(cx);
            *view.read(cx).metrics.lock()
        });
        let position = metrics.cell_bounds(2, 1).center();
        let pixels = |x: f32, y: f32| {
            ScrollDelta::Pixels(gpui_kit::point(
                metrics.line_height * x,
                metrics.line_height * y,
            ))
        };
        for smooth in [false, true] {
            ui.update(|_, cx| {
                session.update(cx, |s, _| {
                    s.config.smooth_scrolling = smooth;
                    s.engine.scroll_to_bottom();
                });
            });
            for (delta, alt, expected) in [
                (lines(2.), false, 2),
                (lines(2.), true, 12),
                (lines(-1.), true, 7),
                (pixels(4., 2.), false, 7),
                (pixels(-4., 2.), true, 7),
                (pixels(2., 2.), false, 9),
                (pixels(0., 1.), true, 14),
                (ScrollDelta::Lines(gpui_kit::point(3., -1.)), true, 14),
                (pixels(1., 0.4), false, 14),
                (pixels(0., 0.2), false, 14),
                (pixels(0., 0.8), false, 15),
            ] {
                ui.simulate_event(ScrollEvent {
                    position,
                    delta,
                    modifiers: gpui_kit::Modifiers {
                        alt,
                        ..Default::default()
                    },
                    ..Default::default()
                });
                ui.cx
                    .background_executor
                    .advance_clock(std::time::Duration::from_millis(160));
                ui.update(|w, cx| {
                    w.simulate_next_frame(cx);
                    w.render_frame(cx);
                    let offset = session.read(cx).engine.scroll_position().0;
                    assert_eq!(offset, expected, "smooth={smooth} alt={alt} {delta:?}");
                });
            }
        }
        assert!(sink.written_utf8().is_empty());
    });
}
