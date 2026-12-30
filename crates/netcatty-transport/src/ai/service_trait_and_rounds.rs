use super::*;

#[async_trait]
impl AiService for CattyAiService {
    async fn stream_turn(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        let executor = self.tool_executor.read().clone();
        self.stream_turn_with_executor(request, cancel, executor)
            .await
    }

    async fn list_models(&self, provider_id: &str) -> Result<Vec<AiModelInfo>, TransportError> {
        let models = match provider_id {
            "anthropic" => vec![
                AiModelInfo {
                    id: "claude-sonnet-4-20250514".into(),
                    name: "Claude Sonnet 4".into(),
                    provider: AiProviderKind::Anthropic,
                },
                AiModelInfo {
                    id: "claude-opus-4-20250514".into(),
                    name: "Claude Opus 4".into(),
                    provider: AiProviderKind::Anthropic,
                },
            ],
            "gemini" | "google-gemini" => vec![
                AiModelInfo {
                    id: "gemini-2.5-pro".into(),
                    name: "Gemini 2.5 Pro".into(),
                    provider: AiProviderKind::GoogleGemini,
                },
                AiModelInfo {
                    id: "gemini-2.5-flash".into(),
                    name: "Gemini 2.5 Flash".into(),
                    provider: AiProviderKind::GoogleGemini,
                },
            ],
            _ => vec![
                AiModelInfo {
                    id: "gpt-4.1".into(),
                    name: "GPT-4.1".into(),
                    provider: AiProviderKind::OpenAi,
                },
                AiModelInfo {
                    id: "o4-mini".into(),
                    name: "o4-mini".into(),
                    provider: AiProviderKind::OpenAi,
                },
            ],
        };
        Ok(models)
    }

    async fn list_mcp_tools(&self) -> Result<Vec<McpToolSpec>, TransportError> {
        let servers: Vec<McpServerConfig> = self.mcp_servers.read().values().cloned().collect();
        let mut all_tools = Vec::new();
        for server in servers {
            let server_name = match &server {
                McpServerConfig::Stdio { name, .. } | McpServerConfig::Http { name, .. } => {
                    name.clone()
                }
            };
            let result = mcp_jsonrpc_call(&self.client, &server, "tools/list", json!({})).await?;
            if let Some(arr) = result.get("tools").and_then(Value::as_array) {
                for t in arr {
                    if let Some(name) = t.get("name").and_then(Value::as_str) {
                        all_tools.push(McpToolSpec {
                            server: server_name.clone(),
                            name: name.to_string(),
                            description: t
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            input_schema: t
                                .get("inputSchema")
                                .cloned()
                                .unwrap_or_else(|| json!({})),
                        });
                    }
                }
            }
        }
        Ok(all_tools)
    }

