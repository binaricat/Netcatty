use super::*;
use crate::shell::ui_test_support::{click, offline_window, scroll_click};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod};

#[::core::prelude::v1::test]
fn host_probe_clear_and_retry_never_restore_a_saved_password() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let id = "only-local";
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = Host {
                id: id.into(),
                label: "Test account".into(),
                hostname: "127.0.0.1".into(),
                username: "fixture".into(),
                port: Some(listener.local_addr().unwrap().port()),
                auth_method: Some(HostAuthMethod::Password),
                ..Default::default()
            };
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(serde_json::json!([{
                "id":"relay-user","username":"selected","label":"Fixture identity",
                "password":"identity-only","created":1,"authMethod":"password"
            }]))
            .unwrap();
            vault.replace_payload(data).unwrap();
            vault
                .save_host_form_with_password(host, Some("saved-only".into()))
                .unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside(id, w, cx);
            assert!(s.aside_password_input.read(cx).value().as_str() == "saved-only");
            w.focus(&s.aside_password_input.read(cx).focus_handle(cx), cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-aside-test-btn");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let socket = loop {
        if let Ok((socket, _)) = listener.accept() {
            break socket;
        }
        assert!(std::time::Instant::now() < deadline, "no loopback probe");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let check = |s: &NetcattyShell| {
                let probe = s.host_probe.as_ref().unwrap();
                let (host, config) = probe.ssh_draft.as_ref().unwrap();
                assert!(config.password.is_none());
                assert!(!host.extras.contains_key("gpuiHostPassword"));
                assert!(probe.logs.iter().all(|line| !line.contains("saved-only")));
                probe.source.clone()
            };
            let retry = check(s);
            s.launch_host_probe(retry, HostProtocol::Ssh, cx);
            check(s);
            s.cancel_host_probe();
            assert!(s.quick_session_password("", id).as_deref() == Some("saved-only"));
            s.aside_password_input
                .update(cx, |field, cx| field.set_value(" draft only ", w, cx));
            cx.notify();
        });
        w.render_frame(cx);
    });
    drop(socket);
    click(&mut ui, "host-aside-test-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let (_, config) = s.host_probe.as_ref().unwrap().ssh_draft.as_ref().unwrap();
            assert!(config.password.as_deref() == Some(" draft only "));
            s.cancel_host_probe();
            cx.notify();
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-login-username-chevron");
    click(&mut ui, "host-login-username-opt-0");
    click(&mut ui, "host-aside-test-btn");
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let (_, config) = s.host_probe.as_ref().unwrap().ssh_draft.as_ref().unwrap();
            assert_eq!(config.username, "selected");
            assert!(config.password.as_deref() == Some("identity-only"));
            assert!(s.quick_session_password("", id).as_deref() == Some("saved-only"));
            s.cancel_host_probe();
        })
    });
    app.quit();
}
