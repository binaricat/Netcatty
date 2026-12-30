//! Promise/future-based tool approval gate ported 1:1 from
//! `infrastructure/ai/shared/approvalConstants.ts` and
//! `infrastructure/ai/shared/approvalGate.ts`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::oneshot;

#[path = "ai_approval_plan.rs"]
pub mod plan;
pub use plan::{
    build_codex_approval_render_plan, select_standalone_mcp_approvals, CodexApprovalRenderEntry,
    CodexApprovalRenderPlan,
};

use super::permission_grants::{
    get_active_permission_grants, is_fresh_approval_only_capability, match_permission_grant,
    refresh_permission_grants_from_storage, resolve_capability_id, PermissionGrantMatchContext,
    PermissionGrantRule,
};

/// Renderer-side Catty tool approval idle timeout (5 minutes).
pub const CATTY_APPROVAL_TIMEOUT_MS: u64 = 5 * 60 * 1000;
/// Hard ceiling from approval creation (3x default idle = 15 minutes).
pub const CATTY_APPROVAL_HARD_DEADLINE_MS: u64 = 15 * 60 * 1000;
/// Absolute upper bound for any Catty approval hard deadline (30 minutes).
pub const CATTY_APPROVAL_HARD_DEADLINE_MAX_MS: u64 = 30 * 60 * 1000;
/// MCP / external SDK approval timeout (~110s).
pub const MCP_APPROVAL_TIMEOUT_MS: u64 = 110 * 1000;

