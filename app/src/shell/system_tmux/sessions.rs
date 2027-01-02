use super::*;

impl NetcattyShell {
    pub(super) fn spawn_system_poll_loop(
        &mut self,
        gen: u64,
        mut key: crate::chrome::side_panel::system_manager::polling::SystemPollKey,
        immediate: bool,
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::side_panel::state::{
            GpuDeviceRow, KubePodRow,
            ListeningPortRow, ProcessRow, SystemServiceRow,
        };
        use crate::chrome::side_panel::system_manager::{polling, telemetry};
        use netcatty_transport::system_manager::{
            DefaultSystemManagerService,
        };

        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) else {
            return;
        };
        let local = matches!(self.workspace_controller.sessions.session_launch_spec(&sid),
            Some(crate::runtime::terminal_runtime::TerminalLaunchSpec::Local(_)));
        let sp_ctrl = self.sidepanel_controller.clone();
        if let Some(ref ctrl) = sp_ctrl {
            ctrl.register_terminal_session(transport.clone());
        }
        let service = sp_ctrl
            .as_ref()
            .map(|c| c.system_manager_service())
            .unwrap_or_else(|| {
                let svc = std::sync::Arc::new(DefaultSystemManagerService::new());
                svc.register_session(transport.clone());
                svc
            });
        if local {
            service.set_session_meta(&sid, netcatty_transport::system_manager::SessionExecMeta {
                is_local: true,
                ..Default::default()
            });
        }
        let docker_service = cx.default_global::<polling::SystemPollGlobal>()
            .docker_reader(key.attempt, self.side_panel_state.system.docker_runtime)
            .unwrap_or_else(|| service.clone());
        let tmux_service = sp_ctrl
            .as_ref()
            .map(|c| c.tmux_source(&sid))
            .unwrap_or_else(|| service.clone());

