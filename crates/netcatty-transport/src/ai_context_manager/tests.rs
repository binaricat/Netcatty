use super::*;

fn messages(v: Value) -> Vec<ModelMessage> {
    serde_json::from_value(v).unwrap()
}
fn context(window: u64) -> AiContextBudget {
    AiContextBudget {
        context_window: window,
        provider_id: "openai".into(),
    }
}
fn read(id: &str, name: &str, args: Value, output: &str) -> Vec<ModelMessage> {
    messages(json!([
        {"role":"assistant","content":[{"type":"tool-call","toolCallId":id,"toolName":name,"input":args}]},
        {"role":"tool","content":[{"type":"tool-result","toolCallId":id,"toolName":name,"output":{"type":"text","value":output}}]}
    ]))
}

#[test]
fn threshold_and_request_reserve_do_not_count_reasoning_twice() {
    for (window, expected) in [
        (128000, 108754),
        (8192, 3946),
        (4096, 1898),
        (2000, 850),
        (256, 1),
    ] {
        let c = context(window);
        assert_eq!(
            Budget::request(&c, None, 0, "", &[], &[], 24000).threshold(),
            expected
        );
    }
    let c = context(8000);
    let b = Budget::request(&c, Some(1024), 0, "", &["read"], &[], 24000);
    assert_eq!(b.threshold(), 5430);
    assert_eq!(b.reserved, 421);
    let thinking = Budget::request(&c, Some(1024), 10000, "", &["read"], &[], 24000);
    assert_eq!(thinking.reserved, b.reserved);
    assert_eq!(thinking.threshold(), 3850);
    let m = vec![
        message("user", "a".into()),
        message("assistant", "b".into()),
        message("user", "c".into()),
    ];
    let mut b = b;
    b.reserved = b.threshold() - b.estimate(&m) - 1;
    assert_eq!(b.prepare_step(&m, 0, "chat", None).messages, m);
    b.reserved += 1;
    assert_eq!(b.prepare_step(&m, 0, "chat", None).messages, m[2..]);
}

#[test]
fn summary_and_step_preserve_the_model_tail_not_the_source() {
    let c = context(8000);
    let b = Budget::request(&c, Some(1024), 0, "", &["read"], &[], 24000);
    let mut history: Vec<_> = (0..20)
        .map(|i| {
            message(
                if i % 2 == 0 { "user" } else { "assistant" },
                format!(
                    "{}:{}",
                    if i == 0 { "oldest" } else { "prior" },
                    "猫 ".repeat(500)
                ),
            )
        })
        .collect();
    history.extend(messages(
        json!([{"role":"user","content":[{"type":"text","text":"goal"},
        {"type":"file","mediaType":"image/png","filename":"fixture.png","data":"YQ=="}]}]),
    ));
    let source = history.clone();
    let turn = b.prepare_turn(&history);
    assert_eq!((turn.input_tokens, turn.summary_count), (12060, 16));
    let summarized = b.apply_summary(turn, "Prior context.");
    assert_eq!(summarized.input_tokens, 3772);
    assert_eq!(summarized.messages[2..], history[16..]);
    for (step, expected) in [4759, 4625, 4490].into_iter().enumerate() {
        let prepared = b.prepare_step(&history, step, "chat", None);
        assert_eq!(prepared.input_tokens, expected);
        assert_eq!(prepared.messages, history[history.len() - 7..]);
        history.extend(read(
            &format!("id-{step}"),
            "read",
            json!({}),
            &"step ".repeat(600),
        ));
    }
    assert_eq!(source, history[..source.len()]);
}

#[test]
fn interrupted_parallel_batches_are_atomic_even_with_nonadjacent_results() {
    let c = context(1000);
    let b = Budget::request(&c, None, 0, "", &[], &[], 24000);
    let mut m = read("a", "read", json!({}), &"many ".repeat(1000));
    if let ModelMessageContent::Parts(p) = &mut m[0].content {
        p.push(json!({"type":"tool-call","toolCallId":"b","toolName":"read","input":{}}));
    }
    m.insert(1, message("user", "interposed".into()));
    m.push(message("user", "goal".into()));
    let repaired = b.prepare_turn(&m);
    assert_eq!(repaired.messages.len(), 5);
    assert!(serde_json::to_string(&repaired.messages)
        .unwrap()
        .contains("interrupted"));
    let result = b.prepare_step(&m, 1, "owner", None);
    assert_eq!(result.messages, m[3..]);
    let alone = b.prepare_step(&m[..3], 1, "owner", None);
    assert!(!alone.messages.is_empty());
    assert!(!repair_tool_message_integrity(&alone.messages).did_adjust);
    assert!(alone.input_tokens >= alone.threshold);
}

