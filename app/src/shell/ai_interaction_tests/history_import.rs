use super::*;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use crate::shell::ui_test_support::{click, offline_window};

fn session(id: &str, turn: &str, at: u64) -> Value {
    json!({
        "id": id, "title": turn, "agentId": "catty",
        "scope": {"type":"terminal", "targetId": format!("terminal-{turn}")},
        "createdAt": 1, "updatedAt": at,
        "messages": [{"id": turn, "role": "user", "timestamp": at, "content": turn}]
    })
}

fn read_session(store: &ChatSessionStore, id: &str) -> Value {
    let rows = store.read().unwrap();
    let mut matches = rows.into_iter().filter(|row| row["id"] == id);
    let row = matches.next().expect("missing chat");
    assert!(matches.next().is_none(), "import duplicated a chat ID");
    row
}

#[::core::prelude::v1::test]
fn history_import_merges_same_id_without_replacing_turns_or_scope() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let mut local = session("shared", "local", 100);
    local["externalSessionId"] = json!("previous-thread");
    store.save(local.clone(), None).unwrap();
    let archive = session("shared", "backup", 200);
    let path = dir.path().join("merge.json");
    std::fs::write(&path, serde_json::to_vec(&[archive]).unwrap()).unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    history_rows::open_chat_history(&shell, &mut ui, "history-merge");
    click(&mut ui, "ai-history-files");
    click(&mut ui, "ai-history-import");
    assert!(ui
        .debug_bounds("ai-history-replace-dialog-confirm")
        .is_none());
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        Some(vec![path.clone()])
    });
    let merged = await_window(&mut ui, |_| {
        let row = read_session(&store, "shared");
        (row["title"] == "backup").then_some(row)
    });
    assert_eq!(merged["scope"], local["scope"]);
    assert_eq!(merged["messages"][0]["content"], "local");
    assert_eq!(merged["messages"][1]["content"], "backup");
    assert_eq!(merged["messages"].as_array().unwrap().len(), 2);
    assert!(merged["historyReset"].is_null());
    assert!(merged["externalSessionId"].is_null());
}

#[::core::prelude::v1::test]
fn history_replace_confirms_before_picker_and_resets_only_matching_transcripts() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatSessionStore::new(dir.path().into());
    let local = session("shared", "local-only", 500);
    store.save(local.clone(), None).unwrap();
    store
        .save(session("other", "untouched", 300), None)
        .unwrap();
    let archive = session("shared", "archived", 100);
    let path = dir.path().join("replace.json");
    std::fs::write(&path, serde_json::to_vec(&[archive.clone()]).unwrap()).unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    history_rows::open_chat_history(&shell, &mut ui, "history-replace");
    click(&mut ui, "ai-history-global");
    await_window(&mut ui, |u| u.debug_bounds("ai-manager-row-1"));
    let before = store.read().unwrap();
    let open_dialog = |ui: &mut VisualTestContext| {
        click(ui, "ai-history-files");
        click(ui, "ai-history-replace");
        await_window(ui, |u| u.debug_bounds("ai-history-replace-dialog-confirm"));
        ui.update(|window, cx| {
            use gpui_kit::test::TestQueryExt;
            let labels = netcatty_ui::i18n::Messages::current(cx);
            let warning = labels.text("ai.chat.replaceFromBackupMessage");
            assert!(window.try_find_by_label(warning).is_some());
        });
        assert!(ui.debug_bounds("ai-history-file-menu").is_none());
        assert!(!app.did_prompt_for_paths());
        assert_eq!(store.read().unwrap(), before);
    };

    open_dialog(&mut ui);
    click(&mut ui, "ai-history-replace-dialog-cancel");
    ui.run_until_parked();
    assert!(ui
        .debug_bounds("ai-history-replace-dialog-confirm")
        .is_none());
    assert!(!app.did_prompt_for_paths());
    assert_eq!(store.read().unwrap(), before);

    open_dialog(&mut ui);
    click(&mut ui, "ai-history-replace-dialog-confirm");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(store.read().unwrap(), before);

    open_dialog(&mut ui);
    click(&mut ui, "ai-history-replace-dialog-confirm");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.files && !opts.multiple && !opts.directories);
        Some(vec![path.clone()])
    });
    let restored = await_window(&mut ui, |_| {
        let row = read_session(&store, "shared");
        row["historyReset"]["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
            .then_some(row)
    });
    assert!(restored["historyReset"]["at"].as_f64().unwrap() > 0.);
    assert_eq!(restored["messages"], archive["messages"]);
    assert_eq!(restored["scope"], archive["scope"]);
    assert_eq!(
        read_session(&store, "other")["messages"][0]["content"],
        "untouched"
    );
    assert_eq!(store.read().unwrap().len(), 2);

    let backups = std::fs::read_dir(dir.path().join("ai-sessions-backup")).unwrap();
    assert!(
        backups.flatten().any(|file| {
            std::fs::read(file.path())
                .ok()
                .and_then(|raw| serde_json::from_slice::<Vec<Value>>(&raw).ok())
                .is_some_and(|rows| rows == before)
        }),
        "the previous transcript must be recoverable"
    );

    // A late sync from the newer pre-replacement generation must not resurrect the old turn.
    for (a, b) in [(&local, &restored), (&restored, &local)] {
        let rows = netcatty_domain::sync::merge_ai_session_lists(
            std::slice::from_ref(a),
            std::slice::from_ref(b),
        );
        assert_eq!(rows[0]["messages"], archive["messages"]);
    }
}
