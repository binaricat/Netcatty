//! App-layer routing for plugin AI capabilities:
//! - `ai.model-invocation` (`ai.openChat`/`startTurn`/`readTurn`/`stopTurn`/`closeChat`)
//! - `ai.agent-sessions` (`agent.*`)
//! - `ai.sidebar-tools` (`ai.registerTools`/`setContext`/`openSidebar`/`closeSidebar`)

use super::*;
use crate::chrome::plugins::assistant::Assistant;
use crate::runtime::plugin_host_views as views;
use netcatty_transport::plugin_host::SidebarTools;
use crate::chrome::settings::tab_ai::{
    AiProviderId, FixedModelProtocol, ProviderStyle, normalize_ollama_sdk_base_url,
    provider_preset, resolve_provider_model_protocol, resolve_provider_style,
    stored_provider_configs,
};
use crate::chrome::side_panel::ai_chat::{model_prefs, parse_configured_providers};
use netcatty_transport::plugin_host::ai_broker::HostAiProviderConfig;
use netcatty_transport::types::AiProviderKind;

fn resolve_active_catty_provider(
    settings: Option<&SettingsRuntime>,
) -> Option<HostAiProviderConfig> {
    let settings = settings?;
    let raw = stored_provider_configs(&settings.settings().ai);
    let providers = parse_configured_providers(raw);
    let (provider, model_id) = model_prefs::effective_catty(settings, &providers);
    let provider = provider?;
    let model = if model_id.trim().is_empty() {
        provider.default_model.trim().to_owned()
    } else {
        model_id.trim().to_owned()
    };
    if model.is_empty() {
        return None;
    }

    let kind = match resolve_provider_style(
        provider.config.provider_id,
        provider.config.style,
        Some(&model),
    ) {
        ProviderStyle::Anthropic => AiProviderKind::Anthropic,
        ProviderStyle::Google => AiProviderKind::GoogleGemini,
        ProviderStyle::OpenAi => AiProviderKind::OpenAiCompatible,
    };

    let pid = provider.config.provider_id;
    let preset = provider_preset(pid);
    let base_url = if pid == AiProviderId::OpencodeGo {
        match resolve_provider_model_protocol(pid, Some(&model)) {
            Some(FixedModelProtocol::Messages) => {
                "https://opencode.ai/inference/go/anthropic/v1".into()
            }
            Some(FixedModelProtocol::Google) => {
                "https://opencode.ai/inference/go/google/v1beta".into()
            }
            _ => preset.default_base_url.into(),
        }
    } else {
        let base = provider
            .config
            .base_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(preset.default_base_url);
        if pid == AiProviderId::Ollama {
            normalize_ollama_sdk_base_url(base)
        } else {
            base.to_owned()
        }
    };

    let raw_key = provider.config.api_key.clone().unwrap_or_default();
    let api_key = if raw_key.is_empty()
        && pid == AiProviderId::Ollama
        && kind == AiProviderKind::OpenAiCompatible
    {
        "ollama".into()
    } else {
        raw_key
    };
    if api_key.is_empty() && pid != AiProviderId::Ollama && pid != AiProviderId::Custom {
        return None;
    }

    let extra_headers = provider
        .config
        .custom_headers
        .clone()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let label = format!("{} · {}", provider.name, model);

    Some(HostAiProviderConfig {
        label,
        provider: kind,
        base_url,
        api_key,
        model,
        extra_headers,
    })
}

impl NetcattyShell {
    // Only trusted Catty controls may open these host dialogs. Plugin RPC
    // accepts neither a history operation nor a destination path.
    pub(crate) fn plugin_chat_dialog(
        &mut self, action: crate::chrome::side_panel::state::SidePanelAction,
        w: &mut Window, cx: &mut Context<Self>,
    ) {
        use crate::chrome::side_panel::{state::SidePanelAction, ai_chat::global_manager::Action};
        if self.app_locked { return; }
        match action {
            SidePanelAction::AiManageChat(Action::Export(id)) => self.choose_chat_history_file(false, Some(id), w, cx),
            SidePanelAction::AiHistoryFile { import } => self.choose_chat_history_file(import, None, w, cx),
            SidePanelAction::AiOpenSettings => self.handle_side_panel_action(action, w, cx),
            _ => {}
        }
    }

