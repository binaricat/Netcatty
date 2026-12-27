use super::*;

#[::core::prelude::v1::test]
fn repeated_right_click_reanchors_the_same_row_or_background_without_selecting_it() {
    for target in ["sftp-row-left-2", "sftp-file-list-left"] {
        let (_root, _app, shell, mut ui) = setup(false);
        click(&mut ui, "sftp-row-left-1");
        let center = ui.debug_bounds(target).unwrap().center();
        // Move left so the second event lands on the original target outside the popup.
        for position in [center, point(center.x - px(80.), center.y)] {
            ui.simulate_event(MouseMoveEvent {
                position,
                ..Default::default()
            });
            ui.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Right,
                click_count: 1,
                ..Default::default()
            });
            ui.simulate_event(MouseUpEvent {
                position,
                button: MouseButton::Right,
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("sftp-ctx-refresh-left").is_some());
            assert_eq!(
                ui.debug_bounds("sftp-ctx-open-left").is_some(),
                target == "sftp-row-left-2"
            );
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                assert_eq!(state.file_menu_position, position);
                assert!(state.file_menu_focus.is_some());
                let selected = &state.left.active_tab().unwrap().selected_names;
                assert_eq!(selected.len(), 1);
                assert!(selected.contains("a.txt"));
            });
        }
        // Exercise delivery without the outside-click handler dismissing the first menu.
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let menu = s.sftp_state.active_popover.clone().unwrap();
                let open = SftpAction::TogglePopover(menu.clone());
                s.prepare_sftp_file_menu(&open, w, cx);
                s.sftp_state.apply(open);
                assert_eq!(s.sftp_state.active_popover.as_ref(), Some(&menu));
                assert!(s.sftp_state.file_menu_focus.is_some());
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes("escape");
        assert!(ui.debug_bounds("sftp-ctx-refresh-left").is_none());
    }
}

#[::core::prelude::v1::test]
fn list_entries_and_background_match_electron_action_groups() {
    for local in [false, true] {
        for target in ["sftp-row-left-0", "sftp-row-left-1", "sftp-file-list-left"] {
            let (_root, _app, shell, mut ui) = setup(false);
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.sftp_state.left.active_tab_mut().unwrap().is_local = local;
                    cx.notify();
                });
                w.render_frame(cx);
            });
            mouse(&mut ui, target, MouseButton::Right, false);
            let row = target != "sftp-file-list-left";
            let folder = target == "sftp-row-left-0";
            let file = row && !folder;
            let mut last = None;
            for (id, shown, group) in [
                ("sftp-ctx-open-left", row, 0),
                ("sftp-ctx-navigate-left", folder, 0),
                ("sftp-ctx-external-editor-left", row && !local, 0),
                ("sftp-ctx-open-default-left", file, 0),
                ("sftp-ctx-open-with-left", file, 0),
                ("sftp-ctx-edit-left", file, 0),
                ("sftp-download-left", row && (!local || file), 0),
                ("sftp-ctx-extract-left", false, 0),
                ("sftp-ctx-archive-left", row && !local, 0),
                ("sftp-ctx-tx-left", row, 1),
                ("sftp-ctx-duplicate-left", row, 1),
                ("sftp-ctx-copy-path-left", row, 1),
                ("sftp-ctx-move-parent-left", row, 2),
                ("sftp-ctx-move-left", false, 2),
                ("sftp-ctx-rename-left", row, 2),
                ("sftp-ctx-chmod-left", row && !local, 2),
                ("sftp-ctx-delete-left", row, 2),
                ("sftp-ctx-refresh-left", true, 3),
                ("sftp-ctx-new-folder-left", true, 3),
                ("sftp-ctx-new-file-left", true, 3),
                ("sftp-upload-files-left", !local, 3),
                ("sftp-upload-folder-left", !local, 3),
            ] {
                let bounds = ui.debug_bounds(id);
                assert_eq!(bounds.is_some(), shown, "{id} on {target}, local={local}");
                let Some(bounds) = bounds else { continue };
                assert_eq!(bounds.size.height, px(32.), "{id}");
                if let Some((bottom, previous)) = last {
                    let gap = if previous != group { 9. } else { 0. };
                    assert_eq!(bounds.origin.y - bottom, px(gap), "gap before {id}");
                }
                last = Some((bounds.bottom(), group));
            }
        }
    }
}
