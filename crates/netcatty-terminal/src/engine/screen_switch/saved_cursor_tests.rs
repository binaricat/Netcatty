use crate::engine::{SearchState, TerminalEngine};
use alacritty_terminal::term::TermMode;

const PAIRS: [(&str, &str); 4] = [
    ("\x1b7", "\x1b8"),
    ("\x1b[s", "\x1b[u"),
    ("\x1b[?1048h", "\x1b[?1048l"),
    ("\x1b[?1049h", "\x1b[?1049l"),
];

fn replay(input: &str, expected: &str, query: &str, origin: bool, wrap: bool) {
    for size in [1, input.len()] {
        let term = TerminalEngine::new(5, 3, 20);
        for bytes in input.as_bytes().chunks(size) {
            term.feed_bytes(bytes);
        }
        assert_eq!(term.visible_screen_text(), expected, "{input:?}");
        assert_eq!(term.mode().contains(TermMode::ORIGIN), origin, "{input:?}");
        assert_eq!(term.mode().contains(TermMode::LINE_WRAP), wrap, "{input:?}");
        let mut search = SearchState {
            query: query.into(),
            ..Default::default()
        };
        term.search(&mut search);
        assert_eq!(search.match_count(), 1, "{input:?}");
    }
}

#[test]
fn saved_cursor_restores_the_physical_last_column_before_printing() {
    for (save, restore) in PAIRS {
        for (text, expected) in [
            ("ABCDE", "ABCDZ"),
            ("abc界", "abc Z"),
            ("ab界X", "ab界Z"),
            ("ABCD", "ABCDZ"),
        ] {
            let second = if save.ends_with("1049h") { "Q" } else { "Qnfo" };
            replay(
                &format!("{text}{save}\x1b[2;1Hinfo{restore}ZQ"),
                &format!("{expected}\n{second}\n"),
                expected,
                false,
                true,
            );
        }
    }
}

#[test]
fn saved_cursor_restores_origin_and_wrap_modes() {
    for (save, restore) in PAIRS {
        for (text, change, expected, query, origin, wrap) in [
            ("ABCD", "\x1b[?7l", "ABCDZ\nQ\n", "ABCDZ", false, true),
            (
                "\x1b[?7lABCD",
                "\x1b[?7h",
                "ABCDQ\n\n",
                "ABCDQ",
                false,
                false,
            ),
            (
                "\x1b[2;3r\x1b[?6hAB",
                "\x1b[?6l",
                "\nABZQ\n",
                "ABZ",
                true,
                true,
            ),
            ("\x1b[2;3rAB", "\x1b[?6h", "ABZQ\n\n", "ABZ", false, true),
        ] {
            replay(
                &format!("{text}{save}{change}{restore}ZQ"),
                expected,
                query,
                origin,
                wrap,
            );
        }
    }
}

#[test]
fn saved_cursor_follows_buffer_row_when_history_grows() {
    for (save, restore) in PAIRS {
        let expected = if save.ends_with("1049h") {
            "A\nB\nCZQ"
        } else {
            "B\nCZQ\nD"
        };
        replay(
            &format!("A\r\nB\r\nC{save}\r\nD{restore}ZQ"),
            expected,
            "CZQ",
            false,
            true,
        );
    }
}

#[test]
fn saved_cursor_keeps_alternate_and_normal_modes_independent() {
    for (save, restore) in PAIRS {
        replay(
            &format!("ABCD{save}\x1b[?1049h\x1b[?7l\x1b7\x1b[?7h\x1b8\x1b[?1049l{restore}ZQ"),
            "ABCDZ\nQ\n",
            "ABCDZ",
            false,
            true,
        );
    }
}

#[test]
fn saved_cursor_cannot_leak_mode_or_position_across_reconnect_or_reset() {
    for reconnect in [false, true] {
        let term = TerminalEngine::new(5, 3, 20);
        term.feed_bytes(b"\x1b[?7l\x1b[2;3H\x1b7\x1b[?1049h\x1b[3;4H\x1b7");
        if reconnect {
            term.prepare_reconnect();
        } else {
            term.feed_bytes(b"\x1bc");
        }
        for restore in [b"\x1b8".as_slice(), b"\x1b[?1049h\x1b8"] {
            term.feed_bytes(restore);
            assert!(term.mode().contains(TermMode::LINE_WRAP));
            let frame = term.snapshot(false);
            assert_eq!((frame.cursor_row, frame.cursor_col), (0, 0));
        }
    }
}

#[test]
fn saved_cursor_reflows_to_the_prompt_when_earlier_lines_change_width() {
    for (save, restore) in PAIRS {
        let alternate = save.ends_with("1049h");
        for (cols, widths, rows, text, normal, alt) in [
            (
                10,
                &[5][..],
                5,
                "abcdefgh\r\npr",
                "abcde\nfgh\nprZ\nlog\n",
                "abcde\nfgh\nprZ\n\n",
            ),
            (
                5,
                &[10],
                5,
                "abcdefgh\r\npr",
                "abcdefgh\nprZ\nlog\n\n",
                "abcdefgh\nprZ\n\n\n",
            ),
            (
                10,
                &[5, 10],
                5,
                "abcdefgh\r\npr",
                "abcdefgh\nprZ\nlog\n\n",
                "abcdefgh\nprZ\n\n\n",
            ),
            (
                10,
                &[5],
                3,
                "abcdefgh\r\npr",
                "fgh\nprZ\nlog",
                "abcde\nfgh\nprZ",
            ),
            (
                10,
                &[5],
                3,
                "old\r\nabcdefgh\r\npr",
                "fgh\nprZ\nlog",
                "abcde\nfgh\nprZ",
            ),
            (
                5,
                &[10],
                3,
                "abcdefgh\r\npr",
                "abcdefgh\nprZ\nlog",
                "abcdefgh\nprZ\n",
            ),
            (
                10,
                &[5],
                5,
                "abc界def\r\npr",
                "abc界\ndef\nprZ\nlog\n",
                "abc界\ndef\nprZ\n\n",
            ),
            (5, &[9], 4, "ABCDE", "ABCDEZ\nlog\n\n", "ABCDEZ\n\n\n"),
            (
                10,
                &[5, 8],
                4,
                "abcdeFGHIJ\r\npr",
                "abcdeFGH\nIJ\nprZ\nlog",
                "abcdeFGH\nIJ\nprZ\n",
            ),
        ] {
            let term = TerminalEngine::new(cols, rows, 20);
            term.feed_bytes(format!("{text}{save}\r\nlog").as_bytes());
            for &width in widths {
                term.resize(width, rows);
            }
            term.feed_bytes(format!("{restore}Z").as_bytes());
            let expected = if alternate { alt } else { normal };
            assert_eq!(
                term.visible_screen_text(),
                expected,
                "{save:?} {text:?} {cols}x{rows}→{widths:?}"
            );
            let mut search = SearchState {
                query: if text == "ABCDE" { "ABCDEZ" } else { "prZ" }.into(),
                ..Default::default()
            };
            term.search(&mut search);
            assert_eq!(
                search.match_count(),
                1,
                "{save:?} {text:?} {cols}x{rows}→{widths:?}"
            );
        }
    }
}
