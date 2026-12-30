//! The arrow-key input produced by xterm's Alt-click caret positioning.
use super::*;

impl TerminalEngine {
    pub(crate) fn pointer_cursor_motion(&self, col: usize, row: usize) -> Bytes {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let cols = grid.columns();
        let rows = grid.screen_lines();
        if grid.display_offset() != 0 || col >= cols || row >= rows {
            return Bytes::new();
        }
        let cursor = grid.cursor.point;
        // While pending a wrap xterm stores x == cols. Alacritty keeps the
        // cursor on the last cell with a separate pending-wrap flag.
        let start_col = cursor.column.0 + usize::from(grid.cursor.input_needs_wrap);
        let start_row = cursor.line.0 as usize;
        let mut bytes = Vec::new();
        let prefix = if inner.term.mode().contains(TermMode::APP_CURSOR) {
            b'O'
        } else {
            b'['
        };
        let mut arrows = |dir: u8, n: usize| {
            for _ in 0..n {
                bytes.extend_from_slice(&[0x1b, prefix, dir]);
            }
        };
        if !inner.term.mode().contains(TermMode::ALT_SCREEN) {
            let start = start_row * cols + start_col;
            let end = row * cols + col;
            arrows(if end < start { b'D' } else { b'C' }, start.abs_diff(end));
            return bytes.into();
        }
        let wrapped = |line: usize| {
            line > 0
                && grid[Line(line as i32 - 1)][Column(cols - 1)]
                    .flags
                    .contains(CellFlags::WRAPLINE)
        };
        let beginning = |mut line: usize| {
            while wrapped(line) {
                line -= 1;
            }
            line
        };
        let start_block = beginning(start_row);
        let end_block = beginning(row);
        let down = start_row <= row;
        let distance = start_block.abs_diff(end_block);
        let wrapped_count = (0..distance)
            .filter(|&i| {
                wrapped(if down {
                    start_block + i
                } else {
                    start_block - i
                })
            })
            .count();
        let vertical = distance - wrapped_count;
        // xterm measures ECMAScript string length after expanding a buffer-row
        // slice. Wide cells advance by two columns; combining characters count
        // toward the resulting number of UTF-16 code units.
        let cells = |r: usize, mut x: usize, end: usize| {
            // A backwards slice includes its starting cell. xterm's
            // translateToString(false) emits a space at the virtual column.
            let mut length = end.saturating_sub(cols);
            while x < end.min(cols) {
                let cell = &grid[Line(r as i32)][Column(x)];
                length += cell.c.len_utf16()
                    + cell
                        .zerowidth()
                        .unwrap_or_default()
                        .iter()
                        .map(|c| c.len_utf16())
                        .sum::<usize>();
                x += if cell.flags.contains(CellFlags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
            }
            length
        };
        let span = |mut x: usize, mut r: usize, ex: usize, er: usize, forward: bool| {
            // During a wrapped-row reset xterm walks backwards to the
            // same column. If it was virtual, no preceding row can reach
            // column "cols" (each wraps to cols - 1), so it stops at row 0.
            if !forward && r > er && ex == cols {
                return cells(r, 0, x + 1) + (0..r).map(|line| cells(line, 0, cols)).sum::<usize>();
            }
            let mut len = 0;
            while r != er {
                if forward {
                    len += cells(r, x, cols);
                    r += 1;
                    x = 0;
                } else {
                    len += cells(r, 0, x + 1);
                    r -= 1;
                    x = cols - 1;
                }
            }
            len + cells(r, x, ex)
        };
        if vertical > 0 {
            arrows(
                b'D',
                span(start_col, start_row, start_col, start_block, false),
            );
            arrows(if down { b'B' } else { b'A' }, vertical);
        }
        let from = if vertical > 0 { end_block } else { start_row };
        let right = from < row || (from == row && start_col < col);
        arrows(
            if right { b'C' } else { b'D' },
            span(start_col, from, col, row, right),
        );
        bytes.into()
    }
}

#[cfg(test)]
mod tests;
