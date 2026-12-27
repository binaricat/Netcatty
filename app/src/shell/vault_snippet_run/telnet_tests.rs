use super::*;
use crate::shell::ui_test_support::{wait, window};
use gpui_kit::test::TestWindowExt;
use std::io::{Read, Write};

#[::core::prelude::v1::test]
fn scoped_telnet_commands_wait_for_login_and_space_nonempty_lines() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    app.background_executor.allow_parking();
    let host = serde_json::from_value(serde_json::json!({
        "id": "fixture", "label": "Fixture", "hostname": "127.0.0.1", "protocol": "telnet",
        "port": port, "telnetPort": port, "telnetUsername": "fixture",
        "telnetPassword": "fixture-pass", "startupCommand": "unexpected"
    }))
    .unwrap();
    let snippet = serde_json::from_value(serde_json::json!({
        "id": "lines", "label": "Lines", "targets": ["fixture"],
        "multiLineRunMode": "lineDelay", "command": "first\r\n \nsecond\nshould-be-cancelled"
    }))
    .unwrap();
    let pane = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|cfg| cfg.terminal_settings.startup_command_delay_ms = 800)
                .unwrap();
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.upsert_host(host).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.run_snippet_snapshot(snippet, cx).unwrap();
            let sid = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            s.workspace_controller.sessions.get_session(&sid).unwrap()
        })
    });
    let mut peer = None;
    wait(&mut ui, "Telnet connected", |ui| {
        if peer.is_none() {
            peer = listener.accept().ok().map(|p| p.0);
        }
        peer.is_some() && ui.read(|cx| pane.read(cx).status == LiveStatus::Connected)
    });
    let mut sock = peer.unwrap();
    sock.set_nonblocking(false).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let silent = |ui: &mut VisualTestContext, sock: &mut std::net::TcpStream, ms| {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(ms));
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(40));
        sock.set_nonblocking(true).unwrap();
        assert!(matches!(sock.peek(&mut [0;1]),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
        sock.set_nonblocking(false).unwrap();
    };
    for (prompt, reply) in [
        ("login: ", "fixture\r\n"),
        ("\r\nPassword: ", "fixture-pass\r\n"),
    ] {
        silent(&mut ui, &mut sock, 1500);
        sock.write_all(prompt.as_bytes()).unwrap();
        let mut bytes = vec![0; reply.len()];
        sock.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, reply.as_bytes());
    }
    silent(&mut ui, &mut sock, 1500);
    sock.write_all(b"\r\nfixture@lab:~$ ").unwrap();
    for line in ["first", "second"] {
        let mut bytes = Vec::new();
        sock.set_nonblocking(true).unwrap();
        wait(&mut ui, "command arrived after login", |_| {
            let mut buf = [0; 64];
            if let Ok(n) = sock.read(&mut buf) {
                bytes.extend_from_slice(&buf[..n]);
            }
            bytes.contains(&b'\r')
        });
        assert_eq!(String::from_utf8(bytes).unwrap().trim_end(), line);
        silent(&mut ui, &mut sock, 400);
    }
    // A real keystroke during the gap must still take over the connection.
    ui.update(|_, cx| {
        pane.read(cx)
            .sink
            .send_user_input(bytes::Bytes::from_static(b"x"), false)
    });
    let mut typed = [0];
    sock.read_exact(&mut typed).unwrap();
    assert_eq!(typed, *b"x");
    silent(&mut ui, &mut sock, 1600);
}
