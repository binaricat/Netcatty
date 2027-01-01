//! Generalized System Manager auto-polling specs, Electron intervals, error backoff, and cancellation.
//!
//! 1:1 port of official:
//! - `application/state/useSystemManager.ts` (`usePolling` lifecycle, backoff, resetKey)
//! - `application/state/useServerStats.ts` (`serverStatsRefreshInterval`, pause without dropping cache)
//! - `components/systemManager/SystemManagerSidePanel.tsx` (per-tab interval routing & capability probe)
//! - `components/systemManager/DockerContainersPanel.tsx` (separate list & stats intervals)

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::Global;
use netcatty_domain::models::TerminalSettings;

use super::super::state::{
    DockerRuntimeKind, DockerSubTab, SystemManagerPanelState, SystemManagerTab, SystemSessionState,
};
use super::domain;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemPollTarget {
    Overview,
    Processes,
    Ports,
    Services,
    Tmux,
    DockerCapabilitiesProbe,
    DockerContainers,
    DockerImages,
    KubernetesPods,
    Gpu,
}

impl SystemPollTarget {
    pub const fn panel_tab(self) -> SystemManagerTab {
        match self {
            Self::Overview => SystemManagerTab::Overview,
            Self::Processes => SystemManagerTab::Processes,
            Self::Ports => SystemManagerTab::Ports,
            Self::Services => SystemManagerTab::Services,
            Self::Tmux => SystemManagerTab::Tmux,
            Self::DockerCapabilitiesProbe
            | Self::DockerContainers
            | Self::DockerImages
            | Self::KubernetesPods => SystemManagerTab::Docker,
            Self::Gpu => SystemManagerTab::Gpu,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SystemPollKey {
    pub attempt: uuid::Uuid,
    pub target: SystemPollTarget,
    pub scope: String,
}

fn extra_positive_u32(settings: &TerminalSettings, key: &str) -> Option<u32> {
    settings
        .extras
        .get(key)
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
}

/// Resolve Electron's per-tab refresh interval in seconds (`SystemManagerSidePanel.tsx:542-658`).
pub fn resolve_poll_interval_secs(target: SystemPollTarget, settings: &TerminalSettings) -> u64 {
    let process_sec = extra_positive_u32(settings, "systemManagerProcessRefreshInterval").unwrap_or(3);
    let tmux_sec = extra_positive_u32(settings, "systemManagerTmuxRefreshInterval").unwrap_or(3);
    let docker_list_sec =
        extra_positive_u32(settings, "systemManagerDockerListRefreshInterval").unwrap_or(5);

    let secs = match target {
        SystemPollTarget::Overview => settings.server_stats_refresh_interval.clamp(5, 300),
        SystemPollTarget::Processes | SystemPollTarget::Ports | SystemPollTarget::Gpu => {
            process_sec.max(2)
        }
        SystemPollTarget::Services => process_sec.max(3),
        SystemPollTarget::Tmux => tmux_sec.max(2),
        SystemPollTarget::DockerCapabilitiesProbe => process_sec.max(2),
        SystemPollTarget::DockerContainers
        | SystemPollTarget::DockerImages
        | SystemPollTarget::KubernetesPods => docker_list_sec.max(3),
    };
    u64::from(secs)
}

pub fn resolve_docker_stats_interval_secs(settings: &TerminalSettings) -> u64 {
    let secs =
        extra_positive_u32(settings, "systemManagerDockerStatsRefreshInterval").unwrap_or(3);
    u64::from(secs.max(2))
}

/// Exponential-style 4x backoff after 3 consecutive failures (`useSystemManager.ts:165-168`).
pub fn poll_delay_with_backoff(interval_secs: u64, consecutive_failures: u32) -> Duration {
    if consecutive_failures >= 3 {
        Duration::from_secs(interval_secs.saturating_mul(4))
    } else {
        Duration::from_secs(interval_secs)
    }
}

fn host_hint_from_state(state: &SystemManagerPanelState) -> Option<domain::SystemHostHint> {
    (state.host_device_type.is_some() || state.host_distro.is_some() || state.host_os.is_some())
        .then(|| domain::SystemHostHint {
            device_type: state.host_device_type.clone(),
            distro: state.host_distro.clone(),
            os: state.host_os.clone(),
        })
}

/// Determine which single active tab poll target should run right now (`None` when paused/hidden/disconnected).
pub fn resolve_poll_target(
    visible: bool,
    paused: bool,
    attempt: Option<uuid::Uuid>,
    state: &SystemManagerPanelState,
) -> Option<SystemPollKey> {
    if !visible || paused || state.session_state != SystemSessionState::Connected {
        return None;
    }
    let attempt = attempt?;
    let hint = host_hint_from_state(state);
    let caps = state.capabilities.as_ref();

    let (target, scope) = match state.active_tab {
        SystemManagerTab::Overview => {
            let allow = if caps.is_some() {
                domain::should_collect_server_stats(hint.as_ref(), caps)
            } else {
                !domain::is_network_device_target(hint.as_ref())
            };
            if !state.local_session && !allow {
                return None;
            }
            (SystemPollTarget::Overview, String::new())
        }
        SystemManagerTab::Processes => {
            if !domain::should_show_processes_tab(hint.as_ref(), caps) {
                return None;
            }
            (SystemPollTarget::Processes, String::new())
        }
        SystemManagerTab::Ports => {
            if caps.is_some_and(|_| !domain::should_show_ports_tab(caps)) {
                return None;
            }
            (SystemPollTarget::Ports, String::new())
        }
        SystemManagerTab::Services => {
            if caps.is_some_and(|_| !domain::should_show_services_tab(caps)) {
                return None;
            }
            (SystemPollTarget::Services, String::new())
        }
        SystemManagerTab::Tmux => {
            if !domain::should_show_tmux_tab(hint.as_ref(), caps)
                || caps.is_some_and(|c| !c.has_tmux)
            {
                return None;
            }
            (SystemPollTarget::Tmux, String::new())
        }
        SystemManagerTab::Docker => {
            if !domain::has_container_source(caps) {
                if !domain::should_show_docker_tab(hint.as_ref(), caps) {
                    return None;
                }
                (SystemPollTarget::DockerCapabilitiesProbe, String::new())
            } else if state.docker_runtime == DockerRuntimeKind::Kubernetes {
                (SystemPollTarget::KubernetesPods, kube_scope(state))
            } else {
                let target = match state.docker_sub_tab {
                    DockerSubTab::Containers => SystemPollTarget::DockerContainers,
                    DockerSubTab::Images => SystemPollTarget::DockerImages,
                };
                (target, state.docker_runtime.label().to_string())
            }
        }
        SystemManagerTab::Gpu => {
            if caps.is_some_and(|_| !domain::should_show_gpu_tab(caps)) {
                return None;
            }
            (SystemPollTarget::Gpu, String::new())
        }
    };

    Some(SystemPollKey {
        attempt,
        target,
        scope,
    })
}

pub fn kube_scope(state: &SystemManagerPanelState) -> String {
    format!(
        "{}:{}",
        state.kube_context.as_deref().unwrap_or(""),
        state.kube_namespace.as_deref().unwrap_or("")
    )
}

/// Resolve secondary Docker container stats polling target when a running/paused container row is expanded.
pub fn resolve_docker_stats_target(
    visible: bool,
    paused: bool,
    attempt: Option<uuid::Uuid>,
    state: &SystemManagerPanelState,
) -> Option<(uuid::Uuid, DockerRuntimeKind, String)> {
    if !visible || paused || state.session_state != SystemSessionState::Connected {
        return None;
    }
    let attempt = attempt?;
    if state.active_tab != SystemManagerTab::Docker
        || !domain::has_container_source(state.capabilities.as_ref())
        || state.docker_runtime == DockerRuntimeKind::Kubernetes
        || state.docker_sub_tab != DockerSubTab::Containers
    {
        return None;
    }
    let expanded_id = state.expanded_container_id.as_deref()?;
    let container = state
        .docker_containers
        .iter()
        .find(|c| c.id == expanded_id)?;
    let flags = domain::get_container_flags(&container.state, &container.status);
    if !(flags.is_running || flags.is_paused) {
        return None;
    }
    Some((attempt, state.docker_runtime, container.id.clone()))
}

#[derive(Default)]
pub struct SystemPollGlobal {
    // A dedicated read service pins the transport. Never lend Docker credentials to
    // systemctl, mutations, or a later connection reusing the same terminal ID.
    pub docker_reads: Option<(uuid::Uuid, std::sync::Arc<netcatty_transport::system_manager::DefaultSystemManagerService>)>,
    pub generation: u64,
    pub inspect_generation: u64,
    pub overview_prime: tokio_util::sync::CancellationToken,
    pub kube_reload: Option<tokio_util::sync::CancellationToken>,
    pub active: Option<SystemPollKey>,
    pub stats_generation: u64,
    pub active_stats: Option<(uuid::Uuid, DockerRuntimeKind, String)>,
    pub paused: bool,
    pub failures: HashMap<(uuid::Uuid, SystemPollTarget), u32>,
    #[cfg(test)]
    pub test_interval_override: Option<Duration>,
}

impl Global for SystemPollGlobal {}

impl SystemPollGlobal {
    pub fn docker_reader(&self, attempt: uuid::Uuid, runtime: DockerRuntimeKind)
        -> Option<std::sync::Arc<netcatty_transport::system_manager::DefaultSystemManagerService>>
    {
        self.docker_reads.as_ref()
            .filter(|(id, _)| *id == attempt && runtime == DockerRuntimeKind::Docker)
            .map(|(_, service)| service.clone())
    }

    pub fn cancel_primary(&mut self) {
        self.overview_prime.cancel();
        if let Some(reload) = self.kube_reload.take() {
            reload.cancel();
        }
        if self.active.is_some() {
            self.generation = self.generation.wrapping_add(1);
            self.inspect_generation = self.inspect_generation.wrapping_add(1);
            self.active = None;
        }
    }

    pub fn cancel_stats(&mut self) {
        if self.active_stats.is_some() {
            self.stats_generation = self.stats_generation.wrapping_add(1);
            self.active_stats = None;
        }
    }

    pub fn cancel_all(&mut self) {
        self.cancel_primary();
        self.cancel_stats();
    }

    pub fn activate_primary(&mut self, key: SystemPollKey) -> u64 {
        self.overview_prime.cancel();
        if key.target == SystemPollTarget::Overview {
            self.overview_prime = tokio_util::sync::CancellationToken::new();
        }
        if let Some(reload) = self.kube_reload.take() {
            reload.cancel();
        }
        if key.target == SystemPollTarget::KubernetesPods {
            self.kube_reload = Some(tokio_util::sync::CancellationToken::new());
        }
        if self.active.as_ref() != Some(&key) {
            self.inspect_generation = self.inspect_generation.wrapping_add(1);
        }
        self.generation = self.generation.wrapping_add(1);
        self.active = Some(key);
        self.generation
    }

    pub fn force_restart_primary(&mut self, key: SystemPollKey) -> u64 {
        self.failures.remove(&(key.attempt, key.target));
        self.activate_primary(key)
    }

    pub fn activate_stats(&mut self, key: (uuid::Uuid, DockerRuntimeKind, String)) -> u64 {
        self.stats_generation = self.stats_generation.wrapping_add(1);
        self.active_stats = Some(key);
        self.stats_generation
    }

    pub fn is_primary_current(&self, gen: u64, key: &SystemPollKey) -> bool {
        !self.paused && self.generation == gen && self.active.as_ref() == Some(key)
    }

    // A full refresh replaces both lists without restarting the active poll loop.
    pub fn is_list_current(
        &self,
        gen: u64,
        key: &SystemPollKey,
        state: &SystemManagerPanelState,
        request: Option<uuid::Uuid>,
    ) -> bool {
        self.is_primary_current(gen, key)
            && state.source_attempt == Some(key.attempt)
            && state.refresh_request == request
    }

    pub fn is_stats_current(
        &self,
        gen: u64,
        key: &(uuid::Uuid, DockerRuntimeKind, String),
    ) -> bool {
        !self.paused && self.stats_generation == gen && self.active_stats.as_ref() == Some(key)
    }

    pub fn record_success(&mut self, attempt: uuid::Uuid, target: SystemPollTarget) {
        self.failures.remove(&(attempt, target));
    }

    pub fn record_failure(&mut self, attempt: uuid::Uuid, target: SystemPollTarget) -> u32 {
        let count = self.failures.entry((attempt, target)).or_insert(0);
        *count = count.saturating_add(1);
        *count
    }

    pub fn failures_for(&self, attempt: uuid::Uuid, target: SystemPollTarget) -> u32 {
        self.failures.get(&(attempt, target)).copied().unwrap_or(0)
    }

    pub fn clear_attempt(&mut self, attempt: uuid::Uuid) {
        if self.docker_reads.as_ref().is_some_and(|(id, _)| *id == attempt) {
            self.docker_reads = None;
        }
        self.failures.retain(|(a, _), _| *a != attempt);
        if self.active.as_ref().is_some_and(|k| k.attempt == attempt) {
            self.cancel_primary();
        }
        if self
            .active_stats
            .as_ref()
            .is_some_and(|(a, _, _)| *a == attempt)
        {
            self.cancel_stats();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::side_panel::state::DockerContainerRow;
    use netcatty_transport::system_manager::ExtendedSystemCapabilities;

    #[test]
    fn docker_authorization_is_scoped_to_one_connection_and_engine() {
        let mut poll = SystemPollGlobal::default();
        let attempt = uuid::Uuid::new_v4();
        poll.docker_reads = Some((attempt, Default::default()));
        assert!(poll.docker_reader(attempt, DockerRuntimeKind::Docker).is_some());
        assert!(poll.docker_reader(attempt, DockerRuntimeKind::Podman).is_none());
        assert!(poll.docker_reader(uuid::Uuid::new_v4(), DockerRuntimeKind::Docker).is_none());
        poll.clear_attempt(attempt);
        assert!(poll.docker_reader(attempt, DockerRuntimeKind::Docker).is_none());
    }

    #[test]
    fn full_refresh_supersedes_in_flight_list_polls_without_stopping_the_next_tick() {
        let attempt = uuid::Uuid::new_v4();
        let mut state = SystemManagerPanelState {
            source_attempt: Some(attempt),
            refresh_request: Some(uuid::Uuid::new_v4()),
            ..Default::default()
        };
        let mut polls = SystemPollGlobal::default();
        for target in [SystemPollTarget::Ports, SystemPollTarget::Services] {
            let key = SystemPollKey { attempt, target, scope: String::new() };
            let gen = polls.activate_primary(key.clone());
            let old = state.refresh_request;
            assert!(polls.is_list_current(gen, &key, &state, old));
            state.refresh_request = Some(uuid::Uuid::new_v4());
            assert!(!polls.is_list_current(gen, &key, &state, old));
            assert!(polls.is_list_current(gen, &key, &state, state.refresh_request));
            polls.force_restart_primary(key.clone());
            assert!(!polls.is_list_current(gen, &key, &state, state.refresh_request));
        }
    }

    #[test]
    fn changing_runtime_invalidates_the_previous_selection_and_stats_target() {
        use crate::chrome::side_panel::state::{
            ContainerInspectRecord, SidePanelAction, SidePanelState,
        };
        let mut panel = SidePanelState::new();
        panel.system.active_tab = SystemManagerTab::Docker;
        panel.system.session_state = SystemSessionState::Connected;
        panel.system.capabilities = Some(ExtendedSystemCapabilities {
            has_docker: true,
            has_podman: true,
            ..Default::default()
        });
        let id = "aaaa11111111".to_string();
        panel.system.docker_containers.push(DockerContainerRow {
            id: id.clone(), name: "api".into(), image: "alpine".into(), status: "Up".into(),
            state: "running".into(), ports: String::new(), running: true, paused: false,
        });
        panel.system.container_inspect.insert(id.clone(), ContainerInspectRecord::default());
        panel.apply(SidePanelAction::SystemToggleExpandContainer(id.clone()));
        let attempt = Some(uuid::Uuid::new_v4());
        let stats = resolve_docker_stats_target(true, false, attempt, &panel.system).unwrap();
        assert_eq!(stats.2, id);
        panel.apply(SidePanelAction::SystemSetDockerRuntime(DockerRuntimeKind::Podman));
        assert!(panel.system.docker_containers.is_empty());
        assert!(panel.system.container_inspect.is_empty());
        assert!(panel.system.expanded_container_id.is_none());
        assert!(resolve_docker_stats_target(true, false, attempt, &panel.system).is_none());
        let key = resolve_poll_target(true, false, attempt, &panel.system).unwrap();
        assert_eq!(key.scope, "Podman");
    }

    #[test]
    fn resolves_electron_intervals_and_4x_backoff_after_three_failures() {
        let mut ts = TerminalSettings::default();
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Overview, &ts), 5);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Processes, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Ports, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Services, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Tmux, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::DockerContainers, &ts), 5);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::DockerImages, &ts), 5);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::KubernetesPods, &ts), 5);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Gpu, &ts), 3);
        assert_eq!(resolve_docker_stats_interval_secs(&ts), 3);

        // Enforce floor clamps matching Electron Math.max(2|3|5, ...)
        ts.server_stats_refresh_interval = 2;
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Tmux, &ts), 3);
        ts.extras
            .insert("systemManagerProcessRefreshInterval".into(), serde_json::json!(1));
        ts.extras
            .insert("systemManagerTmuxRefreshInterval".into(), serde_json::json!(1));
        ts.extras
            .insert("systemManagerDockerListRefreshInterval".into(), serde_json::json!(1));
        ts.extras
            .insert("systemManagerDockerStatsRefreshInterval".into(), serde_json::json!(1));
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Overview, &ts), 5);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Processes, &ts), 2);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Ports, &ts), 2);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Services, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Tmux, &ts), 2);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::DockerContainers, &ts), 3);
        assert_eq!(resolve_poll_interval_secs(SystemPollTarget::Gpu, &ts), 2);
        assert_eq!(resolve_docker_stats_interval_secs(&ts), 2);

        // Backoff: 0..2 failures keep base interval; >= 3 multiplies by 4
        assert_eq!(poll_delay_with_backoff(3, 0), Duration::from_secs(3));
        assert_eq!(poll_delay_with_backoff(3, 2), Duration::from_secs(3));
        assert_eq!(poll_delay_with_backoff(3, 3), Duration::from_secs(12));
    }

    #[test]
    fn polling_target_tracks_visibility_pause_tabs_and_cancels_on_close_or_disconnect() {
        let a1 = uuid::Uuid::new_v4();
        let a2 = uuid::Uuid::new_v4();
        let mut state = SystemManagerPanelState::default();
        state.capabilities = Some(ExtendedSystemCapabilities {
            target_os: "linux".into(),
            has_tmux: true,
            has_docker: true,
            has_kubectl: true,
            has_nvidia_smi: true,
            has_ss: true,
            has_systemctl: true,
            ..Default::default()
        });

        // Hidden or paused or disconnected => None
        assert!(resolve_poll_target(false, false, Some(a1), &state).is_none());
        assert!(resolve_poll_target(true, true, Some(a1), &state).is_none());
        assert!(resolve_poll_target(true, false, None, &state).is_none());
        state.session_state = SystemSessionState::Connecting;
        assert!(resolve_poll_target(true, false, Some(a1), &state).is_none());
        state.session_state = SystemSessionState::Connected;

        // Switching active tab switches poll target cleanly
        for (tab, expected) in [
            (SystemManagerTab::Overview, SystemPollTarget::Overview),
            (SystemManagerTab::Processes, SystemPollTarget::Processes),
            (SystemManagerTab::Ports, SystemPollTarget::Ports),
            (SystemManagerTab::Services, SystemPollTarget::Services),
            (SystemManagerTab::Tmux, SystemPollTarget::Tmux),
            (SystemManagerTab::Docker, SystemPollTarget::DockerContainers),
            (SystemManagerTab::Gpu, SystemPollTarget::Gpu),
        ] {
            state.active_tab = tab;
            let resolved = resolve_poll_target(true, false, Some(a1), &state).unwrap();
            assert_eq!(resolved.target, expected);
            assert_eq!(resolved.attempt, a1);
        }

        // Docker sub-tabs, Kubernetes scope, and expanded container stats
        state.active_tab = SystemManagerTab::Docker;
        state.docker_containers.push(DockerContainerRow {
            id: "c123456789012".into(),
            name: "api".into(),
            image: "nginx".into(),
            status: "Up 2m".into(),
            state: "running".into(),
            ports: String::new(),
            running: true,
            paused: false,
        });
        state.expanded_container_id = Some("c123456789012".into());
        assert_eq!(
            resolve_docker_stats_target(true, false, Some(a1), &state),
            Some((a1, DockerRuntimeKind::Docker, "c123456789012".into()))
        );
        state.docker_sub_tab = DockerSubTab::Images;
        assert_eq!(
            resolve_poll_target(true, false, Some(a1), &state).unwrap().target,
            SystemPollTarget::DockerImages
        );
        assert!(resolve_docker_stats_target(true, false, Some(a1), &state).is_none());

        state.docker_runtime = DockerRuntimeKind::Kubernetes;
        state.kube_context = Some("prod".into());
        state.kube_namespace = Some("default".into());
        let k8s_key = resolve_poll_target(true, false, Some(a1), &state).unwrap();
        assert_eq!(k8s_key.target, SystemPollTarget::KubernetesPods);
        assert_eq!(k8s_key.scope, "prod:default");

        // Coordinator cancels old generation on session switch / close / pause
        let mut coord = SystemPollGlobal::default();
        let g1 = coord.activate_primary(k8s_key.clone());
        assert!(coord.is_primary_current(g1, &k8s_key));
        coord.record_failure(a1, SystemPollTarget::KubernetesPods);
        coord.record_failure(a1, SystemPollTarget::KubernetesPods);
        coord.record_failure(a1, SystemPollTarget::KubernetesPods);
        assert_eq!(coord.failures_for(a1, SystemPollTarget::KubernetesPods), 3);

        // Session switch clears old attempt and invalidates old generation
        coord.clear_attempt(a1);
        assert!(!coord.is_primary_current(g1, &k8s_key));
        assert_eq!(coord.failures_for(a1, SystemPollTarget::KubernetesPods), 0);

        let key2 = SystemPollKey {
            attempt: a2,
            target: SystemPollTarget::Processes,
            scope: String::new(),
        };
        let g2 = coord.activate_primary(key2.clone());
        assert!(coord.is_primary_current(g2, &key2));
        coord.cancel_all();
        assert!(!coord.is_primary_current(g2, &key2));
        let overview = SystemPollKey { target: SystemPollTarget::Overview, ..key2 };
        coord.activate_primary(overview.clone());
        let first = coord.overview_prime.clone();
        assert!(!first.is_cancelled());
        coord.cancel_all();
        coord.activate_primary(overview);
        assert!(first.is_cancelled());
        assert!(!coord.overview_prime.is_cancelled());
    }
}
