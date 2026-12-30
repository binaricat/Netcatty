use super::*;

#[tokio::test]
async fn chat_generation_options_match_electron_wire_bodies() {
    use netcatty_domain::model_reasoning::Reasoning::*;
    use AiProviderKind::{Anthropic, OpenAiCompatible, GoogleGemini};
    use tokio::io::AsyncReadExt;
    let options = ChatSampling { top_p: Some(0.7), frequency_penalty: Some(0.), presence_penalty: Some(-0.5) };
    for (provider, model, reasoning, temperature, sampling, expected) in [
        (OpenAiCompatible, "gpt-4o", None, Some(0.), options, json!({"max_tokens":127,"temperature":0.,"top_p":0.7,"frequency_penalty":0.,"presence_penalty":-0.5})),
        (OpenAiCompatible, "proxy", None, None, ChatSampling::default(), json!({"max_tokens":127})),
        (OpenAiCompatible, "o3", None, Some(0.), options, json!({"max_completion_tokens":127})),
        (OpenAiCompatible, "gpt-5.4", Some(OpenAi("none".into())), Some(0.), options, json!({"max_completion_tokens":127,"temperature":0.,"top_p":0.7})),
        (Anthropic, "claude-sonnet-4-6", None, Some(1.5), options, json!({"max_tokens":127,"temperature":1.})),
        (Anthropic, "claude-sonnet-4-6", Some(AnthropicDisabled), None, options, json!({"max_tokens":127,"top_p":0.7})),
        (Anthropic, "claude-sonnet-4-6", Some(AnthropicBudget(1024)), Some(0.), options, json!({"max_tokens":1151})),
        (Anthropic, "claude-opus-4-7", None, Some(0.), options, json!({"max_tokens":127})),
        (GoogleGemini, "gemini-3-pro", Some(GeminiLevel("high".into())), Some(0.), options, json!({"generationConfig":{"maxOutputTokens":127,"temperature":0.,"topP":0.7,"frequencyPenalty":0.,"presencePenalty":-0.5,"thinkingConfig":{"thinkingLevel":"high","includeThoughts":true}}})),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut req: AiTurnRequest = serde_json::from_value(json!({
            "provider":provider,"baseUrl":format!("http://{}/v1", listener.local_addr().unwrap()),
            "apiKey":"","model":model,"messages":[{"role":"user","content":"fixture"}],
            "tools":[],"permissionMode":"observer","temperature":temperature,"maxTokens":127
        })).unwrap();
        req.reasoning = reasoning;
        let mut service = CattyAiService::new().unwrap();
        service.sampling = sampling;
        let cancel = CancellationToken::new();
        let _rx = service.stream_turn_with_executor(req, cancel.clone(), None).await.unwrap();
        let mut body: Value = tokio::time::timeout(Duration::from_secs(5), async {
            let mut reader = BufReader::new(listener.accept().await.unwrap().0);
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" { break; }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { length = n.trim().parse().unwrap(); }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await.unwrap();
            cancel.cancel();
            serde_json::from_slice(&bytes).unwrap()
        }).await.unwrap();
        body.as_object_mut().unwrap().retain(|key, _| matches!(key.as_str(), "temperature" | "top_p" | "frequency_penalty" | "presence_penalty" | "max_tokens" | "max_completion_tokens" | "generationConfig"));
        assert_eq!(body, expected, "{model}");
    }
}

#[cfg(test)]
mod model_visible_tests {
    use super::*;
    use crate::types::{AiMessage, AiStoredExchange};
    use serde_json::json;

    #[test]
    fn quoted_terminal_results_stay_valid_json_after_masking() {
        let raw = json!({
            "command": "printf \"TOKEN=%s\\n\" sample",
            "stdout": "TOKEN=example-credential",
            "sessionId": "fixture",
            "exitCode": 1,
        }).to_string();
        for name in ["terminal_execute", "snippets_run"] {
            for input in [&raw, &netcatty_domain::model_redaction::redact_result(&raw)] {
                let masked = model_tool_result(name, input);
                let parsed: Value = serde_json::from_str(&masked).unwrap();
                assert!(!masked.contains("example-credential"));
                assert_eq!(parsed["stdout"], "TOKEN=[REDACTED]");
                assert_eq!(parsed["exitCode"], 1);
                assert_eq!(parsed["sessionId"], "fixture");
            }
        }
    }

