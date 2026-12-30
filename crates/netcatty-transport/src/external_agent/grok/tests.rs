use super::*;
use std::{fs, os::unix::fs::PermissionsExt, sync::Mutex};

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("grok");
    fs::write(
        &cli,
        r#"#!/usr/bin/python3
from pathlib import Path
import json, os, sys, time, signal
root = Path(__file__).parent
args = sys.argv[1:]
assert args[:2] == ["--no-auto-update", "-p"]
mode = args[2]
assert args[3:5] == ["--output-format", "streaming-json"]
assert args[args.index("-m")+1] == "vendor/model"
assert args[args.index("--reasoning-effort")+1] == "high"
assert Path(args[args.index("--cwd")+1]).resolve() == Path.cwd().resolve()
assert args[args.index("-r")+1] == "previous"
assert "--always-approve" not in args and "plan" in args
assert "run_terminal_command" in args[args.index("--disallowed-tools")+1]
assert "fixture-token" not in " ".join(args)
if mode in ("mcp","cancel"):
    body = Path(".grok/config.toml").read_text()
    assert "--mcp-stdio" in body and "fixture-token" not in body
    assert os.environ["NETCATTY_MCP_PORT"] == "4356"
    assert os.environ["NETCATTY_MCP_BEARER_TOKEN"] == "fixture-token"
    (root/"project").write_text(str(Path.cwd()))
else:
    assert "NETCATTY_MCP_BEARER_TOKEN" not in os.environ
def emit(**data): print(json.dumps(data),flush=True)
if mode == "cancel":
    signal.signal(signal.SIGTERM,signal.SIG_IGN)
    (root/"pid").write_text(str(os.getpid()))
    time.sleep(20)
elif mode == "auth":
    print("not authenticated",file=sys.stderr)
    sys.exit(2)
elif mode == "error":
    emit(type="error", message="driver failure")
elif mode == "partial":
    emit(type="text",data="partial")
else:
    print("diagnostic")
    emit(type="thought",data="thought")
    emit(type="plan",entries=[{"title":"read","status":"done"}])
    for _ in range(2):
        emit(type="tool_call_update",tool_call_id="c1",tool_name="lookup",rawOutput={"text":"done"})
    emit(type="text",data="猫")
    emit(type="text",data=" OK")
    u = dict(promptTokens=5,completion_tokens=3,cachedReadTokens=2,reasoning_output_tokens=1)
    emit(type="usage",usage=u)
    print(json.dumps(dict(type="end",session_id="next",usage=u)),end="")
    sys.exit(7)
"#,
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    dir
}

fn request<'a>(path: &'a Path, mode: &'a str) -> GrokRequest<'a> {
    GrokRequest {
        command: path.to_str().unwrap(),
        cwd: path.parent().unwrap(),
        prompt: mode,
        model: Some("vendor/model/HIGH"),
        session_id: Some("previous"),
        permission_mode: AiPermissionMode::Confirm,
        tool_mode: "mcp",
        mcp: Some(("http://127.0.0.1:4356/mcp", "fixture-token")),
    }
}

#[tokio::test]
async fn grok_streaming_resume_tools_usage_and_isolated_stdio() {
    let dir = fixture();
    let original = dir.path().join(".grok");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("config.toml"), "unrelated").unwrap();
    let path = dir.path().join("grok");
    let (tx, rx) = async_channel::bounded(16);
    let session = Mutex::new(String::new());
    let result = run_grok_turn(
        request(&path, "mcp"),
        &CancellationToken::new(),
        Some(&tx),
        Some(&|id| *session.lock().unwrap() = id.into()),
    )
    .await
    .unwrap();
    assert_eq!(result.text, "猫 OK");
    assert_eq!(session.into_inner().unwrap(), "next");
    let project = fs::read_to_string(dir.path().join("project")).unwrap();
    assert!(!Path::new(&project).exists());
    assert_eq!(
        fs::read_to_string(original.join("config.toml")).unwrap(),
        "unrelated"
    );
    use AiStreamChunk::*;
    assert!(matches!(rx.try_recv(),Ok(ReasoningDelta(v)) if v=="thought"));
    assert!(matches!(rx.try_recv(),Ok(ReasoningDelta(v)) if v.contains("[x] read")));
    assert!(matches!(rx.try_recv(),Ok(ToolCall{name,..}) if name=="lookup"));
    assert!(matches!(rx.try_recv(),Ok(ToolResult{output,..}) if output=="done"));
    assert!(matches!(rx.try_recv(), Ok(TextDelta(_))));
    assert!(matches!(rx.try_recv(), Ok(TextDelta(_))));
    assert!(
        matches!(rx.try_recv(),Ok(Usage{turn,..}) if turn.total_tokens==Some(8) && turn.cached_input_tokens==Some(2) && turn.reasoning_tokens==Some(1))
    );
    assert!(rx.is_empty());
}

#[tokio::test]
async fn grok_rejects_incomplete_turn_and_cleans_up_cancellation() {
    let dir = fixture();
    let path = dir.path().join("grok");
    for (mode, expected) in [
        ("partial", "ended before"),
        ("auth", "grok login"),
        ("error", "driver failure"),
    ] {
        let mut req = request(&path, mode);
        req.tool_mode = "disabled";
        let error = run_grok_turn(req, &CancellationToken::new(), None, None)
            .await
            .unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let cancel = CancellationToken::new();
    let turn = run_grok_turn(request(&path, "cancel"), &cancel, None, None);
    let stop = async {
        while !dir.path().join("pid").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.cancel();
    };
    let (res, ()) =
        tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(turn, stop) })
            .await
            .unwrap();
    assert_eq!(res.unwrap_err(), CANCELLED);
    let pid = fs::read_to_string(dir.path().join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert!(!Path::new(&fs::read_to_string(dir.path().join("project")).unwrap()).exists());
}

#[test]
fn grok_permissions_models_and_mcp_endpoint() {
    let path = Path::new("/fixture/cli");
    let mut req = request(path, "hello");
    req.model = Some("provider/custom");
    req.tool_mode = "skills";
    req.permission_mode = AiPermissionMode::Auto;
    let auto = args(&req, req.cwd).unwrap();
    assert!(auto.iter().any(|s| s == "--always-approve"));
    assert!(auto.iter().any(|s| s == "provider/custom"));
    assert!(!auto
        .iter()
        .any(|s| s == "--reasoning-effort" || s == "--disallowed-tools"));
    req.permission_mode = AiPermissionMode::Observer;
    let obs = args(&req, req.cwd).unwrap();
    assert!(obs.iter().any(|s| s == "plan"));
    assert!(!obs.iter().any(|s| s == "--always-approve"));
    req.session_id = Some("--last");
    assert!(args(&req, req.cwd).is_err());
    assert!(endpoint("http://example.org:1234/mcp").is_err());
}
