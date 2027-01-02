use super::*;

use netcatty_transport::external_agent::ExternalSteerRequest;
use netcatty_transport::{
    CodexUserInputQuestion, ElicitationAction, ElicitationField,
};

pub(super) struct PendingCodexUserInput {
    pub(super) interaction_id: String,
    pub(super) questions: Vec<CodexUserInputQuestion>,
    pub(super) auto_resolution_ms: Option<u64>,
    pub(super) values: HashMap<String, String>,
    pub(super) respond: async_channel::Sender<HashMap<String, Vec<String>>>,
}

pub(super) struct PendingCodebuddyElicitation {
    pub(super) elicitation_id: String,
    pub(super) source: Option<String>,
    pub(super) message: Option<String>,
    pub(super) fields: Vec<ElicitationField>,
    pub(super) values: HashMap<String, Vec<String>>,
    pub(super) submitting: bool,
    pub(super) error: Option<String>,
    pub(super) respond: async_channel::Sender<(
        ElicitationAction,
        Option<serde_json::Map<String, serde_json::Value>>,
    )>,
}

#[derive(Default)]
pub(super) struct ChatReply {
    pub(super) history_cards: Vec<plugin_cards::history::Entry>,
    pub(super) plugin_cards: Vec<(Arc<str>, plugin_cards::Card)>,
    pub(super) messages: Vec<LiveChatMessage>,
    pub(super) revision: u64,
    pub(super) cancel: Option<CancellationToken>,
    pub(super) steer_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    pub(super) native_steer_tx: Option<tokio::sync::mpsc::Sender<ExternalSteerRequest>>,
    pub(super) native_steer_pending: bool,
    pub(super) native_reply_target: Option<(String, String)>,
    pub(super) stop_jobs: Option<CancellationToken>,
    pub(super) poll_cards: crate::shell::ai_context::jobs::PollCards,
    // Grant decisions must use the arguments delivered with the approval request.
    pub(super) approvals: HashMap<String, (String, serde_json::Value)>,
    pub(super) pending_codex_inputs: Vec<PendingCodexUserInput>,
    pub(super) pending_elicitations: Vec<PendingCodebuddyElicitation>,
    pub(super) sftp: std::sync::Weak<crate::shell::ai_context::SftpTurn>,
    pub(super) compaction_status: Option<&'static str>,
    pub(super) steer_warning: Option<String>,
    pub(super) pending_approval_scroll_id: Option<String>,
    pub(super) context_usage: Option<context_usage::Reading>,
    pub(super) turn_usage: Option<AiTokenUsage>,
}

impl ChatReply {
    fn clear_native_steering(&mut self) {
        self.native_steer_tx = None;
        self.native_steer_pending = false;
        self.native_reply_target = None;
    }

    pub(super) fn stale_sftp(&self, call: &str, cx: &App) -> bool {
        let Some((_, args)) = self.approvals.get(call) else { return false };
        let Some(tool) = self.messages.iter().rev().flat_map(|m| &m.tool_calls)
            .find(|t| t.id == call) else { return false };
        tool.tool_name.starts_with("sftp_") && !self.sftp.upgrade().is_some_and(|turn| {
            args["sessionId"].as_str().is_some_and(|id| turn.current(id.trim(), cx))
        })
    }

