use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
async fn concurrent_external_edits_preserve_the_winner_and_retry_the_losing_draft() {
    let root = tempfile::tempdir().unwrap();
    let edits = root.path().join("edits");
    let remote = root.path().join("remote");
    fs::create_dir(&remote).unwrap();
    let file = remote.join("shared.bin");
    let path = file.to_str().unwrap();
    fs::write(&file, b"original").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    let stamp = fs::metadata(&file).unwrap().modified().unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    ctrl.register_session("host:shared", "shared", session.clone());
    let open = || ctrl.prepare_external_edit("host:shared", path, &edits);
    let (a, b) = tokio::try_join!(open(), open()).unwrap();
    assert_ne!(a, b);
    for draft in [&a, &b] {
        assert_eq!(fs::read(draft).unwrap(), b"original");
    }
    fs::write(&a, b"first\0draft").unwrap();
    fs::write(&b, b"winner\0!").unwrap();
    session.pause_after_write.store(true, SeqCst);
    let race = async {
        tokio::join!(ctrl.sync_external_edit(&a), async {
            session.stage_created.notified().await;
            assert_eq!(fs::read(&file).unwrap(), b"original");
            assert_eq!(ctrl.sync_external_edit(&b).await.unwrap(), Some(8));
            // Match the original length and timestamp so only the digest distinguishes it.
            fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(stamp)
                .unwrap();
            session.release_stage.notify_one();
        })
    };
    let (first, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), race)
        .await
        .unwrap();
    assert!(first.unwrap_err().to_string().contains("contents changed"));
    let check = |expected: &[u8]| {
        assert_eq!(fs::read(&file).unwrap(), expected);
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(fs::read_dir(&remote).unwrap().count(), 1);
        assert_eq!(fs::read(&a).unwrap(), b"first\0draft");
        assert_eq!(fs::read(&b).unwrap(), b"winner\0!");
    };
    check(b"winner\0!");
    assert_eq!(ctrl.sync_external_edit(&a).await.unwrap(), Some(11));
    check(b"first\0draft");
}

#[tokio::test]
async fn linked_editor_saves_verify_the_target_and_leave_the_link_intact() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("target");
    let link = root.path().join("linked");
    let path = link.to_str().unwrap();
    fs::write(&file, b"original").unwrap();
    symlink(&file, &link).unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    ctrl.register_session("host:link", "linked", session.clone());
    let draft = ctrl
        .prepare_external_edit("host:link", path, &root.path().join("edits"))
        .await
        .unwrap();
    fs::write(&draft, b"draft\0bytes").unwrap();

    // Simulate a server acknowledging every byte but publishing a zero-length file.
    session.truncate_incoming.store(true, SeqCst);
    let failed = ctrl.sync_external_edit(&draft).await.unwrap_err();
    assert!(failed.to_string().contains("Upload size mismatch"));
    assert_eq!(fs::read(&draft).unwrap(), b"draft\0bytes");
    assert_eq!(fs::metadata(&file).unwrap().len(), 0);
    session.truncate_incoming.store(false, SeqCst);
    assert_eq!(ctrl.sync_external_edit(&draft).await.unwrap(), Some(11));
    assert_eq!(fs::read(&file).unwrap(), b"draft\0bytes");

    let publish = |bytes| {
        ctrl.publish_editor_bytes(
            session.as_ref(),
            bytes,
            path,
            path.to_owned(),
            CancellationToken::new(),
        )
    };
    session.truncate_incoming.store(true, SeqCst);
    let failed = publish(Bytes::from_static(b"new")).await.unwrap_err();
    assert!(failed.to_string().contains("Upload size mismatch"));
    session.truncate_incoming.store(false, SeqCst);
    assert_eq!(publish(Bytes::from_static(b"new")).await.unwrap(), 3);
    assert_eq!(fs::read(&file).unwrap(), b"new");
    assert_eq!(publish(Bytes::new()).await.unwrap(), 0);
    assert_eq!(fs::read_link(&link).unwrap(), file);
    assert!(!session.owner_attempted.load(SeqCst));
}

