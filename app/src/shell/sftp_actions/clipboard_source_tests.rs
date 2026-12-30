use super::*;

#[::core::prelude::v1::test]
fn cut_rejects_a_closed_or_moved_source_even_with_another_local_tab() {
    for moving in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), false);
        let path = root.path().join("source/report.txt");
        let dest = root.path().join("target/report.txt");
        fs::remove_file(&dest).unwrap();
        click(&mut ui, "sftp-row-left-1");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                let tab_id = s.sftp_state.left.active_tab_id.clone();
                let target = s.sftp_state.right.active_tab_id.clone();
                s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
                assert!(s.sftp_state.clipboard.is_some());
                s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
                if moving {
                    s.sftp_state
                        .apply(SftpAction::MoveTabToOtherSide { side: Left, tab_id });
                    s.sftp_state.apply(SftpAction::SelectTab {
                        side: Right,
                        tab_id: target,
                    });
                } else {
                    s.sftp_state
                        .apply(SftpAction::CloseTab { side: Left, tab_id });
                }
                s.handle_sftp_action(SftpAction::PasteClipboard(Right), cx);
            })
        });
        wait(
            &mut ui,
            "stale paste rejected or unexpected move completed",
            |ui| dest.exists() || ui.read(|cx| shell.read(cx).sftp_state.status_banner.is_some()),
        );
        assert!(
            !dest.exists(),
            "stale paste wrote a destination after source tab was closed or moved"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "source");
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert_eq!(
                state.status_banner.as_deref(),
                Some("Paste source is no longer available.")
            );
            assert!(state.transfers.is_empty());
        });
    }
}

#[::core::prelude::v1::test]
fn cut_from_background_tab_uses_the_original_directory_and_clears_on_success() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let path = root.path().join("source/report.txt");
    let dest = root.path().join("target/report.txt");
    fs::remove_file(&dest).unwrap();
    click(&mut ui, "sftp-row-left-1");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
            assert!(s.sftp_state.clipboard.is_some());
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.navigate_to(root.path().join("source/folder").to_str().unwrap());
            tab.confirm_directory();
            s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
            s.handle_sftp_action(SftpAction::PasteClipboard(Right), cx);
        })
    });
    wait(&mut ui, "background cut completed", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.clipboard.is_none())
    });
    assert!(!path.exists());
    assert_eq!(fs::read_to_string(dest).unwrap(), "source");
}

#[::core::prelude::v1::test]
fn reconnecting_local_in_the_same_tab_cannot_reactivate_an_old_copy() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    click(&mut ui, "sftp-row-left-1");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let tab_id = s.sftp_state.left.active_tab_id.clone();
            s.handle_sftp_action(SftpAction::CopySelected(Left), cx);
            assert!(s.sftp_state.clipboard.is_some());
            s.sftp_state.apply(SftpAction::SwitchTabTarget {
                side: Left,
                tab_id: tab_id.clone(),
                target: crate::chrome::sftp::state::SftpSwitchTarget::Local,
            });
            assert_eq!(s.sftp_state.left.active_tab_id, tab_id);
            s.handle_sftp_action(SftpAction::PasteNativeClipboard(Right), cx);
            assert_eq!(
                s.sftp_state.status_banner.as_deref(),
                Some("Paste source is no longer available.")
            );
            assert!(s.sftp_state.transfers.is_empty());
        })
    });
}

