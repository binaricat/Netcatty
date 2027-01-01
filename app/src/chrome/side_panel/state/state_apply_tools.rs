use super::*;

impl SidePanelState {
    pub(super) fn apply_ai_and_system(&mut self, action: SidePanelAction) {
        match action {
            // Tool 6: AI / Catty Chat
            SidePanelAction::AiSelectAgent(agent) => {
                self.ai.agent = agent;
                self.ai.model_id = agent.default_model().to_string();
                self.ai.agent_menu_open = false;
                self.ai.status_notice = Some(format!(
                    "Switched to {} ({})",
                    agent.label(),
                    self.ai.model_id
                ));
            }
            SidePanelAction::AiSelectModel(model_id) => {
                self.ai.model_id = model_id.clone();
                self.ai.model_menu_open = false;
                self.ai.status_notice = Some(format!("Model: {model_id}"));
            }
            SidePanelAction::AiCycleModel => {
                let models = self.ai.agent.models();
                if !models.is_empty() {
                    let pos = models
                        .iter()
                        .position(|m| *m == self.ai.model_id.as_str())
                        .unwrap_or(0);
                    let next = models[(pos + 1) % models.len()];
                    self.ai.model_id = next.to_string();
                    self.ai.status_notice = Some(format!("Model: {next}"));
                }
            }
            SidePanelAction::AiSetThinkingLevel(level) => {
                self.ai.thinking_level = level;
                self.ai.thinking_menu_open = false;
            }
            SidePanelAction::AiSetPermissionMode(mode) => {
                self.ai.permission_mode = mode;
                self.ai.permission_menu_open = false;
                self.ai.status_notice = Some(format!(
                    "Permission mode: {} ({})",
                    mode.label(),
                    mode.subtitle()
                ));
            }
            SidePanelAction::AiToggleAgentMenu => {
                let next = !self.ai.agent_menu_open;
                self.ai.close_all_menus();
                self.ai.agent_menu_open = next;
            }
            SidePanelAction::AiToggleModelMenu => {
                let next = !self.ai.model_menu_open;
                self.ai.close_all_menus();
                self.ai.model_menu_open = next;
            }
            SidePanelAction::AiToggleThinkingMenu => {
                let next = !self.ai.thinking_menu_open;
                self.ai.close_all_menus();
                self.ai.thinking_menu_open = next;
            }
            SidePanelAction::AiTogglePermissionMenu => {
                let next = !self.ai.permission_menu_open;
                self.ai.close_all_menus();
                self.ai.permission_menu_open = next;
            }
            SidePanelAction::AiToggleAttachMenu => {
                let next = !self.ai.attach_menu_open;
                self.ai.close_all_menus();
                self.ai.attach_menu_open = next;
            }
            SidePanelAction::AiToggleMentionMenu => {
                let next = !self.ai.mention_menu_open;
                self.ai.close_all_menus();
                self.ai.mention_menu_open = next;
            }
            SidePanelAction::AiToggleSlashMenu => {
                let next = !self.ai.slash_menu_open;
                self.ai.close_all_menus();
                self.ai.slash_menu_open = next;
            }
            SidePanelAction::AiCloseAllMenus => {
                self.ai.close_all_menus();
            }
            SidePanelAction::AiToggleThinking(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    msg.thinking_expanded = !msg.thinking_expanded;
                }
            }
            SidePanelAction::AiToggleToolExpand(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    msg.tool_expanded = !msg.tool_expanded;
                }
            }
            SidePanelAction::AiToggleActivitiesExpand(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    msg.activities_expanded = !msg.activities_expanded;
                }
            }
            SidePanelAction::AiApproveToolCall(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    if let Some(tc) = msg.tool_call.as_mut() {
                        tc.status = AiToolApprovalStatus::Allowed;
                        msg.streaming = false;
                        msg.status_text = None;
                        self.ai.status_notice = Some(format!("Approved {}", tc.tool_name));
                    }
                }
            }
            SidePanelAction::AiAlwaysAllowToolCall(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    if let Some(tc) = msg.tool_call.as_mut() {
                        tc.status = AiToolApprovalStatus::Allowed;
                        msg.streaming = false;
                        msg.status_text = None;
                        self.ai.status_notice =
                            Some(format!("Always allowed {} for this session", tc.tool_name));
                    }
                }
            }
            SidePanelAction::AiDenyToolCall(msg_id) => {
                if let Some(msg) = self.ai.messages.iter_mut().find(|m| m.id == msg_id) {
                    if let Some(tc) = msg.tool_call.as_mut() {
                        tc.status = AiToolApprovalStatus::Denied;
                        msg.streaming = false;
                        msg.status_text = None;
                        self.ai.status_notice = Some(format!("Denied {}", tc.tool_name));
                    }
                }
            }
            SidePanelAction::AiStopStreaming => {
                for msg in &mut self.ai.messages {
                    msg.streaming = false;
                    msg.status_text = None;
                }
                self.ai.status_notice = Some("Stopped generation".to_string());
            }
            SidePanelAction::AiUndoLastTurn => {
                if let Some(last_user_pos) = self
                    .ai
                    .messages
                    .iter()
                    .rposition(|m| m.role == AiMessageRole::User)
                {
                    self.ai.messages.truncate(last_user_pos);
                    self.ai.status_notice = Some("Undid last turn".to_string());
                }
            }
            SidePanelAction::AiExportSession => {
                self.ai.status_notice = Some(format!(
                    "Exported {} messages as Markdown",
                    self.ai.messages.len()
                ));
            }
            SidePanelAction::AiForkFromMessage(msg_id) => {
                if let Some(pos) = self.ai.messages.iter().position(|m| m.id == msg_id) {
                    self.ai.messages.truncate(pos + 1);
                    let new_id = format!("sess-{}", self.ai.sessions.len() + 1);
                    self.ai.sessions.insert(
                        0,
                        AiSessionSummary {
                            id: new_id.clone(),
                            title: "Forked conversation".to_string(),
                            agent: self.ai.agent,
                            updated_at: "Just now".to_string(),
                            message_count: self.ai.messages.len(),
                        },
                    );
                    self.ai.active_session_id = new_id;
                    self.ai.status_notice = Some("Forked conversation from message".to_string());
                }
            }
            SidePanelAction::AiAddAttachment(label) => {
                if !label.trim().is_empty() && !self.ai.attachments.contains(&label) {
                    self.ai.attachments.push(label);
                }
                self.ai.close_all_menus();
            }
            SidePanelAction::AiRemoveAttachment(idx) => {
                if idx < self.ai.attachments.len() {
                    self.ai.attachments.remove(idx);
                }
            }
            SidePanelAction::AiHistoryFile{ .. } | SidePanelAction::AiManageChat(_)=>{},
            SidePanelAction::OpenVaultSection(_)
            | SidePanelAction::OpenVaultSnippet(_)
            | SidePanelAction::OpenVaultNote(_)
            | SidePanelAction::OpenVaultHost(_) => {}
            SidePanelAction::AiToggleHistoryDrawer => {
                self.ai.history_drawer_open = !self.ai.history_drawer_open;
                self.ai.history_scope_global = false;
                self.ai.close_all_menus();
            }
            SidePanelAction::AiSetHistoryScopeGlobal(is_global) => {
                self.ai.history_scope_global = is_global;
            }
            SidePanelAction::AiSetHistorySearch(query) => {
                self.ai.history_search_query = query;
            }
            SidePanelAction::AiSelectSession(session_id) => {
                if let Some(sess) = self.ai.sessions.iter().find(|s| s.id == session_id) {
                    self.ai.active_session_id = session_id;
                    self.ai.agent = sess.agent;
                    self.ai.model_id = sess.agent.default_model().to_string();
                    self.ai.history_drawer_open = false;
                    self.ai.status_notice = Some(format!("Loaded session: {}", sess.title));
                }
            }
            SidePanelAction::AiDeleteSession(session_id) => {
                self.ai.sessions.retain(|s| s.id != session_id);
                if self.ai.active_session_id == session_id {
                    self.ai.active_session_id = self
                        .ai
                        .sessions
                        .first()
                        .map(|s| s.id.clone())
                        .unwrap_or_default();
                    self.ai.messages.clear();
                }
            }
            SidePanelAction::AiRenameSession { session_id, title } => {
                let trimmed = title.trim();
                if !trimmed.is_empty() {
                    if let Some(sess) = self.ai.sessions.iter_mut().find(|s| s.id == session_id) {
                        sess.title = trimmed.to_string();
                    }
                }
            }
            SidePanelAction::AiNewSession => {
                let new_id = format!("sess-{}", self.ai.sessions.len() + 1);
                self.ai.sessions.insert(
                    0,
                    AiSessionSummary {
                        id: new_id.clone(),
                        title: "New terminal chat".to_string(),
                        agent: self.ai.agent,
                        updated_at: "Just now".to_string(),
                        message_count: 0,
                    },
                );
                self.ai.active_session_id = new_id;
                self.ai.messages.clear();
                self.ai.history_drawer_open = false;
                self.ai.close_all_menus();
                self.ai.status_notice = Some("Started fresh AI session".to_string());
            }
            SidePanelAction::AiSelectProviderModel {
                provider_id,
                model_id,
            } => {
                self.ai.active_provider_id = Some(provider_id);
                self.ai.model_id = model_id.clone();
                self.ai.model_menu_open = false;
                self.ai.model_picker_view_providers = false;
                self.ai.status_notice = Some(format!("Model: {model_id}"));
            }
            SidePanelAction::AiToggleModelPickerProvidersView => {
                self.ai.model_picker_view_providers = !self.ai.model_picker_view_providers;
            }
            SidePanelAction::AiOpenSettings => {
                self.ai.close_all_menus();
            }
            SidePanelAction::AiCompactContext => {
                self.ai.close_all_menus();
                self.ai.status_notice = Some("Compacting conversation context...".to_string());
            }
            SidePanelAction::AiRenameActiveChat(title) => {
                let trimmed = title.trim();
                if !trimmed.is_empty() {
                    let active_id = self.ai.active_session_id.clone();
                    if let Some(sess) = self.ai.sessions.iter_mut().find(|s| s.id == active_id) {
                        sess.title = trimmed.to_string();
                    }
                }
            }
            SidePanelAction::AiSendPromptChip(prompt) => {
                let trimmed = prompt.trim();
                if trimmed.is_empty() {
                    return;
                }
                let prompt = trimmed.to_string();
                if self.ai.active_session_id.is_empty()
                    || !self
                        .ai
                        .sessions
                        .iter()
                        .any(|s| s.id == self.ai.active_session_id)
                {
                    let new_id = format!("sess-{}", self.ai.sessions.len() + 1);
                    let title: String = prompt.chars().take(48).collect();
                    self.ai.sessions.insert(
                        0,
                        AiSessionSummary {
                            id: new_id.clone(),
                            title,
                            agent: self.ai.agent,
                            updated_at: "Just now".to_string(),
                            message_count: 0,
                        },
                    );
                    self.ai.active_session_id = new_id;
                }
                let user_id = format!("ai-msg-{}", self.ai.next_msg_seq);
                self.ai.next_msg_seq += 1;
                let assistant_id = format!("ai-msg-{}", self.ai.next_msg_seq);
                self.ai.next_msg_seq += 1;
                self.ai.messages.push(AiChatMessage {
                    id: user_id,
                    role: AiMessageRole::User,
                    content: prompt,
                    thinking: None,
                    thinking_elapsed_secs: None,
                    thinking_expanded: false,
                    streaming: false,
                    status_text: None,
                    error_message: None,
                    tool_call: None,
                    tool_expanded: false,
                    activities: Vec::new(),
                    activities_expanded: false,
                    token_usage: None,
                });
                let has_provider = self.ai.has_configured_provider();
                self.ai.messages.push(AiChatMessage {
                    id: assistant_id,
                    role: AiMessageRole::Assistant,
                    content: if has_provider {
                        String::new()
                    } else {
                        "No AI provider is configured. Go to **Settings \u{2192} AI \u{2192} Providers** to add and enable a provider.".to_string()
                    },
                    thinking: None,
                    thinking_elapsed_secs: None,
                    thinking_expanded: false,
                    streaming: has_provider,
                    status_text: has_provider.then(|| "Thinking...".to_string()),
                    error_message: None,
                    tool_call: None,
                    tool_expanded: false,
                    activities: Vec::new(),
                    activities_expanded: false,
                    token_usage: None,
                });
                if let Some(sess) = self
                    .ai
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == self.ai.active_session_id)
                {
                    sess.message_count = self.ai.messages.len();
                    sess.updated_at = "Just now".to_string();
                }
                self.ai.attachments.clear();
                self.ai.close_all_menus();
                self.ai.status_notice = None;
            }

            // Tool 7: System Manager
            SidePanelAction::SystemCustomizeTabs(menu) => {
                self.system.tab_overflow_open = false;
                self.system.tab_customize = menu;
            }
            SidePanelAction::SystemSetTabLayout(raw) => {
                self.system.tab_layout = raw;
                self.system.tab_customize = None;
                self.system.tab_overflow_open = false;
                self.reconcile_system_tab();
            }
            SidePanelAction::SystemSelectTab(tab) => {
                self.system.tab_customize = None;
                self.system.tab_awaiting_capability = None;
                if self.system.active_tab != tab {
                    self.system.list_refreshing = false;
                    if self.system.active_tab == SystemManagerTab::Processes {
                        self.system.process_action_error = self.system.action_error.take();
                    }
                    self.system.action_error = None;
                    if tab == SystemManagerTab::Processes {
                        self.system.action_error = self.system.process_action_error.take();
                    }
                    match self.system.active_tab {
                        SystemManagerTab::Processes => self.system.processes_error = None,
                        SystemManagerTab::Ports => {
                            self.system.ports_error = None;
                            self.system.forward_editor = None;
                        }
                        SystemManagerTab::Services => self.system.services_error = None,
                        _ => {}
                    }
                }
                self.system.active_tab = tab;
                self.system.tab_overflow_open = false;
            }
            SidePanelAction::SystemToggleTabOverflow => {
                self.system.tab_overflow_open = !self.system.tab_overflow_open;
            }
            SidePanelAction::SystemCloseTabOverflow => {
                self.system.tab_overflow_open = false;
            }
            SidePanelAction::SystemSetFilter(query) => {
                self.system.filter_query = query;
            }
            SidePanelAction::SystemSetProcessFilter(filter) => {
                self.system.process_filter = filter;
            }
            SidePanelAction::SystemSetProcessSort(field) => {
                if self.system.process_sort == field {
                    self.system.process_sort_asc = !self.system.process_sort_asc;
                } else {
                    self.system.process_sort = field;
                    self.system.process_sort_asc = matches!(field, ProcessSortField::Command | ProcessSortField::User);
                }
            }
            SidePanelAction::SystemSelectProcess(pid) => {
                self.system.selected_pid = if self.system.selected_pid == Some(pid) {
                    None
                } else {
                    Some(pid)
                };
            }
            SidePanelAction::SystemSignalProcess { pid, signal } => {
                // Always confirm before signalling a live process (`ProcessManagerTab.tsx:392-395`).
                self.system.confirm_action = Some(SystemConfirmAction::SignalProcess { pid, signal });
            }
            SidePanelAction::SystemSetPortsFilter(filter) => {
                self.system.ports_filter = filter;
            }
            SidePanelAction::SystemSetServicesFilter(filter) => {
                self.system.services_filter = filter;
            }
            SidePanelAction::SystemToggleExpandTmux(name) => {
                if !self.system.expanded_tmux.remove(&name) {
                    self.system.expanded_tmux.insert(name);
                }
            }
            SidePanelAction::SystemCreateTmuxSession(_) | SidePanelAction::SystemTmuxPrompt(_) |
            SidePanelAction::SystemTmuxSnippetMode(_) | SidePanelAction::SystemTmuxSelectSnippet(_) | SidePanelAction::SystemTmuxSubmit | SidePanelAction::SystemTmuxCancel |
            SidePanelAction::SystemAttachTmux(_) | SidePanelAction::SystemAttachTmuxWindow(..) | SidePanelAction::SystemKillTmux(_) => {}
            SidePanelAction::SystemSetDockerSubTab(sub) => {
                self.system.docker_sub_tab = sub;
            }
            SidePanelAction::SystemSetDockerFilter(filter) => {
                self.system.docker_filter = filter;
            }
            SidePanelAction::SystemSetDockerRuntime(rt) => {
                if self.system.docker_runtime == rt {
                    return;
                }
                self.system.docker_runtime = rt;
                self.system.clear_container_data();
                self.system.kube_contexts.clear();
                self.system.kube_namespaces.clear();
            }
            SidePanelAction::SystemToggleExpandContainer(id) => {
                self.system.expanded_container_id =
                    if self.system.expanded_container_id.as_deref() == Some(id.as_str()) {
                        None
                    } else {
                        Some(id)
                    };
            }
            SidePanelAction::SystemSelectImage(key) => {
                self.system.selected_image = (self.system.selected_image.as_ref() != Some(&key)).then_some(key);
                self.system.image_raw = false;
            }
            SidePanelAction::SystemImageRaw(_) => self.system.image_raw = !self.system.image_raw,
            SidePanelAction::SystemTagImage(key) => self.system.image_tag_target = Some(key),
            SidePanelAction::SystemTagCancel => self.system.image_tag_target = None,
            SidePanelAction::SystemTagSubmit(_) | SidePanelAction::SystemDockerAuthorize(..) => {}
            SidePanelAction::SystemRemoveDockerImage(id) => {
                // Confirm removal before calling backend (`DockerImagesPanel.tsx:225-228`).
                if let Some(img) = self.system.docker_images.iter().find(|img| img.id == id) {
                    let label = img.display_name();
                    self.system.confirm_action = Some(SystemConfirmAction::DockerRemoveImage {
                        image_id: img.id.clone(),
                        repository: img.repository.clone(),
                        tag: img.tag.clone(),
                        label,
                    });
                }
            }
            SidePanelAction::SystemRefresh => {
                if !self.system.active_tab.is_system_list() {
                    self.system.action_error = None;
                }
            }
            SidePanelAction::SystemKillProcess(pid) => {
                // Route through explicit confirmation for SIGKILL (`ProcessManagerTab.tsx:143-149`).
                self.system.action_error = None;
                self.system.confirm_action = Some(SystemConfirmAction::SignalProcess {
                    pid,
                    signal: "KILL",
                });
            }
            SidePanelAction::SystemToggleDockerContainer(_)
            | SidePanelAction::SystemRestartDockerContainer(_)
            | SidePanelAction::SystemDockerAction { .. }
            | SidePanelAction::SystemOpenContainerShell(_)
            | SidePanelAction::SystemOpenContainerLogs(_)
            | SidePanelAction::SystemRetryFullRefresh(_)
            | SidePanelAction::SystemForwardSubmit(_)
            | SidePanelAction::SystemForwardEdited(_)
            | SidePanelAction::SystemForwardCancel(_)
            | SidePanelAction::SystemForwardListener { .. } => {}
            SidePanelAction::SystemTogglePortForward(port) => {
                if let Some(row) = self
                    .system
                    .listening_ports
                    .iter_mut()
                    .find(|p| p.port == port)
                {
                    row.forwarded = !row.forwarded;
                }
            }
            SidePanelAction::SystemToggleService(unit) => {
                if let Some(svc) = self.system.services.iter().find(|s| s.unit == unit) {
                    let action = if svc.active_state == "active" || svc.active {
                        netcatty_transport::types::SystemdAction::Stop
                    } else {
                        netcatty_transport::types::SystemdAction::Start
                    };
                    self.system.confirm_action = Some(SystemConfirmAction::ServiceAction {
                        unit: svc.unit.clone(),
                        scope: svc.scope,
                        action,
                    });
                }
            }
            SidePanelAction::SystemRestartService(unit) => {
                if let Some(svc) = self.system.services.iter().find(|s| s.unit == unit) {
                    self.system.confirm_action = Some(SystemConfirmAction::ServiceAction {
                        unit: svc.unit.clone(),
                        scope: svc.scope,
                        action: netcatty_transport::types::SystemdAction::Restart,
                    });
                }
            }
            SidePanelAction::SystemRestartKubePod(name)
            | SidePanelAction::SystemDeleteKubePod(name) => {
                // Confirm destructive `kubectl delete pod` (`KubernetesPodsPanel.tsx:311-330`).
                self.system.confirm_action = Some(SystemConfirmAction::KubeDeletePod {
                    pod_name: name,
                });
            }
            SidePanelAction::SystemRequestConfirm(confirm) => {
                if !self.system.active_tab.is_system_list() {
                    self.system.action_error = None;
                }
                self.system.confirm_action = Some(confirm);
            }
            SidePanelAction::SystemConfirmCancel => {
                if !self.system.confirm_busy {
                    self.system.confirm_action = None;
                }
            }
            SidePanelAction::SystemConfirmSubmit => {}
            SidePanelAction::SystemOpenRenicePrompt(pid) => {
                self.system.renice_pid = Some(pid);
            }
            SidePanelAction::SystemReniceCancel => {
                if !self.system.renice_busy {
                    self.system.renice_pid = None;
                }
            }
            SidePanelAction::SystemReniceSubmit => {}
            SidePanelAction::SystemSelectKubeContext(ctx) => {
                self.system.kube_container_picker = None;
                self.system.confirm_action = None;
                self.system.kube_context = Some(ctx);
                self.system.kube_namespaces.clear();
                self.system.kube_namespace = None;
                self.system.kube_pods.clear();
                self.system.kube_scope_error = None;
                self.system.kube_error = None;
            }
            SidePanelAction::SystemSelectKubeNamespace(ns) => {
                self.system.kube_container_picker = None;
                self.system.confirm_action = None;
                self.system.kube_namespace = Some(ns);
                self.system.kube_pods.clear();
                self.system.kube_error = None;
            }
            SidePanelAction::SystemKubePodCommand { .. } => {}
            SidePanelAction::SystemKubeContainerPickerCancel => {
                self.system.kube_container_picker = None;
            }

            // Tool 8: Notes
            SidePanelAction::NotesSelect(note_id) => {
                if self.notes.notes.iter().any(|n| n.id == note_id) {
                    self.notes.selected_note_id = note_id;
                    self.notes.status_notice = None;
                }
            }
            SidePanelAction::NotesToggleEditMode => {
                self.notes.edit_mode = !self.notes.edit_mode;
            }
            SidePanelAction::NotesDraftChanged { .. }
            | SidePanelAction::NotesFlushDraft
            | SidePanelAction::NotesCreate => {}
            SidePanelAction::NotesUpdateContent { note_id, content } => {
                if let Some(note) = self.notes.notes.iter_mut().find(|n| n.id == note_id) {
                    if note.content != content {
                        note.content = content;
                        note.updated_at = "Just now".to_string();
                    }
                }
            }
            SidePanelAction::NotesQuickInsert(snippet) => {
                if let Some(note) = self
                    .notes
                    .notes
                    .iter_mut()
                    .find(|n| n.id == self.notes.selected_note_id)
                {
                    note.content.push_str(snippet);
                    note.updated_at = "Just now".to_string();
                    self.notes.status_notice = Some("Inserted template snippet".to_string());
                }
            }
                    _ => {}
        }
    }
}