    pub(super) fn stop(&mut self) {
        self.clear_native_steering();
        self.compaction_status = None;
        self.steer_warning = None;
        self.pending_approval_scroll_id = None;
        if self.cancel.is_none()
            && self.approvals.is_empty()
            && self.pending_codex_inputs.is_empty()
            && self.pending_elicitations.is_empty()
            && !self.messages.iter().any(|m| m.streaming)
        {
            return;
        }
        if let Some(cancel) = self.cancel.take() {
            cancel.cancel();
        }
        if let Some(stop) = self.stop_jobs.take() {
            stop.cancel();
        }
        for pending in self.pending_codex_inputs.drain(..) {
            let _ = pending.respond.try_send(HashMap::new());
        }
        for pending in self.pending_elicitations.drain(..) {
            let _ = pending.respond.try_send((ElicitationAction::Cancel, None));
        }
        let cleared_ids: Vec<String> = self.approvals.keys().cloned().collect();
        if !cleared_ids.is_empty() {
            netcatty_transport::ai::approval_gate::global_approval_gate()
                .clear_pending_approval_ids(&cleared_ids);
        }
        self.approvals.clear();
        self.turn_usage = None;
        for message in self
            .messages
            .iter_mut()
            .rev()
            .take_while(|m| m.role != AiMessageRole::User)
        {
            message.streaming = false;
            if message.execution_status == Some("running") {
                message.execution_status = Some("cancelled");
            }
            message.activities_expanded = false;
            message.status_text = None;
            message.finish_thinking();
            message.tool_calls.retain(|call| call.tool_name != "netcatty/jobStart");
            for call in &mut message.tool_calls {
                if matches!(
                    call.status,
                    AiToolCallStatus::Running
                        | AiToolCallStatus::PendingApproval
                        | AiToolCallStatus::Approved
                ) {
                    call.status = AiToolCallStatus::Cancelled;
                    message.tool_group_expanded = false;
                    call.expanded = false;
                    call.frozen_review_command = None;
                    call.command_expanded = false;
                }
            }
        }
    }
    fn apply(&mut self, chat_session_id: Option<&str>, assistant_id: &str, chunk: AiStreamChunk) {
        let addressed = self.native_reply_target.as_ref()
            .filter(|(initial, _)| initial == assistant_id)
            .map_or(assistant_id, |(_, current)| current.as_str());
        let Some(start) = self.messages.iter().rposition(|m| m.id == addressed) else {
            return;
        };
        if self.messages[start..]
            .iter()
            .any(|m| m.role == AiMessageRole::User)
        {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        if let Some(reading) = &mut self.context_usage {
            reading.observe(&chunk, self.turn_usage);
        }
        if matches!(chunk, AiStreamChunk::UserInputRejected) {
            if let Some(user) = self.messages[..start].iter_mut().rev().find(|m| m.role == AiMessageRole::User) {
                user.catty_input_rejected = true;
            }
            return;
        }
        if let AiStreamChunk::NativeSteerReady(sender) = chunk {
            self.native_steer_tx = Some(sender);
            return;
        }
        if let AiStreamChunk::NativeSteerAccepted { text, starts_reply, delivery } = chunk {
            let user = LiveChatMessage::new(
                AiMessageRole::User,
                format!("ai-msg-{}", uuid::Uuid::new_v4()),
                text,
            );
            if starts_reply {
                if !self.start_queued_native_reply(start, assistant_id, user) {
                    return;
                }
            } else {
                // Keep the active assistant segment addressable by the same turn.
                self.messages.insert(start, user);
            }
            let _ = delivery.try_send(true);
            return;
        }
        // Upsert an existing live activity in place across tool boundaries (`06b-056`).
        if let AiStreamChunk::Activity(ref activity) = chunk {
            for existing_msg in self.messages[start..].iter_mut().rev() {
                if existing_msg.role != AiMessageRole::Assistant {
                    continue;
                }
                if let Some(slot) = existing_msg.activities.iter_mut().find(|a| a.id == activity.id)
                {
                    *slot = activity.clone();
                    return;
                }
            }
        }
        let begins_message = matches!(
            chunk,
            AiStreamChunk::TextDelta(_)
                | AiStreamChunk::ReasoningDelta(_)
                | AiStreamChunk::ToolCall { .. }
                | AiStreamChunk::Activity(_)
                | AiStreamChunk::ProviderContinuation(_)
                | AiStreamChunk::OutputLimitReached
        );
        if begins_message
            && self
                .messages
                .last()
                .is_some_and(|m| m.role == AiMessageRole::Tool)
        {
            for result in self
                .messages
                .iter_mut()
                .rev()
                .take_while(|m| m.role == AiMessageRole::Tool)
            {
                result.tool_group_expanded = false;
            }
            let mut next = LiveChatMessage::new(
                AiMessageRole::Assistant,
                format!("ai-msg-{}", uuid::Uuid::new_v4()),
                String::new(),
            );
            next.streaming = true;
            next.tool_group_expanded = true;
            next.activities_expanded = true;
            self.messages.push(next);
        }
        if matches!(chunk, AiStreamChunk::Done | AiStreamChunk::Error(_)) {
            self.clear_native_steering();
            self.pending_codex_inputs.clear();
        }
        let Some(msg) = self.messages[start..].iter_mut().rev().find(|m| {
            m.role == AiMessageRole::Assistant && m.iteration_limit.is_none() && m.error.is_none()
        }) else {
            return;
        };
        let terminal_error = matches!(&chunk, AiStreamChunk::Error(_));
        match chunk {
            AiStreamChunk::ProviderContinuation(value) => {
                msg.provider_continuation = Some(value);
            }
            AiStreamChunk::TextDelta(delta) => {
                if !delta.is_empty() {
                    msg.finish_thinking();
                }
                msg.content.push_str(&delta);
            }
            AiStreamChunk::ReasoningDelta(delta) => {
                if msg.thinking_started_at.is_none() && msg.content.is_empty() {
                    msg.thinking_started_at = Some(Instant::now());
                    msg.thinking_expanded = true;
                }
                msg.thinking
                    .get_or_insert_with(String::new)
                    .push_str(&delta);
            }
            AiStreamChunk::ToolCall {
                id,
                name,
                arguments_json,
            } => {
                msg.execution_status = Some("running");
                if let Some(existing) = msg
                    .tool_calls
                    .iter_mut()
                    .rev()
                    .find(|tc| tc.id == id && tc.output.is_none())
                {
                    existing.command = arguments_json.clone();
                    // Official `tool-call.tsx:440-445`: if pending had empty initial command,
                    // accept the first non-empty command; never swap an already frozen command.
                    if existing.status == AiToolCallStatus::PendingApproval
                        && existing.frozen_review_command.is_none()
                    {
                        existing.frozen_review_command =
                            netcatty_chat_ui::ai::extract_tool_call_display_command(&arguments_json);
                    }
                } else {
                    msg.tool_calls.push(LiveToolCall {
                        display_owner: None,
                        result_in_separate_row: false,
                        id,
                        tool_name: name,
                        result_tool_name: None,
                        command: arguments_json,
                        frozen_review_command: None,
                        output: None,
                        status: AiToolCallStatus::Running,
                        expanded: false,
                        command_expanded: false,
                        command_copied: false,
                    });
                }
            }
            AiStreamChunk::ToolApprovalRequired {
                tool_call_id,
                tool_name,
                arguments_json,
                respond,
            } => {
                let parsed_args = serde_json::from_str::<serde_json::Value>(&arguments_json)
                    .unwrap_or_else(|_| serde_json::json!({}));
                let cap_id = if netcatty_transport::ai::is_high_risk_remote_desktop_call(
                    &tool_name,
                    &parsed_args,
                ) {
                    netcatty_transport::ai::permission_grants::HIGH_RISK_REMOTE_DESKTOP_CAPABILITY_ID
                        .to_string()
                } else {
                    netcatty_transport::ai::permission_grants::resolve_capability_id(&tool_name)
                };
                let is_codex_app_server = matches!(
                    tool_name.as_str(),
                    "codex.command" | "codex.file_change" | "codex.permissions"
                ) || tool_call_id.starts_with("codex-approval-");
                let is_mcp_approval = tool_call_id.starts_with("mcp_approval_");
                let approval_source = if is_codex_app_server {
                    netcatty_transport::ai::approval_gate::ApprovalSource::CodexAppServer
                } else if is_mcp_approval {
                    netcatty_transport::ai::approval_gate::ApprovalSource::Mcp
                } else {
                    netcatty_transport::ai::approval_gate::ApprovalSource::Catty
                };
                let item_id = parsed_args
                    .get("itemId")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let allow_session = parsed_args.get("allowSession").and_then(|v| v.as_bool());
                let approval_target = parsed_args.get("target").and_then(|t| {
                    let obj = t.as_object()?;
                    let label = obj.get("label")?.as_str()?.trim();
                    if label.is_empty() {
                        return None;
                    }
                    Some(netcatty_transport::ai::approval_gate::ApprovalTarget {
                        session_id: obj
                            .get("sessionId")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_owned(),
                        host_id: obj
                            .get("hostId")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_owned(),
                        label: label.to_owned(),
                        hostname: obj
                            .get("hostname")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_owned(),
                    })
                });
                let gate_respond = respond.clone();
                let is_plan_review = !tool_name.starts_with("plugin_") && (tool_name == "ExitPlanMode"
                    || parsed_args
                        .get("interactionKind")
                        .and_then(|v| v.as_str())
                        == Some("plan-review")
                    || parsed_args.get("plan").and_then(|v| v.as_str()).is_some());
                let registered = netcatty_transport::ai::approval_gate::global_approval_gate()
                    .register_external_approval(
                        netcatty_transport::ai::approval_gate::ApprovalRequest {
                            tool_call_id: tool_call_id.clone(),
                            tool_name: tool_name.clone(),
                            args: parsed_args.clone(),
                            chat_session_id: chat_session_id.map(str::to_owned),
                            capability_id: Some(cap_id.clone()),
                            source: Some(approval_source),
                            item_id,
                            allow_session,
                            interaction_kind: is_plan_review.then_some(
                                netcatty_transport::ai::approval_gate::ApprovalInteractionKind::PlanReview,
                            ),
                            target: approval_target,
                        },
                        Box::new(move |res| {
                            let _ = gate_respond.try_send(res.approved);
                        }),
                    );
                if !registered {
                    // A duplicate provider id must not consume an existing decision.
                    let _ = respond.try_send(false);
                    return;
                }
                self.pending_approval_scroll_id = Some(tool_call_id.clone());
                if !is_codex_app_server {
                    if let Some(existing) = msg
                        .tool_calls
                        .iter_mut()
                        .rev()
                        .find(|tc| tc.id == tool_call_id && tc.output.is_none())
                    {
                        let entering_pending = existing.status != AiToolCallStatus::PendingApproval;
                        existing.status = AiToolCallStatus::PendingApproval;
                        existing.expanded = true;
                        existing.command = arguments_json.clone();
                        if entering_pending {
                            existing.command_expanded = false;
                            existing.frozen_review_command =
                                netcatty_chat_ui::ai::extract_tool_call_display_command(&arguments_json);
                        } else if existing.frozen_review_command.is_none() {
                            existing.frozen_review_command =
                                netcatty_chat_ui::ai::extract_tool_call_display_command(&arguments_json);
                        }
                    } else {
                        let frozen =
                            netcatty_chat_ui::ai::extract_tool_call_display_command(&arguments_json);
                        msg.tool_calls.push(LiveToolCall {
                            display_owner: None,
                            result_in_separate_row: false,
                            id: tool_call_id.clone(),
                            tool_name,
                            result_tool_name: None,
                            command: arguments_json,
                            frozen_review_command: frozen,
                            output: None,
                            status: AiToolCallStatus::PendingApproval,
                            expanded: true,
                            command_expanded: false,
                            command_copied: false,
                        });
                    }
                }
                self.approvals.insert(tool_call_id, (cap_id, parsed_args));
            }
            AiStreamChunk::CodexUserInputRequired {
                interaction_id,
                questions,
                auto_resolution_ms,
                respond,
            } => {
                self.pending_codex_inputs
                    .retain(|p| p.interaction_id != interaction_id);
                self.pending_codex_inputs.push(PendingCodexUserInput {
                    interaction_id,
                    questions,
                    auto_resolution_ms,
                    values: HashMap::new(),
                    respond,
                });
            }
            AiStreamChunk::CodexUserInputExpired(id) => {
                self.pending_codex_inputs.retain(|p| p.interaction_id != id);
            }
            AiStreamChunk::CodebuddyElicitationCompleted(id) => {
                self.pending_elicitations.retain(|p|p.elicitation_id != id);
            }
            AiStreamChunk::CodebuddyElicitationRequired {
                elicitation_id,
                source,
                message,
                fields,
                respond,
            } => {
                self.pending_elicitations
                    .retain(|p| p.elicitation_id != elicitation_id);
                let mut values = HashMap::new();
                for f in &fields {
                    if let Some(def) = &f.default_value {
                        let key = |value: &serde_json::Value| {
                            if f.options.is_empty() {
                                value.as_str().map(str::to_owned).or_else(|| Some(value.to_string()))
                            } else {
                                f.options.iter().find(|o| o.value == *value).map(|o| o.key.clone())
                            }
                        };
                        let init = match def {
                            serde_json::Value::Array(arr) => arr.iter().map(key).collect::<Option<Vec<_>>>(),
                            serde_json::Value::Null => None,
                            _ => key(def).map(|v| vec![v]),
                        };
                        if let Some(init) = init {
                            values.insert(f.id.clone(), init);
                        }
                    }
                }
                self.pending_elicitations.push(PendingCodebuddyElicitation {
                    elicitation_id,
                    source,
                    message,
                    fields,
                    values,
                    submitting: false,
                    error: None,
                    respond,
                });
            }
            AiStreamChunk::ToolResult {
                tool_call_id,
                output,
                is_error,
            } => {
                if let Some(existing) = msg
                    .tool_calls
                    .iter_mut()
                    .rev()
                    .find(|tc| tc.id == tool_call_id && tc.output.is_none())
                {
                    existing.status = if is_error {
                        AiToolCallStatus::Error
                    } else {
                        AiToolCallStatus::Completed
                    };
                    let row_id = format!("ai-msg-{}", uuid::Uuid::new_v4());
                    if !is_error && existing.tool_name == "terminal_poll" {
                        self.poll_cards.bind(&row_id, &existing.command, &output);
                    }
                    existing.output = Some(output.into());
                    existing.result_in_separate_row = true;
                    let mut displayed = existing.clone();
                    displayed.result_in_separate_row = false;
                    displayed.expanded = false;
                    displayed.command_expanded = false;
                    displayed.command_copied = false;
                    msg.streaming = false;
                    msg.execution_status = Some("completed");
                    msg.finish_thinking();
                    msg.status_text = None;
                    let mut result = LiveChatMessage::new(AiMessageRole::Tool, row_id, String::new());
                    result.execution_status = Some("completed");
                    result.tool_group_expanded = true;
                    result.tool_calls.push(displayed);
                    self.messages.push(result);
                }
            }
            AiStreamChunk::StepBudgetExhausted {
                steps_completed, ..
            } => {
                let mut notice = LiveChatMessage::new(
                    AiMessageRole::Assistant,
                    format!("ai-msg-{}", uuid::Uuid::new_v4()),
                    String::new(),
                );
                notice.iteration_limit = Some(steps_completed);
                self.messages.push(notice);
            }
            AiStreamChunk::Activity(activity) => {
                if let Some(existing) = msg.activities.iter_mut().find(|a| a.id == activity.id) {
                    *existing = activity;
                } else {
                    if msg.streaming && msg.activities.is_empty() {
                        msg.activities_expanded = true;
                    }
                    msg.activities.push(activity);
                }
            }
            AiStreamChunk::TurnStart { .. }
            | AiStreamChunk::ModelCallStart { .. }
            | AiStreamChunk::StepEnd { .. }
            | AiStreamChunk::Performance { .. }
            | AiStreamChunk::TurnEnd { .. } => {}
            AiStreamChunk::Usage { turn: usage, .. } => {
                self.turn_usage = Some(usage);
            }
            AiStreamChunk::CompactionStatus(key) => self.compaction_status = key,
            AiStreamChunk::ContextSnapshot { .. } | AiStreamChunk::ContextDelta { .. } => {}
            AiStreamChunk::UserInputRejected
            | AiStreamChunk::NativeSteerReady(_)
            | AiStreamChunk::NativeSteerAccepted { .. } => {}
            AiStreamChunk::OutputLimitReached => {
                msg.output_limit_reached = true;
                // Provider chunks may announce a proposed call before the
                // final cutoff arrives. None of these incomplete calls ran.
                for call in &mut msg.tool_calls {
                    if matches!(call.status, AiToolCallStatus::Running | AiToolCallStatus::PendingApproval | AiToolCallStatus::Approved) {
                        call.status = AiToolCallStatus::Cancelled;
                    }
                }
            }
            AiStreamChunk::Done => {
                self.pending_elicitations.clear();
                self.compaction_status = None;
                self.steer_warning = None;
                Self::finish_reply_segment(msg, self.turn_usage.take());
                self.cancel = None;
            }
            AiStreamChunk::MessageError(err) | AiStreamChunk::Error(err) => {
                self.compaction_status = None;
                if terminal_error {
                    self.pending_elicitations.clear();
                    self.steer_warning = None;
                }
                if terminal_error && !self.approvals.is_empty() {
                    let ids: Vec<_> = self.approvals.drain().map(|(id, _)| id).collect();
                    netcatty_transport::ai::approval_gate::global_approval_gate().clear_pending_approval_ids(&ids);
                    msg.tool_calls.retain(|call| call.tool_name != "netcatty/jobStart");
                    for call in &mut msg.tool_calls {
                        if ids.contains(&call.id) {
                            call.status = AiToolCallStatus::Cancelled;
                        }
                    }
                }
                self.turn_usage = None;
                if msg.execution_status == Some("running") {
                    msg.execution_status = Some("failed");
                }
                msg.finish_thinking();
                msg.streaming = !terminal_error;
                msg.tool_group_expanded = false;
                msg.activities_expanded = false;
                msg.status_text = None;
                let mut notice = LiveChatMessage::new(
                    AiMessageRole::Assistant,
                    format!("ai-msg-{}", uuid::Uuid::new_v4()),
                    String::new(),
                );
                notice.error = Some(netcatty_domain::ai_error::classify(&err));
                self.messages.push(notice);
                if terminal_error { self.cancel = None; }
            }
        }
    }

    fn finish_reply_segment(message: &mut LiveChatMessage, usage: Option<AiTokenUsage>) {
        message.token_usage = usage;
        message.streaming = false;
        message.activities_expanded = false;
        message.status_text = None;
        message.finish_thinking();
        message.tool_group_expanded = false;
    }

    fn start_queued_native_reply(
        &mut self,
        start: usize,
        assistant_id: &str,
        user: LiveChatMessage,
    ) -> bool {
        let Some(previous) = self.messages[start..].iter_mut().rev().find(|m| {
            m.role == AiMessageRole::Assistant && m.iteration_limit.is_none() && m.error.is_none()
        }) else { return false };
        Self::finish_reply_segment(previous, self.turn_usage.take());
        let mut next = LiveChatMessage::new(
            AiMessageRole::Assistant,
            format!("ai-msg-{}", uuid::Uuid::new_v4()),
            String::new(),
        );
        next.model.clone_from(&previous.model);
        next.provider_id.clone_from(&previous.provider_id);
        next.streaming = true;
        next.tool_group_expanded = true;
        next.activities_expanded = true;
        self.native_reply_target = Some((assistant_id.to_owned(), next.id.clone()));
        self.messages.push(user);
        self.messages.push(next);
        true
    }
}

#[cfg(test)]
#[path = "replies_tests.rs"]
mod tool_card_tests;

impl LiveAiPanelRuntime {
    pub(super) fn check_sftp_approval(&mut self, chat: &str, assistant: &str, call: &str, agent: AiAgentKind, cx: &mut App) -> bool {
        let reply = if self.active_session_id.as_deref() == Some(chat) {
            &self.reply
        } else if let Some(reply) = self.background_replies.get(chat) {
            reply
        } else { return false };
        if !reply.approvals.contains_key(call) { return false; }
        if !reply.stale_sftp(call, cx) { return true; }
        if let Some(cancel) = &reply.cancel { cancel.cancel(); }
        self.apply_reply_chunk(chat, assistant, AiStreamChunk::Error(
            crate::shell::ai_context::SFTP_EXPIRED.into()), agent);
        cx.refresh_windows();
        false
    }

