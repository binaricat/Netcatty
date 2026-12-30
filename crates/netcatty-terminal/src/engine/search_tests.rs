use super::Step;
use crate::engine::{SearchState, TerminalEngine};
#[test]
fn soft_wrapped_wide_and_combining_matches_select_the_original_text() {
    let engine = TerminalEngine::new(8, 6, 100);
    engine.feed_bytes("1234567界e\u{301}YZ\r\nNEXT".as_bytes());
    let mut state = SearchState {
        query: "7界e\u{301}y".into(),
        ..Default::default()
    };
    engine.search(&mut state);
    assert_eq!(state.matches.len(), 1);
    let found = &state.matches[0];
    assert_eq!(
        (found.line, found.col_start, found.end_line, found.col_end),
        (0, 6, 1, 4)
    );
    engine.scroll_to_match(found);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("7界e\u{301}Y"));
    state.query = "ZNEXT".into();
    engine.search(&mut state);
    assert!(state.matches.is_empty());
    state.query = "界".into();
    engine.search(&mut state);
    assert_eq!(
        (state.matches[0].col_start, state.matches[0].col_end),
        (0, 2)
    );
}
#[test]
fn locate_history_across_soft_wrap_and_reflow_without_joining_hard_lines() {
    let engine = TerminalEngine::new(8, 3, 100);
    engine.feed_bytes(b"1\r\n2\r\n1234567abc\r\n3\r\n4\r\n5");
    let mut state = SearchState {
        query: "7abc".into(),
        ..Default::default()
    };
    engine.scroll_display(100);
    assert_eq!(engine.scroll_position().0, 4);
    engine.find(&mut state, Step::Query);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("7abc"));
    // xterm anchors on the start row. Finding a visible start does not
    // disturb the reading position, even if the end is below the viewport.
    assert_eq!(engine.scroll_position().0, 4);
    engine.scroll_to_bottom();
    engine.find(&mut state, Step::Next);
    assert_eq!(engine.scroll_position().0, 3);
    engine.resize(12, 3);
    engine.find(&mut state, Step::Next);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("7abc"));
    assert_eq!(state.matches[0].line, state.matches[0].end_line);
    state.query = "abc3".into();
    engine.find(&mut state, Step::Query);
    assert!(state.matches.is_empty());
    assert!(!engine.has_selection());
}

#[test]
fn changing_options_reselects_or_clears_including_invalid_and_zero_width_patterns() {
    let engine = TerminalEngine::new(30, 3, 20);
    engine.feed_bytes("Foo FOO foo_4 FOO.\r\n猫4 猫".as_bytes());
    let mut state = SearchState {
        query: "foo".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 4);
    state.case_sensitive = true;
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 1);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("foo"));
    state.whole_word = true;
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 0);
    assert!(!engine.has_selection());
    state.regex = true;
    state.query = r"FO+|猫".into();
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 3);
    engine.find(&mut state, Step::Previous);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("猫"));
    state.query = "[".into();
    engine.find(&mut state, Step::Query);
    assert!(state.regex_error.is_some());
    assert!(state.matches.is_empty());
    assert!(!engine.has_selection());
    state.query = "^".into();
    engine.find(&mut state, Step::Query);
    assert!(state.regex_error.is_none());
    assert!(state.matches.is_empty());
}

#[test]
fn streaming_refresh_keeps_viewport_and_manual_selection_and_uses_latest_match() {
    use alacritty_terminal::index::Side;
    use alacritty_terminal::selection::SelectionType;
    let engine = TerminalEngine::new(24, 3, 20);
    let mut state = SearchState {
        query: "ok".into(),
        ..Default::default()
    };
    engine.feed_bytes(b"here\r\n2\r\n3\r\n4");
    engine.find(&mut state, Step::Query);
    engine.feed_bytes(b"\r\nOK\r\nOk");
    engine.scroll_display(100);
    let before = engine.scroll_position();
    engine.find(&mut state, Step::Refresh);
    assert_eq!(engine.scroll_position(), before);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("Ok"));
    engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
    engine.update_selection(3, 0, Side::Right);
    engine.feed_bytes(b" OK");
    engine.find(&mut state, Step::Refresh);
    assert_eq!(state.match_count(), 3);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("here"));
    engine.find(&mut state, Step::Next);
    assert_eq!(state.active_index, 0);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("OK"));
    engine.feed_bytes(b" ok");
    engine.find(&mut state, Step::Previous);
    assert_eq!(state.active_index, 3);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("ok"));
}

