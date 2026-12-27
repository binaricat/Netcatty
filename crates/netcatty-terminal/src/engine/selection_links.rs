//! A hovered web or OSC 8 link takes precedence over ordinary word boundaries.
//! Copy visible cells only. Never substitute the target URI for the label.
use super::*;
use alacritty_terminal::{grid::Grid, term::cell::Cell};

fn endpoints(grid: &Grid<Cell>, point: Point) -> Option<(Point, Point)> {
    bounded_endpoints(grid, point, grid.topmost_line(), grid.bottommost_line())
}

fn bounded_endpoints(
    grid: &Grid<Cell>,
    point: Point,
    top: Line,
    bottom: Line,
) -> Option<(Point, Point)> {
    let Some(link) = grid[point].hyperlink() else {
        return web_links::hit(grid, point.line.0, point.column.0)
            .map(|(_, start, end)| (start, end));
    };
    if !url::Url::parse(link.uri()).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
        return None;
    }
    let mut start = point;
    let mut end = point;
    let cols = grid.columns();
    let written = |line: Line| selection_text::written_columns(&grid[line][..]);
    let wrapped = |line: Line| {
        grid[line][Column(cols - 1)]
            .flags
            .contains(CellFlags::WRAPLINE)
    };
    loop {
        let previous = if start.column.0 > 0 {
            Point::new(start.line, Column(start.column.0 - 1))
        } else if start.line > top && wrapped(Line(start.line.0 - 1)) {
            let line = Line(start.line.0 - 1);
            let Some(last) = written(line).checked_sub(1) else {
                break;
            };
            Point::new(line, Column(last))
        } else {
            break;
        };
        if grid[previous].hyperlink().as_ref() != Some(&link) {
            break;
        }
        start = previous;
    }
    loop {
        let width = written(end.line);
        while end.column.0 + 1 < width
            && grid[end.line][Column(end.column.0 + 1)]
                .hyperlink()
                .as_ref()
                == Some(&link)
        {
            end.column.0 += 1;
        }
        if end.column.0 + 1 != width || end.line >= bottom || !wrapped(end.line) {
            break;
        }
        let next = Point::new(Line(end.line.0 + 1), Column(0));
        if grid[next].hyperlink().as_ref() != Some(&link) {
            break;
        }
        end = next;
    }
    Some((start, end))
}

impl TerminalEngine {
    /// Clip OSC 8 traversal to the viewport on pointer motion. Clicks and
    /// explicit link selections still need the full buffer endpoints.
    pub(crate) fn hover_link_span(&self, col: usize, row: usize) -> Option<HoverSpan> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        if col >= grid.columns() || row >= grid.screen_lines() {
            return None;
        }
        let top = Line(-(grid.display_offset() as i32));
        let bottom = Line(top.0 + grid.screen_lines() as i32 - 1);
        let point = Point::new(Line(top.0 + row as i32), Column(col));
        if let Some(link) = grid[point].hyperlink() {
            let lower = link.uri().to_ascii_lowercase();
            if !lower.starts_with("https://") && !lower.starts_with("http://") {
                return None;
            }
        }
        let (start, end) = bounded_endpoints(grid, point, top, bottom)?;
        Some(HoverSpan {
            first_row: (start.line.0 - top.0).max(0) as usize,
            last_row: (end.line.0.min(bottom.0) - top.0) as usize,
            first_col: if start.line < top { 0 } else { start.column.0 },
            end_col: if end.line > bottom {
                grid.columns()
            } else {
                end.column.0 + 1
            },
        })
    }

    pub(crate) fn activation_link(&self, col: usize, row: usize) -> Option<LinkActivation> {
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        if col >= grid.columns() || row >= grid.screen_lines() {
            return None;
        }
        let point = Point::new(Line(row as i32 - grid.display_offset() as i32), Column(col));
        let (uri, is_osc8, start, end) = if let Some(link) = grid[point].hyperlink() {
            let (start, end) = endpoints(grid, point)?;
            (link.uri().to_owned(), true, start, end)
        } else {
            let (link, start, end) = web_links::hit(grid, point.line.0, col)?;
            (link.uri, false, start, end)
        };
        // xterm Linkifier compares buffer-relative endpoints. Alacritty's
        // screen-relative lines shift on each new row of scrollback, even
        // when the user is reading history at a fixed viewport position.
        let top = grid.topmost_line().0;
        let buffer_point = |p: Point| Point::new(Line(p.line.0 - top), p.column);
        Some(LinkActivation {
            uri,
            is_osc8,
            start: buffer_point(start),
            end: buffer_point(end),
        })
    }

    pub(crate) fn select_hovered_link(
        &self,
        col: usize,
        row: usize,
        preserve_at: Option<usize>,
    ) -> bool {
        let mut inner = self.inner.lock();
        let term = &inner.term;
        let grid = term.grid();
        if col >= grid.columns() || row >= grid.screen_lines() {
            return false;
        }
        let point = Point::new(Line(row as i32 - grid.display_offset() as i32), Column(col));
        // xterm tests selection membership at the nearest character edge,
        // but resolves the link from the actual hovered cell. The two differ
        // when the click falls on the right half of a character.
        if let Some(edge) = preserve_at {
            let boundary = Point::new(point.line, Column(edge));
            if term
                .selection
                .as_ref()
                .and_then(|s| s.to_range(term))
                .is_some_and(|r| r.contains(boundary))
            {
                return false;
            }
        }
        let Some((start, end)) = endpoints(grid, point) else {
            return false;
        };
        inner.search_selection = false;
        word_selection::anchor(&mut inner, start, end, false);
        self.dirty.store(true, Ordering::Release);
        true
    }
}
