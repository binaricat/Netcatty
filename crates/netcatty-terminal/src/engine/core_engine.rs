use super::*;

impl TerminalEngine {
    pub fn new(cols: usize, rows: usize, scrollback: usize) -> Self {
        let side_events = Arc::new(Mutex::new(VecDeque::new()));
        let dirty = Arc::new(frame_wake::FrameWake::new());
        let proxy = TermEventProxy::new(Arc::clone(&side_events), Arc::clone(&dirty));
        let config = AlacrittyConfig {
            scrolling_history: scrollback,
            semantic_escape_chars: netcatty_domain::models::TerminalSettings::default().word_separators,
            osc52: alacritty_terminal::term::Osc52::CopyPaste,
            ..AlacrittyConfig::default()
        };
        let dims = TermDimensions::new(cols, rows);
        let term = Term::new(config.clone(), &dims, proxy.clone());
        Self {
            tmux: Mutex::default(),
            image_input: Mutex::default(),
            inner: Arc::new(Mutex::new(EngineInner {
                images: Default::default(),
                screen_switch:Default::default(),
                term,
                event_proxy:proxy,
                base_palette:None,
                emulation_options:config,
                user_cursor:(CursorShape::Block,true),
                parser: Processor::new(),
                keyboard: Default::default(),
                title_signals: Default::default(),
                osc_scanner: OscPreScanner::default(),
                interrupt_gate: Default::default(),
                prompt_security: Default::default(),
                prompt_hostname: None,
                sensitive_source: crate::prompt_security::SensitiveLatchSource::Heuristic,
                heuristic_untrusted_only: false,
                explicit_sensitive_input: false,
                allow_host_style_greater_than: false,
                total_scrolled_lines: 0,
                reading_remainder: 0,
                scroll_on_output: false,
                pending_output_scroll: false,
                typing_at_prompt: None,
                prompt_line_break: None,
                word_drag: None,
                paste_echo: None,
                selection_edges: None,
                search_selection: false,
                pending_completion_redraw:None,
                line_timestamps: LineTimestamps::new(),
                output_pressure: output_pressure::TerminalOutputPressureState::new(),
                pressure_epoch: Instant::now(),
            })),
            sensitive_input: Arc::new(AtomicBool::new(false)),
            output_revision: Arc::new(AtomicU64::new(0)),
            grid_layout_revision: AtomicU64::new(0),
            synchronized_frame: AtomicBool::new(false),
            side_events,
            dirty,
        }
    }

    /// Finish the old screen before attaching a new stream. A full terminal reset
    /// would erase the primary scrollback, including the disconnect diagnostic.
    pub(super) fn prepare_reconnect(&self) {
        *self.tmux.lock() = Default::default();
        self.reset_images();
        self.side_events.lock().clear();
        let mut inner = self.inner.lock();
        inner.screen_switch.archive_markers = Default::default();
        inner.parser = Processor::new();
        inner.osc_scanner = Default::default();
        if let Some(state) = &mut inner.prompt_line_break { *state = Default::default(); }
        inner.title_signals = Default::default();
        inner.interrupt_gate.reset();
        inner.output_pressure.reset();
        inner.paste_echo = None;
        inner.prompt_security = Default::default();
        inner.prompt_hostname = None;
        inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Heuristic;
        inner.heuristic_untrusted_only = false;
        inner.explicit_sensitive_input = false;
        inner.keyboard.reset_session();
        let EngineInner { term, parser, screen_switch, total_scrolled_lines, event_proxy, keyboard, .. } = &mut *inner;
        screen_switch.synchronized_update = false;
        screen_switch.set_win32(screen_switch.win32.map(|_| false));
        let mut handler = screen_switch::Handler { term, state: screen_switch, event_proxy, keyboard };
        parser.advance(&mut handler, b"\x1b[?1049l");
        // Alacritty doesn't implement DECSTR. Apply its cursor/keypad,
        // rendition, insertion, margin and visibility resets explicitly.
        parser.advance(&mut handler, b"\x1b[?1l\x1b>\x1b[0m\x1b[4l\x1b[20l\x1b[?6l\x1b[?7h\x1b[?45l\x1b[?25h\x1b[r");
        let grid = handler.term.grid_mut();
        let rows = grid.screen_lines() as i32;
        let occupied = (0..rows).rev().find(|&row| !extract_line_trimmed(grid, row).is_empty());
        if let Some(last_row) = occupied {
            let count = (last_row + 1) as usize;
            grid.scroll_up(&(Line(0)..Line(rows)), count);
            *total_scrolled_lines += count as i64;
        }
        parser.advance(&mut handler, b"\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?1006l\x1b[?2004l\x1b[H");
        handler.term.scroll_display(Scroll::Bottom);
        handler.state.clear();
        handler.state.reset_saved_cursors();
        handler.term.grid_mut().saved_cursor = Default::default();
        self.synchronized_frame.store(false, Ordering::Release);
        self.sensitive_input.store(false, Ordering::Release);
        self.output_revision.fetch_add(1, Ordering::Release);
        self.dirty.mark();
    }

