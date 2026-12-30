use super::*;

impl NetcattyShell {
    pub(super) fn start_local_tab(&mut self,chosen:Option<netcatty_transport::LocalShellInfo>,cx:&mut Context<Self>){
        self.start_local_tab_in(chosen, None, cx);
    }

    #[cfg(any(windows, test))]
    pub(crate) fn open_explorer_requests(&mut self, requests: &[crate::explorer::requests::Request], cx:&mut Context<Self>)->bool {
        if !requests.is_empty() {
            self.cancel_startup_landing();
        }
        if self.app_locked { return false; }
        for request in requests.iter().filter(|r| r.valid()) {
            let chosen = request.shell.as_ref().and_then(|name| {
                // Never treat a queued string as a shell command or arbitrary executable.
                crate::runtime::local_shell::switcher_shells(self.settings_runtime.as_ref())
                    .into_iter().find(|s| &s.id==name || s.path.eq_ignore_ascii_case(name))
            });
            if chosen.is_none() && request.path.is_none() { continue; }
            self.start_local_tab_in(chosen, request.path.clone(), cx);
        }
        true
    }

    fn start_local_tab_in(&mut self, chosen: Option<netcatty_transport::LocalShellInfo>, directory: Option<std::path::PathBuf>, cx: &mut Context<Self>) {
        if self.app_locked {
            return;
        }
        self.top_bar_popover = None;
        self.next_id_seq += 1;
        let id = format!("tab-local-{}", self.next_id_seq);
        let title=chosen.as_ref().map(|s|s.name.clone()).unwrap_or_else(||"Local Terminal".to_owned());
        if let Some(shell)=chosen{
            let mut config=LocalPtyConfig::default();
            crate::runtime::local_shell::configure(&mut config,None,self.settings_runtime.as_ref());
            self.local_sessions.insert(id.clone(),netcatty_domain::models::settings::RestoredLocalShell{
                local_shell:Some(shell.path),local_shell_args:Some(shell.args),local_shell_name:Some(shell.name),
                local_start_dir:directory.or(config.cwd).map(|p|p.to_string_lossy().into_owned()),..Default::default()
            });
        } else if let Some(directory) = directory {
            let mut config=LocalPtyConfig::default();
            crate::runtime::local_shell::configure(&mut config,None,self.settings_runtime.as_ref());
            if let Some(target)=config.launch_target.as_mut() {
                target.directory=Some(directory.to_string_lossy().into_owned());
            }
            config.cwd=Some(directory);
            self.local_sessions.insert(id.clone(),crate::runtime::local_shell::snapshot(&config));
        }
        let tab = WorkTabItem {
            id: id.clone(),
            title,
            kind: WorkTabKind::Local,
            distro: None,
            host_id: None,
            address: Some("local".into()),
            status: SessionStatus::Connecting,
        };
        // Unordered tabs follow Electron's session, workspace, replay sequence.
        let index = self.tabs.iter().position(|t| {
            (self.workspace_tab_ids.contains(&t.id) || t.kind == WorkTabKind::Log)
                && !self.tab_order.contains(&t.id)
        }).unwrap_or(self.tabs.len());
        self.tabs.insert(index, tab.clone());
        self.set_active_tab_id(id);
        self.ensure_live_session_for_tab(&tab, cx);
        self.persist_session_tabs(cx);
        cx.notify();
    }

