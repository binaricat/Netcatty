use super::shortcut_tests::{mouse, mouse_with_modifiers};
use super::*;
use crate::chrome::sftp::state::SftpModalState;

fn setup(
    tree: bool,
) -> (
    tempfile::TempDir,
    TestAppContext,
    Entity<NetcattyShell>,
    VisualTestContext,
) {
    let dir = tempfile::tempdir().unwrap();
    for side in ["source", "target"] {
        let root = dir.path().join(side);
        fs::create_dir_all(&root).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(root.join(name), side).unwrap();
        }
    }
    let (app, shell, ui) = fixture(dir.path(), tree);
    (dir, app, shell, ui)
}

#[::core::prelude::v1::test]
fn reverse_selection_copy_conflicts_follow_click_order_for_list_and_tree() {
    for tree in [false, true] {
        let (root, _app, shell, mut ui) = setup(tree);
        click(&mut ui, "sftp-row-left-4");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        mouse(&mut ui, "sftp-row-left-4", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-tx-left");
        let pending = |ui: &mut VisualTestContext| {
            ui.read(|cx| match shell.read(cx).sftp_state.visible_modal() {
                Some(SftpModalState::Conflict { items, .. }) => Some(items[0].file_name.clone()),
                _ => None,
            })
        };
        wait(&mut ui, "first name conflict", |ui| {
            ui.debug_bounds("sftp-conflict-skip").is_some()
        });
        assert_eq!(pending(&mut ui).as_deref(), Some("report.txt"));
        click(&mut ui, "sftp-conflict-skip");
        wait(&mut ui, "second name conflict", |ui| {
            pending(ui).as_deref() == Some("a.txt")
        });
        click(&mut ui, "sftp-conflict-overwrite");
        wait(&mut ui, "second item was replaced", |_| {
            fs::read(root.path().join("target/a.txt")).is_ok_and(|v| v == b"source")
        });
        assert_eq!(
            fs::read(root.path().join("target/report.txt")).unwrap(),
            b"target"
        );
        assert_eq!(
            fs::read(root.path().join("source/report.txt")).unwrap(),
            b"source"
        );
    }
}

#[::core::prelude::v1::test]
fn list_shift_click_uses_mouse_index_after_sort_and_resets_on_clear() {
    let (_root, _app, shell, mut ui) = setup(false);
    let selected = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .selected_names
                .iter()
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    let shift = |ui: &mut VisualTestContext, id| {
        mouse_with_modifiers(
            ui,
            id,
            MouseButton::Left,
            Modifiers {
                shift: true,
                ..Default::default()
            },
        )
    };
    click(&mut ui, "sftp-row-left-1");
    click(&mut ui, "sftp-col-name-left");
    shift(&mut ui, "sftp-row-left-3");
    assert_eq!(selected(&mut ui), ["report.txt", "c.txt", "b.txt"]);
    click(&mut ui, "sftp-file-list-left");
    assert!(selected(&mut ui).is_empty());
    click(&mut ui, "sftp-row-left-2");
    mouse(&mut ui, "sftp-row-left-2", MouseButton::Left, true);
    ui.simulate_keystrokes("down");
    shift(&mut ui, "sftp-row-left-4");
    assert_eq!(selected(&mut ui), ["a.txt"]);
}

#[::core::prelude::v1::test]
fn delete_confirmation_uses_click_order_but_never_an_unselected_neighbor() {
    for tree in [false, true] {
        let (root, _app, shell, mut ui) = setup(tree);
        click(&mut ui, "sftp-row-left-4");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        for (row, expected) in [
            ("sftp-row-left-1", vec!["report.txt", "a.txt"]),
            ("sftp-row-left-2", vec!["b.txt"]),
        ] {
            mouse(&mut ui, row, MouseButton::Right, false);
            click(&mut ui, "sftp-ctx-delete-left");
            ui.read(|cx| {
                let Some(SftpModalState::DeleteConfirm { targets, .. }) =
                    shell.read(cx).sftp_state.visible_modal()
                else {
                    panic!("missing confirmation")
                };
                let expected = expected
                    .iter()
                    .map(|name| {
                        root.path()
                            .join("source")
                            .join(name)
                            .to_str()
                            .unwrap()
                            .to_owned()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(targets, &expected);
            });
            ui.update(|w, cx| w.press("escape", cx));
            assert!(ui.read(|cx| shell.read(cx).sftp_state.visible_modal().is_none()));
        }
        for name in ["a.txt", "b.txt", "report.txt"] {
            assert_eq!(
                fs::read(root.path().join("source").join(name)).unwrap(),
                b"source"
            );
        }
    }
}

fn hidden_files_reveal(tree: bool, count: usize) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    for i in 0..count {
        fs::create_dir_all(source.join(format!(".folder{i}"))).unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), tree);
    ui.simulate_resize(size(px(1800.), px(900.)));
    let showing = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell
                .read(cx)
                .sftp_state
                .left
                .active_tab()
                .unwrap()
                .show_hidden
        })
    };
    if showing(&mut ui) {
        click(&mut ui, "sftp-hidden-left");
    }
    click(&mut ui, "sftp-row-left-1");
    click(&mut ui, "sftp-hidden-left");
    assert!(showing(&mut ui));
    ui.run_until_parked();
    let list = ui.debug_bounds("sftp-file-list-left").unwrap();
    let id = match count {
        80 => "sftp-row-left-81",
        40 => "sftp-row-left-41",
        _ => unreachable!(),
    };
    let row = ui.debug_bounds(id);
    assert!(
        row.is_some_and(|b| b.top() >= list.top() && b.bottom() <= list.bottom() + px(1.)),
        "report.txt in tree={tree}, count={count}: row {row:?} outside viewport {list:?}"
    );
    ui.read(|cx| {
        let paths = shell.read(cx).sftp_state.selected_paths(Left);
        assert_eq!(paths, [source.join("report.txt").to_str().unwrap()]);
    });
}

#[::core::prelude::v1::test]
fn hidden_files_keep_list_selection_visible() {
    for count in [80, 40] {
        hidden_files_reveal(false, count);
    }
}

