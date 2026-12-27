use super::*;
use crate::chrome::sftp::shortcuts::FileShortcuts;

pub(super) fn mouse(ui: &mut VisualTestContext, id: &'static str, button: MouseButton, add: bool) {
    let modifiers = Modifiers {
        platform: add,
        ..Default::default()
    };
    mouse_with_modifiers(ui, id, button, modifiers)
}
pub(super) fn mouse_with_modifiers(
    ui: &mut VisualTestContext,
    id: &'static str,
    button: MouseButton,
    modifiers: Modifiers,
) {
    mouse_with_count(ui, id, button, modifiers, 1);
}

fn mouse_with_count(
    ui: &mut VisualTestContext,
    id: &'static str,
    button: MouseButton,
    modifiers: Modifiers,
    click_count: usize,
) {
    let position = ui.debug_bounds(id).unwrap().center();
    ui.simulate_event(MouseMoveEvent {
        position,
        modifiers,
        ..Default::default()
    });
    ui.simulate_event(MouseDownEvent {
        position,
        button,
        modifiers,
        click_count,
        ..Default::default()
    });
    ui.simulate_event(MouseUpEvent {
        position,
        button,
        modifiers,
        click_count,
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn sftp_multi_click_toggles_each_time_and_opens_only_on_second_click() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left))
        };
        let add = Modifiers { platform: true, ..Default::default() };
        click(&mut ui, "sftp-row-left-0");
        mouse_with_count(&mut ui, "sftp-row-left-1", MouseButton::Left, add, 1);
        assert_eq!(selected(&mut ui).len(), 2);
        mouse_with_count(&mut ui, "sftp-row-left-1", MouseButton::Left, add, 2);
        assert_eq!(selected(&mut ui), [root.path().join("source/folder").to_str().unwrap()]);
        wait(&mut ui, "second click starts transfer", |ui| {
            ui.debug_bounds("sftp-conflict-skip").is_some()
        });
        click(&mut ui, "sftp-conflict-skip");
        wait(&mut ui, "transfer dismissed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.visible_modal().is_none())
        });
        mouse_with_count(&mut ui, "sftp-row-left-0", MouseButton::Left, add, 3);
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(state.left.active_tab().unwrap().current_path, root.path().join("source").to_str().unwrap());
        });
    }
}

#[::core::prelude::v1::test]
fn keyboard_resyncs_after_removing_last_selection_in_list_and_tree() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left))
        };
        click(&mut ui, "sftp-row-left-1");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        assert!(selected(&mut ui).is_empty());
        ui.simulate_keystrokes("shift-down");
        assert_eq!(
            selected(&mut ui),
            [root.path().join("source/folder").to_str().unwrap()]
        );
        ui.simulate_keystrokes("shift-down");
        assert_eq!(selected(&mut ui).len(), 2);
        ui.simulate_keystrokes("shift-up");
        assert_eq!(selected(&mut ui).len(), 1);
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Left, true);
        assert!(selected(&mut ui).is_empty());
        ui.simulate_keystrokes("down");
        assert_eq!(
            selected(&mut ui),
            [root.path().join("source/folder").to_str().unwrap()]
        );
    }
}

#[::core::prelude::v1::test]
fn sftp_rename_follows_synced_shortcuts_and_reset_without_reopening() {
    use crate::chrome::settings::sync_overview::VaultSyncApplied;
    use crate::runtime::vault_runtime::VaultRuntime;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let profile = root.path().join("profile");
    let mut vault = VaultRuntime::open_in_dir(profile.clone(), true).unwrap();
    for (bindings, old, current, hint) in [
        (serde_json::json!({"sftp-rename": {"mac": "F8", "pc": "F8"}}), "f2", "f8", "sftp-menu-hint-sftp-rename-F8"),
        (serde_json::json!({}), "f8", "f2", "sftp-menu-hint-sftp-rename-F2"),
    ] {
        let mut payload = vault.payload().clone();
        payload.settings = None;
        payload.raw_settings_json = Some(serde_json::json!({"customKeyBindings": bindings}));
        vault.replace_payload(payload).unwrap();
        ui.update(|_, cx| cx.set_global(VaultSyncApplied(profile.clone())));
        ui.run_until_parked();
        ui.read(|cx| {
            let settings = shell.read(cx).settings_runtime.as_ref().unwrap().settings();
            assert_eq!(settings.custom_key_bindings.contains_key("sftp-rename"), current == "f8");
        });
        click(&mut ui, "sftp-row-left-1");
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        assert!(ui.debug_bounds(hint).is_some());
        ui.simulate_keystrokes("escape");
        click(&mut ui, "sftp-row-left-1");
        ui.simulate_keystrokes(old);
        assert!(ui.debug_bounds("sftp-rename-submit").is_none());
        ui.simulate_keystrokes(current);
        wait(&mut ui, "synced rename", |ui| ui.debug_bounds("sftp-rename-submit").is_some());
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
    }
}

#[::core::prelude::v1::test]
fn sftp_shifted_symbol_shortcut_opens_rename_from_the_file_list() {
    let root = tempfile::tempdir().unwrap();
    let (_app, _shell, mut ui) = fixture(root.path(), false);
    let mut prefs = netcatty_domain::models::AppSettings::default();
    prefs.extras.insert("hotkeyScheme".into(), "pc".into());
    prefs.custom_key_bindings.insert(
        "sftp-rename".into(),
        serde_json::from_value(serde_json::json!({"pc":"Ctrl + Shift + ?"})).unwrap(),
    );
    ui.update(|w, cx| {
        w.activate_window();
        FileShortcuts::publish(Some(&prefs), cx)
    });
    click(&mut ui, "sftp-row-left-1");
    ui.simulate_keystrokes("ctrl-/");
    assert!(ui.debug_bounds("sftp-rename-submit").is_none());
    ui.simulate_keystrokes("ctrl-shift-/");
    wait(&mut ui, "shifted punctuation opens rename", |ui| {
        ui.debug_bounds("sftp-rename-submit").is_some()
    });
}

#[::core::prelude::v1::test]
fn sftp_menu_hints_follow_scheme_target_and_custom_rename_commit() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let mut prefs = netcatty_domain::models::AppSettings::default();
    prefs.extras.insert("hotkeyScheme".into(), "pc".into());
    prefs.custom_key_bindings.insert(
        "sftp-rename".into(),
        serde_json::from_value(serde_json::json!({"pc":"Disabled","extra":[{"pc":"F8"}]})).unwrap(),
    );
    ui.update(|w, cx| {
        w.activate_window();
        FileShortcuts::publish(Some(&prefs), cx)
    });
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    for key in [
        "sftp-menu-hint-sftp-open-Enter",
        "sftp-menu-hint-sftp-navigate-to-Ctrl+Enter",
        "sftp-menu-hint-sftp-rename-F8",
        "sftp-menu-hint-sftp-delete-Delete",
        "sftp-menu-hint-sftp-refresh-F5",
        "sftp-menu-hint-sftp-new-folder-Ctrl+Shift+N",
    ] {
        assert!(ui.debug_bounds(key).is_some(), "missing {key}");
    }
    ui.simulate_keystrokes("escape");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-rename-F8").is_none());
    assert!(ui.debug_bounds("sftp-ctx-move-left").is_none());
    assert!(ui
        .debug_bounds("sftp-menu-hint-sftp-delete-Delete")
        .is_none());
    ui.simulate_keystrokes("escape");
    click(&mut ui, "sftp-row-left-1");
    ui.simulate_keystrokes("f8");
    wait(&mut ui, "file rename", |ui| {
        ui.debug_bounds("sftp-rename-submit").is_some()
    });
    assert_eq!(ui.debug_bounds("sftp-rename-submit").unwrap().size.height, px(40.));
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input("已整理.txt");
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "renamed file", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert_eq!(
        fs::read(root.path().join("source/已整理.txt")).unwrap(),
        b"source"
    );
    assert_eq!(
        fs::read(root.path().join("target/report.txt")).unwrap(),
        b"target"
    );
    prefs
        .extras
        .insert("hotkeyScheme".into(), "disabled".into());
    ui.update(|_, cx| FileShortcuts::publish(Some(&prefs), cx));
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-open-Enter").is_some());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-rename-F8").is_none());
    assert!(ui.debug_bounds("sftp-ctx-move-left").is_none());
    assert!(ui.debug_bounds("sftp-menu-hint-sftp-refresh-F5").is_none());
}

