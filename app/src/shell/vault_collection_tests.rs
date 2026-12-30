use super::*;
use crate::chrome::vault::{HostListPreferences, VaultListItem};
use crate::shell::ui_test_support::{click, offline_window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

fn fixture(root: &std::path::Path, only_root: bool) {
    let mut settings = SettingsRuntime::open_in_dir(root.to_owned()).unwrap();
    settings
        .update_settings(|s| {
            s.host_click_behavior = "select".into();
            s.show_only_ungrouped_hosts_in_root = only_root;
        })
        .unwrap();
    let mut v = VaultRuntime::open_in_dir(root.to_owned(), true).unwrap();
    let mut data = v.payload().clone();
    data.hosts = ["Atlas", "Boreal", "Canary", "Delta", "Echo"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| Host {
            id: name.into(),
            hostname: format!("{}.invalid", name.to_lowercase()),
            label: name.into(),
            pinned: Some(i == 0),
            last_connected_at: (i < 2).then_some(100),
            group: (i == 0 || i == 1 || i == 3).then(|| "Lab".into()),
            ..Default::default()
        })
        .collect();
    v.replace_payload(data).unwrap();
}

#[::core::prelude::v1::test]
fn vault_collection_root_list_focus_navigation_and_persistence() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), true);
    {
        let (_app, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("vault-host-card-Delta").is_none());
        assert!(ui.debug_bounds("vault-host-card-Boreal").is_some());
        ui.update(|_, cx| assert!(cx.global::<HostListPreferences>().select_before_connect));
        click(&mut ui, "vault-host-card-Atlas");
        for (key, item) in [
            ("right", VaultListItem::Host("Boreal".into())),
            ("down", VaultListItem::Group("Lab".into())),
            ("down", VaultListItem::Host("Canary".into())),
            ("end", VaultListItem::Host("Echo".into())),
            ("home", VaultListItem::Host("Canary".into())),
            ("left", VaultListItem::Group("Lab".into())),
        ] {
            ui.simulate_keystrokes(key);
            ui.update(|w, cx| {
                w.render_frame(cx);
                assert_eq!(
                    shell.read(cx).vault_focused_item.as_ref(),
                    Some(&item),
                    "{key}"
                );
            });
        }
        ui.simulate_keystrokes("space");
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(
                shell.read(cx).vault_selected_group_path.as_deref(),
                Some("Lab")
            );
        });
        assert!(ui.debug_bounds("vault-hosts-recent").is_none());
        assert!(ui.debug_bounds("vault-host-card-Delta").is_some());
        click(&mut ui, "vault-view-mode-trigger");
        click(&mut ui, "vault-view-opt-List");
        click(&mut ui, "vault-sort-trigger");
        click(&mut ui, "vault-sort-Z-a");
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(
                    VaultAction::Subpage(VaultSubpageAction::Snippets(
                        SnippetsAction::ToggleViewMode,
                    )),
                    w,
                    cx,
                );
            })
        });
    }
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| {
        assert_eq!(shell.read(cx).vault_view_mode, VaultViewMode::List);
        assert_eq!(shell.read(cx).vault_sort_mode, VaultSortMode::Za);
        assert_eq!(
            shell.read(cx).vault_subpages.snippets.view_mode,
            crate::chrome::vault::snippets::SnippetsViewMode::List
        );
    });
}

#[::core::prelude::v1::test]
fn vault_collection_tree_focus_expand_collapse_and_children() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), true);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.handle_vault_action(VaultAction::CollapseAllTreeGroups, w, cx);
        });
        w.render_frame(cx);
    });
    for expanded in [false, true, false] {
        click(&mut ui, "vault-tree-group-Lab");
        assert_eq!(ui.debug_bounds("vault-tree-host-Atlas").is_some(), expanded);
        ui.update(|_, cx| {
            assert_eq!(
                shell.read(cx).vault_focused_item,
                Some(VaultListItem::Group("Lab".into()))
            )
        });
    }
    for (key, item) in [
        ("right", VaultListItem::Group("Lab".into())),
        ("right", VaultListItem::Host("Atlas".into())),
        ("left", VaultListItem::Group("Lab".into())),
        ("left", VaultListItem::Group("Lab".into())),
    ] {
        ui.simulate_keystrokes(key);
        ui.update(|w, cx| {
            w.render_frame(cx);
            assert_eq!(
                shell.read(cx).vault_focused_item.as_ref(),
                Some(&item),
                "{key}"
            );
        });
    }
    assert!(ui.debug_bounds("vault-tree-host-Atlas").is_none());
}

