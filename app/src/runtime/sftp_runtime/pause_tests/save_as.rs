use super::*;
use crate::chrome::sftp::transfer_center::TransferTaskStatus as S;
use std::fs;

fn partial(dest: &Path) -> Option<PathBuf> {
    fs::read_dir(dest.parent().unwrap())
        .unwrap()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".netcatty-download-")
        })
        .map(|e| e.path())
}

#[derive(PartialEq, Clone, Copy)]
enum Action {
    Resume,
    Changed,
    Cancel,
    CancelCold,
    ChangedPartial,
    Shorter,
    Corrupted,
}

async fn interrupted(action: Action) {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let dest = profile.join("chosen.bin");
    fs::write(&dest, b"original").unwrap();
    let mut peer = Target {
        read_fault: Some(ReadFault::HoldSecond),
        ..Default::default()
    };
    let bytes = payload("remote");
    *peer.bytes.lock() = bytes.clone();
    let hot = controller(profile);
    peer.connect(&hot, "remote").await;
    let worker = hot.clone();
    let target = dest.clone();
    let job = tokio::spawn(async move {
        worker
            .save_as_download(
                "remote",
                "/out/data",
                target.to_str().unwrap(),
                "Remote",
                None,
            )
            .await
    });
    let events = hot.progress_events();
    let id = timeout(Duration::from_secs(5), async {
        loop {
            let p = events.recv().await.unwrap().progress;
            assert_eq!(p.dest_path, dest.to_str().unwrap());
            assert_ne!(p.state, TransferState::Failed, "{:?}", p.error);
            if p.bytes_transferred == 32768 {
                break p.transfer_id;
            }
        }
    })
    .await
    .unwrap();
    assert!(hot.pause_transfer(&id));
    let paused = timeout(Duration::from_secs(5), paused_event(&hot))
        .await
        .unwrap();
    assert_eq!(paused.progress.transfer_id, id);
    assert_eq!(records(profile)[0].checkpoint_bytes, Some(32768));
    let staged = partial(&dest).unwrap();
    assert_eq!(fs::read(&staged).unwrap(), bytes[..32768]);
    assert_eq!(fs::read(&dest).unwrap(), b"original");
    if action == Action::Cancel {
        assert!(hot.cancel_transfer(&id));
        peer.release.notify_one();
        assert!(matches!(
            timeout(Duration::from_secs(5), job).await.unwrap().unwrap(),
            Err(TransportError::Cancelled)
        ));
        assert!(!staged.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"original");
        return;
    }
    job.abort();
    assert!(job.await.unwrap_err().is_cancelled());
    peer.release.notify_one();
    drop(hot);
    let cold = controller(profile);
    if action == Action::CancelCold {
        assert!(cold.cancel_transfer(&id));
        assert!(!staged.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"original");
        return;
    }
    if action == Action::Changed {
        fs::write(&dest, b"updated").unwrap();
    }
    if action == Action::ChangedPartial {
        fs::rename(&staged, profile.join("previous")).unwrap();
        fs::write(&staged, &bytes[..32768]).unwrap();
    }
    if action == Action::Shorter {
        fs::File::options()
            .write(true)
            .open(&staged)
            .unwrap()
            .set_len(3137)
            .unwrap();
    }
    if action == Action::Corrupted {
        fs::write(&staged, vec![5u8; 32768]).unwrap();
    }
    peer.read_fault = None;
    peer.connect(&cold, "remote").await;
    let result = timeout(Duration::from_secs(10), cold.retry_transfer(&id))
        .await
        .unwrap();
    if matches!(action, Action::Resume | Action::Shorter) {
        result.unwrap();
        assert_eq!(fs::read(&dest).unwrap(), bytes);
        assert!(!staged.exists());
        assert_eq!(records(profile)[0].status, S::Completed);
    } else {
        assert!(result.is_err());
        assert_eq!(
            fs::read(&dest).unwrap(),
            if action == Action::Changed {
                &b"updated"[..]
            } else {
                &b"original"[..]
            }
        );
        if action == Action::Corrupted {
            assert_eq!(fs::read(&staged).unwrap(), vec![5u8; 32768]);
            return;
        }
        assert_eq!(fs::read(&staged).unwrap(), bytes[..32768]);
    }
}

