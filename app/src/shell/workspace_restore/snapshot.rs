use super::*;

// A nested shell can report a different directory from the PTY leader.
// Probe the leader only when the terminal has no live report.
pub(super) fn local_copy_directory(
    live: Option<&str>,
    saved: Option<&str>,
    probe: impl FnOnce() -> Option<String>,
) -> Option<String> {
    live.map(str::to_owned).or_else(probe).or_else(|| saved.map(str::to_owned))
}

impl NetcattyShell {
    pub(in crate::shell) fn snapshot_terminal_workspace(&self, id: &str, cx: &App) -> Option<RestoredWorkspace> {
        let workspace = self.workspace_controller.get_workspace(id)?;
        let ws = workspace.read(cx);
        let mut panes = BTreeMap::new();
        let mut session_font_sizes = BTreeMap::new();
        let mut session_charsets = BTreeMap::new();
        let mut session_names = BTreeMap::new();
        let mut awaiting_reconnect = Vec::new();
        for sid in ws.root.collect_session_ids() {
            let entity = ws.session(&sid, cx)?;
            let session = entity.read(cx);
            if session.restore_disconnected {
                awaiting_reconnect.push(sid.clone());
            }
            if !session.encoding.is_empty() {
                session_charsets.insert(sid.clone(), session.encoding.clone());
            }
            if let Some(name) = session.custom_name.clone() {
                session_names.insert(sid.clone(), name);
            }
            if let Some(size) = session.session_font_size {
                session_font_sizes.insert(sid.clone(), size);
            }
            if let Some((_, snapshot)) = ws.panes.get(&sid).and_then(|view| view.read(cx).embedded.as_ref()) {
                panes.insert(sid, snapshot.as_ref().clone());
                continue;
            }
            let spec = self
                .workspace_controller
                .sessions
                .session_launch_spec(&sid)?;
            panes.insert(sid.clone(), snapshot_pane(session, spec));
        }
        let mut local_mount_order = Vec::new();
        if panes.len() > 1 && panes.values().all(|pane| pane.protocol == "local") {
            local_mount_order.extend(panes.keys().cloned());
            local_mount_order.sort_by_key(|id| self.workspace_controller.sessions.mount_sequence(id));
        }
        Some(RestoredWorkspace {
            local_mount_order,
            awaiting_reconnect,
            session_names,
            generated_title: ws.generated_title,
            custom_name: ws.custom_name.clone(),
            anchor_chat_id: ws.anchor_chat_id.clone(),
            session_charsets,
            session_font_sizes,
            root: ws.root.clone(),
            focused_session_id: ws.focused_session_id.clone(),
            view_mode: ws.view_mode,
            // Persist only pinned rows so restoration keeps tree-following rows dynamic.
            focus_session_order: ws.focus_session_order.clone(),
            explicit_workspace: self.workspace_tab_ids.contains(id),
            panes,
        })
    }

    /// Explicit focus wins. Only rank chats when that member is leaving and
    /// more than one pane will survive. The view handles empty and solo roots.
    fn focus_after_member_loss(&self, tab: &str, departing: &str, cx: &App) -> Option<String> {
        let workspace = self.workspace_controller.get_workspace(tab)?;
        let view = workspace.read(cx);
        if view.focused_session_id != departing || view.root.pane_count() < 3 {
            return None;
        }
        let mut members = view.root.collect_session_ids();
        members.retain(|id| id != departing);
        let persisted = self.vault_runtime.as_ref()
            .and_then(|vault| vault.payload().ai_sessions.as_deref())
            .unwrap_or_default();
        crate::chrome::side_panel::ai_chat::recent_workspace_member(
            &self.side_panel_state.ai, tab, &members, persisted, cx,
        )
    }

    fn apply_surviving_focus(&self, tab: &str, member: Option<String>, cx: &mut App) {
        if let Some(id) = member {
            if let Some(workspace) = self.workspace_controller.get_workspace(tab) {
                workspace.update(cx, |view, cx| {
                    if view.focused_session_id != id {
                        view.set_focused(id, cx);
                    }
                });
            }
        }
    }

