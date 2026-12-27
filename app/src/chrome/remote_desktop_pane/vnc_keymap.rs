pub const XK_BACKSPACE: u32 = 0xff08;
pub const XK_TAB: u32 = 0xff09;
pub const XK_RETURN: u32 = 0xff0d;
pub const XK_PAUSE: u32 = 0xff13;
pub const XK_SCROLL_LOCK: u32 = 0xff14;
pub const XK_ESCAPE: u32 = 0xff1b;
pub const XK_HOME: u32 = 0xff50;
pub const XK_LEFT: u32 = 0xff51;
pub const XK_UP: u32 = 0xff52;
pub const XK_RIGHT: u32 = 0xff53;
pub const XK_DOWN: u32 = 0xff54;
pub const XK_PAGE_UP: u32 = 0xff55;
pub const XK_PAGE_DOWN: u32 = 0xff56;
pub const XK_END: u32 = 0xff57;
pub const XK_PRINT: u32 = 0xff61;
pub const XK_INSERT: u32 = 0xff63;
pub const XK_MENU: u32 = 0xff67;
pub const XK_NUM_LOCK: u32 = 0xff7f;
pub const XK_KP_ENTER: u32 = 0xff8d;
pub const XK_KP_MULTIPLY: u32 = 0xffaa;
pub const XK_KP_ADD: u32 = 0xffab;
pub const XK_KP_SUBTRACT: u32 = 0xffad;
pub const XK_KP_DECIMAL: u32 = 0xffae;
pub const XK_KP_DIVIDE: u32 = 0xffaf;
pub const XK_KP_0: u32 = 0xffb0;
pub const XK_KP_1: u32 = 0xffb1;
pub const XK_KP_2: u32 = 0xffb2;
pub const XK_KP_3: u32 = 0xffb3;
pub const XK_KP_4: u32 = 0xffb4;
pub const XK_KP_5: u32 = 0xffb5;
pub const XK_KP_6: u32 = 0xffb6;
pub const XK_KP_7: u32 = 0xffb7;
pub const XK_KP_8: u32 = 0xffb8;
pub const XK_KP_9: u32 = 0xffb9;
pub const XK_F1: u32 = 0xffbe;
pub const XK_F2: u32 = 0xffbf;
pub const XK_F3: u32 = 0xffc0;
pub const XK_F4: u32 = 0xffc1;
pub const XK_F5: u32 = 0xffc2;
pub const XK_F6: u32 = 0xffc3;
pub const XK_F7: u32 = 0xffc4;
pub const XK_F8: u32 = 0xffc5;
pub const XK_F9: u32 = 0xffc6;
pub const XK_F10: u32 = 0xffc7;
pub const XK_F11: u32 = 0xffc8;
pub const XK_F12: u32 = 0xffc9;
pub const XK_SHIFT_L: u32 = 0xffe1;
pub const XK_SHIFT_R: u32 = 0xffe2;
pub const XK_CONTROL_L: u32 = 0xffe3;
pub const XK_CONTROL_R: u32 = 0xffe4;
pub const XK_CAPS_LOCK: u32 = 0xffe5;
pub const XK_META_L: u32 = 0xffe7;
pub const XK_META_R: u32 = 0xffe8;
pub const XK_ALT_L: u32 = 0xffe9;
pub const XK_ALT_R: u32 = 0xffea;
pub const XK_SUPER_L: u32 = 0xffeb;
pub const XK_SUPER_R: u32 = 0xffec;
pub const XK_ISO_LEVEL3_SHIFT: u32 = 0xfe03;
pub const XK_DELETE: u32 = 0xffff;
pub const XK_SPACE: u32 = 0x0020;

/// All 18 official remote desktop special key chords (`vncKeymap.ts:379-397`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteDesktopSpecialKeyId {
    CtrlAltDel,
    Win,
    WinR,
    WinD,
    WinL,
    WinE,
    AltTab,
    AltF4,
    CtrlShiftEsc,
    PrintScreen,
    CmdSpace,
    CtrlAltF1,
    CtrlAltF2,
    CtrlAltF3,
    CtrlAltF4,
    CtrlAltF5,
    CtrlAltF6,
    CtrlAltF7,
}

impl RemoteDesktopSpecialKeyId {
    pub const RDP_MENU: [Self; 10] = [
        Self::CtrlAltDel,
        Self::Win,
        Self::WinR,
        Self::WinE,
        Self::WinD,
        Self::WinL,
        Self::AltTab,
        Self::AltF4,
        Self::CtrlShiftEsc,
        Self::PrintScreen,
    ];

