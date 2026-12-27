use super::{Bytes, Modifiers};

/// Mouse button code for SGR/X10 terminal mouse reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// Encode mouse press/release/motion into SGR 1006 or legacy X10 bytes (#4066).
pub fn encode_mouse_event(
    button: TermMouseButton,
    pressed: bool,
    col: usize,
    row: usize,
    mods: Modifiers,
    sgr_mode: bool,
) -> Bytes {
    let encoding = if sgr_mode {
        MouseEncoding::Sgr
    } else {
        MouseEncoding::Legacy
    };
    encoding.button(button, pressed, col, row, mods)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseEncoding {
    Legacy,
    Sgr,
    Pixels,
}

impl MouseEncoding {
    pub(crate) fn button(
        self,
        button: TermMouseButton,
        pressed: bool,
        col: usize,
        row: usize,
        mods: Modifiers,
    ) -> Bytes {
        let code = if !pressed && self == Self::Legacy {
            3
        } else {
            mouse_button_code(button)
        };
        self.encode(code, !pressed, col, row, mods)
    }
}

fn mouse_button_code(button: TermMouseButton) -> u8 {
    match button {
        TermMouseButton::Left => 0,
        TermMouseButton::Middle => 1,
        TermMouseButton::Right => 2,
        TermMouseButton::WheelUp => 64,
        TermMouseButton::WheelDown => 65,
    }
}

impl MouseEncoding {
    pub(crate) fn motion(
        self,
        button: Option<TermMouseButton>,
        col: usize,
        row: usize,
        mods: Modifiers,
    ) -> Bytes {
        self.encode(
            32 | button.map_or(3, mouse_button_code),
            false,
            col,
            row,
            mods,
        )
    }

    fn encode(self, mut cb: u8, release: bool, col: usize, row: usize, mods: Modifiers) -> Bytes {
        if mods.shift {
            cb |= 4;
        }
        if mods.alt {
            cb |= 8;
        }
        if mods.control {
            cb |= 16;
        }

        // xterm SGR_PIXELS uses zero-based CSS pixels, unlike its 1-based grid reports.
        let offset = usize::from(self != Self::Pixels);
        let cx = col + offset;
        let cy = row + offset;
        if self != Self::Legacy {
            let suffix = if release { 'm' } else { 'M' };
            Bytes::from(format!("\x1b[<{cb};{cx};{cy}{suffix}").into_bytes())
        } else {
            if cx > 223 || cy > 223 {
                return Bytes::new();
            }
            let b_byte = cb + 32;
            let x_byte = cx as u8 + 32;
            let y_byte = cy as u8 + 32;
            Bytes::from(vec![0x1b, b'[', b'M', b_byte, x_byte, y_byte])
        }
    }
}
