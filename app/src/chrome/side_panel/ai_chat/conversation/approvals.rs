//! Pending-approval auto-scroll (`06b-039`) and standalone Codex / MCP approval card
//! planning & rendering (`06b-069`, `06b-070`) for the AI conversation viewport.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{AnyElement, App, ClickEvent, SharedString, Window};
use netcatty_chat_ui::ai::{
    ai_tool_call_card_with_options, AiApprovalTarget, AiToolCallCardOptions, AiToolCallCardProps,
    AiToolCallStatus,
};
use netcatty_transport::ai::approval_gate::{
    global_approval_gate, ApprovalRequest, ApprovalSource, CodexApprovalRenderEntry,
    ResolveApprovalOptions,
};
use netcatty_transport::ai::permission_grants::{
    add_permission_grant_to_dir, build_grants_from_approval, is_fresh_approval_only_capability,
    resolve_capability_id,
};
use netcatty_ui::tokens::UiTokens;
use parking_lot::Mutex;

use super::super::{LiveAiPanelRuntime, LiveChatMessage};
use crate::chrome::side_panel::state::AiMessageRole;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ApprovalScrollTarget {
    Row(usize),
    Bottom,
}

/// Tracks which pending approval IDs have already triggered auto-scroll-into-view
/// so entering `PendingApproval` scrolls the card into view once (`06b-039`) without
/// fighting manual user scrolling during review.
#[derive(Default)]
pub(super) struct ApprovalScrollState {
    seen_pending_ids: HashSet<String>,
    pub(super) pending_target: Option<ApprovalScrollTarget>,
    pub(super) waiting_layout: bool,
}

impl ApprovalScrollState {
    pub(super) fn reset(&mut self) {
        self.seen_pending_ids.clear();
        self.pending_target = None;
        self.waiting_layout = false;
    }

    pub(super) fn cancel(&mut self) {
        self.pending_target = None;
        self.waiting_layout = false;
    }

