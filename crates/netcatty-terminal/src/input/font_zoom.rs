//! User-configured terminal font gestures. Zoom is applied by the owning shell
//! because local, saved, temporary, and split hosts persist it differently.
use gpui_kit::{Global, Keystroke, Modifiers};
use netcatty_domain::appearance::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    Increase,
    Decrease,
    Reset,
}
impl Zoom {
    pub fn apply(self, current: f32) -> f32 {
        match self {
            Self::Increase => (current + 1.).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            Self::Decrease => (current - 1.).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            Self::Reset => DEFAULT_FONT_SIZE,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bindings {
    pub mac_wheel: bool,
    pub disabled: bool,
    pub keys: Vec<(Keystroke, Zoom)>,
    pub application_keys: Vec<(Keystroke, &'static str)>,
    pub menu_scheme: netcatty_ui::prelude::NcHotkeyScheme,
    pub menu_chords: Vec<netcatty_ui::prelude::NcMenuKeyBinding>,
}
impl Global for Bindings {}
impl Bindings {
    pub fn is_canvas_action(action: Option<&str>) -> bool {
        matches!(action, Some("copy" | "paste" | "paste-selection" | "select-all" | "clear-buffer" | "search-terminal"))
    }

    pub fn menu_shortcut(&self, id: &str) -> Option<String> {
        netcatty_ui::prelude::get_menu_shortcut(id, self.menu_scheme, &self.menu_chords)
    }

    /// Try the browser's printable key first. Retain GPUI-native defaults
    /// (notably ⌘ + Shift + [ and ]) when no symbolic chord is assigned.
    pub fn event_chord<'a>(&self, key: &'a Keystroke, shift: bool) -> std::borrow::Cow<'a, Keystroke> {
        let candidate = super::shortcut_chord::shortcut_event(key, shift);
        if matches!(candidate, std::borrow::Cow::Owned(_))
            && self.application_action(&candidate).is_none() && self.key(&candidate).is_none()
        {
            return std::borrow::Cow::Borrowed(key);
        }
        candidate
    }

    pub fn application_action(&self, key: &Keystroke) -> Option<&'static str> {
        self.matching_application_actions(key).next()
    }

    pub fn matching_application_actions<'a>(&'a self, key: &'a Keystroke) -> impl Iterator<Item = &'static str> + 'a {
        self.application_keys.iter().filter_map(move |(binding, action)| {
            (binding.modifiers == key.modifiers && super::shortcut_chord::same_key(&binding.key, &key.key))
                .then_some(*action)
        })
    }

    /// Like `application_action`, but matches chords with a special suffix
    /// (`move-focus` is bound to `arrows`).
    pub fn application_action_for_chord(&self, key: &Keystroke) -> Option<&'static str> {
        self.application_keys.iter().find_map(|(binding, action)| {
            crate::input::shortcut_chord::matches_chord(binding, key).then_some(*action)
        })
    }

    pub fn key(&self, key: &Keystroke) -> Option<Zoom> {
        if self.disabled {
            return None;
        }
        self.keys
            .iter()
            .find(|(binding, _)| super::shortcut_chord::matches_chord(binding, key))
            .map(|(_, zoom)| *zoom)
    }
    pub(crate) fn wheel(&self, modifiers: Modifiers, up: f32) -> Option<Zoom> {
        let zoom = if self.mac_wheel {
            modifiers.platform && !modifiers.control
        } else {
            modifiers.control && !modifiers.platform
        };
        if self.disabled || !zoom || up == 0. {
            return None;
        }
        Some(if up > 0. {
            Zoom::Increase
        } else {
            Zoom::Decrease
        })
    }
}
