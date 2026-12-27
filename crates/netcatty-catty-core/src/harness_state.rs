//! Pure Catty harness runtime primitives matching Electron `infrastructure/ai/harness/`:
//! - `TurnLifecycleRegistry` (`AGENT_TURN_BUSY` single-active-turn guard)
//! - `TraceStore` (bounded per-session structured event ring)
//! - `SessionStateStore` (live + compaction-surviving structured session state & reinjection)
//! - `SHELL_READINESS_UNKNOWN_CODE` & `is_tool_result_error_*` structured result classification

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::{json, Value};

pub const AGENT_TURN_BUSY: &str = "AGENT_TURN_BUSY";
pub const DEFAULT_TRACE_CAPACITY: usize = 500;

/// Non-terminal readiness verdict surfaced by `terminal_execute` / `terminal_start`
/// (`infrastructure/ai/aiChatStreamingSupport.ts:107`).
pub const SHELL_READINESS_UNKNOWN_CODE: &str = "SHELL_READINESS_UNKNOWN";

const MAX_DECISIONS: usize = 15;
const MAX_BLOCKERS: usize = 10;
const MAX_EDITED_FILES: usize = 50;
const MAX_PLAN_ITEMS: usize = 30;
const MAX_STATE_COMMANDS: usize = 24;
const MAX_STATE_HANDLES: usize = 32;
const DEFAULT_MAX_SESSIONS: usize = 64;

/// Detect tool results representing errors/denials (`{ error: "..." }` or `{ ok: false }`)
/// while explicitly NOT flagging `SHELL_READINESS_UNKNOWN` as a terminal error (`06e-023`).
pub fn is_tool_result_error_value(output: &Value) -> bool {
    let Some(obj) = output.as_object() else {
        if let Some(raw) = output.as_str() {
            return is_tool_result_error_str(raw);
        }
        return false;
    };
    if obj.get("code").and_then(Value::as_str) == Some(SHELL_READINESS_UNKNOWN_CODE) {
        return false;
    }
    if obj.get("error").is_some_and(Value::is_string) {
        return true;
    }
    obj.get("ok").and_then(Value::as_bool) == Some(false)
}

/// Detect tool results encoded as JSON strings (`{ error: "..." }` or `{ ok: false }`)
/// while explicitly NOT flagging `SHELL_READINESS_UNKNOWN` as a terminal error (`06e-023`).
pub fn is_tool_result_error_str(output: &str) -> bool {
    let Ok(parsed) = serde_json::from_str::<Value>(output) else {
        return false;
    };
    let Some(obj) = parsed.as_object() else {
        return false;
    };
    if obj.get("code").and_then(Value::as_str) == Some(SHELL_READINESS_UNKNOWN_CODE) {
        return false;
    }
    if obj.get("error").is_some_and(Value::is_string) {
        return true;
    }
    obj.get("ok").and_then(Value::as_bool) == Some(false)
}

/// Returns `true` when `output` is a JSON object with `code == SHELL_READINESS_UNKNOWN`.
pub fn is_shell_readiness_unknown_str(output: &str) -> bool {
    serde_json::from_str::<Value>(output)
        .ok()
        .and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_owned))
        .as_deref()
        == Some(SHELL_READINESS_UNKNOWN_CODE)
}

/// Single-active-turn registry per chat session (`06c-008`, `06c-010`).
#[derive(Debug, Default)]
pub struct TurnLifecycleRegistry {
    active: HashMap<String, String>,
}

impl TurnLifecycleRegistry {
    pub fn begin_turn(&mut self, chat_session_id: &str, turn_id: &str) -> Result<(), &'static str> {
        if self.active.contains_key(chat_session_id) {
            return Err(AGENT_TURN_BUSY);
        }
        self.active
            .insert(chat_session_id.to_owned(), turn_id.to_owned());
        Ok(())
    }

    pub fn finish_turn(&mut self, chat_session_id: &str, turn_id: &str) -> bool {
        match self.active.get(chat_session_id) {
            Some(current) if current == turn_id => {
                self.active.remove(chat_session_id);
                true
            }
            _ => false,
        }
    }

    pub fn active_turn_id(&self, chat_session_id: &str) -> Option<&str> {
        self.active.get(chat_session_id).map(String::as_str)
    }

    pub fn is_busy(&self, chat_session_id: &str) -> bool {
        self.active.contains_key(chat_session_id)
    }
}

