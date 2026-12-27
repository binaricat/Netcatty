//! ConPTY DECSET 9001. GPUI exposes normalized keys, not HWND scan codes.
//! Match xterm's US keyboard approximation for keys available from GPUI.
use super::{encode_terminal_input, EncodedKeyAction, KeyEncodingMode, Keystroke, TerminalConfig};
use bytes::Bytes;

pub(crate) fn encode(
    stroke: &Keystroke,
    config: &TerminalConfig,
    mut mode: KeyEncodingMode,
    defaults: bool,
    epoch: Option<u64>,
) -> EncodedKeyAction {
    let Some(epoch) = epoch else {
        return encode_terminal_input(stroke, config, mode, defaults);
    };
    // IME process keys have no terminal character. The text commit follows
    // separately. Unassigned virtual keys must not generate a NUL packet.
    if matches!(
        stroke.key.as_str(),
        "Unidentified" | "unidentified" | "Process" | "process"
    ) {
        return EncodedKeyAction::Ignore;
    }
    mode.kitty_mode
        .remove(alacritty_terminal::term::TermMode::KITTY_KEYBOARD_PROTOCOL);
    let action = encode_terminal_input(stroke, config, mode, defaults);
    if config.shift_enter_force_text
        && config.shift_enter.as_deref().is_some_and(|s| !s.is_empty())
        && matches!(stroke.key.as_str(), "enter" | "return")
        && stroke.modifiers
            == (gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            })
    {
        return action;
    }
    let Some(record) = record(stroke, true) else {
        return action;
    };
    let logical = match action {
        // Modified Enter may insert a line break without submitting a command.
        EncodedKeyAction::SendBytes(_)
            if matches!(stroke.key.as_str(), "enter" | "return")
                && stroke.modifiers != Default::default() =>
        {
            Bytes::new()
        }
        EncodedKeyAction::SendBytes(data) => data,
        EncodedKeyAction::Interrupt => Bytes::from_static(b"\x03"),
        EncodedKeyAction::Ignore => Bytes::new(),
        // Clipboard and application shortcuts never inject a record.
        _ => return action,
    };
    EncodedKeyAction::Win32 {
        record,
        logical,
        epoch,
    }
}

pub(crate) fn same_key(a: &str, b: &str) -> bool {
    a == b || physical(a).is_some_and(|key| Some(key.0) == physical(b).map(|v| v.0))
}

// Virtual key, scan code, default character, inferred shift.
fn physical(key: &str) -> Option<(u8, u8, u8, bool)> {
    if key.len() == 1 {
        let c = key.as_bytes()[0];
        for (base, row) in [(16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")] {
            if let Some(i) = row.find(c.to_ascii_lowercase() as char) {
                return Some((c.to_ascii_uppercase(), base + i as u8, c, false));
            }
        }
        let (plain, shifted) = (super::PLAIN_SYMBOLS, super::SHIFTED_SYMBOLS);
        let scan = [
            2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 26, 27, 43, 39, 40, 51, 52, 53, 41,
        ];
        let oem = [189, 187, 219, 221, 220, 186, 222, 188, 190, 191, 192];
        if let Some(i) = plain
            .iter()
            .zip(shifted)
            .position(|(&p, &s)| c == p || c == s)
        {
            let vk = if i < 10 { plain[i] } else { oem[i - 10] };
            return Some((vk, scan[i], c, c == shifted[i]));
        }
    }
    if let Some(n @ 1..=24) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        let scan = match n {
            1..=10 => 58 + n,
            11..=12 => 76 + n,
            _ => 0,
        };
        return Some((111 + n, scan, 0, false));
    }
    let (vk, scan, ch) = match key {
        "enter" | "return" => (13, 28, 13),
        "backspace" => (8, 14, 8),
        "tab" => (9, 15, 9),
        "escape" => (27, 1, 27),
        "space" | " " => (32, 57, 32),
        "pageup" => (33, 73, 0),
        "pagedown" => (34, 81, 0),
        "end" => (35, 79, 0),
        "home" => (36, 71, 0),
        "left" => (37, 75, 0),
        "up" => (38, 72, 0),
        "right" => (39, 77, 0),
        "down" => (40, 80, 0),
        "insert" => (45, 82, 0),
        "delete" => (46, 83, 0),
        "menu" => (93, 0, 0),
        // GPUI filters unmapped VKs. Never turn an unidentified event into VK 0.
        _ => return None,
    };
    Some((vk, scan, ch, false))
}

