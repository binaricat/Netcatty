use super::*;

impl TerminalView {
    /// Classify which semantic focus region currently holds window focus (`04d4-055`).
    pub fn active_focus_region(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<crate::keyboard_focus::TerminalFocusRegion> {
        use crate::keyboard_focus::TerminalFocusRegion;
        if self.focus_handle.is_focused(window) {
            return Some(TerminalFocusRegion::TerminalOrChrome);
        }
        if self.session.read(cx).active_prompt.is_some()
            || self.session.read(cx).zmodem_overwrite.is_some()
            || self.session.read(cx).osc52_read_prompt.is_some()
            || self.session.read(cx).osc8_link_confirm.is_some()
            || self.session.read(cx).osc7_setup_open
            || self.session.read(cx).osc7337_confirm.is_some()
            || self.overwrite_focus.is_focused(window)
            || self.compose_popover.is_some()
            || self.highlight_popover_open
            || self.snippet_form.is_some()
        {
            return Some(TerminalFocusRegion::ModalOrPopover);
        }
        let editable_focused = self
            .search_input
            .as_ref()
            .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .compose_input
                .as_ref()
                .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .compose_popover_filter
                .as_ref()
                .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .prompt_textarea
                .as_ref()
                .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .prompt_inputs
                .iter()
                .any(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .hl_label_input
                .as_ref()
                .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
            || self
                .hl_pattern_input
                .as_ref()
                .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window));
        if editable_focused {
            return Some(TerminalFocusRegion::EditableInput {
                is_terminal_helper: false,
            });
        }
        if window.focused(cx).is_none() {
            return Some(TerminalFocusRegion::EmptyOrWindowRoot);
        }
        // Another view in the window (e.g. side panel / AI chat composer) owns focus.
        Some(TerminalFocusRegion::TerminalSidePanel)
    }

    /// Claim terminal keyboard focus only when `should_claim_terminal_keyboard_focus` permits it (`04d4-055`).
    pub fn claim_terminal_focus_if_allowed(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let region = self.active_focus_region(window, cx);
        if crate::keyboard_focus::should_claim_terminal_keyboard_focus(region) {
            self.focus_handle.focus(window, cx);
            true
        } else {
            false
        }
    }

