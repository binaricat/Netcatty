use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn repaired_note_ids_survive_host_move_and_rebind_on_reopen() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut payload = vault.payload().clone();
    payload.notes = ["first", "second"].map(|title| serde_json::from_value(serde_json::json!({
        "id":"duplicate", "title":title, "content":title, "createdAt":1, "updatedAt":2,
        "linkedHostIds":["moving"]
    })).unwrap()).into();
    payload.hosts = vec![netcatty_domain::models::Host {
        id: "moving".into(), hostname: "fixture.invalid".into(), group: Some("Old".into()),
        username: String::new(), ..Default::default()
    }];
    payload.group_configs = [("Old", "before", 2201), ("New", "after", 2202)].map(|(path, user, port)| GroupConfig {
        path: path.into(), username: Some(user.into()), port: Some(port), ..Default::default()
    }).into();
    vault.replace_payload(payload).unwrap();
    let notes = vault.payload().notes.clone();
    assert_eq!(notes[0].id, "duplicate");
    assert_ne!(notes[1].id, notes[0].id);
    for (group, user, port) in [("Old", "before", 2201), ("New", "after", 2202)] {
        let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
        ui.update(|_, cx| shell.update(cx, |s, _| {
            let host = s.resolved_session_host("", "moving").unwrap();
            assert_eq!(host.username, user);
            assert_eq!(host.port, Some(port));
            let vault = s.vault_runtime.as_mut().unwrap();
            assert_eq!(vault.payload().notes, notes);
            assert_eq!(vault.find_domain_host("moving").unwrap().group.as_deref(), Some(group));
            if group == "Old" {
                assert_eq!(vault.move_hosts_to_group(&["moving".into()].into(), "New").unwrap(), 1);
            }
        }));
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn root_group_dialog_matches_default_size_and_cancel_keeps_vault_clean() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1250.), px(900.)));
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.set_active_tab_id(VAULT_TAB_ID.into());
        s.handle_vault_action(VaultAction::OpenModal(VaultModal::NewGroup), w, cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    let dialog = ui.debug_bounds("vault-modal-dialog").unwrap();
    assert_eq!(dialog.size.width, px(512.));
    assert!((dialog.size.height - px(249.)).abs() <= px(1.));
    ui.simulate_input("Unsaved");
    click(&mut ui, "vault-modal-cancel");
    ui.read(|cx| {
        let shell = shell.read(cx);
        assert!(shell.vault_modal.is_none());
        assert!(!shell.vault_runtime.as_ref().unwrap().payload().custom_groups.iter().any(|g| g == "Unsaved"));
    });
}

