use super::*;

#[cfg(feature = "ui-tests")]
#[test]
fn reconnect_sends_the_retained_grid_to_the_new_sink() {
    use crate::RecordingByteSink;
    use gpui_kit::{AppContext, TestAppContext};

    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        let initial = RecordingByteSink::new();
        let session = cx.new(|cx| TerminalSessionEntity::new(
            "local", "Local", "localhost", "local", initial.clone(), None, None,
            TerminalConfig::default(), cx,
        ));
        let replacement = RecordingByteSink::new();
        session.update(cx, |session, cx| {
            session.resize_grid(149, 41, cx);
            session.replace_sink(replacement.clone());
            assert_eq!(session.engine.dimensions(), (149, 41));
            session.resize_grid(149, 41, cx);
        });
        assert_eq!(&*initial.resizes.lock(), &[(149, 41)]);
        assert_eq!(&*replacement.resizes.lock(), &[(149, 41)]);
    });
}

#[cfg(feature = "ui-tests")]
#[test]
fn reconnect_clears_toolbar_stats_before_the_new_first_sample() {
    use crate::RecordingByteSink;
    use gpui_kit::{AppContext, TestAppContext};

    let app = TestAppContext::single();
    app.update(|cx| {
        gpui_kit::init(cx);
        let session = cx.new(|cx| TerminalSessionEntity::new(
            "same", "B", "B", "ssh", RecordingByteSink::new(), None, None,
            TerminalConfig::default(), cx,
        ));
        session.update(cx, |s, cx| {
            let sample = |cpu_percent| TerminalByteEvent::Stats(ServerStats {
                cpu_percent,
                ..Default::default()
            });
            s.apply_backend_event(sample(46.0), cx);
            assert_eq!(s.stats.as_ref().unwrap().cpu_percent, 46.0);
            s.replace_sink(RecordingByteSink::new());
            assert!(s.stats.is_none());
            s.set_status(SessionStatus::Reconnecting, cx);
            s.set_status(SessionStatus::Connected, cx);
            assert!(s.stats.is_none());
            s.apply_backend_event(sample(17.0), cx);
            assert_eq!(s.stats.as_ref().unwrap().cpu_percent, 17.0);
        });
    });
}

#[cfg(test)]
mod timestamp_gutter_tests {
    use super::*;

    fn stamped_rows(engine: &TerminalEngine) -> Vec<usize> {
        engine.snapshot(true).visible_rows.iter().enumerate()
            .filter_map(|(row, cells)| cells.timestamp.is_some().then_some(row))
            .collect()
    }

    #[test]
    fn reconnect_after_fullscreen_restores_history_and_releases_input_modes() {
        let engine = TerminalEngine::new(24, 6, 15);
        engine.feed_bytes(b"previous connection\r\nold prompt\x1b[?1049hfullscreen\x1b[?1h\x1b[?1003h\x1b[?1004h\x1b[?1006h\x1b[?2004h\x1b[?25l\x1b[>3u");
        assert!(engine.snapshot(false).alt_screen);
        assert!(engine.mode().contains(TermMode::FOCUS_IN_OUT));
        engine.prepare_reconnect();
        assert!(!engine.mode().contains(TermMode::FOCUS_IN_OUT));
        let fresh = engine.snapshot(false);
        assert!(!fresh.alt_screen && !fresh.mouse_mode && !fresh.sgr_mouse && !fresh.app_cursor && !fresh.bracketed_paste);
        assert!(fresh.cursor_visible);
        assert_eq!((fresh.cursor_row, fresh.cursor_col), (0, 0));
        assert_eq!(fresh.history_size, 2);
        engine.feed_bytes(b"new connection");
        let screen = engine.screen_snapshot_text(30);
        assert_eq!(screen, "previous connection\nold prompt\nnew connection");
    }

    #[test]
    fn timestamp_gutter_dates_first_text_not_the_preceding_newline() {
        let engine = TerminalEngine::new(40, 6, 20);
        engine.feed_bytes(b"start\r\n");
        assert!(!engine.inner.lock().line_timestamps.contains_key(&1));
        engine.feed_bytes(b"first");
        let first = engine.inner.lock().line_timestamps[&1];
        engine.feed_bytes(b" rest\r\n\r\nsecond");
        assert_eq!(engine.inner.lock().line_timestamps[&1], first);
        assert_eq!(stamped_rows(&engine), [0, 1, 2, 3]);
    }