    /// Detect newly-entered pending approvals across message tool calls and standalone
    /// Codex / MCP cards. Returns `Some(target)` when an unseen approval just entered pending.
    pub(super) fn observe_pending(
        &mut self,
        messages: &[std::borrow::Cow<'_, LiveChatMessage>],
        explicit_id: Option<String>,
        codex_by_item: &HashMap<String, Vec<CodexApprovalRenderEntry>>,
        standalone_codex: &[CodexApprovalRenderEntry],
        standalone_mcp: &[(String, ApprovalRequest)],
    ) -> Option<ApprovalScrollTarget> {
        let mut current: Vec<(String, ApprovalScrollTarget)> = Vec::new();
        for (row_idx, msg) in messages.iter().enumerate() {
            for tc in &msg.tool_calls {
                if tc.result_in_separate_row {
                    continue;
                }
                if tc.status == AiToolCallStatus::PendingApproval {
                    current.push((tc.id.clone(), ApprovalScrollTarget::Row(row_idx)));
                }
                if let Some(entries) = codex_by_item.get(&tc.id) {
                    for entry in entries {
                        current.push((
                            entry.approval_id.clone(),
                            ApprovalScrollTarget::Row(row_idx),
                        ));
                    }
                }
            }
        }
        for (id, _) in standalone_mcp {
            current.push((id.clone(), ApprovalScrollTarget::Bottom));
        }
        for entry in standalone_codex {
            current.push((entry.approval_id.clone(), ApprovalScrollTarget::Bottom));
        }

        let live_set: HashSet<&str> = current.iter().map(|(id, _)| id.as_str()).collect();
        self.seen_pending_ids
            .retain(|id| live_set.contains(id.as_str()));

        let mut newly_entered: Option<ApprovalScrollTarget> = None;
        if let Some(id) = explicit_id {
            if let Some((_, target)) = current.iter().find(|(cid, _)| cid == &id) {
                if self.seen_pending_ids.insert(id) {
                    newly_entered = Some(*target);
                }
            }
        }
        for (id, target) in current {
            if self.seen_pending_ids.insert(id) && newly_entered.is_none() {
                newly_entered = Some(target);
            }
        }
        if let Some(target) = newly_entered {
            self.pending_target = Some(target);
            self.waiting_layout = true;
        }
        newly_entered
    }
}

/// Compute target Y scroll offset to align `item_bottom` with `viewport_bottom`
/// (`scrollIntoView({ block: 'end' })`, `06b-039`).
pub(super) fn compute_scroll_into_view_block_end(
    viewport_bottom: f32,
    item_bottom: f32,
    max_offset: f32,
    current_offset: f32,
) -> f32 {
    let delta = item_bottom - viewport_bottom;
    (current_offset - delta).clamp(-max_offset.max(0.0), 0.0)
}

/// Collect IDs of assistant tool calls that are currently rendered as unresolved/pending
/// (`ChatMessageList.tsx:464-475`).
pub(super) fn rendered_pending_tool_call_ids(
    messages: &[std::borrow::Cow<'_, LiveChatMessage>],
) -> HashSet<String> {
    let mut resolved = HashSet::new();
    for msg in messages {
        if msg.role == AiMessageRole::Tool {
            for tc in &msg.tool_calls {
                resolved.insert(tc.id.as_str());
            }
        }
    }
    let mut pending = HashSet::new();
    for msg in messages {
        if msg.role == AiMessageRole::Assistant {
            for tc in &msg.tool_calls {
                if !tc.result_in_separate_row
                    && tc.output.is_none()
                    && !resolved.contains(tc.id.as_str())
                {
                    pending.insert(tc.id.clone());
                }
            }
        }
    }
    pending
}

pub(super) fn approval_targets_map(
    pending: &[(String, ApprovalRequest)],
) -> HashMap<String, AiApprovalTarget> {
    pending
        .iter()
        .filter_map(|(id, req)| {
            let t = req.target.as_ref()?;
            Some((
                id.clone(),
                AiApprovalTarget {
                    label: t.label.clone().into(),
                    hostname: t.hostname.clone().into(),
                },
            ))
        })
        .collect()
}

fn resolve_gate_approval(
    rt_arc: &Arc<Mutex<LiveAiPanelRuntime>>,
    approval_id: &str,
    request: &ApprovalRequest,
    decision: super::super::ToolApprovalDecision,
) {
    let is_codex = request.source == Some(ApprovalSource::CodexAppServer);
    let (dir, has_persister, active_session_id) = {
        let mut g = rt_arc.lock();
        g.reply.approvals.remove(approval_id);
        (
            g.settings_dir.clone(),
            g.grant_persister_unsub.is_some(),
            g.active_session_id.clone(),
        )
    };
    let cap_id = request
        .capability_id
        .clone()
        .unwrap_or_else(|| resolve_capability_id(&request.tool_name));
    let grants = if decision == super::super::ToolApprovalDecision::AlwaysAllow && !is_codex {
        build_grants_from_approval(
            &cap_id,
            &request.args,
            request
                .chat_session_id
                .as_deref()
                .or(active_session_id.as_deref()),
        )
    } else {
        Vec::new()
    };
    let gate_opts = match decision {
        super::super::ToolApprovalDecision::ApproveOnce => ResolveApprovalOptions::approve_once(),
        super::super::ToolApprovalDecision::AlwaysAllow if is_codex => {
            // Codex App Server "Allow for session" is session-scoped and never persists
            // a permanent Netcatty PermissionGrantRule.
            ResolveApprovalOptions::approve_session()
        }
        super::super::ToolApprovalDecision::AlwaysAllow => {
            ResolveApprovalOptions::always_allow(grants.clone())
        }
        super::super::ToolApprovalDecision::Reject => ResolveApprovalOptions::reject(),
    };
    let resolved = global_approval_gate().resolve_approval(approval_id, gate_opts);
    if resolved && !is_codex && !has_persister {
        for rule in grants {
            add_permission_grant_to_dir(dir.as_deref(), rule);
        }
    }
}

/// Render a pending approval card sourced directly from `ApprovalGate`
/// (inline Codex App Server approvals, standalone Codex approvals, or standalone MCP/SDK approvals).
pub(in super::super) fn render_gate_approval_card(
    element_id: SharedString,
    approval_id: &str,
    request: &ApprovalRequest,
    display_tool_name: &str,
    labels: netcatty_ui::i18n::Messages,
    rt_arc: Arc<Mutex<LiveAiPanelRuntime>>,
    tokens: &UiTokens,
) -> AnyElement {
    let is_codex = request.source == Some(ApprovalSource::CodexAppServer);
    let args_json = serde_json::to_string(&request.args).unwrap_or_else(|_| "{}".to_owned());
    let frozen_cmd = netcatty_chat_ui::ai::extract_tool_call_display_command(&args_json);
    let cap_id = request
        .capability_id
        .clone()
        .unwrap_or_else(|| resolve_capability_id(display_tool_name));
    let allow_always = if is_codex {
        request.allow_session != Some(false)
    } else {
        request.allow_session != Some(false) && !is_fresh_approval_only_capability(Some(&cap_id))
    };

    let rt_rej = rt_arc.clone();
    let id_rej = approval_id.to_owned();
    let req_rej = request.clone();
    let rt_once = rt_arc.clone();
    let id_once = approval_id.to_owned();
    let req_once = request.clone();
    let rt_all = rt_arc.clone();
    let id_all = approval_id.to_owned();
    let req_all = request.clone();
    let copy_text = frozen_cmd.clone().unwrap_or_else(|| args_json.clone());

    let props = AiToolCallCardProps {
        terminal_approval: None,
        labels,
        command_summary: args_json.into(),
        frozen_review_command: frozen_cmd.map(Into::into),
        tool_name: Some(display_tool_name.to_owned().into()),
        output: None,
        poll_view: None,
        approval_hint: Some(labels.text("ai.chat.toolApprovalHint").into()),
        status: AiToolCallStatus::PendingApproval,
        expanded: true,
        command_expanded: false,
        command_copied: false,
        on_toggle: None,
        on_toggle_command_expand: None,
        on_copy_command: Some(Box::new(move |_, _, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(copy_text.clone()));
        })),
        on_reject: Some(Box::new(move |_, _, cx| {
            resolve_gate_approval(
                &rt_rej,
                &id_rej,
                &req_rej,
                super::super::ToolApprovalDecision::Reject,
            );
            cx.refresh_windows();
        })),
        on_approve_once: Some(Box::new(move |_, _, cx| {
            resolve_gate_approval(
                &rt_once,
                &id_once,
                &req_once,
                super::super::ToolApprovalDecision::ApproveOnce,
            );
            cx.refresh_windows();
        })),
        on_always_allow: allow_always.then(|| {
            let cb: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> = Box::new(move |_, _, cx| {
                resolve_gate_approval(
                    &rt_all,
                    &id_all,
                    &req_all,
                    super::super::ToolApprovalDecision::AlwaysAllow,
                );
                cx.refresh_windows();
            });
            cb
        }),
    };

