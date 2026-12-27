//! Search logical terminal lines. A soft wrap has no character in the source text.
use super::selection_text::{display_char, written_columns};
use super::{SearchMatch, SearchState, TerminalEngine};
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use regex::Regex;
use std::ops::Range;

/// Xterm uses lowercase literal comparisons. A prefix table lets us retain
/// overlapping starts in one pass even for long runs of identical bytes.
pub(super) enum Pattern {
    Literal {
        query: String,
        prefix: Vec<usize>,
        lower: bool,
    },
    Advanced(Regex),
}

impl Pattern {
    pub(super) fn new(state: &SearchState) -> Result<Self, regex::Error> {
        if state.regex || state.whole_word {
            let mut pattern = if state.regex {
                state.query.clone()
            } else {
                regex::escape(&state.query)
            };
            if state.whole_word {
                pattern = format!(r"\b(?:{pattern})\b");
            }
            if !state.case_sensitive {
                pattern.insert_str(0, "(?i)");
            }
            return Regex::new(&pattern).map(Self::Advanced);
        }
        let lower = !state.case_sensitive;
        let query = if lower {
            state.query.to_lowercase()
        } else {
            state.query.clone()
        };
        let bytes = query.as_bytes();
        let mut prefix = vec![0; bytes.len()];
        for i in 1..bytes.len() {
            let mut j = prefix[i - 1];
            while j > 0 && bytes[i] != bytes[j] {
                j = prefix[j - 1];
            }
            prefix[i] = j + usize::from(bytes[i] == bytes[j]);
        }
        Ok(Self::Literal {
            query,
            prefix,
            lower,
        })
    }

    fn visit(&self, line: &str, mut found: impl FnMut(Range<usize>)) {
        match self {
            Self::Advanced(re) => {
                for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                    found(m.range());
                }
            }
            Self::Literal { query, prefix, .. } => {
                let needle = query.as_bytes();
                let mut j = 0;
                for (i, b) in line.bytes().enumerate() {
                    while j > 0 && b != needle[j] {
                        j = prefix[j - 1];
                    }
                    j += usize::from(b == needle[j]);
                    if j == needle.len() {
                        found(i + 1 - j..i + 1);
                        j = prefix[j - 1];
                    }
                }
            }
        }
    }
}

impl SearchState {
    pub(super) fn install_matches(&mut self, matches: Vec<SearchMatch>) {
        const LIMIT: usize = 1000;
        let mut end = None;
        let mut count = 0;
        let mut painted = None;
        for (index, m) in matches.iter().enumerate() {
            let intersects = end.is_some_and(|p| (m.line, m.col_start) < p);
            if (intersects || count == LIMIT) && painted.is_none() {
                painted = Some(matches[..index].to_vec());
            }
            if !intersects {
                if count < LIMIT {
                    if let Some(visible) = painted.as_mut() {
                        visible.push(m.clone());
                    }
                }
                count += 1;
                end = Some((m.end_line, m.col_end));
            }
        }
        self.overlapping = matches.len() - count;
        self.decorations = painted.map(Into::into);
        self.matches = matches.into();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Query,
    Next,
    Previous,
    Refresh,
}

impl TerminalEngine {
    /// Incremental refresh first expands to the right on the same logical
    /// line, including wrapped rows. Output may have advanced since the scan.
    fn same_search_line(&self, start: i32, next: i32) -> bool {
        if start == next {
            return true;
        }
        let inner = self.inner.lock();
        let grid = inner.term.grid();
        let last = Column(grid.columns() - 1);
        start >= -(grid.history_size() as i32)
            && next < grid.screen_lines() as i32
            && (start..next).all(|row| grid[Line(row)][last].flags.contains(Flags::WRAPLINE))
    }

