use super::*;
use crate::shell::ui_test_support::drag_points;

fn move_to(ui: &mut VisualTestContext, from: &'static str, to: &'static str, after: bool) {
    let start = ui.debug_bounds(from).unwrap().center();
    let target = ui.debug_bounds(to).unwrap();
    let end = point(
        if after {
            target.right() - px(7.)
        } else {
            target.left() + px(7.)
        },
        target.center().y,
    );
    drag_points(ui, start, end);
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn reorder_tabs_by_both_halves_then_append_across_panes() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let (a, b, c, other) = ui.update(|w, cx| {
        let ids = shell.update(cx, |s, cx| {
            let state = &mut s.sftp_state;
            let a = state.left.active_tab_id.clone();
            for _ in 0..2 {
                state.apply(SftpAction::DuplicateTab {
                    side: Left,
                    tab_id: a.clone(),
                    current_path: true,
                });
            }
            let b = state.left.tabs[1].id.clone();
            let c = state.left.tabs[2].id.clone();
            state.left.tabs[1].filter_query = "report".into();
            state.left.tabs[1]
                .selected_names
                .insert("report.txt".into());
            cx.notify();
            (a, b, c, state.right.active_tab_id.clone())
        });
        w.render_frame(cx);
        ids
    });
    let check =
        |ui: &mut VisualTestContext, left: &[&String], right: &[&String], l: &str, r: &str| {
            ui.read(|cx| {
                let st = &shell.read(cx).sftp_state;
                assert_eq!(st.left.tabs.iter().map(|t| &t.id).collect::<Vec<_>>(), left);
                assert_eq!(
                    st.right.tabs.iter().map(|t| &t.id).collect::<Vec<_>>(),
                    right
                );
                assert_eq!(st.left.active_tab_id, l);
                assert_eq!(st.right.active_tab_id, r);
                let tab = st
                    .left
                    .tabs
                    .iter()
                    .chain(&st.right.tabs)
                    .find(|t| t.id == b)
                    .unwrap();
                assert!(tab.selected_names.contains("report.txt"));
                assert_eq!(tab.filter_query, "report");
            });
        };
    move_to(&mut ui, "sftp-tab-left-0", "sftp-tab-left-2", true);
    check(&mut ui, &[&b, &c, &a], &[&other], &c, &other);
    move_to(&mut ui, "sftp-tab-left-2", "sftp-tab-left-0", false);
    check(&mut ui, &[&a, &b, &c], &[&other], &c, &other);
    move_to(&mut ui, "sftp-tab-left-1", "sftp-tab-right-0", false);
    check(&mut ui, &[&a, &c], &[&other, &b], &c, &b);
    drag(&mut ui, "sftp-tab-left-1", "sftp-tabbar-right", None);
    check(&mut ui, &[&a], &[&other, &b, &c], &a, &c);
    move_to(&mut ui, "sftp-tab-right-2", "sftp-tab-left-0", true);
    check(&mut ui, &[&a, &c], &[&other, &b], &c, &other);
}

#[::core::prelude::v1::test]
fn final_tab_moves_without_closing_pending_navigation_or_tree_listing() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), true);
    let sub = dir
        .path()
        .join("source/folder")
        .to_str()
        .unwrap()
        .to_owned();
    fs::write(dir.path().join("source/folder/late.txt"), "late").unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let id = s.sftp_state.left.active_tab_id.clone();
            s.handle_sftp_action(
                SftpAction::ToggleTreeDir {
                    side: Left,
                    dir_path: sub.clone(),
                },
                cx,
            );
            assert!(s
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .loading_tree_paths
                .contains(&sub));
            s.handle_sftp_action(
                SftpAction::MoveTabToOtherSide {
                    side: Left,
                    tab_id: id.clone(),
                },
                cx,
            );
            assert!(s.sftp_state.left.tabs.is_empty());
            assert_eq!(s.sftp_state.right.active_tab_id, id);
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "tree resolved after move", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.left.tabs.is_empty()
                && state
                    .right
                    .active_tab()
                    .unwrap()
                    .loading_tree_paths
                    .is_empty()
                && state
                    .raw_entries(LOCAL_FS_KEY, &sub)
                    .iter()
                    .any(|e| e.name == "late.txt")
        })
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let id = s.sftp_state.right.active_tab_id.clone();
            s.handle_sftp_action(
                SftpAction::NavigateTo {
                    side: Right,
                    path: sub.clone(),
                },
                cx,
            );
            assert!(s.sftp_state.right.active_tab().unwrap().loading);
            s.handle_sftp_action(
                SftpAction::MoveTabToOtherSide {
                    side: Right,
                    tab_id: id,
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "listing resolved after move", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state
                .left
                .active_tab()
                .is_some_and(|t| !t.loading && t.current_path == sub && t.error.is_none())
        })
    });
}

