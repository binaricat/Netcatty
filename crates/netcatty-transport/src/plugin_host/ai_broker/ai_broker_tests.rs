use super::*;
use netcatty_domain::agent_activity::AgentUsage;

fn mock_provider() -> HostAiProviderConfig {
    HostAiProviderConfig {
        label: "OpenAI · gpt-4o".into(),
        provider: AiProviderKind::OpenAiCompatible,
        base_url: "https://api.example.invalid/v1".into(),
        api_key: "sk-test".into(),
        model: "gpt-4o".into(),
        extra_headers: HashMap::new(),
    }
}

#[tokio::test]
async fn model_invocation_streams_chunks_usage_and_rejects_tool_calls() {
    let broker = PluginAiBroker::with_test_runner(Arc::new(|req, _cancel| {
        let (tx, rx) = async_channel::bounded(16);
        let prompt = req.messages.first().map(|m| m.content.clone()).unwrap_or_default();
        tokio::spawn(async move {
            if prompt.contains("TOOL_TEST") {
                let _ = tx
                    .send(AiStreamChunk::ToolCall {
                        id: "c1".into(),
                        name: "terminal_execute".into(),
                        arguments_json: "{}".into(),
                    })
                    .await;
                return;
            }
            if prompt.contains("BIG_TEST") {
                let _ = tx.send(AiStreamChunk::TextDelta("x".repeat(40_000))).await;
                let _ = tx.send(AiStreamChunk::Done).await;
                return;
            }
            let _ = tx
                .send(AiStreamChunk::TextDelta("```sql\nSELECT 1;\n```".into()))
                .await;
            let _ = tx
                .send(AiStreamChunk::Usage {
                    turn: AgentUsage {
                        input_tokens: 12,
                        output_tokens: 8,
                        total_tokens: Some(20),
                        ..Default::default()
                    },
                    step_input_tokens: 12,
                })
                .await;
            let _ = tx.send(AiStreamChunk::Done).await;
        });
        rx
    }));

    // Unconfigured provider rejected
    assert!(broker.open_chat("com.example.db", 1, None).is_err());

    let chat = broker
        .open_chat("com.example.db", 1, Some(mock_provider()))
        .unwrap();
    let chat_handle = chat["chatHandle"].as_str().unwrap().to_owned();
    assert_eq!(chat["model"], "OpenAI · gpt-4o");

    // Normal streaming turn
    let turn = broker
        .start_turn(
            "com.example.db",
            1,
            &json!({ "chatHandle": chat_handle, "prompt": "Generate SQL" }),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let turn_handle = turn["turnHandle"].as_str().unwrap().to_owned();

    let ev0 = broker
        .read_turn("com.example.db", 1, &json!({ "turnHandle": turn_handle }))
        .await
        .unwrap();
    assert_eq!(ev0["kind"], "text");
    assert_eq!(ev0["sequence"], 0);
    assert_eq!(ev0["text"], "```sql\nSELECT 1;\n```");

    let ev1 = broker
        .read_turn("com.example.db", 1, &json!({ "turnHandle": turn_handle }))
        .await
        .unwrap();
    assert_eq!(ev1["kind"], "usage");
    assert_eq!(ev1["sequence"], 1);
    assert_eq!(ev1["totalTokens"], 20);

    let ev2 = broker
        .read_turn("com.example.db", 1, &json!({ "turnHandle": turn_handle }))
        .await
        .unwrap();
    assert_eq!(ev2["kind"], "end");
    assert_eq!(ev2["sequence"], 2);

    // Wait briefly for cleanup
    tokio::time::sleep(Duration::from_millis(20)).await;

    // Model tool calls must be strictly rejected
    let tool_turn = broker
        .start_turn(
            "com.example.db",
            1,
            &json!({ "chatHandle": chat_handle, "prompt": "TOOL_TEST" }),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let err = broker
        .read_turn(
            "com.example.db",
            1,
            &json!({ "turnHandle": tool_turn["turnHandle"] }),
        )
        .await
        .unwrap_err();
    assert_eq!(err, "Model tools and unsupported events are disabled");

    tokio::time::sleep(Duration::from_millis(20)).await;

    // Oversized output must trigger budget error
    let big_turn = broker
        .start_turn(
            "com.example.db",
            1,
            &json!({ "chatHandle": chat_handle, "prompt": "BIG_TEST" }),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let mut saw_budget_err = false;
    for _ in 0..32 {
        match broker
            .read_turn(
                "com.example.db",
                1,
                &json!({ "turnHandle": big_turn["turnHandle"] }),
            )
            .await
        {
            Ok(_) => continue,
            Err(e) => {
                assert_eq!(e, "Model output byte budget exceeded");
                saw_budget_err = true;
                break;
            }
        }
    }
    assert!(saw_budget_err);

    assert_eq!(
        broker
            .close_chat("com.example.db", 1, &json!({ "chatHandle": chat_handle }))
            .unwrap(),
        json!(true)
    );
}

#[tokio::test]
async fn agent_session_lifecycle_history_and_resume() {
    let broker = PluginAiBroker::with_test_runner(Arc::new(|_req, _cancel| {
        let (tx, rx) = async_channel::bounded(8);
        tokio::spawn(async move {
            let _ = tx.send(AiStreamChunk::TextDelta("Use an index on user_id.".into())).await;
            let _ = tx.send(AiStreamChunk::Done).await;
        });
        rx
    }));

    let backends = broker
        .agent_list_backends("com.example.db", 1, Some(mock_provider()))
        .unwrap();
    let backend_ref = backends["items"][0]["backendRef"].as_str().unwrap().to_owned();
    assert_eq!(backends["items"][0]["status"], "supported");
    assert_eq!(backends["items"][0]["reason"], "ready");

    let sel = broker.agent_select_targets("com.example.db", 1).unwrap();
    let sel_handle = sel["selectionHandle"].as_str().unwrap().to_owned();

    let opened = broker
        .agent_open_chat(
            "com.example.db",
            1,
            &json!({ "backendRef": backend_ref, "selectionHandle": sel_handle }),
        )
        .unwrap();
    let chat_handle = opened["chatHandle"].as_str().unwrap().to_owned();
    let conv_ref = opened["conversationRef"].as_str().unwrap().to_owned();

    let turn = broker
        .agent_send(
            "com.example.db",
            1,
            &json!({ "chatHandle": chat_handle, "text": "How do I optimize this query?" }),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let turn_handle = turn["turnHandle"].as_str().unwrap().to_owned();

    let ev0 = broker
        .agent_read("com.example.db", 1, &json!({ "turnHandle": turn_handle }))
        .await
        .unwrap();
    assert_eq!(ev0["kind"], "text");
    assert_eq!(ev0["text"], "Use an index on user_id.");

    let ev1 = broker
        .agent_read("com.example.db", 1, &json!({ "turnHandle": turn_handle }))
        .await
        .unwrap();
    assert_eq!(ev1["kind"], "end");
    assert_eq!(ev1["reason"], "completed");

    let hist = broker
        .agent_history("com.example.db", 1, &json!({ "chatHandle": chat_handle }))
        .unwrap();
    assert_eq!(hist["items"].as_array().unwrap().len(), 2);
    assert_eq!(hist["items"][0]["role"], "user");
    assert_eq!(hist["items"][1]["role"], "assistant");

    let chats = broker.agent_list_chats("com.example.db").unwrap();
    assert_eq!(chats["items"][0]["conversationRef"], conv_ref);

    broker
        .agent_close_chat("com.example.db", 1, &json!({ "chatHandle": chat_handle }))
        .unwrap();
}

#[tokio::test]
async fn agent_send_limit_error_does_not_wedge_active_turn() {
    let broker = PluginAiBroker::default();
    let backends = broker
        .agent_list_backends("com.example.db", 1, Some(mock_provider()))
        .unwrap();
    let backend_ref = backends["items"][0]["backendRef"].as_str().unwrap().to_owned();
    let sel = broker.agent_select_targets("com.example.db", 1).unwrap();
    let sel_handle = sel["selectionHandle"].as_str().unwrap().to_owned();
    let opened = broker
        .agent_open_chat(
            "com.example.db",
            1,
            &json!({ "backendRef": backend_ref, "selectionHandle": sel_handle }),
        )
        .unwrap();
    let chat_handle = opened["chatHandle"].as_str().unwrap().to_owned();
    let conv_ref = opened["conversationRef"].as_str().unwrap().to_owned();

    // Fill conversation to 198 messages to trigger the limit check.
    {
        let mut state = broker.state.lock();
        let conv = state.agent_conversations.get_mut(&conv_ref).unwrap();
        for _ in 0..198 {
            conv.messages.push(AgentMessage {
                role: "user".into(),
                text: "hi".into(),
            });
        }
    }

    let err = broker
        .agent_send(
            "com.example.db",
            1,
            &json!({ "chatHandle": chat_handle, "text": "one too many" }),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err, "Agent conversation message limit reached");
    // active_turn must remain None (not wedged!)
    assert!(
        broker
            .state
            .lock()
            .agent_chats
            .get(&chat_handle)
            .unwrap()
            .active_turn
            .is_none()
    );
}

#[test]
fn sidebar_tools_registration_caps_and_cleanup() {
    let broker = PluginAiBroker::default();
    let res = broker
        .register_sidebar_tools(
            "com.binaricat.netcatty-database",
            "Netcatty Database",
            1,
            &json!({
                "viewId": "com.binaricat.netcatty-database.workbench",
                "tools": [
                    {
                        "name": "list_tables",
                        "description": "List active schema tables",
                        "inputSchema": { "type": "object", "properties": {} },
                        "risk": "read"
                    }
                ]
            }),
        )
        .unwrap();
    assert_eq!(res["registered"], 1);

    broker
        .set_sidebar_context(
            "com.binaricat.netcatty-database",
            "Netcatty Database",
            1,
            &json!({
                "viewId": "com.binaricat.netcatty-database.workbench",
                "title": "prod-pg",
                "summary": "PostgreSQL 16 · 12 tables",
                "suggestedPrompts": [{ "label": "Explain", "prompt": "Explain query" }]
            }),
        )
        .unwrap();

    let snap = broker.sidebar_snapshot();
    assert_eq!(snap.tools.len(), 1);
    assert!(snap.tools[0].qualified_name.ends_with("_list_tables"));
    assert_eq!(snap.contexts.len(), 1);
    assert_eq!(snap.contexts[0].title.as_deref(), Some("prod-pg"));

    // Cross-plugin viewId rejected
    assert!(
        broker
            .set_sidebar_context(
                "com.binaricat.netcatty-database",
                "Netcatty Database",
                1,
                &json!({ "viewId": "com.other.plugin.view", "title": "bad" }),
            )
            .is_err()
    );

    // Clearing plugin removes tools and context immediately
    broker.release_plugin("com.binaricat.netcatty-database");
    let snap = broker.sidebar_snapshot();
    assert!(snap.tools.is_empty());
    assert!(snap.contexts.is_empty());
}

#[test]
fn retained_agent_history_is_bounded_and_cleared_when_locked() {
    let broker = PluginAiBroker::default();
    let plugin = "com.example.db";
    let backends = broker.agent_list_backends(plugin, 1, Some(mock_provider())).unwrap();
    let selection = broker.agent_select_targets(plugin, 1).unwrap();
    let params = json!({"backendRef":backends["items"][0]["backendRef"],"selectionHandle":selection["selectionHandle"]});
    let live = broker.agent_open_chat(plugin, 1, &params).unwrap();
    for _ in 0..120 {
        let chat = broker.agent_open_chat(plugin, 1, &params).unwrap();
        broker.agent_close_chat(plugin, 1, &chat).unwrap();
    }
    assert_eq!(broker.state.lock().agent_conversations.len(),101);
    assert!(broker.agent_history(plugin,1,&live).is_ok());
    broker.release_all();
    let state = broker.state.lock();
    assert!(state.agent_conversations.is_empty() && state.agent_backends.is_empty() && state.agent_selections.is_empty());
}
