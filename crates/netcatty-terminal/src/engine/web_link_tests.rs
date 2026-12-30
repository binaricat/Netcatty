use super::TerminalEngine;

#[test]
fn plain_web_link_spans_soft_wraps_and_survives_scrollback() {
    let engine = TerminalEngine::new(12, 4, 100);
    let uri = "https://example.test/path?x=1";
    engine.feed_bytes(format!("> {uri}.\r\nnext\r\nend").as_bytes());
    assert_eq!(
        engine.hover_link_span(3, 0).unwrap().columns(0, 12),
        Some(0..12)
    );
    engine.scroll_display(1);
    let span = engine.hover_link_span(3, 1).unwrap();
    for (row, range) in [(0, 2..12), (1, 0..12), (2, 0..7)] {
        assert_eq!(span.columns(row, 12), Some(range.clone()));
        for col in range.clone() {
            let hit = engine.terminal_url_at(col, row).unwrap();
            assert_eq!(hit.uri, uri);
            assert_eq!(hit.col_range, Some(range.clone()));
        }
    }
    assert!(engine.url_at(7, 2).is_none());
    assert!(engine.url_at(0, 3).is_none());
}

#[test]
fn plain_web_links_handle_ipv6_punctuation_and_invalid_authorities() {
    for (shown, target) in [
        ("HTTPS://HOST.TEST/a.,", Some("HTTPS://HOST.TEST/a")),
        ("http://[::1]:8080/path!", Some("http://[::1]:8080/path")),
        (
            "https://host.test/a?b=c#top:",
            Some("https://host.test/a?b=c#top"),
        ),
        ("https://host.test/a(b)", Some("https://host.test/a")),
        ("http://[broken", None),
        ("https://host.test:65536", None),
        ("https:///not-a-host", None),
    ] {
        let engine = TerminalEngine::new(80, 3, 10);
        engine.feed_bytes(shown.as_bytes());
        assert_eq!(engine.url_at(0, 0).as_deref(), target, "{shown}");
        if let Some(target) = target {
            assert!(engine.url_at(target.len(), 0).is_none());
        }
    }
}

#[test]
fn plain_web_link_requires_a_username_for_password_authorities() {
    for cols in [80, 12] {
        for (shown, clickable) in [
            ("https://:fixture@host.test/file", false),
            ("https://:fixture@[::1]/file", false),
            ("https://user:fixture@host.test/file", true),
            ("https://user@host.test/file", true),
            ("https://host.test/a:b@c", true),
        ] {
            let engine = TerminalEngine::new(cols, 8, 10);
            engine.feed_bytes(shown.as_bytes());
            let last = shown.len() - 1;
            for (col, row) in [(0, 0), (last % cols, last / cols)] {
                assert_eq!(engine.url_at(col, row).as_deref(), clickable.then_some(shown));
                assert_eq!(engine.hover_link_span(col, row).is_some(), clickable);
                assert_eq!(engine.activation_link(col, row).is_some(), clickable);
            }
        }
    }
}

#[test]
fn plain_web_link_preserves_wide_and_combining_text_but_not_hard_breaks() {
    let engine = TerminalEngine::new(16, 5, 10);
    let uri = "https://a.test/界e\u{301}";
    engine.feed_bytes(format!("{uri}\r\nother").as_bytes());
    for col in [0, 1, 2] {
        let hit = engine.terminal_url_at(col, 1).unwrap();
        assert_eq!(hit.uri, uri);
        assert_eq!(hit.col_range, Some(0..3));
    }
    assert!(engine.url_at(0, 2).is_none());
}

#[test]
fn hovered_web_link_and_osc_label_select_whole_visible_text_across_wraps() {
    let engine = TerminalEngine::new(20, 6, 100);
    engine.feed_bytes(b"See https://abc.test/foo?x=3, here\r\nabc \x1b]8;;https://hidden.invalid\x07open this label and more\x1b]8;;\x07 end");
    for preserve in [false, true] {
        for (x, y, expected) in [
            (8, 0, "https://abc.test/foo?x=3"),
            (3, 1, "https://abc.test/foo?x=3"),
            (8, 2, "open this label and more"),
            (2, 3, "open this label and more"),
        ] {
            engine.clear_selection();
            assert!(engine.select_hovered_link(x, y, preserve.then_some(x)));
            assert_eq!(engine.copy_selection(false).as_deref(), Some(expected));
            assert!(!engine.select_hovered_link(x, y, Some(x)));
        }
    }
    engine.feed_bytes(b"\x1b[H\x1b[2J\x1b]8;;file:///not-a-web-link\x07plain label\x1b]8;;\x07");
    assert!(!engine.select_hovered_link(2, 0, None));
}
