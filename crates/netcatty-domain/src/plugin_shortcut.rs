//! Canonical wire spelling used by Electron pluginKeybindings.ts.
pub fn normalize(key: &str, meta: bool, control: bool, alt: bool, shift: bool) -> Option<String> {
    let token = key.to_ascii_lowercase();
    let key = match token.as_str() {
        " " | "spacebar" => "space",
        "down" => "arrowdown",
        "up" => "arrowup",
        "left" => "arrowleft",
        "right" => "arrowright",
        "del" => "delete",
        "return" => "enter",
        "esc" => "escape",
        "-" => "minus",
        "+" => "plus",
        "space" | "arrowleft" | "arrowright" | "arrowup" | "arrowdown" | "backspace" | "delete"
        | "end" | "enter" | "escape" | "home" | "insert" | "minus" | "pagedown" | "pageup"
        | "plus" | "tab" => &token,
        _ if token.len() == 1 && token.as_bytes()[0].is_ascii_alphanumeric() => &token,
        _ if token
            .strip_prefix('f')
            .is_some_and(|n| !n.starts_with('0') && matches!(n.parse::<u8>(), Ok(1..=24))) =>
        {
            &token
        }
        _ => return None,
    };
    let mut out = String::new();
    for (held, name) in [
        (meta, "meta+"),
        (control, "ctrl+"),
        (alt, "alt+"),
        (shift, "shift+"),
    ] {
        if held {
            out.push_str(name)
        }
    }
    out.push_str(key);
    Some(out)
}
#[test]
fn keyboard_events_match_plugin_chords() {
    assert_eq!(
        normalize("K", true, false, false, false).as_deref(),
        Some("meta+k")
    );
    assert_eq!(
        normalize("up", true, true, true, true).as_deref(),
        Some("meta+ctrl+alt+shift+arrowup")
    );
    assert_eq!(
        normalize("F24", false, true, false, true).as_deref(),
        Some("ctrl+shift+f24")
    );
    for key in ["F25", "F01", "control", "cmd", "unknown", ""] {
        assert!(normalize(key, false, false, false, false).is_none())
    }
}

/// Parse the declaration after the caller has selected its platform override.
/// Electron's pluginKeybindings.ts accepts one primary modifier and a single key.
pub fn normalize_declaration(input: &str) -> Option<String> {
    declaration(input, cfg!(target_os = "macos"))
}

fn declaration(input: &str, mac: bool) -> Option<String> {
    if input.is_empty() || input.encode_utf16().count() > 128 {
        return None;
    }
    let mut tokens = input.split('+');
    let key = tokens.next_back()?.trim();
    if key.is_empty() {
        return None;
    }
    let (mut meta, mut ctrl, mut alt, mut shift) = (false, false, false, false);
    for word in tokens {
        let held = match word.trim().to_ascii_lowercase().as_str() {
            "mod" | "cmdorctrl" | "commandorcontrol" if mac => &mut meta,
            "mod" | "cmdorctrl" | "commandorcontrol" => &mut ctrl,
            "command" | "cmd" | "meta" => &mut meta,
            "control" | "ctrl" => &mut ctrl,
            "option" | "alt" => &mut alt,
            "shift" => &mut shift,
            _ => return None,
        };
        if *held {
            return None;
        }
        *held = true;
    }
    if meta && ctrl {
        return None;
    }
    normalize(key, meta, ctrl, alt, shift)
}

#[test]
fn declarations_match_electron_aliases_and_reject_ambiguity() {
    for (spelling, expected) in [
        ("Control + Space", "ctrl+space"),
        ("Esc", "escape"),
        ("Ctrl+Up", "ctrl+arrowup"),
        ("Shift+Ctrl+P", "ctrl+shift+p"),
        ("CommandOrControl+Option+Return", "meta+alt+enter"),
        ("cMdOrCtRl+Del", "meta+delete"),
        ("Mod+P", "meta+p"),
        ("CMD+Shift+Plus", "meta+shift+plus"),
        ("Alt+F24", "alt+f24"),
    ] {
        assert_eq!(declaration(spelling, true).as_deref(), Some(expected));
    }
    assert_eq!(declaration("Mod+P", false).as_deref(), Some("ctrl+p"));
    for invalid in [
        "Ctrl+Ctrl+P",
        "Ctrl+Meta+P",
        "P+Shift",
        "A+B",
        "Ctrl++",
        "Shift+ ",
        "Alt+Option+Tab",
        "Meta+Mod+s",
        "Mod",
        "+ctrl",
        "F25",
        "",
    ] {
        assert_eq!(declaration(invalid, true), None, "{invalid}");
    }
    assert_eq!(declaration(&format!("{}K", " ".repeat(128)), true), None);
}