#[::core::prelude::v1::test]
fn new_file_rejects_invalid_and_reserved_names_then_commits_correction() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "sftp-row-left-1");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-new-file-left");
    wait(&mut ui, "new file", |ui| {
        ui.debug_bounds("sftp-new-submit").is_some()
    });
    for name in ["A?B", "con.txt", "数据.md"] {
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        ui.simulate_input(name);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        ui.read(|cx| {
            let state=&shell.read(cx).sftp_state.active_modal;
            assert!(matches!(state, Some(SftpModalState::NewEntry {name: draft, error: None, ..}) if draft == name), "before {name}: {state:?}");
        });
        ui.simulate_keystrokes("enter");
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if name != "数据.md" {
            ui.read(|cx| {
                let state=&shell.read(cx).sftp_state.active_modal;
                assert!(matches!(state, Some(SftpModalState::NewEntry {name: draft, error: Some(_), ..}) if draft == name), "after {name}: {state:?}");
            });
            assert!(!root.path().join("source").join(name).exists());
        }
    }
    wait(&mut ui, "created file", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(fs::read(root.path().join("source/数据.md"))
        .unwrap()
        .is_empty());
    assert!(!root.path().join("target/数据.md").exists());
}

#[::core::prelude::v1::test]
fn ctrl_selection_recovers_click_order_after_toggle_and_refresh() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let dir = root.path().join("source");
        for name in ["a", "b", "c", "d"] {
            fs::write(dir.join(name), b"fixture").unwrap();
        }
        let refresh = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    let path = dir.to_str().unwrap();
                    let mut entries = TokioRuntime::handle(cx)
                        .block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, path))
                        .unwrap();
                    // Keep directory and display order distinct. After Select All,
                    // list clicks preserve the prior keyboard cursor on b.
                    let order = ["folder", "report.txt", "a", "b", "c", "d"];
                    std::sync::Arc::make_mut(&mut entries).sort_by_key(|entry| {
                        order.iter().position(|name| *name == entry.name.as_str())
                    });
                    s.sftp_state
                        .set_directory_entries(LOCAL_FS_KEY, path, entries);
                    cx.notify();
                });
                w.render_frame(cx);
            });
        };
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| {
                shell
                    .read(cx)
                    .sftp_state
                    .selected_paths(Left)
                    .iter()
                    .map(|p| p.rsplit('/').next().unwrap().to_owned())
                    .collect::<Vec<_>>()
            })
        };
        refresh(&mut ui);
        let ctrl = |ui: &mut VisualTestContext, id| {
            mouse_with_modifiers(
                ui,
                id,
                MouseButton::Left,
                Modifiers {
                    control: true,
                    ..Default::default()
                },
            )
        };
        click(&mut ui, "sftp-row-left-4");
        ctrl(&mut ui, "sftp-row-left-1");
        ctrl(&mut ui, "sftp-row-left-3");
        ctrl(&mut ui, "sftp-row-left-3");
        assert_eq!(selected(&mut ui), ["a", "d"]);
        ui.simulate_keystrokes("shift-down");
        assert_eq!(selected(&mut ui), ["a", "b"]);
        ui.simulate_keystrokes("shift-up");
        assert_eq!(selected(&mut ui), ["a"]);
        mouse_with_modifiers(
            &mut ui,
            "sftp-row-left-4",
            MouseButton::Left,
            Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        // The last mouse event toggled c off. Window-level arrows affect
        // the keyboard cursor but both views start the next mouse range at c.
        assert_eq!(selected(&mut ui), ["c", "d"]);
        ctrl(&mut ui, "sftp-row-left-4");
        ui.simulate_keystrokes("up");
        assert_eq!(selected(&mut ui), ["b"]);
        ui.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        });
        assert_eq!(selected(&mut ui).len(), 6);
        ctrl(&mut ui, "sftp-row-left-5");
        ui.simulate_keystrokes("shift-up");
        // The tree updates the cursor on Ctrl-click and falls back to d;
        // the list's keyboard cursor is still on b.
        assert_eq!(selected(&mut ui), if tree { ["c", "d"] } else { ["a", "b"] });
        click(&mut ui, "sftp-row-left-4");
        ctrl(&mut ui, "sftp-row-left-1");
        ctrl(&mut ui, "sftp-row-left-3");
        fs::remove_file(dir.join("c")).unwrap();
        refresh(&mut ui);
        fs::write(dir.join("c"), b"replacement").unwrap();
        refresh(&mut ui);
        assert_eq!(selected(&mut ui), ["a", "d"]);
        ui.simulate_keystrokes("down");
        assert_eq!(selected(&mut ui), ["b"]);
        if !tree {
            ui.simulate_keystrokes("shift-down");
            assert_eq!(selected(&mut ui), ["b", "c"]);
            ctrl(&mut ui, "sftp-row-left-2");
            assert_eq!(selected(&mut ui), ["c"]);
            // The list click removed the keyboard anchor, but the focus
            // is still on c. Shift+Down extends the original range from b.
            ui.simulate_keystrokes("shift-down");
            assert_eq!(selected(&mut ui), ["b", "c", "d"]);
        }
    }
}

#[::core::prelude::v1::test]
fn tree_move_menu_completes_unvisited_paths_and_moves_selection_only_after_confirm() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let destination = root.path().join("target/Archives 文档");
    fs::create_dir(&destination).unwrap();
    fs::write(root.path().join("target/archive.txt"), "ignored").unwrap();
    fs::write(root.path().join("source/folder/child"), "nested").unwrap();
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move dialog", |ui| {
        ui.debug_bounds("sftp-mc-submit").is_some()
    });
    let check = |ui: &mut VisualTestContext, value: &str, count: usize| {
        ui.read(|cx| {
            matches!(&shell.read(cx).sftp_state.active_modal, Some(SftpModalState::MoveCopy {
            target_dir, source_paths, suggestions, ..
        }) if source_paths.len()==2 && target_dir==value && suggestions.len()==count)
        })
    };
    assert!(check(&mut ui, "", 0));
    let partial = root.path().join("target/arc");
    let partial = partial.to_str().unwrap();
    ui.simulate_input(partial);
    wait(&mut ui, "unvisited directory suggestion", |ui| {
        check(ui, partial, 1)
    });
    ui.simulate_input("h");
    wait(&mut ui, "refreshed suggestion", |ui| {
        check(ui, &format!("{partial}h"), 1)
    });
    ui.simulate_keystrokes("up");
    assert!(ui.read(|cx| matches!(
        &shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::MoveCopy {
            selected: Some(0),
            ..
        })
    )));
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        check(&mut ui, destination.to_str().unwrap(), 0),
        "expected {:?}, actual {:?}",
        destination,
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.clone())
    );
    assert!(!destination.join("report.txt").exists());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "move completed", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(!root.path().join("source/report.txt").exists());
    assert!(!root.path().join("source/folder").exists());
    assert_eq!(
        fs::read(destination.join("folder/child")).unwrap(),
        b"nested"
    );
    assert_eq!(fs::read(destination.join("report.txt")).unwrap(), b"source");
    assert_eq!(
        fs::read(root.path().join("target/report.txt")).unwrap(),
        b"target"
    );
}

