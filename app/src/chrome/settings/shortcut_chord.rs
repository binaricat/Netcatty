use gpui_kit::Keystroke;
pub(crate) use netcatty_terminal::input::shortcut_chord::matches_saved_snippet_shortcut;
use netcatty_terminal::input::shortcut_chord::{matches_chord, parse_scheme_chord};

/// A default suppressed by a customized chord still has a label in Settings.
pub(crate) struct ResolvedShortcut<'a> {
    pub id: &'static str,
    pub label: &'a str,
    pub primary: bool,
    pub(super) customized: bool,
    pub shadowed: bool,
    pub key: Option<Keystroke>,
}

impl ResolvedShortcut<'_> {
    pub(super) fn matches(&self, chord: &Keystroke) -> bool {
        self.key.as_ref().is_some_and(|binding| matches_chord(binding, chord))
    }
}

// macOS GPUI folds Shift into punctuation before dispatching the keystroke.
// Compare reservations in the same form, but keep the Settings label intact.
fn dispatch_label(label: &str) -> &str {
    match label {
        #[cfg(target_os = "macos")]
        "⌘ + Shift + [" => "⌘ + {",
        #[cfg(target_os = "macos")]
        "⌘ + Shift + ]" => "⌘ + }",
        _ => label,
    }
}

/// Resolve either the app or SFTP catalog, retaining the declared order of
/// explicitly duplicate chords. Electron compares stored labels per scheme.
pub(crate) fn resolve_shortcuts<'a>(
    settings: Option<&'a netcatty_domain::models::AppSettings>,
    scheme: super::HotkeyScheme,
    defaults: impl Iterator<Item = (&'static str, &'static str, &'static str)>,
) -> Vec<ResolvedShortcut<'a>> {
    use super::HotkeyScheme;
    use std::collections::HashSet;

    if scheme == HotkeyScheme::Disabled {
        return Vec::new();
    }
    let mac = scheme == HotkeyScheme::Mac;
    let mut candidates = Vec::new();
    let mut reserved = HashSet::new();
    for (id, mac_default, pc_default) in defaults {
        let saved = settings.and_then(|settings| settings.custom_key_bindings.get(id));
        let primary = saved.and_then(|binding| {
            if mac {
                binding.mac.as_deref()
            } else {
                binding.pc.as_deref()
            }
        });
        let extra = saved
            .into_iter()
            .flat_map(|binding| &binding.extra)
            .filter_map(|chord| {
                if mac {
                    chord.mac.as_deref()
                } else {
                    chord.pc.as_deref()
                }
            });
        let label = primary.unwrap_or(if mac { mac_default } else { pc_default });
        for (label, is_primary) in
            std::iter::once((label, true)).chain(extra.map(|label| (label, false)))
        {
            let customized = !is_primary || primary.is_some();
            if customized && !label.is_empty() && label != "Disabled" {
                reserved.insert(dispatch_label(label));
            }
            candidates.push((id, label, is_primary, customized));
        }
    }
    candidates
        .into_iter()
        .map(|(id, label, primary, customized)| {
            let dispatch = dispatch_label(label);
            let shadowed = !customized && reserved.contains(dispatch);
            ResolvedShortcut {
                id,
                label,
                primary,
                customized,
                shadowed,
                key: if shadowed { None } else { parse_scheme_chord(dispatch, mac) },
            }
        })
        .collect()
}

impl super::SettingsWindowView {
    pub(super) fn recording_suffix(&self) -> Option<&'static str> {
        let recording = self.state.recording_shortcut.as_ref()?;
        let settings = self.settings_runtime.as_ref().map(|s| s.settings());
        let active = if recording.id.starts_with("sftp-") {
            resolve_shortcuts(settings, recording.scheme, super::sftp_shortcut_defaults())
        } else {
            resolve_shortcuts(settings, recording.scheme, super::sections::app_shortcut_defaults())
        };
        let primary = active.iter().find(|s| s.id == recording.id && s.primary && !s.shadowed)?;
        super::special_suffix_for_binding(primary.label)
    }

    // GPUI reports modifier-only presses as flag changes, not KeyDown/KeyUp
    // pairs on macOS. Keep the chord at the most recent press while partial
    // releases arrive, and only commit once all four supported flags are up.
    pub(super) fn record_shortcut_modifiers(
        &mut self,
        event: &gpui_kit::ModifiersChangedEvent,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) {
        let Some(suffix) = self.recording_suffix() else { return };
        let Some(recording) = self.state.recording_shortcut.as_mut() else { return };
        let mut current = event.modifiers;
        current.function = false;
        let previous = std::mem::replace(&mut recording.previous_modifiers, current);
        if (current & previous) != current {
            self.state.pending_modifier_binding = Some(super::format_special_suffix_chord(
                &current,
                recording.scheme == super::HotkeyScheme::Mac,
                suffix,
            ));
        } else if !current.modified() {
            if let Some(chord) = self.state.pending_modifier_binding.take() {
                self.commit_recorded_shortcut(chord, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests;
