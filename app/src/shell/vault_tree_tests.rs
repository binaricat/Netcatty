use super::super::ui_test_support::{click, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;

use super::super::ui_test_support::drag;

fn frames(ui: &mut VisualTestContext, n: u8) {
    for _ in 0..n {
        ui.update(|w, cx| w.render_frame(cx));
        ui.cx.run_until_parked();
    }
}

#[::core::prelude::v1::test]
fn flat_vault_grid_draws_the_host_border_on_hover() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    vault.upsert_host(Host {
        id: "flat-card".into(), label: "Flat card".into(), hostname: "test.invalid".into(),
        ..Default::default()
    }).unwrap();
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Grid), w, cx);
    }));
    frames(&mut ui, 2);
    let card = ui.debug_bounds("vault-host-card-flat-card").unwrap();
    let border = ui.read(|cx| shell.read(cx).appearance.read(cx).tokens().border.alpha(0.8));
    let outside = point(px(1.), px(1.));
    for (position, expected_top) in [
        (outside, card.top()),
        (card.center(), card.top() - px(2.)),
        (outside, card.top()),
    ] {
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        frames(&mut ui, 1);
        // HoverLift samples std::time::Instant, not the test dispatcher's virtual clock.
        std::thread::sleep(netcatty_ui::hover::VAULT_GRID_HOVER_LIFT_DURATION);
        frames(&mut ui, 2);
        ui.update(|w, _| {
            let scale = w.scale_factor();
            assert!(w.painted_quads().iter().any(|q|
                q.border_color == border && q.border_widths.top.0 > 0.
                && (q.bounds.origin.x.0 / scale - f32::from(card.left())).abs() < 1.
                && (q.bounds.origin.y.0 / scale - f32::from(expected_top)).abs() < 1.
                && (q.bounds.size.width.0 / scale - f32::from(card.size.width)).abs() < 1.
                && (q.bounds.size.height.0 / scale - f32::from(card.size.height)).abs() < 1.
            ), "expected border/80 at {expected_top:?} with pointer at {position:?}");
        });
    }
}

#[::core::prelude::v1::test]
fn filtered_bulk_delete_preserves_hidden_empty_sibling() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.custom_groups = vec!["East".into(), "East/Empty".into(), "East/Child".into()];
    data.hosts = serde_json::from_value(serde_json::json!([
        {"id":"a","label":"Keep","hostname":"keep.invalid","group":"East"},
        {"id":"b","label":"Match","hostname":"match.invalid","group":"East/Child"}
    ])).unwrap();
    vault.replace_payload(data).unwrap();
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.vault_view_mode = VaultViewMode::Grid;
        s.vault_selected_group_path = Some("East".into());
        s.vault_multi_select = true;
        s.vault_search_input.update(cx, |i, cx| i.set_value("Match", w, cx));
        cx.notify();
    }));
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-group-card-East/Empty").is_none());
    click(&mut ui, "vault-group-card-East/Child");
    click(&mut ui, "vault-bulk-delete-btn");
    click(&mut ui, "vault-delete-group-with-hosts");
    click(&mut ui, "vault-delete-group-confirm");
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.vault_search_input.update(cx, |i, cx| i.set_value("", w, cx));
        cx.notify();
    }));
    frames(&mut ui, 2);
    let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let data = saved.payload();
    assert!(data.custom_groups.iter().any(|g| g == "East"));
    assert!(data.custom_groups.iter().any(|g| g == "East/Empty"));
    assert!(!data.custom_groups.iter().any(|g| g == "East/Child"));
    assert_eq!(data.hosts.len(), 1);
    assert_eq!(data.hosts[0].group.as_deref(), Some("East"));
    assert_eq!(data.hosts[0].id, "a");
}

#[::core::prelude::v1::test]
fn filtered_bulk_delete_preserves_hidden_groups_and_other_hosts_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.custom_groups = vec!["East/Empty".into(), "Archive".into()];
    data.hosts = serde_json::from_value(serde_json::json!([
        {"id":"a","label":"Twin","hostname":"a.invalid","group":"East"},
        {"id":"b","label":"Twin","hostname":"b.invalid","group":"East"},
        {"id":"c","label":"Other","hostname":"c.invalid","group":"East"},
        {"id":"d","label":"Twin","hostname":"d.invalid","group":"West"},
        {"id":"e","label":"Nested","hostname":"e.invalid","group":"East/Child"}
    ])).unwrap();
    vault.replace_payload(data).unwrap();
    drop(vault);
    let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.vault_view_mode = VaultViewMode::Grid;
        s.vault_selected_group_path = Some("East".into());
        s.vault_multi_select = true;
        cx.notify();
    }));
    frames(&mut ui, 2);
    click(&mut ui, "vault-select-all-btn");
    ui.update(|w, cx| {
        let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
        assert!(overlay.selected_group_paths.contains("East/Empty"));
        assert!(shell.read(cx).vault_selected_hosts.contains("c"));
        shell.read(cx).vault_search_input.clone().update(cx, |i, cx| i.set_value("Twin", w, cx));
    });
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-group-card-East/Empty").is_none());
    click(&mut ui, "vault-select-all-btn");
    ui.update(|w, cx| {
        let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
        assert!(overlay.selected_group_paths.is_empty());
        assert_eq!(shell.read(cx).vault_selected_hosts, HashSet::from(["a".into(), "b".into()]));
    });
    click(&mut ui, "vault-bulk-delete-btn");
    frames(&mut ui, 2);
    assert!(!ui.read(|cx| shell.read(cx).vault_multi_select));
    app.quit();
    let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let data = saved.payload();
    assert!(data.custom_groups.iter().any(|g| g == "East/Empty"));
    assert!(data.custom_groups.iter().any(|g| g == "Archive"));
    let hosts = data.hosts.iter().map(|h| (h.id.as_str(), h.group.as_deref())).collect::<HashSet<_>>();
    assert_eq!(hosts, HashSet::from([("c", Some("East")), ("d", Some("West")), ("e", Some("East/Child"))]));
}

