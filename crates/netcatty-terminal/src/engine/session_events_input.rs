use super::*;

impl TerminalSessionEntity {
    pub(crate) fn set_pane_focus(&mut self, focused: bool) {
        if self.pane_focused_in_active_window == focused {
            return;
        }
        self.pane_focused_in_active_window = focused;
        if self.status == SessionStatus::Connected && self.engine.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.sink.send_bytes(Bytes::from_static(if focused { b"\x1b[I" } else { b"\x1b[O" }));
        }
    }

    pub(super) fn apply_backend_event(&mut self, event: TerminalByteEvent, cx: &mut Context<Self>) {
        match event {
            TerminalByteEvent::InitialLocalCwd(_) | TerminalByteEvent::Cwd(_)
                if matches!(self.status, SessionStatus::Disconnected | SessionStatus::Error) => return,
            TerminalByteEvent::StartupCancelled => {
                self.startup_task = None;
                self.pending_startup = None;
            }
            TerminalByteEvent::StartupReady { mut command, session_override, delay_ms } => {
                if self.snippet_replaces_startup {
                    return;
                }
                if let Some(resolve) = &self.resolve_local_startup {
                    let Some((updated, line_delay)) = resolve(cx) else { return };
                    command = updated;
                    self.startup_line_delay = line_delay;
                }
                if self.status == SessionStatus::Connected {
                    self.schedule_startup(command, session_override, delay_ms, cx);
                } else if matches!(self.status, SessionStatus::Connecting | SessionStatus::Reconnecting) {
                    self.pending_startup = Some((command, session_override, delay_ms));
                }
            }
            TerminalByteEvent::Output { bytes, .. } | TerminalByteEvent::LocalEcho(bytes) => {
                self.engine.feed_bytes(&bytes);
            }
            TerminalByteEvent::TelnetEchoMode { local_echo, .. } => {
                self.telnet_local_echo = local_echo;
            }
            TerminalByteEvent::Status(status) => {
                if status == SessionStatus::Connected && self.protocol == "local" {
                    // The local bridge restores a POSIX cwd as its first PTY write,
                    // before startup commands. A missing directory leaves the shell in its launch cwd.
                    if let Some(path) = self.pending_initial_cwd.take() {
                        if let Some(command) = crate::compose_context::initial_directory_command(&path) {
                            self.engine.note_prompt_submission(&command);
                            self.sink.send_bytes(Bytes::from(format!("{command}\r")));
                        }
                    }
                }
                self.set_status(status, cx);
                return;
            }
            TerminalByteEvent::ConnectionProgress(progress) => {
                self.apply_connection_progress(progress);
            }
            TerminalByteEvent::Distro(distro) => {
                self.distro = distro;
            }
            TerminalByteEvent::Stats(stats) => {
                self.stats = Some(stats);
            }
            TerminalByteEvent::Title(title) => {
                self.update_reported_title(Some(title), cx);
            }
            TerminalByteEvent::InitialLocalCwd(cwd) => {
                // A boot-time process sample can populate a fresh terminal display.
                // It does not replace a restored snapshot or a later renderer report.
                if self.cwd.is_none() && !self.local_cwd_probe.skip_initial {
                    let listing = self.compose.directory_loading;
                    self.apply_cwd_sample(Some(cwd), None);
                    // The boot sample invalidates the context requested on connect.
                    if self.compose.open && self.cwd.is_some() {
                        self.refresh_compose_context(listing, cx);
                    }
                }
            }
            TerminalByteEvent::Cwd(cwd) => {
                // Transport snapshots are backend samples, not OSC 7 signals.
                // They must not suppress a scheduled strict probe or supersede it.
                if matches!(self.local_cwd_probe.source,
                    Some(local_cwd::CwdSource::Osc7 | local_cwd::CwdSource::BackendStrict))
                    || !crate::compose_context::valid_posix_path(&cwd)
                {
                    return;
                }
                let previous = self.compose.context_revision;
                let listing = self.compose.directory_loading;
                self.set_observed_cwd(Some(cwd));
                if self.compose.open && self.compose.context_revision != previous {
                    self.refresh_compose_context(listing, cx);
                }
            }
            TerminalByteEvent::Prompt(prompt) => {
                match &prompt {
                    TerminalPrompt::HostKeyVerify {
                        hostname, key_type, ..
                    } => {
                        self.is_awaiting_user_input = true;
                        self.push_connection_log(format!(
                            "Host key verification required for {hostname} ({key_type})."
                        ));
                    }
                    TerminalPrompt::Password { reason, .. } => {
                        use netcatty_domain::ssh_login::LoginPromptReason;
                        let messages = netcatty_ui::i18n::Messages::current(cx);
                        self.auth_retry_message = match reason {
                            LoginPromptReason::Missing => None,
                            LoginPromptReason::Rejected => {
                                self.push_connection_log(messages.text("terminal.auth.retryLog"));
                                Some(messages.text("terminal.auth.retryMessage").to_owned())
                            }
                            LoginPromptReason::Unavailable => {
                                let message = messages.text("terminal.auth.credentialsUnavailable");
                                self.push_connection_log(message);
                                Some(message.to_owned())
                            }
                        };
                        self.is_awaiting_user_input = true;
                        self.push_connection_log("Waiting for login credentials.");
                    }
                    TerminalPrompt::Passphrase { key_label, .. } => {
                        self.is_awaiting_user_input = true;
                        self.push_connection_log(format!(
                            "Waiting for passphrase for SSH key {key_label}."
                        ));
                    }
                    TerminalPrompt::KeyboardInteractive { .. } => {
                        self.is_awaiting_user_input = true;
                        self.push_connection_log("Waiting for keyboard-interactive response.");
                    }
                    TerminalPrompt::FidoTouch { .. } => {
                        self.is_awaiting_user_input = true;
                        self.push_connection_log("Waiting for security key touch.");
                    }
                    TerminalPrompt::FidoPrompt { kind, key_name, .. } => {
                        self.is_awaiting_user_input = true;
                        let key_desc = key_name.as_deref().unwrap_or("FIDO2 security key");
                        let log = match kind {
                            FidoPromptKind::Pin => format!("Waiting for FIDO2 PIN for {key_desc}."),
                            FidoPromptKind::Touch | FidoPromptKind::Confirm => {
                                format!("Waiting for security key touch ({key_desc}).")
                            }
                            FidoPromptKind::Recovery => {
                                format!("Security key authentication needs recovery ({key_desc}).")
                            }
                        };
                        self.push_connection_log(log);
                    }
                    TerminalPrompt::MultilinePasteConfirm { .. } => {}
                }
                self.active_prompt = Some(prompt);
            }
            TerminalByteEvent::ClearPrompt { request_id } => {
                let should_clear = match &self.active_prompt {
                    Some(TerminalPrompt::FidoTouch { .. }) => true,
                    Some(TerminalPrompt::FidoPrompt {
                        request_id: active_id,
                        ..
                    }) => request_id.is_empty() || active_id == &request_id,
                    _ => false,
                };
                if should_clear {
                    self.active_prompt = None;
                    self.is_awaiting_user_input = false;
                }
            }
            TerminalByteEvent::Exited(exit) => {
                self.exit_code = exit.code();
                let line = exit.terminal_line(&self.protocol);
                self.engine.feed_bytes(line.as_bytes());
                self.push_connection_log(line.trim().to_owned());
                self.set_status(SessionStatus::Disconnected, cx);
                return;
            }
            TerminalByteEvent::Error(err) => {
                if self.connection_stage != Some(TerminalConnectionStage::Error) || self.last_error.is_none() {
                    self.push_connection_log(format!("Error: {err}"));
                }
                self.chain_progress = None;
                self.last_error = Some(err);
                self.set_status(SessionStatus::Error, cx);
                return;
            }
        }
        self.refresh_connection_clock();
        cx.notify();
    }

    pub(super) fn restore_split_directory_if_ready(&mut self) {
        if self.protocol == "local" || self.pending_initial_cwd.is_none()
            || !self.ready_for_context_command()
            || self.engine.sensitive_input.load(Ordering::Acquire)
        {
            return;
        }
        if let Some(command) = self
            .pending_initial_cwd
            .take()
            .as_deref()
            .and_then(crate::compose_context::initial_directory_command)
        {
            self.engine.note_prompt_submission(&command);
            self.sink.send_bytes(Bytes::from(format!("{command}\r")));
        }
    }

    pub(super) fn drain_engine_side_events(&mut self, cx: &mut Context<Self>) {
        let provider = self.protocol.starts_with("plugin:");
        for ev in self.engine.drain_side_events() {
            // A connection provider may write terminal bytes, but this does not
            // grant it access to the app clipboard, notifications or editor.
            if provider && matches!(ev,
                TerminalSideEvent::ClipboardStore(_)
                | TerminalSideEvent::ClipboardLoad(_)
                | TerminalSideEvent::Notification(_)
                | TerminalSideEvent::Osc7337ExternalEditor { .. }
            ) {
                continue;
            }
            match ev {
                TerminalSideEvent::AgentBanner(provider) => self.presentation.provider = Some(provider),
                TerminalSideEvent::PromptHost(host, jumped) => {
                    self.presentation.prompt_host = host;
                    self.presentation.from_jump_server = jumped;
                }
                TerminalSideEvent::Title(t) => self.update_reported_title(Some(t), cx),
                TerminalSideEvent::ResetTitle => self.update_reported_title(None, cx),
                TerminalSideEvent::CommandFinished => self.local_command_finished(cx),
                TerminalSideEvent::Cwd(cwd) => {
                    if matches!(self.status, SessionStatus::Disconnected | SessionStatus::Error) {
                        continue;
                    }
                    self.observe_osc7_cwd(cwd, cx);
                }
                TerminalSideEvent::ColorQuery(query)=>{
                    let (palette,_)=self.resolved_colors(cx);
                    self.sink.send_bytes(Bytes::from(query.finish(&palette)));
                }
                TerminalSideEvent::PtyWrite(reply) => {
                    self.sink.send_bytes(Bytes::from(reply.into_bytes()));
                }
                TerminalSideEvent::ClipboardStore(text) => {
                    if matches!(
                        self.config.osc52_clipboard,
                        Osc52Policy::WriteOnly | Osc52Policy::ReadWrite | Osc52Policy::Prompt
                    ) {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                    }
                }
                TerminalSideEvent::ClipboardLoad(req) => {
                    match self.config.osc52_clipboard {
                        Osc52Policy::Off | Osc52Policy::WriteOnly => {}
                        Osc52Policy::ReadWrite => {
                            let text = cx
                                .read_from_clipboard()
                                .and_then(|item| item.text())
                                .unwrap_or_default();
                            let reply = (req.format)(&text);
                            self.sink.send_bytes_sensitive(Bytes::from(reply.into_bytes()));
                        }
                        Osc52Policy::Prompt => {
                            let prompt = Osc52ReadPrompt {
                                id: req.id,
                                format: req.format,
                            };
                            if self.osc52_read_prompt.is_none() {
                                self.osc52_read_prompt = Some(prompt);
                            } else if self.pending_osc52_reads.len() < 8 {
                                self.pending_osc52_reads.push_back(prompt);
                            }
                            cx.notify();
                        }
                    }
                }
                TerminalSideEvent::Notification(note) => {
                    if self.config.osc_notifications != OscNotificationMode::Off {
                        self.notifications.push(note.clone());
                        if self.notifications.len() > 20 {
                            self.notifications.remove(0);
                        }
                        if let Some(cb) = self.on_osc_notification.clone() {
                            cb(
                                &self.session_id,
                                note,
                                self.config.osc_notifications,
                                self.pane_focused_in_active_window,
                                cx,
                            );
                        }
                    }
                }
                TerminalSideEvent::Bell => {
                    if let Some(cb) = self.on_bell.clone() {
                        cb(&self.session_id);
                    }
                }
                TerminalSideEvent::Hyperlink { .. } => {}
                TerminalSideEvent::Osc7337ExternalEditor { payload } => {
                    if self.protocol != "ssh" || self.status != SessionStatus::Connected
                        || self.osc7337_confirm.is_some() || self.active_prompt.is_some() {
                        continue;
                    }
                    if let Some(handler) = &self.on_osc7337 {
                        if let Some(target) = osc7337::parse(&payload, self.cwd.as_deref()) {
                            handler(&self.session_id, cx.entity().entity_id(), self.connection_attempt, target, cx);
                        }
                    }
                }
            }
        }
    }

    pub(super) fn record_visible_command(&mut self, bytes: &[u8]) {
        if self.on_history_command.is_none() {return;}
        if self.status != SessionStatus::Connected || self.active_prompt.is_some() || self.engine.sensitive_input.load(Ordering::Acquire) || self.engine.mode().contains(TermMode::ALT_SCREEN) {
            self.history_prompt=None;
            return;
        }
        if bytes==[3] || bytes==[21] {self.history_prompt=None;return;}
        let line={
            let inner=self.engine.inner.lock();
            let grid=inner.term.grid();
            let end=grid.cursor.point.line.0;
            let mut start=end;
            while start > -(grid.history_size() as i32) && end-start<300 && grid[Line(start-1)][Column(grid.columns()-1)].flags.contains(CellFlags::WRAPLINE) {start-=1;}
            (start..=end).map(|i|extract_line_trimmed(grid,i)).collect::<String>()
        };
        if bytes==b"\r" || bytes==b"\n" || bytes==b"\r\n" {
            let echoed=self.engine.completion_line().map(|(text,_,_)|text);
            let prompt=self.history_prompt.take();
            if let Some(command)=echoed.as_deref().or_else(||prompt.as_ref().and_then(|prefix|line.strip_prefix(prefix))).map(str::trim).filter(|s|!s.is_empty()){
                self.publish_history_command(command);
            }
        } else if self.history_prompt.is_none() && self.engine.idle_prompt_visible() {
            self.history_prompt=Some(line);
        }
    }

    /// Apply a suggestion without firing multiline input or broadcasting to other sessions.
    pub fn can_replace_completion_line(&self)->bool{
        !self.completion_block_rewrites && self.sink.completion_rewrite_allowed()
    }
    pub fn replace_completion_line(&mut self, expected:&str, target:&str, cx:&mut Context<Self>)->bool{
        self.replace_completion_line_with_execute(expected, target, false, cx)
    }
    pub fn replace_completion_line_with_execute(&mut self, expected:&str, target:&str, execute:bool, cx:&mut Context<Self>)->bool{
        self.write_completion_line(expected, expected, target, execute, cx)
    }

    /// Only a live preview can have a newer logical line than the observed PTY
    /// echo. Never use speculative text to execute a command.
    pub(crate) fn preview_completion_line(
        &mut self, observed: &str, sent: &str, target: &str, cx: &mut Context<Self>,
    ) -> bool {
        if self.is_network_device || !self.can_replace_completion_line() {
            return false;
        }
        self.write_completion_line(observed, sent, target, false, cx)
    }

    fn write_completion_line(
        &mut self, expected: &str, sent: &str, target: &str, execute: bool, cx: &mut Context<Self>,
    ) -> bool {
        if target.contains(char::is_control)||self.active_prompt.is_some()||self.status!=SessionStatus::Connected{return false}
        if !self.engine.completion_line().is_some_and(|(s,_,_)|s==expected){return false}
        let prompt_line = self.engine.current_cursor_line_text();
        let prompt = crate::autocomplete_prompt::PromptDetectionResult {
            is_at_prompt: true,
            prompt_text: prompt_line,
            user_input: expected.to_owned(),
            cursor_offset: expected.chars().count(),
        };
        let Some(bytes) = crate::autocomplete_prompt::compute_autocomplete_accept_write(
            &prompt,
            sent,
            true,
            target,
            self.completion_os,
            execute,
            self.can_replace_completion_line(),
        ) else {
            return false;
        };
        if !bytes.is_empty(){
            if !execute && !target.starts_with(sent){self.engine.inner.lock().pending_completion_redraw=Some(target.to_string());}
            if execute {
                self.engine.note_prompt_submission(target);
                self.local_command_submitted(cx);
            }
            let bytes = Bytes::from(bytes);
            let sensitive = self.active_prompt.is_some() || self.engine.is_sensitive_input();
            self.write_user_input(bytes, false, sensitive);cx.notify();
        }
        true
    }

    pub fn completion_host_key(&self) -> String {
        use netcatty_domain::closed_tab_history::LOCAL_TERMINAL_HOST_ID;

        // Session restore encodes an unsaved local tab with a placeholder host ID.
        match self.host_id.as_deref().filter(|id| !id.is_empty()) {
            None | Some(LOCAL_TERMINAL_HOST_ID) if self.protocol == "local" => "local-shell".into(),
            Some(id) => id.into(),
            None if !self.address.is_empty() => format!("{}:{}", self.protocol, self.address),
            None => self.session_id.clone(),
        }
    }

    pub(super) fn publish_history_command(&mut self, command:&str) {
        if let Some(provider) = crate::session_title::command_provider(command) {
            let mut engine = self.engine.inner.lock();
            if engine.title_signals.enabled() {
                engine.title_signals.set_known(true);
                self.presentation.provider = Some(provider);
            }
        }
        if let Some(publish)=&self.on_history_command {publish(&self.session_id,&self.label,Some(&self.completion_host_key()),command);}
    }

    pub(super) fn write_user_input(&self, bytes: Bytes, broadcast: bool, sensitive: bool) {
        self.sink.send_user_input(bytes.clone(), sensitive);
        if broadcast {
            if let Some(bus) = &self.broadcast {
                bus.fan_out_user_input(&self.session_id, &bytes, sensitive, self.compose.allow_broadcast_during_password);
            }
        }
    }

    /// Send raw bytes ONLY to this session (never broadcast to peers — e.g. compose active-only
    /// mode or single-session git/cd commands per `TerminalComposeBar.gitBranch.test.tsx`).
    pub fn send_input_local_only(&mut self, bytes: Bytes, cx: &mut Context<Self>) {
        if self.note_input_in_current_terminal(&bytes, cx) {
            let sensitive = self.active_prompt.is_some() || self.engine.is_sensitive_input();
            self.write_user_input(bytes, false, sensitive);
            cx.notify();
        }
    }

    pub(super) fn note_input_in_current_terminal(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        self.pending_initial_cwd = None;
        if bytes.is_empty() {
            return false;
        }
        self.record_visible_command(bytes);
        self.note_typed_input(bytes, cx);
        if self.script_recording.active
            && !self.script_recording.paused
            && self.active_prompt.is_none()
            && !self.engine.is_sensitive_input()
        {
            self.script_recording.feed_terminal_input(bytes);
        }
        if self.config.scrolls_for_input(bytes) {
            self.engine.scroll_to_bottom();
        }
        true
    }

    /// Send raw bytes to this session and fan out if broadcast is enabled.
    pub fn send_input(&mut self, bytes: Bytes, cx: &mut Context<Self>) {
        self.pending_initial_cwd=None;
        if bytes.is_empty() {
            return;
        }
        self.record_visible_command(&bytes);
        self.note_typed_input(&bytes, cx);
        if self.config.scrolls_for_input(&bytes) {
            self.engine.scroll_to_bottom();
        }
        let sensitive = self.active_prompt.is_some() || self.engine.typed_input_sensitivity(&bytes);
        if self.script_recording.active && !self.script_recording.paused && !sensitive {
            self.script_recording.feed_terminal_input(&bytes);
        }
        self.write_user_input(bytes, true, sensitive);
        cx.notify();
    }

    /// Start interactive script recording on this terminal session (`04b-118`, `10e2-153`).
    pub fn start_script_recording(&mut self, cx: &mut Context<Self>) {
        self.script_recording.start_session();
        self.sink.set_script_recording_paused(false);
        cx.notify();
    }

    /// Pause interactive script recording, ignoring subsequent keystrokes while preserving
    /// any in-flight line buffer and pre-pause submitted lines (`10e2-153`).
    pub fn pause_script_recording(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.script_recording.pause_recording();
        if changed {
            self.sink.set_script_recording_paused(true);
            cx.notify();
        }
        changed
    }

    /// Resume a paused interactive script recording (`10e2-153`).
    pub fn resume_script_recording(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.script_recording.resume_recording();
        if changed {
            self.sink.set_script_recording_paused(false);
            cx.notify();
        }
        changed
    }

    /// Toggle pause/resume on an active script recording (`04b-118`, `10e2-153`).
    pub fn toggle_script_recording_pause(&mut self, cx: &mut Context<Self>) -> bool {
        let paused = self.script_recording.toggle_pause();
        self.sink.set_script_recording_paused(paused);
        cx.notify();
        paused
    }

    /// Stop interactive script recording and return the recorded command lines (`04b-118`, `10e2-153`).
    pub fn stop_script_recording(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let lines = self.script_recording.stop();
        self.sink.set_script_recording_paused(false);
        cx.notify();
        lines
    }

    /// Send priority out-of-band Ctrl-C (`0x03`) interrupt (#1711) and scroll to bottom (#2287).
    pub fn send_interrupt(&mut self, cx: &mut Context<Self>) {
        if self.config.scrolls_for_input(&[3]) {
            self.engine.scroll_to_bottom();
        }
        self.history_prompt=None;
        self.note_typed_input(&[3], cx);
        self.engine.set_explicit_sensitive_input(false);
        self.engine.arm_interrupt_display_gate(&self.protocol);
        self.sink.send_interrupt();
        if let Some(bus) = &self.broadcast {
            bus.fan_out_interrupt(&self.session_id);
        }
        cx.notify();
    }

    /// Resize grid and notify backend only if `(cols, rows)` changed (#4371).
    pub fn resize_grid(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        if self.engine.resize(cols as usize, rows as usize) {
            self.sink.resize(cols, rows);
            cx.notify();
        }
    }

    pub fn set_theme(&mut self, theme: TerminalTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn set_highlight_config(
        &mut self,
        enabled: bool,
        rules: Vec<KeywordHighlightRule>,
        cx: &mut Context<Self>,
    ) {
        self.highlight_enabled = enabled;
        self.config.keyword_highlight_enabled = enabled;
        self.compiled_highlights = if enabled {
            compile_highlight_rules(&rules)
        } else {
            Vec::new()
        };
        self.highlight_rules = rules;
        cx.notify();
    }

    pub fn set_highlight_rules(
        &mut self,
        rules: Vec<KeywordHighlightRule>,
        cx: &mut Context<Self>,
    ) {
        self.compiled_highlights = if self.highlight_enabled {
            compile_highlight_rules(&rules)
        } else {
            Vec::new()
        };
        self.highlight_rules = rules;
        cx.notify();
    }

    pub fn toggle_highlight_enabled(&mut self, cx: &mut Context<Self>) {
        self.highlight_enabled = !self.highlight_enabled;
        self.config.keyword_highlight_enabled = self.highlight_enabled;
        self.compiled_highlights = if self.highlight_enabled {
            compile_highlight_rules(&self.highlight_rules)
        } else {
            Vec::new()
        };
        cx.notify();
    }

    pub fn toggle_highlight_rule(&mut self, rule_id: &str, cx: &mut Context<Self>) {
        if let Some(rule) = self.highlight_rules.iter_mut().find(|r| r.id == rule_id) {
            rule.enabled = !rule.enabled;
        }
        self.compiled_highlights = if self.highlight_enabled {
            compile_highlight_rules(&self.highlight_rules)
        } else {
            Vec::new()
        };
        cx.notify();
    }

    pub fn add_highlight_rule(
        &mut self,
        label: &str,
        pattern: &str,
        color: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let rule = validate_and_build_keyword_rule(label, pattern, color)?;
        self.highlight_rules.push(rule);
        self.highlight_enabled = true;
        self.config.keyword_highlight_enabled = true;
        self.compiled_highlights = compile_highlight_rules(&self.highlight_rules);
        cx.notify();
        Ok(())
    }

    pub fn delete_highlight_rule(&mut self, rule_id: &str, cx: &mut Context<Self>) {
        self.highlight_rules.retain(|r| r.id != rule_id);
        self.compiled_highlights = if self.highlight_enabled {
            compile_highlight_rules(&self.highlight_rules)
        } else {
            Vec::new()
        };
        cx.notify();
    }

    pub fn reset_highlight_rules(&mut self, cx: &mut Context<Self>) {
        self.highlight_rules = default_keyword_highlight_rules();
        self.highlight_enabled = true;
        self.config.keyword_highlight_enabled = true;
        self.compiled_highlights = compile_highlight_rules(&self.highlight_rules);
        cx.notify();
    }

}
