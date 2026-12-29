use super::*;

impl CattyAiService {
    pub async fn stream_turn_with_executor(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
        executor: Option<ToolExecutorFn>,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        self.stream_chat_turn(request, cancel, executor, None).await
    }

    pub async fn stream_chat_turn(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
        executor: Option<ToolExecutorFn>,
        outputs: Option<Arc<ToolOutputTurn>>,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        self.stream_chat_with_jobs(request, cancel, executor, outputs, None).await
    }

    pub async fn stream_chat_with_jobs(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
        executor: Option<ToolExecutorFn>,
        outputs: Option<Arc<ToolOutputTurn>>,
        jobs: Option<JobExecutorFn>,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        self.stream_chat_with_jobs_and_steer(request, cancel, executor, outputs, jobs, None, None)
            .await
    }

    pub async fn stream_chat_with_jobs_and_steer(
        &self,
        request: AiTurnRequest,
        cancel: CancellationToken,
        executor: Option<ToolExecutorFn>,
        outputs: Option<Arc<ToolOutputTurn>>,
        jobs: Option<JobExecutorFn>,
        steer_rx: Option<tokio::sync::mpsc::UnboundedReceiver<String>>,
        tls_exception_base: Option<String>,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        self.stream_internal(request, cancel, executor, outputs, jobs, steer_rx, None, tls_exception_base).await
    }

    /// Single, tool-free title request. The title queue owns the only retry
    /// policy and receives a normalized finish reason alongside the stream.
    pub async fn stream_title_turn(
        &self,
        mut request: AiTurnRequest,
        cancel: CancellationToken,
    ) -> Result<(async_channel::Receiver<AiStreamChunk>, tokio::sync::oneshot::Receiver<TitleFinishReason>), TransportError> {
        request.tools.clear();
        request.max_steps = Some(1);
        let (tx, finish) = tokio::sync::oneshot::channel();
        let chunks = self.stream_internal(request, cancel, None, None, None, None, Some(tx), None).await?;
        Ok((chunks, finish))
    }

