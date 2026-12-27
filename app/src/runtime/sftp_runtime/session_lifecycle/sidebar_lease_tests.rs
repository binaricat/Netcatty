use super::*;

#[tokio::test]
async fn sidebar_retirement_stops_watches_but_keeps_the_channel_until_both_transfers_finish() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let key = "host:one#sidebar=1";
    let file = tmp.path().join("data.txt");
    std::fs::write(&file, b"original").unwrap();
    let path = file.to_str().unwrap();
    let session: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(tmp.path().into())));
    ctrl.register_session(key, "first", session.clone());
    let temp = ctrl.prepare_external_edit(key, path, &tmp.path().join("Netcatty")).await.unwrap();
    let owner = Arc::downgrade(&session);
    let a = ctrl.acquire_transfer_leases("a", key, LOCAL_FS_KEY);
    let b = ctrl.acquire_transfer_leases("b", key, key);
    assert_eq!(ctrl.session_leases().lease_count(key), 2);
    for _ in 0..2 {
        assert!(ctrl.release_sidebar_session(key, &owner).is_none());
        assert!(ctrl.session_leases().is_soft_closed(key));
        assert!(!ctrl.has_external_edit_for_session(key));
        assert!(!temp.exists());
    }
    ctrl.release_transfer_leases("a", &a).await;
    assert_eq!(ctrl.read_text_file(key, path, 100).await.unwrap(), "original");
    ctrl.release_transfer_leases("b", &b).await;
    assert!(ctrl.session(key).is_err());
    assert!(!ctrl.session_leases().is_held(key));
    assert_eq!(ctrl.idle_transport_count(), 0);
    assert!(ctrl.session(LOCAL_FS_KEY).is_ok());
}

#[tokio::test]
async fn stale_sidebar_release_cannot_retire_a_replacement_with_the_same_key_and_transfer_id() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(tmp.path().into());
    let key = "host:two#sidebar=2";
    let install = || {
        let session: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(tmp.path().into())));
        ctrl.register_session(key, "same", session.clone());
        (Arc::downgrade(&session), ctrl.acquire_transfer_leases("retry", key, LOCAL_FS_KEY))
    };
    let (old, previous) = install();
    assert!(ctrl.release_sidebar_session(key, &old).is_none());
    ctrl.release_transfer_leases("retry", &previous).await;
    let (new, current) = install();
    assert!(ctrl.release_sidebar_session(key, &old).is_none());
    assert!(!ctrl.session_leases().is_soft_closed(key));
    assert!(ctrl.release_sidebar_session(key, &new).is_none());
    ctrl.release_transfer_leases("retry", &previous).await;
    assert_eq!(ctrl.session_leases().lease_count(key), 1);
    assert!(ctrl.session(key).is_ok());
    ctrl.release_transfer_leases("retry", &current).await;
    assert!(ctrl.session(key).is_err());
}

#[cfg(feature = "ui-tests")]
#[tokio::test]
async fn sidebar_folder_upload_finishes_after_browser_retires_before_first_child_starts() {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = Arc::new(LiveSftpController::with_local_home(tmp.path().into()));
    let key = "host:one#sidebar=copy";
    let source = tmp.path().join("source");
    let target = tmp.path().join("dest");
    std::fs::create_dir(&source).unwrap();
    let bytes = b"still uploading";
    std::fs::write(source.join("payload"), bytes).unwrap();
    let session: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(Some(tmp.path().into())));
    let owner = Arc::downgrade(&session);
    ctrl.register_session(key, "peer", session);
    let (tx, rx) = std::sync::mpsc::channel();
    *ctrl.before_test_folder_copy.write() = Some(tx);
    let worker = ctrl.clone();
    let dest = target.clone();
    let copy = tokio::spawn(async move {
        worker.run_folder_copy(
            LOCAL_FS_KEY, key, source.to_str().unwrap(), dest.to_str().unwrap(), false, None,
        ).await
    });
    let (_, resume) = tokio::task::spawn_blocking(move || {
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
    }).await.unwrap();
    *ctrl.before_test_folder_copy.write() = None;
    assert!(ctrl.release_sidebar_session(key, &owner).is_none());
    assert!(ctrl.session_leases().is_soft_closed(key));
    resume.send(()).unwrap();
    // Folder progress counts completed files. Verify payload bytes separately.
    let progress = copy.await.unwrap().unwrap();
    assert_eq!((progress.bytes_transferred, progress.total_bytes), (1, Some(1)));
    assert_eq!(std::fs::read(target.join("payload")).unwrap(), bytes);
    assert!(ctrl.session(key).is_err());
}
