//! xterm double-click selection, including written spaces and soft-wrapped words.
use super::*;
use alacritty_terminal::{grid::Grid, term::cell::Cell};

// xterm translates HT advances and untouched grid positions to spaces when
// expanding a whitespace selection. Their cell text is empty during word
// scans, which always separates words, even for a custom separator set.
fn display_space(cell: &Cell) -> bool {
    selection_text::display_char(cell.c) == ' ' && !cell.flags.contains(CellFlags::WIDE_CHAR_SPACER)
}

fn is_separator(cell: &Cell, separators: &str) -> bool {
    if cell
        .flags
        .intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER)
    {
        return false;
    }
    let c = selection_text::display_char(cell.c);
    if let Some(marks) = cell.zerowidth() {
        let mut text = c.to_string();
        text.extend(marks);
        separators.contains(&text)
    } else {
        c == ' ' && !cell.flags.contains(screen_switch::PRINTED_SPACE) || separators.contains(c)
    }
}

fn within_line(grid: &Grid<Cell>, point: Point, separators: &str) -> (usize, usize) {
    let row = &grid[point.line];
    let cols = grid.columns();
    let mut left = point.column.0;
    if left > 0
        && row[Column(left)]
            .flags
            .contains(CellFlags::WIDE_CHAR_SPACER)
    {
        left -= 1;
    }
    let mut right = left;
    let spaces = display_space(&row[Column(left)]);
    let include = |cell: &Cell| {
        if spaces {
            display_space(cell)
        } else {
            !is_separator(cell, separators)
        }
    };
    while left > 0 && include(&row[Column(left - 1)]) {
        left -= 1;
    }
    while right + 1 < cols && include(&row[Column(right + 1)]) {
        right += 1;
    }
    (left, right)
}

pub(super) fn bounds(grid: &Grid<Cell>, point: Point, separators: &str) -> (Point, Point) {
    let cols = grid.columns();
    // OptionsService uses xterm's built-in separators when explicitly
    // cleared. Netcatty's nonempty default deliberately permits commas.
    let separators = if separators.is_empty() {
        r#" ()[]{}',"`"#
    } else {
        separators
    };
    let last = Column(cols - 1);
    let (left, right) = within_line(grid, point, separators);
    let mut start = Point::new(point.line, Column(left));
    let mut end = Point::new(point.line, Column(right));
    while start.column.0 == 0
        && start.line.0 > -(grid.history_size() as i32)
        && !display_space(&grid[start])
    {
        let prev = Point::new(Line(start.line.0 - 1), last);
        if !grid[prev].flags.contains(CellFlags::WRAPLINE) || display_space(&grid[prev]) {
            break;
        }
        start = Point::new(prev.line, Column(within_line(grid, prev, separators).0));
    }
    while end.column == last
        && end.line.0 + 1 < grid.screen_lines() as i32
        && grid[end].flags.contains(CellFlags::WRAPLINE)
    {
        let next = Point::new(Line(end.line.0 + 1), Column(0));
        if display_space(&grid[next]) || display_space(&grid[end]) {
            break;
        }
        end = Point::new(next.line, Column(within_line(grid, next, separators).1));
    }
    (start, end)
}

fn set(term: &mut Term<TermEventProxy>, start: Point, end: Point) {
    let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
    selection.update(end, Side::Right);
    term.selection = Some(selection);
}

// xterm preserves the initial selectionStartLength on repeated Shift-clicks.
// Recover its position from the live selection edge so new output that scrolls
// the grid also moves the anchor.
#[derive(Clone, Copy)]
pub(super) struct Anchor {
    span: usize,
    reversed: bool,
    kind: AnchorKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorKind {
    Word,
    Line,
    Search,
}

pub(super) fn begin(inner: &mut EngineInner, point: Point, kind: SelectionType) {
    let term = &mut inner.term;
    let lines = kind == SelectionType::Lines;
    let (start, end) = if lines {
        (term.line_search_left(point), term.line_search_right(point))
    } else {
        bounds(
            term.grid(),
            point,
            &inner.emulation_options.semantic_escape_chars,
        )
    };
    anchor(inner, start, end, lines);
}

pub(super) fn anchor(inner: &mut EngineInner, start: Point, end: Point, lines: bool) {
    let kind = if lines {
        AnchorKind::Line
    } else {
        AnchorKind::Word
    };
    anchor_with_kind(inner, start, end, kind);
}

pub(super) fn search_anchor(inner: &mut EngineInner, start: Point, end: Point) {
    anchor_with_kind(inner, start, end, AnchorKind::Search);
}

fn anchor_with_kind(inner: &mut EngineInner, start: Point, end: Point, kind: AnchorKind) {
    let term = &mut inner.term;
    let span =
        (end.line.0 - start.line.0) as usize * term.columns() + end.column.0 - start.column.0;
    inner.selection_edges = None;
    inner.word_drag = Some(Anchor {
        span,
        reversed: false,
        kind,
    });
    set(term, start, end);
}

#[cfg(target_os = "macos")]
impl TerminalEngine {
    /// Right-clicking whitespace or within an existing range leaves the
    /// current selection unchanged, including manually selected fragments.
    pub(crate) fn select_context_word(&self, col: usize, row: usize) -> bool {
        let mut inner = self.inner.lock();
        let term = &inner.term;
        let grid = term.grid();
        if col >= grid.columns() || row >= grid.screen_lines() {
            return false;
        }
        let point = Point::new(Line(row as i32 - grid.display_offset() as i32), Column(col));
        if term
            .selection
            .as_ref()
            .and_then(|s| s.to_range(term))
            .is_some_and(|r| r.contains(point))
        {
            return false;
        }
        let cell = &grid[point];
        if display_space(cell)
            || (cell.c.is_whitespace() && !cell.flags.contains(CellFlags::WIDE_CHAR_SPACER))
        {
            return false;
        }
        inner.search_selection = false;
        begin(&mut inner, point, SelectionType::Semantic);
        self.dirty.store(true, Ordering::Release);
        true
    }
}

impl Anchor {
    pub(super) fn initial_span(&self, span: usize) -> bool {
        !self.reversed && self.span == span
    }