    #[test]
    fn timestamp_gutter_clears_erased_tail_and_keeps_internal_blank_rows() {
        let engine = TerminalEngine::new(40, 6, 20);
        engine.feed_bytes(b"a\r\nb\r");
        assert_eq!(stamped_rows(&engine), [0, 1]);
        engine.feed_bytes(b"\x1b[");
        engine.feed_bytes(b"K");
        assert_eq!(stamped_rows(&engine), [0]);
        engine.feed_bytes(b"\r\nc\r\n");
        assert_eq!(stamped_rows(&engine), [0, 1, 2]);
        engine.feed_bytes(b"\x1b[H");
        assert_eq!(stamped_rows(&engine), [0, 1, 2]);
        engine.feed_bytes(b"\x1b[2J");
        assert!(stamped_rows(&engine).is_empty());
    }

    #[test]
    fn timestamp_gutter_discards_lines_that_have_scrolled_out_of_history() {
        let engine = TerminalEngine::new(40, 4, 10);
        for _ in 0..4 {
            engine.feed_bytes(&b"row\r\n".repeat(64));
            let state = engine.inner.lock();
            assert!(state.line_timestamps.len() <= 14);
        }
        engine.scroll_display(10);
        assert_eq!(stamped_rows(&engine), [0, 1, 2, 3]);
        engine.clear_scrollback();
        assert!(engine.inner.lock().line_timestamps.len() <= 4);
        assert_eq!(stamped_rows(&engine), [0, 1, 2]);
    }

    #[test]
    fn dmesg_burst_keeps_timestamps_under_output_pressure() {
        let engine = TerminalEngine::new(80, 24, 8_000);
        let chunk = b"[12345.678901] device: diagnostic output from kernel\r\n".repeat(2_000);
        assert!(chunk.len() >= output_pressure::TIMESTAMP_SKIP_RATE_BYTES);
        for _ in 0..3 {
            engine.feed_bytes(&chunk);
            assert!(engine.should_skip_line_timestamps());
            // A trailing newline leaves only the fresh, empty cursor row undated.
            assert_eq!(stamped_rows(&engine), (0..23).collect::<Vec<_>>());
        }
        engine.feed_bytes(b"[12345.678902] device: final diagnostic line");
        // Tail, middle and first viewport of a multi-chunk burst all retain stamps.
        for scroll in [0, 3_000, 8_000] {
            engine.scroll_display(scroll);
            assert_eq!(stamped_rows(&engine), (0..24).collect::<Vec<_>>());
        }
    }

    #[test]
    fn timestamp_gutter_follows_ssh_output_before_first_layout() {
        let engine = TerminalEngine::new(100, 24, 6000);
        engine.feed_bytes(&b"kernel log\r\n".repeat(5200));
        engine.feed_bytes(b"lab $ ");
        assert!(engine.resize(90, 46));
        assert_eq!(stamped_rows(&engine).len(), 46);
        assert!(engine.resize(90, 17));
        engine.scroll_display(10);
        assert_eq!(stamped_rows(&engine).len(), 17);
    }

    #[test]
    fn same_second_burst_preserves_every_line_within_run_cap() {
        let mut ts = super::osc_and_snapshot::LineTimestamps::new();
        ts.insert_range_if_absent(0, 5_999, 1_700_000_000);
        ts.insert_range_if_absent(6_000, 9_999, 1_700_000_000);
        assert_eq!(ts.len(), 1);
        assert!(ts.len() <= super::osc_and_snapshot::MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES);
        for line in 0..10_000 {
            assert_eq!(ts.get(line), Some(1_700_000_000), "line {line}");
        }
        assert_eq!(ts.get(-1), None);
        assert_eq!(ts.get(10_000), None);
    }

