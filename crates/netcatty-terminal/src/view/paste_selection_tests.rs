use super::*;
use crate::input::KeyboardPreferences;

const PASTE_SELECTION: &str = if cfg!(target_os = "macos") {
    "cmd-shift-x"
} else {
    "ctrl-shift-x"
};

#[::core::prelude::v1::test]
fn pasting_search_selection_twice_only_repeats_with_keyboard_preservation() {
    with_window(|ui, view, session, sink| {
        for preserve in [false, true] {
            ui.update(|w, cx| {
                cx.set_global(KeyboardPreferences {
                    preserve_selection: preserve,
                    ..Default::default()
                });
                session.update(cx, |s, cx| {
                    if !preserve {
                        s.engine.feed_bytes(b"Abc ABC");
                    }
                    s.close_search(cx);
                    s.set_search_open(true, cx);
                });
                // Open the search bar before typing. Its first layout changes
                // the row count, clearing any earlier xterm selection.
                w.render_frame(cx);
                w.render_frame(cx);
                session.update(cx, |s, cx| {
                    s.set_search_query("abc".into(), cx);
                    assert_eq!(s.copy_selection().as_deref(), Some("Abc"));
                });
                view.read(cx).focus_handle.clone().focus(w, cx);
                w.render_frame(cx);
                w.render_frame(cx);
            });
            for _ in 0..2 {
                ui.simulate_keystrokes(PASTE_SELECTION);
                ui.update(|_, cx| {
                    let s = session.read(cx);
                    assert_eq!(s.copy_selection().as_deref(), preserve.then_some("Abc"));
                    assert_eq!(s.search.query, "abc");
                    assert_eq!(s.search.matches.len(), 2);
                });
            }
            ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    s.search_next(cx);
                    assert_eq!(
                        s.copy_selection().as_deref(),
                        Some(if preserve { "ABC" } else { "Abc" })
                    );
                })
            });
            assert_eq!(
                sink.written_utf8(),
                if preserve { "AbcAbcAbc" } else { "Abc" }
            );
        }
    });
}

#[::core::prelude::v1::test]
fn preview_only_consumes_grid_selection_on_nonempty_batch_send() {
    with_window(|ui, _, session, sink| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.feed_bytes(b"keep");
                s.select_all(cx);
            })
        });
        let selected =
            |ui: &mut VisualTestContext| ui.read(|cx| session.read(cx).engine.has_selection());
        preview(ui, &session, "aa\nbb");
        click_selector(ui, "terminal-paste-close");
        assert!(selected(ui));
        assert_eq!(sink.written_utf8(), "");
        preview(ui, &session, "cc\ndd");
        assert!(selected(ui));
        click_selector(ui, "connection-action-Send");
        assert_eq!(sink.written_utf8(), "cc\rdd");
        assert!(!selected(ui));
    });
}

