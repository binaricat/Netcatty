use super::*;

impl NetcattyShell {
    pub(in crate::shell) fn vault_snippet_shortkey_recording(&self) -> bool {
        self.active_tab_id == VAULT_TAB_ID
            && self.vault_nav_section == VaultNavSection::Scripts
            && self.vault_subpages.snippets.recording_shortkey
    }

    pub(in crate::shell) fn record_vault_snippet_shortkey(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        if keystroke.key == "escape" {
            self.vault_subpages.snippets.cancel_shortkey_recording();
        } else {
            let id = self.vault_subpages.snippets.editing_id.as_deref();
            match self.validate_snippet_keystroke(id, keystroke, cx) {
                Ok(Some(chord)) => self.vault_subpages.snippets.take_recorded_shortkey(chord),
                Ok(None) => return,
                Err(error) => self.vault_subpages.snippets.shortkey_error = Some(error),
            }
        }
        cx.notify();
    }

    pub(in crate::shell) fn runnable_snippet_hosts<'a>(
        snippet: &'a Snippet,
        hosts: &'a [netcatty_domain::models::Host],
    ) -> impl Iterator<Item = crate::model::HostEntry> + 'a {
        hosts.iter().filter(move |host| {
            crate::chrome::vault::snippets::matches_target(
                &host.id,
                host.group.as_deref().unwrap_or_default(),
                snippet.targets_all_hosts == Some(true),
                snippet.targets.as_deref().unwrap_or_default(),
                snippet.target_groups.as_deref().unwrap_or_default(),
            )
        })
        .map(crate::runtime::vault_runtime::domain_host_to_ui)
        .filter(|h| h.protocol != HostProtocol::Serial)
    }

    pub(in crate::shell) fn run_vault_snippet(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let vault = self.vault_runtime.as_ref().ok_or("Vault unavailable")?;
        let snippet = vault
            .payload()
            .snippets
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or("Snippet no longer exists")?;
        self.run_snippet_snapshot(snippet, cx)
    }

    pub(in crate::shell) fn run_snippet_snapshot(
        &mut self,
        mut snippet: Snippet,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let vault = self.vault_runtime.as_ref().ok_or("Vault unavailable")?;
        if snippet.kind == Some(SavedKind::Script) {
            if self.side_panel_state.ai.permission_mode == AiPermissionMode::Observer {
                return Err(netcatty_ui::i18n::Messages::current(cx)
                    .text("scripts.observer.blocked")
                    .into());
            }
        } else {
            let (command, valid) = Template::parse(&snippet.command)
                .preview(&self.vault_subpages.snippets.run_var_values);
            if !valid {
                return Err("Enter the missing snippet parameters.".into());
            }
            // The Electron variable provider remembers confirmed input even
            // if the target disappears before the connection is established.
            use netcatty_terminal::compose_snippets::Library;
            let state = &self.vault_subpages.snippets;
            if state.run_modal_item_id.as_deref() == Some(snippet.id.as_str())
                && !state.run_var_values.is_empty() && cx.has_global::<Library>()
            {
                cx.global_mut::<Library>().remember(&snippet.id, state.run_var_values.clone())?;
            }
            snippet.command = command;
        }
        let targets: Vec<_> = Self::runnable_snippet_hosts(&snippet, &vault.payload().hosts).collect();
        if targets.is_empty() {
            return Err("Select at least one target host before running this snippet.".into());
        }
        let workspace_id = format!("snippet-{}", uuid::Uuid::new_v4());
        let mut launches = Vec::new();
        for host in targets {
            if let Some(reason) = self.host_execution_error(&workspace_id, &host.id) {
                return Err(reason.into());
            }
            let effective = self.resolved_session_host(&workspace_id, &host.id);
            let spec = self
                .terminal_destination_launch(&workspace_id, &host, effective.as_ref())
                .ok_or_else(|| format!("Cannot open a terminal for {}.", host.label))?;
            launches.push((host, spec));
        }
        let first = &launches[0].0;
        let tab = WorkTabItem {
            id: workspace_id.clone(),
            title: snippet.label.clone(),
            kind: WorkTabKind::from_protocol(first.protocol),
            distro: Some(first.distro.clone()),
            host_id: Some(first.id.clone()),
            address: Some(first.hostname.clone()),
            status: SessionStatus::Connecting,
        };
        self.tabs.push(tab.clone());
        let theme = self.current_terminal_theme(cx);
        let delay = self
            .settings_runtime
            .as_ref()
            .map_or(600, |s| s.settings().terminal_settings.startup_command_delay_ms);
        let delay = Duration::from_millis(u64::from(delay.min(10_000)));
        let mut first_session = None;
        for (host, spec) in launches {
            let sid = uuid::Uuid::new_v4().to_string();
            let effective = self.resolved_session_host(&workspace_id, &host.id);
            let config = self.terminal_config_for_host(effective.as_ref(), cx);
            if first_session.is_none() {
                let workspace = self.workspace_controller.open_workspace_session(
                    &workspace_id,
                    &sid,
                    &host.label,
                    &host.hostname,
                    spec,
                    Some(theme.clone()),
                    config,
                    cx,
                );
                self.observe_terminal_workspace(&workspace_id,&workspace,cx);
                first_session = Some(sid.clone());
            } else {
                self.workspace_controller.split_focused_pane(
                    &workspace_id,
                    &sid,
                    &host.label,
                    &host.hostname,
                    spec,
                    TermSplitDirection::Horizontal,
                    Some(theme.clone()),
                    config,
                    cx,
                );
            }
            let entity = self
                .workspace_controller
                .sessions
                .get_session(&sid)
                .ok_or("Could not create target pane")?;
            entity.update(cx, |s, cx| {
                s.host_id = Some(host.id.clone());
                s.snippet_replaces_startup =
                    snippet.kind != Some(SavedKind::Script) && !snippet.command.is_empty();
                cx.notify();
            });
            let mut pane = tab.clone();
            pane.host_id = Some(host.id.clone());
            pane.distro = Some(host.distro);
            self.initialize_terminal_host(&entity, effective.as_ref(), None, cx);
            self.bind_terminal_tab(&pane, &sid, cx);
            self.schedule_vault_snippet(sid, snippet.clone(), delay, cx);
        }
        self.workspace_controller
            .set_view_mode(&workspace_id, WorkspaceViewMode::Focus, cx);
        if let (Some(first), Some(workspace)) = (
            first_session,
            self.workspace_controller.get_workspace(&workspace_id),
        ) {
            workspace.update(cx, |w, cx| w.set_focused(first, cx));
        }
        self.set_active_tab_id(workspace_id);
        self.persist_session_tabs(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn schedule_vault_snippet(
        &mut self,
        sid: String,
        snippet: Snippet,
        delay: Duration,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.workspace_controller.sessions.get_session(&sid) else {
            return;
        };
        let mut pending = Some(snippet);
        cx.observe(&session, move |shell, entity, cx| {
            if pending.is_none() {
                return;
            }
            let status = entity.read(cx).status;
            if matches!(
                status,
                LiveStatus::Error | LiveStatus::Disconnected | LiveStatus::Reconnecting
            ) {
                pending.take();
                return;
            }
            if status != LiveStatus::Connected {
                return;
            }
            let Some(transport) = shell.workspace_controller.sessions.get_transport(&sid) else {
                return;
            };
            let Some(snippet) = pending.take() else {
                return;
            };
            let sid = sid.clone();
            let mut login = transport.login_startup();
            let connection = Arc::downgrade(&transport);
            cx.spawn(async move |shell, cx| {
                // Telnet can report Connected before automatic login finishes.
                use netcatty_transport::traits::LoginStartup;
                if let Some(progress) = login.as_mut() {
                    if progress.wait_for(|state| *state != LoginStartup::Waiting).await.is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(delay).await;
                let current = |s: &NetcattyShell| {
                    login.as_ref().is_none_or(|p| *p.borrow() == LoginStartup::Ready)
                        && s.workspace_controller
                            .sessions
                            .get_transport(&sid)
                            .is_some_and(|t| connection.ptr_eq(&Arc::downgrade(&t)))
                };
                let bytes = shell
                    .update(cx, |s, cx| {
                        if !current(s) {
                            return Vec::new();
                        }
                        let Some(pane) = s.workspace_controller.sessions.get_session(&sid) else {
                            return Vec::new();
                        };
                        if pane.read(cx).status != LiveStatus::Connected
                            || pane.read(cx).active_prompt.is_some()
                        {
                            return Vec::new();
                        }
                        if snippet.kind == Some(SavedKind::Script) {
                            if let Err(error) = s.run_scoped_script(&sid, &snippet, cx) {
                                toast_error(error, None);
                            }
                            return Vec::new();
                        }
                        pane.read(cx).startup_input(
                            &snippet.command,
                            snippet.no_auto_run == Some(true),
                            snippet.multi_line_run_mode == Some(MultiLineRunMode::LineDelay),
                        )
                    })
                    .unwrap_or_default();
                for (index, data) in bytes.into_iter().enumerate() {
                    if index > 0 {
                        cx.background_executor().timer(delay).await;
                    }
                    // Use the terminal's startup queue. Direct writes are classified
                    // as user takeover and cancel the remaining Telnet lines.
                    let Ok(Some(written)) = shell.update(cx, |s, cx| {
                        if !current(s) {
                            return None;
                        }
                        let pane = s.workspace_controller.sessions.get_session(&sid)?.read(cx);
                        pane.accepts_script_input().then(|| pane.sink.write_startup(data))
                    }) else {
                        return;
                    };
                    if written.recv().await != Ok(true) {
                        return;
                    }
                }
            })
            .detach();
        })
        .detach();
    }

    pub(in crate::shell) fn session_domain_host(
        &self,
        sid: &str,
        cx: &App,
    ) -> Option<netcatty_domain::models::Host> {
        let session = self.workspace_controller.sessions.get_session(sid)?;
        let host_id = session.read(cx).host_id.clone();
        let tab_id = self.owning_tab_for_session(sid, cx);
        match (tab_id.as_deref(), host_id.as_deref()) {
            (Some(tab), Some(hid)) => self.resolved_session_host(tab, hid).or_else(|| {
                self.vault_runtime
                    .as_ref()
                    .and_then(|v| v.find_domain_host(hid).cloned())
            }),
            (None, Some(hid)) => self
                .vault_runtime
                .as_ref()
                .and_then(|v| v.find_domain_host(hid).cloned()),
            (Some(tab), None) => self.transient_hosts.get(tab).cloned(),
            (None, None) => None,
        }
    }

    pub(in crate::shell) fn build_script_host_metadata(
        &self,
        _sid: &str,
        domain_host: Option<&netcatty_domain::models::Host>,
        terminal_label: &str,
        terminal_address: &str,
        terminal_protocol: &str,
        _cx: &App,
    ) -> ScriptHostMetadata {
        let default_port = match terminal_protocol {
            "telnet" => 23,
            "local" | "serial" => 0,
            _ => 22,
        };
        let (parsed_user, parsed_host, parsed_port) = parse_address_parts(terminal_address);
        let label = if !terminal_label.trim().is_empty() {
            terminal_label.to_owned()
        } else {
            domain_host
                .map(|h| h.label.clone())
                .filter(|l| !l.trim().is_empty())
                .unwrap_or_else(|| terminal_address.to_owned())
        };
        let hostname = domain_host
            .map(|h| h.hostname.trim().to_owned())
            .filter(|h| !h.is_empty())
            .or(parsed_host)
            .unwrap_or_else(|| terminal_address.to_owned());
        let username = domain_host
            .map(|h| h.username.trim().to_owned())
            .filter(|u| !u.is_empty())
            .or(parsed_user)
            .unwrap_or_default();
        let port = domain_host
            .and_then(|h| h.port)
            .or(parsed_port)
            .unwrap_or(default_port);
        ScriptHostMetadata {
            label,
            hostname,
            username,
            port,
            protocol: terminal_protocol.to_owned(),
        }
    }

    pub(in crate::shell) fn dismiss_snippets_or_script_overlays(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.side_panel_state.scripts.log_run_id.is_some() {
            self.side_panel_state
                .apply(crate::chrome::side_panel::SidePanelAction::ScriptsCloseRunLogs);
            cx.notify();
            return true;
        }
        if let Some(draft) = self.quick_script_editor.as_mut() {
            if draft
                .targets
                .target_picker
                .as_ref()
                .is_some_and(|p| p.has_open_menu())
            {
                if let Some(picker) = draft.targets.target_picker.as_mut() {
                    picker.navigate(crate::chrome::vault::host_picker::TargetAction::DismissMenu);
                }
                cx.notify();
            } else if draft.targets.target_picker.is_some() || draft.trigger_open {
                draft.targets.release_picker_inputs(self.input_owner, cx);
                draft.targets.target_picker = None;
                draft.trigger_open = false;
                cx.notify();
            } else {
                self.close_quick_script_editor(window, cx);
            }
            return true;
        }
        if self.active_tab_id == VAULT_TAB_ID && self.vault_nav_section == VaultNavSection::Scripts
        {
            let input_owner = window.window_handle().window_id();
            let s = &mut self.vault_subpages.snippets;
            if s.context_menu.is_some() {
                s.apply(SnippetsAction::CloseContextMenu);
                cx.notify();
                return true;
            }
            if s.delete_target.is_some() {
                if let Some((_, Some(previous))) = s.delete_focus.take() {
                    window.focus(&previous, cx);
                }
                s.apply(SnippetsAction::CancelDelete);
                cx.notify();
                return true;
            }
            if s.rename_package_path.is_some() {
                UiInputRegistry::remove_prefix(input_owner, "vault.snippets.renamepkg.", cx);
                s.apply(SnippetsAction::CloseRenamePackageDialog);
                cx.notify();
                return true;
            }
            if s.import_dialog_open {
                s.apply(SnippetsAction::CloseImportDialog);
                cx.notify();
                return true;
            }
            if self.vault_aside.is_none() && self.vault_modal.is_none() {
                if let Some(picker) = s.target_picker.as_mut() {
                    if picker.has_open_menu() {
                        picker.navigate(crate::chrome::vault::host_picker::TargetAction::DismissMenu);
                    } else {
                        picker.release_inputs(input_owner, s.target_picker_revision, cx);
                        s.target_picker = None;
                    }
                    cx.notify();
                    return true;
                }
            }
            if s.command_expanded {
                s.apply(SnippetsAction::SetCommandExpanded(false));
                cx.notify();
                return true;
            }
            if s.run_modal_item_id.is_some() {
                UiInputRegistry::remove_prefix(input_owner, "vault.snippets.runvar.", cx);
                s.apply(SnippetsAction::CloseRunModal);
                cx.notify();
                return true;
            }
            if s.new_package_dialog_open {
                UiInputRegistry::remove_prefix(input_owner, "vault.snippets.newpkg.", cx);
                s.apply(SnippetsAction::CloseNewPackageDialog);
                cx.notify();
                return true;
            }
            if s.new_menu_open || s.library_menu.is_some() {
                s.apply(SnippetsAction::ClosePopovers);
                cx.notify();
                return true;
            }
            if s.recording_shortkey {
                s.cancel_shortkey_recording();
                cx.notify();
                return true;
            }
        }
        false
    }

}
