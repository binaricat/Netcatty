use super::*;
use crate::backend::RecordingByteSink;
use crate::TerminalConfig;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{open_window, TestAppContext, VisualTestContext, WindowOptions};

#[::core::prelude::v1::test]
fn search_navigation_refines_current_result_and_consumes_keys() {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "find",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| TerminalView::new(session, Default::default(), cx))
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let session = ui.update(|w, cx| {
        w.render_frame(cx);
        let session = view.read(cx).session.clone();
        session.read(cx).engine.feed_bytes(b"red ROAD roast Road");
        view.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
        w.input("r", cx);
        w.render_frame(cx);
        session
    });
    let check = |ui: &mut VisualTestContext, expected: &str| {
        ui.update(|w, cx| {
            w.render_frame(cx);
            let s = session.read(cx);
            assert_eq!(
                s.copy_selection().as_deref(),
                Some(expected),
                "query = {:?}",
                s.search.query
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
    };
    ui.update(|w, cx| {
        let metrics = *view.read(cx).metrics.lock();
        let first = metrics.cell_bounds(0, 0);
        assert_eq!(first.origin.x - metrics.bounds.origin.x, px(10.));
        assert_eq!(first.origin.y - metrics.bounds.origin.y, px(8.));
        let device_width = metrics.cell_width.as_f32() * w.scale_factor();
        assert_eq!(device_width, device_width.floor());
        let last = metrics.cell_bounds(metrics.cols - 1, metrics.rows - 1);
        assert!(last.right() <= metrics.bounds.right() - px(4.));
        assert!(last.bottom() <= metrics.bounds.bottom() - px(4.));
        assert_eq!(
            metrics.pixel_to_cell(last.center()),
            (metrics.cols - 1, metrics.rows - 1)
        );
    });
    check(&mut ui, "r");
    ui.simulate_keystrokes("enter");
    check(&mut ui, "R");
    ui.simulate_input("oad");
    check(&mut ui, "ROAD");
    for (button, hit) in [
        ("terminal-search-next", "Road"),
        ("terminal-search-previous", "ROAD"),
    ] {
        super::wave2_ui_tests::click_selector(&mut ui, button);
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(session.read(cx).copy_selection().as_deref(), Some(hit));
            let field = view.read(cx).search_input.as_ref().unwrap().read(cx);
            assert!(!field.focus_handle(cx).is_focused(w));
            assert!(!view.read(cx).focus_handle.is_focused(w));
        });
    }
    // Return to the text input for its navigation shortcuts.
    ui.update(|w, cx| {
        view.read(cx)
            .search_input
            .as_ref()
            .unwrap()
            .read(cx)
            .focus_handle(cx)
            .focus(w, cx);
        w.render_frame(cx);
    });
    check(&mut ui, "ROAD");
    for key in ["f3", "ctrl-g", "cmd-g", "enter"] {
        ui.simulate_keystrokes(key);
        check(&mut ui, "Road");
        ui.simulate_keystrokes(&format!("shift-{key}"));
        check(&mut ui, "ROAD");
    }
    ui.update(|_, cx| session.read(cx).engine.feed_bytes(b" road"));
    ui.simulate_keystrokes("shift-enter");
    check(&mut ui, "road");
    ui.simulate_input("not-there");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("terminal-search-no-results").is_some());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).focus_handle.is_focused(w));
        assert!(!session.read(cx).search.open);
        assert!(session.read(cx).copy_selection().is_none());
    });
    // Equivalent tab-expanded and explicitly padded text must navigate both ways.
    ui.update(|w, cx| {
        session.read(cx).engine.feed_bytes(b"\r\na\tZ\r\nA       z");
        view.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
    });
    ui.simulate_input("a       z");
    check(&mut ui, "a       Z");
    ui.simulate_keystrokes("enter");
    check(&mut ui, "A       z");
    ui.simulate_keystrokes("shift-f3");
    check(&mut ui, "a       Z");
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = session.read(cx);
        assert!(s.search.painted_matches().is_empty());
        assert!(s.copy_selection().is_none());
        assert!(view.read(cx).focus_handle.is_focused(w));
    });
    assert_eq!(sink.written_utf8(), "");

    // A visible search bar no longer owns keys once the user clicks the grid.
    ui.update(|w, cx| {
        view.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
        w.input("ROAD", cx);
        w.render_frame(cx);
    });
    check(&mut ui, "ROAD");
    super::wave2_ui_tests::click_selector(&mut ui, "terminal-file-drop-target");
    ui.simulate_keystrokes("ctrl-g f3 escape");
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).focus_handle.is_focused(w));
        assert!(session.read(cx).search.open);
        assert_eq!(session.read(cx).search.query, "ROAD");
    });
    assert_eq!(sink.written_utf8(), "\x07\x1bOR\x1b");

    // A repeat find selects the old query. The active result can intersect
    // another match without creating an extra yellow decoration or counter.
    ui.update(|w, cx| {
        session.read(cx).engine.feed_bytes(b"\r\nababa aba");
        view.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
    });
    ui.simulate_input("aba");
    for (key, col) in [
        ("enter", 6),
        ("shift-f3", 2),
        ("ctrl-g", 6),
        ("shift-enter", 2),
    ] {
        ui.simulate_keystrokes(key);
        ui.update(|w, cx| {
            w.render_frame(cx);
            let state = &session.read(cx).search;
            assert_eq!(state.query, "aba");
            assert_eq!(state.match_count(), 2);
            assert_eq!(state.active_match().unwrap().col_start, col);
        });
        assert!(ui.debug_bounds("terminal-search-no-results").is_none());
    }
    super::wave2_ui_tests::click_selector(&mut ui, "terminal-toolbar-Search");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let s = session.read(cx);
        assert!(!s.search.open);
        assert!(s.search.painted_matches().is_empty());
        assert!(s.copy_selection().is_none());
        assert!(view.read(cx).focus_handle.is_focused(w));
    });
    assert_eq!(sink.written_utf8(), "\x07\x1bOR\x1b");
}

