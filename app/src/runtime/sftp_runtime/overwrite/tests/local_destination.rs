use super::*;
use std::fs;

fn download() -> Case {
    let mut case = Case::new(false);
    case.item.source_fs_key = "target".into();
    case.item.target_fs_key = LOCAL_FS_KEY.into();
    case.fs.hold_source.store(true, SeqCst);
    case
}

#[tokio::test]
async fn local_download_keeps_a_new_inode_even_with_identical_metadata() {
    let case = download();
    let path = case.original_path();
    let stat = fs::metadata(&path).unwrap();
    let before = case.fs.real.lstat(&case.item.target_path).await.unwrap();
    let run = case.run();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        case.fs.arrived.notified(),
    )
    .await
    .unwrap();
    let incoming = case.temp.path().join("new-owner");
    fs::write(&incoming, b"new-state").unwrap();
    let file = fs::File::options().write(true).open(&incoming).unwrap();
    file.set_modified(stat.modified().unwrap()).unwrap();
    file.set_permissions(stat.permissions()).unwrap();
    drop(file);
    fs::rename(incoming, &path).unwrap();
    assert_eq!(
        before,
        case.fs.real.lstat(&case.item.target_path).await.unwrap()
    );
    case.fs.continue_copy.notify_one();
    let result = run.await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new-state");
    assert!(result.unwrap_err().to_string().contains("changed"));
    case.assert_finished(TransferState::Failed);
    assert_eq!(fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
}

#[tokio::test]
async fn local_publication_checks_backup_identity_and_never_overwrites_a_late_arrival() {
    for before_backup in [true, false] {
        let case = Case::new(false);
        let path = &case.item.target_path;
        let staged = Path::new(&case.item.target_dir).join("prepared");
        fs::write(&staged, b"prepared").unwrap();
        let backup = private_backup(path);
        let target = ReplacementTarget {
            state: Default::default(),
            staged: staged.to_str().unwrap().into(),
            backup: backup.clone(),
            final_path: path.clone(),
            original: Some(case.fs.real.lstat(path).await.unwrap()),
            local_original: Some(LocalIdentity::read(path).await.unwrap()),
            directory: false,
            unlink_before_replace: false,
        };
        case.fs.swap_before_backup.store(before_backup, SeqCst);
        case.fs.concurrent_writer.store(!before_backup, SeqCst);
        case.fs.continue_copy.notify_one();
        let err = target
            .commit(case.fs.as_ref(), &TransferController::new(), None)
            .await
            .unwrap_err()
            .to_string();
        if before_backup {
            assert!(err.contains("changed"), "{err}");
            assert_eq!(fs::read(path).unwrap(), b"new-state");
            assert!(!Path::new(&backup).exists());
        } else {
            assert!(err.contains(&backup), "{err}");
            assert_eq!(fs::read(path).unwrap(), b"another writer");
            assert_eq!(fs::read(backup).unwrap(), b"unchanged");
            assert_eq!(*target.state.lock(), PublicationState::RecoveryRequired);
        }
        assert_eq!(fs::read(staged).unwrap(), b"prepared");
    }
}
