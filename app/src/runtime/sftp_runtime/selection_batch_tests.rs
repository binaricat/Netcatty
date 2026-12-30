use super::*;
use crate::chrome::sftp::state::SftpAction;
use std::{fs, time::Duration};

#[tokio::test]
async fn independent_destinations_queue_together_and_cancelling_one_preserves_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dir = tmp.path().join("dst");
    fs::create_dir(&dir).unwrap();
    let dest = dir.to_str().unwrap();
    let paths = ["one", "two"].map(|name| {
        let p = tmp.path().join(name);
        fs::write(&p, name).unwrap();
        p.to_str().unwrap().to_owned()
    });
    let plan = ctrl
        .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dest, &paths, false)
        .await;
    assert!(!plan.has_pending_conflicts());
    ctrl.set_transfer_concurrency(2);
    let gate = &ctrl.concurrency_gate;
    let slot1 = gate.acquire(&CancellationToken::new()).await.unwrap();
    let slot2 = gate.acquire(&CancellationToken::new()).await.unwrap();
    let updates = ctrl.progress_events();
    let controller = &ctrl;
    let copy = |path| async move {
        controller
            .copy_or_move_to_directory(
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                path,
                dest,
                false,
                SftpPaneSide::Right,
                &mut SftpBatchConflicts::default(),
            )
            .await
    };
    let controls = async {
        let mut first = None;
        for _ in 0..2 {
            let update = updates.recv().await.unwrap();
            assert_eq!(update.progress.state, TransferState::Queued);
            if update.progress.source_path == paths[0] {
                first = Some(update.progress.transfer_id);
            }
        }
        assert!(!dir.join("one").exists() && !dir.join("two").exists());
        assert!(ctrl.cancel_transfer(first.as_deref().unwrap()));
        drop((slot1, slot2));
    };
    let (one, two, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(copy(&paths[0]), copy(&paths[1]), controls)
    })
    .await
    .unwrap();
    assert!(!one.unwrap());
    assert!(two.unwrap());
    assert!(!dir.join("one").exists());
    assert_eq!(fs::read(dir.join("two")).unwrap(), b"two");
    assert_eq!(fs::read(&paths[0]).unwrap(), b"one");
    assert!(ctrl
        .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dest, &paths, false)
        .await
        .has_pending_conflicts());
    let same_name = [
        paths[0].clone(),
        tmp.path().join("nested/one").display().to_string(),
    ];
    assert!(ctrl
        .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dest, &same_name, false)
        .await
        .has_pending_conflicts());
}

#[tokio::test]
async fn same_parent_merge_and_overwrite_settle_the_prompt_without_rewriting_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dest = tmp.path().to_str().unwrap();
    fs::create_dir(tmp.path().join("dir")).unwrap();
    fs::write(tmp.path().join("dir/child"), b"keep").unwrap();
    fs::write(tmp.path().join("file"), b"original").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("file", tmp.path().join("link")).unwrap();
    let events = ctrl.runtime_events();
    let updates = ctrl.progress_events();
    for (name, choice) in [
        ("dir", SftpConflictResolution::Merge),
        ("file", SftpConflictResolution::Overwrite),
        #[cfg(unix)]
        ("link", SftpConflictResolution::Overwrite),
    ] {
        let mut state = SftpWorkspaceState::seeded_for_test();
        state.transfers.clear();
        let path = tmp.path().join(name);
        let mut batch = SftpBatchConflicts::default();
        let copy = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            path.to_str().unwrap(),
            dest,
            false,
            SftpPaneSide::Right,
            &mut batch,
        );
        let answer = async {
            let event = events.recv().await.unwrap();
            LiveSftpController::apply_runtime_event(&mut state, event);
            let id = state.transfers[0].id.clone();
            state.apply(SftpAction::ResolveTransferConflict {
                id: id.clone(),
                resolution: choice,
                apply_to_all: false,
            });
            id
        };
        let (outcome, id) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(copy, answer) })
                .await
                .unwrap();
        while let Ok(update) = updates.try_recv() {
            LiveSftpController::apply_transfer_progress_to_workspace(
                &mut state,
                &update.progress,
                &update.source_label,
                &update.target_label,
                update.details,
            );
        }
        assert_eq!(state.queue_active_count(), 0);
        assert_eq!(state.transfers.len(), 1);
        let row = &state.transfers[0];
        assert_eq!(row.id, id);
        if name == "link" {
            assert!(outcome.is_err());
            assert_eq!(row.status, SftpTransferStatus::Failed);
            assert!(!row.can_retry());
            assert_eq!(fs::read_link(path).unwrap(), Path::new("file"));
        } else {
            assert!(outcome.unwrap());
            assert_eq!(row.status, SftpTransferStatus::Completed);
            assert_eq!(row.transferred_bytes, row.total_bytes);
        }
        assert_eq!(fs::read(tmp.path().join("file")).unwrap(), b"original");
        assert_eq!(fs::read(tmp.path().join("dir/child")).unwrap(), b"keep");
    }
}