    /// Feed raw bytes from SSH/PTY/Serial/Telnet into the VT100/xterm state machine.
    /// Designed to be called off the UI thread; sets an atomic `dirty` flag for frame coalescing (#1711).
    pub fn feed_bytes(&self, bytes: &[u8]) {
        self.feed_source_chunks(bytes, &[]);
    }

    pub(super) fn feed_text(&self, bytes: &[u8], boundaries: &[usize]) {
        if bytes.is_empty() {
            return;
        }
        let mut owned_filtered: Option<Vec<u8>> = None;
        {
            let mut inner = self.inner.lock();
            if inner.interrupt_gate.is_armed() {
                // An interrupt raised during prompt coalescing still filters each original write.
                if !boundaries.is_empty() {
                    drop(inner);
                    let mut start = 0;
                    for end in boundaries.iter().copied().chain(std::iter::once(bytes.len())) {
                        self.feed_text(&bytes[start..end], &[]);
                        start = end;
                    }
                    return;
                }
                let text = String::from_utf8_lossy(bytes);
                match inner.interrupt_gate.filter_chunk(&text) {
                    Some(accepted) if !accepted.is_empty() => {
                        owned_filtered = Some(accepted.into_bytes());
                    }
                    _ => return,
                }
            }
        }
        let bytes = owned_filtered.as_deref().unwrap_or(bytes);
        let mut osc_events = Vec::new();
        {
            let mut inner = self.inner.lock();
            inner.reading_remainder = 0;
            if inner.scroll_on_output {
                inner.pending_output_scroll = true;
            }
            let mut start = 0;
            for end in boundaries.iter().copied().chain(std::iter::once(bytes.len())) {
                let bytes = &bytes[start..end];
                start = end;
                let mut reported = Vec::new();
                inner.title_signals.feed(bytes, &mut reported);
                for event in reported { inner.event_proxy.push(event); }
                inner.osc_scanner.feed(bytes, &mut osc_events);
                let chunk_text = String::from_utf8_lossy(bytes);
                inner.prompt_security = crate::prompt_security::fold_terminal_prompt_security_output(
                    &inner.prompt_security,
                    &chunk_text,
                );
                // A newline can hide a challenge from the final cursor row.
                // The normal prompt check below still releases on a confirmed shell.
                if inner.prompt_security.completed_challenge {
                    inner.heuristic_untrusted_only = false;
                    self.sensitive_input.store(true, Ordering::Release);
                }
                if let Some(host) =
                    crate::prompt_security::extract_terminal_prompt_hostname(&chunk_text)
                        .or_else(|| {
                            crate::prompt_security::extract_terminal_prompt_hostname(
                                &inner.prompt_security.prompt_text,
                            )
                        })
                {
                    inner.prompt_hostname = Some(host);
                }
            }
            let now = Local::now();
            let pressure_now_ms = inner.pressure_epoch.elapsed().as_millis() as u64;
            let scrollback_saturated = output_pressure::is_terminal_scrollback_saturated(
                inner.term.grid().screen_lines(),
                inner.emulation_options.scrolling_history,
                inner.term.grid().total_lines(),
            );
            inner
                .output_pressure
                .note_data_at(bytes, pressure_now_ms, scrollback_saturated);
            let skip_timestamps = inner
                .output_pressure
                .should_skip_line_timestamps_at(pressure_now_ms);
            let is_alt_before = inner.term.mode().contains(TermMode::ALT_SCREEN);
            let before_cursor_line = inner.term.grid().cursor.point.line.0;
            let before_history = inner.term.grid().history_size() as i32;
            let before_scrolled = inner.total_scrolled_lines;
            if self.sensitive_input.load(Ordering::Acquire) {
                inner.paste_echo = None;
            }
            let (echo, clear_echo) = inner.paste_echo.as_mut()
                .map_or((None, false), |state| state.prepare(bytes));
            let bytes = echo.as_deref().unwrap_or(bytes);
            let display = match &mut *inner {
                EngineInner { term, prompt_line_break: Some(state), .. } => {
                    state.prepare(bytes, term.grid().cursor.point.column.0, term.grid().columns(),
                        term.mode().contains(TermMode::LINE_FEED_NEW_LINE))
                }
                _ => None,
            };
            let bytes = display.as_deref().unwrap_or(bytes);
            let EngineInner {
                ref mut term,
                ref mut parser,
                ref mut keyboard,
                ref base_palette,
                ref mut screen_switch,
                ref mut total_scrolled_lines,
                ref mut line_timestamps,
                ref event_proxy,
                ..
            } = *inner;
            keyboard.resize_output(term.grid().columns(), term.grid().screen_lines());
            screen_switch.protected_final_wide=false;
            for part in bytes.split_inclusive(|b|matches!(b,7 | 0x9c | b'\\')) {
                keyboard.feed(part,|reply|event_proxy.push(TerminalSideEvent::PtyWrite(reply)));
                parser.advance(&mut screen_switch::Handler {term,state:screen_switch,event_proxy,keyboard},part);
                keyboard.prompt_mut().observe(part, term, parser.sync_timeout().open());
                if let Some(data) = keyboard.take_cwd_report() {
                    if parser.sync_timeout().open() {
                        screen_switch.archive_markers = Default::default();
                    } else {
                        screen_switch.archive_markers.note(term, &data);
                    }
                }
                if matches!(part.last(),Some(7 | 0x9c | b'\\')){
                    event_proxy.color_queries.complete(term.colors(),event_proxy);
                    if let Some(palette) = base_palette {
                        keyboard.update_scheme(program_colors::light_scheme(palette, term.colors()), event_proxy);
                    }
                }
            }
            let frame_open = parser.sync_timeout().open();
            if self.synchronized_frame.swap(frame_open, Ordering::AcqRel) && !frame_open {
                event_proxy.color_queries.complete(term.colors(),event_proxy);
            }
            let is_alt_after = term.mode().contains(TermMode::ALT_SCREEN);
            if clear_echo && !is_alt_before && !is_alt_after && !frame_open
                && !term.grid().cursor.input_needs_wrap
            {
                // Local EL only. Never append bytes to the stream or disturb a
                // pending escape sequence in the parser.
                vte::ansi::Handler::clear_line(
                    &mut screen_switch::Handler { term, state: screen_switch, event_proxy, keyboard },
                    vte::ansi::LineClearMode::Right,
                );
            }

            selection_edges::follow_output(term);
            // Only actual primary-buffer advances move history anchors.
            // Counting LF misses soft wraps, IND/NEL and sync-frame commits,
            // and spuriously counts redraws inside nonzero scroll margins.
            let advanced = std::mem::take(&mut screen_switch.primary_advance);
            *total_scrolled_lines += advanced;
            if !is_alt_before && !is_alt_after {
                let after_cursor_line = term.grid().cursor.point.line.0;
                let after_history = term.grid().history_size() as i32;
                if advanced > i64::from(after_history - before_history) {
                    screen_switch.history_trimmed = true;
                }
                let start_abs = before_scrolled + before_cursor_line as i64;
                let end_abs = *total_scrolled_lines + after_cursor_line as i64;
                // Forget history the terminal has actually discarded. Limit huge single
                // batches to the rows that made it into the primary buffer.
                let first_retained = *total_scrolled_lines - i64::from(after_history);
                if before_history > 0 && after_history == 0 {
                    line_timestamps.retain_from(first_retained);
                } else {
                    line_timestamps.prune_before(first_retained);
                }
                if !skip_timestamps {
                    let lo = start_abs.min(end_abs).max(first_retained);
                    let hi = start_abs.max(end_abs);
                    // Landing on an empty row doesn't date its future output. A
                    // subsequent newline still stamps it as an internal blank.
                    let cursor = term.grid().cursor.point;
                    let empty_end = cursor.column.0 == 0 && term.grid()[cursor.line].line_length().0 == 0;
                    let now_secs = now.timestamp();
                    for abs_line in lo..=hi {
                        if abs_line == end_abs && empty_end {
                            continue;
                        }
                        line_timestamps.insert_if_absent(abs_line, now_secs);
                    }
                }
            }
            if std::mem::take(&mut screen_switch.history_trimmed) {
                selection_edges::after_history_trim(&mut inner);
            }
            if !is_alt_after {
                if let EngineInner { term, prompt_line_break: Some(state), .. } = &mut *inner {
                    state.observe(term);
                }
            }
        }
        if !osc_events.is_empty() {
            let mut q = self.side_events.lock();
            for ev in osc_events {
                if q.len() >= 256 {
                    q.pop_front();
                }
                q.push_back(ev);
            }
        }
        self.update_prompt_sensitivity(&mut self.inner.lock());
        self.output_revision.fetch_add(1, Ordering::Release);
        self.dirty.mark();
    }

