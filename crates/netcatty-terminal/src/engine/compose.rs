use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

#[cfg(test)]
mod path_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePathOutcome {
    Sent,
    Unavailable,
    UnsafeDraft,
}

impl TerminalEngine {
    fn file_path_prompt(&self, has_draft: bool) -> Option<String> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        if grid.display_offset() != 0 {
            return None;
        }
        let mut text = extract_line_trimmed(grid, grid.cursor.point.line.0);
        // Use the same unwritten-cell and wrapped-line checks as the idle
        // gate. A confirmed right prompt isn't part of the shell dialect.
        let (after_cursor, before_decoration) = prompt_tail::inspect(grid, &mut text);
        if after_cursor != 0 || (before_decoration != 0 && !has_draft) {
            return None;
        }
        if has_draft {
            Some(inner.typing_at_prompt.as_ref()?.1.clone())
        } else {
            Some(text)
        }
    }
}

impl TerminalSessionEntity {
    pub(crate) fn compose_cwd(&self) -> Option<&str> {
        match &self.win32_prompt {
            Some((path, current)) => current().then_some(path.as_str()),
            None => self.cwd.as_deref(),
        }
    }

    pub(super) fn invalidate_directory_context(&mut self) {
        let c = &mut self.compose;
        c.context_revision = c.context_revision.wrapping_add(1);
        c.directory_list_generation = c.directory_list_generation.wrapping_add(1);
        c.directory_entries.clear();
        c.directories_cwd = None;
        c.directory_loading = false;
        c.directory_error = None;
        c.branch_request = c.branch_request.wrapping_add(1);
        c.git_branch = None;
        c.git_detached = false;
        c.git_branches.clear();
        c.git_branch_list_loading = false;
        c.git_branch_list_unavailable = false;
        c.context_worktree = None;
        c.changes_available = false;
        c.git_changes_loading = false;
        c.git_dirty_count = 0;
        c.git_additions = 0;
        c.git_deletions = 0;
    }

    pub(super) fn end_compose_attempt(&mut self) {
        // A listing can still be pending when the shell has already lost its cwd.
        self.invalidate_directory_context();
        self.win32_prompt = None;
        self.compose.last_confirmed_cwd = None;
        self.compose.cwd_home = None;
        self.compose.context_write_pending = false;
        self.compose.directory_change_pending = false;
        self.local_cwd_probe.source = None;
        self.cwd = None;
    }

    pub(super) fn set_observed_cwd(&mut self, cwd: Option<String>) {
        self.apply_cwd_sample(cwd, Some(local_cwd::CwdSource::Backend));
    }

    pub(super) fn apply_cwd_sample(&mut self, cwd: Option<String>, source: Option<local_cwd::CwdSource>) {
        let cwd = cwd.filter(|p| crate::compose_context::valid_posix_path(p));
        let source = source.filter(|_| cwd.is_some());
        if self.cwd != cwd || self.local_cwd_probe.source != source {
            self.local_cwd_probe.advance();
        }
        self.local_cwd_probe.source = source;
        self.local_cwd_probe.skip_initial = true;
        if self.cwd != cwd {
            self.invalidate_directory_context();
        }
        if cwd.is_some(){self.compose.last_confirmed_cwd = cwd.clone();}
        self.cwd = cwd;
    }

