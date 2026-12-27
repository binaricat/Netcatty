use super::*;

fn resize(ui: &mut VisualTestContext, selector: &'static str, dx: f32) {
    let start = ui.debug_bounds(selector).unwrap().center();
    let end = start + point(px(dx), px(0.));
    ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    for position in [start + point(px(dx / 2.), px(0.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!ui.read(|cx| cx.has_active_drag()));
}

#[::core::prelude::v1::test]
fn single_move_before_release_updates_width_without_sorting_or_reaching_another_tab() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let start = ui.debug_bounds("sftp-resize-left-Name").unwrap().center();
        let end = start + point(px(80.), px(0.));
        ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        ui.simulate_event(MouseMoveEvent {
            position: end,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            assert_eq!(tab.column_widths.name, 60.);
            assert_eq!(tab.sort_order, crate::chrome::sftp::state::SftpSortOrder::Asc);
            assert_eq!(state.right.active_tab().unwrap().column_widths.name, 50.);
            assert!(!cx.has_active_drag());
        });

        // A new tab mounted under a pending press cannot inherit that press.
        let start = ui.debug_bounds("sftp-resize-left-Name").unwrap().center();
        ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        duplicate_active_left(&mut ui, &shell);
        ui.simulate_event(MouseMoveEvent {
            position: start + point(px(80.), px(0.)),
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.simulate_mouse_up(start + point(px(80.), px(0.)), MouseButton::Left, Modifiers::default());
        ui.read(|cx| {
            let pane = &shell.read(cx).sftp_state.left;
            assert_eq!(pane.tabs[0].column_widths.name, 60.);
            assert_eq!(pane.active_tab().unwrap().column_widths.name, 50.);
        });
    }
}

#[::core::prelude::v1::test]
fn list_and_tree_resize_from_press_without_sort_or_peer_changes() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let before = ui.debug_bounds("sftp-col-mod-left").unwrap().origin.x;
        let peer = ui.debug_bounds("sftp-col-mod-right").unwrap();
        let order = ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .sort_order
        });
        assert!(ui.debug_bounds("sftp-resize-left-Owner").is_none());
        resize(&mut ui, "sftp-resize-left-Name", 96.);
        assert!(ui.debug_bounds("sftp-col-mod-left").unwrap().origin.x > before);
        assert_eq!(ui.debug_bounds("sftp-col-mod-right").unwrap(), peer);
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.left.active_tab().unwrap().column_widths.name, 62.);
            assert_eq!(state.right.active_tab().unwrap().column_widths.name, 50.);
            assert_eq!(state.left.active_tab().unwrap().sort_order, order);
        });
        resize(&mut ui, "sftp-resize-left-Name", -240.);
        resize(&mut ui, "sftp-resize-left-Modified", 200.);
        resize(&mut ui, "sftp-resize-right-Size", 88.);
        resize(&mut ui, "sftp-resize-right-Type", -64.);
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.left.active_tab().unwrap().column_widths.name, 36.);
            assert_eq!(state.left.active_tab().unwrap().column_widths.modified, 42.);
            assert_eq!(state.right.active_tab().unwrap().column_widths.size, 16.);
            assert_eq!(
                state.right.active_tab().unwrap().column_widths.file_type,
                6.
            );
        });
        click(&mut ui, "sftp-col-name-left");
        ui.read(|cx| {
            assert_ne!(
                shell
                    .read(cx)
                    .sftp_state
                    .left
                    .active_tab()
                    .unwrap()
                    .sort_order,
                order
            )
        });
    }
}

