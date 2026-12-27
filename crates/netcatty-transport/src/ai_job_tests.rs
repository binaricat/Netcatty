use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

#[tokio::test]
#[ignore = "explicit live Ollama opt-in with one dedicated key on stdin"]
async fn live_catty_job_fifo_and_normal_done() {
    use session_queue::{reserve_session_slot, tail_id};
    assert_eq!(std::env::var("NETCATTY_LIVE_FIFO").as_deref(), Ok("1"));
    let mut key = String::new();
    std::io::stdin().read_line(&mut key).unwrap();
    assert!(!key.trim().is_empty());
    let request = serde_json::from_value(json!({
        "baseUrl":"https://ollama.com/v1", "provider":"open-ai-compatible",
        "model":"gpt-oss:20b", "apiKey":key.trim(), "permissionMode":"auto",
        "maxSteps":2, "maxTokens":512,
        "messages":[{"role":"user","content":"Call terminal_start exactly once with sessionId labfifo and command 'printf LAB'. This is a synthetic test. After the result reply only with the returned jobId. Do not call again."}],
        "tools":[{"name":"terminal_start","description":"Start a synthetic lab job", "isWriteTool":true,
            "parametersSchema":{"type":"object","properties":{
                "sessionId":{"type":"string","enum":["labfifo"]},
                "command":{"type":"string","enum":["printf LAB"]}},"required":["sessionId","command"]}}]
    })).expect("invalid synthetic request");
    let mut service = CattyAiService::new().unwrap();
    service.client = Client::builder().no_proxy().https_only(true)
        .redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let (entered, starts) = async_channel::unbounded();
    let (finish, release) = async_channel::bounded(1);
    let jobs: JobExecutorFn = Arc::new(move |action, args| {
        let release = release.clone();
        entered.try_send(()).unwrap();
        Box::pin(async move {
            assert!(matches!(action, JobAction::Start(JobPermission::Automatic)));
            assert!(args == json!({"sessionId":"labfifo","command":"printf LAB"}));
            release.recv().await.unwrap();
            Ok(json!({"ok":true,"jobId":"LAB714","status":"running"}).to_string())
        })
    });
    let ordinary: ToolExecutorFn = Arc::new(|_, _| panic!("unexpected executor"));
    let first = reserve_session_slot("labfifo");
    let original = tail_id("labfifo").unwrap();
    let rx = service.stream_chat_with_jobs(request, CancellationToken::new(), Some(ordinary), None, Some(jobs)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        let mut events = Vec::new();
        let mut text = String::new();
        let mut call = None;
        while let Ok(event) = rx.recv().await {
            match event {
                AiStreamChunk::ToolCall { id, name, .. } => {
                    assert!(name == "terminal_start" && !id.is_empty() && call.is_none());
                    call = Some(id);
                    while tail_id("labfifo") == Some(original) { tokio::task::yield_now().await; }
                    assert!(tail_id("labfifo").is_some() && starts.is_empty());
                    let mut last = reserve_session_slot("labfifo");
                    first.release();
                    starts.recv().await.unwrap();
                    let ready = last.ready();
                    tokio::pin!(ready);
                    assert!(tokio::time::timeout(Duration::from_millis(50), &mut ready).await.is_err());
                    finish.send(()).await.unwrap();
                    ready.await;
                    events.push("fifo");
                }
                AiStreamChunk::ToolResult { tool_call_id, is_error, .. } => {
                    assert!(!is_error && call.as_ref() == Some(&tool_call_id));
                    events.push("result");
                }
                AiStreamChunk::TextDelta(delta) => text.push_str(&delta),
                AiStreamChunk::Done => events.push("done"),
                AiStreamChunk::Error(_) | AiStreamChunk::MessageError(_) => panic!("provider error"),
                AiStreamChunk::StepBudgetExhausted { .. } | AiStreamChunk::ToolApprovalRequired { .. } => panic!("unexpected budget or prompt"),
                _ => {}
            }
        }
        assert_eq!(events, ["fifo", "result", "done"]);
        assert!(text.contains("LAB714") && starts.is_empty() && tail_id("labfifo").is_none());
    }).await.unwrap();
}