#[::core::prelude::v1::test]
fn select_all_replaces_targets_before_moving_filtered_hosts() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.custom_groups = vec!["East/Empty".into(), "Archive".into()];
    data.hosts = serde_json::from_value(serde_json::json!([
        {"id":"a","label":"Twin","hostname":"127.0.0.21","group":"East","tags":["blue"]},
        {"id":"b","label":"Twin","hostname":"127.0.0.22","group":"West","tags":["blue"]},
        {"id":"c","label":"Twin","hostname":"127.0.0.23","group":"East/Child"},
        {"id":"d","label":"Other","hostname":"127.0.0.24"}
    ])).unwrap();
    vault.replace_payload(data).unwrap();
    drop(vault);
    let (mut app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.vault_multi_select = true;
    }));
    let set = |values: &[&str]| values.iter().map(|v| v.to_string()).collect::<HashSet<_>>();
    for (mode, group, query, tags, hosts, paths) in [
        (VaultViewMode::Tree, None, "", set(&[]), set(&["a","b","c","d"]),
            set(&["East","West","East/Child","East/Empty","Archive"])),
        (VaultViewMode::Tree, None, "Twin", set(&["blue"]), set(&["a","b"]), set(&[])),
        (VaultViewMode::Grid, Some("East"), "", set(&[]), set(&["a"]), set(&["East/Child","East/Empty"])),
        (VaultViewMode::Grid, Some("East"), "Empty", set(&[]), set(&[]), set(&[])),
        (VaultViewMode::List, None, "missing", set(&[]), set(&[]), set(&[])),
        (VaultViewMode::List, Some("East"), "Twin", set(&["blue"]), set(&["a"]), set(&[])),
    ] {
        ui.update(|w, cx| shell.update(cx, |s, cx| {
            s.vault_view_mode = mode;
            s.vault_selected_group_path = group.map(str::to_owned);
            s.vault_selected_tags = tags;
            s.vault_search_input.update(cx, |i, cx| i.set_value(query, w, cx));
            cx.notify();
        }));
        frames(&mut ui, 2);
        if mode == VaultViewMode::Tree && query == "Twin" {
            ui.update(|w, cx| {
                let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
                assert_eq!(overlay.selected_group_paths, set(&["East", "West"]));
            });
        }
        if query == "Empty" {
            assert!(ui.debug_bounds("vault-group-card-East/Empty").is_none());
            ui.update(|w, cx| {
                let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
                assert!(overlay.selected_group_paths.is_empty());
                assert_eq!(shell.read(cx).vault_selected_hosts, set(&["a"]));
            });
        }
        click(&mut ui, "vault-select-all-btn");
        ui.update(|w, cx| {
            assert_eq!(shell.read(cx).vault_selected_hosts, hosts, "{mode:?} {query}");
            let overlay = crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx);
            assert_eq!(overlay.selected_group_paths, paths, "{mode:?} {query}");
        });
    }
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.handle_vault_action(VaultAction::MoveSelectedToGroup("Archive".into()), w, cx);
    }));
    app.quit();
    let saved = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    let groups = saved.payload().hosts.iter().map(|h| (h.id.as_str(), h.group.as_deref())).collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(groups, std::collections::BTreeMap::from([
        ("a", Some("Archive")), ("b", Some("West")), ("c", Some("East/Child")), ("d", None),
    ]));
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn bulk_connect_opens_in_saved_order_at_ninety_millisecond_intervals() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let endpoint = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = endpoint.local_addr().unwrap().port();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        let hosts = serde_json::json!([
            {"id":"z-local","label":"First","hostname":"localhost","protocol":"local","localShell":"/bin/sh"},
            {"id":"b-local","label":"Skip","hostname":"localhost","protocol":"local","localShell":"/bin/sh"},
            {"id":"a-local","label":"Second","hostname":"localhost","protocol":"local","localShell":"/bin/sh"},
            {"id":"m-ask","label":"Third","hostname":"127.0.0.1","port":port,"protocol":"ssh",
             "rdpConfig":{"enabled":true},"connectProtocolBehavior":"ask"}
        ]);
        data.hosts = serde_json::from_value(hosts).unwrap();
        vault.replace_payload(data).unwrap();
        s.ungrouped_hosts = vault.to_ui_host_groups().into_iter().find(|g| g.path.is_empty()).unwrap().hosts;
        s.select_tab(VAULT_TAB_ID.to_owned(), w, cx);
        s.vault_selected_hosts = ["m-ask","a-local","z-local"].map(str::to_owned).into_iter().collect();
        s.vault_multi_select = true;
        cx.notify();
    }));
    frames(&mut ui, 1);
    click(&mut ui, "vault-bulk-connect-btn");
    let order = |ui: &VisualTestContext| ui.read(|cx| {
        let state = shell.read(cx);
        assert!(!state.vault_multi_select && state.vault_selected_hosts.is_empty());
        assert!(state.protocol_dialog.is_none());
        state.tabs.iter().filter_map(|tab| tab.host_id.clone()).collect::<Vec<_>>()
    });
    assert_eq!(order(&ui), ["z-local"]);
    for (ms, expected) in [(89, 1), (1, 2), (89, 2), (1, 3)] {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
        ui.run_until_parked();
        assert_eq!(order(&ui).len(), expected);
    }
    assert_eq!(order(&ui), ["z-local","a-local","m-ask"]);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    loop {
        frames(&mut ui, 1);
        let connected = ui.read(|cx| {
            let s = shell.read(cx);
            ["tab-z-local", "tab-a-local"].iter().all(|id| {
                let ws = s.workspace_controller.get_workspace(id).unwrap();
                ws.read(cx).panes.values().all(|view| {
                    view.read(cx).session.read(cx).status == netcatty_terminal::backend::SessionStatus::Connected
                })
            })
        });
        if connected { break; }
        assert!(std::time::Instant::now() < until, "local shells failed to connect");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn empty_space_marquee_selects_hosts_adds_toggles_cancels_and_scrolls() {
    let root=tempfile::tempdir().unwrap();
    let (mut app,shell,mut ui)=window(root.path());
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();let mut payload=vault.payload().clone();
        payload.custom_groups=vec!["Folder".into()];
        payload.hosts=(0..60).map(|i|Host{id:format!("n{i:02}"),label:format!("Node {i:02}"),hostname:format!("n{i}.invalid"),..Default::default()}).collect();
        vault.replace_payload(payload).unwrap();
        let mut groups=vault.to_ui_host_groups();s.ungrouped_hosts=groups.iter().find(|g|g.path.is_empty()).unwrap().hosts.clone();
        groups.retain(|g|!g.path.is_empty());s.groups=groups;
        s.select_tab(VAULT_TAB_ID.to_owned(),w,cx);s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List),w,cx);
    }));
    frames(&mut ui,3);
    let selected=|ui:&mut VisualTestContext|ui.update(|_,cx|shell.read(cx).vault_selected_hosts.clone());
    let begin=|ui:&mut VisualTestContext,id:&'static str,mods:Modifiers|{
        let row=ui.debug_bounds(id).unwrap();
        let start=point(row.left()-px(6.),row.center().y);
        ui.simulate_event(MouseDownEvent{button:MouseButton::Left,position:start,modifiers:mods,click_count:1,..Default::default()});
        start
    };
    let move_to=|ui:&mut VisualTestContext,position| {
        ui.simulate_event(MouseMoveEvent{pressed_button:Some(MouseButton::Left),position,..Default::default()});frames(ui,1);
    };
    let release=|ui:&mut VisualTestContext,position| {
        ui.simulate_event(MouseUpEvent{button:MouseButton::Left,position,click_count:1,..Default::default()});frames(ui,2);
    };
    let names=|values:&[&str]|values.iter().map(|x|x.to_string()).collect::<HashSet<_>>();
    // Drag less than the four-pixel threshold.
    let start=begin(&mut ui,"vault-host-card-n00",Default::default());let tiny=start+point(px(2.),px(1.));
    move_to(&mut ui,tiny);release(&mut ui,tiny);assert!(selected(&mut ui).is_empty());
    let start=begin(&mut ui,"vault-group-card-Folder",Default::default());
    let end=ui.debug_bounds("vault-host-card-n01").unwrap().center();
    move_to(&mut ui,end);release(&mut ui,end);
    assert_eq!(selected(&mut ui),names(&["n00","n01"]),"start {start:?} end {end:?}");
    assert!(ui.update(|w,cx|crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx).selected_group_paths.is_empty()));
    for (id,mods,expected) in [
        ("vault-host-card-n03", Modifiers{shift:true,..Default::default()},names(&["n00","n01","n03"])),
        ("vault-host-card-n01", Modifiers{control:true,..Default::default()},names(&["n00","n03"])),
    ]{
        begin(&mut ui,id,mods);let end=ui.debug_bounds(id).unwrap().center();move_to(&mut ui,end);release(&mut ui,end);
        assert_eq!(selected(&mut ui),expected);
    }
    begin(&mut ui,"vault-host-card-n02",Default::default());let end=ui.debug_bounds("vault-host-card-n04").unwrap().center();
    move_to(&mut ui,end);assert_eq!(selected(&mut ui),names(&["n02","n03","n04"]));
    ui.simulate_keystrokes("escape");release(&mut ui,end);assert_eq!(selected(&mut ui),names(&["n00","n03"]));
    begin(&mut ui,"vault-host-card-n00",Default::default());
    let bounds=ui.debug_bounds("vault-host-list").unwrap();let edge=point(bounds.center().x,bounds.bottom()-px(3.));
    move_to(&mut ui,edge);frames(&mut ui,32);
    let (offset,max,actual)=ui.update(|_,cx|{
        let scroll=&shell.read(cx).vault_host_viewport.scroll;
        (scroll.offset(),scroll.max_offset(),scroll.bounds())
    });
    assert!(offset.y<px(-100.),"offset {offset:?} max {max:?} list {bounds:?} scroll {actual:?} pointer {edge:?} selection {:?}",selected(&mut ui));
    release(&mut ui,edge);
    let selection=selected(&mut ui);assert!(selection.contains("n00"));assert!(selection.len()>13);
    app.quit();
}

