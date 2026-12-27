use super::*;
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
#[::core::prelude::v1::test]
fn quick_connect_jump_server_presets_match_original_login_and_detach_on_edit() {
    use OverlayAction::*;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w,cx|{
        shell.update(cx, |s,cx|{
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(serde_json::json!([
                {"id":"match","label":"Jump","username":"ops@asset","authMethod":"key","keyId":"missing","created":1},
                {"id":"different","label":"Operator","username":"ops","authMethod":"key","keyId":"missing","created":1},
                {"id":"blank","label":"Blank","username":"","authMethod":"password","created":1}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            assert!(s.open_quick_connect_from_input("ops@asset@jump.invalid",w,cx));
            let (_, options) = s.quick_options();
            assert_eq!(options.len(),1);
            assert_eq!(options[0].id,"match");
            s.handle_quick_wizard(QuickConnectSelectIdentity(Some("different".into())),w,cx);
            assert!(s.quick_connect.selected_identity_id.is_none());
        });
        w.render_frame(cx);
    });
    let dialog = ui.debug_bounds("quick-connect-dialog").unwrap();
    assert_eq!(dialog.size.width, px(560.));
    assert!((f32::from(dialog.center().y) - 450.).abs() <= 1.);
    let ssh = ui.debug_bounds("qc-ssh").unwrap();
    assert_eq!(ssh.size.height, px(68.));
    assert_eq!(ui.debug_bounds("qc-rdp").unwrap().top() - ssh.bottom(), px(12.));
    assert_eq!(ui.debug_bounds("qc-port-ssh").unwrap().size, size(px(78.), px(28.)));
    click(&mut ui, "qc-identities-chevron");
    assert!(ui.debug_bounds("qc-identities-opt-1").is_none());
    click(&mut ui, "qc-identities-opt-0");
    click(&mut ui, "qc-next");
    click(&mut ui, "qc-next");
    assert!(ui.debug_bounds("qc-unavailable").is_some());
    let next = ui.debug_bounds("qc-next").unwrap();
    let arrow = ui.debug_bounds("qc-save-menu").unwrap();
    assert_eq!(next.right(), arrow.left());
    assert_eq!(next.center().y, arrow.center().y);
    click(&mut ui, "qc-save-menu");
    assert!(ui.debug_bounds("qc-save-dropdown").is_none());
    click(&mut ui, "qc-next");
    assert!(ui.debug_bounds("qc-unavailable").is_some());
    click(&mut ui, "qc-back");
    ui.update(|w, cx| {
        assert!(shell
            .read(cx)
            .quick_connect_username_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(w));
    });
    ui.simulate_keystrokes("x");
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.quick_connect.selected_identity_id.is_none());
            assert!(s.quick_connect.selected_key_id.is_none());
            assert_eq!(s.quick_options().1.len(), 1);
            assert!(s.open_quick_connect_from_input("initial@host.invalid", w, cx));
            assert_eq!(s.quick_options().1.len(), 3);
            for action in [
                QuickConnectSelectIdentity(None),
                QuickConnectSetProtocol(HostProtocol::Telnet),
            ] {
                s.handle_quick_wizard(QuickConnectSelectIdentity(Some("different".into())), w, cx);
                assert_eq!(s.quick_connect_username_input.read(cx).value(), "ops");
                s.handle_quick_wizard(action, w, cx);
                assert_eq!(s.quick_connect_username_input.read(cx).value(), "initial");
                assert!(s.quick_connect.selected_identity_id.is_none());
                assert!(s.quick_connect.selected_key_id.is_none());
            }
            assert!(s.vault_runtime.as_ref().unwrap().payload().hosts.is_empty());
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn quick_connect_featured_ties_preserve_vault_order_across_groups_and_limit_recent_to_six() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(1100.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = (0..9)
                .map(|i| Host {
                    id: format!("tie{i}"),
                    hostname: format!("host{i}.invalid"),
                    label: "Same label".into(),
                    pinned: Some(i < 2),
                    group: (i == 1 || i == 8).then(|| "Lab".into()),
                    last_connected_at: Some(100),
                    ..Default::default()
                })
                .collect();
            vault.replace_payload(data).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.ungrouped_hosts = s
                .groups
                .iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts
                .clone();
            s.groups.retain(|g| !g.path.is_empty());
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = VaultViewMode::Grid;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let pinned = ui.debug_bounds("vault-hosts-pinned").unwrap();
    let recent = ui.debug_bounds("vault-hosts-recent").unwrap();
    let first = ui.debug_bounds("vault-host-card-tie0").unwrap();
    let second = ui.debug_bounds("vault-host-card-tie1").unwrap();
    assert!(pinned.contains(&first.center()) && pinned.contains(&second.center()));
    assert!(first.left() < second.left());
    for id in [
        "vault-host-card-tie2",
        "vault-host-card-tie3",
        "vault-host-card-tie4",
        "vault-host-card-tie5",
        "vault-host-card-tie6",
        "vault-host-card-tie7",
    ] {
        let card = ui.debug_bounds(id).unwrap();
        assert!(recent.contains(&card.center()));
    }
    let overflow = ui.debug_bounds("vault-host-card-tie8").unwrap();
    assert!(overflow.top() > recent.bottom());
    app.quit();
}

#[::core::prelude::v1::test]
fn quick_connect_identity_search_keyboard_clear_and_escape_never_connect() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(1000.)));
    ui.update(|w,cx| {
        shell.update(cx, |s,cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.identities = serde_json::from_value(serde_json::json!([
                {"id":"a","label":"North","username":"operator","authMethod":"password","created":1},
                {"id":"b","label":"South","username":"service","authMethod":"password","created":1},
                {"id":"c","label":"West","username":"guest","authMethod":"password","created":1}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            assert!(s.open_quick_connect_from_input("initial@host.invalid",w,cx));
        });
        w.render_frame(cx);
    });
    let keys = |ui: &mut VisualTestContext, strokes: &str| {
        ui.simulate_keystrokes(strokes);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let check =
        |ui: &mut VisualTestContext, expanded: bool, text: &str, id: Option<&str>, login: &str| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                let state = &s.quick_connect;
                assert_eq!(state.step, QuickConnectStep::Protocol);
                assert_eq!(state.identity_dropdown_open, expanded);
                assert_eq!(
                    state.identity_search.as_ref().unwrap().read(cx).value(),
                    text
                );
                assert_eq!(state.selected_identity_id.as_deref(), id);
                assert_eq!(s.quick_connect_username_input.read(cx).value(), login);
            });
        };
    click(&mut ui, "qc-identities-trigger");
    check(&mut ui, true, "", None, "initial");
    keys(&mut ui, "s e r");
    check(&mut ui, true, "ser", None, "initial");
    assert!(ui.debug_bounds("qc-identities-opt-0").is_some());
    assert!(ui.debug_bounds("qc-identities-opt-1").is_none());
    assert!(ui.debug_bounds("qc-identities-opt-2").is_none());
    keys(&mut ui, "enter");
    check(&mut ui, false, "South", Some("b"), "service");
    click(&mut ui, "qc-identities-chevron");
    keys(
        &mut ui,
        if cfg!(target_os = "macos") {
            "cmd-a z z"
        } else {
            "ctrl-a z z"
        },
    );
    keys(&mut ui, "enter");
    check(&mut ui, true, "zz", Some("b"), "service");
    keys(&mut ui, "escape");
    check(&mut ui, false, "South", Some("b"), "service");
    click(&mut ui, "qc-identities-chevron");
    keys(&mut ui, "up");
    keys(&mut ui, "enter");
    check(&mut ui, false, "West", Some("c"), "guest");
    click(&mut ui, "qc-identities-clear");
    check(&mut ui, false, "", None, "initial");
    click(&mut ui, "qc-identities-chevron");
    keys(&mut ui, "n o r");
    keys(&mut ui, "enter");
    check(&mut ui, false, "North", Some("a"), "operator");
    click(&mut ui, "qc-identities-chevron");
    keys(
        &mut ui,
        if cfg!(target_os = "macos") {
            "cmd-a z"
        } else {
            "ctrl-a z"
        },
    );
    click(&mut ui, "qc-ssh");
    check(&mut ui, false, "North", Some("a"), "operator");
    click(&mut ui, "qc-identities-chevron");
    click(&mut ui, "qc-identities-clear");
    check(&mut ui, true, "", None, "initial");
    keys(&mut ui, "n o r");
    keys(&mut ui, "enter");
    click(&mut ui, "qc-next");
    click(&mut ui, "qc-next");
    click(&mut ui, "qc-detach");
    keys(&mut ui, "x");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.quick_connect_password_input.read(cx).value(), "x");
        assert!(s.quick_connect.selected_identity_id.is_none());
    });
    click(&mut ui, "qc-close");
    ui.update(|_, cx| assert!(shell.read(cx).quick_connect.identity_search.is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn quick_connect_desktop_defaults_and_optional_vnc_username_enter() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.open_quick_connect_from_input("rdp://CORP\\Admin@127.0.0.1:3390", w, cx));
            assert_eq!(
                s.quick_login_fields("Admin".into(), "".into()),
                ("Admin".into(), "CORP".into())
            );
            assert_eq!(
                s.quick_login_fields("Local".into(), "WORK".into()),
                ("Local".into(), "WORK".into())
            );
            assert!(s.open_quick_connect_from_input("vnc://guest@127.0.0.1:5959", w, cx));
            assert_eq!(
                s.quick_login_fields("".into(), "".into()),
                ("guest".into(), "".into())
            );
        });
        w.render_frame(cx);
    });
    click(&mut ui, "qc-next");
    click(&mut ui, "qc-optional-username-input");
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.quick_connect.open);
        assert_eq!(s.quick_connect.step, QuickConnectStep::Auth);
        assert!(s.transient_hosts.is_empty());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn quick_connect_compact_window_keeps_actions_visible_and_ports_editable() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(760.), px(540.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.open_quick_connect_from_input("jump.invalid", w, cx));
        });
        w.render_frame(cx);
    });
    let dialog = ui.debug_bounds("quick-connect-dialog").unwrap();
    assert!(dialog.top() >= px(0.) && dialog.bottom() <= px(540.));
    assert!(dialog.contains(&ui.debug_bounds("qc-next").unwrap().center()));
    click(&mut ui, "qc-port-rdp");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input("3393");
    ui.run_until_parked();
    ui.update(|w, cx| {
        w.render_frame(cx);
        let state = &shell.read(cx).quick_connect;
        assert_eq!(state.protocol, HostProtocol::Rdp);
        assert_eq!(state.port, 3393);
    });
    click(&mut ui, "qc-back");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(!s.quick_connect.open);
        assert!(s.transient_hosts.is_empty());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn quick_wizard_manual_key_survives_telnet_round_trip_under_password_mode() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(size(px(1250.), px(950.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.keys = serde_json::from_value(serde_json::json!([
                {"id":"manual","label":"Manual","type":"ED25519","privateKey":"synthetic",
                 "source":"imported","category":"key","created":1}
            ])).unwrap();
            vault.replace_payload(data).unwrap();
            assert!(s.open_quick_connect_from_input("alice@host.invalid", w, cx));
        });
        w.render_frame(cx);
    });
    for id in [
        "qc-next", "qc-next", "qc-key-mode", "qc-key-manual", "qc-back", "qc-back",
        "qc-telnet", "qc-ssh", "qc-next", "qc-next",
    ] {
        click(&mut ui, id);
    }
    ui.read(|cx| {
        let s = shell.read(cx);
        let (keys, identities) = s.quick_options();
        assert!(s.quick_connect.auth_method == Auth::Password);
        assert!(!s.quick_connect.can_proceed("host.invalid", "alice", "", &keys, &identities));
    });
    click(&mut ui, "qc-key-mode");
    ui.read(|cx| {
        let s = shell.read(cx);
        let (keys, identities) = s.quick_options();
        assert_eq!(s.quick_connect.selected_key_id.as_deref(), Some("manual"));
        assert!(s.quick_connect.can_proceed("host.invalid", "alice", "", &keys, &identities));
        assert!(s.vault_runtime.as_ref().unwrap().payload().hosts.is_empty());
    });
    app.quit();
}
