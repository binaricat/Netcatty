use super::Step;
use crate::engine::{SearchState, TerminalEngine};
use alacritty_terminal::{index::Side, selection::SelectionType};

// xterm SearchAddon and Netcatty's clipboard normalizer on an 8-column grid.
#[test]
fn redrawn_wrap_keeps_search_positions_and_copied_text_across_rows() {
    for (input, query, regex, col, end_row, end_col, raw, normalized) in [
        ("ABCDEFGHij\x1b[1;8HX", "Xij", false, 7, 1, 2, "Xij", "Xij"),
        (
            "ABCDEFGHij\x1b[1;7H界",
            "界ij",
            false,
            6,
            1,
            2,
            "界ij",
            "界ij",
        ),
        ("ABCDEF界ij\x1b[1;8HX", "Xij", false, 7, 1, 2, "Xij", "Xij"),
        ("ABCDEFGHij\x1b[1;8H ", " ij", false, 7, 1, 2, " ij", "ij"),
        (
            "ABCDEFGHij\x1b[1;8He\u{301}",
            "e\u{301}ij",
            false,
            7,
            1,
            2,
            "e\u{301}ij",
            "e\u{301}ij",
        ),
        (
            "ABCDEFG界ij\x1b[1;8HX",
            "X界ij",
            false,
            7,
            1,
            4,
            "X界ij",
            "X界ij",
        ),
        (
            "ABCDEFGHij\x1b[1;8HX",
            "X[iI]j",
            true,
            7,
            1,
            2,
            "Xij",
            "Xij",
        ),
        (
            "ABCDEFGHij\x1b[1;7H界",
            "界[iI]j",
            true,
            6,
            1,
            2,
            "界ij",
            "界ij",
        ),
        (
            "ABCDEFGHIJKLMNOPqr\x1b[1;8HX\x1b[2;8HY",
            "XIJKLMNOYqr",
            false,
            7,
            2,
            2,
            "XIJKLMNOYqr",
            "XIJKLMNOYqr",
        ),
    ] {
        let term = TerminalEngine::new(8, 4, 12);
        for byte in input.bytes() {
            term.feed_bytes(&[byte]);
        }
        let mut state = SearchState {
            query: query.into(),
            regex,
            ..Default::default()
        };
        term.find(&mut state, Step::Query);
        assert_eq!(state.match_count(), 1, "{input:?} {query}");
        let m = state.active_match().unwrap();
        assert_eq!(
            (m.line, m.col_start, m.end_line, m.col_end),
            (0, col, end_row, end_col),
            "{input:?}"
        );
        assert_eq!(
            term.copy_selection(false).as_deref(),
            Some(raw),
            "{input:?}"
        );
        assert_eq!(
            term.copy_selection(true).as_deref(),
            Some(normalized),
            "{input:?}"
        );
    }
}

#[test]
fn redrawn_wrap_uses_live_wide_cells_without_discarding_printed_spaces() {
    for (input, query, expected) in [
        ("ABCDEFG界ij\x1b[2;1H\x1b[2X", "G   ij", Some("G  ij")),
        ("ABCDEFG界ij\x1b[2;1H\x1b[2X", "G  ij", None),
        ("ABCDEFGHij\x1b[1;8H\x1b[X\x1b[2;1H界", "G界", Some("G界")),
        ("ABCDEFGHij\x1b[1;8H \x1b[2;1H界", "G 界", Some("G 界")),
        ("ABCDEFG界ij\x1b[2;1H猫", "G猫ij", Some("G猫ij")),
        ("ABCDEFG界ij\x1b[2;1H猫", "G 猫ij", None),
        ("ABCDEFGH\r\nij\x1b[1;8HX", "Xij", None),
    ] {
        let term = TerminalEngine::new(8, 4, 12);
        term.feed_bytes(input.as_bytes());
        let mut state = SearchState {
            query: query.into(),
            ..Default::default()
        };
        term.find(&mut state, Step::Query);
        assert_eq!(
            state.match_count(),
            usize::from(expected.is_some()),
            "{input:?} {query}"
        );
        for normalize in [false, true] {
            assert_eq!(
                term.copy_selection(normalize).as_deref(),
                expected,
                "{input:?}"
            );
        }
    }
}

#[test]
fn redrawn_wrap_raw_copy_separates_hard_lines_only() {
    for (input, raw) in [
        ("ABCDEFGHij\x1b[1;8HX", "ABCDEFGXij"),
        ("ABCDEFGH\r\nij\x1b[1;8HX", "ABCDEFGX\nij"),
    ] {
        let term = TerminalEngine::new(8, 4, 12);
        term.feed_bytes(input.as_bytes());
        term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        term.update_selection(2, 1, Side::Left);
        assert_eq!(
            term.copy_selection(false).unwrap().replace("\r\n", "\n"),
            raw
        );
        assert_eq!(term.copy_selection(true).as_deref(), Some("ABCDEFGXij"));
    }
}
