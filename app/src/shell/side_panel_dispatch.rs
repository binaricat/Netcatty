use super::*;

impl NetcattyShell {
    pub(super) fn side_panel_magnified(&self) -> bool {
        self.side_panel_state.open
            && self.side_panel_state.active_tab_id == self.active_tab_id
            && self.side_panel_state.magnified_pane_for_active_tab().is_some()
    }

    pub(super) fn handle_side_panel_action(
        &mut self,
        mut action: SidePanelAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Read on click so a clear in another window takes effect without restarting.
        if matches!(action, SidePanelAction::ToggleToolbarPopover(
            crate::chrome::side_panel::SidePanelToolbarPopover::DefaultLayout { .. }
        )) {
            match self.settings_runtime.as_ref().map(SettingsRuntime::panel_preset) {
                Some(Ok(Some(_))) => {}
                Some(Err(error)) => {
                    toast_error(error.to_string(), None);
                    return;
                }
                _ => action = SidePanelAction::SaveLayoutAsDefault,
            }
        }
        if matches!(action, SidePanelAction::SaveLayoutAsDefault | SidePanelAction::ClearDefaultLayout) {
            let clear = matches!(action, SidePanelAction::ClearDefaultLayout);
            let saved = self.settings_runtime.as_mut().is_some_and(|runtime| {
                if clear {
                    runtime.save_panel_preset(None).is_ok()
                } else {
                    self.side_panel_state.active_layout()
                        .is_some_and(|layout| runtime.save_panel_preset(Some(layout)).is_ok())
                }
            });
            let messages = crate::chrome::i18n::Messages::current(cx);
            if saved {
                let key = if clear { "terminal.layer.layoutCleared" } else { "terminal.layer.layoutSavedAsDefault" };
                crate::chrome::overlays::toast_success(messages.text(key), None);
                if let Some(handle) = self.settings_window(cx) {
                    crate::chrome::settings::update_panel_preset_status(handle, !clear, cx);
                }
            } else {
                let key = if clear { "terminal.layer.layoutClearFailed" } else { "terminal.layer.layoutSaveFailed" };
                toast_error(messages.text(key), None);
            }
            self.side_panel_state.apply(action);
            cx.notify();
            return;
        }
        if let SidePanelAction::OpenVaultSection(section) = &action {
            let section = *section;
            self.select_tab(VAULT_TAB_ID.to_string(), window, cx);
            self.handle_vault_action(VaultAction::SelectNavSection(section), window, cx);
            return;
        }
        if let SidePanelAction::NotesSelect(id) | SidePanelAction::OpenVaultNote(id) = &action {
            let id = id.clone();
            if !self.vault_subpages.notes.notes.iter().any(|note| note.id == id) {
                let m = crate::chrome::i18n::Messages::current(cx);
                crate::chrome::overlays::toast_warning(m.text("ai.chat.artifact.noteMissing"), Some(m.text("ai.chat.artifact.unavailableTitle").to_string()));
                return;
            }
            if matches!(action, SidePanelAction::NotesSelect(_)) {
                use crate::chrome::side_panel::{AiNoteArtifactPanelIntent, resolve_ai_note_artifact_panel_intent};
                // Vault, SFTP and editors also have tab ids, but no terminal panel.
                let terminal = self.tabs.iter().any(|tab| tab.id == self.active_tab_id && tab.kind != WorkTabKind::Log)
                    || self.workspace_controller.get_workspace(&self.active_tab_id).is_some();
                let panel = &self.side_panel_state;
                let current = panel.open.then(|| panel.focused_domain_tool()).flatten();
                if let AiNoteArtifactPanelIntent::OpenNotesSidePanel { note_id, .. } =
                    resolve_ai_note_artifact_panel_intent(terminal.then_some(&panel.active_tab_id), current.as_ref(), &id)
                {
                    self.handle_side_panel_action(SidePanelAction::OpenTool(SidePanelTool::Notes), window, cx);
                    self.handle_sidebar_notes_action(crate::chrome::vault::notes::NotesAction::SelectNote(note_id), window, cx);
                    cx.notify();
                    return;
                }
            }
            self.select_tab(VAULT_TAB_ID.to_string(), window, cx);
            self.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Notes), window, cx);
            self.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Notes(crate::chrome::vault::notes::NotesAction::SelectNote(id))), window, cx);
            return;
        }
        if let SidePanelAction::OpenVaultHost(id) = &action {
            let id = id.clone();
            if self.find_host_with_group(&id).is_none() {
                let m = crate::chrome::i18n::Messages::current(cx);
                crate::chrome::overlays::toast_warning(m.text("ai.chat.artifact.hostMissing"), Some(m.text("ai.chat.artifact.unavailableTitle").to_string()));
                return;
            }
            self.select_tab(VAULT_TAB_ID.to_string(), window, cx);
            self.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Hosts), window, cx);
            self.handle_vault_action(VaultAction::EditHost(id), window, cx);
            return;
        }
        if let SidePanelAction::OpenVaultSnippet(id) = &action {
            let id = id.clone();
            if !self.vault_subpages.snippets.items.iter().any(|item| item.id == id) {
                let m = crate::chrome::i18n::Messages::current(cx);
                crate::chrome::overlays::toast_warning(m.text("ai.chat.artifact.snippetMissing"), Some(m.text("ai.chat.artifact.unavailableTitle").to_string()));
                return;
            }
            self.select_tab(VAULT_TAB_ID.to_string(), window, cx);
            self.handle_vault_action(VaultAction::SelectNavSection(VaultNavSection::Scripts), window, cx);
            self.handle_vault_action(VaultAction::Subpage(VaultSubpageAction::Snippets(SnippetsAction::OpenEditor(id))), window, cx);
            return;
        }
        let input_owner = window.window_handle().window_id();
        if self.host_browsers.forwarded.is_some() {
            match &action {
                SidePanelAction::OpenTool(tool)
                | SidePanelAction::ToggleTool(tool)
                | SidePanelAction::ToggleExternalTool(tool)
                | SidePanelAction::SplitPaneWithTool { tool, .. }
                    if !Self::follows_popup_session(*tool) => self.release_forwarded_browser(),
                SidePanelAction::OpenDomainTool(tool)
                    if !SidePanelTool::from_domain(tool).is_some_and(Self::follows_popup_session) =>
                {
                    self.release_forwarded_browser();
                }
                SidePanelAction::SelectToolInPane { tool, .. }
                    if !Self::follows_popup_session(*tool) =>
                {
                    action = SidePanelAction::OpenTool(*tool);
                    self.release_forwarded_browser();
                }
                _ => {}
            }
        }
        self.select_browser_session(window,cx);
        if self.handle_site_icon_action(&action,window,cx) {return;}
        if self.handle_live_browser_action(&action,window,cx) {return;}
        if let SidePanelAction::BrowserNavigateUrl(raw)|SidePanelAction::BrowserOpenBookmark(raw)=&action {
            if let Err(error)=netcatty_transport::host_browser::normalize_browser_url(raw) {
                self.side_panel_state.browser.status_notice=Some(error.into());cx.notify();return;
            }
        }
        match &action {
            SidePanelAction::BrowserDropBookmarkImage(path)=>{self.read_browser_bookmark_image(path.clone(),cx);return;}
            SidePanelAction::BrowserChooseBookmarkImage=>{self.choose_browser_bookmark_image(cx);return;}
            SidePanelAction::BrowserToggleBookmarks => {
                let panel = &self.side_panel_state.browser;
                if !panel.bookmarks_open && panel.add_bookmark_open {
                    // The Electron drawer remounts the editor from its initial record.
                    let id = panel.editing_bookmark.clone();
                    if id.as_ref().is_none_or(|id| panel.bookmarks.iter().any(|b| &b.id == id)) {
                        self.open_browser_bookmark_form(id.as_deref(), window, cx);
                        return;
                    }
                    self.side_panel_state.apply(SidePanelAction::BrowserCancelBookmark);
                }
            }
            #[cfg(any(target_os = "macos", target_os = "linux", windows))]
            SidePanelAction::BrowserImportBookmarksFile => {
                self.import_browser_bookmarks_file(window, cx);
                return;
            }
            SidePanelAction::BrowserNewBookmark => {
                let panel = &self.side_panel_state.browser;
                if !(panel.bookmarks_open && panel.add_bookmark_open && panel.editing_bookmark.is_none()) {
                    self.open_browser_bookmark_form(None, window, cx);
                }
                return;
            }
            SidePanelAction::BrowserEditBookmark(id)=>{self.open_browser_bookmark_form(Some(id),window,cx);return;}
            SidePanelAction::BrowserAddBookmark{title,url}=>{self.change_browser_bookmark(Some((title,url)),None,window,cx);return;}
            SidePanelAction::BrowserRemoveBookmark(id)=>{self.change_browser_bookmark(None,Some(id),window,cx);return;}
            _=>{}
        }
        if self.handle_sidebar_file_action(&action,cx){return;}
        if let SidePanelAction::ScriptsCreatePackage(name)=&action {
            let path=match crate::chrome::side_panel::state::validate_script_package_name(name,&self.side_panel_state.scripts.packages) {
                Ok(path)=>path,
                Err(_)=>{self.side_panel_state.apply(action);cx.notify();return;}
            };
            {
                if let Some(vault)=self.vault_runtime.as_mut() {
                    match vault.create_snippet_package(path) {
                        Ok(()) => self.vault_subpages.snippets=vault.to_ui_subpages().snippets,
                        Err(error)=>{crate::chrome::overlays::toast_error(error.to_string(),None);return;}
                    }
                }
            }
        }
        if let SidePanelAction::ScriptsCreateSnippet{name,package_path,command,is_script}=&action {
            let label=name.trim().to_string();
            let command=command.trim().to_string();
            if !label.is_empty() && !command.is_empty() {
                if let Some(vault)=self.vault_runtime.as_mut() {
                    let item:netcatty_domain::models::Snippet=serde_json::from_value(serde_json::json!({
                        "id": uuid::Uuid::new_v4().to_string(),
                        "label": label,
                        "command": command,
                        "package": package_path.trim().trim_matches('/'),
                        "targets": [],
                        "tags": [],
                        "kind": if *is_script {"script"} else {"snippet"},
                    })).expect("valid new snippet");
                    match vault.create_snippet(item) {
                        Ok(()) => self.vault_subpages.snippets=vault.to_ui_subpages().snippets,
                        Err(error)=>{crate::chrome::overlays::toast_error(error.to_string(),None);return;}
                    }
                }
            }
        }
        if let SidePanelAction::AiManageChat(action)=action { self.manage_chat(action,window,cx); return; }
        if let SidePanelAction::AiHistoryFile{import}=action {self.choose_chat_history_file(import,None,window,cx);return;}
        if self.handle_history_action(&action,window,cx){cx.notify();return;}
        if self.handle_system_manager_action(&action, window, cx) {
            return;
        }
        // Dispatch live backend actions alongside immediate UI state updates
        let sp_ctrl = self.sidepanel_controller.clone();
        let active_sess = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx);
        let tokio = TokioRuntime::handle(cx);

        match &action {
            SidePanelAction::ThemeSelect(_) | SidePanelAction::ThemeResetSelection
            | SidePanelAction::ThemeSelectFont(_) | SidePanelAction::ThemeResetFontFamily
            | SidePanelAction::ThemeFontSizeDelta(_) | SidePanelAction::ThemeResetFontSize
            | SidePanelAction::ThemeSetFontWeight(_) | SidePanelAction::ThemeResetFontWeight
            | SidePanelAction::ThemeToggleFollowApp => {
                self.apply_terminal_appearance_action(&action, cx);
                return;
            }
            SidePanelAction::SystemToggleExpandTmux(name) => {
                let name = name.clone();
                self.side_panel_state.apply(action);
                if self.side_panel_state.system.expanded_tmux.contains(&name) {
                    self.load_tmux_details(&name, true, cx);
                }
                cx.notify();
                return;
            }
            SidePanelAction::SystemRefresh => {
                self.side_panel_state.apply(action);
                self.trigger_live_system_manager_refresh(cx);
                cx.notify();
                return;
            }
            SidePanelAction::SystemKillProcess(pid) => {
                if let (Some(ctrl), Some(sid)) = (sp_ctrl.clone(), active_sess.clone()) {
                    let pid = *pid;
                    tokio.spawn(async move {
                        let _ = ctrl.signal_process(&sid, pid, 15).await;
                    });
                }
            }
            SidePanelAction::SystemAttachTmux(name) => {
                self.open_tmux_terminal(name, None, window, cx);
                return;
            }
            SidePanelAction::SystemAttachTmuxWindow(name,index) => {
                self.open_tmux_terminal(name, Some(*index), window, cx);
                return;
            }
            SidePanelAction::SystemCreateTmuxSession(_) => {
                self.open_tmux_prompt(crate::chrome::side_panel::state::TmuxPrompt::NewSession, window, cx);
                return;
            }
            SidePanelAction::SystemKillTmux(name) => {
                self.open_tmux_prompt(crate::chrome::side_panel::state::TmuxPrompt::KillSession(name.clone()), window, cx);
                return;
            }
            SidePanelAction::SystemTmuxPrompt(prompt) => {
                self.open_tmux_prompt(prompt.clone(), window, cx);
                return;
            }
            SidePanelAction::SystemTmuxCancel => {
                self.side_panel_state.system.tmux_prompt = None;
                cx.notify();
                return;
            }
            SidePanelAction::SystemTmuxSnippetMode(mode) => {
                self.side_panel_state.system.tmux_snippet_mode=*mode;
                cx.notify();
                return;
            }
            SidePanelAction::SystemTmuxSelectSnippet(id) => {
                let system=&mut self.side_panel_state.system;
                if let Some(attempt)=system.source_attempt {
                    if let Some(selected)=system.tmux_snippets.iter().find(|s|s.id==*id) {
                        let name=format!("sp.tmux.{attempt}.name");
                        if crate::ui_bridge::UiInputRegistry::value(input_owner, &name,cx).trim().is_empty(){
                            crate::ui_bridge::UiInputRegistry::set_value(&name,&selected.name.chars().take(64).collect::<String>(),window,cx);
                        }
                        crate::ui_bridge::UiInputRegistry::set_value(&format!("sp.tmux.{attempt}.command"),&selected.code,window,cx);
                        system.tmux_selected_snippet=Some(id.clone());
                    }
                }
                cx.notify();
                return;
            }
            SidePanelAction::SystemTmuxSubmit => {
                self.submit_tmux_prompt(window,cx);
                return;
            }
            SidePanelAction::SystemToggleDockerContainer(id) => {
                if let (Some(ctrl), Some(sid)) = (sp_ctrl.clone(), active_sess.clone()) {
                    let running = self
                        .side_panel_state
                        .system
                        .docker_containers
                        .iter()
                        .find(|c| c.id == *id)
                        .is_some_and(|c| c.running);
                    let cid = id.clone();
                    tokio.spawn(async move {
                        let act = if running {
                            DockerAction::Stop
                        } else {
                            DockerAction::Start
                        };
                        let _ = ctrl.docker_action(&sid, &cid, act).await;
                    });
                }
            }
            SidePanelAction::SystemRestartDockerContainer(id) => {
                if let (Some(ctrl), Some(sid)) = (sp_ctrl.clone(), active_sess.clone()) {
                    let cid = id.clone();
                    tokio.spawn(async move {
                        let _ = ctrl.docker_action(&sid, &cid, DockerAction::Restart).await;
                    });
                }
            }
            SidePanelAction::SystemToggleService(unit) => {
                if let (Some(ctrl), Some(sid)) = (sp_ctrl.clone(), active_sess.clone()) {
                    let active = self
                        .side_panel_state
                        .system
                        .services
                        .iter()
                        .find(|s| s.unit == *unit)
                        .is_some_and(|s| s.active);
                    let unit = unit.clone();
                    tokio.spawn(async move {
                        let act = if active {
                            SystemdAction::Stop
                        } else {
                            SystemdAction::Start
                        };
                        let _ = ctrl.systemd_action(&sid, &unit, act).await;
                    });
                }
            }
            SidePanelAction::SystemRestartService(unit) => {
                if let (Some(ctrl), Some(sid)) = (sp_ctrl.clone(), active_sess.clone()) {
                    let unit = unit.clone();
                    tokio.spawn(async move {
                        let _ = ctrl
                            .systemd_action(&sid, &unit, SystemdAction::Restart)
                            .await;
                    });
                }
            }
            SidePanelAction::ScriptsOpenNewItem(crate::chrome::side_panel::state::ScriptsNewItemMode::Script) => {
                self.new_quick_script();cx.notify();return;
            }
            SidePanelAction::ScriptsRunSnippet(id) => {
                self.run_library_row(id, script_library::RunMode::Focused,window,cx);
                return;
            }
            SidePanelAction::ScriptsRowMenu(id,point) => {
                self.script_library.menu=Some((id.clone(),*point));cx.notify();return;
            }
            SidePanelAction::ScriptsDeleteSelected => {
                self.script_library.delete=self.side_panel_state.scripts.selected_snippet_ids.iter().cloned().collect();cx.notify();return;
            }
            SidePanelAction::ScriptsOpenNewItem(crate::chrome::side_panel::state::ScriptsNewItemMode::Snippet) => {
                self.new_library_command(String::new(), window, cx);return;
            }
            SidePanelAction::ScriptsStopRun(run_id) | SidePanelAction::ScriptsTogglePauseRun(run_id)
                if !self.side_panel_state.scripts.runs.iter().any(|run| {
                    run.id == *run_id && active_sess.as_ref().is_none_or(|sid| sid == &run.session_id)
                }) => return,
            SidePanelAction::ScriptsStopRun(run_id) => {
                if let Some(handle) = self.active_script_handles.remove(run_id) {
                    handle.stop();
                }
            }
            SidePanelAction::ScriptsTogglePauseRun(run_id) => {
                if let Some(handle) = self.active_script_handles.get(run_id) {
                    if handle.status() == TransportScriptRunStatus::Paused {
                        handle.resume();
                    } else {
                        handle.pause();
                    }
                }
            }
            SidePanelAction::ScriptsToggleRecord => {
                let Some(sid) = active_sess.as_deref() else { return };
                if let Some(steps) = self.script_recorder.stop(sid) {
                    let code = netcatty_transport::script_runner::steps_to_code(&steps, ScriptLanguage::JavaScript);
                    self.show_recording_save(code, window, cx);
                } else {
                    self.script_recorder.start(sid);
                }
                self.side_panel_state.scripts.recording = self.script_recorder.active(sid).is_some();
                cx.notify();
                return;
            }
            SidePanelAction::AiApproveToolCall(id) | SidePanelAction::AiDenyToolCall(id) => {
                crate::chrome::side_panel::ai_chat::decide_chat_approval(self.input_owner,
                    &self.side_panel_state.ai, id, matches!(action, SidePanelAction::AiApproveToolCall(_)), cx);
                return;
            }
            SidePanelAction::AiStopStreaming => {
                crate::chrome::side_panel::ai_chat::stop_chat_turn(self.input_owner, &self.side_panel_state.ai, cx);
                return;
            }
            SidePanelAction::AiSetPermissionMode(mode) => {
                if let Some(settings)=self.settings_runtime.as_mut() {
                    if let Err(e)=settings.update_settings(|s|s.ai.global_permission_mode=mode.setting().into()) {
                        toast_error(e.to_string(),None);
                        return;
                    }
                    cx.set_global(crate::chrome::side_panel::state::ChatPermissionChanged(settings.root_dir().into(),*mode));
                }
            }
            SidePanelAction::AiOpenSettings => {
                self.open_settings(window,cx);
                if let Some(handle)=self.settings_window(cx){crate::chrome::settings::show_settings_tab(handle,crate::chrome::settings::SettingsTab::Ai,cx);}
                return;
            }
            SidePanelAction::AiSendPromptChip(prompt) => {
                let screen = self.workspace_controller.screen_snapshot_for_workspace(&self.active_tab_id, 80, cx);
                let host = self.active_work_tab().map(|t| t.title.clone()).unwrap_or_default();
                let owner = self.input_owner;
                let state = self.side_panel_state.ai.clone();
                let prompt = prompt.clone();
                // Binding a turn reads the shell. Release this update first, retaining the clicked tab.
                cx.defer(move |cx| crate::chrome::side_panel::ai_chat::submit_chat_prompt(
                    owner, &prompt, &state, &host, screen.as_deref(), cx,
                ));
                return;
            }
            _ => {}
        }

        if let SidePanelAction::SetDock(dock) = &action {
            if let Some(settings) = &mut self.settings_runtime {
                if let Err(error) = settings.set_panel_position(dock.id()) {
                    toast_error(error.to_string(), None);
                }
            }
        }

        let browser_url_may_change = matches!(
            action,
            SidePanelAction::BrowserNavigateUrl(_)
                | SidePanelAction::BrowserOpenBookmark(_)
                | SidePanelAction::BrowserSelectTab(_)
                | SidePanelAction::BrowserNewTab
                | SidePanelAction::BrowserCloseTab(_)
                | SidePanelAction::BrowserBack
                | SidePanelAction::BrowserForward
        );
        let focus_blank = matches!(action, SidePanelAction::BrowserNewTab | SidePanelAction::BrowserCloseTab(_));
        let focus_page = matches!(action, SidePanelAction::BrowserSelectTab(_) |
            SidePanelAction::BrowserNavigateUrl(_) | SidePanelAction::BrowserOpenBookmark(_));
        let edit_toolbar = matches!(action,
            SidePanelAction::SetTabPlacement { .. } | SidePanelAction::MoveTab { .. }
                | SidePanelAction::ReorderTab { .. } | SidePanelAction::ResetTabLayout);
        let magnify = matches!(action, SidePanelAction::MagnifyPane(_));
        let restore = matches!(action, SidePanelAction::RestoreMagnifiedPane);
        self.side_panel_state.apply(action);
        if magnify && self.side_panel_magnified() {
            // A toolbar click can leave the hidden terminal receiving keystrokes.
            self.focus_handle.focus(window, cx);
        } else if restore {
            if let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id) {
                workspace.update(cx, |ws, cx| {
                    ws.request_restore_keyboard_focus();
                    cx.notify();
                });
            }
        }
        if edit_toolbar {
            if let Some(settings) = &mut self.settings_runtime {
                let value = self.side_panel_state.tab_layout.value();
                if let Err(err) = settings.update_local_ui(
                    crate::chrome::side_panel::state::TAB_LAYOUT_KEY, |saved| *saved = value,
                ) {
                    toast_error(err.to_string(), None);
                }
            }
        }

        if browser_url_may_change {
            self.sync_browser_address_input(window, cx);
            let panel = &self.side_panel_state.browser;
            self.host_browsers.live.focus_page = (focus_page && !panel.url.is_empty())
                .then(|| panel.active_tab_id.clone());
            if focus_blank && panel.url.is_empty() {
                self.handle_live_browser_action(&SidePanelAction::BrowserFocusAddress, window, cx);
            }
        }
        cx.notify();
    }

    // TerminalLayer.handleSwitchSidePanelTab selects a tool. Only the
    // dedicated toggle shortcuts close the dock on a second invocation.
    pub(super) fn open_toolbar_tool(&mut self, tool: SidePanelTool, cx: &mut Context<Self>) {
        if self.side_panel_state.open && self.side_panel_state.focused_tool() == Some(tool) {
            return;
        }
        self.release_forwarded_browser();
        self.side_panel_state.open_tool(tool);
        if tool == SidePanelTool::SystemManager {
            self.trigger_live_system_manager_refresh(cx);
        }
    }

    pub(super) fn handle_terminal_topbar_action(
        &mut self,
        action: TerminalTopbarAction,
        cx: &mut Context<Self>,
    ) {
        match action {
            TerminalTopbarAction::OpenScriptsPanel => self.open_toolbar_tool(SidePanelTool::Scripts, cx),
            TerminalTopbarAction::OpenSystemManager => self.open_toolbar_tool(SidePanelTool::SystemManager, cx),
            TerminalTopbarAction::ToggleSidePanel => {
                self.side_panel_state
                    .toggle_side_panel_for_tab(SidePanelTool::AiCatty);
            }
            TerminalTopbarAction::ReconnectSession => {
                let ws_id = self.active_tab_id.clone();
                if !self.reconnect_focused_terminal(&ws_id, cx) {
                    if let Some(tab) = self.tabs.iter().find(|t| t.id == ws_id).cloned() {
                        self.ensure_live_session_for_tab(&tab, cx);
                    }
                }
            }
            TerminalTopbarAction::DisconnectSession => {
                let ws_id = self.active_tab_id.clone();
                if let Some(sid) = self.workspace_controller.focused_session_id(&ws_id, cx) {
                    self.workspace_controller.sessions.disconnect_session(&sid, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn reset_vault_hosts_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work_editor_active {
            return;
        }
        match self.vault_aside {
            None => {}
            Some(VaultAsideKind::Host) => {
                if let Some(host_id) = self.aside_editing_host_id.clone() {
                    if self.find_host_with_group(&host_id).is_some() {
                        self.open_edit_host_aside(&host_id, window, cx);
                    } else {
                        self.set_vault_aside(None);
                    }
                } else if let Some(copy) = self.host_copy_draft.clone() {
                    self.open_host_copy_draft(copy, window, cx);
                } else {
                    self.open_new_host_aside(self.aside_protocol, window, cx);
                }
            }
            Some(VaultAsideKind::Group) => {
                let exists = self.aside_editing_group_path.as_deref().is_some_and(|path| {
                    let prefix = format!("{path}/");
                    self.groups
                        .iter()
                        .any(|g| g.path == path || g.path.starts_with(&prefix))
                        || self.vault_runtime.as_ref().is_some_and(|v| {
                            let p = v.payload();
                            p.custom_groups
                                .iter()
                                .any(|g| g == path || g.starts_with(&prefix))
                                || p.hosts
                                    .iter()
                                    .filter_map(|h| h.group.as_deref())
                                    .any(|g| g == path || g.starts_with(&prefix))
                        })
                });
                if let Some(path) = self.aside_editing_group_path.clone().filter(|_| exists) {
                    self.open_group_form(&path, window, cx);
                } else {
                    self.set_vault_aside(None);
                }
            }
            Some(VaultAsideKind::LocalShell) => {
                if let Some(host_id) = self.aside_editing_host_id.clone() {
                    if let Some(saved) = self
                        .vault_runtime
                        .as_ref()
                        .and_then(|v| v.find_domain_host(&host_id))
                        .cloned()
                    {
                        self.open_device_form(&saved, window, cx);
                    } else {
                        self.set_vault_aside(None);
                    }
                } else if let Some(copy) = self.host_copy_draft.clone() {
                    self.open_host_copy_draft(copy, window, cx);
                } else {
                    self.open_new_local_shell_aside(window, cx);
                }
            }
            Some(VaultAsideKind::Serial) => {
                if let Some(host_id) = self.aside_editing_host_id.clone() {
                    if let Some(saved) = self
                        .vault_runtime
                        .as_ref()
                        .and_then(|v| v.find_domain_host(&host_id))
                        .cloned()
                    {
                        self.open_device_form(&saved, window, cx);
                    } else {
                        self.set_vault_aside(None);
                    }
                } else if let Some(copy) = self.host_copy_draft.clone() {
                    self.open_host_copy_draft(copy, window, cx);
                } else {
                    self.open_new_serial_form(window, cx);
                }
            }
        }
    }

    pub(super) fn close_vault_subpage_transient_state(
        &mut self,
        previous: VaultNavSection,
        cx: &mut Context<Self>,
    ) {
        match previous {
            VaultNavSection::Keychain => {
                let page = &mut self.vault_subpages.keychain;
                page.apply(KeychainAction::CloseAside);
                page.apply(KeychainAction::ClosePopovers);
                page.pending_delete = None;
                page.key_private_pems.clear();
                page.copied_key_id = None;
                page.status_banner = None;
                page.export_host = None;
                page.export_advanced_open = false;
                page.export_location = ".ssh".into();
                page.export_filename = "authorized_keys".into();
                page.export_script = crate::chrome::vault::keychain::DEFAULT_EXPORT_SCRIPT.into();
                page.draft_import_label.clear();
                page.draft_import_private_key.clear();
                page.draft_import_public_key.clear();
                page.draft_import_certificate.clear();
                page.draft_import_save_passphrase = false;
                page.draft_edit_save_passphrase = false;
                page.search_query.clear();
                page.search_rev = page.search_rev.wrapping_add(1);
                page.form_rev = page.form_rev.wrapping_add(1);
                crate::chrome::vault::keychain::clear_keychain_form(self.input_owner, cx);
                UiInputRegistry::remove_prefix(self.input_owner, "vault.keychain.search.", cx);
            }
            VaultNavSection::Proxies => {
                use crate::chrome::vault::proxies::ProxiesAction;
                let page = &mut self.vault_subpages.proxies;
                page.apply(ProxiesAction::CloseAside);
                page.apply(ProxiesAction::ClosePopovers);
                page.apply(ProxiesAction::CancelDelete);
                page.draft_identity_id = None;
                page.draft_global_default = false;
                page.search_query.clear();
                page.search_rev = page.search_rev.wrapping_add(1);
                page.form_rev = page.form_rev.wrapping_add(1);
                UiInputRegistry::remove_prefix(self.input_owner, "vault.proxies.form.", cx);
                UiInputRegistry::remove_prefix(self.input_owner, "vault.proxies.search.", cx);
            }
            VaultNavSection::PortForwarding => {
                let page = &mut self.vault_subpages.port_forwarding;
                page.apply(PortForwardAction::CloseAside);
                page.apply(PortForwardAction::ClosePopovers);
                page.apply(PortForwardAction::CancelDelete);
                page.form_error = None;
                page.wizard_step = 0;
                page.new_menu_open = false;
                page.list_menu = None;
                page.search_query.clear();
                page.search_rev = page.search_rev.wrapping_add(1);
                page.form_rev = page.form_rev.wrapping_add(1);
                UiInputRegistry::remove_prefix(self.input_owner, "vault.pf.form.", cx);
                UiInputRegistry::remove_prefix(self.input_owner, "vault.pf.search.", cx);
            }
            VaultNavSection::Scripts => {
                self.vault_subpages.snippets.close_transient_on_leave();
                for prefix in [
                    "vault.snippets.edit.",
                    "vault.snippets.runvar.",
                    "vault.snippets.newpkg.",
                    "vault.snippets.renamepkg.",
                ] {
                    UiInputRegistry::remove_prefix(self.input_owner, prefix, cx);
                }
            }
            VaultNavSection::Hosts
            | VaultNavSection::Notes
            | VaultNavSection::KnownHosts
            | VaultNavSection::Logs => {}
        }
    }

}
