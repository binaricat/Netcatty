use super::*;
use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
use std::fs;

fn controller(root: &Path) -> LiveSftpController {
    let ctrl = LiveSftpController::with_local_home(root.into()).with_transfer_history(Some(root));
    for name in ["host:first", "host:second"] {
        ctrl.register_ssh_filesystem(
            name,
            name.into(),
            Arc::new(LocalFsSession::new(None)),
            ActiveFileProtocol::Sftp,
        );
    }
    ctrl
}

#[tokio::test]
async fn cold_zero_resume_publishes_only_the_planned_snapshot_at_a_missing_destination() {
    for (source_key, target_key, planned, present) in [
        ("host:first", LOCAL_FS_KEY, Some(4), false),
        ("host:first", LOCAL_FS_KEY, Some(0), false),
        ("host:first", "host:second", Some(4), false),
        ("host:first", "host:second", Some(0), false),
        (LOCAL_FS_KEY, "host:second", None, false),
        (LOCAL_FS_KEY, "host:second", None, true),
        ("host:first", LOCAL_FS_KEY, Some(4), true),
    ] {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("log");
        let output = root.path().join("dest");
        let old = controller(root.path());
        let original = b"data";
        fs::write(&input, original).unwrap();
        old.transfer_file(
            "cold".into(),
            source_key,
            target_key,
            input.to_str().unwrap(),
            output.to_str().unwrap(),
            "src",
            "dst",
            None,
        )
        .await
        .unwrap();
        let history = old.history.as_ref().unwrap();
        let mut row = history.snapshot("cold").unwrap().unwrap();
        row.status = Status::Paused;
        row.transferred_bytes = 0;
        row.end_time = None;
        row.total_bytes = planned.unwrap_or_default();
        row.checkpoint_bytes = planned.map(|_| 0);
        row.source_last_modified = planned.map(|_| 1);
        history.save(row, None).unwrap();
        drop(old);
        if present {
            fs::write(&output, b"").unwrap();
        } else {
            fs::remove_file(&output).unwrap();
        }
        if planned.is_some() {
            fs::write(&input, b"data appended").unwrap();
        }
        let fresh = controller(root.path());
        fresh.retry_transfer("cold").await.unwrap();
        let saved = fresh
            .history
            .as_ref()
            .unwrap()
            .snapshot("cold")
            .unwrap()
            .unwrap();
        if present {
            assert_eq!(saved.status, Status::Attention);
            assert_eq!(fs::metadata(&output).unwrap().len(), 0);
        } else {
            assert_eq!(saved.status, Status::Completed);
            assert_eq!(
                fs::read(&output).unwrap(),
                &original[..planned.unwrap_or(4) as usize]
            );
        }
        assert!(!fs::read_dir(root.path()).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".netcatty-incoming-")
        }));
    }
}

#[tokio::test]
async fn remote_relay_folder_checks_same_size_completed_children_before_skipping() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("from");
    let target = root.path().join("to");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("log"), b"saved").unwrap();
    let old = controller(root.path());
    let (src, dst) = (source.to_str().unwrap(), target.to_str().unwrap());
    let first = old
        .run_folder_copy("host:first", "host:second", src, dst, false, None)
        .await
        .unwrap();
    let history = old.history.as_ref().unwrap();
    let mut parent = history.snapshot(&first.transfer_id).unwrap().unwrap();
    parent.status = Status::Interrupted;
    parent.end_time = None;
    history.save(parent, None).unwrap();
    drop(old);
    fs::write(target.join("log"), b"other").unwrap();
    let fresh = controller(root.path());
    let result = fresh.retry_transfer(&first.transfer_id).await;
    assert!(result.is_err(), "{result:?}");
    assert_eq!(fs::read(target.join("log")).unwrap(), b"other");
}

#[tokio::test]
async fn cold_resume_source_changes_reset_stale_offsets_without_clobbering_the_destination() {
    use tokio::time::{Duration, timeout};
    for (source, target, new_bytes, modified) in [
        (LOCAL_FS_KEY, "host:second", "edit", true),
        ("host:first", LOCAL_FS_KEY, "edit", true),
        ("host:first", "host:second", "edit", true),
        (LOCAL_FS_KEY, "host:second", "longer", false),
        ("host:first", LOCAL_FS_KEY, "x", false),
        ("host:first", "host:second", "xyz", false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("input");
        let output = root.path().join("output");
        let old = controller(root.path());
        fs::write(&input, "data").unwrap();
        old.transfer_file(
            "changed".into(),
            source,
            target,
            input.to_str().unwrap(),
            output.to_str().unwrap(),
            "src",
            "dst",
            None,
        )
        .await
        .unwrap();
        let history = old.history.as_ref().unwrap();
        let mut task = history.snapshot("changed").unwrap().unwrap();
        task.status = Status::Paused;
        task.end_time = None;
        task.checkpoint_bytes = Some(2);
        task.transferred_bytes = 2;
        task.source_last_modified = Some(1);
        history.save(task, None).unwrap();
        drop(old);
        fs::write(&input, new_bytes).unwrap();
        fs::write(&output, "da").unwrap();
        let limit = Duration::from_secs(5);
        if modified {
            let cold = controller(root.path());
            timeout(limit, cold.retry_transfer("changed"))
                .await
                .unwrap()
                .unwrap();
            let SftpRuntimeEvent::RetryRowRefreshed(row) =
                cold.runtime_events().try_recv().unwrap()
            else {
                panic!("source modification must refresh the row");
            };
            assert_eq!(row.status, Status::Attention);
            assert_eq!(row.reconnect_required, Some(false));
            assert_eq!(row.retryable, Some(true));
            assert_eq!(
                (row.checkpoint_bytes, row.transferred_bytes, row.speed),
                (Some(0), 0, 0)
            );
            assert!(row.error.as_deref().unwrap().contains("modified"));
            assert_eq!(fs::read(&output).unwrap(), b"da");
            assert_eq!(
                cold.history
                    .as_ref()
                    .unwrap()
                    .snapshot("changed")
                    .unwrap()
                    .unwrap(),
                *row
            );
        }
        let resumed = controller(root.path());
        let events = resumed.runtime_events();
        let resolve = async {
            let SftpRuntimeEvent::ConflictDetected { item, reply } = events.recv().await.unwrap()
            else {
                panic!("restarting at zero must recheck existing paths");
            };
            assert_eq!(item.transfer_id, "changed");
            assert_eq!(fs::read(&output).unwrap(), b"da");
            reply
                .send((SftpConflictResolution::Overwrite, false))
                .await
                .unwrap();
        };
        let (result, ()) = timeout(limit, async {
            tokio::join!(resumed.retry_transfer("changed"), resolve)
        })
        .await
        .unwrap();
        result.unwrap();
        assert_eq!(fs::read_to_string(&output).unwrap(), new_bytes);
        let saved = resumed
            .history
            .as_ref()
            .unwrap()
            .snapshot("changed")
            .unwrap()
            .unwrap();
        assert_eq!(saved.status, Status::Completed);
        assert_eq!(saved.transferred_bytes, new_bytes.len() as u64);
    }
}