#[::core::prelude::v1::test]
fn large_host_collections_mount_only_visible_rows_and_scroll_to_real_last_host() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let v = s.vault_runtime.as_mut().unwrap();
            let mut payload = v.payload().clone();
            payload.hosts = (0..1200)
                .map(|i| Host {
                    id: format!("h{i:04}"),
                    label: format!("Node {i:04}"),
                    hostname: format!("node{i}.invalid"),
                    telnet_enabled: (i == 1199).then_some(true),
                    ..Default::default()
                })
                .collect();
            v.replace_payload(payload).unwrap();
            s.ungrouped_hosts = v
                .to_ui_host_groups()
                .into_iter()
                .find(|g| g.path.is_empty())
                .unwrap()
                .hosts;
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Az), w, cx);
        })
    });
    for (view, sort) in [
        (VaultViewMode::Grid, VaultSortMode::Az),
        (VaultViewMode::List, VaultSortMode::Group),
        (VaultViewMode::Tree, VaultSortMode::Az),
    ] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_host_viewport
                    .scroll
                    .set_offset(point(px(0.), px(0.)));
                s.handle_vault_action(VaultAction::SetViewMode(view), w, cx);
                s.handle_vault_action(VaultAction::SetSortMode(sort), w, cx);
            })
        });
        frames(&mut ui, 3);
        let (first, last) = if view == VaultViewMode::Tree {
            ("vault-tree-host-h0000", "vault-tree-host-h1199")
        } else {
            ("vault-host-card-h0000", "vault-host-card-h1199")
        };
        assert!(
            ui.debug_bounds(first).is_some(),
            "{view:?} first absent at top"
        );
        assert!(
            ui.debug_bounds(last).is_none(),
            "{view:?} eagerly mounted end"
        );
        let pos = ui.debug_bounds(first).unwrap().center();
        ui.simulate_event(ScrollEvent {
            position: pos,
            delta: ScrollDelta::Pixels(point(px(0.), px(-120000.))),
            ..Default::default()
        });
        frames(&mut ui, 4);
        assert!(
            ui.debug_bounds(first).is_none(),
            "{view:?} retained first after scrolling"
        );
        assert!(
            ui.debug_bounds(last).is_some(),
            "{view:?} missed last after scrolling"
        );
        click(&mut ui, last);
        ui.update(|_, cx| {
            assert!(shell.read(cx).protocol_dialog.is_some())
        });
        click(&mut ui, "host-protocol-cancel");
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn drag_and_move_hosts_and_groups_through_the_native_list() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.custom_groups = vec!["A".into(), "B".into(), "C".into()];
            p.hosts = ["one", "two", "three"]
                .into_iter()
                .map(|id| Host {
                    id: id.into(),
                    label: id.into(),
                    hostname: format!("{id}.invalid"),
                    group: Some(if id == "three" { "B" } else { "A" }.into()),
                    ..Default::default()
                })
                .collect();
            vault.replace_payload(p).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::List), w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    let snapshot = || {
        VaultRuntime::open_in_dir(root.path().to_owned(), true)
            .unwrap()
            .payload()
            .clone()
    };
    drag(
        &mut ui,
        "vault-host-card-one",
        "vault-host-card-two",
        Some(true),
    );
    assert_eq!(
        snapshot()
            .hosts
            .iter()
            .map(|h| h.id.as_str())
            .collect::<Vec<_>>(),
        ["two", "one", "three"]
    );
    drag(
        &mut ui,
        "vault-host-card-one",
        "vault-host-card-three",
        Some(true),
    );
    assert_eq!(
        snapshot()
            .hosts
            .iter()
            .find(|h| h.id == "one")
            .unwrap()
            .group
            .as_deref(),
        Some("A")
    );
    drag(&mut ui, "vault-host-card-one", "vault-group-card-B", None);
    assert_eq!(
        snapshot()
            .hosts
            .iter()
            .find(|h| h.id == "one")
            .unwrap()
            .group
            .as_deref(),
        Some("B")
    );
    drag(
        &mut ui,
        "vault-group-card-C",
        "vault-group-card-B",
        Some(false),
    );
    assert_eq!(snapshot().custom_groups, ["A", "C", "B"]);
    drag(&mut ui, "vault-group-card-B", "vault-group-card-C", None);
    assert!(snapshot().custom_groups.contains(&"C/B".into()));
    assert_eq!(
        snapshot()
            .hosts
            .iter()
            .find(|h| h.id == "one")
            .unwrap()
            .group
            .as_deref(),
        Some("C/B")
    );

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::ToggleMultiSelect, w, cx)
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-host-card-one");
    click(&mut ui, "vault-host-card-three");
    click(&mut ui, "vault-bulk-move-btn");
    click(&mut ui, "vault-move-target-trigger");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
    ui.simulate_input("C/B");
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-move-target-opt-1").is_none());
    assert!(ui.debug_bounds("vault-move-target-create").is_none());
    click(&mut ui, "vault-move-target-opt-0");
    click(&mut ui, "vault-move-hosts-cancel");
    ui.update(|_, cx| assert_eq!(shell.read(cx).vault_selected_hosts.len(), 2));
    click(&mut ui, "vault-bulk-move-btn");
    click(&mut ui, "vault-move-target-chevron");
    click(&mut ui, "vault-move-target-opt-1");
    click(&mut ui, "vault-move-hosts-confirm");
    assert!(
        snapshot()
            .hosts
            .iter()
            .all(|h| h.group.as_deref() == Some("A"))
    );
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert!(!s.vault_multi_select);
        assert_eq!(s.vault_host_viewport.moved_to.as_ref().unwrap().0, "A");
    });
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(899));
    frames(&mut ui, 2);
    ui.update(|_, cx| assert!(shell.read(cx).vault_host_viewport.moved_to.is_some()));
    drag(
        &mut ui,
        "vault-host-card-one",
        "vault-breadcrumb-all-hosts",
        None,
    );
    assert!(
        snapshot()
            .hosts
            .iter()
            .find(|h| h.id == "one")
            .unwrap()
            .group
            .is_none()
    );
    // A second drop onto the root supersedes the earlier group's timer.
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(1));
    frames(&mut ui, 2);
    ui.read(|cx| assert_eq!(shell.read(cx).vault_host_viewport.moved_to.as_ref().unwrap().0, ""));
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(899));
    frames(&mut ui, 2);
    ui.read(|cx| assert!(shell.read(cx).vault_host_viewport.moved_to.is_none()));
    app.quit();
}

fn assert_row_order(ui: &mut VisualTestContext, ids: &[&'static str]) {
    let mut previous = None;
    for &id in ids {
        let top = ui.debug_bounds(id).unwrap_or_else(|| panic!("missing {id}")).top();
        assert!(previous.is_none_or(|p| p < top), "unexpected position for {id}");
        previous = Some(top);
    }
}

fn show_manual_vault_tree(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
        s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Manual), w, cx);
    }));
    frames(ui, 2);
    click(ui, "vault-tree-expand-all");
}

fn show_terminal_tree(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.on_new_local_shell_action(&NewLocalShellAction, w, cx)
    }));
    super::super::ui_test_support::wait(ui, "local terminal", |ui| {
        ui.debug_bounds("terminal-toolbar-Sftp").is_some()
    });
    if !ui.read(|cx| shell.read(cx).sidebar_open) {
        click(ui, "top-tabs-host-tree-toggle");
    }
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(250));
    frames(ui, 2);
}

