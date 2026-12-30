use super::*;

impl NetcattyShell {
    pub(super) fn submit_system_confirm(&mut self, cx: &mut Context<Self>) {
        if self.side_panel_state.system.confirm_busy {
            return;
        }
        let Some(confirm) = self.side_panel_state.system.confirm_action.clone() else {
            return;
        };
        match &confirm {
            SystemConfirmAction::DockerRemoveImage { image_id, repository, tag, .. } => {
                let tagged = !repository.is_empty() && !tag.is_empty()
                    && repository != "<none>" && tag != "<none>";
                self.run_image_action(ContainerImageAction::Remove {
                    image_id: super::super::system_containers::image_target_id(image_id),
                    force: !tagged,
                    repository: tagged.then(|| repository.clone()),
                    tag: tagged.then(|| tag.clone()),
                }, cx);
                return;
            }
            SystemConfirmAction::DockerPruneImages { all } => {
                self.run_image_action(ContainerImageAction::Prune { all: *all }, cx);
                return;
            }
            _ => {}
        }
        let Some(ctrl) = self.sidepanel_controller.clone() else {
            self.side_panel_state.system.confirm_action = None;
            cx.notify();
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            self.side_panel_state.system.confirm_action = None;
            cx.notify();
            return;
        };
        let Some(attempt) = self.system_attempt(cx) else {
            self.side_panel_state.system.confirm_action = None;
            cx.notify();
            return;
        };
        if let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) {
            ctrl.register_terminal_session(transport);
        }
        let active_runtime = self
            .side_panel_state
            .system
            .docker_runtime
            .to_container_runtime()
            .unwrap_or(ContainerRuntime::Docker);
        let kube_context = self.side_panel_state.system.kube_context.clone();
        let kube_namespace = self.side_panel_state.system.kube_namespace.clone();

        let tab = self.side_panel_state.system.active_tab;
        self.side_panel_state.system.confirm_busy = true;
        self.side_panel_state.system.action_error = None;
        cx.notify();

        let tokio = TokioRuntime::handle(cx);
        let job = tokio.spawn(async move {
            match confirm {
                SystemConfirmAction::SignalProcess { pid, signal } => {
                    let res = ctrl
                        .signal_process_extended(&sid, pid, Some(signal), None)
                        .await;
                    if res.success {
                        Ok(())
                    } else {
                        Err(res.command_error("Failed to signal process"))
                    }
                }
                SystemConfirmAction::ServiceAction {
                    unit,
                    scope,
                    action,
                } => {
                    let res = ctrl
                        .service_action_with_scope(&sid, &unit, action, scope)
                        .await;
                    if res.success {
                        Ok(())
                    } else {
                        Err(res
                            .error
                            .or(res.error_code)
                            .unwrap_or_else(|| "Service action failed".to_string()))
                    }
                }
                SystemConfirmAction::DockerContainer {
                    container_id,
                    action,
                    ..
                } => {
                    let short_id: String = container_id.chars().take(12).collect();
                    let rich = match action {
                        SystemDockerContainerOp::Kill => RichDockerAction::Kill,
                        SystemDockerContainerOp::Remove => RichDockerAction::Remove,
                        SystemDockerContainerOp::Start => RichDockerAction::Start,
                        SystemDockerContainerOp::Stop => RichDockerAction::Stop,
                        SystemDockerContainerOp::Restart => RichDockerAction::Restart,
                        SystemDockerContainerOp::Pause => RichDockerAction::Pause,
                        SystemDockerContainerOp::Unpause => RichDockerAction::Unpause,
                    };
                    let res = ctrl
                        .container_action_rich(&sid, &short_id, rich, active_runtime)
                        .await;
                    if res.success {
                        Ok(())
                    } else {
                        Err(res
                            .error
                            .or(res.error_code)
                            .unwrap_or_else(|| "Container action failed".to_string()))
                    }
                }
                SystemConfirmAction::DockerRemoveImage { .. }
                | SystemConfirmAction::DockerPruneImages { .. } => unreachable!(),
                SystemConfirmAction::KubeDeletePod { pod_name } => {
                    let Some(context) = kube_context else {
                        return Err("No Kubernetes context selected".to_string());
                    };
                    let Some(namespace) = kube_namespace else {
                        return Err("No Kubernetes namespace selected".to_string());
                    };
                    let res = ctrl
                        .kubectl_run(
                            &sid,
                            KubectlOp::Delete {
                                context,
                                namespace,
                                pod: pod_name,
                            },
                        )
                        .await;
                    if res.success {
                        Ok(())
                    } else {
                        Err(res
                            .error
                            .or(res.error_code)
                            .unwrap_or_else(|| "Failed to delete pod".to_string()))
                    }
                }
            }
        });

