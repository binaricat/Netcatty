//! 1:1 GPUI renderer and live `CattyAiService` controller for the Catty AI Chat side panel:
//! - `components/AIChatSidePanel.tsx` & `components/AIChatPanelContent.tsx`
//! - `components/ai/{AgentSelector,AgentIconBadge,ChatInput,ComposerModelPicker,ComposerThinkingChip,SlashCommandPicker,ChatMessageList,ThinkingBlock,ToolCallGroup,AgentActivityGroup}.tsx`
//! - `components/ai-elements/{conversation,messageShell,messageResponse,prompt-input,tool-call}.tsx`
//! - `components/AIChatSessionHistoryDrawer.tsx`
//!
//! Zero hardcoded fixture conversations, zero hardcoded model lists, zero fake tool calls.
//! Reads real configured providers/models from `SettingsRuntime` (`settings.json`) and
//! streams live SSE turns through `netcatty_transport::ai::CattyAiService`.

pub(crate) mod attachments;
mod history;
mod member_focus;
pub(crate) use member_focus::recent_workspace_member;
mod external_session;
pub(crate) mod recovery;
pub(crate) mod note_picker;
mod history_rename;
mod history_search;
pub(crate) mod history_scope;
pub(crate) mod global_rows;
pub(crate) mod global_manager;
mod manager_titles;
mod opening_titles;
use history_scope::ChatScope;
pub(crate) mod history_files;
mod fork;
mod image_preview;
mod markdown_link;
pub(crate) mod table_files;
mod export;
mod handoff;
mod conversation;
mod poll_selection;
mod delivered_files;
mod thinking;
mod compaction;
mod slash;
pub(crate) use slash::skills_reloaded;
pub(crate) mod model_prefs;
pub(crate) mod desktop_frame;
pub(crate) mod model_catalog;
mod external_models;
mod harness_catalog;
mod draft_scope;
pub(crate) mod agent_discovery;
pub(crate) mod codex_model;
pub(crate) mod mention;
mod listing;
mod turn_coordinator;
use crate::runtime::vault_runtime::chat_sessions::ChatSessionStore;
use attachments::ChatFile;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use netcatty_transport::ai::CattyAiService;
use netcatty_transport::types::{
    AiMessage, AiPermissionMode as TransportPermissionMode, AiProviderKind, AiStreamChunk,
    AiTurnRequest,
};
use netcatty_chat_ui::ai::{
    AiActivityItem, AiAttachmentChip, AiComposerMenu, AiComposerShellProps, AiComposerSizing, AiHistoryScopeTab,
    AiMarkdownReplyProps, AiPanelHeaderProps, AiPermissionTone, AiSessionHistoryDrawerProps,
    AiSessionSummary as UiSessionSummary, AiThinkingBlockProps, AiTokenUsage, AiToolCallCardProps,
    AiToolCallStatus, ai_activity_group, ai_composer_shell,
    ai_error_banner, ai_markdown_reply, ai_panel_header, ai_recent_empty_state,
    ai_session_history_drawer, ai_shimmer_text, ai_streaming_dots, ai_thinking_block, ai_tool_call_group, ai_user_bubble,
    format_composer_thinking_label, parse_system_slash_command,
    resolve_composer_enter_selection, should_submit_prompt_input,
};
use netcatty_ui::overlay::NcPopover;
use netcatty_ui::tokens::{RADIUS_FULL, RADIUS_MD, RADIUS_SM, UiTokens};
use parking_lot::Mutex;
use tokio_util::sync::CancellationToken;

use crate::chrome::side_panel::state::{
    AiAgentKind, AiChatPanelState, AiMessageRole, AiPermissionMode, SidePanelAction,
};
use crate::runtime::settings_runtime::SettingsRuntime;
use crate::chrome::settings::tab_ai::{ProviderConfig, ProviderStyle, provider_preset, resolve_provider_style, decrypt_secret_field};
use crate::theme::NetcattyTokens;
use crate::ui_bridge::{UiInputRegistry, to_ui_tokens};

type ComposerSubmit = Rc<dyn Fn(&mut Window, &mut App)>;
const COMPOSER_MAX_UTF16:usize=100_000;
fn limited_edit(value: &str, caret: usize, max: usize) -> (String, usize) {
    // Keep the text after the selection when only part of a paste fits.
    let tail = history_search::prefix(&value[caret..], max);
    let before = history_search::prefix(&value[..caret], max - tail.encode_utf16().count());
    (format!("{before}{tail}"), before.len())
}