#[::core::prelude::v1::test]
fn tree_move_copy_right_click_outside_selection_tab_and_cancel() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let destination = root.path().join("source/folder");
    for i in 0..10 {
        fs::create_dir(destination.join(format!("dest-{i}"))).unwrap();
    }
    ui.update(|w, _| w.activate_window());
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    mouse_with_modifiers(&mut ui, "sftp-ctx-move-left", MouseButton::Left,
        Modifiers { alt: true, ..Default::default() });
    wait(&mut ui, "opened", |ui| {
        ui.debug_bounds("sftp-mc-submit").is_some()
    });
    let report = root
        .path()
        .join("source/report.txt")
        .to_str()
        .unwrap()
        .to_owned();
    ui.simulate_input("folder/de");
    wait(
        &mut ui,
        "only right-clicked file and max 8 suggestions",
        |ui| {
            ui.read(|cx| {
                matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy {source_paths,suggestions,..})
                if source_paths == std::slice::from_ref(&report) && suggestions.len()==8)
            })
        },
    );
    ui.simulate_keystrokes("down");
    ui.update(|w, cx| w.render_frame(cx));
    ui.simulate_keystrokes("tab");
    wait(&mut ui, "tab completes and narrows suggestions", |ui| {
        ui.read(|cx| {
            matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy {target_dir,suggestions,..})
                if suggestions.len()==1 && target_dir == &suggestions[0])
        })
    });
    wait(&mut ui, "visible completion", |ui| {
        ui.debug_bounds("sftp-mc-dir-0").is_some()
    });
    click(&mut ui, "sftp-mc-dir-0");
    assert!(ui.read(|cx| matches!(&shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::MoveCopy { is_copy: true, .. }))));
    click(&mut ui, "sftp-mc-submit");
    wait(&mut ui, "copied", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert_eq!(fs::read(&report).unwrap(), b"source");
    assert_eq!(
        fs::read_dir(&destination)
            .unwrap()
            .flatten()
            .filter(|d| fs::read(d.path().join("report.txt")).is_ok_and(|b| b == b"source"))
            .count(),
        1
    );
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    ui.simulate_input("folder/de");
    ui.simulate_keystrokes("escape");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(500));
    ui.run_until_parked();
    assert!(ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none()));
    assert_eq!(fs::read(report).unwrap(), b"source");
}

#[::core::prelude::v1::test]
fn tree_collapsed_selection_cannot_reappear_after_reload() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    fs::write(root.path().join("source/folder/item"), b"child").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    click(&mut ui, "sftp-row-left-1");
    mouse(&mut ui, "sftp-row-left-2", MouseButton::Left, true);
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.selected_paths(Left).len(), 2));
    click(&mut ui, "sftp-tree-exp-left-0");
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "reopened folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).sftp_state.selected_paths(Left),
            [root.path().join("source/report.txt").to_str().unwrap()]
        )
    });
}

#[::core::prelude::v1::test]
fn tree_unavailable_children_are_not_keyboard_targets() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let folder = root.path().join("source/folder");
    fs::write(folder.join("item"), b"child").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    click(&mut ui, "sftp-row-left-1");
    for loading in [true, false] {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.apply(SftpAction::SetTreePathState {
                    side: Left,
                    dir_path: folder.to_str().unwrap().into(),
                    loading,
                    error: !loading,
                });
                cx.notify();
            })
        });
        ui.run_until_parked();
        ui.simulate_keystrokes("i");
        ui.read(|cx| assert!(shell.read(cx).sftp_state.selected_paths(Left).is_empty()));
    }
}

#[::core::prelude::v1::test]
fn clipboard_preserves_click_order_even_when_it_differs_from_display_order() {
    for tree in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        click(&mut ui, "sftp-row-left-1");
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Left, true);
        for keys in if cfg!(target_os = "macos") {
            ["cmd-c", "cmd-x"]
        } else {
            ["ctrl-c", "ctrl-x"]
        } {
            ui.simulate_keystrokes(keys);
            ui.read(|cx| {
                let clip = shell.read(cx).sftp_state.clipboard.as_ref().unwrap();
                assert_eq!(
                    clip.entries
                        .iter()
                        .map(|e| e.name.as_str())
                        .collect::<Vec<_>>(),
                    ["report.txt", "folder"]
                );
            });
        }
    }
}

#[::core::prelude::v1::test]
fn filtered_tree_selection_does_not_return_when_filter_is_removed() {
    use crate::chrome::sftp::state::FilterDirectory;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    click(&mut ui, "sftp-row-left-1");
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Left, true);
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let state = &mut s.sftp_state;
            let directory = FilterDirectory::of(state.left.active_tab().unwrap());
            state.apply(SftpAction::ToggleFilter(Left));
            state.apply(SftpAction::SetFilter {
                side: Left,
                directory,
                query: "report".into(),
            });
            state.apply(SftpAction::DismissFilter(Left));
            assert_eq!(
                state.selected_paths(Left),
                [root.path().join("source/report.txt").to_str().unwrap()]
            );
            let tab = state.left.active_tab().unwrap();
            assert!(tab.keyboard_focus.is_none());
            assert_eq!(
                tab.last_selected_tree_path.as_deref(),
                root.path().join("source/report.txt").to_str()
            );
        })
    });
}

#[::core::prelude::v1::test]
fn tree_refresh_reloads_expanded_descendants_and_recovers_after_error() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let child = root.path().join("source/folder/nested");
    fs::create_dir(&child).unwrap();
    fs::write(child.join("before"), "original").unwrap();
    let path = child.to_str().unwrap();
    let loaded = |ui: &mut VisualTestContext, name: &str| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let tab = state.left.active_tab().unwrap();
            !tab.loading
                && tab.loading_tree_paths.is_empty()
                && state
                    .raw_entries(LOCAL_FS_KEY, path)
                    .iter()
                    .any(|e| e.name == name)
        })
    };
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "nested folder", |ui| {
        ui.debug_bounds("sftp-tree-exp-left-1").is_some()
    });
    click(&mut ui, "sftp-tree-exp-left-1");
    wait(&mut ui, "loaded child", |ui| loaded(ui, "before"));
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let tab = s.sftp_state.left.active_tab_mut().unwrap();
        tab.selected_tree_paths.insert(path.to_owned());
        assert!(s.sftp_state.selected_paths(Left).iter().any(|item| item == path));
    }));
    fs::rename(child.join("before"), child.join("after")).unwrap();
    click(&mut ui, "sftp-refresh-left");
    wait(&mut ui, "refresh root and children", |ui| {
        loaded(ui, "after")
    });
    assert!(!loaded(&mut ui, "before"));
    // The nested row disappeared behind its parent's loading placeholder.
    // Even if the same directory returns, it must not become a bulk target.
    ui.read(|cx| assert!(!shell.read(cx).sftp_state.left.active_tab().unwrap()
        .selected_tree_paths.contains(path)));
    fs::rename(&child, child.with_file_name("gone")).unwrap();
    click(&mut ui, "sftp-refresh-left");
    wait(&mut ui, "lost directory", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.loading_tree_paths.is_empty() && tab.error_tree_paths.contains(path)
        })
    });
    fs::rename(child.with_file_name("gone"), &child).unwrap();
    fs::rename(child.join("after"), child.join("recovered")).unwrap();
    click(&mut ui, "sftp-refresh-left");
    wait(&mut ui, "recovered children", |ui| loaded(ui, "recovered"));
    ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
        assert!(tab.error_tree_paths.is_empty());
        assert!(tab.expanded_tree_paths.contains(path));
        assert!(shell.read(cx).sftp_state.status_banner.is_none());
    });
}

#[::core::prelude::v1::test]
fn tree_shift_click_skips_expanded_children_but_shift_arrow_includes_them() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    fs::write(root.path().join("source/folder/child"), "data").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    click(&mut ui, "sftp-row-left-0");
    mouse_with_modifiers(
        &mut ui,
        "sftp-row-left-2",
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).sftp_state.selected_paths(Left),
            [
                root.path().join("source/folder").to_str().unwrap(),
                root.path().join("source/report.txt").to_str().unwrap()
            ]
        )
    });
    click(&mut ui, "sftp-row-left-0");
    ui.simulate_keystrokes("shift-down shift-down");
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.selected_paths(Left).len(), 3));
}