        cx.spawn(async move |this, cx| {
            let outcome = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(attempt) {
                    return;
                }
                shell.side_panel_state.system.confirm_busy = false;
                shell.side_panel_state.system.confirm_action = None;
                shell.finish_system_action(tab, outcome, cx);
                cx.notify();
            });
        })
        .detach();
    }


    pub(super) fn finish_system_action(
        &mut self,
        tab: SystemManagerTab,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let system = &mut self.side_panel_state.system;
        if tab != system.active_tab {
            if tab == SystemManagerTab::Processes {
                system.process_action_error = result.err();
            }
            return;
        }
        system.action_error = result.err();
        if let Some(err) = &system.action_error {
            if !tab.is_system_list() {
                toast_error(err.clone(), Some("System Manager".to_string()));
            }
        } else if tab.is_system_list() {
            self.force_refresh_active_system_tab(cx);
        } else {
            self.trigger_live_system_manager_refresh(cx);
        }
    }

    pub(super) fn submit_system_renice(&mut self, cx: &mut Context<Self>) {
        if self.side_panel_state.system.renice_busy {
            return;
        }
        let Some(pid) = self.side_panel_state.system.renice_pid else {
            return;
        };
        let key = format!("sp.sys.renice.{pid}");
        let raw = crate::ui_bridge::UiInputRegistry::value(self.input_owner, &key, cx);
        let Ok(nice) = raw.trim().parse::<i32>() else {
            self.side_panel_state.system.action_error =
                Some("Nice value must be an integer between -20 and 19".to_string());
            cx.notify();
            return;
        };
        if !(-20..=19).contains(&nice) {
            self.side_panel_state.system.action_error =
                Some("Nice value must be between -20 and 19".to_string());
            cx.notify();
            return;
        }
        let Some(ctrl) = self.sidepanel_controller.clone() else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(attempt) = self.system_attempt(cx) else {
            return;
        };
        if let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) {
            ctrl.register_terminal_session(transport);
        }
        self.side_panel_state.system.renice_busy = true;
        self.side_panel_state.system.action_error = None;
        cx.notify();

        let job = TokioRuntime::handle(cx).spawn(async move {
            let res = ctrl
                .signal_process_extended(&sid, pid, None, Some(nice))
                .await;
            if res.success {
                Ok(())
            } else {
                Err(res.command_error("Failed to renice process"))
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(attempt) {
                    return;
                }
                shell.side_panel_state.system.renice_busy = false;
                shell.side_panel_state.system.renice_pid = None;
                shell.finish_system_action(SystemManagerTab::Processes, outcome, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn dispatch_docker_container_op(
        &mut self,
        container_id: String,
        op: SystemDockerContainerOp,
        cx: &mut Context<Self>,
    ) {
        let Some(ctrl) = self.sidepanel_controller.clone() else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(attempt) = self.system_attempt(cx) else {
            return;
        };
        if let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) {
            ctrl.register_terminal_session(transport);
        }
        let runtime = self
            .side_panel_state
            .system
            .docker_runtime
            .to_container_runtime()
            .unwrap_or(ContainerRuntime::Docker);
        let short_id: String = container_id.chars().take(12).collect();
        self.side_panel_state.system.pending_container_action = Some((short_id.clone(), op));
        self.side_panel_state.system.action_error = None;
        cx.notify();

        let rich = match op {
            SystemDockerContainerOp::Start => RichDockerAction::Start,
            SystemDockerContainerOp::Stop => RichDockerAction::Stop,
            SystemDockerContainerOp::Restart => RichDockerAction::Restart,
            SystemDockerContainerOp::Pause => RichDockerAction::Pause,
            SystemDockerContainerOp::Unpause => RichDockerAction::Unpause,
            SystemDockerContainerOp::Kill => RichDockerAction::Kill,
            SystemDockerContainerOp::Remove => RichDockerAction::Remove,
        };
        let job = TokioRuntime::handle(cx).spawn(async move {
            let res = ctrl
                .container_action_rich(&sid, &short_id, rich, runtime)
                .await;
            if res.success {
                Ok(())
            } else {
                Err(res
                    .error
                    .or(res.error_code)
                    .unwrap_or_else(|| "Container action failed".to_string()))
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(attempt)
                    || shell.side_panel_state.system.docker_runtime.to_container_runtime() != Some(runtime)
                {
                    return;
                }
                shell.side_panel_state.system.pending_container_action = None;
                match outcome {
                    Ok(()) => {
                        shell.force_refresh_active_system_tab(cx);
                    }
                    Err(err) => {
                        shell.side_panel_state.system.action_error = Some(err.clone());
                        toast_error(err, Some("Container Action".to_string()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_kube_pod_command(
        &mut self,
        pod_name: &str,
        op: SystemKubePodOp,
        container: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.side_panel_state.system.kube_container_picker = None;
        let Some(context) = self.side_panel_state.system.kube_context.clone() else {
            return;
        };
        let Some(namespace) = self.side_panel_state.system.kube_namespace.clone() else {
            return;
        };
        if op == SystemKubePodOp::Describe {
            let cmd =
                build_kubectl_describe_command(&context, &namespace, pod_name, PopupShell::Posix);
            if !cmd.is_empty() {
                self.open_system_interactive_terminal(
                    &format!("describe: {pod_name}"),
                    cmd,
                    window,
                    cx,
                );
            }
            return;
        }
        let pod = self
            .side_panel_state
            .system
            .kube_pods
            .iter()
            .find(|p| p.name == pod_name)
            .cloned();
        let candidates = match (&pod, op) {
            (Some(p), SystemKubePodOp::Shell) => p.shell_containers.clone(),
            (Some(p), SystemKubePodOp::Logs) => p.containers.clone(),
            _ => Vec::new(),
        };
        if pod.is_none() || container.is_some_and(|name| !candidates.iter().any(|c| c == name)) {
            cx.notify();
            return;
        }
        if op == SystemKubePodOp::Shell && container.is_none() && candidates.is_empty() {
            return;
        }
        if container.is_none() && candidates.len() > 1 {
            self.side_panel_state.system.kube_container_picker = Some(SystemKubeContainerPicker {
                pod_name: pod_name.to_string(),
                action: op,
                containers: candidates,
            });
            cx.notify();
            return;
        }
        let chosen = container
            .map(ToString::to_string)
            .or_else(|| candidates.into_iter().next());
        let cmd = match op {
            SystemKubePodOp::Shell => build_kubectl_exec_shell_command(
                &context,
                &namespace,
                pod_name,
                chosen.as_deref(),
                PopupShell::Posix,
            ),
            SystemKubePodOp::Logs => build_kubectl_logs_command(
                &context,
                &namespace,
                pod_name,
                chosen.as_deref(),
                PopupShell::Posix,
            ),
            SystemKubePodOp::Describe => unreachable!(),
        };
        if !cmd.is_empty() {
            let prefix = match op {
                SystemKubePodOp::Shell => "pod",
                SystemKubePodOp::Logs => "logs",
                SystemKubePodOp::Describe => "describe",
            };
            self.open_system_interactive_terminal(
                &format!("{prefix}: {pod_name}"),
                cmd,
                window,
                cx,
            );
        }
    }

    // -----------------------------------------------------------------------
    // Live Vault Notes Sync for Side Panel Notes (`notesStore.ts` / `SidePanelNotesSlot`)
    // -----------------------------------------------------------------------

    pub(in crate::shell) fn sync_side_panel_notes_from_vault(&mut self) {
        if !self.side_panel_state.has_tool(SidePanelTool::Notes) {
            return;
        }
        self.activate_sidebar_note_tree();
        self.refresh_sidebar_note_rows();
    }

    pub(in crate::shell) fn refresh_sidebar_note_rows(&mut self) {
        let vault_notes = &self.vault_subpages.notes.notes;
        let projected: Vec<crate::chrome::side_panel::state::HostNote> = vault_notes
            .iter()
            .map(|n| crate::chrome::side_panel::state::HostNote {
                id: n.id.clone(),
                title: n.title.clone(),
                host_label: n
                    .linked_host_ids
                    .first()
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| n.group.clone()),
                updated_at: n.updated_label.clone(),
                tags: n.tags.clone(),
                content: n.markdown.clone(),
            })
            .collect();
        if self.side_panel_state.notes.notes != projected {
            self.side_panel_state.notes.notes = projected;
        }
        if !self
            .side_panel_state
            .notes
            .notes
            .iter()
            .any(|n| n.id == self.side_panel_state.notes.selected_note_id)
        {
            if let Some(first) = self.side_panel_state.notes.notes.first() {
                self.side_panel_state.notes.selected_note_id = first.id.clone();
            }
        }
    }

    pub(in crate::shell) fn handle_sidebar_notes_action(
        &mut self,
        action: crate::chrome::vault::notes::NotesAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::vault::notes::NotesAction;
        self.activate_sidebar_note_tree();
        let navigate = matches!(&action, NotesAction::SelectNote(_) | NotesAction::SidebarBack);
        let open_after = matches!(
            &action,
            NotesAction::CreateNote | NotesAction::CreateNoteInGroup(_) | NotesAction::DuplicateNote(..)
        );
        if navigate || open_after {
            self.leave_sidebar_note_editor(window, cx);
        } else {
            self.flush_sidebar_note_draft(cx);
        }

        if matches!(&action, NotesAction::ImportMarkdown | NotesAction::ImportMarkdownInGroup(_)) {
            self.begin_markdown_import(&action, Some(self.side_panel_state.active_tab_id.clone()), cx);
            cx.notify();
            return;
        }
        if matches!(&action, NotesAction::SidebarBack) {
            self.side_panel_state.notes.open_by_tab.remove(&self.side_panel_state.active_tab_id);
            cx.notify();
            return;
        }
        let select = matches!(&action, NotesAction::SelectNote(_));
        self.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(action)), window, cx);
        self.sync_side_panel_notes_from_vault();
        if select || open_after {
            let id = self.vault_subpages.notes.selected_note_id.clone();
            let notes = &mut self.side_panel_state.notes;
            notes.open_by_tab.insert(self.side_panel_state.active_tab_id.clone(), id.clone());
            notes.selected_note_id = id;
            notes.edit_mode = open_after;
        }
    }

    pub(in crate::shell) fn leave_sidebar_note_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_sidebar_note_draft(cx);
        if let Some(id) = self.side_panel_state.notes.open_by_tab.get(&self.side_panel_state.active_tab_id) {
            UiInputRegistry::remove_textarea(window.window_handle().window_id(), &format!("sp.notes.body.{id}"), cx);
            self.vault_subpages.notes.apply(crate::chrome::vault::notes::NotesAction::ClosePopovers);
        }
    }

    pub(in crate::shell) fn flush_sidebar_note_draft(&mut self, cx: &mut Context<Self>) {
        for (id, (revision, content)) in std::mem::take(&mut self.side_panel_state.notes.drafts) {
            if !self.update_side_panel_note_in_vault(&id, &content, cx) {
                self.side_panel_state.notes.drafts.insert(id, (revision, content));
            }
        }
    }

    pub(super) fn update_side_panel_note_in_vault(
        &mut self,
        note_id: &str,
        content: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = self
            .vault_subpages
            .notes
            .notes
            .iter_mut()
            .find(|n| n.id == note_id)
        else { return true; };
        let already_persisted = self.vault_runtime.as_ref().is_none_or(|vault| {
            vault.payload().notes.iter().any(|note| note.id == note_id && note.content == content)
        });
        if item.markdown == content && already_persisted { return true; }
        item.markdown = content.to_string();
        item.updated_label = "just now".to_string();
        if let Some(vr) = self.vault_runtime.as_mut() {
            if let Err(err) = vr.sync_from_ui_subpages(&self.vault_subpages) {
                toast_error(err.to_string(), Some("Notes".to_string()));
                self.sync_side_panel_notes_from_vault();
                self.side_panel_state.notes.status_notice = None;
                cx.notify();
                return false;
            }
        }
        self.sync_side_panel_notes_from_vault();
        self.side_panel_state.notes.status_notice = Some("Saved note to Vault".to_string());
        cx.notify();
        true
    }
}

