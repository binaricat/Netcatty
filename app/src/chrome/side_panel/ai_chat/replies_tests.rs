use super::*;
use netcatty_domain::agent_activity::{
    ActivityDetail, ActivityStatus, AgentActivity, FileChange, FileChangeKind, PlanItem,
};

fn running(ids: &[&str]) -> ChatReply {
    let mut reply = ChatReply::default();
    let mut message = LiveChatMessage::new(AiMessageRole::Assistant, "step".into(), String::new());
    message.tool_group_expanded = true;
    message.activities_expanded = true;
    message.streaming = true;
    reply.messages.push(message);
    reply.cancel = Some(CancellationToken::new());
    for id in ids {
        reply.apply(
            None,
            "step",
            AiStreamChunk::ToolCall {
                id: id.to_string(),
                name: "terminal_execute".into(),
                arguments_json: r#"{"command":"echo test"}"#.into(),
            },
        );
    }
    reply
}

#[::core::prelude::v1::test]
fn acknowledged_native_steer_keeps_the_active_reply_addressable() {
    let mut reply = running(&[]);
    let (tx, _rx) = tokio::sync::mpsc::channel(1);
    let (delivery, delivered) = async_channel::bounded(1);
    reply.native_steer_tx = Some(tx);
    reply.native_steer_pending = true;
    for chunk in [
        AiStreamChunk::TextDelta("before ".into()),
        AiStreamChunk::NativeSteerAccepted { text: "continue here".into(), delivery },
        AiStreamChunk::TextDelta("after".into()),
        AiStreamChunk::Done,
    ] {
        reply.apply(None, "step", chunk);
    }
    assert_eq!(reply.messages.len(), 2);
    let user = &reply.messages[0];
    assert_eq!(user.role, AiMessageRole::User);
    assert_eq!(user.content, "continue here");
    let assistant = &reply.messages[1];
    assert_eq!(assistant.id, "step");
    assert_eq!(assistant.content, "before after");
    assert!(!assistant.streaming);
    assert!(!reply.native_steer_pending);
    assert!(reply.native_steer_tx.is_none());
    assert_eq!(delivered.try_recv(), Ok(true));
}

#[::core::prelude::v1::test]
fn native_follow_up_can_create_a_new_reply_under_the_original_stream() {
    let mut reply = running(&[]);
    let (delivery, delivered) = async_channel::bounded(1);
    for chunk in [
        AiStreamChunk::TextDelta("first answer".into()),
        AiStreamChunk::NativeReplyStarted,
        AiStreamChunk::NativeSteerAccepted { text: "queued instruction".into(), delivery },
        AiStreamChunk::TextDelta("next answer".into()),
        AiStreamChunk::Done,
    ] {
        reply.apply(None, "step", chunk);
    }
    assert_eq!(reply.messages.len(), 3);
    assert_eq!(reply.messages[0].id, "step");
    assert_eq!(reply.messages[0].content, "first answer");
    assert_eq!(reply.messages[1].role, AiMessageRole::User);
    assert_eq!(reply.messages[1].content, "queued instruction");
    assert_eq!(reply.messages[2].content, "next answer");
    assert!(reply.messages.iter().all(|message| !message.streaming));
    assert!(reply.native_reply_target.is_none());
    assert!(reply.cancel.is_none());
    assert_eq!(delivered.try_recv(), Ok(true));
}

