use super::paste_tests::with_window;
use super::*;
use crate::input::{encode_keystroke, KeyboardPreferences};
use crate::TerminalConfig;
use gpui_kit::{test::TestWindowExt, Keystroke};

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn legacy_keyboard_caps_lock_changes_text_without_changing_shortcuts() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        for on in [true, false] {
            ui.simulate_event(gpui_kit::ModifiersChangedEvent {
                modifiers: Default::default(),
                capslock: gpui_kit::Capslock { on },
            });
            for (key, text) in [("r", "r"), ("shift-r", "R"), ("a", "a"), ("1", "1")] {
                let mut keystroke = Keystroke::parse(key).unwrap();
                keystroke.key_char = Some(text.into());
                ui.simulate_event(KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
            }
            ui.simulate_keystrokes("ctrl-r");
        }
        assert_eq!(sink.written_utf8(), "RRA1\x12rRa1\x12");
    });
}

// Expected bytes captured from the pinned xterm renderer in a hidden Electron window.
#[::core::prelude::v1::test]
fn legacy_keyboard_meta_chords_reach_the_terminal_as_xterm_bytes() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            cx.set_global(KeyboardPreferences {
                alt_as_meta: true,
                ..Default::default()
            });
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("ctrl-/ alt-shift-/ alt-shift-1 ctrl-alt-space ctrl-alt-3 ctrl-alt-[ ctrl-alt-; ctrl-alt-a");
        assert_eq!(
            sink.written_utf8(),
            "\x1f\x1b?\x1b!\x1b\0\x1b3\x1b[\x1b;\x1b\x01"
        );
    });
}

#[::core::prelude::v1::test]
fn legacy_keyboard_mac_option_text_keeps_unicode_and_meta_works_on_both_layout_forms() {
    let mut config = TerminalConfig::default();
    config.alt_as_meta = false;
    let mode = KeyEncodingMode {
        is_macos: true,
        ..Default::default()
    };
    let mut key = Keystroke::parse("alt-shift-1").unwrap();
    key.key_char = Some("⁄".into());
    assert_eq!(
        encode_keystroke(&key, &config, mode),
        EncodedKeyAction::SendBytes(Bytes::from_static("⁄".as_bytes()))
    );
    config.alt_as_meta = true;
    for name in ["alt-shift-1", "alt-!", "alt-shift-!"] {
        let stroke = Keystroke::parse(name).unwrap();
        assert_eq!(
            encode_keystroke(&stroke, &config, mode),
            EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b!")),
            "{name}"
        );
    }
}

#[::core::prelude::v1::test]
fn legacy_keyboard_insert_page_and_command_modifiers_match_xterm() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(
            "ctrl-shift-insert alt-insert alt-pageup ctrl-alt-pagedown cmd-home cmd-shift-f5",
        );
        assert_eq!(
            sink.written_utf8(),
            "\x1b[2~\x1b[5~\x1b[6;7~\x1b[1;9H\x1b[15;10~"
        );
    });
}
#[::core::prelude::v1::test]
fn legacy_keyboard_mixed_shift_pages_scroll_without_writing_to_the_shell() {
    with_window(|ui, view, session, sink| {
        let rows = ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            let s = session.read(cx);
            let rows = s.engine.dimensions().1;
            s.engine.feed_bytes(&b"row\r\n".repeat(rows * 3));
            w.render_frame(cx);
            rows
        });
        ui.simulate_keystrokes("ctrl-shift-pageup");
        assert!(sink.written_utf8().is_empty());
        assert_eq!(
            ui.read(|cx| session.read(cx).engine.snapshot(false).display_offset),
            rows - 1
        );
        ui.simulate_keystrokes("alt-shift-pagedown");
        assert!(sink.written_utf8().is_empty());
        assert_eq!(
            ui.read(|cx| session.read(cx).engine.snapshot(false).display_offset),
            0
        );
    });
}
#[::core::prelude::v1::test]
fn legacy_keyboard_ctrl_shift_symbol_aliases_do_not_inject_escape_or_delete() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(
            "ctrl-shift-3 ctrl-shift-8 ctrl-shift-? ctrl-shift-space ctrl-2 ctrl--",
        );
        assert_eq!(sink.written_utf8(), "");
        ui.simulate_keystrokes(
            "ctrl-shift-2 ctrl-shift-6 ctrl-shift-- ctrl-shift-@ ctrl-shift-^ ctrl-shift-_",
        );
        assert_eq!(sink.written_utf8(), "\0\x1e\x1f\0\x1e\x1f");
    });
}

