use super::*;

impl NetcattyShell {
    /// Update `system.session_state` and host hints from the active work tab / focused terminal.
    pub(in crate::shell) fn sync_system_session_guard(&mut self, cx: &App) {
        self.side_panel_state.system.workspace_host = None;
        self.side_panel_state.system.overview_has_session = false;
        self.side_panel_state.system.local_session = false;
        self.side_panel_state.system.ssh_session = false;
        self.side_panel_state.system.can_forward_ports = false;
        let Some(tab) = self.active_work_tab() else {
            self.side_panel_state.system.session_state = SystemSessionState::NoSession;
            return;
        };
        if matches!(
            tab.kind,
            crate::model::WorkTabKind::Rdp
                | crate::model::WorkTabKind::Vnc
                | crate::model::WorkTabKind::Log
        ) {
            self.side_panel_state.system.session_state = SystemSessionState::Unsupported;
            return;
        }
        let tab_distro = tab.distro.clone();
        let tab_host_id = tab.host_id.clone();
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            self.side_panel_state.system.session_state = SystemSessionState::NoSession;
            return;
        };
        let Some(session) = self.workspace_controller.sessions.get_session(&sid) else {
            self.side_panel_state.system.session_state = SystemSessionState::NoSession;
            return;
        };
        self.side_panel_state.system.overview_has_session = true;
        self.side_panel_state.system.ssh_session = matches!(
            self.workspace_controller.sessions.session_launch_spec(&sid), Some(TerminalLaunchSpec::Ssh(_))
        );
        let workspace = self.is_workspace_add_target(&self.active_tab_id, cx);
        let (status, proto, host_id, focused_distro) = {
            let s = session.read(cx);
            (
                s.status,
                s.protocol.to_ascii_lowercase(),
                s.host_id.clone().or(tab_host_id.filter(|_| !workspace)),
                s.manual_distro.clone().or_else(|| s.distro.clone()),
            )
        };
        if workspace {
            self.side_panel_state.system.host_device_type = None;
            self.side_panel_state.system.host_os = None;
            self.side_panel_state.system.host_distro = focused_distro.clone();
        } else {
            self.side_panel_state.system.host_distro = tab_distro;
        }
        let host = host_id.as_deref()
            .and_then(|id| self.vault_runtime.as_ref().and_then(|v| v.find_domain_host(id)));
        if workspace {
            // A local, temporary or deleted host still has a live session. Do not
            // borrow another pane's host just because it owns the workspace tab.
            let live = session.read(cx);
            let launch = self.workspace_controller.sessions.session_launch_spec(&sid);
            let fallback = live.network_target.is_none()
                .then(|| launch.and_then(TerminalLaunchSpec::network_target)).flatten();
            let target = live.network_target.as_ref().or(fallback.as_ref());
            let hostname = host.map(|h| h.hostname.as_str())
                .or_else(|| target.map(|t| t.hostname.as_str()))
                .or_else(|| launch.and_then(|spec| spec.host_and_user().0))
                .filter(|name| !name.is_empty()).unwrap_or("localhost");
            let user = host.map(|h| h.username.as_str()).filter(|user| !user.is_empty())
                .or_else(|| target.map(|t| t.username.as_str()).filter(|user| !user.is_empty()))
                .unwrap_or(if host.is_some() || proto == "serial" { "root" } else { "local" });
            let port = target.and_then(|t| t.port).or_else(|| host.and_then(|h| h.port))
                .filter(|port| *port != 0).unwrap_or(22);
            let avatar = host.and_then(crate::shell::host_avatar_override)
                .or(live.avatar_override).unwrap_or_default();
            self.side_panel_state.system.workspace_host =
                Some(crate::chrome::side_panel::state::SystemWorkspaceHost {
                    label: host.map(|h| h.label.as_str()).unwrap_or(&live.label).to_owned(),
                    username: user.to_owned(),
                    hostname: hostname.to_owned(),
                    port,
                    distro: focused_distro.or_else(|| host.and_then(|h| h.distro.clone())),
                    protocol: proto.clone(),
                    custom_icon: avatar.custom_icon,
                    custom_color_hex: avatar.custom_color_hex,
                });
        }
        if let Some(host) = host {
            self.side_panel_state.system.can_forward_ports =
                crate::chrome::side_panel::system_manager::port_forward_quick::can_quick_forward_session(
                    None,
                    Some(&proto),
                    Some(&host.hostname),
                    status == netcatty_terminal::SessionStatus::Connected,
                );
            self.side_panel_state.system.host_device_type = host.device_type.clone();
            self.side_panel_state.system.host_os = (!host.os.is_empty()).then(|| host.os.clone());
            if self.side_panel_state.system.host_distro.is_none() {
                self.side_panel_state.system.host_distro = host.distro.clone();
            }
        }
        if matches!(proto.as_str(), "telnet" | "serial" | "rdp" | "vnc") {
            self.side_panel_state.system.session_state = SystemSessionState::Unsupported;
            return;
        }
        if proto == "local" {
            let state = &mut self.side_panel_state.system;
            state.local_session = true;
            state.can_forward_ports = false;
            state.host_device_type = None;
            state.host_os = Some(std::env::consts::OS.into());
            state.host_distro = None;
        }
        self.side_panel_state.system.session_state = match status {
            netcatty_terminal::SessionStatus::Connected => SystemSessionState::Connected,
            netcatty_terminal::SessionStatus::Connecting
            | netcatty_terminal::SessionStatus::Reconnecting => SystemSessionState::Connecting,
            netcatty_terminal::SessionStatus::Disconnected
            | netcatty_terminal::SessionStatus::Error => SystemSessionState::NoSession,
        };
    }

    /// Open a standalone interactive popup terminal window running `command` on the active session
    /// (`openInteractiveTerminal.ts`).
    pub(in crate::shell) fn open_system_interactive_terminal(
        &mut self,
        title_suffix: &str,
        command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(attempt) = self.system_attempt(cx) else {
            return;
        };
        if self.side_panel_state.system.source_attempt != Some(attempt) {
            return;
        }
        let label = self
            .active_work_tab()
            .map(|t| t.title.to_string())
            .unwrap_or_default();
        let title = if label.is_empty() {
            title_suffix.to_string()
        } else {
            format!("{label} · {title_suffix}")
        };
        let id = format!("sys-popup-{}", uuid::Uuid::new_v4());
        let Ok(view) = self
            .workspace_controller
            .spawn_tmux_popup(&source, &id, &title, command, cx)
            .map_err(|err| {
                self.side_panel_state.system.action_error = Some(err.clone());
                toast_error(err, Some(title.clone()));
            })
        else {
            cx.notify();
            return;
        };
        let source_bounds = window.bounds();
        let display = window.display(cx);
        let work_area = display
            .as_ref()
            .map(|d| d.visible_bounds())
            .unwrap_or(source_bounds);
        let avoid = self
            .side_panel_state
            .system
            .panel_bounds
            .get()
            .map(|local| Bounds::new(local.origin + source_bounds.origin, local.size));
        let frame = super::super::system_tmux::popup_frame_for_system_panel(source_bounds, work_area, avoid);
        let display_id = display.map(|d| d.id());
        let owner = cx.entity();
        cx.defer(move |cx| {
            let options = WindowOptions {
                #[cfg(target_os = "linux")]
                app_id: Some("netcatty".into()),
                window_bounds: Some(WindowBounds::Windowed(frame)),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some(title.clone().into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let created = gpui_kit::open_window(options, cx, |window, cx| {
                view.read(cx).focus_handle.clone().focus(window, cx);
                let weak = owner.downgrade();
                let closed = id.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.workspace_controller.sessions.close_session(&closed);
                        if s.system_attempt(cx) == Some(attempt) {
                            s.trigger_live_system_manager_refresh(cx);
                        }
                    });
                    true
                });
                cx.new(|cx| SystemCommandPopup {
                    lock: SecondaryWindowLock::new(
                        owner.clone(),
                        owner.read(cx).lock_screen_snapshot(cx),
                        window,
                        cx,
                    ),
                    terminal: view,
                    title: title.clone(),
                })
            });
            if let Err(err) = created {
                owner.update(cx, |s, cx| {
                    s.workspace_controller.sessions.close_session(&id);
                    let msg = err.to_string();
                    s.side_panel_state.system.action_error = Some(msg.clone());
                    toast_error(msg, Some(title));
                    cx.notify();
                });
            }
        });
    }

    pub(in crate::shell) fn process_action_allowed(&self, source: Option<uuid::Uuid>, action: &SidePanelAction, cx: &App) -> bool {
        let system = &self.side_panel_state.system;
        let pid = match action {
            SidePanelAction::SystemSelectProcess(pid)
            | SidePanelAction::SystemOpenRenicePrompt(pid)
            | SidePanelAction::SystemSignalProcess { pid, .. } => *pid,
            SidePanelAction::SystemConfirmSubmit => match &system.confirm_action {
                Some(SystemConfirmAction::SignalProcess { pid, .. }) => *pid,
                _ => return false,
            },
            SidePanelAction::SystemReniceSubmit => match system.renice_pid {
                Some(pid) => pid,
                None => return false,
            },
            _ => return true,
        };
        source.is_some()
            && source == system.source_attempt
            && source == self.system_attempt(cx)
            && system.active_tab == SystemManagerTab::Processes
            && system.processes.iter().any(|row| row.pid == pid)
    }

    /// Dispatch System Manager actions for Processes, Services, Containers/Images, and Kubernetes.
    /// Returns `true` if handled completely (caller should not fall through).
    pub(in crate::shell) fn handle_system_manager_action(
        &mut self,
        action: &SidePanelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            SidePanelAction::SystemForwardListener { attempt, row, stop } => {
                self.select_system_port(*attempt, row, stop.as_deref(), cx);
                true
            }
            SidePanelAction::SystemForwardSubmit(id) => {
                self.submit_system_port(*id, cx);
                true
            }
            SidePanelAction::SystemForwardEdited(id) => {
                if let Some(editor) = self.side_panel_state.system.forward_editor.as_mut().filter(|e| e.id == *id) {
                    editor.validation = None;
                    cx.notify();
                }
                true
            }
            SidePanelAction::SystemForwardCancel(id) => {
                let editor = &mut self.side_panel_state.system.forward_editor;
                if editor.as_ref().is_some_and(|e| e.id == *id && !e.busy) {
                    *editor = None;
                    cx.notify();
                }
                true
            }
            SidePanelAction::SystemSetTabLayout(raw) => {
                if let Some(settings) = self.settings_runtime.as_mut() {
                    if let Err(err) = settings.update_local_ui(
                        crate::chrome::side_panel::system_manager::tab_layout::KEY,
                        |layout: &mut serde_json::Value| *layout = raw.clone(),
                    ) {
                        crate::chrome::overlays::toast_error(err.to_string(), None);
                        return true;
                    }
                }
                let previous = self.side_panel_state.system.active_tab;
                self.side_panel_state.apply(action.clone());
                if previous != self.side_panel_state.system.active_tab {
                    self.sync_system_source(cx);
                }
                cx.notify();
                true
            }
            SidePanelAction::SystemCustomizeTabs(_) => {
                self.side_panel_state.apply(action.clone());
                cx.notify();
                true
            }
            SidePanelAction::SystemSelectTab(_)
            | SidePanelAction::SystemSetDockerSubTab(_) => {
                self.side_panel_state.apply(action.clone());
                self.sync_system_source(cx);
                cx.notify();
                true
            }
            SidePanelAction::SystemRetryFullRefresh(request) => {
                let system = &self.side_panel_state.system;
                if system.refresh_request == Some(*request)
                    && system.loaded && system.error.is_some()
                    && !system.loading && !system.list_refreshing
                    && system.source_attempt == self.system_attempt(cx)
                {
                    self.trigger_live_system_manager_refresh(cx);
                }
                true
            }
            SidePanelAction::SystemDockerAuthorize(attempt, input) => {
                use crate::chrome::side_panel::system_manager::polling::SystemPollGlobal;
                use netcatty_transport::system_manager::{DefaultSystemManagerService, SessionExecMeta};
                let state = &self.side_panel_state.system;
                if self.app_locked || self.system_attempt(cx) != Some(*attempt)
                    || state.source_attempt != Some(*attempt) || state.active_tab != SystemManagerTab::Docker
                    || state.docker_runtime.to_container_runtime() != Some(ContainerRuntime::Docker)
                {
                    return true;
                }
                let Some(sid) = self.workspace_controller.focused_session_id(&self.active_tab_id, cx) else { return true };
                let sessions = &self.workspace_controller.sessions;
                if !matches!(sessions.session_launch_spec(&sid), Some(TerminalLaunchSpec::Ssh(_))) {
                    return true;
                }
                let Some(transport) = sessions.get_transport(&sid) else { return true };
                let password = input.read(cx).value().to_string();
                if password.is_empty() || password.contains(['\r', '\n']) {
                    return true;
                }
                let reader = std::sync::Arc::new(DefaultSystemManagerService::new());
                reader.register_session_with_meta(transport, SessionExecMeta {
                    system_manager_sudo_password: Some(password),
                    ..Default::default()
                });
                cx.default_global::<SystemPollGlobal>().docker_reads = Some((*attempt, reader));
                self.force_refresh_active_system_tab(cx);
                cx.notify();
                true
            }
            SidePanelAction::SystemRefresh => {
                if self.side_panel_state.system.active_tab.has_list_refresh()
                    && self.side_panel_state.system.list_refreshing
                {
                    return true;
                }
                self.side_panel_state.apply(action.clone());
                self.force_refresh_active_system_tab(cx);
                cx.notify();
                true
            }
            SidePanelAction::SystemSelectImage(key) => {
                self.side_panel_state.apply(action.clone());
                if self.side_panel_state.system.selected_image.is_some() {
                    self.load_image_details(key.clone(), cx);
                }
                cx.notify();
                true
            }
            SidePanelAction::SystemTagImage(_) => {
                crate::ui_bridge::UiInputRegistry::remove_prefix(self.input_owner, "sp.system.container.tag.", cx);
                self.side_panel_state.apply(action.clone());
                cx.notify();
                true
            }
            SidePanelAction::SystemTagSubmit(key) => {
                use crate::ui_bridge::UiInputRegistry;
                let repo = UiInputRegistry::value(self.input_owner, "sp.system.container.tag.repo", cx);
                let tag = UiInputRegistry::value(self.input_owner, "sp.system.container.tag.name", cx);
                if !repo.trim().is_empty() && !tag.trim().is_empty() {
                    self.run_image_action(ContainerImageAction::Tag {
                        image_id: super::super::system_containers::image_target_id(&key.0),
                        repository: repo.trim().to_owned(),
                        tag: Some(tag.trim().to_owned()),
                    }, cx);
                }
                true
            }
            SidePanelAction::SystemTagCancel | SidePanelAction::SystemImageRaw(_) => {
                self.side_panel_state.apply(action.clone());
                cx.notify();
                true
            }
            SidePanelAction::SystemSignalProcess { .. }
            | SidePanelAction::SystemKillProcess(_)
            | SidePanelAction::SystemToggleService(_)
            | SidePanelAction::SystemRestartService(_)
            | SidePanelAction::SystemRemoveDockerImage(_)
            | SidePanelAction::SystemRestartKubePod(_)
            | SidePanelAction::SystemDeleteKubePod(_)
            | SidePanelAction::SystemRequestConfirm(_)
            | SidePanelAction::SystemConfirmCancel
            | SidePanelAction::SystemOpenRenicePrompt(_)
            | SidePanelAction::SystemReniceCancel
            | SidePanelAction::SystemKubeContainerPickerCancel => {
                self.side_panel_state.apply(action.clone());
                cx.notify();
                true
            }
            SidePanelAction::SystemConfirmSubmit => {
                self.submit_system_confirm(cx);
                true
            }
            SidePanelAction::SystemReniceSubmit => {
                self.submit_system_renice(cx);
                true
            }
            SidePanelAction::SystemToggleDockerContainer(id) => {
                let op = self
                    .side_panel_state
                    .system
                    .docker_containers
                    .iter()
                    .find(|c| c.id == *id)
                    .map(|c| {
                        if c.paused {
                            SystemDockerContainerOp::Unpause
                        } else if c.running {
                            SystemDockerContainerOp::Stop
                        } else {
                            SystemDockerContainerOp::Start
                        }
                    })
                    .unwrap_or(SystemDockerContainerOp::Start);
                self.dispatch_docker_container_op(id.clone(), op, cx);
                true
            }
            SidePanelAction::SystemRestartDockerContainer(id) => {
                self.dispatch_docker_container_op(id.clone(), SystemDockerContainerOp::Restart, cx);
                true
            }
            SidePanelAction::SystemDockerAction {
                container_id,
                action: op,
            } => {
                if matches!(op, SystemDockerContainerOp::Kill | SystemDockerContainerOp::Remove) {
                    let container_name = self
                        .side_panel_state
                        .system
                        .docker_containers
                        .iter()
                        .find(|c| c.id == *container_id || c.id.starts_with(container_id))
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| container_id.clone());
                    self.side_panel_state.system.confirm_action =
                        Some(SystemConfirmAction::DockerContainer {
                            container_id: container_id.clone(),
                            container_name,
                            action: *op,
                        });
                    cx.notify();
                } else {
                    self.dispatch_docker_container_op(container_id.clone(), *op, cx);
                }
                true
            }
            SidePanelAction::SystemToggleExpandContainer(id) => {
                let id = id.clone();
                self.side_panel_state.apply(action.clone());
                if self.side_panel_state.system.expanded_container_id.as_deref() == Some(id.as_str())
                {
                    self.load_container_details(&id, cx);
                }
                self.sync_system_source(cx);
                cx.notify();
                true
            }
            SidePanelAction::SystemOpenContainerShell(id) => {
                let rt = self
                    .side_panel_state
                    .system
                    .docker_runtime
                    .to_container_runtime()
                    .unwrap_or(ContainerRuntime::Docker);
                let short_id: String = id.chars().take(12).collect();
                let cname = self
                    .side_panel_state
                    .system
                    .docker_containers
                    .iter()
                    .find(|c| c.id == *id || c.id.starts_with(&short_id))
                    .map(|c| {
                        if c.name.is_empty() {
                            short_id.clone()
                        } else {
                            c.name.clone()
                        }
                    })
                    .unwrap_or_else(|| short_id.clone());
                let cmd = build_container_exec_shell_command(rt, &short_id, PopupShell::Posix);
                self.open_system_interactive_terminal(&format!("docker: {cname}"), cmd, window, cx);
                true
            }
            SidePanelAction::SystemOpenContainerLogs(id) => {
                let rt = self
                    .side_panel_state
                    .system
                    .docker_runtime
                    .to_container_runtime()
                    .unwrap_or(ContainerRuntime::Docker);
                let short_id: String = id.chars().take(12).collect();
                let cname = self
                    .side_panel_state
                    .system
                    .docker_containers
                    .iter()
                    .find(|c| c.id == *id || c.id.starts_with(&short_id))
                    .map(|c| {
                        if c.name.is_empty() {
                            short_id.clone()
                        } else {
                            c.name.clone()
                        }
                    })
                    .unwrap_or_else(|| short_id.clone());
                let cmd = build_container_logs_command(rt, &short_id, PopupShell::Posix);
                self.open_system_interactive_terminal(&format!("logs: {cname}"), cmd, window, cx);
                true
            }
            SidePanelAction::SystemSetDockerRuntime(_)
            | SidePanelAction::SystemSelectKubeContext(_)
            | SidePanelAction::SystemSelectKubeNamespace(_) => {
                let state = &self.side_panel_state.system;
                let valid = match action {
                    SidePanelAction::SystemSetDockerRuntime(rt) => state.detected_container_sources.contains(rt),
                    SidePanelAction::SystemSelectKubeContext(name) => state.kube_contexts.contains(name),
                    SidePanelAction::SystemSelectKubeNamespace(name) => state.kube_namespaces.contains(name),
                    _ => false,
                };
                if !valid {
                    return true;
                }
                self.side_panel_state.apply(action.clone());
                self.remember_container_selection(true, cx);
                self.sync_system_source(cx);
                cx.notify();
                true
            }
            SidePanelAction::SystemKubePodCommand {
                pod_name,
                action: op,
                container,
            } => {
                self.run_kube_pod_command(pod_name, *op, container.as_deref(), window, cx);
                true
            }
            SidePanelAction::NotesSelect(note_id) => {
                self.sync_side_panel_notes_from_vault();
                self.side_panel_state.notes.selected_note_id = note_id.clone();
                self.vault_subpages.notes.selected_note_id = note_id.clone();
                cx.notify();
                true
            }
            SidePanelAction::NotesToggleEditMode => {
                self.leave_sidebar_note_editor(window, cx);
                self.side_panel_state.apply(action.clone());
                cx.notify();
                true
            }
            SidePanelAction::NotesCreate => {
                self.handle_sidebar_notes_action(crate::chrome::vault::notes::NotesAction::CreateNote, window, cx);
                true
            }
            SidePanelAction::NotesFlushDraft => {
                self.flush_sidebar_note_draft(cx);
                true
            }
            SidePanelAction::NotesDraftChanged { note_id, content } => {
                let notes = &mut self.side_panel_state.notes;
                notes.draft_revision = notes.draft_revision.wrapping_add(1);
                let revision = notes.draft_revision;
                notes.drafts.insert(note_id.clone(), (revision, content.clone()));
                let note_id = note_id.clone();
                cx.spawn(async move |shell, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                    let _ = shell.update(cx, |shell, cx| {
                        let draft = shell.side_panel_state.notes.drafts.get(&note_id).cloned();
                        if let Some((_, content)) = draft.filter(|(current, _)| *current == revision) {
                            if shell.update_side_panel_note_in_vault(&note_id, &content, cx) {
                                shell.side_panel_state.notes.drafts.remove(&note_id);
                            }
                        }
                    });
                }).detach();
                true
            }
            SidePanelAction::NotesUpdateContent { note_id, content } => {
                let notes = &mut self.side_panel_state.notes;
                notes.draft_revision = notes.draft_revision.wrapping_add(1);
                notes.drafts.insert(note_id.clone(), (notes.draft_revision, content.clone()));
                self.flush_sidebar_note_draft(cx);
                true
            }
            SidePanelAction::NotesQuickInsert(snippet) => {
                let target_id = self.side_panel_state.notes.selected_note_id.clone();
                let current = self
                    .vault_subpages
                    .notes
                    .notes
                    .iter()
                    .find(|n| n.id == target_id)
                    .map(|n| n.markdown.clone())
                    .unwrap_or_default();
                let mut next = current;
                next.push_str(snippet);
                self.update_side_panel_note_in_vault(&target_id, &next, cx);
                true
            }
            _ => false,
        }
    }

}
