use crate::engine::TerminalEngine;
use alacritty_terminal::term::cell::Flags;

#[test]
fn horizontal_tabs_wait_for_print_before_wrapping_into_history() {
    for (last, suffix, history, raw, logical, wrap) in [
        ("12345678", "\t\rX", 0, "X2345678", "X2345678", false),
        ("123456界", "\t\rX", 0, "X23456界", "X23456界", false),
        ("12345678", "\t\r\nX", 1, "12345678\nX", "12345678X", false),
        ("12345678", "\tX", 1, "12345678X", "12345678X", true),
        ("12345678", "\t\tX", 1, "12345678X", "12345678X", true),
    ] {
        let term = TerminalEngine::new(8, 3, 12);
        for b in format!("head\r\nmid\r\n{last}{suffix}").bytes() {
            term.feed_bytes(&[b]);
        }
        let frame = term.snapshot(false);
        assert_eq!(frame.history_size, history, "{last} {suffix:?}");
        assert_eq!((frame.cursor_col, frame.cursor_row), (1, 2));
        assert_eq!(
            frame.visible_rows[1].cells[7]
                .flags
                .contains(Flags::WRAPLINE),
            wrap
        );
        term.select_all();
        for (normalize, expected) in [(false, raw), (true, logical)] {
            assert_eq!(
                term.copy_selection(normalize)
                    .unwrap()
                    .replace("\r\n", "\n"),
                format!("head\nmid\n{expected}"),
                "{last} {suffix:?}"
            );
        }
    }
}

#[test]
fn directed_tabs_respect_delayed_wrap_and_fall_back_to_the_left_margin() {
    for (bytes, row, col, expected) in [
        ("12345678\x1b[ZX", 1, 1, "12345678X\n"),
        ("12345678\x1b[IX", 1, 1, "12345678X\n"),
        ("\x1b[3gabc\x1b[ZX", 0, 1, "Xbc\n\n"),
        ("\x1b[3gab\x1bHcd\x1b[2ZX", 0, 1, "Xbcd\n\n"),
        ("\x1b[3gab\x1bHcd\x1b[ZX", 0, 3, "abXd\n\n"),
        ("a\tb\r\ncd\t", 1, 7, "a      b\ncd\n"),
        ("\x1b[?7l12345678\tX", 0, 7, "1234567X\n\n"),
    ] {
        let term = TerminalEngine::new(8, 3, 12);
        term.feed_bytes(bytes.as_bytes());
        let frame = term.snapshot(false);
        assert_eq!(
            (frame.cursor_row, frame.cursor_col),
            (row, col),
            "{bytes:?}"
        );
        term.select_all();
        assert_eq!(
            term.copy_selection(false).unwrap().replace("\r\n", "\n"),
            expected,
            "{bytes:?}"
        );
    }
}
