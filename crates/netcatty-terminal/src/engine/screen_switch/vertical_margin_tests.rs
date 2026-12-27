use crate::engine::TerminalEngine;
use alacritty_terminal::term::cell::Flags;

// xterm reports x == cols at the virtual right edge. The renderer clamps
// this coordinate, so inspect input_needs_wrap as well as the real cursor.
fn check(bytes: &str, history: usize, col: usize, row: usize, raw: &str, logical: &str) {
    for fragment in [1, bytes.len()] {
        let term = TerminalEngine::new(5, 3, 12);
        for chunk in bytes.as_bytes().chunks(fragment) {
            term.feed_bytes(chunk);
        }
        let frame = term.snapshot(false);
        assert_eq!(frame.history_size, history, "{bytes:?}");
        let pending = term.inner.lock().term.grid().cursor.input_needs_wrap;
        assert_eq!(
            (frame.cursor_col + usize::from(pending), frame.cursor_row),
            (col, row),
            "{bytes:?}"
        );
        for (idx, line) in frame.visible_rows.iter().enumerate() {
            assert_eq!(
                line.cells[4].flags.contains(Flags::WRAPLINE),
                idx == 1 && bytes.ends_with("XY"),
                "{bytes:?} {idx}"
            );
        }
        term.select_all();
        for (normalize, expected) in [(false, raw), (true, logical)] {
            assert_eq!(
                term.copy_selection(normalize)
                    .unwrap()
                    .replace("\r\n", "\n"),
                expected,
                "{bytes:?} {normalize}"
            );
        }
    }
}

#[test]
fn explicit_vertical_moves_cancel_pending_wrap_and_retain_the_right_margin() {
    for bytes in [
        "12345\nX",
        "12345\x0bX",
        "12345\x0cX",
        "12345\x1bDX",
        "\x1b[?2026h12345\nX\x1b[?2026l",
        "\x1b[?1049h12345\nX",
    ] {
        check(bytes, 0, 5, 1, "12345\n    X\n", "12345    X");
    }
    for bytes in ["12345\x1bEX", "12345\r\nX"] {
        check(bytes, 0, 1, 1, "12345\nX\n", "12345X\n");
    }
    check("12345\x1bMX", 0, 5, 0, "    X\n12345\n", "    X12345");
    check("A\r\n12345\x1bMX", 0, 5, 0, "A   X\n12345\n", "A   X12345");
}

#[test]
fn explicit_vertical_moves_scroll_once_before_the_next_glyph_wraps() {
    for bytes in ["top\r\nmid\r\n12345\nX", "top\r\nmid\r\n12345\x1bDX"] {
        check(
            bytes,
            1,
            5,
            2,
            "top\nmid\n12345\n    X",
            "top\nmid\n12345    X",
        );
    }
    check(
        "top\r\nmid\r\n123界\nX",
        1,
        5,
        2,
        "top\nmid\n123界\n    X",
        "top\nmid\n123界    X",
    );
    check(
        "top\r\nmid\r\n12345\nXY",
        2,
        1,
        2,
        "top\nmid\n12345\n    XY",
        "top\nmid\n12345    XY",
    );
    check(
        "\x1b[2;3r\x1b[3;1H12345\nX",
        0,
        5,
        2,
        "\n12345\n    X",
        "\n12345    X",
    );
}

#[test]
fn relative_cursor_moves_stop_at_the_directional_scroll_margin() {
    let mut failures = Vec::new();
    // xterm 5×5, DECSTBM 2..4. Expected positions are zero-based after printing Z.
    for (mode, row, cmd, y, x) in [
        ("", 3, "99A", 1, 3),
        ("", 3, "99B", 3, 3),
        ("", 3, "99E", 3, 1),
        ("", 3, "99F", 1, 1),
        ("", 3, "99e", 4, 3),
        ("", 3, "2A", 1, 3),
        ("", 3, "2B", 3, 3),
        ("", 1, "99B", 3, 3),
        ("", 1, "99A", 0, 3),
        ("", 5, "99A", 1, 3),
        ("", 5, "99B", 4, 3),
        ("", 4, "B", 3, 3),
        ("", 2, "A", 1, 3),
        ("origin", 2, "99A", 2, 3),
        ("origin", 2, "99B", 3, 3),
        ("origin", 2, "99E", 3, 1),
        ("origin", 2, "99F", 2, 1),
        ("origin", 2, "C", 3, 4),
        ("origin", 2, "D", 3, 2),
        ("origin", 2, "2G", 3, 2),
        ("origin", 2, "e", 3, 3),
        ("alt", 3, "99B", 3, 3),
        ("alt", 3, "99A", 1, 3),
    ] {
        let alt = if mode == "alt" { "\x1b[?1049h" } else { "" };
        let origin = if mode == "origin" { "\x1b[?6h" } else { "" };
        let input = format!("{alt}\x1b[2;4r{origin}\x1b[{row};3H\x1b[{cmd}Z");
        let mut lines = [""; 5];
        lines[y] = ["Z", " Z", "  Z", "   Z"][x - 1];
        for size in [input.len(), 1] {
            let term = TerminalEngine::new(5, 5, 12);
            for chunk in input.as_bytes().chunks(size) {
                term.feed_bytes(chunk);
            }
            let frame = term.snapshot(false);
            let actual = (frame.cursor_row, frame.cursor_col);
            if actual != (y, x) || term.visible_screen_text() != lines.join("\n") {
                failures.push(format!("{input:?} expected {y},{x} got {actual:?}"));
                break;
            }
            let mut search = crate::engine::SearchState {
                query: "Z".into(),
                ..Default::default()
            };
            term.search(&mut search);
            assert_eq!(search.match_count(), 1);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn relative_cursor_moves_distinguish_cud_and_vpr_in_sync_frames() {
    let input = b"\x1b[?2026h\x1b[2;4r\x1b[3;1H\x1b[99BX\x1b[99eY\x1b[3;3H\x1b[99BZ\x1b[?2026l";
    for size in [input.len(), 1] {
        let term = TerminalEngine::new(5, 5, 12);
        for chunk in input.chunks(size) {
            term.feed_bytes(chunk);
        }
        assert_eq!(term.visible_screen_text(), "\n\n\nX Z\n Y");
    }
}
