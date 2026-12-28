use super::*;

#[cfg(all(test, feature = "ui-tests", unix))]
mod desktop_row_tests;

impl NetcattyShell {
    pub(super) fn handle_top_tabs_action(
        &mut self,
        action: TopTabsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_owner = window.window_handle().window_id();
        self.tab_context_menu = None;
        self.host_context_menu = None;
        match action {
            TopTabsAction::ToggleSidebar => {
                self.toggle_sidebar(window, cx);
                return;
            }
            TopTabsAction::AppendHost { workspace_id, host_id } => {
                // Revalidate on release. Both the workspace and saved host can
                // disappear while dragging.
                if self.app_locked || self.app_lock_runtime.read(cx).is_locked()
                    || self.terminal_popups.is_moved_tab(&workspace_id)
                    || !self.is_workspace_add_target(&workspace_id, cx)
                {
                    return;
                }
                match self.append_workspace_targets(&workspace_id, false, &[host_id], cx) {
                    Ok(ids) if !ids.is_empty() => {
                        self.active_tab_scroll.request_follow();
                        self.select_tab(workspace_id, window, cx);
                    }
                    Ok(_) => {}
                    Err(error) => { toast_error(error, None); }
                }
                return;
            }
            TopTabsAction::SelectTab(id) => {
                self.active_tab_scroll.request_follow();
                self.top_bar_popover = None;
                self.quick_controls.on_close();
                self.select_tab(id, window, cx);
                return;
            }
            TopTabsAction::CommitInlineRename => {
                self.save_session_name(cx);
                return;
            }
            TopTabsAction::CancelInlineRename => {
                self.session_name_dialog = None;
                cx.notify();
                return;
            }
            TopTabsAction::CopyTab(id) => {
                let behavior = self.settings_runtime.as_ref().map(|runtime| {
                    runtime.settings().terminal_settings.tab_double_click_behavior.as_str()
                });
                let action = match behavior {
                    Some("disabled") => return,
                    Some("copy") => OverlayAction::TabCopy(id),
                    _ => OverlayAction::TabDuplicateSession(id),
                };
                self.handle_overlay_action(action, window, cx);
                return;
            }
            TopTabsAction::CloseTab(id) => {
                self.request_work_tab_close(id, window, cx);
            }
            TopTabsAction::SelectEditorTab(ed_id) => {
                self.active_tab_scroll.request_follow();
                self.top_bar_popover = None;
                self.quick_controls.on_close();
                self.select_tab(format!("{EDITOR_TAB_ID_PREFIX}{ed_id}"), window, cx);
            }
            TopTabsAction::CloseEditorTab(ed_id) => {
                self.handle_editor_action(EditorAction::RequestCloseTab(ed_id),cx);
            }
            TopTabsAction::ReorderTab { dragged_id, target_id, after } => {
                let mut order = self.all_work_tab_ids();
                if top_tabs::reorder_tabs_in_place(&mut order, &dragged_id, &target_id, after) {
                    self.tab_order = order;
                    let positions: std::collections::HashMap<_, _> = self.tab_order.iter().enumerate().map(|(i,id)|(id,i)).collect();
                    self.tabs.sort_by_key(|t| positions.get(&t.id).copied());
                    self.persist_session_tabs(cx);
                }
            }
            TopTabsAction::OpenTabContextMenu {
                anchor,
                tab_id,
                tab_index,
                total_tabs,
            } => {
                self.top_bar_popover = None;
                let editor_tab = tab_id
                    .strip_prefix(EDITOR_TAB_ID_PREFIX)
                    .and_then(|id| self.editor_state.tabs.iter().find(|t| t.id == id));
                let editor_detached = editor_tab.map(|t| t.placement == crate::chrome::editor::EditorTabPlacement::Window);
                let is_active = self.active_tab_id == tab_id;
                let pane_count = self.workspace_controller.pane_count(&tab_id, cx);
                let is_workspace =
                    pane_count > 1 || self.workspace_tab_ids.contains(&tab_id);
                let kind = if self.plugin_tab_ids.contains(&tab_id) { TopTabContextKind::Plugin } else if let Some(detached) = editor_detached {
                    TopTabContextKind::Editor {
                        detached, is_active,
                        busy: editor_tab.is_some_and(|t| t.loading || t.is_saving()),
                    }
                } else if is_workspace {
                    TopTabContextKind::Workspace { is_active }
                } else {
                    TopTabContextKind::Session { is_active }
                };
                // A pointer context menu on the tab strip returns to the document.
                // Keyboard triggers return to their focused tab button instead.
                if !window.last_input_was_keyboard() {
                    self.focus_handle.focus(window, cx);
                }
                self.tab_context_menu = Some(TopTabContextMenuState {
                    focus: netcatty_ui::overlay::MenuFocus::open(window, cx),
                    editor_detached,
                    can_rename: self.workspace_controller.get_workspace(&tab_id).is_some(),
                    kind,
                    anchor,
                    tab_id,
                    tab_index,
                    total_tabs,
                });
            }
            TopTabsAction::ToggleTabOverflowMenu => {
                self.quick_controls.on_close();
                self.top_bar_popover =
                    TopBarPopover::toggle(self.top_bar_popover, TopBarPopover::TabOverflow);
                if self.top_bar_popover.is_some() {
                    self.tab_overflow.open(window, cx);
                } else {
                    self.tab_overflow.trigger.focus(window, cx);
                }
            }
            TopTabsAction::OpenQuickSwitcher => {
                self.top_bar_popover = None;
                self.quick_controls.on_close();
                self.set_quick_switcher_open(!self.quick_switcher_open, window, cx);
            }
            TopTabsAction::ToggleTransferCenter => {
                self.transfer_expanded.clear();
                self.quick_controls.on_close();
                self.top_bar_popover =
                    TopBarPopover::toggle(self.top_bar_popover, TopBarPopover::TransferCenter);
            }
            TopTabsAction::ToggleAiPanel => {
                self.top_bar_popover = None;
                if self.active_tab_id == VAULT_TAB_ID {
                    self.toggle_plugin_ai(window, cx);
                    cx.notify();
                    return;
                }
                if self.active_tab_id == SFTP_TAB_ID {
                    if let Some(first_tab) = self.tabs.first() {
                        let id = first_tab.id.clone();
                        self.set_active_tab_id(id);
                    }
                }
                if self.side_panel_state.open
                    && self.side_panel_state.focused_tool() == Some(SidePanelTool::AiCatty)
                {
                    self.side_panel_state.open = false;
                } else {
                    self.side_panel_state.open_tool(SidePanelTool::AiCatty);
                }
            }
            TopTabsAction::ToggleSyncPopover => {
                self.top_bar_popover =
                    TopBarPopover::toggle(self.top_bar_popover, TopBarPopover::SyncStatus);
            }
            TopTabsAction::OpenSettings => {
                self.top_bar_popover = None;
                self.open_settings(window, cx);
                return;
            }
            TopTabsAction::ToggleLockApp => {
                self.refresh_lock_preferences(cx);
                self.top_bar_popover = None;
                self.quick_controls.on_close();
                let is_configured = self
                    .settings_runtime
                    .as_ref()
                    .is_some_and(|sr| sr.is_app_lock_configured());
                // Official AppLock never unlocks from the top-bar button without passphrase verification,
                // and only locks when App Lock is configured.
                if is_configured && !self.app_locked {
                    self.lock_profile(AppLockReason::Manual, cx);
                    self.app_lock_presented = true;
                    self.app_lock_input.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.focus(window, cx);
                    });
                }
            }
            TopTabsAction::ToggleQuickControls => {
                let next =
                    TopBarPopover::toggle(self.top_bar_popover, TopBarPopover::QuickControls);
                if next == Some(TopBarPopover::QuickControls) {
                    self.quick_controls.open(window, cx);
                } else {
                    self.quick_controls.dismiss(window, cx);
                }
                self.top_bar_popover = next;
            }
        }
        cx.notify();
    }

    pub(super) fn handle_overlay_action(
        &mut self,
        action: OverlayAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            OverlayAction::FocusRow { workspace_id, session_id, command } => {
                use crate::chrome::overlays::FocusRowCommand::*;
                self.tab_context_menu = None;
                let Some(workspace) = self.workspace_controller.get_workspace(&workspace_id) else { return };
                if self.app_locked || !workspace.read(cx).panes.contains_key(&session_id) { return; }
                match command {
                    Copy | CopyToWindow | Duplicate => {
                        let action = match command {
                            CopyToWindow => TerminalCopyAction::NewWindow,
                            Duplicate => TerminalCopyAction::Duplicate,
                            _ => TerminalCopyAction::Copy,
                        };
                        if let Some(tab) = self.workspace_desktop_tab(&session_id, cx) {
                            self.copy_desktop_tab(tab, action, window, cx);
                        } else if let Some(tab) = self.tabs.iter().find(|tab| tab.id == workspace_id).cloned() {
                            self.copy_terminal_pane(&tab, session_id, action, true, window, cx);
                        }
                    }
                    Detach => self.detach_terminal_pane(&workspace_id, &session_id, cx),
                    Rename => workspace.update(cx, |ws, cx| ws.start_row_rename(&session_id, window, cx)),
                    Reconnect => {
                        if let Some(tab) = self.workspace_desktop_tab(&session_id, cx) {
                            if !crate::chrome::overlays::is_session_reconnect_disabled(tab.status, false) {
                                self.handle_desktop_tab_action(&tab, RemoteDesktopAction::Reconnect, cx);
                            }
                        } else {
                            self.reconnect_terminal_session(&session_id, cx);
                        }
                    }
                    Close => self.request_pane_close(workspace_id, session_id, window, cx),
                }
            }
            OverlayAction::DismissTabOverflow => {
                if self.top_bar_popover == Some(TopBarPopover::TabOverflow) {
                    self.top_bar_popover = None;
                }
            }
            OverlayAction::CloseAll => {
                self.set_quick_switcher_open(false, window, cx);
                self.quick_connect.open = false;
                self.top_bar_popover = None;
                self.quick_controls.dismiss(window, cx);
                self.tab_context_menu = None;
                self.host_context_menu = None;
            }
            OverlayAction::QuickSwitcherPointerDown => {
                // A press in the upper panel is outside the workspace picker underneath.
                self.workspace_add_dialog = None;
            }
            OverlayAction::NewWorkspace => {
                self.open_new_workspace_picker(window, cx);
            }
            OverlayAction::OpenQuickSwitcher => {
                self.top_bar_popover = None;
                self.set_quick_switcher_open(true, window, cx);
            }
            OverlayAction::QuickSwitcherSelectHost(hid) => {
                self.quick_switcher_open = false;
                self.activate_vault_host(hid, window, cx);
                return;
            }
            OverlayAction::QuickSwitcherSelectTab(tid) => {
                self.quick_switcher_open = false;
                self.top_bar_popover = None;
                self.select_tab(tid, window, cx);
                return;
            }
            OverlayAction::QuickSwitcherPlugin(target, alternate) => {
                self.select_palette_item(target, alternate, window, cx);
            }
            OverlayAction::QuickSwitcherPaneMagnify => {
                self.quick_switcher_open = false;
                self.top_bar_popover = None;
                self.toggle_pane_magnify_from_switcher(window, cx);
                return;
            }
            OverlayAction::QuickSwitcherDirectConnect(raw_query) => {
                self.quick_switcher_open = false;
                self.open_quick_connect_from_input(&raw_query, window, cx);
            }
            OverlayAction::QuickSwitcherShell(shell)=>{
                self.quick_switcher_open=false;
                self.start_local_tab(Some(shell),cx);
                return;
            }
            OverlayAction::QuickSwitcherOpenLocal => {
                self.quick_switcher_open = false;
                self.on_new_local_shell_action(&NewLocalShellAction, window, cx);
                return;
            }
            OverlayAction::QuickSwitcherMoveSelection(delta) => {
                let items = self.quick_switcher_items(&self.all_hosts_flat(), &self.presented_terminal_tabs(cx), cx);
                self.quick_switcher_keyboard_nav = true;
                self.quick_switcher_selected = netcatty_ui::virtual_list::step_list_index(
                    self.quick_switcher_selected as isize, items.len(), delta,
                );
                self.quick_switcher_scroll.scroll_to_item(crate::chrome::overlays::quick_switcher_visual_index(
                    &items, self.quick_switcher_selected,
                ));
            }
            OverlayAction::QuickSwitcherPointerMove(x, y) => {
                let moved = self.quick_switcher_pointer.is_some_and(|previous| previous != (x, y));
                self.quick_switcher_pointer = Some((x, y));
                if moved && self.quick_switcher_keyboard_nav {
                    self.quick_switcher_keyboard_nav = false;
                    cx.notify();
                }
                return;
            }
            activation @ (OverlayAction::QuickSwitcherActivateSelected | OverlayAction::QuickSwitcherActivateAlternate) => {
                let alternate = matches!(activation, OverlayAction::QuickSwitcherActivateAlternate) || window.modifiers().alt;
                let items = self.quick_switcher_items(&self.all_hosts_flat(), &self.presented_terminal_tabs(cx), cx);
                let index = netcatty_ui::virtual_list::clamp_list_index(self.quick_switcher_selected as isize, items.len());
                if let Some(item) = items.get(index).cloned() {
                    let next_action = match item {
                        QuickSwitcherItem::DirectConnect { raw_query, .. } => {
                            OverlayAction::QuickSwitcherDirectConnect(raw_query)
                        }
                        QuickSwitcherItem::Shell(shell)=>OverlayAction::QuickSwitcherShell(shell),
                        QuickSwitcherItem::OpenLocal => OverlayAction::QuickSwitcherOpenLocal,
                        QuickSwitcherItem::BuiltInTab { tab_id } => {
                            OverlayAction::QuickSwitcherSelectTab(tab_id.to_owned())
                        }
                        QuickSwitcherItem::SelectTab { tab_id, .. } => {
                            OverlayAction::QuickSwitcherSelectTab(tab_id)
                        }
                        QuickSwitcherItem::SelectHost { host_id } => {
                            OverlayAction::QuickSwitcherSelectHost(host_id)
                        }
                        QuickSwitcherItem::Plugin(target) => OverlayAction::QuickSwitcherPlugin(target, alternate),
                        QuickSwitcherItem::PaneMagnify { .. } => OverlayAction::QuickSwitcherPaneMagnify,
                    };
                    self.handle_overlay_action(next_action, window, cx);
                    return;
                }
            }
            action @ (OverlayAction::QuickConnectClose | OverlayAction::QuickConnectDismissMenus |
                OverlayAction::QuickConnectSetProtocol(_) | OverlayAction::QuickConnectSetAuthMethod(_) |
                OverlayAction::QuickConnectSelectKey(_) | OverlayAction::QuickConnectSetIdentityDropdown(_) | OverlayAction::QuickConnectHighlightIdentity(_) |
                OverlayAction::QuickConnectSelectIdentity(_) | OverlayAction::QuickConnectDetachIdentity |
                OverlayAction::QuickConnectToggleShowPassword | OverlayAction::QuickConnectToggleVncUsername |
                OverlayAction::QuickConnectToggleSaveMenu | OverlayAction::QuickConnectBack |
                OverlayAction::QuickConnectContinue | OverlayAction::QuickConnectConnect {..} |
                OverlayAction::QuickConnectAddKey) => self.handle_quick_wizard(action,window,cx),
            OverlayAction::UnlockApp => {
                self.submit_lock_password(None,self.app_lock_input.clone(),window,cx);
            }
            OverlayAction::AppLockUsePassword => self.use_lock_password(cx),
            OverlayAction::SystemUnlockApp => {
                self.request_system_unlock(cx);
            }
            OverlayAction::AppLockPointerDown => {
                self.cancel_snippet_recording_in_window(window, cx);
            }
            OverlayAction::QuitTransfersCancel => {
                self.cancel_transfer_close(cx);
            }
            OverlayAction::QuitTransfersConfirm => {
                if self.pending_quit_transfers_count.take().is_none() { return; }
                if !self.transfer_close_is_current() {
                    self.cancel_transfer_close(cx);
                    return;
                }
                if tray::transfer_quit::accept(cx) { cx.notify(); return; }
                self.transfers_confirmed_force_close = true;
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, w, cx| {
                        if crate::shell::tray::should_close_shell(w, cx) {
                            w.remove_window();
                        } else if let Some(root) = w.root::<gpui_kit::base::Root>().flatten() {
                            let shell = root.read(cx).view().clone().downcast::<NetcattyShell>();
                            if let Ok(shell) = shell {
                                shell.update(cx, |shell,cx| shell.cancel_transfer_close(cx));
                            }
                        }
                    });
                });
            }
            OverlayAction::AppLockLogoClick => {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                if self.app_lock_state.reset_prompt.record_logo_click_at(now_ms) {
                    self.app_lock_input.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            OverlayAction::AppLockCancelReset => {
                self.app_lock_state.reset_prompt.cancel();
            }
            OverlayAction::AppLockConfirmReset => {
                self.submit_lock_password(Some(self.app_lock_state.reset_prompt.clone()),self.app_lock_input.clone(),window,cx);
            }
            OverlayAction::ToggleOpacityExpanded => {
                self.quick_controls.opacity_expanded = !self.quick_controls.opacity_expanded;
            }
            OverlayAction::SetOpacityPreset(val) => {
                let clamped = val.clamp(0.50, 1.00);
                self.appearance
                    .update(cx, |store, cx| store.set_window_opacity(clamped, cx));
                if let Some(sr) = self.settings_runtime.as_mut() {
                    let _ = sr.update_settings(|s| s.window_opacity = clamped);
                }
            }
            OverlayAction::SetOpacityDragging(dragging) => {
                self.quick_controls.opacity_dragging = dragging;
            }
            OverlayAction::ToggleExternalMcp => {
                let mcp = netcatty_transport::external_mcp_loopback::shared();
                let result = self.settings_runtime.as_mut()
                    .ok_or_else(|| "Settings unavailable".to_string())
                    .and_then(|sr| sr.toggle_external_mcp(&TokioRuntime::handle(cx)));
                if let Err(error) = result {
                    mcp.stop();
                    self.quick_controls.external_mcp_enabled = false;
                    toast_error(error, Some("External MCP".into()));
                    cx.notify();
                    return;
                }
                self.quick_controls.external_mcp_enabled = mcp.is_running();
                toast_info(
                    if mcp.is_running() {
                        "External MCP enabled."
                    } else {
                        "External MCP disabled."
                    },
                    Some("Control Panel".to_string()),
                );
            }
            OverlayAction::ExternalMcpApproveOnce(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let _ = item.respond.try_send(ExternalMcpApprovalDecision::ApproveOnce);
                }
            }
            OverlayAction::ExternalMcpAlwaysAllow(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let decision = if item.requires_fresh_approval {
                        ExternalMcpApprovalDecision::ApproveOnce
                    } else {
                        ExternalMcpApprovalDecision::AlwaysAllow
                    };
                    let _ = item.respond.try_send(decision);
                }
            }
            OverlayAction::ExternalMcpDeny(id) => {
                if let Some(pos) = self.pending_external_mcp_approvals.iter().position(|a| a.id == id) {
                    let item = self.pending_external_mcp_approvals.remove(pos);
                    let _ = item.respond.try_send(ExternalMcpApprovalDecision::Deny);
                }
            }
            OverlayAction::SetThemeMode(mode) => {
                self.appearance
                    .update(cx, |store, cx| {
                        if store.theme_mode != mode { store.main_palette_revision=store.main_palette_revision.wrapping_add(1); }
                        store.set_theme_mode(mode,cx);
                    });
                if let Some(sr) = self.settings_runtime.as_mut() {
                    let mode_str = mode.id().to_string();
                    let _ = sr.update_settings(|s| s.theme = mode_str);
                }
            }
            OverlayAction::DismissToast(id) => {
                ToastHub::global().dismiss(&id);
            }
            OverlayAction::ClickToast(id) => {
                ToastHub::global().trigger_click(&id);
            }
            OverlayAction::TransferBucket(bucket) => {
                if self.transfer_bucket != bucket {
                    self.transfer_expanded.clear();
                    self.transfer_bucket = bucket;
                }
            }
            OverlayAction::ToggleTransferChildren(id) => {
                if !self.transfer_expanded.remove(&id) { self.transfer_expanded.insert(id); }
            }
            OverlayAction::ToggleBackgroundTransfers => {
                self.transfer_expanded.clear();
                self.transfer_show_background = !self.transfer_show_background;
            }
            OverlayAction::OpenTransferTarget(id) => self.open_transfer_target(&id, cx),
            OverlayAction::DismissTransfer(id) => self.handle_sftp_action(SftpAction::DismissTransfer(id), cx),
            OverlayAction::TransferConflict(action) => self.handle_sftp_action(action, cx),
            OverlayAction::CopyTransferPath(path) => cx.write_to_clipboard(ClipboardItem::new_string(path)),
            OverlayAction::TransferCommand(command, task_id) => {
                for action in command.actions(&self.sftp_state, task_id.as_deref()) {
                    self.handle_sftp_action(action, cx);
                }
            }
            OverlayAction::ClearTransferHistory => {
                let ids = crate::chrome::sftp::state::removable_transfer_ids(&self.sftp_state.transfers, |t|TransferBucket::Completed.includes(t.status));
                if let Err(e) = self.sftp_controller.clear_transfer_history(&ids) {
                    crate::chrome::overlays::toast_warning(e.to_string(), Some("SFTP".into()));
                } else {
                    self.share_transfer_removal(&ids, cx);
                    let ids = ids.into_iter().collect();
                    self.sftp_state.forget_transfers(&ids);
                    self.transfer_expanded.retain(|id| !ids.contains(id));
                }
            }
            OverlayAction::OpenSftpView => {
                self.top_bar_popover = None;
                self.set_active_tab_id(SFTP_TAB_ID.to_string());
            }
            OverlayAction::StopSync => {
                if let Some(settings) = &self.settings_runtime {
                    crate::chrome::settings::sync_overview::request_stop(settings, cx);
                }
                cx.notify();
                return;
            }
            action @ (OverlayAction::OpenSyncSettings | OverlayAction::SyncNow) => {
                if matches!(action,OverlayAction::SyncNow) && (self.settings_window(cx).is_some_and(|handle|
                    crate::chrome::settings::sync_overview::manual_from_toolbar(handle,cx)) || self.sync_from_main_window(cx)) {
                    cx.notify();
                    return;
                }
                self.top_bar_popover = None;
                self.open_settings(window, cx);
                if let Some(handle)=self.settings_window(cx) {
                    crate::chrome::settings::show_settings_tab(handle,crate::chrome::settings::SettingsTab::SyncCloud,cx);
                }
                return;
            }
            OverlayAction::ReloadEditor(id) => {
                self.tab_context_menu = None;
                if self.active_tab_id == id && self.editor_state.active_tab().is_some_and(|tab| {
                    tab.placement == crate::chrome::editor::EditorTabPlacement::Tab
                        && id.strip_prefix(EDITOR_TAB_ID_PREFIX) == Some(tab.id.as_str())
                }) {
                    self.handle_editor_action(EditorAction::ReloadActive, cx);
                }
            }
            OverlayAction::EditorWindow(id) => {
                self.tab_context_menu = None;
                if let Some(editor) = id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
                    if self.editor_state.tabs.iter().any(|t| t.id == editor && t.placement == crate::chrome::editor::EditorTabPlacement::Window) {
                        self.select_tab(id, window, cx);
                    } else {
                        self.handle_editor_action(EditorAction::PopOutTabFromMenu(editor.to_owned()),cx);
                    }
                }
            }
            OverlayAction::TabRename(id) => {
                self.tab_context_menu = None;
                self.begin_session_name(&id,window,cx);
            }
            OverlayAction::TabCopy(id) | OverlayAction::TabDuplicateSession(id)
                if self.is_workspace_add_target(&id, cx) =>
            {
                self.tab_context_menu = None;
                self.copy_workspace(&id, window, cx);
            }
            action @ (OverlayAction::TabCopy(_) | OverlayAction::TabDuplicateSession(_)) => {
                let (id, intent) = match action {
                    OverlayAction::TabDuplicateSession(id) => (id, TerminalCopyAction::Duplicate),
                    OverlayAction::TabCopy(id) => (id, TerminalCopyAction::Copy),
                    _ => unreachable!(),
                };
                self.tab_context_menu = None;
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    if tab.kind.remote_desktop_protocol().is_some() {
                        self.copy_desktop_tab(tab, intent, window, cx);
                        return;
                    }
                    if self.copy_terminal_tab(&tab, intent, window, cx) { return; }
                    if let Some(host_id) = tab.host_id.clone() {
                        self.activate_vault_host(host_id, window, cx);
                    } else if tab.kind == WorkTabKind::Local {
                        self.on_new_local_shell_action(&NewLocalShellAction, window, cx);
                    } else if let Some(host) = self.transient_hosts.get(&id).cloned() {
                        let new_id = format!("tab-copy-{}", uuid::Uuid::new_v4());
                        let mut copied = tab;
                        copied.id = new_id.clone();
                        copied.status = SessionStatus::Connecting;
                        self.transient_hosts.insert(new_id.clone(), host);
                        self.tabs.push(copied.clone());
                        self.set_active_tab_id(new_id);
                        self.ensure_live_session_for_tab(&copied, cx);
                        self.persist_session_tabs(cx);
                    }
                }
            }
            OverlayAction::TabCopyToNewWindow(id) => {
                self.tab_context_menu = None;
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    if tab.kind.remote_desktop_protocol().is_some() {
                        self.copy_desktop_tab(tab, TerminalCopyAction::NewWindow, window, cx);
                        return;
                    }
                    self.restore_tab_menu_focus(window, cx);
                    if !self.copy_terminal_tab(&tab, TerminalCopyAction::NewWindow, window, cx) {
                        toast_error("Failed to open the copied terminal", None);
                    }
                }
            }
            OverlayAction::TabMoveToNewWindow(id) => {
                self.tab_context_menu = None;
                self.move_terminal_tab_to_window(&id, window, cx);
            }
            OverlayAction::TabConvertToWorkspace(id) => {
                self.tab_context_menu = None;
                if self.tabs.iter().any(|t| t.id == id) {
                    self.workspace_tab_ids.insert(id.clone());
                    self.workspace_controller.promote_to_workspace(&id, cx);
                    self.promote_side_panel_for_workspace(&id, cx);
                    self.select_tab(id, window, cx);
                    self.persist_session_tabs(cx);
                }
            }
            OverlayAction::TabEditHost(id) => {
                self.tab_context_menu = None;
                if let Some(host_id) = self
                    .tabs
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.host_id.clone())
                {
                    self.edit_host_from_overlay(&host_id, window, cx);
                }
            }
            OverlayAction::TabReconnect(id) => {
                self.tab_context_menu = None;
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() {
                    if !crate::chrome::overlays::is_session_reconnect_disabled(
                        tab.status,
                        tab.status == SessionStatus::Connecting,
                    ) {
                        if !self.reconnect_focused_terminal(&id, cx) {
                            self.ensure_live_session_for_tab(&tab, cx);
                        }
                    }
                }
            }
            OverlayAction::TabAddSessionToWorkspace(id) => {
                self.tab_context_menu = None;
                self.open_workspace_add_picker(&id, window, cx);
            }
            OverlayAction::TabDetachSession { tab_id, session_id } => {
                self.tab_context_menu = None;
                self.detach_terminal_pane(&tab_id, &session_id, cx);
            }
            OverlayAction::TabClose(id) => {
                self.tab_context_menu = None;
                if let Some(editor) = id.strip_prefix(EDITOR_TAB_ID_PREFIX) {
                    self.handle_top_tabs_action(TopTabsAction::CloseEditorTab(editor.to_owned()), window, cx);
                } else {
                    self.request_work_tab_close(id, window, cx);
                }
            }
            OverlayAction::TabCloseOthers(keep_id) => {
                self.begin_tab_close_batch(&keep_id, |i, anchor| i != anchor, window, cx);
            }
            OverlayAction::TabCloseLeft(id) => {
                self.begin_tab_close_batch(&id, |i, anchor| i < anchor, window, cx);
            }
            OverlayAction::TabCloseRight(id) => {
                self.begin_tab_close_batch(&id, |i, anchor| i > anchor, window, cx);
            }
            OverlayAction::TabCloseAll(id) => {
                self.begin_tab_close_batch(&id, |_, _| true, window, cx);
            }
            OverlayAction::HostRename(id) => self.begin_vault_name(crate::chrome::vault::VaultListItem::Host(id),window,cx),
            OverlayAction::HostCopyAddress(id) => {
                self.host_context_menu=None;
                let m=crate::chrome::i18n::Messages::current(cx);
                let address = self.vault_runtime.as_ref()
                    .and_then(|v| v.find_domain_host(&id))
                    .filter(|h| !h.protocol.as_ref().is_some_and(|p| p.is_plugin()))
                    .map(|h| h.hostname.trim_matches(netcatty_domain::collation::js_whitespace))
                    .filter(|address| !address.is_empty());
                if let Some(hostname) = address.filter(|value| crate::chrome::clipboard::write_text(cx, value.to_string())) {
                    toast_success(m.format("terminal.statusbar.copyHostname.toast", &[("hostname", hostname)]), None);
                } else {
                    toast_error(m.text("terminal.statusbar.copyHostname.error"), None);
                }
            }
            OverlayAction::HostCopyCredentials(id) => {
                self.host_context_menu = None;
                let m = crate::chrome::i18n::Messages::current(cx);
                match self.clipboard_host_credentials(&id).map(|value| value.map(|text| crate::chrome::clipboard::write_text(cx, text))) {
                    Ok(Some(true)) => { toast_success(m.text("vault.hosts.copyCredentials.toast.success"), None); }
                    Ok(None) => { crate::chrome::overlays::toast_warning(m.text("vault.hosts.copyCredentials.toast.noPassword"), None); }
                    Ok(Some(false)) | Err(_) => { toast_error(m.text("vault.hosts.copyCredentials.toast.error"), None); }
                }
            }
            OverlayAction::HostConnect(hid) => {
                self.host_context_menu = None;
                self.activate_vault_host(hid, window, cx);
                return;
            }
            OverlayAction::HostSystemDesktop(hid,protocol)=>{
                self.host_context_menu=None;
                self.launch_system_desktop("",&hid,if protocol==HostProtocol::Rdp {WorkTabKind::Rdp}else{WorkTabKind::Vnc},cx);
                cx.notify();
                return;
            }
            OverlayAction::HostDesktop(hid,protocol) => {
                self.host_context_menu=None;
                self.activate_vault_host_protocol(hid,protocol,cx);
                return;
            }
            OverlayAction::HostEdit(hid) => {
                self.host_context_menu = None;
                self.set_quick_switcher_open(false, window, cx);
                self.edit_host_from_overlay(&hid, window, cx);
                return;
            }
            OverlayAction::HostTogglePin(id)=>{
                self.host_context_menu=None;
                if let Some(v)=self.vault_runtime.as_mut(){if let Err(e)=v.toggle_host_pin(&id){toast_error(e.to_string(),None);}}
            }
            OverlayAction::HostDuplicate(hid) => {
                self.host_context_menu = None;
                if self.active_tab_id != VAULT_TAB_ID {
                    self.select_tab(VAULT_TAB_ID.into(), window, cx);
                }
                self.duplicate_host_by_id(&hid, window, cx);
            }
            OverlayAction::HostOpenBrowser(id) => {
                self.host_context_menu = None;
                self.open_vault_browser(&id, window, cx);
            }
            OverlayAction::HostOpenSftp(hid) => {
                self.host_context_menu = None;
                self.open_dual_pane_sftp(&hid, window, cx);
            }
            OverlayAction::HostPluginCommand { id, protocol, command, alternate } => {
                let Some(menu) = self.host_context_menu.as_ref()
                    .filter(|menu| menu.host_id == id && menu.protocol == protocol)
                else { return };
                let context = menu.plugin_context();
                self.host_context_menu = None;
                // Use the persisted target, not the currently focused session or stale grid row.
                if self.vault_runtime.as_ref()
                    .and_then(|vault| vault.find_domain_host(&id))
                    .is_some_and(|host| host.protocol.as_ref().map_or("ssh", |p| p.as_str()) == protocol)
                {
                    self.run_plugin_menu(*command, alternate, context, window, cx);
                }
            }
            OverlayAction::HostDelete(hid) => {
                self.host_context_menu = None;
                self.pending_delete_hosts = Some(vec![hid]);
            }
        }
        cx.notify();
    }

}
