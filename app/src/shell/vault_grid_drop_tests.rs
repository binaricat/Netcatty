use super::*;

#[::core::prelude::v1::test]
fn vault_grid_group_release_resolves_edge_nesting_and_changed_target() {
    check_release(VaultViewMode::Grid);
}

#[::core::prelude::v1::test]
fn vault_list_group_release_resolves_edge_nesting_and_changed_target() {
    check_release(VaultViewMode::List);
}

fn check_release(mode: VaultViewMode) {
    // The final mouse-up may arrive without a corresponding move.
    for case in ["edge", "inside", "other", "host"] {
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        ui.simulate_resize(size(px(1320.), px(900.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.custom_groups = vec!["A".into(), "B".into(), "C".into()];
                payload.hosts = vec![Host {
                    id: "one".into(),
                    label: "One".into(),
                    hostname: "one.invalid".into(),
                    ..Default::default()
                }];
                vault.replace_payload(payload).unwrap();
                s.refresh_named_rows();
                s.set_active_tab_id(VAULT_TAB_ID.into());
                s.handle_vault_action(VaultAction::SetViewMode(mode), w, cx);
                s.handle_vault_action(VaultAction::SetSortMode(VaultSortMode::Az), w, cx);
                cx.notify();
            })
        });
        frames(&mut ui, 3);
        let selector = if case == "host" {
            "vault-host-card-one"
        } else {
            "vault-group-card-A"
        };
        let start = ui.debug_bounds(selector).unwrap().center();
        let b = ui.debug_bounds("vault-group-card-B").unwrap();
        let c = ui.debug_bounds("vault-group-card-C").unwrap();
        let after = |bounds: Bounds<Pixels>| {
            if mode == VaultViewMode::Grid {
                point(bounds.right() - px(10.), bounds.center().y)
            } else {
                point(bounds.center().x, bounds.bottom() - px(5.))
            }
        };
        let edge = after(b);
        let hover = if case == "inside" { edge } else { b.center() };
        ui.simulate_mouse_move(start, None, Default::default());
        ui.simulate_mouse_down(start, MouseButton::Left, Default::default());
        for position in [start + point(px(8.), px(1.)), hover] {
            ui.simulate_mouse_move(position, Some(MouseButton::Left), Default::default());
            frames(&mut ui, 2);
        }
        let mark = if case == "inside" {
            "vault-drop-indicator-after-group-B"
        } else {
            "vault-drop-indicator-inside-group-B"
        };
        assert!(
            ui.debug_bounds(mark).is_some(),
            "{case}: missing hover feedback"
        );
        ui.read(|cx| {
            let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
            assert_eq!(vault.payload().custom_groups, ["A", "B", "C"]);
            assert!(vault.payload().hosts[0].group.is_none());
        });
        if case == "host" {
            // Leave the target without entering another card, then re-enter.
            let outside = point(px(1.), px(1.));
            ui.simulate_mouse_move(outside, Some(MouseButton::Left), Default::default());
            frames(&mut ui, 2);
            assert!(ui.debug_bounds(mark).is_none());
            ui.simulate_mouse_move(hover, Some(MouseButton::Left), Default::default());
            frames(&mut ui, 2);
            assert!(ui.debug_bounds(mark).is_some());
        }
        let release = match case {
            "edge" => edge,
            "inside" => b.center(),
            "other" => after(c),
            _ => c.center(),
        };
        ui.simulate_mouse_up(release, MouseButton::Left, Default::default());
        frames(&mut ui, 2);
        ui.read(|cx| {
            let vault = shell
                .read(cx)
                .vault_runtime
                .as_ref()
                .unwrap()
                .reopen()
                .unwrap();
            let groups = &vault.payload().custom_groups;
            match case {
                "edge" => assert_eq!(groups.as_slice(), ["B", "A", "C"]),
                "inside" => assert!(groups.iter().any(|g| g == "B/A")),
                "other" => assert_eq!(groups.as_slice(), ["B", "C", "A"]),
                _ => assert_eq!(vault.payload().hosts[0].group.as_deref(), Some("C")),
            }
        });
        app.quit();
    }
}
