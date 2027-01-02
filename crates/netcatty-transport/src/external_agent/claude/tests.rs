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
    let (tx, rx) = async_channel::bounded(16);
    let prompt = format!("question {mode}");
    let request = ClaudeRequest {
        command: path.to_str().unwrap(),
        cwd,
        prompt: &prompt,
        permission_mode: if mode == "requests" {
            AiPermissionMode::Observer
        } else {
            AiPermissionMode::Confirm
        },
        model: None,
        resume_session_id: None,
        mcp_config_json: None,
        system_context: None,
        tool_integration_mode: None,
    };
    let run = run_claude_turn(request, &cancel, Some(&tx));
    let stop = async {
        if matches!(mode, "cancel" | "initializing" | "stubborn") {
            while !cwd.join("ready").exists() || (mode != "initializing" && rx.len() < 3) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cancel.cancel();
        }
    };
    let (result, _) = timeout(Duration::from_secs(8), async { tokio::join!(run, stop) })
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
    let wire: Vec<Value> = fs::read_to_string(cwd.join("wire"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        wire[0],
        json!([
            "--output-format",
            "stream-json",
            "--verbose",
            "--input-format",
            "stream-json",
            "--permission-prompt-tool",
            "stdio",
            "--disallowedTools",
            "EnterPlanMode,ExitPlanMode,AskUserQuestion",
            "--include-partial-messages",
            "--permission-mode",
            "default"
        ])
    );
    assert_eq!(wire[1]["type"], "control_request");
    assert_eq!(
        wire[1]["request"],
        json!({"subtype":"initialize","systemPrompt":[""]})
    );
    if !matches!(mode, "initializing" | "rejected" | "mismatch") {
        assert_eq!(
            wire[2],
            json!({"type":"user","session_id":"","parent_tool_use_id":null,
            "message":{"role":"user","content":[{"type":"text","text":prompt}]}})
        );
    }
    let mut events = vec![];
    while let Ok(event) = rx.try_recv() {
        events.push(match event {
            AiStreamChunk::ReasoningDelta(s) => json!(["reasoning", s]),
            AiStreamChunk::TextDelta(s) => json!(["text", s]),
            AiStreamChunk::ToolCall { id, name, .. } => json!(["tool_call", id, name]),
            AiStreamChunk::ToolResult {
                tool_call_id,
                output,
                is_error,
            } => json!(["tool_result", tool_call_id, output, is_error]),
            AiStreamChunk::Error(_) => json!(["error"]),
            AiStreamChunk::Usage { turn, step_input_tokens } =>
                json!(["usage", turn.input_tokens, turn.cached_input_tokens, turn.total(), step_input_tokens]),
            AiStreamChunk::Done => json!(["done"]),
            other => panic!("unexpected event {other:?}"),
        });
    }
    eprintln!(
        "CLAUDE_TRACE {}",
        json!({"mode":mode,"wire":wire,"events":events})
    );
    (result, wire, events)
}

#[tokio::test]
async fn cumulative_usage_includes_cache_creation_but_only_reads_hit() {
    let (result, _, events) = exercise("usage").await;
    result.unwrap();
    assert_eq!(&events[events.len()-2..], &[json!(["usage", 10, 5, 12, 0]), json!(["done"])]);
}

#[tokio::test]
async fn fresh_sessions_only_emit_owned_partial_text_and_reasoning() {
    let (first, second) = tokio::join!(exercise("first"), exercise("second"));
    assert_ne!(first.1[1]["request_id"], second.1[1]["request_id"]);
    for (mode, (result, wire, events)) in [
        ("first", first),
        ("second", second),
        ("foreign", exercise("foreign").await),
    ] {
        let turn = result.unwrap();
        assert_eq!(turn.text, format!("猫 {mode}"));
        assert_eq!(turn.raw.len(), 5);
        assert!(turn
            .raw
            .iter()
            .all(|frame| frame["session_id"] == format!("session-{mode}")));
        assert_eq!(wire[3], "EOF");
        assert_eq!(
            events,
            vec![
                json!(["reasoning", "plan"]),
                json!(["text", "猫"]),
                json!(["text", format!(" {mode}")]),
                json!(["done"])
            ]
        );
    }
}

