use super::{process::Process, ExternalAgentKind, ExternalAgentTurn, ExternalSteerRequest};
use crate::types::{AiPermissionMode, AiStreamChunk, CodexUserInputOption, CodexUserInputQuestion};
use async_channel::Sender;
use netcatty_domain::agent_activity::AgentUsage;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

mod sdk;
#[cfg(all(test, unix))]
mod tests;
pub use sdk::probe_codex_app_server;

const CANCELLED: &str = "external agent cancelled";
const LINE_LIMIT: usize = 64 * 1024 * 1024;
const TURN_LIMIT: usize = 128 * 1024 * 1024;

struct PendingSteer {
    id: u64,
    request: ExternalSteerRequest,
}

pub struct CodexRequest<'a> {
    pub command: &'a str,
    pub cwd: &'a Path,
    pub prompt: &'a str,
    pub allow_native_questions: bool,
    pub permission_mode: AiPermissionMode,
    pub model: Option<&'a str>,
    pub thread_id: Option<&'a str>,
    pub system_context: Option<&'a str>,
    pub mcp_servers: Option<Value>,
}

/// Build the Codex App Server `config.mcp_servers` object for Netcatty's
/// live Streamable HTTP loopback MCP server.
pub fn build_codex_mcp_servers(url: &str, bearer_token: &str) -> Value {
    json!({
        "netcatty": {
            "url": url,
            "http_headers": {
                "Authorization": format!("Bearer {bearer_token}")
            }
        }
    })
}

pub(crate) fn codex_permission_wire(mode: AiPermissionMode) -> (&'static str, &'static str, Value) {
    match mode {
        AiPermissionMode::Observer => (
            "read-only",
            "never",
            json!({"type": "readOnly", "networkAccess": false}),
        ),
        AiPermissionMode::Confirm => (
            "read-only",
            "on-request",
            json!({"type": "readOnly", "networkAccess": false}),
        ),
        AiPermissionMode::Auto => (
            "danger-full-access",
            "never",
            json!({"type": "dangerFullAccess"}),
        ),
    }
}

