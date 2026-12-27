use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::settings::SessionRestoreTab;
use serde_json::{json, Value};

fn tab(protocol: &str, config: Value, port: Option<u16>) -> Value {
    json!({
        "tabId":protocol, "hostId":"lab", "title":"Lab", "protocol":protocol,
        "networkTarget":{"hostname":"old.invalid","username":"guest","port":port},
        "desktopCompanion":{(protocol):config}, "requireFreshConnection":true
    })
}

#[::core::prelude::v1::test]
fn desktop_companion_boot_preserves_ssh_route_overlay_and_safe_deleted_fallback() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("session-restore.json");
    let saved = json!({
        "savedAtMs":10, "activeTabId":"vault",
        "tabs":[
            tab("rdp",json!({"width":1440,"port":3388,"username":"desktop",
                "tunnelViaHostSsh":true,"tunnelTargetHost":"internal.invalid","localDrives":["secret"],
                "password":"secret","sharedFolders":["secret"]}),Some(3399)),
            tab("vnc",json!({"port":5907,"sharedSession":false,"viewOnly":true,
                "tunnelViaHostSsh":false,"password":"secret"}),None)
        ]
    });
    std::fs::write(&path, saved.to_string()).unwrap();
    let host: Host = serde_json::from_value(json!({
        "id":"lab","label":"Lab","protocol":"ssh","hostname":"current.invalid",
        "username":"operator","port":2222,"os":"linux","tags":[],
        "rdpConfig":{"width":800,"height":900,"port":3387,"enabled":true},
        "vncConfig":{"port":5999,"enabled":true,"viewOnly":false,"quality":5}
    }))
    .unwrap();
    let mut vault =
        crate::runtime::vault_runtime::VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(host).unwrap();
    drop(vault);
    for present in [true, false] {
        let (_app, shell, mut ui) = offline_window(root.path());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                assert_eq!(s.active_tab_id, VAULT_TAB_ID);
                for (id, port) in [("rdp", 3399), ("vnc", 5907)] {
                    let tab = s.tabs.iter().find(|t| t.id == id).unwrap();
                    assert!(!s.desktop_targets[id].allow_ssh_reuse());
                    assert!(s.rdp_vnc_controller.snapshot(id).is_none());
                    assert_eq!(s.remote_desktop_companion_sftp_for_tab(tab), present);
                    let (entry, source) = s.desktop_hosts(tab).unwrap();
                    let host = source.unwrap();
                    let ep = endpoint(tab.kind, &entry, Some(&host), &[], |_| None, || None);
                    assert_eq!(ep.port, port);
                    assert!(ep.password.is_none());
                    if present {
                        assert_eq!(entry.protocol, HostProtocol::Ssh);
                        assert_eq!(host.port, Some(2222));
                        assert_eq!(host.username, "operator");
                        if id == "rdp" {
                            assert!(ep.tunnel);
                            assert_eq!(ep.host, "internal.invalid");
                            assert_eq!(ep.username, "desktop");
                            let c = host.rdp_config.unwrap();
                            assert_eq!((c.width, c.height), (Some(1440), Some(900)));
                        } else {
                            assert!(!ep.tunnel);
                            assert_eq!(ep.host, "current.invalid");
                            let c = host.vnc_config.unwrap();
                            assert_eq!(
                                (c.quality, c.view_only, c.shared_session),
                                (Some(5), Some(true), Some(false))
                            );
                        }
                    } else {
                        assert!(!ep.tunnel);
                        assert_eq!(ep.host, "old.invalid");
                        assert_eq!(entry.protocol.as_str(), id);
                        assert_eq!(ep.username, "guest");
                    }
                }
                // Materialize the close/reopen snapshot without starting a desktop.
                use netcatty_domain::closed_tab_history::{
                    materialize_closed_tab_entry, ReopenClosedTabMaterialized,
                };
                s.record_closed_tab_history("rdp", cx);
                let ReopenClosedTabMaterialized::Session { session, .. } =
                    materialize_closed_tab_entry(
                        s.closed_tab_history.pop().unwrap(),
                        Default::default(),
                    )
                    .unwrap()
                else {
                    panic!("expected a desktop session")
                };
                let reopened = DesktopSessionTarget::restore_clone(&session).unwrap();
                assert!(reopened.is_companion());
                assert_eq!(reopened.clone_source().unwrap().target.port, Some(3399));
                s.persist_session_tabs(cx);
                if present {
                    s.delete_hosts_by_id(&["lab".into()]).unwrap();
                }
            });
        });
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("secret"));
        assert_eq!(raw.matches("desktopCompanion").count(), 2);
    }
}

#[::core::prelude::v1::test]
fn desktop_companion_live_snapshot_and_missing_port_use_protocol_defaults() {
    for (protocol, kind, default) in [
        ("rdp", WorkTabKind::Rdp, 3389),
        ("vnc", WorkTabKind::Vnc, 5900),
    ] {
        let data: SessionRestoreTab =
            serde_json::from_value(tab(protocol, json!({}), None)).unwrap();
        let t = DesktopSessionTarget::restore_clone(&data).unwrap();
        let tab = WorkTabItem {
            id: protocol.into(),
            title: "Lab".into(),
            kind,
            distro: None,
            host_id: Some("lab".into()),
            address: None,
            status: SessionStatus::Disconnected,
        };
        let host = t.resolve(&tab, "lab", None).unwrap();
        assert_eq!(host.port, Some(default));
        let mut host = host;
        host.protocol = Some(crate::runtime::vault_runtime::ui_proto_to_domain(
            HostProtocol::Ssh,
        ));
        let entry = crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let original = DesktopSessionTarget::new(&entry, default, kind, Some(&host));
        assert_eq!(
            original
                .clone_source()
                .unwrap()
                .companion
                .unwrap()
                .protocol(),
            protocol
        );
    }
}
