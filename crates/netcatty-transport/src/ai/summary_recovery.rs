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

// At most one complete summary, never a transcript or a disk record. The
// scoped turn lease prevents an in-flight result from repopulating a cache
// after profile/chat changes or deletion. Privacy-mode placeholder mappings
// are turn-local, so callers must not enable this cache for those turns.
const SUCCESS_TTL: Duration = Duration::from_secs(120);
const MAX_SUCCESS_BYTES: usize = 8 * 1024;

#[derive(Default)]
pub(super) struct SuccessfulSummary {
    scope: Option<[u8; 32]>,
    epoch: u64,
    entry: Option<([u8; 32], String, Instant)>,
    expiry: Option<tokio::task::AbortHandle>,
}

impl SuccessfulSummary {
    pub(super) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.scope = None;
        self.entry = None;
        if let Some(timer) = self.expiry.take() { timer.abort(); }
    }

    pub(super) fn begin(&mut self, scope: Option<[u8; 32]>) -> Option<u64> {
        if scope != self.scope || scope.is_none() {
            self.clear();
            self.scope = scope;
        }
        scope.map(|_| self.epoch)
    }

    pub(super) fn get(&mut self, epoch: u64, key: [u8; 32]) -> Option<String> {
        if self.entry.as_ref().is_some_and(|(_, _, expires)| Instant::now() >= *expires) {
            self.entry = None;
            if let Some(timer) = self.expiry.take() { timer.abort(); }
        }
        if self.epoch != epoch || self.scope.is_none() { return None; }
        self.entry.as_ref().filter(|(stored, _, _)| *stored == key).map(|(_, text, _)| text.clone())
    }

    pub(super) fn remember(cache: &Arc<parking_lot::Mutex<Self>>, epoch: u64, key: [u8; 32], text: &str) {
        Self::remember_for(cache, epoch, key, text, SUCCESS_TTL);
    }

    fn remember_for(cache: &Arc<parking_lot::Mutex<Self>>, epoch: u64, key: [u8; 32], text: &str, ttl: Duration) {
        if text.len() > MAX_SUCCESS_BYTES || text.is_empty() { return; }
        let mut memo = cache.lock();
        if memo.epoch != epoch || memo.scope.is_none() { return; }
        if let Some(timer) = memo.expiry.take() { timer.abort(); }
        let expires = Instant::now() + ttl;
        memo.entry = Some((key, text.to_owned(), expires));
        let weak = Arc::downgrade(cache);
        memo.expiry = Some(tokio::spawn(async move {
            tokio::time::sleep(ttl).await;
            if let Some(cache) = weak.upgrade() {
                let mut memo = cache.lock();
                if memo.epoch == epoch && memo.entry.as_ref().is_some_and(|(_, _, saved)| *saved == expires) {
                    memo.entry = None;
                    memo.expiry = None;
                }
            }
        }).abort_handle());
    }
}

impl Drop for SuccessfulSummary {
    fn drop(&mut self) { if let Some(timer) = self.expiry.take() { timer.abort(); } }
}

pub(super) fn success_scope(profile: &std::path::Path, scope: &str, chat: &str) -> Option<[u8; 32]> {
    if !profile.is_absolute() || scope.is_empty() || chat.is_empty() { return None; }
    let mut digest = Sha256::new();
    for bytes in [profile.as_os_str().as_encoded_bytes(), scope.as_bytes(), chat.as_bytes()] {
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    }
    Some(digest.finalize().into())
}

pub(super) fn success_fingerprint(key: [u8; 32], request: &AiTurnRequest, blocklist: &Option<Vec<String>>) -> [u8; 32] {
    // Conservative: changing model settings, offered tools, system/target
    // context or command policy must not reuse a previous summary.
    let config = json!([request.system_prompt, request.tools, request.temperature, request.max_tokens, blocklist]);
    Sha256::new().chain_update(key).chain_update(config.to_string()).finalize().into()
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
    summary_recovery_real_stream(false).await;
}

#[cfg(test)]
#[tokio::test]
async fn successful_summary_should_not_repeat_exact_unchanged_prefix() {
    summary_recovery_real_stream(true).await;
}

