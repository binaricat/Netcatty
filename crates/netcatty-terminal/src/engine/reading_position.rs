//! Keep the symbol being read at the top of the viewport during a resize.
//! The primary grid and its cursor reflow synchronously under the engine lock.
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};

const MAX_GROUP_ROWS: usize = 2048;

#[derive(Clone, Copy)]
pub(super) enum ReadingPosition {
    Top,
    Content {
        lines_before_cursor: usize,
        columns_to_end: usize,
    },
}

fn wrapped(grid: &Grid<Cell>, row: i32) -> bool {
    grid[Line(row)][Column(grid.columns() - 1)]
        .flags
        .contains(Flags::WRAPLINE)
}

fn columns(grid: &Grid<Cell>, row: i32) -> usize {
    let row = &grid[Line(row)];
    let last = &row[Column(row.len() - 1)];
    // The spacer inserted ahead of a wide glyph is structural. All other
    // cells, including typed spaces and the two columns of a wide glyph,
    // keep their positions when a paragraph wraps at a different width.
    let length = row.line_length().0;
    if length < row.len() && length > 0 && row[Column(length - 1)].flags.contains(Flags::WIDE_CHAR)
    {
        return length + 1;
    }
    length.saturating_sub(usize::from(
        last.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER),
    ))
}

fn logical_end(grid: &Grid<Cell>, row: i32) -> Option<i32> {
    (row..grid.screen_lines() as i32)
        .take(MAX_GROUP_ROWS)
        .find(|&i| !wrapped(grid, i))
}

impl ReadingPosition {
    pub(super) fn capture(grid: &Grid<Cell>, remainder: usize) -> Option<Self> {
        let offset = grid.display_offset();
        if offset == 0 {
            return None;
        }
        if offset == grid.history_size() {
            return Some(Self::Top);
        }
        let top = -(offset as i32);
        let end = logical_end(grid, top)?;
        let cursor = grid.cursor.point.line.0;
        let lines_before_cursor = (top..cursor).filter(|&row| !wrapped(grid, row)).count();
        let columns_to_end = (top..=end).map(|row| columns(grid, row)).sum::<usize>();
        // Cursor-line resize can shorten the final row. Its instantaneous
        // top remains valid, but it must not inherit sub-row drift.
        let remainder = if lines_before_cursor == 0 {
            0
        } else {
            remainder
        };
        Some(Self::Content {
            lines_before_cursor,
            columns_to_end: columns_to_end.saturating_sub(remainder),
        })
    }

