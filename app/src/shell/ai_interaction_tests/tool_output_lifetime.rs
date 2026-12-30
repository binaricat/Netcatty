use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use netcatty_transport::ai::{CattyAiService, ToolExecutorFn};
use tokio_util::sync::CancellationToken;

#[::core::prelude::v1::test]
fn live_handles_follow_chat_and_terminal_lifetimes_across_profiles() {
    use crate::shell::ui_test_support::offline_window;
    use netcatty_transport::LocalPtyConfig;

    let home = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(home.path());
    let (_peer, foreign, mut peer_ui) = offline_window(other.path());
    let setup = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        let bridge = ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "work".into(), title: "work".into(), kind: WorkTabKind::Local,
                distro: None, host_id: None, address: None, status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                "work", "term", "term", "local",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/cat".into()), ..Default::default()
                }), None, TerminalConfig::default(), cx,
            );
            s.select_tab("work".into(), w, cx);
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
            s.side_panel_state.ai.read_tools.clone().unwrap()
        }));
        await_window(ui, |ui| ui.debug_bounds("ai-input-shell-bounds"));
        bridge
    };
    let bridge = setup(&mut ui, &shell);
    let peer = setup(&mut peer_ui, &foreign);
    let store = ChatSessionStore::new(home.path().into());
    for id in ["first", "second"] {
        store.save(json!({"id":id,"title":id,"agentId":"catty","updatedAt":1,
            "messages":[{"id":id,"role":"user","content":"read","timestamp":1}]}), None).unwrap();
    }

    let issue = |bridge: &ai_context::ReadToolBridge, chat: &str, terminal: bool| {
        let (exec, turn) = bridge.clone().executor(
            "work".into(), chat.into(), CancellationToken::new(), vec![], None,
        );
        let body = format!("{}end-{chat}", "line\n".repeat(6000));
        let turn = turn.unwrap();
        let preview = if terminal {
            turn.fit_test_result("terminal_execute", &json!({"sessionId":"term"}),
                &json!({"stdout":body,"exitCode":0}).to_string())
        } else {
            turn.fit_test_result("snippets_get", &json!({}), &json!({"command":body}).to_string())
        };
        let id = preview.split_once("handleId=").unwrap().1.split_whitespace().next().unwrap();
        (exec, id.to_owned())
    };
    let read = |ui: &mut VisualTestContext, (exec, id): &(ToolExecutorFn, String)| {
        let io = ui.update(|_, cx| TokioRuntime::handle(cx));
        let task = io.spawn(exec("tool_output_read".into(),
            json!({"handleId":id,"mode":"tail","maxChars":80})));
        await_window(ui, |_| task.is_finished().then_some(()));
        io.block_on(task).unwrap()
    };
    let first = issue(&bridge, "first", true);
    let second = issue(&bridge, "second", true);
    let snippet = issue(&bridge, "second", false);
    let isolated = issue(&peer, "first", true);
    let original = read(&mut ui, &first).unwrap();
    assert!(original.contains("end-first"));
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.side_panel_state.toggle_tool_from_external_trigger(SidePanelTool::AiCatty);
        cx.notify();
    }));
    await_window(&mut ui, |ui| ui.debug_bounds("ai-input-shell-bounds").is_none().then_some(()));
    assert_eq!(read(&mut ui, &first).unwrap(), original);
    store.delete("first").unwrap();
    assert!(read(&mut ui, &first).unwrap_err().contains("not found for this chat session"));
    assert!(read(&mut ui, &second).unwrap().contains("end-second"));
    let saved = read(&mut ui, &snippet).unwrap();
    ui.update(|_, cx| shell.update(cx, |s, _| s.workspace_controller.sessions.close_session("term")));
    assert!(read(&mut ui, &second).unwrap_err().contains("not found for this chat session"));
    assert_eq!(read(&mut ui, &snippet).unwrap(), saved);
    assert!(read(&mut peer_ui, &isolated).unwrap().contains("end-first"));
}

