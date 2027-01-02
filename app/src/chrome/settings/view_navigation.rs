use super::*;

impl SettingsWindowView {
    pub(super) fn ensure_installed_fonts(&mut self, cx: &mut Context<Self>) {
        if self.active_tab == SettingsTab::Terminal {
            crate::assets::ensure_mono_fonts_registered(cx);
            if cjk_font::references_deferred_bundled_font(&self.state.terminal_cjk_font)
                || cjk_font::references_deferred_bundled_font(&self.state.terminal_font)
            {
                crate::assets::ensure_terminal_fonts_registered(cx);
            }
        }
        let snapshot = crate::theme::terminal_appearance::system_font_snapshot(cx);
        if snapshot.loaded && self.cjk_picker.synced_font_revision() != snapshot.revision {
            self.installed_font_families = (*snapshot.families).clone();
            self.cjk_picker.set_synced_font_revision(snapshot.revision);
        }
    }

    pub(super) fn ensure_terminal_tab_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::input::{InputEvent, InputState};
        if self.paste_threshold_field.is_none() {
            let value = self.state.terminal_minimum_paste_lines.to_string();
            let field = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(value, window, cx);
                input
            });
            self._subscriptions.push(cx.subscribe_in(&field, window, |view, input, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = input.read(cx).value().parse::<u32>().ok();
                    if let Some(value @ 1..=1000) = value {
                        view.state.terminal_minimum_paste_lines = value;
                        view.save_terminal_input_preferences(cx);
                    } else {
                        let previous = view.state.terminal_minimum_paste_lines.to_string();
                        input.update(cx, |field, cx| field.set_value(previous, window, cx));
                    }
                }
            }));
            self.paste_threshold_field = Some(field);
        }
        if self.word_separators_field.is_none() {
            let value = self.state.terminal_word_separators.clone();
            let field = cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(" ()[]{}'\"=,:");
                input.set_value(value, window, cx);
                input
            });
            self._subscriptions.push(cx.subscribe_in(&field, window, |view, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    view.state.terminal_word_separators = input.read(cx).value().to_string();
                    view.save_terminal_input_preferences(cx);
                }
            }));
            self.word_separators_field = Some(field);
        }
        if self.shift_enter_field.is_none() {
            let value = self.state.shift_enter_text.clone();
            let field = cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder(r"\e\r");
                input.set_value(value, window, cx);
                input
            });
            self._subscriptions.push(cx.subscribe_in(&field, window, |view, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    view.state.shift_enter_text = input.read(cx).value().to_string();
                    view.save_terminal_input_preferences(cx);
                }
            }));
            self.shift_enter_field = Some(field);
        }
    }

    fn navigation_tabs(&self) -> impl Iterator<Item = SettingsTab> + use<> {
        let plugins = self.sidepanel_controller.is_some();
        SettingsTab::ALL.iter().copied().filter(move |tab| plugins || *tab != SettingsTab::Plugins)
    }

    pub(super) fn focus_navigation(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.nav_focus, cx);
        if let Some(index) = self.navigation_tabs().position(|tab| tab == self.active_tab) {
            self.nav_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    fn navigate_tabs(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        if mods.platform || mods.alt || mods.control || !self.nav_focus.is_focused(window) {
            return;
        }
        let tabs: Vec<_> = self.navigation_tabs().collect();
        let Some(index) = tabs.iter().position(|tab| *tab == self.active_tab) else { return };
        let key = event.keystroke.key.as_str();
        if key == "tab" {
            if mods.shift { window.focus(&self.search_opener, cx); }
            else { window.focus_next(cx); }
        } else {
            let Some(next) = netcatty_ui::controls::TabAxis::Vertical.target(event, index, tabs.len())
            else { return };
            if next != index {
                self.select_tab(tabs[next], cx);
            }
            self.focus_navigation(window, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn select_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        self.highlighted_anchor_id = None;
        self.settings_focus.cancel();
        self.sync_live_inputs_and_persist(&*cx);
        if self.active_tab != tab {
            self.theme_pack_error = None;
            self.state.keyword_editor = None;
            // Each Electron tab mounts a fresh scroll pane. A pending search
            // request will position the new pane after its first layout.
            self.settings_focus.scroll.set_offset(point(px(0.), px(0.)));
        }
        if self.active_tab == SettingsTab::SyncCloud && tab != self.active_tab {
            tab_sync::clear_form(self, cx);
        }
        if tab != SettingsTab::SyncCloud {
            self.state.sync_backup_retention_open = false;
            self.state.sync_backup_history_open = false;
            self.state.pending_clear_backups = false;
        }
        self.pending_local_reset = None;
        self.active_tab = tab;
        self.open_select_id = None;
        self.cancel_shortcut_recording();
        if matches!(tab, SettingsTab::Appearance | SettingsTab::Terminal) {
            self.ensure_installed_fonts(cx);
        }
        if tab == SettingsTab::System {
            self.refresh_temp_dir_metrics();
        } else if tab == SettingsTab::Plugins {
            self.refresh_installed_plugins(cx);
        }
        cx.notify();
    }

    pub(super) fn publish_shortcut_settings(&self, cx: &mut App) {
        font_zoom::publish(self.settings_runtime.as_ref().map(|s|s.settings()),cx);
    }

    pub(super) fn shortcut_extras(&self, id: &str) -> &[KeyBindingExtra] {
        self.settings_runtime
            .as_ref()
            .and_then(|runtime| runtime.settings().custom_key_bindings.get(id))
            .map_or(&[], |binding| binding.extra.as_slice())
    }

    pub(super) fn cancel_shortcut_recording(&mut self) -> bool {
        self.state.pending_modifier_binding = None;
        self.state.recording_shortcut.take().is_some()
    }

    pub(super) fn start_shortcut_recording(
        &mut self,
        id: &'static str,
        target: ShortcutRecordingTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expected_extras = matches!(target, ShortcutRecordingTarget::Extra(_))
            .then(|| self.shortcut_extras(id).to_vec());
        self.state.pending_modifier_binding = None;
        self.state.recording_shortcut = Some(ShortcutRecording {
            id,
            scheme: self.state.hotkey_scheme,
            target,
            expected_extras,
            previous_modifiers: window.modifiers(),
        });
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(super) fn edit_shortcut_extras(
        &mut self,
        id: &str,
        expected: Option<&[KeyBindingExtra]>,
        edit: impl FnOnce(&mut Vec<KeyBindingExtra>),
        cx: &mut Context<Self>,
    ) {
        self.cancel_shortcut_recording();
        if let Some(runtime) = self.settings_runtime.as_mut() {
            match runtime.update_shortcut_extras(id, expected, edit) {
                Ok(()) => self.publish_shortcut_settings(cx),
                Err(error) => {
                    crate::chrome::overlays::toast_error(error.to_string(), None);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn remove_shortcut_extra(&mut self, id: &'static str, index: usize, cx: &mut Context<Self>) {
        let expected = self.shortcut_extras(id).to_vec();
        self.edit_shortcut_extras(
            id,
            Some(&expected),
            |extras| {
                if index < extras.len() {
                    extras.remove(index);
                }
            },
            cx,
        );
    }

    pub(super) fn reset_shortcut_for_active_scheme(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let mac = self.state.hotkey_scheme == HotkeyScheme::Mac;
        if let Some(runtime) = self.settings_runtime.as_mut() {
            if let Err(error) = runtime.reset_shortcut_for_scheme(id, mac) {
                crate::chrome::overlays::toast_error(error.to_string(), None);
                return;
            }
        }
        if mac {
            self.state.custom_shortcuts_mac.remove(id);
            self.state.disabled_shortcut_ids_mac.remove(id);
        } else {
            self.state.custom_shortcuts_pc.remove(id);
            self.state.disabled_shortcut_ids_pc.remove(id);
        }
        self.cancel_shortcut_recording();
        self.publish_shortcut_settings(cx);
        cx.notify();
    }

    pub(super) fn commit_recorded_shortcut(
        &mut self,
        chord: String,
        cx: &mut Context<Self>,
    ) {
        let Some(recording) = self.state.recording_shortcut.take() else { return };
        self.state.pending_modifier_binding = None;
        let target_id = recording.id;
        if target_id == "toggle-window" {
            self.apply_global_hotkey(true, chord, cx);
            return;
        }
        if recording.target != ShortcutRecordingTarget::Primary {
            self.edit_shortcut_extras(
                target_id,
                recording.expected_extras.as_deref(),
                |extras| {
                    let extra = match recording.target {
                        ShortcutRecordingTarget::NewExtra => {
                            extras.push(KeyBindingExtra::default());
                            extras.last_mut()
                        }
                        ShortcutRecordingTarget::Extra(index) => extras.get_mut(index),
                        ShortcutRecordingTarget::Primary => None,
                    };
                    if let Some(extra) = extra {
                        if recording.scheme == HotkeyScheme::Mac {
                            extra.mac = Some(chord);
                        } else {
                            extra.pc = Some(chord);
                        }
                    }
                },
                cx,
            );
            return;
        }
        match recording.scheme {
            HotkeyScheme::Mac => {
                self.state.disabled_shortcut_ids_mac.remove(target_id);
                self.state.custom_shortcuts_mac.insert(target_id, chord);
            }
            HotkeyScheme::Pc | HotkeyScheme::Disabled => {
                self.state.disabled_shortcut_ids_pc.remove(target_id);
                self.state.custom_shortcuts_pc.insert(target_id, chord);
            }
        }
        self.persist_settings(&*cx);
        self.publish_shortcut_settings(cx);
        cx.notify();
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell_ui.editor.is_some() || self.state.keyword_editor.is_some() { return; }
        let input_owner = window.window_handle().window_id();
        let key_lower = event.keystroke.key.to_ascii_lowercase();
        if self.state.sync_provider_dialog.is_some() && self.open_select_id.is_none() {
            if key_lower == "escape" {
                self.dismiss_provider_dialog(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.plugin_preferences.is_some() && self.open_select_id.is_none() {
            if key_lower == "escape" {
                self.dismiss_plugin_preferences(window,cx);
                cx.stop_propagation();
            }
            return;
        }
        if key_lower == "escape" {
            if self.state.sync_active_conflict.is_some()
                || self.state.sync_manual_review.as_ref().is_some_and(|r| r.conflict.is_some())
            {
                cx.stop_propagation();
                return;
            }
            if let Some(history) = &self.state.gist_history {
                if !history.restoring { self.state.gist_history = None; cx.notify(); }
                cx.stop_propagation();
                return;
            }
            if self.state.pending_restore.is_some() {
                self.finish_backup_restore(false, window, cx);
                cx.stop_propagation();
                return;
            }
            if self.state.sync_force_push_confirm_open {
                self.state.sync_force_push_confirm_open = false;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if let Some(form) = self.state.sync_rotation.as_ref() {
                if !form.busy {
                    self.close_rotation(cx);
                }
                cx.stop_propagation();
                return;
            }
            if self.cancel_shortcut_recording() {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.app_lock_saving {cx.stop_propagation();return;}
            if self.pending_local_reset.take().is_some() {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.pending_clear_backups {
                self.finish_backup_clear(false, window, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.sync_backup_retention_open {
                self.state.sync_backup_retention_open = false;
                window.focus(&self.backup_controls.edit, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.sync_backup_history_open {
                self.state.sync_backup_history_open = false;
                window.focus(&self.backup_controls.opener, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.app_lock_dialog_mode.take().is_some() {
                self.state.app_lock_dialog_error = None;
                UiInputRegistry::remove_prefix(input_owner, "settings.applock.", &mut *cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if let Some(id) = self.open_select_id.take() {
                if let Some(trigger) = self.select_triggers.borrow().get(id.as_str()) {
                    window.focus(trigger, cx);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            // The capture handler owns Escape here, including IME composition.
            if self.search_expanded {
                return;
            }
            if self.state.mcp_dialog.is_some() {
                self.dismiss_tool_dialog(window, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.ai_provider_editor_open {
                self.state.ai_provider_editor_open = false;
                self.state.ai_editing_provider_id = None;
                self.state.ai_provider_editor_error = None;
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.custom_theme_editor.take().is_some() {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.state.terminal_theme_picker_open {
                self.state.terminal_theme_picker_open = false;
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        let Some(recording) = self.state.recording_shortcut.as_ref() else {
            let is_close_chord = key_lower == "w"
                && ((cfg!(target_os = "macos") && event.keystroke.modifiers.platform)
                    || (!cfg!(target_os = "macos") && event.keystroke.modifiers.control));
            if is_close_chord {
                let settings = self.settings_runtime.as_ref().map(|s| s.settings());
                let close_tab_bound = self.state.hotkey_scheme != HotkeyScheme::Disabled
                    && shortcut_chord::resolve_shortcuts(
                        settings,
                        self.state.hotkey_scheme,
                        sections::app_shortcut_defaults(),
                    )
                    .iter()
                    .any(|s| s.id == "close-tab" && s.matches(&event.keystroke));
                if close_tab_bound {
                    self.sync_live_inputs_and_persist(&*cx);
                    cx.stop_propagation();
                    window.remove_window();
                }
            }
            return;
        };
        let is_macos = if recording.id == "toggle-window" {
            cfg!(target_os = "macos")
        } else {
            recording.scheme == HotkeyScheme::Mac
        };
        let mut recorder = ShortcutRecorderState {
            recording_id: Some(recording.id),
            suffix: self.recording_suffix(),
            pending_modifier_binding: self.state.pending_modifier_binding.clone(),
        };
        // File panes and app actions both dispatch shortcut_event, including
        // shifted punctuation. Only the OS window accelerator uses the raw key.
        let chord = if recording.id == "toggle-window" {
            std::borrow::Cow::Borrowed(&event.keystroke)
        } else {
            netcatty_terminal::input::shortcut_chord::shortcut_event(&event.keystroke, window.modifiers().shift)
        };
        let outcome = recorder.handle_key_down(&chord, is_macos);
        if recording.id == "toggle-window" && outcome.is_some() {
            // Never intercept normal typing across the desktop.
            let mods = &event.keystroke.modifiers;
            let function_key = key_lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
            if !(mods.platform || mods.control || mods.alt || matches!(function_key, Some(1..=24))) {
                cx.stop_propagation();
                return;
            }
            if let Some((_, label)) = active_shortcut_for_keystroke(
                self.settings_runtime.as_ref().map(|s| s.settings()), &event.keystroke,
            ) {
                self.state.global_hotkey_error = Some(crate::chrome::i18n::Messages::current(cx)
                    .text("snippets.shortkey.error.systemConflict").replace("{name}", label));
                self.cancel_shortcut_recording();
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        self.state.pending_modifier_binding = recorder.pending_modifier_binding;
        if let Some(chord) = outcome {
            self.commit_recorded_shortcut(chord, cx);
        }
        cx.stop_propagation();
    }

    pub(super) fn handle_key_up(
        &mut self,
        event: &KeyUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(recording) = self.state.recording_shortcut.as_ref() else {
            return;
        };
        let mut recorder = ShortcutRecorderState {
            recording_id: Some(recording.id),
            suffix: self.recording_suffix(),
            pending_modifier_binding: self.state.pending_modifier_binding.clone(),
        };
        let outcome = recorder.handle_key_up(&event.keystroke);
        self.state.pending_modifier_binding = recorder.pending_modifier_binding;
        if let Some(chord) = outcome {
            self.commit_recorded_shortcut(chord, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn select_search_hit(
        &mut self,
        entry: &'static SettingsSearchEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_tab(entry.tab, cx);
        self.select_topic(Topic::for_entry(entry), cx);
        if let Some(sub) = entry.ai_sub_tab {
            self.state.ai_sub_tab = sub;
        }
        if let Some(sub) = entry.sync_sub_tab {
            self.state.sync_sub_tab = sub;
        }
        if entry.ai_sub_tab == Some(AiSubTab::Search) && self.search_form.is_none() {
            self.load_search_form(window, cx);
        }
        let target = self.visible_search_target(entry);
        if matches!(target, "system-network-proxy-url" | "system-network-proxy-bypass") {
            self.state.proxy_editor_open = true;
        }
        // The backup-history trigger belongs to the welcome page, outside the
        // setup form. Leave setup through the same cleanup path as Cancel.
        if target == "sync-local-backups" && self.state.sync_setup_open && !self.state.sync_master_key_busy {
            tab_sync::clear_form(self, cx);
        }
        self.highlighted_anchor_id = Some(target);
        self.settings_focus.request(target, cx);
        self.collapse_search(window, cx);
        if entry.ai_sub_tab == Some(AiSubTab::Agents) {
            if let Some(key) = target.strip_prefix("ai-").filter(|key| tab_ai::AGENT_CARD_ORDER.contains(key)) {
                self.open_agent_dialog(key, window, cx);
            }
        }
        if target == "ai-external-mcp-approval-alert" {
            self.open_behavior(window, cx);
        }
        if matches!(target, "ai-web-search-api-key" | "ai-web-search-api-host") {
            self.edit_search_connection(target == "ai-web-search-api-host", window, cx);
        }
    }

    pub(crate) fn collapse_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_expanded = false;
        self.search_results = Default::default();
        window.focus(&self.focus_handle, cx);
        self.search_active_index = 0;
        UiInputRegistry::set_value("settings.sidebar.search", "", window, &mut *cx);
        cx.notify();
    }

    pub(super) fn render_titlebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens(cx);
        let is_client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });
        let show_window_close = if cfg!(target_os = "macos") {
            false
        } else if cfg!(target_os = "linux") && !cfg!(test) {
            is_client_decorated
        } else {
            true
        };
        let drag_out = self.titlebar_drag_pending.clone();
        let drag_down = self.titlebar_drag_pending.clone();
        let drag_up = self.titlebar_drag_pending.clone();
        let drag_move = self.titlebar_drag_pending.clone();
        let close_hover_bg = tokens.destructive.alpha(0.20);
        let close_hover_fg = tokens.destructive;

        let mac_spacer_h = settings_titlebar_mac_spacer_height(
            cfg!(target_os = "macos"),
            window.is_fullscreen(),
        );

        div()
            .id("settings-window-titlebar")
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(tokens.border)
            .bg(tokens.background)
            .flex()
            .flex_col()
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down_out(move |_, _, _| drag_out.set(false))
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                drag_down.set(!window.default_prevented());
            })
            .on_mouse_up(MouseButton::Left, move |_, _, _| drag_up.set(false))
            .on_mouse_move(move |event, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    drag_move.set(false);
                    return;
                }
                if drag_move.replace(false) {
                    cx.stop_active_drag(window);
                    window.start_window_move();
                }
            })
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    #[cfg(target_os = "macos")]
                    window.titlebar_double_click();
                    #[cfg(not(target_os = "macos"))]
                    window.zoom_window();
                }
            })
            .when(cfg!(target_os = "linux") && is_client_decorated, |this| {
                this.on_mouse_down(MouseButton::Right, |event, window, _| {
                    if !window.default_prevented() {
                        window.show_window_menu(event.position);
                    }
                })
            })
            .when(mac_spacer_h > 0.0, |this| {
                this.child(
                    div()
                        .id("settings-window-mac-spacer")
                        .w_full()
                        .px(px(16.0))
                        .pt(px(12.0))
                        .child(div().h(px(mac_spacer_h))),
                )
            })
            .child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .when(mac_spacer_h > 0.0, |this| this.py(px(8.0)))
                    .when(mac_spacer_h <= 0.0, |this| this.pt(px(20.0)).pb(px(8.0)))
                    .flex()
                    .flex_row()
                    // Electron's title inherits document.dir, but its Tabs root sets dir="ltr".
                    .when(netcatty_ui::i18n::Messages::current(cx).is_rtl(), |row| row.flex_row_reverse())
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .debug_selector(|| "settings-localized-title".into())
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.foreground)
                            .child(netcatty_ui::i18n::Messages::current(cx).text("settings.title")),
                    )
                    .when(show_window_close, |this| {
                        let _ = cx;
                        this.child(
                            div()
                                .id("settings-window-close")
                                .w(px(32.0))
                                .h(px(32.0))
                                .rounded(px(RADIUS_MD))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(tokens.muted_foreground)
                                .hover(move |s| s.bg(close_hover_bg).text_color(close_hover_fg))
                                .window_control_area(WindowControlArea::Close)
                                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                })
                                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                })
                                .on_click(|_, window, cx| {
                                    cx.stop_propagation();
                                    window.remove_window();
                                })
                                .child(Icon::new(IconName::X).size(px(16.0))),
                        )
                    }),
            )
    }

    pub(super) fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens(cx);
        let ui = to_ui_tokens(&tokens);
        let fg = tokens.foreground;
        let muted = tokens.muted_foreground;
        let tab_hover_bg = tokens.secondary.alpha(0.65);
        let tab_active_bg = if ui.is_dark {
            tokens.background.blend(fg.alpha(0.16))
        } else {
            tokens.background
        };
        let ring = ui.ring;
        let focus_bg = tokens.background;
        let messages = crate::chrome::i18n::Messages::current(cx);

        let placeholder = messages.text("settings.search.placeholder");
        let search_state = UiInputRegistry::ensure(
            "settings.sidebar.search",
            "",
            placeholder,
            window,
            &mut *cx,
        );
        if search_state.read(cx).presentation().placeholder().as_ref() != placeholder {
            search_state.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
        }
        let search_hits = self.search_results.hits.clone();
        let active_hit_idx = self.search_active_index;
        let hit_count = search_hits.len();

        div()
            .id("settings-sidebar")
            .w(px(SETTINGS_SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(tokens.border)
            .bg(tokens.background)
            .py(px(12.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("settings-search-control")
                    .when(self.search_expanded, |el| el.role(Role::ComboBox)
                        .aria_label(placeholder)
                        .aria_expanded(true)
                        .aria_value(UiInputRegistry::value(self.input_owner, "settings.sidebar.search", cx)))
                    .relative()
                    .mx(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(if !self.search_expanded {
                        let open_label = messages.text("settings.search.open");
                        div()
                            .id("settings-search-open").debug_selector(||"settings-search-open".into())
                            .role(Role::Button)
                            .aria_label(open_label)
                            .key_context("SettingsNavigation")
                            .track_focus(&self.search_opener)
                            .tab_index(0)
                            .focus_visible(move |s| s.bg(focus_bg).shadow(vec![
                                BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(2.))
                            ]))
                            .w_full()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .text_size(px(14.0))
                            .line_height(px(20.0))
                            .text_color(muted)
                            .hover(move |s| s.bg(tab_hover_bg).text_color(fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_sidebar_search(window,cx);
                            }))
                            .child(Icon::new(IconName::Search).size(px(14.0)))
                            .child(div().flex_1().min_w_0().truncate().child(open_label))
                            .child(div().text_size(px(11.)).child(
                                if cfg!(target_os = "macos") { "Cmd+F" } else { "Ctrl+F" }
                            ))
                            .into_any_element()
                    } else {
                        NcInput::new(&search_state, &ui)
                            .size(NcInputSize::Sm)
                            .font_size(px(14.))
                            .right_padding(px(6.))
                            .aria_label(placeholder)
                            .leading_icon(IconName::Search)
                            .trailing(
                                div()
                                    .id("settings-search-close")
                                    .debug_selector(||"settings-search-close".into())
                                    .role(Role::Button)
                                    .aria_label(messages.text("common.close"))
                                    .when_some(self.search_results.buttons.first(), |el, focus| el.track_focus(focus))
                                    .focus_visible(move |s| s.bg(tab_hover_bg).text_color(fg))
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .hover(move |s| s.bg(tab_hover_bg).text_color(fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.collapse_search(window, cx);
                                        window.focus(&this.search_opener,cx);
                                    }))
                                    .child(Icon::new(IconName::X).size(px(14.0))),
                            )
                            .into_any_element()
                    })
                    .when(self.search_expanded, |this| {
                        let gutter = search_hits.len() > 5;
                        let list = div()
                            .id("settings-search-results")
                            .debug_selector(||"settings-search-results".into())
                            .role(Role::ListBox)
                            .track_scroll(&self.search_results.scroll)
                            .max_h(px(286.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .when(search_hits.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id("settings-search-empty")
                                        .debug_selector(|| "settings-search-empty".into())
                                        .p(px(12.))
                                        .line_height(px(16.))
                                        .text_size(px(12.0))
                                        .text_color(muted)
                                        .child(messages.text("settings.search.noResults")),
                                )
                            })
                            .children(search_hits.into_iter().enumerate().map(|(idx, hit)| {
                                let entry = hit.entry;
                                let is_active = idx == active_hit_idx;
                                let topic = Topic::for_entry(entry);
                                let mut breadcrumb = hit.tab_label.to_string();
                                if topic != Topic::All {
                                    breadcrumb.push_str(" › ");
                                    breadcrumb.push_str(topic.label(messages));
                                }
                                if let Some(section) = hit.section {
                                    breadcrumb.push_str(" · ");
                                    breadcrumb.push_str(section);
                                }
                                div()
                                    .id(SharedString::from(format!(
                                        "settings-search-hit-{}",
                                        entry.id
                                    )))
                                    .debug_selector(move||format!("settings-search-hit-{}",entry.id))
                                    .role(Role::ListBoxOption)
                                    .aria_label(hit.label)
                                    .aria_description(breadcrumb.clone())
                                    .aria_selected(is_active)
                                    .aria_position_in_set(idx + 1)
                                    .aria_size_of_set(hit_count)
                                    .track_focus(&self.search_results.buttons[idx + 1])
                                    .focus_visible(move |s| s.bg(tab_hover_bg))
                                    .w_full()
                                    .flex_shrink_0()
                                    .px(px(12.))
                                    .when(gutter, |row| row.pr(px(22.)))
                                    .py(px(8.))
                                    .cursor_pointer()
                                    .when(is_active, |el| el.bg(tokens.primary.alpha(0.15)))
                                    .on_hover(cx.listener(move |view, inside, _, cx| {
                                        if *inside && view.search_active_index != idx {
                                            view.search_active_index = idx;
                                            cx.notify();
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.select_search_hit(entry, window, cx);
                                    }))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0)).line_height(px(20.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(fg)
                                            .child(hit.label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.)).line_height(px(16.5))
                                            .text_color(muted)
                                            .child(breadcrumb),
                                    )
                            }));
                        let thumb = if ui.is_dark { muted.alpha(0.4) } else { rgb(0xC6CBD2).into() };
                        // The deferred list and the input have separate bounds. Capture
                        // outside presses before other controls consume the mouse event.
                        let input_bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
                        let measured = input_bounds.clone();
                        let input_probe = canvas(
                            move |bounds, _, _| measured.set(bounds),
                            |_, _, _, _| {},
                        ).absolute().inset_0();
                        let popover = div()
                            .occlude()
                            .absolute().left_0().right_0().top(px(40.))
                            .rounded(px(RADIUS_MD)).overflow_hidden()
                            .border_1().border_color(tokens.border)
                            .bg(tokens.popover).text_color(tokens.popover_foreground)
                            .shadow(ui.popover_shadow())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down_out(cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                                if view.search_expanded && !input_bounds.get().contains(&event.position) {
                                    view.collapse_search(window, cx);
                                }
                            }))
                            .child(list)
                            .when(gutter, |outer| outer.child(
                                Scrollbar::vertical(&self.search_results.scroll)
                                    .id("settings-results-scrollbar")
                                    .mode(ScrollbarMode::Always)
                                    .styles(move |styles| styles
                                        .track(|s| s.bg(Hsla::transparent_black()))
                                        .thumb(move |s| s.bg(thumb).width(px(4.)).inset(px(3.)).radius(px(2.))))
                            ));
                        this.child(input_probe).child(gpui_kit::deferred(popover).with_priority(Z_POPOVER))
                    }),
            )
            // Vertical tab list in exact official order (active item uses elevated card pill)
            .child(
                scrolling_nav_list("settings-nav-tabs", px(12.), px(0.), px(4.), &ui.card_shadow())
                    .debug_selector(|| "settings-nav-viewport".into())
                    .role(Role::TabList)
                    .key_context("SettingsNavigation")
                    .track_scroll(&self.nav_scroll)
                    .on_key_down(cx.listener(Self::navigate_tabs))
                    .children(self.navigation_tabs().map(|tab| {
                        let active = tab == self.active_tab;
                        let label = messages.text(tab.label_key());
                        div()
                            .id(SharedString::from(format!("settings-tab-{}", tab.id())))
                            .debug_selector(|| format!("settings-tab-{}",tab.id()))
                            .role(Role::Tab)
                            .aria_label(label)
                            .aria_selected(active)
                            .when(active, |el| el.track_focus(&self.nav_focus).tab_index(0)
                                .focus_visible(move |s| s.shadow(vec![
                                    BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(2.))
                                ])))
                            .w_full()
                            .px(px(12.0))
                            .py(px(8.0))
                            .gap(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .flex()
                            .flex_row()
                            .items_center()
                            .cursor_pointer()
                            .flex_shrink_0()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(active, |this| {
                                this.bg(tab_active_bg)
                                    .shadow(ui.card_shadow())
                                    .text_color(fg)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(!active, |this| {
                                this.text_color(muted)
                                    .hover(move |s| s.bg(tab_hover_bg).text_color(fg))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.search_expanded { this.collapse_search(window, cx); }
                                this.select_tab(tab, cx);
                                this.focus_navigation(window, cx);
                            }))
                            .child(Icon::new(tab.icon()).size(px(14.0)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(netcatty_ui::controls::text_with_overflow_tooltip(
                                        "settings-tab-label",
                                        label,
                                    )),
                            )
                    })),
            )
    }
}