#[::core::prelude::v1::test]
fn same_tab_paste_blocks_the_whole_batch_before_writing_a_sibling() {
    for cut in [true, false] {
        for alias in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let (_app, shell, mut ui) = fixture(root.path(), false);
            let source = root.path().join("source");
            let nested = source.join("folder/inside");
            fs::create_dir(&nested).unwrap();
            let target = if alias {
                let path = source.join("alias");
                #[cfg(unix)]
                std::os::unix::fs::symlink(&nested, &path).unwrap();
                path
            } else {
                nested.clone()
            };
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    for (name, additive) in [("report.txt", false), ("folder", true)] {
                        s.sftp_state.apply(SftpAction::SelectEntry {
                            side: Left,
                            name: name.into(),
                            additive,
                            range: false,
                        });
                    }
                    s.handle_sftp_action(
                        if cut {
                            SftpAction::CutSelected(Left)
                        } else {
                            SftpAction::CopySelected(Left)
                        },
                        cx,
                    );
                    let clip = s.sftp_state.clipboard.as_mut().unwrap();
                    assert_eq!(clip.entries.len(), 2);
                    // Ensure the valid sibling would have been written first.
                    clip.entries.sort_by_key(|entry| entry.is_directory);
                    assert_eq!(clip.entries[0].name, "report.txt");
                    let tab = s.sftp_state.left.active_tab_mut().unwrap();
                    tab.navigate_to(target.to_str().unwrap());
                    tab.confirm_directory();
                    s.sftp_state.status_banner = None;
                    s.handle_sftp_action(SftpAction::PasteClipboard(Left), cx);
                })
            });
            wait(&mut ui, "nested batch rejected", |ui| {
                ui.read(|cx| shell.read(cx).sftp_state.status_banner.is_some())
            });
            assert_eq!(fs::read(source.join("report.txt")).unwrap(), b"source");
            assert!(!nested.join("report.txt").exists());
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                assert!(state
                    .status_banner
                    .as_deref()
                    .unwrap()
                    .starts_with("A folder can't be"));
                assert!(state.transfers.is_empty());
                assert_eq!(state.clipboard.as_ref().unwrap().entries.len(), 2);
            });
        }
    }
}

#[::core::prelude::v1::test]
fn same_tab_paste_only_moves_to_a_still_connected_destination() {
    for switch in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), false);
        let source = root.path().join("source");
        let target = source.join("folder");
        click(&mut ui, "sftp-row-left-1");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                tab.navigate_to(target.to_str().unwrap());
                tab.confirm_directory();
                s.sftp_state.status_banner = None;
                s.handle_sftp_action(SftpAction::PasteClipboard(Left), cx);
                if switch {
                    s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
                }
            })
        });
        wait(&mut ui, "checked cut finished", |ui| {
            ui.read(|cx| {
                let state = &shell.read(cx).sftp_state;
                if switch {
                    state.status_banner.as_deref()
                        == Some("Paste cancelled: the destination connection changed.")
                } else {
                    state.clipboard.is_none()
                }
            })
        });
        assert_eq!(source.join("report.txt").exists(), switch);
        assert_eq!(target.join("report.txt").exists(), !switch);
    }
}

#[::core::prelude::v1::test]
fn cut_progress_removes_duplicate_before_next_conflict_and_preserves_skipped_source() {
    use crate::chrome::overlays::ToastHub;
    const NOTICE: &str = "Some items could not be transferred and were kept in the clipboard.";
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let src = root.path().join("source");
    let dst = root.path().join("target");
    fs::write(src.join("second.txt"), "incoming").unwrap();
    fs::write(dst.join("second.txt"), "existing").unwrap();
    let before: Vec<_> = ToastHub::global().snapshot().into_iter().map(|item| item.id.clone()).collect();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let source = src.to_str().unwrap();
            let entries = TokioRuntime::handle(cx)
                .block_on(s.sftp_controller.list_dir(LOCAL_FS_KEY, source))
                .unwrap();
            s.sftp_state.set_directory_entries(LOCAL_FS_KEY, source, entries);
            let tab = s.sftp_state.left.active_tab_mut().unwrap();
            tab.selected_names.insert("report.txt".into());
            tab.selected_names.insert("second.txt".into());
            s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
            s.handle_sftp_action(SftpAction::PasteClipboard(Right), cx);
        });
    });
    wait(&mut ui, "cut conflict on first file", |ui| {
        ui.debug_bounds("sftp-conflict-apply-all").is_some()
    });
    click(&mut ui, "sftp-conflict-rename");
    let pending = |ui: &mut VisualTestContext| {
        ui.read(|cx| {
            shell.read(cx).sftp_state.clipboard.as_ref().is_some_and(|clip| {
                clip.entries.len() == 1 && clip.entries[0].name == "second.txt"
            })
        })
    };
    wait(&mut ui, "first item already removed while second waits", |ui| {
        ui.debug_bounds("sftp-conflict-skip").is_some()
            && ui.debug_bounds("sftp-conflict-apply-all").is_none()
            && pending(ui)
    });
    assert_eq!(fs::read(dst.join("report (copy).txt")).unwrap(), b"source");
    assert_eq!(fs::read(dst.join("report.txt")).unwrap(), b"target");
    assert!(!src.join("report.txt").exists());
    click(&mut ui, "sftp-conflict-skip");
    let notice = || ToastHub::global().snapshot().into_iter()
        .find(|item| item.message == NOTICE && !before.contains(&item.id));
    wait(&mut ui, "partial cut completion notice", |_| notice().is_some());
    ToastHub::global().dismiss(&notice().unwrap().id);
    assert!(pending(&mut ui));
    assert_eq!(fs::read(src.join("second.txt")).unwrap(), b"incoming");
    assert_eq!(fs::read(dst.join("second.txt")).unwrap(), b"existing");
}