    async fn stream_internal(
        &self,
        mut request: AiTurnRequest,
        cancel: CancellationToken,
        executor: Option<ToolExecutorFn>,
        outputs: Option<Arc<ToolOutputTurn>>,
        jobs: Option<JobExecutorFn>,
        mut steer_rx: Option<tokio::sync::mpsc::UnboundedReceiver<String>>,
        mut title_finish: Option<tokio::sync::oneshot::Sender<TitleFinishReason>>,
        tls_exception_base: Option<String>,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, TransportError> {
        let (tx, rx) = async_channel::bounded(128);
        let configured_blocklist = self.command_blocklist.read().clone();
        // The exception belongs to this model call only. MCP never shares its pool.
        let mcp_client = self.client.clone();
        let client = if tls_exception_base.as_ref() == Some(&request.base_url)
            && reqwest::Url::parse(&request.base_url).is_ok_and(|u| u.scheme() == "https")
        {
            crate::http_proxy::apply_http_network_proxy(Client::builder()
                .user_agent("Netcatty-GPUI-Catty/1.0")
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .danger_accept_invalid_certs(true))?
                .build().map_err(|e| TransportError::Connect(e.to_string()))?
        } else {
            self.client.clone()
        };
        let privacy_bridge = self.privacy_bridge.clone();
        let mcp_servers = if title_finish.is_some() { HashMap::new() } else { self.mcp_servers.read().clone() };
        let redact_mcp_output = self.redact_mcp_output;
        let summary_recovery = self.summary_recovery.clone();
        let summary_chat = self.summary_chat.clone();
        let successful_summary = self.successful_summary.clone();
        let summary_epoch = self.summary_epoch;
        let sampling = if title_finish.is_some() { ChatSampling::default() } else { self.sampling };

        tokio::spawn(async move {
            // AI-04: Discover tools from enabled user-configured MCP client servers (bounded per-server timeout).
            if !mcp_servers.is_empty() {
                let discovered =
                    discover_mcp_tool_specs(&mcp_client, &mcp_servers, Duration::from_secs(5)).await;
                let mut existing: std::collections::HashSet<String> =
                    request.tools.iter().map(|t| t.name.clone()).collect();
                for spec in discovered {
                    if existing.insert(spec.name.clone()) {
                        request.tools.push(spec);
                    }
                }
            }
            let privacy_session_id = request
                .extra_headers
                .get("x-opencode-session")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("turn_{}", uuid::Uuid::new_v4()));
            let privacy = match crate::ai_model_privacy::initialize_model_privacy(
                privacy_bridge.clone(),
                &privacy_session_id,
            )
            .await
            {
                Ok(p) => p,
                Err(error) => {
                    successful_summary.lock().clear();
                    let _ = tx.send(AiStreamChunk::Error(error)).await;
                    return;
                }
            };
            if privacy.enabled { successful_summary.lock().clear(); }
            let summary_epoch = if title_finish.is_some() || privacy.enabled { None } else { summary_epoch };
            if privacy.enabled {
                if let Err(error) = privacy.redact_ai_turn_request(&mut request).await {
                    let _ = tx.send(AiStreamChunk::Error(error)).await;
                    return;
                }
            }
            if let Some(scope) = &outputs {
                if let Some(budget) = &request.context_budget {
                    scope.set_read_window(budget.context_window);
                }
                for message in &mut request.messages {
                    for exchange in &mut message.exchanges {
                        exchange.result = scope.fit_result(&exchange.name, &exchange.arguments, &exchange.result, true);
                    }
                }
            }
            let max_steps = request.max_steps.unwrap_or(200).clamp(1, 1000);
            let deadlines = timeouts::StreamTimeouts::new(request.idle_timeout_secs, request.command_timeout_secs, request.permission_mode, max_steps);
            let turn_started = tokio::time::Instant::now();
            let turn_end = deadlines.turn_end(turn_started);
            let turn_id = format!("turn-{}", uuid::Uuid::new_v4());
            let _ = tx
                .send(AiStreamChunk::TurnStart {
                    turn_id: turn_id.clone(),
                })
                .await;
            let mut rounds = Vec::new();
            let mut starts = std::collections::HashSet::new();
            let mut polls = std::collections::HashSet::new();
            let mut dedup = TurnToolDedup::new();
            let mut completed_writes: std::collections::HashMap<String, u32> =
                std::collections::HashMap::new();
            let mut compacted_in_turn = false;
            let mut rejected_signature = false;
            let mut omit_images = false;
            let mut total_usage=netcatty_domain::agent_activity::AgentUsage::default();
            let mut pre_turn_compaction_done = false;
            if let Err(error) = context_live::normalize_history(&mut request, outputs.as_deref()) {
                let _ = tx.send(AiStreamChunk::UserInputRejected).await;
                let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: turn_id.clone(), ok: false }).await;
                let _ = tx.send(AiStreamChunk::Error(error.to_string())).await;
                return;
            }

            for step in 0..max_steps {
                if cancel.is_cancelled() {
                    let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: turn_id.clone(), ok: false }).await;
                    let _ = tx.send(AiStreamChunk::Error("cancelled".into())).await;
                    return;
                }
                let _ = tx.send(AiStreamChunk::ModelCallStart { step }).await;

