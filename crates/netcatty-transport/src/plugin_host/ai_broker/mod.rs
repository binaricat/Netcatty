//! Host AI broker for plugins:
//! - `ai.model-invocation`: tool-less streaming LLM turns (`ai.openChat`/`startTurn`/`readTurn`/`stopTurn`/`closeChat`)
//! - `ai.agent-sessions`: conversation-only agent sessions (`agent.*`)
//! - `ai.sidebar-tools`: contextual tools & summaries (`ai.registerTools`/`setContext`/`openSidebar`/`closeSidebar`)
//!
//! Mirrors Electron `modelInvocationBroker.cjs`, `agent/agentService.cjs`, and `pluginAiSidebarService.cjs`.

mod agent;
pub mod sidebar;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde_json::{Value as Json, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::ai::CattyAiService;
use crate::types::{
    AiMessage, AiPermissionMode, AiProviderKind, AiStreamChunk, AiTurnRequest,
};

pub use self::sidebar::{
    AiSidebarRegistry, PluginAiSidebarSnapshot, PluginAiSuggestedPrompt, PluginAiToolSpec,
    PluginAiViewContext,
};

const MAX_CHATS: usize = 32;
const MAX_CHATS_PER_RUNTIME: usize = 2;
const CHAT_TTL_MS: u64 = 300_000;
const TURN_TIMEOUT_MS: u64 = 60_000;
const MAX_INPUT_BYTES: usize = 16_384;
const MAX_OUTPUT_BYTES: usize = 32_768;
const MAX_OUTPUT_TOKENS: u32 = 2_048;
const MAX_CHUNK_BYTES: usize = 4_096;
const MAX_EVENTS: u64 = 8_192;
const MAX_REQUESTS_PER_MINUTE: u32 = 8;
const MAX_AGENT_HISTORY_BYTES: usize = 131_072;
const MAX_AGENT_MESSAGE_CHARS: usize = 32_768;

#[derive(Debug, Clone)]
pub struct HostAiProviderConfig {
    pub label: String,
    pub provider: AiProviderKind,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub extra_headers: HashMap<String, String>,
}

/// Optional custom turn runner used in unit tests to exercise streaming, rate limits,
/// byte caps, and cancellation without live LLM HTTP calls.
pub type TestTurnRunner = Arc<
    dyn Fn(AiTurnRequest, CancellationToken) -> async_channel::Receiver<AiStreamChunk>
        + Send
        + Sync,
>;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn split_utf8_chunks(text: &str, max_bytes: usize) -> Vec<String> {
    if text.len() <= max_bytes {
        return vec![text.to_owned()];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max_bytes).min(text.len());
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = text[start..]
                .chars()
                .next()
                .map(|c| start + c.len_utf8())
                .unwrap_or(text.len());
        }
        out.push(text[start..end].to_owned());
        start = end;
    }
    out
}

struct ModelChat {
    plugin_id: String,
    runtime_id: u64,
    provider: HostAiProviderConfig,
    expires_at: u64,
    active_turn: Option<String>,
}

struct ModelTurn {
    plugin_id: String,
    runtime_id: u64,
    chat_handle: String,
    cancel: CancellationToken,
    rx: Arc<tokio::sync::Mutex<mpsc::Receiver<Result<Json, &'static str>>>>,
}

struct RateWindow {
    started_at: u64,
    count: u32,
}

struct AgentBackendLease {
    plugin_id: String,
    runtime_id: u64,
    provider: Option<HostAiProviderConfig>,
    expires_at: u64,
}

struct AgentSelection {
    plugin_id: String,
    runtime_id: u64,
    expires_at: u64,
}

#[derive(Clone)]
struct AgentMessage {
    role: String,
    text: String,
}

#[derive(Clone)]
struct AgentConversation {
    plugin_id: String,
    conversation_ref: String,
    title: String,
    backend: String,
    messages: Vec<AgentMessage>,
    updated_at: u64,
}

struct AgentChat {
    plugin_id: String,
    runtime_id: u64,
    conversation_ref: String,
    provider: HostAiProviderConfig,
    expires_at: u64,
    active_turn: Option<String>,
}

struct AgentTurn {
    plugin_id: String,
    runtime_id: u64,
    chat_handle: String,
    cancel: CancellationToken,
    rx: Arc<tokio::sync::Mutex<mpsc::Receiver<Json>>>,
}