#[::core::prelude::v1::test]
fn hidden_files_keep_tree_selection_visible() {
    for count in [80, 40] {
        hidden_files_reveal(true, count);
    }
}

#[::core::prelude::v1::test]
fn tree_loading_indicator_selects_without_cancelling_the_expanded_request() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    for i in 0..47 {
        fs::create_dir_all(source.join(format!("dir{i}"))).unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let path = source.join("dir0").to_str().unwrap().to_owned();
    let request = uuid::Uuid::new_v4();
    assert!(ui.debug_bounds("sftp-tree-virtual-left").is_none());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.expanded_tree_paths.insert(path.clone());
            tab.loading_tree_paths.insert(path.clone());
            tab.tree_requests.insert(path.clone(), request);
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("sftp-tree-virtual-left").is_some());
    let loading = ui.debug_bounds(Box::leak(format!("sftp-tree-loading-left-{path}").into_boxed_str())).unwrap();
    let row = ui.debug_bounds("sftp-row-left-0").unwrap();
    assert_eq!(loading.size.height, px(28.));
    assert_eq!(loading.top(), row.bottom());
    click(&mut ui, "sftp-tree-exp-left-0");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert!(tab.expanded_tree_paths.contains(&path));
        assert_eq!(tab.tree_requests.get(&path), Some(&request));
        assert_eq!(state.selected_paths(Left), [path.clone()]);
    });
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.tree_requests.remove(&path);
            tab.loading_tree_paths.remove(&path);
            tab.error_tree_paths.insert(path.clone());
            cx.notify();
        });
        w.render_frame(cx);
    });
    let error = ui.debug_bounds(Box::leak(format!("sftp-tree-error-left-{path}").into_boxed_str())).unwrap();
    assert_eq!(error, loading);
    click(&mut ui, "sftp-tree-exp-left-0");
    assert!(ui.debug_bounds("sftp-tree-virtual-left").is_none());
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(!tab.expanded_tree_paths.contains(&path));
    });
}

#[::core::prelude::v1::test]
fn tree_keyboard_reveal_counts_error_row_at_virtualization_boundary() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    for i in 0..47 {
        fs::create_dir_all(source.join(format!("dir{i}"))).unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), true);
    // Parent + 48 folders + report = 50. One failed expansion requires the
    // virtual list's handle at 51, without adding another keyboard stop.
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            let path = source.join("dir0").to_str().unwrap().to_owned();
            tab.expanded_tree_paths.insert(path.clone());
            tab.error_tree_paths.insert(path);
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-row-left-1");
    ui.simulate_keystrokes("r");
    ui.run_until_parked();
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).sftp_state.selected_paths(Left),
            [source.join("report.txt").to_str().unwrap()]
        );
    });
    let list = ui.debug_bounds("sftp-file-list-left").unwrap();
    let row = ui.debug_bounds("sftp-row-left-48").unwrap();
    assert!(row.top() >= list.top() && row.bottom() <= list.bottom() + px(1.));
}

