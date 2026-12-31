use super::*;

impl TerminalView {
    /// Imperative close handle matching `TerminalAutocomplete.tsx:41-46,161-171` (`04e-002`, `04e-020`).
    pub fn close_completion_popup(&mut self, cx: &mut Context<Self>) {
        if self.completion.suggestions.is_empty()
            && self.completion.ghost.is_none()
            && self.completion.folders.is_empty()
        {
            return;
        }
        let line = self.completion.visible_line.clone();
        self.completion.tracker.preview_active = false;
        self.completion.tracker.ghost.hide();
        if line.is_empty() {
            self.completion.clear();
        } else {
            self.completion.dismiss(line);
        }
        cx.notify();
    }

    /// Imperative reposition handle matching `repositionRef` (`04e-002`, `04e-154`).
    /// Skips re-render when the popup and ghost overlay are both closed.
    pub fn reposition_completion_popup(&mut self, cx: &mut Context<Self>) {
        if !self.completion.suggestions.is_empty() || self.completion.ghost.is_some() {
            cx.notify();
        }
    }

    /// Whether the autocomplete popup currently displays suggestions (`04e-002`).
    pub fn is_completion_popup_open(&self) -> bool {
        !self.completion.suggestions.is_empty()
    }

    /// Imperative sudo inline-hint bridge matching `sudoHintRef` (`04e-002`).
    pub fn set_completion_sudo_hint_active(&mut self, active: bool, cx: &mut Context<Self>) -> bool {
        let (changed, is_armed) = self.password_assist.set_hint_active(active);
        if changed {
            cx.notify();
        }
        is_armed
    }

    pub(in crate::view) fn note_completion_input(&mut self, data: &str, cx: &mut Context<Self>) {
        let prefs = cx.try_global::<Preferences>().cloned().unwrap_or_default();
        let cols = self.session.read(cx).engine.dimensions().0.max(1);
        let engine = Arc::clone(&self.session.read(cx).engine);
        let mac_cwd = self.session.read(cx).cwd.clone();
        let outcome = self.completion.tracker.handle_input(
            data,
            prefs.enabled,
            prefs.popup,
            prefs.ghost,
            prefs.min_chars,
            cols,
            |buf, reliable| engine.aligned_prompt(buf, reliable, mac_cwd.as_deref()),
        );
        self.completion.query_suppressed = !outcome.schedule_fetch;
        if outcome.clear_state {
            self.completion.clear();
            self.completion.dismissed = None;
        } else if let Some(sync_input) = outcome.sync_popup_input {
            let reconciled = crate::autocomplete_runtime::reconcile_autocomplete_suggestions(
                &self.completion.suggestions,
                sync_input.as_deref(),
            );
            if reconciled.is_empty() {
                self.completion.suggestions.clear();
                self.completion.selected = None;
                self.completion.folders.clear();
                self.completion.focused_folder = None;
            } else if reconciled.len() != self.completion.suggestions.len() {
                self.completion.suggestions = reconciled;
                self.completion.selected = None;
                self.completion.folders.clear();
                self.completion.focused_folder = None;
            }
        }
        // Ghost mode and popup mode are exclusive. A ghost still needs the
        // synchronously updated anchor while the shell is echoing input.
        if prefs.ghost && self.completion.ghost.is_some() {
            let ghost = &self.completion.tracker.ghost;
            self.completion.ghost = ghost.full_suggestion.clone();
            if ghost.visible {
                self.completion.pending_echo = Some((ghost.current_input.clone(), Instant::now()));
            } else {
                self.completion.pending_echo = None;
            }
        }
    }

