use super::*;
use netcatty_catty_core::{project_retained_messages, retention_cut};
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use serde_json::{Value, json};
use std::collections::HashMap;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl LiveToolCall {
    fn saved_result(&self) -> Value {
        json!({"toolCallId":self.id,"toolName":self.tool_name,"isError":self.status != AiToolCallStatus::Completed,"content":self.output.clone().unwrap_or_default()})
    }
    fn restore_result(&mut self, result: &Value) {
        self.result_tool_name = result["toolName"].as_str().map(str::to_owned);
        self.status = if result["isError"] == true {
            AiToolCallStatus::Error
        } else {
            AiToolCallStatus::Completed
        };
        self.output = result.get("content").map(|content| {
            content
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| content.to_string())
                .into()
        });
    }
}
impl LiveChatMessage {
    fn from_record(row: &Value) -> Option<Self> {
        let role = match row["role"].as_str()? {
            "user" => AiMessageRole::User,
            "assistant" => AiMessageRole::Assistant,
            "tool" => AiMessageRole::Tool,
            _ => return None,
        };
        let files = row
            .get("attachments").filter(|v| !v.is_null())
            .or_else(|| row.get("images"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(ChatFile::from_record)
            .collect();
        let usage = &row["usage"];
        let token_usage = serde_json::from_value(usage.clone()).ok();
        let activities = row["agentActivities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| serde_json::from_value(a.clone()).ok())
            .collect();
        let tool_calls = row["toolCalls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|call| {
                let id = call["id"].as_str()?;
                let mut restored = LiveToolCall {
                    display_owner: None,
                    result_in_separate_row: false,
                    id: id.to_owned(),
                    tool_name: call["name"].as_str()?.to_owned(),
                    result_tool_name: None,
                    command: call
                        .get("arguments")
                        .map(Value::to_string)
                        .unwrap_or_default(),
                    frozen_review_command: None,
                    output: None,
                    status: AiToolCallStatus::Cancelled,
                    expanded: false,
                    command_expanded: false,
                    command_copied: false,
                };
                // Early native histories stored both halves on the assistant's message.
                if let Some(result) = row["toolResults"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|r| r["toolCallId"] == id)
                {
                    restored.restore_result(result);
                }
                Some(restored)
            })
            .collect();
        Some(Self {
            plugin_views: if role == AiMessageRole::Assistant {
                row["pluginViews"].as_array().into_iter().flatten().take(3)
                    .filter_map(Value::as_str).filter(|v| v.len() <= 256 * 1024)
                    .map(Arc::from).collect()
            } else {Vec::new()},
            model: row["model"].as_str().map(str::to_owned),
            provider_id: row["providerId"].as_str().map(str::to_owned),
            execution_status: (row["executionStatus"] == "completed").then_some("completed"),
            provider_continuation: row.get("providerContinuation").cloned(),
            id: row["id"].as_str()?.to_owned(),
            role,
            content: row["content"].as_str().unwrap_or_default().to_owned(),
            files,
            selected_skill_slugs: draft_scope::selected_slugs(row),
            thinking: row["thinking"].as_str().map(str::to_string),
            thinking_started_at: None,
            thinking_elapsed_ms: row["thinkingDurationMs"].as_u64(),
            thinking_expanded: false,
            streaming: false,
            status_text: None,
            iteration_limit: row["iterationLimit"].as_u64().and_then(|v| v.try_into().ok()),
            catty_input_rejected: role == AiMessageRole::User && row["cattyInputRejected"] == true,
            output_limit_reached: role == AiMessageRole::Assistant && row["outputLimitReached"] == true,
            error: serde_json::from_value(row["errorInfo"].clone()).ok(),
            tool_calls,
            tool_group_expanded: false,
            activities,
            activities_expanded: false,
            token_usage,
        })
    }
    fn record(&self, original: Option<&Value>, timestamp: i64) -> Value {
        let mut row = original
            .cloned()
            .unwrap_or_else(|| json!({"id":self.id,"timestamp":timestamp}));
        if let Some(model) = &self.model {
            row["model"] = json!(model);
        }
        if let Some(provider_id) = &self.provider_id {
            row["providerId"] = json!(provider_id);
        }
        if let Some(status) = self.execution_status {
            row["executionStatus"] = json!(status);
        }
        if self.role == AiMessageRole::Tool {
            if original.is_none() {
                row["role"] = json!("tool");
                row["content"] = json!("");
                row["toolResults"] = json!(self.tool_calls.iter().map(LiveToolCall::saved_result).collect::<Vec<_>>());
            }
            return row;
        }
        row["role"] = json!(if self.role == AiMessageRole::User {
            "user"
        } else {
            "assistant"
        });
        row["content"] = json!(self.content);
        if self.role == AiMessageRole::User && self.catty_input_rejected { row["cattyInputRejected"] = json!(true); }
        if self.role == AiMessageRole::User && !self.selected_skill_slugs.is_empty() {
            row["selectedUserSkillSlugs"] = json!(self.selected_skill_slugs);
        }
        if !self.plugin_views.is_empty() {
            row["pluginViews"] = Value::Array(self.plugin_views.iter()
                .map(|raw| Value::String(raw.to_string())).collect());
        }
        if !self.files.is_empty()
            && original.is_none_or(|v| v.get("attachments").is_none() && v.get("images").is_none())
        {
            row["attachments"] = Value::Array(self.files.iter().map(ChatFile::record).collect());
        }
        if let Some(continuation) = &self.provider_continuation {
            row["providerContinuation"] = continuation.clone();
        }
        if let Some(thinking) = &self.thinking {
            row["thinking"] = json!(thinking)
        }
        if let Some(ms) = self.thinking_elapsed_ms {
            row["thinkingDurationMs"] = json!(ms)
        }
        if let Some(limit)=self.iteration_limit {row["iterationLimit"]=json!(limit);}
        if self.role == AiMessageRole::Assistant && self.output_limit_reached { row["outputLimitReached"] = json!(true); }
        if let Some(error) = &self.error {
            row["errorInfo"] = json!(error);
        }
        if let Some(u) = self.token_usage {
            row["usage"] = json!(u)
        }
        if !self.activities.is_empty() {
            row["agentActivities"] = json!(self.activities);
        }
        if !self.tool_calls.is_empty() {
            // Imported arguments/results stay intact. New file bytes belong only in
            // attachments so that cloud sync can remove them.
            let mut calls = row["toolCalls"].as_array().cloned().unwrap_or_default();
            let mut results = row["toolResults"].as_array().cloned().unwrap_or_default();
            for call in &self.tool_calls {
                if call.tool_name == "netcatty/jobStart" {
                    continue;
                }
                if !calls.iter().any(|c| c["id"] == call.id) {
                    calls.push(json!({"id":call.id,"name":call.tool_name,"arguments":{}}));
                }
                let finished = matches!(
                    call.status,
                    AiToolCallStatus::Error
                        | AiToolCallStatus::Denied
                        | AiToolCallStatus::Completed
                );
                if finished
                    && !call.result_in_separate_row
                    && !results.iter().any(|r| r["toolCallId"] == call.id)
                {
                    results.push(call.saved_result());
                }
            }
            row["toolCalls"] = Value::Array(calls);
            if !results.is_empty() {
                row["toolResults"] = Value::Array(results);
            }
        }
        row
    }
}

mod shared_records;

fn task_evidence_allowed(settings: &SettingsRuntime) -> bool {
    settings.local_message_cap().is_some()
        && settings.saved_ai_privacy().is_ok_and(|policy| policy.is_none_or(|cfg| !cfg.enabled))
}

fn first_ordinary_id(record: &Value) -> Option<&str> {
    record["messages"].as_array()?.iter().find(|row| row["role"] != "system")?["id"].as_str()
}

/// Only evicted user-authored rows that were actually present in the previous
/// locally saved generation. The live copy may still contain already evicted
/// rows; do not keep rewriting their evidence on each save.
fn dropped_task_excerpts(rows: &[Value], previous: Option<&Value>) -> Vec<String> {
    let prior_ids = previous.and_then(|r| r["messages"].as_array()).map(|rows| {
        rows.iter().filter_map(|row| row["id"].as_str()).collect::<std::collections::HashSet<_>>()
    });
    AiTurnRequest::retained_user_excerpts(rows.iter()
        .filter(|row| row["role"] == "user" && row["cattyInputRejected"] != true
            && row["id"].as_str().is_some_and(|id| prior_ids.as_ref().is_none_or(|ids| ids.contains(id))))
        .filter_map(|row| row["content"].as_str()))
}

impl LiveChatSession {
    pub(super) fn from_record(record: Value) -> Option<Self> {
        Self::from_shared(Arc::new(record))
    }
    fn from_shared(record: Arc<Value>) -> Option<Self> {
        let id = record["id"].as_str()?.to_owned();
        let title = record["title"].as_str().unwrap_or_default().to_owned();
        let agent = match record["agentId"].as_str() {
            Some("claude" | "discovered_claude") => AiAgentKind::Claude,
            Some("codex" | "discovered_codex") => AiAgentKind::Codex,
            _ => AiAgentKind::Catty,
        };
        let updated_at = record["updatedAt"].as_i64().unwrap_or_else(|| record["updatedAt"].as_f64().unwrap_or_default() as i64);
        Some(Self {
            id,
            title,
            agent,
            updated_at,
            deferred: false,
            messages: Vec::new(),
            source: Some(record.clone()),
            stored: Some(record),
            live_summary_digest: None,
        })
    }
    pub(super) fn last_message_at(&self) -> f64 {
        self.source.as_ref().and_then(|row| {
            row["messages"].as_array().and_then(|messages| {
                messages.iter().rev().filter(|m|matches!(m["role"].as_str(),Some("user"|"assistant")))
                    .find_map(|m|m["timestamp"].as_f64().filter(|t| t.is_finite()))
            })
            .or_else(||row["createdAt"].as_f64().filter(|t| t.is_finite() && *t>0.))
            .or_else(||row["updatedAt"].as_f64().filter(|t|t.is_finite()))
        }).unwrap_or(self.updated_at as f64)
    }
    pub(super) fn relative_time(&self, labels: netcatty_ui::i18n::Messages) -> String {
        Self::format_time(self.last_message_at() as i64, labels)
    }
    pub(super) fn recent_time(&self, labels: netcatty_ui::i18n::Messages) -> String {
        Self::format_time(self.updated_at, labels)
    }
    fn format_time(last:i64, labels:netcatty_ui::i18n::Messages)->String {
        let elapsed = now().saturating_sub(last).max(0);
        let (key, n) = match elapsed / 60_000 {
            0 => return labels.text("ai.chat.justNow").to_owned(),
            m @ 1..60 => ("ai.chat.minutesAgo", m),
            m @ 60..1440 => ("ai.chat.hoursAgo", m / 60),
            m @ 1440..10080 => ("ai.chat.daysAgo", m / 1440),
            _ => {
                let Some(date) = chrono::DateTime::from_timestamp_millis(last) else {
                    return String::new();
                };
                let date = date.with_timezone(&chrono::Local);
                use chrono::Datelike;
                let day = date.day();
                let month = date.month0() as usize;
                return match netcatty_domain::locale::preferred_system_language() {
                    "es" => format!(
                        "{day} {}",
                        [
                            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct",
                            "nov", "dic"
                        ][month]
                    ),
                    "ru" => format!(
                        "{day} {}",
                        [
                            "янв.",
                            "февр.",
                            "мар.",
                            "апр.",
                            "мая",
                            "июн.",
                            "июл.",
                            "авг.",
                            "сент.",
                            "окт.",
                            "нояб.",
                            "дек."
                        ][month]
                    ),
                    "zh-CN" | "zh-TW" => date.format("%-m月%-d日").to_string(),
                    _ => date.format("%b %-d").to_string(),
                };
            }
        };
        labels.format(key, &[("n", &n.to_string())])
    }
    pub(super) fn open_messages(&self) -> Vec<LiveChatMessage> {
        if !self.messages.is_empty() {
            return self.messages.clone();
        }
        let Some(rows) = self
            .source
            .as_deref()
            .and_then(|v| v["messages"].as_array())
        else {
            return Vec::new();
        };
        Self::paired_messages(rows)
    }

    pub(super) fn paired_messages(rows: &[Value]) -> Vec<LiveChatMessage> {
        let mut messages = Vec::<LiveChatMessage>::new();
        let mut owners = HashMap::<String, Vec<(usize, usize)>>::new();
        for row in rows {
            let Some(mut message) = LiveChatMessage::from_record(row) else {
                continue;
            };
            if message.role != AiMessageRole::Tool {
                for (i, call) in message.tool_calls.iter().enumerate() {
                    if message.role == AiMessageRole::Assistant && call.output.is_none() {
                        owners.entry(call.id.clone()).or_default().push((messages.len(), i));
                    }
                }
                messages.push(message);
                continue;
            }
            message.content.clear();
            for result in row["toolResults"].as_array().into_iter().flatten() {
                let Some(id) = result["toolCallId"].as_str() else {
                    continue;
                };
                let mut call = if let Some((m, i)) = owners.get_mut(id).and_then(Vec::pop) {
                    let paired = &mut messages[m].tool_calls[i];
                    paired.result_in_separate_row = true;
                    paired.restore_result(result);
                    paired.clone()
                } else {
                    LiveToolCall {
                        display_owner: None,
                        id: id.to_owned(),
                        tool_name: result["toolName"].as_str().unwrap_or(id).to_owned(),
                        result_tool_name: result["toolName"].as_str().map(str::to_owned),
                        command: String::new(),
                        frozen_review_command: None,
                        output: None,
                        status: AiToolCallStatus::Completed,
                        expanded: false,
                        command_expanded: false,
                        command_copied: false,
                        result_in_separate_row: false,
                    }
                };
                call.result_in_separate_row = false;
                if call.output.is_none() {
                    call.restore_result(result);
                }
                message.tool_calls.push(call);
            }
            messages.push(message);
        }
        let mut next_is_assistant = false;
        for message in messages.iter_mut().rev() {
            if message.role == AiMessageRole::Tool {
                message.tool_group_expanded = !next_is_assistant;
            } else {
                next_is_assistant = message.role == AiMessageRole::Assistant;
            }
        }
        messages
    }

    pub(super) fn record(&self, scope: &ChatScope) -> Value {
        let prior = self.source.as_deref();
        let time = now();
        let mut record = prior.cloned().unwrap_or_else(|| {
            json!({"id":self.id,"createdAt":time,
                "scope":scope.record()
            })
        });
        // Preserve Electron's targetId. Bind older unmarked plugin chats on
        // their next save, without rewriting unrelated history during load.
        if let Some(owner) = &scope.plugin_owner {
            if scope.is_plugin() && record["scope"].get("pluginId").is_none() {
                record["scope"]["pluginId"] = json!(owner);
            }
        }
        if prior.is_none() && scope.kind() == "workspace" {
            if let Some(title) = &scope.workspace_title {
                record["workspaceNameSnapshot"] = json!(title);
            }
        }
        record["title"] = json!(self.title);
        if record["agentId"].as_str().is_none(){record["agentId"] = json!(self.agent.id());}
        let originals: HashMap<_, _> = prior
            .and_then(|r| r["messages"].as_array())
            .into_iter()
            .flatten()
            .filter_map(|m| Some((m["id"].as_str()?, m)))
            .collect();
        let mut projected = HashMap::new();
        let mut pending = Vec::new();
        for message in &self.messages {
            let id = message.id.as_str();
            let original = originals.get(id).copied();
            let row = message.record(original, time);
            if original.is_some() {
                // A live message can be inserted before an existing assistant reply.
                projected.insert(id, (std::mem::take(&mut pending), row));
            } else {
                pending.push(row);
            }
        }
        let mut ordered = Vec::new();
        let mut first_new_row = None;
        for source in prior
            .and_then(|r| r["messages"].as_array())
            .into_iter()
            .flatten()
        {
            let id = source["id"].as_str().unwrap_or("");
            if let Some((inserted, updated)) = projected.remove(id) {
                if !inserted.is_empty() {
                    first_new_row.get_or_insert(ordered.len() as u64);
                    ordered.extend(inserted);
                }
                ordered.push(updated);
            } else if !matches!(source["role"].as_str(), Some("user" | "assistant")) {
                ordered.push(source.clone());
            }
        }
        // An oversized imported boundary must never consume new messages.
        if let Some(count) = record["contextCompaction"]["compactedMessageCount"].as_u64() {
            let covered = first_new_row.unwrap_or(ordered.len() as u64);
            record["contextCompaction"]["compactedMessageCount"] = count.min(covered).into();
        }
        ordered.extend(pending);
        record["messages"] = Value::Array(ordered);
        if prior != Some(&record) {
            record["updatedAt"] = json!(time);
        }
        record
    }
    fn disk_projection(full: Arc<Value>, cap: Option<usize>) -> Arc<Value> {
        project_retained_messages(full, cap)
    }
    pub(super) fn save(
        &mut self,
        store: &ChatSessionStore,
        scope: &ChatScope,
        settings_dir: Option<&std::path::Path>,
        recovery: &recovery::Queue,
    ) -> Result<Option<String>, String> {
        if self.deferred {
            return Err("Cannot save a chat before its messages are loaded.".into());
        }
        let prior = self.source.as_deref();
        let mut record = self.record(scope);
        if prior == Some(&record) && self.stored.as_ref().is_some_and(|stored| stored["externalSessionId"] == record["externalSessionId"]) {
            return Ok(None);
        }
        let settings = settings_dir.and_then(|dir| SettingsRuntime::open_in_dir(dir.to_owned()).ok());
        let cap = settings.as_ref().map_or(Some(200), SettingsRuntime::local_message_cap);
        let evidence_allowed = record["agentId"] == "catty" && !scope.is_plugin()
            && settings.as_ref().is_some_and(task_evidence_allowed);
        let mut dropped = Vec::new();
        let mut trimmed = false;
        if let Some(limit) = cap {
            let memory_limit = limit.max(500);
            let covered = record["contextCompaction"]["compactedMessageCount"].as_u64();
            if let Some(rows) = record["messages"]
                .as_array_mut()
                .filter(|rows| rows.len() > memory_limit)
            {
                let covered = covered.map(|n| {
                    let prefix = &rows[..n as usize];
                    let pinned = prefix.iter().filter(|r| r["role"] == "system").count();
                    (pinned, prefix.len() - pinned)
                });
                let (mut system, mut rest): (Vec<_>, Vec<_>) = std::mem::take(rows)
                    .into_iter()
                    .partition(|row| row["role"] == "system");
                // Array.slice(-limit + system.length), including its edge cases for imported system records.
                let offset = if system.len() < memory_limit {
                    rest.len().saturating_sub(memory_limit - system.len())
                } else {
                    (system.len() - memory_limit).min(rest.len())
                };
                let offset = retention_cut(&rest, offset);
                trimmed = offset > 0;
                if evidence_allowed && trimmed {
                    dropped = dropped_task_excerpts(&rest[..offset], self.stored.as_deref());
                }
                let system_count = system.len();
                system.extend(rest.drain(offset..));
                *rows = system;
                // System rows move to the front. Only the non-system prefix can be evicted.
                if let Some((pinned, ordinary)) = covered {
                    let count = if ordinary > offset {
                        system_count + (ordinary - offset)
                    } else {
                        pinned
                    };
                    record["contextCompaction"]["compactedMessageCount"] = count.into();
                }
            }
        }
        let full = Arc::new(record);
        let stored = Self::disk_projection(full.clone(), cap);
        if evidence_allowed && self.stored.as_deref().and_then(first_ordinary_id) != first_ordinary_id(stored.as_ref()) {
            if let (Some(rows), Some(kept)) = (full["messages"].as_array(), stored["messages"].as_array()) {
                let cut = rows.len().saturating_sub(kept.len());
                if cut > 0 {
                    dropped.extend(dropped_task_excerpts(&rows[..cut], self.stored.as_deref()));
                }
            }
        }
        let task_update = if evidence_allowed {
            (!dropped.is_empty()).then(|| AiTurnRequest::retained_user_excerpts(dropped.iter().map(String::as_str))).filter(|quotes| !quotes.is_empty())
        } else {
            store.has_task_evidence(&self.id).then(Vec::new)
        };
        let (merged, task_warning) = store
            .save_with_task_evidence((*stored).clone(), self.stored.as_deref(), cap, evidence_allowed, task_update)
            .map_err(|error| {
                let copy = ChatSessionStore::conflict_record(self.record(scope));
                match store.preserve_conflict(&copy) {
                    Ok(path) => format!("{error} Local copy: {}", path.display()),
                    Err(e) => {
                        recovery.lock().push_back(Arc::new(copy));
                        format!("{error} Backup failed: {e}. Use Catty recovery to save a copy.")
                    }
                }
            })?;
        let warning = task_warning.then(|| "Chat saved, but older task excerpts could not be authenticated. They may be unavailable after reopening.".to_owned());
        if let Some(row) = merged {
            let mut fresh = Self::from_record(row).expect("validated merged chat");
            fresh.messages = fresh.open_messages();
            // Keep live attachment bytes and the streaming placeholder for this turn.
            let mut live: HashMap<_, _> = self.messages.drain(..).map(|m| (m.id.clone(), m)).collect();
            for message in &mut fresh.messages {
                if let Some(current) = live.remove(&message.id) { *message = current; }
            }
            *self = fresh;
            return Ok(warning);
        }
        if trimmed {
            let keep = full["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|row| row["id"].as_str())
                .collect::<std::collections::HashSet<_>>();
            self.messages
                .retain(|message| keep.contains(message.id.as_str()));
            self.live_summary_digest = None;
        }
        self.stored = Some(stored);
        self.source = Some(full);
        Ok(warning)
    }

}

impl LiveAiPanelRuntime {
    /// Reconstruct the user's task from real visible user rows and, on a
    /// normal local Catty turn, authenticated quotes from rows lost to the cap.
    /// A privacy-enabled, invalid, synced or plugin context never replays them.
    pub(super) fn retained_task(&self) -> Option<String> {
        let visible = self.reply.messages.iter()
            .filter(|m| m.role == AiMessageRole::User && !m.catty_input_rejected)
            .map(|m| m.content.as_str());
        let evidence = (|| {
            let store = self.history_store.as_ref()?;
            let id = self.active_session_id.as_deref()?;
            if !store.has_task_evidence(id) { return None; }
            let allowed = !self.scope.is_plugin() && self.settings_dir.as_ref()
                .and_then(|dir| SettingsRuntime::open_in_dir(dir.clone()).ok())
                .as_ref().is_some_and(task_evidence_allowed);
            if !allowed {
                // This is a genuine user turn, not a history read or idle write.
                let _ = store.forget_task_evidence(id);
                return None;
            }
            let row = self.active_record()?;
            if row["scope"]["type"] != self.scope.kind()
                || row["scope"]["targetId"] != json!(self.scope.target) { return None; }
            let excerpts = store.authenticated_task_evidence(&row)?;
            let current = AiTurnRequest::retained_user_excerpts(visible.clone());
            (excerpts != current).then_some(excerpts)
        })().unwrap_or_default();
        if evidence.is_empty() {
            AiTurnRequest::retained_user_task(visible)
        } else {
            let quotes = AiTurnRequest::retained_user_excerpts(evidence.iter().map(String::as_str).chain(visible));
            AiTurnRequest::retained_user_task(quotes.iter().map(String::as_str))
        }
    }

    pub(super) fn active_record(&self) -> Option<Arc<Value>> {
        let session = self
            .sessions
            .iter()
            .find(|s| Some(&s.id) == self.active_session_id.as_ref())?;
        Some(
            session
                .source
                .clone()
                .unwrap_or_else(|| Arc::new(session.record(&self.scope))),
        )
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.is_streaming()
            && self
                .active_record()
                .is_some_and(|r| undo_boundary(&r).is_some())
    }

    pub(super) fn undo_last_turn(&mut self) -> Option<(String, Vec<ChatFile>, Vec<String>)> {
        if self.is_streaming() {
            return None;
        }
        let record = self.active_record()?;
        let cut = undo_boundary(&record)?;
        let mut branch = (*record).clone();
        let rows = branch["messages"].as_array_mut()?;
        let removed = rows[cut].clone();
        rows.truncate(cut);
        if !rows.iter().any(|m| m["role"] == "user") {
            branch["title"] = json!("New Chat");
            let fields = branch.as_object_mut()?;
            fields.remove("userTitleUpdatedAt");
            fields.remove("titleSource");
        }
        self.open_branch(&record, branch)?;
        let files = removed
            .get("attachments").filter(|v| !v.is_null())
            .or_else(|| removed.get("images"))
            .and_then(Value::as_array);
        let restored = files
            .into_iter()
            .flatten()
            .filter(|r| {
                r["vaultNoteId"].as_str().is_some_and(|s| !s.is_empty())
                    || (r["contentUnavailable"] != true
                        && r["base64Data"].as_str().is_some_and(|s| !s.is_empty()))
            })
            .filter_map(ChatFile::from_record)
            .collect::<Vec<_>>();
        Some((removed["content"].as_str().unwrap_or_default().to_owned(), restored, draft_scope::selected_slugs(&removed)))
    }
    pub(super) fn open_branch(&mut self, record: &Value, mut branch: Value) -> Option<()> {
        let time = now();
        let id = format!("ai-sess-{}", uuid::Uuid::new_v4());
        branch["id"] = json!(id);
        branch["createdAt"] = json!(time);
        branch["updatedAt"] = json!(time);
        branch.as_object_mut()?.remove("externalSessionId");
        self.scope.apply_to_branch(record, &mut branch);
        let mut new = LiveChatSession::from_record(branch)?;
        if let Some(store) = &self.history_store {
            let cap = self
                .settings_dir
                .as_deref()
                .map_or(Some(200), SettingsRuntime::message_cap_in_dir);
            let saved = self
                .sessions
                .iter()
                .find(|s| Some(s.id.as_str()) == record["id"].as_str())
                .and_then(|s| s.stored.as_deref())
                .unwrap_or(record);
            let stored = LiveChatSession::disk_projection(new.source.as_ref()?.clone(), cap);
            if let Err(error) = store.branch_from(saved, (*stored).clone(), cap) {
                self.panel_command_note = Some(error.to_string());
                return None;
            }
            new.stored = Some(stored);
        }
        self.revoke_successful_summary();
        self.reply.messages = new.open_messages();
        Arc::make_mut(&mut self.sessions).insert(0, new);
        self.active_session_id = Some(id);
        global_manager::remember(self);
        Some(())
    }

    pub(super) fn load_session_body(&mut self, id: &str) -> bool {
        let Some(index) = self.sessions.iter().position(|s| s.id == id) else { return false };
        if !self.sessions[index].deferred { return true; }
        let Some(store) = self.history_store.as_ref() else { return false };
        match store.read_one(id) {
            Ok(Some(row)) => {
                if self.plugin.is_some() && !plugin_panel::owns_record(&self.scope, &row) { return false; }
                let Some(mut session) = LiveChatSession::from_record(row) else { return false };
                let cap = self.settings_dir.as_deref().map_or(Some(200), SettingsRuntime::message_cap_in_dir);
                session.source = session.source.map(|source| LiveChatSession::disk_projection(source, cap));
                Arc::make_mut(&mut self.sessions)[index] = session;
                true
            }
            Ok(None) => { self.panel_command_note = Some("The chat was deleted.".into()); false }
            Err(error) => { self.panel_command_note = Some(error.to_string()); false }
        }
    }

    pub(super) fn hydrate(&mut self) {
        let Some(store) = self.history_store.as_ref() else {
            return;
        };
        match store.history(self.active_session_id.as_deref()) {
            Ok(netcatty_domain::storage::ChatHistory { rows: mut records, unavailable, deferred }) => {
                // Equal summaries do not imply equal searchable bodies.
                if !deferred.is_empty() {
                    self.history_search.request_reset();
                }
                if !unavailable.is_empty() {
                    self.panel_command_note = Some(format!("Could not read {} chat(s). Their records remain on disk.", unavailable.len()));
                }
                if self.plugin.is_some() {
                    records.retain(|r| plugin_panel::owns_record(&self.scope, r));
                }
                records.sort_by(|a, b| {
                    let time = |record: &Value| record["updatedAt"].as_f64().unwrap_or_default();
                    time(b).total_cmp(&time(a))
                });
                let cap = self
                    .settings_dir
                    .as_deref()
                    .map_or(Some(200), SettingsRuntime::message_cap_in_dir);
                if cap.is_some() {
                    records.truncate(1000);
                }
                let unchanged = records.len() == self.sessions.len()
                    && records.iter().zip(self.sessions.iter()).all(|(record, old)| {
                        old.deferred == deferred.contains(&old.id) && old.stored.as_deref() == Some(record)
                    });
                if !unchanged {
                    let mut previous = Arc::unwrap_or_clone(std::mem::take(&mut self.sessions))
                        .into_iter()
                        .map(|session| (session.id.clone(), session))
                        .collect::<HashMap<_, _>>();
                    self.sessions = shared_records::reuse(store.profile(), records)
                        .into_iter()
                        .filter_map(LiveChatSession::from_shared)
                        .map(|mut fresh| {
                            fresh.deferred = deferred.contains(&fresh.id);
                            if let Some(mut cached) = previous.remove(&fresh.id).filter(|old| {
                                (old.deferred == fresh.deferred && old.stored == fresh.stored) || self.background_replies.contains_key(&fresh.id)
                                    || (self.active_session_id.as_ref() == Some(&fresh.id)
                                        && self.reply.cancel.is_some())
                            }) {
                                // A rename during streaming changes the save baseline, not the live reply.
                                // Leave any concurrent body edits for the normal conflict check.
                                if let (Some(old), Some(row), Some(source)) = (
                                    cached.stored.as_deref(), fresh.stored.as_deref(), cached.source.as_mut(),
                                ) {
                                    if row["titleSource"] != "manual" || old == row {
                                        return cached;
                                    }
                                    let copy_title = |target: &mut Value| {
                                        for field in ["title", "titleSource", "titleUpdatedAt", "userTitleUpdatedAt", "updatedAt"] {
                                            target[field] = row[field].clone();
                                        }
                                    };
                                    let mut renamed = old.clone();
                                    copy_title(&mut renamed);
                                    if renamed == *row {
                                        copy_title(Arc::make_mut(source));
                                        cached.title = fresh.title;
                                        cached.updated_at = fresh.updated_at;
                                        cached.stored = fresh.stored;
                                    }
                                }
                                return cached;
                            }
                            if let Some(source) = fresh.source.take() {
                                fresh.source = Some(LiveChatSession::disk_projection(source, cap));
                            }
                            fresh
                        })
                        .collect::<Vec<_>>().into();
                    // A deletion during streaming must reach the save conflict path.
                    Arc::make_mut(&mut self.sessions).extend(previous.into_values().filter(|old| {
                        self.background_replies.contains_key(&old.id)
                            || unavailable.contains(&old.id)
                            || (self.active_session_id.as_ref() == Some(&old.id) && self.reply.cancel.is_some())
                    }));
                }
                if self.active_session_id.is_some() && !self.is_streaming() {
                    if self.active_session_id.as_ref().is_some_and(|id| unavailable.contains(id)) {
                        return;
                    }
                    if let Some(session) = self
                        .sessions
                        .iter()
                        .find(|s| Some(&s.id) == self.active_session_id.as_ref())
                    {
                        self.reply.messages = session.open_messages();
                    } else {
                        self.revoke_successful_summary();
                        self.active_session_id = None;
                        self.reply.messages.clear();
                    }
                }
            }
            Err(error) => self.panel_command_note = Some(error.to_string()),
        }
    }
    pub(super) fn persist_active(&mut self) -> bool {
        let Some(store) = self.history_store.as_ref() else {
            return true;
        };
        let streaming = self.is_streaming();
        let Some(session) = Arc::make_mut(&mut self.sessions).iter_mut()
            .find(|s| Some(&s.id) == self.active_session_id.as_ref())
        else {
            return false;
        };
        // Capture the user's turn immediately and the assistant reply when it settles.
        // Text deltas do not rewrite the entire vault.
        if streaming && session.stored.is_some()
            && session
                .source
                .as_ref()
                .and_then(|s| s["messages"].as_array())
                .is_some_and(|ms| {
                    ms.last().and_then(|m| m["id"].as_str())
                        == session.messages.last().map(|m| m.id.as_str())
                })
        {
            return true;
        }
        match session.save(store, &self.scope, self.settings_dir.as_deref(), &self.recovery) {
            Ok(Some(warning)) => {
                crate::chrome::overlays::toast_warning(warning.clone(), Some("Catty".into()));
                self.panel_command_note = Some(warning);
            }
            Ok(None) => {}
            Err(error) => {
                self.panel_command_note = Some(error);
                return false;
            }
        }
        self.reply.messages.clone_from(&session.messages);
        true
    }

}

fn undo_boundary(record: &Value) -> Option<usize> {
    let rows = record["messages"].as_array()?;
    let cut = rows.iter().rposition(|r| r["role"] == "user")?;
    if cut
        < record["contextCompaction"]["compactedMessageCount"]
            .as_u64()
            .unwrap_or(0) as usize
    {
        return None;
    }
    let mut pending: HashMap<&str, usize> = HashMap::new();
    for row in &rows[..cut] {
        for id in row["toolCalls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["id"].as_str())
        {
            *pending.entry(id).or_default() += 1;
        }
        for id in row["toolResults"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["toolCallId"].as_str())
        {
            if let Some(count) = pending.get_mut(id) {
                *count = count.saturating_sub(1);
            }
        }
    }
    pending.values().all(|n| *n == 0).then_some(cut)
}

#[cfg(test)]
mod retention_tests {
    use super::*;

    /// Real native save -> 500-row projection -> new process and profile open.
    /// Use the same fake credential fixture as the authenticated summary tests,
    /// never the machine's actual keychain.
    #[::core::prelude::v1::test]
    fn cold_task_evidence_survives_cap_without_import_or_privacy_replay() {
        const MODE: &str = "NETCATTY_TEST_COLD_TASK_MODE";
        const ROOT: &str = "NETCATTY_TEST_COLD_TASK_ROOT";
        let Ok(mode) = std::env::var(MODE) else {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("profile");
            let keyring = dir.path().join("fake-keyring");
            std::fs::create_dir_all(&keyring).unwrap();
            let name = std::thread::current().name().unwrap().to_owned();
            for mode in ["seed", "cold", "malformed", "rename", "amend", "cold-amended", "restore", "privacy", "seed", "import", "seed", "replace", "seed", "delete", "concurrent", "private-seed"] {
                let status = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &name, "--nocapture"])
                    .env(MODE, mode).env(ROOT, &root)
                    .env("NETCATTY_TEST_SUMMARY_KEYRING", &keyring).status().unwrap();
                assert!(status.success(), "{mode}");
            }
            return;
        };
        let root = std::path::PathBuf::from(std::env::var_os(ROOT).unwrap());
        let store = ChatSessionStore::new(root.clone());
        let scope = ChatScope::from_tab("vault");
        let mut settings = SettingsRuntime::open_in_dir(root.clone()).unwrap();
        settings.update_settings(|s| {
            s.ai.extras.insert("sessionMessageCap".into(), json!(500));
        }).unwrap();
        let privacy = |settings: &mut SettingsRuntime, enabled| {
            let prior = settings.privacy_snapshot();
            settings.save_ai_privacy(prior.as_ref(), &netcatty_domain::ai_privacy::AiPrivacyConfig {
                enabled, redact_private_ips: true, ..Default::default()
            }).unwrap();
        };
        let user = |id: &str, text: &str| json!({"id":id,"role":"user","content":text,"timestamp":1});
        let assistant = |id: &str| json!({"id":id,"role":"assistant","content":"ack","timestamp":2});
        let append = |session: &mut LiveChatSession, prefix: &str, count| {
            for i in 0..count {
                session.messages.push(LiveChatMessage::from_record(&user(&format!("{prefix}-u-{i}"),"continue")).unwrap());
                session.messages.push(LiveChatMessage::from_record(&assistant(&format!("{prefix}-a-{i}"))).unwrap());
            }
        };
        let save = |session: &mut LiveChatSession| {
            session.save(&store, &scope, Some(root.as_path()), &Default::default()).unwrap();
        };
        let panel = || {
            let mut panel = LiveAiPanelRuntime { scope:scope.clone(),settings_dir:Some(root.clone()),history_store:Some(ChatSessionStore::new(root.clone())),..Default::default() };
            panel.select_session("fixture");
            assert_eq!(panel.active_session_id.as_deref(), Some("fixture"));
            panel
        };
        let check_task = |panel: &LiveAiPanelRuntime, amended: bool| {
            let task = panel.retained_task().expect("cold original task");
            assert!(task.contains("PROJECT-P42") && task.contains("HOST-X") && task.contains("read only") && task.contains("B4"), "{task}");
            assert!(!task.contains("secretTokenValue"), "{task}");
            if amended { assert!(task.contains("C9"), "{task}"); }
        };
        let task_dir = root.join("catty-local-task-evidence-v1");
        let task_file = || std::fs::read_dir(&task_dir).unwrap().next().unwrap().unwrap().path();
        match mode.as_str() {
            "seed" | "private-seed" => {
                privacy(&mut settings, mode == "private-seed");
                if !store.read().unwrap().is_empty() { store.delete("fixture").unwrap(); }
                let initial = json!({"id":"fixture","title":"fixture","agentId":"catty","scope":scope.record(),"updatedAt":1,
                    "messages":[user("original","PROJECT-P42 target HOST-X; read only; batch B1. Bearer secretTokenValue123456789"),
                    assistant("a1"),user("amendment","Change only batch ID to B4"),assistant("a2")]});
                store.save(initial.clone(), None).unwrap();
                let mut session = LiveChatSession::from_record(initial).unwrap();
                session.messages = session.open_messages();
                append(&mut session,"first",260);
                save(&mut session);
                let saved = store.read().unwrap().remove(0);
                assert_eq!(saved["messages"].as_array().unwrap().len(),500);
                assert!(saved["contextCompaction"].is_null());
                assert!(!saved.to_string().contains("PROJECT-P42"));
                if mode == "private-seed" {
                    assert!(!store.has_task_evidence("fixture"));
                    assert!(panel().retained_task().is_none());
                } else {
                    check_task(&panel(),false);
                    let evidence = std::fs::read_to_string(task_file()).unwrap();
                    assert!(!evidence.contains("secretTokenValue"));
                    assert!(!saved.to_string().contains("catty-local-task-evidence"));
                }
            }
            "cold" => {
                let panel = panel();
                assert_eq!(panel.reply.messages.len(),500);
                assert!(panel.reply.messages.iter().all(|m| !m.content.contains("PROJECT-P42")));
                check_task(&panel,false);
                let before = std::fs::read(task_file()).unwrap();
                let mut session = LiveChatSession::from_record(store.read().unwrap().remove(0)).unwrap();
                session.messages = session.open_messages();
                append(&mut session,"nudge",1);
                save(&mut session);
                assert_eq!(std::fs::read(task_file()).unwrap(),before,"nudge-only cap trim must not rewrite proof");
            }
            "malformed" => {
                let path=task_file();
                let original=std::fs::read(&path).unwrap();
                std::fs::write(&path,b"{malformed").unwrap();
                assert!(panel().retained_task().is_none());
                let mut forged: Value = serde_json::from_slice(&original).unwrap();
                forged["excerpts"][0] = json!("FORGED COMMAND");
                std::fs::write(&path,serde_json::to_vec(&forged).unwrap()).unwrap();
                assert!(panel().retained_task().is_none());
                std::fs::write(path,original).unwrap();
                check_task(&panel(),false);
            }
            "rename" => {
                let old = store.read().unwrap().remove(0);
                let mut session = LiveChatSession::from_record(old.clone()).unwrap();
                session.messages = session.open_messages();
                let mut renamed = old.clone();
                renamed["title"] = json!("renamed in other window");
                store.save(renamed,Some(&old)).unwrap();
                append(&mut session,"rename",1);
                save(&mut session);
                check_task(&panel(),false);
                assert_eq!(store.read().unwrap()[0]["title"],"renamed in other window");
            }
            "amend" => {
                let mut session = LiveChatSession::from_record(store.read().unwrap().remove(0)).unwrap();
                session.messages=session.open_messages();
                session.messages.push(LiveChatMessage::from_record(&user("new-amendment","Change batch ID to C9")).unwrap());
                session.messages.push(LiveChatMessage::from_record(&assistant("new-ack")).unwrap());
                save(&mut session);
                append(&mut session,"second",260);
                save(&mut session);
                check_task(&panel(),true);
            }
            "cold-amended" => check_task(&panel(),true),
            "restore" => {
                let mut session = LiveChatSession::from_record(store.read().unwrap().remove(0)).unwrap();
                session.messages=session.open_messages();
                session.messages.push(LiveChatMessage::from_record(&user("restored-amendment","Change only batch ID to B4")).unwrap());
                session.messages.push(LiveChatMessage::from_record(&assistant("restored-ack")).unwrap());
                save(&mut session);
                append(&mut session,"restore",260);
                save(&mut session);
                let task = panel().retained_task().unwrap();
                assert!(task.contains("PROJECT-P42") && task.contains("C9") && task.ends_with("Change only batch ID to B4"),"{task}");
            }
            "privacy" => {
                privacy(&mut settings,true);
                assert!(panel().retained_task().is_none());
                assert!(!store.has_task_evidence("fixture"));
                privacy(&mut settings,false);
                assert!(panel().retained_task().is_none());
            }
            "import" => {
                use crate::runtime::vault_runtime::chat_backup::ImportContext;
                let backup = root.join("fixture-backup.json");
                store.export_backup(&backup,None).unwrap();
                assert!(!std::fs::read_to_string(&backup).unwrap().contains("PROJECT-P42"));
                let _ = store.import_backup(&backup,ImportContext {
                    live_targets: Default::default(),active_chats:Default::default(),message_cap:Some(500)
                }).unwrap();
                assert!(!store.has_task_evidence("fixture"));
                assert!(panel().retained_task().is_none());
            }
            "replace" => {
                let old=store.read().unwrap().remove(0);
                let mut replacement=old.clone();
                replacement["messages"] = json!([user("different","continue")]);
                store.save(replacement,Some(&old)).unwrap();
                assert!(!store.has_task_evidence("fixture"));
                assert!(panel().retained_task().is_none());
            }
            "delete" => {
                let old=store.read().unwrap().remove(0);
                store.delete("fixture").unwrap();
                assert!(!store.has_task_evidence("fixture"));
                store.save(old,None).unwrap();
                assert!(panel().retained_task().is_none());
            }
            "concurrent" => {
                if !store.read().unwrap().is_empty() { store.delete("fixture").unwrap(); }
                let mut rows = vec![user("b3","Use batch B3"),assistant("b3-a"),
                    user("b4","Change batch to B4"),assistant("b4-a")];
                for i in 0..248 {
                    rows.push(user(&format!("base-u-{i}"),"continue"));
                    rows.push(assistant(&format!("base-a-{i}")));
                }
                let base = json!({"id":"fixture","title":"fixture","agentId":"catty","scope":scope.record(),"updatedAt":1,"messages":rows});
                store.save(base.clone(),None).unwrap();
                let mut first=LiveChatSession::from_record(base.clone()).unwrap();
                first.messages=first.open_messages();
                let mut second=LiveChatSession::from_record(base).unwrap();
                second.messages=second.open_messages();
                append(&mut first,"winner",2);
                save(&mut first);
                assert_eq!(panel().retained_task().unwrap().lines().last().unwrap(),"Subsequent user request: Change batch to B4");
                append(&mut second,"stale",1);
                save(&mut second);
                let task=panel().retained_task().unwrap();
                assert!(task.contains("Use batch B3") && task.ends_with("Change batch to B4"),"{task}");
                assert!(!task.ends_with("Use batch B3"),"stale overlap must not turn B3 into a later restoration");
                let saved=store.read().unwrap().remove(0);
                assert!(saved["messages"].as_array().unwrap().iter().any(|m|m["id"]=="winner-u-0"));
                assert!(saved["messages"].as_array().unwrap().iter().any(|m|m["id"]=="stale-u-0"));
            }
            _ => panic!("invalid test mode"),
        }
    }

    #[::core::prelude::v1::test]
    fn inserted_follow_up_keeps_its_position_after_save_and_reload() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let scope = ChatScope::from_tab("local");
        let base = json!({
            "id":"fixture", "agentId":"codex", "title":"Example", "updatedAt":1,
            "scope":scope.record(), "messages":[
                {"id":"initial","timestamp":1,"content":"first","role":"user"},
                {"id":"opaque","timestamp":2,"content":"metadata","role":"system","custom":true},
                {"id":"assistant","timestamp":3,"content":"answer","role":"assistant"},
            ]
        });
        store.save(base.clone(), None).unwrap();
        let mut session = LiveChatSession::from_record(base.clone()).unwrap();
        session.messages = session.open_messages();
        session.messages.insert(1, LiveChatMessage::new(
            AiMessageRole::User, "steer".into(), "change direction".into(),
        ));
        let mut panel = LiveAiPanelRuntime {
            active_session_id: Some(session.id.clone()),
            history_store: Some(ChatSessionStore::new(dir.path().into())),
            sessions: vec![session].into(),
            ..Default::default()
        };
        panel.reply.cancel = Some(Default::default());
        store.rename("fixture", "During reply").unwrap();
        panel.hydrate();
        Arc::make_mut(&mut panel.sessions)[0].save(&store, &scope, None, &Default::default()).unwrap();
        let [saved]: [Value; 1] = store.read().unwrap().try_into().unwrap();
        assert_eq!(saved["title"], "During reply");
        assert_eq!(saved["messages"][1], base["messages"][1]);
        let reopened = LiveChatSession::from_record(saved).unwrap().open_messages();
        let order: Vec<_> = reopened.iter().map(|message| message.id.as_str()).collect();
        assert_eq!(order, ["initial", "steer", "assistant"]);
        assert_eq!(reopened[1].content, "change direction");
    }

    #[::core::prelude::v1::test]
    fn late_reply_after_deletion_survives_only_as_a_recovery_copy() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let scope = ChatScope::from_tab("local");
        let base = json!({"id":"original","agentId":"catty","title":"Example","updatedAt":1,
            "scope":scope.record(),"messages":[{"id":"one","timestamp":1,"content":"draft","role":"user"}]});
        store.save(base.clone(), None).unwrap();
        let mut session = LiveChatSession::from_record(base.clone()).unwrap();
        session.messages = session.open_messages();
        ChatSessionStore::new(dir.path().into()).delete("original").unwrap();
        let tail = "迟到回复\nlast byte!";
        session.messages.push(LiveChatMessage::new(AiMessageRole::Assistant, "two".into(), tail.into()));
        let error = session.save(&store, &scope, None, &Default::default()).unwrap_err();
        assert!(error.contains("deleted in another window"));
        assert_eq!(session.stored.as_deref(), Some(&base));
        let messages = session.record(&scope)["messages"].clone();
        assert_eq!(messages[0]["content"], "draft");
        assert_eq!(messages[1]["content"], tail);
        let path = error.split_once("Local copy: ").unwrap().1;
        let [copy]: [Value; 1] = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(copy["id"].as_str().unwrap().starts_with("ai-sess-"));
        assert_eq!(copy["messages"].as_array().unwrap().len(), 2);
        assert_eq!(copy["messages"][0], base["messages"][0]);
        assert_eq!(copy["messages"][1]["id"], "two");
        assert_eq!(copy["messages"][1]["role"], "assistant");
        assert_eq!(copy["messages"][1]["content"], tail);
        assert!(ChatSessionStore::new(dir.path().into()).read().unwrap().is_empty());
    }