    pub(super) fn revoke_successful_summary(&self) {
        if let Some(service) = self.summary_service.upgrade() {
            service.clear_successful_summary();
        }
    }

    pub(super) fn leave_chat(&mut self) {
        self.revoke_successful_summary();
        if self.compacting {
            self.stop_active_stream();
        }
        self.reply.context_usage = None;
        let reply = std::mem::take(&mut self.reply);
        if let Some(id) = self
            .active_session_id
            .as_ref()
            .filter(|_| reply.cancel.is_some())
        {
            self.background_replies.insert(id.clone(), reply);
        }
    }

    pub(super) fn discard_background_reply(&mut self, id: &str) {
        if let Some(mut reply) = self.background_replies.remove(id) {
            self.revoke_successful_summary();
            reply.stop();
        }
    }

    pub(super) fn stop_saved_reply(&mut self, id: &str) {
        self.revoke_successful_summary();
        if self.active_session_id.as_deref() == Some(id) {
            let agent = self.visible_agent(AiAgentKind::Catty).0;
            self.stop_and_save(agent);
        } else if let Some(mut reply) = self.background_replies.remove(id) {
            reply.stop();
            self.save_background_reply(id, reply);
        }
    }

    pub(super) fn stop_all_replies(&mut self) {
        let active_agent = self.visible_agent(AiAgentKind::Catty).0;
        self.stop_and_save(active_agent);
        for (id, mut reply) in std::mem::take(&mut self.background_replies) {
            reply.stop();
            self.save_background_reply(&id, reply);
        }
    }