    pub fn prompt_hostname(&self) -> Option<String> {
        self.inner.lock().prompt_hostname.clone()
    }

    pub fn prompt_security_text(&self) -> String {
        self.inner.lock().prompt_security.prompt_text.clone()
    }

    pub fn is_sensitive_input(&self) -> bool {
        self.sensitive_input.load(Ordering::Acquire)
    }

    /// Sensitivity for one keystroke write from the terminal's own keyboard. A submitted line
    /// (CR or LF) releases the heuristic latch, as Electron clears its password flag on Enter.
    /// Completion accepts and programmatic writes must read `is_sensitive_input` instead.
    pub fn typed_input_sensitivity(&self, bytes: &[u8]) -> bool {
        let sensitive = self.is_sensitive_input();
        self.release_sensitive_on_submit(bytes);
        sensitive
    }

    pub fn release_sensitive_on_submit(&self, bytes: &[u8]) {
        if !bytes.iter().any(|byte| matches!(byte, b'\r' | b'\n')) {
            return;
        }
        if self.inner.lock().explicit_sensitive_input {
            return;
        }
        self.sensitive_input.store(false, Ordering::Release);
    }

    pub fn sensitive_input_source(&self) -> crate::prompt_security::SensitiveLatchSource {
        self.inner.lock().sensitive_source
    }

