use super::{process::Process, ExternalAgentTurn, ExternalSteerRequest};
use crate::types::{AiPermissionMode, AiStreamChunk};
use async_channel::Sender;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

#[cfg(all(test, unix))]
mod tests;
#[cfg(test)]
mod steering_tests;
mod config;
pub use config::ClaudeOptions;

const CANCELLED: &str = "external agent cancelled";
const LINE_LIMIT: usize = 16 * 1024 * 1024;

pub(super) fn spawn_configured(
    command: &str, args: &mut Vec<String>, cwd: &Path, options: &ClaudeOptions,
) -> Result<Process, String> {
    if let Some(settings) = options.settings.as_ref() {
        args.extend(["--settings".into(), settings.clone()]);
    }
    Process::spawn_with_env(command, args, cwd, &options.env)
}

pub(super) fn argv() -> Vec<String> {
    [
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
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn build_claude_mcp_config_json(url: &str, bearer_token: &str) -> String {
    json!({
        "mcpServers": {
            "netcatty": {
                "type": "http",
                "url": url,
                "headers": {
                    "Authorization": format!("Bearer {bearer_token}")
                }
            }
        }
    })
    .to_string()
}

pub(crate) fn argv_for_request(request: &ClaudeRequest<'_>) -> Vec<String> {
    let mut args = argv();
    match request.permission_mode {
        AiPermissionMode::Auto => {
            args.push("--permission-mode".into());
            args.push("bypassPermissions".into());
            args.push("--allow-dangerously-skip-permissions".into());
        }
        AiPermissionMode::Observer | AiPermissionMode::Confirm => {
            args.push("--permission-mode".into());
            args.push("default".into());
        }
    }
    if let Some(model) = request.model.map(str::trim).filter(|s| !s.is_empty()) {
        // Only the picker effort suffix belongs in --effort.
        let model = match model.split_once('/') {
            Some((id, effort @ ("low" | "medium" | "high" | "xhigh" | "max"))) if !id.is_empty() => {
                args.extend(["--effort".into(), effort.to_owned()]);
                id
            }
            _ => model,
        };
        args.push("--model".into());
        args.push(model.to_owned());
    }
    if let Some(resume) = request
        .resume_session_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("--resume".into());
        args.push(resume.to_owned());
    }
    match request.tool_integration_mode.map(str::trim) {
        Some("skills") => {
            args.push("--tools".into());
            args.push("Bash,Skill".into());
        }
        Some("mcp" | "disabled") => {
            args.push("--tools".into());
            args.push(String::new());
        }
        _ => {}
    }
    if matches!(
        request.tool_integration_mode.map(str::trim),
        None | Some("mcp")
    ) {
        if let Some(mcp_cfg) = request
            .mcp_config_json
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            args.push("--mcp-config".into());
            args.push(mcp_cfg.to_owned());
        }
    }
    args
}

pub struct ClaudeRequest<'a> {
    pub command: &'a str,
    pub cwd: &'a Path,
    pub prompt: &'a str,
    pub permission_mode: AiPermissionMode,
    pub model: Option<&'a str>,
    pub resume_session_id: Option<&'a str>,
    pub mcp_config_json: Option<&'a str>,
    pub system_context: Option<&'a str>,
    pub tool_integration_mode: Option<&'a str>,
}

pub async fn run_claude_turn(
    request: ClaudeRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
) -> Result<ExternalAgentTurn, String> {
    let result = run_managed_claude_turn(request, cancel, events, None).await;
    if let Some(tx) = events {
        let event = match &result {
            Ok(_) => AiStreamChunk::Done,
            Err(e) if e == CANCELLED => return result,
            Err(e) => AiStreamChunk::Error(e.clone()),
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(CANCELLED.into()),
            sent = tx.send(event) => sent.map_err(|_| CANCELLED)?,
        }
    }
    result
}