#[::core::prelude::v1::test]
fn delete_session_lost_or_reused_key_requires_a_fresh_confirmation() {
    use netcatty_transport::sftp::LocalFsSession;
    use std::sync::Arc;
    for replace in [false, true] {
        let (root, _app, shell, mut ui) = setup(true);
        let key = "host:isolated-delete-test";
        let source = root.path().join("source");
        let ctrl = ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let ctrl = s.sftp_controller.clone();
                ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
                let path = source.to_str().unwrap();
                let entries = TokioRuntime::handle(cx)
                    .block_on(ctrl.list_dir(key, path))
                    .unwrap();
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                tab.fs_key = key.into();
                tab.is_local = false;
                s.sftp_state.set_directory_entries(key, path, entries);
                cx.notify();
                ctrl
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        let open = |ui: &mut VisualTestContext| {
            click(ui, "sftp-row-left-4");
            mouse(ui, "sftp-row-left-1", MouseButton::Left, true);
            mouse(ui, "sftp-row-left-1", MouseButton::Right, false);
            click(ui, "sftp-ctx-delete-left");
            assert!(
                ui.read(|cx| matches!(&shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::DeleteConfirm{targets,..}) if targets.len()==2))
            );
        };
        open(&mut ui);
        // A different handle can have the very same endpoint, key and listing.
        // Keep the old one alive so an upgrade-only check cannot pass the test.
        let _old = ctrl.take_session(key).unwrap();
        if replace {
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
        }
        click(&mut ui, "sftp-delete-confirm");
        assert!(ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()));
        for name in ["report.txt", "a.txt", "b.txt"] {
            assert_eq!(fs::read(source.join(name)).unwrap(), b"source");
        }
        if !replace {
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
        }
        open(&mut ui);
        click(&mut ui, "sftp-delete-confirm");
        wait(
            &mut ui,
            "fresh confirmation deletes only selected files",
            |ui| ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()),
        );
        assert!(!source.join("a.txt").exists());
        assert!(!source.join("report.txt").exists());
        assert_eq!(fs::read(source.join("b.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn delete_session_closed_channel_dismisses_retry_without_sending_remove() {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    app.background_executor.allow_parking();
    let (ctrl, runtime) = ui.read(|cx| {
        (
            shell.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    let directory = std::sync::Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    directory
        .lock()
        .files
        .insert("/lab/a".into(), b"keep".to_vec());
    let key = "host:delete-disconnected";
    runtime.block_on(Target::for_delete(directory.clone()).connect(&ctrl, key));
    let listing = runtime.block_on(ctrl.list_dir(key, "/lab")).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.navigate_to("/lab");
            tab.confirm_directory();
            s.sftp_state.set_directory_entries(key, "/lab", listing);
            s.handle_sftp_action(
                SftpAction::OpenDeleteConfirm {
                    side: Left,
                    targets: vec!["a".into()],
                },
                cx,
            );
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "delete confirmation", |ui| {
        ui.debug_bounds("sftp-delete-confirm").is_some()
    });
    // The channel is closed but still registered, so failure is reported by LSTAT.
    runtime
        .block_on(ctrl.session(key).unwrap().close())
        .unwrap();
    click(&mut ui, "sftp-delete-confirm");
    wait(&mut ui, "expired confirmation", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    let peer = directory.lock();
    assert_eq!(peer.files["/lab/a"], b"keep");
    assert!(peer.removes.is_empty());
}

#[::core::prelude::v1::test]
fn row_menu_dismissal_keeps_selection_and_shift_anchor_in_list_and_tree() {
    for tree in [false, true] {
        let (root, _app, shell, mut ui) = setup(tree);
        let paths = |names: &[&str]| {
            names.iter().map(|name| {
                root.path().join("source").join(name).to_str().unwrap().to_owned()
            }).collect::<Vec<_>>()
        };
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.action_paths(Left))
        };
        click(&mut ui, "sftp-row-left-4");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        let before = paths(&["report.txt", "a.txt"]);
        assert_eq!(selected(&mut ui), before);

        // Right-clicking a directory in the other pane must not clear this selection.
        for row in ["sftp-row-right-0", "sftp-row-left-0"] {
            mouse(&mut ui, row, MouseButton::Right, false);
            assert!(ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_some()));
            assert_eq!(selected(&mut ui), before);
            ui.simulate_keystrokes("escape");
            wait(&mut ui, "menu dismissed", |ui| {
                ui.read(|cx| shell.read(cx).sftp_state.active_popover.is_none())
            });
            assert_eq!(selected(&mut ui), before);
        }

        mouse_with_modifiers(&mut ui, "sftp-row-left-3", MouseButton::Left, Modifiers {
            shift: true,
            ..Default::default()
        });
        assert_eq!(selected(&mut ui), paths(&["a.txt", "b.txt", "c.txt"]));
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-delete-left");
        ui.read(|cx| {
            let Some(SftpModalState::DeleteConfirm { targets, .. }) =
                shell.read(cx).sftp_state.visible_modal()
            else {
                panic!("missing confirmation for the clicked directory")
            };
            assert_eq!(targets, &paths(&["folder"]));
        });
        ui.update(|w, cx| w.press("escape", cx));
        assert_eq!(selected(&mut ui), paths(&["a.txt", "b.txt", "c.txt"]));
        assert!(root.path().join("source/folder").is_dir());
    }
}

#[::core::prelude::v1::test]
fn arrows_preserve_last_mouse_origin_for_shift_click_in_list_and_tree() {
    for tree in [false, true] {
        let (root, _app, shell, mut ui) = setup(tree);
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left))
        };
        let source = root.path().join("source");
        let path = |name: &str| source.join(name).to_str().unwrap().to_owned();
        click(&mut ui, "sftp-row-left-1");
        ui.simulate_keystrokes("down shift-down shift-down");
        assert_eq!(selected(&mut ui), [path("b.txt"), path("c.txt"), path("report.txt")]);
        mouse_with_modifiers(&mut ui, "sftp-row-left-3", MouseButton::Left, Modifiers {
            shift: true,
            ..Default::default()
        });
        // In Electron the window capture listener handles arrows before
        // the tree container. The mouse anchor is still a.txt, not report.txt.
        assert_eq!(selected(&mut ui), [path("a.txt"), path("b.txt"), path("c.txt")]);

        // A Shift-click itself advances the tree's mouse anchor. The list
        // keeps the initial mouse index until another non-range click.
        ui.simulate_keystrokes("up");
        mouse_with_modifiers(&mut ui, "sftp-row-left-4", MouseButton::Left, Modifiers {
            shift: true,
            ..Default::default()
        });
        if tree {
            assert_eq!(selected(&mut ui), [path("c.txt"), path("report.txt")]);
        } else {
            assert_eq!(selected(&mut ui), [path("a.txt"), path("b.txt"), path("c.txt"), path("report.txt")]);
        }
    }
}

#[::core::prelude::v1::test]
fn duplicate_pins_both_selected_files_before_the_first_background_poll() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::chrome::sftp::state::FileMenuCommand;
    use netcatty_transport::sftp::LocalFsSession;
    use std::sync::Arc;

    let (root, _app, shell, mut ui) = setup(false);
    let source = root.path().join("source");
    let key = "host:duplicate-before-poll";
    let path = source.to_str().unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let ctrl = s.sftp_controller.clone();
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
            let entries = TokioRuntime::handle(cx).block_on(ctrl.list_dir(key, path)).unwrap();
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.selected_names = ["b.txt".to_owned(), "a.txt".to_owned()].into_iter().collect();
            s.sftp_state.set_directory_entries(key, path, entries);
            s.handle_sftp_action(SftpAction::FileMenu {
                side: Left,
                command: FileMenuCommand::Duplicate,
                target: source.join("b.txt").to_string_lossy().into_owned(),
            }, cx);
            // Replace the handle before the foreground executor can enqueue the work.
            ctrl.take_session(key).unwrap();
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
        })
    });
    wait(&mut ui, "duplicate refused after reconnect", |_| {
        ToastHub::global().snapshot().iter().any(|notice| {
            notice.kind == ToastKind::Error
                && notice.message.contains("endpoints have changed")
                && notice.message.contains("a.txt")
                && notice.message.contains("b.txt")
        })
    });
    for name in ["a", "b"] {
        assert!(!source.join(format!("{name} (copy).txt")).exists());
    }
}

#[::core::prelude::v1::test]
fn tree_duplicate_keeps_a_selected_descendant_alongside_its_parent() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let source = root.path().join("source");
    fs::write(source.join("folder/note.txt"), b"nested").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.action_paths(Left).len(), 2));
    click(&mut ui, "sftp-ctx-duplicate-left");
    let folder_copy = source.join("folder (copy)/note.txt");
    let file_copy = source.join("folder/note (copy).txt");
    wait(&mut ui, "both copies beside their originals", |_| {
        [&folder_copy, &file_copy].iter().all(|path| {
            fs::read(path).is_ok_and(|bytes| bytes == b"nested")
        })
    });
    assert!(!source.join("report (copy).txt").exists());
}