    pub(super) fn resolve(self, grid: &Grid<Cell>) -> Option<(usize, usize)> {
        let Self::Content {
            lines_before_cursor,
            mut columns_to_end,
        } = self
        else {
            return Some((grid.history_size(), 0));
        };
        let cursor = grid.cursor.point.line.0;
        let first = -(grid.history_size() as i32);
        let end = if lines_before_cursor == 0 {
            logical_end(grid, cursor)?
        } else {
            (first..cursor)
                .rev()
                .filter(|&row| !wrapped(grid, row))
                .nth(lines_before_cursor - 1)?
        };
        for row in (first..=end).rev().take(MAX_GROUP_ROWS) {
            let width = columns(grid, row);
            if columns_to_end <= width {
                let offset = row.saturating_neg().max(0) as usize;
                let remainder = if lines_before_cursor > 0 && row <= 0 {
                    width - columns_to_end
                } else {
                    0
                };
                return Some((offset, remainder));
            }
            columns_to_end -= width;
            if row == first || !wrapped(grid, row - 1) {
                break;
            }
        }
        // The history limit removed the specific text under the reader.
        // Keep the viewport position selected by the grid itself.
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::TerminalEngine;
    use super::*;

    fn top(engine: &TerminalEngine) -> String {
        let inner = engine.inner.lock();
        let grid = inner.term.grid();
        let line = &grid[Line(-(grid.display_offset() as i32))];
        line[..]
            .iter()
            .filter(|cell| {
                !cell
                    .flags
                    .intersects(Flags::LEADING_WIDE_CHAR_SPACER | Flags::WIDE_CHAR_SPACER)
            })
            .map(|cell| {
                let mut s = cell.c.to_string();
                if let Some(marks) = cell.zerowidth() {
                    s.extend(marks);
                }
                s
            })
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    fn scroll_to_text(engine: &TerminalEngine, wanted: &str) {
        let history = engine.inner.lock().term.grid().history_size();
        for _ in 0..=history {
            if top(engine) == wanted {
                return;
            }
            engine.scroll_display(1);
        }
        panic!("could not locate viewport row {wanted:?}");
    }

    #[test]
    fn reflow_keeps_the_same_cjk_glyph_across_several_resize_frames() {
        let engine = TerminalEngine::new(10, 4, 50);
        engine.feed_bytes("before\r\n123456789界ab  cdEFGH\r\n1\r\n2\r\n3\r\n4\r\n".as_bytes());
        scroll_to_text(&engine, "界ab  cdEF");
        engine.resize(7, 4);
        assert!(top(&engine).starts_with("89界"), "{}", top(&engine));
        engine.resize(12, 4);
        assert_eq!(top(&engine), "123456789界a");
        engine.resize(10, 4);
        assert_eq!(top(&engine), "界ab  cdEF");
        // Manual scrolling establishes a new independent reading position.
        engine.scroll_display(-1);
        assert_eq!(top(&engine), "GH");
        engine.resize(7, 4);
        assert_eq!(top(&engine), " cdEFGH", "{}", top(&engine));
    }

    #[test]
    fn reflow_keeps_repeated_lines_and_their_blank_followers_in_order() {
        let engine = TerminalEngine::new(12, 4, 100);
        let repeated = "same line repeats several times";
        engine.feed_bytes(format!("before\r\n{repeated}\r\nA\r\n\r\n{repeated}\r\nB\r\n\r\n{repeated}\r\nC\r\nend\r\n").as_bytes());
        scroll_to_text(&engine, "B");
        engine.scroll_display(1);
        let text = top(&engine);
        assert!(repeated.ends_with(&text));
        engine.resize(8, 4);
        let rows = engine.snapshot(false).visible_rows;
        let labels = rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| c.c)
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>();
        assert_eq!(labels[1], "B", "{labels:?}");
        assert_eq!(labels[2], "", "{labels:?}");
        engine.scroll_display(-2);
        assert_eq!(top(&engine), "");
        engine.resize(16, 4);
        assert_eq!(top(&engine), "");
    }

    #[test]
    fn reflow_keeps_the_symbol_across_eighty_single_column_resizes() {
        let engine = TerminalEngine::new(80, 5, 700);
        let paragraph = (0..1000)
            .map(|index| format!("{index:04} "))
            .collect::<String>();
        engine.feed_bytes(format!("first\r\n{paragraph}\r\nA\r\nB\r\nC\r\nD\r\nE").as_bytes());
        scroll_to_text(&engine, paragraph[2400..2480].trim_end());
        for width in (40..80).rev().chain(41..=80) {
            engine.resize(width, 5);
            let offset = 2400 / width * width;
            assert_eq!(
                top(&engine),
                paragraph[offset..offset + width].trim_end(),
                "width {width}"
            );
        }
    }

    #[test]
    fn reflow_leaves_both_ends_pinned_and_preserves_surviving_trimmed_content() {
        let engine = TerminalEngine::new(12, 3, 8);
        engine.feed_bytes(
            b"old-a\r\nold-b\r\nABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\r\n1\r\n2\r\n3\r\n4\r\n",
        );
        scroll_to_text(&engine, "YZ0123456789");
        engine.resize(6, 3);
        assert_eq!(top(&engine), "YZ0123");
        engine.scroll_display(100);
        engine.resize(5, 4);
        let snap = engine.snapshot(false);
        assert_eq!(snap.history_size, snap.display_offset);
        engine.scroll_to_bottom();
        engine.resize(11, 3);
        assert_eq!(engine.snapshot(false).display_offset, 0);
    }
}
