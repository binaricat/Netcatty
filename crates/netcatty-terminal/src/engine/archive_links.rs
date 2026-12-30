//! Clickable archive paths in Linux shell output.
use super::*;
use alacritty_terminal::{grid::Grid, term::cell::Cell};
use netcatty_domain::terminal_archives::find_archive_tokens;
mod markers;
pub(super) use markers::Markers;

const MAX_LOGICAL_ROWS: i32 = 64;
const MAX_LOGICAL_UTF16: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArchiveLink {
    line: String,
    pub span: HoverSpan,
    pub command: String,
}

fn wrapped(grid: &Grid<Cell>, row: i32) -> bool {
    grid[Line(row)][Column(grid.columns() - 1)]
        .flags
        .contains(CellFlags::WRAPLINE)
}

fn space_needed(grid: &Grid<Cell>, before: bool) -> bool {
    let cursor = &grid.cursor;
    let mut line = cursor.point.line.0;
    let mut x =
        cursor.point.column.0 as i32 + i32::from(cursor.input_needs_wrap) - i32::from(before);
    for _ in 0..=grid.columns() {
        if x < 0 {
            if line <= -(grid.history_size() as i32) || !wrapped(grid, line - 1) {
                return false;
            }
            line -= 1;
            x = grid.columns() as i32 - 1;
        } else if x >= grid.columns() as i32 {
            if line + 1 >= grid.screen_lines() as i32 || !wrapped(grid, line) {
                return false;
            }
            line += 1;
            x = 0;
        }
        let cell = &grid[Line(line)][Column(x as usize)];
        if !spacer(cell) {
            return cell.c != ' ';
        }
        x += if before { -1 } else { 1 };
    }
    false
}

fn spacer(c: &Cell) -> bool {
    c.flags
        .intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER)
}

impl TerminalEngine {
    pub(crate) fn archive_link_at(&self, col: usize, row: usize) -> Option<ArchiveLink> {
        let inner = self.inner.lock();
        if inner.term.mode().contains(TermMode::ALT_SCREEN) || inner.parser.sync_timeout().open() {
            return None;
        }
        let grid = inner.term.grid();
        let width = grid.columns();
        if row >= grid.screen_lines() || col >= width {
            return None;
        }
        let line = row as i32 - grid.display_offset() as i32;
        let mut top = line;
        // Bound the entire soft-wrapped record. Never interpret a fragment as an absolute path.
        while top > -(grid.history_size() as i32) && wrapped(grid, top - 1) {
            top -= 1;
            if line - top >= MAX_LOGICAL_ROWS {
                return None;
            }
        }
        let mut text = String::new();
        let mut positions = Vec::new();
        let mut units = 0;
        for y in top..grid.screen_lines() as i32 {
            if y - top >= MAX_LOGICAL_ROWS {
                return None;
            }
            let more = wrapped(grid, y);
            let cells = &grid[Line(y)];
            let len = if more { width } else { cells.line_length().0 };
            for x in 0..len {
                let cell = &cells[Column(x)];
                if spacer(cell) {
                    continue;
                }
                positions.push((text.len(), (y, x), cell.hyperlink().is_some()));
                text.push(cell.c);
                units += cell.c.len_utf16();
                if let Some(extra) = cell.zerowidth() {
                    for c in extra {
                        units += c.len_utf16();
                        if units > MAX_LOGICAL_UTF16 {
                            return None;
                        }
                        text.push(*c);
                    }
                }
                if units > MAX_LOGICAL_UTF16 {
                    return None;
                }
            }
            if !more {
                break;
            }
        }
        if !text.contains('.') {
            return None;
        }
        for token in find_archive_tokens(&text) {
            let start = positions.partition_point(|s| s.0 < token.span.start);
            let end = positions.partition_point(|s| s.0 < token.span.end);
            let span = &positions[start..end];
            let first = span.first()?.1;
            let last = span.last()?.1;
            if (line, col) < first || (line, col) > last || span.iter().any(|s| s.2) {
                continue;
            }
            let cwd = inner.screen_switch.archive_markers.directory(
                first,
                last,
                grid.history_size(),
                token.path.starts_with('/'),
            )?;
            let mut command = token.extract_command(cwd)?;
            if crate::input::strip_zero_width(&command) != command {
                return None;
            }
            if space_needed(grid, true) {
                command.insert(0, ' ');
            }
            if space_needed(grid, false) {
                command.push(' ');
            }
            // A wrapped token can start above or end below the viewport.
            // Clip its decoration without losing the full activation text.
            let offset = grid.display_offset() as i32;
            let start = first.0 + offset;
            let end = last.0 + offset;
            let bottom = grid.screen_lines() as i32 - 1;
            let span = HoverSpan {
                first_row: start.max(0) as usize,
                first_col: if start < 0 { 0 } else { first.1 },
                last_row: end.min(bottom) as usize,
                end_col: if end > bottom { width } else { last.1 + 1 },
            };
            return Some(ArchiveLink {
                line: text,
                span,
                command,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests;
