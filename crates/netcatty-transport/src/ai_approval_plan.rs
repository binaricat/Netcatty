//! Pure Codex App Server & standalone MCP/SDK approval render planning
//! ported 1:1 from `components/ai/ChatMessageList.tsx:137-165,944-978` (`06b-069`, `06b-070`).

use std::collections::{HashMap, HashSet};

use super::{ApprovalInteractionKind, ApprovalRequest, ApprovalSource};

#[derive(Debug, Clone)]
pub struct CodexApprovalRenderEntry {
    pub approval_id: String,
    pub request: ApprovalRequest,
}

#[derive(Debug, Clone, Default)]
pub struct CodexApprovalRenderPlan {
    pub by_item_id: HashMap<String, Vec<CodexApprovalRenderEntry>>,
    pub standalone: Vec<CodexApprovalRenderEntry>,
}

/// Group pending Codex App Server approvals per `itemId` inline under their rendered pending
/// tool call (scoped by `active_session_id`), placing unmatched ones in `standalone` (`06b-069`).
pub fn build_codex_approval_render_plan(
    pending_approvals: &[(String, ApprovalRequest)],
    rendered_pending_tool_call_ids: &HashSet<String>,
    active_session_id: Option<&str>,
) -> CodexApprovalRenderPlan {
    let mut plan = CodexApprovalRenderPlan::default();
    for (approval_id, request) in pending_approvals {
        if request.source != Some(ApprovalSource::CodexAppServer) {
            continue;
        }
        if let Some(active) = active_session_id {
            if request.chat_session_id.as_deref() != Some(active) {
                continue;
            }
        }
        let entry = CodexApprovalRenderEntry {
            approval_id: approval_id.clone(),
            request: request.clone(),
        };
        if let Some(item_id) = request
            .item_id
            .as_deref()
            .filter(|id| !id.is_empty() && rendered_pending_tool_call_ids.contains(*id))
        {
            plan.by_item_id
                .entry(item_id.to_owned())
                .or_default()
                .push(entry);
        } else {
            plan.standalone.push(entry);
        }
    }
    plan
}

/// Select standalone MCP/SDK approval requests (`id.starts_with("mcp_approval_")`, excluding
/// `plan-review` and `__external_mcp__`, scoped to `active_session_id`) (`06b-070`).
pub fn select_standalone_mcp_approvals(
    pending_approvals: &[(String, ApprovalRequest)],
    active_session_id: Option<&str>,
) -> Vec<(String, ApprovalRequest)> {
    pending_approvals
        .iter()
        .filter(|(id, req)| {
            if !id.starts_with("mcp_approval_") {
                return false;
            }
            if req.interaction_kind == Some(ApprovalInteractionKind::PlanReview) {
                return false;
            }
            if req.chat_session_id.as_deref().is_some_and(|id| {
                id == "__external_mcp__" || id.starts_with("__external_mcp__:")
            }) {
                return false;
            }
            active_session_id.is_none() || req.chat_session_id.as_deref() == active_session_id
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::approval_gate::ApprovalTarget;
    use serde_json::json;

    fn req(
        id: &str,
        tool: &str,
        source: Option<ApprovalSource>,
        session: Option<&str>,
        item_id: Option<&str>,
    ) -> (String, ApprovalRequest) {
        (
            id.to_owned(),
            ApprovalRequest {
                tool_call_id: id.to_owned(),
                tool_name: tool.to_owned(),
                args: json!({"command": "ls"}),
                chat_session_id: session.map(str::to_owned),
                capability_id: None,
                source,
                item_id: item_id.map(str::to_owned),
                allow_session: Some(true),
                interaction_kind: None,
                target: None,
            },
        )
    }

    #[test]
    fn build_codex_approval_render_plan_groups_multiple_per_item_id_and_scopes_by_session() {
        let pending = vec![
            req("ap-1", "codex.command", Some(ApprovalSource::CodexAppServer), Some("chat-a"), Some("item-1")),
            req("ap-2", "codex.permissions", Some(ApprovalSource::CodexAppServer), Some("chat-a"), Some("item-1")),
            req("ap-3", "codex.file_change", Some(ApprovalSource::CodexAppServer), Some("chat-a"), Some("item-missing")),
            req("ap-4", "codex.command", Some(ApprovalSource::CodexAppServer), Some("chat-b"), Some("item-1")),
            req("ap-5", "terminal_execute", Some(ApprovalSource::Catty), Some("chat-a"), Some("item-1")),
        ];
        let rendered = HashSet::from(["item-1".to_owned()]);
        let plan = build_codex_approval_render_plan(&pending, &rendered, Some("chat-a"));

        let inline = plan.by_item_id.get("item-1").expect("grouped inline approvals");
        assert_eq!(inline.len(), 2);
        assert_eq!(inline[0].approval_id, "ap-1");
        assert_eq!(inline[1].approval_id, "ap-2");

        assert_eq!(plan.standalone.len(), 1);
        assert_eq!(plan.standalone[0].approval_id, "ap-3");
    }

    #[test]
    fn select_standalone_mcp_approvals_filters_prefix_plan_review_external_and_session() {
        let mut plan_review = req(
            "mcp_approval_plan",
            "ExitPlanMode",
            Some(ApprovalSource::Mcp),
            Some("chat-a"),
            None,
        );
        plan_review.1.interaction_kind = Some(ApprovalInteractionKind::PlanReview);

        let mut matching = req(
            "mcp_approval_1",
            "terminal_execute",
            Some(ApprovalSource::Mcp),
            Some("chat-a"),
            None,
        );
        matching.1.target = Some(ApprovalTarget {
            session_id: "sess-1".into(),
            host_id: "host-1".into(),
            label: "Prod Web".into(),
            hostname: "10.0.0.5".into(),
        });

        let pending = vec![
            matching,
            plan_review,
            req("mcp_approval_ext", "terminal_execute", Some(ApprovalSource::Mcp), Some("__external_mcp__"), None),
            req("mcp_approval_ext_client", "terminal_execute", Some(ApprovalSource::Mcp), Some("__external_mcp__:client-a"), None),
            req("mcp_approval_other", "terminal_execute", Some(ApprovalSource::Mcp), Some("chat-b"), None),
            req("tc-normal", "terminal_execute", Some(ApprovalSource::Catty), Some("chat-a"), None),
        ];

        let selected = select_standalone_mcp_approvals(&pending, Some("chat-a"));
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0, "mcp_approval_1");
        assert_eq!(
            selected[0].1.target.as_ref().map(|t| (t.label.as_str(), t.hostname.as_str())),
            Some(("Prod Web", "10.0.0.5"))
        );
    }
}
