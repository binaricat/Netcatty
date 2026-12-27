//! Centralized per-chat AI turn lifecycle coordinator (`06c-012`, `06c-016`, `06e-023`, `06e-139`, `10g-077`, `10g-078`).
//! Owns `TurnLifecycleRegistry` (`AGENT_TURN_BUSY`), per-turn settlement handles
//! (`wait_for_active_turn` / `stop_session_before_replacement`), `TraceStore`, and
//! live `SessionStateStore` updates & compaction reinjection across Catty and External SDK turns.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use netcatty_catty_core::harness_state::{
    is_shell_readiness_unknown_str, is_tool_result_error_str, SessionStateStore,
    SessionWorkingState, TraceEvent, TraceEventKind, TraceStore, TurnLifecycleRegistry,
    AGENT_TURN_BUSY,
};
use netcatty_domain::agent_activity::{ActivityDetail, ActivityStatus};
use netcatty_transport::types::{AiStreamChunk, AiTurnRequest};

use super::{AiMessageRole, LiveChatMessage};
use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::sync::watch;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// RAII guard guaranteeing single-settlement cleanup even on cancellation or panic.
pub(super) struct TurnSettlementGuard {
    coordinator: Arc<Mutex<TurnCoordinator>>,
    chat_session_id: String,
    turn_id: String,
    settled_tx: Option<watch::Sender<bool>>,
    ok: bool,
}

impl std::fmt::Debug for TurnSettlementGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurnSettlementGuard")
            .field("chat_session_id", &self.chat_session_id)
            .field("turn_id", &self.turn_id)
            .field("ok", &self.ok)
            .finish()
    }
}

impl TurnSettlementGuard {
    pub(super) fn mark_ok(&mut self) {
        self.ok = true;
    }

    pub(super) fn turn_id(&self) -> &str {
        &self.turn_id
    }
}

impl Drop for TurnSettlementGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.settled_tx.take() {
            let _ = tx.send(true);
        }
        let mut guard = self.coordinator.lock();
        if guard.turns.finish_turn(&self.chat_session_id, &self.turn_id) {
            guard.settlements.remove(&self.chat_session_id);
            guard.tool_call_meta.remove(&self.chat_session_id);
            guard.traces.push(
                &self.chat_session_id,
                TraceEvent {
                    timestamp_ms: now_ms(),
                    turn_id: self.turn_id.clone(),
                    kind: TraceEventKind::TurnEnd,
                    payload: json!({"ok": self.ok}),
                },
            );
        }
    }
}

#[derive(Default)]
pub(super) struct TurnCoordinator {
    turns: TurnLifecycleRegistry,
    traces: TraceStore,
    session_state: SessionStateStore,
    tool_call_meta: HashMap<String, HashMap<String, (String, Value)>>,
    settlements: HashMap<String, watch::Receiver<bool>>,
}

