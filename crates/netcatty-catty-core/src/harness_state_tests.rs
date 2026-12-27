use super::*;
use serde_json::json;

#[test]
fn turn_registry_enforces_agent_turn_busy_and_clears_only_matching_turn() {
    let mut reg = TurnLifecycleRegistry::default();
    assert!(reg.begin_turn("chat-1", "turn-a").is_ok());
    assert_eq!(reg.begin_turn("chat-1", "turn-b"), Err(AGENT_TURN_BUSY));
    assert!(!reg.finish_turn("chat-1", "turn-b"));
    assert!(reg.is_busy("chat-1"));
    assert!(reg.finish_turn("chat-1", "turn-a"));
    assert!(!reg.is_busy("chat-1"));
    assert!(reg.begin_turn("chat-1", "turn-b").is_ok());
}

#[test]
fn trace_store_bounds_capacity_per_session() {
    let mut store = TraceStore::new(2);
    for i in 0..3 {
        store.push(
            "chat-1",
            TraceEvent {
                timestamp_ms: i,
                turn_id: "t1".into(),
                kind: TraceEventKind::StepEnd,
                payload: json!({"step": i}),
            },
        );
    }
    let events = store.events("chat-1");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].timestamp_ms, 1);
    assert_eq!(events[1].timestamp_ms, 2);
    store.clear_session("chat-1");
    assert!(store.events("chat-1").is_empty());
}

