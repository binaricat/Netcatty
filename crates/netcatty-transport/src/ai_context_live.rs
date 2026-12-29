use super::tool_integrity::{ModelMessage, ModelMessageContent};
use super::*;
use crate::ai_context_budget::Budget;

fn reasoning(mut p: Value) -> Value {
    p["type"] = json!("reasoning");
    p
}

fn project_batch<'a>(
    rows: &mut Vec<ModelMessage>,
    role: &str,
    text: &str,
    mut parts: Vec<Value>,
    calls: impl Iterator<Item = (&'a str, &'a str, Value, &'a str, bool)>,
) {
    let mut results = vec![];
    for (id, name, input, result, error) in calls {
        parts.push(json!({"type":"tool-call","toolCallId":id,"toolName":name,"input":input}));
        results.push(json!({"type":"tool-result","toolCallId":id,"toolName":name,
            "output":{"type":if error {"error-text"} else {"text"},"value":result}}));
    }
    let content = if parts.is_empty() {
        ModelMessageContent::Text(text.into())
    } else {
        if !text.is_empty() {
            let index = parts
                .iter()
                .take_while(|p| p["type"] == "reasoning")
                .count();
            parts.insert(index, json!({"type":"text","text":text}));
        }
        ModelMessageContent::Parts(parts)
    };
    rows.push(ModelMessage {
        role: role.into(),
        content,
    });
    if !results.is_empty() {
        rows.push(ModelMessage {
            role: "tool".into(),
            content: ModelMessageContent::Parts(results),
        });
    }
}

pub(super) fn project(
    req: &AiTurnRequest,
    rounds: &[ToolRound],
    omit_images: bool,
    unsigned: bool,
) -> Vec<ModelMessage> {
    let mut rows = Vec::with_capacity(req.messages.len() + rounds.len() * 2);
    for m in &req.messages {
        let mut parts = vec![];
        if let Some(meta) = m
            .provider_continuation
            .as_ref()
            .filter(|_| m.role == "assistant")
        {
            if let Some(config) = &req.anthropic_history {
                if meta["source"] == config.source {
                    parts.extend(
                        meta["reasoningParts"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|part| {
                                anthropic::replay_block(
                                    part,
                                    unsigned || config.strip_signed_history,
                                )
                                .is_some()
                            })
                            .cloned()
                            .map(reasoning),
                    );
                }
            } else if let Some(config) = &req.responses_config {
                parts.extend(
                    responses::replay_reasoning(meta, &config.source)
                        .iter()
                        .filter_map(responses::reasoning_part)
                        .map(reasoning),
                );
            }
        }
        for f in &m.files {
            parts.push(match f.request_placeholder(omit_images) {
                Some(text) => json!({"type":"text","text":text}),
                None => json!({"type":"file","mediaType":f.media_type,"data":f.base64_data}),
            });
        }
        project_batch(
            &mut rows,
            &m.role,
            &m.content,
            parts,
            m.exchanges.iter().map(|e| {
                (
                    e.id.as_str(),
                    e.name.as_str(),
                    e.arguments.clone(),
                    e.result.as_str(),
                    e.is_error,
                )
            }),
        );
    }
    for r in rounds {
        let mut parts: Vec<_> = r
            .output
            .anthropic_thinking
            .values()
            .filter_map(anthropic::recorded_part)
            .filter(|p| !unsigned || !p["providerOptions"]["anthropic"]["signature"].is_string())
            .chain(r.output.responses.reasoning_parts())
            .map(reasoning)
            .collect();
        if req.provider == AiProviderKind::GoogleGemini {
            for p in &r.output.gemini_parts {
                if let Some(sig) = p.get("thoughtSignature") {
                    parts.push(json!({"type":"reasoning","text":"","providerOptions":{"google":{"thoughtSignature":sig}}}));
                }
            }
        }
        project_round(&mut rows, r, parts);
    }
    rows
}

/// Count only the new assistant call and its tool results. Provider reasoning
/// and signatures do not contribute to the visible step delta.
pub(super) fn round_tokens(budget: &crate::AiContextBudget, round: &ToolRound) -> u64 {
    let mut rows = Vec::new();
    project_round(&mut rows, round, Vec::new());
    Budget::message_tokens(budget, &rows)
}