#[::core::prelude::v1::test]
fn saved_host_order_in_vault_and_terminal_trees_with_legacy_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.hosts = [
        ("z", "Zulu", Some(1000), Some("P")),
        ("b", "Alpha", Some(1000), Some("P")),
        ("a", "Alpha", Some(1000), Some("P")),
        ("legacy", "Missing", None, Some("P")),
        ("tail", "After legacy", Some(4500), Some("P")),
        ("c", "Nested", None, Some("P/C")),
        ("r1", "1500", Some(1500), None),
        ("r2", "Subset 3500", Some(3500), None),
        ("r3", "Subset legacy", None, None),
        ("r4", "2500", Some(2500), None),
        ("r5", "Subset 2300", Some(2300), None),
    ].into_iter().map(|(id, label, order, group)| Host {
        id: id.into(), label: label.into(), hostname: format!("{id}.invalid"),
        order, group: group.map(str::to_owned), ..Default::default()
    }).collect();
    let saved: Vec<_> = data.hosts.iter().map(|h| (h.id.clone(), h.order)).collect();
    vault.replace_payload(data).unwrap();
    drop(vault);

    let (_app, shell, mut ui) = window(dir.path());
    show_manual_vault_tree(&mut ui, &shell);

    // Expected orders from useVaultHostCollections / buildVisibleHostTreeItems
    // and buildHostGroupTree / flattenHostGroupTree
    // using these same records. Vault visits child groups first; terminal
    // visits direct hosts first and reorders its pre-sorted ungrouped list.
    assert_row_order(&mut ui, &[
        "vault-tree-group-P", "vault-tree-group-P/C", "vault-tree-host-c",
        "vault-tree-host-a", "vault-tree-host-b", "vault-tree-host-z",
        "vault-tree-host-legacy", "vault-tree-host-tail", "vault-tree-host-r1",
        "vault-tree-host-r5", "vault-tree-host-r4", "vault-tree-host-r2", "vault-tree-host-r3",
    ]);

    show_terminal_tree(&mut ui, &shell);
    assert_row_order(&mut ui, &[
        "sidebar-group-P", "sidebar-host-a", "sidebar-host-b", "sidebar-host-z",
        "sidebar-host-legacy", "sidebar-host-tail", "sidebar-group-P/C", "sidebar-host-c",
        "sidebar-host-r1", "sidebar-host-r5", "sidebar-host-r4", "sidebar-host-r2", "sidebar-host-r3",
    ]);
    click(&mut ui, "host-tree-search");
    ui.simulate_input("subset");
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("sidebar-group-P").is_none());
    assert_row_order(&mut ui, &["sidebar-host-r3", "sidebar-host-r5", "sidebar-host-r2"]);
    let reopened = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let unchanged: Vec<_> = reopened.payload().hosts.iter().map(|h| (h.id.clone(), h.order)).collect();
    assert_eq!(unchanged, saved);
}

#[::core::prelude::v1::test]
fn saved_group_order_uses_each_groups_own_rank_in_both_trees() {
    use netcatty_domain::models::GroupConfig;
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut data = vault.payload().clone();
    data.custom_groups = ["Zulu", "Zed/Other", "Zulu/NestedB", "Zulu/NestedA", "Best",
        "Zed/12", "Zed/2", "Alpha", "Bravo"].map(str::to_owned).to_vec();
    data.group_configs = [("Zed/Other", 5), ("Zulu/NestedB", 15), ("Zulu/NestedA", 15),
        ("Best", 15), ("Bravo", 15), ("Zed/12", 9)].into_iter().map(|(path, order)| {
        GroupConfig { path: path.into(), order: Some(order), ..Default::default() }
    }).collect();
    vault.replace_payload(data).unwrap();
    drop(vault);
    let (_app, shell, mut ui) = window(dir.path());
    show_manual_vault_tree(&mut ui, &shell);
    assert_row_order(&mut ui, &[
        "vault-tree-group-Bravo", "vault-tree-group-Best", "vault-tree-group-Zed",
        "vault-tree-group-Zed/Other", "vault-tree-group-Zed/12", "vault-tree-group-Zed/2",
        "vault-tree-group-Zulu", "vault-tree-group-Zulu/NestedB", "vault-tree-group-Zulu/NestedA",
        "vault-tree-group-Alpha",
    ]);
    show_terminal_tree(&mut ui, &shell);
    assert_row_order(&mut ui, &[
        "sidebar-group-Best", "sidebar-group-Bravo", "sidebar-group-Zed", "sidebar-group-Zed/2",
        "sidebar-group-Zed/12", "sidebar-group-Zed/Other", "sidebar-group-Zulu",
        "sidebar-group-Zulu/NestedB", "sidebar-group-Zulu/NestedA", "sidebar-group-Alpha",
    ]);
}

