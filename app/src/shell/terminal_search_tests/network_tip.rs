use super::*;
use crate::runtime::settings_runtime::SettingsRuntime;
use netcatty_domain::models::Host;
use netcatty_domain::protocol::{NETWORK_DEVICE_TIP_PREFIX, suggest_network_device_mode};
use serde_json::json;

fn device() -> Host {
    serde_json::from_value(json!({"id":"router","label":"Switch","hostname":"example.invalid","protocol":"ssh","distro":"cisco","group":"Rack"})).unwrap()
}

#[::core::prelude::v1::test]
fn network_device_tip_only_for_plain_saved_ssh_and_effective_vendor() {
    assert!(suggest_network_device_mode(&device()));
    for override_ in [
        json!({"deviceType":"network"}),
        json!({"distro":"ubuntu"}),
        json!({"distroMode":"manual","manualDistro":"linux"}),
        json!({"ephemeral":true}),
        json!({"moshEnabled":true}),
        json!({"etEnabled":true}),
        json!({"protocol":"serial"}),
        json!({"protocol":"telnet"}),
        json!({"hostname":"localhost"}),
    ] {
        let mut raw = serde_json::to_value(device()).unwrap();
        raw.as_object_mut()
            .unwrap()
            .extend(override_.as_object().unwrap().clone());
        assert!(
            !suggest_network_device_mode(&serde_json::from_value(raw).unwrap()),
            "{override_}"
        );
    }
    let mut manual = device();
    manual.distro = Some("ubuntu".into());
    manual.distro_mode = Some("manual".into());
    manual.manual_distro = Some("huawei".into());
    assert!(suggest_network_device_mode(&manual));
}

#[::core::prelude::v1::test]
fn network_device_tip_offline_enable_dismiss_and_restart() {
    for enable in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let open = || VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut vault = open();
        vault.create_group("Rack").unwrap();
        vault
            .save_group_settings(
                "Rack",
                "Rack",
                Some(
                    serde_json::from_value(json!({
                        "path":"Rack","port":2222,"username":"inherited"
                    }))
                    .unwrap(),
                ),
            )
            .unwrap();
        vault.upsert_host(device()).unwrap();
        let stored = || open().find_domain_host("router").unwrap().clone();
        let mut expected = stored();
        for restart in [false, true] {
            let (_app, shell, mut ui) = ui_test_support::offline_window(dir.path());
            let pane = ui.update(|w, cx| mount_fixture(&shell, false, w, cx));
            ui.update(|_, cx| {
                let effective = shell.read(cx).resolved_session_host("", "router").unwrap();
                assert_eq!(effective.port, Some(2222));
                pane.read(cx).session.clone().update(cx, |s, cx| {
                    s.protocol = "ssh".into();
                    s.address = "inherited@example.invalid:2222".into();
                    s.network_target = Some(NetcattyShell::terminal_host_endpoint(&effective));
                    s.is_ephemeral = false;
                    s.ephemeral_host = false;
                    s.host_id = Some("router".into());
                    NetcattyShell::apply_terminal_device_profile(s, Some(&effective));
                    cx.notify();
                });
            });
            let frame = |ui: &mut VisualTestContext| {
                for _ in 0..4 {
                    ui.run_until_parked();
                    ui.update(|w, cx| w.render_frame(cx));
                }
            };
            frame(&mut ui);
            if !restart {
                assert!(ui.debug_bounds("terminal-info-Activity").is_none());
                click(&mut ui, "terminal-info-Copy");
                assert_eq!(
                    ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
                    "example.invalid"
                );
                let rect = ui
                    .debug_bounds("network-device-tip")
                    .expect("tip on connected SSH");
                assert_eq!(rect.size.height, px(28.));
                if !enable {
                    ui.update(|_, cx| {
                        pane.read(cx).session.clone().update(cx, |s, cx| {
                            s.config.show_host_info_bar = false;
                            cx.notify();
                        })
                    });
                    frame(&mut ui);
                    let toggle = ui
                        .debug_bounds("terminal-compact-toggle-sess-tab-local-lab")
                        .unwrap();
                    let strip = ui.debug_bounds("network-device-tip").unwrap();
                    assert_eq!(toggle.top() - strip.top(), px(4.));
                    assert!(toggle.left() >= strip.right());
                }
                let settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
                assert_eq!(
                    settings.local_ui::<bool>(&format!("{NETWORK_DEVICE_TIP_PREFIX}router")),
                    Some(true)
                );
                assert_eq!(
                    settings.local_ui::<bool>(&format!("{NETWORK_DEVICE_TIP_PREFIX}other")),
                    None
                );
                assert_eq!(stored(), expected);
                if enable {
                    expected.device_type = Some("network".into());
                }
                click(
                    &mut ui,
                    if enable {
                        "network-tip-enable"
                    } else {
                        "network-tip-dismiss"
                    },
                );
                frame(&mut ui);
            }
            assert!(ui.debug_bounds("network-device-tip").is_none());
            assert_eq!(stored(), expected);
        }
    }
}
