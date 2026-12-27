use super::*;
use crate::types::{AiAnthropicHistory, AiMessage};

pub(super) fn recorded_part(block: &Value) -> Option<Value> {
    match block["type"].as_str()? {
        "thinking" => {
            let text = block["thinking"].as_str()?;
            let signature = block["signature"].as_str().filter(|s| !s.is_empty())?;
            Some(json!({"text":text,"providerOptions":{"anthropic":{"signature":signature}}}))
        }
        "redacted_thinking" => {
            let data = block["data"].as_str()?;
            Some(json!({"text":"","providerOptions":{"anthropic":{"redactedData":data}}}))
        }
        _ => None,
    }
}

pub(super) fn replay_block(part: &Value, strip_signed: bool) -> Option<Value> {
    let options = &part["providerOptions"]["anthropic"];
    if let Some(signature) = options["signature"].as_str().filter(|s| !s.is_empty()) {
        if strip_signed {
            return None;
        }
        return Some(json!({
            "type": "thinking",
            "thinking": part["text"].as_str().unwrap_or_default(),
            "signature": signature,
        }));
    }
    options["redactedData"]
        .as_str()
        .map(|data| json!({"type":"redacted_thinking", "data":data}))
}

pub(super) fn message(m: &AiMessage, config: Option<&AiAnthropicHistory>, omit_images: bool) -> Value {
    let base = message_parts(m, AiProviderKind::Anthropic, omit_images);
    let mut blocks = Vec::new();
    if let (Some(config), Some(history)) = (config, m.provider_continuation.as_ref()) {
        if m.role == "assistant" && config.source == history["source"] {
            for part in history["reasoningParts"].as_array().into_iter().flatten() {
                if let Some(block) = replay_block(part, config.strip_signed_history) {
                    blocks.push(block);
                }
            }
        }
    }
    match base {
        Value::Array(parts) => blocks.extend(parts),
        Value::String(text) if !text.is_empty() => blocks.push(json!({"type":"text","text":text})),
        _ => {}
    }
    Value::Array(blocks)
}

pub(super) fn merge_messages(rows: Vec<Value>) -> Vec<Value> {
    let mut merged = Vec::<Value>::new();
    for mut row in rows {
        if let Some(prev) = merged.last_mut().filter(|prev| prev["role"] == row["role"]) {
            if let (Some(old), Some(next)) = (
                prev["content"].as_array_mut(),
                row["content"].as_array_mut(),
            ) {
                old.append(next);
                continue;
            }
        }
        merged.push(row);
    }
    merged
}