#[tokio::test]
async fn scoped_start_reviews_target_releases_fifo_and_reports_stopping_at_budget() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let sid = uuid::Uuid::new_v4().to_string();
    let session = sid.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 8192];
        stream.read(&mut buffer).unwrap();
        let calls: Vec<_> = ["terminal_start", "terminal_stop", "terminal_poll"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| {
                let args = if index == 0 {
                    json!({"sessionId":session,"command":"echo scoped"})
                } else {
                    json!({"jobId":"job-a"})
                };
                json!({"id":format!("job-call-{index}"), "index":index, "type":"function",
                       "function":{"name":name,"arguments":args.to_string()}})
            })
            .collect();
        let frame = json!({"choices":[{"index":0,"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}]});
        let body = format!("data: {frame}\n\ndata: [DONE]\n\n");
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
    });
    let tools = ["terminal_start", "terminal_stop", "terminal_poll"].map(|name| {
        json!({"name":name,"parametersSchema":{},"description":name,"isWriteTool":name!="terminal_poll"})
    });
    let request = serde_json::from_value(json!({
        "baseUrl":format!("http://{addr}/v1"), "provider":"open-ai-compatible",
        "model":"mock", "apiKey":"fixture", "permissionMode":"confirm", "maxSteps":1,
        "messages":[{"role":"user","content":"start and stop"}],
        "tools":tools
    }))
    .unwrap();
    let ordinary: ToolExecutorFn = Arc::new(|_, _| panic!("must not use generic executor"));
    let jobs: JobExecutorFn = Arc::new(move |action, args| {
        let sid = sid.clone();
        Box::pin(async move {
            Ok(match action {
                JobAction::Review => json!({"target":"Lab (localhost)"}),
                JobAction::Start(permission) => {
                    assert_eq!(permission, JobPermission::Manual);
                    assert_eq!(args["sessionId"], sid);
                    json!({"ok":true,"jobId":"job-a","status":"running"})
                }
                JobAction::Poll | JobAction::Stop => {
                    let mut slot = session_queue::reserve_session_slot(&sid);
                    tokio::time::timeout(Duration::from_secs(1), slot.ready())
                        .await
                        .unwrap();
                    json!({"ok":true,"jobId":"job-a","status":"stopping","completed":false})
                }
                JobAction::Active => json!(["job-a"]),
            }
            .to_string())
        })
    });
    let rx = CattyAiService::new()
        .unwrap()
        .stream_chat_with_jobs(
            request,
            CancellationToken::new(),
            Some(ordinary),
            None,
            Some(jobs),
        )
        .await
        .unwrap();
    let mut reviews = Vec::new();
    let mut count = 0;
    let mut active = Vec::new();
    while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
        .await
        .unwrap()
    {
        match chunk {
            AiStreamChunk::ToolApprovalRequired {
                tool_name, respond, ..
            } => {
                reviews.push(tool_name);
                respond.send(true).await.unwrap();
            }
            AiStreamChunk::ToolResult { is_error, .. } => {
                assert!(!is_error);
                count += 1;
            }
            AiStreamChunk::StepBudgetExhausted { active_jobs, .. } => active = active_jobs,
            AiStreamChunk::Error(err) => panic!("{err}"),
            _ => {}
        }
    }
    server.join().unwrap();
    assert_eq!(reviews, ["terminal_start", "netcatty/jobStart"]);
    assert_eq!(count, 3);
    assert_eq!(active, ["job-a"]);
}

#[test]
fn poll_cache_uses_absolute_output_and_terminal_status_not_timestamps() {
    let mut value =
        json!({"jobId":"j","output":"ok","status":"running","outputBaseOffset":0,"nextOffset":2});
    let first = poll_fingerprint(&value.to_string()).unwrap();
    value["updatedAt"] = json!(123);
    assert_eq!(Some(first), poll_fingerprint(&value.to_string()));
    for (key, change) in [
        ("status", json!("stopping")),
        ("output", json!("")),
        ("nextOffset", json!(4)),
        ("jobId", json!("other")),
    ] {
        let mut changed = value.clone();
        changed[key] = change;
        assert_ne!(Some(first), poll_fingerprint(&changed.to_string()));
    }
}
