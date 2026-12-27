use super::super::ui_test_support::{click, offline_window, offline_window_with_vault, scroll_click, window};
use super::*;
use crate::chrome::vault::aside::authenticator::{PATTERN, SECRET};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn host_authenticator_switch_and_replacement_survive_reopen() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(profile.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = Host {
                id: "totp-editor".into(),
                label: "Authenticator fixture".into(),
                hostname: "localhost".into(),
                totp: Some(
                    serde_json::from_value(serde_json::json!({
                        "uri": "otpauth://totp/fixture?secret=JBSWY3DPEHPK3PXP",
                        "autoSubmit": false, "promptPattern": "^Test code:$", "futureSetting": 8
                    }))
                    .unwrap(),
                ),
                ..Default::default()
            };
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts.push(host);
            vault.replace_payload(data).unwrap();
            s.open_edit_host_aside("totp-editor", w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside-totp-setup");
    let dialog = ui.debug_bounds("host-authenticator-dialog").unwrap();
    assert_eq!(dialog.size.width, px(440.));
    assert!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), SECRET, cx).is_empty()));
    let switch = ui.debug_bounds("host-aside-totp-enable-sw").unwrap();
    let dialog = ui.debug_bounds("host-authenticator-dialog").unwrap();
    assert!(
        dialog.contains(&switch.center()),
        "switch {switch:?} outside dialog {dialog:?}"
    );
    click(&mut ui, "host-aside-totp-enable-sw");
    assert!(
        ui.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
            .totp_editor
            .unwrap()
            .auto_submit),
        "switch at {switch:?} inside modal {dialog:?} did not enable auto-submit"
    );
    ui.update(|w, cx| UiInputRegistry::set_value(SECRET, "GEZDGNBVGY3TQOJQ", w, cx));
    click(&mut ui, "host-authenticator-cancel");
    ui.update(|window, cx| {
        assert!(!HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).totp_auto_submit);
        assert!(UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).contains("JBSWY3DPEHPK3PXP"));
        assert!(!UiInputRegistry::contains(window.window_handle().window_id(), SECRET, cx));
    });
    scroll_click(&mut ui, "host-aside-totp-setup");
    let switch = ui.debug_bounds("host-aside-totp-enable-sw").unwrap();
    let dialog = ui.debug_bounds("host-authenticator-dialog").unwrap();
    assert!(
        dialog.contains(&switch.center()),
        "switch {switch:?} outside dialog {dialog:?}"
    );
    click(&mut ui, "host-aside-totp-enable-sw");
    assert!(
        ui.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx)
            .totp_editor
            .unwrap()
            .auto_submit),
        "switch at {switch:?} inside modal {dialog:?} did not enable auto-submit"
    );
    ui.update(|w, cx| {
        UiInputRegistry::set_value(SECRET, "not%base32", w, cx);
        assert!(shell.read(cx).host_form_value(cx).is_err());
    });
    click(&mut ui, "host-authenticator-save");
    assert!(ui.debug_bounds("host-authenticator-dialog").is_some());
    ui.update(|w, cx| {
        UiInputRegistry::set_value(SECRET, "GEZDGNBVGY3TQOJQ", w, cx);
        UiInputRegistry::set_value(PATTERN, "(", w, cx);
        assert!(shell.read(cx).host_form_value(cx).is_err());
        UiInputRegistry::set_value(PATTERN, "  ^New code:$  ", w, cx);
        let flushed = shell.read(cx).host_form_value(cx).unwrap().totp.unwrap();
        assert_eq!(flushed.prompt_pattern.as_deref(), Some("^New code:$"));
        assert_eq!(flushed.auto_submit, Some(true));
        assert_eq!(flushed.extras["futureSetting"], 8);
    });
    click(&mut ui, "host-authenticator-save");
    assert!(ui.debug_bounds("host-authenticator-dialog").is_none());
    scroll_click(&mut ui, "host-aside-save-check");
    let vault = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap());
    app.quit();
    let (mut reopened, shell, mut ui) = offline_window_with_vault(profile.path(), vault.reopen().unwrap());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_edit_host_aside("totp-editor", w, cx);
            let host = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("totp-editor")
                .unwrap();
            let config = host.totp.as_ref().unwrap();
            assert!(config.uri.starts_with("otpauth://totp/"));
            assert!(config.uri.contains("GEZDGNBVGY3TQOJQ"));
            assert_eq!(config.auto_submit, Some(true));
            assert_eq!(config.prompt_pattern.as_deref(), Some("^New code:$"));
            assert_eq!(config.extras["futureSetting"], 8);
        })
    });
    scroll_click(&mut ui, "host-aside-totp-setup");
    click(&mut ui, "host-authenticator-clear");
    assert!(ui.debug_bounds("host-authenticator-remove").is_some());
    click(&mut ui, "host-authenticator-remove-cancel");
    assert!(ui.debug_bounds("host-authenticator-dialog").is_some());
    assert!(ui.update(|window, cx| {
        UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).contains("GEZDGNBVGY3TQOJQ")
    }));
    click(&mut ui, "host-authenticator-clear");
    click(&mut ui, "host-authenticator-remove-confirm");
    scroll_click(&mut ui, "host-aside-save-check");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(
                s.vault_runtime
                    .as_ref()
                    .unwrap()
                    .find_domain_host("totp-editor")
                    .unwrap()
                    .totp
                    .is_none()
            );
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            assert!(HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).totp_auto_submit);
            assert!(UiInputRegistry::value(w.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).is_empty());
        })
    });
    reopened.quit();
}