#[cfg(test)]
async fn summary_recovery_real_stream(successful: bool) {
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
            let (text, reason) = if summary && successful {
                ("complete recap PROJECT-P42 target HOST-X; read only", "stop")
            } else if summary {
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
    // Two exact same prefixes in one chat: summarize only once. Different
    // chat and genuinely changed prefix each receive a fresh attempt.
    for (chat, changed) in [("a", false), ("a", false), ("b", false), ("a", true)] {
        let mut req = request.clone();
        if changed {
            req.messages[0].content.insert_str(0, "NEW-PREFIX ");
        }
        let profile = std::env::temp_dir().join("netcatty-summary-proof");
        let turn = if successful {
            service.for_scoped_chat_turn(None, chat, Some(&profile), "fixture-scope")
        } else {
            service.for_chat_turn(None, chat)
        };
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
    eprintln!("successful={successful}; summary request count={summaries}; aggregate summary request bytes={}", wire.iter().filter(|req| req.to_string().contains("Summarize the earlier conversation")).map(|req| req.to_string().len()).sum::<usize>());
    assert_eq!(summaries, 3, "unchanged prefix must not be summarized twice");
    for request in wire.iter().filter(|req| {
        !req.to_string()
            .contains("Summarize the earlier conversation")
    }) {
        let raw = request.to_string();
        assert!(raw.contains("PROJECT-P42 target HOST-X; read only"));
        assert!(raw.contains("batch ID=B4"));
        assert!(!raw.contains("incomplete recap"));
        if successful { assert!(raw.contains("complete recap PROJECT-P42 target HOST-X; read only")); }
        assert!(raw.contains("continue"));
    }
}

#[cfg(test)]
#[tokio::test]
async fn successful_summary_memo_is_bounded_scoped_and_revocable() {
    let cache = Arc::new(parking_lot::Mutex::new(SuccessfulSummary::default()));
    let base = std::env::temp_dir();
    let a = success_scope(&base.join("p1"), "scope", "chat").unwrap();
    let b = success_scope(&base.join("p2"), "scope", "chat").unwrap();
    assert_ne!(a, b);
    assert_ne!(Some(a), success_scope(&base.join("p1"), "different", "chat"));
    assert_ne!(Some(a), success_scope(&base.join("p1"), "scope", "other"));
    assert!(success_scope(std::path::Path::new("relative"), "scope", "chat").is_none());
    let epoch = cache.lock().begin(Some(a)).unwrap();
    SuccessfulSummary::remember(&cache, epoch, [1;32], "complete");
    assert_eq!(cache.lock().get(epoch, [1;32]).as_deref(), Some("complete"));
    SuccessfulSummary::remember(&cache, epoch, [2;32], &"x".repeat(MAX_SUCCESS_BYTES + 1));
    assert!(cache.lock().get(epoch, [2;32]).is_none());
    SuccessfulSummary::remember(&cache, epoch, [2;32], "replacement");
    assert!(cache.lock().get(epoch, [1;32]).is_none());
    cache.lock().entry.as_mut().unwrap().2 = Instant::now();
    assert!(cache.lock().get(epoch, [2;32]).is_none());
    SuccessfulSummary::remember(&cache, epoch, [3;32], "old scope");
    let next = cache.lock().begin(Some(b)).unwrap();
    assert_ne!(next, epoch);
    SuccessfulSummary::remember(&cache, epoch, [3;32], "late cancelled result");
    assert!(cache.lock().get(next, [3;32]).is_none());
    SuccessfulSummary::remember(&cache, next, [4;32], "new scope");
    cache.lock().clear();
    SuccessfulSummary::remember(&cache, next, [4;32], "late after deletion");
    assert!(cache.lock().get(next, [4;32]).is_none());
    assert!(cache.lock().begin(None).is_none());

    // An idle cache drops the actual retained string even if no future turn
    // calls get(); the short test TTL exercises the same expiration task.
    let epoch = cache.lock().begin(Some(a)).unwrap();
    SuccessfulSummary::remember_for(&cache, epoch, [5;32], "idle expiry", Duration::from_millis(10));
    tokio::time::timeout(Duration::from_secs(2), async {
        while cache.lock().entry.is_some() { tokio::time::sleep(Duration::from_millis(10)).await; }
    }).await.unwrap();
}

#[cfg(test)]
#[test]
fn successful_summary_fingerprint_binds_backend_and_security_config() {
    let mut request: AiTurnRequest = serde_json::from_value(json!({
        "provider":AiProviderKind::OpenAiCompatible,"baseUrl":"http://127.0.0.1:1234","apiKey":"fixture","model":"fixture","messages":[],"tools":[],"permissionMode":"observer"
    })).unwrap();
    let input = context_live::SummaryInput { transcript:"old prefix".into(),last_reply:"old reply".into(),prefix_tokens:100 };
    let make = |request: &AiTurnRequest, blocklist: &Option<Vec<String>>| success_fingerprint(fingerprint("chat",request,&input),request,blocklist);
    let base = make(&request, &None);
    assert_ne!(base, make(&request, &Some(vec!["fixture".into()])));
    request.system_prompt = Some("changed system/target".into());
    assert_ne!(base, make(&request,&None));
    request.system_prompt = None;
    request.api_key = "other backend credential".into();
    assert_ne!(base, make(&request,&None));
    request.api_key = "fixture".into();
    request.model = "another model".into();
    assert_ne!(base, make(&request,&None));
}
