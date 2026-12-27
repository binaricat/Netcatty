//! Run via live-ssh.py or live-macos.mjs. Each fixture pins
//! the original package, creates private keys and gates a local SSH endpoint.
use super::*;
use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::{ssh::pool::global_ssh_pool, types::KnownHostRecord};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

pub(in crate::shell::plugin_settings_tests) fn seed(root: &Path, fixture: &Path) {
    let port: u16 = fs::read_to_string(fixture.join("port"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(port > 1024);
    let public = fs::read_to_string(fixture.join("host.pub")).unwrap();
    assert!(public.starts_with("ssh-ed25519 "));
    let fingerprint_sha256 =
        netcatty_domain::WebCryptoCompatibleCrypto::openssh_sha256_fingerprint(
            public.split_whitespace().nth(1).unwrap(),
        )
        .unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    let mut data = vault.payload().clone();
    assert!(data.hosts.is_empty() && data.keys.is_empty());
    data.keys.push(
        serde_json::from_value(json!({
            "id":"test-key","label":"Disposable","type":"ED25519","source":"reference",
            "privateKey":"","category":"key","created":0,"filePath":fixture.join("identity")
        }))
        .unwrap(),
    );
    data.hosts.push(Host {
        id: "test-ssh".into(),
        label: "Disposable SSH".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Key),
        identity_file_id: Some("test-key".into()),
        ..Default::default()
    });
    vault.replace_payload(data).unwrap();
    vault
        .remember_ssh_host_key(&KnownHostRecord {
            hostname: "127.0.0.1".into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256,
            public_key_openssh: public.trim().into(),
        })
        .unwrap();
}

fn verify_connection(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    action: usize,
) {
    let mode = ["common.terminal", "terminal.layer.sftp"][action];
    wait_for(ui, |ui| ui.read(|cx| shell.read(cx).plugin_prompts.front()
        .is_some_and(|p| p.reviews_fixture_connection("test-ssh", mode))));
    press(ui, "plugin-approve");
    if action == 0 {
        let ready = |ui: &VisualTestContext, marker: &str| ui.read(|cx| {
            let s = shell.read(cx);
            let workspace = &s.workspace_controller;
            workspace.focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| workspace.sessions.screen_snapshot_text(&id, 80, cx))
                .is_some_and(|text| text.contains(marker))
        });
        wait_for(ui, |ui| ready(ui, "fixture-ready"));
        ui.read(|cx| {
            let s = shell.read(cx);
            let workspace = &s.workspace_controller;
            let id = workspace.focused_session_id(&s.active_tab_id, cx).unwrap();
            workspace.sessions.get_session(&id).unwrap().read(cx).sink
                .send_user_input(bytes::Bytes::from_static(b"monitor-reconnected"), false);
        });
        wait_for(ui, |ui| ready(ui, "reply-monitor-reconnected"));
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            let tab = s.active_tab_id.clone();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.close_tab(&tab, cx);
        }));
    } else {
        wait_for(ui, |ui| ui.read(|cx| {
            let s = shell.read(cx);
            s.active_tab_id == SFTP_TAB_ID && s.sftp_state.right.active_tab().is_some_and(|tab| {
                if let Some(error) = &tab.error {
                    panic!("fixture SFTP error: {error}");
                }
                tab.host_id.as_deref() == Some("test-ssh")
                    && !tab.loading
                    && s.sftp_state.raw_entries(&tab.fs_key, &tab.current_path)
                        .iter().any(|entry| entry.name == "monitor-reconnected.txt")
            })
        }));
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            let tab_id = s.sftp_state.right.active_tab().unwrap().id.clone();
            s.handle_sftp_action(SftpAction::CloseTab { side: SftpPaneSide::Right, tab_id }, cx);
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
        }));
    }
    eprintln!("verified {mode} after reconnect");
}

fn nodes(tree: &SemanticView) -> Vec<&Node> {
    let mut stack: Vec<_> = tree.roots().iter().collect();
    let mut out = Vec::new();
    while let Some(id) = stack.pop() {
        let n = tree.node(id).unwrap();
        stack.extend(n.children.iter());
        out.push(n);
    }
    out
}