    /// xterm starts a changed query at the selection's start. Repeating a
    /// search starts beyond that selection, even if it was made manually.
    pub(super) fn find(&self, state: &mut SearchState, step: Step) {
        if state.query.is_empty() && step != Step::Query {
            return;
        }
        if step == Step::Query || state.last_search_revision != self.search_revision() {
            self.search(state);
        }
        let (selection, manual) = {
            let inner = self.inner.lock();
            let term = &inner.term;
            (
                super::selection_edges::logical_range(&inner),
                term.selection.is_some() && !inner.search_selection,
            )
        };
        // A redraw can overwrite a previous match in place (for example,
        // progress output using CR). Keep copy/paste tied to the live hit.
        let update_selection = step != Step::Refresh || !manual;
        let matches = &state.matches;
        if matches.is_empty() {
            if update_selection {
                self.clear_selection();
            }
            return;
        }
        let last = matches.len() - 1;
        state.active_index = match (step, selection) {
            (Step::Previous | Step::Refresh, None) => last,
            (_, None) => 0,
            (step, Some(range)) => {
                let start = (range.start.line.0, range.start.column.0);
                let end = (range.end.line.0, range.end.column.0 + 1);
                match step {
                    Step::Previous => matches
                        .partition_point(|m| (m.end_line, m.col_end) <= start)
                        .checked_sub(1)
                        .unwrap_or(last),
                    Step::Next => {
                        matches.partition_point(|m| (m.line, m.col_start) < end) % matches.len()
                    }
                    Step::Query => {
                        matches.partition_point(|m| (m.line, m.col_start) < start) % matches.len()
                    }
                    Step::Refresh => {
                        let next = matches.partition_point(|m| (m.line, m.col_start) < start);
                        if matches
                            .get(next)
                            .is_some_and(|m| self.same_search_line(start.0, m.line))
                        {
                            next
                        } else {
                            next.checked_sub(1).unwrap_or(last)
                        }
                    }
                }
            }
        };
        // Background output must not jump the viewport or steal a manual selection.
        if update_selection {
            self.select_match(&matches[state.active_index], step != Step::Refresh, true);
        }
    }
}

struct CellLocation {
    byte: usize,
    row: i32,
    col: usize,
    width: usize,
}

pub(super) fn scan(grid: &Grid<Cell>, pattern: &Pattern, matches: &mut Vec<SearchMatch>) {
    let columns = grid.columns();
    let mut text = String::new();
    let mut cells = Vec::new();
    for row in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        let line = &grid[Line(row)];
        let last = &line[Column(columns - 1)];
        let wrapped = last.flags.contains(Flags::WRAPLINE);
        let limit = if wrapped {
            // SearchLineCache infers wide-character padding from the live
            // pair of rows. An edit can replace or remove the next glyph
            // without updating Alacritty's original leading-spacer flag.
            let wide_padding = row + 1 < grid.screen_lines() as i32
                && display_char(last.c) == ' '
                && last.zerowidth().is_none()
                && !last
                    .flags
                    .intersects(super::screen_switch::PRINTED_SPACE | Flags::WIDE_CHAR_SPACER)
                && grid[Line(row + 1)][Column(0)]
                    .flags
                    .contains(Flags::WIDE_CHAR);
            columns - usize::from(wide_padding)
        } else {
            written_columns(&line[..])
        };
        for col in 0..limit {
            let cell = &line[Column(col)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            cells.push(CellLocation {
                byte: text.len(),
                row,
                col,
                width: if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                },
            });
            text.push(display_char(cell.c));
            if let Some(combining) = cell.zerowidth() {
                text.extend(combining);
            }
        }
        if wrapped && row + 1 < grid.screen_lines() as i32 {
            continue;
        }
        if matches!(pattern, Pattern::Literal { lower: true, .. }) {
            if text.is_ascii() {
                text.make_ascii_lowercase();
            } else {
                // Lowercase the logical line as a unit (e.g. final Greek sigma).
                // A mapped scalar can use a different number of UTF-8 bytes.
                let (mut source, mut folded) = (0, 0);
                for cell in &mut cells {
                    folded += text[source..cell.byte]
                        .chars()
                        .flat_map(char::to_lowercase)
                        .map(char::len_utf8)
                        .sum::<usize>();
                    source = cell.byte;
                    cell.byte = folded;
                }
                text = text.to_lowercase();
            }
        }
        pattern.visit(&text, |matched| {
            let first = &cells[cells.partition_point(|cell| cell.byte <= matched.start) - 1];
            let last = &cells[cells.partition_point(|cell| cell.byte < matched.end) - 1];
            matches.push(SearchMatch {
                line: first.row,
                end_line: last.row,
                col_start: first.col,
                col_end: last.col + last.width,
            });
        });
        text.clear();
        cells.clear();
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "redrawn_wrap_tests.rs"]
mod redrawn_wrap_tests;
