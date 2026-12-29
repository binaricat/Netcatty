use super::{merge_ai_session_lists, plan_chat_import, strip_ai_session_payload_for_sync};
use serde_json::{json, Value};
use std::collections::HashSet;

fn chat(id: &str, time: i64, message: &str) -> Value {
    json!({
        "id":id,"title":id,"agentId":"catty","createdAt":1,"updatedAt":time,
        "scope":{"type":"workspace","targetId":"local"},
        "messages":[{"id":message,"timestamp":time,"role":"user","content":message}]
    })
}

#[test]
fn cloud_chat_keeps_the_original_scope_and_each_devices_binding() {
    let mut local = chat("chat", 10, "original");
    local["scopeOrigin"] = json!({"type":"terminal","hostIds":["original-host"]});
    local["scopeLabel"] = "Original terminal".into();
    local["workspaceNameSnapshot"] = "Local workspace".into();
    local["scopeDangling"] = true.into();
    local["externalSessionId"] = "local-thread".into();
    let mut remote = local.clone();
    remote["scope"]["targetId"] = "other-device".into();
    remote["scopeOrigin"]["targetId"] = "stale".into();
    remote["updatedAt"] = 20.into();
    remote.as_object_mut().unwrap().remove("scopeLabel");
    let portable = strip_ai_session_payload_for_sync(&[remote.clone()]);
    assert_eq!(portable[0]["scope"], local["scopeOrigin"]);
    for key in ["scopeOrigin", "scopeDangling", "externalSessionId", "workspaceNameSnapshot"] {
        assert!(portable[0].get(key).is_none());
    }
    let restored = super::restore_local_chat_data(Some(std::slice::from_ref(&local)), Some(&[remote])).unwrap();
    for key in ["scope", "scopeOrigin", "scopeDangling", "workspaceNameSnapshot", "scopeLabel", "externalSessionId"] {
        assert_eq!(restored[0][key], local[key], "{key}");
    }
    assert_eq!(restored[0]["updatedAt"], 20);
    let mut cleared = portable[0].clone();
    cleared["scopeLabel"] = "".into();
    let cleared = super::restore_local_chat_data(Some(&[local]), Some(&[cleared])).unwrap();
    assert_eq!(cleared[0]["scopeLabel"], "");
    let fresh = super::restore_local_chat_data(None, Some(&portable)).unwrap();
    assert_eq!(fresh[0]["scope"], json!({"type":"terminal","hostIds":["original-host"]}));
    assert!(fresh[0].get("externalSessionId").is_none());
}

#[test]
fn merge_keeps_bindings_generation_and_new_turns_and_resets_changed_thread() {
    let mut local = chat("chat", 10, "original");
    local["scopeOrigin"] = json!({"type":"workspace","hostIds":["host"]});
    local["scopeDangling"] = true.into();
    local["workspaceNameSnapshot"] = "Local".into();
    local["externalSessionId"] = "existing".into();
    local["historyReset"] = json!({"at":8,"id":"home"});
    let mut archive = chat("chat", 20, "imported");
    archive["scope"] = json!({"type":"terminal","targetId":"other"});
    archive["externalSessionId"] = "different".into();
    archive["historyReset"] = json!({"at":50,"id":"foreign"});
    let current = [local.clone()];
    let imported = [archive, chat("new", 60, "new"), chat("busy", 70, "busy")];
    let result = plan_chat_import(&current, &imported, false, &HashSet::from(["busy".into()]));
    assert_eq!(
        (result.added, result.merged, result.replaced, result.skipped),
        (1, 1, 0, 1)
    );
    assert_eq!(result.changed, HashSet::from(["chat".into(), "new".into()]));
    assert_eq!(result.reset, HashSet::from(["chat".into()]));
    let row = &result.sessions[0];
    assert_eq!(
        row["messages"],
        json!([local["messages"][0], imported[0]["messages"][0]])
    );
    for key in [
        "scope",
        "scopeOrigin",
        "scopeDangling",
        "workspaceNameSnapshot",
        "historyReset",
    ] {
        assert_eq!(row[key], local[key]);
    }
    assert!(row.get("externalSessionId").is_none());
    assert_eq!(result.sessions[1], imported[1]);
    assert_eq!(current[0], local);
}