#[::core::prelude::v1::test]
fn compact_toolbar_exposes_overflow_and_docks_above_search() {
    use super::wave2_ui_tests::click_selector;
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "compact",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig {
                    show_host_info_bar: false,
                    ..Default::default()
                },
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |w, cx| {
            let view = cx.new(|cx| TerminalView::new(session, Default::default(), cx));
            view.read(cx).focus_handle.clone().focus(w, cx);
            view
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    let toggle = "terminal-compact-toggle-compact";
    click_selector(&mut ui, toggle);
    assert!(ui.debug_bounds("terminal-toolbar-overflow").is_some());
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!ui.read(|cx| view.read(cx).compact_actions_open));
    click_selector(&mut ui, toggle);
    click_selector(&mut ui, "terminal-toolbar-Search");
    let search = ui.debug_bounds("terminal-search-bar").unwrap();
    assert!(ui.debug_bounds(toggle).is_none());
    assert!(ui.debug_bounds("terminal-topbar-title-compact").is_none());
    assert!(
        ui.debug_bounds("terminal-toolbar-overflow")
            .unwrap()
            .bottom()
            <= search.top()
    );
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(toggle).is_some());
    assert!(ui.debug_bounds("terminal-search-bar").is_none());
    click_selector(&mut ui, toggle);
    click_selector(&mut ui, "terminal-file-drop-target");
    assert!(!ui.read(|cx| view.read(cx).compact_actions_open));
    assert_eq!(sink.written_utf8(), "");
}