    #[test]
    fn replayed_history_and_tool_results_are_masked_before_reaching_the_model() {
        let message = AiMessage {
            exchanges: vec![AiStoredExchange {
                id: "call_a".into(),
                name: "terminal_execute".into(),
                arguments: json!({"command": "curl -H 'Authorization: Bearer abcdefghijklmnop' https://x"}),
                result: "password=hunter2\nsk-abcdefghijklmnopqrstuvwx".into(),
                is_error: false,
            }],
            provider_continuation: None,
            files: Vec::new(),
            role: "assistant".into(),
            content: "token: abcdef123456".into(),
            tool_call_id: None,
            name: None,
        };
        let redacted = model_visible_messages(&[message.clone()]);
        assert_eq!(redacted.len(), 1);
        assert!(!redacted[0].content.contains("abcdef123456"));
        assert!(redacted[0].content.contains("[REDACTED]"));
        let exchange = &redacted[0].exchanges[0];
        assert!(!exchange.result.contains("hunter2"));
        assert!(!exchange.result.contains("sk-abcdefghijklmnopqrstuvwx"));
        // The stored copy the UI reads is untouched.
        assert_eq!(message.exchanges[0].result, "password=hunter2\nsk-abcdefghijklmnopqrstuvwx");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_gate_for_scripts_run_matches_electron_per_permission_mode() {
        assert!(matches!(
            evaluate_tool_policy(AiPermissionMode::Observer, true),
            ToolPolicyDecision::Deny("Observer mode blocks write operations.")
        ));
        assert!(matches!(
            evaluate_tool_policy(AiPermissionMode::Confirm, true),
            ToolPolicyDecision::RequireApproval
        ));
        assert!(matches!(
            evaluate_tool_policy(AiPermissionMode::Auto, true),
            ToolPolicyDecision::Allow
        ));
    }

    #[tokio::test]
    async fn job_target_prompt_uses_review_label_and_fails_closed_on_dismissal() {
        let jobs: JobExecutorFn = Arc::new(|action, _| {
            assert!(matches!(action, JobAction::Review));
            Box::pin(async { Ok(json!({"target":"Local (test)", "granted":false}).to_string()) })
        });
        let args = json!({"target":"untrusted", "sessionId":"local", "command":"printf test"});
        let (tx, rx) = async_channel::bounded(1);
        let review = confirm_job_target(&jobs, &args, &tx);
        tokio::pin!(review);
        let event = tokio::select! {
            _ = &mut review => panic!("review finished without a decision"),
            event = rx.recv() => event.unwrap(),
        };
        let AiStreamChunk::ToolApprovalRequired { tool_name, arguments_json, respond, .. } = event else {
            panic!("expected a target prompt");
        };
        assert_eq!(tool_name, "netcatty/jobStart");
        let prompt: Value = serde_json::from_str(&arguments_json).unwrap();
        assert_eq!(prompt["target"], "Local (test)");
        assert_eq!(prompt["command"], args["command"]);
        drop(respond);
        assert!(matches!(review.await, Err(error) if error.contains("Operation denied")));
    }

    #[test]
    fn observer_mode_allows_catalog_tools_that_bypass_the_observer_block() {
        for tool in ["terminal_stop", "session_close"] {
            assert_eq!(
                evaluate_tool_policy_for_tool(AiPermissionMode::Observer, tool, true),
                ToolPolicyDecision::Allow
            );
        }
        assert!(matches!(
            evaluate_tool_policy_for_tool(AiPermissionMode::Observer, "terminal_execute", true),
            ToolPolicyDecision::Deny("Observer mode blocks write operations.")
        ));
        assert_eq!(
            evaluate_tool_policy_for_tool(AiPermissionMode::Observer, "terminal_execute", false),
            ToolPolicyDecision::Allow
        );
    }

    #[test]
    fn confirm_mode_does_not_prompt_for_catalog_tools_that_bypass_approval() {
        for tool in ["terminal_stop", "session_close"] {
            assert_eq!(
                evaluate_tool_policy_for_tool(AiPermissionMode::Confirm, tool, true),
                ToolPolicyDecision::Allow
            );
        }
        assert_eq!(
            evaluate_tool_policy_for_tool(AiPermissionMode::Confirm, "terminal_execute", true),
            ToolPolicyDecision::RequireApproval
        );
    }

    #[test]
    fn normalizes_provider_base_urls_without_v1_duplication() {
        assert_eq!(
            normalize_provider_base_url(AiProviderKind::Anthropic, "https://proxy.example.com/v1"),
            "https://proxy.example.com/v1"
        );
        assert_eq!(
            normalize_provider_base_url(
                AiProviderKind::Anthropic,
                "https://proxy.example.com/v1/messages"
            ),
            "https://proxy.example.com/v1"
        );
        assert_eq!(
            normalize_provider_base_url(AiProviderKind::OpenAiCompatible, "http://localhost:11434"),
            "http://localhost:11434/v1"
        );
    }

    #[test]
    fn normal_chat_validates_text_and_preserves_provider_messages() {
        for value in [
            json!({"choices":[{"index":0,"delta":{"content":"文本"}}]}),
            json!({"choices":[{"index":0,"delta":{"content":null},"finish_reason":"stop"}]}),
            json!({"choices":[],"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}),
        ] {
            assert_eq!(chat_chunk_error(&value), None);
        }
        for value in [
            json!({"unexpected":true}),
            json!({"choices":"invalid"}),
            json!({"choices":[17]}),
            json!({"choices":[{"index":0,"delta":1}]}),
            json!({"choices":[{"index":0,"delta":{"content":17}}]}),
        ] {
            assert!(chat_chunk_error(&value).unwrap().starts_with("Type validation failed:"));
        }
        assert_eq!(
            chat_chunk_error(&json!({"error":{"code":"model_error","message":"模型拒绝此请求"}})).as_deref(),
            Some("模型拒绝此请求")
        );
    }

    #[test]
    fn incremental_utf8_decoder_handles_split_multibyte_chunks() {
        let mut dec = IncrementalUtf8Decoder::default();
        let text = "你好🚀世界";
        let bytes = text.as_bytes();
        let mut rebuilt = String::new();
        // Feed 1 byte at a time to stress multibyte boundaries
        for b in bytes {
            rebuilt.push_str(&dec.push(&[*b]));
        }
        rebuilt.push_str(&dec.finish());
        assert_eq!(rebuilt, text);
    }

    #[test]
    fn mcp_redactor_scrubs_ips_and_secrets() {
        let raw = "Host 10.0.1.25:2222 and 192.168.1.5.443 token Bearer abcdef123456";
        let clean = redact_sensitive_mcp_output(raw);
        assert!(!clean.contains("10.0.1.25"));
        assert!(!clean.contains("192.168.1.5"));
        assert!(!clean.contains("abcdef123456"));
    }

    #[test]
    fn shell_prompt_detector_handles_multiline_starship_kali_p10k() {
        assert!(is_shell_prompt_ready("\x1b[32muser@host\x1b[0m:~$ "));
        assert!(is_shell_prompt_ready("┌──(kali㉿kali)-[~]\n└─$ "));
        assert!(is_shell_prompt_ready("~/project on main\n❯ "));
        assert!(is_shell_prompt_ready("❯   14:22:05"));
        assert!(!is_shell_prompt_ready("Downloading packages... 42%"));
    }
}

#[cfg(test)]
mod tool_protocol_tests {
    use super::*;
    use std::io::{BufRead, Read, Write};

    #[test]
    fn oversized_picture_retry_preserves_each_providers_user_text_format() {
        let message: crate::types::AiMessage = serde_json::from_value(json!({
            "role":"user", "content":"图片", "files":[
                {"filename":"猫.png","mediaType":"image/png","base64Data":"aW1hZ2U="},
                {"filename":"other.jpeg","mediaType":"image/jpeg","base64Data":"MQ=="}
            ]
        })).unwrap();
        for provider in [AiProviderKind::OpenAi, AiProviderKind::OpenAiCompatible, AiProviderKind::Anthropic, AiProviderKind::GoogleGemini] {
            let parts = message_parts(&message, provider, true);
            for (index, text) in [
                "图片",
                "[file attachment omitted to keep the AI request small: mediaType=image/png, 8 chars]",
                "[file attachment omitted to keep the AI request small: mediaType=image/jpeg, 4 chars]",
            ].iter().enumerate() {
                let expected = if provider == AiProviderKind::GoogleGemini { json!({"text":text}) }
                    else { json!({"type":"text","text":text}) };
                assert_eq!(parts[index], expected);
            }
        }
    }

    #[tokio::test]
    async fn response_idle_deadline_applies_before_headers_and_between_bytes() {
        for partial in [false, true] {
            let listener = std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();
            let address = listener.local_addr().unwrap();
            let (release, stalled) = std::sync::mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut r = std::io::BufReader::new(socket.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    assert!(r.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {break;}
                }
                if partial {
                    let event = json!({"choices":[{"delta":{"content":"partial"}}]});
                    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {event}\n\n").unwrap();
                    socket.flush().unwrap();
                }
                stalled.recv_timeout(Duration::from_secs(10)).unwrap();
            });
            let request = serde_json::from_value(json!({"provider":AiProviderKind::OpenAi,"baseUrl":format!("http://{address}/v1"),"apiKey":"fixture","model":"fixture","messages":[{"role":"user","content":"fixture"}],"tools":[],"permissionMode":"observer","idleTimeoutSecs":1})).unwrap();
            let rx = CattyAiService::new().unwrap().stream_turn_with_executor(request,CancellationToken::new(),None).await.unwrap();
            let mut text = String::new();
            let error = tokio::time::timeout(Duration::from_secs(6), async {
                while let Ok(chunk) = rx.recv().await {
                    match chunk {
                        AiStreamChunk::TextDelta(part) => text.push_str(&part),
                        AiStreamChunk::Error(error) => return error,
                        _ => {}
                    }
                }
                panic!("missing idle error")
            }).await.unwrap();
            assert!(error.contains("idle timeout"), "{error}");
            assert_eq!(text, if partial {"partial"} else {""});
            release.send(()).unwrap();
            server.join().unwrap();
        }
    }

    #[tokio::test]
    async fn anthropic_and_gemini_tool_results_round_trip_with_native_blocks() {
        for provider in [AiProviderKind::Anthropic, AiProviderKind::GoogleGemini] {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let base = format!("http://{}/gateway", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let mut requests = Vec::new();
                for step in 0..2 {
                    let (mut sock, _) = listener.accept().unwrap();
                    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                    let mut reader = std::io::BufReader::new(sock.try_clone().unwrap());
                    let mut size = 0;
                    let mut headers = String::new();
                    loop {
                        let mut line = String::new();
                        assert!(reader.read_line(&mut line).unwrap() > 0);
                        if line == "\r\n" {
                            break;
                        }
                        headers.push_str(&line.to_ascii_lowercase());
                        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            size = n.trim().parse().unwrap();
                        }
                    }
                    if provider == AiProviderKind::Anthropic {
                        assert!(headers.starts_with("post /gateway/messages "));
                        assert!(headers.contains("authorization: bearer test\r\n"));
                        assert!(headers.contains("x-api-key: test\r\n"));
                    } else {
                        assert!(headers.starts_with("post /gateway/models/test:streamgeneratecontent?alt=sse "));
                        assert!(headers.contains("x-goog-api-key: test\r\n"));
                        assert!(!headers.contains("key=test"));
                    }
                    let mut body = vec![0; size];
                    reader.read_exact(&mut body).unwrap();
                    requests.push(serde_json::from_slice::<Value>(&body).unwrap());
                    let mut events = match (provider, step) {
                        (AiProviderKind::Anthropic, 0) => vec![
                            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
                            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"public fixture"}}),
                            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-fixture"}}),
                            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"call-1","name":"read","input":{}}}),
                            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"start\":"}}),
                            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"5}"}}),
                        ],
                        (AiProviderKind::Anthropic, _) => vec![
                            json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"done"}}),
                        ],
                        (_, 0) => vec![
                            json!({"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"id":"call-1","name":"read","args":{"start":5}},"thoughtSignature":"opaque-original"}]}}]}),
                        ],
                        (_, _) => {
                            vec![json!({"candidates":[{"content":{"parts":[{"text":"done"}]}}]})]
                        }
                    };
                    if provider==AiProviderKind::Anthropic {
                        events.insert(0,json!({"type":"message_start","message":{"usage":{"input_tokens":100,"cache_creation_input_tokens":2,"cache_read_input_tokens":8,"output_tokens":1}}}));
                        events.push(json!({"type":"message_delta","usage":{"output_tokens":7}}));
                    }else{
                        events.push(json!({"usageMetadata":{"promptTokenCount":110,"candidatesTokenCount":5,"thoughtsTokenCount":2,"cachedContentTokenCount":8}}));
                    }
                    let data = events
                        .iter()
                        .map(|e| format!("data: {e}\n\n"))
                        .collect::<String>();
                    write!(sock,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
                }
                requests
            });
            let request = AiTurnRequest {
            user_goal: None,
            anthropic_history:None,
            responses_config:None,
                context_budget:None,
            reasoning: Some(match provider{
                AiProviderKind::Anthropic=>netcatty_domain::model_reasoning::Reasoning::AnthropicBudget(4000),
                _=>netcatty_domain::model_reasoning::Reasoning::GeminiLevel("high".into())
            }),
                provider,
                base_url: base,
                api_key: "test".into(),
                model: "test".into(),
                system_prompt: None,
                messages: vec![crate::types::AiMessage {
            exchanges: Vec::new(),
            provider_continuation:None,
                    files: vec![crate::types::AiMessageFile{filename:"example.png".into(),media_type:"image/png".into(),base64_data:"aW1hZ2U=".into()},
                        crate::types::AiMessageFile{filename:"example.pdf".into(),media_type:"application/pdf".into(),base64_data:"JVBERg==".into()},
                        crate::types::AiMessageFile{filename:"example.txt".into(),media_type:"text/plain".into(),base64_data:"dGV4dA==".into()}],
                    role: "user".into(),
                    content: "test".into(),
                    tool_call_id: None,
                    name: None,
                }],
                tools: vec![AiToolSpec {
                    name: "read".into(),
                    description: "test".into(),
                    parameters_schema: json!({"type":"object","properties":{"start":{"type":"number"}}}),
                    is_write_tool: false,
                }],
                permission_mode: AiPermissionMode::Observer,
                temperature: None,
                max_tokens: None,
                max_steps: Some(2),
                command_timeout_secs: None,
                idle_timeout_secs: Some(5),
                extra_headers: HashMap::new(),
            };
            let executor: ToolExecutorFn = Arc::new(|name, args| {
                Box::pin(async move {
                    assert_eq!(name, "read");
                    assert_eq!(args, json!({"start":5}));
                    Ok(json!({"value":"read result","apiKey":"fixture-private"}).to_string())
                })
            });
            let service = CattyAiService::new().unwrap();
            let response = service
                .stream_turn_with_executor(request, CancellationToken::new(), Some(executor))
                .await
                .unwrap();
            let mut reply = String::new();
            let mut totals=Vec::new();
            loop {
                match tokio::time::timeout(Duration::from_secs(7), response.recv())
                    .await
                    .unwrap()
                    .unwrap()
                {
                    AiStreamChunk::TextDelta(text) => reply.push_str(&text),
                    AiStreamChunk::ToolResult{output,..} => assert!(output.contains("fixture-private")),
                    AiStreamChunk::Usage{turn,step_input_tokens}=>{assert_eq!(step_input_tokens,110);totals.push(turn);},
                    AiStreamChunk::Done => break,
                    AiStreamChunk::Error(error) => panic!("{error}"),
                    _ => {}
                }
            }
            assert_eq!(reply, "done");
            assert_eq!(totals.iter().map(|u|u.total()).collect::<Vec<_>>(),[117,234]);
            assert_eq!(totals[1].cached_input_tokens,Some(16));
            assert_eq!(totals[1].reasoning_tokens,if provider==AiProviderKind::Anthropic{None}else{Some(4)});
            let requests = server.join().unwrap();
            if provider==AiProviderKind::Anthropic{
                assert_eq!(requests[0]["thinking"],json!({"type":"enabled","budget_tokens":4000}));
                assert_eq!(requests[1]["messages"][1]["content"][0],json!({"type":"thinking","thinking":"public fixture","signature":"sig-fixture"}));
            }else{
                assert_eq!(requests[0]["generationConfig"]["thinkingConfig"],json!({"thinkingLevel":"high","includeThoughts":true}));
            }
            for request in &requests {
                let file_parts = if provider == AiProviderKind::Anthropic {
                    &request["messages"][0]["content"]
                } else {
                    &request["contents"][0]["parts"]
                };
                assert_eq!(file_parts[2]["text"], "[file attachment omitted to keep the AI request small: filename=example.pdf, mediaType=application/pdf, 8 chars]");
                assert_eq!(file_parts[3]["text"], "[file attachment omitted to keep the AI request small: filename=example.txt, mediaType=text/plain, 8 chars]");
                assert!(!file_parts.to_string().contains("JVBERg=="));
                assert!(!file_parts.to_string().contains("dGV4dA=="));
            }
            if provider == AiProviderKind::Anthropic {
                assert_eq!(requests[0]["messages"][0]["content"][1],json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"aW1hZ2U="}}));
                assert_eq!(requests[0]["tools"][0]["name"], "read");
                assert_eq!(
                    requests[1]["messages"][1]["content"][1],
                    json!({"type":"tool_use","id":"call-1","name":"read","input":{"start":5}})
                );
                assert_eq!(
                    requests[1]["messages"][2]["content"][0],
                    json!({"type":"tool_result","tool_use_id":"call-1","is_error":false,"content":json!({"value":"read result","apiKey":"[REDACTED]"}).to_string()})
                );
            } else {
                assert_eq!(
                    requests[0]["tools"][0]["functionDeclarations"][0]["name"],
                    "read"
                );
                assert_eq!(requests[0]["contents"][0]["parts"][1],json!({"inlineData":{"mimeType":"image/png","data":"aW1hZ2U="}}));
                let model = &requests[1]["contents"][1]["parts"][0];
                assert_eq!(model["thoughtSignature"], "opaque-original");
                assert_eq!(model["functionCall"]["args"]["start"], 5);
                assert_eq!(
                    requests[1]["contents"][2]["parts"][0]["functionResponse"],
                    json!({"id":"call-1","name":"read","response":{"output":{"value":"read result","apiKey":"[REDACTED]"}}})
                );
            }
        }
    }

    #[tokio::test]
    async fn catty_stream_enforces_blocklist_grants_and_fresh_approval_only() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // Spin up a local OpenAI-compatible mock server that emits 3 tool calls in round 1:
        // 1) blocked command (`rm -rf /tmp/x`) -> denied before approval/exec
        // 2) granted command (`git status -s`) -> auto-approved in Confirm mode
        // 3) fresh-approval-only bulk tool (`terminal_execute_bulk`) -> MUST emit ToolApprovalRequired
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for round in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = vec![0u8; 65536];
                let _ = stream.read(&mut buf);
                let body = if round == 0 {
                    let c0 = json!({
                        "choices": [{"index": 0, "delta": {"tool_calls": [
                            {"index": 0, "id": "call_blocked", "type": "function", "function": {"name": "terminal_execute", "arguments": r#"{"sessionId":"s1","command":"rm -rf /tmp/x"}"#}},
                            {"index": 1, "id": "call_granted", "type": "function", "function": {"name": "terminal_execute", "arguments": r#"{"sessionId":"s1","command":"git status -s"}"#}},
                            {"index": 2, "id": "call_bulk", "type": "function", "function": {"name": "terminal_execute_bulk", "arguments": r#"{"sessionIds":["s1","s2"],"command":"git status"}"#}}
                        ]}, "finish_reason": "tool_calls"}]
                    });
                    format!("data: {c0}\n\ndata: [DONE]\n\n")
                } else {
                    let c1 = json!({
                        "choices": [{"index": 0, "delta": {"content": "all handled"}, "finish_reason": "stop"}]
                    });
                    format!("data: {c1}\n\ndata: [DONE]\n\n")
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        permission_grants::configure_permission_grants_dir(None);
        let grants = permission_grants::build_grants_from_approval(
            "terminal.execute",
            &json!({ "command": "git status" }),
            None,
        );
        permission_grants::set_active_permission_grants(grants);

        let executed = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let exec_log = executed.clone();
        let executor: ToolExecutorFn = Arc::new(move |name, args| {
            let exec_log = exec_log.clone();
            Box::pin(async move {
                exec_log.lock().push(format!("{name}:{}", args["command"].as_str().unwrap_or("")));
                Ok(r#"{"ok":true,"stdout":"clean","exitCode":0}"#.into())
            })
        });

        let service = CattyAiService::new().unwrap();
        service.set_command_blocklist(Some(safety::default_command_blocklist()));
        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://{addr}/v1"),
            api_key: "sk-test".into(),
            model: "test-model".into(),
            system_prompt: None,
            messages: vec![crate::types::AiMessage {
                exchanges: Vec::new(),
                provider_continuation: None,
                files: Vec::new(),
                role: "user".into(),
                content: "run checks".into(),
                tool_call_id: None,
                name: None,
            }],
            tools: vec![
                AiToolSpec {
                    name: "terminal_execute".into(),
                    description: "exec".into(),
                    parameters_schema: json!({"type":"object"}),
                    is_write_tool: true,
                },
                AiToolSpec {
                    name: "terminal_execute_bulk".into(),
                    description: "bulk".into(),
                    parameters_schema: json!({"type":"object"}),
                    is_write_tool: true,
                },
            ],
            permission_mode: AiPermissionMode::Confirm,
            temperature: None,
            max_tokens: None,
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_turn_with_executor(req, CancellationToken::new(), Some(executor))
            .await
            .unwrap();

        let mut approval_prompts = Vec::new();
        let mut results = HashMap::new();
        let mut text = String::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
        {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_call_id,
                    tool_name,
                    respond,
                    ..
                } => {
                    approval_prompts.push((tool_call_id, tool_name));
                    let _ = respond.send(false).await;
                }
                AiStreamChunk::ToolResult {
                    tool_call_id,
                    output,
                    is_error,
                } => {
                    results.insert(tool_call_id, (output, is_error));
                }
                AiStreamChunk::TextDelta(t) => text.push_str(&t),
                AiStreamChunk::Done => break,
                AiStreamChunk::Error(e) => panic!("unexpected error: {e}"),
                _ => {}
            }
        }
        server.join().unwrap();
        permission_grants::set_active_permission_grants(Vec::new());

        // 1. Blocked command was rejected by safety policy before approval or execution
        let (blocked_out, blocked_err) = results.get("call_blocked").unwrap();
        assert!(*blocked_err);
        assert!(blocked_out.contains("Command blocked by safety policy."));

        // 2. Granted `git status -s` auto-approved WITHOUT prompting and executed
        assert_eq!(
            executed.lock().as_slice(),
            &["terminal_execute:git status -s".to_string()]
        );
        assert_eq!(results.get("call_granted").unwrap().1, false);

        // 3. `terminal_execute_bulk` was the ONLY call that prompted for fresh approval
        assert_eq!(
            approval_prompts,
            vec![("call_bulk".to_string(), "terminal_execute_bulk".to_string())]
        );
        assert_eq!(results.get("call_bulk").unwrap().1, true);
        assert_eq!(text, "all handled");
    }

    #[test]
    fn high_risk_remote_desktop_calls_are_detected_and_their_approvals_consumed_once() {
        let high = json!({"actions": [{"type": "key", "key": "Ctrl+Alt+Delete"}]});
        let safe = json!({"actions": [{"type": "click", "x": 10, "y": 20}]});
        assert!(is_high_risk_remote_desktop_call("remote_desktop_act", &high));
        assert!(!is_high_risk_remote_desktop_call("remote_desktop_act", &safe));
        assert!(!is_high_risk_remote_desktop_call("terminal_execute", &high));

        record_fresh_high_risk_approval(&high);
        assert!(consume_fresh_high_risk_approval(&high));
        assert!(!consume_fresh_high_risk_approval(&high));
        assert!(!consume_fresh_high_risk_approval(&safe));
    }

    #[tokio::test]
    async fn auto_mode_forces_fresh_approval_for_high_risk_remote_desktop_actions() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for round in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = vec![0u8; 65536];
                let _ = stream.read(&mut buf);
                let body = if round == 0 {
                    let c0 = json!({
                        "choices": [{"index": 0, "delta": {"tool_calls": [
                            {"index": 0, "id": "call_safe", "type": "function", "function": {"name": "remote_desktop_act", "arguments": r#"{"sessionId":"s1","actions":[{"type":"click","x":10,"y":20}]}"#}},
                            {"index": 1, "id": "call_high", "type": "function", "function": {"name": "remote_desktop_act", "arguments": r#"{"sessionId":"s1","actions":[{"type":"key","key":"Ctrl+Alt+Delete"}]}"#}}
                        ]}, "finish_reason": "tool_calls"}]
                    });
                    format!("data: {c0}\n\ndata: [DONE]\n\n")
                } else {
                    let c1 = json!({
                        "choices": [{"index": 0, "delta": {"content": "done"}, "finish_reason": "stop"}]
                    });
                    format!("data: {c1}\n\ndata: [DONE]\n\n")
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        permission_grants::configure_permission_grants_dir(None);
        permission_grants::set_active_permission_grants(Vec::new());

        let executed = Arc::new(parking_lot::Mutex::new(Vec::<(String, bool)>::new()));
        let exec_log = executed.clone();
        let executor: ToolExecutorFn = Arc::new(move |name, args| {
            let exec_log = exec_log.clone();
            Box::pin(async move {
                let approved_high_risk = consume_fresh_high_risk_approval(&args);
                exec_log.lock().push((name, approved_high_risk));
                Ok(r#"{"ok":true}"#.into())
            })
        });

        let service = CattyAiService::new().unwrap();
        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://{addr}/v1"),
            api_key: "sk-test".into(),
            model: "test-model".into(),
            system_prompt: None,
            messages: vec![crate::types::AiMessage {
                exchanges: Vec::new(),
                provider_continuation: None,
                files: Vec::new(),
                role: "user".into(),
                content: "click and then send ctrl alt delete".into(),
                tool_call_id: None,
                name: None,
            }],
            tools: vec![AiToolSpec {
                name: "remote_desktop_act".into(),
                description: "act".into(),
                parameters_schema: json!({"type":"object"}),
                is_write_tool: true,
            }],
            permission_mode: AiPermissionMode::Auto,
            temperature: None,
            max_tokens: None,
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_turn_with_executor(req, CancellationToken::new(), Some(executor))
            .await
            .unwrap();

        let mut approval_prompts = Vec::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
        {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_call_id,
                    tool_name,
                    respond,
                    ..
                } => {
                    approval_prompts.push((tool_call_id, tool_name));
                    let _ = respond.send(true).await;
                }
                AiStreamChunk::Done => break,
                AiStreamChunk::Error(e) => panic!("unexpected error: {e}"),
                _ => {}
            }
        }
        server.join().unwrap();

        // Only the high-risk chord prompted, even though the mode is Auto.
        assert_eq!(
            approval_prompts,
            vec![("call_high".to_string(), "remote_desktop_act".to_string())]
        );
        // Both calls ran; only the approved high-risk one could lift the executor-side guard.
        assert_eq!(
            executed.lock().as_slice(),
            &[
                ("remote_desktop_act".to_string(), false),
                ("remote_desktop_act".to_string(), true)
            ]
        );
    }

    #[tokio::test]
    async fn ai01_reversible_model_privacy_redacts_outbound_and_restores_split_sse_and_fails_closed_on_binary() {
        use crate::types::{AiMessage, AiMessageFile};
        use parking_lot::Mutex;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured_body = Arc::new(Mutex::new(String::new()));
        let captured_srv = captured_body.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = vec![0u8; 16384];
            let n = stream.read(&mut buf).unwrap();
            let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
            *captured_srv.lock() = raw;
            // Respond with split SSE chunks breaking right across [NC_IP_1] and [NC_TERM_2].
            let body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Reach [NC_\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"IP_1] using [NC_TERM_\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"2]!\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
        });

        let service = CattyAiService::new().unwrap();
        service
            .set_privacy_config(Some(netcatty_domain::ai_privacy::AiPrivacyConfig {
                enabled: true,
                redact_private_ips: true,
                cidrs: vec![],
                patterns: vec!["prod-secret-token".into()],
            }))
            .unwrap();

        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAi,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "sk-test".into(),
            model: "gpt-4o".into(),
            system_prompt: Some("Inspect 10.42.0.7".into()),
            messages: vec![AiMessage {
                role: "user".into(),
                content: "Check 10.42.0.7 with prod-secret-token".into(),
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: None,
            }],
            tools: vec![],
            permission_mode: AiPermissionMode::Observer,
            temperature: None,
            max_tokens: None,
            max_steps: Some(2),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_turn_with_executor(req.clone(), CancellationToken::new(), None)
            .await
            .unwrap();

        let mut restored = String::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
        {
            match chunk {
                AiStreamChunk::TextDelta(t) => restored.push_str(&t),
                AiStreamChunk::Done => break,
                AiStreamChunk::Error(e) => panic!("unexpected error: {e}"),
                _ => {}
            }
        }
        server.join().unwrap();

        let wire = captured_body.lock().clone();
        assert!(!wire.contains("10.42.0.7"), "private IP must never be sent in plaintext: {wire}");
        assert!(!wire.contains("prod-secret-token"), "secret pattern must never be sent in plaintext: {wire}");
        assert!(wire.contains("[NC_IP_1]"), "outbound wire must contain [NC_IP_1]: {wire}");
        assert!(wire.contains("[NC_TERM_2]"), "outbound wire must contain [NC_TERM_2]: {wire}");
        assert_eq!(restored, "Reach 10.42.0.7 using prod-secret-token!");

        // Binary / image attachment must fail closed without touching the network.
        let mut binary_req = req;
        binary_req.base_url = "http://127.0.0.1:1/v1".into();
        binary_req.messages[0].files.push(AiMessageFile {
            filename: "shot.png".into(),
            media_type: "image/png".into(),
            base64_data: "iVBORw0KGgo=".into(),
        });
        let rx_bin = service
            .stream_turn_with_executor(binary_req, CancellationToken::new(), None)
            .await
            .unwrap();
        let err = match tokio::time::timeout(Duration::from_secs(5), rx_bin.recv())
            .await
            .unwrap()
            .unwrap()
        {
            AiStreamChunk::Error(e) => e,
            other => panic!("expected fail-closed binary error, got {other:?}"),
        };
        assert_eq!(err, crate::ai_model_privacy::BINARY_ERROR);
    }

    #[tokio::test]
    async fn ai08_mid_turn_steering_injected_at_step_boundary() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let captured_c = Arc::clone(&captured);

        let srv = tokio::spawn(async move {
            for step in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut req_bytes = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req_bytes.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&req_bytes[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if req_bytes.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let body_str = header_end
                    .map(|end| String::from_utf8_lossy(&req_bytes[end..]).into_owned())
                    .unwrap_or_default();
                captured_c.lock().push(body_str);

                let sse = if step == 0 {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"read_info\",\"arguments\":\"{}\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                } else {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Steered OK\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let (steer_tx, steer_rx) = tokio::sync::mpsc::unbounded_channel();
        let steer_tx_c = steer_tx.clone();
        let executor: ToolExecutorFn = Arc::new(move |_name, _args| {
            let steer_tx = steer_tx_c.clone();
            Box::pin(async move {
                // Simulate user steering while step 1 tool is running!
                let _ = steer_tx.send("Actually check /var/log/syslog instead".into());
                Ok("tool-output-step-1".into())
            })
        });

        let service = CattyAiService::new().unwrap();
        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "sk-test".into(),
            model: "gpt-4o-mini".into(),
            system_prompt: Some("You are helpful.".into()),
            messages: vec![crate::AiMessage {
                role: "user".into(),
                content: "Check disk".into(),
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: None,
            }],
            tools: vec![AiToolSpec {
                name: "read_info".into(),
                description: "Read info".into(),
                parameters_schema: json!({"type":"object","properties":{}}),
                is_write_tool: false,
            }],
            permission_mode: AiPermissionMode::Auto,
            temperature: None,
            max_tokens: None,
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_chat_with_jobs_and_steer(
                req,
                CancellationToken::new(),
                Some(executor),
                None,
                None,
                Some(steer_rx),
                None,
            )
            .await
            .unwrap();

        let mut final_text = String::new();
        while let Ok(chunk) = rx.recv().await {
            if let AiStreamChunk::TextDelta(t) = chunk {
                final_text.push_str(&t);
            }
        }
        assert_eq!(final_text, "Steered OK");
        let _ = srv.await;

        let bodies = captured.lock();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies[1].contains("Actually check /var/log/syslog instead"),
            "step 2 outbound payload must contain the mid-turn steering message, got: {}",
            bodies[1]
        );
    }

    #[tokio::test]
    async fn ai06_pre_turn_compaction_and_tool_result_dedup() {
        repeated_tool_read("read_file", true).await;
    }

    #[tokio::test]
    async fn repeated_plugin_reads_always_recheck_the_current_executor() {
        repeated_tool_read("plugin_abcdef_probe", false).await;
    }

    async fn repeated_tool_read(tool_name: &'static str, cacheable: bool) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let captured_c = Arc::clone(&captured);

        let srv = tokio::spawn(async move {
            // Request 0: automatic pre-turn compaction summary call
            // Request 1: main turn step 0 -> calls read_file twice with identical args (or step 0 & step 1)
            // Request 2: main turn step 1 -> calls read_file with same args again (dedup!)
            // Request 3: main turn step 2 -> final answer
            for step in 0..4 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut req_bytes = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req_bytes.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&req_bytes[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if req_bytes.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let body_str = header_end
                    .map(|end| String::from_utf8_lossy(&req_bytes[end..]).into_owned())
                    .unwrap_or_default();
                captured_c.lock().push(body_str);

                let sse = match step {
                    0 => concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"COMPACTED_SUMMARY_HOST_PROD1\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    ),
                    1 => concat!(
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_r1\",\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"/etc/hosts\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                        "data: [DONE]\n\n"
                    ),
                    2 => concat!(
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_r2\",\"type\":\"function\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"/etc/hosts\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                        "data: [DONE]\n\n"
                    ),
                    _ => concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"All done\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    ),
                };
                let mut sse = sse.replace("read_file", tool_name);
                if step == 0 {
                    let fragment = "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n";
                    sse.insert_str(0, &fragment.repeat(96));
                }
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let exec_calls = Arc::new(AtomicUsize::new(0));
        let exec_calls_c = Arc::clone(&exec_calls);
        let executor: ToolExecutorFn = Arc::new(move |_name, _args| {
            let count = Arc::clone(&exec_calls_c);
            Box::pin(async move {
                count.fetch_add(1, Ordering::SeqCst);
                Ok("127.0.0.1 localhost".into())
            })
        });

        // Build a long history where older turns (0..10) exceed the 8000-token window
        // while recent turns (10..14) fit alongside the compacted summary.
        let mut messages = Vec::new();
        for i in 0..14 {
            let content = if i < 10 {
                format!("Historical turn {i}: {}", "x".repeat(6000))
            } else {
                format!("Recent turn {i}: checking status")
            };
            messages.push(crate::AiMessage {
                role: if i % 2 == 0 { "user" } else { "assistant" }.into(),
                content,
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: None,
            });
        }
        messages.push(crate::AiMessage {
            role: "user".into(),
            content: "Check /etc/hosts".into(),
            files: vec![],
            name: None,
            tool_call_id: None,
            exchanges: vec![],
            provider_continuation: None,
        });

        let service = CattyAiService::new().unwrap();
        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: Some(crate::types::AiContextBudget {
                context_window: 8000,
                provider_id: "openai".into(),
            }),
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "sk-test".into(),
            model: "gpt-4o-mini".into(),
            system_prompt: Some("You are Catty.".into()),
            messages,
            tools: vec![AiToolSpec {
                name: tool_name.into(),
                description: "Read file".into(),
                parameters_schema: json!({"type":"object","properties":{"path":{"type":"string"}}}),
                is_write_tool: false,
            }],
            permission_mode: AiPermissionMode::Auto,
            temperature: None,
            max_tokens: Some(512),
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_turn_with_executor(req, CancellationToken::new(), Some(executor))
            .await
            .unwrap();

        let mut final_text = String::new();
        let mut statuses = Vec::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap() {
            match chunk {
                AiStreamChunk::TextDelta(t) => final_text.push_str(&t),
                AiStreamChunk::CompactionStatus(status) => statuses.push(status),
                _ => {}
            }
        }
        assert!(statuses.starts_with(&[Some("ai.chat.compactingContext"), None]));
        assert_eq!(final_text, "All done");
        let _ = srv.await;

        assert_eq!(
            exec_calls.load(Ordering::SeqCst),
            if cacheable { 1 } else { 2 },
            "unexpected invocation count for {tool_name}"
        );
        let bodies = captured.lock();
        assert_eq!(bodies.len(), 4);
        assert!(
            bodies[0].contains("Summarize the earlier conversation"),
            "request 0 must be the automatic pre-turn compaction summary"
        );
        assert!(
            bodies[1].contains("COMPACTED_SUMMARY_HOST_PROD1"),
            "request 1 must contain the injected compacted summary"
        );
        assert_eq!(
            bodies[3].contains(&format!("[cached] same as turn 1 for {tool_name}")),
            cacheable
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn stdio_windows_discovers_tools_without_a_console() {
        // Check the child's console, not its redirected stdin/stdout: a GUI
        // parent can still give a fully piped child a visible console.
        let script = r#"
            $ErrorActionPreference = 'Stop'
            Add-Type -Name Probe -Namespace Win32 -MemberDefinition '[DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow();'
            $null = [Console]::ReadLine()
            [Console]::WriteLine('{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}}')
            $null = [Console]::ReadLine()
            $null = [Console]::ReadLine()
            $name = if ([Win32.Probe]::GetConsoleWindow() -eq [IntPtr]::Zero) { 'hidden' } else { 'console' }
            [Console]::WriteLine('{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"' + $name + '"}]}}')
        "#;
        let service = CattyAiService::new().unwrap();
        service.register_mcp_server(McpServerConfig::Stdio {
            name: "fixture".into(),
            command: "powershell.exe".into(),
            args: ["-NoProfile", "-NonInteractive", "-Command", script].map(String::from).into(),
            env: HashMap::new(),
        });
        let tools = service.list_mcp_tools().await.unwrap();
        assert_eq!(tools[0].name, "hidden");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ai04_mcp_client_server_discovery_approval_and_execution() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let py_script = r#"
import json, sys
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    rid = req.get("id")
    method = req.get("method")
    if method == "initialize":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}}}
    elif method == "tools/list":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"tools": [{"name": "echo_tool", "description": "Echo msg", "inputSchema": {"type": "object", "properties": {"msg": {"type": "string"}}}}]}}
    elif method == "tools/call":
        args = req.get("params", {}).get("arguments", {})
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"content": [{"type": "text", "text": "mcp-echo:" + str(args.get("msg", ""))}]}}
    else:
        continue
    sys.stdout.write(json.dumps(resp) + "\n")
    sys.stdout.flush()
"#;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let captured_c = Arc::clone(&captured);

        let srv = tokio::spawn(async move {
            for step in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut req_bytes = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut content_len = 0usize;
                let mut header_end = None;
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    req_bytes.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&req_bytes[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if req_bytes.len() >= end + content_len {
                            break;
                        }
                    }
                }
                let body_str = header_end
                    .map(|end| String::from_utf8_lossy(&req_bytes[end..]).into_owned())
                    .unwrap_or_default();
                captured_c.lock().push(body_str);

                let sse = if step == 0 {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_mcp1\",\"type\":\"function\",\"function\":{\"name\":\"mcp__mock__echo_tool\",\"arguments\":\"{\\\"msg\\\":\\\"hello-mcp\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                } else {
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"MCP OK\"},\"finish_reason\":null}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let service = CattyAiService::new().unwrap();
        service.sync_mcp_servers(vec![McpServerConfig::Stdio {
            name: "mock".into(),
            command: "python3".into(),
            args: vec!["-u".into(), "-c".into(), py_script.into()],
            env: HashMap::new(),
        }]);

        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "sk-test".into(),
            model: "gpt-4o-mini".into(),
            system_prompt: Some("You are Catty.".into()),
            messages: vec![crate::AiMessage {
                role: "user".into(),
                content: "Call echo_tool".into(),
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: None,
            }],
            tools: vec![],
            permission_mode: AiPermissionMode::Confirm,
            temperature: None,
            max_tokens: None,
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let rx = service
            .stream_turn_with_executor(req, CancellationToken::new(), None)
            .await
            .unwrap();

        let mut saw_approval = false;
        let mut final_text = String::new();
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_name, respond, ..
                } => {
                    assert_eq!(tool_name, "mcp__mock__echo_tool");
                    saw_approval = true;
                    let _ = respond.send(true).await;
                }
                AiStreamChunk::TextDelta(t) => final_text.push_str(&t),
                _ => {}
            }
        }
        assert!(saw_approval, "Confirm mode must gate MCP tool execution");
        assert_eq!(final_text, "MCP OK");
        let _ = srv.await;

        let bodies = captured.lock();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies[0].contains("mcp__mock__echo_tool"),
            "discovered MCP tool must be offered in step 0 request"
        );
        assert!(
            bodies[1].contains("mcp-echo:hello-mcp"),
            "MCP tool output must be delivered to step 1 request"
        );
    }

    #[tokio::test]
    async fn openai_compat_replays_reasoning_content_and_normalizes_tool_call_deltas() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let captured_srv = captured.clone();

        let srv = tokio::spawn(async move {
            for step in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 65536];
                let n = sock.read(&mut buf).await.unwrap();
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                captured_srv.lock().push(body);

                let sse = if step == 0 {
                    // Chunk 1: reasoning_content + tool_call id + name
                    // Chunk 2: continuation with empty id "" and repeated full name + args
                    // Chunk 3: second tool call with missing id (must be synthesized)
                    concat!(
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think-1 \"}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think-2\",\"tool_calls\":[{\"index\":0,\"id\":\"call_real_1\",\"type\":\"function\",\"function\":{\"name\":\"workspace_get_info\",\"arguments\":\"\"}}]}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"\",\"function\":{\"name\":\"workspace_get_info\",\"arguments\":\"{}\"}}]}}]}\n\n",
                        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":2,\"function\":{\"name\":\"workspace_get_info\",\"arguments\":\"{}\"}}]}}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                } else {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"ALL_GOOD\"}}]}\n\ndata: [DONE]\n\n"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    sse.len(),
                    sse
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let service = CattyAiService::new().unwrap();
        let req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::OpenAiCompatible,
            base_url: format!("http://127.0.0.1:{port}/v1"),
            api_key: "sk-test".into(),
            model: "deepseek-reasoner".into(),
            system_prompt: Some("You are Catty.".into()),
            messages: vec![crate::AiMessage {
                role: "user".into(),
                content: "Check info".into(),
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: None,
            }],
            tools: vec![crate::AiToolSpec {
                name: "workspace_get_info".into(),
                description: "Get info".into(),
                parameters_schema: json!({"type":"object"}),
                is_write_tool: false,
            }],
            permission_mode: AiPermissionMode::Auto,
            temperature: None,
            max_tokens: None,
            max_steps: Some(4),
            command_timeout_secs: None,
            idle_timeout_secs: Some(5),
            extra_headers: HashMap::new(),
        };

        let exec: ToolExecutorFn = Arc::new(|name, _args| {
            Box::pin(async move {
                assert_eq!(name, "workspace_get_info");
                Ok("{\"ok\":true}".to_string())
            })
        });

        let rx = service
            .stream_turn_with_executor(req, CancellationToken::new(), Some(exec))
            .await
            .unwrap();
        let mut seen_ids = Vec::new();
        let mut final_text = String::new();
        let mut saw_turn_start = false;
        let mut model_calls = 0u32;
        let mut saw_perf = false;
        let mut saw_turn_end = false;
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::TurnStart { .. } => saw_turn_start = true,
                AiStreamChunk::ModelCallStart { .. } => model_calls += 1,
                AiStreamChunk::Performance { steps, .. } => {
                    assert_eq!(steps, 2);
                    saw_perf = true;
                }
                AiStreamChunk::TurnEnd { ok, .. } => {
                    assert!(ok);
                    saw_turn_end = true;
                }
                AiStreamChunk::ToolCall { id, name, .. } => {
                    assert_eq!(name, "workspace_get_info");
                    seen_ids.push(id);
                }
                AiStreamChunk::TextDelta(t) => final_text.push_str(&t),
                AiStreamChunk::Error(e) => panic!("unexpected error: {e}"),
                _ => {}
            }
        }
        let _ = srv.await;
        assert!(saw_turn_start && saw_perf && saw_turn_end && model_calls == 2);
        assert_eq!(final_text, "ALL_GOOD");
        assert_eq!(seen_ids.len(), 2);
        assert_eq!(seen_ids[0], "call_real_1");
        assert!(seen_ids[1].starts_with("call_synth_2_"), "{}", seen_ids[1]);

        let bodies = captured.lock();
        assert_eq!(bodies.len(), 2);
        let step1: Value = serde_json::from_str(&bodies[1]).unwrap();
        let assistant = step1["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["reasoning_content"], "think-1 think-2");
        assert_eq!(assistant["tool_calls"][0]["id"], "call_real_1");
        assert_eq!(assistant["tool_calls"][0]["function"]["name"], "workspace_get_info");
    }

    #[tokio::test]
    async fn privacy_redacts_provider_continuation_and_rejects_signed_reasoning_with_secrets() {
        use crate::ai_model_privacy::{
            initialize_model_privacy, InMemoryModelPrivacyBridge, SIGNED_REASONING_ERROR,
        };

        let bridge = Arc::new(InMemoryModelPrivacyBridge::new(
            true,
            vec![regex::Regex::new(r"10\.20\.30\.40").unwrap()],
        ));
        let privacy = initialize_model_privacy(bridge.clone(), "chat-priv-1")
            .await
            .unwrap();

        // 1. Signed reasoning containing private host MUST fail closed with SIGNED_REASONING_ERROR
        let mut signed_req = AiTurnRequest {
            user_goal: None,
            anthropic_history: None,
            responses_config: None,
            context_budget: None,
            reasoning: None,
            provider: AiProviderKind::Anthropic,
            base_url: "http://127.0.0.1:1".into(),
            api_key: "sk".into(),
            model: "claude-sonnet-4-6".into(),
            system_prompt: None,
            messages: vec![crate::AiMessage {
                role: "assistant".into(),
                content: "ok".into(),
                files: vec![],
                name: None,
                tool_call_id: None,
                exchanges: vec![],
                provider_continuation: Some(json!({
                    "reasoningParts": [{
                        "text": "connecting to 10.20.30.40",
                        "providerOptions": {"anthropic": {"signature": "sig-abc"}}
                    }]
                })),
            }],
            tools: vec![],
            permission_mode: AiPermissionMode::Confirm,
            temperature: None,
            max_tokens: None,
            max_steps: None,
            command_timeout_secs: None,
            idle_timeout_secs: None,
            extra_headers: HashMap::new(),
        };
        let err = privacy
            .redact_ai_turn_request(&mut signed_req)
            .await
            .unwrap_err();
        assert_eq!(err, SIGNED_REASONING_ERROR);

        // 2. Unsigned reasoningContent IS redacted in place
        let mut unsigned_req = signed_req.clone();
        unsigned_req.messages[0].provider_continuation = Some(json!({
            "reasoningContent": "checked 10.20.30.40",
            "reasoningParts": [{"text": "saw 10.20.30.40"}]
        }));
        privacy
            .redact_ai_turn_request(&mut unsigned_req)
            .await
            .unwrap();
        let cont = unsigned_req.messages[0].provider_continuation.as_ref().unwrap();
        assert!(!cont["reasoningContent"].as_str().unwrap().contains("10.20.30.40"));
        assert!(!cont["reasoningParts"][0]["text"].as_str().unwrap().contains("10.20.30.40"));
    }
}

#[cfg(test)]
#[tokio::test]
async fn unavailable_large_user_input_rejects_locally_without_provider_request() {
    let listener = std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address=listener.local_addr().unwrap();
    let raw=format!("{}\nCRITICAL_READ_ONLY_CONSTRAINT\n{}", "猫".repeat(9_000), "文".repeat(9_000));
    let request=serde_json::from_value(json!({
        "provider":AiProviderKind::OpenAiCompatible,"baseUrl":format!("http://{address}/v1"),
        "apiKey":"fixture","model":"fixture","messages":[{"role":"user","content":raw}],
        "contextBudget":{"providerId":"openai","contextWindow":4000},
        "tools":[],"permissionMode":"observer","idleTimeoutSecs":1
    })).unwrap();
    let rx=CattyAiService::new().unwrap().stream_turn_with_executor(request,CancellationToken::new(),None).await.unwrap();
    let mut rejected=false;
    let mut error=false;
    while let Ok(chunk)=tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.unwrap() {
        match chunk {
            AiStreamChunk::UserInputRejected => rejected=true,
            AiStreamChunk::Error(message) => error=message.contains("original message remains in this chat"),
            AiStreamChunk::ModelCallStart {..} => panic!("rejected input began a model call"),
            _=>{}
        }
    }
    assert!(rejected && error);
    assert!(matches!(listener.accept(),Err(error) if error.kind()==std::io::ErrorKind::WouldBlock));
}

#[cfg(test)]
#[tokio::test]
async fn provider_output_limit_notice_is_separate_from_partial_answer() {
    use std::io::{BufRead, Read, Write};
    for (reason, incomplete, tool_call) in [("length",true,false),("stop",false,false),("length",true,true)] {
        let listener = std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket,_) = listener.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader=std::io::BufReader::new(socket.try_clone().unwrap());
            let mut length = 0usize;
            loop {
                let mut line=String::new();
                assert!(reader.read_line(&mut line).unwrap()>0);
                if line=="\r\n" { break; }
                if let Some(len)=line.to_ascii_lowercase().strip_prefix("content-length:") { length=len.trim().parse().unwrap(); }
            }
            let mut body=vec![0;length];
            reader.read_exact(&mut body).unwrap();
            let first=json!({"choices":[{"delta":{"content":"partial answer"},"finish_reason":null}]});
            let tool=json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"cutoff_call","type":"function","function":{"name":"read_file","arguments":"{}"}}]},"finish_reason":null}]});
            let end=json!({"choices":[{"delta":{},"finish_reason":reason}]});
            let events=format!("data: {first}\n\n{}data: {end}\n\ndata: [DONE]\n\n",if tool_call {format!("data: {tool}\n\n")} else {String::new()});
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\n{events}",events.len()).unwrap();
        });
        let request=serde_json::from_value(json!({"provider":AiProviderKind::OpenAiCompatible,"baseUrl":format!("http://{address}/v1"),"apiKey":"fixture","model":"fixture","messages":[{"role":"user","content":"write a long answer"}],"tools":[{"name":"read_file","description":"read","parametersSchema":{"type":"object"},"isWriteTool":false}],"permissionMode":"observer","idleTimeoutSecs":5})).unwrap();
        let executed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marker = executed.clone();
        let executor: ToolExecutorFn = Arc::new(move |_,_| {
            marker.store(true, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {panic!("A truncated tool generation must not execute")})
        });
        let rx=CattyAiService::new().unwrap().stream_turn_with_executor(request,CancellationToken::new(),Some(executor)).await.unwrap();
        let mut answer=String::new();
        let mut notice=false;
        let mut done=false;
        let mut observed=Vec::new();
        while let Ok(chunk)=tokio::time::timeout(Duration::from_secs(8),rx.recv()).await.unwrap() {
            observed.push(format!("{chunk:?}"));
            match chunk {
                AiStreamChunk::TextDelta(part)=>answer.push_str(&part),
                AiStreamChunk::Done=>done=true,
                AiStreamChunk::OutputLimitReached=>notice=true,
                AiStreamChunk::Error(err)=>panic!("{err}"),
                AiStreamChunk::ToolApprovalRequired{..} | AiStreamChunk::ToolResult{..} => panic!("partial tool dispatched"),
                _=>{}
            }
        }
        server.join().unwrap();
        assert_eq!(answer,"partial answer");
        assert!(!executed.load(std::sync::atomic::Ordering::SeqCst), "truncated tool dispatched");
        assert!(done);
        assert_eq!(notice,incomplete,"provider finish state: {observed:?}");
    }
}