#[::core::prelude::v1::test]
fn vault_collection_stable_date_order_and_filtering() {
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), false);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        HostListPreferences::publish(false, false, true, true, cx);
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List), w, cx);
            s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Newest), w, cx);
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-hosts-recent").is_none());
    let mut y = |id| ui.debug_bounds(id).unwrap().origin.y;
    assert!(y("vault-host-card-Canary") < y("vault-host-card-Delta"));
    click(&mut ui, "vault-host-card-Canary");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::ToggleTagFilter("unmatched".into()), w, cx)
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-host-card-Canary").is_none());
    ui.simulate_keystrokes("down");
    ui.update(|_, cx| assert_eq!(shell.read(cx).active_tab_id, VAULT_TAB_ID));
}

#[::core::prelude::v1::test]
fn vault_filter_manual_folder_ranks_and_selected_groups_use_the_same_matches() {
    use crate::chrome::vault::VaultUiOverlayState;
    let root = tempfile::tempdir().unwrap();
    let mut v = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = v.payload().clone();
    data.custom_groups = ["Alpha", "Zulu/Nested", "Beta", "Empty"]
        .map(str::to_owned)
        .into();
    data.group_configs = serde_json::from_value(serde_json::json!([
        {"path":"Zulu/Nested","order":1},
        {"path":"Beta","order":2},
        {"path":"Forgotten","order":3}
    ]))
    .unwrap();
    data.hosts = serde_json::from_value(serde_json::json!([
        {"id":"z","label":"Zephyr","hostname":"z.invalid","group":"Zulu/Nested","tags":["blue"],"order":3000},
        {"id":"a","label":"Azure","hostname":"a.invalid","group":"Alpha","tags":["red"],"order":1000},
        {"id":"b","label":"Birch","hostname":"b.invalid","group":"Beta","tags":["blue"],"order":2000},
        {"id":"extra","label":"Extra","hostname":"extra.invalid","group":"Other","tags":["yellow"]},
        {"id":"third","label":"Third","hostname":"third.invalid","group":"Third","protocol":"telnet","tags":["red"]}
    ])).unwrap();
    v.replace_payload(data).unwrap();
    drop(v);
    for mode in [VaultViewMode::List, VaultViewMode::Grid] {
        let (app, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SetViewMode(mode), w, cx);
                s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Manual), w, cx);
                s.vault_multi_select = true;
            });
            w.render_frame(cx);
        });
        let assert_order = |ui: &mut VisualTestContext, ids: &[&'static str]| {
            let origins = ids
                .iter()
                .map(|&id| {
                    ui.debug_bounds(id)
                        .unwrap_or_else(|| panic!("{mode:?} {id}"))
                        .origin
                })
                .map(|p| (p.y, p.x))
                .collect::<Vec<_>>();
            assert!(
                origins.windows(2).all(|r| r[0] < r[1]),
                "{mode:?} {origins:?}"
            );
        };
        assert!(ui.debug_bounds("vault-group-card-Forgotten").is_none());
        assert_order(
            &mut ui,
            &[
                "vault-group-card-Beta",
                "vault-group-card-Zulu",
                "vault-group-card-Alpha",
                "vault-group-card-Empty",
            ],
        );
        click(&mut ui, "vault-select-all-btn");
        ui.update(|w, cx| {
            let overlay = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
            assert!(overlay.selected_group_paths.contains("Empty"));
            assert!(!overlay.selected_group_paths.contains("Forgotten"));
            shell.update(cx, |s, cx| {
                for tag in ["blue", "red"] {
                    s.handle_vault_action(VaultAction::ToggleTagFilter(tag.into()), w, cx);
                }
                s.vault_search_input
                    .update(cx, |i, cx| i.set_value("proto:ssh", w, cx));
                cx.notify();
            });
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert_order(
            &mut ui,
            &[
                "vault-group-card-Beta",
                "vault-group-card-Alpha",
                "vault-group-card-Zulu",
            ],
        );
        for id in [
            "vault-group-card-Empty",
            "vault-group-card-Third",
            "vault-group-card-Other",
        ] {
            assert!(ui.debug_bounds(id).is_none(), "{mode:?} {id}");
        }
        click(&mut ui, "vault-select-all-btn");
        ui.update(|w, cx| {
            let overlay = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
            assert!(overlay.selected_group_paths.is_empty());
            assert_eq!(
                shell.read(cx).vault_selected_hosts,
                HashSet::from(["a".into(), "b".into(), "z".into()])
            );
        });
        app.quit();
    }
}

