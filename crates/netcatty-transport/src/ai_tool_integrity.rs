//! Tool message call/result pairing integrity repair ported 1:1 from
//! `infrastructure/ai/harness/toolMessageIntegrity.ts` (`06c-140`, `06c-141`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const INTERRUPTED_TOOL_RESULT_NOTICE: &str =
    "[Tool call interrupted before a result was recorded. Do not assume it succeeded or repeat a write automatically; verify current state first.]";

/// Structured model message representation compatible with AI SDK v7 `ModelMessage`
/// (`system` | `user` | `assistant` | `tool`) for integrity repair, context pruning,
/// and compaction pipelines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMessage {
    pub role: String,
    pub content: ModelMessageContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ModelMessageContent {
    Text(String),
    Parts(Vec<Value>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolMessageIntegrityResult {
    pub messages: Vec<ModelMessage>,
    pub did_adjust: bool,
}

/// Port of `repairToolMessageIntegrity` (`toolMessageIntegrity.ts:7-84`):
/// 1. Strips orphan and duplicate `tool-result` parts (dropping emptied `tool` messages),
///    pairing reused provider `toolCallId`s with the nearest preceding unresolved call.
/// 2. Inserts a synthetic error `tool-result` message immediately after any `assistant`
///    message whose `tool-call` parts were interrupted before a result was recorded.
pub fn repair_tool_message_integrity(messages: &[ModelMessage]) -> ToolMessageIntegrityResult {
    // Track unresolved calls by toolCallId as a stack of (msg_idx, part_idx) so
    // reused provider IDs pair with the nearest preceding unresolved call.
    let mut pending_calls: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    let mut matched_calls: HashSet<(usize, usize)> = HashSet::new();
    let mut did_adjust = false;
    let mut sanitized: Vec<(usize, ModelMessage)> = Vec::with_capacity(messages.len());

    for (msg_idx, message) in messages.iter().enumerate() {
        if message.role == "assistant" {
            if let ModelMessageContent::Parts(parts) = &message.content {
                for (part_idx, part) in parts.iter().enumerate() {
                    if let Some(obj) = part.as_object() {
                        if obj.get("type").and_then(Value::as_str) == Some("tool-call") {
                            if let Some(id) = obj.get("toolCallId").and_then(Value::as_str) {
                                pending_calls
                                    .entry(id.to_string())
                                    .or_default()
                                    .push((msg_idx, part_idx));
                            }
                        }
                    }
                }
            }
            sanitized.push((msg_idx, message.clone()));
            continue;
        }

        if message.role != "tool" {
            sanitized.push((msg_idx, message.clone()));
            continue;
        }

        let ModelMessageContent::Parts(parts) = &message.content else {
            sanitized.push((msg_idx, message.clone()));
            continue;
        };

        let mut kept = Vec::with_capacity(parts.len());
        for part in parts {
            let is_tool_result = part
                .as_object()
                .is_some_and(|obj| obj.get("type").and_then(Value::as_str) == Some("tool-result"));
            if !is_tool_result {
                kept.push(part.clone());
                continue;
            }
            let Some(call_id) = part
                .as_object()
                .and_then(|obj| obj.get("toolCallId"))
                .and_then(Value::as_str)
            else {
                kept.push(part.clone());
                continue;
            };
            let matching = pending_calls
                .get_mut(call_id)
                .and_then(|stack| stack.pop());
            match matching {
                Some(key) => {
                    matched_calls.insert(key);
                    kept.push(part.clone());
                }
                None => {
                    did_adjust = true;
                }
            }
        }

        if kept.is_empty() {
            did_adjust = true;
            continue;
        }
        if kept.len() == parts.len() {
            sanitized.push((msg_idx, message.clone()));
        } else {
            sanitized.push((
                msg_idx,
                ModelMessage {
                    role: message.role.clone(),
                    content: ModelMessageContent::Parts(kept),
                },
            ));
        }
    }

    let mut repaired: Vec<ModelMessage> = Vec::with_capacity(sanitized.len());
    for (orig_idx, message) in sanitized {
        let missing_parts: Vec<(String, String)> = if message.role == "assistant" {
            if let ModelMessageContent::Parts(parts) = &message.content {
                parts
                    .iter()
                    .enumerate()
                    .filter_map(|(part_idx, part)| {
                        let obj = part.as_object()?;
                        if obj.get("type").and_then(Value::as_str) != Some("tool-call") {
                            return None;
                        }
                        let id = obj.get("toolCallId").and_then(Value::as_str)?;
                        if matched_calls.contains(&(orig_idx, part_idx)) {
                            return None;
                        }
                        let name = obj
                            .get("toolName")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        Some((id.to_string(), name.to_string()))
                    })
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        repaired.push(message);

        if !missing_parts.is_empty() {
            let synthetic_parts: Vec<Value> = missing_parts
                .into_iter()
                .map(|(tool_call_id, tool_name)| {
                    json!({
                        "type": "tool-result",
                        "toolCallId": tool_call_id,
                        "toolName": tool_name,
                        "output": {
                            "type": "text",
                            "value": INTERRUPTED_TOOL_RESULT_NOTICE,
                        },
                        "isError": true,
                    })
                })
                .collect();
            repaired.push(ModelMessage {
                role: "tool".to_string(),
                content: ModelMessageContent::Parts(synthetic_parts),
            });
            did_adjust = true;
        }
    }

    ToolMessageIntegrityResult {
        messages: if did_adjust {
            repaired
        } else {
            messages.to_vec()
        },
        did_adjust,
    }
}

/// Wire adapter: apply the pairing repair to an OpenAI-shaped message list
/// (`assistant.tool_calls` + `role: "tool"` rows). Messages without tool calls or
/// tool results are passed through untouched; only orphan/duplicate tool results
/// are dropped and interrupted calls get the synthetic error result.
pub fn repair_openai_chat_messages(messages: &mut Vec<Value>) -> bool {
    let picked: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            m["role"] == "tool"
                || (m["role"] == "assistant"
                    && m["tool_calls"].as_array().is_some_and(|calls| !calls.is_empty()))
        })
        .map(|(index, _)| index)
        .collect();
    if picked.is_empty() {
        return false;
    }

    let model: Vec<ModelMessage> = picked
        .iter()
        .map(|&index| {
            let message = &messages[index];
            if message["role"] == "tool" {
                ModelMessage {
                    role: "tool".into(),
                    content: ModelMessageContent::Parts(vec![json!({
                        "type": "tool-result",
                        "toolCallId": message["tool_call_id"],
                        "toolName": message.get("name").cloned().unwrap_or_else(|| json!("unknown")),
                        "output": { "type": "text", "value": message["content"] },
                    })]),
                }
            } else {
                let parts = message["tool_calls"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .map(|call| {
                        json!({
                            "type": "tool-call",
                            "toolCallId": call["id"],
                            "toolName": call["function"]["name"],
                            "input": call["function"]["arguments"],
                        })
                    })
                    .collect();
                ModelMessage {
                    role: "assistant".into(),
                    content: ModelMessageContent::Parts(parts),
                }
            }
        })
        .collect();

    let repaired = repair_tool_message_integrity(&model);
    if !repaired.did_adjust {
        return false;
    }

    let is_picked = |index: usize| picked.contains(&index);
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    let mut cursor = 0usize;
    let mut pos = 0usize;
    for entry in repaired.messages {
        let parts = match &entry.content {
            ModelMessageContent::Parts(parts) => parts.clone(),
            ModelMessageContent::Text(_) => Vec::new(),
        };
        let synthetic = entry.role == "tool"
            && parts.len() == 1
            && parts[0]["isError"] == json!(true)
            && parts[0]["output"]["value"] == json!(INTERRUPTED_TOOL_RESULT_NOTICE);
        let matches_at = |index: usize| -> bool {
            let original = &messages[index];
            match entry.role.as_str() {
                "assistant" => original["role"] == "assistant",
                "tool" => {
                    original["role"] == "tool"
                        && parts.len() == 1
                        && original["tool_call_id"] == parts[0]["toolCallId"]
                }
                _ => false,
            }
        };
        // Order is preserved by the repair, so an original that never matches the
        // next entry was dropped by it; a synthetic entry is inserted in place.
        let mut matched = false;
        if !synthetic {
            while cursor < picked.len() {
                if matches_at(picked[cursor]) {
                    matched = true;
                    break;
                }
                cursor += 1;
            }
        }
        if matched {
            let index = picked[cursor];
            cursor += 1;
            while pos < index {
                if !is_picked(pos) {
                    out.push(messages[pos].clone());
                }
                pos += 1;
            }
            out.push(messages[index].clone());
            pos = index + 1;
        } else if entry.role == "tool" {
            for part in parts {
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": part["toolCallId"],
                    "name": part["toolName"],
                    "content": part["output"]["value"],
                }));
            }
        }
    }
    while pos < messages.len() {
        if !is_picked(pos) {
            out.push(messages[pos].clone());
        }
        pos += 1;
    }
    *messages = out;
    true
}

