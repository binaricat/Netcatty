use super::*;

#[derive(PartialEq)]
enum PasteOrigin {
    Direct,
    SelectionShortcut,
    Confirmed,
}

impl TerminalSessionEntity {
    pub fn copy_selection(&self) -> Option<String> {
        self.engine.copy_selection(self.config.normalize_text_on_copy)
    }

    /// TerminalLayer sends history rows through the focused snippet executor.
    /// History may originate in a remote file, so never trust embedded paste delimiters.
    pub fn insert_history_command(&mut self, text: &str, run: bool, cx: &mut Context<Self>) {
        if self.status != SessionStatus::Connected {
            return;
        }
        let command = crate::input::strip_zero_width(text).replace('\x1b', "\u{241b}");
        if command.is_empty() {
            return;
        }
        let payload = self.snippet_payload(&command, !run, false);
        let bytes = Bytes::from(payload.data);
        self.pending_initial_cwd = None;
        if !run {
            self.record_visible_command(&bytes);
        }
        let record = run && !self.snippet_input_is_sensitive() && self.engine.idle_prompt_visible();
        let version = self.compose.history_clear_version;
        let ack = self.write_quick_snippet(bytes, true, !run, cx);
        if record {
            cx.spawn(async move |this, cx| {
                if !ack.recv().await.unwrap_or(false) {
                    return;
                }
                let _ = this.update(cx, |session, _| {
                    if session.compose.history_clear_version == version
                        && !session.snippet_input_is_sensitive()
                    {
                        session.publish_history_command(&command);
                    }
                });
            })
            .detach();
        }
    }

    /// An archive gesture only inserts a draft in the pane under the pointer.
    pub(crate) fn insert_archive_draft(&mut self, text: &str, cx: &mut Context<Self>) {
        let mode = self.engine.mode();
        let crate::input::PasteOutcome::Ready(bytes) = crate::input::prepare_paste(
            text,
            mode.contains(TermMode::BRACKETED_PASTE),
            mode.contains(TermMode::ALT_SCREEN),
            &self.config,
            true,
        ) else {
            return;
        };
        if self.note_input_in_current_terminal(&bytes, cx) {
            self.sink.write_editable_command(bytes, self.snippet_input_is_sensitive());
        }
        cx.notify();
    }

    /// A clipboard file path or local image shortcut goes only to the originating terminal.
    pub fn paste_clipboard_local_bytes(&mut self, data: Bytes, cx: &mut Context<Self>) {
        self.write_local_desktop_input(data, cx);
    }

    pub(super) fn write_local_desktop_input(&mut self, data: Bytes, cx: &mut Context<Self>) -> bool {
        if self.status != SessionStatus::Connected || data.is_empty() {
            return false;
        }
        let sensitive = self.paste_is_sensitive();
        if !sensitive { self.note_typed_input(&data, cx); }
        // Paths and the local image Ctrl+V shortcut are direct writes, not
        // text pastes. Follow the printable-input or control-key preference.
        if self.config.scrolls_for_input(&data) { self.engine.scroll_to_bottom(); }
        self.sink.send_user_input(data, sensitive);
        cx.notify();
        true
    }

    pub(super) fn paste_is_sensitive(&self) -> bool {
        self.engine.sensitive_input.load(Ordering::Acquire)
            || matches!(&self.active_prompt, Some(prompt) if !matches!(prompt, TerminalPrompt::MultilinePasteConfirm { .. }))
    }

    pub fn paste_text(&mut self, text: &str, force_bypass_confirm: bool, cx: &mut Context<Self>) {
        if self.status == SessionStatus::Connected {
            let origin = if force_bypass_confirm { PasteOrigin::Confirmed } else { PasteOrigin::Direct };
            self.paste_with_privacy(text, origin, self.paste_is_sensitive(), cx);
        }
    }

