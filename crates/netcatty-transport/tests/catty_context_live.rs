use netcatty_transport::{
    ai::{CattyAiService, ToolExecutorFn, ToolOutputProfile},
    AiAnthropicHistory, AiProviderKind, AiResponsesConfig, AiStreamChunk, AiTurnRequest,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

fn history() -> Vec<Value> {
    let mut messages:Vec<_>=(0..20).map(|i|json!({"role":if i%2==0{"user"}else{"assistant"},"content":format!("{}:{}",if i==0{"oldest"}else{"prior"},"猫 ".repeat(500))})).collect();
    messages.push(json!({"role":"user","content":"goal","files":[{"filename":"fixture.png","mediaType":"image/png","base64Data":"YQ=="}]}));
    messages
}

fn request(messages: Vec<Value>) -> AiTurnRequest {
    serde_json::from_value(json!({"provider":"open-ai-compatible","baseUrl":"","apiKey":"","model":"fixture","messages":messages,"tools":[{"name":"read","description":"fixture","parametersSchema":{}}],"permissionMode":"observer","contextBudget":{"providerId":"openai","contextWindow":8000},"maxTokens":1024,"maxSteps":5,"idleTimeoutSecs":5})).unwrap()
}

fn call(id: usize) -> Value {
    json!({"index":id,"id":format!("id-{id}"),"type":"function","function":{"name":"read","arguments":if id==0 {"{}".to_string()}else{json!({"n":id}).to_string()}}})
}

async fn exercise(
    mut req: AiTurnRequest,
    responses: Vec<Value>,
    output: String,
    with_handles: bool,
) -> (Vec<Value>, Vec<u64>, usize) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let expect_retry = responses.iter().any(|r| r == 413);
    req.base_url = format!("http://{}/v1", server.local_addr().unwrap());
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let task = std::thread::spawn(move || {
        let mut bodies = vec![];
        let mut responses = responses.into_iter().peekable();
        while responses.peek().is_some() {
            let (mut sock, _) = server.accept().unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut r = std::io::BufReader::new(sock.try_clone().unwrap());
            let mut size = 0;
            loop {
                let mut line = String::new();
                assert!(r.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap();
                }
            }
            let mut buf = vec![0; size];
            r.read_exact(&mut buf).unwrap();
            let body = serde_json::from_slice::<Value>(&buf).unwrap();
            if body.to_string().contains("Summarize the earlier conversation concisely") {
                // Test the local trim fallback independently of summary generation.
                write!(sock, "HTTP/1.1 400 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                continue;
            }
            bodies.push(body);
            let response = responses.next().unwrap();
            if response == "cancel" {
                token.cancel();
                break;
            }
            if let Some(status) = response.as_u64() {
                let data = if status == 400 {
                    r#"{"error":{"message":"invalid signature for thinking block"}}"#
                } else {
                    r#"{"error":{"message":"request too large"}}"#
                };
                write!(sock,"HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nRetry-After: 0\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
                continue;
            }
            let event = json!({"choices":[{"index":0,"delta":response,"finish_reason":if response["tool_calls"].is_array(){"tool_calls"}else{"stop"}}]});
            let data = if let Some(events) = response.as_array() {
                events.iter().map(|e| format!("data: {e}\n\n")).collect()
            } else {
                format!("data: {event}\n\ndata: [DONE]\n\n")
            };
            write!(sock,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).unwrap();
        }
        bodies
    });
    let count = Arc::new(AtomicUsize::new(0));
    let hits = count.clone();
    let exec: ToolExecutorFn = Arc::new(move |_, _| {
        hits.fetch_add(1, Ordering::SeqCst);
        let text = output.clone();
        Box::pin(async move { Ok(text) })
    });
    let dir = tempfile::tempdir().unwrap();
    let handles = with_handles
        .then(|| Arc::new(ToolOutputProfile::for_profile(dir.path()).turn("chat", 2000)));
    let rx = CattyAiService::new()
        .unwrap()
        .stream_chat_turn(req, cancel.clone(), Some(exec), handles)
        .await
        .unwrap();
    let mut snapshots = vec![];
    let mut completed = Vec::new();
    let mut done = false;
    let mut batches = 0;
    let mut in_batch = false;
    let mut status = None;
    let mut retried = false;
    while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .unwrap()
    {
        match chunk {
            AiStreamChunk::Error(s) if !cancel.is_cancelled() => panic!("{s}"),
            AiStreamChunk::ContextSnapshot { input, .. } => {
                assert!(status.is_none());
                snapshots.push(input);
                in_batch = false;
            }
            AiStreamChunk::ToolResult { .. } if !in_batch => {
                batches += 1;
                in_batch = true;
            }
            AiStreamChunk::ContextDelta { estimated, tool_step } => {
                assert!(completed.len() < snapshots.len());
                if tool_step {
                    assert!(estimated > 0);
                }
                completed.push(tool_step);
            }
            AiStreamChunk::CompactionStatus(key) => {
                assert_ne!(key.is_some(), status.is_some());
                retried |= key == Some("ai.chat.compactionRetry");
                status = key;
            }
            AiStreamChunk::Done => done = true,
            _ => (),
        }
    }
    assert_eq!(retried, expect_retry);
    assert_ne!(done, cancel.is_cancelled());
    if done {
        // Retries can produce another provisional snapshot, never another receipt.
        assert_eq!(completed.pop(), Some(false));
        assert!(completed.iter().all(|step| *step));
        assert_eq!(completed.len(), batches);
    }
    (
        task.join().unwrap(),
        snapshots,
        count.load(Ordering::SeqCst),
    )
}

fn estimate(request: &Value) -> u64 {
    let mut chars = 0;
    let mut images = 0;
    let mut previous_tool = false;
    for m in request["messages"].as_array().unwrap() {
        if m["role"] != "tool" || !previous_tool {
            chars += m["role"].as_str().unwrap().len();
        }
        previous_tool = m["role"] == "tool";
        if let Some(parts) = m["content"].as_array() {
            for p in parts {
                if p["type"] == "image_url" {
                    images += 1200;
                } else {
                    chars += p.to_string().encode_utf16().count();
                }
            }
        } else if let Some(s) = m["content"].as_str() {
            if m["role"] == "tool" {
                chars+=json!({"type":"tool-result","toolCallId":m["tool_call_id"],"toolName":"read","output":{"type":"text","value":s}}).to_string().encode_utf16().count();
            } else {
                chars += s.encode_utf16().count();
            }
        }
        for c in m["tool_calls"].as_array().into_iter().flatten() {
            let input: Value =
                serde_json::from_str(c["function"]["arguments"].as_str().unwrap()).unwrap();
            chars +=
                json!({"type":"tool-call","toolCallId":c["id"],"toolName":"read","input":input})
                    .to_string()
                    .encode_utf16()
                    .count();
        }
    }
    // The only CJK character in this fixture is 猫. Count it on the wire
    // independently from the production estimator.
    let cats = request["messages"].to_string().matches('猫').count();
    (((chars - cats) * 10).div_ceil(35)
        + (cats * 3).div_ceil(4)
        + images
        + json!({"tools":["read"]})
            .to_string()
            .len()
            .saturating_mul(10)
            .div_ceil(35)) as u64
}

#[tokio::test]
async fn three_live_requests_match_visible_snapshots() {
    let (bodies, snapshots, calls) = exercise(
        request(history()),
        vec![
            json!({"tool_calls":[call(0)]}),
            json!({"tool_calls":[call(1)]}),
            json!({"content":"done"}),
        ],
        "step ".repeat(600),
        false,
    )
    .await;
    assert_eq!(calls, 2);
    assert_eq!(snapshots.len(), 3);
    assert_eq!(snapshots, [4344, 4210, 4822]);
    for (i, body) in bodies.iter().enumerate() {
        let rows = body["messages"].as_array().unwrap();
        eprintln!(
            "step={i} rows={} snapshot={} wire_estimate={} results={}",
            rows.len(),
            snapshots[i],
            estimate(body),
            rows.iter().filter(|v| v["role"] == "tool").count()
        );
        assert_eq!(snapshots[i], estimate(body));
        assert_eq!(rows.len(), [7, 7, 9][i]);
        assert!(!body.to_string().contains("oldest:"));
        assert!(body.to_string().contains("image_url"));
        assert_eq!(rows.iter().filter(|v| v["role"] == "tool").count(), i);
        for (j, row) in rows.iter().enumerate().filter(|(_, v)| v["role"] == "tool") {
            assert_eq!(row["tool_call_id"], rows[j - 1]["tool_calls"][0]["id"]);
        }
    }
}

#[tokio::test]
async fn retries_do_not_rerun_tools_or_reintroduce_the_pruned_prefix() {
    let mut req = request(history());
    req.user_goal = Some("goal".into());
    let mut c = call(0);
    c["function"]["arguments"] = json!(r#"{"password":"synthetic_only"}"#);
    let (bodies, snapshots, calls) = exercise(
        req,
        vec![
            json!({"tool_calls":[c]}),
            json!(503),
            json!(413),
            json!({"content":"done"}),
        ],
        r#"{"apiKey":"synthetic_only","value":"ok"}"#.into(),
        false,
    )
    .await;
    assert_eq!(calls, 1);
    assert_eq!(snapshots.len(), 3);
    assert_eq!(bodies[1], bodies[2]);
    assert_eq!(snapshots[2], estimate(&bodies[3]));
    assert!(bodies[3].to_string().contains("attachment omitted"));
    assert!(!bodies[3].to_string().contains("image_url"));
    for b in &bodies[1..] {
        assert!(!b.to_string().contains("oldest:"));
        assert!(!b.to_string().contains("synthetic_only"));
        assert_eq!(b.to_string().matches("tool_call_id").count(), 1);
    }
}

#[tokio::test]
async fn removed_results_retain_one_live_handle_notice_after_the_tool_batch() {
    let mut req = request(vec![json!({"role":"user","content":"check"})]);
    req.context_budget.as_mut().unwrap().context_window = 1300;
    let body = (0..1500)
        .map(|n| format!("line {n} text\n"))
        .collect::<String>();
    let (bodies, snapshots, calls) = exercise(
        req,
        vec![
            json!({"tool_calls":[call(0)]}),
            json!({"tool_calls":[call(1)]}),
            json!({"content":"done"}),
        ],
        body,
        true,
    )
    .await;
    assert_eq!(calls, 2);
    let first = &bodies[1]["messages"][2]["content"];
    let id = first
        .as_str()
        .unwrap()
        .split_once("handleId=")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap();
    let last = bodies[2]["messages"].as_array().unwrap();
    assert_eq!(last[0]["tool_calls"][0]["id"], "id-1");
    assert_eq!(last[1]["tool_call_id"], "id-1");
    assert_eq!(
        last[2]["content"],
        format!("[Tool output handles available: {id}]")
    );
    assert_eq!(last.len(), 3);
    assert_eq!(snapshots[2], estimate(&bodies[2]));
}

#[tokio::test]
async fn cancelled_after_trim_does_not_execute_again() {
    let (_, _, calls) = exercise(
        request(history()),
        vec![json!({"tool_calls":[call(0)]}), json!("cancel")],
        "ok".into(),
        false,
    )
    .await;
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn short_input_and_indivisible_batch_preserve_wire_order() {
    let mut req = request(vec![json!({"role":"user","content":"goal"})]);
    req.context_budget.as_mut().unwrap().context_window = 512;
    let (bodies, snapshots, calls) = exercise(
        req,
        vec![
            json!({"tool_calls":[call(0),call(1)]}),
            json!({"content":"done"}),
        ],
        "many ".repeat(1300),
        false,
    )
    .await;
    assert_eq!(calls, 2);
    assert_eq!(
        bodies[0]["messages"],
        json!([{"role":"user","content":"goal"}])
    );
    assert_eq!(bodies[1]["messages"].as_array().unwrap().len(), 4);
    eprintln!("indivisible snapshots={snapshots:?}");
    assert_eq!(snapshots[1], estimate(&bodies[1]));
    assert!(snapshots[1] > 512);
}

#[tokio::test]
async fn signed_tool_rounds_follow_the_retained_prefix() {
    for (window, required, retry) in [
        (8000, false, false),
        (3000, false, false),
        (3000, true, false),
        (8000, false, true),
        (3000, true, true),
    ] {
        let mut req = request(vec![
            json!({"role":"user","content":"old"}),
            json!({"role":"assistant","content":"answer"}),
            json!({"role":"user","content":"goal"}),
        ]);
        req.provider = AiProviderKind::Anthropic;
        req.context_budget.as_mut().unwrap().context_window = window;
        req.anthropic_history = Some(AiAnthropicHistory {
            source: json!({"modelId":"fixture"}),
            strip_signed_history: false,
            require_signed_history: required,
        });
        let mut replies = vec![json!([
            {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"fixture","signature":"bound-signature"}},
            {"type":"content_block_start","index":1,"content_block":{"type":"redacted_thinking","data":"opaque-fixture"}},
            {"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"call","name":"read","input":{"start":1}}}
        ])];
        if retry {
            replies.push(json!(400));
        }
        replies.push(
            json!([{"type":"content_block_delta","delta":{"type":"text_delta","text":"done"}}]),
        );
        let (bodies, snapshots, calls) = exercise(req, replies, "result".repeat(900), false).await;
        assert_eq!(calls, 1);
        assert_eq!(snapshots.len(), bodies.len());
        if retry {
            assert!(snapshots[2] < snapshots[1]);
            assert!(bodies[1].to_string().contains("bound-signature"));
        }
        let body = bodies.last().unwrap().to_string();
        assert_eq!(
            body.contains("bound-signature"),
            (required || window == 8000) && !retry
        );
        assert!(body.contains("opaque-fixture"));
        assert_eq!(body.matches("\"tool_use_id\":\"call\"").count(), 1);
    }
}

#[tokio::test]
async fn gemini_and_responses_replay_only_prepared_calls_with_opaque_reasoning() {
    for gemini in [true, false] {
        let mut req = request(history());
        let replies = if gemini {
            req.provider = AiProviderKind::GoogleGemini;
            req.model = "gemini-3-pro".into();
            vec![
                json!([{"candidates":[{"content":{"parts":[{"functionCall":{"id":"call","name":"read","args":{"password":"synthetic_only"}},"thoughtSignature":"opaque-fixture"}]}}]}]),
                json!([{"candidates":[{"content":{"parts":[{"text":"done"}]}}]}]),
            ]
        } else {
            req.provider = AiProviderKind::OpenAi;
            req.responses_config = Some(AiResponsesConfig {
                source: json!({"modelId":"fixture"}),
                explicit_reasoning_effort: false,
            });
            vec![
                json!([{"type":"response.completed","response":{"output":[
                    {"type":"reasoning","id":"rs-1","encrypted_content":"opaque-fixture","summary":[]},
                    {"type":"message","content":[{"type":"output_text","text":"password=synthetic_only"}]},
                    {"type":"function_call","call_id":"call","name":"read","arguments":"{\"password\":\"synthetic_only\"}"}
                ]}}]),
                json!([{"type":"response.completed","response":{"output":[{"type":"message","content":[{"type":"output_text","text":"done"}]}]}}]),
            ]
        };
        let (bodies, snapshots, calls) =
            exercise(req, replies, r#"{"apiKey":"synthetic_only"}"#.into(), false).await;
        assert_eq!(calls, 1);
        assert_eq!(snapshots.len(), 2);
        let body = bodies[1].to_string();
        assert!(body.contains("opaque-fixture"));
        assert!(body.contains("[REDACTED]"));
        assert!(!body.contains("synthetic_only"));
        assert!(!body.contains("oldest:"));
        assert_eq!(
            body.matches(if gemini {
                "\"id\":\"call\""
            } else {
                "\"call_id\":\"call\""
            })
            .count(),
            2
        );
    }
}
