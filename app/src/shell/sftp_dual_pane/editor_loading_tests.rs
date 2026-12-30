use super::*;
use gpui_kit::test::TestWindowExt;
use SftpPaneSide::{Left, Right};

#[::core::prelude::v1::test]
fn sftp_editor_loading_only_covers_the_source_body_until_read_completes() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = super::super::ui_test_support::offline_window(root.path());
    ui.simulate_resize(size(px(1280.), px(820.)));
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.set_active_tab_id(SFTP_TAB_ID.into());
            s.sftp_state.apply(SftpAction::OpenLocalTab(Right));
            cx.notify();
        })
    });
    for (side, body, overlay, other, bar) in [
        (
            Left,
            "sftp-pane-body-left",
            "sftp-editor-loading-left",
            "sftp-editor-loading-right",
            "sftp-tabbar-left",
        ),
        (
            Right,
            "sftp-pane-body-right",
            "sftp-editor-loading-right",
            "sftp-editor-loading-left",
            "sftp-tabbar-right",
        ),
    ] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let id = s.sftp_state.pane(side).active_tab().unwrap().id.clone();
                s.editor_state
                    .begin_open_modal_loading("local", id, "local", "local", "a", "/a", Some(10))
                    .unwrap();
                s.sftp_state.apply(SftpAction::FocusPane(if side == Left {
                    Right
                } else {
                    Left
                }));
                cx.notify();
            });
            w.render_frame(cx);
        });
        for zoom in [false, true] {
            ui.update(|w, cx| {
                if zoom {
                    shell.update(cx, |s, cx| {
                        s.handle_sftp_action(SftpAction::ToggleMagnify(side), cx);
                    });
                }
                w.render_frame(cx);
            });
            let bounds = ui.debug_bounds(overlay).unwrap();
            assert_eq!(bounds, ui.debug_bounds(body).unwrap());
            assert_eq!(bounds.top(), ui.debug_bounds(bar).unwrap().bottom());
            assert!(ui.debug_bounds(other).is_none());
            assert!(ui.debug_bounds("editor-btn-modal-close").is_none());
            let spinner = ui.debug_bounds("sftp-editor-loading-spinner").unwrap();
            let label = ui.debug_bounds("sftp-editor-loading-label").unwrap();
            assert_eq!(spinner.size, size(px(24.), px(24.)));
            assert_eq!(spinner.center().x, bounds.center().x);
            assert_eq!(label.top(), spinner.bottom() + px(8.));
        }
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::RestoreMagnify);
                if side == Left {
                    s.editor_state.finish_open_modal_error("denied".into());
                } else {
                    s.editor_state.finish_open_modal_loaded("loaded".into());
                }
                s.flush_editor_actions(cx);
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds(overlay).is_none());
        assert_eq!(
            ui.debug_bounds("editor-btn-modal-close").is_some(),
            side == Right
        );
    }
}

#[::core::prelude::v1::test]
fn sftp_adding_a_tab_on_the_other_side_moves_zoom_and_clears_old_selection() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    state.apply(SftpAction::SelectAllVisible(Left));
    assert!(!state.selected_paths(Left).is_empty());
    state.apply(SftpAction::ToggleMagnify(Left));
    state.apply(SftpAction::OpenLocalTab(Right));
    assert_eq!(state.focused_side, Right);
    assert_eq!(state.magnified_side, Some(Right));
    assert!(state.selected_paths(Left).is_empty());
    state.apply(SftpAction::OpenLocalTab(SftpPaneSide::Sidebar));
    assert_eq!(state.magnified_side, Some(Right));
}