#[tokio::test]
async fn overwrite_resumes_on_restart() {
    interrupted(Action::Resume).await;
}
#[tokio::test]
async fn preserve_changed_original() {
    interrupted(Action::Changed).await;
}
#[tokio::test]
async fn reject_swapped_partial() {
    interrupted(Action::ChangedPartial).await;
}
#[tokio::test]
async fn explicit_cancel_discards_only_partial() {
    interrupted(Action::Cancel).await;
}
#[tokio::test]
async fn cold_cancel_discards_only_partial() {
    interrupted(Action::CancelCold).await;
}

#[tokio::test]
async fn shorter_durable_prefix() {
    interrupted(Action::Shorter).await;
}
#[tokio::test]
async fn reject_same_size_bad_prefix() {
    interrupted(Action::Corrupted).await;
}

#[tokio::test]
async fn new_name_and_existing_link_receive_only_complete_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let file = profile.join("chosen");
    let peer = Target {
        mtime: 1_702_200_000,
        ..Default::default()
    };
    *peer.bytes.lock() = b"complete".to_vec();
    let ctrl = controller(profile);
    peer.connect(&ctrl, "remote").await;
    let result = ctrl
        .save_as_download(
            "remote",
            "/out/data",
            file.to_str().unwrap(),
            "Remote",
            None,
        )
        .await
        .unwrap();
    assert_eq!(result.dest_path, file.to_str().unwrap());
    assert_eq!(fs::read(&file).unwrap(), b"complete");
    assert_eq!(
        file.metadata()
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
        u64::from(peer.mtime)
    );
    assert!(partial(&file).is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let link = profile.join("chosen-link");
        symlink("chosen", &link).unwrap();
        fs::write(&file, b"prior").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let done = ctrl
            .save_as_download(
                "remote",
                "/out/data",
                link.to_str().unwrap(),
                "Remote",
                None,
            )
            .await
            .unwrap();
        assert_eq!(done.dest_path, link.to_str().unwrap());
        assert!(link.is_symlink());
        assert_eq!(fs::read(&file).unwrap(), b"complete");
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        assert!(partial(&file).is_none());
    }
}

#[tokio::test]
async fn short_read_preserves_original_until_retry() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let file = profile.join("chosen");
    fs::write(&file, b"intact").unwrap();
    let mut peer = Target {
        read_fault: Some(ReadFault::EarlyEof),
        ..Default::default()
    };
    let bytes = payload("remote");
    *peer.bytes.lock() = bytes.clone();
    let hot = controller(profile);
    peer.connect(&hot, "remote").await;
    hot.save_as_download(
        "remote",
        "/out/data",
        file.to_str().unwrap(),
        "Remote",
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(fs::read(&file).unwrap(), b"intact");
    let task = records(profile).remove(0);
    assert_eq!(task.status, S::Failed);
    drop(hot);
    peer.read_fault = None;
    let cold = controller(profile);
    peer.connect(&cold, "remote").await;
    cold.restart_failed_transfer(&task.id).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert!(partial(&file).is_none());
}

#[tokio::test]
async fn local_save_as_also_uses_staging_and_rejects_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let source = profile.join("source");
    let dest = profile.join("copy");
    fs::write(&source, b"complete local bytes").unwrap();
    fs::hard_link(&source, &dest).unwrap();
    let ctrl = controller(profile);
    let save = || {
        ctrl.save_as_download(
            LOCAL_FS_KEY,
            source.to_str().unwrap(),
            dest.to_str().unwrap(),
            "Local",
            None,
        )
    };
    assert!(save().await.is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"complete local bytes");
    assert!(partial(&dest).is_none());
    fs::remove_file(&dest).unwrap();
    fs::write(&dest, b"original").unwrap();
    let done = save().await.unwrap();
    assert_eq!(done.direction, TransferDirection::LocalToLocal);
    assert_eq!(fs::read(&dest).unwrap(), b"complete local bytes");
    assert!(partial(&dest).is_none());
}

#[tokio::test]
async fn clearing_a_failed_download_discards_its_partial() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let file = profile.join("chosen");
    let peer = Target {
        read_fault: Some(ReadFault::EarlyEof),
        ..Default::default()
    };
    *peer.bytes.lock() = payload("remote");
    let hot = controller(profile);
    peer.connect(&hot, "remote").await;
    hot.save_as_download(
        "remote",
        "/out/data",
        file.to_str().unwrap(),
        "Remote",
        None,
    )
    .await
    .unwrap_err();
    assert!(!file.exists());
    assert!(partial(&file).is_some());
    hot.clear_transfer_history(&[records(profile).remove(0).id])
        .unwrap();
    assert!(partial(&file).is_none());
    assert!(!file.exists());
}