/// The panel handles terminal events and keeps the native ID outside message metadata.
pub async fn run_managed_claude_turn(
    request: ClaudeRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    run_configured_claude_turn(request, &ClaudeOptions::default(), cancel, events, on_thread).await
}

pub async fn run_configured_claude_turn(
    request: ClaudeRequest<'_>,
    options: &ClaudeOptions,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    run_configured_turn(request, options, cancel, events, on_thread, false).await
}

pub async fn run_steerable_claude_turn(
    request: ClaudeRequest<'_>,
    options: &ClaudeOptions,
    cancel: &CancellationToken,
    events: &Sender<AiStreamChunk>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    run_configured_turn(request, options, cancel, Some(events), on_thread, true).await
}

async fn run_configured_turn(
    request: ClaudeRequest<'_>,
    options: &ClaudeOptions,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    steering: bool,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    if !Path::new(request.command).is_absolute() {
        return Err("Claude executable must be an absolute path".into());
    }
    let cwd = std::path::absolute(request.cwd).map_err(|e| e.to_string())?;
    if request.resume_session_id.is_some_and(|id| {
        id.is_empty() || id.starts_with('-') || id.chars().any(char::is_whitespace)
    }) {
        return Err("invalid Claude resume session ID".into());
    }
    let mut args = argv_for_request(&request);
    let mut child = spawn_configured(request.command, &mut args, &cwd, &options)?;
    let mut client = Client {
        input: child.0.stdin.take().ok_or("Claude stdin unavailable")?,
        output: BufReader::new(child.0.stdout.take().ok_or("Claude stdout unavailable")?),
        partial: Vec::new(),
        remaining: 32 * 1024 * 1024,
        permission_mode: request.permission_mode,
        events,
        cancel,
        emitted_tool_calls: HashSet::new(),
    };
    let result = client.run(&request, on_thread, steering).await;
    drop(client);
    child
        .stop(result.as_ref().is_err_and(|e| e == CANCELLED))
        .await;
    if cancel.is_cancelled() {
        return Err(CANCELLED.into());
    }
    result
}

struct Client<'a, I, O> {
    input: I,
    output: BufReader<O>,
    partial: Vec<u8>,
    remaining: usize,
    permission_mode: AiPermissionMode,
    events: Option<&'a Sender<AiStreamChunk>>,
    cancel: &'a CancellationToken,
    emitted_tool_calls: HashSet<String>,
}

struct PendingSteer {
    id: String,
    request: ExternalSteerRequest,
}