    pub(super) fn completion_input(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<(String, usize, usize)> {
        let s = self.session.read(cx);
        if !self.focus_handle.is_focused(window)
            || self.dimmed
            || self.ime.marked_text().is_some()
            || self.context_menu.is_some()
            || self.compose_popover.is_some()
            || self.snippet_form.is_some()
            || s.active_prompt.is_some()
            || s.is_awaiting_user_input
            || s.status != SessionStatus::Connected
        {
            return None;
        }
        let prompt_text = s.engine.current_cursor_line_text();
        if crate::prompt_security::should_block_autocomplete_for_sensitive_prompt(
            s.engine.is_sensitive_input(),
            Some(s.engine.sensitive_input_source()),
            &prompt_text,
        ) {
            return None;
        }
        s.engine
            .completion_line()
            .filter(|_| s.sink.completion_shell_active())
    }
    pub(super) fn current_completion_query(&self, cx: &App) -> Option<String> {
        let session = self.session.read(cx);
        let tracker = &self.completion.tracker;
        let live = session.engine.aligned_prompt(
            &tracker.typed_input_buffer, tracker.typed_buffer_reliable, session.cwd.as_deref(),
        );
        crate::autocomplete_prompt::resolve_autocomplete_query_input(
            &live.prompt, &tracker.typed_input_buffer, tracker.typed_buffer_reliable,
        )
    }

    pub(super) fn accept_completion(
        &mut self,
        index: usize,
        execute: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(choice) = self.completion.suggestions.get(index).cloned() else {
            return false;
        };
        let Some((line, _, _)) = self.completion_input(window, cx) else {
            return false;
        };
        if line != self.completion.visible_line {
            return false;
        }
        // Re-detect live prompt before accepting (`insertSuggestion`, `04e-158`).
        let aligned = {
            let s = self.session.read(cx);
            s.engine.aligned_prompt(
                &self.completion.tracker.typed_input_buffer,
                self.completion.tracker.typed_buffer_reliable,
                s.cwd.as_deref(),
            )
        };
        if !aligned.prompt.is_at_prompt {
            return false;
        }
        if let Some(id) = choice.snippet {
            if !self.session.update(cx, |s, cx| {
                // The catalogue and host scope can change while suggestions are visible.
                let options = cx.try_global::<crate::compose_snippets::Library>()
                    .and_then(|lib| lib.options.get(&id));
                if !s.can_replace_completion_line()
                    || !s.compose.available_snippets.iter().any(|snippet| {
                        snippet.id == id && snippet.label == choice.label && snippet.command == choice.detail
                    })
                    || options.is_some_and(|opt| !opt.visible_on_host(
                        s.host_id.as_deref(), s.completion_group.as_deref(),
                    ))
                {
                    return false;
                }
                let erase = crate::autocomplete::snippets::erase_sequence(
                    &line, &choice.label, &aligned.prompt.prompt_text, s.completion_os,
                    options.is_some_and(|opt| opt.automation),
                );
                if let Some(bytes) = erase {
                    // Only the initiating pane contains the typed prefix.
                    s.send_input_local_only(Bytes::from(bytes), cx);
                    true
                } else {
                    s.replace_completion_line(&line, "", cx)
                }
            }) {
                // Enter selected this row. A stale selection must not submit the draft.
                self.close_completion_popup(cx);
                return true;
            }
            self.completion.tracker.typed_input_buffer.clear();
            self.completion.tracker.typed_buffer_reliable = true;
            self.completion.tracker.preview_active = false;
            self.completion.tracker.last_accepted_command = None;
            self.completion.clear();
            self.activate_snippet(&id, true, window, cx);
        } else {
            if !self.session.update(cx, |s, cx| {
                s.replace_completion_line_with_execute(&line, &choice.text, execute, cx)
            }) {
                return false;
            }
            if execute {
                let (host_key, os) = {
                    let s = self.session.read(cx);
                    (s.completion_host_key(), s.completion_os)
                };
                let now = chrono::Utc::now().timestamp_millis();
                netcatty_domain::completion_history::record(
                    &mut self.callbacks.completion_history.borrow_mut(),
                    &choice.text,
                    &host_key,
                    os,
                    now,
                );
                self.completion.tracker.typed_input_buffer.clear();
                self.completion.tracker.last_accepted_command = None;
                self.completion.tracker.suppress_next_enter_record = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let _ = this.update(cx, |v, _| {
                        v.completion.tracker.suppress_next_enter_record = false;
                    });
                })
                .detach();
            } else {
                self.completion.tracker.typed_input_buffer = choice.text.clone();
                self.completion.tracker.last_accepted_command = Some(choice.text.clone());
            }
            self.completion.tracker.typed_buffer_reliable = true;
            self.completion.tracker.preview_active = false;
            self.completion.tracker.ghost.hide();
            self.completion.dismiss(choice.text);
        }
        cx.notify();
        true
    }
    pub(in crate::view) fn handle_completion_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let meta = if matches!(key, "shift" | "control" | "alt" | "meta" | "platform" | "escape") {
            None
        } else {
            self.completion.esc_meta.take()
        };
        let Some((line, _, _)) = self.completion_input(window, cx) else {
            return false;
        };
        let prefs = cx.try_global::<Preferences>().cloned().unwrap_or_default();
        if prefs.enabled
            && meta.is_some_and(|t| t.elapsed() < Duration::from_millis(500))
            && !mods.control && !mods.alt && !mods.platform
        {
            // Readline yank-last-arg rewrites the line outside our typed buffer.
            // Use the layout character: Shift+period is '>', not Meta+period.
            let text = event.keystroke.key_char.as_deref().unwrap_or(key);
            let sequence = match text {
                "." if !mods.shift => Some("\x1b."),
                "_" => Some("\x1b_"),
                _ => None,
            };
            if let Some(sequence) = sequence {
                self.note_completion_input(sequence, cx);
                self.session.update(cx, |s, cx| {
                    s.send_input_local_only(Bytes::from_static(sequence.as_bytes()), cx)
                });
                return true;
            }
        }
        if prefs.enabled && prefs.ghost && key == "right" && !mods.shift && !mods.platform {
            return self.accept_ghost(&line, mods.alt || mods.control, cx);
        }
        if !prefs.enabled
            || (self.completion.suggestions.is_empty() && self.completion.ghost.is_none())
        {
            return false;
        }
        let plain = !mods.alt && !mods.control && !mods.platform && !mods.shift;
        let shift_enter_newline_enabled = cx
            .try_global::<crate::input::KeyboardPreferences>()
            .map_or(true, |k| k.shift_enter.is_some());
        let confirm = crate::autocomplete_runtime::is_autocomplete_confirm_enter(
            key,
            mods.control,
            mods.platform,
            mods.alt,
            mods.shift,
            shift_enter_newline_enabled,
        );
        let tab = key == "tab" && !mods.alt && !mods.control && !mods.platform;
        // Editing a focused directory starts a new query, even when the
        // shortened input still matches every suggestion in the parent menu.
        // Invalidate child listings before the shell echoes the edit.
        if self.completion.focused_folder.is_some()
            && (matches!(key, "backspace" | "delete" | "home" | "end" | "space")
                || key.chars().count() == 1)
        {
            self.completion.tracker.preview_active = false;
            self.completion.clear();
            cx.notify();
            return false;
        }
        let pending = line != self.completion.visible_line;
        if pending {
            let navigation = plain && matches!(key, "up" | "down" | "escape" | "left" | "right");
            let folder_accept = self.completion.focused_folder.is_some() && (confirm || tab);
            if !prefs.popup || self.completion.suggestions.is_empty()
                || !(navigation || folder_accept) || !self.completion.preview_echo_pending(&line)
            {
                return false;
            }
        }
        if prefs.popup && (plain || confirm || tab) && self.folder_key(key, &line, window, cx) {
            return true;
        }
        if tab {
            self.completion.dismiss(line);
            return false;
        }
        if prefs.popup && !self.completion.suggestions.is_empty() && confirm {
            if let Some(i) = self.completion.selected {
                let preview_disabled = {
                    let s = self.session.read(cx);
                    s.is_network_device || !s.can_replace_completion_line()
                };
                if self.completion.suggestions[i].snippet.is_some() {
                    self.completion.tracker.preview_active = false;
                    return self.accept_completion(i, false, window, cx);
                }
                if preview_disabled {
                    self.completion.tracker.preview_active = false;
                    return self.accept_completion(i, true, window, cx);
                }
            }
            self.completion.tracker.preview_active = false;
            self.completion.dismiss(line);
            return false;
        }
        if !prefs.popup || self.completion.suggestions.is_empty() || !plain {
            return false;
        }
        if matches!(key, "up" | "down") {
            let n = self.completion.suggestions.len() as isize;
            let old = self.completion.selected.map_or(-1, |i| i as isize);
            let next = if key == "down" {
                if old + 1 == n {
                    -1
                } else {
                    old + 1
                }
            } else if old < 0 {
                n - 1
            } else {
                old - 1
            };
            self.completion.selected = usize::try_from(next).ok();
            self.completion.hovered = None;
            let baseline = self.completion.baseline.clone();
            let selected_is_snippet = self
                .completion
                .selected
                .and_then(|i| self.completion.suggestions.get(i))
                .is_some_and(|s| s.snippet.is_some());
            let candidate = self
                .completion
                .selected
                .map(|i| &self.completion.suggestions[i])
                .filter(|s| s.snippet.is_none())
                .map(|s| s.text.as_str())
                .unwrap_or(&baseline)
                .to_string();
            if self.session.update(cx, |s, cx| {
                s.preview_completion_line(&line, &self.completion.visible_line, &candidate, cx)
            }) {
                let is_preview = self.completion.selected.is_some()
                    && !selected_is_snippet
                    && candidate != baseline;
                self.completion.pending_echo = Some((candidate.clone(), Instant::now()));
                self.completion.visible_line = candidate.clone();
                self.completion.tracker.typed_input_buffer = candidate.clone();
                self.completion.tracker.typed_buffer_reliable = true;
                self.completion.tracker.preview_active = is_preview;
                self.completion.tracker.last_accepted_command = is_preview.then_some(candidate);
            }
            self.completion.folders.clear();
            if let Some(i) = self.completion.selected {
                self.open_completion_folder(self.completion.suggestions[i].clone(), 0, false, cx);
                self.completion.scroll.scroll_to_item(i)
            }
            self.reposition_completion_popup(cx);
            return true;
        }
        if key == "escape" {
            let base = self.completion.baseline.clone();
            if self.completion.tracker.preview_active {
                self.session.update(cx, |s, cx| {
                    s.preview_completion_line(&line, &self.completion.visible_line, &base, cx)
                });
            }
            self.completion.tracker.typed_input_buffer = base.clone();
            self.completion.tracker.typed_buffer_reliable = true;
            self.completion.tracker.preview_active = false;
            self.completion.tracker.last_accepted_command = None;
            self.completion.tracker.ghost.hide();
            self.completion.dismiss(base);
            self.completion.esc_meta = Some(Instant::now());
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn cancel_completion_hover_clear(&mut self) {
        self.completion.hover_clear_at = None;
    }

    /// Keep the hovered row for 400ms so the pointer can cross into the detail panel (`04e-017`).
    pub(super) fn arm_completion_hover_clear(&mut self, cx: &mut Context<Self>) {
        self.completion.hover_clear_at = Some(Instant::now() + Duration::from_millis(400));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |view, cx| {
                if view.completion.hover_clear_at.is_some_and(|deadline| deadline <= Instant::now()) {
                    view.completion.hovered = None;
                    view.completion.hover_clear_at = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

}