    #[test]
    fn timestamp_ranges_fill_gaps_without_overwriting_existing_lines() {
        let mut ts = super::osc_and_snapshot::LineTimestamps::new();
        ts.insert_range_if_absent(10, 19, 100);
        ts.insert_range_if_absent(30, 39, 200);
        ts.insert_range_if_absent(5, 34, 300);
        ts.insert_range_if_absent(15, 44, 400);
        ts.insert_range_if_absent(0, 4, 300);
        ts.insert_range_if_absent(12, 16, 500);
        ts.insert_range_if_absent(20, 20, 500);
        ts.insert_range_if_absent(50, 49, 500);
        assert_eq!(ts.0.iter().copied().collect::<Vec<_>>(), [
            (0, 9, 300), (10, 19, 100), (20, 29, 300), (30, 39, 200), (40, 44, 400),
        ]);
        assert_eq!(ts.keys().collect::<Vec<_>>(), (0..45).collect::<Vec<_>>());
        assert_eq!(ts.get(45), None);
        // Replacing one line splits a run, and restoring it merges both neighbors.
        ts.insert(15, 600);
        assert_eq!((ts.get(14), ts.get(15), ts.get(16)), (Some(100), Some(600), Some(100)));
        ts.insert(15, 100);
        assert_eq!(ts.len(), 5);
    }

    #[test]
    fn timestamp_pruning_and_splitting_clip_runs_in_the_middle() {
        let mut ts = super::osc_and_snapshot::LineTimestamps::new();
        ts.insert_range_if_absent(0, 19, 100);
        ts.prune_before(5);
        assert_eq!(ts.get(4), None);
        assert_eq!(ts.get(5), Some(100));
        assert_eq!(ts.split_off(10), (10..20).map(|line| (line, 100)).collect::<Vec<_>>());
        assert_eq!(ts.keys().collect::<Vec<_>>(), (5..10).collect::<Vec<_>>());
        assert_eq!(ts.get(10), None);
        ts.rebase_after_resize(3, 9, 11);
        assert_eq!(ts.keys().collect::<Vec<_>>(), [9, 10, 11]);
        assert_eq!(ts[&10], 100);
        ts.retain_from(10);
        assert_eq!(ts.keys().collect::<Vec<_>>(), [10, 11]);
        assert!(ts.split_off(12).is_empty());
        assert_eq!(ts.split_off(10), [(10, 100), (11, 100)]);
        assert_eq!(ts.len(), 0);
    }

    #[test]
    fn line_timestamps_merge_per_second_within_4096_cap_and_survive_resize() {
        let mut ts = super::osc_and_snapshot::LineTimestamps::new();
        // Write 6,000 lines across 5 distinct seconds (1,200 lines per second).
        for line in 0..6_000i64 {
            let sec = 1_700_000_000 + (line / 1_200);
            ts.insert_if_absent(line, sec);
        }
        assert!(
            ts.len() <= super::osc_and_snapshot::MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES,
            "LineTimestamps must remain bounded by 4096 entries, got {}",
            ts.len()
        );
        // Every line remains covered, including the interiors of each second.
        assert_eq!(ts.get(0), Some(1_700_000_000));
        assert_eq!(ts.get(600), Some(1_700_000_000));
        assert_eq!(ts.get(1_200), Some(1_700_000_001));
        assert_eq!(ts.get(3_000), Some(1_700_000_002));
        assert_eq!(ts.get(5_999), Some(1_700_000_004));

        // Even with 5,000 distinct seconds, cap holds strictly <= 4096 (retaining newest).
        let mut distinct = super::osc_and_snapshot::LineTimestamps::new();
        for line in 0..5_000i64 {
            distinct.insert_if_absent(line, 1_700_000_000 + line);
        }
        assert_eq!(
            distinct.len(),
            super::osc_and_snapshot::MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES
        );
        assert_eq!(distinct.get(903), None);
        assert_eq!(distinct.get(904), Some(1_700_000_904));
        assert_eq!(distinct.get(4_999), Some(1_700_004_999));
        distinct.insert_range_if_absent(-10, 4_999, 100);
        assert_eq!(distinct.len(), super::osc_and_snapshot::MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES);
        assert_eq!(distinct.get(903), None);
        assert_eq!(distinct.get(904), Some(1_700_000_904));

        // Terminal width resize rebases timestamps cleanly without panicking or leaking out-of-range indices.
        let engine = TerminalEngine::new(40, 6, 100);
        engine.feed_bytes(b"short line\r\n");
        engine.feed_bytes(b"this is a long line that wraps when narrowed to 20 columns\r\n");
        engine.feed_bytes(b"prompt$ ");
        assert!(engine.resize(20, 6));
        let state = engine.inner.lock();
        let max_valid = state.total_scrolled_lines + state.term.grid().screen_lines() as i64;
        assert!(state.line_timestamps.keys().all(|l| l >= 0 && l <= max_valid));
        assert!(state.line_timestamps.len() >= 1);
    }
}

