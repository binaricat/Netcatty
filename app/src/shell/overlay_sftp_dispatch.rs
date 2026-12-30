use super::*;
mod clipboard_files;
mod queue_target;
mod delete;
pub(super) mod mutation;
mod transfer_windows;
mod transfer_close;
#[cfg(all(test, feature = "ui-tests"))]
mod switch_tests;

impl NetcattyShell {
    pub(super) fn handle_sftp_action(&mut self, action: SftpAction, cx: &mut Context<Self>) {
        use crate::chrome::sftp::state::{BookmarkMenu, SftpPopover};
        if (self.app_locked || self.is_quitting) && matches!(&action, SftpAction::ForConflict(..) | SftpAction::ResolveTransferConflict { .. }) {
            return;
        }
        let Some(mut action) = self.sftp_state.current_conflict_action(action) else { return };
        // The dirty-editor prompt may finish after its file tab moved or
        // closed. Resolve the owner before both the reducer and live I/O:
        // the latter operates on the active tab in the resulting pane.
        if let SftpAction::SwitchTabTarget { side, tab_id, .. }
            | SftpAction::DisconnectTab { side, tab_id }
            | SftpAction::CloseTab { side, tab_id } = &mut action
        {
            let owns = |pane| self.sftp_state.pane(pane).tabs.iter().any(|tab| tab.id == *tab_id);
            if !owns(*side) {
                if *side == SftpPaneSide::Sidebar || !owns(side.opposite()) {
                    return;
                }
                *side = side.opposite();
            }
        }
        if let SftpAction::CancelTransferGroup(actions) = action {
            // Keep cancellation routing and conflict checks on each owning window.
            let _holds = self.hold_transfer_admissions(cx);
            for action in actions {
                self.handle_sftp_action(action, cx);
            }
            return;
        }
        let control = match &action {
            SftpAction::ResolveTransferConflict { id, .. } => {
                if self.route_transfer_control(id, &action, cx) { return; }
                Some(id.clone())
            }
            SftpAction::ResolveConflict(_) | SftpAction::CloseModal => match self.sftp_state.visible_modal() {
                Some(SftpModalState::Conflict { items, .. }) => items.first().map(|item| item.transfer_id.clone()),
                _ => None,
            },
            SftpAction::PauseTransfer(id) | SftpAction::ResumeTransfer(id)
            | SftpAction::CancelTransfer(id) | SftpAction::CancelTransferBatch(id) | SftpAction::PrioritizeTransfer(id) => {
                if self.route_transfer_control(id, &action, cx) { return; }
                Some(id.clone())
            }
            _ => None,
        };
        // The transfer runtime can reuse either live endpoint without invoking
        // the dedicated resume opener. Check both identities before handing off.
        if let SftpAction::ResumeTransfer(id) | SftpAction::RetryTransfer(id) | SftpAction::RestartFailedFile(id) = &action {
            if let Some(row) = self.sftp_state.transfers.iter().find(|row| &row.id == id) {
                let endpoints = [row.details.source_host_id.as_deref(), row.details.target_host_id.as_deref()];
                if let Some(reason) = endpoints.into_iter().flatten().find_map(|id| self.host_execution_error("", id)) {
                    toast_error(reason, None);
                    return;
                }
            }
        }
        // Pressing Done or clicking outside can unmount the input before its blur event.
        if matches!(&action, SftpAction::ClosePopover | SftpAction::TogglePopover(_)
            | SftpAction::BookmarkMenu(BookmarkMenu::Browse))
        {
            if let (Some(SftpPopover::Bookmarks(side)), BookmarkMenu::Rename { edit, global, id, draft }) =
                (&self.sftp_state.active_popover, &self.sftp_state.bookmark_menu)
            {
                let rename = SftpAction::RenameBookmark {
                    side: *side, edit: *edit, global: *global, bookmark_id: id.clone(), label: draft.clone(),
                };
                self.handle_sftp_action(rename, cx);
            }
        }
        if let SftpAction::ToggleViewMode(side) | SftpAction::ToggleDensity(side) = action {
            self.toggle_sftp_display(side, matches!(action, SftpAction::ToggleDensity(_)));
            cx.notify();
            return;
        }
        if matches!(action, SftpAction::EditToolbarLayout(..) | SftpAction::SetToolbarLayout(_)) {
            use crate::chrome::sftp::{sidebar_toolbar::{Layout, KEY}, state::toolbar_layout};
            // Another window may have saved a change since this menu opened.
            let edit = |raw: &serde_json::Value| match &action {
                SftpAction::EditToolbarLayout(change, available) => toolbar_layout::update(raw, *change, available),
                SftpAction::SetToolbarLayout(value) => value.clone(),
                _ => unreachable!(),
            };
            let raw = if let Some(settings) = &mut self.settings_runtime {
                match settings.update_local_ui(KEY, |v| *v = edit(v)) {
                    Ok(saved) => saved,
                    Err(err) => { toast_error(err.to_string(), None); return; }
                }
            } else {
                edit(&self.sftp_state.display.toolbar)
            };
            self.sftp_toolbar_layout = Layout::load(&raw);
            self.sftp_state.display.toolbar = raw;
            cx.notify();
            return;
        }
        if let SftpAction::SetTransferChildNameWidth(width) = action {
            if width.is_finite() {
                self.sftp_state.apply(action);
                self.save_vault_list_value(
                    crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY,
                    self.sftp_state.transfer_child_name_width,
                );
                cx.notify();
            }
            return;
        }
        if let SftpAction::RevealTransferFolder { id, sidebar } = action {
            self.reveal_queue_target(&id, sidebar, cx);
            return;
        }
        if let SftpAction::CopyTransferPath(ref id) = action {
            if let Some(task) = self.sftp_state.transfers.iter().find(|task| {
                task.id == *id && task.can_copy_target_path()
            }) {
                crate::chrome::sftp::copy_path_with_feedback(
                    &task.target_path,
                    "sftp.transfers.copyTargetPathSuccess",
                    "sftp.transfers.copyTargetPathError",
                    cx,
                );
            }
            return;
        }
        if let SftpAction::CopyCurrentPath(side) = action {
            if let Some(tab) = self.sftp_state.pane(side).active_tab() {
                crate::chrome::sftp::copy_path_with_feedback(
                    tab.toolbar_display_path(),
                    "sftp.copyCurrentPath.success",
                    "sftp.copyCurrentPath.error",
                    cx,
                );
            }
            return;
        }
        if self.handle_sftp_chmod_action(&action, cx) { return; }
        if self.handle_sftp_archive_action(&action, cx) { return; }

        let closing_or_switching_side_fs = match &action {
            SftpAction::CloseTab { side, tab_id } => {
                if self.sftp_owner_has_editors(tab_id) {
                    if self.editor_close_owner.is_some() {
                        return;
                    }
                    self.editor_close_owner = Some(PendingSftpOwnerAction::CloseTab {
                        side: *side,
                        tab_id: tab_id.clone(),
                    });
                    self.continue_editor_owner_close(cx);
                    return;
                }
                self.sftp_state.cancel_browse_reconnect(*side, tab_id);
                let fs_key = self
                    .sftp_state
                    .pane(*side)
                    .tabs
                    .iter()
                    .find(|t| t.id == *tab_id && !t.is_local && !t.fs_key.is_empty())
                    .map(|t| t.fs_key.clone());
                fs_key
            }
            SftpAction::DisconnectTab { side, tab_id } => {
                if self.sftp_owner_has_editors(tab_id) {
                    if self.editor_close_owner.is_some() {
                        return;
                    }
                    self.editor_close_owner = Some(PendingSftpOwnerAction::DisconnectTab {
                        side: *side,
                        tab_id: tab_id.clone(),
                    });
                    self.continue_editor_owner_close(cx);
                    return;
                }
                self.sftp_state.cancel_browse_reconnect(*side, tab_id);
                let fs_key = self
                    .sftp_state
                    .pane(*side)
                    .tabs
                    .iter()
                    .find(|t| t.id == *tab_id && !t.is_local && !t.fs_key.is_empty())
                    .map(|t| t.fs_key.clone());
                fs_key
            }
            SftpAction::SwitchTabTarget { side, tab_id, target } => {
                if self.sftp_owner_has_editors(tab_id) {
                    if self.editor_close_owner.is_some() {
                        return;
                    }
                    self.editor_close_owner = Some(PendingSftpOwnerAction::SwitchTabTarget {
                        side: *side,
                        tab_id: tab_id.clone(),
                        target: target.clone(),
                    });
                    self.continue_editor_owner_close(cx);
                    return;
                }
                self.sftp_state.cancel_browse_reconnect(*side, tab_id);
                let fs_key = self
                    .sftp_state
                    .pane(*side)
                    .tabs
                    .iter()
                    .find(|t| t.id == *tab_id && !t.is_local && !t.fs_key.is_empty())
                    .map(|t| t.fs_key.clone());
                fs_key
            }
            _ => None,
        };

        let choose_opener = matches!(&action, SftpAction::ActivateEntry { .. } | SftpAction::ActivateTreePath { .. });
        if matches!(action, SftpAction::SubmitNewEntry | SftpAction::SubmitRename | SftpAction::ConfirmFileOverwrite) {
            self.submit_sftp_entry(action, cx);
            return;
        }
        if let SftpAction::RefreshPane(side) = &action {
            if self.retry_missing_sftp_session(*side, cx) {
                return;
            }
        }
        if self.handle_sftp_file_action(&action, cx) { return; }
        let open_mutation = matches!(action, SftpAction::OpenDeleteConfirm { .. } | SftpAction::DeleteEntry { .. }
            | SftpAction::OpenRenameModal { .. } | SftpAction::OpenNewEntryModal { .. });
        let active_meta = |state: &SftpWorkspaceState, side: SftpPaneSide| {
            state
                .pane(side)
                .active_tab()
                .map(|t| (t.fs_key.clone(), t.current_path.clone(), t.label.clone()))
        };

        // Pre-capture live backend work before `sftp_state.apply` clears modals/selection
        let mut live_refresh: Option<(SftpPaneSide, String, String)> = None;
        let mut live_connect_host: Option<(SftpPaneSide, HostEntry, Option<String>)> = None;
        let mut is_switch_target = false;

        match &action {
            SftpAction::OpenHostTab { side, host } => {
                live_connect_host = Some((*side, host.clone(), None));
            }
            SftpAction::OpenConnectedHostTab { side, host, source_session_id } => {
                live_connect_host = Some((*side, host.clone(), source_session_id.clone()));
            }
            SftpAction::SwitchTabTarget { side, target, .. } => {
                is_switch_target = true;
                match target {
                    crate::chrome::sftp::state::SftpSwitchTarget::Host { host, source_session_id } => {
                        live_connect_host = Some((*side, host.clone(), source_session_id.clone()));
                    }
                    crate::chrome::sftp::state::SftpSwitchTarget::Local => {}
                }
            }
            SftpAction::ClearCompletedTransfers | SftpAction::ClearSidebarCompleted(_) | SftpAction::DismissTransfer(_) => {
                let ids = if let SftpAction::DismissTransfer(id) = &action {
                    crate::chrome::sftp::state::removable_transfer_ids(&self.sftp_state.transfers, |t| id == &t.id)
                } else if let SftpAction::ClearSidebarCompleted(key) = &action {
                    self.sftp_state.sidebar_completed_ids(key).into_iter().collect()
                } else {
                    self.sftp_state.completed_transfer_ids().into_iter().collect()
                };
                let dismissed = match &action {
                    SftpAction::ClearSidebarCompleted(key) => self.sftp_state.failed_folder_settled_ids(Some(key)),
                    SftpAction::ClearCompletedTransfers => self.sftp_state.failed_folder_settled_ids(None),
                    _ => Default::default(),
                };
                if ids.is_empty() && dismissed.is_empty() {
                    if matches!(action, SftpAction::DismissTransfer(_)) {
                        self.sftp_state.apply(action);
                        cx.notify();
                    }
                    return;
                }
                if let Err(e) = self.sftp_controller.clear_queue_history(&ids, &dismissed) {
                    self.sftp_state.status_banner = Some(e.to_string());
                    crate::chrome::overlays::toast_warning(e.to_string(), Some("SFTP".into()));
                    cx.notify();
                    return;
                }
                self.share_transfer_removal(&ids, cx);
                for id in &ids { self.transfer_expanded.remove(id); }
            }
            SftpAction::PrioritizeTransfer(id) => {
                if !self.sftp_controller.prioritize_transfer(id) {
                    return;
                }
            }
            SftpAction::PauseTransfer(id) | SftpAction::ResumeTransfer(id) | SftpAction::CancelTransfer(id) | SftpAction::CancelTransferBatch(id) => {
                if matches!(&action, SftpAction::ResumeTransfer(_))
                    && self.sftp_state.transfers.iter().any(|t| &t.id == id && t.publication_unknown()) {
                    return;
                }
                let accepted = match &action {
                    SftpAction::PauseTransfer(_) => self.sftp_controller.pause_transfer(id),
                    SftpAction::ResumeTransfer(_) => self.sftp_controller.resume_transfer(id),
                    SftpAction::CancelTransferBatch(_) => self.sftp_controller.cancel_selection_transfer(id, true),
                    _ => self.sftp_controller.cancel_transfer(id),
                };
                if !accepted {
                    if let Some(row) = self.sftp_state.transfers.iter_mut().find(|t| &t.id == id) {
                        row.error = Some("The transfer is no longer running in this connection.".into());
                    }
                    cx.notify();
                    return;
                }
            }
            SftpAction::RetryTransfer(id) | SftpAction::RestartFailedFile(id) => {
                let restart = matches!(&action, SftpAction::RestartFailedFile(_));
                let eligible = self.sftp_state.transfers.iter().find(|row| &row.id == id
                    && !row.details.unpublished
                    && (!restart || row.status == SftpTransferStatus::Failed && !row.details.is_directory)
                    && row.can_retry());
                let Some(original_status) = eligible.map(|row| row.status) else { return };
                if self.sftp_state.inline_conflict(id).is_some() { return; }
                let ctrl = Arc::clone(&self.sftp_controller);
                let tid = id.clone();
                let tokio = TokioRuntime::handle(cx);
                cx.spawn(async move |this, cx| {
                    let id = tid.clone();
                    let job = tokio.spawn(async move {
                        if restart {
                            ctrl.restart_failed_transfer(&tid).await
                        } else {
                            ctrl.retry_transfer(&tid).await
                        }
                    });
                    let err = match job.await {
                        Ok(Ok(())) | Ok(Err(netcatty_transport::TransportError::Cancelled)) => return,
                        Ok(Err(err)) => err.to_string(),
                        Err(err) => err.to_string(),
                    };
                    let _ = this.update(cx, |shell, cx| {
                        if let Some(row) = shell.sftp_state.transfers.iter_mut().find(|t| t.id == id) {
                            if row.status == SftpTransferStatus::Cancelled {
                                return;
                            }
                            // A refused handoff has not started a new transfer. Preserve
                            // the existing resume action instead of offering a fresh retry.
                            row.status = if row.status == SftpTransferStatus::Queued && row.details.reconnect_required {
                                original_status
                            } else {
                                SftpTransferStatus::Failed
                            };
                            row.error = Some(err);
                        }
                        cx.notify();
                    });
                }).detach();
            }
            SftpAction::ConfirmDelete => {
                self.confirm_sftp_delete(cx);
                return;
            }
            _ => {}
        }

        let mut duplicate_remote_user = None;
        let nav_side: Option<SftpPaneSide> = match &action {
            SftpAction::DuplicateTab { side, tab_id, .. } => {
                let source = self.sftp_state.pane(*side).tabs.iter()
                    .find(|t| t.id == *tab_id && t.can_duplicate());
                if let Some(tab) = source.filter(|t| !t.is_local) {
                    if let Some(reason) = tab.host_id.as_deref().and_then(|id| self.host_execution_error("", id))
                        .or_else(|| tab.browse_source.as_ref().and_then(|src| self.ssh_execution_error(&src.config)))
                    {
                        toast_error(reason, None);
                        return;
                    }
                    duplicate_remote_user = tab.host_id.as_deref()
                        .and_then(|id| self.find_host_with_group(id))
                        .filter(|(host, _)| {
                            // Changing filename encoding on one of two shared tabs
                            // forks the browsing view without changing the endpoint.
                            // Validate the complete host identity and only allow the
                            // suffix generated by change_filename_encoding.
                            let endpoint = self.sftp_endpoint_key(host);
                            tab.fs_key == endpoint || tab.fs_key.strip_prefix(&endpoint)
                                .and_then(|tail| tail.strip_prefix("#enc-"))
                                .is_some_and(|id| uuid::Uuid::parse_str(id)
                                    .is_ok_and(|value| value.to_string() == id))
                        })
                        .map(|(host, _)| host.username.clone());
                }
                if !source.is_some_and(|t| t.is_local) && duplicate_remote_user.is_none() {
                    self.sftp_state.apply(SftpAction::ClosePopover);
                    cx.notify();
                    return;
                }
                Some(*side)
            }
            SftpAction::CloseTab { side: SftpPaneSide::Left, tab_id }
                if self.sftp_state.left.tabs.len() == 1 && self.sftp_state.left.active_tab_id == *tab_id =>
            {
                Some(SftpPaneSide::Left)
            }
            SftpAction::SwitchTabTarget {
                side,
                target: crate::chrome::sftp::state::SftpSwitchTarget::Local,
                ..
            } => Some(*side),
            SftpAction::CommitPathEdit { side, edit, value } => {
                self.sftp_state.pane(*side).active_tab()
                    .filter(|tab| tab.path_edit == Some(*edit)
                        && tab.current_path != netcatty_sftp_core::path::pane_path(
                            crate::chrome::sftp::state::trim_path_input(value), &tab.current_path, &tab.home_path,
                        ))
                    .map(|_| *side)
            }
            SftpAction::NavigateBack(s)
            | SftpAction::NavigateForward(s)
            | SftpAction::NavigateUp(s)
            | SftpAction::NavigateHome(s)
            | SftpAction::RefreshPane(s)
            | SftpAction::OpenLocalTab(s)
            | SftpAction::NavigateTo { side: s, .. }
            | SftpAction::NavigateBookmark { side: s, .. }
            | SftpAction::ActivateEntry { side: s, .. }
            | SftpAction::ActivateTreePath { side: s, .. } => Some(*s),
            _ => None,
        };

        let open_editor = match action {
            SftpAction::ToggleColumnVisibility(_) | SftpAction::ToggleDirectoriesFirst(_)
            | SftpAction::ToggleCurrentBookmark(_) | SftpAction::AddGlobalBookmark(_) | SftpAction::DeleteBookmark { .. }
            | SftpAction::RenameBookmark { .. } | SftpAction::ReorderBookmark { .. } => {
                self.apply_sftp_display_action(action);
                None
            }
            _ => self.sftp_state.apply(action),
        };
        if open_mutation { self.bind_mutation_session(); }
        if let Some(id) = control { self.share_transfer(&id, true, cx); }
        let prior_disconnect = if is_switch_target {
            closing_or_switching_side_fs
                .as_deref()
                .and_then(|fs_key| self.take_orphaned_sftp_session(fs_key))
        } else {
            if let Some(fs_key) = closing_or_switching_side_fs {
                self.disconnect_orphaned_sftp_session(&fs_key, cx);
            }
            None
        };
        self.dismiss_stale_archive_dialog();
        self.dismiss_stale_chmod_dialog();
        if let Some(req) = open_editor {
            self.open_sftp_editor(req, choose_opener, cx);
        }

        if let Some((side, host, source_session_id)) = live_connect_host {
            self.connect_sftp_host_tab_with_source(side, host, source_session_id, prior_disconnect, cx);
        } else if let Some(side) = nav_side {
            if let Some((fk, cwd, _)) = active_meta(&self.sftp_state, side) {
                live_refresh = Some((side, fk, cwd));
            }
            if let Some((side, fk, cwd)) = live_refresh {
                self.refresh_sftp_dir_after_disconnect(side, fk, cwd, prior_disconnect, duplicate_remote_user, cx);
            } else if let Some(old) = prior_disconnect {
                TokioRuntime::handle(cx).spawn(async move { let _ = old.close().await; });
            }
        } else if let Some(old) = prior_disconnect {
            TokioRuntime::handle(cx).spawn(async move { let _ = old.close().await; });
        }

        cx.notify();
    }

