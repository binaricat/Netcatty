use super::super::{TerminalEngine, TerminalSideEvent};

#[test]
fn pixel_mouse_negotiates_split_writes_exclusive_encodings_and_resets() {
    let engine = TerminalEngine::new(80, 24, 100);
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
    for b in b"\x1b[?1016$p\x1b[?1002;1016h\x1b[?1016$p\x1b[?1006$p" {
        engine.feed_bytes(&[*b]);
    }
    assert_eq!(
        replies(),
        ["\x1b[?1016;2$y", "\x1b[?1016;1$y", "\x1b[?1006;2$y"]
    );
    engine.feed_bytes(b"\x1b[?1006h\x1b[?1016$p\x1b[?1005h\x1b[?1006$p\x1b[?1016l\x1b[?1006$p\x1b[?1016h\x1b[?1006l\x1b[?1016$p\x1b[?1005$p\x1b[?1015$p");
    assert_eq!(
        replies(),
        [
            "\x1b[?1016;2$y",
            "\x1b[?1006;1$y",
            "\x1b[?1006;2$y",
            "\x1b[?1016;2$y",
            "\x1b[?1005;4$y",
            "\x1b[?1015;4$y"
        ]
    );
    engine.feed_bytes(b"\x1b[?1016h\x1bc\x1b[?1016$p");
    assert_eq!(replies(), ["\x1b[?1016;2$y"]);
    engine.feed_bytes(b"\x1b[?1016h");
    engine.prepare_reconnect();
    engine.feed_bytes(b"\x1b[?1016$p");
    assert_eq!(replies(), ["\x1b[?1016;2$y"]);
}

#[test]
fn x10_click_protocol_is_exclusive_and_resetting_any_tracker_stops_reports() {
    let engine = TerminalEngine::new(80, 24, 100);
    let reports = || {
        engine
            .drain_side_events()
            .into_iter()
            .filter_map(|ev| match ev {
                TerminalSideEvent::PtyWrite(reply) => Some(reply),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    engine.feed_bytes(b"\x1b[?9$p\x1b[?1002;9;1006h\x1b[?9$p\x1b[?1000$p\x1b[?1002$p");
    assert_eq!(
        reports(),
        [
            "\x1b[?9;2$y",
            "\x1b[?9;1$y",
            "\x1b[?1000;2$y",
            "\x1b[?1002;2$y"
        ]
    );
    engine.feed_bytes(
        b"\x1b[?1003h\x1b[?9$p\x1b[?1003$p\x1b[?1000l\x1b[?1003$p\x1b[?1002h\x1b[?9l\x1b[?1002$p",
    );
    assert_eq!(
        reports(),
        [
            "\x1b[?9;2$y",
            "\x1b[?1003;1$y",
            "\x1b[?1003;2$y",
            "\x1b[?1002;2$y"
        ]
    );
    for enable in [9, 1000, 1002, 1003] {
        for disable in [9, 1000, 1002, 1003] {
            engine
                .feed_bytes(format!("\x1b[?{enable}h\x1b[?{disable}l\x1b[?{enable}$p").as_bytes());
            assert_eq!(reports(), [format!("\x1b[?{enable};2$y")]);
        }
    }
    engine.feed_bytes(b"\x1b[?9h\x1bc\x1b[?9$p");
    assert_eq!(reports(), ["\x1b[?9;2$y"]);
    engine.feed_bytes(b"\x1b[?9h");
    engine.prepare_reconnect();
    engine.feed_bytes(b"\x1b[?9$p");
    assert_eq!(reports(), ["\x1b[?9;2$y"]);
}