#[::core::prelude::v1::test]
fn tree_directory_menu_closes_on_expand_collapse_and_missing_transfer_destination() {
    let (root, _app, shell, mut ui) = setup(true);
    let source = root.path().join("source");
    let folder = source.join("folder");
    fs::write(folder.join("child.txt"), "nested").unwrap();
    click(&mut ui, "sftp-row-left-1");
    for expanded in [true, false] {
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-open-left");
        ui.read(|cx| assert!(shell.read(cx).sftp_state.active_popover.is_none()));
        wait(&mut ui, "folder contents toggled", |ui| {
            ui.debug_bounds("sftp-row-left-5").is_some() == expanded
        });
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            assert_eq!(tab.current_path, source.to_str().unwrap());
            assert_eq!(tab.expanded_tree_paths.contains(folder.to_str().unwrap()), expanded);
            assert_eq!(state.selected_paths(Left), [source.join("a.txt").to_str().unwrap()]);
        });
    }
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab_id = s.sftp_state.right.active_tab_id.clone();
            s.handle_sftp_action(SftpAction::CloseTab { side: Right, tab_id }, cx);
        });
        w.render_frame(cx);
    });
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    use crate::chrome::overlays::{ToastHub, ToastKind};
    let before = ToastHub::global().snapshot();
    click(&mut ui, "sftp-ctx-tx-left");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.active_popover.is_none());
        assert!(state.transfers.is_empty());
        let expected = crate::chrome::i18n::Messages::current(cx).text("sftp.copyToOtherPane.unavailable");
        assert!(ToastHub::global().snapshot().iter().any(|item| {
            item.kind == ToastKind::Info && item.title.as_deref() == Some("SFTP")
                && item.message == expected && !before.iter().any(|t| t.id == item.id)
        }));
    });
    assert_eq!(fs::read(folder.join("child.txt")).unwrap(), b"nested");
}

#[::core::prelude::v1::test]
fn delete_confirmation_clears_previous_list_selection_only_after_success() {
    for tree in [false, true] {
        let (root, _app, shell, mut ui) = setup(tree);
        ui.update(|_, cx| cx.set_global(netcatty_ui::i18n::Messages::for_locale("zh-CN")));
        click(&mut ui, "sftp-row-left-1");
        mouse(&mut ui, "sftp-row-left-3", MouseButton::Left, true);
        let selection = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.action_paths(Left))
        };
        let before = selection(&mut ui);
        assert_eq!(before.len(), 2);
        let open = |ui: &mut VisualTestContext, row| {
            mouse(ui, row, MouseButton::Right, false);
            click(ui, "sftp-ctx-delete-left");
            wait(ui, "delete dialog visible", |ui| {
                ui.debug_bounds("sftp-delete-confirm").is_some()
            });
            let dialog = ui.debug_bounds("sftp-delete-confirm-dialog").unwrap();
            assert_eq!(dialog.size.width, px(384.));
            let host = ui.debug_bounds("sftp-delete-host").unwrap();
            let path = ui.debug_bounds("sftp-delete-path").unwrap();
            assert!(host.bottom() < path.top());
        };
        open(&mut ui, "sftp-row-left-1");
        let list = ui.debug_bounds("sftp-delete-target-list").unwrap();
        assert_eq!(list.size.height, px(44.));
        assert!(ui.debug_bounds("sftp-delete-target-1").is_some());
        click(&mut ui, "sftp-delete-cancel");
        assert_eq!(selection(&mut ui), before);

        open(&mut ui, "sftp-row-left-0");
        assert!(ui.debug_bounds("sftp-delete-target-list").is_none());
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "folder deletion completed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert!(!root.path().join("source/folder").exists());
        assert!(root.path().join("target/folder").is_dir());
        for name in ["a.txt", "b.txt", "c.txt", "report.txt"] {
            assert_eq!(fs::read(root.path().join("source").join(name)).unwrap(), b"source");
        }
        if tree {
            assert_eq!(selection(&mut ui), before);
        } else {
            assert!(selection(&mut ui).is_empty());
        }
    }
}

#[::core::prelude::v1::test]
fn delete_confirmation_scrolls_large_batches_and_escape_preserves_every_file() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("source");
    fs::create_dir(&dir).unwrap();
    for i in 0..20 {
        fs::write(dir.join(format!("item-{i}.txt")), b"keep").unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-row-left-1");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| s.handle_sftp_action(SftpAction::SelectAllVisible(Left), cx));
        w.render_frame(cx);
    });
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-delete-left");
    wait(&mut ui, "delete list ready", |ui| ui.debug_bounds("sftp-delete-target-0").is_some());
    let list = ui.debug_bounds("sftp-delete-target-list").unwrap();
    assert_eq!(list.size.height, px(128.));
    let confirm = ui.debug_bounds("sftp-delete-confirm").unwrap();
    assert!(confirm.top() >= list.bottom());
    ui.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-640.))),
        ..Default::default()
    });
    wait(&mut ui, "last delete target visible", |ui| {
        ui.debug_bounds("sftp-delete-target-21").is_some_and(|row| list.contains(&row.center()))
    });
    assert_eq!(ui.debug_bounds("sftp-delete-confirm"), Some(confirm));
    ui.simulate_keystrokes("escape");
    wait(&mut ui, "dismissed", |ui| ui.debug_bounds("sftp-delete-confirm").is_none());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 22);
    assert_eq!(ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left).len()), 22);
}

