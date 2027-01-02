use super::{process::Process, ExternalAgentKind, ExternalAgentTurn, ExternalSteerRequest};
use crate::types::{AiPermissionMode, AiStreamChunk};
use async_channel::Sender;
use netcatty_domain::agent_activity::AgentUsage;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;
use tokio::time::{timeout, timeout_at, Instant};
use tokio_util::sync::CancellationToken;

mod questions;

pub(super) fn structured_questions(params: &Value) -> Option<Vec<crate::ElicitationField>> {
    questions::structured_questions(params)
}


#[cfg(all(test, unix))]
mod tests;
#[cfg(test)]
mod steering_tests;

const CANCELLED: &str = "external agent cancelled";
const LINE_LIMIT: usize = 64 * 1024 * 1024;
const TURN_LIMIT: usize = 128 * 1024 * 1024;

pub struct AcpRequest<'a> {
    pub cursor_api_key: Option<&'a str>,
    pub allow_native_questions: bool,
    pub command: &'a str,
    pub args: &'a [&'a str],
    pub cwd: &'a Path,
    pub prompt: &'a str,
    pub permission_mode: AiPermissionMode,
    pub mcp_servers: Vec<Value>,
    pub session_id: Option<&'a str>,
}

/// Build the ACP `session/new` `mcpServers` array for Netcatty's live
/// Streamable HTTP loopback MCP server.
pub fn build_acp_mcp_servers(url: &str, bearer_token: &str) -> Vec<Value> {
    vec![json!({
        "type": "http",
        "name": "netcatty",
        "url": url,
        "headers": [
            { "name": "Authorization", "value": format!("Bearer {bearer_token}") }
        ]
    })]
}

fn pick_permission_option_id(options: Option<&Value>, approved: bool) -> Option<String> {
    let items = options?.as_array()?;
    let preferred_kinds: &[&str] = if approved {
        &["allow_once", "allow_always"]
    } else {
        &["reject_once", "reject_always"]
    };
    for kind in preferred_kinds {
        if let Some(id) = items.iter().find_map(|entry| {
            if entry["kind"].as_str() == Some(*kind) {
                entry["optionId"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
            } else {
                None
            }
        }) {
            return Some(id);
        }
    }
    None
}

pub async fn run_acp_turn(
    request: AcpRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
) -> Result<ExternalAgentTurn, String> {
    let result =
        run_managed_acp_turn(ExternalAgentKind::Acp, request, cancel, events, None, None).await;
    if let Some(tx) = events {
        let event = match &result {
            Ok(_) => AiStreamChunk::Done,
            Err(e) if e == CANCELLED => return result,
            Err(e) => AiStreamChunk::Error(e.clone()),
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(CANCELLED.into()),
            _ = tx.send(event) => {}
        }
    }
    result
}

/// A fallback seed is already privacy-protected by the caller. Send it only
/// if a requested native session could not be restored.
pub async fn run_managed_acp_turn(
    kind: ExternalAgentKind,
    request: AcpRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    fallback_history: Option<&str>,
) -> Result<ExternalAgentTurn, String> {
    run_configured_acp_turn(kind, request, None, cancel, events, on_thread, fallback_history, false).await
}

mod codebuddy;
pub use codebuddy::CodebuddyOptions;

pub async fn run_configured_acp_turn(
    kind: ExternalAgentKind,
    mut request: AcpRequest<'_>,
    codebuddy: Option<&CodebuddyOptions>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    fallback_history: Option<&str>,
    allow_steering: bool,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() {
        return Err(CANCELLED.into());
    }
    let cwd = std::path::absolute(request.cwd).map_err(|e| e.to_string())?;
    let extra = match (kind, request.cursor_api_key) {
        (ExternalAgentKind::Cursor, Some(key)) => {
            vec![("CURSOR_API_KEY".to_owned(), key.to_owned())]
        }
        _ => vec![],
    };
    let (command, extra) = match (kind, codebuddy) {
        (ExternalAgentKind::CodeBuddy, Some(options)) => options.bound_env(request.command, request.args)?,
        (_, Some(_)) => return Err("CodeBuddy profile supplied for another agent".into()),
        (_, None) => (request.command, extra.as_slice()),
    };
    let mut child = if kind == ExternalAgentKind::CodeBuddy {
        // ACP only asks for approval on some commands. Restrict the tools at
        // launch, including when no terminal bridge is available.
        let mut args = request.args.to_vec();
        let tools = if request.allow_native_questions {
            "WaitForMcpServers,AskUserQuestion"
        } else {
            "WaitForMcpServers"
        };
        args.extend(["--strict-mcp-config", "--tools", tools]);
        let mut env = extra.to_vec();
        env.push(("CODEBUDDY_DEFER_TOOL_LOADING".into(), "false".into()));
        request.mcp_servers = crate::external_mcp_loopback::skills::turn_endpoint()
            .map(|(url, token)| build_acp_mcp_servers(&url, &token))
            .unwrap_or_default();
        Process::spawn_with_env(command, &args, &cwd, &env)?
    } else {
        Process::spawn_with_env(command, request.args, &cwd, extra)?
    };
    let mut rpc = Client {
        input: child.0.stdin.take().ok_or("ACP stdin unavailable")?,
        output: BufReader::new(child.0.stdout.take().ok_or("ACP stdout unavailable")?),
        events,
        cancel,
        permission_mode: request.permission_mode,
        observer_denied: false,
        questions: questions::Support::new(kind, request.allow_native_questions, events.is_some()),
        session: None,
        text_message_id: None,
        started: HashSet::new(),
        turn: ExternalAgentTurn {
            text: String::new(),
            raw: Vec::new(),
        },
        remaining: TURN_LIMIT,
    };
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(CANCELLED.to_owned()),
        _ = async {
            match events {
                Some(tx) => tx.closed().await,
                None => std::future::pending().await,
            }
        } => Err(CANCELLED.to_owned()),
        result = rpc.prompt(&cwd, &request, kind, on_thread, fallback_history, allow_steering) => result,
    };
    let cancelled = matches!(
        result.as_ref().err().map(String::as_str),
        Some(CANCELLED | super::OBSERVER_DENIED_CANCELLED)
    );
    if cancelled && (cancel.is_cancelled() || events.is_some_and(Sender::is_closed)) {
        if let Some(session) = rpc.session.take() {
            let message =
                json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}});
            let _ = timeout(Duration::from_millis(200), rpc.write(message)).await;
        }
    }
    drop(rpc.input);
    drop(rpc.output);
    child.stop(cancelled).await;
    result?;
    Ok(rpc.turn)
}