#[::core::prelude::v1::test]
fn queued_approval_and_replayed_tool_share_one_call_on_the_new_reply() {
    use netcatty_transport::ai::approval_gate::{global_approval_gate, ResolveApprovalOptions};
    let mut reply = running(&[]);
    let id = uuid::Uuid::new_v4().to_string();
    let (respond, decision) = async_channel::bounded(1);
    reply.apply(None, "step", AiStreamChunk::TextDelta("first".into()));
    reply.apply(None, "step", AiStreamChunk::NativeReplyStarted);
    reply.apply(None, "step", AiStreamChunk::ToolApprovalRequired {
        tool_call_id: id.clone(), tool_name: "Read".into(), arguments_json: "{}".into(), respond,
    });
    assert!(reply.messages[0].tool_calls.is_empty());
    assert_eq!(reply.messages[1].tool_calls[0].status, AiToolCallStatus::PendingApproval);
    assert!(global_approval_gate().resolve_approval(&id, ResolveApprovalOptions::approve_once()));
    assert_eq!(decision.try_recv(), Ok(true));
    reply.approvals.remove(&id);
    let (delivery, delivered) = async_channel::bounded(1);
    for chunk in [
        AiStreamChunk::NativeSteerAccepted { text: "read".into(), delivery },
        AiStreamChunk::ToolCall { id: id.clone(), name: "Read".into(), arguments_json: "{}".into() },
        AiStreamChunk::ToolResult { tool_call_id: id, output: "read ok".into(), is_error: false },
        AiStreamChunk::Error("Claude turn failed".into()),
    ] {
        reply.apply(None, "step", chunk);
    }
    assert_eq!(delivered.try_recv(), Ok(true));
    assert!(reply.messages[0].tool_calls.is_empty());
    assert_eq!(reply.messages[1].role, AiMessageRole::User);
    assert_eq!(reply.messages[2].tool_calls.len(), 1);
    assert_eq!(reply.messages[2].tool_calls[0].output.as_deref(), Some("read ok"));
    assert!(reply.messages.last().unwrap().error.is_some());
    assert!(reply.cancel.is_none());
}

#[::core::prelude::v1::test]
fn undeliverable_native_steer_leaves_the_composer_unacknowledged() {
    let mut reply = running(&[]);
    let (delivery, delivered) = async_channel::bounded(1);
    reply.apply(
        None,
        "unmounted-assistant",
        AiStreamChunk::NativeSteerAccepted {
            text: "continue here".into(),
            delivery,
        },
    );
    assert_eq!(delivered.try_recv(), Err(async_channel::TryRecvError::Closed));
    assert_eq!(reply.messages.len(), 1);
}

#[::core::prelude::v1::test]
fn context_reading_compaction_status_clears_on_prepare_error_and_stop() {
    for end in [
        AiStreamChunk::CompactionStatus(None),
        AiStreamChunk::Error("failed".into()),
        AiStreamChunk::Done,
    ] {
        let mut reply = running(&[]);
        let key = "ai.chat.compactingContext";
        reply.apply(None, "step", AiStreamChunk::CompactionStatus(Some(key)));
        assert_eq!(reply.compaction_status, Some(key));
        reply.apply(None, "step", end);
        assert!(reply.compaction_status.is_none());
    }
    let mut reply = running(&[]);
    reply.apply(
        None,
        "step",
        AiStreamChunk::CompactionStatus(Some("ai.chat.compactionRetry")),
    );
    reply.stop();
    assert!(reply.compaction_status.is_none());
}

#[cfg(feature = "ui-tests")]
#[::core::prelude::v1::test]
fn expired_sftp_approval_cancels_the_gate_and_cannot_be_accepted_later() {
    let panel = Arc::new(Mutex::new(LiveAiPanelRuntime::default()));
    let mut rt = panel.lock();
    rt.active_session_id = Some("chat".into());
    rt.reply = running(&[]);
    let cancel = rt.reply.cancel.clone().unwrap();
    let (respond, response) = async_channel::bounded(1);
    let id = "test-sftp-expired";
    rt.reply.apply(
        Some("chat"),
        "step",
        AiStreamChunk::ToolApprovalRequired {
            tool_call_id: id.into(),
            tool_name: "sftp_write_file".into(),
            arguments_json: r#"{"sessionId":"gone","path":"/lab/file"}"#.into(),
            respond,
        },
    );
    assert!(rt.reply.approvals.contains_key(id));
    let app = gpui_kit::TestAppContext::single();
    assert!(!app.update(|cx| rt.check_sftp_approval("chat", "step", id, AiAgentKind::Catty, cx)));
    assert!(cancel.is_cancelled());
    assert!(rt.reply.approvals.is_empty());
    assert_eq!(
        rt.reply.messages[0].tool_calls[0].status,
        AiToolCallStatus::Cancelled
    );
    assert!(rt
        .reply
        .messages
        .last()
        .unwrap()
        .error
        .as_ref()
        .unwrap()
        .message
        .contains("submit the request again"));
    drop(rt);
    resolve_tool_approval(&panel, id, ToolApprovalDecision::AlwaysAllow);
    assert_ne!(response.try_recv(), Ok(true));
}