    pub(super) fn apply_reply_chunk(
        &mut self,
        id: &str,
        assistant_id: &str,
        chunk: AiStreamChunk,
        agent: AiAgentKind,
    ) {
        self.coordinator.lock().observe_chunk(id, &chunk);
        let rejected = matches!(chunk, AiStreamChunk::UserInputRejected);
        if self.active_session_id.as_deref() == Some(id) {
            self.reply.apply(Some(id), assistant_id, chunk);
            if rejected { self.coordinator.lock().reconcile_rejected_task(id, &self.reply.messages); }
            self.sync_active_session_snapshot(agent);
        } else if let Some(reply) = self.background_replies.get_mut(id) {
            reply.apply(Some(id), assistant_id, chunk);
            if rejected { self.coordinator.lock().reconcile_rejected_task(id, &reply.messages); }
            if reply.cancel.is_none() {
                if let Some(reply) = self.background_replies.remove(id) {
                    self.save_background_reply(id, reply);
                }
            }
        }
    }

    fn save_background_reply(&mut self, id: &str, reply: ChatReply) {
        let Some(session) = Arc::make_mut(&mut self.sessions).iter_mut().find(|s| s.id == id) else {
            return;
        };
        session.messages = reply.messages;
        session.updated_at = chrono::Utc::now().timestamp_millis();
        if let Some(store) = &self.history_store {
            match session.save(store, &self.scope, self.settings_dir.as_deref(), &self.recovery) {
                Ok(Some(warning)) => { crate::chrome::overlays::toast_warning(warning, Some("Catty".into())); }
                Ok(None) => {}
                Err(error) => { crate::chrome::overlays::toast_error(error, Some("Catty".into())); }
            }
        }
    }

