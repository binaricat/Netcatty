use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, window};

/// Hold each provider reply until the progress UI has rendered. Concurrent
/// requests are identified by message content, never by arrival order.
fn answer_title_request(
    ui: &mut VisualTestContext,
    listener: &TcpListener,
    retry: bool,
) -> &'static str {
    let (mut socket, _) = await_window(ui, |_| listener.accept().ok());
    assert!(ui.debug_bounds("ai-manager-title-progress").is_some());
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut reader = BufReader::new(&socket);
    let mut len = None;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = Some(n.trim().parse::<usize>().unwrap());
        }
    }
    let mut bytes = vec![0; len.unwrap()];
    reader.read_exact(&mut bytes).unwrap();
    let request: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(request["model"], "proof");
    let prompt = request["messages"].to_string();
    let (id, title) = match (
        prompt.contains("inspect orchard"),
        prompt.contains("inspect lighthouse"),
    ) {
        (true, false) => {
            assert!(!retry, "the successful chat must not be retried");
            ("orchard", "Title: Orchard inspection")
        }
        // A syntactically valid stream with no usable title fails at the
        // title layer, without triggering transport retries.
        (false, true) if !retry => ("lighthouse", "Title:"),
        (false, true) => ("lighthouse", "Title: Lighthouse inspection"),
        _ => panic!("title generation must send only one selected chat"),
    };
    // Only a length cutoff without visible output can expand the history budget.
    // A visible but unusable "Title:" must still require a manual retry.
    let hidden = id == "orchard" && request["max_tokens"] == 512;
    let reason = if hidden || title == "Title:" { "length" } else { "stop" };
    let delta = if hidden {
        json!({"reasoning_content":"private thinking"})
    } else {
        assert_eq!(request["max_tokens"], if id == "orchard" { 1024 } else { 512 });
        json!({"content":title})
    };
    let chunk = json!({"choices":[{"delta":delta,"finish_reason":reason}], "usage":{"prompt_tokens":47,"completion_tokens":3,"total_tokens":50}});
    let data = format!("data: {chunk}\n\ndata: [DONE]\n\n");
    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len()).unwrap();
    id
}

fn assert_no_request(listener: &TcpListener) {
    assert!(
        matches!(listener.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock),
        "unexpected title request"
    );
}