#[::core::prelude::v1::test]
fn tab_drag_escape_and_drop_on_files_never_start_transfers() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let start = ui.debug_bounds("sftp-tab-left-0").unwrap().center();
    let end = ui.debug_bounds("sftp-tab-right-0").unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        click_count: 1,
        button: MouseButton::Left,
        ..Default::default()
    });
    for position in [start + point(px(8.), px(1.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    assert!(ui.read(|cx| cx.has_active_drag()));
    ui.simulate_keystrokes("escape");
    assert!(!ui.read(|cx| cx.has_active_drag()));
    ui.simulate_event(MouseUpEvent {
        position: end,
        button: MouseButton::Left,
        click_count: 1,
        ..Default::default()
    });
    ui.run_until_parked();
    drag(&mut ui, "sftp-tab-left-0", "sftp-row-right-0", None);
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.left.tabs.len(), 1);
        assert_eq!(state.right.tabs.len(), 1);
        assert!(state.transfers.is_empty());
    });
    assert!(fs::read_dir(dir.path().join("target/folder"))
        .unwrap()
        .next()
        .is_none());
}

#[::core::prelude::v1::test]
fn drag_during_authentication_routes_input_to_the_moved_tab_only() {
    use crate::chrome::sftp::state::{ConnectionStatus, SftpModalState};
    use crate::runtime::sftp_runtime::SftpRuntimeEvent;
    use netcatty_transport::AuthPrompt;
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let connection = uuid::Uuid::new_v4();
    let cancel = tokio_util::sync::CancellationToken::new();
    let (id, sibling) = ui.update(|w, cx| {
        let ids = shell.update(cx, |s, cx| {
            let sibling = s.sftp_state.right.active_tab_id.clone();
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.is_local = false;
            tab.host_id = Some("fixture".into());
            tab.fs_key = "host:fixture".into();
            tab.connection_status = ConnectionStatus::Connecting;
            tab.connect_request = Some(connection);
            tab.connect_cancel = Some(cancel.clone());
            cx.notify();
            (tab.id.clone(), sibling)
        });
        w.render_frame(cx);
        ids
    });
    move_to(&mut ui, "sftp-tab-left-0", "sftp-tab-right-0", false);
    let send = |ui: &mut VisualTestContext| {
        let (respond, receive) = async_channel::bounded(1);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                LiveSftpController::apply_runtime_event(
                    &mut s.sftp_state,
                    SftpRuntimeEvent::Credentials {
                        connection: Some(connection),
                        side: Left,
                        host_id: "fixture".into(),
                        prompt: AuthPrompt::KeyboardInteractive {
                            allow_login_password: false,
                            totp_suggestion: None,
                            name: "Synthetic".into(),
                            instructions: String::new(),
                            prompts: vec![("Input".into(), true)],
                            respond,
                        },
                    },
                );
                cx.notify();
            });
            w.render_frame(cx);
        });
        receive
    };
    let reply = send(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::CloseTab {
                    side: Right,
                    tab_id: sibling,
                },
                cx,
            );
            assert!(matches!(
                s.sftp_state.visible_modal(),
                Some(SftpModalState::Credentials { side: Right, .. })
            ));
        });
        w.render_frame(cx);
    });
    assert!(!cancel.is_cancelled());
    ui.simulate_input("synthetic");
    click(&mut ui, "sftp-auth-submit");
    assert_eq!(reply.try_recv().unwrap().unwrap(), ["synthetic"]);
    let next = send(&mut ui);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::DisconnectTab {
                    side: Right,
                    tab_id: id,
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    assert!(cancel.is_cancelled());
    assert!(next.try_recv().unwrap().is_none());
    assert!(ui.debug_bounds("sftp-auth-submit").is_none());
    assert!(send(&mut ui).try_recv().unwrap().is_none());
    assert!(ui.debug_bounds("sftp-auth-submit").is_none());
}

