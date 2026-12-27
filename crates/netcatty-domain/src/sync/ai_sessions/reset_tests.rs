use super::*;
use serde_json::json;

fn pair(a: &Value, b: &Value) -> Value {
    merge_ai_session_lists(std::slice::from_ref(a), std::slice::from_ref(b)).remove(0)
}

#[test]
fn reset_preserves_replacement_order_and_compaction_independent_of_title_and_activity() {
    let current = json!({"id":"chat","updatedAt":800,"title":"Chosen","userTitleUpdatedAt":700,
        "contextCompaction":{"compactedMessageCount":1,"summary":"Wrong generation"},
        "messages":[{"id":"undo"},{"id":"discarded"}]});
    let mut restored = json!({"id":"chat","updatedAt":100,"title":"Older","historyReset":{"at":900,"id":"restore"},
        "contextCompaction":{"compactedMessageCount":1,"summary":"Restored"},
        "messages":[{"id":"z","content":"First"},{"id":"a","content":"Second"}]});
    for merged in [pair(&current, &restored), pair(&restored, &current)] {
        assert_eq!(merged["messages"], restored["messages"]);
        assert_eq!(merged["historyReset"], restored["historyReset"]);
        assert_eq!(merged["contextCompaction"], restored["contextCompaction"]);
        assert_eq!(merged["title"], "Chosen");
        assert_eq!(merged["updatedAt"], 800);
    }
    restored
        .as_object_mut()
        .unwrap()
        .remove("contextCompaction");
    restored["messages"] = json!([]);
    let empty = pair(&current, &restored);
    assert!(empty.get("contextCompaction").is_none());
    assert_eq!(empty["messages"], json!([]));
}

#[test]
fn same_generation_accepts_new_turns_but_equal_reset_times_choose_by_id() {
    let restored = json!({"id":"chat","updatedAt":90,"historyReset":{"at":100,"id":"b"},
        "messages":[{"id":"m1"}]});
    let mut next = restored.clone();
    next["updatedAt"] = json!(120);
    next["messages"] = json!([{"id":"m1"},{"id":"m2"}]);
    for merged in [pair(&restored, &next), pair(&next, &restored)] {
        assert_eq!(merged["messages"], next["messages"]);
    }
    next["historyReset"]["id"] = json!("a");
    for merged in [pair(&restored, &next), pair(&next, &restored)] {
        assert_eq!(merged["messages"], restored["messages"]);
        assert_eq!(merged["historyReset"], restored["historyReset"]);
    }
}

#[test]
fn synced_reset_only_borrows_local_attachment_bytes_from_surviving_turns() {
    let attachment = json!({"filename":"kept.png","mediaType":"image/png","base64Data":"SU1BR0U="});
    let local = json!({"id":"chat","updatedAt":800,"externalSessionId":"old-thread","messages":[
        {"id":"keep","content":"Old","attachments":[attachment]},
        {"id":"discard","content":"Discarded","attachments":[attachment]}]});
    let replacement = json!({"id":"chat","updatedAt":10,"historyReset":{"at":900,"id":"restore"},
        "messages":[{"id":"keep","content":"Restored","attachments":[attachment]}]});
    let cloud = strip_ai_session_payload_for_sync(&[replacement]);
    assert_eq!(cloud[0]["messages"][0]["attachments"][0]["base64Data"], "");
    let local_copy =
        restore_local_chat_data(Some(std::slice::from_ref(&local)), Some(&cloud)).unwrap();
    assert!(local_copy[0].get("externalSessionId").is_none());
    for row in [
        pair(&local, &cloud[0]),
        pair(&cloud[0], &local),
        local_copy[0].clone(),
    ] {
        assert_eq!(row["historyReset"], cloud[0]["historyReset"]);
        assert_eq!(
            row["messages"],
            json!([{"id":"keep","content":"Restored","attachments":[attachment]}])
        );
    }
}

#[test]
fn reset_does_not_bypass_session_tombstones_or_one_sided_deletions() {
    let session = json!({"id":"chat","updatedAt":300,"historyReset":{"at":900,"id":"restore"},
        "messages":[{"id":"m"}]});
    let stale = std::slice::from_ref(&session);
    let empty = BTreeSet::new();
    let deleted = BTreeSet::from(["chat".to_string()]);
    for (left, right, local, remote) in [
        (stale, &[][..], &empty, &deleted),
        (&[][..], stale, &deleted, &empty),
    ] {
        for preserve_deletions in [false, true] {
            let settings = EntityMergeOptions {
                preserve_deletions,
                ..Default::default()
            };
            let no_base = merge_ai_session_arrays(
                &[],
                left,
                right,
                Some(SideTombstones { local, remote }),
                settings,
            );
            let with_base = merge_ai_session_arrays(stale, left, right, None, settings);
            assert_eq!(no_base.merged.len(), usize::from(preserve_deletions));
            assert_eq!(with_base.merged.len(), usize::from(preserve_deletions));
        }
    }
    let mut changed = session.clone();
    changed["messages"] = json!([{"id":"m"},{"id":"new"}]);
    let edited = merge_ai_session_arrays(stale, &[changed.clone()], &[], None, Default::default());
    assert_eq!(edited.merged, vec![changed]);
}

#[test]
fn revision_only_update_keeps_local_thread_and_compaction_while_new_content_drops_both() {
    let local = json!({"id":"chat","updatedAt":800,"externalSessionId":"local",
        "contextCompaction":{"compactedMessageCount":1,"summary":"Ready"},
        "messages":[{"id":"reply","content":"Ready","updatedAt":5}]});
    let mut remote = json!({"id":"chat","updatedAt":600,"externalSessionId":"remote",
        "messages":[{"id":"reply","content":"Ready","updatedAt":6}]});
    let apply = |other: &Value| {
        restore_local_chat_data(
            Some(std::slice::from_ref(&local)),
            Some(std::slice::from_ref(other)),
        )
        .unwrap()
        .remove(0)
    };
    let same = apply(&remote);
    assert_eq!(same["messages"][0]["updatedAt"], 6);
    assert_eq!(same["contextCompaction"], local["contextCompaction"]);
    assert_eq!(same["externalSessionId"], "local");
    remote["messages"][0]["content"] = json!("New answer");
    let changed = apply(&remote);
    assert_eq!(changed["messages"][0]["content"], "New answer");
    assert!(changed.get("contextCompaction").is_none());
    assert!(changed.get("externalSessionId").is_none());
}
