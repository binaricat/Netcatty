use super::*;
use serde_json::json;

fn call(name: &str, id: &str, status: AiToolCallStatus, output: Option<&str>) -> LiveToolCall {
    LiveToolCall {
        id: id.into(),
        tool_name: name.into(),
        display_owner: None,
        result_in_separate_row: false,
        result_tool_name: None,
        command: String::new(),
        frozen_review_command: None,
        output: output.map(|v| v.to_owned().into()),
        status,
        expanded: true,
        command_expanded: false,
        command_copied: false,
    }
}

#[::core::prelude::v1::test]
fn job_alerts_only_affect_display_copies_and_preserve_group_targets() {
    use AiToolCallStatus::{Completed, Error};
    let cases = [
        (
            "terminal_poll",
            r#"{"ok":true,"status":"running","error":null}"#,
            Completed,
        ),
        (
            "terminal_stop",
            r#"{"ok":true,"status":"stopping","completed":false,"error":"Cancellation requested"}"#,
            Error,
        ),
        (
            "terminal_stop",
            r#"{"ok":true,"status":"cancelled","completed":true,"error":"Cancelled","exitCode":130}"#,
            Error,
        ),
        (
            "terminal_poll",
            r#"{"ok":true,"status":"cancelled","error":"Cancelled"}"#,
            Error,
        ),
        (
            "terminal_poll",
            r#"{"ok":true,"status":"completed","exitCode":0,"error":null}"#,
            Completed,
        ),
        (
            "terminal_poll",
            r#"{"ok":true,"status":"failed","error":"Command exited with code 1"}"#,
            Error,
        ),
        ("terminal_stop", r#"{"ok":false}"#, Error),
        (
            "terminal_start",
            r#"{"code":"SHELL_READINESS_UNKNOWN","ok":false,"error":"probe"}"#,
            Completed,
        ),
        (
            "terminal_poll",
            r#"{"output":"error","status":"stopping","exitCode":1}"#,
            Completed,
        ),
        (
            "terminal_poll",
            "[cached] same as turn 1 for terminal_poll",
            Completed,
        ),
        (
            "terminal_execute",
            r#"{"ok":true,"error":"unrelated"}"#,
            Completed,
        ),
    ];
    let source: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(i, (name, raw, _))| {
            let mut row =
                LiveChatMessage::new(AiMessageRole::Tool, format!("result-{i}"), String::new());
            row.tool_calls
                .push(call(name, &i.to_string(), Completed, Some(raw)));
            row
        })
        .collect();
    let display = display_messages(&source);
    assert_eq!(display.len(), 1);
    assert_eq!(display[0].tool_calls.len(), cases.len());
    for (i, (_, raw, status)) in cases.into_iter().enumerate() {
        let card = &display[0].tool_calls[i];
        assert_eq!(card.status, status);
        assert_eq!(card.output.as_deref(), Some(raw));
        assert_eq!(source[i].tool_calls[0].status, Completed);
        assert!(card.expanded);
        if i != 0 {
            assert_eq!(card.display_owner, Some((source[i].id.clone(), 0)));
        }
    }
}

#[::core::prelude::v1::test]
fn restored_job_result_keeps_its_successful_exchange() {
    let content = json!({"ok":true,"status":"cancelled","error":"Cancelled"}).to_string();
    let source = LiveChatSession::from_record(json!({"id":"chat","messages":[
        {"role":"assistant","id":"a","toolCalls":[{"name":"terminal_stop","id":"stop"}]},
        {"role":"tool","id":"b","toolResults":[{"toolCallId":"stop","content":content,"isError":false}]}
    ]})).unwrap().open_messages();
    let rows = display_messages(&source);
    assert_eq!(rows[1].tool_calls[0].status, AiToolCallStatus::Error);
    assert_eq!(source[1].tool_calls[0].status, AiToolCallStatus::Completed);
    assert_eq!(
        source[1].tool_calls[0].output.as_deref(),
        Some(content.as_str())
    );
}

#[::core::prelude::v1::test]
fn target_review_is_not_a_second_tool_and_remains_operable_with_group_collapsed() {
    let mut msg = LiveChatMessage::new(AiMessageRole::Assistant, "step".into(), String::new());
    msg.streaming = true;
    msg.tool_calls.push(call(
        "terminal_start",
        "start",
        AiToolCallStatus::Approved,
        None,
    ));
    msg.tool_calls.push(call(
        "netcatty/jobStart",
        "target",
        AiToolCallStatus::PendingApproval,
        None,
    ));
    let rows = display_messages(std::slice::from_ref(&msg));
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].tool_calls.len(), 1);
    assert!(!rows[1].tool_group_expanded);
    assert!(rows[2].tool_group_expanded);
    assert_eq!(
        rows[2].tool_calls[0].display_owner,
        Some((msg.id.clone(), 1))
    );
    assert!(rows[2].tool_calls[0].output.is_none());
    assert_eq!(msg.tool_calls.len(), 2);
    assert!(msg.streaming);
}