#[derive(Default)]
struct BrokerState {
    closed: bool,
    chats: HashMap<String, ModelChat>,
    turns: HashMap<String, ModelTurn>,
    rates: HashMap<String, RateWindow>,
    agent_backends: HashMap<String, AgentBackendLease>,
    agent_selections: HashMap<String, AgentSelection>,
    agent_conversations: HashMap<String, AgentConversation>,
    agent_chats: HashMap<String, AgentChat>,
    agent_turns: HashMap<String, AgentTurn>,
    sidebar: AiSidebarRegistry,
}

impl BrokerState {
    // Closed conversations can be reopened via listChats. Keep a bounded
    // recent history without evicting conversations with a live chat handle.
    fn trim_agent_history(&mut self) {
        let mut idle: Vec<_> = self.agent_conversations.values()
            .filter(|c| !self.agent_chats.values().any(|h| h.conversation_ref == c.conversation_ref))
            .map(|c| (c.updated_at, c.conversation_ref.clone(),
                c.messages.iter().map(|m| m.text.len()).sum::<usize>()))
            .collect();
        idle.sort_unstable_by_key(|entry| std::cmp::Reverse(entry.0));
        let mut bytes = 0;
        for (index, (_, key, len)) in idle.into_iter().enumerate() {
            bytes += len;
            if index >= 100 || bytes > 8 * 1024 * 1024 {
                self.agent_conversations.remove(&key);
            }
        }
    }

    fn prune(&mut self, now: u64) {
        let expired_chats: Vec<String> = self
            .chats
            .iter()
            .filter(|(_, c)| c.expires_at <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired_chats {
            self.close_chat_locked(&id);
        }
        self.rates.retain(|_, r| r.started_at + 60_000 > now);
        self.agent_backends.retain(|_, b| b.expires_at > now);
        self.agent_selections.retain(|_, s| s.expires_at > now);
        let expired_agent_chats: Vec<String> = self
            .agent_chats
            .iter()
            .filter(|(_, c)| c.expires_at <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired_agent_chats {
            self.close_agent_chat_locked(&id);
        }
    }

    fn close_chat_locked(&mut self, chat_handle: &str) {
        if let Some(chat) = self.chats.remove(chat_handle) {
            if let Some(turn_id) = chat.active_turn {
                if let Some(turn) = self.turns.remove(&turn_id) {
                    turn.cancel.cancel();
                }
            }
        }
    }

    fn close_agent_chat_locked(&mut self, chat_handle: &str) {
        if let Some(chat) = self.agent_chats.remove(chat_handle) {
            if let Some(turn_id) = chat.active_turn {
                if let Some(turn) = self.agent_turns.remove(&turn_id) {
                    turn.cancel.cancel();
                }
            }
            self.trim_agent_history();
        }
    }
}

pub struct PluginAiBroker {
    ai_service: Arc<CattyAiService>,
    state: Arc<Mutex<BrokerState>>,
    test_runner: Mutex<Option<TestTurnRunner>>,
}

impl Default for PluginAiBroker {
    fn default() -> Self {
        let ai_service = Arc::new(
            CattyAiService::new().expect("CattyAiService HTTP client initialization"),
        );
        Self {
            ai_service,
            state: Arc::new(Mutex::new(BrokerState::default())),
            test_runner: Mutex::new(None),
        }
    }
}

impl PluginAiBroker {
    pub fn with_test_runner(runner: TestTurnRunner) -> Self {
        let broker = Self::default();
        *broker.test_runner.lock() = Some(runner);
        broker
    }

    async fn spawn_provider_stream(
        &self,
        req: AiTurnRequest,
        cancel: CancellationToken,
    ) -> Result<async_channel::Receiver<AiStreamChunk>, &'static str> {
        if let Some(runner) = self.test_runner.lock().clone() {
            return Ok(runner(req, cancel));
        }
        self.ai_service
            .stream_chat_turn(req, cancel, None, None)
            .await
            .map_err(|_| "Model invocation failed")
    }

    // -------------------------------------------------------------------------
    // 1. ai.model-invocation (`ai.openChat`, `startTurn`, `readTurn`, `stopTurn`, `closeChat`)
    // -------------------------------------------------------------------------

    pub fn open_chat(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        provider: Option<HostAiProviderConfig>,
    ) -> Result<Json, &'static str> {
        let provider = provider.ok_or("Choose a configured model in the host first")?;
        let now = now_ms();
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin AI broker stopped");
        }
        state.prune(now);
        let runtime_chats = state
            .chats
            .values()
            .filter(|c| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
            .count();
        if state.chats.len() >= MAX_CHATS || runtime_chats >= MAX_CHATS_PER_RUNTIME {
            return Err("Plugin chat limit reached");
        }
        let handle = format!("aic_{}", uuid::Uuid::new_v4().simple());
        let expires_at = now + CHAT_TTL_MS;
        let label = provider.label.chars().take(160).collect::<String>();
        state.chats.insert(
            handle.clone(),
            ModelChat {
                plugin_id: plugin_id.to_owned(),
                runtime_id,
                provider,
                expires_at,
                active_turn: None,
            },
        );
        Ok(json!({
            "chatHandle": handle,
            "model": label,
            "expiresAt": expires_at,
        }))
    }