#[::core::prelude::v1::test]
fn tree_move_destination_preflight_keeps_all_sources_and_retries_after_edit() {
    use crate::chrome::sftp::state::SftpModalState;
    for batch in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), true);
        let source = root.path().join("source");
        let invalid = root.path().join("target/missing");
        let valid = root.path().join("target/missing-fixed");
        if batch {
            fs::write(&invalid, b"not a directory").unwrap();
        }
        fs::write(source.join("folder/nested"), b"nested").unwrap();
        ui.update(|w, _| w.activate_window());
        if batch {
            click(&mut ui, "sftp-row-left-0");
            mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
        }
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-move-left");
        wait(&mut ui, "move dialog", |ui| {
            ui.debug_bounds("sftp-mc-submit").is_some()
        });
        ui.simulate_input(invalid.to_str().unwrap());
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "invalid target", |ui| {
            ui.read(|cx| matches!(
                &shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::MoveCopy { error: Some(_), .. })
            ))
        });
        wait(&mut ui, "inline move error", |ui| ui.debug_bounds("sftp-mc-error").is_some());
        let dialog = ui.debug_bounds("sftp-move-copy-dialog").unwrap();
        let error = ui.debug_bounds("sftp-mc-error").unwrap();
        assert!((dialog.size.height - px(214.75)).abs() <= px(2.), "{dialog:?} {error:?}");
        assert_eq!(error.size.height, px(16.));
        ui.read(|cx| {
            let Some(SftpModalState::MoveCopy {
                mutation, error, source_paths, target_dir, suggestions, lookup, ..
            }) = &shell.read(cx).sftp_state.active_modal else {
                panic!("move dialog closed on invalid target")
            };
            let expected = netcatty_ui::i18n::Messages::current(cx).text("sftp.moveTo.pathNotFound");
            assert_eq!(error.as_deref(), Some(expected));
            assert_eq!(source_paths.len(), if batch { 2 } else { 1 });
            assert_eq!(target_dir, invalid.to_str().unwrap());
            assert!(!mutation.busy && suggestions.is_empty() && lookup.is_none());
        });
        assert_eq!(fs::read(source.join("report.txt")).unwrap(), b"source");
        assert_eq!(fs::read(source.join("folder/nested")).unwrap(), b"nested");
        fs::create_dir(&valid).unwrap();
        ui.update(|w,cx| UiInputRegistry::focus("sftp.modal.move_copy",w,cx));
        ui.simulate_input("-fixed");
        wait(&mut ui, "editing cleared the error", |ui| {
            ui.read(|cx| matches!(
                &shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::MoveCopy {error:None,target_dir,..})
                    if target_dir == valid.to_str().unwrap()
            ))
        });
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "retry completed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert!(!source.join("report.txt").exists());
        assert_eq!(fs::read(valid.join("report.txt")).unwrap(), b"source");
        if batch {
            assert_eq!(fs::read(&invalid).unwrap(), b"not a directory");
            assert_eq!(fs::read(valid.join("folder/nested")).unwrap(), b"nested");
        } else {
            assert!(!invalid.exists());
            assert!(source.join("folder/nested").exists());
        }
    }
}

#[::core::prelude::v1::test]
fn list_new_entry_menus_reuse_only_their_own_cancelled_draft() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    ui.update(|w, _| w.activate_window());
    let check = |ui: &mut VisualTestContext, expected: &str| {
        wait(ui, "entry dialog", |ui| ui.debug_bounds("sftp-new-submit").is_some());
        let host = ui.debug_bounds("sftp-entry-host").unwrap();
        let dialog = ui.debug_bounds("sftp-new-entry-dialog").unwrap();
        assert!((host.top() - dialog.top() - px(24.)).abs() < px(2.), "{host:?} {dialog:?}");
        assert!(ui.debug_bounds("sftp-new-quick-scripts").is_none());
        ui.read(|cx| {
            let Some(SftpModalState::NewEntry { name, error, .. }) = &shell.read(cx).sftp_state.active_modal else {
                panic!("new entry dialog missing")
            };
            assert_eq!(name, expected);
            assert!(error.is_none());
        });
    };
    let open = |ui: &mut VisualTestContext, row, item, expected: &str| {
        mouse(ui, row, MouseButton::Right, false);
        click(ui, item);
        check(ui, expected);
    };
    open(&mut ui, "sftp-row-left-0", "sftp-ctx-new-file-left", "");
    ui.simulate_input("draft.txt");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "sftp-new-cancel");
    open(&mut ui, "sftp-row-left-1", "sftp-ctx-new-folder-left", "");
    ui.simulate_input("photos");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "sftp-new-cancel");
    open(&mut ui, "sftp-row-right-1", "sftp-ctx-new-file-right", "");
    click(&mut ui, "sftp-new-cancel");
    open(&mut ui, "sftp-row-left-1", "sftp-ctx-new-folder-left", "photos");
    click(&mut ui, "sftp-new-cancel");
    open(&mut ui, "sftp-row-left-0", "sftp-ctx-new-file-left", "draft.txt");
    click(&mut ui, "sftp-new-submit");
    wait(&mut ui, "file created in list root", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(root.path().join("source/draft.txt").is_file());
    assert!(!root.path().join("source/folder/draft.txt").exists());
    open(&mut ui, "sftp-row-left-0", "sftp-ctx-new-file-left", "");
    click(&mut ui, "sftp-new-cancel");
    mouse(&mut ui, "sftp-file-list-left", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-new-file-left");
    check(&mut ui, "untitled.txt");
    click(&mut ui, "sftp-new-cancel");
    click(&mut ui, "sftp-new-folder-left");
    check(&mut ui, "");
}

#[::core::prelude::v1::test]
fn tree_new_entry_uses_clicked_directory_and_never_reuses_cancelled_name() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    ui.update(|w, _| w.activate_window());
    for (name, submit) in [("ignored.txt", false), ("saved.txt", true)] {
        mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-new-file-left");
        wait(&mut ui, "tree new entry", |ui| ui.debug_bounds("sftp-new-submit").is_some());
        ui.simulate_input(name);
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, if submit { "sftp-new-submit" } else { "sftp-new-cancel" });
        wait(&mut ui, "tree entry dialog closed", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
    }
    assert!(root.path().join("source/folder/saved.txt").is_file());
    assert!(!root.path().join("source/folder/ignored.txt").exists());
    assert!(!root.path().join("source/saved.txt").exists());
}

#[::core::prelude::v1::test]
fn tree_move_tab_completion_requires_enter_to_accept_before_move() {
    tree_move_complete_then_confirm(false);
}

#[::core::prelude::v1::test]
fn tree_move_shift_tab_completion_requires_enter_to_accept_before_move() {
    tree_move_complete_then_confirm(true);
}

fn tree_move_complete_then_confirm(shift: bool) {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    fs::create_dir(root.path().join("target/Archive 1")).unwrap();
    fs::create_dir(root.path().join("target/Archive 2")).unwrap();
    let source = root.path().join("source/report.txt");
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move dialog", |ui| {
        ui.debug_bounds("sftp-mc-submit").is_some()
    });
    let initial = ui.debug_bounds("sftp-move-copy-dialog").unwrap();
    let input = ui.debug_bounds("sftp-mc-anchor").unwrap();
    assert_eq!(initial.size.width, px(448.));
    assert_eq!(input.size.width, px(398.));
    assert_eq!(input.size.height, px(40.));
    assert!((input.top() - initial.top() - px(65.75)).abs() <= px(1.), "{initial:?} {input:?}");
    assert!((initial.size.height - px(182.75)).abs() <= px(2.), "{initial:?}");
    assert!(ui.debug_bounds("sftp-mc-copy").is_none());
    assert!(ui.debug_bounds("sftp-mc-move").is_none());
    ui.simulate_input(root.path().join("target/arc").to_str().unwrap());
    wait(&mut ui, "two move suggestions", |ui| {
        ui.debug_bounds("sftp-mc-dir-1").is_some()
    });
    assert_eq!(ui.debug_bounds("sftp-move-copy-dialog"), Some(initial));
    let anchor = ui.debug_bounds("sftp-mc-anchor").unwrap();
    let list = ui.debug_bounds("sftp-mc-dir-list").unwrap();
    assert!((list.top() - anchor.bottom() - px(4.)).abs() <= px(1.), "{list:?} {anchor:?}");
    assert_eq!(list.size.width, anchor.size.width);
    assert_eq!(ui.debug_bounds("sftp-mc-dir-0").unwrap().size.height, px(32.));
    ui.simulate_keystrokes(if shift { "shift-up" } else { "up" });
    let chosen = ui.read(|cx| {
        let Some(SftpModalState::MoveCopy {
            selected: Some(1), suggestions, ..
        }) = &shell.read(cx).sftp_state.active_modal else {
            panic!("up should select the last candidate");
        };
        suggestions[1].clone()
    });
    ui.simulate_keystrokes(if shift { "shift-tab" } else { "tab" });
    wait(&mut ui, "narrowed suggestions retain active path", |ui| {
        ui.read(|cx| matches!(
            &shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy {
                target_dir, selected: Some(0), suggestions, lookup: None, ..
            }) if *target_dir == chosen && suggestions.as_slice() == std::slice::from_ref(&chosen)
        ))
    });
    if shift {
        // Radix loops Shift+Tab to Close. Tab returns to the input.
        ui.simulate_keystrokes("tab");
    }
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.read(|cx| matches!(
        &shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::MoveCopy {
            mutation, target_dir, suggestions, selected: None, ..
        }) if !mutation.busy && *target_dir == chosen && suggestions.is_empty()
    )));
    let moved = std::path::Path::new(&chosen).join("report.txt");
    assert_eq!(fs::read(&source).unwrap(), b"source");
    assert!(!moved.exists());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "moved after confirmation", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(!source.exists());
    assert_eq!(fs::read(moved).unwrap(), b"source");
}

