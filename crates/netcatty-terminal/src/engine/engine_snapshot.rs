use super::*;

impl TerminalEngine {
    /// Report presence without allocating or exposing the selected text.
    pub fn has_selection(&self) -> bool {
        let inner = self.inner.lock();
        inner.term.selection.as_ref().is_some_and(|s| {
            s.to_range(&inner.term).is_some()
                || inner.selection_edges.is_some_and(|edges| edges.has_clipped_span())
        })
    }

    pub(crate) fn selection_kind(&self) -> Option<SelectionType> {
        self.inner.lock().term.selection.as_ref().map(|selection| selection.ty)
    }

    pub fn clear_selection(&self) {
        let mut inner = self.inner.lock();
        inner.word_drag = None;
        inner.selection_edges = None;
        inner.search_selection = false;
        if inner.term.selection.take().is_some() {
            self.dirty.store(true, Ordering::Release);
        }
    }

    /// Select the entire terminal buffer (scrollback history + visible screen).
    pub fn select_all(&self) {
        let mut inner = self.inner.lock();
        selection_edges::select_all(&mut inner.term);
        inner.word_drag = None;
        inner.selection_edges = None;
        inner.search_selection = false;
        self.dirty.store(true, Ordering::Release);
    }

    /// Right edge and first visible row of the selected output, in viewport cells.
    pub fn selection_ai_anchor(&self)->Option<(usize,usize)> {
        let state=self.inner.lock();
        let range=state.term.selection.as_ref()?.to_range(&state.term)?;
        let grid=state.term.grid();
        let top=range.start.line.0 + grid.display_offset() as i32;
        if top<0 || top>=grid.screen_lines() as i32{return None;}
        // Electron gates the action on xterm.getSelection(), not hasSelection().
        // A range can survive an erase or cover only unwritten trailing cells.
        // Probe the raw rows without building a clipboard string on every frame.
        let has_text = (range.start.line.0..=range.end.line.0).any(|index| {
            let row = &grid[Line(index)];
            if index < range.end.line.0
                && (range.is_block || !row[Column(grid.columns() - 1)].flags.contains(CellFlags::WRAPLINE))
            {
                return true; // A hard newline is also raw selection content.
            }
            let start = if index == range.start.line.0 || range.is_block {
                range.start.column.0
            } else {
                0
            };
            start < selection_text::written_columns(&row[..])
        });
        if !has_text {
            return None;
        }
        let right=if range.start.line!=range.end.line{grid.columns()}else{(range.end.column.0+1).min(grid.columns())};
        Some((right,top as usize))
    }

    /// Copy the active selection. When `normalize` is `true`, joins soft-wrapped rows
    /// (`Flags::WRAPLINE`) and strips trailing display-padding spaces (#4609).
    pub fn copy_selection(&self, normalize: bool) -> Option<String> {
        use selection_text::CopyMode;
        self.selected_text(if normalize { CopyMode::Logical } else { CopyMode::Raw })
    }

    pub(crate) fn copy_preview_selection(&self) -> Option<String> {
        self.selected_text(selection_text::CopyMode::History)
    }

    fn selected_text(&self, mode: selection_text::CopyMode) -> Option<String> {
        let inner = self.inner.lock();
        let range = selection_edges::logical_range(&inner)?;
        selection_text::clipboard_text(inner.term.grid(), range, mode, inner.selection_edges)
    }

    pub(super) fn search_revision(&self) -> (u64, u64) {
        (self.output_revision.load(Ordering::Acquire), self.grid_layout_revision.load(Ordering::Acquire))
    }

    /// Search across scrollback and visible viewport.
    pub fn search(&self, state: &mut SearchState) {
        state.last_search_revision = self.search_revision();
        state.matches = Arc::default();
        state.marker_lifetime = None;
        state.decorations = None;
        state.overlapping = 0;
        state.regex_error = None;
        if state.query.is_empty() {
            state.active_index = 0;
            return;
        }
        let pattern = match search::Pattern::new(state) {
            Ok(pattern) => pattern,
            Err(err) => {
                state.regex_error = Some(err.to_string());
                state.active_index = 0;
                return;
            }
        };
        let mut matches = Vec::new();
        {
            let mut inner = self.inner.lock();
            state.paint_origin = (inner.screen_switch.generation, inner.screen_switch.search_top);
            search::scan(inner.term.grid(), &pattern, &mut matches);
            state.install_matches(matches);
            state.marker_lifetime = (!state.matches.is_empty()).then(|| Arc::new(()));
            inner.screen_switch.search_markers.reset(
                state.marker_lifetime.as_ref().map(Arc::downgrade).unwrap_or_default(),
            );
        }
        if state.active_index >= state.matches.len() {
            state.active_index = 0;
        }
    }