#[::core::prelude::v1::test]
fn tree_move_skips_siblings_already_in_target_without_false_failure() {
    let (root, _app, shell, mut ui) = setup(true);
    let dir = root.path().join("source");
    let nested = dir.join("folder/item");
    fs::write(&nested, b"move").unwrap();
    let submit = |ui: &mut VisualTestContext, paths: Vec<&std::path::Path>| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::OpenMoveCopyModal {
                        side: Left,
                        names: paths.iter().map(|p| p.display().to_string()).collect(),
                        is_copy: false,
                    },
                    cx,
                );
                assert!(matches!(&s.sftp_state.active_modal, Some(SftpModalState::MoveCopy { .. })));
                s.handle_sftp_action(SftpAction::SetMoveCopyTarget(dir.display().to_string()), cx);
                s.handle_sftp_action(SftpAction::SubmitMoveCopy, cx);
            })
        });
        wait(ui, "move complete", |ui| ui.read(|cx| {
            shell.read(cx).sftp_state.active_modal.is_none()
        }));
    };
    let stay = dir.join("a.txt");
    submit(&mut ui, vec![&stay, &nested]);
    assert_eq!(fs::read(dir.join("item")).unwrap(), b"move");
    assert!(!nested.exists());
    submit(&mut ui, vec![&stay, &dir.join("folder")]);
    assert_eq!(fs::read(&stay).unwrap(), b"source");
    assert!(dir.join("folder").is_dir());
    assert!(ui.read(|cx| shell.read(cx).sftp_state.transfers.is_empty()));
}

#[::core::prelude::v1::test]
fn tree_modified_shift_click_after_keyboard_selection_toggles_then_ranges() {
    let (root, _app, shell, mut ui) = setup(true);
    let source = root.path().join("source");
    let path = |name: &str| source.join(name).to_str().unwrap().to_owned();
    let selected = |ui: &mut VisualTestContext| {
        ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left))
    };
    let modified = Modifiers {
        platform: true,
        shift: true,
        ..Default::default()
    };
    click(&mut ui, "sftp-row-left-1");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
    assert!(selected(&mut ui).is_empty());
    ui.simulate_keystrokes("down down");
    assert_eq!(selected(&mut ui), [path("a.txt")]);
    mouse_with_modifiers(&mut ui, "sftp-row-left-3", MouseButton::Left, modified);
    assert_eq!(selected(&mut ui), [path("a.txt"), path("c.txt")]);
    mouse_with_modifiers(&mut ui, "sftp-row-left-4", MouseButton::Left, modified);
    assert_eq!(selected(&mut ui), [path("c.txt"), path("report.txt")]);
}

#[::core::prelude::v1::test]
fn filtered_list_arrows_resync_from_last_selection_even_when_hidden() {
    use crate::chrome::sftp::state::FilterDirectory;

    for (keys, expected) in [
        ("down", vec!["b.txt"]),
        ("shift-down", vec!["a.txt", "b.txt"]),
        ("shift-down shift-up", vec!["a.txt"]),
    ] {
        let (root, _app, shell, mut ui) = setup(false);
        click(&mut ui, "sftp-row-left-3");
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Left, true);
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let state = &mut s.sftp_state;
                let tab = state.left.active_tab().unwrap();
                assert_eq!(tab.selected_names.last().unwrap(), "folder");
                let directory = FilterDirectory::of(tab);
                state.apply(SftpAction::FocusFilter { side: Left, take_focus: false });
                state.apply(SftpAction::SetFilter { side: Left, directory, query: ".txt".into() });
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.simulate_keystrokes(keys);
        let paths: Vec<_> = expected.iter()
            .map(|name| root.path().join("source").join(name).to_str().unwrap().to_owned())
            .collect();
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.selected_paths(Left), paths, "{keys}");
            assert_eq!(state.action_paths(Left), paths, "{keys}");
        });
    }
}

#[::core::prelude::v1::test]
fn stale_destination_listing_allows_create_and_rename_without_overwriting_live_entries() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let directory = root.path().join("source");
    let target = directory.join("folder");
    for create in [true, false] {
        let submit = if create { "sftp-new-submit" } else { "sftp-rename-submit" };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let action = if create {
                    SftpAction::OpenNewEntryModal { side: Left, is_folder: true, tree_directory: None }
                } else {
                    SftpAction::OpenRenameModal { side: Left, name: "report.txt".into() }
                };
                s.handle_sftp_action(action, cx);
                s.handle_sftp_action(SftpAction::SetEntryNameInput("folder".into()), cx);
            });
            w.render_frame(cx);
        });
        click(&mut ui, submit);
        wait(&mut ui, "live name conflict", |ui| {
            ui.read(|cx| matches!(&shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::NewEntry { error: Some(_), mutation, .. }
                    | SftpModalState::Rename { error: Some(_), mutation, .. }) if !mutation.busy))
        });
        assert!(target.is_dir());
        assert_eq!(fs::read(directory.join("report.txt")).unwrap(), b"source");
        // An external writer removes the target without refreshing this tab.
        fs::remove_dir(&target).unwrap();
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert!(state.raw_entries(LOCAL_FS_KEY, directory.to_str().unwrap())
                .iter().any(|entry| entry.name == "folder"));
        });
        click(&mut ui, submit);
        wait(&mut ui, "retry without refreshing the listing", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        if create {
            assert!(target.is_dir());
        }
    }
    assert_eq!(fs::read(target).unwrap(), b"source");
    assert!(!directory.join("report.txt").exists());
}

#[::core::prelude::v1::test]
fn stale_destination_listing_still_requires_confirmation_for_a_listed_file() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let file = root.path().join("source/report.txt");
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::OpenNewEntryModal {
                side: Left,
                is_folder: false,
                tree_directory: None,
            }, cx);
            s.handle_sftp_action(SftpAction::SetEntryNameInput("report.txt".into()), cx);
        });
        w.render_frame(cx);
    });
    click(&mut ui, "sftp-new-submit");
    assert_eq!(fs::read(&file).unwrap(), b"source");
    click(&mut ui, "sftp-overwrite-cancel");
    fs::remove_file(&file).unwrap();
    click(&mut ui, "sftp-new-submit");
    assert!(!file.exists());
    click(&mut ui, "sftp-overwrite-confirm");
    wait(&mut ui, "create after cached overwrite prompt", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(fs::read(file).unwrap().is_empty());
}

