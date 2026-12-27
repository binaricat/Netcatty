use super::super::{extract_line_trimmed, TerminalEngine, TerminalSideEvent};
use alacritty_terminal::{
    index::{Column, Line},
    term::cell::Flags,
};

#[test]
fn reverse_wrap_backspace_honors_real_soft_wraps_margins_and_wide_cells() {
    // xterm 5 x 4. All bytes are remote output, including BS.
    for (text, col, row, first, second, wrapped) in [
        ("abcde\x08X", 4, 0, "abcXe", "", false),
        ("\x1b[?45habcde\x08X", 5, 0, "abcdX", "", false),
        ("\x1b[?45habcdef\x08\x08X", 5, 0, "abcdX", "f", false),
        ("\x1b[?45habcd中\r\x08X", 4, 0, "abcX", "中", false),
        ("\x1b[?45habc中Z\r\x08", 4, 0, "abc中", "Z", false),
        ("\x1b[?45habc\r\n\x08X", 1, 1, "abc", "X", false),
        ("\x1b[?45habcdef\r\x1b[?45l\x08X", 1, 1, "abcde", "X", true),
        (
            "\x1b[?45habcdef\x1b[2;4r\x1b[2;1H\x08X",
            1,
            1,
            "abcde",
            "X",
            true,
        ),
        ("\x1b[?45habcd f\r\x08X", 5, 0, "abcdX", "f", false),
        ("\x1b[?45h\x08X", 1, 0, "X", "", false),
    ] {
        let engine = TerminalEngine::new(5, 4, 10);
        for byte in text.as_bytes() {
            engine.feed_bytes(&[*byte]);
        }
        let inner = engine.inner.lock();
        let grid = inner.term.grid();
        let cursor = &grid.cursor;
        assert_eq!(
            (
                cursor.point.column.0 + usize::from(cursor.input_needs_wrap),
                cursor.point.line.0
            ),
            (col, row),
            "{text:?}"
        );
        assert_eq!(extract_line_trimmed(grid, 0), first, "{text:?}");
        assert_eq!(extract_line_trimmed(grid, 1), second, "{text:?}");
        assert_eq!(
            grid[Line(0)][Column(4)].flags.contains(Flags::WRAPLINE),
            wrapped,
            "{text:?}"
        );
    }
}

#[test]
fn reverse_wrap_and_alternate_screen_queries_follow_reset_reconnect_and_switches() {
    let engine = TerminalEngine::new(5, 4, 10);
    let replies = || {
        engine
            .drain_side_events()
            .into_iter()
            .filter_map(|e| match e {
                TerminalSideEvent::PtyWrite(s) => Some(s),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    engine.feed_bytes(b"\x1b[?45$p\x1b[?45h\x1b[?45$p\x1b[?45l\x1b[?45$p\x1b[?45h\x1bc\x1b[?45$p\x1b[?47$p\x1b[?1047h\x1b[?47$p\x1b[?1047$p\x1b[?1048$p");
    assert_eq!(
        replies(),
        [
            "\x1b[?45;2$y",
            "\x1b[?45;1$y",
            "\x1b[?45;2$y",
            "\x1b[?45;2$y",
            "\x1b[?47;2$y",
            "\x1b[?47;1$y",
            "\x1b[?1047;1$y",
            "\x1b[?1048;1$y"
        ]
    );
    engine.feed_bytes(b"\x1b[?45h");
    engine.prepare_reconnect();
    engine.feed_bytes(b"\x1b[?45$p\x1b[?1047$p");
    assert_eq!(replies(), ["\x1b[?45;2$y", "\x1b[?1047;2$y"]);
}

#[test]
fn reverse_wrap_restores_line_breaks_for_copy_and_search_on_both_screens() {
    for prefix in ["", "\x1b[?1049h"] {
        let engine = TerminalEngine::new(5, 4, 10);
        engine.feed_bytes(prefix.as_bytes());
        engine.feed_bytes(b"\x1b[?45habcdef");
        let mut search = super::super::SearchState {
            query: "ef".into(),
            ..Default::default()
        };
        for (bytes, expected, count) in [("", "abcdef", 1), ("\x08\x08", "abcde\nf", 0)] {
            engine.feed_bytes(bytes.as_bytes());
            engine.select_all();
            assert_eq!(engine.copy_selection(false).unwrap().trim_end(), expected);
            engine.clear_selection();
            engine.search(&mut search);
            assert_eq!(search.match_count(), count);
        }
    }
}