    /// Scroll the viewport so a given `SearchMatch` is visible.
    pub fn scroll_to_match(&self, m: &SearchMatch) {
        self.select_match(m, true, false);
    }

    pub(super) fn select_match(&self, m: &SearchMatch, scroll: bool, scanned: bool) {
        let mut inner = self.inner.lock();
        let rows = inner.term.grid().screen_lines() as i32;
        let grid = inner.term.grid();
        // Public callers may retain a result across reflow. Validate both
        // endpoints before converting the exclusive end to an anchor span.
        if m.line < -(grid.history_size() as i32)
            || m.end_line >= rows
            || (m.end_line, m.col_end) <= (m.line, m.col_start)
            || m.col_end == 0
        {
            return;
        }
        let start = Point::new(Line(m.line), Column(m.col_start));
        let end = Point::new(Line(m.end_line), Column(m.col_end - 1));
        if m.col_end > grid.columns() || m.col_start >= grid.columns() {
            // Only freshly scanned single-row matches may reach clipped cells.
            if !scanned || m.line != m.end_line || !inner.term.mode().contains(TermMode::ALT_SCREEN)
                || m.col_end > grid[start.line][..].len()
            {
                return;
            }
            let edges = selection_edges::Edges::fixed(
                start, m.col_end - m.col_start - 1, inner.total_scrolled_lines,
            ).retained();
            if m.col_start < grid.columns() {
                let visible_end = Point::new(start.line, grid.last_column());
                word_selection::search_anchor(&mut inner, start, visible_end);
            } else {
                inner.word_drag = None;
                inner.term.selection = edges.project(&inner.term);
            }
            inner.selection_edges = Some(edges);
        } else {
            word_selection::search_anchor(&mut inner, start, end);
        }
        inner.search_selection = true;
        self.dirty.store(true, Ordering::Release);
        if !scroll { return; }
        let cur = inner.term.grid().display_offset();
        let top = -(cur as i32);
        // SearchAddon anchors on the first row. Refining a visible match
        // across a soft wrap must not displace the user's reading position.
        if (top..top + rows).contains(&m.line) { return; }
        let desired_offset = (rows / 2 - m.line).max(0) as usize;
        let target = desired_offset.min(inner.term.grid().history_size());
        let delta = target as i32 - cur as i32;
        if delta != 0 {
            inner.reading_remainder = 0;
            inner.pending_output_scroll = false;
            inner.term.scroll_display(Scroll::Delta(delta));
        }
    }

