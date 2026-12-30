//! Exercise a late disk-stat reply through the real QuickJS worker. No shell
//! dispatcher is installed. All outbound requests terminate in this test.
use super::*;
use crate::plugin_host::{DefaultPluginHostService, PluginRequest};
use crate::traits::PluginHostService;
use serde_json::json;
use tokio::time::{timeout, Duration};

const STATS: &str = concat!(
    "OSFAM:linux|CPURAW:1700 925 4 0|CORES:4|",
    "MEMINFO:8388608 2097152 262144 1048576 1048576 1048576 2097152 524288 4194304|",
    "NET:eth0:75000:9600|DISKIO:105;sda:100:20|PARTITIONIO:|DISKMOUNTS:|",
    "THERMALS:cpu:48000|HOST:api-east|OS:Debian 12|KERNEL:6.1.0|UPTIME:5005|LOAD:0.40 0.35 0.30"
);
const DISKS: &str = "DISKS:/:40.0:100.0:40:fs=ext4:/dev/sda1";

#[derive(Debug, Clone, Copy)]
enum Action {
    Keep,
    Close,
    CloseOne,
    Disable,
}

fn respond(request: PluginRequest, stdout: &str) {
    request.respond(Ok(Some(
        json!({"stdout":stdout,"stderr":"","exitCode":0,"latencyMs":11,"responseLatencyMs":15}),
    )));
}

fn select_button(view: &SemanticView, id: &str) -> Option<String> {
    fn is_selector(view: &SemanticView, id: &str) -> bool {
        let n = view.node(id).unwrap();
        n.text.contains("Select Vault Hosts")
            || n.children.iter().any(|child| is_selector(view, child))
    }
    let n = view.node(id)?;
    if n.kind == "Button" && is_selector(view, id) {
        return Some(id.to_owned());
    }
    n.children
        .iter()
        .find_map(|child| select_button(view, child))
}

