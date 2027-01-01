use super::*;
use crate::chrome::side_panel::state::{
    ContainerInspectRecord, DockerContainerRow, DockerFilter, DockerImageRow, DockerRuntimeKind,
    DockerSubTab, ImageKey, SystemConfirmAction, SystemManagerPanelState, SystemManagerTab,
};
use crate::chrome::side_panel::system_manager::polling::{
    SystemPollGlobal, SystemPollKey, SystemPollTarget,
};
use netcatty_transport::system_manager::{
    first_container_runtime, reconcile_container_source, sources_from_capabilities,
    ContainerImageAction, ContainerRuntimePreference, RichDockerContainerInfo, RichDockerImageInfo,
    RuntimeOpOutput,
};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

const STORAGE: &str = "netcatty_container_runtime_v1";

pub(super) fn image_target_id(id: &str) -> String {
    id.strip_prefix("sha256:")
        .unwrap_or(id)
        .chars()
        .take(12)
        .collect()
}

fn valid_image_ref(repo: &str, tag: &str) -> bool {
    !repo.is_empty()
        && !tag.is_empty()
        && repo.len() + tag.len() < 256
        && tag.len() <= 128
        && !repo.starts_with('-')
        && !tag.starts_with(['.', '-'])
        && repo
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"./_:-[]".contains(&c))
        && tag
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn valid_image_action(action: &ContainerImageAction) -> bool {
    let valid_id = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric());
    match action {
        ContainerImageAction::Prune { .. } => true,
        ContainerImageAction::Remove {
            repository: Some(repo),
            tag: Some(tag),
            force: false,
            ..
        } => valid_image_ref(repo, tag),
        ContainerImageAction::Remove {
            image_id,
            repository: None,
            tag: None,
            force: true,
        } => valid_id(image_id),
        ContainerImageAction::Tag {
            image_id,
            repository,
            tag: Some(tag),
        } => valid_id(image_id) && valid_image_ref(repository, tag),
        _ => false,
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Preference {
    #[serde(flatten)]
    runtime: ContainerRuntimePreference,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<String>,
}

fn read_preference(settings: &SettingsRuntime, host: &str) -> Option<Preference> {
    let mut all = settings.local_ui::<Map<String, Value>>(STORAGE)?;
    let entry: Preference = serde_json::from_value(all.remove(host)?).ok()?;
    entry.runtime.source?;
    Some(entry)
}

fn write_preference(settings: &mut SettingsRuntime, host: &str, entry: &Preference) {
    if host.is_empty() {
        return;
    }
    let Ok(value) = serde_json::to_value(entry) else {
        return;
    };
    if settings
        .update_local_ui(STORAGE, |all: &mut Map<String, Value>| {
            all.insert(host.to_owned(), value);
        })
        .is_err()
    {
        eprintln!("Could not save local container preferences");
    }
}

fn remembered_scope(state: &mut SystemManagerPanelState, saved: Option<Preference>) {
    let available = sources_from_capabilities(state.capabilities.as_ref());
    let selected = reconcile_container_source(&available, None, saved.as_ref().map(|s| &s.runtime));
    state.detected_container_sources = available
        .into_iter()
        .map(DockerRuntimeKind::from_container_source)
        .collect();
    if let Some(source) = selected {
        state.docker_runtime = DockerRuntimeKind::from_container_source(source);
    }
    state.kube_context = saved.as_ref().and_then(|p| p.context.clone());
    state.kube_namespace = saved.and_then(|p| p.namespace);
}

fn selection(state: &SystemManagerPanelState, previous: Option<&Preference>) -> Preference {
    let source = state.docker_runtime.to_container_source();
    let engine = source
        .as_runtime()
        .or_else(|| previous.and_then(|p| p.runtime.engine))
        .or_else(|| {
            first_container_runtime(&sources_from_capabilities(state.capabilities.as_ref()))
        });
    Preference {
        runtime: ContainerRuntimePreference {
            source: Some(source),
            engine,
        },
        context: state.kube_context.clone(),
        namespace: state.kube_namespace.clone(),
    }
}

impl NetcattyShell {
    pub(super) fn run_image_action(
        &mut self,
        action: ContainerImageAction,
        cx: &mut Context<Self>,
    ) {
        let state = &self.side_panel_state.system;
        let Some(scope) = state
            .container_scope()
            .filter(|s| s.target == SystemPollTarget::DockerImages)
        else {
            return;
        };
        if state.image_request.is_some() || self.system_attempt(cx) != Some(scope.attempt) {
            return;
        }
        let Some(runtime) = state.docker_runtime.to_container_runtime() else {
            return;
        };
        let Some(ctrl) = self.sidepanel_controller.clone() else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let m = crate::chrome::i18n::Messages::current(cx);
        if !valid_image_action(&action) {
            toast_error(
                m.text("systemManager.errors.actionFailed").to_string(),
                Some(m.text("common.error").to_string()),
            );
            return;
        }
        let state = &mut self.side_panel_state.system;
        let removed = match state.confirm_action.take() {
            Some(SystemConfirmAction::DockerRemoveImage {
                image_id,
                repository,
                tag,
                ..
            }) => Some((image_id, repository, tag)),
            _ => None,
        };
        state.image_tag_target = None;
        let request = uuid::Uuid::new_v4();
        state.image_request = Some(request);
        cx.notify();
        let job = TokioRuntime::handle(cx)
            .spawn(async move { ctrl.image_action(&sid, action, runtime).await });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |shell, cx| {
                if shell.system_attempt(cx) != Some(scope.attempt) {
                    return;
                }
                let state = &mut shell.side_panel_state.system;
                if state.image_request != Some(request) {
                    return;
                }
                state.image_request = None;
                cx.notify();
                if result.as_ref().is_ok_and(|r| r.success) {
                    if let Some(key) = removed {
                        state.image_inspect.remove(&key);
                        if state.selected_image.as_ref() == Some(&key) {
                            state.selected_image = None;
                        }
                    }
                    if state.container_scope().as_ref() == Some(&scope) {
                        shell.force_refresh_active_system_tab(cx);
                    }
                } else if state.container_scope().as_ref() == Some(&scope) {
                    let m = crate::chrome::i18n::Messages::current(cx);
                    let error = result
                        .ok()
                        .and_then(|r| r.error.or(r.error_code))
                        .unwrap_or_else(|| m.text("systemManager.errors.actionFailed").to_string());
                    toast_error(error, Some(m.text("common.error").to_string()));
                }
            });
        })
        .detach();
    }

    pub(super) fn container_action_allowed(
        &self,
        action: &SidePanelAction,
        scope: Option<&SystemPollKey>,
        cx: &App,
    ) -> bool {
        use SidePanelAction::*;
        let state = &self.side_panel_state.system;
        let valid = match action {
            SystemDockerAuthorize(..) => !state.list_refreshing && match state.docker_sub_tab {
                DockerSubTab::Containers => state.docker_sudo_required,
                DockerSubTab::Images => state.images_sudo_required,
            },
            SystemSetDockerRuntime(_)
            | SystemSetDockerSubTab(_)
            | SystemSetDockerFilter(_)
            | SystemSelectKubeContext(_)
            | SystemSelectKubeNamespace(_) => true,
            SystemToggleExpandContainer(id)
            | SystemToggleDockerContainer(id)
            | SystemRestartDockerContainer(id)
            | SystemOpenContainerShell(id)
            | SystemOpenContainerLogs(id)
            | SystemDockerAction {
                container_id: id, ..
            } => {
                state.docker_runtime.to_container_runtime().is_some()
                    && state.docker_containers.iter().any(|c| &c.id == id)
            }
            SystemRemoveDockerImage(id) => state.docker_images.iter().any(|i| &i.id == id),
            SystemTagImage(key)
            | SystemSelectImage(key)
            | SystemTagSubmit(key)
            | SystemImageRaw(key) => {
                state.docker_sub_tab == DockerSubTab::Images
                    && state.docker_runtime.to_container_runtime().is_some()
                    && state.has_image(key)
                    && (!matches!(action, SystemTagSubmit(_))
                        || state.image_tag_target.as_ref() == Some(key))
                    && (!matches!(action, SystemImageRaw(_))
                        || state.selected_image.as_ref() == Some(key))
            }
            SystemTagCancel => state.image_tag_target.is_some(),
            SystemKubePodCommand { pod_name, .. }
            | SystemRestartKubePod(pod_name)
            | SystemDeleteKubePod(pod_name) => state.has_pod(pod_name),
            SystemRequestConfirm(confirm) => match state.confirm_target_valid(confirm) {
                Some(valid) => valid,
                None => return true,
            },
            SystemConfirmSubmit => {
                if scope.is_some() && state.confirm_action.is_none() {
                    return false;
                }
                match state
                    .confirm_action
                    .as_ref()
                    .and_then(|c| state.confirm_target_valid(c))
                {
                    Some(valid) => valid,
                    None => return scope.is_none(),
                }
            }
            _ => return true,
        };
        valid
            && scope.is_some_and(|key| {
                self.system_attempt(cx) == Some(key.attempt)
                    && state.container_scope().as_ref() == Some(key)
            })
    }

    fn container_host_key(&self, cx: &App) -> Option<String> {
        let id = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)?;
        let session = self.workspace_controller.sessions.get_session(&id)?;
        let host = session.read(cx).host_id.as_ref().filter(|s| !s.is_empty());
        Some(host.cloned().unwrap_or(id))
    }

    pub(super) fn remember_container_selection(&mut self, explicit: bool, cx: &App) {
        let state = &self.side_panel_state.system;
        if state.source_attempt.is_none()
            || state.source_attempt != self.system_attempt(cx)
            || !state
                .detected_container_sources
                .contains(&state.docker_runtime)
        {
            return;
        }
        let Some(host) = self.container_host_key(cx) else {
            return;
        };
        let Some(settings) = self.settings_runtime.as_mut() else {
            return;
        };
        let fresh = SettingsRuntime::open_in_dir(settings.root_dir().to_owned()).ok();
        let previous = read_preference(fresh.as_ref().unwrap_or(settings), &host);
        if !explicit
            && netcatty_transport::system_manager::is_automatic_runtime_fallback(
                previous.as_ref().map(|p| &p.runtime),
                state.docker_runtime.to_container_source(),
                &sources_from_capabilities(state.capabilities.as_ref()),
            )
        {
            return;
        }
        let next = selection(state, previous.as_ref());
        if previous.as_ref() != Some(&next) {
            write_preference(settings, &host, &next);
        }
    }

    pub(super) fn sync_container_panel(&mut self, visible: bool, cx: &mut App) {
        let state = &self.side_panel_state.system;
        let mounted = visible
            && state.active_tab == SystemManagerTab::Docker
            && state.source_attempt.is_some()
            && state.capabilities.is_some();
        if state.container_panel_mounted == mounted {
            return;
        }
        let saved = if mounted {
            self.container_host_key(cx).and_then(|host| {
                let settings = self.settings_runtime.as_ref()?;
                let fresh = SettingsRuntime::open_in_dir(settings.root_dir().to_owned()).ok();
                read_preference(fresh.as_ref().unwrap_or(settings), &host)
            })
        } else {
            None
        };
        let state = &mut self.side_panel_state.system;
        state.container_panel_mounted = mounted;
        state.clear_container_data();
        state.docker_sub_tab = DockerSubTab::Containers;
        state.docker_filter = DockerFilter::All;
        state.kube_contexts.clear();
        state.kube_namespaces.clear();
        crate::ui_bridge::UiInputRegistry::remove_prefix(
            self.input_owner,
            "sp.system.container.",
            cx,
        );
        if mounted {
            remembered_scope(state, saved);
        }
    }
}

