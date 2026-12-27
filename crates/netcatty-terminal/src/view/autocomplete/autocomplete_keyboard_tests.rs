use super::*;
use crate::RecordingByteSink;
use crate::TerminalConfig;
use gpui_kit::{test::TestWindowExt, VisualTestContext};

fn with_popup(
    run: impl FnOnce(&mut VisualTestContext, Entity<TerminalView>, Arc<RecordingByteSink>),
) {
    let mut app = gpui_kit::TestAppContext::single();
    let sink = RecordingByteSink::new();
    let session = app.update(|cx| {
        gpui_kit::init(cx);
        let s = cx.new(|cx| {
            TerminalSessionEntity::new(
                "a",
                "a",
                "local",
                "local",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });
        s.update(cx, |s, cx| s.set_status(SessionStatus::Connected, cx));
        s
    });
    let (view, ui) =
        app.add_window_view(|_, cx| TerminalView::new(session.clone(), Default::default(), cx));
    {
        ui.update(|w, cx| {
            cx.set_global(Preferences {
                enabled: true,
                popup: true,
                ghost: false,
                ..Default::default()
            });
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
            session.update(cx, |s, cx| {
                s.completion_os = "linux";
                s.engine.feed_bytes(b"user@host:~$ ");
                s.send_input_local_only(Bytes::from_static(b"gi"), cx);
                s.engine.feed_bytes(b"gi");
            });
            view.update(cx, |v, _| {
                let c = &mut v.completion;
                c.visible_line = "gi".into();
                c.baseline = "gi".into();
                c.tracker.typed_input_buffer = "gi".into();
                c.tracker.typed_buffer_reliable = true;
                c.query_policy = Some(("linux", false, true));
                c.suggestions = ["git status", "git diff"]
                    .into_iter()
                    .map(|text| Suggestion {
                        text: text.into(),
                        label: text.into(),
                        detail: String::new(),
                        kind: "history",
                        score: 1.,
                        snippet: None,
                        frequency: 1,
                        history_match: None,
                    })
                    .collect();
            });
            w.render_frame(cx);
        });
        sink.writes.lock().clear();
        run(ui, view, sink);
    }
}

#[::core::prelude::v1::test]
fn autocomplete_keyboard_escape_restores_preview_before_the_echo_arrives() {
    with_popup(|ui, view, sink| {
        ui.simulate_keystrokes("down escape");
        assert_eq!(sink.written_utf8(), "t status\x15gi");
        ui.read(|cx| {
            let c = &view.read(cx).completion;
            assert!(!c.tracker.preview_active);
            assert_eq!(c.tracker.typed_input_buffer, "gi");
            assert!(c.suggestions.is_empty());
        });
    });
}
#[::core::prelude::v1::test]
fn autocomplete_keyboard_fast_arrows_use_already_sent_preview_not_stale_grid() {
    with_popup(|ui, view, sink| {
        ui.simulate_keystrokes("down down down");
        assert_eq!(sink.written_utf8(), "t status\x15git diff\x15gi");
        ui.read(|cx| assert_eq!(view.read(cx).completion.selected, None));
    });
}

#[::core::prelude::v1::test]
fn autocomplete_keyboard_yank_invalidates_input_buffer() {
    with_popup(|ui, view, sink| {
        ui.simulate_keystrokes("escape .");
        assert_eq!(sink.written_utf8(), "\x1b.");
        ui.read(|cx| {
            let t = &view.read(cx).completion.tracker;
            assert!(t.typed_input_buffer.is_empty());
            assert!(!t.typed_buffer_reliable);
        });
    });
}

#[::core::prelude::v1::test]
fn autocomplete_keyboard_meta_uses_layout_character_across_standalone_modifier() {
    for (key, ch, shift, expected) in [
        (".", ">", true, None),
        ("-", "_", true, Some("\x1b_")),
        (".", "。", false, None),
    ] {
        with_popup(|ui, view, sink| {
            ui.simulate_keystrokes("escape");
            ui.update(|w, cx| {
                view.update(cx, |v, cx| {
                    let mut event = KeyDownEvent {
                        keystroke: gpui_kit::Keystroke::parse("a").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    if key == "-" {
                        event.keystroke.key = "shift".into();
                        assert!(!v.handle_completion_key(&event, w, cx));
                    }
                    event.keystroke.key = key.into();
                    event.keystroke.key_char = Some(ch.into());
                    event.keystroke.modifiers.shift = shift;
                    assert_eq!(v.handle_completion_key(&event, w, cx), expected.is_some());
                })
            });
            assert_eq!(sink.written_utf8(), expected.unwrap_or(""));
        });
    }
}

#[::core::prelude::v1::test]
fn autocomplete_keyboard_partial_pty_echo_restores_the_entire_windows_preview() {
    with_popup(|ui, view, sink| {
        ui.update(|_, cx| {
            view.update(cx, |v, cx| {
                v.session.update(cx, |s, _| s.completion_os = "windows");
                v.completion.query_policy = Some(("windows", false, true));
            })
        });
        ui.simulate_keystrokes("down");
        ui.update(|_, cx| view.read(cx).session.read(cx).engine.feed_bytes(b"t st"));
        ui.simulate_keystrokes("escape");
        assert_eq!(
            sink.written_utf8(),
            format!("t status{}gi", "\x08".repeat("git status".len()))
        );
    });
}

#[::core::prelude::v1::test]
fn autocomplete_keyboard_unrelated_echo_and_expired_preview_do_not_rewrite() {
    for changed in [true, false] {
        with_popup(|ui, view, sink| {
            ui.simulate_keystrokes("down");
            ui.update(|w, cx| {
                view.update(cx, |v, cx| {
                    if changed {
                        v.session.read(cx).engine.feed_bytes(b"ven");
                    } else {
                        v.completion.pending_echo.as_mut().unwrap().1 = Instant::now() - ECHO_WAIT;
                    }
                    let event = KeyDownEvent {
                        keystroke: gpui_kit::Keystroke::parse("escape").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    assert!(!v.handle_completion_key(&event, w, cx));
                })
            });
            assert_eq!(sink.written_utf8(), "t status");
        });
    }
}

#[::core::prelude::v1::test]
fn autocomplete_paste_shortcut_reconciles_the_wire_payload_before_echo() {
    for bracketed in [false, true] {
        for raw in ["t\u{200b} status", "echo A\nnext", "t"] {
            with_popup(|ui, view, sink| {
                ui.update(|_, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(raw.into()));
                    view.update(cx, |v, cx| {
                        v.completion.tracker.last_accepted_command = Some("stale".into());
                        v.session.update(cx, |s, _| {
                            s.config.confirm_before_multiline_paste = false;
                            s.config.disable_bracketed_paste = false;
                            if bracketed {
                                s.engine.feed_bytes(b"\x1b[?2004h");
                            }
                        });
                    });
                });
                ui.simulate_keystrokes("shift-insert");
                let clean = raw.replace('\u{200b}', "").replace('\n', "\r");
                let expected = if bracketed {
                    format!("\x1b[200~{clean}\x1b[201~")
                } else {
                    clean.clone()
                };
                assert_eq!(sink.written_utf8(), expected);
                ui.read(|cx| {
                    let c = &view.read(cx).completion;
                    let typed = if !bracketed && raw.contains('\n') {
                        "next".to_owned()
                    } else {
                        format!("gi{clean}")
                    };
                    assert_eq!(c.tracker.typed_input_buffer, typed);
                    assert!(c.tracker.last_accepted_command.is_none());
                    if bracketed || raw.contains('\n') {
                        assert!(c.suggestions.is_empty());
                    }
                });
            });
        }
    }
}

#[::core::prelude::v1::test]
fn autocomplete_paste_review_uses_only_the_approved_nonsensitive_edit() {
    for sensitive in [false, true] {
        with_popup(|ui, view, sink| {
            ui.update(|w, cx| {
                view.update(cx, |v, cx| {
                    v.session.update(cx, |s, _| {
                        s.config.confirm_before_multiline_paste = true;
                        s.config.multiline_paste_min_lines = 2;
                        s.engine.set_explicit_sensitive_input(sensitive);
                    });
                    v.paste_selected_text("ignored\noriginal", true, cx);
                    assert!(sink.writes.lock().is_empty());
                    assert_eq!(v.completion.tracker.typed_input_buffer, "gi");
                    v.handle_chrome_action(TerminalChromeAction::DismissPrompt, w, cx);
                    assert_eq!(v.completion.tracker.typed_input_buffer, "gi");
                    v.paste_selected_text("ignored\nsource", false, cx);
                    assert!(sink.writes.lock().is_empty());
                    v.session.read(cx).engine.set_explicit_sensitive_input(false);
                    v.handle_chrome_action(
                        TerminalChromeAction::ConfirmMultilinePaste("t diff".into()),
                        w,
                        cx,
                    );
                    assert_eq!(sink.written_utf8(), "t diff");
                    assert_eq!(
                        v.completion.tracker.typed_input_buffer,
                        if sensitive { "gi" } else { "git diff" }
                    );
                });
            });
        });
    }
}
