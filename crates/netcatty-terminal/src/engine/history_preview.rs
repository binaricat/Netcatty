//! The emulator exposes only its active screen. Retain plain primary rows at
//! the exact point an application changes screens, including split CSI writes.
use super::*;
use alacritty_terminal::{grid::Grid, term::cell::Cell};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub(crate) struct SavedRows {
    pub(super) rows: Vec<(String, bool)>,
    pub(super) has_scrollback: bool,
    pub(super) viewport_top: usize,
    pub(super) viewport_rows: usize,
}
impl SavedRows {
    pub(super) fn capture(grid: &Grid<Cell>) -> Self {
        let history = grid.history_size();
        let last = Column(grid.columns() - 1);
        let rows = (-(history as i32)..grid.screen_lines() as i32)
            .map(|row| {
                (
                    extract_text_row(grid, row, true),
                    grid[Line(row)][last].flags.contains(CellFlags::WRAPLINE),
                )
            })
            .collect();
        Self {
            rows,
            has_scrollback: history > 0,
            viewport_top: history.saturating_sub(grid.display_offset()),
            viewport_rows: grid.screen_lines(),
        }
    }
    pub(crate) fn screen_text(&self, top: usize, count: usize) -> String {
        (0..count)
            .map(|offset| self.rows.get(top + offset).map_or("", |(text, _)| text))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A history overlay is plain text. The caret snaps to the nearest
    /// grapheme boundary and never enters unused cells after the row text.
    pub(crate) fn preview_caret(&self, row: usize, x: f32) -> usize {
        let Some((text, _)) = self.rows.get(row) else { return 0 };
        let mut col = 0;
        for glyph in text.graphemes(true) {
            let width = glyph.width();
            if x < col as f32 + width as f32 / 2. {
                break;
            }
            col += width;
        }
        col
    }

    pub(crate) fn initial_top(&self) -> usize {
        self.viewport_top
    }
    // Reflow the saved primary screen while the program owns the alternate
    // screen. A user reading older output stays on the same logical line.
    pub(crate) fn resize(&self, cols: usize, rows: usize) -> Self {
        let mut output = Vec::new();
        let mut logical = String::new();
        let mut anchor = None;
        let mut top = 0;
        for (index, (text, wraps)) in self.rows.iter().enumerate() {
            if index == self.viewport_top {
                anchor = Some(logical.width());
            }
            logical.push_str(text);
            if *wraps && index + 1 < self.rows.len() {
                continue;
            }
            if let Some(prefix) = anchor.take() {
                top = output.len() + prefix / cols;
            }
            split_plain_rows(&logical, cols, &mut output);
            logical.clear();
        }
        for _ in 0..self.viewport_rows.saturating_sub(rows) {
            if !output.last().is_some_and(|(t, _)| t.is_empty()) {
                break;
            }
            output.pop();
        }
        if output.len() < rows {
            output.resize_with(rows, || (String::new(), false));
        }
        let bottom = output.len().saturating_sub(rows);
        if self.viewport_top == self.max_top(self.viewport_rows) {
            top = bottom;
        }
        Self {
            rows: output,
            has_scrollback: bottom > 0,
            viewport_top: top.min(bottom),
            viewport_rows: rows,
        }
    }
    pub(crate) fn max_top(&self, rows: usize) -> usize {
        self.rows.len().saturating_sub(rows)
    }
    pub(crate) fn page(&self, cols: usize, rows: usize, top: usize) -> TerminalEngine {
        let engine = TerminalEngine::new(cols, rows, 0);
        {
            // Fill each row separately so a switch, cursor move or attribute from the
            // remote program can never execute in the independent text preview.
            let mut inner = engine.inner.lock();
            let EngineInner { parser, term, .. } = &mut *inner;
            for (y, (text, wraps)) in self.rows.iter().skip(top).take(rows).enumerate() {
                parser.advance(term, format!("\x1b[{};1H", y + 1).as_bytes());
                parser.advance(term, text.as_bytes());
                // This plain-text replay bypasses screen_switch's print handler.
                // Only spaces present in the saved text are part of a selection.
                for col in 0..text.width().min(cols) {
                    let cell = &mut term.grid_mut()[Line(y as i32)][Column(col)];
                    if cell.c == ' ' {
                        cell.flags.insert(screen_switch::PRINTED_SPACE);
                    }
                }
                if *wraps {
                    term.grid_mut()[Line(y as i32)][Column(cols - 1)]
                        .flags
                        .insert(CellFlags::WRAPLINE);
                }
            }
        }
        engine
    }
}
impl TerminalEngine {
    pub(crate) fn visible_screen_text(&self) -> String {
        let state = self.inner.lock();
        let grid = state.term.grid();
        let first = -(grid.display_offset() as i32);
        (first..first + grid.screen_lines() as i32)
            .map(|i| extract_text_row(grid, i, true))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub(crate) fn history_generation(&self) -> u64 {
        self.inner.lock().screen_switch.generation
    }
    pub(crate) fn saved_history(&self) -> Option<Arc<SavedRows>> {
        let mut state = self.inner.lock();
        let primary = state.screen_switch.primary.clone()?;
        if primary.has_scrollback {
            Some(primary)
        } else {
            state.keyboard.output_rows().or(Some(primary))
        }
    }
}

pub(super) fn split_plain_rows(run: &str, cols: usize, rows: &mut Vec<(String, bool)>) {
    let mut row = String::new();
    let mut cells = 0;
    for glyph in run.graphemes(true) {
        let width = glyph.width();
        if cells > 0 && cells + width > cols {
            rows.push((std::mem::take(&mut row), true));
            cells = 0;
        }
        row.push_str(glyph);
        cells += width;
    }
    rows.push((row, false));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_copy_joins_only_explicit_wraps_and_preserves_hard_row_spaces() {
        let saved = SavedRows {
            rows: vec![("fullrow!".into(), false), ("short  ".into(), false),
                       ("hello   ".into(), true), ("world".into(), false)],
            viewport_rows: 4, viewport_top: 0, has_scrollback: false,
        };
        let page = saved.page(8, 4, 0);
        page.select_all();
        assert_eq!(page.copy_preview_selection().as_deref(), Some("fullrow!\nshort  \nhello world"));
    }

    #[test]
    fn screen_export_separates_printed_spaces_from_erased_and_unwritten_cells() {
        let engine = TerminalEngine::new(12, 4, 16);
        engine.feed_bytes(b"1\r\n2\r\n3\r\n4\r\n\x1b[2J\x1b[H");
        engine.feed_bytes("中😺  \r\na\tZ  \r\nX   \x1b[3G\x1b[K\r\n\x1b[8G".as_bytes());
        assert_eq!(engine.visible_screen_text(), "中😺  \na       Z  \nX \n");
        // The pre-existing query and copying paths still trim plain row endings.
        assert_eq!(engine.screen_snapshot_text(4), "中😺\na\t      Z\nX");
        engine.feed_bytes(b"\x1b[1;1H\x1b[2K\x1b[4G  \x1b[1G");
        assert!(engine.visible_screen_text().starts_with("     \n"));
        engine.feed_bytes(b"\x1b[?1049h\x1b[Halt  ");
        assert!(engine.visible_screen_text().starts_with("alt  \n"));
        let history = engine.saved_history().unwrap();
        assert!(history.rows.iter().any(|(text, _)| text == "a       Z  "));
        engine.feed_bytes(b"\x1b[?1049l");
        assert!(engine.visible_screen_text().contains("a       Z  "));
    }

    #[test]
    fn screen_export_reflows_a_whitespace_only_suffix_and_preserves_render_attributes() {
        let engine = TerminalEngine::new(12, 5, 32);
        engine.feed_bytes(b"ABCD \x1b[31;4m  \x1b[0m \r\nNEXT\r\n");
        let expected = "ABCD    \nNEXT\n\n\n";
        assert_eq!(engine.visible_screen_text(), expected);
        let snapshot = engine.snapshot(false);
        let row = &snapshot.visible_rows[0].cells;
        assert_eq!(row[4].fg, AnsiColor::Named(NamedColor::Foreground));
        assert!(!row[4].has_ansi_color);
        assert_eq!(row[5].fg, AnsiColor::Named(NamedColor::Red));
        assert!(row[5].has_ansi_color && row[5].flags.contains(CellFlags::UNDERLINE));
        assert!(row.iter().all(|cell| !cell.flags.contains(screen_switch::PRINTED_SPACE)));
        engine.resize(5, 5);
        assert_eq!(engine.visible_screen_text(), "ABCD \n   \nNEXT\n\n");
        engine.resize(12, 5);
        assert_eq!(engine.visible_screen_text(), expected);
    }

    #[test]
    fn history_preview_reflows_saved_soft_rows_without_touching_the_full_screen_program() {
        let engine = TerminalEngine::new(5, 3, 32);
        engine.feed_bytes(b"P0000\r\nP1111\r\nabcdefghi\r\nEND\r\n\x1b[?104");
        engine.feed_bytes(b"9h\x1b[HAPP");
        let saved = engine.saved_history().unwrap();
        assert!(saved.has_scrollback);
        assert!(saved
            .rows
            .iter()
            .any(|(text, wrap)| text == "abcde" && *wrap));
        engine.resize(14, 4);
        let saved = engine.saved_history().unwrap();
        assert!(saved
            .rows
            .iter()
            .any(|(text, wrap)| text == "abcdefghi" && !*wrap));
        assert_eq!(engine.screen_snapshot_text(16), "APP");
        let page = saved.page(14, 4, 0);
        page.select_all();
        assert!(page.copy_selection(true).unwrap().contains("abcdefghi"));
        assert!(engine.copy_selection(true).is_none());
        engine.feed_bytes(b"\x1b[?1049l");
        assert!(engine.saved_history().is_none());
    }
    #[test]
    fn history_preview_tracks_actual_open_row_on_resize_in_both_screens() {
        for alternate in [true, false] {
            let engine = TerminalEngine::new(10, 4, 64);
            if alternate {
                engine.feed_bytes(b"\x1b[?1049h");
            }
            engine.feed_bytes(b"abcdefgh");
            for cols in [5, 10] {
                engine.resize(cols, 4);
                let mut inner = engine.inner.lock();
                let active = extract_line_trimmed(inner.term.grid(), 0);
                let expected = if alternate && cols == 10 {
                    "abcdefgh"
                } else {
                    "abcde"
                };
                assert_eq!(active, expected, "actual xterm row at this width");
                let cursor = inner.term.grid().cursor.point;
                let output = inner.keyboard.output_rows().unwrap_or_else(|| {
                    panic!("alternate={alternate} cols={cols} cursor={cursor:?} row0={active:?}")
                });
                assert_eq!(
                    output.rows[0].0, active,
                    "alternate={alternate}, width {cols}"
                );
            }
        }
    }
}