fn snippet_model(listener: TcpListener) -> String {
    let mut handle = None;
    for step in 0..2 {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let mut length = None;
        for line in reader.by_ref().lines() {
            let line = line.unwrap().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("content-length:") {
                length = Some(n.trim().parse().unwrap());
            }
        }
        let mut bytes = vec![0; length.unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        let delta = if step == 0 {
            json!({"tool_calls":[{"index":0,"id":"read","type":"function","function":{
                "name":"snippets_get","arguments":r#"{"snippetId":"big"}"#
            }}]})
        } else {
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            let result = body["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            assert!(!result.contains("syntheticPrivateMarker99"));
            handle = Some(
                result
                    .split_once("handleId=")
                    .unwrap()
                    .1
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .to_owned(),
            );
            json!({"content":"Done"})
        };
        let event = json!({"choices":[{"delta":delta}]});
        let body = format!("data: {event}\n\ndata: [DONE]\n\n");
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
    }
    handle.unwrap()
}

#[::core::prelude::v1::test]
fn deleting_a_chat_revokes_its_live_bridge_but_not_another_chat() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let (_app, shell, mut ui) = crate::shell::ui_test_support::window(dir.path());
    let (bridge, io) = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        data.snippets = serde_json::from_value(json!([{
            "id":"big","label":"Fixture","command":format!("{}Bearer syntheticPrivateMarker99", "line\n".repeat(6000))
        }])).unwrap();
        vault.replace_payload(data).unwrap();
        (s.side_panel_state.ai.read_tools.clone().unwrap(), TokioRuntime::handle(cx))
    }));
    let issue = |ui: &mut VisualTestContext, id: &str| {
        store
            .save(
                json!({"id":id,"title":id,"agentId":"catty","updatedAt":1,
            "messages":[{"id":id,"role":"user","content":"read","timestamp":1}]}),
                None,
            )
            .unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let request = serde_json::from_value(json!({
            "provider":"open-ai-compatible","baseUrl":format!("http://{}/v1",listener.local_addr().unwrap()),
            "apiKey":"test","model":"test","permissionMode":"observer",
            "messages":[{"role":"user","content":"read"}],
            "tools":[ai_context::specs().into_iter().find(|t| t.name=="snippets_get").unwrap()]
        })).unwrap();
        let model = std::thread::spawn(move || snippet_model(listener));
        let cancel = CancellationToken::new();
        let (executor, outputs) =
            bridge
                .clone()
                .executor(VAULT_TAB_ID.into(), id.into(), cancel.clone(), vec![], None);
        let tools = executor.clone();
        let turn = io.spawn(async move {
            let rx = CattyAiService::new()
                .unwrap()
                .stream_chat_turn(request, cancel, Some(tools), outputs)
                .await
                .unwrap();
            while rx.recv().await.is_ok() {}
        });
        await_window(ui, |_| {
            (turn.is_finished() && model.is_finished()).then_some(())
        });
        io.block_on(turn).unwrap();
        (executor, model.join().unwrap())
    };
    let read = |ui: &mut VisualTestContext, exec: &ToolExecutorFn, id: &str| {
        let task = io.spawn(exec(
            "tool_output_read".into(),
            json!({"handleId":id,"mode":"tail","maxChars":80}),
        ));
        await_window(ui, |_| task.is_finished().then_some(()));
        io.block_on(task).unwrap()
    };
    let (a, first) = issue(&mut ui, "first");
    let (b, second) = issue(&mut ui, "second");
    let page = read(&mut ui, &a, &first).unwrap();
    assert!(page.contains("Bearer [REDACTED]"));
    assert!(
        read(&mut ui, &b, &first)
            .unwrap_err()
            .contains("not found for this chat session")
    );
    let other = read(&mut ui, &b, &second).unwrap();
    store.remove_chats(&["first".into()]).unwrap();
    let rows = store.read().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "second");
    assert!(
        read(&mut ui, &a, &first)
            .unwrap_err()
            .contains("not found for this chat session")
    );
    assert_eq!(read(&mut ui, &b, &second).unwrap(), other);
}
