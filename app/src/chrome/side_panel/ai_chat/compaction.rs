//! Manual Catty compression preserves the visible transcript and its tool-result boundaries.
use super::*;
use crate::runtime::terminal_runtime::visible_jobs::PollReplay;
use netcatty_transport::{AiStoredExchange, AiToolSpec};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::Duration;

const PROMPT: &str = "You are summarizing a long Netcatty agent conversation so it can continue without exceeding the model context window.\n\nCreate a concise but complete summary that preserves:\n- the user's current goal and requirements\n- important decisions and constraints\n- terminal hosts, paths, commands, files, errors, and results that still matter\n- what has already been tried\n- unresolved tasks or blockers\n\nDo not add new advice. Only summarize what happened.";

fn message(role: &str, content: String) -> AiMessage {
    AiMessage {
        exchanges: Vec::new(),
        provider_continuation: None,
        role: role.into(),
        content,
        files: Vec::new(),
        tool_call_id: None,
        name: None,
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn sanitize(value: &Value) -> Value {
    match value {
        Value::Object(obj) => Value::Object(
            obj.iter()
                .filter(|(key, _)| key.as_str() != "providerOptions")
                .map(|(k, v)| {
                    let value = if matches!(
                        k.as_str(),
                        "base64Data" | "dataUrl" | "file_data" | "image" | "data"
                    ) {
                        json!("[redacted payload]")
                    } else {
                        sanitize(v)
                    };
                    (k.clone(), value)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(sanitize).collect()),
        other => other.clone(),
    }
}

fn same_scope(record: &Value, scope: &ChatScope) -> bool {
    record["scope"]["type"] == scope.kind()
        && record["scope"]["targetId"] == json!(scope.target)
}

fn exchanges_for_model(
    message: &LiveChatMessage,
    offered: &[AiToolSpec],
    polls: &mut PollReplay,
) -> Vec<AiStoredExchange> {
    let mut exchanges = Vec::new();
    if message.role != AiMessageRole::Assistant {
        return exchanges;
    }
    for call in &message.tool_calls {
        if call.id.trim().is_empty()
            || (call.id.starts_with("local-") && call.tool_name.starts_with("plugin_"))
            || call.result_tool_name.as_ref().is_some_and(|n| n != &call.tool_name)
            || !offered.iter().any(|s| s.name == call.tool_name && !s.is_write_tool)
            || !matches!(
                call.status,
                AiToolCallStatus::Completed | AiToolCallStatus::Error | AiToolCallStatus::Denied
            )
        {
            continue;
        }
        let Some(body) = call.output.as_ref().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Ok(mut arguments @ Value::Object(_)) = serde_json::from_str::<Value>(&call.command) else {
            continue;
        };
        let result = if call.tool_name == "terminal_poll" {
            let Some(safe) = polls.redact(&arguments, body) else { continue };
            safe
        } else if call.tool_name.starts_with("plugin_") {
            // Electron persisted inline previews on the tool result. Apply the
            // same privacy boundary to follow-up turns and summaries as live calls.
            let Some(safe) = plugin_cards::history::for_model(body) else { continue };
            netcatty_domain::model_redaction::redact_result(&safe)
        } else {
            netcatty_domain::model_redaction::redact_result(body)
        };
        netcatty_domain::model_redaction::redact_value(&mut arguments);
        exchanges.push(AiStoredExchange {
            id: call.id.clone(),
            name: call.tool_name.clone(),
            arguments,
            result,
            is_error: call.status != AiToolCallStatus::Completed,
        });
    }
    exchanges
}

fn summarize_input(rows: &[Value], offered: &[AiToolSpec]) -> String {
    let mut polls = PollReplay::default();
    LiveChatSession::paired_messages(rows).iter()
        .enumerate()
        .filter_map(|(i, m)| {
            if m.catty_input_rejected { return None; }
            let role = match m.role {
                AiMessageRole::User => "user",
                AiMessageRole::Assistant => "assistant",
                AiMessageRole::Tool => return None,
            };
            let mut parts = vec![m.content.clone()];
            for pair in exchanges_for_model(m, offered, &mut polls) {
                let result = serde_json::from_str::<Value>(&pair.result)
                    .unwrap_or_else(|_| Value::String(pair.result));
                parts.push(sanitize(&json!({
                    "toolCalls":[{"id":pair.id,"name":pair.name,"arguments":pair.arguments}],
                    "toolResults":[{"toolCallId":pair.id,"toolName":pair.name,"content":result,"isError":pair.is_error}]
                })).to_string());
            }
            for file in &m.files {
                parts.push(format!(
                    "[redacted file payload: filename={}, mediaType={}]",
                    file.file.filename, file.file.media_type
                ));
            }
            if parts.iter().all(|s| s.trim().is_empty()) {
                return None;
            }
            Some(format!(
                "<message index=\"{}\" role=\"{role}\">\n{}\n</message>",
                i + 1,
                xml(&manager_titles::redact(&parts.join("\n")))
            ))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn configuration(panel: &LiveAiPanelRuntime) -> Option<Value> {
    let provider = panel.active_provider()?;
    let model = panel.active_model_id();
    Some(json!([provider.continuation_source(&model), provider.endpoint(&model),
        format!("{:?}", provider.provider_kind(&model)), provider.responses_config(&model).is_some()]))
}

fn bind(config: &Option<Value>, digest: [u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update(digest).chain_update(config.as_ref().unwrap_or(&Value::Null).to_string()).finalize().into()
}

pub(super) fn replay(
    rt: &LiveAiPanelRuntime,
    user_id: &str,
    offered: &[netcatty_transport::AiToolSpec],
) -> Vec<AiMessage> {
    let record = rt.active_record();
    let scoped = record.as_ref().is_some_and(|r| same_scope(r, &rt.scope));
    let mut history = Vec::new();
    let stored = record.as_deref().filter(|r| r["contextCompaction"].is_object());
    let count = stored
        .and_then(|r| r["contextCompaction"]["compactedMessageCount"].as_u64())
        .and_then(|n| usize::try_from(n).ok());
    let covered: HashSet<_> = stored
        .and_then(|r| r["messages"].as_array())
        .into_iter()
        .flatten()
        .take(count.unwrap_or(usize::MAX))
        .filter_map(|m| m["id"].as_str())
        .collect();
    let compact = stored.filter(|_| scoped).and_then(|r| {
        let summary = r["contextCompaction"]["summary"].as_str()?;
        let session = rt.sessions.iter().find(|s| Some(&s.id) == rt.active_session_id.as_ref())?;
        let config = configuration(rt);
        let digest = bind(&config, netcatty_catty_core::stored_summary_digest(r)?);
        let trusted = session.live_summary_digest == Some(digest)
            || (config.is_some() && rt.history_store.as_ref().is_some_and(|store| store.authentic_summary(r, digest)));
        trusted.then_some(summary)
    });
    if let Some(summary) = compact {
        history.push(message("user",format!("[Previous conversation summary]\n\n{summary}\n\n[Continue with the recent messages below.]")));
        history.push(message("assistant","I understand the previous conversation summary and will continue from the recent messages.".into()));
    }
    let offered = if scoped { offered } else { &[] };
    let mut polls = PollReplay::default();
    for m in &rt.reply.messages {
        if m.role == AiMessageRole::Tool || m.catty_input_rejected {
            continue;
        }
        if covered.contains(m.id.as_str()) {
            // Fall back to ordinary budgeted text, never the covered tools or provider state.
            if compact.is_none() && (!m.content.trim().is_empty() || !m.files.is_empty()) {
                let role = if m.role == AiMessageRole::User { "user" } else { "assistant" };
                history.push(message(role, attachments::prompt_with_files(&m.content, &m.files, false)));
            }
            continue;
        }
        let mut exchanges = exchanges_for_model(m, offered, &mut polls);
        let complete_separate = m.tool_calls.len() == exchanges.len()
            && m.tool_calls.iter().all(|c| c.result_in_separate_row);
        // Newer native rows hold their final answer after the tool results; Electron keeps separate assistant rows.
        if !exchanges.is_empty()
            && !complete_separate
            && !m.content.is_empty()
            && m.provider_continuation.is_none()
        {
            let mut tools = message("assistant", String::new());
            tools.exchanges = std::mem::take(&mut exchanges);
            history.push(tools);
        }
        let mut continuation = m.provider_continuation.clone();
        if !m.tool_calls.is_empty() && !complete_separate {
            if let Some(parts) = continuation
                .as_mut()
                .and_then(|v| v["reasoningParts"].as_array_mut())
            {
                parts.retain(|p| !p["providerOptions"]["anthropic"]["signature"].is_string());
            }
        }
        if exchanges.is_empty()
            && m.content.trim().is_empty()
            && m.files.is_empty()
            && continuation.is_none()
        {
            continue;
        }
        let current = m.id == user_id;
        history.push(AiMessage {
            exchanges,
            provider_continuation: continuation,
            files: if current {
                m.files
                    .iter()
                    .filter(|f| !f.inline())
                    .map(|f| f.file.as_ref().clone())
                    .collect()
            } else {
                Vec::new()
            },
            role: if m.role == AiMessageRole::User {
                "user"
            } else {
                "assistant"
            }
            .into(),
            content: attachments::prompt_with_files(&m.content, &m.files, current),
            tool_call_id: None,
            name: None,
        });
    }
    history
}

pub(super) fn available(rt: &LiveAiPanelRuntime, agent: AiAgentKind) -> bool {
    rt.visible_agent(agent).0 == AiAgentKind::Catty
        && rt.active_session_id.is_some()
        && !rt.is_streaming()
        && rt.active_provider().is_some()
        && !rt.active_model_id().trim().is_empty()
}

pub(super) fn start(
    rt: Arc<Mutex<LiveAiPanelRuntime>>,
    agent: AiAgentKind,
    service: Arc<CattyAiService>,
    read_tools: Option<&crate::shell::ai_context::ReadToolBridge>,
    prompt: Option<netcatty_transport::ai::system_prompt::SystemPromptContext>,
    mode: TransportPermissionMode,
    cx: &mut App,
) {
    use netcatty_transport::ai::system_prompt::{build_system_prompt, SystemPromptContext, SystemPromptScope};
    let (record, stored, cut, scoped, cancel, request, store, identity, mut meter) = {
        let mut panel = rt.lock();
        panel.close_popovers();
        panel.settings_mtime = None;
        panel.refresh_providers_from_settings();
        if panel.visible_agent(agent).0 == AiAgentKind::Catty && panel.active_provider().is_none() {
            panel.keep_composer = true;
            panel.panel_command_note = Some(netcatty_ui::i18n::Messages::current(cx).text("ai.chat.selectProviderAndModel").into());
            drop(panel);
            cx.refresh_windows();
            return;
        }
        if !available(&panel, agent) {
            return;
        }
        if let Err(error) = manager_titles::sync_privacy_to_service(&panel, &service) {
            panel.panel_command_note = Some(error);
            drop(panel);
            cx.refresh_windows();
            return;
        }
        let Some(record) = panel.active_record() else {
            return;
        };
        let Some(rows) = record["messages"].as_array() else {
            return;
        };
        let stored=panel.sessions.iter().find(|s| Some(&s.id)==panel.active_session_id.as_ref()).and_then(|s|s.stored.clone()).unwrap_or_else(||record.clone());
        let cut = netcatty_catty_core::compaction_split(rows);
        if cut == 0 {
            return;
        }
        let Some(provider) = panel.active_provider() else {
            return;
        };
        let model = panel.active_model_id();
        let config = &provider.config;
        let Some(store) = panel.history_store.clone() else {
            return;
        };
        if !stored["id"].as_str().is_some_and(|id| store.read_one(id).is_ok_and(|row| row.as_ref() == Some(stored.as_ref()))) {
            panel.panel_command_note = Some("Chat changed. Reopen History before summarizing.".into());
            drop(panel);
            cx.refresh_windows();
            return;
        }
        let scoped = same_scope(&record, &panel.scope);
        let offered = read_tools
            .filter(|_| scoped)
            .map(|bridge| bridge.offered_tools(prompt.as_ref()))
            .unwrap_or_default();
        let mut request = AiTurnRequest {
            user_goal: None,
            context_budget: None,
            anthropic_history: None,
            responses_config: provider.responses_config(&model),
            reasoning: None,
            provider: provider.provider_kind(&model),
            api_key: String::new(),
            base_url: provider.endpoint(&model),
            model,
            system_prompt: Some(PROMPT.into()),
            messages: vec![message(
                "user",
                format!(
                    "Summarize this earlier conversation context for the next model turn:\n\n{}",
                    summarize_input(&rows[..cut], &offered)
                ),
            )],
            tools: Vec::new(),
            permission_mode: TransportPermissionMode::Observer,
            temperature: Some(0.),
            max_tokens: Some(1600),
            max_steps: Some(1),
            command_timeout_secs: None,
            idle_timeout_secs: Some(90),
            extra_headers: Default::default(),
        };
        // The summary call has its own instructions and no tools. The ring
        // measures what the following Catty turn would receive instead.
        let meter = AiTurnRequest {
            messages: vec![],
            tools: offered,
            system_prompt: Some(build_system_prompt(&prompt.unwrap_or(SystemPromptContext {
                scope_type: SystemPromptScope::Global, scope_label: None,
                hosts: Vec::new(), permission_mode: mode, web_search_enabled: false,
                user_skills_context: None, plugin_context: None,
            }))),
            ..request.clone()
        };
        request.api_key = provider.credential(&request.model);
        request.extra_headers = config.custom_headers.clone().unwrap_or_default().into_iter().collect();
        opencode_headers(
            &request.base_url,
            panel.active_session_id.as_deref(),
            &mut request.extra_headers,
        );
        let cancel = CancellationToken::new();
        panel.reply.cancel = Some(cancel.clone());
        panel.compacting = true;
        (record, stored, cut, scoped, cancel, request, store, configuration(&panel), meter)
    };
    let (tx, rx) = async_channel::bounded(1);
    let worker = cancel.child_token();
    crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
        let work = async {
            let request = tokio::task::spawn_blocking(move || resolve_chat_credentials(request))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            let stream = service
                .stream_turn_with_executor(request, worker.clone(), None)
                .await
                .map_err(|e| e.to_string())?;
            let mut output = String::new();
            while let Ok(chunk) = stream.recv().await {
                match chunk {
                    AiStreamChunk::TextDelta(text) => output.push_str(&text),
                    AiStreamChunk::Error(e) | AiStreamChunk::MessageError(e) => return Err(e),
                    AiStreamChunk::OutputLimitReached => return Err("The summary reached the model output limit and is incomplete.".into()),
                    AiStreamChunk::Done => return Ok(output.trim().to_owned()),
                    _ => {}
                }
            }
            Err("The summary stream ended before completion.".to_owned())
        };
        let result = tokio::time::timeout(Duration::from_secs(90), work)
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        worker.cancel();
        let _ = tx.send(result).await;
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let Ok(result) = rx.recv().await else { return };
        if cancel.is_cancelled() {
            return;
        }
        let mut panel = rt.lock();
        panel.compacting = false;
        panel.reply.cancel = None;
        let id = record["id"].as_str().unwrap_or_default();
        let result = result.and_then(|summary| {
            if summary.is_empty() {
                return Ok(());
            }
            let saved_rows=stored["messages"].as_array().map_or(0,Vec::len);
            let omitted=record["messages"].as_array().map_or(0,Vec::len).saturating_sub(saved_rows);
            let digest = netcatty_catty_core::summary_digest(&record, cut, &summary)
                .filter(|_| scoped).map(|hash| bind(&identity, hash));
            let durable = digest.filter(|_| omitted == 0 && identity.is_some()
                && record["messages"].as_array().and_then(|m|m.get(..cut)) == stored["messages"].as_array().and_then(|m|m.get(..cut)));
            let updated = store
                .save_compaction(&stored, cut.saturating_sub(omitted), &summary, durable)
                .map_err(|e| e.to_string())?;
            let mut full=updated.clone();
            if omitted>0 {
                full["contextCompaction"]["compactedMessageCount"]=cut.into();
                let mut messages=record["messages"].as_array().and_then(|rows|rows.get(..omitted)).unwrap_or_default().to_vec();
                if let Some(rows)=updated["messages"].as_array(){messages.extend_from_slice(rows);}
                full["messages"]=Value::Array(messages);
            }
            if let Some(mut fresh) = LiveChatSession::from_record(full) {
                fresh.stored=Some(Arc::new(updated));
                fresh.live_summary_digest = digest;
                if panel.active_session_id.as_deref() == Some(id) {
                    panel.reply.messages = fresh.open_messages();
                }
                if let Some(session) = Arc::make_mut(&mut panel.sessions).iter_mut().find(|s| s.id == id) {
                    *session = fresh;
                }
            }
            Ok(())
        });
        if let Err(err) = result {
            panel.panel_command_note = Some(err);
        } else if panel.active_session_id.as_deref() == Some(id) && configuration(&panel) == identity {
            meter.messages = replay(&panel, "", &meter.tools);
            panel.replace_compacted_reading(&meter);
        }
        drop(panel);
        let _ = cx.update(|cx| cx.refresh_windows());
    })
    .detach();
    cx.refresh_windows();
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn old_plugin_previews_and_button_arguments_stay_out_of_followups_and_summaries() {
        let name = "plugin_abcdef_report";
        let rows = vec![
            json!({"id":"a","role":"assistant","toolCalls":[{"id":"one","name":name,"arguments":{}}]}),
            json!({"id":"b","role":"tool","toolResults":[{"toolCallId":"one","toolName":name,
                "content":{"count":8,"_netcattyArtifact":{"rows":[["private"]],"openAction":{"args":{"key":"internal"}}}}}]}),
        ];
        let offered = [AiToolSpec {name:name.into(), description:String::new(),parameters_schema:json!({}), is_write_tool:false}];
        let messages = LiveChatSession::paired_messages(&rows);
        let pairs = exchanges_for_model(&messages[0], &offered, &mut PollReplay::default());
        assert_eq!(pairs[0].result,r#"{"count":8}"#);
        let summary = summarize_input(&rows,&offered);
        assert!(summary.contains("count"));
        assert!(!summary.contains("private") && !summary.contains("internal"));
        assert!(messages[1].tool_calls[0].output.as_ref().unwrap().contains("private"));
    }

    #[::core::prelude::v1::test]
    fn unverified_summary_replays_text_without_reopening_covered_tools() {
        let record = json!({"id":"chat","scope":{"type":"terminal","targetId":"origin"},
            "contextCompaction":{"summary":"opaque fragment","compactedMessageCount":3},
            "messages":[
                {"id":"a","role":"user","content":"first"},
                {"id":"b","role":"assistant","content":"ordinary answer",
                    "providerContinuation":{"reasoningParts":[{"text":"opaque fragment"}]},
                    "toolCalls":[{"id":"old","name":"list_attachments","arguments":{}}]},
                {"id":"c","role":"tool","toolResults":[{"toolCallId":"old","content":"opaque fragment"}]},
                {"id":"d","role":"user","content":"recent"},
                {"id":"e","role":"assistant","toolCalls":[{"id":"new","name":"list_attachments","arguments":{}}],
                    "toolResults":[{"toolCallId":"new","content":"recent result"}]},
                {"id":"f","role":"user","content":"continue"}
            ]});
        let tools = crate::shell::ai_context::specs();
        let mut panel = LiveAiPanelRuntime::default();
        panel.active_session_id = Some("chat".into());
        panel.scope = ChatScope::from_tab("origin");
        let session = LiveChatSession::from_record(record.clone()).unwrap();
        panel.reply.messages = session.open_messages();
        Arc::make_mut(&mut panel.sessions).push(session);
        let history = replay(&panel, "f", &tools);
        assert_eq!(history[0].content, "first");
        assert_eq!(history[1].content, "ordinary answer");
        assert!(history[1].provider_continuation.is_none());
        assert_eq!(history[2].content, "recent");
        assert_eq!(history.last().unwrap().content, "continue");
        let pairs: Vec<_> = history.iter().flat_map(|m| &m.exchanges).collect();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].id, "new");
        assert_eq!(*panel.active_record().unwrap(), record);

        Arc::make_mut(&mut panel.sessions)[0].live_summary_digest =
            netcatty_catty_core::stored_summary_digest(&record).map(|d| bind(&None, d));
        assert!(replay(&panel, "f", &tools)[0].content.contains("[Previous conversation summary]"));
        panel.scope = ChatScope::from_tab("elsewhere");
        assert_eq!(replay(&panel, "f", &tools)[0].content, "first");
        panel.scope = ChatScope::from_tab("origin");
        for (path, value) in [
            ("/contextCompaction/summary", json!("replacement")),
            ("/contextCompaction/compactedMessageCount", json!(4)),
            ("/contextCompaction/compactedMessageCount", json!(999)),
            ("/messages/1/content", json!("edited")),
        ] {
            let mut changed = record.clone();
            *changed.pointer_mut(path).unwrap() = value;
            Arc::make_mut(&mut panel.sessions)[0].source = Some(Arc::new(changed));
            assert_eq!(replay(&panel, "f", &tools)[0].content, "first");
        }
    }

    #[::core::prelude::v1::test]
    fn summary_and_replay_require_owned_contiguous_polls() {
        let mut rows = vec![json!({"role":"user","id":"u","content":"question"})];
        for (id, job, offset, output, truncated) in [
            ("first", "a", 0, "--pwd 'one\n", false),
            ("missing", "b", 11, "unowned\n", false),
            ("gap", "a", 20, "skipped\n", false),
            ("cut", "a", 11, "clipped\n", true),
            ("wrong", "a", 11, "mismatch\n", false),
            ("last", "a", 11, "two'\nvisible\n", false),
        ] {
            let owner = if id == "wrong" { "c" } else { job };
            rows.push(json!({"id":id,"role":"assistant","toolCalls":[{"id":id,
                "name":"terminal_poll","arguments":{"jobId":owner,"offset":offset}}]}));
            rows.push(json!({"id":format!("r-{id}"),"role":"tool","content":"raw tool row",
                "toolResults":[{"toolCallId":id,"toolName":"terminal_poll","content":{
                    "jobId":job,"output":output,"nextOffset":offset+output.len(),
                    "outputBaseOffset":0,"outputTruncated":truncated}}]}));
        }
        for (id, name, arguments) in [
            ("unknown-owner", "terminal_poll", json!({})),
            ("wrong-name", "terminal_start", json!({"jobId":"z"})),
        ] {
            rows.push(json!({"id":id,"role":"assistant",
                "toolCalls":[{"id":id,"name":"terminal_poll","arguments":arguments}],
                "toolResults":[{"toolCallId":id,"toolName":name,"content":{
                    "jobId":"z","output":"unowned\n","nextOffset":8,
                    "outputBaseOffset":0,"outputTruncated":false}}]}));
        }
        let tools = [AiToolSpec {
            name: "terminal_poll".into(),
            description: String::new(),
            parameters_schema: json!({}),
            is_write_tool: false,
        }];
        let mut panel = LiveAiPanelRuntime::default();
        panel.scope = ChatScope::from_tab("origin");
        panel.active_session_id = Some("chat".into());
        let session = LiveChatSession::from_record(json!({"id":"chat","messages":rows,
            "scope":{"type":"terminal","targetId":"origin"}})).unwrap();
        panel.reply.messages = session.open_messages();
        Arc::make_mut(&mut panel.sessions).push(session);
        let history = replay(&panel, "next", &tools);
        let pairs: Vec<_> = history.iter().flat_map(|m| &m.exchanges).collect();
        assert_eq!(pairs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["first", "last"]);
        let summary = summarize_input(&rows, &tools);
        assert_eq!(summary.matches("toolCallId").count(), 2);
        for text in [summary, json!(pairs).to_string()] {
            assert!(text.contains("visible"));
            for omitted in ["raw tool row", "one", "two", "unowned", "skipped", "clipped", "mismatch"] {
                assert!(!text.contains(omitted));
            }
        }
        assert!(!summarize_input(&rows[3..], &tools).contains("visible"));
        assert!(!summarize_input(&rows, &[]).contains("terminal_poll"));
    }

    #[::core::prelude::v1::test]
    fn replay_uses_paired_read_results_in_the_current_scope_and_redacts_only_the_model_copy() {
        let record = json!({"id":"chat","scope":{"type":"terminal","targetId":"origin"},"messages":[
            {"id":"user","role":"user","content":"fixture"},
            {"id":"call","role":"assistant","content":"checking","toolCalls":[
                {"id":"one","name":"list_attachments","arguments":{"api_key":"mock-private"}},
                {"id":"unfinished","name":"list_attachments","arguments":{}},
                {"id":"unknown","name":"unknown_fixture","arguments":{}}]},
            {"id":"tool","role":"tool","toolResults":[
                {"toolCallId":"one","isError":true,"content":"Bearer fixture-private-token"},
                {"toolCallId":"unknown","content":"unavailable result"},
                {"toolCallId":"dangling","content":"another conversation"}]},
            {"id":"reuse","role":"assistant","toolCalls":[{"id":"one","name":"list_attachments","arguments":{"order":2}}]},
            {"id":"separator","role":"assistant","content":"still here"},
            {"id":"reuse-result","role":"tool","toolResults":[
                {"toolCallId":"one","content":"second result"},
                {"toolCallId":"one","content":"dangling duplicate"}]},
            {"id":"next","role":"user","content":"continue"}
        ]});
        let mut panel = LiveAiPanelRuntime::default();
        panel.scope = ChatScope::from_tab("origin");
        panel.active_session_id = Some("chat".into());
        let session = LiveChatSession::from_record(record.clone()).unwrap();
        panel.reply.messages = session.open_messages();
        Arc::make_mut(&mut panel.sessions).push(session);
        let tools = crate::shell::ai_context::specs();
        let history = replay(&panel, "next", &tools);
        let pairs: Vec<_> = history.iter().flat_map(|m| &m.exchanges).collect();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[1].arguments, json!({"order":2}));
        assert_eq!(pairs[1].result, "second result");
        assert_eq!(pairs[0].id, "one");
        assert!(pairs[0].is_error);
        assert_eq!(pairs[0].arguments, json!({"api_key":"[REDACTED]"}));
        assert_eq!(pairs[0].result, "Bearer [REDACTED]");
        assert_eq!(panel.active_record().unwrap().as_ref(), &record);
        panel.scope = ChatScope::from_tab("different");
        assert!(
            replay(&panel, "next", &tools)
                .iter()
                .all(|m| m.exchanges.is_empty())
        );
        panel.scope = ChatScope::from_tab("origin");
        assert!(
            replay(&panel, "next", &[])
                .iter()
                .all(|m| m.exchanges.is_empty())
        );
    }
}
