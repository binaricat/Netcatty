//! Plain web links in the logical line under the pointer. Explicit OSC 8
//! destinations take precedence and are confirmed separately by the view.
use super::{DetectedUrl, Point};
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use regex::Regex;
use std::sync::LazyLock;
use url::{Position, Url};

// Limit work during pointer motion even on very large unbroken log records.
// Do not open the prefix of a URL if its end lies outside the window.
const MAX_SIDE: usize = 2048;

fn valid_authority(uri: &str) -> bool {
    let Ok(parsed) = Url::parse(uri) else {
        return false;
    };
    // xterm reconstructs the authority with credentials only when a
    // username exists. Url's serialized prefix also includes a password
    // without a username, which would turn rejected text into a live link.
    if parsed.username().is_empty() && parsed.password().is_some() {
        return false;
    }
    // As in xterm, reject text that the URL parser turns into a different
    // origin (e.g. extra slashes, normalized numeric hosts or escaped hosts).
    let base = &parsed[..Position::BeforePath];
    uri.get(..base.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(base))
}

pub(super) fn detect(grid: &Grid<Cell>, line: i32, col: usize) -> Option<DetectedUrl> {
    hit(grid, line, col).map(|(link, _, _)| link)
}

pub(super) fn hit(grid: &Grid<Cell>, line: i32, col: usize) -> Option<(DetectedUrl, Point, Point)> {
    let width = grid.columns();
    let oldest = -(grid.history_size() as i32);
    let bottom = grid.screen_lines() as i32 - 1;
    let wrapped = |y| {
        grid[Line(y)][Column(width - 1)]
            .flags
            .contains(Flags::WRAPLINE)
    };
    let has_break = |y| {
        grid[Line(y)][..].iter().any(|c| {
            c.c.is_whitespace()
                && !c
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        })
    };
    let mut top = line;
    let mut last = line;
    while top > oldest && wrapped(top - 1) && ((line - top) as usize) * width < MAX_SIDE {
        top -= 1;
        if has_break(top) {
            break;
        }
    }
    while last < bottom && wrapped(last) && ((last - line) as usize) * width < MAX_SIDE {
        last += 1;
        if has_break(last) {
            break;
        }
    }

    // Map both endpoints across soft wraps. A wide glyph covers both
    // columns while a leading spacer at an early wrap has no link target.
    let mut text = String::with_capacity(width);
    let mut offsets = Vec::with_capacity(width);
    for y in top..=last {
        for (x, cell) in grid[Line(y)][..].iter().enumerate() {
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let len = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            offsets.push((text.len(), Point::new(Line(y), Column(x)), len));
            text.push(cell.c);
            if let Some(extra) = cell.zerowidth() {
                text.extend(extra);
            }
        }
    }
    // xterm WebLinksAddon allows internal IPv6 brackets, but not trailing
    // punctuation or quotation marks surrounding a printed URL.
    static WEB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:https?|HTTPS?)://[^\s"'!*(){}|\\^<>`]*[^\s"':,.!?{}|\\^~\[\]`()<>]"#)
            .unwrap()
    });
    for found in WEB.find_iter(&text) {
        if found.end() == text.len() && last < bottom && wrapped(last) {
            continue;
        }
        let start = offsets.partition_point(|&(byte, _, _)| byte < found.start());
        let end = offsets.partition_point(|&(byte, _, _)| byte < found.end());
        if start == end {
            continue;
        }
        let first = offsets[start].1;
        let (_, mut last_cell, len) = offsets[end - 1];
        last_cell.column.0 += len - 1;
        if first.line.0 > line || last_cell.line.0 < line {
            continue;
        }
        let start_col = if first.line.0 == line {
            first.column.0
        } else {
            0
        };
        let end_col = if last_cell.line.0 == line {
            last_cell.column.0 + 1
        } else {
            width
                - usize::from(
                    grid[Line(line)][Column(width - 1)]
                        .flags
                        .contains(Flags::LEADING_WIDE_CHAR_SPACER),
                )
        };
        let range = start_col..end_col;
        if range.contains(&col) && valid_authority(found.as_str()) {
            return Some((
                DetectedUrl {
                    uri: found.as_str().to_owned(),
                    is_osc8: false,
                    col_range: Some(range),
                },
                first,
                last_cell,
            ));
        }
    }
    None
}
