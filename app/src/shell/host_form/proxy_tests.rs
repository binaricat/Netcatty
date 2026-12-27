use super::super::ui_test_support::{click, scroll_click, window};
use super::*;
use base64::Engine;
use gpui_kit::test::TestWindowExt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};

fn forward_to_ssh_fixture(mut client: TcpStream, mut remote: TcpStream) {
    let mut remote_write = remote.try_clone().unwrap();
    let mut client_read = client.try_clone().unwrap();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut client_read, &mut remote_write);
        let _ = remote_write.shutdown(Shutdown::Write);
    });
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut remote, &mut client);
        let _ = client.shutdown(Shutdown::Write);
    });
}

fn read_short_field(stream: &mut TcpStream) -> Vec<u8> {
    let mut length = [0];
    stream.read_exact(&mut length).unwrap();
    let mut value = vec![0; length[0] as usize];
    stream.read_exact(&mut value).unwrap();
    value
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated SSH server on loopback 22222"]
fn saved_host_proxy_picker_uses_only_selected_local_http_proxy_and_keychain_identity() {
    let listen = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listen.local_addr().unwrap().port();
    let (report, requests) = std::sync::mpsc::channel();
    let proxy_password = uuid::Uuid::new_v4().to_string();
    let auth =
        base64::engine::general_purpose::STANDARD.encode(format!("proxy-test:{proxy_password}"));
    std::thread::spawn(move || {
        for client in listen.incoming().take(2) {
            let mut client = client.unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(client.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut authorized = false;
            for line in reader.lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("proxy-authorization") {
                        authorized = value.trim() == format!("Basic {auth}");
                    }
                }
            }
            report.send((first.trim().to_owned(), authorized)).unwrap();
            if !authorized {
                client
                    .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                    .unwrap();
                continue;
            }
            // A controlled test hostname can reach SSH only via this listener.
            let remote = TcpStream::connect(("127.0.0.1", 22222)).unwrap();
            client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
            forward_to_ssh_fixture(client, remote);
        }
    });
    let socks = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let socks_port = socks.local_addr().unwrap().port();
    let socks_phrase = proxy_password.clone();
    let (socks_result, socks_events) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for connection in socks.incoming().take(2) {
            let mut client = connection.unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut version = [0];
            client.read_exact(&mut version).unwrap();
            assert_eq!(version, [5]);
            assert!(read_short_field(&mut client).contains(&2));
            client.write_all(&[5, 2]).unwrap();
            client.read_exact(&mut version).unwrap();
            let user = read_short_field(&mut client);
            let credential = read_short_field(&mut client);
            let ok =
                version == [1] && user == b"proxy-test" && credential == socks_phrase.as_bytes();
            client.write_all(&[1, if ok { 0 } else { 1 }]).unwrap();
            if !ok {
                return;
            }
            let mut request = [0; 4];
            client.read_exact(&mut request).unwrap();
            assert_eq!(request, [5, 1, 0, 3]);
            let destination = String::from_utf8(read_short_field(&mut client)).unwrap();
            let mut port = [0; 2];
            client.read_exact(&mut port).unwrap();
            assert_eq!(destination, "host-proxy-fixture.invalid");
            assert_eq!(u16::from_be_bytes(port), 22222);
            let remote = TcpStream::connect(("127.0.0.1", 22222)).unwrap();
            client.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).unwrap();
            socks_result.send(()).unwrap();
            forward_to_ssh_fixture(client, remote);
        }
    });
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();let mut payload=vault.payload().clone();
        payload.proxy_profiles.push(serde_json::from_value(serde_json::json!({
            "id":"proxy-fixture","label":"Loopback relay","createdAt":1,
            "config":{"type":"http","host":"127.0.0.1","port":port,"identityId":"proxy-login"}
        })).unwrap());
        payload.identities.push(serde_json::from_value(serde_json::json!({
            "id":"proxy-login","label":"Relay login","username":"proxy-test","password":proxy_password,
            "authMethod":"password","created":1
        })).unwrap());
        let host=Host{id:"proxy-target".into(),label:"SSH through selected relay".into(),hostname:"host-proxy-fixture.invalid".into(),
            username:"testuser".into(),port:Some(22222),auth_method:Some(HostAuthMethod::Password),password:Some(std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap()),save_password:Some(true),..Default::default()};
        payload.hosts.push(host.clone());vault.replace_payload(payload).unwrap();
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"");
        s.open_edit_host_aside(&host.id,w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    for mode in ["profile", "http", "socks"] {
        let manual = mode != "profile";
        let selected_port = if mode == "socks" { socks_port } else { port };
        scroll_click(&mut ui, "host-aside-open-proxy");
        click(&mut ui, "host-proxy-source");
        click(&mut ui, "host-proxy-source");
        assert!(ui.debug_bounds("host-proxy-source-list-option-2").is_none());
        click(&mut ui, "host-proxy-source");
        if manual {
            click(&mut ui, "host-proxy-source-list-option-1");
            if mode == "socks" {
                click(&mut ui, "host-proxy-type");
                click(&mut ui, "host-proxy-type-list-option-1");
            }
            ui.update(|w, cx| {
                for (k, v) in [
                    (KEY_SUB_PROXY_HOST, "127.0.0.1".to_string()),
                    (KEY_SUB_PROXY_PORT, selected_port.to_string()),
                ] {
                    UiInputRegistry::set_value(k, &v, w, cx);
                }
                w.render_frame(cx);
            });
            scroll_click(&mut ui, "host-proxy-credentials");
            click(&mut ui, "host-proxy-credentials-list-option-1");
        } else {
            let option_bounds = ui.debug_bounds("host-proxy-source-list-option-2").unwrap();
            let viewport = ui.update(|w, _| w.viewport_size());
            assert!(
                option_bounds.size.width > px(20.)
                    && option_bounds.center().y <= viewport.height
                    && option_bounds.center().x < viewport.width,
                "Option outside viewport {option_bounds:?}, {viewport:?}"
            );
            click(&mut ui, "host-proxy-source-list-option-2");
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let (kind, id) = ui.update(|window, cx| {
                let state = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
                (state.proxy_kind, state.proxy_profile_id)
            });
            assert_eq!(
                kind, "Profile",
                "selected profile is {id:?} at {option_bounds:?}, viewport {viewport:?}"
            );
            assert_eq!(id.as_deref(), Some("proxy-fixture"));
            assert!(ui.debug_bounds("host-proxy-profile-summary").is_some());
        }
        click(&mut ui, "host-proxy-save");
        click(&mut ui, "host-aside-save-check");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let saved = s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host("proxy-target")
                    .unwrap();
                if manual {
                    let config = saved.proxy_config.as_ref().unwrap();
                    assert_eq!(config.identity_id.as_deref(), Some("proxy-login"));
                    assert!(config.username.is_none() && config.password.is_none());
                    assert_eq!(config.port, selected_port);
                    assert_eq!(
                        config.kind,
                        if mode == "socks" {
                            ProxyType::Socks5
                        } else {
                            ProxyType::Http
                        }
                    );
                    assert!(saved.proxy_profile_id.is_none());
                } else {
                    assert_eq!(saved.proxy_profile_id.as_deref(), Some("proxy-fixture"));
                    assert!(saved.proxy_config.is_none());
                }
                s.open_edit_host_aside("proxy-target", w, cx);
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "host-aside-test-btn");
        let started = Instant::now();
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui
                .debug_bounds(add_key)
                .is_some()
            {
                click(&mut ui, add_key);
            }
            let report = ui.update(|_, cx| {
                shell
                    .read(cx)
                    .host_probe
                    .as_ref()
                    .and_then(|p| p.report.clone())
            });
            if let Some(result) = report {
                assert!(result.ok, "{:?}", result.error);
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "The actual SSH test did not finish"
            );
            std::thread::sleep(Duration::from_millis(15));
        }
        if mode == "socks" {
            socks_events.recv_timeout(Duration::from_secs(1)).unwrap();
        } else {
            assert_eq!(
                requests.recv_timeout(Duration::from_secs(1)).unwrap(),
                (
                    "CONNECT host-proxy-fixture.invalid:22222 HTTP/1.1".into(),
                    true
                )
            );
        }
        click(&mut ui, close_dialog);
        if mode == "socks" {
            let term = ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.set_vault_aside(None);
                    s.handle_vault_action(VaultAction::ActivateHost("proxy-target".into()), w, cx);
                    let id = s
                        .workspace_controller
                        .focused_session_id(&s.active_tab_id, cx)
                        .unwrap();
                    s.workspace_controller.sessions.get_session(&id).unwrap()
                })
            });
            let start = Instant::now();
            let mut sent = false;
            loop {
                ui.run_until_parked();
                if ui.update(|_, cx| {
                    term.update(cx, |terminal, cx| {
                        if !sent
                            && terminal.status
                                == netcatty_terminal::backend::SessionStatus::Connected
                        {
                            terminal.send_input(
                                bytes::Bytes::from_static(
                                    b"printf 'relay-output-%d\\n' $((123+321))\r",
                                ),
                                cx,
                            );
                            sent = true;
                        }
                        terminal
                            .screen_snapshot_text(200)
                            .contains("relay-output-444")
                    })
                }) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(20));
            }
            socks_events.recv_timeout(Duration::from_secs(1)).unwrap();
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.active_tab_id = "vault".into();
                    s.open_edit_host_aside("proxy-target", w, cx);
                })
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
    }
    scroll_click(&mut ui, "host-aside-open-proxy");
    click(&mut ui, "host-proxy-source");
    click(&mut ui, "host-proxy-source-list-option-0");
    click(&mut ui, "host-proxy-save");
    click(&mut ui, "host-aside-save-check");
    ui.update(|_, cx| {
        let host = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .find_domain_host("proxy-target")
            .unwrap();
        assert_eq!(host.direct_proxy, Some(true));
        assert!(host.proxy_config.is_none() && host.proxy_profile_id.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn host_proxy_edits_inherit_remove_and_validate_real_panel() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();let mut payload=vault.payload().clone();
        for (id,identity) in [("group-relay",None),("stale-account",Some("removed"))] {
            payload.proxy_profiles.push(serde_json::from_value(serde_json::json!({
                "id":id,"label":id,"createdAt":1,"config":{"type":"http","host":"group-relay.invalid","port":8080,"identityId":identity}
            })).unwrap());
        }
        payload.group_configs.push(serde_json::from_value(serde_json::json!({"path":"Team","proxyProfileId":"group-relay"})).unwrap());
        let host=Host{id:"inherit-proxy".into(),label:"Inherited relay".into(),hostname:"host.invalid".into(),group:Some("Team".into()),..Default::default()};
        payload.hosts.push(host.clone());vault.replace_payload(payload).unwrap();
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"Team");
        s.open_edit_host_aside(&host.id,w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "host-aside-open-proxy");
    assert!(ui.debug_bounds("host-proxy-profile-summary").is_some());
    assert!(ui.debug_bounds("host-proxy-remove").is_none());
    click(&mut ui, "host-proxy-source");
    ui.simulate_keystrokes("end enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("host-proxy-issue-hostDetails.proxyPanel.missingIdentity")
        .is_some());
    click(&mut ui, "host-proxy-save");
    click(&mut ui, "host-details-sub-panel-back");
    assert!(ui.debug_bounds("host-proxy-source").is_some());
    click(&mut ui, "host-proxy-source");
    click(&mut ui, "host-proxy-source-list-option-1");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_SUB_PROXY_HOST, "temporary.invalid", w, cx);
        UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "65536", w, cx);
        w.render_frame(cx);
    });
    assert!(ui
        .debug_bounds("host-proxy-issue-proxyProfiles.error.port")
        .is_some());
    click(&mut ui, "host-details-sub-panel-back");
    assert!(ui.debug_bounds("host-proxy-type").is_some());
    scroll_click(&mut ui, "host-proxy-remove");
    assert!(ui.debug_bounds("host-proxy-profile-summary").is_some());
    assert!(ui.debug_bounds("host-proxy-remove").is_none());
    click(&mut ui, "host-proxy-save");
    click(&mut ui, "host-aside-save-check");
    ui.update(|_, cx| {
        let saved = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .find_domain_host("inherit-proxy")
            .unwrap();
        assert!(
            saved.proxy_config.is_none()
                && saved.proxy_profile_id.is_none()
                && saved.direct_proxy.is_none()
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn host_proxy_password_rotation_and_clear_replace_the_saved_secret() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let host = Host {
            id: "relay-rotation".into(),
            hostname: "host.invalid".into(),
            label: "Relay rotation".into(),
            proxy_config: Some(serde_json::from_value(serde_json::json!({
                "type":"socks5","host":"relay.invalid","port":1080,
                "username":"account","password":"first","customField":"preserved"
            })).unwrap()),
            ..Default::default()
        };
        s.vault_runtime.as_mut().unwrap().save_edited_host(host.clone(), None).unwrap();
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        for (before, edit) in [("first", Some("second")), ("second", None), ("second", Some(""))] {
            s.open_edit_host_aside(&host.id, w, cx);
            assert_eq!(UiInputRegistry::value(s.input_owner, KEY_SUB_PROXY_PASS, cx), before);
            if let Some(value) = edit {
                UiInputRegistry::set_value(KEY_SUB_PROXY_PASS, value, w, cx);
                let draft = s.connection_test_host(cx).unwrap().proxy_config.unwrap();
                assert!(!draft.extras.contains_key("gpuiHostProxyPassword"));
                assert_eq!(draft.password.as_deref().unwrap_or_default(), value);
            }
            s.save_host_form(cx).unwrap();
            let disk = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let proxy = disk.find_domain_host(&host.id).unwrap().proxy_config.as_ref().unwrap();
            assert!(proxy.password.is_none());
            assert_eq!(proxy.extras["customField"], "preserved");
            let expected = Some(edit.unwrap_or(before)).filter(|s| !s.is_empty());
            assert_eq!(disk.host_proxy_password(&host.id, proxy).unwrap().as_deref(), expected);
            assert_eq!(disk.load_secret("host:proxy-password:relay-rotation").unwrap().as_deref(), expected);
        }
    }));
    app.quit();
}
