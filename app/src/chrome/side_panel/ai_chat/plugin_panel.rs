//! Per-mount authority for the shared Catty panel. History uses the Electron
//! page target. A new render mount never inherits an old worker's live handles.
use super::*;
use netcatty_transport::plugin_host::SidebarTools;
use std::path::PathBuf;

#[derive(Clone)]
pub(crate) struct Binding {
    pub(super) tools: SidebarTools,
    pub(super) mode: AiPermissionMode,
    pub(super) service: Arc<CattyAiService>,
    pub(super) closed: CancellationToken,
}
impl std::fmt::Debug for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginChat")
            .field("view", &self.tools.view_id())
            .finish()
    }
}
impl PartialEq for Binding {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.service, &other.service)
    }
}

fn scope(plugin: &str, view: &str) -> ChatScope {
    ChatScope {
        tab: format!("plugin-sidebar:{}", uuid::Uuid::new_v4()),
        plugin_owner: Some(plugin.to_owned()),
        target: Some(format!("plugin-view:{view}")),
        ..Default::default()
    }
}

pub(super) fn owns_record(scope: &ChatScope, record: &serde_json::Value) -> bool {
    scope.is_plugin()
        && record["scope"]["type"] == "global"
        && record["scope"]["targetId"].as_str() == scope.target.as_deref()
        && record.get("agentId").is_none_or(|a| a == "catty")
        && scope.plugin_owner.as_deref().is_some_and(|owner| {
            if let Some(stamp) = record["scope"].get("pluginId") {
                return stamp == owner;
            }
            // Electron identifies a conversation by the page alone. A legacy
            // tool result may also carry an origin. Never ignore a mismatch.
            record["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|m| m["toolResults"].as_array().into_iter().flatten())
                .filter_map(|r| r["content"]["_netcattyArtifact"].get("_netcattyPluginId"))
                .all(|stamp| stamp == owner)
        })
}

pub(crate) fn state(
    tools: SidebarTools,
    settings_dir: Option<PathBuf>,
    vault_dir: Option<PathBuf>,
) -> AiChatPanelState {
    let chat_scope = scope(tools.plugin_id(), tools.view_id());
    AiChatPanelState {
        terminal_scope: chat_scope.tab.clone(),
        chat_scope,
        settings_dir,
        vault_dir,
        plugin: Some(Binding {
            // Do not share the terminal service's MCP registry or credentials.
            service: Arc::new(CattyAiService::new().expect("initialize CattyAiService")),
            closed: tools.cancellation(),
            mode: AiPermissionMode::Confirm,
            tools,
        }),
        ..Default::default()
    }
}

pub(crate) fn prefill(state: &AiChatPanelState, prompt: &str, w: &mut Window, cx: &mut App) {
    let owner = w.window_handle().window_id();
    ensure_ai_runtime(owner, state, cx);
    let key = composer_input_key(state, &state.terminal_scope);
    if prompt.is_empty() {
        UiInputRegistry::ensure_textarea(&key, "", "", w, cx);
        UiInputRegistry::focus(&key, w, cx);
    } else {
        bridge_api::replace_composer_text(&key, prompt, w, cx);
    }
}

pub(crate) fn dispatch(
    state: &mut AiChatPanelState,
    action: SidePanelAction,
    w: &mut Window,
    cx: &mut App,
) {
    let owner = w.window_handle().window_id();
    use global_manager::Action;
    if state
        .plugin
        .as_ref()
        .is_none_or(|p| p.closed.is_cancelled())
    {
        return;
    }
    let owns = |ids: &[String], cx: &mut App| {
        let (panel, _) = ensure_ai_runtime(owner, state, cx);
        let panel = panel.lock();
        !ids.is_empty()
            && ids
                .iter()
                .all(|id| panel.sessions.iter().any(|s| &s.id == id))
    };
    match action {
        SidePanelAction::AiHistoryFile { .. }
        | SidePanelAction::AiOpenSettings
        | SidePanelAction::AiManageChat(Action::Export(_)) => {
            if let SidePanelAction::AiManageChat(Action::Export(ref id)) = action {
                if !owns(std::slice::from_ref(id), cx) {
                    return;
                }
            }
            if let Some(shell) = state.workspace_owner.as_ref() {
                let _ = shell.update(cx, |shell, cx| shell.plugin_chat_dialog(action, w, cx));
            }
        }
        SidePanelAction::AiManageChat(Action::Remove(ids)) if owns(&ids, cx) => {
            let Some(dir) = state.vault_dir.clone() else {
                return;
            };
            match ChatSessionStore::new(dir).remove_chats(&ids) {
                Ok(_) => global_manager::forget(state, &ids, cx),
                Err(e) => {
                    crate::chrome::overlays::toast_error(e.to_string(), None);
                }
            }
        }
        SidePanelAction::AiManageChat(Action::Titles(ids)) if owns(&ids, cx) => {
            global_manager::regenerate(owner, state, ids, cx);
        }
        SidePanelAction::AiToggleHistoryDrawer => {
            state.history_drawer_open = !state.history_drawer_open
        }
        SidePanelAction::AiSetPermissionMode(mode) => {
            // This choice applies to this mount alone. Never change terminal preferences
            // or carry Auto into another plugin, page or subsequent activation.
            state.permission_mode = mode;
            if let Some(binding) = &mut state.plugin {
                binding.mode = mode;
            }
            let (runtime, _) = ensure_ai_runtime(owner, state, cx);
            if let Some(binding) = &mut runtime.lock().plugin {
                binding.mode = mode;
            };
        }
        SidePanelAction::AiSetHistoryScopeGlobal(global) => state.history_scope_global = global,
        SidePanelAction::AiStopStreaming => stop_chat_turn(owner, state, cx),
        SidePanelAction::AiManageChat(global_manager::Action::RemoveScoped(id)) => {
            let Some(dir) = state.vault_dir.clone() else {
                return;
            };
            match global_manager::remove_scoped(owner, &ChatSessionStore::new(dir), state, &id, cx)
            {
                Ok(true) => state.history_drawer_open = false,
                Ok(false) => (),
                Err(e) => {
                    crate::chrome::overlays::toast_error(e.to_string(), None);
                }
            }
        }
        SidePanelAction::AiManageChat(global_manager::Action::Open(id)) => {
            if owns(std::slice::from_ref(&id), cx) {
                global_manager::open(owner, state, &id, cx);
                state.history_drawer_open = false;
            }
        }
        _ => return,
    }
    cx.refresh_windows();
}

pub(crate) fn release(owner: gpui_kit::WindowId, state: &AiChatPanelState, cx: &mut App) {
    if let Some(plugin) = &state.plugin {
        plugin.closed.cancel();
    }
    // Keep saved history and its selection. Only the live mount is leaving.
    bridge_api::release_panel(owner, state, &state.chat_scope, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn overlapping_namespaces_cannot_share_stamped_history_or_branches() {
        let a = scope("org.example", "org.example.tools.page");
        let b = scope("org.example.tools", "org.example.tools.page");
        let mut record = serde_json::json!({"scope":a.record(),"agentId":"catty"});
        assert!(owns_record(&a, &record));
        assert!(!owns_record(&b, &record));
        record["scope"]["pluginId"] = serde_json::Value::Null;
        assert!(!owns_record(&a, &record));
        record["scope"].as_object_mut().unwrap().remove("pluginId");
        assert!(owns_record(&a, &record));
        record["messages"] = serde_json::json!([{"toolResults":[{"content":{
            "_netcattyArtifact":{"_netcattyPluginId":"org.example"}
        }}]}]);
        assert!(owns_record(&a, &record));
        assert!(!owns_record(&b, &record));
        let mut branch = record.clone();
        a.apply_to_branch(&record, &mut branch);
        branch["messages"] = serde_json::json!([]);
        assert_eq!(branch["scope"]["pluginId"], "org.example");
        assert!(!owns_record(&b, &branch));
    }
    #[::core::prelude::v1::test]
    fn new_mount_restores_only_the_page_history_and_has_its_own_composer() {
        let first = scope("org.example", "org.example.page");
        let next = scope("org.example", "org.example.page");
        assert_ne!(first.composer_key(None), next.composer_key(None));
        assert_eq!(first.id(), "global:plugin-view:org.example.page");
        let record = serde_json::json!({"scope":first.record(),"agentId":"catty"});
        assert!(owns_record(&next, &record));
        assert!(!owns_record(
            &scope("org.example", "org.example.page2"),
            &record
        ));
        assert!(!owns_record(&ChatScope::from_tab("vault"), &record));
        for bad in [
            serde_json::json!({"scope":{"type":"global"}}),
            serde_json::json!({"scope":{"type":"terminal","targetId":"plugin-view:org.example.page"}}),
            serde_json::json!({"scope":first.record(),"agentId":"codex"}),
        ] {
            assert!(!owns_record(&next, &bad));
        }
    }
}

pub(super) fn context_header(
    state: &AiChatPanelState,
    ui: &UiTokens,
    w: &mut Window,
    cx: &mut App,
) -> Option<Div> {
    let binding = state.plugin.as_ref()?;
    let snapshot = binding.tools.snapshot()?;
    let page = snapshot.contexts.first();
    let title = page
        .and_then(|p| p.title.as_ref())
        .or_else(|| page.map(|p| &p.plugin_name))
        .or_else(|| snapshot.tools.first().map(|t| &t.plugin_name))?;
    let mut header = div()
        .px(px(12.))
        .py(px(6.))
        .text_size(px(12.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_shrink_0();
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex_1().min_w_0().truncate().child(title.clone()));
    if !snapshot.tools.is_empty() {
        let toggle = w.use_keyed_state(
            SharedString::from(format!("plugin-tools-{}", state.terminal_scope)),
            cx,
            |_, _| false,
        );
        let expanded = *toggle.read(cx);
        let label = if crate::chrome::i18n::Messages::current(cx)
            .locale()
            .starts_with("zh")
        {
            format!("{} 个工具", snapshot.tools.len())
        } else {
            format!("{} tools", snapshot.tools.len())
        };
        row = row.child(
            div()
                .id("plugin-tools")
                .debug_selector(|| "plugin-tools".into())
                .cursor_pointer()
                .text_color(if expanded {
                    ui.primary
                } else {
                    ui.muted_foreground
                })
                .rounded(px(10.))
                .px(px(7.))
                .py(px(2.))
                .bg(ui.muted)
                .child(label)
                .on_click(move |_, _, cx| {
                    toggle.update(cx, |open, _| *open = !*open);
                    cx.refresh_windows();
                }),
        );
        header = header.child(row);
        if expanded {
            header = header.child(
                div()
                    .id("plugin-tools-list")
                    .debug_selector(|| "plugin-tools-list".into())
                    .max_h(px(86.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(snapshot.tools.iter().map(|t| {
                        let detail = t.description.clone();
                        div()
                            .id(SharedString::from(t.qualified_name.clone()))
                            .text_size(px(11.))
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(ui.muted)
                            .child(t.name.clone())
                            .tooltip(move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(detail.clone())
                                    .build(w, cx)
                            })
                    })),
            );
        }
    } else {
        header = header.child(row);
    }
    if let Some(sub) = page.and_then(|p| p.subtitle.as_ref()) {
        header = header.child(
            div()
                .text_color(ui.muted_foreground)
                .truncate()
                .child(sub.clone()),
        );
    }
    Some(header)
}

pub(super) fn suggestions(
    state: &AiChatPanelState,
    ui: &UiTokens,
    enabled: bool,
) -> Option<AnyElement> {
    let binding = state.plugin.as_ref()?;
    let snapshot = binding.tools.snapshot()?;
    let page = snapshot.contexts.first()?;
    if page.suggested_prompts.is_empty() {
        return None;
    }
    let mut chips = div()
        .id("plugin-suggestions")
        .max_h(px(112.))
        .overflow_y_scroll()
        .px(px(12.))
        .pb(px(6.))
        .flex()
        .flex_wrap()
        .gap(px(6.));
    for (i, item) in page.suggested_prompts.iter().enumerate() {
        let state = state.clone();
        let prompt = item.prompt.clone();
        let name = page.plugin_name.clone();
        chips = chips.child(
            div()
                .id(("plugin-suggestion", i))
                .debug_selector(move || format!("plugin-suggestion-{i}"))
                .text_size(px(11.5))
                .bg(ui.muted.alpha(0.4))
                .px(px(9.))
                .py(px(5.))
                .rounded(px(7.))
                .child(item.label.clone())
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(|s| s.bg(ui.muted))
                        .on_click(move |_, w, cx| {
                            if state
                                .plugin
                                .as_ref()
                                .is_none_or(|p| p.closed.is_cancelled())
                            {
                                return;
                            }
                            let owner = w.window_handle().window_id();
                            let (rt, _) = ensure_ai_runtime(owner, &state, cx);
                            let panel = rt.lock();
                            if panel.is_streaming() || !panel.reply.messages.is_empty() {
                                return;
                            }
                            let prefill = !panel.draft_files.is_empty()
                                || parse_system_slash_command(&prompt).is_some();
                            drop(panel);
                            if prefill {
                                bridge_api::replace_composer_text(
                                    &composer_input_key(&state, &state.terminal_scope),
                                    &prompt,
                                    w,
                                    cx,
                                );
                            } else {
                                bridge_api::submit_chat_prompt(
                                    owner, &prompt, &state, &name, None, cx,
                                );
                            }
                        })
                }),
        );
    }
    Some(chips.into_any_element())
}
