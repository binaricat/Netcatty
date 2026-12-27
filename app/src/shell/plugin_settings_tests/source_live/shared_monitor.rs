//! Switch between two original V1 packages in a single application.
//! The observer identified the PostgreSQL backend before we opened Monitor.
use super::*;
use std::{fs, path::PathBuf};

const MONITOR: &str = "vault-nav-plugin-vault:com.binaricat.netcatty-monitor.workbench";
const DATABASE: &str = "vault-nav-plugin-vault:com.binaricat.netcatty-database.workbench";

fn press(ui: &mut VisualTestContext, id: &'static str) {
    eprintln!("shared SSH click {id}");
    wait_for(ui, |ui| ui.debug_bounds(id).is_some());
    click(ui, id);
}

fn verify_session(page: &mut Live<'_>, pid: u32, phase: &str) {
    press(page.ui, DATABASE);
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_some()
    });
    let sql = format!("SELECT '{phase}-' || pg_backend_pid() AS marker");
    page.change("Textarea", |n| n.props["retainedKeys"].is_array(), &sql);
    click(page.ui, "plugin-button-Cmd/Ctrl + Enter");
    page.text(&format!("{phase}-{pid}"));
}

fn echo(page: &mut Live<'_>, session: &str, marker: &'static str) {
    eprintln!("checking shared terminal {marker}");
    let visible = |ui: &VisualTestContext, expected: &str| {
        ui.read(|cx| {
            page.shell
                .read(cx)
                .workspace_controller
                .sessions
                .screen_snapshot_text(session, 80, cx)
                .is_some_and(|text| text.contains(expected))
        })
    };
    wait_for(page.ui, |ui| visible(ui, "fixture-ready"));
    page.ui.read(|cx| {
        page.shell
            .read(cx)
            .workspace_controller
            .sessions
            .get_session(session)
            .unwrap()
            .read(cx)
            .sink
            .send_user_input(bytes::Bytes::from_static(marker.as_bytes()), false)
    });
    wait_for(page.ui, |ui| visible(ui, &format!("reply-{marker}")));
}

fn open_terminal(page: &mut Live<'_>) -> (String, String) {
    press(page.ui, "plugin-button-Terminal");
    wait_for(page.ui, |ui| {
        ui.read(|cx| {
            page.shell
                .read(cx)
                .plugin_prompts
                .front()
                .is_some_and(|p| p.reviews_fixture_connection("test-ssh", "common.terminal"))
        })
    });
    press(page.ui, "plugin-approve");
    wait_for(page.ui, |ui| {
        ui.read(|cx| {
            let s = page.shell.read(cx);
            s.active_tab_id != VAULT_TAB_ID
                && s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .is_some()
        })
    });
    let (tab, session) = page.ui.read(|cx| {
        let s = page.shell.read(cx);
        (
            s.active_tab_id.clone(),
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap(),
        )
    });
    echo(page, &session, "before-removal");
    page.ui.update(|w, cx| {
        page.shell
            .update(cx, |s, cx| s.select_tab(VAULT_TAB_ID.into(), w, cx))
    });
    (tab, session)
}

pub(super) const OWNER: &str = "com.binaricat.netcatty-monitor";

fn add_host(ui: &mut VisualTestContext) {
    let add = [
        "plugin-button-+ ",
        "plugin-button-+ Add Hosts",
        "plugin-button-+ Select Vault Hosts",
    ]
    .into_iter()
    .find(|id| ui.debug_bounds(id).is_some())
    .unwrap();
    for id in [add, "snippet-target-host-test-ssh", "plugin-approve"] {
        press(ui, id);
    }
}

fn samples() -> usize {
    fs::read_to_string(
        PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap()).join("shared-events"),
    )
    .unwrap()
    .lines()
    .filter(|v| *v == "primary")
    .count()
}