#[test]
fn overlap_navigation_and_manual_selection_keep_the_disjoint_decoration_count() {
    use alacritty_terminal::{index::Side, selection::SelectionType};
    let engine = TerminalEngine::new(32, 5, 8);
    engine.feed_bytes(b"ababa aba");
    let mut state = SearchState {
        query: "aba".into(),
        ..Default::default()
    };
    for (step, column) in [
        (Step::Query, 0),
        (Step::Next, 6),
        (Step::Previous, 2),
        (Step::Next, 6),
        (Step::Next, 0),
    ] {
        engine.find(&mut state, step);
        assert_eq!(state.active_match().unwrap().col_start, column);
        assert_eq!(engine.copy_selection(true).as_deref(), Some("aba"));
        assert_eq!(state.match_count(), 2);
        assert_eq!(
            state
                .painted_matches()
                .iter()
                .map(|m| m.col_start)
                .collect::<Vec<_>>(),
            [0, 6]
        );
    }
    assert_eq!(state.next_match().unwrap().col_start, 6);
    assert_eq!(state.prev_match().unwrap().col_start, 2);
    engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
    engine.update_selection(1, 0, Side::Right);
    engine.find(&mut state, Step::Next);
    assert_eq!(state.active_match().unwrap().col_start, 2);
    state.reset();
    assert!(state.painted_matches().is_empty());
    assert_eq!(state.match_count(), 0);
}

#[test]
fn search_highlight_limit_does_not_limit_navigation_or_clear_the_active_selection() {
    let engine = TerminalEngine::new(80, 20, 100);
    engine.feed_bytes("x ".repeat(1041).as_bytes());
    let mut state = SearchState {
        query: "x".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 1041);
    assert_eq!(state.painted_matches().len(), 1000);
    engine.find(&mut state, Step::Previous);
    assert_eq!(state.active_index, 1040);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("x"));
    engine.find(&mut state, Step::Next);
    assert_eq!(state.active_index, 0);
}

#[test]
fn lowercase_literal_positions_survive_unicode_expansion_and_final_sigma() {
    let engine = TerminalEngine::new(32, 5, 8);
    engine.feed_bytes("İ ΟΣ oſ OS".as_bytes());
    let mut state = SearchState {
        query: "ΟΣ".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 1);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("ΟΣ"));
    state.query = "os".into();
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 1);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("OS"));
}

#[test]
fn search_follows_printed_cells_and_tab_stops_like_raw_selection() {
    let engine = TerminalEngine::new(32, 5, 20);
    engine.feed_bytes(b"a\tZ\r\nb\t\r\nend   \r\nx  y");
    let mut state = SearchState::default();
    for (query, row, logical) in [
        ("a       Z", Some(0), Some("a       Z")),
        ("a\tZ", None, None),
        ("b ", None, None),
        ("end   ", Some(2), Some("end")),
        ("end    ", None, None),
        ("x  y", Some(3), Some("x  y")),
    ] {
        state.query = query.into();
        engine.find(&mut state, Step::Query);
        assert_eq!(state.match_count(), usize::from(row.is_some()), "{query:?}");
        assert_eq!(state.active_match().map(|m| m.line), row);
        assert_eq!(engine.copy_selection(false).as_deref(), row.map(|_| query));
        assert_eq!(engine.copy_selection(true).as_deref(), logical);
    }
}