pub async fn run_codex_turn(
    request: CodexRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
) -> Result<ExternalAgentTurn, String> {
    let result = run(request, cancel, events, None, None).await;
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

/// Publish the thread only to the local session store. It must never be
/// included in the streamed transcript or synchronized message metadata.
pub async fn run_managed_codex_turn(
    kind: ExternalAgentKind,
    request: CodexRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    match kind {
        ExternalAgentKind::CodexSdk => sdk::run(request, cancel, events, on_thread).await,
        ExternalAgentKind::CodexAppServer => run(request, cancel, events, on_thread, None).await,
        _ => Err("not a Codex runtime".into()),
    }
}

pub async fn run_steerable_codex_turn(
    request: CodexRequest<'_>,
    cancel: &CancellationToken,
    events: &Sender<AiStreamChunk>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    steering: mpsc::Receiver<ExternalSteerRequest>,
) -> Result<ExternalAgentTurn, String> {
    run(request, cancel, Some(events), on_thread, Some(steering)).await
}

async fn run(
    request: CodexRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    steering: Option<mpsc::Receiver<ExternalSteerRequest>>,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    let cwd = std::path::absolute(request.cwd).map_err(|e| e.to_string())?;
    let (program, args) = ExternalAgentKind::CodexAppServer.argv(request.command);
    let mut child = Process::spawn(&program, &args, &cwd)?;
    let mut client = Client {
        input: child.0.stdin.take().ok_or("Codex stdin unavailable")?,
        output: BufReader::new(child.0.stdout.take().ok_or("Codex stdout unavailable")?),
        remaining: TURN_LIMIT,
        partial: Vec::new(),
        thread: String::new(),
        turn: String::new(),
        starting: false,
        queued: VecDeque::new(),
        streamed: HashMap::new(),
        result: ExternalAgentTurn {
            text: String::new(),
            raw: vec![],
        },
        events,
        cancel,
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
        result = client.prompt(&cwd, &request, on_thread, steering) => result,
    };
    if result.as_ref().err().is_some_and(|e| e == CANCELLED)
        && (client.starting || !client.turn.is_empty())
    {
        let _ = timeout(Duration::from_secs(5), client.interrupt()).await;
    }
    drop(client.input);
    drop(client.output);
    child.stop(false).await;
    result?;
    Ok(client.result)
}

/// Ask the configured native Codex runtime for its visible model catalog. This
/// control-only process never creates a thread or starts a turn, and is always
/// reaped. A local model_catalog_json is only trusted by the picker if the
/// actual runtime confirms it rather than returning built-in fallback models.
pub async fn probe_codex_models(command: &str, cwd: &Path) -> Option<Vec<String>> {
    let (program, args) = ExternalAgentKind::CodexAppServer.argv(command);
    let mut child = Process::spawn(&program, &args, cwd).ok()?;
    let cancel = CancellationToken::new();
    let mut client = Client {
        input: child.0.stdin.take()?,
        output: BufReader::new(child.0.stdout.take()?),
        remaining: 4 * 1024 * 1024,
        partial: Vec::new(),
        thread: String::new(),
        turn: String::new(),
        starting: false,
        queued: VecDeque::new(),
        streamed: HashMap::new(),
        result: ExternalAgentTurn { text: String::new(), raw: vec![] },
        events: None,
        cancel: &cancel,
    };
    let discover = async {
        client.write(json!({"id":1,"method":"initialize","params":{
            "clientInfo":{"name":"netcatty","title":"Netcatty","version":"0.0.0"},
            "capabilities":{"experimentalApi":true,"requestAttestation":false}
        }})).await.ok()?;
        client.response(1,"initialize").await.ok()?;
        client.write(json!({"method":"initialized","params":{}})).await.ok()?;
        let mut cursor = Value::Null;
        let mut models = Vec::new();
        for id in 2..10 {
            client.write(json!({"id":id,"method":"model/list","params":{
                "cursor":cursor,"limit":100,"includeHidden":false
            }})).await.ok()?;
            let page = client.response(id,"model/list").await.ok()?;
            for row in page.get("data")?.as_array()? {
                if row.get("hidden").and_then(Value::as_bool).unwrap_or(false) { continue; }
                let model = row.get("model").or_else(||row.get("id"))?.as_str()?.trim();
                if model.is_empty() { return None; }
                if !models.iter().any(|m| m == model) { models.push(model.to_owned()); }
            }
            let next = page.get("nextCursor").filter(|value| !value.is_null());
            match next {
                None => return Some(models),
                Some(next) if next.as_str().is_some_and(|s| !s.is_empty()) && *next != cursor => cursor = next.clone(),
                _ => return None,
            }
        }
        None
    };
    let result = timeout(Duration::from_secs(8), discover).await.ok().flatten();
    drop(client.input);
    drop(client.output);
    child.stop(false).await;
    result
}

struct Client<'a> {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    remaining: usize,
    partial: Vec<u8>,
    thread: String,
    turn: String,
    starting: bool,
    queued: VecDeque<Value>,
    streamed: HashMap<(bool, String), String>,
    result: ExternalAgentTurn,
    events: Option<&'a Sender<AiStreamChunk>>,
    cancel: &'a CancellationToken,
}

