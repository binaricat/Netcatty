use super::super::ui_test_support::{click, scroll_click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{
    BuiltInHostProtocol, HostProtocol as Stored, RdpConfig, RdpSecurityMode, VncConfig,
    VncScalingMode,
};

#[::core::prelude::v1::test]
fn desktop_protocol_controls_save_and_reopen_for_primary_and_companion_hosts() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    for (id, primary, editors) in [
        (
            "standalone-rdp",
            BuiltInHostProtocol::Rdp,
            vec![HostProtocol::Rdp],
        ),
        (
            "standalone-vnc",
            BuiltInHostProtocol::Vnc,
            vec![HostProtocol::Vnc],
        ),
        (
            "companion",
            BuiltInHostProtocol::Ssh,
            vec![HostProtocol::Rdp, HostProtocol::Vnc],
        ),
    ] {
        let companion = primary == BuiltInHostProtocol::Ssh;
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let host = Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: "host.invalid".into(),
                    protocol: Some(Stored::BuiltIn(primary)),
                    rdp_config: companion.then(|| RdpConfig {
                        enabled: Some(true),
                        ..Default::default()
                    }),
                    vnc_config: companion.then(|| VncConfig {
                        enabled: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .upsert_host(host.clone())
                    .unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.open_edit_host_aside(id, w, cx);
            });
            w.render_frame(cx);
        });
        for editor in &editors {
            if *editor == HostProtocol::Rdp {
                scroll_click(&mut ui, "host-aside-protocol-bar-rdp");
                scroll_click(&mut ui, "hostDetails.rdp.securityMode");
                click(&mut ui, "hostDetails.rdp.securityMode-list-option-2");
                scroll_click(&mut ui, "hostDetails.rdp.audio");
            } else {
                scroll_click(&mut ui, "host-aside-protocol-bar-vnc");
                scroll_click(&mut ui, "hostDetails.vnc.scalingMode");
                click(&mut ui, "hostDetails.vnc.scalingMode-list-option-2");
                scroll_click(&mut ui, "hostDetails.vnc.viewOnly");
            }
        }
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.save_host_form(cx).unwrap();
                s.open_edit_host_aside(id, w, cx);
                let config = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).desktop;
                if editors.contains(&HostProtocol::Rdp) {
                    assert_eq!(config.rdp.security_mode, Some(RdpSecurityMode::Tls), "{id}");
                    assert_eq!(config.rdp.audio_enabled, Some(false), "{id}");
                }
                if editors.contains(&HostProtocol::Vnc) {
                    assert_eq!(
                        config.vnc.scaling_mode,
                        Some(VncScalingMode::Stretch),
                        "{id}"
                    );
                    assert_eq!(config.vnc.view_only, Some(true), "{id}");
                }
            });
            w.render_frame(cx);
        });
    }
}

#[::core::prelude::v1::test]
fn inherited_desktop_identity_is_not_materialized_and_detaching_survives_reopen() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group("desktops").unwrap();
            let group = netcatty_domain::models::GroupConfig {
                path: "desktops".into(),
                rdp_config: Some(RdpConfig {
                    identity_id: Some("group-account".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            vault
                .save_group_with_identities("desktops", "desktops", Some(group), vec![])
                .unwrap();
            let host = Host {
                id: "standalone-identity".into(),
                hostname: "desktop.invalid".into(),
                label: "standalone".into(),
                group: Some("desktops".into()),
                protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Rdp)),
                ..Default::default()
            };
            vault.upsert_host(host.clone()).unwrap();
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                "desktops",
            );
            s.open_edit_host_aside(&host.id, w, cx);
            assert_eq!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                    .selected_identity_id
                    .as_deref(),
                Some("group-account")
            );
            let roundtrip = s.host_form_value(cx).unwrap();
            assert!(roundtrip.identity_id.is_none());
            assert!(roundtrip.rdp_config.as_ref().unwrap().identity_id.is_none());
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside.rdp-identity-clear");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            s.open_edit_host_aside("standalone-identity", w, cx);
            assert!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx)
                    .selected_identity_id
                    .unwrap_or_default()
                    .is_empty()
            );
            let saved = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("standalone-identity")
                .unwrap();
            assert_eq!(saved.identity_id.as_deref(), Some(""));
        });
    });
}

