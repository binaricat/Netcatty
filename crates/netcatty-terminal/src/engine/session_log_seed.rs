//! Session-log initial line from the active terminal buffer.
use super::{TerminalEngine, selection_text};
use alacritty_terminal::{
    grid::{Dimensions, Grid},
    index::{Column, Line},
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
};
use regex::Regex;
use std::sync::LazyLock;

static UNIX_PROMPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^.*(?:[$#%]|[❯❮→➜➤⟩»›]|[\u{e000}-\u{f8ff}])\s").expect("static shell prompt regex")
});
static WINDOWS_PROMPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]:\\.*>").expect("static cmd prompt regex"));

fn is_shell_prompt(text: &str) -> bool {
    UNIX_PROMPT.is_match(text) || WINDOWS_PROMPT.is_match(text.trim_end())
}

fn wrapped_after(grid: &Grid<Cell>, row: i32) -> bool {
    grid[Line(row)][Column(grid.columns() - 1)]
        .flags
        .contains(Flags::WRAPLINE)
}

fn logical_start(grid: &Grid<Cell>, row: i32, earliest: i32) -> i32 {
    let mut start = row;
    while start > earliest && wrapped_after(grid, start - 1) {
        start -= 1;
    }
    start
}

fn logical_prefix(grid: &Grid<Cell>, first: i32, last: i32, column: usize) -> String {
    let mut text = String::new();
    for row in first..=last {
        let end = if row == last {
            column.min(grid.columns())
        } else {
            grid.columns()
        };
        let cells = &grid[Line(row)];
        for col in 0..end {
            let cell = &cells[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(selection_text::display_char(cell.c));
            if let Some(marks) = cell.zerowidth() {
                text.extend(marks);
            }
        }
    }
    text
}

impl TerminalEngine {
    /// Capture the prompt and screen mode after the file chooser returns.
    pub fn session_log_seed(&self) -> (String, bool) {
        let inner = self.inner.lock();
        if inner.term.mode().contains(TermMode::ALT_SCREEN) {
            return (String::new(), true);
        }

        let grid = inner.term.grid();
        let cursor = grid.cursor.point;
        let earliest = -(grid.history_size() as i32);
        let mut end = cursor.line.0;
        let mut start = logical_start(grid, end, earliest);
        // xterm reports cursorX == columns after printing the rightmost cell.
        // Alacritty leaves the cursor on that cell until the next write.
        let column = cursor.column.0 + usize::from(grid.cursor.input_needs_wrap);
        let current = logical_prefix(grid, start, end, column);
        if is_shell_prompt(&current) {
            return (current, false);
        }

        let bottom = grid.screen_lines().saturating_sub(1) as i32;
        while end < bottom && wrapped_after(grid, end) {
            end += 1;
        }
        loop {
            let candidate = logical_prefix(grid, start, end, grid.columns());
            if is_shell_prompt(&candidate) {
                return (candidate, false);
            }
            if start == earliest {
                break;
            }
            end = start - 1;
            start = logical_start(grid, end, earliest);
        }
        (current, false)
    }
}

#[cfg(test)]
mod tests;