    pub(super) fn on_close_active_tab_action(
        &mut self,
        _: &CloseActiveTabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let has_open_dialog = self.has_open_closeable_dialog();
        let active = self.active_tab_id.as_str();
        let editor_tab_ids: Vec<&str> = self
            .editor_state
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        let is_editor = active
            .strip_prefix(EDITOR_TAB_ID_PREFIX)
            .is_some_and(|id| editor_tab_ids.contains(&id) || !id.is_empty());
        let is_log = self
            .tabs
            .iter()
            .any(|t| t.id == active && t.kind == WorkTabKind::Log);
        let is_work = self.tabs.iter().any(|t| t.id == active);
        let intent = resolve_window_command_close_intent(WindowCommandCloseInput {
            active_tab_id: (!active.is_empty()).then_some(active),
            is_editor_tab: is_editor,
            is_work_tab: is_work && !is_log,
            is_log_view_tab: is_log,
            close_tab_shortcut_enabled: true,
            has_open_dialog,
        });
        match intent {
            WindowCommandCloseIntent::ForwardShortcut => {}
            WindowCommandCloseIntent::CloseDialog => {
                if self.quick_connect.open {
                    self.handle_quick_wizard(OverlayAction::QuickConnectClose, window, cx);
                } else {
                    self.on_dismiss_overlay_action(&DismissOverlayAction, window, cx);
                }
                cx.notify();
            }
            WindowCommandCloseIntent::CloseTab => {
                if let Some(id) = self.active_tab_id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
                    self.handle_editor_action(EditorAction::RequestCloseTab(id.to_owned()), cx);
                    return;
                }
                let current = self.active_tab_id.clone();
                self.request_work_tab_close(current, window, cx);
                cx.notify();
            }
            WindowCommandCloseIntent::CloseLogView(tab_id) => {
                self.request_work_tab_close(tab_id, window, cx);
                cx.notify();
            }
            WindowCommandCloseIntent::CloseWindow => {
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        if super::tray::should_close_shell(window, cx) {
                            window.remove_window();
                        }
                    });
                });
            }
        }
    }

    fn has_open_closeable_dialog(&self) -> bool {
        self.quick_switcher_open
            || self.quick_connect.open
            || self.workspace_add_dialog.is_some()
            || self.vault_modal.is_some()
            || self.protocol_dialog.is_some()
            || self.pending_delete_hosts.is_some()
            || self.host_probe.is_some()
            || self.paste_confirmation.is_some()
            || self.pending_quit_transfers_count.is_some()
            || self.sftp_state.close_pause.is_some()
            || self.sftp_state.visible_modal().is_some()
            || self.port_auth.visible_modal().is_some()
            || self.host_probe_auth.visible_modal().is_some()
            || self.editor_state.modal.is_some()
            || self.editor_state.file_opener.is_some()
            || self.vault_subpages.notes.delete_target.is_some()
            || self.vault_subpages.keychain.pending_delete.is_some()
    }

    pub(super) fn switch_to_shortcut_slot(&mut self, slot: usize, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::WindowExt as _;
        if self.app_locked || self.has_open_closeable_dialog() || window.has_active_dialog(cx)
            || self.editor_state.unsaved_prompt.pending.is_some()
        {
            return;
        }
        let prefs = cx.global::<crate::chrome::vault::HostListPreferences>();
        let targets = crate::chrome::top_tabs::shortcut_tabs(
            self.ordered_work_tab_ids().iter().map(String::as_str),
            prefs.shell_only_tab_numbers, prefs.show_sftp_tab,
        );
        if let Some(target_id) = slot.checked_sub(1).and_then(|i| targets.get(i)).cloned() {
            self.select_tab(target_id, window, cx);
        }
    }

    pub(super) fn on_split_action(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        if self.app_locked {
            return;
        }
        if self.active_tab_id == VAULT_TAB_ID || self.active_tab_id == SFTP_TAB_ID {
            return;
        }
        let ws_id = self.active_tab_id.clone();
        if self.workspace_controller.get_workspace(&ws_id).is_some() {
            let Some(focused) = self.workspace_controller.focused_session_id(&ws_id, cx) else {
                return;
            };
            self.split_terminal_session(&focused, horizontal, cx);
            return;
        }
        if self.side_panel_state.open {
            let dir = if horizontal {
                SplitDirection::Horizontal
            } else {
                SplitDirection::Vertical
            };
            self.side_panel_state.apply(SidePanelAction::SplitPane(dir));
        } else {
            self.side_panel_state.open_tool(if horizontal {
                SidePanelTool::Sftp
            } else {
                SidePanelTool::Scripts
            });
        }
        cx.notify();
    }

    pub(super) fn split_terminal_session(&mut self, sid: &str, horizontal: bool, cx: &mut Context<Self>) {
        if self.app_locked {
            return;
        }
        let Some(workspace) = self.workspace_controller.workspace_for_session(sid, cx) else {
            return;
        };
        let workspace = workspace.to_owned();
        let sid = sid.to_owned();
        let capture = self.capture_ssh_directories(std::slice::from_ref(&sid), cx);
        capture.in_shell(self, cx, move |shell, mut dirs, cx| {
            let cwd = dirs.remove(&sid);
            shell.split_terminal_from(&workspace, &sid, horizontal, cwd, cx);
        });
    }

    pub(super) fn split_terminal_from(
        &mut self,
        ws_id: &str,
        focused: &str,
        horizontal: bool,
        inherited_dir: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let Some(workspace) = self.workspace_controller.get_workspace(ws_id) else {
            return;
        };
        if !workspace.read(cx).panes.contains_key(focused) {
            return;
        }
        let new_sid = format!("sess-split-{}", uuid::Uuid::new_v4());
        let Some(source) = self.workspace_controller.sessions.get_session(focused) else {
            return;
        };
        let source = source.read(cx);
        let Some(spec) =
            self.cloned_pane_for_workspace(ws_id, focused, TerminalCopyAction::Copy, cx)
        else {
            return;
        };
        let inherited_dir = inherited_dir.filter(|_| matches!(spec, TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Local(_)));
        let host_id = source.host_id.clone();
        let label = source.label.clone();
        let address = source.address.clone();
        let inherited_size = source.session_font_size;
        let network_target = source.network_target.clone();
        let ssh_transport = source.ssh_transport.clone();
        let ephemeral_host = source.ephemeral_host;
        let dir = if horizontal {
            TermSplitDirection::Horizontal
        } else {
            TermSplitDirection::Vertical
        };
        let theme = self.current_terminal_theme(cx);
        let split_host = host_id
            .as_deref()
            .and_then(|id| self.resolved_session_host(ws_id, id));
        let split_config = self.terminal_config_for_host(split_host.as_ref(), cx);
        workspace.update(cx, |ws, cx| ws.set_focused(focused.to_owned(), cx));
        let sid = self.workspace_controller.split_focused_pane(
            ws_id,
            new_sid,
            label,
            address,
            spec,
            dir,
            Some(theme),
            split_config,
            cx,
        );
        if let Some(id) = sid {
            // Electron replaces a standalone session with a new, unordered workspace.
            // We keep its ID, so retire only the old session's position.
            if self.workspace_tab_ids.insert(ws_id.to_owned()) {
                self.tab_order.retain(|id| id != ws_id);
                if let Some(index) = self.tabs.iter().position(|t| t.id == ws_id) {
                    let tab = self.tabs.remove(index);
                    let before_logs = self.tabs.iter().position(|t| {
                        t.kind == WorkTabKind::Log && !self.tab_order.contains(&t.id)
                    }).unwrap_or(self.tabs.len());
                    self.tabs.insert(before_logs, tab);
                }
            }
            if let Some(new) = self.workspace_controller.sessions.get_session(&id) {
                self.apply_host_appearance(&new, split_host.as_ref(), cx);
                new.update(cx, |s, cx| {
                    s.session_font_size = inherited_size;
                    s.network_target = network_target;
                    s.ssh_transport = ssh_transport;
                    s.ephemeral_host = ephemeral_host;
                    s.pending_initial_cwd = inherited_dir;
                    cx.notify();
                });
            }
            if let Some(mut tab) = self.tabs.iter().find(|t| t.id == ws_id).cloned() {
                tab.host_id = host_id;
                self.bind_terminal_tab(&tab, &id, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn owning_tab_for_session(&self, session_id: &str, cx: &App) -> Option<String> {
        self.workspace_controller
            .workspace_for_session(session_id, cx)
            .map(str::to_owned)
            .or_else(|| {
                self.tabs
                    .iter()
                    .find(|tab| format!("sess-{}", tab.id) == session_id)
                    .map(|tab| tab.id.clone())
            })
    }

    pub(super) fn prune_stale_session_activity(&mut self) {
        let sessions = &self.workspace_controller.sessions;
        self.session_activity
            .retain(|sid| sessions.get_session(sid).is_some());
    }

    pub(super) fn clear_tab_session_activity(&mut self, tab_id: &str, cx: &App) {
        if self.session_activity.is_empty() {
            return;
        }
        if let Some(ws) = self.workspace_controller.get_workspace(tab_id) {
            for sid in ws.read(cx).panes.keys() {
                self.session_activity.remove(sid);
            }
        }
        self.session_activity.remove(&format!("sess-{tab_id}"));
        self.prune_stale_session_activity();
    }

    pub(super) fn mark_session_activity(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(tab_id) = self.owning_tab_for_session(session_id, cx) else {
            return;
        };
        if self.active_tab_id == tab_id || self.terminal_popups.is_moved_tab(&tab_id) {
            return;
        }
        if self.session_activity.insert(session_id.to_owned()) {
            cx.notify();
        }
    }

    pub(super) fn tab_has_session_activity(&self, tab_id: &str, cx: &App) -> bool {
        if self.session_activity.is_empty() {
            return false;
        }
        if let Some(ws) = self.workspace_controller.get_workspace(tab_id) {
            return ws
                .read(cx)
                .panes
                .keys()
                .any(|sid| self.session_activity.contains(sid));
        }
        self.session_activity.contains(&format!("sess-{tab_id}"))
    }

    pub(super) fn handle_osc_notification(
        &mut self,
        session_id: &str,
        note: netcatty_terminal::OscNotification,
        mode: netcatty_terminal::OscNotificationMode,
        pane_focused_in_active_window: bool,
        active_window: Option<gpui_kit::WindowId>,
        cx: &mut Context<Self>,
    ) {
        if mode == netcatty_terminal::OscNotificationMode::Off {
            return;
        }
        self.mark_session_activity(session_id, cx);
        if self.app_locked {
            return;
        }
        let tab_id = self.owning_tab_for_session(session_id, cx);
        let popup_window = tab_id
            .as_deref()
            .and_then(|tid| self.terminal_popups.moved_tab_handle(tid))
            .or_else(|| {
                self.terminal_popups
                    .get_by_attach_session(session_id)
                    .and_then(|popup| popup.handle)
            })
            .map(|h| h.window_id());
        let window_focused = active_window.is_some();
        let session_focused = if let Some(popup_id) = popup_window {
            active_window == Some(popup_id) && pane_focused_in_active_window
        } else {
            let main_active = active_window == Some(self.input_owner);
            let tab_active = tab_id.as_deref() == Some(self.active_tab_id.as_str());
            let pane_focused = tab_id.as_deref().is_some_and(|tid| {
                self.workspace_controller
                    .focused_session_id(tid, cx)
                    .as_deref()
                    == Some(session_id)
            });
            main_active && tab_active && pane_focused && pane_focused_in_active_window
        };
        if !netcatty_terminal::should_show_osc_desktop_notification(
            mode,
            window_focused,
            session_focused,
        ) {
            return;
        }
        if !self
            .osc_notification_limiter
            .allow(session_id, std::time::Instant::now())
        {
            return;
        }
        let fallback = self
            .workspace_controller
            .sessions
            .get_session(session_id)
            .map(|s| s.read(cx).display_title(cx).to_owned())
            .unwrap_or_default();
        let (title, body) =
            netcatty_terminal::resolve_osc_notification_presentation(&note, &fallback);
        let (toast_title, toast_msg) = if body.is_empty() {
            (None, title.clone())
        } else {
            (Some(title.clone()), body.clone())
        };
        ToastHub::global().push(
            crate::chrome::overlays::ToastKind::Info,
            toast_msg,
            toast_title,
            None,
            None,
            None,
        );
        #[cfg(windows)]
        if windows_osc::enabled(cx) {
            self.show_windows_osc(session_id, &title, &body, cx);
        }
        #[cfg(target_os = "macos")]
        {
            // Keep the session display title (potentially user@host) inside the app.
            let (headline, text) = netcatty_terminal::resolve_osc_notification_presentation(&note, "Netcatty");
            self.show_macos_osc(session_id, &headline, &text, cx);
        }
        #[cfg(all(target_os = "linux", not(test)))]
        if !window_focused {
            let xid = self.x11_window_id;
            std::thread::spawn(move || {
                if let Some(xid) = xid {
                    let _ = crate::main_window::set_x11_urgency_hint(xid, true);
                }
                let _ = std::process::Command::new("notify-send")
                    .arg("--")
                    .arg(&title)
                    .arg(&body)
                    .status();
            });
        }
        cx.notify();
    }

    pub(super) fn open_terminal_url(
        &mut self,
        session_id: &str,
        url: String,
        open_internal: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Ok(normalized) = netcatty_transport::host_browser::normalize_browser_url(&url) else {
            return;
        };
        let can_internal = open_internal
            && !self.app_locked
            && self
                .workspace_controller
                .sessions
                .get_session(session_id)
                .is_some_and(|s| {
                    let s = s.read(cx);
                    netcatty_terminal::toolbar_item_available_for_host(
                        TerminalToolbarItem::Browser,
                        &s.protocol,
                        s.host_id.as_deref(),
                    )
                });
        if can_internal {
            if let Some(tab_id) = self.owning_tab_for_session(session_id, cx) {
                if !self.terminal_popups.is_moved_tab(&tab_id) && self.active_tab_id != tab_id {
                    self.set_active_tab_id(tab_id);
                }
            }
            self.open_terminal_file_tool(session_id, TerminalToolbarItem::Browser, cx);
            if let Some(window) = window {
                self.select_browser_session(window, cx);
                if !self.side_panel_state.browser.url.is_empty()
                    && self.side_panel_state.browser.url != normalized
                {
                    self.side_panel_state.apply(SidePanelAction::BrowserNewTab);
                }
                self.side_panel_state
                    .apply(SidePanelAction::BrowserNavigateUrl(normalized));
                self.sync_browser_address_input(window, cx);
            } else {
                if !self.side_panel_state.browser.url.is_empty()
                    && self.side_panel_state.browser.url != normalized
                {
                    self.side_panel_state.apply(SidePanelAction::BrowserNewTab);
                }
                self.side_panel_state
                    .apply(SidePanelAction::BrowserNavigateUrl(normalized));
            }
            cx.notify();
            return;
        }
        let open_result = if let Some(opener) = &self.open_external_url {
            opener(&normalized)
        } else {
            open::that_detached(&normalized)
        };
        if let Err(error) = open_result {
            toast_error(error.to_string(), None);
        }
    }



    fn visible_vault_search(&self, window: &Window, cx: &App) -> Option<Entity<InputState>> {
        use crate::chrome::vault::{keychain::KEYCHAIN_SEARCH_PREFIX, proxies::PROXIES_SEARCH_PREFIX};
        let input = match self.vault_nav_section {
            VaultNavSection::Hosts => self.vault_search_input.clone(),
            VaultNavSection::Keychain => UiInputRegistry::input(
                self.input_owner,
                &format!("{KEYCHAIN_SEARCH_PREFIX}{}", self.vault_subpages.keychain.search_rev),
                cx,
            )?,
            VaultNavSection::Proxies => UiInputRegistry::input(
                self.input_owner,
                &format!("{PROXIES_SEARCH_PREFIX}{}", self.vault_subpages.proxies.search_rev),
                cx,
            )?,
            _ => return None,
        };
        input.read(cx).focus_handle(cx).is_rendered(window).then_some(input)
    }

    pub(super) fn on_search_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Settings are published after startup key registration and can change live.
        // Let focused children (notably file search) handle the chord first.
        let Some(bindings) = cx.try_global::<netcatty_terminal::input::font_zoom::Bindings>() else {
            return;
        };
        if self.app_locked || window.default_prevented()
            || bindings.menu_scheme == netcatty_ui::prelude::NcHotkeyScheme::Disabled
            || bindings.application_action(&bindings.event_chord(&event.keystroke, window.modifiers().shift)) != Some("search-terminal")
            || window.context_stack().iter().any(|ctx| {
                ctx.primary().is_some_and(|e| matches!(e.key.as_ref(), "NetcattyTerminalCanvas" | "NetcattyTerminalSearch"))
                    || ctx.secondary().any(|e| e.key.as_ref() == "remote_desktop_capture")
            })
        {
            return;
        }
        if self.active_tab_id == VAULT_TAB_ID {
            let Some(input) = self.visible_vault_search(window, cx) else { return };
            input.update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.set_quick_switcher_open(true, window, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn on_dismiss_overlay_action(
        &mut self,
        _: &DismissOverlayAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        if self.app_locked { return; }
        if self.sftp_state.close_pause.is_some() {
            self.cancel_transfer_close(cx);
            return;
        }
        if self.vault_subpages.notes.delete_target.is_some() {
            self.apply_notes_io_action(&crate::chrome::vault::notes::NotesAction::CancelDelete, window, cx);
            return;
        }
        if self.quick_connect.open {
            if self.quick_connect.handle_escape_child_menus() {
                self.restore_quick_identity_label(window, cx);
                cx.notify();
            }
            return;
        }
        if let Some(menu) = self.tab_context_menu.take() {
            menu.focus.restore(window, cx);
            cx.notify();
            return;
        }
        if !self.quick_switcher_open && self.workspace_add_dialog.is_some() {
            self.close_workspace_add_picker(window, cx);
            return;
        }
        if self.log_replays.get(&self.active_tab_id).is_some_and(|r|r.playback.fullscreen) {
            self.handle_desktop_playback(crate::chrome::vault::logs::desktop::Action::Fullscreen,window,cx);
            return;
        }
        if let Some(probe) = self.host_probe.as_ref() {
            if matches!(&probe.key_prompt, Some(netcatty_terminal::TerminalPrompt::HostKeyVerify { .. }))
                || matches!(self.host_probe_auth.visible_modal(), Some(SftpModalState::HostKeyVerification { .. })) {
                return;
            }
            self.cancel_host_probe();
            cx.notify();
            return;
        }
        if self.cancel_vault_name(cx){return;}
        if let Some((ids,multi))=self.vault_host_viewport.marquee.cancel(){
            self.vault_selected_hosts=ids; self.vault_multi_select=multi; cx.notify(); return;
        }
        if self.protocol_dialog.take().is_some(){cx.notify();return;}
        let mut changed = false;
        if self.quick_switcher_open {
            self.set_quick_switcher_open(false, window, cx);
            changed = true;
        }
        if self.top_bar_popover.take().is_some() {
            self.quick_controls.dismiss(window, cx);
            changed = true;
        }
        if self.host_context_menu.take().is_some() {
            changed = true;
        }
        if self.vault_dropdown.is_some() {
            self.cancel_tag_edit();
            self.close_vault_menu(window, cx);
            changed = true;
        }
        if let Some(modal) = self.vault_modal.take() {
            if modal == VaultModal::Import {
                self.vault_import_request = None;
                self.plugin_import = None;
            }
            changed = true;
        }
        if self.pending_delete_hosts.take().is_some() {
            changed = true;
        }
        if HostTreeUiState::close_popovers(self.input_owner, cx) {
            changed = true;
        }
        if VaultNavSidebarPrefs::close_popover(self.input_owner, cx) {
            changed = true;
        }
        if self.host_editor_visible() && HostAsideInteractiveState::close_open_menu(input_owner, cx) {
            changed = true;
        }
        if self.vault_subpages.close_all_popovers() {
            changed = true;
        }
        if self.side_panel_state.toolbar_popover.take().is_some() {
            changed = true;
        }
        if self.side_panel_state.system.tab_customize.take().is_some() {
            changed = true;
        }
        if self.side_panel_state.system.tab_overflow_open {
            self.side_panel_state.system.tab_overflow_open = false;
            changed = true;
        }
        if crate::chrome::side_panel::theme_panel::ThemePanelUiState::dismiss_for_window(window,cx) {
            changed = true;
        }
        // Close nested popovers/menus first without immediately dismissing the host aside (`shell-324`).
        if changed {
            cx.notify();
            return;
        }
        // Only handle Escape still owned by the shell, never an input or another focus scope.
        if self.active_tab_id == VAULT_TAB_ID
            && self.vault_nav_section == VaultNavSection::Keychain
            && self.focus_handle.is_focused(window)
            && matches!(self.vault_subpages.keychain.aside, Some(crate::chrome::vault::keychain::KeychainAside::Generate))
            && self.vault_subpages.keychain.software_request.is_some()
            && self.vault_subpages.keychain.pending_delete.is_none()
            && self.vault_subpages.keychain.export_picker.is_none()
            && self.pending_quit_transfers_count.is_none()
            && self.paste_confirmation.is_none()
            && self.port_auth.visible_modal().is_none()
            && self.host_probe_auth.visible_modal().is_none()
            && self.sftp_state.visible_modal().is_none()
            && self.editor_state.modal.is_none()
            && self.editor_state.file_opener.is_none()
        {
            self.handle_vault_action(
                VaultAction::Subpage(VaultSubpageAction::Keychain(KeychainAction::CloseAside)),
                window,
                cx,
            );
            return;
        }
        if self.active_tab_id == SFTP_TAB_ID && self.sftp_state.visible_modal().is_none() {
            use crate::chrome::sftp::state::SftpPopover;
            match self.sftp_state.active_popover {
                Some(SftpPopover::Encoding(side) | SftpPopover::TextEncoding(side)) => {
                    self.handle_sftp_action(SftpAction::TogglePopover(SftpPopover::More(side)), cx);
                    return;
                }
                Some(SftpPopover::More(_)) => return self.handle_sftp_action(SftpAction::ClosePopover, cx),
                _ => {}
            }
        }
        if self.dismiss_snippets_or_script_overlays(window, cx) {
            return;
        }
        if let Some(sid) = self.workspace_controller.focused_session_id(&self.active_tab_id, cx) {
            if let Some(session) = self.workspace_controller.sessions.get_session(&sid) {
                let prompt = session.update(cx, |s, cx| {
                    let taken = s.zmodem_overwrite.take();
                    if taken.is_some() {
                        cx.notify();
                    }
                    taken
                });
                if let Some(prompt) = prompt {
                    (prompt.respond)(netcatty_terminal::engine::ZmodemOverwriteAction::Cancel, false);
                    cx.notify();
                    return;
                }
            }
        }
        // Let child controls and transient menus consume Escape first.
        if self.side_panel_magnified()
            && self.tabs.iter().any(|tab| tab.id == self.active_tab_id)
            && !self.has_open_closeable_dialog()
        {
            self.handle_side_panel_action(SidePanelAction::RestoreMagnifiedPane, window, cx);
        }
    }
}

impl Focusable for NetcattyShell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Resolution result for `Cmd/Ctrl+W` (`windowCommandClose.ts`, `10e1-008`, `10e1-009`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WindowCommandCloseIntent {
    ForwardShortcut,
    CloseDialog,
    CloseTab,
    CloseLogView(String),
    CloseWindow,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowCommandCloseInput<'a> {
    pub active_tab_id: Option<&'a str>,
    pub is_editor_tab: bool,
    pub is_work_tab: bool,
    pub is_log_view_tab: bool,
    pub close_tab_shortcut_enabled: bool,
    pub has_open_dialog: bool,
}

/// Pure resolver ported 1:1 from `application/state/windowCommandClose.ts`.
pub(crate) fn resolve_window_command_close_intent(
    input: WindowCommandCloseInput<'_>,
) -> WindowCommandCloseIntent {
    if !input.close_tab_shortcut_enabled {
        return WindowCommandCloseIntent::ForwardShortcut;
    }
    if input.has_open_dialog {
        return WindowCommandCloseIntent::CloseDialog;
    }
    let Some(active) = input.active_tab_id else {
        return WindowCommandCloseIntent::CloseWindow;
    };
    if input.is_editor_tab || input.is_work_tab {
        return WindowCommandCloseIntent::CloseTab;
    }
    if input.is_log_view_tab {
        return WindowCommandCloseIntent::CloseLogView(active.to_string());
    }
    if active == VAULT_TAB_ID || active == SFTP_TAB_ID {
        return WindowCommandCloseIntent::CloseWindow;
    }
    WindowCommandCloseIntent::CloseWindow
}

#[cfg(test)]
mod window_command_close_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn resolves_dialog_tab_log_and_window_close_intents_matching_electron() {
        // Disabled shortcut forwards instead of closing.
        assert_eq!(
            resolve_window_command_close_intent(WindowCommandCloseInput {
                active_tab_id: Some("tab-1"),
                is_editor_tab: false,
                is_work_tab: true,
                is_log_view_tab: false,
                close_tab_shortcut_enabled: false,
                has_open_dialog: true,
            }),
            WindowCommandCloseIntent::ForwardShortcut
        );
        // Open dialog wins over closing the active tab or window (`10e1-009`).
        assert_eq!(
            resolve_window_command_close_intent(WindowCommandCloseInput {
                active_tab_id: Some("tab-1"),
                is_editor_tab: false,
                is_work_tab: true,
                is_log_view_tab: false,
                close_tab_shortcut_enabled: true,
                has_open_dialog: true,
            }),
            WindowCommandCloseIntent::CloseDialog
        );
        // Vault and SFTP tabs request window close (`10e1-008`).
        for static_tab in [VAULT_TAB_ID, SFTP_TAB_ID] {
            assert_eq!(
                resolve_window_command_close_intent(WindowCommandCloseInput {
                    active_tab_id: Some(static_tab),
                    is_editor_tab: false,
                    is_work_tab: false,
                    is_log_view_tab: false,
                    close_tab_shortcut_enabled: true,
                    has_open_dialog: false,
                }),
                WindowCommandCloseIntent::CloseWindow
            );
        }
        // Editor and work tabs close only the active tab.
        assert_eq!(
            resolve_window_command_close_intent(WindowCommandCloseInput {
                active_tab_id: Some("editor:file-1"),
                is_editor_tab: true,
                is_work_tab: false,
                is_log_view_tab: false,
                close_tab_shortcut_enabled: true,
                has_open_dialog: false,
            }),
            WindowCommandCloseIntent::CloseTab
        );
        assert_eq!(
            resolve_window_command_close_intent(WindowCommandCloseInput {
                active_tab_id: Some("log-1"),
                is_editor_tab: false,
                is_work_tab: false,
                is_log_view_tab: true,
                close_tab_shortcut_enabled: true,
                has_open_dialog: false,
            }),
            WindowCommandCloseIntent::CloseLogView("log-1".into())
        );
    }
}


#[cfg(all(test, feature = "ui-tests"))]
#[path = "explorer_tests.rs"]
mod explorer_tests;

#[cfg(all(test, feature = "ui-tests"))]
#[path = "vault_search_tests.rs"]
mod vault_search_tests;