impl<I: AsyncWrite + Unpin, O: AsyncRead + Unpin> Client<'_, I, O> {
    async fn run(
        &mut self,
        request: &ClaudeRequest<'_>,
        on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
        steering: bool,
    ) -> Result<ExternalAgentTurn, String> {
        let cancel = self.cancel;
        let events = self.events;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(CANCELLED.into()),
            _ = async {
                match events {
                    Some(tx) => tx.closed().await,
                    None => std::future::pending().await,
                }
            } => Err(CANCELLED.into()),
            result = self.prompt(request, on_thread, steering) => result,
        }
    }

    async fn write(&mut self, frame: Value) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&frame).map_err(|e| e.to_string())?;
        if bytes.len() > LINE_LIMIT {
            return Err("Claude request too large".into());
        }
        bytes.push(b'\n');
        timeout(Duration::from_secs(10), self.input.write_all(&bytes))
            .await
            .map_err(|_| "Claude write timed out")?
            .map_err(|e| format!("Claude write failed: {e}"))
    }

    async fn emit(&self, chunk: AiStreamChunk) -> Result<(), String> {
        if let Some(tx) = self.events {
            tx.send(chunk).await.map_err(|_| CANCELLED)?;
        }
        Ok(())
    }

    async fn send_steer(
        &mut self,
        session: &str,
        request: ExternalSteerRequest,
    ) -> Result<Option<PendingSteer>, String> {
        let Ok(text) = crate::ai_model_privacy::external::protect_answer(json!(request.text)).await else {
            let _ = request.accepted.try_send(false);
            return Ok(None);
        };
        let id = uuid::Uuid::new_v4().to_string();
        self.write(json!({
            "type": "user", "uuid": id, "session_id": session, "parent_tool_use_id": null,
            "priority": "next", "origin": {"kind": "human"}, "client_composed": true,
            "message": {"role": "user", "content": [{"type": "text", "text": text}]}
        })).await?;
        Ok(Some(PendingSteer { id, request }))
    }

    async fn read_envelope(&mut self) -> Result<Value, String> {
        let limit = (LINE_LIMIT + 1).saturating_sub(self.partial.len());
        (&mut self.output)
            .take(limit as u64)
            .read_until(b'\n', &mut self.partial)
            .await
            .map_err(|e| e.to_string())?;
        let n = self.partial.len();
        if n == 0 {
            return Err("Claude stream ended before result".into());
        }
        if n > LINE_LIMIT || n > self.remaining {
            return Err("Claude response too large".into());
        }
        self.remaining -= n;
        let frame = serde_json::from_slice(&self.partial).map_err(|_| "invalid Claude JSON")?;
        self.partial.clear();
        Ok(frame)
    }

    async fn read(&mut self) -> Result<Value, String> {
        loop {
            let frame = self.read_envelope().await?;
            if !self.handle_control(&frame).await? {
                return Ok(frame);
            }
        }
    }

    async fn handle_control(&mut self, frame: &Value) -> Result<bool, String> {
        // A CLI redraw can precede even the initialize response. It carries no turn data.
        if frame["type"] == "system" && frame["subtype"] == "ui_invalidate" {
            return Ok(true);
        }
        if frame["type"] != "control_request" {
            return Ok(false);
        }
        let id = frame["request_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("missing Claude control request id")?;
        let request = &frame["request"];
        let subtype = request["subtype"]
            .as_str()
            .ok_or("missing Claude control subtype")?;
        let response = if subtype == "can_use_tool" {
            let tool_name = request["tool_name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("tool");
            let tool_use_id = request["tool_use_id"].as_str();
            let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
            let approved = match self.permission_mode {
                AiPermissionMode::Auto => true,
                AiPermissionMode::Observer => false,
                AiPermissionMode::Confirm => {
                    if let Some(tx) = self.events {
                        let tool_call_id = tool_use_id
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("claude-approval-{id}"));
                        let (resp_tx, resp_rx) = async_channel::bounded::<bool>(1);
                        let _ = tx
                            .send(AiStreamChunk::ToolApprovalRequired {
                                tool_call_id,
                                tool_name: tool_name.to_owned(),
                                arguments_json: input.to_string(),
                                respond: resp_tx,
                            })
                            .await;
                        tokio::select! {
                            biased;
                            _ = self.cancel.cancelled() => false,
                            res = resp_rx.recv() => res.unwrap_or(false),
                        }
                    } else {
                        false
                    }
                }
            };
            if approved {
                json!({
                    "subtype": "success",
                    "request_id": id,
                    "response": {
                        "behavior": "allow",
                        "updatedInput": input,
                        "toolUseID": tool_use_id
                    }
                })
            } else {
                json!({
                    "subtype": "success",
                    "request_id": id,
                    "response": {
                        "behavior": "deny",
                        "message": "Tool execution denied",
                        "toolUseID": tool_use_id
                    }
                })
            }
        } else {
            json!({
                "subtype": "error",
                "request_id": id,
                "error": format!("Unsupported control request subtype: {subtype}")
            })
        };
        self.write(json!({"type":"control_response","response":response}))
            .await?;
        Ok(true)
    }

    async fn prompt(
        &mut self,
        request: &ClaudeRequest<'_>,
        on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
        steerable: bool,
    ) -> Result<ExternalAgentTurn, String> {
        let id = uuid::Uuid::new_v4().to_string();
        crate::ai_model_privacy::external::check_handoff().await?;
        let system_prompt = match request
            .system_context
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(ctx) => json!([ctx]),
            None => json!([""]),
        };
        self.write(json!({
            "request_id": id,
            "type": "control_request",
            "request": { "subtype": "initialize", "systemPrompt": system_prompt }
        }))
        .await?;
        let ack = timeout(Duration::from_secs(10), self.read())
            .await
            .map_err(|_| "Claude initialization timed out")??;
        if ack["type"] != "control_response"
            || ack["response"]["request_id"] != id
            || ack["response"]["subtype"] != "success"
        {
            return Err("Claude initialization failed".into());
        }
        crate::ai_model_privacy::external::check_handoff().await?;
        let mut initial = steerable.then(|| uuid::Uuid::new_v4().to_string());
        let mut message = json!({
            "type": "user",
            "session_id": request.resume_session_id.unwrap_or(""),
            "parent_tool_use_id": null,
            "message": { "role": "user", "content": [{ "type": "text", "text": request.prompt }] }
        });
        if let Some(id) = &initial {
            message["uuid"] = json!(id);
        }
        self.write(message).await?;
        let mut session = None;
        let mut steering: Option<mpsc::Receiver<ExternalSteerRequest>> = None;
        let mut pending: Option<PendingSteer> = None;
        let mut waiting_for_reply = false;
        let mut reply_open = false;
        let mut held_reply = VecDeque::new();
        let mut replay = VecDeque::new();
        let mut reply_text_start = 0;
        let mut turn = ExternalAgentTurn {
            text: String::new(),
            raw: vec![],
        };
        loop {
            let frame = if let Some(frame) = replay.pop_front() { frame } else { tokio::select! {
                biased;
                frame = timeout(Duration::from_secs(120), self.read_envelope()) => {
                    frame.map_err(|_| "Claude stream timed out")??
                }
                request = async { steering.as_mut().unwrap().recv().await },
                    if pending.is_none() && steering.is_some() => {
                    if let Some(request) = request {
                        pending = self.send_steer(session.as_deref().unwrap(), request).await?;
                    } else {
                        steering = None;
                    }
                    continue;
                }
            }};
            // An approval cannot wait for result attribution. Give it the next reply's
            // card now, but do not acknowledge the draft or replay the control request.
            if waiting_for_reply && !reply_open && self.permission_mode == AiPermissionMode::Confirm
                && frame["type"] == "control_request" && frame["request"]["subtype"] == "can_use_tool"
            {
                self.emit(AiStreamChunk::NativeReplyStarted).await?;
                reply_open = true;
            }
            // A tool approval must finish once read, including its response write.
            if timeout(Duration::from_secs(120), self.handle_control(&frame))
                .await.map_err(|_| "Claude stream timed out")??
            {
                continue;
            }
            let kind = frame["type"].as_str().ok_or("missing Claude event type")?;
            let sid = frame["session_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("missing Claude session id")?;
            if let Some(current) = &session {
                if current != sid {
                    continue;
                }
            } else if kind == "command_lifecycle"
                && matches!(frame["state"].as_str(), Some("queued" | "started"))
                && initial.as_deref().is_some_and(|id| frame["command_uuid"] == id)
            {
                // Claude can report the UUID-tagged prompt before init. Only init binds the session.
                continue;
            } else if kind == "system" && frame["subtype"] == "init" {
                session = Some(sid.to_owned());
                if let Some(publish) = on_thread {
                    publish(sid);
                }
            } else {
                return Err("missing Claude system init".into());
            }
            let is_reply = matches!(kind, "stream_event" | "assistant") && frame["error"].is_null();
            let answered = kind == "result"
                && frame["subtype"] == "success"
                && frame["is_error"] == false
                && frame["num_turns"].as_u64() != Some(0);
            if is_reply && initial.as_deref().is_some_and(|id| answers(&frame, id)) {
                let (tx, rx) = mpsc::channel(1);
                self.emit(AiStreamChunk::NativeSteerReady(tx)).await?;
                steering = Some(rx);
                initial = None;
            }
            let matches_steer = pending.as_ref().is_some_and(|item| answers(&frame, &item.id));
            let attributed_result = waiting_for_reply && kind == "result" && matches_steer;
            if attributed_result && !held_reply.iter().any(has_reply_content) {
                let _ = pending.take().unwrap().request.accepted.try_send(false);
                if frame["subtype"] != "success" || frame["is_error"] != false {
                    return Err("Claude turn failed".into());
                }
                return Ok(turn);
            }
            // Attribution confirms consumption, not success. Replay executed work
            // before the normal result handler propagates a failure.
            if (is_reply || answered || attributed_result) && matches_steer {
                let item = pending.take().unwrap();
                if waiting_for_reply && !reply_open {
                    self.emit(AiStreamChunk::NativeReplyStarted).await?;
                }
                self.emit(AiStreamChunk::NativeSteerAccepted {
                    text: item.request.text,
                    delivery: item.request.accepted,
                }).await?;
                if waiting_for_reply {
                    self.emitted_tool_calls.clear();
                    reply_text_start = turn.text.len();
                    waiting_for_reply = false;
                    held_reply.push_back(frame);
                    replay = std::mem::take(&mut held_reply);
                    continue;
                }
            } else if kind == "result" && matches_steer {
                let _ = pending.take().unwrap().request.accepted.try_send(false);
            }
            if waiting_for_reply {
                // Keep this response off screen until Claude attributes it to our input.
                // Earlier CLIs may attach the UUID only to the result.
                if kind == "result" {
                    held_reply.clear();
                } else if matches!(kind, "stream_event" | "assistant" | "user") {
                    held_reply.push_back(frame);
                }
                continue;
            }
            match kind {
                "error" | "control_response" => {
                    return Err("unexpected Claude error or control response".into());
                }
                "stream_event" => {
                    let event = &frame["event"];
                    if event["type"] == "content_block_start"
                        && event.pointer("/content_block/type").and_then(Value::as_str)
                            == Some("tool_use")
                    {
                        let block = &event["content_block"];
                        let call_id = block["id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("tool")
                            .to_owned();
                        if self.emitted_tool_calls.insert(call_id.clone()) {
                            let name = block["name"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("tool")
                                .to_owned();
                            let arguments_json = block
                                .get("input")
                                .filter(|v| !v.is_null())
                                .map(Value::to_string)
                                .unwrap_or_else(|| "{}".to_owned());
                            self.emit(AiStreamChunk::ToolCall {
                                id: call_id,
                                name,
                                arguments_json,
                            })
                            .await?;
                        }
                        turn.raw.push(frame);
                        continue;
                    }
                    if event["type"] != "content_block_delta" {
                        continue;
                    }
                    let delta = &event["delta"];
                    let chunk = match delta["type"].as_str() {
                        Some("text_delta") => {
                            let text = delta["text"].as_str().ok_or("invalid Claude text")?;
                            if text.is_empty() {
                                continue;
                            }
                            turn.text.push_str(text);
                            AiStreamChunk::TextDelta(text.into())
                        }
                        Some("thinking_delta") => {
                            let text = delta["thinking"]
                                .as_str()
                                .ok_or("invalid Claude reasoning")?;
                            if text.is_empty() {
                                continue;
                            }
                            AiStreamChunk::ReasoningDelta(text.into())
                        }
                        _ => continue,
                    };
                    self.emit(chunk).await?;
                }
                "assistant" | "user" => {
                    if !frame["error"].is_null() {
                        return Err("Claude returned an error".into());
                    }
                    if let Some(blocks) = frame["message"]["content"].as_array() {
                        for block in blocks {
                            match block["type"].as_str() {
                                Some("tool_use") => {
                                    let call_id = block["id"]
                                        .as_str()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or("tool")
                                        .to_owned();
                                    if self.emitted_tool_calls.insert(call_id.clone()) {
                                        let name = block["name"]
                                            .as_str()
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or("tool")
                                            .to_owned();
                                        let input_val = block
                                            .get("input")
                                            .filter(|v| !v.is_null())
                                            .cloned()
                                            .unwrap_or_else(|| json!({}));
                                        if let Some(activity) =
                                            super::activity::claude_tool_activity(
                                                &call_id,
                                                &name,
                                                &input_val,
                                                netcatty_domain::agent_activity::ActivityStatus::Running,
                                            )
                                        {
                                            self.emit(AiStreamChunk::Activity(activity)).await?;
                                        }
                                        self.emit(AiStreamChunk::ToolCall {
                                            id: call_id,
                                            name,
                                            arguments_json: input_val.to_string(),
                                        })
                                        .await?;
                                    }
                                }
                                Some("tool_result") => {
                                    let tool_call_id = block["tool_use_id"]
                                        .as_str()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or("tool")
                                        .to_owned();
                                    let output = match block.get("content") {
                                        Some(Value::String(s)) => s.clone(),
                                        Some(Value::Array(items)) => items
                                            .iter()
                                            .filter_map(|item| item["text"].as_str())
                                            .collect::<Vec<_>>()
                                            .join("\n"),
                                        Some(other) if !other.is_null() => other.to_string(),
                                        _ => String::new(),
                                    };
                                    let is_error = block["is_error"].as_bool().unwrap_or(false);
                                    self.emit(AiStreamChunk::ToolResult {
                                        tool_call_id,
                                        output,
                                        is_error,
                                    })
                                    .await?;
                                }
                                _ => {}
                            }
                        }
                    }
                    continue;
                }
                "result" => {
                    if frame["subtype"] != "success" || frame["is_error"] != false {
                        return Err("Claude turn failed".into());
                    }
                    if turn.text.len() == reply_text_start && self.emitted_tool_calls.is_empty() {
                        return Err("Claude returned an empty response".into());
                    }
                    // The final result covers all tool steps. Do not add partial
                    // assistant usage to it or count cache writes as hits.
                    let usage = &frame["usage"];
                    if let (Some(input), Some(output)) =
                        (usage["input_tokens"].as_u64(), usage["output_tokens"].as_u64())
                    {
                        let read = usage["cache_read_input_tokens"].as_u64();
                        let written = usage["cache_creation_input_tokens"].as_u64();
                        let input_tokens = input.saturating_add(read.unwrap_or_default())
                            .saturating_add(written.unwrap_or_default());
                        self.emit(AiStreamChunk::Usage {
                            turn: netcatty_domain::agent_activity::AgentUsage {
                                input_tokens,
                                output_tokens: output,
                                cached_input_tokens: read,
                                estimated: Some(false),
                                ..Default::default()
                            },
                            // Turn totals are not the context length of the last step.
                            step_input_tokens: 0,
                        }).await?;
                    }
                    turn.raw.push(frame);
                    if pending.is_some() {
                        // The first result can win the race with a native follow-up.
                        // Keep reading this same session until its UUID is answered.
                        waiting_for_reply = true;
                        reply_open = false;
                        continue;
                    }
                    return Ok(turn);
                }
                "system" if frame["subtype"] == "init" => {}
                _ => continue,
            }
            turn.raw.push(frame);
        }
    }
}

fn answers(frame: &Value, id: &str) -> bool {
    frame["user_message_uuid"] == id
        || frame["user_message_uuids"].as_array().is_some_and(|ids| ids.iter().any(|item| item == id))
}

fn has_reply_content(frame: &Value) -> bool {
    let event = &frame["event"];
    if event["type"] == "content_block_delta" && event["delta"]["type"] == "text_delta" {
        return event["delta"]["text"].as_str().is_some_and(|text| !text.is_empty());
    }
    event["content_block"]["type"] == "tool_use"
        || frame["message"]["content"].as_array().is_some_and(|blocks| {
            blocks.iter().any(|block| matches!(block["type"].as_str(), Some("tool_use" | "tool_result")))
        })
}