    pub(in crate::shell) fn toggle_plugin_ai(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_locked {
            return;
        }
        let Some((page, tools)) = views::active_sidebar_tools(cx) else {
            return;
        };
        if views::assistant(tools.view_id(), cx).is_some() {
            views::set_assistant(tools.view_id(), None, cx);
        } else if tools.snapshot().is_some() {
            self.show_plugin_ai(page.plugin_name, tools, "", window, cx);
        }
    }

    fn show_plugin_ai(
        &self,
        name: String,
        tools: SidebarTools,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = tools.view_id().to_owned();
        if let Some(panel) = views::assistant(&id, cx) {
            panel.update(cx, |a, cx| a.prefill(prompt, window, cx));
            return;
        }
        let settings = self.settings_runtime.as_ref().map(|s| s.root_dir().to_owned());
        let vault = self.vault_runtime.as_ref().map(|v| v.root_dir().to_owned());
        let owner = cx.weak_entity();
        let tokens = self.appearance.read(cx).tokens();
        let panel = cx.new(|cx| {
            let mut panel = Assistant::new(name, tokens, tools, settings, vault, prompt, window, cx);
            panel.attach_shell(owner);
            panel
        });
        views::set_assistant(&id, Some(panel), cx);
    }

    pub(super) fn plugin_ai_request(
        &mut self,
        request: PluginRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = crate::runtime::plugin_host_views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            request.respond(Err("Plugin host unavailable"));
            return;
        };
        let broker = controller.plugin_host_service().ai_broker();
        let params = request.args[0].clone();
        let plugin_id = request.plugin_id.clone();
        let plugin_name = request.plugin_name.clone();
        let runtime_id = request.runtime_id;
        let cancel = request.cancellation.clone();

