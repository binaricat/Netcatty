use crate::engine::TerminalEngine;
use alacritty_terminal::{index::Side, selection::SelectionType};
use vte::ansi::{Color, NamedColor};

#[test]
fn splices_keep_scrollback_and_selection_coordinates_and_obey_margins() {
    // xterm 8x4, scrolled back one row with d selected. The same sequence
    // must also leave the oldest historical row intact when history is full.
    for limit in [2, 8] {
        for (seq, column, selected, output) in [
            ("\x1b[S", 3, "e", "a\nb\nd\ne\nf"),
            ("\x1b[2S", 3, "f", "a\nb\ne\nf"),
            ("\x1b[T", 3, "c", "a\nb\n\nc\nd\ne"),
            ("\x1b[M", 0, "e", "a\nb\nd\ne\nf"),
            ("\x1b[L", 0, "c", "a\nb\n\nc\nd\ne"),
            ("\x1b[1;3r\x1b[1;4H\x1b[2S", 3, "", "a\nb\ne\n\n\nf"),
            ("\x1b[2;4r\x1b[2;4H\x1b[M", 0, "e", "a\nb\nc\ne\nf"),
            ("\x1b[2;4r\x1b[1;4H\x1b[M", 3, "d", "a\nb\nc\nd\ne\nf"),
            ("\x1b[9S", 3, "", "a\nb"),
        ] {
            let term = TerminalEngine::new(8, 4, limit);
            term.feed_bytes(b"a\r\nb\r\nc\r\nd\r\ne\r\nf\x1b[1;4H");
            term.start_selection(SelectionType::Simple, 0, 1, Side::Left);
            term.update_selection(0, 1, Side::Right);
            assert_eq!(term.copy_selection(false).as_deref(), Some("d"));
            term.scroll_display(1);
            term.feed_bytes(seq.as_bytes());
            assert_eq!(term.scroll_position(), (1, 2, 4), "{seq:?}");
            assert_eq!(term.snapshot(false).cursor_col, column, "{seq:?}");
            assert_eq!(
                term.copy_selection(false).unwrap_or_default(),
                selected,
                "{seq:?}"
            );
            assert_eq!(term.screen_snapshot_text(12), output, "{seq:?}");
        }
    }
}

#[test]
fn splices_have_command_specific_erase_background_and_preserve_current_sgr() {
    for (seq, blank, color) in [
        ("S", 3, NamedColor::Red),
        ("T", 0, NamedColor::Background),
        ("L", 0, NamedColor::Red),
        ("M", 3, NamedColor::Red),
    ] {
        let term = TerminalEngine::new(8, 4, 8);
        term.feed_bytes(b"a\r\nb\r\nc\r\nd\x1b[1;3H\x1b[41m");
        term.feed_bytes(format!("\x1b[{seq}").as_bytes());
        assert_eq!(
            term.snapshot(false).visible_rows[blank].cells[0].bg,
            Color::Named(color),
            "{seq}"
        );
        term.feed_bytes(b"\rX");
        assert_eq!(
            term.snapshot(false).visible_rows[0].cells[0].bg,
            Color::Named(NamedColor::Red)
        );
    }
}

#[test]
fn splices_leave_linefeed_history_and_alternate_buffer_independent() {
    let term = TerminalEngine::new(8, 4, 8);
    term.feed_bytes(b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
    term.scroll_display(1);
    term.feed_bytes(b"\r\n");
    assert_eq!(term.scroll_position(), (2, 3, 4));
    term.feed_bytes(b"\x1b[?1049h\x1b[H1\r\n2\r\n3\r\n4\x1b[2S");
    assert_eq!(term.screen_snapshot_text(8), "3\n4");
    term.feed_bytes(b"\x1b[?1049l");
    assert_eq!(term.screen_snapshot_text(8), "a\nb\nc\nd\ne\nf");
}
