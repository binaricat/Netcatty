use super::*;
use crate::chrome::sftp::state::{SftpListDensity, SftpViewMode};
use crate::shell::ui_test_support::{click, drag, offline_window, wait};
use gpui_kit::test::TestWindowExt;
use std::fs;
use SftpPaneSide::{Left, Right};

fn fixture(
    root: &std::path::Path,
    tree: bool,
) -> (TestAppContext, Entity<NetcattyShell>, VisualTestContext) {
    let profile = root.join("profile");
    let mut settings = SettingsRuntime::open_in_dir(profile.clone()).unwrap();
    settings
        .update_settings(|s| {
            s.sftp_default_view_mode = if tree { "tree" } else { "list" }.into();
            s.sftp_double_click_behavior = "transfer".into();
        })
        .unwrap();
    let (app, shell, mut ui) = offline_window(&profile);
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            for (side, dir) in [(Left, "source"), (Right, "target")] {
                let base = root.join(dir);
                fs::create_dir_all(base.join("folder")).unwrap();
                fs::write(base.join("report.txt"), dir).unwrap();
                let path = base.to_str().unwrap();
                let entries = TokioRuntime::handle(cx)
                    .block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, path))
                    .unwrap();
                if side == Left {
                    s.sftp_state.connect_initial_local_if_empty();
                } else {
                    s.sftp_state.apply(SftpAction::OpenLocalTab(side));
                }
                let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                tab.navigate_to(path);
                tab.confirm_directory();
                s.sftp_state
                    .set_directory_entries(LOCAL_FS_KEY, path, entries);
            }
            s.sftp_local_loaded = true;
            s.set_active_tab_id(SFTP_TAB_ID.into());
            cx.notify();
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "initial file rows", |ui| {
        ui.debug_bounds("sftp-row-left-1").is_some()
            && ui.debug_bounds("sftp-row-right-1").is_some()
    });
    (app, shell, ui)
}

#[::core::prelude::v1::test]
fn sftp_new_panes_restore_host_view_and_share_density() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        for side in [Left, Right] {
            assert_eq!(
                state.pane(side).active_tab().unwrap().view_mode,
                SftpViewMode::Tree
            );
        }
    });
    click(&mut ui, "sftp-view-mode-left");
    click(&mut ui, "sftp-density-left");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(
            state.left.active_tab().unwrap().view_mode,
            SftpViewMode::List
        );
        assert_eq!(
            state.right.active_tab().unwrap().view_mode,
            SftpViewMode::Tree
        );
        assert_eq!(
            state.right.active_tab().unwrap().density,
            SftpListDensity::Compact
        );
    });
    assert_eq!(
        ui.debug_bounds("sftp-row-left-1").unwrap().size.height,
        px(24.)
    );
    let (_second, reopened, mut ui) = fixture(root.path(), true);
    ui.read(|cx| {
        let state = &reopened.read(cx).sftp_state;
        for side in [Left, Right] {
            let tab = state.pane(side).active_tab().unwrap();
            assert_eq!(tab.view_mode, SftpViewMode::List);
            assert_eq!(tab.density, SftpListDensity::Compact);
        }
    });
    click(&mut ui, "sftp-density-right");
    for id in ["sftp-row-left-1", "sftp-row-right-1"] {
        assert_eq!(ui.debug_bounds(id).unwrap().size.height, px(44.));
    }
}

#[::core::prelude::v1::test]
fn sftp_double_click_transfer_conflict_and_same_pane_drag() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let src = root.path().join("source/report.txt");
    let dst = root.path().join("target/report.txt");
    let position = ui.debug_bounds("sftp-row-left-1").unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    for click_count in [1, 2] {
        ui.simulate_event(MouseDownEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            click_count,
            button: MouseButton::Left,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    wait(&mut ui, "transfer conflict", |ui| {
        ui.debug_bounds("sftp-conflict-skip").is_some()
    });
    assert_eq!(fs::read(&dst).unwrap(), b"target");
    click(&mut ui, "sftp-conflict-skip");
    wait(&mut ui, "resolved conflict", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.visible_modal().is_none())
    });
    assert_eq!(fs::read(&src).unwrap(), b"source");
    assert_eq!(fs::read(&dst).unwrap(), b"target");
    drag(&mut ui, "sftp-row-left-1", "sftp-row-left-0", None);
    let moved = root.path().join("source/folder/report.txt");
    wait(&mut ui, "same-pane move", |_| {
        moved.exists() && !src.exists()
    });
    assert_eq!(fs::read(moved).unwrap(), b"source");
}

#[::core::prelude::v1::test]
fn sftp_escape_cancels_drag_without_moving_a_file() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = fixture(root.path(), false);
    let start = ui.debug_bounds("sftp-row-left-1").unwrap().center();
    let end = ui.debug_bounds("sftp-row-left-0").unwrap().center();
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
        click_count: 1,
        button: MouseButton::Left,
        ..Default::default()
    });
    ui.run_until_parked();
    assert_eq!(
        fs::read(root.path().join("source/report.txt")).unwrap(),
        b"source"
    );
    assert!(!root.path().join("source/folder/report.txt").exists());
}

