use super::*;

pub(super) type PanelKey = (Option<u64>, Option<std::path::PathBuf>, String);

pub(super) fn panel_key(state: &AiChatPanelState) -> PanelKey {
    (state.read_tools.as_ref().map(|b| b.1), state.settings_dir.clone(), state.terminal_scope.clone())
}

pub(crate) fn sync_visible_panel(state: &AiChatPanelState, visible: bool, window: &mut Window, cx:&mut App) {
    let input_owner = window.window_handle().window_id();
    if !cx.has_global::<AiPanelRuntimeGlobal>() && !visible { return; }
    let selected = window.use_keyed_state("ai-visible-terminal", cx, |_,_| None::<PanelKey>);
    let key = panel_key(state);
    if !visible {
        let parked=cx.try_global::<AiPanelRuntimeGlobal>().and_then(|g|g.by_terminal.get(&key)).cloned();
        if let Some(panel)=parked {
            let mut panel=panel.lock();
            if panel.scope!=state.history_scope(){panel.update_visible_scope(input_owner, state,cx);}
        }
    }
    let current = visible.then_some(key);
    if selected.read(cx) == &current { return; }
    if visible {
        if let Some(dir) = state.settings_dir.as_deref() { agent_discovery::ensure(dir,false,cx); }
    }
    if let Some(old) = selected.update(cx, |value,_|std::mem::replace(value,current)) {
        if let Some(global) = cx.try_global::<AiPanelRuntimeGlobal>() { global.service.clear_successful_summary(); }
        if let Some(panel)=cx.try_global::<AiPanelRuntimeGlobal>().and_then(|g| g.by_terminal.get(&old)) {
            let mut panel = panel.lock();
            panel.close_popovers();
            panel.displayed_workspace_chat = None;
        }
    }
}


pub(super) fn ensure_ai_runtime(input_owner: gpui_kit::WindowId,
    state: &AiChatPanelState,
    cx: &mut App,
) -> (Arc<Mutex<LiveAiPanelRuntime>>, Arc<CattyAiService>) {
    if !cx.has_global::<AiPanelRuntimeGlobal>() {
        cx.set_global(AiPanelRuntimeGlobal {
            recovery: Default::default(),
            scoped_order: Default::default(),
            by_terminal: HashMap::new(),
            service: Arc::new(CattyAiService::new().expect("initialize CattyAiService")),
        });
    }
    let global = cx.global_mut::<AiPanelRuntimeGlobal>();
    let service = state.plugin.as_ref().map_or_else(|| global.service.clone(), |p| p.service.clone());
    let key = panel_key(state);
    let panel = global
        .by_terminal
        .entry(key)
        .or_insert_with(|| {
            let unsub = state.plugin.is_none().then(|| {
            let grant_dir = state.settings_dir.clone();
            netcatty_transport::ai::permission_grants::configure_permission_grants_dir(
                grant_dir.clone(),
            );
            netcatty_transport::ai::approval_gate::global_approval_gate()
                .register_grant_persister(Arc::new(move |rule| {
                    netcatty_transport::ai::permission_grants::add_permission_grant_to_dir(
                        grant_dir.as_deref(),
                        rule,
                    );
                }))
            });
            let mut panel = LiveAiPanelRuntime {
                plugin: state.plugin.clone(),
                recovery: state.vault_dir.as_ref().map(|dir| global.recovery.entry(dir.clone()).or_default().clone()).unwrap_or_default(),
                settings_dir: state.settings_dir.clone(),
                scope: state.history_scope(),
                history_store: state.vault_dir.clone().map(ChatSessionStore::new),
                grant_persister_unsub: unsub,
                ..Default::default()
            };
            panel.hydrate();global_manager::restore(&mut panel);
            Arc::new(Mutex::new(panel))
        })
        .clone();
    {
        let mut runtime = panel.lock();
        let memo_service = Arc::downgrade(&service);
        if !runtime.summary_service.ptr_eq(&memo_service) {
            runtime.revoke_successful_summary();
            runtime.summary_service = memo_service;
        }
        runtime.update_visible_scope(input_owner, state, cx);
    }
    (panel, service)
}

impl AiChatPanelState {
    pub(super) fn save_workspace_chat(&self, update: crate::shell::chat_manager::WorkspaceChatUpdate, cx: &mut App) {
        let Some(owner) = self.workspace_owner.clone() else { return };
        // Actions may originate inside a shell update. Apply the change after this
        // event so both mounted and still-unmounted restored workspaces can be updated.
        cx.defer(move |cx| {
            let _ = owner.update(cx, |shell, cx| shell.save_workspace_chat(update, cx));
        });
    }

