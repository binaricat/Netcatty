use crate::engine::*;
fn engine(alt: bool) -> TerminalEngine {
    let e = TerminalEngine::new(24, 6, 30);
    if alt {
        e.feed_bytes(b"\x1b[?1049h");
    }
    e.feed_bytes(b"first\r\nprogress: 0%\r\nthird\x1b[2;7H");
    e.start_selection(SelectionType::Simple, 0, 1, Side::Left);
    e.update_selection(4, 1, Side::Right);
    e
}

#[test]
fn progress_line_erase_keeps_selection_and_reads_current_cells() {
    for alt in [false, true] {
        for (erase, text) in [
            ("\x1b[K", "progr"),
            ("\x1b[0K", "progr"),
            ("\x1b[1K", "     "),
            ("\x1b[2K", ""),
            ("\x1b[4X", "progr"),
            ("\x1b[J", "progr"),
            ("\x1b[1J", "     "),
            ("\r\x1b[2Kdone!", "done!"),
            ("\x1b[?2026h\r\x1b[2Kdone!\x1b[?2026l", "done!"),
        ] {
            let e = engine(alt);
            for b in erase.bytes() {
                e.feed_bytes(&[b]);
            }
            assert!(e.has_selection(), "{erase:?} alt={alt}");
            assert_eq!(
                e.copy_selection(false).unwrap_or_default(),
                text,
                "{erase:?} alt={alt}"
            );
        }
    }
}

#[test]
fn erase_above_on_second_row_clears_first_and_preserves_remaining_text() {
    for alt in [false, true] {
        let e = engine(alt);
        e.feed_bytes(b"\x1b[1J");
        let (rows, _, _, _) = e.viewport_snapshot();
        assert_eq!(&rows[..3], &["", "       s: 0%", "third"]);
    }
}

#[test]
fn fully_clipped_drag_remains_selected_for_copy_shortcut_but_no_text_is_exposed() {
    let e = engine(false);
    e.resize(5, 6);
    e.resize(24, 6);
    e.start_selection(SelectionType::Simple, 7, 1, Side::Left);
    e.update_selection(11, 1, Side::Right);
    e.resize(5, 6);
    assert!(e.snapshot(false).selection_ranges.is_empty());
    assert!(e.has_selection());
    assert!(e.copy_selection(true).is_none());
    e.clear_selection();
    assert!(!e.has_selection());
}

fn raw_lines(term: &TerminalEngine) -> Option<String> {
    term.copy_selection(false).map(|s| s.replace("\r\n", "\n"))
}

fn history_drag(preserve: bool, limit: usize, reverse: bool) -> TerminalEngine {
    let e = TerminalEngine::new(10, 4, limit);
    e.inner.lock().screen_switch.preserve_scrollback_on_clear = preserve;
    e.feed_bytes(b"hist\r\nold\r\none\r\ntwo\r\nthree\r\nfour");
    e.scroll_display(2);
    let (a, b) = if reverse { (3, 1) } else { (1, 3) };
    e.start_selection(SelectionType::Simple, a, a, Side::Left);
    e.update_selection(b, b, Side::Left);
    assert_eq!(raw_lines(&e).as_deref(), Some("ld\none\ntwo"));
    e
}

#[test]
fn erase_history_clips_forward_drags_and_clears_expired_moving_endpoints() {
    for manual in [false, true] {
        for reverse in [false, true] {
            let e = history_drag(false, 10, reverse);
            if manual {
                e.clear_scrollback();
            } else {
                e.feed_bytes(b"\x1b[3J");
            }
            assert_eq!(e.scroll_position(), (0, 0, 4));
            if reverse {
                assert!(!e.has_selection());
                assert!(raw_lines(&e).is_none());
            } else {
                assert_eq!(raw_lines(&e).as_deref(), Some("one\ntwo"));
                assert!(e.extend_selection(2, 2, Side::Left));
                assert_eq!(raw_lines(&e).as_deref(), Some("one\ntwo\nth"));
            }
        }
    }
}

#[test]
fn erase_history_preserves_selection_with_content_or_clips_it_at_capacity() {
    for seq in ["\x1b[2J", "\x1b[H\x1b[J", "\x1b[2;3r\x1b[2J"] {
        for reverse in [false, true] {
            let e = history_drag(true, 10, reverse);
            for byte in seq.bytes() {
                e.feed_bytes(&[byte]);
            }
            assert_eq!(e.scroll_position(), (6, 6, 4));
            assert_eq!(raw_lines(&e).as_deref(), Some("ld\none\ntwo"));
            e.feed_bytes(b"\x1b[3J");
            assert_eq!(raw_lines(&e).as_deref(), Some("ld\none\ntwo"));

            let capped = history_drag(true, 3, reverse);
            capped.feed_bytes(seq.as_bytes());
            assert_eq!(capped.scroll_position(), (3, 3, 4));
            assert_eq!(raw_lines(&capped).as_deref(), (!reverse).then_some("two"));
        }
    }
}

#[test]
fn erase_history_all_and_synchronized_redraw_read_only_retained_cells() {
    for preserve in [false, true] {
        let e = history_drag(preserve, 10, false);
        e.feed_bytes(b"\x1b[?2026h\x1b[H\x1b[2Jnew\x1b[?2026l");
        assert_eq!(raw_lines(&e).as_deref(), Some("ld\nnew\n"));
    }
    let e = history_drag(false, 10, false);
    e.select_all();
    e.feed_bytes(b"\x1b[3J");
    assert_eq!(raw_lines(&e).as_deref(), Some("one\ntwo\nthree\nfour"));
    let e = history_drag(false, 10, false);
    e.feed_bytes(b"\x1b[2J");
    assert_eq!(raw_lines(&e).as_deref(), Some("\n"));
}

