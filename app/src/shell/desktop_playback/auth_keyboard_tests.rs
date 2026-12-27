use super::*;
use crate::chrome::remote_desktop_pane as pane;
use crate::shell::ui_test_support::offline_window;
use crate::ui_bridge::UiInputRegistry;

#[::core::prelude::v1::test]
fn desktop_auth_keyboard_cancels_and_submits_the_temporary_credentials() {
    exercise_rdp_prompt("kbd-rdp", "vault-host-card-kbd-rdp", "tab enter", "enter");
}

#[::core::prelude::v1::test]
fn desktop_auth_keyboard_activates_cancel_and_connect_with_space() {
    exercise_rdp_prompt(
        "kbd-rdp-space",
        "vault-host-card-kbd-rdp-space",
        "tab tab shift-tab space",
        "tab tab space",
    );
}

fn exercise_rdp_prompt(host_id: &str, card: &'static str, cancel: &str, submit: &str) {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: host_id.into(),
            hostname: "127.0.0.1".into(),
            label: "Keyboard".into(),
            port: Some(listener.local_addr().unwrap().port()),
            protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
            ..Default::default()
        })
        .unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    app.update(bind_global_keybindings);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, card);
    let (id, owner) = ui.read(|cx| {
        (
            shell.read(cx).active_tab_id.clone(),
            shell.read(cx).input_owner,
        )
    });
    let auth_field = |field: &str| format!("rd.auth.{id}.{field}");
    let field_value = |ui: &mut VisualTestContext, field: &str| {
        ui.read(|cx| UiInputRegistry::value(owner, &auth_field(field), cx))
    };
    ui.simulate_input("discard");
    assert_eq!(field_value(&mut ui, "username"), "discard");
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("rd-auth-submit").is_none(),
        "escape must cancel"
    );
    assert!(!ui.read(|cx| UiInputRegistry::contains(owner, &auth_field("password"), cx)));
    assert!(pane::peek_runtime_credentials(&id).is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    click(&mut ui, "rd-disc-reconnect-btn");
    assert!(
        ui.debug_bounds("rd-auth-submit").is_some(),
        "explicit reconnect must prompt for missing RDP credentials"
    );
    assert!(field_value(&mut ui, "username").is_empty());
    ui.simulate_input("discard");
    ui.simulate_keystrokes("tab tab");
    ui.simulate_input("temporary");
    ui.simulate_keystrokes(cancel);
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("rd-auth-cancelled").is_some(),
        "Activating Cancel must dismiss the prompt"
    );
    assert!(!ui.read(|cx| UiInputRegistry::contains(owner, &auth_field("password"), cx)));
    assert!(pane::peek_runtime_credentials(&id).is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    click(&mut ui, "rd-disc-auth-btn");
    ui.simulate_keystrokes("enter");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("rd-auth-submit").is_some());
    ui.simulate_input(r"OLD\operator");
    ui.simulate_keystrokes("tab");
    ui.simulate_input("TEAM");
    assert_eq!(field_value(&mut ui, "domain"), "TEAM");
    ui.simulate_keystrokes("tab shift-tab tab");
    ui.simulate_input("synthetic");
    assert!(field_value(&mut ui, "password") == "synthetic");
    ui.simulate_keystrokes(submit);
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("rd-auth-submit").is_none(),
        "the selected action must submit"
    );
    let creds = pane::peek_runtime_credentials(&id).unwrap();
    assert_eq!(creds.username, "operator");
    assert_eq!(creds.domain, "TEAM");
    assert!(creds.password == "synthetic");
    wait(&mut ui, "only dial after submit", |_| {
        listener.accept().is_ok()
    });
    assert!(!ui.read(|cx| UiInputRegistry::contains(owner, &auth_field("password"), cx)));
    pane::clear_runtime_credentials(&id);
}