/// Structured trace event emitted across Catty & External SDK turns (`06c-009`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceEventKind {
    TurnStart,
    ModelCallStart,
    StepEnd,
    ToolStart,
    ToolEnd,
    Compaction,
    Warning,
    Usage,
    Performance,
    TurnEnd,
}

impl TraceEventKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurnStart => "turn_start",
            Self::ModelCallStart => "model_call_start",
            Self::StepEnd => "step_end",
            Self::ToolStart => "tool_start",
            Self::ToolEnd => "tool_end",
            Self::Compaction => "compaction",
            Self::Warning => "warning",
            Self::Usage => "usage",
            Self::Performance => "performance",
            Self::TurnEnd => "turn_end",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    pub timestamp_ms: i64,
    pub turn_id: String,
    pub kind: TraceEventKind,
    pub payload: Value,
}

impl TraceEvent {
    pub fn to_json(&self) -> Value {
        json!({
            "timestampMs": self.timestamp_ms,
            "turnId": self.turn_id,
            "kind": self.kind.as_str(),
            "payload": self.payload,
        })
    }
}

/// Bounded per-chat event trace log (`traceStore.ts`).
#[derive(Debug)]
pub struct TraceStore {
    capacity: usize,
    sessions: HashMap<String, VecDeque<TraceEvent>>,
}

impl Default for TraceStore {
    fn default() -> Self {
        Self::new(DEFAULT_TRACE_CAPACITY)
    }
}

