use super::*;
use netcatty_domain::models::Host;

enum Surface {
    Terminal(TerminalLaunchSpec),
    Desktop(netcatty_domain::models::settings::SessionRestoreTab),
}

struct PaneLaunch {
    tab: WorkTabItem,
    host: Option<Host>,
    spec: Surface,
    declared_host: Option<Host>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkspaceOperation {
    Append,
    Create,
}

impl NetcattyShell {
    fn workspace_target_launches(
        &self,
        workspace_id: &str,
        operation: WorkspaceOperation,
        local: bool,
        shells: &[netcatty_transport::LocalShellInfo],
        host_ids: &[String],
    ) -> Result<Vec<PaneLaunch>, String> {
        let mut launches = Vec::new();
        let local_shells = local.then_some(None).into_iter().chain(shells.iter().map(Some));
        for shell in local_shells {
            let mut config = LocalPtyConfig::default();
            let title = if let Some(shell) = shell {
                crate::runtime::local_shell::configure_selected_shell(
                    &mut config,
                    shell,
                    self.settings_runtime.as_ref(),
                );
                shell.name.clone()
            } else {
                crate::runtime::local_shell::configure_workspace_local(
                    &mut config, self.settings_runtime.as_ref(),
                );
                crate::runtime::local_shell::configured_title(&config)
                    .unwrap_or_else(|| "Local Terminal".into())
            };
            launches.push(PaneLaunch {
                tab: WorkTabItem {
                    id: workspace_id.to_owned(),
                    title,
                    address: Some("localhost".into()),
                    host_id: None,
                    distro: None,
                    kind: WorkTabKind::Local,
                    status: SessionStatus::Connecting,
                },
                host: None,
                spec: Surface::Terminal(TerminalLaunchSpec::Local(config)),
                declared_host: None,
            });
        }
        if host_ids.is_empty() {
            return Ok(launches);
        }
        let vault = self.vault_runtime.as_ref().ok_or("Vault unavailable")?;
        let selected: HashSet<&str> = host_ids.iter().map(String::as_str).collect();
        for saved in vault
            .payload()
            .hosts
            .iter()
            .filter(|h| selected.contains(h.id.as_str()))
        {
            if let Some(reason) = self.host_execution_error("", &saved.id) {
                return Err(reason.into());
            }
            // Each selection opens the primary saved profile. A different pane in the
            // destination workspace may be using a temporary protocol or port override.
            let effective = self.resolved_session_host("", &saved.id).ok_or_else(|| {
                format!("Cannot resolve connection settings for {}.", saved.label)
            })?;
            let entry = crate::runtime::vault_runtime::domain_host_to_ui(&effective);
            if matches!(entry.protocol, HostProtocol::Rdp | HostProtocol::Vnc) {
                if entry.hostname.trim().is_empty() {
                    return Err(format!("No address for {}.", entry.label));
                }
                launches.push(PaneLaunch {
                    spec: Surface::Desktop(Self::desktop_workspace_record(&entry, &effective)),
                    tab: WorkTabItem {
                        id: workspace_id.to_owned(),
                        title: entry.label,
                        host_id: Some(entry.id),
                        address: Some(entry.hostname),
                        distro: Some(entry.distro),
                        kind: WorkTabKind::Ssh,
                        status: SessionStatus::Connecting,
                    },
                    host: Some(effective),
                    declared_host: None,
                });
                continue;
            }
            let mut spec = self
                .terminal_destination_launch("", &entry, Some(&effective))
                .ok_or_else(|| format!("Cannot open a terminal for {}.", entry.label))?;
            if operation == WorkspaceOperation::Create && entry.protocol == HostProtocol::Local {
                if let TerminalLaunchSpec::Local(config) = &mut spec {
                    crate::runtime::local_shell::configure_created_saved_local(
                        config,
                        saved,
                        self.settings_runtime.as_ref(),
                    );
                }
            }
            launches.push(PaneLaunch {
                tab: WorkTabItem {
                    id: workspace_id.to_owned(),
                    title: entry.label,
                    address: Some(entry.hostname),
                    host_id: Some(entry.id),
                    distro: Some(entry.distro),
                    kind: WorkTabKind::from_protocol(entry.protocol),
                    status: SessionStatus::Connecting,
                },
                host: Some(effective),
                spec: Surface::Terminal(spec),
                declared_host: (operation == WorkspaceOperation::Create).then(|| saved.clone()),
            });
        }
        Ok(launches)
    }

