use super::*;

mod import;
pub use import::{plan_chat_import, ChatImportPlan};
mod message;
mod title;
#[cfg(test)]
mod title_tests;
#[cfg(test)]
mod reset_tests;
#[cfg(test)]
mod import_tests;

pub(super) fn strip_source_output_handles(value: &str) -> String {
    let re_handle_eq = Regex::new(r"\bhandleId=tool-output-[A-Za-z0-9-]+").unwrap();
    let re_json_handle =
        Regex::new(r#""handleId"\s*:\s*"tool-output-[A-Za-z0-9-]+""#).unwrap();
    let re_bare = Regex::new(r"\btool-output-[A-Za-z0-9-]+").unwrap();

    let s1 = re_handle_eq.replace_all(value, "[saved output remains in the original chat]");
    let s2 = re_json_handle.replace_all(
        &s1,
        r#""handleId":null,"note":"Saved output remains in the original chat""#,
    );
    re_bare
        .replace_all(&s2, "[saved output remains in the original chat]")
        .into_owned()
}

pub(super) fn strip_attachment_preview_handles(attachment: &mut Value) {
    if let Some(obj) = attachment.as_object_mut() {
        if let Some(preview) = obj.get("previewText").and_then(Value::as_str) {
            let cleaned = strip_source_output_handles(preview);
            obj.insert("previewText".into(), Value::String(cleaned));
        }
    }
}

pub(super) fn strip_message_continuation_state(message: &Value) -> Value {
    let Some(obj) = message.as_object() else {
        return message.clone();
    };
    let mut next = obj.clone();
    if let Some(content) = next.get("content").and_then(Value::as_str) {
        next.insert(
            "content".into(),
            Value::String(strip_source_output_handles(content)),
        );
    }
    if let Some(thinking) = next.get("thinking").and_then(Value::as_str) {
        next.insert(
            "thinking".into(),
            Value::String(strip_source_output_handles(thinking)),
        );
    }
    for field in ["attachments", "images"] {
        if let Some(Value::Array(arr)) = next.get_mut(field) {
            for att in arr.iter_mut() {
                strip_attachment_preview_handles(att);
            }
        }
    }
    if let Some(Value::Array(calls)) = next.get_mut("toolCalls") {
        for call in calls.iter_mut() {
            if let Some(call_obj) = call.as_object_mut() {
                let is_tool_output_read = call_obj.get("name").and_then(Value::as_str)
                    == Some("tool_output_read");
                if is_tool_output_read {
                    if let Some(args) = call_obj.get_mut("arguments").and_then(Value::as_object_mut)
                    {
                        if args
                            .get("handleId")
                            .and_then(Value::as_str)
                            .is_some_and(|h| h.starts_with("tool-output-"))
                        {
                            args.remove("handleId");
                        }
                    }
                }
            }
        }
    }
    if let Some(Value::Array(results)) = next.get_mut("toolResults") {
        for res in results.iter_mut() {
            if let Some(res_obj) = res.as_object_mut() {
                if let Some(content) = res_obj.get("content").and_then(Value::as_str) {
                    res_obj.insert(
                        "content".into(),
                        Value::String(strip_source_output_handles(content)),
                    );
                }
            }
        }
    }
    next.remove("statusText");
    next.remove("pendingApproval");
    Value::Object(next)
}

/// Remove device-local AI session state while keeping local attachment bytes
/// (`domain/syncMerge.ts:stripAiSessionDeviceState`).
pub fn strip_ai_session_device_state(session: &Value) -> Value {
    let Some(obj) = session.as_object() else {
        return session.clone();
    };
    let mut portable = obj.clone();
    let messages = match obj.get("messages").and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .map(|msg| {
                let Some(msg_obj) = msg.as_object() else {
                    return msg.clone();
                };
                let is_fork_like = msg_obj.get("id").and_then(Value::as_str).is_some()
                    && msg_obj.get("content").and_then(Value::as_str).is_some()
                    && matches!(
                        msg_obj.get("role").and_then(Value::as_str),
                        Some("user" | "assistant" | "system" | "tool")
                    );
                let mut next = if is_fork_like {
                    strip_message_continuation_state(msg)
                        .as_object()
                        .cloned()
                        .unwrap_or_else(|| msg_obj.clone())
                } else {
                    msg_obj.clone()
                };
                next.remove("statusText");
                next.remove("pendingApproval");
                if matches!(
                    next.get("executionStatus").and_then(Value::as_str),
                    Some("pending" | "running")
                ) {
                    next.insert("executionStatus".into(), Value::String("cancelled".into()));
                }
                Value::Object(next)
            })
            .collect(),
        None => Vec::new(),
    };
    portable.insert("messages".into(), Value::Array(messages));
    portable.remove("externalSessionId");
    portable.remove("workspaceNameSnapshot");
    Value::Object(portable)
}