// The original card replaces "Live" with a health score during warnings.
// The single-host summary always counts effective live hosts, even then.
// A cached score, chart or CPU reading alone is never proof of a live host.
fn fleet_labels(t: &SemanticView) -> Vec<&str> {
    // nodes() visits siblings in reverse order via a LIFO stack.
    nodes(t)
        .into_iter()
        .rev()
        .filter(|n| !n.text.is_empty())
        .map(|n| n.text.as_ref())
        .collect()
}

fn single_live(labels: &[&str]) -> bool {
    labels.contains(&"Disposable SSH")
        && labels
            .windows(4)
            .any(|kpi| kpi == ["Hosts", "1", "Online", "1"])
        && !labels
            .iter()
            .any(|s| matches!(*s, "Offline" | "Disconnected" | "Error" | "Stale"))
}

#[::core::prelude::v1::test]
fn monitor_live_status_uses_online_count_even_when_the_card_shows_a_score() {
    let check = |online, status| {
        single_live(&[
            "Hosts",
            "1",
            "Online",
            online,
            "Warnings",
            "1",
            "Disposable SSH",
            status,
            "CPU",
            "18%",
        ])
    };
    assert!(check("1", "Live"));
    assert!(check("1", "86/100"));
    assert!(!check("0", "86/100"));
    assert!(!check("0", "Live"));
    assert!(!check("1", "Offline"));
    assert!(!check("1", "Stale"));
    assert!(!single_live(&[
        "Hosts", "1", "Online", "1", "Other", "86/100"
    ]));
}

