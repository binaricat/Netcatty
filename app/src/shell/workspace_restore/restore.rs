use super::*;

// A snapshot may contain an alias, an obsolete program or no program at all.
// Check the resolved launch before queuing a POSIX command, including SSH
// localhost and deleted-host fallbacks that have no current Vault identity.
pub(super) fn supports_restored_directory(launch: &TerminalLaunchSpec) -> bool {
    match launch {
        TerminalLaunchSpec::Ssh(config) => !config.is_network_device,
        TerminalLaunchSpec::Local(config) => {
            let Some(program) = config.program.as_deref() else { return false };
            let name = program.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
            !name.is_empty() && !matches!(name.trim_end_matches(".exe"), "cmd" | "powershell" | "pwsh")
        }
        _ => false,
    }
}


impl NetcattyShell {
    pub(super) fn reconnect_saved_pane(
        &mut self,
        sid: &str,
        session: &Entity<netcatty_terminal::TerminalSessionEntity>,
        pane: SessionRestoreTab,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(workspace) = self.workspace_controller.workspace_for_session(sid, cx) else {
            return self.workspace_controller.sessions.reconnect_session(sid, cx);
        };
        let Some(launch) = self.pane_launch_from_restore(workspace, &pane) else {
            return false;
        };
        let host = pane.host_id.as_deref().and_then(|id| self.resolved_session_host(workspace, id));
        let tab = self.tabs.iter().find(|tab| tab.id == workspace).cloned().map(|mut tab| {
            tab.host_id = pane.host_id;
            tab.distro = host.as_ref().and_then(|host| host.distro.clone()).or(pane.distro);
            tab
        });
        session.update(cx, |session, _| {
            if !session.restore_disconnected {
                session.pending_initial_cwd = None;
            }
            session.startup_line_delay = host.as_ref().and_then(|host| host.startup_command_run_mode)
                == Some(netcatty_domain::models::MultiLineRunMode::LineDelay);
        });
        let restarted = self.workspace_controller.sessions.reconnect_session_with_launch(sid, Some(launch), cx);
        if restarted {
            if let Some(tab) = tab {
                self.bind_terminal_transport(&tab, session, sid, cx);
            }
        }
        restarted
    }

    pub(in crate::shell) fn reconnect_focused_terminal(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        self.workspace_controller
            .focused_session_id(id, cx)
            .is_some_and(|sid| self.reconnect_terminal_session(&sid, cx))
    }

