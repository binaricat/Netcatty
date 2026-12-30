//! Grok Build headless CLI. ACP remains the default managed transport.
use super::{process::Process, ExternalAgentTurn};
use crate::types::{AiPermissionMode, AiStreamChunk};
use async_channel::Sender;
use netcatty_domain::agent_activity::AgentUsage;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

#[cfg(all(test, unix))]
mod tests;

const CANCELLED: &str = "external agent cancelled";
const LOCKED_TOOLS: &str = "run_terminal_command,run_terminal_cmd,search_replace,write,Agent";
const LINE_LIMIT: usize = 64 * 1024 * 1024;
const TURN_LIMIT: usize = 128 * 1024 * 1024;
const LOGIN: &str = "Grok Build is not logged in. Run `grok login` or set XAI_API_KEY, then retry.";

/// Settings wins over legacy environment overrides. The fallback also
/// understands aliases used by older headless builds.
pub fn grok_runtime(row: &Value) -> netcatty_domain::cli_runtime::GrokRuntime {
    let fallback = std::env::var("NETCATTY_GROK_RUNTIME").ok();
    let value = row["grokRuntime"]
        .as_str()
        .or_else(|| row["env"]["NETCATTY_GROK_RUNTIME"].as_str())
        .or(fallback.as_deref());
    netcatty_domain::cli_runtime::GrokRuntime::parse(
        netcatty_domain::sdk_session_identity::normalize_sdk_runtime(value),
    )
}

pub struct GrokRequest<'a> {
    pub command: &'a str,
    pub cwd: &'a Path,
    pub prompt: &'a str,
    pub model: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub permission_mode: AiPermissionMode,
    pub tool_mode: &'a str,
    /// URL and bearer token supplied by the live local MCP bridge.
    pub mcp: Option<(&'a str, &'a str)>,
}

fn args(request: &GrokRequest<'_>, cwd: &Path) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = [
        "--no-auto-update",
        "-p",
        request.prompt,
        "--output-format",
        "streaming-json",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if let Some(value) = request.model.map(str::trim).filter(|s| !s.is_empty()) {
        let selection = value
            .rsplit_once('/')
            .map(|(model, effort)| (model, effort.to_ascii_lowercase()))
            .filter(|(model, effort)| {
                !model.is_empty()
                    && matches!(
                        effort.as_str(),
                        "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                    )
            });
        let model = selection.as_ref().map(|s| s.0).unwrap_or(value);
        if model.starts_with('-') {
            return Err("Invalid Grok model".into());
        }
        args.extend(["-m".into(), model.into()]);
        if let Some((_, effort)) = selection {
            args.extend(["--reasoning-effort".into(), effort]);
        }
    }
    args.extend([
        "--cwd".into(),
        cwd.to_str().ok_or("Invalid Grok working directory")?.into(),
    ]);
    if let Some(id) = request.session_id {
        if id.is_empty()
            || id.starts_with('-')
            || id.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        {
            return Err("Invalid Grok session ID".into());
        }
        args.extend(["-r".into(), id.into()]);
    }
    // A headless process has no interactive approval channel. Never
    // translate Confirm into an unconditional local approval.
    if request.permission_mode == AiPermissionMode::Auto {
        args.push("--always-approve".into());
    } else {
        args.extend(["--permission-mode".into(), "plan".into()]);
    }
    if request.tool_mode != "skills" {
        args.extend(["--disallowed-tools".into(), LOCKED_TOOLS.into()]);
    }
    Ok(args)
}

fn endpoint(url: &str) -> Result<u16, String> {
    let url = url::Url::parse(url).map_err(|_| "Invalid local MCP endpoint")?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "0.0.0.0"))
        || url.path() != "/mcp"
    {
        return Err("Invalid local MCP endpoint".into());
    }
    url.port()
        .filter(|port| *port >= 1024)
        .ok_or_else(|| "Invalid local MCP port".into())
}

/// Grok reads project MCP config from --cwd. Use a private workspace per
/// turn so parallel chats and crashes cannot change the user's project.
/// The stdio client inherits this turn's loopback credentials via env.
fn workspace() -> Result<tempfile::TempDir, String> {
    let tmp = tempfile::Builder::new()
        .prefix("netcatty-grok-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let dir = tmp.path().join(".grok");
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_str().ok_or("Invalid Netcatty executable path")?;
    let config=format!("[mcp_servers.netcatty-remote-hosts]\ncommand = {}\nargs = [\"--mcp-stdio\"]\nenabled = true\n",json!(exe));
    std::fs::write(dir.join("config.toml"), config).map_err(|e| e.to_string())?;
    Ok(tmp)
}

fn auth_failure(message: &str) -> bool {
    let msg = message.to_ascii_lowercase();
    [
        "not authenticated",
        "not logged in",
        "unauthenticated",
        "unauthorized",
        "sign in",
        "authentication failed",
        "authentication required",
        "authentication missing",
        "auth failed",
        "auth required",
        "auth missing",
        "grok login",
        "xai_api_key",
    ]
    .iter()
    .any(|key| msg.contains(key))
}

fn field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value[*key].as_str().filter(|s| !s.is_empty()))
}

