use super::*;

pub(super) async fn stream_single_llm_step(
    client: &Client,
    req: &AiTurnRequest,
    sampling: ChatSampling,
    rounds: &[ToolRound],
    tx: &async_channel::Sender<AiStreamChunk>,
    cancel: &CancellationToken,
    idle_timeout: Duration,
    rejected_signature: &mut bool,
    omit_images: bool,
    notice: Option<&str>,
    title_request: bool,
) -> Result<StepOutput, TransportError> {
    let base = normalize_provider_base_url(req.provider, &req.base_url);
    let fallback;
    let model_visible = if req.context_budget.is_some() {
        &req.messages
    } else {
        fallback = model_visible_messages(&req.messages);
        &fallback
    };
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let (url, mut body) = match req.provider {
        AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => {
            if !req.api_key.is_empty() {
                headers.insert(
                    AUTHORIZATION,
                    HeaderValue::from_str(&format!("Bearer {}", req.api_key))
                        .map_err(|e| TransportError::Auth(e.to_string()))?,
                );
            }
            if let Some(config)=&req.responses_config {
                let redacted;
                let prepared = if req.context_budget.is_some() {
                    req
                } else {
                    redacted = AiTurnRequest { messages: model_visible.clone(), ..req.clone() };
                    &redacted
                };
                (format!("{base}/responses"),responses::body(prepared,config,rounds,omit_images,sampling.top_p))
            }else{
            let mut msgs = Vec::new();
            if let Some(ref sys) = req.system_prompt {
                msgs.push(json!({"role": "system", "content": sys}));
            }
            for m in model_visible {
                if history::append(req,m,&mut msgs) {continue;}
                let mut obj = json!({"role": m.role, "content": message_parts(m,req.provider,omit_images)});
                if let Some(ref id) = m.tool_call_id {
                    obj["tool_call_id"] = json!(id);
                }
                msgs.push(obj);
            }
            for round in rounds {
                round.append_to(req.provider, &mut msgs);
            }
            // Interrupted turns can leave orphan or duplicated tool results behind;
            // the provider rejects those, so repair the pairing before sending.
            tool_integrity::repair_openai_chat_messages(&mut msgs);
            let mut payload = json!({
                "model": req.model,
                "messages": msgs,
                "stream": true,
                "stream_options": {"include_usage":true},
            });
            if !req.tools.is_empty() {
                payload["tools"] = Value::Array(req.tools.iter().map(openai_tool_json).collect());
            }
            let (reasoning, accepts_sampling) = responses::openai_capabilities(req, false);
            if accepts_sampling {
                if let Some(temp) = req.temperature.filter(|_| !req.model.starts_with("gpt-4o-search-preview") && !req.model.starts_with("gpt-4o-mini-search-preview")) {
                    payload["temperature"] = json!(temp);
                }
                if let Some(p) = sampling.top_p { payload["top_p"] = json!(p); }
            }
            if !reasoning {
                if let Some(v) = sampling.frequency_penalty { payload["frequency_penalty"] = json!(v); }
                if let Some(v) = sampling.presence_penalty { payload["presence_penalty"] = json!(v); }
            }
            if let Some(mt) = req.max_tokens {
                payload[if reasoning { "max_completion_tokens" } else { "max_tokens" }] = json!(mt);
            }
            (format!("{base}/chat/completions"), payload)
            }
        }
        AiProviderKind::Anthropic => {
            let is_custom_host = reqwest::Url::parse(&base).ok().is_some_and(|url| {
                url.host_str()
                    .is_some_and(|host| !host.eq_ignore_ascii_case("api.anthropic.com"))
            });
            if !req.api_key.is_empty() {
                if is_custom_host {
                    let bearer = HeaderValue::from_str(&format!("Bearer {}", req.api_key))
                        .map_err(|e| TransportError::Auth(e.to_string()))?;
                    headers.insert(AUTHORIZATION, bearer);
                }
                headers.insert("x-api-key", HeaderValue::from_str(&req.api_key)
                    .map_err(|e| TransportError::Auth(e.to_string()))?);
            }
            headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
            let mut msgs=Vec::new();
            for m in model_visible {
                if !history::append(req,m,&mut msgs) {
                    msgs.push(json!({"role":if m.role=="tool" {"user"}else{&m.role},"content":anthropic::message(m,req.anthropic_history.as_ref(),omit_images)}));
                }
            }
            for round in rounds {
                round.append_to(req.provider, &mut msgs);
            }
            if let Some(text) = notice {
                msgs.push(json!({"role":"user","content":[{"type":"text","text":text}]}));
            }
            tool_integrity::repair_anthropic_messages(&mut msgs);
            let mut payload = json!({
                "model": req.model,
                "max_tokens": req.max_tokens.unwrap_or(4096),
                "messages": anthropic::merge_messages(msgs),
                "stream": true,
            });
            if !req.tools.is_empty() {
                payload["tools"] = Value::Array(
                    req.tools
                        .iter()
                        .map(|t| {
                            json!({
                                "name": t.name,
                                "description": t.description,
                                "input_schema": t.parameters_schema,
                            })
                        })
                        .collect(),
                );
            }
            use netcatty_domain::model_reasoning::Reasoning;
            let thinking = matches!(req.reasoning, Some(Reasoning::AnthropicAdaptive(_) | Reasoning::AnthropicBudget(_)));
            let rejects_sampling = ["claude-opus-4-7", "claude-opus-4-8", "claude-fable-5"]
                .iter().any(|id| req.model.contains(id));
            if !thinking && !rejects_sampling {
                if let Some(t) = req.temperature { payload["temperature"] = json!(t.clamp(0., 1.)); }
                // Claude gives temperature precedence. Other Messages-compatible models allow both.
                if let Some(p) = sampling.top_p.filter(|_| req.temperature.is_none() || !req.model.contains("claude-")) {
                    payload["top_p"] = json!(p);
                }
            }
            anthropic::apply_anthropic_prompt_cache(
                &mut payload,
                req.system_prompt.as_deref(),
                !is_custom_host,
            );
            (format!("{base}/messages"), payload)
        }
        AiProviderKind::GoogleGemini => {
            let mut contents=Vec::new();
            for m in model_visible {
                if !history::append(req,m,&mut contents) {
                    contents.push(json!({"role":if m.role=="assistant" {"model"}else{"user"},"parts":message_parts(m,req.provider,omit_images)}));
                }
            }
            for round in rounds {
                round.append_to(req.provider, &mut contents);
            }
            let mut payload = json!({ "contents": contents });
            if let Some(tokens) = req.max_tokens {
                payload["generationConfig"]["maxOutputTokens"] = tokens.into();
            }
            for (key, value) in [("temperature", req.temperature.map(f64::from)), ("topP", sampling.top_p),
                ("frequencyPenalty", sampling.frequency_penalty), ("presencePenalty", sampling.presence_penalty)] {
                if let Some(v) = value { payload["generationConfig"][key] = json!(v); }
            }
            if !req.tools.is_empty() {
                let tools: Vec<_> = req.tools.iter().map(|t| json!({"name":t.name,"description":t.description,"parameters":t.parameters_schema})).collect();
                payload["tools"] = json!([{"functionDeclarations":tools}]);
            }
            if let Some(ref sys) = req.system_prompt {
                payload["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
            }
            if !req.api_key.is_empty() {
                headers.insert("x-goog-api-key", HeaderValue::from_str(&req.api_key)
                    .map_err(|e| TransportError::Auth(e.to_string()))?);
            }
            let model = req.model.strip_prefix("models/").unwrap_or(&req.model);
            let url = format!("{base}/models/{model}:streamGenerateContent?alt=sse");
            (url, payload)
        }
    };

    if let Some(reasoning)=&req.reasoning {
        use netcatty_domain::model_reasoning::Reasoning;
        match (req.provider,reasoning) {
            (AiProviderKind::OpenAi|AiProviderKind::OpenAiCompatible, Reasoning::OpenAi(effort))=>{
                if req.responses_config.is_none() {
                body["reasoning_effort"]=json!(effort);
                }
            }
            (AiProviderKind::Anthropic,Reasoning::AnthropicDisabled)=>{body["thinking"]=json!({"type":"disabled"});}
            (AiProviderKind::Anthropic,Reasoning::AnthropicAdaptive(effort))=>{
                body["thinking"]=json!({"type":"adaptive"});body["output_config"]=json!({"effort":effort});
            }
            (AiProviderKind::Anthropic,Reasoning::AnthropicBudget(tokens))=>{
                body["thinking"]=json!({"type":"enabled","budget_tokens":tokens});
                body["max_tokens"]=json!(req.max_tokens.unwrap_or(4096).saturating_add(*tokens));
            }
            (AiProviderKind::GoogleGemini,Reasoning::GeminiLevel(level))=>{
                body["generationConfig"]["thinkingConfig"]=json!({"thinkingLevel":level,"includeThoughts":level!="minimal"});
            }
            (AiProviderKind::GoogleGemini,Reasoning::GeminiBudget(tokens))=>{
                body["generationConfig"]["thinkingConfig"]=json!({"thinkingBudget":tokens,"includeThoughts":*tokens>0});
            }
            _=>return Err(TransportError::Protocol("Reasoning settings do not match the provider.".into())),
        }
    }
    // User-supplied headers override protocol defaults, including Authorization.
    for (name, value) in &req.extra_headers {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| TransportError::Protocol("Invalid custom AI header name".into()))?;
        let value = HeaderValue::from_str(value)
            .map_err(|_| TransportError::Protocol("Invalid custom AI header value".into()))?;
        headers.insert(name, value);
    }

    if let Some(text) = notice {
        match req.provider {
            AiProviderKind::Anthropic => {}
            AiProviderKind::GoogleGemini => body["contents"].as_array_mut().unwrap().push(json!({"role":"user","parts":[{"text":text}]})),
            _ if req.responses_config.is_some() => body["input"].as_array_mut().unwrap().push(json!({"role":"user","content":[{"type":"input_text","text":text}]})),
            _ => body["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":text})),
        }
    }
    let screens = rounds.last().map(|r| &r.output.screens);
    let resp = loop {
        let response = retry::post(client, &url, &headers, &body, idle_timeout, cancel, if title_request { 0 } else { 2 }, || {
            screens.is_none_or(|s| s.is_empty() || (!tx.is_closed() && s.values().all(|frame| (frame.current)())))
        }).await?;
        let status=response.status();
        if status.is_success() { break response; }
        let mut body_stream=response.bytes_stream();
        let mut preview=Vec::new();
        while preview.len() < 8192 {
            let next=tokio::select! {
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                item = tokio::time::timeout(idle_timeout, body_stream.next()) =>
                    item.map_err(|_|TransportError::Timeout("AI stream idle timeout".into()))?,
            };
            let Some(Ok(chunk))=next else {break;};
            let count=chunk.len().min(8192-preview.len());
            preview.extend_from_slice(&chunk[..count]);
        }
        let text=String::from_utf8_lossy(&preview);
        if req.provider==AiProviderKind::Anthropic && req.anthropic_history.is_some() && !*rejected_signature && anthropic::invalid_signature(status,&text) {
            let count=body["messages"].as_array().map_or(0, Vec::len);
            if anthropic::drop_signed_blocks(&mut body,count) {
                *rejected_signature=true;
                if let Some(budget)=&req.context_budget {
                    let input=context_estimate::unsigned_snapshot(req,budget,rounds,omit_images,notice);
                    if tx.send(AiStreamChunk::ContextSnapshot {input, window:budget.context_window.max(1)}).await.is_err() {
                        return Err(TransportError::Cancelled);
                    }
                }
                continue;
            }
        }
        let body=serde_json::from_str::<Value>(&text).ok();
        let message=body.as_ref().and_then(|v|v["error"]["message"].as_str().or_else(||v["message"].as_str())).unwrap_or(&text);
        let diagnostic = if screens.is_some_and(|s| !s.is_empty()) {
            format!("AI HTTP {status}: screenshot request failed")
        } else {
            format!("AI HTTP {status}: {message}")
        };
        if netcatty_domain::ai_error::request_too_large(Some(status.as_u16()), &text) {
            return Err(TransportError::AiPayloadTooLarge(diagnostic));
        }
        return Err(TransportError::Io(diagnostic));
    };
    let mime = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let ordinary_body =
        mime == "text/html" || mime == "application/json" || mime.ends_with("+json");
    let mut stream = resp.bytes_stream();
    let mut decoder = IncrementalUtf8Decoder::default();
    let mut line_buf = String::new();
    let mut data_lines = Vec::new();
    let mut saw_event = false;
    let mut saw_message_error = false;
    let mut output = StepOutput::default();
    let mut partial_openai_tools = std::collections::BTreeMap::new();

    'network: loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            item = tokio::time::timeout(idle_timeout, stream.next()) => {
                item.map_err(|_| TransportError::Timeout("AI stream idle timeout".into()))?
            }
        };
        let eof = next.is_none();
        if let Some(chunk) = next {
            let chunk = chunk.map_err(|e| TransportError::Io(e.to_string()))?;
            if ordinary_body {
                // Keep a bounded diagnostic even when a proxy serves a large document.
                let remaining = 8192usize.saturating_sub(line_buf.len());
                line_buf.push_str(&decoder.push(&chunk[..remaining.min(chunk.len())]));
                if line_buf.len() < 8192 {
                    continue;
                }
            } else {
                line_buf.push_str(&decoder.push(&chunk));
            }
        } else {
            line_buf.push_str(&decoder.finish());
        }
        if ordinary_body {
            if let Ok(value) = serde_json::from_str::<Value>(&line_buf) {
                if let Some(error) = stream_error(&value) {
                    return Err(error);
                }
            }
            return Err(TransportError::Protocol(format!(
                "Invalid JSON response: expected an event stream. {line_buf}"
            )));
        }
        if eof {
            line_buf.push_str("\n\n");
        }
        while let Some(nl) = line_buf.find('\n') {
            let line: String = line_buf.drain(..=nl).collect();
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(data) = line.strip_prefix("data:") {
                data_lines.push(data.strip_prefix(' ').unwrap_or(data).to_owned());
                continue;
            }
            if !line.is_empty() || data_lines.is_empty() {
                continue;
            }
            let data = data_lines.join("\n");
            data_lines.clear();
            if data.trim().is_empty() {
                continue;
            }
            saw_event = true;
            if data.trim() == "[DONE]" {
                break 'network;
            }
            let value: Value = serde_json::from_str(&data).map_err(|error| {
                TransportError::Protocol(format!("Invalid JSON response: {error}"))
            })?;
            if req.responses_config.is_none()
                && matches!(req.provider, AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible)
            {
                if let Some(message) = chat_chunk_error(&value) {
                    saw_message_error = true;
                    let _ = tx.send(AiStreamChunk::MessageError(message)).await;
                    continue;
                }
            }
            if let Some(error) = stream_error(&value) {
                return Err(error);
            }
            if req.responses_config.is_some() {
                if responses::event(&value, &mut output, tx).await? {
                    break 'network;
                }
            } else {
                parse_sse_json(
                    req.provider,
                    &value,
                    tx,
                    &mut partial_openai_tools,
                    &mut output,
                )
                .await;
            }
        }
        if eof {
            break;
        }
    }
    if !saw_event {
        return Err(TransportError::Protocol(
            "Invalid JSON response: the server returned no stream events.".into(),
        ));
    }

    if req.responses_config.is_some(){responses::finish(&mut output,tx).await?;}
    if saw_message_error {
        // A provider error can interrupt the arguments for an offered action.
        // Keep its text and error notices, but never dispatch a partial request.
        partial_openai_tools.clear();
    }
    for (idx, mut tc) in partial_openai_tools {
        if tc.2.is_empty() {
            tc.2.push_str("{}");
        }
        if !tc.1.is_empty() {
            if tc.0.trim().is_empty() {
                tc.0 = format!("call_synth_{idx}_{}", uuid::Uuid::new_v4().simple());
            }
            let _ = tx
                .send(AiStreamChunk::ToolCall {
                    id: tc.0.clone(),
                    name: tc.1.clone(),
                    arguments_json: tc.2.clone(),
                })
                .await;
            output.calls.push(tc);
        }
    }

    Ok(output)
}