impl SystemManagerPanelState {
    fn has_image(&self, key: &ImageKey) -> bool {
        self.docker_images
            .iter()
            .any(|i| i.id == key.0 && i.repository == key.1 && i.tag == key.2)
    }

    pub(super) fn container_scope(&self) -> Option<SystemPollKey> {
        if !self.container_panel_mounted {
            return None;
        }
        crate::chrome::side_panel::system_manager::polling::resolve_poll_target(
            true,
            false,
            self.source_attempt,
            self,
        )
    }

    fn has_pod(&self, name: &str) -> bool {
        self.docker_runtime == DockerRuntimeKind::Kubernetes
            && self.kube_scope_error.is_none()
            && self.kube_context.is_some()
            && self
                .kube_pods
                .iter()
                .any(|pod| pod.name == name && self.kube_namespace.as_ref() == Some(&pod.namespace))
    }

    fn confirm_target_valid(&self, confirm: &SystemConfirmAction) -> Option<bool> {
        Some(match confirm {
            SystemConfirmAction::DockerContainer {
                container_id,
                container_name,
                ..
            } => self
                .docker_containers
                .iter()
                .any(|row| row.id == *container_id && row.name == *container_name),
            SystemConfirmAction::DockerRemoveImage {
                image_id,
                repository,
                tag,
                ..
            } => self
                .docker_images
                .iter()
                .any(|row| row.id == *image_id && row.repository == *repository && row.tag == *tag),
            SystemConfirmAction::DockerPruneImages { .. } => {
                self.docker_runtime.to_container_runtime().is_some()
                    && self.docker_sub_tab == DockerSubTab::Images
            }
            SystemConfirmAction::KubeDeletePod { pod_name } => self.has_pod(pod_name),
            _ => return None,
        })
    }

