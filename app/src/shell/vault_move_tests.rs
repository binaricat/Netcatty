use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_domain::models::Host;

#[::core::prelude::v1::test]
fn vault_move_batch_updates_local_managed_source_without_touching_other_protocols() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config");
    let original = "# isolated fixture\nHost preserved\n  HostName previous.invalid\n";
    std::fs::write(&file, original).unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let imported = v.import_managed_ssh(&file, original, None).unwrap();
            let target = format!("{}/Staging", imported.groups[0]);
            v.create_group(&target).unwrap();
            for (id, protocol) in [("added", "ssh"), ("unchanged", "telnet")] {
                v.upsert_host(Host {
                    id: id.into(),
                    label: format!("{id} host"),
                    hostname: format!("{id}.invalid"),
                    protocol: Some(serde_json::from_value(serde_json::json!(protocol)).unwrap()),
                    ..Default::default()
                })
                .unwrap();
            }
            let ids = HashSet::from([
                "added".to_owned(),
                "unchanged".to_owned(),
                "missing".to_owned(),
            ]);
            assert_eq!(s.move_vault_hosts(&ids, &target, cx).unwrap(), 2);
            let config = std::fs::read_to_string(&file).unwrap();
            assert!(
                config.contains("added.invalid") && config.contains("previous.invalid"),
                "{config}"
            );
            assert!(!config.contains("unchanged.invalid"));
            let v = s.vault_runtime.as_ref().unwrap();
            let ssh = v.find_domain_host("added").unwrap();
            assert!(ssh.managed_source_id.is_some());
            assert_eq!(ssh.label, "addedhost");
            let telnet = v.find_domain_host("unchanged").unwrap();
            assert!(telnet.managed_source_id.is_none());
            assert_eq!(telnet.label, "unchanged host");

            let path = root.path().join("vault.json");
            let before = std::fs::read(&path).unwrap();
            // Preserve insignificant whitespace to detect even an identical reserialization.
            let mut marked = before;
            marked.extend_from_slice(b"   \n");
            std::fs::write(&path, &marked).unwrap();
            let pulse = s.vault_host_viewport.moved_to.clone();
            assert_eq!(s.move_vault_hosts(&ids, &target, cx).unwrap(), 0);
            assert!(s.move_vault_hosts(&ids, "Deleted", cx).is_err());
            assert_eq!(s.vault_host_viewport.moved_to, pulse);
            assert_eq!(std::fs::read(&path).unwrap(), marked);
            assert_eq!(s.move_vault_hosts(&ids, "", cx).unwrap(), 2);
            let config = std::fs::read_to_string(&file).unwrap();
            assert!(!config.contains("added.invalid") && config.contains("previous.invalid"));
            let ssh = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("added")
                .unwrap();
            assert!(ssh.group.is_none() && ssh.managed_source_id.is_none());
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_drag_count_badge_tracks_the_original_selection_in_all_views() {
    use gpui_kit::test::TestWindowExt;
    for (mode, multi, selected, moved_count) in [
        (VaultViewMode::Grid, true, 2, 2),
        (VaultViewMode::List, true, 2, 2),
        (VaultViewMode::Tree, true, 2, 2),
        (VaultViewMode::List, true, 1, 1),
        // An unselected card cannot drag itself or the selected batch.
        (VaultViewMode::Grid, true, 0, 0),
        (VaultViewMode::List, true, 0, 0),
        // Outside multi-select, stale selection never changes the drag payload.
        (VaultViewMode::Grid, false, 2, 1),
        (VaultViewMode::List, false, 2, 1),
    ] {
        let (host_selector, group_selector) = if mode == VaultViewMode::Tree {
            ("vault-tree-host-first", "vault-tree-group-Target")
        } else {
            ("vault-host-card-first", "vault-group-card-Target")
        };
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut p = vault.payload().clone();
                p.custom_groups = vec!["Target".into()];
                p.hosts = ["first", "second", "other"]
                    .map(|id| Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        ..Default::default()
                    })
                    .into();
                vault.replace_payload(p).unwrap();
                s.refresh_named_rows();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SetViewMode(mode), w, cx);
                s.vault_multi_select = multi;
                s.vault_selected_hosts = if selected == 0 {
                    HashSet::from(["other".to_owned(), "second".to_owned()])
                } else {
                    ["first", "second"].into_iter().take(selected).map(String::from).collect()
                };
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        let start = ui.debug_bounds(host_selector).unwrap().center();
        let end = ui.debug_bounds(group_selector).unwrap().center();
        ui.simulate_event(MouseMoveEvent {
            position: start,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        for position in [
            start + point(px(7.), px(1.)),
            end - point(px(1.), px(1.)),
            end,
        ] {
            ui.simulate_event(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        assert_eq!(ui.read(|cx| cx.has_active_drag()), moved_count > 0, "{mode:?} {multi} {selected}");
        let badge = ui.debug_bounds("vault-host-drag-badge-2");
        assert!(ui.debug_bounds("vault-host-drag-badge-1").is_none());
        if moved_count == 2 {
            let badge = badge.expect("multi-host badge");
            assert_eq!(badge.size.height, px(20.));
            assert!(badge.contains(&end), "{mode:?} {badge:?} {end:?}");
        } else {
            assert!(badge.is_none());
        }
        // Simulate a selection refresh between drag-start and drop.
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.vault_selected_hosts = HashSet::from(["first".to_string(), "other".to_string()]);
                cx.notify();
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.simulate_event(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("vault-host-drag-badge-2").is_none());
        let saved = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        let moved: Vec<_> = saved
            .payload()
            .hosts
            .iter()
            .filter(|h| h.group.as_deref() == Some("Target"))
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(moved, ["first", "second"][..moved_count], "{mode:?} {multi} {selected}");
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn vault_move_batch_writes_only_first_deepest_managed_config() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            for (name, group) in [
                ("parent", "Lab"),
                ("first", "Lab/Local"),
                ("last", "Lab/Local"),
            ] {
                let path = root.path().join(name);
                let text = format!("Host {name}\n  HostName {name}.invalid\n");
                std::fs::write(&path, &text).unwrap();
                v.import_managed_ssh(&path, &text, Some(group)).unwrap();
            }
            let target = "Lab/Local/Prod";
            v.create_group(target).unwrap();
            for (id, protocol) in [("a", "ssh"), ("b", "telnet")] {
                v.upsert_host(Host {
                    id: id.into(),
                    label: "edge\u{feff} host".into(),
                    hostname: format!("moved-{id}.invalid"),
                    protocol: Some(serde_json::from_value(serde_json::json!(protocol)).unwrap()),
                    ..Default::default()
                })
                .unwrap();
            }
            let ids = HashSet::from(["a".to_owned(), "b".to_owned()]);
            assert_eq!(s.move_vault_hosts(&ids, target, cx).unwrap(), 2);
            let v = s.vault_runtime.as_ref().unwrap();
            assert_eq!(v.find_domain_host("a").unwrap().label, "edgehost");
            assert_eq!(v.find_domain_host("b").unwrap().label, "edge\u{feff} host");
            for name in ["parent", "first", "last"] {
                let config = std::fs::read_to_string(root.path().join(name)).unwrap();
                assert_eq!(config.contains("moved-a.invalid"), name == "first", "{name}");
                assert!(!config.contains("moved-b.invalid"), "{name}");
            }
        });
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_move_implicit_folder_rejects_cycles_and_collisions_then_follows_selected_child() {
    use crate::chrome::vault::{
        VaultListItem::Group,
        host_drag::{DropIntent, DropRequest, DropTarget},
    };
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = ["Busy", "Busy/Lab", "Free", "Free/Laboratory"]
                .map(String::from)
                .to_vec();
            payload.hosts = vec![Host {
                id: "web".into(),
                hostname: "web.invalid".into(),
                group: Some("Lab/Web".into()),
                ..Default::default()
            }];
            vault.replace_payload(payload).unwrap();
            s.vault_selected_group_path = Some("Lab/Web".into());
            let inside = |target: &str| DropRequest {
                source: Group("Lab".into()),
                target: DropTarget::Item(Group(target.into())),
                selection: None,
                intent: DropIntent::Inside,
            };
            let path = root.path().join("vault.json");
            let before = std::fs::read(&path).unwrap();
            s.apply_host_list_drop(inside("Lab/Web"), cx).unwrap();
            assert_eq!(
                s.apply_host_list_drop(inside("Busy"), cx).unwrap_err(),
                crate::chrome::i18n::Messages::current(cx)
                    .text("vault.groups.errors.duplicatePath")
            );
            // A peer may have created the destination after the drag began.
            assert!(
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .save_group_settings("Lab", "Busy/Lab", None)
                    .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(s.vault_selected_group_path.as_deref(), Some("Lab/Web"));

            s.apply_host_list_drop(inside("Free"), cx).unwrap();
            assert_eq!(s.vault_selected_group_path.as_deref(), Some("Free/Lab/Web"));
            let vault = s.vault_runtime.as_ref().unwrap();
            assert_eq!(
                vault.find_domain_host("web").unwrap().group.as_deref(),
                Some("Free/Lab/Web")
            );
            assert!(
                vault
                    .payload()
                    .custom_groups
                    .iter()
                    .any(|path| path == "Free/Laboratory")
            );
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_reorder_rejects_cross_parent_and_preserves_manual_ranks_on_reopen() {
    use crate::chrome::vault::{
        VaultListItem::{Group, Host as Card},
        host_drag::{DropIntent, DropRequest, DropTarget},
    };
    use netcatty_domain::models::GroupConfig;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.custom_groups = ["A", "B", "A"].map(String::from).to_vec();
            payload.group_configs = [("A", "old"), ("B/child", "extra"), ("A", "latest")]
                .map(|(path, notes)| GroupConfig {
                    path: path.into(),
                    notes: Some(notes.into()),
                    order: Some(42),
                    ..Default::default()
                })
                .to_vec();
            payload.hosts = [("a", "A", 30), ("b", "A", 10), ("c", "B", 20)]
                .map(|(id, group, rank)| Host {
                    id: id.into(),
                    hostname: format!("{id}.invalid"),
                    group: Some(group.into()),
                    order: Some(rank),
                    ..Default::default()
                })
                .to_vec();
            vault.replace_payload(payload).unwrap();
            s.vault_sort_mode = VaultSortMode::Za;
            let after = |source, target| DropRequest {
                source,
                target: DropTarget::Item(target),
                selection: None,
                intent: DropIntent::After,
            };
            let path = root.path().join("vault.json");
            let before = std::fs::read(&path).unwrap();
            s.apply_host_list_drop(after(Card("a".into()), Card("c".into())), cx)
                .unwrap();
            s.apply_host_list_drop(after(Group("A".into()), Group("B/child".into())), cx)
                .unwrap();
            assert_eq!(s.vault_sort_mode, VaultSortMode::Za);
            assert_eq!(std::fs::read(&path).unwrap(), before);

            let hosts = after(Card("b".into()), Card("a".into()));
            let groups = after(Group("A".into()), Group("B".into()));
            s.apply_host_list_drop(hosts.clone(), cx).unwrap();
            assert_eq!(s.vault_sort_mode, VaultSortMode::Manual);
            s.apply_host_list_drop(groups.clone(), cx).unwrap();
            let mut marked = std::fs::read(&path).unwrap();
            marked.extend_from_slice(b"  \n");
            std::fs::write(&path, &marked).unwrap();
            s.apply_host_list_drop(hosts, cx).unwrap();
            s.apply_host_list_drop(groups, cx).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), marked);
        })
    });
    app.quit();

    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(s.vault_sort_mode, VaultSortMode::Manual);
        let payload = s.vault_runtime.as_ref().unwrap().payload();
        assert_eq!(payload.custom_groups, ["B", "A"]);
        assert_eq!(
            payload
                .group_configs
                .iter()
                .map(|g| (g.path.as_str(), g.order, g.notes.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("B", Some(1000), None),
                ("A", Some(2000), Some("latest")),
                ("B/child", Some(42), Some("extra"))
            ]
        );
        assert_eq!(
            payload
                .hosts
                .iter()
                .map(|h| (h.id.as_str(), h.order))
                .collect::<Vec<_>>(),
            [("c", Some(1000)), ("a", Some(2000)), ("b", Some(3000))]
        );
    });
    app.quit();
}
