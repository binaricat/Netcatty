use super::*;
use std::fs;

fn previous_backup(path: &str) -> PathBuf {
    let digest = format!("{:x}", Sha256::digest(path.as_bytes()));
    Path::new(path).with_file_name(format!(".netcatty-backup-{}-item.bak", &digest[..16]))
}

#[tokio::test]
async fn replacing_does_not_delete_an_unrelated_directory_named_like_an_old_backup() {
    let case = Case::new(false);
    let backup = previous_backup(&case.item.target_path);
    fs::create_dir(&backup).unwrap();
    fs::write(backup.join("unrelated"), b"keep me").unwrap();
    case.fs.continue_copy.notify_one();
    case.run().await.unwrap().unwrap();
    assert_eq!(
        fs::read(case.original_path()).unwrap(),
        b"new binary bytes\0!"
    );
    assert_eq!(fs::read(backup.join("unrelated")).unwrap(), b"keep me");
}

pub(super) fn sibling(case: &Case, prefix: &str) -> PathBuf {
    let files: Vec<_> = fs::read_dir(&case.item.target_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(prefix)
        })
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    files[0].clone()
}

pub(super) fn assert_recovery(case: &Case, error: &str) {
    let backup = sibling(case, ".netcatty-backup-");
    let incoming = sibling(case, ".netcatty-incoming-");
    for path in [&backup, &incoming] {
        assert!(error.contains(path.to_str().unwrap()), "{error}")
    }
    assert_eq!(fs::read(backup).unwrap(), b"unchanged");
    assert_eq!(fs::read(incoming).unwrap(), b"new binary bytes\0!");
}

#[tokio::test]
async fn concurrent_file_keeps_prepared_editor_and_external_drafts_for_recovery() {
    for external in [false, true] {
        let case = Case::new(false);
        let path = &case.item.target_path;
        case.fs.concurrent_writer.store(true, SeqCst);
        case.fs.continue_copy.notify_one();
        let content = Bytes::from_static(b"editor draft");
        let save = || async {
            if external {
                let local = case.temp.path().join("draft");
                fs::write(&local, &content).unwrap();
                case.rt
                    .publish_external_edit(
                        case.fs.as_ref(),
                        &local,
                        path,
                        path.clone(),
                        CancellationToken::new(),
                    )
                    .await.map(|(written, _)| written)
            } else {
                case.rt
                    .publish_editor_bytes(
                        case.fs.as_ref(),
                        content.clone(),
                        path,
                        path.clone(),
                        CancellationToken::new(),
                    )
                    .await
            }
        };
        let error = save().await.unwrap_err().to_string();
        let backup = sibling(&case, ".netcatty-backup-");
        let draft = sibling(&case, ".netcatty-upload-");
        assert_eq!(fs::read(path).unwrap(), b"another writer");
        for p in [&backup, &draft] {
            assert!(error.contains(p.to_str().unwrap()), "{error}")
        }
        assert_eq!(fs::read(&backup).unwrap(), b"unchanged");
        assert_eq!(save().await.unwrap(), content.len() as u64);
        assert_eq!(fs::read(path).unwrap(), content.as_ref());
        assert!(!backup.exists());
        assert_eq!(fs::read(draft).unwrap(), content.as_ref());
    }
}

#[tokio::test]
async fn vanished_target_publishes_exclusively_without_adopting_prior_backup() {
    for directory in [false, true] {
        for race in [false, true] {
            let case = Case::new(directory);
            let old = if directory {
                previous_backup(&case.item.target_path)
            } else {
                Path::new(&case.item.target_dir).join(".netcatty-backup-unrelated.bak")
            };
            fs::rename(&case.item.target_path, &old).unwrap();
            case.fs.continue_copy.notify_one();
            case.fs.concurrent_writer.store(race, SeqCst);
            let result = case.run().await.unwrap();
            let target = Path::new(&case.item.target_path);
            if race {
                result.unwrap_err();
                assert_eq!(fs::read(target).unwrap(), b"another writer");
                case.assert_finished(TransferState::Failed);
            } else {
                result.unwrap();
                case.assert_finished(TransferState::Completed);
                if directory {
                    assert_eq!(fs::read(target.join("sub/two")).unwrap(), b"56789");
                } else {
                    assert_eq!(fs::read(target).unwrap(), b"new binary bytes\0!");
                }
            }
            let prior = if directory { old.join("previous") } else { old };
            assert_eq!(fs::read(prior).unwrap(), b"unchanged");
            assert_eq!(fs::read_dir(&case.item.target_dir).unwrap().count(), 2);
        }
    }
}

#[tokio::test]
async fn local_download_does_not_reuse_or_delete_a_remote_style_backup() {
    for absent in [false, true] {
        let mut case = Case::new(false);
        case.item.source_fs_key = "target".into();
        case.item.target_fs_key = LOCAL_FS_KEY.into();
        let prior = previous_backup(&case.item.target_path);
        fs::write(&prior, b"earlier draft").unwrap();
        if absent {
            fs::remove_file(&case.item.target_path).unwrap()
        }
        case.run().await.unwrap().unwrap();
        assert_eq!(fs::read(prior).unwrap(), b"earlier draft");
        assert_eq!(
            fs::read(&case.item.target_path).unwrap(),
            b"new binary bytes\0!"
        );
    }
}
