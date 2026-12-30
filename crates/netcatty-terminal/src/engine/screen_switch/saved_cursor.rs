//! Extra DECSC state that Alacritty's grid cursor does not retain.
use super::{Cell, Dimensions, Handler, NamedPrivateMode, PrivateMode, State, TermMode};
use alacritty_terminal::{grid::Grid, index::Line};
use vte::ansi::Handler as _;

#[derive(Clone, Copy)]
pub(super) struct Saved {
    row: usize,
    col: usize,
    origin: bool,
    wrap: bool,
}

impl Handler<'_> {
    pub(super) fn remember_cursor_modes(&mut self) {
        let mode = self.term.mode();
        let grid = self.term.grid();
        self.state.saved[usize::from(mode.contains(TermMode::ALT_SCREEN))] = Some(Saved {
            row: grid.history_size() + grid.cursor.point.line.0 as usize,
            col: grid.cursor.point.column.0 + usize::from(grid.cursor.input_needs_wrap),
            origin: mode.contains(TermMode::ORIGIN),
            wrap: mode.contains(TermMode::LINE_WRAP),
        });
    }

    pub(super) fn restore_saved_cursor(&mut self) {
        self.state.interrupt_print();
        self.state.completion_space(false);
        let alt = self.term.mode().contains(TermMode::ALT_SCREEN);
        let saved = self.state.saved[usize::from(alt)];
        // Setting DECOM can home the cursor, so restore the position last.
        if let Some(saved) = saved {
            for (mode, enabled) in [
                (NamedPrivateMode::Origin, saved.origin),
                (NamedPrivateMode::LineWrap, saved.wrap),
            ] {
                if enabled {
                    self.term.set_private_mode(PrivateMode::Named(mode));
                } else {
                    self.term.unset_private_mode(PrivateMode::Named(mode));
                }
            }
        }
        self.term.restore_cursor_position();
        let grid = self.term.grid_mut();
        // xterm restricts the restored x to cols - 1, even when the cursor
        // was saved immediately after filling the row.
        grid.cursor.input_needs_wrap = false;
        let Some(saved) = saved else { return };
        let rows = grid.screen_lines() as i32;
        grid.cursor.point.column.0 = saved.col.min(grid.columns() - 1);
        let mut row = saved
            .row
            .saturating_sub(grid.history_size())
            .min(rows as usize - 1) as i32;
        if saved.origin {
            if let Some(region) = &self.state.scroll_region {
                if region.start < region.end {
                    row = row.clamp(region.start, region.end - 1);
                }
            }
        }
        grid.cursor.point.line.0 = row.clamp(0, rows - 1);
    }
}

// xterm moves savedY by the same inserted/removed row count as the live
// buffer cursor. Capture only geometry and position, never the grid content.
#[derive(Clone, Copy)]
pub(super) struct Reflow {
    cursor: usize,
    cols: usize,
    history: usize,
    rows: usize,
}

impl State {
    pub(in crate::engine) fn begin_primary_reflow(&mut self, grid: &Grid<Cell>) {
        self.reflow = Some(Reflow {
            cursor: grid.history_size() + grid.cursor.point.line.0 as usize,
            cols: grid.columns(),
            history: grid.history_size(),
            rows: grid.screen_lines(),
        });
    }

    pub(in crate::engine) fn clamp_saved_columns(&mut self, cols: usize) {
        for saved in self.saved.iter_mut().flatten() {
            saved.col = saved.col.min(cols - 1);
        }
    }

    pub(in crate::engine) fn finish_primary_reflow(
        &mut self,
        grid: &mut Grid<Cell>,
        inactive: bool,
    ) {
        let Some(before) = self.reflow.take() else {
            return;
        };
        let rows = grid.screen_lines();
        if before.cols == grid.columns() {
            // xterm appends blanks when there are lines below the cursor.
            // Alacritty always pulls from history first. Return those rows,
            // keeping the visible cursor and the current rendition intact.
            if rows > before.rows && before.cursor + 1 < before.history + before.rows {
                let pulled = before
                    .history
                    .saturating_sub(grid.history_size())
                    .min(rows - before.rows)
                    .min(grid.cursor.point.line.0.max(0) as usize);
                if pulled > 0 {
                    let template = std::mem::take(&mut grid.cursor.template);
                    grid.scroll_up(&(Line(0)..Line(rows as i32)), pulled);
                    grid.cursor.template = template;
                    grid.cursor.point.line -= pulled;
                    grid.saved_cursor.point.line.0 =
                        (grid.saved_cursor.point.line.0 - pulled as i32).max(0);
                }
            } else if rows < before.rows {
                // Only rows evicted from the history cap change savedY.
                let cursor = grid.history_size() + grid.cursor.point.line.0 as usize;
                if let Some(saved) = self.saved[0].as_mut() {
                    saved.row = saved
                        .row
                        .saturating_sub(before.cursor.saturating_sub(cursor));
                }
            }
            return;
        }
        let Some(saved) = self.saved[0].as_mut() else {
            return;
        };
        if inactive
            && before.history == 0
            && before.cols > grid.columns()
            && grid.history_size() > 0
        {
            // While the alternate screen was active Alacritty reflowed the
            // hidden primary grid itself, without using blank rows below it.
            let available = (grid.cursor.point.line.0 + 1..rows as i32)
                .rev()
                .take_while(|&line| grid[Line(line)].is_clear())
                .count();
            let pull = available.min(grid.history_size());
            if pull > 0 {
                let cols = grid.columns();
                grid.resize(false, rows + pull, cols);
                grid.resize(false, rows, cols);
            }
        }
        let cursor = grid.history_size() + grid.cursor.point.line.0 as usize;
        saved.row = saved
            .row
            .saturating_add_signed(cursor as isize - before.cursor as isize)
            .min(grid.history_size() + rows - 1);
    }
}
