use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn sftp_stack_follows_surface_width_and_preserves_wide_split_and_zoom() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state
                .apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
            s.sftp_state.apply(SftpAction::SetSplitRatio(0.375));
            cx.notify();
        })
    });
    for width in [1280., 1023., 800., 1024., 960., 1280.] {
        ui.simulate_resize(gpui_kit::size(px(width), px(800.)));
        for _ in 0..3 {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        }
        let left = ui.debug_bounds("sftp-toolbar-actions-row-left").unwrap();
        let right = ui.debug_bounds("sftp-toolbar-actions-row-right").unwrap();
        if width < 1024. {
            assert_eq!(left.left(), right.left(), "{width}");
            assert!(right.top() > left.top() + px(300.));
            assert_eq!(left.size.width, right.size.width);
            assert!(left.size.width > px(width - 80.));
        } else {
            assert_eq!(left.top(), right.top());
            assert!((right.left() - left.left() - px(width * 0.375)).abs() <= px(1.));
        }
        if width == 800. {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_sftp_action(SftpAction::ToggleMagnify(SftpPaneSide::Right), cx)
                });
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("sftp-toolbar-actions-row-right").unwrap(), right);
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(75));
            ui.update(|w, cx| w.render_frame(cx));
            let midway = ui.debug_bounds("sftp-magnified-pane-overlay").unwrap();
            assert!(midway.top() < right.top() - px(60.) && midway.size.width > px(776.));
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(75));
            ui.update(|w, cx| w.render_frame(cx));
            let zoom = ui.debug_bounds("sftp-magnified-pane-overlay").unwrap();
            assert_eq!(zoom.size.width, px(776.));
            assert!(zoom.size.height > px(700.));
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_sftp_action(SftpAction::RestoreMagnify, cx)
                });
                w.render_frame(cx);
            });
            assert_eq!(ui.debug_bounds("sftp-magnified-pane-overlay").unwrap(), zoom);
            ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(150));
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("sftp-magnified-pane-overlay").is_none());
            assert_eq!(
                ui.debug_bounds("sftp-toolbar-actions-row-right").unwrap(),
                right
            );
        }
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn sftp_keyboard_focus_tracks_both_panes_and_skips_covered_controls() {
    use SftpPaneSide::{Left, Right};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::OpenLocalTab(Right));
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    let [left, right] = ui.update(|w, cx| {
        w.render_frame(cx);
        [Left, Right].map(|side| {
            shell.read(cx).sftp_state.pane(side).active_tab().unwrap()
                .tab_focus.get().unwrap().clone()
        })
    });
    for (side, target, other) in [(Left, &left, &right), (Right, &right, &left)] {
        ui.update(|w, cx| { target.focus(w, cx); w.render_frame(cx); });
        ui.run_until_parked();
        ui.update(|w, cx| {
            assert_eq!(shell.read(cx).sftp_state.focused_side, side);
            shell.update(cx, |s, cx| s.handle_sftp_action(SftpAction::ToggleMagnify(side), cx));
            w.render_frame(cx);
        });
        for backward in [false, true] {
            ui.update(|w, cx| { target.focus(w, cx); w.render_frame(cx); });
            let mut returned = false;
            for _ in 0..100 {
                returned = ui.update(|w, cx| {
                    if backward { w.focus_prev(cx) } else { w.focus_next(cx) }
                    assert!(!other.is_focused(w));
                    target.is_focused(w)
                });
                if returned { break; }
            }
            assert!(returned, "focus traversal must cycle back to the visible tab");
        }
        ui.update(|w, cx| {
            assert_eq!(shell.read(cx).sftp_state.magnified_side, Some(side));
            shell.update(cx, |s, cx| s.handle_sftp_action(SftpAction::RestoreMagnify, cx));
            w.render_frame(cx);
        });
    }
}

#[::core::prelude::v1::test]
fn sftp_zoom_reverses_from_current_bounds_and_does_not_replay_after_tab_switch() {
    use SftpPaneSide::Left;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.simulate_resize(gpui_kit::size(px(1280.), px(820.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::SetSplitRatio(0.375));
            cx.notify();
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let original = ui.debug_bounds("sftp-toolbar-actions-row-left").unwrap();
    let toggle = |ui: &mut gpui_kit::VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.handle_sftp_action(SftpAction::ToggleMagnify(Left), cx));
            w.render_frame(cx);
        });
    };
    toggle(&mut ui);
    ui.cx.background_executor.advance_clock(Duration::from_millis(40));
    ui.update(|w, cx| w.render_frame(cx));
    let midway = ui.debug_bounds("sftp-magnified-pane-overlay").unwrap();
    assert!(midway.size.width > original.size.width && midway.size.width < px(1256.));
    toggle(&mut ui);
    assert_eq!(ui.debug_bounds("sftp-magnified-pane-overlay").unwrap(), midway);
    ui.cx.background_executor.advance_clock(Duration::from_millis(150));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("sftp-toolbar-actions-row-left").unwrap(), original);
    toggle(&mut ui);
    for tab in [VAULT_TAB_ID, SFTP_TAB_ID] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.set_active_tab_id(tab.into());
                cx.notify();
            });
            w.render_frame(cx);
        });
    }
    let zoom = ui.debug_bounds("sftp-magnified-pane-overlay").unwrap();
    assert_eq!(zoom.size.width, px(1256.));
}