    #[::core::prelude::v1::test]
    fn failed_chat_save_keeps_a_recoverable_copy_without_replacing_the_source() {
        use crate::runtime::vault_runtime::chat_backup::ImportContext;
        let dir = tempfile::tempdir().unwrap();
        let store = ChatSessionStore::new(dir.path().into());
        let scope = ChatScope::from_tab("local");
        let base = json!({"id":"original","agentId":"catty","title":"Example","updatedAt":1,
            "scope":scope.record(),"messages":[{"id":"one","timestamp":1,"content":"original","role":"user"}]});
        store.save(base.clone(), None).unwrap();
        let mut session = LiveChatSession::from_record(base.clone()).unwrap();
        session.messages = session.open_messages();
        session.messages.push(LiveChatMessage::new(AiMessageRole::Assistant,"two".into(),"unsaved reply".into()));
        let mut other = base.clone();
        other["messages"][0]["content"] = "external".into();
        store.save(other.clone(), Some(&base)).unwrap();
        let error = session.save(&store, &scope, None, &Default::default()).unwrap_err();
        let path = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.path())
            .find(|p| p.file_name().unwrap().to_string_lossy().starts_with("chat-conflict-")).unwrap();
        assert!(error.contains(&*path.to_string_lossy()));
        assert_eq!(session.stored.as_deref(), Some(&base));
        drop(session);
        let reopened = ChatSessionStore::new(dir.path().into());
        assert_eq!(reopened.read().unwrap(), [other.clone()]);
        assert_eq!(reopened.import_backup(&path, ImportContext {
            live_targets: ["local".to_string()].into(), active_chats: Default::default(), message_cap: None,
        }).unwrap(), 1);
        let rows = reopened.read().unwrap();
        assert!(rows.contains(&other));
        let copy = rows.iter().find(|row| row["id"] != "original").unwrap();
        assert_eq!(copy["messages"][1]["content"], "unsaved reply");
    }

    #[::core::prelude::v1::test]
    fn failed_chat_save_keeps_each_reply_when_the_backup_directory_is_unavailable() {
        let blocked = tempfile::NamedTempFile::new().unwrap();
        let store = ChatSessionStore::new(blocked.path().into());
        let scope = ChatScope::from_tab("local");
        let queue = recovery::Queue::default();
        for id in ["first", "second"] {
            let mut session = LiveChatSession::from_record(json!({
                "id":id,"title":id,"agentId":"catty","externalSessionId":"external",
                "scope":scope.record(),"updatedAt":1,"messages":[]
            })).unwrap();
            session.messages.push(LiveChatMessage::new(AiMessageRole::Assistant, "reply".into(), id.into()));
            let error = session.save(&store, &scope, None, &queue).unwrap_err();
            assert!(error.contains("Backup failed") && !error.contains("Local copy:"));
        }
        let copies = queue.lock();
        assert_eq!(copies.len(), 2);
        assert_ne!(copies[0]["id"], copies[1]["id"]);
        for (copy, id) in copies.iter().zip(["first", "second"]) {
            assert_ne!(copy["id"], id);
            assert!(copy.get("externalSessionId").is_none());
            assert_eq!(copy["messages"][0]["content"], id);
        }
    }

    #[::core::prelude::v1::test]
    fn disk_projection_keeps_original_record_and_reuses_uncut_tool_group() {
        let source = Arc::new(json!({"messages":[
            {"id":"a","role":"assistant","toolCalls":[{"id":"call"}]},
            {"id":"b","role":"tool","toolResults":[{"toolCallId":"call"}]},
            {"id":"c","role":"user","content":"tail"}
        ],"contextCompaction":{"compactedMessageCount":2,"summary":"keep"}}));
        let uncut = LiveChatSession::disk_projection(source.clone(), Some(2));
        assert!(Arc::ptr_eq(&source, &uncut));
        let trimmed = LiveChatSession::disk_projection(source.clone(), Some(1));
        assert_eq!(trimmed["messages"].as_array().unwrap().len(), 1);
        assert_eq!(trimmed["messages"][0]["id"], "c");
        assert_eq!(trimmed["contextCompaction"]["compactedMessageCount"], 0);
        assert_eq!(trimmed["contextCompaction"]["summary"], "keep");
        assert_eq!(source["messages"].as_array().unwrap().len(), 3);
    }

    #[::core::prelude::v1::test]
    fn saves_move_the_summary_boundary_by_each_actual_cut_only() {
        let scope = ChatScope::from_tab("local");
        let user = |i: usize| json!({"role":"user","id":i.to_string(),"content":"note","timestamp":i});
        for (covered, memory, disk) in [(484, 483, 183), (1, 0, 0), (999, 499, 199)] {
            let dir = tempfile::tempdir().unwrap();
            let store = ChatSessionStore::new(dir.path().into());
            let mut rows: Vec<_> = (0..500).map(user).collect();
            // The nominal 500- and 200-row cuts both land on tool results.
            for i in [1, 301] {
                rows[i] = json!({"role":"assistant","id":i.to_string(),"content":"",
                    "toolCalls":[{"id":i.to_string(),"name":"list_attachments","arguments":{}}]});
                rows[i + 1] = json!({"role":"tool","id":(i+1).to_string(),"content":"",
                    "toolResults":[{"toolCallId":i.to_string(),"content":"ok"}]});
            }
            let record = json!({"id":"chat","scope":scope.record(),"messages":rows,
                "contextCompaction":{"summary":"prior","compactedMessageCount":covered}});
            store.save(record.clone(), None).unwrap();
            let mut session = LiveChatSession::from_record(record).unwrap();
            session.messages = session.open_messages();
            for (start, live_count, saved_count) in [(500, memory, disk),
                (502, (memory - 3).max(0), (disk - 3).max(0))] {
                for i in start..start + 2 {
                    session.messages.push(LiveChatMessage::from_record(&user(i)).unwrap());
                }
                session.save(&store, &scope, None, &Default::default()).unwrap();
                let live = session.source.as_ref().unwrap();
                let saved = store.read().unwrap().remove(0);
                assert_eq!(live["contextCompaction"]["compactedMessageCount"], live_count);
                assert_eq!(saved["contextCompaction"]["compactedMessageCount"], saved_count);
                assert_eq!(session.stored.as_deref(), Some(&saved));
                assert_eq!(live["messages"][0]["id"], if start == 500 { "1" } else { "4" });
                assert_eq!(saved["messages"][0]["id"], if start == 500 { "301" } else { "304" });
                let cold = LiveChatSession::from_record(saved).unwrap();
                assert!(cold.live_summary_digest.is_none());
            }
        }
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn undo_preserves_compacted_history_and_pairs_reused_tool_ids() {
        let mut record = json!({"messages":[
            {"role":"assistant","toolCalls":[{"id":"same"}]},
            {"role":"tool","toolResults":[{"toolCallId":"same"}]},
            {"role":"assistant","toolCalls":[{"id":"same"}]},
            {"role":"user","content":"later"}]});
        assert_eq!(undo_boundary(&record), None);
        record["messages"][2]["toolResults"] = json!([{"toolCallId":"same"}]);
        assert_eq!(undo_boundary(&record), Some(3));
        record["contextCompaction"] = json!({"compactedMessageCount":4});
        assert_eq!(undo_boundary(&record), None);
    }
}

