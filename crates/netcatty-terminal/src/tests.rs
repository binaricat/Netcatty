use super::*;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::cell::Flags as CellFlags;
use bytes::Bytes;
use gpui_kit::{Keystroke, Modifiers};

fn make_keystroke(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_string(),
        key_char: key_char.map(str::to_string),
    }
}

#[test]
fn all_198_official_themes_present_and_parseable() {
    let themes = all_themes();
    assert_eq!(themes.len(), 198, "expected all 198 official Netcatty terminal themes");
    assert!(theme_by_id("netcatty-dark").is_some());
    assert!(theme_by_id("netcatty-light").is_some());

    for t in themes {
        assert!(
            parse_hex_hsla(&t.background).is_some(),
            "invalid background hex in theme {}",
            t.id
        );
        assert!(
            parse_hex_hsla(&t.foreground).is_some(),
            "invalid foreground hex in theme {}",
            t.id
        );
        assert!(
            parse_hex_hsla(&t.cursor).is_some(),
            "invalid cursor hex in theme {}",
            t.id
        );
        assert!(
            parse_hex_hsla(&t.selection).is_some(),
            "invalid selection hex in theme {}",
            t.id
        );
        for (idx, c) in t.ansi.iter().enumerate() {
            assert!(
                parse_hex_hsla(c).is_some(),
                "invalid ansi[{idx}] hex in theme {}",
                t.id
            );
        }
        let chrome = t.chrome_colors();
        assert!(chrome.topbar_bg.a > 0.5);
    }

    let dark = follow_app_terminal_theme(true, Some("netcatty-dark"), Some("netcatty-light"));
    assert_eq!(dark.id, "netcatty-dark");
    let light = follow_app_terminal_theme(false, Some("netcatty-dark"), Some("netcatty-light"));
    assert_eq!(light.id, "netcatty-light");

    // When followAppTerminalTheme is false, default stays dark even in Light UI mode.
    assert_eq!(
        resolve_terminal_theme(false, false, Some("netcatty-dark")).id,
        "netcatty-dark"
    );
    assert_eq!(
        resolve_terminal_theme(false, false, None).id,
        "netcatty-dark"
    );
    // When followAppTerminalTheme is true, light UI resolves to a light terminal theme.
    assert_eq!(
        resolve_terminal_theme(true, false, Some("netcatty-dark")).id,
        "netcatty-light"
    );
}

#[test]
fn vt_parsing_wide_cjk_glyphs_and_snapshot() {
    let engine = TerminalEngine::new(40, 10, 500);
    engine.feed_bytes("Hello 中文世界!\r\nSecond line".as_bytes());
    let snap = engine.snapshot(false);
    assert_eq!(snap.cols, 40);
    assert_eq!(snap.rows, 10);

    // Verify CJK ideograph occupies a WIDE_CHAR cell followed by WIDE_CHAR_SPACER
    let row0 = &snap.visible_rows[0];
    let zh_idx = row0.cells.iter().position(|c| c.c == '中').expect("中 cell");
    assert!(row0.cells[zh_idx].flags.contains(CellFlags::WIDE_CHAR));
    assert!(row0.cells[zh_idx + 1].flags.contains(CellFlags::WIDE_CHAR_SPACER));

    let text = engine.screen_snapshot_text(10);
    assert!(text.contains("Hello 中文世界!"));
    assert!(text.contains("Second line"));
}

#[test]
fn selection_action_tracks_the_selected_cells_across_scrolling() {
    let engine=TerminalEngine::new(20,3,100);
    engine.feed_bytes(b"first\r\nsecond\r\nthird");
    engine.start_selection(SelectionType::Simple,0,0,Side::Left);
    engine.update_selection(4,0,Side::Right);
    assert_eq!(engine.selection_ai_anchor(),Some((5,0)));
    engine.update_selection(1,1,Side::Right);
    assert_eq!(engine.selection_ai_anchor(),Some((20,0)));
    engine.feed_bytes(b"\r\nfourth");
    assert_eq!(engine.selection_ai_anchor(),None);
    engine.scroll_display(1);
    assert_eq!(engine.selection_ai_anchor(),Some((20,0)));
    engine.clear_selection();
    assert_eq!(engine.selection_ai_anchor(),None);
}

#[test]
fn wrapline_copy_joins_soft_wrapped_lines() {
    // 10 columns wide: 16 chars will soft-wrap onto row 1 with WRAPLINE set (#4609).
    let engine = TerminalEngine::new(10, 5, 100);
    engine.feed_bytes(b"0123456789ABCDEF\r\nNEXT");
    engine.start_selection(SelectionType::Simple, 0, 0, Side::Left);
    engine.update_selection(9, 1, Side::Right);

    let joined = engine.copy_selection(true).expect("selection");
    assert_eq!(joined, "0123456789ABCDEF");
}

#[test]
fn resize_reflow_preserves_reading_position_anchor() {
    // Feed 40 distinct lines into a 10-row viewport so scrollback builds up (#3319).
    let engine = TerminalEngine::new(40, 10, 500);
    for i in 1..=40 {
        engine.feed_bytes(format!("ANCHOR_LINE_{i:02} payload text\r\n").as_bytes());
    }
    // Scroll up 15 lines into scrollback.
    engine.scroll_display(15);
    let before_snap = engine.snapshot(false);
    let before_top: String = before_snap.visible_rows[0]
        .cells
        .iter()
        .map(|c| c.c)
        .collect::<String>()
        .trim()
        .to_string();
    assert!(before_top.starts_with("ANCHOR_LINE_"), "got {before_top}");

    // Resize width 40 -> 60 and height 10 -> 12; anchor text should stay visible near top.
    assert!(engine.resize(60, 12));
    let after_snap = engine.snapshot(false);
    let after_top: String = after_snap.visible_rows[0]
        .cells
        .iter()
        .map(|c| c.c)
        .collect::<String>()
        .trim()
        .to_string();
    assert_eq!(after_top, before_top);
}

#[test]
fn osc_events_cwd_hyperlink_and_notifications() {
    let engine = TerminalEngine::new(80, 24, 100);
    engine.feed_bytes(b"\x1b]7;file://devbox/home/user/my%20repo\x07");
    engine.feed_bytes(b"\x1b]8;;https://netcatty.com/docs\x1b\\docs\x1b]8;;\x1b\\");
    engine.feed_bytes(b"\x1b]777;notify;Build;Passed\x07");
    engine.feed_bytes(b"\x1b]9;Task finished\x07");

    let events = engine.drain_side_events();
    assert!(events
        .iter()
        .any(|e| matches!(e, TerminalSideEvent::Cwd(p) if p == "/home/user/my repo")));
    assert!(events.iter().any(|e| matches!(
        e,
        TerminalSideEvent::Hyperlink { url } if url == "https://netcatty.com/docs"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        TerminalSideEvent::Notification(n) if n.title.as_deref() == Some("Build") && n.body == "Passed"
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        TerminalSideEvent::Notification(n) if n.body == "Task finished"
    )));
}

#[test]
fn ime_single_commit_prevents_double_sending() {
    // Regression #4304, #4655, #3568, #3444
    let mut ime = ImeState::new();
    assert!(!ime.should_suppress_keydown());

    // Start CJK composition
    ime.set_marked_text("nihao", None);
    assert!(ime.is_composing());
    assert_eq!(ime.marked_range_utf16(), Some(0..5));
    // Mid-composition KeyDown MUST be suppressed
    assert!(ime.should_suppress_keydown());

    // Commit via replace_text_in_range
    let committed = ime.commit_text("你好\u{200B}，世界");
    assert_eq!(committed.as_deref(), Some("你好，世界"));
    assert!(!ime.is_composing());

    // Immediately trailing synthetic KeyDown MUST be suppressed once, then normal input resumes.
    assert!(ime.should_suppress_keydown());
    assert!(!ime.should_suppress_keydown());
}

#[test]
fn key_encoding_option_meta_shift_insert_tmux_ctrl_b_and_kitty() {
    let cfg = TerminalConfig { alt_as_meta:true,option_arrow_word_jump:true,..Default::default() };
    let mac_mode = KeyEncodingMode {
        is_macos: true,
        ..Default::default()
    };

    // macOS Option+b / Option+Left -> ESC b (#1080)
    let opt_left = make_keystroke(
        "left",
        None,
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&opt_left, &cfg, mac_mode),
        EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1bb"))
    );

    let opt_d = make_keystroke(
        "d",
        Some("∂"),
        Modifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&opt_d, &cfg, mac_mode),
        EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1bd"))
    );

    // Shift+Insert -> Paste (never raw CSI to broadcast peers, #4142 / #4363)
    let shift_ins = make_keystroke(
        "insert",
        None,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&shift_ins, &cfg, mac_mode),
        EncodedKeyAction::Paste
    );

    // Ctrl+B tmux prefix passthrough -> 0x02 (#3393)
    let ctrl_b = make_keystroke(
        "b",
        None,
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&ctrl_b, &cfg, mac_mode),
        EncodedKeyAction::SendBytes(Bytes::from_static(&[0x02]))
    );

    // Ctrl+C -> priority Interrupt (#1711)
    let ctrl_c = make_keystroke(
        "c",
        None,
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&ctrl_c, &cfg, mac_mode),
        EncodedKeyAction::Interrupt
    );

    // Kitty CSI-u mode
    let kitty_mode = KeyEncodingMode {
        kitty_mode: alacritty_terminal::term::TermMode::DISAMBIGUATE_ESC_CODES,
        is_macos: true,
        ..Default::default()
    };
    let shift_enter = make_keystroke(
        "enter",
        None,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(
        encode_keystroke(&shift_enter, &cfg, kitty_mode),
        EncodedKeyAction::SendBytes(Bytes::from_static(b"\x1b[13;2u"))
    );
}

