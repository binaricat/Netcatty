use super::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Keep partial lines and data between polls: an answer may complete while
/// awaiting the next network chunk. The entire stream is memory bounded.
struct Sse {
    response: Response,
    bytes: VecDeque<u8>,
    scanned: usize,
    data: Vec<u8>,
    seen: usize,
}
impl Sse {
    async fn next(&mut self) -> Result<Value, String> {
        loop {
            if let Some(offset) = self.bytes.range(self.scanned..).position(|&b| b == b'\n') {
                let pos = self.scanned + offset;
                self.scanned = 0;
                let mut line: Vec<_> = self.bytes.drain(..=pos).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.is_empty() && !self.data.is_empty() {
                    let result = serde_json::from_slice(&self.data).map_err(|_| INVALID)?;
                    self.data.clear();
                    return Ok(result);
                }
                if let Some(payload) = line.strip_prefix(b"data:") {
                    self.data.extend_from_slice(payload);
                    self.data.push(b'\n');
                }
            } else {
                self.scanned = self.bytes.len();
                let bytes = self
                    .response
                    .chunk()
                    .await
                    .map_err(|_| HTTP_ERROR)?
                    .ok_or("OpenCode event stream ended early")?;
                self.seen += bytes.len();
                if self.seen > LIMIT
                    || self.data.len() + self.bytes.len() + bytes.len() > 2 * 1024 * 1024
                {
                    return Err(INVALID.into());
                }
                self.bytes.extend(bytes.iter().copied());
            }
        }
    }
}

#[derive(Default)]
struct Output {
    roles: HashMap<String, bool>,
    // message.updated replaces a cumulative snapshot, including on resume.
    usage: HashMap<String, netcatty_domain::agent_activity::AgentUsage>,
    parts: HashMap<String, (String, usize)>,
    calls: HashSet<String>,
    results: HashSet<String>,
    text: String,
    content: bool,
}
fn member<'a>(obj: &'a Value, k: &str, k2: &str) -> Option<&'a str> {
    obj[k].as_str().or_else(|| obj[k2].as_str())
}
fn matches_session(props: &Value, id: &str) -> bool {
    let mut found = false;
    for row in [props, &props["part"], &props["info"]] {
        for key in ["sessionID", "sessionId"] {
            if let Some(value) = row.get(key) {
                if value != id {
                    return false;
                }
                found = true;
            }
        }
    }
    found
}
async fn send(tx: Option<&Sender<AiStreamChunk>>, chunk: AiStreamChunk) -> Result<(), String> {
    if let Some(tx) = tx {
        tx.send(chunk).await.map_err(|_| CANCELLED)?;
    }
    Ok(())
}
impl Output {
    fn observe_message(&mut self, id: &str, info: &Value) {
        let assistant = info["role"] == "assistant";
        self.roles.insert(id.into(), assistant);
        if !assistant {
            self.usage.remove(id);
            return;
        }
        let tokens = &info["tokens"];
        let (Some(input), Some(output)) = (tokens["input"].as_u64(), tokens["output"].as_u64()) else {
            return;
        };
        let read = tokens["cache"]["read"].as_u64();
        let write = tokens["cache"]["write"].as_u64().unwrap_or_default();
        self.usage.insert(id.into(), netcatty_domain::agent_activity::AgentUsage {
            input_tokens: input.saturating_add(read.unwrap_or_default()).saturating_add(write),
            output_tokens: output,
            reasoning_tokens: tokens["reasoning"].as_u64(),
            cached_input_tokens: read,
            estimated: Some(false),
            ..Default::default()
        });
    }

    fn turn_usage(&self) -> Option<AiStreamChunk> {
        let turn = self.usage.values().copied().reduce(|mut a, b| {
            a.input_tokens = a.input_tokens.saturating_add(b.input_tokens);
            a.output_tokens = a.output_tokens.saturating_add(b.output_tokens);
            a.cached_input_tokens = a.cached_input_tokens.zip(b.cached_input_tokens)
                .map(|(x, y)| x.saturating_add(y));
            a.reasoning_tokens = a.reasoning_tokens.zip(b.reasoning_tokens)
                .map(|(x, y)| x.saturating_add(y));
            a
        })?;
        (turn.total() > 0).then_some(AiStreamChunk::Usage { turn, step_input_tokens: 0 })
    }

