//! Encode saved results as passive conversation history. They never enter the executor.
use super::*;
use crate::AiMessage;

pub(super) fn replay_exchanges(req: &AiTurnRequest, message: &AiMessage) -> bool {
    if req.provider == AiProviderKind::GoogleGemini {
        let model = req.model.to_ascii_lowercase();
        return !(model.contains("gemini-3.")
            || model.contains("gemini-3-")
            || model.ends_with("gemini-3"));
    }
    if let Some(config) = &req.responses_config {
        if let Some(meta) = &message.provider_continuation {
            let parts = meta["reasoningParts"].as_array();
            if let Some(parts) = parts.filter(|p| !p.is_empty()) {
                let same_config = ["providerConfigId", "providerType"]
                    .iter()
                    .all(|k| meta["source"][k] == config.source[k]);
                let chat_fields = meta["openAIChatAssistantFields"]
                    .as_object()
                    .is_some_and(|v| !v.is_empty());
                let incompatible = meta["source"] != config.source || chat_fields;
                let mut encrypted = std::collections::HashSet::new();
                let mut required = std::collections::HashSet::new();
                let mut standalone = false;
                for part in parts {
                    let info = &part["providerOptions"]["openai"];
                    let cipher = info["reasoningEncryptedContent"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty());
                    if let Some(id) = info["itemId"].as_str().filter(|v| !v.is_empty()) {
                        required.insert(id);
                        if cipher {
                            encrypted.insert(id);
                        }
                    } else {
                        standalone |= cipher;
                    }
                }
                return if incompatible {
                    !(standalone || !required.is_empty() || (same_config && !chat_fields))
                } else {
                    (standalone || !required.is_empty()) && required.is_subset(&encrypted)
                };
            }
        }
    }
    true
}