#[::core::prelude::v1::test]
fn hiding_sorted_column_resets_affected_panes_without_losing_width() {
    use crate::chrome::sftp::state::{SftpSortField, SftpSortOrder};
    use crate::shell::ui_test_support::menu;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    resize(&mut ui, "sftp-resize-left-Modified", 48.);
    click(&mut ui, "sftp-col-mod-left");
    click(&mut ui, "sftp-col-mod-left");
    click(&mut ui, "sftp-col-size-right");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert_eq!(
            (tab.sort_field, tab.sort_order),
            (SftpSortField::Modified, SftpSortOrder::Desc)
        );
    });
    menu(&mut ui, "sftp-col-header-right");
    click(&mut ui, "sftp-col-vis-right-Modified");
    assert!(ui.debug_bounds("sftp-resize-left-Modified").is_none());
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert_eq!(
            (tab.sort_field, tab.sort_order),
            (SftpSortField::Name, SftpSortOrder::Asc)
        );
        assert_eq!(
            state.right.active_tab().unwrap().sort_field,
            SftpSortField::Size
        );
    });
    assert!(ui.debug_bounds("sftp-col-vis-right-Modified").is_none());
    menu(&mut ui, "sftp-col-header-right");
    click(&mut ui, "sftp-col-vis-right-Modified");
    assert!(ui.debug_bounds("sftp-resize-left-Modified").is_some());
    assert_eq!(
        ui.read(|cx| shell
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .column_widths
            .modified),
        30.
    );
    let (_new_app, fresh, mut other) = fixture(root.path(), false);
    assert_eq!(
        other.read(|cx| fresh
            .read(cx)
            .sftp_state
            .left
            .active_tab()
            .unwrap()
            .column_widths
            .modified),
        24.
    );
}

fn duplicate_active_left(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab_id = s.sftp_state.left.active_tab_id.clone();
            s.sftp_state.apply(SftpAction::DuplicateTab {
                side: Left,
                tab_id,
                current_path: true,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
}

#[::core::prelude::v1::test]
fn tab_column_widths_survive_switch_but_reset_on_cross_pane_remount() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let width =
        |ui: &mut VisualTestContext| ui.debug_bounds("sftp-col-name-left").unwrap().size.width;
    let original = width(&mut ui);
    resize(&mut ui, "sftp-resize-left-Name", 96.);
    let expanded = width(&mut ui);
    assert!(expanded > original);
    click(&mut ui, "sftp-col-size-left");
    duplicate_active_left(&mut ui, &shell);
    assert_eq!(width(&mut ui), original);
    resize(&mut ui, "sftp-resize-left-Name", -80.);
    let compact = width(&mut ui);
    assert!(compact < original);
    click(&mut ui, "sftp-tab-left-0");
    assert_eq!(width(&mut ui), expanded);
    click(&mut ui, "sftp-tab-left-1");
    assert_eq!(width(&mut ui), compact);
    let peer = ui.debug_bounds("sftp-col-name-right").unwrap().size.width;
    resize(&mut ui, "sftp-resize-right-Name", 56.);
    drag(&mut ui, "sftp-tab-left-0", "sftp-tabbar-right", None);
    assert_eq!(
        ui.debug_bounds("sftp-col-name-right").unwrap().size.width,
        peer
    );
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.right.tabs.len(), 2);
        assert_eq!(
            state.right.active_tab().unwrap().sort_field,
            crate::chrome::sftp::state::SftpSortField::Name
        );
    });
    click(&mut ui, "sftp-tab-right-0");
    assert!(ui.debug_bounds("sftp-col-name-right").unwrap().size.width > peer);
}

#[::core::prelude::v1::test]
fn new_selection_or_pane_focus_clears_inactive_tabs_but_switch_alone_keeps_them() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let count = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left).len())
        };
        click(&mut ui, "sftp-row-left-1");
        assert_eq!(count(&mut ui), 1);
        duplicate_active_left(&mut ui, &shell);
        click(&mut ui, "sftp-tab-left-0");
        assert_eq!(count(&mut ui), 1);
        click(&mut ui, "sftp-tab-left-1");
        click(&mut ui, "sftp-row-left-1");
        assert_eq!(count(&mut ui), 1);
        click(&mut ui, "sftp-tab-left-0");
        assert_eq!(count(&mut ui), 0);
        click(&mut ui, "sftp-col-name-right");
        click(&mut ui, "sftp-tab-left-1");
        assert_eq!(count(&mut ui), 0);
    }
}

#[::core::prelude::v1::test]
fn stale_refresh_cannot_restore_dismissed_selection_and_sidebar_is_isolated() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    let sidebar = SftpPaneSide::Sidebar;
    let mut tab = state.left.active_tab().unwrap().clone();
    tab.id = "independent-sidebar".into();
    state.sidebar.active_tab_id = tab.id.clone();
    state.sidebar.tabs.push(tab);
    state.apply(SftpAction::SelectAllVisible(Left));
    let left_count = state.selected_paths(Left).len();
    assert!(left_count > 0);
    state.apply(SftpAction::SelectAllVisible(sidebar));
    assert_eq!(state.selected_paths(Left).len(), left_count);
    state.apply(SftpAction::RefreshPane(Left));
    state.apply(SftpAction::SelectAllVisible(Right));
    state.left.active_tab_mut().unwrap().restore_directory();
    assert!(state.selected_paths(Left).is_empty());
    assert!(!state.selected_paths(Right).is_empty());
    assert_eq!(state.selected_paths(sidebar).len(), left_count);
}

