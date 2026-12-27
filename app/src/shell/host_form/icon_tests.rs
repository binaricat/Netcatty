use super::super::ui_test_support::{click, connection_action, scroll_click, window};
use super::*;
use gpui_kit::{assets::IconName, test::TestWindowExt};

#[::core::prelude::v1::test]
fn edited_host_icon_and_typed_color_reopen_and_reach_connections() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_new_host_aside(HostProtocol::Ssh, w, cx);
            for (field, val) in [
                (&s.aside_label_input, "Icon fixture".to_owned()),
                (&s.aside_hostname_input, "127.0.0.1".into()),
                (&s.aside_port_input, port.to_string()),
            ] {
                field.update(cx, |input, cx| input.set_value(val, w, cx));
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-icon-source");
    assert!(ui.debug_bounds("host-icon-source-list").is_some());
    click(&mut ui, "host-icon-source");
    assert!(ui.debug_bounds("host-icon-source-list").is_none());
    for id in [
        "host-icon-source",
        "host-icon-manual-trigger",
        "host-icon-tab-type",
        "host-icon-type-database",
        "host-icon-color-mode",
        "host-icon-color-manual",
        "host-icon-color-choice",
        "host-icon-color-custom-hex",
        "host-icon-field-hex",
    ] {
        if id == "host-icon-source" {
            scroll_click(&mut ui, id);
            ui.simulate_keystrokes("end enter");
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("host-icon-manual-trigger").is_some());
        } else if id == "host-icon-color-custom-hex" {
            let area = ui
                .debug_bounds("host-icon-color-choice-scroll")
                .expect("color options");
            ui.simulate_event(ScrollEvent {
                position: area.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-950.))),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
            click(&mut ui, id);
        } else if matches!(
            id,
            "host-icon-source-manual"
                | "host-icon-tab-type"
                | "host-icon-type-database"
                | "host-icon-color-manual"
        ) {
            click(&mut ui, id);
        } else {
            scroll_click(&mut ui, id);
        }
    }
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("#39B57C");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("host-appearance-Database-39b57c").is_some());
    click(&mut ui, "host-aside-save-check");
    let id = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let saved = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .payload()
                .hosts
                .iter()
                .find(|h| h.label == "Icon fixture")
                .unwrap()
                .clone();
            assert_eq!(
                saved.icon_id,
                Some(netcatty_domain::models::HostIconId::Database)
            );
            assert_eq!(saved.icon_color_custom.as_deref(), Some("#39B57C"));
            s.open_edit_host_aside(&saved.id, w, cx);
            assert!(s.aside_icon_picker.source_manual);
            assert_eq!(s.aside_icon_picker.custom_hex, "#39B57C");
            saved.id
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-aside-test-btn");
    assert!(ui.debug_bounds("terminal-connection-dialog").is_some());
    assert!(ui.debug_bounds("host-appearance-Database-39b57c").is_some());
    let close = connection_action(&mut ui, "common.close");
    click(&mut ui, close);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_vault_aside(None);
            s.handle_vault_action(VaultAction::ActivateHost(id), w, cx);
            let sid = s
                .workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .unwrap();
            let entity = s.workspace_controller.sessions.get_session(&sid).unwrap();
            let session = entity.read(cx);
            let appearance = session.avatar_override.unwrap();
            assert_eq!(appearance.custom_icon, Some(IconName::Database));
            assert_eq!(appearance.custom_color_hex, Some(0x39b57c));
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("terminal-connection-dialog").is_some());
    assert!(ui.debug_bounds("host-appearance-Database-39b57c").is_some());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.on_split_action(true, cx)));
    ui.run_until_parked();
    ui.update(|_, cx| {
        let shell = shell.read(cx);
        let vault = shell.vault_runtime.as_ref().unwrap();
        let rows = vault
            .snapshot()
            .connection_logs
            .iter()
            .filter(|log| log.host_label == "Icon fixture")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 2, "original and split attempts");
        for row in rows {
            assert_eq!(
                row.host_icon_id,
                Some(netcatty_domain::models::HostIconId::Database)
            );
            assert_eq!(row.host_icon_color_custom.as_deref(), Some("#39B57C"));
        }
    });
    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
    app.quit();
}

struct BrokenBrandFiles;
impl gpui_kit::AssetSource for BrokenBrandFiles {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        Ok((path == "distro/debian.svg")
            .then_some(std::borrow::Cow::Borrowed(b"broken-svg" as &[u8])))
    }
    fn list(&self, _: &str) -> gpui_kit::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

#[::core::prelude::v1::test]
fn automatic_detected_brand_and_previous_manual_brand_survive_switching() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        netcatty_terminal::distro_avatar::set_host_logo_test_assets(crate::assets::AppAssets, cx);
        shell.update(cx, |s, cx| {
            let host = Host {
                id: "brand-test".into(),
                label: "Brand fixture".into(),
                hostname: "localhost".into(),
                distro: Some("debian".into()),
                manual_distro: Some("h3c".into()),
                distro_mode: Some("auto".into()),
                icon_color: Some(netcatty_domain::models::HostIconColorId::Amber),
                ..Host::default()
            };
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(host.clone())
                .unwrap();
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            s.open_edit_host_aside(&host.id, w, cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-brand-debian-b45309").is_some());
    ui.update(|w, cx| {
        netcatty_terminal::distro_avatar::set_host_logo_test_assets(BrokenBrandFiles, cx);
        cx.notify(shell.entity_id());
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-brand-debian-b45309").is_none());
    assert!(ui.debug_bounds("host-appearance-generic").is_some());
    ui.update(|w, cx| {
        netcatty_terminal::distro_avatar::set_host_logo_test_assets(crate::assets::AppAssets, cx);
        cx.notify(shell.entity_id());
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("host-brand-debian-b45309").is_some());
    scroll_click(&mut ui, "host-icon-source");
    click(&mut ui, "host-icon-source-manual");
    assert!(ui.debug_bounds("host-brand-h3c-b45309").is_some());
    scroll_click(&mut ui, "host-icon-manual-trigger");
    click(&mut ui, "host-icon-brand-ubuntu");
    assert!(ui.debug_bounds("host-brand-ubuntu-b45309").is_some());
    scroll_click(&mut ui, "host-icon-source");
    click(&mut ui, "host-icon-source-auto");
    assert!(ui.debug_bounds("host-brand-debian-b45309").is_some());
    click(&mut ui, "host-aside-save-check");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("brand-test")
                .unwrap();
            assert_eq!(host.distro.as_deref(), Some("debian"));
            assert_eq!(host.manual_distro.as_deref(), Some("ubuntu"));
            s.open_new_host_aside(HostProtocol::Vnc, w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("host-icon-source").is_none());
    assert!(ui.debug_bounds("host-icon-manual-trigger").is_some());
    app.quit();
}