#[::core::prelude::v1::test]
fn authenticator_keyboard_preview_cancel_and_host_switch_keep_drafts_separate() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside-totp-setup");
    assert!(
        ui.debug_bounds("host-authenticator-modal-preview")
            .is_none()
    );
    let fixture_uri =
        "otpauth://totp/Example:sample?secret=GEZDGNBVGY3TQOJQ&issuer=Example&period=2";
    assert!(netcatty_domain::totp::TotpEngine::parse_input(fixture_uri).is_ok());
    ui.simulate_input(fixture_uri);
    ui.update(|w, cx| {
        assert!(
            UiInputRegistry::input(w.window_handle().window_id(), SECRET, cx)
                .unwrap()
                .focus_handle(cx)
                .is_focused(w)
        );
        assert!(
            UiInputRegistry::value(w.window_handle().window_id(), SECRET, cx) == fixture_uri,
            "field should contain the typed fixture URI"
        );
        w.render_frame(cx);
    });
    click(&mut ui, "host-authenticator-pattern-field");
    assert!(
        ui.update(|w, cx| UiInputRegistry::input(w.window_handle().window_id(), PATTERN, cx)
            .unwrap()
            .focus_handle(cx)
            .is_focused(w)),
        "mouse click should focus pattern field"
    );
    ui.run_until_parked();
    assert!(
        ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), SECRET, cx).is_empty()),
        "valid draft should clear after preview, {:?}",
        ui.update(|window, cx| HostAsideInteractiveState::snapshot(window.window_handle().window_id(), cx).totp_editor)
    );
    assert!(
        ui.debug_bounds("host-authenticator-modal-preview")
            .is_some()
    );
    // Observe the number drawn by the independently ticking child without typing or clicking.
    let parsed = netcatty_domain::totp::TotpEngine::parse_input(fixture_uri).unwrap();
    let start = std::time::Instant::now();
    let mut painted = std::collections::HashSet::new();
    while painted.len() < 2 && start.elapsed() < std::time::Duration::from_secs(6) {
        let now = chrono::Utc::now().timestamp_millis() as u64;
        let code = netcatty_domain::totp::TotpEngine::generate_at(&parsed, now)
            .unwrap()
            .code;
        if ui.update(|w, _| w.find("authenticator-painted-code").label() == Some(code.as_str())) {
            painted.insert(code);
        }
        ui.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(200));
        ui.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        painted.len(),
        2,
        "expected the open window to redraw after the time period changed"
    );
    ui.simulate_keystrokes("escape");
    assert!(ui.debug_bounds("host-authenticator-dialog").is_none());
    assert!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).is_empty()));
    scroll_click(&mut ui, "host-aside-totp-setup");
    ui.simulate_input("GEZDGNBVGY3TQOJQ");
    ui.simulate_keystrokes("enter");
    assert!(ui.debug_bounds("host-authenticator-dialog").is_none());
    assert!(ui.update(|window, cx| {
        UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).contains("GEZDGNBVGY3TQOJQ")
    }));
    assert!(ui.debug_bounds("host-authenticator-row-code").is_some());
    scroll_click(&mut ui, "host-aside-totp-setup");
    ui.simulate_input("JBSWY3DPEHPK3PXP");
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx)));
    assert!(ui.debug_bounds("host-authenticator-dialog").is_none());
    assert!(ui.update(|window, cx| !UiInputRegistry::contains(window.window_handle().window_id(), SECRET, cx)
        && UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).is_empty()));
    app.quit();
}

#[::core::prelude::v1::test]
fn authenticator_selects_decodes_and_reselects_qr_without_crossing_editors() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let picture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scripts/test-lab/fixtures/authenticator-qr.png");
    let blank = profile.path().join("blank.png");
    image::GrayImage::new(140, 90).save(&blank).unwrap();
    let open = |shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.open_new_host_aside(HostProtocol::Ssh, w, cx));
            w.render_frame(cx);
        });
        scroll_click(ui, "host-aside-totp-setup");
    };
    let wait = |ui: &mut VisualTestContext, element: &'static str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while ui.debug_bounds(element).is_none() {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(std::time::Instant::now() < deadline, "missing {element}");
        }
    };

    open(&shell, &mut ui);
    assert_eq!(
        ui.debug_bounds("host-authenticator-import-qr")
            .unwrap()
            .size
            .height,
        px(32.)
    );
    click(&mut ui, "host-authenticator-import-qr");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("host-authenticator-modal-preview")
            .is_none()
    );

    click(&mut ui, "host-authenticator-import-qr");
    app.simulate_path_prompt_response(|_| Some(vec![blank]));
    wait(&mut ui, "host-authenticator-error");
    click(&mut ui, "host-authenticator-import-qr");
    app.simulate_path_prompt_response(|_| Some(vec![picture.clone()]));
    wait(&mut ui, "host-authenticator-modal-preview");
    assert!(ui.debug_bounds("host-authenticator-error").is_none());
    click(&mut ui, "host-authenticator-cancel");
    assert!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).is_empty()));

    scroll_click(&mut ui, "host-aside-totp-setup");
    click(&mut ui, "host-authenticator-import-qr");
    // Replace the open editor before the outstanding selection returns.
    open(&shell, &mut ui);
    app.simulate_path_prompt_response(|_| Some(vec![picture.clone()]));
    ui.run_until_parked();
    assert!(
        ui.debug_bounds("host-authenticator-modal-preview")
            .is_none()
    );
    click(&mut ui, "host-authenticator-import-qr");
    app.simulate_path_prompt_response(|_| Some(vec![picture]));
    wait(&mut ui, "host-authenticator-modal-preview");
    click(&mut ui, "host-authenticator-save");
    assert!(ui.update(|window, cx| UiInputRegistry::value(window.window_handle().window_id(), KEY_HOST_TOTP_SECRET, cx).contains("alice")));
    app.quit();
}