    pub fn set_explicit_sensitive_input(&self, active: bool) {
        let mut inner = self.inner.lock();
        inner.explicit_sensitive_input = active;
        if active {
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Explicit;
            self.sensitive_input.store(true, Ordering::Release);
        } else {
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Heuristic;
            self.sensitive_input.store(false, Ordering::Release);
            self.update_prompt_sensitivity(&mut inner);
        }
    }

    pub fn set_allow_host_style_greater_than(&self, allow: bool) {
        self.inner.lock().allow_host_style_greater_than = allow;
    }

    pub fn allow_host_style_greater_than(&self) -> bool {
        self.inner.lock().allow_host_style_greater_than
    }

    pub fn arm_interrupt_display_gate(&self, protocol: &str) {
        if crate::interrupt_parsing::should_arm_terminal_interrupt_display_gate_for_protocol(protocol) {
            let mut inner = self.inner.lock();
            inner.interrupt_gate.arm();
            inner.prompt_security = Default::default();
        }
    }

    pub fn disarm_interrupt_display_gate(&self) {
        self.inner.lock().interrupt_gate.reset();
    }

    /// Snapshot current cursor/prompt text for autocomplete and prompt-security gating.
    pub fn current_cursor_line_text(&self) -> String {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        extract_line_trimmed(grid, grid.cursor.point.line.0)
    }

    pub(super) fn grid_prompt_buffer_snapshot(&self) -> (Vec<crate::autocomplete_prompt::PromptBufferLine>, usize, usize) {
        let inner = self.inner.lock();
        Self::prompt_buffer_snapshot(&inner.term)
    }