#[::core::prelude::v1::test]
fn vault_filter_no_op_drag_keeps_sort_and_saved_bytes() {
    use crate::shell::ui_test_support::drag;
    let root = tempfile::tempdir().unwrap();
    let mut v = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut p = v.payload().clone();
    p.custom_groups = vec!["A".into(), "B".into()];
    p.group_configs = serde_json::from_value(serde_json::json!([
        {"path":"A","order":1000,"notes":"A note"},{"path":"B","order":2000}
    ]))
    .unwrap();
    p.hosts = serde_json::from_value(serde_json::json!([
        {"id":"a","label":"a","hostname":"a.invalid","order":1000},
        {"id":"b","label":"b","hostname":"b.invalid","order":2000}
    ]))
    .unwrap();
    v.replace_payload(p).unwrap();
    drop(v);
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List), w, cx);
            s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Az), w, cx);
        });
        w.render_frame(cx);
    });
    let path = root.path().join("vault.json");
    let mut original = std::fs::read(&path).unwrap();
    original.extend_from_slice(b"  \n");
    std::fs::write(&path, &original).unwrap();
    for (a, b) in [
        ("vault-host-card-a", "vault-host-card-b"),
        ("vault-group-card-A", "vault-group-card-B"),
    ] {
        drag(&mut ui, a, b, Some(false));
        assert_eq!(
            ui.read(|cx| shell.read(cx).vault_sort_mode),
            VaultSortMode::Az
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    drag(
        &mut ui,
        "vault-group-card-A",
        "vault-group-card-B",
        Some(true),
    );
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_sort_mode),
        VaultSortMode::Manual
    );
    let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let groups = &saved.payload().group_configs;
    assert_eq!(groups[0].path, "B");
    assert_eq!(groups[1].path, "A");
    assert_eq!(groups[1].notes.as_deref(), Some("A note"));
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_collection_filtered_featured_sections_follow_electron() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.hosts = "ZA123456789".chars().enumerate().map(|(i, id)| Host {
        id: id.to_string(),
        label: format!("{} {id}", if id == '9' { "Dev" } else { "Prod" }),
        hostname: "example.invalid".into(),
        pinned: Some(i < 2),
        last_connected_at: Some(if i < 2 { 100 } else { i as i64 }),
        tags: vec![if id == '8' { "red".into() } else { "blue".into() }],
        group: Some("East".into()),
        ..Default::default()
    }).collect();
    vault.replace_payload(data).unwrap();
    drop(vault);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1320.), px(1340.)));
    for mode in [VaultViewMode::Grid, VaultViewMode::List] {
        // "|" is the group row between featured cards and ordinary hosts.
        for (inside, recent, order) in [
            (false, true, "AZ765432|1"),
            (false, false, "AZ|1234567"),
            (true, true, "1234567AZ"),
            (true, false, "1234567AZ"),
        ] {
            ui.update(|w, cx| {
                HostListPreferences::publish(recent, false, true, true, cx);
                shell.update(cx, |s, cx| {
                    s.set_active_tab_id(VAULT_TAB_ID.into());
                    s.vault_view_mode = mode;
                    s.vault_sort_mode = VaultSortMode::Az;
                    s.vault_selected_group_path = inside.then(|| "East".into());
                    s.vault_selected_tags = ["blue".to_owned()].into_iter().collect();
                    s.vault_search_input.update(cx, |i, cx| i.set_value("Prod", w, cx));
                    cx.notify();
                });
                w.render_frame(cx);
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("vault-hosts-pinned").is_some(), !inside);
            assert_eq!(ui.debug_bounds("vault-hosts-recent").is_some(), recent && !inside);
            let mut cards = [
                "vault-host-card-Z", "vault-host-card-A", "vault-host-card-1",
                "vault-host-card-2", "vault-host-card-3", "vault-host-card-4",
                "vault-host-card-5", "vault-host-card-6", "vault-host-card-7",
                "vault-host-card-8", "vault-host-card-9", "vault-group-card-East",
            ].into_iter().zip("ZA123456789|".chars()).filter_map(|(name, id)| {
                let pos = ui.debug_bounds(name)?.origin;
                Some(((pos.y, pos.x), id))
            }).collect::<Vec<_>>();
            cards.sort_by(|a,b| a.0.partial_cmp(&b.0).unwrap());
            let actual = cards.iter().map(|(_, id)| *id).collect::<String>();
            assert_eq!(actual, order, "{mode:?} inside={inside} recent={recent}");
        }
    }
}

