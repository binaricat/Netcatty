use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod plugin_tests;
#[cfg(all(test, feature = "ui-tests"))]
mod command_tests;

impl NetcattyShell {
    pub(super) fn quick_switcher_items(&self, hosts: &[HostEntry], tabs: &[WorkTabItem], cx: &App) -> Vec<QuickSwitcherItem> {
        // QuickSwitcher matches the session host label, independent of the
        // transient OSC title shown in the tab strip. An explicit rename wins.
        let mut catalog = std::borrow::Cow::Borrowed(tabs);
        let workspace_titles: Vec<(String, String)> = tabs
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let workspace = self.workspace_controller.get_workspace(&tab.id)?;
                let workspace = workspace.read(cx);
                if workspace.root.pane_count() < 2 && !self.workspace_controller.is_explicit_workspace(&tab.id) {
                    let session = workspace.session(&workspace.focused_session_id, cx)?;
                    let session = session.read(cx);
                    let label = session.custom_name.as_deref()
                        .filter(|name| !name.is_empty())
                        .unwrap_or(&session.label);
                    if !label.is_empty() && label != tab.title {
                        catalog.to_mut()[index].title = label.to_owned();
                    }
                    return None;
                }
                Some((tab.id.clone(), session_names::workspace_name(workspace, cx)))
            })
            .collect();
        let query = self.quick_switcher_input.read(cx).value();
        let mut items = crate::chrome::overlays::quick_switcher_catalog(
            &query,
            hosts,
            catalog.as_ref(),
            cx.global::<crate::chrome::vault::HostListPreferences>().show_sftp_tab,
            &self.quick_shells,
            self.quick_switcher_pane_magnify(cx),
            &workspace_titles,
            // Detaching a pane preserves the terminal ID but creates a new tab ID.
            // Search the original session ID and dispatch to its current tab.
            |tab| self.workspace_controller.focused_session_id(tab, cx),
        );
        if !self.app_locked && self.window_role == ShellWindowRole::Primary {
            crate::chrome::overlays::append_plugin_palette(
                &mut items,
                &query,
                crate::runtime::plugin_host_views::overlay::palette(cx),
                crate::runtime::plugin_host_views::commands(cx),
            );
        }
        items
    }

    pub(super) fn select_palette_item(
        &mut self,
        item: crate::chrome::overlays::PluginPaletteItem,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::overlays::PluginPaletteItem;
        if self.app_locked || self.window_role != ShellWindowRole::Primary
            || !self.quick_switcher_open || !item.enabled()
        {
            return;
        }
        match item {
            PluginPaletteItem::View { target, .. } => self.open_palette_target(target, window, cx),
            PluginPaletteItem::Command(target) => {
                if !crate::runtime::plugin_host_views::commands(cx).contains(&target) {
                    return;
                }
                self.set_quick_switcher_open(false, window, cx);
                self.top_bar_popover = None;
                self.run_plugin_command(*target, alternate, window, cx);
            }
        }
    }

    pub(super) fn open_palette_target(
        &mut self,
        target: crate::chrome::overlays::PluginPaletteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
        use crate::runtime::plugin_host_views as views;
        if self.app_locked || self.window_role != ShellWindowRole::Primary || !self.quick_switcher_open {
            return;
        }
        self.set_quick_switcher_open(false, window, cx);
        self.top_bar_popover = None;
        if !views::overlay::palette(cx).iter().any(|entry| target.matches(entry)) {
            return;
        }
        match target.location.as_str() {
            "vault-page" => {
                let Some(prefs) = cx.try_global::<VaultNavSidebarPrefs>() else { return };
                let Some(page) = prefs.plugin_pages.iter().find(|page| {
                    page.plugin_id == target.plugin && page.plugin_view_id == target.view
                }) else { return };
                if !prefs.visible_ids().contains(&page.nav_id) {
                    return;
                }
                let nav = page.nav_id.clone();
                cx.global_mut::<VaultNavSidebarPrefs>().selected_plugin_nav_id = Some(nav);
                self.select_tab(VAULT_TAB_ID.into(), window, cx);
                views::ensure_view(&target.plugin, &target.view, cx);
            }
            "terminal-sidebar" => {
                if !views::terminal::catalog(cx).is_some_and(|catalog| {
                    catalog.views.iter().any(|page| {
                        page.plugin_id == target.plugin
                            && page.plugin_version == target.version
                            && page.view_id == target.view
                    })
                }) {
                    return;
                }
                if self.open_terminal_plugin(&target.view, None, serde_json::json!({}), window, cx).is_err() {
                    crate::chrome::overlays::toast_info(
                        crate::chrome::i18n::Messages::current(cx).text("plugins.sidebar.selectTerminal"), None,
                    );
                }
            }
            "aside" | "panel" | "modal" | "tab" => {
                self.open_plugin_palette_placement(&target.plugin, &target.view, window, cx);
            }
            _ => {}
        }
    }

    /// Electron `buildPaneMagnificationPaletteAction`: a tab with at least two panes offers
    /// "magnify", and "restore" while one pane is magnified.
    pub(super) fn pane_magnify_context(&self, cx: &App) -> Option<PaneMagnifyContext> {
        let workspace_view = self.workspace_controller.get_workspace(&self.active_tab_id)?;
        let workspace = workspace_view.read(cx);
        let mut terminal_ids: Vec<String> = workspace.panes.keys().cloned().collect();
        terminal_ids.sort();
        let side_panel_ids: Vec<String> = self
            .side_panel_state
            .active_layout()
            .map(|layout| {
                netcatty_domain::side_panel::collect_side_panel_panes(&layout.root)
                    .into_iter()
                    .map(|(id, _)| id.to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let side_last = self
            .side_panel_state
            .tab_last_pane_focus
            .get(&self.active_tab_id)
            .filter(|(id, _)| side_panel_ids.contains(id));
        let last = match side_last {
            Some((id, seq)) if *seq > workspace.last_focus_seq => {
                Some(netcatty_domain::pane_magnification::PaneMagnifyTarget::SidePanel(id.clone()))
            }
            _ if workspace.last_focus_seq > 0 => Some(
                netcatty_domain::pane_magnification::PaneMagnifyTarget::Terminal(
                    workspace.focused_session_id.clone(),
                ),
            ),
            _ => None,
        };
        let magnified = workspace
            .magnified_session_id
            .clone()
            .map(netcatty_domain::pane_magnification::PaneMagnifyTarget::Terminal)
            .or_else(|| {
                self.side_panel_state.magnified_pane_for_active_tab().map(|mag| {
                    netcatty_domain::pane_magnification::PaneMagnifyTarget::SidePanel(mag.pane_id.clone())
                })
            });
        if workspace.view_mode == netcatty_terminal::WorkspaceViewMode::Focus && magnified.is_none() {
            return None;
        }
        Some(PaneMagnifyContext {
            terminal_ids,
            side_panel_ids,
            focused: workspace.focused_session_id.clone(),
            last,
            magnified,
        })
    }

    pub(super) fn toggle_sftp_magnification(&mut self, cx: &mut Context<Self>) {
        let action = if self.sftp_state.magnified_side.is_some() {
            SftpAction::RestoreMagnify
        } else {
            let side = match self.sftp_state.focused_side {
                SftpPaneSide::Sidebar => SftpPaneSide::Left,
                side => side,
            };
            SftpAction::ToggleMagnify(side)
        };
        self.handle_sftp_action(action, cx);
    }

    pub(super) fn toggle_pane_magnify_from_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use netcatty_domain::pane_magnification::{
            resolve_pane_magnify_candidate, PaneMagnifyTarget,
        };
        if self.active_tab_id == SFTP_TAB_ID {
            self.toggle_sftp_magnification(cx);
            return;
        }
        let Some(ctx) = self.pane_magnify_context(cx) else { return };
        let Some(workspace) = self.workspace_controller.get_workspace(&self.active_tab_id) else { return };
        match ctx.magnified {
            Some(PaneMagnifyTarget::Terminal(_)) => {
                workspace.update(cx, |workspace, cx| workspace.toggle_magnify_focused(cx));
            }
            Some(PaneMagnifyTarget::SidePanel(_)) => {
                self.handle_side_panel_action(SidePanelAction::RestoreMagnifiedPane, window, cx);
            }
            None => {
                let terminal_ids: Vec<&str> = ctx.terminal_ids.iter().map(String::as_str).collect();
                let side_panel_ids: Vec<&str> = ctx.side_panel_ids.iter().map(String::as_str).collect();
                let Some(target) = resolve_pane_magnify_candidate(
                    &terminal_ids,
                    &side_panel_ids,
                    Some(ctx.focused.as_str()),
                    ctx.last.as_ref(),
                ) else {
                    return;
                };
                match target {
                    PaneMagnifyTarget::Terminal(id) => {
                        workspace.update(cx, |workspace, cx| {
                            workspace.set_focused(id, cx);
                            workspace.toggle_magnify_focused(cx);
                        });
                    }
                    PaneMagnifyTarget::SidePanel(id) => {
                        self.handle_side_panel_action(SidePanelAction::MagnifyPane(id), window, cx);
                    }
                }
            }
        }
    }

    pub(super) fn quick_switcher_pane_magnify(&self, cx: &App) -> Option<(bool, String)> {
        let magnified = if self.active_tab_id == SFTP_TAB_ID {
            self.sftp_state.magnified_side.is_some()
        } else {
            let ctx = self.pane_magnify_context(cx)?;
            if ctx.magnified.is_none()
                && !netcatty_domain::pane_magnification::can_magnify_pane_surface(
                    ctx.terminal_ids.len(),
                    ctx.side_panel_ids.len(),
                )
            {
                return None;
            }
            ctx.magnified.is_some()
        };
        let key = if magnified {
            "terminal.paneMagnification.restore"
        } else {
            "terminal.paneMagnification.magnify"
        };
        Some((magnified, crate::chrome::i18n::Messages::current(cx).text(key).to_owned()))
    }

    pub(super) fn presented_terminal_tabs(&self, cx: &App) -> Vec<WorkTabItem> {
        let mut tabs = self.tabs.iter().filter(|tab| !self.catty_opened_sessions.is_silent(&tab.id) && !self.terminal_popups.is_moved_tab(&tab.id)).cloned().collect::<Vec<_>>();
        for tab in &mut tabs {
            if tab.kind == WorkTabKind::Log {
                if let Some(title) = self.log_replays.title(&tab.id, cx) {
                    tab.title = title;
                }
                continue;
            }
            let Some(workspace) = self.workspace_controller.get_workspace(&tab.id) else { continue };
            let workspace = workspace.read(cx);
            if let Some(name) = &workspace.custom_name { tab.title=name.clone(); continue; }
            if workspace.generated_title {
                tab.title = session_names::joined_workspace_labels(workspace, cx, |session| {
                    session.tab_title(cx)
                });
                continue;
            }
            let Some(focused) = self.workspace_controller.sessions.get_session(&workspace.focused_session_id) else { continue };
            let label = focused.read(cx).tab_title(cx);
            let mut hosts = std::collections::HashSet::new();
            for id in workspace.root.collect_session_ids() {
                let Some(entity) = workspace.session(&id, cx) else { continue };
                let session = entity.read(cx);
                if let Some(host) = session.host_id.as_deref().filter(|h|!h.is_empty()) {
                    hosts.insert(host);
                } else if session.protocol == "local" {
                    hosts.insert("local");
                }
            }
            tab.title = if hosts.len() > 1 {
                format!("{label} +{}", hosts.len() - 1)
            } else {
                label
            };
        }
        tabs
    }

    pub(super) fn refresh_cwd_probe_policy_cache(&mut self, cx: &App) {
        if self.cwd_probe_policies.is_empty() {
            return;
        }
        let want = self.should_probe_command_cwd(cx);
        for (id, entity) in self.workspace_controller.sessions.session_entities() {
            let Some(cell) = self.cwd_probe_policies.get(&id) else {
                continue;
            };
            let protocol = entity.read(cx).protocol.clone();
            let value = if protocol == "ssh" {
                if self.ssh_accepts_directory_probe(&id) {
                    Some(want)
                } else {
                    None
                }
            } else if protocol == "local" {
                Some(want)
            } else {
                continue;
            };
            cell.set(value);
        }
        self.cwd_probe_policies.retain(|id, _| {
            self.workspace_controller.sessions.get_session(id).is_some()
        });
    }

    pub(super) fn bind_terminal_transport(
        &mut self,
        tab: &WorkTabItem,
        entity: &Entity<netcatty_terminal::TerminalSessionEntity>,
        session_id: &str,
        cx: &mut Context<Self>,
    ) {
        if entity.read(cx).protocol == "ssh" {
            let initial = if self.ssh_accepts_directory_probe(session_id) {
                Some(self.should_probe_command_cwd(cx))
            } else {
                None
            };
            let cell = std::rc::Rc::new(std::cell::Cell::new(initial));
            self.cwd_probe_policies.insert(session_id.to_owned(), cell.clone());
            entity.update(cx, |terminal, _| terminal.set_remote_cwd_probe_policy(move |_| cell.get()));
        } else if matches!(entity.read(cx).protocol.as_str(), "mosh" | "et") {
            let invalidates_cwd = self.workspace_controller.sessions.session_launch_spec(session_id)
                .and_then(TerminalLaunchSpec::ssh_config)
                .is_none_or(|config| !config.single_channel_ssh);
            entity.update(cx, |terminal, _| {
                terminal.set_remote_cwd_probe_policy(move |_| invalidates_cwd.then_some(false));
            });
        }
        if entity.read(cx).protocol == "local" {
            // The engine checks the resolved executable on every attempt, including
            // implicit platform defaults and a changed shell on reconnect.
            let cell = std::rc::Rc::new(std::cell::Cell::new(Some(self.should_probe_command_cwd(cx))));
            self.cwd_probe_policies.insert(session_id.to_owned(), cell.clone());
            entity.update(cx, |s, _| s.enable_local_cwd_probe(move |_| cell.get().unwrap_or(false)));
            if let Some(host) = &tab.host_id {
                self.bind_local_startup(entity, session_id, host, cx);
            }
        }
        let host = tab.host_id.as_deref().and_then(|id| {
            self.terminal_interaction_host(&tab.id, id, entity.read(cx).ssh_transport.as_ref())
        });
        entity.update(cx, |session, cx| {
            session.distro = tab.distro.clone();
            Self::apply_terminal_device_profile(session, host.as_ref());
            if let Some(host) = host {
                session.launch_agent = host.startup_command.as_deref().and_then(netcatty_terminal::session_title::command_provider)
                    .or_else(||host.local_shell.as_deref().and_then(netcatty_terminal::session_title::command_provider));
                session.completion_group=host.group.clone();
                session.manual_distro = host.manual_distro.clone()
                    .filter(|s| !s.is_empty() && host.distro_mode.as_deref() == Some("manual"));
                session.avatar_override = host_avatar_override(&host);
            }
            cx.notify();
        });
        if entity.read(cx).protocol=="local" && cx.try_global::<netcatty_terminal::autocomplete::Preferences>().is_none_or(|p|p.enabled){
            self.seed_local_completions(entity.read(cx).completion_host_key(),cx);
        }
    }

    pub(super) fn bind_terminal_tab(&mut self, tab: &WorkTabItem, session_id: &str, cx: &mut Context<Self>) {
        let Some(entity) = self.workspace_controller.sessions.get_session(session_id) else { return };
        self.bind_terminal_transport(tab, &entity, session_id, cx);
        let host_id=tab.host_id.clone();
        let observed_session = session_id.to_string();
        let mut connected=false;
        let mut showing_login = false;
        let mut previous_title = entity.read(cx).display_title(cx).to_owned();
        let mut previous_agent = entity.read(cx).agent_icon(cx);
        let mut previous_cwd = entity.read(cx).cwd.clone();
        cx.observe(&entity, move |shell, entity, cx| {
            let cwd = &entity.read(cx).cwd;
            if *cwd != previous_cwd {
                previous_cwd.clone_from(cwd);
                shell.schedule_cwd_persist(cx);
            }
            let login_open = matches!(&entity.read(cx).active_prompt, Some(netcatty_terminal::TerminalPrompt::Password { .. }));
            if login_open && !showing_login {
                let keys = shell.vault_login_keys();
                let identities = shell.vault_password_identities();
                entity.update(cx, |session, cx| {
                    session.auth_keys = keys;
                    session.auth_identities = identities;
                    cx.notify();
                });
            }
            showing_login = login_open;
            let next=entity.read(cx).status==netcatty_terminal::SessionStatus::Connected;
            if next && !connected{
                if let (Some(v),Some(id))=(&mut shell.vault_runtime,&host_id){if let Err(error)=v.note_host_connected(id){toast_error(error.to_string(),None);}}
                if !entity.read(cx).protocol.starts_with("plugin:") {
                    shell.nudge_reconnecting_port_forwards(cx);
                    shell.run_connect_scripts_for_session(&observed_session, host_id.as_deref(), cx);
                    shell.maybe_auto_open_side_panel_on_connect(&observed_session, host_id.as_deref(), cx);
                }
            }
            if connected != next && entity.read(cx).protocol == "ssh" {
                shell.refresh_editor_session(&observed_session, cx);
            }
            connected=next;
            let title = entity.read(cx).display_title(cx);
            let agent = entity.read(cx).agent_icon(cx);
            if title != previous_title || agent != previous_agent {
                previous_agent = agent;
                previous_title = title.to_owned();
                cx.notify();
            }
            let session = entity.read(cx);
            let Some(tab) = shell.tabs.iter_mut().find(|tab| {
                shell.workspace_controller.get_workspace(&tab.id)
                    .is_some_and(|ws| ws.read(cx).focused_session_id == session.session_id)
            }) else { return };
            let status = SessionStatus::from(session.display_status());
            let distro = session.manual_distro.as_ref().or(session.distro.as_ref());
            if tab.status != status || tab.distro.as_ref() != distro {
                tab.status = status;
                tab.distro = distro.cloned();
                cx.notify();
            }
        }).detach();
    }

    pub(super) fn maybe_auto_open_side_panel_on_connect(
        &mut self,
        session_id: &str,
        host_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::side_panel::state::{
            resolve_session_side_panel_auto_open, AutoOpenSftpHost, ResolveSessionAutoOpenInput,
        };
        let Some(sr) = self.settings_runtime.as_ref() else {
            return;
        };
        let Some(tab) = self.owning_tab_for_session(session_id, cx) else { return };
        if self.side_panel_state.tab_layouts.contains_key(&tab) {
            return;
        }
        // A split has one side panel. The first pane to finish connecting
        // must not decide availability or settings for another focused pane.
        let focused = self.workspace_controller.focused_session_id(&tab, cx)
            .filter(|id| id != session_id)
            .and_then(|id| self.workspace_controller.sessions.get_session(&id));
        let (session_id, host_id) = if let Some(entity) = &focused {
            let session = entity.read(cx);
            (session.session_id.as_str(), session.host_id.as_deref())
        } else {
            (session_id, host_id)
        };
        let settings = sr.settings();
        let protocol = self
            .workspace_controller
            .sessions
            .get_session(session_id)
            .map(|s| s.read(cx).protocol.clone());
        let domain_host = host_id
            .and_then(|id| self.vault_runtime.as_ref()?.find_domain_host(id));
        let auto_host = domain_host.as_ref().map(|h| AutoOpenSftpHost {
            device_type: h.device_type.clone(),
            distro: h.distro.clone(),
            os: (!h.os.is_empty()).then(|| h.os.clone()),
            auto_open_sftp_panel: h.effective_auto_open_sftp_panel(),
        });
        let terminal_tab = settings
            .terminal_side_panel_auto_open_tab
            .as_deref()
            .and_then(SidePanelTool::from_id)
            .unwrap_or(SidePanelTool::Scripts);
        let local_tab = settings
            .local_shell_side_panel_auto_open_tab
            .as_deref()
            .and_then(SidePanelTool::from_id)
            .unwrap_or(SidePanelTool::Scripts);
        // At Connected the transport already has the server identification.
        // Read it synchronously so a delayed lookup cannot reopen a closed panel.
        let banner = self.workspace_controller.sessions.get_ssh_connection(session_id)
            .map(|ssh| ssh.remote_ssh_version_banner());
        let input = ResolveSessionAutoOpenInput {
            protocol: protocol.as_deref(),
            session_auto_open_side_panel: None,
            host: auto_host.as_ref(),
            remote_ssh_version: banner.as_deref(),
            device_class: None,
            terminal_enabled: settings.terminal_side_panel_auto_open,
            terminal_tab,
            local_enabled: settings.local_shell_side_panel_auto_open,
            local_tab,
            legacy_sftp_enabled: settings.sftp_auto_open_sidebar,
        };
        let tool = resolve_session_side_panel_auto_open(&input);
        let local = input.protocol == Some("local");
        let enabled = if local { input.local_enabled } else { input.terminal_enabled };
        let fresh_id = || uuid::Uuid::new_v4().to_string();
        let mut layout = None;
        if enabled && tool != Some(SidePanelTool::Sftp) {
            use crate::chrome::side_panel::state::should_auto_open_sftp_for_host;
            let transport = matches!(input.protocol.unwrap_or("ssh"), "local" | "ssh" | "mosh");
            let options = crate::chrome::side_panel::state::AutoOpenSftpHostOptions {
                remote_ssh_version: input.remote_ssh_version,
                ..Default::default()
            };
            let sftp = transport && (local || should_auto_open_sftp_for_host(input.host, Some(&options)));
            if let Ok(Some(preset)) = sr.panel_preset() {
                layout = netcatty_domain::side_panel::preset::resolve(&preset, sftp, transport, fresh_id);
            }
        }
        let fallback = || tool.map(|tool| {
            netcatty_domain::side_panel::create_side_panel_layout(tool.into(), fresh_id())
        });
        if let Some(layout) = layout.or_else(fallback) {
            self.side_panel_state.mount_initial_layout(tab, layout);
            cx.notify();
        }
    }

    pub(super) fn ensure_live_session_for_tab(&mut self, tab: &WorkTabItem, cx: &mut Context<Self>) {
        self.start_tab_session(tab, false, cx);
    }

    pub(super) fn start_tab_session(&mut self, tab: &WorkTabItem, _negotiate_drives: bool, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
        if crate::upgrade_startup::probe::event("session") { return; }
        // Mixed workspaces validate each pane independently during restore.
        if !self.restored_workspaces.contains_key(&tab.id) && tab.kind != WorkTabKind::Log {
            let id = tab.host_id.as_deref().or_else(|| self.transient_hosts.get(&tab.id).map(|h| h.id.as_str()));
            if let Some(reason) = id.and_then(|id| self.host_execution_error(&tab.id, id)) {
                if let Some(item) = self.tabs.iter_mut().find(|item| item.id == tab.id) {
                    item.status = SessionStatus::Disconnected;
                }
                toast_error(reason, None);
                cx.notify();
                return;
            }
        }
        match tab.kind {
            WorkTabKind::Log => {}
            WorkTabKind::Local | WorkTabKind::Ssh => {
                if self.workspace_controller.get_workspace(&tab.id).is_some() {
                    return;
                }
                let saved_workspace = self.restored_workspaces.get(&tab.id)
                    .is_some_and(|ws| ws.explicit_workspace || ws.root.pane_count() > 1);
                if self.restore_terminal_workspace(tab, cx) || saved_workspace {
                    return;
                }
                // A vault tool can open a saved host before the sidebar projection refreshes.
                let host = self.transient_hosts.get(&tab.id)
                    .map(crate::runtime::vault_runtime::domain_host_to_ui)
                    .or_else(|| {
                        let id = tab.host_id.as_deref()?;
                        self.host_by_id(id).cloned().or_else(|| {
                            self.vault_runtime.as_ref()?.find_domain_host(id)
                                .map(crate::runtime::vault_runtime::domain_host_to_ui)
                        })
                    });
                let effective = host
                    .as_ref()
                    .and_then(|h| self.resolved_session_host(&tab.id, &h.id));
                let mut spec = if tab.kind == WorkTabKind::Local && (host.is_none() || self.local_sessions.contains_key(&tab.id)){
                    let mut config=LocalPtyConfig{session_id:format!("sess-{}",tab.id),..Default::default()};
                    crate::runtime::local_shell::configure(&mut config,None,self.settings_runtime.as_ref());
                    TerminalLaunchSpec::Local(config)
                }else if let Some(host) = host {
                    match self.terminal_destination_launch(&tab.id, &host, effective.as_ref()) {
                        Some(s) => s,
                        None => {
                            if let Some(item) = self.tabs.iter_mut().find(|item| item.id == tab.id) {
                                item.status = SessionStatus::Disconnected;
                            }
                            cx.notify();
                            return;
                        }
                    }
                } else {
                    return;
                };
                if let (WorkTabKind::Local, TerminalLaunchSpec::Local(config)) = (tab.kind, &mut spec) {
                    let local=self.local_sessions.entry(tab.id.clone()).or_default();
                    if local.local_shell.is_some() || local.launch_target.is_some() {
                        crate::runtime::local_shell::configure_from_snapshot(
                            config, local, None, effective.as_ref(), self.settings_runtime.as_ref(),
                        );
                    } else {
                        *local = crate::runtime::local_shell::snapshot(config);
                        if let Some(host)=tab.host_id.as_deref().and_then(|id|self.vault_runtime.as_ref()?.find_domain_host(id)){
                            local.local_shell_name=host.local_shell_name.clone();
                            local.local_shell_icon=host.local_shell_icon.clone();
                        }
                    }
                }
                let theme = self.current_terminal_theme(cx);
                let config = self.terminal_config_for_host(effective.as_ref(), cx);
                let session_id = format!("sess-{}", tab.id);
                let address = tab
                    .address
                    .clone()
                    .unwrap_or_else(|| "local".to_string());
                let workspace = self.workspace_controller.open_workspace_session_with_visibility(
                    tab.id.clone(),
                    session_id.clone(),
                    tab.title.clone(),
                    address,
                    spec,
                    Some(theme),
                    config,
                    self.catty_opened_sessions.is_silent(&tab.id),
                    cx,
                );
                if let Some(session) = self.workspace_controller.sessions.get_session(&session_id) {
                    self.initialize_terminal_host(&session, effective.as_ref(), None, cx);
                }
                self.observe_terminal_workspace(&tab.id,&workspace,cx);
                if tab.kind == WorkTabKind::Local && self.active_tab_id == tab.id {
                    workspace.update(cx, |view, _| view.request_restore_keyboard_focus());
                }
                self.bind_terminal_tab(tab, &session_id, cx);
            }
            WorkTabKind::Vnc | WorkTabKind::Rdp => {
                if self.rdp_vnc_controller.snapshot(&tab.id).is_some() {
                    return;
                }
                let Some((host, saved)) = self.desktop_hosts(tab) else { return };
                let runtime_creds =
                    crate::chrome::remote_desktop_pane::peek_runtime_credentials(&tab.id);
                let identities = self.vault_runtime.as_ref().map(|v|v.payload().identities.as_slice()).unwrap_or_default();
                let endpoint = remote_desktop_launch::endpoint(
                    tab.kind, &host, saved.as_ref(), identities,
                    |identity| self.read_identity_password(identity),
                    || self.desktop_session_password(tab, &host.id),
                );
                self.desktop_targets.entry(tab.id.clone()).or_insert_with(|| {
                    remote_desktop_launch::DesktopSessionTarget::new(&host, endpoint.port, tab.kind, saved.as_ref())
                });
                let tunneled=endpoint.tunnel||saved.as_ref().and_then(|h|h.host_chain.as_ref()).is_some_and(|c|!c.host_ids.is_empty());
                let (stage_tx,stage_rx)=async_channel::unbounded();
                let route = self.desktop_route(&tab.id, &host, endpoint.tunnel,Some(stage_tx.clone()), cx);
                let password = runtime_creds.as_ref().map(|c|c.password.clone()).or(endpoint.password);
                let needs_creds = tab.kind==WorkTabKind::Rdp && runtime_creds.is_none() && (endpoint.username.is_empty() || password.as_deref().unwrap_or_default().is_empty());
                crate::chrome::remote_desktop_pane::initialize_host_settings(&tab.id,tab.kind.remote_desktop_protocol().unwrap(),&endpoint.username,endpoint.domain.as_deref(),saved.as_ref(),(&host.hostname,endpoint.port),tunneled,needs_creds,cx);
                if needs_creds {
                    if let Some(item)=self.tabs.iter_mut().find(|t|t.id==tab.id){item.status=SessionStatus::Disconnected;}
                    return;
                }
                let session_user = runtime_creds.as_ref().map(|c| c.username.as_str()).unwrap_or(&endpoint.username);
                self.begin_desktop_log(tab,&host,&endpoint.host,session_user,tunneled);
                let ctrl = Arc::clone(&self.rdp_vnc_controller);
                let session_id = tab.id.clone();
                crate::chrome::remote_desktop_pane::clear_remote_desktop_telemetry(&session_id);
                let (notify_tx, notify_rx) = async_channel::bounded::<()>(1);
                let on_update: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |_| {
                    let _ = notify_tx.try_send(());
                });
                let tokio = TokioRuntime::handle(cx);
                if tab.kind == WorkTabKind::Vnc {
                    let v = saved.as_ref().and_then(|h| h.vnc_config.as_ref());
                    // A collapsed VNC username field explicitly requests password-only login.
                    let vnc_user = (!session_user.is_empty()).then(|| session_user.to_owned());
                    let cfg = VncConfig {
                        hostname: endpoint.host,
                        port: endpoint.port,
                        username: vnc_user,
                        password,
                        shared: v.and_then(|v| v.shared_session).unwrap_or(true),
                        view_only: v.and_then(|v| v.view_only).unwrap_or(false),
                        accept_invalid_certs: v
                            .and_then(|v| v.extras.get("ignoreCertErrors").and_then(|val| val.as_bool()))
                            .unwrap_or(false),
                        quality_level: v.and_then(|v| v.quality),
                        compression_level: v.and_then(|v| v.compression_level),
                        ..VncConfig::default()
                    };
                    tokio.spawn(ctrl.connect_vnc(session_id.clone(), cfg, route,(stage_tx,stage_rx), Some(on_update)));
                } else {
                    use netcatty_domain::models::RdpSecurityMode as SavedSecurity;
                    use netcatty_transport::types::RdpSecurityMode as Security;
                    let r = saved.as_ref().and_then(|h|h.rdp_config.as_ref());
                    let tls = saved.as_ref().map(super::host_probe::desktop_probe_options).unwrap_or_default();
                    let user=runtime_creds.as_ref().map(|c|c.username.as_str()).unwrap_or(&endpoint.username);
                    let explicit_domain=runtime_creds.as_ref().map(|c|c.domain.as_str()).or(endpoint.domain.as_deref());
                    let (username,domain)=crate::chrome::remote_desktop_pane::split_windows_user_domain(user,explicit_domain);
                    let mut cfg = RdpConfig {
                        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                        negotiate_drives: _negotiate_drives,
                        hostname: endpoint.host, port:endpoint.port, username,
                        password, domain: (!domain.is_empty()).then_some(domain),
                        audio_enabled:r.and_then(|r|r.audio_enabled).unwrap_or(true),
                        color_depth: r.and_then(|r| r.color_depth),
                        security: match r.and_then(|r|r.security_mode) {
                            Some(SavedSecurity::Nla)=>Security::Nla, Some(SavedSecurity::Tls)=>Security::Tls,
                            Some(SavedSecurity::Rdp)=>Security::StandardRdp, _=>Security::Auto,
                        },
                        load_balance_info:r.and_then(|r|r.load_balance_info.clone()),
                        alternate_shell:r.and_then(|r|r.alternate_shell.clone()),
                        shell_working_dir:r.and_then(|r|r.shell_working_dir.clone()),
                        windows_tls: tls.windows_tls,
                        allow_legacy_tls: tls.allow_legacy_tls,
                        prefer_rsa_key_exchange: tls.prefer_rsa_key_exchange,
                        accept_invalid_certs:r.and_then(|r|r.ignore_cert_errors).unwrap_or(false),
                        ..Default::default()
                    };
                    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                    if !self.transient_hosts.contains_key(&tab.id) {
                        if let Some(vault) = self.vault_runtime.as_ref().filter(|v| v.find_domain_host(&host.id).is_some()) {
                            use netcatty_transport::remote_desktop::rdpdr_jail::session::DriveProfile;
                            cfg.drive_profile = DriveProfile::for_host(
                                vault.root_dir(), &host.id, &host.hostname, &cfg,
                            );
                        }
                    }
                    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                    crate::chrome::remote_desktop_pane::folder_history::bind(
                        &session_id, saved.as_ref(), cfg.drive_profile.as_ref(), cx,
                    );
                    let display = if r.and_then(|r| r.resolution_mode) == Some(netcatty_domain::models::RdpResolutionMode::Fixed) {
                        cfg.width = r.and_then(|r| r.width).unwrap_or(1920).clamp(640, 8192) as u16 & !1;
                        cfg.height = r.and_then(|r| r.height).unwrap_or(1080).clamp(480, 8192) as u16 & !1;
                        None
                    } else {
                        Some(crate::chrome::remote_desktop_pane::initial_rdp_display(&session_id, cx))
                    };
                    tokio.spawn(ctrl.connect_rdp(session_id.clone(), cfg, display, route,(stage_tx,stage_rx), Some(on_update)));
                }
                if let Some(item) = self.tabs.iter_mut().find(|t| t.id == session_id) {
                    item.status = SessionStatus::Connecting;
                }
                cx.spawn(async move |this, cx| {
                    let paint_pending = std::rc::Rc::new(std::cell::Cell::new(false));
                    while notify_rx.recv().await.is_ok() {
                        if this.update(cx, |shell,cx| {
                            if let Some((stats, fps)) = ctrl.take_network_stats(&session_id) {
                                use crate::chrome::remote_desktop_pane::{publish_remote_desktop_telemetry,RemoteDesktopTelemetry};
                                publish_remote_desktop_telemetry(&session_id, RemoteDesktopTelemetry {
                                    tls:stats.tls, ssh_tunnel:stats.ssh_tunnel,
                                    rtt_ms:stats.rtt_ms, rx_bps:stats.rx_bps, tx_bps:stats.tx_bps,
                                    total_rx_bytes:stats.total_rx_bytes, total_tx_bytes:stats.total_tx_bytes, fps,
                                });
                            }
                            if let Some(p) = ctrl.take_upload_progress(&session_id) {
                                shell.show_desktop_upload(&session_id, p, cx);
                            }
                            if let Some(text) = ctrl.take_remote_clipboard(&session_id) {
                                if shell.desktop_is_focused(&session_id,cx) && crate::chrome::remote_desktop_pane::get_live_settings(&session_id).is_none_or(|s| s.clipboard_sync) {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                                }
                            }
                            if let Some(img_bytes) = ctrl.take_remote_clipboard_image(&session_id) {
                                if shell.desktop_is_focused(&session_id,cx) && crate::chrome::remote_desktop_pane::get_live_settings(&session_id).is_none_or(|s| s.clipboard_sync) {
                                    let fmt = if img_bytes.starts_with(b"\x89PNG") {
                                        gpui_kit::ImageFormat::Png
                                    } else if img_bytes.starts_with(b"BM") {
                                        gpui_kit::ImageFormat::Bmp
                                    } else if img_bytes.starts_with(b"\xff\xd8") {
                                        gpui_kit::ImageFormat::Jpeg
                                    } else {
                                        gpui_kit::ImageFormat::Png
                                    };
                                    let img = gpui_kit::Image::from_bytes(fmt, img_bytes.to_vec());
                                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_image(&img));
                                }
                            }
                            if let Some(snapshot) = ctrl.snapshot(&session_id) {
                                if snapshot.status == SessionStatus::Disconnected {
                                    if let Some(err) = ctrl.take_auth_rejection(&session_id) {
                                        crate::chrome::remote_desktop_pane::prompt_credentials(&session_id,Some(err),cx);
                                    }
                                }
                                if let Some(item) = shell.tabs.iter_mut().find(|t| t.id == session_id) {
                                    if item.status != SessionStatus::Connected && snapshot.status == SessionStatus::Connected {
                                        if let (Some(v), Some(id)) = (&mut shell.vault_runtime, &item.host_id) {
                                            if let Err(e) = v.note_host_connected(id) { toast_error(e.to_string(), None); }
                                        }
                                    }
                                    item.status = snapshot.status;
                                } else {
                                    shell.update_workspace_desktop_status(&session_id,snapshot.status,cx);
                                }
                                shell.update_desktop_log_state(&session_id, &snapshot, cx);
                                if snapshot.status == SessionStatus::Connected && snapshot.render_image.is_some()
                                    && shell.desktop_is_focused(&session_id,cx)
                                {
                                    // The pane reads the latest immutable surface at draw time.
                                    // Keep at most one callback, without retaining any pixels.
                                    if paint_pending.get() { return; }
                                    if let Some(handle) = cx.windows().into_iter().find(|w| w.window_id() == shell.input_owner) {
                                        let pending = paint_pending.clone();
                                        let owner = cx.weak_entity();
                                        if handle.update(cx, |_, window, _| {
                                            pending.set(true);
                                            window.on_next_frame(move |_, cx| {
                                                pending.set(false);
                                                let _ = owner.update(cx, |_, cx| cx.notify());
                                            });
                                        }).is_ok() { return; }
                                    }
                                }
                            }
                            cx.notify();
                        }).is_err() {break;}
                    }
                })
                .detach();
            }
        }
    }

    pub(super) fn refresh_local_sftp_dir(&mut self, dir_path: String, cx: &mut Context<Self>) {
        self.refresh_sftp_dir(SftpPaneSide::Left, "local".to_string(), dir_path, cx);
    }

    pub(super) fn load_initial_sftp_local(&mut self, cx: &mut Context<Self>) {
        if self.sftp_local_loaded {
            return;
        }
        if let Some(tab) = self.sftp_state.left.active_tab().filter(|tab| tab.is_local) {
            let directory = tab.current_path.clone();
            self.sftp_local_loaded = true;
            self.refresh_local_sftp_dir(directory, cx);
        }
    }

    pub(super) fn refresh_sftp_dir(
        &mut self,
        side: SftpPaneSide,
        fs_key: String,
        dir_path: String,
        cx: &mut Context<Self>,
    ) {
        self.refresh_sftp_dir_after_disconnect(side, fs_key, dir_path, None, None, cx);
    }

    pub(super) fn refresh_sftp_dir_after_disconnect(
        &mut self,
        side: SftpPaneSide,
        fs_key: String,
        dir_path: String,
        prior_disconnect: Option<Arc<dyn netcatty_transport::SftpSession>>,
        duplicate_remote_user: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if side == SftpPaneSide::Sidebar {
            if let Some(id) = self.sidebar_files.active.clone() {
                self.list_sidebar_directory(&id, dir_path, cx);
            }
            return;
        }
        let ctrl = Arc::clone(&self.sftp_controller);
        let tokio = TokioRuntime::handle(cx);
        let Some(tab) = self.sftp_state.pane_mut(side).active_tab_mut() else {
            return;
        };
        let tab_id = tab.id.clone();
        let requested = dir_path;
        // Only initial remote listings may fall back. Normal navigation must
        // report the failure and restore its previously confirmed directory.
        let is_duplicate = duplicate_remote_user.is_some();
        let duplicate_home = duplicate_remote_user.map(|user| (tab.home_path.clone(), user));
        let connection = ctrl.session(&fs_key);
        let fs_key_task = fs_key.clone();
        let path_for_task = requested.clone();
        let request = uuid::Uuid::new_v4();
        tab.listing_request = Some(request);
        tab.loading = true;
        tab.error = None;
        cx.spawn(async move |this, cx| {
            let listed = tokio
                .spawn(async move {
                    if let Some(old) = prior_disconnect {
                        let _ = old.close().await;
                    }
                    let session = connection?;
                    let resolved = match path_for_task.as_str() {
                        "~" if fs_key_task == crate::chrome::sftp::state::LOCAL_FS_KEY => {
                            ctrl.home_dir(&fs_key_task).await?
                        }
                        "" => "/".to_owned(),
                        _ => path_for_task,
                    };
                    if let Some((home, user)) = duplicate_home {
                        return ctrl.list_initial_directory(&fs_key_task, session, resolved, home, &user).await;
                    }
                    let entries = ctrl.list_dir_for_session(&fs_key_task, &resolved, session).await?;
                    Ok((resolved, entries, false))
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |shell, cx| {
                let state = &mut shell.sftp_state;
                let Some(tab) = state.request_tab_mut(side, &tab_id).filter(|tab| {
                    tab.fs_key == fs_key && tab.listing_request == Some(request)
                }) else {
                    return;
                };
                tab.loading = false;
                if !tab.listing_still_wanted(&requested) {
                    cx.notify();
                    return;
                }
                match listed {
                    Ok((resolved, entries, new_home)) => {
                        if is_duplicate && resolved != requested {
                            tab.path_input = resolved.clone();
                            tab.history = vec![resolved.clone()];
                            tab.history_index = 0;
                            if new_home { tab.home_path = resolved.clone(); }
                        }
                        tab.confirm_directory();
                        tab.current_path = resolved.clone();
                        state.set_directory_entries(&fs_key, &resolved, entries);
                    }
                    Err(message) => {
                        tab.restore_directory();
                        tab.error = Some(message.clone());
                        state.status_banner = Some(message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn connect_sftp_host_tab(&mut self, side: SftpPaneSide, host: HostEntry, cx: &mut Context<Self>) {
        self.connect_sftp_host_tab_with_source(side, host, None, None, cx);
    }

}