#[::core::prelude::v1::test]
fn column_menu_keyboard_anchors_to_header_skips_name_and_restores_focus() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let initial = ui.read(|cx| shell.read(cx).sftp_state.directories_first);
        click(&mut ui, "sftp-col-name-right");
        let header = ui.debug_bounds("sftp-col-header-right").unwrap();
        let open = |ui: &mut VisualTestContext, shortcut| {
            ui.simulate_keystrokes(shortcut);
            wait(ui, "keyboard column menu", |ui| {
                ui.debug_bounds("sftp-col-vis-right-Modified").is_some()
            });
            ui.read(|cx| {
                let pos = shell.read(cx).sftp_state.file_menu_position;
                assert!((pos.x - header.origin.x - px(16.)).abs() < px(1.1));
                assert!((pos.y - header.center().y).abs() < px(1.1));
            });
        };
        open(&mut ui, "shift-f10");
        ui.simulate_keystrokes("down home enter");
        wait(&mut ui, "modified column hidden", |ui| {
            ui.debug_bounds("sftp-col-mod-left").is_none()
                && ui.debug_bounds("sftp-col-vis-right-Modified").is_none()
        });
        open(&mut ui, "contextmenu");
        ui.simulate_keystrokes("end space");
        wait(&mut ui, "directories first changed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.directories_first != initial)
        });
        open(&mut ui, "menu");
        ui.simulate_keystrokes("escape");
        wait(&mut ui, "column menu dismissed", |ui| {
            ui.debug_bounds("sftp-col-vis-right-Modified").is_none()
        });
        assert!(ui.debug_bounds("sftp-col-name-right").is_some());
        assert!(ui.debug_bounds("sftp-col-mod-right").is_none());
    }
}

#[::core::prelude::v1::test]
fn list_kind_and_owner_sort_both_directions_and_hidden_key_resets() {
    use crate::chrome::sftp::state::{SftpSortField, SftpSortOrder};
    use crate::shell::ui_test_support::menu;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let sort = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            (tab.sort_field, tab.sort_order)
        })
    };
    for (header, toggle, key) in [
        ("sftp-col-kind-left", "sftp-col-vis-right-Type", SftpSortField::Kind),
        ("sftp-col-owner-left", "sftp-col-vis-right-Owner", SftpSortField::Owner),
    ] {
        click(&mut ui, header);
        assert_eq!(sort(&mut ui), (key, SftpSortOrder::Asc));
        click(&mut ui, header);
        assert_eq!(sort(&mut ui), (key, SftpSortOrder::Desc));
        menu(&mut ui, "sftp-col-header-right");
        click(&mut ui, toggle);
        assert!(ui.debug_bounds(header).is_none());
        assert_eq!(sort(&mut ui), (SftpSortField::Name, SftpSortOrder::Asc));
    }
}

#[::core::prelude::v1::test]
fn visible_header_tracks_share_the_available_width_without_resize_gutters() {
    use crate::shell::ui_test_support::menu;
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, _shell, mut ui) = fixture(root.path(), tree);
        for toggle in [
            "sftp-col-vis-right-Modified",
            "sftp-col-vis-right-Size",
            "sftp-col-vis-right-Type",
        ] {
            menu(&mut ui, "sftp-col-header-right");
            click(&mut ui, toggle);
        }
        let width = |ui: &mut VisualTestContext, id| {
            ui.debug_bounds(id).unwrap().size.width.as_f32()
        };
        let available = width(&mut ui, "sftp-col-header-left") - 32.;
        // Default weights are 50fr and 10fr. Owner has a 56px minimum.
        let owner = (available / 6.).max(56.);
        assert!((width(&mut ui, "sftp-col-owner-left") - owner).abs() < 1.1);
        assert!((width(&mut ui, "sftp-col-name-left") - (available - owner)).abs() < 1.1);
        menu(&mut ui, "sftp-col-header-right");
        click(&mut ui, "sftp-col-vis-right-Owner");
        assert!((width(&mut ui, "sftp-col-name-left") - available).abs() < 1.1);
        assert!(ui.debug_bounds("sftp-col-owner-left").is_none());
    }
}
