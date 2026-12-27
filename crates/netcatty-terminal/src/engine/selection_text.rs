//! Clipboard text from the selected screen cells, following domain/terminalSelection.ts.
use super::*;
use crate::input::clipboard_whitespace;
use alacritty_terminal::{grid::Grid, selection::SelectionRange, term::cell::Cell};

fn horizontal(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{b}' | '\u{c}')
}

fn cjk(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11ff | 0x3000..=0x303f | 0x3040..=0x30ff | 0x3130..=0x318f |
        0x3400..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff01..=0xff60 |
        0xff66..=0xff9d | 0x20000..=0x2ceaf)
}

fn strong_continuation(previous: &str, end: char, start: char) -> bool {
    if cjk(end) {
        return cjk(start);
    }
    // Electron also joins adjacent path separators without an ASCII
    // token, e.g. "目录/   " followed by ".git" or a split UNC prefix.
    if matches!(end, '/' | '\\') && "/\\-_.".contains(start) {
        return true;
    }
    let word = previous
        .rsplit(clipboard_whitespace)
        .next()
        .filter(|token| !token.is_empty())
        .unwrap_or(previous);
    let path = word.contains("www.")
        || word.starts_with('/')
        || word.starts_with("./")
        || word.starts_with("../")
        || word.starts_with("\\\\")
        || (word.contains(['/', '\\']) && word.chars().any(|c| c.is_ascii_alphanumeric()));
    (path
        && ("/\\@#&=+%".contains(end)
            || "?#&".contains(start)
            || ("?#&".contains(end) && (start.is_ascii_alphanumeric() || "=-_".contains(start)))
            || ("/\\-_.".contains(start)
                && (end.is_ascii_alphanumeric() || "/\\-_:.".contains(end)))
            || ("_:".contains(end) && start.is_ascii_alphanumeric())))
        || (end == '-' && (start.is_ascii_alphanumeric() || start == '-'))
}