#[tokio::test]
async fn direct_editor_save_keeps_the_draft_dirty_after_an_acknowledged_short_write() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("remote.txt");
    let path = file.to_str().unwrap();
    fs::write(&file, b"original").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    ctrl.register_ssh_filesystem(
        "scp",
        "lab".into(),
        session.clone(),
        ActiveFileProtocol::Scp,
    );
    let mut editor = CodeEditorState::default();
    ctrl.open_in_editor("scp", "lab", path, &mut editor)
        .await
        .unwrap();
    editor.apply(crate::chrome::editor::EditorAction::UpdateContent {
        tab_id: editor.active_tab().unwrap().id.clone(),
        content: "保存\r\n".into(),
    });
    session.truncate_incoming.store(true, SeqCst);
    let failed = ctrl
        .save_active_editor_tab("scp", &mut editor)
        .await
        .unwrap_err();
    assert!(failed.to_string().contains("Upload size mismatch"));
    let tab = editor.active_tab().unwrap();
    assert!(tab.is_dirty() && tab.save_error.is_some());
    assert!(tab.content.contains("保存"));
    session.truncate_incoming.store(false, SeqCst);
    assert_eq!(
        ctrl.save_active_editor_tab("scp", &mut editor)
            .await
            .unwrap(),
        7
    );
    assert!(!editor.active_tab().unwrap().is_dirty());
    assert_eq!(fs::read(&file).unwrap(), "保存\n".as_bytes());

    // A link node's size in SCP describes the path text, not the file.
    let link = root.path().join("alias");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let node = session.lstat(link.to_str().unwrap()).await.unwrap();
    assert_ne!(node.size, 7);
    assert_eq!(verify_direct_upload(path, 7, 7, &node).unwrap(), 7);
    assert!(verify_direct_upload(path, 7, 5, &node).is_err());
}

#[tokio::test]
async fn direct_move_never_deletes_its_source_after_a_short_upload() {
    let case = Case::new(false);
    fs::remove_file(&case.item.target_path).unwrap();
    case.fs.truncate_incoming.store(true, SeqCst);
    // The second lstat reconciles the failed upload checkpoint with the short file.
    case.fs.continue_copy.notify_one();
    let result = case
        .rt
        .copy_or_move_to_directory(
            LOCAL_FS_KEY,
            "target",
            &case.item.source_path,
            &case.item.target_dir,
            true,
            SftpPaneSide::Right,
            &mut SftpBatchConflicts::default(),
        )
        .await;
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Upload size mismatch"));
    assert_eq!(
        fs::read(&case.item.source_path).unwrap(),
        b"new binary bytes\0!"
    );
    assert_eq!(fs::metadata(&case.item.target_path).unwrap().len(), 0);
    let events: Vec<_> = std::iter::from_fn(|| case.updates.try_recv().ok()).collect();
    assert!(events
        .iter()
        .all(|e| e.progress.state != TransferState::Completed));
    assert_eq!(events.last().unwrap().progress.state, TransferState::Failed);
    let failed = &events.last().unwrap().progress;
    assert_eq!(failed.bytes_transferred, 0);
    assert_eq!(failed.checkpoint.as_ref().map(|cp| cp.offset), Some(0));
}

#[tokio::test]
async fn scp_download_uses_the_link_target_kind_and_wire_size() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("remote");
    let to = root.path().join("local");
    let folder = from.join("folder");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir(&to).unwrap();
    fs::write(folder.join("a"), b"x").unwrap();
    symlink(folder.join("a"), from.join("link-file")).unwrap();
    symlink(&folder, from.join("link-folder")).unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    session.scp_stat.store(true, SeqCst);
    ctrl.register_ssh_filesystem("scp", "lab".into(), session, ActiveFileProtocol::Scp);
    for name in ["link-file", "link-folder"] {
        ctrl.copy_or_move_to_directory(
            "scp",
            LOCAL_FS_KEY,
            from.join(name).to_str().unwrap(),
            to.to_str().unwrap(),
            false,
            SftpPaneSide::Right,
            &mut SftpBatchConflicts::default(),
        )
        .await
        .unwrap();
    }
    assert_eq!(fs::read(to.join("link-file")).unwrap(), b"x");
    assert_eq!(fs::read(to.join("link-folder/a")).unwrap(), b"x");
}