fn usage(value: &Value) -> Option<AgentUsage> {
    let n = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            value[*key]
                .as_u64()
                .or_else(|| value[*key].as_str()?.parse().ok())
        })
    };
    let input_tokens = n(&[
        "input_tokens",
        "inputTokens",
        "prompt_tokens",
        "promptTokens",
    ])
    .unwrap_or_default();
    let output_tokens = n(&[
        "output_tokens",
        "outputTokens",
        "completion_tokens",
        "completionTokens",
    ])
    .unwrap_or_default();
    let cached_input_tokens = n(&[
        "cache_read_input_tokens",
        "cached_input_tokens",
        "cachedInputTokens",
        "cachedReadTokens",
        "cached_read_tokens",
    ]);
    let reasoning_tokens = n(&[
        "reasoning_tokens",
        "reasoningTokens",
        "reasoning_output_tokens",
        "reasoningOutputTokens",
    ]);
    let total_tokens = n(&["total_tokens", "totalTokens"])
        .filter(|n| *n > 0)
        .unwrap_or(input_tokens.saturating_add(output_tokens));
    (total_tokens > 0
        || cached_input_tokens.unwrap_or_default() > 0
        || reasoning_tokens.unwrap_or_default() > 0)
        .then_some(AgentUsage {
            input_tokens,
            output_tokens,
            cached_input_tokens,
            reasoning_tokens,
            total_tokens: Some(total_tokens),
            estimated: None,
        })
}

fn plan(frame: &Value) -> Option<String> {
    let entries = frame["entries"].as_array()?;
    let mut rows = Vec::new();
    for item in entries {
        let Some(text) = item
            .as_str()
            .or_else(|| field(item, &["content", "text", "title", "step"]))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let state = field(item, &["status", "state"])
            .unwrap_or_default()
            .to_ascii_lowercase();
        let done = item["completed"] == true
            || matches!(
                state.as_str(),
                "completed" | "complete" | "done" | "finished" | "success"
            );
        rows.push(format!("- [{}] {text}", if done { "x" } else { " " }));
    }
    (!rows.is_empty()).then(|| format!("\n{}\n", rows.join("\n")))
}

#[derive(Default)]
struct Stream {
    calls: HashSet<String>,
    results: HashSet<String>,
    last_plan: Option<String>,
    last_usage: Option<AgentUsage>,
    complete: bool,
}