pub(super) fn append(req: &AiTurnRequest, message: &AiMessage, wire: &mut Vec<Value>) -> bool {
    if message.role != "assistant" || message.exchanges.is_empty() {
        return false;
    }
    if let Some(config) = &req.responses_config {
        if let Some(meta) = &message.provider_continuation {
            wire.extend(responses::replay_reasoning(meta, &config.source));
        }
        if !message.content.is_empty() {
            wire.push(json!({"role":"assistant","content":[{"type":"output_text","text":message.content}]}));
        }
        if !replay_exchanges(req, message) {
            return true;
        }
        for call in &message.exchanges {
            wire.push(json!({"type":"function_call","name":call.name,"call_id":call.id,"arguments":call.arguments.to_string()}));
        }
        for call in &message.exchanges {
            wire.push(
                json!({"type":"function_call_output","call_id":call.id,"output":call.result}),
            );
        }
        return true;
    }
    if req.provider == AiProviderKind::GoogleGemini {
        let mut parts = Vec::new();
        if !message.content.is_empty() {
            parts.push(json!({"text":message.content}));
        }
        let mut outputs = Vec::new();
        // Imported Gemini 3 calls without their original signed parts cannot retain the prefix.
        if replay_exchanges(req, message) {
            for call in &message.exchanges {
                parts.push(
                    json!({"functionCall":{"id":call.id,"name":call.name,"args":call.arguments}}),
                );
                outputs.push(json!({"functionResponse":{"id":call.id,"name":call.name,"response":{"name":call.name,"content":call.result}}}));
            }
        }
        if !parts.is_empty() {
            wire.push(json!({"role":"model","parts":parts}));
        }
        if !outputs.is_empty() {
            wire.push(json!({"role":"user","parts":outputs}));
        }
        return true;
    }
    let mut step = StepOutput {
        text: message.content.clone(),
        ..Default::default()
    };
    if req.provider == AiProviderKind::Anthropic {
        if let (Some(config), Some(meta)) = (&req.anthropic_history, &message.provider_continuation)
        {
            if config.source == meta["source"] {
                for (i, part) in meta["reasoningParts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    if let Some(block) = anthropic::replay_block(part, config.strip_signed_history)
                    {
                        step.anthropic_thinking.insert(i as u64, block);
                    }
                }
            }
        }
    }
    let mut results = Vec::new();
    for call in &message.exchanges {
        step.calls.push((
            call.id.clone(),
            call.name.clone(),
            call.arguments.to_string(),
        ));
        results.push((call.result.clone(), call.is_error));
    }
    ToolRound {
        output: step,
        results,
        steering: Vec::new(),
    }
    .append_to(req.provider, wire);
    if req.provider == AiProviderKind::Anthropic {
        if let Some(results) = wire.last_mut().and_then(|r| r["content"].as_array_mut()) {
            for result in results {
                if let Some(row) = result.as_object_mut() {
                    row.remove("is_error");
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(kind: AiProviderKind) -> (AiTurnRequest, AiMessage) {
        let m=serde_json::from_value(json!({"role":"assistant","content":"checking","exchanges":[
            {"id":"call_a","name":"list_attachments","arguments":{},"result":"{\"ok\":true}","isError":false}
        ]})).unwrap();
        let r=serde_json::from_value(json!({"provider":kind,"baseUrl":"","apiKey":"","model":"gemini-2.5-flash","messages":[],"tools":[],"permissionMode":"observer"})).unwrap();
        (r, m)
    }
    #[test]
    fn paired_history_matches_the_bundled_sdks_four_wire_shapes() {
        let (mut r, m) = sample(AiProviderKind::OpenAi);
        let mut wire = Vec::new();
        assert!(append(&r, &m, &mut wire));
        assert_eq!(wire,json!([{"role":"assistant","content":"checking","tool_calls":[{"id":"call_a","type":"function","function":{"name":"list_attachments","arguments":"{}"}}]},{"role":"tool","tool_call_id":"call_a","content":"{\"ok\":true}"}]).as_array().unwrap().clone());
        r.responses_config = Some(crate::AiResponsesConfig {
            source: json!({"modelId":"example"}),
            explicit_reasoning_effort: false,
        });
        wire.clear();
        append(&r, &m, &mut wire);
        assert_eq!(wire,json!([{"role":"assistant","content":[{"type":"output_text","text":"checking"}]},{"type":"function_call","call_id":"call_a","name":"list_attachments","arguments":"{}"},{"type":"function_call_output","call_id":"call_a","output":"{\"ok\":true}"}]).as_array().unwrap().clone());
        r.responses_config = None;
        r.provider = AiProviderKind::Anthropic;
        wire.clear();
        append(&r, &m, &mut wire);
        wire.push(json!({"role":"user","content":[{"type":"text","text":"continue"}]}));
        let wire = anthropic::merge_messages(wire);
        assert_eq!(wire,json!([{"role":"assistant","content":[{"type":"text","text":"checking"},{"type":"tool_use","id":"call_a","name":"list_attachments","input":{}}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"call_a","content":"{\"ok\":true}"},{"type":"text","text":"continue"}]}]).as_array().unwrap().clone());
        r.provider = AiProviderKind::GoogleGemini;
        let mut wire = Vec::new();
        append(&r, &m, &mut wire);
        assert_eq!(wire,json!([{"role":"model","parts":[{"text":"checking"},{"functionCall":{"id":"call_a","name":"list_attachments","args":{}}}]},{"role":"user","parts":[{"functionResponse":{"id":"call_a","name":"list_attachments","response":{"name":"list_attachments","content":"{\"ok\":true}"}}}]}]).as_array().unwrap().clone());
    }
    #[test]
    fn incompatible_or_missing_reasoning_excludes_the_matching_exchange() {
        let (mut r, mut m) = sample(AiProviderKind::OpenAi);
        r.responses_config = Some(crate::AiResponsesConfig {
            source: json!({"providerConfigId":"same","providerType":"custom","modelId":"next"}),
            explicit_reasoning_effort: false,
        });
        for model in ["old", "next"] {
            m.provider_continuation = Some(
                json!({"source":{"providerConfigId":"same","providerType":"custom","modelId":model},"reasoningParts":[{"providerOptions":{"openai":{"itemId":"rs_fixture"}}}]}),
            );
            let mut wire = Vec::new();
            append(&r, &m, &mut wire);
            assert_eq!(wire.len(), 1);
            assert_eq!(wire[0]["role"], "assistant");
        }
        for model in ["old", "next"] {
            m.provider_continuation = Some(
                json!({"source":{"providerConfigId":"same","providerType":"custom","modelId":model},"openAIChatAssistantFields":{"reasoning_content":"wire-specific"},"reasoningParts":[{"text":"wire-specific"}]}),
            );
            let mut wire = Vec::new();
            append(&r, &m, &mut wire);
            assert_eq!(wire[1]["type"], "function_call");
            assert_eq!(wire[2]["type"], "function_call_output");
            assert!(!json!(wire).to_string().contains("wire-specific"));
        }
        m.provider_continuation = Some(
            json!({"source":r.responses_config.as_ref().unwrap().source, "reasoningParts":[
                {"text":"first summary","providerOptions":{"openai":{"itemId":"rs_a"}}},
                {"text":"second summary","providerOptions":{"openai":{"itemId":"rs_a"}}},
                {"text":"","providerOptions":{"openai":{"itemId":"rs_a","reasoningEncryptedContent":"fixture"}}}
            ]}),
        );
        let mut wire = Vec::new();
        append(&r, &m, &mut wire);
        assert_eq!(
            wire[0],
            json!({"type":"reasoning","id":"rs_a","encrypted_content":"fixture","summary":[{"type":"summary_text","text":"first summary"},{"type":"summary_text","text":"second summary"}]})
        );
        assert_eq!(wire.len(), 4);
        r.responses_config = None;
        r.provider = AiProviderKind::GoogleGemini;
        r.model = "gemini-3.1".into();
        let mut wire = Vec::new();
        append(&r, &m, &mut wire);
        assert_eq!(
            wire,
            json!([{"role":"model","parts":[{"text":"checking"}]}])
                .as_array()
                .unwrap()
                .clone()
        );
    }
}