    pub const VNC_MENU: [Self; 6] = [
        Self::CtrlAltDel,
        Self::Win,
        Self::AltTab,
        Self::AltF4,
        Self::CmdSpace,
        Self::PrintScreen,
    ];

    pub const LINUX_TTY: [Self; 7] = [
        Self::CtrlAltF1,
        Self::CtrlAltF2,
        Self::CtrlAltF3,
        Self::CtrlAltF4,
        Self::CtrlAltF5,
        Self::CtrlAltF6,
        Self::CtrlAltF7,
    ];

    pub const fn id_str(self) -> &'static str {
        match self {
            Self::CtrlAltDel => "ctrl-alt-del",
            Self::Win => "win",
            Self::WinR => "win-r",
            Self::WinD => "win-d",
            Self::WinL => "win-l",
            Self::WinE => "win-e",
            Self::AltTab => "alt-tab",
            Self::AltF4 => "alt-f4",
            Self::CtrlShiftEsc => "ctrl-shift-esc",
            Self::PrintScreen => "print-screen",
            Self::CmdSpace => "cmd-space",
            Self::CtrlAltF1 => "ctrl-alt-f1",
            Self::CtrlAltF2 => "ctrl-alt-f2",
            Self::CtrlAltF3 => "ctrl-alt-f3",
            Self::CtrlAltF4 => "ctrl-alt-f4",
            Self::CtrlAltF5 => "ctrl-alt-f5",
            Self::CtrlAltF6 => "ctrl-alt-f6",
            Self::CtrlAltF7 => "ctrl-alt-f7",
        }
    }

    pub const fn label(self, is_rdp: bool) -> &'static str {
        match self {
            Self::CtrlAltDel => "Ctrl + Alt + Del",
            Self::Win => {
                if is_rdp {
                    "Win"
                } else {
                    "Super / Win"
                }
            }
            Self::WinR => "Win + R",
            Self::WinE => "Win + E",
            Self::WinD => "Win + D",
            Self::WinL => "Win + L",
            Self::AltTab => "Alt + Tab",
            Self::AltF4 => "Alt + F4",
            Self::CtrlShiftEsc => "Ctrl + Shift + Esc",
            Self::PrintScreen => "PrintScreen",
            Self::CmdSpace => "Cmd + Space",
            Self::CtrlAltF1 => "Ctrl + Alt + F1",
            Self::CtrlAltF2 => "Ctrl + Alt + F2",
            Self::CtrlAltF3 => "Ctrl + Alt + F3",
            Self::CtrlAltF4 => "Ctrl + Alt + F4",
            Self::CtrlAltF5 => "Ctrl + Alt + F5",
            Self::CtrlAltF6 => "Ctrl + Alt + F6",
            Self::CtrlAltF7 => "Ctrl + Alt + F7",
        }
    }

    pub const fn hint(self) -> Option<&'static str> {
        match self {
            Self::CtrlAltDel => Some("Security"),
            Self::Win => Some("Start"),
            Self::WinR => Some("Run"),
            Self::WinE => Some("Explorer"),
            Self::WinD => Some("Desktop"),
            Self::WinL => Some("Lock"),
            Self::AltTab => Some("Switch"),
            Self::AltF4 => Some("Close"),
            Self::CtrlShiftEsc => Some("Task Mgr"),
            Self::CmdSpace => Some("Spotlight"),
            _ => None,
        }
    }
}

/// Convert a single Unicode character into an X11 Keysym (`vncKeymap.ts:300-312`).
pub fn unicode_char_to_vnc_keysym(ch: char) -> Option<u32> {
    if ch == '\n' || ch == '\r' {
        return Some(XK_RETURN);
    }
    if ch == '\t' {
        return Some(XK_TAB);
    }
    let cp = ch as u32;
    if (0x20..=0x7e).contains(&cp) || (0xa0..=0xff).contains(&cp) {
        return Some(cp);
    }
    if cp > 0xff && cp <= 0x10ffff {
        return Some(0x0100_0000 | cp);
    }
    None
}