#[::core::prelude::v1::test]
fn nested_groups_collapse_filter_and_restore_in_native_tree() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = vec![Host {
                id: "target".into(),
                label: "Target".into(),
                hostname: "target.invalid".into(),
                group: Some("Production/West/Web".into()),
                ..Default::default()
            }];
            payload.custom_groups = vec!["Production/West/Empty".into(), "Other".into()];
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Za), w, cx);
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-tree-group-Production").is_some());
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West")
            .is_none()
    );
    click(&mut ui, "vault-tree-group-Production");
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West")
            .is_some()
    );
    assert!(ui.debug_bounds("vault-tree-host-target").is_none());

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_search_input
                .update(cx, |i, cx| i.set_value("target", w, cx))
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-tree-host-target").is_some());
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West/Empty")
            .is_none()
    );
    click(&mut ui, "vault-tree-group-Production/West");
    assert!(ui.debug_bounds("vault-tree-host-target").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_search_input
                .update(cx, |i, cx| i.set_value("", w, cx))
        })
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West")
            .is_some()
    );
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West/Web")
            .is_none()
    );
    click(&mut ui, "vault-tree-expand-all");
    assert!(ui.debug_bounds("vault-tree-host-target").is_some());
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West/Empty")
            .is_some()
    );
    app.quit();

    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        assert_eq!(shell.read(cx).vault_view_mode, VaultViewMode::Tree);
        assert_eq!(shell.read(cx).vault_sort_mode, VaultSortMode::Za);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-tree-host-target").is_some());
    click(&mut ui, "vault-tree-collapse-all");
    assert!(
        ui.debug_bounds("vault-tree-group-Production/West")
            .is_none()
    );
    assert!(
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .local_ui::<HashSet<String>>(EXPANDED)
            .unwrap()
            .is_empty()
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn sort_persistence_fallback_and_bulk_delete_jump_pruning() {
    use netcatty_domain::models::{GroupConfig, HostChainConfig};
    let root = tempfile::tempdir().unwrap();
    // Seed invalid sort value on disk — must fall back safely to Manual (`VaultView.sortPersistence.test.tsx:148-155`).
    {
        let mut settings = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
        settings
            .update_local_ui::<String>(SORT, |v| *v = "unknown-sort".into())
            .unwrap();
    }
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        assert_eq!(shell.read(cx).vault_sort_mode, VaultSortMode::Manual);
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Ip), w, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.hosts = vec![
                Host {
                    id: "bastion".into(),
                    label: "Bastion".into(),
                    hostname: "10.0.0.10".into(),
                    ..Default::default()
                },
                Host {
                    id: "app".into(),
                    label: "App".into(),
                    hostname: "10.0.0.2".into(),
                    host_chain: Some(HostChainConfig {
                        host_ids: vec!["bastion".into()],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ];
            payload.group_configs = vec![GroupConfig {
                path: "Prod".into(),
                host_chain: Some(HostChainConfig {
                    host_ids: vec!["bastion".into()],
                    ..Default::default()
                }),
                ..Default::default()
            }];
            vault.replace_payload(payload).unwrap();
            s.groups = vault.to_ui_host_groups();
            s.ungrouped_hosts = s
                .groups
                .iter()
                .find(|g| g.path.is_empty())
                .map(|g| g.hosts.clone())
                .unwrap_or_default();
            s.groups.retain(|g| !g.path.is_empty());
            s.vault_multi_select = true;
            s.vault_selected_hosts.insert("bastion".into());
            crate::chrome::vault::VaultUiOverlayState::toggle_group_selected(w.window_handle().window_id(), "Prod".into(), cx);
            s.handle_vault_action(VaultAction::BulkDeleteSelected, w, cx);
            assert!(!s.vault_multi_select);
            assert!(s.vault_selected_hosts.is_empty());
            assert!(crate::chrome::vault::VaultUiOverlayState::snapshot(w.window_handle().window_id(), cx)
                .selected_group_paths
                .is_empty());
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let p = reopened.payload();
            assert!(p.hosts.iter().all(|h| h.id != "bastion"));
            assert!(p
                .hosts
                .iter()
                .find(|h| h.id == "app")
                .unwrap()
                .host_chain
                .as_ref()
                .unwrap()
                .host_ids
                .is_empty());
            assert!(p.group_configs[0]
                .host_chain
                .as_ref()
                .unwrap()
                .host_ids
                .is_empty());
        });
    });
    app.quit();

    // Reopen window and confirm IP sort mode persisted.
    let (mut app, shell, mut _ui) = window(root.path());
    _ui.update(|_, cx| {
        assert_eq!(shell.read(cx).vault_sort_mode, VaultSortMode::Ip);
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn builtin_nav_switches_pages_and_anchors_the_menu() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    click(&mut ui, "vault-nav-keys");
    assert_eq!(shell.read_with(&ui, |s, _| s.vault_nav_section), VaultNavSection::Keychain);
    let pointer = ui.debug_bounds("vault-nav-keys").unwrap().center();
    super::super::ui_test_support::menu(&mut ui, "vault-nav-keys");
    frames(&mut ui, 2);
    let menu = ui.debug_bounds("vault-nav-context-menu").unwrap();
    assert!((menu.left() - pointer.x - px(2.)).abs() <= px(1.), "{menu:?} {pointer:?}");
    assert!((menu.top() - pointer.y).abs() <= px(1.));
    ui.simulate_keystrokes("escape");
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-nav-context-menu").is_none());
    click(&mut ui, "vault-nav-hosts");
    assert_eq!(shell.read_with(&ui, |s, _| s.vault_nav_section), VaultNavSection::Hosts);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[::core::prelude::v1::test]
fn builtin_nav_peer_drop_uses_visible_row_not_current_hover() {
    use crate::chrome::vault::sidebar::{VaultNavDropPosition, peer_drop::row_at};
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = window(root.path());
    let keys = ui.debug_bounds("vault-nav-keys").unwrap();
    let above = keys.center() - point(px(0.), px(10.));
    let below = keys.center() + point(px(0.), px(10.));
    ui.update(|w, cx| {
        assert_eq!(row_at(w, above, cx), Some(("keys".into(), VaultNavDropPosition::Before)));
        assert_eq!(row_at(w, below, cx), Some(("keys".into(), VaultNavDropPosition::After)));
        assert_eq!(row_at(w, point(keys.right() + px(40.), above.y), cx), None);
    });
    super::super::ui_test_support::menu(&mut ui, "vault-nav-notes");
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-nav-context-menu").is_some());
    ui.update(|w, cx| assert_eq!(row_at(w, above, cx), None));
}

#[::core::prelude::v1::test]
fn builtin_nav_insertion_line_follows_only_the_hovered_window() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut source) = window(root.path());
    let (handle, _peer) = app.update(|cx| {
        let appearance = shell.read(cx).appearance.clone();
        let vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| NetcattyShell::with_storage(appearance, Some(vault), Some(settings), w, cx))
        }).unwrap()
    });
    let mut peer = VisualTestContext::from_window(handle, &app);
    frames(&mut peer, 2);
    let start = source.debug_bounds("vault-nav-hosts").unwrap().center();
    let local = source.debug_bounds("vault-nav-keys").unwrap();
    let remote = peer.debug_bounds("vault-nav-keys").unwrap();
    let a = source.update(|w, _| w.window_handle().window_id());
    let b = peer.update(|w, _| w.window_handle().window_id());
    source.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
    source.simulate_event(MouseDownEvent {
        position: start, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    for position in [start + point(px(0.), px(8.)), local.center()] {
        source.simulate_event(MouseMoveEvent {
            position, pressed_button: Some(MouseButton::Left), ..Default::default()
        });
        frames(&mut source, 2);
    }
    for (owner, hit, other, miss) in [(b, remote, a, local), (a, local, b, remote)] {
        app.update(|cx| {
            VaultNavSidebarPrefs::update_drop_target(owner, "keys", hit, hit.center(), cx);
            // The same row in the other window receives a later move outside its bounds.
            let outside = point(miss.right() + px(1.), miss.center().y);
            VaultNavSidebarPrefs::update_drop_target(other, "keys", miss, outside, cx);
        });
        frames(&mut source, 2);
        frames(&mut peer, 2);
        assert_eq!(source.debug_bounds("vault-nav-insertion-line").is_some(), owner == a);
        assert_eq!(peer.debug_bounds("vault-nav-insertion-line").is_some(), owner == b);
    }
    source.update(|w, cx| assert!(VaultNavSidebarPrefs::cancel_drag(w, cx)));
}

#[::core::prelude::v1::test]
fn builtin_nav_drag_cancels_before_reordering() {
    check_nav_cancel(false);
}

#[::core::prelude::v1::test]
fn builtin_nav_drag_cancels_on_deactivation() {
    check_nav_cancel(true);
}

fn check_nav_cancel(deactivate: bool) {
    use crate::chrome::vault::sidebar::{VaultNavDropPosition, VaultNavSidebarPrefs};
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = window(root.path());
    ui.update(|_, cx| bind_global_keybindings(cx));
    if deactivate {
        ui.update(|w, _| w.activate_window());
        frames(&mut ui, 2);
        assert!(ui.update(|w, _| w.is_window_active()));
    }
    let before = ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx).config.order);
    let (source, selector) = if deactivate {
        ("hosts", "vault-nav-hosts")
    } else {
        ("notes", "vault-nav-notes")
    };
    let start = ui.debug_bounds(selector).unwrap().center();
    let end = ui.debug_bounds("vault-nav-keys").unwrap().center();
    ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
    ui.simulate_event(MouseDownEvent {
        position: start, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    for position in [start + point(px(0.), px(8.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position, pressed_button: Some(MouseButton::Left), ..Default::default()
        });
        frames(&mut ui, 2);
    }
    for (dy, expected) in [(-6., VaultNavDropPosition::Before), (6., VaultNavDropPosition::After)] {
        ui.simulate_event(MouseMoveEvent {
            position: end + point(px(0.), px(dy)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        frames(&mut ui, 2);
        let dragging = ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx));
        assert_eq!(dragging.dragged_item.as_deref(), Some(source));
        let indicator = dragging.active_drop.unwrap();
        assert_eq!(indicator.window, ui.update(|w, _| w.window_handle().window_id()));
        assert_eq!(indicator.target_id, "keys");
        assert_eq!(indicator.position, expected);
    }
    if deactivate {
        ui.deactivate_window();
    } else {
        ui.simulate_keystrokes("escape");
    }
    frames(&mut ui, 2);
    let after = ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx));
    ui.simulate_event(MouseUpEvent {
        position: end, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    frames(&mut ui, 2);
    assert_eq!(ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx).config.order), before);
    assert!(after.active_drop.is_none() && after.dragged_item.is_none());
    assert_eq!(after.config.order, before);
    if deactivate {
        ui.update(|w, _| w.activate_window());
        frames(&mut ui, 2);
    }
    drag(&mut ui, "vault-nav-hosts", "vault-nav-keys", Some(true));
    let mut expected = before;
    expected.swap(0, 1);
    assert_eq!(ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx).config.order), expected);
    drag(&mut ui, "vault-nav-notes", "vault-nav-hosts", Some(true));
    let notes = expected.remove(expected.iter().position(|id| id == "notes").unwrap());
    expected.insert(2, notes);
    assert_eq!(ui.read(|cx| VaultNavSidebarPrefs::snapshot(cx).config.order), expected);
}