#[tokio::test]
async fn hidden_metadata_and_dot_directories_follow_the_same_listing_and_completion_toggle() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("private");
    fs::create_dir(&path).unwrap();
    let mut entry = LocalFsSession::new(None)
        .lstat(path.to_str().unwrap())
        .await
        .unwrap();
    entry.hidden = true;
    let hidden = convert_entry(entry);
    let mut dot = hidden.clone();
    dot.hidden = false;
    dot.name = ".dot".into();
    let mut shown = dot.clone();
    shown.name = "public".into();
    let mut state = SftpWorkspaceState::seeded_for_test();
    let tab = state.left.active_tab_mut().unwrap();
    tab.show_hidden = false;
    tab.path_input.clear();
    let dir = tab.current_path.clone();
    let key = tab.fs_key.clone();
    state.set_directory_entries(&key, &dir, vec![hidden, dot, shown]);
    let tab = state.left.active_tab().unwrap();
    assert_eq!(state.visible_entries_for_tab(tab, &dir).len(), 1);
    assert!(!state
        .path_suggestions(tab)
        .iter()
        .any(|(p, _)| p.ends_with("/private")));
    state.apply(SftpAction::ToggleHiddenFiles(SftpPaneSide::Left));
    let tab = state.left.active_tab().unwrap();
    assert_eq!(state.visible_entries_for_tab(tab, &dir).len(), 3);
    assert!(state
        .path_suggestions(tab)
        .iter()
        .any(|(p, _)| p.ends_with("/private")));
}

#[tokio::test]
async fn stopping_on_folder_conflict_preserves_unstarted_directory_and_file_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dst = tmp.path().join("dst");
    fs::create_dir_all(dst.join("duplicate")).unwrap();
    fs::create_dir(tmp.path().join("duplicate")).unwrap();
    fs::create_dir(tmp.path().join("folder")).unwrap();
    fs::write(tmp.path().join("file"), b"contents").unwrap();
    let paths = ["duplicate", "folder", "file"]
        .map(|name| tmp.path().join(name).to_str().unwrap().to_owned());
    let dest = dst.to_str().unwrap();
    let events = ctrl.runtime_events();
    let updates = ctrl.progress_events();
    for source in [LOCAL_FS_KEY, "cached"] {
        if source != LOCAL_FS_KEY {
            ctrl.register_session(source, "test", Arc::new(LocalFsSession::new(None)));
            ctrl.list_dir(source, tmp.path().to_str().unwrap())
                .await
                .unwrap();
        }
        let mut state = SftpWorkspaceState::seeded_for_test();
        state.transfers.clear();
        let mut batch = ctrl
            .prepare_batch_conflicts(source, LOCAL_FS_KEY, dest, &paths, true)
            .await;
        let copy = ctrl.copy_or_move_to_directory(
            source,
            LOCAL_FS_KEY,
            &paths[0],
            dest,
            true,
            SftpPaneSide::Right,
            &mut batch,
        );
        let (result, ()) = tokio::join!(copy, async {
            let event = tokio::time::timeout(Duration::from_secs(3), events.recv())
                .await
                .unwrap()
                .unwrap();
            LiveSftpController::apply_runtime_event(&mut state, event);
            assert!(state.transfers[0].details.is_directory);
            let direction = if source == LOCAL_FS_KEY {
                SftpTransferDirection::LocalCopy
            } else {
                SftpTransferDirection::Download
            };
            assert_eq!(state.transfers[0].direction, direction);
            state.apply(SftpAction::ResolveConflict(SftpConflictResolution::Stop));
            assert_eq!(state.transfers[0].status, SftpTransferStatus::Cancelled);
        });
        assert!(matches!(result, Err(TransportError::Cancelled)));
        while let Ok(update) = updates.try_recv() {
            LiveSftpController::apply_transfer_progress_to_workspace(
                &mut state,
                &update.progress,
                &update.source_label,
                &update.target_label,
                update.details,
            );
        }
        assert_eq!(state.transfers.len(), 3);
        for row in &state.transfers {
            assert_eq!(row.status, SftpTransferStatus::Cancelled);
            assert_eq!(row.details.is_directory, row.file_name != "file");
            if row.file_name == "file" {
                assert_eq!(row.total_bytes, 8);
            }
        }
        assert!(!dst.join("folder").exists() && !dst.join("file").exists());
        assert!(paths.iter().all(|p| std::path::Path::new(p).exists()));
    }
}