    pub(super) fn history_scope(&self) -> ChatScope {
        if self.chat_scope.tab == self.terminal_scope {
            self.chat_scope.clone()
        } else {
            ChatScope::from_tab(&self.terminal_scope)
        }
    }
}

pub(crate) fn release_workspace(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, scope: &ChatScope, cx: &mut App) {
    global_manager::remove_closed_scope(state, scope);
    release_panel(input_owner,state,scope,cx);
}

pub(super) fn release_panel(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, scope: &ChatScope, cx: &mut App) {
    let workspace = scope.tab.as_str();
    if !cx.has_global::<AiPanelRuntimeGlobal>() {
        return;
    }
    cx.global::<AiPanelRuntimeGlobal>().service.clear_successful_summary();
    let owner = state.read_tools.as_ref().map(|b| b.1);
    let key = (owner, state.settings_dir.clone(), workspace.to_owned());
    if let Some(runtime) = cx
        .global_mut::<AiPanelRuntimeGlobal>()
        .by_terminal
        .remove(&key)
    {
        let mut panel = runtime.lock();
        for id in panel
            .parked_drafts
            .keys()
            .map(|(scope, _)| scope.clone())
            .chain(std::iter::once(panel.scope.id()))
        {
            let key = scope.composer_key_for(owner, &id);
            UiInputRegistry::remove_textarea(input_owner, &key, cx);
            UiInputRegistry::remove_prefix(input_owner, &format!("{key}."), cx);
        }
        panel.stop_all_replies();
    }
}

pub(crate) fn attach_terminal_selection(input_owner: gpui_kit::WindowId, state:&AiChatPanelState,text:&str,cx:&mut App){
    if let Some(file)=ChatFile::terminal_selection(text) {
        let (rt,_)=ensure_ai_runtime(input_owner, state,cx);
        rt.lock().draft_files.push(file);
    }
}

// Browser textarea.value puts the caret after a programmatic replacement.
// GPUI's multiline set_value resets it to the beginning.
pub(super) fn replace_composer_text(key:&str,text:&str,w:&mut Window,cx:&mut App) {
    let field=UiInputRegistry::ensure_textarea(key,"","",w,cx);
    field.update(cx,|input,cx|{
        input.set_value(text.to_owned(),w,cx);
        input.set_selected_range(text.len()..text.len(),cx);
        input.focus(w,cx);
    });
}

pub(crate) fn submit_chat_prompt(input_owner: gpui_kit::WindowId, prompt: &str, state: &AiChatPanelState, host: &str, snapshot: Option<&str>, cx: &mut App) {
    match parse_system_slash_command(prompt) {
        Some("chats")=>{listing::list(input_owner, state,cx);return;}
        Some("rebind")=>{let arg=prompt.trim().get("/rebind".len()..).unwrap_or("").trim();listing::rebind(input_owner, arg,state,cx);return;}
        _=>{}
    }
    let (runtime, service) = ensure_ai_runtime(input_owner, state, cx);
    let stamp = runtime.lock().draft_stamp();
    submit_prompt_or_command(prompt, &state.attachments, Some(&stamp), state.agent, state.permission_mode, host, snapshot, state.read_tools.clone(), &state.terminal_scope, runtime, service, cx);
}

pub(crate) fn stop_chat_turn(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) {
    let (runtime, _) = ensure_ai_runtime(input_owner, state, cx);
    let mut rt = runtime.lock();
    rt.stop_and_save(state.agent);
    cx.refresh_windows();
}

