use super::with_window;
use alacritty_terminal::term::cell::Flags;

fn long_text() -> String {
    (0..40)
        .map(|n| format!("line {n} with enough content\n"))
        .collect()
}

#[::core::prelude::v1::test]
fn long_paste_echo_matches_readline_but_keeps_other_reverse_video_and_wire_bytes() {
    with_window(|ui, _, session, sink| {
        let text = long_text();
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.resize(50, 4);
                s.engine
                    .feed_bytes(b"..........................................\r");
                s.paste_text(&text, true, cx);
                s.engine
                    .feed_bytes(b"\x1b[7mINSERT\x1b[27m \x1b[7mline 3 with enough");
                let snapshot = s.engine.snapshot(false);
                let row = &snapshot.visible_rows[0].cells;
                assert!(row[0].flags.contains(Flags::INVERSE));
                assert!(!row[7].flags.contains(Flags::INVERSE));
                assert_eq!(row[35].c, ' ');
                s.engine.feed_bytes(b" content\x1b[27m");
                assert_eq!(s.engine.snapshot(false).visible_rows[0].cells[32].c, 't');
            })
        });
        assert_eq!(sink.written_utf8(), text.replace('\n', "\r"));
    });
}

#[::core::prelude::v1::test]
fn long_paste_echo_never_clears_alternate_or_restored_normal_screen() {
    with_window(|ui, _, session, _| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.resize(50, 4);
                s.engine.feed_bytes(
                    b"normal buffer\r\x1b[?1049h\x1b[H..........................................\r",
                );
                s.paste_text(&long_text(), true, cx);
                s.engine
                    .feed_bytes(b"\x1b[7mline 3 with enough content\x1b[27m");
                assert_eq!(s.engine.snapshot(false).visible_rows[0].cells[35].c, '.');
                s.engine
                    .feed_bytes(b"\x1b[7mline 4 with enough content\x1b[27m\x1b[?1049l");
                assert_eq!(s.engine.snapshot(false).visible_rows[0].cells[0].c, 'n');
            })
        });
    });
}

#[::core::prelude::v1::test]
fn long_paste_echo_excludes_sensitive_short_expired_and_unrelated_text() {
    with_window(|ui, _, session, _| {
        let echo = b"\r\x1b[7mline 3 with enough content\x1b[27m";
        let check_reverse = |s: &crate::TerminalSessionEntity| {
            let snapshot = s.engine.snapshot(false);
            assert!(snapshot.visible_rows[0].cells[0]
                .flags
                .contains(Flags::INVERSE));
            assert_eq!(snapshot.visible_rows[0].cells[35].c, '.');
        };
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.resize(50, 4);
                s.engine
                    .feed_bytes(b"..........................................\r");
                s.paste_text("line 3 with enough content", true, cx);
                s.engine.feed_bytes(echo);
                check_reverse(s);
                s.engine
                    .sensitive_input
                    .store(true, std::sync::atomic::Ordering::Release);
                s.paste_text(&long_text(), true, cx);
                s.engine
                    .sensitive_input
                    .store(false, std::sync::atomic::Ordering::Release);
                s.engine.feed_bytes(echo);
                check_reverse(s);
                s.paste_text(&long_text(), true, cx);
                s.engine
                    .feed_bytes(b"\r\x1b[7munrelated status bar\x1b[27m");
                check_reverse(s);
            })
        });
        ui.run_until_parked();
        ui.cx
            .background_executor
            .advance_clock(std::time::Duration::from_secs(4));
        ui.run_until_parked();
        ui.read(|cx| {
            let s = session.read(cx);
            s.engine.feed_bytes(echo);
            check_reverse(s);
        });
    });
}

#[::core::prelude::v1::test]
fn long_paste_echo_does_not_erase_pending_wrap_or_process_oversized_pastes() {
    with_window(|ui, _, session, _| {
        ui.update(|_, cx| {
            session.update(cx, |s, cx| {
                s.engine.resize(26, 4);
                let echo = b"\r\x1b[7mline 3 with enough content\x1b[27m";
                s.paste_text(&long_text(), true, cx);
                s.engine.feed_bytes(echo);
                let snapshot = s.engine.snapshot(false);
                assert_eq!(snapshot.visible_rows[0].cells[25].c, 't');
                assert!(!snapshot.visible_rows[0].cells[0]
                    .flags
                    .contains(Flags::INVERSE));
                s.paste_text(&long_text().repeat(130), true, cx);
                s.engine.feed_bytes(echo);
                assert!(s.engine.snapshot(false).visible_rows[0].cells[0]
                    .flags
                    .contains(Flags::INVERSE));
            })
        });
    });
}
