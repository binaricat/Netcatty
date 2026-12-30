use super::*;

pub const MAX_REMOTE_DESKTOP_ACTIONS_PER_CALL: usize = 12;
pub const MAX_REMOTE_DESKTOP_TYPE_TEXT_LENGTH: usize = 2000;
pub const MIN_REMOTE_DESKTOP_WAIT_MS: u32 = 50;
pub const MAX_REMOTE_DESKTOP_WAIT_MS: u32 = 5000;
pub const DEFAULT_REMOTE_DESKTOP_DRAG_STEPS: u32 = 10;
pub const MIN_REMOTE_DESKTOP_DRAG_STEPS: u32 = 2;
pub const MAX_REMOTE_DESKTOP_DRAG_STEPS: u32 = 40;
pub const MAX_REMOTE_DESKTOP_SCROLL_DELTA: i32 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteDesktopModifierKey {
    Ctrl,
    Alt,
    Shift,
    Meta,
}

impl RemoteDesktopModifierKey {
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Meta => "Meta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteDesktopMouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteDesktopDragButton {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum RemoteDesktopAction {
    Click {
        x: u32,
        y: u32,
        button: RemoteDesktopMouseButton,
        #[serde(rename = "clickCount")]
        click_count: u8,
        #[serde(skip_serializing_if = "Option::is_none")]
        modifiers: Option<Vec<RemoteDesktopModifierKey>>,
    },
    Move {
        x: u32,
        y: u32,
    },
    Drag {
        #[serde(rename = "fromX")]
        from_x: u32,
        #[serde(rename = "fromY")]
        from_y: u32,
        #[serde(rename = "toX")]
        to_x: u32,
        #[serde(rename = "toY")]
        to_y: u32,
        button: RemoteDesktopDragButton,
        steps: u32,
    },
    Scroll {
        x: u32,
        y: u32,
        #[serde(rename = "deltaX")]
        delta_x: i32,
        #[serde(rename = "deltaY")]
        delta_y: i32,
    },
    Type {
        text: String,
    },
    Key {
        key: String,
    },
    Wait {
        ms: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedKeyChord {
    pub modifiers: Vec<RemoteDesktopModifierKey>,
    pub main_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighRiskRemoteDesktopActionMatch {
    pub index: usize,
    pub action: RemoteDesktopAction,
    pub chord: String,
    pub reason: String,
}

pub(super) fn modifier_alias(lower: &str) -> Option<RemoteDesktopModifierKey> {
    match lower {
        "ctrl" | "control" | "ctl" | "controlleft" | "controlright" => {
            Some(RemoteDesktopModifierKey::Ctrl)
        }
        "alt" | "option" | "opt" | "altleft" | "altright" => Some(RemoteDesktopModifierKey::Alt),
        "shift" | "shiftleft" | "shiftright" => Some(RemoteDesktopModifierKey::Shift),
        "meta" | "win" | "windows" | "super" | "cmd" | "command" | "os" | "metaleft"
        | "metaright" | "osleft" | "osright" => Some(RemoteDesktopModifierKey::Meta),
        _ => None,
    }
}

pub(super) fn special_key_alias(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "enter" | "return" | "ret" | "cr" => "Enter",
        "tab" => "Tab",
        "escape" | "esc" => "Escape",
        "backspace" | "bksp" | "bs" => "Backspace",
        "delete" | "del" => "Delete",
        "space" | "spacebar" => "Space",
        "arrowup" | "up" => "ArrowUp",
        "arrowdown" | "down" => "ArrowDown",
        "arrowleft" | "left" => "ArrowLeft",
        "arrowright" | "right" => "ArrowRight",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" | "page_up" => "PageUp",
        "pagedown" | "pgdn" | "pgdown" | "page_down" => "PageDown",
        "insert" | "ins" => "Insert",
        "printscreen" | "prtsc" | "print" | "sysrq" => "PrintScreen",
        "pause" | "break" => "Pause",
        "capslock" | "caps" => "CapsLock",
        "numlock" => "NumLock",
        "scrolllock" => "ScrollLock",
        "contextmenu" | "menu" | "apps" => "ContextMenu",
        "f1" => "F1",
        "f2" => "F2",
        "f3" => "F3",
        "f4" => "F4",
        "f5" => "F5",
        "f6" => "F6",
        "f7" => "F7",
        "f8" => "F8",
        "f9" => "F9",
        "f10" => "F10",
        "f11" => "F11",
        "f12" => "F12",
        "plus" => "+",
        "minus" => "-",
        "equal" | "equals" => "=",
        "comma" => ",",
        "period" | "dot" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "semicolon" => ";",
        "quote" => "'",
        "backquote" => "`",
        "bracketleft" => "[",
        "bracketright" => "]",
        _ => return None,
    })
}

pub(super) fn normalize_single_key_token(raw: &str) -> Option<String> {
    if raw == " " {
        return Some("Space".into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(letter) = lower.strip_prefix("key") {
        if letter.len() == 1 && letter.bytes().all(|b| b.is_ascii_lowercase()) {
            return Some(letter.to_owned());
        }
    }
    if let Some(digit) = lower.strip_prefix("digit") {
        if digit.len() == 1 && digit.bytes().all(|b| b.is_ascii_digit()) {
            return Some(digit.to_owned());
        }
    }
    if let Some(special) = special_key_alias(&lower) {
        return Some(special.to_owned());
    }
    if let Some(m) = modifier_alias(&lower) {
        return Some(m.display_label().to_owned());
    }
    let mut chars = trimmed.chars();
    let ch = chars.next()?;
    if chars.next().is_none() {
        let cp = ch as u32;
        if (0x20..=0x7e).contains(&cp) {
            return Some(if ch.is_ascii_uppercase() {
                ch.to_ascii_lowercase().to_string()
            } else {
                ch.to_string()
            });
        }
        if (0xa0..=0xff).contains(&cp) || (0x100..=0x10ffff).contains(&cp) {
            return Some(ch.to_string());
        }
    }
    None
}

/// Official `parseKeyChord` (`domain/remoteDesktopActionCodec.ts:401-452`).
pub fn parse_key_chord(key_spec: &str) -> Option<ParsedKeyChord> {
    if key_spec == " " {
        return Some(ParsedKeyChord {
            modifiers: Vec::new(),
            main_key: "Space".into(),
        });
    }
    let trimmed = key_spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed == "+" {
        return Some(ParsedKeyChord {
            modifiers: Vec::new(),
            main_key: "+".into(),
        });
    }

    let ends_with_literal_plus = trimmed.ends_with("++");
    let split_source = if ends_with_literal_plus {
        &trimmed[..trimmed.len() - 1]
    } else {
        trimmed
    };
    let mut raw_parts: Vec<&str> = split_source.split('+').collect();
    if ends_with_literal_plus {
        if let Some(last) = raw_parts.last_mut() {
            *last = "+";
        }
    }
    let parts: Vec<&str> = raw_parts
        .into_iter()
        .map(|p| if p == " " { " " } else { p.trim() })
        .collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }

    if parts.len() == 1 {
        let main_key = normalize_single_key_token(parts[0])?;
        return Some(ParsedKeyChord {
            modifiers: Vec::new(),
            main_key,
        });
    }

    let mut mod_set = BTreeSet::new();
    for part in &parts[..parts.len() - 1] {
        let m = modifier_alias(&part.to_ascii_lowercase())?;
        mod_set.insert(m);
    }
    let last_part = parts[parts.len() - 1];
    let main_key = normalize_single_key_token(last_part)?;
    if let Some(last_as_mod) = modifier_alias(&last_part.to_ascii_lowercase()) {
        if mod_set.contains(&last_as_mod) {
            return None;
        }
    }

    Some(ParsedKeyChord {
        modifiers: mod_set.into_iter().collect(),
        main_key,
    })
}

/// Official `formatParsedKeyChord` (`domain/remoteDesktopActionCodec.ts:457-463`).
pub fn format_parsed_key_chord(chord: &ParsedKeyChord) -> String {
    let mut parts: Vec<String> = chord
        .modifiers
        .iter()
        .map(|m| m.display_label().to_owned())
        .collect();
    let main = if !chord.modifiers.is_empty()
        && chord.main_key.len() == 1
        && chord.main_key.bytes().all(|b| b.is_ascii_lowercase())
    {
        chord.main_key.to_ascii_uppercase()
    } else {
        chord.main_key.clone()
    };
    parts.push(main);
    parts.join("+")
}

/// Official `resolveKeyToRdpScancode` (`domain/remoteDesktopActionCodec.ts:469-475`).
pub fn resolve_key_to_rdp_scancode(key_name: &str) -> Option<u16> {
    let canonical = normalize_single_key_token(key_name)?;
    Some(match canonical.as_str() {
        "Escape" => 0x0001,
        "1" => 0x0002,
        "2" => 0x0003,
        "3" => 0x0004,
        "4" => 0x0005,
        "5" => 0x0006,
        "6" => 0x0007,
        "7" => 0x0008,
        "8" => 0x0009,
        "9" => 0x000a,
        "0" => 0x000b,
        "-" | "_" => 0x000c,
        "=" | "+" => 0x000d,
        "Backspace" => 0x000e,
        "Tab" => 0x000f,
        "q" => 0x0010,
        "w" => 0x0011,
        "e" => 0x0012,
        "r" => 0x0013,
        "t" => 0x0014,
        "y" => 0x0015,
        "u" => 0x0016,
        "i" => 0x0017,
        "o" => 0x0018,
        "p" => 0x0019,
        "[" | "{" => 0x001a,
        "]" | "}" => 0x001b,
        "Enter" => 0x001c,
        "Ctrl" => 0x001d,
        "a" => 0x001e,
        "s" => 0x001f,
        "d" => 0x0020,
        "f" => 0x0021,
        "g" => 0x0022,
        "h" => 0x0023,
        "j" => 0x0024,
        "k" => 0x0025,
        "l" => 0x0026,
        ";" | ":" => 0x0027,
        "'" | "\"" => 0x0028,
        "`" | "~" => 0x0029,
        "Shift" => 0x002a,
        "\\" | "|" => 0x002b,
        "z" => 0x002c,
        "x" => 0x002d,
        "c" => 0x002e,
        "v" => 0x002f,
        "b" => 0x0030,
        "n" => 0x0031,
        "m" => 0x0032,
        "," | "<" => 0x0033,
        "." | ">" => 0x0034,
        "/" | "?" => 0x0035,
        "Alt" => 0x0038,
        "Space" | " " => 0x0039,
        "CapsLock" => 0x003a,
        "F1" => 0x003b,
        "F2" => 0x003c,
        "F3" => 0x003d,
        "F4" => 0x003e,
        "F5" => 0x003f,
        "F6" => 0x0040,
        "F7" => 0x0041,
        "F8" => 0x0042,
        "F9" => 0x0043,
        "F10" => 0x0044,
        "NumLock" => 0x0045,
        "ScrollLock" => 0x0046,
        "F11" => 0x0057,
        "F12" => 0x0058,
        "PrintScreen" => 0xe037,
        "Pause" => 0xe11d,
        "Home" => 0xe047,
        "ArrowUp" => 0xe048,
        "PageUp" => 0xe049,
        "ArrowLeft" => 0xe04b,
        "ArrowRight" => 0xe04d,
        "End" => 0xe04f,
        "ArrowDown" => 0xe050,
        "PageDown" => 0xe051,
        "Insert" => 0xe052,
        "Delete" => 0xe053,
        "Meta" => 0xe05b,
        "ContextMenu" => 0xe05d,
        _ => return None,
    })
}

/// Official `resolveChordToRdpScancodes` (`domain/remoteDesktopActionCodec.ts:481-494`).
pub fn resolve_chord_to_rdp_scancodes(key_spec: &str) -> Option<Vec<u16>> {
    let parsed = parse_key_chord(key_spec)?;
    let mut codes = Vec::with_capacity(parsed.modifiers.len() + 1);
    for m in parsed.modifiers {
        codes.push(resolve_key_to_rdp_scancode(m.display_label())?);
    }
    codes.push(resolve_key_to_rdp_scancode(&parsed.main_key)?);
    Some(codes)
}

/// Official `resolveKeyToVncKeysym` (`domain/remoteDesktopActionCodec.ts:500-528`).
pub fn resolve_key_to_vnc_keysym(key_name: &str) -> Option<u32> {
    if key_name.is_empty() {
        return None;
    }
    let mut chars = key_name.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if ch == ' ' {
            return Some(0x0020);
        }
        let cp = ch as u32;
        if (0x20..=0x7e).contains(&cp) || (0xa0..=0xff).contains(&cp) {
            return Some(cp);
        }
        if (0x100..=0x10ffff).contains(&cp) {
            return Some(0x0100_0000 | cp);
        }
    }
    let canonical = normalize_single_key_token(key_name)?;
    let sym = match canonical.as_str() {
        "Backspace" => 0xff08,
        "Tab" => 0xff09,
        "Enter" => 0xff0d,
        "Pause" => 0xff13,
        "ScrollLock" => 0xff14,
        "Escape" => 0xff1b,
        "Home" => 0xff50,
        "ArrowLeft" => 0xff51,
        "ArrowUp" => 0xff52,
        "ArrowRight" => 0xff53,
        "ArrowDown" => 0xff54,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "End" => 0xff57,
        "PrintScreen" => 0xff61,
        "Insert" => 0xff63,
        "ContextMenu" => 0xff67,
        "NumLock" => 0xff7f,
        "F1" => 0xffbe,
        "F2" => 0xffbf,
        "F3" => 0xffc0,
        "F4" => 0xffc1,
        "F5" => 0xffc2,
        "F6" => 0xffc3,
        "F7" => 0xffc4,
        "F8" => 0xffc5,
        "F9" => 0xffc6,
        "F10" => 0xffc7,
        "F11" => 0xffc8,
        "F12" => 0xffc9,
        "Shift" => 0xffe1,
        "Ctrl" => 0xffe3,
        "CapsLock" => 0xffe5,
        "Alt" => 0xffe9,
        "Meta" => 0xffeb,
        "Delete" => 0xffff,
        "Space" => 0x0020,
        other => {
            let mut it = other.chars();
            let ch = it.next()?;
            if it.next().is_some() {
                return None;
            }
            let cp = ch as u32;
            if (0x20..=0x7e).contains(&cp) || (0xa0..=0xff).contains(&cp) {
                cp
            } else if (0x100..=0x10ffff).contains(&cp) {
                0x0100_0000 | cp
            } else {
                return None;
            }
        }
    };
    Some(sym)
}

/// Official `resolveChordToVncKeysyms` (`domain/remoteDesktopActionCodec.ts:534-547`).
pub fn resolve_chord_to_vnc_keysyms(key_spec: &str) -> Option<Vec<u32>> {
    let parsed = parse_key_chord(key_spec)?;
    let mut syms = Vec::with_capacity(parsed.modifiers.len() + 1);
    for m in parsed.modifiers {
        syms.push(resolve_key_to_vnc_keysym(m.display_label())?);
    }
    syms.push(resolve_key_to_vnc_keysym(&parsed.main_key)?);
    Some(syms)
}

/// Official `permilleToFramebufferCoord` (`domain/remoteDesktopActionCodec.ts:552-557`).
pub fn permille_to_framebuffer_coord(permille: f64, dimension: f64) -> u32 {
    if !dimension.is_finite() || dimension <= 0.0 {
        return 0;
    }
    let clamped = if permille.is_finite() {
        permille.clamp(0.0, 1000.0)
    } else {
        0.0
    };
    let max_index = (dimension.round() - 1.0).max(0.0);
    ((clamped / 1000.0) * max_index)
        .round()
        .clamp(0.0, max_index) as u32
}

pub(super) fn validate_permille(val: Option<&Value>, field: &str, idx: usize) -> Result<u32, String> {
    let n = val
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("Action #{}: \"{field}\" must be a finite number in 0..1000.", idx + 1))?;
    if !(0.0..=1000.0).contains(&n) {
        return Err(format!("Action #{}: \"{field}\" ({n}) must be between 0 and 1000.", idx + 1));
    }
    Ok(n.round() as u32)
}

