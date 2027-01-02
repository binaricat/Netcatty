//! File pane commands share the bindings shown in Settings.
use super::interactions::SftpShortcutCommand as Command;
use crate::chrome::settings::{resolve_shortcuts, sftp_shortcut_defaults, HotkeyScheme};
use gpui_kit::{App, Global, Keystroke};
use netcatty_domain::models::AppSettings;
use netcatty_terminal::input::shortcut_chord::matches_chord;
use netcatty_ui::prelude::{resolve_bound_menu_shortcut, NcHotkeyScheme, NcMenuKeyBinding};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FileShortcuts {
    menu_scheme: NcHotkeyScheme,
    menu_chords: Vec<NcMenuKeyBinding>,
    chords: Vec<(Keystroke, Command)>,
}

impl Global for FileShortcuts {}

/// Search shares the app shortcut set, including customized primary and secondary chords.
pub(super) fn command_for_event(key: &Keystroke, cx: &App) -> Option<Command> {
    let files = cx.try_global::<FileShortcuts>()?;
    if files.menu_scheme != NcHotkeyScheme::Disabled
        && cx
            .try_global::<netcatty_terminal::input::font_zoom::Bindings>()
            .is_some_and(|bindings| {
                bindings
                    .matching_application_actions(key)
                    .any(|id| id == "search-terminal")
            })
    {
        return Some(Command::FocusFilter);
    }
    files.match_event(key)
}

pub(crate) fn matches_file_shortcut(key: &Keystroke, cx: &App) -> bool {
    cx.try_global::<FileShortcuts>()
        .and_then(|files| files.match_event(key))
        .is_some()
}

pub(super) fn is_native_paste(key: &Keystroke) -> bool {
    key.key.eq_ignore_ascii_case("v")
        && (key.modifiers.platform ^ key.modifiers.control)
        && !key.modifiers.alt
        && !key.modifiers.shift
        && !key.modifiers.function
}

impl FileShortcuts {
    fn for_settings(settings: Option<&AppSettings>) -> Self {
        let scheme = HotkeyScheme::from_id(
            settings
                .and_then(|s| s.extras.get("hotkeyScheme"))
                .and_then(|v| v.as_str())
                .unwrap_or_default(),
        );
        let menu_scheme = match scheme {
            HotkeyScheme::Mac => NcHotkeyScheme::Mac,
            HotkeyScheme::Pc => NcHotkeyScheme::Pc,
            HotkeyScheme::Disabled => NcHotkeyScheme::Disabled,
        };
        let mut menu_chords = Vec::new();
        let mut chords = Vec::new();
        for shortcut in resolve_shortcuts(settings, scheme, sftp_shortcut_defaults()) {
            // Electron formats the first unshadowed label in the selected
            // scheme, including extras when the primary has been removed.
            if !shortcut.shadowed {
                menu_chords.push(NcMenuKeyBinding::new(
                    shortcut.id,
                    shortcut.label,
                    shortcut.label,
                ));
            }
            let Some(key) = shortcut.key else { continue };
            let command = match shortcut.id {
                "sftp-copy" => Command::Copy,
                "sftp-cut" => Command::Cut,
                "sftp-paste" => Command::Paste,
                "sftp-select-all" => Command::SelectAll,
                "sftp-rename" => Command::Rename,
                "sftp-delete" => Command::Delete,
                "sftp-refresh" => Command::Refresh,
                "sftp-new-folder" => Command::NewFolder,
                "sftp-open" => Command::Open,
                "sftp-go-parent" => Command::GoParent,
                "sftp-navigate-to" => Command::EnterSelectedDirectory,
                _ => continue,
            };
            chords.push((key, command));
        }
        Self {
            menu_scheme,
            menu_chords,
            chords,
        }
    }
    pub(crate) fn publish(settings: Option<&AppSettings>, cx: &mut App) {
        let shortcuts = Self::for_settings(settings);
        if cx.try_global::<Self>() != Some(&shortcuts) {
            cx.set_global(shortcuts);
            cx.refresh_windows();
        }
    }
    pub(super) fn menu_shortcut(&self, id: &str) -> Option<String> {
        resolve_bound_menu_shortcut(
            id,
            self.menu_scheme,
            &self.menu_chords,
            (id == "sftp-open").then_some("Enter"),
        )
    }

