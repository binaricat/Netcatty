use super::super::ui_test_support::{click, scroll_click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{GroupConfig, Identity};

#[::core::prelude::v1::test]
fn login_method_menu_reselects_without_overriding_group_and_keeps_inherited_username_when_detaching(
) {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    ui.update(|w,cx|{shell.update(cx,|s,cx|{
        let identity: Identity=serde_json::from_value(serde_json::json!({
            "id":"group-user","label":"Lab user","username":"group-account","authMethod":"key","keyId":"lab-key","created":0
        })).unwrap();
        let host=Host{id:"group-login-method".into(),label:"Saved host".into(),hostname:"127.0.0.1".into(),username:String::new(),
            group:Some("Team".into()),auth_method:None,..Default::default()};
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"Team");
        let v=s.vault_runtime.as_mut().unwrap();let mut payload=v.payload().clone();
        payload.keys.push(serde_json::from_value(serde_json::json!({
            "id":"lab-key","label":"Test key","type":"ED25519","privateKey":"","category":"key","source":"imported","created":0
        })).unwrap());
        payload.group_configs.push(GroupConfig{path:"Team".into(),identity_id:Some(identity.id.clone()),..Default::default()});
        payload.identities.push(identity);payload.hosts.push(host);v.replace_payload(payload).unwrap();
        s.open_edit_host_aside("group-login-method",w,cx);
        s.aside_label_input.update(cx, |field, cx| field.set_value("Renamed", w, cx));
        s.save_host_form(cx).unwrap();
        let saved = s.vault_runtime.as_ref().unwrap().find_domain_host("group-login-method").unwrap();
        assert_eq!(saved.label, "Renamed");
        assert_eq!(saved.auth_method, None);
        assert_eq!(saved.auth_policy_version, None);
        s.open_edit_host_aside("group-login-method",w,cx);cx.notify();
    });w.render_frame(cx)});
    assert_eq!(
        ui.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).login_method),
        "SSH Key"
    );
    scroll_click(&mut ui, "host-aside-login-method");
    click(&mut ui, "host-aside-login-method-list-option-2");
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let draft = HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx);
            assert_eq!(
                draft.credential_picker.selected_type,
                Some(SshCredentialType::Key)
            );
            let candidate = s.host_form_value(cx).unwrap();
            assert_eq!(candidate.auth_method, None);
            assert_eq!(candidate.identity_file_id, None);
            assert_eq!(candidate.identity_id, None);
        })
    });
    scroll_click(&mut ui, "host-aside-login-method");
    click(&mut ui, "host-aside-login-method-list-option-1");
    ui.update(|window, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(
                s.aside_username_input.read(cx).value().as_ref(),
                "group-account"
            );
            assert!(HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
                .credential_picker
                .selected_type
                .is_none());
            s.save_host_form(cx).unwrap();
            let saved = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("group-login-method")
                .unwrap();
            assert_eq!(saved.username, "group-account");
            assert_eq!(saved.auth_method, Some(HostAuthMethod::Password));
            assert_eq!(saved.auth_policy_version, Some(1));
            assert_eq!(saved.identity_id.as_deref(), Some(""));
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn saved_host_identity_typing_filters_to_six_and_clear_restores_manual_login() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(dir.path());
    ui.update(|w,cx|{shell.update(cx,|s,cx|{
        let host=Host{id:"identity-window".into(),label:"Choose saved login".into(),hostname:"127.0.0.1".into(),auth_policy_version:Some(1),..Default::default()};
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"");
        let v=s.vault_runtime.as_mut().unwrap();let mut payload=v.payload().clone();
        for n in 0..8 {
            let entry:Identity=serde_json::from_value(serde_json::json!({"id":format!("id-{n}"),"label":format!("Account {n}"),"username":format!("member{n}"),"authMethod":"password","created":0})).unwrap();
            payload.identities.push(entry);
        }
        payload.hosts.push(host);v.replace_payload(payload).unwrap();
        s.open_edit_host_aside("identity-window",w,cx);cx.notify();
    });w.render_frame(cx)});
    scroll_click(&mut ui, "host-login-username-chevron");
    // Six suggestions extend beyond the 280px popover. Exercise the virtual
    // list at its lower boundary before checking the six-result limit.
    let list = ui.debug_bounds("host-login-username-list").unwrap();
    ui.simulate_event(gpui_kit::ScrollEvent {
        position: list.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-200.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let last = ui.debug_bounds("host-login-username-opt-5").unwrap();
    assert!(list.contains(&last.center()));
    assert!(ui.debug_bounds("host-login-username-opt-6").is_none());
    ui.simulate_input("account 7");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("host-login-username-opt-0").is_some());
    assert!(ui.debug_bounds("host-login-username-opt-1").is_none());
    click(&mut ui, "host-login-username-opt-0");
    assert!(ui.debug_bounds("host-login-linked-identity").is_some());
    assert!(ui.debug_bounds("host-aside-save-password").is_none());
    assert!(ui.debug_bounds("host-agent-socket-input").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            let host = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("identity-window")
                .unwrap();
            assert_eq!(host.identity_id.as_deref(), Some("id-7"));
            assert_eq!(host.username, "member7");
            assert_eq!(host.auth_method, Some(HostAuthMethod::Password));
            s.open_edit_host_aside("identity-window", w, cx);
        })
    });
    scroll_click(&mut ui, "host-login-unlink-identity");
    assert!(ui.debug_bounds("host-login-linked-identity").is_none());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.aside_username_input.read(cx).value().as_ref(), "member7");
            s.save_host_form(cx).unwrap();
            assert_eq!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host("identity-window")
                    .unwrap()
                    .identity_id
                    .as_deref(),
                Some("")
            );
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn agent_socket_and_login_toggle_follow_edit_order_across_save_and_dial() {
    use crate::shell::ui_test_support::offline_window;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(root.path());
    let id = "ssh-agent-control";
    let socket = root.path().join("test agent.sock").display().to_string();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let h = Host {
                id: id.into(),
                label: id.into(),
                hostname: "example.invalid".into(),
                username: "tester".into(),
                auth_method: Some(HostAuthMethod::Auto),
                auth_policy_version: Some(1),
                use_ssh_agent: Some(false),
                identity_agent: Some("none".into()),
                ..Default::default()
            };
            s.vault_runtime.as_mut().unwrap().upsert_host(h).unwrap();
            s.refresh_named_rows();
            s.open_edit_host_aside(id, w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let reopen = |ui: &mut VisualTestContext| {
        let result = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.save_host_form(cx).unwrap();
                s.vault_runtime = Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
                s.refresh_named_rows();
                let host = s
                    .vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host(id)
                    .unwrap()
                    .clone();
                let entry = s.find_host_with_group(id).unwrap().0;
                let Some(TerminalLaunchSpec::Ssh(cfg)) =
                    s.terminal_launch_for_host("", entry, None)
                else {
                    panic!("missing SSH configuration")
                };
                s.open_edit_host_aside(id, w, cx);
                (host, cfg)
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        result
    };
    let toggle = "host-aside-sys-agent-toggle";
    let input = "host-agent-socket-input";
    scroll_click(&mut ui, toggle);
    let (host, cfg) = reopen(&mut ui);
    assert_eq!(host.identity_agent, None);
    assert_eq!(host.use_ssh_agent, None);
    assert!(cfg.use_ssh_agent);
    assert_eq!(cfg.identity_agent, None);

    scroll_click(&mut ui, input);
    ui.simulate_input(&socket);
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, toggle);
    assert!(ui.debug_bounds(input).is_none());
    let (host, cfg) = reopen(&mut ui);
    assert_eq!(host.use_ssh_agent, Some(false));
    assert_eq!(host.identity_agent.as_deref(), Some(socket.as_str()));
    assert!(!cfg.use_ssh_agent);
    assert_eq!(cfg.identity_agent, None);

    scroll_click(&mut ui, toggle);
    scroll_click(&mut ui, "host-aside-only-cfg-keys");
    scroll_click(&mut ui, toggle);
    scroll_click(&mut ui, "host-aside-agent-fwd");
    let (host, cfg) = reopen(&mut ui);
    assert_eq!(host.use_ssh_agent, Some(false));
    assert_eq!(host.identities_only, Some(true));
    assert!(!cfg.use_ssh_agent && cfg.agent_forwarding);
    assert_eq!(cfg.identity_agent.as_deref(), Some(socket.as_str()));

    scroll_click(&mut ui, toggle);
    let (host, cfg) = reopen(&mut ui);
    assert_eq!(host.use_ssh_agent, Some(true));
    assert!(cfg.use_ssh_agent && cfg.agent_forwarding && cfg.identities_only);
    assert_eq!(cfg.identity_agent.as_deref(), Some(socket.as_str()));
}