#[::core::prelude::v1::test]
fn legacy_keyboard_page_fallback_leaves_kitty_and_win32_protocols_in_charge() {
    let config = TerminalConfig::default();
    let mode = KeyEncodingMode {
        kitty_mode: TermMode::DISAMBIGUATE_ESC_CODES,
        ..Default::default()
    };
    for (key, sequence) in [
        ("ctrl-shift-pageup", "\x1b[5;6~"),
        ("alt-insert", "\x1b[2;3~"),
        ("ctrl-shift-insert", "\x1b[2;6~"),
        ("cmd-shift-f5", "\x1b[15;10~"),
    ] {
        let stroke = Keystroke::parse(key).unwrap();
        assert_eq!(
            encode_keystroke(&stroke, &config, mode),
            EncodedKeyAction::SendBytes(Bytes::from_static(sequence.as_bytes()))
        );
        assert!(matches!(
            crate::input::win32::encode(&stroke, &config, mode, true, Some(1)),
            EncodedKeyAction::Win32 { .. }
        ));
    }
}

#[::core::prelude::v1::test]
fn kitty_shifted_symbols_use_electron_base_alternate_and_text_fields() {
    use crate::input::kitty::{encode, KeyPhase::*};
    let mode = TermMode::KITTY_KEYBOARD_PROTOCOL;
    for (stroke, custom, native) in [
        ("shift-1", "49:33;2;33u", "49:33;2;33u"),
        ("shift-!", "49:33;2;33u", "49:33;2;33u"),
        ("ctrl-shift-@", "50:64;6u", "50:64;6u"),
        ("ctrl-shift-/", "47:63;6u", "63:63;6u"),
        ("ctrl-shift-?", "47:63;6u", "63:63;6u"),
        ("shift-+", "61:43;2;43u", "43:43;2;43u"),
    ] {
        let mut key = Keystroke::parse(stroke).unwrap();
        key.key_char = None;
        for (enhanced, expected) in [(true, custom), (false, native)] {
            assert_eq!(
                encode(&key, mode, Press, false, enhanced),
                Some(format!("\x1b[{expected}")),
                "{stroke} {enhanced}"
            );
        }
    }
    let key = Keystroke::parse("shift-!").unwrap();
    for (phase, enhanced, expected) in [
        (Repeat, true, "49:33;2:2;33u"),
        (Repeat, false, "49:33;2;33u"),
        (Release, true, "49:33;2:3u"),
        (Release, false, "49:33;2:3u"),
    ] {
        assert_eq!(
            encode(&key, mode, phase, false, enhanced),
            Some(format!("\x1b[{expected}"))
        );
    }
}

#[::core::prelude::v1::test]
fn kitty_shifted_symbols_restore_actual_shift_in_window_after_shortcuts() {
    for (custom, expected) in [(true, "\x1b[47:63;6u"), (false, "\x1b[63:63;6u")] {
        super::paste_tests::with_keyboard_window(custom, |ui, view, session, sink| {
            ui.update(|w, cx| {
                view.read(cx).focus_handle.clone().focus(w, cx);
                session.read(cx).engine.feed_bytes(b"\x1b[>13u");
                w.set_modifiers(gpui_kit::Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                });
                w.render_frame(cx);
            });
            ui.simulate_keystrokes("ctrl-?");
            assert_eq!(sink.written_utf8(), expected);
        });
    }
}

#[::core::prelude::v1::test]
fn kitty_shifted_symbols_alternate_only_requires_a_real_modified_chord() {
    use crate::input::kitty::{encode, KeyPhase::Press};
    let mode = TermMode::REPORT_ALTERNATE_KEYS;
    let stroke = Keystroke::parse("ctrl-shift-?").unwrap();
    assert_eq!(
        encode(&stroke, mode, Press, false, true).as_deref(),
        Some("\x1b[47:63;6u")
    );
    assert_eq!(encode(&stroke, mode, Press, false, false), None);
    assert_eq!(
        encode(
            &Keystroke::parse("shift-!").unwrap(),
            mode,
            Press,
            false,
            true
        ),
        None
    );
    // Layouts with an unshifted question mark must not gain Shift.
    let ordinary = Keystroke::parse("ctrl-?").unwrap();
    assert_eq!(
        encode(
            &ordinary,
            TermMode::KITTY_KEYBOARD_PROTOCOL,
            Press,
            false,
            true
        )
        .as_deref(),
        Some("\x1b[63;5u")
    );
}