    pub(crate) fn clear_container_data(&mut self) {
        self.docker_containers.clear();
        self.docker_images.clear();
        self.container_inspect.clear();
        self.image_inspect.clear();
        self.selected_image = None;
        self.image_raw = false;
        self.image_tag_target = None;
        self.image_request = None;
        self.container_stats.clear();
        self.kube_pods.clear();
        self.kube_container_picker = None;
        self.kube_scope_error = None;
        self.expanded_container_id = None;
        self.pending_container_action = None;
        self.docker_error = None;
        self.docker_sudo_required = false;
        self.images_sudo_required = false;
        self.images_error = None;
        self.kube_error = None;
        if matches!(
            self.confirm_action,
            Some(
                SystemConfirmAction::DockerContainer { .. }
                    | SystemConfirmAction::DockerRemoveImage { .. }
                    | SystemConfirmAction::DockerPruneImages { .. }
                    | SystemConfirmAction::KubeDeletePod { .. }
            )
        ) {
            self.confirm_action = None;
            self.confirm_busy = false;
        }
    }
}

pub(super) enum List {
    Containers(RuntimeOpOutput<Vec<RichDockerContainerInfo>>),
    Images(RuntimeOpOutput<Vec<RichDockerImageInfo>>),
}

impl List {
    pub(super) fn pending(&self) -> bool {
        match self {
            Self::Containers(result) => result.pending,
            Self::Images(result) => result.pending,
        }
    }