    let options = AiToolCallCardOptions {
        approval_target: request.target.as_ref().map(|t| AiApprovalTarget {
            label: t.label.clone().into(),
            hostname: t.hostname.clone().into(),
        }),
        always_allow_label: (is_codex && allow_always)
            .then(|| labels.text("ai.codex.appServer.approval.allowSession").into()),
        always_allow_title: None,
        on_review_interaction: None,
    };

    ai_tool_call_card_with_options(element_id, props, options, tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn approval_scroll_state_triggers_once_on_enter_and_retriggers_on_new_id() {
        let mut state = ApprovalScrollState::default();
        let req = ApprovalRequest {
            tool_call_id: "mcp_approval_1".into(),
            tool_name: "terminal_execute".into(),
            args: json!({"command": "whoami"}),
            chat_session_id: Some("chat-1".into()),
            capability_id: None,
            source: Some(ApprovalSource::Mcp),
            item_id: None,
            allow_session: Some(true),
            interaction_kind: None,
            target: None,
        };
        let mcp = vec![("mcp_approval_1".to_owned(), req.clone())];

        // Entering pending triggers Bottom scroll target
        let first = state.observe_pending(&[], None, &HashMap::new(), &[], &mcp);
        assert_eq!(first, Some(ApprovalScrollTarget::Bottom));
        assert!(state.waiting_layout);

        // Subsequent render frame with the same pending ID does NOT re-trigger
        let second = state.observe_pending(&[], None, &HashMap::new(), &[], &mcp);
        assert_eq!(second, None);

        // Once resolved and a new approval enters, triggers again
        let cleared = state.observe_pending(&[], None, &HashMap::new(), &[], &[]);
        assert_eq!(cleared, None);
        let mcp2 = vec![("mcp_approval_2".to_owned(), req)];
        let third = state.observe_pending(&[], None, &HashMap::new(), &[], &mcp2);
        assert_eq!(third, Some(ApprovalScrollTarget::Bottom));
    }

    #[::core::prelude::v1::test]
    fn compute_scroll_into_view_block_end_clamps_to_scroll_bounds() {
        // Item bottom is 120px below viewport bottom -> scroll down by 120px
        assert_eq!(
            compute_scroll_into_view_block_end(500.0, 620.0, 400.0, -50.0),
            -170.0
        );
        // Clamps to -max_offset when item is beyond max_offset
        assert_eq!(
            compute_scroll_into_view_block_end(500.0, 950.0, 300.0, -50.0),
            -300.0
        );
        // Clamps to 0 when scrolling above top
        assert_eq!(
            compute_scroll_into_view_block_end(500.0, 300.0, 300.0, -50.0),
            0.0
        );
    }
}