    pub async fn start_turn(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
        stop: CancellationToken,
    ) -> Result<Json, &'static str> {
        let chat_handle = params["chatHandle"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Plugin chat is unavailable")?;
        let prompt = params["prompt"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && !s.contains('\0') && s.len() <= MAX_INPUT_BYTES)
            .ok_or("Invalid model input")?
            .to_owned();

        let now = now_ms();
        let turn_handle = format!("ait_{}", uuid::Uuid::new_v4().simple());
        let turn_cancel = stop.child_token();
        let reserved = prompt.len() + 1_024 + MAX_OUTPUT_TOKENS as usize;

        let provider = {
            let mut state = self.state.lock();
            if state.closed {
                return Err("Plugin AI broker stopped");
            }
            state.prune(now);
            if state
                .rates
                .get(plugin_id)
                .is_some_and(|r| r.count >= MAX_REQUESTS_PER_MINUTE)
            {
                return Err("Model request/token budget reached");
            }
            let provider = {
                let chat = state
                    .chats
                    .get_mut(chat_handle)
                    .filter(|c| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
                    .ok_or("Plugin chat is unavailable")?;
                if chat.active_turn.is_some() {
                    return Err("A turn is already active");
                }
                chat.active_turn = Some(turn_handle.clone());
                chat.provider.clone()
            };
            let rate = state
                .rates
                .entry(plugin_id.to_owned())
                .or_insert(RateWindow {
                    started_at: now,
                    count: 0,
                });
            rate.count += 1;
            provider
        };

        let req = AiTurnRequest {
            provider: provider.provider,
            base_url: provider.base_url,
            api_key: provider.api_key,
            model: provider.model,
            system_prompt: None,
            user_goal: None,
            context_budget: None,
            anthropic_history: None,
            responses_config: None,
            reasoning: None,
            messages: vec![AiMessage {
                role: "user".to_owned(),
                content: prompt,
                exchanges: Vec::new(),
                provider_continuation: None,
                files: Vec::new(),
                tool_call_id: None,
                name: None,
            }],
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
                if let Some(chat) = state.chats.get_mut(chat_handle) {
                    if chat.active_turn.as_deref() == Some(&turn_handle) {
                        chat.active_turn = None;
                    }
                }
                return Err(err);
            }
        };

        let (ev_tx, ev_rx) = mpsc::channel(32);
        // The page can close while the model stream is being opened.
        let mut state = self.state.lock();
        if !state.chats.get(chat_handle).is_some_and(|c| c.active_turn.as_ref() == Some(&turn_handle)) {
            turn_cancel.cancel();
            return Err("Plugin chat closed");
        }
        state.turns.insert(
            turn_handle.clone(),
            ModelTurn {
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
            let mut seq: u64 = 0;
            let mut total_bytes: usize = 0;

            loop {
                let next = tokio::select! {
                    biased;
                    _ = cancel_bg.cancelled() => {
                        let _ = ev_tx.send(Err("Model turn cancelled")).await;
                        break;
                    }
                    _ = &mut deadline => {
                        cancel_bg.cancel();
                        let _ = ev_tx.send(Err("Model turn timed out")).await;
                        break;
                    }
                    chunk = stream_rx.recv() => chunk,
                };
                match next {
                    Ok(AiStreamChunk::TextDelta(text)) => {
                        if text.is_empty() {
                            continue;
                        }
                        let mut exceeded = false;
                        for piece in split_utf8_chunks(&text, MAX_CHUNK_BYTES) {
                            total_bytes = total_bytes.saturating_add(piece.len());
                            if total_bytes > MAX_OUTPUT_BYTES || seq >= MAX_EVENTS {
                                let _ = ev_tx.send(Err("Model output byte budget exceeded")).await;
                                cancel_bg.cancel();
                                exceeded = true;
                                break;
                            }
                            let ev = json!({ "kind": "text", "sequence": seq, "text": piece });
                            seq += 1;
                            if ev_tx.send(Ok(ev)).await.is_err() {
                                cancel_bg.cancel();
                                exceeded = true;
                                break;
                            }
                        }
                        if exceeded {
                            break;
                        }
                    }
                    Ok(AiStreamChunk::Usage { turn: usage, .. }) => {
                        if seq >= MAX_EVENTS {
                            let _ = ev_tx.send(Err("Model event budget exceeded")).await;
                            break;
                        }
                        let ev = json!({
                            "kind": "usage",
                            "sequence": seq,
                            "inputTokens": usage.input_tokens,
                            "outputTokens": usage.output_tokens,
                            "totalTokens": usage.total_tokens,
                        });
                        seq += 1;
                        if ev_tx.send(Ok(ev)).await.is_err() {
                            break;
                        }
                    }
                    Ok(AiStreamChunk::Done) | Err(_) => {
                        let _ = ev_tx.send(Ok(json!({ "kind": "end", "sequence": seq }))).await;
                        break;
                    }
                    Ok(AiStreamChunk::Error(_)) => {
                        let _ = ev_tx.send(Err("Model invocation failed")).await;
                        break;
                    }
                    Ok(AiStreamChunk::ToolCall { .. }) => {
                        cancel_bg.cancel();
                        let _ = ev_tx
                            .send(Err("Model tools and unsupported events are disabled"))
                            .await;
                        break;
                    }
                    Ok(_) => {}
                }
            }
        });

        Ok(json!({
            "turnHandle": turn_handle,
            "maxOutputTokens": MAX_OUTPUT_TOKENS,
            "reservedTokens": reserved,
        }))
    }