    pub(super) fn success(&self) -> bool {
        match self {
            Self::Containers(result) => result.success,
            Self::Images(result) => result.success,
        }
    }

    pub(super) fn apply(self, state: &mut SystemManagerPanelState) -> bool {
        match self {
            Self::Containers(result) => {
                state.docker_sudo_required = result.error_code.as_deref() == Some("dockerSudoRequired");
                state.docker_error = result.error.or(result.error_code);
                let rows: Vec<_> = result
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| {
                        let flags =
                            crate::chrome::side_panel::system_manager::domain::get_container_flags(
                                &row.state,
                                &row.status,
                            );
                        DockerContainerRow {
                            id: row.id,
                            name: row.name,
                            image: row.image,
                            status: row.status,
                            state: row.state,
                            ports: row.ports,
                            running: flags.is_running,
                            paused: flags.is_paused,
                        }
                    })
                    .collect();
                if rows == state.docker_containers {
                    return false;
                }
                let ids: std::collections::HashSet<_> = rows.iter().map(|row| &row.id).collect();
                state.container_inspect.retain(|id, _| ids.contains(id));
                if state
                    .expanded_container_id
                    .as_ref()
                    .is_some_and(|id| !ids.contains(id))
                {
                    state.expanded_container_id = None;
                    state.container_stats.clear();
                }
                state.docker_containers = rows;
            }
            Self::Images(result) => {
                state.images_sudo_required = result.error_code.as_deref() == Some("dockerSudoRequired");
                state.images_error = result.error.or(result.error_code);
                let rows: Vec<_> = result
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| DockerImageRow {
                        id: row.id,
                        repository: row.repository,
                        tag: row.tag,
                        size: row.size,
                        created: row.created_at,
                    })
                    .collect();
                if rows == state.docker_images {
                    return false;
                }
                state.image_inspect.retain(|(id, repo, tag), _| {
                    rows.iter()
                        .any(|r| &r.id == id && &r.repository == repo && &r.tag == tag)
                });
                state.docker_images = rows;
                if state
                    .selected_image
                    .as_ref()
                    .is_some_and(|key| !state.has_image(key))
                {
                    state.selected_image = None;
                    state.image_raw = false;
                }
                if state
                    .image_tag_target
                    .as_ref()
                    .is_some_and(|key| !state.has_image(key))
                {
                    state.image_tag_target = None;
                }
                if matches!(&state.confirm_action, Some(confirm @ SystemConfirmAction::DockerRemoveImage { .. })
                    if state.confirm_target_valid(confirm) != Some(true))
                {
                    state.confirm_action = None;
                }
            }
        }
        true
    }
}

