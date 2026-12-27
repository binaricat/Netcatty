use super::*;

#[derive(Clone)]
pub struct ModelPrivacy {
    pub enabled: bool,
    pub(super) answer_policy: Option<Arc<PolicyModelPrivacyBridge>>,
    pub(super) chat_session_id: String,
    pub(super) bridge: Arc<dyn ModelPrivacyBridge>,
}

impl ModelPrivacy {
    pub async fn transform(&self, operation: PrivacyOperation, value: Value) -> Result<Value, String> {
        let res = self
            .bridge
            .transform(&self.chat_session_id, operation, value)
            .await
            .map_err(|_| PRIVACY_ERROR.to_string())?;
        if !res.ok {
            return Err(PRIVACY_ERROR.to_string());
        }
        res.value.ok_or_else(|| PRIVACY_ERROR.to_string())
    }

    pub async fn redact_text(&self, text: &str) -> Result<String, String> {
        if !self.enabled || text.is_empty() {
            return Ok(text.to_string());
        }
        let val = self
            .transform(PrivacyOperation::Redact, Value::String(text.to_string()))
            .await?;
        val.as_str()
            .map(str::to_string)
            .ok_or_else(|| PRIVACY_ERROR.to_string())
    }

    pub async fn redact_ai_turn_request(
        &self,
        req: &mut crate::types::AiTurnRequest,
    ) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        if let Some(sys) = req.system_prompt.as_mut() {
            *sys = self.redact_text(sys).await?;
        }
        if let Some(goal) = req.user_goal.as_mut() {
            *goal = self.redact_text(goal).await?;
        }
        for msg in &mut req.messages {
            msg.content = self.redact_text(&msg.content).await?;
            for file in &mut msg.files {
                let is_text = file.media_type.starts_with("text/")
                    || matches!(
                        file.media_type.as_str(),
                        "application/json"
                            | "application/xml"
                            | "application/yaml"
                            | "application/x-yaml"
                            | "application/toml"
                            | "application/javascript"
                    );
                if !is_text {
                    return Err(BINARY_ERROR.to_string());
                }
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(&file.base64_data)
                    .map_err(|_| BINARY_ERROR.to_string())?;
                let text = String::from_utf8(decoded).map_err(|_| BINARY_ERROR.to_string())?;
                let redacted = self.redact_text(&text).await?;
                file.base64_data = base64::engine::general_purpose::STANDARD.encode(redacted);
                if !file.filename.is_empty() {
                    file.filename = self.redact_text(&file.filename).await?;
                }
            }
            for ex in &mut msg.exchanges {
                ex.arguments = self
                    .transform(PrivacyOperation::Redact, ex.arguments.clone())
                    .await?;
                ex.result = self.redact_text(&ex.result).await?;
            }
            if let Some(cont) = msg.provider_continuation.as_mut() {
                if let Some(parts) = cont
                    .get_mut("reasoningParts")
                    .and_then(Value::as_array_mut)
                {
                    for part in parts {
                        let has_signed_opts = part
                            .get("providerOptions")
                            .is_some_and(|v| !v.is_null())
                            || part
                                .get("signature")
                                .and_then(Value::as_str)
                                .is_some_and(|s| !s.is_empty())
                            || part
                                .get("thoughtSignature")
                                .and_then(Value::as_str)
                                .is_some_and(|s| !s.is_empty());
                        if let Some(original) = part.get("text").and_then(Value::as_str) {
                            let redacted = self.redact_text(original).await?;
                            if has_signed_opts {
                                if redacted != original {
                                    return Err(SIGNED_REASONING_ERROR.to_string());
                                }
                            } else if let Some(obj) = part.as_object_mut() {
                                obj.insert("text".into(), Value::String(redacted));
                            }
                        }
                    }
                }
                for key in ["reasoningContent", "reasoning_content"] {
                    if let Some(raw) = cont.get(key).and_then(Value::as_str).map(str::to_owned) {
                        let redacted = self.redact_text(&raw).await?;
                        if let Some(obj) = cont.as_object_mut() {
                            obj.insert(key.into(), Value::String(redacted));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Port of `assertModelPrivacySession` (`modelPrivacy.ts:36-51`):
/// Revalidates pinned privacy policy via `restore([])` without reopening deleted/retired maps.
pub async fn assert_model_privacy_session(
    bridge: &dyn ModelPrivacyBridge,
    chat_session_id: Option<&str>,
) -> Result<(), String> {
    let Some(chat_id) = chat_session_id.filter(|s| !s.is_empty()) else {
        return Err(PRIVACY_ERROR.to_string());
    };
    let res = bridge
        .transform(chat_id, PrivacyOperation::Restore, json!([]))
        .await
        .map_err(|_| PRIVACY_ERROR.to_string())?;
    if !res.ok {
        return Err(PRIVACY_ERROR.to_string());
    }
    Ok(())
}

/// Port of `initializeModelPrivacy` (`modelPrivacy.ts:54-95`):
/// Queries status, pins even disabled chats via `redact([])`, re-verifies status to prevent
/// TOCTOU policy-switch races, fails closed on any error, and toggles per-chat reversible mode.
pub async fn initialize_model_privacy(
    bridge: Arc<dyn ModelPrivacyBridge>,
    chat_session_id: &str,
) -> Result<ModelPrivacy, String> {
    set_reversible_model_privacy(chat_session_id, false);
    let status = bridge
        .status()
        .await
        .map_err(|_| PRIVACY_ERROR.to_string())?;
    if !status.ok {
        return Err(PRIVACY_ERROR.to_string());
    }
    let privacy = ModelPrivacy {
        enabled: status.enabled,
        answer_policy: None,
        chat_session_id: chat_session_id.to_string(),
        bridge: bridge.clone(),
    };
    // Pin even disabled chats.
    privacy.transform(PrivacyOperation::Redact, json!([])).await?;
    let pinned_status = bridge
        .status()
        .await
        .map_err(|_| PRIVACY_ERROR.to_string())?;
    if !pinned_status.ok || pinned_status.enabled != privacy.enabled {
        return Err(PRIVACY_ERROR.to_string());
    }
    set_reversible_model_privacy(chat_session_id, privacy.enabled);
    Ok(privacy)
}

pub(super) fn is_text_media_type(media_type: &str) -> bool {
    let lower = media_type.trim().to_ascii_lowercase();
    if lower.starts_with("text/") {
        return true;
    }
    for prefix in [
        "application/json",
        "application/xml",
        "application/javascript",
        "application/x-yaml",
        "application/yaml",
        "application/toml",
        "application/x-sh",
        "application/csv",
    ] {
        if lower == prefix || lower.starts_with(&format!("{prefix};")) {
            return true;
        }
    }
    false
}

pub(super) fn text_only_attachment(value: Value) -> Result<Value, String> {
    let was_string = value.is_string();
    let payload: Value = match &value {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v) => v,
            Err(_) => return Ok(value),
        },
        _ => value.clone(),
    };
    let Some(mut obj) = payload.as_object().cloned() else {
        return Ok(value);
    };
    if !obj.contains_key("base64Data") {
        return Ok(value);
    }
    let has_base64 = obj
        .get("base64Data")
        .is_some_and(|v| !v.is_null() && v.as_str().map(|s| !s.is_empty()).unwrap_or(true));
    let has_text = obj.get("text").is_some_and(Value::is_string);
    if has_base64 && !has_text {
        return Err(BINARY_ERROR.to_string());
    }
    obj.remove("base64Data");
    let stripped = Value::Object(obj);
    if was_string {
        serde_json::to_string(&stripped)
            .map(Value::String)
            .map_err(|_| PRIVACY_ERROR.to_string())
    } else {
        Ok(stripped)
    }
}

/// Port of `redactModelPrompt` (`modelPrivacy.ts:118-240`):
/// Single-batch semantic-only redaction across system/user/assistant/tool parts,
/// discovering secrets in late-injected OpenAI `reasoning_content`, stripping
/// `base64Data` duplicates from `read_attachment`, enforcing `BINARY_ERROR` and
/// `SIGNED_REASONING_ERROR`.
pub async fn redact_model_prompt(
    messages: &[ModelMessage],
    privacy: &ModelPrivacy,
    assistant_fields: &[Option<OpenAiChatAssistantFields>],
) -> Result<Vec<ModelMessage>, String> {
    if !privacy.enabled {
        privacy.transform(PrivacyOperation::Redact, json!([])).await?;
        return Ok(messages.to_vec());
    }

    enum SlotTarget {
        Ignore,
        SystemMsg { msg_idx: usize },
        PartField { msg_idx: usize, part_idx: usize, key: String },
        FileTextData { msg_idx: usize, part_idx: usize },
        FileUtf8Bytes { msg_idx: usize, part_idx: usize },
        ToolOutputField { msg_idx: usize, part_idx: usize, key: String },
        SignedReasoningCheck { original: String },
    }

    let mut prompt = messages.to_vec();
    let mut values: Vec<Value> = Vec::new();
    let mut targets: Vec<SlotTarget> = Vec::new();

    for entry in assistant_fields.iter().flatten() {
        if let Some(rc) = &entry.reasoning_content {
            values.push(Value::String(rc.clone()));
            targets.push(SlotTarget::Ignore);
        }
    }

    for (msg_idx, msg) in prompt.iter_mut().enumerate() {
        if msg.role == "system" {
            if let ModelMessageContent::Text(ref text) = msg.content {
                values.push(Value::String(text.clone()));
                targets.push(SlotTarget::SystemMsg { msg_idx });
            }
            continue;
        }
        let ModelMessageContent::Parts(ref mut parts) = msg.content else {
            if let ModelMessageContent::Text(ref text) = msg.content {
                values.push(Value::String(text.clone()));
                targets.push(SlotTarget::SystemMsg { msg_idx });
            }
            continue;
        };

        for (part_idx, part) in parts.iter_mut().enumerate() {
            let Some(obj) = part.as_object_mut() else {
                return Err(PRIVACY_ERROR.to_string());
            };
            let kind = obj
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            match kind.as_str() {
                "text" => {
                    if let Some(v) = obj.get("text") {
                        values.push(v.clone());
                        targets.push(SlotTarget::PartField {
                            msg_idx,
                            part_idx,
                            key: "text".into(),
                        });
                    }
                }
                "reasoning" => {
                    let has_provider_opts = obj
                        .get("providerOptions")
                        .is_some_and(|v| !v.is_null());
                    if has_provider_opts {
                        let original = obj
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        values.push(Value::String(original.clone()));
                        targets.push(SlotTarget::SignedReasoningCheck { original });
                    } else if let Some(v) = obj.get("text") {
                        values.push(v.clone());
                        targets.push(SlotTarget::PartField {
                            msg_idx,
                            part_idx,
                            key: "text".into(),
                        });
                    }
                }
                "file" => {
                    let media_type = obj
                        .get("mediaType")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let Some(data_obj) = obj.get("data").and_then(Value::as_object) else {
                        return Err(BINARY_ERROR.to_string());
                    };
                    if !is_text_media_type(media_type) {
                        return Err(BINARY_ERROR.to_string());
                    }
                    let data_type = data_obj.get("type").and_then(Value::as_str).unwrap_or_default();
                    if data_type == "text" {
                        let Some(text) = data_obj.get("text").and_then(Value::as_str) else {
                            return Err(BINARY_ERROR.to_string());
                        };
                        values.push(Value::String(text.to_string()));
                        targets.push(SlotTarget::FileTextData { msg_idx, part_idx });
                    } else if data_type == "data" {
                        let Some(b64) = data_obj.get("data").and_then(Value::as_str) else {
                            return Err(BINARY_ERROR.to_string());
                        };
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|_| BINARY_ERROR.to_string())?;
                        let text = String::from_utf8(bytes)
                            .map_err(|_| BINARY_ERROR.to_string())?;
                        values.push(Value::String(text));
                        targets.push(SlotTarget::FileUtf8Bytes { msg_idx, part_idx });
                    } else {
                        return Err(BINARY_ERROR.to_string());
                    }
                    if let Some(fname) = obj.get("filename") {
                        values.push(fname.clone());
                        targets.push(SlotTarget::PartField {
                            msg_idx,
                            part_idx,
                            key: "filename".into(),
                        });
                    }
                }
                "tool-call" => {
                    if let Some(v) = obj.get("input") {
                        values.push(v.clone());
                        targets.push(SlotTarget::PartField {
                            msg_idx,
                            part_idx,
                            key: "input".into(),
                        });
                    }
                }
                "tool-result" => {
                    let tool_name = obj
                        .get("toolName")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let Some(output_obj) = obj.get_mut("output").and_then(Value::as_object_mut) else {
                        return Err(PRIVACY_ERROR.to_string());
                    };
                    let out_type = output_obj
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    match out_type.as_str() {
                        "text" | "json" | "error-text" | "error-json" => {
                            if tool_name == "read_attachment" {
                                if let Some(val) = output_obj.remove("value") {
                                    let cleaned = text_only_attachment(val)?;
                                    output_obj.insert("value".into(), cleaned);
                                }
                            }
                            if let Some(val) = output_obj.get("value") {
                                values.push(val.clone());
                                targets.push(SlotTarget::ToolOutputField {
                                    msg_idx,
                                    part_idx,
                                    key: "value".into(),
                                });
                            }
                        }
                        "execution-denied" => {
                            if let Some(val) = output_obj.get("reason") {
                                values.push(val.clone());
                                targets.push(SlotTarget::ToolOutputField {
                                    msg_idx,
                                    part_idx,
                                    key: "reason".into(),
                                });
                            }
                        }
                        _ => return Err(PRIVACY_ERROR.to_string()),
                    }
                }
                "tool-approval-response" => {
                    if let Some(v) = obj.get("reason") {
                        values.push(v.clone());
                        targets.push(SlotTarget::PartField {
                            msg_idx,
                            part_idx,
                            key: "reason".into(),
                        });
                    }
                }
                _ => return Err(BINARY_ERROR.to_string()),
            }
        }
    }

    let redacted_val = privacy
        .transform(PrivacyOperation::Redact, Value::Array(values))
        .await?;
    let Some(redacted_arr) = redacted_val.as_array() else {
        return Err(PRIVACY_ERROR.to_string());
    };
    if redacted_arr.len() != targets.len() {
        return Err(PRIVACY_ERROR.to_string());
    }

    for (val, target) in redacted_arr.iter().zip(targets.into_iter()) {
        match target {
            SlotTarget::Ignore => {}
            SlotTarget::SystemMsg { msg_idx } => {
                let s = val.as_str().ok_or_else(|| PRIVACY_ERROR.to_string())?;
                prompt[msg_idx].content = ModelMessageContent::Text(s.to_string());
            }
            SlotTarget::PartField { msg_idx, part_idx, key } => {
                if let ModelMessageContent::Parts(parts) = &mut prompt[msg_idx].content {
                    if let Some(obj) = parts[part_idx].as_object_mut() {
                        obj.insert(key, val.clone());
                    }
                }
            }
            SlotTarget::FileTextData { msg_idx, part_idx } => {
                let s = val.as_str().ok_or_else(|| PRIVACY_ERROR.to_string())?;
                if let ModelMessageContent::Parts(parts) = &mut prompt[msg_idx].content {
                    if let Some(obj) = parts[part_idx].as_object_mut() {
                        obj.insert("data".into(), json!({ "type": "text", "text": s }));
                    }
                }
            }
            SlotTarget::FileUtf8Bytes { msg_idx, part_idx } => {
                let s = val.as_str().ok_or_else(|| PRIVACY_ERROR.to_string())?;
                let encoded = base64::engine::general_purpose::STANDARD.encode(s.as_bytes());
                if let ModelMessageContent::Parts(parts) = &mut prompt[msg_idx].content {
                    if let Some(obj) = parts[part_idx].as_object_mut() {
                        obj.insert("data".into(), json!({ "type": "data", "data": encoded }));
                    }
                }
            }
            SlotTarget::ToolOutputField { msg_idx, part_idx, key } => {
                if let ModelMessageContent::Parts(parts) = &mut prompt[msg_idx].content {
                    if let Some(out) = parts[part_idx]
                        .as_object_mut()
                        .and_then(|o| o.get_mut("output"))
                        .and_then(Value::as_object_mut)
                    {
                        out.insert(key, val.clone());
                    }
                }
            }
            SlotTarget::SignedReasoningCheck { original } => {
                let redacted_str = val.as_str().unwrap_or_default();
                if redacted_str != original {
                    return Err(SIGNED_REASONING_ERROR.to_string());
                }
            }
        }
    }

    Ok(prompt)
}

/// Port of `splitSafeText` (`modelPrivacy.ts:258-270`):
/// Holds only a possible partial `[NC_...` token suffix across stream chunks.
pub fn split_safe_text(text: &str) -> Result<(&str, &str), String> {
    if let Some(start) = text.rfind(TOKEN_PREFIX) {
        if !text[start..].contains(']') {
            if text.len() - start > 256 {
                return Err(PRIVACY_ERROR.to_string());
            }
            return Ok((&text[..start], &text[start..]));
        }
    }
    for len in (1..TOKEN_PREFIX.len()).rev() {
        let prefix = &TOKEN_PREFIX[..len];
        if text.ends_with(prefix) {
            let split_at = text.len() - len;
            return Ok((&text[..split_at], &text[split_at..]));
        }
    }
    Ok((text, ""))
}

/// Streaming delta restorer corresponding to `createModelPrivacyMiddleware().wrapStream`
/// (`modelPrivacy.ts:299-331`).
pub struct ModelPrivacyStreamFilter {
    pub(super) privacy: ModelPrivacy,
    pub(super) pending_by_id: HashMap<String, String>,
}

impl ModelPrivacyStreamFilter {
    pub fn new(privacy: ModelPrivacy) -> Self {
        Self {
            privacy,
            pending_by_id: HashMap::new(),
        }
    }

    pub async fn verify_before_stream(&self) -> Result<(), String> {
        self.privacy.transform(PrivacyOperation::Restore, json!([])).await?;
        Ok(())
    }

    pub async fn on_text_delta(&mut self, stream_id: &str, delta: &str) -> Result<String, String> {
        if !self.privacy.enabled {
            return Ok(delta.to_string());
        }
        let mut combined = self
            .pending_by_id
            .remove(stream_id)
            .unwrap_or_default();
        combined.push_str(delta);
        let (safe, suffix) = split_safe_text(&combined)?;
        let safe_owned = safe.to_string();
        if !suffix.is_empty() {
            self.pending_by_id
                .insert(stream_id.to_string(), suffix.to_string());
        }
        if safe_owned.is_empty() {
            return Ok(String::new());
        }
        let restored = self
            .privacy
            .transform(PrivacyOperation::Restore, Value::String(safe_owned))
            .await?;
        restored
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| PRIVACY_ERROR.to_string())
    }

    pub async fn flush(&mut self, stream_id: Option<&str>) -> Result<Vec<(String, String)>, String> {
        if !self.privacy.enabled {
            return Ok(Vec::new());
        }
        let keys: Vec<String> = match stream_id {
            Some(id) => self
                .pending_by_id
                .remove(id)
                .map(|t| vec![(id.to_string(), t)])
                .unwrap_or_default()
                .into_iter()
                .map(|(k, v)| {
                    self.pending_by_id.insert(k.clone(), v);
                    k
                })
                .collect(),
            None => self.pending_by_id.keys().cloned().collect(),
        };
        let mut out = Vec::new();
        for key in keys {
            if let Some(text) = self.pending_by_id.remove(&key) {
                if !text.is_empty() {
                    let restored = self
                        .privacy
                        .transform(PrivacyOperation::Restore, Value::String(text))
                        .await?;
                    let s = restored
                        .as_str()
                        .ok_or_else(|| PRIVACY_ERROR.to_string())?
                        .to_string();
                    out.push((key, s));
                }
            }
        }
        Ok(out)
    }

    /// Port of `restoreToolCall` (`modelPrivacy.ts:242-255`):
    /// Enforces `RestoreStrict` on tool-call arguments so unknown tokens cannot execute.
    pub async fn restore_tool_call_input(&self, raw_json: &str) -> Result<String, String> {
        if !self.privacy.enabled {
            return Ok(raw_json.to_string());
        }
        let Ok(parsed) = serde_json::from_str::<Value>(raw_json) else {
            return Ok(raw_json.to_string());
        };
        let restored = self
            .privacy
            .transform(PrivacyOperation::RestoreStrict, parsed)
            .await?;
        serde_json::to_string(&restored).map_err(|_| PRIVACY_ERROR.to_string())
    }
}

/// Port of `redactOpenAIChatAssistantFields` (`modelPrivacy.ts:344-361`).
pub async fn redact_openai_chat_assistant_fields(
    fields: &[Option<OpenAiChatAssistantFields>],
    privacy: &ModelPrivacy,
) -> Result<Vec<Option<OpenAiChatAssistantFields>>, String> {
    if !privacy.enabled {
        privacy.transform(PrivacyOperation::Redact, json!([])).await?;
        return Ok(fields.to_vec());
    }
    let text: Vec<Value> = fields
        .iter()
        .map(|entry| match entry.as_ref().and_then(|e| e.reasoning_content.as_ref()) {
            Some(s) => Value::String(s.clone()),
            None => Value::Null,
        })
        .collect();
    let redacted = privacy
        .transform(PrivacyOperation::Redact, Value::Array(text))
        .await?;
    let Some(arr) = redacted.as_array() else {
        return Err(PRIVACY_ERROR.to_string());
    };
    if arr.len() != fields.len() {
        return Err(PRIVACY_ERROR.to_string());
    }
    let mut out = Vec::with_capacity(fields.len());
    for (entry, val) in fields.iter().zip(arr.iter()) {
        if entry.as_ref().and_then(|e| e.reasoning_content.as_ref()).is_none() {
            out.push(entry.clone());
            continue;
        }
        let Some(s) = val.as_str() else {
            return Err(PRIVACY_ERROR.to_string());
        };
        let mut cloned = entry.clone().unwrap_or_default();
        cloned.reasoning_content = Some(s.to_string());
        out.push(Some(cloned));
    }
    Ok(out)
}

