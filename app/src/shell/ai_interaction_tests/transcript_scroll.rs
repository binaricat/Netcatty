use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, offline_window};

#[::core::prelude::v1::test]
fn transcript_long_scroll_keeps_the_same_extent_and_returns_to_the_last_reply() {
    let dir = tempfile::tempdir().unwrap();
    let _seed = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let messages: Vec<_> = (0..160).map(|i| {
        let assistant = i % 2 != 0;
        let text = if assistant {
            format!("## Report {i}\n\n{}\n\n```sh\nprintf 'report {i}'\n```\n\n- Item one\n- Item two", "混合文本 with **emphasis** and `inline code`. ".repeat(6))
        } else { format!("Question {i}") };
        json!({"id":format!("scroll-{i}"),"role":if assistant{"assistant"}else{"user"},"timestamp":1000+i,"content":text})
    }).collect();
    ChatSessionStore::new(dir.path().into())
        .save(
            json!({
                "id":"scroll","agentId":"catty","title":"Scroll","createdAt":1000,"updatedAt":2000,
                "scope":{"type":"terminal","targetId":"scroll-tab"},"messages":messages
            }),
            None,
        )
        .unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "scroll-tab".into(),
                title: "Scroll".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("scroll-tab".into());
            s.side_panel_state.panel_width = 420.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    let position = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            crate::chrome::side_panel::ai_chat::transcript_position(
                w.window_handle().window_id(),
                &state,
                cx,
            )
        })
    };
    let limit = await_window(&mut ui, |ui| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(48));
        let (offset, _, limit) = position(ui);
        (limit > px(2500.) && (offset + limit).abs() < px(2.)).then_some(limit)
    });
    let center = ui.debug_bounds("ai-messages-scroll").unwrap().center();
    let mut samples = Vec::new();
    for i in 0..48 {
        let started = Instant::now();
        ui.simulate_event(ScrollEvent {
            position: center,
            delta: ScrollDelta::Pixels(point(px(0.), px(if i < 24 { 96. } else { -96. }))),
            modifiers: Default::default(),
            touch_phase: Default::default(),
            source: ScrollSource::Pointer,
        });
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(16));
        ui.update(|w, cx| w.render_frame(cx));
        samples.push(started.elapsed().as_micros());
        let (offset, _, height) = position(&mut ui);
        assert!(
            (height - limit).abs() < px(2.),
            "scroll extent changed by {:?} on step {i}",
            height - limit
        );
        if i == 23 {
            assert!(offset + limit > px(1500.));
            assert!(
                ui.debug_bounds("sp-ai-reply-159").is_none(),
                "the last reply is far outside the viewport"
            );
            let viewport = ui.debug_bounds("ai-messages-scroll").unwrap();
            let mut first_reply = None;
            macro_rules! check_replies {
                ($($i:literal),*) => {
                    $(if let Some(row) = ui.debug_bounds(concat!("ai-message-row-", stringify!($i))) {
                        if row.bottom() > viewport.top() && row.top() < viewport.bottom() {
                            first_reply.get_or_insert((concat!("ai-message-row-", stringify!($i)), row.top()));
                            assert!(ui.debug_bounds(concat!("sp-ai-reply-", stringify!($i))).is_some(),
                                "missing visible reply {}", $i);
                        }
                    })*
                };
            }
            check_replies!(
                111, 113, 115, 117, 119, 121, 123, 125, 127, 129, 131, 133, 135, 137, 139, 141,
                143, 145, 147, 149, 151, 153, 155, 157, 159
            );
            let (reply, top) = first_reply.expect("a reply in the viewport");
            for dx in [100., -100.] {
                let edge = ui.debug_bounds("shell-side-panel-resize-right").unwrap().center();
                crate::shell::ui_test_support::drag_points(&mut ui, edge, edge + point(px(dx), px(0.)));
                ui.update(|w, cx| w.render_frame(cx));
                assert!((ui.debug_bounds(reply).unwrap().top() - top).abs() < px(2.));
                let height = position(&mut ui).2;
                if dx > 0. {
                    assert!(height > limit + px(100.), "offscreen replies did not rewrap");
                } else {
                    assert!((height - limit).abs() < px(2.));
                }
            }
        }
    }
    samples.sort_unstable();
    println!(
        "48 wheel+frame samples in microseconds: median={} p95={} total={}",
        samples[24],
        samples[45],
        samples.iter().sum::<u128>()
    );
    assert!((position(&mut ui).0 + limit).abs() < px(2.));
    assert!(ui.debug_bounds("sp-ai-reply-159").is_some());
    click(&mut ui, "ai-jump-toggle");
    click(&mut ui, "ai-jump-option-1");
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(32));
        let top = ui.debug_bounds("ai-message-row-2")?.top();
        ((top - ui.debug_bounds("ai-messages-scroll")?.top()).abs() < px(12.)).then_some(())
    });
    let decision = ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::pending_terminal_review(
            &state, w, cx, "scroll-review", "terminal_execute",
            &json!({"sessionId":"scroll-tab","command":"printf QA5222"}),
        )
    });
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(32));
        let viewport = ui.debug_bounds("ai-messages-scroll")?;
        let row = ui.debug_bounds("ai-message-row-161")?;
        let action = ui.debug_bounds("sp-ai-tc-161-0-approve-once")?;
        (row.top() >= viewport.top() && row.bottom() <= viewport.bottom() + px(1.)
            && action.bottom() <= row.bottom()).then_some(())
    });
    ui.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.), px(360.))),
        modifiers: Default::default(),
        touch_phase: Default::default(),
        source: ScrollSource::Pointer,
    });
    ui.run_until_parked();
    ui.cx.background_executor.advance_clock(Duration::from_millis(500));
    ui.update(|w, cx| w.render_frame(cx));
    let (offset, _, limit) = position(&mut ui);
    assert!(offset + limit > px(300.), "pending review reclaimed scrolling");
    assert!(decision.is_empty());
    click(&mut ui, "ai-scroll-bottom");
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(32));
        let (offset, _, limit) = position(ui);
        ((offset + limit).abs() < px(2.)).then_some(())
    });
    click(&mut ui, "sp-ai-tc-161-0-reject");
    assert!(!decision.try_recv().unwrap());

    // Standalone Codex approvals are direct scroll children, outside the message rows.
    click(&mut ui, "ai-input-body");
    let focus = ui.update(|w, cx| w.focused(cx).unwrap());
    let decision = ui.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        crate::chrome::side_panel::ai_chat::pending_terminal_review(
            &state, w, cx, "codex-approval-scroll", "codex.command",
            &json!({"command":"printf QA", "cwd":"/work", "reason":"Review this change",
                    "details": vec!["long invocation"; 40]}),
        )
    });
    // The collapsed first frame can show the buttons before the details push them out.
    await_window(&mut ui, |ui| ui.debug_bounds("sp-ai-codex-standalone-0-reject"));
    ui.cx.background_executor.advance_clock(Duration::from_millis(500));
    await_window(&mut ui, |ui| {
        ui.cx.background_executor.advance_clock(Duration::from_millis(32));
        let viewport = ui.debug_bounds("ai-messages-scroll")?;
        for button in [
            "sp-ai-codex-standalone-0-reject",
            "sp-ai-codex-standalone-0-approve-once",
            "sp-ai-codex-standalone-0-always-allow",
        ] {
            let action = ui.debug_bounds(button)?;
            if action.top() < viewport.top() || action.bottom() > viewport.bottom() {
                return None;
            }
        }
        Some(())
    });
    assert!(ui.update(|w, _| focus.is_focused(w)));
    assert!(decision.is_empty());
    click(&mut ui, "sp-ai-codex-standalone-0-reject");
    assert!(!decision.try_recv().unwrap());
    app.quit();
}