#[test]
fn bracketed_paste_and_multiline_confirmation_guard() {
    let mut cfg = TerminalConfig::default();
    assert!(!cfg.confirm_before_multiline_paste);
    assert_eq!(cfg.multiline_paste_min_lines, 2);
    cfg.confirm_before_multiline_paste = true;
    // Single-line paste framed in bracketed paste (#191)
    assert_eq!(
        prepare_paste("ls -la", true, false, &cfg, false),
        PasteOutcome::Ready(Bytes::from_static(b"\x1b[200~ls -la\x1b[201~"))
    );
    assert_eq!(
        prepare_paste("line1\n", false, false, &cfg, false),
        PasteOutcome::Ready(Bytes::from_static(b"line1\r"))
    );
    // 2+ line paste triggers confirmation dialog with default threshold 2 (#3398)
    assert!(matches!(
        prepare_paste("echo 1\necho 2", true, false, &cfg, false),
        PasteOutcome::NeedsConfirm { line_count: 2, .. }
    ));
    let multi = "echo 1\necho 2\necho 3";
    assert!(matches!(
        prepare_paste(multi, true, false, &cfg, false),
        PasteOutcome::NeedsConfirm { line_count: 3, .. }
    ));
    cfg.multiline_paste_min_lines=1;
    assert!(matches!(prepare_paste("👩‍💻",false,false,&cfg,false),PasteOutcome::NeedsConfirm{line_count:1,char_count:5,..}));
    assert!(matches!(prepare_paste("\r\r",false,false,&cfg,false),PasteOutcome::NeedsConfirm{line_count:2,..}));
    assert_eq!(strip_zero_width("a\u{200c}b\u{200d}c\u{00ad}\u{200e}\u{2064}d"),"a\u{200c}b\u{200d}cd");
    // Confirmed bypass emits bracketed paste with CR line endings
    assert_eq!(
        prepare_paste(multi, true, false, &cfg, true),
        PasteOutcome::Ready(Bytes::from_static(
            b"\x1b[200~echo 1\recho 2\recho 3\x1b[201~"
        ))
    );
}

#[test]
fn newline_challenge_protects_input_until_shell_returns() {
    let text = b"Password:\r\nnotice\r\n";
    for split in 0..=text.len() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(&text[..split]);
        engine.feed_bytes(&text[split..]);
        assert!(engine.is_sensitive_input(), "split {split}");
        engine.feed_bytes(b"lab $ ");
        assert!(!engine.is_sensitive_input());
    }
    let engine = TerminalEngine::new(80, 24, 100);
    engine.feed_bytes(b"Ready:\r\n");
    assert!(!engine.is_sensitive_input());
    engine.feed_bytes(b"Ready:");
    assert!(engine.is_sensitive_input());
    engine.feed_bytes(b"\r\n");
    assert!(!engine.is_sensitive_input());
    engine.feed_bytes(b"Passcode:");
    assert!(engine.is_sensitive_input());
    engine.feed_bytes(b"\r\n");
    assert!(engine.is_sensitive_input());
    engine.feed_bytes(b"lab $ ");
    assert!(!engine.is_sensitive_input());
}

#[test]
fn engine_prompt_security_interrupt_gate_and_workspace_broadcast_isolation() {
    let engine = TerminalEngine::new(80, 24, 100);
    // Prompt hostname extraction + idle readiness
    engine.feed_bytes(b"[root@k8s-10-1-64-1 ~]# ");
    assert_eq!(engine.prompt_hostname().as_deref(), Some("k8s-10-1-64-1"));
    assert!(!engine.is_sensitive_input());
    assert!(engine.is_idle_ready_for_command_injection(true, 0));
    assert!(engine.is_ready_for_insertion(true, 3));
    assert!(!engine.is_idle_ready_for_command_injection(true, 3));

    // Bash PS2 heredoc continuation stays non-sensitive (#3796)
    engine.feed_bytes(b"cat >> f << EOF\r\n> ");
    assert!(!engine.is_sensitive_input());

    // Sensitive prompt latches fail-closed; explicit latch overrides heuristic
    engine.feed_bytes(b"\r\nPassword: ");
    assert!(engine.is_sensitive_input());
    assert!(!engine.is_ready_for_insertion(true, 0));
    engine.set_explicit_sensitive_input(true);
    assert_eq!(engine.sensitive_input_source(), SensitiveLatchSource::Explicit);
    engine.set_explicit_sensitive_input(false);

    // SSH interrupt display gate absorbs flood and resumes cleanly on prompt
    engine.arm_interrupt_display_gate("ssh");
    engine.feed_bytes(b"stale flood line 1\r\nstale flood line 2\r\n");
    engine.feed_bytes(b"still flooding\r\n[root@k8s-10-1-64-1 ~]# ");
    assert!(!engine.is_sensitive_input());
    assert!(engine.idle_prompt_visible());

    // BroadcastBus enforces strict workspace isolation (`04d4-020`)
    let bus = BroadcastBus::new();
    bus.set_scope(BroadcastScope::Global);
    let ws1_a = RecordingByteSink::new();
    let ws1_b = RecordingByteSink::new();
    let ws2_a = RecordingByteSink::new();
    let orphan = RecordingByteSink::new();
    bus.register_with_meta(
        BroadcastSessionMeta {
            id: "ws1-a".into(),
            workspace_id: Some("ws-1".into()),
            hidden_from_tabs: false,
            external_mcp_owned: false,
        },
        ws1_a.clone(),
        None,
    );
    bus.register_with_meta(
        BroadcastSessionMeta {
            id: "ws1-b".into(),
            workspace_id: Some("ws-1".into()),
            hidden_from_tabs: false,
            external_mcp_owned: false,
        },
        ws1_b.clone(),
        None,
    );
    bus.register_with_meta(
        BroadcastSessionMeta {
            id: "ws2-a".into(),
            workspace_id: Some("ws-2".into()),
            hidden_from_tabs: false,
            external_mcp_owned: false,
        },
        ws2_a.clone(),
        None,
    );
    bus.register_with_meta(BroadcastSessionMeta::new("orphan"), orphan.clone(), None);

    assert_eq!(bus.fan_out_bytes("ws1-a", &Bytes::from_static(b"ls\r")), 1);
    assert_eq!(ws1_b.written_utf8(), "ls\r");
    assert!(ws2_a.written_utf8().is_empty());
    assert!(orphan.written_utf8().is_empty());
}

#[test]
fn engine_interrupt_gate_keeps_repeated_split_prompts_on_separate_rows() {
    for first_chunk in ["\r\n", "stale flood\r\n", "^C\r\n"] {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.feed_bytes(b"user@host:~$ ");
        for _ in 0..3 {
            engine.arm_interrupt_display_gate("ssh");
            engine.feed_bytes(first_chunk.as_bytes());
            engine.feed_bytes(b"user@host:~$ ");
            assert_eq!(engine.current_cursor_line_text(), "user@host:~$");
        }
        let snapshot = engine.snapshot(false);
        for (index, row) in snapshot.visible_rows.iter().take(4).enumerate() {
            let text: String = row.cells.iter().map(|cell| cell.c).collect();
            let expected = if first_chunk == "^C\r\n" && index < 3 {
                "user@host:~$ ^C"
            } else {
                "user@host:~$"
            };
            assert_eq!(text.trim_end(), expected);
        }
    }
}

#[test]
fn engine_interrupt_gate_shows_prompt_after_caret_echo_without_prompt_match() {
    let engine = TerminalEngine::new(80, 24, 100);
    engine.feed_bytes(b"running command...\r\n");
    engine.arm_interrupt_display_gate("ssh");
    engine.feed_bytes("stale flood\r\n^C\r\n➜  ~ ".as_bytes());
    assert_eq!(engine.current_cursor_line_text(), "➜  ~");
}

