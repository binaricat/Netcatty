use super::*;

fn fixture(alt: bool) -> TerminalEngine {
    let e = TerminalEngine::new(24, 6, 50);
    if alt {
        e.feed_bytes(b"\x1b[?1049h");
    }
    e.feed_bytes(b"start 0123456789abcdef\r\nsecond line\r\nthird");
    e
}

#[test]
fn width_preserves_simple_and_block_ranges_but_row_changes_clear_them() {
    for alt in [false, true] {
        for kind in [SelectionType::Simple, SelectionType::Block] {
            let e = fixture(alt);
            e.start_selection(kind, 6, 0, Side::Left);
            e.update_selection(9, 0, Side::Right);
            for width in [32, 20] {
                e.resize(width, 6);
                assert_eq!(e.copy_selection(false).as_deref(), Some("0123"));
                assert_eq!(e.selection_kind(), Some(kind));
            }
            e.resize(20, 7);
            assert!(!e.has_selection());
        }
    }
}

#[test]
fn row_change_clears_word_drag_and_shift_anchor() {
    for alt in [false, true] {
        let e = fixture(alt);
        e.start_selection(SelectionType::Semantic, 7, 0, Side::Left);
        e.resize(24, 5);
        assert!(!e.has_selection());
        assert!(e.inner.lock().word_drag.is_none());
        assert!(!e.extend_selection(10, 0, Side::Right));
    }
}

#[test]
fn width_clips_drag_but_keeps_the_full_double_or_triple_click_span() {
    for (kind, wide, narrow) in [
        (SelectionType::Simple, "0123456789ab", "012345"),
        (
            SelectionType::Semantic,
            "0123456789abcdef",
            "0123456789abcdef",
        ),
        (
            SelectionType::Lines,
            "start 0123456789abcdef",
            "start 0123456789abcdef",
        ),
    ] {
        let e = fixture(false);
        e.start_selection(kind, 6, 0, Side::Left);
        if kind == SelectionType::Simple {
            e.update_selection(18, 0, Side::Left);
        }
        assert_eq!(e.copy_selection(false).as_deref(), Some(wide));
        e.resize(12, 6);
        assert_eq!(e.copy_selection(false).as_deref(), Some(narrow));
        e.resize(24, 6);
        assert_eq!(e.copy_selection(false).as_deref(), Some(wide));
    }
}

#[test]
fn select_all_tracks_new_buffer_width_and_then_resets_on_mixed_resize() {
    let e = fixture(false);
    e.select_all();
    e.resize(12, 6);
    assert_eq!(
        e.copy_selection(false).as_deref(),
        Some("start 0123456789abcdef\nsecond line\nthird\n\n")
    );
    e.resize(30, 7);
    assert!(!e.has_selection());
}

#[test]
fn selection_in_history_survives_width_only_and_noop_resize() {
    let e = TerminalEngine::new(12, 4, 20);
    e.feed_bytes(b"first\r\nsecond\r\nthird\r\nfourth\r\nfifth");
    e.scroll_display(1);
    e.start_selection(SelectionType::Simple, 0, 0, Side::Left);
    e.update_selection(4, 0, Side::Right);
    assert!(!e.resize(12, 4));
    for width in [15, 10, 12] {
        e.resize(width, 4);
        assert_eq!(e.copy_selection(false).as_deref(), Some("first"));
    }
}

#[test]
fn search_selection_keeps_length_when_narrowed_and_clears_before_vertical_refresh() {
    let e = fixture(false);
    let mut search = SearchState::default();
    search.query = "0123456789ab".into();
    e.find(&mut search, search::Step::Query);
    e.resize(12, 6);
    assert_eq!(e.copy_selection(false).as_deref(), Some("0123456789ab"));
    assert!(e.inner.lock().search_selection);
    e.resize(12, 7);
    assert!(!e.has_selection());
    e.find(&mut search, search::Step::Refresh);
    assert_eq!(e.copy_selection(false).as_deref(), Some("0123456789ab"));
}

fn drag(start: usize, end: usize) -> TerminalEngine {
    let e = fixture(false);
    e.start_selection(SelectionType::Simple, start, 0, Side::Left);
    e.update_selection(end, 0, Side::Left);
    e
}

