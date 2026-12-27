use super::*;

#[::core::prelude::v1::test]
fn merged_directory_refreshes_expanded_destination_without_switching_back() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let source = root.path().join("source/folder");
    let dest = root.path().join("target/folder");
    fs::write(source.join("new.txt"), "incoming").unwrap();
    fs::write(dest.join("old.txt"), "existing").unwrap();
    click(&mut ui, "sftp-tree-exp-right-0");
    wait(&mut ui, "expanded target", |ui| {
        ui.debug_bounds("sftp-row-right-2").is_some()
    });
    click(&mut ui, "sftp-row-left-0");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::TransferSelectedToOpposite(Left), cx)
        })
    });
    wait(&mut ui, "merge", |ui| {
        ui.debug_bounds("sftp-conflict-merge").is_some()
    });
    let warning = ui.debug_bounds("sftp-conflict-dir-warning").unwrap();
    assert!(warning.size.height >= px(46.));
    assert!(warning.bottom() <= ui.debug_bounds("sftp-conflict-merge").unwrap().top());
    click(&mut ui, "sftp-conflict-merge");
    let foreground = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.sftp_state.apply(SftpAction::OpenLocalTab(Right));
            let tab = s.sftp_state.right.active_tab_mut().unwrap();
            tab.navigate_to(root.path().join("source").to_str().unwrap());
            tab.confirm_directory();
            let id = tab.id.clone();
            cx.notify();
            id
        })
    });
    wait(&mut ui, "file on disk", |_| dest.join("new.txt").exists());
    wait(&mut ui, "background tree refresh", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            let entries = state.raw_entries(LOCAL_FS_KEY, dest.to_str().unwrap());
            entries.iter().any(|e| e.name == "new.txt")
                && entries.iter().any(|e| e.name == "old.txt")
        })
    });
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert_eq!(state.right.active_tab_id, foreground);
        assert!(state.right.tabs[0]
            .expanded_tree_paths
            .contains(dest.to_str().unwrap()));
    });
    assert_eq!(fs::read(dest.join("new.txt")).unwrap(), b"incoming");
    assert_eq!(fs::read(dest.join("old.txt")).unwrap(), b"existing");
}

#[::core::prelude::v1::test]
fn only_published_root_updates_refresh_and_rebinding_invalidates_queued_work() {
    use crate::runtime::sftp_runtime::LiveTransferUpdate;
    use netcatty_transport::types::{TransferDirection, TransferProgress, TransferState};
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let dir = root.path().join("target");
    let file = dir.join("arrived.txt");
    fs::write(&file, b"test").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let mut update = LiveTransferUpdate {
                progress: TransferProgress {
                    transfer_id: "local-only".into(),
                    direction: TransferDirection::LocalToLocal,
                    state: TransferState::Running,
                    source_path: root.path().join("source/arrived.txt").display().to_string(),
                    dest_path: file.display().to_string(),
                    bytes_transferred: 4,
                    total_bytes: Some(4),
                    bytes_per_sec: 0,
                    error: None,
                    checkpoint: None,
                },
                pause_guard: None,
                source_label: LOCAL_FS_KEY.into(),
                target_label: "presentation name".into(),
                details: Default::default(),
            };
            update.details.target_connection_id = Some(LOCAL_FS_KEY.into());
            for state in [
                TransferState::Running,
                TransferState::Cancelled,
                TransferState::Paused,
                TransferState::Failed,
            ] {
                update.progress.state = state;
                s.refresh_transfer_destination(&update, cx);
            }
            update.progress.state = TransferState::Completed;
            update.details.parent_id = Some("root".into());
            s.refresh_transfer_destination(&update, cx);
            update.details.parent_id = None;
            update.details.unpublished = true;
            s.refresh_transfer_destination(&update, cx);
            assert!(s.sftp_state.transfer_refreshes.is_empty());
            update.details.unpublished = false;
            for _ in 0..4 {
                s.refresh_transfer_destination(&update, cx);
            }
            let dirs = &s.sftp_state.transfer_refreshes[LOCAL_FS_KEY].1;
            assert_eq!(dirs.len(), 1);
            assert!(dirs.contains(dir.to_str().unwrap()));
            s.sftp_controller.register_session(
                LOCAL_FS_KEY,
                "new-session",
                Arc::new(netcatty_transport::sftp::LocalFsSession::new(None)),
            );
        })
    });
    wait(&mut ui, "stale transfer refresh dropped", |ui| {
        ui.read(|cx| shell.read(cx).sftp_state.transfer_refreshes.is_empty())
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s
            .sftp_state
            .raw_entries(LOCAL_FS_KEY, dir.to_str().unwrap())
            .iter()
            .any(|e| e.name == "arrived.txt"));
        assert!(s
            .sftp_controller
            .cached_entries(LOCAL_FS_KEY, dir.to_str().unwrap())
            .is_empty());
    });
}

