//! Match declared shortcut chords on the owning window, behind native input
//! and shell shortcuts. The host still authorizes the command on dispatch.
use super::*;
use crate::runtime::plugin_host_views as views;
use netcatty_domain::plugin_shortcut;
use netcatty_transport::plugin_host::HostCommandBinding;

fn reserved_context(context: &KeyContext) -> bool {
    context
        .secondary()
        .any(|e| e.key.as_ref() == "remote_desktop_capture")
        || context.primary().is_some_and(|e| {
            matches!(
                e.key.as_ref(),
                "Input"
                    | "NetcattyTerminalSearch"
                    | "NetcattyTerminalCanvas"
                    | "NetcattyComposeBranches"
                    | "RemoteDesktopCanvas"
                    | "NetcattyDialogControls"
                    | "NetcattySelectOptions"
                    | "NetcattyContextMenu"
                    | "SftpDismissible"
                    | "SftpPathInput"
                    | "SftpFilterInput"
            )
        })
}

pub(super) fn reserved_input(event: &KeystrokeEvent) -> bool {
    event.input_preference == InputPreference::CharacterInput
        || event.context_stack.iter().any(reserved_context)
}

impl NetcattyShell {
    pub(super) fn plugin_keybinding(
        &self,
        event: &KeystrokeEvent,
        window: &Window,
        cx: &App,
    ) -> Option<HostCommandBinding> {
        let bindings = views::keybindings(cx);
        if bindings.is_empty()
            || self.window_role != ShellWindowRole::Primary
            || !self.allows_plugin_shortcuts(window)
            || reserved_input(event)
            || window.pending_input().is_some()
        {
            return None;
        }
        let key = &event.keystroke;
        if cx.try_global::<Bindings>().is_some_and(|host| {
            host.application_action_for_chord(key).is_some() || host.key(key).is_some()
        }) {
            return None;
        }
        let m = &key.modifiers;
        let pressed = plugin_shortcut::normalize(&key.key, m.platform, m.control, m.alt, m.shift)?;
        // The snapshot is sorted by command and declared key just as in
        // usePluginViewLifecycle.ts. Skip disabled commands before resolving ties.
        let binding = bindings.iter().find(|binding| {
            binding.canonical_key == pressed && self.plugin_binding_enabled(binding, cx)
        })?;
        // Check prefixes directly. Only resolve the entire active keymap if
        // there is an exact native candidate (it may be contextually disabled).
        let input = std::slice::from_ref(key);
        if !window.possible_bindings_for_input(input).is_empty()
            || (!cx.all_bindings_for_input(input).is_empty()
                && window
                    .possible_bindings_for_input(&[])
                    .iter()
                    .any(|b| b.match_keystrokes(input) == Some(false)))
        {
            return None;
        }
        Some(binding.clone())
    }
}
