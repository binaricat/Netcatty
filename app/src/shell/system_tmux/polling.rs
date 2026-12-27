use super::*;

impl NetcattyShell {
    pub(in crate::shell) fn system_attempt(&self, cx: &App) -> Option<uuid::Uuid> {
        let id = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)?;
        let sessions = &self.workspace_controller.sessions;
        if sessions.get_session(&id)?.read(cx).status != netcatty_terminal::SessionStatus::Connected
        {
            return None;
        }
        sessions.get_transport(&id)?;
        Some(sessions.get_script_output_buffer(&id)?.connection_attempt())
    }

    pub(in crate::shell) fn bind_system_source(&mut self, attempt: Option<uuid::Uuid>, cx: &mut App) {
        use crate::chrome::side_panel::system_manager::{polling, telemetry};

        let system = &mut self.side_panel_state.system;
        if system.source_attempt == attempt {
            return;
        }
        if let Some(previous) = system.source_attempt {
            crate::ui_bridge::UiInputRegistry::remove_prefix(
                self.input_owner,
                &format!("sp.tmux.{previous}."),
                cx,
            );
            cx.default_global::<telemetry::SystemManagerTelemetryGlobal>()
                .clear_attempt(previous);
            cx.default_global::<polling::SystemPollGlobal>()
                .clear_attempt(previous);
        }
        let system = &mut self.side_panel_state.system;
        system.source_attempt = attempt;
        system.refresh_request = None;
        system.error = None;
        system.loaded = false;
        system.loading = false;
        system.expanded_tmux.clear();
        system.tmux_details.clear();
        system.tmux_prefetch = None;
        system.tmux_poll = None;
        system.tmux_prompt = None;
        system.tmux_busy.clear();
        system.tmux_action_errors.clear();
        system.tmux_sessions.clear();
        system.tmux_version = None;
        system.tmux_error = None;
        system.selected_pid = None;
        system.process_order = Default::default();
        system.expanded_container_id = None;
        system.confirm_action = None;
        system.confirm_busy = false;
        system.renice_pid = None;
        system.renice_busy = false;
        system.kube_container_picker = None;
        system.pending_container_action = None;
        system.container_panel_mounted = false;
        system.clear_container_data();
        system.action_error = None;
        system.process_action_error = None;
        system.list_refreshing = false;
        system.port_endpoints.clear();
        system.forward_editor = None;
        system.stopping_ports.clear();
        system.docker_error = None;
        system.images_error = None;
        system.kube_error = None;
        system.kube_scope_error = None;
        system.kube_contexts.clear();
        system.kube_context = None;
        system.kube_namespaces.clear();
        system.kube_namespace = None;
        system.services_error = None;
        system.ports_error = None;
        system.processes_error = None;
        system.capabilities = None;
        system.detected_container_sources.clear();
        system.processes.clear();
        system.listening_ports.clear();
        system.services.clear();
        system.docker_containers.clear();
        system.docker_images.clear();
        system.gpu_devices.clear();
        system.kube_pods.clear();
        system.cpu_history.clear();
        system.mem_history.clear();
        system.disk_history.clear();
        system.net_history.clear();
        system.overview = crate::chrome::side_panel::state::SystemOverviewMetrics {
            hostname: String::new(),
            os_label: String::new(),
            kernel: String::new(),
            uptime: String::new(),
            cpu_pct: 0.0,
            mem_used_gb: 0.0,
            mem_total_gb: 0.0,
            disk_pct: 0.0,
            load_avg: String::new(),
            net_rx_mbps: 0.0,
            net_tx_mbps: 0.0,
        };
    }

    pub(in crate::shell) fn force_refresh_active_system_tab(&mut self, cx: &mut Context<Self>) {
        use crate::chrome::side_panel::system_manager::{polling, telemetry};

        let visible = !self.app_locked
            && self.side_panel_state.open
            && self.side_panel_state.has_tool(SidePanelTool::SystemManager);
        let attempt = self.system_attempt(cx);
        let paused = cx
            .try_global::<polling::SystemPollGlobal>()
            .is_some_and(|g| g.paused);

        if let Some(key) =
            polling::resolve_poll_target(visible, paused, attempt, &self.side_panel_state.system)
        {
            let tab = key.target.panel_tab();
            if !tab.has_list_refresh() {
                telemetry::SystemManagerTelemetryGlobal::set_tab_loading(cx, key.attempt, tab, true);
            }
            let gen = cx
                .default_global::<polling::SystemPollGlobal>()
                .force_restart_primary(key.clone());
            if self.side_panel_state.system.capabilities.is_some()
                && tab.has_list_refresh()
            {
                self.side_panel_state.system.list_refreshing = true;
                self.spawn_system_poll_loop(gen, key, true, cx);
                return;
            }
            if matches!(
                key.target,
                polling::SystemPollTarget::Overview | polling::SystemPollTarget::Gpu
            ) {
                self.spawn_system_poll_loop(gen, key, true, cx);
            } else {
                self.spawn_system_poll_loop(gen, key, false, cx);
            }
        }
        self.trigger_live_system_manager_refresh(cx);
    }

    pub(in crate::shell) fn sync_system_source(&mut self, cx: &mut Context<Self>) {
        use crate::chrome::side_panel::state::SystemManagerTab;
        use crate::chrome::side_panel::system_manager::{polling, telemetry};

        self.sync_side_panel_notes_from_vault();
        self.sync_system_session_guard(cx);
        let visible = !self.app_locked
            && self.side_panel_state.open
            && self.side_panel_state.has_tool(SidePanelTool::SystemManager);
        let attempt = self.system_attempt(cx);

        if self.side_panel_state.system.source_attempt != attempt {
            self.bind_system_source(attempt, cx);
        }

        if visible && self.side_panel_state.reconcile_system_tab() {
            self.sync_system_session_guard(cx);
        }
        self.sync_container_panel(visible, cx);
        if !visible {
            if self.side_panel_state.system.loading {
                self.side_panel_state.system.refresh_request = None;
                self.side_panel_state.system.loading = false;
            }
            self.side_panel_state.system.list_refreshing = false;
            self.side_panel_state.system.tmux_prefetch = None;
            self.side_panel_state.system.tmux_poll = None;
            cx.default_global::<polling::SystemPollGlobal>().cancel_all();
            return;
        }

        if attempt.is_some()
            && self.side_panel_state.system.session_state
                == crate::chrome::side_panel::state::SystemSessionState::Connected
            && self.side_panel_state.system.refresh_request.is_none()
        {
            self.trigger_live_system_manager_refresh(cx);
        }

        if let Some(att) = attempt {
            if self.side_panel_state.system.active_tab == SystemManagerTab::Tmux {
                self.prefetch_tmux_details(att, cx);
            } else {
                self.side_panel_state.system.tmux_prefetch = None;
            }
        }

        let paused = cx
            .try_global::<polling::SystemPollGlobal>()
            .is_some_and(|g| g.paused);
        let desired_primary = polling::resolve_poll_target(
            visible,
            paused,
            attempt,
            &self.side_panel_state.system,
        );
        let desired_stats = polling::resolve_docker_stats_target(
            visible,
            paused,
            attempt,
            &self.side_panel_state.system,
        ).filter(|(_, _, id)| {
            use crate::chrome::side_panel::system_manager::{container_matches, system_filter_query};
            let state = &self.side_panel_state.system;
            let query = system_filter_query(state, self.input_owner, cx);
            state.docker_containers.iter().any(|c| &c.id == id && container_matches(c, state.docker_filter, &query))
        });

        let (need_start_primary, had_active) = {
            let g = cx.default_global::<polling::SystemPollGlobal>();
            (g.active != desired_primary, g.active.is_some())
        };
        if need_start_primary {
            self.side_panel_state.system.list_refreshing = false;
            if let Some(key) = desired_primary {
                let need_immediate = match key.target {
                    polling::SystemPollTarget::Overview => cx
                        .try_global::<telemetry::SystemManagerTelemetryGlobal>()
                        .and_then(|t| t.attempt(Some(key.attempt)))
                        .is_none_or(|a| a.overview.is_none()),
                    polling::SystemPollTarget::Gpu => cx
                        .try_global::<telemetry::SystemManagerTelemetryGlobal>()
                        .and_then(|t| t.attempt(Some(key.attempt)))
                        .is_none_or(|a| !a.gpu_loaded),
                    polling::SystemPollTarget::DockerContainers
                    | polling::SystemPollTarget::DockerImages
                    | polling::SystemPollTarget::KubernetesPods
                    | polling::SystemPollTarget::DockerCapabilitiesProbe => !self.side_panel_state.system.loading,
                    _ => self.side_panel_state.system.loaded && had_active,
                };
                let gen = cx
                    .default_global::<polling::SystemPollGlobal>()
                    .activate_primary(key.clone());
                if key.target == polling::SystemPollTarget::Tmux {
                    self.side_panel_state.system.tmux_poll = Some(uuid::Uuid::new_v4());
                } else {
                    self.side_panel_state.system.tmux_poll = None;
                }
                self.spawn_system_poll_loop(gen, key, need_immediate, cx);
            } else {
                cx.default_global::<polling::SystemPollGlobal>()
                    .cancel_primary();
                self.side_panel_state.system.tmux_poll = None;
            }
        } else if desired_primary
            .as_ref()
            .is_some_and(|k| k.target == polling::SystemPollTarget::Tmux)
            && self.side_panel_state.system.tmux_poll.is_none()
        {
            self.side_panel_state.system.tmux_poll = Some(uuid::Uuid::new_v4());
        }

        let need_start_stats =
            cx.default_global::<polling::SystemPollGlobal>().active_stats != desired_stats;
        if need_start_stats {
            if let Some(stats_key) = desired_stats {
                let stats_gen = cx
                    .default_global::<polling::SystemPollGlobal>()
                    .activate_stats(stats_key.clone());
                self.spawn_docker_stats_poll_loop(stats_gen, stats_key, cx);
            } else {
                cx.default_global::<polling::SystemPollGlobal>()
                    .cancel_stats();
            }
        }
    }

}
