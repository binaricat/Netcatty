use super::*;

#[std::prelude::v1::test]
fn image_action_rejects_ambiguous_or_unsafe_arguments() {
    assert_eq!(image_target_id("sha256:abab11111111ffff"), "abab11111111");
    for (repo, tag) in [
        ("-f", "v1"),
        ("lab/name", "-a"),
        ("lab;bad", "v1"),
        ("lab", "v'1"),
        ("lab", ""),
        ("lab", "two words"),
        ("bad\ninput", "tag"),
    ] {
        assert!(!valid_image_ref(repo, tag));
    }
    assert!(!valid_image_ref("test", &"a".repeat(129)));
    assert!(valid_image_ref("localhost:5000/demo/web", "dev-1_0"));
    assert!(!valid_image_action(&ContainerImageAction::Remove {
        image_id: "a;123".into(),
        force: true,
        repository: None,
        tag: None
    }));
    assert!(valid_image_action(&ContainerImageAction::Tag {
        image_id: "abc123".into(),
        repository: "team/image".into(),
        tag: Some("latest".into())
    }));
}
use netcatty_transport::system_manager::{
    ContainerRuntime, ContainerSource, ExtendedSystemCapabilities,
};

fn panel() -> SystemManagerPanelState {
    SystemManagerPanelState {
        source_attempt: Some(uuid::Uuid::new_v4()),
        active_tab: SystemManagerTab::Docker,
        container_panel_mounted: true,
        session_state: crate::chrome::side_panel::state::SystemSessionState::Connected,
        capabilities: Some(ExtendedSystemCapabilities {
            has_docker: true,
            has_podman: true,
            has_nerdctl: true,
            has_kubectl: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[std::prelude::v1::test]
fn local_preferences_survive_restart_per_host_without_persisting_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().to_owned()).unwrap();
    let mut settings = open();
    let mut a = panel();
    a.docker_runtime = DockerRuntimeKind::Podman;
    let engine = selection(&a, None);
    a.docker_runtime = DockerRuntimeKind::Kubernetes;
    a.kube_context = Some("west".into());
    a.kube_namespace = Some("orange".into());
    let kube = selection(&a, Some(&engine));
    write_preference(&mut settings, "a", &kube);
    let mut b = panel();
    b.docker_runtime = DockerRuntimeKind::Nerdctl;
    b.docker_sub_tab = DockerSubTab::Images;
    write_preference(&mut settings, "b", &selection(&b, None));
    let settings = open();
    let store = settings.local_ui::<Value>(STORAGE).unwrap();
    assert_eq!(
        store["a"],
        serde_json::json!({"source":"kubernetes","engine":"podman","context":"west","namespace":"orange"})
    );
    assert_eq!(
        store["b"],
        serde_json::json!({"source":"nerdctl","engine":"nerdctl"})
    );
    assert!(read_preference(&settings, "c").is_none());
    let mut restored = panel();
    remembered_scope(&mut restored, read_preference(&settings, "a"));
    assert_eq!(restored.docker_runtime, DockerRuntimeKind::Kubernetes);
    assert_eq!(restored.kube_namespace.as_deref(), Some("orange"));
    remembered_scope(&mut restored, read_preference(&settings, "b"));
    assert_eq!(restored.docker_runtime, DockerRuntimeKind::Nerdctl);
    assert_eq!(restored.docker_sub_tab, DockerSubTab::Containers);
    assert!(restored.kube_context.is_none() && restored.kube_namespace.is_none());
}

#[std::prelude::v1::test]
fn temporary_loss_of_kubectl_uses_remembered_engine_and_restores_the_scope() {
    let mut state = panel();
    let saved = Preference {
        runtime: ContainerRuntimePreference {
            source: Some(ContainerSource::Kubernetes),
            engine: Some(ContainerRuntime::Podman),
        },
        context: Some("west".into()),
        namespace: Some("orange".into()),
    };
    state.capabilities.as_mut().unwrap().has_kubectl = false;
    remembered_scope(&mut state, Some(saved.clone()));
    assert_eq!(state.docker_runtime, DockerRuntimeKind::Podman);
    state.capabilities.as_mut().unwrap().has_kubectl = true;
    remembered_scope(&mut state, Some(saved));
    assert_eq!(state.docker_runtime, DockerRuntimeKind::Kubernetes);
    assert_eq!(state.kube_context.as_deref(), Some("west"));
    assert_eq!(state.kube_namespace.as_deref(), Some("orange"));
}

#[std::prelude::v1::test]
fn warm_records_are_bounded_and_pruned_when_rows_disappear() {
    let mut state = panel();
    let items = (0..33)
        .map(|n| RichDockerContainerInfo {
            id: format!("{n:012}"),
            name: format!("row-{n}"),
            image: "test".into(),
            status: "Up".into(),
            state: "running".into(),
            ports: String::new(),
            created_at: String::new(),
        })
        .collect();
    assert!(List::Containers(RuntimeOpOutput::ok(items)).apply(&mut state));
    let candidates = Inspect::candidates(&state);
    assert_eq!(candidates.len(), 24);
    for item in &candidates {
        item.record(&mut state).unwrap().updated_at = Some(Instant::now());
    }
    state.expanded_container_id = Some(state.docker_containers[1].id.clone());
    assert!(List::Containers(RuntimeOpOutput::err("offline")).apply(&mut state));
    assert!(state.docker_containers.is_empty() && state.container_inspect.is_empty());
    assert!(state.expanded_container_id.is_none());
    assert!(candidates[0].record(&mut state).is_none());
}

#[std::prelude::v1::test]
fn same_table_refresh_keeps_inspects_but_reentry_invalidates_them() {
    let mut state = panel();
    let mut poll = SystemPollGlobal::default();
    let first = state.container_scope().unwrap();
    let list = poll.activate_primary(first.clone());
    let inspect = poll.inspect_generation;
    poll.force_restart_primary(first.clone());
    assert!(!poll.is_primary_current(list, &first));
    assert_eq!(poll.inspect_generation, inspect);
    state.docker_sub_tab = DockerSubTab::Images;
    poll.activate_primary(state.container_scope().unwrap());
    poll.activate_primary(first.clone());
    assert_ne!(poll.inspect_generation, inspect);
    let inspect = poll.inspect_generation;
    poll.cancel_primary();
    poll.activate_primary(first);
    assert_ne!(poll.inspect_generation, inspect);
}

#[std::prelude::v1::test]
fn confirmations_recheck_container_identity_image_alias_and_pod_namespace() {
    use crate::chrome::side_panel::state::{
        DockerContainerRow, DockerImageRow, KubePodRow, SystemDockerContainerOp,
    };
    let mut state = panel();
    state.docker_containers.push(DockerContainerRow {
        id: "old".into(), name: "web".into(), image: "example".into(),
        status: "Up".into(), state: "running".into(), ports: String::new(),
        running: true, paused: false,
    });
    let stop = SystemConfirmAction::DockerContainer {
        container_id: "old".into(), container_name: "web".into(),
        action: SystemDockerContainerOp::Stop,
    };
    assert_eq!(state.confirm_target_valid(&stop), Some(true));
    state.docker_containers[0].id = "replacement".into();
    assert_eq!(state.confirm_target_valid(&stop), Some(false));

    state.docker_sub_tab = DockerSubTab::Images;
    state.docker_images.push(DockerImageRow {
        id: "shared".into(), repository: "web".into(), tag: "stable".into(),
        size: String::new(), created: String::new(),
    });
    let remove = SystemConfirmAction::DockerRemoveImage {
        image_id: "shared".into(), repository: "web".into(), tag: "stable".into(),
        label: "web:stable".into(),
    };
    assert_eq!(state.confirm_target_valid(&remove), Some(true));
    state.docker_images[0].tag = "latest".into();
    assert_eq!(state.confirm_target_valid(&remove), Some(false));

    state.docker_runtime = DockerRuntimeKind::Kubernetes;
    state.kube_context = Some("west".into());
    state.kube_namespace = Some("orange".into());
    state.kube_pods.push(KubePodRow {
        namespace: "orange".into(), name: "web".into(), ready: "1/1".into(),
        status: "Running".into(), restarts: 0, age: "1h".into(), node: "node".into(),
        containers: vec!["web".into()], shell_containers: vec![],
    });
    let delete = SystemConfirmAction::KubeDeletePod { pod_name: "web".into() };
    assert_eq!(state.confirm_target_valid(&delete), Some(true));
    state.kube_namespace = Some("green".into());
    assert_eq!(state.confirm_target_valid(&delete), Some(false));
}

#[std::prelude::v1::test]
fn delayed_results_cannot_cross_scope_source_table_or_connection() {
    let mut state = panel();
    let mut poll = SystemPollGlobal::default();
    let first = state.container_scope().unwrap();
    let generation = poll.activate_primary(first.clone());
    state.docker_sub_tab = DockerSubTab::Images;
    let images = state.container_scope().unwrap();
    assert_ne!(first, images);
    state.docker_runtime = DockerRuntimeKind::Kubernetes;
    state.kube_context = Some("west".into());
    state.kube_namespace = Some("orange".into());
    let orange = state.container_scope().unwrap();
    poll.activate_primary(orange.clone());
    assert!(!poll.is_primary_current(generation, &first));
    let reload = poll.kube_reload.clone().unwrap();
    state.kube_namespace = Some("green".into());
    assert_ne!(state.container_scope().unwrap(), orange);
    poll.activate_primary(state.container_scope().unwrap());
    assert!(reload.is_cancelled());
    state.kube_namespace = Some("orange".into());
    state.source_attempt = Some(uuid::Uuid::new_v4());
    assert_ne!(state.container_scope().unwrap(), orange);
}