fn dom_code_to_special_keysym(code: &str) -> Option<u32> {
    match code {
        "Backspace" => Some(XK_BACKSPACE),
        "Tab" => Some(XK_TAB),
        "Enter" => Some(XK_RETURN),
        "Escape" => Some(XK_ESCAPE),
        "Pause" => Some(XK_PAUSE),
        "ScrollLock" => Some(XK_SCROLL_LOCK),
        "PrintScreen" => Some(XK_PRINT),
        "Insert" => Some(XK_INSERT),
        "Delete" => Some(XK_DELETE),
        "Home" => Some(XK_HOME),
        "End" => Some(XK_END),
        "PageUp" => Some(XK_PAGE_UP),
        "PageDown" => Some(XK_PAGE_DOWN),
        "ArrowLeft" => Some(XK_LEFT),
        "ArrowUp" => Some(XK_UP),
        "ArrowRight" => Some(XK_RIGHT),
        "ArrowDown" => Some(XK_DOWN),
        "ContextMenu" => Some(XK_MENU),
        "NumLock" => Some(XK_NUM_LOCK),
        "CapsLock" => Some(XK_CAPS_LOCK),
        "ShiftLeft" => Some(XK_SHIFT_L),
        "ShiftRight" => Some(XK_SHIFT_R),
        "ControlLeft" => Some(XK_CONTROL_L),
        "ControlRight" => Some(XK_CONTROL_R),
        "AltLeft" => Some(XK_ALT_L),
        "AltRight" => Some(XK_ALT_R),
        "MetaLeft" | "OSLeft" => Some(XK_SUPER_L),
        "MetaRight" | "OSRight" => Some(XK_SUPER_R),
        "NumpadEnter" => Some(XK_KP_ENTER),
        "NumpadAdd" => Some(XK_KP_ADD),
        "NumpadSubtract" => Some(XK_KP_SUBTRACT),
        "NumpadMultiply" => Some(XK_KP_MULTIPLY),
        "NumpadDivide" => Some(XK_KP_DIVIDE),
        "NumpadDecimal" => Some(XK_KP_DECIMAL),
        "Numpad0" => Some(XK_KP_0),
        "Numpad1" => Some(XK_KP_1),
        "Numpad2" => Some(XK_KP_2),
        "Numpad3" => Some(XK_KP_3),
        "Numpad4" => Some(XK_KP_4),
        "Numpad5" => Some(XK_KP_5),
        "Numpad6" => Some(XK_KP_6),
        "Numpad7" => Some(XK_KP_7),
        "Numpad8" => Some(XK_KP_8),
        "Numpad9" => Some(XK_KP_9),
        "F1" => Some(XK_F1),
        "F2" => Some(XK_F2),
        "F3" => Some(XK_F3),
        "F4" => Some(XK_F4),
        "F5" => Some(XK_F5),
        "F6" => Some(XK_F6),
        "F7" => Some(XK_F7),
        "F8" => Some(XK_F8),
        "F9" => Some(XK_F9),
        "F10" => Some(XK_F10),
        "F11" => Some(XK_F11),
        "F12" => Some(XK_F12),
        _ => None,
    }
}

fn dom_key_to_keysym(key: &str) -> Option<u32> {
    match key {
        "Backspace" => Some(XK_BACKSPACE),
        "Tab" => Some(XK_TAB),
        "Enter" => Some(XK_RETURN),
        "Escape" => Some(XK_ESCAPE),
        "Pause" => Some(XK_PAUSE),
        "ScrollLock" => Some(XK_SCROLL_LOCK),
        "PrintScreen" => Some(XK_PRINT),
        "Insert" => Some(XK_INSERT),
        "Delete" => Some(XK_DELETE),
        "Home" => Some(XK_HOME),
        "End" => Some(XK_END),
        "PageUp" => Some(XK_PAGE_UP),
        "PageDown" => Some(XK_PAGE_DOWN),
        "ArrowLeft" => Some(XK_LEFT),
        "ArrowUp" => Some(XK_UP),
        "ArrowRight" => Some(XK_RIGHT),
        "ArrowDown" => Some(XK_DOWN),
        "ContextMenu" => Some(XK_MENU),
        "NumLock" => Some(XK_NUM_LOCK),
        "CapsLock" => Some(XK_CAPS_LOCK),
        "Shift" => Some(XK_SHIFT_L),
        "Control" => Some(XK_CONTROL_L),
        "Alt" => Some(XK_ALT_L),
        "AltGraph" => Some(XK_ISO_LEVEL3_SHIFT),
        "Meta" | "OS" => Some(XK_SUPER_L),
        "F1" => Some(XK_F1),
        "F2" => Some(XK_F2),
        "F3" => Some(XK_F3),
        "F4" => Some(XK_F4),
        "F5" => Some(XK_F5),
        "F6" => Some(XK_F6),
        "F7" => Some(XK_F7),
        "F8" => Some(XK_F8),
        "F9" => Some(XK_F9),
        "F10" => Some(XK_F10),
        "F11" => Some(XK_F11),
        "F12" => Some(XK_F12),
        _ => None,
    }
}

