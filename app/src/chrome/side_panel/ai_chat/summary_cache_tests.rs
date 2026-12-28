use super::*;
use std::io::{BufRead, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

// Native app runtime switch, not a transport-only mock: the same shared
// service executes real loopback SSE requests, and an actual same-panel
// select/new-chat transition must revoke the previous successful memo.
#[tokio::test]
async fn same_panel_chat_transitions_revoke_successful_summary() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut main_calls = 0;
        let mut summaries = 0;
        while main_calls < 4 && Instant::now() < deadline {
            let (mut socket, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(err) => panic!("{err}"),
            };
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let text = if request.to_string().contains("Summarize the earlier conversation") {
                summaries += 1;
                "complete recap PROJECT-P42; read only"
            } else {
                main_calls += 1;
                "reply"
            };
            let first = serde_json::json!({"choices":[{"delta":{"content":text},"finish_reason":null}]});
            let end = serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]});
            let events = format!("data: {first}\n\ndata: {end}\n\ndata: [DONE]\n\n");
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\n{events}", events.len()).unwrap();
        }
        assert_eq!(main_calls, 4);
        summaries
    });
    let rows: Vec<_> = (0..12).map(|i| serde_json::json!({
        "role":if i%2==0 {"user"} else {"assistant"},
        "content":if i==0 { format!("PROJECT-P42; read only {}", "old ".repeat(2500)) } else if i<10 { format!("old reply {i} {}", "long ".repeat(1200)) } else {"batch B4".to_owned()}
    })).chain(std::iter::once(serde_json::json!({"role":"user","content":"continue"}))).collect();
    let request: AiTurnRequest = serde_json::from_value(serde_json::json!({
        "provider":AiProviderKind::OpenAiCompatible,"baseUrl":format!("http://{address}/v1"),
        "apiKey":"fixture-only","model":"fixture","messages":rows,"tools":[],
        "userGoal":"PROJECT-P42; read only; batch B4",
        "contextBudget":{"providerId":"openai","contextWindow":8000},"maxTokens":512,
        "permissionMode":"observer","idleTimeoutSecs":5
    })).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let service = Arc::new(CattyAiService::new().unwrap());
    let mut panel = LiveAiPanelRuntime {
        summary_service: Arc::downgrade(&service),
        active_session_id: Some("fixture".into()),
        sessions: vec!["fixture","other"].into_iter().map(|id| LiveChatSession::from_record(serde_json::json!({
            "id":id,"title":id,"agentId":"catty","scope":{"type":"global"},"updatedAt":1,"messages":[]
        })).unwrap()).collect::<Vec<_>>().into(),
        ..Default::default()
    };
    for attempt in 0..4 {
        if attempt == 2 {
            panel.select_session("other");
            panel.select_session("fixture");
        } else if attempt == 3 {
            panel.show_blank_chat(AiAgentKind::Catty);
            panel.select_session("fixture");
        }
        assert_eq!(panel.active_session_id.as_deref(), Some("fixture"));
        let turn = service.for_scoped_chat_turn(None, "fixture", Some(profile.path()), "global:");
        let rx = turn.stream_turn_with_executor(request.clone(), CancellationToken::new(), None).await.unwrap();
        let mut reply = String::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap() {
            match chunk {
                AiStreamChunk::TextDelta(text) => reply.push_str(&text),
                AiStreamChunk::Error(error) => panic!("{error}"),
                _ => {}
            }
        }
        assert_eq!(reply,"reply");
    }
    assert_eq!(server.join().unwrap(),3,"first exact repeat reuses; switching away/back and new-chat each revoke");
}
