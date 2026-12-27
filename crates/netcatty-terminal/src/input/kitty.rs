//! Keyboard sequences negotiated by the foreground terminal application.
use super::{xterm_modifier_code, PLAIN_SYMBOLS, SHIFTED_SYMBOLS};
use alacritty_terminal::term::TermMode;
use gpui_kit::Keystroke;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub enum KeyPhase {
    #[default]
    Press,
    Repeat,
    Release,
}

fn text_points(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| (c as u32).to_string())
        .collect::<Vec<_>>()
        .join(":")
}

pub fn composition(mode: TermMode, text: &str) -> Option<String> {
    if !mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::REPORT_ASSOCIATED_TEXT) {
        return None;
    }
    let points = text_points(text);
    (!points.is_empty()).then(|| format!("\x1b[0;;{points}u"))
}

// GPUI on macOS folds Shift+punctuation into the resulting symbol and
// clears the shift bit. Do not infer Shift from the symbol alone: the same
// symbol might be an unmodified key on a different layout.
pub(crate) fn restore_shift(stroke: &Keystroke, shift: bool) -> std::borrow::Cow<'_, Keystroke> {
    if shift
        && !stroke.modifiers.shift
        && stroke.key.len() == 1
        && SHIFTED_SYMBOLS.contains(&stroke.key.as_bytes()[0])
    {
        let mut restored = stroke.clone();
        restored.modifiers.shift = true;
        return std::borrow::Cow::Owned(restored);
    }
    std::borrow::Cow::Borrowed(stroke)
}

fn shifted_symbol(key: &str) -> Option<(char, char)> {
    let [byte] = key.as_bytes() else { return None };
    let index = PLAIN_SYMBOLS
        .iter()
        .position(|b| b == byte)
        .or_else(|| SHIFTED_SYMBOLS.iter().position(|b| b == byte))?;
    Some((PLAIN_SYMBOLS[index] as char, SHIFTED_SYMBOLS[index] as char))
}

