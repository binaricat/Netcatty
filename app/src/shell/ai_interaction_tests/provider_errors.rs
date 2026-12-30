use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, window};

#[::core::prelude::v1::test]
fn provider_error_and_later_text_follow_the_origin_through_a_tab_switch_and_cold_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (resume, waiting) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for turn in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut data = vec![0; length];
            reader.read_exact(&mut data).unwrap();
            let req: Value = serde_json::from_slice(&data).unwrap();
            requests.push(
                req["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|r| r["role"] != "system")
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let text = |s: &str| json!({"choices":[{"index":0,"delta":{"content":s},"finish_reason":null}]});
            if turn == 0 {
                writeln!(socket, "data: {}\n", text("已收到第一段")).unwrap();
                socket.flush().unwrap();
                if waiting.recv_timeout(Duration::from_secs(20)).is_err() {
                    return requests;
                }
                let provider = json!({"error":{"type":"model_error","code":"model_error","message":"模型暂时不支持此选项"}});
                let invalid =
                    json!({"choices":[{"index":0,"delta":{"content":17},"finish_reason":null}]});
                for item in [provider, invalid, text("，也收到末段")] {
                    writeln!(socket, "data: {item}\n").unwrap();
                }
            } else {
                writeln!(socket, "data: {}\n", text("修订成功")).unwrap();
            }
            write!(socket, "data: [DONE]\n\n").unwrap();
        }
        requests
    });
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![
                json!({"id":"local","providerId":"openai-compatible","enabled":true,"baseUrl":url,
            "apiKey":"fixture","defaultModel":"fixture","models":["fixture"]}),
            ];
            s.ai.active_provider_id = Some("local".into());
            s.ai.active_model_id = Some("fixture".into());
        })
        .unwrap();
    let open = || {
        let (app, shell, mut ui) = window(dir.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                for id in ["fault-north", "fault-south"] {
                    s.tabs.push(WorkTabItem {
                        id: id.into(),
                        title: id.into(),
                        kind: WorkTabKind::Local,
                        distro: None,
                        host_id: None,
                        address: None,
                        status: SessionStatus::Disconnected,
                    });
                }
                s.set_active_tab_id("fault-north".into());
                s.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app, shell, ui)
    };
    let store = ChatSessionStore::new(dir.path().into());
    let send = |shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, text: &str| {
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let key = composer_input_key(&state, &state.terminal_scope);
            UiInputRegistry::focus(&key, w, cx);
            w.input(text, cx);
            w.press("enter", cx);
        });
    };
    let visible = |shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext| {
        ui.update(|window, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            visible_chat_messages(window.window_handle().window_id(), &state, cx)
        })
    };
    let original = {
        let (_app, shell, mut ui) = open();
        send(&shell, &mut ui, "原问题");
        await_window(&mut ui, |u| {
            let (rows, busy) = visible(&shell, u);
            (busy && rows.iter().any(|s| s == "已收到第一段")).then_some(())
        });
        click(&mut ui, "work-tab-fault-south");
        resume.send(()).unwrap();
        let record = await_window(&mut ui, |_| {
            store.read().ok()?.into_iter().find(|r| {
                r["messages"].as_array().is_some_and(|rows| {
                    rows.len() == 4 && rows[1]["content"] == "已收到第一段，也收到末段"
                })
            })
        });
        assert!(ui.debug_bounds("ai-error-banner").is_none());
        assert_eq!(record["scope"]["targetId"], "fault-north");
        assert_eq!(
            record["messages"][2]["errorInfo"],
            json!({"type":"unknown","message":"模型暂时不支持此选项","retryable":false})
        );
        assert_eq!(record["messages"][3]["errorInfo"]["type"], "provider");
        assert!(record["messages"][3]["errorInfo"]["message"]
            .as_str()
            .unwrap()
            .contains("could not be parsed"));
        click(&mut ui, "work-tab-fault-north");
        await_window(&mut ui, |u| u.debug_bounds("ai-error-banner"));
        assert!(ui.debug_bounds("ai-error-retry-hint").is_none());
        record
    };
    let (_app, shell, mut ui) = open();
    click(&mut ui, "ai-header-history");
    click(&mut ui, "ai-history-row-0");
    await_window(&mut ui, |u| u.debug_bounds("ai-error-banner"));
    assert_eq!(
        visible(&shell, &mut ui).0,
        ["原问题", "已收到第一段，也收到末段", "", ""]
    );
    click(&mut ui, "ai-header-undo");
    assert!(ui.debug_bounds("ai-error-banner").is_none());
    ui.update(|w, cx| w.press("end", cx));
    send(&shell, &mut ui, "已改");
    await_window(&mut ui, |u| {
        let (rows, busy) = visible(&shell, u);
        (!busy && rows == ["原问题已改", "修订成功"]).then_some(())
    });
    let records = store.read().unwrap();
    assert_eq!(
        records.iter().find(|r| r["id"] == original["id"]).unwrap()["messages"],
        original["messages"]
    );
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1],
        vec![json!({"role":"user","content":"原问题已改"})]
    );
}

