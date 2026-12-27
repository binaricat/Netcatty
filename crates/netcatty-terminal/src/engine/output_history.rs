//! Chronological display text for a full-screen program without primary scrollback.
//! Cursor-addressed redraws on the same row replace text. Moving to a different
//! row commits the old one, so returning to it won't destroy what was shown.
use super::history_preview::SavedRows;
use std::{collections::VecDeque, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use vte::Params;

const MAX_ROWS: usize = 2000;
const MAX_CHARS: usize = 200_000;

#[derive(Default)]
struct Line {
    text: String,
    cells: usize,
    utf16_units: usize,
    wrapped: bool,
}
struct Cursor {
    row: usize,
    col: usize,
    origin: bool,
    wrap: bool,
}
pub(super) struct OutputHistory {
    lines: VecDeque<Line>,
    chars: usize,
    current: Line,
    col: usize,
    row: usize,
    cols: usize,
    rows: usize,
    top: usize,
    bottom: usize,
    origin: bool,
    wrap: bool,
    saved: Option<Cursor>,
    open_grapheme: Option<usize>,
    clipped_grapheme: Option<String>,
    protected_final_wide: bool,
    c1: Option<Vec<u8>>,
    hidden_control_string: bool,
    cache: Option<Arc<SavedRows>>,
}
impl Default for OutputHistory {
    fn default() -> Self {
        Self {
            lines: Default::default(),
            chars: 0,
            current: Default::default(),
            col: 0,
            row: 0,
            cols: 1_000_000,
            rows: 1_000_000,
            top: 0,
            bottom: 999_999,
            origin: false,
            wrap: true,
            saved: None,
            open_grapheme: None,
            clipped_grapheme: None,
            protected_final_wide: false,
            c1: None,
            hidden_control_string: false,
            cache: None,
        }
    }
}

// Find the full intersected grapheme when a cursor addresses a cell inside a wide glyph.
fn cell_bound(text: &str, target: usize, ceil: bool) -> (usize, usize) {
    if text.is_ascii() {
        let cell = target.min(text.len());
        return (cell, cell);
    }
    let mut cell = 0;
    for (index, glyph) in text.grapheme_indices(true) {
        let end = cell + glyph.width();
        if target == cell {
            return (index, cell);
        }
        if target < end {
            return if ceil {
                (index + glyph.len(), end)
            } else {
                (index, cell)
            };
        }
        cell = end;
    }
    (text.len(), cell)
}
impl OutputHistory {
    pub(super) fn resize(&mut self, cols: usize, rows: usize) {
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
        self.top = 0;
        self.bottom = rows.saturating_sub(1);
        self.row = self.row.min(self.bottom);
        if cols < self.cols && self.current.cells > cols {
            let (i, n) = cell_bound(&self.current.text, cols, false);
            self.current.text.truncate(i);
            self.current.utf16_units = self.current.text.encode_utf16().count();
            self.current.cells = n;
        }
        self.col = self.col.min(cols.saturating_sub(1));
        self.cols = cols.max(1);
        self.rows = rows.max(1);
        self.cache = None;
    }
    pub(super) fn sync_cursor(&mut self, row: usize, col: usize, text: String, wrapped: bool) {
        self.row = row.min(self.rows - 1);
        self.col = col.min(self.cols - 1);
        if self.current.text != text || self.current.wrapped != wrapped {
            self.current = Line {
                cells: text.width(),
                utf16_units: text.encode_utf16().count(),
                text,
                wrapped,
            };
            self.protected_final_wide = false;
            self.open_grapheme = None;
            self.clipped_grapheme = None;
            self.cache = None;
        }
    }
    pub(super) fn begin_chunk(&mut self) {
        self.protected_final_wide = false;
    }
    pub(super) fn control_boundary(&mut self) {
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
    }
    fn commit(&mut self, wrapped: bool) {
        let line = std::mem::take(&mut self.current);
        self.chars += line.utf16_units;
        self.lines.push_back(line);
        while self.lines.len() > MAX_ROWS || self.chars > MAX_CHARS && self.lines.len() > 1 {
            if let Some(old) = self.lines.pop_front() {
                self.chars -= old.utf16_units;
            }
        }
        self.current.wrapped = wrapped;
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
        self.col = 0;
        self.cache = None;
    }
    fn vertical(&mut self, row: usize, col: usize) {
        if row != self.row && !self.current.text.is_empty() {
            self.commit(false);
        }
        self.row = row;
        self.col = col.min(self.cols - 1);
    }
    fn down(&self, n: usize) -> usize {
        self.row.saturating_add(n).min(if self.row <= self.bottom {
            self.bottom
        } else {
            self.rows - 1
        })
    }
    fn up(&self, n: usize) -> usize {
        self.row
            .saturating_sub(n)
            .max(if self.row >= self.top { self.top } else { 0 })
    }
    pub(super) fn print(&mut self, c: char) {
        // xterm ignores discretionary hyphens rather than painting a cell.
        if c == '\u{ad}' {
            return;
        }
        self.cache = None;
        if self.current.utf16_units >= MAX_CHARS {
            self.commit(false);
        }
        let mut buf = [0u8; 4];
        let ch = c.encode_utf8(&mut buf);
        if self.hidden_control_string {
            return;
        }
        if let Some(mut sequence) = self.c1.take() {
            if c.is_ascii() {
                sequence.push(c as u8);
            }
            if ('@'..='~').contains(&c) {
                let mut parser = vte::Parser::new();
                parser.advance(&mut C1Control(self), &sequence);
            } else if sequence.len() < 256 {
                self.c1 = Some(sequence);
            }
            return;
        }
        if let Some(mut dropped) = self.clipped_grapheme.take() {
            if !c.is_ascii() && dropped.len() < MAX_CHARS {
                dropped.push(c);
                if dropped.graphemes(true).count() == 1 {
                    self.clipped_grapheme = Some(dropped);
                    return;
                }
            }
        }
        if let Some(start) = self
            .open_grapheme
            .filter(|_| self.col == self.current.cells && !c.is_ascii())
        {
            if ('\u{300}'..='\u{36f}').contains(&c) {
                self.current.text.push(c);
                self.current.utf16_units += 1;
                return;
            }
            let last = &self.current.text[start..];
            let mut join = String::with_capacity(last.len() + ch.len());
            join.push_str(last);
            join.push_str(ch);
            if join.graphemes(true).count() == 1 {
                let cells = self.current.cells.saturating_sub(last.width()) + join.width();
                self.current.text.push(c);
                self.current.utf16_units += c.len_utf16();
                self.current.cells = cells;
                self.col = cells;
                return;
            }
        }
        let width = ch.width();
        let prior = self.open_grapheme.take();
        if !self.wrap
            && self.col >= self.cols
            && self.current.cells == self.cols
            && !self.current.text.is_ascii()
        {
            self.protected_final_wide =
                cell_bound(&self.current.text, self.cols - 1, false).1 < self.cols - 1;
        }
        if self.protected_final_wide {
            self.col = if width == 2 { self.cols - 1 } else { self.cols };
            self.clipped_grapheme = Some(ch.to_owned());
            return;
        }
        if !self.wrap && width == 2 && self.col >= self.cols.saturating_sub(1) {
            self.col = self.cols - 1;
            self.clipped_grapheme = Some(ch.to_owned());
            return;
        }
        if self.col > 0
            && (self.col + width > self.cols
                || self.col >= self.cols && width == 0 && prior.is_none())
        {
            if self.wrap {
                self.row = self.down(1);
                self.commit(true);
            } else {
                self.col = self.cols.saturating_sub(width);
            }
        }
        if self.col >= self.current.cells {
            self.current.utf16_units += self.col - self.current.cells + c.len_utf16();
            self.current
                .text
                .extend(std::iter::repeat_n(' ', self.col - self.current.cells));
            self.open_grapheme = Some(self.current.text.len());
            self.current.text.push(c);
            self.col += width;
            self.current.cells = self.col;
        } else {
            let (start, cell_start) = cell_bound(&self.current.text, self.col, false);
            let (end, cell_end) = cell_bound(&self.current.text, self.col + width, true);
            let replacement = format!(
                "{}{}{}",
                " ".repeat(self.col - cell_start),
                ch,
                " ".repeat(cell_end.saturating_sub(self.col + width))
            );
            self.current.utf16_units = self.current.utf16_units
                - self.current.text[start..end].encode_utf16().count()
                + replacement.encode_utf16().count();
            self.current.text.replace_range(start..end, &replacement);
            self.col += width;
            self.current.cells = self.current.cells.max(self.col);
        }
    }
    pub(super) fn execute(&mut self, b: u8) {
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
        match b {
            0x9b => {
                self.c1 = Some(vec![27, b'[']);
                return;
            }
            0x90 | 0x98 | 0x9d | 0x9e | 0x9f => {
                self.hidden_control_string = true;
                return;
            }
            7 | 0x9c if self.hidden_control_string => {
                self.hidden_control_string = false;
                return;
            }
            _ if self.hidden_control_string => return,
            _ => {}
        }
        match b {
            b'\r' => self.col = 0,
            8 => self.col = self.col.saturating_sub(1),
            b'\n' => {
                self.row = self.down(1);
                self.commit(false);
            }
            b'\t' => {
                for _ in 0..8 - self.col % 8 {
                    self.print(' ');
                }
            }
            _ => {}
        }
    }
    fn save(&mut self) {
        self.saved = Some(Cursor {
            row: self.row,
            col: self.col,
            origin: self.origin,
            wrap: self.wrap,
        });
    }
    fn restore(&mut self) {
        if let Some(c) = &self.saved {
            let (row, col) = (c.row, c.col);
            self.origin = c.origin;
            self.wrap = c.wrap;
            if self.row != row && !self.current.text.is_empty() {
                self.commit(false);
            }
            self.vertical(row.min(self.rows - 1), col);
        }
    }
    pub(super) fn escape(&mut self, b: u8) {
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
        if self.hidden_control_string {
            if b == 92 {
                self.hidden_control_string = false;
            }
            return;
        }

        match b {
            b'7' => self.save(),
            b'8' => self.restore(),
            b'D' | b'E' => {
                let col = if b == b'D' { self.col } else { 0 };
                self.row = self.down(1);
                self.commit(false);
                self.col = col;
            }
            b'M' => {
                let target = self.up(1);
                let col = self.col;
                if self.row == self.top && !self.current.text.is_empty() {
                    self.commit(false);
                }
                self.vertical(target, col);
            }
            b'c' => {
                if !self.current.text.is_empty() {
                    self.commit(false);
                }
                self.top = 0;
                self.bottom = self.rows - 1;
                self.origin = false;
                self.wrap = true;
                self.saved = None;
                self.vertical(0, 0);
            }
            _ => {}
        }
    }
    pub(super) fn control(&mut self, params: &Params, inter: &[u8], cmd: char) {
        self.protected_final_wide = false;
        self.open_grapheme = None;
        self.clipped_grapheme = None;
        let param = |i| {
            usize::from(
                params
                    .iter()
                    .nth(i)
                    .and_then(|p| p.first().copied())
                    .unwrap_or(0),
            )
        };
        let n = param(0).max(1);
        if inter == b"?" && matches!(cmd, 'h' | 'l') {
            for p in params.iter() {
                match p.first() {
                    Some(6) => {
                        self.origin = cmd == 'h';
                        self.vertical(if self.origin { self.top } else { 0 }, 0);
                    }
                    Some(7) => self.wrap = cmd == 'h',
                    _ => {}
                }
            }
            return;
        }
        if !inter.is_empty() {
            return;
        }
        match cmd {
            's' => self.save(),
            'u' => self.restore(),
            'r' => {
                let top = n.min(self.rows) - 1;
                let bottom = if param(1) == 0 {
                    self.rows
                } else {
                    param(1).min(self.rows)
                } - 1;
                if bottom > top {
                    self.top = top;
                    self.bottom = bottom;
                    self.vertical(if self.origin { top } else { 0 }, 0);
                }
            }
            'H' | 'f' | 'd' => {
                let row = if self.origin {
                    (self.top + n - 1).min(self.bottom)
                } else {
                    (n - 1).min(self.rows - 1)
                };
                self.vertical(
                    row,
                    if cmd == 'd' {
                        self.col
                    } else {
                        param(1).saturating_sub(1)
                    },
                );
            }
            'A' | 'F' => self.vertical(self.up(n), if cmd == 'F' { 0 } else { self.col }),
            'B' | 'E' => self.vertical(self.down(n), if cmd == 'E' { 0 } else { self.col }),
            'G' => self.col = (n - 1).min(self.cols - 1),
            'C' => self.col = (self.col.min(self.cols - 1) + n).min(self.cols - 1),
            'D' => self.col = self.col.min(self.cols - 1).saturating_sub(n),
            'K' => {
                match param(0) {
                    0 => {
                        let (i, n) = cell_bound(&self.current.text, self.col, false);
                        self.current.text.truncate(i);
                        self.current.cells = n;
                    }
                    1 => {
                        let (i, n) = cell_bound(&self.current.text, self.col + 1, true);
                        self.current.text.replace_range(..i, &" ".repeat(n));
                    }
                    2 => {
                        self.current.text.clear();
                        self.current.cells = 0;
                    }
                    _ => return,
                };
                self.current.utf16_units = self.current.text.encode_utf16().count();
                self.cache = None;
            }
            _ => {}
        }
    }
    pub(super) fn preview(&mut self) -> Option<Arc<SavedRows>> {
        if let Some(rows) = &self.cache {
            return Some(rows.clone());
        }
        let mut runs: Vec<String> = vec![];
        for line in self
            .lines
            .iter()
            .chain((!self.current.text.is_empty()).then_some(&self.current))
        {
            if line.wrapped {
                if let Some(prev) = runs.last_mut().filter(|prev| !prev.is_empty()) {
                    prev.push_str(&line.text);
                    continue;
                }
            }
            runs.push(line.text.clone());
        }
        if runs.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for run in runs {
            super::history_preview::split_plain_rows(&run, self.cols, &mut rows);
        }
        let view = Arc::new(SavedRows {
            viewport_top: rows.len().saturating_sub(self.rows),
            viewport_rows: self.rows,
            rows,
            has_scrollback: false,
        });
        self.cache = Some(view.clone());
        Some(view)
    }
}

#[cfg(test)]
impl OutputHistory {
    pub(super) fn retained_text(&self) -> Vec<&str> {
        self.lines
            .iter()
            .chain((!self.current.text.is_empty()).then_some(&self.current))
            .map(|line| line.text.as_str())
            .collect()
    }
}

struct C1Control<'a>(&'a mut OutputHistory);
impl vte::Perform for C1Control<'_> {
    fn csi_dispatch(&mut self, params: &Params, inter: &[u8], ignore: bool, cmd: char) {
        if !ignore {
            self.0.control(params, inter, cmd);
        }
    }
}

#[cfg(test)]
mod limits {
    use super::*;
    #[test]
    fn bounds_output_by_both_utf16_units_and_committed_line_count() {
        let mut history = OutputHistory::default();
        for n in 0..2100 {
            for c in format!("row-{n}").chars() {
                history.print(c);
            }
            history.execute(b'\n');
        }
        assert_eq!(history.retained_text().len(), 2000);
        assert_eq!(history.retained_text()[0], "row-100");
        for _ in 0..220 {
            for _ in 0..1000 {
                history.print('X');
            }
            history.execute(b'\n');
        }
        assert_eq!(history.retained_text().len(), 200);
        assert_eq!(history.chars, MAX_CHARS);
    }
}