    pub(super) fn select_codex_user_input_option(
        &mut self,
        interaction_id: &str,
        question_id: &str,
        value: String,
    ) {
        if let Some(pending) = self
            .reply
            .pending_codex_inputs
            .iter_mut()
            .find(|p| p.interaction_id == interaction_id)
        {
            pending.values.insert(question_id.to_owned(), value);
        }
    }

    pub(super) fn submit_codex_user_input(&mut self, interaction_id: &str) -> bool {
        let Some(pos) = self
            .reply
            .pending_codex_inputs
            .iter()
            .position(|p| p.interaction_id == interaction_id)
        else {
            return false;
        };
        let qs: Vec<(String, bool)> = self.reply.pending_codex_inputs[pos]
            .questions
            .iter()
            .map(|q| (q.id.clone(), q.is_secret))
            .collect();
        if !netcatty_chat_ui::ai::codex_user_input_is_complete(
            &qs,
            &self.reply.pending_codex_inputs[pos].values,
        ) {
            return false;
        }
        let pending = self.reply.pending_codex_inputs.remove(pos);
        let mut answers = HashMap::new();
        for q in &pending.questions {
            if let Some(val) = pending.values.get(&q.id) {
                let normalized = if q.is_secret {
                    val.clone()
                } else {
                    val.trim().to_owned()
                };
                answers.insert(q.id.clone(), vec![normalized]);
            }
        }
        let _ = pending.respond.try_send(answers);
        true
    }