#[::core::prelude::v1::test]
fn sftp_settings_refresh_preserves_open_views_and_separates_hosts() {
    // Only exercise the tab reducer. No remote session is opened.
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let mut prefs = SettingsRuntime::open_in_dir(root.path().join("profile")).unwrap();
    prefs
        .update_settings(|s| s.sftp_default_view_mode = "tree".into())
        .unwrap();
    prefs
        .update_local_ui("netcatty_sftp_list_density_v1", |s: &mut String| {
            *s = "compact".into()
        })
        .unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.last_settings_mtime = None;
            s.sync_settings_from_disk(cx);
            let current = s.sftp_state.left.active_tab().unwrap();
            assert_eq!(current.view_mode, SftpViewMode::List);
            assert_eq!(current.density, SftpListDensity::Compact);
            let mut host = HostEntry {
                group: None,
                companion_rdp: false,
                companion_vnc: false,
                vault_index: 0,
                notes: None,
                avatar: None,
                id: "a".into(),
                label: "a".into(),
                hostname: "synthetic.invalid".into(),
                username: "user".into(),
                port: 22,
                distro: String::new(),
                protocol: HostProtocol::Ssh,
                domain: None,
                local_shell_name: None,
                tags: Vec::new(),
                created_at: 0,
            };
            assert!(s.sftp_state.select_dual_pane_host(&host, "host:a"));
            assert_eq!(
                s.sftp_state.right.active_tab().unwrap().view_mode,
                SftpViewMode::Tree
            );
            s.handle_sftp_action(SftpAction::ToggleViewMode(Right), cx);
            host.id = "b".into();
            s.sftp_state.apply(SftpAction::OpenHostTab {
                side: Right,
                host: host.clone(),
            });
            assert_eq!(
                s.sftp_state.right.active_tab().unwrap().view_mode,
                SftpViewMode::Tree
            );
            host.id = "a".into();
            let id = s.sftp_state.right.active_tab_id.clone();
            s.sftp_state.apply(SftpAction::SwitchTabTarget {
                side: Right,
                tab_id: id,
                target: crate::chrome::sftp::state::SftpSwitchTarget::Host {
                    host,
                    source_session_id: None,
                },
            });
            assert_eq!(
                s.sftp_state.right.active_tab().unwrap().view_mode,
                SftpViewMode::List
            );
        })
    });
}

#[::core::prelude::v1::test]
fn columns_and_directory_order_apply_to_both_panes_and_reopen() {
    use crate::shell::ui_test_support::menu;
    let root = tempfile::tempdir().unwrap();
    for dir in ["source", "target"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
        fs::write(root.path().join(dir).join("alpha.txt"), b"alpha").unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let check = |shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, initial: bool| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.column_visibility.owner, initial);
            assert!(state.column_visibility.name);
            assert_eq!(state.directories_first, initial);
            for pane in [&state.left, &state.right] {
                let rows = state.visible_rows(pane.active_tab().unwrap());
                assert_eq!(
                    rows.iter().find(|row| row.0.name != "..").unwrap().0.name,
                    if initial { "folder" } else { "alpha.txt" }
                );
            }
        })
    };
    check(&shell, &mut ui, true);
    menu(&mut ui, "sftp-col-header-left");
    click(&mut ui, "sftp-col-vis-left-Owner");
    menu(&mut ui, "sftp-col-header-left");
    click(&mut ui, "sftp-col-dirs-first-left");
    check(&shell, &mut ui, false);
    let (_app2, shell2, mut ui2) = fixture(root.path(), false);
    check(&shell2, &mut ui2, false);
    menu(&mut ui2, "sftp-col-header-right");
    click(&mut ui2, "sftp-col-vis-right-Owner");
    menu(&mut ui2, "sftp-col-header-right");
    click(&mut ui2, "sftp-col-dirs-first-right");
    check(&shell2, &mut ui2, true);
}

#[::core::prelude::v1::test]
fn bookmark_first_click_stays_local_and_explicit_global_survives_reopen() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-bookmarks-left");
    ui.read(|cx| {
        let s = &shell.read(cx).sftp_state;
        assert!(s.active_popover.is_none());
        assert!(s.global_bookmarks.is_empty());
        assert_eq!(s.local_bookmarks.len(), 1);
        assert_eq!(s.left.bookmarks, s.right.bookmarks);
    });
    click(&mut ui, "sftp-bookmarks-right");
    click(&mut ui, "add-global-sftp-bookmark");
    let (_app2, shell2, ui2) = fixture(root.path(), false);
    ui2.read(|cx| {
        let s = &shell2.read(cx).sftp_state;
        assert_eq!(s.left.bookmarks, s.right.bookmarks);
        assert_eq!(s.left.bookmarks.len(), 2);
        assert!(s.left.bookmarks[0].global);
        assert!(s.left.bookmarks[0].id.starts_with("gbm-"));
        assert!(s.left.bookmarks[1].id.starts_with("bm-"));
        assert!(s.left.bookmarks[0].path.ends_with("target"));
        assert!(!s.left.bookmarks[1].global);
        assert!(s.left.bookmarks[1].path.ends_with("source"));
    });
}