enum Inspect {
    Container(String),
    Image(ImageKey),
}

impl Inspect {
    fn record<'a>(
        &self,
        state: &'a mut SystemManagerPanelState,
    ) -> Option<&'a mut ContainerInspectRecord> {
        match self {
            Self::Container(id) if state.docker_containers.iter().any(|c| &c.id == id) => {
                Some(state.container_inspect.entry(id.clone()).or_default())
            }
            Self::Image(key) if state.has_image(key) => {
                Some(state.image_inspect.entry(key.clone()).or_default())
            }
            _ => None,
        }
    }

    fn candidates(state: &SystemManagerPanelState) -> Vec<Self> {
        match state.docker_sub_tab {
            DockerSubTab::Containers => state
                .docker_containers
                .iter()
                .take(24)
                .map(|row| Self::Container(row.id.clone()))
                .collect(),
            DockerSubTab::Images => state
                .docker_images
                .iter()
                .take(24)
                .map(|row| Self::Image(row.key()))
                .collect(),
        }
    }
}

impl NetcattyShell {
    pub(super) fn container_poll_current(
        &self,
        generation: u64,
        key: &SystemPollKey,
        cx: &App,
    ) -> bool {
        !self.app_locked
            && self.side_panel_state.system.container_panel_mounted
            && self.system_attempt(cx) == Some(key.attempt)
            && cx
                .try_global::<SystemPollGlobal>()
                .is_some_and(|g| g.is_primary_current(generation, key))
    }

    pub(super) fn prefetch_inspects(
        &mut self,
        generation: u64,
        key: &SystemPollKey,
        cx: &mut Context<Self>,
    ) {
        let candidates = Inspect::candidates(&self.side_panel_state.system);
        self.fetch_inspects(generation, key.clone(), candidates, false, cx);
    }

    pub(super) fn load_image_details(&mut self, image: ImageKey, cx: &mut Context<Self>) {
        let Some(poll) = cx.try_global::<SystemPollGlobal>() else {
            return;
        };
        let Some(key) = poll
            .active
            .clone()
            .filter(|k| k.target == SystemPollTarget::DockerImages)
        else {
            return;
        };
        self.fetch_inspects(
            poll.inspect_generation,
            key,
            vec![Inspect::Image(image)],
            true,
            cx,
        );
    }