#[::core::prelude::v1::test]
fn imported_desktop_default_retains_its_separate_ssh_port_on_save() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut host = Host {
                id: "imported-desktop".into(),
                label: "Old desktop".into(),
                hostname: "desktop.invalid".into(),
                port: Some(3399),
                protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Rdp)),
                ..Default::default()
            };
            host.extras.insert(
                "protocols".into(),
                serde_json::json!([{"protocol":"ssh","port":2201,"enabled":true}]),
            );
            s.vault_runtime
                .as_mut()
                .unwrap()
                .upsert_host(host.clone())
                .unwrap();
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            s.open_edit_host_aside(&host.id, w, cx);
            let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(draft.active_protocol_tab, Some(HostProtocol::Rdp));
            assert_eq!(draft.legacy_primary_desktop, Some(HostProtocol::Rdp));
            assert_eq!(s.aside_port_input.read(cx).value().to_string(), "2201");
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_RDP_PORT, cx), "3399");
            UiInputRegistry::set_value(KEY_RDP_PORT, "3401", w, cx);
            s.handle_vault_action(VaultAction::SelectAsideProtocol(HostProtocol::Ssh), w, cx);
            s.aside_port_input
                .update(cx, |i, cx| i.set_value("2202", w, cx));
            s.save_host_form(cx).unwrap();
            s.open_edit_host_aside(&host.id, w, cx);
            let saved = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host(&host.id)
                .unwrap();
            assert_eq!(saved.protocol, host.protocol);
            assert_eq!(saved.port, Some(3401));
            assert_eq!(super::super::host_protocol::ssh_dial_port(saved), 2202);
            assert_eq!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).active_protocol_tab,
                Some(HostProtocol::Rdp)
            );
        });
    });
}

#[::core::prelude::v1::test]
fn inherited_desktop_settings_and_fixed_resolution_follow_the_editor() {
    use crate::chrome::vault::aside::desktop_settings::{HEIGHT, WIDTH};
    use netcatty_domain::models::{GroupConfig, RdpResolutionMode};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group("Outer").unwrap();
            vault.create_group("Outer/Team").unwrap();
            let group = GroupConfig {
                path: "Outer".into(),
                rdp_config: Some(RdpConfig {
                    resolution_mode: Some(RdpResolutionMode::Fixed),
                    width: Some(1366),
                    height: Some(768),
                    audio_enabled: Some(false),
                    security_mode: Some(RdpSecurityMode::Tls),
                    ..Default::default()
                }),
                vnc_config: Some(VncConfig {
                    scaling_mode: Some(VncScalingMode::Actual),
                    view_only: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            };
            vault
                .save_group_with_identities("Outer", "Outer", Some(group), vec![])
                .unwrap();
            let host = Host {
                id: "inherited-desktop".into(),
                label: "Inherited".into(),
                hostname: "host.invalid".into(),
                group: Some("Outer/Team".into()),
                protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
                rdp_config: Some(RdpConfig {
                    enabled: Some(true),
                    ..Default::default()
                }),
                vnc_config: Some(VncConfig {
                    enabled: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            };
            vault.upsert_host(host.clone()).unwrap();
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                "Outer/Team",
            );
            s.open_edit_host_aside(&host.id, w, cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), WIDTH, cx), "1366");
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), HEIGHT, cx), "768");
            let candidate = s.host_form_value(cx).unwrap();
            assert_eq!(candidate.rdp_config.unwrap().width, None);
            assert_eq!(candidate.vnc_config.unwrap().scaling_mode, None);
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "host-aside-protocol-bar-rdp");
    scroll_click(&mut ui, "hostDetails.rdp.audio");
    scroll_click(&mut ui, WIDTH);
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input("1600");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a backspace" } else { "ctrl-a backspace" });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), WIDTH, cx), "");
            let candidate = s.host_form_value(cx).unwrap().rdp_config.unwrap();
            assert_eq!(
                candidate.width,
                Some(1600),
                "connection test uses last valid size"
            );
            assert_eq!(candidate.height, None);
            assert_eq!(
                candidate.audio_enabled,
                Some(true),
                "toggles the inherited setting"
            );
            s.select_host_protocol_tab(HostProtocol::Ssh, w, cx);
            assert!(s.save_host_form(cx).is_err());
            assert_eq!(
                HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx).active_protocol_tab,
                Some(HostProtocol::Rdp)
            );
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, WIDTH);
    ui.simulate_input("1680");
    scroll_click(&mut ui, "host-aside-protocol-bar-vnc");
    scroll_click(&mut ui, "hostDetails.vnc.viewOnly");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.save_host_form(cx).unwrap();
            s.open_edit_host_aside("inherited-desktop", w, cx);
            let candidate = s.host_form_value(cx).unwrap();
            let r = candidate.rdp_config.unwrap();
            assert_eq!(r.width, Some(1680));
            assert_eq!(r.height, None);
            assert_eq!(r.security_mode, None);
            assert_eq!(r.resolution_mode, None);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), HEIGHT, cx), "768");
            let v = candidate.vnc_config.unwrap();
            assert_eq!(v.scaling_mode, None);
            assert_eq!(v.view_only, Some(false));
        });
    });
}