pub(super) fn strip_attachment_blobs(attachments: &[Value]) -> Vec<Value> {
    const WHITELIST: [&str; 6] = [
        "mediaType",
        "filename",
        "terminalSelection",
        "vaultNoteId",
        "vaultNoteTitle",
        "lineCount",
    ];
    attachments
        .iter()
        .map(|att| {
            let Some(obj) = att.as_object() else {
                return att.clone();
            };
            let mut out = Map::new();
            for key in WHITELIST {
                if let Some(v) = obj.get(key) {
                    out.insert(key.into(), v.clone());
                }
            }
            out.insert("base64Data".into(), Value::String(String::new()));
            out.insert("contentUnavailable".into(), Value::Bool(true));
            Value::Object(out)
        })
        .collect()
}

/// Rebinding and forking keep the first scope, never a later device's target.
pub fn ai_session_scope_origin(session: &Value) -> Option<Value> {
    let scope = session.get("scopeOrigin").filter(|v| v.is_object()).unwrap_or(&session["scope"]);
    let kind = scope["type"].as_str()?;
    if !matches!(kind, "global" | "terminal" | "workspace") || scope.get("pluginId").is_some() {
        return None;
    }
    let mut origin = serde_json::json!({"type": kind});
    if let Some(ids) = scope["hostIds"].as_array().filter(|ids| !ids.is_empty()) {
        origin["hostIds"] = Value::Array(ids.clone());
    }
    Some(origin)
}

fn cloud_session(session: &Value) -> Value {
    let mut portable = strip_ai_session_device_state(session);
    if let Some(fields) = portable.as_object_mut() {
        fields.remove("scopeDangling");
        if fields.remove("scopeOrigin").is_some_and(|v| !v.is_null()) {
            if let Some(origin) = ai_session_scope_origin(session) {
                fields.insert("scope".into(), origin);
            }
        }
    }
    portable
}

/// Strip inline attachment blobs and device-local work state before cloud sync
/// (`domain/syncMerge.ts:stripAiSessionPayloadForSync`).
pub fn strip_ai_session_payload_for_sync(sessions: &[Value]) -> Vec<Value> {
    sessions
        .iter()
        .map(|session| {
            let mut portable = cloud_session(session);
            if let Some(obj) = portable.as_object_mut() {
                if let Some(Value::Array(msgs)) = obj.get_mut("messages") {
                    for msg in msgs.iter_mut() {
                        if let Some(mobj) = msg.as_object_mut() {
                            if let Some(Value::Array(atts)) = mobj.get("attachments") {
                                let stripped = strip_attachment_blobs(atts);
                                mobj.insert("attachments".into(), Value::Array(stripped));
                            }
                            if let Some(Value::Array(imgs)) = mobj.get("images") {
                                let stripped = strip_attachment_blobs(imgs);
                                mobj.insert("images".into(), Value::Array(stripped));
                            }
                        }
                    }
                }
            }
            portable
        })
        .collect()
}

pub(super) fn retain_available_attachments(preferred: &Value, other: &Value) -> Value {
    let Some(pref_obj) = preferred.as_object() else {
        return preferred.clone();
    };
    let Some(other_obj) = other.as_object() else {
        return preferred.clone();
    };
    let mut result = pref_obj.clone();

    for field in ["attachments", "images"] {
        let other_field = if field == "attachments" {
            "images"
        } else {
            "attachments"
        };
        let Some(Value::Array(attachments)) = result.get(field).cloned() else {
            continue;
        };
        let available = other_obj
            .get(field)
            .and_then(Value::as_array)
            .or_else(|| other_obj.get(other_field).and_then(Value::as_array));
        let Some(available) = available else {
            continue;
        };

        let mut used = BTreeSet::new();
        let next_atts: Vec<Value> = attachments
            .into_iter()
            .enumerate()
            .map(|(index, attachment)| {
                let Some(meta) = attachment.as_object() else {
                    return attachment;
                };
                let matches_fn = |candidate: &Value, cand_idx: usize, used: &BTreeSet<usize>| -> bool {
                    if used.contains(&cand_idx) {
                        return false;
                    }
                    let Some(cobj) = candidate.as_object() else {
                        return false;
                    };
                    let has_bytes = cobj
                        .get("base64Data")
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty());
                    if !has_bytes {
                        return false;
                    }
                    ["filename", "mediaType", "terminalSelection", "vaultNoteId"]
                        .iter()
                        .all(|&k| cobj.get(k) == meta.get(k))
                };

                let match_idx = if available
                    .get(index)
                    .is_some_and(|c| matches_fn(c, index, &used))
                {
                    Some(index)
                } else {
                    available
                        .iter()
                        .enumerate()
                        .find(|(ci, c)| matches_fn(c, *ci, &used))
                        .map(|(ci, _)| ci)
                };

                if let Some(mi) = match_idx {
                    used.insert(mi);
                }
                if meta
                    .get("base64Data")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty())
                {
                    return attachment;
                }
                let Some(mi) = match_idx else {
                    return attachment;
                };
                let Some(matched) = available[mi].as_object() else {
                    return attachment;
                };
                let mut restored = meta.clone();
                if let Some(b64) = matched.get("base64Data") {
                    restored.insert("base64Data".into(), b64.clone());
                }
                for key in ["previewText", "dataUrl", "filePath"] {
                    if let Some(v) = matched.get(key) {
                        restored.insert(key.into(), v.clone());
                    }
                }
                restored.remove("contentUnavailable");
                Value::Object(restored)
            })
            .collect();
        result.insert(field.into(), Value::Array(next_atts));
    }

    Value::Object(result)
}