#[test]
fn merge_skips_unchanged_incompatible_and_busy_ids_and_keeps_local_thread_on_rename() {
    let mut local = chat("same", 10, "original");
    local["externalSessionId"] = "existing".into();
    let mut older = local.clone();
    older["updatedAt"] = 5.into();
    let mut conflict = chat("different", 50, "new");
    conflict["agentId"] = "another".into();
    let current = [
        local.clone(),
        chat("different", 10, "old"),
        chat("busy", 2, "old"),
    ];
    let result = plan_chat_import(
        &current,
        &[older, conflict, chat("busy", 9, "later")],
        false,
        &HashSet::from(["busy".into()]),
    );
    assert_eq!(result.sessions, current);
    assert!(result.changed.is_empty());
    assert_eq!(result.skipped, 3);

    let mut rename = local.clone();
    rename["title"] = "Approved".into();
    rename["userTitleUpdatedAt"] = 22.into();
    rename["updatedAt"] = 22.into();
    rename["externalSessionId"] = "foreign".into();
    rename["scopeOrigin"] = json!({"type":"workspace","hostIds":["remote"]});
    rename["historyReset"] = json!({"at":9,"id":"other"});
    let result = plan_chat_import(&current, &[rename], false, &HashSet::new());
    assert_eq!(result.merged, 1);
    assert!(result.reset.is_empty());
    let row = &result.sessions[0];
    assert_eq!(row["title"], "Approved");
    assert_eq!(row["externalSessionId"], "existing");
    assert!(row.get("scopeOrigin").is_none());
    assert!(row.get("historyReset").is_none());
}

#[test]
fn imported_duplicates_use_newest_then_last_occurrence_and_stable_activity_order() {
    let mut newer = chat("a", 5, "newer");
    newer["title"] = "Newest tie winner".into();
    let imported = [
        chat("a", 1, "old"),
        chat("b", 5, "b"),
        chat("a", 5, "no"),
        chat("c", 7, "c"),
        newer.clone(),
        chat("b", 1, "stale"),
    ];
    let result = plan_chat_import(&[chat("local", 2, "l")], &imported, false, &HashSet::new());
    assert_eq!(result.added, 3);
    assert_eq!(result.skipped, 0);
    assert_eq!(result.sessions[2], newer);
    let order: Vec<_> = result
        .sessions
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["local", "c", "a", "b"]);
    assert_eq!(result.sessions[3]["messages"][0]["content"], "b");
}

#[test]
fn replace_preserves_archive_membership_and_hydrates_matching_attachment_only() {
    let mut local = chat("chat", 10, "keep");
    local["messages"][0]["attachments"] =
        json!([{"base64Data":"SU1BR0U=","filename":"pic.png","mediaType":"image/png"}]);
    local["historyReset"] = json!({"at":5000000000000_i64,"id":"old"});
    local["externalSessionId"] = "previous".into();
    let mut archive = strip_ai_session_payload_for_sync(&[local.clone()]).remove(0);
    archive["historyReset"] = json!({"at":6000000000000_i64,"id":"incoming"});
    archive["scope"] = json!({"type":"global"});
    archive["updatedAt"] = 1.into();
    archive["messages"][0]["content"] = "Restored".into();
    local["messages"]
        .as_array_mut()
        .unwrap()
        .push(chat("chat", 15, "drop")["messages"][0].clone());
    let result = plan_chat_import(
        &[local.clone()],
        &[archive.clone(), chat("new", 30, "extra")],
        true,
        &HashSet::new(),
    );
    assert_eq!(
        (result.added, result.replaced, result.merged, result.skipped),
        (1, 1, 0, 0)
    );
    assert_eq!(result.reset, HashSet::from(["chat".into()]));
    let row = &result.sessions[0];
    assert_eq!(row["historyReset"]["at"], 6000000000001_i64);
    assert_ne!(
        row["historyReset"]["id"],
        result.sessions[1]["historyReset"]["id"]
    );
    assert!(result.sessions[1]["historyReset"]["id"].is_string());
    assert_eq!(row["updatedAt"], 1);
    assert_eq!(row["scope"], archive["scope"]);
    assert_eq!(row["messages"].as_array().unwrap().len(), 1);
    assert_eq!(row["messages"][0]["content"], "Restored");
    assert_eq!(
        row["messages"][0]["attachments"],
        local["messages"][0]["attachments"]
    );
    assert!(row.get("externalSessionId").is_none());
    let synced = merge_ai_session_lists(&[local], &result.sessions);
    assert_eq!(synced[0]["messages"], row["messages"]);
}

#[test]
fn replace_empty_archive_clears_messages_and_agent_change_alone_resets_thread() {
    let mut live = chat("chat", 50, "original");
    live["externalSessionId"] = "local".into();
    let mut archive = live.clone();
    archive["messages"] = json!([]);
    let plan = plan_chat_import(&[live.clone()], &[archive.clone()], true, &HashSet::new());
    assert_eq!(
        merge_ai_session_lists(&[live], &plan.sessions)[0]["messages"],
        json!([])
    );
    let mut other = archive.clone();
    other["agentId"] = "different".into();
    let result = plan_chat_import(&[archive], &[other], true, &HashSet::new());
    assert_eq!(result.reset, HashSet::from(["chat".into()]));
    assert!(result.sessions[0].get("externalSessionId").is_none());
    assert_eq!(result.sessions[0]["agentId"], "different");
}