    pub(super) fn dispatch_canvas_key(&mut self,key:&'static str,window:&mut Window,cx:&mut Context<Self>){
        if self.session.read(cx).osc7_setup_open {
            if key == "escape" {
                self.handle_chrome_action(TerminalChromeAction::DismissOsc7Setup, window, cx);
            } else if let Some(handles) = &self.osc7_setup_focus {
                let current = handles.iter().position(|h| h.is_focused(window)).unwrap_or(0);
                let delta = if key == "shift-tab" { 2 } else { 1 };
                let mut next = (current + delta) % 3;
                if next == 1 && self.session.read(cx).osc7_setup_running {
                    next = (next + delta) % 3;
                }
                handles[next].focus(window, cx);
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if !self.focus_handle.is_focused(window){cx.propagate();return}
        let Ok(keystroke)=gpui_kit::Keystroke::parse(key)else{return};
        self.dispatch_configured_key(keystroke, window, cx);
        window.prevent_default();cx.stop_propagation();
    }

    /// Route a configured key through the same IME, upload and history checks as a physical key.
    pub fn dispatch_configured_key(&mut self, keystroke: gpui_kit::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        // GPUI's shortcut interceptor supplies the chord without a repeat flag. A
        // pending release identifies a repeat for terminals reporting key events.
        let is_held = self.kitty_held.iter().any(|(down, _)| crate::input::win32::same_key(&down.key, &keystroke.key));
        self.handle_key_down(&KeyDownEvent { keystroke, is_held, prefer_character_input: false }, window, cx);
    }

    pub fn release_keyboard(&mut self,cx:&mut gpui_kit::App) {
        self.completion.esc_meta = None;
        self.deferred_key = None;
        self.pending_archive = None;
        self.cancel_selection_drag();
        self.left_reported = false;
        self.right_press = None;
        self.middle_pressed = false;
        if self.kitty_held.is_empty(){return;}
        let held=std::mem::take(&mut self.kitty_held);
        self.session.update(cx,|session,cx|{
            for (key,recipients) in held.into_iter().rev(){ session.send_keyboard_release(&key,recipients,cx); }
        });
    }

    pub fn request_search_focus(&mut self, cx: &mut Context<Self>) {
        self.session.update(cx, |session, cx| session.set_search_open(true, cx));
        self.focus_search_pending = true;
        cx.notify();
    }

    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Text fields inside the terminal pane own their keyboard input.
        if !self.focus_handle.is_focused(window) && event.keystroke.key != "escape" {
            return;
        }
        if self.context_menu.is_some() {
            // The first event may arrive before the popup has painted its focus handles.
            window.prevent_default();
            cx.stop_propagation();
            if event.keystroke.key == "escape" {
                self.handle_chrome_action(TerminalChromeAction::CloseContextMenu, window, cx);
            }
            return;
        }
        if self.session.read(cx).zmodem_overwrite.is_some() {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                self.respond_zmodem_overwrite(
                    crate::engine::ZmodemOverwriteAction::Cancel,
                    false,
                    window,
                    cx,
                );
                window.prevent_default();
            }
            cx.stop_propagation();
            return;
        }
        if self.session.read(cx).osc52_read_prompt.is_some() {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                self.handle_chrome_action(TerminalChromeAction::RespondOsc52Read(false), window, cx);
                window.prevent_default();
            }
            cx.stop_propagation();
            return;
        }
        if self.session.read(cx).osc8_link_confirm.is_some() {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                self.handle_chrome_action(TerminalChromeAction::RespondOsc8Link(false), window, cx);
                window.prevent_default();
            }
            cx.stop_propagation();
            return;
        }
        if self.session.read(cx).osc7_setup_open {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                self.handle_chrome_action(TerminalChromeAction::DismissOsc7Setup, window, cx);
                window.prevent_default();
            }
            cx.stop_propagation();
            return;
        }
        if self.session.read(cx).osc7337_confirm.is_some() {
            if event.keystroke.key.eq_ignore_ascii_case("escape") {
                self.handle_chrome_action(
                    TerminalChromeAction::RespondOsc7337(crate::engine::Osc7337Decision::Deny),
                    window,
                    cx,
                );
                window.prevent_default();
            }
            cx.stop_propagation();
            return;
        }
        if netcatty_ui::overlay::is_context_menu_key(&event.keystroke) {
            window.prevent_default();
            cx.stop_propagation();
            let anchor = self.metrics.lock().bounds.center();
            self.open_canvas_menu(anchor, cx);
            return;
        }
        if let Some(upload)=&self.session.read(cx).file_upload {
            if event.keystroke.modifiers.control && event.keystroke.key == "c" { (upload.cancel)(); }
            cx.stop_propagation();
            return;
        }
        // Strict single-commit IME guard (#4304, #4655, #3568).
        if self.ime.should_suppress_keydown() {
            if !self.ime.is_composing() {
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }

        self.flush_previous_key(&event.keystroke, window, cx);
        let bindings = cx.try_global::<crate::input::font_zoom::Bindings>();
        let platform_defaults = bindings.is_none();
        let chord = bindings.map(|keys| keys.event_chord(&event.keystroke, window.modifiers().shift));
        let shortcut = chord.as_deref().unwrap_or(&event.keystroke);
        let bound = bindings
            .filter(|keys| keys.menu_scheme != netcatty_ui::prelude::NcHotkeyScheme::Disabled)
            .and_then(|keys| keys.application_action(shortcut));
        // The preview closes on Paste Selection, but the shortcut pastes the text
        // the user selected there before returning to the live buffer.
        // Capture before dismissal also for a rebound Ctrl+C so a visible
        // history selection protects against sending an unintended interrupt.
        let preview_text = if self.history_preview.is_some()
            && (bound == Some("paste-selection")
                || (event.keystroke.key.eq_ignore_ascii_case("c") && event.keystroke.modifiers.control)
                || (platform_defaults && event.keystroke.key.eq_ignore_ascii_case("x") && event.keystroke.modifiers.shift))
        {
            self.display_selection(cx)
        } else {
            None
        };
        if self.history_scroll_key(&event.keystroke, window, cx) || self.preview_key(shortcut,cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let (config, mode, has_selection) = {
            let s = self.session.read(cx);
            let tmode = s.engine.mode();
            let has_sel = s.engine.has_selection();
            (
                s.resolved_config(cx),
                tmode,
                has_sel,
            )
        };

        // Escape dismisses open menus/popovers/bars in strict priority order (never affects magnification).
        if event.keystroke.key.eq_ignore_ascii_case("escape") {
            if self.overflow_menu_open {
                self.overflow_menu_open = false;
                self.overflow_submenu = None;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.compose_popover.take().is_some() {
                self.compose_popover_query.clear();
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.highlight_popover_open {
                self.highlight_popover_open = false;
                self.hl_error = None;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.snippet_form.is_some() {
                self.cancel_snippet(window, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if self.compact_actions_open {
                self.compact_actions_open = false;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            // Escape belongs to the focused grid (e.g. Vim), even when the
            // shared find bar is visible. NativeSearchClose handles the field.

        }

        if self.has_ui_blocking_overlay() {
            return;
        }

        // Ordinary typing and modified Enter never restart a live or authenticating terminal.
        let has_blocking_overlay = {
            let s = self.session.read(cx);
            s.file_upload.is_some()
                || s.zmodem_overwrite.is_some()
                || s.script_banner.is_some()
                || s.osc52_read_prompt.is_some()
                || s.osc8_link_confirm.is_some()
                || s.osc7_setup_open
                || s.osc7337_confirm.is_some()
        };
        if !has_blocking_overlay
            && event.keystroke.key.eq_ignore_ascii_case("enter")
            && event.keystroke.modifiers == Default::default()
            && !event.is_held
            && self.request_enter_reconnect(cx)
        {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }

        let mods=event.keystroke.modifiers;
        let win32_epoch = self.session.read(cx).engine.win32_epoch();
        let enhanced_keyboard=win32_epoch.is_none() && config.kitty_keyboard_protocol && mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL);
        if self.password_assist_key(&event.keystroke, event.is_held, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if !enhanced_keyboard && self.handle_completion_key(event, window, cx) {window.prevent_default();cx.stop_propagation();return;}

        let key_phase = if event.is_held { crate::input::kitty::KeyPhase::Repeat } else { crate::input::kitty::KeyPhase::Press };
        // Electron handles urgent Ctrl+C before snippet and canvas bindings.
        // Enhanced Kitty sequences are regular chords, not legacy interrupts.
        let urgent_interrupt = !has_selection && preview_text.is_none()
            && event.keystroke.key.eq_ignore_ascii_case("c")
            && mods == (gpui_kit::Modifiers { control: true, ..Default::default() })
            && self.session.read(cx).status == SessionStatus::Connected
            && (win32_epoch.is_some() || crate::input::kitty::encode(
                &event.keystroke, mode, key_phase, config.alt_as_meta, config.kitty_keyboard_protocol,
            ).is_none_or(|sequence| sequence.as_bytes() == b"\x03"));
        if !urgent_interrupt && self.focus_handle.is_focused(window) {
            if let Some(id) = self.snippet_for_shortcut(&event.keystroke, cx) {
                self.activate_snippet_shortcut(&id, window, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        let zoom = cx.try_global::<crate::input::font_zoom::Bindings>().and_then(|b| b.key(shortcut));
        if !urgent_interrupt && self.dispatch_font_zoom(zoom, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }

        let bound = bound.filter(|_| !urgent_interrupt);
        let action = match bound {
            Some("copy") => {
                let mods = event.keystroke.modifiers;
                let plain_interrupt_or_super_c = event.keystroke.key.eq_ignore_ascii_case("c")
                    && (mods.control ^ mods.platform) && !mods.shift && !mods.alt;
                // A selected blank range still consumes Copy even when normalized
                // clipboard text is empty. Never send that chord to the terminal.
                (!plain_interrupt_or_super_c || has_selection || preview_text.is_some())
                    .then_some(TerminalChromeAction::CopySelection)
            }
            Some("paste") => Some(TerminalChromeAction::PasteClipboard),
            Some("paste-selection") => {
                self.paste_selection_key(preview_text, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            Some("select-all") => Some(TerminalChromeAction::SelectAll),
            Some("clear-buffer") => Some(TerminalChromeAction::ClearBuffer),
            Some("search-terminal") => {
                self.request_search_focus(cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            _ => None,
        };
        if let Some(action) = action {
            self.handle_chrome_action(action, window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if cfg!(target_os="macos") && mods.platform && !mods.alt && !mods.control && !mods.shift
            && !mode.contains(TermMode::ALT_SCREEN) && !enhanced_keyboard {
            let session=self.session.read(cx);
            let sensitive=session.active_prompt.is_some() || session.engine.sensitive_input.load(std::sync::atomic::Ordering::Acquire);
            let line_jump=match event.keystroke.key.as_str() {"left"=>Some(1),"right"=>Some(5),_=>None};
            if let Some(byte)=line_jump.filter(|_| !sensitive) {
                self.session.update(cx,|s,cx|s.send_input_local_only(Bytes::from(vec![byte]),cx));
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        // Search navigation lives on the search input. A visible search bar
        // must not steal F3 or Ctrl+G from a focused terminal application.
        if bound.is_some()
            && cfg!(target_os = "macos")
            && crate::input::is_mac_command_period_interrupt_chord(&event.keystroke)
        {
            return;
        }

        let enc_mode = KeyEncodingMode {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            kitty_mode: mode,
            key_phase,
            is_macos: cfg!(target_os = "macos"),
            has_selection,
        };

        // A local Ctrl+C without a copyable selection bypasses the normal write
        // queue. A broadcast peer still encodes the chord in its own mode.
        let mut stroke = crate::input::kitty::restore_shift(
            &event.keystroke,
            win32_epoch.is_none() && window.modifiers().shift
                && (mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL)
                    // macOS folds Shift into @, ^ and _ even in legacy mode.
                    || (enc_mode.is_macos && mods.control && mods.alt && !config.alt_as_meta)),
        );
        // GPUI on macOS translates key_char with Shift and Option but omits Caps Lock.
        // Correct printable text only, keeping the physical key and shortcuts intact.
        if enc_mode.is_macos && window.capslock().on && !mods.control && !mods.platform && !mods.alt {
            if let Some([letter @ b'a'..=b'z']) = stroke.key_char.as_deref().map(str::as_bytes) {
                stroke.to_mut().key_char = Some(char::from(letter.to_ascii_uppercase()).to_string());
            }
        }
        // Linux XKB can provide the physical ASCII fallback and the
        // actual non-ASCII commit together. Avoid encoding both as a Kitty
        // physical key press with an unrelated associated character.
        if let Some(text) = super::ime::remapped_text(&stroke) {
            self.replace_text_in_range(None, text, window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        let action = if urgent_interrupt {
            EncodedKeyAction::Interrupt
        } else {
            crate::input::win32::encode(&stroke, &config, enc_mode, platform_defaults, win32_epoch)
        };
        // Let the native input service deliver WM_CHAR before committing
        // punctuation to ConPTY. Stopping propagation here prevents it.
        if self.defer_punctuation(&stroke, enc_mode.key_phase, &action, event.prefer_character_input) {
            return;
        }
        if matches!(action, EncodedKeyAction::Interrupt)
            && cfg!(target_os = "macos")
            && crate::input::is_mac_command_period_interrupt_chord(&event.keystroke)
            && self.session.read(cx).status != SessionStatus::Connected
        {
            return;
        }
        match action {
            EncodedKeyAction::SendBytes(_) | EncodedKeyAction::Win32 { .. } | EncodedKeyAction::Interrupt => {
                window.prevent_default();
                cx.stop_propagation();
                if !enhanced_keyboard && win32_epoch.is_none()
                    && matches!(&action, EncodedKeyAction::SendBytes(data)
                        if super::scroll::native_key_scroll(&stroke, data, &config))
                {
                    self.wheel_scroll.cancel();
                    self.session.read(cx).engine.scroll_to_bottom();
                }
                let logical_action = match &action {
                    EncodedKeyAction::Win32 { logical, .. } if logical.as_ref() == [3] => EncodedKeyAction::Interrupt,
                    EncodedKeyAction::Win32 { logical, .. } => EncodedKeyAction::SendBytes(logical.clone()),
                    other => other.clone(),
                };
                self.observe_password_command(&logical_action,cx);
                let completion_input_data = match &logical_action {
                    EncodedKeyAction::SendBytes(b) if !b.is_empty() => Some(String::from_utf8_lossy(b).into_owned()),
                    EncodedKeyAction::Interrupt => Some("\x03".to_owned()),
                    _ => None,
                };
                if let Some(data) = completion_input_data {
                    self.note_completion_input(&data, cx);
                }
                let recipients=self.session.update(cx,|s,cx|s.send_keyboard_press(&stroke,enc_mode.key_phase,action,cx));
                if recipients.pending() {
                    if let Some((_,existing))=self.kitty_held.iter_mut().find(|(key,_)|crate::input::win32::same_key(&key.key, &event.keystroke.key)) {existing.merge(recipients);}else{self.kitty_held.push((stroke.into_owned(),recipients));}
                }
            }
            EncodedKeyAction::Paste => {
                window.prevent_default();
                cx.stop_propagation();
                self.paste_clipboard(false, window, cx);
            }
            EncodedKeyAction::PasteSelection => {
                window.prevent_default();
                cx.stop_propagation();
                self.paste_selection_key(preview_text, cx);
            }
            EncodedKeyAction::Copy => {
                self.pending_auto_copy = None;
                window.prevent_default();
                cx.stop_propagation();
                if let Some(text) = self.display_selection(cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            EncodedKeyAction::OpenSearch => {
                // Pressing Cmd+F / Ctrl+F while already open re-focuses search input via focus_token (#1789),
                // and stops propagation so the outer shell FocusSearchAction doesn't steal it.
                cx.stop_propagation();
                self.session.update(cx, |s, cx| s.set_search_open(true, cx));
                self.focus_search_pending = true;
                cx.notify();
            }
            EncodedKeyAction::Ignore => {
                // Shift alone requests the full-screen history preview earlier.
                // For mixed modifiers xterm scrolls only the active buffer,
                // after shortcuts and negotiated keyboard modes had priority.
                if mods.shift && matches!(event.keystroke.key.as_str(), "pageup" | "pagedown") {
                    window.prevent_default();
                    cx.stop_propagation();
                    let rows = self.session.read(cx).engine.dimensions().1.saturating_sub(1) as i32;
                    self.scroll_wheel_lines(if event.keystroke.key == "pageup" { rows } else { -rows }, cx);
                }
            }
        }
    }

    pub(super) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        if self.preview_mouse_down(event,cx) {cx.stop_propagation(); return;}
        let metrics = *self.metrics.lock();
        let (col, row) = metrics.pixel_to_cell(event.position);
        self.pending_archive = None;
        self.pending_link_click = None;
        if event.button == MouseButton::Left {
            self.cancel_selection_drag();
            // Extending an unchanged selection must neither replace a newer
            // clipboard item nor cancel an earlier copy still in its delay.
            if !event.modifiers.shift && event.click_count <= 3 {
                self.pending_auto_copy = None;
            }
            self.left_reported = false;
        }
        self.last_mouse_motion = None;
        let mode = self.session.read(cx).engine.mode();
        let mouse_mode = mode.intersects(TermMode::MOUSE_MODE);
        if self.pointer_down(event, mouse_mode, window, cx) {
            cx.stop_propagation();
            return;
        }

        // Dismiss open context menu and autocomplete popup on outside clicks (`04e-020`).
        self.close_completion_popup(cx);
        if self.context_menu.take().is_some() {
            cx.notify();
        }

        // xterm SelectionService uses Shift for incremental selection only
        // outside mouse reporting. TUI Shift-drag remains a fresh selection.
        if event.button == MouseButton::Left && event.modifiers.shift && !mouse_mode {
            self.selection_before_extension = self.session.read(cx).engine.selection_buffer_bounds();
            let side = if event.position.x < metrics.cell_bounds(col, row).center().x {
                Side::Left
            } else {
                Side::Right
            };
            if self.session.read(cx).engine.extend_selection(col, row, side) {
                self.selecting = true;
                self.select_started = None;
                self.hovered_link = None;
                cx.notify();
                return;
            }
        }

        if event.button == MouseButton::Left && event.click_count == 1 {
            // xterm resolves the modifier on release, independently of PTY reports.
            self.pending_link_click = self.activation_target(event.position, None, cx);
            if self.pending_link_click.is_none() && self.press_archive(event, mouse_mode, cx) {
                cx.stop_propagation();
                return;
            }
        }

        // Forward mouse events to TUI apps when mouse reporting is active (unless Shift held).
        let force_select = event.button == MouseButton::Left && if cfg!(target_os="macos") {
            event.modifiers.alt || (event.modifiers.shift && !event.modifiers.control && !event.modifiers.platform)
        } else {event.modifiers.shift};
        if mouse_mode && !force_select {
            let btn = match event.button {
                MouseButton::Left => TermMouseButton::Left,
                MouseButton::Middle => TermMouseButton::Middle,
                MouseButton::Right => TermMouseButton::Right,
                _ => return,
            };
            if event.button==MouseButton::Left {self.left_reported = true;}
            cx.notify(); // Install the window-level drag listener.
            self.report_button(btn, true, event.position, event.modifiers, cx);
            return;
        }

        if event.button == MouseButton::Left {
            // Shift reached here only when the incremental click above had
            // no anchor. Never create one on that click, even on a drag.
            // Keep link activation and forced TUI selections independent.
            if !mouse_mode && event.modifiers.shift {
                return;
            }
            // xterm only starts selections on click counts 1 through 3.
            // Later presses retain the triple-click anchor for dragging.
            if event.click_count > 3 {
                self.selection_before_extension = self.session.read(cx).engine.selection_buffer_bounds();
                self.selecting = self.session.read(cx).engine.selection_kind().is_some();
                cx.notify();
                return;
            }
            let mac = cfg!(target_os="macos");
            // xterm uses column mode only for single clicks. A double or
            // triple click still selects the word or line under Option.
            let column = event.click_count == 1
                && (event.modifiers.alt || (mac && mouse_mode && force_select))
                && !(mac && self.session.read(cx).resolved_config(cx).alt_as_meta);
            let sel_type = if column {
                SelectionType::Block
            } else {
                match event.click_count {
                    2 => SelectionType::Semantic,
                    3 => SelectionType::Lines,
                    _ => SelectionType::Simple,
                }
            };
            self.selecting = true;
            self.select_started=Some(std::time::Instant::now());
            let engine = &self.session.read(cx).engine;
            let (col, side) = if matches!(sel_type, SelectionType::Simple | SelectionType::Block) {
                engine.pointer_selection_edge(col, row, event.position.x > metrics.cell_bounds(col, row).center().x)
            } else {
                (col, Side::Left)
            };
            if sel_type != SelectionType::Semantic || self.selection_hover != Some((col,row))
                || !engine.select_hovered_link(col,row,None) {
                engine.start_selection(sel_type, col, row, side);
            }
            cx.notify();
        }
    }

    pub(super) fn observe_compose_height(session: &Entity<TerminalSessionEntity>, cx: &mut Context<Self>) {
        use crate::compose_height::ComposeHeight;
        let apply = |session: &Entity<TerminalSessionEntity>, cx: &mut Context<Self>| {
            if let Some(height) = cx.try_global::<ComposeHeight>().map(|h| h.pixels) {
                session.update(cx, |s,cx| {
                    if s.compose.height_px != height {
                        s.compose.height_px = height;
                        cx.notify();
                    }
                });
            }
        };
        apply(session,cx);
        cx.observe_global::<ComposeHeight>(move |v,cx| {
            if v.compose_resize_drag.is_none() {apply(&v.session,cx);}
        }).detach();
    }

    pub(super) fn drag_compose_height(&mut self, y: gpui_kit::Pixels, cx: &mut Context<Self>) {
        if let Some((start_y,start_height)) = self.compose_resize_drag {
            let height = clamp_compose_bar_height(start_height + start_y - f32::from(y));
            self.session.update(cx, |s,cx| {
                if s.compose.height_px != height {s.compose.height_px=height;cx.notify();}
            });
        }
    }

    pub(super) fn finish_compose_resize(&mut self, event:&MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        use crate::compose_height::ComposeHeight;
        if self.compose_resize_drag.is_none() {return;}
        self.drag_compose_height(event.position.y,cx);
        self.compose_resize_drag = None;
        let height = self.session.read(cx).compose.height_px;
        if let Some(pref) = cx.try_global::<ComposeHeight>() {
            if pref.pixels != height {
                match (pref.save)(height) {
                    Ok(()) => cx.global_mut::<ComposeHeight>().pixels=height,
                    Err(error) => { eprintln!("Could not save composer height: {error}"); }
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview_mouse_move(event,cx) {return;}
        self.cancel_moved_press(event);
        if self.compose_resize_drag.is_some() { return; }
        self.update_link_hover(event, cx);
        if !self.selecting {
            self.forward_mouse_motion(event,cx);
            return;
        }
        if self.hovered_link.take().is_some() {
            cx.notify();
        }
        self.drag_selection_to(event.position, cx);
    }

    pub(super) fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.compose_resize_drag.is_some() { return; }
        if !self.reports_button(event.button) && self.preview_mouse_up(event,cx){cx.stop_propagation();return;}
        self.last_mouse_motion = None;
        if self.pointer_up(event, window, cx) {cx.stop_propagation();return;}
        let pending_link = if event.button == MouseButton::Left {
            self.selection_scroll = None;
            if self.release_archive(event, window, cx) {
                cx.stop_propagation();
                return;
            }
            self.pending_link_click.take()
        } else {
            None
        };
        // Finish the PTY gesture before opening a browser or presenting an OSC 8 dialog.
        let reported = event.button == MouseButton::Left && std::mem::take(&mut self.left_reported);
        if reported {
            cx.notify();
            if !self.session.read(cx).engine.mode().intersects(TermMode::MOUSE_MODE) || self.selecting {
                return;
            }
            self.report_button(TermMouseButton::Left, false, event.position, event.modifiers, cx);
        }
        if let Some(detected) = pending_link {
            // Match URI and both endpoints, including wrapped lines. Identical text
            // at a different position must not activate a stale mouse-down.
            if self.activation_target(event.position, Some(event.modifiers), cx)
                .is_some_and(|live| live == detected)
            {
                self.selecting = false;
                self.select_started = None;
                self.hovered_link = None;
                self.session.read(cx).engine.clear_selection();
                if detected.is_osc8 {
                    self.session.update(cx, |s, cx| s.request_osc8_link_confirm(detected.uri, cx));
                } else {
                    self.open_detected_url(detected.uri, cx);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if reported { return; }

        if self.selecting && event.button == MouseButton::Left {
            self.selecting = false;
            let quick=self.select_started.take().is_some_and(|when|when.elapsed()<std::time::Duration::from_millis(500));
            if quick && event.button==MouseButton::Left && event.modifiers.alt {
                let session=self.session.read(cx);
                if !session.resolved_config(cx).alt_as_meta && session.engine.copy_selection(false).is_none_or(|s|s.encode_utf16().count()<=1) {
                    let (col, row) = self.application_metrics().pixel_to_cell(event.position);
                    let motion=session.engine.pointer_cursor_motion(col,row);
                    if !motion.is_empty(){self.session.update(cx,|s,cx|s.send_input(motion,cx));}
                    cx.notify();
                    return;
                }
            }
            let previous = self.selection_before_extension.take();
            if self.copies_pointer_selection(cx)
                && (previous.is_none() || previous != self.session.read(cx).engine.selection_buffer_bounds())
            {
                self.schedule_auto_copy(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn dispatch_font_zoom(&self, zoom: Option<crate::input::font_zoom::Zoom>, cx: &mut Context<Self>) -> bool {
        let Some((action, callback))=zoom.zip(self.callbacks.on_font_zoom.clone()) else { return false; };
        let id = self.session.read(cx).session_id.clone();
        cx.defer(move |cx|callback(&id,action,cx));
        true
    }

    pub(super) fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = &self.session.read(cx).engine;
        let mut mode = engine.mode();
        // X10 has no wheel listener. Keep passive history or alternate-screen arrows.
        if mode.contains(TermMode::MOUSE_REPORT_CLICK) && engine.x10_mouse() {
            mode.remove(TermMode::MOUSE_MODE);
        }
        let delta = match event.delta {
            ScrollDelta::Lines(pt) => pt.y,
            ScrollDelta::Pixels(pt) => f32::from(pt.y) / f32::from(self.metrics.lock().line_height).max(1.),
        };
        if self.history_scroll_wheel(event, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        // Electron removes the history overlay in the container's capture
        // listener. The event can still zoom, but its target is a sibling of
        // xterm: it cannot also send an arrow or mouse report to the live app.
        let dismissed_preview = self.history_preview.take().is_some();
        if dismissed_preview {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
        let zoom = cx.try_global::<crate::input::font_zoom::Bindings>()
            .and_then(|b| b.wheel(event.modifiers, delta));
        if self.dispatch_font_zoom(zoom, cx) || dismissed_preview {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if mode.intersects(TermMode::MOUSE_MODE | TermMode::ALT_SCREEN) {
            self.application_wheel(event, mode, delta, cx);
            window.prevent_default();
            cx.stop_propagation();
        } else {
            let lines = self.wheel_scroll.whole_lines(event, delta);
            if lines != 0 {
                self.scroll_wheel_lines(lines, cx);
            }
        }
    }
}