#[tokio::test]
async fn external_download_rejects_a_short_stream_before_installing_a_watcher() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("编辑.txt");
    let path = file.to_str().unwrap();
    let edits = root.path().join("edits");
    fs::write(&file, b"source").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem {
        final_path: path.into(),
        ..Default::default()
    });
    session.truncate_verify.store(true, SeqCst);
    ctrl.register_session("host:test", "test", session.clone());
    let progress = ctrl.progress_events();
    assert!(ctrl
        .prepare_external_edit("host:test", path, &edits)
        .await
        .is_err());
    assert_eq!(fs::read_dir(&edits).unwrap().count(), 0);
    assert!(ctrl.external_watchers.read().is_empty());
    let failed = std::iter::from_fn(|| progress.try_recv().ok())
        .last()
        .unwrap();
    assert_eq!(failed.progress.state, TransferState::Failed);
    assert!(failed.details.background);
    assert_eq!(failed.details.persisted_retryable(), Some(false));
    assert!(failed.progress.checkpoint.is_none());
    assert_eq!(fs::read(&file).unwrap(), b"source");

    // A true zero-byte remote file is safe to open.
    fs::write(&file, b"").unwrap();
    let empty = ctrl
        .prepare_external_edit("host:test", path, &edits)
        .await
        .unwrap();
    assert_eq!(fs::metadata(&empty).unwrap().len(), 0);
    let done = std::iter::from_fn(|| progress.try_recv().ok())
        .last()
        .unwrap();
    assert_eq!(done.progress.state, TransferState::Completed);
    assert!(done.progress.dest_path.ends_with("编辑.txt"));
    assert!(!done.progress.dest_path.contains(edits.to_str().unwrap()));
    ctrl.stop_external_edit(&empty);
}

#[tokio::test]
async fn external_download_appears_in_the_queue_and_cancel_does_not_open_it() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("open.bin");
    let path = file.to_str().unwrap();
    fs::write(&file, b"remote").unwrap();
    let edits = root.path().join("temp");
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem {
        final_path: path.into(),
        ..Default::default()
    });
    session.hold_verify.store(true, SeqCst);
    ctrl.register_session("host:test", "test", session.clone());
    let progress = ctrl.progress_events();
    let race = async {
        tokio::join!(
            ctrl.prepare_external_edit("host:test", path, &edits),
            async {
                session.verify_started.notified().await;
                let queued = progress.try_recv().expect("no editor transfer to cancel");
                assert_eq!(queued.progress.state, TransferState::Queued);
                assert!(ctrl.cancel_transfer(&queued.progress.transfer_id));
            }
        )
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(4), race)
        .await
        .unwrap();
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert_eq!(
        std::iter::from_fn(|| progress.try_recv().ok())
            .last()
            .unwrap()
            .progress
            .state,
        TransferState::Cancelled
    );
    assert!(ctrl.external_watchers.read().is_empty());
    assert_eq!(fs::read_dir(&edits).unwrap().count(), 0);
}