fn limit_input_length(field: &Entity<InputState>, max: usize, window: &mut Window, cx: &mut App) {
    let state = field.read(cx);
    if state.is_composing() || state.text().len_utf16() <= max {
        return;
    }
    field.update(cx, |input, cx| {
        let (value, caret) = limited_edit(&input.value(), input.cursor(), max);
        input.set_value(value, window, cx);
        input.set_selected_range(caret..caret, cx);
    });
}

struct ComposerEnterBinding {
    submit: ComposerSubmit,
    change: Rc<dyn Fn(&str,usize,&mut App)>,
    _subscription: Subscription,
}

pub type SidePanelDispatcher = Rc<dyn Fn(SidePanelAction, &mut Window, &mut App) + 'static>;

pub(crate) fn composer_input_key(state: &AiChatPanelState, scope: &str) -> String {
    let chat = if state.chat_scope.tab == scope {state.chat_scope.clone()} else {ChatScope::from_tab(scope)};
    chat.composer_key(state.read_tools.as_ref().map(|b|b.1))
}


// ---------------------------------------------------------------------------
// Real Settings-Backed Provider / Live CattyAiService Session Runtime
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct ConfiguredProvider {
    pub id: String,
    pub config: ProviderConfig,
    pub name: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub enabled: bool,
}

impl ConfiguredProvider {
    fn badge(&self)->Div {
        crate::chrome::settings::tab_ai::render_provider_icon_badge(self.config.provider_id,self.config.icon_id.as_deref(),self.config.icon_data_url.as_deref(),&self.name,16.)
    }

    fn provider_kind(&self, model: &str) -> AiProviderKind {
        match resolve_provider_style(self.config.provider_id, self.config.style, Some(model)) {
            ProviderStyle::Anthropic => AiProviderKind::Anthropic,
            ProviderStyle::Google => AiProviderKind::GoogleGemini,
            ProviderStyle::OpenAi => AiProviderKind::OpenAiCompatible,
        }
    }

    fn endpoint(&self, model: &str) -> String {
        use crate::chrome::settings::tab_ai::{AiProviderId, FixedModelProtocol, normalize_ollama_sdk_base_url, resolve_provider_model_protocol};
        let id = self.config.provider_id;
        let preset = provider_preset(id);
        if id == AiProviderId::OpencodeGo {
            match resolve_provider_model_protocol(id, Some(model)) {
                Some(FixedModelProtocol::Messages) => return "https://opencode.ai/inference/go/anthropic/v1".into(),
                Some(FixedModelProtocol::Google) => return "https://opencode.ai/inference/go/google/v1beta".into(),
                Some(FixedModelProtocol::Responses | FixedModelProtocol::Chat) => return preset.default_base_url.into(),
                None => {}
            }
        }
        let base = self.config.base_url.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(preset.default_base_url);
        if id == AiProviderId::Ollama { normalize_ollama_sdk_base_url(base) } else { base.to_owned() }
    }
    fn credential(&self, model: &str) -> String {
        use crate::chrome::settings::tab_ai::AiProviderId;
        let key = self.config.api_key.clone().unwrap_or_default();
        if key.is_empty() && self.config.provider_id == AiProviderId::Ollama && self.provider_kind(model) == AiProviderKind::OpenAiCompatible {
            "ollama".into()
        } else {
            key
        }
    }
    fn continuation_source(&self, model: &str) -> serde_json::Value {
        serde_json::json!({"providerConfigId":self.id,"providerType":self.config.provider_id.as_str(),"modelId":model})
    }
    fn responses_config(&self, model: &str) -> Option<netcatty_transport::AiResponsesConfig> {
        use crate::chrome::settings::tab_ai::{OpenAiApiFormat, is_provider_reasoning_effort, resolve_openai_api};
        let api = resolve_openai_api(self.config.provider_id, self.config.openai_api, Some(model));
        if self.provider_kind(model) != AiProviderKind::OpenAiCompatible || api != OpenAiApiFormat::Responses {
            return None;
        }
        let effort = self.config.advanced_params.as_ref().and_then(|p| p.reasoning_effort.as_deref());
        Some(netcatty_transport::AiResponsesConfig {
            source: self.continuation_source(model),
            explicit_reasoning_effort: is_provider_reasoning_effort(effort),
        })
    }
    fn reasoning_profile(&self, model:&str)->netcatty_domain::model_reasoning::Profile {
        use netcatty_domain::model_reasoning::{Profile,Style};
        use crate::chrome::settings::tab_ai::{AiProviderId,is_provider_reasoning_effort};
        let kind=match self.provider_kind(model){
            AiProviderKind::OpenAi|AiProviderKind::OpenAiCompatible=>Style::OpenAi,
            AiProviderKind::Anthropic=>Style::Anthropic,
            AiProviderKind::GoogleGemini=>Style::Google,
        };
        let explicit=self.config.advanced_params.as_ref().and_then(|p|p.reasoning_effort.as_deref());
        Profile::new(kind,model,self.config.provider_id==AiProviderId::Custom && is_provider_reasoning_effort(explicit))
    }