    /// Extract up to `max_rows` (capped at 300) of recent screen/scrollback text for AI/MCP `read_context`.
    pub fn screen_snapshot_text(&self, max_rows: usize) -> String {
        let limit = max_rows.clamp(1, 300);
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let screen_lines = grid.screen_lines() as i32;
        let history = grid.history_size() as i32;
        let end_line = screen_lines - 1;
        let start_line = (end_line - limit as i32 + 1).max(-history);
        let mut lines = Vec::new();
        for line_i in start_line..=end_line {
            lines.push(extract_line_trimmed(grid, line_i));
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    /// Snapshot visible viewport rows, dimensions, and cursor row for script `nct.screen.{getText,rows,cols,currentRow}`.
    pub fn viewport_snapshot(&self) -> (Vec<String>, u16, u16, u16) {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let cursor_row = grid.cursor.point.line.0.max(0) as u16;
        let mut lines = Vec::with_capacity(rows);
        for line_i in 0..(rows as i32) {
            lines.push(extract_line_trimmed(grid, line_i));
        }
        (
            lines,
            rows.min(u16::MAX as usize) as u16,
            cols.min(u16::MAX as usize) as u16,
            cursor_row,
        )
    }

    /// Read physical rows of the active terminal grid, including blank rows.
    pub fn read_screen_context(&self, range: &str, start_line: usize, max_lines: usize) -> TerminalContextSlice {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let history = grid.history_size();
        let total = history + grid.screen_lines();
        let limit = max_lines.clamp(1, 300);
        let viewport_start = history.saturating_sub(grid.display_offset());
        let end = match range {
            "head" => limit.min(total),
            "lines" => start_line.min(total.saturating_sub(1)).saturating_add(limit).min(total),
            "tail" => total,
            _ => (viewport_start + grid.screen_lines()).min(total),
        };
        let start = match range {
            "head" => 0,
            "lines" => start_line.min(total.saturating_sub(1)),
            "tail" => end.saturating_sub(limit),
            _ => viewport_start.max(end.saturating_sub(limit)),
        };
        let content = (start..end).map(|i| extract_line_trimmed(grid, i as i32 - history as i32)).collect::<Vec<_>>().join("\n");
        TerminalContextSlice {content, total_lines:total, start_line:start, end_line:end as i64-1, returned_lines:end-start, has_more_before:start>0, has_more_after:end<total, alternate_screen:inner.term.mode().contains(TermMode::ALT_SCREEN)}
    }

    /// Anchor ordinary shell input to a verified prompt. A redirect or colon echoed
    /// into that same command line must not be mistaken for a new interactive challenge.
    pub(super) fn note_shell_echo(&self,bytes:&[u8]) {
        if bytes.iter().any(|b| matches!(b, b'\r' | b'\n')) {
            self.note_prompt_submission(std::str::from_utf8(bytes).unwrap_or("").trim());
        }
        if bytes==[21] && self.completion_line().is_some(){
            self.inner.lock().pending_completion_redraw=Some(String::new());
            return;
        }
        let mut inner=self.inner.lock();
        inner.pending_completion_redraw=None;
        if bytes.iter().any(|b| matches!(b, b'\r'|b'\n'|3|21)) {
            inner.screen_switch.reset_completion();
            inner.typing_at_prompt=None;return;
        }
        if inner.typing_at_prompt.is_some() || self.sensitive_input.load(Ordering::Acquire) || inner.term.mode().contains(TermMode::ALT_SCREEN) {return;}
        let grid=inner.term.grid();
        let point=grid.cursor.point;
        let prefix=extract_line_trimmed(grid,point.line.0);
        if (crate::compose_context::shell_prompt_marker(&prefix) || crate::file_path::windows_prompt(&prefix).is_some()) && (point.column.0..grid.columns()).all(|col|grid[point.line][Column(col)].c.is_whitespace()){
            let prefix=(0..point.column.0).filter_map(|col|{
                let cell=&grid[point.line][Column(col)];
                if cell.flags.intersects(CellFlags::WIDE_CHAR_SPACER|CellFlags::LEADING_WIDE_CHAR_SPACER){return None}
                let mut value=cell.c.to_string();if let Some(marks)=cell.zerowidth(){value.extend(marks)}Some(value)
            }).collect();
            inner.screen_switch.begin_completion(point.line);
            inner.typing_at_prompt=Some((inner.total_scrolled_lines + i64::from(point.line.0),prefix));
        }
    }

    /// Only offer edits to an echoed shell command at its current end.
    pub fn completion_line(&self)->Option<(String,usize,usize)>{
        let mut inner=self.inner.lock();
        let grid=inner.term.grid();
        if inner.term.mode().contains(TermMode::ALT_SCREEN)||grid.display_offset()!=0{return None}
        let point=grid.cursor.point;
        let line_text = extract_line_trimmed(grid, point.line.0);
        if crate::prompt_security::should_block_autocomplete_for_sensitive_prompt(
            self.sensitive_input.load(Ordering::Acquire),
            Some(inner.sensitive_source),
            &line_text,
        ) {
            return None;
        }
        let (absolute,prompt)=inner.typing_at_prompt.as_ref()?;
        let start=i32::try_from(absolute-inner.total_scrolled_lines).ok()?;
        let end=point.line.0;
        if start<0 || start>end || end-start>64 || (point.column.0..grid.columns()).any(|col|!grid[point.line][Column(col)].c.is_whitespace()){return None}
        let mut text=String::new();
        for row in start..=end {
            let cells=&grid[Line(row)];
            if row<end && !cells[Column(grid.columns()-1)].flags.contains(CellFlags::WRAPLINE)
                && !inner.screen_switch.completion_continues(start, row) {return None}
            let width=if row==end {point.column.0}else{grid.columns()};
            for col in 0..width{
                let cell=&cells[Column(col)];
                if !cell.flags.intersects(CellFlags::WIDE_CHAR_SPACER|CellFlags::LEADING_WIDE_CHAR_SPACER){
                    text.push(cell.c); if let Some(rest)=cell.zerowidth(){text.extend(rest);}
                }
            }
        }
        let command=if let Some(command)=text.strip_prefix(prompt){command.to_string()}else{
            // Readline may clear the whole row on Ctrl-U. If earlier program output
            // shared this line, only the shell's actual prompt is repainted.
            let target=inner.pending_completion_redraw.as_deref()?;
            let repainted=text.strip_suffix(target)?;
            // Some readline versions reposition by the prompt's cell width without
            // printing it, leaving a prefix of the preceding output in those cells.
            if !crate::compose_context::shell_prompt_marker(repainted) && (repainted.is_empty() || !prompt.starts_with(repainted)){return None}
            let command=target.to_owned();
            inner.typing_at_prompt=Some((*absolute,repainted.to_string()));command
        };
        if inner.pending_completion_redraw.as_ref()==Some(&command){inner.pending_completion_redraw=None;}
        Some((command,point.column.0,end as usize))
    }

    pub fn idle_prompt_visible(&self) -> bool {
        self.is_idle_ready_for_command_injection(true, 0)
    }

    /// Lookup an OSC 8 or regex URL under viewport `(col, row)`, returning URI, OSC 8 origin, and span.
    pub fn terminal_url_at(&self, col: usize, viewport_row: usize) -> Option<DetectedUrl> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let line_i = viewport_row as i32 - grid.display_offset() as i32;
        let oldest = -(grid.history_size() as i32);
        let screen_lines = grid.screen_lines() as i32;
        let cols = grid.columns();
        if line_i < oldest || line_i >= screen_lines || col >= cols {
            return None;
        }
        let row = &grid[Line(line_i)];
        if let Some(link) = row[Column(col)].hyperlink() {
            let mut start = col;
            while start > 0 && row[Column(start - 1)].hyperlink().as_ref() == Some(&link) {
                start -= 1;
            }
            let mut end = col + 1;
            while end < cols && row[Column(end)].hyperlink().as_ref() == Some(&link) {
                end += 1;
            }
            return Some(DetectedUrl {
                uri: link.uri().to_owned(),
                is_osc8: true,
                col_range: Some(start..end),
            });
        }
        web_links::detect(grid, line_i, col)
    }

    /// Lookup an OSC 8 or regex URL under viewport `(col, row)`.
    pub fn url_at(&self, col: usize, viewport_row: usize) -> Option<String> {
        self.terminal_url_at(col, viewport_row).map(|detected| detected.uri)
    }

    pub(crate) fn set_base_palette(&self, palette: &crate::themes::TerminalPalette) {
        let mut state = self.inner.lock();
        if state.base_palette.as_ref() == Some(palette) {
            return;
        }
        if state.base_palette.is_some() {
            use vte::ansi::Handler;
            for index in 0..=258 {
                if state.term.colors()[index].is_some() {
                    state.term.reset_color(index);
                }
            }
        }
        state.base_palette = Some(palette.clone());
        let EngineInner { keyboard, term, event_proxy, .. } = &mut *state;
        keyboard.update_scheme(program_colors::light_scheme(palette, term.colors()), event_proxy);
    }

    pub fn set_scrollback(&self, scrollback: usize) {
        let mut inner = self.inner.lock();
        if inner.emulation_options.scrolling_history != scrollback {
            inner.emulation_options.scrolling_history = scrollback;
            let options = inner.emulation_options.clone();
            inner.term.set_options(options);
            self.grid_layout_revision.fetch_add(1, Ordering::Release);
            self.dirty.store(true, Ordering::Release);
        }
    }

    pub fn set_word_separators(&self, separators: &str) {
        let mut inner = self.inner.lock();
        if inner.emulation_options.semantic_escape_chars != separators {
            inner.emulation_options.semantic_escape_chars = separators.to_owned();
            let options = inner.emulation_options.clone();
            inner.term.set_options(options);
        }
    }

    pub fn set_user_cursor_preference(&self, shape: CursorShape, blink: bool) {
        let mut inner = self.inner.lock();
        if inner.user_cursor == (shape, blink) {
            return;
        }
        inner.user_cursor = (shape, blink);
        inner.emulation_options.default_cursor_style = vte::ansi::CursorStyle {
            shape: shape.vt(),
            blinking: blink,
        };
        let next = inner.emulation_options.clone();
        inner.term.set_options(next);
        // Like xterm, an explicit user shape/blink change clears a running
        // program's shape override. A width-only change leaves it in effect.
        vte::ansi::Handler::set_cursor_style(&mut inner.term, None);
    }

    /// Produce an immutable frame snapshot for GPUI `TerminalElement`.
    pub fn snapshot(&self, include_timestamps: bool) -> TerminalRenderSnapshot {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let cols = grid.columns();
        let rows = grid.screen_lines();
        let display_offset = grid.display_offset();
        let history_size = grid.history_size();
        let mode = *inner.term.mode();
        let cursor = grid.cursor.point;
        let cursor_row = (cursor.line.0 + display_offset as i32).max(0) as usize;
        let vt_cursor=inner.term.cursor_style().shape;
        let cursor_shape=match vt_cursor{
            vte::ansi::CursorShape::Beam=>CursorShape::Bar,
            vte::ansi::CursorShape::Underline=>CursorShape::Underline,
            _=>CursorShape::Block,
        };
        let cursor_visible =
            mode.contains(TermMode::SHOW_CURSOR) && vt_cursor!=vte::ansi::CursorShape::Hidden && cursor_row < rows;

        // Right-trimmed text and the cursor bound the gutter just as they do
        // in xterm after a trailing newline or an EL at the left margin.
        // Keep internal blank lines when there is still output below them.
        let timestamp_end = (include_timestamps && !mode.contains(TermMode::ALT_SCREEN))
            .then(|| {
                let cursor_line = cursor.line.0;
                let cursor_end = if cursor.column.0 == 0 && grid[cursor.line].line_length().0 == 0 {
                    cursor_line - 1
                } else {
                    cursor_line
                };
                (cursor_line + 1..rows as i32).rev()
                    .find(|&line| grid[Line(line)].line_length().0 > 0)
                    .unwrap_or(cursor_end)
            });

        let selection_range = inner.term.selection.as_ref().and_then(|s| s.to_range(&inner.term));
        let mut selection_ranges = Vec::new();
        let mut visible_rows = Vec::with_capacity(rows);
        let mut image_spans = Vec::new();

        for vp_row in 0..rows {
            let line_i = vp_row as i32 - display_offset as i32;
            let row = &grid[Line(line_i)];
            let mut cells = Vec::with_capacity(cols);
            for c_idx in 0..cols {
                let cell = &row[Column(c_idx)];
                if let Some(extra) = &cell.extra {
                    inner.images.span(extra, vp_row, c_idx, &mut image_spans);
                }
                // Official #3941 / 04b-266: skip cells with explicit ANSI foreground color only;
                // cells with ANSI background and default foreground still accept keyword highlights.
                let foreground = if cell.fg == screen_switch::SPACE_DEFAULT_FG
                    && cell.flags.contains(screen_switch::PRINTED_SPACE) {
                    AnsiColor::Named(NamedColor::Foreground)
                } else {
                    cell.fg
                };
                let has_ansi_color = !matches!(foreground, AnsiColor::Named(NamedColor::Foreground));
                let has_hyperlink = cell.hyperlink().is_some();
                cells.push(RenderCell {
                    c: cell.c,
                    combining: cell.zerowidth().filter(|marks| !marks.is_empty()).map(Box::from),
                    underline_color:cell.underline_color().map(|c|program_colors::extended(c,inner.term.colors())),
                    fg:program_colors::extended(foreground,inner.term.colors()),
                    bg:program_colors::extended(cell.bg,inner.term.colors()),
                    flags: cell.flags - screen_switch::PRINTED_SPACE,
                    has_ansi_color,
                    has_hyperlink,
                });
            }
            if let Some(sel) = &selection_range {
                if line_i >= sel.start.line.0 && line_i <= sel.end.line.0 {
                    let s_col = if sel.is_block || line_i == sel.start.line.0 {
                        sel.start.column.0
                    } else {
                        0
                    };
                    let e_col = if sel.is_block || line_i == sel.end.line.0 {
                        (sel.end.column.0 + 1).min(cols)
                    } else {
                        cols
                    };
                    if s_col < e_col {
                        selection_ranges.push((vp_row, s_col..e_col));
                    }
                }
            }
            let timestamp = if timestamp_end.is_some_and(|end| line_i <= end) {
                let abs_line = inner.total_scrolled_lines + line_i as i64;
                inner
                    .line_timestamps
                    .get(abs_line)
                    .and_then(|secs| {
                        use chrono::TimeZone as _;
                        Local.timestamp_opt(secs, 0).single()
                    })
                    .map(|ts| ts.format("%H:%M:%S").to_string())
            } else {
                None
            };
            visible_rows.push(RenderRow {
                line_index: line_i,
                cells,
                timestamp,
            });
        }

        let pressure_now_ms = inner.pressure_epoch.elapsed().as_millis() as u64;
        let degrade_keyword_highlight = inner
            .output_pressure
            .should_degrade_keyword_highlight_at(0, pressure_now_ms);
        TerminalRenderSnapshot {
            image_spans,
            history_generation: inner.screen_switch.generation,
            search_top: inner.screen_switch.search_top,
            search_rows: inner.screen_switch.search_markers.visible(
                inner.screen_switch.search_top - display_offset as i64, rows,
            ),
            cols,
            rows,
            display_offset,
            history_size,
            cursor_col: cursor.column.0,
            cursor_row,
            cursor_visible,
            cursor_shape,
            palette_overrides:(0..16).chain(256..=258).filter_map(|i|inner.term.colors()[i].map(|color|(i,color))).collect(),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
            mouse_mode: mode.intersects(
                TermMode::MOUSE_REPORT_CLICK
                    | TermMode::MOUSE_DRAG
                    | TermMode::MOUSE_MOTION,
            ),
            visible_rows,
            has_selection:selection_range.is_some(),
            selection_ranges,
            degrade_keyword_highlight,
        }
    }

    /// Expand a double-click word boundary on viewport `(col, row)`.
    pub fn word_bounds_at(&self, col: usize, viewport_row: usize) -> Option<(usize, usize)> {
        let inner = self.inner.lock();
        let offset = inner.term.grid().display_offset() as i32;
        let line = Line(viewport_row as i32 - offset);
        let point = Point::new(line, Column(col.min(inner.term.grid().columns().saturating_sub(1))));
        let (start,end)=word_selection::bounds(inner.term.grid(),point,&inner.emulation_options.semantic_escape_chars);
        Some((if start.line==line{start.column.0}else{0},if end.line==line{end.column.0}else{inner.term.grid().columns().saturating_sub(1)}))
    }

    /// Expand a wide-character cell coordinate cleanly.
    pub fn expand_wide_col(&self, col: usize, viewport_row: usize, dir: Direction) -> usize {
        let inner = self.inner.lock();
        let offset = inner.term.grid().display_offset() as i32;
        let point = Point::new(
            Line(viewport_row as i32 - offset),
            Column(col.min(inner.term.grid().columns().saturating_sub(1))),
        );
        inner.term.expand_wide(point, dir).column.0
    }
}


#[derive(serde::Serialize)]
#[serde(rename_all="camelCase")]
pub struct TerminalContextSlice {
    pub content: String,
    pub total_lines: usize,
    pub start_line: usize,
    pub end_line: i64,
    pub returned_lines: usize,
    pub has_more_before: bool,
    pub has_more_after: bool,
    pub alternate_screen: bool,
}

pub(super) fn extract_line_trimmed(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line_i: i32,
) -> String {
    extract_text_row(grid, line_i, false)
}

// xterm's translateToString(true) trims unused cells, including cursor padding,
// but a real printed space still occupies its cell in an exported viewport.
pub(super) fn extract_text_row(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line_i: i32,
    preserve_printed_spaces: bool,
) -> String {
    let row = &grid[Line(line_i)];
    let mut text = String::with_capacity(grid.columns());
    let mut end = 0;
    for cell in &row[..Column(grid.columns())] {
        if cell.flags.intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        // HT positions the cursor. Alacritty records it on a cell; xterm
        // exports an intervening column as a space and omits it at row end.
        let glyph = if preserve_printed_spaces && cell.c == '\t' { ' ' } else { cell.c };
        text.push(glyph);
        if let Some(combining) = cell.zerowidth() {
            text.extend(combining);
        }
        if !text.ends_with(' ') || preserve_printed_spaces && cell.flags.contains(screen_switch::PRINTED_SPACE) {
            end = text.len();
        }
    }
    text.truncate(end);
    text
}