#[cfg(test)]
mod catty_screen_context_tests {
    use super::*;

    #[test]
    fn preserves_physical_rows_scroll_position_and_alternate_screen() {
        let engine=TerminalEngine::new(20,4,512);
        let text=(0..310).map(|i|format!("row-{i}\r\n")).collect::<String>();
        engine.feed_bytes(text.as_bytes());
        let head=engine.read_screen_context("head",0,9999);
        assert_eq!(head.returned_lines,300);
        assert_eq!(head.content.lines().next(),Some("row-0"));
        assert!(head.has_more_after && !head.has_more_before);
        let tail=engine.read_screen_context("tail",0,2);
        assert_eq!(tail.content,"row-309\n");
        engine.scroll_display(3);
        let view=engine.read_screen_context("viewport",0,2);
        assert_eq!(view.content,"row-306\nrow-307");
        assert!(view.has_more_before && view.has_more_after);
        let last=engine.read_screen_context("lines",usize::MAX,2);
        assert_eq!(last.returned_lines,1);
        assert_eq!(last.content,"");
        engine.feed_bytes(b"\x1b[?1049h\x1b[H");
        engine.feed_bytes("X\u{301}界".as_bytes());
        let alt=engine.read_screen_context("head",0,2);
        assert!(alt.alternate_screen);
        assert_eq!(alt.content,"X\u{301}界\n");
        assert_eq!(alt.total_lines,4);
    }
}

#[cfg(test)]
mod compose_history_clear_tests {
    use super::ComposeState;

    #[test]
    fn clearing_history_restores_the_live_draft_and_ignores_old_writes() {
        let mut compose = ComposeState::default();
        compose.push_history("first command".into());
        let old = compose.start_send();
        compose.edit_draft("unfinished draft".into());
        compose.history_prev();
        assert_eq!(compose.draft, "first command");
        compose.clear_history();
        assert_eq!(compose.draft, "unfinished draft");
        assert!(!compose.accepts_history_receipt(old));
        compose.finish_send(old, Some("late result".into()));
        assert!(compose.history.is_empty());
        compose.history_next();
        assert_eq!(compose.draft, "unfinished draft");
        let next = compose.start_send();
        compose.finish_send(next, Some("after clear".into()));
        assert_eq!(compose.history, ["after clear"]);
    }
}

#[cfg(test)]
mod ready_chunk_and_prompt_sensitivity_tests {
    use super::TerminalEngine;

    #[test]
    fn ready_chunk_split_across_newline_does_not_false_mask_subsequent_input() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(b"Ready:");
        assert!(engine.is_sensitive_input());
        engine.feed_bytes(b"\r\nnext output\r\n");
        assert!(
            !engine.is_sensitive_input(),
            "split Ready: + CRLF must release tentative heuristic latch once line moves on"
        );
    }

    #[test]
    fn password_challenge_split_across_newline_stays_masked_until_enter_or_prompt() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(b"Password:");
        assert!(engine.is_sensitive_input());
        engine.feed_bytes(b"\r\n");
        assert!(
            engine.is_sensitive_input(),
            "explicit Password: challenge must stay latched across CRLF"
        );
        engine.feed_bytes(b"user@host:~$ ");
        assert!(!engine.is_sensitive_input());
    }

    #[test]
    fn trusted_ordinary_prompt_username_does_not_latch_sensitive() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(b"Username: ");
        assert!(
            !engine.is_sensitive_input(),
            "ordinary Username: prompt must not latch sensitive input"
        );
    }
}