#[::core::prelude::v1::test]
fn search_selection_attachment_obeys_settings_and_only_activates_on_click() {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "capture",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                TerminalView::new(
                    session,
                    TerminalViewCallbacks {
                        on_ask_ai: Some(Arc::new(move |sid, text| {
                            sender.send((sid, text)).unwrap()
                        })),
                        ..Default::default()
                    },
                    cx,
                )
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let session = ui.update(|w, cx| {
        w.render_frame(cx);
        let session = view.read(cx).session.clone();
        session
            .read(cx)
            .engine
            .feed_bytes(b"first hit\r\nother\r\nlast HIT");
        view.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
        w.input("hit", cx);
        w.render_frame(cx);
        w.render_frame(cx);
        session
    });
    let overlay = "terminal-selection-ai";
    let first = ui.debug_bounds(overlay).unwrap();
    let grid_left = ui.read(|cx| view.read(cx).metrics.lock().bounds.left());
    assert_eq!(first.right() - grid_left, px(140.));
    assert!(first.top() >= ui.read(|cx| view.read(cx).metrics.lock().cell_bounds(6, 0).bottom()));
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| w.render_frame(cx));
    let last = ui.debug_bounds(overlay).unwrap();
    assert!(last.bottom() <= ui.read(|cx| view.read(cx).metrics.lock().cell_bounds(5, 2).top()));
    assert!(receiver.try_recv().is_err());
    for enabled in [false, true] {
        ui.update(|w, cx| {
            cx.set_global(SelectionAiAction(enabled));
            w.refresh();
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds(overlay).is_some(), enabled);
    }
    let position = ui.debug_bounds(overlay).unwrap().center();
    ui.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    assert!(receiver.try_recv().is_err());
    ui.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    assert_eq!(
        receiver.try_recv().unwrap(),
        ("capture".into(), "HIT".into())
    );
    ui.update(|w, cx| {
        assert!(view
            .read(cx)
            .search_input
            .as_ref()
            .unwrap()
            .read(cx)
            .focus_handle(cx)
            .is_focused(w));
        session
            .read(cx)
            .engine
            .sensitive_input
            .store(true, std::sync::atomic::Ordering::Release);
        w.refresh();
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds(overlay).is_none());
    ui.update(|w, cx| {
        session.update(cx, |s, cx| {
            s.engine
                .sensitive_input
                .store(false, std::sync::atomic::Ordering::Release);
            w.refresh();
            cx.notify();
        })
    });
    ui.simulate_input("missing");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(overlay).is_none());
    assert!(receiver.try_recv().is_err());
    assert_eq!(sink.written_utf8(), "");
}

#[::core::prelude::v1::test]
fn canvas_menu_omits_unavailable_attachment_and_duplicate_reconnect() {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "canvas",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Disconnected, cx));
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                TerminalView::new(
                    session,
                    TerminalViewCallbacks {
                        on_reconnect: Some(Arc::new(|_| {})),
                        ..Default::default()
                    },
                    cx,
                )
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| {
        w.render_frame(cx);
        view.update(cx, |v, cx| {
            v.open_canvas_menu(gpui_kit::point(px(10.), px(30.)), cx)
        });
        w.render_frame(cx);
        w.render_frame(cx);
    });
    assert!(ui
        .debug_bounds("terminal-context-Add to Conversation")
        .is_none());
    assert!(ui.debug_bounds("terminal-context-Reconnect").is_some());
    ui.update(|w, cx| {
        view.read(cx).session.clone().update(cx, |s, cx| {
            s.auto_reconnect_notice = Some("Reconnecting".into());
            cx.notify();
        });
        w.refresh();
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("terminal-context-Reconnect").is_none());
    assert!(ui.debug_bounds("terminal-context-Paste").is_some());
    assert_eq!(sink.written_utf8(), "");
}