impl Stream {
    fn translate(&mut self, frame: &Value) -> Result<Vec<AiStreamChunk>, String> {
        let mut out = Vec::new();
        match frame["type"].as_str() {
            Some("thought" | "text") => {
                if let Some(data) = field(frame, &["data"]) {
                    out.push(if frame["type"] == "text" {
                        AiStreamChunk::TextDelta(data.into())
                    } else {
                        AiStreamChunk::ReasoningDelta(data.into())
                    });
                }
            }
            Some("tool_call" | "tool_call_update") => {
                let Some(id) = field(frame, &["toolCallId", "tool_call_id", "id"]) else {
                    return Ok(out);
                };
                if self.calls.insert(id.into()) {
                    let name = field(frame, &["toolName", "tool_name", "title"]).unwrap_or("tool");
                    let input = ["rawInput", "input"]
                        .iter()
                        .map(|key| &frame[*key])
                        .find(|v| v.is_object() || v.is_array())
                        .map(Value::to_string)
                        .unwrap_or_else(|| "{}".into());
                    out.push(AiStreamChunk::ToolCall {
                        id: id.into(),
                        name: name.into(),
                        arguments_json: input,
                    });
                }
                let status = frame["status"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let failed = matches!(status.as_str(), "failed" | "error" | "cancelled");
                if frame["type"] == "tool_call_update"
                    && (failed || status == "completed" || !frame["rawOutput"].is_null())
                    && self.results.insert(id.into())
                {
                    let output = ["rawOutput", "content", "error"]
                        .iter()
                        .map(|key| &frame[*key])
                        .find(|v| !v.is_null())
                        .map(|v| {
                            v.as_str()
                                .or_else(|| field(v, &["text", "message"]))
                                .map(str::to_owned)
                                .unwrap_or_else(|| v.to_string())
                        })
                        .unwrap_or_default();
                    out.push(AiStreamChunk::ToolResult {
                        tool_call_id: id.into(),
                        output,
                        is_error: failed,
                    });
                }
            }
            Some("plan") => {
                if let Some(text) = plan(frame).filter(|p| self.last_plan.as_ref() != Some(p)) {
                    self.last_plan = Some(text.clone());
                    out.push(AiStreamChunk::ReasoningDelta(text));
                }
            }
            Some("usage" | "end") => {
                self.complete = frame["type"] == "end";
                if let Some(turn) = usage(frame.get("usage").unwrap_or(frame))
                    .filter(|u| self.last_usage.as_ref() != Some(u))
                {
                    self.last_usage = Some(turn.clone());
                    out.push(AiStreamChunk::Usage {
                        step_input_tokens: turn.input_tokens,
                        turn,
                    });
                }
            }
            Some("error") => {
                let message =
                    field(frame, &["message", "error"]).unwrap_or("Grok Build turn failed");
                return Err(if auth_failure(message) {
                    LOGIN.into()
                } else {
                    message.into()
                });
            }
            _ => {}
        }
        Ok(out)
    }
}

async fn read_stream(
    output: tokio::process::ChildStdout,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    let mut reader = BufReader::new(output);
    let mut state = Stream::default();
    let mut turn = ExternalAgentTurn {
        text: String::new(),
        raw: vec![],
    };
    let mut remaining = TURN_LIMIT;
    let mut line = Vec::new();
    loop {
        line.clear();
        let len = tokio::time::timeout(
            Duration::from_secs(120),
            (&mut reader)
                .take((LINE_LIMIT + 1) as u64)
                .read_until(b'\n', &mut line),
        )
        .await
        .map_err(|_| "Grok stream timed out")?
        .map_err(|e| e.to_string())?;
        if len == 0 {
            return Err("Grok Build ended before the turn completed".into());
        }
        if len > LINE_LIMIT || len > remaining {
            return Err("Grok stream exceeded output limit".into());
        }
        remaining -= len;
        let Ok(frame) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        for event in state.translate(&frame)? {
            if let AiStreamChunk::TextDelta(text) = &event {
                turn.text.push_str(text);
            }
            if let Some(tx) = events {
                tx.send(event).await.map_err(|_| CANCELLED)?;
            }
        }
        if state.complete {
            if let (Some(publish), Some(id)) =
                (on_thread, field(&frame, &["sessionId", "session_id"]))
            {
                publish(id);
            }
            turn.raw.push(frame);
            return Ok(turn);
        }
        turn.raw.push(frame);
    }
}

pub async fn run_grok_turn(
    request: GrokRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    let endpoint = match (request.tool_mode, request.mcp) {
        ("mcp", Some((url, token))) if !token.is_empty() => Some((endpoint(url)?, token)),
        ("mcp", Some(_)) => return Err("Missing local MCP token".into()),
        _ => None,
    };
    let project = endpoint.map(|_| workspace()).transpose()?;
    let cwd = project.as_ref().map(|d| d.path()).unwrap_or(request.cwd);
    let args = args(&request, cwd)?;
    crate::ai_model_privacy::external::check_handoff().await?;
    // The argument vector already contains the prompt. A cancellation
    // during the policy check must prevent spawning, not just stop reads.
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    let mut child = Process::spawn_headless(request.command, &args, cwd, endpoint)?;
    drop(child.0.stdin.take());
    let output = child.0.stdout.take().ok_or("Missing Grok stdout")?;
    let mut errors = child.0.stderr.take().ok_or("Missing Grok stderr")?;
    let mut stderr = Vec::new();
    let drain = async {
        let _ = (&mut errors).take(65536).read_to_end(&mut stderr).await;
        let _ = tokio::io::copy(&mut errors, &mut tokio::io::sink()).await;
        std::future::pending::<()>().await
    };
    let result = tokio::select! {
        biased;
        _=cancel.cancelled()=>Err(CANCELLED.into()),
        _=async{match events{Some(tx)=>tx.closed().await,None=>std::future::pending().await}}=>Err(CANCELLED.into()),
        _=drain=>unreachable!(),
        result=read_stream(output,events,on_thread)=>result,
    };
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        child.interrupt();
        child.stop(true).await;
        return Err(CANCELLED.into());
    }
    child.stop(false).await;
    if result.is_err() && !cancel.is_cancelled() && auth_failure(&String::from_utf8_lossy(&stderr))
    {
        return Err(LOGIN.into());
    }
    result
}
