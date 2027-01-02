use super::*;

const PEER: &str = r#"
import json, sys

def recv():
    return json.loads(sys.stdin.readline())

def send(**frame):
    print(json.dumps({"jsonrpc": "2.0", **frame}), flush=True)

mode = sys.argv[1]
initial = recv()
assert initial["method"] == "initialize"
meta = {"steering": {"supported": mode != "unsupported"}}
send(id=initial["id"], result={"protocolVersion": 1, "_meta": meta})
session = recv()
send(id=session["id"], result={"sessionId": "local-session"})
prompt = recv()
assert prompt["method"] == "session/prompt"
send(method="session/update", params={
    "sessionId": "local-session",
    "update": {"sessionUpdate": "agent_message_chunk", "messageId": "a", "content": {"type": "text", "text": "first"}}
})
if mode not in ("unsupported", "opted-out"):
    steer = recv()
    assert steer["id"] != prompt["id"]
    assert steer["method"] == "_session/steering"
    assert steer["params"] == {
        "sessionId": "local-session",
        "prompt": [{"type": "text", "text": "change direction"}]
    }
    if mode == "late-ack":
        for mid, text in [("a", "!"), ("b", "second")]:
            send(method="session/update", params={"sessionId": "local-session", "update": {
                "sessionUpdate": "agent_message_chunk", "messageId": mid, "content": {"type": "text", "text": text}
            }})
        send(id=prompt["id"], result={"stopReason": "end_turn"})
    if mode == "rejected":
        send(id=steer["id"], result={"outcome": "promptRequired", "reason": "noRunningTurn"})
    elif mode == "rpc-error":
        send(id=steer["id"], error={"code": -32601, "message": "Method not found"})
    else:
        send(id=steer["id"], result={"outcome": "injected"})
if mode != "late-ack":
    send(id=prompt["id"], result={"stopReason": "end_turn"})
"#;

#[tokio::test]
async fn opencode_steers_only_advertised_turns_and_keeps_unaccepted_drafts() {
    for mode in ["injected", "late-ack", "rejected", "rpc-error", "unsupported", "opted-out"] {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("peer.py");
        std::fs::write(&script, PEER).unwrap();
        let (tx, rx) = async_channel::bounded(16);
        let cancel = CancellationToken::new();
        let args = ["-u", script.to_str().unwrap(), mode];
        let request = AcpRequest {
            cursor_api_key: None,
            allow_native_questions: false,
            command: if cfg!(windows) { "python" } else { "python3" },
            args: &args,
            cwd: dir.path(),
            prompt: "Initial test prompt",
            permission_mode: AiPermissionMode::Observer,
            mcp_servers: Vec::new(),
            session_id: None,
        };
        let run = run_configured_acp_turn(
            ExternalAgentKind::OpenCode, request, None, &cancel, Some(&tx), None, None,
            mode != "opted-out",
        );
        let watch = async {
            if matches!(mode, "unsupported" | "opted-out") {
                assert!(matches!(rx.recv().await.unwrap(), AiStreamChunk::TextDelta(_)), "{mode}");
                return;
            }
            let AiStreamChunk::NativeSteerReady(sender) = rx.recv().await.unwrap() else {
                panic!("missing native steering sender")
            };
            assert!(matches!(rx.recv().await.unwrap(), AiStreamChunk::TextDelta(_)));
            let (accepted, result) = async_channel::bounded(1);
            sender.send(ExternalSteerRequest { text: "change direction".into(), accepted }).await.unwrap();
            if matches!(mode, "injected" | "late-ack") {
                if mode == "late-ack" {
                    let mut tail = String::new();
                    while !tail.ends_with("second") {
                        let AiStreamChunk::TextDelta(text) = rx.recv().await.unwrap() else { panic!("missing reply") };
                        tail.push_str(&text);
                    }
                    assert_eq!(tail, "!\n\nsecond");
                }
                let AiStreamChunk::NativeSteerAccepted { text, starts_reply: false, delivery } = rx.recv().await.unwrap() else {
                    panic!("missing accepted steer for {mode}")
                };
                assert_eq!(text, "change direction");
                delivery.send(true).await.unwrap();
                assert!(result.recv().await.unwrap());
            } else {
                assert!(!result.recv().await.unwrap(), "{mode}");
                assert!(rx.try_recv().is_err(), "{mode}");
            }
        };
        let (turn, ()) = timeout(Duration::from_secs(10), async { tokio::join!(run, watch) })
            .await.unwrap_or_else(|_| panic!("steering timed out for {mode}"));
        let expected = if mode == "late-ack" { "first!\n\nsecond" } else { "first" };
        assert_eq!(turn.unwrap().text, expected, "{mode}");
        assert!(rx.try_recv().is_err(), "{mode}");
    }
}