struct Client<'a> {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    events: Option<&'a Sender<AiStreamChunk>>,
    cancel: &'a CancellationToken,
    permission_mode: AiPermissionMode,
    observer_denied: bool,
    questions: questions::Support,
    session: Option<String>,
    text_message_id: Option<String>,
    started: HashSet<String>,
    turn: ExternalAgentTurn,
    remaining: usize,
}

fn session_id(value: &Value) -> Option<&str> {
    value["sessionId"]
        .as_str()
        .or_else(|| value["session_id"].as_str())
        .filter(|s| !s.trim().is_empty())
}

fn resume_methods(kind: ExternalAgentKind, caps: &Value) -> Vec<&'static str> {
    let resume = caps
        .get("sessionCapabilities")
        .or_else(|| caps.get("session_capabilities"))
        .and_then(|v| v.get("resume"));
    let load = caps.get("loadSession").or_else(|| caps.get("load_session"));
    let unknown = resume.is_none() && load.is_none();
    let can_resume = resume.is_some_and(|v| v == true || v.is_object());
    let can_load = load.is_some_and(|v| v == true);
    let mut methods = Vec::new();
    // Grok versions sometimes omit both capability flags. Antigravity
    // supports only one advertised method per turn.
    if can_resume || (kind == ExternalAgentKind::Grok && unknown) {
        methods.push("session/resume");
    }
    if kind == ExternalAgentKind::Agy && !methods.is_empty() {
        return methods;
    }
    if can_load || (unknown && kind != ExternalAgentKind::Agy) {
        methods.push("session/load");
    }
    methods
}

