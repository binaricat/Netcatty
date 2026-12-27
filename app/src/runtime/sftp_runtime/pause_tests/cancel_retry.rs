use super::*;

#[tokio::test]
async fn cancel_while_rebuilding_a_directory_checkpoint_aborts_the_listing() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("destination");
    let id = "directory-checkpoint";
    let key = "host:loopback";
    let ctrl = controller(dir.path());
    let peer = Target {
        read_fault: Some(ReadFault::HoldDirectory),
        ..Default::default()
    };
    peer.connect(&ctrl, key).await;
    let fingerprint = transfer_endpoint_fingerprint(&ctrl.fingerprints.read(), key, LOCAL_FS_KEY);
    let doc = serde_json::json!({
        "version": 1,
        "tasks": [{
            "id":id, "fileName":"out","sourcePath":"/out","targetPath":dest,
            "sourceConnectionId":key,"targetConnectionId":LOCAL_FS_KEY,
            "targetConnectionKey":fingerprint,"direction":"download",
            "status":"interrupted","isDirectory":true,
            "startTime":history::now(),"reconnectRequired":true,
            "directoryResumeCheckpoint": {
                "version":2, "coveredEntries":1,"completedEntries":1,
                "manifestHash":"0".repeat(64)
            }
        }]
    });
    std::fs::write(
        dir.path().join("sftp-transfer-center.json"),
        doc.to_string(),
    )
    .unwrap();
    assert!(records(dir.path())[0].directory_checkpoint.is_some());
    let other_window = controller(dir.path());
    let task = tokio::spawn({
        let ctrl = ctrl.clone();
        async move { ctrl.retry_transfer(id).await }
    });
    timeout(Duration::from_secs(5), peer.first_read.notified())
        .await
        .expect("manifest listing");
    assert!(!other_window.cancel_transfer(id));
    assert!(ctrl.cancel_transfer(id));
    let result = timeout(Duration::from_secs(3), task).await;
    peer.release.notify_one();
    assert!(matches!(
        result.unwrap().unwrap(),
        Err(TransportError::Cancelled)
    ));
    assert!(ctrl.pending_retries.read().is_empty());
    assert!(ctrl.active_transfers.read().is_empty());
    assert!(ctrl.history.as_ref().unwrap().acquire_task(id).is_ok());
    let cold = controller(dir.path());
    assert_eq!(
        cold.restored_items().unwrap()[0].status,
        SftpTransferStatus::Cancelled
    );
    assert!(!dest.exists());
}

#[tokio::test]
async fn cancel_while_reconnecting_a_retained_handle_stops_the_opener() {
    let dir = tempfile::tempdir().unwrap();
    let ctrl = controller(dir.path());
    let (source, target) = (dir.path().join("source"), dir.path().join("target"));
    std::fs::write(&source, b"original").unwrap();
    let id = "retained-file";
    let key = "host:retained";
    ctrl.register_session(key, "fp-retained", Arc::new(LocalFsSession::new(None)));
    ctrl.transfer_file(
        id.into(),
        LOCAL_FS_KEY,
        key,
        source.to_str().unwrap(),
        target.to_str().unwrap(),
        "local",
        "remote",
        None,
    )
    .await
    .unwrap();
    assert!(!ctrl.active_transfers.read()[id].running);
    let _ = ctrl.release_browse_session(key);
    assert!(ctrl.session(key).is_err());
    let mut task = records(dir.path()).remove(0);
    task.status = crate::chrome::sftp::transfer_center::TransferTaskStatus::Interrupted;
    task.end_time = None;
    std::fs::write(
        dir.path().join("sftp-transfer-center.json"),
        serialize_sftp_transfer_center(&[task]),
    )
    .unwrap();
    let entered = Arc::new(Notify::new());
    let waiting = entered.clone();
    ctrl.set_dedicated_opener(Arc::new(move |_| {
        entered.notify_one();
        Box::pin(std::future::pending())
    }));
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(ctrl.retry_transfer(id), async {
            waiting.notified().await;
            let other = controller(dir.path());
            assert!(
                !other.cancel_transfer(id),
                "a different window cannot stop this opener"
            );
            assert!(ctrl.cancel_transfer(id));
        })
    })
    .await
    .expect("retry must not wait on the opener after cancellation");
    assert!(matches!(result, Err(TransportError::Cancelled)));
    assert!(ctrl.pending_retries.read().is_empty());
    assert_eq!(
        controller(dir.path()).restored_items().unwrap()[0].status,
        SftpTransferStatus::Cancelled
    );
    assert_eq!(std::fs::read(target).unwrap(), b"original");
}

#[tokio::test]
async fn dismissed_failure_does_not_restart_from_another_windows_retained_handle() {
    let dir = tempfile::tempdir().unwrap();
    let first = controller(dir.path());
    let other = controller(dir.path());
    let id = "dismissed";
    let source = dir.path().join("source");
    let target = dir.path().join("target");
    first.register_session("host:test", "test", Arc::new(LocalFsSession::new(None)));
    assert!(first
        .transfer_file(
            id.into(),
            LOCAL_FS_KEY,
            "host:test",
            source.to_str().unwrap(),
            target.to_str().unwrap(),
            "local",
            "remote",
            None,
        )
        .await
        .is_err());
    assert_eq!(
        other.restored_items().unwrap()[0].status,
        SftpTransferStatus::Failed
    );
    other.clear_transfer_history(&[id.into()]).unwrap();
    std::fs::write(&source, b"newer content").unwrap();
    assert!(first.restart_failed_transfer(id).await.is_err());
    assert!(!target.exists());
    assert!(records(dir.path()).is_empty());
}

#[tokio::test]
async fn second_window_cannot_take_over_a_live_paused_upload_or_request_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let owner = controller(dir.path());
    let other = controller(dir.path());
    let data = payload("single");
    let peer = Target::default();
    let job = peer.start_single(owner.clone(), dir.path(), &data).await;
    assert!(owner.pause_transfer("single"));
    peer.release.notify_one();
    let checkpoint = timeout(Duration::from_secs(8), paused_event(&owner))
        .await
        .unwrap();
    let offset = checkpoint.progress.bytes_transferred;
    assert!(offset > 0 && offset < data.len() as u64);
    other.set_dedicated_opener(Arc::new(|_| panic!("a stale retry must not dial")));
    let rows = records(dir.path());
    assert!(other.retry_transfer("single").await.is_err());
    assert!(!other.cancel_transfer("single"));
    assert!(other.clear_transfer_history(&["single".into()]).is_err());
    assert_eq!(records(dir.path()), rows);
    assert_eq!(*peer.bytes.lock(), data[..offset as usize]);
    assert!(owner.resume_transfer("single"));
    timeout(Duration::from_secs(8), job)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(*peer.bytes.lock(), data);
    assert_eq!(
        other.restored_items().unwrap()[0].status,
        SftpTransferStatus::Completed
    );
    assert!(owner.active_transfers.read().contains_key("single"));
    owner.clear_transfer_history(&["single".into()]).unwrap();
    assert!(!owner.active_transfers.read().contains_key("single"));
    assert!(owner.control_epochs.is_epoch_current("single", 0));
    assert!(other.restored_items().unwrap().is_empty());
}