    /// A failed dial leaves no session to list. Reconnect only the original
    /// endpoint, including the pinned terminal when opened via Connected.
    fn retry_missing_sftp_session(&mut self, side: SftpPaneSide, cx: &mut Context<Self>) -> bool {
        if side == SftpPaneSide::Sidebar {
            return false;
        }
        let Some(tab) = self.sftp_state.pane(side).active_tab() else { return false };
        if tab.is_local || tab.is_disconnected_placeholder() {
            return false;
        }
        if tab.connect_request.is_some() || tab.reconnecting {
            return true;
        }
        if self.sftp_controller.session(&tab.fs_key).is_ok() {
            return false;
        }
        let tab_id = tab.id.clone();
        let source = tab.source_session_id.clone();
        let host = tab.host_id.as_deref().and_then(|id| {
            if let Some(sid) = &source {
                self.sftp_connected_hosts(cx).into_iter()
                    .find(|entry| entry.session_id == *sid && entry.host.id == id)
                    .map(|entry| entry.host)
            } else {
                self.find_host_with_group(id).map(|(host, _)| host.clone())
            }
        }).filter(|host| self.sftp_picker_endpoint_key(host, source.is_some()) == tab.fs_key);
        self.sftp_state.cancel_browse_reconnect(side, &tab_id);
        self.sftp_state.focused_side = side;
        self.sftp_state.active_popover = None;
        if let Some(host) = host {
            self.connect_sftp_host_tab_with_source(side, host, source, None, cx);
        } else if let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() {
            tab.error = Some("sftp.error.connectionLostManual".into());
        }
        cx.notify();
        true
    }

