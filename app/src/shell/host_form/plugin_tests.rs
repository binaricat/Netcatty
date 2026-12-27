use super::super::ui_test_support::{click, scroll_click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn imported_plugin_host_edits_without_ssh_and_resets_only_on_request() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    let id = "plugin-editor";
    let origin = "org.example.session";
    ui.update(|w,cx|{
        shell.update(cx,|s,cx|{
            let host:Host=serde_json::from_value(serde_json::json!({
                "id":id,"label":"Lab connection","hostname":"","username":"a","group":"lab",
                "protocol":format!("plugin:{origin}"),"port":2222,"identityId":"hidden","totp":{"uri":"otpauth://sample"},
                "pluginConnection":{"providerId":origin,"configuration":{"slot":3},"authenticationProviderId":"org.example.login","credentialId":"not-installed-credential-id"},
                "managedSourceId":"previous-ssh-import","futureField":{"keep":true}
            })).unwrap();
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"lab");
            let vault=s.vault_runtime.as_mut().unwrap();let mut data=vault.payload().clone();data.hosts.push(host);vault.replace_payload(data).unwrap();
            s.open_edit_host_aside(id,w,cx);cx.notify();
        });
        w.render_frame(cx)
    });
    assert!(ui.debug_bounds("host-plugin-section").is_some());
    assert!(ui.debug_bounds("host-aside-test-btn").is_none());
    let set = |ui: &mut VisualTestContext, text: &str| {
        scroll_click(ui, "host-plugin-json");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(text);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    scroll_click(&mut ui, "host-plugin-json");
    let resize = |ui: &mut VisualTestContext, dy: f32| {
        let start = ui.debug_bounds("host-plugin-json-resize").unwrap().center();
        let end = start + point(px(0.), px(dy));
        ui.simulate_event(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        for pos in [start + point(px(6.), px(1.)), end] {
            ui.simulate_event(MouseMoveEvent {
                position: pos,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.simulate_event(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    };
    assert_eq!(
        ui.debug_bounds("host-plugin-json").unwrap().size.height,
        px(128.)
    );
    resize(&mut ui, 40.);
    assert_eq!(
        ui.debug_bounds("host-plugin-json").unwrap().size.height,
        px(168.)
    );
    resize(&mut ui, -60.);
    assert_eq!(
        ui.debug_bounds("host-plugin-json").unwrap().size.height,
        px(128.)
    );
    set(&mut ui, "{broken");
    assert!(ui.debug_bounds("host-plugin-json-error").is_some());
    click(&mut ui, "host-aside-save-check");
    assert!(ui.debug_bounds("host-plugin-section").is_some());
    set(&mut ui, r#"{"constructor":true}"#);
    assert!(ui.debug_bounds("host-plugin-json-error").is_some());
    set(&mut ui, r#"{"slot":4,"regions":["test"]}"#);
    assert!(ui.debug_bounds("host-plugin-json-error").is_none());
    scroll_click(&mut ui, "host-plugin-credential-trigger");
    scroll_click(&mut ui, "host-plugin-credential-opt-0");
    click(&mut ui, "host-aside-save-check");
    let saved = || {
        crate::runtime::vault_runtime::VaultRuntime::open_in_dir(profile.path().to_owned(), true)
            .unwrap()
            .find_domain_host(id)
            .unwrap()
            .clone()
    };
    let h = saved();
    let c = h.plugin_connection.as_ref().unwrap();
    assert_eq!(
        h.protocol.as_ref().unwrap().as_str(),
        format!("plugin:{origin}")
    );
    assert_eq!(
        (h.hostname.as_str(), h.label.as_str()),
        ("Lab", "Lab connection")
    );
    assert_eq!(c.configuration["slot"], 4);
    assert_eq!(
        c.authentication_provider_id.as_deref(),
        Some("org.example.login")
    );
    assert!(c.credential_id.is_none());
    assert!(
        h.port.is_none()
            && h.identity_id.is_none()
            && h.totp.is_none()
            && h.managed_source_id.is_none()
    );
    assert_eq!(h.extras["futureField"]["keep"], true);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let previous = s.tabs.len();
            s.activate_vault_host(id.to_owned(), w, cx);
            assert_eq!(s.tabs.len(), previous + 1);
            let tab = s.active_tab_id.clone();
            let sid = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            assert!(matches!(
                s.workspace_controller.sessions.session_launch_spec(&sid),
                Some(crate::runtime::terminal_runtime::TerminalLaunchSpec::Plugin(_))
            ));
            s.close_tab(&tab, cx);
            s.open_edit_host_aside(id, w, cx);
            cx.notify();
        });
        w.render_frame(cx)
    });
    scroll_click(&mut ui, "host-plugin-provider-clear");
    assert!(ui.debug_bounds("host-plugin-section").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let draft = s.host_form_value(cx).unwrap();
            assert_eq!(draft.protocol.as_ref().unwrap().as_str(), "plugin:");
            assert!(draft.plugin_connection.is_none());
            s.open_edit_host_aside(id, w, cx);
            cx.notify();
        })
    });
    scroll_click(&mut ui, "host-plugin-reset");
    assert!(ui.debug_bounds("host-plugin-section").is_none());
    assert!(ui.debug_bounds("host-aside-test-btn").is_some());
    assert!(saved().plugin_connection.is_some());
    click(&mut ui, "host-aside-save-check");
    let h = saved();
    assert!(h.plugin_connection.is_none());
    assert_eq!(h.protocol.as_ref().unwrap().as_str(), "ssh");
}

