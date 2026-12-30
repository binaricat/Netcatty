use super::Renderer;

#[test]
fn session_log_cursor_controls_match_electron_across_chunk_boundaries() {
    // terminalLogSanitizer.shared.cjs terminalDataToPlainText, including both
    // halves of a double-width glyph and scroll-left (CSI Ps SP @).
    for (input, expected) in [
        ("a\x1bDb\x1bEc\x1bMd", "a\n d\nc"),
        ("a\u{84}b\u{85}c\u{8d}d", "a\n d\nc"),
        ("A\x1b[2aB\x1b[2eC\x1b[2dD\x1b[2`E", "A  B\n E   D\n    C"),
        ("a界bc\r\x1b[2C\x1b[2@!", "a !  bc"),
        ("a界bc\r\x1b[1C\x1b[P", "a bc"),
        ("a界bc\r\x1b[2C\x1b[P", "a bc"),
        ("a界bc\r\x1b[2C\x1b[X", "a  bc"),
        ("abc\r\x1b[2 @Q", "Qbc"),
        ("abc\r\x1b[2X", "  c"),
        ("a\x1b[?1049h\x1bD\x1b[2P\u{85}\x1b[?1049lb", "ab"),
    ] {
        for (cut, _) in input.char_indices() {
            let mut renderer = Renderer::new(false);
            renderer.feed(&input[..cut], None).unwrap();
            renderer.feed(&input[cut..], None).unwrap();
            assert_eq!(
                renderer.snapshot(false, "", ""),
                expected,
                "{input:?} at {cut}"
            );
        }
    }
}

#[test]
fn session_log_cell_edits_track_arrival_and_bound_insertions() {
    let mut renderer = Renderer::new(false);
    renderer.feed("abc\r\x1b[31m\x1b[999999@", Some(1)).unwrap();
    assert_eq!(renderer.lines[0].cells.len(), 4099);
    assert!(renderer.lines[0].cells[0].style == renderer.style);
    renderer.feed("\x1b[X", Some(2)).unwrap();
    assert_eq!(renderer.lines[0].timestamp, Some(2));
    renderer.feed("\x1b[X", Some(3)).unwrap();
    assert_eq!(renderer.lines[0].timestamp, Some(2));
    renderer.feed("\x1b[4096P", Some(4)).unwrap();
    assert_eq!(renderer.lines[0].timestamp, Some(4));
    assert_eq!(renderer.lines[0].cells.len(), 3);
}