#[::core::prelude::v1::test]
fn archive_menu_respects_pane_parent_row_and_right_click_scope() {
    for tree in [false, true] {
        for local in [false, true] {
            for (target, expected) in [
                ("sftp-row-left-0", &["folder", "a.txt"][..]),
                ("sftp-row-left-2", &["b.txt"][..]),
            ] {
                let (_root, _app, shell, mut ui) = setup(tree);
                // Keep local fixture entries while exercising the remote pane menu.
                ui.update(|w, cx| {
                    shell.update(cx, |s, cx| {
                        s.sftp_state.left.active_tab_mut().unwrap().is_local = local;
                        cx.notify();
                    });
                    w.render_frame(cx);
                });
                click(&mut ui, "sftp-row-left-0");
                mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
                let parent = if tree { "sftp-tree-parent-left" } else { "sftp-parent-left" };
                mouse(&mut ui, parent, MouseButton::Right, false);
                for id in ["sftp-ctx-archive-left", "sftp-ctx-tx-left", "sftp-ctx-duplicate-left"] {
                    assert!(ui.debug_bounds(id).is_none(), "{id} on parent");
                }
                mouse(&mut ui, target, MouseButton::Right, false);
                assert!(ui.debug_bounds("sftp-ctx-duplicate-left").is_some());
                assert_eq!(ui.debug_bounds("sftp-ctx-archive-left").is_none(), local);
                if local {
                    continue;
                }
                click(&mut ui, "sftp-ctx-archive-left");
                ui.read(|cx| {
                    let Some(SftpModalState::ArchiveCreate { source_names, .. }) =
                        shell.read(cx).sftp_state.visible_modal()
                    else {
                        panic!("archive creation dialog did not open");
                    };
                    let names: Vec<_> = source_names.iter()
                        .map(|path| path.rsplit('/').next().unwrap())
                        .collect();
                    assert_eq!(names, expected, "tree={tree} target={target}");
                });
            }
        }
    }
}

#[::core::prelude::v1::test]
fn listing_switches_scroll_handles_only_when_virtualization_changes() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-row-left-1");
    let refresh = |ui: &mut VisualTestContext, count: usize| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let path = source.to_str().unwrap();
                let mut entries = s.sftp_state.raw_entries(LOCAL_FS_KEY, path)
                    .iter().filter(|e| e.name == "folder" || e.name == "report.txt")
                    .cloned().collect::<Vec<_>>();
                let file = entries.iter().find(|e| e.name == "report.txt").unwrap().clone();
                for i in 0..count {
                    let mut entry = file.clone();
                    entry.name = format!("added-{i}.txt");
                    entries.push(entry);
                }
                s.sftp_state.set_directory_entries(LOCAL_FS_KEY, path, entries);
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let visible = |ui: &mut VisualTestContext, id| {
        let list = ui.debug_bounds("sftp-file-list-left").unwrap();
        ui.debug_bounds(id).is_some_and(|b| b.top() >= list.top() && b.bottom() <= list.bottom() + px(1.))
    };
    refresh(&mut ui, 80);
    assert!(visible(&mut ui, "sftp-row-left-81"));
    ui.update(|w, cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        tab.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Nearest);
        w.refresh();
    });
    ui.run_until_parked();
    refresh(&mut ui, 81);
    assert!(visible(&mut ui, "sftp-row-left-0"));
    assert!(!visible(&mut ui, "sftp-row-left-82"));
    refresh(&mut ui, 44);
    assert!(visible(&mut ui, "sftp-row-left-45"));
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.selected_paths(Left),
        [source.join("report.txt").to_str().unwrap()]));
}

#[::core::prelude::v1::test]
fn filtered_file_menu_keeps_hidden_selection_only_for_selected_targets() {
    use crate::chrome::sftp::state::FilterDirectory;

    for operation in ["sftp-ctx-duplicate-left", "sftp-ctx-move-parent-left", "sftp-ctx-tx-left"] {
        for (row, selected) in [("sftp-row-left-0", true), ("sftp-row-left-1", false)] {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("source");
            fs::create_dir(&source).unwrap();
            for name in ["a.txt", "b.txt", "hidden.bin"] {
                fs::write(source.join(name), name).unwrap();
            }
            let (_app, shell, mut ui) = fixture(root.path(), false);
            click(&mut ui, "sftp-row-left-3");
            mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let state = &mut s.sftp_state;
                    let directory = FilterDirectory::of(state.left.active_tab().unwrap());
                    state.apply(SftpAction::FocusFilter { side: Left, take_focus: false });
                    state.apply(SftpAction::SetFilter { side: Left, directory, query: ".txt".into() });
                    assert_eq!(state.left.active_tab().unwrap().selected_names.len(), 2);
                    assert_eq!(state.action_paths(Left).len(), 1);
                    cx.notify();
                });
                w.render_frame(cx);
            });
            mouse(&mut ui, row, MouseButton::Right, false);
            click(&mut ui, operation);
            let destination = |name: &str| match operation {
                "sftp-ctx-duplicate-left" => source.join(name.replace('.', " (copy).")),
                "sftp-ctx-move-parent-left" => root.path().join(name),
                _ => root.path().join("target").join(name),
            };
            let transferred = |name: &str| fs::read_to_string(destination(name)).ok().as_deref() == Some(name);
            wait(&mut ui, "filtered file menu transfer", |_| {
                if selected {
                    transferred("a.txt") && transferred("hidden.bin")
                } else {
                    transferred("b.txt")
                }
            });
            for name in ["a.txt", "b.txt", "hidden.bin"] {
                let included = (name != "b.txt") == selected;
                assert_eq!(destination(name).exists(), included, "{operation} {name} {row}");
                assert_eq!(source.join(name).exists(), !included || operation != "sftp-ctx-move-parent-left");
            }
        }
    }
}