#[::core::prelude::v1::test]
fn installed_plugin_host_form_selects_validates_saves_and_releases() {
    use crate::runtime::plugin_host_views as views;
    use crate::shell::ui_test_support::{test_app, wait, window_with_app};
    use netcatty_transport::traits::PluginHostService;
    use serde_json::json;
    use std::io::Write;
    let profile = tempfile::tempdir().unwrap();
    let package = profile.path().join("connections.ncpkg");
    let manifest = json!({
        "manifestVersion":1, "name":"lab","publisher":"example","id":"org.example.lab",
        "version":"1.0.0","displayName":"Host test",
        "main":{"browser":"browser.js"},"engines":{"api":">=0.2.0 <0.3.0","netcatty":">=0.0.0"},
        "activationEvents":["onProvider:org.example.lab.connect","onProvider:org.example.lab.second","onProvider:org.example.lab.login"],
        "permissions":{"required":["provider.connection","provider.authentication"]},
        "contributes":{"providers":[
            {"id":"org.example.lab.connect","kind":"connection","label":"A connection",
            "configurationSchema":{"type":"object","properties":{"slot":{"type":"integer","minimum":1}},"required":["slot"],"additionalProperties":false}},
            {"id":"org.example.lab.second","kind":"connection","label":"B connection"},
            {"id":"org.example.lab.login","kind":"authentication","label":"Example login"}
        ]}
    });
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&package).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("netcatty.plugin.json", options).unwrap();
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    zip.start_file("browser.js", options).unwrap();
    zip.write_all(b"throw Error('do not activate while editing')")
        .unwrap();
    zip.finish().unwrap();
    let app = test_app();
    app.background_executor.allow_parking();
    let (_app, shell, mut ui) = window_with_app(profile.path(), app);
    let (service, runtime) = ui.read(|cx| {
        (
            views::command_service(cx).unwrap(),
            TokioRuntime::handle(cx),
        )
    });
    let plugin = runtime.block_on(service.install_ncpkg(&package)).unwrap();
    let credential = "test-plugin-identity-01";
    ui.update(|w,cx|{
        w.activate_window();
        shell.update(cx,|s,cx|{
            s.select_tab(VAULT_TAB_ID.into(),w,cx);
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut data=vault.payload().clone();
            data.identities=vec![serde_json::from_value(json!({
                "id":credential,"label":"Example password","username":"test","authMethod":"password","password":"fixture-only","created":1
            })).unwrap()];
            vault.replace_payload(data).unwrap();
            s.open_new_host_aside(HostProtocol::Ssh,w,cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let enable = |v| {
        runtime
            .block_on(service.set_enabled(&plugin.id, v))
            .unwrap()
    };
    enable(true);
    wait(&mut ui, "connection section appears after enabling", |u| {
        u.debug_bounds("host-plugin-provider-trigger").is_some()
    });
    assert!(ui.debug_bounds("host-plugin-json").is_none());
    assert!(ui.debug_bounds("host-aside-test-btn").is_some());
    enable(false);
    wait(&mut ui, "removed provider disappears", |u| {
        u.debug_bounds("host-plugin-section").is_none()
    });
    enable(true);
    wait(&mut ui, "connection section restored", |u| {
        u.debug_bounds("host-plugin-section").is_some()
    });
    let select = |u: &mut VisualTestContext, trigger, choice| {
        scroll_click(u, trigger);
        scroll_click(u, choice);
        u.run_until_parked();
        u.update(|w, cx| w.render_frame(cx));
    };
    let choose_first = |u: &mut VisualTestContext| {
        select(
            u,
            "host-plugin-provider-trigger",
            "host-plugin-provider-opt-0",
        )
    };
    let enter = |u: &mut VisualTestContext| {
        scroll_click(u, "host-plugin-json");
        u.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        u.simulate_input(r#"{"slot":7}"#);
        u.run_until_parked();
        u.update(|w, cx| w.render_frame(cx));
        assert!(u.debug_bounds("host-plugin-json-error").is_none());
        select(u, "host-plugin-auth-trigger", "host-plugin-auth-opt-1");
        select(
            u,
            "host-plugin-credential-trigger",
            "host-plugin-credential-opt-1",
        );
    };
    choose_first(&mut ui);
    assert!(ui.debug_bounds("host-aside-test-btn").is_none());
    assert!(ui.debug_bounds("host-plugin-json-error").is_some());
    click(&mut ui, "host-aside-save-check");
    assert!(ui.debug_bounds("host-plugin-json-error").is_some());
    enter(&mut ui);
    select(
        &mut ui,
        "host-plugin-provider-trigger",
        "host-plugin-provider-opt-1",
    );
    ui.read(|cx| {
        let config = shell
            .read(cx)
            .host_form_value(cx)
            .unwrap()
            .plugin_connection
            .unwrap();
        assert_eq!(config.provider_id, "org.example.lab.second");
        assert_eq!(config.configuration, json!({}));
        assert!(config.credential_id.is_none() && config.authentication_provider_id.is_none());
    });
    choose_first(&mut ui);
    enter(&mut ui);
    let draft = ui.read(|cx| {
        shell
            .read(cx)
            .plugin_host_draft
            .as_ref()
            .unwrap()
            .downgrade()
    });
    click(&mut ui, "host-aside-save-check");
    wait(&mut ui, "closed editor releases draft", |_| {
        draft.upgrade().is_none()
    });
    let saved =
        crate::runtime::vault_runtime::VaultRuntime::open_in_dir(profile.path().to_owned(), true)
            .unwrap();
    let h = saved
        .payload()
        .hosts
        .iter()
        .find(|h| {
            h.protocol
                .as_ref()
                .is_some_and(|p| p.as_str() == "plugin:org.example.lab.connect")
        })
        .unwrap();
    let c = h.plugin_connection.as_ref().unwrap();
    assert_eq!(c.configuration, json!({"slot":7}));
    assert_eq!(
        c.authentication_provider_id.as_deref(),
        Some("org.example.lab.login")
    );
    assert_eq!(c.credential_id.as_deref(), Some(credential));
    assert!(h.port.is_none() && h.password.is_none() && h.identity_id.is_none());
    assert!(!serde_json::to_string(h).unwrap().contains("fixture-only"));
}