#[::core::prelude::v1::test]
fn tree_clipboard_mixed_parents_explain_rejection_and_preserve_both_clipboards() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use super::shortcut_tests::mouse;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    fs::write(root.path().join("source/folder/item"), b"child").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded folder", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    let [copy, cut] = if cfg!(target_os = "macos") {
        ["cmd-c", "cmd-x"]
    } else {
        ["ctrl-c", "ctrl-x"]
    };
    click(&mut ui, "sftp-row-left-2");
    ui.simulate_keystrokes(copy);
    let previous = ui.read(|cx| shell.read(cx).sftp_state.clipboard.clone().unwrap());
    assert_eq!(previous.entries[0].name, "report.txt");
    ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("external".into())));
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
    let hub = ToastHub::global();
    for (key, operation) in [(copy, "copied"), (cut, "cut")] {
        ui.simulate_keystrokes(key);
        let message = format!("Tree selection across multiple folders can't be {operation} with shortcuts yet.");
        let notice = hub.snapshot().into_iter().find(|t| t.message == message).unwrap();
        assert_eq!(notice.title.as_deref(), Some("SFTP"));
        assert_eq!(notice.kind, ToastKind::Info);
        hub.dismiss(&notice.id);
        ui.update(|_, cx| {
            assert_eq!(shell.read(cx).sftp_state.clipboard.as_ref(), Some(&previous));
            assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("external"));
        });
    }
}

#[::core::prelude::v1::test]
fn same_tab_file_copy_resolves_duplicates_and_allows_subfolders() {
    for nested in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), false);
        let src = root.path().join("source");
        click(&mut ui, "sftp-row-left-1");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::CopySelected(Left), cx);
                if nested {
                    let tab = s.sftp_state.left.active_tab_mut().unwrap();
                    tab.navigate_to(src.join("folder").to_str().unwrap());
                    tab.confirm_directory();
                }
                s.handle_sftp_action(SftpAction::PasteClipboard(Left), cx);
            });
        });
        let dest = src.join(if nested { "folder/report.txt" } else { "report (copy).txt" });
        if !nested {
            wait(&mut ui, "same-folder conflict", |ui| {
                ui.debug_bounds("sftp-conflict-rename").is_some()
            });
            click(&mut ui, "sftp-conflict-rename");
        }
        wait(&mut ui, "file copied", |_| fs::read(&dest).is_ok_and(|v| v == b"source"));
        assert_eq!(fs::read(src.join("report.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn same_tab_cut_rejects_current_folder_and_unresolvable_destination() {
    for missing in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = fixture(root.path(), false);
        let src = root.path().join("source");
        click(&mut ui, "sftp-row-left-1");
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                let path = src.join(if missing { "missing" } else { "folder/../" });
                tab.navigate_to(path.to_str().unwrap());
                tab.confirm_directory();
                s.sftp_state.status_banner = None;
                s.handle_sftp_action(SftpAction::PasteClipboard(Left), cx);
            });
        });
        wait(&mut ui, "cut rejected", |ui| {
            ui.read(|cx| shell.read(cx).sftp_state.status_banner.is_some())
        });
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            assert!(state.transfers.is_empty() && state.clipboard.is_some());
            assert_eq!(state.status_banner.as_ref().unwrap().contains("already"), !missing);
        });
        assert_eq!(fs::read(src.join("report.txt")).unwrap(), b"source");
    }
}