    pub(super) fn extend(
        mut self,
        inner: &mut EngineInner,
        point: Point,
        side: Side,
        incremental: bool,
    ) {
        use alacritty_terminal::index::Boundary::Grid;
        let term = &mut inner.term;
        let Some(range) = term.selection.as_ref().and_then(|s| s.to_range(term)) else {
            inner.word_drag = None;
            return;
        };
        let search = self.kind == AnchorKind::Search;
        let (start, end) = if self.reversed {
            (
                range.end.sub(term, Grid, self.span).max(range.start),
                range.end,
            )
        } else {
            let original_end = range.start.add(term, Grid, self.span);
            (
                range.start,
                if search {
                    original_end
                } else {
                    original_end.min(range.end)
                },
            )
        };
        // SearchAddon uses Terminal.select: a minimum length but no word
        // snapping. Shift-drag through a following word can stop mid-word.
        let (left, right) = if incremental || search {
            // Shift-click uses the exact cell edge, without the snapping of
            // a mouse drag. The selection range here is inclusive.
            if side == Side::Left {
                (point, point.sub(term, Grid, 1))
            } else {
                (point.add(term, Grid, 1), point)
            }
        } else if self.kind == AnchorKind::Line {
            // The initial triple-click takes a whole logical line. Dragging
            // across a different wrapped line takes only the reached rows.
            (
                Point::new(point.line, Column(0)),
                Point::new(point.line, term.last_column()),
            )
        } else {
            bounds(
                term.grid(),
                point,
                &inner.emulation_options.semantic_escape_chars,
            )
        };
        self.reversed = left < start;
        inner.word_drag = Some(self);
        // xterm SelectionModel.finalSelectionEnd honours selectionStartLength
        // on the start row and when reversed, but uses the actual pointer on
        // a later row. Returning to the start row restores the full result.
        let end = if search && point.line > start.line {
            right
        } else {
            end.max(right)
        };
        let start = start.min(left);
        // SelectionService fires no selection-change event for a Shift-click
        // inside the unchanged match. Keep it out of copy-on-select.
        if start != range.start || end != range.end {
            inner.search_selection = false;
        }
        set(term, start, end);
    }
}

#[cfg(test)]
mod tests;

/// A selection can move up the screen during the copy-on-select delay.
/// Use the same absolute coordinates as selection_edges, even when a full
/// scrollback buffer evicts one old row for every new one.
#[derive(PartialEq, Eq)]
pub(crate) struct ManualSelectionRange {
    generation: u64,
    start: (i64, Column),
    end: (i64, Column),
    is_block: bool,
}

impl TerminalEngine {
    /// xterm emits selection changes relative to the start of the retained
    /// buffer. Only history eviction moves those coordinates on a scroll.
    pub(crate) fn selection_buffer_bounds(&self) -> Option<[(i32, usize); 2]> {
        let inner = self.inner.lock();
        let range = inner.term.selection.as_ref()?.to_range(&inner.term)?;
        let history = inner.term.grid().history_size() as i32;
        Some([range.start, range.end].map(|p| (history + p.line.0, p.column.0)))
    }

    pub(crate) fn manual_selection_range(&self) -> Option<ManualSelectionRange> {
        let inner = self.inner.lock();
        if inner.search_selection {
            return None;
        }
        let range = inner.term.selection.as_ref()?.to_range(&inner.term)?;
        let absolute = |p: Point| (inner.total_scrolled_lines + i64::from(p.line.0), p.column);
        Some(ManualSelectionRange {
            generation: inner.screen_switch.generation,
            start: absolute(range.start),
            end: absolute(range.end),
            is_block: range.is_block,
        })
    }
}