#[tokio::test]
async fn serial_selection_cancels_one_member_or_stops_batch_without_deleting_cut_source() {
    use crate::chrome::sftp::global_center::Command;
    for all in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        ctrl.register_session("dest", "fixture", Arc::new(LocalFsSession::new(None)));
        let dir = tmp.path().join("dest");
        fs::create_dir(&dir).unwrap();
        let dest = dir.to_str().unwrap();
        let paths = ["first", "next"].map(|name| {
            let path = tmp.path().join(name);
            fs::write(&path, name).unwrap();
            path.to_str().unwrap().to_owned()
        });
        ctrl.set_transfer_concurrency(1);
        let slot = ctrl
            .concurrency_gate
            .acquire(&CancellationToken::new())
            .await
            .unwrap();
        let mut batch = ctrl
            .prepare_batch_conflicts(LOCAL_FS_KEY, "dest", dest, &paths, false)
            .await;
        let mut peer = batch.parallel_member();
        let updates = ctrl.progress_events();
        let first = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            "dest",
            &paths[0],
            dest,
            true,
            SftpPaneSide::Right,
            &mut batch,
        );
        let controls = async {
            let update = updates.recv().await.unwrap();
            assert_eq!(update.progress.state, TransferState::Queued);
            let mut state = SftpWorkspaceState::seeded_for_test();
            state.transfers.clear();
            LiveSftpController::apply_transfer_progress_to_workspace(
                &mut state,
                &update.progress,
                &update.source_label,
                &update.target_label,
                update.details,
            );
            let command = if all {
                Command::CancelAll
            } else {
                Command::Cancel
            };
            let action = command.action(&state.transfers[0], false).unwrap();
            match &action {
                SftpAction::CancelTransfer(id) if !all => assert!(ctrl.cancel_transfer(id)),
                SftpAction::CancelTransferBatch(id) if all => {
                    assert!(ctrl.cancel_selection_transfer(id, true))
                }
                _ => panic!("wrong cancellation scope"),
            }
            state.apply(action);
            assert_eq!(state.transfers[0].status, SftpTransferStatus::Cancelled);
            drop(slot);
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(first, controls)
        })
        .await
        .unwrap();
        assert_eq!(fs::read(&paths[0]).unwrap(), b"first");
        assert!(!dir.join("first").exists());
        if all {
            assert!(matches!(result, Err(TransportError::Cancelled)));
            for queued in [&mut batch, &mut peer] {
                assert!(matches!(
                    ctrl.copy_or_move_to_directory(
                        LOCAL_FS_KEY,
                        "dest",
                        &paths[1],
                        dest,
                        true,
                        SftpPaneSide::Right,
                        queued,
                    )
                    .await,
                    Err(TransportError::Cancelled)
                ));
            }
            assert!(!dir.join("next").exists());
            assert_eq!(fs::read(&paths[1]).unwrap(), b"next");
        } else {
            assert!(!result.unwrap());
            assert!(ctrl
                .copy_or_move_to_directory(
                    LOCAL_FS_KEY,
                    "dest",
                    &paths[1],
                    dest,
                    true,
                    SftpPaneSide::Right,
                    &mut batch,
                )
                .await
                .unwrap());
            assert_eq!(fs::read(dir.join("next")).unwrap(), b"next");
            assert!(!std::path::Path::new(&paths[1]).exists());
        }
    }
}

#[tokio::test]
async fn queued_duplicates_reserve_unpublished_names_across_windows_and_release_on_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let file = tmp.path().join("文稿.tar.gz");
    fs::write(&file, b"original").unwrap();
    let first = tmp.path().join("文稿.tar (copy).gz");
    #[cfg(unix)]
    std::os::unix::fs::symlink("missing", &first).unwrap();
    #[cfg(not(unix))]
    fs::write(&first, b"existing").unwrap();
    let second = tmp.path().join("文稿.tar (copy 2).gz");
    let third = tmp.path().join("文稿.tar (copy 3).gz");
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let peer = LiveSftpController::with_local_home(tmp.path().into());
    ctrl.set_transfer_concurrency(1);
    let slot = ctrl
        .concurrency_gate
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let updates = ctrl.progress_events();
    let duplicate = async |controller: &LiveSftpController| {
        let source = file.to_str().unwrap();
        controller
            .copy_or_move_to_directory(
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                source,
                dir,
                false,
                SftpPaneSide::Left,
                &mut SftpBatchConflicts::duplicate(),
            )
            .await
    };
    let controls = async {
        let update = updates.recv().await.unwrap();
        assert_eq!(update.progress.state, TransferState::Queued);
        assert_eq!(Path::new(&update.progress.dest_path), second);
        assert!(!second.exists());
        assert!(ctrl.pause_transfer(&update.progress.transfer_id));
        assert!(duplicate(&peer).await.unwrap());
        assert_eq!(fs::read(&third).unwrap(), b"original");
        assert!(ctrl.cancel_transfer(&update.progress.transfer_id));
        drop(slot);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(duplicate(&ctrl), controls)
    })
    .await
    .unwrap();
    assert!(!result.unwrap());
    assert!(!second.exists());
    assert!(duplicate(&peer).await.unwrap());
    assert_eq!(fs::read(&second).unwrap(), b"original");
    assert_eq!(fs::read(&file).unwrap(), b"original");
    #[cfg(unix)]
    assert_eq!(fs::read_link(&first).unwrap(), Path::new("missing"));
}

