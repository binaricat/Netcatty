//! Failed automatic summaries are memoized for a bounded period. Keep only
//! fingerprints, not another copy of the user's private transcript.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Instant};

const TTL: Duration = Duration::from_secs(600);
const MAX_FAILURES: usize = 128;

#[derive(Default)]
pub(super) struct FailedSummaries(HashMap<[u8; 32], Instant>);

impl FailedSummaries {
    pub fn recent_failure(&mut self, key: [u8; 32]) -> bool {
        self.0.retain(|_, at| at.elapsed() < TTL);
        self.0.contains_key(&key)
    }

    pub fn record_failure(&mut self, key: [u8; 32]) {
        self.0.retain(|_, at| at.elapsed() < TTL);
        if self.0.len() >= MAX_FAILURES {
            if let Some(oldest) = self.0.iter().min_by_key(|(_, at)| *at).map(|(key, _)| *key) {
                self.0.remove(&oldest);
            }
        }
        self.0.insert(key, Instant::now());
    }
}

pub(super) fn fingerprint(
    chat: &str,
    request: &AiTurnRequest,
    input: &context_live::SummaryInput,
) -> [u8; 32] {
    // Exact normalized prefix and account/backend config. BTreeMap makes the
    // header representation stable across otherwise identical turns.
    let headers = request.extra_headers.iter().collect::<BTreeMap<_, _>>();
    let context = json!([
        chat,
        request.provider,
        request.base_url,
        request.model,
        request.api_key,
        headers,
        request.permission_mode,
        request.reasoning,
        request.context_budget,
        request.responses_config,
        request.anthropic_history
    ]);
    Sha256::new()
        .chain_update(context.to_string())
        .chain_update([0])
        .chain_update(input.transcript.as_bytes())
        .finalize()
        .into()
}

pub(super) fn valid_summary(out: &StepOutput, last_reply: &str) -> Option<String> {
    let trimmed = out.text.trim();
    if out.finish_reason != TitleFinishReason::Stop
        || !out.calls.is_empty()
        || trimmed.is_empty()
        || trimmed == last_reply.trim()
    {
        return None;
    }
    Some(trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_summary_recovery_rejects_partial_and_echo_and_expires() {
        let out = StepOutput {
            text: "last acknowledgement".into(),
            finish_reason: TitleFinishReason::Stop,
            ..Default::default()
        };
        assert!(valid_summary(&out, "last acknowledgement").is_none());
        let out = StepOutput {
            text: "partial recap".into(),
            finish_reason: TitleFinishReason::Length,
            ..Default::default()
        };
        assert!(valid_summary(&out, "last reply").is_none());
        let out = StepOutput {
            text: "complete summary".into(),
            finish_reason: TitleFinishReason::Stop,
            ..Default::default()
        };
        assert_eq!(
            valid_summary(&out, "last reply").as_deref(),
            Some("complete summary")
        );

        let mut cache = FailedSummaries::default();
        let prefix = [1; 32];
        assert!(!cache.recent_failure(prefix));
        cache.record_failure(prefix);
        assert!(cache.recent_failure(prefix));
        assert!(!cache.recent_failure([2; 32]));
        cache.0.insert(prefix, Instant::now() - TTL);
        assert!(!cache.recent_failure(prefix));
        for i in 0..=MAX_FAILURES {
            cache.record_failure([i as u8; 32]);
        }
        assert_eq!(cache.0.len(), MAX_FAILURES);
    }
}

#[cfg(test)]
#[tokio::test]
async fn failed_summary_recovery_real_stream_avoids_repeated_prefix_and_preserves_task() {
    use std::io::{BufRead, Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let captured = Arc::new(parking_lot::Mutex::new(Vec::<Value>::new()));
    let wire = captured.clone();
    let server = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut main_calls = 0;
        while main_calls < 4 && Instant::now() < deadline {
            let (mut socket, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(err) => panic!("{err}"),
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = std::io::BufReader::new(socket.try_clone().unwrap());
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let request: Value = serde_json::from_slice(&body).unwrap();
            let summary = request
                .to_string()
                .contains("Summarize the earlier conversation");
            wire.lock().push(request);
            let (text, reason) = if summary {
                ("incomplete recap", "length")
            } else {
                main_calls += 1;
                ("reply", "stop")
            };
            let first = json!({"choices":[{"delta":{"content":text},"finish_reason":null}]});
            let end = json!({"choices":[{"delta":{},"finish_reason":reason}]});
            let events = format!("data: {first}\n\ndata: {end}\n\ndata: [DONE]\n\n");
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\n{events}", events.len()).unwrap();
        }
        assert_eq!(main_calls, 4);
    });
    let mut rows = Vec::new();
    for i in 0..12 {
        let text = if i == 0 {
            format!(
                "PROJECT-P42 target HOST-X; read only {}",
                "old ".repeat(2500)
            )
        } else if i < 10 {
            format!("old reply {i} {}", "long ".repeat(1200))
        } else if i == 10 {
            "batch ID=B4".into()
        } else {
            "ack".into()
        };
        rows.push(json!({"role":if i%2==0 {"user"} else {"assistant"},"content":text}));
    }
    rows.push(json!({"role":"user","content":"continue"}));
    let request: AiTurnRequest = serde_json::from_value(json!({
        "provider":AiProviderKind::OpenAiCompatible,"baseUrl":format!("http://{address}/v1"),
        "apiKey":"fixture-only","model":"fixture","messages":rows,"tools":[],
        "userGoal":"Original user request: PROJECT-P42 target HOST-X; read only\nSubsequent user request: batch ID=B4",
        "contextBudget":{"providerId":"openai","contextWindow":8000},
        "maxTokens":512,"permissionMode":"observer","idleTimeoutSecs":5
    })).unwrap();
    let service = CattyAiService::new().unwrap();
    // Two exact same prefixes in one chat: fail only once. Different chat and
    // genuinely changed prefix must each receive their own fresh attempt.
    for (chat, changed) in [("a", false), ("a", false), ("b", false), ("a", true)] {
        let mut req = request.clone();
        if changed {
            req.messages[0].content.insert_str(0, "NEW-PREFIX ");
        }
        let turn = service.for_chat_turn(None, chat);
        let rx = turn
            .stream_turn_with_executor(req, CancellationToken::new(), None)
            .await
            .unwrap();
        let mut reply = String::new();
        while let Ok(chunk) = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .unwrap()
        {
            match chunk {
                AiStreamChunk::TextDelta(text) => reply.push_str(&text),
                AiStreamChunk::Error(error) => panic!("{error}"),
                _ => {}
            }
        }
        assert_eq!(reply, "reply");
    }
    server.join().unwrap();
    let wire = captured.lock();
    let summaries = wire
        .iter()
        .filter(|req| {
            req.to_string()
                .contains("Summarize the earlier conversation")
        })
        .count();
    assert_eq!(summaries, 3);
    for request in wire.iter().filter(|req| {
        !req.to_string()
            .contains("Summarize the earlier conversation")
    }) {
        let raw = request.to_string();
        assert!(raw.contains("PROJECT-P42 target HOST-X; read only"));
        assert!(raw.contains("batch ID=B4"));
        assert!(!raw.contains("incomplete recap"));
        assert!(raw.contains("continue"));
    }
}
