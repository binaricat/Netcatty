use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn sftp_breadcrumb_and_footer_keep_current_path_visible_across_resize() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state
                .apply(SftpAction::OpenLocalTab(SftpPaneSide::Right));
            s.sftp_state.left.active_tab_mut().unwrap().is_local = false;
            s.sftp_state.right.active_tab_mut().unwrap().is_local = false;
        })
    });
    let long = format!("/a/b/{0}/{0}/{0}", "directory".repeat(8));
    let mixed = format!("/a/b/{0}/home/{0}", "directory".repeat(8));
    let wide_four = format!("/a/{0}/{0}/{0}", "directory".repeat(8));
    let mut pinned = None;
    for (width, path) in [
        (1440., "/a/b/c/d"),
        (1440., "/a/b/c/d/e"),
        (1440., long.as_str()),
        (944., mixed.as_str()),
        (800., long.as_str()),
        (800., "/a/b/c/d/e"),
        (1440., mixed.as_str()),
        (1600., long.as_str()),
        (1600., wide_four.as_str()),
        (1440., wide_four.as_str()),
        (800., wide_four.as_str()),
    ] {
        ui.simulate_resize(gpui_kit::size(px(width), px(720.)));
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                // Keep a 400px pane in the wide layout as well as the
                // full-width breadcrumb rows in the stacked layout.
                s.sftp_state.split_ratio = if width == 1600. { 0.25 } else { 0.5 };
                s.sftp_state.left.active_tab_mut().unwrap().current_path = path.into();
                s.sftp_state.right.active_tab_mut().unwrap().current_path = path.into();
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        let bar = ui.debug_bounds("sftp-breadcrumb-left").unwrap();
        let home = ui.debug_bounds("sftp-bc-home-left").unwrap();
        let slash = ui.debug_bounds("sftp-bc-root-left").unwrap();
        let first = ui.debug_bounds("sftp-bc-left-0").unwrap();
        let four = path == "/a/b/c/d" || path == wide_four;
        let last = ui
            .debug_bounds(if four {
                "sftp-bc-left-3"
            } else {
                "sftp-bc-left-4"
            })
            .unwrap();
        assert_eq!(bar.size.height, px(20.));
        assert_eq!(home.size.width, px(20.));
        assert_eq!(slash.size.height, px(18.));
        assert_eq!(first.size.height, px(20.));
        assert_eq!(slash.left() - home.right(), px(4.));
        assert_eq!(
            *pinned.get_or_insert(first.left() - bar.left()),
            first.left() - bar.left()
        );
        assert_eq!(ui.debug_bounds("sftp-bc-left-1").is_some(), four);
        assert_eq!(ui.debug_bounds("sftp-bc-more-left").is_none(), four);
        if path == long || path == mixed || path == wide_four {
            assert_eq!(last.size.width, px(160.));
            let sides = if four {
                [
                    (
                        "sftp-bc-tail-left",
                        "sftp-bc-left-1",
                        "sftp-bc-left-2",
                        "sftp-bc-left-3",
                    ),
                    (
                        "sftp-bc-tail-right",
                        "sftp-bc-right-1",
                        "sftp-bc-right-2",
                        "sftp-bc-right-3",
                    ),
                ]
            } else {
                [
                    (
                        "sftp-bc-tail-left",
                        "sftp-bc-left-2",
                        "sftp-bc-left-3",
                        "sftp-bc-left-4",
                    ),
                    (
                        "sftp-bc-tail-right",
                        "sftp-bc-right-2",
                        "sftp-bc-right-3",
                        "sftp-bc-right-4",
                    ),
                ]
            };
            for (tail, ancestor, parent, leaf) in sides {
                let tail = ui.debug_bounds(tail).unwrap();
                let leaf = ui.debug_bounds(leaf).unwrap();
                let ancestor = ui.debug_bounds(ancestor).unwrap();
                let parent = ui.debug_bounds(parent).unwrap();
                // 4 px gap on each side of the 12 px chevron. The
                // viewport clips this track without reflowing its chips.
                assert_eq!(parent.left() - ancestor.right(), px(20.));
                assert_eq!(leaf.left() - parent.right(), px(20.));
                let track_width = leaf.right() - ancestor.left();
                let expected = tail.left() + tail.size.width.min(track_width);
                assert!((leaf.right() - expected).abs() <= px(1.));
                assert!(leaf.left() >= tail.left());
            }
        } else {
            assert!(last.right() < bar.right() - px(20.));
        }
    }
}