    pub(super) fn is_workspace_add_target(&self, id: &str, cx: &App) -> bool {
        self.tabs.iter().any(|tab| tab.id == id)
            && (self.workspace_tab_ids.contains(id)
                || self.workspace_controller.pane_count(id, cx) > 1
                || self
                    .restored_workspaces
                    .get(id)
                    .is_some_and(|w| w.root.pane_count() > 1))
    }

    /// Returns true for existing workspaces as well as standalone terminal tabs
    /// (`Ssh` / `Local`) that can be auto-promoted into a workspace when appending sessions.
    pub(super) fn can_append_session_target(&self, id: &str, cx: &App) -> bool {
        self.is_workspace_add_target(id, cx)
            || self.tabs.iter().any(|tab| {
                tab.id == id && matches!(tab.kind, WorkTabKind::Ssh | WorkTabKind::Local)
            })
    }

    pub(super) fn append_workspace_targets(
        &mut self,
        workspace_id: &str,
        local: bool,
        host_ids: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        self.append_workspace_targets_with_owner(workspace_id, local, host_ids, false, cx)
    }

    pub(super) fn append_workspace_targets_with_owner(
        &mut self,
        workspace_id: &str,
        local: bool,
        host_ids: &[String],
        external_mcp: bool,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        self.append_workspace_selection(workspace_id, local, &[], host_ids, external_mcp, cx)
    }