#[tokio::test]
async fn external_download_pauses_before_first_read_and_never_persists_the_temp_location() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("remote.txt");
    let path = file.to_str().unwrap();
    let edits = root.path().join("edits");
    fs::write(&file, b"hello").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into())
        .with_transfer_history(Some(root.path()));
    let session = Arc::new(CheckedFilesystem::default());
    session.hold_source.store(true, SeqCst);
    ctrl.register_session("host:test", "test", session.clone());
    let progress = ctrl.progress_events();
    let race = async {
        tokio::join!(
            ctrl.prepare_external_edit("host:test", path, &edits),
            async {
                session.arrived.notified().await;
                let queued = progress.try_recv().unwrap();
                let id = queued.progress.transfer_id;
                assert!(ctrl.pause_transfer(&id));
                let paused = progress.recv().await.unwrap();
                assert_eq!(paused.progress.state, TransferState::Paused);
                assert!(paused.progress.checkpoint.is_none());
                assert!(ctrl.resume_transfer(&id));
                session.continue_copy.notify_one();
                id
            }
        )
    };
    let (result, id) = tokio::time::timeout(std::time::Duration::from_secs(6), race)
        .await
        .unwrap();
    let draft = result.unwrap();
    assert_eq!(fs::read(&draft).unwrap(), b"hello");
    let saved = ctrl
        .history
        .as_ref()
        .unwrap()
        .snapshot(&id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.resumable, Some(false));
    assert_eq!(saved.retryable, Some(false));
    assert_eq!(saved.file_name, "remote.txt");
    assert!(!saved.target_path.contains(edits.to_str().unwrap()));
    assert_eq!(saved.transferred_bytes, 5);
    assert!(saved.checkpoint_bytes.is_none());
    ctrl.stop_external_edit(&draft);
}

#[tokio::test]
async fn external_download_never_opens_or_deletes_a_replaced_temp_entry() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("text.txt");
    let path = file.to_str().unwrap();
    let edits = root.path().join("edits");
    fs::write(&file, b"source").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    session.hold_source.store(true, SeqCst);
    ctrl.register_session("host:test", "test", session.clone());
    let race = async {
        tokio::join!(
            ctrl.prepare_external_edit("host:test", path, &edits),
            async {
                session.arrived.notified().await;
                let stage = fs::read_dir(&edits)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                fs::remove_file(&stage).unwrap();
                fs::write(&stage, b"winner").unwrap();
                session.continue_copy.notify_one();
                stage
            }
        )
    };
    let (result, stage) = tokio::time::timeout(std::time::Duration::from_secs(6), race)
        .await
        .unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read(&stage).unwrap(), b"winner");
    assert!(ctrl.external_watchers.read().is_empty());
}

#[tokio::test]
async fn external_watch_upload_obeys_admission_and_stays_out_of_visible_history() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("watch.txt");
    fs::write(&file, b"source").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into())
        .with_transfer_history(Some(root.path()));
    ctrl.set_transfer_concurrency(1);
    ctrl.register_session("host:watch", "test", Arc::new(CheckedFilesystem::default()));
    let progress = ctrl.progress_events();
    let draft = ctrl
        .prepare_external_edit(
            "host:watch",
            file.to_str().unwrap(),
            &root.path().join("edits"),
        )
        .await
        .unwrap();
    while progress.try_recv().is_ok() {}
    fs::write(&draft, b"draft").unwrap();
    let held = ctrl
        .concurrency_gate
        .enqueue("held")
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let sync = ctrl.sync_external_edit(&draft);
    tokio::pin!(sync);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(120), &mut sync)
            .await
            .is_err()
    );
    assert_eq!(fs::read(&file).unwrap(), b"source");
    drop(held);
    assert_eq!(sync.await.unwrap(), Some(5));
    assert_eq!(fs::read(&file).unwrap(), b"draft");
    assert!(progress.is_empty());
    assert_eq!(ctrl.restored_items().unwrap().len(), 1);
    let held = ctrl
        .concurrency_gate
        .enqueue("held")
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    fs::write(&draft, b"newer").unwrap();
    let sync = ctrl.sync_external_edit(&draft);
    tokio::pin!(sync);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(120), &mut sync)
            .await
            .is_err()
    );
    ctrl.stop_external_edit(&draft);
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(2), sync)
            .await
            .unwrap()
            .unwrap(),
        None
    );
    assert_eq!(fs::read(&file).unwrap(), b"draft");
    drop(held);
}