    /// Only return a completion event for text actually sent by the local
    /// view. A review request and a sensitive paste must never expose bytes.
    pub(crate) fn paste_from_view(
        &mut self,
        text: &str,
        shortcut: bool,
        cx: &mut Context<Self>,
    ) -> Option<Bytes> {
        if self.status != SessionStatus::Connected {
            return None;
        }
        let origin = if shortcut { PasteOrigin::SelectionShortcut } else { PasteOrigin::Direct };
        self.paste_with_privacy(text, origin, self.paste_is_sensitive(), cx)
    }

    fn paste_with_privacy(&mut self, text: &str, origin: PasteOrigin, sensitive: bool, cx: &mut Context<Self>) -> Option<Bytes> {
        let mode = self.engine.mode();
        match crate::input::prepare_paste(
            text,
            mode.contains(TermMode::BRACKETED_PASTE),
            mode.contains(TermMode::ALT_SCREEN),
            &self.config,
            origin == PasteOrigin::Confirmed,
        ) {
            crate::input::PasteOutcome::NeedsConfirm { text, line_count, char_count } => {
                self.paste_sequence = self.paste_sequence.wrapping_add(1);
                self.active_prompt = Some(TerminalPrompt::MultilinePasteConfirm {
                    id: self.paste_sequence, text, line_count, char_count, sensitive,
                });
            }
            crate::input::PasteOutcome::Ready(bytes) => {
                if bytes.is_empty() { return None; }
                self.prepare_paste_echo(text, sensitive, cx);
                // xterm's term.paste triggers onUserInput, clearing the selection.
                // Only a synchronous keyboard gesture can restore it. A modal
                // confirmation or async clipboard read outlives that gesture.
                if origin == PasteOrigin::SelectionShortcut {
                    self.clear_typed_selection_if_needed(cx);
                } else {
                    self.engine.clear_selection();
                }
                // xterm's term.paste triggers native scrollOnUserInput before
                // onData. Disabling scrollOnPaste suppresses the later callback,
                // not this native scroll. Paced lines bypass term.paste entirely.
                if self.config.scroll_on_input || self.config.scroll_on_paste {
                    self.engine.scroll_to_bottom();
                }
                if !sensitive {
                    self.record_visible_command(&bytes);
                    self.note_typed_input(&bytes, cx);
                }
                self.sink.send_user_text(bytes.clone(), sensitive, crate::input::TextInputKind::Paste);
                self.engine.release_sensitive_on_submit(&bytes);
                if let Some(bus) = &self.broadcast {
                    bus.fan_out_user_input(&self.session_id, &bytes, sensitive, self.compose.allow_broadcast_during_password);
                }
                cx.notify();
                return (!sensitive).then_some(bytes);
            }
        }
        cx.notify();
        None
    }

    pub(crate) fn confirm_paste(&mut self, text: &str, paced: bool, cx: &mut Context<Self>) -> Option<Bytes> {
        let Some(TerminalPrompt::MultilinePasteConfirm { id, sensitive, .. }) = &self.active_prompt else { return None; };
        if *id != self.paste_sequence {
            return None;
        }
        let sensitive = *sensitive || self.paste_is_sensitive();
        self.active_prompt = None;
        cx.notify();
        if self.status != SessionStatus::Connected || text.is_empty() {
            return None;
        }
        if paced {
            self.send_paste_lines(text, sensitive, cx);
            return None;
        }
        self.paste_with_privacy(text, PasteOrigin::Confirmed, sensitive, cx)
    }

    /// Submit each line with the same acknowledgement and delay used by the paste confirmation.
    pub fn paste_line_by_line(&mut self, text: &str, cx: &mut Context<Self>) {
        self.send_paste_lines(text, self.paste_is_sensitive(), cx);
    }

    pub(super) fn send_paste_lines(&mut self, text: &str, sensitive: bool, cx: &mut Context<Self>) {
        if self.status != SessionStatus::Connected { return; }
        let mut cleaned = crate::input::strip_zero_width(text).replace("\r\n", "\n").replace('\r', "\n");
        if cleaned.is_empty() {
            return;
        }
        // Electron evaluates the whole edited payload once, including the
        // final Enter. Subsequent acknowledgements must not move the reader.
        if !cleaned.ends_with('\n') { cleaned.push('\n'); }
        if self.config.scrolls_for_input(cleaned.as_bytes()) {
            self.engine.scroll_to_bottom();
        }
        let lines = cleaned.split_terminator('\n').map(|line| Bytes::from(format!("{line}\r"))).collect();
        self.send_paced_lines(lines, PacedLines::Paste { sensitive }, None, cx);
    }