    pub(in crate::shell) fn detach_terminal_pane(
        &mut self,
        source: &str,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        let keep_workspace = self.is_workspace_add_target(source, cx);
        let focus = self.focus_after_member_loss(source, session_id, cx);
        let (detached, remaining) = if let Some(tab) = self.workspace_desktop_tab(session_id,cx) {
            // Keep the live controller, prompts and framebuffer keyed by the same ID.
            let Some(ws) = self.workspace_controller.get_workspace(source) else {return};
            if self.tabs.iter().any(|t|t.id==session_id) || ws.update(cx,|ws,cx| ws.take_pane(session_id,cx)).is_none() {return;}
            self.tabs.push(tab);
            (session_id.to_owned(),ws.read(cx).root.pane_count()>0)
        } else {
            let detached = format!("tab-detached-{}", uuid::Uuid::new_v4());
            let Some(remaining) = self.workspace_controller.detach_pane(source, session_id, detached.clone(), cx)
            else {return};
            (detached,remaining)
        };
        self.apply_surviving_focus(source, focus, cx);
        let source_override = self.transient_hosts.get(source).cloned();
        let local = self.local_sessions.get(source).cloned();
        // Either pane can become the sole session of a regular tab after detaching.
        self.sync_single_pane_tab(&detached, source_override.as_ref(), local.as_ref(), cx);
        if remaining {
            self.workspace_tab_ids.insert(source.into());
            self.sync_single_pane_tab(source, source_override.as_ref(), local.as_ref(), cx);
        } else if keep_workspace {
            // An explicit workspace survives its last member (#4098). Its side
            // panel stays on the workspace tab; the orphan does not inherit it.
            self.clear_empty_workspace_host(source, cx);
            self.finish_last_chat_member(source, session_id, cx);
        } else {
            // The implicit tab is going away, same as a workspace id disappearing
            // in `useTerminalLayerEffects`: demote its side panel onto the orphan.
            self.side_panel_state.apply_workspace_tab_remap(
                &crate::chrome::side_panel::SidePanelTabRemap::Demote {
                    from_tab_id: source.to_owned(),
                    to_tab_ids: vec![detached.clone()],
                    preferred_to_tab_id: Some(detached.clone()),
                },
            );
            self.close_tab(source, cx);
        }
        if keep_workspace && detached != session_id {
            // The workspace keeps its layout. Only restore an orphan's own
            // parked layout, never the layout of a different member.
            self.side_panel_state.apply_workspace_tab_remap(
                &crate::chrome::side_panel::SidePanelTabRemap::Promote {
                    from_tab_ids: vec![session_id.to_owned()],
                    to_tab_id: detached.clone(),
                    preferred_from_tab_id: None,
                },
            );
        }
        if let Some(workspace) = self.workspace_controller.get_workspace(&detached) {
            self.observe_terminal_workspace(&detached, &workspace, cx);
            workspace.update(cx, |view, _| view.request_restore_keyboard_focus());
        }
        self.set_active_tab_id(detached);
        self.prune_stale_session_runtime_maps(cx);
        self.persist_session_tabs(cx);
    }

    /// Copy the member session's side-panel maps onto this workspace tab.
    /// Mirrors the promote emitted when `convertSessionToWorkspace` mints a
    /// workspace (`useTerminalLayerEffects`). The native tab id is stable, so
    /// an existing workspace entry is left in place and a session-keyed map is
    /// copied only when the workspace tab does not already own one.
    pub(in crate::shell) fn promote_side_panel_for_workspace(&mut self, tab_id: &str, cx: &App) {
        let Some(workspace) = self.workspace_controller.get_workspace(tab_id) else {
            return;
        };
        let view = workspace.read(cx);
        let mut from_tab_ids = view.root.collect_session_ids();
        if !from_tab_ids.iter().any(|id| id == tab_id) {
            from_tab_ids.insert(0, tab_id.to_owned());
        }
        let preferred = view
            .panes
            .contains_key(&view.focused_session_id)
            .then(|| view.focused_session_id.clone())
            .or_else(|| from_tab_ids.first().cloned());
        self.side_panel_state.apply_workspace_tab_remap(
            &crate::chrome::side_panel::SidePanelTabRemap::Promote {
                from_tab_ids,
                to_tab_id: tab_id.to_owned(),
                preferred_from_tab_id: preferred,
            },
        );
    }

