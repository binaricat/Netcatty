use super::*;
use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;

#[tokio::test]
async fn folder_pause_at_tail_ack_or_close_waits_for_durable_child_result() {
    let data = payload("peer");
    for gate in [Some(data.len()), None, Some(65536)] {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path();
        let ctrl = controller(profile);
        let mut target = Target {
            hold_write_end: gate,
            hold_close: gate.is_none(),
            ..Default::default()
        };
        let job = target.start(ctrl.clone(), profile, "peer").await;
        target.release.notify_one();
        let blocked = if gate.is_some() { &target.first_write } else { &target.closing };
        timeout(Duration::from_secs(10), blocked.notified()).await.unwrap();
        let root = records(profile).into_iter().find(|t| t.is_directory).unwrap();
        let child = || records(profile).into_iter().find(|t| !t.is_directory).unwrap();
        assert!(ctrl.pause_transfer(&root.id));
        assert!(timeout(Duration::from_millis(200), confirmation(&ctrl)).await.is_err());
        let ack = *target.acknowledged.lock();
        assert_eq!(target.bytes.lock().len(), gate.unwrap_or(data.len()));
        if let Some(end) = gate {
            assert!(ack < end);
        } else {
            assert_eq!(ack, data.len());
        }
        assert!(child().checkpoint_bytes.unwrap_or(0) <= ack as u64);
        assert!(records(profile).iter().all(|t| t.status == S::Transferring));
        target.release.notify_one();
        let event = timeout(Duration::from_secs(10), confirmation(&ctrl)).await.unwrap();
        assert_eq!(event.progress.transfer_id, root.id);
        let prefix = *target.acknowledged.lock();
        let saved = records(profile);
        assert_eq!(saved.len(), 2);
        assert_eq!(saved.iter().find(|t| t.id == root.id).unwrap().status, S::Paused);
        let row = child();
        assert_eq!(row.parent_task_id.as_deref(), Some(root.id.as_str()));
        assert_eq!(row.transferred_bytes, prefix as u64);
        assert_eq!(row.checkpoint_bytes, Some(prefix as u64));
        assert!(*target.bytes.lock() == data[..prefix]);
        if gate == Some(65536) {
            assert!((65536..data.len()).contains(&prefix));
            assert_eq!(row.status, S::Paused);
        } else {
            assert_eq!(prefix, data.len());
            assert_eq!(row.status, S::Completed);
        }
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        drop(ctrl);
        let cold = controller(profile);
        let restored = cold.restored_items().unwrap();
        let parent = restored.iter().find(|t| t.id == root.id).unwrap();
        assert_eq!(parent.status, SftpTransferStatus::Interrupted);
        // The restored list folds only clean completions. The writer's journal
        // still supplies the precise receipt used by the destination check.
        let (_, receipts) = cold.history.as_ref().unwrap().folder_snapshot(&root.id).unwrap();
        assert_eq!(receipts, [row.clone()]);
        if prefix == data.len() {
            assert_eq!(restored.len(), 1);
            assert_eq!(parent.transferred_bytes, 1);
            assert_eq!(receipts[0].status, S::Completed);
        } else {
            assert_eq!(restored.len(), 2);
            let restored_child = restored.iter().find(|t| t.id == row.id).unwrap();
            assert_eq!(restored_child.details.checkpoint_bytes, Some(prefix as u64));
            assert_eq!(restored_child.status, SftpTransferStatus::Interrupted);
        }
        target.hold_close = false;
        target.hold_write_end = None;
        target.connect(&cold, "peer").await;
        let writes = target.writes.lock().len();
        timeout(Duration::from_secs(10), cold.resume_folder(
            &root.id, LOCAL_FS_KEY, "peer", &root.source_path, &root.target_path,
        )).await.unwrap().unwrap();
        assert_eq!(target.writes.lock().get(writes).copied(), (prefix < data.len()).then_some(prefix as u64));
        assert!(*target.bytes.lock() == data);
        let finished = records(profile);
        assert_eq!(finished.len(), 2);
        assert!(finished.iter().all(|t| t.status == S::Completed));
        assert_eq!(child().transferred_bytes, data.len() as u64);
    }
}