#[::core::prelude::v1::test]
fn vault_collection_tree_multi_select_keys_toggle_checks_without_opening() {
    use crate::chrome::vault::VaultUiOverlayState;
    let root = tempfile::tempdir().unwrap();
    fixture(root.path(), true);
    let (_app, shell, mut ui) = offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.handle_vault_action(VaultAction::CollapseAllTreeGroups, w, cx);
            s.handle_vault_action(VaultAction::ToggleMultiSelect, w, cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-tree-group-Lab");
    for (key, group_checked, host_checked) in [
        ("space", false, false),
        ("enter", true, false),
        ("right", true, false),
        ("down", true, false),
        ("enter", true, true),
        ("space", true, false),
        ("left", true, false),
        ("space", false, false),
    ] {
        ui.simulate_keystrokes(key);
        ui.run_until_parked();
        ui.update(|w, cx| {
            w.render_frame(cx);
            let state = shell.read(cx);
            let overlay = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(overlay.selected_group_paths.contains("Lab"), group_checked, "{key}");
            assert_eq!(state.vault_selected_hosts.contains("Atlas"), host_checked, "{key}");
            assert!(state.vault_selected_group_path.is_none());
            assert_eq!(state.active_tab_id, VAULT_TAB_ID);
            assert!(state.vault_multi_select);
        });
    }
    assert!(ui.debug_bounds("vault-tree-host-Atlas").is_some());
}

#[::core::prelude::v1::test]
fn vault_collection_flat_multi_select_keys_cross_sections_without_opening() {
    use crate::chrome::vault::VaultUiOverlayState;
    for mode in [VaultViewMode::Grid, VaultViewMode::List] {
        let root = tempfile::tempdir().unwrap();
        fixture(root.path(), true);
        let (_app, shell, mut ui) = offline_window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.handle_vault_action(VaultAction::SetViewMode(mode), w, cx);
                s.handle_vault_action(VaultAction::ToggleMultiSelect, w, cx);
            });
            w.render_frame(cx);
        });
        click(&mut ui, "vault-host-card-Atlas");
        for (key, atlas, lab, canary) in [
            ("space", false, false, false),
            ("enter", true, false, false),
            ("down", true, false, false), // recent
            ("down", true, false, false), // folder
            ("space", true, true, false),
            ("down", true, true, false),
            ("enter", true, true, true),
            ("space", true, true, false),
        ] {
            ui.simulate_keystrokes(key);
            ui.run_until_parked();
            ui.update(|w, cx| {
                w.render_frame(cx);
                let state = shell.read(cx);
                let overlay = VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(overlay.selected_group_paths.contains("Lab"), lab, "{mode:?} {key}");
                assert_eq!(state.vault_selected_hosts.contains("Atlas"), atlas, "{mode:?} {key}");
                assert_eq!(state.vault_selected_hosts.contains("Canary"), canary, "{mode:?} {key}");
                assert_eq!(state.vault_selected_hosts.len(), atlas as usize + canary as usize);
                assert!(state.vault_selected_group_path.is_none());
                assert_eq!(state.active_tab_id, VAULT_TAB_ID);
                assert!(state.vault_multi_select);
            });
        }
    }
}