#[::core::prelude::v1::test]
fn bookmark_reopen_never_resurrects_removed_global_entries_from_stale_cache() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    fs::create_dir_all(&profile).unwrap();
    let old_file = profile.join("sftp-bookmarks.json");
    let stale = r#"{"global":[{"id":"old","label":"stale","path":"/deleted"}]}"#;
    fs::write(&old_file, stale).unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.read(|cx| assert!(shell.read(cx).sftp_state.global_bookmarks.is_empty()));
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-right");
    click(&mut ui, "add-global-sftp-bookmark");
    assert_eq!(fs::read_to_string(&old_file).unwrap(), stale);
    let (_app2, shell2, ui2) = fixture(root.path(), false);
    ui2.read(|cx| {
        let state = &shell2.read(cx).sftp_state;
        assert_eq!(state.global_bookmarks.len(), 1);
        assert_eq!(state.global_bookmarks[0].label, "target");
        assert_eq!(state.local_bookmarks[0].label, "source");
    });
}

#[::core::prelude::v1::test]
fn bookmark_management_reorders_renames_and_confirms_deletion() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bookmarks-right");
    click(&mut ui, "sftp-bm-toggle-right");
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-manage-left");
    drag(&mut ui, "sftp-bm-item-left-0", "sftp-bm-item-left-1", None);
    ui.read(|cx| {
        assert!(shell.read(cx).sftp_state.local_bookmarks[0]
            .path
            .ends_with("target"))
    });
    click(&mut ui, "sftp-bm-up-left-1");
    click(&mut ui, "sftp-bm-down-left-0");
    click(&mut ui, "sftp-bm-rename-left-0");
    ui.run_until_parked();
    ui.simulate_keystrokes("w o r k enter");
    ui.run_until_parked();
    ui.read(|cx| {
        let s = &shell.read(cx).sftp_state;
        assert_eq!(s.local_bookmarks[0].label, "work");
        assert!(s.local_bookmarks[0].path.ends_with("target"));
    });
    click(&mut ui, "sftp-bm-del-left-1");
    assert!(ui.debug_bounds("sftp-bm-item-left-0").is_none());
    click(&mut ui, "sftp-bm-cancel");
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.local_bookmarks.len(), 2));
    ui.read(|cx| assert!(shell.read(cx).sftp_state.active_popover.is_none()));
    click(&mut ui, "sftp-bookmarks-left");
    click(&mut ui, "sftp-bm-del-left-1");
    click(&mut ui, "sftp-bm-confirm");
    let (_app2, shell2, ui2) = fixture(root.path(), false);
    ui2.read(|cx| {
        let s = &shell2.read(cx).sftp_state;
        assert_eq!(s.local_bookmarks.len(), 1);
        assert_eq!(s.right.bookmarks[0].label, "work");
    });
}

#[path = "toolbar_layout_tests.rs"]
mod toolbar_layout;

#[::core::prelude::v1::test]
fn path_quick_folders_ignore_list_filter_and_tab_completion_does_not_navigate() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.left.active_tab_mut().unwrap().filter_query = "report".into();
            s.handle_sftp_action(SftpAction::BeginEditPath(Left), cx);
        });
        w.render_frame(cx);
    });
    ui.run_until_parked();
    ui.simulate_keystrokes("f o l d e r");
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        let choices = state.path_suggestions(tab);
        assert_eq!(
            choices,
            vec![(format!("{}/folder", tab.current_path), true)]
        );
    });
    // The temporary directory itself can contain "etc" (e.g. "netcatty").
    // Local matches precede quick paths, so wrap to the last match, /etc.
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a e t c up tab"
    } else {
        "ctrl-a e t c up tab"
    });
    ui.run_until_parked();
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert_eq!(tab.path_input, "/etc");
        assert!(tab.current_path.ends_with("source"));
    });
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(tab.path_edit.is_none());
        assert!(tab.current_path.ends_with("source"));
    });
}

#[::core::prelude::v1::test]
fn queue_child_splitter_resizes_by_keyboard_and_persists_the_actual_width() {
    use crate::ui_bridge::SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut parent = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            parent.status = crate::chrome::sftp::state::SftpTransferStatus::Active;
            parent.id = "batch".into();
            parent.details = Default::default();
            parent.details.is_directory = true;
            let mut child = parent.clone();
            child.id = "entry".into();
            child.details.is_directory = false;
            child.details.parent_id = Some(parent.id.clone());
            s.sftp_state.transfers = vec![parent, child];
            cx.notify();
        });
        w.render_frame(cx);
    });
    let handle = "sftp-tx-child-resize-entry";
    wait(&mut ui, "child filename splitter", |ui| ui.debug_bounds(handle).is_some());
    let start = ui.debug_bounds(handle).unwrap().left();
    click(&mut ui, handle);
    for (key, width) in [
        ("right", 270.), ("shift-left", 230.), ("home", 160.),
        ("left", 160.), ("end", 480.), ("shift-right", 480.),
    ] {
        ui.simulate_keystrokes(key);
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.debug_bounds(handle).unwrap().left(), start + px(width - 260.), "{key}");
        assert_eq!(
            SettingsRuntime::open_in_dir(root.path().join("profile")).unwrap()
                .local_ui::<f32>(SFTP_TRANSFER_CHILD_NAME_WIDTH_KEY),
            Some(width),
            "{key}"
        );
    }
}