#[::core::prelude::v1::test]
fn copy_on_select_only_copies_explicit_canvas_commands_not_search() {
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(crate::input::font_zoom::Bindings {
            mac_wheel: false,
            disabled: false,
            keys: Vec::new(),
            application_keys: vec![(
                gpui_kit::Keystroke::parse("ctrl-alt-f11").unwrap(),
                "select-all",
            )],
            menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Pc,
            menu_chords: Vec::new(),
        });
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "commands",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |w, cx| {
            let view = cx.new(|cx| TerminalView::new(session, Default::default(), cx));
            view.read(cx).focus_handle.clone().focus(w, cx);
            view
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let clip = |ui: &mut VisualTestContext| {
        super::paste_tests::wait_for_auto_copy(ui);
        ui.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        })
    };
    let session = ui.update(|w, cx| {
        w.render_frame(cx);
        let session = view.read(cx).session.clone();
        session.read(cx).engine.feed_bytes(b"first\r\nsecond");
        session
    });
    for enabled in [false, true] {
        ui.update(|w, cx| {
            cx.set_global(crate::input::MousePreferences {
                copy_on_select: enabled,
                ..Default::default()
            });
            cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
            session.read(cx).engine.clear_selection();
            view.update(cx, |v, cx| {
                v.open_canvas_menu(gpui_kit::point(px(20.), px(28.)), cx)
            });
            w.render_frame(cx);
            w.render_frame(cx);
        });
        super::wave2_ui_tests::click_selector(&mut ui, "terminal-context-Select All");
        let selected = ui.read(|cx| session.read(cx).copy_selection().unwrap());
        assert!(selected.contains("first") && selected.contains("second"));
        let expected = if enabled {
            selected.as_str()
        } else {
            "untouched"
        };
        assert_eq!(clip(&mut ui), expected);
        ui.update(|w, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
            view.update(cx, |v, cx| v.request_search_focus(cx));
            w.render_frame(cx);
            w.render_frame(cx);
            w.input("second", cx);
            w.render_frame(cx);
        });
        assert_eq!(clip(&mut ui), "untouched");
        ui.simulate_keystrokes("escape");
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("ctrl-alt-f11");
        let current = ui.read(|cx| session.read(cx).copy_selection().unwrap());
        assert!(current.contains("first") && current.contains("second"));
        assert_eq!(
            clip(&mut ui),
            if enabled {
                current.as_str()
            } else {
                "untouched"
            }
        );
    }
    assert_eq!(sink.written_utf8(), "");
}