#[::core::prelude::v1::test]
fn http_413_retries_without_the_selected_image_and_preserves_chat_history() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("猫.png");
    image::RgbaImage::new(5, 7).save(&path).unwrap();
    let encoded = STANDARD.encode(std::fs::read(&path).unwrap());
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let (observed, requests) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for status in [413, 200, 413, 200, 413, 413] {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = None;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(s) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(s.trim().parse().unwrap());
                }
            }
            let mut bytes = vec![0; length.unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            observed
                .send(serde_json::from_slice::<Value>(&bytes).unwrap())
                .unwrap();
            let (code, mime, body) = if status == 413 {
                (
                    "413 Payload Too Large",
                    "text/html",
                    "<h1>413 Request Entity Too Large</h1>".to_string(),
                )
            } else {
                (
                    "200 OK",
                    "text/event-stream",
                    format!(
                        "data: {}\n\ndata: [DONE]\n\n",
                        json!({"choices":[{"delta":{"content":"收到缩小后的问题"}}]})
                    ),
                )
            };
            write!(socket, "HTTP/1.1 {code}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![
                json!({"id":"local","providerId":"openai-compatible","enabled":true,
            "baseUrl":base,"apiKey":"fixture","defaultModel":"gpt-4o"}),
            ];
            s.ai.active_provider_id = Some("local".into());
            s.ai.active_model_id = Some("gpt-4o".into());
            s.ai.global_permission_mode = "observer".into();
        })
        .unwrap();
    let (app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "images".into(),
                title: "Images".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("images".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    for (turn, question) in ["看看图片", "好的，继续", "再次看看图片"]
        .into_iter()
        .enumerate()
    {
        if turn != 1 {
            click(&mut ui, "ai-attach");
            click(&mut ui, "sp-ai-att-images");
            app.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
            await_window(&mut ui, |u| u.debug_bounds("ai-remove-file-0"));
        }
        ui.update(|w, cx| {
            let state = shell.read(cx).side_panel_state.ai.clone();
            let key = composer_input_key(&state, &state.terminal_scope);
            UiInputRegistry::focus(&key, w, cx);
            w.input(question, cx);
            w.press("enter", cx);
        });
        let original = await_window(&mut ui, |_| requests.try_recv().ok());
        let retry = await_window(&mut ui, |_| requests.try_recv().ok());
        let before = original["messages"].as_array().unwrap();
        let after = retry["messages"].as_array().unwrap();
        assert_eq!(before[0], after[0]); // system instructions stay first
        let goal = if turn == 1 { "看看图片" } else { question };
        assert!(!before[0]["content"].as_str().unwrap().contains(goal));
        assert!(before.iter().any(|m| m["role"] == "user" && m["content"].to_string().contains(goal)));
        assert_eq!(
            after[1],
            json!({"role":"user","content":format!(
            "[Netcatty session context — preserved after compaction]\nPermission mode: observer\nCurrent user goal: {goal}")})
        );
        assert_eq!(before[1..before.len() - 1], after[2..after.len() - 1]);
        let initial_parts = &before.last().unwrap()["content"];
        let retry_parts = &after.last().unwrap()["content"];
        if turn == 1 {
            // Historical images are already text references on an ordinary follow-up.
            assert!(before
                .iter()
                .any(|m| m["content"].as_str().is_some_and(|s| s.contains("猫.png"))));
            assert_eq!(initial_parts, question);
            assert_eq!(initial_parts, retry_parts);
        } else {
            assert_eq!(initial_parts[0]["text"], question);
            assert_eq!(
                initial_parts[1]["image_url"]["url"],
                format!("data:image/png;base64,{encoded}")
            );
            assert_eq!(
                retry_parts,
                &json!([
                    {"type":"text","text":question},
                    {"type":"text","text":format!("[file attachment omitted to keep the AI request small: mediaType=image/png, {} chars]", encoded.len())}
                ])
            );
        }
        assert!(!retry.to_string().contains(&encoded));
        await_window(&mut ui, |ui| {
            ui.update(|window, cx| {
                let state = shell.read(cx).side_panel_state.ai.clone();
                let (_, busy) = visible_chat_messages(window.window_handle().window_id(), &state, cx);
                (!busy).then_some(())
            })
        });
        if turn < 2 {
            assert!(ui.debug_bounds("ai-error-banner").is_none());
        }
    }
    assert!(ui.debug_bounds("ai-error-banner").is_some());
    assert!(ui.debug_bounds("ai-error-retry-hint").is_none());
    let store = ChatSessionStore::new(dir.path().into());
    let record = await_window(&mut ui, |_| {
        store.read().ok()?.into_iter().find(|v| {
            v["messages"].as_array().is_some_and(|m| {
                m.iter().any(|r| {
                    r["errorInfo"]["message"]
                        .as_str()
                        .is_some_and(|s| s.contains("HTTP 413"))
                })
            })
        })
    });
    let messages = record["messages"].as_array().unwrap();
    assert!(messages.iter().any(|r| r["content"] == "收到缩小后的问题"));
    let inputs = messages
        .iter()
        .filter(|r| r["role"] == "user")
        .collect::<Vec<_>>();
    assert_eq!(inputs.len(), 3);
    assert!([inputs[0], inputs[2]]
        .iter()
        .all(|r| r["attachments"][0]["base64Data"] == encoded));
    assert!(inputs[1]["attachments"]
        .as_array()
        .is_none_or(Vec::is_empty));
    server.join().unwrap();
}