    pub async fn read_turn(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let turn_handle = params["turnHandle"]
            .as_str()
            .ok_or("Model turn is unavailable")?;
        let rx = {
            let state = self.state.lock();
            state
                .turns
                .get(turn_handle)
                .filter(|t| t.plugin_id == plugin_id && t.runtime_id == runtime_id)
                .map(|t| Arc::clone(&t.rx))
                .ok_or("Model turn is unavailable")?
        };
        let mut guard = rx
            .try_lock()
            .map_err(|_| "A model read is already pending")?;
        let item = guard.recv().await;
        let is_terminal = match &item {
            None => true,
            Some(Err(_)) => true,
            Some(Ok(ev)) => ev["kind"].as_str() == Some("end"),
        };
        if is_terminal {
            let mut state = self.state.lock();
            if let Some(turn) = state.turns.remove(turn_handle) {
                if let Some(chat) = state.chats.get_mut(&turn.chat_handle) {
                    if chat.active_turn.as_deref() == Some(turn_handle) {
                        chat.active_turn = None;
                    }
                }
            }
        }
        match item {
            Some(res) => res,
            None => Err("Model turn ended"),
        }
    }

    pub fn stop_turn(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let turn_handle = params["turnHandle"].as_str().unwrap_or_default();
        let mut state = self.state.lock();
        let Some(turn) = state.turns.get(turn_handle) else {
            return Ok(json!(false));
        };
        if turn.plugin_id != plugin_id || turn.runtime_id != runtime_id {
            return Err("Model turn is unavailable");
        }
        let turn = state.turns.remove(turn_handle).unwrap();
        if let Some(chat) = state.chats.get_mut(&turn.chat_handle) {
            if chat.active_turn.as_deref() == Some(turn_handle) {
                chat.active_turn = None;
            }
        }
        turn.cancel.cancel();
        Ok(json!(true))
    }

    pub fn close_chat(
        &self,
        plugin_id: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let chat_handle = params["chatHandle"].as_str().unwrap_or_default();
        let mut state = self.state.lock();
        let Some(chat) = state.chats.get(chat_handle) else {
            return Ok(json!(false));
        };
        if chat.plugin_id != plugin_id || chat.runtime_id != runtime_id {
            return Err("Plugin chat is unavailable");
        }
        state.close_chat_locked(chat_handle);
        Ok(json!(true))
    }