    pub(in crate::shell) fn cloned_pane_for_workspace(
        &self,
        workspace: &str,
        sid: &str,
        action: TerminalCopyAction,
        cx: &App,
    ) -> Option<TerminalLaunchSpec> {
        let sessions = &self.workspace_controller.sessions;
        let source = sessions.get_session(sid)?;
        let source = source.read(cx);
        let dial = sessions.session_launch_spec(sid)?;
        let hid = source.host_id.as_deref().unwrap_or_default();
        let host_tab = self.cloned_host_scope(workspace, hid, action);
        if source.ssh_transport.is_some() || matches!(dial, TerminalLaunchSpec::Plugin(_)) {
            return self.pane_launch_from_restore(host_tab, &snapshot_pane(source, dial));
        }
        if matches!(dial, TerminalLaunchSpec::Serial(_)) {
            // The session owns the device parameters; login and startup use the current host.
            return self.pane_launch_from_restore(host_tab, &snapshot_pane(source, dial));
        }
        if matches!(dial, TerminalLaunchSpec::Local(_)) && source.network_target.is_some() {
            return self.pane_launch_from_restore(host_tab, &snapshot_pane(source, dial));
        }
        let is_network = matches!(
            dial,
            TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Telnet(_) | TerminalLaunchSpec::Mosh(_)
                | TerminalLaunchSpec::EternalTerminal(_)
        );
        if !is_network {
            return self.cloned_pane_launch(sid, action != TerminalCopyAction::NewWindow, cx);
        }
        let target = source
            .network_target
            .clone()
            .or_else(|| dial.network_target())?;
        let port = target.port;
        if self.session_host(host_tab, hid).is_some() {
            // Never bypass a saved route when the effective host cannot be resolved.
            let host = self.resolved_session_host(host_tab, hid)?;
            if matches!(dial, TerminalLaunchSpec::Ssh(_)) && host.hostname == "localhost" {
                return self.pane_launch_from_restore(host_tab, &snapshot_pane(source, dial));
            }
            let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
            entry.protocol = HostProtocol::from_name(dial.protocol_badge())?;
            let mut cloned = self.terminal_launch_for_host(
                host_tab,
                &entry,
                self.quick_session_password(host_tab, hid),
            )?;
            match &mut cloned {
                TerminalLaunchSpec::Ssh(c) => c.port = port.unwrap_or(c.port),
                TerminalLaunchSpec::EternalTerminal(c) => {
                    if let Some(port) = port {
                        c.set_ssh_port(port);
                    }
                }
                TerminalLaunchSpec::Mosh(c) => {
                    if let Some(port) = port {
                        c.port = port;
                        if let Some(ssh) = &mut c.ssh {
                            ssh.port = port;
                        }
                    }
                }
                TerminalLaunchSpec::Telnet(c) => {
                    // resolveTerminalSessionHost overlays the session's general port.
                    // resolveTelnetPort still prefers the current host's dedicated port.
                    c.port = host.telnet_port.or(port).unwrap_or(c.port);
                }
                _ => return None,
            }
            return Some(cloned);
        }
        // A removed Vault profile and a peer window lacking the temporary host use
        // the session's address. Credentials and commands belong to the host.
        let is_network_device = source.is_network_device
            && !matches!(dial, TerminalLaunchSpec::Mosh(_) | TerminalLaunchSpec::EternalTerminal(_));
        self.network_fallback(dial.protocol_badge(), &target, is_network_device)
    }

    pub(super) fn network_fallback(
        &self,
        protocol: &str,
        target: &SessionNetworkTarget,
        is_network_device: bool,
    ) -> Option<TerminalLaunchSpec> {
        let username = if target.username.is_empty() {
            "local".into()
        } else {
            target.username.clone()
        };
        match protocol {
            "local" | "ssh" if target.hostname == "localhost" => {
                let mut config = LocalPtyConfig::default();
                crate::runtime::local_shell::configure_ssh_localhost(&mut config, None, self.settings_runtime.as_ref());
                Some(TerminalLaunchSpec::Local(config))
            }
            "ssh" => Some(TerminalLaunchSpec::Ssh(SshConnectConfig {
                hostname: target.hostname.clone(),
                username,
                port: target.port.unwrap_or(22),
                is_network_device,
                ..SshConnectConfig::default()
            })),
            "et" => Some(TerminalLaunchSpec::et_target(
                target.hostname.clone(), username, target.port.unwrap_or(22),
            )),
            "mosh" => Some(TerminalLaunchSpec::mosh_target(
                String::new(), target.hostname.clone(), username, target.port.unwrap_or(22),
            )),
            "telnet" => Some(TerminalLaunchSpec::Telnet(
                netcatty_transport::types::TelnetConfig {
                    hostname: target.hostname.clone(),
                    username: Some(username),
                    port: target.port.unwrap_or(22),
                    ..netcatty_transport::types::TelnetConfig::default()
                },
            )),
            _ => None,
        }
    }

    pub(super) fn missing_host_launch(&self, pane: &SessionRestoreTab) -> Option<TerminalLaunchSpec> {
        let target = pane.recorded_network_target()?;
        let is_network_device = netcatty_domain::host_tree::classify_distro_id(pane.distro.as_deref())
            == netcatty_domain::host_tree::DeviceClass::NetworkDevice;
        let Some(selection) = &pane.ssh_transport else {
            return self.network_fallback(&pane.protocol, &target, is_network_device);
        };
        let mut host = netcatty_domain::models::Host {
            hostname: target.hostname.clone(),
            distro: pane.distro.clone(),
            ..Default::default()
        };
        selection.apply_to_host(&mut host);
        let transport_host = netcatty_domain::protocol::suppress_device_type_for_shell_transport(host);
        self.network_fallback(
            netcatty_domain::protocol::resolve_terminal_protocol(&transport_host).as_str(),
            &target,
            netcatty_domain::protocol::is_terminal_network_device(&transport_host),
        )
    }

