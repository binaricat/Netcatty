use super::*;

/// Electron may provide the directory checkpoint without any completed child
/// rows. Rebuild those rows before reusing the existing destination checks.
impl LiveSftpController {
    pub(super) async fn restore_directory_manifest(
        &self,
        handle: &ActiveTransferHandle,
        parent: &PersistedTransferTask,
        previous: &mut HashMap<(String, String), PersistedTransferTask>,
    ) -> Result<(), TransportError> {
        let Some(checkpoint) = &parent.directory_checkpoint else {
            return Ok(());
        };
        if parent.source_path != handle.source_path
            || parent.target_path != handle.dest_path
            || parent.target_connection_key.as_ref() != Some(&handle.endpoint_fingerprint)
        {
            return Err(TransportError::Io(
                "Reconnect the original directory transfer endpoints.".into(),
            ));
        }
        let session = self.session(&handle.source_fs_key)?;
        let cancel = handle.controller.cancel_token();
        let mut todo = vec![(parent.source_path.clone(), parent.target_path.clone())];
        let mut scanned = Vec::new();
        let mut directories = 0;
        let mut entries = 0;
        while let Some((from, to)) = todo.pop() {
            directories += 1;
            if directories > 50_000 {
                return Err(TransportError::Io(
                    "Directory traversal limit exceeded".into(),
                ));
            }
            let listing = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                result = session.list(&from) => result?,
            };
            entries += listing.len();
            if entries > 200_000 {
                return Err(TransportError::Io("Directory entry limit exceeded".into()));
            }
            for item in listing {
                let source = Self::entry_path(&from, &item.name)?;
                let target =
                    join_transfer_entry(&to, &item.name).map_err(TransportError::Protocol)?;
                match item.kind {
                    TransportEntryKind::Directory => todo.push((source, target)),
                    TransportEntryKind::File => {
                        scanned.push((source, target, item.size, item.modified_ms.max(0) as u64))
                    }
                    TransportEntryKind::Symlink => {
                        return Err(TransportError::Io(
                            "Restart this directory transfer to verify symbolic links.".into(),
                        ));
                    }
                }
            }
        }
        let rebuilt = checkpoint.restored_children(parent, &mut scanned, previous)
            .ok_or_else(||TransportError::Io("The source directory changed. Restart the transfer to confirm the destination.".into()))?;
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if !Arc::ptr_eq(&session, &self.session(&handle.source_fs_key)?) {
            return Err(TransportError::Io(
                "The source connection changed during directory verification.".into(),
            ));
        }
        self.history
            .as_ref()
            .expect("restoring persisted directory")
            .rebuild_directory(parent, previous, &rebuilt)?;
        for row in rebuilt {
            previous.insert((row.source_path.clone(), row.target_path.clone()), row);
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[tokio::test]
async fn directory_manifest_rebuilds_omitted_children_before_restart() {
    use crate::chrome::sftp::transfer_center::TransferTaskStatus;
    let profile = tempfile::tempdir().unwrap();
    let source = profile.path().join("src");
    let target = profile.path().join("dst");
    let history = profile.path().join("sftp-transfer-center.json");
    std::fs::create_dir(&source).unwrap();
    // Uppercase B comes after lowercase a in the Electron walk, not before it.
    for name in ["B.txt", "a.txt"] {
        std::fs::write(source.join(name), "old").unwrap();
    }
    for i in 0..14 {
        std::fs::write(source.join(format!("f{i:02}")), "old").unwrap();
    }
    let controller = || {
        LiveSftpController::with_local_home(profile.path().into())
            .with_transfer_history(Some(profile.path()))
    };
    let (src, dst) = (source.to_str().unwrap(), target.to_str().unwrap());
    let first = controller();
    let run = first
        .run_folder_copy(LOCAL_FS_KEY, LOCAL_FS_KEY, src, dst, false, None)
        .await
        .unwrap();
    let (parent, mut files) = first
        .history
        .as_ref()
        .unwrap()
        .folder_snapshot(&run.transfer_id)
        .unwrap();
    let mut parent = parent.unwrap();
    parent.status = TransferTaskStatus::Interrupted;
    parent.end_time = None;
    assert_eq!(files.len(), 16);
    for file in &mut files {
        file.source_last_modified = Some(
            first
                .session(LOCAL_FS_KEY)
                .unwrap()
                .stat(&file.source_path)
                .await
                .unwrap()
                .modified_ms as u64,
        );
    }
    files.insert(0, parent);
    let mut doc: serde_json::Value =
        serde_json::from_str(&serialize_sftp_transfer_center(&files)).unwrap();
    let first_row = &doc["tasks"][0]["completedFileTable"]["rows"][0][1];
    assert_eq!(first_row["sourcePath"], source.join("a.txt").to_str().unwrap());
    assert!(
        doc["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("completedFileTable")
            .is_some()
    );
    std::fs::write(&history, doc.to_string()).unwrap();
    let journal = first.history.as_ref().unwrap();
    let (legacy, children) = journal.folder_snapshot(&run.transfer_id).unwrap();
    assert_eq!(legacy.unwrap().directory_checkpoint.unwrap().completed, 16);
    assert!(children.is_empty());

    // An in-use journal still addresses individual child IDs. Once the lease
    // is released, a later save can fold all clean rows, including those
    // after the cleanup warning. Reopen this actual snapshot for the retry.
    files[0].total_bytes = 16;
    files[0].transferred_bytes = 0;
    files.iter_mut().find(|t| t.file_name == "f01").unwrap().warning = Some("cleanup".into());
    let raw = serialize_sftp_transfer_center(&files).replacen("\"version\":1", "\"version\":1.0", 1);
    std::fs::write(&history, raw).unwrap();
    let lease = journal.acquire_task(&run.transfer_id).unwrap();
    journal.save(files[0].clone(), None).unwrap();
    assert_eq!(journal.folder_snapshot(&run.transfer_id).unwrap().1.len(), 16);
    drop(lease);
    journal.save(files[0].clone(), None).unwrap();
    let (folded, exceptions) = journal.folder_snapshot(&run.transfer_id).unwrap();
    let cp = folded.unwrap().directory_checkpoint.unwrap();
    assert_eq!((cp.covered, cp.completed), (16, 15));
    assert_eq!(exceptions.len(), 1);
    assert_eq!(exceptions[0].warning.as_deref(), Some("cleanup"));
    let visible = journal.items().unwrap();
    assert_eq!(visible.iter().find(|t| t.id == run.transfer_id).unwrap().transferred_bytes, 16);
    assert_eq!(exceptions[0].directory_entry_index, Some(3));
    std::fs::write(target.join("f00"), "new").unwrap();
    std::fs::write(source.join("z"), "last").unwrap();
    let restored = controller();
    restored
        .run_folder_copy(
            LOCAL_FS_KEY,
            LOCAL_FS_KEY,
            src,
            dst,
            false,
            Some(&run.transfer_id),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(target.join("f00")).unwrap(), b"new");
    assert_eq!(std::fs::read(target.join("z")).unwrap(), b"last");
}