#[::core::prelude::v1::test]
fn vault_nav_sidebar_context_menu_customize_plugin_page_and_persistence() {
    use crate::chrome::vault::sidebar::{
        PluginVaultNavDescriptor, PluginViewBadgeDisplay, PluginViewBadgeTone,
        VaultNavSidebarPrefs,
    };
    let root = tempfile::tempdir().unwrap();
    let nav_cfg_path = root.path().join("vault-nav-config.json");
    // The live plugin scan would replace the injected page with the empty profile's catalog.
    let (mut app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        VaultNavSidebarPrefs::bind_storage_path(nav_cfg_path.clone(), cx);
        crate::runtime::plugin_host_views::install_offline_owner(w.window_handle().window_id(), cx);
        VaultNavSidebarPrefs::sync_plugin_pages(
            vec![PluginVaultNavDescriptor {
                nav_id: "plugin-vault:demo.view".into(),
                plugin_id: "demo".into(),
            plugin_view_id: "demo.view".into(),
                plugin_name: "Demo Plugin".into(),
                label: "Demo Vault".into(),
                icon: gpui_kit::assets::IconName::Puzzle,
                badge: Some(PluginViewBadgeDisplay {
                    plugin_id: "demo".into(),
                    view_id: "demo.view".into(),
                    count: Some(5),
                    text: None,
                    dot: false,
                    tone: PluginViewBadgeTone::Info,
                    tooltip: Some("5 alerts".into()),
                }),
            }],
            &["demo".to_string()],
            cx,
        );
        shell.update(cx, |s, _| {
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.vault_nav_section = VaultNavSection::Hosts;
        });
        w.render_frame(cx);
    });

    // No standalone Customize button in footer (`02a-063`), Settings present, plugin nav present (`02a-001`, `02a-055`)
    assert!(ui.debug_bounds("vault-sidebar-customize-trigger").is_none());
    assert!(ui.debug_bounds("vault-sidebar-settings").is_some());
    assert!(ui.debug_bounds("vault-nav-plugin-vault:demo.view").is_some());
    assert!(ui.debug_bounds("vault-nav-monitor").is_none());

    // Click plugin nav item -> renders PluginVaultPage (`02a-066`)
    click(&mut ui, "vault-nav-plugin-vault:demo.view");
    assert!(ui.debug_bounds("plugin-vault-page").is_some());

    // Switch to Keychain, right-click it, open context menu (`02a-109`, `02a-112`), hide active section -> falls back to Hosts (`02a-002`)
    click(&mut ui, "vault-nav-keys");
    ui.update(|w, cx| {
        assert_eq!(shell.read(cx).vault_nav_section, VaultNavSection::Keychain);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("plugin-vault-page").is_none());
    let keys_pos = ui.debug_bounds("vault-nav-keys").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: keys_pos,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("vault-nav-context-menu").is_some());
    assert!(ui.debug_bounds("vault-nav-ctx-customize").is_some());
    assert!(ui.debug_bounds("vault-nav-ctx-reset").is_some());
    click(&mut ui, "vault-nav-ctx-hide");
    ui.update(|w, cx| {
        assert_eq!(shell.read(cx).vault_nav_section, VaultNavSection::Hosts);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-nav-keys").is_none());

    // Reload persisted config from disk -> keys remains hidden (`02a-002`)
    ui.update(|w, cx| {
        VaultNavSidebarPrefs::bind_storage_path(nav_cfg_path.clone(), cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("vault-nav-keys").is_none());

    // Right-click Hosts -> Reset to default restores keys (`02a-112`)
    let hosts_pos = ui.debug_bounds("vault-nav-hosts").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: hosts_pos,
        click_count: 1,
        ..Default::default()
    });
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "vault-nav-ctx-reset");
    assert!(ui.debug_bounds("vault-nav-keys").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn vault_host_collection_pinned_general_filter_group_menu_and_context_menus() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(root.path());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            // Implicit "General" group (NOT in custom_groups, no General/* child) should be hidden at root (`02b-091`)
            payload.custom_groups = vec!["Prod/EU".into()];
            payload.hosts = vec![
                Host {
                    id: "h-gen".into(),
                    label: "General Box".into(),
                    hostname: "gen.invalid".into(),
                    group: Some("General".into()),
                    ..Default::default()
                },
                Host {
                    id: "h-pin-b".into(),
                    label: "Beta Pinned".into(),
                    hostname: "beta.invalid".into(),
                    group: Some("Prod/EU".into()),
                    pinned: Some(true),
                    ..Default::default()
                },
                Host {
                    id: "h-pin-a".into(),
                    label: "Alpha Pinned".into(),
                    hostname: "alpha.invalid".into(),
                    group: Some("Prod".into()),
                    pinned: Some(true),
                    ..Default::default()
                },
            ];
            vault.replace_payload(payload).unwrap();
            let mut groups = vault.to_ui_host_groups();
            s.ungrouped_hosts.clear();
            groups.retain(|g| {
                if g.path.is_empty() {
                    s.ungrouped_hosts.extend(g.hosts.clone());
                    false
                } else {
                    true
                }
            });
            s.groups = groups;
            s.set_active_tab_id(VAULT_TAB_ID.into());
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Grid), w, cx);
        });
    });
    frames(&mut ui, 2);

    // `02b-091`: auto-generated "General" hidden at root; "Prod" visible
    assert!(ui.debug_bounds("vault-group-card-General").is_none());
    assert!(ui.debug_bounds("vault-group-card-Prod").is_some());
    // `02b-085`, `02b-136`: Pinned section visible at root, sorted alphabetically (Alpha before Beta)
    assert!(ui.debug_bounds("vault-hosts-pinned").is_some());
    let alpha_x = ui.debug_bounds("vault-host-card-h-pin-a").unwrap().origin.x;
    let beta_x = ui.debug_bounds("vault-host-card-h-pin-b").unwrap().origin.x;
    assert!(alpha_x < beta_x, "pinned hosts should sort A-Z by label");

    // `02b-052`, `02b-100`: Host right-click opens host-context-menu near cursor with Pin/Unpin, Copy, Edit, SFTP, Delete
    let card_pos = ui.debug_bounds("vault-host-card-h-gen").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: card_pos,
        click_count: 1,
        ..Default::default()
    });
    frames(&mut ui, 1);
    assert!(ui.debug_bounds("host-context-menu").is_some());
    assert!(ui.debug_bounds("host-ctx-connect").is_some());
    assert!(ui.debug_bounds("host-ctx-sftp").is_some());
    assert!(ui.debug_bounds("host-ctx-copy-address").is_some());
    assert!(ui.debug_bounds("host-ctx-copy-credentials").is_some());
    assert!(ui.debug_bounds("host-ctx-pin").is_some());
    assert!(ui.debug_bounds("host-ctx-del").is_some());
    // Click Pin -> h-gen becomes pinned
    click(&mut ui, "host-ctx-pin");
    frames(&mut ui, 1);
    ui.read(|cx| {
        let h = shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .payload()
            .hosts
            .iter()
            .find(|h| h.id == "h-gen")
            .unwrap();
        assert_eq!(h.pinned, Some(true));
    });

    // `02b-056`, `02b-141`: Grid cards use New Subgroup, Group Settings and Delete Group
    let grp_pos = ui.debug_bounds("vault-group-card-Prod").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: grp_pos,
        click_count: 1,
        ..Default::default()
    });
    frames(&mut ui, 1);
    assert!(ui.debug_bounds("group-menu-new-host").is_none());
    assert!(ui.debug_bounds("group-menu-new").is_some());
    assert!(ui.debug_bounds("group-menu-edit").is_some());
    assert!(ui.debug_bounds("group-menu-rename").is_none());
    assert!(ui.debug_bounds("group-menu-delete").is_some());
    click(&mut ui, "group-menu-edit");
    frames(&mut ui, 1);
    ui.update(|w, cx| {
        assert_eq!(shell.read(cx).aside_editing_group_path.as_deref(), Some("Prod"));
        shell.update(cx, |s, cx| s.handle_vault_action(VaultAction::CloseAside, w, cx));
    });

    // `02b-084`, `02b-091`, `02b-138`: Drill into "Prod" -> hides Pinned section, reveals nested child group "Prod/EU"
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(
                VaultAction::SelectGroupBreadcrumb(Some("Prod".into())),
                w,
                cx,
            );
        });
    });
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-hosts-pinned").is_none());
    assert!(ui.debug_bounds("vault-group-card-Prod/EU").is_some());

    // `02b-056`, `02b-114`, `02b-155`, `02b-162`: Tree view renders nested depth indentation, group menu, host menu, multi-select hides edit button
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::SelectGroupBreadcrumb(None), w, cx);
            s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Tree), w, cx);
            s.handle_vault_action(VaultAction::ExpandAllTreeGroups, w, cx);
        });
    });
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-tree-group-Prod").is_some());
    assert!(ui.debug_bounds("vault-tree-group-Prod/EU").is_some());
    assert!(ui.debug_bounds("vault-tree-host-h-pin-b").is_some());
    let tree_grp_pos = ui.debug_bounds("vault-tree-group-Prod/EU").unwrap().center();
    ui.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position: tree_grp_pos,
        click_count: 1,
        ..Default::default()
    });
    frames(&mut ui, 1);
    assert!(ui.debug_bounds("group-menu-new-host").is_none());
    assert!(ui.debug_bounds("group-menu-edit").is_none());
    assert!(ui.debug_bounds("group-menu-rename").is_some());
    click(&mut ui, "group-menu-delete");
    frames(&mut ui, 1);
    assert!(ui.debug_bounds("vault-delete-group-cancel").is_some());
    click(&mut ui, "vault-delete-group-cancel");
    app.quit();
}

