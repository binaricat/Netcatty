use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use crate::ui_bridge::UiInputRegistry;
use gpui_kit::test::TestWindowExt;
use serde_json::json;

#[::core::prelude::v1::test]
fn group_proxy_manual_validation_does_not_expose_secret_or_discard_binding() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.identities = serde_json::from_value(json!([
        {"id":"blank","label":"Blank","username":"fixture","authMethod":"password","created":1},
        {"id":"valid","label":"Valid","username":"fixture","password":"sample","authMethod":"password","created":2}
    ])).unwrap();
    vault.replace_payload(data).unwrap();
    let mut group: GroupConfig = serde_json::from_value(json!({
        "path":"Team", "proxyConfig":{"type":"http","host":" relay.invalid ","port":0}
    }))
    .unwrap();
    assert_eq!(prepare(&mut group, &vault), Err(PORT));
    let proxy = group.proxy_config.as_mut().unwrap();
    proxy.port = 8888;
    proxy.username = Some("fixture".into());
    proxy.password = Some("enc:v1:djEwdGVzdAAAAAAAAAAAAAAAAA==".into());
    assert_eq!(prepare(&mut group, &vault), Err(UNREADABLE));
    for (identity, result) in [
        ("missing", Err(MISSING)),
        ("blank", Err(INCOMPLETE)),
        ("valid", Ok(())),
    ] {
        group.proxy_config.as_mut().unwrap().identity_id = Some(identity.into());
        assert_eq!(prepare(&mut group, &vault), result);
    }
    let proxy = group.proxy_config.as_ref().unwrap();
    assert_eq!(proxy.host, "relay.invalid");
    assert_eq!(proxy.identity_id.as_deref(), Some("valid"));
    assert!(proxy.username.is_none() && proxy.password.is_none());
    group.proxy_profile_id = Some("gone".into());
    assert_eq!(prepare(&mut group, &vault), Err(PROFILE));
    group.direct_proxy = Some(true);
    assert_eq!(prepare(&mut group, &vault), Ok(()));
    assert!(group.proxy_config.is_none() && group.proxy_profile_id.is_none());
}

#[::core::prelude::v1::test]
fn group_proxy_invalid_saved_identity_stops_rename_and_direct_recovers() {
    retry_after_error(false);
}

#[::core::prelude::v1::test]
fn group_proxy_error_toast_blocks_click_through_then_footer_retries() {
    retry_after_error(true);
}

fn retry_after_error(use_footer: bool) {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Team".into()];
            payload.proxy_profiles = serde_json::from_value(json!([
                {"id":"relay","label":"Relay","createdAt":1,"config":{"type":"http","host":"relay.invalid","port":3128,"identityId":"missing"}}
            ])).unwrap();
            payload.group_configs = serde_json::from_value(json!([
                {"path":"Team","protocol":"ssh","proxyProfileId":"relay"}
            ])).unwrap();
            vault.replace_payload(payload).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Team", w, cx);
            UiInputRegistry::set_value(KEY_GROUP_NAME,"Renamed",w,cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        assert_eq!(vault.payload().group_configs[0].path, "Team");
        assert_eq!(
            vault.payload().group_configs[0].proxy_profile_id.as_deref(),
            Some("relay")
        );
        assert_eq!(
            UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_NAME, cx),
            "Renamed"
        );
        let error = shell.update(cx, |s, cx| s.save_group_form(cx)).unwrap_err();
        assert_eq!(
            error,
            netcatty_ui::i18n::Messages::current(cx).text(MISSING)
        );
    });
    assert!(ui
        .debug_bounds("host-proxy-issue-hostDetails.proxyPanel.missingIdentity")
        .is_some());
    click(&mut ui, "host-proxy-source");
    click(&mut ui, "host-proxy-source-list-option-1");
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_SUB_PROXY_HOST, "relay.invalid", w, cx);
        UiInputRegistry::set_value(KEY_SUB_PROXY_PORT, "0", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "host-details-sub-panel-back");
    assert!(ui
        .debug_bounds("host-proxy-issue-proxyProfiles.error.port")
        .is_some());
    ui.update(|_, cx| {
        let error = shell.update(cx, |s, cx| s.save_group_form(cx)).unwrap_err();
        assert_eq!(error, netcatty_ui::i18n::Messages::current(cx).text(PORT));
        assert_eq!(
            shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .group_configs[0]
                .path,
            "Team"
        );
    });
    let hub = crate::chrome::overlays::ToastHub::global();
    let footer = "group-details-save-btn";
    let click_exposed = |ui: &mut gpui_kit::VisualTestContext, id: &str| {
        let item = Box::leak(format!("toast-item-{id}").into_boxed_str());
        let button = ui.debug_bounds(footer).unwrap();
        let overlay = ui.debug_bounds(item).unwrap();
        let mut point = button.center();
        point.x = (button.left() + button.right().min(overlay.left())) / 2.;
        assert!(button.contains(&point) && !overlay.contains(&point));
        ui.simulate_click(point, gpui_kit::Modifiers::default());
        ui.update(|w, cx| w.render_frame(cx));
    };
    let missing = hub
        .snapshot()
        .into_iter()
        .find(|item| {
            ui.read(|cx| item.message == netcatty_ui::i18n::Messages::current(cx).text(MISSING))
        })
        .unwrap();
    if use_footer {
        ui.update(|w, cx| {
            UiInputRegistry::set_value(KEY_SUB_PROXY_HOST, "", w, cx);
            UiInputRegistry::set_value(KEY_SUB_PROXY_USER, "user", w, cx);
            w.render_frame(cx);
        });
        click(&mut ui, "host-details-sub-panel-back");
        click_exposed(&mut ui, &missing.id);
    }
    click(&mut ui, "host-proxy-source");
    click(&mut ui, "host-proxy-source-list-option-0");
    click(&mut ui, "host-proxy-save");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(250));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    if use_footer {
        let notice = hub
            .snapshot()
            .into_iter()
            .find(|item| {
                ui.read(|cx| {
                    item.message == netcatty_ui::i18n::Messages::current(cx).text(REQUIRED)
                })
            })
            .expect("uncovered save must reach missing address validation");
        let item = Box::leak(format!("toast-item-{}", notice.id).into_boxed_str());
        let button = ui.debug_bounds(footer).unwrap();
        let overlay = ui.debug_bounds(item).unwrap();
        eprintln!("Group Save {button:?}, missing address {overlay:?}");
        assert!(button.contains(&overlay.center()));
        ui.simulate_click(overlay.center(), gpui_kit::Modifiers::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
            assert_eq!(vault.payload().group_configs[0].path, "Team");
        });
        assert!(hub.snapshot().iter().any(|t| t.id == notice.id));
        click(
            &mut ui,
            Box::leak(format!("toast-close-{}", notice.id).into_boxed_str()),
        );
        assert!(!hub.snapshot().iter().any(|t| t.id == notice.id));
        ui.update(|w, cx| w.render_frame(cx));
        assert!(hub.snapshot().iter().any(|t| t.id == missing.id));
        click_exposed(&mut ui, &missing.id);
    } else {
        click(&mut ui, "group-aside-save-check");
    }
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let group = &vault.payload().group_configs[0];
        assert_eq!(group.path, "Renamed");
        assert_eq!(group.direct_proxy, Some(true));
        assert!(group.proxy_profile_id.is_none() && group.proxy_config.is_none());
    });
    app.quit();
}
