use gpui_kit::{Keystroke, Modifiers};

pub fn parse_shortcut_chord(binding: &str) -> Option<Keystroke> {
    let mut pieces = binding.split('+').map(str::trim).collect::<Vec<_>>();
    let key = match pieces.pop()? {
        "Disabled" | "" => return None,
        "⌫" => "backspace",
        "Del" => "delete",
        "↵" => "enter",
        "⇥" => "tab",
        "Esc" => "escape",
        "↑" | "ArrowUp" => "up",
        "↓" | "ArrowDown" => "down",
        "←" | "ArrowLeft" => "left",
        "→" | "ArrowRight" => "right",
        raw => raw,
    }
    .to_ascii_lowercase();
    let mut modifiers = Modifiers::default();
    for piece in pieces {
        match piece {
            "⌘" | "Cmd" | "Command" | "Meta" | "Win" => modifiers.platform = true,
            "⌃" | "Ctrl" | "Control" => modifiers.control = true,
            "⇧" | "Shift" => modifiers.shift = true,
            "⌥" | "Alt" | "Option" => modifiers.alt = true,
            _ => return None,
        }
    }
    Some(Keystroke {
        modifiers,
        key,
        key_char: None,
    })
}

/// Electron rejects modifier names from the other scheme, even if both
/// would become the same GPUI modifiers after parsing.
pub fn parse_scheme_chord(binding: &str, mac: bool) -> Option<Keystroke> {
    let modifiers = binding.rsplit_once('+').map_or("", |(modifiers, _)| modifiers);
    let other_scheme = modifiers.split('+').map(str::trim).any(|modifier| {
        if mac {
            matches!(modifier, "Ctrl" | "Alt" | "Win")
        } else {
            matches!(modifier, "⌘" | "⌃" | "⌥")
        }
    });
    if other_scheme { None } else { parse_shortcut_chord(binding) }
}

pub fn matches_saved_snippet_shortcut(binding: &str, chord: &Keystroke, mac: bool) -> bool {
    parse_scheme_chord(binding, mac).is_some_and(|binding| matches_chord(&binding, chord))
}

// Electron compares the lowercased key names, including accented Latin
// letters. Keep ordinary ASCII comparisons allocation-free.
pub(super) fn same_key(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
        || ((!left.is_ascii() || !right.is_ascii()) && left.to_lowercase() == right.to_lowercase())
}

/// GPUI may fold Shift into the printable key on macOS. Only number
/// ranges interpret the shifted US symbols as their original digit.
pub fn shortcut_digit(chord: &Keystroke) -> Option<(usize, Modifiers)> {
    let mut mods = chord.modifiers;
    let digit = match chord.key.as_bytes() {
        [digit @ b'1'..=b'9'] => usize::from(*digit - b'0'),
        [symbol] if mods.shift || cfg!(target_os = "macos") => {
            mods.shift = true;
            b"!@#$%^&*(".iter().position(|c| c == symbol)? + 1
        }
        _ => return None,
    };
    Some((digit, mods))
}

pub fn matches_chord(binding: &Keystroke, chord: &Keystroke) -> bool {
    if binding.key == "[1...9]" {
        return shortcut_digit(chord).is_some_and(|(_, mods)| mods == binding.modifiers);
    }
    binding.modifiers == chord.modifiers && match binding.key.as_str() {
        "arrows" => matches!(chord.key.as_str(), "up" | "down" | "left" | "right"),
        key => same_key(key, &chord.key),
    }
}

/// Electron records the shifted symbol and the modifier separately. GPUI
/// may return either the base key with Shift or a folded symbol without it.
pub fn shortcut_event(stroke: &Keystroke, shift: bool) -> std::borrow::Cow<'_, Keystroke> {
    let mut key = super::kitty::restore_shift(stroke, shift);
    // A literal plus is the separator in the saved binding format. Keep
    // Shift+= as-is where the platform provides that base key.
    if key.modifiers.shift && key.key.len() == 1 && key.key != "=" {
        if let Some(i) = super::PLAIN_SYMBOLS.iter().position(|b| *b == key.key.as_bytes()[0]) {
            let shifted = key.key_char.as_deref()
                .filter(|text| text.chars().count() == 1 && *text != key.key && !text.chars().any(char::is_control))
                .map(str::to_owned)
                .unwrap_or_else(|| (super::SHIFTED_SYMBOLS[i] as char).to_string());
            key.to_mut().key = shifted;
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::font_zoom::{Bindings, Zoom};

    #[test]
    fn shortcut_ranges_accept_shifted_digits_without_rewriting_literal_symbols() {
        let label = "Ctrl + Shift + [1...9]";
        let bindings = Bindings {
            mac_wheel: false,
            disabled: false,
            keys: vec![(parse_scheme_chord(label, false).unwrap(), Zoom::Increase)],
            application_keys: vec![],
            menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Disabled,
            menu_chords: vec![],
        };
        for symbol in "!@#$%^&*()".chars() {
            let stroke = Keystroke { key: symbol.to_string(), ..Keystroke::parse("ctrl-shift-1").unwrap() };
            let in_range = symbol != ')';
            assert_eq!(matches_saved_snippet_shortcut(label, &stroke, false), in_range);
            assert_eq!(bindings.key(&stroke), in_range.then_some(Zoom::Increase));
            assert!(!matches_saved_snippet_shortcut("Ctrl + [1...9]", &stroke, false));
            assert!(matches_saved_snippet_shortcut(&format!("Ctrl + Shift + {symbol}"), &stroke, false));
        }
        let folded = Keystroke::parse("ctrl-@").unwrap();
        assert_eq!(matches_saved_snippet_shortcut(label, &folded, false), cfg!(target_os = "macos"));
    }

    #[test]
    fn shortcut_chords_ignore_case_without_removing_accents() {
        for (label, key, plain) in [("Ctrl + É", "é", "e"), ("Ctrl + ä", "Ä", "a")] {
            let saved = parse_scheme_chord(label, false).unwrap();
            let mut stroke = Keystroke {
                key: key.into(),
                ..saved.clone()
            };
            let bindings = Bindings {
                mac_wheel: false,
                disabled: false,
                keys: vec![(saved.clone(), Zoom::Increase)],
                application_keys: vec![(saved, "search-terminal")],
                menu_scheme: netcatty_ui::prelude::NcHotkeyScheme::Disabled,
                menu_chords: vec![],
            };
            assert!(matches_saved_snippet_shortcut(label, &stroke, false));
            assert_eq!(bindings.application_action(&stroke), Some("search-terminal"));
            assert_eq!(bindings.key(&stroke), Some(Zoom::Increase));
            stroke.key = plain.into();
            assert!(!matches_saved_snippet_shortcut(label, &stroke, false));
            assert_eq!(bindings.application_action(&stroke), None);
            assert_eq!(bindings.key(&stroke), None);
        }
    }
}