    pub(super) fn cloned_host_scope<'a>(
        &self,
        workspace: &'a str,
        hid: &str,
        action: TerminalCopyAction,
    ) -> &'a str {
        let has_saved = self
            .vault_runtime
            .as_ref()
            .and_then(|v| v.find_domain_host(hid))
            .is_some();
        let ephemeral = self.transient_hosts.get(workspace).is_some_and(|host| {
            host.id == hid && !netcatty_domain::appearance::is_saved_vault_host(Some(host))
        });
        if action != TerminalCopyAction::NewWindow && !has_saved && ephemeral {
            workspace
        } else {
            ""
        }
    }

    pub(in crate::shell) fn copy_terminal_tab(
        &mut self,
        tab: &WorkTabItem,
        action: TerminalCopyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.workspace_controller.get_workspace(&tab.id).is_none() {
            self.restore_terminal_workspace(tab, cx);
        }
        let Some(source_id) = self.workspace_controller.focused_session_id(&tab.id, cx) else {
            return false;
        };
        self.copy_terminal_pane(tab, source_id, action, false, window, cx);
        true
    }

    pub(in crate::shell) fn copy_terminal_pane(
        &mut self, tab: &WorkTabItem, source_id: String, action: TerminalCopyAction,
        from_sidebar: bool, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let tab = tab.clone();
        let ids = if action == TerminalCopyAction::Copy {
            std::slice::from_ref(&source_id)
        } else {
            &[]
        };
        let capture = self.capture_ssh_directories(ids, cx);
        capture.in_window(self, window, cx, move |shell, mut dirs, window, cx| {
            if !shell.workspace_controller.get_workspace(&tab.id)
                .is_some_and(|ws| ws.read(cx).panes.contains_key(&source_id)) {
                return;
            }
            let cwd = dirs.remove(&source_id);
            shell.finish_terminal_copy(&tab, &source_id, action, cwd, from_sidebar, window, cx);
        });
    }

    pub(super) fn open_session_peer(
        &self,
        tab: WorkTabItem,
        layout: RestoredWorkspace,
        spec: TerminalLaunchSpec,
        connections: BTreeMap<String, std::sync::Arc<SshClientConnection>>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let sid = layout.focused_session_id.clone();
        let pane = layout.panes.get(&sid).ok_or("Missing source terminal")?;
        let host_id = pane.host_id.clone();
        let local = (pane.protocol == "local").then(|| pane.local.clone());
        let selection = HostProtocol::from_name(&pane.protocol).zip(pane.selected_port);
        let vault = self.vault_runtime.as_ref()
            .map(VaultRuntime::reopen)
            .transpose()
            .map_err(|error| error.to_string())?;
        let settings = self.settings_runtime.as_ref()
            .map(|runtime| SettingsRuntime::open_in_dir(runtime.root_dir().to_owned()))
            .transpose()
            .map_err(|error| error.to_string())?;
        let appearance = self.appearance.clone();
        let shared_lock = self.app_lock_runtime.clone();
        let background = appearance.read(cx).window_background_appearance();
        let options = crate::shell_window_options(
            &tab.title,
            gpui_kit::WindowBounds::centered(None, size(px(1400.), px(900.)), cx),
            size(px(800.), px(520.)),
            background,
        );
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                let mut shell = Self::with_window_role(
                    appearance, vault, settings, ShellWindowRole::SessionPeer,
                    Some(shared_lock), window, cx,
                );
                let id = tab.id.clone();
                let theme = shell.current_terminal_theme(cx);
                let Some(view) = shell.workspace_controller.open_workspace_layout(
                    &id, &layout, BTreeMap::from([(sid.clone(), spec)]),
                    Some(&connections), theme, cx,
                ) else {
                    toast_error("Failed to open the copied terminal", None);
                    window.defer(cx, |window, _| window.remove_window());
                    return shell;
                };
                if let Some(entity) = shell.workspace_controller.sessions.get_session(&sid) {
                    let host = tab.host_id.as_deref()
                        .and_then(|id| shell.vault_runtime.as_ref()?.find_domain_host(id))
                        .cloned();
                    shell.apply_host_appearance(&entity, host.as_ref(), cx);
                    entity.update(cx, |session, _| session.host_id = host_id);
                }
                shell.bind_terminal_tab(&tab, &sid, cx);
                if let Some(local) = local {
                    shell.local_sessions.insert(id.clone(), local);
                }
                if let Some(selection) = selection {
                    shell.selected_protocol_ports.insert(id.clone(), selection);
                }
                shell.tab_order.push(id.clone());
                shell.tabs.push(tab);
                shell.observe_terminal_workspace(&id, &view, cx);
                shell.select_tab(id, window, cx);
                window.on_window_should_close(cx, super::super::tray::should_close_shell);
                shell
            })
        })
        .map_err(|error| error.to_string())?;
        let (peer_handle, peer_shell) = opened;
        super::super::tray::register_main_window(
            peer_handle,
            peer_shell.downgrade(),
            ShellWindowRole::SessionPeer,
            cx,
        );
        Ok(())
    }

    pub(super) fn finish_terminal_copy(
        &mut self,
        tab: &WorkTabItem,
        source_id: &str,
        action: TerminalCopyAction,
        cwd: Option<String>,
        from_sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = self.cloned_pane_for_workspace(&tab.id, source_id, action, cx) else {
            return;
        };
        let cwd = cwd.filter(|_| matches!(spec, TerminalLaunchSpec::Ssh(_) | TerminalLaunchSpec::Local(_)));
        let Some(source) = self.workspace_controller.sessions.get_session(source_id) else {
            return;
        };
        let source = source.read(cx);
        let id = format!("tab-copy-{}", uuid::Uuid::new_v4());
        let hid = source.host_id.clone();
        let scope = self.cloned_host_scope(&tab.id, hid.as_deref().unwrap_or_default(), action);
        let host = hid
            .as_deref()
            .and_then(|hid| self.resolved_session_host(scope, hid));
        let mut pane = snapshot_pane(source, &spec);
        pane.tab_id = id.clone();
        pane.title = source.display_title(cx).to_owned();
        pane.last_cwd = None;
        pane.require_fresh_connection = action == TerminalCopyAction::Duplicate;
        let local = (pane.protocol == "local").then(|| pane.local.clone());
        let mut layout = RestoredWorkspace::from_single_tab(&pane);
        let sid = layout.focused_session_id.clone();
        if let Some(size) = source.session_font_size {
            layout.session_font_sizes.insert(sid.clone(), size);
        }
        let connected = source.status == netcatty_terminal::SessionStatus::Connected;
        let mut connections = BTreeMap::new();
        if connected && action != TerminalCopyAction::Duplicate {
            if let Some(connection) = self.workspace_controller.sessions.reusable_shell_connection(source_id, &spec) {
                connections.insert(sid.clone(), connection);
            }
        }
        let selection = HostProtocol::from_name(&pane.protocol).zip(pane.selected_port);
        let copy = WorkTabItem {
            id: id.clone(), title: pane.title, status: SessionStatus::Connecting,
            host_id: pane.host_id.clone().filter(|_| !source.ephemeral_host),
            kind: if local.is_some() { WorkTabKind::Local } else { WorkTabKind::Ssh },
            address: pane.address, distro: source.manual_distro.clone().or(pane.distro),
        };
        if action == TerminalCopyAction::NewWindow {
            if let Err(error) = self.open_session_peer(copy, layout, spec, connections, cx) {
                toast_error(error, None);
            }
            return;
        }
        let Some(view) = self.workspace_controller.open_workspace_layout(
            &id,
            &layout,
            BTreeMap::from([(sid.clone(), spec)]),
            Some(&connections),
            self.current_terminal_theme(cx),
            cx,
        ) else {
            return;
        };
        if let Some(entity) = self.workspace_controller.sessions.get_session(&sid) {
            self.apply_host_appearance(&entity, host.as_ref(), cx);
            entity.update(cx, |s, _| {
                s.host_id = hid;
                s.pending_initial_cwd = cwd;
            });
        }
        self.bind_terminal_tab(&copy, &sid, cx);
        if let Some(local) = local {
            self.local_sessions.insert(id.clone(), local);
        }
        if let Some(selection) = selection {
            self.selected_protocol_ports.insert(id.clone(), selection);
        }
        if let Some(host) = self.transient_hosts.get(&tab.id).filter(|host| Some(&host.id) == pane.host_id.as_ref()).cloned() {
            self.transient_hosts.insert(id.clone(), host);
        }
        if from_sidebar {
            // A pane is absent from the top-level order. Electron appends the new ID to the
            // explicit order, then reconciles any unlisted workspaces and standalone tabs.
            self.tab_order.push(copy.id.clone());
            self.tabs.push(copy);
        } else {
            self.insert_copied_tab(&tab.id, copy);
        }
        self.observe_terminal_workspace(&id, &view, cx);
        self.select_tab(id, window, cx);
        self.persist_session_tabs(cx);
    }

    pub(in crate::shell) fn mount_restored_terminals(&mut self, cx: &mut Context<Self>) {
        if self.app_locked || self.vault_runtime.is_none() {
            return;
        }
        // TerminalPanesHost mounts restored terminal sessions, including background tabs
        // and the hidden panes of focus view. Restoring their workspaces leaves the selected tab in place.
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| {
                if self.workspace_controller.get_workspace(&tab.id).is_some() {
                    return false;
                }
                self.restored_workspaces.get(&tab.id).map_or(
                    tab.kind == WorkTabKind::Local,
                    |saved| {
                        self.active_tab_id == tab.id
                            || saved.panes.values().any(|pane| {
                                pane.protocol.starts_with("plugin:")
                                    || matches!(pane.protocol.as_str(), "local" | "ssh" | "telnet" | "serial" | "mosh" | "et")
                            })
                    },
                )
            })
            .cloned()
            .collect();
        for tab in tabs {
            self.ensure_live_session_for_tab(&tab, cx);
        }
        cx.notify();
    }

    pub(in crate::shell) fn restore_terminal_workspace(
        &mut self,
        tab: &WorkTabItem,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_locked || self.vault_runtime.is_none() {
            return self.restored_workspaces.contains_key(&tab.id);
        }
        let Some(saved) = self.restored_workspaces.remove(&tab.id) else {
            return false;
        };
        // Do not retry a rejected single pane as a default tab (notably local/serial).
        let blocked = saved.panes.values().any(|pane| pane.host_id.as_deref()
            .and_then(|id| self.host_execution_error(&tab.id, id)).is_some());
        let specs = saved
            .panes
            .iter()
            .filter_map(|(id, p)| {
                self.pane_launch_from_restore(&tab.id, p)
                    .map(|s| (id.clone(), s))
            })
            .collect();
        let surfaces = self.workspace_desktop_views(&saved,cx);
        let desktops: Vec<_> = surfaces.keys().cloned().collect();
        let Some(workspace) = self.workspace_controller.open_mixed_layout(
            &tab.id,
            &saved,
            specs,
            None,
            self.current_terminal_theme(cx),
            surfaces,
            cx,
        ) else {
            // A deleted or repurposed provider cannot fall through to launching
            // the current tab's default protocol (including localhost shortcuts).
            let provider = saved.panes.values().any(|pane| {
                pane.protocol.starts_with("plugin:") || pane.host_id.as_deref()
                    .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id))
                    .is_some_and(|host| host.protocol.as_ref().is_some_and(|p| p.built_in().is_none()))
            });
            // A rejected shared pane must not fall through to a live default
            // connection just because its saved launch is no longer usable.
            let rejected = provider || blocked || !saved.awaiting_reconnect.is_empty();
            if saved.explicit_workspace || saved.root.pane_count() > 1 || rejected {
                self.close_tab(&tab.id, cx);
            }
            return rejected;
        };
        for id in desktops {
            self.connect_workspace_desktop(&saved.panes[&id],cx);
        }
        for (id, pane) in &saved.panes {
            if let Some(entity) = self.workspace_controller.sessions.get_session(id) {
                let chosen_legacy_transport = !saved.explicit_workspace
                    && saved.panes.len() == 1
                    && tab.id.strip_prefix("tab-").is_some_and(|id| {
                        pane.host_id.as_deref() != Some(id) && uuid::Uuid::parse_str(id).is_ok()
                    })
                    && self.selected_protocol_ports.get(&tab.id).is_some_and(|(protocol, port)| {
                        protocol.as_str() == pane.protocol && Some(*port) == pane.selected_port
                    });
                if pane.ssh_transport.is_none()
                    && !chosen_legacy_transport
                    && matches!(pane.protocol.as_str(), "mosh" | "et")
                {
                    let declaration = pane.host_id.as_deref()
                        .and_then(|host_id| self.resolved_session_host("", host_id))
                        .filter(|host| host.protocol.as_ref().is_some_and(|p| p.as_str() == pane.protocol))
                        .and_then(|host| SessionSshTransport::from_host(&host));
                    // Older snapshots recorded the live protocol badge and port without recording
                    // whether the saved host had enabled the roaming transport as a flag.
                    entity.update(cx, |session, _| session.ssh_transport = declaration);
                }
                let host = pane
                    .host_id
                    .as_deref()
                    .and_then(|id| self.resolved_session_host(&tab.id, id));
                let local_transport = entity.read(cx).protocol == "local";
                if local_transport && pane.protocol == "ssh" && entity.read(cx).network_target.is_none() {
                    if let Some(host) = &host {
                        entity.update(cx, |session, _| session.network_target = Some(Self::terminal_host_endpoint(host)));
                    }
                }
                self.apply_host_appearance(&entity, host.as_ref(), cx);
                if host.is_none() {
                    if let Some(charset) = saved.session_charsets.get(id) {
                        entity.update(cx, |session, cx| session.set_encoding(charset, cx));
                    }
                }
                let restore_cwd = self
                    .settings_runtime
                    .as_ref()
                    .is_some_and(|store| store.restore_terminal_cwd());
                let interaction_host = pane.host_id.as_deref()
                    .and_then(|id| self.terminal_interaction_host(
                        &tab.id, id, entity.read(cx).ssh_transport.as_ref(),
                    ));
                let network_device = interaction_host.as_ref().is_some_and(netcatty_domain::protocol::is_terminal_network_device);
                let supported_shell = self.workspace_controller.sessions.session_launch_spec(id)
                    .is_some_and(supports_restored_directory);
                if restore_cwd && supported_shell && !network_device
                    && (pane.protocol == "local" || (pane.protocol == "ssh"
                        && !pane.require_fresh_connection
                        && interaction_host.as_ref().is_none_or(|h| h.mosh_enabled != Some(true) && h.et_enabled != Some(true))))
                {
                    let directory = pane
                        .last_cwd
                        .as_deref()
                        .and_then(netcatty_terminal::compose_context::restore_cwd)
                        .map(str::to_owned);
                    entity.update(cx, |t, _| t.pending_initial_cwd = directory);
                }
                let mut pane_tab = tab.clone();
                pane_tab.host_id = pane.host_id.clone();
                pane_tab.distro = pane.distro.clone();
                if host.is_none() {
                    entity.update(cx, |s, _| s.host_id = pane.host_id.clone());
                }
                self.bind_terminal_tab(&pane_tab, id, cx);
                if local_transport && !self.app_locked && !saved.awaiting_reconnect.contains(id) {
                    self.reconnect_terminal_session(id, cx);
                }
            }
        }
        self.observe_terminal_workspace(&tab.id, &workspace, cx);
        if self.active_tab_id == tab.id {
            workspace.update(cx, |view, cx| {
                if view.view_mode == netcatty_terminal::WorkspaceViewMode::Split {
                    if let Some(id) = saved.local_mount_order.iter().rev().find(|id| view.panes.contains_key(*id)) {
                        view.set_focused(id.clone(), cx);
                    }
                }
                view.request_restore_keyboard_focus();
            });
        }
        true
    }
}