#[::core::prelude::v1::test]
fn tab_drag_feedback_tracks_midpoint_and_clears_outside_the_strip() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let state = &mut s.sftp_state;
            state.apply(SftpAction::DuplicateTab {
                side: Left,
                tab_id: state.left.active_tab_id.clone(),
                current_path: true,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    let start = ui.debug_bounds("sftp-tab-left-0").unwrap().center();
    let target = ui.debug_bounds("sftp-tab-left-1").unwrap();
    let peer = ui.debug_bounds("sftp-tab-right-0").unwrap();
    ui.simulate_event(MouseMoveEvent {
        position: start,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position: start,
        click_count: 1,
        button: MouseButton::Left,
        ..Default::default()
    });
    for (position, after) in [
        (start + point(px(8.), px(1.)), None),
        (target.center() - point(px(3.), px(0.)), Some(false)),
        (target.center(), Some(true)),
        (peer.center(), None),
    ] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
        let line = ui.debug_bounds("sftp-tab-drop-line");
        if let Some(after) = after {
            let line = line.expect("same-side reorder indicator");
            assert_eq!(line.size.width, px(2.));
            assert_eq!(line.center().x >= target.center().x, after);
        } else {
            assert!(line.is_none());
        }
        ui.read(|cx| {
            let pane = &shell.read(cx).sftp_state.left;
            assert_eq!(
                pane.strip.dragging.borrow().upgrade().as_deref(),
                Some(&pane.tabs[0].id)
            );
        });
    }
    ui.simulate_keystrokes("escape");
    ui.update(|w, cx| w.render_frame(cx));
    ui.read(|cx| {
        assert!(shell
            .read(cx)
            .sftp_state
            .left
            .strip
            .dragging
            .borrow()
            .upgrade()
            .is_none());
    });
}

#[::core::prelude::v1::test]
fn middle_release_over_another_tab_never_closes_it_and_final_close_stays_empty() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let left = "sftp-tab-left-0";
    let right = "sftp-tab-right-0";
    let middle = |ui: &mut VisualTestContext, from: &'static str, to: &'static str| {
        let start = ui.debug_bounds(from).unwrap().center();
        let end = ui.debug_bounds(to).unwrap().center();
        ui.simulate_event(MouseMoveEvent {
            position: start,
            ..Default::default()
        });
        ui.simulate_mouse_down(start, MouseButton::Middle, Default::default());
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds(from).is_some());
        ui.simulate_event(MouseMoveEvent {
            position: end,
            pressed_button: Some(MouseButton::Middle),
            ..Default::default()
        });
        ui.simulate_mouse_up(end, MouseButton::Middle, Default::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    for (from, to) in [(left, right), (right, left)] {
        middle(&mut ui, from, to);
        assert!(ui.debug_bounds(from).is_some() && ui.debug_bounds(to).is_some());
        ui.read(|cx| assert!(!cx.has_active_drag()));
    }
    middle(&mut ui, left, left);
    assert!(ui.debug_bounds("sftp-pane-empty-left").is_some());
    assert!(ui.debug_bounds(right).is_some());
    middle(&mut ui, right, right);
    for _ in 0..2 {
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sftp-tabbar-left").is_none());
        assert!(ui.debug_bounds("sftp-tabbar-right").is_none());
        assert!(ui.debug_bounds("sftp-pane-empty-left").is_some());
        assert!(ui.debug_bounds("sftp-pane-empty-right").is_some());
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            for pane in [&state.left, &state.right] {
                assert!(pane.tabs.is_empty());
                assert!(pane.active_tab_id.is_empty());
            }
        });
    }
}