pub(super) fn validate_single_action(raw: &Value, idx: usize) -> Result<RemoteDesktopAction, String> {
    let rec = raw
        .as_object()
        .ok_or_else(|| format!("Action #{} must be an object.", idx + 1))?;
    let ty = rec
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    match ty.as_str() {
        "click" => {
            let x = validate_permille(rec.get("x"), "x", idx)?;
            let y = validate_permille(rec.get("y"), "y", idx)?;
            let button = match rec.get("button") {
                None => RemoteDesktopMouseButton::Left,
                Some(v) => match v.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                    Some("left") => RemoteDesktopMouseButton::Left,
                    Some("right") => RemoteDesktopMouseButton::Right,
                    Some("middle") => RemoteDesktopMouseButton::Middle,
                    _ => return Err(format!("Action #{}: click \"button\" must be \"left\", \"right\", or \"middle\".", idx + 1)),
                },
            };
            let click_count = match rec.get("clickCount") {
                None => 1,
                Some(v) => match v.as_u64() {
                    Some(1) => 1,
                    Some(2) => 2,
                    Some(3) => 3,
                    _ => return Err(format!("Action #{}: click \"clickCount\" must be 1, 2, or 3.", idx + 1)),
                },
            };
            let modifiers = match rec.get("modifiers") {
                None => None,
                Some(Value::Array(arr)) => {
                    let mut set = BTreeSet::new();
                    for item in arr {
                        let s = item.as_str().ok_or_else(|| {
                            format!("Action #{}: each modifier must be a string (ctrl, alt, shift, meta).", idx + 1)
                        })?;
                        let m = modifier_alias(&s.trim().to_ascii_lowercase()).ok_or_else(|| {
                            format!("Action #{}: unsupported modifier \"{s}\".", idx + 1)
                        })?;
                        set.insert(m);
                    }
                    let list: Vec<_> = set.into_iter().collect();
                    (!list.is_empty()).then_some(list)
                }
                _ => return Err(format!("Action #{}: \"modifiers\" must be an array of ctrl/alt/shift/meta.", idx + 1)),
            };
            Ok(RemoteDesktopAction::Click {
                x,
                y,
                button,
                click_count,
                modifiers,
            })
        }
        "move" => Ok(RemoteDesktopAction::Move {
            x: validate_permille(rec.get("x"), "x", idx)?,
            y: validate_permille(rec.get("y"), "y", idx)?,
        }),
        "drag" => {
            let from_x = validate_permille(rec.get("fromX"), "fromX", idx)?;
            let from_y = validate_permille(rec.get("fromY"), "fromY", idx)?;
            let to_x = validate_permille(rec.get("toX"), "toX", idx)?;
            let to_y = validate_permille(rec.get("toY"), "toY", idx)?;
            let button = match rec.get("button") {
                None => RemoteDesktopDragButton::Left,
                Some(v) => match v.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
                    Some("left") => RemoteDesktopDragButton::Left,
                    Some("right") => RemoteDesktopDragButton::Right,
                    _ => return Err(format!("Action #{}: drag \"button\" must be \"left\" or \"right\".", idx + 1)),
                },
            };
            let steps = match rec.get("steps") {
                None => DEFAULT_REMOTE_DESKTOP_DRAG_STEPS,
                Some(v) => {
                    let n = v
                        .as_f64()
                        .filter(|n| n.is_finite() && *n > 0.0)
                        .ok_or_else(|| format!("Action #{}: drag \"steps\" must be a positive finite number.", idx + 1))?;
                    (n.round() as u32).clamp(MIN_REMOTE_DESKTOP_DRAG_STEPS, MAX_REMOTE_DESKTOP_DRAG_STEPS)
                }
            };
            Ok(RemoteDesktopAction::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                button,
                steps,
            })
        }
        "scroll" => {
            let x = validate_permille(rec.get("x"), "x", idx)?;
            let y = validate_permille(rec.get("y"), "y", idx)?;
            let dx = match rec.get("deltaX") {
                None => 0,
                Some(v) => {
                    let n = v
                        .as_f64()
                        .filter(|n| n.is_finite())
                        .ok_or_else(|| format!("Action #{}: scroll \"deltaX\" must be a finite number.", idx + 1))?;
                    (n.round() as i32).clamp(-MAX_REMOTE_DESKTOP_SCROLL_DELTA, MAX_REMOTE_DESKTOP_SCROLL_DELTA)
                }
            };
            let dy = match rec.get("deltaY") {
                None => 0,
                Some(v) => {
                    let n = v
                        .as_f64()
                        .filter(|n| n.is_finite())
                        .ok_or_else(|| format!("Action #{}: scroll \"deltaY\" must be a finite number.", idx + 1))?;
                    (n.round() as i32).clamp(-MAX_REMOTE_DESKTOP_SCROLL_DELTA, MAX_REMOTE_DESKTOP_SCROLL_DELTA)
                }
            };
            if dx == 0 && dy == 0 {
                return Err(format!("Action #{}: scroll requires a non-zero \"deltaX\" or \"deltaY\".", idx + 1));
            }
            Ok(RemoteDesktopAction::Scroll {
                x,
                y,
                delta_x: dx,
                delta_y: dy,
            })
        }
        "type" => {
            let text = rec
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Action #{}: type \"text\" must be a non-empty string.", idx + 1))?;
            // Electron validates JavaScript string.length, measured in UTF-16 units.
            if text.encode_utf16().count() > MAX_REMOTE_DESKTOP_TYPE_TEXT_LENGTH {
                return Err(format!(
                    "Action #{}: type \"text\" exceeds maximum length of {MAX_REMOTE_DESKTOP_TYPE_TEXT_LENGTH} characters.",
                    idx + 1
                ));
            }
            Ok(RemoteDesktopAction::Type {
                text: text.to_owned(),
            })
        }
        "key" => {
            let key = rec
                .get("key")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Action #{}: key \"key\" must be a non-empty string.", idx + 1))?;
            let parsed = parse_key_chord(key)
                .ok_or_else(|| format!("Action #{}: unrecognized key or chord \"{key}\".", idx + 1))?;
            Ok(RemoteDesktopAction::Key {
                key: format_parsed_key_chord(&parsed),
            })
        }
        "wait" => {
            let n = rec
                .get("ms")
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| format!("Action #{}: wait \"ms\" must be a non-negative finite number.", idx + 1))?;
            let ms = (n.round() as u32).clamp(MIN_REMOTE_DESKTOP_WAIT_MS, MAX_REMOTE_DESKTOP_WAIT_MS);
            Ok(RemoteDesktopAction::Wait { ms })
        }
        other => Err(format!(
            "Action #{}: unsupported action type \"{other}\". Allowed types: click, move, drag, scroll, type, key, wait.",
            idx + 1
        )),
    }
}