#[tokio::test]
async fn duplicate_skips_a_paused_ordinary_writer_before_its_destination_exists() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let file = tmp.path().join(".env");
    fs::write(&file, b"original").unwrap();
    let first = tmp.path().join(".env (copy)");
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    ctrl.set_transfer_concurrency(1);
    let slot = ctrl
        .concurrency_gate
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let updates = ctrl.progress_events();
    let active = ctrl.transfer_file(
        "queued".into(),
        LOCAL_FS_KEY,
        LOCAL_FS_KEY,
        file.to_str().unwrap(),
        first.to_str().unwrap(),
        "local",
        "local",
        None,
    );
    let controls = async {
        assert_eq!(updates.recv().await.unwrap().progress.transfer_id, "queued");
        assert!(ctrl.pause_transfer("queued"));
        let mut batch = SftpBatchConflicts::duplicate();
        let copy = ctrl.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            file.to_str().unwrap(),
            dir,
            false,
            SftpPaneSide::Left,
            &mut batch,
        );
        let release = async {
            loop {
                let next = updates.recv().await.unwrap();
                if next.progress.transfer_id != "queued" {
                    assert_eq!(
                        Path::new(&next.progress.dest_path),
                        tmp.path().join(".env (copy 2)")
                    );
                    break;
                }
            }
            assert!(ctrl.cancel_transfer("queued"));
            drop(slot);
        };
        let (result, ()) = tokio::join!(copy, release);
        assert!(result.unwrap());
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(active, controls)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert!(!first.exists());
    assert_eq!(
        fs::read(tmp.path().join(".env (copy 2)")).unwrap(),
        b"original"
    );
}

#[tokio::test]
async fn mixed_batch_repeats_only_matching_file_conflicts_and_resets_next_prompt() {
    use SftpConflictResolution::{Overwrite, Rename, Skip};
    for choice in [Rename, Overwrite, Skip] {
        let tmp = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        let dst = tmp.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let paths = ["first.txt", "mixed", "folder.v1", "last.txt"].map(|name| {
            let path = tmp.path().join(name);
            if name == "folder.v1" {
                fs::create_dir(&path).unwrap();
                fs::write(path.join("child"), b"child").unwrap();
            } else {
                fs::write(&path, b"new").unwrap();
            }
            if name.ends_with(".txt") {
                fs::write(dst.join(name), b"old").unwrap();
            } else {
                fs::create_dir(dst.join(name)).unwrap();
            }
            path.to_str().unwrap().to_owned()
        });
        fs::write(dst.join("first (copy).txt"), b"taken").unwrap();
        let dest = dst.to_str().unwrap();
        let mut plan = ctrl
            .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dest, &paths, false)
            .await;
        let events = ctrl.runtime_events();
        let mut state = SftpWorkspaceState::seeded_for_test();
        state.transfers.clear();
        for (index, path) in paths.iter().enumerate() {
            let copy = ctrl.copy_or_move_to_directory(
                LOCAL_FS_KEY,
                LOCAL_FS_KEY,
                path,
                dest,
                false,
                SftpPaneSide::Right,
                &mut plan,
            );
            let controls = async {
                if index == 3 {
                    return;
                }
                while state.visible_modal().is_none() {
                    LiveSftpController::apply_runtime_event(
                        &mut state,
                        events.recv().await.unwrap(),
                    );
                }
                let Some(crate::chrome::sftp::state::SftpModalState::Conflict {
                    items,
                    apply_to_all,
                }) = state.visible_modal()
                else {
                    panic!("missing conflict")
                };
                assert!(!*apply_to_all);
                assert_eq!(
                    items[0].apply_to_all_count,
                    Some(if index == 0 { 2 } else { 1 })
                );
                if index == 0 {
                    state.apply(SftpAction::ToggleConflictApplyAll);
                }
                state.apply(SftpAction::ResolveConflict(match index {
                    0 => choice,
                    1 => Skip,
                    _ => Rename,
                }));
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(copy, controls)
            })
            .await
            .unwrap();
            assert_eq!(
                result.unwrap(),
                index == 2 || (index != 1 && choice != Skip)
            );
        }
        for name in ["first.txt", "last.txt"] {
            assert_eq!(
                fs::read(dst.join(name)).unwrap(),
                if choice == Overwrite { b"new" } else { b"old" }
            );
            assert_eq!(fs::read(tmp.path().join(name)).unwrap(), b"new");
        }
        assert_eq!(fs::read(dst.join("first (copy).txt")).unwrap(), b"taken");
        for name in ["first (copy 2).txt", "last (copy).txt"] {
            assert_eq!(dst.join(name).exists(), choice == Rename);
        }
        assert_eq!(
            fs::read(dst.join("folder.v1 (copy)/child")).unwrap(),
            b"child"
        );
        assert!(dst.join("mixed").is_dir() && !dst.join("mixed (copy)").exists());
    }
}