/// Wire adapter for Anthropic-shaped messages (`tool_use` blocks on assistant rows,
/// `tool_result` blocks on user rows). Non-tool blocks are preserved verbatim.
pub fn repair_anthropic_messages(messages: &mut Vec<Value>) -> bool {
    fn tool_parts(message: &Value) -> Vec<Value> {
        message["content"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|block| match block["type"].as_str() {
                Some("tool_use") => Some(json!({
                    "type": "tool-call",
                    "toolCallId": block["id"],
                    "toolName": block["name"],
                    "input": block["input"],
                })),
                Some("tool_result") => Some(json!({
                    "type": "tool-result",
                    "toolCallId": block["tool_use_id"],
                    "toolName": "unknown",
                    "output": { "type": "text", "value": block["content"] },
                    "isError": block["is_error"],
                })),
                _ => None,
            })
            .collect()
    }

    let picked: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| !tool_parts(m).is_empty())
        .map(|(index, _)| index)
        .collect();
    if picked.is_empty() {
        return false;
    }

    let model: Vec<ModelMessage> = picked
        .iter()
        .map(|&index| {
            let message = &messages[index];
            let role = if message["role"] == "assistant" { "assistant" } else { "tool" };
            ModelMessage {
                role: role.into(),
                content: ModelMessageContent::Parts(tool_parts(message)),
            }
        })
        .collect();

    let repaired = repair_tool_message_integrity(&model);
    if !repaired.did_adjust {
        return false;
    }

    let is_picked = |index: usize| picked.contains(&index);
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    let mut cursor = 0usize;
    let mut pos = 0usize;
    for entry in repaired.messages {
        let parts = match &entry.content {
            ModelMessageContent::Parts(parts) => parts.clone(),
            ModelMessageContent::Text(_) => Vec::new(),
        };
        let synthetic = entry.role == "tool"
            && parts.iter().all(|part| {
                part["isError"] == json!(true)
                    && part["output"]["value"] == json!(INTERRUPTED_TOOL_RESULT_NOTICE)
            });
        let matches_at = |index: usize| -> bool {
            let original = &messages[index];
            let original_parts = tool_parts(original);
            let same_role = if entry.role == "assistant" {
                original["role"] == "assistant"
            } else {
                original["role"] != "assistant"
            };
            same_role
                && original_parts.len() == parts.len()
                && original_parts
                    .iter()
                    .zip(&parts)
                    .all(|(a, b)| a["type"] == b["type"] && a["toolCallId"] == b["toolCallId"])
        };
        let mut matched = false;
        if !synthetic {
            while cursor < picked.len() {
                if matches_at(picked[cursor]) {
                    matched = true;
                    break;
                }
                cursor += 1;
            }
        }
        if matched {
            let index = picked[cursor];
            cursor += 1;
            while pos < index {
                if !is_picked(pos) {
                    out.push(messages[pos].clone());
                }
                pos += 1;
            }
            out.push(messages[index].clone());
            pos = index + 1;
        } else {
            let blocks: Vec<Value> = parts
                .iter()
                .map(|part| {
                    if part["type"] == "tool-result" {
                        json!({
                            "type": "tool_result",
                            "tool_use_id": part["toolCallId"],
                            "content": part["output"]["value"],
                            "is_error": part["isError"],
                        })
                    } else {
                        json!({
                            "type": "tool_use",
                            "id": part["toolCallId"],
                            "name": part["toolName"],
                            "input": part["input"],
                        })
                    }
                })
                .collect();
            let role = if entry.role == "assistant" { "assistant" } else { "user" };
            out.push(json!({ "role": role, "content": blocks }));
        }
    }
    while pos < messages.len() {
        if !is_picked(pos) {
            out.push(messages[pos].clone());
        }
        pos += 1;
    }
    *messages = out;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assistant_calls(calls: &[(&str, &str)]) -> ModelMessage {
        ModelMessage {
            role: "assistant".into(),
            content: ModelMessageContent::Parts(
                calls
                    .iter()
                    .map(|(id, name)| {
                        json!({
                            "type": "tool-call",
                            "toolCallId": id,
                            "toolName": name,
                            "input": {},
                        })
                    })
                    .collect(),
            ),
        }
    }

    fn tool_results(results: &[(&str, &str, &str)]) -> ModelMessage {
        ModelMessage {
            role: "tool".into(),
            content: ModelMessageContent::Parts(
                results
                    .iter()
                    .map(|(id, name, val)| {
                        json!({
                            "type": "tool-result",
                            "toolCallId": id,
                            "toolName": name,
                            "output": { "type": "text", "value": val },
                        })
                    })
                    .collect(),
            ),
        }
    }

    #[test]
    fn strips_orphan_and_duplicate_tool_results() {
        let msgs = vec![
            tool_results(&[("orphan-1", "terminal_execute", "stale")]),
            assistant_calls(&[("tc-1", "terminal_execute")]),
            tool_results(&[
                ("tc-1", "terminal_execute", "ok"),
                ("tc-1", "terminal_execute", "dup"),
            ]),
        ];
        let res = repair_tool_message_integrity(&msgs);
        assert!(res.did_adjust);
        assert_eq!(res.messages.len(), 2);
        assert_eq!(res.messages[0].role, "assistant");
        let ModelMessageContent::Parts(parts) = &res.messages[1].content else {
            panic!("expected parts");
        };
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["output"]["value"], "ok");
    }

    #[test]
    fn pairs_reused_tool_call_id_with_nearest_preceding_call_and_synthesizes_missing_error() {
        let msgs = vec![
            assistant_calls(&[("reused", "terminal_execute")]),
            assistant_calls(&[("reused", "terminal_execute")]),
            tool_results(&[("reused", "terminal_execute", "second-ok")]),
        ];
        let res = repair_tool_message_integrity(&msgs);
        assert!(res.did_adjust);
        assert_eq!(res.messages.len(), 4);
        assert_eq!(res.messages[1].role, "tool");
        let ModelMessageContent::Parts(synth) = &res.messages[1].content else {
            panic!("expected synthetic tool parts");
        };
        assert_eq!(synth[0]["toolCallId"], "reused");
        assert_eq!(synth[0]["isError"], true);
        assert_eq!(synth[0]["output"]["value"], INTERRUPTED_TOOL_RESULT_NOTICE);
    }

    #[test]
    fn openai_wire_drops_orphan_results_and_completes_interrupted_calls() {
        let mut wire = vec![
            json!({"role": "user", "content": "hi"}),
            json!({"role": "tool", "tool_call_id": "orphan", "content": "stale"}),
            json!({"role": "assistant", "content": null, "tool_calls": [
                {"id": "tc-1", "type": "function", "function": {"name": "terminal_execute", "arguments": "{}"}}
            ]}),
        ];
        assert!(repair_openai_chat_messages(&mut wire));
        assert_eq!(wire.len(), 3);
        assert_eq!(wire[0]["role"], "user");
        assert_eq!(wire[1]["role"], "assistant");
        assert_eq!(wire[2]["role"], "tool");
        assert_eq!(wire[2]["tool_call_id"], "tc-1");
        assert_eq!(wire[2]["content"], INTERRUPTED_TOOL_RESULT_NOTICE);
    }

    #[test]
    fn openai_wire_leaves_paired_history_untouched() {
        let mut wire = vec![
            json!({"role": "assistant", "content": "checking", "tool_calls": [
                {"id": "call_a", "type": "function", "function": {"name": "list_attachments", "arguments": "{}"}}
            ]}),
            json!({"role": "tool", "tool_call_id": "call_a", "content": "{\"ok\":true}"}),
        ];
        assert!(!repair_openai_chat_messages(&mut wire));
        assert_eq!(wire.len(), 2);
    }

    #[test]
    fn anthropic_wire_keeps_text_blocks_and_repairs_pairs() {
        let mut wire = vec![
            json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "orphan", "content": "stale"}]}),
            json!({"role": "assistant", "content": [
                {"type": "text", "text": "running"},
                {"type": "tool_use", "id": "tc-1", "name": "terminal_execute", "input": {}}
            ]}),
        ];
        assert!(repair_anthropic_messages(&mut wire));
        assert_eq!(wire.len(), 2);
        assert_eq!(wire[0]["role"], "assistant");
        assert_eq!(wire[0]["content"][0]["type"], "text");
        assert_eq!(wire[1]["role"], "user");
        assert_eq!(wire[1]["content"][0]["tool_use_id"], "tc-1");
        assert_eq!(wire[1]["content"][0]["is_error"], true);
    }
}
