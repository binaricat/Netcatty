use super::LiveAiPanelRuntime;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static HANDLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\btool-output-[A-Za-z0-9-]+").unwrap());
static HANDLE_FIELD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""handleId"\s*:\s*"tool-output-[A-Za-z0-9-]+""#).unwrap());
static HANDLE_PAIR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bhandleId=tool-output-[A-Za-z0-9-]+").unwrap());
const SAVED: &str = "[saved output remains in the original chat]";

pub(super) fn eligible(record: &Value) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut calls = HashMap::<&str, usize>::new();
    let mut pending = 0;
    let compacted = record["contextCompaction"]["compactedMessageCount"]
        .as_u64()
        .unwrap_or(0);
    for (index, row) in record["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if row["providerContinuation"]["reasoningParts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| r["text"].as_str().is_some_and(|s| HANDLE.is_match(s)))
        {
            break;
        }
        for id in row["toolCalls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["id"].as_str())
            .filter(|s| !s.is_empty())
        {
            *calls.entry(id).or_default() += 1;
            pending += 1;
        }
        for id in row["toolResults"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["toolCallId"].as_str())
            .filter(|s| !s.is_empty())
        {
            let Some(count) = calls.get_mut(id).filter(|n| **n > 0) else {
                return ids;
            };
            *count -= 1;
            pending -= 1;
        }
        if pending == 0
            && compacted <= index as u64 + 1
            && row["role"] == "assistant"
            && row["errorInfo"].is_null()
            && row["statusText"].is_null()
            && row["pendingApproval"].is_null()
            && !matches!(
                row["executionStatus"].as_str(),
                Some("pending" | "running" | "failed" | "cancelled")
            )
        {
            if let Some(id) = row["id"].as_str() {
                ids.insert(id.to_owned());
            }
        }
    }
    ids
}

fn clean(field: &mut Value) {
    if let Some(text) = field.as_str().filter(|s| s.contains("tool-output-")) {
        let one = HANDLE_PAIR.replace_all(text, SAVED);
        let two = HANDLE_FIELD.replace_all(
            &one,
            r#""handleId":null,"note":"Saved output remains in the original chat""#,
        );
        *field = Value::String(HANDLE.replace_all(&two, SAVED).into_owned());
    }
}
fn sanitize(row: &mut Value) {
    let Some(obj) = row.as_object_mut() else {
        return;
    };
    obj.remove("pendingApproval");
    obj.remove("statusText");
    for key in ["content", "thinking"] {
        if let Some(v) = obj.get_mut(key) {
            clean(v);
        }
    }
    for (key, field) in [
        ("attachments", "previewText"),
        ("images", "previewText"),
        ("toolResults", "content"),
    ] {
        for item in obj
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(v) = item.get_mut(field) {
                clean(v);
            }
        }
    }
    for call in obj
        .get_mut("toolCalls")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if call["name"] == "tool_output_read"
            && call["arguments"]["handleId"]
                .as_str()
                .is_some_and(|s| s.starts_with("tool-output-"))
        {
            if let Some(args) = call["arguments"].as_object_mut() {
                args.remove("handleId");
            }
        }
    }
}

impl LiveAiPanelRuntime {
    pub(super) fn fork_from_message(&mut self, id: &str) -> bool {
        if self.is_streaming() {
            return false;
        }
        let Some(source) = self.active_record() else {
            return false;
        };
        if !eligible(&source).contains(id) {
            return false;
        }
        let rows = source["messages"].as_array().unwrap();
        let Some(index) = rows.iter().position(|r| r["id"] == id) else {
            return false;
        };
        let title = source["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("New Chat");
        let title = if title.ends_with("(fork)") {
            title.to_string()
        } else {
            format!("{title} (fork)")
        };
        let mut retained = rows[..=index].to_vec();
        for row in &mut retained {
            sanitize(row);
        }
        let mut branch = json!({"scope":source["scope"],"title":title,"agentId":source["agentId"],"messages":retained});
        if let Some(compaction) = source.get("contextCompaction") {
            let mut summary = compaction["summary"].clone();
            clean(&mut summary);
            branch["contextCompaction"] = json!({"summary":summary,"compactedMessageCount":compaction["compactedMessageCount"]});
        }
        if self.scope.tab.is_empty() && source.get("workspaceNameSnapshot").is_some() {
            branch["workspaceNameSnapshot"] = source["workspaceNameSnapshot"].clone();
        }
        if self.open_branch(&source, branch).is_some() {
            self.close_popovers();
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_references_or_unpaired_results_prevent_branching() {
        let mut r = json!({"messages":[{"id":"good","role":"assistant","content":"a"},
            {"role":"tool","toolResults":[{"toolCallId":"extra"}]},
            {"id":"later","role":"assistant"}]});
        assert_eq!(eligible(&r), HashSet::from(["good".to_string()]));
        r["messages"][1] = json!({"role":"assistant","providerContinuation":{"reasoningParts":[{"text":"read tool-output-original"}]}});
        assert_eq!(eligible(&r), HashSet::from(["good".to_string()]));
        r["contextCompaction"] = json!({"compactedMessageCount":2});
        assert!(eligible(&r).is_empty());
        let mut row = json!({"content":"handleId=tool-output-001","thinking":"a tool-output-002","attachments":[{"previewText":"tool-output-old"}],
            "toolCalls":[{"name":"tool_output_read","arguments":{"handleId":"tool-output-abc"}}],
            "toolResults":[{"content":"{\"handleId\":\"tool-output-6\"}"}],"pendingApproval":{}});
        sanitize(&mut row);
        assert!(!row.to_string().contains("tool-output-") && row.get("pendingApproval").is_none());
    }
}