#[::core::prelude::v1::test]
fn queue_height_drag_is_persisted_and_small_window_clamps_only_the_view() {
    use crate::ui_bridge::SFTP_TRANSFER_PANEL_HEIGHT_KEY;
    let root = tempfile::tempdir().unwrap();
    let setup = || {
        let (app, shell, mut ui) = fixture(root.path(), false);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
                row.status = crate::chrome::sftp::state::SftpTransferStatus::Completed;
                row.details = Default::default();
                s.sftp_state.transfers = vec![row];
                cx.notify();
            });
            w.render_frame(cx);
        });
        (app, shell, ui)
    };
    let (_app, _shell, mut ui) = setup();
    let height =
        |ui: &mut VisualTestContext| ui.debug_bounds("sftp-transfer-queue").unwrap().size.height;
    assert_eq!(height(&mut ui), px(220.));
    let start = ui
        .debug_bounds("sftp-transfer-resize-bar")
        .unwrap()
        .center();
    let end = start - point(px(0.), px(160.));
    ui.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    for position in [start - point(px(0.), px(35.)), end] {
        ui.simulate_event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }
    let stored = || {
        SettingsRuntime::open_in_dir(root.path().join("profile"))
            .unwrap()
            .local_ui::<f32>(SFTP_TRANSFER_PANEL_HEIGHT_KEY)
    };
    assert_eq!(stored(), None);
    ui.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(height(&mut ui), px(380.));
    assert_eq!(stored(), Some(380.));
    let (_app2, _shell2, mut ui) = setup();
    assert_eq!(height(&mut ui), px(380.));
    ui.simulate_resize(size(px(1250.), px(500.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(height(&mut ui), px(300.));
    ui.simulate_resize(size(px(1250.), px(900.)));
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(height(&mut ui), px(380.));
}

#[::core::prelude::v1::test]
fn sftp_conflict_skip_recounts_remaining_files_and_duplicate_keeps_original() {
    two_file_conflicts(false);
}

#[::core::prelude::v1::test]
fn sftp_conflict_click_label_padding_then_escape_skips_both_without_overwrite() {
    two_file_conflicts(true);
}

fn two_file_conflicts(skip_both: bool) {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let src = root.path().join("source");
    let dst = root.path().join("target");
    fs::write(src.join("second.txt"), "incoming").unwrap();
    fs::write(dst.join("second.txt"), "existing").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.transfer_sftp_paths(
                LOCAL_FS_KEY.into(),
                LOCAL_FS_KEY.into(),
                dst.to_str().unwrap().into(),
                ["report.txt", "second.txt"]
                    .map(|name| src.join(name).display().to_string())
                    .into(),
                FileTransferOrigin::Selection,
                cx,
            );
        });
    });
    wait(&mut ui, "first conflict offers apply to both", |ui| {
        ui.debug_bounds("sftp-conflict-apply-all").is_some()
    });
    if skip_both {
        use crate::chrome::sftp::state::SftpModalState;
        let checked = |ui: &mut VisualTestContext| {
            ui.read(|cx| match shell.read(cx).sftp_state.visible_modal() {
                Some(SftpModalState::Conflict { apply_to_all, .. }) => *apply_to_all,
                _ => panic!("expected active conflict"),
            })
        };
        let row = ui.debug_bounds("sftp-conflict-apply-row").unwrap();
        let inner = ui.debug_bounds("sftp-conflict-apply-all").unwrap();
        let position = point(row.left() + px(5.), row.center().y);
        assert!(position.x < inner.left());
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent {
            position, button: MouseButton::Left, click_count: 1, ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position, button: MouseButton::Left, click_count: 1, ..Default::default()
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(checked(&mut ui));
        ui.simulate_keystrokes("space");
        assert!(!checked(&mut ui), "edge click should focus the checkbox");
        click(&mut ui, "sftp-conflict-apply-all");
        assert!(checked(&mut ui), "the inner click should toggle only once");
        ui.simulate_keystrokes("escape");
        wait(&mut ui, "skipped both conflicts", |ui| {
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                state.visible_modal().is_none()
                    && state.queue_active_count() == 0
                    && state.transfers.len() == 2
            })
        });
        for (name, old, incoming) in [
            ("report.txt", "target", "source"),
            ("second.txt", "existing", "incoming"),
        ] {
            assert_eq!(fs::read_to_string(dst.join(name)).unwrap(), old);
            assert_eq!(fs::read_to_string(src.join(name)).unwrap(), incoming);
        }
        return;
    }
    click(&mut ui, "sftp-conflict-skip");
    wait(
        &mut ui,
        "last conflict no longer offers apply to all",
        |ui| {
            ui.debug_bounds("sftp-conflict-rename").is_some()
                && ui.debug_bounds("sftp-conflict-apply-all").is_none()
        },
    );
    click(&mut ui, "sftp-conflict-rename");
    wait(&mut ui, "copy published and queue settled", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.visible_modal().is_none()
                && state.queue_active_count() == 0
                && state.transfers.len() == 2
        })
    });
    assert_eq!(fs::read(dst.join("report.txt")).unwrap(), b"target");
    assert_eq!(fs::read(dst.join("second.txt")).unwrap(), b"existing");
    assert_eq!(
        fs::read(dst.join("second (copy).txt")).unwrap(),
        b"incoming"
    );
    assert_eq!(fs::read(src.join("report.txt")).unwrap(), b"source");
    assert_eq!(fs::read(src.join("second.txt")).unwrap(), b"incoming");
}

