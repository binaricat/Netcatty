use super::*;
use crate::chrome::vault::known_hosts::KnownHostsSortMode;
use crate::shell::ui_test_support::{click, drag, drag_points, offline_window};
use gpui_kit::test::TestWindowExt;

fn setup(dir: &std::path::Path) -> Vec<KnownHost> {
    let mut vault = VaultRuntime::open_in_dir(dir.into(), true).unwrap();
    let mut p = vault.payload().clone();
    p.known_hosts=serde_json::from_value(serde_json::json!([
        {"id":"z","hostname":"z.test","port":22,"keyType":"ssh-ed25519","publicKey":"test-z","order":3000,"discoveredAt":5},
        {"id":"old","hostname":"b.test","port":2200,"keyType":"ssh-rsa","publicKey":"test-old","order":1500,"discoveredAt":1,"hiddenField":"kept"},
        {"id":"a","hostname":"a.test","port":22,"keyType":"ssh-ed25519","publicKey":"test-a","order":1000,"discoveredAt":4},
        {"id":"b","hostname":"b.test","port":22,"keyType":"ssh-ed25519","publicKey":"test-b","order":2000,"discoveredAt":3}
    ])).unwrap();
    vault.replace_payload(p).unwrap();
    // Opening an existing vault also performs the legacy fingerprint upgrade.
    // Compare two persisted snapshots after that one-time migration.
    persisted(dir)
}

fn persisted(dir: &std::path::Path) -> Vec<KnownHost> {
    VaultRuntime::open_in_dir(dir.into(), true)
        .unwrap()
        .payload()
        .known_hosts
        .clone()
}

#[::core::prelude::v1::test]
fn known_host_reorder_grid_and_list_preserve_hidden_keys_and_disable_filtered_drag() {
    let dir = tempfile::tempdir().unwrap();
    let mut before = setup(dir.path());
    let (_app, shell, mut ui) = offline_window(dir.path());
    ui.simulate_resize(size(px(1240.), px(800.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            s.vault_nav_section = VaultNavSection::KnownHosts;
            s.vault_subpages.known_hosts.list_mode = false;
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("kh-item-old").is_none());
    let pos = |u: &mut VisualTestContext, id| u.debug_bounds(id).unwrap().center();
    assert!(pos(&mut ui, "kh-item-a").x < pos(&mut ui, "kh-item-b").x);
    assert!(pos(&mut ui, "kh-item-b").x < pos(&mut ui, "kh-item-z").x);
    let start = pos(&mut ui, "kh-item-z");
    let end = ui.debug_bounds("kh-item-a").unwrap();
    drag_points(&mut ui, start, point(end.left() + px(6.), end.center().y));
    assert!(pos(&mut ui, "kh-item-z").x < pos(&mut ui, "kh-item-a").x);
    let order = |path: &std::path::Path| {
        persisted(path)
            .iter()
            .map(|k| k.order.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(order(dir.path()), vec![1000, 3000, 2000, 4000]);
    click(&mut ui, "kh-mode-toggle");
    click(&mut ui, "kh-mode-toggle-list");
    click(&mut ui, "kh-sort-toggle");
    click(&mut ui, "kh-sort-toggle-az");
    assert!(pos(&mut ui, "kh-item-a").y < pos(&mut ui, "kh-item-z").y);
    drag(&mut ui, "kh-item-a", "kh-item-b", Some(true));
    assert_eq!(
        ui.read(|cx| shell.read(cx).vault_subpages.known_hosts.sort_mode),
        KnownHostsSortMode::Manual
    );
    assert!(pos(&mut ui, "kh-item-b").y < pos(&mut ui, "kh-item-a").y);
    assert_eq!(order(dir.path()), vec![1000, 2000, 4000, 3000]);
    drag(&mut ui, "kh-item-b", "kh-item-z", Some(false));
    assert!(pos(&mut ui, "kh-item-b").y < pos(&mut ui, "kh-item-z").y);
    let mut after = persisted(dir.path());
    assert_eq!(order(dir.path()), vec![2000, 3000, 4000, 1000]);
    for key in before.iter_mut().chain(&mut after) {
        key.order = None;
    }
    assert_eq!(before, after);
    ui.update(|w, cx| UiInputRegistry::focus("vault.known_hosts.search.0", w, cx));
    ui.simulate_input("test");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .vault_subpages
            .known_hosts
            .search_query
            .clone()),
        "test"
    );
    drag(&mut ui, "kh-item-b", "kh-item-a", Some(true));
    assert_eq!(order(dir.path()), vec![2000, 3000, 4000, 1000]);
}

#[::core::prelude::v1::test]
fn known_host_reorder_uses_locked_revision_and_ignores_removed_targets() {
    let dir = tempfile::tempdir().unwrap();
    setup(dir.path());
    let open = || VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut stale = open();
    let mut updated = open();
    let mut payload = updated.payload().clone();
    payload.known_hosts[0].order = None;
    payload.known_hosts[1].fingerprint = Some("synthetic-updated".into());
    payload.known_hosts[2].order = Some(1000);
    updated.replace_payload(payload).unwrap();
    stale.reorder_known_host_keys("b", "z", false).unwrap();
    let rows = persisted(dir.path());
    assert_eq!(rows[1].fingerprint.as_deref(), Some("synthetic-updated"));
    assert_eq!(
        rows.iter()
            .map(|row| row.order.unwrap())
            .collect::<Vec<_>>(),
        vec![3000, 4000, 1000, 2000]
    );
    open().forget_ssh_host_key("z").unwrap();
    let post_delete = persisted(dir.path());
    stale.reorder_known_host_keys("b", "z", true).unwrap();
    assert_eq!(persisted(dir.path()), post_delete);
}

#[::core::prelude::v1::test]
fn known_host_limit_applies_after_sort_and_search_without_losing_hidden_rows() {
    use crate::chrome::vault::known_hosts::KnownHostItem;
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    ui.simulate_resize(size(px(1240.), px(800.)));
    for list in [true, false] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.select_tab(VAULT_TAB_ID.into(), w, cx);
                s.vault_nav_section = VaultNavSection::KnownHosts;
                let state = &mut s.vault_subpages.known_hosts;
                state.list_mode = list;
                state.sort_mode = KnownHostsSortMode::Oldest;
                state.search_query.clear();
                state.search_rev += 1;
                state.ssh_hosts = (0..101).rev().map(|i| KnownHostItem {
                    id: format!("entry{i}"),
                    hostname: format!("host{i}.test"),
                    port: 22,
                    key_type: "ssh-ed25519".into(),
                    fingerprint: "SHA256:host100".into(),
                    discovered_at: i,
                    order: None,
                    converted_to_host_id: None,
                }).collect();
                cx.notify();
            });
            w.render_frame(cx);
            shell.read(cx).vault_subpages.known_hosts.ssh_scroll
                .scroll_to_item(100, gpui_kit::ScrollStrategy::Top);
        });
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
        assert!(ui.debug_bounds("kh-item-entry99").is_some());
        assert!(ui.debug_bounds("kh-item-entry100").is_none());
        assert!(ui.debug_bounds("kh-limited").is_some());
        ui.update(|w,cx| {
            shell.update(cx, |s,cx| {
                let state = &mut s.vault_subpages.known_hosts;
                assert_eq!(state.ssh_hosts.len(),101);
                state.search_query = "host100".into();
                state.search_rev += 1;
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
        assert!(ui.debug_bounds("kh-item-entry100").is_some());
        assert!(ui.debug_bounds("kh-limited").is_none());
    }
}