#[::core::prelude::v1::test]
fn target_review_requires_a_separate_decision_after_once() {
    let panel = Arc::new(Mutex::new(LiveAiPanelRuntime::default()));
    panel.lock().reply = running(&[]);
    let request = |id: &str, name: &str| {
        let (respond, response) = async_channel::bounded(1);
        panel.lock().reply.apply(
            None,
            "step",
            AiStreamChunk::ToolApprovalRequired {
                tool_call_id: id.into(),
                tool_name: name.into(),
                arguments_json: r#"{"command":"printf test","sessionId":"local"}"#.into(),
                respond,
            },
        );
        response
    };
    let first = request("test-start-once", "terminal_start");
    resolve_tool_approval(&panel, "test-start-once", ToolApprovalDecision::ApproveOnce);
    assert!(first.try_recv().unwrap());
    let target = request("test-target-review", "netcatty/jobStart");
    resolve_tool_approval(&panel, "test-start-once", ToolApprovalDecision::ApproveOnce);
    assert!(matches!(
        target.try_recv(),
        Err(async_channel::TryRecvError::Empty)
    ));
    resolve_tool_approval(&panel, "test-target-review", ToolApprovalDecision::Reject);
    assert!(!target.try_recv().unwrap());
    let panel = panel.lock();
    assert!(panel.reply.approvals.is_empty());
    let calls = &panel.reply.messages[0].tool_calls;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].id, "test-start-once");
}

#[::core::prelude::v1::test]
fn stop_collapses_both_layers_without_erasing_the_interruption() {
    let mut reply = running(&["one"]);
    reply.messages[0].tool_calls[0].expanded = true;
    reply.stop();
    let rows = conversation::display_messages(&reply.messages);
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].tool_group_expanded);
    let call = &rows[0].tool_calls[0];
    assert_eq!(call.status, AiToolCallStatus::Cancelled);
    assert!(!call.expanded);
    assert!(call.output.is_none());
}