    // -------------------------------------------------------------------------
    // 3. ai.sidebar-tools
    // -------------------------------------------------------------------------

    pub fn register_sidebar_tools(
        &self,
        plugin_id: &str,
        plugin_name: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<Json, &'static str> {
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin AI broker stopped");
        }
        state
            .sidebar
            .register_tools(plugin_id, plugin_name, runtime_id, params)
    }

    pub fn set_sidebar_context(
        &self,
        plugin_id: &str,
        plugin_name: &str,
        runtime_id: u64,
        params: &Json,
    ) -> Result<(), &'static str> {
        let mut state = self.state.lock();
        if state.closed {
            return Err("Plugin AI broker stopped");
        }
        state
            .sidebar
            .set_context(plugin_id, plugin_name, runtime_id, params)
    }

    pub(super) fn scoped_sidebar(&self, plugin: &str, runtime: u64, view: &str) -> PluginAiSidebarSnapshot {
        self.state.lock().sidebar.scoped(plugin, runtime, view)
    }

    pub fn sidebar_snapshot(&self) -> PluginAiSidebarSnapshot {
        self.state.lock().sidebar.snapshot()
    }

    // -------------------------------------------------------------------------
    // Lifecycle teardown
    // -------------------------------------------------------------------------

    pub fn release_plugin(&self, plugin_id: &str) {
        let mut state = self.state.lock();
        let chat_ids: Vec<String> = state
            .chats
            .iter()
            .filter(|(_, c)| c.plugin_id == plugin_id)
            .map(|(k, _)| k.clone())
            .collect();
        for id in chat_ids {
            state.close_chat_locked(&id);
        }
        let agent_ids: Vec<String> = state
            .agent_chats
            .iter()
            .filter(|(_, c)| c.plugin_id == plugin_id)
            .map(|(k, _)| k.clone())
            .collect();
        for id in agent_ids {
            state.close_agent_chat_locked(&id);
        }
        state.agent_backends.retain(|_, b| b.plugin_id != plugin_id);
        state.agent_selections.retain(|_, s| s.plugin_id != plugin_id);
        state.agent_conversations.retain(|_, c| c.plugin_id != plugin_id);
        state.sidebar.clear_plugin(plugin_id);
    }

    pub fn release_runtime(&self, plugin_id: &str, runtime_id: u64) {
        let mut state = self.state.lock();
        let chat_ids: Vec<String> = state
            .chats
            .iter()
            .filter(|(_, c)| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
            .map(|(k, _)| k.clone())
            .collect();
        for id in chat_ids {
            state.close_chat_locked(&id);
        }
        let agent_ids: Vec<String> = state
            .agent_chats
            .iter()
            .filter(|(_, c)| c.plugin_id == plugin_id && c.runtime_id == runtime_id)
            .map(|(k, _)| k.clone())
            .collect();
        for id in agent_ids {
            state.close_agent_chat_locked(&id);
        }
        state
            .agent_backends
            .retain(|_, b| !(b.plugin_id == plugin_id && b.runtime_id == runtime_id));
        state
            .agent_selections
            .retain(|_, s| !(s.plugin_id == plugin_id && s.runtime_id == runtime_id));
        state.sidebar.clear_runtime(plugin_id, runtime_id);
    }

    pub fn release_all(&self) {
        let mut state = self.state.lock();
        let chat_ids: Vec<String> = state.chats.keys().cloned().collect();
        for id in chat_ids {
            state.close_chat_locked(&id);
        }
        let agent_ids: Vec<String> = state.agent_chats.keys().cloned().collect();
        for id in agent_ids {
            state.close_agent_chat_locked(&id);
        }
        state.agent_backends.clear();
        state.agent_selections.clear();
        state.agent_conversations.clear();
        state.sidebar.clear_all();
    }

    pub fn shutdown(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        let chat_ids: Vec<String> = state.chats.keys().cloned().collect();
        for id in chat_ids {
            state.close_chat_locked(&id);
        }
        let agent_ids: Vec<String> = state.agent_chats.keys().cloned().collect();
        for id in agent_ids {
            state.close_agent_chat_locked(&id);
        }
        state.agent_backends.clear();
        state.agent_selections.clear();
        state.agent_conversations.clear();
        state.sidebar.clear_all();
    }
}

#[cfg(test)]
mod ai_broker_tests;
