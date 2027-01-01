use super::*;
mod stream;

/// Submit a user prompt or system slash command cleanly against the real `CattyAiService`
/// and real configured providers from `SettingsRuntime`.
pub(super) fn submit_prompt_or_command(
    raw_text: &str,
    attachments: &[String],
    draft: Option<&draft_scope::Stamp>,
    agent: AiAgentKind,
    permission_mode: AiPermissionMode,
    _active_host_label: &str,
    _terminal_snapshot: Option<&str>,
    read_tools: Option<crate::shell::ai_context::ReadToolBridge>,
    terminal_scope: &str,
    runtime_arc: Arc<Mutex<LiveAiPanelRuntime>>,
    ai_service: Arc<CattyAiService>,
    cx: &mut App,
) {
    let labels=netcatty_ui::i18n::Messages::current(cx);
    let trimmed = raw_text.trim();
    let plugin = runtime_arc.lock().plugin.clone();
    let mut read_tools = read_tools.filter(|_| plugin.is_none());
    let plugin_turn = if let Some(binding) = &plugin {
        if binding.closed.is_cancelled() { return; }
        let Some(turn) = plugin_tools::Turn::new(&binding.tools) else {
            let mut panel = runtime_arc.lock();
            panel.panel_command_note = Some(labels.text("ai.chat.agentUnavailable").into());
            panel.keep_composer = true;
            drop(panel);
            cx.refresh_windows();
            return;
        };
        Some(turn)
    } else { None };
    if !should_submit_prompt_input(trimmed, !attachments.is_empty() || runtime_arc.lock().draft_files.iter().any(ChatFile::can_send_without_text)) {
        return;
    }

    // 1. Handle built-in system slash commands (port of ChatInput.tsx & quickMessages.ts)
    if let Some(sys_cmd) = parse_system_slash_command(trimmed) {
        if sys_cmd == "compact" {
            let mode = match permission_mode {
                AiPermissionMode::Observer => TransportPermissionMode::Observer,
                AiPermissionMode::Confirm => TransportPermissionMode::Confirm,
                AiPermissionMode::Auto => TransportPermissionMode::Auto,
            };
            if runtime_arc.lock().tool_integration_mode == "disabled" {
                read_tools = None;
            }
            let context = read_tools.as_ref().and_then(|bridge| bridge.system_prompt_context(terminal_scope, mode, cx));
            compaction::start(runtime_arc, agent, ai_service, read_tools.as_ref(), context, mode, cx);
            return;
        }
        let mut rt = runtime_arc.lock();
        rt.close_popovers();
        match sys_cmd {
            "stop" => {
                rt.stop_and_save(agent);
                rt.panel_command_note = Some("Stopped active AI turn.".to_string());
            }
            "rename" => {
                let title = trimmed
                    .get("/rename".len()..)
                    .unwrap_or("")
                    .trim();
                if title.is_empty() {
                    crate::chrome::overlays::toast_warning(labels.text("ai.chat.renameUsage"), None);
                } else if let Some(sid) = rt.active_session_id.clone() {
                    if let Some(store) = &rt.history_store {
                        match store.rename(&sid, title) {
                            Ok(()) => { rt.hydrate(); }
                            Err(err) => { crate::chrome::overlays::toast_error(err.to_string(), None); cx.refresh_windows(); return; }
                        }
                    } else if let Some(sess) = Arc::make_mut(&mut rt.sessions).iter_mut().find(|s| s.id == sid) {
                        sess.title = title.to_owned();
                    }
                    crate::chrome::overlays::toast_success(labels.format("ai.chat.renameDone",&[("title",title)]),None);
                } else {
                    crate::chrome::overlays::toast_warning(labels.text("ai.chat.renameNoActive"),None);
                }
            }
            _ => {}
        }
        drop(rt);
        cx.refresh_windows();
        return;
    }

    if draft.is_some() && !note_picker::allow_send(&runtime_arc.lock().draft_files,agent,labels) {return;}
    if !runtime_arc.lock().can_send(agent,labels){cx.refresh_windows();return;}
    let prompt = if !trimmed.is_empty() {
        trimmed.to_string()
    } else if attachments.is_empty() {String::new()} else {
        format!("Inspect attached context: {}", attachments.join(", "))
    };

    // 2. Append user message and resolve real configured provider + model
    let tool_integration_mode;
    let tls_exception_base;
    let request_and_assistant_id = {
        let mut rt = runtime_arc.lock();
        // Check before appending the user row. History and transport both use that row.
        if draft.is_some_and(|stamp| !rt.owns_draft(stamp)) {
            rt.keep_composer = true;
            return;
        }
        if rt.visible_agent(agent).0 == AiAgentKind::Catty {
            // Restore may have replaced vault preferences before settings.json changes.
            rt.settings_mtime = None;
        }
        rt.refresh_providers_from_settings();
        if rt.visible_agent(agent).0 == AiAgentKind::Catty && rt.active_provider().is_none() {
            rt.keep_composer = true;
            rt.panel_command_note = Some(labels.text("ai.chat.selectModel").into());
            drop(rt);
            cx.refresh_windows();
            return;
        }
        tool_integration_mode = rt.tool_integration_mode;
        // Drop the bridge itself so a disabled turn cannot create job, SFTP
        // or command executors even if a provider emits an unsolicited call.
        if tool_integration_mode == "disabled" {
            read_tools = None;
        }
        rt.close_popovers();
        rt.panel_command_note = None;
        if rt.is_streaming() { return; }

        let needs_opening_title=rt.active_record().is_none_or(|row| {
            crate::runtime::vault_runtime::chat_sessions::protected_title_version(&row).is_none() && row["title"].as_str().is_none_or(|title|title.is_empty() || title=="New Chat")
        });
        let pending_files=if draft.is_some() { rt.invalidate_draft(); std::mem::take(&mut rt.draft_files) } else { Vec::new() };
        let pending_skills = if draft.is_some() { std::mem::take(&mut rt.selected_user_skills) } else { Vec::new() };
        let selected_skill_slugs: Vec<String> = pending_skills.iter().map(|s| s.slug.to_string()).collect();
        let user_skills_ctx = rt.settings_dir.as_deref().filter(|_| plugin.is_none()).and_then(|dir| {
            crate::runtime::settings_runtime::skill_catalog::build_user_skills_context(
                dir,
                &prompt,
                &selected_skill_slugs,
            )
        });
        let user_id = format!("ai-msg-{}", uuid::Uuid::new_v4());
        rt.next_seq += 1;
        rt.reply.messages.push(LiveChatMessage { files: pending_files, selected_skill_slugs, ..LiveChatMessage::new(AiMessageRole::User, user_id.clone(), prompt.clone()) });

        let (visible_agent, _) = rt.visible_agent(agent);
        if visible_agent != AiAgentKind::Catty {
            let assistant_id = format!("ai-msg-{}", uuid::Uuid::new_v4());
            rt.next_seq += 1;
            let Some(launch) = rt.resolve_external_agent_launch(agent) else {
                rt.reply.messages.push(LiveChatMessage::new(
                    AiMessageRole::Assistant,
                    assistant_id,
                    labels.text("ai.chat.agentUnavailable").to_string(),
                ));
                rt.sync_active_session_snapshot(visible_agent);
                drop(rt);
                cx.refresh_windows();
                return;
            };
            let active_model = rt.active_model_id();
            let perm = match permission_mode {
                AiPermissionMode::Observer => TransportPermissionMode::Observer,
                AiPermissionMode::Confirm => TransportPermissionMode::Confirm,
                AiPermissionMode::Auto => TransportPermissionMode::Auto,
            };
            let prior_messages: Vec<netcatty_transport::AiMessage> = rt
                .reply
                .messages
                .iter()
                .filter(|m| m.id != user_id && !m.catty_input_rejected && !m.content.trim().is_empty())
                .map(|m| netcatty_transport::AiMessage {
                    exchanges: Vec::new(),
                    provider_continuation: None,
                    files: Vec::new(),
                    role: match m.role {
                        AiMessageRole::User => "user".to_owned(),
                        AiMessageRole::Assistant => "assistant".to_owned(),
                        AiMessageRole::Tool => "tool".to_owned(),
                    },
                    content: m.content.clone(),
                    tool_call_id: None,
                    name: None,
                })
                .collect();
            let bridged = netcatty_transport::external_agent::build_external_bridge_context(&prior_messages);
            let mut prefix_parts = Vec::new();
            let codebuddy = launch.kind == ExternalAgentKind::CodeBuddy;
            if codebuddy || tool_integration_mode != "skills" {
                prefix_parts.push(if read_tools.is_some() {
                    "This is the Netcatty terminal sidebar. For terminal questions, including the current directory, call Netcatty get_environment this turn. Use terminal_execute with the connected target's sessionId for shell commands. Ask which session if ambiguous. If tools are unavailable or permission is denied, stop and say so. Never substitute the agent's local workspace or another host."
                } else {
                    "Netcatty terminal tools are unavailable this turn. Tell the user if a request needs them. The agent's local workspace is not the user's terminal."
                }.to_owned());
            } else if tool_integration_mode=="skills" && read_tools.is_some(){
                prefix_parts.push(netcatty_transport::external_mcp_loopback::skills::INSTRUCTIONS.to_string());
            }
            if let Some(skills_ctx) = user_skills_ctx.as_deref() {
                prefix_parts.push(format!("## User Skills\n\n{skills_ctx}"));
            }
            let privacy_config=manager_titles::check_privacy_setting(&rt);
            let private_turn = privacy_config.as_ref().is_ok_and(|cfg| cfg.as_ref().is_some_and(|p| p.enabled));
            let current_files=&rt.reply.messages.last().expect("appended user message").files;
            let direct_attachment=current_files.iter().any(|file|!file.inline());
            let prompt_owned=attachments::prompt_with_files(&prompt,current_files,true);
            let policy_result=privacy_config.and_then(|cfg|ai_service.set_privacy_config(cfg));
            if policy_result.is_err() || (private_turn && direct_attachment){
                if policy_result.is_err(){ai_service.mark_privacy_invalid();}
                let user=rt.reply.messages.pop().expect("appended user message");
                if draft.is_some() { rt.draft_files = user.files; rt.selected_user_skills = pending_skills; }
                rt.keep_composer=true;
                rt.panel_command_note=Some(policy_result.err().unwrap_or_else(||labels.text("ai.privacy.agentAttachment").into()));
                drop(rt);
                cx.refresh_windows();
                return;
            }
            let privacy_bridge=ai_service.privacy_bridge();
            use crate::chrome::settings::tab_ai::{claude_config,codebuddy_config,cursor};
            use netcatty_transport::external_agent::ExternalAgentKind;
            let root=rt.settings_dir.as_deref();
            let options = match launch.kind {
                ExternalAgentKind::ClaudeCode => claude_config::for_launch(
                    root, &launch.agent_id, &launch.command,
                ).map(|(config, revision)| (config, None, None, revision)),
                ExternalAgentKind::Cursor if !launch.cursor_cli => cursor::for_launch(
                    root, &launch.agent_id, &launch.command, &launch.args,
                ).map(|config| {
                    let revision = config.revision;
                    (Default::default(), Some(config), None, revision)
                }),
                ExternalAgentKind::CodeBuddy => codebuddy_config::for_launch(
                    root, &launch.agent_id, &launch.command, &launch.args,
                ).map(|(config, revision)| (Default::default(), None, config, revision)),
                _ => Ok(Default::default()),
            };
            let (claude_options, cursor_options, codebuddy_options, profile) = match options {
                Ok(options) => options,
                Err(key) => {
                    let user = rt.reply.messages.pop().expect("pending user turn");
                    if draft.is_some() { rt.draft_files = user.files; rt.selected_user_skills = pending_skills; }
                    rt.keep_composer = true;
                    rt.panel_command_note = Some(labels.text(key).into());
                    drop(rt);
                    cx.refresh_windows();
                    return;
                }
            };
            let identity = launch.session_identity(perm).with_local_profile(profile);
            let (thread_id, replay) = rt.external_resume(&identity);
            let history = (!bridged.is_empty()).then(|| bridged.iter()
                .map(|m| format!("{}: {}", m.role, m.content))
                .collect::<Vec<_>>().join("\n"));
            let fallback_history = if replay {
                prefix_parts.extend(history);
                None
            } else if identity.acp {
                history
            } else { None };
            let bridge_prefix = (!prefix_parts.is_empty()).then(|| prefix_parts.join("\n\n"));
            let model_opt = (!active_model.trim().is_empty()).then_some(active_model.clone());
            rt.reply.messages.push(LiveChatMessage {
                model: model_opt.clone(),
                provider_id: Some(launch.runtime_id.clone()),
                streaming: true,
                tool_group_expanded: true,
                activities_expanded: true,
                ..LiveChatMessage::new(AiMessageRole::Assistant, assistant_id.clone(), String::new())
            });
            let previous = rt.active_session_id.clone();
            if !rt.sync_active_session_snapshot(visible_agent) {
                rt.reply.messages.pop();
                let user = rt.reply.messages.pop().expect("pending user turn");
                if draft.is_some() { rt.draft_files = user.files; rt.selected_user_skills = pending_skills; }
                if previous.is_none() {
                    Arc::make_mut(&mut rt.sessions).remove(0);
                    rt.active_session_id = None;
                }
                rt.keep_composer = true;
                drop(rt);
                cx.refresh_windows();
                return;
            }
            let chat_id = rt.active_session_id.clone().expect("session created before sending");
            let unsafe_resume = thread_id.as_deref().is_some_and(|id| {
                !rt.safe_external_resume(&chat_id, &identity, id, private_turn)
            });
            let (thread_tx, thread_rx) = async_channel::bounded::<String>(1);
            let turn_id = format!("ext-turn-{}", uuid::Uuid::new_v4());
            let Ok(mut turn_guard) = turn_coordinator::TurnCoordinator::begin_turn(
                &rt.coordinator,
                &chat_id,
                turn_id.clone(),
            ) else {
                rt.panel_command_note = Some(turn_coordinator::busy_error_code().into());
                drop(rt);
                cx.refresh_windows();
                return;
            };
            rt.coordinator.lock().record_user_goal(&chat_id, &prompt);
            let cancel = CancellationToken::new();
            rt.reply.cancel = Some(cancel.clone());
            let steering = matches!(launch.kind, ExternalAgentKind::CodexAppServer | ExternalAgentKind::ClaudeCode).then(|| {
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                rt.reply.native_steer_tx = Some(tx);
                rt.reply.native_steer_ready = launch.kind == ExternalAgentKind::CodexAppServer;
                rx
            });
            let cli_cancel=cancel.child_token();
            // The sidebar owns its session scope even when the public HTTP server is running.
            let use_mcp = !codebuddy && tool_integration_mode == "mcp";
            let dispatcher=read_tools.as_ref().map(|bridge|{
                bridge.skills_dispatcher(terminal_scope,&chat_id,attachments::visible_files(&rt.reply.messages),
                    perm,use_mcp,cli_cancel.clone(),cx).map(|handler|(chat_id.clone(),handler))
            }).transpose();
            drop(rt);
            cx.refresh_windows();

            let (tx, rx) = async_channel::unbounded::<AiStreamChunk>();
            let stream_cancel = cancel.clone();
            let privacy_chat=chat_id.clone();
            let resume_error=labels.text("ai.privacy.agentResume").to_string();
            crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
                let turn_started = tokio::time::Instant::now();
                let _ = tx
                    .send(AiStreamChunk::TurnStart {
                        turn_id: turn_guard.turn_id().to_owned(),
                    })
                    .await;
                let cwd = {
                    let dir = netcatty_transport::local_pty::netcatty_temp_dir()
                        .join("external-agent-cwd");
                    let _ = std::fs::create_dir_all(&dir);
                    if dir.is_dir() {
                        dir
                    } else {
                        std::env::temp_dir()
                    }
                };
                let _revoke=cli_cancel.drop_guard();
                if unsafe_resume {
                    let _ = tx.send(AiStreamChunk::Error(resume_error)).await;
                    return;
                }
                use netcatty_transport::ai_model_privacy::external;
                let (privacy,prompt_owned,bridge_prefix,fallback_history)=match external::prepare_with_history(privacy_bridge,&privacy_chat,private_turn,prompt_owned,bridge_prefix,fallback_history).await{
                    Ok(fields)=>fields,
                    Err(error)=>{let _=tx.send(AiStreamChunk::Error(error)).await;return;}
                };
                let tx=external::display_sender(&privacy,tx);
                let dispatcher=match dispatcher{
                    Ok(dispatcher)=>dispatcher,
                    Err(error)=>{let _=tx.send(AiStreamChunk::Error(error)).await;return;}
                };
                use netcatty_transport::external_mcp_loopback::skills;
                let use_cli = !codebuddy && tool_integration_mode == "skills";
                let result = external::guarded(privacy,skills::with_turn(dispatcher,use_cli,cancel.clone(),async {
                // CodeBuddy installs its own ACP config from this same turn.
                let live_mcp = if use_mcp { skills::turn_endpoint() } else { None };
                let save_thread = |id: &str| {
                    let _ = thread_tx.try_send(id.to_owned());
                };
                match launch.kind {
                    ExternalAgentKind::OpenCode if launch.opencode_server() => {
                        netcatty_transport::external_agent::run_opencode_turn(
                            netcatty_transport::external_agent::OpenCodeRequest {
                                command: &launch.command,
                                cwd: &cwd,
                                prompt: &prompt_owned,
                                system_context: bridge_prefix.as_deref(),
                                model: model_opt.as_deref(),
                                resume_session_id: thread_id.as_deref(),
                                mcp: live_mcp.as_ref().map(|(url, token)| (url.as_str(), token.as_str())),
                                tool_integration_mode,
                                permission_mode: perm,
                            },
                            &cancel, Some(&tx), Some(&save_thread),
                        ).await
                    }
                    netcatty_transport::external_agent::ExternalAgentKind::CodexSdk |
                    netcatty_transport::external_agent::ExternalAgentKind::CodexAppServer => {
                        let mcp_servers = live_mcp.as_ref().map(|(url, token)| {
                            netcatty_transport::external_agent::build_codex_mcp_servers(url, token)
                        });
                        use netcatty_transport::external_agent::{
                            run_managed_codex_turn, run_steerable_codex_turn, CodexRequest,
                        };
                        let request = CodexRequest {
                            command: &launch.command,
                            cwd: &cwd,
                            prompt: &prompt_owned,
                            allow_native_questions: launch.allow_native_questions,
                            permission_mode: perm,
                            model: model_opt.as_deref(),
                            thread_id: thread_id.as_deref(),
                            system_context: bridge_prefix.as_deref(),
                            mcp_servers,
                        };
                        if let Some(steering) = steering {
                            run_steerable_codex_turn(request, &cancel, &tx, Some(&save_thread), steering)
                                .await
                        } else {
                            run_managed_codex_turn(launch.kind, request, &cancel, Some(&tx), Some(&save_thread))
                                .await
                        }
                    }
                    netcatty_transport::external_agent::ExternalAgentKind::GrokStreaming => {
                        let full_prompt = match bridge_prefix.as_deref() {
                            Some(ctx) => format!("{ctx}\n\n{prompt_owned}"),
                            None => prompt_owned,
                        };
                        netcatty_transport::external_agent::run_grok_turn(
                            netcatty_transport::external_agent::GrokRequest {
                                command: &launch.command,
                                cwd: &cwd,
                                prompt: &full_prompt,
                                permission_mode: perm,
                                model: model_opt.as_deref(),
                                session_id: thread_id.as_deref(),
                                tool_mode: tool_integration_mode,
                                mcp: live_mcp.as_ref().map(|(url,token)| (url.as_str(),token.as_str())),
                            },
                            &cancel, Some(&tx), Some(&save_thread),
                        ).await
                    }
                    netcatty_transport::external_agent::ExternalAgentKind::ClaudeCode => {
                        let claude_mcp = live_mcp.as_ref().map(|(url, token)| {
                            netcatty_transport::external_agent::build_claude_mcp_config_json(
                                url, token,
                            )
                        });
                        use netcatty_transport::external_agent::{run_steerable_claude_turn, ClaudeRequest};
                        run_steerable_claude_turn(
                            ClaudeRequest {
                                command: &launch.command,
                                cwd: &cwd,
                                prompt: &prompt_owned,
                                permission_mode: perm,
                                model: model_opt.as_deref(),
                                resume_session_id: thread_id.as_deref(),
                                mcp_config_json: claude_mcp.as_deref(),
                                system_context: bridge_prefix.as_deref(),
                                tool_integration_mode: Some(tool_integration_mode),
                            },
                            &claude_options,
                            &cancel,
                            &tx,
                            Some(&save_thread),
                            steering.expect("Claude Code gets a native steering channel"),
                        )
                        .await
                    }
                    _ => {
                        let full_prompt = match bridge_prefix.as_deref() {
                            Some(ctx) => format!("{ctx}\n\n{prompt_owned}"),
                            None => prompt_owned,
                        };
                        let mcp_servers = live_mcp
                            .as_ref()
                            .map(|(url, token)| {
                                netcatty_transport::external_agent::build_acp_mcp_servers(
                                    url, token,
                                )
                            })
                            .unwrap_or_default();
                        let arg_refs: Vec<&str> = launch.args.iter().map(String::as_str).collect();
                        netcatty_transport::external_agent::run_configured_acp_turn(
                            launch.kind,
                            netcatty_transport::external_agent::AcpRequest {
                                cursor_api_key: cursor_options.as_ref().map(|c|c.key.as_str()),
                                allow_native_questions: launch.allow_native_questions,
                                command: cursor_options.as_ref().map_or(&launch.command, |c|&c.command),
                                args: &arg_refs,
                                cwd: &cwd,
                                prompt: &full_prompt,
                                permission_mode: perm,
                                mcp_servers,
                                session_id: thread_id.as_deref(),
                            },
                            codebuddy_options.as_ref(),
                            &cancel,
                            Some(&tx),
                            Some(&save_thread),
                            fallback_history.as_deref(),
                        )
                        .await
                    }
                }
                })).await;
                let duration_ms = turn_started.elapsed().as_millis() as u64;
                let tid = turn_guard.turn_id().to_owned();
                match result {
                    Ok(_) => {
                        turn_guard.mark_ok();
                        let _ = tx.send(AiStreamChunk::Performance { duration_ms, steps: 1 }).await;
                        let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: tid, ok: true }).await;
                        let _ = tx.send(AiStreamChunk::Done).await;
                    }
                    Err(err) => {
                        let _ = tx.send(AiStreamChunk::TurnEnd { turn_id: tid, ok: false }).await;
                        let _ = tx.send(AiStreamChunk::Error(err)).await;
                    }
                }
                drop(turn_guard);
            });

            let rt_stream = runtime_arc.clone();
            cx.spawn(async move |async_app: &mut AsyncApp| {
                let mut stream = stream::ReplyStream::new(rx);
                let mut thread = Some(thread_rx);
                while let Some(chunk) = stream.next_with_thread(&mut thread, |id| {
                    if !stream_cancel.is_cancelled() {
                        rt_stream.lock().record_external_thread(&chat_id, &assistant_id, &identity, id, private_turn);
                    }
                }).await {
                    if stream_cancel.is_cancelled() {
                        break;
                    }
                    rt_stream
                        .lock()
                        .apply_reply_chunk(&chat_id, &assistant_id, chunk, visible_agent);
                    let _ = async_app.update(|cx| cx.refresh_windows());
                }
            })
            .detach();
            return;
        }

        let resolved_provider = rt.active_provider().cloned();
        tls_exception_base = resolved_provider.as_ref().and_then(|p| p.config.tls_exception_base());
        let active_model = rt.active_model_id();

        let assistant_id = format!("ai-msg-{}", uuid::Uuid::new_v4());
        rt.next_seq += 1;

        if let Some(provider) = resolved_provider {
            if active_model.is_empty() {
                // Official AIChatSidePanel.tsx:1922 — provider has no default model
                rt.reply.messages.push(LiveChatMessage::new(AiMessageRole::Assistant, assistant_id, labels.text("ai.chat.noProviderModel").to_string()));
                rt.sync_active_session_snapshot(agent);
                None
            } else if provider.endpoint(&active_model).trim().is_empty() {
                // A provider without any usable endpoint is not configured yet: guide the
                // user instead of failing the turn with a transport connection error.
                rt.reply.messages.push(LiveChatMessage::new(AiMessageRole::Assistant, assistant_id, labels.text("ai.chat.noProvider").to_string()));
                rt.sync_active_session_snapshot(agent);
                None
            } else {
                let perm = match permission_mode {
                    AiPermissionMode::Observer => TransportPermissionMode::Observer,
                    AiPermissionMode::Confirm => TransportPermissionMode::Confirm,
                    AiPermissionMode::Auto => TransportPermissionMode::Auto,
                };
                let mut prompt_context = read_tools
                    .as_ref()
                    .and_then(|bridge| bridge.system_prompt_context(terminal_scope, perm, cx));
                if let Some(ctx) = prompt_context.as_mut() {
                    ctx.user_skills_context = user_skills_ctx.clone();
                }
                let offered = plugin_turn.as_ref().map(plugin_tools::Turn::specs).or_else(||read_tools
                    .as_ref()
                    .map(|bridge| bridge.offered_tools(prompt_context.as_ref())))
                    .unwrap_or_default();
                rt.reply.messages.push(LiveChatMessage { model: Some(active_model.clone()), provider_id: Some(provider.config.provider_id.as_str().to_owned()), streaming: true, tool_group_expanded: true, activities_expanded: true, ..LiveChatMessage::new(AiMessageRole::Assistant, assistant_id.clone(), String::new()) });
                let previous = rt.active_session_id.clone();
                if !rt.sync_active_session_snapshot(agent) {
                    rt.reply.messages.pop();
                    let user = rt.reply.messages.pop().expect("pending user turn");
                    if draft.is_some() { rt.draft_files = user.files; rt.selected_user_skills = pending_skills; }
                    if previous.is_none() {
                        Arc::make_mut(&mut rt.sessions).remove(0);
                        rt.active_session_id = None;
                    } else {
                        let messages = rt.reply.messages.clone();
                        if let Some(chat) = Arc::make_mut(&mut rt.sessions).iter_mut().find(|s| Some(&s.id) == previous.as_ref()) {
                            chat.messages = messages;
                        }
                    }
                    rt.keep_composer = true;
                    drop(rt);
                    cx.refresh_windows();
                    return;
                }
                rt.begin_context_reading(&provider, &active_model);
                // The summary may replace every substantive prompt. Read the
                // original text before replay adds attachment and terminal data.
                let user_goal = rt.retained_task();
                let history = compaction::replay(&rt,&user_id,&offered);

                let cancel = plugin.as_ref().map(|p| p.closed.child_token()).unwrap_or_default();
                rt.reply.cancel = Some(cancel.clone());

                let kind = provider.provider_kind(&active_model);
                let reasoning=provider.reasoning_profile(&active_model).wire(&rt.thinking_level,
                    provider.config.advanced_params.as_ref().and_then(|p|p.reasoning_effort.as_deref()).unwrap_or_default());
                let responses_config=provider.responses_config(&active_model);
                let anthropic_history = (kind == AiProviderKind::Anthropic).then(|| {
                    let summary = rt.active_record().is_some_and(|v| v["contextCompaction"]["summary"].as_str().is_some_and(|s| !s.is_empty()));
                    let deepseek = provider.config.provider_id.as_str()=="deepseek" ||
                        provider.config.base_url.as_deref().unwrap_or_default().to_ascii_lowercase().contains("deepseek.com") ||
                        [&active_model,&provider.default_model].iter().any(|m|m.to_ascii_lowercase().contains("deepseek"));
                    netcatty_transport::AiAnthropicHistory { source:provider.continuation_source(&active_model), strip_signed_history: summary && !deepseek, require_signed_history:deepseek }
                });
                let base_url = provider.endpoint(&active_model);
                let api_key = provider.credential(&active_model);
                let context_budget = Some(netcatty_transport::AiContextBudget {
                    provider_id: provider.config.provider_id.as_str().into(),
                    context_window: netcatty_domain::ai_context_window::resolve(
                        &active_model,
                        provider.config.context_window,
                        provider.config.model_context_windows.get(active_model.trim()).copied(),
                    ),
                });
                let config = provider.config;
                let params = config.advanced_params.unwrap_or_default();
                // Electron's Catty system prompt (`cattyAgent/systemPrompt.ts`), assembled from the
                // live shell. The terminal snapshot is not injected: Electron leaves environment
                // discovery to `get_environment` / `terminal_read_context`.
                let mut system_prompt = netcatty_transport::ai::system_prompt::build_system_prompt(
                    &prompt_context.unwrap_or_else(|| {
                        netcatty_transport::ai::system_prompt::SystemPromptContext {
                            scope_type:
                                netcatty_transport::ai::system_prompt::SystemPromptScope::Global,
                            scope_label: None,
                            hosts: Vec::new(),
                            permission_mode: perm,
                            web_search_enabled: false,
                            user_skills_context: user_skills_ctx,
                            plugin_context: plugin_turn.as_ref().map(plugin_tools::Turn::context),
                        }
                    }),
                );
                if let Some(chat_key) = rt.active_session_id.as_deref() {
                    let mut coord = rt.coordinator.lock();
                    if let Some(goal) = user_goal.as_deref() {
                        coord.record_retained_user_task(chat_key, goal);
                    }
                    // Transport restores a missing goal as a user message after pruning.
                    if let Some(state_block) = coord.reinjection_block(chat_key, user_goal.is_none()) {
                        system_prompt.push_str("\n\n");
                        system_prompt.push_str(&state_block);
                    }
                }
                let mut req = AiTurnRequest {
                    // Some also enables the one-shot 413 retry for image-only turns.
                    user_goal: Some(user_goal.unwrap_or_default()),
                    context_budget,
                    anthropic_history,
                    responses_config,
                    reasoning,
                    provider: kind,
                    base_url,
                    api_key,
                    model: active_model,
                    system_prompt: Some(system_prompt),
                    messages: history,
                    tools: offered,
                    permission_mode: perm,
                    temperature: params.temperature.map(|v| v as f32),
                    max_tokens: params.max_tokens,
                    max_steps: Some(rt.max_iterations),
                    idle_timeout_secs: Some(rt.response_idle_secs.into()),
                    command_timeout_secs: Some(rt.command_timeout_secs.into()),
                    extra_headers: config.custom_headers.unwrap_or_default().into_iter().collect(),
                };
                opencode_headers(&req.base_url,rt.active_session_id.as_deref(),&mut req.extra_headers);
                let opening_title=needs_opening_title.then(||LiveAiPanelRuntime::title_from_messages(&rt.reply.messages));
                let sampling = netcatty_transport::ai::ChatSampling {
                    top_p: params.top_p,
                    frequency_penalty: params.frequency_penalty,
                    presence_penalty: params.presence_penalty,
                };
                Some((req, sampling, rt.active_session_id.clone().expect("session created before sending"), assistant_id, cancel,opening_title))
            }
        } else {
            // Official AIChatSidePanel.tsx:1907 — no configured provider
            rt.reply.messages.push(LiveChatMessage::new(AiMessageRole::Assistant, assistant_id, labels.text("ai.chat.noProvider").to_string()));
            rt.sync_active_session_snapshot(agent);
            None
        }
    };

    cx.refresh_windows();

    // 3. Stream real SSE chunks from CattyAiService (tokio worker) -> GPUI foreground executor
    let Some((req, sampling, chat_id, assistant_id, cancel,opening_title)) = request_and_assistant_id else {
        return;
    };

    let (init_tx, init_rx) = async_channel::bounded(1);
    let (blocklist_snapshot, grant_dir_snapshot, visible_files, privacy_sync, summary_profile, summary_scope) = {
        let rt = runtime_arc.lock();
        (
            rt.command_blocklist.clone(),
            rt.settings_dir.clone(),
            attachments::visible_files(&rt.reply.messages),
            manager_titles::sync_privacy_to_service(&rt, &ai_service),
            rt.history_store.as_ref().map(|store| store.profile().to_owned()),
            serde_json::json!([rt.scope.id(), rt.scope.host_ids, rt.scope.members, rt.scope.focused_member, rt.scope.plugin_owner]).to_string(),
        )
    };
    if let Err(reason) = privacy_sync {
        runtime_arc.lock().panel_command_note = Some(reason);
        cx.refresh_windows();
        return;
    }
    // Freeze this turn's server list before credential resolution yields. Another
    // window may start a turn with different integration settings meanwhile.
    let mut svc = ai_service.for_scoped_chat_turn(
        blocklist_snapshot, &chat_id, summary_profile.as_deref().filter(|_| plugin.is_none()), &summary_scope,
    );
    svc.sampling = sampling;
    if plugin.is_none() {
    let mcp_configs = grant_dir_snapshot.clone()
        .filter(|_| tool_integration_mode == "mcp")
        .and_then(|dir| crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir).ok())
        .and_then(|rt| rt.settings().ai.extras.get("mcpServers").cloned())
        .and_then(|v| v.as_array().cloned())
        .map(|items| {
            items
                .into_iter()
                .filter_map(|item| {
                    if !item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
                        return None;
                    }
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_string();
                    let transport = item
                        .get("transport")
                        .and_then(|v| v.as_str())
                        .unwrap_or("stdio");
                    if transport.eq_ignore_ascii_case("http") || transport.eq_ignore_ascii_case("sse")
                    {
                        let url = item
                            .get("url")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())?
                            .to_string();
                        Some(netcatty_transport::types::McpServerConfig::Http {
                            name,
                            url,
                            headers: std::collections::HashMap::new(),
                        })
                    } else {
                        let command = item
                            .get("command")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())?
                            .to_string();
                        let args = item
                            .get("args")
                            .and_then(|v| v.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|a| a.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some(netcatty_transport::types::McpServerConfig::Stdio {
                            name,
                            command,
                            args,
                            env: std::collections::HashMap::new(),
                        })
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    svc.sync_mcp_servers(mcp_configs);
    netcatty_transport::ai::permission_grants::configure_permission_grants_dir(grant_dir_snapshot);
    }
    let cards = runtime_arc.lock().reply.poll_cards.clone();
    let jobs = read_tools.as_ref()
        .and_then(|bridge| bridge.job_executor(terminal_scope, &chat_id, cancel.clone(), cards, cx));
    runtime_arc.lock().reply.stop_jobs = jobs.as_ref().map(|(_, stop)| stop.clone());
    let jobs = jobs.map(|(executor, _)| executor);
    let sftp = read_tools.as_ref().and_then(|bridge| bridge.sftp_turn(terminal_scope, cx));
    runtime_arc.lock().reply.sftp = sftp.as_ref().map(Arc::downgrade).unwrap_or_default();
    let (executor, outputs) = read_tools
        .map(|bridge| bridge.executor(terminal_scope.to_owned(), chat_id.clone(), cancel.clone(), visible_files, sftp))
        .map(|(executor, outputs)| (Some(executor), outputs))
        .unwrap_or_default();
    let (executor, artifacts) = if let Some(turn) = plugin_turn {
        let (tx, rx) = async_channel::bounded(16);
        (Some(turn.executor(tx)), Some(rx))
    } else { (executor, None) };
    let (steer_tx, steer_rx) = tokio::sync::mpsc::unbounded_channel();
    runtime_arc.lock().reply.steer_tx = Some(steer_tx);
    let stream_cancel = cancel.clone();
    crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
        let res = match tokio::task::spawn_blocking(move || resolve_chat_credentials(req)).await {
            Ok(Ok(request)) => {
                svc.stream_chat_with_jobs_and_steer(
                    request,
                    cancel,
                    executor,
                    outputs,
                    jobs,
                    Some(steer_rx),
                    tls_exception_base,
                )
                .await
            }
            Ok(Err(error)) => Err(error),
            Err(error) => Err(netcatty_transport::TransportError::Io(error.to_string())),
        };
        let _ = init_tx.send(res).await;
    });

    let catty_turn_guard = {
        let rt = runtime_arc.lock();
        turn_coordinator::TurnCoordinator::begin_turn(
            &rt.coordinator,
            &chat_id,
            format!("catty-turn-{}", uuid::Uuid::new_v4()),
        )
        .ok()
    };
    let rt_stream = runtime_arc.clone();
    cx.spawn(async move |async_app: &mut AsyncApp| {
        let mut catty_turn_guard = catty_turn_guard;
        let mut rejected_input = false;
        match init_rx.recv().await {
            Ok(Ok(rx)) => {
                let mut stream = stream::ReplyStream::new(rx);
                while let Some(chunk) = stream.next().await {
                    if stream_cancel.is_cancelled() { break; }
                    if matches!(chunk, AiStreamChunk::UserInputRejected) { rejected_input = true; }
                    if matches!(chunk, AiStreamChunk::Done) {
                        if let Some(g) = catty_turn_guard.as_mut() {
                            g.mark_ok();
                        }
                    }
                    let pending = match &chunk {
                        AiStreamChunk::ToolApprovalRequired { tool_call_id, tool_name, .. }
                            if tool_name.starts_with("sftp_") => Some(tool_call_id.clone()),
                        _ => None,
                    };
                    {
                        let mut rt = rt_stream.lock();
                        if let Some(rx) = &artifacts {
                            plugin_cards::collect(&mut rt, &chat_id, &assistant_id, rx);
                        }
                        rt.apply_reply_chunk(&chat_id, &assistant_id, chunk, agent);
                    }
                    if let Some(call) = pending {
                        let runtime = rt_stream.clone();
                        let chat = chat_id.clone();
                        let assistant = assistant_id.clone();
                        let cancel = stream_cancel.clone();
                        async_app.spawn(async move |cx| {
                            while !cancel.is_cancelled() {
                                let waiting = cx.update(|cx| runtime.lock().check_sftp_approval(
                                    &chat, &assistant, &call, agent, cx,
                                ));
                                if !waiting { break; }
                                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                            }
                        }).detach();
                    }
                    let _ = async_app.update(|cx| cx.refresh_windows());
                }
            }
            failure => {
                if stream_cancel.is_cancelled() { return; }
                let error = match failure {
                    Ok(Err(error)) => error.to_string(),
                    Err(_) => "AI stream task exited unexpectedly.".to_owned(),
                    Ok(Ok(_)) => unreachable!(),
                };
                rt_stream.lock().apply_reply_chunk(&chat_id, &assistant_id, AiStreamChunk::Error(error), agent);
                let _ = async_app.update(|cx| cx.refresh_windows());
            }
        }
        if let Some(expected)=opening_title.filter(|_| !rejected_input) {
            let _=async_app.update(|cx|opening_titles::start(&rt_stream,ai_service,chat_id,expected,stream_cancel,cx));
        }
    })
    .detach();
}

// ---------------------------------------------------------------------------
// Main Renderer (`AIChatPanelContent.tsx` + `ChatMessageList.tsx` + `ChatInput.tsx`)
// ---------------------------------------------------------------------------

pub(crate) fn vault_navigation(dispatch: SidePanelDispatcher) -> netcatty_chat_ui::ai::tool_artifacts::VaultArtifactNavigate {
    use netcatty_chat_ui::ai::tool_artifacts::VaultArtifactNavigation as Target;
    use crate::model::VaultNavSection;
    Rc::new(move |target, w, cx| {
        let action = match target {
            Target::Snippets => SidePanelAction::OpenVaultSection(VaultNavSection::Scripts),
            Target::Notes => SidePanelAction::OpenVaultSection(VaultNavSection::Notes),
            Target::Hosts => SidePanelAction::OpenVaultSection(VaultNavSection::Hosts),
            Target::Snippet(id) => SidePanelAction::OpenVaultSnippet(id),
            Target::Note(id) => SidePanelAction::NotesSelect(id),
            Target::Host(id) => SidePanelAction::OpenVaultHost(id),
        };
        dispatch(action, w, cx)
    })
}