    pub fn model_list(&self) -> Vec<String> {
        let mut out = Vec::new();
        let def = self.default_model.trim();
        if !def.is_empty() {
            out.push(def.to_string());
        }
        for m in &self.models {
            let trimmed = m.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveToolCall {
    display_owner: Option<(String, usize)>,
    result_in_separate_row: bool,
    id: String,
    tool_name: String,
    result_tool_name: Option<String>,
    command: String,
    frozen_review_command: Option<String>,
    output: Option<SharedString>,
    status: AiToolCallStatus,
    expanded: bool,
    command_expanded: bool,
    command_copied: bool,
}

impl LiveToolCall {
    fn card_output(&self) -> Option<SharedString> {
        if self.status == AiToolCallStatus::Error
            && self.output.as_deref() == Some("tool call denied by user")
        {
            return Some(r#"{"error":"User denied tool execution."}"#.into());
        }
        self.output.clone()
    }
}

#[derive(Debug, Clone)]
struct LiveChatMessage {
    // Bounded passive descriptions. No callbacks, runtime handles or grants.
    plugin_views: Vec<Arc<str>>,
    model: Option<String>,
    provider_id: Option<String>,
    execution_status: Option<&'static str>,
    provider_continuation: Option<serde_json::Value>,
    files:Vec<ChatFile>,
    selected_skill_slugs: Vec<String>,
    id: String,
    role: AiMessageRole,
    content: String,
    thinking: Option<String>,
    thinking_started_at: Option<Instant>,
    thinking_elapsed_ms: Option<u64>,
    thinking_expanded: bool,
    streaming: bool,
    status_text: Option<String>,
    iteration_limit: Option<u32>,
    catty_input_rejected: bool,
    output_limit_reached: bool,
    error: Option<netcatty_domain::ai_error::AiChatError>,
    tool_calls: Vec<LiveToolCall>,
    tool_group_expanded: bool,
    activities: Vec<AiActivityItem>,
    activities_expanded: bool,
    token_usage: Option<AiTokenUsage>,
}

impl LiveChatMessage {
    fn new(role: AiMessageRole, id: String, content: String) -> Self {
        Self {
            plugin_views: Vec::new(),
            model: None,
            provider_id: None,
            execution_status: None,
            role,
            id,
            content,
            files: Vec::new(),
            selected_skill_slugs: Vec::new(),
            provider_continuation: None,
            thinking: None,
            thinking_started_at: None,
            thinking_elapsed_ms: None,
            thinking_expanded: false,
            streaming: false,
            status_text: None,
            iteration_limit: None,
            catty_input_rejected: false,
            output_limit_reached: false,
            error: None,
            tool_calls: Vec::new(),
            tool_group_expanded: false,
            activities: Vec::new(),
            activities_expanded: false,
            token_usage: None,
        }
    }

    fn finish_thinking(&mut self) {
        if let Some(start) = self.thinking_started_at.take() {
            self.thinking_elapsed_ms = Some(start.elapsed().as_millis() as u64);
            self.thinking_expanded = false;
        }
    }
}

#[derive(Debug, Clone)]
struct LiveChatSession {
    deferred: bool,
    source:Option<Arc<serde_json::Value>>,
    stored:Option<Arc<serde_json::Value>>,
    live_summary_digest: Option<[u8; 32]>,
    id: String,
    title: String,
    agent: AiAgentKind,
    updated_at: i64,
    messages: Vec<LiveChatMessage>,
}

#[derive(Clone, Copy)]
enum ModelSearchFocus {
    Clear,
    Preserve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivePopover {
    Agent,
    HistoryFiles,
    Manager,
    Export,
    Model,
    Thinking,
    Permission,
    Attach,
    Mention,
    Notes,
    Slash,
}

mod replies;
mod context_usage;
use replies::ChatReply;

#[derive(Debug, Clone)]
struct ExternalAgentLaunch {
    kind: netcatty_transport::external_agent::ExternalAgentKind,
    runtime_id: String,
    configured_command: bool,
    agent_id: String,
    allow_native_questions: bool,
    cursor_cli: bool,
    command: String,
    args: Vec<String>,
}

struct LiveAiPanelRuntime {
    plugin: Option<plugin_panel::Binding>,
    // Settings-backed real providers & model selection (zero hardcoded lists)
    providers: Vec<ConfiguredProvider>,
    settings_mtime: Option<SystemTime>,
    settings_dir: Option<std::path::PathBuf>,
    selected_provider_id: Option<String>,
    selected_model_id: String,
    tool_integration_mode: &'static str,
    max_iterations: u32,
    response_idle_secs: u32,
    command_timeout_secs: u32,
    command_blocklist: Option<Vec<String>>,
    grant_persister_unsub: Option<Box<dyn FnOnce() + Send>>,
    panel_focus: Option<FocusHandle>,
    model_prefs:model_prefs::Prefs,
    external_presets: Vec<external_models::Preset>,
    codex_model: codex_model::Probe,
    harness_catalog: harness_catalog::State,
    model_pref_scope:String,
    catalog:Arc<Mutex<model_catalog::Catalog>>,
    preview_provider:Option<String>,
    model_focus: Option<ModelSearchFocus>,
    // Thinking effort (`""` = provider default, or `"off"|"low"|"medium"|"high"`)
    thinking_level: String,
    // Active popover (at most one; second click, outside click, or Esc closes it)
    active_popover: Option<ActivePopover>,
    preview:Option<image_preview::ImagePreview>,
    link_prompt:Option<markdown_link::Prompt>,
    menu_trigger_bounds: Bounds<Pixels>,
    mention:mention::Picker,
    slash: slash::Picker,
    last_listing:Vec<listing::Entry>,
    external_agent_info:Vec<serde_json::Value>,
    selected_agent_id: Option<String>,
    external_threads: HashMap<String, external_session::WarmThread>,
    model_picker_providers_view: bool,
    // Conversations (empty on fresh start; zero hardcoded fixtures)
    history_store:Option<ChatSessionStore>,
    summary_service: std::sync::Weak<CattyAiService>,
    recovery: recovery::Queue,
    scope:ChatScope,
    terminal_chat_selections:HashMap<String,String>,
    renaming:Option<String>,
    history_search:history_search::Search,
    manager:global_manager::Manager,
    draft_files: Vec<ChatFile>,
    selected_user_skills: Vec<netcatty_chat_ui::ai::AiSelectedSkillChip>,
    draft_generation: u64,
    next_draft_generation: u64,
    draft_chat: Option<String>,
    draft_owner: Option<(gpui_kit::WindowId, Option<u64>)>,
    parked_drafts: HashMap<draft_scope::DraftKey, draft_scope::ParkedDraft>,
    note_picker:note_picker::NotePicker,
    sessions: Arc<Vec<LiveChatSession>>,
    active_session_id: Option<String>,
    displayed_workspace_chat: Option<String>,
    reply: ChatReply,
    background_replies: HashMap<String, ChatReply>,
    coordinator: Arc<Mutex<turn_coordinator::TurnCoordinator>>,
    next_seq: u64,
    // Streaming / cancellation / approvals
    compacting: bool,
    // Ephemeral UI notes (`/chats`, `/rename`, export confirmation)
    panel_command_note: Option<String>,
    keep_composer: bool,
    // Retained scroll handle across frames
    scroll_handle: ScrollHandle,
    composer_height: Rc<std::cell::Cell<Option<f32>>>,
    transcript:conversation::Transcript,
}

impl Default for LiveAiPanelRuntime {
    fn default() -> Self {
        Self {
            plugin: None,
            providers: Vec::new(),
            settings_mtime: None,
            settings_dir: None,
            selected_provider_id: None,
            selected_model_id: String::new(),
            tool_integration_mode: "mcp",
            max_iterations: crate::chrome::settings::DEFAULT_AI_MAX_ITERATIONS,
            response_idle_secs: 120,
            command_timeout_secs: 60,
            command_blocklist: None,
            grant_persister_unsub: None,
            panel_focus: None,
            model_prefs:Default::default(),
            external_presets: Vec::new(),
            codex_model: Default::default(),
            harness_catalog: Default::default(),
            model_pref_scope:String::new(),
            catalog:Default::default(),
            preview_provider:None,
            model_focus: None,
            thinking_level: String::new(),
            active_popover: None,
            preview:None,
            link_prompt:None,
            menu_trigger_bounds: Bounds::default(),
            mention: Default::default(),
            slash:Default::default(),
            last_listing:Vec::new(),
            external_agent_info:Vec::new(),
            selected_agent_id:None,
            external_threads: HashMap::new(),
            model_picker_providers_view: false,
            recovery: Default::default(),
            history_store:None, summary_service:std::sync::Weak::new(), scope:Default::default(),terminal_chat_selections:Default::default(),renaming:None,history_search:Default::default(),manager:Default::default(),
            draft_files: Vec::new(),
            selected_user_skills: Vec::new(),
            draft_generation: 0,
            next_draft_generation:0,
            draft_chat: None,
            draft_owner: None,
            parked_drafts:Default::default(),
            note_picker:Default::default(),
            sessions: Arc::default(),
            active_session_id: None,
            displayed_workspace_chat: None,
            reply: Default::default(),
            background_replies: Default::default(),
            coordinator: Default::default(),
            next_seq: 1,
            compacting: false,
            panel_command_note: None,
            keep_composer: false,
            scroll_handle: ScrollHandle::new(),
            composer_height: Default::default(),
            transcript:Default::default(),
        }
    }
}


struct AiPanelRuntimeGlobal {
    recovery: HashMap<std::path::PathBuf, recovery::Queue>,
    scoped_order: std::cell::RefCell<history_scope::OrderCache>,
    by_terminal: HashMap<PanelKey, Arc<Mutex<LiveAiPanelRuntime>>>,
    service: Arc<CattyAiService>,
}

impl Global for AiPanelRuntimeGlobal {}


mod runtime_methods;
mod bridge_api;
pub(crate) use bridge_api::resolve_chat_credentials;
mod submit_flow;
pub(crate) mod plugin_panel;
mod plugin_tools;
mod plugin_cards;
mod panel_render;
mod message_row;
mod agent_popover;
mod footer_popover;

pub use panel_render::render_ai_chat_panel;
pub(super) use panel_render::render_terminal_chat;
pub(crate) use bridge_api::{
    attach_terminal_selection, decide_chat_approval, parse_configured_providers,
    release_workspace, stop_chat_turn, submit_chat_prompt, sync_visible_panel,
};
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) use bridge_api::{
    command_note, pending_terminal_review, preview_focused_control, transcript_position,
    visible_chat_messages, visible_input_estimate,
};
pub(crate) use submit_flow::vault_navigation;
#[allow(unused_imports)]
use self::{
    agent_popover::*, bridge_api::*, footer_popover::*, message_row::*, panel_render::*, submit_flow::*,
};

#[cfg(test)]
#[path = "ai_chat/ai_chat_tests.rs"]
mod ai_chat_tests;

/// Closing a whole window bypasses the per-tab release path, including for parked chats.
pub(crate) fn release_shell(owner: EntityId, cx: &mut App) {
    if !cx.has_global::<AiPanelRuntimeGlobal>() {
        return;
    }
    let panels = &mut cx.global_mut::<AiPanelRuntimeGlobal>().by_terminal;
    panels.retain(|key, panel| {
        if key.0 != Some(owner.as_u64()) {
            return true;
        }
        panel.lock().stop_all_replies();
        false
    });
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn panel_count_for_shell(owner: EntityId, cx: &App) -> usize {
    cx.try_global::<AiPanelRuntimeGlobal>().map_or(0, |global| {
        global.by_terminal.keys().filter(|key| key.0 == Some(owner.as_u64())).count()
    })
}

#[cfg(all(test, feature="ui-tests"))]
pub(crate) fn first_plugin_model_call(
    owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    cx: &mut App,
) -> Option<(String, serde_json::Value)> {
    let (runtime, _) = ensure_ai_runtime(owner, state, cx);
    let rt = runtime.lock();
    let call = rt.reply.messages.iter().flat_map(|m| &m.tool_calls)
        .find(|call| !call.id.starts_with("local-"))?;
    Some((call.tool_name.clone(), serde_json::from_str(&call.command).ok()?))
}

#[cfg(all(test, feature="ui-tests"))]
pub(crate) fn plugin_test_state(owner:gpui_kit::WindowId,state:&AiChatPanelState,cx:&mut App) -> (Option<(String,serde_json::Value)>,usize) {
    let (runtime,_) = ensure_ai_runtime(owner,state,cx);
    let rt=runtime.lock();
    (rt.reply.approvals.values().next().cloned(),rt.reply.messages.iter().map(|m|m.plugin_views.len()).sum())
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn plugin_mounts(cx: &App) -> Vec<String> {
    cx.try_global::<AiPanelRuntimeGlobal>().into_iter()
        .flat_map(|g| g.by_terminal.values())
        .filter_map(|rt| {
            let panel = rt.lock();
            panel.plugin.as_ref().map(|_| panel.scope.composer_key(None))
        }).collect()
}

#[cfg(test)]
#[path = "ai_chat/summary_cache_tests.rs"]
mod summary_cache_tests;