#[::core::prelude::v1::test]
fn delete_confirmation_retries_only_the_denied_remote_file() {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = fixture(root.path(), false);
    app.background_executor.allow_parking();
    let (ctrl, runtime) = ui.read(|cx| {
        (shell.read(cx).sftp_controller.clone(), TokioRuntime::handle(cx))
    });
    let directory = std::sync::Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    for path in ["/lab/a", "/lab/b", "/lab/c"] {
        directory.lock().files.insert(path.into(), b"selected".to_vec());
    }
    let key = "host:delete-partial";
    runtime.block_on(Target::for_delete(directory.clone()).connect(&ctrl, key));
    let listing = runtime.block_on(ctrl.list_dir(key, "/lab")).unwrap();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.fs_key = key.into();
            tab.is_local = false;
            tab.navigate_to("/lab");
            tab.confirm_directory();
            let targets = ["a", "b", "c"].map(str::to_owned);
            tab.selected_names.extend(targets.iter().cloned());
            s.sftp_state.set_directory_entries(key, "/lab", listing);
            s.handle_sftp_action(
                SftpAction::OpenDeleteConfirm { side: Left, targets: targets.to_vec() },
                cx,
            );
        });
        w.render_frame(cx);
    });
    wait(&mut ui, "remote delete batch", |ui| {
        ui.debug_bounds("sftp-delete-target-2").is_some()
    });
    click(&mut ui, "sftp-delete-confirm");
    // The loopback SFTP peer rejects the first REMOVE of b only.
    wait(&mut ui, "single remote delete retry", |ui| {
        ui.debug_bounds("sftp-modal-error").is_some()
    });
    assert!(ui.debug_bounds("sftp-delete-target-list").is_none());
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let Some(SftpModalState::DeleteConfirm { targets, is_deleting: false, .. }) =
            state.active_modal.as_ref() else { panic!("delete retry was dismissed") };
        assert_eq!(targets.as_slice(), ["/lab/b"]);
        assert_eq!(state.selected_paths(Left), ["/lab/b"]);
    });
    // A recreated sibling must not be touched by retry.
    directory.lock().files.insert("/lab/a".into(), b"new file".to_vec());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "remote delete retry completed", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    ui.read(|cx| assert!(shell.read(cx).sftp_state.selected_paths(Left).is_empty()));
    let peer = directory.lock();
    assert_eq!(peer.files.len(), 1);
    assert_eq!(peer.files["/lab/a"], b"new file");
    let mut calls = peer.removes.clone();
    calls.sort();
    assert_eq!(calls, ["/lab/a", "/lab/b", "/lab/b", "/lab/c"]);
}

#[::core::prelude::v1::test]
fn connected_pane_drop_accepts_toolbar_and_column_header_for_list_and_tree() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let target = root.path().join("target");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("a.txt"), b"source").unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        drag(&mut ui, "sftp-row-left-1", "sftp-toolbar-left", None);
        ui.read(|cx| assert!(shell.read(cx).sftp_state.transfers.is_empty()));
        drag(&mut ui, "sftp-row-left-1", "sftp-toolbar-right", None);
        wait(&mut ui, "toolbar copy", |_| {
            fs::read(target.join("a.txt")).is_ok_and(|v| v == b"source")
        });
        assert!(source.join("a.txt").exists());
        for (id, name) in [
            ("sftp-col-header-right", "header.txt"),
            ("sftp-row-right-1", "regular.txt"),
            ("sftp-file-list-right", "background.txt"),
        ] {
            let from_os = root.path().join(name);
            fs::write(&from_os, b"outside").unwrap();
            let position = ui.debug_bounds(id).unwrap().center();
            ui.simulate_event(FileDropEvent::Entered {
                position,
                paths: ExternalPaths(vec![from_os].into()),
            });
            ui.simulate_event(FileDropEvent::Pending { position });
            ui.simulate_event(FileDropEvent::Submit { position });
            ui.simulate_event(FileDropEvent::Ended);
            wait(&mut ui, id, |_| {
                fs::read(target.join(name)).is_ok_and(|v| v == b"outside")
            });
        }
    }
}

#[::core::prelude::v1::test]
fn selection_scope_cross_pane_tab_menu_clears_inactive_list_and_tree_selections() {
    for tree in [false, true] {
        let (_root, _app, shell, mut ui) = setup(tree);
        click(&mut ui, "sftp-row-left-1");
        mouse(&mut ui, "sftp-tab-left-0", MouseButton::Right, false);
        click(&mut ui, "sftp-tab-menu-current-left");
        wait(&mut ui, "same-side duplicate", |ui| {
            ui.read(|cx| {
                let pane = &shell.read(cx).sftp_state.left;
                pane.tabs.len() == 2 && !pane.active_tab().unwrap().loading
            })
        });
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let first = &state.left.tabs[0];
            assert_eq!(first.selected_names.len() + first.selected_tree_paths.len(), 1);
        });
        mouse(&mut ui, "sftp-tab-right-0", MouseButton::Right, false);
        assert!(ui.debug_bounds("sftp-tab-menu-current-right").is_some());
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.focused_side, Right);
            assert!(state.left.tabs.iter().all(|tab| {
                tab.selected_names.is_empty() && tab.selected_tree_paths.is_empty()
            }));
        });
        click(&mut ui, "sftp-tab-menu-current-right");
        click(&mut ui, "sftp-tab-left-0");
        ui.read(|cx| assert!(shell.read(cx).sftp_state.selected_paths(Left).is_empty()));
    }
}

#[::core::prelude::v1::test]
fn selection_scope_without_a_target_clears_every_workbench_tab() {
    let mut state = SftpWorkspaceState::seeded_for_test();
    state.right.tabs.clear();
    state.right.active_tab_id.clear();
    state.apply(SftpAction::SelectAllVisible(Left));
    assert!(!state.selected_paths(Left).is_empty());
    let source_id = state.left.active_tab_id.clone();
    state.apply(SftpAction::DuplicateTab { side: Left, tab_id: source_id, current_path: true });
    assert_eq!(state.left.tabs.len(), 2);
    let active = state.left.active_tab_mut().unwrap();
    active.selected_tree_paths.insert("/selected".into());
    state.apply(SftpAction::FocusPane(Right));
    assert!(state.left.tabs.iter().all(|tab| {
        tab.selected_names.is_empty() && tab.selected_tree_paths.is_empty()
    }));
}