#[::core::prelude::v1::test]
fn sftp_overwrite_prompt_names_host_and_escape_keeps_the_draft_until_confirmed() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let path = root.path().join("source/report.txt");
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-new-file-left");
    wait(&mut ui, "new file", |ui| ui.debug_bounds("sftp-new-submit").is_some());
    assert_eq!(ui.debug_bounds("sftp-new-submit").unwrap().size.height, px(40.));
    ui.simulate_input("report.txt");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    for cancel in [true, false] {
        click(&mut ui, "sftp-new-submit");
        wait(&mut ui, "overwrite confirmation", |ui| {
            ui.debug_bounds("sftp-overwrite-confirm").is_some()
        });
        let host = ui.debug_bounds("sftp-entry-host").unwrap();
        let dialog = ui.debug_bounds("sftp-file-overwrite").unwrap();
        assert_eq!(dialog.size.width, px(384.));
        assert!((host.top() - dialog.top() - px(24.)).abs() < px(2.));
        for id in ["sftp-overwrite-confirm", "sftp-overwrite-cancel"] {
            assert_eq!(ui.debug_bounds(id).unwrap().size.height, px(40.));
        }
        assert_eq!(fs::read(&path).unwrap(), b"source");
        if cancel {
            ui.simulate_keystrokes("escape");
            wait(&mut ui, "returned to new file", |ui| {
                ui.debug_bounds("sftp-new-submit").is_some()
            });
            assert!(ui.read(|cx| matches!(
                &shell.read(cx).sftp_state.active_modal,
                Some(SftpModalState::NewEntry { name, mutation, .. })
                    if name == "report.txt" && !mutation.confirm_overwrite
            )));
        } else {
            ui.simulate_keystrokes("enter");
        }
    }
    wait(&mut ui, "confirmed overwrite", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(fs::read(path).unwrap().is_empty());
    assert_eq!(fs::read(root.path().join("target/report.txt")).unwrap(), b"target");
}

#[::core::prelude::v1::test]
fn tree_move_manual_scroll_can_pick_another_directory_after_keyboard_selection() {
    use crate::chrome::sftp::state::SftpModalState;
    use gpui_kit::{ScrollDelta, ScrollEvent, point};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    for i in 0..8 {
        fs::create_dir(root.path().join(format!("target/Archive {i}"))).unwrap();
    }
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move dialog", |ui| {
        ui.debug_bounds("sftp-mc-submit").is_some()
    });
    ui.simulate_input(root.path().join("target/arc").to_str().unwrap());
    wait(&mut ui, "move suggestions", |ui| {
        ui.debug_bounds("sftp-mc-dir-0").is_some()
    });
    ui.simulate_keystrokes("down");
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let last = ui.read(|cx| {
        let Some(SftpModalState::MoveCopy {
            selected: Some(0), suggestions, ..
        }) = &shell.read(cx).sftp_state.active_modal else {
            panic!("expected first candidate selected");
        };
        suggestions[7].clone()
    });
    let list = ui.debug_bounds("sftp-mc-dir-list").unwrap();
    ui.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
        ..Default::default()
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    let row = ui.debug_bounds("sftp-mc-dir-7").expect("last candidate visible");
    assert!(row.bottom() <= list.bottom(), "{row:?} {list:?}");
    click(&mut ui, "sftp-mc-dir-7");
    assert!(ui.read(|cx| matches!(
        &shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::MoveCopy {
            target_dir, suggestions, selected: None, ..
        }) if *target_dir == last && suggestions.is_empty()
    )));
    assert!(root.path().join("source/report.txt").exists());
}

#[::core::prelude::v1::test]
fn toolbar_focus_keeps_file_navigation_but_filter_input_owns_its_keys() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let selected = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).sftp_state.selected_paths(Left))
        };
        // Toggle a toolbar setting without first clicking a file.
        click(&mut ui, "sftp-hidden-left");
        ui.simulate_keystrokes("r");
        assert_eq!(
            selected(&mut ui),
            [root.path().join("source/report.txt").to_str().unwrap()],
            "toolbar focus must allow typeahead, tree={tree}"
        );
        ui.simulate_keystrokes("shift-up");
        assert_eq!(selected(&mut ui).len(), 2);
        ui.simulate_keystrokes("down");
        assert_eq!(
            selected(&mut ui),
            [root.path().join("source/report.txt").to_str().unwrap()]
        );
        click(&mut ui, "sftp-filter-left");
        ui.simulate_keystrokes("e");
        ui.run_until_parked();
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            assert_eq!(tab.filter_query, "e");
        });
        ui.simulate_keystrokes("backspace");
        ui.run_until_parked();
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            assert!(tab.filter_query.is_empty());
            assert_eq!(tab.current_path, root.path().join("source").to_str().unwrap());
        });
    }
}