        match request.method {
            "ai.openChat" => {
                let provider = resolve_active_catty_provider(self.settings_runtime.as_ref());
                let res = broker
                    .open_chat(&plugin_id, runtime_id, provider)
                    .map(Some);
                request.respond(res);
            }
            "ai.startTurn" => {
                TokioRuntime::handle(cx).spawn(async move {
                    let res = broker
                        .start_turn(&plugin_id, runtime_id, &params, cancel)
                        .await
                        .map(Some);
                    request.respond(res);
                });
            }
            "ai.readTurn" => {
                TokioRuntime::handle(cx).spawn(async move {
                    let res = broker
                        .read_turn(&plugin_id, runtime_id, &params)
                        .await
                        .map(Some);
                    request.respond(res);
                });
            }
            "ai.stopTurn" => {
                let res = broker.stop_turn(&plugin_id, runtime_id, &params).map(Some);
                request.respond(res);
            }
            "ai.closeChat" => {
                let res = broker.close_chat(&plugin_id, runtime_id, &params).map(Some);
                request.respond(res);
            }
            "ai.registerTools" => {
                let res = broker
                    .register_sidebar_tools(&plugin_id, &plugin_name, runtime_id, &params)
                    .map(Some);
                request.respond(res);
            }
            "ai.setContext" => {
                let res = broker
                    .set_sidebar_context(&plugin_id, &plugin_name, runtime_id, &params)
                    .map(|()| None);
                request.respond(res);
            }
            "ai.openSidebar" | "ai.closeSidebar" => {
                let requested = params["viewId"].as_str().or_else(|| params.as_str());
                let Some((page, tools)) =
                    views::active_sidebar_tools(cx).filter(|(page, tools)| {
                        self.active_tab_id == VAULT_TAB_ID
                            && page.plugin_id == plugin_id
                            && tools.runtime_id() == runtime_id
                            && requested.is_none_or(|id| id == tools.view_id())
                    })
                else {
                    request.respond(Err("Open the plugin page first"));
                    return;
                };
                if request.method == "ai.closeSidebar" {
                    views::set_assistant(tools.view_id(), None, cx);
                } else {
                    // A plugin may suggest text, but only the user submits it.
                    let prompt = params["prompt"].as_str().unwrap_or_default();
                    self.show_plugin_ai(page.plugin_name, tools, prompt, window, cx);
                }
                request.respond(Ok(None));
            }
            "agent.listBackends" => {
                let provider = resolve_active_catty_provider(self.settings_runtime.as_ref());
                let res = broker
                    .agent_list_backends(&plugin_id, runtime_id, provider)
                    .map(Some);
                request.respond(res);
            }
            "agent.selectTargets" => {
                let res = broker
                    .agent_select_targets(&plugin_id, runtime_id)
                    .map(Some);
                request.respond(res);
            }
            "agent.listChats" => {
                let res = broker.agent_list_chats(&plugin_id).map(Some);
                request.respond(res);
            }
            "agent.openChat" => {
                let res = broker
                    .agent_open_chat(&plugin_id, runtime_id, &params)
                    .map(Some);
                request.respond(res);
            }
            "agent.send" => {
                TokioRuntime::handle(cx).spawn(async move {
                    let res = broker
                        .agent_send(&plugin_id, runtime_id, &params, cancel)
                        .await
                        .map(Some);
                    request.respond(res);
                });
            }
            "agent.read" => {
                TokioRuntime::handle(cx).spawn(async move {
                    let res = broker
                        .agent_read(&plugin_id, runtime_id, &params)
                        .await
                        .map(Some);
                    request.respond(res);
                });
            }
            "agent.history" => {
                let res = broker
                    .agent_history(&plugin_id, runtime_id, &params)
                    .map(Some);
                request.respond(res);
            }
            "agent.stop" => {
                let res = broker.agent_stop(&plugin_id, runtime_id, &params).map(Some);
                request.respond(res);
            }
            "agent.closeChat" => {
                let res = broker
                    .agent_close_chat(&plugin_id, runtime_id, &params)
                    .map(Some);
                request.respond(res);
            }
            _ => request.respond(Err("Unsupported AI request")),
        }
    }

    fn selected_context_items(
        &self,
        cx: &App,
    ) -> Vec<(
        netcatty_transport::plugin_host::SelectedContextCandidate,
        String,
    )> {
        use netcatty_transport::plugin_host::{
            SELECTED_CONTEXT_CONTENT_BYTES as CONTENT_BYTES,
            SELECTED_CONTEXT_TITLE_MAX_CHARS as TITLE_MAX_CHARS, SelectedContextCandidate,
        };
        use sha2::{Digest, Sha256};

        fn version_hash(parts: &[&str]) -> String {
            let mut hasher = Sha256::new();
            for p in parts {
                hasher.update(p.as_bytes());
                hasher.update([0u8]);
            }
            let digest = hasher.finalize();
            let mut hex = String::with_capacity(24);
            for b in &digest[..12] {
                use std::fmt::Write as _;
                let _ = write!(&mut hex, "{b:02x}");
            }
            hex
        }

        fn clip_chars(s: &str, max: usize) -> String {
            s.chars().take(max).collect()
        }

        fn clip_bytes(s: &str, max: usize) -> String {
            if s.len() <= max {
                return s.to_owned();
            }
            let mut end = max;
            while end > 0 && !s.is_char_boundary(end) {
                end -= 1;
            }
            s[..end].to_owned()
        }

        let mut items = Vec::new();
        let active_tab = self.active_tab_id.as_str();

        // 1. workspace (if active tab is an explicit workspace)
        if self.workspace_controller.is_explicit_workspace(active_tab) {
            let title = self
                .tabs
                .iter()
                .find(|t| t.id == active_tab)
                .map(|t| t.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Workspace".to_owned());
            let members: Vec<String> = self
                .workspace_controller
                .workspace_sessions_summary(active_tab, cx)
                .into_iter()
                .map(|(sid, lbl)| format!("{sid}: {lbl}"))
                .collect();
            let text = clip_bytes(
                &format!("Workspace: {title}\nSessions:\n{}", members.join("\n")),
                CONTENT_BYTES,
            );
            let version = version_hash(&["workspace", active_tab, &title, &text]);
            items.push((
                SelectedContextCandidate {
                    key: format!("workspace:{active_tab}"),
                    scope: "workspace".into(),
                    title: clip_chars(&title, TITLE_MAX_CHARS),
                    version,
                },
                text,
            ));
        }

        // 2. tab (current main-window tab summary)
        let tab_title = if active_tab == VAULT_TAB_ID {
            "Vault".to_owned()
        } else if active_tab == SFTP_TAB_ID {
            "SFTP".to_owned()
        } else {
            self.tabs
                .iter()
                .find(|t| t.id == active_tab)
                .map(|t| t.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| active_tab.to_owned())
        };
        let tab_text = clip_bytes(&format!("Active tab: {tab_title} ({active_tab})"), CONTENT_BYTES);
        let tab_ver = version_hash(&["tab", active_tab, &tab_title]);
        items.push((
            SelectedContextCandidate {
                key: format!("tab:{active_tab}"),
                scope: "tab".into(),
                title: clip_chars(&tab_title, TITLE_MAX_CHARS),
                version: tab_ver,
            },
            tab_text,
        ));

        // 3. session (active live terminal session curated text)
        if let Some((session_id, entity)) = self.active_live_terminal_session(cx) {
            let session = entity.read(cx);
            let title = if !session.label.is_empty() {
                session.label.clone()
            } else {
                session_id.clone()
            };
            let (lines, _, _, _) = session.engine.viewport_snapshot();
            let tail = lines
                .iter()
                .rev()
                .take(80)
                .cloned()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            let text = clip_bytes(&tail, CONTENT_BYTES);
            let version = version_hash(&[
                "session",
                &session_id,
                &session.connection_attempt.to_string(),
                &text,
            ]);
            items.push((
                SelectedContextCandidate {
                    key: format!("session:{session_id}"),
                    scope: "session".into(),
                    title: clip_chars(&title, TITLE_MAX_CHARS),
                    version,
                },
                text,
            ));
        }

        // 4. host (selected vault host metadata — NEVER password/privateKey/passphrase)
        let selected_host_id = self
            .active_host_id
            .clone()
            .or_else(|| self.vault_selected_hosts.iter().next().cloned());
        if let Some(host_id) = selected_host_id {
            if let Some(host) = self
                .vault_runtime
                .as_ref()
                .and_then(|v| v.payload().hosts.iter().find(|h| h.id == host_id))
            {
                let mut lines = vec![
                    format!("Host: {}", host.label),
                    format!(
                        "Address: {}@{}:{}",
                        host.username,
                        host.hostname,
                        host.port.unwrap_or(22)
                    ),
                ];
                if !host.tags.is_empty() {
                    lines.push(format!("Tags: {}", host.tags.join(", ")));
                }
                if let Some(notes) = host.notes.as_deref().filter(|n| !n.is_empty()) {
                    lines.push(format!("Notes:\n{notes}"));
                }
                let text = clip_bytes(&lines.join("\n"), CONTENT_BYTES);
                let version = version_hash(&["host", &host.id, &text]);
                items.push((
                    SelectedContextCandidate {
                        key: format!("host:{}", host.id),
                        scope: "host".into(),
                        title: clip_chars(&host.label, TITLE_MAX_CHARS),
                        version,
                    },
                    text,
                ));
            }
        }

        // 5. note (active note if one is selected in Vault -> Notes)
        let selected_note_id = &self.vault_subpages.notes.selected_note_id;
        if !selected_note_id.is_empty() {
            if let Some(note) = self
                .vault_subpages
                .notes
                .notes
                .iter()
                .find(|n| n.id == *selected_note_id)
            {
                let text = clip_bytes(&note.markdown, CONTENT_BYTES);
                let version = version_hash(&["note", &note.id, &note.title, &text]);
                items.push((
                    SelectedContextCandidate {
                        key: format!("note:{}", note.id),
                        scope: "note".into(),
                        title: clip_chars(&note.title, TITLE_MAX_CHARS),
                        version,
                    },
                    text,
                ));
            }
        }

        items
    }

    /// Re-validate a `context.selected.read` reference BEFORE presenting an Ask dialog.
    pub(super) fn validate_selected_context_before_prompt(
        &self,
        request: &PluginRequest,
        cx: &App,
    ) -> Result<(), &'static str> {
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            return Err("Plugin host unavailable");
        };
        let handle = request.args[0]["handle"].as_str().unwrap_or_default();
        let version = request.args[0]["version"].as_str().unwrap_or_default();
        let items = self.selected_context_items(cx);
        controller
            .plugin_host_service()
            .selected_context()
            .resolve_current(
                handle,
                version,
                &request.plugin_id,
                &request.version,
                request.runtime_id,
                |scope, key, ver| {
                    items
                        .iter()
                        .any(|(c, _)| c.scope == scope && c.key == key && c.version == ver)
                },
            )
            .map(|_| ())
    }

    pub(super) fn plugin_selected_context_request(
        &mut self,
        request: PluginRequest,
        cx: &mut Context<Self>,
    ) {
        use netcatty_transport::plugin_host::validate_selected_context_text as validate_content_text;

        if self.app_locked || request.cancellation.is_cancelled() || request.ask {
            request.deny();
            return;
        }
        let Some(controller) = views::controller(
            self.settings_runtime.as_ref().map(|s| s.root_dir()),
            cx,
        ) else {
            request.respond(Err("Plugin host unavailable"));
            return;
        };
        let authority = controller.plugin_host_service().selected_context();
        let items = self.selected_context_items(cx);

        match request.method {
            "selectedContext.list" | "context.selected.list" => {
                if request.permission != "context.selected.list" {
                    request.deny();
                    return;
                }
                let candidates = items.into_iter().map(|(c, _)| c).collect();
                match authority.list_and_issue(
                    &request.plugin_id,
                    &request.version,
                    request.runtime_id,
                    candidates,
                ) {
                    Ok(summaries) => {
                        let json_items: Vec<Json> =
                            summaries.into_iter().map(|s| s.to_json()).collect();
                        request.respond(Ok(Some(json!({ "items": json_items }))));
                    }
                    Err(err) => request.respond(Err(err)),
                }
            }
            "selectedContext.read" | "context.selected.read" => {
                if request.permission != "context.selected.read" {
                    request.deny();
                    return;
                }
                let handle = request.args[0]["handle"].as_str().unwrap_or_default();
                let version = request.args[0]["version"].as_str().unwrap_or_default();
                let resolved = authority.resolve_current(
                    handle,
                    version,
                    &request.plugin_id,
                    &request.version,
                    request.runtime_id,
                    |scope, key, ver| {
                        items
                            .iter()
                            .any(|(c, _)| c.scope == scope && c.key == key && c.version == ver)
                    },
                );
                let resolved = match resolved {
                    Ok(r) => r,
                    Err(err) => {
                        request.respond(Err(err));
                        return;
                    }
                };
                let Some((_, text)) = items.iter().find(|(c, _)| {
                    c.scope == resolved.summary.scope
                        && c.key == resolved.key
                        && c.version == resolved.summary.version
                }) else {
                    authority.release_handle(handle);
                    request.respond(Err("Selected context changed"));
                    return;
                };
                if let Err(err) = validate_content_text(text) {
                    request.respond(Err(err));
                    return;
                }
                // Post-read re-validation check (Electron selectedContextAuthority.cjs:110).
                if let Err(err) = authority.resolve_current(
                    handle,
                    version,
                    &request.plugin_id,
                    &request.version,
                    request.runtime_id,
                    |scope, key, ver| {
                        items
                            .iter()
                            .any(|(c, _)| c.scope == scope && c.key == key && c.version == ver)
                    },
                ) {
                    request.respond(Err(err));
                    return;
                }
                let mut out = resolved.summary.to_json();
                out["text"] = json!(text);
                request.respond(Ok(Some(out)));
            }
            _ => request.deny(),
        }
    }
}