    pub(super) fn trigger_live_system_manager_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(sp_ctrl) = self.sidepanel_controller.clone() else {
            return;
        };
        let Some(sess_id) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(transport) = self.workspace_controller.sessions.get_transport(&sess_id) else {
            return;
        };
        let Some(attempt) = self.system_attempt(cx) else { return; };
        self.bind_system_source(Some(attempt),cx);
        let request = uuid::Uuid::new_v4();
        self.side_panel_state.system.refresh_request = Some(request);
        sp_ctrl.register_terminal_session(transport);
        if matches!(self.workspace_controller.sessions.session_launch_spec(&sess_id),
            Some(crate::runtime::terminal_runtime::TerminalLaunchSpec::Local(_))) {
            sp_ctrl.set_terminal_session_meta(&sess_id, netcatty_transport::system_manager::SessionExecMeta {
                is_local: true,
                ..Default::default()
            });
        }
        let tokio = TokioRuntime::handle(cx);
        let sid = sess_id.clone();
        let host_label = self
            .active_work_tab()
            .map(|t| t.title.clone())
            .unwrap_or_else(|| "host".to_string());
        LiveSidePanelController::set_system_loading(&mut self.side_panel_state, true);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let snap = tokio
                .spawn(async move {
                    sp_ctrl.refresh_system_manager(&sid).await
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(attempt)
                    || shell.side_panel_state.system.refresh_request != Some(request) { return; }
                match snap {
                    Ok(Ok(live_snap)) => {
                        LiveSidePanelController::sync_overview_to_side_panel(
                            &mut shell.side_panel_state,
                            &host_label,
                            &live_snap,
                        );
                        shell.update_system_port_endpoints(cx);
                        let expanded = shell.side_panel_state.system.expanded_tmux.clone();
                        for name in expanded { shell.load_tmux_details(&name, true, cx); }
                    }
                    Ok(Err(err)) => {
                        LiveSidePanelController::set_system_error(
                            &mut shell.side_panel_state,
                            format!("{err}"),
                        );
                    }
                    Err(err) => {
                        LiveSidePanelController::set_system_error(
                            &mut shell.side_panel_state,
                            format!("{err}"),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn handle_remote_desktop_action(
        &mut self,
        action: RemoteDesktopAction,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_work_tab().cloned() else {
            return;
        };
        self.handle_desktop_tab_action(&tab, action, cx);
    }

    pub(super) fn handle_desktop_tab_action(
        &mut self,
        tab: &WorkTabItem,
        action: RemoteDesktopAction,
        cx: &mut Context<Self>,
    ) {
        use crate::runtime::rdp_vnc_runtime::DesktopInput;
        let session_id = tab.id.clone();
        let ctrl = Arc::clone(&self.rdp_vnc_controller);
        let tokio = TokioRuntime::handle(cx);
        let live_settings=crate::chrome::remote_desktop_pane::get_live_settings(&session_id);
        let read_only=live_settings.as_ref().is_some_and(|s|s.view_only);
        match action {
            RemoteDesktopAction::PopOut(source) => {
                if source == session_id {
                    self.pop_out_desktop_tab(tab, cx);
                }
            }
            RemoteDesktopAction::OpenAiChat(source) | RemoteDesktopAction::AttachScreenToAi{session_id:source,..} if source!=session_id => return,
            RemoteDesktopAction::OpenAiChat(_) => {
                for release in crate::chrome::remote_desktop_pane::leave_canvas_for_chat(&session_id,cx) {
                    self.handle_desktop_tab_action(tab,release,cx);
                }
                self.side_panel_state.open_tool(SidePanelTool::AiCatty);
                cx.notify();
            }
            RemoteDesktopAction::AttachScreenToAi{crop,..} => {
                let Some(snapshot)=ctrl.snapshot(&session_id).filter(|s|s.status==SessionStatus::Connected) else {return;};
                let Some(frame)=snapshot.render_image else {toast_error("Failed to capture remote desktop frame",None);return;};
                let protocol=match tab.kind{WorkTabKind::Vnc=>"vnc",WorkTabKind::Rdp=>"rdp",_=>return};
                for release in crate::chrome::remote_desktop_pane::leave_canvas_for_chat(&session_id,cx) {
                    self.handle_desktop_tab_action(tab,release,cx);
                }
                self.side_panel_state.open_tool(SidePanelTool::AiCatty);
                crate::chrome::side_panel::ai_chat::desktop_frame::attach(self.input_owner, &self.side_panel_state.ai,protocol,frame.capture(),crop,cx);
                cx.notify();
            }
            RemoteDesktopAction::Screenshot { save_title } => {
                self.desktop_screenshot(tab, save_title, cx);
            }
            RemoteDesktopAction::RdpWheel { x, y, buttons, vertical, units } => {
                if read_only || tab.kind != WorkTabKind::Rdp { return; }
                crate::chrome::remote_desktop_pane::remember_pointer(&session_id, x, y, cx);
                ctrl.queue_input(&session_id, DesktopInput::Wheel { x, y, buttons, vertical, units });
            }
            RemoteDesktopAction::PointerEvent { x, y, buttons } => {
                crate::chrome::remote_desktop_pane::remember_pointer(&session_id, x, y, cx);
                ctrl.queue_input(&session_id, DesktopInput::Pointer(x, y, buttons));
            }
            RemoteDesktopAction::LockKeys { caps, num, scroll } => {
                if !read_only && tab.kind == WorkTabKind::Rdp {
                    ctrl.queue_input(&session_id, DesktopInput::LockKeys { caps, num, scroll });
                }
            }
            RemoteDesktopAction::KeyPress { keysym, pressed } => {
                if pressed && read_only {return;}
                let unicode = (tab.kind == WorkTabKind::Rdp && keysym & 0xff00_0000 == 0x0100_0000)
                    .then(|| char::from_u32(keysym & 0x00ff_ffff)).flatten();
                let code = if unicode.is_some() { 0 } else { keysym };
                ctrl.queue_input(&session_id, DesktopInput::Key(code, pressed, unicode));
            }
            RemoteDesktopAction::SendCtrlAltDel => {
                if read_only {return;}
                let keys = if tab.kind == WorkTabKind::Vnc { [0xffe3, 0xffe9, 0xffff] } else { [0x1d, 0x38, 0xe053] };
                for code in keys { ctrl.queue_input(&session_id, DesktopInput::Key(code, true, None)); }
                for code in keys.into_iter().rev() { ctrl.queue_input(&session_id, DesktopInput::Key(code, false, None)); }
            }
            RemoteDesktopAction::SendXvpAction(action_code) => {
                if read_only || tab.kind != WorkTabKind::Vnc { return; }
                let ctrl = Arc::clone(&ctrl);
                let sid = session_id.clone();
                tokio.spawn(async move {
                    let _ = ctrl.send_xvp_action(&sid, action_code).await;
                });
            }
            RemoteDesktopAction::OfferClipboardFiles(paths) if tab.kind == WorkTabKind::Rdp => {
                self.pick_desktop_files(session_id, paths, cx);
            }
            RemoteDesktopAction::SaveClipboardFile { generation, index } if tab.kind == WorkTabKind::Rdp => {
                self.save_desktop_file(session_id, generation, index, cx);
            }
            RemoteDesktopAction::OfferClipboardFiles(_) | RemoteDesktopAction::SaveClipboardFile { .. } => {}
            RemoteDesktopAction::SyncClipboard | RemoteDesktopAction::SyncClipboardOnFocus => {
                if read_only {return;}
                let auto=matches!(action,RemoteDesktopAction::SyncClipboardOnFocus);
                if auto && live_settings.as_ref().is_some_and(|s|!s.clipboard_sync) {return;}
                if let Some(item) = netcatty_ui::clipboard::read_with_files(cx) {
                    let paths: Vec<String> = item
                        .entries()
                        .iter()
                        .filter_map(|entry| match entry {
                            ClipboardEntry::ExternalPaths(ext) => Some(&ext.0),
                            _ => None,
                        })
                        .flatten()
                        .filter_map(|p| p.to_str().map(str::to_owned))
                        .collect();
                    if !paths.is_empty() {
                        if tab.kind == WorkTabKind::Rdp && live_settings.as_ref().is_some_and(|s|s.clipboard_files_enabled) {
                            ctrl.queue_input(&session_id, DesktopInput::ClipboardFiles(paths));
                        }
                    } else if let Some(text) = item.text() {
                        if auto && (text.is_empty() || ctrl.snapshot(&session_id).is_some_and(|s|s.last_clipboard.as_ref()==Some(&text))){return;}
                        ctrl.queue_input(&session_id, DesktopInput::Clipboard(text));
                    }
                }
            }
            RemoteDesktopAction::VncReadOnly(value) => {
                if tab.kind==WorkTabKind::Vnc {ctrl.queue_input(&session_id,DesktopInput::VncReadOnly(value));}
            }
            RemoteDesktopAction::RequestRefresh => ctrl.queue_input(&session_id,DesktopInput::Refresh),
            RemoteDesktopAction::SetVncQuality(quality) => {
                ctrl.queue_input(&session_id, DesktopInput::VncEncoding(quality.vnc_encoding_params()));
            }
            RemoteDesktopAction::SetLayout(source,layout) => {
                if source==session_id {ctrl.queue_input(&session_id,DesktopInput::Layout(layout));}
            }
            RemoteDesktopAction::VncAutoResize(source,width,height) => {
                if source==session_id && !read_only {ctrl.queue_input(&session_id, DesktopInput::Resize(width.into(), height.into()));}
            }
            RemoteDesktopAction::RequestResize { width, height } => {
                ctrl.queue_input(&session_id, DesktopInput::Resize(width.into(), height.into()));
            }
            RemoteDesktopAction::ToggleRecording => self.toggle_desktop_recording(&session_id,cx),
            RemoteDesktopAction::CertificateDecision(accept) => {
                ctrl.respond_certificate(&session_id, accept);
                cx.notify();
            }
            RemoteDesktopAction::OpenSystem => {
                if let Some(hid) = tab.host_id.as_deref() {self.launch_system_desktop(&tab.id,hid,tab.kind,cx);}
            }
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            RemoteDesktopAction::ReconnectForFolders => {
                tokio.spawn(ctrl.close_session(&session_id));
                self.start_tab_session(tab, true, cx);
                cx.notify();
            }
            RemoteDesktopAction::Reconnect => {
                crate::chrome::remote_desktop_pane::prepare_reconnect(&session_id, cx);
                tokio.spawn(ctrl.close_session(&session_id));
                self.ensure_live_session_for_tab(tab, cx);
                cx.notify();
            }
            RemoteDesktopAction::CloseSession(source) => {
                if source != session_id || !matches!(tab.kind, WorkTabKind::Vnc | WorkTabKind::Rdp) {
                    return;
                }
                if let Some(workspace) = self.workspace_controller.workspace_for_session(&source, cx).map(str::to_owned) {
                    self.close_terminal_pane(&workspace, &source, cx);
                } else {
                    self.close_tab(&source, cx);
                }
                cx.notify();
            }
            RemoteDesktopAction::Disconnect => {
                tokio.spawn(ctrl.disconnect_session(&session_id));
                if let Some(item)=self.tabs.iter_mut().find(|t| t.id==session_id) { item.status=SessionStatus::Disconnected; }
                cx.notify();
            }
        }
    }

    pub(super) fn sync_browser_address_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.side_panel_state.browser.url.clone();
        self.browser_address_input
            .update(cx, |s, cx| s.set_value(url, window, cx));
    }

}

#[cfg(all(test, feature = "ui-tests"))]
mod clear_tests;

#[cfg(all(test, feature = "ui-tests"))]
mod transfer_window_tests;
