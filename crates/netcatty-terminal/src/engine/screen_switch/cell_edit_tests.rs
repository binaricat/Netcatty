use crate::engine::{SearchState, TerminalEngine};
use alacritty_terminal::{index::Side, selection::SelectionType, term::cell::Flags};
use vte::ansi::{Color, NamedColor};

// Expected selection, normalized clipboard, SearchAddon and red background
// mask captured from xterm's 8-column viewport. Feed one byte at a time to
// cover split UTF-8, combined glyphs, CSI parameters and command finals.
#[test]
fn cell_edits_clear_split_glyphs_and_preserve_adjacent_text() {
    for (text, col, op, expected, bg_mask) in [
        ("A界BC", 3, "K", "A", "01111111"),
        ("A界BC", 2, "1K", "   BC", "11100000"),
        ("A界BC", 3, "J", "A", "01111111"),
        ("A界BC", 2, "1J", "   BC", "11100000"),
        ("A界BC", 2, "X", "A  BC", "01100000"),
        ("A界BC", 3, "X", "A  BC", "01100000"),
        ("A界BC界D", 3, "4X", "A      D", "01111110"),
        ("A界BC", 2, "P", "A BC", "01000001"),
        ("A界BC", 3, "P", "A BC", "01000001"),
        ("ABCD1234", 6, "99P", "ABCD1", "00000111"),
        ("A界BC", 2, "@", "A 界BC", "01000000"),
        ("A界BC", 3, "@", "A   BC", "01100000"),
        ("ABCDEF界", 1, "@", " ABCDEF", "10000001"),
        ("A界\u{301}BC", 3, "X", "A  BC", "01100000"),
    ] {
        let term = TerminalEngine::new(8, 4, 10);
        term.feed_bytes(text.as_bytes());
        term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        term.update_selection(7, 0, Side::Right);
        for byte in format!("\x1b[1;{col}H\x1b[41m\x1b[{op}").bytes() {
            term.feed_bytes(&[byte]);
        }
        for normalize in [false, true] {
            assert_eq!(
                term.copy_selection(normalize).as_deref(),
                Some(expected),
                "{text} {col} {op}"
            );
        }
        let frame = term.snapshot(false);
        let row = &frame.visible_rows[0].cells;
        let bg: String = row
            .iter()
            .map(|c| {
                if c.bg == Color::Named(NamedColor::Red) {
                    '1'
                } else {
                    '0'
                }
            })
            .collect();
        assert_eq!(bg, bg_mask, "{text} {col} {op}");
        for (ix, cell) in row.iter().enumerate() {
            assert_eq!(
                cell.flags.contains(Flags::WIDE_CHAR_SPACER),
                ix > 0 && row[ix - 1].flags.contains(Flags::WIDE_CHAR),
                "{text} {col} {op} cell {ix}"
            );
        }
        assert!(!row[7].flags.contains(Flags::WIDE_CHAR));
        let mut state = SearchState {
            query: "界".into(),
            ..Default::default()
        };
        term.search(&mut state);
        assert_eq!(
            state.match_count(),
            usize::from(expected.contains('界')),
            "{text} {col} {op}"
        );
    }
}

#[test]
fn cell_edits_leave_the_following_row_wrapped_without_moving_the_flag() {
    for (text, col, op, expected) in [
        ("ABCDEF界ij", 7, "1J", "ij"),
        ("ABCDEFGHij", 8, "X", "ABCDEFGij"),
        ("ABCDEFGHij", 6, "P", "ABCDEGHij"),
        ("ABCDEFGHij", 3, "@", "AB CDEFGij"),
    ] {
        let term = TerminalEngine::new(8, 4, 10);
        term.feed_bytes(format!("{text}\x1b[1;{col}H\x1b[41m\x1b[{op}").as_bytes());
        let frame = term.snapshot(false);
        for (ix, cell) in frame.visible_rows[0].cells.iter().enumerate() {
            assert_eq!(cell.flags.contains(Flags::WRAPLINE), ix == 7, "{op} {ix}");
        }
        term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        term.update_selection(2, 1, Side::Left);
        for normalize in [false, true] {
            assert_eq!(
                term.copy_selection(normalize).as_deref(),
                Some(expected),
                "{op}"
            );
        }
    }
}