#[test]
fn selection_columns_crossing_wide_combining_and_soft_wrapped_cells() {
    use alacritty_terminal::{index::Side, selection::SelectionType};
    let grid = TerminalEngine::new(8, 5, 20);
    grid.feed_bytes("012345\r\n界e\u{301}Z  \r\nabc界!".as_bytes());
    let check = |engine: &TerminalEngine, expected: &str| {
        for normalize in [false, true] {
            assert_eq!(
                engine
                    .copy_selection(normalize)
                    .unwrap()
                    .replace("\r\n", "\n"),
                expected
            );
        }
    };
    for reverse in [false, true] {
        let mut start = (1, 0, Side::Left);
        let mut end = (3, 2, Side::Right);
        if reverse {
            std::mem::swap(&mut start, &mut end);
        }
        grid.start_selection(SelectionType::Block, start.0, start.1, start.2);
        grid.update_selection(end.0, end.1, end.2);
        assert_eq!(
            grid.snapshot(false).selection_ranges,
            [(0, 1..4), (1, 1..4), (2, 1..4)]
        );
        check(&grid, "123\n e\u{301}Z\nbc界");
    }
    grid.start_selection(SelectionType::Block, 0, 0, Side::Left);
    grid.update_selection(0, 2, Side::Right);
    check(&grid, "0\n界\na");

    let wrapped = TerminalEngine::new(8, 5, 20);
    wrapped.feed_bytes("1234567界e\u{301}Z".as_bytes());
    let mut state = SearchState {
        query: "7界e\u{301}Z".into(),
        ..Default::default()
    };
    wrapped.find(&mut state, Step::Query);
    check(&wrapped, &state.query);
    wrapped.start_selection(SelectionType::Block, 0, 0, Side::Left);
    wrapped.update_selection(2, 1, Side::Right);
    check(&wrapped, "123\n界e\u{301}");
}

#[test]
fn refresh_retargets_search_selection_after_progress_rewrites_and_clears_stale_text() {
    let engine = TerminalEngine::new(32, 4, 8);
    let mut state = SearchState {
        query: "abc".into(),
        ..Default::default()
    };
    engine.feed_bytes(b"Abc 012");
    engine.find(&mut state, Step::Query);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("Abc"));
    engine.feed_bytes(b"\r50%   ABC");
    engine.find(&mut state, Step::Refresh);
    assert_eq!(state.match_count(), 1);
    assert_eq!(state.active_match().unwrap().col_start, 6);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("ABC"));
    // A second rewrite can end at exactly the same cursor position.
    engine.feed_bytes(b"\r80%  aBc!");
    engine.find(&mut state, Step::Refresh);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("aBc"));
    engine.feed_bytes(b"\r100% done!");
    engine.find(&mut state, Step::Refresh);
    assert_eq!(state.match_count(), 0);
    assert!(engine.copy_selection(true).is_none());
}

#[test]
fn search_refresh_expands_across_wraps_but_stops_at_a_hard_line_break() {
    for (divider, expected, following) in [("", "aBc", "abc"), ("\r\n", "Abc", "aBc")] {
        let engine = TerminalEngine::new(8, 6, 100);
        let mut state = SearchState {
            query: "abc".into(),
            ..Default::default()
        };
        engine.feed_bytes(format!("Abc\r\nABC-----{divider}aBc\r\nabc").as_bytes());
        engine.find(&mut state, Step::Query);
        engine.find(&mut state, Step::Next);
        assert_eq!(engine.copy_selection(true).as_deref(), Some("ABC"));
        engine.feed_bytes(b"\x1b[2;1H50%");
        engine.find(&mut state, Step::Refresh);
        assert_eq!(engine.copy_selection(true).as_deref(), Some(expected));
        engine.find(&mut state, Step::Next);
        assert_eq!(engine.copy_selection(true).as_deref(), Some(following));
    }
}