pub(crate) fn decide_chat_approval(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, call_id: &str, approved: bool, cx: &mut App) {
    let (runtime, _) = ensure_ai_runtime(input_owner, state, cx);
    // The shell dispatching this action must be readable again before checking ownership.
    let call = call_id.to_owned();
    let chat = runtime.lock().active_session_id.clone();
    cx.defer(move |cx| {
        let rt = runtime.lock();
        if rt.active_session_id != chat || (approved && rt.reply.stale_sftp(&call, cx)) { return; }
        drop(rt);
        let decision = if approved { ToolApprovalDecision::ApproveOnce } else { ToolApprovalDecision::Reject };
        resolve_tool_approval(&runtime, &call, decision);
        cx.refresh_windows();
    });
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn pending_terminal_review(
    state: &AiChatPanelState, w: &Window, cx: &mut App, id: &str, tool: &str, args: &serde_json::Value,
) -> async_channel::Receiver<bool> {
    let (panel, _) = ensure_ai_runtime(w.window_handle().window_id(), state, cx);
    let mut rt = panel.lock();
    let mut msg = LiveChatMessage::new(AiMessageRole::Assistant, id.into(), String::new());
    msg.streaming = true;
    msg.tool_group_expanded = true;
    rt.reply.messages.push(msg);
    rt.reply.cancel = Some(CancellationToken::new());
    rt.sync_active_session_snapshot(AiAgentKind::Catty);
    let chat = rt.active_session_id.clone().unwrap();
    let (respond, response) = async_channel::bounded(1);
    rt.apply_reply_chunk(&chat, id, AiStreamChunk::ToolApprovalRequired {
        tool_call_id: id.into(), tool_name: tool.into(), arguments_json: args.to_string(), respond,
    }, AiAgentKind::Catty);
    response
}

#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn visible_chat_messages(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) -> (Vec<String>, bool) {
    let (panel, _) = ensure_ai_runtime(input_owner, state, cx);
    let rt = panel.lock();
    (rt.reply.messages.iter().map(|m| m.content.clone()).collect(), rt.is_streaming())
}
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn preview_focused_control(state: &AiChatPanelState, w: &Window, cx: &mut App) -> Option<usize> {
    ensure_ai_runtime(w.window_handle().window_id(), state, cx).0.lock().preview.as_ref()?.focused_control(w)
}
#[cfg(all(test, feature = "ui-tests"))]
pub(crate) fn transcript_position(input_owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) -> (Pixels, Option<String>, Pixels) {
    let (panel, _) = ensure_ai_runtime(input_owner, state, cx);
    let rt = panel.lock();
    (rt.scroll_handle.offset().y, rt.transcript.pinned.clone(), rt.scroll_handle.max_offset().y)
}
#[cfg(all(test,feature="ui-tests"))]
pub(crate) fn visible_input_estimate(input_owner: gpui_kit::WindowId, state:&AiChatPanelState,cx:&mut App)->Option<(u64,u64)>{
    ensure_ai_runtime(input_owner, state,cx).0.lock().visible_usage()
}
#[cfg(all(test,feature="ui-tests"))]
pub(crate) fn command_note(input_owner: gpui_kit::WindowId, state:&AiChatPanelState,cx:&mut App)->Option<String>{ensure_ai_runtime(input_owner, state,cx).0.lock().panel_command_note.clone()}


pub(crate) fn parse_configured_providers(values: &[serde_json::Value]) -> Vec<ConfiguredProvider> {
    values.iter().filter_map(|value| {
        let config = ProviderConfig::from_json(value)?;
        let models = value["models"].as_array().into_iter().flatten()
            .filter_map(|m|m.as_str()).map(str::to_owned).collect();
        Some(ConfiguredProvider {
            id: config.id.clone(), name: config.name.clone(), default_model: config.default_model.clone().unwrap_or_default(),
            enabled: config.enabled, models, config,
        })
    }).collect()
}

pub(super) fn opencode_headers(base_url: &str, session: Option<&str>, headers: &mut HashMap<String, String>) {
    let Some(url) = url::Url::parse(base_url).ok() else { return; };
    if !url.host_str().is_some_and(|host| host == "opencode.ai" || host.ends_with(".opencode.ai")) {
        return;
    }
    for (key,value) in [("x-opencode-session",session.filter(|v| !v.is_empty())),("User-Agent",Some("Netcatty-AI/1.0"))] {
        if let Some(value) = value.filter(|_| !headers.keys().any(|k| k.eq_ignore_ascii_case(key))) {
            headers.insert(key.to_owned(),value.to_owned());
        }
    }
}

pub(crate) fn resolve_chat_credentials(mut request: AiTurnRequest) -> Result<AiTurnRequest, netcatty_transport::TransportError> {
    use netcatty_transport::TransportError;
    if request.base_url.trim().is_empty() {
        return Err(TransportError::Connect("Set a base URL for this AI provider in Settings.".into()));
    }
    let decrypt = |value: &str| {
        decrypt_secret_field(value).value.ok_or_else(||TransportError::Auth(
            "A saved credential could not be unlocked. Check this AI provider in Settings.".into()))
    };
    request.api_key = decrypt(&request.api_key)?;
    for value in request.extra_headers.values_mut() {
        *value = decrypt(value)?;
    }
    Ok(request)
}