#[::core::prelude::v1::test]
fn sftp_row_menu_reacts_to_live_shortcut_changes_without_reopening() {
    for (tree, folder, selected) in [
        (false, false, true),
        (false, true, true),
        (false, true, false),
        (true, false, true),
        (true, true, true),
        (true, false, false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (_app, _shell, mut ui) = fixture(root.path(), tree);
        let mut prefs = netcatty_domain::models::AppSettings::default();
        prefs.extras.insert("hotkeyScheme".into(), "pc".into());
        prefs.custom_key_bindings.insert(
            "sftp-open".into(),
            serde_json::from_value(serde_json::json!({"pc":"Ctrl + O"})).unwrap(),
        );
        ui.update(|w, cx| {
            w.activate_window();
            FileShortcuts::publish(Some(&prefs), cx);
        });
        let row = |dir| if dir { "sftp-row-left-0" } else { "sftp-row-left-1" };
        click(&mut ui, row(folder == selected));
        mouse(&mut ui, row(folder), MouseButton::Right, false);
        let can_open = selected && (tree || folder);
        for disabled in [false, true] {
            if disabled {
                prefs.extras.insert("hotkeyScheme".into(), "disabled".into());
                ui.update(|_, cx| FileShortcuts::publish(Some(&prefs), cx));
                ui.run_until_parked();
            }
            ui.update(|w, cx| w.render_frame(cx));
            assert!(ui.debug_bounds("sftp-ctx-copy-path-left").is_some());
            for (marker, visible) in [
                ("sftp-menu-hint-sftp-open-Ctrl+O", can_open && !disabled),
                ("sftp-menu-hint-sftp-open-Enter", can_open && disabled),
                ("sftp-menu-hint-sftp-rename-F2", selected && !disabled),
                ("sftp-menu-hint-sftp-delete-Delete", selected && !disabled),
                ("sftp-menu-hint-sftp-refresh-F5", !tree && !disabled),
            ] {
                assert_eq!(
                    ui.debug_bounds(marker).is_some(),
                    visible,
                    "{marker} tree={tree} folder={folder} selected={selected} disabled={disabled}"
                );
            }
        }
    }
}

#[::core::prelude::v1::test]
fn sftp_tree_edit_rechecks_nested_entry_and_opens_the_clicked_file() {
    use crate::chrome::sftp::state::FileMenuCommand;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    ui.update(|w, _| w.activate_window());
    let folder = root.path().join("source/folder");
    let image = folder.join("photo.HEIC");
    let text = folder.join("report.txt");
    fs::write(&image, b"image").unwrap();
    fs::write(&text, b"nested report").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "nested rows", |ui| {
        ui.debug_bounds("sftp-row-left-3").is_some()
    });
    for (row, path) in [("sftp-row-left-0", &folder), ("sftp-row-left-1", &image)] {
        mouse(&mut ui, row, MouseButton::Right, false);
        assert!(ui.debug_bounds("sftp-ctx-open-left").is_some());
        assert!(ui.debug_bounds("sftp-ctx-edit-left").is_none());
        ui.simulate_keystrokes("escape");
        ui.run_until_parked();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(
                    SftpAction::FileMenu {
                        side: Left,
                        target: path.to_str().unwrap().into(),
                        command: FileMenuCommand::Edit,
                    },
                    cx,
                );
                assert!(s.editor_state.modal.is_none());
            });
        });
    }

    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(
                SftpAction::FileMenu {
                    side: Left,
                    target: folder.to_str().unwrap().into(),
                    command: FileMenuCommand::OpenWith,
                },
                cx,
            );
            assert!(s.editor_state.file_opener.is_none());
            assert!(s.editor_open_request.is_none());
        });
    });
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-open-with-left");
    ui.read(|cx| {
        let s = shell.read(cx);
        assert_eq!(s.editor_open_request.as_ref().unwrap().path, image.to_str().unwrap());
        assert_eq!(s.editor_state.file_opener.as_ref().unwrap().file_name, "photo.HEIC");
    });
    click(&mut ui, "file-opener-cancel-btn");

    // The root has a report.txt, too. Only the clicked child's content should load.
    mouse(&mut ui, "sftp-row-left-2", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-edit-left");
    wait(&mut ui, "nested editor", |ui| {
        ui.read(|cx| {
            shell.read(cx).editor_state.modal.as_ref().is_some_and(|modal| !modal.loading)
        })
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        let modal = s.editor_state.modal.as_ref().unwrap();
        assert_eq!(modal.file_path, text.to_str().unwrap());
        assert_eq!(modal.content, "nested report");
        assert_eq!(modal.sftp_tab_id, s.sftp_state.left.active_tab().unwrap().id);
    });
}

#[::core::prelude::v1::test]
fn sftp_tree_external_editor_targets_nested_remote_entries_only() {
    use crate::chrome::sftp::state::SftpPopover;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    ui.update(|w, _| w.activate_window());
    let folder = root.path().join("source/folder");
    fs::write(folder.join("测试 file.txt"), b"hello").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    for local in [true, false] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.sftp_state.left.active_tab_mut().unwrap().is_local = local;
                cx.notify();
            });
            w.render_frame(cx);
        });
        mouse(&mut ui, "sftp-tree-parent-left", MouseButton::Right, false);
        let editor = "sftp-ctx-external-editor-left";
        assert!(ui.debug_bounds(editor).is_none());
        for (row, path) in [
            ("sftp-row-left-0", folder.clone()),
            ("sftp-row-left-1", folder.join("测试 file.txt")),
        ] {
            mouse(&mut ui, row, MouseButton::Right, false);
            assert_eq!(ui.debug_bounds(editor).is_some(), !local);
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                let Some(SftpPopover::ContextMenu { entry_path, .. }) = &state.active_popover else {
                    panic!("missing context menu for {row}");
                };
                assert_eq!(entry_path.as_deref(), path.to_str());
            });
            ui.simulate_keystrokes("escape");
            ui.run_until_parked();
        }
    }
}

#[::core::prelude::v1::test]
fn tree_first_load_shares_request_and_retries_with_one_enter() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let folder = root.path().join("source/folder");
    let path = folder.to_str().unwrap();
    click(&mut ui, "sftp-row-left-0");
    fs::remove_dir(&folder).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let toggle = SftpAction::ToggleTreeDir {
                side: Left,
                dir_path: path.into(),
            };
            s.handle_sftp_action(toggle.clone(), cx);
            let request = s.sftp_state.left.active_tab().unwrap().tree_requests[path];
            s.handle_sftp_action(toggle, cx);
            let tab = s.sftp_state.left.active_tab().unwrap();
            assert_eq!(tab.tree_requests.get(path), Some(&request));
            assert!(tab.loading_tree_paths.contains(path));
            assert!(!tab.expanded_tree_paths.contains(path));
        });
    });
    wait(&mut ui, "first load failed", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            tab.error_tree_paths.contains(path) && !tab.loading_tree_paths.contains(path)
        })
    });
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(!state.left.active_tab().unwrap().expanded_tree_paths.contains(path));
        assert_eq!(state.selected_paths(Left), [path]);
    });
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("item.txt"), b"child").unwrap();
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "one Enter expands recovered folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        let tab = state.left.active_tab().unwrap();
        assert!(tab.expanded_tree_paths.contains(path));
        assert!(!tab.error_tree_paths.contains(path));
        assert!(tab.tree_requests.is_empty());
        assert!(state.status_banner.is_none());
        assert_eq!(state.selected_paths(Left), [path]);
    });
}

#[::core::prelude::v1::test]
fn tree_reopens_cached_empty_directory_until_refresh_or_transfer() {
    use crate::runtime::sftp_runtime::LiveTransferUpdate;
    use netcatty_transport::types::{TransferDirection, TransferProgress, TransferState};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let folder = root.path().join("source/folder");
    let path = folder.to_str().unwrap();
    let toggle = SftpAction::ToggleTreeDir { side: Left, dir_path: path.into() };
    let open = |ui: &mut VisualTestContext, cached: bool| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(toggle.clone(), cx);
                let tab = s.sftp_state.left.active_tab().unwrap();
                assert_eq!(tab.expanded_tree_paths.contains(path), cached);
                assert_eq!(tab.tree_requests.contains_key(path), !cached);
            });
        });
        wait(ui, "tree open", |ui| ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            tab.expanded_tree_paths.contains(path) && !tab.loading_tree_paths.contains(path)
        }));
    };
    let collapse = |ui: &mut VisualTestContext| {
        click(ui, "sftp-tree-exp-left-0");
        ui.read(|cx| assert!(!shell.read(cx).sftp_state.left.active_tab().unwrap()
            .expanded_tree_paths.contains(path)));
    };
    open(&mut ui, false);
    collapse(&mut ui);
    fs::write(folder.join("first"), b"a").unwrap();
    open(&mut ui, true);
    ui.read(|cx| assert!(shell.read(cx).sftp_state.raw_entries(LOCAL_FS_KEY, path).is_empty()));
    collapse(&mut ui);
    click(&mut ui, "sftp-refresh-left");
    wait(&mut ui, "refresh complete", |ui| ui.read(|cx| {
        !shell.read(cx).sftp_state.left.active_tab().unwrap().loading
    }));
    open(&mut ui, false);
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.raw_entries(LOCAL_FS_KEY, path).len(), 1));
    collapse(&mut ui);
    let dest = folder.join("second");
    fs::write(&dest, b"b").unwrap();
    let mut update = LiveTransferUpdate {
        progress: TransferProgress {
            transfer_id: "tree-refresh".into(),
            direction: TransferDirection::LocalToLocal,
            state: TransferState::Completed,
            source_path: root.path().join("target/second").display().to_string(),
            dest_path: dest.display().to_string(),
            bytes_transferred: 1,
            total_bytes: Some(1),
            bytes_per_sec: 0,
            error: None,
            checkpoint: None,
        },
        pause_guard: None,
        source_label: LOCAL_FS_KEY.into(),
        target_label: LOCAL_FS_KEY.into(),
        details: Default::default(),
    };
    update.details.target_connection_id = Some(LOCAL_FS_KEY.into());
    ui.update(|_, cx| shell.update(cx, |s, cx| s.refresh_transfer_destination(&update, cx)));
    open(&mut ui, false);
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.raw_entries(LOCAL_FS_KEY, path).len(), 2));
    collapse(&mut ui);
    open(&mut ui, true);
    collapse(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, _| {
        s.sftp_controller.register_session(
            LOCAL_FS_KEY,
            "new-session",
            Arc::new(netcatty_transport::sftp::LocalFsSession::new(None)),
        );
    }));
    open(&mut ui, false);
    collapse(&mut ui);
    ui.update(|_, cx| shell.update(cx, |s, _| {
        s.sftp_state.forget_directory_cache(LOCAL_FS_KEY);
    }));
    open(&mut ui, false);
}

