use super::{SearchMatch, TerminalRenderSnapshot};
use std::ops::Range;

/// xterm markers move with their rows immediately, even during the 200ms
/// search debounce. Translate viewport rows back to the scan coordinates
/// without cloning the matches or adding manual scroll offsets twice.
pub(super) fn rows(
    snapshot: &TerminalRenderSnapshot,
    (generation, top): (u64, i64),
) -> impl Iterator<Item = i32> + Clone + '_ {
    let visible = if snapshot.history_generation == generation {
        snapshot.visible_rows.as_slice()
    } else {
        &[]
    };
    visible.iter().enumerate().map(move |(index, row)| {
        let original = snapshot.search_rows.get(index).copied().unwrap_or_else(|| {
            snapshot
                .search_top
                .saturating_add(i64::from(row.line_index))
        });
        i32::try_from(original.saturating_sub(top)).unwrap_or(i32::MAX)
    })
}

/// xterm registers a bottom decoration for every highlighted hit and a separate
/// top decoration for the active one. Both translucent layers remain visible.
pub(super) fn layers<'a>(
    matches: &'a [SearchMatch],
    active: Option<&'a SearchMatch>,
    rows: impl Iterator<Item = i32> + Clone + 'a,
    cols: usize,
) -> impl Iterator<Item = (usize, Range<usize>, bool)> + 'a {
    let span = move |row, m: &SearchMatch| {
        let start = if m.line == row { m.col_start } else { 0 };
        let end = if m.end_line == row { m.col_end } else { cols };
        start..end
    };
    let background = rows.clone().enumerate().flat_map(move |(index, row)| {
        let first = matches.partition_point(|m| m.end_line < row);
        matches[first..]
            .iter()
            .take_while(move |m| m.line <= row)
            .map(move |m| (index, span(row, m), false))
    });
    // Draw all active outlines last, even across neighboring rows or if the
    // active hit is beyond the decoration limit.
    let foreground = rows.enumerate().filter_map(move |(index, row)| {
        active
            .filter(|m| m.line <= row && row <= m.end_line)
            .map(|m| (index, span(row, m), true))
    });
    background.chain(foreground)
}

#[cfg(test)]
#[path = "search_paint_tests.rs"]
mod tests;
