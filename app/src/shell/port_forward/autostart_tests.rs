use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::Host;
use netcatty_transport::types::PortForwardStatus;
use serde_json::json;

fn host(id: &str) -> Host {
    Host {
        id: id.into(),
        label: id.into(),
        hostname: "127.0.0.1".into(),
        username: "fixture".into(),
        ..Default::default()
    }
}

#[test]
fn launch_marks_only_unready_auto_rules_and_never_registers_a_tunnel() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.hosts = vec![host("proxy"), host("identity"), host("manual")];
            for h in &mut p.hosts {
                h.port = Some(listener.local_addr().unwrap().port());
            }
            p.hosts[0].proxy_profile_id = Some("absent".into());
            p.hosts[1].identity_id = Some("absent".into());
            p.port_forwarding_rules = p
                .hosts
                .iter()
                .enumerate()
                .map(|(n, h)| {
                    serde_json::from_value(
                        json!({"id":h.id,"type":"dynamic","label":h.label,"bindAddress":"127.0.0.1",
                "hostId":h.id,"localPort":16660+n,"createdAt":1,"autoStart":n<2}),
                    )
                    .unwrap()
                })
                .collect();
            vault.replace_payload(p).unwrap();
            s.vault_subpages.port_forwarding = vault.to_ui_subpages().port_forwarding;
            s.refresh_named_rows();
            s.refresh_forward_hosts();
            s.forward_autostart_pending = true;
            s.app_locked = true;
            s.start_saved_forwards(cx);
            assert!(s.forward_autostart_pending);
            assert!(s.vault_subpages.port_forwarding.live.is_empty());
            s.app_locked = false;
            s.start_saved_forwards(cx);
            assert!(!s.forward_autostart_pending);
            let pf = &s.vault_subpages.port_forwarding;
            assert_eq!(pf.live.len(), 2);
            for (id, error) in [
                ("proxy", "Proxy or jump host configuration is not ready"),
                ("identity", "Host authentication configuration is not ready"),
            ] {
                let row = &pf.live[id];
                assert_eq!(row.status, PortForwardStatus::Error);
                assert_eq!(row.error.as_deref(), Some(error));
                assert!(s.saved_forwards.read(cx).service.rule_state(id).is_none());
            }
            assert!(!pf.live.contains_key("manual"));
            assert!(pf.rules.iter().take(2).all(|r| r.auto_start));
        })
    });
    ui.run_until_parked();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn tunnels_use_the_saved_ssh_endpoint_of_mosh_and_et_hosts() {
    use netcatty_domain::models::{BuiltInHostProtocol, HostProtocol as Stored};
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.hosts = vec![host("mosh"), host("et"), host("jump"), host("telnet")];
            p.hosts[0].protocol = Some(Stored::BuiltIn(BuiltInHostProtocol::Mosh));
            p.hosts[1].protocol = Some(Stored::BuiltIn(BuiltInHostProtocol::Et));
            p.hosts[1].et_port = Some(2999);
            p.hosts[2].port = Some(2244);
            p.hosts[3].protocol = Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet));
            for target in &mut p.hosts[..2] {
                target.port = Some(2468);
                target.host_chain =
                    Some(serde_json::from_value(json!({"hostIds":["jump"]})).unwrap());
            }
            vault.replace_payload(p).unwrap();
            s.refresh_named_rows();
            s.refresh_forward_hosts();
            for id in ["mosh", "et"] {
                let entry = s.host_by_id(id).unwrap();
                let config = s.forward_host_config(entry).unwrap();
                assert_eq!(config.port, 2468);
                assert_eq!(config.vault_host_id.as_deref(), Some(id));
                assert_eq!(config.jump_chain.len(), 1);
                assert_eq!(config.jump_chain[0].port, 2244);
                assert_eq!(config.username, "fixture");
            }
            assert!(s
                .forward_host_config(s.host_by_id("telnet").unwrap())
                .is_none());
        })
    });
}

#[test]
fn incomplete_forward_destinations_survive_save_without_starting_a_tunnel() {
    let temp = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(temp.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = vec![host("relay")];
            payload.port_forwarding_rules = [
                ("ipv6", "local", Some("2001:db8::42"), None),
                ("port", "remote", None, Some(5432)),
                ("blank", "local", None, None),
                ("socks", "dynamic", Some(""), None),
                ("complete", "remote", Some("2001:db8::42"), Some(5432)),
            ].into_iter().enumerate().map(|(index, (id, kind, address, port))| {
                serde_json::from_value(json!({
                    "id":id, "label":id, "type":kind, "localPort":15000 + index,
                    "hostId":"relay", "bindAddress":"127.0.0.1", "createdAt":1,
                    "remoteHost":address, "remotePort":port,
                })).unwrap()
            }).collect();
            vault.replace_payload(payload).unwrap();
            let pages = vault.to_ui_subpages();
            let rules = &pages.port_forwarding.rules;
            let rule = |id: &str| rules.iter().find(|r| r.id == id).unwrap();
            assert_eq!(rule("ipv6").destination(), (Some("2001:db8::42".into()), None));
            assert_eq!(rule("port").destination(), (None, Some(5432)));
            assert_eq!(rule("blank").destination(), (None, None));
            assert_eq!(rule("complete").destination(), (Some("2001:db8::42".into()), Some(5432)));
            let expected = vault.payload().port_forwarding_rules.clone();
            vault.sync_from_ui_subpages(&pages).unwrap();
            let reopened = vault.reopen().unwrap();
            for old in expected {
                let saved = reopened.payload().port_forwarding_rules.iter()
                    .find(|r| r.id == old.id).unwrap();
                assert_eq!(saved.remote_host, old.remote_host);
                assert_eq!(saved.remote_port, old.remote_port);
                assert_eq!(saved.auto_start, old.auto_start);
            }
            s.vault_subpages.port_forwarding = pages.port_forwarding;
            s.refresh_named_rows();
            s.refresh_forward_hosts();
            for id in ["ipv6", "port", "blank"] {
                assert!(matches!(s.begin_forward(id, cx), super::ForwardStart::Failed));
                let live = &s.vault_subpages.port_forwarding.live[id];
                assert_eq!(live.status, PortForwardStatus::Error);
                assert!(live.error.as_deref().unwrap().contains("destination address"));
                assert!(s.saved_forwards.read(cx).service.rule_state(id).is_none());
            }
        })
    });
}