    pub(super) fn load_container_details(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(poll) = cx.try_global::<SystemPollGlobal>() else {
            return;
        };
        let Some(key) = poll
            .active
            .clone()
            .filter(|k| k.target == SystemPollTarget::DockerContainers)
        else {
            return;
        };
        self.fetch_inspects(
            poll.inspect_generation,
            key,
            vec![Inspect::Container(id.to_owned())],
            true,
            cx,
        );
    }

    fn fetch_inspects(
        &mut self,
        generation: u64,
        key: SystemPollKey,
        candidates: Vec<Inspect>,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(ctrl) = self.sidepanel_controller.clone() else {
            return;
        };
        let Some(sid) = self
            .workspace_controller
            .focused_session_id(&self.active_tab_id, cx)
        else {
            return;
        };
        let Some(rt) = self
            .side_panel_state
            .system
            .docker_runtime
            .to_container_runtime()
        else {
            return;
        };
        let ctrl = cx.default_global::<SystemPollGlobal>()
            .docker_reader(key.attempt, self.side_panel_state.system.docker_runtime)
            .unwrap_or_else(|| ctrl.system_manager_service());
        let runtime = TokioRuntime::handle(cx);
        let current = move |shell: &NetcattyShell, key: &SystemPollKey, cx: &App| {
            cx.try_global::<SystemPollGlobal>().is_some_and(|poll| {
                poll.inspect_generation == generation
                    && shell.container_poll_current(poll.generation, key, cx)
            })
        };
        cx.spawn(async move |this, cx| {
            for item in candidates {
                let request = uuid::Uuid::new_v4();
                if !force {
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
                let ready = this.update(cx, |shell, cx| {
                    if !current(shell, &key, cx) {
                        return None;
                    }
                    let Some(record) = item.record(&mut shell.side_panel_state.system) else {
                        return Some(false);
                    };
                    if !force
                        && (record.request.is_some()
                            || record
                                .updated_at
                                .is_some_and(|t| t.elapsed() < Duration::from_secs(20)))
                    {
                        return Some(false);
                    }
                    record.request = Some(request);
                    if force {
                        record.loading = true;
                        cx.notify();
                    }
                    Some(true)
                });
                match ready {
                    Ok(Some(true)) => {}
                    Ok(Some(false)) => continue,
                    _ => break,
                }
                let image = matches!(item, Inspect::Image(_));
                let short: String = match &item {
                    Inspect::Container(id) => id.chars().take(12).collect(),
                    Inspect::Image((id, _, _)) => image_target_id(id),
                };
                let controller = ctrl.clone();
                let session = sid.clone();
                let Ok(out) = runtime
                    .spawn(async move {
                        if image {
                            controller.inspect_image_summary(&session, &short, rt).await
                        } else {
                            controller
                                .inspect_container_summary(&session, &short, rt)
                                .await
                        }
                    })
                    .await
                else {
                    break;
                };
                let _ = this.update(cx, |shell, cx| {
                    if !current(shell, &key, cx) {
                        return;
                    }
                    let state = &mut shell.side_panel_state.system;
                    let selected = match &item {
                        Inspect::Container(id) => state.expanded_container_id.as_ref() == Some(id),
                        Inspect::Image(key) => state.selected_image.as_ref() == Some(key),
                    };
                    let Some(record) = item.record(state) else {
                        return;
                    };
                    if record.request != Some(request) {
                        return;
                    }
                    record.request = None;
                    record.loading = false;
                    record.error = out.error.or(out.error_code);
                    if out.success {
                        record.summary_json =
                            out.data.and_then(|v| serde_json::to_string_pretty(&v).ok());
                        record.updated_at = Some(Instant::now());
                    }
                    if selected {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "system_containers_tests.rs"]
mod tests;
