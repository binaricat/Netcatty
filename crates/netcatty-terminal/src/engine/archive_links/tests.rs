use super::*;
#[test]
fn archive_relative_requires_agreeing_markers_and_live_host() {
    let e = TerminalEngine::new(40, 8, 4);
    e.feed_bytes(b"\x1b]7;file://node/tmp%20work\x07$ ls\r\nfoo.zip /tmp/foo.tar\r\n");
    assert!(e.archive_link_at(2, 1).is_none());
    assert!(e.archive_link_at(12, 1).is_some());
    e.feed_bytes(b"\x1b]7;file://node/tmp%");
    e.feed_bytes(b"20work\x1b\\$ ");
    assert_eq!(
        e.archive_link_at(2, 1).unwrap().command,
        "unzip '/tmp work/foo.zip' -d '/tmp work'"
    );
    e.feed_bytes(b"\r\n\x1b]7;file://other/tmp\x07$ ");
    assert!(e.archive_link_at(2, 1).is_none());
    assert!(e.archive_link_at(12, 1).is_none());
}
#[test]
fn archive_wrapped_history_tracks_capped_scrollback_and_wide_cells() {
    let e = TerminalEngine::new(10, 3, 5);
    e.feed_bytes(b"\r\n\r\n\r\n\r\n\r\n\r\n\r\n");
    e.feed_bytes(
        "\x1b]7;file://host/a\x07$ ls\r\n包123456789.tgz\r\n\x1b]7;file://host/a\x07$ ".as_bytes(),
    );
    let span = e.archive_link_at(1, 0).unwrap().span;
    assert_eq!(span, e.archive_link_at(1, 1).unwrap().span);
    assert_eq!(span.columns(0, 10), Some(0..10));
    assert_eq!(span.columns(1, 10), Some(0..5));
    assert_eq!(
        e.archive_link_at(1, 1).unwrap().command,
        "tar -xvzf '/a/包123456789.tgz' -C '/a'"
    );
    e.feed_bytes(b"\r\n\r\n");
    e.scroll_display(2);
    assert!(e.archive_link_at(1, 0).is_some());
    e.resize(12, 3);
    assert!((0..3).all(|row| e.archive_link_at(1, row).is_none()));
}
#[test]
fn archive_rejects_ambiguous_directory_explicit_hyperlinks_and_oversize_lines() {
    let e = TerminalEngine::new(80, 6, 150);
    e.feed_bytes(b"\x1b]7;file://node/a\x07$ ls\r\na.tar\r\n\x1b]7;file://node/b\x07$ ");
    assert!(e.archive_link_at(2, 1).is_none());
    e.feed_bytes(b"\r\n\x1b]8;;https://example.org\x07/tmp/a.zip\x1b]8;;\x07\r\n$ ");
    assert!(e.archive_link_at(2, 3).is_none());
    e.feed_bytes(format!("\r\n{} /tmp/a.tar\r\n$ ", "x".repeat(8200)).as_bytes());
    assert!(e.archive_link_at(13, 4).is_none());
}
#[test]
fn archive_draft_pads_neighbors_and_rejects_alt_screen() {
    let e = TerminalEngine::new(40, 4, 5);
    e.feed_bytes(b"/tmp/a.tar\r\n$ ab\x08");
    assert_eq!(
        e.archive_link_at(5, 0).unwrap().command,
        " tar -xvf '/tmp/a.tar' -C '/tmp' "
    );
    e.feed_bytes(b"\x1b[?1049h/tmp/a.tar");
    assert!(e.archive_link_at(5, 0).is_none());
}

#[test]
fn archive_limits_logical_records_to_sixty_four_rows_from_either_end() {
    for (rows, allowed) in [(64, true), (65, false)] {
        let e = TerminalEngine::new(12, 68, 4);
        e.feed_bytes(format!("/tmp/a.tar {} /tmp/b.zip", "x".repeat((rows - 2) * 12)).as_bytes());
        assert_eq!(e.archive_link_at(2, 0).is_some(), allowed);
        assert_eq!(e.archive_link_at(3, rows - 1).is_some(), allowed);
    }
}

#[test]
fn archive_decoration_clips_to_visible_rows_after_scrolling() {
    let e = TerminalEngine::new(10, 2, 8);
    e.feed_bytes(b"ls /tmp/abcdefghijkl.tar");
    let tail = e.archive_link_at(2, 1).unwrap();
    assert_eq!(tail.span.columns(0, 10), Some(0..10));
    assert_eq!(tail.span.columns(1, 10), Some(0..4));
    e.scroll_display(1);
    let head = e.archive_link_at(4, 0).unwrap();
    assert_eq!(head.command, tail.command);
    assert_eq!(head.span.columns(0, 10), Some(3..10));
    assert_eq!(head.span.columns(1, 10), Some(0..10));
}