    pub(super) fn skip_codex_user_input(&mut self, interaction_id: &str) -> bool {
        let Some(pos) = self
            .reply
            .pending_codex_inputs
            .iter()
            .position(|p| p.interaction_id == interaction_id)
        else {
            return false;
        };
        let pending = self.reply.pending_codex_inputs.remove(pos);
        let _ = pending.respond.try_send(HashMap::new());
        true
    }

    pub(super) fn toggle_elicitation_option(
        &mut self,
        elicitation_id: &str,
        field_id: &str,
        key: String,
    ) {
        let Some(pending) = self
            .reply
            .pending_elicitations
            .iter_mut()
            .find(|p| p.elicitation_id == elicitation_id)
        else {
            return;
        };
        let Some(field) = pending.fields.iter().find(|f| f.id == field_id) else {
            return;
        };
        let is_array = field.field_type == "array";
        let max_items = field.max_items;
        let entry = pending.values.entry(field_id.to_owned()).or_default();
        if is_array {
            if let Some(idx) = entry.iter().position(|k| k == &key) {
                entry.remove(idx);
            } else if max_items.is_none_or(|limit| entry.len() < limit) {
                entry.push(key);
            }
        } else {
            entry.clear();
            entry.push(key);
        }
    }

    pub(super) fn elicitation_is_complete(pending: &PendingCodebuddyElicitation) -> bool {
        Self::elicitation_content(pending).is_some()
    }