#[::core::prelude::v1::test]
fn desktop_navigation_and_notes_mode_respect_native_reset() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs;
    use crate::chrome::vault::notes::NoteEditorMode;
    let root = tempfile::tempdir().unwrap();
    let layout = serde_json::json!({
        "order": ["notes", "bad-id", "hosts", "notes", "keys"],
        "hidden": ["hosts", "logs"]
    });
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_local_ui("netcatty_vault_nav_config_v1", |v| *v = layout.clone()).unwrap();
    settings.update_local_ui(NoteEditorMode::STORAGE_KEY, |v: &mut String| *v = "preview".into()).unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, cx| {
        let prefs = VaultNavSidebarPrefs::snapshot(cx);
        assert_eq!(&prefs.config.order[..3], &["notes", "hosts", "keys"]);
        assert_eq!(prefs.config.hidden, ["logs"]);
        let notes = &shell.read(cx).vault_subpages.notes;
        assert_eq!(notes.editor_mode, NoteEditorMode::Reading);
        assert!(notes.preview_mode);
        VaultNavSidebarPrefs::bind_storage_path(root.path().join("vault-nav-config.json"), cx);
        VaultNavSidebarPrefs::apply_desktop_layout(&layout, cx);
        assert_eq!(VaultNavSidebarPrefs::snapshot(cx).config.hidden, ["logs"]);
        VaultNavSidebarPrefs::reset_defaults(cx);
        VaultNavSidebarPrefs::apply_desktop_layout(&layout, cx);
        assert!(VaultNavSidebarPrefs::snapshot(cx).config.hidden.is_empty());
        w.render_frame(cx);
    });
}

#[::core::prelude::v1::test]
fn arabic_vault_mirrors_grid_and_both_resize_edges_without_changing_host_ids() {
    let root = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
    for id in ["alpha", "bravo"] {
        vault.upsert_host(Host {
            id: id.into(), label: id.into(), hostname: format!("{id}.invalid"),
            ..Default::default()
        }).unwrap();
    }
    drop(vault);
    let (_app, shell, mut ui) = window(root.path());
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.select_tab(VAULT_TAB_ID.into(), w, cx);
        s.appearance.update(cx, |store, cx| store.set_ui_language("ar", cx));
        s.handle_vault_action(VaultAction::SetViewMode(VaultViewMode::Grid), w, cx);
    }));
    frames(&mut ui, 3);
    let nav = ui.debug_bounds("vault-sidebar").unwrap();
    let surface = ui.debug_bounds("vault-surface").unwrap();
    assert!(nav.left() >= surface.right());
    let alpha = ui.debug_bounds("vault-host-card-alpha").unwrap();
    let bravo = ui.debug_bounds("vault-host-card-bravo").unwrap();
    assert!(alpha.left() > bravo.right());
    assert!(surface.right() - alpha.right() < px(42.));
    assert!(ui.debug_bounds("vault-connect-btn").unwrap().left() >
        ui.debug_bounds("vault-new-host-main").unwrap().right());

    crate::shell::ui_test_support::drag_points(
        &mut ui, bravo.center(), point(alpha.right() - px(6.), alpha.center().y),
    );
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(36));
    frames(&mut ui, 2);
    let moving = ui.debug_bounds("vault-host-card-bravo").unwrap().left();
    assert!(moving > bravo.left() && moving < alpha.left());
    ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(144));
    frames(&mut ui, 3);
    assert!(ui.debug_bounds("vault-host-card-bravo").unwrap().left()
        > ui.debug_bounds("vault-host-card-alpha").unwrap().right());

    let resize = |ui: &mut VisualTestContext, id: &'static str, dx: f32| {
        let start = ui.debug_bounds(id).unwrap().center();
        let end = start + point(px(dx), px(0.));
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        frames(ui, 2);
        assert_eq!(ui.debug_bounds(id).unwrap().center().x, end.x, "preview {id}");
        ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
        frames(ui, 2);
        assert_eq!(ui.debug_bounds(id).unwrap().center().x, end.x, "released {id}");
    };
    resize(&mut ui, "vault-sidebar-resize-handle", -32.);
    click(&mut ui, "vault-new-host-main");
    frames(&mut ui, 3);
    let edge = ui.debug_bounds("vault-aside-resize-handle").unwrap().center().x;
    assert!(edge < surface.center().x);
    resize(&mut ui, "vault-aside-resize-handle", 28.);
    assert!(ui.debug_bounds("vault-host-card-alpha").unwrap().left() > edge);
}

#[::core::prelude::v1::test]
fn vault_nav_customize_drag_and_move_buttons_use_manageable_order_and_persist() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs as Nav;
    use super::super::ui_test_support::menu;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("vault-nav-config.json");
    let (_app, _shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        bind_global_keybindings(cx);
        Nav::bind_storage_path(path.clone(), cx);
        Nav::set_item_visible("keys", false, "hosts", cx);
    });
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-nav-keys").is_none());
    menu(&mut ui, "vault-nav-hosts");
    click(&mut ui, "vault-nav-ctx-customize");
    frames(&mut ui, 2);
    let order = |ui: &VisualTestContext| ui.read(|cx| Nav::snapshot(cx).manageable_ids());
    assert_eq!(&order(&ui)[..3], ["hosts", "keys", "proxies"]);
    click(&mut ui, "vault-nav-cust-up-hosts");
    assert_eq!(&order(&ui)[..3], ["hosts", "keys", "proxies"]);
    drag(&mut ui, "vault-nav-cust-row-hosts", "vault-nav-cust-row-keys", Some(true));
    assert_eq!(&order(&ui)[..3], ["keys", "hosts", "proxies"]);
    drag(&mut ui, "vault-nav-cust-row-proxies", "vault-nav-cust-row-keys", Some(false));
    assert_eq!(&order(&ui)[..3], ["proxies", "keys", "hosts"]);
    click(&mut ui, "vault-nav-cust-up-hosts");
    assert_eq!(&order(&ui)[..3], ["proxies", "hosts", "keys"]);
    for _ in 0..96 {
        if ui.debug_bounds("vault-nav-cust-down-proxies-focused").is_some() {
            break;
        }
        ui.update(|w, cx| w.focus_next(cx));
        frames(&mut ui, 1);
    }
    assert!(ui.debug_bounds("vault-nav-cust-down-proxies-focused").is_some());
    ui.simulate_keystrokes("enter");
    frames(&mut ui, 2);
    assert_eq!(&order(&ui)[..3], ["hosts", "proxies", "keys"]);
    ui.update(|_, cx| Nav::bind_storage_path(path, cx));
    frames(&mut ui, 2);
    assert_eq!(&order(&ui)[..3], ["hosts", "proxies", "keys"]);
    assert!(ui.debug_bounds("vault-nav-keys").is_none());
    if ui.debug_bounds("vault-nav-customize-list").is_none() {
        menu(&mut ui, "vault-nav-hosts");
        click(&mut ui, "vault-nav-ctx-customize");
    }
    click(&mut ui, "vault-nav-customize-reset");
    assert_eq!(&order(&ui)[..3], ["hosts", "keys", "proxies"]);
    assert!(ui.debug_bounds("vault-nav-keys").is_some());
}

