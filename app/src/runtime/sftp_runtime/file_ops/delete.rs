use super::*;
impl LiveSftpController {
    /// Delete one or more full paths grouped by parent directory, refreshing every
    /// affected parent directory on completion (`useSftpPaneDialogs.ts:269-305`).
    #[cfg(test)]
    pub async fn delete_paths(
        &self,
        fs_key: &str,
        targets: &[String],
    ) -> Result<DeleteOutcome, TransportError> {
        self.delete_paths_for_session(fs_key, targets, self.session(fs_key)?, DeleteMode::Pane)
            .await
    }

    pub(crate) async fn delete_paths_for_session(
        &self,
        fs_key: &str,
        targets: &[String],
        session: Arc<dyn SftpSession>,
        mode: DeleteMode,
    ) -> Result<DeleteOutcome, TransportError> {
        let check = || {
            if self
                .session(fs_key)
                .is_ok_and(|current| Arc::ptr_eq(&current, &session))
            {
                Ok(())
            } else {
                Err(TransportError::Cancelled)
            }
        };
        let mut outcome = DeleteOutcome::default();
        let mut interrupted = false;
        for (parent, names) in group_paths_by_parent(targets) {
            let mut changed = false;
            // useSftpPaneActions.deleteFilesAtPath starts all siblings together.
            // Bound outstanding requests and await every result before offering a
            // retry. The terminal sidebar still stops at the first failed item.
            let width = if mode == DeleteMode::Pane { 8 } else { 1 };
            let mut group_failed = false;
            for batch in names.chunks(width) {
                let paths = batch.iter().map(|name| join_posix_path(&parent, name));
                if interrupted {
                    outcome.remaining.extend(paths);
                    continue;
                }
                let results = futures::future::join_all(paths.map(|path| {
                    let session = &session;
                    let check = &check;
                    async move {
                        check()?;
                        let result = match session.lstat(&path).await {
                            Ok(entry) => {
                                check()?;
                                session
                                    .delete(&path, entry.kind == TransportEntryKind::Directory)
                                    .await
                            }
                            Err(error) => Err(error),
                        };
                        Ok::<_, TransportError>((path, result))
                    }
                }))
                .await;
                for result in results {
                    match result? {
                        (_, Ok(()) | Err(TransportError::NotFound(_))) => changed = true,
                        (path, Err(error)) => {
                            group_failed = true;
                            interrupted |=
                                mode == DeleteMode::Sidebar || mutation_session_lost(&error);
                            outcome.errors.push(DeleteError::Delete(error));
                            outcome.remaining.push(path);
                        }
                    }
                }
            }
            interrupted |= group_failed;
            if changed {
                match self
                    .list_dir_for_session(fs_key, &parent, session.clone())
                    .await
                {
                    Ok(entries) => outcome.listings.push((parent, entries)),
                    Err(error) => {
                        interrupted |= mutation_session_lost(&error);
                        outcome.errors.push(DeleteError::Refresh(error));
                    }
                }
            }
        }
        Ok(outcome)
    }
}

#[cfg(test)]
#[tokio::test]
async fn pane_delete_finishes_siblings_but_stops_before_next_directory() {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};

    let root = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().to_owned());
    let dir = Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    let paths = ["/lab/a", "/lab/b", "/lab/c", "/next/d"].map(str::to_owned);
    for path in &paths[..3] {
        dir.lock().files.insert(path.clone(), b"selected".to_vec());
    }
    let key = "host:batch-delete";
    Target::for_delete(dir.clone()).connect(&ctrl, key).await;
    // The loopback server rejects the first REMOVE of b. c is in the same
    // group and d must not be attempted until a new confirmation.
    let result = ctrl.delete_paths(key, &paths).await.unwrap();
    assert_eq!(result.remaining, ["/lab/b", "/next/d"]);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(result.listings.len(), 1);
    {
        let mut peer = dir.lock();
        peer.removes.sort();
        assert_eq!(peer.removes, ["/lab/a", "/lab/b", "/lab/c"]);
        assert_eq!(peer.files.len(), 1);
        assert!(peer.files.contains_key("/lab/b"));
        assert!(!peer.probes.iter().any(|p| p == "/next/d"));
        peer.files.insert("/lab/c".into(), b"recreated".to_vec());
    }
    let retry = ctrl
        .delete_paths(key, &result.remaining[..1])
        .await
        .unwrap();
    assert!(retry.remaining.is_empty() && retry.errors.is_empty());
    let peer = dir.lock();
    assert_eq!(peer.files["/lab/c"], b"recreated");
    assert!(!peer.files.contains_key("/lab/b"));
    assert!(!peer.probes.iter().any(|p| p == "/next/d"));
}