pub(super) fn chat_chunk_error(value: &Value) -> Option<String> {
    if let Some(error) = value.get("error").filter(|v| !v.is_null()) {
        if let Some(message) = error["message"].as_str().or_else(|| error.as_str()) {
            return Some(message.to_owned());
        }
    }
    let Some(choices) = value["choices"].as_array() else {
        return Some("Type validation failed: Expected 'choices' to be an array.".into());
    };
    for choice in choices {
        if !choice.is_object() {
            return Some("Type validation failed: Expected a chat choice to be an object.".into());
        }
        let delta = &choice["delta"];
        if !delta.is_null() && !delta.is_object() {
            return Some("Type validation failed: Expected 'delta' to be an object.".into());
        }
        let content = &delta["content"];
        if !content.is_null() && !content.is_string() {
            return Some("Type validation failed: Expected 'delta.content' to be a string.".into());
        }
    }
    None
}

pub(super) fn stream_error(value: &Value) -> Option<TransportError> {
    let error = value
        .get("error")
        .filter(|v| !v.is_null())
        .or_else(|| (value["type"] == "error").then_some(value))?;
    let message = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .or_else(|| error["type"].as_str())
        .unwrap_or("The model reported an error.");
    let message = match error["code"]
        .as_u64()
        .filter(|code| (400..600).contains(code))
    {
        Some(code) => format!("HTTP {code}: {message}"),
        None => message.to_owned(),
    };
    Some(TransportError::Protocol(message))
}

