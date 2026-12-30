//! Conversation-only Agent Sessions (`ai.agent-sessions`) for plugins.
//! Mirrors Electron `electron/plugins/agent/agentService.cjs`.

use super::*;

impl PluginAiBroker {
    pub fn agent_list_backends(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        provider: Option<HostAiProviderConfig>,
    ) -> Result<Json, &'static str> {
        let now = now_ms();
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin Agent operation unavailable");
        }
        state.prune(now);
        if state.agent_backends.len() >= 256 {
            return Err("Plugin Agent handle limit reached");
        }
        let backend_ref = format!("agb_{}", uuid::Uuid::new_v4().simple());
        let (label, status, reason) = match &provider {
            Some(p) => (p.label.clone(), "supported", "ready"),
            None => ("Catty".to_owned(), "unavailable", "unconfigured"),
        };
        state.agent_backends.insert(
            backend_ref.clone(),
            AgentBackendLease {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                provider,
                expires_at: now + CHAT_TTL_MS,
            },
        );
        Ok(json!({
            "items": [{
                "backendRef": backend_ref,
                "backend": "catty",
                "label": label,
                "status": status,
                "reason": reason,
            }]
        }))
    }

    pub fn agent_select_targets(
        &self,
        plugin_id: &str,
        runtime_id: u64,
    ) -> Result<Json, &'static str> {
        let now = now_ms();
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin Agent operation unavailable");
        }
        state.prune(now);
        if state.agent_selections.len() >= 256 {
            return Err("Plugin Agent handle limit reached");
        }
        let selection_handle = format!("ags_{}", uuid::Uuid::new_v4().simple());
        let expires_at = now + CHAT_TTL_MS;
        state.agent_selections.insert(
            selection_handle.clone(),
            AgentSelection {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                expires_at,
            },
        );
        Ok(json!({
            "selectionHandle": selection_handle,
            "expiresAt": expires_at,
            "items": []
        }))
    }

    pub fn agent_list_chats(&self, plugin_id: &str) -> Result<Json, &'static str> {
        let state = self.state.lock();
        if state.closed {
            return Err("Plugin Agent operation unavailable");
        }
        let mut items: Vec<_> = state
            .agent_conversations
            .values()
            .filter(|c| c.plugin_id == plugin_id)
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let out: Vec<Json> = items
            .into_iter()
            .take(100)
            .map(|c| {
                json!({
                    "conversationRef": c.conversation_ref,
                    "title": c.title,
                    "backend": c.backend,
                    "updatedAt": c.updated_at,
                })
            })
            .collect();
        Ok(json!({ "items": out }))
    }

    pub fn agent_open_chat(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let backend_ref = params["backendRef"]
            .as_str()
            .ok_or("Plugin Agent operation unavailable")?;
        let selection_handle = params["selectionHandle"]
            .as_str()
            .ok_or("Plugin Agent operation unavailable")?;
        let conv_ref_opt = params.get("conversationRef").and_then(Json::as_str);

        let now = now_ms();
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin Agent operation unavailable");
        }
        state.prune(now);

        if state.agent_chats.len() >= MAX_CHATS || state.agent_chats.values()
            .filter(|c| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
            .count() >= MAX_CHATS_PER_RUNTIME {
            return Err("Plugin Agent chat limit reached");
        }
        let backend = state
            .agent_backends
            .get(backend_ref)
            .filter(|b| b.plugin_id == plugin_id && b.runtime_id == runtime_id && b.expires_at > now)
            .ok_or("Plugin Agent operation unavailable")?;
        let provider = backend
            .provider
            .clone()
            .ok_or("Plugin Agent operation unavailable")?;
        let backend_exp = backend.expires_at;

        let selection_exp = state
            .agent_selections
            .get(selection_handle)
            .filter(|s| s.plugin_id == plugin_id && s.runtime_id == runtime_id && s.expires_at > now)
            .map(|s| s.expires_at)
            .ok_or("Plugin Agent operation unavailable")?;

        let conversation_ref = if let Some(existing_ref) = conv_ref_opt {
            if !state
                .agent_conversations
                .get(existing_ref)
                .is_some_and(|c| c.plugin_id == plugin_id)
            {
                return Err("Plugin Agent conversation not found");
            }
            existing_ref.to_owned()
        } else {
            let new_ref = format!("agv_{}", uuid::Uuid::new_v4().simple());
            state.agent_conversations.insert(
                new_ref.clone(),
                AgentConversation {
                    plugin_id: plugin_id.to_owned(),
                    conversation_ref: new_ref.clone(),
                    title: "Global Agent chat".to_owned(),
                    backend: "catty".to_owned(),
                    messages: Vec::new(),
                    updated_at: now,
                },
            );
            new_ref
        };

        let chat_handle = format!("agc_{}", uuid::Uuid::new_v4().simple());
        let expires_at = backend_exp.min(selection_exp);
        let backend_label = provider.label.clone();
        state.agent_chats.insert(
            chat_handle.clone(),
            AgentChat {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                conversation_ref: conversation_ref.clone(),
                provider,
                expires_at,
                active_turn: None,
            },
        );
        Ok(json!({
            "chatHandle": chat_handle,
            "conversationRef": conversation_ref,
            "backendLabel": backend_label,
            "expiresAt": expires_at,
        }))
    }

    pub async fn agent_send(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
        stop: CancellationToken,
    ) -> Result<Json, &'static str> {
        let chat_handle = params["chatHandle"]
            .as_str()
            .ok_or("Plugin Agent operation unavailable")?;
        let text = params["text"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && !s.contains('\0') && s.len() <= MAX_INPUT_BYTES)
            .ok_or("Invalid agent message")?
            .to_owned();

        let now = now_ms();
        let turn_handle = format!("agt_{}", uuid::Uuid::new_v4().simple());
        let turn_cancel = stop.child_token();

        let (provider, conv_ref, history_msgs, expires_at) = {
            let mut state = self.state.lock();
            if state.closed {
                return Err("Plugin Agent operation unavailable");
            }
            state.prune(now);
            let (provider, conv_ref, expires_at) = {
                let chat = state
                    .agent_chats
                    .get(chat_handle)
                    .filter(|c| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
                    .ok_or("Plugin Agent operation unavailable")?;
                if chat.active_turn.is_some() {
                    return Err("A turn is already active");
                }
                (
                    chat.provider.clone(),
                    chat.conversation_ref.clone(),
                    chat.expires_at,
                )
            };

            let conv = state
                .agent_conversations
                .get_mut(&conv_ref)
                .ok_or("Plugin Agent operation unavailable")?;
            if conv.messages.len() >= 198 {
                return Err("Agent conversation message limit reached");
            }
            conv.messages.push(AgentMessage {
                role: "user".to_owned(),
                text: text.clone(),
            });
            conv.updated_at = now;
            if conv.title == "Global Agent chat" {
                conv.title = text
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or("Global Agent chat")
                    .chars()
                    .take(80)
                    .collect();
            }
            let msgs: Vec<AiMessage> = conv
                .messages
                .iter()
                .map(|m| AiMessage {
                    role: if m.role == "assistant" {
                        "assistant".to_owned()
                    } else {
                        "user".to_owned()
                    },
                    content: m.text.clone(),
                    exchanges: Vec::new(),
                    provider_continuation: None,
                    files: Vec::new(),
                    tool_call_id: None,
                    name: None,
                })
                .collect();
            if let Some(chat) = state.agent_chats.get_mut(chat_handle) {
                chat.active_turn = Some(turn_handle.clone());
            }
            (provider, conv_ref, msgs, expires_at)
        };

        let req = AiTurnRequest {
            provider: provider.provider,
            base_url: provider.base_url,
            api_key: provider.api_key,
            model: provider.model,
            system_prompt: Some(
                "Conversation-only assistant for the current plugin. Do not execute commands or call tools."
                    .to_owned(),
            ),
            user_goal: None,
            context_budget: None,
            anthropic_history: None,
            responses_config: None,
            reasoning: None,
            messages: history_msgs,
            tools: Vec::new(),
            permission_mode: AiPermissionMode::Observer,
            temperature: None,
            max_tokens: Some(MAX_OUTPUT_TOKENS),
            max_steps: Some(1),
            idle_timeout_secs: Some(60),
            command_timeout_secs: Some(30),
            extra_headers: provider.extra_headers,
        };

        let stream_rx = match self.spawn_provider_stream(req, turn_cancel.clone()).await {
            Ok(rx) => rx,
            Err(err) => {
                let mut state = self.state.lock();
                if let Some(chat) = state.agent_chats.get_mut(chat_handle) {
                    if chat.active_turn.as_deref() == Some(&turn_handle) {
                        chat.active_turn = None;
                    }
                }
                return Err(err);
            }
        };

        let (ev_tx, ev_rx) = mpsc::channel(32);
        let state_ref = Arc::downgrade(&self.state);
        // The page can close while the model stream is being opened.
        let mut state = self.state.lock();
        if !state.agent_chats.get(chat_handle).is_some_and(|c| c.active_turn.as_ref() == Some(&turn_handle)) {
            turn_cancel.cancel();
            return Err("Plugin chat closed");
        }
        state.agent_turns.insert(
            turn_handle.clone(),
            AgentTurn {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                chat_handle: chat_handle.to_owned(),
                cancel: turn_cancel.clone(),
                rx: Arc::new(tokio::sync::Mutex::new(ev_rx)),
            },
        );

        drop(state);
        let cancel_bg = turn_cancel.clone();

        tokio::spawn(async move {
            let deadline = tokio::time::sleep(Duration::from_millis(TURN_TIMEOUT_MS));
            tokio::pin!(deadline);
            let mut reply_text = String::new();
            let end_reason = 'stream: loop {
                let next = tokio::select! {
                    biased;
                    _ = cancel_bg.cancelled() => {
                        break 'stream "cancelled";
                    }
                    _ = &mut deadline => {
                        cancel_bg.cancel();
                        break 'stream "budget-exceeded";
                    }
                    chunk = stream_rx.recv() => chunk,
                };
                match next {
                    Ok(AiStreamChunk::TextDelta(chunk)) => {
                        if chunk.is_empty() {
                            continue;
                        }
                        if reply_text.len().saturating_add(chunk.len()) > MAX_OUTPUT_BYTES {
                            cancel_bg.cancel();
                            break 'stream "budget-exceeded";
                        }
                        reply_text.push_str(&chunk);
                        for piece in split_utf8_chunks(&chunk, MAX_CHUNK_BYTES) {
                            if ev_tx.send(json!({ "kind": "text", "text": piece })).await.is_err() {
                                cancel_bg.cancel();
                                break 'stream "cancelled";
                            }
                        }
                    }
                    Ok(AiStreamChunk::Done) | Err(_) => {
                        break 'stream "completed";
                    }
                    Ok(AiStreamChunk::Error(_)) => {
                        break 'stream "unavailable";
                    }
                    Ok(AiStreamChunk::ToolCall { .. }) => {
                        cancel_bg.cancel();
                        break 'stream "unavailable";
                    }
                    Ok(_) => {}
                }
            };

            if end_reason == "completed" && !reply_text.is_empty() {
                let Some(state) = state_ref.upgrade() else { return };
                let mut state = state.lock();
                if let Some(conv) = state.agent_conversations.get_mut(&conv_ref) {
                    conv.messages.push(AgentMessage {
                        role: "assistant".to_owned(),
                        text: reply_text,
                    });
                    conv.updated_at = now_ms();
                }
            }
            let _ = ev_tx.send(json!({ "kind": "end", "reason": end_reason })).await;
        });

        Ok(json!({
            "turnHandle": turn_handle,
            "expiresAt": expires_at,
        }))
    }

    pub async fn agent_read(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let turn_handle = params["turnHandle"]
            .as_str()
            .ok_or("Plugin Agent operation unavailable")?;
        let rx = {
            let state = self.state.lock();
            state
                .agent_turns
                .get(turn_handle)
                .filter(|t| t.plugin_id == plugin_id && t.runtime_id == runtime_id)
                .map(|t| Arc::clone(&t.rx))
                .ok_or("Plugin Agent operation unavailable")?
        };
        let mut guard = rx
            .try_lock()
            .map_err(|_| "Agent turn read already pending")?;
        let ev = guard
            .recv()
            .await
            .unwrap_or_else(|| json!({ "kind": "end", "reason": "completed" }));
        if ev["kind"].as_str() == Some("end") {
            let mut state = self.state.lock();
            if let Some(turn) = state.agent_turns.remove(turn_handle) {
                if let Some(chat) = state.agent_chats.get_mut(&turn.chat_handle) {
                    if chat.active_turn.as_deref() == Some(turn_handle) {
                        chat.active_turn = None;
                    }
                }
            }
        }
        Ok(ev)
    }

    pub fn agent_history(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let chat_handle = params["chatHandle"]
            .as_str()
            .ok_or("Plugin Agent operation unavailable")?;
        let state = self.state.lock();
        let chat = state
            .agent_chats
            .get(chat_handle)
            .filter(|c| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
            .ok_or("Plugin Agent operation unavailable")?;
        let conv = state
            .agent_conversations
            .get(&chat.conversation_ref)
            .ok_or("Plugin Agent operation unavailable")?;
        let mut items = Vec::new();
        let mut bytes = 0usize;
        for msg in conv.messages.iter().rev() {
            let text: String = msg.text.chars().take(MAX_AGENT_MESSAGE_CHARS).collect();
            if bytes + text.len() > MAX_AGENT_HISTORY_BYTES {
                break;
            }
            bytes += text.len();
            items.push(json!({ "role": msg.role, "text": text }));
        }
        items.reverse();
        Ok(json!({ "items": items }))
    }

    pub fn agent_stop(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let turn_handle = params["turnHandle"].as_str().unwrap_or_default();
        let mut state = self.state.lock();
        if let Some(turn) = state.agent_turns.get(turn_handle) {
            if turn.plugin_id != plugin_id || turn.runtime_id != runtime_id {
                return Err("Plugin Agent operation unavailable");
            }
            let turn = state.agent_turns.remove(turn_handle).unwrap();
            if let Some(chat) = state.agent_chats.get_mut(&turn.chat_handle) {
                if chat.active_turn.as_deref() == Some(turn_handle) {
                    chat.active_turn = None;
                }
            }
            turn.cancel.cancel();
        }
        Ok(json!({ "ok": true }))
    }

    pub fn agent_close_chat(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let chat_handle = params["chatHandle"].as_str().unwrap_or_default();
        let mut state = self.state.lock();
        if let Some(chat) = state.agent_chats.get(chat_handle) {
            if chat.plugin_id != plugin_id || chat.runtime_id != runtime_id {
                return Err("Plugin Agent operation unavailable");
            }
            state.close_agent_chat_locked(chat_handle);
        }
        Ok(json!({ "ok": true }))
    }
}