pub(super) fn ai_message_key(message: &Value) -> String {
    if let Some(id) = message.get("id").and_then(Value::as_str) {
        return id.to_string();
    }
    let ts = message
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    format!("{ts}:{}", json_fingerprint(message))
}

pub(super) fn ai_message_timestamp(message: &Value) -> i64 {
    message
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

pub(super) fn merge_ai_message_order(a: &[Value], b: &[Value]) -> Vec<String> {
    let keys_a: Vec<String> = a.iter().map(ai_message_key).collect();
    let keys_b: Vec<String> = b.iter().map(ai_message_key).collect();
    let index_b: HashMap<&str, usize> = keys_b
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();

    let mut ordered_vec: Vec<String> = Vec::new();
    let mut ordered_set: BTreeSet<String> = BTreeSet::new();
    let mut push_unique = |k: String| {
        if ordered_set.insert(k.clone()) {
            ordered_vec.push(k);
        }
    };

    let append_segments = |left: &[Value],
                           right: &[Value],
                           push: &mut dyn FnMut(String)| {
        let left_key = left.first().map(ai_message_key);
        let right_key = right.first().map(ai_message_key);
        let left_first = match (&left_key, &right_key) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(lk), Some(rk)) => {
                let lt = ai_message_timestamp(&left[0]);
                let rt = ai_message_timestamp(&right[0]);
                lt < rt || (lt == rt && lk < rk)
            }
        };
        let order: [&[Value]; 2] = if left_first {
            [left, right]
        } else {
            [right, left]
        };
        for seg in order {
            for msg in seg {
                push(ai_message_key(msg));
            }
        }
    };

    let mut start_a = 0usize;
    let mut start_b = 0usize;
    for index_a in 0..keys_a.len() {
        let Some(&other_index) = index_b.get(keys_a[index_a].as_str()) else {
            continue;
        };
        if other_index < start_b {
            continue;
        }
        append_segments(&a[start_a..index_a], &b[start_b..other_index], &mut push_unique);
        push_unique(keys_a[index_a].clone());
        start_a = index_a + 1;
        start_b = other_index + 1;
    }
    append_segments(&a[start_a..], &b[start_b..], &mut push_unique);
    ordered_vec
}

pub(super) fn has_same_workspace_binding(a: &Value, b: &Value) -> bool {
    let sa = a.get("scope").and_then(Value::as_object);
    let sb = b.get("scope").and_then(Value::as_object);
    let (Some(sa), Some(sb)) = (sa, sb) else {
        return false;
    };
    let a_target = sa.get("targetId").and_then(Value::as_str);
    let b_target = sb.get("targetId").and_then(Value::as_str);
    sa.get("type").and_then(Value::as_str) == Some("workspace")
        && sb.get("type").and_then(Value::as_str) == Some("workspace")
        && a_target.is_some_and(|t| !t.is_empty())
        && a_target == b_target
}

