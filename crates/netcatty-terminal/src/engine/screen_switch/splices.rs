//! xterm InputHandler implements SU, SD, IL and DL as buffer splices.
//! Unlike a linefeed, even a splice starting at row zero does not push
//! anything into history. Selection coordinates stay fixed; search
//! decorations, which are backed by markers, move with the original lines.
use super::{Handler, TermMode};
use alacritty_terminal::{grid::Dimensions, index::Line};
use std::mem;
use vte::ansi::{Color, Handler as _, NamedColor};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Splice {
    Up,
    Down,
    Insert,
    Delete,
}

impl Handler<'_> {
    pub(super) fn splice(&mut self, op: Splice, lines: usize) {
        self.state.interrupt_print();
        let height = self.term.grid().screen_lines() as i32;
        let mut range = self.state.scroll_region.clone().unwrap_or(0..height);
        let from_cursor = matches!(op, Splice::Insert | Splice::Delete);
        if from_cursor {
            let row = self.term.grid().cursor.point.line.0;
            if !range.contains(&row) {
                return;
            }
            range.start = row;
        }
        let count = lines.min(range.len()) as i32;
        if count == 0 {
            return;
        }

        if !self.term.mode().contains(TermMode::ALT_SCREEN) {
            self.state.archive_markers = Default::default();
        }
        let down = matches!(op, Splice::Down | Splice::Insert);
        self.state.search_markers.shift(
            self.state.search_top,
            height,
            range.clone(),
            i64::from(if down { count } else { -count }),
        );
        let grid = self.term.grid_mut();
        if down {
            // SD uses the default erase attribute. IL uses the current one.
            let bg = grid.cursor.template.bg;
            if op == Splice::Down {
                grid.cursor.template.bg = Color::Named(NamedColor::Background);
            }
            grid.scroll_down(&(Line(range.start)..Line(range.end)), count as usize);
            grid.cursor.template.bg = bg;
        } else {
            // Grid::scroll_up would rotate the entire history at origin zero.
            // Exchange row buffers in place, retaining their allocations and
            // extra cell data without disturbing the reader's viewport.
            for row in range.start..range.end - count {
                let removed = mem::take(&mut grid[Line(row)]);
                grid[Line(row)] = mem::replace(&mut grid[Line(row + count)], removed);
            }
            grid.reset_region(Line(range.end - count)..Line(range.end));
        }
        if from_cursor {
            self.term.carriage_return();
        }
    }
}

#[cfg(test)]
#[path = "splice_tests.rs"]
mod tests;
