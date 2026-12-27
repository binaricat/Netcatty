use super::*;
use std::fs;

#[tokio::test]
async fn remote_overwrite_keeps_concurrent_equal_metadata_rewrite() {
    let case = Case::new(false);
    let target = case.original_path();
    let meta = fs::metadata(&target).unwrap();
    let before = case.fs.real.lstat(&case.item.target_path).await.unwrap();
    let run = case.run();
    case.at_publication().await;
    // Preserve inode, length, mode, ownership and timestamp.
    fs::write(&target, b"new-state").unwrap();
    fs::File::options()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(meta.modified().unwrap())
        .unwrap();
    let after = case.fs.real.lstat(&case.item.target_path).await.unwrap();
    assert_eq!(before, after);
    case.fs.continue_copy.notify_one();
    let result = run.await.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new-state");
    assert!(result.unwrap_err().to_string().contains("contents changed"));
    case.assert_finished(TransferState::Failed);
    assert_eq!(fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
    assert_eq!(
        fs::read(&case.item.source_path).unwrap(),
        b"new binary bytes\0!"
    );
}

#[tokio::test]
async fn write_only_initial_snapshot_allows_metadata_fallback_but_recheck_must_succeed() {
    for mode in ["write-only", "denied-later", "short-later"] {
        let case = Case::new(false);
        case.fs.deny_verify.store(mode == "write-only", SeqCst);
        let run = case.run();
        case.at_publication().await;
        assert_eq!(case.fs.verify_reads.load(SeqCst), 1);
        case.fs.deny_verify.store(mode == "denied-later", SeqCst);
        case.fs.truncate_verify.store(mode == "short-later", SeqCst);
        case.fs.continue_copy.notify_one();
        let result = run.await.unwrap();
        if mode == "write-only" {
            result.unwrap();
            case.assert_finished(TransferState::Completed);
            assert_eq!(
                fs::read(case.original_path()).unwrap(),
                b"new binary bytes\0!"
            );
        } else {
            result.unwrap_err();
            case.assert_finished(TransferState::Failed);
            assert_eq!(case.fs.verify_reads.load(SeqCst), 2);
            assert_eq!(fs::read(case.original_path()).unwrap(), b"unchanged");
        }
        assert_eq!(fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn cancellation_during_either_destination_read_drains_the_reader_and_never_publishes() {
    for initial in [true, false] {
        let case = Case::new(false);
        case.fs.hold_verify.store(initial, SeqCst);
        let run = case.run();
        if !initial {
            case.at_publication().await;
            case.fs.hold_verify.store(true, SeqCst);
            case.fs.continue_copy.notify_one();
        }
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            case.fs.verify_started.notified(),
        )
        .await
        .unwrap();
        assert!(case.rt.cancel_transfer(&case.item.transfer_id));
        let result = tokio::time::timeout(std::time::Duration::from_secs(5), run)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result, Err(TransportError::Cancelled)));
        assert!(case.fs.verify_closed.load(SeqCst));
        if initial {
            assert_eq!(case.fs.writes.load(SeqCst), 0);
        }
        assert_eq!(fs::read(case.original_path()).unwrap(), b"unchanged");
        assert_eq!(fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
        case.assert_finished(TransferState::Cancelled);
    }
}