    pub(super) fn append_workspace_selection(
        &mut self,
        workspace_id: &str,
        local: bool,
        shells: &[netcatty_transport::LocalShellInfo],
        host_ids: &[String],
        external_mcp: bool,
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        if self.app_locked {
            return Err("The app is locked.".into());
        }
        let allowed = if external_mcp {
            self.is_workspace_add_target(workspace_id, cx)
        } else {
            self.can_append_session_target(workspace_id, cx)
        };
        if !allowed {
            return Err("Workspace no longer available.".into());
        }
        let launches = self.workspace_target_launches(
            workspace_id,
            WorkspaceOperation::Append,
            local,
            shells,
            host_ids,
        )?;
        if external_mcp
            && launches
                .iter()
                .any(|l| matches!(l.spec, Surface::Desktop(_)))
        {
            return Err("Remote desktops cannot be opened as external terminal sessions.".into());
        }
        if launches.is_empty() {
            return Ok(Vec::new());
        }
        if self
            .workspace_controller
            .get_workspace(workspace_id)
            .is_none()
        {
            let target = self
                .tabs
                .iter()
                .find(|t| t.id == workspace_id)
                .cloned()
                .ok_or("Workspace no longer available.")?;
            if !self.restore_terminal_workspace(&target, cx) {
                return Err("Workspace no longer available.".into());
            }
        }
        if !self.is_workspace_add_target(workspace_id, cx) {
            self.workspace_tab_ids.insert(workspace_id.to_owned());
            self.workspace_controller
                .promote_to_workspace(workspace_id, cx);
            self.promote_side_panel_for_workspace(workspace_id, cx);
        }
        let theme = self.current_terminal_theme(cx);
        let created = launches
            .into_iter()
            .map(|launch| {
                let id = self.append_workspace_pane(launch, &theme, cx)?;
                // Persisting an appended pane precedes the host_open reply.
                if external_mcp {
                    self.workspace_controller.mark_external_mcp_owned(&id, cx);
                }
                Ok::<_, String>(id)
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.persist_session_tabs(cx);
        cx.notify();
        Ok(created)
    }
    #[cfg(test)]
    pub(super) fn create_workspace_targets(
        &mut self,
        local: bool,
        host_ids: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Option<String>, String> {
        self.create_workspace_selection(local, &[], host_ids, cx)
    }

    pub(super) fn create_workspace_selection(
        &mut self,
        local: bool,
        shells: &[netcatty_transport::LocalShellInfo],
        host_ids: &[String],
        cx: &mut Context<Self>,
    ) -> Result<Option<String>, String> {
        if self.app_locked {
            return Err("The app is locked.".into());
        }
        let workspace_id = format!("ws-{}", uuid::Uuid::new_v4());
        let mut launches = self
            .workspace_target_launches(
                &workspace_id,
                WorkspaceOperation::Create,
                local,
                shells,
                host_ids,
            )?
            .into_iter();
        let Some(PaneLaunch {
            tab,
            host,
            spec,
            declared_host,
        }) = launches.next()
        else {
            return Ok(None);
        };
        let theme = self.current_terminal_theme(cx);
        let config = self.terminal_config_for_host(host.as_ref(), cx);
        let (first_id, workspace) = match spec {
            Surface::Desktop(pane) => {
                let first_id = pane.tab_id.clone();
                let mut layout =
                    crate::runtime::workspace_runtime::RestoredWorkspace::from_single_tab(&pane);
                layout.explicit_workspace = true;
                layout.root = netcatty_terminal::SplitWorkspaceNode::pane(first_id.clone());
                layout.focused_session_id = first_id.clone();
                layout.panes = std::collections::BTreeMap::from([(first_id.clone(), pane.clone())]);
                let views = self.workspace_desktop_views(&layout, cx);
                let workspace = self
                    .workspace_controller
                    .open_mixed_layout(
                        &workspace_id,
                        &layout,
                        Default::default(),
                        None,
                        theme.clone(),
                        views,
                        cx,
                    )
                    .ok_or("Could not open desktop workspace.")?;
                self.connect_workspace_desktop(&pane, cx);
                (first_id, workspace)
            }
            Surface::Terminal(spec) => {
                let first_id = uuid::Uuid::new_v4().to_string();
                let workspace = self.workspace_controller.open_workspace_session(
                    &workspace_id,
                    &first_id,
                    &tab.title,
                    tab.address.as_deref().unwrap_or_default(),
                    spec,
                    Some(theme.clone()),
                    config,
                    cx,
                );
                self.bind_workspace_pane(
                    &first_id,
                    &tab,
                    host.as_ref(),
                    declared_host.as_ref(),
                    cx,
                );
                (first_id, workspace)
            }
        };
        for launch in launches {
            if let Err(error) = self.append_workspace_pane(launch, &theme, cx) {
                for id in workspace.read(cx).root.collect_session_ids() {
                    self.release_workspace_desktop(&id, cx);
                }
                self.workspace_controller.close_workspace(&workspace_id, cx);
                return Err(error);
            }
        }
        workspace.update(cx, |w, cx| {
            w.view_mode = netcatty_terminal::WorkspaceViewMode::Focus;
            w.set_focused(first_id, cx);
            cx.notify();
        });
        self.tabs.push(WorkTabItem {
            title: "Workspace".into(),
            ..tab
        });
        self.workspace_tab_ids.insert(workspace_id.clone());
        self.workspace_controller
            .promote_to_workspace(&workspace_id, cx);
        self.observe_terminal_workspace(&workspace_id, &workspace, cx);
        self.persist_session_tabs(cx);
        cx.notify();
        Ok(Some(workspace_id))
    }

    fn append_workspace_pane(
        &mut self,
        PaneLaunch {
            tab,
            host,
            spec,
            declared_host,
        }: PaneLaunch,
        theme: &netcatty_terminal::TerminalTheme,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let spec = match spec {
            Surface::Terminal(spec) => spec,
            Surface::Desktop(pane) => {
                let ws = self
                    .workspace_controller
                    .get_workspace(&tab.id)
                    .ok_or("Workspace no longer available.")?;
                let view = self
                    .workspace_desktop_view(&pane, None, cx)
                    .ok_or("Unknown desktop protocol.")?;
                ws.update(cx, |ws, cx| {
                    ws.append_root_pane(pane.tab_id.clone(), view, cx)
                });
                self.connect_workspace_desktop(&pane, cx);
                return Ok(pane.tab_id);
            }
        };
        let config = self.terminal_config_for_host(host.as_ref(), cx);
        let id = self
            .workspace_controller
            .append_root_pane(
                &tab.id,
                uuid::Uuid::new_v4().to_string(),
                tab.title.clone(),
                tab.address.clone().unwrap_or_default(),
                spec,
                Some(theme.clone()),
                config,
                cx,
            )
            .ok_or("Could not add a pane to this workspace.")?;
        self.bind_workspace_pane(&id, &tab, host.as_ref(), declared_host.as_ref(), cx);
        if self.workspace_controller.pane_count(&tab.id, cx) == 1 {
            self.sync_single_pane_tab(&tab.id, host.as_ref(), None, cx);
            if self.active_tab_id == tab.id {
                self.active_host_id = tab.host_id;
            }
        }
        Ok(id)
    }

    fn bind_workspace_pane(
        &mut self,
        id: &str,
        tab: &WorkTabItem,
        host: Option<&Host>,
        declared_host: Option<&Host>,
        cx: &mut Context<Self>,
    ) {
        let entity = self
            .workspace_controller
            .sessions
            .get_session(id)
            .expect("new workspace pane has a registered terminal session");
        self.initialize_terminal_host(&entity, host, declared_host, cx);
        self.bind_terminal_tab(tab, id, cx);
    }
}

#[cfg(all(test, feature = "ui-tests", unix))]
#[path = "workspace_add_tests.rs"]
mod tests;
