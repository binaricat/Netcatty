use super::super::ui_test_support::offline_window;
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
fn inline_group_retry_preserves_selected_descendant_until_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let field = ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group("Lab").unwrap();
            vault.create_group("Lab/West").unwrap();
            s.refresh_named_rows();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.vault_selected_group_path = Some("Lab/West".into());
            s.begin_vault_name(VaultListItem::Group("Lab".into()), w, cx);
            let field = s
                .vault_host_viewport
                .inline_name
                .as_ref()
                .unwrap()
                .1
                .clone();
            // A different window takes the requested name after the tree was rendered.
            s.vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap()
                .create_group("Taken")
                .unwrap();
            field
        })
    });
    for (name, accepted) in [
        ("bad/path", false),
        ("Taken", false),
        ("\u{feff} New Lab ", true),
    ] {
        ui.update(|w, cx| {
            field.update(cx, |input, cx| input.set_value(name, w, cx));
            shell.update(cx, |s, cx| {
                s.save_vault_name(&field, cx);
                if !accepted {
                    assert_eq!(s.vault_selected_group_path.as_deref(), Some("Lab/West"));
                    assert_eq!(s.vault_host_viewport.inline_name.as_ref().unwrap().1, field);
                } else {
                    assert_eq!(s.vault_selected_group_path.as_deref(), Some("New Lab/West"));
                    assert!(s.vault_host_viewport.inline_name.is_none());
                    let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                    let groups = &reopened.payload().custom_groups;
                    assert!(groups.iter().any(|g| g == "Taken"));
                    assert!(groups.iter().any(|g| g == "New Lab/West"));
                }
            });
        });
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn inline_group_creation_expands_parents_and_stale_blur_cannot_commit_host() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let base = crate::chrome::i18n::Messages::current(cx).text("vault.groups.unnamed");
            let first = format!("Lab/West/{base}");
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.custom_groups = vec!["Lab".into(), "Lab/West".into(), first.clone()];
            p.hosts = vec![Host {
                id: "h".into(),
                hostname: "server.invalid".into(),
                label: "Server".into(),
                ..Default::default()
            }];
            vault.replace_payload(p).unwrap();
            s.refresh_named_rows();
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.new_tree_group("Lab/West", w, cx);
            assert!(s.vault_tree_expanded_paths.contains("Lab"));
            assert!(s.vault_tree_expanded_paths.contains("Lab/West"));
            assert_eq!(s.vault_pending_named_group, Some(format!("{first} 2")));
            let old = s
                .vault_host_viewport
                .inline_name
                .as_ref()
                .unwrap()
                .1
                .clone();
            s.begin_vault_name(VaultListItem::Host("h".into()), w, cx);
            let host = s
                .vault_host_viewport
                .inline_name
                .as_ref()
                .unwrap()
                .1
                .clone();
            host.update(cx, |input, cx| input.set_value("Unfinished", w, cx));
            s.save_vault_name(&old, cx);
            assert_eq!(s.vault_host_viewport.inline_name.as_ref().unwrap().1, host);
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            assert_eq!(reopened.find_domain_host("h").unwrap().label, "Server");
            assert!(reopened.payload().custom_groups.contains(&first));
            assert!(
                reopened
                    .payload()
                    .custom_groups
                    .contains(&format!("{first} 2"))
            );
            s.new_tree_group("Lab/West", w, cx);
            assert_eq!(s.vault_pending_named_group, Some(format!("{first} 3")));
        });
    });
    ui.update(|w, cx| w.render_frame(cx));
    ui.run_until_parked();
    assert!(ui.debug_bounds("vault-inline-name").is_some());
    ui.simulate_input("\u{feff} ");
    ui.simulate_keystrokes("enter");
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.vault_host_viewport.inline_name.is_none());
        assert!(s.vault_pending_named_group.is_none());
        assert_eq!(
            s.vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap()
                .payload()
                .custom_groups
                .len(),
            4
        );
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn tree_delete_mixed_group_warns_and_keeps_ordinary_hosts_unless_requested() {
    use super::super::ui_test_support::{click, menu};
    use crate::chrome::vault::VaultUiOverlayState;
    for delete_ordinary in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = offline_window(dir.path());
        let config = dir.path().join("config");
        let text = "# retain this comment\nHost managed\n  HostName managed.invalid\n";
        std::fs::write(&config, text).unwrap();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["Lab".into(), "Lab2".into()];
                payload.hosts = ["Lab", "Lab2"]
                    .map(|id| Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        group: Some(id.into()),
                        ..Default::default()
                    })
                    .to_vec();
                vault.replace_payload(payload).unwrap();
                vault
                    .import_managed_ssh(&config, text, Some("Lab/Linked"))
                    .unwrap();
                s.refresh_named_rows();
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
                s.handle_vault_action(VaultAction::ExpandAllTreeGroups, w, cx);
            });
        });
        let before = std::fs::read_to_string(&config).unwrap();
        menu(&mut ui, "vault-tree-group-Lab/Linked");
        assert!(ui.debug_bounds("group-menu-unmanage").is_some());
        click(&mut ui, "group-menu-delete");
        assert!(ui.debug_bounds("vault-delete-managed-file-0").is_some());
        assert!(ui.debug_bounds("vault-delete-group-with-hosts").is_none());
        click(&mut ui, "vault-delete-group-cancel");
        let open_parent = |ui: &mut VisualTestContext| {
            menu(ui, "vault-tree-group-Lab");
            assert!(ui.debug_bounds("group-menu-unmanage").is_none());
            click(ui, "group-menu-delete");
            assert!(ui.debug_bounds("vault-delete-managed-file-0").is_some());
            assert!(ui.debug_bounds("vault-delete-group-with-hosts").is_some());
            ui.update(|w, cx| {
                let state = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
                assert!(!state.delete_group.unwrap().delete_hosts);
            });
        };
        open_parent(&mut ui);
        click(&mut ui, "vault-delete-group-with-hosts");
        click(&mut ui, "vault-delete-group-cancel");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
        open_parent(&mut ui);
        if delete_ordinary {
            click(&mut ui, "vault-delete-group-with-hosts");
        }
        click(&mut ui, "vault-delete-group-confirm");
        assert!(ui.debug_bounds("vault-delete-group-confirm").is_none());
        let saved = ui.update(|_, cx| {
            shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap()
        });
        assert_eq!(saved.find_domain_host("Lab").is_none(), delete_ordinary);
        if !delete_ordinary {
            assert!(saved.find_domain_host("Lab").unwrap().group.is_none());
        }
        assert_eq!(
            saved.find_domain_host("Lab2").unwrap().group.as_deref(),
            Some("Lab2")
        );
        assert!(
            !saved
                .payload()
                .hosts
                .iter()
                .any(|h| h.hostname == "managed.invalid")
        );
        let after = std::fs::read_to_string(&config).unwrap();
        assert!(after.contains("# retain this comment"));
        assert!(!after.contains("Host managed"));
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn tree_unmanage_reports_success_only_when_a_source_was_detached() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    let config = dir.path().join("config");
    let text = "Host linked\n  HostName linked.invalid\n";
    std::fs::write(&config, text).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault
                .import_managed_ssh(&config, text, Some("Lab"))
                .unwrap();
            vault.update_managed_files().unwrap();
            let before = std::fs::read(&config).unwrap();
            let unlink = VaultAction::UnmanageGroup("Lab".into());
            s.handle_vault_action(unlink.clone(), w, cx);
            let toast = ToastHub::global().snapshot().pop().unwrap();
            assert_eq!(toast.kind, ToastKind::Success);
            assert_eq!(
                toast.message,
                crate::chrome::i18n::Messages::current(cx)
                    .text("vault.managedSource.unmanageSuccess")
            );
            s.handle_vault_action(unlink, w, cx);
            assert_eq!(ToastHub::global().snapshot().pop().unwrap().id, toast.id);
            assert_eq!(std::fs::read(&config).unwrap(), before);
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn terminal_tree_other_row_cancels_before_blur_without_swallowing_the_action() {
    use super::super::ui_test_support::{click, menu};
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = vec!["East".into(), "East/Inner".into()];
            data.hosts = vec![Host {
                id: "h".into(), label: "Server".into(), hostname: "server.invalid".into(),
                ..Default::default()
            }];
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        });
        w.render_frame(cx);
    });
    super::tests::open_default_sidebar(&mut ui);
    menu(&mut ui, "sidebar-host-h");
    click(&mut ui, "host-ctx-rename");
    ui.simulate_input("Unconfirmed");
    click(&mut ui, "sidebar-group-East");
    ui.run_until_parked();
    assert!(ui.debug_bounds("sidebar-group-East/Inner").is_some());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.vault_host_viewport.inline_name.is_none());
        assert_eq!(s.vault_runtime.as_ref().unwrap().reopen().unwrap()
            .find_domain_host("h").unwrap().label, "Server");
    });
    menu(&mut ui, "sidebar-group-East");
    click(&mut ui, "sidebar-group-rename");
    ui.simulate_input("Unconfirmed");
    menu(&mut ui, "sidebar-host-h");
    ui.run_until_parked();
    assert!(ui.debug_bounds("host-ctx-rename").is_some());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.vault_host_viewport.inline_name.is_none());
        let saved = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
        assert!(saved.payload().custom_groups.iter().any(|path| path == "East/Inner"));
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn terminal_tree_centers_new_virtualized_group_once_and_escape_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(dir.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.custom_groups = (0..201).map(|i| format!("Lab{i:03}")).collect();
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
        });
        w.render_frame(cx);
    });
    super::tests::open_default_sidebar(&mut ui);
    assert!(ui.debug_bounds("sidebar-group-Lab100").is_none());
    let path = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.new_tree_group("Lab100", w, cx);
        s.vault_pending_named_group.clone().unwrap()
    }));
    for _ in 0..4 {
        ui.run_until_parked();
        ui.update(|w, cx| { w.simulate_next_frame(cx); w.render_frame(cx); });
    }
    assert!(ui.debug_bounds("vault-inline-name").is_some(), "new group lost its editor during reveal");
    let view = ui.debug_bounds("terminal-host-tree-content").unwrap();
    let parent = ui.debug_bounds("sidebar-group-Lab100").unwrap();
    let delta = parent.center().y + px(crate::model::HOST_TREE_ROW_HEIGHT) - view.center().y;
    assert!(f32::from(delta).abs() <= 1., "new group missed center by {delta:?}");
    ui.update(|w, cx| {
        let scroll = shell.read(cx).sidebar_host_viewport.scroll.clone();
        scroll.set_offset(point(px(0.), px(-120.)));
        shell.update(cx, |_, cx| cx.notify());
        w.render_frame(cx);
        assert_eq!(scroll.offset().y, px(-120.));
        assert_eq!(shell.read(cx).vault_pending_named_group.as_ref(), Some(&path));
    });
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(s.vault_pending_named_group.is_none());
        assert!(!s.vault_runtime.as_ref().unwrap().reopen().unwrap().payload().custom_groups.contains(&path));
    });
    app.quit();
}