/// Map a DOM-like KeyboardEvent `(key, code, location)` to an X11 Keysym (`vncKeymap.ts:318-351`).
pub fn dom_event_to_vnc_keysym(
    key: &str,
    code: Option<&str>,
    location: Option<u8>,
) -> Option<u32> {
    if key.is_empty() || matches!(key, "Unidentified" | "Process" | "Dead") {
        return None;
    }
    if let Some(c) = code {
        if let Some(sym) = dom_code_to_special_keysym(c) {
            if !c.starts_with("Numpad") || key.chars().count() == 1 || key == "Enter" {
                return Some(sym);
            }
        }
    }
    if location == Some(2) {
        match key {
            "Shift" => return Some(XK_SHIFT_R),
            "Control" => return Some(XK_CONTROL_R),
            "Alt" => return Some(XK_ALT_R),
            "Meta" | "OS" => return Some(XK_SUPER_R),
            _ => {}
        }
    }
    if let Some(sym) = dom_key_to_keysym(key) {
        return Some(sym);
    }
    let mut chars = key.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        return unicode_char_to_vnc_keysym(ch);
    }
    None
}

// The key name may itself be shifted when GPUI cannot supply a physical code.
const PLAIN: &[u8; 21] = b"1234567890-=[]\\;',./`";
const SHIFTED: &[u8; 21] = b"!@#$%^&*()_+{}|:\"<>?~";

pub(super) fn key_identity(key: &str) -> String {
    if key.len() == 1 {
        if let Some(i) = SHIFTED.iter().position(|&c| c == key.as_bytes()[0]) {
            return char::from(PLAIN[i]).to_string();
        }
    }
    key.to_ascii_lowercase()
}

/// Map a GPUI `Keystroke` (`key` + optional `key_char` + `modifiers.shift`) to an X11 Keysym.
pub fn gpui_keystroke_to_vnc_keysym(
    key: &str,
    key_char: Option<&str>,
    shift: bool,
) -> Option<u32> {
    match key.to_ascii_lowercase().as_str() {
        "backspace" => return Some(XK_BACKSPACE),
        "tab" => return Some(XK_TAB),
        "enter" | "return" => return Some(XK_RETURN),
        "escape" => return Some(XK_ESCAPE),
        "pause" => return Some(XK_PAUSE),
        "scrolllock" => return Some(XK_SCROLL_LOCK),
        "printscreen" | "print" => return Some(XK_PRINT),
        "insert" => return Some(XK_INSERT),
        "delete" => return Some(XK_DELETE),
        "home" => return Some(XK_HOME),
        "end" => return Some(XK_END),
        "pageup" => return Some(XK_PAGE_UP),
        "pagedown" => return Some(XK_PAGE_DOWN),
        "left" | "arrowleft" => return Some(XK_LEFT),
        "up" | "arrowup" => return Some(XK_UP),
        "right" | "arrowright" => return Some(XK_RIGHT),
        "down" | "arrowdown" => return Some(XK_DOWN),
        "contextmenu" | "menu" => return Some(XK_MENU),
        "numlock" => return Some(XK_NUM_LOCK),
        "capslock" => return Some(XK_CAPS_LOCK),
        "space" => return Some(XK_SPACE),
        "f1" => return Some(XK_F1),
        "f2" => return Some(XK_F2),
        "f3" => return Some(XK_F3),
        "f4" => return Some(XK_F4),
        "f5" => return Some(XK_F5),
        "f6" => return Some(XK_F6),
        "f7" => return Some(XK_F7),
        "f8" => return Some(XK_F8),
        "f9" => return Some(XK_F9),
        "f10" => return Some(XK_F10),
        "f11" => return Some(XK_F11),
        "f12" => return Some(XK_F12),
        "shift" => return Some(XK_SHIFT_L),
        "control" | "ctrl" => return Some(XK_CONTROL_L),
        "alt" | "option" => return Some(XK_ALT_L),
        "meta" | "super" | "cmd" | "command" => return Some(XK_SUPER_L),
        _ => {}
    }

    if let Some(kc) = key_char {
        let mut chars = kc.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            if let Some(sym) = unicode_char_to_vnc_keysym(ch) {
                return Some(sym);
            }
        }
    }

    let mut chars = key.chars();
    if let (Some(mut ch), None) = (chars.next(), chars.next()) {
        if shift && ch.is_ascii() {
            ch = PLAIN.iter().position(|&c| c == ch as u8)
                .map_or_else(|| ch.to_ascii_uppercase(), |i| char::from(SHIFTED[i]));
        }
        return unicode_char_to_vnc_keysym(ch);
    }
    None
}

