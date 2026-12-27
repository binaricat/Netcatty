use super::*;
use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;

#[tokio::test]
async fn single_retry_after_disconnect_rechecks_destination_before_overwrite() {
    let data = payload("close");
    for replace in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let source = profile.join("close/data");
        let check = |status| {
            let rows = records(profile);
            assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_eq!(row.id, "single");
            assert_eq!(row.status, status);
            assert!(!row.is_directory && row.parent_task_id.is_none());
            assert_eq!(Path::new(&row.source_path), source);
            assert_eq!(row.target_path, "/out/data");
            assert_eq!(row.source_connection_id, LOCAL_FS_KEY);
            assert_eq!(row.target_connection_id, "close");
            assert!(std::fs::read(&source).unwrap() == data);
        };
        let ctrl = controller(profile);
        let cut = Arc::new(Notify::new());
        let mut target = Target {
            disconnect: Some(cut.clone()),
            hold_write_end: Some(65536),
            mtime: 1,
            ..Default::default()
        };
        let job = target.start_single(ctrl.clone(), profile, &data).await;
        target.release.notify_one();
        let limit = Duration::from_secs(15);
        timeout(limit, target.first_write.notified()).await.unwrap();
        assert!(*target.bytes.lock() == data[..65536]);
        assert_eq!(*target.acknowledged.lock(), 32768);
        cut.notify_one();
        timeout(limit, job).await.unwrap().unwrap().unwrap_err();
        target.release.notify_one();
        drop(ctrl);
        check(S::Failed);

        let fresh = controller(profile);
        target.disconnect = None;
        target.omit_file_type = !replace;
        target.hold_write_end = None;
        target.writes.lock().clear();
        target.connect(&fresh, "close").await;
        let events = fresh.runtime_events();
        let retry = tokio::spawn(async move { fresh.retry_transfer("single").await });
        let event = timeout(limit, events.recv()).await.unwrap().unwrap();
        let SftpRuntimeEvent::ConflictDetected { item, reply } = event else {
            panic!("expected a conflict for the unverified partial file");
        };
        assert_eq!(item.transfer_id, "single");
        assert_eq!(item.target_path, "/out/data");
        assert_eq!(item.existing_size, 65536);
        use crate::chrome::sftp::transfer_center::{preferred_conflict_action, SftpConflictPreferredAction};
        assert_eq!(item.existing_type, replace.then_some(SftpConflictExistingType::File));
        assert_eq!(
            preferred_conflict_action(item.is_directory, item.existing_type),
            if replace { SftpConflictPreferredAction::Replace } else { SftpConflictPreferredAction::Duplicate }
        );
        assert!(target.writes.lock().is_empty());
        assert!(*target.bytes.lock() == data[..65536]);
        let choice = if replace {
            *target.bytes.lock() = b"independent replacement".to_vec();
            SftpConflictResolution::Overwrite
        } else {
            SftpConflictResolution::Skip
        };
        reply.send((choice, false)).await.unwrap();
        let result = timeout(limit, retry).await.unwrap().unwrap();
        assert!(target.writes.lock().is_empty());
        if replace {
            assert!(result.unwrap_err().to_string().contains("changed while resolving"));
            assert_eq!(&**target.bytes.lock(), b"independent replacement");
            check(S::Failed);
        } else {
            result.unwrap();
            assert!(*target.bytes.lock() == data[..65536]);
            check(S::Cancelled);
        }
    }
}
