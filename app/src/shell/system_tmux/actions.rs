use super::*;

impl NetcattyShell {
    pub(super) fn prefetch_tmux_details(&mut self, attempt: uuid::Uuid, cx: &mut Context<Self>) {
        let system = &mut self.side_panel_state.system;
        let items = system
            .tmux_sessions
            .iter()
            .take(16)
            .cloned()
            .collect::<Vec<_>>();
        if items.is_empty()
            || system
                .tmux_prefetch
                .as_ref()
                .is_some_and(|(_, prior)| prior == &items)
        {
            return;
        }
        let request = uuid::Uuid::new_v4();
        system.tmux_prefetch = Some((request, items.clone()));
        let runtime = TokioRuntime::handle(cx);
        cx.spawn(async move |this, cx| {
            for item in items {
                let mut started = false;
                loop {
                    if runtime
                        .spawn(async {
                            tokio::time::sleep(std::time::Duration::from_millis(40)).await
                        })
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let progress = this.update(cx, |s, cx| {
                        let state = &s.side_panel_state.system;
                        if state.source_attempt != Some(attempt)
                            || !state
                                .tmux_prefetch
                                .as_ref()
                                .is_some_and(|(id, _)| *id == request)
                        {
                            return None;
                        }
                        if !started {
                            s.load_tmux_details(&item.name, false, cx);
                            started = true;
                        }
                        Some(
                            s.side_panel_state
                                .system
                                .tmux_details
                                .get(&item.name)
                                .is_none_or(|r| !r.loading),
                        )
                    });
                    match progress {
                        Ok(Some(true)) => break,
                        Ok(Some(false)) => continue,
                        _ => return,
                    }
                }
            }
        })
        .detach();
    }