/// Map DOM `KeyboardEvent.code` to QEMU RFB Extended Key Event XT scancode (`vncKeymap.ts:179-287`).
pub fn dom_code_to_qemu_keycode(code: &str) -> Option<u16> {
    let sc = super::rdp_scancode::dom_code_to_rdp_scancode(code)?;
    if sc == super::rdp_scancode::PAUSE {
        return None;
    }
    if (sc & 0xff00) == 0xe000 {
        let low = sc & 0x00ff;
        match low {
            0x1c | 0x1d | 0x35 | 0x37 | 0x38 | 0x47 | 0x48 | 0x49 | 0x4b | 0x4d | 0x4f
            | 0x50 | 0x51 | 0x52 | 0x53 | 0x5b | 0x5c | 0x5d => Some(0x80 | low),
            _ => None,
        }
    } else if sc <= 0x58 {
        Some(sc)
    } else {
        None
    }
}

/// Convert arbitrary clipboard/IME text into X11 keysyms (`vncKeymap.ts:366-377`).
pub fn text_to_vnc_keysym_sequence(text: &str) -> Vec<u32> {
    if text.is_empty() {
        return Vec::new();
    }
    let normalized = text.replace("\r\n", "\n");
    normalized
        .chars()
        .filter_map(unicode_char_to_vnc_keysym)
        .collect()
}

/// Official `VNC_SPECIAL_CHORDS` lookup.
pub fn vnc_special_chord(id: RemoteDesktopSpecialKeyId) -> &'static [u32] {
    match id {
        RemoteDesktopSpecialKeyId::CtrlAltDel => &[XK_CONTROL_L, XK_ALT_L, XK_DELETE],
        RemoteDesktopSpecialKeyId::Win => &[XK_SUPER_L],
        RemoteDesktopSpecialKeyId::WinR => &[XK_SUPER_L, 0x0072],
        RemoteDesktopSpecialKeyId::WinD => &[XK_SUPER_L, 0x0064],
        RemoteDesktopSpecialKeyId::WinL => &[XK_SUPER_L, 0x006c],
        RemoteDesktopSpecialKeyId::WinE => &[XK_SUPER_L, 0x0065],
        RemoteDesktopSpecialKeyId::AltTab => &[XK_ALT_L, XK_TAB],
        RemoteDesktopSpecialKeyId::AltF4 => &[XK_ALT_L, XK_F4],
        RemoteDesktopSpecialKeyId::CtrlShiftEsc => &[XK_CONTROL_L, XK_SHIFT_L, XK_ESCAPE],
        RemoteDesktopSpecialKeyId::PrintScreen => &[XK_PRINT],
        RemoteDesktopSpecialKeyId::CmdSpace => &[XK_SUPER_L, XK_SPACE],
        RemoteDesktopSpecialKeyId::CtrlAltF1 => &[XK_CONTROL_L, XK_ALT_L, XK_F1],
        RemoteDesktopSpecialKeyId::CtrlAltF2 => &[XK_CONTROL_L, XK_ALT_L, XK_F2],
        RemoteDesktopSpecialKeyId::CtrlAltF3 => &[XK_CONTROL_L, XK_ALT_L, XK_F3],
        RemoteDesktopSpecialKeyId::CtrlAltF4 => &[XK_CONTROL_L, XK_ALT_L, XK_F4],
        RemoteDesktopSpecialKeyId::CtrlAltF5 => &[XK_CONTROL_L, XK_ALT_L, XK_F5],
        RemoteDesktopSpecialKeyId::CtrlAltF6 => &[XK_CONTROL_L, XK_ALT_L, XK_F6],
        RemoteDesktopSpecialKeyId::CtrlAltF7 => &[XK_CONTROL_L, XK_ALT_L, XK_F7],
    }
}

/// Expand a chord into ordered `(keysym, pressed)` press-then-reverse-release events.
pub fn chord_to_key_events(chord: &[u32]) -> Vec<(u32, bool)> {
    let mut out = Vec::with_capacity(chord.len() * 2);
    for &sym in chord {
        out.push((sym, true));
    }
    for &sym in chord.iter().rev() {
        out.push((sym, false));
    }
    out
}