#[::core::prelude::v1::test]
fn legacy_keyboard_ctrl_option_off_does_not_inject_control_bytes() {
    let mut config = TerminalConfig {
        alt_as_meta: false,
        ..Default::default()
    };
    let mac = KeyEncodingMode {
        is_macos: true,
        ..Default::default()
    };
    for (chord, meta_bytes) in [
        ("ctrl-alt-c", "\x1b\x03"),
        ("ctrl-alt-d", "\x1b\x04"),
        ("ctrl-alt-z", "\x1b\x1a"),
        ("ctrl-alt-3", "\x1b3"),
        ("ctrl-alt-space", "\x1b\0"),
        ("ctrl-alt-[", "\x1b["),
    ] {
        let key = Keystroke::parse(chord).unwrap();
        config.alt_as_meta = false;
        assert_eq!(
            encode_keystroke(&key, &config, mac),
            EncodedKeyAction::Ignore,
            "{chord}"
        );
        let expected = EncodedKeyAction::SendBytes(Bytes::from_static(meta_bytes.as_bytes()));
        let pc = KeyEncodingMode {
            is_macos: false,
            ..mac
        };
        assert_eq!(encode_keystroke(&key, &config, pc), expected, "{chord}");
        config.alt_as_meta = true;
        assert_eq!(encode_keystroke(&key, &config, mac), expected, "{chord}");
    }
}