    pub(in crate::shell) fn load_tmux_details(&mut self, name: &str, force: bool, cx: &mut Context<Self>) {
        let Some(controller) = self.sidepanel_controller.clone() else {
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
        let system = &mut self.side_panel_state.system;
        if system.source_attempt != Some(attempt) {
            return;
        }
        let Some(summary) = system
            .tmux_sessions
            .iter()
            .find(|s| s.name == name)
            .cloned()
        else {
            return;
        };
        let name = name.to_owned();
        let record = system
            .tmux_details
            .entry(name.clone())
            .or_insert_with(|| TmuxDetails {
                reload: false,
                updated: None,
                request: uuid::Uuid::nil(),
                loading: false,
                summary: summary.clone(),
                windows: Vec::new(),
                clients: Vec::new(),
                error: None,
            });
        if record.loading {
            record.reload |= force || record.summary != summary;
            return;
        }
        if !force
            && record.summary == summary
            && record.error.is_none()
            && record
                .updated
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(20))
        {
            return;
        }
        let request = uuid::Uuid::new_v4();
        record.request = request;
        record.summary = summary.clone();
        record.loading = true;
        record.error = None;
        let target = name.clone();
        let service = controller.tmux_source(&sid);
        let messages = crate::chrome::i18n::Messages::current(cx);
        let job = TokioRuntime::handle(cx).spawn(async move {
            LiveSidePanelController::tmux_details(service, &sid, &target, summary.windows, messages)
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(attempt) {
                    return;
                }
                let Some(record) = shell
                    .side_panel_state
                    .system
                    .tmux_details
                    .get_mut(&name)
                    .filter(|r| r.request == request)
                else {
                    return;
                };
                record.loading = false;
                record.updated = Some(std::time::Instant::now());
                match result {
                    Ok((windows, clients)) => {
                        record.windows = windows;
                        record.clients = clients;
                    }
                    Err(error) => {
                        record.windows.clear();
                        record.clients.clear();
                        record.error = Some(error);
                    }
                }
                if std::mem::take(&mut record.reload) {
                    shell.load_tmux_details(&name, true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::shell) fn open_tmux_terminal(
        &mut self,
        name: &str,
        index: Option<u32>,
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
        let suffix = index.map(|i| format!(":{i}")).unwrap_or_default();
        let label = self
            .active_work_tab()
            .map(|t| t.title.to_string())
            .unwrap_or_default();
        let title = if label.is_empty() {
            format!("tmux: {name}{suffix}")
        } else {
            format!("{label} · tmux: {name}{suffix}")
        };
        let quoted = netcatty_transport::system_manager::sh_quote(name);
        let command =
            format!("printf '\\033[H\\033[2J\\033[3J'; exec tmux attach -t {quoted}{suffix}");
        let id = format!("tmux-popup-{}", uuid::Uuid::new_v4());
        let Ok(view) = self
            .workspace_controller
            .spawn_tmux_popup(&source, &id, &title, command, cx)
            .map_err(|err| {
                self.side_panel_state
                    .system
                    .tmux_action_errors
                    .insert(name.into(), err.clone());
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
        let frame = placement::popup_frame(source_bounds, work_area, avoid);
        let display_id = display.map(|d| d.id());
        let owner = cx.entity();
        let target = name.to_owned();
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
                cx.new(|cx| crate::shell::system_actions::SystemCommandPopup {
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
                    if s.system_attempt(cx) == Some(attempt) {
                        s.side_panel_state
                            .system
                            .tmux_action_errors
                            .insert(target, msg.clone());
                    }
                    toast_error(msg, Some(title));
                    cx.notify();
                });
            }
        });
    }

    pub(in crate::shell) fn open_tmux_prompt(
        &mut self,
        prompt: TmuxPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        let Some(attempt) = self.system_attempt(cx) else {
            return;
        };
        let system = &mut self.side_panel_state.system;
        if system.source_attempt != Some(attempt)
            || system.tmux_busy.contains(prompt.session().unwrap_or(""))
        {
            return;
        }
        if let Some(name) = prompt.session() {
            if !system.tmux_sessions.iter().any(|row| row.name == name) {
                return;
            }
        }
        let prefix = format!("sp.tmux.{attempt}.");
        crate::ui_bridge::UiInputRegistry::remove_prefix(input_owner, &prefix, cx);
        if let Some(name) = prompt.initial_text() {
            let key = format!("{prefix}name");
            crate::ui_bridge::UiInputRegistry::ensure(&key, name, "", window, cx);
            crate::ui_bridge::UiInputRegistry::focus(&key, window, cx);
        }
        if prompt == TmuxPrompt::NewSession {
            system.tmux_snippet_mode = false;
            system.tmux_snippets = self.vault_subpages.snippets.items.clone();
            system.tmux_snippets.sort_by_key(|s| s.name.to_lowercase());
            system.tmux_selected_snippet = None;
        }
        system
            .tmux_action_errors
            .remove(prompt.session().unwrap_or(""));
        system.tmux_prompt = Some(prompt);
        cx.notify();
    }

    pub(in crate::shell) fn submit_tmux_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input_owner = window.window_handle().window_id();
        use netcatty_transport::system_manager::{
            DefaultSystemManagerService, RichTmuxAction as Action,
        };
        let Some(attempt) = self.system_attempt(cx) else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) else {
            return;
        };
        let system = &mut self.side_panel_state.system;
        if system.source_attempt != Some(attempt) {
            return;
        }
        let Some(prompt) = system.tmux_prompt.clone() else {
            return;
        };
        let owner = prompt.session().unwrap_or("").to_owned();
        if system.tmux_busy.contains(&owner) {
            return;
        }
        let key = format!("sp.tmux.{attempt}.");
        let name = crate::ui_bridge::UiInputRegistry::value(input_owner, &format!("{key}name"), cx)
            .trim()
            .to_owned();
        let cmd = crate::ui_bridge::UiInputRegistry::value(input_owner, &format!("{key}command"), cx);
        if matches!(
            prompt,
            TmuxPrompt::NewSession | TmuxPrompt::RenameSession(_) | TmuxPrompt::RenameWindow(..)
        ) && name.is_empty()
        {
            return;
        }
        let create = prompt == TmuxPrompt::NewSession;
        let detach = matches!(prompt, TmuxPrompt::DetachSession(_));
        if !create {
            system.tmux_prompt = None;
        }
        if prompt
            .initial_text()
            .is_some_and(|old| !old.is_empty() && old == name)
        {
            cx.notify();
            return;
        }
        let session_name = owner.clone();
        let action = match prompt {
            TmuxPrompt::NewSession => None,
            TmuxPrompt::NewWindow(_) => Some(Action::CreateWindow {
                session_name,
                window_name: (!name.is_empty()).then(|| name.clone()),
            }),
            TmuxPrompt::RenameSession(_) => Some(Action::RenameSession {
                session_name,
                new_name: name.clone(),
            }),
            TmuxPrompt::DetachSession(_) => Some(Action::DetachSession { session_name }),
            TmuxPrompt::KillSession(_) => Some(Action::KillSession { session_name }),
            TmuxPrompt::RenameWindow(_, window_index, _) => Some(Action::RenameWindow {
                session_name,
                window_index,
                new_name: name.clone(),
            }),
            TmuxPrompt::KillWindow(_, window_index, _) => Some(Action::KillWindow {
                session_name,
                window_index,
            }),
        };
        system.tmux_busy.insert(owner.clone());
        let service = DefaultSystemManagerService::new();
        service.register_session(transport);
        let job = TokioRuntime::handle(cx).spawn(async move {
            let (ok, err) = if let Some(action) = action {
                let result = service.tmux_action_rich(&sid, action).await;
                (result.success, result.error)
            } else {
                let result = service
                    .create_tmux_session_rich(
                        &sid,
                        &name,
                        (!cmd.trim().is_empty()).then_some(cmd.as_str()),
                    )
                    .await;
                (result.success, result.error)
            };
            if ok {
                Ok(())
            } else {
                Err(err.unwrap_or_default())
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await.map_err(|e| e.to_string()).and_then(|r| r);
            let restore_focus = detach && result.is_ok();
            let _ = this.update_in(cx, |shell, _, cx| {
                if shell.system_attempt(cx) != Some(attempt) {
                    return;
                }
                let system = &mut shell.side_panel_state.system;
                system.tmux_busy.remove(&owner);
                match result {
                    Ok(()) => {
                        if create && system.tmux_prompt == Some(TmuxPrompt::NewSession) {
                            system.tmux_prompt = None;
                        }
                        shell.trigger_live_system_manager_refresh(cx);
                    }
                    Err(error) => {
                        system.tmux_action_errors.insert(
                            owner,
                            if error.is_empty() {
                                crate::chrome::i18n::Messages::current(cx)
                                    .text("systemManager.errors.actionFailed")
                                    .into()
                            } else {
                                error
                            },
                        );
                    }
                }
                cx.notify();
            });
            if restore_focus {
                for delay in [0u64, 50, 100] {
                    if delay != 0 {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(delay))
                            .await;
                    }
                    let _ = this.update_in(cx, |shell, w, cx| {
                        if shell.system_attempt(cx) == Some(attempt) {
                            if let Some(workspace) = shell
                                .workspace_controller
                                .get_workspace(&shell.active_tab_id)
                            {
                                let focus = workspace
                                    .read(cx)
                                    .panes
                                    .get(&workspace.read(cx).focused_session_id)
                                    .map(|v| v.read(cx).focus_handle.clone());
                                if let Some(focus) = focus {
                                    focus.focus(w, cx);
                                }
                            }
                        }
                    });
                }
            }
        })
        .detach();
        cx.notify();
    }
}

