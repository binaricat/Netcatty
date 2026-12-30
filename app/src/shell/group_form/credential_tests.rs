use super::super::ui_test_support::{click, offline_window, scroll_click};
use super::*;
use crate::chrome::vault::aside::group_protocols::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn manual_group_credentials_suppress_parent_and_identity_clear_drops_old_secrets() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w,cx| shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut data=vault.payload().clone();
        data.custom_groups=vec!["Root".into(),"Root/Child".into()];
        data.identities=serde_json::from_value(serde_json::json!([
            {"id":"shared","label":"Shared","username":"test","authMethod":"password","password":"fixture","created":1}
        ])).unwrap();
        data.group_configs=serde_json::from_value(serde_json::json!([
            {"path":"Root","identityId":"shared","authMethod":"password","telnetIdentityId":"shared"},
            {"path":"Root/Child","protocol":"ssh","authMethod":"key","identityFilePaths":["/fictional/key"],"password":"obsolete","savePassword":true,"telnetPassword":"fixture-telnet"}
        ])).unwrap();
        vault.replace_payload(data).unwrap();
        s.refresh_named_rows();
        s.open_group_form("Root/Child",w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("group-aside.username-suggest-trigger")
        .is_some());
    scroll_click(&mut ui, "group-protocol-telnet");
    assert!(ui
        .debug_bounds("group-aside.telnet.user-suggest-trigger")
        .is_some());
    scroll_click(&mut ui, "group-protocol-ssh");
    scroll_click(&mut ui, KEY_GROUP_IDENTITY);
    scroll_click(&mut ui, "group-aside.identity-list-option-2");
    ui.update(|w, cx| {
        let val = |key| UiInputRegistry::value(w.window_handle().window_id(), key, cx);
        assert_eq!(val(KEY_GROUP_USER), "test");
        assert_eq!(val(AUTH), "Password");
        assert_eq!(val(KEY_PATHS), "[]");
        assert!(val(SSH_PASS).is_empty() && val(SSH_SAVE).is_empty());
    });
    scroll_click(&mut ui, "group-unlink-identity");
    ui.update(|w, cx| {
        let val = |key| UiInputRegistry::value(w.window_handle().window_id(), key, cx);
        assert!(val(KEY_GROUP_USER).is_empty() && val(AUTH).is_empty());
    });
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let g = vault
                .group_for_edit(
                    vault
                        .payload()
                        .group_configs
                        .iter()
                        .find(|g| g.path == "Root/Child")
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(g.identity_id.as_deref(), Some(""));
            assert!(g.password.is_none() && g.username.is_none() && g.save_password.is_none());
            assert!(g.auth_method.is_none() && g.identity_file_paths.is_none());
            assert!(g.telnet_password.as_deref() == Some("fixture-telnet"));
            s.open_group_form("Root/Child", w, cx);
            UiInputRegistry::set_value(KEY_GROUP_USER, "new-user", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let g = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Root/Child")
            .unwrap();
        assert_eq!(g.identity_id.as_deref(), Some(""));
        assert_eq!(g.username.as_deref(), Some("new-user"));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn moving_group_updates_ssh_switches_and_mosh_removes_x11() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Root".into(), "Root/Child".into(), "Production".into()];
            data.group_configs = serde_json::from_value(serde_json::json!([
                {"path":"Root","moshEnabled":true},
                {"path":"Root/Child","protocol":"ssh","x11Forwarding":true},
                {"path":"Production","authMethod":"key"}
            ]))
            .unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Root/Child", w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds(KEY_GROUP_X11).is_none());
    click(&mut ui, "group-aside.parent-trigger");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("Production");
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_keystrokes("down enter");
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, KEY_GROUP_MOSH);
    ui.update(|w, cx| {
        let val = |key| UiInputRegistry::value(w.window_handle().window_id(), key, cx);
        assert_eq!(val(KEY_GROUP_PARENT), "Production");
        assert_eq!(val(KEY_GROUP_MOSH), "true");
        assert_eq!(val(KEY_GROUP_X11), "");
        assert_eq!(val(AUTH), "");
    });
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let g = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Production/Child")
            .unwrap();
        assert_eq!(g.mosh_enabled, Some(true));
        assert!(g.x11_forwarding.is_none() && g.auth_method.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn desktop_use_host_credentials_discards_pending_password_on_toggle_back() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut data=vault.payload().clone();
        data.custom_groups=vec!["Lab".into()];
        data.group_configs=serde_json::from_value(serde_json::json!([
            {"path":"Lab","rdpConfig":{"port":3391,"username":"obsolete"},"vncConfig":{"port":5910,"username":"obsolete"}}
        ])).unwrap();
        vault.replace_payload(data).unwrap();
        s.refresh_named_rows();
        s.open_group_form("Lab",w,cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    for (tab, share, pass, user) in [
        ("group-protocol-rdp", RDP_SHARE, RDP_PASS, RDP_USER),
        ("group-protocol-vnc", VNC_SHARE, VNC_PASS, VNC_USER),
    ] {
        scroll_click(&mut ui, tab);
        ui.update(|w, cx| {
            UiInputRegistry::set_value(pass, "fixture", w, cx);
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("group-manual-credential-hint").is_some());
        scroll_click(&mut ui, share);
        assert!(ui.debug_bounds("group-manual-credential-hint").is_none());
        if share == RDP_SHARE {
            assert!(ui.debug_bounds("group-rdp-domain").is_some());
            ui.update(|w, cx| { UiInputRegistry::set_value(RDP_DOMAIN, "EXAMPLE", w, cx); });
        }
        scroll_click(&mut ui, share);
        ui.update(|w, cx| {
            let val = |key| UiInputRegistry::value(w.window_handle().window_id(), key, cx);
            assert_eq!(val(share), "false");
            assert!(val(pass).is_empty() && val(user).is_empty());
        });
    }
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let g = vault
            .payload()
            .group_configs
            .iter()
            .find(|g| g.path == "Lab")
            .unwrap();
        assert!(vault.payload().identities.is_empty());
        assert_eq!(g.rdp_config.as_ref().unwrap().domain.as_deref(), Some("EXAMPLE"));
        assert!(g.rdp_config.as_ref().unwrap().username.is_none());
        assert!(g.vnc_config.as_ref().unwrap().username.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_key_paths_enter_and_detach_preserve_order_and_release_auth_override() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Root".into(), "Root/Child".into(), "Orphan".into()];
            data.group_configs = serde_json::from_value(serde_json::json!([
                {"path":"Root","protocol":"ssh","authMethod":"key"},
                {"path":"Root/Child","protocol":"ssh"},
                {"path":"Orphan","protocol":"ssh","authMethod":"certificate","identityFileId":"missing"}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.open_group_form("Root/Child", w, cx);
        });
    });
    ui.update(|w, cx| w.render_frame(cx));
    for text in ["  /fixture/first  ", "/fixture/second", "/fixture/first"] {
        scroll_click(&mut ui, "group-ssh-path-input");
        ui.simulate_input(text);
        ui.simulate_keystrokes("enter");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), NEW_PATH, cx), "");
        });
    }
    scroll_click(&mut ui, "group-ssh-remove-path-0");
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let child = vault.payload().group_configs.iter().find(|g| g.path == "Root/Child").unwrap();
            assert_eq!(child.auth_method, Some(HostAuthMethod::Key));
            assert_eq!(child.identity_file_paths, Some(vec!["/fixture/second".into(), "/fixture/first".into()]));
            s.open_group_form("Root/Child", w, cx);
        });
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-ssh-remove-path-1");
    scroll_click(&mut ui, "group-ssh-remove-path-0");
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let child = vault.payload().group_configs.iter().find(|g| g.path == "Root/Child").unwrap();
            assert!(child.auth_method.is_none() && child.identity_file_paths.is_none());
            s.open_group_form("Orphan", w, cx);
        });
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "group-ssh-remove-key");
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let group = vault.payload().group_configs.iter().find(|g| g.path == "Orphan").unwrap();
        assert!(group.auth_method.is_none() && group.identity_file_id.is_none());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn group_inherited_certificate_picker_binds_only_certificate_and_pins_method() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Root".into(), "Root/Child".into()];
            data.group_configs = serde_json::from_value(serde_json::json!([
                {"path":"Root","protocol":"ssh","authMethod":"certificate"},
                {"path":"Root/Child","protocol":"ssh"}
            ])).unwrap();
            data.keys = serde_json::from_value(serde_json::json!([
                {"id":"ordinary","label":"Ordinary","type":"RSA","privateKey":"fixture","source":"imported","category":"key","created":1},
                {"id":"attached","label":"Attached","type":"RSA","privateKey":"fixture","certificate":"attached-cert","source":"imported","category":"key","created":1},
                {"id":"cert","label":"Test","type":"RSA","privateKey":"fixture","certificate":"synthetic-certificate","source":"imported","category":"certificate","created":2}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            s.vault_subpages.keychain = vault.to_ui_subpages().keychain;
            s.refresh_named_rows();
            s.open_group_form("Root/Child", w, cx);
        });
    });
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, KEY_FILE);
    assert!(ui.debug_bounds("group-aside.ssh.key-list-option-2").is_none());
    scroll_click(&mut ui, "group-aside.ssh.key-list-option-1");
    assert!(ui.debug_bounds("group-ssh-remove-key").is_some());
    click(&mut ui, "group-details-save-btn");
    ui.update(|_, cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        let group = vault.payload().group_configs.iter().find(|g| g.path == "Root/Child").unwrap();
        assert_eq!(group.auth_method, Some(HostAuthMethod::Certificate));
        assert_eq!(group.identity_file_id.as_deref(), Some("cert"));
    });
    app.quit();
}
