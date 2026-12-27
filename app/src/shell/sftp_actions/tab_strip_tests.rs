use super::*;

fn add_copies(ui: &mut VisualTestContext, shell: &Entity<NetcattyShell>, count: usize) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for _ in 0..count {
                s.sftp_state.apply(SftpAction::DuplicateTab {
                    side: Left,
                    tab_id: s.sftp_state.left.active_tab_id.clone(),
                    current_path: true,
                });
            }
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn active_tab_scrolls_into_view_without_moving_peer_or_add_button() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let plus = ui.debug_bounds("sftp-add-tab-left").unwrap();
    let peer = ui.debug_bounds("sftp-tab-right-0").unwrap();
    add_copies(&mut ui, &shell, 9);
    let last = ui.debug_bounds("sftp-tab-left-9").unwrap();
    assert!(last.right() <= plus.left(), "{last:?}, {plus:?}");
    assert_eq!(ui.debug_bounds("sftp-add-tab-left").unwrap(), plus);
    assert_eq!(ui.debug_bounds("sftp-tab-right-0").unwrap(), peer);
    assert!(ui.debug_bounds("sftp-tab-left-0").unwrap().left() < px(0.));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.apply(SftpAction::SelectTab {
                side: Left,
                tab_id: s.sftp_state.left.tabs[0].id.clone(),
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "first visible", |ui| {
        ui.debug_bounds("sftp-tab-left-0").unwrap().left() >= px(0.)
    });
}

#[::core::prelude::v1::test]
fn keyboard_close_targets_background_tab_then_add_opens_empty_picker() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    add_copies(&mut ui, &shell, 1);
    click(&mut ui, "sftp-tab-left-1");
    let second = ui.read(|cx| shell.read(cx).sftp_state.left.active_tab_id.clone());
    ui.simulate_keystrokes("shift-tab shift-f10");
    assert!(ui.debug_bounds("sftp-tab-menu-default-left").is_none());
    ui.update(|w, cx| w.press("enter", cx));
    ui.read(|cx| {
        let pane = &shell.read(cx).sftp_state.left;
        assert_eq!(pane.tabs.len(), 1);
        assert_eq!(pane.active_tab_id, second);
    });
    click(&mut ui, "sftp-tab-left-0");
    ui.simulate_keystrokes("tab tab");
    ui.update(|w, cx| w.press("space", cx));
    ui.read(|cx| {
        let pane = &shell.read(cx).sftp_state.left;
        assert_eq!(pane.tabs.len(), 2);
        assert!(pane.active_tab().unwrap().is_disconnected_placeholder());
        assert_ne!(pane.active_tab_id, second);
    });
}

#[::core::prelude::v1::test]
fn keyboard_reveals_offscreen_tab_before_selection_and_manual_scroll_stays_put() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    add_copies(&mut ui, &shell, 9);
    let last = ui.read(|cx| shell.read(cx).sftp_state.left.active_tab_id.clone());
    click(&mut ui, "sftp-tab-left-9");
    // Move past close buttons and tabs to an inactive, clipped tab.
    ui.simulate_keystrokes("shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab");
    wait(&mut ui, "keyboard focus reveals fifth tab", |ui| {
        ui.debug_bounds("sftp-tab-left-4")
            .is_some_and(|b| b.left() >= px(0.))
    });
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.left.active_tab_id, last));
    ui.simulate_keystrokes("space");
    ui.read(|cx| {
        let pane = &shell.read(cx).sftp_state.left;
        assert_eq!(pane.active_tab_id, pane.tabs[4].id);
    });
    let strip = ui.read(|cx| shell.read(cx).sftp_state.left.strip.handle.clone());
    strip.set_offset(point(px(-90.), px(0.)));
    ui.update(|w, cx| w.render_frame(cx));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(strip.offset().x, px(-90.));
}
