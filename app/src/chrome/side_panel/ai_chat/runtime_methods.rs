use super::*;

impl LiveAiPanelRuntime {
    pub(super) fn visible_agent_id(&self, draft: AiAgentKind) -> &str {
        if self.plugin.is_some() { return "catty"; }
        self.active_session_id
            .as_ref()
            .and_then(|id| self.sessions.iter().find(|s| &s.id == id))
            .map(|session| {
                session
                    .source
                    .as_ref()
                    .and_then(|row| row["agentId"].as_str())
                    .unwrap_or(session.agent.id())
            })
            .or(self.selected_agent_id.as_deref())
            .unwrap_or(draft.id())
    }
    pub(super) fn visible_agent(&self, draft: AiAgentKind) -> (AiAgentKind, String) {
        let id = self.visible_agent_id(draft);
        let kind = match id {
            "catty" => AiAgentKind::Catty,
            "claude" | "discovered_claude" => AiAgentKind::Claude,
            _ => AiAgentKind::Codex,
        };
        let fallback = if id == kind.id() {
            kind.display_name()
        } else {
            id
        };
        (
            kind,
            self.external_agent_info
                .iter()
                .find(|a| a["id"] == id)
                .and_then(|a| a["name"].as_str())
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(fallback)
                .to_owned(),
        )
    }
    pub(super) fn agent_icon(&self, id: &str) -> &'static str {
        let entry = self.external_agent_info.iter().find(|a| a["id"] == id);
        let field = |key: &str| entry.and_then(|v| v[key].as_str()).unwrap_or_default();
        let command = if field("command").is_empty() {
            field("cliPath")
        } else {
            field("command")
        };
        netcatty_domain::agent_icon::resolve(
            id,
            field("name"),
            command,
            field("icon"),
            id == "catty",
        )
    }
    pub(super) fn agent_eligible(&self, draft: AiAgentKind) -> bool {
        let id = self.visible_agent_id(draft);
        id == "catty"
            || self.external_agent_info.iter().any(|agent| {
                agent["id"] == id
                    && netcatty_domain::models::settings::AiSettings::agent_available(agent)
            })
    }

    pub(super) fn resolve_external_agent_launch(&self, draft: AiAgentKind) -> Option<ExternalAgentLaunch> {
        if crate::upgrade_pending() {
            return None;
        }
        let id = self.visible_agent_id(draft);
        if id == "catty" {
            return None;
        }
        let entry = self.external_agent_info.iter().find(|a| {
            a["id"] == id && a["enabled"] != false && a["available"] != false
        })?;
        if entry["commandSource"] == "manual" && self.settings_dir.as_deref().is_some_and(|root| {
            netcatty_domain::FileVaultStore::desktop_profile_attached(root)
                && netcatty_domain::FileVaultStore::verified_desktop_agent_version(root, entry).is_none()
        }) {
            return None;
        }
        let str_field = |key: &str| {
            entry[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let command = str_field("command")
            .or_else(|| str_field("cliPath"))
            .or_else(|| str_field("acpCommand"))
            .or_else(|| str_field("sdkBackend"))?;
        let configured_command = netcatty_transport::ai_managed_agents::is_path_like_command(&command);
        let path = if configured_command {
            let path = std::path::PathBuf::from(&command);
            path.is_file().then_some(path)?
        } else {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .find_map(|dir| {
                    let path = dir.join(&command);
                    if path.is_file() { return Some(path); }
                    #[cfg(windows)]
                    if path.extension().is_none() && path.with_extension("exe").is_file() {
                        return Some(path.with_extension("exe"));
                    }
                    None
                })?
        };
        let backend = str_field("sdkBackend")
            .or_else(|| str_field("acpCommand"))
            .unwrap_or_else(|| id.to_owned());
        let kind = netcatty_transport::external_agent::ExternalAgentKind::from_backend_or_id(
            &backend, id,
        );
        use netcatty_transport::external_agent::ExternalAgentKind;
        // Launch the precise path used in the resume identity; a later
        // PATH change must not pass a native thread to another executable.
        let command = std::path::absolute(path).ok()?.to_str()?.to_owned();
        let kind = if kind == ExternalAgentKind::CodexSdk && entry["codexRuntime"] == "app-server" {
            ExternalAgentKind::CodexAppServer
        } else if kind == ExternalAgentKind::Grok
            && netcatty_transport::external_agent::grok_runtime(entry) == netcatty_domain::cli_runtime::GrokRuntime::StreamingJson {
            ExternalAgentKind::GrokStreaming
        } else { kind };
        let runtime_id = kind.runtime_id();
        let mut args = entry["acpArgs"]
            .as_array()
            .or_else(|| entry["args"].as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if args.is_empty() {
            args = kind.default_acp_args();
        }
        Some(ExternalAgentLaunch {
            kind,
            runtime_id: runtime_id.to_owned(),
            configured_command,
            agent_id: id.to_owned(),
            allow_native_questions: entry["allowNativeUserQuestions"] == true && match kind {
                ExternalAgentKind::CodexAppServer | ExternalAgentKind::CodeBuddy => true,
                ExternalAgentKind::OpenCode => netcatty_domain::cli_runtime::opencode_questions_visible(true, entry["cliVersion"].as_str()),
                _ => false,
            },
            cursor_cli: entry["cursorAuthMode"].as_str()
                .or_else(||entry["env"]["NETCATTY_CURSOR_AUTH_MODE"].as_str())
                .map_or(id == "discovered_cursor" && entry["apiKey"].is_null(), |mode| mode == "cli-login"),
            command,
            args,
        })
    }

    pub(super) fn can_send(&mut self, draft: AiAgentKind, labels: netcatty_ui::i18n::Messages) -> bool {
        if !self.agent_eligible(draft) {
            return false;
        }
        let (agent, name) = self.visible_agent(draft);
        if agent == AiAgentKind::Catty {
            if let Err(reason) = manager_titles::check_privacy_setting(self) {
                self.panel_command_note = Some(reason);
                return false;
            }
            return true;
        }
        if self.codex_model.pending_for(self.visible_agent_id(draft)) {
            self.panel_command_note = Some(labels.text("ai.chat.loadingModels").into());
            return false;
        }
        if self.resolve_external_agent_launch(draft).is_some() {
            return true;
        }
        self.panel_command_note = Some(format!(
            "{name} · {}",
            labels.text("ai.chat.agentUnavailable")
        ));
        false
    }

    pub(super) fn add_selected_user_skill(&mut self, chip: netcatty_chat_ui::ai::AiSelectedSkillChip) {
        if self.selected_user_skills.iter().any(|s| s.slug == chip.slug) {
            return;
        }
        self.selected_user_skills.push(chip);
    }

    pub(super) fn remove_selected_user_skill(&mut self, slug: &str) {
        self.selected_user_skills.retain(|s| s.slug.as_ref() != slug);
    }

    pub(super) fn is_streaming(&self) -> bool {
        self.compacting || self.reply.cancel.is_some() || self.reply.messages.iter().any(|m| m.streaming)
    }

    pub(super) fn toggle_popover(&mut self, target: ActivePopover) {
        // Claude's local card is saved separately from the general settings DB.
        if target == ActivePopover::Model && self.active_popover != Some(target)
            && matches!(self.model_pref_scope.as_str(), "claude" | "discovered_claude")
        {
            self.settings_mtime = None;
        }
        if self.active_popover==Some(ActivePopover::Notes) {self.note_picker=Default::default();}
        if target==ActivePopover::Model { if self.active_popover!=Some(target){self.codex_model=Default::default();} self.preview_provider=None;self.model_focus=Some(ModelSearchFocus::Clear);self.catalog=Default::default(); }
        if self.active_popover == Some(target) {
            self.active_popover = None;
            self.model_picker_providers_view = false;
        } else {
            self.active_popover = Some(target);
            if target != ActivePopover::Model {
                self.model_picker_providers_view = false;
            }
        }
    }

    pub(super) fn close_popovers(&mut self) {
        if self.active_popover==Some(ActivePopover::Notes) {self.note_picker=Default::default();}
        self.preview=None;
        self.link_prompt=None;
        self.active_popover = None;
        self.model_picker_providers_view = false;
    }

    #[cfg(test)]
    pub(super) fn enabled_providers(&self) -> Vec<&ConfiguredProvider> {
        self.providers.iter().filter(|p| p.enabled).collect()
    }

    pub(super) fn active_provider(&self) -> Option<&ConfiguredProvider> {
        let id = self.selected_provider_id.as_deref()?;
        self.providers.iter().find(|p| p.id == id && p.enabled)
    }


    pub(super) fn active_model_id(&self) -> String {
        self.selected_model_id.trim().to_owned()
    }

    pub(super) fn title_from_messages(messages: &[LiveChatMessage]) -> String {
        let Some(first) = messages.iter().find(|message| message.role == AiMessageRole::User && !message.catty_input_rejected) else {
            return "New Chat".into();
        };
        let value = if first.content.trim().is_empty() {
            ChatFile::fallback_title(&first.files)
        } else {
            &first.content
        };
        let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut chars = normalized.chars();
        let prefix: String = chars.by_ref().take(50).collect();
        if chars.next().is_some() { format!("{prefix}...") } else { prefix }
    }

    pub(super) fn sync_active_session_snapshot(&mut self, agent: AiAgentKind) -> bool {
        if let Some(sid) = self.active_session_id.clone() {
            if let Some(sess) = Arc::make_mut(&mut self.sessions).iter_mut().find(|s| s.id == sid) {
                if sess.title == "New Chat"
                    && sess.source.as_deref().and_then(
                        crate::runtime::vault_runtime::chat_sessions::protected_title_version
                    ).is_none()
                    && self.reply.messages.iter().any(|m|m.role==AiMessageRole::User)
                    && !sess.open_messages().iter().any(|m|m.role==AiMessageRole::User) {
                    sess.title=Self::title_from_messages(&self.reply.messages);
                }
                sess.messages = self.reply.messages.clone();
                // Keep the agent recorded when this conversation was created.
                sess.updated_at = chrono::Utc::now().timestamp_millis();
                return self.persist_active();
            }
        }
        if self.reply.messages.is_empty() { return true; }
        let title = Self::title_from_messages(&self.reply.messages);
        let id = format!("ai-sess-{}", uuid::Uuid::new_v4());
        self.next_seq += 1;
        Arc::make_mut(&mut self.sessions).insert(
            0,
            LiveChatSession {
                deferred: false,
                source:None,
                stored:None,
                live_summary_digest: None,
                id: id.clone(),
                title,
                agent,
                updated_at: chrono::Utc::now().timestamp_millis(),
                messages: self.reply.messages.clone(),
            },
        );
        // The enum groups managed agents. Preserve the actual selected ID
        // (e.g. discovered_codex) for the next turn and after reopening.
        if let Some(selected) = self.selected_agent_id.as_deref().filter(|selected| {
            agent != AiAgentKind::Catty && *selected != agent.id()
        }) {
            let session = &mut Arc::make_mut(&mut self.sessions)[0];
            let mut record = session.record(&self.scope);
            record["agentId"] = serde_json::json!(selected);
            session.source = Some(Arc::new(record));
        }
        self.active_session_id = Some(id);
        if !self.persist_active() {return false;}
        // The new chat now owns the same editor. Keep focus for follow-up messages.
        self.draft_chat.clone_from(&self.active_session_id);
        global_manager::remember(self);
        true
    }

    pub(super) fn refresh_providers_from_settings(&mut self) {
        let Some(dir) = self.settings_dir.as_ref() else { return };
        let mtime = SettingsRuntime::settings_modified_at(dir);
        let pref_scope=self.visible_agent_id(AiAgentKind::Catty).to_owned();
        if self.settings_mtime.is_some() && self.settings_mtime == mtime && self.model_pref_scope==pref_scope {
            return;
        }
        let Ok(rt) = SettingsRuntime::open_in_dir(dir.clone()) else {
            self.settings_mtime = None;
            self.tool_integration_mode = "disabled";
            self.providers.clear();
            self.selected_model_id.clear();
            self.selected_provider_id = None;
            self.reply.context_usage = None;
            return;
        };
        self.settings_mtime = mtime;
        self.manager.saved_active = global_manager::selected_scopes(&rt);
        slash::settings_changed(self,&rt);
        if self.plugin.is_none() && self.active_session_id.is_none()
            && self.selected_agent_id.is_none() && self.model_pref_scope.is_empty()
        {
            let default_id = rt.settings().ai.default_agent_id();
            if default_id != "catty" {
                self.selected_agent_id = Some(default_id.to_owned());
            }
        }
        let pref_scope = self.visible_agent_id(AiAgentKind::Catty).to_owned();
        self.model_prefs=model_prefs::Prefs::read(&rt,&pref_scope);
        self.model_pref_scope=pref_scope;
        let config = &rt.settings().ai;
        self.tool_integration_mode = match config.tool_integration_mode.trim() {
            "skills" => "skills",
            "disabled" => "disabled",
            _ => "mcp",
        };
        self.max_iterations=crate::chrome::settings::normalize_max_iterations(config.max_iterations);
        self.response_idle_secs=config.response_idle_seconds();
        self.command_timeout_secs=config.command_timeout;
        self.command_blocklist = Some(config.command_blocklist.clone()
            .unwrap_or_else(netcatty_transport::ai::safety::default_command_blocklist));
        netcatty_transport::ai::permission_grants::configure_permission_grants_dir(
            self.settings_dir.clone(),
        );
        let external=config.extras.get("externalAgents").cloned().or_else(||rt.local_ui::<serde_json::Value>("netcatty_ai_external_agents_v1"));
        self.external_agent_info=external.and_then(|v|v.as_array().cloned()).unwrap_or_default();
        self.providers = parse_configured_providers(crate::chrome::settings::tab_ai::stored_provider_configs(config));
        self.harness_catalog.bind(harness_catalog::scope(self));
        if self.model_pref_scope=="catty" {
            let (provider,model)=model_prefs::effective_catty(&rt,&self.providers);
            self.selected_provider_id=provider.map(|p|p.id.clone());
            self.selected_model_id=model;
            self.thinking_level=config.extras.get("agentThinkingMap").cloned().or_else(||rt.local_ui("netcatty_ai_agent_thinking_map_v1"))
                .and_then(|map|map["catty"].as_str().map(str::to_owned)).unwrap_or_default();
            if !self.thinking_level.is_empty() {
                let clamped=self.active_provider().and_then(|p|p.reasoning_profile(&self.selected_model_id).visible(&self.thinking_level));
                if let Some(next)=clamped.filter(|v|*v!=self.thinking_level){self.select_thinking(next);}
            }
        } else {
            self.selected_provider_id=None;
            let external = self.external_agent_info.iter().find(|a|a["id"]==self.model_pref_scope && a["enabled"]!=false);
            let stored = model_prefs::stored_model(&rt,&self.model_pref_scope);
            (self.external_presets,self.selected_model_id)=external_models::resolve(external,&self.model_prefs,&stored,self.harness_catalog.rows());
            if let Some((rows, selected))=self.codex_model.models_for(&self.model_pref_scope, &stored) {
                self.external_presets=rows;
                self.selected_model_id=selected;
            }

        }
        self.invalidate_changed_reading();
    }

    pub(super) fn select_thinking(&mut self,value:&str){
        let result=self.settings_dir.as_ref().map(|dir|{
            let mut settings=SettingsRuntime::open_in_dir(dir.clone())?;
            let legacy=settings.local_ui::<serde_json::Value>("netcatty_ai_agent_thinking_map_v1").unwrap_or_default();
            settings.update_settings(|s|{
                let map=s.ai.extras.entry("agentThinkingMap".into()).or_insert(legacy);
                if !map.is_object(){*map=serde_json::json!({});}
                if value.is_empty(){map.as_object_mut().unwrap().remove("catty");}else{map["catty"]=serde_json::json!(value);}
            })
        }).transpose();
        if let Err(err)=result{self.panel_command_note=Some(err.to_string());return;}
        self.thinking_level=value.into();
    }
    pub(super) fn stop_active_stream(&mut self) {
        self.revoke_successful_summary();
        self.compacting = false;
        self.reply.stop();
    }

    pub(super) fn stop_and_save(&mut self, agent: AiAgentKind) {
        if self.is_streaming() {
            self.stop_active_stream();
            self.sync_active_session_snapshot(agent);
        }
    }

    pub(super) fn model_preference(&mut self,provider:&str,model:&str,pin:bool,custom:bool)->bool{
        let scope=self.visible_agent_id(AiAgentKind::Catty).to_owned();
        let mut settings=match self.settings_dir.as_ref().map(|dir|SettingsRuntime::open_in_dir(dir.clone())).transpose(){
            Ok(settings)=>settings,
            Err(err)=>{self.panel_command_note=Some(err.to_string());return false;}
        };
        let external = scope != "catty";
        if external && !provider.is_empty() { return false; }
        if external && !self.codex_model.permits(&scope, model){return false;}
        let preset = external.then(||self.external_presets.iter().find(|p|p.id==model)).flatten();
        let preferred = self.external_presets.iter().find_map(|p|p.level(&self.selected_model_id));
        let selection = preset.map_or_else(||model.to_owned(),|p|p.select(preferred));
        let custom = custom && preset.is_none();
        let window_size=(!external).then(||self.catalog.lock().window(model)).flatten();
        if let Err(err)=self.model_prefs.edit(settings.as_mut(),&scope,provider,model,pin,custom,&selection,window_size){
            self.panel_command_note=Some(err.to_string());
            return false;
        }
        self.settings_mtime=None;
        true
    }

    pub(super) fn select_provider_model(&mut self,provider_id:String,model_id:String){
        let model=model_id.trim();
        if model.is_empty()||!self.model_preference(&provider_id,model,false,provider_id.is_empty()){return;}
        self.selected_model_id=model.into();
        if !provider_id.is_empty(){self.selected_provider_id=Some(provider_id);}
        self.invalidate_changed_reading();
        self.close_popovers();
    }
    pub(super) fn show_blank_chat(&mut self, agent: AiAgentKind) {
        let id = self.visible_agent_id(agent).to_owned();
        self.selected_agent_id = Some(id);
        self.sync_active_session_snapshot(agent);
        self.open_blank_after_snapshot();
    }

    pub(super) fn open_blank_after_snapshot(&mut self) {
        self.leave_chat();

        self.active_session_id = None;global_manager::remember(self);
        self.reply.context_usage = None;
        self.panel_command_note = None;
        self.close_popovers();
    }

    pub(super) fn fallback_to_catty(&mut self, current: AiAgentKind) {
        self.show_blank_chat(current);
        self.selected_agent_id = Some("catty".into());
    }

    pub(super) fn select_session(&mut self, session_id: &str) {
        if self.active_session_id.as_deref() == Some(session_id) { return; }
        self.hydrate();
        if !self.load_session_body(session_id) { return; }
        if let Some(sess) = self.sessions.iter().find(|s| s.id == session_id).cloned() {
            self.leave_chat();
            self.reply = self.background_replies.remove(session_id).unwrap_or_else(|| ChatReply {
                messages: sess.open_messages(),
                ..Default::default()
            });
            self.active_session_id = Some(sess.id);global_manager::remember(self);
            self.panel_command_note = None;
        }
    }

}