    pub(super) fn send_paced_lines(&mut self, lines: Vec<Bytes>, kind: PacedLines, approved: Option<&[String]>, cx: &mut Context<Self>) {
        let automated = matches!(kind, PacedLines::Snippet { .. });
        let (sensitive, broadcast) = match kind {
            PacedLines::Paste { sensitive } => (sensitive, true),
            PacedLines::Snippet { broadcast } => (self.snippet_input_is_sensitive(), broadcast),
        };
        // Acknowledgements may arrive after a redraw or the start of a new draft.
        // Capture only the source's verified shell input, never prefix the peer payload.
        let history_version = self.compose.history_clear_version;
        let draft = if !automated && !sensitive && self.on_history_command.is_some()
            && !self.engine.mode().contains(TermMode::ALT_SCREEN) {
            self.engine.completion_line().map(|(command, _, _)| command)
                .or_else(|| self.engine.idle_prompt_visible().then(String::new))
        } else {
            None
        };
        let source = Arc::clone(&self.sink);
        let version = source.advance_input_version();
        let mut targets = self.broadcast.as_ref().filter(|_| broadcast).map(|bus| {
            bus.begin_paced_targets(&self.session_id, sensitive, self.compose.allow_broadcast_during_password, approved)
        }).unwrap_or_default();
        cx.spawn(async move |this,cx| {
            for (index, bytes) in lines.into_iter().enumerate() {
                if index > 0 {
                    cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                }
                let Ok(Some((ack, private))) = this.update(cx, |session, cx| {
                    if session.status != SessionStatus::Connected || !Arc::ptr_eq(&source, &session.sink)
                        || source.input_version() != version {
                        return None;
                    }
                    let prompt_sensitive = kind.is_sensitive(session);
                    let private = sensitive || prompt_sensitive;
                    match kind {
                        PacedLines::Paste { .. } if !private => {
                            session.history_prompt = None;
                            session.note_typed_input(&bytes, cx);
                        }
                        PacedLines::Paste { .. } => {}
                        PacedLines::Snippet { .. } => {
                            if index > 0 && prompt_sensitive {
                                return None;
                            }
                            session.note_typed_input(&bytes, cx);
                            cx.notify();
                        }
                    }
                    let ack = if automated {
                        source.write_paced_automated_line(bytes.clone(), private)
                    } else {
                        source.write_paced_line(bytes.clone(), private)
                    };
                    Some((ack, private))
                }) else { break };
                if !ack.recv().await.unwrap_or(false) {
                    break;
                }
                let _ = this.update(cx, |session, cx| {
                    if session.status != SessionStatus::Connected || !Arc::ptr_eq(&source, &session.sink) {
                        return;
                    }
                    let sensitive = private || kind.is_sensitive(session);
                    if let Some(prefix) = &draft {
                        if !sensitive && session.compose.history_clear_version == history_version
                            && !session.engine.mode().contains(TermMode::ALT_SCREEN) {
                            let mut command = if index == 0 { prefix.clone() } else { String::new() };
                            command.push_str(std::str::from_utf8(&bytes).unwrap_or_default());
                            if !command.trim().is_empty() {
                                session.publish_history_command(command.trim());
                            }
                        }
                    }
                    if source.input_version() == version {
                        if let Some(bus) = &session.broadcast {
                            bus.send_paced_to_targets(&mut targets, &session.session_id, &bytes,
                                sensitive, session.compose.allow_broadcast_during_password, automated,
                                |peer| peer.update(cx, |dest, cx| dest.note_typed_input(&bytes, cx)));
                        }
                    }
                });
            }
        }).detach();
    }

    pub fn scroll_lines(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.engine.scroll_display(delta);
        cx.notify();
    }