#[::core::prelude::v1::test]
fn shift_click_extends_and_reverses_user_selection_with_live_copy_settings() {
    use gpui_kit::Modifiers;
    let app = TestAppContext::single();
    let sink = RecordingByteSink::new();
    let (handle, view) = app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "shift-selection",
                "Local",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        open_window(WindowOptions::default(), cx, |w, cx| {
            let view = cx.new(|cx| TerminalView::new(session, Default::default(), cx));
            view.read(cx).focus_handle.clone().focus(w, cx);
            view
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let session = ui.update(|w, cx| {
        w.render_frame(cx);
        w.render_frame(cx);
        let session = view.read(cx).session.clone();
        session.read(cx).engine.feed_bytes(b"abc-def   ");
        cx.write_to_clipboard(ClipboardItem::new_string("initial".into()));
        w.render_frame(cx);
        session
    });
    let click = |ui: &mut VisualTestContext, col, shift| {
        let pos = ui.read(|cx| view.read(cx).metrics.lock().cell_bounds(col, 0).center());
        let modifiers = Modifiers {
            shift,
            ..Default::default()
        };
        ui.simulate_event(MouseMoveEvent {
            position: pos,
            modifiers,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position: pos,
            button: MouseButton::Left,
            click_count: 1,
            modifiers,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position: pos,
            button: MouseButton::Left,
            click_count: 1,
            modifiers,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    let prefs = |ui: &mut VisualTestContext, enabled, normalize| {
        ui.update(|_, cx| {
            crate::input::MousePreferences {
                copy_on_select: enabled,
                normalize_text: normalize,
                ..Default::default()
            }
            .publish(cx)
        });
    };
    let clip = |ui: &mut VisualTestContext| {
        super::paste_tests::wait_for_auto_copy(ui);
        ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap())
    };
    prefs(&mut ui, false, true);
    click(&mut ui, 4, false);
    click(&mut ui, 6, true);
    assert_eq!(
        ui.read(|cx| session.read(cx).copy_selection().unwrap()),
        "def"
    );
    assert_eq!(clip(&mut ui), "initial");
    prefs(&mut ui, true, false);
    click(&mut ui, 9, true);
    assert_eq!(clip(&mut ui), "def   ");
    prefs(&mut ui, true, true);
    click(&mut ui, 9, true);
    // Switching normalization alone does not emit xterm's selection change.
    assert_eq!(clip(&mut ui), "def   ");
    // Move beyond the written line so normalization trims all trailing spaces.
    click(&mut ui, 10, true);
    assert_eq!(clip(&mut ui), "def");
    click(&mut ui, 0, true);
    assert_eq!(clip(&mut ui), "bc-");
    ui.update(|w, cx| {
        session.read(cx).engine.feed_bytes("\r\n012345\r\n界e\u{301}Z  \r\nabc界!".as_bytes());
        w.render_frame(cx);
    });
    // Same fractional pointer positions as terminal-runtime-check.cjs.
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    for (from, to, expected) in [
        ((1.25, 1), (3.75, 3), "1234\n e\u{301}Z \nbc界"),
        ((3.75, 3), (1.25, 1), "1234\n e\u{301}Z \nbc界"),
        ((1.25, 2), (3.75, 3), "e\u{301}Z \nc界"),
        ((0.75, 1), (3.25, 3), "12\n e\u{301}\nbc"),
    ] {
        let point = |(x, row): (f32, usize)| {
            ui.read(|cx| {
                let metrics = *view.read(cx).metrics.lock();
                let mut pos = metrics.cell_bounds(0, row).center();
                pos.x += metrics.cell_width * (x - 0.5);
                pos
            })
        };
        let (start, end) = (point(from), point(to));
        ui.simulate_mouse_down(start, MouseButton::Left, alt);
        ui.simulate_mouse_move(end, Some(MouseButton::Left), alt);
        ui.simulate_mouse_up(end, MouseButton::Left, alt);
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(clip(&mut ui).replace("\r\n", "\n"), expected);
    }
    let last = clip(&mut ui);
    ui.update(|_, cx| session.read(cx).engine.feed_bytes(b"\x1b[?1000h"));
    click(&mut ui, 8, true);
    assert!(!ui.read(|cx| session.read(cx).engine.has_selection()));
    assert_eq!(clip(&mut ui), last);
    assert_eq!(sink.written_utf8(), "");
}

#[::core::prelude::v1::test]
fn split_progress_refresh_copies_and_pastes_live_match_without_touching_other_pane() {
    use crate::{SplitDirection, SplitWorkspaceView};
    use std::time::Duration;

    let app = TestAppContext::single();
    let sinks = [RecordingByteSink::new(), RecordingByteSink::new()];
    let (handle, workspace) = app.update(|cx| {
        gpui_kit::init(cx);
        let [left, right] = [0, 1].map(|index| {
            let id = ["left", "right"][index];
            let session = cx.new(|cx| {
                TerminalSessionEntity::new(
                    id,
                    id,
                    "local",
                    "local",
                    sinks[index].clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            });
            session.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
            cx.new(|cx| TerminalView::new(session, Default::default(), cx))
        });
        open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|cx| {
                let mut ws = SplitWorkspaceView::new("workspace", "left", left);
                ws.split_focused("right", right, SplitDirection::Vertical, cx);
                ws
            })
        })
        .unwrap()
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    let [left, right] = ui.update(|w, cx| {
        w.render_frame(cx);
        let panes = &workspace.read(cx).panes;
        [panes["left"].clone(), panes["right"].clone()]
    });
    let old_rows = ui.update(|w, cx| {
        left.read(cx)
            .session
            .read(cx)
            .engine
            .feed_bytes(b"Abc 012");
        let peer = &right.read(cx).session.read(cx).engine;
        peer.feed_bytes(b"keep");
        peer.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        peer.update_selection(3, 0, Side::Right);
        assert_eq!(peer.copy_selection(false).as_deref(), Some("keep"));
        let old_rows = peer.dimensions().1;
        left.update(cx, |v, cx| v.request_search_focus(cx));
        w.render_frame(cx);
        w.render_frame(cx);
        w.input("abc", cx);
        w.render_frame(cx);
        old_rows
    });
    let redraw = |ui: &mut VisualTestContext, text: &[u8]| {
        ui.update(|_, cx| left.read(cx).session.read(cx).engine.feed_bytes(text));
        for ms in [20, 220, 20] {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(ms));
            ui.run_until_parked();
        }
        ui.update(|w, cx| w.render_frame(cx));
    };
    ui.update(|_, cx| {
        assert_eq!(
            left.read(cx).session.read(cx).copy_selection().as_deref(),
            Some("Abc")
        );
        assert!(right.read(cx).session.read(cx).search.open);
    });
    redraw(&mut ui, b"");
    ui.update(|_, cx| {
        // Opening the shared bar changes the grid height. xterm clears
        // previously selected cells on that resize in both panes.
        let peer = &right.read(cx).session.read(cx).engine;
        assert_ne!(old_rows, peer.dimensions().1);
        assert!(!peer.has_selection());
        peer.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        peer.update_selection(3, 0, Side::Right);
    });
    redraw(&mut ui, b"\r50%   ABC");
    let action = |ui: &mut VisualTestContext, action| {
        ui.update(|w, cx| left.update(cx, |v, cx| v.handle_chrome_action(action, w, cx)));
    };
    action(&mut ui, TerminalChromeAction::CopySelection);
    ui.update(|_, cx| assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "ABC"));
    action(&mut ui, TerminalChromeAction::PasteSelection);
    assert_eq!(sinks[0].written_utf8(), "ABC");
    // The overlay is shared but selections, shortcuts, and queries are per pane.
    let focus = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            workspace.update(cx, |ws, cx| {
                ws.set_focused(id.into(), cx);
                ws.focus_active_pane(w, cx);
            });
            w.render_frame(cx);
        });
    };
    focus(&mut ui, "right");
    ui.simulate_keystrokes("ctrl-insert");
    ui.update(|_, cx| {
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        assert!(right.read(cx).session.read(cx).search.query.is_empty());
        assert_eq!(left.read(cx).session.read(cx).search.query, "abc");
    });
    focus(&mut ui, "left");
    ui.simulate_keystrokes("ctrl-insert");
    ui.update(|_, cx| {
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "keep");
        assert!(!left.read(cx).session.read(cx).engine.has_selection());
    });
    redraw(&mut ui, b"\r100% done!");
    action(&mut ui, TerminalChromeAction::PasteSelection);
    assert_eq!(sinks[0].written_utf8(), "ABC");
    action(&mut ui, TerminalChromeAction::CloseSearch);
    ui.update(|_, cx| {
        let peer = right.read(cx).session.read(cx);
        assert!(!peer.search.open);
        assert_eq!(peer.copy_selection().as_deref(), Some("keep"));
    });
    assert_eq!(sinks[1].written_utf8(), "");
}

