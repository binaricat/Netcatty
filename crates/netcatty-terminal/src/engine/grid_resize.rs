//! xterm leaves the cursor's wrapped logical line for its owner to redraw.
//! Its alternate screen keeps clipped cells attached to their physical row.
use super::*;
use alacritty_terminal::term::cell::Cell;

pub(super) fn resize(inner: &mut EngineInner, dims: TermDimensions) {
    let term = &mut inner.term;
    let old_history = term.grid().history_size() as i32;
    let old_cols = term.columns();
    // xterm clears the selection on row changes. On width changes its
    // selection model survives independently of the grid's reflow.
    let saved = term
        .selection
        .take()
        .filter(|_| term.screen_lines() == dims.rows);
    let range = saved.as_ref().and_then(|s| s.to_range(term));
    let anchor = inner.word_drag.take();
    let mut edges = inner.selection_edges.take();
    let search = std::mem::take(&mut inner.search_selection);
    let primary = !term.mode().contains(TermMode::ALT_SCREEN);
    inner.screen_switch.clamp_saved_columns(dims.cols);
    if term.screen_lines() != dims.rows {
        if primary {
            inner.screen_switch.begin_primary_reflow(term.grid());
        }
        term.resize(TermDimensions::new(old_cols, dims.rows));
        if primary {
            inner
                .screen_switch
                .finish_primary_reflow(term.grid_mut(), false);
        }
        // xterm clips the live X to the last physical cell on height changes too.
        if old_cols == dims.cols {
            term.grid_mut().cursor.input_needs_wrap = false;
        }
    }
    if old_cols != dims.cols {
        if primary {
            inner.screen_switch.begin_primary_reflow(term.grid());
        }
        resize_grid(term, dims);
        if primary {
            inner
                .screen_switch
                .finish_primary_reflow(term.grid_mut(), false);
        }
    }
    let Some(mut selection) = saved else { return };
    let history = term.grid().history_size() as i32;
    if selection.ty == SelectionType::Lines {
        // Explicit select-all follows the entire buffer, including new wraps.
        selection_edges::select_all(term);
        return;
    }
    let delta = history - old_history;
    if let Some(range) = range.filter(|_| edges.is_none()) {
        if range.end < range.start {
            return;
        }
        let span = (range.end.line.0 - range.start.line.0) as usize * old_cols + range.end.column.0
            - range.start.column.0;
        if search || anchor.is_some_and(|a| a.initial_span(span)) {
            let fixed = selection_edges::Edges::fixed(
                range.start,
                span,
                inner.total_scrolled_lines,
            );
            edges = Some(if search && !primary && range.start.line == range.end.line {
                fixed.retained()
            } else {
                fixed
            });
        } else if range.start.column.0 >= dims.cols {
            return;
        } else if range.end.column.0 >= dims.cols && range.end.column.0 + 1 != old_cols {
            selection = Selection::new(selection.ty, range.start, Side::Left);
            selection.update(range.end, Side::Right);
        }
    }
    if let Some(mut edges) = edges {
        term.selection = edges.resize(term, inner.total_scrolled_lines, delta);
        if term.selection.is_some() {
            inner.selection_edges = Some(edges);
            inner.word_drag = anchor;
            inner.search_selection = search;
        }
        return;
    }
    let rows = Line(0)..Line(dims.rows as i32);
    term.selection = selection.rotate(term, &rows, delta);
    if term.selection.is_some() {
        inner.word_drag = anchor;
    }
}

fn resize_grid(term: &mut Term<TermEventProxy>, dims: TermDimensions) {
    let old_cols = term.grid().columns();
    if term.mode().contains(TermMode::ALT_SCREEN) {
        // Keep suffixes with their rows even when the application scrolls or partially
        // erases them while narrow. The emulator's visible span still ends at grid.columns().
        let hidden = (dims.cols < old_cols).then(|| {
            (0..dims.rows)
                .map(|y| term.grid()[Line(y as i32)][Column(dims.cols)..].to_vec())
                .collect::<Vec<_>>()
        });
        term.resize(dims);
        if let Some(hidden) = hidden {
            for (y, cells) in hidden.into_iter().enumerate() {
                let row = &mut term.grid_mut()[Line(y as i32)];
                row.grow(dims.cols + cells.len());
                row[Column(dims.cols)..].clone_from_slice(&cells);
            }
        }
        return;
    }
    let grid = term.grid_mut();
    let cursor = grid.cursor.point.line.0;
    // xterm consumes unused viewport rows before pushing wrapped output into
    // scrollback on a screen whose buffer has never filled.
    let available_rows = if dims.cols < old_cols && grid.history_size() == 0 {
        (cursor + 1..dims.rows as i32)
            .rev()
            .take_while(|&line| grid[Line(line)].is_clear())
            .count()
    } else {
        0
    };
    let old_last = Column(old_cols - 1);
    let wrapped = |y| grid[Line(y)][old_last].flags.contains(CellFlags::WRAPLINE);
    let mut start = cursor;
    let mut end = cursor;
    while start > -(grid.history_size() as i32) && wrapped(start - 1) {
        start -= 1;
    }
    while end + 1 < dims.rows as i32 && wrapped(end) {
        end += 1;
    }
    for y in start..=end {
        let row = &mut grid[Line(y)];
        row[old_last].flags.remove(CellFlags::WRAPLINE);
        if dims.cols < old_cols {
            row[Column(dims.cols)..].fill(Cell::default());
        }
    }
    grid.cursor.point.column.0 = grid.cursor.point.column.0.min(dims.cols - 1);
    grid.cursor.input_needs_wrap = false;
    term.resize(dims);
    let grid = term.grid_mut();
    let pull = available_rows.min(grid.history_size());
    if pull != 0 {
        // Pull newly wrapped rows from history, then remove the bottom space
        // that xterm surrendered, leaving the terminal dimensions unchanged.
        grid.resize(false, dims.rows + pull, dims.cols);
        grid.resize(false, dims.rows, dims.cols);
    }
    let delta = grid.cursor.point.line.0 - cursor;
    for y in start..end {
        let line = y + delta;
        if line >= -(grid.history_size() as i32) && line < dims.rows as i32 {
            grid[Line(line)][Column(dims.cols - 1)]
                .flags
                .insert(CellFlags::WRAPLINE);
        }
    }
}

#[cfg(test)]
#[path = "resize_selection_tests.rs"]
mod resize_selection_tests;