#[::core::prelude::v1::test]
fn pending_paste_distinguishes_lost_source_from_changed_target_and_pins_checked_path() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    for copy in [false, true] {
        for (change, expected) in [
            ("navigate", None),
            ("switch", Some("Paste cancelled: the destination connection changed.")),
            ("close", Some("Paste source is no longer available.")),
            ("reconnect", Some("Paste source is no longer available.")),
        ] {
            let root = tempfile::tempdir().unwrap();
            let (_app, shell, mut ui) = fixture(root.path(), false);
            let source = root.path().join("source");
            let checked = source.join("folder");
            let later = root.path().join("later");
            fs::create_dir(&later).unwrap();
            click(&mut ui, "sftp-row-left-1");
            let before = ToastHub::global().snapshot();
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    let action = if copy { SftpAction::CopySelected(Left) } else { SftpAction::CutSelected(Left) };
                    s.handle_sftp_action(action, cx);
                    let tab = s.sftp_state.left.active_tab_mut().unwrap();
                    let tab_id = tab.id.clone();
                    tab.navigate_to(checked.to_str().unwrap());
                    tab.confirm_directory();
                    s.sftp_state.status_banner = None;
                    s.handle_sftp_action(SftpAction::PasteClipboard(Left), cx);
                    // Change state before the asynchronous check can touch the UI again.
                    match change {
                        "navigate" => {
                            let tab = s.sftp_state.left.active_tab_mut().unwrap();
                            tab.navigate_to(later.to_str().unwrap());
                            tab.confirm_directory();
                        }
                        "reconnect" => s.sftp_state.left.active_tab_mut().unwrap().reconnecting = true,
                        _ => {
                            s.sftp_state.apply(SftpAction::OpenLocalTab(Left));
                            if change == "close" {
                                s.sftp_state.apply(SftpAction::CloseTab { side: Left, tab_id });
                            }
                        }
                    }
                });
            });
            if let Some(message) = expected {
                wait(&mut ui, "pending paste cancellation", |_| {
                    ToastHub::global().snapshot().iter().any(|t| {
                        t.kind == ToastKind::Info && t.title.as_deref() == Some("SFTP")
                            && t.message == message && !before.iter().any(|old| old.id == t.id)
                    })
                });
                ui.read(|cx| assert!(shell.read(cx).sftp_state.transfers.is_empty()));
                assert!(!checked.join("report.txt").exists());
            } else {
                wait(&mut ui, "paste at checked path", |_| {
                    fs::read(checked.join("report.txt")).is_ok_and(|v| v == b"source")
                });
            }
            assert!(!later.join("report.txt").exists());
            assert_eq!(source.join("report.txt").exists(), copy || expected.is_some());
        }
    }
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn cut_retains_source_when_conflict_copy_succeeds_but_cleanup_is_denied() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use std::os::unix::fs::PermissionsExt;
    struct Restore(std::path::PathBuf, fs::Permissions);
    impl Drop for Restore {
        fn drop(&mut self) { let _ = fs::set_permissions(&self.0, self.1.clone()); }
    }
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let source = root.path().join("source");
    let target = root.path().join("target");
    let _restore = Restore(source.clone(), fs::metadata(&source).unwrap().permissions());
    fs::set_permissions(&source, fs::Permissions::from_mode(0o500)).unwrap();
    // Privileged test runners can bypass directory permissions.
    if fs::write(source.join("probe"), b"").is_ok() { return; }
    let before = ToastHub::global().snapshot();
    click(&mut ui, "sftp-row-left-1");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::CutSelected(Left), cx);
            s.handle_sftp_action(SftpAction::PasteClipboard(Right), cx);
        });
    });
    wait(&mut ui, "choose duplicate", |ui| ui.debug_bounds("sftp-conflict-rename").is_some());
    click(&mut ui, "sftp-conflict-rename");
    wait(&mut ui, "cleanup failure notice", |_| {
        ToastHub::global().snapshot().iter().any(|t| {
            t.kind == ToastKind::Info && t.title.as_deref() == Some("SFTP")
                && t.message == "Some items could not be transferred and were kept in the clipboard."
                && !before.iter().any(|old| old.id == t.id)
        })
    });
    ui.read(|cx| {
        let clip = shell.read(cx).sftp_state.clipboard.as_ref().unwrap();
        assert_eq!(clip.entries.len(), 1);
        assert_eq!(clip.entries[0].name, "report.txt");
        assert_eq!(clip.op, SftpClipboardOp::Cut);
    });
    assert_eq!(fs::read(source.join("report.txt")).unwrap(), b"source");
    assert_eq!(fs::read(target.join("report.txt")).unwrap(), b"target");
    assert_eq!(fs::read(target.join("report (copy).txt")).unwrap(), b"source");
}
