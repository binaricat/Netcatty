use super::*;
use crate::chrome::vault::aside::{
    KEY_HOST_AUTH_TIMEOUT, KEY_HOST_CONNECT_TIMEOUT, KEY_VNC_PORT, KEY_VNC_TARGET,
};
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostChainConfig};
use netcatty_transport::{SshAuthMethod, SshKeyMaterial};
use std::time::Duration;

#[::core::prelude::v1::test]
fn password_probe_excludes_fallback_files_but_preserves_selected_keys_and_jumps() {
    let mut cfg = SshConnectConfig {
        auth_method: SshAuthMethod::Auto,
        password: Some("synthetic".into()),
        use_ssh_agent: true,
        identity_agent: Some("mock-agent".into()),
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "fallback".into(),
            private_key_path: Some("no-such-file".into()),
            private_key_pem: None,
            passphrase: None,
            certificate_openssh: None,
        }],
        jump_chain: vec![SshConnectConfig {
            connect_timeout_secs: 30,
            auth_timeout_secs: 90,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut selected = cfg.clone();
    selected.keys[0].key_id = Some("selected".into());
    prepare_ssh_test_target(&mut selected);
    assert_eq!(selected.auth_method, SshAuthMethod::Auto);
    assert!(selected.use_ssh_agent);
    assert_eq!(selected.keys.len(), 1);
    let mut empty = cfg.clone();
    empty.password = None;
    prepare_ssh_test_target(&mut empty);
    assert_eq!(empty.auth_method, SshAuthMethod::Auto);
    assert_eq!(empty.keys.len(), 1);
    prepare_ssh_test_target(&mut cfg);
    assert_eq!(cfg.auth_method, SshAuthMethod::Password);
    assert!(cfg.keys.is_empty() && !cfg.use_ssh_agent && cfg.identity_agent.is_none());
    assert_eq!(
        ssh_handshake_budget(&cfg),
        Duration::from_secs(120 + 8 + 15)
    );
}

#[::core::prelude::v1::test]
fn desktop_probe_counts_top_level_jumps_and_shortens_only_the_companion() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for (id, tcp, auth) in [("a", 10, 24), ("b", 6, 21), ("destination", 61, 200)] {
                vault
                    .upsert_host(Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        ssh_tcp_connect_timeout_seconds: Some(tcp),
                        ssh_auth_ready_timeout_seconds: Some(auth),
                        host_chain: (id == "destination").then(|| HostChainConfig {
                            host_ids: vec!["a".into(), "b".into()],
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                    .unwrap();
            }
            s.refresh_named_rows();
            let entry = s.host_by_id("destination").unwrap().clone();
            for (probe, tunnel, seconds) in
                [(true, false, 61), (true, true, 23), (false, true, 322)]
            {
                let token = probe.then(tokio_util::sync::CancellationToken::new);
                let (budget, unused_route) =
                    s.file_route_with_probe("test", &entry, tunnel, false, None, token, cx);
                drop(unused_route);
                assert_eq!(budget, Duration::from_secs(seconds));
            }
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn vnc_test_button_uses_short_ssh_timeout_without_changing_form() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            for (input, value) in [
                (&s.aside_hostname_input, "127.0.0.1"),
                (&s.aside_port_input, port.as_str()),
                (&s.aside_username_input, "local"),
                (&s.aside_password_input, "fixture"),
            ] {
                input.update(cx, |field, cx| field.set_value(value, w, cx));
            }
            HostAsideInteractiveState::update(w.window_handle().window_id(), cx, |draft| {
                draft.companion_vnc = true;
                draft.vnc_tunnel = true;
                draft.login_method = "Password";
            });
            for (key, value) in [
                (KEY_VNC_TARGET, "127.0.0.1"),
                (KEY_VNC_PORT, "5900"),
                (KEY_HOST_CONNECT_TIMEOUT, "61"),
                (KEY_HOST_AUTH_TIMEOUT, "200"),
            ] {
                UiInputRegistry::set_value(key, value, w, cx);
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "host-aside-protocol-bar-vnc");
    click(&mut ui, "host-aside-test-btn");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let socket = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "missing local SSH dial"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let probe = s.host_probe.as_ref().unwrap();
            assert_eq!(probe.protocol, HostProtocol::Vnc);
            assert_eq!(probe.timeout, Duration::from_secs(41));
            s.cancel_host_probe();
            let host = s.host_form_value(cx).unwrap();
            assert_eq!(host.ssh_tcp_connect_timeout_seconds, Some(61));
            assert_eq!(host.ssh_auth_ready_timeout_seconds, Some(200));
        })
    });
    drop(socket);
    app.quit();
}
