use super::*;

#[::core::prelude::v1::test]
fn ai_plan_review_excludes_regular_tool_group_and_approves_or_keeps_planning() {
    let mut rt = LiveAiPanelRuntime::default();
    let (tx_approve, rx_approve) = async_channel::bounded(1);
    let (tx_keep, rx_keep) = async_channel::bounded(1);
    rt.reply.messages.push(LiveChatMessage::new(
        AiMessageRole::Assistant,
        "m-plan".into(),
        "Here is my plan.".into(),
    ));
    rt.active_session_id = Some("chat-plan".into());
    rt.apply_reply_chunk(
        "chat-plan",
        "m-plan",
        netcatty_transport::AiStreamChunk::ToolApprovalRequired {
            tool_call_id: "plan-approve-1".into(),
            tool_name: "ExitPlanMode".into(),
            arguments_json: r#"{"interactionKind":"plan-review","plan":"Step 1\nStep 2"}"#
                .into(),
            respond: tx_approve,
        },
        AiAgentKind::Catty,
    );
    let sid2 = rt.active_session_id.clone().unwrap();
    rt.apply_reply_chunk(
        &sid2,
        "m-plan",
        netcatty_transport::AiStreamChunk::ToolApprovalRequired {
            tool_call_id: "plan-keep-2".into(),
            tool_name: "ExitPlanMode".into(),
            arguments_json: r#"{"interactionKind":"plan-review","plan":"Alt plan"}"#.into(),
            respond: tx_keep,
        },
        AiAgentKind::Catty,
    );

    let display = display_messages(&rt.reply.messages);
    // Neither pending plan-review call may leak into a regular pending ToolCallGroup row.
    assert!(
        display.iter().all(|m| !m.id.starts_with("pending-")),
        "plan-review approvals must be excluded from regular pending ToolCallGroup"
    );
    assert!(is_plan_review_call(&rt.reply.messages[0].tool_calls[0]));
    assert_eq!(
        plan_review_text(&rt.reply.messages[0].tool_calls[0]).as_deref(),
        Some("Step 1\nStep 2")
    );

    let rt_arc = Arc::new(Mutex::new(rt));
    super::super::resolve_tool_approval(
        &rt_arc,
        "plan-approve-1",
        super::super::ToolApprovalDecision::ApproveOnce,
    );
    assert_eq!(rx_approve.try_recv().unwrap(), true);
    assert!(!is_plan_review_call(&rt_arc.lock().reply.messages[0].tool_calls[0]));

    super::super::resolve_tool_approval(
        &rt_arc,
        "plan-keep-2",
        super::super::ToolApprovalDecision::Reject,
    );
    assert_eq!(rx_keep.try_recv().unwrap(), false);
    assert!(!is_plan_review_call(&rt_arc.lock().reply.messages[0].tool_calls[1]));
}