#[tokio::test]
async fn denies_permission_in_observer_and_rejects_assistant_error() {
    let (result, wire, _) = exercise("requests").await;
    assert!(result.is_ok());
    assert_eq!(
        wire[3],
        json!({"type":"control_response","response":{"subtype":"success","request_id":"p",
        "response":{"behavior":"deny","message":"Tool execution denied","toolUseID":"tid"}}})
    );
    assert_eq!(
        wire[4],
        json!({"type":"control_response","response":{"subtype":"error","request_id":"u",
        "error":"Unsupported control request subtype: unsupported"}})
    );
    assert_eq!(wire[5], "EOF");
    let (result, _, events) = exercise("assistant_error").await;
    assert!(result.is_err());
    assert_eq!(events, vec![json!(["error"])]);
}

#[tokio::test]
async fn partial_failure_and_unowned_responses_are_not_success() {
    for mode in [
        "mismatch", "rejected", "missing", "empty", "eof", "exit", "invalid", "failed", "error",
    ] {
        let (result, wire, events) = exercise(mode).await;
        assert!(result.is_err(), "{mode}");
        assert_eq!(events.last(), Some(&json!(["error"])));
        assert!(!events.contains(&json!(["done"])));
        if matches!(mode, "mismatch" | "rejected") {
            assert_eq!(wire[2], "EOF");
        }
    }
}

#[tokio::test]
async fn absolute_command_and_live_receiver_are_required_before_spawn() {
    let dir = tempfile::tempdir().unwrap();
    let request = || ClaudeRequest {
        command: "synthetic-relative-peer",
        cwd: dir.path(),
        prompt: "unused",
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        resume_session_id: None,
        mcp_config_json: None,
        system_context: None,
        tool_integration_mode: None,
    };
    let cancel = CancellationToken::new();
    assert_eq!(
        run_claude_turn(request(), &cancel, None).await.unwrap_err(),
        "Claude executable must be an absolute path"
    );
    let (tx, rx) = async_channel::bounded(1);
    drop(rx);
    assert_eq!(
        run_claude_turn(request(), &cancel, Some(&tx))
            .await
            .unwrap_err(),
        CANCELLED
    );
    cancel.cancel();
    assert_eq!(
        run_claude_turn(request(), &cancel, None).await.unwrap_err(),
        CANCELLED
    );
}

#[tokio::test]
async fn cancellation_closes_stdin_and_reaps_even_a_hung_peer() {
    for mode in ["cancel", "initializing", "stubborn"] {
        let (result, wire, events) = exercise(mode).await;
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert_eq!(wire.last(), Some(&json!("EOF")));
        assert_eq!(wire.len(), if mode == "initializing" { 3 } else { 4 });
        assert!(!events.contains(&json!(["done"])));
        assert!(!events.contains(&json!(["error"])));
    }
}

