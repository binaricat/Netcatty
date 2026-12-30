//! Loopback-only desktop protocol checks with the original Monitor package.
use super::*;

#[::core::prelude::v1::test]
#[ignore = "requires scripts/plugin-baseline/monitor/desktop-probes.py"]
fn original_monitor_desktop_probes() {
    let fixture = std::path::PathBuf::from(std::env::var_os("NETCATTY_DESKTOP_PROBES").unwrap());
    let root = tempfile::tempdir_in(&fixture).unwrap();
    let port = |name: &str| {
        let value = fs::read_to_string(fixture.join(name))
            .unwrap()
            .trim()
            .parse::<u16>()
            .unwrap();
        assert!(value > 1024);
        value
    };
    let rdp = port("rdp");
    let vnc = port("vnc");
    {
        let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        let mut data = vault.payload().clone();
        for (label, protocol, port) in [("Alpha", "rdp", rdp), ("Bravo", "vnc", vnc)] {
            data.hosts.push(Host {
                id: label.into(),
                label: label.into(),
                hostname: "127.0.0.1".into(),
                protocol: Some(serde_json::from_value(json!(protocol)).unwrap()),
                port: Some(port),
                username: "testuser".into(),
                ..Default::default()
            });
        }
        vault.replace_payload(data).unwrap();
    }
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
    for perm in ["storage", "vault.metadata"] {
        let policy = host.permission_snapshot(&entry.id, &entry.version).unwrap();
        host.set_permission_mode(&entry.id, perm, "allow", &policy.policy_revision)
            .unwrap();
    }
    let view = {
        ui.update(|_, cx| views::sync_vault_pages(cx));
        wait_for(&mut ui, |ui| {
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
    expect(&mut ui, &view, |t| text(t, "No hosts in this panel"));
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
        "plugin-approve",
    ] {
        press(&mut ui, id);
    }

    let verify = |ui: &mut VisualTestContext, phase: &str, up: bool| {
        observe(ui, &view, phase, |t| {
            let labels: Vec<_> = nodes(t).into_iter().map(|n| n.text.to_string()).collect();
            let verified = |protocol: &str, port: u16| {
                labels.iter().any(|v| {
                    v.contains(protocol)
                        && v.contains(&port.to_string())
                        && v.contains("Banner Verified")
                })
            };
            labels
                .iter()
                .filter(|s| s.contains("Banner Verified"))
                .count()
                == if up { 2 } else { 1 }
                && verified("RDP", rdp)
                && verified("VNC", vnc) == up
                && (up || labels.iter().any(|v| v.contains("Unreachable")))
        });
    };
    verify(&mut ui, "RDP and VNC banners", true);
    press(&mut ui, "plugin-button-Pause");
    // A TCP connection with a partial RFB banner is reachable, but unverified.
    fs::write(fixture.join("truncate"), []).unwrap();
    press(&mut ui, "plugin-button-Refresh");
    observe(&mut ui, &view, "partial VNC banner", |t| {
        let labels: Vec<_> = nodes(t).into_iter().map(|n| n.text.to_string()).collect();
        labels
            .iter()
            .filter(|v| v.starts_with("Reachable ·"))
            .count()
            == 2
            && labels.iter().any(|v| {
                v.contains("VNC") && v.contains(&vnc.to_string()) && !v.contains("Banner Verified")
            })
            && labels
                .iter()
                .any(|v| v.contains("RDP") && v.contains("Banner Verified"))
    });
    fs::remove_file(fixture.join("truncate")).unwrap();
    for (marker, up) in [("disconnect", false), ("recover", true)] {
        fs::write(fixture.join(marker), []).unwrap();
        wait_for(&mut ui, |_| {
            fixture.join(format!("{marker}.ready")).exists()
        });
        press(&mut ui, "plugin-button-Refresh");
        verify(&mut ui, marker, up);
    }
    press(&mut ui, "plugin-button-Start");
    wait_for(&mut ui, |_| fixture.join("resumed").exists());
    verify(&mut ui, "resumed", true);
    assert_eq!(
        saved_grants(host.plugins_root(), &entry.id),
        ["Alpha", "Bravo"]
    );
    fs::write(fixture.join("hold-rdp"), []).unwrap();
    wait_for(&mut ui, |_| fixture.join("rdp-waiting").exists());
    let start = Instant::now();
    remove_alpha(&mut ui, &view);
    wait_for(&mut ui, |_| fixture.join("rdp-closed").exists());
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "waited for the handshake timeout"
    );
    wait_for(&mut ui, |_| fixture.join("vnc-after-revoke").exists());
    observe(
        &mut ui,
        &view,
        "VNC still active after RDP revocation",
        |t| {
            !text(t, "Alpha")
                && text(t, "Bravo")
                && any(t, |n| {
                    n.text.contains("VNC") && n.text.contains("Banner Verified")
                })
        },
    );
    assert_eq!(saved_grants(host.plugins_root(), &entry.id), ["Bravo"]);
    eprintln!("RDP probe closed in {elapsed:?}");
    drop(host);
    finish(app, shell, ui);
}
