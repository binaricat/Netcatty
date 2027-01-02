use super::*;
#[path = "question_tests.rs"]
mod question_tests;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use tempfile::TempDir;

fn fixture(mode: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("peer");
    fs::write(&peer, include_str!("peer.py")).unwrap();
    fs::set_permissions(peer, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join("mode"), mode).unwrap();
    dir
}

fn request<'a>(cwd: &'a Path, prompt: &'a str) -> AcpRequest<'a> {
    AcpRequest {
        cursor_api_key: None,
        allow_native_questions: false,
        command: "./peer",
        args: &["acp", "--stdio"],
        cwd,
        prompt,
        permission_mode: AiPermissionMode::Observer,
        mcp_servers: Vec::new(),
        session_id: None,
    }
}

fn trace(dir: &Path) -> Vec<Value> {
    fs::read_to_string(dir.join("trace.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn assert_reaped(dir: &Path) {
    let pid = fs::read_to_string(dir.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

async fn collect(mode: &str) -> (Result<ExternalAgentTurn, String>, Vec<Value>, Vec<Value>) {
    let dir = fixture(mode);
    let cwd = dir.path();
    let prompt = format!("question {mode}");
    let (tx, rx) = async_channel::bounded(16);
    let cancel = CancellationToken::new();
    let run = run_acp_turn(request(cwd, &prompt), &cancel, Some(&tx));
    let watch = async {
        if matches!(mode, "cancel" | "stubborn" | "hung-init") {
            let marker = if mode == "hung-init" {
                "trace.jsonl"
            } else {
                "ready"
            };
            while !cwd.join(marker).exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cancel.cancel();
        }
    };
    let (result, _) = timeout(Duration::from_secs(6), async { tokio::join!(run, watch) })
        .await
        .unwrap();
    assert_reaped(cwd);
    #[cfg(target_os = "linux")]
    if mode == "stubborn" {
        let child = fs::read_to_string(cwd.join("descendant")).unwrap();
        timeout(Duration::from_secs(1), async {
            while let Ok(stat) = fs::read_to_string(format!("/proc/{child}/stat")) {
                if stat.contains(") Z ") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(match event {
            AiStreamChunk::TextDelta(s) => json!(["text", s]),
            AiStreamChunk::ReasoningDelta(s) => json!(["reasoning", s]),
            AiStreamChunk::ToolCall {
                id,
                name,
                arguments_json,
            } => json!([
                "toolCall",
                name,
                serde_json::from_str::<Value>(&arguments_json).unwrap(),
                id
            ]),
            AiStreamChunk::ToolResult {
                tool_call_id,
                output,
                is_error: false,
            } => json!(["toolResult", tool_call_id, output]),
            AiStreamChunk::Usage { turn, .. } => {
                assert_eq!(turn.cached_input_tokens, Some(2));
                assert_eq!(turn.reasoning_tokens, Some(1));
                assert_eq!(turn.total_tokens, Some(10));
                json!(["usage", turn.input_tokens, turn.output_tokens])
            }
            AiStreamChunk::Error(_) => json!(["error"]),
            AiStreamChunk::Done => json!(["done"]),
            other => panic!("unexpected event {other:?}"),
        });
    }
    let mut wire = trace(cwd);
    if wire.len() > 1 {
        assert_eq!(wire[1]["params"]["cwd"], cwd.to_str().unwrap());
        wire[1]["params"]["cwd"] = json!("<cwd>");
    }
    eprintln!(
        "ACP_TRACE {}",
        json!({"mode":mode,"wire":wire,"events":events})
    );
    (result, wire, events)
}

#[tokio::test]
async fn session_scoped_deltas_and_usage_are_ordered_across_turns() {
    for mode in ["first", "second"] {
        let (result, wire, events) = collect(mode).await;
        let turn = result.unwrap();
        assert_eq!(turn.text, format!("one two {mode}"));
        assert!(!format!("{:?}", turn.raw).contains("foreign"));
        assert!(!format!("{:?}", turn.raw).contains("old replay"));
        assert_eq!(wire.len(), 3);
        assert_eq!(wire[0]["params"]["protocolVersion"], 1);
        assert_eq!(wire[0]["params"]["clientCapabilities"], json!({}));
        assert_eq!(wire[1]["params"]["mcpServers"], json!([]));
        assert_eq!(wire[2]["params"]["sessionId"], format!("fixture-{mode}"));
        assert_eq!(
            json!(events),
            json!([
                ["reasoning","thinking"],["text","one "],
                ["toolCall","preview",{"demo":true},"demo"],["toolResult","demo","simulated"],
                ["text",format!("two {mode}")],["usage",7,3],["done"]
            ])
        );
    }
}

#[tokio::test]
async fn permission_and_unsupported_client_requests_are_denied_even_with_colliding_ids() {
    let (result, wire, events) = collect("requests").await;
    assert_eq!(result.unwrap().text, "one two requests");
    assert_eq!(wire.len(), 8);
    assert_eq!(
        wire[3],
        json!({"jsonrpc":"2.0","id":3,"result":{"outcome":{"outcome":"cancelled"}}})
    );
    for (i, reply) in wire[4..].iter().enumerate() {
        assert_eq!(reply["id"], (i + 1).to_string());
        assert_eq!(reply["error"]["code"], -32601);
        assert!(reply.get("result").is_none());
    }
    assert_eq!(events.last(), Some(&json!(["done"])));
}

#[tokio::test]
async fn early_exit_and_rpc_errors_never_complete_partial_output() {
    for mode in [
        "exit",
        "eof",
        "error",
        "bad-json",
        "oversize",
        "bad-version",
        "missing-session",
        "wrong-id",
    ] {
        let (result, _, events) = collect(mode).await;
        let err = result.unwrap_err();
        if mode == "error" {
            assert!(err.contains("-32001"));
        }
        assert_eq!(events.last(), Some(&json!(["error"])));
        assert!(!events.contains(&json!(["done"])));
    }
}

#[tokio::test]
async fn cancellation_before_spawn_and_dropped_consumer_do_not_leave_a_child() {
    let dir = fixture("closed");
    let cwd = dir.path();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        run_acp_turn(request(cwd, "question closed"), &cancelled, None)
            .await
            .unwrap_err(),
        CANCELLED
    );
    assert!(!cwd.join("pid").exists());
    let (tx, rx) = async_channel::bounded(1);
    let token = CancellationToken::new();
    let run = run_acp_turn(request(cwd, "question closed"), &token, Some(&tx));
    let close = async move {
        assert!(matches!(
            rx.recv().await,
            Ok(AiStreamChunk::ReasoningDelta(_))
        ));
        assert!(matches!(rx.recv().await, Ok(AiStreamChunk::TextDelta(_))));
        drop(rx);
    };
    let (result, _) = timeout(Duration::from_secs(5), async { tokio::join!(run, close) })
        .await
        .unwrap();
    assert_eq!(result.unwrap_err(), CANCELLED);
    assert_eq!(trace(cwd).last().unwrap()["method"], "session/cancel");
    assert_reaped(cwd);
}

#[tokio::test]
async fn observer_denial_is_reported_when_the_agent_cancels_the_prompt() {
    let (result, _, events) = collect("denied").await;
    assert!(result.unwrap_err().contains("Observer"));
    assert_eq!(events.last(), Some(&json!(["error"])));
}

#[tokio::test]
async fn cancellation_notifies_only_live_sessions_and_reaps_the_group() {
    for mode in ["cancel", "hung-init", "stubborn", "cancelled", "foreign"] {
        let (result, wire, events) = collect(mode).await;
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(!events.contains(&json!(["done"])));
        assert!(!events.contains(&json!(["error"])));
        let cancels: Vec<_> = wire
            .iter()
            .filter(|m| m["method"] == "session/cancel")
            .collect();
        if matches!(mode, "cancel" | "stubborn") {
            assert_eq!(cancels.len(), 1);
            assert_eq!(cancels[0]["params"]["sessionId"], format!("fixture-{mode}"));
            assert!(cancels[0].get("id").is_none());
        } else {
            assert!(cancels.is_empty());
        }
    }
}

#[tokio::test]
async fn acp_mcp_servers_and_permission_approval_roundtrip() {
    let script = r#"#!/usr/bin/env python3
import json, sys
from pathlib import Path
root = Path(__file__).resolve().parent
def recv():
    msg = json.loads(sys.stdin.readline())
    with (root / "wire.jsonl").open("a") as out:
        print(json.dumps(msg), file=out)
    return msg
def send(msg):
    print(json.dumps(msg), flush=True)
init = recv()
send({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1}})
sess = recv()
send({"jsonrpc":"2.0","id":sess["id"],"result":{"sessionId":"s-perm"}})
prompt = recv()
send({"jsonrpc":"2.0","id":"p-1","method":"session/request_permission","params":{
    "sessionId":"s-perm",
    "toolCall":{"toolCallId":"tc-1","title":"run_cmd","rawInput":{"cmd":"ls"}},
    "options":[{"optionId":"opt-allow","kind":"allow_once"},{"optionId":"opt-deny","kind":"reject_once"}]
}})
r1 = recv()
send({"jsonrpc":"2.0","id":"p-2","method":"session/request_permission","params":{
    "sessionId":"s-perm",
    "toolCall":{"toolCallId":"tc-2","title":"rm_cmd","rawInput":{"cmd":"rm -rf /"}},
    "options":[{"optionId":"opt-allow-2","kind":"allow_once"},{"optionId":"opt-deny-2","kind":"reject_once"}]
}})
r2 = recv()
summary = f"{r1['result']['outcome'].get('optionId')},{r2['result']['outcome'].get('optionId')}"
send({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s-perm","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":summary}}}})
send({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"end_turn"}})
"#;
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let peer = cwd.join("peer");
    fs::write(&peer, script).unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
    let mcp = build_acp_mcp_servers("http://127.0.0.1:4343/mcp", "tok-acp");
    let cancel = CancellationToken::new();
    let (tx, rx) = async_channel::bounded(16);
    let req = AcpRequest {
        cursor_api_key: None,
        allow_native_questions: false,
        command: peer.to_str().unwrap(),
        args: &[],
        cwd,
        prompt: "go",
        permission_mode: AiPermissionMode::Confirm,
        mcp_servers: mcp.clone(),
        session_id: None,
    };
    let driver = run_acp_turn(req, &cancel, Some(&tx));
    let responder = async {
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_name, respond, ..
                } => {
                    let allow = tool_name == "run_cmd";
                    let _ = respond.send(allow).await;
                }
                AiStreamChunk::Done | AiStreamChunk::Error(_) => break,
                _ => {}
            }
        }
    };
    let (res, _) = timeout(Duration::from_secs(10), async {
        tokio::join!(driver, responder)
    })
    .await
    .unwrap();
    let turn = res.unwrap();
    assert_eq!(turn.text, "opt-allow,opt-deny-2");
    let wire: Vec<Value> = fs::read_to_string(cwd.join("wire.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(wire[1]["params"]["mcpServers"], json!(mcp));
}

#[tokio::test]
async fn managed_acp_resumes_or_replays_only_when_new() {
    for (mode, kind) in [
        ("native", ExternalAgentKind::Agy),
        ("load-only", ExternalAgentKind::Acp),
        ("grok-load", ExternalAgentKind::Grok),
        ("expired", ExternalAgentKind::Grok),
        ("unsupported", ExternalAgentKind::Acp),
        ("agy-unknown", ExternalAgentKind::Agy),
        ("broken", ExternalAgentKind::Grok),
    ] {
        let dir = fixture(mode);
        let prompt = format!("question {mode}");
        let mut req = request(dir.path(), &prompt);
        req.session_id = Some("prior");
        let captured = std::sync::Mutex::new(String::new());
        let result = run_managed_acp_turn(
            kind,
            req,
            &CancellationToken::new(),
            None,
            Some(&|id| *captured.lock().unwrap() = id.to_owned()),
            Some("protected history"),
        )
        .await;
        let id = captured.into_inner().unwrap();
        if mode == "broken" {
            assert!(result.unwrap_err().contains("unexpected ACP response id"));
            assert!(id.is_empty());
        } else {
            assert_eq!(result.unwrap().text, format!("one two {mode}"));
            assert_eq!(
                id,
                if mode == "native" {
                    "prior".to_owned()
                } else {
                    format!("fixture-{mode}")
                }
            );
        }
        assert_reaped(dir.path());
    }
}

#[tokio::test]
async fn cursor_key_only_reaches_the_selected_agent_environment() {
    for (kind, key, expected) in [
        (ExternalAgentKind::Cursor, Some("synthetic-key"), true),
        (ExternalAgentKind::Cursor, None, false),
        (ExternalAgentKind::Acp, Some("synthetic-key"), false),
    ] {
        let dir = fixture("first");
        let peer = include_str!("peer.py").replace("import time", r#"import time
assert "synthetic-key" not in str(sys.argv)
Path("key_matches").write_text(str(os.getenv("CURSOR_API_KEY") == "synthetic-key"))
"#);
        fs::write(dir.path().join("peer"), peer).unwrap();
        let mut req = request(dir.path(), "question first");
        req.cursor_api_key = key;
        let turn = run_managed_acp_turn(kind, req, &CancellationToken::new(), None, None, None)
            .await.unwrap();
        assert_eq!(turn.text, "one two first");
        assert_eq!(fs::read_to_string(dir.path().join("key_matches")).unwrap(), if expected {"True"} else {"False"});
        assert!(!fs::read_to_string(dir.path().join("trace.jsonl")).unwrap().contains("synthetic-key"));
    }
}

#[path = "codebuddy_tests.rs"]
mod codebuddy_tests;
