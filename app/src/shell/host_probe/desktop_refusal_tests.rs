use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[::core::prelude::v1::test]
fn rdp_editor_test_displays_nla_requirement_without_logging_in() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Rdp, w, cx);
            for (field, value) in [
                (&s.aside_label_input, "RDP fixture"),
                (&s.aside_hostname_input, "127.0.0.1"),
                (&s.aside_port_input, &port),
                (&s.aside_password_input, "fixture-only"),
            ] {
                field.update(cx, |input, cx| input.set_value(value, w, cx));
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let mut request = [0; 19];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(&request[..4], &[3, 0, 0, 19]);
        socket
            .write_all(&[3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 3, 0, 8, 0, 5, 0, 0, 0])
            .unwrap();
        assert_eq!(socket.read(&mut [0]).unwrap(), 0);
    });
    click(&mut ui, "host-aside-test-btn");
    let started = Instant::now();
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if let Some(error) = ui.read(|cx| {
            shell
                .read(cx)
                .host_probe
                .as_ref()?
                .report
                .as_ref()?
                .error
                .clone()
        }) {
            assert!(error.contains("HYBRID_REQUIRED_BY_SERVER"), "{error}");
            assert!(error.contains("NLA / CredSSP"), "{error}");
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ui
        .debug_bounds("terminal-connection-status-disconnected")
        .is_some());
    assert!(ui.debug_bounds("rd-auth-submit").is_none());
    server.join().unwrap();
}
