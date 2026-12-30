use crate::chrome::settings::HotkeyScheme;
use gpui_kit::gpui::{App, Global, Keystroke, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberShortcuts {
    primary: Option<(bool, bool, bool, bool)>,
    secondary: u16,
    badges: bool,
}

impl Global for NumberShortcuts {}

impl NumberShortcuts {
    // The settings resolver already removed defaults claimed by another action.
    // A surviving secondary chord must never become the primary badge trigger.
    pub fn publish<'a>(
        scheme: HotkeyScheme,
        badges: bool,
        bindings: impl Iterator<Item = (bool, &'a str)>,
        cx: &mut App,
    ) {
        let mut next = Self { primary: None, secondary: 0, badges };
        for (primary, label) in bindings {
            let Some(mask) = Self::parse(scheme, label) else { continue };
            if primary {
                next.primary = Some(mask);
            } else {
                next.secondary |= Self::bit(mask);
            }
        }
        if cx.try_global::<Self>() != Some(&next) {
            cx.set_global(next);
            cx.refresh_windows();
        }
    }

    fn parse(scheme: HotkeyScheme, chord: &str) -> Option<(bool, bool, bool, bool)> {
        let mods = chord
            .trim()
            .strip_suffix("[1...9]")?
            .trim_end()
            .trim_end_matches('+')
            .trim();
        if mods.is_empty() {
            return None;
        }
        let mut mask = (false, false, false, false);
        for token in mods.split('+').map(str::trim) {
            match (scheme, token) {
                (HotkeyScheme::Mac, "⌘") | (HotkeyScheme::Pc, "Win") => mask.0 = true,
                (HotkeyScheme::Mac, "⌃") | (HotkeyScheme::Pc, "Ctrl") => mask.1 = true,
                (HotkeyScheme::Mac, "⌥") | (HotkeyScheme::Pc, "Alt") => mask.2 = true,
                (HotkeyScheme::Mac | HotkeyScheme::Pc, "Shift") => mask.3 = true,
                _ => return None,
            }
        }
        Some(mask)
    }

    // There are only 16 possible modifier combinations. Track all extra
    // chords without retaining the settings map on every window.
    fn bit((platform, control, alt, shift): (bool, bool, bool, bool)) -> u16 {
        1 << ((platform as u8) << 3 | (control as u8) << 2 | (alt as u8) << 1 | shift as u8)
    }

    pub fn slot(self, key: &Keystroke) -> Option<usize> {
        let (digit, mods) = netcatty_terminal::input::shortcut_chord::shortcut_digit(key)?;
        let mask = (mods.platform, mods.control, mods.alt, mods.shift);
        (self.primary == Some(mask) || self.secondary & Self::bit(mask) != 0).then_some(digit)
    }

    pub fn show_badges(self, mods: Modifiers) -> bool {
        // Electron TopTabs receives the first switchToTab binding exclusively.
        self.badges && self.primary == Some((mods.platform, mods.control, mods.alt, mods.shift))
    }
}