#[tokio::test]
async fn duplicate_skips_other_windows_live_writes_but_not_stale_queue_history() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_str().unwrap();
    let file = tmp.path().join("a.txt");
    fs::write(&file, b"original").unwrap();
    let first = tmp.path().join("a (copy).txt");
    let make_window = || {
        LiveSftpController::with_local_home(tmp.path().into())
            .with_transfer_history(Some(tmp.path()))
    };
    let ctrl = make_window();
    let peer = make_window();
    ctrl.set_transfer_concurrency(1);
    let slot = ctrl
        .concurrency_gate
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let updates = ctrl.progress_events();
    let active = ctrl.transfer_file(
        "sibling".into(),
        LOCAL_FS_KEY,
        LOCAL_FS_KEY,
        file.to_str().unwrap(),
        first.to_str().unwrap(),
        "local",
        "local",
        None,
    );
    let duplicate = async || {
        peer.copy_or_move_to_directory(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            file.to_str().unwrap(),
            dir,
            false,
            SftpPaneSide::Left,
            &mut SftpBatchConflicts::duplicate(),
        )
        .await
        .unwrap()
    };
    let controls = async {
        assert_eq!(
            updates.recv().await.unwrap().progress.transfer_id,
            "sibling"
        );
        let snapshot = ctrl
            .history
            .as_ref()
            .unwrap()
            .snapshot("sibling")
            .unwrap()
            .unwrap();
        // Both windows share one local slot. Check that the second window
        // reserves a different destination before allowing either to write.
        let second = tmp.path().join("a (copy 2).txt");
        let peer_updates = peer.progress_events();
        let release = async {
            let queued = peer_updates.recv().await.unwrap().progress;
            assert_eq!(queued.state, TransferState::Queued);
            assert_eq!(Path::new(&queued.dest_path), second);
            assert!(!first.exists() && !second.exists());
            assert!(ctrl.pause_transfer("sibling"));
            drop(slot);
        };
        let (copied, ()) = tokio::join!(duplicate(), release);
        assert!(copied);
        assert_eq!(fs::read(second).unwrap(), b"original");
        assert!(ctrl.cancel_transfer("sibling"));
        snapshot
    };
    let (result, mut stale) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(active, controls)
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert!(!first.exists());
    stale.id = "lost-owner".into();
    ctrl.history.as_ref().unwrap().save(stale, None).unwrap();
    assert!(duplicate().await);
    assert_eq!(fs::read(first).unwrap(), b"original");
}