fn strokes(t: &SemanticView) -> Vec<Value> {
    nodes(t)
        .into_iter()
        .flat_map(|n| {
            n.props["layout"]["drawing"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter(|p| p["kind"] == "stroke" && p["points"].as_array().is_some_and(|v| v.len() >= 4))
        .cloned()
        .collect()
}

fn observe(
    ui: &mut VisualTestContext,
    view: &str,
    label: &str,
    predicate: impl Fn(&SemanticView) -> bool,
) {
    let start = Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let tree = ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(view, cx) {
                panic!("{label}: {e}")
            }
            views::semantic_state(view, cx).unwrap()
        });
        if predicate(&tree) {
            eprintln!(
                "{label} after {:?} strokes={}",
                start.elapsed(),
                strokes(&tree).len()
            );
            return;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let labels: Vec<_> = nodes(&tree)
                .into_iter()
                .filter(|n| !n.text.is_empty())
                .map(|n| n.text.to_string())
                .take(60)
                .collect();
            panic!("timeout {label}, labels={labels:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn idle(ui: &mut VisualTestContext, max_idle: usize) {
    wait_for(ui, |_| {
        let s = global_ssh_pool().get_transport_stats();
        s.leases == 0 && s.pending_dials == 0 && s.live == 0
    });
    let stats = global_ssh_pool().get_transport_stats();
    assert!(stats.idle <= max_idle, "unexpected idle count {}", stats.idle);
    eprintln!("leases=0, pending=0, live=0, idle={}", stats.idle);
}

// Keep processing actual worker requests. A thread sleep alone could hide
// a request that was enqueued while the UI was not pumping messages.
fn pump(ui: &mut VisualTestContext) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1600) {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires live-ssh.py or live-macos.mjs"]
fn original_monitor_live_ssh() {
    let fixture = std::path::PathBuf::from(std::env::var_os("NETCATTY_MONITOR_LIVE").unwrap());
    let root = tempfile::Builder::new()
        .prefix("profile-")
        .tempdir_in(&fixture)
        .unwrap();
    seed(root.path(), &fixture);
    let (app, shell, mut ui) = window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let (host, runtime) = ui.read(|cx| {
        let profile = shell.read(cx).settings_runtime.as_ref().unwrap().root_dir();
        (
            views::controller(Some(profile), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    assert!(host.plugins_root().starts_with(root.path()));
    let entry = runtime
        .block_on(host.install_ncpkg(&fixture.join("monitor.ncpkg")))
        .unwrap();
    assert_eq!(entry.version, "0.2.6");
    assert_eq!(entry.id, "com.binaricat.netcatty-monitor");
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    let process_test = fixture.join("live-process").is_file();
    let platform_logs = fixture.join("platform-logs").is_file();
    let mut permissions = vec!["storage", "vault.hostExec", "vault.metadata"];
    if process_test || platform_logs || fixture.join("darwin").is_file() {
        permissions.push("ui.interact");
    }
    let darwin_logs = fixture.join("live-darwin-logs").is_file();
    if darwin_logs || platform_logs {
        permissions.push("clipboard.write");
    }
    for perm in permissions {
        let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        host.set_permission_mode(&entry.id, perm, "allow", &policy.policy_revision)
            .unwrap();
    }
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |ui| {
        ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
    });
    let open = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages[0].clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        })
    };
    let view = open(&mut ui);
    expect(&mut ui, &view, |t| text(t, "No hosts in this panel"));
    ui.update(|_, cx| {
        let t = views::semantic_state(&view, cx).unwrap();
        let selector = nodes(&t)
            .into_iter()
            .find(|n| n.kind == "Select" && n.props["options"][0]["label"] == "1s")
            .unwrap();
        views::send_semantic(
            &view,
            &views::mount(&view, cx),
            json!({"type":"change","nodeId":selector.id.as_ref(),"value":"1"}),
            cx,
        )
        .unwrap();
    });
    expect(&mut ui, &view, |t| {
        any(t, |n| {
            n.kind == "Select" && n.props["options"][0]["label"] == "1s" && n.props["value"] == "1"
        })
    });
    let add = [
        "plugin-button-+ ",
        "plugin-button-+ Add Hosts",
        "plugin-button-+ Select Vault Hosts",
    ]
    .into_iter()
    .find(|id| ui.debug_bounds(id).is_some())
    .unwrap();
    for id in [add, "snippet-target-host-test-ssh", "plugin-approve"] {
        press(&mut ui, id)
    }
    let audit = || fs::read_to_string(fixture.join("audit/events")).unwrap_or_default();
    let recorded = |event: &str| audit().lines().any(|line| line == event);
    let mark = |name: &str| fs::write(fixture.join(name), []).unwrap();
    let macos = fixture.join("darwin").is_file();
    let live = |t: &SemanticView| {
        let labels = fleet_labels(t);
        if !single_live(&labels) {
            return false;
        }
        if macos {
            // The primary Darwin response already includes disk statistics.
            // Both one-host averages must match the same SSH response.
            let metrics = fs::read_to_string(fixture.join("audit/metrics")).unwrap_or_default();
            let Some((cpu, memory)) = metrics.split_once(' ') else {
                return false;
            };
            return labels.windows(2).any(|pair| pair == ["Avg CPU", cpu])
                && labels.windows(2).any(|pair| pair == ["Avg Mem", memory]);
        }
        true
    };
    if platform_logs {
        observe(&mut ui, &view, "platform connected", live);
        super::compare::host_tabs::platform_logs(&mut ui, &view, &shell, &fixture);
        observe(&mut ui, &view, "returned to fleet", live);
        let mount = ui.read(|cx| views::mount(&view, cx));
        runtime.block_on(host.set_enabled(&entry.id, false)).unwrap();
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |_| mount.upgrade().is_none());
        idle(&mut ui, 1);
        finish(app, shell, ui);
        return;
    }
    observe(&mut ui, &view, "connected", |t| {
        live(t) && (macos || recorded("gpu"))
    });
    observe(&mut ui, &view, "initial trace", |t| {
        live(t) && !strokes(t).is_empty()
    });
    let first = ui.read(|cx| strokes(&views::semantic_state(&view, cx).unwrap()));
    let before = audit().lines().count();
    observe(&mut ui, &view, "trace updated", |t| {
        live(t)
            && audit().lines().count() > before
            && audit().lines().filter(|&s| s == "primary").count() >= 3
            && !strokes(t).is_empty()
            && strokes(t) != first
    });
    assert!(audit().lines().filter(|&s| s == "primary").count() >= 3);
    if macos {
        super::exports::live_snapshot(&mut ui, &app, &view, &fixture);
        let zero_online = |t: &SemanticView| {
            fleet_labels(t)
                .windows(4)
                .any(|row| row == ["Hosts", "1", "Online", "0"])
        };
        let count = || audit().lines().filter(|&s| s == "primary").count();
        for gate in ["slow", "timeout"] {
            let prior = count();
            mark(&format!("audit/{gate}"));
            observe(&mut ui, &view, "stale while waiting for SSH", |t| {
                recorded(&format!("{gate}-waiting"))
                    && zero_online(t)
                    && !text(t, "Error")
                    && !text(t, "Disconnected")
                    && !strokes(t).is_empty()
            });
            assert_eq!(count(), prior + 1, "overlapping sample");
            if gate == "timeout" {
                observe(&mut ui, &view, "SSH timed out", |t| {
                    zero_online(t)
                        && nodes(t).iter().any(|n| {
                            let label = n.text.to_lowercase();
                            label.contains("timed out") || label.contains("timeout")
                        })
                });
                mark("audit/retry");
            }
            mark(&format!("audit/{gate}-release"));
            if gate == "timeout" {
                observe(&mut ui, &view, "retry pending after late reply", |t| {
                    if recorded("timeout-released") {
                        assert!(zero_online(t), "late SSH response restored online state");
                    }
                    recorded("timeout-released") && recorded("retry-waiting")
                });
                assert_eq!(count(), prior + 2);
                mark("audit/retry-release");
            }
            observe(&mut ui, &view, "fresh metrics restored", |t| {
                live(t) && !strokes(t).is_empty()
            });
        }
    }
    let check_actions = fixture.join("check-card-actions").is_file();
    let action = match fs::read_to_string(fixture.join("check-card-actions")).as_deref() {
        Ok("terminal") => 0,
        Ok("sftp") => 1,
        _ => 2,
    };
    let actions = ["plugin-button-Terminal", "plugin-button-SFTP", "plugin-button-Inspect"];
    let bounds = |ui: &mut VisualTestContext| {
        actions.map(|id| ui.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")))
    };
    let online = check_actions.then(|| bounds(&mut ui));
    mark("offline");
    observe(&mut ui, &view, "network down", |t| {
        !live(t) && (text(t, "Error") || text(t, "Disconnected") || text(t, "Offline"))
    });
    let held = online.map(|initial| {
        wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Retry").is_some());
        let offline = bounds(&mut ui);
        eprintln!("online {initial:?} offline {offline:?}");
        for (button, rect) in offline.iter().zip(initial) {
            assert!(button.contains(&rect.center()), "action shifted during disconnect");
        }
        let position = offline[action].center();
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent {
            position, button: MouseButton::Left, click_count: 1, ..Default::default()
        });
        offline
    });
    let before = audit().lines().count();
    fs::remove_file(fixture.join("offline")).unwrap();
    observe(&mut ui, &view, "auto recovered", |t| {
        live(t) && audit().lines().count() > before && !strokes(t).is_empty()
    });
    if let Some(offline) = held {
        wait_for(&mut ui, |ui| ui.debug_bounds("plugin-button-Retry").is_none());
        let restored = bounds(&mut ui);
        eprintln!("recovered {restored:?}");
        for (button, rect) in restored.iter().zip(offline) {
            assert!(button.contains(&rect.center()), "action shifted during recovery");
        }
        ui.simulate_event(MouseUpEvent {
            position: offline[action].center(), button: MouseButton::Left, click_count: 1,
            ..Default::default()
        });
        if action < 2 {
            verify_connection(&mut ui, &shell, action);
            wait_for(&mut ui, |_| recorded("session-closed"));
            observe(&mut ui, &view, "fleet after connection", live);
        } else {
            let back = ["plugin-button-← Back to Fleet", "plugin-button-← "];
            wait_for(&mut ui, |ui| back.iter().any(|id| ui.debug_bounds(id).is_some()));
            let id = back.into_iter().find(|id| ui.debug_bounds(id).is_some()).unwrap();
            press(&mut ui, id);
            observe(&mut ui, &view, "fleet after holding Inspect through reconnect", live);
        }
    }
    if macos {
        let port = fs::read_to_string(fixture.join("health-port")).unwrap();
        let worker = fs::read_to_string(fixture.join("health-worker")).unwrap();
        super::compare::health_checks::live(&mut ui, &view, port.parse().unwrap(), &worker);
        observe(&mut ui, &view, "fleet after live checks", live);
        if darwin_logs {
            super::compare::host_tabs::platform_logs(&mut ui, &view, &shell, &fixture);
            observe(&mut ui, &view, "fleet after Darwin system logs", live);
        }
        if process_test {
            super::compare::host_tabs::live_process(&mut ui, &view, &shell, &fixture);
            observe(&mut ui, &view, "fleet after process termination", live);
        }
    }
    let refs = |ui: &VisualTestContext| {
        ui.read(|cx| {
            (
                views::mount(&view, cx),
                Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
            )
        })
    };
    let park = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            cx.global_mut::<VaultNavSidebarPrefs>()
                .selected_plugin_nav_id = None;
            views::update_visibility(true, false, cx);
            cx.refresh_windows();
        });
        ui.run_until_parked();
    };
    let (mount, _) = refs(&ui);
    park(&mut ui);
    assert!(mount.upgrade().is_some());
    // Let messages already in flight drain. The original plugin must keep
    // sampling for alerts without replacing the shell's offscreen snapshot.
    pump(&mut ui);
    let (_, parked) = refs(&ui);
    let before_hidden = audit().lines().filter(|&s| s == "primary").count();
    pump(&mut ui);
    pump(&mut ui);
    let during_hidden = audit().lines().filter(|&s| s == "primary").count() - before_hidden;
    assert!(during_hidden > 0, "background alerts stopped sampling");
    assert!(parked.ptr_eq(&refs(&ui).1), "hidden page redrew");
    eprintln!("hidden 3.2s: {during_hidden} primary probes, no replacement frames");
    assert_eq!(open(&mut ui), view);
    observe(&mut ui, &view, "resume latest", |t| {
        live(t) && parked.upgrade().is_none() && !strokes(t).is_empty()
    });
    assert!(mount.ptr_eq(&refs(&ui).0), "resume remounted the plugin");
    let (mount, tree) = refs(&ui);
    park(&mut ui);
    ui.cx
        .background_executor
        .advance_clock(Duration::from_secs(301));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
    // Native interactive SSH can retain its own idle login alongside the collector.
    // Both must expire after the final TTL check.
    let max_idle = if check_actions && action == 0 { 2 } else { 1 };
    idle(&mut ui, max_idle);
    let closed = audit();
    pump(&mut ui);
    assert_eq!(closed, audit(), "requests after eviction");
    mark("audit/hold");
    assert_eq!(open(&mut ui), view);
    wait_for(&mut ui, |_| recorded("waiting"));
    assert!(global_ssh_pool().get_transport_stats().leases > 0);
    let (mount, tree) = refs(&ui);
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none()
    });
    idle(&mut ui, max_idle);
    mark("audit/release");
    let completed = Instant::now();
    while !recorded("late") && completed.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(recorded("late"));
    pump(&mut ui);
    ui.run_until_parked();
    assert!(ui.read(|cx| views::semantic_state(&view, cx).is_none()));
    assert_eq!(audit().lines().last(), Some("late"));
    assert!(!recorded("denied"));
    idle(&mut ui, max_idle);
    eprintln!("late collector response: no view, no follow-up command");
    // Existing OpenSSH connections can park for five minutes. Shorten TTL
    // only inside this dedicated test process after proving the lease dropped.
    let pool = global_ssh_pool();
    let prior = pool.get_default_idle_ttl_ms();
    {
        let _guard = runtime.enter();
        pool.set_default_idle_ttl_ms(250);
    }
    wait_for(&mut ui, |_| pool.get_transport_stats().transports == 0);
    pool.set_default_idle_ttl_ms(prior);
    eprintln!("idle timeout: transports=0 (isolated test TTL 250ms)");
    finish(app, shell, ui);
}
