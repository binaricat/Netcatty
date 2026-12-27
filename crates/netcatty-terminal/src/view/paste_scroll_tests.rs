use super::*;

fn read_history(
    ui: &mut VisualTestContext,
    session: &Entity<TerminalSessionEntity>,
    input: bool,
    key: bool,
    paste: bool,
) {
    ui.update(|w, cx| {
        session.update(cx, |s, cx| {
            s.config.scroll_on_input = input;
            s.config.scroll_on_key_press = key;
            s.config.scroll_on_paste = paste;
            s.engine.scroll_to_bottom();
            s.engine.feed_bytes(&b"previous output\r\n".repeat(160));
            s.engine.scroll_display(50);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert_eq!(offset(ui, session), 50);
}

fn offset(ui: &mut VisualTestContext, session: &Entity<TerminalSessionEntity>) -> usize {
    ui.read(|cx| session.read(cx).engine.snapshot(false).display_offset)
}

#[::core::prelude::v1::test]
fn file_paths_and_image_control_v_follow_input_and_key_scroll_independently() {
    with_window(|ui, _, session, sink| {
        for (input, key, paste) in [
            (false, true, true),
            (true, false, true),
            (true, false, false),
            (false, true, false),
        ] {
            read_history(ui, &session, input, key, paste);
            ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    s.paste_clipboard_local_bytes(Bytes::from_static(b"/fake/path"), cx)
                })
            });
            assert_eq!(
                offset(ui, &session),
                if input { 0 } else { 50 },
                "path: input={input} paste={paste}"
            );
            read_history(ui, &session, input, key, paste);
            ui.update(|_, cx| {
                session.update(cx, |s, cx| {
                    s.paste_clipboard_local_bytes(Bytes::from_static(&[0x16]), cx)
                })
            });
            assert_eq!(
                offset(ui, &session),
                if key { 0 } else { 50 },
                "image: key={key} paste={paste}"
            );
        }
        assert_eq!(sink.written_utf8(), "/fake/path\x16".repeat(4));
    });
}

#[::core::prelude::v1::test]
fn preview_batch_and_line_sends_use_different_scroll_preferences() {
    with_window(|ui, _, session, sink| {
        for (input, paste) in [(true, true), (true, false), (false, true), (false, false)] {
            for paced in [true, false] {
                read_history(ui, &session, input, false, paste);
                preview(ui, &session, "first\nsecond");
                assert_eq!(offset(ui, &session), 50);
                click_selector(
                    ui,
                    if paced {
                        "connection-action-Send line by line"
                    } else {
                        "connection-action-Send"
                    },
                );
                ui.run_until_parked();
                let scroll = input || (!paced && paste);
                assert_eq!(
                    offset(ui, &session),
                    if scroll { 0 } else { 50 },
                    "input={input}, paste={paste}, paced={paced}"
                );
                if paced {
                    ui.update(|_, cx| session.read(cx).engine.scroll_display(5));
                    ui.cx
                        .background_executor
                        .advance_clock(std::time::Duration::from_millis(251));
                    ui.run_until_parked();
                    assert_eq!(
                        offset(ui, &session),
                        if scroll { 5 } else { 55 },
                        "another receipt must not jump again"
                    );
                }
            }
        }
        assert_eq!(
            sink.written_utf8(),
            "first\rsecond\rfirst\rsecond".repeat(4)
        );
    });
}

#[::core::prelude::v1::test]
fn paced_empty_lines_are_controls_even_when_edited_from_printable_text() {
    with_window(|ui, view, session, sink| {
        read_history(ui, &session, false, true, false);
        preview(ui, &session, "one\ntwo");
        ui.update(|w, cx| {
            let ta = view.read(cx).prompt_textarea.clone().unwrap();
            ta.update(cx, |i, cx| i.set_value("\n\n", w, cx));
            w.render_frame(cx);
        });
        click_selector(ui, "connection-action-Send line by line");
        ui.run_until_parked();
        assert_eq!(offset(ui, &session), 0);
        assert_eq!(sink.written_utf8(), "\r");
    });
}

#[::core::prelude::v1::test]
fn paste_shortcut_preview_waits_then_follows_xterm_user_input_and_paste_scroll() {
    with_window(|ui, view, session, sink| {
        for input in [false, true] {
            for paste in [false, true] {
                for key in [false, true] {
                    for bracketed in [false, true] {
                        read_history(ui, &session, input, key, paste);
                        ui.update(|w, cx| {
                            let engine = &session.read(cx).engine;
                            engine.feed_bytes(if bracketed {
                                b"\x1b[?2004h"
                            } else {
                                b"\x1b[?2004l"
                            });
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                "first\nsecond".into(),
                            ));
                            view.read(cx).focus_handle.clone().focus(w, cx);
                            w.render_frame(cx);
                        });
                        sink.writes.lock().clear();
                        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                            "cmd-v"
                        } else {
                            "ctrl-shift-v"
                        });
                        ui.run_until_parked();
                        ui.update(|w, cx| w.render_frame(cx));
                        assert!(ui.debug_bounds("terminal-paste-preview").is_some());
                        assert_eq!(offset(ui, &session), 50);
                        assert!(sink.written_utf8().is_empty());
                        click_selector(ui, "connection-action-Send");
                        ui.run_until_parked();
                        assert_eq!(
                            sink.written_utf8(),
                            if bracketed {
                                "\x1b[200~first\rsecond\x1b[201~"
                            } else {
                                "first\rsecond"
                            }
                        );
                        assert_eq!(
                            offset(ui, &session),
                            if input || paste { 0 } else { 50 },
                            "input={input}, paste={paste}, key={key}, bracketed={bracketed}"
                        );
                    }
                }
            }
        }
    });
}