pub(super) fn verify_polling(ui: &mut VisualTestContext) {
    press(ui, MONITOR);
    let before = samples();
    wait_for(ui, |ui| {
        samples() >= before + 2
            && ui.read(|cx| {
                let page = cx
                    .global::<VaultNavSidebarPrefs>()
                    .plugin_pages
                    .iter()
                    .find(|p| p.plugin_id == OWNER)
                    .unwrap();
                views::semantic_state(&page.plugin_view_id, cx)
                    .is_some_and(|t| nodes(&t).iter().any(|n| n.text == "47.0%"))
            })
    });
    eprintln!(
        "monitor kept polling after database shutdown: {before} -> {}",
        samples()
    );
}

pub(super) fn run(page: &mut Live<'_>) {
    let fixture = PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap());
    let pid: u32 = fs::read_to_string(fixture.join("backend"))
        .unwrap()
        .parse()
        .unwrap();
    let (host, runtime) = page.ui.read(|cx| {
        let root = page
            .shell
            .read(cx)
            .settings_runtime
            .as_ref()
            .unwrap()
            .root_dir();
        (
            views::controller(Some(root), cx)
                .unwrap()
                .plugin_host_service(),
            TokioRuntime::handle(cx),
        )
    });
    let db_mount = page.ui.read(|cx| views::mount(page.view, cx));
    let package =
        PathBuf::from(std::env::var_os("NETCATTY_SOURCE_PACKAGES").unwrap()).join("monitor.ncpkg");
    let monitor = runtime.block_on(host.install_ncpkg(&package)).unwrap();
    assert_eq!(monitor.id, OWNER);
    assert_eq!(monitor.version, "0.2.6");
    let enable = |ui: &mut VisualTestContext| {
        runtime
            .block_on(host.set_enabled(&monitor.id, true))
            .unwrap();
        for permission in ["storage", "vault.metadata", "vault.hostExec"] {
            let policy = host
                .permission_snapshot(&monitor.id, &monitor.version)
                .unwrap();
            host.set_permission_mode(&monitor.id, permission, "allow", &policy.policy_revision)
                .unwrap();
        }
        ui.update(|_, cx| views::sync_vault_pages(cx));
        press(ui, MONITOR);
    };
    enable(page.ui);
    let view = page.ui.read(|cx| {
        cx.global::<VaultNavSidebarPrefs>()
            .plugin_pages
            .iter()
            .find(|p| p.plugin_id == monitor.id)
            .unwrap()
            .plugin_view_id
            .clone()
    });
    let has = |ui: &VisualTestContext, label: &str| {
        ui.read(|cx| {
            views::semantic_state(&view, cx)
                .is_some_and(|t| nodes(&t).iter().any(|n| n.text == label))
        })
    };
    wait_for(page.ui, |ui| has(ui, "No hosts in this panel"));
    page.ui.update(|_, cx| {
        let tree = views::semantic_state(&view, cx).unwrap();
        let select = nodes(&tree)
            .into_iter()
            .find(|n| n.kind == "Select" && n.props["options"][0]["label"] == "1s")
            .unwrap();
        views::send_semantic(
            &view,
            &views::mount(&view, cx),
            json!({"type":"change","nodeId":select.id.as_ref(),"value":"1"}),
            cx,
        )
        .unwrap()
    });
    wait_for(page.ui, |ui| {
        ui.read(|cx| {
            let t = views::semantic_state(&view, cx).unwrap();
            nodes(&t).iter().any(|n| {
                n.kind == "Select"
                    && n.props["options"][0]["label"] == "1s"
                    && n.props["value"] == "1"
            })
        })
    });
    add_host(page.ui);
    wait_for(page.ui, |ui| samples() >= 3 && has(ui, "47.0%"));
    let monitor_mount = page.ui.read(|cx| views::mount(&view, cx));
    let (tab, session) = open_terminal(page);
    verify_session(page, pid, "during");
    let hidden = samples();
    let since = std::time::Instant::now();
    wait_for(page.ui, |ui| {
        let seen = samples();
        if seen >= hidden + 2 {
            return true;
        }
        ui.read(|cx| {
            if let HostDrawnPageStatus::Error(e) = views::render_state(&view, cx) {
                panic!("hidden monitor failed: {e}");
            }
            assert!(monitor_mount.upgrade().is_some(), "lost hidden monitor");
            assert!(
                page.shell.read(cx).plugin_prompts.is_empty(),
                "unexpected permission request during background poll"
            );
        });
        if since.elapsed().as_secs() >= 9 {
            let stats = netcatty_transport::ssh::pool::global_ssh_pool().get_transport_stats();
            panic!(
                "background polling stalled {hidden} -> {seen}, leases={} pending={} transports={}",
                stats.leases, stats.pending_dials, stats.transports
            );
        }
        false
    });
    press(page.ui, MONITOR);
    wait_for(page.ui, |ui| has(ui, "47.0%"));
    let bindings = host
        .plugins_root()
        .join("data")
        .join(&monitor.id)
        .join("host-bindings.json");
    let grants = || {
        serde_json::from_slice::<Value>(&fs::read(&bindings).unwrap()).unwrap()["entries"]
            .as_object()
            .unwrap()
            .len()
    };
    assert_eq!(grants(), 1);
    fs::write(fixture.join("hold-monitor"), []).unwrap();
    wait_for(page.ui, |_| fixture.join("monitor-pending").exists());
    let held = samples();
    press(page.ui, "plugin-button-Remove Host");
    wait_for(page.ui, |ui| {
        has(ui, "No hosts in this panel")
            && grants() == 0
            && fixture.join("monitor-closed").exists()
    });
    verify_session(page, pid, "revoked");
    assert!(monitor_mount.upgrade().is_some() && db_mount.upgrade().is_some());
    runtime
        .block_on(host.set_enabled(&monitor.id, false))
        .unwrap();
    page.ui.update(|_, cx| views::sync_vault_pages(cx));
    wait_for(page.ui, |_| monitor_mount.upgrade().is_none());
    assert!(db_mount.upgrade().is_some());
    assert_eq!(host.byte_streams().active_count(), 1);
    page.ui.update(|w, cx| {
        page.shell
            .update(cx, |s, cx| s.select_tab(tab.clone(), w, cx))
    });
    echo(page, &session, "after-removal");
    page.ui.update(|w, cx| {
        page.shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.close_tab(&tab, cx);
        })
    });
    wait_for(page.ui, |ui| {
        ui.debug_bounds("plugin-button-Cmd/Ctrl + Enter").is_some()
    });
    assert_eq!(samples(), held);
    eprintln!(
        "same DB backend {pid} survived hidden Monitor polling and revocation after {held} samples"
    );

    // Run the reciprocal case with a fresh worker and a new host grant.
    fs::remove_file(fixture.join("hold-monitor")).unwrap();
    enable(page.ui);
    wait_for(page.ui, |ui| has(ui, "No hosts in this panel"));
    add_host(page.ui);
    wait_for(page.ui, |ui| {
        grants() == 1 && samples() >= held + 3 && has(ui, "47.0%")
    });
    verify_session(page, pid, "restored");
}

pub(super) fn verify_release(ui: &mut VisualTestContext) {
    let pool = netcatty_transport::ssh::pool::global_ssh_pool();
    wait_for(ui, |_| {
        let stats = pool.get_transport_stats();
        stats.leases == 0 && stats.pending_dials == 0 && stats.live == 0
    });
    // Shorten parking only after all three users have released their leases.
    let previous = pool.get_default_idle_ttl_ms();
    let runtime = ui.read(|cx| TokioRuntime::handle(cx));
    {
        let _guard = runtime.enter();
        pool.set_default_idle_ttl_ms(250);
    }
    let final_samples = samples();
    let closed =
        PathBuf::from(std::env::var_os("NETCATTY_SEARCH_SIGNALS").unwrap()).join("ssh-closed");
    wait_for(ui, |_| {
        pool.get_transport_stats().transports == 0 && closed.exists()
    });
    pool.set_default_idle_ttl_ms(previous);
    assert_eq!(samples(), final_samples);
    eprintln!("both SSH connections closed before GPUI window removal");
}
