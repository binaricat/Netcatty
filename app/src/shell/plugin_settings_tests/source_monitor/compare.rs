//! Only run with compare.py. Three isolated SSH endpoints allow selecting
//! different pairs without weakening the original plugin's two-host minimum.
use super::*;
use netcatty_domain::models::{Host, HostAuthMethod};
use netcatty_transport::{ssh::pool::global_ssh_pool, types::KnownHostRecord};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

#[path = "health_checks.rs"]
pub(super) mod health_checks;

#[path = "host_tabs.rs"]
pub(super) mod host_tabs;

#[path = "stress.rs"]
mod stress;

mod desktop_probes;

const LABELS: [&str; 3] = ["Alpha", "Bravo", "Charlie"];
const CPUS: [&str; 3] = ["21.0%", "47.0%", "69.0%"];

fn seed(root: &Path, fixture: &Path) {
    let mut vault = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    let mut data = vault.payload().clone();
    assert!(data.hosts.is_empty() && data.keys.is_empty());
    data.keys.push(
        serde_json::from_value(json!({
            "id":"temp","label":"Test","type":"ED25519","source":"reference",
            "privateKey":"","category":"key","created":0,"filePath":fixture.join("identity")
        }))
        .unwrap(),
    );
    let mut keys = Vec::new();
    for label in LABELS {
        let base = fixture.join(label);
        let port: u16 = fs::read_to_string(base.join("port"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(port > 1024);
        let public = fs::read_to_string(base.join("host.pub")).unwrap();
        assert!(public.starts_with("ssh-ed25519 "));
        let fingerprint_sha256 =
            netcatty_domain::WebCryptoCompatibleCrypto::openssh_sha256_fingerprint(
                public.split_whitespace().nth(1).unwrap(),
            )
            .unwrap();
        data.hosts.push(Host {
            id: label.into(),
            label: label.into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            username: "testuser".into(),
            auth_method: Some(HostAuthMethod::Key),
            identity_file_id: Some("temp".into()),
            ..Default::default()
        });
        keys.push(KnownHostRecord {
            hostname: "127.0.0.1".into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256,
            public_key_openssh: public.trim().into(),
        });
    }
    vault.replace_payload(data).unwrap();
    for key in keys {
        vault.remember_ssh_host_key(&key).unwrap();
    }
}

fn nodes(t: &SemanticView) -> Vec<&Node> {
    let mut stack: Vec<_> = t.roots().iter().collect();
    let mut out = Vec::new();
    while let Some(id) = stack.pop() {
        let n = t.node(id).unwrap();
        stack.extend(n.children.iter());
        out.push(n);
    }
    out
}

fn has(t: &SemanticView, n: &Node, label: &str) -> bool {
    n.text == label
        || n.children
            .iter()
            .any(|id| has(t, t.node(id).unwrap(), label))
}

fn strokes(t: &SemanticView) -> usize {
    nodes(t)
        .iter()
        .flat_map(|n| {
            n.props["layout"]["drawing"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter(|p| p["kind"] == "stroke" && p["points"].as_array().is_some_and(|v| v.len() >= 4))
        .count()
}

fn observe(
    ui: &mut VisualTestContext,
    view: &str,
    phase: &str,
    ok: impl Fn(&SemanticView) -> bool,
) {
    let start = Instant::now();
    expect(ui, view, |t| {
        if ok(t) {
            eprintln!(
                "{phase}: strokes={} after {:?}",
                strokes(t),
                start.elapsed()
            );
            return true;
        }
        if start.elapsed() > Duration::from_secs(8) {
            let labels: Vec<_> = nodes(t)
                .iter()
                .filter(|n| !n.text.is_empty())
                .map(|n| n.text.to_string())
                .take(110)
                .collect();
            panic!("{phase} strokes={} labels={labels:?}", strokes(t));
        }
        false
    })
}

fn pair(ui: &mut VisualTestContext, view: &str, selected: &[usize]) {
    let count = format!("{} hosts", selected.len());
    observe(ui, view, &format!("comparison {selected:?}"), |t| {
        text(t, &count)
            && CPUS
                .iter()
                .enumerate()
                .all(|(i, cpu)| text(t, cpu) == selected.contains(&i))
            && LABELS.iter().enumerate().all(|(i, label)| {
                any(t, |n| {
                    n.kind == "Button"
                        && has(t, n, label)
                        && has(t, n, if selected.contains(&i) { "✓" } else { "+" })
                })
            })
            && strokes(t) >= 5 * selected.len()
    });
}

// All active chips have the same accessible name "✓". Identify the intended
// button from its nested label and dispatch a normal event to its actual id.
fn toggle(ui: &mut VisualTestContext, view: &str, host: usize) {
    ui.update(|_, cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let n = nodes(&tree)
            .into_iter()
            .find(|n| n.kind == "Button" && has(&tree, n, LABELS[host]))
            .unwrap();
        views::send_semantic(
            view,
            &views::mount(view, cx),
            json!({"type":"click","nodeId":n.id.as_ref()}),
            cx,
        )
        .unwrap()
    });
}

fn saved_grants(root: &Path, plugin: &str) -> Vec<String> {
    let path = root.join("data").join(plugin).join("host-bindings.json");
    let data: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let mut ids: Vec<_> = data["entries"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn remove_alpha(ui: &mut VisualTestContext, view: &str) {
    fn remove<'a>(tree: &'a SemanticView, n: &'a Node) -> Option<&'a Node> {
        if n.kind == "Button" && n.props["title"] == "Remove Host" {
            return Some(n);
        }
        n.children
            .iter()
            .find_map(|id| remove(tree, tree.node(id).unwrap()))
    }
    ui.update(|_, cx| {
        let tree = views::semantic_state(view, cx).unwrap();
        let button = nodes(&tree)
            .into_iter()
            .filter(|n| {
                has(&tree, n, "Alpha") && !has(&tree, n, "Bravo") && !has(&tree, n, "Charlie")
            })
            .find_map(|n| remove(&tree, n))
            .expect("Alpha remove button");
        views::send_semantic(
            view,
            &views::mount(view, cx),
            json!({"type":"click","nodeId":button.id.as_ref()}),
            cx,
        )
        .unwrap()
    });
}

fn quiet(ui: &mut VisualTestContext) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2200) {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires source_monitor/compare.py and isolated SSH fixtures"]
fn original_monitor_switches_comparison_pairs() {
    let fixture = std::path::PathBuf::from(std::env::var_os("NETCATTY_MONITOR_COMPARE").unwrap());
    let root = tempfile::tempdir_in(&fixture).unwrap();
    seed(root.path(), &fixture);
    let audit = || {
        LABELS.map(|label| fs::read_to_string(fixture.join(label).join("audit/events")).unwrap())
    };
    let ticks = || audit().map(|s| s.lines().filter(|&x| x == "primary").count());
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
    assert_eq!(entry.id, "com.binaricat.netcatty-monitor");
    assert_eq!(entry.version, "0.2.6");
    runtime.block_on(host.set_enabled(&entry.id, true)).unwrap();
    let open = |ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>| {
        let host = ui.read(|cx| {
            views::controller(Some(root.path()), cx)
                .unwrap()
                .plugin_host_service()
        });
        // On reopen the audit log may be restored before the asynchronous
        // package catalog loads its permission declarations.
        let mut required = vec!["storage", "vault.metadata", "vault.hostExec"];
        if fixture.join("host-tabs").is_file() {
            required.push("ui.interact");
        }
        if fixture.join("host-tabs").is_file() || fixture.join("live-systemd").exists() {
            required.push("clipboard.write");
        }
        wait_for(ui, |_| {
            host.permission_snapshot(&entry.id, &entry.version)
                .is_ok_and(|snapshot| {
                    required
                        .iter()
                        .all(|perm| snapshot.policies.iter().any(|p| p.permission == *perm))
                })
        });
        for perm in required {
            let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
            host.set_permission_mode(&entry.id, perm, "allow", &policy.policy_revision)
                .unwrap();
        }
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(ui, |ui| {
            ui.read(|cx| !cx.global::<VaultNavSidebarPrefs>().plugin_pages.is_empty())
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx));
            let prefs = cx.global_mut::<VaultNavSidebarPrefs>();
            let page = prefs.plugin_pages[0].clone();
            prefs.selected_plugin_nav_id = Some(page.nav_id);
            cx.refresh_windows();
            page.plugin_view_id
        })
    };
    let view = open(&mut ui, &shell);
    expect(&mut ui, &view, |t| text(t, "No hosts in this panel"));
    ui.update(|_, cx| {
        let tree = views::semantic_state(&view, cx).unwrap();
        let selector = nodes(&tree)
            .into_iter()
            .find(|n| n.kind == "Select" && n.props["options"][0]["label"] == "1s")
            .unwrap();
        views::send_semantic(
            &view,
            &views::mount(&view, cx),
            json!({"type":"change","nodeId":selector.id.as_ref(),"value":"1"}),
            cx,
        )
        .unwrap()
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
    for id in [
        add,
        "snippet-target-host-Alpha",
        "snippet-target-host-Bravo",
        "snippet-target-host-Charlie",
        "plugin-approve",
    ] {
        press(&mut ui, id);
    }
    observe(&mut ui, &view, "all hosts sampling", |t| {
        LABELS.iter().all(|label| text(t, label)) && ticks().into_iter().all(|n| n >= 3)
    });
    if let Ok(mode) = fs::read_to_string(fixture.join("outage-mode")) {
        assert!(matches!(mode.as_str(), "original" | "repaired"));
        let summary = |t: &SemanticView, online: &str, cpu: &str, memory: &str| {
            let labels: Vec<&str> = nodes(t).into_iter().rev()
                .filter(|n| !n.text.is_empty()).map(|n| n.text.as_ref()).collect();
            labels.windows(4).any(|row| row == ["Hosts", "3", "Online", online])
                && labels.windows(2).any(|row| row == ["Avg CPU", cpu])
                && labels.windows(2).any(|row| row == ["Avg Mem", memory])
        };
        observe(&mut ui, &view, "three live samples", |t| summary(t, "3", "45.7%", "58.3%"));
        let (cpu, memory) = if mode == "original" { ("45.7%", "58.3%") } else { ("45.0%", "50.0%") };
        let gate = fixture.join("Bravo/audit/outage");
        let before = ticks();
        fs::write(&gate, b"hold").unwrap();
        observe(&mut ui, &view, "Bravo stale, peers still sampling", |t| {
            let now = ticks();
            audit()[1].contains("outage-hold")
                && now[0] > before[0] && now[2] > before[2]
                && summary(t, "2", cpu, memory)
        });
        fs::write(&gate, b"drop").unwrap();
        observe(&mut ui, &view, "Bravo disconnected through first automatic retry", |t| {
            audit()[1].matches("outage-drop").count() >= 2 && summary(t, "2", cpu, memory)
        });
        eprintln!("Bravo disconnected: online=2, CPU={cpu}, memory={memory}, ticks={:?}", ticks());
        let offline = ticks();
        fs::remove_file(gate).unwrap();
        observe(&mut ui, &view, "Bravo recovered without manual refresh", |t| {
            ticks().iter().zip(offline).all(|(n, prev)| *n > prev)
                && summary(t, "3", "45.7%", "58.3%")
        });
        eprintln!("Bravo recovered: online=3, CPU=45.7%, memory=58.3%, ticks={:?}", ticks());
    }
    if fixture.join("host-tabs").is_file() {
        host_tabs::run(&mut ui, &view, &shell, &fixture, &app);
        health_checks::run(&mut ui, &view);
    }
    press(&mut ui, "plugin-button-Compare");
    pair(&mut ui, &view, &[0, 1, 2]);
    toggle(&mut ui, &view, 2);
    pair(&mut ui, &view, &[0, 1]);
    toggle(&mut ui, &view, 2);
    pair(&mut ui, &view, &[0, 1, 2]);
    toggle(&mut ui, &view, 0);
    pair(&mut ui, &view, &[1, 2]);
    stress::continuous(&mut ui, &view, &ticks);
    if let Some(rounds) = stress::cycles() {
        drop(host);
        stress::run(
            app,
            shell,
            ui,
            &view,
            &fixture,
            root.path(),
            &entry.id,
            open,
            rounds,
        );
        return;
    }
    press(&mut ui, "plugin-button-Pause");
    wait_for(&mut ui, |ui| {
        ui.debug_bounds("plugin-button-Start").is_some()
    });
    let pool = global_ssh_pool();
    let idle = || {
        let stats = pool.get_transport_stats();
        stats.leases == 0 && stats.pending_dials == 0 && stats.live == 0
    };
    wait_for(&mut ui, |_| idle());
    let paused = audit();
    quiet(&mut ui);
    assert_eq!(paused, audit(), "automatic sampling continued while paused");
    let old = ticks();
    press(&mut ui, "plugin-button-Refresh");
    wait_for(&mut ui, |_| ticks() == old.map(|n| n + 1) && idle());
    pair(&mut ui, &view, &[1, 2]);
    let refreshed = audit();
    quiet(&mut ui);
    assert_eq!(refreshed, audit(), "manual refresh restarted polling");
    press(&mut ui, "plugin-button-Start");
    wait_for(&mut ui, |_| {
        ticks().iter().zip(old).all(|(n, prev)| *n >= prev + 3)
    });
    pair(&mut ui, &view, &[1, 2]);
    eprintln!("paused={old:?}, manual +1 each, resumed={:?}", ticks());
    let refs = |ui: &VisualTestContext| {
        ui.read(|cx| {
            (
                views::mount(&view, cx),
                Arc::downgrade(&views::semantic_state(&view, cx).unwrap()),
            )
        })
    };

    // Close the actual primary window while an SSH call is still pending.
    // Keep the application and its scheduler alive. Neither disabling the
    // plugin nor terminating the test process should mask a retained view.
    let marker = |name: &str| fixture.join("Bravo/audit").join(name);
    fs::write(marker("hold"), []).unwrap();
    wait_for(&mut ui, |_| audit()[1].contains("waiting"));
    assert!(pool.get_transport_stats().leases > 0);
    let (mount, tree) = refs(&ui);
    let weak = shell.downgrade();
    let owner = ui.read(|cx| Arc::downgrade(&views::controller(Some(root.path()), cx).unwrap()));
    ui.update(|w, _| w.remove_window());
    drop(host);
    drop(shell);
    drop(ui);
    let pump = |duration: Duration| {
        let start = Instant::now();
        while start.elapsed() < duration {
            app.background_executor
                .advance_clock(Duration::from_millis(25));
            app.run_until_parked();
            app.update(|_| {});
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    pump(Duration::from_millis(750));
    let before = pool.get_transport_stats();
    let pending = ticks();
    eprintln!(
        "direct close: shell={} controller={} mount={} tree={} leases={} idle={} requests={pending:?}",
        weak.upgrade().is_some(),
        owner.upgrade().is_some(),
        mount.upgrade().is_some(),
        tree.upgrade().is_some(),
        before.leases,
        before.idle
    );
    fs::write(marker("release"), []).unwrap();
    pump(Duration::from_millis(2200));
    let late = audit();
    assert!(
        late[1].contains("late"),
        "server did not finish the delayed response"
    );
    eprintln!(
        "after late response: mount={} tree={} requests={:?}",
        mount.upgrade().is_some(),
        tree.upgrade().is_some(),
        ticks()
    );
    assert_eq!(before.leases, 0, "request survived direct close");
    assert!(weak.upgrade().is_none());
    assert!(owner.upgrade().is_none());
    assert!(mount.upgrade().is_none() && tree.upgrade().is_none());
    assert!(app.read(|cx| views::semantic_state(&view, cx).is_none()));
    assert_eq!(pending, ticks(), "new samples after direct close");
    assert!(idle());
    assert!(late.iter().all(|s| !s.contains("denied")));
    fs::remove_file(marker("hold")).unwrap();

    // Idle transports have their own deliberate cache. Expire them only
    // after checking for a leaked request at the normal pool settings.
    let ttl = pool.get_default_idle_ttl_ms();
    {
        let _guard = runtime.enter();
        pool.set_default_idle_ttl_ms(250);
    }
    pump(Duration::from_millis(600));
    assert_eq!(pool.get_transport_stats().transports, 0);
    pool.set_default_idle_ttl_ms(ttl);
    assert_eq!(audit(), late);

    app.update(|cx| {
        cx.global_mut::<VaultNavSidebarPrefs>()
            .selected_plugin_nav_id = None
    });
    let (_, shell, mut ui) =
        crate::shell::ui_test_support::window_with_app(root.path(), app.clone());
    ui.update(|w, _| w.activate_window());
    let host = ui.read(|cx| {
        views::controller(Some(root.path()), cx)
            .unwrap()
            .plugin_host_service()
    });
    assert_eq!(open(&mut ui, &shell), view);
    pair(&mut ui, &view, &[1, 2]);
    // Two samples already draw a line. Wait independently for the third
    // post-reopen reading from every server, including the unselected one.
    wait_for(&mut ui, |_| {
        ticks().iter().zip(pending).all(|(n, prev)| *n >= prev + 3)
    });
    pair(&mut ui, &view, &[1, 2]);
    eprintln!(
        "same app reopened saved pair after direct close: {:?}",
        ticks()
    );
    if fixture.join("revoke-probe").exists() {
        let grants = || saved_grants(host.plugins_root(), &entry.id);
        assert_eq!(grants(), LABELS);
        press(&mut ui, "plugin-button-Cards");
        observe(&mut ui, &view, "cards", |t| {
            LABELS.iter().all(|label| text(t, label))
        });
        if fixture.join("host-tabs").is_file() {
            health_checks::restored(&mut ui, &view);
        }
        fs::write(fixture.join("Alpha/audit/hold"), []).unwrap();
        wait_for(&mut ui, |_| audit()[0].contains("waiting"));
        let held = ticks();
        let start = Instant::now();
        remove_alpha(&mut ui, &view);
        wait_for(&mut ui, |_| audit()[0].contains("revoked-close"));
        let elapsed = start.elapsed();
        fs::write(fixture.join("Alpha/audit/release"), []).unwrap();
        assert!(elapsed < Duration::from_secs(5));
        assert_eq!(grants(), ["Bravo", "Charlie"]);
        wait_for(&mut ui, |_| {
            let now = ticks();
            now[1] >= held[1] + 2 && now[2] >= held[2] + 2
        });
        assert_eq!(ticks()[0], held[0]);
        eprintln!(
            "Alpha channel closed in {elapsed:?}, samples {held:?} -> {:?}",
            ticks()
        );
    }
    let (mount, tree) = refs(&ui);
    runtime
        .block_on(host.set_enabled(&entry.id, false))
        .unwrap();
    ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(&mut ui, |_| {
        mount.upgrade().is_none() && tree.upgrade().is_none() && idle()
    });
    let closed = audit();
    quiet(&mut ui);
    assert_eq!(closed, audit(), "requests after page disposal");
    assert!(closed.iter().all(|s| !s.contains("denied")));
    let ttl = pool.get_default_idle_ttl_ms();
    {
        let _guard = runtime.enter();
        pool.set_default_idle_ttl_ms(250);
    }
    wait_for(&mut ui, |_| pool.get_transport_stats().transports == 0);
    pool.set_default_idle_ttl_ms(ttl);
    finish(app, shell, ui);
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(closed, audit(), "requests after window closure");
    assert!(idle());
    assert_eq!(pool.get_transport_stats().transports, 0);
    eprintln!("released view, tree, shell and SSH connections, no later requests");
}

// A secondary window may use the owner's service, but does not own it.
// GPUI app shutdown can also bypass individual window-closed callbacks.
#[::core::prelude::v1::test]
fn secondary_window_close_keeps_primary_plugin_host_until_app_quit() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let original = ui.read(|cx| views::controller(Some(root.path()), cx).unwrap());
    let settings = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut secondary = VisualTestContext::from_window(settings, &app);
    secondary.update(|w, _| w.remove_window());
    drop(secondary);
    ui.run_until_parked();
    assert!(ui.read(|cx| Arc::ptr_eq(
        &original,
        &views::controller(Some(root.path()), cx).unwrap()
    )));
    drop(original);
    drop(ui);
    drop(shell);
    app.quit();
    assert!(app.read(|cx| views::controller(Some(root.path()), cx).is_none()));
}