                let step_end = deadlines.step_end(tokio::time::Instant::now(), turn_end);
                let mut preparing = false;
                let step_result = loop {
                    let summary_override = if step == 0 && !omit_images && !pre_turn_compaction_done {
                        pre_turn_compaction_done = true;
                        if let Some(summary_input) =
                            context_live::pre_turn_summary_input(&request, outputs.as_deref())
                        {
                            let key = summary_chat.as_deref().map(|chat| summary_recovery::fingerprint(chat, &request, &summary_input));
                            let memo = summary_epoch.zip(key).map(|(epoch, key)| (epoch, summary_recovery::success_fingerprint(key, &request, &configured_blocklist)));
                            let cached = memo.and_then(|(epoch, key)| successful_summary.lock().get(epoch, key))
                                .filter(|text| context_live::summary_reduces_prefix(&request, &summary_input, text));
                            if cached.is_some() {
                                cached
                            } else if key.is_some_and(|key| summary_recovery.lock().recent_failure(key)) {
                                None
                            } else {
                                preparing = true;
                                let _ = tx.send(AiStreamChunk::CompactionStatus(Some("ai.chat.compactingContext"))).await;
                                let result = run_pre_turn_compaction_summary(&client, &request, &summary_input, &cancel).await;
                                if !cancel.is_cancelled() {
                                    if let Some(summary) = result.as_deref() {
                                        if let Some((epoch, key)) = memo { summary_recovery::SuccessfulSummary::remember(&successful_summary, epoch, key, summary); }
                                    } else if let Some(key) = key { summary_recovery.lock().record_failure(key); }
                                }
                                result
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let (notice, adjusted) = match context_live::prepare_with_summary(
                        &mut request,
                        &mut rounds,
                        step as usize,
                        outputs.as_deref(),
                        omit_images,
                        summary_override.as_deref(),
                    ) {
                        Ok(notice) => notice,
                        Err(error) => {
                            let _ = tx.send(AiStreamChunk::Error(error.to_string())).await;
                            return;
                        }
                    };
                    if adjusted && !preparing {
                        if step > 0 {
                        compacted_in_turn = true;
                    }
                    let key = if step == 0 { "ai.chat.compactingContext" } else { "ai.chat.compactingStep" };
                        let _ = tx.send(AiStreamChunk::CompactionStatus(Some(key))).await;
                    }
                    if preparing || adjusted {
                        let _ = tx.send(AiStreamChunk::CompactionStatus(None)).await;
                    }
                    if let Some(budget) = &request.context_budget {
                        let input = context_estimate::snapshot(&request, budget, &rounds, omit_images, notice.as_deref());
                        if tx.send(AiStreamChunk::ContextSnapshot {input, window:budget.context_window.max(1)}).await.is_err() {
                            return;
                        }
                    }
                    let prior_rejection = rejected_signature;
                    let result = if privacy.enabled {
                        let (inner_tx, inner_rx) = async_channel::bounded::<AiStreamChunk>(128);
                        let fwd_tx = tx.clone();
                        let fwd_privacy = privacy.clone();
                        let fwd_task = tokio::spawn(async move {
                            let mut filter = crate::ai_model_privacy::ModelPrivacyStreamFilter::new(fwd_privacy);
                            if let Err(err) = filter.verify_before_stream().await {
                                return Err(err);
                            }
                            while let Ok(chunk) = inner_rx.recv().await {
                                match chunk {
                                    AiStreamChunk::TextDelta(delta) => {
                                        let restored = filter.on_text_delta("text", &delta).await?;
                                        if !restored.is_empty() && fwd_tx.send(AiStreamChunk::TextDelta(restored)).await.is_err() {
                                            return Ok(());
                                        }
                                    }
                                    AiStreamChunk::ReasoningDelta(delta) => {
                                        let restored = filter.on_text_delta("reasoning", &delta).await?;
                                        if !restored.is_empty() && fwd_tx.send(AiStreamChunk::ReasoningDelta(restored)).await.is_err() {
                                            return Ok(());
                                        }
                                    }
                                    AiStreamChunk::ToolCall { id, name, arguments_json } => {
                                        let restored_args = filter.restore_tool_call_input(&arguments_json).await?;
                                        if fwd_tx.send(AiStreamChunk::ToolCall { id, name, arguments_json: restored_args }).await.is_err() {
                                            return Ok(());
                                        }
                                    }
                                    other => {
                                        if fwd_tx.send(other).await.is_err() {
                                            return Ok(());
                                        }
                                    }
                                }
                            }
                            for (stream_id, flushed) in filter.flush(None).await? {
                                if flushed.is_empty() {
                                    continue;
                                }
                                let chunk = if stream_id == "reasoning" {
                                    AiStreamChunk::ReasoningDelta(flushed)
                                } else {
                                    AiStreamChunk::TextDelta(flushed)
                                };
                                if fwd_tx.send(chunk).await.is_err() {
                                    return Ok(());
                                }
                            }
                            Ok(())
                        });
                        let step_res = tokio::time::timeout_at(
                            step_end,
                            stream_single_llm_step(&client, &request, sampling, &rounds, &inner_tx, &cancel, deadlines.idle, &mut rejected_signature, omit_images, notice.as_deref(), title_finish.is_some()),
                        ).await.unwrap_or_else(|_| Err(TransportError::Timeout("AI response step timeout".into())));
                        drop(inner_tx);
                        match fwd_task.await {
                            Ok(Ok(())) => step_res,
                            Ok(Err(privacy_err)) => Err(TransportError::Protocol(privacy_err)),
                            Err(_) => Err(TransportError::Protocol(crate::ai_model_privacy::PRIVACY_ERROR.into())),
                        }
                    } else {
                        tokio::time::timeout_at(
                            step_end,
                            stream_single_llm_step(&client, &request, sampling, &rounds, &tx, &cancel, deadlines.idle, &mut rejected_signature, omit_images, notice.as_deref(), title_finish.is_some()),
                        ).await.unwrap_or_else(|_| Err(TransportError::Timeout("AI response step timeout".into())))
                    };
                    if let Some(last) = rounds.last_mut() {
                        last.output.screens.clear();
                    }
                    if rejected_signature && !prior_rejection {
                        context_live::strip_signatures(&mut request, &mut rounds, true);
                    }
                    if !omit_images && request.user_goal.is_some() && matches!(result, Err(TransportError::AiPayloadTooLarge(_)))
                        && !cancel.is_cancelled()
                    {
                        preparing = true;
                        compacted_in_turn = true;
                        let _ = tx.send(AiStreamChunk::CompactionStatus(Some("ai.chat.compactionRetry"))).await;
                        retry::restore_chat_context(&mut request);
                        context_live::strip_signatures(&mut request, &mut rounds, false);
                        omit_images = true;
                        continue;
                    }
                    break result;
                };
                if let Ok(output)=&step_result {
                    if let Some(config) = &request.responses_config {
                        let parts: Vec<_> = output.responses.reasoning_parts()
                            .collect();
                        if !parts.is_empty() {
                            let continuation = json!({"source":config.source, "reasoningParts":parts});
                            let _ = tx.send(AiStreamChunk::ProviderContinuation(continuation)).await;
                        }
                    }
                    if let Some(config) = &request.anthropic_history {
                        let parts: Vec<_> = output.anthropic_thinking.values().filter_map(anthropic::recorded_part)
                            .collect();
                        if !parts.is_empty() {
                            let continuation=json!({"source":config.source,"reasoningParts":parts});
                            let _=tx.send(AiStreamChunk::ProviderContinuation(continuation)).await;
                        }
                    }
                    if let Some(step_input_tokens)=output.usage.finish(&mut total_usage){
                        let _=tx.send(AiStreamChunk::Usage{turn:total_usage,step_input_tokens}).await;
                        let _=tx.send(AiStreamChunk::StepEnd{step,input_tokens:step_input_tokens,output_tokens:total_usage.output_tokens}).await;
                    }
                }
                match step_result {
                    Err(err) => {
                        let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: turn_id.clone(), ok: false }).await;
                        let _ = tx.send(AiStreamChunk::Error(err.to_string())).await;
                        return;
                    }
                    Ok(step_out) if title_finish.is_some() => {
                        if let Some(sender) = title_finish.take() {
                            let _ = sender.send(if step_out.calls.is_empty() { step_out.finish_reason } else { TitleFinishReason::ToolCalls });
                        }
                        let _ = tx.send(AiStreamChunk::Performance { duration_ms: turn_started.elapsed().as_millis() as u64, steps: step + 1 }).await;
                        let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: turn_id.clone(), ok: true }).await;
                        let _ = tx.send(AiStreamChunk::Done).await;
                        return;
                    }
                    Ok(step_out) if step_out.calls.is_empty() || step_out.finish_reason == TitleFinishReason::Length => {
                        if step_out.finish_reason == TitleFinishReason::Length {
                            // A length stop can truncate tool arguments as well
                            // as text. Do not dispatch calls from that generation.
                            let _ = tx.send(AiStreamChunk::OutputLimitReached).await;
                        }
                        if let Some(budget) = &request.context_budget {
                            use crate::ai_context_budget::text::estimate_text;
                            let estimated = estimate_text(&step_out.text, &budget.provider_id);
                            let _ = tx.send(AiStreamChunk::ContextDelta { estimated, tool_step: false }).await;
                        }
                        let _ = tx.send(AiStreamChunk::Performance { duration_ms: turn_started.elapsed().as_millis() as u64, steps: step + 1 }).await;
                        let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: turn_id.clone(), ok: true }).await;
                        let _ = tx.send(AiStreamChunk::Done).await;
                        return;
                    }
                    Ok(output) => {
                        let mut round = ToolRound {
                            output,
                            results: Vec::new(),
                            steering: Vec::new(),
                        };
                        for (tc_id, tc_name, raw_tc_args) in round.output.calls.iter().cloned() {
                            let tc_args = if privacy.enabled {
                                match crate::ai_model_privacy::ModelPrivacyStreamFilter::new(privacy.clone())
                                    .restore_tool_call_input(&raw_tc_args)
                                    .await
                                {
                                    Ok(restored) => restored,
                                    Err(err) => {
                                        let _ = tx.send(AiStreamChunk::Error(err)).await;
                                        return;
                                    }
                                }
                            } else {
                                raw_tc_args
                            };
                            let tool_end = deadlines.tool_end(tokio::time::Instant::now(), step_end);
                            let offered_tool = request.tools.iter().find(|t| t.name == tc_name);

                            let parsed_args = serde_json::from_str::<Value>(&tc_args).ok();
                            let job_control = matches!(tc_name.as_str(), "terminal_poll" | "terminal_stop");
                            let job_start = tc_name == "terminal_start";
                            let is_raw_device = parsed_args.as_ref().is_some_and(|v| {
                                v.get("deviceType").and_then(Value::as_str) == Some("network")
                                    || v.get("protocol").and_then(Value::as_str) == Some("serial")
                            });
                            let blocklist_denial = if !is_raw_device
                                && matches!(
                                    tc_name.as_str(),
                                    "terminal_execute"
                                        | "terminal_start"
                                        | "terminal_execute_bulk"
                                        | "terminal_start_bulk"
                                )
                            {
                                parsed_args
                                    .as_ref()
                                    .and_then(|v| v.get("command").and_then(Value::as_str))
                                    .and_then(|cmd| {
                                        let shell_kind = parsed_args
                                            .as_ref()
                                            .and_then(|v| v.get("shellType").and_then(Value::as_str))
                                            .filter(|s| !s.is_empty());
                                        let check = match shell_kind {
                                            Some(shell) => safety::check_command_safety(
                                                cmd,
                                                configured_blocklist.as_deref(),
                                                Some(shell),
                                            ),
                                            None => safety::check_command_safety_common_only(
                                                cmd,
                                                configured_blocklist.as_deref(),
                                            ),
                                        };
                                        check.blocked.then(|| {
                                            format!(
                                                "Command blocked by safety policy. Matched pattern: {}",
                                                check.matched_pattern.unwrap_or_default()
                                            )
                                        })
                                    })
                            } else {
                                None
                            };

                            if let Some(reason) = blocklist_denial {
                                let _ = tx
                                    .send(AiStreamChunk::ToolResult {
                                        tool_call_id: tc_id.clone(),
                                        output: reason.clone(),
                                        is_error: true,
                                    })
                                    .await;
                                round.results.push((reason, true));
                                continue;
                            }

                            let high_risk_remote_desktop = parsed_args.as_ref().is_some_and(|args| {
                                is_high_risk_remote_desktop_call(&tc_name, args)
                            });
                            let decision = match offered_tool {
                                Some(_) if tc_name == "remote_desktop_read_screen" && netcatty_domain::model_vision::supports_vision(&request.model) == Some(false) => {
                                    ToolPolicyDecision::Deny("VISION_UNSUPPORTED: This model cannot receive screenshots.")
                                }
                                Some(_) if (job_start || job_control) && jobs.is_none() => {
                                    ToolPolicyDecision::Deny("Terminal job executor unavailable.")
                                }
                                Some(_) if job_start && !parsed_args.as_ref().is_some_and(|args| {
                                    args.as_object().is_some_and(|fields| fields.len() == 2)
                                        && args["sessionId"].as_str().is_some_and(|s| !s.is_empty())
                                        && args["command"].as_str().is_some_and(|s| !s.trim().is_empty())
                                }) => ToolPolicyDecision::Deny("Invalid terminal start arguments."),
                                Some(tool) => {
                                    let policy = evaluate_tool_policy_for_tool(
                                        request.permission_mode,
                                        &tc_name,
                                        job_start || tool.is_write_tool,
                                    );
                                    if high_risk_remote_desktop
                                        && policy == ToolPolicyDecision::Allow
                                    {
                                        ToolPolicyDecision::RequireApproval
                                    } else {
                                        policy
                                    }
                                }
                                None => {
                                    ToolPolicyDecision::Deny("Tool is not available in this turn.")
                                }
                            };
                            let mut permission = JobPermission::Automatic;
                            let approved = match decision {
                                ToolPolicyDecision::Allow => true,
                                ToolPolicyDecision::Deny(reason) => {
                                    let _ = tx
                                        .send(AiStreamChunk::ToolResult {
                                            tool_call_id: tc_id.clone(),
                                            output: reason.to_string(),
                                            is_error: true,
                                        })
                                        .await;
                                    round.results.push((reason.to_string(), true));
                                    continue;
                                }
                                ToolPolicyDecision::RequireApproval => {
                                    let grant_req = approval_gate::ApprovalRequest {
                                        tool_call_id: tc_id.clone(),
                                        tool_name: tc_name.clone(),
                                        args: parsed_args.clone().unwrap_or_else(|| json!({})),
                                        chat_session_id: None,
                                        capability_id: Some(if high_risk_remote_desktop {
                                            permission_grants::HIGH_RISK_REMOTE_DESKTOP_CAPABILITY_ID
                                                .to_string()
                                        } else {
                                            permission_grants::resolve_capability_id(&tc_name)
                                        }),
                                        source: Some(approval_gate::ApprovalSource::Catty),
                                        item_id: None,
                                        allow_session: None,
                                        interaction_kind: None,
                                        target: None,
                                    };
                                    if approval_gate::ApprovalGate::is_granted_by_rules(&grant_req) {
                                        permission = JobPermission::Rule;
                                        true
                                    } else {
                                        permission = JobPermission::Manual;
                                        // Regression guard #15 (#4647): idle timer is paused while awaiting approval!
                                        let (resp_tx, resp_rx) = async_channel::bounded(1);
                                        if tx
                                            .send(AiStreamChunk::ToolApprovalRequired {
                                                tool_call_id: tc_id.clone(),
                                                tool_name: tc_name.clone(),
                                                arguments_json: tc_args.clone(),
                                                respond: resp_tx,
                                            })
                                            .await
                                            .is_err()
                                        {
                                            return;
                                        }
                                        let approval_timeout = Duration::from_millis(
                                            approval_gate::CATTY_APPROVAL_TIMEOUT_MS,
                                        );
                                        tokio::select! {
                                            _ = cancel.cancelled() => return,
                                            _ = tokio::time::sleep(approval_timeout) => false,
                                            r = resp_rx.recv() => r.unwrap_or(false),
                                        }
                                    }
                                }
                            };

                            if approved && privacy.enabled {
                                if let Err(err) = crate::ai_model_privacy::assert_model_privacy_session(
                                    &*privacy_bridge,
                                    Some(&privacy_session_id),
                                )
                                .await
                                {
                                    let _ = tx.send(AiStreamChunk::Error(err)).await;
                                    return;
                                }
                            }

                            if approved && high_risk_remote_desktop {
                                if let Some(args) = parsed_args.as_ref() {
                                    record_fresh_high_risk_approval(args);
                                }
                            }

                            // Plugin args are opaque. A sessionId inside them is not a
                            // terminal handle, and even identical reads must recheck the
                            // current registration and grants in the plugin executor.
                            let plugin_tool = permission_grants::is_plugin_sidebar_tool(&tc_name);
                            let mut session_slot = parsed_args
                                .as_ref()
                                .and_then(|v| v.get("sessionId").and_then(Value::as_str))
                                .filter(|s| !plugin_tool && !job_control && approved && !s.is_empty())
                                .map(session_queue::reserve_session_slot);

                            let dedup_candidate = approved
                                && !plugin_tool
                                && !job_start
                                && !job_control
                                && offered_tool.is_some_and(|t| !t.is_write_tool)
                                && !matches!(
                                    tc_name.as_str(),
                                    "tool_output_read"
                                        | "remote_desktop_read_screen"
                                        | "terminal_poll"
                                );
                            let dedup_fp = dedup_candidate.then(|| {
                                format!(
                                    "{tc_name}:{}",
                                    parsed_args
                                        .as_ref()
                                        .map(ToString::to_string)
                                        .unwrap_or_default()
                                )
                            });

                            let write_fp = (approved
                                && matches!(tc_name.as_str(), "terminal_execute" | "terminal_start"))
                                .then(|| {
                                    let sid = parsed_args
                                        .as_ref()
                                        .and_then(|v| v.get("sessionId").and_then(Value::as_str))
                                        .unwrap_or_default();
                                    let cmd = parsed_args
                                        .as_ref()
                                        .and_then(|v| v.get("command").and_then(Value::as_str))
                                        .unwrap_or_default();
                                    format!("{tc_name}:{sid}:{cmd}")
                                });

                            let mut screen = None;
                            let mut from_dedup_cache = false;
                            let (mut out_text, is_err) = if !approved {
                                (if job_start { "User denied tool execution." } else { "tool call denied by user" }.to_string(), true)
                            } else if let Some(prev_step) = compacted_in_turn
                                .then_some(write_fp.as_deref())
                                .flatten()
                                .and_then(|fp| completed_writes.get(fp).copied())
                            {
                                from_dedup_cache = true;
                                (
                                    format!(
                                        "[Duplicate write suppressed after context compaction: {tc_name} with the same command already completed on step {prev_step} of this turn. Continue with the next step instead of re-running it.]"
                                    ),
                                    false,
                                )
                            } else if let Some((turn, tool)) = dedup_fp.as_deref().and_then(|fp| dedup.check(fp)) {
                                from_dedup_cache = true;
                                (TurnToolDedup::build_cached_notice(turn, tool), false)
                            } else if let Some((mcp_server, mcp_tool)) = parse_mcp_tool_name(&tc_name) {
                                match serde_json::from_str::<Value>(&tc_args) {
                                    Ok(args) if args.is_object() => {
                                        let run = invoke_mcp_tool_direct(
                                            &mcp_client,
                                            &mcp_servers,
                                            redact_mcp_output,
                                            mcp_server,
                                            mcp_tool,
                                            args,
                                        );
                                        tokio::select! {
                                            _ = cancel.cancelled() => return,
                                            _ = tokio::time::sleep_until(tool_end) => {
                                                let _ = tx.send(AiStreamChunk::Error("AI tool timeout".into())).await;
                                                return;
                                            }
                                            result = run => match result {
                                                Ok(output) => (output, false),
                                                Err(error) => (error, true),
                                            }
                                        }
                                    }
                                    _ => (
                                        "Invalid tool arguments. Expected a JSON object.".to_string(),
                                        true,
                                    ),
                                }
                            } else if let Some(ref exec) = executor {
                                match serde_json::from_str::<Value>(&tc_args) {
                                    Ok(args) if args.is_object() => {
                                        if let Some(slot) = session_slot.as_mut() {
                                            // A predecessor that never releases must not hang
                                            // the turn forever: honour cancel and the tool deadline.
                                            tokio::select! {
                                                _ = cancel.cancelled() => return,
                                                _ = tokio::time::sleep_until(tool_end) => {
                                                    let _ = tx.send(AiStreamChunk::Error("AI tool timeout".into())).await;
                                                    return;
                                                }
                                                _ = slot.ready() => {}
                                            }
                                        }
                                        let run = async {
                                            if !job_start && !job_control {
                                                if matches!(tc_name.as_str(), "remote_desktop_read_screen" | "remote_desktop_act")
                                                    && step + 1 < max_steps && !omit_images && round.output.screens.len() < 8
                                                    && netcatty_domain::model_vision::supports_vision(&request.model) != Some(false)
                                                {
                                                    let (result, frame) = desktop_frame::execute(exec, &tc_name, args).await;
                                                    screen = frame;
                                                    return result;
                                                }
                                                return exec(tc_name.clone(), args).await;
                                            }
                                            let jobs = jobs.as_ref().ok_or("Terminal job executor unavailable.")?;
                                            let action = if job_start {
                                                if tc_id.is_empty() || !starts.insert(tc_id.clone()) {
                                                    return Err("Duplicate or missing terminal start call id.".into());
                                                }
                                                if permission == JobPermission::Manual {
                                                    permission = confirm_job_target(jobs, &args, &tx).await?;
                                                }
                                                JobAction::Start(permission)
                                            } else if tc_name == "terminal_poll" {
                                                JobAction::Poll
                                            } else {
                                                JobAction::Stop
                                            };
                                            jobs(action, args).await
                                        };
                                        tokio::select! {
                                            _ = cancel.cancelled() => return,
                                            _ = tokio::time::sleep_until(tool_end) => {
                                                let _ = tx.send(AiStreamChunk::Error("AI tool timeout".into())).await;
                                                return;
                                            }
                                            result = run => match result {
                                                Ok(output) => {
                                                    let err = super::tool_executors::is_tool_result_error_str(&output);
                                                    (output, err)
                                                }
                                                Err(error) => {
                                                    let readiness_unknown = serde_json::from_str::<Value>(&error)
                                                        .ok()
                                                        .and_then(|v| {
                                                            v.get("code")
                                                                .and_then(Value::as_str)
                                                                .map(str::to_owned)
                                                        })
                                                        .as_deref()
                                                        == Some(super::tool_executors::SHELL_READINESS_UNKNOWN_CODE);
                                                    (error, !readiness_unknown)
                                                }
                                            }
                                        }
                                    }
                                    _ => (
                                        "Invalid tool arguments. Expected a JSON object."
                                            .to_string(),
                                        true,
                                    ),
                                }
                            } else {
                                ("no tool executor registered".to_string(), true)
                            };
                            if !is_err && !from_dedup_cache {
                                if let Some(ref fp) = dedup_fp {
                                    dedup.remember(&tc_name, fp);
                                }
                                if let Some(fp) = write_fp {
                                    completed_writes.entry(fp).or_insert(step + 1);
                                }
                            }
                            if let Some(slot) = session_slot {
                                slot.release();
                            }
                            if let Some(frame) = screen {
                                // The turn's Auto setting covers both reading the live desktop and
                                // the post-action screen. Never persist this as a screenshot grant.
                                let share = request.permission_mode == AiPermissionMode::Auto || tokio::select! {
                                    biased;
                                    _ = cancel.cancelled() => return,
                                    _ = tx.closed() => return,
                                    result = tokio::time::timeout_at(tool_end, frame.confirm(&tx, &request.model)) => match result {
                                        Ok(approved) => approved,
                                        Err(_) => {
                                            let _ = tx.send(AiStreamChunk::Error("Screenshot approval timed out.".into())).await;
                                            return;
                                        }
                                    },
                                };
                                if share && (frame.current)() {
                                    round.output.screens.insert(round.results.len(), frame);
                                } else {
                                    let mut meta: Value = serde_json::from_str(&out_text).unwrap();
                                    meta["note"] = json!("Screenshot not shared.");
                                    out_text = meta.to_string();
                                }
                            }

                            let _ = tx
                                .send(AiStreamChunk::ToolResult {
                                    tool_call_id: tc_id.clone(),
                                    output: out_text.clone(),
                                    is_error: is_err,
                                })
                                .await;
                            let model_result = if tc_name == "terminal_poll" && !is_err
                                && poll_fingerprint(&out_text).is_some_and(|hash| !polls.insert(hash))
                            {
                                "[cached] same as turn 1 for terminal_poll".to_string()
                            } else if let Some(scope) = &outputs {
                                scope.fit_result(&tc_name, parsed_args.as_ref().unwrap_or(&Value::Null), &out_text, false)
                            } else {
                                model_tool_result(&tc_name, &netcatty_domain::model_redaction::redact_result(&out_text))
                            };
                            let model_result = if privacy.enabled {
                                match privacy.redact_text(&model_result).await {
                                    Ok(redacted) => redacted,
                                    Err(err) => {
                                        let _ = tx.send(AiStreamChunk::Error(err)).await;
                                        return;
                                    }
                                }
                            } else {
                                model_result
                            };
                            round.results.push((model_result, is_err));
                        }
                        if let Some(budget) = &request.context_budget {
                            let estimated = context_live::round_tokens(budget, &round);
                            let _ = tx.send(AiStreamChunk::ContextDelta { estimated, tool_step: true }).await;
                        }
                        if let Some(rx) = steer_rx.as_mut() {
                            while let Ok(msg) = rx.try_recv() {
                                let trimmed = msg.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                let steered = if privacy.enabled {
                                    match privacy.redact_text(trimmed).await {
                                        Ok(redacted) => redacted,
                                        Err(err) => {
                                            let _ = tx.send(AiStreamChunk::Error(err)).await;
                                            return;
                                        }
                                    }
                                } else {
                                    trimmed.to_string()
                                };
                                round.steering.push(steered);
                            }
                        }
                        if privacy.enabled && !round.output.openai_reasoning_content.is_empty() {
                            match privacy
                                .redact_text(&round.output.openai_reasoning_content)
                                .await
                            {
                                Ok(redacted) => round.output.openai_reasoning_content = redacted,
                                Err(err) => {
                                    let _ = tx.send(AiStreamChunk::Error(err)).await;
                                    return;
                                }
                            }
                        }
                        rounds.push(round);

                        if step + 1 >= max_steps {
                            let active_jobs = if let Some(jobs) = &jobs {
                                tokio::select! {
                                    _ = cancel.cancelled() => return,
                                    result = tokio::time::timeout(Duration::from_secs(2), jobs(JobAction::Active, Value::Null)) =>
                                        result.ok().and_then(Result::ok).and_then(|ids| serde_json::from_str(&ids).ok()).unwrap_or_default(),
                                }
                            } else {
                                Vec::new()
                            };
                            // Regression guard #15 (#4224): emit explicit budget-exhausted state
                            let _ = tx
                                .send(AiStreamChunk::StepBudgetExhausted {
                                    steps_completed: max_steps,
                                    active_jobs,
                                })
                                .await;
                            let _ = tx.send(AiStreamChunk::Done).await;
                            return;
                        }
                    }
                }
            }
        });

        Ok(rx)
    }
}