fn parse_user_input_questions(params: &Value) -> Vec<CodexUserInputQuestion> {
    let Some(items) = params["questions"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .enumerate()
        .filter_map(|(idx, q)| {
            let question = q["question"].as_str()?.trim();
            if question.is_empty() {
                return None;
            }
            let id = q["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("q-{idx}"));
            let header = q["header"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let options = q["options"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|o| {
                            let label = o["label"].as_str()?.trim();
                            if label.is_empty() {
                                return None;
                            }
                            let description = o["description"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);
                            Some(CodexUserInputOption {
                                label: label.to_owned(),
                                description,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(CodexUserInputQuestion {
                id,
                header,
                question: question.to_owned(),
                options,
                is_other: q["isOther"].as_bool().unwrap_or(false),
                is_secret: q["isSecret"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

fn reject(method: &str, id: &Value) -> Value {
    let result = match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            json!({"decision":"decline"})
        }
        "item/permissions/requestApproval" => json!({"permissions":{},"scope":"turn"}),
        "item/tool/requestUserInput" => json!({"answers":{}}),
        _ => {
            return json!({"id":id,"error":{"code":-32601,"message":format!("Unsupported Codex App Server request: {method}")}})
        }
    };
    json!({"id":id,"result":result})
}

fn identifier(value: &Value) -> Result<String, String> {
    value["id"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "missing Codex thread or turn id".into())
}

impl Client<'_> {
    async fn write(&mut self, value: Value) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        if bytes.len() > LINE_LIMIT {
            return Err("Codex request too large".into());
        }
        bytes.push(b'\n');
        timeout(Duration::from_secs(10), self.input.write_all(&bytes))
            .await
            .map_err(|_| "Codex write timed out")?
            .map_err(|e| format!("Codex write failed: {e}"))
    }

    async fn read_envelope(&mut self) -> Result<Value, String> {
        loop {
            let n = (&mut self.output)
                .take((LINE_LIMIT + 1 - self.partial.len()) as u64)
                .read_until(b'\n', &mut self.partial)
                .await
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("Codex App Server exited before turn completion".into());
            }
            if self.partial.len() > LINE_LIMIT {
                return Err(format!(
                    "Codex App Server message exceeded {LINE_LIMIT} bytes. Start a new chat or fork from an earlier message to continue."
                ));
            }
            if self.partial.len() > self.remaining {
                return Err("Codex output limit exceeded".into());
            }
            self.remaining -= self.partial.len();
            let bytes = std::mem::take(&mut self.partial);
            if bytes.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let message: Value =
                serde_json::from_slice(&bytes).map_err(|_| "invalid Codex JSON")?;
            if !message.is_object() {
                return Err("invalid Codex envelope".into());
            }
            return Ok(message);
        }
    }

    async fn read(&mut self) -> Result<Value, String> {
        loop {
            let message = self.read_envelope().await?;
            if !self.handle_server_request(&message).await? {
                return Ok(message);
            }
        }
    }

    async fn handle_server_request(&mut self, message: &Value) -> Result<bool, String> {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return Ok(false);
        };
        if method == "item/tool/requestUserInput" {
            // Client requests are handled before the notification filter below.
            // Never bind a foreign question to the current chat's privacy map.
            if self.thread.is_empty() || self.turn.is_empty() || !self.owns(message) {
                self.write(reject(method, id)).await?;
                return Ok(true);
            }
            let questions = parse_user_input_questions(&message["params"]);
            if !questions.is_empty() {
                if let Some(tx) = self.events {
                    use crate::ai_model_privacy::external;
                    let secret_fields: Vec<_> = questions
                        .iter()
                        .filter(|q| {
                            q.is_secret
                                || (q.options.is_empty()
                                    && (external::credential(&q.question)
                                        || q.header
                                            .as_deref()
                                            .is_some_and(external::credential)))
                        })
                        .map(|q| q.id.clone())
                        .collect();
                    let auto_resolution_ms = message["params"]["autoResolutionMs"].as_u64();
                    let interaction_id = match id {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    let (resp_tx, resp_rx) = async_channel::bounded(1);
                    let _ = tx
                        .send(AiStreamChunk::CodexUserInputRequired {
                            interaction_id: interaction_id.clone(),
                            questions,
                            auto_resolution_ms,
                            respond: resp_tx,
                        })
                        .await;
                    let answers_map: HashMap<String, Vec<String>> = if let Some(ms) =
                        auto_resolution_ms
                    {
                        tokio::select! {
                            biased;
                            _ = self.cancel.cancelled() => HashMap::new(),
                            res = resp_rx.recv() => res.unwrap_or_default(),
                            _ = tokio::time::sleep(Duration::from_millis(ms)) => {
                                let _ = tx.send(AiStreamChunk::CodexUserInputExpired(interaction_id)).await;
                                HashMap::new()
                            }
                        }
                    } else {
                        tokio::select! {
                            biased;
                            _ = self.cancel.cancelled() => HashMap::new(),
                            res = resp_rx.recv() => res.unwrap_or_default(),
                        }
                    };
                    let mut answers_obj = serde_json::Map::new();
                    for (q_id, vals) in answers_map {
                        answers_obj.insert(q_id, json!({ "answers": vals }));
                    }
                    let answers_obj = external::protect_fields(
                        Value::Object(answers_obj),
                        &secret_fields,
                    )
                    .await?;
                    self.write(json!({ "id": id, "result": { "answers": answers_obj } }))
                        .await?;
                    return Ok(true);
                }
            }
        }
        if matches!(
            method,
            "item/commandExecution/requestApproval"
                | "item/fileChange/requestApproval"
                | "item/permissions/requestApproval"
        ) {
            if let Some(tx) = self.events {
                let tool_name = match method {
                    "item/commandExecution/requestApproval" => "codex.command",
                    "item/fileChange/requestApproval" => "codex.file_change",
                    "item/permissions/requestApproval" => "codex.permissions",
                    _ => method,
                };
                let params = &message["params"];
                let tool_call_id = match id {
                    Value::String(s) if !s.trim().is_empty() => {
                        format!("codex-approval-{s}")
                    }
                    other => format!("codex-approval-{other}"),
                };
                let (resp_tx, resp_rx) = async_channel::bounded::<bool>(1);
                let _ = tx
                    .send(AiStreamChunk::ToolApprovalRequired {
                        tool_call_id,
                        tool_name: tool_name.to_owned(),
                        arguments_json: params.to_string(),
                        respond: resp_tx,
                    })
                    .await;
                let approved = tokio::select! {
                    biased;
                    _ = self.cancel.cancelled() => false,
                    res = resp_rx.recv() => res.unwrap_or(false),
                };
                let reply = if approved {
                    let result = match method {
                        "item/permissions/requestApproval" => json!({
                            "permissions": params
                                .get("permissions")
                                .cloned()
                                .unwrap_or_else(|| json!({})),
                            "scope": "turn"
                        }),
                        _ => json!({"decision": "accept"}),
                    };
                    json!({"id": id, "result": result})
                } else {
                    reject(method, id)
                };
                self.write(reply).await?;
                return Ok(true);
            }
        }
        self.write(reject(method, id)).await?;
        Ok(true)
    }

    async fn response(&mut self, id: u64, method: &str) -> Result<Value, String> {
        let read = async {
            loop {
                let frame = self.read().await?;
                if frame.get("method").is_some() {
                    if self.starting && frame["params"]["threadId"] == self.thread {
                        self.queued.push_back(frame);
                    }
                    continue;
                }
                if frame["id"] != id {
                    continue;
                }
                if let Some(error) = frame.get("error") {
                    let code = error["code"].as_i64().unwrap_or(-32603);
                    return Err(format!("Codex {method} failed ({code})"));
                }
                if !frame["result"].is_object() {
                    return Err(format!("invalid Codex {method} response"));
                }
                let result = frame["result"].clone();
                self.result.raw.push(frame);
                return Ok(result);
            }
        };
        timeout(Duration::from_secs(if id == 1 { 10 } else { 30 }), read)
            .await
            .map_err(|_| format!("Codex {method} timed out"))?
    }

    async fn prompt(
        &mut self,
        cwd: &Path,
        request: &CodexRequest<'_>,
        on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
        steering: Option<mpsc::Receiver<ExternalSteerRequest>>,
    ) -> Result<(), String> {
        let cwd = cwd.to_str().ok_or("invalid Codex working directory")?;
        let (sandbox, approval_policy, sandbox_policy) =
            codex_permission_wire(request.permission_mode);
        let (model, effort) = sdk::model_parts(request.model);
        let model_val = match model {
            Some(m) => Value::String(m.to_owned()),
            None => Value::Null,
        };
        let prompt_text = match request
            .system_context
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(ctx) => format!("{ctx}\n\n{}", request.prompt),
            None => request.prompt.to_owned(),
        };
        self.write(json!({"id":1,"method":"initialize","params":{
            "clientInfo":{"name":"netcatty","title":"Netcatty","version":"0.0.0"},
            "capabilities":{"experimentalApi":true,"requestAttestation":false,"mcpServerOpenaiFormElicitation":false}
        }})).await?;
        self.response(1, "initialize").await?;
        self.write(json!({"method":"initialized","params":{}}))
            .await?;
        let mcp_servers = request
            .mcp_servers
            .as_ref()
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| json!({}));
        let config = json!({
            "mcp_servers": mcp_servers,
            "model_reasoning_summary": "concise",
            "features.default_mode_request_user_input": request.allow_native_questions
        });
        if let Some(existing_thread) = request.thread_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut resume_params = json!({
                "threadId":existing_thread,"model":model_val,"cwd":cwd,
                "approvalPolicy":approval_policy,"approvalsReviewer":"user",
                "sandbox":sandbox,"config":config,"excludeTurns":true
            });
            self.write(json!({"id":2,"method":"thread/resume","params":resume_params}))
                .await?;
            let resumed = match self.response(2, "thread/resume").await {
                Ok(res) => res,
                Err(err)
                    if err.contains("(-32602)")
                        || err.contains("excludeTurns")
                        || err.to_ascii_lowercase().contains("unknown field")
                        || err.to_ascii_lowercase().contains("invalid params") =>
                {
                    if let Some(obj) = resume_params.as_object_mut() {
                        obj.remove("excludeTurns");
                    }
                    self.write(json!({"id":4,"method":"thread/resume","params":resume_params}))
                        .await?;
                    self.response(4, "thread/resume").await?
                }
                Err(err) => return Err(err),
            };
            self.thread = identifier(&resumed["thread"])?;
        } else {
            self.write(json!({"id":2,"method":"thread/start","params":{
                "model":model_val,"cwd":cwd,"approvalPolicy":approval_policy,"approvalsReviewer":"user",
                "sandbox":sandbox,"config":config
            }}))
            .await?;
            self.thread = identifier(&self.response(2, "thread/start").await?["thread"])?;
        }
        if let Some(publish) = on_thread {
            publish(&self.thread);
        }
        crate::ai_model_privacy::external::check_handoff().await?;
        self.write(json!({"id":3,"method":"turn/start","params":{
            "threadId":self.thread,"input":[{"type":"text","text":prompt_text,"text_elements":[]}],
            "cwd":cwd,"approvalPolicy":approval_policy,"approvalsReviewer":"user",
            "sandboxPolicy":sandbox_policy,
            "model":model_val,"effort":effort,"summary":"concise"
        }}))
        .await?;
        self.starting = true;
        let started = self.response(3, "turn/start").await;
        self.starting = false;
        self.turn = identifier(&started?["turn"])?;
        self.run_active_turn(steering).await
    }

    async fn run_active_turn(
        &mut self,
        mut steering: Option<mpsc::Receiver<ExternalSteerRequest>>,
    ) -> Result<(), String> {
        let mut next_id = 5;
        let mut pending: Option<PendingSteer> = None;
        loop {
            let frame = if let Some(frame) = self.queued.pop_front() {
                frame
            } else {
                // Select only over JSON framing. A server request must finish dispatching
                // once read so a concurrent steer cannot drop its pending approval or answer.
                tokio::select! {
                    biased;
                    request = async { steering.as_mut().unwrap().recv().await }, if pending.is_none() && steering.is_some() => {
                        if let Some(request) = request {
                            pending = self.send_steer(next_id, request).await?;
                            next_id += 1;
                        } else {
                            steering = None;
                        }
                        continue;
                    }
                    frame = timeout(Duration::from_secs(120), self.read_envelope()) => {
                        frame.map_err(|_| "Codex turn timed out")??
                    }
                }
            };
            if timeout(Duration::from_secs(120), self.handle_server_request(&frame))
                .await
                .map_err(|_| "Codex turn timed out")??
            {
                continue;
            }
            // Keep the request until its response or the end of the active turn.
            // A native approval can block reads while the steer response is buffered.
            if pending.as_ref().is_some_and(|request| frame["id"] == request.id) {
                let PendingSteer { request, .. } = pending.take().unwrap();
                let accepted = frame.get("error").is_none()
                    && frame["result"]["turnId"] == self.turn;
                if accepted {
                    if let Some(tx) = self.events {
                        tx.send(AiStreamChunk::NativeSteerAccepted {
                            text: request.text,
                            starts_reply: false,
                            delivery: request.accepted,
                        })
                        .await
                        .map_err(|_| CANCELLED)?;
                    }
                } else {
                    let _ = request.accepted.try_send(false);
                }
                continue;
            }
            if !self.owns(&frame) {
                continue;
            }
            let params = &frame["params"];
            let method = frame["method"].as_str().unwrap_or_default();
            if method == "turn/completed" {
                self.turn.clear();
                match params["turn"]["status"].as_str() {
                    Some("completed") => {
                        self.result.raw.push(frame);
                        return Ok(());
                    }
                    Some("interrupted") => return Err(CANCELLED.into()),
                    _ => return Err("Codex turn failed or invalid completion".into()),
                }
            }
            if let Some(event) = self.event(method, params) {
                if let Some(tx) = self.events {
                    tx.send(event).await.map_err(|_| CANCELLED)?;
                }
            }
            self.result.raw.push(frame);
        }
    }

    async fn send_steer(
        &mut self,
        id: u64,
        request: ExternalSteerRequest,
    ) -> Result<Option<PendingSteer>, String> {
        use crate::ai_model_privacy::external;
        let Ok(text) = external::protect_answer(json!(request.text)).await else {
            let _ = request.accepted.try_send(false);
            return Ok(None);
        };
        self.write(json!({"id":id,"method":"turn/steer","params":{
            "threadId":self.thread,"expectedTurnId":self.turn,
            "input":[{"type":"text","text":text,"text_elements":[]}]
        }})).await?;
        Ok(Some(PendingSteer { id, request }))
    }

    fn owns(&self, frame: &Value) -> bool {
        let params = &frame["params"];
        if params["threadId"] != self.thread {
            return false;
        }
        if params.get("turnId").is_some() && params["turnId"] != self.turn {
            return false;
        }
        match frame["method"].as_str() {
            Some("turn/started" | "turn/completed") => params["turn"]["id"] == self.turn,
            _ => params["turnId"] == self.turn,
        }
    }

    async fn interrupt(&mut self) -> Result<(), String> {
        if self.starting {
            loop {
                let frame = match self.queued.pop_front() {
                    Some(frame) => frame,
                    None => self.read().await?,
                };
                if frame["id"] == 3 && frame.get("method").is_none() {
                    self.turn = identifier(&frame["result"]["turn"])?;
                    break;
                }
                if frame["method"] == "turn/started" && frame["params"]["threadId"] == self.thread {
                    self.turn = identifier(&frame["params"]["turn"])?;
                    break;
                }
            }
            self.starting = false;
        }
        self.write(json!({"id":4,"method":"turn/interrupt","params":{"threadId":self.thread,"turnId":self.turn}})).await?;
        let mut deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let frame = tokio::time::timeout_at(deadline, self.read())
                .await
                .map_err(|_| CANCELLED)??;
            if frame["method"] == "turn/completed" && self.owns(&frame) {
                return Ok(());
            }
            if frame["id"] == 4 && frame.get("method").is_none() {
                if frame.get("error").is_some() {
                    return Ok(());
                }
                deadline = deadline.min(tokio::time::Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn event(&mut self, method: &str, p: &Value) -> Option<AiStreamChunk> {
        let (reasoning, delta) = match method {
            "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" => {
                let reasoning = method == "item/reasoning/summaryTextDelta";
                let id = p["itemId"].as_str()?;
                let delta = p["delta"].as_str()?;
                self.streamed
                    .entry((reasoning, id.into()))
                    .or_default()
                    .push_str(delta);
                (reasoning, delta.to_string())
            }
            "item/started" => {
                if let Some(activity) =
                    super::activity::codex_item_activity(&p["item"], false)
                {
                    return Some(AiStreamChunk::Activity(activity));
                }
                return None;
            }
            "item/completed" => {
                let item = &p["item"];
                if let Some(activity) = super::activity::codex_item_activity(item, true) {
                    return Some(AiStreamChunk::Activity(activity));
                }
                let id = item["id"].as_str()?;
                let (reasoning, text) = match item["type"].as_str()? {
                    "agentMessage" => (false, item["text"].as_str()?.to_owned()),
                    "reasoning" => (
                        true,
                        item["summary"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    _ => return None,
                };
                let previous = self.streamed.entry((reasoning, id.into())).or_default();
                let suffix = text.strip_prefix(previous.as_str())?.to_owned();
                *previous = text;
                (reasoning, suffix)
            }
            "thread/tokenUsage/updated" => {
                let usage = p["tokenUsage"].get("last")?.as_object()?;
                let get = |key: &str| usage.get(key).and_then(Value::as_u64);
                let input_tokens = get("inputTokens").unwrap_or_default();
                return Some(AiStreamChunk::Usage {
                    step_input_tokens: input_tokens,
                    turn: AgentUsage {
                        input_tokens,
                        output_tokens: get("outputTokens").unwrap_or_default(),
                        cached_input_tokens: get("cachedInputTokens"),
                        reasoning_tokens: get("reasoningOutputTokens"),
                        total_tokens: get("totalTokens"),
                        estimated: None,
                    },
                });
            }
            "error" => {
                return Some(AiStreamChunk::MessageError(
                    if p["willRetry"] == true {
                        "Codex App Server error (retrying)"
                    } else {
                        "Codex App Server error"
                    }
                    .into(),
                ))
            }
            _ => return None,
        };
        if delta.is_empty() {
            return None;
        }
        if reasoning {
            Some(AiStreamChunk::ReasoningDelta(delta))
        } else {
            self.result.text.push_str(&delta);
            Some(AiStreamChunk::TextDelta(delta))
        }
    }
}