async fn check(action: Action) {
    let archive =
        PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap()).join("monitor.ncpkg");
    let dir = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(dir.path().join("plugins"));
    let mut requests = host.plugin_requests();
    let plugin = host.install_ncpkg(&archive).await.unwrap();
    assert_eq!(plugin.id, "com.binaricat.netcatty-monitor");
    assert_eq!(plugin.version, "0.2.6");
    host.set_enabled(&plugin.id, true).await.unwrap();
    for permission in ["storage", "vault.metadata", "vault.hostExec"] {
        let policy = host
            .permission_snapshot(&plugin.id, &plugin.version)
            .unwrap();
        host.set_permission_mode(&plugin.id, permission, "allow", &policy.policy_revision)
            .unwrap();
    }
    host.update_plugin_environment("en", true, true, Default::default());
    let page = &host.vault_page_views().unwrap()[0];
    let session = host
        .open_host_view(&plugin.id, &page.view_id, "vault:late", json!({}))
        .unwrap();
    // Keep the same plugin worker alive after the first mount closes.
    // Start before selection so the other view has no saved hosts to poll.
    let sibling = if matches!(action, Action::CloseOne) {
        let other = host
            .open_host_view(&plugin.id, &page.view_id, "vault:other", json!({}))
            .unwrap();
        let frames = other.updates();
        let button = loop {
            let HostViewUpdate::Semantic(tree) = frames.recv().await.unwrap() else {
                panic!("sibling startup failed");
            };
            if let Some(id) = tree.roots().iter().find_map(|r| select_button(&tree, r)) {
                break id;
            }
        };
        Some((other, button))
    } else {
        None
    };
    let updates = session.updates();
    let mut pressed = false;
    let mut sampled = false;
    let mut delayed = false;
    loop {
        let request = tokio::select! {
            update = updates.recv() => {
                let view = match update.unwrap() {
                    HostViewUpdate::Semantic(v) => v,
                    HostViewUpdate::Failed(reason) => panic!("{reason}"),
                };
                if pressed { continue; }
                if let Some(id) = view.roots().iter().find_map(|r| select_button(&view,r)) {
                    assert!(session.send_event(json!({"type":"click","nodeId":id,"eventId":1})));
                    pressed = true;
                }
                continue;
            }
            result = requests.recv() => result.unwrap(),
        };
        eprintln!("request {}", request.method);
        assert!(!request.ask);
        assert!(!request.cancellation.is_cancelled());
        match request.method {
            "views.setBadge" => request.respond(Ok(None)),
            "vault.selectHosts" => {
                // Use the same binding issuer and token shape as the host picker.
                let (handle, expires, token) = request
                    .bindings
                    .select(&[("api-east".into(), "fixture".into())], true)
                    .unwrap()
                    .remove(0);
                request.respond(Ok(Some(json!({
                    "cancelled":false,"hosts":[{
                        "target":{"kind":"host.selection","scope":"metadata","handle":handle,
                                  "revision":handle,"expiresAt":expires},
                        "hostBindingToken":token.unwrap(),
                        "metadata":{"hostname":"192.0.2.11","label":"api-east","protocol":"ssh",
                                    "os":"Debian","port":22}
                    }]
                }))));
            }
            "vault.execHostCommand" => {
                let token = request.args[0]["hostBindingToken"].as_str().unwrap();
                assert!(request.bindings.matches(token, "api-east", "fixture"));
                let command = request.args[0]["command"].as_str().unwrap();
                if command.contains("OSFAM:linux") {
                    assert!(pressed && !sampled);
                    sampled = true;
                    respond(request, STATS);
                } else if command.contains("DISKS:$disks") {
                    assert!(sampled && !delayed);
                    delayed = true;
                    match action {
                        Action::Keep => {
                            respond(request, DISKS);
                            continue;
                        }
                        Action::CloseOne => {
                            drop(session);
                            while let Ok(update) = updates.recv().await {
                                assert!(matches!(update, HostViewUpdate::Semantic(_)));
                            }
                            // Replies can be shared by other views. Disposing one
                            // mount blocks follow-up work, not the in-flight RPC.
                            assert!(!request.cancellation.is_cancelled());
                            let runtime = request.runtime_id;
                            respond(request, DISKS);
                            // Enqueue the sibling click *after* the late reply. Its
                            // response establishes a barrier after all reply jobs.
                            let (other, button) = sibling.unwrap();
                            assert!(other
                                .send_event(json!({"type":"click","nodeId":button,"eventId":1})));
                            loop {
                                let next = requests.recv().await.unwrap();
                                assert_eq!(next.runtime_id, runtime);
                                match next.method {
                                    "views.setBadge" => next.respond(Ok(None)),
                                    "vault.selectHosts" => {
                                        assert!(!next.cancellation.is_cancelled());
                                        next.respond(Ok(Some(
                                            json!({"cancelled":true,"hosts":[]}),
                                        )));
                                        break;
                                    }
                                    other => {
                                        panic!("late {other} reached host with sibling active")
                                    }
                                }
                            }
                            let other_updates = other.updates();
                            drop(other);
                            while let Ok(update) = other_updates.recv().await {
                                assert!(matches!(update, HostViewUpdate::Semantic(_)));
                            }
                            break;
                        }
                        Action::Close => drop(session),
                        Action::Disable => host.set_enabled(&plugin.id, false).await.unwrap(),
                    }
                    request.cancellation.cancelled().await;
                    respond(request, DISKS);
                    break;
                } else {
                    assert!(
                        matches!(action, Action::Keep) && delayed && command.contains("nvidia-smi")
                    );
                    respond(request, "");
                    drop(session);
                    break;
                }
            }
            other => panic!("unexpected request: {other}"),
        }
    }
    // Wait through worker teardown, including disposal handlers. A sleep
    // could miss delayed requests or pass before the worker actually exited.
    while let Ok(update) = updates.recv().await {
        assert!(matches!(update, HostViewUpdate::Semantic(_)));
    }
    while let Ok(request) = requests.try_recv() {
        assert_eq!(
            request.method, "views.setBadge",
            "unexpected request after {action:?}"
        );
    }
    eprintln!("monitor {action:?}: late reply checked, worker released");
}