impl TraceStore {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            sessions: HashMap::new(),
        }
    }

    pub fn push(&mut self, chat_session_id: &str, event: TraceEvent) {
        let ring = self
            .sessions
            .entry(chat_session_id.to_owned())
            .or_default();
        if ring.len() >= self.capacity {
            ring.pop_front();
        }
        ring.push_back(event);
    }

    pub fn events(&self, chat_session_id: &str) -> Vec<TraceEvent> {
        self.sessions
            .get(chat_session_id)
            .map(|r| r.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_session(&mut self, chat_session_id: &str) {
        self.sessions.remove(chat_session_id);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveHostState {
    pub hostname: Option<String>,
    pub last_command: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveTerminalJobState {
    pub session_id: Option<String>,
    pub command: Option<String>,
    pub status: String,
    pub next_offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalReadCursorState {
    pub range: String,
    pub start_line: Option<i64>,
    pub end_line: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPlanItem {
    pub text: String,
    pub completed: bool,
}

/// Live & compaction-surviving structured session state (`sessionState.ts`, `06c-012`, `06c-108`, `06c-112`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionWorkingState {
    pub user_goal: Option<String>,
    pub decisions: Vec<String>,
    pub active_hosts: BTreeMap<String, ActiveHostState>,
    pub active_jobs: BTreeMap<String, ActiveTerminalJobState>,
    pub terminal_read_cursors: BTreeMap<String, TerminalReadCursorState>,
    pub edited_files: Vec<String>,
    pub plan_items: Vec<SessionPlanItem>,
    pub blockers: Vec<String>,
    pub completed_commands: Vec<String>,
    pub saved_handles: Vec<String>,
    pub notes: Vec<String>,
}

impl SessionWorkingState {
    pub fn is_empty(&self) -> bool {
        self.user_goal.is_none()
            && self.decisions.is_empty()
            && self.active_hosts.is_empty()
            && self.active_jobs.is_empty()
            && self.terminal_read_cursors.is_empty()
            && self.edited_files.is_empty()
            && self.plan_items.is_empty()
            && self.blockers.is_empty()
            && self.completed_commands.is_empty()
            && self.saved_handles.is_empty()
            && self.notes.is_empty()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn push_unique_capped(list: &mut Vec<String>, value: &str, cap: usize) {
    let trimmed = value.trim();
    if trimmed.is_empty() || list.iter().any(|existing| existing == trimmed) {
        return;
    }
    list.push(trimmed.to_owned());
    if list.len() > cap {
        let drop_n = list.len() - cap;
        list.drain(..drop_n);
    }
}

fn extract_decision_after_phrase(content: &str, phrase: &str) -> Option<String> {
    let lower = content.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find(phrase) {
        let idx = search_from + rel;
        let before_ok = idx == 0
            || !lower[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let after_start = idx + phrase.len();
        let after_ok = lower[after_start..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        if before_ok && after_ok {
            let rest = content[after_start..].trim_start_matches(|c: char| c == ':' || c.is_whitespace());
            let line = rest.lines().next().unwrap_or("").trim();
            let candidate = truncate_chars(line, 200);
            if candidate.chars().count() >= 10 {
                return Some(candidate);
            }
        }
        search_from = after_start;
    }
    None
}

fn terminal_job_definitely_gone(result: Option<&Value>, result_text: &str) -> bool {
    let status = result
        .and_then(|v| v.get("status"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(
        status.as_str(),
        "completed" | "failed" | "stopped" | "exited" | "cancelled" | "canceled" | "not_found"
    ) {
        return true;
    }
    let error = result
        .and_then(|v| v.get("error"))
        .and_then(Value::as_str)
        .unwrap_or(result_text)
        .to_ascii_lowercase();
    let mentions_job = error.contains("job") || error.contains("task");
    let gone_phrase = error.contains("not found")
        || error.contains("does not exist")
        || error.contains("no longer exists")
        || error.contains("already finished")
        || error.contains("already completed")
        || error.contains("already exited")
        || error.contains("already stopped")
        || error.contains("unknown job")
        || error.contains("unknown task")
        || error.contains("no such job")
        || error.contains("no such task");
    mentions_job && gone_phrase
}

#[derive(Debug)]
pub struct SessionStateStore {
    max_sessions: usize,
    order: VecDeque<String>,
    states: HashMap<String, SessionWorkingState>,
}

impl Default for SessionStateStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_SESSIONS)
    }
}

impl SessionStateStore {
    pub fn new(max_sessions: usize) -> Self {
        Self {
            max_sessions: max_sessions.max(1),
            order: VecDeque::new(),
            states: HashMap::new(),
        }
    }

    fn touch_and_entry(&mut self, chat_session_id: &str) -> &mut SessionWorkingState {
        if let Some(pos) = self.order.iter().position(|k| k == chat_session_id) {
            self.order.remove(pos);
        }
        self.order.push_back(chat_session_id.to_owned());
        while self.order.len() > self.max_sessions {
            if let Some(oldest) = self.order.pop_front() {
                self.states.remove(&oldest);
            }
        }
        self.states.entry(chat_session_id.to_owned()).or_default()
    }

    pub fn merge_from_user_goal(&mut self, chat_session_id: &str, goal: &str) {
        let trimmed = goal.trim();
        if trimmed.is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        state.user_goal = Some(truncate_chars(trimmed, 500));
    }

    /// Catty supplies a redacted, pre-bounded chronological task excerpt.
    /// Do not truncate its recent amendments at the legacy single-goal limit.
    pub fn merge_from_retained_user_task(&mut self, chat_session_id: &str, task: &str) {
        let trimmed = task.trim();
        if trimmed.is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        state.user_goal = Some(truncate_chars(trimmed, 1600));
    }

    pub fn clear_user_goal(&mut self, chat_session_id: &str) {
        if let Some(state) = self.states.get_mut(chat_session_id) { state.user_goal = None; }
    }

    pub fn merge_from_assistant_content(&mut self, chat_session_id: &str, content: &str) {
        if content.trim().is_empty() {
            return;
        }
        let mut extracted = Vec::new();
        for phrase in ["decided to", "will use", "constraint"] {
            if let Some(hit) = extract_decision_after_phrase(content, phrase) {
                extracted.push(hit);
            }
        }
        if extracted.is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        for decision in extracted {
            push_unique_capped(&mut state.decisions, &decision, MAX_DECISIONS);
        }
    }

    pub fn merge_file_changes(&mut self, chat_session_id: &str, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        for path in paths {
            push_unique_capped(&mut state.edited_files, path, MAX_EDITED_FILES);
        }
    }

    pub fn merge_plan(&mut self, chat_session_id: &str, items: &[(String, bool)]) {
        let state = self.touch_and_entry(chat_session_id);
        let start = items.len().saturating_sub(MAX_PLAN_ITEMS);
        state.plan_items = items[start..]
            .iter()
            .map(|(text, completed)| SessionPlanItem {
                text: truncate_chars(text.trim(), 300),
                completed: *completed,
            })
            .filter(|item| !item.text.is_empty())
            .collect();
    }

    /// Update live structured session state from a tool result (`sessionState.ts:149-273`, `06c-012`).
    /// Explicitly exempts `SHELL_READINESS_UNKNOWN` so unrecognized shell prompts never become blockers.
    pub fn update_from_tool_result(
        &mut self,
        chat_session_id: &str,
        tool_name: &str,
        args: Option<&Value>,
        result_text: &str,
        is_error_flag: bool,
    ) {
        let parsed = serde_json::from_str::<Value>(result_text).ok();
        let readiness_unknown = parsed
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(Value::as_str)
            == Some(SHELL_READINESS_UNKNOWN_CODE);
        let is_error = !readiness_unknown
            && (is_error_flag
                || parsed
                    .as_ref()
                    .is_some_and(is_tool_result_error_value));

        let state = self.touch_and_entry(chat_session_id);
        let name = tool_name.to_ascii_lowercase();
        let arg_str = |key: &str| {
            args.and_then(|a| a.get(key))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let res_str = |key: &str| {
            parsed
                .as_ref()
                .and_then(|v| v.get(key))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };

        if matches!(name.as_str(), "terminal_execute" | "terminal.execute") {
            let session_id = arg_str("sessionId");
            let command = arg_str("command");
            if let Some(sid) = session_id {
                let entry = state.active_hosts.entry(sid).or_default();
                if command.is_some() {
                    entry.last_command = command.clone();
                }
            }
            if !is_error {
                if let Some(cmd) = command
                    .or_else(|| res_str("command"))
                    .filter(|s| !s.trim().is_empty())
                {
                    let exit = parsed
                        .as_ref()
                        .and_then(|v| v.get("exitCode"))
                        .and_then(Value::as_i64)
                        .map(|c| format!(" (exit {c})"))
                        .unwrap_or_default();
                    let summary = format!("{cmd}{exit}");
                    if state.completed_commands.last() != Some(&summary) {
                        state.completed_commands.push(summary);
                        if state.completed_commands.len() > MAX_STATE_COMMANDS {
                            let drop_n = state.completed_commands.len() - MAX_STATE_COMMANDS;
                            state.completed_commands.drain(..drop_n);
                        }
                    }
                }
            }
        }

        if matches!(name.as_str(), "terminal_start" | "terminal.start") {
            if let Some(job_id) = res_str("jobId").filter(|_| !is_error) {
                state.active_jobs.insert(
                    job_id,
                    ActiveTerminalJobState {
                        session_id: arg_str("sessionId"),
                        command: arg_str("command"),
                        status: res_str("status").unwrap_or_else(|| "running".to_owned()),
                        next_offset: parsed
                            .as_ref()
                            .and_then(|v| v.get("nextOffset"))
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                    },
                );
            }
        }

        if matches!(name.as_str(), "terminal_poll" | "terminal.poll") {
            let job_id = arg_str("jobId").or_else(|| res_str("jobId"));
            if let Some(job_id) = job_id {
                if !is_error {
                    let status = res_str("status").unwrap_or_else(|| "running".to_owned());
                    if matches!(status.as_str(), "running" | "stopping") {
                        let prev = state.active_jobs.get(&job_id).cloned();
                        let next_offset = parsed
                            .as_ref()
                            .and_then(|v| v.get("nextOffset"))
                            .and_then(Value::as_u64)
                            .or_else(|| prev.as_ref().map(|p| p.next_offset))
                            .unwrap_or(0);
                        state.active_jobs.insert(
                            job_id,
                            ActiveTerminalJobState {
                                session_id: prev.as_ref().and_then(|p| p.session_id.clone()),
                                command: prev.as_ref().and_then(|p| p.command.clone()),
                                status,
                                next_offset,
                            },
                        );
                    } else {
                        state.active_jobs.remove(&job_id);
                    }
                } else if state.active_jobs.contains_key(&job_id) {
                    if terminal_job_definitely_gone(parsed.as_ref(), result_text) {
                        state.active_jobs.remove(&job_id);
                    } else if let Some(job) = state.active_jobs.get_mut(&job_id) {
                        job.status = "unverified".to_owned();
                    }
                }
            }
        }

        if matches!(name.as_str(), "terminal_stop" | "terminal.stop") {
            if let Some(job_id) = arg_str("jobId") {
                if let Some(job) = state.active_jobs.get_mut(&job_id) {
                    job.status = "stopping".to_owned();
                }
            }
        }

        if matches!(name.as_str(), "terminal_read_context" | "terminal.read_context") {
            let session_id = arg_str("sessionId").or_else(|| res_str("sessionId"));
            if let Some(sid) = session_id.filter(|_| !is_error) {
                let start_line = parsed
                    .as_ref()
                    .and_then(|v| v.get("startLine"))
                    .and_then(Value::as_i64)
                    .or_else(|| args.and_then(|a| a.get("startLine")).and_then(Value::as_i64));
                let end_line = parsed
                    .as_ref()
                    .and_then(|v| v.get("endLine"))
                    .and_then(Value::as_i64);
                state.terminal_read_cursors.insert(
                    sid,
                    TerminalReadCursorState {
                        range: arg_str("range").unwrap_or_else(|| "viewport".to_owned()),
                        start_line,
                        end_line,
                    },
                );
            }
        }

        if matches!(name.as_str(), "session_close" | "session.close") && !is_error {
            if let Some(sid) = arg_str("sessionId") {
                state.active_hosts.remove(&sid);
                state.terminal_read_cursors.remove(&sid);
                state
                    .active_jobs
                    .retain(|_, job| job.session_id.as_deref() != Some(sid.as_str()));
            }
        }

        if is_error {
            let preview = truncate_chars(result_text, 160)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !preview.is_empty() {
                push_unique_capped(
                    &mut state.blockers,
                    &format!("{tool_name}: {preview}"),
                    MAX_BLOCKERS,
                );
            }
        }
    }

    pub fn record_completed_command(&mut self, chat_session_id: &str, summary: impl Into<String>) {
        let summary = summary.into();
        if summary.trim().is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        if state.completed_commands.last() != Some(&summary) {
            state.completed_commands.push(summary);
            if state.completed_commands.len() > MAX_STATE_COMMANDS {
                let drop_n = state.completed_commands.len() - MAX_STATE_COMMANDS;
                state.completed_commands.drain(..drop_n);
            }
        }
    }

    pub fn record_saved_handle(&mut self, chat_session_id: &str, handle_id: impl Into<String>) {
        let handle_id = handle_id.into();
        if handle_id.trim().is_empty() {
            return;
        }
        let state = self.touch_and_entry(chat_session_id);
        if !state.saved_handles.contains(&handle_id) {
            state.saved_handles.push(handle_id);
            if state.saved_handles.len() > MAX_STATE_HANDLES {
                let drop_n = state.saved_handles.len() - MAX_STATE_HANDLES;
                state.saved_handles.drain(..drop_n);
            }
        }
    }

    pub fn get(&self, chat_session_id: &str) -> Option<&SessionWorkingState> {
        self.states.get(chat_session_id)
    }

    pub fn clear_session(&mut self, chat_session_id: &str) {
        self.states.remove(chat_session_id);
        if let Some(pos) = self.order.iter().position(|k| k == chat_session_id) {
            self.order.remove(pos);
        }
    }

    /// Format a compact reinjection notice after context compaction so the model
    /// retains user goals, decisions, hosts, jobs, read cursors, edited files,
    /// plan items, open blockers, completed commands, and archived output handles.
    pub fn format_reinjection_block(&self, chat_session_id: &str, include_goal: bool) -> Option<String> {
        let state = self.states.get(chat_session_id)?;
        if state.is_empty() {
            return None;
        }
        const HEADER: &str = "[Session State Preserved Across Compaction]\n";
        let mut out = String::from(HEADER);
        if let Some(goal) = state.user_goal.as_ref().filter(|_| include_goal) {
            out.push_str("User goal: ");
            out.push_str(goal);
            out.push('\n');
        }
        if !state.decisions.is_empty() {
            let tail = &state.decisions[state.decisions.len().saturating_sub(5)..];
            out.push_str("Decisions: ");
            out.push_str(&tail.join("; "));
            out.push('\n');
        }
        if !state.active_hosts.is_empty() {
            let hosts: Vec<String> = state
                .active_hosts
                .iter()
                .rev()
                .take(5)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|(id, host)| match &host.last_command {
                    Some(cmd) => format!("{id} (last: {cmd})"),
                    None => id.clone(),
                })
                .collect();
            out.push_str("Active hosts: ");
            out.push_str(&hosts.join(", "));
            out.push('\n');
        }
        if !state.active_jobs.is_empty() {
            let jobs: Vec<String> = state
                .active_jobs
                .iter()
                .rev()
                .take(5)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|(job_id, job)| {
                    let mut desc = format!("{job_id} (status={}, offset={}", job.status, job.next_offset);
                    if let Some(sid) = &job.session_id {
                        desc.push_str(&format!(", session={sid}"));
                    }
                    if let Some(cmd) = &job.command {
                        desc.push_str(&format!(", command={cmd}"));
                    }
                    desc.push(')');
                    desc
                })
                .collect();
            out.push_str("Remembered terminal jobs (status is unverified after compaction): ");
            out.push_str(&jobs.join("; "));
            out.push_str(". Poll the existing job from its saved offset to verify current status; do not restart its command.\n");
        }
        if !state.terminal_read_cursors.is_empty() {
            let cursors: Vec<String> = state
                .terminal_read_cursors
                .iter()
                .rev()
                .take(5)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|(id, c)| {
                    let s = c.start_line.map_or_else(|| "?".to_owned(), |n| n.to_string());
                    let e = c.end_line.map_or_else(|| "?".to_owned(), |n| n.to_string());
                    format!("{id} ({}, lines={s}-{e})", c.range)
                })
                .collect();
            out.push_str("Terminal read cursors: ");
            out.push_str(&cursors.join(", "));
            out.push('\n');
        }
        if !state.edited_files.is_empty() {
            let tail = &state.edited_files[state.edited_files.len().saturating_sub(20)..];
            out.push_str("Edited files: ");
            out.push_str(&tail.join(", "));
            out.push('\n');
        }
        if !state.plan_items.is_empty() {
            let plan: Vec<String> = state
                .plan_items
                .iter()
                .map(|item| {
                    format!(
                        "{} {}",
                        if item.completed { "[done]" } else { "[todo]" },
                        item.text
                    )
                })
                .collect();
            out.push_str("Plan: ");
            out.push_str(&plan.join("; "));
            out.push('\n');
        }
        if !state.blockers.is_empty() {
            let tail = &state.blockers[state.blockers.len().saturating_sub(3)..];
            out.push_str("Open blockers: ");
            out.push_str(&tail.join("; "));
            out.push('\n');
        }
        if !state.completed_commands.is_empty() {
            out.push_str("Completed commands (do not re-run unless needed):\n");
            for cmd in &state.completed_commands {
                out.push_str("- ");
                out.push_str(cmd);
                out.push('\n');
            }
        }
        if !state.saved_handles.is_empty() {
            out.push_str("Saved tool output handles: ");
            out.push_str(&state.saved_handles.join(", "));
            out.push('\n');
        }
        (out.len() > HEADER.len()).then_some(out)
    }
}

#[cfg(test)]
#[path = "harness_state_tests.rs"]
mod harness_state_tests;