fn project_round(rows: &mut Vec<ModelMessage>, r: &ToolRound, parts: Vec<Value>) {
    project_batch(
        rows,
        "assistant",
        &r.output.text,
        parts,
        r.output
            .calls
            .iter()
            .zip(&r.results)
            .map(|((id, name, args), (result, error))| {
                (
                    id.as_str(),
                    name.as_str(),
                    serde_json::from_str(args).unwrap_or_else(|_| json!({})),
                    result.as_str(),
                    *error,
                )
            }),
    );
}

pub(super) fn strip_signatures(req: &mut AiTurnRequest, rounds: &mut [ToolRound], rejected: bool) {
    if let Some(config) = &mut req.anthropic_history {
        if config.require_signed_history && !rejected {
            return;
        }
        config.strip_signed_history = true;
        for r in rounds {
            r.output.anthropic_thinking.retain(|_, p| {
                p["type"] != "thinking" || p["signature"].as_str().is_none_or(str::is_empty)
            });
        }
    }
}

fn parts(row: &ModelMessage) -> &[Value] {
    match &row.content {
        ModelMessageContent::Text(_) => &[],
        ModelMessageContent::Parts(items) => items,
    }
}

fn content(row: &ModelMessage) -> &str {
    match &row.content {
        ModelMessageContent::Text(t) => t,
        ModelMessageContent::Parts(items) => items
            .iter()
            .find(|p| p["type"] == "text")
            .and_then(|p| p["text"].as_str())
            .unwrap_or_default(),
    }
}

fn update_batch(
    rows: &[ModelMessage],
    calls: impl Iterator<Item = impl AsRef<str>>,
    mut apply: impl FnMut(usize, &Value, &str),
) -> Result<(), TransportError> {
    let mismatch = || TransportError::Protocol("Context preparation changed a tool batch".into());
    let mut inputs = parts(&rows[0]).iter().filter(|p| p["type"] == "tool-call");
    let mut outputs = parts(&rows[1]).iter();
    for (i, id) in calls.enumerate() {
        let input = inputs.next().ok_or_else(mismatch)?;
        let output = outputs.next().ok_or_else(mismatch)?;
        if input["toolCallId"] != id.as_ref() || output["toolCallId"] != id.as_ref() {
            return Err(mismatch());
        }
        apply(
            i,
            &input["input"],
            output["output"]["value"].as_str().ok_or_else(mismatch)?,
        );
    }
    if inputs.next().is_some() || outputs.next().is_some() {
        return Err(mismatch());
    }
    Ok(())
}