fn join_wrap(line: &mut String, next: &str) {
    let trimmed = line.trim_end_matches(horizontal).len();
    let padding = trimmed != line.len();
    line.truncate(trimmed);
    if let (Some(a), Some(b)) = (line.chars().next_back(), next.chars().next()) {
        if padding && !clipboard_whitespace(b) && !strong_continuation(line, a, b) {
            line.push(' ');
        }
    }
    line.push_str(next);
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CopyMode {
    /// xterm joins explicit wraps but preserves all printed spaces.
    Raw,
    /// domain/terminalSelection.ts infers additional wraps at full-width rows.
    Logical,
    /// The HTML history overlay joins known wraps and keeps hard row endings.
    History,
}
/// Xterm distinguishes printed spaces from unoccupied cells past the last glyph.
pub(super) fn written_columns(cells: &[Cell]) -> usize {
    cells
        .iter()
        .rposition(|c| {
            !matches!(c.c, ' ' | '\t')
                || c.zerowidth().is_some()
                || c.flags
                    .intersects(CellFlags::WIDE_CHAR_SPACER | screen_switch::PRINTED_SPACE)
        })
        .map_or(0, |i| i + 1)
}

/// A tab advance already spans separate cells on the grid.
pub(super) fn display_char(c: char) -> char {
    if c == '\t' { ' ' } else { c }
}

pub(super) fn clipboard_text(
    grid: &Grid<Cell>,
    selection: SelectionRange,
    mode: CopyMode,
    edges: Option<selection_edges::Edges>,
) -> Option<String> {
    let normalize = mode == CopyMode::Logical;
    let mut result = Vec::new();
    let mut current = String::new();
    let mut previous_wrap = false;
    let columns = grid.columns();
    // xterm's exclusive coordinates can describe an empty first/last
    // physical row. Feed it through the same wrap and padding rules as an
    // ordinary row, including a history drag that selects just one break.
    let (leading, trailing) = edges
        .filter(|_| !selection.is_block)
        .map(|e| e.line_boundaries(columns))
        .unwrap_or_default();
    let mut first_row = selection.start.line;
    let mut last_row = selection.end.line;
    let mut first_col = selection.start.column.0;
    let mut end_col = selection.end.column.0.saturating_add(1).min(grid[last_row][..].len());
    // For a break alone, collapsing the final edge first leaves both
    // inclusive points on the last cell, even though no glyph was selected.
    if leading && trailing && first_row == last_row && first_col + 1 == columns {
        first_col = columns;
    } else if leading && first_col == 0 && first_row > grid.topmost_line() {
        first_row -= 1;
        first_col = columns;
    }
    // A preview range ending at a soft break excludes the next row.
    // Joining an empty continuation would trim explicitly selected spaces.
    if trailing
        && end_col == columns
        && last_row < grid.bottommost_line()
        && !(mode == CopyMode::History
            && grid[last_row][Column(columns - 1)]
                .flags
                .contains(CellFlags::WRAPLINE))
    {
        last_row += 1;
        end_col = 0;
    }
    for index in first_row.0..=last_row.0 {
        let line = &grid[Line(index)];
        let first = index == first_row.0;
        let last = index == last_row.0;
        let start = if first || selection.is_block {
            first_col
        } else {
            0
        };
        let end = if last || selection.is_block {
            end_col
        } else {
            columns
        };
        let written = written_columns(&line[..]);
        let wrapped = line[Column(columns - 1)]
            .flags
            .contains(CellFlags::WRAPLINE);
        let include_through = end.min(written);
        let mut raw = String::new();
        for x in start..include_through {
            let c = &line[Column(x)];
            // xterm translateToString starts on an empty cell if the left
            // edge slices off a wide glyph. Its second column still takes space.
            if x == start
                && mode != CopyMode::History
                && c.flags.contains(CellFlags::WIDE_CHAR_SPACER)
            {
                raw.push(' ');
            }
            if c.flags
                .intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            raw.push(display_char(c.c));
            if let Some(marks) = c.zerowidth() {
                raw.extend(marks);
            }
        }
        if selection.is_block {
            result.push(raw);
        } else {
            if first {
                current = raw;
            } else if previous_wrap {
                if mode != CopyMode::Raw {
                    join_wrap(&mut current, &raw);
                } else {
                    current.push_str(&raw);
                }
            } else {
                if normalize {
                    current.truncate(current.trim_end_matches(horizontal).len());
                }
                result.push(current);
                current = raw;
            }
            if last {
                if normalize && end >= written {
                    current.truncate(current.trim_end_matches(horizontal).len());
                }
                result.push(std::mem::take(&mut current));
            }
        }
        let last_visible = line[..].iter().rev().find(|c| {
            !c.flags
                .intersects(CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER)
        });
        previous_wrap = wrapped
            || normalize
                && written == columns
                && last_visible.is_some_and(|cell| {
                    // xterm tests the last translated character, including
                    // a combining glyph drawn over a printed space.
                    let tail = cell
                        .zerowidth()
                        .and_then(|marks| marks.last())
                        .copied()
                        .unwrap_or(cell.c);
                    !clipboard_whitespace(tail)
                });
    }
    if mode == CopyMode::History {
        let text = result.join("\n");
        return (!text.is_empty()).then_some(text);
    }
    let out = result
        .join(if cfg!(target_os = "windows") {
            "\r\n"
        } else {
            "\n"
        })
        .replace('\u{a0}', " ");
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{index::Side, selection::SelectionType};

    fn select(text: &str, end_col: usize, end_line: usize, block: bool) -> String {
        let engine = TerminalEngine::new(8, 6, 100);
        engine.feed_bytes(text.as_bytes());
        engine.start_selection(
            if block {
                SelectionType::Block
            } else {
                SelectionType::Simple
            },
            0,
            0,
            Side::Left,
        );
        engine.update_selection(end_col, end_line, Side::Right);
        engine.copy_selection(true).unwrap().replace("\r\n", "\n")
    }

    #[test]
    fn raw_and_logical_copy_distinguish_written_spaces_from_empty_columns() {
        let engine = TerminalEngine::new(8, 6, 100);
        engine.feed_bytes("中    \r\nab   \r\nabcdefgh\r\nend\u{a0}".as_bytes());
        engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        engine.update_selection(3, 0, Side::Right);
        assert_eq!(engine.copy_selection(true).as_deref(), Some("中  "));
        engine.update_selection(7, 3, Side::Right);
        let raw = engine.copy_selection(false).unwrap().replace("\r\n", "\n");
        assert_eq!(raw, "中    \nab   \nabcdefgh\nend ");
        let logical = engine.copy_selection(true).unwrap().replace("\r\n", "\n");
        assert_eq!(logical, "中\nab\nabcdefghend ");
        engine.start_selection(SelectionType::Block, 0, 0, Side::Left);
        engine.update_selection(7, 1, Side::Right);
        for normalize in [true, false] {
            assert_eq!(
                engine
                    .copy_selection(normalize)
                    .unwrap()
                    .replace("\r\n", "\n"),
                "中    \nab   "
            );
        }
    }

    #[test]
    fn tab_advance_copies_visual_columns_once() {
        let engine = TerminalEngine::new(12, 5, 100);
        engine.feed_bytes(b"a\tZ\r\nb\t");
        engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        engine.update_selection(11, 1, Side::Right);
        for normalize in [true, false] {
            assert_eq!(
                engine
                    .copy_selection(normalize)
                    .unwrap()
                    .replace("\r\n", "\n"),
                "a       Z\nb"
            );
        }
    }

    #[test]
    fn raw_copy_keeps_wrapped_padding_and_logical_copy_joins_relative_paths() {
        let engine = TerminalEngine::new(8, 5, 100);
        engine.feed_bytes(b"hello   world");
        engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        engine.update_selection(4, 1, Side::Right);
        assert_eq!(
            engine.copy_selection(false).as_deref(),
            Some("hello   world")
        );
        assert_eq!(engine.copy_selection(true).as_deref(), Some("hello world"));
        assert_eq!(select("../     file", 3, 1, false), "../file");
    }

    #[test]
    fn clipboard_preserves_columns_and_joins_logical_wrapped_text() {
        assert_eq!(select("hello   world", 4, 1, false), "hello world");
        assert_eq!(select("你好    世界", 3, 1, false), "你好世界");
        assert_eq!(select("/tmp/a/ dir", 2, 1, false), "/tmp/a/dir");
        assert_eq!(select("abcdefgh\r\nijk", 2, 1, false), "abcdefghijk");
        assert_eq!(select("ab  c\r\nde  f", 3, 1, true), "ab  \nde  ");
        assert_eq!(select("e\u{301}x\u{a0}z", 3, 0, false), "e\u{301}x z");
    }

    #[test]
    fn copy_drag_keeps_selected_line_breaks_in_both_directions() {
        let engine = TerminalEngine::new(8, 8, 100);
        engine.feed_bytes(b"abc   \r\ndef\r\nABCDEFGH\r\nijk\r\n123456789");
        for (start, end, raw, logical) in [
            ((1, 0), (0, 1), "bc   \n", "bc\n"),
            ((8, 0), (2, 1), "\nde", "\nde"),
            ((8, 0), (0, 1), "\n", "\n"),
            ((2, 2), (0, 3), "CDEFGH\n", "CDEFGH"),
            ((8, 2), (2, 3), "\nij", "ij"),
            ((2, 4), (0, 5), "345678", "345678"),
            ((8, 4), (0, 5), "", ""),
            ((1, 0), (8, 0), "bc   ", "bc"),
        ] {
            let edge = |(x, y)| {
                if x == 8 {
                    (7, y, Side::Right)
                } else {
                    (x, y, Side::Left)
                }
            };
            for (a, b) in [(start, end), (end, start)] {
                let (x, y, side) = edge(a);
                engine.start_selection(SelectionType::Simple, x, y, side);
                let (x, y, side) = edge(b);
                engine.update_selection(x, y, side);
                for (normalize, expected) in [(false, raw), (true, logical)] {
                    let text = engine.copy_selection(normalize).unwrap_or_default();
                    assert_eq!(
                        text.replace("\r\n", "\n"),
                        expected,
                        "{a:?} → {b:?}, {normalize}"
                    );
                }
            }
        }
    }

    #[test]
    fn history_drag_preserves_hard_breaks_at_full_width_edges() {
        for (source, wrapped) in [("ABCDEFGH\r\nnext", false), ("ABCDEFGHnext", true)] {
            let engine = TerminalEngine::new(8, 6, 100);
            engine.feed_bytes(source.as_bytes());
            for (a, b, expected) in [
                (
                    (7, 0, Side::Right),
                    (0, 1, Side::Left),
                    if wrapped { "" } else { "\n" },
                ),
                (
                    (7, 0, Side::Right),
                    (2, 1, Side::Left),
                    if wrapped { "ne" } else { "\nne" },
                ),
                (
                    (6, 0, Side::Left),
                    (0, 1, Side::Left),
                    if wrapped { "GH" } else { "GH\n" },
                ),
            ] {
                for (start, end) in [(a, b), (b, a)] {
                    engine.start_selection(SelectionType::Simple, start.0, start.1, start.2);
                    engine.update_selection(end.0, end.1, end.2);
                    assert_eq!(
                        engine.copy_preview_selection().unwrap_or_default(),
                        expected
                    );
                }
            }
        }
        let engine = TerminalEngine::new(8, 6, 100);
        engine.feed_bytes(b"hello   next");
        engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        engine.update_selection(0, 1, Side::Left);
        assert_eq!(engine.copy_preview_selection().as_deref(), Some("hello   "));
    }

    #[test]
    fn clipboard_whitespace_matches_electron_at_soft_wrap_boundaries() {
        for (left, right, expected) in [
            ("foo   ", "\u{feff}bar", "foo\u{feff}bar"),
            ("/tmp\u{feff}flag   ", ".txt", "/tmp\u{feff}flag .txt"),
            ("foo   ", "\u{85}bar", "foo \u{85}bar"),
        ] {
            let mut line = left.to_owned();
            join_wrap(&mut line, right);
            assert_eq!(line, expected);
        }
    }

    #[test]
    fn normalized_wrap_joins_non_ascii_path_segments_and_unc_prefixes() {
        for (source, expected) in [
            ("目录/   .git", "目录/.git"),
            ("目录/   /甲", "目录//甲"),
            ("目录/   文档", "目录/ 文档"),
            (r"目录\   -set", r"目录\-set"),
            (r"\       \share", r"\\share"),
            ("path/   .git", "path/.git"),
        ] {
            let engine = TerminalEngine::new(8, 6, 100);
            engine.feed_bytes(source.as_bytes());
            engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
            engine.update_selection(7, 1, Side::Right);
            assert_eq!(engine.copy_selection(false).as_deref(), Some(source));
            assert_eq!(engine.copy_selection(true).as_deref(), Some(expected));
        }
    }

    #[test]
    fn normalized_wrap_checks_last_combining_glyph_not_just_the_space_under_it() {
        assert_eq!(
            select("abcde f \u{301}\r\ntest", 7, 1, false),
            "abcde f \u{301}test"
        );
        assert_eq!(select("abcde f \r\ntest", 7, 1, false), "abcde f\ntest");
    }
}