#[test]
fn clipped_forward_selection_recovers_at_original_width_without_copying_an_edge_cell() {
    for (start, chosen, extended) in [(6, "0123456789ab", "t "), (11, "56789ab", "t 01234")] {
        let e = drag(start, 18);
        assert_eq!(e.copy_selection(false).as_deref(), Some(chosen));
        e.resize(12, 6);
        assert_eq!(
            e.copy_selection(false).as_deref(),
            Some(&chosen[..12 - start])
        );
        e.resize(5, 6);
        assert!(e.snapshot(false).selection_ranges.is_empty());
        assert!(e.copy_selection(false).unwrap_or_default().is_empty());
        e.resize(24, 6);
        assert_eq!(e.copy_selection(false).as_deref(), Some(chosen));
        assert!(e.extend_selection(4, 0, Side::Left));
        assert_eq!(e.copy_selection(false).as_deref(), Some(extended));
    }
}

#[test]
fn clipped_reverse_selection_wraps_the_original_anchor_and_shift_extends_from_that_anchor() {
    let e = drag(18, 6);
    for width in [12, 9, 8, 24] {
        e.resize(width, 6);
        assert_eq!(
            e.copy_selection(false).as_deref(),
            Some("0123456789ab"),
            "width {width}"
        );
    }
    assert!(e.extend_selection(10, 0, Side::Left));
    assert_eq!(e.copy_selection(false).as_deref(), Some("456789ab"));
    let e = drag(18, 6);
    e.resize(12, 6);
    assert!(e.extend_selection(2, 0, Side::Left));
    assert_eq!(e.copy_selection(false).as_deref(), Some("art 0123456789ab"));
}

#[test]
fn clipped_word_and_reverse_selection_preserve_wrapped_end_and_recover_start() {
    let word = fixture(false);
    word.start_selection(SelectionType::Semantic, 7, 0, Side::Left);
    for (e, text) in [(word, "0123456789abcdef"), (drag(18, 6), "0123456789ab")] {
        e.resize(5, 6);
        assert_eq!(e.copy_selection(false).unwrap(), format!(" {text}"));
        for width in [12, 24] {
            e.resize(width, 6);
            assert_eq!(e.copy_selection(false).as_deref(), Some(text));
        }
    }
}

#[test]
fn clipped_edges_are_not_restored_after_clear_height_change_or_new_selection() {
    for reset in 0..3 {
        let e = drag(11, 18);
        e.resize(10, 6);
        match reset {
            0 => e.clear_selection(),
            1 => {
                e.resize(10, 7);
                e.resize(10, 6);
            }
            _ => {
                e.start_selection(SelectionType::Simple, 0, 0, Side::Left);
                e.update_selection(1, 0, Side::Right);
                assert_eq!(e.copy_selection(false).as_deref(), Some("st"));
            }
        }
        e.resize(24, 6);
        if reset == 2 {
            assert_eq!(e.copy_selection(false).as_deref(), Some("st"));
        } else {
            assert!(!e.has_selection());
            assert!(!e.extend_selection(4, 0, Side::Left));
        }
    }
}

#[test]
fn empty_click_does_not_select_unrelated_wrapped_output_when_clipped() {
    let e = fixture(false);
    e.start_selection(SelectionType::Simple, 18, 0, Side::Left);
    for width in [12, 5, 24] {
        e.resize(width, 6);
        assert!(!e.has_selection());
    }
    assert!(e.extend_selection(4, 0, Side::Left));
    assert_eq!(e.copy_selection(false).as_deref(), Some("t 0123456789ab"));
}

#[test]
fn select_all_follows_live_output_history_trim_and_alt_buffer_switches() {
    let e = TerminalEngine::new(12, 3, 2);
    let check = |expected: &str| {
        assert_eq!(e.copy_selection(false).as_deref(), Some(expected));
    };
    e.feed_bytes(b"old\r\none\r\ntwo\r\nthree");
    e.select_all();
    check("old\none\ntwo\nthree");
    assert!(!e.extend_selection(2, 0, Side::Left));
    e.update_selection(3, 1, Side::Left);
    check("old\none\ntwo\nthree");
    e.feed_bytes(b"\r\nfour");
    check("old\none\ntwo\nthree\nfour");
    e.feed_bytes(b"\r\nfive\r\nsix\r\nseven\r\neight");
    check("four\nfive\nsix\nseven\neight");
    e.start_selection(SelectionType::Simple, 1, 1, Side::Left);
    e.feed_bytes(b"\r\nnine");
    assert!(!e.has_selection());
    e.feed_bytes(b"\x1b[?1049h\rA\r\nB\r\nC");
    e.select_all();
    check("A\nB\nC");
    e.feed_bytes(b"\r\nD");
    check("B\nC\nD");
    e.feed_bytes(b"\x1b[?1049l");
    assert!(!e.has_selection());
}