#[tokio::test]
#[ignore = "run scripts/plugin-baseline/monitor/panels.sh --cards first"]
async fn late_disk_reply_cannot_start_a_probe_after_final_close_or_disable() {
    for action in [Action::Keep, Action::Close, Action::Disable] {
        timeout(Duration::from_secs(6), check(action))
            .await
            .unwrap_or_else(|_| panic!("timeout: {action:?}"));
    }
}

#[tokio::test]
#[ignore = "run scripts/plugin-baseline/monitor/panels.sh --cards first"]
async fn late_disk_reply_cannot_start_a_probe_when_another_view_stays_open() {
    timeout(Duration::from_secs(6), check(Action::CloseOne))
        .await
        .expect("waiting for sibling");
}

// Both views share a real worker. Only the vault picker and SSH peer are fixtures.
#[tokio::test]
#[ignore = "requires a source Monitor package with storage conflict handling"]
async fn sibling_selection_preserves_live_host_grant() {
    timeout(Duration::from_secs(15), sibling_selection(false))
        .await
        .expect("two Monitor views stalled");
}

#[tokio::test]
#[ignore = "requires a source Monitor package with a shared picker guard"]
async fn sibling_selection_while_picker_is_open() {
    timeout(Duration::from_secs(15), sibling_selection(true))
        .await
        .expect("pending picker blocked sibling");
}