        let runtime = TokioRuntime::handle(cx);
        let kube_reload = cx.default_global::<polling::SystemPollGlobal>().kube_reload.clone();
        let overview_prime = cx.default_global::<polling::SystemPollGlobal>().overview_prime.clone();
        let manual_list_refresh = self.side_panel_state.system.list_refreshing
            && key.target.panel_tab().has_list_refresh();
        if immediate && key.target.panel_tab().has_list_refresh() {
            let state = &mut self.side_panel_state.system;
            if !manual_list_refresh && key.target.panel_tab() == crate::chrome::side_panel::state::SystemManagerTab::Docker {
                for record in state.container_inspect.values_mut().chain(state.image_inspect.values_mut()) {
                    record.loading = false;
                    record.request = None;
                }
            }
            state.list_refreshing = true;
            if !manual_list_refresh {
                match key.target {
                    polling::SystemPollTarget::Ports => {
                        state.listening_ports.clear();
                        state.port_endpoints.clear();
                    }
                    polling::SystemPollTarget::Services => state.services.clear(),
                    _ => {}
                }
            }
        }
        #[cfg(all(test, feature = "ui-tests"))]
        let mut probe = if key.target == polling::SystemPollTarget::Tmux {
            cx.default_global::<TmuxPollProbe>().0.take()
        } else {
            None
        };
        cx.spawn(async move |this, cx| {
            let mut first_tick = immediate;
            loop {
                let show_feedback = first_tick && manual_list_refresh;
                let warm_both = first_tick && !manual_list_refresh;
                let sleep_dur = this
                    .update(cx, |s, cx| {
                        let attempt_ok = !s.app_locked && s.system_attempt(cx) == Some(key.attempt);
                        let poll_g = cx.default_global::<polling::SystemPollGlobal>();
                        if !poll_g.is_primary_current(gen, &key) || !attempt_ok {
                            return None;
                        }
                        if first_tick {
                            return Some(std::time::Duration::ZERO);
                        }
                        #[cfg(test)]
                        if let Some(custom) = poll_g.test_interval_override {
                            return Some(custom);
                        }
                        let ts = s
                            .settings_runtime
                            .as_ref()
                            .map(|r| r.settings().terminal_settings.clone())
                            .unwrap_or_default();
                        let base_secs = polling::resolve_poll_interval_secs(key.target, &ts);
                        let failures = poll_g.failures_for(key.attempt, key.target);
                        Some(polling::poll_delay_with_backoff(base_secs, failures))
                    })
                    .ok()
                    .flatten();

                let Some(delay) = sleep_dur else {
                    break;
                };
                first_tick = false;

                let local_overview = local && key.target == polling::SystemPollTarget::Overview;
                if !delay.is_zero()
                    && runtime
                        .spawn(async move {
                            if local_overview {
                                crate::runtime::local_stats::wait_for_toolbar_or_timeout(delay).await;
                            } else {
                                tokio::time::sleep(delay).await;
                            }
                        })
                        .await
                        .is_err()
                {
                    break;
                }

                enum PollStepContext {
                    Skip,
                    Overview,
                    Processes,
                    Ports(Option<uuid::Uuid>),
                    Services(Option<uuid::Uuid>),
                    Tmux(Option<uuid::Uuid>),
                    DockerCapsProbe,
                    DockerContainers(netcatty_transport::system_manager::ContainerRuntime),
                    DockerImages(netcatty_transport::system_manager::ContainerRuntime),
                    KubernetesPods {
                        context: Option<String>,
                        namespace: Option<String>,
                        reload_scopes: bool,
                    },
                    Gpu,
                }

                let step = this
                    .update(cx, |s, cx| {
                        let attempt_ok = !s.app_locked
                            && s.system_attempt(cx) == Some(key.attempt)
                            && s.side_panel_state.system.source_attempt == Some(key.attempt);
                        let poll_g = cx.default_global::<polling::SystemPollGlobal>();
                        if !poll_g.is_primary_current(gen, &key) || !attempt_ok {
                            return None;
                        }
                        let state = &s.side_panel_state.system;
                        if state.loading
                            && !matches!(
                                key.target,
                                polling::SystemPollTarget::Overview
                                    | polling::SystemPollTarget::DockerContainers
                                    | polling::SystemPollTarget::DockerImages
                                    | polling::SystemPollTarget::KubernetesPods
                                    | polling::SystemPollTarget::Gpu
                            )
                        {
                            return Some(PollStepContext::Skip);
                        }
                        let ctx = match key.target {
                            polling::SystemPollTarget::Overview => PollStepContext::Overview,
                            polling::SystemPollTarget::Processes => PollStepContext::Processes,
                            polling::SystemPollTarget::Ports => PollStepContext::Ports(state.refresh_request),
                            polling::SystemPollTarget::Services => PollStepContext::Services(state.refresh_request),
                            polling::SystemPollTarget::Tmux => {
                                PollStepContext::Tmux(state.refresh_request)
                            }
                            polling::SystemPollTarget::DockerCapabilitiesProbe => {
                                PollStepContext::DockerCapsProbe
                            }
                            polling::SystemPollTarget::DockerContainers => {
                                let rt = state
                                    .docker_runtime
                                    .to_container_runtime()
                                    .unwrap_or(netcatty_transport::system_manager::ContainerRuntime::Docker);
                                PollStepContext::DockerContainers(rt)
                            }
                            polling::SystemPollTarget::DockerImages => {
                                let rt = state
                                    .docker_runtime
                                    .to_container_runtime()
                                    .unwrap_or(netcatty_transport::system_manager::ContainerRuntime::Docker);
                                PollStepContext::DockerImages(rt)
                            }
                            polling::SystemPollTarget::KubernetesPods => {
                                PollStepContext::KubernetesPods {
                                    context: state.kube_context.clone(),
                                    namespace: state.kube_namespace.clone(),
                                    reload_scopes: show_feedback || state.kube_scope_error.is_some()
                                        || state.kube_contexts.is_empty() || state.kube_namespaces.is_empty(),
                                }
                            }
                            polling::SystemPollTarget::Gpu => PollStepContext::Gpu,
                        };
                        Some(ctx)
                    })
                    .ok()
                    .flatten();

                let Some(step) = step else {
                    break;
                };

                let started = std::time::Instant::now();
                let mut pending = false;
                match step {
                    PollStepContext::Skip => continue,
                    PollStepContext::Overview if local => {
                        let result = runtime.spawn_blocking(crate::runtime::local_stats::overview).await;
                        let _ = this.update(cx, |shell, cx| {
                            if shell.app_locked || shell.system_attempt(cx) != Some(key.attempt)
                                || !cx.default_global::<polling::SystemPollGlobal>().is_primary_current(gen, &key)
                            {
                                return;
                            }
                            match result {
                                Ok(snap) => {
                                    telemetry::apply_overview_to_panel_state(&mut shell.side_panel_state.system, &snap);
                                    telemetry::SystemManagerTelemetryGlobal::record_overview_success(cx, key.attempt, snap);
                                    cx.default_global::<polling::SystemPollGlobal>().record_success(key.attempt, key.target);
                                }
                                Err(err) => {
                                    telemetry::SystemManagerTelemetryGlobal::record_overview_error(cx, key.attempt, err.to_string());
                                    cx.default_global::<polling::SystemPollGlobal>().record_failure(key.attempt, key.target);
                                }
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Overview => {
                        // Rate fields need two samples; the first poll after opening primes
                        // with an extra sample one second earlier instead of showing zeros.
                        let attempt = key.attempt;
                        let prime = cx.read_default_global::<
                            telemetry::SystemManagerTelemetryGlobal,
                            bool,
                        >(|g, _| {
                            g.attempt(Some(attempt))
                                .map(|entry| entry.overview_prev.is_empty())
                                .unwrap_or(true)
                        });
                        let svc = service.clone();
                        let id = sid.clone();
                        let cancel = overview_prime.clone();
                        let Ok((res, latency_ms, baseline, now_ms)) = runtime
                            .spawn(async move {
                                let is_local = svc.get_session_meta(&id).is_some_and(|m| m.is_local);
                                let ping = (!is_local).then(|| {
                                    let svc = svc.clone();
                                    let id = id.clone();
                                    tokio::spawn(async move { svc.transport_ping(&id, 3000).await })
                                });
                                let sample = || svc.exec_on_session(
                                    &id,
                                    telemetry::overview_stats_command_posix(),
                                    10_000,
                                    netcatty_transport::system_manager::SessionExecOptions::default(),
                                );
                                let clock = || std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(0);
                                let mut result = sample().await;
                                let mut baseline = None;
                                if prime && result.success && !result.pending {
                                    let sampled_at = clock();
                                    tokio::select! {
                                        biased;
                                        _ = cancel.cancelled() => return (result, None, None, clock()),
                                        _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
                                    }
                                    baseline = Some((result.stdout, sampled_at));
                                    result = sample().await;
                                }
                                let now_ms = clock();
                                let latency = match ping {
                                    Some(handle) => handle.await.ok().flatten(),
                                    None => None,
                                };
                                (result, latency, baseline, now_ms)
                            })
                            .await
                        else {
                            break;
                        };
                        pending = res.pending;
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            if res.pending {
                                return;
                            }
                            if !res.success {
                                let err = res.command_error("Failed to collect server stats");
                                telemetry::SystemManagerTelemetryGlobal::record_overview_error(
                                    cx,
                                    key.attempt,
                                    err,
                                );
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                                cx.notify();
                                return;
                            }
                            let mut prev = cx
                                .default_global::<telemetry::SystemManagerTelemetryGlobal>()
                                .ensure_attempt(key.attempt)
                                .overview_prev
                                .clone();
                            if let Some((raw, sampled_at)) = baseline {
                                let _ = telemetry::parse_overview_stats_output(
                                    &raw,
                                    &mut prev,
                                    sampled_at,
                                    latency_ms,
                                );
                            }
                            match telemetry::parse_overview_stats_output(
                                &res.stdout,
                                &mut prev,
                                now_ms,
                                latency_ms,
                            ) {
                                Ok(snap) => {
                                    cx.default_global::<telemetry::SystemManagerTelemetryGlobal>()
                                        .ensure_attempt(key.attempt)
                                        .overview_prev = prev;
                                    telemetry::apply_overview_to_panel_state(
                                        &mut shell.side_panel_state.system,
                                        &snap,
                                    );
                                    telemetry::SystemManagerTelemetryGlobal::record_overview_success(
                                        cx,
                                        key.attempt,
                                        snap,
                                    );
                                    cx.default_global::<polling::SystemPollGlobal>()
                                        .record_success(key.attempt, key.target);
                                }
                                Err(err) => {
                                    telemetry::SystemManagerTelemetryGlobal::record_overview_error(
                                        cx,
                                        key.attempt,
                                        err,
                                    );
                                    cx.default_global::<polling::SystemPollGlobal>()
                                        .record_failure(key.attempt, key.target);
                                }
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Processes => {
                        let svc = service.clone();
                        let id = sid.clone();
                        let Ok(out) = runtime
                            .spawn(async move { svc.list_processes_extended(&id).await })
                            .await
                        else {
                            break;
                        };
                        pending = out.pending;
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            shell.side_panel_state.system.list_refreshing = pending || show_feedback;
                            if out.pending {
                                cx.notify();
                                return;
                            }
                            let state = &mut shell.side_panel_state.system;
                            if out.success {
                                state.loaded = true;
                                state.processes_error = None;
                                state.processes = out
                                    .data
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|p| ProcessRow {
                                        pid: p.pid,
                                        ppid: p.ppid,
                                        user: p.user,
                                        name: p.command,
                                        cpu_pct: p.cpu_percent,
                                        mem_pct: p.mem_percent,
                                        mem_mb: (p.rss_kb / 1024) as u32,
                                        rss_kb: p.rss_kb,
                                        vsz_kb: p.vsz_kb,
                                        elapsed: p.elapsed,
                                        state: p.stat,
                                    })
                                    .collect();
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                state.processes_error = out.error.or(out.error_code);
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Ports(request) => {
                        let svc = service.clone();
                        let id = sid.clone();
                        let Ok(out) = runtime
                            .spawn(async move { svc.list_listening_ports_rich(&id).await })
                            .await
                        else {
                            break;
                        };
                        pending = out.pending;
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_list_current(gen, &key, &shell.side_panel_state.system, request)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            shell.side_panel_state.system.list_refreshing = pending || show_feedback;
                            if out.pending {
                                cx.notify();
                                return;
                            }
                            let state = &mut shell.side_panel_state.system;
                            state.port_endpoints.clear();
                            if out.success {
                                state.loaded = true;
                                state.ports_error = None;
                                state.listening_ports = out
                                    .data
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|p| {
                                        ListeningPortRow {
                                            proto: p.protocol,
                                            bind_addr: p.address,
                                            port: p.port,
                                            process: p.process_name,
                                            pid: p.pid.unwrap_or(0),
                                            forwarded: false,
                                        }
                                    })
                                    .collect();
                                shell.update_system_port_endpoints(cx);
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                state.listening_ports.clear();
                                state.ports_error = out.error.or(out.error_code);
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Services(request) => {
                        let svc = service.clone();
                        let id = sid.clone();
                        let Ok(out) = runtime
                            .spawn(async move { svc.list_services_rich(&id).await })
                            .await
                        else {
                            break;
                        };
                        pending = out.pending;
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_list_current(gen, &key, &shell.side_panel_state.system, request)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            shell.side_panel_state.system.list_refreshing = pending || show_feedback;
                            if out.pending {
                                cx.notify();
                                return;
                            }
                            let state = &mut shell.side_panel_state.system;
                            if out.success {
                                state.loaded = true;
                                state.services_error = None;
                                state.services = out
                                    .data
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|u| SystemServiceRow {
                                        unit: u.name,
                                        description: u.description,
                                        active: u.active_state.eq_ignore_ascii_case("active"),
                                        enabled: u.load_state.eq_ignore_ascii_case("loaded"),
                                        active_state: u.active_state,
                                        sub_state: u.sub_state,
                                        scope: u.scope,
                                    })
                                    .collect();
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                state.services.clear();
                                state.services_error = out.error.or(out.error_code);
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Tmux(request) => {
                        let backend = tmux_service.clone();
                        let id = sid.clone();
                        let Ok(result) = runtime
                            .spawn(async move { backend.list_tmux_sessions_rich(&id).await })
                            .await
                        else {
                            break;
                        };
                        #[cfg(all(test, feature = "ui-tests"))]
                        if let Some(p) = probe.as_mut() {
                            assert!(result.sessions.iter().any(|row| row.name == "cedar"));
                            assert!(p.ready.replace(Some(gen)).is_none());
                            (&mut p.release).await.unwrap();
                        }
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            let state = &mut shell.side_panel_state.system;
                            if state.source_attempt != Some(key.attempt)
                                || state.refresh_request != request
                                || state.loading
                            {
                                return;
                            }
                            if result.error.is_none() {
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            #[cfg(all(test, feature = "ui-tests"))]
                            if let Some(p) = &probe {
                                p.applied.set(true);
                            }
                            LiveSidePanelController::sync_tmux_list(
                                state,
                                &result.sessions,
                                result.tmux_version,
                                result.error,
                            );
                            let expanded = state.expanded_tmux.clone();
                            for name in expanded {
                                shell.load_tmux_details(&name, false, cx);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::DockerCapsProbe => {
                        let svc = service.clone();
                        let id = sid.clone();
                        let Ok(out) = runtime
                            .spawn(async move { svc.probe_capabilities_extended(&id).await })
                            .await
                        else {
                            break;
                        };
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            shell.side_panel_state.system.list_refreshing = false;
                            if out.success {
                                if let Some(caps) = out.data {
                                    shell.side_panel_state.system.capabilities = Some(caps);
                                    shell.side_panel_state.system.container_panel_mounted = false;
                                    shell.sync_system_source(cx);
                                    cx.default_global::<polling::SystemPollGlobal>()
                                        .record_success(key.attempt, key.target);
                                }
                            } else {
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::DockerContainers(rt) | PollStepContext::DockerImages(rt) => {
                        use polling::SystemPollTarget::{DockerContainers, DockerImages};
                        let tables: &[_] = if warm_both {
                            &[DockerContainers, DockerImages]
                        } else {
                            std::slice::from_ref(&key.target)
                        };
                        for &table in tables {
                            if !this.update(cx, |shell, cx| shell.container_poll_current(gen, &key, cx)).unwrap_or(false) {
                                break;
                            }
                            let svc = docker_service.clone();
                            let id = sid.clone();
                            let Ok(result) = runtime.spawn(async move {
                                if table == DockerContainers {
                                    super::super::system_containers::List::Containers(svc.list_containers_for_runtime(&id, rt).await)
                                } else {
                                    super::super::system_containers::List::Images(svc.list_images_for_runtime(&id, rt).await)
                                }
                            }).await else { break };
                            let _ = this.update(cx, |shell, cx| {
                                if !shell.container_poll_current(gen, &key, cx) {
                                    return;
                                }
                                let visible = key.target == table;
                                if visible {
                                    pending = result.pending();
                                    shell.side_panel_state.system.list_refreshing = pending || show_feedback;
                                }
                                if result.pending() { return; }
                                let success = result.success();
                                let changed = result.apply(&mut shell.side_panel_state.system);
                                let poll = cx.default_global::<polling::SystemPollGlobal>();
                                if success {
                                    poll.record_success(key.attempt, table);
                                } else {
                                    poll.record_failure(key.attempt, table);
                                }
                                if visible && success && (warm_both || changed) {
                                    let inspect_generation = poll.inspect_generation;
                                    shell.prefetch_inspects(inspect_generation, &key, cx);
                                }
                                cx.notify();
                            });
                        }
                    }
                    PollStepContext::KubernetesPods { context, namespace, reload_scopes } => {
                        let Some(ctrl) = sp_ctrl.clone() else {
                            continue;
                        };
                        let Some(reload) = kube_reload.clone() else { break };
                        let id = sid.clone();
                        let Ok((scope, pods, pod_err)) =
                            runtime
                                .spawn(async move {
                                    if let (false, Some(context), Some(namespace)) =
                                        (reload_scopes, context.as_ref(), namespace.as_ref())
                                    {
                                        let out = ctrl.kubectl_run(&id, netcatty_transport::system_manager::KubectlOp::Pods {
                                            context: context.clone(),
                                            namespace: namespace.clone(),
                                        }).await;
                                        return (None, out.pods.unwrap_or_default(), out.error.or(out.error_code));
                                    }
                                    let (contexts, ctx_name, namespaces, ns_name, pods, scope_err, pod_err) =
                                        ctrl.load_kube_scope_and_pods(&id, context.as_deref(), namespace.as_deref(), reload).await;
                                    (Some((contexts, ctx_name, namespaces, ns_name, scope_err)), pods, pod_err)
                                })
                                .await
                        else {
                            break;
                        };
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            let state = &mut shell.side_panel_state.system;
                            state.loaded = true;
                            state.list_refreshing = show_feedback;
                            state.kube_pods.clear();
                            if let Some((contexts, ctx_name, namespaces, ns_name, scope_err)) = scope {
                                if scope_err.is_some()
                                    || state.kube_context != ctx_name
                                    || state.kube_namespace != ns_name
                                {
                                    state.kube_container_picker = None;
                                    state.confirm_action = None;
                                }
                                state.kube_contexts = contexts;
                                state.kube_context = ctx_name;
                                state.kube_namespaces = namespaces;
                                state.kube_namespace = ns_name;
                                state.kube_scope_error = scope_err;
                                key.scope = polling::kube_scope(state);
                                cx.default_global::<polling::SystemPollGlobal>().active = Some(key.clone());
                            }
                            let resolved = reload_scopes && state.kube_scope_error.is_none()
                                && state.kube_context.is_some() && state.kube_namespace.is_some();
                            state.kube_error = pod_err.clone();
                            if state.kube_scope_error.is_none() && pod_err.is_none() {
                                state.kube_pods = pods
                                    .into_iter()
                                    .filter(|k| Some(&k.namespace) == state.kube_namespace.as_ref())
                                    .map(|k| KubePodRow {
                                        namespace: k.namespace,
                                        name: k.name,
                                        ready: k.ready,
                                        status: k.status,
                                        restarts: k.restarts,
                                        age: k.age,
                                        node: k.node.unwrap_or_else(|| "cluster".to_string()),
                                        containers: k.containers,
                                        shell_containers: k.shell_containers,
                                    })
                                    .collect();
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            if resolved {
                                shell.remember_container_selection(false, cx);
                            }
                            cx.notify();
                        });
                    }
                    PollStepContext::Gpu => {
                        let svc = service.clone();
                        let id = sid.clone();
                        let Ok(out) = runtime
                            .spawn(async move { svc.list_accelerators(&id).await })
                            .await
                        else {
                            break;
                        };
                        let _ = this.update(cx, |shell, cx| {
                            if !cx
                                .default_global::<polling::SystemPollGlobal>()
                                .is_primary_current(gen, &key)
                                || shell.system_attempt(cx) != Some(key.attempt)
                            {
                                return;
                            }
                            if out.pending {
                                return;
                            }
                            if out.success {
                                let snap = out.data.unwrap_or(
                                    netcatty_transport::system_manager::AcceleratorSnapshot {
                                        devices: Vec::new(),
                                        processes: Vec::new(),
                                        nvidia_driver_version: None,
                                        probed_at: 0,
                                    },
                                );
                                shell.side_panel_state.system.loaded = true;
                                shell.side_panel_state.system.gpu_devices = snap
                                    .devices
                                    .iter()
                                    .map(|d| GpuDeviceRow {
                                        index: d.index as u8,
                                        name: d.name.clone(),
                                        util_pct: d
                                            .utilization_percent
                                            .unwrap_or(0.0)
                                            .clamp(0.0, 100.0)
                                            as u8,
                                        vram_used_mb: d.memory_used_mb.unwrap_or(0.0) as u32,
                                        vram_total_mb: d.memory_total_mb.unwrap_or(0.0) as u32,
                                        temp_c: d
                                            .temperature_c
                                            .unwrap_or(0.0)
                                            .clamp(0.0, 150.0)
                                            as u8,
                                        power_w: d
                                            .power_draw_w
                                            .unwrap_or(0.0)
                                            .clamp(0.0, 1000.0)
                                            as u16,
                                    })
                                    .collect();
                                telemetry::SystemManagerTelemetryGlobal::record_gpu_success(
                                    cx,
                                    key.attempt,
                                    snap,
                                );
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_success(key.attempt, key.target);
                            } else {
                                let err = out
                                    .error
                                    .or(out.error_code)
                                    .unwrap_or_else(|| "Failed to load accelerator stats".into());
                                telemetry::SystemManagerTelemetryGlobal::record_gpu_error(
                                    cx,
                                    key.attempt,
                                    err,
                                );
                                cx.default_global::<polling::SystemPollGlobal>()
                                    .record_failure(key.attempt, key.target);
                            }
                            cx.notify();
                        });
                    }
                }
                if show_feedback && !pending {
                    cx.background_executor().timer(
                        std::time::Duration::from_millis(450).saturating_sub(started.elapsed()),
                    ).await;
                    let _ = this.update(cx, |shell, cx| {
                        if cx.default_global::<polling::SystemPollGlobal>().is_primary_current(gen, &key)
                            && shell.system_attempt(cx) == Some(key.attempt)
                        {
                            shell.side_panel_state.system.list_refreshing = false;
                            cx.notify();
                        }
                    });
                }
            }
            let _ = this.update(cx, |shell, cx| {
                if key.target.panel_tab().has_list_refresh()
                    && cx.default_global::<polling::SystemPollGlobal>().is_primary_current(gen, &key)
                {
                    shell.side_panel_state.system.list_refreshing = false;
                    cx.notify();
                }
            });
            #[cfg(all(test, feature = "ui-tests"))]
            if let Some(p) = probe {
                let _ = p.exited.send(gen);
            }
        })
        .detach();
    }

    pub(super) fn spawn_docker_stats_poll_loop(
        &mut self,
        stats_gen: u64,
        key: (
            uuid::Uuid,
            crate::chrome::side_panel::state::DockerRuntimeKind,
            String,
        ),
        cx: &mut Context<Self>,
    ) {
        use crate::chrome::side_panel::system_manager::polling;
        use netcatty_transport::system_manager::DefaultSystemManagerService;

        let Some(rt) = key.1.to_container_runtime() else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(transport) = self.workspace_controller.sessions.get_transport(&sid) else {
            return;
        };
        let sp_ctrl = self.sidepanel_controller.clone();
        if let Some(ref ctrl) = sp_ctrl {
            ctrl.register_terminal_session(transport.clone());
        }
        let service = sp_ctrl
            .as_ref()
            .map(|c| c.system_manager_service())
            .unwrap_or_else(|| {
                let svc = std::sync::Arc::new(DefaultSystemManagerService::new());
                svc.register_session(transport.clone());
                svc
            });
        let service = cx.default_global::<polling::SystemPollGlobal>()
            .docker_reader(key.0, key.1).unwrap_or(service);
        let runtime = TokioRuntime::handle(cx);
        let mut first = true;
        cx.spawn(async move |this, cx| loop {
            let sleep_dur = this
                .update(cx, |s, cx| {
                    let attempt_ok = !s.app_locked && s.system_attempt(cx) == Some(key.0);
                    let poll_g = cx.default_global::<polling::SystemPollGlobal>();
                    if !poll_g.is_stats_current(stats_gen, &key) || !attempt_ok {
                        return None;
                    }
                    #[cfg(test)]
                    if let Some(custom) = poll_g.test_interval_override {
                        return Some(custom);
                    }
                    let ts = s
                        .settings_runtime
                        .as_ref()
                        .map(|r| r.settings().terminal_settings.clone())
                        .unwrap_or_default();
                    Some(std::time::Duration::from_secs(
                        polling::resolve_docker_stats_interval_secs(&ts),
                    ))
                })
                .ok()
                .flatten();

            let Some(delay) = sleep_dur else {
                break;
            };
            if !first && runtime
                .spawn(async move { tokio::time::sleep(delay).await })
                .await
                .is_err()
            {
                break;
            }
            let svc = service.clone();
            let id = sid.clone();
            first = false;
            if !this.update(cx, |shell, cx| {
                !shell.app_locked && shell.system_attempt(cx) == Some(key.0)
                    && cx.default_global::<polling::SystemPollGlobal>().is_stats_current(stats_gen, &key)
            }).unwrap_or(false) {
                break;
            }
            let cid = key.2.clone();
            let Ok(out) = runtime
                .spawn(async move { svc.get_container_stats_for_runtime(&id, &[cid], rt).await })
                .await
            else {
                break;
            };
            let _ = this.update(cx, |shell, cx| {
                if !cx
                    .default_global::<polling::SystemPollGlobal>()
                    .is_stats_current(stats_gen, &key)
                    || shell.system_attempt(cx) != Some(key.0)
                {
                    return;
                }
                if out.success {
                    for st in out.data.unwrap_or_default() {
                        shell
                            .side_panel_state
                            .system
                            .container_stats
                            .insert(st.id.clone(), st.clone());
                        let short: String = st.id.chars().take(12).collect();
                        shell
                            .side_panel_state
                            .system
                            .container_stats
                            .insert(short, st);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

}