#[path = "bookmark_scope_tests.rs"]
mod bookmark_scope;

#[path = "navigation_tests.rs"]
mod navigation;

#[path = "shortcut_tests.rs"]
mod shortcut_tests;

#[path = "queue_title_tests.rs"]
mod queue_title_tests;

#[::core::prelude::v1::test]
fn queue_folder_icon_and_title_reveal_only_completed_targets_and_copy_full_path() {
    use crate::chrome::sftp::state::{SftpTransferDirection, SftpTransferStatus};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    let target = root.path().join("target");
    let file = target.join("report.txt");
    let folder = target.join("folder");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            row.id = "done".into();
            row.direction = SftpTransferDirection::Download;
            row.status = SftpTransferStatus::Completed;
            row.target_path = file.to_string_lossy().into_owned();
            row.details = Default::default();
            row.details.target_connection_id = Some(LOCAL_FS_KEY.into());
            s.sftp_state.transfers = vec![row];
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-tx-title-done");
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&target).unwrap().to_string())
    );
    click(&mut ui, "sftp-tx-copy-done");
    assert_eq!(
        ui.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some(file.to_string_lossy().into_owned())
    );
    let change = |ui: &mut VisualTestContext, path: &str, status| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let item = &mut s.sftp_state.transfers[0];
                item.status = status;
                item.details.is_directory = true;
                item.target_path = path.into();
                cx.notify();
            });
            w.render_frame(cx);
        })
    };
    change(
        &mut ui,
        folder.to_str().unwrap(),
        SftpTransferStatus::Completed,
    );
    click(&mut ui, "sftp-tx-open-done");
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&folder).unwrap().to_string())
    );
    change(&mut ui, "(temp)", SftpTransferStatus::Completed);
    assert!(ui.debug_bounds("sftp-tx-open-done").is_none());
    assert!(ui.debug_bounds("sftp-tx-copy-done").is_none());
    change(
        &mut ui,
        folder.to_str().unwrap(),
        SftpTransferStatus::Failed,
    );
    assert!(ui.debug_bounds("sftp-tx-open-done").is_none());
    assert_eq!(fs::read(file).unwrap(), b"target");
}