pub(crate) fn record(stroke: &Keystroke, down: bool) -> Option<Bytes> {
    let (vk, scan, default, shifted) = physical(&stroke.key)?;
    let m = stroke.modifiers;
    let shift = m.shift || shifted;
    let enhanced = matches!(vk, 33..=40 | 45 | 46 | 93);
    let state = 256 * enhanced as u16 + 16 * shift as u16 + 8 * m.control as u16 + 2 * m.alt as u16;
    let ctrl = m.control && !m.alt && !m.platform;
    let uc = match vk {
        13 if ctrl => 10,
        8 if ctrl => 127,
        8 | 9 | 13 | 27 | 32 => u32::from(default),
        _ if default == 0 => 0,
        _ => {
            // xterm uses the layout character for Uc, independently of the
            // physical VK. GPUI can omit text for shortcuts and key releases.
            let ch = stroke
                .key_char
                .as_deref()
                .and_then(|s| {
                    let mut chars = s.chars();
                    chars.next().filter(|_| chars.next().is_none())
                })
                .unwrap_or_else(|| {
                    if !shift {
                        return default as char;
                    }
                    super::PLAIN_SYMBOLS
                        .iter()
                        .position(|&key| key == default)
                        .map_or(default.to_ascii_uppercase(), |i| super::SHIFTED_SYMBOLS[i])
                        as char
                });
            if ctrl && ch.is_ascii_alphabetic() {
                ch.to_ascii_uppercase() as u32 - 64
            } else {
                ch as u32
            }
        }
    };
    let kd = u8::from(down);
    Some(Bytes::from(format!(
        "\x1b[{vk};{scan};{uc};{kd};{state};1_"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::term::TermMode;

    #[test]
    fn win32_symbols_and_control_letters_use_layout_text_or_shifted_fallback() {
        for (key, text, prefix, state) in [
            ("shift-1", None, "49;2;33", 16),
            ("shift-/", None, "191;53;63", 16),
            ("shift-1", Some("&"), "49;2;38", 16),
            ("ctrl-a", Some("q"), "65;30;17", 8),
        ] {
            let mut stroke = Keystroke::parse(key).unwrap();
            stroke.key_char = text.map(str::to_owned);
            for down in [true, false] {
                let kd = u8::from(down);
                assert_eq!(
                    record(&stroke, down).unwrap(),
                    format!("\x1b[{prefix};{kd};{state};1_")
                );
            }
        }
    }

    #[test]
    fn win32_key_records_match_modifiers_scan_codes_and_release() {
        for (key, expected) in [
            ("ctrl-c", "67;46;3;1;8;1_"),
            ("ctrl-enter", "13;28;10;1;8;1_"),
            ("ctrl-backspace", "8;14;127;1;8;1_"),
            ("shift-a", "65;30;65;1;16;1_"),
            ("alt-left", "37;75;0;1;258;1_"),
            ("ctrl-shift-up", "38;72;0;1;280;1_"),
            ("f12", "123;88;0;1;0;1_"),
            ("f24", "135;0;0;1;0;1_"),
            ("!", "49;2;33;1;16;1_"),
        ] {
            let stroke = Keystroke::parse(key).unwrap();
            assert_eq!(record(&stroke, true).unwrap(), format!("\x1b[{expected}"));
        }
        assert_eq!(
            record(&Keystroke::parse("a").unwrap(), false).unwrap(),
            "\x1b[65;30;97;0;0;1_"
        );
        assert!(same_key("!", "1"));
        assert!(!same_key("!", "2"));
        let mut dummy = Keystroke::parse("a").unwrap();
        dummy.key = "Unidentified".into();
        assert!(record(&dummy, true).is_none());
        dummy.key_char = Some("a".to_owned());
        assert_eq!(
            encode(
                &dummy,
                &TerminalConfig::default(),
                KeyEncodingMode::default(),
                true,
                Some(1)
            ),
            EncodedKeyAction::Ignore
        );
    }

    #[test]
    fn win32_shift_enter_respects_forced_nonempty_text_and_keeps_kitty_priority() {
        let mut config = TerminalConfig::default();
        let settings = netcatty_domain::models::TerminalSettings {
            shift_enter_force_text: true,
            shift_enter_newline_enabled: true,
            shift_enter_newline_text: r"\e\r".into(),
            ..Default::default()
        };
        super::super::KeyboardPreferences::from(&settings).apply(&mut config);
        let stroke = Keystroke::parse("shift-enter").unwrap();
        let mode = KeyEncodingMode {
            kitty_mode: TermMode::DISAMBIGUATE_ESC_CODES,
            ..Default::default()
        };
        assert_eq!(
            encode(&stroke, &config, mode, true, Some(3)),
            EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b\r"))
        );
        assert_eq!(
            encode(&stroke, &config, mode, true, None),
            EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b[13;2u"))
        );
        config.shift_enter = Some(String::new());
        assert!(matches!(
            encode(&stroke, &config, mode, true, Some(3)),
            EncodedKeyAction::Win32 { .. }
        ));
    }

    #[test]
    fn win32_preserves_clipboard_actions_separates_submission_and_overrides_kitty() {
        let cfg = TerminalConfig::default();
        let mode = KeyEncodingMode {
            is_macos: false,
            kitty_mode: TermMode::KITTY_KEYBOARD_PROTOCOL,
            ..Default::default()
        };
        let press = |key| encode(&Keystroke::parse(key).unwrap(), &cfg, mode, true, Some(5));
        assert_eq!(press("shift-insert"), EncodedKeyAction::Paste);
        assert_eq!(press("ctrl-insert"), EncodedKeyAction::Copy);
        assert_eq!(press("ctrl-shift-v"), EncodedKeyAction::Paste);
        for (key, expected) in [
            ("a", "a"),
            ("ctrl-c", "\x03"),
            ("enter", "\r"),
            ("shift-enter", ""),
            ("ctrl-enter", ""),
            ("alt-enter", ""),
        ] {
            let EncodedKeyAction::Win32 { logical, epoch, .. } = press(key) else {
                panic!("{key}")
            };
            assert_eq!(epoch, 5);
            assert_eq!(logical, expected, "{key}");
        }
    }
}