#[cfg(test)]
mod tool_result_persistence_tests {
    use super::*;
    use netcatty_chat_ui::ai::tool_artifacts::{parse_vault_tool_artifact, VaultToolArtifact};

    #[::core::prelude::v1::test]
    fn passive_cards_round_trip_with_the_message_without_changing_text() {
        let mut message = LiveChatMessage::new(AiMessageRole::Assistant, "m".into(), "answer".into());
        let view = json!({"kind":"view","content":{"id":"a","kind":"Stack","props":{}},"actions":[]});
        message.plugin_views.push(Arc::from(view.to_string()));
        let mut row = message.record(None, 7);
        assert_eq!(row["content"], "answer");
        let restored = LiveChatMessage::from_record(&row).unwrap();
        assert_eq!(restored.plugin_views, message.plugin_views);
        row["pluginViews"] = json!(["x".repeat(256 * 1024 + 1)]);
        assert!(LiveChatMessage::from_record(&row).unwrap().plugin_views.is_empty());
        row["role"] = json!("user");
        row["pluginViews"] = json!([view.to_string()]);
        assert!(LiveChatMessage::from_record(&row).unwrap().plugin_views.is_empty());
    }

    #[::core::prelude::v1::test]
    fn saved_scripts_runs_list_result_restores_its_artifact_card() {
        let call = LiveToolCall {
            display_owner: None,
            id: "call-runs".into(),
            tool_name: "scripts_runs_list".into(),
            result_tool_name: Some("scripts_runs_list".into()),
            command: String::new(),
            frozen_review_command: None,
            output: Some(r#"{"ok":true,"runs":[{"runId":"run-1","status":"running"}]}"#.into()),
            status: AiToolCallStatus::Completed,
            expanded: false,
            command_expanded: false,
            command_copied: false,
            result_in_separate_row: false,
        };
        let saved = call.saved_result();
        assert_eq!(saved["content"], call.output.as_deref().unwrap());

        let mut restored = LiveToolCall {
            output: None,
            result_in_separate_row: false,
            ..call.clone()
        };
        restored.restore_result(&saved);
        assert_eq!(
            parse_vault_tool_artifact("scripts_runs_list", restored.output.as_deref().unwrap()),
            Some(VaultToolArtifact::ScriptRuns { count: 1 })
        );
    }

    #[::core::prelude::v1::test]
    fn record_without_content_restores_as_before() {
        let mut restored = LiveToolCall {
            display_owner: None,
            id: "call-old".into(),
            tool_name: "scripts_runs_list".into(),
            result_tool_name: None,
            command: String::new(),
            frozen_review_command: None,
            output: None,
            status: AiToolCallStatus::Completed,
            expanded: false,
            command_expanded: false,
            command_copied: false,
            result_in_separate_row: false,
        };
        restored.restore_result(&json!({"toolCallId":"call-old","isError":false}));
        assert_eq!(restored.output, None);
    }
}
