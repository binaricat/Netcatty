//! Dirty-editor & unfinished-transfers window close/quit guard.
//!
//! 1:1 port of official `electron/bridges/dirtyEditorGuard.cjs` and
//! `electron/bridges/windowManager/mainWindow.cjs:574-592,780-873`.

use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirtyEditorGuardOutcome {
    Allow,
    VetoDirtyEditors,
    VetoTransfers,
}

impl DirtyEditorGuardOutcome {
    pub fn blocks_close(self) -> bool {
        !matches!(self, Self::Allow)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirtyEditorReplyReason {
    DirtyEditors,
    Transfers,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirtyEditorReply {
    pub sender_id: u64,
    pub request_id: Uuid,
    pub has_dirty: bool,
    pub pending: bool,
    pub reason: Option<DirtyEditorReplyReason>,
}

/// Pure round-trip state machine matching `queryDirtyEditors` (`dirtyEditorGuard.cjs:39-98`).
///
/// Guarantees:
/// - Only replies from `expected_sender_id` with matching `request_id` are accepted.
/// - `{ pending: true, has_dirty: true, reason: Transfers }` switches timeout fallback to
///   fail-closed (`VetoTransfers`) while leaving the query open for the user's decision.
/// - Ordinary timeout without pending transfers fails open (`Allow`) so a crashed renderer
///   cannot strand the user.
/// - Settlement is strictly idempotent (late replies/timeouts after settlement are ignored).
#[derive(Debug, Clone)]
pub struct DirtyEditorGuardQuery {
    request_id: Uuid,
    expected_sender_id: u64,
    transfers_pending: bool,
    settled: Option<DirtyEditorGuardOutcome>,
}

impl DirtyEditorGuardQuery {
    pub fn start(expected_sender_id: u64) -> Self {
        Self {
            request_id: Uuid::new_v4(),
            expected_sender_id,
            transfers_pending: false,
            settled: None,
        }
    }

    pub fn request_id(&self) -> Uuid {
        self.request_id
    }

    pub fn is_settled(&self) -> bool {
        self.settled.is_some()
    }

    pub fn outcome(&self) -> Option<DirtyEditorGuardOutcome> {
        self.settled
    }

    /// Process a renderer reply. Returns `Some(outcome)` on the call that settles this query.
    pub fn on_reply(&mut self, reply: &DirtyEditorReply) -> Option<DirtyEditorGuardOutcome> {
        if self.settled.is_some() {
            return None;
        }
        if reply.sender_id != self.expected_sender_id || reply.request_id != self.request_id {
            return None;
        }
        if reply.pending
            && reply.has_dirty
            && reply.reason == Some(DirtyEditorReplyReason::Transfers)
        {
            self.transfers_pending = true;
            return None;
        }
        let outcome = if reply.has_dirty {
            if reply.reason == Some(DirtyEditorReplyReason::Transfers) {
                DirtyEditorGuardOutcome::VetoTransfers
            } else {
                DirtyEditorGuardOutcome::VetoDirtyEditors
            }
        } else {
            DirtyEditorGuardOutcome::Allow
        };
        self.settled = Some(outcome);
        Some(outcome)
    }

    /// Trigger timeout fallback: fail-closed (`VetoTransfers`) once transfers were acknowledged,
    /// fail-open (`Allow`) otherwise.
    pub fn on_timeout(&mut self) -> Option<DirtyEditorGuardOutcome> {
        if self.settled.is_some() {
            return None;
        }
        let outcome = if self.transfers_pending {
            DirtyEditorGuardOutcome::VetoTransfers
        } else {
            DirtyEditorGuardOutcome::Allow
        };
        self.settled = Some(outcome);
        Some(outcome)
    }

    /// Fail open if target window/renderer is already destroyed/crashed (`dirtyEditorGuard.cjs:43-46`).
    pub fn fail_open_destroyed(&mut self) -> Option<DirtyEditorGuardOutcome> {
        if self.settled.is_some() {
            return None;
        }
        self.settled = Some(DirtyEditorGuardOutcome::Allow);
        Some(DirtyEditorGuardOutcome::Allow)
    }
}

/// High-level close orchestration outcome for `NetcattyShell` (`11d1-124`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainCloseDecision {
    AllowClose,
    HideToTray,
    BlockAppLocked,
    PromptActiveTransfers { active_count: usize },
    PromptDetachedEditors,
    PromptDirtyEditors,
}

/// Evaluate main-window close guards in official priority order (`mainWindow.cjs:574-592,780-873`).
pub fn evaluate_main_window_close(
    is_quitting: bool,
    app_locked: bool,
    should_hide_to_tray: bool,
    active_transfers_count: usize,
    transfers_confirmed_force_close: bool,
    has_detached_editor_tabs: bool,
    has_dirty_inline_editors: bool,
) -> MainCloseDecision {
    if !is_quitting && should_hide_to_tray {
        return MainCloseDecision::HideToTray;
    }
    if !is_quitting && app_locked {
        return MainCloseDecision::BlockAppLocked;
    }
    if !is_quitting && has_detached_editor_tabs {
        return MainCloseDecision::PromptDetachedEditors;
    }
    if !is_quitting && has_dirty_inline_editors {
        return MainCloseDecision::PromptDirtyEditors;
    }
    if !is_quitting && active_transfers_count > 0 && !transfers_confirmed_force_close {
        return MainCloseDecision::PromptActiveTransfers {
            active_count: active_transfers_count,
        };
    }
    MainCloseDecision::AllowClose
}

impl super::NetcattyShell {
    pub(super) fn editor_blocks_close(&self) -> bool {
        self.editor_state.has_unsaved_prompt()
            || self.editor_state.has_unsaved_editors()
            || self.editor_state.tabs.iter().any(|tab| tab.is_saving())
            || self
                .editor_state
                .modal
                .as_ref()
                .is_some_and(|modal| modal.is_saving())
    }

    /// Build a deterministic `MultiWindowDirtyClosePlan` ordering dirty targets across
    /// detached editor windows, the main-window modal, and main-window tabs (`sftp-125`).
    pub(super) fn build_dirty_close_plan(&self) -> MultiWindowDirtyClosePlan {
        use crate::chrome::editor::EditorTabPlacement;
        let dirty_detached_tabs: Vec<String> = self
            .editor_state
            .tabs
            .iter()
            .filter(|t| t.placement == EditorTabPlacement::Window && t.is_dirty())
            .map(|t| t.id.clone())
            .collect();
        let dirty_main_modal = self
            .editor_state
            .modal
            .as_ref()
            .is_some_and(|m| m.is_dirty());
        let dirty_main_tabs: Vec<String> = self
            .editor_state
            .tabs
            .iter()
            .filter(|t| t.placement == EditorTabPlacement::Tab && t.is_dirty())
            .map(|t| t.id.clone())
            .collect();
        plan_multi_window_dirty_close(dirty_detached_tabs, dirty_main_modal, dirty_main_tabs)
    }

    /// Advance the next target in `MultiWindowDirtyClosePlan`, activating its prompt
    /// and returning `false` while user resolution or an in-flight save is pending.
    pub(super) fn prompt_next_dirty_close_target(
        &mut self,
        source: gpui_kit::AnyWindowHandle,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        let mut plan = self.build_dirty_close_plan();
        match plan.next_target() {
            Some(MultiWindowDirtyCloseTarget::DetachedTab(_)) => {
                self.close_detached_editors_for_source(source, cx)
            }
            Some(MultiWindowDirtyCloseTarget::MainModal) => {
                self.editor_state.request_close_modal();
                self.flush_editor_actions(cx);
                cx.notify();
                false
            }
            Some(MultiWindowDirtyCloseTarget::MainTab(id)) => {
                self.editor_state.active_tab_id = Some(id.clone());
                self.set_active_tab_id(format!("{}{id}", super::EDITOR_TAB_ID_PREFIX));
                self.editor_state.request_close_tab(&id);
                self.flush_editor_actions(cx);
                cx.notify();
                false
            }
            None => {
                if self.editor_state.check_dirty_editors_for_quit(netcatty_ui::i18n::Messages::current(cx)) {
                    self.flush_editor_actions(cx);
                    cx.notify();
                }
                !self.editor_blocks_close()
            }
        }
    }

    /// Resolve detached tabs first. A synchronous close can leave a dirty
    /// inline document, so evaluate the remaining guards again afterwards.
    pub(super) fn allow_content_close(
        &mut self,
        source: gpui_kit::AnyWindowHandle,
        cx: &mut gpui_kit::Context<Self>,
    ) -> bool {
        loop {
            if self.transfers_confirmed_force_close && !self.transfer_close_is_current() {
                self.cancel_transfer_close(cx);
                return false;
            }
            match evaluate_main_window_close(
                self.is_quitting,
                self.app_locked,
                false,
                self.sftp_state.active_transfers_count(),
                self.transfers_confirmed_force_close,
                self.editor_state.has_detached_tabs(),
                self.editor_blocks_close(),
            ) {
                MainCloseDecision::AllowClose => return true,
                MainCloseDecision::BlockAppLocked | MainCloseDecision::HideToTray => return false,
                MainCloseDecision::PromptDetachedEditors => {
                    if !self.close_detached_editors_for_source(source, cx) {
                        return false;
                    }
                }
                MainCloseDecision::PromptDirtyEditors => {
                    if !self.prompt_next_dirty_close_target(source, cx) {
                        return false;
                    }
                }
                MainCloseDecision::PromptActiveTransfers { .. } => {
                    self.prompt_transfer_close(cx);
                    return false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_editor_guard_roundtrip_sender_check_and_fail_open_match_official_tests() {
        let mut q = DirtyEditorGuardQuery::start(101);
        let req = q.request_id();

        // Wrong sender is ignored
        assert_eq!(
            q.on_reply(&DirtyEditorReply {
                sender_id: 999,
                request_id: req,
                has_dirty: true,
                pending: false,
                reason: Some(DirtyEditorReplyReason::DirtyEditors),
            }),
            None
        );
        assert!(!q.is_settled());

        // Stale/wrong requestId is ignored
        assert_eq!(
            q.on_reply(&DirtyEditorReply {
                sender_id: 101,
                request_id: Uuid::new_v4(),
                has_dirty: false,
                pending: false,
                reason: None,
            }),
            None
        );
        assert!(!q.is_settled());

        // Matching dirty reply settles once and ignores subsequent timeout
        assert_eq!(
            q.on_reply(&DirtyEditorReply {
                sender_id: 101,
                request_id: req,
                has_dirty: true,
                pending: false,
                reason: Some(DirtyEditorReplyReason::DirtyEditors),
            }),
            Some(DirtyEditorGuardOutcome::VetoDirtyEditors)
        );
        assert_eq!(q.on_timeout(), None);

        // Ordinary timeout without pending transfers fails open
        let mut q2 = DirtyEditorGuardQuery::start(102);
        assert_eq!(q2.on_timeout(), Some(DirtyEditorGuardOutcome::Allow));
        assert!(!q2.outcome().unwrap().blocks_close());
    }

    #[test]
    fn unfinished_transfers_fail_closed_protocol_matches_official_tests() {
        let mut q = DirtyEditorGuardQuery::start(201);
        let req = q.request_id();

        // Pending transfers ack keeps query open but flips timeout fallback to VetoTransfers
        assert_eq!(
            q.on_reply(&DirtyEditorReply {
                sender_id: 201,
                request_id: req,
                has_dirty: true,
                pending: true,
                reason: Some(DirtyEditorReplyReason::Transfers),
            }),
            None
        );
        assert!(!q.is_settled());
        assert_eq!(q.on_timeout(), Some(DirtyEditorGuardOutcome::VetoTransfers));
        assert!(q.outcome().unwrap().blocks_close());

        // Explicit user confirmation ("Quit anyway") resolves Allow even after pending ack
        let mut q2 = DirtyEditorGuardQuery::start(202);
        let req2 = q2.request_id();
        assert_eq!(
            q2.on_reply(&DirtyEditorReply {
                sender_id: 202,
                request_id: req2,
                has_dirty: true,
                pending: true,
                reason: Some(DirtyEditorReplyReason::Transfers),
            }),
            None
        );
        assert_eq!(
            q2.on_reply(&DirtyEditorReply {
                sender_id: 202,
                request_id: req2,
                has_dirty: false,
                pending: false,
                reason: None,
            }),
            Some(DirtyEditorGuardOutcome::Allow)
        );
    }

    #[test]
    fn main_window_close_orchestration_priority_matches_official_tests() {
        assert_eq!(
            evaluate_main_window_close(false, false, true, 2, false, true, true),
            MainCloseDecision::HideToTray
        );
        assert_eq!(
            evaluate_main_window_close(false, true, false, 0, false, false, false),
            MainCloseDecision::BlockAppLocked
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 3, false, true, true),
            MainCloseDecision::PromptDetachedEditors
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 3, false, false, true),
            MainCloseDecision::PromptDirtyEditors
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 3, false, false, false),
            MainCloseDecision::PromptActiveTransfers { active_count: 3 }
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 3, true, true, true),
            MainCloseDecision::PromptDetachedEditors
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 0, false, false, true),
            MainCloseDecision::PromptDirtyEditors
        );
        assert_eq!(
            evaluate_main_window_close(false, false, false, 0, false, false, false),
            MainCloseDecision::AllowClose
        );
        // is_quitting bypasses prompts
        assert_eq!(
            evaluate_main_window_close(true, true, true, 2, false, true, true),
            MainCloseDecision::AllowClose
        );
    }

    #[::core::prelude::v1::test]
    fn multi_window_dirty_close_plan_orders_detached_then_modal_then_main_tabs() {
        let mut plan = plan_multi_window_dirty_close(
            vec!["det-1".into(), "det-2".into()],
            true,
            vec!["main-a".into(), "main-b".into()],
        );
        assert_eq!(plan.len(), 5);
        assert_eq!(plan.next_target(), Some(MultiWindowDirtyCloseTarget::DetachedTab("det-1".into())));
        assert_eq!(plan.next_target(), Some(MultiWindowDirtyCloseTarget::DetachedTab("det-2".into())));
        assert_eq!(plan.next_target(), Some(MultiWindowDirtyCloseTarget::MainModal));
        assert_eq!(plan.next_target(), Some(MultiWindowDirtyCloseTarget::MainTab("main-a".into())));
        // Cancelling mid-batch preserves remaining targets cleanly.
        plan.cancel();
        assert!(plan.is_cancelled());
        assert_eq!(plan.remaining(), 1);
    }
}

/// Deterministic target sequence for simultaneous dirty-editor close across
/// detached windows, main-window modal, and main-window tabs (`sftp-125`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiWindowDirtyCloseTarget {
    DetachedTab(String),
    MainModal,
    MainTab(String),
}

#[derive(Debug, Clone, Default)]
pub struct MultiWindowDirtyClosePlan {
    queue: std::collections::VecDeque<MultiWindowDirtyCloseTarget>,
    cancelled: bool,
}

impl MultiWindowDirtyClosePlan {
    pub fn next_target(&mut self) -> Option<MultiWindowDirtyCloseTarget> {
        if self.cancelled {
            return None;
        }
        self.queue.pop_front()
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn remaining(&self) -> usize {
        self.queue.len()
    }
}

pub fn plan_multi_window_dirty_close(
    dirty_detached_tabs: Vec<String>,
    dirty_main_modal: bool,
    dirty_main_tabs: Vec<String>,
) -> MultiWindowDirtyClosePlan {
    let mut queue = std::collections::VecDeque::new();
    for id in dirty_detached_tabs {
        queue.push_back(MultiWindowDirtyCloseTarget::DetachedTab(id));
    }
    if dirty_main_modal {
        queue.push_back(MultiWindowDirtyCloseTarget::MainModal);
    }
    for id in dirty_main_tabs {
        queue.push_back(MultiWindowDirtyCloseTarget::MainTab(id));
    }
    MultiWindowDirtyClosePlan {
        queue,
        cancelled: false,
    }
}