    pub(super) fn elicitation_value(
        pending: &PendingCodebuddyElicitation,
        field: &ElicitationField,
    ) -> Option<serde_json::Value> {
        use serde_json::Value;
        let vals = pending.values.get(&field.id)?;
        let option = |key: &String| field.options.iter().find(|o| &o.key == key).map(|o| o.value.clone());
        let value = if field.field_type == "array" {
            Value::Array(vals.iter().map(option).collect::<Option<Vec<_>>>()?)
        } else if !field.options.is_empty() {
            option(vals.first()?)?
        } else {
            let raw = vals.first()?;
            match field.field_type.as_str() {
                "boolean" => Value::Bool(raw.parse().ok()?),
                "integer" => Value::from(raw.trim().parse::<i64>().ok()?),
                "number" => Value::Number(serde_json::Number::from_f64(raw.trim().parse().ok()?)?),
                _ if matches!(pending.source.as_deref(), Some("codebuddy-native" | "grok")) => {
                    if raw.trim().encode_utf16().count() > 2000 { return None; }
                    Value::String(raw.trim().to_owned())
                }
                _ => Value::String(raw.clone()),
            }
        };
        field.accepts_answer(&value).then_some(value)
    }

    fn elicitation_content(
        pending: &PendingCodebuddyElicitation,
    ) -> Option<serde_json::Map<String, serde_json::Value>> {
        let mut map = serde_json::Map::new();
        for field in &pending.fields {
            if !field.required && !pending.values.contains_key(&field.id) { continue; }
            map.insert(field.id.clone(), Self::elicitation_value(pending, field)?);
        }
        Some(map)
    }

    pub(super) fn respond_elicitation(
        &mut self,
        elicitation_id: &str,
        action: ElicitationAction,
    ) -> bool {
        let Some(pos) = self
            .reply
            .pending_elicitations
            .iter()
            .position(|p| p.elicitation_id == elicitation_id)
        else {
            return false;
        };
        let content = if action == ElicitationAction::Accept {
            let Some(values) = Self::elicitation_content(&self.reply.pending_elicitations[pos]) else {
                return false;
            };
            Some(values)
        } else {
            None
        };
        let pending = self.reply.pending_elicitations.remove(pos);
        let _ = pending.respond.try_send((action, content));
        true
    }
}