#[tokio::test]
async fn cancel_all_admission_prevents_later_files_starting_between_cancellations() {
    use crate::chrome::sftp::global_center::Command;

    tokio::time::timeout(Duration::from_secs(5), async {
        let dir = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(dir.path().into());
        ctrl.set_transfer_concurrency(1);
        let slot = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
        let source = dir.path().join("source");
        fs::write(&source, b"original").unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        let events = ctrl.progress_events();
        let controls = async {
            let mut state = SftpWorkspaceState::default();
            for _ in 0..2 {
                let update = events.recv().await.unwrap();
                assert_eq!(update.progress.state, TransferState::Queued);
                LiveSftpController::apply_transfer_progress_to_workspace(
                    &mut state, &update.progress, "source", "destination", update.details,
                );
            }
            let actions = Command::CancelAll.actions(&state, None);
            let [SftpAction::CancelTransferGroup(group)] = actions.as_slice() else {
                panic!("Cancel All must protect the entire dispatch");
            };
            let [SftpAction::CancelTransferBatch(a), SftpAction::CancelTransferBatch(b)] = group.as_slice() else {
                panic!("expected two independent file transfers");
            };
            let hold = ctrl.hold_transfer_admission();
            assert!(ctrl.cancel_selection_transfer(a, true));
            drop(slot);
            // Give the workers time to return the first slot. Changing priority
            // and concurrency must not let the second queued file start early.
            assert!(ctrl.prioritize_transfer(b));
            ctrl.set_transfer_concurrency(2);
            let cancelled = events.recv().await.unwrap();
            assert_eq!(cancelled.progress.transfer_id, *a);
            assert_eq!(cancelled.progress.state, TransferState::Cancelled);
            assert!(tokio::time::timeout(Duration::from_millis(50), events.recv()).await.is_err());
            assert!(ctrl.cancel_selection_transfer(b, true));
            drop(hold);
        };
        let (a, b, ()) = tokio::join!(
            ctrl.transfer_file("a".into(), LOCAL_FS_KEY, LOCAL_FS_KEY, source.to_str().unwrap(),
                first.to_str().unwrap(), "source", "destination", None),
            ctrl.transfer_file("b".into(), LOCAL_FS_KEY, LOCAL_FS_KEY, source.to_str().unwrap(),
                second.to_str().unwrap(), "source", "destination", None),
            controls
        );
        assert!(matches!(a, Err(TransportError::Cancelled)));
        assert!(matches!(b, Err(TransportError::Cancelled)));
        assert!(!first.exists() && !second.exists());
        ctrl.transfer_file("new".into(), LOCAL_FS_KEY, LOCAL_FS_KEY, source.to_str().unwrap(),
            second.to_str().unwrap(), "source", "destination", None).await.unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"original");
    }).await.unwrap();
}

#[tokio::test]
async fn conflict_batch_rejects_rebound_sessions_before_applying_overwrite_to_all() {
    for rebound in ["source", "target"] {
        let tmp = tempfile::tempdir().unwrap();
        let ctrl = LiveSftpController::with_local_home(tmp.path().into());
        for key in ["source", "target"] {
            ctrl.register_session(key, key, Arc::new(LocalFsSession::new(None)));
            fs::create_dir(tmp.path().join(key)).unwrap();
        }
        let dir = tmp.path().join("target");
        let paths = ["first", "second"].map(|name| {
            let source = tmp.path().join("source").join(name);
            fs::write(&source, b"incoming").unwrap();
            fs::write(dir.join(name), b"keep").unwrap();
            source.to_str().unwrap().to_owned()
        });
        let dest = dir.to_str().unwrap();
        let mut batch = ctrl
            .prepare_batch_conflicts("source", "target", dest, &paths, true)
            .await;
        let events = ctrl.runtime_events();
        let updates = ctrl.progress_events();
        let copy = ctrl.copy_or_move_to_directory(
            "source",
            "target",
            &paths[0],
            dest,
            true,
            SftpPaneSide::Right,
            &mut batch,
        );
        let answer = async {
            let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap()
            else {
                panic!("missing conflict");
            };
            assert_eq!(item.apply_to_all_count, Some(2));
            // Leave file names, contents and metadata unchanged across reconnection.
            ctrl.register_session(rebound, "replacement", Arc::new(LocalFsSession::new(None)));
            reply
                .send((SftpConflictResolution::Overwrite, true))
                .await
                .unwrap();
            item.transfer_id
        };
        let (result, id) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(copy, answer) })
                .await
                .unwrap();
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("endpoints have changed"));
        let progress = updates.try_recv().unwrap().progress;
        assert_eq!(progress.transfer_id, id);
        assert_eq!(progress.state, TransferState::Failed);
        let next = ctrl.copy_or_move_to_directory(
            "source",
            "target",
            &paths[1],
            dest,
            true,
            SftpPaneSide::Right,
            &mut batch,
        );
        let err = tokio::time::timeout(Duration::from_secs(3), next)
            .await
            .unwrap()
            .unwrap_err();
        assert!(err.to_string().contains("endpoints have changed"));
        for name in ["first", "second"] {
            assert_eq!(
                fs::read(tmp.path().join("source").join(name)).unwrap(),
                b"incoming"
            );
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"keep");
        }
        assert!(
            ctrl.session(rebound).is_ok(),
            "only the old batch is invalidated"
        );
    }
}