#[test]
fn search_centers_offscreen_start_and_selects_all_rows_of_a_literal() {
    let engine = TerminalEngine::new(8, 3, 100);
    engine.feed_bytes(b"1\r\n2\r\n1234567a[.*]1234=>END\r\n3\r\n4\r\n5");
    let mut state = SearchState {
        query: "a[.*]1234=>end".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    assert_eq!(state.match_count(), 1);
    assert_eq!(engine.scroll_position().0, 4);
    for normalize in [true, false] {
        assert_eq!(
            engine.copy_selection(normalize).as_deref(),
            Some("a[.*]1234=>END")
        );
    }
}

#[test]
fn search_shift_click_keeps_match_span_until_pointer_reaches_continuation_row() {
    use alacritty_terminal::index::Side;
    let engine = TerminalEngine::new(24, 8, 100);
    engine.feed_bytes(
        b"first line\r\nabc target xyz\r\nnext line wraps across the terminal grid\r\nlast line",
    );
    let mut state = SearchState {
        query: "target".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    assert!(engine.manual_selection_range().is_none());
    for (col, expected) in [
        (6, "target"),
        (1, "bc target"),
        (12, "target x"),
        (3, " target"),
    ] {
        assert!(engine.extend_selection(col, 1, Side::Left));
        assert_eq!(engine.manual_selection_range().is_some(), col != 6);
        assert_eq!(engine.copy_selection(true).as_deref(), Some(expected));
    }
    engine.update_selection(12, 1, Side::Left);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("target x"));
    state.query = "wraps across the".into();
    engine.find(&mut state, Step::Query);
    assert!(engine.manual_selection_range().is_none());
    for (col, row, expected) in [
        (7, 2, "ne wraps across the"),
        (15, 2, "wraps across the"),
        (1, 3, "wraps across th"),
        (15, 2, "wraps across the"),
    ] {
        assert!(engine.extend_selection(col, row, Side::Left));
        assert_eq!(engine.copy_selection(true).as_deref(), Some(expected));
    }
}

#[test]
fn search_shift_click_ignores_invalid_external_matches_without_replacing_the_anchor() {
    use crate::engine::SearchMatch;
    use alacritty_terminal::index::Side;
    let engine = TerminalEngine::new(12, 4, 100);
    engine.feed_bytes(b"abc target");
    let mut state = SearchState {
        query: "target".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    for (line, col_start, end_line, col_end) in [
        (1, 0, 0, 2),
        (0, 8, 0, 3),
        (0, 8, 0, 8),
        (0, 0, 1, 0),
        (0, 12, 1, 2),
        (0, 0, 0, 13),
        (i32::MAX, 0, i32::MIN, usize::MAX),
        (i32::MIN, 0, i32::MAX, usize::MAX),
    ] {
        engine.scroll_to_match(&SearchMatch {
            line,
            col_start,
            end_line,
            col_end,
        });
        assert_eq!(engine.copy_selection(true).as_deref(), Some("target"));
    }
    assert!(engine.extend_selection(1, 0, Side::Left));
    assert_eq!(engine.copy_selection(true).as_deref(), Some("bc target"));
}

#[test]
fn search_alt_screen_clipped_url_replaces_stale_selection_and_recovers_on_widen() {
    for uri in [
        "https://abc.test/full-path",
        "https://abc.test/❤️abc",
        "https://abc.test/界abc",
        "https://abc.test/🇨🇳abc",
    ] {
        let engine = TerminalEngine::new(32, 4, 20);
        engine.feed_bytes(format!("\x1b[?1049h\x1b[H{uri}\r\nold").as_bytes());
        for width in [32, 18, 12, 32] {
            engine.resize(width, 4);
            engine.feed_bytes(b"\x1b[0m");
            assert_eq!(engine.url_at(1, 0).as_deref(), Some(uri));
            let mut state = SearchState {
                query: "old".into(),
                ..Default::default()
            };
            engine.find(&mut state, Step::Query);
            assert_eq!(engine.copy_selection(false).as_deref(), Some("old"));
            state.query = uri.to_owned();
            engine.find(&mut state, Step::Query);
            assert_eq!(state.match_count(), 1, "{width} {uri:?}");
            for normalize in [false, true] {
                assert_eq!(
                    engine.copy_selection(normalize).as_deref(),
                    Some(uri),
                    "{width} {uri:?}"
                );
            }
        }
    }
}

#[test]
fn search_alt_screen_hidden_hits_navigate_without_copying_neighbor_rows() {
    use alacritty_terminal::{index::Side, selection::SelectionType};
    let engine = TerminalEngine::new(32, 4, 20);
    engine.feed_bytes(b"\x1b[?1049h\x1b[H012345678901abc abc\r\nnever copy this");
    let mut state = SearchState {
        query: "abc".into(),
        ..Default::default()
    };
    engine.find(&mut state, Step::Query);
    engine.resize(8, 4);
    assert_eq!(engine.copy_selection(false).as_deref(), Some("abc"));
    for (step, col) in [(Step::Next, 16), (Step::Next, 12), (Step::Previous, 16)] {
        engine.find(&mut state, step);
        assert_eq!(state.active_match().unwrap().col_start, col);
        assert!(engine.has_selection());
        assert_eq!(engine.copy_selection(true).as_deref(), Some("abc"));
    }
    engine.resize(32, 4);
    assert_eq!(engine.copy_selection(false).as_deref(), Some("abc"));
    engine.resize(8, 4);
    engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
    engine.update_selection(7, 0, Side::Right);
    assert_eq!(engine.copy_selection(true).as_deref(), Some("01234567"));
}
