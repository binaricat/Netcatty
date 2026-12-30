use super::*;
use crate::runtime::{
    cloud_connections::{self, Connection, SyncProviderCredentials},
    settings_runtime::SettingsRuntime,
};
use crate::shell::{sync_settings_tests::LoopbackTimer, ui_test_support::offline_window};
use crate::upgrade_startup::{commit_or_exit, isolated_health_case, pending};
use netcatty_domain::{
    Host, PortForwardRule, PortForwardStatus, PortForwardType,
};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[::core::prelude::v1::test]
fn linux_shell_pre_health_gate_blocks_sync_forwards_mcp_and_updates_until_commit() {
    isolated_health_case(|| {
        assert!(pending());
        netcatty_transport::init_tls_crypto_provider();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();

        let dav_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let dav_port = dav_listener.local_addr().unwrap().port();
        dav_listener.set_nonblocking(true).unwrap();

        let ssh_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ssh_port = ssh_listener.local_addr().unwrap().port();
        ssh_listener.set_nonblocking(true).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let committed = Arc::new(AtomicBool::new(false));
        let dav_gets = Arc::new(AtomicUsize::new(0));
        let ssh_conns = Arc::new(AtomicUsize::new(0));
        let pre_commit_violation = Arc::new(AtomicBool::new(false));

        let stop_bg = stop.clone();
        let committed_bg = committed.clone();
        let dav_gets_bg = dav_gets.clone();
        let ssh_conns_bg = ssh_conns.clone();
        let violation_bg = pre_commit_violation.clone();
        let server = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                if let Ok((stream, _)) = ssh_listener.accept() {
                    if !committed_bg.load(Ordering::Acquire) {
                        violation_bg.store(true, Ordering::Release);
                    }
                    ssh_conns_bg.fetch_add(1, Ordering::AcqRel);
                    drop(stream);
                }
                if let Ok((mut stream, _)) = dav_listener.accept() {
                    if !committed_bg.load(Ordering::Acquire) {
                        violation_bg.store(true, Ordering::Release);
                    }
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    let _ = stream.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    dav_gets_bg.fetch_add(1, Ordering::AcqRel);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        let mut peer = SettingsRuntime::open_in_dir(root.clone()).unwrap();
        peer.update_settings(|cfg| {
            cfg.external_mcp_enabled = true;
            cfg.extras.insert(
                "systemPrefs".into(),
                serde_json::json!({ "autoUpdateEnabled": true }),
            );
        })
        .unwrap();

        let (app, shell, mut ui) = offline_window(&root);
        app.background_executor.allow_parking();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                // Seed an autoStart port forward pointing to our loopback SSH listener
                let vr = s.vault_runtime.as_mut().unwrap();
                let mut payload = vr.payload().clone();
                payload.hosts.push(Host {
                    id: "pf-host".into(),
                    label: "PF Host".into(),
                    hostname: "127.0.0.1".into(),
                    port: Some(ssh_port),
                    username: "fixture".into(),
                    ..Default::default()
                });
                payload.port_forwarding_rules.push(PortForwardRule {
                    id: "pf-auto".into(),
                    label: "Auto PF".into(),
                    order: None,
                    kind: PortForwardType::Dynamic,
                    local_port: 16660,
                    bind_address: "127.0.0.1".into(),
                    remote_host: None,
                    remote_port: None,
                    host_id: Some("pf-host".into()),
                    auto_start: Some(true),
                    auto_reconnect: Some(false),
                    status: PortForwardStatus::Inactive,
                    error: None,
                    created_at: 1,
                    last_used_at: None,
                    extras: Default::default(),
                });
                vr.replace_payload(payload).unwrap();
                s.vault_subpages.port_forwarding = vr.to_ui_subpages().port_forwarding;
                s.refresh_named_rows();
                s.refresh_forward_hosts();
                s.forward_autostart_pending = true;
                s.sync_runtime
                    .try_lock()
                    .unwrap()
                    .unlock_master_key("synthetic only")
                    .unwrap();
                cloud_connections::remember(
                    &mut peer,
                    s.vault_runtime.as_ref().unwrap(),
                    "webdav",
                    &SyncProviderCredentials {
                        webdav_url: format!("http://127.0.0.1:{dav_port}"),
                        webdav_path: "vault".into(),
                        webdav_username: "fixture".into(),
                        webdav_password: "synthetic".into(),
                        ..Default::default()
                    },
                    Connection::default(),
                )
                .unwrap();
                cx.set_global(LoopbackTimer);
            });
        });

        let pump = |ui: &mut gpui::VisualTestContext| {
            ui.run_until_parked();
            ui.cx
                .background_executor
                .advance_clock(Duration::from_secs(2));
            ui.run_until_parked();
            std::thread::sleep(Duration::from_millis(80));
            ui.run_until_parked();
        };

        // While upgrade_startup::pending() is true, zero services or network requests may start.
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.start_saved_forwards(cx);
                assert!(s.forward_autostart_pending);
            })
        });
        pump(&mut ui);
        assert!(ui.update(|_, cx| shell.read(cx).sidepanel_controller.is_none()));
        assert!(ui.update(|_, cx| shell.read(cx).auto_sync_prefs.is_none()));
        assert!(!netcatty_transport::external_mcp_loopback::shared().is_running());
        assert_eq!(dav_gets.load(Ordering::Acquire), 0);
        assert_eq!(ssh_conns.load(Ordering::Acquire), 0);
        assert!(!pre_commit_violation.load(Ordering::Acquire));

        // Release health gate: saved forwards and cloud sync timer now start cleanly.
        committed.store(true, Ordering::Release);
        commit_or_exit(|| Ok(()), || panic!("commit"));
        assert!(!pending());
        ui.update(|_, cx| shell.update(cx, |s, cx| s.start_saved_forwards(cx)));

        let start = Instant::now();
        while dav_gets.load(Ordering::Acquire) == 0 || ssh_conns.load(Ordering::Acquire) == 0 {
            pump(&mut ui);
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "expected post-commit WebDAV GET ({}) and SSH TCP ({})",
                dav_gets.load(Ordering::Acquire),
                ssh_conns.load(Ordering::Acquire),
            );
        }
        assert!(!pre_commit_violation.load(Ordering::Acquire));

        stop.store(true, Ordering::Release);
        let _ = server.join();
    });
}