#[::core::prelude::v1::test]
fn tree_parent_menu_never_reuses_a_previous_target_or_blocks_dot_prefixed_names() {
    use crate::chrome::sftp::state::SftpPopover;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("..hidden"), "keep").unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.left.active_tab_mut().unwrap().show_hidden = true;
            cx.notify();
        });
        w.render_frame(cx);
    });
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    assert!(ui.debug_bounds("sftp-ctx-duplicate-left").is_some());
    mouse(&mut ui, "sftp-tree-parent-left", MouseButton::Right, false);
    assert!(ui.debug_bounds("sftp-ctx-duplicate-left").is_none());
    ui.read(|cx| assert!(shell.read(cx).sftp_state.active_popover.is_none()));
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    assert!(ui.debug_bounds("sftp-ctx-duplicate-left").is_some());
    ui.read(|cx| {
        assert!(matches!(&shell.read(cx).sftp_state.active_popover,
            Some(SftpPopover::ContextMenu { entry_name, .. }) if entry_name == "..hidden"
        ));
    });
}

#[::core::prelude::v1::test]
fn tree_reflows_reveal_selected_sibling_once_across_scroll_handles() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let folder = source.join("folder").to_str().unwrap().to_owned();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    click(&mut ui, "sftp-row-left-1");

    let publish = |ui: &mut VisualTestContext, count: usize| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tree = &mut s.sftp_state;
                let file = tree.raw_entries(LOCAL_FS_KEY, source.to_str().unwrap())
                    .iter().find(|e| e.name == "report.txt").unwrap().clone();
                let tab = tree.left.active_tab_mut().unwrap();
                tab.expanded_tree_paths.insert(folder.clone());
                tab.loading_tree_paths.remove(&folder);
                // A duplicate leaf in the expanded folder must not steal the
                // reveal from the selected file in its parent.
                let mut entries = vec![file.clone()];
                for i in 1..count {
                    let mut child = file.clone();
                    child.name = format!("z-{i}.txt");
                    entries.push(child);
                }
                tree.set_directory_entries(LOCAL_FS_KEY, &folder, entries);
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    let visible = |ui: &mut VisualTestContext, id| {
        let list = ui.debug_bounds("sftp-file-list-left").unwrap();
        ui.debug_bounds(id).is_some_and(|b| {
            b.top() >= list.top() && b.bottom() <= list.bottom() + px(1.)
        })
    };
    publish(&mut ui, 80);
    assert!(visible(&mut ui, "sftp-row-left-81"));
    ui.update(|w, cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        tab.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Nearest);
        w.refresh();
    });
    ui.run_until_parked();
    publish(&mut ui, 80);
    assert!(visible(&mut ui, "sftp-row-left-0"));
    assert!(!visible(&mut ui, "sftp-row-left-81"));
    publish(&mut ui, 96);
    assert!(visible(&mut ui, "sftp-row-left-97"));
    publish(&mut ui, 40);
    assert!(visible(&mut ui, "sftp-row-left-41"));
    // The filter retains the ancestor of the matching child. Dismissing
    // it restores the physical position without any new selection event.
    let filter = |ui: &mut VisualTestContext, open| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tree = &mut s.sftp_state;
                if open {
                    use crate::chrome::sftp::state::FilterDirectory;
                    let directory = FilterDirectory::of(tree.left.active_tab().unwrap());
                    tree.apply(SftpAction::FocusFilter { side: Left, take_focus: false });
                    tree.apply(SftpAction::SetFilter { side: Left, directory, query: "report".into() });
                } else {
                    tree.apply(SftpAction::DismissFilter(Left));
                }
                cx.notify();
            });
            w.render_frame(cx);
        });
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    filter(&mut ui, true);
    assert!(visible(&mut ui, "sftp-row-left-2"));
    filter(&mut ui, false);
    assert!(visible(&mut ui, "sftp-row-left-41"));
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.selected_paths(Left),
        [source.join("report.txt").to_str().unwrap()]));
}

#[path = "list_context_menu_tests.rs"]
mod list_context_menu;

#[::core::prelude::v1::test]
fn virtual_tree_reveals_the_nearest_edge_and_leaves_visible_matches_still() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let scroll = ui.update(|w, cx| {
        let handle = shell.update(cx, |s, cx| {
            let state = &mut s.sftp_state;
            let path = source.to_str().unwrap();
            let template = state.raw_entries(LOCAL_FS_KEY, path).iter()
                .find(|entry| entry.name == "report.txt").unwrap().clone();
            // Row zero is the parent directory. Typeahead must include it
            // in the scroll offset even though it cannot be selected.
            let rows: Vec<_> = (1..=120).map(|n| {
                let mut row = template.clone();
                row.name = match n {
                    75 => "match.txt".into(),
                    1..=74 => format!("a-{n:03}"),
                    _ => format!("z-{n:03}"),
                };
                row
            }).collect();
            state.set_directory_entries(LOCAL_FS_KEY, path, rows);
            cx.notify();
            state.left.active_tab().unwrap().scroll.clone()
        });
        w.render_frame(cx);
        handle
    });
    let handle = scroll.0.borrow().base_handle.clone();
    let paint = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
    };
    paint(&mut ui);
    let height = handle.bounds().size.height;
    ui.simulate_resize(size(px(1250.), px(900.) + px(280.) - height));
    paint(&mut ui);
    assert_eq!(handle.bounds().size.height, px(280.));
    let select = |ui: &mut VisualTestContext, action| {
        ui.update(|_, cx| shell.update(cx, |s, cx| {
            s.sftp_state.apply(action);
            cx.notify();
        }));
        paint(ui);
    };
    select(&mut ui, SftpAction::Typeahead { side: Left, key: 'm' });
    assert_eq!(-handle.offset().y, px(1848.));
    let choose = |name: &str| SftpAction::SelectEntry {
        side: Left,
        name: source.join(name).to_str().unwrap().to_owned(),
        additive: false,
        range: false,
    };
    select(&mut ui, choose("a-010"));
    assert_eq!(-handle.offset().y, px(280.));
    select(&mut ui, choose("a-012"));
    assert_eq!(-handle.offset().y, px(280.));
}
