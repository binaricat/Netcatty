use super::*;
use netcatty_terminal::input::font_zoom::Bindings;

mod plugin_keys;

#[cfg(all(test, feature = "ui-tests"))]
mod plugin_key_tests;

impl NetcattyShell {
    fn workbench_shortcut(&self, k: &Keystroke, w: &Window, cx: &App) -> Option<&'static str> {
        use crate::chrome::plugins::shortcuts::{match_workbench_shortcut, PluginWorkbenchShortcut::*};
        let m = k.modifiers;
        let shortcut = match_workbench_shortcut(&k.key, m.platform, m.control, m.alt, m.shift, false)?;
        (matches!(shortcut, ModK | ModS)
            && (self.active_tab_id == VAULT_TAB_ID || crate::runtime::plugin_host_views::overlay::active_key(cx).is_some())
            && self.allows_plugin_shortcuts(w)).then_some(shortcut.as_str())
    }

    fn allows_plugin_shortcuts(&self, w: &Window) -> bool {
        w.is_window_active() && !w.default_prevented() && self.workbench_unobstructed()
    }

    pub(super) fn workbench_unobstructed(&self) -> bool {
        self.plugin_prompts.is_empty() && !self.app_locked
            && !self.quick_switcher_open && !self.quick_connect.open
            && self.vault_modal.is_none() && self.vault_aside.is_none()
            && self.workspace_add_dialog.is_none() && self.protocol_dialog.is_none()
            && self.pending_quit_transfers_count.is_none() && self.paste_confirmation.is_none()
            && self.port_auth.visible_modal().is_none() && self.host_probe_auth.visible_modal().is_none()
            && self.sftp_state.visible_modal().is_none() && self.editor_state.modal.is_none()
            && self.editor_state.file_opener.is_none()
            && self.session_name_dialog.is_none() && self.recording_save.is_none()
            && self.pending_external_mcp_approvals.is_empty() && self.pending_delete_hosts.is_none()
            && self.host_context_menu.is_none() && self.tab_context_menu.is_none()
            && self.top_bar_popover.is_none()
    }

    /// Resolve configured shortcuts before GPUI's built-in actions can consume them.
    pub(super) fn watch_terminal_shortcuts(
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let target = window.window_handle();
        let owner = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != target {
                return;
            }
            if event.keystroke.key == "escape"
                && crate::chrome::vault::sidebar::VaultNavSidebarPrefs::cancel_drag(window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            let Some(shell) = owner.upgrade() else { return };
            let view = shell.read(cx);
            if view.app_locked {
                return;
            }
            if event.keystroke.key == "escape"
                && view.vault_aside == Some(VaultAsideKind::Serial)
                && view.host_editor_visible()
            {
                use crate::chrome::vault::aside::AsideOpenMenu::*;
                let owner = view.input_owner;
                if matches!(HostAsideInteractiveState::snapshot(owner, cx).open_menu,
                    Some(SerialDataBits | SerialParity | SerialStopBits | SerialFlow))
                {
                    HostAsideInteractiveState::close_open_menu(owner, cx);
                    window.refresh();
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
            }
            if view.script_library.captures_keystroke(&event.keystroke) {
                shell.update(cx, |shell, cx| shell.handle_library_dialog_key(&event.keystroke, cx));
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if view.vault_snippet_shortkey_recording() {
                shell.update(cx, |shell, cx| shell.record_vault_snippet_shortkey(&event.keystroke, cx));
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if view.can_save_snippet_shortcut(&event.keystroke) {
                shell.update(cx, |v, cx| v.handle_snippet_save_shortcut(window, cx));
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if event.input_preference == InputPreference::CharacterInput {
                return;
            }
            // Electron reserves command search and save for the visible workbench
            // even before a control takes focus. Route once, before shell bindings.
            if let Some(key) = view.workbench_shortcut(&event.keystroke, window, cx) {
                let neutral = view.focus_handle.is_focused(window) || window.focused(cx).is_none();
                if crate::runtime::plugin_host_views::send_workbench_shortcut(key, neutral, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
            }
            let view = shell.read(cx);
            if let Some(binding) = view.plugin_keybinding(event, window, cx) {
                use gpui_kit::component::WindowExt as _;
                if !window.has_focused_input(cx) && !window.has_active_dialog(cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                    shell.update(cx, |s, cx| s.run_plugin_binding(binding, window, cx));
                    return;
                }
            }
            let view = shell.read(cx);
            let Some(bindings) = cx.try_global::<Bindings>() else {
                return;
            };
            let chord = bindings.event_chord(&event.keystroke, window.modifiers().shift);
            let action = bindings.application_action(&chord);
            if action == Some("command-palette")
                && event.keystroke.key.eq_ignore_ascii_case("k")
                && event.keystroke.modifiers == gpui_kit::Modifiers::secondary_key(cx)
                && crate::chrome::vault::notes::live_note_focused(window, cx)
            {
                return;
            }
            let zoom = bindings.key(&chord).is_some();
            let canvas_action = Bindings::is_canvas_action(action);
            if !zoom && !canvas_action
                && !matches!(
                    action,
                    Some(
                        "quick-switch"
                            | "command-palette"
                            | "open-settings"
                            | "new-workspace"
                            | "add-session-to-workspace"
                            | "next-tab" | "prev-tab"
                            | "new-tab" | "open-local"
                            | "reopen-closed-tab"
                            | "close-tab"
                            | "close-session"
                            | "split-horizontal" | "split-vertical"
                            | "open-hosts"
                            | "open-sftp"
                            | "port-forwarding"
                            | "snippets"
                            | "broadcast"
                            | "toggle-side-panel"
                            | "toggle-host-tree"
                            | "toggle-opacity"
                            | "toggle-pane-zoom"
                    )
                )
            {
                return;
            }
            let editing = event
                .context_stack
                .iter()
                .any(|ctx| ctx.primary().is_some_and(|e| e.key.as_ref() == "Input"));
            let remote_capture = event.context_stack.iter().any(|ctx| {
                ctx.secondary()
                    .any(|e| e.key.as_ref() == "remote_desktop_capture")
            });
            let search_field = action == Some("search-terminal")
                && event.context_stack.iter().any(|ctx| ctx.primary().is_some_and(|e| e.key.as_ref() == "NetcattyTerminalSearch"));
            let sftp_zoom = action == Some("toggle-pane-zoom") && view.active_tab_id == SFTP_TAB_ID;
            let sftp_file_focused = event
                .context_stack
                .iter()
                .any(|ctx| ctx.primary().is_some_and(|e| e.key.as_ref() == "SftpFileScope"));
            if remote_capture
                || (sftp_file_focused
                    && action == Some("add-session-to-workspace")
                    && crate::chrome::sftp::shortcuts::matches_file_shortcut(&event.keystroke, cx))
                || (editing && action != Some("quick-switch") && !search_field && !sftp_zoom)
            {
                return;
            }
            let id = view.active_tab_id.clone();
            let handled = match action {
                Some("toggle-pane-zoom") if sftp_zoom && !view.quick_switcher_open
                    && view.sftp_state.visible_modal().is_none() => {
                    shell.update(cx, |s, cx| s.toggle_sftp_magnification(cx));
                    true
                }
                Some("toggle-pane-zoom") if !sftp_zoom && view.side_panel_state.open
                    && !view.quick_switcher_open && view.workspace_add_dialog.is_none()
                    && view.pane_magnify_context(cx).is_some() => {
                    shell.update(cx, |s, cx| s.toggle_pane_magnify_from_switcher(window, cx));
                    true
                }
                Some("next-tab" | "prev-tab") => {
                    if view.workspace_add_dialog.is_some() || view.quick_switcher_open {
                        return;
                    }
                    let prefs = cx.global::<crate::chrome::vault::HostListPreferences>();
                    let order = view.ordered_work_tab_ids();
                    let mut targets = crate::chrome::top_tabs::tab_navigation_targets(
                        order.iter().map(String::as_str), prefs.shell_only_tab_numbers, prefs.show_sftp_tab,
                    ).collect::<Vec<_>>();
                    if action == Some("prev-tab") {
                        targets.reverse();
                    }
                    let next = targets.iter().position(|&tab| tab == id)
                        .and_then(|i| targets.get(i + 1))
                        .or_else(|| targets.first())
                        .copied();
                    if let Some(tab) = next.filter(|&tab| tab != id) {
                        shell.update(cx, |s, cx| s.select_tab(tab.to_owned(), window, cx));
                    }
                    true
                }
                Some("new-tab" | "open-local") => {
                    shell.update(cx, |s, cx| s.on_new_local_shell_action(&NewLocalShellAction, window, cx));
                    true
                }
                Some("reopen-closed-tab") => {
                    shell.update(cx, |s, cx| s.on_reopen_closed_tab_action(&ReopenClosedTabAction, window, cx));
                    true
                }
                Some("close-tab") => {
                    shell.update(cx, |s, cx| s.on_close_active_tab_action(&CloseActiveTabAction, window, cx));
                    true
                }
                Some("open-hosts") => {
                    // Electron openHosts activates the mounted Vault tab without a
                    // section request. Re-selecting Hosts here discards open drafts.
                    if id != VAULT_TAB_ID {
                        shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.to_owned(), window, cx));
                    }
                    true
                }
                Some("open-sftp") => {
                    let show_sftp = cx.global::<crate::chrome::vault::HostListPreferences>().show_sftp_tab;
                    if show_sftp {
                        shell.update(cx, |s, cx| s.select_tab(SFTP_TAB_ID.to_owned(), window, cx));
                    }
                    true
                }
                Some("port-forwarding") => {
                    shell.update(cx, |s, cx| {
                        s.select_tab(VAULT_TAB_ID.to_owned(), window, cx);
                        s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::PortForwarding), window, cx);
                    });
                    true
                }
                Some("snippets") => {
                    shell.update(cx, |s, cx| {
                        if s.workspace_controller.get_workspace(&id).is_some() {
                            s.release_forwarded_browser();
                            s.side_panel_state.toggle_tool_from_external_trigger(SidePanelTool::Scripts);
                            cx.notify();
                        } else {
                            s.select_tab(VAULT_TAB_ID.to_owned(), window, cx);
                            s.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts), window, cx);
                        }
                    });
                    true
                }
                Some("broadcast") => {
                    shell.update(cx, |s, cx| s.workspace_controller.toggle_broadcast(&id, cx))
                }
                Some("toggle-side-panel") => {
                    shell.update(cx, |s, cx| {
                        if s.workspace_controller.get_workspace(&id).is_some() {
                            s.side_panel_state.toggle_side_panel_for_tab(SidePanelTool::AiCatty);
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                }
                Some("toggle-host-tree") => {
                    let enabled = cx.global::<crate::chrome::vault::HostListPreferences>().show_host_tree_sidebar;
                    shell.update(cx, |s, cx| {
                        if enabled && s.is_work_surface(&id) {
                            s.toggle_sidebar(window, cx);
                            true
                        } else {
                            false
                        }
                    })
                }
                Some("toggle-opacity") => {
                    shell.update(cx, |s, cx| s.toggle_window_opacity(cx));
                    true
                }
                Some("split-horizontal" | "split-vertical") if view.workspace_controller.get_workspace(&id).is_some() => {
                    // Electron: `splitHorizontal` (Ctrl+Shift+D) stacks the new pane below,
                    // `splitVertical` (Ctrl+Shift+E) puts it on the right (AppHandlers.ts).
                    shell.update(cx, |s, cx| s.on_split_action(action == Some("split-vertical"), cx));
                    true
                }
                Some("search-terminal") if search_field => {
                    window.dispatch_action(Box::new(netcatty_terminal::view::NativeTerminalFind), cx);
                    true
                }
                Some("close-session") => {
                    shell.update(cx, |s, cx| s.request_focused_session_close(window, cx));
                    true
                }
                Some("open-settings") => {
                    shell.update(cx, |shell, cx| shell.on_open_settings_action(&OpenSettingsAction, window, cx));
                    true
                }
                Some("new-workspace") => {
                    shell.update(cx, |s, cx| s.open_new_workspace_picker(window, cx))
                }
                Some("add-session-to-workspace") => {
                    shell.update(cx, |s, cx| s.open_workspace_add_picker(&id, window, cx))
                }
                Some("quick-switch" | "command-palette") => {
                    if action == Some("quick-switch") || !shell.read(cx).quick_switcher_open {
                        shell.update(cx, |s, cx| {
                            s.on_toggle_quick_switcher(&ToggleQuickSwitcher, window, cx)
                        });
                    }
                    true
                }
                _ => false,
            };
            if handled {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            // A standalone terminal still owns a conditional append shortcut, even when a
            // built-in GPUI action shares its chord. Otherwise preserve native key repeats.
            let captured_append = action == Some("add-session-to-workspace")
                && window
                    .possible_bindings_for_input(&[])
                    .iter()
                    .any(|binding| {
                        binding.match_keystrokes(std::slice::from_ref(&event.keystroke))
                            == Some(false)
                    });
            if !zoom && !captured_append && !canvas_action {
                return;
            }
            let Some(ws) = shell.read(cx).workspace_controller.get_workspace(&id) else {
                return;
            };
            let focused = ws
                .read(cx)
                .panes
                .values()
                .find(|pane| pane.read(cx).focus_handle.is_focused(window))
                .cloned();
            if let Some(pane) = focused {
                pane.update(cx, |view, cx| {
                    view.dispatch_configured_key(event.keystroke.clone(), window, cx)
                });

            }
        })
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod pane_zoom_tests;
