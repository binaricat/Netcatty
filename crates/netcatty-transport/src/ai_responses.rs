//! OpenAI Responses transport. Every turn is stateless and replays scoped encrypted reasoning inline.
use super::*;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub(super) struct Stream {
    items: BTreeMap<u64, Value>,
    displayed: HashSet<u64>,
    summaries: HashSet<u64>,
    terminal: bool,
    incomplete: bool,
}
impl Stream {
    pub(super) fn reasoning_parts(&self) -> impl Iterator<Item = Value> + '_ {
        self.items.values().filter_map(reasoning_part)
    }
    pub(super) fn replace_text(&mut self, mut text: &str) {
        for item in self.items.values_mut().filter(|item| item["type"] == "message") {
            item["content"] = json!([{"type":"output_text","text":text}]);
            text = "";
        }
    }
}
pub(super) fn reasoning_part(item: &Value) -> Option<Value> {
    if item["type"] != "reasoning" {
        return None;
    }
    let encrypted = item["encrypted_content"].as_str().filter(|s| !s.is_empty())?;
    let mut options = json!({"reasoningEncryptedContent":encrypted});
    if let Some(id) = item["id"].as_str() {
        options["itemId"] = json!(id);
    }
    Some(json!({"text":summary(item),"providerOptions":{"openai":options}}))
}
fn summary(item: &Value) -> String {
    item["summary"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
pub(super) fn replay_reasoning(continuation: &Value, source: &Value) -> Vec<Value> {
    if continuation["source"] != *source
        || continuation["openAIChatAssistantFields"]
            .as_object()
            .is_some_and(|v| !v.is_empty())
    {
        return Vec::new();
    }
    let mut items = Vec::<Value>::new();
    let mut by_id = std::collections::HashMap::<&str, usize>::new();
    for part in continuation["reasoningParts"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let options = &part["providerOptions"]["openai"];
        let id = options["itemId"].as_str().filter(|s| !s.is_empty());
        let encrypted = options["reasoningEncryptedContent"]
            .as_str()
            .filter(|s| !s.is_empty());
        let text = part["text"].as_str().unwrap_or_default();
        if let Some(id) = id {
            let index = *by_id.entry(id).or_insert_with(|| {
                items.push(json!({"type":"reasoning","id":id,"summary":[]}));
                items.len() - 1
            });
            if !text.is_empty() {
                items[index]["summary"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type":"summary_text","text":text}));
            }
            if let Some(encrypted) = encrypted {
                items[index]["encrypted_content"] = json!(encrypted);
            }
        } else if let Some(encrypted) = encrypted {
            items.push(input_reasoning(None, encrypted, text));
        }
    }
    items.retain(|item| item["encrypted_content"].is_string());
    items
}

fn input_reasoning(id: Option<&str>, encrypted: &str, summary: &str) -> Value {
    let summary = if summary.is_empty() {
        Vec::new()
    } else {
        vec![json!({"type":"summary_text","text":summary})]
    };
    let mut item = json!({"type":"reasoning","encrypted_content":encrypted,"summary":summary});
    if let Some(id) = id {
        item["id"] = json!(id);
    }
    item
}

pub(super) fn openai_capabilities(req: &AiTurnRequest, explicit: bool) -> (bool, bool) {
    use netcatty_domain::model_reasoning::Reasoning;
    let effort = match &req.reasoning {
        Some(Reasoning::OpenAi(effort)) => Some(effort.as_str()),
        _ => None,
    };
    // @ai-sdk/openai's native Responses adapter chooses developer messages and
    // sampling parameters from the underlying model, including explicit proxy overrides.
    let id = req.model.as_str();
    let reasoning_model = id.starts_with("o1")
        || id.starts_with("o3")
        || id.starts_with("o4-mini")
        || (id.starts_with("gpt-5") && !id.starts_with("gpt-5-chat"))
        || (explicit && effort.is_some_and(|e| e != "none"));
    let accepts_sampling = !reasoning_model
        || (effort == Some("none")
            && [
                "gpt-5.1", "gpt-5.2", "gpt-5.3", "gpt-5.4", "gpt-5.5", "gpt-5.6",
            ]
            .iter()
            .any(|prefix| id.starts_with(prefix)));
    (reasoning_model, accepts_sampling)
}

pub(super) fn body(
    req: &AiTurnRequest,
    config: &crate::AiResponsesConfig,
    rounds: &[ToolRound],
    omit_images: bool,
    top_p: Option<f64>,
) -> Value {
    let (reasoning_model, accepts_sampling) = openai_capabilities(req, config.explicit_reasoning_effort);
    let mut input = Vec::new();
    if let Some(sys) = &req.system_prompt {
        input.push(json!({"role":if reasoning_model {"developer"} else {"system"},"content":sys}));
    }
    for message in &req.messages {
        if history::append(req,message,&mut input) {continue;}
        if message.role == "assistant" {
            if let Some(meta) = &message.provider_continuation {
                input.extend(replay_reasoning(meta, &config.source));
            }
            if !message.content.is_empty() {
                input.push(json!({"role":"assistant","content":[{"type":"output_text","text":message.content}]}));
            }
            continue;
        }
        if message.role == "tool" {
            if let Some(id) = &message.tool_call_id {
                input.push(
                    json!({"type":"function_call_output","call_id":id,"output":message.content}),
                );
            }
            continue;
        }
        let mut content = Vec::new();
        if !message.content.is_empty() {
            content.push(json!({"type":"input_text","text":message.content}));
        }
        for f in &message.files {
            let part = if let Some(text) = f.request_placeholder(omit_images) {
                json!({"type":"input_text","text":text})
            } else {
                json!({"type":"input_image","image_url":format!("data:{};base64,{}",f.media_type,f.base64_data)})
            };
            content.push(part);
        }
        input.push(json!({"role":message.role,"content":content}));
    }
    for round in rounds {
        let mut calls = round.output.calls.iter();
        for item in round.output.responses.items.values() {
            match item["type"].as_str() {
                Some("reasoning") => {
                    if let Some(encrypted) =
                        item["encrypted_content"].as_str().filter(|s| !s.is_empty())
                    {
                        input.push(input_reasoning(
                            item["id"].as_str(),
                            encrypted,
                            &summary(item),
                        ));
                    }
                }
                Some("message") => {
                    let text = item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|part| {
                            part["text"].as_str().or_else(|| part["refusal"].as_str())
                        })
                        .collect::<Vec<_>>()
                        .join("");
                    if !text.is_empty() {
                        input.push(json!({"role":"assistant","content":[{"type":"output_text","text":text}]}));
                    }
                }
                Some("function_call") => {
                    if let Some((id,name,args))=calls.next() {
                        input.push(json!({"type":"function_call","name":name,"call_id":id,"arguments":args}));
                    }
                }
                _ => {}
            }
        }
        for (index, ((id, _, _), (result, _))) in round.output.calls.iter().zip(&round.results).enumerate() {
            let result = round.output.screens.get(&index).map_or_else(|| json!(result), |f| f.responses(result));
            input.push(json!({"type":"function_call_output","call_id":id,"output":result}));
        }
    }
    let mut result = json!({"model":req.model,"input":input,"stream":true,"store":false,"include":["reasoning.encrypted_content"]});
    if !req.tools.is_empty() {
        result["tools"]=json!(req.tools.iter().map(|t|json!({"type":"function","name":t.name,"description":t.description,"parameters":t.parameters_schema})).collect::<Vec<_>>());
    }
    if let Some(max) = req.max_tokens {
        result["max_output_tokens"] = json!(max);
    }
    if let Some(netcatty_domain::model_reasoning::Reasoning::OpenAi(effort)) = req.reasoning.as_ref().filter(|_| reasoning_model) {
        let mut options = json!({"effort":effort});
        if effort != "none" {
            options["summary"] = json!("detailed");
        }
        result["reasoning"] = options;
    }
    if let Some(temperature) = req.temperature.filter(|_| accepts_sampling) {
        result["temperature"] = json!(temperature);
    }
    if let Some(p) = top_p.filter(|_| accepts_sampling) {
        result["top_p"] = json!(p);
    }
    result
}
pub(super) async fn event(
    v: &Value,
    out: &mut StepOutput,
    tx: &async_channel::Sender<AiStreamChunk>,
) -> Result<bool, TransportError> {
    let index = v["output_index"].as_u64().unwrap_or(0);
    match v["type"].as_str() {
        Some("response.output_text.delta" | "response.refusal.delta") => {
            if let Some(text) = v["delta"].as_str() {
                out.responses.displayed.insert(index);
                out.text.push_str(text);
                let _ = tx.send(AiStreamChunk::TextDelta(text.into())).await;
            }
        }
        Some("response.reasoning_summary_text.delta" | "response.reasoning_text.delta") => {
            if let Some(text) = v["delta"].as_str() {
                out.responses.summaries.insert(index);
                let _ = tx.send(AiStreamChunk::ReasoningDelta(text.into())).await;
            }
        }
        Some("response.output_item.added" | "response.output_item.done") => {
            if v["item"].is_object() {
                out.responses.items.insert(index, v["item"].clone());
            }
        }
        Some("response.function_call_arguments.delta") => {
            if let Some(args) = v["delta"].as_str() {
                if let Some(item) = out.responses.items.get_mut(&index) {
                    let mut buffer = item["arguments"].as_str().unwrap_or_default().to_owned();
                    buffer.push_str(args);
                    item["arguments"] = json!(buffer);
                }
            }
        }
        Some("response.function_call_arguments.done") => {
            if let (Some(args), Some(item)) =
                (v["arguments"].as_str(), out.responses.items.get_mut(&index))
            {
                item["arguments"] = json!(args);
            }
        }
        Some("response.completed" | "response.incomplete") => {
            let response = &v["response"];
            out.finish_reason = super::TitleFinishReason::responses(response);
            out.responses.terminal = true;
            out.responses.incomplete = v["type"] == "response.incomplete";
            if let Some(items) = response["output"].as_array() {
                for (idx, item) in items.iter().enumerate() {
                    out.responses.items.insert(idx as u64, item.clone());
                }
            }
            if let Some(u) = response.get("usage").filter(|u| u.is_object()) {
                out.usage.observe(AiProviderKind::OpenAi,&json!({"usage":{"prompt_tokens":u["input_tokens"],"completion_tokens":u["output_tokens"],"total_tokens":u["total_tokens"],"prompt_tokens_details":u["input_tokens_details"],"completion_tokens_details":u["output_tokens_details"]}}));
            }
        }
        Some("response.failed" | "error") => {
            let message = v["response"]["error"]["message"]
                .as_str()
                .or_else(|| v["message"].as_str())
                .unwrap_or("Responses request failed");
            return Err(TransportError::Protocol(message.into()));
        }
        _ => {}
    }
    Ok(out.responses.terminal)
}
pub(super) async fn finish(
    out: &mut StepOutput,
    tx: &async_channel::Sender<AiStreamChunk>,
) -> Result<(), TransportError> {
    if !out.responses.terminal {
        return Err(TransportError::Protocol(
            "Responses stream ended before completion".into(),
        ));
    }
    for (idx, item) in &out.responses.items {
        match item["type"].as_str() {
            Some("message") if !out.responses.displayed.contains(idx) => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if let Some(text) = part["text"].as_str().or_else(|| part["refusal"].as_str()) {
                        out.text.push_str(text);
                        let _ = tx.send(AiStreamChunk::TextDelta(text.into())).await;
                    }
                }
            }
            Some("reasoning") if !out.responses.summaries.contains(idx) => {
                let text = summary(item);
                if !text.is_empty() {
                    let _ = tx.send(AiStreamChunk::ReasoningDelta(text)).await;
                }
            }
            Some("function_call") if !out.responses.incomplete => {
                let (Some(id), Some(name), Some(args)) = (
                    item["call_id"].as_str(),
                    item["name"].as_str(),
                    item["arguments"].as_str(),
                ) else {
                    return Err(TransportError::Protocol(
                        "Incomplete function call in Responses stream".into(),
                    ));
                };
                out.calls.push((id.into(), name.into(), args.into()));
                let _ = tx
                    .send(AiStreamChunk::ToolCall {
                        id: id.into(),
                        name: name.into(),
                        arguments_json: args.into(),
                    })
                    .await;
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn incomplete_or_failed_response_never_dispatches_a_partial_function() {
        let (tx, rx) = async_channel::unbounded();
        let mut output = StepOutput::default();
        let call = json!({"type":"function_call","call_id":"partial","name":"list_attachments","arguments":"{"});
        event(
            &json!({"type":"response.output_item.added","output_index":1,"item":call}),
            &mut output,
            &tx,
        )
        .await
        .unwrap();
        assert!(finish(&mut output, &tx).await.is_err());
        assert!(event(&json!({"type":"response.incomplete","response":{"output":[
            {"type":"message","content":[{"type":"output_text","text":"partial reply"}]},call
        ]}}),&mut output,&tx).await.unwrap());
        finish(&mut output, &tx).await.unwrap();
        assert_eq!(output.text, "partial reply");
        assert!(output.calls.is_empty());
        assert!(matches!(rx.try_recv(),Ok(AiStreamChunk::TextDelta(s)) if s=="partial reply"));
        assert!(rx.try_recv().is_err());
        let err = event(
            &json!({"type":"response.failed","response":{"error":{"message":"fixture failure"}}}),
            &mut StepOutput::default(),
            &tx,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("fixture failure"));
    }

    #[test]
    fn reasoning_requests_match_the_bundled_openai_adapter() {
        use netcatty_domain::model_reasoning::Reasoning;
        // Captured with the Electron checkout's createOpenAI().responses(model).doGenerate().
        let cases = [
            (
                "gpt-5.5",
                Some("high"),
                false,
                "developer",
                None,
                json!({"effort":"high","summary":"detailed"}),
            ),
            (
                "gpt-5.5",
                Some("none"),
                false,
                "developer",
                Some(0.4),
                json!({"effort":"none"}),
            ),
            (
                "custom-model",
                Some("high"),
                true,
                "developer",
                None,
                json!({"effort":"high","summary":"detailed"}),
            ),
            ("gpt-4o", None, false, "system", Some(0.4), Value::Null),
        ];
        for (model, effort, force, role, temperature, expected) in cases {
            let mut req: AiTurnRequest = serde_json::from_value(json!({
                "provider":"open-ai-compatible","baseUrl":"http://fixture.invalid/v1","apiKey":"fixture",
                "model":model,"systemPrompt":"system","messages":[],"tools":[],"permissionMode":"observer","temperature":0.4
            })).unwrap();
            req.reasoning = effort.map(|e| Reasoning::OpenAi(e.to_string()));
            let config = crate::AiResponsesConfig {
                source: Value::Null,
                explicit_reasoning_effort: force,
            };
            let value = body(&req, &config, &[], false, Some(0.));
            assert_eq!(value.get("top_p"), temperature.map(|_| json!(0.)).as_ref());
            assert_eq!(value["input"][0]["role"], role);
            assert_eq!(value["reasoning"], expected);
            assert_eq!(
                value["temperature"]
                    .as_f64()
                    .map(|v| (v * 10.).round() as i32),
                temperature.map(|t: f64| (t * 10.).round() as i32)
            );
        }
    }

    #[test]
    fn responses_sends_selected_images_and_document_notices_in_order() {
        let req: AiTurnRequest = serde_json::from_value(json!({
            "provider":"open-ai","baseUrl":"http://fixture.invalid/v1","apiKey":"fixture","model":"gpt-5",
            "messages":[{"role":"user","content":"请阅读","files":[
                {"filename":"猫.pdf","mediaType":"application/pdf","base64Data":"JVBERg=="},
                {"filename":"photo.png","mediaType":"image/png","base64Data":"aW1hZ2U="},
                {"filename":"empty.txt","mediaType":"text/plain","base64Data":""}
            ]}],"tools":[],"permissionMode":"observer"
        })).unwrap();
        let config = crate::AiResponsesConfig { source: Value::Null, explicit_reasoning_effort: false };
        let value = body(&req, &config, &[], false, None);
        assert_eq!(value["input"][0]["content"], json!([
            {"type":"input_text","text":"请阅读"},
            {"type":"input_text","text":"[file attachment omitted to keep the AI request small: filename=猫.pdf, mediaType=application/pdf, 8 chars]"},
            {"type":"input_image","image_url":"data:image/png;base64,aW1hZ2U="},
            {"type":"input_text","text":"[file attachment omitted to keep the AI request small: filename=empty.txt, mediaType=text/plain, 0 chars]"}
        ]));
        let compact = body(&req, &config, &[], true, None);
        let compact = &compact["input"][0]["content"];
        assert_eq!(compact[2], json!({"type":"input_text","text":
            "[file attachment omitted to keep the AI request small: mediaType=image/png, 8 chars]"}));
        for index in [0, 1, 3] {
            assert_eq!(compact[index], value["input"][0]["content"][index]);
        }
        assert!(!compact.to_string().contains("aW1hZ2U="));
    }

    #[test]
    fn persisted_reasoning_is_private_to_its_config_type_and_model() {
        let source = json!({"providerConfigId":"local","providerType":"custom","modelId":"m"});
        let meta = json!({"source":source,"reasoningParts":[{"text":"public summary","providerOptions":{"openai":{"itemId":"rs_fixture","reasoningEncryptedContent":"sealed"}}}]});
        let parts = replay_reasoning(&meta, &source);
        assert_eq!(parts[0]["summary"][0]["text"], "public summary");
        for field in ["providerConfigId", "providerType", "modelId"] {
            let mut other = source.clone();
            other[field] = json!("different");
            assert!(replay_reasoning(&meta, &other).is_empty());
        }
    }
}