#[::core::prelude::v1::test]
fn tree_move_resizing_preserves_draft_suggestions_and_action_order() {
    use crate::chrome::sftp::state::SftpModalState;
    for is_copy in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), true);
        ui.update(|w, _| w.activate_window());
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        mouse_with_modifiers(&mut ui, "sftp-ctx-move-left", MouseButton::Left,
            Modifiers { alt: is_copy, ..Default::default() });
        wait(&mut ui, "move or copy dialog", |ui| ui.debug_bounds("sftp-mc-anchor").is_some());
        let prefix = if is_copy {
            "fol".to_owned()
        } else {
            root.path().join("source/fol").display().to_string()
        };
        ui.simulate_input(&prefix);
        wait(&mut ui, "folder suggestion", |ui| ui.debug_bounds("sftp-mc-dir-0").is_some());
        ui.simulate_keystrokes("down");
        for (width, expected) in [(640., 448.), (639., 512.), (390., 390.), (900., 448.)] {
            ui.simulate_resize(size(px(width), px(800.)));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            let dialog = ui.debug_bounds("sftp-move-copy-dialog").unwrap();
            let input = ui.debug_bounds("sftp-mc-anchor").unwrap();
            let list = ui.debug_bounds("sftp-mc-dir-list").unwrap();
            let cancel = ui.debug_bounds("sftp-mc-cancel").unwrap();
            let submit = ui.debug_bounds("sftp-mc-submit").unwrap();
            assert_eq!(dialog.size.width, px(expected));
            assert_eq!(list.size.width, input.size.width);
            assert!((list.top() - input.bottom() - px(4.)).abs() <= px(1.));
            assert_eq!(submit.size.height, px(36.));
            assert_eq!(cancel.size.height, px(36.));
            assert_eq!(submit.right(), input.right());
            if width < 640. {
                assert_eq!(submit.left(), input.left());
                assert_eq!(cancel.size.width, submit.size.width);
                assert_eq!(cancel.top(), submit.bottom());
            } else {
                assert_eq!(cancel.top(), submit.top());
                assert_eq!(submit.left() - cancel.right(), px(8.));
            }
            ui.read(|cx| {
                assert!(matches!(&shell.read(cx).sftp_state.active_modal,
                    Some(SftpModalState::MoveCopy { target_dir, is_copy: copy, selected: Some(0), .. })
                        if *copy == is_copy && target_dir == &prefix));
            });
        }
        ui.simulate_keystrokes("escape");
        if is_copy {
            wait(&mut ui, "dismiss copy suggestions", |ui| ui.debug_bounds("sftp-mc-dir-list").is_none());
            assert!(ui.debug_bounds("sftp-mc-anchor").is_some());
            ui.simulate_keystrokes("escape");
        }
        wait(&mut ui, "close dialog", |ui| ui.debug_bounds("sftp-mc-anchor").is_none());
        assert_eq!(fs::read(root.path().join("source/report.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn tree_move_dismissed_during_transfer_cannot_close_a_replacement_draft() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let dest = root.path().join("source/folder");
    let path = dest.to_str().unwrap();
    let replacement = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let open = |name: &str| SftpAction::OpenMoveCopyModal {
                side: Left,
                names: vec![name.to_owned()],
                is_copy: false,
            };
            s.sftp_state.apply(open("report.txt"));
            s.sftp_state.apply(SftpAction::SetMoveCopyTarget(path.into()));
            s.handle_sftp_action(SftpAction::SubmitMoveCopy, cx);
            let Some(SftpModalState::MoveCopy { mutation, .. }) = &s.sftp_state.active_modal else {
                panic!("move did not start")
            };
            assert!(mutation.busy);
            let first = mutation.id;
            s.handle_sftp_action(SftpAction::CloseModal, cx);
            assert!(s.sftp_state.active_modal.is_none());
            s.sftp_state.apply(open("folder"));
            s.sftp_state.apply(SftpAction::SetMoveCopyTarget("other".into()));
            let Some(SftpModalState::MoveCopy { mutation, .. }) = &s.sftp_state.active_modal else {
                panic!("replacement did not open")
            };
            assert_ne!(first, mutation.id);
            mutation.id
        })
    });
    wait(&mut ui, "dismissed move published listing", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.raw_entries(LOCAL_FS_KEY, path)
            .iter().any(|entry| entry.name == "report.txt"))
    });
    ui.read(|cx| {
        assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy { mutation, target_dir, error: None, .. })
                if mutation.id == replacement && !mutation.busy && target_dir == "other"));
    });
    assert_eq!(fs::read(dest.join("report.txt")).unwrap(), b"source");
    assert!(!root.path().join("source/report.txt").exists());
}

#[::core::prelude::v1::test]
fn tree_move_submit_trims_pasted_bom_but_preserves_literal_nel() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let ordinary = root.path().join("target/place");
    let literal = root.path().join("target/place\u{85}");
    fs::create_dir(&ordinary).unwrap();
    fs::create_dir(&literal).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.apply(SftpAction::OpenMoveCopyModal {
                side: Left,
                names: vec!["report.txt".into()],
                is_copy: false,
            });
            let blank = "\u{feff} ".to_owned();
            s.handle_sftp_action(SftpAction::SetMoveCopyTarget(blank.clone()), cx);
            s.handle_sftp_action(SftpAction::ConfirmMoveInput(blank), cx);
            assert!(matches!(&s.sftp_state.active_modal,
                Some(SftpModalState::MoveCopy { mutation, lookup: None, error: None, .. }) if !mutation.busy));
            let pasted = format!("\u{feff} {} \u{feff}", literal.display());
            s.handle_sftp_action(SftpAction::ConfirmMoveInput(pasted), cx);
        });
    });
    wait(&mut ui, "move to directory with literal NEL", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(!ordinary.join("report.txt").exists());
    assert_eq!(fs::read(literal.join("report.txt")).unwrap(), b"source");
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn tree_move_relative_prefix_wraps_and_shift_enter_accepts_before_submitting() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    for name in ["Arc A", "Arc B"] {
        fs::create_dir(root.path().join("target").join(name)).unwrap();
    }
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move input", |ui| ui.debug_bounds("sftp-mc-anchor").is_some());
    let prefix = root.path().join("target/arc").display().to_string();
    ui.simulate_input(prefix.trim_start_matches('/'));
    wait(&mut ui, "relative prefix resolved from root", |ui| {
        ui.debug_bounds("sftp-mc-dir-1").is_some()
    });
    for (key, index) in [("down", 0), ("shift-up", 1), ("shift-down", 0), ("up", 1)] {
        ui.simulate_keystrokes(key);
        ui.read(|cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy { selected: Some(i), .. }) if *i == index
        ), "{key} should select {index}"));
    }
    let chosen = ui.read(|cx| {
        let Some(SftpModalState::MoveCopy { suggestions, .. }) =
            &shell.read(cx).sftp_state.active_modal else { panic!("move dialog closed") };
        suggestions[1].clone()
    });
    ui.simulate_keystrokes("shift-enter");
    wait(&mut ui, "accept without submit", |ui| {
        ui.read(|cx| matches!(&shell.read(cx).sftp_state.active_modal,
            Some(SftpModalState::MoveCopy { target_dir, selected: None, suggestions, .. })
                if *target_dir == chosen && suggestions.is_empty()
        ))
    });
    let source = root.path().join("source/report.txt");
    assert_eq!(fs::read(&source).unwrap(), b"source");
    ui.simulate_keystrokes("shift-enter");
    wait(&mut ui, "submit accepted directory", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert!(!source.exists());
    assert_eq!(fs::read(std::path::Path::new(&chosen).join("report.txt")).unwrap(), b"source");
}