pub(super) fn openai_tool_json(t: &AiToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": t.name,
            "description": t.description,
            "parameters": t.parameters_schema,
        }
    })
}

pub(super) async fn parse_sse_json(
    provider: AiProviderKind,
    val: &Value,
    tx: &async_channel::Sender<AiStreamChunk>,
    partial_openai_tools: &mut std::collections::BTreeMap<usize, (String, String, String)>,
    output: &mut StepOutput,
) {
    output.usage.observe(provider,val);
    output.finish_reason.observe(provider, val);
    match provider {
        AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => {
            if let Some(delta) = val
                .get("choices")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("delta"))
            {
                if let Some(text) = delta.get("content").and_then(Value::as_str) {
                    if !text.is_empty() {
                        output.text.push_str(text);
                        let _ = tx.send(AiStreamChunk::TextDelta(text.to_string())).await;
                    }
                }
                if let Some(reason) = delta.get("reasoning_content").and_then(Value::as_str) {
                    if !reason.is_empty() {
                        output.openai_reasoning_content.push_str(reason);
                        let _ = tx
                            .send(AiStreamChunk::ReasoningDelta(reason.to_string()))
                            .await;
                    }
                }
                if let Some(tcs) = delta.get("tool_calls").and_then(Value::as_array) {
                    for tc in tcs {
                        let idx = tc.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let entry = partial_openai_tools.entry(idx).or_default();
                        if let Some(id) = tc.get("id").and_then(Value::as_str) {
                            let trimmed = id.trim();
                            if !trimmed.is_empty() && entry.0.is_empty() {
                                entry.0 = trimmed.to_string();
                            }
                        }
                        if let Some(f) = tc.get("function") {
                            if let Some(name) = f.get("name").and_then(Value::as_str) {
                                if !name.is_empty() && entry.1 != name {
                                    entry.1.push_str(name);
                                }
                            }
                            if let Some(args) = f.get("arguments").and_then(Value::as_str) {
                                entry.2.push_str(args);
                            }
                        }
                    }
                }
            }
        }
        AiProviderKind::Anthropic => {
            if let Some(index)=val["index"].as_u64(){
                if val["type"]=="content_block_start" {
                    let initial=&val["content_block"];
                    if matches!(initial["type"].as_str(), Some("thinking"|"redacted_thinking")) {
                        output.anthropic_thinking.insert(index,initial.clone());
                    }
                }else if let Some(block)=output.anthropic_thinking.get_mut(&index){
                    let key=match val["delta"]["type"].as_str(){Some("thinking_delta")=>Some("thinking"),Some("signature_delta")=>Some("signature"),_=>None};
                    if let Some(key)=key{
                        if let Some(part)=val["delta"][key].as_str(){
                            let mut text=block[key].as_str().unwrap_or_default().to_owned();
                            text.push_str(part);block[key]=Value::String(text);
                        }
                    }
                }
            }
            if let Some(delta) = val.get("delta") {
                if let Some(fragment) = delta["partial_json"].as_str() {
                    let index = val["index"].as_u64().unwrap_or_default() as usize;
                    if let Some(entry) = partial_openai_tools.get_mut(&index) {
                        entry.2.push_str(fragment);
                    }
                }
                if let Some(text) = delta.get("text").and_then(Value::as_str) {
                    output.text.push_str(text);
                    let _ = tx.send(AiStreamChunk::TextDelta(text.to_string())).await;
                }
                if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                    let _ = tx
                        .send(AiStreamChunk::ReasoningDelta(thinking.to_string()))
                        .await;
                }
            }
            if val.get("type").and_then(Value::as_str) == Some("content_block_start") {
                if let Some(cb) = val.get("content_block") {
                    if cb.get("type").and_then(Value::as_str) == Some("tool_use") {
                        let id = cb
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let name = cb
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let args = cb
                            .get("input")
                            .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
                            .map(Value::to_string)
                            .unwrap_or_default();
                        let index = val["index"].as_u64().unwrap_or_default() as usize;
                        partial_openai_tools.insert(index, (id, name, args));
                    }
                }
            }
        }
        AiProviderKind::GoogleGemini => {
            if let Some(parts) = val
                .get("candidates")
                .and_then(|c| c.get(0))
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
            {
                for part in parts {
                    output.gemini_parts.push(part.clone());
                    if let Some(call) = part.get("functionCall") {
                        let id = call["id"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                        let name = call["name"].as_str().unwrap_or_default().to_string();
                        let args = call
                            .get("args")
                            .cloned()
                            .unwrap_or_else(|| json!({}))
                            .to_string();
                        let _ = tx
                            .send(AiStreamChunk::ToolCall {
                                id: id.clone(),
                                name: name.clone(),
                                arguments_json: args.clone(),
                            })
                            .await;
                        output.calls.push((id, name, args));
                    }
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        output.text.push_str(text);
                        let _ = tx.send(AiStreamChunk::TextDelta(text.to_string())).await;
                    }
                }
            }
        }
    }
}

