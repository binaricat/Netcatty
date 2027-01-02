use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

async fn exercise(mode: &str) -> (Result<ExternalAgentTurn, String>, Vec<Value>, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let path = cwd.join("peer");
    fs::write(&path, include_str!("peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(cwd.join("mode"), mode).unwrap();
    let cancel = CancellationToken::new();
    let (tx, rx) = async_channel::bounded(32);
    let prompt = format!("question {mode}");
    let request = CodexRequest {
        command: path.to_str().unwrap(),
        cwd,
        prompt: &prompt,
        allow_native_questions: false,
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        thread_id: None,
        system_context: None,
        mcp_servers: None,
    };
    let events_tx = if mode == "requests" { None } else { Some(&tx) };
    let run = run_codex_turn(request, &cancel, events_tx);
    let stop = async {
        if matches!(
            mode,
            "cancel" | "pending" | "denied" | "stubborn" | "initializing"
        ) {
            while !cwd.join("ready").exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cancel.cancel();
        }
    };
    let (result, _) = timeout(Duration::from_secs(9), async { tokio::join!(run, stop) })
        .await
        .unwrap();
    let pid = fs::read_to_string(cwd.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
    let mut wire = vec![];
    for line in fs::read_to_string(cwd.join("wire")).unwrap().lines() {
        let mut frame: Value = serde_json::from_str(line).unwrap();
        if let Some(path) = frame.pointer_mut("/params/cwd") {
            assert_eq!(*path, cwd.to_str().unwrap());
            *path = json!("<cwd>");
        }
        wire.push(frame);
    }
    let mut events = vec![];
    while let Ok(event) = rx.try_recv() {
        events.push(match event {
            AiStreamChunk::ReasoningDelta(s) => json!(["reasoning", s]),
            AiStreamChunk::TextDelta(s) => json!(["text", s]),
            AiStreamChunk::Usage { turn, .. } => json!([
                "usage",
                turn.input_tokens,
                turn.cached_input_tokens,
                turn.output_tokens,
                turn.reasoning_tokens,
                turn.total_tokens
            ]),
            AiStreamChunk::MessageError(_) => json!(["warning"]),
            AiStreamChunk::Error(_) => json!(["error"]),
            AiStreamChunk::Done => json!(["done"]),
            other => panic!("unexpected event {other:?}"),
        });
    }
    eprintln!(
        "CODEX_TRACE {}",
        json!({"mode":mode,"wire":wire,"events":events})
    );
    (result, wire, events)
}

#[tokio::test]
async fn app_server_owns_thread_and_turn_and_deduplicates_item_snapshots() {
    for mode in ["first", "second", "race", "foreign", "retry"] {
        let (result, wire, events) = exercise(mode).await;
        let turn = result.unwrap();
        let prefix = if mode == "race" { "early:" } else { "" };
        assert_eq!(turn.text, format!("{prefix}猫 {mode}!"));
        assert!(!format!("{:?}", turn.raw).contains("wrong-"));
        assert_eq!(wire.len(), 4);
        assert_eq!(
            wire[0]["params"]["capabilities"]["requestAttestation"],
            false
        );
        assert_eq!(wire[2]["params"]["config"]["features.default_mode_request_user_input"], false);
        assert_eq!(wire[2]["params"]["sandbox"], "read-only");
        assert_eq!(wire[2]["params"]["config"]["mcp_servers"], json!({}));
        assert_eq!(
            wire[3]["params"]["sandboxPolicy"],
            json!({"type":"readOnly","networkAccess":false})
        );
        assert_eq!(wire[3]["params"]["approvalPolicy"], "on-request");
        let mut expected = vec![
            json!(["reasoning", "plan"]),
            json!(["reasoning", "\nnext"]),
            json!(["text", "猫"]),
        ];
        if mode == "race" {
            expected.insert(0, json!(["text", "early:"]));
        }
        if mode == "retry" {
            expected.push(json!(["warning"]));
        }
        expected.extend([
            json!(["text", format!(" {mode}")]),
            json!(["text", "!"]),
            json!(["usage", 10, 2, 3, 1, 13]),
            json!(["done"]),
        ]);
        assert_eq!(events, expected);
    }
}

#[tokio::test]
async fn app_server_steers_the_active_turn_and_keeps_streaming_after_a_rejection() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let path = cwd.join("peer");
    fs::write(&path, include_str!("peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(cwd.join("mode"), "steer").unwrap();
    let cancel = CancellationToken::new();
    let (events, display) = async_channel::bounded(32);
    let (steer, steering) = mpsc::channel(1);
    let request = CodexRequest {
        command: path.to_str().unwrap(),
        cwd,
        prompt: "question steer",
        allow_native_questions: false,
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        thread_id: None,
        system_context: None,
        mcp_servers: None,
    };
    let (result, (), (accepted, streamed_after_steer)) = timeout(Duration::from_secs(9), async {
        tokio::join!(
            async {
                let result = run_steerable_codex_turn(request, &cancel, &events, None, steering).await;
                events.close();
                result
            },
            async {
                for (text, expected) in [("rejected correction", false), ("accepted correction", true)] {
                    let (accepted, response) = async_channel::bounded(1);
                    assert!(
                        steer
                            .send(ExternalSteerRequest { text: text.into(), accepted })
                            .await
                            .is_ok()
                    );
                    assert_eq!(response.recv().await.unwrap(), expected);
                }
            },
            async {
                let mut accepted = 0;
                let mut streamed_after_steer = false;
                let mut approval_seen = false;
                while let Ok(event) = display.recv().await {
                    match event {
                        AiStreamChunk::ToolApprovalRequired { respond, .. } => {
                            approval_seen = true;
                            respond.send(false).await.unwrap();
                        }
                        AiStreamChunk::NativeSteerAccepted { text, starts_reply: false, delivery } => {
                            assert!(approval_seen);
                            assert_eq!(text, "accepted correction");
                            delivery.send(true).await.unwrap();
                            accepted += 1;
                        }
                        AiStreamChunk::TextDelta(_) if accepted != 0 => streamed_after_steer = true,
                        _ => {}
                    }
                }
                (accepted, streamed_after_steer)
            }
        )
    }).await.unwrap();
    assert_eq!(result.unwrap().text, "猫 steer!");
    assert_eq!(accepted, 1);
    assert!(streamed_after_steer);
}

#[tokio::test]
async fn app_server_rejects_every_unapproved_request() {
    let (result, wire, _) = exercise("requests").await;
    assert!(result.is_ok());
    assert_eq!(wire.len(), 11);
    assert_eq!(wire[4], json!({"id":3,"result":{"decision":"decline"}}));
    assert_eq!(wire[5]["result"], json!({"decision":"decline"}));
    assert_eq!(wire[6]["result"], json!({"permissions":{},"scope":"turn"}));
    assert_eq!(wire[7]["result"], json!({"answers":{}}));
    for reply in &wire[8..] {
        assert_eq!(reply["error"]["code"], -32601);
        assert!(reply.get("result").is_none());
    }
}

#[tokio::test]
async fn app_server_exit_or_failure_does_not_commit_a_partial_turn() {
    for mode in ["exit", "eof", "rpc", "failed", "missing", "malformed"] {
        let (result, _, events) = exercise(mode).await;
        assert!(result.is_err());
        assert_eq!(events.last(), Some(&json!(["error"])));
        assert!(!events.contains(&json!(["done"])));
    }
}

#[tokio::test]
async fn app_server_cancellation_waits_for_ownership_and_forces_reap() {
    for mode in ["cancel", "pending", "initializing", "denied", "stubborn"] {
        let (result, wire, events) = exercise(mode).await;
        assert_eq!(result.unwrap_err(), CANCELLED);
        if mode == "initializing" {
            assert_eq!(wire.len(), 1);
        } else {
            assert_eq!(wire.len(), 5);
            assert_eq!(
                wire[4],
                json!({"id":4,"method":"turn/interrupt","params":{"threadId":format!("thread-{mode}"),"turnId":format!("turn-{mode}")}})
            );
        }
        assert!(!events.contains(&json!(["done"])));
        assert!(!events.contains(&json!(["error"])));
    }
}

#[test]
fn codex_permission_mode_maps_sandbox_and_approval_policy() {
    let (sb, ap, sp) = codex_permission_wire(AiPermissionMode::Observer);
    assert_eq!(sb, "read-only");
    assert_eq!(ap, "never");
    assert_eq!(sp, json!({"type": "readOnly", "networkAccess": false}));

    let (sb, ap, sp) = codex_permission_wire(AiPermissionMode::Confirm);
    assert_eq!(sb, "read-only");
    assert_eq!(ap, "on-request");
    assert_eq!(sp, json!({"type": "readOnly", "networkAccess": false}));

    let (sb, ap, sp) = codex_permission_wire(AiPermissionMode::Auto);
    assert_eq!(sb, "danger-full-access");
    assert_eq!(ap, "never");
    assert_eq!(sp, json!({"type": "dangerFullAccess"}));
}

#[tokio::test]
async fn codex_request_user_input_roundtrip_and_skip() {
    let peer_script = r#"#!/usr/bin/env python3
import json, sys
from pathlib import Path
root = Path(__file__).resolve().parent
def recv():
    msg = json.loads(sys.stdin.readline())
    with (root / "wire").open("a") as out:
        print(json.dumps(msg), file=out)
    return msg
def send(**m):
    print(json.dumps(m), flush=True)
init = recv()
send(id=init["id"], result={"userAgent": "synthetic"})
recv()
start = recv()
send(id=start["id"], result={"thread": {"id": "t-ui"}})
turn = recv()
send(id=turn["id"], result={"turn": {"id": "u-ui", "status": "inProgress"}})
send(id="expired", method="item/tool/requestUserInput", params={
    "threadId": "t-ui", "turnId": "u-ui", "autoResolutionMs": 1,
    "questions": [{"id": "first", "question": "Which target?"}]
})
assert recv()["result"]["answers"] == {}
send(id="ask-1", method="item/tool/requestUserInput", params={
    "threadId": "t-ui", "turnId": "u-ui",
    "questions": [{"id": "env", "header": "Target", "question": "Which env?", "options": [{"label": "staging"}, {"label": "prod"}], "isOther": True, "isSecret": False}]
})
ans = recv()
chosen = ans["result"]["answers"].get("env", {}).get("answers", ["skipped"])[0]
send(method="item/agentMessage/delta", params={"threadId": "t-ui", "turnId": "u-ui", "itemId": "m1", "delta": f"picked:{chosen}"})
send(method="turn/completed", params={"threadId": "t-ui", "turn": {"id": "u-ui", "status": "completed"}})
"#;

    for (submit, expected_text) in [(true, "picked:staging"), (false, "picked:skipped")] {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let peer = cwd.join("peer");
        fs::write(&peer, peer_script).unwrap();
        fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
        let cancel = CancellationToken::new();
        let (tx, rx) = async_channel::bounded(16);
        let req = CodexRequest {
            command: peer.to_str().unwrap(),
            cwd,
            prompt: "deploy",
            allow_native_questions: false,
            permission_mode: AiPermissionMode::Auto,
            model: Some("o4-mini"),
            thread_id: None,
            system_context: None,
            mcp_servers: None,
        };
        let driver = run_codex_turn(req, &cancel, Some(&tx));
        let responder = async {
            while let Ok(chunk) = rx.recv().await {
                if let AiStreamChunk::CodexUserInputRequired {
                    interaction_id,
                    questions,
                    respond,
                    ..
                } = chunk
                {
                    if interaction_id == "expired" {
                        assert!(matches!(rx.recv().await.unwrap(), AiStreamChunk::CodexUserInputExpired(id) if id == interaction_id));
                        continue;
                    }
                    assert_eq!(interaction_id, "ask-1");
                    assert_eq!(questions.len(), 1);
                    assert_eq!(questions[0].id, "env");
                    let mut map = HashMap::new();
                    if submit {
                        map.insert("env".to_owned(), vec!["staging".to_owned()]);
                    }
                    let _ = respond.send(map).await;
                } else if matches!(chunk, AiStreamChunk::Done | AiStreamChunk::Error(_)) {
                    break;
                }
            }
        };
        let (turn_res, _) = timeout(Duration::from_secs(10), async {
            tokio::join!(driver, responder)
        })
        .await
        .unwrap();
        let turn = turn_res.unwrap();
        assert_eq!(turn.text, expected_text);
        let wire_text = fs::read_to_string(cwd.join("wire")).unwrap();
        assert!(wire_text.contains("\"danger-full-access\""));
        assert!(wire_text.contains("\"dangerFullAccess\""));
    }
}

#[tokio::test]
async fn codex_approvals_and_mcp_servers_roundtrip() {
    let peer_script = r#"#!/usr/bin/env python3
import json, sys
from pathlib import Path
root = Path(__file__).resolve().parent
def recv():
    msg = json.loads(sys.stdin.readline())
    with (root / "wire").open("a") as out:
        print(json.dumps(msg), file=out)
    return msg
def send(**m):
    print(json.dumps(m), flush=True)
init = recv()
send(id=init["id"], result={"userAgent": "synthetic"})
recv()
start = recv()
send(id=start["id"], result={"thread": {"id": "t-ap"}})
turn = recv()
send(id=turn["id"], result={"turn": {"id": "u-ap", "status": "inProgress"}})
send(id="cmd-1", method="item/commandExecution/requestApproval", params={"itemId": "c1", "command": "ls -la"})
r1 = recv()
send(id="fc-1", method="item/fileChange/requestApproval", params={"itemId": "f1", "reason": "edit"})
r2 = recv()
send(id="perm-1", method="item/permissions/requestApproval", params={"itemId": "p1", "permissions": {"network": True}})
r3 = recv()
summary = f"{r1['result']['decision']},{r2['result']['decision']},{r3['result']['permissions'].get('network', False)}"
send(method="item/agentMessage/delta", params={"threadId": "t-ap", "turnId": "u-ap", "itemId": "m1", "delta": summary})
send(method="turn/completed", params={"threadId": "t-ap", "turn": {"id": "u-ap", "status": "completed"}})
"#;

    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let peer = cwd.join("peer");
    fs::write(&peer, peer_script).unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
    let cancel = CancellationToken::new();
    let (tx, rx) = async_channel::bounded(16);
    let mcp = build_codex_mcp_servers("http://127.0.0.1:4242/mcp", "secret-tok");
    let req = CodexRequest {
        command: peer.to_str().unwrap(),
        cwd,
        prompt: "run checks",
        allow_native_questions: false,
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        thread_id: None,
        system_context: None,
        mcp_servers: Some(mcp.clone()),
    };
    let driver = run_codex_turn(req, &cancel, Some(&tx));
    let mut seen_tools = Vec::new();
    let responder = async {
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_name, respond, ..
                } => {
                    seen_tools.push(tool_name.clone());
                    let approve = tool_name != "codex.file_change";
                    let _ = respond.send(approve).await;
                }
                AiStreamChunk::Done | AiStreamChunk::Error(_) => break,
                _ => {}
            }
        }
    };
    let (turn_res, _) = timeout(Duration::from_secs(10), async {
        tokio::join!(driver, responder)
    })
    .await
    .unwrap();
    let turn = turn_res.unwrap();
    assert_eq!(turn.text, "accept,decline,True");
    assert_eq!(
        seen_tools,
        vec!["codex.command", "codex.file_change", "codex.permissions"]
    );
    let wire: Vec<Value> = fs::read_to_string(cwd.join("wire"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(wire[2]["params"]["config"]["mcp_servers"], mcp);
}

#[tokio::test]
async fn managed_app_server_resumes_exact_thread_without_streaming_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peer");
    fs::write(&path, include_str!("peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join("mode"), "resume").unwrap();
    let captured = std::sync::Mutex::new(String::new());
    let (tx, rx) = async_channel::bounded(20);
    let turn = run_managed_codex_turn(
        ExternalAgentKind::CodexAppServer,
        CodexRequest {
            command: path.to_str().unwrap(),
            cwd: dir.path(),
            prompt: "question resume",
            allow_native_questions: true,
            permission_mode: AiPermissionMode::Confirm,
            model: Some("example/high"),
            thread_id: Some("thread-resume"),
            system_context: None,
            mcp_servers: None,
        },
        &CancellationToken::new(),
        Some(&tx),
        Some(&|id| *captured.lock().unwrap() = id.to_owned()),
    )
    .await
    .unwrap();
    assert_eq!(turn.text, "猫 resume!");
    assert_eq!(captured.into_inner().unwrap(), "thread-resume");
    while let Ok(event) = rx.try_recv() {
        assert!(!matches!(
            event,
            AiStreamChunk::ProviderContinuation(_) | AiStreamChunk::Done
        ));
    }
    let wire = fs::read_to_string(dir.path().join("wire")).unwrap();
    let resume: Value = serde_json::from_str(wire.lines().nth(2).unwrap()).unwrap();
    assert_eq!(resume["params"]["excludeTurns"], true);
    assert_eq!(resume["params"]["config"]["features.default_mode_request_user_input"], true);
    let turn: Value = serde_json::from_str(wire.lines().last().unwrap()).unwrap();
    assert_eq!(turn["params"]["effort"], "high");
    assert_eq!(turn["params"]["model"], "example");
}

#[tokio::test]
async fn resume_falls_back_when_older_codex_rejects_exclude_turns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peer");
    fs::write(&path, include_str!("peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join("mode"), "resume-legacy").unwrap();
    let turn = run_managed_codex_turn(
        ExternalAgentKind::CodexAppServer,
        CodexRequest {
            command: path.to_str().unwrap(),
            cwd: dir.path(),
            prompt: "question resume-legacy",
            allow_native_questions: false,
            permission_mode: AiPermissionMode::Confirm,
            model: None,
            thread_id: Some("thread-resume-legacy"),
            system_context: None,
            mcp_servers: None,
        },
        &CancellationToken::new(),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(turn.text, "猫 resume-legacy!");
    assert_eq!(LINE_LIMIT, 64 * 1024 * 1024);
}

#[tokio::test]
async fn codex_catalog_probe_only_requests_models_and_reaps_peer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peer");
    fs::write(&path, r#"#!/usr/bin/env python3
import json, sys
for line in sys.stdin:
    row = json.loads(line)
    method = row["method"]
    with open("methods", "a") as f:
        f.write(method + "\n")
    if method == "initialize":
        result = {}
    elif method == "initialized":
        continue
    elif method == "model/list":
        assert not row["params"]["includeHidden"]
        if not row["params"]["cursor"]:
            result = {"data":[{"id":"flash","model":"flash","hidden":False},{"id":"hidden","hidden":True}],"nextCursor":"more"}
        else:
            assert row["params"]["cursor"] == "more"
            result = {"data":[{"id":"pro","model":"pro","hidden":False}],"nextCursor":None}
    else:
        raise RuntimeError(method)
    print(json.dumps({"id":row["id"],"result":result}), flush=True)
with open("closed", "w") as f:
    f.write("normal")
"#).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let rows = probe_codex_models(path.to_str().unwrap(), dir.path()).await.unwrap();
    assert_eq!(rows, ["flash","pro"]);
    assert_eq!(fs::read_to_string(dir.path().join("methods")).unwrap(), "initialize\ninitialized\nmodel/list\nmodel/list\n");
    assert!(dir.path().join("closed").is_file());
}