#[::core::prelude::v1::test]
fn vault_nav_customize_cancel_clears_local_drag_and_toggle_falls_back() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs as Nav;
    use super::super::ui_test_support::menu;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(root.path());
    ui.update(|_, cx| {
        bind_global_keybindings(cx);
        Nav::bind_storage_path(root.path().join("vault-nav-config.json"), cx);
    });
    click(&mut ui, "vault-nav-keys");
    menu(&mut ui, "vault-nav-keys");
    click(&mut ui, "vault-nav-ctx-customize");
    click(&mut ui, "vault-nav-vis-keys");
    frames(&mut ui, 2);
    assert!(ui.debug_bounds("vault-nav-keys").is_none());
    assert!(ui.debug_bounds("vault-nav-vis-hosts").is_none());
    assert_eq!(ui.read(|cx| shell.read(cx).vault_nav_section), VaultNavSection::Hosts);
    let before = ui.read(|cx| Nav::snapshot(cx).config);
    let start = ui.debug_bounds("vault-nav-cust-row-hosts").unwrap().center();
    let target = ui.debug_bounds("vault-nav-cust-row-keys").unwrap();
    let end = target.center() + point(px(0.), px(4.));
    ui.simulate_event(MouseMoveEvent { position: start, ..Default::default() });
    ui.simulate_event(MouseDownEvent {
        position: start, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    for position in [start + point(px(8.), px(0.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position, pressed_button: Some(MouseButton::Left), ..Default::default()
        });
        frames(&mut ui, 2);
    }
    let line = ui.debug_bounds("vault-nav-cust-insertion-line").unwrap();
    assert_eq!(line.size.height, px(2.));
    assert_eq!(line.center().y, target.bottom());
    assert!(ui.debug_bounds("vault-nav-insertion-line").is_none());
    ui.simulate_keystrokes("escape");
    frames(&mut ui, 2);
    ui.simulate_event(MouseUpEvent {
        position: end, button: MouseButton::Left, click_count: 1, ..Default::default()
    });
    frames(&mut ui, 2);
    let after = ui.read(|cx| Nav::snapshot(cx));
    assert!(after.active_drop.is_none() && after.dragged_item.is_none());
    assert_eq!(before, after.config);
    assert!(ui.debug_bounds("vault-nav-cust-insertion-line").is_none());
}

#[::core::prelude::v1::test]
fn vault_nav_collapsed_drag_resolves_both_halves_and_restores_expanded_order() {
    use crate::chrome::vault::sidebar::VaultNavSidebarPrefs as Nav;
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = window(root.path());
    ui.update(|_, cx| Nav::bind_storage_path(root.path().join("vault-nav-config.json"), cx));
    frames(&mut ui, 2);
    click(&mut ui, "vault-sidebar-brand-toggle");
    frames(&mut ui, 2);
    assert_eq!(ui.debug_bounds("vault-sidebar").unwrap().size.width, px(56.));
    drag(&mut ui, "vault-nav-proxies", "vault-nav-hosts", Some(false));
    assert_eq!(&ui.read(|cx| Nav::snapshot(cx).visible_ids())[..3], ["proxies", "hosts", "keys"]);
    drag(&mut ui, "vault-nav-hosts", "vault-nav-keys", Some(true));
    click(&mut ui, "vault-sidebar-brand-toggle");
    frames(&mut ui, 2);
    assert_eq!(&ui.read(|cx| Nav::snapshot(cx).visible_ids())[..3], ["proxies", "keys", "hosts"]);
    assert_row_order(&mut ui, &["vault-nav-proxies", "vault-nav-keys", "vault-nav-hosts"]);
}

#[::core::prelude::v1::test]
fn vault_grid_single_host_reorders_before_release_and_resolves_new_mouse_up_target() {
    for (mode, multi, reduced) in [
        (VaultViewMode::Grid, false, false),
        (VaultViewMode::Grid, false, true),
        (VaultViewMode::Grid, true, false),
        (VaultViewMode::List, false, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        ui.simulate_resize(size(px(1320.), px(900.)));
        ui.update(|w, cx| {
            cx.set_reduce_motion(reduced);
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.hosts = ["a", "b", "c"]
                    .map(|id| Host {
                        id: id.into(),
                        label: id.into(),
                        hostname: format!("{id}.invalid"),
                        ..Default::default()
                    })
                    .into();
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SetViewMode(mode), w, cx);
                s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Az), w, cx);
                if multi {
                    s.vault_multi_select = true;
                    s.vault_selected_hosts = ["a".to_owned(), "c".to_owned()].into();
                }
                cx.notify();
            })
        });
        frames(&mut ui, 3);
        let painted = |ui: &VisualTestContext| ui.read(|cx| shell.read(cx).vault_host_viewport.painted_host("a"));
        let start = ui.debug_bounds("vault-host-card-a").unwrap().center();
        let b = ui.debug_bounds("vault-host-card-b").unwrap();
        let end = if mode == VaultViewMode::Grid {
            point(b.right() - px(10.), b.center().y)
        } else {
            point(b.center().x, b.bottom() - px(6.))
        };
        ui.simulate_mouse_move(start, None, Default::default());
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        for position in [start + point(px(8.), px(1.)), end] {
            ui.simulate_mouse_move(position, Some(MouseButton::Left), Default::default());
            frames(&mut ui, 2);
        }
        let check = |ui: &mut VisualTestContext, expected: [&str; 3], sort| {
            ui.read(|cx| {
                let s = shell.read(cx);
                let hosts = &s.vault_runtime.as_ref().unwrap().payload().hosts;
                assert_eq!(
                    hosts.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
                    expected
                );
                assert_eq!(s.vault_sort_mode, sort);
            });
        };
        if mode == VaultViewMode::Grid && !multi {
            check(&mut ui, ["b", "a", "c"], VaultSortMode::Manual);
            let initial = painted(&ui).x;
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(36));
            frames(&mut ui, 2);
            let mid = painted(&ui).x;
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(144));
            frames(&mut ui, 2);
            let final_x = painted(&ui).x;
            if reduced {
                assert_eq!(initial, final_x);
                assert_eq!(mid, final_x);
            } else {
                assert!(initial < mid && mid < final_x, "{initial:?} {mid:?} {final_x:?}");
                assert!((mid - (initial + final_x) * 0.5).abs() < px(1.));
            }
            assert!(ui.debug_bounds("vault-host-card-a").unwrap().contains(&end));
            assert!(
                ui.debug_bounds("vault-drop-indicator-after-host-b")
                    .is_none()
            );
            // Release on C without a move event on C. The last hover was B.
            let c = ui.debug_bounds("vault-host-card-c").unwrap();
            let release = point(c.right() - px(10.), c.center().y);
            ui.simulate_mouse_up(release, MouseButton::Left, Default::default());
            frames(&mut ui, 2);
            check(&mut ui, ["b", "c", "a"], VaultSortMode::Manual);
        } else {
            check(&mut ui, ["a", "b", "c"], VaultSortMode::Az);
            ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
            frames(&mut ui, 2);
            if multi {
                check(&mut ui, ["a", "b", "c"], VaultSortMode::Az);
            } else {
                check(&mut ui, ["b", "a", "c"], VaultSortMode::Manual);
            }
        }
        app.quit();
    }
}

#[path = "vault_grid_drop_tests.rs"]
mod grid_drop;