async fn sibling_selection(overlap: bool) {
    let archive =
        PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap()).join("monitor.ncpkg");
    let dir = tempfile::tempdir().unwrap();
    let host = DefaultPluginHostService::new(dir.path().join("plugins"));
    let mut requests = host.plugin_requests();
    let plugin = host.install_ncpkg(&archive).await.unwrap();
    host.set_enabled(&plugin.id, true).await.unwrap();
    for permission in ["storage", "vault.metadata", "vault.hostExec"] {
        let policy = host
            .permission_snapshot(&plugin.id, &plugin.version)
            .unwrap();
        host.set_permission_mode(&plugin.id, permission, "allow", &policy.policy_revision)
            .unwrap();
    }
    host.update_plugin_environment("en", true, true, Default::default());
    let page = &host.vault_page_views().unwrap()[0];
    let open = |name| {
        host.open_host_view(&plugin.id, &page.view_id, name, json!({}))
            .unwrap()
    };
    let first = open("vault:primary");
    let second = open("vault:sibling");
    let a = first.updates();
    let b = second.updates();
    async fn picker(view: &HostViewSession) -> String {
        let frames = view.updates();
        loop {
            let HostViewUpdate::Semantic(tree) = frames.recv().await.unwrap() else {
                panic!("mount failed")
            };
            if let Some(id) = tree.roots().iter().find_map(|r| select_button(&tree, r)) {
                return id;
            }
        }
    }
    fn contains(tree: &SemanticView, id: &str, text: &str) -> bool {
        let n = tree.node(id).unwrap();
        n.text.contains(text) || n.children.iter().any(|c| contains(tree, c, text))
    }
    let (left, right) = tokio::join!(picker(&first), picker(&second));
    assert!(first.send_event(json!({"type":"click","nodeId":left,"eventId":1})));
    let data = host.plugins_root().join("data").join(&plugin.id);
    let storage = data.join("storage.json");
    let grants = data.join("host-bindings.json");
    let mut owner = None;
    let mut selected = String::new();
    let mut before = Vec::new();
    let mut resumed = false;
    let mut clicked = false;
    let mut conflict = false;
    let mut sampled = false;
    let mut approvals = 0;
    let mut runtime = None;
    loop {
        if !clicked
            && !selected.is_empty()
            && sampled
            && std::fs::read_to_string(&storage).is_ok_and(|s| s.contains(&selected))
        {
            before = std::fs::read(&grants).unwrap();
            assert!(second.send_event(json!({"type":"click","nodeId":right,"eventId":1})));
            clicked = true;
            eprintln!("second picker opened after first host saved and sampled");
        }
        if conflict && resumed {
            break;
        }
        let request = tokio::select! {
            frame = a.recv() => {
                assert!(matches!(frame.unwrap(), HostViewUpdate::Semantic(_)));
                continue;
            }
            frame = b.recv() => {
                let HostViewUpdate::Semantic(tree) = frame.unwrap() else { panic!("sibling failed") };
                if tree.roots().iter().any(|id| contains(&tree, id, "Reload saved settings")) {
                    assert!(clicked);
                    conflict = true;
                }
                continue;
            }
            next = requests.recv() => next.unwrap(),
        };
        assert_eq!(
            *runtime.get_or_insert(request.runtime_id),
            request.runtime_id
        );
        match request.method {
            "views.setBadge" => request.respond(Ok(None)),
            "vault.selectHosts" => {
                approvals += 1;
                if overlap {
                    assert_eq!(approvals, 1);
                    assert!(second.send_event(json!({"type":"click","nodeId":right,"eventId":1})));
                    clicked = true;
                    while !conflict {
                        let HostViewUpdate::Semantic(tree) = b.recv().await.unwrap() else {
                            panic!("sibling failed while the picker was open")
                        };
                        conflict = tree
                            .roots()
                            .iter()
                            .any(|id| contains(&tree, id, "Another host picker is open. Try again when it closes."));
                        if conflict {
                            assert!(tree.roots().iter().any(|id| select_button(&tree, id).is_some()),
                                "busy picker should leave the sibling workbench mounted");
                        }
                    }
                    eprintln!("sibling declined before the pending approval completed");
                }
                let reuse: Vec<_> = request.args[0]["reuseHostBindingTokens"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|v| v.as_str().unwrap())
                    .collect();
                let (handle, expires, token) = request
                    .bindings
                    .select_with_reuse(&[("api-east".into(), "fixture".into())], true, &reuse)
                    .unwrap()
                    .remove(0);
                let token = token.unwrap();
                if selected.is_empty() {
                    selected = token.clone();
                    owner = Some(request.bindings.clone());
                    if overlap {
                        before = std::fs::read(&grants).unwrap();
                    }
                }
                eprintln!(
                    "approval {approvals}, reused original token {}",
                    token == selected
                );
                request.respond(Ok(Some(json!({"cancelled":false,"hosts":[{
                    "target":{"kind":"host.selection","scope":"metadata","handle":handle,
                              "revision":handle,"expiresAt":expires},
                    "hostBindingToken":token,
                    "metadata":{"hostname":"192.0.2.11","label":"api-east","protocol":"ssh",
                                "os":"Debian","port":22}
                }]}))));
            }
            "vault.revokeHostBinding" => {
                let revoked = request
                    .bindings
                    .revoke(request.args[0].as_str().unwrap())
                    .unwrap();
                request.respond(Ok(Some(json!({"revoked":revoked}))));
            }
            "vault.execHostCommand" => {
                let cmd = request.args[0]["command"].as_str().unwrap();
                let body = if cmd.contains("OSFAM:linux") {
                    resumed = sampled && conflict;
                    if resumed {
                        assert!(
                            request.args[0]["hostBindingToken"].as_str() == Some(selected.as_str())
                        );
                        assert!(request.bindings.matches(&selected, "api-east", "fixture"));
                        eprintln!("sampling resumed with original grant after conflict");
                    }
                    sampled = true;
                    STATS
                } else if cmd.contains("DISKS:$disks") {
                    DISKS
                } else {
                    ""
                };
                respond(request, body);
            }
            other => panic!("unexpected request {other}"),
        }
    }
    assert_eq!(approvals, if overlap { 1 } else { 2 });
    let owner = owner.unwrap();
    assert!(
        owner.matches(&selected, "api-east", "fixture"),
        "stale view invalidated saved grant"
    );
    assert!(before == std::fs::read(grants).unwrap());
    assert!(std::fs::read_to_string(storage)
        .unwrap()
        .contains(&selected));
    eprintln!("both views in one runtime, persisted grant intact after conflict");
}