#[tokio::test]
async fn claude_mcp_config_resume_approval_and_tool_streaming_roundtrip() {
    let script = r#"#!/usr/bin/env python3
import json, sys
from pathlib import Path
root = Path(__file__).resolve().parent
with (root / "argv.json").open("w") as out:
    json.dump(sys.argv[1:], out)
init = json.loads(sys.stdin.readline())
print(json.dumps({"type":"control_response","response":{"subtype":"success","request_id":init["request_id"],"response":{}}}), flush=True)
user = json.loads(sys.stdin.readline())
print(json.dumps({"type":"system","subtype":"init","session_id":"sess-mcp"}), flush=True)
print(json.dumps({"type":"control_request","request_id":"req-allow","request":{"subtype":"can_use_tool","tool_name":"mcp__netcatty__terminal_execute","tool_use_id":"tu-1","input":{"command":"uptime"}}}), flush=True)
r_allow = json.loads(sys.stdin.readline())
print(json.dumps({"type":"control_request","request_id":"req-deny","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"tu-2","input":{"command":"rm -rf /"}}}), flush=True)
r_deny = json.loads(sys.stdin.readline())
print(json.dumps({"type":"stream_event","session_id":"sess-mcp","event":{"type":"content_block_start","content_block":{"type":"tool_use","id":"tu-1","name":"mcp__netcatty__terminal_execute","input":{"command":"uptime"}}}}), flush=True)
print(json.dumps({"type":"user","session_id":"sess-mcp","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu-1","content":"up 10 days","is_error":False}]}}), flush=True)
summary = f"{r_allow['response']['response']['behavior']},{r_deny['response']['response']['behavior']}"
print(json.dumps({"type":"stream_event","session_id":"sess-mcp","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":summary}}}), flush=True)
print(json.dumps({"type":"result","subtype":"success","is_error":False,"session_id":"sess-mcp"}), flush=True)
"#;
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let peer = cwd.join("peer");
    fs::write(&peer, script).unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
    let mcp_cfg = build_claude_mcp_config_json("http://127.0.0.1:4242/mcp", "tok-claude");
    let cancel = CancellationToken::new();
    let (tx, rx) = async_channel::bounded(16);
    let req = ClaudeRequest {
        command: peer.to_str().unwrap(),
        cwd,
        prompt: "check uptime",
        permission_mode: AiPermissionMode::Confirm,
        model: Some("claude-sonnet-4-6"),
        resume_session_id: Some("sess-prev"),
        mcp_config_json: Some(&mcp_cfg),
        system_context: Some("Host: web-1"),
        tool_integration_mode: None,
    };
    let driver = run_claude_turn(req, &cancel, Some(&tx));
    let mut saw_tool_call = false;
    let mut saw_tool_result = false;
    let responder = async {
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::ToolApprovalRequired {
                    tool_name, respond, ..
                } => {
                    let allow = tool_name.starts_with("mcp__netcatty__");
                    let _ = respond.send(allow).await;
                }
                AiStreamChunk::ToolCall { id, name, .. } => {
                    assert_eq!(id, "tu-1");
                    assert_eq!(name, "mcp__netcatty__terminal_execute");
                    saw_tool_call = true;
                }
                AiStreamChunk::ToolResult {
                    tool_call_id,
                    output,
                    is_error,
                } => {
                    assert_eq!(tool_call_id, "tu-1");
                    assert_eq!(output, "up 10 days");
                    assert!(!is_error);
                    saw_tool_result = true;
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
    assert_eq!(turn.text, "allow,deny");
    assert!(saw_tool_call);
    assert!(saw_tool_result);
    let argv_written: Vec<String> =
        serde_json::from_str(&fs::read_to_string(cwd.join("argv.json")).unwrap()).unwrap();
    assert!(argv_written
        .windows(2)
        .any(|w| w == ["--mcp-config", mcp_cfg.as_str()]));
    assert!(argv_written
        .windows(2)
        .any(|w| w == ["--resume", "sess-prev"]));
    assert!(argv_written
        .windows(2)
        .any(|w| w == ["--model", "claude-sonnet-4-6"]));
    assert!(!argv_written
        .iter()
        .any(|a| a == "--strict-mcp-config" || a == "--no-session-persistence"));
}

#[test]
fn claude_tool_integration_mode_switches_tools_and_mcp_config() {
    let cwd = std::path::Path::new("/tmp");
    let mcp_cfg = build_claude_mcp_config_json("http://127.0.0.1:4242/mcp", "tok-test");
    let mcp_args = argv_for_request(&ClaudeRequest {
        command: "/usr/bin/claude",
        cwd,
        prompt: "hi",
        permission_mode: AiPermissionMode::Confirm,
        model: Some("claude-sonnet-4-6/medium"),
        resume_session_id: None,
        mcp_config_json: Some(&mcp_cfg),
        system_context: None,
        tool_integration_mode: Some("mcp"),
    });
    assert!(mcp_args.windows(2).any(|w| w == ["--tools", ""]));
    assert!(mcp_args.windows(2).any(|w| w == ["--model", "claude-sonnet-4-6"]));
    assert!(mcp_args.windows(2).any(|w| w == ["--effort", "medium"]));
    assert!(mcp_args
        .windows(2)
        .any(|w| w == ["--mcp-config", mcp_cfg.as_str()]));

    let disabled_args = argv_for_request(&ClaudeRequest {
        command: "/usr/bin/claude",
        cwd,
        prompt: "hi",
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        resume_session_id: None,
        mcp_config_json: Some(&mcp_cfg),
        system_context: None,
        tool_integration_mode: Some("disabled"),
    });
    assert!(disabled_args.windows(2).any(|w| w == ["--tools", ""]));
    assert!(!disabled_args
        .iter()
        .any(|a| a == "--mcp-config" || a.contains("tok-test")));

    let skills_args = argv_for_request(&ClaudeRequest {
        command: "/usr/bin/claude",
        cwd,
        prompt: "hi",
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        resume_session_id: None,
        mcp_config_json: Some(&mcp_cfg),
        system_context: None,
        tool_integration_mode: Some("skills"),
    });
    assert!(skills_args
        .windows(2)
        .any(|w| w == ["--tools", "Bash,Skill"]));
    assert!(!skills_args.iter().any(|a| a == "--mcp-config"));
}

#[tokio::test]
async fn managed_claude_resumes_and_only_publishes_system_init() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peer");
    fs::write(&path, include_str!("peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(dir.path().join("mode"), "foreign").unwrap();
    let captured = std::sync::Mutex::new(Vec::new());
    let turn = run_managed_claude_turn(
        ClaudeRequest {
            command: path.to_str().unwrap(),
            cwd: dir.path(),
            prompt: "hello",
            permission_mode: AiPermissionMode::Confirm,
            model: None,
            resume_session_id: Some("previous"),
            mcp_config_json: None,
            system_context: None,
            tool_integration_mode: None,
        },
        &CancellationToken::new(),
        None,
        Some(&|id| captured.lock().unwrap().push(id.to_string())),
    )
    .await
    .unwrap();
    assert!(!turn.text.contains("wrong-session"));
    assert_eq!(captured.into_inner().unwrap(), ["session-foreign"]);
    let wire = fs::read_to_string(dir.path().join("wire")).unwrap();
    let rows: Vec<Value> = wire
        .lines()
        .map(|v| serde_json::from_str(v).unwrap())
        .collect();
    assert!(rows[0]
        .as_array()
        .unwrap()
        .windows(2)
        .any(|w| w[0] == "--resume" && w[1] == "previous"));
    assert_eq!(rows[2]["session_id"], "previous");
}

#[tokio::test]
async fn claude_local_settings_are_passed_to_the_peer_without_secrets_in_argv() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path();
    let peer = cwd.join("peer");
    let script=include_str!("peer.py").replace("def frames(mode):",r#"Path('received').write_text(json.dumps([sys.argv[1:],os.getenv('CLAUDE_CONFIG_DIR'),os.getenv('ANTHROPIC_AUTH_TOKEN'),os.getenv('ANTHROPIC_MODEL')]))
def frames(mode):"#);
    fs::write(&peer, script).unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(cwd.join("mode"), "local").unwrap();
    let request = ClaudeRequest {
        command: peer.to_str().unwrap(),
        cwd,
        prompt: "offline",
        permission_mode: AiPermissionMode::Observer,
        model: None,
        resume_session_id: None,
        mcp_config_json: None,
        system_context: None,
        tool_integration_mode: None,
    };
    let dir = cwd.join("test config");
    let options=ClaudeOptions::local(Some(&dir),Some(r#"{"model": "haiku"}"#),
        "# ignored\npartial\nANTHROPIC_MODEL = one\nANTHROPIC_AUTH_TOKEN = fake=a=b\nANTHROPIC_MODEL=two\nCLAUDE_CONFIG_DIR=/ignored\nCLAUDE_CODE_EXECUTABLE=/ignored\nNETCATTY_CLAUDE_SETTINGS=/ignored").unwrap();
    run_configured_claude_turn(request, &options, &CancellationToken::new(), None, None)
        .await
        .unwrap();
    let received: Value = serde_json::from_slice(&fs::read(cwd.join("received")).unwrap()).unwrap();
    let argv = received[0].as_array().unwrap();
    assert_eq!(
        &argv[argv.len() - 2..],
        &[json!("--settings"), json!(r#"{"model":"haiku"}"#)]
    );
    assert!(!received[0].to_string().contains("fake"));
    assert_eq!(received[1], json!(dir));
    assert_eq!(received[2], "fake=a=b");
    assert_eq!(received[3], "two");
}

#[test]
fn claude_settings_reject_dangerous_keys_and_unsafe_settings() {
    for line in [
        "NODE_OPTIONS=x",
        "env=x",
        "PATH=/tmp",
        "LD_PRELOAD=x",
        "BASH_FUNC_x=x",
        "ANTHROPIC_AUTH_TOKEN=a\0b",
        "CLAUDE_CODE_SHELL=x",
        "ANTHROPIC_BASE_URL=file:///test",
    ] {
        assert!(ClaudeOptions::local(None, None, line).is_err());
    }
    for settings in [
        r#"{"env":{"NODE_OPTIONS":"foo"}}"#,
        r#"{"hooks":{}}"#,
        r#"{"permissions":{}}"#,
        r#"{"apiKeyHelper":"foo"}"#,
        "[]",
    ] {
        assert!(ClaudeOptions::local(None, Some(settings), "").is_err());
    }
}