pub(super) fn merge_ai_session_pair(a: &Value, b: &Value, base: Option<&Value>) -> Value {
    let a_updated = a.get("updatedAt").and_then(Value::as_i64).unwrap_or(0);
    let b_updated = b.get("updatedAt").and_then(Value::as_i64).unwrap_or(0);
    let (newer, older) = if b_updated > a_updated {
        (b, a)
    } else {
        (a, b)
    };

    let reset = message::reset_source(a, b);
    let merged_msgs = message::transcript(
        newer, older, base, reset, a_updated.max(b_updated), a_updated.min(b_updated),
    );
    let mut merged = newer.as_object().cloned().unwrap_or_default();
    merged.insert("updatedAt".into(), Value::Number(a_updated.max(b_updated).into()));

    title::merge(&mut merged, newer, older, base);
    if !merged.contains_key("scopeLabel") {
        if let Some(label) = older.get("scopeLabel").filter(|v| v.is_string()) {
            merged.insert("scopeLabel".into(), label.clone());
        }
    }

    let compaction_source = reset.map_or(newer, |(winner, _)| winner);
    if let Some((winner, _)) = reset {
        for field in ["historyReset", "contextCompaction"] {
            if let Some(value) = winner.get(field).filter(|v| !v.is_null()) {
                merged.insert(field.into(), value.clone());
            } else {
                merged.remove(field);
            }
        }
    }

    // Retain receiver's workspaceNameSnapshot when workspace binding is unchanged
    let has_ws_snap = merged
        .get("workspaceNameSnapshot")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    if !has_ws_snap {
        if let Some(old_snap) = older.get("workspaceNameSnapshot") {
            if !old_snap.is_null() && has_same_workspace_binding(newer, older) {
                merged.insert("workspaceNameSnapshot".into(), old_snap.clone());
            }
        }
    }

    // Invalidate contextCompaction if summarized portable prefix changed
    if let Some(count) = merged
        .get("contextCompaction")
        .and_then(Value::as_object)
        .and_then(|c| c.get("compactedMessageCount"))
        .and_then(Value::as_u64)
        .map(|n| n as usize)
    {
        let original = message::messages(compaction_source);
        if !message::same_transcript(
            &original[..count.min(original.len())],
            &merged_msgs[..count.min(merged_msgs.len())],
        ) {
            merged.remove("contextCompaction");
        }
    }

    merged.insert("messages".into(), Value::Array(merged_msgs));
    Value::Object(merged)
}

/// Merge local and incoming AI sessions, respecting explicit history replacements
/// (`domain/syncMerge.ts:mergeAiSessionLists`).
pub fn merge_ai_session_lists(local: &[Value], incoming: &[Value]) -> Vec<Value> {
    merge_ai_session_arrays(
        &[],
        local,
        incoming,
        None,
        EntityMergeOptions::default(),
    )
    .merged
}

/// Cloud sync decides which sessions survive, but attachment bytes and reusable native
/// threads belong to this device (application/syncPayload.ts, applyAiSessionData).
pub fn restore_local_chat_data(local: Option<&[Value]>, incoming: Option<&[Value]>) -> Option<Vec<Value>> {
    let Some(incoming)=incoming else{return local.map(<[Value]>::to_vec);};
    let incoming:Vec<_>=incoming.iter().map(cloud_session).collect();
    let ids:BTreeSet<_>=incoming.iter().filter_map(|row|row["id"].as_str()).collect();
    let survivors:Vec<_>=local.unwrap_or_default().iter().filter(|row|row["id"].as_str().is_some_and(|id|ids.contains(id))).cloned().collect();
    let mut merged=merge_ai_session_lists(&survivors,&incoming);
    restore_local_chat_bindings(&survivors, &mut merged);
    Some(merged)
}

/// Apply only to surviving IDs, after the cloud merge has resolved deletions.
pub fn restore_local_chat_bindings(local: &[Value], merged: &mut [Value]) {
    let by_id: HashMap<_, _> = local.iter().filter_map(|s| Some((s["id"].as_str()?, s))).collect();
    for session in merged {
        let Some(&original) = session["id"].as_str().and_then(|id| by_id.get(id)) else {
            continue;
        };
        if original["scopeOrigin"].is_object()
            || session["scope"]["targetId"].as_str().is_none_or(str::is_empty)
        {
            for key in ["scope", "scopeOrigin", "scopeDangling", "workspaceNameSnapshot"] {
                import::inherit(session, original, key);
            }
        }
        if let Some(fields) = session.as_object_mut() {
            fields.remove("externalSessionId");
        }
        if let Some(thread) = original["externalSessionId"].as_str().filter(|id| !id.is_empty()) {
            if original["agentId"] == session["agentId"]
                && message::same_transcript(message::messages(original), message::messages(session))
            {
                session["externalSessionId"] = thread.into();
            }
        }
    }
}


// ============================================================================
// Three-Way Merge Engine (`domain/syncMerge.ts`)
// ============================================================================