/// Returns the compacted summary input string when `prepare_turn` decides the
/// conversation exceeds the pre-turn budget and needs an automatic LLM summary (`AI-06`).
pub(super) fn pre_turn_summary_input(
    req: &AiTurnRequest,
    outputs: Option<&ToolOutputTurn>,
) -> Option<SummaryInput> {
    let context = req.context_budget.as_ref()?;
    let (_, limit) = outputs
        .map(ToolOutputTurn::budget_scope)
        .unwrap_or(("", 24000));
    let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
    let budget = Budget::request(
        context,
        req.max_tokens,
        req.reasoning.as_ref().map_or(0, |r| u64::from(r.reserve())),
        req.system_prompt.as_deref().unwrap_or_default(),
        &names,
        &[],
        limit,
    );
    let original = project(req, &[], false, false);
    let turn = budget.prepare_turn(&original);
    let summary_in = turn.summary_input();
    if summary_in.is_empty() {
        return None;
    }
    let transcript = summary_in
        .iter()
        .map(|m| {
            let text = serde_json::to_string(&m.content).unwrap_or_default();
            format!("[{:?}] {}", m.role, text)
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let last_reply = summary_in.iter().rev().find(|m| m.role == "assistant")
        .map(content).unwrap_or_default().trim().to_owned();
    (!transcript.trim().is_empty()).then_some(SummaryInput { transcript, last_reply, prefix_tokens: Budget::message_tokens(context, summary_in) })
}

pub(super) struct SummaryInput {
    pub transcript: String,
    pub last_reply: String,
    pub prefix_tokens: u64,
}


pub(super) fn summary_reduces_prefix(req: &AiTurnRequest, input: &SummaryInput, summary: &str) -> bool {
    req.context_budget.as_ref().is_some_and(|ctx| Budget::summary_tokens(ctx, summary) < input.prefix_tokens)
}

pub(super) const INPUT_REJECTION: &str = "The input exceeds the model context window and cannot be saved in full. Your original message remains in this chat. Shorten the input, enable saved-output reads, or select a larger context window.";

pub(super) fn normalize_history(req: &mut AiTurnRequest, outputs: Option<&ToolOutputTurn>) -> Result<(), TransportError> {
    let Some(context) = req.context_budget.as_ref() else { return Ok(()); };
    let (_, limit) = outputs.map(ToolOutputTurn::budget_scope).unwrap_or(("", 24000));
    let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
    let budget = Budget::request(context, req.max_tokens,
        req.reasoning.as_ref().map_or(0, |r| u64::from(r.reserve())),
        req.system_prompt.as_deref().unwrap_or_default(), &names, &[], limit);
    // A single active request must fit before other history is pruned; keep
    // this hard input check distinct from the soft compaction trigger.
    let input_limit = context.context_window.saturating_sub(budget.max_output.min(context.context_window / 4));
    let fits = |text: &str| {
        use crate::ai_context_budget::text::estimate_text;
        budget.reserved.saturating_add(estimate_text("user", &context.provider_id))
            .saturating_add(estimate_text(text, &context.provider_id)) <= input_limit
    };
    let reader = outputs.filter(|_| names.contains(&"tool_output_read"));
    let active = req.messages.iter().rposition(|m| m.role == "user");
    let mut history = Vec::new();
    for (index, mut m) in std::mem::take(&mut req.messages).into_iter().enumerate() {
        if m.role == "tool" { continue; }
        if m.role == "user" && !fits(&m.content) {
            match reader.and_then(|out| out.fit_large_user_input_for_budget(&m.content, &fits)) {
                Some(text) => m.content = text,
                None if Some(index) == active => return Err(TransportError::Protocol(INPUT_REJECTION.into())),
                None => {
                    // A historical paste must not poison subsequent turns or
                    // be sent to the summarizer as oversized input. The
                    // original remains in visible history, not a false handle.
                    m.content = "[Earlier user input exceeds this model context and could not be saved in full. Its original text is retained in the visible chat history, not available through a saved-output handle.]".into();
                }
            }
        }
        for file in &mut m.files { file.filename = secret_redaction::redact_secrets_for_model(&file.filename, None); }
        if !m.exchanges.is_empty() && !history::replay_exchanges(req, &m) {
            m.exchanges.clear();
            if m.content.is_empty() && m.provider_continuation.is_none() { continue; }
        }
        history.push(m);
    }
    req.messages = history;
    Ok(())
}

#[cfg(test)]
pub(super) fn prepare(
    req: &mut AiTurnRequest,
    rounds: &mut Vec<ToolRound>,
    step: usize,
    outputs: Option<&ToolOutputTurn>,
    omit_images: bool,
) -> Result<Option<String>, TransportError> {
    if step == 0 && !omit_images { normalize_history(req, outputs)?; }
    prepare_with_summary(req, rounds, step, outputs, omit_images, None).map(|(notice, _)| notice)
}

pub(super) fn prepare_with_summary(
    req: &mut AiTurnRequest,
    rounds: &mut Vec<ToolRound>,
    step: usize,
    outputs: Option<&ToolOutputTurn>,
    omit_images: bool,
    summary_override: Option<&str>,
) -> Result<(Option<String>, bool), TransportError> {
    let Some(context) = &req.context_budget else {
        return Ok((None, false));
    };
    let (chat, limit) = outputs
        .map(ToolOutputTurn::budget_scope)
        .unwrap_or(("", 24000));
    let names: Vec<_> = req.tools.iter().map(|t| t.name.as_str()).collect();
    let mut budget = Budget::request(
        context,
        req.max_tokens,
        req.reasoning.as_ref().map_or(0, |r| u64::from(r.reserve())),
        req.system_prompt.as_deref().unwrap_or_default(),
        &names,
        &[],
        limit,
    );
    if omit_images {
        let restored = &mut req.messages[0].content;
        *restored = secret_redaction::redact_secrets_for_model(restored, None);
    }
    let mut original = project(req, rounds, omit_images, false);
    let pinned = usize::from(omit_images);
    if omit_images {
        let row = original.remove(0);
        budget.reserved = budget.total(&[row]);
    }
    let mut turn;
    let input = if step == 0 && !omit_images {
        turn = budget.prepare_turn(&original);
        if let Some(summary) = summary_override.filter(|s| !s.trim().is_empty()) {
            let compacted_count = turn.summary_input().len();
            if compacted_count > 0 {
                turn = budget.apply_summary(turn, summary);
                if turn.summary_input().is_empty() && turn.messages.len() >= 2 {
                    let sum_user = match &turn.messages[0].content {
                        crate::ai::tool_integrity::ModelMessageContent::Text(s) => s.clone(),
                        _ => String::new(),
                    };
                    let sum_asst = match &turn.messages[1].content {
                        crate::ai::tool_integrity::ModelMessageContent::Text(s) => s.clone(),
                        _ => String::new(),
                    };
                    // Drop the compacted prefix of req.messages (matching compacted_count projected rows)
                    // and insert the summary user/assistant pair.
                    let mut dropped_rows = 0usize;
                    let mut drop_msgs = 0usize;
                    while dropped_rows < compacted_count && drop_msgs < req.messages.len() {
                        let m = &req.messages[drop_msgs];
                        let span = if m.exchanges.is_empty() {
                            1
                        } else {
                            let mut probe_req = req.clone();
                            probe_req.messages = vec![m.clone()];
                            project(&probe_req, &[], false, false).len().max(1)
                        };
                        dropped_rows += span;
                        drop_msgs += 1;
                    }
                    let summary_pair = [
                        crate::AiMessage {
                            role: "user".into(),
                            content: sum_user,
                            files: vec![],
                            name: None,
                            tool_call_id: None,
                            exchanges: vec![],
                            provider_continuation: None,
                        },
                        crate::AiMessage {
                            role: "assistant".into(),
                            content: sum_asst,
                            files: vec![],
                            name: None,
                            tool_call_id: None,
                            exchanges: vec![],
                            provider_continuation: None,
                        },
                    ];
                    req.messages.splice(..drop_msgs, summary_pair);
                    original = project(req, rounds, omit_images, false);
                }
            }
        }
        &turn.messages
    } else {
        &original
    };
    let mut prepared = budget.prepare_step(input, step, chat, outputs);
    // A saved recap, automatic summary, or a hard budget cut may leave
    // only continuation nudges. Reserve the restored goal before pruning
    // again so the synthetic row cannot break a tool-call/result boundary.
    let restore = !omit_images && req.user_goal.as_deref().is_some_and(|goal| {
        !goal.is_empty()
            && (prepared.messages.len() < original.len() + usize::from(prepared.notice.is_some())
                || req.messages.first().is_some_and(|m| m.role == "user" &&
                    (m.content.starts_with("[Previous conversation summary]")
                        || m.content.starts_with("[Netcatty session context"))))
            && !prepared.messages.iter().any(|m| m.role == "user" && content(m).contains(goal))
    });
    if restore {
        let row = ModelMessage {
            role: "user".into(),
            content: ModelMessageContent::Text(retry::context_text(req)),
        };
        budget.reserved = budget.total(&[row]);
        prepared = budget.prepare_step(input, step, chat, outputs);
    }
    if prepared.notice.is_some() {
        prepared.messages.pop();
    }
    let rows = prepared.messages;
    let mismatch = || TransportError::Protocol("Context preparation lost a source boundary".into());
    let mut cut = original
        .len()
        .checked_sub(rows.len())
        .ok_or_else(mismatch)?;
    let changed = restore || rows != original || prepared.notice.is_some();
    let mut index = pinned;
    while cut > 0 && index < req.messages.len() {
        cut = cut
            .checked_sub(if req.messages[index].exchanges.is_empty() {
                1
            } else {
                2
            })
            .ok_or_else(mismatch)?;
        index += 1;
    }
    if cut % 2 != 0 || cut / 2 > rounds.len() {
        return Err(mismatch());
    }
    req.messages.drain(pinned..index);
    rounds.drain(..cut / 2);
    if changed {
        strip_signatures(req, rounds, false);
    }
    let mut rows = &rows[..];
    for m in req.messages.iter_mut().skip(pinned) {
        let first = rows.first().ok_or_else(mismatch)?;
        if first.role != m.role {
            return Err(mismatch());
        }
        if !m.content.is_empty() {
            m.content = content(first).to_owned();
        }
        if !m.files.is_empty() && !omit_images {
            let file_parts = &parts(first)[parts(first)
                .len()
                .checked_sub(m.files.len())
                .ok_or_else(mismatch)?..];
            let mut i = 0;
            m.files.retain(|f| {
                let part = &file_parts[i];
                i += 1;
                if f.request_placeholder(false).is_none() && part["type"] == "text" {
                    if !m.content.is_empty() {
                        m.content.push('\n');
                    }
                    m.content
                        .push_str(part["text"].as_str().unwrap_or_default());
                    return false;
                }
                true
            });
        }
        if !m.exchanges.is_empty() {
            let ids: Vec<_> = m.exchanges.iter().map(|e| e.id.clone()).collect();
            update_batch(
                rows.get(..2).ok_or_else(mismatch)?,
                ids.into_iter(),
                |i, input, value| {
                    m.exchanges[i].arguments = input.clone();
                    m.exchanges[i].result = value.into();
                },
            )?;
            rows = &rows[2..];
        } else {
            rows = &rows[1..];
        }
    }
    for r in rounds {
        let batch = rows.get(..2).ok_or_else(mismatch)?;
        let ids: Vec<_> = r.output.calls.iter().map(|e| e.0.clone()).collect();
        update_batch(batch, ids.into_iter(), |i, input, value| {
            let args = &mut r.output.calls[i].2;
            if serde_json::from_str::<Value>(args).as_ref().ok() != Some(input) {
                *args = input.to_string();
            }
            r.results[i].0 = value.into();
        })?;
        let body = content(&batch[0]);
        let changed = body != r.output.text;
        if changed {
            r.output.responses.replace_text(body);
        }
        let mut replacement = body;
        r.output.text = body.into();
        let mut args = r.output.calls.iter();
        for part in &mut r.output.gemini_parts {
            if let Some(call) = part.get_mut("functionCall") {
                let input = &args.next().ok_or_else(mismatch)?.2;
                call["args"] = serde_json::from_str(input).map_err(|_| mismatch())?;
            }
            if part["text"].is_string() && changed {
                part["text"] = std::mem::take(&mut replacement).into();
            }
        }
        rows = &rows[2..];
    }
    if !rows.is_empty() {
        return Err(mismatch());
    }
    if restore {
        retry::restore_chat_context(req);
    }
    Ok((prepared.notice, changed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AiAnthropicHistory, AiResponsesConfig};

    #[test]
    fn budgeted_large_user_input_offloads_complete_input_only_with_offered_reader() {
        let dir = tempfile::tempdir().unwrap();
        let profile = crate::ai::ToolOutputProfile::for_profile(dir.path());
        let outputs = profile.turn("chat-paste", 24000);
        let large = format!("{}CRITICAL_READ_ONLY_CONSTRAINT{}", "猫".repeat(9000), "文".repeat(9000));
        let mut req = history();
        req.messages = vec![crate::AiMessage {content: large.clone(), ..req.messages[0].clone()}];
        let mut without_reader = req.clone();
        assert!(normalize_history(&mut without_reader, Some(&outputs)).is_err());
        req.tools.push(crate::AiToolSpec {name: "tool_output_read".into(), description: "read".into(), parameters_schema: json!({"type":"object"}), is_write_tool: false});
        normalize_history(&mut req, Some(&outputs)).unwrap();
        let text = &req.messages[0].content;
        assert!(text.len() < large.len() && text.contains("tool_output_read"));
        let marker = "as handle \"";
        let start = text.find(marker).unwrap() + marker.len();
        let end = text[start..].find('"').unwrap() + start;
        let result = outputs.prepare_read(json!({"handleId": &text[start..end], "mode":"search", "query":"CRITICAL_READ_ONLY_CONSTRAINT"}), |_| Ok(())).unwrap()();
        assert!(result["content"].as_str().unwrap().contains("CRITICAL_READ_ONLY_CONSTRAINT"));
        assert!(!result["sourceTruncated"].as_bool().unwrap_or(false));
    }

    #[test]
    fn unfit_historical_large_user_input_is_explicit_and_new_request_can_continue() {
        let mut req = history();
        req.messages[0].content = "猫".repeat(15000);
        let current = req.messages.last().unwrap().content.clone();
        normalize_history(&mut req, None).unwrap();
        assert!(req.messages[0].content.contains("retained in the visible chat history"));
        assert_eq!(req.messages.last().unwrap().content, current);
    }

    #[test]
    fn user_goal_restored_once_after_summary_even_on_image_retry() {
        let mut req = history();
        req.user_goal = Some("check the disk".into());
        req.messages[0].content = "[Previous conversation summary] earlier".into();
        req.messages[2].content = "好的，继续".into();
        prepare(&mut req, &mut vec![], 0, None, false).unwrap();
        let restored = &req.messages[0].content;
        assert!(restored.ends_with("Current user goal: check the disk"), "{restored}");
        retry::restore_chat_context(&mut req);
        prepare(&mut req, &mut vec![], 0, None, true).unwrap();
        assert_eq!(req.messages.iter().filter(|m| m.content.contains("check the disk")).count(), 1);
        assert_eq!(req.messages.last().unwrap().content, "好的，继续");

        let mut req = history();
        req.user_goal = Some("goal".into());
        req.messages[0].content = "[Previous conversation summary] earlier".into();
        prepare(&mut req, &mut vec![], 0, None, false).unwrap();
        assert_eq!(req.messages.len(), 3);
    }

    fn history() -> AiTurnRequest {
        serde_json::from_value(json!({
            "provider":"anthropic","model":"test","baseUrl":"http://127.0.0.1","apiKey":"","tools":[],
            "contextBudget":{"providerId":"anthropic","contextWindow":4000},
            "permissionMode":"observer","messages":[
                {"role":"user","content":"old"},
                {"role":"assistant","content":"answer","providerContinuation":{
                    "source":{"modelId":"test"},"reasoningParts":[
                        {"text":"reason","providerOptions":{"anthropic":{"signature":"bound"}}},
                        {"text":"","providerOptions":{"anthropic":{"redactedData":"opaque"}}}
                    ]}},
                {"role":"user","content":"goal"}
            ]
        })).unwrap()
    }

    #[test]
    fn only_strip_bound_history_after_prefix_mutation_if_allowed() {
        for (changed, required) in [(false, false), (true, false), (true, true)] {
            let mut req = history();
            req.anthropic_history = Some(AiAnthropicHistory {
                source: json!({"modelId":"test"}),
                strip_signed_history: false,
                require_signed_history: required,
            });
            if changed {
                let mut old = req.messages[0].clone();
                old.content = "prior ".repeat(900);
                req.messages.splice(0..0, std::iter::repeat_n(old, 12));
            }
            prepare(&mut req, &mut vec![], 0, None, false).unwrap();
            let retained = &req.messages[req.messages.len() - 2];
            let encoded = anthropic::message(retained, req.anthropic_history.as_ref(), false);
            assert_eq!(encoded.to_string().contains("bound"), !changed || required);
            assert!(encoded.to_string().contains("opaque"));
        }
    }

    #[test]
    fn reused_provider_ids_update_the_correct_source_and_exclude_incompatible_exchanges() {
        let mut req = history();
        req.provider = AiProviderKind::OpenAi;
        let cfg = AiResponsesConfig {
            source: json!({"modelId":"test"}),
            explicit_reasoning_effort: false,
        };
        req.responses_config = Some(cfg.clone());
        let mut prior = req.messages[1].clone();
        prior.exchanges=serde_json::from_value(json!([{"id":"same","name":"read","arguments":{"token":"synthetic_only"},"result":"passive","isError":false}])).unwrap();
        prior.provider_continuation = Some(json!({"source":cfg.source,"reasoningParts":[
            {"text":"why","providerOptions":{"openai":{"itemId":"rs-1","reasoningEncryptedContent":"opaque"}}}]}));
        let mut foreign = prior.clone();
        foreign.provider_continuation.as_mut().unwrap()["source"] = json!({"modelId":"other"});
        foreign.exchanges[0].result = "wrong".into();
        req.messages.splice(1..2, [foreign, prior]);
        let mut rounds = vec![ToolRound {
            output: StepOutput {
                calls: vec![("same".into(), "read".into(), "{}".into())],
                ..Default::default()
            },
            results: vec![("live".into(), false)],
            steering: Vec::new(),
        }];
        prepare(&mut req, &mut rounds, 0, None, false).unwrap();
        let encoded = responses::body(&req, &cfg, &[], false, None).to_string();
        assert!(!encoded.contains("wrong"));
        assert!(!encoded.contains("synthetic_only"));
        assert!(encoded.contains("passive"));
        assert!(encoded.contains("opaque"));
        assert_eq!(rounds[0].results[0].0, "live");
    }
}