#[::core::prelude::v1::test]
fn manager_titles_retry_only_the_failed_chat_and_reconfirm_manual_title() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    SettingsRuntime::open_in_dir(dir.path().into()).unwrap().update_settings(|s| {
        s.ai.extras.insert("autoLlmTitle".into(), json!(false));
        s.ai.providers = vec![json!({"id":"fixture","providerId":"openai-compatible",
            "enabled":true,"baseUrl":url,"apiKey":"fixture","defaultModel":"proof","models":["proof"]})];
        s.ai.active_provider_id = Some("fixture".into());
        s.ai.active_model_id = Some("proof".into());
    }).unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    for (id, title, date) in [
        ("lighthouse", "Manual label", 20),
        ("orchard", "Initial label", 30),
    ] {
        let mut row = json!({
            "id":id,"agentId":"catty","title":title,"createdAt":date,"updatedAt":date,
            "scope":{"type":"terminal","targetId":"title-tab"},
            "messages":[{"id":id,"role":"user","timestamp":date,"content":format!("inspect {id}")}]
        });
        if id == "lighthouse" {
            // Electron saves this stamp even without a GPUI titleSource.
            row["userTitleUpdatedAt"] = json!(20);
        }
        store.save(row, None).unwrap();
    }
    let chat = |id: &str| {
        store
            .read()
            .unwrap()
            .into_iter()
            .find(|r| r["id"] == id)
            .unwrap()
    };
    let original = chat("lighthouse");
    let (_app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "title-tab".into(),
                title: "Fixture".into(),
                kind: WorkTabKind::Ssh,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Connected,
            });
            s.set_active_tab_id("title-tab".into());
            s.side_panel_state.panel_width = 600.;
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    await_window(&mut ui, |u| u.debug_bounds("ai-header-history"));
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-global");
    await_window(&mut ui, |u| u.debug_bounds("ai-manager-row-1"));
    click(&mut ui, "ai-history-files");
    ui.simulate_keystrokes("home enter");
    click(&mut ui, "ai-manager-all");
    click(&mut ui, "ai-manager-bulk-title");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-manager-title-dialog-confirm")
    });
    assert_no_request(&listener);
    click(&mut ui, "ai-manager-title-dialog-confirm");
    let mut first = [
        answer_title_request(&mut ui, &listener, false),
        answer_title_request(&mut ui, &listener, false),
        answer_title_request(&mut ui, &listener, false),
    ];
    first.sort_unstable();
    assert_eq!(first, ["lighthouse", "orchard", "orchard"]);
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-manager-title-0-updated")?;
        u.debug_bounds("ai-manager-title-1-failed")?;
        u.debug_bounds("ai-manager-title-retry")
    });
    let successful = chat("orchard");
    assert_eq!(successful["title"], "Orchard inspection");
    assert_eq!(chat("lighthouse"), original);
    click(&mut ui, "ai-manager-title-retry");
    await_window(&mut ui, |u| {
        u.debug_bounds("ai-manager-title-dialog-confirm")
    });
    assert_no_request(&listener);
    assert_eq!(chat("lighthouse"), original);
    click(&mut ui, "ai-manager-title-dialog-confirm");
    assert_eq!(answer_title_request(&mut ui, &listener, true), "lighthouse");
    await_window(&mut ui, |u| {
        assert_no_request(&listener);
        // A retry replaces the batch. Its only updated row may move to
        // the top as soon as the saved chat's timestamp advances.
        u.debug_bounds("ai-manager-title-0-updated")
            .or_else(|| u.debug_bounds("ai-manager-title-1-updated"))?;
        (u.debug_bounds("ai-manager-title-retry").is_none()
            && u.debug_bounds("ai-manager-title-dialog-confirm").is_none()
            && chat("lighthouse")["title"] == "Lighthouse inspection")
            .then_some(())
    });
    assert_eq!(chat("orchard"), successful);
    assert_eq!(chat("lighthouse")["messages"], original["messages"]);
    let path = dir.path().join("diagnostics/ai-title-regeneration.jsonl");
    let events = await_window(&mut ui, |_| {
        let text = std::fs::read_to_string(&path).ok()?;
        let rows = text.lines().map(serde_json::from_str::<Value>).collect::<Result<Vec<_>,_>>().ok()?;
        (rows.iter().filter(|row| row["event"] == "batch-end").count() == 2).then_some(rows)
    });
    assert_eq!(events.len(), 10);
    for (offset, size) in [(0,2),(6,1)] {
        let block = &events[offset..offset+size*2+2];
        assert_eq!(block[0]["event"], "batch-start");
        assert_eq!(block[0]["total"], size);
        assert_eq!(block[0]["concurrency"], size);
        assert_eq!(block.last().unwrap()["event"], "batch-end");
        let batch = uuid::Uuid::parse_str(block[0]["batchId"].as_str().unwrap()).unwrap();
        assert_eq!(batch.get_version_num(), 4);
        assert!(block.iter().all(|e| e["batchId"] == block[0]["batchId"]));
    }
    assert_ne!(events[0]["batchId"], events[6]["batchId"]);
    let outcomes: Vec<_> = events.iter().filter(|e| e["event"]=="item-result").collect();
    assert_eq!(outcomes.len(),3);
    assert_eq!(outcomes.iter().filter(|row| row["attempt"] == 2).count(), 1);
    for row in outcomes {
        assert_eq!(row["hasVisibleText"], true);
        assert_eq!(row["maxOutputTokens"], if row["attempt"] == 2 { 1024 } else { 512 });
        assert!(row["estimatedInputTokens"].as_u64().is_some_and(|n| n > 0));
        assert_eq!(row["inputTokens"], 47);
        assert!(row["prepareMs"].is_number() && row["modelMs"].is_number());
        if row["state"] == "failed" {
            assert_eq!(row["finishReason"],"length");
            assert_eq!(row["phase"],"response");
            assert_eq!(row["reason"], "emptyResponse");
            assert_eq!(row["usableTitle"], false);
        } else {
            assert_eq!(row["finishReason"],"stop");
            assert_eq!(row["phase"],"apply");
            assert_eq!(row["state"],"updated");
            assert_eq!(row["usableTitle"], true);
        }
    }
    let text = serde_json::to_string(&events).unwrap().to_ascii_lowercase();
    for private in ["orchard", "lighthouse", "title-tab", "fixture", "proof", "inspect", "127.0.0.1", "manual label", "private thinking"] {
        assert!(!text.contains(private));
    }
    assert_no_request(&listener);
}