    async fn invoke_mcp_tool(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<Value, TransportError> {
        let cfg = self
            .mcp_servers
            .read()
            .get(server)
            .cloned()
            .ok_or_else(|| TransportError::Io(format!("MCP server '{server}' not registered")))?;
        let mut res = mcp_jsonrpc_call(
            &self.client,
            &cfg,
            "tools/call",
            json!({ "name": tool, "arguments": args }),
        )
        .await?;
        if self.redact_mcp_output {
            redact_json_strings(&mut res);
        }
        Ok(res)
    }
}

pub(super) fn redact_json_strings(val: &mut Value) {
    match val {
        Value::String(s) => *s = redact_sensitive_mcp_output(s),
        Value::Array(arr) => {
            for item in arr {
                redact_json_strings(item);
            }
        }
        Value::Object(map) => {
            for (_, v) in map.iter_mut() {
                redact_json_strings(v);
            }
        }
        _ => {}
    }
}

#[derive(Default)]
pub(super) struct StepOutput {
    pub(super) finish_reason: TitleFinishReason,
    pub(super) screens: std::collections::BTreeMap<usize, DesktopFrame>,
    pub(super) usage: usage::StepUsage,
    pub(super) calls: Vec<(String, String, String)>,
    pub(super) text: String,
    pub(super) openai_reasoning_content: String,
    pub(super) gemini_parts: Vec<Value>,
    pub(super) anthropic_thinking: std::collections::BTreeMap<u64, Value>,
    pub(super) responses:responses::Stream,
}

pub(super) struct ToolRound {
    pub(super) output: StepOutput,
    pub(super) results: Vec<(String, bool)>,
    pub(super) steering: Vec<String>,
}

impl ToolRound {
    pub(super) fn append_to(&self, provider: AiProviderKind, messages: &mut Vec<Value>) {
        let calls = &self.output.calls;
        match provider {
            AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => {
                let tools: Vec<_> = calls.iter().map(|(id,name,args)| json!({"id":id,"type":"function","function":{"name":name,"arguments":args}})).collect();
                let text = (!self.output.text.is_empty()).then_some(self.output.text.as_str());
                let mut assistant = json!({"role":"assistant","content":text,"tool_calls":tools});
                if !self.output.openai_reasoning_content.is_empty() {
                    assistant["reasoning_content"] =
                        Value::String(self.output.openai_reasoning_content.clone());
                }
                messages.push(assistant);
                for ((id, _, _), (content, _)) in calls.iter().zip(&self.results) {
                    messages.push(json!({"role":"tool","tool_call_id":id,"content":content}));
                }
                for frame in self.output.screens.values() {
                    messages.push(frame.chat_message());
                }
                for steered in &self.steering {
                    messages.push(json!({"role":"user","content":steered}));
                }
            }
            AiProviderKind::Anthropic => {
                let mut assistant:Vec<Value> = self.output.anthropic_thinking.values().cloned().collect();
                if !self.output.text.is_empty() {
                    assistant.push(json!({"type":"text","text":self.output.text}));
                }
                let mut user = Vec::new();
                for ((id, name, args), (content, error)) in calls.iter().zip(&self.results) {
                    assistant.push(json!({"type":"tool_use","id":id,"name":name,"input":serde_json::from_str::<Value>(args).unwrap_or_else(|_|json!({}))}));
                    let content = self.output.screens.get(&user.len()).map_or_else(|| json!(content), |f| f.anthropic(content));
                    user.push(json!({"type":"tool_result","tool_use_id":id,"content":content,"is_error":error}));
                }
                for steered in &self.steering {
                    user.push(json!({"type":"text","text":steered}));
                }
                messages.push(json!({"role":"assistant","content":assistant}));
                messages.push(json!({"role":"user","content":user}));
            }
            AiProviderKind::GoogleGemini => {
                messages.push(json!({"role":"model","parts":self.output.gemini_parts}));
                let mut parts = Vec::new();
                for (call, (result, error)) in self
                    .output
                    .gemini_parts
                    .iter()
                    .filter_map(|p| p.get("functionCall"))
                    .zip(&self.results)
                {
                    let payload = if *error {
                        json!({"error":result})
                    } else {
                        json!({"output":serde_json::from_str::<Value>(result).unwrap_or_else(|_|json!(result))})
                    };
                    let mut response = json!({"name":call["name"],"response":payload});
                    if let Some(id) = call.get("id") {
                        response["id"] = id.clone();
                    }
                    if let Some(frame) = self.output.screens.get(&parts.len()) {
                        response["parts"] = json!([frame.gemini()]);
                    }
                    parts.push(json!({"functionResponse":response}));
                }
                for steered in &self.steering {
                    parts.push(json!({"text":steered}));
                }
                messages.push(json!({"role":"user","parts":parts}));
            }
        }
    }
}

pub(super) fn message_parts(message: &crate::types::AiMessage, provider: AiProviderKind, omit_images: bool) -> Value {
    if message.files.is_empty() && provider != AiProviderKind::GoogleGemini {
        return json!(message.content);
    }
    let google = provider == AiProviderKind::GoogleGemini;
    let mut parts = Vec::new();
    if !message.content.is_empty() || message.files.is_empty() {
        parts.push(if google { json!({"text":message.content}) } else { json!({"type":"text","text":message.content}) });
    }
    for file in &message.files {
        let part = if let Some(text) = file.request_placeholder(omit_images) {
            if google { json!({"text":text}) } else { json!({"type":"text","text":text}) }
        } else {
            match provider {
                AiProviderKind::GoogleGemini => json!({"inlineData":{"mimeType":file.media_type,"data":file.base64_data}}),
                AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible =>
                    json!({"type":"image_url","image_url":{"url":format!("data:{};base64,{}",file.media_type,file.base64_data)}}),
                AiProviderKind::Anthropic => json!({"type":"image","source":{"type":"base64","media_type":file.media_type,"data":file.base64_data}}),
            }
        };
        parts.push(part);
    }
    Value::Array(parts)
}


/// Redact likely credentials from data that is about to become model-visible
/// (`modelSecretRedaction.ts`). The UI still receives the raw tool output; only
/// the copy sent to the provider is masked.
pub(super) fn model_tool_result(name: &str, text: &str) -> String {
    if matches!(name, "terminal_execute" | "snippets_run") {
        if let Ok(value @ Value::Object(_)) = serde_json::from_str::<Value>(text) {
            return secret_redaction::redact_secrets_in_value_for_model(&value, None).to_string();
        }
    }
    secret_redaction::redact_secrets_for_model(text, None)
}

pub(super) fn model_visible_messages(messages: &[crate::types::AiMessage]) -> Vec<crate::types::AiMessage> {
    messages
        .iter()
        .map(|message| {
            let mut copy = message.clone();
            copy.content = secret_redaction::redact_secrets_for_model(&copy.content, None);
            for exchange in copy.exchanges.iter_mut() {
                exchange.result = model_tool_result(&exchange.name, &exchange.result);
                if let Some(text) = exchange.arguments.as_str() {
                    exchange.arguments = serde_json::Value::String(
                        secret_redaction::redact_secrets_for_model(text, None),
                    );
                } else {
                    exchange.arguments = secret_redaction::redact_secrets_in_value_for_model(
                        &exchange.arguments,
                        None,
                    );
                }
            }
            copy
        })
        .collect()
}