/// Resolve idle vs hard deadline for a Catty approval request.
/// `hard_deadline_ms` is always `>= idle_ms` and capped at 30m when `3 * idle_ms` exceeds 30m
/// (unless `idle_ms` itself is larger).
pub fn resolve_catty_approval_deadlines(timeout_ms: u64) -> (u64, u64) {
    let idle_ms = timeout_ms;
    let scaled = idle_ms.saturating_mul(3);
    let hard_deadline_ms = idle_ms.max(scaled.min(CATTY_APPROVAL_HARD_DEADLINE_MAX_MS));
    (idle_ms, hard_deadline_ms)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalSource {
    Catty,
    Mcp,
    CodexAppServer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalInteractionKind {
    PlanReview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ApprovalScope {
    #[default]
    Once,
    Session,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalTarget {
    pub session_id: String,
    pub host_id: String,
    pub label: String,
    pub hostname: String,
}

#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub tool_call_id: String,
    pub tool_name: String,
    pub args: Value,
    pub chat_session_id: Option<String>,
    pub capability_id: Option<String>,
    pub source: Option<ApprovalSource>,
    pub item_id: Option<String>,
    pub allow_session: Option<bool>,
    pub interaction_kind: Option<ApprovalInteractionKind>,
    pub target: Option<ApprovalTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalResolution {
    pub approved: bool,
    pub scope: ApprovalScope,
    pub cancelled: bool,
}

#[derive(Debug, Clone)]
pub struct ResolveApprovalOptions {
    pub approved: bool,
    pub persist_grants: Vec<PermissionGrantRule>,
    pub scope: ApprovalScope,
    pub cancelled: bool,
}

impl ResolveApprovalOptions {
    pub fn approve_once() -> Self {
        Self {
            approved: true,
            persist_grants: Vec::new(),
            scope: ApprovalScope::Once,
            cancelled: false,
        }
    }

    pub fn always_allow(persist_grants: Vec<PermissionGrantRule>) -> Self {
        Self {
            approved: true,
            persist_grants,
            scope: ApprovalScope::Once,
            cancelled: false,
        }
    }

    pub fn approve_session() -> Self {
        Self {
            approved: true,
            persist_grants: Vec::new(),
            scope: ApprovalScope::Session,
            cancelled: false,
        }
    }

    pub fn reject() -> Self {
        Self {
            approved: false,
            persist_grants: Vec::new(),
            scope: ApprovalScope::Once,
            cancelled: false,
        }
    }
}

pub type GrantPersister = Arc<dyn Fn(PermissionGrantRule) + Send + Sync>;
pub type ApprovalRequestListener = Arc<dyn Fn(&ApprovalRequest) + Send + Sync>;
pub type ApprovalClearedListener = Arc<dyn Fn(&[String]) + Send + Sync>;
pub type ExternalApprovalResolver = Box<dyn FnOnce(ApprovalResolution) + Send>;

struct PendingEntry {
    seq: u64,
    request: ApprovalRequest,
    waiters: Vec<oneshot::Sender<ApprovalResolution>>,
    external_resolver: Option<ExternalApprovalResolver>,
    idle_ms: u64,
    hard_deadline_at: Option<Instant>,
    timer_generation: u64,
    timer_handle: Option<tokio::task::JoinHandle<()>>,
}

impl PendingEntry {
    fn resolve_all(mut self, resolution: ApprovalResolution) {
        if let Some(handle) = self.timer_handle.take() {
            handle.abort();
        }
        if let Some(ext) = self.external_resolver.take() {
            ext(resolution);
        }
        for tx in self.waiters.drain(..) {
            let _ = tx.send(resolution);
        }
    }
}

struct GateState {
    pending: HashMap<String, PendingEntry>,
    persister_stack: Vec<(u64, GrantPersister)>,
    request_listeners: Vec<(u64, ApprovalRequestListener)>,
    cleared_listeners: Vec<(u64, ApprovalClearedListener)>,
}

impl Default for GateState {
    fn default() -> Self {
        Self {
            pending: HashMap::new(),
            persister_stack: Vec::new(),
            request_listeners: Vec::new(),
            cleared_listeners: Vec::new(),
        }
    }
}

/// Pure, thread-safe ApprovalGate matching official `approvalGate.ts`.
pub struct ApprovalGate {
    state: Arc<Mutex<GateState>>,
    next_id: AtomicU64,
}

impl Default for ApprovalGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ApprovalGate {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(GateState::default())),
            next_id: AtomicU64::new(1),
        }
    }

    fn alloc_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Register a grant persister on a LIFO stack (supports multiple mounted panels).
    /// Returns an unsubscribe closure removing this persister registration.
    pub fn register_grant_persister(&self, persister: GrantPersister) -> Box<dyn FnOnce() + Send> {
        let id = self.alloc_id();
        self.state.lock().persister_stack.push((id, persister));
        let state = self.state.clone();
        Box::new(move || {
            let mut g = state.lock();
            if let Some(pos) = g.persister_stack.iter().rposition(|(eid, _)| *eid == id) {
                g.persister_stack.remove(pos);
            }
        })
    }

    pub fn on_approval_request(&self, listener: ApprovalRequestListener) -> Box<dyn FnOnce() + Send> {
        let id = self.alloc_id();
        self.state.lock().request_listeners.push((id, listener));
        let state = self.state.clone();
        Box::new(move || {
            state.lock().request_listeners.retain(|(eid, _)| *eid != id);
        })
    }

    pub fn on_approval_cleared(&self, listener: ApprovalClearedListener) -> Box<dyn FnOnce() + Send> {
        let id = self.alloc_id();
        self.state.lock().cleared_listeners.push((id, listener));
        let state = self.state.clone();
        Box::new(move || {
            state.lock().cleared_listeners.retain(|(eid, _)| *eid != id);
        })
    }

    /// Check whether `request` is already auto-granted by persisted permission rules.
    /// Rejects fresh-approval-only capabilities unconditionally.
    pub fn is_granted_by_rules(request: &ApprovalRequest) -> bool {
        let capability_id = request
            .capability_id
            .clone()
            .unwrap_or_else(|| resolve_capability_id(&request.tool_name));
        if is_fresh_approval_only_capability(Some(&capability_id)) {
            return false;
        }
        refresh_permission_grants_from_storage();
        let rules = get_active_permission_grants();
        let session_id = request.args.get("sessionId").and_then(Value::as_str);
        let host_id = request
            .target
            .as_ref()
            .map(|t| t.host_id.as_str())
            .or_else(|| request.args.get("hostId").and_then(Value::as_str));
        match_permission_grant(
            &rules,
            &PermissionGrantMatchContext {
                capability_id: &capability_id,
                chat_session_id: request.chat_session_id.as_deref(),
                session_id,
                host_id,
                hostname: request.target.as_ref().map(|t| t.hostname.as_str()),
                args: Some(&request.args),
            },
        )
        .is_some()
    }

    /// Request user approval for a tool call.
    /// - Short-circuits `true` if `is_granted_by_rules` matches.
    /// - Coalesces duplicate concurrent waiters for the same `tool_call_id`.
    /// - Arms an idle auto-deny timer capped by the hard creation deadline.
    pub async fn request_approval(
        &self,
        tool_call_id: impl Into<String>,
        tool_name: impl Into<String>,
        args: Value,
        chat_session_id: Option<String>,
        timeout_ms: Option<u64>,
        capability_id: Option<String>,
    ) -> bool {
        let tool_call_id = tool_call_id.into();
        let tool_name = tool_name.into();
        let resolved_cap = capability_id.unwrap_or_else(|| resolve_capability_id(&tool_name));
        let request = ApprovalRequest {
            tool_call_id: tool_call_id.clone(),
            tool_name,
            args,
            chat_session_id,
            capability_id: Some(resolved_cap),
            source: Some(ApprovalSource::Catty),
            item_id: None,
            allow_session: None,
            interaction_kind: None,
            target: None,
        };

        if Self::is_granted_by_rules(&request) {
            return true;
        }

        let (tx, rx) = oneshot::channel();
        let notify_listeners = {
            let mut g = self.state.lock();
            if let Some(existing) = g.pending.get_mut(&tool_call_id) {
                existing.waiters.push(tx);
                Vec::new()
            } else {
                let (idle_ms, hard_deadline_ms) =
                    resolve_catty_approval_deadlines(timeout_ms.unwrap_or(CATTY_APPROVAL_TIMEOUT_MS));
                let hard_deadline_at = Instant::now() + Duration::from_millis(hard_deadline_ms);
                let timer_gen = 1u64;
                let timer_handle = self.spawn_timeout_task(tool_call_id.clone(), timer_gen, idle_ms);

                g.pending.insert(
                    tool_call_id.clone(),
                    PendingEntry {
                        seq: self.alloc_id(),
                        request: request.clone(),
                        waiters: vec![tx],
                        external_resolver: None,
                        idle_ms,
                        hard_deadline_at: Some(hard_deadline_at),
                        timer_generation: timer_gen,
                        timer_handle,
                    },
                );
                g.request_listeners
                    .iter()
                    .map(|(_, l)| l.clone())
                    .collect::<Vec<_>>()
            }
        };

        for listener in notify_listeners {
            listener(&request);
        }

        rx.await.map(|r| r.approved).unwrap_or(false)
    }

    fn spawn_timeout_task(
        &self,
        tool_call_id: String,
        expected_gen: u64,
        delay_ms: u64,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let state = self.state.clone();
        Some(handle.spawn(async move {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let (removed, cleared_listeners) = {
                let mut g = state.lock();
                let should_deny = g
                    .pending
                    .get(&tool_call_id)
                    .is_some_and(|e| e.timer_generation == expected_gen);
                if !should_deny {
                    return;
                }
                let entry = g.pending.remove(&tool_call_id);
                let listeners = g
                    .cleared_listeners
                    .iter()
                    .map(|(_, l)| l.clone())
                    .collect::<Vec<_>>();
                (entry, listeners)
            };
            if let Some(entry) = removed {
                entry.resolve_all(ApprovalResolution {
                    approved: false,
                    scope: ApprovalScope::Once,
                    cancelled: false,
                });
                let ids = [tool_call_id];
                for l in cleared_listeners {
                    l(&ids);
                }
            }
        }))
    }

    /// Re-arm the idle auto-deny timer from now, never exceeding the hard creation deadline.
    /// If the hard deadline has already elapsed, denies synchronously.
    pub fn cancel_approval_timeout(&self, tool_call_id: &str) {
        let (denied_entry, cleared_listeners) = {
            let mut g = self.state.lock();
            let Some(entry) = g.pending.get_mut(tool_call_id) else {
                return;
            };
            let Some(hard_deadline) = entry.hard_deadline_at else {
                return;
            };
            if let Some(handle) = entry.timer_handle.take() {
                handle.abort();
            }
            let now = Instant::now();
            if now >= hard_deadline {
                let removed = g.pending.remove(tool_call_id);
                let listeners = g
                    .cleared_listeners
                    .iter()
                    .map(|(_, l)| l.clone())
                    .collect::<Vec<_>>();
                (removed, listeners)
            } else {
                let remaining_hard_ms = hard_deadline.saturating_duration_since(now).as_millis() as u64;
                let next_delay = entry.idle_ms.min(remaining_hard_ms);
                entry.timer_generation = entry.timer_generation.saturating_add(1);
                let gen = entry.timer_generation;
                entry.timer_handle = self.spawn_timeout_task(tool_call_id.to_string(), gen, next_delay);
                (None, Vec::new())
            }
        };

        if let Some(entry) = denied_entry {
            entry.resolve_all(ApprovalResolution {
                approved: false,
                scope: ApprovalScope::Once,
                cancelled: false,
            });
            let ids = [tool_call_id.to_string()];
            for l in cleared_listeners {
                l(&ids);
            }
        }
    }

    /// Resolve a pending approval. Ignores stale clicks when the entry is already gone.
    /// Returns `true` if a pending entry was resolved, `false` if stale/missing.
    pub fn resolve_approval(&self, tool_call_id: &str, options: ResolveApprovalOptions) -> bool {
        let (entry, persister) = {
            let mut g = self.state.lock();
            let Some(entry) = g.pending.remove(tool_call_id) else {
                return false;
            };
            let persister = g.persister_stack.last().map(|(_, p)| p.clone());
            (entry, persister)
        };

        let request = entry.request.clone();
        let resolution = ApprovalResolution {
            approved: options.approved,
            scope: options.scope,
            cancelled: options.cancelled,
        };
        entry.resolve_all(resolution);

        if options.approved
            && request.source != Some(ApprovalSource::CodexAppServer)
            && request.interaction_kind != Some(ApprovalInteractionKind::PlanReview)
            && !options.persist_grants.is_empty()
        {
            if let Some(persist) = persister {
                for grant in options.persist_grants {
                    persist(grant);
                }
            }
        }

        true
    }

    pub fn replay_pending_approvals(&self, listener: &ApprovalRequestListener) {
        let pending: Vec<ApprovalRequest> = self
            .state
            .lock()
            .pending
            .values()
            .map(|e| e.request.clone())
            .collect();
        for req in &pending {
            listener(req);
        }
    }

    pub fn register_external_approval(
        &self,
        request: ApprovalRequest,
        on_resolve: ExternalApprovalResolver,
    ) -> bool {
        let notify = {
            let mut g = self.state.lock();
            if g.pending.contains_key(&request.tool_call_id) {
                return false;
            }
            g.pending.insert(
                request.tool_call_id.clone(),
                PendingEntry {
                    seq: self.alloc_id(),
                    request: request.clone(),
                    waiters: Vec::new(),
                    external_resolver: Some(on_resolve),
                    idle_ms: 0,
                    hard_deadline_at: None,
                    timer_generation: 0,
                    timer_handle: None,
                },
            );
            g.request_listeners
                .iter()
                .map(|(_, l)| l.clone())
                .collect::<Vec<_>>()
        };
        for l in notify {
            l(&request);
        }
        true
    }

    pub fn clear_pending_approval_ids(&self, tool_call_ids: &[String]) {
        let (cleared_ids, listeners) = {
            let mut g = self.state.lock();
            let mut cleared = Vec::new();
            for id in tool_call_ids {
                if let Some(entry) = g.pending.remove(id) {
                    if let Some(h) = entry.timer_handle {
                        h.abort();
                    }
                    cleared.push(id.clone());
                }
            }
            let listeners = if cleared.is_empty() {
                Vec::new()
            } else {
                g.cleared_listeners
                    .iter()
                    .map(|(_, l)| l.clone())
                    .collect::<Vec<_>>()
            };
            (cleared, listeners)
        };
        if !cleared_ids.is_empty() {
            for l in listeners {
                l(&cleared_ids);
            }
        }
    }

    pub fn clear_all_pending_approvals(&self, chat_session_id: Option<&str>) {
        let (removed, cleared_ids, listeners) = {
            let mut g = self.state.lock();
            let mut removed = Vec::new();
            let mut cleared_ids = Vec::new();
            match chat_session_id {
                None => {
                    for (id, entry) in g.pending.drain() {
                        cleared_ids.push(id);
                        removed.push(entry);
                    }
                }
                Some(scope_id) => {
                    let matching: Vec<String> = g
                        .pending
                        .iter()
                        .filter(|(_, e)| e.request.chat_session_id.as_deref() == Some(scope_id))
                        .map(|(k, _)| k.clone())
                        .collect();
                    for id in matching {
                        if let Some(entry) = g.pending.remove(&id) {
                            cleared_ids.push(id);
                            removed.push(entry);
                        }
                    }
                }
            }
            let listeners = if cleared_ids.is_empty() {
                Vec::new()
            } else {
                g.cleared_listeners
                    .iter()
                    .map(|(_, l)| l.clone())
                    .collect::<Vec<_>>()
            };
            (removed, cleared_ids, listeners)
        };

        for entry in removed {
            entry.resolve_all(ApprovalResolution {
                approved: false,
                scope: ApprovalScope::Once,
                cancelled: true,
            });
        }
        if !cleared_ids.is_empty() {
            for l in listeners {
                l(&cleared_ids);
            }
        }
    }

    pub fn pending_count(&self) -> usize {
        self.state.lock().pending.len()
    }

    /// Snapshot all currently pending approvals ordered by arrival sequence.
    pub fn pending_approvals(&self) -> Vec<(String, ApprovalRequest)> {
        let g = self.state.lock();
        let mut entries: Vec<(u64, String, ApprovalRequest)> = g
            .pending
            .iter()
            .map(|(id, entry)| (entry.seq, id.clone(), entry.request.clone()))
            .collect();
        entries.sort_by_key(|(seq, _, _)| *seq);
        entries
            .into_iter()
            .map(|(_, id, req)| (id, req))
            .collect()
    }
}

static GLOBAL_APPROVAL_GATE: LazyLock<ApprovalGate> = LazyLock::new(ApprovalGate::new);

pub fn global_approval_gate() -> &'static ApprovalGate {
    &GLOBAL_APPROVAL_GATE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::permission_grants::{
        build_grants_from_approval, configure_permission_grants_dir, set_active_permission_grants,
    };
    use serde_json::json;

    #[test]
    fn resolves_idle_and_hard_deadlines_matching_official_constants() {
        assert_eq!(
            resolve_catty_approval_deadlines(CATTY_APPROVAL_TIMEOUT_MS),
            (CATTY_APPROVAL_TIMEOUT_MS, CATTY_APPROVAL_HARD_DEADLINE_MS)
        );
        // Capped at 30m when 3x exceeds 30m
        assert_eq!(
            resolve_catty_approval_deadlines(15 * 60 * 1000),
            (15 * 60 * 1000, CATTY_APPROVAL_HARD_DEADLINE_MAX_MS)
        );
        // Never smaller than idle itself
        assert_eq!(
            resolve_catty_approval_deadlines(40 * 60 * 1000),
            (40 * 60 * 1000, 40 * 60 * 1000)
        );
    }

    #[tokio::test]
    async fn short_circuits_on_grant_and_coalesces_duplicate_waiters() {
        configure_permission_grants_dir(None);
        let grants = build_grants_from_approval(
            "terminal.execute",
            &json!({ "command": "git status" }),
            None,
        );
        set_active_permission_grants(grants);

        let gate = Arc::new(ApprovalGate::new());
        // Granted command short-circuits immediately
        let ok = gate
            .request_approval(
                "tc-auto",
                "terminal_execute",
                json!({ "command": "git status -s" }),
                Some("chat-1".into()),
                Some(500),
                None,
            )
            .await;
        assert!(ok);
        assert_eq!(gate.pending_count(), 0);

        // Fresh-approval-only bulk tool NEVER auto-grants even with active rules
        let gate_clone = gate.clone();
        let bulk = tokio::spawn(async move {
            gate_clone
                .request_approval(
                    "tc-bulk",
                    "terminal_execute_bulk",
                    json!({ "command": "git status" }),
                    Some("chat-1".into()),
                    Some(2000),
                    None,
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.pending_count(), 1);

        // Duplicate waiter on same tool_call_id coalesces and gets same decision
        let gate_clone2 = gate.clone();
        let bulk_dup = tokio::spawn(async move {
            gate_clone2
                .request_approval(
                    "tc-bulk",
                    "terminal_execute_bulk",
                    json!({ "command": "git status" }),
                    Some("chat-1".into()),
                    Some(2000),
                    None,
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(gate.resolve_approval("tc-bulk", ResolveApprovalOptions::approve_once()));
        // Stale second click is ignored
        assert!(!gate.resolve_approval("tc-bulk", ResolveApprovalOptions::reject()));
        assert!(bulk.await.unwrap());
        assert!(bulk_dup.await.unwrap());
        set_active_permission_grants(Vec::new());
    }

    #[tokio::test]
    async fn resolve_persists_grants_and_skips_codex_and_plan_review() {
        let gate = Arc::new(ApprovalGate::new());
        let persisted = Arc::new(Mutex::new(Vec::<PermissionGrantRule>::new()));
        let persisted_cb = persisted.clone();
        let unsub = gate.register_grant_persister(Arc::new(move |rule| {
            persisted_cb.lock().push(rule);
        }));

        // Catty approval persists grants
        let gate_c = gate.clone();
        let fut = tokio::spawn(async move {
            gate_c
                .request_approval(
                    "tc-catty",
                    "terminal_execute",
                    json!({ "command": "cargo check" }),
                    Some("chat-1".into()),
                    Some(2000),
                    None,
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let rules = build_grants_from_approval(
            "terminal.execute",
            &json!({ "command": "cargo check" }),
            None,
        );
        assert!(gate.resolve_approval("tc-catty", ResolveApprovalOptions::always_allow(rules.clone())));
        assert!(fut.await.unwrap());
        assert_eq!(persisted.lock().len(), 1);

        // Codex App Server approval does NOT persist grants
        let codex_resolved = Arc::new(Mutex::new(None));
        let codex_slot = codex_resolved.clone();
        gate.register_external_approval(
            ApprovalRequest {
                tool_call_id: "codex-1".into(),
                tool_name: "terminal_execute".into(),
                args: json!({ "command": "ls" }),
                chat_session_id: Some("chat-1".into()),
                capability_id: Some("terminal.execute".into()),
                source: Some(ApprovalSource::CodexAppServer),
                item_id: None,
                allow_session: Some(true),
                interaction_kind: None,
                target: None,
            },
            Box::new(move |res| {
                *codex_slot.lock() = Some(res);
            }),
        );
        assert!(gate.resolve_approval(
            "codex-1",
            ResolveApprovalOptions {
                approved: true,
                persist_grants: rules,
                scope: ApprovalScope::Session,
                cancelled: false,
            }
        ));
        assert_eq!(
            *codex_resolved.lock(),
            Some(ApprovalResolution {
                approved: true,
                scope: ApprovalScope::Session,
                cancelled: false
            })
        );
        assert_eq!(persisted.lock().len(), 1);
        unsub();
    }

    #[tokio::test]
    async fn timeout_auto_denies_and_review_rearms_idle_up_to_hard_deadline() {
        configure_permission_grants_dir(None);
        set_active_permission_grants(Vec::new());
        let gate = Arc::new(ApprovalGate::new());
        let cleared = Arc::new(Mutex::new(Vec::<String>::new()));
        let cleared_cb = cleared.clone();
        let _unsub = gate.on_approval_cleared(Arc::new(move |ids| {
            cleared_cb.lock().extend(ids.iter().cloned());
        }));

        let gate_c = gate.clone();
        let fut = tokio::spawn(async move {
            gate_c
                .request_approval(
                    "tc-timeout",
                    "terminal_execute",
                    json!({ "command": "sleep 1" }),
                    Some("chat-1".into()),
                    Some(60),
                    None,
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(35)).await;
        // Re-arm idle before 60ms expires -> stays alive past original 60ms
        gate.cancel_approval_timeout("tc-timeout");
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(gate.pending_count(), 1);
        // Eventually hits idle or hard deadline (180ms) and denies
        assert!(!fut.await.unwrap());
        assert_eq!(gate.pending_count(), 0);
        assert_eq!(cleared.lock().as_slice(), &["tc-timeout".to_string()]);
    }
}