#[tokio::test]
async fn conflict_batch_parallel_members_require_the_preflight_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dest = tmp.path().join("destination");
    fs::create_dir(&dest).unwrap();
    let paths = ["first", "second"].map(|name| {
        let path = tmp.path().join(name);
        fs::write(&path, b"source").unwrap();
        path.to_str().unwrap().to_owned()
    });
    ctrl.register_session("target", "remote", Arc::new(LocalFsSession::new(None)));
    let plan = ctrl
        .prepare_batch_conflicts(
            LOCAL_FS_KEY,
            "target",
            dest.to_str().unwrap(),
            &paths,
            false,
        )
        .await;
    assert!(!plan.has_pending_conflicts());
    ctrl.register_session("target", "remote", Arc::new(LocalFsSession::new(None)));
    for path in paths {
        let err = ctrl
            .copy_or_move_to_directory(
                LOCAL_FS_KEY,
                "target",
                &path,
                dest.to_str().unwrap(),
                false,
                SftpPaneSide::Right,
                &mut plan.parallel_member(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("endpoints have changed"));
    }
    assert_eq!(fs::read_dir(dest).unwrap().count(), 0);
}

#[tokio::test]
async fn conflict_lookup_obeys_volume_case_rules_for_apply_to_all() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dest = tmp.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("Report.txt"), b"old").unwrap();
    fs::write(dest.join("other.txt"), b"old").unwrap();
    let aliases = dest.join("report.txt").exists();
    let paths = ["other.txt", "report.txt"].map(|name| {
        let path = tmp.path().join(name);
        fs::write(&path, b"new").unwrap();
        path.to_str().unwrap().to_owned()
    });
    let dir = dest.to_str().unwrap();
    let mut batch = ctrl
        .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dir, &paths, false)
        .await;
    let events = ctrl.runtime_events();
    let run = async {
        for (index, path) in paths.iter().enumerate() {
            let copied = ctrl.copy_or_move_to_directory(
                LOCAL_FS_KEY, LOCAL_FS_KEY, path, dir, false,
                SftpPaneSide::Right, &mut batch,
            ).await.unwrap();
            assert_eq!(copied, index == 1 && !aliases);
        }
    };
    let resolve = async {
        let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap() else {
            panic!("expected first collision");
        };
        assert_eq!(item.apply_to_all_count, Some(if aliases { 2 } else { 1 }));
        reply.send((SftpConflictResolution::Skip, true)).await.unwrap();
    };
    tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, resolve) })
        .await.unwrap();
    assert_eq!(fs::read(dest.join("Report.txt")).unwrap(), b"old");
    assert_eq!(fs::read(dest.join("other.txt")).unwrap(), b"old");
    assert_eq!(fs::read(dest.join("report.txt")).unwrap(), if aliases { b"old" } else { b"new" });
}

#[cfg(unix)]
#[tokio::test]
async fn conflict_lookup_and_duplicate_do_not_require_listing_a_drop_box() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dest = tmp.path().join("drop");
    fs::create_dir(&dest).unwrap();
    let paths = ["one", "two"].map(|name| {
        let path = tmp.path().join(name);
        fs::write(&path, b"new").unwrap();
        fs::write(dest.join(name), b"old").unwrap();
        path.to_str().unwrap().to_owned()
    });
    let dir = dest.to_str().unwrap();
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o300)).unwrap();
    let mut batch = ctrl
        .prepare_batch_conflicts(LOCAL_FS_KEY, LOCAL_FS_KEY, dir, &paths, false)
        .await;
    let events = ctrl.runtime_events();
    let copy = ctrl.copy_or_move_to_directory(
        LOCAL_FS_KEY, LOCAL_FS_KEY, &paths[0], dir, false,
        SftpPaneSide::Right, &mut batch,
    );
    let resolve = async {
        let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap() else {
            panic!("expected a collision");
        };
        reply.send((SftpConflictResolution::Rename, false)).await.unwrap();
        item.apply_to_all_count
    };
    let result = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(copy, resolve) }).await;
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
    let (copied, count) = result.unwrap();
    assert!(copied.unwrap());
    assert_eq!(count, Some(2));
    assert_eq!(fs::read(dest.join("one")).unwrap(), b"old");
    assert_eq!(fs::read(dest.join("one (copy)")).unwrap(), b"new");
}