pub fn encode(
    stroke: &Keystroke,
    mode: TermMode,
    phase: KeyPhase,
    alt_as_meta: bool,
    enhanced: bool,
) -> Option<String> {
    let all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    let disambiguate = mode.contains(TermMode::DISAMBIGUATE_ESC_CODES);
    let events = mode.contains(TermMode::REPORT_EVENT_TYPES);
    let release = phase == KeyPhase::Release;
    let mods = stroke.modifiers;
    let symbol = if mods.shift {
        shifted_symbol(&stroke.key)
    } else {
        None
    };
    let alternate_chord = enhanced
        && mode.contains(TermMode::REPORT_ALTERNATE_KEYS)
        && mods.shift
        && (mods.control || mods.platform || (mods.alt && alt_as_meta))
        && (symbol.is_some() || matches!(stroke.key.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z']));
    if (!all && !disambiguate && !events && !alternate_chord) || (release && !events) {
        return None;
    }
    let key = stroke.key.to_ascii_lowercase();
    let letter = match key.as_str() {
        "left" => "D",
        "right" => "C",
        "up" => "A",
        "down" => "B",
        "home" => "H",
        "end" => "F",
        "f1" => "P",
        "f2" => "Q",
        "f4" => "S",
        _ => "",
    };
    let tilde = match key.as_str() {
        "insert" => 2,
        "delete" => 3,
        "pageup" => 5,
        "pagedown" => 6,
        "f3" => 13,
        "f5" => 15,
        "f6" => 17,
        "f7" => 18,
        "f8" => 19,
        "f9" => 20,
        "f10" => 21,
        "f11" => 23,
        "f12" => 24,
        _ => 0,
    };
    let modifier = xterm_modifier_code(mods);
    let suffix = match (events, phase) {
        (true, KeyPhase::Repeat) => ":2",
        (true, KeyPhase::Release) => ":3",
        _ => "",
    };
    let modifier_field = if modifier == 1 && suffix.is_empty() {
        String::new()
    } else {
        format!(";{modifier}{suffix}")
    };
    if !letter.is_empty() {
        if modifier_field.is_empty() {
            return Some(format!("\x1b[{letter}"));
        }
        return Some(format!("\x1b[1{modifier_field}{letter}"));
    }
    if tilde != 0 {
        return Some(format!("\x1b[{tilde}{modifier_field}~"));
    }
    let functional = match key.as_str() {
        "enter" | "return" => Some(13),
        "tab" => Some(9),
        "backspace" => Some(127),
        "escape" => Some(27),
        "capslock" => Some(57358),
        "scrolllock" => Some(57359),
        "numlock" => Some(57360),
        "printscreen" => Some(57361),
        "pause" => Some(57362),
        "contextmenu" => Some(57363),
        k => k
            .strip_prefix('f')
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (13..=35).contains(n))
            .map(|n| 57363 + n),
    };
    let c0 = matches!(functional, Some(13 | 9 | 127));
    if !all && c0 && (release || modifier == 1) {
        return None;
    }
    if !all && matches!(functional, Some(57358..=57360)) {
        return None;
    }
    if !all
        && functional == Some(27)
        && !(disambiguate || phase != KeyPhase::Press || modifier != 1)
    {
        return None;
    }
    let base = if key == "space" {
        Some(' ')
    } else {
        let mut chars = key.chars();
        let c = chars.next();
        if chars.next().is_some() {
            None
        } else {
            c
        }
    };
    // Chromium reports the shifted symbol even when Ctrl suppresses text.
    // Keep actual layout/Option text if the platform supplied it.
    let typed = stroke
        .key_char
        .as_deref()
        .filter(|text| {
            !text.is_empty()
                && !(symbol.is_some() && *text == key && PLAIN_SYMBOLS.contains(&key.as_bytes()[0]))
        })
        .map(str::to_owned)
        .or_else(|| symbol.map(|(_, shifted)| shifted.to_string()))
        .or_else(|| {
            base.map(|c| {
                if mods.shift {
                    c.to_uppercase().collect()
                } else {
                    c.to_string()
                }
            })
        });
    let alt_text = cfg!(target_os = "macos")
        && mods.alt
        && !mods.control
        && !mods.platform
        && !alt_as_meta
        && typed.as_deref().is_some_and(|s| s != key && s != " ");
    if !all
        && functional.is_none()
        && !release
        && !(mods.control || mods.platform || (mods.alt && !alt_text))
    {
        return None;
    }
    if !all && functional.is_none() && !disambiguate && !alternate_chord && phase == KeyPhase::Press
    {
        return None;
    }
    // Native xterm resolves Digit/Key codes only. Netcatty's enhanced
    // encoder also uses the unshifted physical punctuation key.
    let code = match symbol {
        Some((plain, _)) if enhanced || plain.is_ascii_digit() => plain as u32,
        Some((_, shifted)) => shifted as u32,
        None => functional.or_else(|| base.map(|c| c as u32))?,
    };
    let mut seq = format!("\x1b[{code}");
    if mode.contains(TermMode::REPORT_ALTERNATE_KEYS) && functional.is_none() && mods.shift {
        if let Some(c) = typed
            .as_deref()
            .and_then(|s| s.chars().next())
            .filter(|c| !enhanced || *c as u32 != code)
        {
            seq.push_str(&format!(":{}", c as u32));
        }
    }
    let associated = if all
        && mode.contains(TermMode::REPORT_ASSOCIATED_TEXT)
        && !release
        && !mods.control
        && !mods.platform
        && functional.is_none()
    {
        typed.as_deref().map(text_points).unwrap_or_default()
    } else {
        String::new()
    };
    let suffix = if !enhanced && phase == KeyPhase::Repeat && !associated.is_empty() {
        ""
    } else {
        suffix
    };
    let effective_modifier = modifier - 2 * u8::from(enhanced && alt_text);
    if effective_modifier != 1 || !suffix.is_empty() {
        seq.push_str(&format!(";{effective_modifier}{suffix}"));
    } else if !associated.is_empty() {
        seq.push(';');
    }
    if !associated.is_empty() {
        seq.push(';');
        seq.push_str(&associated);
    }
    seq.push('u');
    Some(seq)
}