pub(super) fn drop_signed_blocks(body: &mut Value, count: usize) -> bool {
    let mut removed = false;
    for message in body["messages"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .take(count)
    {
        if message["role"] != "assistant" {
            continue;
        }
        if let Some(parts) = message["content"].as_array_mut() {
            let old = parts.len();
            parts.retain(|p| {
                p["type"] != "thinking" || p["signature"].as_str().is_none_or(str::is_empty)
            });
            removed |= old != parts.len();
        }
    }
    removed
}

pub(super) fn invalid_signature(status: reqwest::StatusCode, text: &str) -> bool {
    static PHRASE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new("(?is)invalid.*signature.*thinking|bound to a different conversation").unwrap()
    });
    status == reqwest::StatusCode::BAD_REQUEST && PHRASE.is_match(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durable_summaries_drop_only_bound_signatures_and_preserve_redacted_blocks() {
        let mut message: AiMessage = serde_json::from_value(json!({
            "role":"assistant","content":"reply","providerContinuation":{
                "source":{"providerConfigId":"a","modelId":"claude","providerType":"custom"},
                "reasoningParts":[
                    {"text":"visible","providerOptions":{"anthropic":{"signature":"signed-fixture"}}},
                    {"text":"","providerOptions":{"anthropic":{"redactedData":"redacted-fixture"}}}
                ]
            }
        })).unwrap();
        let mut config = AiAnthropicHistory {
            source: message.provider_continuation.as_ref().unwrap()["source"].clone(),
            strip_signed_history: false,
            require_signed_history: false,
        };
        let expected_text = json!({"type":"text","text":"reply"});
        let redacted = json!({"type":"redacted_thinking","data":"redacted-fixture"});
        assert_eq!(
            super::message(&message, Some(&config), false),
            json!([
                {"type":"thinking","thinking":"visible","signature":"signed-fixture"}, redacted, expected_text
            ])
        );
        config.strip_signed_history = true;
        assert_eq!(
            super::message(&message, Some(&config), false),
            json!([redacted, expected_text])
        );
        config.source["providerConfigId"] = json!("other");
        assert_eq!(
            super::message(&message, Some(&config), false),
            json!([expected_text])
        );
        message.role = "user".into();
        assert_eq!(super::message(&message, None, false), json!([expected_text]));
        assert!(invalid_signature(
            reqwest::StatusCode::BAD_REQUEST,
            "invalid signature in thinking block"
        ));
        assert!(!invalid_signature(
            reqwest::StatusCode::UNAUTHORIZED,
            "invalid signature in thinking block"
        ));
        assert!(!invalid_signature(
            reqwest::StatusCode::BAD_REQUEST,
            "invalid parameter"
        ));
    }

    #[test]
    fn ai07_prompt_cache_native_anthropic_vs_custom_endpoint() {
        let sys = "You are Catty.\n\n## Current Scope\nHost: prod-1";
        let mut native = json!({
            "model": "claude-sonnet-4-5",
            "tools": [
                { "name": "t1", "description": "d1", "input_schema": {} },
                { "name": "t2", "description": "d2", "input_schema": {} }
            ],
            "messages": [
                { "role": "user", "content": [{ "type": "text", "text": "u1" }] },
                { "role": "assistant", "content": [{ "type": "text", "text": "a1" }] },
                { "role": "user", "content": [{ "type": "text", "text": "u2" }] },
                { "role": "assistant", "content": [{ "type": "text", "text": "a2" }] },
                { "role": "user", "content": [{ "type": "text", "text": "u3" }] }
            ]
        });
        super::apply_anthropic_prompt_cache(&mut native, Some(sys), true);

        // System split at "## Current Scope" with ephemeral cache_control on static prefix
        let sys_blocks = native["system"].as_array().unwrap();
        assert_eq!(sys_blocks.len(), 2);
        assert_eq!(sys_blocks[0]["text"], "You are Catty.");
        assert_eq!(sys_blocks[0]["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(sys_blocks[1]["text"], "## Current Scope\nHost: prod-1");
        assert!(sys_blocks[1].get("cache_control").is_none());

        // Last tool gets cache_control
        let tools = native["tools"].as_array().unwrap();
        assert!(tools[0].get("cache_control").is_none());
        assert_eq!(tools[1]["cache_control"], json!({"type": "ephemeral"}));

        // Up to 2 most recent user messages get cache_control (u3 and u2, not u1)
        let msgs = native["messages"].as_array().unwrap();
        assert!(msgs[0]["content"][0].get("cache_control").is_none());
        assert_eq!(msgs[2]["content"][0]["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(msgs[4]["content"][0]["cache_control"], json!({"type": "ephemeral"}));

        // Custom Anthropic-compatible endpoint keeps plain system string and zero cache_control
        let mut custom = json!({
            "model": "claude-sonnet-4-5",
            "tools": [{ "name": "t1", "description": "d1", "input_schema": {} }],
            "messages": [{ "role": "user", "content": [{ "type": "text", "text": "u1" }] }]
        });
        super::apply_anthropic_prompt_cache(&mut custom, Some(sys), false);
        assert_eq!(custom["system"], json!(sys));
        assert!(custom["tools"][0].get("cache_control").is_none());
        assert!(custom["messages"][0]["content"][0].get("cache_control").is_none());
    }
}

/// Apply Anthropic explicit prompt caching (`cache_control: { type: "ephemeral" }`)
/// on native `api.anthropic.com` requests (`AI-07`, mirroring `cattyPromptCache.ts`).
/// Custom Anthropic-compatible endpoints receive a plain string `system` with no `cache_control`.
pub(crate) fn apply_anthropic_prompt_cache(
    payload: &mut Value,
    system: Option<&str>,
    is_native_anthropic: bool,
) {
    if !is_native_anthropic {
        if let Some(sys) = system {
            payload["system"] = json!(sys);
        }
        return;
    }

    let ephemeral = json!({ "type": "ephemeral" });

    // 1. System prompt split at "\n\n## Current Scope"
    if let Some(sys) = system.filter(|s| !s.is_empty()) {
        let blocks = if let Some(idx) = sys.find("\n\n## Current Scope") {
            let static_prefix = &sys[..idx];
            let dynamic_suffix = sys[idx + 2..].trim_start_matches('\n');
            let mut out = Vec::new();
            if !static_prefix.is_empty() {
                out.push(json!({
                    "type": "text",
                    "text": static_prefix,
                    "cache_control": ephemeral,
                }));
            }
            if !dynamic_suffix.is_empty() {
                out.push(json!({
                    "type": "text",
                    "text": dynamic_suffix,
                }));
            }
            out
        } else {
            vec![json!({
                "type": "text",
                "text": sys,
                "cache_control": ephemeral,
            })]
        };
        if !blocks.is_empty() {
            payload["system"] = Value::Array(blocks);
        }
    }

    // 2. Last tool definition gets cache_control breakpoint
    if let Some(tools) = payload.get_mut("tools").and_then(Value::as_array_mut) {
        if let Some(last_tool) = tools.last_mut().and_then(Value::as_object_mut) {
            last_tool.insert("cache_control".into(), ephemeral.clone());
        }
    }

    // 3. Up to 2 most recent user / tool_result messages get moving cache_control breakpoints
    if let Some(messages) = payload.get_mut("messages").and_then(Value::as_array_mut) {
        let mut tagged = 0usize;
        for msg in messages.iter_mut().rev() {
            if tagged >= 2 {
                break;
            }
            if msg.get("role").and_then(Value::as_str) != Some("user") {
                continue;
            }
            if let Some(content) = msg.get_mut("content") {
                if let Some(arr) = content.as_array_mut() {
                    if let Some(last_block) = arr.last_mut().and_then(Value::as_object_mut) {
                        last_block.insert("cache_control".into(), ephemeral.clone());
                        tagged += 1;
                    }
                } else if let Some(text) = content.as_str().map(str::to_owned) {
                    *content = Value::Array(vec![json!({
                        "type": "text",
                        "text": text,
                        "cache_control": ephemeral,
                    })]);
                    tagged += 1;
                }
            }
        }
    }
}
