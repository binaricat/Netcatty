use super::*;
use serde_json::json;

fn both_ways(base: Option<Value>, left: Value, right: Value, verify: impl Fn(&Value)) {
    let payload = |session: &Value| SyncPayload {
        ai_sessions: Some(vec![session.clone()]),
        ..Default::default()
    };
    for (a, b) in [(&left, &right), (&right, &left)] {
        let merged = if let Some(base) = &base {
            merge_sync_payloads(
                Some(&payload(base)),
                &payload(a),
                &payload(b),
                Default::default(),
            )
            .payload
            .ai_sessions
            .unwrap()
        } else {
            merge_ai_session_lists(std::slice::from_ref(a), std::slice::from_ref(b))
        };
        assert_eq!(merged.len(), 1);
        verify(&merged[0]);
    }
}

#[test]
fn user_title_survives_new_activity_but_a_later_manual_rename_wins() {
    let user = json!({"id":"chat","title":"Chosen","updatedAt":10,"titleUpdatedAt":10,
        "userTitleUpdatedAt":10,"messages":[{"id":"m"}]});
    let mut active = json!({"id":"chat","title":"Auto","updatedAt":90,"titleUpdatedAt":80,
        "messages":[{"id":"m"},{"id":"next"}]});
    both_ways(None, user.clone(), active.clone(), |row| {
        assert_eq!(row["title"], "Chosen");
        assert_eq!(row["userTitleUpdatedAt"], 10);
        assert_eq!(row["titleUpdatedAt"], 80);
        assert_eq!(row["updatedAt"], 90);
        assert_eq!(row["messages"][1]["id"], "next");
    });
    active["userTitleUpdatedAt"] = json!(11);
    active["title"] = json!("Approved");
    both_ways(None, user, active, |row| {
        assert_eq!(row["title"], "Approved");
        assert_eq!(row["userTitleUpdatedAt"], 11);
    });
}

#[test]
fn equal_clocks_match_javascript_utf16_ties_for_automatic_and_protected_titles() {
    let mut left = json!({"id":"chat","title":"🦀","titleUpdatedAt":200,"updatedAt":300});
    let mut right = json!({"id":"chat","title":"\u{e000}","titleUpdatedAt":200,"updatedAt":200});
    both_ways(None, left.clone(), right.clone(), |row| {
        assert_eq!(row["title"], "\u{e000}");
    });
    left["userTitleUpdatedAt"] = json!(100.25);
    right["userTitleUpdatedAt"] = json!(100.25);
    both_ways(None, left, right, |row| {
        assert_eq!(row["title"], "🦀");
    });
}

#[test]
fn legacy_rename_uses_activity_clock_but_stale_pre_base_title_never_wins() {
    let base = json!({"id":"chat","title":"Deploy","titleUpdatedAt":200,"updatedAt":200});
    let active = json!({"id":"chat","title":"Deploy","titleUpdatedAt":200,"updatedAt":500});
    let legacy = json!({"id":"chat","title":"Renamed","titleUpdatedAt":200,"updatedAt":300});
    both_ways(Some(base.clone()), legacy, active, |row| {
        assert_eq!(row["title"], "Renamed");
        assert_eq!(row["titleUpdatedAt"], 300);
        assert_eq!(row["updatedAt"], 500);
    });
    let stale = json!({"id":"chat","title":"New Chat","titleUpdatedAt":100,"updatedAt":800});
    both_ways(Some(base.clone()), base, stale, |row| {
        assert_eq!(row["title"], "Deploy");
        assert_eq!(row["titleUpdatedAt"], 200);
    });
}

#[test]
fn unclocked_legacy_title_with_base_and_without_base() {
    let base = json!({"id":"chat","title":"Default","updatedAt":20});
    let active = json!({"id":"chat","title":"Default","updatedAt":100});
    let legacy = json!({"id":"chat","title":"Rename","updatedAt":40});
    both_ways(Some(base), legacy.clone(), active.clone(), |row| {
        assert_eq!(row["title"], "Rename");
        assert_eq!(row["titleUpdatedAt"], 40);
    });
    both_ways(None, legacy, active, |row| {
        assert_eq!(row["title"], "Default");
        assert!(row.get("titleUpdatedAt").is_none());
    });
}

#[test]
fn rename_does_not_rewind_finished_turns_across_replicas() {
    let base = json!({"id":"chat","title":"Default","updatedAt":100,
        "messages":[{"id":"reply","content":"Partial"}]});
    let mut rename = json!({"id":"chat","title":"Renamed","titleUpdatedAt":300,"updatedAt":300,
        "messages":[{"id":"reply","content":"Partial"}]});
    let mut done = json!({"id":"chat","title":"Default","updatedAt":200,
        "messages":[{"id":"reply","content":"Complete reply"}]});
    both_ways(Some(base), rename.clone(), done.clone(), |row| {
        assert_eq!(row["title"], "Renamed");
        assert_eq!(row["messages"][0]["content"], "Complete reply");
    });
    done["messages"][0]["content"] = json!("Partial becomes complete");
    both_ways(None, rename.clone(), done.clone(), |row| {
        assert_eq!(row["messages"][0]["content"], "Partial becomes complete");
    });
    rename["messages"][0]["updatedAt"] = json!(110);
    done["messages"][0] = json!({"id":"reply","content":"Complete","updatedAt":250});
    both_ways(None, rename, done, |row| {
        assert_eq!(row["title"], "Renamed");
        assert_eq!(row["messages"][0]["content"], "Complete");
    });
}