#[test]
fn select_all_tracks_autowrap_without_turning_a_triple_click_into_select_all() {
    let e = TerminalEngine::new(5, 3, 4);
    e.feed_bytes(b"abcde12345ABCDE");
    e.select_all();
    e.feed_bytes(b"\x1b[?2026h67890\x1b[?2026l");
    assert_eq!(e.copy_selection(false).as_deref(), Some("abcde12345ABCDE67890"));
    e.feed_bytes(b"\r\nabc\r\ndef");
    e.start_selection(SelectionType::Lines, 0, 1, Side::Left);
    e.feed_bytes(b"\r\nghi");
    assert_eq!(e.copy_selection(false).as_deref(), Some("abc"));
}

#[test]
fn resize_height_preserves_rows_below_cursor_and_restores_after_history_trim() {
    let mut failures = Vec::new();
    for (rows, height, history, text, save, restore, expected, base) in [
        (
            3,
            5,
            20,
            "A\r\nB\r\nC\r\nD\x1b[2;2H",
            "\x1b7",
            "\x1b8",
            "B\nCZ\nD\n\n",
            1,
        ),
        (
            3,
            5,
            20,
            "A\r\nB\r\nC\r\nD",
            "\x1b7",
            "\x1b8",
            "A\nB\nC\nDZ\n",
            0,
        ),
        (
            3,
            6,
            20,
            "A\r\nB\r\nC\r\nD\r\nE\r\nF\x1b[1;2H",
            "\x1b7",
            "\x1b8",
            "DZ\nE\nF\n\n\n",
            3,
        ),
        (
            3,
            4,
            20,
            "A\r\nB\r\nC\r\nD\x1b[2;2H",
            "\x1b7\x1b[1;1H",
            "\x1b8",
            "B\nCZ\nD\n",
            1,
        ),
        (
            5,
            3,
            1,
            "A\r\nB\r\nC\r\nD\r\nE\r\nF\x1b[4;2H",
            "\x1b7\x1b[5;1H",
            "\x1b8",
            "D\nEZ\nF",
            1,
        ),
        (
            5,
            3,
            0,
            "A\r\nB\r\nC\r\nD\r\nE\x1b[4;2H",
            "\x1b7\x1b[5;1H",
            "\x1b8",
            "C\nDZ\nE",
            0,
        ),
        (3, 5, 20, "ABCDE", "", "", "ABCDZ\n\n\n\n", 0),
        (3, 2, 20, "ABCDE", "", "", "ABCDZ\n", 0),
        (
            3,
            5,
            20,
            "A\r\nB\r\nC\r\nD\x1b[2;2H",
            "",
            "",
            "B\nCZ\nD\n\n",
            1,
        ),
        (
            3,
            5,
            20,
            "A\r\nB\r\nC\r\nD\x1b[2;2H",
            "\x1b[?1049halt",
            "\x1b[?1049l",
            "B\nCZ\nD\n\n",
            1,
        ),
    ] {
        let term = TerminalEngine::new(5, rows, history);
        term.feed_bytes(format!("{text}{save}").as_bytes());
        term.resize(5, height);
        term.feed_bytes(format!("{restore}Z").as_bytes());
        let actual = term.visible_screen_text();
        let offset = term.inner.lock().term.grid().history_size();
        let mut search = SearchState {
            query: "Z".into(),
            ..Default::default()
        };
        term.search(&mut search);
        if actual != expected || offset != base || search.match_count() != 1 {
            failures.push(format!("{text:?}{save:?} {height} expected {expected:?} history {base}, got {actual:?} history {offset}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