#[::core::prelude::v1::test]
fn legacy_keyboard_ctrl_option_off_preserves_special_keys_and_negotiated_protocols() {
    let config = TerminalConfig {
        alt_as_meta: false,
        kitty_keyboard_protocol: true,
        ..Default::default()
    };
    let mode = KeyEncodingMode {
        is_macos: true,
        ..Default::default()
    };
    for (chord, expected) in [
        ("ctrl-alt-shift-2", "\0"),
        ("ctrl-alt-shift-6", "\x1e"),
        ("ctrl-alt-shift--", "\x1f"),
        ("ctrl-alt-backspace", "\x1b\x08"),
        ("ctrl-alt-up", "\x1b[1;7A"),
        ("ctrl-alt-f3", "\x1b[1;7R"),
        ("ctrl-alt-home", "\x1b[1;7H"),
        ("ctrl-alt-pageup", "\x1b[5;7~"),
        ("ctrl-alt-tab", "\t"),
    ] {
        let key = Keystroke::parse(chord).unwrap();
        assert_eq!(
            encode_keystroke(&key, &config, mode),
            EncodedKeyAction::SendBytes(Bytes::from_static(expected.as_bytes())),
            "{chord}"
        );
    }
    let key = Keystroke::parse("ctrl-alt-c").unwrap();
    let kitty = KeyEncodingMode {
        kitty_mode: TermMode::DISAMBIGUATE_ESC_CODES,
        ..mode
    };
    assert_eq!(
        encode_keystroke(&key, &config, kitty),
        EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b[99;7u"))
    );
    assert!(matches!(
        crate::input::win32::encode(&key, &config, mode, true, Some(2)),
        EncodedKeyAction::Win32 { .. }
    ));
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn legacy_keyboard_ctrl_option_respects_live_toggle_and_folded_shift() {
    with_window(|ui, view, _, sink| {
        ui.update(|w, cx| {
            cx.set_global(KeyboardPreferences {
                alt_as_meta: false,
                ..Default::default()
            });
            view.read(cx).focus_handle.clone().focus(w, cx);
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(
            "ctrl-alt-c ctrl-alt-d ctrl-alt-z ctrl-alt-3 ctrl-alt-space ctrl-alt-[",
        );
        assert_eq!(sink.written_utf8(), "");
        ui.update(|w, cx| {
            w.set_modifiers(gpui_kit::Modifiers {
                control: true,
                alt: true,
                shift: true,
                ..Default::default()
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("ctrl-alt-@ ctrl-alt-^ ctrl-alt-_");
        assert_eq!(sink.written_utf8(), "\0\x1e\x1f");
        ui.update(|w, cx| {
            w.set_modifiers(Default::default());
            cx.set_global(KeyboardPreferences {
                alt_as_meta: true,
                ..Default::default()
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("ctrl-alt-d ctrl-alt-z");
        assert_eq!(sink.written_utf8(), "\0\x1e\x1f\x1b\x04\x1b\x1a");
    });
}

#[::core::prelude::v1::test]
fn legacy_keyboard_native_input_scroll_and_extra_key_scroll_follow_xterm() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            session.read(cx).engine.feed_bytes(&b"line\r\n".repeat(160));
            w.render_frame(cx);
        });
        for input in [true, false] {
            for key in [false, true] {
                for (stroke, data) in [
                    ("up", "\x1b[A"),
                    ("enter", "\r"),
                    ("backspace", "\x7f"),
                    ("tab", "\t"),
                    ("escape", "\x1b"),
                    ("f3", "\x1bOR"),
                    ("ctrl-a", "\x01"),
                    ("1", "1"),
                ] {
                    sink.writes.lock().clear();
                    ui.update(|w, cx| {
                        session.update(cx, |s, _| {
                            s.config.scroll_on_input = input;
                            s.config.scroll_on_key_press = key;
                            s.engine.scroll_to_bottom();
                            s.engine.scroll_display(20);
                            assert_eq!(s.engine.snapshot(false).display_offset, 20);
                        });
                        w.render_frame(cx);
                    });
                    ui.simulate_keystrokes(stroke);
                    assert_eq!(sink.written_utf8(), data, "{stroke}");
                    let offset =
                        ui.read(|cx| session.read(cx).engine.snapshot(false).display_offset);
                    assert_eq!(
                        offset,
                        if input || (key && stroke != "1") {
                            0
                        } else {
                            20
                        },
                        "{stroke}: input={input}, key={key}"
                    );
                }
            }
        }
    });
}

#[::core::prelude::v1::test]
fn legacy_keyboard_direct_shortcuts_bypass_native_scroll() {
    with_window(|ui, view, session, sink| {
        ui.update(|w, cx| {
            view.read(cx).focus_handle.clone().focus(w, cx);
            session.update(cx, |s, _| {
                s.config.scroll_on_input = true;
                s.config.scroll_on_key_press = false;
                s.config.shift_enter = Some("\x1b\r".into());
                s.engine.feed_bytes(&b"line\r\n".repeat(160));
                s.engine.scroll_display(20);
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("shift-enter");
        assert_eq!(sink.written_utf8(), "\x1b\r");
        assert_eq!(
            ui.read(|cx| session.read(cx).engine.snapshot(false).display_offset),
            20
        );
    });
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn legacy_keyboard_system_space_and_option_function_keys_follow_live_meta_setting() {
    with_window(|ui, view, _, sink| {
        for meta in [false, true] {
            ui.update(|w, cx| {
                cx.set_global(KeyboardPreferences {
                    alt_as_meta: meta,
                    ..Default::default()
                });
                view.read(cx).focus_handle.clone().focus(w, cx);
                w.render_frame(cx);
            });
            let before = sink.written_utf8();
            ui.simulate_keystrokes("cmd-space ctrl-cmd-space cmd-shift-space");
            assert_eq!(
                sink.written_utf8(),
                before,
                "platform shortcuts, meta={meta}"
            );
            ui.simulate_keystrokes("alt-f1 alt-f6 alt-shift-f12");
            let functions = if meta {
                "\x1b[1;3P\x1b[17;3~\x1b[24;4~"
            } else {
                ""
            };
            assert_eq!(sink.written_utf8(), format!("{before}{functions}"));
            ui.simulate_keystrokes("ctrl-space ctrl-alt-f3 alt-delete alt-up cmd-f5 alt-backspace");
            assert_eq!(
                sink.written_utf8(),
                format!("{before}{functions}\0\x1b[1;7R\x1b[3;3~\x1b[1;3A\x1b[15;9~\x1b\x7f")
            );
        }
    });
}

#[::core::prelude::v1::test]
fn legacy_keyboard_system_space_and_option_function_keys_keep_protocol_paths() {
    let config = TerminalConfig {
        alt_as_meta: false,
        kitty_keyboard_protocol: true,
        ..Default::default()
    };
    let mac = KeyEncodingMode {
        is_macos: true,
        ..Default::default()
    };
    let pc = KeyEncodingMode {
        is_macos: false,
        ..mac
    };
    let kitty = KeyEncodingMode {
        kitty_mode: TermMode::DISAMBIGUATE_ESC_CODES,
        ..mac
    };
    for (chord, sequence) in [("alt-f1", "\x1b[1;3P"), ("alt-shift-f12", "\x1b[24;4~")] {
        let key = Keystroke::parse(chord).unwrap();
        let expected = EncodedKeyAction::SendBytes(Bytes::from_static(sequence.as_bytes()));
        assert_eq!(
            encode_keystroke(&key, &config, mac),
            EncodedKeyAction::Ignore
        );
        assert_eq!(encode_keystroke(&key, &config, pc), expected);
        assert_eq!(encode_keystroke(&key, &config, kitty), expected);
    }
    for chord in ["cmd-space", "ctrl-cmd-space", "cmd-shift-space"] {
        let key = Keystroke::parse(chord).unwrap();
        assert_eq!(
            encode_keystroke(&key, &config, pc),
            EncodedKeyAction::Ignore
        );
        assert!(matches!(
            crate::input::win32::encode(&key, &config, mac, true, Some(1)),
            EncodedKeyAction::Win32 { .. }
        ));
    }
}