#[::core::prelude::v1::test]
fn opposite_copy_reports_unavailable_targets_and_resumes_after_reconnect() {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::chrome::sftp::SftpConnectionStatus::*;
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), false);
    let target = root.path().join("target/report.txt");
    fs::remove_file(&target).unwrap();
    click(&mut ui, "sftp-row-left-1");
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let single = SftpAction::TransferEntryToOpposite { side: Left, name: "report.txt".into() };
            let selected = SftpAction::TransferSelectedToOpposite(Left);
            let expected = crate::chrome::i18n::Messages::current(cx)
                .text("sftp.copyToOtherPane.unavailable").to_owned();
            for (status, reconnecting, absent) in [
                (Idle, false, false), (Connecting, false, false), (Failed, false, false),
                (Connected, true, false), (Connected, false, true),
            ] {
                let pane = &mut s.sftp_state.right;
                let tab = pane.active_tab_mut().unwrap();
                tab.connection_status = status;
                tab.reconnecting = reconnecting;
                let removed = absent.then(|| std::mem::take(&mut pane.tabs));
                for action in [&single, &selected] {
                    let before = ToastHub::global().snapshot();
                    s.handle_sftp_action(action.clone(), cx);
                    assert!(ToastHub::global().snapshot().iter().any(|item| {
                        item.kind == ToastKind::Info && item.title.as_deref() == Some("SFTP")
                            && item.message == expected && !before.iter().any(|t| t.id == item.id)
                    }), "{status:?} reconnecting={reconnecting} absent={absent}");
                    assert!(s.sftp_state.transfers.is_empty());
                    assert!(!target.exists());
                }
                if let Some(tabs) = removed { s.sftp_state.right.tabs = tabs; }
            }
            s.handle_sftp_action(selected, cx);
        });
    });
    wait(&mut ui, "connected copy", |_| fs::read(&target).is_ok_and(|v| v == b"source"));
}

#[::core::prelude::v1::test]
fn file_transfer_reloads_the_destination_tree_but_not_other_local_tabs() {
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let source = root.path().join("source/folder");
    let target = root.path().join("target/folder");
    let report = root.path().join("target/report.txt");
    fs::remove_file(&report).unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    click(&mut ui, "sftp-tree-exp-right-0");
    wait(&mut ui, "both empty branches expanded", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            [(Left, &source), (Right, &target)].iter().all(|(side, path)| {
                state.pane(*side).active_tab().unwrap().expanded_tree_paths
                    .contains(path.to_str().unwrap())
            })
        })
    });
    // Simulate independent server changes while the transfer runs.
    fs::write(source.join("unrelated"), b"left").unwrap();
    fs::write(target.join("arrived"), b"right").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.handle_sftp_action(SftpAction::TransferEntryToOpposite {
                side: Left,
                name: "report.txt".into(),
            }, cx);
        })
    });
    wait(&mut ui, "destination subtree refreshed", |ui| {
        ui.read(|cx| {
            let state = &shell.read(cx).sftp_state;
            state.transfer_refreshes.is_empty()
                && state.raw_entries(LOCAL_FS_KEY, target.to_str().unwrap())
                    .iter().any(|entry| entry.name == "arrived")
        })
    });
    assert_eq!(fs::read(report).unwrap(), b"source");
    ui.read(|cx| {
        let state = &shell.read(cx).sftp_state;
        assert!(state.raw_entries(LOCAL_FS_KEY, source.to_str().unwrap()).is_empty());
    });
}

#[::core::prelude::v1::test]
fn tree_copy_to_other_pane_keeps_a_selected_child_as_a_separate_root() {
    use super::shortcut_tests::mouse;

    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = fixture(root.path(), true);
    let source = root.path().join("source/folder/child.txt");
    let dest = root.path().join("target");
    fs::write(&source, b"nested").unwrap();
    click(&mut ui, "sftp-tree-exp-left-0");
    wait(&mut ui, "expanded source", |ui| {
        ui.debug_bounds("sftp-row-left-2").is_some()
    });
    click(&mut ui, "sftp-row-left-0");
    mouse(&mut ui, "sftp-row-left-1", MouseButton::Left, true);
    mouse(&mut ui, "sftp-row-left-0", MouseButton::Right, false);
    let selection = ui.read(|cx| shell.read(cx).sftp_state.action_paths(Left));
    assert_eq!(selection.len(), 2);
    click(&mut ui, "sftp-ctx-tx-left");
    wait(&mut ui, "merge existing folder", |ui| {
        ui.debug_bounds("sftp-conflict-merge").is_some()
    });
    click(&mut ui, "sftp-conflict-merge");
    wait(&mut ui, "selected folder and independent child", |_| {
        ["folder/child.txt", "child.txt"]
            .iter()
            .all(|name| fs::read(dest.join(name)).is_ok_and(|bytes| bytes == b"nested"))
    });
    assert_eq!(fs::read(source).unwrap(), b"nested");
    assert_eq!(fs::read(dest.join("report.txt")).unwrap(), b"target");
    ui.read(|cx| assert_eq!(shell.read(cx).sftp_state.action_paths(Left), selection));
}