#[::core::prelude::v1::test]
fn transcript_stream_follows_new_lines_until_the_reader_scrolls_up() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![json!({"id":"fixture","providerId":"openai-compatible",
            "enabled":true,"baseUrl":base,"apiKey":"fixture","defaultModel":"fixture-model"})];
            s.ai.active_provider_id = Some("fixture".into());
            s.ai.active_model_id = Some("fixture-model".into());
        })
        .unwrap();
    let (app, shell, mut ui) = crate::shell::ui_test_support::window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "stream-tab".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("stream-tab".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let position = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            crate::chrome::side_panel::ai_chat::transcript_position(
                w.window_handle().window_id(),
                &state,
                cx,
            )
        })
    };
    let frame = |ui: &mut VisualTestContext| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(16));
        ui.update(|w, cx| w.render_frame(cx));
        position(ui)
    };
    submit_shortcut(&mut ui, &shell, "stream");
    let (mut socket, _) = await_window(&mut ui, |_| listener.accept().ok());
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(&socket);
    let mut size = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            size = n.trim().parse().unwrap();
        }
    }
    reader.read_exact(&mut vec![0; size]).unwrap();
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut send = |text: &str| {
        let data = json!({"choices":[{"delta":{"content":text}}]});
        write!(socket, "data: {data}\n\n").unwrap();
        socket.flush().unwrap();
    };
    send(&"正在生成 **内容**。\n\n".repeat(60));
    let bottom = await_window(&mut ui, |ui| {
        let (y, _, max) = frame(ui);
        (max > px(300.) && (max + y).abs() < px(1.)).then_some(max)
    });
    send("新的一行。\n\n");
    let grown = await_window(&mut ui, |ui| {
        let (_, _, max) = position(ui);
        (max > bottom + px(10.)).then_some(max)
    });
    let (y, _, _) = frame(&mut ui);
    assert!(
        y < -bottom && y > -grown,
        "expected intermediate offset {y:?} between {bottom:?} and {grown:?}"
    );
    let center = ui.debug_bounds("ai-messages-scroll").unwrap().center();
    ui.simulate_event(ScrollEvent {
        position: center,
        delta: ScrollDelta::Pixels(point(px(0.), px(135.))),
        modifiers: Default::default(),
        touch_phase: Default::default(),
        source: ScrollSource::Pointer,
    });
    let reading = frame(&mut ui).0;
    assert!(reading > y + px(100.));
    for piece in ["```sh\n", "echo ", "hello\n", "```\n\n", "最后一行"] {
        send(piece);
    }
    await_window(&mut ui, |ui| (frame(ui).2 > grown + px(30.)).then_some(()));
    for _ in 0..20 {
        assert!((frame(&mut ui).0 - reading).abs() < px(1.));
    }
    click(&mut ui, "ai-scroll-bottom");
    await_window(&mut ui, |ui| {
        let (y, _, max) = frame(ui);
        ((max + y).abs() < px(1.)).then_some(())
    });
    write!(socket, "data: [DONE]\n\n").unwrap();
    drop(socket);
    await_window(&mut ui, |ui| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let (rows, streaming) =
                visible_chat_messages(w.window_handle().window_id(), &state, cx);
            (!streaming && rows.last().is_some_and(|s| s.ends_with("最后一行"))).then_some(())
        })
    });
    app.quit();
}
