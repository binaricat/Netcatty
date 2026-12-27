use super::*;
use crate::chrome::remote_desktop_pane as pane;
use crate::shell::ui_test_support::offline_window;

#[::core::prelude::v1::test]
fn rejected_vnc_prompts_once_and_manual_retry_can_drop_saved_username() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let root = tempfile::tempdir().unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: "retry-vnc".into(),
            label: "Local RFB".into(),
            hostname: "127.0.0.1".into(),
            username: "saved".into(),
            port: Some(listener.local_addr().unwrap().port()),
            protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
            ..Default::default()
        })
        .unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        socket.write_all(b"RFB 003.008\n").unwrap();
        socket.read_exact(&mut [0; 12]).unwrap();
        socket.write_all(&[1, 1]).unwrap();
        socket.read_exact(&mut [0]).unwrap();
        let reason = b"Access denied";
        socket.write_all(&1u32.to_be_bytes()).unwrap();
        socket
            .write_all(&(reason.len() as u32).to_be_bytes())
            .unwrap();
        socket.write_all(reason).unwrap();
        listener
    });
    let (mut app, shell, mut ui) = offline_window(root.path());
    app.update(bind_global_keybindings);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-retry-vnc");
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    wait(&mut ui, "authentication prompt", |ui| {
        ui.debug_bounds("rd-auth-submit").is_some()
    });
    ui.read(|cx| {
        assert_eq!(
            crate::ui_bridge::UiInputRegistry::value(
                shell.read(cx).input_owner,
                &format!("rd.auth.{id}.username"),
                cx,
            ),
            "saved"
        )
    });
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    click(&mut ui, "rd-auth-cancel");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-auth-submit").is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(ui.debug_bounds("rd-auth-cancelled").is_some());
    click(&mut ui, "rd-disc-auth-btn");
    assert!(ui.debug_bounds("rd-auth-vnc-username").is_some());
    // Password starts focused. Move backwards through Username to the disclosure button.
    ui.simulate_keystrokes("shift-tab shift-tab enter");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("rd-auth-submit").is_some(),
        "Enter on the username toggle must not connect"
    );
    assert!(ui.debug_bounds("rd-auth-vnc-username").is_none());
    ui.simulate_keystrokes("space");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("rd-auth-vnc-username").is_some(),
        "Space should expand the optional VNC username"
    );
    assert!(pane::peek_runtime_credentials(&id).is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    click(&mut ui, "rd-auth-vnc-user-toggle");
    click(&mut ui, "rd-auth-submit");
    let mut retry = None;
    wait(&mut ui, "explicit retry", |_| {
        retry = listener.accept().ok();
        retry.is_some()
    });
    let (mut socket, _) = retry.unwrap();
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    socket.write_all(b"RFB 003.008\n").unwrap();
    socket.read_exact(&mut [0; 12]).unwrap();
    // ARD takes priority over None even when both fields are empty. Without
    // credentials the client must immediately ask, not wait for an ARD header.
    socket.write_all(&[2, 30, 1]).unwrap();
    let mut choice = [0];
    socket.read_exact(&mut choice).unwrap();
    assert_eq!(choice, [30]);
    wait(&mut ui, "Apple login without credentials", |ui| {
        ui.debug_bounds("rd-auth-submit").is_some()
    });
    assert!(ui.debug_bounds("rd-auth-vnc-username").is_none());
    assert!(pane::peek_runtime_credentials(&id)
        .unwrap()
        .username
        .is_empty());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(socket);
    click(&mut ui, "rd-auth-password-label");
    ui.simulate_input("temporary");
    assert!(ui.read(|cx| crate::ui_bridge::UiInputRegistry::value(
        shell.read(cx).input_owner,
        &format!("rd.auth.{id}.password"),
        cx
    ) == "temporary"));
    click(&mut ui, "rd-auth-submit");
    let mut next = None;
    wait(&mut ui, "explicit second retry", |_| {
        next = listener.accept().ok();
        next.is_some()
    });
    drop(next);
    wait(&mut ui, "disconnect", |ui| {
        ui.debug_bounds("rd-disc-auth-btn").is_some()
    });
    assert!(ui.debug_bounds("rd-auth-cancelled").is_none());
    assert!(
        ui.debug_bounds("rd-auth-submit").is_none(),
        "EOF is not a credential rejection"
    );
    assert!(pane::peek_runtime_credentials(&id)
        .unwrap()
        .username
        .is_empty());
    assert_eq!(ui.read(|cx| shell.read(cx).active_tab_id.clone()), id);
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .find_domain_host("retry-vnc")
            .unwrap()
            .username
            .clone()),
        "saved"
    );
}