#[::core::prelude::v1::test]
fn queue_reveal_refreshes_matching_background_tab_without_switching_or_reconnecting() {
    use crate::chrome::sftp::state::{ConnectionStatus, SftpTransferDirection, SftpTransferStatus};
    const KEY: &str = "host:fixture#sftp=second";
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let target = root.path().join("target/folder");
    fs::write(target.join("visible.txt"), b"new").unwrap();
    let (active, focus) = ui.update(|w, cx| {
        let current = shell.update(cx, |s, cx| {
            s.sftp_controller.register_session(
                KEY,
                "fixture",
                std::sync::Arc::new(netcatty_transport::sftp::LocalFsSession::new(Some(
                    root.path().to_owned(),
                ))),
            );
            let state = &mut s.sftp_state;
            let mut tab = state.right.active_tab().unwrap().clone();
            tab.is_local = false;
            tab.connection_status = ConnectionStatus::Connected;
            tab.id = "background".into();
            tab.host_id = Some("fixture".into());
            tab.fs_key = KEY.into();
            state.right.tabs.push(tab);
            let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            row.id = "remote".into();
            row.direction = SftpTransferDirection::Upload;
            row.status = SftpTransferStatus::Completed;
            row.target_path = target.join("visible.txt").to_string_lossy().into_owned();
            row.details = Default::default();
            row.details.target_connection_id = Some(KEY.into());
            row.details.target_host_id = Some("fixture".into());
            state.transfers = vec![row];
            cx.notify();
            (state.right.active_tab_id.clone(), state.focused_side)
        });
        w.render_frame(cx);
        current
    });
    click(&mut ui, "sftp-tx-open-remote");
    wait(&mut ui, "background target refreshed", |ui| {
        ui.read(|cx| {
            let s = &shell.read(cx).sftp_state;
            s.raw_entries(KEY, target.to_str().unwrap())
                .iter()
                .any(|entry| entry.name == "visible.txt")
        })
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let state = &mut s.sftp_state;
            assert_eq!(state.right.active_tab_id, active);
            assert_eq!(state.focused_side, focus);
            let tab = state.right.tabs.last_mut().unwrap();
            assert_eq!(tab.current_path, target.to_string_lossy());
            tab.fs_key = "host:fixture#sftp=different".into();
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-tx-open-remote").is_none());
    assert!(ui.debug_bounds("sftp-tx-copy-remote").is_some());
}

#[path = "duplicate_tab_tests.rs"]
mod duplicate_tab_tests;

#[path = "tab_drag_tests.rs"]
mod tab_drag_tests;

#[::core::prelude::v1::test]
fn queue_reflows_when_size_arrives_or_reconnect_is_refused() {
    use crate::chrome::sftp::state::SftpTransferStatus;
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(dir.path(), false);
    let show = |ui: &mut VisualTestContext, known_empty, status, error| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut row = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
                row.id = "progress".into();
                row.status = status;
                row.total_bytes = 0;
                row.transferred_bytes = 0;
                row.speed_bytes_per_sec = 0;
                row.error = error;
                row.details = Default::default();
                row.details.known_empty = known_empty;
                s.sftp_state.transfers = vec![row];
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    show(&mut ui, false, SftpTransferStatus::Active, None);
    assert!(ui.debug_bounds("sftp-tx-calculating-progress").is_some());
    assert!(ui.debug_bounds("sftp-tx-summary-progress").is_some());
    // Status and pause refusal share one wrapping footer, not a stack of independent rows.
    show(&mut ui, false, SftpTransferStatus::Active, Some("Busy".into()));
    let calculation = ui.debug_bounds("sftp-tx-calculating-progress").unwrap();
    let refusal = ui.debug_bounds("sftp-tx-error-progress").unwrap();
    assert_eq!(calculation.origin.y, refusal.origin.y);
    assert_eq!(refusal.origin.x - calculation.right(), px(8.));
    show(&mut ui, true, SftpTransferStatus::Active, None);
    assert!(ui.debug_bounds("sftp-tx-calculating-progress").is_none());
    // This row has no writer. A rejected pause keeps the current status and
    // must expose the control error, even though the transfer didn't fail.
    let pause = ui.debug_bounds("sftp-tx-pause-progress").unwrap().center();
    ui.simulate_mouse_down(pause, MouseButton::Left, Modifiers::default());
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("sftp-tx-error-progress").is_some());
    ui.read(|cx| {
        let row = &shell.read(cx).sftp_state.transfers[0];
        assert_eq!(row.status, SftpTransferStatus::Active);
        assert!(row.error.is_some());
    });
    // Reset the rejection before releasing over the same control. A duplicate
    // pointer click would ask the missing writer again and restore the error.
    show(&mut ui, true, SftpTransferStatus::Active, None);
    ui.simulate_mouse_up(pause, MouseButton::Left, Modifiers::default());
    ui.run_until_parked();
    ui.read(|cx| assert!(shell.read(cx).sftp_state.transfers[0].error.is_none()));
    show(&mut ui, true, SftpTransferStatus::Paused, Some("Cancelled reconnect".into()));
    assert!(ui.debug_bounds("sftp-tx-error-progress").is_some());
    show(&mut ui, true, SftpTransferStatus::Completed, None);
    assert!(ui.debug_bounds("sftp-tx-error-progress").is_none());
}

#[path = "download_collision_tests.rs"]
mod download_collisions;

#[path = "clipboard_source_tests.rs"]
mod clipboard_source;

#[path = "upload_target_tests.rs"]
mod upload_target;

#[path = "transfer_refresh_tests.rs"]
mod transfer_refresh;

#[path = "column_resize_tests.rs"]
mod column_resize;

#[path = "tab_strip_tests.rs"]
mod tab_strip;

#[path = "selection_order_tests.rs"]
mod selection_order;

#[::core::prelude::v1::test]
fn queue_pause_pending_reconnect_and_refusal_keep_parent_and_child_actions_consistent() {
    use crate::chrome::sftp::state::SftpTransferStatus as Status;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for (status, reconnecting, refused) in [
        (Status::Pausing, false, false),
        (Status::Queued, true, false),
        (Status::Pausing, false, true),
        (Status::Attention, false, false),
        (Status::Interrupted, false, false),
    ] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut parent = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
                parent.id = "batch".into();
                parent.status = status;
                parent.error = None;
                parent.details = Default::default();
                parent.details.is_directory = true;
                parent.details.reconnect_required = reconnecting;
                parent.details.pause_failure = refused.then(|| "temporarily refused".into());
                let mut child = parent.clone();
                child.id = "entry".into();
                child.details.parent_id = Some(parent.id.clone());
                child.details.is_directory = false;
                s.sftp_state.transfers = vec![parent, child];
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        for (busy, pause, resume, cancel) in [
            ("sftp-tx-pending-batch", "sftp-tx-pause-batch", "sftp-tx-resume-batch", "sftp-tx-cancel-batch"),
            ("sftp-tx-pending-entry", "sftp-tx-child-pause-entry", "sftp-tx-child-resume-entry", "sftp-tx-child-cancel-entry"),
        ] {
            let cancel = ui.debug_bounds(cancel).unwrap();
            if matches!(status, Status::Attention | Status::Interrupted) {
                assert!(ui.debug_bounds(busy).is_none());
                assert!(ui.debug_bounds(pause).is_none());
                assert_eq!(ui.debug_bounds(resume).is_some(), status == Status::Interrupted);
            } else if refused {
                assert!(ui.debug_bounds(busy).is_none());
                let pause = ui.debug_bounds(pause).unwrap();
                let resume = ui.debug_bounds(resume).unwrap();
                assert!(pause.right() < resume.left() && resume.right() < cancel.left());
            } else {
                assert!(ui.debug_bounds(pause).is_none() && ui.debug_bounds(resume).is_none());
                let slot = ui.debug_bounds(busy).unwrap();
                assert_eq!(slot.size, size(px(24.), px(24.)));
                assert_eq!(cancel.left() - slot.right(), px(4.));
                click(&mut ui, busy);
                ui.read(|cx| {
                    let rows = &shell.read(cx).sftp_state.transfers;
                    assert_eq!(rows.len(), 2);
                    assert!(rows.iter().all(|row| row.status == status && row.error.is_none()));
                });
            }
        }
    }
}