#[test]
fn cell_edits_cancel_pending_wrap_before_replacing_the_final_column() {
    // xterm ICH/DCH/ECH use the last physical column, unlike ED 0.
    for alt in ["", "\x1b[?1049h\x1b[H"] {
        for (text, expected) in [
            ("ABCDE", "ABCDZ"),
            ("abc界", "abc Z"),
            ("ABCD ", "ABCDZ"),
            ("ABCDe\u{301}", "ABCDZ"),
        ] {
            for op in ["X", "@", "P", "99X", "99@", "99P"] {
                let input = format!("{alt}first\r\nmid\r\n{text}\x1b[{op}Z");
                for size in [1, input.len()] {
                    let term = TerminalEngine::new(5, 3, 20);
                    for chunk in input.as_bytes().chunks(size) {
                        term.feed_bytes(chunk);
                    }
                    assert_eq!(
                        term.visible_screen_text(),
                        format!("first\nmid\n{expected}"),
                        "{input:?}"
                    );
                    assert_eq!(term.snapshot(false).history_size, 0);
                    let mut search = SearchState {
                        query: expected.into(),
                        ..Default::default()
                    };
                    term.search(&mut search);
                    assert_eq!(search.match_count(), 1, "{input:?}");
                    let hit = &search.matches[0];
                    assert_eq!(
                        (hit.line, hit.col_start, hit.end_line, hit.col_end),
                        (2, 0, 2, 5)
                    );
                    term.feed_bytes(b"Q");
                    assert_eq!(
                        term.visible_screen_text(),
                        format!("mid\n{expected}\nQ"),
                        "{input:?}"
                    );
                    let frame = term.snapshot(false);
                    assert_eq!(frame.history_size, usize::from(alt.is_empty()));
                    assert!(frame.visible_rows[1].cells[4]
                        .flags
                        .contains(Flags::WRAPLINE));
                }
            }
        }
    }
}

#[test]
fn insert_mode_prints_do_not_leave_partial_wide_glyphs_in_search_or_copy() {
    // xterm IRM shifts whole cells; the halves at the insertion point and
    // the right edge are erased when only one would survive the shift.
    for alt in ["", "\x1b[?1049h\x1b[H"] {
        for (text, col, glyph, expected) in [
            ("abc界", 2, "Z", "abZc"),
            ("abc界", 0, "Z", "Zabc"),
            ("abc界", 3, "Z", "abcZ"),
            ("abc界", 4, "Z", "abc Z"),
            ("a界bc", 2, "Z", "a Z b"),
            ("a界bc", 1, "Z", "aZ界b"),
            ("a界bc", 1, "文", "a文界"),
            ("a界bc", 2, "文", "a 文"),
            ("abc界", 2, "文", "ab文c"),
            ("ab界d", 0, "文", "文ab"),
            ("界a界", 1, "Z", " Z a"),
            ("ab界d", 1, "文", "a文b"),
            ("abc界", 0, "文", "文abc"),
        ] {
            let input = format!("{alt}{text}\x1b[1;{}H\x1b[4h{glyph}\x1b[4l", col + 1);
            for size in [1, input.len()] {
                let term = TerminalEngine::new(5, 3, 20);
                for chunk in input.as_bytes().chunks(size) {
                    term.feed_bytes(chunk);
                }
                term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
                term.update_selection(4, 0, Side::Right);
                assert_eq!(
                    term.copy_selection(false).as_deref(),
                    Some(expected),
                    "{input:?}"
                );
                assert_eq!(
                    term.visible_screen_text(),
                    format!("{expected}\n\n"),
                    "{input:?}"
                );
                let mut search = SearchState {
                    query: "界".into(),
                    ..Default::default()
                };
                term.search(&mut search);
                assert_eq!(
                    search.match_count(),
                    usize::from(expected.contains('界')),
                    "{input:?}"
                );
                let frame = term.snapshot(false);
                let cells = &frame.visible_rows[0].cells;
                for (i, cell) in cells.iter().enumerate() {
                    assert_eq!(
                        cell.flags.contains(Flags::WIDE_CHAR_SPACER),
                        i > 0 && cells[i - 1].flags.contains(Flags::WIDE_CHAR),
                        "{input:?} cell {i}"
                    );
                }
                assert!(!cells[4].flags.contains(Flags::WIDE_CHAR));
            }
        }
    }
}