    pub(super) fn match_event(&self, key: &Keystroke) -> Option<Command> {
        if !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
            && !key.modifiers.function
        {
            match key.key.as_str() {
                "up" => {
                    return Some(Command::MoveSelectionUp {
                        extend: key.modifiers.shift,
                    })
                }
                "down" => {
                    return Some(Command::MoveSelectionDown {
                        extend: key.modifiers.shift,
                    })
                }
                "enter" if self.menu_scheme == NcHotkeyScheme::Disabled && !key.modifiers.shift => {
                    return Some(Command::Open)
                }
                "backspace"
                    if self.menu_scheme == NcHotkeyScheme::Disabled && !key.modifiers.shift =>
                {
                    return Some(Command::GoParent)
                }
                _ => {}
            }
        }
        if self.menu_scheme == NcHotkeyScheme::Disabled {
            return None;
        }
        self.chords
            .iter()
            .find(|(k, _)| matches_chord(k, key))
            .map(|(_, cmd)| *cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn mac_file_hints_use_native_modifier_order_and_exclude_shadowed_defaults() {
        let mut settings = AppSettings::default();
        settings.extras.insert("hotkeyScheme".into(), "mac".into());
        settings.custom_key_bindings.insert(
            "sftp-rename".into(),
            serde_json::from_value(serde_json::json!({"mac":"⌘ + R"})).unwrap(),
        );
        let s = FileShortcuts::for_settings(Some(&settings));
        assert_eq!(s.menu_shortcut("sftp-new-folder").as_deref(), Some("⇧⌘N"));
        assert_eq!(s.menu_shortcut("sftp-refresh"), None);
        assert_eq!(s.menu_shortcut("sftp-rename").as_deref(), Some("⌘R"));
        assert_eq!(
            s.match_event(&Keystroke::parse("cmd-r").unwrap()),
            Some(Command::Rename)
        );
    }

    #[::core::prelude::v1::test]
    fn file_shortcuts_match_accented_latin_letters_and_extra_chords() {
        let mut settings = AppSettings::default();
        settings.custom_key_bindings.insert(
            "sftp-rename".into(),
            serde_json::from_value(serde_json::json!({
                "mac":"⌘ + É", "extra":[{"pc":"Ctrl + É"}]
            })).unwrap(),
        );
        for (scheme, shortcut) in [("mac", "cmd-e"), ("pc", "ctrl-e")] {
            settings.extras.insert("hotkeyScheme".into(), scheme.into());
            let files = FileShortcuts::for_settings(Some(&settings));
            let mut stroke = Keystroke::parse(shortcut).unwrap();
            assert_ne!(files.match_event(&stroke), Some(Command::Rename));
            stroke.key = "é".into();
            assert_eq!(files.match_event(&stroke), Some(Command::Rename));
        }
    }

    #[::core::prelude::v1::test]
    fn pc_mac_and_extra_file_shortcuts_obey_configuration() {
        let mut settings = AppSettings::default();
        settings.custom_key_bindings.insert("sftp-paste".into(),serde_json::from_value(serde_json::json!({"mac":"F8","pc":"F9","extra":[{"mac":"⌘ + V"},{"pc":"Ctrl + Shift + V"}]})).unwrap());
        for (scheme, primary, extra, native) in [
            ("mac", "f8", "cmd-v", true),
            ("pc", "f9", "ctrl-shift-v", false),
        ] {
            settings.extras.insert("hotkeyScheme".into(), scheme.into());
            let s = FileShortcuts::for_settings(Some(&settings));
            assert_eq!(
                s.match_event(&Keystroke::parse(primary).unwrap()),
                Some(Command::Paste)
            );
            let extra = Keystroke::parse(extra).unwrap();
            assert_eq!(s.match_event(&extra), Some(Command::Paste));
            assert_eq!(is_native_paste(&extra), native);
            assert_eq!(
                s.match_event(&Keystroke::parse("cmd-shift-c").unwrap()),
                None
            );
        }
        settings
            .extras
            .insert("hotkeyScheme".into(), "disabled".into());
        let s = FileShortcuts::for_settings(Some(&settings));
        assert_eq!(s.match_event(&Keystroke::parse("cmd-v").unwrap()), None);
        assert_eq!(
            s.match_event(&Keystroke::parse("enter").unwrap()),
            Some(Command::Open)
        );
        assert_eq!(
            s.match_event(&Keystroke::parse("shift-down").unwrap()),
            Some(Command::MoveSelectionDown { extend: true })
        );
    }
}