#[::core::prelude::v1::test]
fn stop_after_first_result_keeps_interrupted_card_below_it() {
    let mut reply = running(&["c0", "c1"]);
    reply.apply(
        None,
        "step",
        AiStreamChunk::ToolResult {
            tool_call_id: "c0".into(),
            output: r#"{"runId":"first"}"#.into(),
            is_error: false,
        },
    );
    reply.stop();
    let restored = LiveChatSession::paired_messages(&[
        serde_json::json!({"id":"step","role":"assistant","executionStatus":"completed",
            "toolCalls":[{"id":"c0","name":"scripts_run"},{"id":"c1","name":"scripts_run"}]}),
        serde_json::json!({"id":"result","role":"tool","toolResults":[
            {"toolCallId":"c0","content":r#"{"runId":"first"}"#,"isError":false}]}),
    ]);
    for messages in [&reply.messages, &restored] {
        let rows = conversation::display_messages(messages);
        let cards: Vec<_> = rows
            .iter()
            .flat_map(|row| &row.tool_calls)
            .filter(|call| !call.result_in_separate_row)
            .collect();
        assert_eq!(
            cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["c0", "c1"]
        );
        assert_eq!(cards[0].output.as_deref(), Some(r#"{"runId":"first"}"#));
        assert_eq!(cards[1].status, AiToolCallStatus::Cancelled);
        assert!(cards[1].output.is_none());
        assert_eq!(cards[1].display_owner, Some(("step".into(), 1)));
        assert!(!rows.last().unwrap().streaming);
    }
}

#[::core::prelude::v1::test]
fn review_state_does_not_leak_into_results_or_change_replay_data() {
    let mut reply = running(&["one", "two"]);
    reply.messages[0].tool_calls[0].expanded = true;
    reply.apply(
        None,
        "step",
        AiStreamChunk::ToolResult {
            tool_call_id: "one".into(),
            output: "tool call denied by user".into(),
            is_error: true,
        },
    );
    let rows = conversation::display_messages(&reply.messages);
    assert_eq!(rows.len(), 3);
    let denied = &rows[1].tool_calls[0];
    assert!(!denied.expanded);
    assert_eq!(
        denied.card_output().as_deref(),
        Some(r#"{"error":"User denied tool execution."}"#)
    );
    assert_eq!(
        reply.messages[1].tool_calls[0].output.as_deref(),
        Some("tool call denied by user")
    );
    assert!(rows[2].tool_group_expanded);
    assert_eq!(
        rows[2].tool_calls[0].display_owner,
        Some(("step".into(), 1))
    );
    reply.apply(
        None,
        "step",
        AiStreamChunk::ToolResult {
            tool_call_id: "two".into(),
            output: r#"{"exitCode":1}"#.into(),
            is_error: false,
        },
    );
    reply.apply(None, "step", AiStreamChunk::TextDelta("done".into()));
    reply.messages[1].tool_group_expanded = true;
    let rows = conversation::display_messages(&reply.messages);
    assert!(rows[1].tool_group_expanded);
    assert_eq!(rows[1].tool_calls[1].status, AiToolCallStatus::Completed);
    assert_eq!(
        rows[1].tool_calls[1].display_owner,
        Some((reply.messages[2].id.clone(), 0))
    );
}

#[::core::prelude::v1::test]
fn live_activities_upsert_across_tool_boundaries_and_collapse_on_done() {
    let mut reply = running(&["tc-1"]);
    reply.apply(
        None,
        "step",
        AiStreamChunk::Activity(AgentActivity {
            id: "fc-1".into(),
            detail: ActivityDetail::FileChange {
                status: ActivityStatus::Running,
                changes: vec![FileChange {
                    path: "src/lib.rs".into(),
                    kind: FileChangeKind::Update,
                }],
            },
        }),
    );
    assert!(reply.messages[0].activities_expanded);
    assert_eq!(reply.messages[0].activities.len(), 1);

    // Complete tool call (pushes AiMessageRole::Tool row)
    reply.apply(
        None,
        "step",
        AiStreamChunk::ToolResult {
            tool_call_id: "tc-1".into(),
            output: r#"{"ok":true}"#.into(),
            is_error: false,
        },
    );
    assert_eq!(reply.messages.len(), 2);

    // Upserting an existing activity id updates the original assistant message in place
    reply.apply(
        None,
        "step",
        AiStreamChunk::Activity(AgentActivity {
            id: "fc-1".into(),
            detail: ActivityDetail::FileChange {
                status: ActivityStatus::Completed,
                changes: vec![FileChange {
                    path: "src/lib.rs".into(),
                    kind: FileChangeKind::Update,
                }],
            },
        }),
    );
    assert_eq!(reply.messages.len(), 2);
    assert!(matches!(
        reply.messages[0].activities[0].detail,
        ActivityDetail::FileChange {
            status: ActivityStatus::Completed,
            ..
        }
    ));

    // A brand-new activity after a tool result opens a new assistant row below the tool result
    reply.apply(
        None,
        "step",
        AiStreamChunk::Activity(AgentActivity {
            id: "plan-2".into(),
            detail: ActivityDetail::PlanUpdate {
                status: ActivityStatus::Running,
                items: vec![PlanItem {
                    text: "Verify deployment".into(),
                    completed: false,
                }],
            },
        }),
    );
    assert_eq!(reply.messages.len(), 3);
    assert_eq!(reply.messages[2].role, AiMessageRole::Assistant);
    assert!(reply.messages[2].activities_expanded);
    assert_eq!(reply.messages[2].activities.len(), 1);

    reply.apply(None, "step", AiStreamChunk::Done);
    assert!(!reply.messages[2].activities_expanded);
}

#[::core::prelude::v1::test]
fn entering_pending_approval_sets_scroll_target_and_codex_approvals_register_by_item_id() {
    let mut reply = running(&["item-1"]);
    let (tx1, _rx1) = async_channel::bounded(1);
    let (tx2, _rx2) = async_channel::bounded(1);
    let id1 = format!("codex-approval-test-{}", uuid::Uuid::new_v4());
    let id2 = format!("codex-approval-test-{}", uuid::Uuid::new_v4());

    reply.apply(
        Some("chat-codex"),
        "step",
        AiStreamChunk::ToolApprovalRequired {
            tool_call_id: id1.clone(),
            tool_name: "codex.command".into(),
            arguments_json: r#"{"itemId":"item-1","command":"ls -la"}"#.into(),
            respond: tx1,
        },
    );
    assert_eq!(
        reply.pending_approval_scroll_id.as_deref(),
        Some(id1.as_str())
    );
    reply.apply(
        Some("chat-codex"),
        "step",
        AiStreamChunk::ToolApprovalRequired {
            tool_call_id: id2.clone(),
            tool_name: "codex.permissions".into(),
            arguments_json: r#"{"itemId":"item-1","permissions":{"network":true}}"#.into(),
            respond: tx2,
        },
    );
    assert_eq!(
        reply.pending_approval_scroll_id.as_deref(),
        Some(id2.as_str())
    );
    // Codex App Server approvals must NOT inject duplicate synthetic tool_calls
    assert_eq!(reply.messages[0].tool_calls.len(), 1);

    let pending = netcatty_transport::ai::approval_gate::global_approval_gate().pending_approvals();
    let rendered = std::collections::HashSet::from(["item-1".to_owned()]);
    let plan = netcatty_transport::ai::approval_gate::build_codex_approval_render_plan(
        &pending,
        &rendered,
        Some("chat-codex"),
    );
    let grouped = plan.by_item_id.get("item-1").expect("grouped approvals");
    assert_eq!(grouped.len(), 2);

    // Stop clears both pending approvals cleanly from the global gate
    reply.stop();
    let remaining =
        netcatty_transport::ai::approval_gate::global_approval_gate().pending_approvals();
    assert!(!remaining.iter().any(|(id, _)| id == &id1 || id == &id2));
}

#[::core::prelude::v1::test]
fn locally_rejected_paste_remains_visible_but_is_not_replayed_or_reinjected() {
    let mut panel = LiveAiPanelRuntime::default();
    panel.active_session_id = Some("chat".into());
    panel.reply = running(&[]);
    let raw = "PRIVATE-REJECTED-LARGE-INPUT".repeat(1000);
    panel.reply.messages.insert(0,LiveChatMessage::new(AiMessageRole::User,"rejected".into(),raw.clone()));
    panel.coordinator.lock().record_retained_user_task("chat","PRIVATE-REJECTED-LARGE-INPUT");
    panel.apply_reply_chunk("chat","step",AiStreamChunk::UserInputRejected,AiAgentKind::Catty);
    assert_eq!(panel.reply.messages[0].content,raw);
    assert!(panel.reply.messages[0].catty_input_rejected);
    assert!(panel.coordinator.lock().reinjection_block("chat",true).is_none());
    let rows = serde_json::json!([{"id":"rejected","role":"user","content":raw,"cattyInputRejected":true},{"id":"next","role":"user","content":"new task"}]);
    let messages = LiveChatSession::paired_messages(rows.as_array().unwrap());
    assert!(messages[0].catty_input_rejected);
    assert_eq!(messages[0].content,raw);
    panel.reply.messages = messages;
    let history = compaction::replay(&panel,"next",&[]);
    assert_eq!(history.len(),1);
    assert_eq!(history[0].content,"new task");
    assert_eq!(LiveAiPanelRuntime::title_from_messages(&panel.reply.messages),"new task");
}

#[::core::prelude::v1::test]
fn output_limit_notice_keeps_partial_answer_and_persists_outside_replay_content() {
    let mut reply=running(&[]);
    reply.apply(None,"step",AiStreamChunk::TextDelta("partial answer".into()));
    reply.apply(None,"step",AiStreamChunk::ToolCall { id: "truncated".into(), name: "read_file".into(), arguments_json: "{}".into() });
    reply.apply(None,"step",AiStreamChunk::OutputLimitReached);
    reply.apply(None,"step",AiStreamChunk::Done);
    assert_eq!(reply.messages[0].content,"partial answer");
    assert!(reply.messages[0].output_limit_reached);
    assert_eq!(reply.messages[0].tool_calls[0].status, AiToolCallStatus::Cancelled);
    assert!(!reply.messages[0].streaming);
    let row=serde_json::json!({"id":"step","role":"assistant","content":"partial answer","outputLimitReached":true});
    let restored=LiveChatSession::paired_messages(&[row]);
    assert!(restored[0].output_limit_reached);
    assert_eq!(restored[0].content,"partial answer");
    let mut panel=LiveAiPanelRuntime::default();
    panel.reply.messages=restored;
    let replay=compaction::replay(&panel,"next",&[]);
    assert_eq!(replay.len(),1);
    assert_eq!(replay[0].content,"partial answer");
}