#[test]
fn cursor_is_visible_while_scrolled_only_if_its_row_remains_on_screen() {
    let engine = TerminalEngine::new(40, 5, 32);
    engine.feed_bytes(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\x1b[2;3H\x1b[4 q");
    engine.scroll_display(2);
    let in_view = engine.snapshot(false);
    assert_eq!((in_view.cursor_col, in_view.cursor_row), (2, 3));
    assert!(in_view.cursor_visible);
    assert_eq!(in_view.cursor_shape, CursorShape::Underline);
    engine.feed_bytes(b"\x1b[?25l");
    assert!(!engine.snapshot(false).cursor_visible);
    engine.feed_bytes(b"\x1b[?25h");
    engine.scroll_display(2);
    assert!(!engine.snapshot(false).cursor_visible);
    engine.scroll_to_bottom();
    assert!(engine.snapshot(false).cursor_visible);
    engine.set_user_cursor_preference(CursorShape::Bar, false);
    assert_eq!(engine.snapshot(false).cursor_shape, CursorShape::Bar);
}

mod erase_in_display {
    use super::*;

    fn fixture(preserve: bool) -> TerminalEngine {
        let engine = TerminalEngine::new(30, 3, 30);
        engine.inner.lock().screen_switch.preserve_scrollback_on_clear = preserve;
        engine.feed_bytes(b"history\r\nfirst\r\nsecond\r\nlast");
        engine
    }

    #[test]
    fn erase_below_respects_pending_wrap_but_not_an_explicit_last_column() {
        for alt in ["", "\x1b[?1049h"] {
            for preserve in [false, true] {
                for erase in ["\x1b[J", "\x1b[0J"] {
                    for text in ["ABCDE", "abc界", "e\u{301}xyza", "ABCD ", "abcde\x1b[1;5H"] {
                        let pending = !text.contains('\x1b');
                        let first = if pending { text } else { "abcd" };
                        let setup = format!(
                            "prior\r\nfoo\r\nbar\r\nbaz{alt}\x1b[H\x1b[2;1Hbelow\x1b[3;1Hthird\x1b[H{text}"
                        );
                        for size in [1, setup.len()] {
                            let engine = TerminalEngine::new(5, 3, 20);
                            engine
                                .inner
                                .lock()
                                .screen_switch
                                .preserve_scrollback_on_clear = preserve;
                            for bytes in setup
                                .as_bytes()
                                .chunks(size)
                                .chain(erase.as_bytes().chunks(size))
                            {
                                engine.feed_bytes(bytes);
                            }
                            assert_eq!(
                                engine.visible_screen_text(),
                                format!("{first}\n\n"),
                                "{setup:?}"
                            );
                            assert_eq!(
                                engine.snapshot(false).history_size,
                                usize::from(alt.is_empty())
                            );
                            assert_eq!(
                                engine.inner.lock().term.grid().cursor.input_needs_wrap,
                                pending
                            );
                            engine.feed_bytes(b"X");
                            let expected = if pending {
                                format!("{first}\nX\n")
                            } else {
                                "abcdX\n\n".into()
                            };
                            assert_eq!(engine.visible_screen_text(), expected);
                            let inner = engine.inner.lock();
                            assert_eq!(
                                inner.term.grid()[Line(0)][Column(4)]
                                    .flags
                                    .contains(CellFlags::WRAPLINE),
                                pending
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn erase_below_at_pending_bottom_margin_waits_for_print_before_scrolling() {
        let engine = TerminalEngine::new(5, 3, 20);
        engine.feed_bytes(b"first\r\nmid\r\nABCDE\x1b[J");
        assert_eq!(engine.visible_screen_text(), "first\nmid\nABCDE");
        assert_eq!(engine.snapshot(false).history_size, 0);
        engine.feed_bytes(b"X");
        assert_eq!(engine.visible_screen_text(), "mid\nABCDE\nX");
        assert_eq!(engine.snapshot(false).history_size, 1);
    }

    #[test]
    fn erase_below_detaches_old_wrap_until_the_next_print() {
        let engine = TerminalEngine::new(5, 3, 20);
        engine.feed_bytes(b"12345wrapped\x1b[HABCDE");
        let wrapped = || {
            engine.inner.lock().term.grid()[Line(0)][Column(4)]
                .flags
                .contains(CellFlags::WRAPLINE)
        };
        assert!(wrapped());
        engine.feed_bytes(b"\x1b[0J");
        assert_eq!(engine.visible_screen_text(), "ABCDE\n\n");
        assert!(!wrapped());
        engine.feed_bytes(b"X");
        assert!(wrapped());
    }

    #[test]
    fn shell_clear_uses_policy_for_split_full_erases_and_ed3() {
        for sequence in [b"\x1b[2J".as_slice(), b"\x1b[H\x1b[J", b"\x1b[H\x1b[0J"] {
            for preserve in [false, true] {
                let engine = fixture(preserve);
                for byte in sequence {
                    engine.feed_bytes(&[*byte]);
                }
                assert_eq!(engine.inner.lock().term.grid().history_size(), if preserve { 4 } else { 0 });
                engine.feed_bytes(b"\x1b[3");
                engine.feed_bytes(b"J\x1b[Hshell");
                assert_eq!(engine.screen_snapshot_text(30), if preserve {
                    "history\nfirst\nsecond\nlast\nshell"
                } else { "shell" });
            }
        }
    }

    #[test]
    fn shell_clear_preserves_partial_erases_and_tui_redraw_semantics() {
        for preserve in [false, true] {
            let engine = fixture(preserve);
            engine.feed_bytes(b"\x1b[2;1H\x1b[J");
            assert_eq!(engine.screen_snapshot_text(30), "history\nfirst");
            engine.feed_bytes(b"\x1b[?1049h\x1b[Hfullscreen\x1b[2J\x1b[3J\x1b[?1049l");
            assert_eq!(engine.screen_snapshot_text(30), "history\nfirst");
            engine.feed_bytes(b"\x1b[?2026h\x1b[H\x1b[2J");
            engine.feed_bytes(b"frame\x1b[?2026l");
            assert_eq!(engine.screen_snapshot_text(30), "history\nframe");
            engine.feed_bytes(b"\x1b[H\x1b[Jafter");
            assert_eq!(engine.screen_snapshot_text(30), if preserve { "history\nframe\nafter" } else { "after" });
        }
    }

    #[cfg(feature="ui-tests")]
    #[test]
    fn shell_clear_responds_to_live_scroll_preferences() {
        use crate::{input::ScrollPreferences, RecordingByteSink};
        use gpui_kit::{AppContext, TestAppContext};
        let app = TestAppContext::single();
        let mut prefs = netcatty_domain::models::TerminalSettings::default();
        prefs.clear_wipes_scrollback = false;
        let session = app.update(|cx| {
            gpui_kit::init(cx);
            ScrollPreferences::from(&prefs).publish(cx);
            cx.new(|cx| TerminalSessionEntity::new(
                "local", "test", "local", "local", RecordingByteSink::new(),
                None, None, TerminalConfig::default(), cx,
            ))
        });
        for (wipe, retained) in [(false, true), (true, false), (false, true)] {
            prefs.clear_wipes_scrollback = wipe;
            app.update(|cx| ScrollPreferences::from(&prefs).publish(cx));
            app.update(|cx| {
                let session = session.read(cx);
                session.engine.feed_bytes(b"line\x1b[H\x1b[2J\x1b[3J");
                assert_eq!(session.screen_snapshot_text(100).contains("line"), retained);
            });
        }
    }

    #[test]
    fn engine_output_pressure_keeps_legacy_signals_under_flood() {
        let engine = TerminalEngine::new(80, 24, 1000);
        // Normal short output keeps highlights and line timestamps active.
        engine.feed_bytes(b"normal line\r\n");
        assert!(!engine.should_degrade_side_work());
        assert!(!engine.should_degrade_keyword_highlight(0));
        assert!(!engine.should_skip_line_timestamps());
        let snap_normal = engine.snapshot(true);
        assert!(!snap_normal.degrade_keyword_highlight);
        assert!(snap_normal.visible_rows[0].timestamp.is_some());

        // High-throughput >= 64 KiB output flood keeps both legacy pressure signals (`04d3-063`).
        let flood = "flood output line\r\n".repeat(4000);
        engine.feed_bytes(flood.as_bytes());
        assert!(engine.should_degrade_side_work());
        assert!(engine.should_degrade_keyword_highlight(0));
        assert!(engine.should_skip_line_timestamps());
        let snap_flood = engine.snapshot(true);
        assert!(snap_flood.degrade_keyword_highlight);

        // Reset clears pressure cleanly.
        engine.reset_output_pressure();
        assert!(!engine.should_degrade_side_work());
        assert!(!engine.should_skip_line_timestamps());
        assert!(!engine.snapshot(true).degrade_keyword_highlight);
    }

    #[cfg(feature = "ui-tests")]
    #[gpui_kit::test]
    fn session_script_recording_pause_ignores_keystrokes_and_preserves_buffer(
        app: &mut gpui_kit::TestAppContext,
    ) {
        use crate::RecordingByteSink;
        use gpui_kit::AppContext as _;
        let session = app.update(|cx| {
            gpui_kit::init(cx);
            cx.new(|cx| {
                TerminalSessionEntity::new(
                    "ssh-rec",
                    "Web",
                    "10.0.0.5:22",
                    "ssh",
                    RecordingByteSink::new(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                )
            })
        });
        app.update(|cx| {
            session.update(cx, |s, cx| {
                s.companion_rdp = true;
                s.companion_vnc = true;
                s.start_script_recording(cx);
                s.send_input(Bytes::from_static(b"ls "), cx);
                assert!(s.pause_script_recording(cx));
                // Paused keystrokes (including Enter) must be ignored while preserving "ls ".
                s.send_input(Bytes::from_static(b"SECRET\r"), cx);
                assert_eq!(s.script_recording.input_buffer, "ls ");
                assert_eq!(s.script_recording.step_count, 0);
                // Resuming completes the preserved pre-pause line.
                assert!(s.resume_script_recording(cx));
                s.send_input(Bytes::from_static(b"-la\r"), cx);
                assert_eq!(s.script_recording.step_count, 1);
                let recorded = s.stop_script_recording(cx);
                assert_eq!(recorded, vec!["ls -la"]);
                assert!(!s.script_recording.active);
            });
        });
    }

    #[cfg(feature = "ui-tests")]
    #[gpui_kit::test]
    fn submit_compose_routes_line_delay_multiline_draft_through_paced_lines(
        app: &mut gpui_kit::TestAppContext,
    ) {
        use crate::RecordingByteSink;
        use gpui_kit::AppContext as _;
        let sink = RecordingByteSink::new();
        let session = app.update(|cx| {
            gpui_kit::init(cx);
            cx.new(|cx| {
                let mut s = TerminalSessionEntity::new(
                    "compose-ld",
                    "Host",
                    "10.0.0.1:22",
                    "ssh",
                    sink.clone(),
                    None,
                    None,
                    TerminalConfig::default(),
                    cx,
                );
                s.compose.multiline_mode = MultiLineRunMode::LineDelay;
                s.set_status(SessionStatus::Connected, cx);
                s
            })
        });
        app.update(|cx| {
            session.update(cx, |s, cx| {
                s.compose.draft = "echo one\necho two\necho three".into();
                s.submit_compose(cx);
                assert!(s.compose.draft.is_empty());
            });
        });
        app.run_until_parked();
        // First line written immediately before the 250ms inter-line timer (`04d3-005`).
        assert_eq!(sink.written_utf8(), "echo one\r");
        app.background_executor.advance_clock(std::time::Duration::from_millis(260));
        app.run_until_parked();
        assert_eq!(sink.written_utf8(), "echo one\recho two\r");
        app.background_executor.advance_clock(std::time::Duration::from_millis(260));
        app.run_until_parked();
        assert_eq!(sink.written_utf8(), "echo one\recho two\recho three\r");
    }

    #[test]
    fn manual_distro_icon_override_does_not_enable_terminal_server_stats() {
        // Cosmetic manualDistro must not enable server stats when real detected distro is absent/unsupported (`10e2-125`).
        assert!(!should_collect_terminal_server_stats(false, None, None));
        assert!(!should_collect_terminal_server_stats(false, Some("freebsd"), None));
        assert!(!should_collect_terminal_server_stats(true, Some("ubuntu"), None));
        assert!(should_collect_terminal_server_stats(false, Some("debian"), None));
    }
}