#[::core::prelude::v1::test]
fn queue_dismiss_of_a_settled_child_keeps_resume_data_and_reveals_the_next_attempt() {
    use crate::chrome::sftp::state::SftpTransferStatus as Status;
    use crate::runtime::sftp_runtime::LiveSftpController;
    use netcatty_transport::types::{TransferDirection, TransferProgress, TransferState};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for status in [Status::Completed, Status::Failed] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let mut parent = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
                parent.id = "folder".into();
                parent.details = Default::default();
                parent.details.is_directory = true;
                parent.status = Status::Active;
                parent.error = None;
                let mut child = parent.clone();
                child.id = "entry".into();
                child.status = status;
                child.details.parent_id = Some(parent.id.clone());
                child.details.is_directory = false;
                child.details.checkpoint_bytes = Some(5);
                child.details.start_time = 10;
                s.sftp_state.transfers = vec![parent, child];
                cx.notify();
            });
            w.render_frame(cx);
        });
        wait(&mut ui, "dismiss child", |ui| {
            ui.debug_bounds("sftp-tx-child-dismiss-entry").is_some()
        });
        click(&mut ui, "sftp-tx-child-dismiss-entry");
        wait(&mut ui, "child hidden", |ui| {
            ui.debug_bounds("sftp-tx-child-dismiss-entry").is_none()
        });
        assert!(ui.debug_bounds("sftp-tx-cancel-folder").is_some());
        // A delayed Running from the same attempt must leave the child hidden.
        // The next attempt can report Running before its first queued frame.
        for (running, retry) in [(false, false), (true, false), (true, true)] {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let state = &mut s.sftp_state;
                    assert_eq!(state.transfers.len(), 2);
                    let mut details = state.transfers[1].details.clone();
                    assert!(details.dismissed_child);
                    assert_eq!(details.checkpoint_bytes, Some(5));
                    details.dismissed_child = false;
                    let mut stale = details.clone();
                    stale.start_time = 10;
                    details.start_time = if retry { 11 } else { 10 };
                    let progress = TransferProgress {
                        transfer_id: "entry".into(),
                        direction: TransferDirection::Upload,
                        state: if running { TransferState::Running } else if status == Status::Completed {
                            TransferState::Completed
                        } else {
                            TransferState::Failed
                        },
                        source_path: "/src/entry".into(),
                        dest_path: "/dst/entry".into(),
                        bytes_transferred: 5,
                        total_bytes: Some(10),
                        bytes_per_sec: 0,
                        error: None,
                        checkpoint: Some(netcatty_transport::types::TransferCheckpoint {
                            endpoint_fingerprint: "local".into(),
                            source_path: "/src/entry".into(),
                            dest_path: "/dst/entry".into(),
                            offset: 5,
                            expected_size: Some(10),
                            modified_ms: None,
                        }),
                    };
                    LiveSftpController::apply_transfer_progress_to_workspace(
                        state, &progress, "src", "dst", details,
                    );
                    if retry {
                        let late = TransferProgress { state: TransferState::Completed, ..progress };
                        LiveSftpController::apply_transfer_progress_to_workspace(
                            state, &late, "src", "dst", stale,
                        );
                        assert_eq!(state.transfers[1].status, Status::Active);
                    }
                    assert_eq!(state.transfers[1].details.dismissed_child, !retry);
                    cx.notify();
                });
                w.render_frame(cx);
            });
        }
        wait(&mut ui, "retry visible", |ui| {
            ui.debug_bounds("sftp-tx-child-cancel-entry").is_some()
        });
    }
}

#[::core::prelude::v1::test]
fn queue_checkpoint_failure_offers_retry_and_dismiss_without_a_second_resume_action() {
    use crate::chrome::sftp::state::SftpTransferStatus as Status;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let mut task = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            task.id = "checkpoint".into();
            task.details = Default::default();
            task.details.checkpoint_bytes = Some(5);
            task.status = Status::Failed;
            s.sftp_state.transfers = vec![task];
            cx.notify();
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "failed file actions", |ui| {
        ui.debug_bounds("sftp-tx-retry-checkpoint").is_some()
    });
    assert!(ui.debug_bounds("sftp-tx-dismiss-checkpoint").is_some());
    assert!(ui.debug_bounds("sftp-tx-resume-checkpoint").is_none());
}