    pub(super) fn prompt_buffer_snapshot(term: &Term<TermEventProxy>) -> (Vec<crate::autocomplete_prompt::PromptBufferLine>, usize, usize) {
        let grid = term.grid();
        let cols = grid.columns();
        let cursor = grid.cursor.point;
        let history = grid.history_size() as i32;
        let cursor_line = cursor.line.0;
        let mut start_line = cursor_line;
        let earliest = (cursor_line - 64).max(-history);
        while start_line > earliest && cols > 0
            && grid[Line(start_line - 1)][Column(cols - 1)].flags.contains(CellFlags::WRAPLINE)
        {
            start_line -= 1;
        }
        let mut lines = Vec::with_capacity((cursor_line - start_line + 1).max(1) as usize);
        let mut prev_wrapped = false;
        for row_i in start_line..=cursor_line {
            let cells = &grid[Line(row_i)];
            let mut text = String::with_capacity(cols);
            for col in 0..cols {
                let cell = &cells[Column(col)];
                if !cell.flags.intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER) {
                    text.push(cell.c);
                    if let Some(rest) = cell.zerowidth() {
                        text.extend(rest);
                    }
                }
            }
            lines.push(crate::autocomplete_prompt::PromptBufferLine {
                text,
                is_wrapped: prev_wrapped,
            });
            prev_wrapped = cols > 0 && cells[Column(cols - 1)].flags.contains(CellFlags::WRAPLINE);
        }
        let cursor_row = lines.len().saturating_sub(1);
        (lines, cursor_row, cursor.column.0)
    }

    /// Detect shell prompt and user input from live terminal buffer lines (`04e-099`, `04e-100`).
    pub fn detect_prompt(
        &self,
        mac_shell_cwd: Option<&str>,
    ) -> crate::autocomplete_prompt::PromptDetectionResult {
        let (lines, cursor_row, cursor_col) = self.grid_prompt_buffer_snapshot();
        crate::autocomplete_prompt::detect_prompt_from_lines(
            &lines,
            cursor_row,
            cursor_col,
            mac_shell_cwd,
        )
    }

    /// Unified echo-lag-aware prompt alignment (`04e-105`, `#2813`/`#2814`).
    pub fn aligned_prompt(
        &self,
        typed_buffer: &str,
        typed_reliable: bool,
        mac_shell_cwd: Option<&str>,
    ) -> crate::autocomplete_prompt::AlignedPromptResult {
        let (lines, cursor_row, cursor_col) = self.grid_prompt_buffer_snapshot();
        crate::autocomplete_prompt::get_aligned_prompt_from_lines(
            &lines,
            cursor_row,
            cursor_col,
            typed_buffer,
            typed_reliable,
            mac_shell_cwd,
        )
    }

    pub fn shell_prompt_readiness(
        &self,
        has_live_terminal: bool,
        pending_typed_input_length: usize,
    ) -> crate::command_injection::ShellPromptReadiness {
        self.prompt_readiness(has_live_terminal, pending_typed_input_length, false)
    }

    fn prompt_readiness(
        &self,
        has_live_terminal: bool,
        pending_typed_input_length: usize,
        allow_draft: bool,
    ) -> crate::command_injection::ShellPromptReadiness {
        let inner = self.inner.lock();
        let alt = inner.term.mode().contains(TermMode::ALT_SCREEN);
        let sensitive = self.sensitive_input.load(Ordering::Acquire);
        let grid = inner.term.grid();
        let pt = grid.cursor.point;
        let mut line_text = extract_line_trimmed(grid, pt.line.0);
        let (after_cursor_input_length, decorated_input_length) =
            prompt_tail::inspect(grid, &mut line_text);
        let confirmed_opts = crate::prompt_security::ConfirmedPromptOptions {
            allow_host_style_greater_than: inner.allow_host_style_greater_than,
        };
        let abs_line = inner.total_scrolled_lines + i64::from(pt.line.0);
        let confirmed_on_line =
            crate::prompt_security::is_confirmed_terminal_shell_prompt(&line_text, confirmed_opts)
                || crate::compose_context::shell_prompt_marker(&line_text);
        let (is_at_prompt, user_input_length) = if let Some((row_abs, prompt)) = &inner.typing_at_prompt {
            if *row_abs == abs_line && line_text.starts_with(prompt.as_str()) {
                let typed = line_text[prompt.len()..].trim_end();
                (true, typed.chars().count())
            } else {
                (confirmed_on_line, 0)
            }
        } else {
            (confirmed_on_line, 0)
        };
        let user_input_length = user_input_length.max(decorated_input_length);
        // OSC 133 certifies empty input for the idle gate only. Preserve
        // existing manual insertion behavior for path drops into drafts.
        let boundary = if allow_draft { None } else { inner.keyboard.prompt().idle(&inner.term) };
        let (is_at_prompt, user_input_length, after_cursor_input_length) = match boundary {
            Some(true) => (true, 0, 0),
            Some(false) => (false, user_input_length, after_cursor_input_length),
            None => (is_at_prompt, user_input_length, after_cursor_input_length),
        };
        crate::command_injection::ShellPromptReadiness {
            sensitive_input_active: sensitive,
            has_live_terminal,
            alternate_screen_active: alt,
            is_at_prompt,
            user_input_length,
            pending_typed_input_length,
            after_cursor_input_length,
        }
    }

    pub fn is_ready_for_insertion(
        &self,
        has_live_terminal: bool,
        pending_typed_input_length: usize,
    ) -> bool {
        crate::command_injection::is_shell_prompt_ready_for_insertion(
            self.prompt_readiness(has_live_terminal, pending_typed_input_length, true),
        )
    }

    pub fn is_idle_ready_for_command_injection(
        &self,
        has_live_terminal: bool,
        pending_typed_input_length: usize,
    ) -> bool {
        crate::command_injection::is_idle_shell_ready_for_command_injection(
            self.shell_prompt_readiness(has_live_terminal, pending_typed_input_length),
        )
    }

    pub(crate) fn password_assist_line(&self) -> Option<(String, usize, usize, i64)> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let point = grid.cursor.point;
        if grid.display_offset()!=0 || inner.term.mode().contains(TermMode::ALT_SCREEN) ||
            (0..grid.columns()).any(|col| grid[point.line][Column(col)].flags.contains(CellFlags::HIDDEN)) {
            return None;
        }
        Some((extract_line_trimmed(grid,point.line.0),point.column.0,point.line.0 as usize,
              inner.total_scrolled_lines+i64::from(point.line.0)))
    }

    pub(crate) fn password_command_echo(&self, origin: i64) -> Option<String> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let row = i32::try_from(origin - inner.total_scrolled_lines).ok()?;
        if row < -(grid.history_size() as i32) || row > grid.cursor.point.line.0
            || (0..grid.columns()).any(|col| grid[Line(row)][Column(col)].flags.contains(CellFlags::HIDDEN))
        {
            return None;
        }
        Some(extract_line_trimmed(grid, row))
    }

    pub(crate) fn preceding_password_failure(&self, after: i64) -> bool {
        let inner=self.inner.lock();
        let grid=inner.term.grid();
        let cursor=grid.cursor.point.line.0;
        // The earlier challenge may have scrolled into history while PAM was writing.
        let lo=(after+1-inner.total_scrolled_lines).max(i64::from(cursor)-4).max(-(grid.history_size() as i64));
        static FAILURE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(
                r"(?i)\b(?:sorry,\s*try\s*again|incorrect\s+password|auth(?:entication)?\s+fail(?:ed|ure)?)\b|密码(?:错误|不正确)|认证失败|鉴权失败|口令错误"
            ).unwrap()
        });
        (lo..i64::from(cursor)).any(|row| {
            if (0..grid.columns()).any(|col| grid[Line(row as i32)][Column(col)].flags.contains(CellFlags::HIDDEN)) {
                return false;
            }
            FAILURE.is_match(&extract_line_trimmed(grid, row as i32))
        })
    }

    pub(super) fn update_prompt_sensitivity(&self, inner: &mut EngineInner) {
        if inner.explicit_sensitive_input {
            inner.heuristic_untrusted_only = false;
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Explicit;
            self.sensitive_input.store(true, Ordering::Release);
            return;
        }
        let grid = inner.term.grid();
        let text = extract_line_trimmed(grid, grid.cursor.point.line.0);
        let alt = inner.term.mode().contains(TermMode::ALT_SCREEN);
        let t = text.trim();
        let absolute_line = inner.total_scrolled_lines + i64::from(grid.cursor.point.line.0);
        let shell_echo = inner
            .typing_at_prompt
            .as_ref()
            .is_some_and(|(row, prefix)| *row == absolute_line && text.starts_with(prefix));
        let folded = inner.prompt_security.prompt_text.as_str();
        let untrusted_opts = crate::prompt_security::UntrustedPromptOptions {
            allow_host_style_greater_than: inner.allow_host_style_greater_than,
            alternate_screen: alt,
        };
        let confirmed_opts = crate::prompt_security::ConfirmedPromptOptions {
            allow_host_style_greater_than: inner.allow_host_style_greater_than,
        };
        let folded_confirmed =
            crate::prompt_security::is_confirmed_terminal_shell_prompt(folded, confirmed_opts);
        let grid_confirmed =
            crate::prompt_security::is_confirmed_terminal_shell_prompt(t, confirmed_opts)
                || crate::compose_context::shell_prompt_marker(t);
        let explicit_challenge = crate::prompt_security::is_sensitive_terminal_challenge(t)
            || crate::prompt_security::is_sensitive_terminal_challenge(folded);
        let trusted_ordinary = crate::prompt_security::is_trusted_ordinary_input_prompt_text(t)
            || crate::prompt_security::is_trusted_ordinary_input_prompt_text(folded);
        let untrusted_prompt = !shell_echo
            && !folded_confirmed
            && !trusted_ordinary
            && (crate::prompt_security::is_untrusted_terminal_input_prompt(t, untrusted_opts)
                || crate::prompt_security::is_untrusted_terminal_input_prompt(
                    folded,
                    untrusted_opts,
                ));
        if explicit_challenge {
            inner.heuristic_untrusted_only = false;
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Heuristic;
            self.sensitive_input.store(true, Ordering::Release);
        } else if untrusted_prompt {
            if !self.sensitive_input.load(Ordering::Acquire) {
                inner.heuristic_untrusted_only = true;
            }
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Heuristic;
            self.sensitive_input.store(true, Ordering::Release);
        } else if grid_confirmed
            || folded_confirmed
            || (alt && t.starts_with(':'))
            || (self.sensitive_input.load(Ordering::Acquire) && inner.heuristic_untrusted_only)
        {
            inner.heuristic_untrusted_only = false;
            inner.sensitive_source = crate::prompt_security::SensitiveLatchSource::Heuristic;
            self.sensitive_input.store(false, Ordering::Release);
        }
    }

    /// Whether a program has started drawing a synchronized output frame.
    pub fn synchronized_output(&self) -> bool {
        self.synchronized_frame.load(Ordering::Acquire)
    }

    /// Consume and clear the atomic dirty flag.
    pub fn take_dirty(&self) -> bool {
        if self.synchronized_output() {
            let mut inner = self.inner.lock();
            if inner.parser.sync_timeout().elapsed() {
                let EngineInner { parser, term, event_proxy, screen_switch, total_scrolled_lines, keyboard, .. } = &mut *inner;
                parser.stop_sync(&mut screen_switch::Handler{term,state:screen_switch,event_proxy,keyboard});
                selection_edges::follow_output(term);
                event_proxy.color_queries.complete(term.colors(), event_proxy);
                let advanced = std::mem::take(&mut screen_switch.primary_advance);
                *total_scrolled_lines += advanced;
                if std::mem::take(&mut screen_switch.history_trimmed) || advanced != 0 {
                    selection_edges::after_history_trim(&mut inner);
                }
                self.synchronized_frame.store(false, Ordering::Release);
                self.update_prompt_sensitivity(&mut inner);
                self.output_revision.fetch_add(1, Ordering::Release);
                self.dirty.mark();
            }
        }
        self.dirty.take()
    }

    /// Check if new output arrived since last render.
    pub fn is_dirty(&self) -> bool {
        self.dirty.is_dirty()
    }

    /// Drain side-channel OSC / title / bell / clipboard events.
    pub fn drain_side_events(&self) -> Vec<TerminalSideEvent> {
        let mut q = self.side_events.lock();
        q.drain(..).collect()
    }

    /// Resize grid while preserving reading position anchor across reflow (#3319).
    /// Returns `true` if dimensions actually changed.
    pub fn resize(&self, cols: usize, rows: usize) -> bool {
        let dims = TermDimensions::new(cols, rows);
        let mut inner = self.inner.lock();
        let grid = inner.term.grid();
        if inner.parser.sync_timeout().open()
            || (grid.columns() == dims.cols && grid.screen_lines() == dims.rows)
        {
            return false;
        }
        let position = (!inner.term.mode().contains(TermMode::ALT_SCREEN))
            .then(|| reading_position::ReadingPosition::capture(grid, inner.reading_remainder))
            .flatten();
        inner.keyboard.resize_output(dims.cols,dims.rows);
        if let Some(old)=inner.screen_switch.primary.take(){
            inner.screen_switch.primary=Some(Arc::new(old.resize(dims.cols,dims.rows)));
        }
        let old_cols = inner.term.grid().columns();
        let old_history = inner.term.grid().history_size() as i64;
        let in_alt_screen = inner.term.mode().contains(TermMode::ALT_SCREEN);
        inner.screen_switch.archive_markers = Default::default();
        inner.screen_switch.reset_completion();
        grid_resize::resize(&mut inner,dims);
        if !in_alt_screen && dims.cols != old_cols {
            let new_history = inner.term.grid().history_size() as i64;
            let delta = new_history - old_history;
            let first_retained = (inner.total_scrolled_lines - new_history).max(0);
            let last_valid = inner.total_scrolled_lines + inner.term.grid().screen_lines() as i64;
            inner.line_timestamps.rebase_after_cols_change(delta, first_retained, last_valid);
        }
        inner.screen_switch.scroll_region = None;
        let grid=inner.term.grid();
        let cursor=grid.cursor.point;
        let cursor_text=extract_line_trimmed(grid,cursor.line.0);
        let predecessor=cursor.line.0-1;
        let wrapped=predecessor>=-(grid.history_size() as i32) && grid[Line(predecessor)][Column(grid.columns()-1)].flags.contains(CellFlags::WRAPLINE);
        inner.keyboard.sync_output_cursor(cursor.line.0.max(0) as usize,cursor.column.0,cursor_text,wrapped);
        self.grid_layout_revision.fetch_add(1, Ordering::Release);
        inner.reading_remainder = 0;
        if let Some((offset, remainder)) = position.and_then(|saved| saved.resolve(inner.term.grid())) {
            let delta = offset as i32 - inner.term.grid().display_offset() as i32;
            if delta != 0 {
                inner.pending_output_scroll = false;
        inner.term.scroll_display(Scroll::Delta(delta));
            }
            inner.reading_remainder = remainder;
        }
        self.dirty.mark();
        true
    }

    pub fn dimensions(&self) -> (usize, usize) {
        let inner = self.inner.lock();
        (
            inner.term.grid().columns(),
            inner.term.grid().screen_lines(),
        )
    }

    pub(crate) fn win32_epoch(&self) -> Option<u64> {
        let inner = self.inner.lock();
        let state = &inner.screen_switch;
        (state.win32 == Some(true)).then_some(state.win32_epoch)
    }

    pub(crate) fn x10_mouse(&self) -> bool {
        self.inner.lock().screen_switch.x10_mouse
    }

    pub(crate) fn mouse_encoding(&self) -> crate::input::MouseEncoding {
        use crate::input::MouseEncoding;
        let inner = self.inner.lock();
        if inner.screen_switch.pixel_mouse {
            MouseEncoding::Pixels
        } else if inner.term.mode().contains(TermMode::SGR_MOUSE) {
            MouseEncoding::Sgr
        } else {
            MouseEncoding::Legacy
        }
    }

    pub fn mode(&self) -> TermMode {
        let inner=self.inner.lock();
        *inner.term.mode() | inner.keyboard.mode()
    }

    pub(crate) fn scroll_position(&self) -> (i32, i32, i32) {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        (grid.display_offset() as i32, grid.history_size() as i32, grid.screen_lines() as i32)
    }

    pub(super) fn set_scroll_on_output(&self, enabled: bool) {
        let mut inner = self.inner.lock();
        inner.scroll_on_output = enabled;
        if !enabled {
            inner.pending_output_scroll = false;
        }
    }

    pub(crate) fn consume_output_scroll(&self) {
        let mut inner = self.inner.lock();
        if !inner.parser.sync_timeout().open() && std::mem::take(&mut inner.pending_output_scroll) && inner.term.grid().display_offset() > 0 {
            inner.reading_remainder = 0;
            inner.term.scroll_display(Scroll::Bottom);
        }
    }

    pub fn scroll_display(&self, delta: i32) {
        let mut inner = self.inner.lock();
        inner.reading_remainder = 0;
        inner.pending_output_scroll = false;
        inner.term.scroll_display(Scroll::Delta(delta));
        self.dirty.mark();
    }

    pub fn scroll_to_bottom(&self) {
        let mut inner = self.inner.lock();
        if inner.term.grid().display_offset() == 0 { return; }
        inner.reading_remainder = 0;
        inner.term.scroll_display(Scroll::Bottom);
        self.dirty.mark();
    }

    pub fn clear_scrollback(&self) {
        let mut inner = self.inner.lock();
        inner.reading_remainder = 0;
        inner.screen_switch.archive_markers = Default::default();
        inner.term.grid_mut().clear_history();
        inner.term.grid_mut().truncate();
        selection_edges::follow_output(&mut inner.term);
        selection_edges::after_history_trim(&mut inner);
        self.grid_layout_revision.fetch_add(1, Ordering::Release);
        let first_screen_line = inner.total_scrolled_lines;
        inner.line_timestamps.retain_from(first_screen_line);
        inner.images.reclaim_erased();
        self.dirty.mark();
    }

    /// Like xterm SelectionService, move an edge between the two cells
    /// of a wide glyph to the far side of that glyph. Only the pointer's
    /// own row is adjusted; intermediate rows keep fixed block columns.
    pub(crate) fn pointer_selection_edge(
        &self,
        col: usize,
        row: usize,
        right: bool,
    ) -> (usize, Side) {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let boundary = col + usize::from(right);
        if row < grid.screen_lines() && boundary < grid.columns() {
            let line = Line(row as i32 - grid.display_offset() as i32);
            if grid[line][Column(boundary)].flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                return (boundary, Side::Right);
            }
        }
        (col, if right { Side::Right } else { Side::Left })
    }

    /// Start a new selection at viewport `(col, row)`.
    pub fn start_selection(&self, kind: SelectionType, col: usize, viewport_row: usize, side: Side) {
        let mut inner = self.inner.lock();
        inner.search_selection = false;
        let offset = inner.term.grid().display_offset() as i32;
        let line = Line(viewport_row as i32 - offset);
        let point = Point::new(line, Column(col.min(inner.term.grid().columns().saturating_sub(1))));
        if matches!(kind, SelectionType::Semantic | SelectionType::Lines) {
            word_selection::begin(&mut inner, point, kind);
        } else {
            inner.word_drag=None;
            inner.selection_edges = (kind == SelectionType::Simple)
                .then(|| selection_edges::Edges::pressed(point, side, inner.total_scrolled_lines));
            inner.term.selection = Some(Selection::new(kind, point, side));
        }
        self.dirty.mark();
    }

    /// Update active selection endpoint to viewport `(col, row)`.
    pub fn update_selection(&self, col: usize, viewport_row: usize, side: Side) {
        self.move_selection_end(col, viewport_row, side, false);
    }

    /// Shift-click extends the original anchor, including an empty single-click
    /// anchor. After a multi-click only the moving endpoint follows the pointer.
    pub(crate) fn extend_selection(&self, col: usize, viewport_row: usize, side: Side) -> bool {
        self.move_selection_end(col, viewport_row, side, true)
    }

    fn move_selection_end(&self, col: usize, viewport_row: usize, side: Side, incremental: bool) -> bool {
        let mut inner = self.inner.lock();
        // Select All has no moving anchor. Shift-click cannot shorten it.
        if inner.term.selection.as_ref().is_none_or(|s| s.ty == SelectionType::Lines) {
            return false;
        }
        if inner.word_drag.is_none() {
            inner.search_selection = false;
        }
        let offset = inner.term.grid().display_offset() as i32;
        let cols = inner.term.grid().columns();
        let line = Line(viewport_row as i32 - offset);
        let point = Point::new(line, Column(col.min(cols.saturating_sub(1))));
        if let Some(anchor) = inner.word_drag {
            inner.selection_edges = None;
            anchor.extend(&mut inner, point, side, incremental);
        } else if let Some(mut edges) = inner.selection_edges {
            if edges.moved(point, side, inner.total_scrolled_lines) {
                inner.term.selection = edges.project(&inner.term);
            } else if let Some(sel) = inner.term.selection.as_mut() {
                sel.update(point, side);
            }
            inner.selection_edges = Some(edges);
        } else if let Some(sel) = inner.term.selection.as_mut() {
            sel.update(point, side);
        }
        self.dirty.mark();
        true
    }

    /// Snapshot current terminal output pressure (`getTerminalOutputPressure`, `04d3-063`).
    pub fn output_pressure(&self) -> output_pressure::TerminalOutputPressureSnapshot {
        let inner = self.inner.lock();
        let now_ms = inner.pressure_epoch.elapsed().as_millis() as u64;
        let saturated = output_pressure::is_terminal_scrollback_saturated(
            inner.term.grid().screen_lines(),
            inner.emulation_options.scrolling_history,
            inner.term.grid().total_lines(),
        );
        inner.output_pressure.snapshot_at(now_ms, saturated)
    }

    /// True when hot-path side work should degrade under active flood pressure (`04d3-063`).
    pub fn should_degrade_side_work(&self) -> bool {
        let snap = self.output_pressure();
        snap.large_output || snap.long_line
    }

    /// True when keyword-highlight regex scans should degrade (`04d3-063`).
    pub fn should_degrade_keyword_highlight(&self, chunk_len: usize) -> bool {
        let inner = self.inner.lock();
        let now_ms = inner.pressure_epoch.elapsed().as_millis() as u64;
        inner
            .output_pressure
            .should_degrade_keyword_highlight_at(chunk_len, now_ms)
    }

    /// True when per-line timestamp stamping is suppressed by a true output flood (`04d3-063`).
    pub fn should_skip_line_timestamps(&self) -> bool {
        let inner = self.inner.lock();
        let now_ms = inner.pressure_epoch.elapsed().as_millis() as u64;
        inner.output_pressure.should_skip_line_timestamps_at(now_ms)
    }

    /// Record whether this terminal pane is currently visible (`setTerminalOutputPressureVisibility`).
    pub fn set_output_pressure_visibility(&self, visible: bool) {
        self.inner.lock().output_pressure.set_visibility(visible);
    }

    /// Reset accumulated output pressure state (`resetTerminalOutputPressure`).
    pub fn reset_output_pressure(&self) {
        self.inner.lock().output_pressure.reset();
    }
}