#[::core::prelude::v1::test]
fn new_subgroup_dialog_keeps_parent_and_creates_on_enter() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        vault.create_group("Ops").unwrap();
        s.groups = vault.to_ui_host_groups();
        s.set_active_tab_id(VAULT_TAB_ID.into());
        s.vault_view_mode = VaultViewMode::Grid;
        s.handle_vault_action(VaultAction::NewSubgroup("Ops".into()), w, cx);
    }));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("vault-modal-dialog").unwrap().size.width, px(512.));
    assert_eq!(ui.debug_bounds("vault-modal-confirm-group").unwrap().size.height, px(40.));
    ui.simulate_keystrokes("enter");
    ui.update(|_, cx| {
        assert_eq!(shell.read(cx).vault_modal, Some(VaultModal::NewGroup));
        assert!(shell.read(cx).new_group_input.read(cx).value().is_empty());
    });
    ui.simulate_keystrokes("w e b enter");
    ui.update(|w, cx| {
        assert!(shell.read(cx).vault_modal.is_none());
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert!(vault.payload().custom_groups.iter().any(|g| g == "Ops/web"));
        w.render_frame(cx);
    });
    click(&mut ui, "vault-group-card-Ops");
    assert!(ui.debug_bounds("vault-group-card-Ops/web").is_some());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.handle_vault_action(VaultAction::OpenModal(VaultModal::NewGroup), w, cx);
        assert_eq!(s.new_group_parent.as_deref(), Some("Ops"));
    }));
    ui.update(|w,cx| w.render_frame(cx));
    click(&mut ui, "vault-modal-cancel");
    ui.update(|_, cx| assert!(shell.read(cx).new_group_parent.is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn edit_group_from_list_moves_descendants_and_changes_their_real_connection_config() {
    let root =
        std::env::temp_dir().join(format!("netcatty-group-edit-{}", uuid::Uuid::new_v4()));
    let (mut app, shell, mut ui) = window(&root);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec![
                "Production".into(),
                "Production/Web".into(),
                "Staging".into(),
            ];
            payload.hosts = vec![netcatty_domain::models::Host {
                id: "web".into(),
                label: "Web".into(),
                hostname: "web.invalid".into(),
                group: Some("Production/Web".into()),
                username: "".into(),
                ..Default::default()
            }];
            payload.group_configs = vec![
                GroupConfig {
                    path: "Production".into(),
                    charset: Some("UTF-8".into()),
                    ..Default::default()
                },
                GroupConfig {
                    path: "Production/Web".into(),
                    notes: Some("retain".into()),
                    ..Default::default()
                },
            ];
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.ungrouped_hosts.clear();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_view_mode = crate::model::VaultViewMode::Grid;
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-group-edit-Production");
    assert!(ui.debug_bounds("vault-session-actions").unwrap().size.width > px(100.));
    assert_eq!(ui.debug_bounds("vault-serial-btn").unwrap().size.height, px(40.));
    for (bad_name, error) in [
        ("bad/name", "vault.groups.errors.invalidChars"),
        ("bad\\name", "vault.groups.errors.invalidChars"),
        (" Staging ", "vault.groups.errors.duplicatePath"),
    ] {
        ui.update(|w, cx| UiInputRegistry::set_value(KEY_GROUP_NAME, bad_name, w, cx));
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "group-aside-save-check");
        assert!(ui.debug_bounds("group-aside-name-error").is_some());
        ui.update(|w, cx| {
            let draft = HostAsideInteractiveState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(draft.group_protocols.name_error.unwrap().2, error);
            UiInputRegistry::set_value(KEY_GROUP_NAME, "Production", w, cx);
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("group-aside-name-error").is_none());
    }
    super::super::ui_test_support::scroll_click(&mut ui,"group-protocol-add");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Group));
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_ENCODING, cx), "UTF-8");
            UiInputRegistry::set_value(KEY_GROUP_NAME, "Staging", w, cx);
            assert!(s.save_group_form(cx).is_err());
            assert_eq!(s.vault_aside, Some(VaultAsideKind::Group));
            for (key, value) in [
                (KEY_GROUP_NAME, "Europe"),
                (KEY_GROUP_PARENT, "Staging"),
                (KEY_GROUP_USER, "operator"),
                (KEY_GROUP_PORT, "2222"),
                (KEY_GROUP_NOTES, "ops"),
                (KEY_GROUP_NETWORK, "true"),
                (KEY_GROUP_WEIGHT, "700"),
                (KEY_GROUP_BACKSPACE, "ctrl-h"),
            ] {
                UiInputRegistry::set_value(key, value, w, cx);
            }
        })
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                w,
                cx,
            )
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_SUB_ENV_KEY, " DEPLOY_ENV ", w, cx);
        UiInputRegistry::set_value(KEY_SUB_ENV_VAL, " eu ", w, cx);
    });
    click(&mut ui, "sub-env-add-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::PopHostAsideSubPanel, w, cx)
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    super::super::ui_test_support::scroll_click(&mut ui, "group-aside-open-proxy");
    click(&mut ui, "host-proxy-source");
    click(&mut ui, "host-proxy-source-list-option-0");
    click(&mut ui, "host-proxy-save");
    click(&mut ui, "group-details-save-btn");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.vault_aside.is_none());
            let v = s.vault_runtime.as_ref().unwrap();
            assert_eq!(
                v.find_domain_host("web").unwrap().group.as_deref(),
                Some("Staging/Europe/Web")
            );
            let effective = s.resolved_session_host("", "web").unwrap();
            assert_eq!(effective.username, "operator");
            assert_eq!(effective.port, Some(2222));
            assert_eq!(effective.device_type.as_deref(), Some("network"));
            assert_eq!(effective.font_weight, Some(700));
            assert_eq!(effective.backspace_behavior.as_deref(), Some("ctrl-h"));
            let env = effective.environment_variables.as_deref().unwrap();
            assert!(env
                .iter()
                .any(|e| e.name == "DEPLOY_ENV" && e.value == " eu "));
            assert_eq!(effective.charset.as_deref(), Some("UTF-8"));
            let child = v
                .payload()
                .group_configs
                .iter()
                .find(|g| g.path == "Staging/Europe/Web")
                .unwrap();
            assert_eq!(child.notes.as_deref(), Some("retain"));
            let mut entry = crate::runtime::vault_runtime::domain_host_to_ui(
                v.find_domain_host("web").unwrap(),
            );
            entry.protocol = HostProtocol::Ssh;
            let Some(TerminalLaunchSpec::Ssh(config)) =
                s.terminal_launch_for_host("", &entry, None)
            else {
                panic!("Expected SSH")
            };
            assert_eq!(config.port, 2222);
            assert_eq!(config.username, "operator");
            assert!(config.proxy.is_none());
            s.open_group_form("Staging/Europe", w, cx);
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_NOTES, cx), "ops");
            assert_eq!(UiInputRegistry::value(w.window_handle().window_id(), KEY_GROUP_PARENT, cx), "Staging");
            s.handle_vault_action(
                VaultAction::OpenHostAsideSubPanel(HostAsideSubPanel::EnvVars),
                w,
                cx,
            );
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "env-del-0");
    click(&mut ui, "host-details-sub-panel-back");
    click(&mut ui, "group-details-save-btn");
    let reopened = VaultRuntime::open_in_dir(root.clone(), true).unwrap();
    let edited = reopened
        .payload()
        .group_configs
        .iter()
        .find(|g| g.path == "Staging/Europe")
        .unwrap();
    assert_eq!(edited.environment_variables, Some(Vec::new()));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_group_form("Staging/Europe", w, cx));
        w.render_frame(cx);
    });
    super::super::ui_test_support::scroll_click(&mut ui, "group-protocol-remove");
    click(&mut ui, "group-details-save-btn");
    let reopened = reopened.reopen().unwrap();
    assert!(reopened.payload().group_configs.iter()
        .find(|g| g.path == "Staging/Europe").unwrap().environment_variables.is_none());
    app.quit();
    std::fs::remove_dir_all(root).unwrap();
}
#[::core::prelude::v1::test]
fn group_context_delete_retains_hosts_until_explicitly_selected() {
    let root =
        std::env::temp_dir().join(format!("netcatty-group-context-{}", uuid::Uuid::new_v4()));
    let (mut app, shell, mut ui) = window(&root);
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let v=s.vault_runtime.as_mut().unwrap();
        let mut p=v.payload().clone();
        p.custom_groups=vec!["Keep".into(),"Remove".into(),"Remove/Child".into()];
        for (id,group) in [("retained","Keep"),("deleted","Remove/Child")]{
            p.hosts.push(netcatty_domain::models::Host{id:id.into(),label:id.into(),group:Some(group.into()),hostname:"fixture.invalid".into(),..Default::default()});
        }
        p.snippets.push(serde_json::from_value(serde_json::json!({"id":"scope","label":"scope","command":"echo","targetGroups":["Keep","Remove/Child"]})).unwrap());
        v.replace_payload(p).unwrap();s.groups=v.to_ui_host_groups();s.set_active_tab_id(VAULT_TAB_ID.into());s.vault_view_mode=crate::model::VaultViewMode::Grid;
    }));
    ui.update(|w, cx| w.render_frame(cx));
    for (row, remove) in [
        ("vault-group-card-Keep", false),
        ("vault-group-card-Remove", true),
    ] {
        let pos = ui.debug_bounds(row).unwrap().center();
        ui.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: pos,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            button: MouseButton::Right,
            position: pos,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "group-menu-delete");
        ui.update(|w, cx| {
            assert!(crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx)
                .delete_group
                .is_some());
            if remove {
                crate::chrome::vault::VaultUiOverlayState::update(w.window_handle().window_id(), cx, |s| {
                    s.delete_group.as_mut().unwrap().delete_hosts = true
                });
            }
            w.render_frame(cx);
        });
        click(&mut ui, "vault-delete-group-confirm");
    }
    ui.update(|_, cx| {
        let vault = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .reopen()
            .unwrap();
        let p = vault.payload();
        assert!(p.custom_groups.is_empty());
        assert!(p
            .hosts
            .iter()
            .any(|h| h.id == "retained" && h.group.is_none()));
        assert!(p.hosts.iter().all(|h| h.id != "deleted"));
        assert_eq!(
            p.snippets
                .iter()
                .find(|s| s.id == "scope")
                .unwrap()
                .target_groups
                .as_deref(),
            Some([].as_slice())
        );
    });
    app.quit();
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn rename_group_dialog_validates_cascades_subtree_and_updates_selected_path() {
    use crate::chrome::vault::{VaultUiOverlayState, KEY_RENAME_GROUP_INPUT};
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = vec!["Prod".into(), "Prod/West".into(), "Staging".into()];
            payload.group_configs = vec![
                GroupConfig {
                    path: "Prod".into(),
                    username: Some("ops".into()),
                    ..Default::default()
                },
                GroupConfig {
                    path: "Prod/West".into(),
                    port: Some(2222),
                    ..Default::default()
                },
            ];
            payload.hosts = vec![netcatty_domain::models::Host {
                id: "h-west".into(),
                label: "West Web".into(),
                hostname: "10.0.1.5".into(),
                group: Some("Prod/West".into()),
                ..Default::default()
            }];
            payload.snippets = vec![serde_json::from_value(serde_json::json!({
                "id": "sn-1",
                "label": "Restart",
                "command": "uptime",
                "targetGroups": ["Prod", "Prod/West"]
            }))
            .unwrap()];
            vault.replace_payload(payload).unwrap();
            // Ordinary payload replacement must never create a local SSH file binding.
            assert!(!vault.payload().extras.contains_key("managedSources"));
            let file = root.path().join("west-config");
            let source = "Host fixture\n  HostName west.invalid\n";
            std::fs::write(&file, source).unwrap();
            vault.import_managed_ssh(&file, source, Some("Prod/West")).unwrap();
            assert_eq!(vault.payload().extras["managedSources"][0]["groupName"], "Prod/West");
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_selected_group_path = Some("Prod/West".into());
            VaultUiOverlayState::open_rename_group("Prod".into(), w, cx);
        });
        w.render_frame(cx);
    });

    // Invalid slash triggers inline error and keeps dialog open
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_RENAME_GROUP_INPUT, "Bad/Name", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "vault-rename-group-confirm");
    assert!(ui.debug_bounds("vault-rename-group-error").is_some());

    ui.update(|w, cx| UiInputRegistry::focus(KEY_RENAME_GROUP_INPUT, w, cx));
    ui.simulate_keystrokes("left");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-rename-group-error").is_some());
    ui.simulate_keystrokes("backspace");
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-rename-group-error").is_none());

    // Duplicate name triggers inline error and keeps dialog open
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_RENAME_GROUP_INPUT, "Staging", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "vault-rename-group-confirm");
    assert!(ui.debug_bounds("vault-rename-group-error").is_some());

    // Valid rename cascades across custom_groups, group_configs, hosts, managedSources, snippets & selected path
    ui.update(|w, cx| {
        UiInputRegistry::set_value(KEY_RENAME_GROUP_INPUT, "Live", w, cx);
        w.render_frame(cx);
    });
    click(&mut ui, "vault-rename-group-confirm");
    ui.update(|w, cx| {
        assert!(VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx).rename_group.is_none());
        let s = shell.read(cx);
        assert_eq!(s.vault_selected_group_path.as_deref(), Some("Live/West"));
        let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        let p = reopened.payload();
        assert!(p.custom_groups.contains(&"Live".into()));
        assert!(p.custom_groups.contains(&"Live/West".into()));
        assert!(!p.custom_groups.iter().any(|g| g.starts_with("Prod")));
        assert_eq!(
            p.hosts.iter().find(|h| h.id == "h-west").unwrap().group.as_deref(),
            Some("Live/West")
        );
        assert_eq!(
            p.group_configs.iter().find(|c| c.path == "Live/West").unwrap().port,
            Some(2222)
        );
        assert_eq!(
            p.snippets[0].target_groups.as_deref(),
            Some(["Live".to_string(), "Live/West".to_string()].as_slice())
        );
        assert_eq!(
            p.extras["managedSources"][0]["groupName"].as_str(),
            Some("Live/West")
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn bulk_group_delete_reports_only_committed_selections_and_changed_sources() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::chrome::vault::VaultUiOverlayState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    let source = root.path().join("config");
    let body = "Host lab\n  HostName lab.invalid\n";
    std::fs::write(&source, body).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["Lab".into()];
            data.hosts = vec![netcatty_domain::models::Host {
                id: "outside".into(), hostname: "outside.invalid".into(), ..Default::default()
            }];
            vault.replace_payload(data).unwrap();
            s.vault_multi_select = true;
            s.vault_selected_hosts.insert("outside".into());
            VaultUiOverlayState::update(s.input_owner, cx, |o| {
                o.selected_group_paths.insert("Lab".into());
            });
            s.handle_vault_action(VaultAction::RequestRemoveGroups(vec!["Lab".into()], true), w, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.import_managed_ssh(&source, body, Some("Lab/Child")).unwrap();
            vault.update_managed_files().unwrap();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-delete-group-confirm");
    ui.update(|w, cx| {
        let labels = crate::chrome::i18n::Messages::current(cx);
        let last = ToastHub::global().snapshot().pop().unwrap();
        assert_eq!(last.kind, ToastKind::Error);
        assert_eq!(last.message, labels.text("vault.groups.deleteDialog.sourcesChanged"));
        assert!(shell.read(cx).vault_selected_hosts.contains("outside"));
        assert!(VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx).delete_group.is_some());
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::RequestRemoveGroups(vec!["Lab".into()], true), w, cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-delete-group-confirm");
    ui.update(|w, cx| {
        let last = ToastHub::global().snapshot().pop().unwrap();
        assert_eq!(last.kind, ToastKind::Success);
        let labels = crate::chrome::i18n::Messages::current(cx);
        assert_eq!(last.message, labels.format("vault.groups.deleteMultiple.success", &[("count", "2")]));
        assert!(shell.read(cx).vault_selected_hosts.is_empty());
        let overlay = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
        assert!(overlay.selected_group_paths.is_empty());
        assert!(overlay.delete_group.is_none());
    });
}