#[::core::prelude::v1::test]
fn default_and_custom_paste_selection_capture_preview_before_it_closes() {
    for custom in [None, Some("ctrl-shift-u"), Some("ctrl-c")] {
        with_window(|ui, view, session, sink| {
            ui.update(|w, cx| {
                if let Some(key) = custom {
                    bind_canvas_key(key, "paste-selection", cx);
                }
                view.read(cx).focus_handle.clone().focus(w, cx);
                session.update(cx, |s, _| {
                    s.config.confirm_before_multiline_paste = false;
                    s.engine.feed_bytes(&b"history-row\r\n".repeat(80));
                    s.engine.feed_bytes(b"\x1b[?1049h\x1b[Hlive");
                    if custom != Some("ctrl-c") {
                        s.engine
                            .start_selection(SelectionType::Simple, 0, 0, Side::Left);
                        s.engine.update_selection(3, 0, Side::Right);
                    }
                });
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("shift-pageup");
            ui.update(|w, cx| {
                w.render_frame(cx);
                view.read(cx).history_preview.as_ref().unwrap().select_all();
                assert!(
                    view.read(cx)
                        .display_selection(cx)
                        .unwrap()
                        .contains("history-row")
                );
            });
            ui.simulate_keystrokes(custom.unwrap_or(PASTE_SELECTION));
            assert_eq!(*sink.interrupts.lock(), 0);
            assert!(ui.read(|cx| view.read(cx).history_preview.is_none()));
            let sent = sink.written_utf8();
            assert!(sent.contains("history-row"));
            assert!(!sent.contains("live"));
        });
    }
}

fn bind_canvas_key(key: &'static str, action: &'static str, cx: &mut gpui_kit::App) {
    cx.set_global(crate::input::font_zoom::Bindings {
        mac_wheel: false,
        disabled: false,
        keys: vec![],
        application_keys: vec![(gpui_kit::Keystroke::parse(key).unwrap(), action)],
        menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Pc,
        menu_chords: vec![],
    });
}

#[::core::prelude::v1::test]
fn copy_shortcut_never_interrupts_on_blank_or_normalized_away_selection() {
    for (key, mode) in [
        ("ctrl-c", ""),
        ("ctrl-c", "\x1b[?9001h"),
        ("ctrl-c", "\x1b[>3u"),
        ("cmd-c", "\x1b[>3u"),
    ] {
        with_window(|ui, view, session, sink| {
            ui.update(|w, cx| {
                bind_canvas_key(key, "copy", cx);
                cx.set_global(KeyboardPreferences {
                    kitty_protocol: true,
                    ..Default::default()
                });
                view.read(cx).focus_handle.clone().focus(w, cx);
                session.update(cx, |s, _| {
                    s.config.normalize_text_on_copy = true;
                    s.engine.feed_bytes(format!("{mode}ABC   ").as_bytes());
                });
                w.render_frame(cx);
            });
            for start in [3, 9] {
                ui.update(|w, cx| {
                    let s = session.read(cx);
                    s.engine
                        .start_selection(SelectionType::Simple, start, 0, Side::Left);
                    s.engine.update_selection(start + 2, 0, Side::Right);
                    assert!(s.engine.has_selection());
                    assert!(s.copy_selection().is_none());
                    w.render_frame(cx);
                });
                ui.simulate_keystrokes(key);
                assert_eq!(sink.written_utf8(), "", "{key} {mode:?}, col {start}");
                assert_eq!(*sink.interrupts.lock(), 0);
                assert!(ui.read(|cx| session.read(cx).engine.has_selection()));
            }
            ui.update(|_, cx| session.read(cx).engine.clear_selection());
            ui.simulate_keystrokes(key);
            assert!(!sink.written_utf8().is_empty(), "{key} {mode:?}");
        });
    }
}

#[::core::prelude::v1::test]
fn urgent_ctrl_c_precedes_rebound_canvas_actions_only_without_selection() {
    for mode in ["", "\x1b[?9001h", "\x1b[>3u"] {
        with_window(|ui, view, session, sink| {
            ui.update(|w, cx| {
                bind_canvas_key("ctrl-c", "search-terminal", cx);
                cx.set_global(KeyboardPreferences {
                    kitty_protocol: true,
                    ..Default::default()
                });
                view.read(cx).focus_handle.clone().focus(w, cx);
                session
                    .read(cx)
                    .engine
                    .feed_bytes(format!("{mode}ABC").as_bytes());
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("ctrl-c");
            let enhanced = mode == "\x1b[>3u";
            assert_eq!(*sink.interrupts.lock(), usize::from(!enhanced), "{mode:?}");
            assert_eq!(ui.read(|cx| session.read(cx).search.open), enhanced);
            if enhanced {
                return;
            }
            ui.update(|w, cx| {
                let s = session.read(cx);
                s.engine
                    .start_selection(SelectionType::Simple, 0, 0, Side::Left);
                s.engine.update_selection(2, 0, Side::Right);
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("ctrl-c");
            assert!(ui.read(|cx| session.read(cx).search.open));
            assert_eq!(*sink.interrupts.lock(), 1);
        });
    }
}

#[::core::prelude::v1::test]
fn local_copy_after_progress_erase_does_not_interrupt_remote_process() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            bind_canvas_key("ctrl-c", "copy", cx);
            view.read(cx).focus_handle.clone().focus(w, cx);
            let e = &session.read(cx).engine;
            e.feed_bytes(b"progress: 10%");
            e.start_selection(SelectionType::Simple, 0, 0, Side::Left);
            e.update_selection(4, 0, Side::Right);
            cx.write_to_clipboard(ClipboardItem::new_string("initial".into()));
            w.render_frame(cx);
        });
        for (update, expected) in [("\x1b[2K", "initial"), ("\rdone!", "done!")] {
            ui.update(|w, cx| {
                session.read(cx).engine.feed_bytes(update.as_bytes());
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("ctrl-c");
            assert_eq!(*sink.interrupts.lock(), 0);
            assert!(sink.written_utf8().is_empty());
            assert_eq!(
                ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                expected
            );
        }
    });
}

#[::core::prelude::v1::test]
fn configured_shifted_search_chord_handles_folded_and_base_events_without_sending_input() {
    for (event, physical_shift, search) in [
        ("ctrl-?", true, true),
        ("ctrl-shift-/", true, true),
        ("ctrl-shift-?", false, true),
        ("ctrl-?", false, false),
        ("ctrl-/", false, false),
    ] {
        with_window(|ui, view, session, sink| {
            ui.update(|w, cx| {
                bind_canvas_key("ctrl-shift-?", "search-terminal", cx);
                view.read(cx).focus_handle.clone().focus(w, cx);
                w.set_modifiers(gpui_kit::Modifiers {
                    shift: physical_shift,
                    control: true,
                    ..Default::default()
                });
                w.render_frame(cx);
            });
            ui.simulate_keystrokes(event);
            ui.run_until_parked();
            assert_eq!(ui.read(|cx| session.read(cx).search.open), search, "{event}");
            if search {
                assert_eq!(sink.written_utf8(), "");
            }
        });
    }
}
