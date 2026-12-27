use super::*;

#[test]
fn pointer_cursor_motion_starts_after_a_filled_row_until_the_next_character() {
    let e = TerminalEngine::new(8, 5, 100);
    let motion = |x, y| String::from_utf8(e.pointer_cursor_motion(x, y).to_vec()).unwrap();
    e.feed_bytes(b"12345678");
    assert_eq!(motion(5, 0), "\x1b[D".repeat(3));
    assert_eq!(motion(0, 1), "");
    assert_eq!(motion(2, 1), "\x1b[C".repeat(2));
    e.feed_bytes("\r123456界".as_bytes());
    assert_eq!(motion(5, 0), "\x1b[D".repeat(3));
    e.feed_bytes(b"\x1b[?1h\r12345678");
    assert_eq!(motion(5, 0), "\x1bOD".repeat(3));
    e.feed_bytes(b"\x1b[?1l\r12345");
    assert_eq!(motion(6, 0), "\x1b[C");
    e.feed_bytes(b"\r\n".repeat(12).as_slice());
    e.scroll_display(2);
    assert_eq!(motion(4, 1), "");
}

#[test]
fn pointer_cursor_motion_uses_utf16_on_wrapped_full_screen_rows() {
    let e = TerminalEngine::new(8, 5, 100);
    let motion = |x, y| String::from_utf8(e.pointer_cursor_motion(x, y).to_vec()).unwrap();
    e.feed_bytes(b"\x1b[?1049h");
    for data in ["12345678", "123456界"] {
        e.feed_bytes(format!("\x1b[H{data}").as_bytes());
        assert_eq!(motion(5, 0), "");
        assert_eq!(motion(2, 1), "\x1b[B");
    }
    e.feed_bytes(b"\x1b[H123456789");
    assert_eq!(motion(5, 0), "\x1b[D".repeat(2));
    assert_eq!(motion(2, 1), "\x1b[C");
    for (data, n) in [("12345678", 9), ("123456界", 8)] {
        e.feed_bytes(format!("\x1b[H12345678{data}").as_bytes());
        assert_eq!(motion(5, 0), "\x1b[D".repeat(n));
        assert_eq!(motion(2, 2), format!("{}\x1b[B", "\x1b[D".repeat(n + 8)));
    }
}