fn streamed_drag(reverse: bool) -> TerminalEngine {
    let e = TerminalEngine::new(8, 4, 2);
    e.feed_bytes(b"alpha\r\nbravo\r\ncat\r\ndog\r\ne\r\n12345678");
    e.scroll_display(2);
    let (a, b) = if reverse {
        ((3, 3), (2, 0))
    } else {
        ((2, 0), (3, 3))
    };
    e.start_selection(SelectionType::Simple, a.0, a.1, Side::Left);
    e.update_selection(b.0, b.1, Side::Left);
    assert_eq!(raw_lines(&e).as_deref(), Some("pha\nbravo\ncat\ndog"));
    e
}

#[test]
fn streamed_history_tracks_actual_wraps_linefeeds_and_committed_frames() {
    for (seq, advance, kept) in [
        ("X", 1, "bravo\ncat\ndog"),
        ("\r\n", 1, "bravo\ncat\ndog"),
        ("\x1bD", 1, "bravo\ncat\ndog"),
        ("\x1bE", 1, "bravo\ncat\ndog"),
        ("X12345678", 2, "cat\ndog"),
        ("\x1b[?2026hX\x1b[?2026l", 1, "bravo\ncat\ndog"),
    ] {
        for reverse in [false, true] {
            for split in [false, true] {
                let e = streamed_drag(reverse);
                let before = e.inner.lock().total_scrolled_lines;
                for chunk in seq.as_bytes().chunks(if split { 1 } else { seq.len() }) {
                    e.feed_bytes(chunk);
                }
                assert_eq!(
                    e.inner.lock().total_scrolled_lines - before,
                    advance,
                    "{seq:?}"
                );
                assert_eq!(e.has_selection(), !reverse, "{seq:?}");
                assert_eq!(
                    raw_lines(&e).as_deref(),
                    (!reverse).then_some(kept),
                    "{seq:?}"
                );
                if !reverse {
                    assert!(e.extend_selection(1, 0, Side::Left));
                    assert_eq!(raw_lines(&e).as_deref(), Some(&kept[..1]), "{seq:?}");
                }
            }
        }
    }
}

#[test]
fn streamed_history_does_not_count_local_linefeeds_or_alternate_screen_output() {
    for reverse in [false, true] {
        let e = streamed_drag(reverse);
        let before = e.inner.lock().total_scrolled_lines;
        e.feed_bytes(b"\x1b[2;4r\x1b[4;1H\n");
        assert_eq!(e.inner.lock().total_scrolled_lines, before);
        assert_eq!(raw_lines(&e).as_deref(), Some("pha\nbravo\ncat\ne"));
        e.feed_bytes(b"\x1b[r\x1b[?1049h\x1b[4;1H\n\n\n\x1b[?1049l");
        assert_eq!(e.inner.lock().total_scrolled_lines, before);
    }
}

#[test]
fn erase_wrapped_rows_copy_and_search_follow_xterm_continuation_boundaries() {
    // Captured from xterm SelectionService, Netcatty's normalized clipboard
    // and SearchAddon. Full-width inference applies only to normalized copy.
    for (text, edit, raw, logical, query, found) in [
        ("1234567界BC", "", "1234567界BC", "1234567界BC", "7界", true),
        (
            "1234567界BC",
            "\x1b[2;1H\x1b[2KNEW",
            "1234567\nNEW",
            "1234567\nNEW",
            "7NEW",
            false,
        ),
        (
            "abcdefghij",
            "\x1b[2;1H\x1b[KNEW",
            "abcdefgh\nNEW",
            "abcdefghNEW",
            "hNEW",
            false,
        ),
        (
            "abcdefghij",
            "\x1b[1;4H\x1b[K",
            "abcij",
            "abcij",
            "c     ij",
            true,
        ),
        (
            "abcdefghij",
            "\x1b[1;1H\x1b[2Knew",
            "newij",
            "newij",
            "new     ij",
            true,
        ),
        (
            "abcdefghij",
            "\x1b[2;1H\x1b[1K",
            "abcdefgh j",
            "abcdefgh j",
            "h j",
            true,
        ),
        (
            "1234567界BC",
            "\x1b[2;1H\x1b[JNEW",
            "1234567\nNEW",
            "1234567\nNEW",
            "7NEW",
            false,
        ),
        (
            "abcdefghij",
            "\x1b[2;2H\x1b[KNEW",
            "abcdefghiNEW",
            "abcdefghiNEW",
            "hiNEW",
            true,
        ),
        (
            "abcdefghijklmnopqr",
            "\x1b[2;1H\x1b[2KNEW",
            "abcdefgh\nNEWqr",
            "abcdefghNEWqr",
            "NEW     qr",
            true,
        ),
    ] {
        let term = TerminalEngine::new(8, 4, 10);
        term.feed_bytes(text.as_bytes());
        for byte in edit.bytes() {
            term.feed_bytes(&[byte]);
        }
        term.start_selection(SelectionType::Simple, 0, 0, Side::Left);
        if text.len() > 12 {
            term.update_selection(2, 2, Side::Left);
        } else {
            term.update_selection(4, 1, Side::Left);
        }
        assert_eq!(raw_lines(&term).as_deref(), Some(raw), "{edit:?}");
        assert_eq!(
            term.copy_selection(true).unwrap().replace("\r\n", "\n"),
            logical,
            "{edit:?}"
        );
        let mut state = SearchState {
            query: query.into(),
            ..Default::default()
        };
        term.search(&mut state);
        assert_eq!(
            state.match_count(),
            usize::from(found),
            "{edit:?} {query:?}"
        );
    }
}