#[path = "search_enter_tests.rs"]
mod modified_enter;

#[::core::prelude::v1::test]
fn empty_selection_overlay_distinguishes_padding_spaces_and_erased_output() {
    super::paste_tests::with_window(|ui, view, session, sink| {
        ui.update(|_, cx| {
            cx.set_global(SelectionAiAction(true));
            view.update(cx, |v, _| {
                v.callbacks.on_ask_ai = Some(Arc::new(|_, _| panic!("unexpected attachment")));
            });
            session.read(cx).engine.feed_bytes(b"    code");
        });
        for (range, visible) in [
            (Some((12, 15, 0)), false),
            (Some((0, 3, 0)), true),
            (Some((0, 7, 0)), true),
            (None, false),
            (Some((0, 1, 1)), true),
        ] {
            ui.update(|w, cx| {
                let engine = &session.read(cx).engine;
                if let Some((start, end, row)) = range {
                    engine.start_selection(SelectionType::Simple, start, 0, Side::Left);
                    engine.update_selection(end, row, Side::Right);
                } else {
                    engine.feed_bytes(b"\r\x1b[2K");
                }
                assert!(engine.has_selection());
                w.refresh();
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("terminal-selection-ai").is_some(), visible, "{range:?}");
        }
        assert_eq!(sink.written_utf8(), "");
    });
}