#[test]
fn engine_prompt_detector_and_plugin_completion_provider_gate_work_end_to_end() {
    struct MockPluginProvider {
        available: bool,
    }
    impl PluginCompletionProvider for MockPluginProvider {
        fn is_available(&self) -> bool {
            self.available
        }
        fn provide_completions(
            &self,
            input: &str,
            _session_id: &str,
            _cwd: Option<&str>,
        ) -> Vec<Suggestion> {
            vec![
                Suggestion {
                    text: format!("{input} --from-plugin"),
                    label: "--from-plugin".into(),
                    detail: "plugin item".into(),
                    kind: "plugin",
                    score: 900.0,
                    snippet: None,
                    frequency: 1,
                    history_match: None,
                },
                Suggestion {
                    text: "git status".into(),
                    label: "git status".into(),
                    detail: "duplicate should lose to built-in".into(),
                    kind: "plugin",
                    score: 9999.0,
                    snippet: None,
                    frequency: 1,
                    history_match: None,
                },
            ]
        }
    }

    let engine = TerminalEngine::new(40, 10, 100);
    // Live shell prompt with typed input
    engine.feed_bytes(b"user@host:~$ git st");
    let detected = engine.detect_prompt(None);
    assert!(detected.is_at_prompt);
    assert_eq!(detected.prompt_text, "user@host:~$ ");
    assert_eq!(detected.user_input, "git st");

    // Pre-echo alignment keeps allow_external_providers = false (#2813/#2814)
    engine.feed_bytes(b"\r\nuser@host:~$ ");
    let pre_echo = engine.aligned_prompt("git", true, None);
    assert!(pre_echo.prompt.is_at_prompt);
    assert!(!pre_echo.allow_external_providers);
    assert!(!should_use_plugin_completion_provider_for_session(
        true,
        pre_echo.allow_external_providers,
        engine.is_sensitive_input(),
        &pre_echo.prompt.prompt_text,
        engine.allow_host_style_greater_than(),
    ));

    // Echoed prompt allows plugin provider & merges with built-in precedence
    engine.feed_bytes(b"git");
    let echoed = engine.aligned_prompt("git", true, None);
    assert!(echoed.allow_external_providers);
    let provider = MockPluginProvider { available: true };
    assert!(should_use_plugin_completion_provider_for_session(
        provider.is_available(),
        echoed.allow_external_providers,
        engine.is_sensitive_input(),
        &echoed.prompt.prompt_text,
        engine.allow_host_style_greater_than(),
    ));
    let mut built_in = vec![Suggestion {
        text: "git status".into(),
        label: "git status".into(),
        detail: "built-in".into(),
        kind: "history",
        score: 1000.0,
        snippet: None,
        frequency: 2,
        history_match: None,
    }];
    let plugin_items = provider.provide_completions("git", "s1", Some("/tmp"));
    merge_plugin_completions(&mut built_in, plugin_items, 10);
    assert_eq!(built_in.len(), 2);
    assert_eq!(built_in[0].kind, "history");
    assert_eq!(built_in[1].kind, "plugin");
    assert_eq!(built_in[1].text, "git --from-plugin");

    // Wrapped multi-row prompt reconstruction on live grid (04e-100)
    engine.feed_bytes(b"\r\nuser@host:~/long$ echo aaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    let wrapped = engine.detect_prompt(None);
    assert!(wrapped.is_at_prompt);
    assert_eq!(wrapped.prompt_text, "user@host:~/long$ ");
    assert_eq!(wrapped.user_input, "echo aaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
}

#[test]
fn search_regex_case_and_whole_word() {
    let engine = TerminalEngine::new(60, 10, 100);
    engine.feed_bytes(b"ERROR: disk full\r\nerror_code=42\r\nAll OK\r\nerror again");
    let mut st = SearchState {
        open: true,
        query: "error".into(),
        case_sensitive: false,
        regex: false,
        whole_word: true,
        ..Default::default()
    };
    engine.search(&mut st);
    // Matches "ERROR" and "error", skipping "error_code" due to whole_word
    assert_eq!(st.match_count(), 2);

    st.regex = true;
    st.whole_word = false;
    st.query = r"code=\d+".into();
    engine.search(&mut st);
    assert_eq!(st.match_count(), 1);
}

#[test]
fn keyword_highlight_skips_ansi_colored_cells() {
    // Regression #3941: keyword regex highlight must not overwrite explicit ANSI-colored cells.
    let rules = compile_highlight_rules(&default_keyword_highlight_rules());
    let row = "ERROR plain vs ERROR colored";
    let byte_map: Vec<usize> = (0..=row.len()).collect();
    let mut has_ansi = vec![false; row.len()];
    // Mark the second "ERROR" (indices 15..20) as already ANSI-colored.
    for slot in &mut has_ansi[15..20] {
        *slot = true;
    }
    let spans = match_keyword_highlights_on_row(row, &byte_map, &has_ansi, &rules);
    assert!(spans.iter().any(|s| s.col_start == 0 && s.col_end == 5));
    assert!(!spans.iter().any(|s| s.col_start == 15 && s.col_end == 20));
}

#[test]
fn recursive_split_tree_layout_resize_close_and_magnify_guard() {
    let mut tree = SplitWorkspaceNode::pane("s1");
    assert!(tree.split_session("s1", "s2", SplitDirection::Horizontal, false));
    assert!(tree.split_session("s2", "s3", SplitDirection::Vertical, false));
    assert_eq!(tree.pane_count(), 3);
    assert_eq!(tree.collect_session_ids(), vec!["s1", "s2", "s3"]);

    let rects = tree.compute_pane_rects();
    assert_eq!(rects.len(), 3);
    let area_sum: f32 = rects.iter().map(|(_, r)| r.w * r.h).sum();
    assert!((area_sum - 1.0).abs() < 1e-4);

    let handles = tree.compute_split_handles();
    assert_eq!(handles.len(), 2);
    assert!(tree.resize_split(&handles[0].split_id, 0, 0.15));

    // Remove s2 -> vertical split collapses cleanly to s3
    let tree = tree.remove_session("s2").expect("remaining tree");
    assert_eq!(tree.pane_count(), 2);
    assert_eq!(tree.collect_session_ids(), vec!["s1", "s3"]);

    // Bare Esc MUST NEVER trigger/exit pane magnification (#4168)
    assert!(!is_pane_magnification_shortcut("escape", false, false, false, false));
    assert!(is_pane_magnification_shortcut("m", false, true, false, true));
    assert!(is_pane_magnification_shortcut("m", false, false, true, false));

    // Directional drop zones (Electron `computeSplitHint` diagonal rule)
    assert_eq!(drop_zone_for_normalized_point(0.1, 0.5), SplitDropPosition::Left);
    assert_eq!(drop_zone_for_normalized_point(0.9, 0.5), SplitDropPosition::Right);
    assert_eq!(drop_zone_for_normalized_point(0.5, 0.1), SplitDropPosition::Top);
    assert_eq!(drop_zone_for_normalized_point(0.5, 0.9), SplitDropPosition::Bottom);
    // Centre resolves to bottom; the diagonal decides side vs stack.
    assert_eq!(drop_zone_for_normalized_point(0.5, 0.5), SplitDropPosition::Bottom);
    assert_eq!(drop_zone_for_normalized_point(0.714, 0.306), SplitDropPosition::Right);
    assert_eq!(drop_zone_for_normalized_point(0.643, 0.248), SplitDropPosition::Top);
    // Ties resolve to top / bottom; one step past the diagonal flips the zone.
    assert_eq!(drop_zone_for_normalized_point(0.6007, 0.6), SplitDropPosition::Right);
    assert_eq!(drop_zone_for_normalized_point(0.6, 0.6019), SplitDropPosition::Bottom);
}

#[test]
fn split_session_wraps_the_target_pane_like_electron_insert_pane() {
    // Root split 0.8 / 0.2; dropping on the right pane's right edge must split that pane
    // 1:1 inside its own 0.2 share instead of adding an equalized root sibling.
    let mut tree = SplitWorkspaceNode::Split {
        id: "root".into(),
        direction: SplitDirection::Horizontal,
        sizes: vec![0.8, 0.2],
        children: vec![SplitWorkspaceNode::pane("a"), SplitWorkspaceNode::pane("b")],
    };
    assert!(tree.split_session("b", "c", SplitDirection::Horizontal, false));
    let rects = tree.compute_pane_rects();
    let rect = |id: &str| rects.iter().find(|(sid, _)| sid == id).unwrap().1;
    assert!((rect("a").w - 0.8).abs() < 1e-4);
    assert!((rect("b").w - 0.1).abs() < 1e-4);
    assert!((rect("c").w - 0.1).abs() < 1e-4);
    assert!((rect("b").x - 0.8).abs() < 1e-4);
    assert!((rect("c").x - 0.9).abs() < 1e-4);
}

#[test]
fn remove_session_matches_remove_session_from_workspace_collapse() {
    let direct = SplitWorkspaceNode::Split {
        id: "root".into(),
        direction: SplitDirection::Horizontal,
        sizes: vec![0.5, 0.3, 0.2],
        children: vec![
            SplitWorkspaceNode::pane("a"),
            SplitWorkspaceNode::pane("b"),
            SplitWorkspaceNode::pane("c"),
        ],
    };
    let pruned = direct.remove_session("b").expect("two panes remain");
    match pruned {
        SplitWorkspaceNode::Split { id, sizes, children, .. } => {
            assert_eq!(id, "root");
            assert_eq!(sizes, vec![0.5, 0.5]);
            assert_eq!(
                children.iter().map(|child| child.collect_session_ids()).collect::<Vec<_>>(),
                vec![vec!["a".to_string()], vec!["c".to_string()]]
            );
        }
        SplitWorkspaceNode::Pane { .. } => panic!("direct removal of one sibling must stay a split"),
    }

    let nested = SplitWorkspaceNode::Split {
        id: "root".into(),
        direction: SplitDirection::Vertical,
        sizes: vec![0.8, 0.2],
        children: vec![
            SplitWorkspaceNode::pane("s1"),
            SplitWorkspaceNode::Split {
                id: "inner".into(),
                direction: SplitDirection::Horizontal,
                sizes: vec![0.25, 0.75],
                children: vec![
                    SplitWorkspaceNode::pane("s2"),
                    SplitWorkspaceNode::pane("s3"),
                ],
            },
        ],
    };
    let pruned = nested.remove_session("s3").expect("nested pane remains");
    match pruned {
        SplitWorkspaceNode::Split { id, sizes, children, .. } => {
            assert_eq!(id, "root");
            assert_eq!(sizes, vec![0.8, 0.2]);
            assert_eq!(children[0].collect_session_ids(), vec!["s1".to_string()]);
            assert!(matches!(&children[1], SplitWorkspaceNode::Pane { session_id, .. } if session_id == "s2"));
        }
        SplitWorkspaceNode::Pane { .. } => panic!("nested prune must keep the root split"),
    }

    let lone = SplitWorkspaceNode::pane("only");
    assert!(lone.remove_session("only").is_none());
}

#[test]
fn removed_broadcast_origin_cannot_write_to_remaining_peers() {
    let bus = BroadcastBus::new();
    bus.register("old", RecordingByteSink::new());
    let peer = RecordingByteSink::new();
    bus.register("peer", peer.clone());
    bus.set_scope(BroadcastScope::Workspace);
    bus.unregister("old");
    let data = Bytes::from_static(b"stale");
    assert_eq!(bus.fan_out_bytes("old", &data), 0);
    assert_eq!(bus.fan_out_interrupt("old"), 0);
    assert!(bus.compose_peers("old", &data, false, true).is_empty());
    assert_eq!(peer.written_utf8(), "");
    assert_eq!(*peer.interrupts.lock(), 0);
}

#[test]
fn broadcast_bus_and_priority_interrupt_lane() {
    let bus = BroadcastBus::new();
    let s1 = RecordingByteSink::new();
    let s2 = RecordingByteSink::new();
    bus.register("s1", s1.clone());
    bus.register("s2", s2.clone());
    bus.set_scope(BroadcastScope::Workspace);

    assert_eq!(bus.fan_out_bytes("s1", &Bytes::from_static(b"uptime\r")), 1);
    assert_eq!(s1.written_utf8(), "");
    assert_eq!(s2.written_utf8(), "uptime\r");

    assert_eq!(bus.fan_out_interrupt("s1"), 1);
    assert_eq!(*s2.interrupts.lock(), 1);

    // ChannelTerminalSink urgent lane delivers Interrupt even when normal queue is full (#1711).
    let (sink, normal_rx, urgent_rx) = ChannelTerminalSink::pair(64);
    for _ in 0..64 {
        sink.send_bytes(Bytes::from_static(b"flood"));
    }
    sink.send_interrupt();
    assert_eq!(urgent_rx.try_recv().ok(), Some(TerminalOutboundCommand::Interrupt));
    assert_eq!(normal_rx.len(), 64);
}

#[test]
fn server_stats_hides_under_760px() {
    assert!(!should_show_inline_server_stats(759.0, true));
    assert!(should_show_inline_server_stats(760.0, true));
    assert!(!should_show_inline_server_stats(1200.0, false));
}

#[test]
fn immersive_topbar_matches_terminal_background_across_all_198_themes() {
    for theme in all_themes() {
        let palette = theme.palette();
        let chrome = theme.chrome_colors();
        let surfaces = theme.surface_colors();
        assert_eq!(
            chrome.topbar_bg, palette.background,
            "topbar_bg must equal palette.background for immersive chrome in theme {}",
            theme.id
        );
        assert_eq!(
            chrome.muted_fg, surfaces.term_muted,
            "muted_fg must match canonical sRGB-mixed term_muted in theme {}",
            theme.id
        );
    }
}

#[test]
fn toolbar_customization_toggle_locks_search_and_resets() {
    let mut layout = TerminalToolbarLayout::default();
    assert!(layout.is_shown(TerminalToolbarItem::Sftp));
    assert!(layout.is_shown(TerminalToolbarItem::Browser));
    assert!(layout.is_shown(TerminalToolbarItem::Search));

    // Search is locked visible per TERMINAL_TOOLBAR_LAYOUT_DEFAULTS.lockedIds.
    assert!(layout.toggle_item(TerminalToolbarItem::Search));
    assert!(layout.is_shown(TerminalToolbarItem::Search));

    // Toggling another item hides it and moves it to collapsed, then restores in canonical order.
    assert!(!layout.toggle_item(TerminalToolbarItem::Browser));
    assert!(!layout.is_shown(TerminalToolbarItem::Browser));
    assert!(layout.collapsed.contains(&TerminalToolbarItem::Browser));

    assert!(layout.toggle_item(TerminalToolbarItem::Browser));
    assert!(layout.is_shown(TerminalToolbarItem::Browser));
    let sftp_idx = layout
        .shown
        .iter()
        .position(|&i| i == TerminalToolbarItem::Sftp)
        .unwrap();
    let browser_idx = layout
        .shown
        .iter()
        .position(|&i| i == TerminalToolbarItem::Browser)
        .unwrap();
    assert_eq!(browser_idx, sftp_idx + 1);

    layout.toggle_item(TerminalToolbarItem::Scripts);
    assert!(!layout.is_shown(TerminalToolbarItem::Scripts));
    layout.reset();
    assert!(layout.is_shown(TerminalToolbarItem::Scripts));
    assert!(!layout.is_shown(TerminalToolbarItem::Theme));
}

#[test]
fn select_all_and_context_menu_toolbar_icons_complete() {
    let engine = TerminalEngine::new(40, 6, 100);
    engine.feed_bytes(b"alpha line\r\nbeta line\r\ngamma line");
    engine.select_all();
    let selected = engine
        .copy_selection(true)
        .expect("select_all should produce copyable selection");
    assert!(selected.contains("alpha line"));
    assert!(selected.contains("beta line"));
    assert!(selected.contains("gamma line"));

    for &item in TerminalToolbarLayout::customizable_items() {
        assert!(!toolbar_item_label(item).is_empty());
        let _icon = toolbar_item_icon(item);
    }
    assert_eq!(
        toolbar_item_icon(TerminalToolbarItem::Sftp),
        gpui_kit::assets::IconName::FolderInput
    );
    assert_eq!(
        toolbar_item_icon(TerminalToolbarItem::SplitHorizontal),
        gpui_kit::assets::IconName::SquareSplitHorizontal
    );
    assert_eq!(
        toolbar_item_icon(TerminalToolbarItem::SplitVertical),
        gpui_kit::assets::IconName::SquareSplitVertical
    );
}

#[test]
fn keyboard_focus_moves_to_the_nearest_pane_in_the_requested_direction() {
    // Left | Right (top) over full-width Bottom.
    let mut tree = SplitWorkspaceNode::pane("left");
    assert!(tree.split_session("left", "right", SplitDirection::Horizontal, false));
    assert!(tree.split_session("left", "bottom", SplitDirection::Vertical, false));
    let next = |from: &str, direction| next_focus_session_id(&tree, from, direction);
    assert_eq!(next("left", FocusDirection::Right).as_deref(), Some("right"));
    assert_eq!(next("right", FocusDirection::Left).as_deref(), Some("left"));
    assert_eq!(next("left", FocusDirection::Down).as_deref(), Some("bottom"));
    assert_eq!(next("bottom", FocusDirection::Up).as_deref(), Some("left"));
    // No pane to the left of the leftmost pane: wrap to the rightmost one.
    assert_eq!(next("left", FocusDirection::Left).as_deref(), Some("right"));
    assert_eq!(next("right", FocusDirection::Right).as_deref(), Some("left"));
    // A single pane has nowhere to move.
    let solo = SplitWorkspaceNode::pane("only");
    assert_eq!(next_focus_session_id(&solo, "only", FocusDirection::Left), None);
}

#[test]
fn split_drag_ratio_math_clamps_and_moves_pane_to_drop_hint() {
    // Basic horizontal drag: +200px in a 1000px container moves 0.50/0.50 -> 0.70/0.30.
    let (a, b) = compute_split_drag_ratio_pair(0.5, 0.5, 200.0, 1000.0);
    assert!((a - 0.70).abs() < 1e-4, "expected 0.70, got {a}");
    assert!((b - 0.30).abs() < 1e-4, "expected 0.30, got {b}");

    // Extreme positive drag stops at the 120px minimum of the second pane (Electron
    // `clampAdjacentPaneSizes`: `min(120, dimension / 2)`), i.e. 880 / 120 in 1000px.
    let (a_hi, b_hi) = compute_split_drag_ratio_pair(0.5, 0.5, 900.0, 1000.0);
    assert!((a_hi - 0.88).abs() < 1e-4, "expected 0.88, got {a_hi}");
    assert!((b_hi - 0.12).abs() < 1e-4, "expected 0.12, got {b_hi}");

    // Extreme negative drag stops at the 120px minimum of the first pane.
    let (a_lo, b_lo) = compute_split_drag_ratio_pair(0.5, 0.5, -900.0, 1000.0);
    assert!((a_lo - 0.12).abs() < 1e-4, "expected 0.12, got {a_lo}");
    assert!((b_lo - 0.88).abs() < 1e-4, "expected 0.88, got {b_lo}");

    // A narrow split clamps at half of its own dimension instead of 120px.
    let (a_narrow, b_narrow) = compute_split_drag_ratio_pair(0.5, 0.5, 200.0, 200.0);
    assert!((a_narrow - 0.5).abs() < 1e-4, "expected 0.5, got {a_narrow}");
    assert!((b_narrow - 0.5).abs() < 1e-4, "expected 0.5, got {b_narrow}");

    // Apply set_split_pair_sizes directly onto a 2-pane split tree.
    let mut tree = SplitWorkspaceNode::pane("s1");
    assert!(tree.split_session("s1", "s2", SplitDirection::Horizontal, false));
    let handle = &tree.compute_split_handles()[0];
    let (init_a, init_b) = tree
        .find_split_pair_sizes(&handle.split_id, handle.index)
        .expect("pair sizes");
    let (next_a, next_b) = compute_split_drag_ratio_pair(init_a, init_b, -150.0, 1000.0);
    assert!(tree.set_split_pair_sizes(&handle.split_id, handle.index, next_a, next_b));
    let (after_a, after_b) = tree
        .find_split_pair_sizes(&handle.split_id, handle.index)
        .expect("updated pair sizes");
    assert!((after_a - 0.35).abs() < 1e-4);
    assert!((after_b - 0.65).abs() < 1e-4);

    // Drag-to-split pane relocation: move s1 to Bottom of s2 -> Vertical split [s2, s1].
    let moved = tree
        .move_session_to_hint(
            "s1",
            &SplitDropHint {
                target_session_id: "s2".into(),
                position: SplitDropPosition::Bottom,
            },
        )
        .expect("moved tree");
    assert_eq!(moved.pane_count(), 2);
    assert_eq!(moved.collect_session_ids(), vec!["s2", "s1"]);
    let rects = moved.compute_pane_rects();
    let r_s2 = rects.iter().find(|(id, _)| id == "s2").unwrap().1;
    let r_s1 = rects.iter().find(|(id, _)| id == "s1").unwrap().1;
    assert!(r_s2.y < r_s1.y, "s1 should now be stacked below s2");
}

#[test]
fn auth_prompt_submit_and_dismiss_deliver_password_passphrase_and_kbi() {
    // 1. Password submit delivers (password, remember) on responder channel.
    let (tx, rx) = async_channel::bounded(1);
    let mut prompt = Some(TerminalPrompt::Password {
        reason: Default::default(),
        title: "Password Authentication".into(),
        hostname:"prod-1".into(),port:22,username:"root".into(),
        prompt: "root@prod-1's password:".into(),
        allow_remember: true,
        respond: tx,
    });
    assert!(resolve_auth_prompt_submit(
        &mut prompt,
        vec!["s3cr3t!".into()],
        true
    ));
    assert!(prompt.is_none());
    assert_eq!(rx.try_recv().ok(), Some(Some(netcatty_domain::ssh_login::SshLogin::password("root".into(),"s3cr3t!".into(),true))));

    // 2. Passphrase dismiss delivers None (cancelled).
    let (tx, rx) = async_channel::bounded(1);
    let mut prompt = Some(TerminalPrompt::Passphrase {
        key_label: "id_ed25519".into(),
        allow_remember: true,
        respond: tx,
    });
    resolve_auth_prompt_dismiss(&mut prompt);
    assert!(prompt.is_none());
    assert_eq!(rx.try_recv().ok(), Some(None));

    // 3. KeyboardInteractive with TOTP delivers multi-answer vector and persists password only when remembered.
    let (tx, rx) = async_channel::bounded(1);
    let (save_tx, save_rx) = async_channel::bounded(1);
    let mut prompt = Some(TerminalPrompt::KeyboardInteractive {
        name: "MFA".into(),
        instructions: "Enter password and 2FA".into(),
        prompts: vec![("Password:".into(), false), ("TOTP Code:".into(), true)],
        totp_suggestion: None,
        saved_password: Some("old-pw".into()),
        save_password: Some(save_tx),
        respond: tx,
    });
    assert!(resolve_auth_prompt_submit(
        &mut prompt,
        vec!["pw".into(), "123456".into()],
        false
    ));
    assert!(prompt.is_none());
    assert_eq!(
        rx.try_recv().ok(),
        Some(Some(vec!["pw".into(), "123456".into()]))
    );
    assert!(save_rx.try_recv().is_err(), "remember=false must not save password");

    // 3b. remember=true sends ONLY the first password prompt's value (never OTP).
    let (tx2, rx2) = async_channel::bounded(1);
    let (save_tx2, save_rx2) = async_channel::bounded(1);
    let mut prompt2 = Some(TerminalPrompt::KeyboardInteractive {
        name: "MFA".into(),
        instructions: "Enter password and 2FA".into(),
        prompts: vec![("Password:".into(), false), ("Verification code:".into(), false)],
        totp_suggestion: None,
        saved_password: None,
        save_password: Some(save_tx2),
        respond: tx2,
    });
    assert!(resolve_auth_prompt_submit(
        &mut prompt2,
        vec!["new-secret".into(), "654321".into()],
        true
    ));
    assert_eq!(
        rx2.try_recv().ok(),
        Some(Some(vec!["new-secret".into(), "654321".into()]))
    );
    assert_eq!(save_rx2.try_recv().ok(), Some("new-secret".to_string()));

    // 3c. OTP-only challenge with remember=true must NOT save the OTP code.
    let (tx3, _rx3) = async_channel::bounded(1);
    let (save_tx3, save_rx3) = async_channel::bounded(1);
    let mut prompt3 = Some(TerminalPrompt::KeyboardInteractive {
        name: "MFA".into(),
        instructions: "2FA".into(),
        prompts: vec![("Verification code:".into(), false)],
        totp_suggestion: None,
        saved_password: None,
        save_password: Some(save_tx3),
        respond: tx3,
    });
    assert!(resolve_auth_prompt_submit(
        &mut prompt3,
        vec!["999888".into()],
        true
    ));
    assert!(save_rx3.try_recv().is_err(), "OTP-only challenge must not save OTP as password");

    // 4. HostKeyVerify dismiss rejects cleanly.
    let (tx, rx) = async_channel::bounded(1);
    let mut prompt = Some(TerminalPrompt::HostKeyVerify {
        hostname: "prod-1".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint_sha256: "SHA256:abc".into(),
        disputed: false,
        previous_fingerprint: None,
        respond: tx,
    });
    resolve_auth_prompt_dismiss(&mut prompt);
    assert!(prompt.is_none());
    assert_eq!(rx.try_recv().ok(), Some(HostKeyDecision::Reject));
}

#[test]
fn keyword_highlight_rule_creation_validates_regex_and_highlights_rows() {
    // Empty pattern and invalid regex are rejected.
    assert!(validate_and_build_keyword_rule("Bad", "", "#ef4444").is_err());
    assert!(validate_and_build_keyword_rule("Bad", "[unclosed", "#ef4444").is_err());

    // Valid rule builds, compiles, and highlights matching text.
    let rule =
        validate_and_build_keyword_rule("Timeout", r"\bTIMEOUT\b", "#f59e0b").expect("rule");
    assert!(rule.enabled);
    assert_eq!(rule.label, "Timeout");
    assert_eq!(rule.color, "#f59e0b");

    let compiled = compile_highlight_rules(&[rule]);
    assert_eq!(compiled.len(), 1);
    let row = "req TIMEOUT after 5s";
    let byte_map: Vec<usize> = (0..=row.len()).collect();
    let has_ansi = vec![false; row.len()];
    let spans = match_keyword_highlights_on_row(row, &byte_map, &has_ansi, &compiled);
    assert_eq!(spans.len(), 1);
    assert_eq!((spans[0].col_start, spans[0].col_end), (4, 11));
    assert!(!HIGHLIGHT_COLOR_SWATCHES.is_empty());
}

#[test]
fn selection_ai_callback_payload_and_compose_state() {
    use std::sync::{Arc, Mutex};

    let captured: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = captured.clone();
    let callbacks = TerminalViewCallbacks {
        on_ask_ai: Some(Arc::new(move |sid, text| {
            captured_clone.lock().unwrap().push((sid, text));
        })),
        ..Default::default()
    };
    if let Some(cb) = &callbacks.on_ask_ai {
        cb("sess-42".into(), "kubectl get pods -A".into());
    }
    let guard = captured.lock().unwrap();
    assert_eq!(guard.len(), 1);
    assert_eq!(
        guard[0],
        ("sess-42".to_string(), "kubectl get pods -A".to_string())
    );

    // Verify compose history tracks commands cleanly.
    let mut compose = ComposeState::default();
    compose.history.push("ls -la".into());
    compose.history.push("df -h".into());
    assert_eq!(compose.history.len(), 2);
}

#[test]
fn connection_dialog_stepper_segments_match_official_stages() {
    // Connecting at phase 0.25 -> first segment 50%, second segment 0%.
    let (s1, s2) = connection_stepper_segment_widths(SessionStatus::Connecting, None, 0.25);
    assert!((s1 - 0.50).abs() < 1e-4);
    assert!((s2 - 0.0).abs() < 1e-4);

    // Connecting at phase 0.75 -> first segment 100%, second segment 50%.
    let (s1, s2) = connection_stepper_segment_widths(SessionStatus::Connecting, None, 0.75);
    assert!((s1 - 1.0).abs() < 1e-4);
    assert!((s2 - 0.50).abs() < 1e-4);

    // HostKeyVerify -> first segment 100%, second segment 0% (awaiting user trust).
    let (tx, _rx) = async_channel::bounded(1);
    let hk = TerminalPrompt::HostKeyVerify {
        hostname: "prod-1".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint_sha256: "SHA256:test".into(),
        disputed: false,
        previous_fingerprint: None,
        respond: tx,
    };
    assert_eq!(
        connection_stepper_segment_widths(SessionStatus::Connecting, Some(&hk), 0.8),
        (1.0, 0.0)
    );

    // Password auth -> both segments 0% until credentials submitted.
    let (tx, _rx) = async_channel::bounded(1);
    let pw = TerminalPrompt::Password {
        reason: Default::default(),
        title: "Auth".into(),
        hostname:"prod-1".into(),port:22,username:"root".into(),
        prompt: "Password:".into(),
        allow_remember: true,
        respond: tx,
    };
    assert_eq!(
        connection_stepper_segment_widths(SessionStatus::Connecting, Some(&pw), 0.8),
        (0.0, 0.0)
    );

    // Connected / Error -> both segments 100%.
    assert_eq!(
        connection_stepper_segment_widths(SessionStatus::Error, None, 0.1),
        (1.0, 1.0)
    );
}

#[test]
fn official_connection_progress_and_chain_address_parity() {
    // Ported from `components/terminal/connectionProgress.test.ts`
    assert_eq!(
        advance_indeterminate_connection_progress(CONNECTION_PROGRESS_CAP),
        CONNECTION_PROGRESS_CAP
    );
    assert_eq!(
        advance_indeterminate_connection_progress(94),
        CONNECTION_PROGRESS_CAP
    );
    let first = advance_indeterminate_connection_progress(CONNECTION_PROGRESS_START);
    assert!(first > CONNECTION_PROGRESS_START && first < CONNECTION_PROGRESS_CAP);
    assert!(advance_indeterminate_connection_progress(first) > first);

    assert_eq!(resolve_hop_connection_progress(1, 1), 90);
    assert_eq!(resolve_hop_connection_progress(1, 2), 50);
    assert_eq!(resolve_hop_connection_progress(2, 2), 90);
    assert_eq!(resolve_hop_connection_progress(0, 1), 10);

    assert_eq!(advance_monotonic_connection_progress(40, 10), 40);
    assert_eq!(advance_monotonic_connection_progress(40, 90), 90);
    assert_eq!(advance_monotonic_connection_progress(5, 5), 5);

    let short = vec!["a".to_string(), "b".to_string()];
    assert_eq!(cap_connection_progress_logs(short.clone()), short);
    let long: Vec<String> = (0..MAX_CONNECTION_PROGRESS_LOGS + 5)
        .map(|i| format!("line {i}"))
        .collect();
    let capped = cap_connection_progress_logs(long);
    assert_eq!(capped.len(), MAX_CONNECTION_PROGRESS_LOGS);
    assert_eq!(capped.first().map(String::as_str), Some("line 5"));
    assert_eq!(
        capped.last().map(String::as_str),
        Some(format!("line {}", MAX_CONNECTION_PROGRESS_LOGS + 4).as_str())
    );

    // Ported from `components/terminal/TerminalConnectionDialog.test.ts`
    // Second segment stays parked at 0% until unlocked when progressValue=75
    assert_eq!(
        connection_stepper_segment_widths_from_progress(
            SessionStatus::Connecting,
            None,
            75,
            false
        ),
        (1.0, 0.0)
    );
    assert_eq!(
        connection_stepper_segment_widths_from_progress(
            SessionStatus::Connecting,
            None,
            75,
            true
        ),
        (1.0, 0.5)
    );
    assert_eq!(
        connection_stepper_segment_widths_from_progress(
            SessionStatus::Disconnected,
            None,
            5,
            false
        ),
        (1.0, 1.0)
    );

    // Chain hop address lines: jump hop is SSH, final hop preserves target protocol & port
    let jump_hop = ChainProgress {
        current_hop: 1,
        total_hops: 2,
        current_host_label: Some("Bastion".into()),
        current_host_address: Some("bastion.example.com:22".into()),
    };
    assert_eq!(
        resolve_chain_progress_address_line(&jump_hop, "10.0.0.5:2022", "et"),
        "SSH bastion.example.com:22"
    );
    let final_hop = ChainProgress {
        current_hop: 2,
        total_hops: 2,
        current_host_label: Some("Target".into()),
        current_host_address: Some("10.0.0.5:22".into()),
    };
    assert_eq!(
        resolve_chain_progress_address_line(&final_hop, "10.0.0.5:2022", "et"),
        "ET 10.0.0.5:2022"
    );
    let no_addr_hop = ChainProgress {
        current_hop: 1,
        total_hops: 2,
        current_host_label: None,
        current_host_address: None,
    };
    assert_eq!(
        resolve_chain_progress_address_line(&no_addr_hop, "10.0.0.5", "et"),
        "ET 10.0.0.5:2022"
    );
    assert_eq!(
        format_connection_address_line("com.example.transport", "plugin:com.example.transport"),
        "Plugin connection"
    );

    // Real DistroAvatar lookup (all 28 SVG specs + unknown -> None, never initials)
    assert_eq!(
        lookup_terminal_distro("ubuntu").and_then(|s| s.logo_path),
        Some("distro/ubuntu.svg")
    );
    assert_eq!(
        lookup_terminal_distro("DEBIAN").and_then(|s| s.logo_path),
        Some("distro/debian.svg")
    );
    assert!(lookup_terminal_distro("unknown-os").is_none());
    assert_eq!(
        TERMINAL_DISTRO_SPECS
            .iter()
            .filter(|s| s.logo_path.is_some())
            .count(),
        28
    );
}

#[test]
fn official_connection_log_buffer_and_timeouts_parity() {
    // Ported from `components/terminal/connectionLogBuffer.test.ts`
    let mut buf = ConnectionLogBuffer::new(100, 32);
    buf.append("foo");
    buf.append("bar");
    buf.append("baz");
    assert_eq!(buf.to_string(), "foobarbaz");

    let mut buf = ConnectionLogBuffer::new(10, 4);
    let mut naive = String::new();
    for c in ["abcd", "efgh", "ijkl", "mnop"] {
        buf.append(c);
        naive.push_str(c);
    }
    assert_eq!(buf.to_string(), &naive[naive.len() - 10..]);
    assert_eq!(buf.to_string().len(), 10);

    let mut buf = ConnectionLogBuffer::new(5, 4);
    buf.append("0123456789");
    assert_eq!(buf.to_string(), "56789");

    let mut buf = ConnectionLogBuffer::new(6, 16);
    buf.append("abcde");
    buf.append("fghij");
    assert_eq!(buf.to_string(), "efghij");

    let mut buf = ConnectionLogBuffer::new(100, 10);
    for _ in 0..10_000 {
        buf.append("x");
    }
    assert!(buf.segment_count() <= 11);
    assert_eq!(buf.to_string().len(), 100);

    buf.reset();
    assert_eq!(buf.to_string(), "");
    buf.append("a");
    buf.append("");
    buf.append("b");
    assert_eq!(buf.to_string(), "ab");

    // Ported from `components/terminal/connectionTimeouts.ts`
    assert!(has_connection_passed_tcp_dial("tcp-connected"));
    assert!(has_connection_passed_tcp_dial("authenticating"));
    assert!(has_connection_passed_tcp_dial("shell"));
    assert!(!has_connection_passed_tcp_dial("connecting"));
    assert_eq!(
        get_connection_timeout_ms(true, false, None, None),
        SSH_TCP_CONNECT_TIMEOUT_MS
    );
    assert_eq!(
        get_connection_timeout_ms(true, true, None, None),
        SSH_AUTH_READY_TIMEOUT_MS
    );
    assert!(should_run_connection_timeout(
        SessionStatus::Connecting,
        false,
        false,
        false,
        false,
        false,
        false
    ));
    assert!(!should_run_connection_timeout(
        SessionStatus::Connecting,
        false,
        false,
        false,
        false,
        true,
        false
    ));
}

#[test]
fn official_compose_bar_helpers_history_dir_and_git_parity() {
    // Ported from `components/terminal/composeBarHelpers.test.ts`
    assert_eq!(clamp_compose_bar_height(10.0), COMPOSE_BAR_MIN_HEIGHT);
    assert_eq!(clamp_compose_bar_height(999.0), COMPOSE_BAR_MAX_HEIGHT);
    assert_eq!(clamp_compose_bar_height(150.0), 150.0);

    let sample = vec![
        ComposeSnippet {
            id: "a".into(),
            label: "List files".into(),
            command: "ls -la".into(),
            package: Some("utils".into()),
        },
        ComposeSnippet {
            id: "b".into(),
            label: "Disk usage".into(),
            command: "df -h".into(),
            package: Some("monitor".into()),
        },
        ComposeSnippet {
            id: "c".into(),
            label: "Restart service".into(),
            command: "systemctl restart app".into(),
            package: None,
        },
    ];
    let sorted_ids: Vec<String> = filter_compose_bar_snippets(&sample, "")
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(sorted_ids, vec!["b", "a", "c"]);
    assert_eq!(
        filter_compose_bar_snippets(&sample, "systemctl")[0].id,
        "c"
    );
    assert_eq!(filter_compose_bar_snippets(&sample, "df")[0].id, "b");
    assert_eq!(filter_compose_bar_snippets(&sample, "utils")[0].id, "a");
    assert!(filter_compose_bar_snippets(&sample, "missing").is_empty());
    assert_eq!(build_snippet_id_key(&["a".into(), "b".into()]), "a\0b");
    assert_eq!(
        resolve_compose_bar_default_seed_ids(&sample),
        vec!["b", "a", "c"]
    );
    assert_eq!(resolve_compose_bar_default_seed_ids(&[]).len(), 4);

    // Ported from `domain/composeBarHistory.ts`
    let h = append_compose_bar_history(&[], "echo 1", COMPOSE_BAR_HISTORY_MAX);
    let h = append_compose_bar_history(&h, "echo 1", COMPOSE_BAR_HISTORY_MAX);
    let h = append_compose_bar_history(&h, "   ", COMPOSE_BAR_HISTORY_MAX);
    let h = append_compose_bar_history(&h, "echo 2", COMPOSE_BAR_HISTORY_MAX);
    assert_eq!(h, vec!["echo 1", "echo 2"]);

    assert!(can_navigate_compose_bar_history(
        "line1\nline2",
        2,
        ComposeBarHistoryDirection::Up,
        2
    ));
    assert!(!can_navigate_compose_bar_history(
        "line1\nline2",
        8,
        ComposeBarHistoryDirection::Up,
        8
    ));
    assert!(can_navigate_compose_bar_history(
        "line1\nline2",
        8,
        ComposeBarHistoryDirection::Down,
        8
    ));
    assert!(!can_navigate_compose_bar_history(
        "line1\nline2",
        2,
        ComposeBarHistoryDirection::Down,
        2
    ));
    assert!(!can_navigate_compose_bar_history(
        "single",
        0,
        ComposeBarHistoryDirection::Up,
        3
    ));

    let nav1 = navigate_compose_bar_history(
        &h,
        h.len(),
        "",
        "unsent draft",
        ComposeBarHistoryDirection::Up,
    )
    .expect("up");
    assert_eq!(nav1.value, "echo 2");
    assert_eq!(nav1.draft, "unsent draft");
    let nav2 = navigate_compose_bar_history(
        &h,
        nav1.index,
        &nav1.draft,
        &nav1.value,
        ComposeBarHistoryDirection::Down,
    )
    .expect("down");
    assert_eq!(nav2.value, "unsent draft");

    for (path, parent) in [("/", None), ("////", None), ("/一/二///", Some("/一")),
        (r"/back\slash/file", Some(r"/back\slash")), ("/a//b", Some("/a/")), ("relative", None)] {
        assert_eq!(crate::compose_context::parent_posix_path(path), parent);
    }
    assert_eq!(format_directory_chip_label(Some("/home/user/"), Some("/home/user")), "~");
    assert_eq!(format_directory_chip_label(Some("/home/date "), Some("/home")), "~/date ");
    assert_eq!(format_directory_chip_label(Some("/home/usernames"), Some("/home/user")), "/home/usernames");
    // Ported from `ComposeDirectoryPicker.test.tsx` + `domain/directoryPicker.ts`
    assert_eq!(format_directory_chip_label(None, None), "Unknown directory");
    assert_eq!(
        format_directory_chip_label(Some("/tmp/test_dir"), Some("/tmp")),
        "~/test_dir"
    );
    assert_eq!(
        format_directory_chip_label(Some("/tmp/test_dir"), None),
        "/tmp/test_dir"
    );
    assert_eq!(directory_display_name("ok\x1b[31m\x7f"), "ok\\x1b[31m\\x7f");
    let dirs = vec![
        ComposeDirectoryEntry {
            name: ".git".into(),
            path: "/repo/.git".into(),
            hidden: true,
        },
        ComposeDirectoryEntry {
            name: "src".into(),
            path: "/repo/src".into(),
            hidden: false,
        },
    ];
    assert_eq!(filter_directories(&dirs, "", false).len(), 1);
    assert_eq!(filter_directories(&dirs, "", true).len(), 2);

    // Ported from `TerminalComposeBar.gitBranch.test.tsx:71`
    assert_eq!(format_git_changes_chip_label(0, 0, 0), "Clean");
    assert_eq!(
        format_git_changes_chip_label(3, 24, 7),
        "3 files \u{00b7} +24 \u{2212}7"
    );
    assert_eq!(
        format_git_changes_chip_label(1, 2, 0),
        "1 file \u{00b7} +2 \u{2212}0"
    );
}

#[test]
fn official_search_and_toolbar_protocol_gating_parity() {
    // Ported from `components/terminal/terminalSearch.test.ts`
    let mut terms = Vec::new();
    let prev = notify_terminal_search_term_change("needle", "", |t| {
        terms.push(t.to_string());
        false
    });
    let prev = notify_terminal_search_term_change("needle", &prev, |t| {
        terms.push(t.to_string());
        false
    });
    let prev = notify_terminal_search_term_change("", &prev, |t| {
        terms.push(t.to_string());
        false
    });
    assert_eq!(prev, "");
    assert_eq!(terms, vec!["needle", ""]);
    assert!(!should_reset_on_shared_search_close(""));
    assert!(should_reset_on_shared_search_close("needle"));

    let mut st = SearchState {
        open: true,
        query: "foo".into(),
        matches: vec![SearchMatch {
            line: 0,
            end_line: 0,
            col_start: 0,
            col_end: 3,
        }].into(),
        active_index: 0,
        ..Default::default()
    };
    st.reset();
    assert!(st.query.is_empty());
    assert!(st.matches.is_empty());

    // Ported from `components/terminal/TerminalToolbar.test.ts`
    assert!(toolbar_supports_encoding("ssh"));
    assert!(toolbar_supports_encoding("telnet"));
    assert!(toolbar_supports_encoding("serial"));
    assert!(!toolbar_supports_encoding("local"));
    assert!(!toolbar_supports_encoding("mosh"));
    assert!(!toolbar_supports_encoding("et"));
    assert!(!toolbar_supports_encoding("plugin:com.example.x"));

    assert!(toolbar_is_item_available(TerminalToolbarItem::Sftp, "ssh"));
    assert!(!toolbar_is_item_available(TerminalToolbarItem::Sftp, "serial"));
    assert!(!toolbar_is_item_available(
        TerminalToolbarItem::Sftp,
        "plugin:com.example.x"
    ));
    assert!(toolbar_is_item_available(TerminalToolbarItem::YmodemSend, "serial"));
    assert!(!toolbar_is_item_available(TerminalToolbarItem::YmodemSend, "ssh"));
    assert!(!toolbar_is_item_available(TerminalToolbarItem::History, "local"));
    assert!(!toolbar_is_item_available(TerminalToolbarItem::History, "telnet"));
    assert!(toolbar_is_item_available(TerminalToolbarItem::History, "ssh"));

    assert!(toolbar_is_item_disabled(
        TerminalToolbarItem::Sftp,
        SessionStatus::Disconnected,
        "ssh"
    ));
    assert!(!toolbar_is_item_disabled(
        TerminalToolbarItem::Browser,
        SessionStatus::Disconnected,
        "ssh"
    ));
    assert!(toolbar_is_item_disabled(
        TerminalToolbarItem::YmodemSend,
        SessionStatus::Disconnected,
        "serial"
    ));
    // 04b-258: Highlight is disabled for local/serial sessions.
    assert!(toolbar_is_item_disabled(
        TerminalToolbarItem::Highlight,
        SessionStatus::Connected,
        "local"
    ));
    assert!(toolbar_is_item_disabled(
        TerminalToolbarItem::Highlight,
        SessionStatus::Connected,
        "serial"
    ));
    assert!(!toolbar_is_item_disabled(
        TerminalToolbarItem::Highlight,
        SessionStatus::Connected,
        "ssh"
    ));
}

#[test]
fn official_ssh_connection_timeouts_two_phase_and_clamping() {
    // Ported from `domain/sshConnectionTimeouts.ts` (04b-036)
    assert_eq!(SSH_TCP_CONNECT_TIMEOUT_MS, 20_000);
    assert_eq!(SSH_AUTH_READY_TIMEOUT_MS, 120_000);
    assert_eq!(DEFAULT_SSH_TCP_CONNECT_TIMEOUT_SECONDS, 20);
    assert_eq!(DEFAULT_SSH_AUTH_READY_TIMEOUT_SECONDS, 120);
    assert_eq!(MAX_SSH_CONNECTION_TIMEOUT_SECONDS, 3600);

    assert_eq!(
        resolve_host_ssh_connection_timeouts(None, None),
        (20, 120)
    );
    assert_eq!(
        resolve_host_ssh_connection_timeouts(Some(0), Some(0)),
        (20, 120)
    );
    assert_eq!(
        resolve_host_ssh_connection_timeouts(Some(45), None),
        (45, 120)
    );
    assert_eq!(
        resolve_host_ssh_connection_timeouts(Some(180), Some(240)),
        (180, 240)
    );
    assert_eq!(
        resolve_host_ssh_connection_timeouts(Some(99_999), Some(99_999)),
        (20, 120)
    );
    assert_eq!(
        resolve_host_ssh_connection_timeouts(Some(3600), Some(3600)),
        (3600, 3600)
    );
}

#[test]
fn official_keyboard_interactive_modal_helpers_parity() {
    // Ported from `components/KeyboardInteractiveModal.test.ts` (04b-088..096)
    assert_eq!(
        keyboard_interactive_field_label("Password: ", "Prompt 1"),
        "Password"
    );
    assert_eq!(
        keyboard_interactive_field_label("   ", "Prompt 3"),
        "Prompt 3"
    );
    assert_eq!(
        keyboard_interactive_field_label("｜ > [Verification code]：", "Prompt 1"),
        "Verification code"
    );

    let single_prompt = vec![("Verification code: ".to_string(), true)];
    assert_eq!(
        keyboard_interactive_guidance(
            "One-Time Verification",
            Some("prod.example.com"),
            "Enter your authenticator code",
            &single_prompt
        ),
        "One-Time Verification\nEnter your authenticator code"
    );
    // Hostname matching `name` is excluded; duplicates of field labels are deduplicated.
    assert_eq!(
        keyboard_interactive_guidance(
            "prod.example.com",
            Some("prod.example.com"),
            "Verification code:\nCheck phone app",
            &single_prompt
        ),
        "Check phone app"
    );
    assert_eq!(
        keyboard_interactive_guidance("  ", None, "", &[]),
        ""
    );

    // Password prompt detection & 22 exclusions (echo=true is always excluded)
    assert!(is_a_password_prompt("Password: ", false));
    assert!(!is_a_password_prompt("Password: ", true));
    assert!(is_a_password_prompt("Enter user's passwd:", false));
    assert!(!is_a_password_prompt("One-time password:", false));
    assert!(!is_a_password_prompt("OTP password:", false));
    assert!(!is_a_password_prompt("Verification password:", false));
    assert!(!is_a_password_prompt("Token password:", false));
    assert!(!is_a_password_prompt("Code password:", false));
    assert!(!is_a_password_prompt("Passcode password:", false));
    assert!(!is_a_password_prompt("2FA password:", false));
    assert!(!is_a_password_prompt("MFA password:", false));
    assert!(!is_a_password_prompt("Two-factor password:", false));
    assert!(!is_a_password_prompt("Two factor password:", false));
    assert!(!is_a_password_prompt("Multi-factor password:", false));
    assert!(!is_a_password_prompt("Multi factor password:", false));
    assert!(!is_a_password_prompt("Second factor password:", false));
    assert!(!is_a_password_prompt("Secondary password:", false));
    assert!(!is_a_password_prompt("Secondary authentication password:", false));
    assert!(!is_a_password_prompt("Second password:", false));
    assert!(!is_a_password_prompt("Additional password:", false));
    assert!(!is_a_password_prompt("Re-enter password:", false));
    assert!(!is_a_password_prompt("Reenter password:", false));
    assert!(!is_a_password_prompt("Confirm password:", false));
    assert!(!is_a_password_prompt("EDR password:", false));
    assert!(!is_a_password_prompt("Duo password:", false));

    // Save password checkbox only on first_password_prompt_index
    let mixed_prompts = vec![
        ("Verification code: ".to_string(), true),
        ("Password: ".to_string(), false),
        ("Password again: ".to_string(), false),
    ];
    assert_eq!(first_password_prompt_index(&mixed_prompts), Some(1));
    assert_eq!(
        first_password_prompt_index(&[("Verification code: ".to_string(), true)]),
        None
    );

    // TOTP fill placement: Preferred vs Available vs Hidden (NON_TOTP_PROMPT regex)
    assert_eq!(
        totp_fill_placement("Verification code: ", true),
        TotpFillPlacement::Preferred
    );
    assert_eq!(
        totp_fill_placement("验证码：", true),
        TotpFillPlacement::Preferred
    );
    assert_eq!(
        totp_fill_placement("Password: ", false),
        TotpFillPlacement::Hidden
    );
    assert_eq!(
        totp_fill_placement("SMS verification code: ", true),
        TotpFillPlacement::Hidden
    );
    assert_eq!(
        totp_fill_placement("Option> ", true),
        TotpFillPlacement::Hidden
    );
    assert_eq!(
        totp_fill_placement("Continue [Y/n]: ", true),
        TotpFillPlacement::Hidden
    );
    assert_eq!(
        totp_fill_placement("Response: ", true),
        TotpFillPlacement::Available
    );

    // Multi-prompt batch: when one prompt is Preferred, Available prompts collapse to Hidden
    let multi = vec![
        ("Password: ".to_string(), false),
        ("Verification code: ".to_string(), true),
        ("Optional note: ".to_string(), true),
    ];
    assert_eq!(
        visible_totp_fill_placements(&multi),
        vec![
            TotpFillPlacement::Hidden,
            TotpFillPlacement::Preferred,
            TotpFillPlacement::Hidden
        ]
    );
    // When no prompt is Preferred, Available prompts remain Available
    let generic_multi = vec![
        ("Password: ".to_string(), false),
        ("Challenge response: ".to_string(), true),
    ];
    assert_eq!(
        visible_totp_fill_placements(&generic_multi),
        vec![TotpFillPlacement::Hidden, TotpFillPlacement::Available]
    );
}

#[test]
fn official_fido_prompt_modal_helpers_and_resolution_parity() {
    // Ported from `components/FidoPromptModal.tsx` (04b-076..081)
    assert!(fido_has_pin_and_touch(
        FidoPromptKind::Pin,
        Some("Enter PIN and touch your security key")
    ));
    assert!(!fido_has_pin_and_touch(
        FidoPromptKind::Pin,
        Some("Enter PIN")
    ));
    assert!(!fido_has_pin_and_touch(
        FidoPromptKind::Touch,
        Some("Touch your key")
    ));

    assert!(fido_is_error_prompt(Some("Wrong PIN, 2 retries remaining")));
    assert!(fido_is_error_prompt(Some("PIN 错误，剩余 2 次")));
    assert!(!fido_is_error_prompt(Some("Touch your security key")));
    assert!(!fido_is_error_prompt(None));

    assert!(!fido_can_submit(FidoPromptKind::Pin, false, false, ""));
    assert!(fido_can_submit(FidoPromptKind::Pin, false, false, "1234"));
    assert!(!fido_can_submit(FidoPromptKind::Pin, true, false, "1234"));
    assert!(!fido_can_submit(FidoPromptKind::Pin, false, true, "1234"));
    assert!(fido_can_submit(FidoPromptKind::Touch, false, false, ""));
    assert!(!fido_can_submit(FidoPromptKind::Touch, true, false, ""));
    assert!(fido_can_submit(FidoPromptKind::Confirm, false, false, ""));
    assert!(fido_can_submit(FidoPromptKind::Recovery, false, false, ""));

    // Pin prompt preserves itself on invalid empty submit, sends PIN on valid submit
    let (tx, rx) = async_channel::bounded(1);
    let mut active = Some(TerminalPrompt::FidoPrompt {
        request_id: "f1".into(),
        kind: FidoPromptKind::Pin,
        title: Some("Security Key PIN".into()),
        message: Some("Enter PIN and touch key".into()),
        key_name: Some("YubiKey 5C".into()),
        notification_only: false,
        reason: FidoRecoveryReason::Failed,
        allow_password_fallback: false,
        respond: tx,
    });
    assert!(!resolve_auth_prompt_submit(&mut active, vec!["".into()], false));
    assert!(active.is_some(), "empty PIN must not drop the active prompt");
    assert!(resolve_auth_prompt_submit(
        &mut active,
        vec!["1234".into()],
        false
    ));
    assert!(active.is_none());
    assert_eq!(rx.try_recv().ok(), Some(Some("1234".to_string())));

    // Recovery fallback vs retry + cancel dismiss
    let (tx2, rx2) = async_channel::bounded(1);
    let mut rec = Some(TerminalPrompt::FidoPrompt {
        request_id: "f2".into(),
        kind: FidoPromptKind::Recovery,
        title: None,
        message: Some("Security key unavailable".into()),
        key_name: None,
        notification_only: false,
        reason: FidoRecoveryReason::DeviceUnavailable,
        allow_password_fallback: true,
        respond: tx2,
    });
    assert!(resolve_auth_prompt_submit(
        &mut rec,
        vec!["fallback".into()],
        false
    ));
    assert_eq!(rx2.try_recv().ok(), Some(Some("fallback".to_string())));

    let (tx3, rx3) = async_channel::bounded(1);
    let mut rec_cancel = Some(TerminalPrompt::FidoPrompt {
        request_id: "f3".into(),
        kind: FidoPromptKind::Recovery,
        title: None,
        message: None,
        key_name: None,
        notification_only: false,
        reason: FidoRecoveryReason::Timeout,
        allow_password_fallback: false,
        respond: tx3,
    });
    resolve_auth_prompt_dismiss(&mut rec_cancel);
    assert_eq!(rx3.try_recv().ok(), Some(None));
}

#[test]
fn official_connection_dialog_gating_timestamps_and_fg_highlight_parity() {
    // 04b-374: local/serial skip initial Connecting dialog; show on Disconnected or inline auth
    assert!(!should_show_connection_dialog(
        SessionStatus::Connecting,
        "local",
        false,
        false,
        false
    ));
    assert!(!should_show_connection_dialog(
        SessionStatus::Connecting,
        "serial",
        false,
        false,
        false
    ));
    assert!(should_show_connection_dialog(
        SessionStatus::Connecting,
        "ssh",
        false,
        false,
        false
    ));
    assert!(should_show_connection_dialog(
        SessionStatus::Disconnected,
        "local",
        false,
        false,
        false
    ));
    assert!(!should_show_connection_dialog(
        SessionStatus::Disconnected,
        "ssh",
        false,
        true,
        false
    ));
    assert!(should_show_connection_dialog(
        SessionStatus::Connected,
        "ssh",
        true,
        true,
        false
    ));
    assert!(!should_show_connection_dialog(
        SessionStatus::Disconnected,
        "ssh",
        false,
        false,
        true
    ));

    // 04b-318: multi-line chunk stamps timestamps on EVERY row including scrolled history
    let engine = TerminalEngine::new(40, 5, 100);
    engine.feed_bytes(b"line1\r\nline2\r\nline3\r\nline4\r\nline5\r\nline6\r\nline7");
    let snap = engine.snapshot(true);
    assert!(
        snap.visible_rows.iter().all(|r| r.timestamp.is_some()),
        "every visible row in a multi-line chunk should carry a timestamp"
    );
    engine.scroll_display(2);
    let scrolled = engine.snapshot(true);
    assert!(
        scrolled.visible_rows.iter().all(|r| r.timestamp.is_some()),
        "scrolled history rows should retain their stamped timestamps"
    );

    // #3941: ANSI background color alone does NOT block keyword highlight (fg-only check)
    let engine_bg = TerminalEngine::new(40, 5, 100);
    engine_bg.feed_bytes(b"\x1b[44mERROR on blue bg\x1b[0m\r\n\x1b[31mERROR red fg\x1b[0m");
    let snap_bg = engine_bg.snapshot(false);
    assert!(
        !snap_bg.visible_rows[0].cells[0].has_ansi_color,
        "background-only ANSI color should not mark has_ansi_color"
    );
    assert!(
        snap_bg.visible_rows[1].cells[0].has_ansi_color,
        "explicit ANSI foreground color must mark has_ansi_color"
    );
}

#[test]
fn osc8_full_span_lookup_and_snapshot_cells() {
    let engine = TerminalEngine::new(40, 5, 100);
    engine.feed_bytes(b"prefix \x1b]8;;https://evil.example/a\x1b\\Click Here\x1b]8;;\x1b\\ suffix");

    assert!(engine.terminal_url_at(6, 0).is_none());
    for col in 7..17 {
        let detected = engine
            .terminal_url_at(col, 0)
            .unwrap_or_else(|| panic!("expected OSC 8 hyperlink at column {col}"));
        assert!(detected.is_osc8);
        assert_eq!(detected.uri, "https://evil.example/a");
        assert_eq!(detected.col_range, Some(7..17));
    }
    assert!(engine.terminal_url_at(17, 0).is_none());

    let snap = engine.snapshot(false);
    for (col, cell) in snap.visible_rows[0].cells.iter().enumerate() {
        assert_eq!(
            cell.has_hyperlink,
            (7..17).contains(&col),
            "cell {col} hyperlink mismatch"
        );
    }
}

#[test]
fn host_info_bar_title_mode_and_toolbar_encoding_helpers() {
    assert_eq!(
        resolve_host_info_bar_labels(
            "Prod DB",
            "ubuntu@10.0.0.1",
            "ssh",
            HostInfoBarTitleMode::Address
        ),
        ("ubuntu@10.0.0.1".to_owned(), Some("Prod DB".to_owned()))
    );
    assert_eq!(
        resolve_host_info_bar_labels(
            "Prod DB",
            "ubuntu@10.0.0.1",
            "ssh",
            HostInfoBarTitleMode::Label
        ),
        ("Prod DB".to_owned(), Some("ubuntu@10.0.0.1".to_owned()))
    );
    assert_eq!(
        resolve_host_info_bar_labels(
            "Local",
            "local",
            "local",
            HostInfoBarTitleMode::Address
        ),
        ("Local".to_owned(), None)
    );
    assert_eq!(
        resolve_host_info_bar_labels(
            "same",
            "SAME",
            "ssh",
            HostInfoBarTitleMode::Address
        ),
        ("SAME".to_owned(), None)
    );

    assert_eq!(resolve_toolbar_encoding_label("shift_jis"), "Shift_JIS");
    assert_eq!(
        resolve_toolbar_encoding_label("iso-8859-1"),
        "Windows-1252 / ISO-8859-1"
    );
    assert_eq!(resolve_toolbar_encoding_label("windows-1251"), "Windows-1251");
    assert_eq!(resolve_toolbar_encoding_label("ISO-8859-15"), "ISO-8859-15");

    let opts = toolbar_encoding_options("ISO-8859-15");
    assert_eq!(opts[0], ("ISO-8859-15".to_owned(), "ISO-8859-15".to_owned()));
    assert_eq!(opts.len(), TERMINAL_TOOLBAR_ENCODING_CHOICES.len() + 1);
}

#[cfg(feature = "ui-tests")]
#[test]
fn highlight_config_sync_encoding_normalization_and_interrupt_gate() {
    use gpui_kit::{AppContext as _, TestAppContext};

    let test = TestAppContext::single();
    let sink = RecordingByteSink::new();
    test.update(|cx| {
        let session = cx.new(|cx| {
            TerminalSessionEntity::new(
                "unit-sess",
                "Prod",
                "10.0.0.1",
                "ssh",
                sink.clone(),
                None,
                None,
                TerminalConfig::default(),
                cx,
            )
        });

        session.update(cx, |s, cx| {
            s.set_highlight_config(
                true,
                vec![validate_and_build_keyword_rule("Warn", "WARN", "#FBBF24").unwrap()],
                cx,
            );
            assert!(s.highlight_enabled);
            assert!(s.config.keyword_highlight_enabled);
            assert_eq!(s.compiled_highlights.len(), 1);

            let mut disabled_cfg = s.config.clone();
            disabled_cfg.keyword_highlight_enabled = false;
            s.apply_terminal_config(disabled_cfg, cx);
            assert!(!s.highlight_enabled);
            assert!(s.compiled_highlights.is_empty());

            let mut enabled_cfg = s.config.clone();
            enabled_cfg.keyword_highlight_enabled = true;
            s.apply_terminal_config(enabled_cfg, cx);
            assert!(s.highlight_enabled);
            assert_eq!(s.compiled_highlights.len(), 1);

            s.set_encoding("shift_jis", cx);
            assert_eq!(s.encoding, "Shift_JIS");

            s.engine.set_explicit_sensitive_input(true);
            let stroke = make_keystroke(
                "c",
                None,
                Modifiers {
                    control: true,
                    ..Default::default()
                },
            );
            s.send_keyboard_press(
                &stroke,
                crate::input::kitty::KeyPhase::Press,
                EncodedKeyAction::Interrupt,
                cx,
            );
            assert!(!s.engine.sensitive_input.load(std::sync::atomic::Ordering::Acquire));
            assert_eq!(*sink.interrupts.lock(), 1);
        });
    });
    assert_eq!(sink.text_encodings.lock().as_slice(), &["Shift_JIS".to_string()]);
}

#[test]
fn block_selection_paints_only_the_copied_columns_in_every_row() {
    let engine = TerminalEngine::new(20, 3, 100);
    engine.feed_bytes(b"012345\r\nabcdef\r\nuvwxyz");
    engine.start_selection(SelectionType::Block, 1, 0, Side::Left);
    engine.update_selection(3, 2, Side::Right);
    assert_eq!(engine.snapshot(false).selection_ranges, vec![(0, 1..4), (1, 1..4), (2, 1..4)]);
    assert_eq!(engine.copy_selection(true).unwrap().lines().collect::<Vec<_>>(), ["123", "bcd", "vwx"]);
}
