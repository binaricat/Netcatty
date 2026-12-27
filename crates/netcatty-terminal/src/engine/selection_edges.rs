//! xterm keeps the original pointer boundaries when the viewport clips them.
//! Alacritty keeps only grid cells, so project these edges at the current width.
use super::*;

// xterm's isSelectAllActive is relative to both ends of the live buffer.
// Only explicit Select All uses SelectionType::Lines. Triple-click creates
// a simple range tied to the clicked line (see word_selection::begin).
pub(super) fn select_all(term: &mut Term<TermEventProxy>) {
    let mut selection = Selection::new(
        SelectionType::Lines,
        Point::new(term.topmost_line(), Column(0)),
        Side::Left,
    );
    selection.update(
        Point::new(term.bottommost_line(), term.last_column()),
        Side::Right,
    );
    term.selection = Some(selection);
}

pub(super) fn follow_output(term: &mut Term<TermEventProxy>) {
    // Alacritty rotates a range with its original rows. Reproject only if
    // it survived the write, never after a screen switch or reset.
    if term.selection.as_ref().is_some_and(|s| s.ty == SelectionType::Lines) {
        select_all(term);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Edges {
    down: Point,
    moving: Point,
    scroll: i64,
    length_based: bool,
    retained_row: bool,
    projected: bool,
}

fn edge(mut point: Point, side: Side) -> Point {
    point.column += usize::from(side == Side::Right);
    point
}
impl Edges {
    // A drag can be entirely outside the current width. It still counts
    // as a selection for the Ctrl+C copy-vs-interrupt decision.
    pub fn has_clipped_span(self) -> bool {
        self.projected && self.down != self.moving
    }

    /// Alacritty reduces a selection to inclusive cells. Preserve which
    /// side of each line break the pointer actually selected for copying.
    pub(super) fn line_boundaries(self, columns: usize) -> (bool, bool) {
        if self.length_based || self.down.line == self.moving.line {
            return (false, false);
        }
        let start = self.down.min(self.moving);
        let end = self.down.max(self.moving);
        (start.column.0 == columns, end.column.0 == 0)
    }

    pub fn pressed(point: Point, side: Side, scroll: i64) -> Self {
        let down = edge(point, side);
        Self {
            down,
            moving: down,
            scroll,
            length_based: false,
            retained_row: false,
            projected: false,
        }
    }
    pub fn fixed(start: Point, span: usize, scroll: i64) -> Self {
        let moving = Point::new(start.line, Column(start.column.0 + span + 1));
        Self {
            down: start,
            moving,
            scroll,
            length_based: true,
            retained_row: false,
            projected: true,
        }
    }
    pub fn retained(mut self) -> Self {
        self.retained_row = true;
        self
    }

    fn adjust(&mut self, scroll: i64, delta: i32) -> Option<()> {
        let shift = i32::try_from(scroll - self.scroll)
            .ok()?
            .checked_add(delta)?;
        self.down.line.0 = self.down.line.0.checked_sub(shift)?;
        self.moving.line.0 = self.moving.line.0.checked_sub(shift)?;
        self.scroll = scroll;
        Some(())
    }

    pub fn resize(
        &mut self,
        term: &Term<TermEventProxy>,
        scroll: i64,
        delta: i32,
    ) -> Option<Selection> {
        self.adjust(scroll, delta)?;
        self.projected = true;
        self.project(term)
    }

    pub fn moved(&mut self, point: Point, side: Side, scroll: i64) -> bool {
        if self.adjust(scroll, 0).is_none() {
            return false;
        }
        self.moving = edge(point, side);
        self.length_based = false;
        self.retained_row = false;
        self.projected
    }

    pub fn project(&self, term: &Term<TermEventProxy>) -> Option<Selection> {
        let cols = term.columns();
        let reversed = self.moving < self.down;
        let mut start = self.down.min(self.moving);
        let mut end = self.down.max(self.moving);
        if start.line < term.topmost_line() || start.line > term.bottommost_line() {
            return None;
        }
        // For a reversed drag the pointer-down edge, like a selected word's
        // start + length, carries into the following physical rows.
        if (!self.retained_row && self.length_based || reversed) && end.column.0 > cols {
            end.line.0 = end
                .line
                .0
                .checked_add(i32::try_from((end.column.0 - 1) / cols).ok()?)?;
            end.column = Column((end.column.0 - 1) % cols + 1);
        }
        if end.line > term.bottommost_line() {
            end = Point::new(term.bottommost_line(), Column(cols));
        }
        end.column.0 = end.column.0.min(cols);
        if start.column.0 >= cols {
            if start.line >= end.line {
                // Keep the Shift anchor but never copy the last visible cell
                // when both edges are beyond the right margin.
                return Some(Selection::new(
                    SelectionType::Simple,
                    Point::new(start.line, term.last_column()),
                    Side::Right,
                ));
            }
            start.line += 1;
            start.column = Column(0);
        }
        let (last, side) = if end.column.0 > 0 {
            (Point::new(end.line, Column(end.column.0 - 1)), Side::Right)
        } else {
            (end, Side::Left)
        };
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        if start < end {
            selection.update(last, side);
        }
        Some(selection)
    }
}

/// SelectionModel.handleTrim clears a drag when its moving endpoint falls
/// out of history, but clips an expired press to the first retained cell.
/// Rebase the press as well as the painted range for later Shift-clicks.
pub(super) fn after_history_trim(inner: &mut EngineInner) {
    let term = &mut inner.term;
    let Some(selection) = term.selection.as_ref() else {
        return;
    };
    if selection.ty == SelectionType::Lines {
        return;
    }
    let top = term.topmost_line();
    if let Some(edges) = &mut inner.selection_edges {
        if edges.adjust(inner.total_scrolled_lines, 0).is_none() || edges.moving.line < top {
            term.selection = None;
        } else if edges.down.line < top {
            edges.down = Point::new(top, Column(0));
            edges.projected = true;
            term.selection = edges.project(term);
        }
    } else if !selection.intersects_range(top..) {
        term.selection = None;
    }
    if term.selection.is_none() {
        inner.word_drag = None;
        inner.selection_edges = None;
        inner.search_selection = false;
    }
}

// An alternate-screen row can keep more cells than the viewport shows.
// Copy and navigate by the actual match, never by the clipped paint range
// or a synthetic wrap into unrelated rows.
pub(super) fn logical_range(
    inner: &EngineInner,
) -> Option<alacritty_terminal::selection::SelectionRange> {
    let term = &inner.term;
    let selection = term.selection.as_ref()?;
    if let Some(edges) = inner.selection_edges.filter(|e| {
        inner.search_selection && e.retained_row && term.mode().contains(TermMode::ALT_SCREEN)
    }) {
        let row = edges.down.line;
        if row >= term.topmost_line()
            && row <= term.bottommost_line()
            && selection.intersects_range(row..=row)
            && edges.moving.column.0 > term.columns()
            && edges.moving.column.0 <= term.grid()[row][..].len()
        {
            return Some(alacritty_terminal::selection::SelectionRange::new(
                edges.down,
                Point::new(row, edges.moving.column - 1),
                false,
            ));
        }
    }
    selection.to_range(term)
}