#[::core::prelude::v1::test]
fn bookmark_edits_rebase_on_peer_additions_and_removals_before_the_next_disk_poll() {
    use crate::chrome::sftp::state::SftpPopover;
    for (global, remote) in [(false, false), (true, false), (false, true)] {
        let root = tempfile::tempdir().unwrap();
        if remote {
            let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(
                root.path().join("profile"),
                true,
            )
            .unwrap();
            vault
                .upsert_host(netcatty_domain::models::Host {
                    id: "server".into(),
                    hostname: "server.test".into(),
                    label: "Server".into(),
                    username: "ops".into(),
                    ..Default::default()
                })
                .unwrap();
        }
        let window = || {
            let (app, shell, mut ui) = fixture(root.path(), false);
            if remote {
                ui.update(|_, cx| {
                    shell.update(cx, |s, _| {
                        for side in [Left, Right] {
                            let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                            tab.is_local = false;
                            tab.host_id = Some("server".into());
                        }
                        s.sftp_state.refresh_bookmarks();
                    })
                });
            }
            (app, shell, ui)
        };
        let (_app, shell, mut ui) = window();
        let (_peer_app, peer, mut other) = window();
        let add = |side| {
            if global {
                SftpAction::AddGlobalBookmark(side)
            } else {
                SftpAction::ToggleCurrentBookmark(side)
            }
        };
        let paths = |s: &NetcattyShell| {
            s.sftp_state
                .left
                .bookmarks
                .iter()
                .map(|b| {
                    assert_eq!(b.global, global);
                    b.label.clone()
                })
                .collect::<Vec<_>>()
        };
        other.update(|_, cx| peer.update(cx, |s, cx| s.handle_sftp_action(add(Left), cx)));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                assert!(paths(s).is_empty());
                s.handle_sftp_action(add(Right), cx);
                assert_eq!(paths(s), ["source", "target"]);
                assert_eq!(s.sftp_state.left.bookmarks, s.sftp_state.right.bookmarks);
            })
        });
        // Delete the first entry from the stale window without losing the second.
        other.update(|_, cx| {
            peer.update(cx, |s, cx| {
                let bookmark = s.sftp_state.left.bookmarks[0].clone();
                let bookmark_id = bookmark.id.clone();
                s.handle_sftp_action(SftpAction::TogglePopover(SftpPopover::Bookmarks(Left)), cx);
                s.handle_sftp_action(
                    SftpAction::RequestDeleteBookmark {
                        side: Left,
                        bookmark,
                    },
                    cx,
                );
                s.handle_sftp_action(
                    SftpAction::DeleteBookmark {
                        side: Left,
                        global,
                        bookmark_id,
                    },
                    cx,
                );
                assert_eq!(paths(s), ["target"]);
            })
        });
        // Reordering against a now missing item must not recreate it.
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let list = &s.sftp_state.left.bookmarks;
                let from_id = list[1].id.clone();
                let to_id = list[0].id.clone();
                s.handle_sftp_action(
                    SftpAction::ReorderBookmark {
                        side: Left,
                        global,
                        from_id,
                        to_id,
                    },
                    cx,
                );
                assert_eq!(paths(s), ["target"]);
            })
        });
        let (_app3, fresh, ui3) = window();
        ui3.read(|cx| assert_eq!(paths(fresh.read(cx)), ["target"]));
    }
}

#[::core::prelude::v1::test]
fn listing_status_tracks_connection_logs_and_filtered_errors() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for phase in 0..4 {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                if phase == 3 {
                    // No synthetic ".." at the root, so an empty result really is empty.
                    tab.navigate_to("/");
                    tab.confirm_directory();
                }
                tab.filter_query = "missing-name".into();
                tab.loading = phase == 0;
                tab.error = matches!(phase, 1 | 2).then(|| "Listing unavailable".into());
                tab.connection_logs = vec!["Connecting".into(), "Opening SFTP".into()];
                if phase >= 2 {
                    let path = tab.current_path.clone();
                    s.sftp_state.set_directory_entries(LOCAL_FS_KEY, &path, vec![]);
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert_eq!(ui.debug_bounds("sftp-loading-log-left-1").is_some(), phase == 0);
        assert_eq!(ui.debug_bounds("sftp-listing-retry-left").is_some(), phase == 1);
        // useSftpPaneFiles prepends ".." even when the filter hides every cached child.
        if phase == 1 {
            assert!(ui.debug_bounds("sftp-parent-left").is_some());
        }
        assert_eq!(ui.debug_bounds("sftp-empty-left").is_some(), phase == 3);
        assert_eq!(ui.debug_bounds("sftp-error-left").is_some(), phase == 2);
    }
}

#[path = "rename_dialog_tests.rs"]
mod rename_dialog;

#[path = "create_dialog_tests.rs"]
mod create_dialog;

#[path = "filter_input_tests.rs"]
mod filter_input;

#[::core::prelude::v1::test]
fn sftp_persisted_density_accepts_only_exact_compact_and_resets_existing_panes() {
    use serde_json::{Value, json};

    let root = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let mut state = SftpWorkspaceState::default();
    state.connect_initial_local_if_empty();
    for value in [
        json!("compact"), json!("comfortable"), json!("Compact"),
        json!(" compact "), json!("dense"), Value::Null, json!(true),
    ] {
        state.set_list_compact(value != "compact");
        settings.update_local_ui("netcatty_sftp_list_density_v1", |entry: &mut Value| {
            *entry = value.clone();
        }).unwrap();
        let disk = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
        load_display(&mut state, &disk);
        let expected = if value == "compact" {
            SftpListDensity::Compact
        } else {
            SftpListDensity::Comfortable
        };
        assert_eq!(state.left.active_tab().unwrap().density, expected, "{value}");
    }
}