#[::core::prelude::v1::test]
fn tree_move_tab_skips_disabled_submit_and_shift_tab_focuses_close() {
    for keys in ["tab tab tab shift-tab", "shift-tab"] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), true);
        ui.update(|w, _| w.activate_window());
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-move-left");
        wait(&mut ui, "move input", |ui| ui.debug_bounds("sftp-mc-anchor").is_some());
        ui.simulate_keystrokes(keys);
        ui.simulate_keystrokes("enter");
        wait(&mut ui, "close via keyboard", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
        });
        assert_eq!(fs::read(root.path().join("source/report.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn tree_move_suggestions_follow_the_source_panes_hidden_setting() {
    use crate::chrome::sftp::state::SftpModalState;
    for show_hidden in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), true);
        let target = root.path().join("target");
        fs::create_dir(target.join(".private")).unwrap();
        ui.update(|w, cx| {
            shell.update(cx, |s, _| {
                s.sftp_state.left.active_tab_mut().unwrap().show_hidden = show_hidden;
                s.sftp_state.right.active_tab_mut().unwrap().show_hidden = !show_hidden;
            });
            w.activate_window();
        });
        mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
        click(&mut ui, "sftp-ctx-move-left");
        wait(&mut ui, "move input", |ui| ui.debug_bounds("sftp-mc-anchor").is_some());
        ui.simulate_input(&format!("{}/", target.display()));
        wait(&mut ui, "visible folder suggested", |ui| ui.debug_bounds("sftp-mc-dir-0").is_some());
        ui.read(|cx| {
            let Some(SftpModalState::MoveCopy { suggestions, .. }) =
                &shell.read(cx).sftp_state.active_modal else { panic!("move dialog closed") };
            assert!(suggestions.iter().any(|s| std::path::Path::new(s) == target.join("folder")));
            assert_eq!(suggestions.iter().any(|s| std::path::Path::new(s) == target.join(".private")), show_hidden);
        });
    }
}

#[::core::prelude::v1::test]
fn tree_move_relative_directory_uses_endpoint_working_directory_for_lookup_and_submit() {
    use crate::chrome::sftp::state::SftpModalState;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let working = tempfile::Builder::new().prefix("move-to-").tempdir_in(".").unwrap();
    let prefix = format!("{}/dest/", working.path().file_name().unwrap().to_str().unwrap());
    let target = working.path().join("dest/child");
    let source = root.path().join("source");
    let decoy = source.join(&prefix);
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(decoy.join("other")).unwrap();
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move input", |ui| ui.debug_bounds("sftp-mc-anchor").is_some());
    ui.simulate_input(&prefix);
    wait(&mut ui, "working directory children", |ui| ui.debug_bounds("sftp-mc-dir-0").is_some());
    ui.read(|cx| assert!(matches!(&shell.read(cx).sftp_state.active_modal,
        Some(SftpModalState::MoveCopy { suggestions, .. })
            if suggestions == &[format!("{prefix}child")]
    )));
    click(&mut ui, "sftp-mc-dir-0");
    click(&mut ui, "sftp-mc-submit");
    wait(&mut ui, "move completed", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.active_modal.is_none())
    });
    assert_eq!(fs::read(target.join("report.txt")).unwrap(), b"source");
    assert!(!source.join("report.txt").exists() && !decoy.join("other/report.txt").exists());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn tree_move_requires_directory_listing_even_when_rename_is_allowed() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let target = root.path().join("dropbox");
    fs::create_dir(&target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o300)).unwrap();
    if fs::read_dir(&target).is_ok() {
        // Privileged runners bypass permission checks.
        fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    fs::write(target.join("can-write"), b"yes").unwrap();
    ui.update(|w, _| w.activate_window());
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Right, false);
    click(&mut ui, "sftp-ctx-move-left");
    wait(&mut ui, "move dialog", |ui| ui.debug_bounds("sftp-mc-submit").is_some());
    ui.simulate_input(target.to_str().unwrap());
    ui.simulate_keystrokes("enter");
    wait(&mut ui, "listing denied", |ui| ui.debug_bounds("sftp-mc-error").is_some());
    fs::set_permissions(&target, fs::Permissions::from_mode(0o700)).unwrap();
    ui.read(|cx| {
        let expected = netcatty_ui::i18n::Messages::current(cx).text("sftp.moveTo.pathNotFound");
        assert!(matches!(&shell.read(cx).sftp_state.active_modal,
            Some(crate::chrome::sftp::state::SftpModalState::MoveCopy { mutation, error: Some(message), .. })
                if !mutation.busy && message == expected
        ));
    });
    assert!(!target.join("report.txt").exists());
    assert_eq!(fs::read(root.path().join("source/report.txt")).unwrap(), b"source");
}

#[::core::prelude::v1::test]
fn cached_list_keeps_parent_and_virtual_scroll_until_double_click_goes_up() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir_all(&source).unwrap();
    // The fixture supplies two more entries. Only ".." tips this list over 50.
    for i in 0..48 {
        fs::write(source.join(format!("item-{i}")), []).unwrap();
    }
    let (_app, shell, mut ui) = fixture(root.path(), false);
    for (loading, error) in [(true, None), (false, Some("Listing unavailable"))] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                tab.loading = loading;
                tab.error = error.map(String::from);
                cx.notify();
            });
            w.render_frame(cx);
        });
        assert!(ui.debug_bounds("sftp-list-virtual-left").is_some());
        assert!(ui.debug_bounds("sftp-parent-left").is_some());
    }
    assert!(ui.debug_bounds("sftp-listing-retry-left").is_some());
    mouse(&mut ui, "sftp-parent-left", MouseButton::Left, false);
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.left.active_tab().unwrap().current_path, source.to_str().unwrap());
        assert!(state.selected_paths(Left).is_empty());
    });
    mouse_with_count(&mut ui, "sftp-parent-left", MouseButton::Left, Modifiers::default(), 2);
    wait(&mut ui, "parent listing after a failed refresh", |ui| {
        ui.read(|cx| {
            let tab = shell.read(cx).sftp_state.left.active_tab().unwrap();
            !tab.loading && tab.error.is_none() && tab.current_path == root.path().to_str().unwrap()
        })
    });
}

#[::core::prelude::v1::test]
fn matched_shortcuts_stay_in_the_focused_pane_even_without_an_actionable_selection() {
    for tree in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), tree);
        let mut prefs = netcatty_domain::models::AppSettings::default();
        prefs.extras.insert("hotkeyScheme".into(), "pc".into());
        ui.update(|w, cx| {
            w.activate_window();
            FileShortcuts::publish(Some(&prefs), cx);
        });
        click(&mut ui, "sftp-row-right-1");
        let press = |ui: &mut VisualTestContext, key: &'static str| {
            let keystroke = Keystroke::parse(key).unwrap();
            let result = ui.update(|w, cx| {
                w.dispatch_event(gpui_kit::PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }), cx)
            });
            assert!(result.default_prevented && !result.propagate, "{key}, tree={tree}");
            ui.simulate_event(KeyUpEvent { keystroke });
            ui.run_until_parked();
        };
        press(&mut ui, "ctrl-enter");
        mouse(&mut ui, "sftp-row-right-1", MouseButton::Left, true);
        ui.read(|cx| assert!(shell.read(cx).sftp_state.selected_paths(Right).is_empty()));
        for key in ["delete", "f2", "ctrl-enter"] {
            press(&mut ui, key);
        }
        ui.read(|cx| assert!(shell.read(cx).sftp_state.active_modal.is_none()));
        ui.simulate_keystrokes("ctrl-shift-n");
        wait(&mut ui, "new folder in focused pane", |ui| {
            ui.debug_bounds("sftp-new-submit").is_some()
        });
        ui.read(|cx| {
            let Some(SftpModalState::NewEntry { side, is_folder, directory, name, .. }) =
                &shell.read(cx).sftp_state.active_modal else { panic!("missing folder dialog") };
            assert_eq!(*side, Right);
            assert!(*is_folder && name.is_empty());
            assert_eq!(directory, root.path().join("target").to_str().unwrap());
        });
    }
}