impl Client<'_> {
    async fn prompt(
        &mut self,
        cwd: &Path,
        request: &AcpRequest<'_>,
        kind: ExternalAgentKind,
        on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
        fallback_history: Option<&str>,
        allow_steering: bool,
    ) -> Result<(), String> {
        let init = self
            .request(
                1,
                "initialize",
                json!({
                    "protocolVersion":1, "clientCapabilities":self.questions.capabilities(),
                    "clientInfo":{"name":"netcatty","version":"1.0.0"}
                }),
            )
            .await?;
        if init["protocolVersion"] != 1 {
            return Err("unsupported ACP protocol version".into());
        }
        let steerable = allow_steering
            && kind == ExternalAgentKind::OpenCode
            && init["_meta"]["steering"]["supported"] == true;
        let cwd_str = cwd.to_str().ok_or("invalid ACP working directory")?;
        let existing = request.session_id.filter(|s| !s.trim().is_empty());
        let mut restored = None;
        let mut next = 2;
        if let Some(existing) = existing {
            for method in resume_methods(kind, &init["agentCapabilities"]) {
                crate::ai_model_privacy::external::check_handoff().await?;
                let reply = self
                    .request_optional(
                        next,
                        method,
                        json!({
                            "sessionId": existing, "cwd": cwd_str, "mcpServers": request.mcp_servers
                        }),
                    )
                    .await;
                next += 10;
                if let Some(value) = reply? {
                    restored = Some(session_id(&value).unwrap_or(existing).to_owned());
                    break;
                }
            }
        }
        let fallback = existing.is_some() && restored.is_none();
        let id = match restored {
            Some(id) => id,
            None => {
                crate::ai_model_privacy::external::check_handoff().await?;
                let created = self
                    .request(
                        next,
                        "session/new",
                        json!({
                            "cwd":cwd_str, "mcpServers":request.mcp_servers
                        }),
                    )
                    .await?;
                session_id(&created)
                    .ok_or("ACP session/new did not return a sessionId")?
                    .to_owned()
            }
        };
        self.session = Some(id.clone());
        crate::ai_model_privacy::external::check_handoff().await?;
        if let Some(publish) = on_thread {
            publish(&id);
        }
        let seeded;
        let prompt = if let Some(history) = fallback_history.filter(|h| fallback && !h.is_empty()) {
            seeded = format!("{history}\n\n{}", request.prompt);
            &seeded
        } else {
            request.prompt
        };
        let result = self
            .exchange(
                3,
                "session/prompt",
                json!({
                    "sessionId":id, "prompt":[{"type":"text","text":prompt}]
                }),
                steerable,
            )
            .await?
            .ok_or("ACP session/prompt rejected")?;
        match result["stopReason"].as_str() {
            Some("end_turn" | "max_tokens" | "max_turn_requests" | "refusal") => {}
            Some("cancelled") if self.observer_denied => {
                return Err(super::OBSERVER_DENIED_CANCELLED.into());
            }
            Some("cancelled") => return Err(CANCELLED.into()),
            _ => return Err("invalid ACP prompt stop reason".into()),
        }
        let usage = &result["usage"];
        let tokens = |camel: &str, snake: &str| {
            usage[camel]
                .as_u64()
                .or_else(|| usage[snake].as_u64())
        };
        let input_tokens = tokens("inputTokens", "input_tokens").unwrap_or_default();
        let output_tokens = tokens("outputTokens", "output_tokens").unwrap_or_default();
        if input_tokens > 0 || output_tokens > 0 {
            self.emit(AiStreamChunk::Usage {
                turn: AgentUsage {
                    input_tokens,
                    output_tokens,
                    cached_input_tokens: tokens("cachedReadTokens", "cached_read_tokens")
                        .or_else(|| tokens("cachedInputTokens", "cached_input_tokens")),
                    reasoning_tokens: tokens("thoughtTokens", "thought_tokens")
                        .or_else(|| tokens("reasoningTokens", "reasoning_tokens")),
                    total_tokens: tokens("totalTokens", "total_tokens"),
                    estimated: Some(false),
                },
                step_input_tokens: input_tokens,
            })
            .await?;
        }
        Ok(())
    }

    async fn emit(&self, chunk: AiStreamChunk) -> Result<(), String> {
        if let Some(tx) = self.events {
            tx.send(chunk).await.map_err(|_| CANCELLED)?;
        }
        Ok(())
    }

    async fn write(&mut self, message: Value) -> Result<(), String> {
        let mut line = serde_json::to_vec(&message).map_err(|e| e.to_string())?;
        if line.len() > LINE_LIMIT {
            return Err("ACP request exceeds line limit".into());
        }
        line.push(b'\n');
        timeout(Duration::from_secs(10), self.input.write_all(&line))
            .await
            .map_err(|_| "ACP write timed out")?
            .map_err(|e| format!("ACP write failed: {e}"))
    }

    async fn read(&mut self, line: &mut Vec<u8>) -> Result<Value, String> {
        let n = (&mut self.output)
            .take((LINE_LIMIT + 1 - line.len()) as u64)
            .read_until(b'\n', line)
            .await
            .map_err(|e| format!("ACP read failed: {e}"))?;
        if n == 0 {
            return Err("ACP agent exited before replying".into());
        }
        if line.len() > LINE_LIMIT || line.len() > self.remaining {
            return Err("ACP output limit exceeded".into());
        }
        self.remaining -= line.len();
        let message: Value = serde_json::from_slice(line).map_err(|_| "invalid ACP JSON")?;
        if message["jsonrpc"] != "2.0" {
            return Err("invalid ACP JSON-RPC envelope".into());
        }
        Ok(message)
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        self.request_optional(id, method, params)
            .await?
            .ok_or_else(|| format!("ACP {method} rejected"))
    }

    // Only a well-formed remote resume/load rejection permits fallback.
    // Never retry after malformed output, timeout or a broken transport.
    async fn request_optional(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
    ) -> Result<Option<Value>, String> {
        self.exchange(id, method, params, false).await
    }

    async fn exchange(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
        steerable: bool,
    ) -> Result<Option<Value>, String> {
        self.write(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await?;
        let mut steering = if steerable && self.events.is_some() {
            let (tx, rx) = mpsc::channel(1);
            self.emit(AiStreamChunk::NativeSteerReady(tx)).await?;
            Some(rx)
        } else {
            None
        };
        let mut next_steer_id = id + 1;
        let mut sent_steer = None;
        let mut completed_prompt = None;
        let mut pending: Option<questions::Pending> = None;
        let mut grok_ids = std::collections::HashSet::new();
        // read_until is cancellation-safe if the partially read buffer survives select!.
        let mut line = Vec::new();
        loop {
            let message = if let Some(form) = pending.as_ref() {
                tokio::select! {
                    result = self.read(&mut line) => result?,
                    _ = form.expired() => {
                        form.withdraw(self).await?;
                        self.write(form.response((crate::ElicitationAction::Cancel,None)).await?).await?;
                        pending=None;
                        continue;
                    }
                    answer = form.answer() => {
                        self.write(form.response(answer).await?).await?;
                        pending = None;
                        continue;
                    }
                }
            } else {
                let deadline = completed_prompt
                    .as_ref()
                    .map(|(_, deadline)| *deadline)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(120));
                tokio::select! {
                    biased;
                    result = timeout_at(deadline, self.read(&mut line)) => {
                        match result {
                            Ok(Ok(frame)) => frame,
                            _ if completed_prompt.is_some() => return Ok(completed_prompt.map(|(result, _)| result)),
                            Ok(Err(error)) => return Err(error),
                            Err(_) => return Err(format!("ACP {method} timed out")),
                        }
                    }
                    request = async { steering.as_mut().unwrap().recv().await },
                        if steering.is_some() && sent_steer.is_none() =>
                    {
                        if let Some(request) = request {
                            sent_steer = self.send_steer(next_steer_id, request).await?;
                            next_steer_id += 1;
                        } else {
                            steering = None;
                        }
                        continue;
                    }
                }
            };
            line.clear();
            if let Some(incoming) = message["method"].as_str() {
                if incoming == "elicitation/complete" && message.get("id").is_none() {
                    if pending.as_ref().is_some_and(|form| {
                        form.complete(&message["params"], self.session.as_deref())
                    }) {
                        if let Some(form) = pending.take() {
                            form.withdraw(self).await?;
                            self.write(
                                form.response((crate::ElicitationAction::Cancel, None))
                                    .await?,
                            )
                            .await?;
                        }
                    }
                    continue;
                }
                if let Some(request_id) = message.get("id") {
                    if matches!(incoming, "_x.ai/ask_user_question" | "_x.ai/exit_plan_mode") {
                        if !request_id.is_string() && !request_id.is_number() {
                            continue;
                        }
                        if grok_ids.len() >= 1024
                            || request_id.as_str().is_some_and(|id| id.len() > 512)
                        {
                            return Err("Invalid ACP question request ID or count".into());
                        }
                        if !grok_ids.insert(request_id.clone()) {
                            continue;
                        }
                    }
                    if incoming == "_x.ai/exit_plan_mode" {
                        let approved = self
                            .grok_plan(
                                method == "session/prompt" && pending.is_none(),
                                &message["params"],
                            )
                            .await;
                        let outcome = if approved { "approved" } else { "cancelled" };
                        self.write(
                            json!({"jsonrpc":"2.0","id":request_id,"result":{"outcome":outcome}}),
                        )
                        .await?;
                        continue;
                    }
                    if matches!(
                        incoming,
                        "_codebuddy.ai/question" | "elicitation/create" | "_x.ai/ask_user_question"
                    ) {
                        self.begin_question(&mut pending, method == "session/prompt", &message)
                            .await?;
                        continue;
                    }
                    let reply = if matches!(
                        incoming,
                        "session/request_permission" | "request_permission"
                    ) {
                        let req_params = &message["params"];
                        let current = method == "session/prompt"
                            && req_params["sessionId"].as_str() == self.session.as_deref();
                        let approved = current
                            && match self.permission_mode {
                                AiPermissionMode::Auto => true,
                                AiPermissionMode::Observer => {
                                    self.observer_denied |= completed_prompt.is_none();
                                    false
                                }
                                AiPermissionMode::Confirm => {
                                    if let Some(tx) = self.events {
                                        let tool_call = &req_params["toolCall"];
                                        let tool_call_id = tool_call["toolCallId"]
                                            .as_str()
                                            .filter(|s| !s.trim().is_empty())
                                            .map(str::to_owned)
                                            .unwrap_or_else(|| match request_id {
                                                Value::String(s) => format!("acp-perm-{s}"),
                                                other => format!("acp-perm-{other}"),
                                            });
                                        let tool_name = tool_call["title"]
                                            .as_str()
                                            .filter(|s| !s.trim().is_empty())
                                            .unwrap_or("acp.permission")
                                            .to_owned();
                                        let arguments_json = tool_call
                                            .get("rawInput")
                                            .filter(|v| !v.is_null())
                                            .unwrap_or(req_params)
                                            .to_string();
                                        let (resp_tx, resp_rx) = async_channel::bounded::<bool>(1);
                                        let _ = tx
                                            .send(AiStreamChunk::ToolApprovalRequired {
                                                tool_call_id,
                                                tool_name,
                                                arguments_json,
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
                        if let Some(option_id) =
                            pick_permission_option_id(req_params.get("options"), approved)
                        {
                            json!({"jsonrpc":"2.0","id":request_id,"result":{"outcome":{"outcome":"selected","optionId":option_id}}})
                        } else {
                            json!({"jsonrpc":"2.0","id":request_id,"result":{"outcome":{"outcome":"cancelled"}}})
                        }
                    } else {
                        json!({"jsonrpc":"2.0","id":request_id,"error":{"code":-32601,"message":"Method not supported"}})
                    };
                    self.write(reply).await?;
                } else if matches!(incoming, "session/update" | "x.ai/session/update")
                    && method == "session/prompt"
                    && message["params"]["sessionId"].as_str() == self.session.as_deref()
                {
                    self.update(&message["params"]["update"]).await?;
                    self.turn.raw.push(message);
                }
                continue;
            }
            if sent_steer.as_ref().is_some_and(|(sent_id, _)| message["id"] == *sent_id) {
                let (_, request) = sent_steer.take().unwrap();
                if message.get("error").is_none() && message["result"]["outcome"] == "injected" {
                    self.emit(AiStreamChunk::NativeSteerAccepted {
                        text: request.text,
                        delivery: request.accepted,
                    }).await?;
                } else {
                    let _ = request.accepted.try_send(false);
                }
                if let Some((result, _)) = completed_prompt {
                    return Ok(Some(result));
                }
                continue;
            }
            if let Some(form) = pending.take() {
                form.withdraw(self).await?;
            }
            if message["id"] != id {
                return Err(format!("unexpected ACP response id for {method}"));
            }
            if let Some(error) = message.get("error") {
                if matches!(method, "session/resume" | "session/load")
                    && error["code"].is_i64()
                    && message.get("result").is_none()
                {
                    return Ok(None);
                }
                let code = error["code"].as_i64().unwrap_or(-32603);
                return Err(format!("ACP {method} failed ({code})"));
            }
            if !message["result"].is_object() {
                return Err(format!("invalid ACP result for {method}"));
            }
            let result = message["result"].clone();
            self.turn.raw.push(message);
            if sent_steer.is_some() {
                // The steer response can arrive after the prompt response.
                // Close the composer channel but let the outstanding RPC settle.
                steering = None;
                completed_prompt = Some((result, Instant::now() + Duration::from_secs(3)));
                continue;
            }
            return Ok(Some(result));
        }
    }

    async fn send_steer(
        &mut self,
        id: u64,
        request: ExternalSteerRequest,
    ) -> Result<Option<(u64, ExternalSteerRequest)>, String> {
        let Ok(text) = crate::ai_model_privacy::external::protect_answer(json!(request.text)).await else {
            let _ = request.accepted.try_send(false);
            return Ok(None);
        };
        self.write(json!({
            "jsonrpc":"2.0", "id":id, "method":"_session/steering",
            "params":{"sessionId":self.session,"prompt":[{"type":"text","text":text}]}
        })).await?;
        Ok(Some((id, request)))
    }

    async fn update(&mut self, update: &Value) -> Result<(), String> {
        match update["sessionUpdate"].as_str() {
            Some(kind @ ("agent_message_chunk" | "agent_thought_chunk")) => {
                let Some(text) = update["content"]["text"].as_str().filter(|s| !s.is_empty())
                else {
                    return Ok(());
                };
                if kind == "agent_message_chunk" {
                    // OpenCode can stream multiple Markdown replies before one prompt settles.
                    if let Some(id) = update["messageId"].as_str().filter(|id| {
                        !id.is_empty() && self.text_message_id.as_deref() != Some(*id)
                    }) {
                        if self.text_message_id.is_some() {
                            self.turn.text.push_str("\n\n");
                            self.emit(AiStreamChunk::TextDelta("\n\n".into())).await?;
                        }
                        self.text_message_id = Some(id.to_owned());
                    }
                    self.turn.text.push_str(text);
                    self.emit(AiStreamChunk::TextDelta(text.into())).await?;
                } else {
                    self.emit(AiStreamChunk::ReasoningDelta(text.into()))
                        .await?;
                }
            }
            Some(kind @ ("tool_call" | "tool_call_update")) => {
                let Some(id) = update["toolCallId"].as_str().filter(|s| !s.is_empty()) else {
                    return Ok(());
                };
                let title = update["title"].as_str();
                if (kind == "tool_call" || title.is_some()) && self.started.insert(id.into()) {
                    self.emit(AiStreamChunk::ToolCall {
                        id: id.into(),
                        name: title.unwrap_or("tool").into(),
                        arguments_json: update.get("rawInput").unwrap_or(&json!({})).to_string(),
                    })
                    .await?;
                }
                if let Some(status @ ("completed" | "failed" | "cancelled")) =
                    update["status"].as_str()
                {
                    let output = match update.get("rawOutput").filter(|v| !v.is_null()) {
                        Some(Value::String(s)) => s.clone(),
                        Some(v) => v.to_string(),
                        None => update["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| {
                                v["content"]["text"].as_str().or_else(|| v["text"].as_str())
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    };
                    self.emit(AiStreamChunk::ToolResult {
                        tool_call_id: id.into(),
                        output,
                        is_error: status != "completed",
                    })
                    .await?;
                }
            }
            Some("plan") => {
                if let Some(activity) = super::activity::acp_plan_activity(update) {
                    self.emit(AiStreamChunk::Activity(activity)).await?;
                }
            }
            Some("error") => return Err("ACP session update failed".into()),
            _ => {}
        }
        Ok(())
    }
}