#[tokio::test]
async fn external_watch_upload_rejects_replaced_link_without_touching_remote() {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("remote");
    let other = root.path().join("other");
    fs::write(&other, b"unrelated bytes").unwrap();
    fs::write(&remote, b"source").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    ctrl.register_session("host:watch", "test", Arc::new(CheckedFilesystem::default()));
    let draft = ctrl
        .prepare_external_edit(
            "host:watch",
            remote.to_str().unwrap(),
            &root.path().join("edits"),
        )
        .await
        .unwrap();
    fs::remove_file(&draft).unwrap();
    std::os::unix::fs::symlink(&other, &draft).unwrap();
    assert!(ctrl.sync_external_edit(&draft).await.is_err());
    assert_eq!(fs::read(&remote).unwrap(), b"source");
    fs::remove_file(&draft).unwrap();
    fs::hard_link(&other, &draft).unwrap();
    assert!(ctrl.sync_external_edit(&draft).await.is_err());
    assert_eq!(fs::read(&remote).unwrap(), b"source");
    ctrl.stop_external_edit(&draft);
    assert_eq!(fs::read(&other).unwrap(), b"unrelated bytes");
}

#[tokio::test]
async fn external_watch_cleanup_warning_replaces_success_and_keeps_the_published_bytes() {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("source");
    fs::write(&remote, b"original").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into());
    let session = Arc::new(CheckedFilesystem::default());
    ctrl.register_session("host:watch", "test", session.clone());
    let draft = ctrl
        .prepare_external_edit(
            "host:watch",
            remote.to_str().unwrap(),
            &root.path().join("edits"),
        )
        .await
        .unwrap();
    fs::write(&draft, b"saved").unwrap();
    session.deny_cleanup.store(true, SeqCst);
    let (written, warning) = ctrl
        .sync_external_edit_result(&draft)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(written, 5);
    assert!(warning.unwrap().contains(".netcatty-backup-"));
    assert_eq!(fs::read(&remote).unwrap(), b"saved");
    assert_eq!(fs::read(&draft).unwrap(), b"saved");
    ctrl.stop_external_edit(&draft);
}

#[tokio::test]
async fn external_download_launch_failure_updates_the_original_task_and_releases_the_draft() {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("source");
    fs::write(&remote, b"original").unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into())
        .with_transfer_history(Some(root.path()));
    ctrl.register_session("host:watch", "test", Arc::new(CheckedFilesystem::default()));
    let progress = ctrl.progress_events();
    let (draft, file) = ctrl
        .prepare_external_edit_from(
            "host:watch",
            ctrl.session("host:watch").unwrap(),
            remote.to_str().unwrap(),
            &root.path().join("edits"),
        )
        .await
        .unwrap();
    let done = std::iter::from_fn(|| progress.try_recv().ok())
        .last()
        .unwrap();
    assert_eq!(done.progress.state, TransferState::Completed);
    ctrl.external_launch_failed(&draft, &file, "application unavailable")
        .await;
    let failed = progress.try_recv().unwrap();
    assert_eq!(done.progress.transfer_id, failed.progress.transfer_id);
    assert_eq!(failed.progress.state, TransferState::Failed);
    assert_eq!(
        failed.progress.error.as_deref(),
        Some("application unavailable")
    );
    let history = ctrl.restored_items().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, SftpTransferStatus::Failed);
    assert!(!history[0].can_retry());
    assert!(!draft.exists());
    assert!(ctrl.external_watchers.read().is_empty());
    let (another, file) = ctrl
        .prepare_external_edit_from(
            "host:watch",
            ctrl.session("host:watch").unwrap(),
            remote.to_str().unwrap(),
            &root.path().join("edits"),
        )
        .await
        .unwrap();
    fs::remove_file(&another).unwrap();
    fs::write(&another, b"other").unwrap();
    ctrl.external_launch_failed(&another, &file, "application unavailable")
        .await;
    assert_eq!(fs::read(&another).unwrap(), b"other");
    assert_eq!(fs::read(remote).unwrap(), b"original");
}