impl TurnCoordinator {
    pub(super) fn begin_turn(
        this: &Arc<Mutex<Self>>,
        chat_session_id: &str,
        turn_id: String,
    ) -> Result<TurnSettlementGuard, &'static str> {
        let mut guard = this.lock();
        guard.turns.begin_turn(chat_session_id, &turn_id)?;
        let (tx, rx) = watch::channel(false);
        guard.settlements.insert(chat_session_id.to_owned(), rx);
        guard.tool_call_meta.remove(chat_session_id);
        guard.traces.push(
            chat_session_id,
            TraceEvent {
                timestamp_ms: now_ms(),
                turn_id: turn_id.clone(),
                kind: TraceEventKind::TurnStart,
                payload: json!({}),
            },
        );
        Ok(TurnSettlementGuard {
            coordinator: Arc::clone(this),
            chat_session_id: chat_session_id.to_owned(),
            turn_id,
            settled_tx: Some(tx),
            ok: false,
        })
    }

    pub(super) fn record_user_goal(&mut self, chat_session_id: &str, goal: &str) {
        self.session_state
            .merge_from_user_goal(chat_session_id, goal);
    }

    pub(super) fn record_retained_user_task(&mut self, chat_session_id: &str, task: &str) {
        self.session_state.merge_from_retained_user_task(chat_session_id, task);
    }

    pub(super) fn reconcile_rejected_task(&mut self, chat_session_id: &str, messages: &[LiveChatMessage]) {
        let task = AiTurnRequest::retained_user_task(messages.iter()
            .filter(|m| m.role == AiMessageRole::User && !m.catty_input_rejected)
            .map(|m| m.content.as_str()));
        if let Some(task) = task {
            self.session_state.merge_from_retained_user_task(chat_session_id, &task);
        } else {
            self.session_state.clear_user_goal(chat_session_id);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn session_state(&self, chat_session_id: &str) -> Option<&SessionWorkingState> {
        self.session_state.get(chat_session_id)
    }

    pub(super) fn is_busy(&self, chat_session_id: &str) -> bool {
        self.turns.is_busy(chat_session_id)
    }

    pub(super) fn settlement_receiver(&self, chat_session_id: &str) -> Option<watch::Receiver<bool>> {
        self.settlements.get(chat_session_id).cloned()
    }

    pub(super) fn observe_chunk(&mut self, chat_session_id: &str, chunk: &AiStreamChunk) {
        let turn_id = self
            .turns
            .active_turn_id(chat_session_id)
            .unwrap_or("unknown")
            .to_owned();
        let (kind, payload) = match chunk {
            AiStreamChunk::TurnStart { turn_id: id } => (TraceEventKind::TurnStart, json!({"turnId": id})),
            AiStreamChunk::ModelCallStart { step } => (TraceEventKind::ModelCallStart, json!({"step": step})),
            AiStreamChunk::StepEnd {
                step,
                input_tokens,
                output_tokens,
            } => (
                TraceEventKind::StepEnd,
                json!({"step": step, "inputTokens": input_tokens, "outputTokens": output_tokens}),
            ),
            AiStreamChunk::TextDelta(delta) => {
                if !delta.is_empty() {
                    self.session_state
                        .merge_from_assistant_content(chat_session_id, delta);
                }
                return;
            }
            AiStreamChunk::ToolCall {
                id,
                name,
                arguments_json,
            } => {
                let parsed = serde_json::from_str::<Value>(arguments_json).unwrap_or(Value::Null);
                self.tool_call_meta
                    .entry(chat_session_id.to_owned())
                    .or_default()
                    .insert(id.clone(), (name.clone(), parsed));
                (TraceEventKind::ToolStart, json!({"id": id, "name": name}))
            }
            AiStreamChunk::ToolResult {
                tool_call_id,
                output,
                is_error,
            } => {
                let readiness_unknown = is_shell_readiness_unknown_str(output);
                let effective_error =
                    !readiness_unknown && (*is_error || is_tool_result_error_str(output));
                let meta = self
                    .tool_call_meta
                    .get(chat_session_id)
                    .and_then(|map| map.get(tool_call_id))
                    .cloned();
                if let Some((tool_name, args)) = meta {
                    self.session_state.update_from_tool_result(
                        chat_session_id,
                        &tool_name,
                        Some(&args),
                        output,
                        effective_error,
                    );
                } else if !effective_error {
                    if let Ok(parsed) = serde_json::from_str::<Value>(output) {
                        if let Some(cmd) = parsed["command"].as_str().filter(|s| !s.is_empty()) {
                            let exit = parsed["exitCode"]
                                .as_i64()
                                .map(|c| format!(" (exit {c})"))
                                .unwrap_or_default();
                            self.session_state
                                .record_completed_command(chat_session_id, format!("{cmd}{exit}"));
                        }
                    }
                }
                if !effective_error {
                    if let Some(handle_start) = output.find("tool-output-") {
                        let rest = &output[handle_start..];
                        let end = rest
                            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                            .unwrap_or(rest.len());
                        if end > "tool-output-".len() {
                            self.session_state
                                .record_saved_handle(chat_session_id, &rest[..end]);
                        }
                    }
                }
                (
                    TraceEventKind::ToolEnd,
                    json!({"id": tool_call_id, "isError": effective_error}),
                )
            }
            AiStreamChunk::Activity(activity) => {
                match &activity.detail {
                    ActivityDetail::FileChange {
                        status: ActivityStatus::Completed,
                        changes,
                    } => {
                        let paths: Vec<String> =
                            changes.iter().map(|c| c.path.clone()).collect();
                        self.session_state
                            .merge_file_changes(chat_session_id, &paths);
                    }
                    ActivityDetail::PlanUpdate { items, .. } => {
                        let plan: Vec<(String, bool)> = items
                            .iter()
                            .map(|item| (item.text.clone(), item.completed))
                            .collect();
                        self.session_state.merge_plan(chat_session_id, &plan);
                    }
                    ActivityDetail::Warning { message, .. } => {
                        self.traces.push(
                            chat_session_id,
                            TraceEvent {
                                timestamp_ms: now_ms(),
                                turn_id,
                                kind: TraceEventKind::Warning,
                                payload: json!({"activityId": activity.id, "message": message}),
                            },
                        );
                    }
                    _ => {}
                }
                return;
            }
            AiStreamChunk::CompactionStatus(Some(key)) => {
                (TraceEventKind::Compaction, json!({"status": key}))
            }
            AiStreamChunk::Usage {
                turn,
                step_input_tokens,
            } => (
                TraceEventKind::Usage,
                json!({"stepInputTokens": step_input_tokens, "totalTokens": turn.total()}),
            ),
            AiStreamChunk::Performance { duration_ms, steps } => (
                TraceEventKind::Performance,
                json!({"durationMs": duration_ms, "steps": steps}),
            ),
            AiStreamChunk::MessageError(msg) => (TraceEventKind::Warning, json!({"message": msg})),
            AiStreamChunk::Error(msg) => (TraceEventKind::Warning, json!({"error": msg})),
            AiStreamChunk::TurnEnd { turn_id: id, ok } => {
                (TraceEventKind::TurnEnd, json!({"turnId": id, "ok": ok}))
            }
            _ => return,
        };
        self.traces.push(
            chat_session_id,
            TraceEvent {
                timestamp_ms: now_ms(),
                turn_id,
                kind,
                payload,
            },
        );
    }

    pub(super) fn reinjection_block(&self, chat_session_id: &str, include_goal: bool) -> Option<String> {
        self.session_state.format_reinjection_block(chat_session_id, include_goal)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn trace_events(&self, chat_session_id: &str) -> Vec<TraceEvent> {
        self.traces.events(chat_session_id)
    }

    pub(super) fn clear_session(&mut self, chat_session_id: &str) {
        self.traces.clear_session(chat_session_id);
        self.session_state.clear_session(chat_session_id);
        self.tool_call_meta.remove(chat_session_id);
    }
}

/// Await active turn settlement for `chat_session_id` up to `timeout` (`06c-016`, `10g-077`).
pub(super) async fn wait_for_active_turn(
    coordinator: &Arc<Mutex<TurnCoordinator>>,
    chat_session_id: &str,
    timeout: Duration,
) -> bool {
    let Some(mut rx) = coordinator.lock().settlement_receiver(chat_session_id) else {
        return true;
    };
    if *rx.borrow() {
        return true;
    }
    tokio::time::timeout(timeout, async {
        rx.wait_for(|settled| *settled).await.is_ok()
    })
    .await
    .unwrap_or(false)
}

/// Stop an active or background AI chat session and await its turn settlement
/// before deleting, forking, or replacing it (`10g-077`, `06c-016`).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) async fn stop_session_before_replacement(
    runtime: &Arc<Mutex<super::LiveAiPanelRuntime>>,
    chat_session_id: &str,
    timeout: Duration,
) -> bool {
    let coordinator = {
        let mut rt = runtime.lock();
        if rt.active_session_id.as_deref() == Some(chat_session_id) {
            rt.stop_active_stream();
        } else if let Some(reply) = rt.background_replies.get_mut(chat_session_id) {
            reply.stop();
        }
        Arc::clone(&rt.coordinator)
    };
    wait_for_active_turn(&coordinator, chat_session_id, timeout).await
}

pub(super) fn busy_error_code() -> &'static str {
    AGENT_TURN_BUSY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn coordinator_enforces_agent_turn_busy_and_records_traces_and_session_state() {
        let coord = Arc::new(Mutex::new(TurnCoordinator::default()));
        let mut guard = TurnCoordinator::begin_turn(&coord, "chat-1", "t1".into()).unwrap();
        assert_eq!(
            TurnCoordinator::begin_turn(&coord, "chat-1", "t2".into()).err(),
            Some(busy_error_code())
        );
        {
            let mut locked = coord.lock();
            locked.observe_chunk("chat-1", &AiStreamChunk::ModelCallStart { step: 0 });
            locked.observe_chunk(
                "chat-1",
                &AiStreamChunk::ToolResult {
                    tool_call_id: "c1".into(),
                    output: r#"{"ok":true,"command":"uptime","exitCode":0,"note":"tool-output-abc123"}"#.into(),
                    is_error: false,
                },
            );
            locked.observe_chunk(
                "chat-1",
                &AiStreamChunk::Performance {
                    duration_ms: 42,
                    steps: 1,
                },
            );
        }
        guard.mark_ok();
        drop(guard);

        let locked = coord.lock();
        assert!(!locked.is_busy("chat-1"));
        let events = locked.trace_events("chat-1");
        assert!(events.iter().any(|e| e.kind == TraceEventKind::TurnStart));
        assert!(events.iter().any(|e| e.kind == TraceEventKind::ModelCallStart));
        assert!(events.iter().any(|e| e.kind == TraceEventKind::ToolEnd));
        assert!(events.iter().any(|e| e.kind == TraceEventKind::Performance));
        assert!(events.iter().any(|e| e.kind == TraceEventKind::TurnEnd));
        let block = locked.reinjection_block("chat-1", true).unwrap();
        assert!(block.contains("uptime (exit 0)"));
        assert!(block.contains("tool-output-abc123"));
    }

    #[::core::prelude::v1::test]
    fn coordinator_populates_live_session_state_across_goals_tools_files_and_readiness_unknown() {
        use netcatty_domain::agent_activity::{
            ActivityDetail, ActivityStatus, AgentActivity, FileChange, FileChangeKind, PlanItem,
        };
        let coord = Arc::new(Mutex::new(TurnCoordinator::default()));
        let mut guard = TurnCoordinator::begin_turn(&coord, "chat-live", "t-live".into()).unwrap();
        {
            let mut locked = coord.lock();
            locked.record_user_goal("chat-live", "Check disk usage and rotate logs");
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::TextDelta(
                    "We decided to inspect /var/log before rotating archives.".into(),
                ),
            );
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::ToolCall {
                    id: "tc-1".into(),
                    name: "terminal_execute".into(),
                    arguments_json: r#"{"sessionId":"s-prod","command":"df -h"}"#.into(),
                },
            );
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::ToolResult {
                    tool_call_id: "tc-1".into(),
                    output: r#"{"ok":true,"stdout":"50% /","exitCode":0}"#.into(),
                    is_error: false,
                },
            );
            // SHELL_READINESS_UNKNOWN must NOT become a session blocker
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::ToolCall {
                    id: "tc-2".into(),
                    name: "terminal_execute".into(),
                    arguments_json: r#"{"sessionId":"s-prod","command":"ls /var/log"}"#.into(),
                },
            );
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::ToolResult {
                    tool_call_id: "tc-2".into(),
                    output: r#"{"ok":false,"code":"SHELL_READINESS_UNKNOWN","error":"prompt unrecognized"}"#.into(),
                    is_error: true,
                },
            );
            // Completed FileChange & PlanUpdate populate live session state immediately
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::Activity(AgentActivity {
                    id: "fc-1".into(),
                    detail: ActivityDetail::FileChange {
                        status: ActivityStatus::Completed,
                        changes: vec![FileChange {
                            path: "/etc/logrotate.d/app".into(),
                            kind: FileChangeKind::Update,
                        }],
                    },
                }),
            );
            locked.observe_chunk(
                "chat-live",
                &AiStreamChunk::Activity(AgentActivity {
                    id: "plan-1".into(),
                    detail: ActivityDetail::PlanUpdate {
                        status: ActivityStatus::Running,
                        items: vec![
                            PlanItem {
                                text: "Check disk usage".into(),
                                completed: true,
                            },
                            PlanItem {
                                text: "Rotate logs".into(),
                                completed: false,
                            },
                        ],
                    },
                }),
            );
        }
        // Verify live state BEFORE compaction / turn end
        {
            let locked = coord.lock();
            let st = locked.session_state("chat-live").expect("live session state");
            assert_eq!(
                st.user_goal.as_deref(),
                Some("Check disk usage and rotate logs")
            );
            assert!(st.blockers.is_empty());
            assert_eq!(st.edited_files, vec!["/etc/logrotate.d/app"]);
            assert_eq!(st.plan_items.len(), 2);
            assert_eq!(
                st.active_hosts
                    .get("s-prod")
                    .and_then(|h| h.last_command.as_deref()),
                Some("ls /var/log")
            );
            let block = locked.reinjection_block("chat-live", true).unwrap();
            assert!(block.contains("User goal: Check disk usage and rotate logs"));
            assert!(block.contains("Edited files: /etc/logrotate.d/app"));
            assert!(block.contains("df -h (exit 0)"));
            assert!(!block.contains("Open blockers:"));
        }
        guard.mark_ok();
        drop(guard);
    }

    #[::core::prelude::v1::test]
    fn stop_session_before_replacement_awaits_active_turn_settlement() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let panel = Arc::new(Mutex::new(super::super::LiveAiPanelRuntime::default()));
            let cancel = tokio_util::sync::CancellationToken::new();
            let guard = {
                let mut locked = panel.lock();
                locked.active_session_id = Some("chat-race".into());
                locked.reply.cancel = Some(cancel.clone());
                TurnCoordinator::begin_turn(&locked.coordinator, "chat-race", "t-race".into())
                    .unwrap()
            };

            let worker_cancel = cancel.clone();
            tokio::spawn(async move {
                let _guard = guard;
                worker_cancel.cancelled().await;
                tokio::time::sleep(Duration::from_millis(20)).await;
            });

            let settled =
                stop_session_before_replacement(&panel, "chat-race", Duration::from_secs(2)).await;
            assert!(settled, "stop_session_before_replacement must await active turn settlement");
            assert!(!panel.lock().coordinator.lock().is_busy("chat-race"));
        });
    }

    #[::core::prelude::v1::test]
    fn reply_upserts_live_agent_activities_without_duplicates() {
        use netcatty_domain::agent_activity::{
            ActivityDetail, ActivityStatus, AgentActivity, FileChange, FileChangeKind, PlanItem,
        };
        let mut rt = super::super::LiveAiPanelRuntime::default();
        let agent = crate::chrome::side_panel::state::AiAgentKind::Catty;
        rt.reply.messages.push(super::super::LiveChatMessage::new(
            crate::chrome::side_panel::state::AiMessageRole::Assistant,
            "m1".into(),
            String::new(),
        ));
        assert!(rt.sync_active_session_snapshot(agent));
        let chat_id = rt.active_session_id.clone().unwrap();
        rt.apply_reply_chunk(
            &chat_id,
            "m1",
            AiStreamChunk::Activity(AgentActivity {
                id: "fc-1".into(),
                detail: ActivityDetail::FileChange {
                    status: ActivityStatus::Running,
                    changes: vec![FileChange {
                        path: "app.rs".into(),
                        kind: FileChangeKind::Update,
                    }],
                },
            }),
            agent,
        );
        rt.apply_reply_chunk(
            &chat_id,
            "m1",
            AiStreamChunk::Activity(AgentActivity {
                id: "fc-1".into(),
                detail: ActivityDetail::FileChange {
                    status: ActivityStatus::Completed,
                    changes: vec![FileChange {
                        path: "app.rs".into(),
                        kind: FileChangeKind::Update,
                    }],
                },
            }),
            agent,
        );
        rt.apply_reply_chunk(
            &chat_id,
            "m1",
            AiStreamChunk::Activity(AgentActivity {
                id: "plan-1".into(),
                detail: ActivityDetail::PlanUpdate {
                    status: ActivityStatus::Completed,
                    items: vec![PlanItem {
                        text: "Verify build".into(),
                        completed: true,
                    }],
                },
            }),
            agent,
        );
        let msg = &rt.reply.messages[0];
        assert_eq!(msg.activities.len(), 2, "fc-1 must upsert in place");
        assert!(matches!(
            msg.activities[0].detail,
            ActivityDetail::FileChange {
                status: ActivityStatus::Completed,
                ..
            }
        ));
        assert!(matches!(
            msg.activities[1].detail,
            ActivityDetail::PlanUpdate { .. }
        ));
    }
}