#[tokio::test]
async fn cancelling_a_dropped_folder_during_discovery_preserves_the_next_root() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into())
        .with_transfer_history(Some(tmp.path()));
    ctrl.register_session("dest", "fixture", Arc::new(LocalFsSession::new(None)));
    let dst = tmp.path().join("dest");
    let dest = dst.to_str().unwrap();
    let docs = tmp.path().join("docs");
    let images = tmp.path().join("images");
    fs::create_dir(&dst).unwrap();
    fs::create_dir(&docs).unwrap();
    fs::create_dir_all(images.join("empty")).unwrap();
    fs::write(images.join("c"), b"other root").unwrap();
    // The surviving root also crosses a batch boundary, including an empty
    // directory and a nested file reported after the first batch.
    for i in 0..128 {
        fs::create_dir(images.join(format!("folder-{i:03}"))).unwrap();
    }
    fs::write(images.join("folder-127/last"), b"last").unwrap();
    // More entries than the first batch and the look-ahead buffer combined.
    for i in 0..400 {
        fs::write(docs.join(format!("{i:03}")), b"document").unwrap();
    }
    let paths = [&docs, &images].map(|p| p.to_str().unwrap().to_owned());
    let mut batch = ctrl.prepare_batch_conflicts(LOCAL_FS_KEY, "dest", dest, &paths, false).await;
    batch.upload_results = Some(Default::default());
    ctrl.set_transfer_concurrency(1);
    let gate = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
    let events = ctrl.progress_events();
    let transfer = async {
        for (index, path) in paths.iter().enumerate() {
            let copied = ctrl.copy_or_move_to_directory(
                LOCAL_FS_KEY, "dest", path, dest, false, SftpPaneSide::Right, &mut batch,
            ).await.unwrap();
            assert_eq!(copied, index == 1);
            assert!(!batch.stop.is_cancelled());
        }
    };
    let cancel = async {
        let mut found = 0;
        loop {
            let update = events.recv().await.unwrap();
            if update.progress.source_path == paths[0] {
                found = update.progress.total_bytes.unwrap_or_default();
            }
            if let Some(parent) = update.details.parent_id {
                assert!(found > 0 && found < 400, "expected partial discovery, got {found}");
                assert!(ctrl.cancel_transfer(&parent));
                drop(gate);
                return parent;
            }
        }
    };
    let (_, id) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(transfer, cancel)
    }).await.unwrap();
    let (root, _) = ctrl.history.as_ref().unwrap().folder_snapshot(&id).unwrap();
    assert_eq!(root.unwrap().status, Status::Cancelled);
    assert_eq!(fs::read_dir(dst.join("docs")).unwrap().count(), 0);
    assert_eq!(fs::read(dst.join("images/c")).unwrap(), b"other root");
    assert!(dst.join("images/empty").is_dir());
    assert_eq!(fs::read(dst.join("images/folder-127/last")).unwrap(), b"last");
    assert_eq!(batch.upload_results.unwrap().lock().files, 2);
}

#[tokio::test]
async fn reconnect_before_preflight_never_redirects_single_or_fallback_batch() {
    use netcatty_transport::sftp::LocalFsSession;
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let dir = tmp.path().join("destination");
    fs::create_dir(&dir).unwrap();
    let dest = dir.to_str().unwrap();
    let paths = ["one", "two"].map(|name| {
        let src = tmp.path().join(name);
        fs::write(&src, name).unwrap();
        src.to_str().unwrap().to_owned()
    });
    for count in 1..=2 {
        ctrl.register_session("dest", "original", Arc::new(LocalFsSession::new(None)));
        let bound = ctrl.bind_batch(LOCAL_FS_KEY, "dest", false).unwrap();
        ctrl.take_session("dest").unwrap();
        ctrl.register_session("dest", "replacement", Arc::new(LocalFsSession::new(None)));
        let mut batch = ctrl.probe_bound_batch(bound, dest, &paths[..count], true, false).await.unwrap();
        for path in &paths[..count] {
            let error = ctrl.copy_or_move_to_directory(
                LOCAL_FS_KEY, "dest", path, dest, true, SftpPaneSide::Right, &mut batch,
            ).await.unwrap_err();
            assert!(error.to_string().contains("endpoints have changed"), "{error}");
            assert!(std::path::Path::new(path).exists());
        }
        assert!(ctrl.list_batch_dir(&batch, "dest", dest).await.is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        ctrl.take_session("dest").unwrap();
    }
}

#[tokio::test]
async fn download_rejects_replacement_before_dispatch_and_after_an_await() {
    use netcatty_transport::sftp::LocalFsSession;
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let replace = || {
        let _ = ctrl.take_session("remote");
        ctrl.register_session("remote", "same-label", Arc::new(LocalFsSession::new(None)));
    };
    replace();
    let original = ctrl.session("remote").unwrap();
    let delayed = ctrl.with_download_source("remote", &original, async {
        panic!("a stale picker must not start a download");
    });
    replace();
    let result: Result<(), TransportError> = delayed.await;
    assert!(result.unwrap_err().to_string().contains("changed before download"));
    let current = ctrl.session("remote").unwrap();
    let result = ctrl.with_download_source("remote", &current, async {
        tokio::task::yield_now().await;
        replace();
        ctrl.session("remote").map(|_| ())
    }).await;
    assert!(result.unwrap_err().to_string().contains("endpoints have changed"));
}