    pub fn refresh_compose_branches(&mut self, cx: &mut Context<Self>) {
        let Some((cwd, root)) = self.cwd.clone().zip(self.compose.context_worktree.clone()) else { return };
        self.compose.branch_request = self.compose.branch_request.wrapping_add(1);
        let request = self.compose.branch_request;
        let Some(rx) = self.sink.request_git_branches(cwd.clone(), root.clone()) else {
            self.compose.git_branch_list_loading = false;
            self.compose.git_branch_list_unavailable = true;
            cx.notify();
            return;
        };
        self.compose.git_branch_list_loading = true;
        self.compose.git_branch_list_unavailable = false;
        cx.spawn(async move |this, cx| {
            let branches = rx.recv().await.ok().flatten();
            let _ = this.update(cx, |s, cx| {
                if s.compose.branch_request != request || s.status != SessionStatus::Connected
                    || s.cwd.as_ref() != Some(&cwd) || s.compose.context_worktree.as_ref() != Some(&root) { return; }
                s.compose.git_branch_list_loading = false;
                s.compose.git_branch_list_unavailable = branches.is_none();
                s.compose.git_branches = branches.unwrap_or_default();
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    pub fn refresh_compose_context(&mut self, dirs: bool, cx: &mut Context<Self>) {
        if self.status != SessionStatus::Connected || !self.compose.context_chips_enabled {
            return;
        }
        let Some(rx) = self.sink.request_compose_context(self.cwd.clone(), dirs) else {
            if dirs{self.compose.directory_error=Some("terminal.directory.unavailable");self.compose.directory_loading=false;cx.notify();}
            return;
        };
        self.compose.context_revision = self.compose.context_revision.wrapping_add(1);
        let revision = self.compose.context_revision;
        self.compose.directory_loading = dirs;
        if dirs {
            self.compose.directory_error=None;
            self.compose.directory_entries.clear();
            self.compose.directories_cwd = None;
        }
        cx.spawn(async move |this, cx| {
            let result = rx.recv().await.unwrap_or_default();
            let _ = this.update(cx, |s, cx| {
                if s.compose.context_revision != revision || s.status != SessionStatus::Connected {
                    return;
                }
                let result = result.checked();
                // A login-shell fallback (or an empty reply) cannot replace an
                // interactive directory. Metadata from a different tree is stale too.
                let authoritative = matches!(s.local_cwd_probe.source,
                    Some(local_cwd::CwdSource::Osc7 | local_cwd::CwdSource::BackendStrict));
                if authoritative && result.cwd != s.cwd {
                    s.compose.directory_loading = false;
                    if dirs {
                        s.compose.directory_error = Some("terminal.directory.readFailed");
                    }
                    cx.notify();
                    return;
                }
                let previous = s.win32_prompt.take();
                s.win32_prompt = result.cwd.clone().zip(result.win32_current);
                if previous.is_some() || s.win32_prompt.is_some() {
                    s.compose.directories_cwd = None;
                    s.compose.directory_entries.clear();
                    s.compose.directory_list_generation = s.compose.directory_list_generation.wrapping_add(1);
                }
                // An empty lookup before the first observation must not suppress the boot sample.
                if !authoritative && s.win32_prompt.is_none() && (result.cwd.is_some() || s.cwd.is_some()) {
                    s.set_observed_cwd(result.cwd.clone());
                }
                if let Some(home) = result.home {
                    s.compose.cwd_home = Some(home);
                }
                if dirs && result.directories.is_none() {
                    s.compose.directory_error = Some(result.directory_error.map(|err| err.message())
                        .unwrap_or(if result.cwd.is_some() { "terminal.directory.readFailed" } else { "terminal.directory.unknown" }));
                }
                if let Some(rows) = result.directories {
                    s.compose.directory_list_generation=s.compose.directory_list_generation.wrapping_add(1);
                    s.compose.directory_entries = rows;
                    s.compose.directories_cwd = result.cwd;
                }
                s.compose.directory_loading = false;
                if s.compose.context_worktree != result.worktree {
                    s.compose.branch_request = s.compose.branch_request.wrapping_add(1);
                    s.compose.git_branches.clear();
                    s.compose.changes_available = false;
                    s.compose.git_changes_loading = result.worktree.is_some();
                    s.compose.git_branch_list_loading = false;
                    s.compose.git_branch_list_unavailable = false;
                }
                s.compose.context_worktree = result.worktree;
                s.compose.git_detached=result.detached;
                s.compose.git_branch = result.branch;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn set_local_file_shell(&mut self, program: &str) {
        self.file_path_shell = crate::file_path::local_program(program);
    }

    /// File-panel actions target the authenticated terminal paired with this browser.
    pub fn send_file_path(&mut self, path: &str, change_dir: bool, cx: &mut Context<Self>) -> FilePathOutcome {
        let live = self.status == SessionStatus::Connected;
        let ready = if change_dir {
            self.engine
                .is_idle_ready_for_command_injection(live, self.compose.pending_shell_input)
        } else {
            self.engine
                .is_ready_for_insertion(live, self.compose.pending_shell_input)
        };
        if !ready
            || self.active_prompt.is_some()
            || self.is_awaiting_user_input
            || !self.sink.shell_foreground()
            || self.compose.context_write_pending
            || self.compose.wait_for_output == Some(self.engine.output_revision.load(Ordering::Acquire))
        {
            return FilePathOutcome::Unavailable;
        }
        let draft = self.engine.completion_line().map(|(line, _, _)| line);
        let has_echo_context = draft.is_some();
        let Some(prompt) = self.engine.file_path_prompt(has_echo_context) else {
            return FilePathOutcome::Unavailable;
        };
        if !crate::compose_context::shell_prompt_marker(&prompt) && crate::file_path::windows_prompt(&prompt).is_none() {
            return FilePathOutcome::Unavailable;
        }
        let Some(shell) = crate::file_path::dialect_with_program(self.file_path_shell, &prompt, self.completion_os, path) else { return FilePathOutcome::Unavailable };
        let draft = draft.as_deref().unwrap_or_default();
        if change_dir {
            if !draft.trim().is_empty() || self.compose.pending_shell_input != 0 {
                return FilePathOutcome::Unavailable;
            }
        } else {
            // Do not infer the contents of a partially echoed edit from byte counts.
            // Escape sequences, pastes and edits without a tracked draft still
            // require the entire input to have been echoed.
            let pending = self.pending_path_draft.as_deref();
            if self.compose.pending_shell_input > 0 && !has_echo_context
                || pending.is_none() && draft.len() != self.compose.pending_shell_input
            {
                return FilePathOutcome::Unavailable;
            }
            if !crate::file_path::insertion_context_safe(draft, pending.unwrap_or_default(), shell) {
                return FilePathOutcome::UnsafeDraft;
            }
        }
        let Some(data) = crate::file_path::payload(path, shell, change_dir) else {
            return FilePathOutcome::Unavailable;
        };
        self.send_input_local_only(Bytes::from(data), cx);
        FilePathOutcome::Sent
    }

    pub(crate) fn desktop_file_paths<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a std::path::PathBuf>,
    ) -> String {
        let mut seen = std::collections::HashSet::new();
        paths.into_iter()
            .filter_map(|path| path.to_str().filter(|_| path.is_absolute()))
            .filter(|path| seen.insert(*path))
            .filter_map(|path| {
                crate::file_path::desktop_argument(path, self.file_path_shell, self.completion_os)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn insert_dropped_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) -> bool {
        let data = self.desktop_file_paths(paths);
        self.write_local_desktop_input(Bytes::from(data), cx)
    }

    pub fn ready_for_context_command(&self) -> bool {
        self.sink.shell_foreground() && self.context_input_idle()
    }

    fn context_input_idle(&self) -> bool {
        self.status == SessionStatus::Connected
            && !self.compose.context_write_pending
            && self.compose.pending_shell_input == 0
            && self.compose.wait_for_output
                != Some(self.engine.output_revision.load(Ordering::Acquire))
            && self.active_prompt.is_none()
            && !self.is_awaiting_user_input
            && self.engine.idle_prompt_visible()
    }

    pub(super) fn send_context_command(
        &mut self,
        command: String,
        restore_staged: bool,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<bool>> {
        if !self.ready_for_context_command() {
            if restore_staged {self.compose.branch_draft_status=Some(BranchDraftStatus::Busy);}
            else {self.compose.context_notice = Some("Wait for an empty shell prompt.".into());}
            cx.notify();
            return None;
        }
        let cwd = self.cwd.clone()?;
        let Some(result) = self
            .sink
            .send_context_command(cwd, Bytes::from(format!("{command}\r")))
        else {
            if restore_staged {self.compose.branch_draft_status=Some(BranchDraftStatus::Unavailable);cx.notify();}
            return None;
        };
        self.track_context_write(result, restore_staged, false, cx)
    }

    fn track_context_write(&mut self, result: async_channel::Receiver<bool>, restore_staged: bool, relist: bool, cx: &mut Context<Self>) -> Option<async_channel::Receiver<bool>> {
        if restore_staged {self.compose.branch_draft_status=Some(BranchDraftStatus::Sending);}
        let generation=self.compose.branch_draft_generation;
        self.compose.context_write_pending = true;
        self.compose.context_notice = None;
        let (done,receipt)=async_channel::bounded(1);
        let original_sink = self.sink.clone();
        let cwd_revision = self.cwd_observation_revision();
        let draft = self.compose.draft.clone();
        cx.spawn(async move |this, cx| {
            let sent = result.recv().await.unwrap_or(false);
            let _ = this.update(cx, |s, cx| {
                if !Arc::ptr_eq(&original_sink, &s.sink) {
                    return;
                }
                let _=done.try_send(sent);
                s.compose.context_write_pending = false;
                let directory_change = std::mem::take(&mut s.compose.directory_change_pending);
                // Picker writes bypass note_typed_input. Invalidate the old POSIX
                // path after a successful cd, unless the shell already reported.
                if directory_change && sent && !relist && s.cwd_observation_revision() == cwd_revision {
                    s.local_cwd_probe.cancel();
                    s.set_observed_cwd(None);
                }
                if directory_change && !sent { s.compose.directory_error = Some("terminal.directory.changeFailed"); }
                if restore_staged && s.compose.branch_draft_generation!=generation {cx.notify();return;}
                if restore_staged && !sent {s.compose.branch_draft_status=Some(BranchDraftStatus::Unavailable);}
                s.compose.context_notice = (!directory_change && !restore_staged && !sent).then(|| {
                    "The shell or its directory changed. Reopen the picker to try again.".into()
                });
                if sent && restore_staged && s.compose.draft == draft {
                    s.cancel_branch_draft();
                }
                cx.notify();
            });
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |s, cx| {
                if Arc::ptr_eq(&original_sink, &s.sink) && (!relist || sent) {
                    s.refresh_compose_context(relist, cx);
                }
            });
        })
        .detach();
        cx.notify();
        Some(receipt)
    }

    pub fn choose_directory(&mut self,path:&str,parent:bool,cx:&mut Context<Self>)->Option<async_channel::Receiver<bool>>{
        self.compose.directory_error=None;
        if let Some((cwd, current)) = &self.win32_prompt {
            if parent || !current() || !self.context_input_idle()
                || self.compose.directories_cwd.as_ref() != Some(cwd)
                || !self.compose.directory_entries.iter().any(|row| row.path == path)
            {
                self.compose.directory_error = Some("terminal.directory.unavailable");
                cx.notify();
                return None;
            }
            let result = self.sink.change_powershell_directory(path.to_owned(), current.clone())?;
            self.compose.directory_change_pending = true;
            return self.track_context_write(result, false, true, cx);
        }
        if !self.ready_for_context_command(){self.compose.directory_error=Some("terminal.directory.busy");cx.notify();return None;}
        let cwd=self.cwd.as_deref()?;
        let target=if parent{
            crate::compose_context::parent_posix_path(cwd)?
        }else{
            if self.compose.directories_cwd.as_deref()!=Some(cwd){self.compose.directory_error=Some("terminal.directory.unavailable");cx.notify();return None;}
            self.compose.directory_entries.iter().find(|d|d.path==path)?.path.as_str()
        };
        let Some(cmd) = crate::compose_context::change_directory(target) else {
            self.compose.directory_error = Some("terminal.directory.unsupportedPath");
            cx.notify();
            return None;
        };
        let receipt = self.send_context_command(cmd, false, cx);
        self.compose.directory_change_pending = receipt.is_some();
        if receipt.is_none() { self.compose.directory_error = Some("terminal.directory.unavailable"); }
        cx.notify();
        receipt
    }

    pub fn choose_branch(&mut self, branch: &str, cx: &mut Context<Self>) -> Option<async_channel::Receiver<bool>> {
        if !self.compose.git_branches.iter().any(|b| b == branch) { return None; }
        let cmd = crate::compose_context::switch_branch(self.compose.context_worktree.as_deref()?, branch)?;
        self.send_context_command(cmd, false, cx)
    }

    pub fn stage_branch_draft(&mut self, branch: &str) -> Option<String> {
        if self.compose.staged_branch.is_some() || self.status != SessionStatus::Connected || self.compose.context_write_pending
            || self.compose.git_branch.as_deref() == Some(branch)
            || !self.compose.git_branches.iter().any(|b| b == branch)
        {
            return None;
        }
        let draft = crate::compose_context::delete_draft(branch)?;
        let cwd = self.cwd.clone()?;
        let root = self.compose.context_worktree.clone()?;
        self.cancel_branch_draft();
        // Stage the visible command, including one recalled from history.
        // A later history clear must not restore the live draft over this Git command.
        self.compose.reset_history_walk();
        let previous = std::mem::replace(&mut self.compose.draft, draft.clone());
        self.compose.context_notice=None;
        self.compose.branch_draft_status=Some(BranchDraftStatus::Ready);
        self.compose.staged_branch = Some((cwd, root, previous));
        Some(draft)
    }

    pub fn cancel_branch_draft(&mut self) {
        self.compose.branch_draft_generation=self.compose.branch_draft_generation.wrapping_add(1);
        self.compose.branch_draft_status=None;
        if let Some((_, _, previous)) = self.compose.staged_branch.take() {
            self.compose.draft = previous;
        }
    }

    fn track_path_draft(&mut self, bytes: &[u8]) {
        const MAX_BYTES: usize = 8192;
        let previous = self.compose.pending_shell_input;
        let mut draft = self.pending_path_draft.take();
        if self.active_prompt.is_some() || self.is_awaiting_user_input
            || self.engine.is_sensitive_input() || self.status != SessionStatus::Connected
            || previous.saturating_add(bytes.len()) > MAX_BYTES
        {
            return;
        }
        let Ok(text) = std::str::from_utf8(bytes) else { return };
        if text.chars().any(char::is_control) {
            return;
        }
        if previous == 0 && self.engine.inner.lock().typing_at_prompt.is_some() {
            draft = Some(String::new());
        }
        if let Some(mut value) = draft.filter(|s| s.len() == previous) {
            value.push_str(text);
            self.pending_path_draft = Some(value);
        }
    }

    pub(super) fn note_typed_input(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        let ends_command = bytes.ends_with(b"\r") || bytes.ends_with(b"\n");
        if ends_command && (self.compose.pending_shell_input > 0 || bytes.iter().any(|byte| !byte.is_ascii_whitespace())) {
            self.local_command_submitted(cx);
        }
        self.engine.note_shell_echo(bytes);
        self.track_path_draft(bytes);
        for &byte in bytes {
            match byte {
                b'\r' | b'\n' | 3 | 21 => {
                    self.compose.pending_shell_input = 0;
                    self.compose.wait_for_output =
                        Some(self.engine.output_revision.load(Ordering::Acquire));
                }
                8 | 127 => {
                    self.compose.pending_shell_input =
                        self.compose.pending_shell_input.saturating_sub(1)
                }
                _ => {
                    self.compose.pending_shell_input =
                        self.compose.pending_shell_input.saturating_add(1)
                }
            }
        }
    }
}

impl TerminalSessionEntity {
    /// Electron's terminalStartupCommands.ts uses a separate paste contract from interactive compose.
    pub fn startup_input(&self, command:&str, no_auto_run:bool, line_delay:bool) -> Vec<Bytes> {
        if no_auto_run { return vec![Bytes::copy_from_slice(command.as_bytes())]; }
        if line_delay {
            return command.lines().filter(|line| !line.trim().is_empty()).map(|line|Bytes::from(format!("{line}\r"))).collect();
        }
        if command.trim().is_empty() { return Vec::new(); }
        let text = command.replace("\r\n","\n").replace('\r',"\n");
        let bracket = text.contains('\n') && self.engine.mode().contains(TermMode::BRACKETED_PASTE) && !self.config.disable_bracketed_paste;
        vec![compose_payload(&text,bracket)]
    }

    /// Shift-click follows ordinary snippet broadcast and leaves the editor and compose history alone.
    pub fn accepts_script_input(&self) -> bool {
        self.status == SessionStatus::Connected && self.active_prompt.is_none() && !self.engine.sensitive_input.load(Ordering::Acquire)
    }

    pub(super) fn snippet_input_is_sensitive(&self) -> bool {
        self.active_prompt.is_some() || self.engine.sensitive_input.load(Ordering::Acquire)
    }

    pub(super) fn snippet_payload(
        &self,
        command: &str,
        no_auto_run: bool,
        line_delay: bool,
    ) -> crate::broadcast_policy::PreparedCommandPayload {
        let payload = crate::broadcast_policy::build_terminal_command_payload(
            command,
            crate::broadcast_policy::CommandPayloadOptions {
                no_auto_run,
                multi_line_run_mode: if line_delay {
                    MultiLineRunMode::LineDelay
                } else {
                    MultiLineRunMode::Paste
                },
                prefer_bracketed_paste: false,
                term_bracketed_paste_mode: self.engine.mode().contains(TermMode::BRACKETED_PASTE),
                disable_bracketed_paste: self.config.disable_bracketed_paste,
            },
        );
        if self.config.scrolls_for_input(payload.data.as_bytes()) {
            self.engine.scroll_to_bottom();
        }
        payload
    }

    fn erase_snippet_prefix(&mut self, line: &str, label: &str, shared: Option<usize>, cx: &mut Context<Self>) -> bool {
        if !self.accepts_script_input() || self.is_awaiting_user_input
            || !self.can_replace_completion_line() || !self.sink.completion_shell_active()
            || !self.engine.completion_line().is_some_and(|(echo, _, _)| echo == line)
        {
            return false;
        }
        let prompt = self.engine.aligned_prompt(line, true, self.cwd.as_deref()).prompt;
        if !prompt.is_at_prompt { return false; }
        let erase = crate::autocomplete::snippets::erase_sequence(
            line, label, &prompt.prompt_text, self.completion_os,
        );
        if let Some(chars) = shared {
            // Never record a peer's rewrite as locally typed script input.
            let required = erase.as_ref().map_or_else(|| line.chars().count(), String::len);
            if required > chars { return false; }
            let bytes = erase.unwrap_or_else(|| crate::autocomplete_prompt::compute_live_preview_write(
                line, "", self.completion_os, &prompt.prompt_text,
            ));
            self.note_typed_input(bytes.as_bytes(), cx);
            self.sink.send_broadcast_input(Bytes::from(bytes), self.snippet_input_is_sensitive());
        } else if let Some(bytes) = erase {
            self.send_input_local_only(Bytes::from(bytes), cx);
        } else {
            return self.replace_completion_line(line, "", cx);
        }
        true
    }

    pub(crate) fn send_completed_snippet(
        &mut self, line: &str, label: &str, command: &str,
        options: crate::compose_snippets::RunOptions, cx: &mut Context<Self>,
    ) {
        let version = self.sink.input_version();
        if !self.erase_snippet_prefix(line, label, None, cx) { return; }
        let payload = self.snippet_payload(command, options.no_auto_run, options.line_delay);
        let mut approved = Vec::new();
        if let Some(bus) = &self.broadcast {
            for target in bus.keyboard_peers(&self.session_id) {
                let crate::backend::KeyboardPeer::Session(weak) = target else { continue };
                let Some(peer) = weak.upgrade() else { continue };
                peer.update(cx, |dest, cx| {
                    let shared = dest.broadcast_chars(self, version);
                    if shared == 0 || crate::broadcast_policy::is_terminal_sensitive_input_active(&dest.session_id)
                        || !dest.erase_snippet_prefix(line, label, Some(shared), cx) { return; }
                    dest.broadcast_suffix = None;
                    if payload.line_delay_ms.is_some() {
                        approved.push(dest.session_id.clone());
                    } else {
                        dest.send_library_command(command, options.clone(), false, cx);
                    }
                });
            }
        }
        self.send_snippet_payload(payload, options.no_auto_run, !approved.is_empty(), Some(&approved), cx);
    }

    pub(crate) fn send_library_command(
        &mut self,
        command: &str,
        options: crate::compose_snippets::RunOptions,
        broadcast: bool,
        cx: &mut Context<Self>,
    ) {
        if self.status != SessionStatus::Connected {
            return;
        }
        let payload = self.snippet_payload(command, options.no_auto_run, options.line_delay);
        self.send_snippet_payload(payload, options.no_auto_run, broadcast, None, cx);
    }

    fn send_snippet_payload(
        &mut self, payload: crate::broadcast_policy::PreparedCommandPayload,
        editable: bool, broadcast: bool, approved: Option<&[String]>, cx: &mut Context<Self>,
    ) {
        if payload.line_delay_ms.is_some() {
            // The final Enter is separate from any trailing newline in
            // the original snippet. Preserve empty lines, just like the
            // Electron terminal bridge splitting the submitted payload.
            let chunks = payload.data.split_terminator(['\n', '\r'])
                .map(|line| Bytes::from(format!("{line}\r"))).collect();
            self.send_paced_lines(chunks, PacedLines::Snippet { broadcast }, approved, cx);
        } else {
            self.write_quick_snippet(Bytes::from(payload.data), broadcast, editable, cx);
        }
    }

    pub(super) fn write_quick_snippet(
        &mut self,
        bytes: Bytes,
        broadcast: bool,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> async_channel::Receiver<bool> {
        let sensitive = self.snippet_input_is_sensitive();
        self.note_typed_input(&bytes, cx);
        if let Some(bus) = self
            .broadcast
            .as_ref()
            .filter(|b| broadcast && b.scope() != crate::BroadcastScope::Off)
        {
            bus.compose_peers(
                &self.session_id,
                &bytes,
                sensitive,
                self.compose.allow_broadcast_during_password,
            );
        }
        cx.notify();
        if editable {
            self.sink.write_editable_command(bytes, sensitive)
        } else {
            self.sink.write_compose(bytes, sensitive)
        }
    }
}