pub(super) async fn stdio_reply(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    id: u64,
) -> Result<Value, TransportError> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            return Err(TransportError::Protocol("MCP closed before matching reply".into()));
        }
        let mut body: Value = serde_json::from_str(&line)
            .map_err(|e| TransportError::Protocol(format!("invalid MCP JSON-RPC: {e}")))?;
        if body["jsonrpc"] != "2.0" {
            return Err(TransportError::Protocol("invalid MCP JSON-RPC version".into()));
        }
        // Notifications and server requests are not replies, even with a matching id.
        if body.get("method").is_some() || body["id"].as_u64() != Some(id) {
            continue;
        }
        if let Some(err) = body.get("error") {
            return Err(TransportError::Protocol(err.to_string()));
        }
        return body.get_mut("result").map(Value::take)
            .ok_or_else(|| TransportError::Protocol("missing MCP result".into()));
    }
}

pub(super) async fn mcp_jsonrpc_call(
    client: &Client,
    server: &McpServerConfig,
    method: &str,
    params: Value,
) -> Result<Value, TransportError> {
    let rpc_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });

    match server {
        McpServerConfig::Http { url, headers, .. } => {
            let mut h = HeaderMap::new();
            h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            for (k, v) in headers {
                if let (Ok(hn), Ok(hv)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    h.insert(hn, hv);
                }
            }
            let resp = client
                .post(url)
                .headers(h)
                .json(&rpc_req)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?;
            if !resp.status().is_success() {
                return Err(TransportError::Protocol(format!("MCP HTTP {}", resp.status())));
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|e| TransportError::Protocol(e.to_string()))?;
            if let Some(err) = body.get("error") {
                return Err(TransportError::Protocol(err.to_string()));
            }
            Ok(body.get("result").cloned().unwrap_or(Value::Null))
        }
        McpServerConfig::Stdio {
            command, args, env, ..
        } => {
            let mut cmd = Command::new(command);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            cmd.args(args)
                .envs(env)
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let mut child = cmd
                .spawn()
                .map_err(|e| TransportError::Connect(format!("MCP stdio spawn failed: {e}")))?;

            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| TransportError::Io("MCP stdio missing stdin".into()))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| TransportError::Io("MCP stdio missing stdout".into()))?;

            const VERSION: &str = "2025-11-25";
            let init = json!({
                "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": {
                    "protocolVersion": VERSION, "capabilities": {},
                    "clientInfo": {"name": "Catty", "version": env!("CARGO_PKG_VERSION")}
                }
            });
            let mut reader = BufReader::new(stdout);
            let exchange = tokio::time::timeout(Duration::from_secs(15), async {
                stdin.write_all(format!("{init}\n").as_bytes()).await?;
                stdin.flush().await?;
                let hello = stdio_reply(&mut reader, 0).await?;
                if !matches!(hello["protocolVersion"].as_str(),
                    Some(VERSION | "2025-06-18" | "2025-03-26" | "2024-11-05"))
                {
                    return Err(TransportError::Protocol("unsupported MCP protocol version".into()));
                }
                if !hello["capabilities"]["tools"].is_object() {
                    return Err(TransportError::Protocol("MCP server does not offer tools".into()));
                }
                let ready = json!({"jsonrpc":"2.0", "method":"notifications/initialized"});
                stdin.write_all(format!("{ready}\n{rpc_req}\n").as_bytes()).await?;
                stdin.flush().await?;
                stdio_reply(&mut reader, 1).await
            })
            .await;
            // EOF can cancel in-flight work. Signal shutdown only after the exchange.
            drop(stdin);

            // A one-shot server may still be cleaning up after stdin EOF.
            if exchange.is_err()
                || !matches!(
                    tokio::time::timeout(Duration::from_secs(1), child.wait()).await,
                    Ok(Ok(_))
                )
            {
                child.kill().await?;
            }
            exchange
                .map_err(|_| TransportError::Timeout("MCP stdio response timeout".into()))?
        }
    }
}