    async fn part(
        &mut self,
        p: &Value,
        delta_event: bool,
        tx: Option<&Sender<AiStreamChunk>>,
    ) -> Result<(), String> {
        let part = if delta_event { p } else { &p["part"] };
        if member(part, "messageID", "messageId")
            .is_some_and(|id| self.roles.get(id) == Some(&false))
        {
            return Ok(());
        }
        let id = member(part, "partID", "partId")
            .or_else(|| part["id"].as_str())
            .unwrap_or("");
        let kind = if delta_event {
            self.parts
                .get(id)
                .map(|(ty, _)| ty.as_str())
                .unwrap_or_else(|| match p["field"].as_str() {
                    Some("text" | "content") => "text",
                    Some("reasoning" | "thinking") => "reasoning",
                    _ => "",
                })
        } else {
            part["type"].as_str().unwrap_or("")
        };
        if kind == "tool" && !delta_event {
            let Some(call) = member(part, "callID", "callId").or_else(|| part["id"].as_str())
            else {
                return Ok(());
            };
            let state = &part["state"];
            let name = part["tool"].as_str().unwrap_or("opencode");
            if self.calls.insert(call.into()) {
                send(
                    tx,
                    AiStreamChunk::ToolCall {
                        id: call.into(),
                        name: name.into(),
                        arguments_json: state["input"].to_string(),
                    },
                )
                .await?;
            }
            if matches!(state["status"].as_str(), Some("completed" | "error"))
                && self.results.insert(call.into())
            {
                let error = state["status"] == "error";
                let value = if error {
                    &state["error"]
                } else {
                    &state["output"]
                };
                send(
                    tx,
                    AiStreamChunk::ToolResult {
                        tool_call_id: call.into(),
                        output: value.as_str().unwrap_or_default().into(),
                        is_error: error,
                    },
                )
                .await?;
            }
            self.content = true;
            return Ok(());
        }
        let reasoning = kind == "reasoning";
        if !reasoning && kind != "text" {
            return Ok(());
        }
        let delta = p["delta"].as_str();
        let text = delta.or_else(|| part["text"].as_str()).unwrap_or("");
        let mut chunk = text;
        if !id.is_empty() {
            let kind = kind.to_owned();
            let entry = self.parts.entry(id.to_owned()).or_insert((kind, 0));
            if delta.is_some() {
                entry.1 += text.len()
            } else {
                chunk = text.get(entry.1..).unwrap_or("");
                entry.1 = entry.1.max(text.len());
            }
        }
        if !chunk.is_empty() {
            self.content = true;
            if reasoning {
                send(tx, AiStreamChunk::ReasoningDelta(chunk.into())).await?;
            } else {
                self.text.push_str(chunk);
                send(tx, AiStreamChunk::TextDelta(chunk.into())).await?;
            }
        }
        Ok(())
    }
}

pub(super) async fn stream(
    api: &Api,
    response: Response,
    id: &str,
    request: &OpenCodeRequest<'_>,
    tx: Option<&Sender<AiStreamChunk>>,
) -> Result<ExternalAgentTurn, String> {
    let mut sse = Sse {
        response,
        bytes: VecDeque::new(),
        scanned: 0,
        data: Vec::new(),
        seen: 0,
    };
    let mut output = Output::default();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    let mut pending = None;
    let allow_bash = request.tool_integration_mode == "skills"
        && request.permission_mode != AiPermissionMode::Observer;
    loop {
        if pending.is_none() {
            if let Some((props, permission)) = queue.pop_front() {
                pending = Some(Box::pin(questions::handle(
                    api, props, permission, allow_bash, tx,
                )));
            }
        }
        let event = if let Some(future) = pending.as_mut() {
            tokio::select! {
                biased;
                result=future=>{result?;pending=None;continue}
                event=sse.next()=>event?,
            }
        } else {
            sse.next().await?
        };
        let payload = event.get("payload").unwrap_or(&event);
        let ty = payload["type"].as_str().unwrap_or("");
        let props = &payload["properties"];
        if !matches_session(props, id) {
            continue;
        }
        match ty {
            "question.asked" | "permission.asked" => {
                let key = props["id"]
                    .as_str()
                    .filter(|key| valid_id(key))
                    .ok_or(INVALID)?;
                if seen.insert((ty.to_owned(), key.to_owned())) {
                    if seen.len() > 512 || queue.len() >= 32 {
                        return Err("Too many OpenCode requests".into());
                    }
                    queue.push_back((props.clone(), ty == "permission.asked"));
                }
            }
            "message.updated" => {
                let info = &props["info"];
                if let Some(key) = info["id"].as_str() {
                    output.observe_message(key, info);
                }
            }
            "message.removed" => {
                if let Some(key) = member(props, "messageID", "messageId") {
                    output.roles.remove(key);
                    output.usage.remove(key);
                }
            }
            "message.part.updated" | "message.part.delta" => {
                output.part(props, ty == "message.part.delta", tx).await?
            }
            "session.error" => return Err("OpenCode session failed".into()),
            "session.idle" => break,
            _ => {}
        }
    }
    if !output.content {
        return Err("OpenCode returned an empty response".into());
    }
    if let Some(usage) = output.turn_usage() {
        send(tx, usage).await?;
    }
    Ok(ExternalAgentTurn {
        text: output.text,
        raw: Vec::new(),
    })
}
