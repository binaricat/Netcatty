//! Explicit file imports, matching application/state/aiSessionsBackup.ts.
//! The caller validates the archive and decides when to commit the plan.
use super::{merge_ai_session_pair, message};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct ChatImportPlan {
    pub sessions: Vec<Value>,
    /// Accepted archive IDs, including identical rows but excluding busy or incompatible sessions.
    pub accepted: HashSet<String>,
    pub changed: HashSet<String>,
    /// Existing sessions whose provider or portable transcript changed.
    pub reset: HashSet<String>,
    pub added: usize,
    pub merged: usize,
    pub replaced: usize,
    /// Unique imported IDs left unchanged, including busy sessions.
    pub skipped: usize,
}

/// Compute the proposed session list without changing storage or live threads.
/// Input sessions should already have passed archive validation. Existing rows
/// retain their order. New rows follow them in descending archive activity order.
pub fn plan_chat_import(
    current: &[Value],
    imported: &[Value],
    replace: bool,
    skip: &HashSet<String>,
) -> ChatImportPlan {
    plan(current, imported, replace, skip, || {
        (
            chrono::Utc::now().timestamp_millis(),
            uuid::Uuid::new_v4().to_string(),
        )
    })
}

fn activity(row: &Value) -> f64 {
    row["updatedAt"].as_f64().unwrap_or_default()
}

fn unique(rows: &[Value], archive: bool) -> Vec<&Value> {
    let mut result: Vec<&Value> = Vec::new();
    let mut index = HashMap::<&str, usize>::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        if let Some(&slot) = index.get(id) {
            if !archive || activity(row) >= activity(result[slot]) {
                result[slot] = row;
            }
        } else {
            index.insert(id, result.len());
            result.push(row);
        }
    }
    if archive {
        result.sort_by(|a, b| {
            activity(b)
                .partial_cmp(&activity(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    result
}

pub(super) fn inherit(row: &mut Value, original: &Value, key: &str) {
    if let Some(obj) = row.as_object_mut() {
        if let Some(value) = original.get(key) {
            obj.insert(key.into(), value.clone());
        } else {
            obj.remove(key);
        }
    }
}

fn plan(
    current: &[Value],
    imported: &[Value],
    replace: bool,
    skip: &HashSet<String>,
    mut reset_stamp: impl FnMut() -> (i64, String),
) -> ChatImportPlan {
    let current = unique(current, false);
    let positions: HashMap<_, _> = current
        .iter()
        .enumerate()
        .filter_map(|(i, row)| Some((row["id"].as_str()?, i)))
        .collect();
    let imported = unique(imported, true);
    let mut result = ChatImportPlan {
        sessions: current.iter().copied().cloned().collect(),
        skipped: imported.len(),
        ..Default::default()
    };
    for entry in imported {
        let Some(id) = entry["id"].as_str() else {
            continue;
        };
        if skip.contains(id) {
            continue;
        }
        let slot = positions.get(id).copied();
        let previous = slot.map(|i| current[i]);
        let mut incoming = entry.clone();
        if replace {
            let (now, token) = reset_stamp();
            let at = previous
                .into_iter()
                .chain([entry])
                .map(|row| {
                    row["historyReset"]["at"]
                        .as_i64()
                        .unwrap_or_default()
                        .saturating_add(1)
                })
                .fold(now, i64::max);
            incoming["historyReset"] = json!({"at":at,"id":token});
        }
        if let Some(i) = slot {
            let local = current[i];
            if !replace {
                if entry["agentId"] != local["agentId"] {
                    continue;
                }
                inherit(&mut incoming, local, "historyReset");
            }
            result.accepted.insert(id.to_owned());
            let mut merged = merge_ai_session_pair(local, &incoming, None);
            let mut next = if replace {
                // Preserve archive metadata and exact membership, using the
                // synchronized turns to recover matching local attachments.
                incoming["messages"] = merged["messages"].take();
                incoming
            } else {
                for key in [
                    "scope",
                    "scopeDangling",
                    "scopeOrigin",
                    "workspaceNameSnapshot",
                    "historyReset",
                ] {
                    inherit(&mut merged, local, key);
                }
                merged
            };
            let changed_thread = next["agentId"] != local["agentId"]
                || !message::same_transcript(message::messages(local), message::messages(&next));
            if changed_thread {
                if let Some(obj) = next.as_object_mut() {
                    obj.remove("externalSessionId");
                }
            } else {
                inherit(&mut next, local, "externalSessionId");
            }
            if &next == local {
                continue;
            }
            if changed_thread {
                result.reset.insert(id.to_owned());
            }
            result.sessions[i] = next;
            if replace {
                result.replaced += 1;
            } else {
                result.merged += 1;
            }
        } else {
            result.accepted.insert(id.to_owned());
            result.sessions.push(incoming);
            result.added += 1;
        }
        result.changed.insert(id.to_owned());
        result.skipped -= 1;
    }
    result
}