    pub(super) fn finish_last_chat_member(&self, tab: &str, member: &str, cx: &mut Context<Self>) {
        crate::chrome::side_panel::ai_chat::global_manager::finish_last_member(
            &self.side_panel_state.ai, tab, member, &self.chat_locations(cx), cx,
        );
    }

    pub(super) fn clear_empty_workspace_host(&mut self, id: &str, cx: &App) {
        // Release the departed pane's endpoint metadata while keeping the workspace identity.
        if self.active_tab_id == id {
            self.active_host_id = None;
        }
        self.local_sessions.remove(id);
        let temporary = self.transient_hosts.remove(id)
            .is_some_and(|host| !netcatty_domain::appearance::is_saved_vault_host(Some(&host)));
        self.selected_protocol_ports.remove(id);
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            if temporary {
                tab.title = self.workspace_controller.get_workspace(id)
                    .and_then(|workspace| workspace.read(cx).custom_name.clone())
                    .unwrap_or_else(|| "Workspace".into());
            }
            tab.kind = WorkTabKind::Local;
            tab.host_id = None;
            tab.address = None;
            tab.distro = None;
            tab.status = SessionStatus::Disconnected;
        }
    }

    pub(in crate::shell) fn close_terminal_pane(&mut self, tab: &str, sid: &str, cx: &mut Context<Self>) {
        self.close_with_sidebar_editors(tab.to_owned(), Some(sid.to_owned()), cx);
    }

    pub(in crate::shell) fn close_terminal_pane_now(&mut self, tab: &str, sid: &str, cx: &mut Context<Self>) {
        self.catty_opened_sessions.forget_session(sid);
        self.catty_reconnect_budget.clear(sid);
        let keep_workspace = self.is_workspace_add_target(tab, cx);
        if !keep_workspace {
            self.close_tab(tab, cx);
            return;
        }
        if let Some(controller) = &self.sidepanel_controller {
            controller.unregister_terminal_session(sid);
        }
        self.command_history.remote.remove(sid);
        self.script_recorder.stop(sid);
        self.stop_connect_run_for_session(sid);
        self.script_triggers.clear_session(sid);
        self.release_workspace_desktop(sid, cx);
        let focus = self.focus_after_member_loss(tab, sid, cx);
        let remaining = self.workspace_controller.close_pane(tab, sid, cx);
        self.apply_surviving_focus(tab, focus, cx);
        self.workspace_tab_ids.insert(tab.to_owned());
        if remaining {
            let host = self.transient_hosts.get(tab).cloned();
            let local = self.local_sessions.get(tab).cloned();
            self.sync_single_pane_tab(tab, host.as_ref(), local.as_ref(), cx);
        } else {
            self.clear_empty_workspace_host(tab, cx);
            self.finish_last_chat_member(tab, sid, cx);
        }
        self.prune_stale_session_runtime_maps(cx);
        self.persist_session_tabs(cx);
        cx.notify();
    }

    pub(in crate::shell) fn sync_single_pane_tab(
        &mut self,
        id: &str,
        source_override: Option<&netcatty_domain::models::Host>,
        source_local: Option<&RestoredLocalShell>,
        cx: &App,
    ) {
        let Some(workspace) = self.workspace_controller.get_workspace(id) else {
            return;
        };
        let ws = workspace.read(cx);
        if ws.root.pane_count() != 1 {
            return;
        }
        let Some(entity) = ws.session(&ws.focused_session_id, cx) else { return };
        let session = entity.read(cx);
        if let Some(desktop)=self.workspace_desktop_tab(&session.session_id,cx) {
            self.local_sessions.remove(id);
            self.transient_hosts.remove(id);
            self.selected_protocol_ports.remove(id);
            if let Some(tab)=self.tabs.iter_mut().find(|t|t.id==id) {
                tab.kind=WorkTabKind::Ssh;
                tab.host_id=desktop.host_id;
                tab.address=desktop.address;
                tab.distro=desktop.distro;
                tab.status=desktop.status;
            }
            return;
        }
        let Some(spec) = self
            .workspace_controller
            .sessions
            .session_launch_spec(&session.session_id)
        else {
            return;
        };
        let saved = snapshot_pane(session, spec);
        let kind = if saved.protocol == "local" {
            WorkTabKind::Local
        } else {
            WorkTabKind::Ssh
        };
        let mut tab = WorkTabItem {
            id: id.to_owned(),
            title: session
                .custom_name
                .clone()
                .unwrap_or_else(|| saved.title.clone()),
            kind,
            distro: session.manual_distro.clone().or(saved.distro),
            host_id: saved.host_id.clone().filter(|_| !session.ephemeral_host),
            address: saved.address,
            status: session.status.into(),
        };
        if let Some(host) = source_override.filter(|host| Some(&host.id) == saved.host_id.as_ref())
        {
            self.transient_hosts.insert(id.into(), host.clone());
        } else {
            self.transient_hosts.remove(id);
        }
        if let Some(selection) = HostProtocol::from_name(&saved.protocol).zip(saved.selected_port) {
            self.selected_protocol_ports.insert(id.into(), selection);
        } else {
            self.selected_protocol_ports.remove(id);
        }
        if kind == WorkTabKind::Local {
            let mut local = saved.local;
            if let Some(host) = tab
                .host_id
                .as_deref()
                .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
            {
                local.local_shell_name = host.local_shell_name.clone();
                local.local_shell_icon = host.local_shell_icon.clone();
            } else if let Some(source) =
                source_local.filter(|source| source.local_shell == local.local_shell)
            {
                local.local_shell_name = source.local_shell_name.clone();
                local.local_shell_icon = source.local_shell_icon.clone();
            }
            self.local_sessions.insert(id.into(), local);
        } else {
            self.local_sessions.remove(id);
        }
        if let Some(current) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            // A workspace keeps its own title when the other panes leave.
            tab.title = ws.custom_name.clone().unwrap_or_else(|| current.title.clone());
            *current = tab;
        } else {
            self.tabs.push(tab);
        }
    }

    pub(in crate::shell) fn schedule_cwd_persist(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(std::time::Duration::from_millis(250));
        // Replacing the task cancels the previous timer. Read the current tab and pane
        // membership at write time so a close or detach during the delay is respected.
        self.pending_cwd_persist = Some(cx.spawn(async move |shell, cx| {
            timer.await;
            let _ = shell.update(cx, |shell, cx| {
                if !shell.is_quitting {
                    shell.persist_session_tabs(cx);
                }
            });
        }));
    }

    pub(in crate::shell) fn persist_session_tabs(&self, cx: &App) {
        if self.is_quitting || self.window_role == ShellWindowRole::SessionPeer {
            return;
        }
        let Some(store) = &self.settings_runtime else {
            return;
        };
        let mut visible = Vec::new();
        let mut layouts = BTreeMap::new();
        let mut selections = std::borrow::Cow::Borrowed(&self.selected_protocol_ports);
        let mut locals = std::borrow::Cow::Borrowed(&self.local_sessions);
        let manual = |id: Option<&str>| self.vault_runtime.as_ref().is_some_and(|v| v.requires_manual_recovery(id));
        for tab in self.tabs.iter().filter(|tab| !self.catty_opened_sessions.is_silent(&tab.id)) {
            let mut tab = tab.clone();
            if let Some(mut layout) = self.snapshot_terminal_workspace(&tab.id, cx)
                .or_else(|| self.restored_workspaces.get(&tab.id).cloned())
            {
                let excluded = layout.panes.keys().filter(|sid| {
                    manual(layout.panes[*sid].host_id.as_deref()) || self.workspace_controller.sessions.get_session(sid)
                        .is_some_and(|entity| entity.read(cx).is_external_mcp_owned())
                }).cloned().collect::<Vec<_>>();
                if !excluded.is_empty() || manual(tab.host_id.as_deref()) {
                    if !layout.explicit_workspace {
                        continue;
                    }
                    // The original tab may itself have belonged to the agent. Derive
                    // its saved endpoint only from remaining panes, never the old tab.
                    selections.to_mut().remove(&tab.id);
                    locals.to_mut().remove(&tab.id);
                    if !layout.prune_restore_panes(excluded) {
                        layout.clear_restore_panes(&tab.id);
                    }
                    tab.title = layout.custom_name.clone().unwrap_or_else(|| "Workspace".into());
                    tab.host_id = None;
                    tab.address = None;
                    tab.distro = None;
                    tab.kind = if layout.panes.is_empty() { WorkTabKind::Local } else { WorkTabKind::Ssh };
                }
                layouts.insert(tab.id.clone(), layout);
            } else if manual(tab.host_id.as_deref()) {
                continue;
            }
            visible.push(tab);
        }
        let desktop_clones = self.desktop_targets.iter().filter_map(|(id, target)| {
            target.clone_source().map(|source| (id.clone(), source))
        }).collect();
        if let Err(error) = store.save_session_workspaces(
            Some(&self.active_tab_id),
            &visible,
            &selections,
            &locals,
            &desktop_clones,
            layouts,
        ) {
            toast_error(error.to_string(), None);
        }
    }

    pub(in crate::shell) fn observe_terminal_workspace(
        &self,
        id: &str,
        workspace: &Entity<SplitWorkspaceView>,
        cx: &mut Context<Self>,
    ) {
        use netcatty_terminal::workspace::FocusSidebarWidth;
        let owner = cx.weak_entity();
        let workspace_id = id.to_owned();
        workspace.update(cx, |ws, cx| {
            let drop_owner = owner.clone();
            let drop_id = workspace_id.clone();
            ws.focus_sidebar_drop_target = Some(std::rc::Rc::new(move |sidebar, colors| {
                let owner = drop_owner.clone();
                let id = drop_id.clone();
                let fill = netcatty_terminal::themes::mix_srgb_hsla(colors.surface_fg, colors.surface_bg, 0.08);
                crate::chrome::vault::host_drag::focus_sidebar_target(sidebar, fill, move |host_id, w, cx| {
                    let _ = owner.update(cx, |shell, cx| {
                        if shell.app_locked || shell.app_lock_runtime.read(cx).is_locked()
                            || shell.active_tab_id != id || !shell.is_workspace_add_target(&id, cx) {
                            return;
                        }
                        let Some(ws) = shell.workspace_controller.get_workspace(&id) else { return };
                        if ws.read(cx).view_mode != netcatty_terminal::WorkspaceViewMode::Focus {
                            return;
                        }
                        match shell.append_workspace_targets(&id, false, &[host_id], cx) {
                            Ok(new) if !new.is_empty() => ws.update(cx, |ws,cx| ws.focus_active_pane(w, cx)),
                            Ok(_) => {}
                            Err(error) => { toast_error(error, None); }
                        }
                    });
                })
            }));
            ws.on_focus_row_menu = Some(std::rc::Rc::new(move |sid, anchor, window, cx| {
                let _ = owner.update(cx, |shell, cx| {
                    if shell.app_locked || shell.active_tab_id != workspace_id { return; }
                    let Some(workspace) = shell.workspace_controller.get_workspace(&workspace_id) else { return };
                    let ws = workspace.read(cx);
                    if !ws.panes.contains_key(&sid) { return; }
                    shell.top_bar_popover = None;
                    shell.tab_context_menu = Some(TopTabContextMenuState {
                        focus: netcatty_ui::overlay::MenuFocus::open(window, cx),
                        anchor, can_rename: true, editor_detached: None,
                        kind: TopTabContextKind::FocusRow { session_id: sid },
                        tab_id: workspace_id.clone(), tab_index: 0, total_tabs: 0,
                    });
                    cx.notify();
                });
            }));
            cx.observe_global::<FocusSidebarWidth>(|_, cx| cx.notify()).detach();
        });
        cx.subscribe(workspace, |shell, workspace, event: &netcatty_terminal::workspace::PaneDragDroppedOutside, cx| {
            shell.handle_pane_drag_dropped_outside(&workspace, event, cx);
        }).detach();
        cx.subscribe(workspace, |shell, _, width: &FocusSidebarWidth, _| {
            if let Some(settings) = &mut shell.settings_runtime {
                if let Err(error) = settings.update_local_ui(FocusSidebarWidth::STORAGE_KEY, |value: &mut f32| *value = width.0) {
                    toast_error(error.to_string(), None);
                }
            }
        }).detach();
        let id = id.to_owned();
        let mut last = self.snapshot_terminal_workspace(&id, cx);
        cx.observe(workspace, move |shell, _, cx| {
            let next = shell.snapshot_terminal_workspace(&id, cx);
            if next != last {
                last = next;
                shell.persist_session_tabs(cx);
            }
            cx.notify();
        })
        .detach();
    }

    pub(super) fn pane_launch_from_restore(
        &self,
        workspace: &str,
        pane: &SessionRestoreTab,
    ) -> Option<TerminalLaunchSpec> {
        if matches!(pane.protocol.as_str(), "vnc" | "rdp") { return None; }
        if let Some(reason) = pane.host_id.as_deref().and_then(|id| self.host_execution_error(workspace, id)) {
            toast_error(reason, None);
            return None;
        }
        // Bind the snapshot to the exact saved provider. Deleted or repurposed hosts
        // cannot fall through to a cached local shell, serial device or network target.
        let provider = pane.host_id.as_deref()
            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
            .filter(|h| h.protocol.as_ref().is_some_and(|p| p.built_in().is_none()));
        if provider.is_some() || pane.protocol.starts_with("plugin:") {
            let host = provider?;
            if host.protocol.as_ref()?.as_str() != pane.protocol || pane.ssh_transport.is_some()
                || pane.network_target.is_some() || pane.selected_port.is_some()
            {
                return None;
            }
            return TerminalLaunchSpec::plugin(host);
        }
        if pane.protocol == "local" && pane.ssh_transport.is_none() {
            let mut cfg = LocalPtyConfig::default();
            let host = pane
                .host_id
                .as_deref()
                .and_then(|id| self.resolved_session_host(workspace, id));
            crate::runtime::local_shell::configure_from_snapshot(
                &mut cfg, &pane.local, None, host.as_ref(), self.settings_runtime.as_ref(),
            );
            return Some(TerminalLaunchSpec::Local(cfg));
        }
        if pane.protocol == "serial" && pane.ssh_transport.is_none() {
            if let Some(device) = &pane.serial_config {
                let host = pane.host_id.as_deref().and_then(|id| self.resolved_session_host(workspace, id));
                let mut config = netcatty_transport::types::SerialConfig::default();
                if let Err(message) = crate::runtime::serial_device::apply(&mut config, device) {
                    toast_error(message, None);
                    return None;
                }
                crate::runtime::serial_device::configure_backspace(&mut config, host.as_ref());
                if let Some(host) = host {
                    if let Err(message) = crate::runtime::serial_device::configure_host_login(&mut config, &host, self.vault_runtime.as_ref()) {
                        toast_error(message, None);
                        return None;
                    }
                }
                return Some(TerminalLaunchSpec::Serial(config));
            }
        }
        let Some(id) = pane.host_id.as_deref() else {
            return self.missing_host_launch(pane);
        };
        // Saved profiles may occur several times in one workspace, each with a
        // different protocol or port. A tab override belongs only to its original pane.
        // Older workspace snapshots can have just a tab-level port override.
        let has_saved_port = pane.selected_port.is_some()
            && self.vault_runtime.as_ref().is_some_and(|v| v.find_domain_host(id).is_some());
        let source = if has_saved_port {
            ""
        } else {
            workspace
        };
        // Only an absent profile may fall back to its recorded address. A
        // credential error must not silently remove a required proxy or bastion.
        if self.session_host(source, id).is_none() {
            return self.missing_host_launch(pane);
        }
        let mut host = self.resolved_session_host(source, id)?;
        if host.protocol.as_ref().is_some_and(|p| p.built_in().is_none()) {
            return None;
        }
        let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        entry.protocol = HostProtocol::from_name(&pane.protocol)?;
        let mut spec = if pane.ssh_transport.is_some() || entry.protocol == HostProtocol::Ssh {
            if let Some(selection) = &pane.ssh_transport {
                selection.apply_to_host(&mut host);
            } else {
                // Old panes recorded the SSH transport badge but had no separate flag snapshot.
                host.protocol = Some(crate::runtime::vault_runtime::ui_proto_to_domain(HostProtocol::Ssh));
            }
            host.port = pane.network_target.as_ref().map(|target| target.port)
                .unwrap_or(pane.selected_port).or(host.port);
            self.terminal_destination_launch(source, &entry, Some(&host))?
        } else {
            self.terminal_launch_for_host(source, &entry, self.quick_session_password(source, id))?
        };
        let port = match spec {
            TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Telnet(_) | TerminalLaunchSpec::Mosh(_) => pane
                .network_target.as_ref().map(|target| target.port).unwrap_or(pane.selected_port),
            // Older GPUI ET panes stored the ET service port as selectedPort.
            // Only a structured target records the independent SSH bootstrap port.
            TerminalLaunchSpec::EternalTerminal(_) => pane.network_target.as_ref().and_then(|t| t.port),
            _ => pane.selected_port,
        };
        if let Some(port) = port {
            match &mut spec {
                TerminalLaunchSpec::Ssh(c) => c.port = port,
                TerminalLaunchSpec::Telnet(c) => c.port = host.telnet_port.unwrap_or(port),
                TerminalLaunchSpec::Mosh(c) => {
                    c.port = port;
                    if let Some(ssh) = &mut c.ssh {
                        ssh.port = port;
                    }
                }
                TerminalLaunchSpec::EternalTerminal(c) => c.set_ssh_port(port),
                TerminalLaunchSpec::Plugin(_) | TerminalLaunchSpec::Serial(_) | TerminalLaunchSpec::Local(_) => {}
            }
        }
        Some(spec)
    }

    pub(in crate::shell) fn bind_local_startup(
        &self,
        entity: &Entity<netcatty_terminal::TerminalSessionEntity>,
        session_id: &str,
        host_id: &str,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let sid = session_id.to_owned();
        let hid = host_id.to_owned();
        entity.update(cx, |s, _| {
            let initial_mode = s.startup_line_delay;
            let inferred_target = s.network_target.clone();
            s.resolve_local_startup = Some(std::rc::Rc::new(move |cx| {
                let owner = owner.upgrade()?;
                let shell = owner.read(cx);
                let TerminalLaunchSpec::Local(dial) = shell
                    .workspace_controller
                    .sessions
                    .session_launch_spec(&sid)?
                else {
                    return None;
                };
                let host = shell.resolved_session_host("", &hid);
                if let Some(target) = &inferred_target {
                    if let Some(host) = host.filter(|host| {
                        let live = Self::terminal_host_endpoint(host);
                        live.hostname == target.hostname && live.username == target.username
                            && live.port.unwrap_or(22) == target.port.unwrap_or(22)
                            && host.protocol.as_ref().is_none_or(|p| p.as_str() == "ssh")
                    }) {
                        let delay = host.startup_command_run_mode == Some(netcatty_domain::models::MultiLineRunMode::LineDelay);
                        return host.startup_command.map(|cmd| (cmd, delay));
                    }
                    return dial.startup_command.clone().map(|cmd| (cmd, initial_mode));
                }
                let mut live = LocalPtyConfig::default();
                crate::runtime::local_shell::configure_from_snapshot(
                    &mut live,
                    &crate::runtime::local_shell::snapshot(dial),
                    None,
                    host.as_ref(),
                    shell.settings_runtime.as_ref(),
                );
                if dial.program != live.program || dial.args != live.args || dial.cwd != live.cwd {
                    // A live host hydrating an unknown snapshot field may now describe a
                    // different launch. Keep the command from this exact boot in that case.
                    return dial.startup_command.clone().map(|cmd| (cmd, initial_mode));
                }
                let line_delay = host.as_ref().and_then(|h| h.startup_command_run_mode)
                    == Some(netcatty_domain::models::MultiLineRunMode::LineDelay);
                live.startup_command.map(|cmd| (cmd, line_delay))
            }));
        });
    }

    pub(in crate::shell) fn cloned_pane_launch(
        &self,
        session_id: &str,
        inherit_local_cwd: bool,
        cx: &App,
    ) -> Option<TerminalLaunchSpec> {
        if let Some(reason) = self.session_execution_error(session_id, cx) {
            toast_error(reason, None);
            return None;
        }
        let sessions = &self.workspace_controller.sessions;
        let mut spec = sessions.session_launch_spec(session_id)?.clone();
        if let TerminalLaunchSpec::Local(config) = &mut spec {
            let source = sessions.get_session(session_id)?;
            let source = source.read(cx);
            if source.network_target.is_some() {
                return Some(spec);
            }
            let host = source
                .host_id
                .as_deref()
                .and_then(|id| self.resolved_session_host("", id));
            let snapshot = crate::runtime::local_shell::snapshot(config);
            let cwd = if inherit_local_cwd {
                local_copy_directory(source.live_cwd(), source.cwd.as_deref(), || {
                    #[cfg(target_os = "linux")]
                    {
                        let pid = sessions.local_shell_pid(session_id)?;
                        let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
                        netcatty_transport::local_pty::sanitize_probed_cwd(path.to_str()?)
                    }
                    #[cfg(not(target_os = "linux"))]
                    None
                })
            } else {
                None
            };
            crate::runtime::local_shell::configure_from_snapshot(
                config,
                &snapshot,
                cwd.as_deref(),
                host.as_ref(),
                self.settings_runtime.as_ref(),
            );
        }
        Some(spec)
    }

    pub(in crate::shell) fn reconnect_terminal_session(&mut self, sid: &str, cx: &mut Context<Self>) -> bool {
        if let Some(reason) = self.session_execution_error(sid, cx) {
            toast_error(reason, None);
            return false;
        }
        let Some(session) = self.workspace_controller.sessions.get_session(sid) else {
            return false;
        };
        // A scheduled SSH retry displays as Reconnecting before any dial is in flight.
        if matches!(
            session.read(cx).status,
            netcatty_terminal::SessionStatus::Connecting | netcatty_terminal::SessionStatus::Reconnecting
        ) {
            return false;
        }
        let source = session.read(cx);
        if let Some(dial) = self.workspace_controller.sessions.session_launch_spec(sid) {
            let saved_ssh = source.ssh_transport.is_some()
                || matches!(dial, TerminalLaunchSpec::Ssh(config) if !config.startup_command_is_session_override)
                || (matches!(dial, TerminalLaunchSpec::Local(_)) && source.network_target.is_some());
            // Re-read saved login and startup settings on retry. A serial session
            // keeps its captured device parameters; Telnet follows the dedicated port.
            let saved_profile = matches!(dial, TerminalLaunchSpec::Telnet(_) | TerminalLaunchSpec::Serial(_))
                && source.host_id.is_some() && !source.ephemeral_host;
            // Imported remote panes may have waited through edits to credentials,
            // routing or startup commands before the first explicit reconnect.
            let waiting_remote = source.restore_disconnected && !matches!(dial, TerminalLaunchSpec::Local(_));
            if waiting_remote && source.host_id.as_deref().is_some_and(|id| {
                self.vault_runtime.as_ref().and_then(|vault| vault.find_domain_host(id)).is_none()
            }) {
                return false;
            }
            if matches!(dial, TerminalLaunchSpec::Plugin(_))
                || waiting_remote
                || ((saved_ssh || saved_profile) && !source.restore_disconnected)
            {
                let pane = snapshot_pane(source, dial);
                return self.reconnect_saved_pane(sid, &session, pane, cx);
            }
        }
        if matches!(
            self.workspace_controller.sessions.session_launch_spec(sid),
            Some(TerminalLaunchSpec::Local(_))
        ) {
            if let Some(TerminalLaunchSpec::Local(config)) = self.cloned_pane_launch(sid, false, cx)
            {
                self.workspace_controller
                    .sessions
                    .update_local_launch(sid, config);
                if let Some(entity) = self.workspace_controller.sessions.get_session(sid) {
                    let hid = entity.read(cx).host_id.clone();
                    let host = hid
                        .as_deref()
                        .and_then(|id| self.resolved_session_host("", id));
                    entity.update(cx, |s, _| {
                        if !s.restore_disconnected {
                            s.pending_initial_cwd = None;
                        }
                        s.startup_line_delay =
                            host.as_ref().and_then(|h| h.startup_command_run_mode)
                                == Some(netcatty_domain::models::MultiLineRunMode::LineDelay);
                    });
                    if let Some(hid) = hid {
                        self.bind_local_startup(&entity, sid, &hid, cx);
                    }
                }
            }
        }
        let input_compatibility = self.saved_ssh_input_compatibility(sid, cx);
        self.workspace_controller.sessions.set_next_ssh_input_compatibility(sid, input_compatibility);
        self.workspace_controller.sessions.reconnect_session(sid, cx)
    }

}
