use super::ui_test_support::{menu, window};
use super::*;
use crate::chrome::vault::HostListPreferences;
use netcatty_domain::models::{Host, RdpConfig, VncConfig};

#[::core::prelude::v1::test]
fn host_surface_menus_follow_desktop_defaults_and_vault_preferences() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    ui.simulate_resize(size(px(1050.), px(800.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = ["ask", "default"]
                .map(|behavior| Host {
                    id: behavior.into(),
                    label: behavior.into(),
                    hostname: "example.test".into(),
                    connect_protocol_behavior: Some(behavior.into()),
                    rdp_config: Some(RdpConfig {
                        enabled: Some(true),
                        default_connect: Some(true),
                        ..Default::default()
                    }),
                    vnc_config: Some(VncConfig {
                        enabled: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .to_vec();
            vault.replace_payload(data).unwrap();
            s.ungrouped_hosts = vault
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            s.groups.clear();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
        })
    });
    menu(&mut ui, "vault-host-card-default");
    assert!(ui.debug_bounds("host-ctx-pin").is_some());
    assert!(ui.debug_bounds("host-ctx-rename").is_none());
    assert!(ui.debug_bounds("host-ctx-rdp").is_none());
    for id in [
        "host-ctx-ssh",
        "host-ctx-vnc",
        "host-ctx-system-rdp",
        "host-ctx-system-vnc",
    ] {
        assert!(ui.debug_bounds(id).is_some(), "{id}");
    }
    ui.simulate_keystrokes("escape");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.vault_view_mode = VaultViewMode::Tree;
            cx.notify();
        })
    });
    menu(&mut ui, "vault-tree-host-ask");
    assert!(ui.debug_bounds("host-ctx-pin").is_none());
    let mut last = px(-1.);
    for id in [
        "host-ctx-connect",
        "host-ctx-sftp",
        "host-ctx-ssh",
        "host-ctx-rdp",
        "host-ctx-vnc",
        "host-ctx-browser",
        "host-ctx-system-rdp",
        "host-ctx-system-vnc",
        "host-ctx-edit",
        "host-ctx-rename",
        "host-ctx-dup",
        "host-ctx-copy-address",
        "host-ctx-copy-credentials",
        "host-ctx-del",
    ] {
        let y = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center()
            .y;
        assert!(y > last, "out of order {id}");
        last = y;
    }
    ui.simulate_keystrokes("escape");
    ui.update(|_, cx| cx.global_mut::<HostListPreferences>().show_sftp_tab = false);
    menu(&mut ui, "vault-tree-host-ask");
    assert!(ui.debug_bounds("host-ctx-sftp").is_none());
    assert!(ui.debug_bounds("host-ctx-browser").is_some());
    app.quit();
}