#[test]
fn summary_input_is_a_redacted_copy_and_never_contains_a_partial_batch() {
    let c = context(4000);
    let mut b = Budget::request(&c, None, 0, "", &[], &[], 24000);
    b.protect_recent = 2;
    let mut m = vec![message(
        "user",
        format!("password=synthetic_only\n{}", "猫 ".repeat(4200)),
    )];
    m.extend(read(
        "a",
        "read",
        json!({"password":"synthetic_only"}),
        r#"{"nested":{"apiKey":"synthetic_only"},"ok":true}"#,
    ));
    m.push(message("user", "next".into()));
    let turn = b.prepare_turn(&m);
    assert_eq!(turn.summary_input().len(), 1);
    let ModelMessageContent::Parts(parts) = &turn.messages[2].content else {
        panic!()
    };
    let masked: Value =
        serde_json::from_str(parts[0]["output"]["value"].as_str().unwrap()).unwrap();
    assert_eq!(masked["nested"]["apiKey"], "[REDACTED]");
    assert!(!serde_json::to_string(&turn.messages)
        .unwrap()
        .contains("synthetic_only"));
    let result = b.apply_summary(turn, "token=synthetic_only");
    assert!(!serde_json::to_string(&result.messages)
        .unwrap()
        .contains("synthetic_only"));
    assert!(serde_json::to_string(&m)
        .unwrap()
        .contains("synthetic_only"));
    assert!(!repair_tool_message_integrity(&result.messages).did_adjust);
}

#[test]
fn pressure_prunes_by_target_and_redacts_before_shortening() {
    let c = context(128000);
    let mut b = Budget::request(&c, None, 0, "", &[], &[], 24000);
    let mut m = Vec::new();
    for path in ["/a", "/b", "/a"] {
        m.extend(read(
            "reused",
            "sftp_read",
            json!({"path":path,"sessionId":"s"}),
            "ok",
        ));
    }
    for n in 0..3 {
        m.extend(read(
            "reused",
            "terminal_execute",
            json!({"command":format!("echo {n} password=synthetic_only"),"sessionId":"s"}),
            "password=synthetic_only",
        ));
    }
    let clean = b.prepare_step(&m, 1, "chat", None);
    let serialized = serde_json::to_string(&clean.messages).unwrap();
    assert!(!serialized.contains("synthetic_only"));
    assert!(!serialized.contains("superseded"));
    b.reserved = b.threshold() - b.estimate(&clean.messages) - 1;
    let guarded = b.prepare_step(&clean.messages, 1, "chat", None);
    let mut pressure = clean.messages.clone();
    parts::prune(&mut pressure, true);
    let s = serde_json::to_string(&pressure).unwrap();
    assert_eq!(s.matches("[superseded read: read:s:/a]").count(), 1);
    assert_eq!(s.matches("[earlier terminal output omitted:").count(), 1);
    assert!(!s.contains("synthetic_only"));
    assert_eq!(guarded.messages, clean.messages);
    assert!(serde_json::to_string(&m)
        .unwrap()
        .contains("synthetic_only"));
}

#[test]
#[ignore = "requires output from scripts/test-lab/catty-context-budget.mjs"]
fn compare_with_electron_context_manager() {
    let path = std::env::var("NETCATTY_BUDGET_CASES").unwrap();
    let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(cases.len(), 22);
    for case in cases {
        let input = &case["input"];
        let ctx = AiContextBudget {
            provider_id: input["providerId"].as_str().unwrap().into(),
            context_window: input["contextWindow"].as_u64().unwrap(),
        };
        let b = Budget {
            context: &ctx,
            max_output: input["maxOutputTokens"].as_u64().unwrap(),
            reserved: input["reservedTokens"].as_u64().unwrap(),
            protect_recent: input["protectRecentMessages"].as_u64().unwrap() as usize,
            tool_output_chars: input["toolOutputMaxChars"].as_u64().unwrap() as usize,
        };
        let source = messages(input["messages"].clone());
        let original = source.clone();
        let name = case["name"].as_str().unwrap();
        assert_eq!(case["threshold"], b.threshold(), "{name}");
        assert_eq!(case["before"], b.total(&source), "{name}");
        let actual = if case["turn"] == true {
            let result = b.prepare_turn(&source);
            assert_eq!(
                result.summary_count,
                case["summaryCount"].as_u64().unwrap() as usize,
                "{name}"
            );
            b.apply_summary(result, "Prior context.")
        } else {
            b.prepare_step(
                &source,
                input["stepNumber"].as_u64().unwrap() as usize,
                "test",
                None,
            )
        };
        assert_eq!(case["after"], actual.input_tokens, "{name}");
        assert!(
            messages(case["expected"].clone()) == actual.messages,
            "message mismatch: {name}"
        );
        assert!(source == original);
        eprintln!(
            "{name}: threshold {} / {} -> {} tokens; {} -> {} messages",
            actual.threshold,
            case["before"],
            actual.input_tokens,
            source.len(),
            actual.messages.len()
        );
    }
}