#[test]
fn is_tool_result_error_classifies_objects_and_json_strings_and_exempts_shell_readiness_unknown() {
    assert_eq!(SHELL_READINESS_UNKNOWN_CODE, "SHELL_READINESS_UNKNOWN");

    // Structured JSON values
    assert!(!is_tool_result_error_value(&Value::Null));
    assert!(!is_tool_result_error_value(&json!({"ok": true, "stdout": "hi"})));
    assert!(is_tool_result_error_value(&json!({"error": "permission denied"})));
    assert!(is_tool_result_error_value(&json!({"ok": false})));
    assert!(!is_tool_result_error_value(&json!({
        "ok": false,
        "code": SHELL_READINESS_UNKNOWN_CODE,
        "error": "Shell prompt could not be verified"
    })));

    // Stringified JSON
    assert!(!is_tool_result_error_str("plain text output"));
    assert!(!is_tool_result_error_str(r#"{"ok":true}"#));
    assert!(is_tool_result_error_str(r#"{"error":"boom"}"#));
    assert!(is_tool_result_error_str(r#"{"ok":false,"detail":"failed"}"#));
    assert!(!is_tool_result_error_str(
        r#"{"ok":false,"code":"SHELL_READINESS_UNKNOWN","error":"prompt unrecognized"}"#
    ));
    assert!(is_shell_readiness_unknown_str(
        r#"{"ok":false,"code":"SHELL_READINESS_UNKNOWN"}"#
    ));
    assert!(!is_shell_readiness_unknown_str(r#"{"ok":false,"code":"OTHER"}"#));
}

#[test]
fn session_state_store_records_and_formats_compaction_reinjection() {
    let mut store = SessionStateStore::default();
    assert!(store.format_reinjection_block("c1", true).is_none());
    store.merge_from_user_goal("c1", "Restart the server");
    assert!(store.format_reinjection_block("c1", false).is_none());
    store.record_completed_command("c1", "systemctl restart nginx (exit 0)");
    store.record_saved_handle("c1", "out_123");
    let block = store.format_reinjection_block("c1", false).unwrap();
    assert!(!block.contains("Restart the server"));
    assert!(block.contains("systemctl restart nginx (exit 0)"));
    assert!(block.contains("out_123"));
    store.clear_session("c1");
    assert!(store.format_reinjection_block("c1", true).is_none());
}

#[test]
fn session_state_store_tracks_live_goals_tools_files_plan_and_exempts_readiness_unknown() {
    let mut store = SessionStateStore::default();
    store.merge_from_user_goal("chat-1", "Deploy nginx config and verify health");
    store.merge_from_assistant_content(
        "chat-1",
        "We decided to reload nginx gracefully without dropping connections.",
    );

    // terminal_execute updates active_hosts and completed_commands
    store.update_from_tool_result(
        "chat-1",
        "terminal_execute",
        Some(&json!({"sessionId": "sess-1", "command": "nginx -t"})),
        r#"{"ok":true,"stdout":"syntax is ok","exitCode":0}"#,
        false,
    );

    // SHELL_READINESS_UNKNOWN must NOT become an open blocker even when error/ok:false/is_error_flag are set
    store.update_from_tool_result(
        "chat-1",
        "terminal_execute",
        Some(&json!({"sessionId": "sess-1", "command": "uptime"})),
        r#"{"ok":false,"code":"SHELL_READINESS_UNKNOWN","error":"unrecognized prompt"}"#,
        true,
    );
    assert!(
        store.get("chat-1").unwrap().blockers.is_empty(),
        "SHELL_READINESS_UNKNOWN must never be recorded as a session blocker"
    );

    // Genuine error IS recorded as a blocker
    store.update_from_tool_result(
        "chat-1",
        "sftp_write",
        Some(&json!({"path": "/etc/nginx/nginx.conf"})),
        r#"{"ok":false,"error":"EACCES permission denied"}"#,
        false,
    );

    // Background job lifecycle: start -> poll running -> stop -> poll completed
    store.update_from_tool_result(
        "chat-1",
        "terminal_start",
        Some(&json!({"sessionId": "sess-1", "command": "tail -f /var/log/nginx/error.log"})),
        r#"{"ok":true,"jobId":"job-7","status":"running","nextOffset":120}"#,
        false,
    );
    store.update_from_tool_result(
        "chat-1",
        "terminal_poll",
        Some(&json!({"jobId": "job-7"})),
        r#"{"ok":true,"jobId":"job-7","status":"running","nextOffset":480}"#,
        false,
    );
    assert_eq!(
        store.get("chat-1").unwrap().active_jobs["job-7"].next_offset,
        480
    );

    // Terminal read cursor + file changes + plan items
    store.update_from_tool_result(
        "chat-1",
        "terminal_read_context",
        Some(&json!({"sessionId": "sess-1", "range": "tail"})),
        r#"{"ok":true,"startLine":10,"endLine":90}"#,
        false,
    );
    store.merge_file_changes("chat-1", &["/etc/nginx/sites-enabled/app.conf".into()]);
    store.merge_plan(
        "chat-1",
        &[
            ("Validate nginx config".into(), true),
            ("Reload nginx service".into(), false),
        ],
    );

    let block = store.format_reinjection_block("chat-1", true).unwrap();
    assert!(block.contains("User goal: Deploy nginx config and verify health"));
    assert!(block.contains("Decisions: reload nginx gracefully without dropping connections."));
    assert!(block.contains("Active hosts: sess-1 (last: uptime)"));
    assert!(block.contains("job-7 (status=running, offset=480, session=sess-1, command=tail -f /var/log/nginx/error.log)"));
    assert!(block.contains("Terminal read cursors: sess-1 (tail, lines=10-90)"));
    assert!(block.contains("Edited files: /etc/nginx/sites-enabled/app.conf"));
    assert!(block.contains("Plan: [done] Validate nginx config; [todo] Reload nginx service"));
    assert!(block.contains("Open blockers: sftp_write:"));
    assert!(block.contains("nginx -t (exit 0)"));

    // session_close prunes host, read cursor, and jobs tied to sess-1
    store.update_from_tool_result(
        "chat-1",
        "session_close",
        Some(&json!({"sessionId": "sess-1"})),
        r#"{"ok":true}"#,
        false,
    );
    let state = store.get("chat-1").unwrap();
    assert!(state.active_hosts.is_empty());
    assert!(state.terminal_read_cursors.is_empty());
    assert!(state.active_jobs.is_empty());
}


#[test]
fn retained_user_task_reinjection_keeps_newest_amendment_after_legacy_cap() {
    let mut store = SessionStateStore::default();
    let task = format!("Original user request: {}\nSubsequent user request: {}\nSubsequent user request: newest batch B3",
        "initial constraint ".repeat(20), "old amendment ".repeat(24));
    assert!(task.chars().count() > 500 && task.chars().count() < 1600);
    store.merge_from_retained_user_task("catty", &task);
    let block = store.format_reinjection_block("catty", true).unwrap();
    assert!(block.contains(&task));
    assert!(block.contains("newest batch B3"));
    assert!(store.format_reinjection_block("catty", false).is_none());
    store.merge_from_user_goal("external", &task);
    assert_eq!(store.get("external").unwrap().user_goal.as_ref().unwrap().chars().count(),500);
}
