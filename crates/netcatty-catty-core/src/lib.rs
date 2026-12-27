//! Tool-safe boundaries for Catty context compaction and persisted chat history.
use serde_json::Value;
use sha2::{Digest, Sha256};

pub mod concurrent;
pub mod harness_state;
pub mod user_skills;

pub fn valid_chat(row: &Value) -> bool {
    ["id", "title", "agentId"]
        .iter()
        .all(|key| row[key].is_string())
        && row["scope"]["type"].is_string()
        && row["updatedAt"].is_number()
        && row["messages"].as_array().is_some_and(|items| {
            items.iter().all(|m| {
                ["id", "role", "content"]
                    .iter()
                    .all(|key| m[key].is_string())
                    && m["timestamp"].is_number()
            })
        })
}

/// A fingerprint is not proof of origin. Only compare with an independently
/// trusted value. Later turns and title changes are outside the signed prefix.
pub fn summary_digest(record: &Value, count: usize, summary: &str) -> Option<[u8; 32]> {
    let prefix = record["messages"].as_array()?.get(..count)?;
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, &(
        "catty-summary-v1", record["id"].as_str()?, &record["agentId"], &record["scope"],
        count, prefix, summary,
    )).ok()?;
    Some(digest.finalize().into())
}

pub fn stored_summary_digest(record: &Value) -> Option<[u8; 32]> {
    let compact = &record["contextCompaction"];
    let count = usize::try_from(compact["compactedMessageCount"].as_u64()?).ok()?;
    let rows = record["messages"].as_array()?;
    let summary = compact["summary"].as_str()?;
    if count == 0 || retention_cut(rows, count) != count || summary.trim().is_empty() {
        return None;
    }
    summary_digest(record, count, summary)
}

pub fn compaction_split(items: &[Value]) -> usize {
    const RECENT_MESSAGES: usize = 10;
    retention_cut(items, items.len().saturating_sub(RECENT_MESSAGES))
}

/// Move a proposed prefix length back to avoid separating calls and results.
pub fn retention_cut(items: &[Value], mut cut: usize) -> usize {
    cut = cut.min(items.len());
    while cut > 0 && items.get(cut).is_some_and(|row| row["role"] == "tool") {
        cut -= 1;
    }
    while cut > 0
        && items[cut - 1]["role"] == "assistant"
        && items[cut - 1]["toolCalls"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    {
        cut -= 1;
    }
    cut
}

pub fn retain_messages(row: &mut Value, cap: usize) {
    let Some(items) = row["messages"].as_array_mut() else {
        return;
    };
    let excess = items.len().saturating_sub(cap);
    let cut = retention_cut(items, excess);
    if cut == 0 {
        return;
    }
    // Live saves pin system rows before the tool-safe tail. If the first group
    // still straddles the limit, keep the same overflow on disk and on reload.
    let pinned = items.iter().take_while(|m| m["role"] == "system").count();
    if cut <= pinned && pinned < cap && retention_cut(&items[pinned..], excess) == 0 {
        return;
    }
    items.drain(..cut);
    if let Some(count) = row["contextCompaction"]["compactedMessageCount"].as_u64() {
        row["contextCompaction"]["compactedMessageCount"] = count.saturating_sub(cut as u64).into();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summary_binds_ordered_prefix_but_not_later_turns() {
        let mut row = json!({"id":"c","agentId":"catty","scope":{"type":"global"},
            "messages":[{"id":"a","content":"A"},{"id":"b","content":"B"}],
            "contextCompaction":{"summary":"sum","compactedMessageCount":2}});
        let proof = stored_summary_digest(&row).unwrap();
        row["messages"].as_array_mut().unwrap().push(json!({"id":"next"}));
        assert_eq!(stored_summary_digest(&row), Some(proof));
        for path in ["/id", "/agentId", "/scope/type", "/messages/1/content", "/contextCompaction/summary", "/contextCompaction/compactedMessageCount"] {
            let mut changed = row.clone();
            *changed.pointer_mut(path).unwrap() = json!(1);
            assert_ne!(stored_summary_digest(&changed), Some(proof));
        }
        row["messages"].as_array_mut().unwrap().swap(0, 1);
        assert_ne!(stored_summary_digest(&row), Some(proof));
    }

    #[test]
    fn repeated_storage_projection_preserves_system_rows_before_a_tool_group() {
        let mut row = json!({"contextCompaction":{"compactedMessageCount":5},"messages":[
            {"id":"s1","role":"system","content":"first"},
            {"id":"s2","role":"system","content":"second"},
            {"id":"call","role":"assistant","toolCalls":[{"id":"a"},{"id":"b"}]},
            {"id":"a","role":"tool"}, {"id":"b","role":"tool"},
            {"id":"tail","role":"user"}, {"id":"answer","role":"assistant"}
        ]});
        let original = row.clone();
        for cap in [6, 6, 5] {
            retain_messages(&mut row, cap);
            assert_eq!(row, original);
        }
        // A smaller disk cap can still discard the entire older prefix.
        retain_messages(&mut row, 2);
        assert_eq!(
            row["messages"].as_array().unwrap().as_slice(),
            &original["messages"].as_array().unwrap()[5..]
        );
        assert_eq!(row["contextCompaction"]["compactedMessageCount"], 0);
    }

    #[test]
    fn compaction_protects_ten_recent_rows_and_their_tool_calls() {
        let mut rows = vec![json!({"role":"user"}); 14];
        assert_eq!(compaction_split(&rows[..9]), 0);
        assert_eq!(compaction_split(&rows[..10]), 0);
        assert_eq!(compaction_split(&rows[..11]), 1);
        assert_eq!(retention_cut(&rows, usize::MAX), 14);
        assert_eq!(compaction_split(&rows), 4);
        rows[2] = json!({"role":"assistant", "toolCalls":[{"id":"a"},{"id":"b"}]});
        rows[3] = json!({"role":"tool"});
        rows[4] = json!({"role":"tool"});
        assert_eq!(compaction_split(&rows), 2);
        assert_eq!(retention_cut(&rows, 5), 5);
    }

    #[test]
    fn pending_calls_stay_in_the_tail_but_empty_calls_do_not() {
        let mut rows = vec![json!({"role":"user"}); 12];
        rows[1] = json!({"role":"assistant", "toolCalls":[]});
        assert_eq!(compaction_split(&rows), 2);
        rows[1]["toolCalls"] = json!([{"id":"pending"}]);
        assert_eq!(compaction_split(&rows), 1);
    }
}
