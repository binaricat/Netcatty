//! A later rename must not overwrite a reply completed on the other device.
use super::retain_available_attachments;
use serde_json::Value;

fn merge(
    earlier: &Value,
    later: &Value,
    base: Option<&Value>,
    older_activity: i64,
    newer_activity: i64,
) -> Value {
    let a = earlier.get("updatedAt").and_then(Value::as_i64);
    let b = later.get("updatedAt").and_then(Value::as_i64);
    let first = earlier.get("content");
    let second = later.get("content");
    let prefer_earlier = if a.is_some() && b.is_some() && a != b {
        a > b
    } else if first == second {
        a.is_some_and(|revision| revision > b.unwrap_or(newer_activity))
    } else if let Some(original) =
        base.filter(|row| row.get("content") == first || row.get("content") == second)
    {
        original.get("content") == second
    } else if a.is_none() && b.is_some_and(|revision| revision > older_activity) {
        false
    } else if b.is_none() && a.is_some_and(|revision| revision > newer_activity) {
        true
    } else {
        let l = first.and_then(Value::as_str).unwrap_or_default();
        let r = second.and_then(Value::as_str).unwrap_or_default();
        if l.starts_with(r) || r.starts_with(l) {
            l.len() > r.len()
        } else if a != b {
            b.is_none() && a.is_some_and(|revision| revision > newer_activity)
        } else {
            older_activity == newer_activity && l.encode_utf16().cmp(r.encode_utf16()).is_gt()
        }
    };
    if prefer_earlier {
        retain_available_attachments(earlier, later)
    } else {
        retain_available_attachments(later, earlier)
    }
}

pub(super) fn messages(row: &Value) -> &[Value] {
    row.get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

pub(super) fn reset_source<'a>(a: &'a Value, b: &'a Value) -> Option<(&'a Value, &'a Value)> {
    use std::cmp::Ordering;
    fn reset(row: &Value) -> (i64, &str) {
        let r = &row["historyReset"];
        (
            r["at"].as_i64().unwrap_or_default(),
            r["id"].as_str().unwrap_or_default(),
        )
    }
    let (left, left_id) = reset(a);
    let (right, right_id) = reset(b);
    let order = left.cmp(&right).then_with(|| {
        if left_id == right_id {
            Ordering::Equal
        } else {
            crate::collation::compare(left_id, right_id)
        }
    });
    match order {
        Ordering::Greater => Some((a, b)),
        Ordering::Less => Some((b, a)),
        Ordering::Equal => None,
    }
}

/// Merge turns within a single restore generation. A losing generation may
/// supply local attachment bodies but must never supply text or additional turns.
pub(super) fn transcript(
    newer: &Value,
    older: &Value,
    base: Option<&Value>,
    reset: Option<(&Value, &Value)>,
    newer_at: i64,
    older_at: i64,
) -> Vec<Value> {
    use super::{ai_message_key, merge_ai_message_order};
    use std::collections::HashMap;
    fn index(rows: &[Value]) -> HashMap<String, &Value> {
        rows.iter().map(|row| (ai_message_key(row), row)).collect()
    }
    let (first, second, attachments) = match reset {
        Some((winner, other)) => (messages(winner), &[][..], index(messages(other))),
        None => (messages(older), messages(newer), HashMap::new()),
    };
    let base_messages = base
        .filter(|row| row["historyReset"]["id"] == newer["historyReset"]["id"])
        .map(|row| index(messages(row)))
        .unwrap_or_default();
    let mut seen = HashMap::new();
    let mut order = Vec::new();
    for msg in first.iter().chain(second) {
        let key = ai_message_key(msg);
        let next = match seen.get(&key) {
            Some(existing) => merge(
                existing,
                msg,
                base_messages.get(&key).copied(),
                older_at,
                newer_at,
            ),
            None => {
                if reset.is_some() {
                    order.push(key.clone());
                }
                attachments.get(&key).map_or_else(
                    || msg.clone(),
                    |other| retain_available_attachments(msg, other),
                )
            }
        };
        seen.insert(key, next);
    }
    if reset.is_none() {
        let keys = |rows: &[Value]| {
            serde_json::to_string(&rows.iter().map(ai_message_key).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        order = if newer_at != older_at
            || keys(second)
                .encode_utf16()
                .cmp(keys(first).encode_utf16())
                .is_le()
        {
            merge_ai_message_order(second, first)
        } else {
            merge_ai_message_order(first, second)
        };
    }
    order
        .into_iter()
        .filter_map(|key| seen.remove(&key))
        .collect()
}

/// Electron's aiSessionTranscriptsEqual ignores per-message revision metadata
/// while comparing the synchronized contents used by summaries and SDK threads.
pub(super) fn same_transcript(left: &[Value], right: &[Value]) -> bool {
    fn portable(messages: &[Value]) -> Value {
        let mut stripped = super::strip_ai_session_payload_for_sync(&[serde_json::json!({
            "messages": messages
        })]);
        let mut items = stripped[0]["messages"].take();
        if let Some(entries) = items.as_array_mut() {
            for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
                entry.remove("updatedAt");
            }
        }
        items
    }
    left.len() == right.len() && (left == right || portable(left) == portable(right))
}
