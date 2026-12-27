use crate::engine::TerminalEngine;

fn check(input: &str, col: usize, row: usize, expected: &str) {
    for size in [1, input.len()] {
        let term = TerminalEngine::new(5, 3, 12);
        for chunk in input.as_bytes().chunks(size) {
            term.feed_bytes(chunk);
        }
        let frame = term.snapshot(false);
        assert_eq!(frame.history_size, 0);
        let pending = term.inner.lock().term.grid().cursor.input_needs_wrap;
        assert_eq!(
            (frame.cursor_col + usize::from(pending), frame.cursor_row),
            (col, row),
            "{input:?}"
        );
        term.select_all();
        assert_eq!(
            term.copy_selection(false).unwrap().replace("\r\n", "\n"),
            expected,
            "{input:?}"
        );
    }
}

#[test]
fn newline_mode_applies_only_to_c0_line_feeds() {
    for op in ["\n", "\x0b", "\x0c", "\x1bE"] {
        check(&format!("\x1b[20hab{op}X"), 1, 1, "ab\nX\n");
    }
    check("\x1b[20hab\x1bDX", 3, 1, "ab\n  X\n");
    check("\x1b[20hab\x1b[20l\nX", 3, 1, "ab\n  X\n");
    check("\x1b[20h123界\nX", 1, 1, "123界\nX\n");
    check("\x1b[20h123界\x1bDX", 5, 1, "123界\n    X\n");
}

#[test]
fn line_feed_identity_survives_control_strings_and_synchronized_frames() {
    for data in ["", "\x1b]0;title\n\x07", "\x1bPqdata\n\x1b\\"] {
        check(&format!("\x1b[20hab{data}\x1bDX\nY"), 1, 2, "ab\n  X\nY");
    }
    check(
        "\x1b[?2026h\x1b[20hab\x1bDX\nY\x1b[?2026l",
        1,
        2,
        "ab\n  X\nY",
    );
}

#[test]
fn revisiting_a_soft_wrap_with_lf_breaks_the_join_but_index_preserves_it() {
    check("123456\x1b[1;1H\n", 0, 1, "12345\n6\n");
    check("123456\x1b[1;1H\x1bD", 0, 1, "123456\n");
    check("123456\x1b[1;1H\x1bE", 0, 1, "123456\n");
}

#[test]
fn reconnect_discards_uncommitted_indices_and_resets_newline_mode() {
    for (prefix, col) in [("", 3), ("\x1b[20h", 1)] {
        let term = TerminalEngine::new(5, 3, 12);
        term.feed_bytes(b"\x1b[20h\x1b[?2026h\x1bD");
        assert!(term.synchronized_output());
        term.prepare_reconnect();
        term.feed_bytes(format!("{prefix}ab\nX").as_bytes());
        let frame = term.snapshot(false);
        assert_eq!((frame.cursor_col, frame.cursor_row), (col, 1));
    }
}
