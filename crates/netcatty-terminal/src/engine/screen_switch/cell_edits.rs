//! Match xterm BufferLine.replaceCells/deleteCells/insertCells when a
//! single-cell edit crosses one half of a double-width character.
use super::{Flags, Handler};
use alacritty_terminal::{grid::Dimensions, index::Column};
use vte::ansi::Handler as _;

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Insert,
    Erase,
    Delete,
}

impl Handler<'_> {
    /// IRM shifts by swapping the discarded tail into the cursor cells.
    /// A displaced spacer there would make write_at_cursor erase the glyph
    /// to the left of the cursor. Clear the tail and both cut edges first.
    pub(super) fn prepare_insert_print(&mut self, width: usize) {
        let grid = self.term.grid_mut();
        let point = grid.cursor.point;
        let start = point.column.0;
        let columns = grid.columns();
        if width == 0 || start + width >= columns {
            return;
        }
        let bg = grid.cursor.template.bg;
        let row = &mut grid[point.line];
        if start > 0 && row[Column(start)].flags.contains(Flags::WIDE_CHAR_SPACER) {
            row[Column(start - 1)] = bg.into();
            row[Column(start)] = bg.into();
        }
        let cut = columns - width;
        if row[Column(cut - 1)].flags.contains(Flags::WIDE_CHAR) {
            row[Column(cut - 1)] = bg.into();
        }
        for col in cut..columns {
            row[Column(col)] = bg.into();
        }
    }

    /// The emulator clears [start,end). Clear just the outside halves
    /// with the same erase attribute, without changing the cursor.
    pub(super) fn clear_wide_edges(&mut self, start: usize, end: usize) {
        let grid = self.term.grid_mut();
        let columns = grid.columns();
        let bg = grid.cursor.template.bg;
        let line = grid.cursor.point.line;
        let row = &mut grid[line];
        if start > 0 && row[Column(start - 1)].flags.contains(Flags::WIDE_CHAR) {
            row[Column(start - 1)] = bg.into();
        }
        if end > 0 && end < columns && row[Column(end - 1)].flags.contains(Flags::WIDE_CHAR) {
            // ED 1 up to the penultimate column leaves the following row
            // wrapped, even if the cleared glyph occupies the final cell.
            let right = &mut row[Column(end)];
            let outgoing = right.flags & Flags::WRAPLINE;
            *right = bg.into();
            right.flags.insert(outgoing);
        }
    }

    pub(super) fn edit_cells(&mut self, op: Edit, count: usize) {
        self.state.interrupt_print();
        self.state.completion_space(false);
        let grid = self.term.grid_mut();
        // xterm clamps ICH, DCH and ECH to the last physical column.
        // The next glyph replaces that cell before wrapping can resume.
        grid.cursor.input_needs_wrap = false;
        let point = grid.cursor.point;
        let columns = grid.columns();
        let start = point.column.0;
        // DCH must not clear cells to the left when the count exceeds
        // the remaining width. Only pass the available suffix to the VT.
        let count = count.min(columns - start);
        if count == 0 {
            return;
        }
        let last = grid.last_column();
        // xterm keeps isWrapped on the following row, so a shift must
        // neither delete it nor move it into the middle of this row.
        let wrap = Flags::WRAPLINE | Flags::LEADING_WIDE_CHAR_SPACER;
        let outgoing = grid[point.line][last].flags & wrap;
        grid[point.line][last].flags.remove(wrap);
        match op {
            Edit::Insert => {
                let bg = grid.cursor.template.bg;
                if start > 0
                    && grid[point.line][Column(start - 1)]
                        .flags
                        .contains(Flags::WIDE_CHAR)
                {
                    grid[point.line][Column(start - 1)] = bg.into();
                    // The displaced empty half remains a column of padding.
                    grid[point].flags.remove(Flags::WIDE_CHAR_SPACER);
                }
                self.term.insert_blank(count);
                let tail = &mut self.term.grid_mut()[point.line][last];
                if tail.flags.contains(Flags::WIDE_CHAR) {
                    *tail = bg.into();
                }
            }
            Edit::Erase | Edit::Delete => {
                self.clear_wide_edges(start, start + count);
                if matches!(op, Edit::Delete) {
                    self.term.delete_chars(count);
                } else {
                    self.term.erase_chars(count);
                }
            }
        }
        let tail = &mut self.term.grid_mut()[point.line][last];
        tail.flags.insert(outgoing & Flags::WRAPLINE);
        if outgoing.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            && tail.c == ' '
            && !tail
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | super::PRINTED_SPACE)
        {
            tail.flags.insert(Flags::LEADING_WIDE_CHAR_SPACER);
        }
    }
}

#[cfg(test)]
#[path = "cell_edit_tests.rs"]
mod tests;