    pub fn clear_scrollback(&mut self, cx: &mut Context<Self>) {
        self.engine.clear_scrollback();
        cx.notify();
    }

    pub fn clear_viewport(&mut self, cx: &mut Context<Self>) {
        let wipe = cx.try_global::<crate::input::ScrollPreferences>()
            .is_none_or(|prefs| prefs.clear_wipes_scrollback);
        if self.engine.clear_viewport(wipe) {
            cx.notify();
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.engine.select_all();
        cx.notify();
    }

    pub fn screen_snapshot_text(&self, max_rows: usize) -> String {
        self.engine.screen_snapshot_text(max_rows)
    }

    pub fn set_search_query(&mut self, query: String, cx: &mut Context<Self>) {
        if self.search.query == query { return; }
        self.search.query = query;
        self.update_search(cx);
    }

    pub(crate) fn update_search(&mut self, cx: &mut Context<Self>) {
        self.engine.find(&mut self.search, search::Step::Query);
        cx.notify();
    }

    pub fn search_next(&mut self, cx: &mut Context<Self>) {
        self.engine.find(&mut self.search, search::Step::Next);
        cx.notify();
    }

    pub fn search_prev(&mut self, cx: &mut Context<Self>) {
        self.engine.find(&mut self.search, search::Step::Previous);
        cx.notify();
    }

    pub fn submit_compose(&mut self, cx: &mut Context<Self>) {
        if let Some((cwd, root, _)) = &self.compose.staged_branch {
            if self.compose.branch_draft_status==Some(BranchDraftStatus::Sending) || self.compose.draft.trim().is_empty() {return;}
            if self.compose.draft.chars().any(|c| c < ' ' || c == '\u{7f}') {
                self.compose.branch_draft_status=Some(BranchDraftStatus::SingleLine);
            } else if self.cwd.as_ref()!=Some(cwd) || self.compose.context_worktree.as_ref()!=Some(root) {
                self.compose.branch_draft_status=Some(BranchDraftStatus::Unavailable);
            } else if let Some(command)=crate::compose_context::scope_draft(root,&self.compose.draft) {
                self.send_context_command(command,true,cx);
            }
            cx.notify();
            return;
        }
        let draft = std::mem::take(&mut self.compose.draft);
        if draft.is_empty() {
            return;
        }
        let id = self.compose.start_send();
        if self.status != SessionStatus::Connected {
            self.compose.finish_send(id, None);
            cx.notify();
            return;
        }
        let sensitive = self.active_prompt.is_some() || self.engine.sensitive_input.load(Ordering::Acquire);
        let at_shell_prompt = !sensitive && self.engine.idle_prompt_visible();
        let broadcast = self
            .compose_group()
            .is_some_and(|bus| bus.compose_target() && bus.has_multiple_members());
        if self.compose.multiline_mode == MultiLineRunMode::LineDelay
            && (draft.contains('\n') || draft.contains('\r'))
        {
            let payload = crate::broadcast_policy::build_terminal_command_payload(
                &draft,
                crate::broadcast_policy::CommandPayloadOptions {
                    no_auto_run: false,
                    multi_line_run_mode: MultiLineRunMode::LineDelay,
                    prefer_bracketed_paste: false,
                    term_bracketed_paste_mode: self.engine.mode().contains(TermMode::BRACKETED_PASTE),
                    disable_bracketed_paste: self.config.disable_bracketed_paste,
                },
            );
            if self.config.scrolls_for_input(payload.data.as_bytes()) {
                self.engine.scroll_to_bottom();
            }
            let chunks: Vec<Bytes> = payload
                .data
                .split_terminator(['\n', '\r'])
                .map(|line| Bytes::from(format!("{line}\r")))
                .collect();
            self.send_paced_lines(chunks, PacedLines::Snippet { broadcast }, None, cx);
            let eligible = !sensitive;
            if eligible && at_shell_prompt && self.compose.accepts_history_receipt(id) {
                self.publish_history_command(&draft);
            }
            self.compose.finish_send(id, eligible.then_some(draft));
            cx.notify();
            return;
        }
        let bytes = compose_payload(&draft, self.engine.mode().contains(TermMode::BRACKETED_PASTE));
        self.note_typed_input(&bytes, cx);
        if self.config.scrolls_for_input(&bytes) { self.engine.scroll_to_bottom(); }
        let local = self.sink.write_compose(bytes.clone(), sensitive);
        let peers = self.compose_group().filter(|bus| bus.compose_target() && bus.has_multiple_members())
            .map(|bus| bus.compose_peers(&self.session_id, &bytes, sensitive, self.compose.allow_broadcast_during_password))
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let mut record = local.recv().await.unwrap_or(false) && !sensitive;
            for (was_sensitive, guard, receipt) in peers {
                if receipt.recv().await.unwrap_or(false) && (was_sensitive || guard.is_some_and(|v| v.load(Ordering::Acquire))) {
                    record = false;
                }
            }
            let _ = this.update(cx, |session, cx| {
                let eligible = record && session.active_prompt.is_none() && !session.engine.sensitive_input.load(Ordering::Acquire);
                if eligible && at_shell_prompt && session.compose.accepts_history_receipt(id) {session.publish_history_command(&draft);}
                session.compose.finish_send(id, eligible.then_some(draft));
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn set_compose_visibility(&mut self, open: bool) {
        if self.compose.open && !open {
            self.cancel_branch_draft();
            self.compose.leave_history_walk();
            self.compose.draft.clear();
            self.compose.editor_generation = self.compose.editor_generation.wrapping_add(1);
        }
        self.compose.open = open;
    }

    pub fn set_compose_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let shared = cx.global::<crate::backend::TerminalComposePreference>();
        if shared.open != open {
            let save = shared.save.clone();
            cx.global_mut::<crate::backend::TerminalComposePreference>().open = open;
            if let Some(save) = save {save(open);}
        }
        self.set_compose_visibility(open);
        if open { self.refresh_compose_context(false, cx); }
        cx.notify();
    }

    pub fn set_search_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let shared = cx.global::<crate::backend::TerminalSearchPreference>();
        if shared.open != open {
            if let Some(save) = &shared.save { save(open); }
            cx.global_mut::<crate::backend::TerminalSearchPreference>().open = open;
        }
        self.search.open = open;
        if open { self.search.focus_token = self.search.focus_token.wrapping_add(1); }
        cx.notify();
    }

    /// Close search and clear search highlights cleanly (`useTerminalSearch.ts`).
    pub fn close_search(&mut self, cx: &mut Context<Self>) {
        self.search.reset();
        self.engine.clear_selection();
        self.set_search_open(false, cx);
    }

    pub fn compose_history_prev(&mut self, cx: &mut Context<Self>) -> String {
        self.compose.history_prev();
        let val = self.compose.draft.clone();
        cx.notify();
        val
    }

    pub fn compose_history_next(&mut self, cx: &mut Context<Self>) -> String {
        self.compose.history_next();
        let val = self.compose.draft.clone();
        cx.notify();
        val
    }

    pub fn submit_auth_prompt(
        &mut self,
        values: Vec<String>,
        remember: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let submitted = resolve_auth_prompt_submit(&mut self.active_prompt, values, remember);
        cx.notify();
        submitted
    }

    pub fn dismiss_prompt(&mut self, cx: &mut Context<Self>) {
        resolve_auth_prompt_dismiss(&mut self.active_prompt);
        cx.notify();
    }
}


/// Validate a regex pattern and build a custom `KeywordHighlightRule`.
pub fn validate_and_build_keyword_rule(
    label: &str,
    pattern: &str,
    color: &str,
) -> Result<KeywordHighlightRule, String> {
    let trimmed_label = super::trim_highlight_field(label);
    let trimmed_pattern = super::trim_highlight_field(pattern);
    if trimmed_label.is_empty() {
        return Err("Rule label cannot be empty".to_string());
    }
    if trimmed_pattern.is_empty() {
        return Err("Regex pattern cannot be empty".to_string());
    }
    Regex::new(trimmed_pattern).map_err(|e| format!("Invalid regex: {e}"))?;
    let trimmed_color = color.trim();
    if parse_hex_hsla(trimmed_color).is_none() {
        return Err("Color must be a valid hex value (e.g. #F87171)".to_string());
    }
    Ok(KeywordHighlightRule {
        id: format!("custom-{}", uuid::Uuid::new_v4()),
        label: trimmed_label.to_string(),
        patterns: vec![trimmed_pattern.to_string()],
        color: trimmed_color.to_string(),
        enabled: true,
        customized: true,
    })
}

/// Submit values for an interactive auth prompt (`Password`, `Passphrase`, `KeyboardInteractive`),
/// sending the answer through its oneshot responder channel and clearing `prompt`.
pub fn resolve_auth_prompt_submit(
    prompt: &mut Option<TerminalPrompt>,
    values: Vec<String>,
    remember: bool,
) -> bool {
    let Some(active) = prompt.take() else {
        return false;
    };
    match active {
        TerminalPrompt::Password { respond,username, .. } => {
            let answer = values.into_iter().next().unwrap_or_default();
            let _ = respond.try_send(Some(netcatty_domain::ssh_login::SshLogin::password(username,answer,remember)));
            true
        }
        TerminalPrompt::Passphrase { respond, .. } => {
            let answer = values.into_iter().next().unwrap_or_default();
            let _ = respond.try_send(Some((answer, remember)));
            true
        }
        TerminalPrompt::KeyboardInteractive {
            prompts,
            save_password,
            respond,
            ..
        } => {
            let mut padded = values;
            padded.resize(prompts.len(), String::new());
            if remember {
                if let Some(pw_idx) = first_password_prompt_index(&prompts) {
                    if let Some(pw) = padded.get(pw_idx).filter(|p| !p.is_empty()) {
                        if let Some(tx) = save_password {
                            let _ = tx.try_send(pw.clone());
                        }
                    }
                }
            }
            let _ = respond.try_send(Some(padded));
            true
        }
        TerminalPrompt::FidoPrompt {
            request_id,
            kind,
            title,
            message,
            key_name,
            notification_only,
            reason,
            allow_password_fallback,
            respond,
        } => {
            let val = values.into_iter().next().unwrap_or_default();
            if !fido_can_submit(kind, notification_only, false, &val) {
                *prompt = Some(TerminalPrompt::FidoPrompt {
                    request_id,
                    kind,
                    title,
                    message,
                    key_name,
                    notification_only,
                    reason,
                    allow_password_fallback,
                    respond,
                });
                return false;
            }
            let payload = match kind {
                FidoPromptKind::Recovery => {
                    if val == "fallback" {
                        "fallback".to_string()
                    } else {
                        "retry".to_string()
                    }
                }
                FidoPromptKind::Touch | FidoPromptKind::Confirm => String::new(),
                FidoPromptKind::Pin => val,
            };
            let _ = respond.try_send(Some(payload));
            true
        }
        other => {
            *prompt = Some(other);
            false
        }
    }
}

/// Dismiss an active prompt cleanly, signaling cancellation/rejection to any waiting responder.
pub fn resolve_auth_prompt_dismiss(prompt: &mut Option<TerminalPrompt>) {
    let Some(active) = prompt.take() else {
        return;
    };
    match active {
        TerminalPrompt::HostKeyVerify { respond, .. } => {
            let _ = respond.try_send(crate::backend::HostKeyDecision::Reject);
        }
        TerminalPrompt::Password { respond, .. } => { let _=respond.try_send(None); }
        TerminalPrompt::Passphrase { respond, .. } => {
            let _ = respond.try_send(None);
        }
        TerminalPrompt::KeyboardInteractive { respond, .. } => {
            let _ = respond.try_send(None);
        }
        TerminalPrompt::FidoTouch { cancel, .. } => {
            let _ = cancel.try_send(());
        }
        TerminalPrompt::FidoPrompt { respond, .. } => {
            let _ = respond.try_send(None);
        }
        TerminalPrompt::MultilinePasteConfirm { .. } => {}
    }
}
