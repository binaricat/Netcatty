use super::*;

#[cfg(all(test, feature = "ui-tests"))]
mod interaction_tests {
    use super::super::*;
    use crate::chrome::sftp::state::SftpViewMode;
    use gpui_kit::test::TestWindowExt;
    use netcatty_transport::sftp::LocalFsSession;
    use std::time::{Duration, Instant};

    fn open_move_copy_modal(
        ui: &mut VisualTestContext,
        shell: &Entity<NetcattyShell>,
        side: SftpPaneSide,
        name: &str,
        is_copy: bool,
    ) {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::OpenMoveCopyModal {
                        side,
                        names: vec![name.to_string()],
                        is_copy,
                    },
                    cx,
                )
            })
        });
    }

    fn click(ui: &mut VisualTestContext, id: &'static str, button: MouseButton) {
        let position = ui
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"))
            .center();
        ui.simulate_event(MouseMoveEvent {
            position,
            ..Default::default()
        });
        ui.simulate_event(MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        });
        ui.update(|w, cx| w.render_frame(cx));
    }

    #[track_caller]
    fn wait_for(ui: &mut VisualTestContext, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ready(ui) {
                break;
            }
            assert!(Instant::now() < deadline, "file operation timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[::core::prelude::v1::test]
    fn file_browser_keyboard_tree_and_native_pickers() {
        let root = std::env::temp_dir().join(format!("netcatty-sftp-ui-{}", uuid::Uuid::new_v4()));
        let remote = root.join("remote");
        let local = root.join("local");
        let output = root.join("downloads");
        for dir in [&remote.join("child"), &local.join("folder"), &output] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(remote.join("readme"), b"remote contents").unwrap();
        std::fs::write(remote.join("child/nested"), b"nested").unwrap();
        std::fs::write(local.join("upload"), b"upload contents").unwrap();
        std::fs::write(local.join("folder/file"), b"inside folder").unwrap();
        let mut test = TestAppContext::single();
        let (window, shell) = test.update(|cx| {
            gpui_kit::init(cx);
            UiInputRegistry::init(cx);
            ResizeLayoutGlobal::init(cx);
            TokioRuntime::init(cx);
            let appearance = crate::theme::init_appearance(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1250.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |w, cx| cx.new(|cx| NetcattyShell::with_storage(appearance, None, None, w, cx)),
            )
            .unwrap()
        });
        let mut ui = VisualTestContext::from_window(window, &test);
        let side = SftpPaneSide::Left;
        let key = "test-file-server";
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_controller
                    .register_session(key, key, Arc::new(LocalFsSession::new(None)));
                let entries = TokioRuntime::handle(cx)
                    .block_on(s.sftp_controller.list_dir(key, remote.to_str().unwrap()))
                    .unwrap();
                s.set_active_tab_id(SFTP_TAB_ID.into());
                let active = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                active.fs_key = key.into();
                active.is_local = false;
                active.navigate_to(remote.to_str().unwrap());
                active.view_mode = SftpViewMode::Tree;
                s.sftp_state
                    .set_directory_entries(key, remote.to_str().unwrap(), entries);
                cx.notify();
            });
            w.render_frame(cx);
        });
        click(&mut ui, "sftp-row-left-0", MouseButton::Left);
        ui.update(|w, cx| {
            w.press("enter", cx);
        });
        wait_for(&mut ui, |ui| ui.debug_bounds("sftp-row-left-2").is_some());
        click(&mut ui, "sftp-row-left-1", MouseButton::Left);
        ui.update(|w, cx| {
            w.press("shift-down", cx);
        });
        ui.update(|_, cx| {
            let selected = shell.read(cx).sftp_state.selected_paths(side);
            assert_eq!(selected.len(), 2);
            assert!(selected.contains(&remote.join("child/nested").to_string_lossy().to_string()));
            assert!(selected.contains(&remote.join("readme").to_string_lossy().to_string()));
        });
        click(&mut ui, "sftp-row-left-2", MouseButton::Left);
        // Single-file downloads use Save As. Uploads still use the multi-path picker.
        click(&mut ui, "sftp-row-left-2", MouseButton::Right);
        click(&mut ui, "sftp-download-left", MouseButton::Left);
        wait_for(&mut ui, |_| test.did_prompt_for_new_path());
        let download = output.join("saved-readme");
        test.simulate_new_path_selection(|_| Some(download.clone()));
        wait_for(&mut ui, |_| {
            std::fs::read(&download).is_ok_and(|s| s == b"remote contents")
        });
        // A terminal can replace a file with a directory while the browser
        // still shows the old file. The next chooser must use the new type.
        std::fs::remove_file(remote.join("readme")).unwrap();
        std::fs::create_dir(remote.join("readme")).unwrap();
        click(&mut ui, "sftp-row-left-2", MouseButton::Right);
        click(&mut ui, "sftp-download-left", MouseButton::Left);
        wait_for(&mut ui, |_| test.did_prompt_for_paths());
        test.simulate_path_prompt_response(|opts| {
            assert!(opts.directories && !opts.files);
            None
        });
        ui.run_until_parked();
        std::fs::remove_dir(remote.join("readme")).unwrap();
        std::fs::write(remote.join("readme"), b"remote contents").unwrap();
        for (id, files, folders, selected, received, bytes) in [
            (
                "sftp-upload-files-left",
                true,
                false,
                local.join("upload"),
                remote.join("upload"),
                &b"upload contents"[..],
            ),
            (
                "sftp-upload-folder-left",
                false,
                true,
                local.join("folder"),
                remote.join("folder/file"),
                &b"inside folder"[..],
            ),
        ] {
            click(&mut ui, "sftp-row-left-2", MouseButton::Right);
            click(&mut ui, id, MouseButton::Left);
            assert!(test.did_prompt_for_paths());
            test.simulate_path_prompt_response(|options| {
                assert_eq!((options.files, options.directories), (files, folders));
                assert_eq!(options.multiple, files);
                Some(vec![selected])
            });
            wait_for(&mut ui, |_| {
                std::fs::read(&received).is_ok_and(|s| s == bytes)
            });
            assert_eq!(ui.debug_bounds("global-sftp-transfer-center").is_some(), folders);
            if folders {
                click(&mut ui, "top-tabs-transfers", MouseButton::Left);
            }
        }
        click(&mut ui, "sftp-row-left-2", MouseButton::Right);
        click(&mut ui, "sftp-upload-files-left", MouseButton::Left);
        assert!(test.did_prompt_for_paths());
        test.simulate_path_prompt_response(|_| None);
        ui.run_until_parked();
        assert!(!test.did_prompt_for_paths());
        // Open the Move/Copy To dialog directly: the Electron row menu has no such item.
        // The source is a directory with a nested file. A failed lookup stays editable.
        open_move_copy_modal(&mut ui, &shell, side, "child", true);
        let submit_destination = |ui: &mut VisualTestContext, path: &std::path::Path| {
            ui.update(|window, cx| {
                let key = "sftp.modal.move_copy";
                UiInputRegistry::focus(key, window, cx);
                UiInputRegistry::set_value(key, "", window, cx);
                window.input(path.to_str().unwrap(), cx);
                window.press("enter", cx);
            });
        };
        submit_destination(&mut ui, &root.join("nonexistent"));
        wait_for(&mut ui, |ui| {
            ui.update(|_, cx| {
                matches!(
                    shell.read(cx).sftp_state.active_modal,
                    Some(SftpModalState::MoveCopy { error: Some(_), .. })
                )
            })
        });
        assert!(!root.join("nonexistent").exists());
        assert!(remote.join("child/nested").exists());

        std::fs::create_dir_all(output.join("child")).unwrap();
        std::fs::write(output.join("child/only-here"), b"old").unwrap();
        // Switch tabs before submitting an existing dialog. The inactive tab cannot receive this move.
        let owner = ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let owner = s.sftp_state.left.active_tab_id.clone();
                s.sftp_state.apply(SftpAction::OpenLocalTab(side));
                s.sftp_state.left.active_tab_mut().unwrap().fs_key = "never-registered".into();
                owner
            })
        });
        submit_destination(&mut ui, &output);
        wait_for(&mut ui, |ui| {
            ui.update(|_, cx| {
                matches!(
                    shell.read(cx).sftp_state.visible_modal(),
                    Some(SftpModalState::Conflict { .. })
                )
            })
        });
        assert!(!output.join("child/nested").exists());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::ResolveConflict(
                        crate::chrome::sftp::state::SftpConflictResolution::Merge,
                    ),
                    cx,
                )
            })
        });
        wait_for(&mut ui, |ui| {
            ui.update(|_, cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert_eq!(
            std::fs::read(output.join("child/nested")).unwrap(),
            b"nested"
        );
        assert_eq!(
            std::fs::read(output.join("child/only-here")).unwrap(),
            b"old"
        );
        assert!(remote.join("child/nested").exists());

        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::SelectTab {
                    side,
                    tab_id: owner,
                });
                cx.notify();
            });
            w.render_frame(cx);
        });
        open_move_copy_modal(&mut ui, &shell, side, "child", false);
        let moved_dir = root.join("moved");
        std::fs::create_dir(&moved_dir).unwrap();
        submit_destination(&mut ui, &moved_dir);
        wait_for(&mut ui, |ui| {
            ui.update(|_, cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert!(!remote.join("child").exists());
        assert_eq!(
            std::fs::read(moved_dir.join("child/nested")).unwrap(),
            b"nested"
        );
        test.quit();
        std::fs::remove_dir_all(root).unwrap();
    }
    #[::core::prelude::v1::test]
    fn native_file_drag_across_panes_copies_and_system_drop_targets_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("source");
        let dst = root.path().join("target");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir_all(dst.join("folder")).unwrap();
        std::fs::write(src.join("from-pane.txt "), "cross-pane bytes").unwrap();
        let from_os = root.path().join("os.txt");
        std::fs::write(&from_os, "system drag").unwrap();
        let (mut app, shell, mut ui) =
            crate::shell::ui_test_support::offline_window(&root.path().join("profile"));
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                for (side, dir) in [(SftpPaneSide::Left, &src), (SftpPaneSide::Right, &dst)] {
                    s.sftp_state.apply(SftpAction::OpenLocalTab(side));
                    let path = dir.to_str().unwrap();
                    let items = TokioRuntime::handle(cx)
                        .block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, path))
                        .unwrap();
                    let tab = s.sftp_state.pane_mut(side).active_tab_mut().unwrap();
                    tab.navigate_to(path);
                    s.sftp_state
                        .set_directory_entries(LOCAL_FS_KEY, path, items);
                }
                s.set_active_tab_id(SFTP_TAB_ID.to_owned());
                cx.notify();
            })
        });
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("sftp-row-left-0").is_some()
                && ui.debug_bounds("sftp-row-right-0").is_some()
        });
        // The first SFTP listing must respect the already open local tab.
        wait_for(&mut ui, |u| {
            u.update(|_, cx| shell.read(cx).sftp_local_loaded)
        });
        // The synthetic window can use its first mouse press to focus the file area.
        click(&mut ui, "sftp-row-left-0", MouseButton::Left);
        let selected = ui.update(|_, cx| {
            !shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left).is_empty()
        });
        if !selected {
            let row = ui.debug_bounds("sftp-row-left-0").unwrap();
            let position = point(row.left() + px(64.), row.center().y);
            ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
            ui.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
            ui.simulate_event(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            });
            ui.update(|w, cx| w.render_frame(cx));
        }
        ui.update(|_, cx| {
            assert_eq!(
                shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left),
                [src.join("from-pane.txt ").to_str().unwrap()]
            )
        });
        crate::shell::ui_test_support::drag(&mut ui, "sftp-row-left-0", "sftp-row-right-0", None);
        wait_for(&mut ui, |_| {
            std::fs::read(dst.join("folder/from-pane.txt ")).is_ok_and(|b| b == b"cross-pane bytes")
        });
        assert_eq!(
            std::fs::read(src.join("from-pane.txt ")).unwrap(),
            b"cross-pane bytes"
        );
        // Bytes are published before the async completion event. Wait for
        // the queue to take its space before deriving a background hit point.
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("sftp-transfer-queue").is_some()
                && ui.read(|cx| shell.read(cx).sftp_state.transfers.iter().any(|row| {
                    row.status == crate::chrome::sftp::state::SftpTransferStatus::Completed
                }))
        });
        let body = ui.debug_bounds("sftp-file-list-left").unwrap();
        let position = point(body.left() + px(32.), body.bottom() - px(24.));
        ui.simulate_event(MouseMoveEvent { position, ..Default::default() });
        ui.simulate_event(MouseDownEvent {
            position, button: MouseButton::Right, click_count: 1, ..Default::default()
        });
        ui.simulate_event(MouseUpEvent {
            position, button: MouseButton::Right, click_count: 1, ..Default::default()
        });
        wait_for(&mut ui, |ui| ui.debug_bounds("sftp-ctx-refresh-left").is_some());
        assert!(ui.debug_bounds("sftp-ctx-delete-left").is_none());
        assert!(ui.debug_bounds("sftp-ctx-rename-left").is_none());
        assert!(ui.debug_bounds("sftp-download-left").is_none());
        ui.update(|w,cx| w.press("escape",cx));
        wait_for(&mut ui, |ui| ui.debug_bounds("sftp-ctx-refresh-left").is_none());
        click(&mut ui, "sftp-row-left-0", MouseButton::Right);
        assert!(ui.debug_bounds("sftp-download-left").is_some());
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left).len()), 1);
        click(&mut ui, "sftp-ctx-tx-left", MouseButton::Left);
        assert!(ui.read(|cx| shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left).is_empty()));
        wait_for(&mut ui, |_| {
            std::fs::read(dst.join("from-pane.txt ")).is_ok_and(|b| b == b"cross-pane bytes")
        });

        let position = ui.debug_bounds("sftp-row-right-0").unwrap().center();
        ui.simulate_event(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(vec![from_os].into()),
        });
        ui.simulate_event(FileDropEvent::Pending { position });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.right.active_tab().unwrap().drop_hint.path()),
            Some(dst.join("folder").to_string_lossy().into_owned()));
        let background = ui.debug_bounds("sftp-file-list-right").unwrap();
        let blank = point(background.left() + px(32.), background.bottom() - px(24.));
        ui.simulate_event(FileDropEvent::Pending { position: blank });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.right.active_tab().unwrap().drop_hint.path()), None);
        ui.simulate_event(FileDropEvent::Pending { position });
        ui.update(|w, cx| w.render_frame(cx));
        assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.right.active_tab().unwrap().drop_hint.path()),
            Some(dst.join("folder").to_string_lossy().into_owned()));
        ui.simulate_event(FileDropEvent::Submit { position });
        ui.simulate_event(FileDropEvent::Ended);
        wait_for(&mut ui, |_| {
            std::fs::read(dst.join("folder/os.txt")).is_ok_and(|b| b == b"system drag")
        });
        assert!(!dst.join("os.txt").exists());
        let clip_dir = root.path().join("clip-dir");
        std::fs::create_dir(&clip_dir).unwrap();
        std::fs::write(clip_dir.join("nested"), b"directory from clipboard").unwrap();
        let clip_file = root.path().join("clip-file");
        std::fs::write(&clip_file, b"file from clipboard").unwrap();
        let paste = if cfg!(target_os = "macos") {
            "cmd-v"
        } else {
            "ctrl-v"
        };
        click(&mut ui, "sftp-row-right-0", MouseButton::Left);
        ui.update(|w, cx| {
            cx.write_to_clipboard(ClipboardItem::from(ClipboardEntry::ExternalPaths(
                ExternalPaths(vec![clip_file, clip_dir].into()),
            )));
            w.press(paste, cx);
        });
        wait_for(&mut ui, |u| {
            u.debug_bounds("sftp-clipboard-confirm").is_some()
        });
        ui.update(|_,cx|assert!(matches!(shell.read(cx).sftp_state.active_modal.as_ref(),Some(SftpModalState::ClipboardUpload{directory,paths,..}) if directory == dst.join("folder").to_str().unwrap() && paths.len()==2)));
        click(&mut ui, "sftp-clipboard-cancel", MouseButton::Left);
        assert!(!dst.join("folder/clip-file").exists());
        click(&mut ui, "sftp-row-right-0", MouseButton::Left);
        ui.update(|w, cx| w.press(paste, cx));
        wait_for(&mut ui, |u| {
            u.debug_bounds("sftp-clipboard-confirm").is_some()
        });
        click(&mut ui, "sftp-clipboard-confirm", MouseButton::Left);
        wait_for(&mut ui, |_| {
            std::fs::read(dst.join("folder/clip-dir/nested"))
                .is_ok_and(|v| v == b"directory from clipboard")
        });
        assert_eq!(
            std::fs::read(dst.join("folder/clip-file")).unwrap(),
            b"file from clipboard"
        );
        assert!(ui.update(|_, cx| shell.read(cx).sftp_state.active_modal.is_none()));

        let prefs = ui.update(|_, cx| {
            shell
                .read(cx)
                .settings_runtime
                .as_ref()
                .unwrap()
                .settings()
                .clone()
        });
        let mut disabled = prefs.clone();
        disabled
            .extras
            .insert("hotkeyScheme".into(), "disabled".into());
        ui.update(|_, cx| {
            crate::chrome::sftp::shortcuts::FileShortcuts::publish(Some(&disabled), cx)
        });
        click(&mut ui, "sftp-row-right-0", MouseButton::Left);
        ui.update(|w, cx| w.press(paste, cx));
        assert!(ui.update(|_, cx| shell.read(cx).sftp_state.active_modal.is_none()));
        let mut rebound = prefs.clone();
        rebound.custom_key_bindings.insert(
            "sftp-paste".into(),
            serde_json::from_value(serde_json::json!({
                "mac":"F8","pc":"F8","extra":[{"mac":"⌘ + V","pc":"Ctrl + V"}]
            }))
            .unwrap(),
        );
        ui.update(|w, cx| {
            crate::chrome::sftp::shortcuts::FileShortcuts::publish(Some(&rebound), cx);
            w.press(paste, cx);
        });
        wait_for(&mut ui, |ui| {
            ui.debug_bounds("sftp-clipboard-cancel").is_some()
        });
        click(&mut ui, "sftp-clipboard-cancel", MouseButton::Left);
        for n in 0..160 {
            std::fs::write(src.join(format!("long-{n:03}")), b"").unwrap();
        }
        click(&mut ui, "sftp-refresh-left", MouseButton::Left);
        wait_for(&mut ui, |u| {
            u.update(|_, cx| {
                let s = &shell.read(cx).sftp_state;
                let tab = s.left.active_tab().unwrap();
                s.visible_entries_for_tab(tab, &tab.current_path).len() == 161
            })
        });
        assert!(ui.debug_bounds("sftp-row-left-160").is_none());
        let list_bounds = ui.debug_bounds("sftp-file-list-left").unwrap();
        let position = list_bounds.center();
        for _ in 0..20 {
            ui.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-560.))),
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds("sftp-row-left-160").is_some_and(|row| list_bounds.contains(&row.center())) {
                break;
            }
        }
        assert!(ui.debug_bounds("sftp-row-left-160").is_some_and(|row| list_bounds.contains(&row.center())));
        assert!(ui.debug_bounds("sftp-row-left-0").is_none());
        click(&mut ui, "sftp-row-left-160", MouseButton::Left);
        ui.update(|w, cx| w.press("f", cx));
        ui.update(|_, cx| {
            assert_eq!(
                shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left),
                [src.join("from-pane.txt ").to_str().unwrap()],
                "typeahead selects the first real file before revealing it"
            );
        });
        wait_for(&mut ui, |u| u.debug_bounds("sftp-row-left-0").is_some());
        ui.update(|w, cx| w.press("r", cx));
        ui.update(|_, cx| {
            assert_eq!(
                shell.read(cx).sftp_state.selected_paths(SftpPaneSide::Left),
                [src.join("from-pane.txt ").to_str().unwrap()]
            )
        });
        click(&mut ui, "sftp-col-name-left", MouseButton::Left);
        wait_for(&mut ui, |u| u.debug_bounds("sftp-row-left-160").is_some());
        assert!(ui.debug_bounds("sftp-row-left-0").is_none());
        for _ in 0..20 {
            ui.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(560.))),
                ..Default::default()
            });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds("sftp-row-left-0").is_some() {
                break;
            }
        }
        std::fs::write(src.join("zz-added"), b"new listing").unwrap();
        click(&mut ui, "sftp-refresh-left", MouseButton::Left);
        wait_for(&mut ui, |u| {
            u.update(|_, cx| {
                let s = &shell.read(cx).sftp_state;
                let tab = s.left.active_tab().unwrap();
                s.visible_entries_for_tab(tab, &tab.current_path).len() == 162
            })
        });
        assert!(
            ui.debug_bounds("sftp-row-left-0").is_some(),
            "a refreshed listing keeps the scroll position"
        );
        assert!(ui.debug_bounds("sftp-row-left-161").is_none());
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn pane_disconnect_dirty_guard_and_tree_status_rows_and_menus() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = crate::shell::ui_test_support::window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.select_tab(SFTP_TAB_ID.into(), w, cx);
                let host = HostEntry {
                    group: None,
                    companion_rdp: false,
                    companion_vnc: false,
                    vault_index: 0,
                    notes: None,
                    avatar: None,
                    id: "srv-1".into(),
                    label: "Server 1".into(),
                    hostname: "10.0.0.10".into(),
                    username: "root".into(),
                    port: 22,
                    distro: String::new(),
                    protocol: HostProtocol::Ssh,
                    domain: None,
                    local_shell_name: None,
                    tags: Vec::new(),
                    created_at: 0,
                };
                s.sftp_state.apply(SftpAction::OpenHostTab {
                    side: SftpPaneSide::Right,
                    host,
                });
                let tab = s.sftp_state.right.active_tab_mut().unwrap();
                tab.fs_key = "host:srv-1#live".into();
                tab.connection_status = crate::chrome::sftp::SftpConnectionStatus::Connected;
                tab.current_path = "/srv".into();
                tab.view_mode = crate::chrome::sftp::state::SftpViewMode::Tree;
                let dir_entry = crate::chrome::sftp::state::SftpFileEntry {
                    name: "busy_dir".into(),
                    kind: crate::chrome::sftp::state::SftpEntryKind::Directory,
                    size: 0,
                    modified_ts: 1,
                    modified_label: "now".into(),
                    mode: 0o755,
                    owner: "root".into(),
                    group: "root".into(),
                    symlink_target: None,
                    hidden: false,
                    symlink_is_dir: false,
                };
                let file_entry = crate::chrome::sftp::state::SftpFileEntry {
                    name: "app.conf".into(),
                    kind: crate::chrome::sftp::state::SftpEntryKind::File,
                    size: 42,
                    modified_ts: 1,
                    modified_label: "now".into(),
                    mode: 0o644,
                    owner: "root".into(),
                    group: "root".into(),
                    symlink_target: None,
                    hidden: false,
                    symlink_is_dir: false,
                };
                s.sftp_state.set_directory_entries(
                    "host:srv-1#live",
                    "/srv",
                    vec![dir_entry, file_entry],
                );
                let tab = s.sftp_state.right.active_tab_mut().unwrap();
                tab.expanded_tree_paths.insert("/srv/busy_dir".into());
                tab.loading_tree_paths.insert("/srv/busy_dir".into());

                let owner_tab_id = tab.id.clone();
                let snapshot = crate::chrome::editor::save_coordinator::TextEditorModalSnapshot {
                    file_name: "app.conf".into(),
                    baseline_content: "original".into(),
                    content: "original".into(),
                    language_id: "ini".into(),
                    word_wrap: false,
                    view_state: None,
                };
                let editor_id = s
                    .editor_state
                    .promote_snapshot_to_tab(
                        "host:srv-1#live".into(),
                        owner_tab_id,
                        "srv-1".into(),
                        "Server 1".into(),
                        "/srv/app.conf".into(),
                        "UTF-8".into(),
                        Default::default(),
                        false,
                        snapshot,
                        crate::chrome::editor::EditorTabPlacement::Tab,
                    )
                    .unwrap();
                s.editor_state
                    .apply(crate::chrome::editor::EditorAction::UpdateContent {
                        tab_id: editor_id,
                        content: "unsaved edits".into(),
                    });
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        // Inline tree loading row is rendered at child indent (`sftp-819`).
        assert!(ui.debug_bounds("sftp-tree-loading-right-/srv/busy_dir").is_some());

        // Switching to tree error renders inline error row (`sftp-820`).
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let tab = s.sftp_state.right.active_tab_mut().unwrap();
                tab.loading_tree_paths.remove("/srv/busy_dir");
                tab.error_tree_paths.insert("/srv/busy_dir".into());
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sftp-tree-error-right-/srv/busy_dir").is_some());

        // Disconnect button opens dirty-editor prompt and Cancel leaves the SFTP connection intact (`sftp-721`, `726`).
        let right_tab_id = ui.update(|_, cx| shell.read(cx).sftp_state.right.active_tab_id.clone());
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::DisconnectTab {
                        side: SftpPaneSide::Right,
                        tab_id: right_tab_id.clone(),
                    },
                    cx,
                );
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.update(|_, cx| shell.read(cx).editor_state.unsaved_prompt.is_open()));
        assert!(ui.update(|_, cx| !shell.read(cx).sftp_state.right.active_tab().unwrap().is_disconnected_placeholder()));

        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_editor_action(
                    crate::chrome::editor::EditorAction::ResolveUnsavedPrompt(
                        crate::chrome::editor::UnsavedChoice::Cancel,
                    ),
                    cx,
                );
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.update(|_, cx| {
            let s = shell.read(cx);
            s.editor_close_owner.is_none()
                && !s.sftp_state.right.active_tab().unwrap().is_disconnected_placeholder()
        }));

        // Re-trigger Disconnect and Discard -> keeps tab open as "New Tab" placeholder (`sftp-721`).
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::DisconnectTab {
                        side: SftpPaneSide::Right,
                        tab_id: right_tab_id.clone(),
                    },
                    cx,
                );
            });
        });
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_editor_action(
                    crate::chrome::editor::EditorAction::ResolveUnsavedPrompt(
                        crate::chrome::editor::UnsavedChoice::Discard,
                    ),
                    cx,
                );
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.update(|_, cx| {
            let tab = shell.read(cx).sftp_state.right.active_tab().unwrap();
            tab.id == right_tab_id && tab.is_disconnected_placeholder() && tab.label == "New Tab"
        }));
        app.quit();
    }

    #[::core::prelude::v1::test]
    fn side_panel_isolates_per_tab_state_and_renders_two_row_sftp_and_queue() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = crate::shell::ui_test_support::window(root.path());
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                // Open two local tabs cleanly and verify History + Scripts state isolate per tab.
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                s.on_new_local_shell_action(&NewLocalShellAction, w, cx);
                assert_eq!(s.tabs.len(), 2);
            });
        });
        wait_for(&mut ui, |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.tabs.len() == 2
                    && s.tabs.iter().all(|tab| {
                        s.workspace_controller
                            .focused_session_id(&tab.id, cx)
                            .and_then(|sid| s.workspace_controller.sessions.get_session(&sid))
                            .is_some_and(|ent| {
                                ent.read(cx).status == netcatty_terminal::SessionStatus::Connected
                            })
                    })
            })
        });
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tab_a = s.tabs[0].id.clone();
                let tab_b = s.tabs[1].id.clone();

                s.set_active_tab_id(tab_a.clone());
                s.handle_side_panel_action(
                    crate::chrome::side_panel::state::SidePanelAction::OpenTool(
                        crate::chrome::side_panel::state::SidePanelTool::History,
                    ),
                    w,
                    cx,
                );
                s.sync_history_panel(w, cx);
                s.handle_side_panel_action(
                    crate::chrome::side_panel::state::SidePanelAction::HistorySetSearch(
                        "ls -la".into(),
                    ),
                    w,
                    cx,
                );
                s.sync_history_panel(w, cx);
                s.sync_script_library();
                s.sync_side_panel_live_snapshot(cx);

                s.set_active_tab_id(tab_b.clone());
                s.handle_side_panel_action(
                    crate::chrome::side_panel::state::SidePanelAction::OpenTool(
                        crate::chrome::side_panel::state::SidePanelTool::History,
                    ),
                    w,
                    cx,
                );
                s.sync_history_panel(w, cx);
                assert_eq!(s.side_panel_state.history.search_query, "");
                s.handle_side_panel_action(
                    crate::chrome::side_panel::state::SidePanelAction::HistorySetSearch(
                        "pwd".into(),
                    ),
                    w,
                    cx,
                );

                // Switching back to tab_a restores its History search query.
                s.set_active_tab_id(tab_a.clone());
                s.sync_history_panel(w, cx);
                assert_eq!(s.side_panel_state.history.search_query, "ls -la");

                // Open SFTP side panel + seed a transfer for its local session to verify 2-row toolbar + embedded queue (`sftp-183`).
                s.handle_side_panel_action(
                    crate::chrome::side_panel::state::SidePanelAction::OpenTool(
                        crate::chrome::side_panel::state::SidePanelTool::Sftp,
                    ),
                    w,
                    cx,
                );
                s.sync_sidebar_files(cx);
                let active_sid = s.sidebar_files.active.clone().unwrap();
                let active_key = s.sidebar_files.tabs[&active_sid].key.clone();
                let active_host_id = s.sidebar_files.tabs[&active_sid].host_id.clone();
                s.sftp_state.transfer_queue_height = 380.;
                s.sftp_state.transfers.push(crate::chrome::sftp::state::SftpTransferItem {
                    id: "sp-tx-1".into(),
                    file_name: "deploy.tar.gz".into(),
                    source_path: "/tmp/deploy.tar.gz".into(),
                    target_path: "/srv/deploy.tar.gz".into(),
                    source_label: "Local".into(),
                    target_label: "Local".into(),
                    direction: crate::chrome::sftp::state::SftpTransferDirection::Upload,
                    status: crate::chrome::sftp::state::SftpTransferStatus::Completed,
                    transferred_bytes: 1024,
                    total_bytes: 1024,
                    speed_bytes_per_sec: 0,
                    error: None,
                    details: crate::chrome::sftp::state::TransferDetails {
                        target_connection_id: Some(active_key),
                        target_host_id: Some(active_host_id),
                        ..Default::default()
                    },
                });
            });
        });
        ui.update(|w, cx| w.render_frame(cx));
        ui.update(|w, cx| {
            w.simulate_next_frame(cx);
            w.render_frame(cx);
        });
        // Other tabs do not make a single terminal a multi-pane workspace.
        for id in [
            "sp-sftp-host-header",
            "sp-sftp-host-avatar",
            "sp-sftp-host-details",
            "sp-sftp-host-switcher",
        ] {
            assert!(ui.debug_bounds(id).is_none(), "{id} in a single pane");
        }
        assert!(ui.debug_bounds("sp-sftp-path-bar").is_some());
        for (height, expected) in [(501., 300.), (900., 380.)] {
            ui.simulate_resize(gpui_kit::size(px(1250.), px(height)));
            ui.update(|w, cx| w.render_frame(cx));
            let queue = ui.debug_bounds("sp-sftp-transfer-queue").unwrap();
            assert_eq!(queue.size.height, px(expected));
            assert_eq!(queue.bottom(), ui.debug_bounds("sp-sftp-root").unwrap().bottom());
            assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.transfer_queue_height), 380.);
        }

        click(&mut ui, "sp-toolbar-magnify", MouseButton::Left);
        ui.update(|w, cx| w.render_frame(cx));
        let card = ui.debug_bounds("sp-magnified-card").unwrap();
        if cfg!(target_os = "macos") {
            assert!(card.top() >= px(36.), "window controls must remain clear");
        }
        assert!(ui.debug_bounds("sp-sftp-host-header").is_none());
        click(&mut ui, "sp-magnified-restore", MouseButton::Left);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| s.on_split_action(true, cx));
            w.activate_window();
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sp-magnified-card").is_none());
        let header = ui.debug_bounds("sp-sftp-host-header").unwrap();
        let avatar = ui.debug_bounds("sp-sftp-host-avatar").unwrap();
        let details = ui.debug_bounds("sp-sftp-host-details").unwrap();
        assert_eq!(header.size.height, px(32.));
        assert_eq!(avatar.left() - header.left(), px(12.));
        assert_eq!(avatar.size, gpui_kit::size(px(20.), px(20.)));
        assert_eq!(details.left() - avatar.right(), px(8.));
        assert_eq!(details.size.height, px(20.));
        assert_eq!(details.center().y, avatar.center().y);
        let label = ui.debug_bounds("sp-sftp-host-label").unwrap();
        let endpoint = ui.debug_bounds("sp-sftp-host-endpoint").unwrap();
        assert!(label.size.width > px(0.) && endpoint.size.width > px(0.));
        assert!(label.left() >= details.left() && label.right() <= endpoint.left());
        assert!(endpoint.left() < details.right());
        assert_eq!(label.center().y, endpoint.center().y);
        let switcher = ui.debug_bounds("sp-sftp-host-switcher").unwrap();
        assert!(details.right() <= switcher.left());
        ui.simulate_mouse_move(switcher.center(), None, Default::default());
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sp-sftp-host-tooltip").is_none());
        ui.simulate_mouse_move(details.center(), None, Default::default());
        crate::shell::ui_test_support::wait(&mut ui, "SFTP host details tooltip", |ui| {
            ui.debug_bounds("sp-sftp-host-tooltip").is_some()
        });
        // Toggle host picker inside SFTP side panel (`sidepanel-141`).
        click(&mut ui, "sp-sftp-host-switcher", MouseButton::Left);
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("sp-sftp-host-picker-menu").is_some());

        // Closing tab_b prunes stale side panel / command history / script entries (`04c-003..005`).
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let tab_b = s.tabs[1].id.clone();
                s.close_tab(&tab_b, cx);
                assert!(!s.side_panel_state.tab_layouts.contains_key(&tab_b));
            });
        });
        app.quit();
    }
}

#[cfg(feature = "ui-tests")]
#[::core::prelude::v1::test]
fn download_location_settings_browse_cancel_and_reset() {
    use crate::shell::ui_test_support::{offline_window, scroll_click};
    use gpui_kit::test::TestWindowExt;
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    scroll_click(&mut ui, "settings-tab-file-associations");
    scroll_click(&mut ui, "sftp-download-dir-browse");
    assert!(app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|opts| {
        assert!(opts.directories && !opts.files && !opts.multiple);
        Some(vec![dir.path().to_owned()])
    });
    ui.run_until_parked();
    let saved = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap()
        .settings().extras["sftpExtras"]["downloadDir"].clone();
    assert_eq!(saved(), dir.path().to_str().unwrap());
    scroll_click(&mut ui, "sftp-download-dir-browse");
    app.simulate_path_prompt_response(|_| None);
    ui.run_until_parked();
    assert_eq!(saved(), dir.path().to_str().unwrap());
    scroll_click(&mut ui, "sftp-download-dir-reset");
    ui.run_until_parked();
    assert_eq!(saved(), "");
}