#[::core::prelude::v1::test]
fn desktop_auth_labels_focus_the_matching_field_and_reopening_masks_the_password() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: "rdp-labels".into(),
            hostname: "127.0.0.1".into(),
            label: "RDP labels".into(),
            port: Some(listener.local_addr().unwrap().port()),
            protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
            ..Default::default()
        })
        .unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    app.update(bind_global_keybindings);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-rdp-labels");
    let (id, owner) = ui.read(|cx| {
        (
            shell.read(cx).active_tab_id.clone(),
            shell.read(cx).input_owner,
        )
    });
    let key = |field: &str| format!("rd.auth.{id}.{field}");
    let masked = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            UiInputRegistry::input(owner, &key("password"), cx)
                .unwrap()
                .read(cx)
                .context_menu_capabilities()
                .is_masked()
        })
    };
    assert!(masked(&mut ui));
    for (field, label, value) in [
        ("domain", "rd-auth-domain-label", "TEST"),
        ("username", "rd-auth-username-label", "operator"),
        ("password", "rd-auth-password-label", "temporary"),
    ] {
        click(&mut ui, label);
        ui.simulate_input(value);
        assert!(
            ui.read(|cx| UiInputRegistry::value(owner, &key(field), cx) == value),
            "{field} label did not focus the matching editor"
        );
    }
    let area = ui.debug_bounds("rd-auth-password-field").unwrap();
    ui.simulate_click(
        gpui_kit::point(area.right() - px(22.), area.bottom() - px(18.)),
        Default::default(),
    );
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!masked(&mut ui));
    click(&mut ui, "rd-auth-cancel");
    click(&mut ui, "rd-disc-auth-btn");
    assert!(masked(&mut ui));
    assert!(ui.read(|cx| UiInputRegistry::value(owner, &key("password"), cx).is_empty()));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[::core::prelude::v1::test]
fn desktop_endpoint_caption_uses_the_selected_port_without_the_account() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: "rdp-caption".into(),
            hostname: "127.0.0.1".into(),
            label: "Lab".into(),
            username: "operator".into(),
            port: Some(3389),
            rdp_config: Some(netcatty_domain::models::RdpConfig {
                port: Some(port),
                domain: Some("CORP".into()),
                ..Default::default()
            }),
            protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Rdp)),
            ..Default::default()
        })
        .unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-rdp-caption");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let hint = format!("Lab (127.0.0.1:{port})");
        assert_eq!(w.find("rd-auth-endpoint").label(), Some(hint.as_str()));
    });
    click(&mut ui, "rd-auth-cancel");
    ui.update(|w, cx| {
        w.render_frame(cx);
        let expected = format!("RDP 127.0.0.1:{port}");
        assert_eq!(
            w.find("rd-overlay-endpoint").label(),
            Some(expected.as_str())
        );
    });
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    for button in ["rd-send-keys", "rd-screenshot-btn"] {
        click(&mut ui, button);
        assert!(!ui.read(|cx| pane::toolbar_popover_open(&id, cx)));
    }
    click(&mut ui, "rd-disc-close-btn");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.tabs.iter().any(|t| t.id == id));
        assert!(!s.desktop_targets.contains_key(&id));
    });
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[::core::prelude::v1::test]
fn desktop_connecting_cancel_closes_the_pending_session() {
    let root = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    VaultRuntime::open_in_dir(root.path().into(), true)
        .unwrap()
        .upsert_host(Host {
            id: "vnc-pending".into(),
            hostname: "127.0.0.1".into(),
            label: "Pending".into(),
            port: Some(listener.local_addr().unwrap().port()),
            protocol: Some(SavedProtocol::BuiltIn(BuiltInHostProtocol::Vnc)),
            ..Default::default()
        })
        .unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-vnc-pending");
    let id = ui.read(|cx| shell.read(cx).active_tab_id.clone());
    let mut socket = None;
    wait(&mut ui, "RFB socket awaiting handshake", |_| {
        socket = listener.accept().ok();
        socket.is_some()
    });
    click(&mut ui, "rd-conn-cancel-btn");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.tabs.iter().any(|t| t.id == id));
        assert!(s.rdp_vnc_controller.snapshot(&id).is_none());
    });
    let (mut peer, _) = socket.unwrap();
    peer.set_nonblocking(false).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    assert_eq!(peer.read(&mut [0; 1]).unwrap(), 0);
}
