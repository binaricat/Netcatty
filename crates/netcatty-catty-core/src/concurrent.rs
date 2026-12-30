use crate::{retention_cut, valid_chat};
use serde_json::Value;
use std::collections::HashSet;

// Reproduce the writer's projection, rather than treating matching IDs or
// timestamps as proof that a missing prefix was evicted by retention.
fn project(row: &mut Value, additions: &[Value], cap: Option<usize>) -> Option<()> {
    let count = if row["contextCompaction"].is_null() {
        None
    } else {
        Some(usize::try_from(row["contextCompaction"]["compactedMessageCount"].as_u64()?).ok()?)
    };
    let rows = row["messages"].as_array_mut()?;
    let pinned = rows.iter().take_while(|m| m["role"] == "system").count();
    if count.is_some_and(|n| n > rows.len())
        || rows[pinned..]
            .iter()
            .chain(additions)
            .any(|m| m["role"] == "system")
        || additions.first().is_some_and(|m| m["role"] == "tool")
    {
        return None;
    }
    let original = rows.len();
    rows.extend_from_slice(additions);
    let excess = rows.len().saturating_sub(cap.unwrap_or(usize::MAX));
    let cut = retention_cut(&rows[pinned..], excess.min(rows.len() - pinned));
    if cut > 0 {
        if pinned + cut >= original {
            return None;
        }
        rows.drain(pinned..pinned + cut);
        if let Some(n) = count {
            row["contextCompaction"]["compactedMessageCount"] =
                n.saturating_sub(cut).max(n.min(pinned)).into();
        }
    }
    Some(())
}

pub fn merge(base: &Value, disk: &Value, mine: &Value, cap: Option<usize>) -> Option<Value> {
    if !valid_chat(base) || base["id"].as_str()?.is_empty() {
        return None;
    }
    let mut ids = HashSet::new();
    for message in base["messages"].as_array()? {
        let id = message["id"].as_str()?;
        if id.is_empty() || !ids.insert(id) {
            return None;
        }
    }
    let mut merged = base.clone();
    let mut additions = Vec::new();
    for (branch, on_disk) in [(disk, true), (mine, false)] {
        if !valid_chat(branch)
            || ["id", "scope", "agentId", "createdAt", "externalSessionId"]
                .iter()
                .any(|&key| branch[key] != base[key])
        {
            return None;
        }
        let rows = branch["messages"].as_array()?;
        let split = rows
            .iter()
            .position(|m| !ids.contains(m["id"].as_str().unwrap_or_default()))
            .unwrap_or(rows.len());
        let tail = &rows[split..];
        let mut projected = base.clone();
        project(&mut projected, tail, cap)?;
        if projected["messages"] != branch["messages"] {
            return None;
        }
        if projected["contextCompaction"] != branch["contextCompaction"] {
            // A newly compacted, otherwise identical snapshot can only extend
            // coverage. It does not authenticate the summary for replay.
            let next = &branch["contextCompaction"];
            if !on_disk
                || !tail.is_empty()
                || next["summary"].as_str()?.is_empty()
                || next["compactedMessageCount"].as_u64()?
                    < base["contextCompaction"]["compactedMessageCount"]
                        .as_u64()
                        .unwrap_or(0)
            {
                return None;
            }
            merged["contextCompaction"] = next.clone();
        }
        additions.extend_from_slice(tail);
    }
    for m in &additions {
        let id = m["id"].as_str()?;
        if id.is_empty() || !ids.insert(id) {
            return None;
        }
    }
    project(&mut merged, &additions, cap)?;
    let mut result = disk.clone();
    result["messages"] = merged["messages"].take();
    if let Some(compaction) = merged.get("contextCompaction") {
        result["contextCompaction"] = compaction.clone();
    }
    if mine["updatedAt"].as_f64()? > disk["updatedAt"].as_f64()? {
        result["updatedAt"] = mine["updatedAt"].clone();
    }
    // A user can explicitly keep the same text. Electron records that choice
    // with a version, even when the displayed title is still "New Chat".
    if disk["title"] == base["title"]
        && disk["titleSource"] != "manual"
        && !disk["userTitleUpdatedAt"].is_number()
        && disk["titleUpdatedAt"] == base["titleUpdatedAt"]
    {
        result["title"] = mine["title"].clone();
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat() -> Value {
        json!({"id":"c", "agentId":"catty", "title":"original", "updatedAt":1,
            "scope":{"type":"terminal"}, "messages":[
                {"id":"first", "role":"user", "content":"one", "timestamp":1},
                {"id":"last", "role":"assistant", "content":"two", "timestamp":2}
            ]})
    }

    #[test]
    fn merge_rejects_invalid_records_and_colliding_new_ids() {
        let base = chat();
        let mut branch = base.clone();
        branch["messages"][1]["timestamp"] = "2".into();
        assert!(!valid_chat(&branch));
        assert!(merge(&base, &branch, &base, None).is_none());
        branch["messages"][1]["timestamp"] = 2.into();
        branch["messages"].as_array_mut().unwrap().push(json!({
            "id":"same", "role":"user", "content":"three", "timestamp":3
        }));
        assert!(valid_chat(&branch));
        assert!(merge(&base, &branch, &branch, None).is_none());
    }

    #[test]
    fn concurrent_title_preserves_same_text_choice_from_electron() {
        let base = chat();
        let mut disk = base.clone();
        disk["userTitleUpdatedAt"] = 20.into();
        let mut mine = base.clone();
        mine["updatedAt"] = 30.into();
        mine["title"] = "late suggestion".into();
        let result = merge(&base, &disk, &mine, None).unwrap();
        assert_eq!(result["title"], "original");
        assert_eq!(result["userTitleUpdatedAt"], 20);
        assert_eq!(result["updatedAt"], 30);
    }

    #[test]
    fn merge_applies_joint_cap_and_keeps_manual_title() {
        let base = chat();
        let mut disk = base.clone();
        disk["title"] = "manual".into();
        disk["titleSource"] = "manual".into();
        let mut mine = base.clone();
        mine["updatedAt"] = 4.into();
        for (row, id) in [(&mut disk, "a"), (&mut mine, "b")] {
            row["messages"].as_array_mut().unwrap().push(json!({
                "id":id, "role":"user", "content":id, "timestamp":3
            }));
        }
        let result = merge(&base, &disk, &mine, Some(3)).unwrap();
        assert_eq!(result["messages"], json!([base["messages"][1], disk["messages"][2], mine["messages"][2]]));
        assert_eq!(result["title"], "manual");
        assert_eq!(result["updatedAt"], 4);
    }
}
