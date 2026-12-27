//! Inspect destinations while holding the same lock used to admit a writer.
use super::*;
use crate::chrome::sftp::transfer_center::{
    find_active_path_conflict, path_conflict_message, TransferDestinationRef,
};

// Dedicated retries and sidebar tabs have private session IDs. Keep the profile
// digest (user, port, protocol and privilege) when comparing their destinations.
pub(super) fn destination_key(session: &str) -> &str {
    let key = retry::durable_endpoint(session);
    match key.rsplit_once("#sidebar=") {
        Some((profile, _)) if original_host_key(profile).is_some() => profile,
        _ => key,
    }
}

fn active_tasks(
    active: &HashMap<String, ActiveTransferHandle>,
    parent_id: Option<&str>,
) -> Vec<PersistedTransferTask> {
    active
        .values()
        .filter(|h| {
            h.running
                && parent_id != Some(h.transfer_id.as_str())
        })
        .map(|h| {
            let mut task = history::record(
                h,
                &TransferProgress {
                    transfer_id: h.transfer_id.clone(),
                    direction: h.direction,
                    state: if h.controller.is_paused() {
                        TransferState::Paused
                    } else {
                        TransferState::Running
                    },
                    source_path: h.source_path.clone(),
                    dest_path: h.dest_path.clone(),
                    bytes_transferred: 0,
                    total_bytes: None,
                    bytes_per_sec: 0,
                    error: None,
                    checkpoint: None,
                },
            );
            // A durable fingerprint describes both endpoints. Compare only the
            // destination session here, independently of the current source.
            task.target_connection_key = Some(destination_key(&h.dest_fs_key).into());
            task
        })
        .collect()
}

impl LiveSftpController {
    /// A queued or paused copy can own its destination before anything exists on disk.
    /// Reserve the physical entry across windows until the file or folder has settled.
    pub(super) async fn reserve_duplicate(
        &self,
        item: &SftpConflictItem,
    ) -> Result<(String, overwrite::DestinationGuard), TransportError> {
        let target = self.session(&item.target_fs_key)?;
        let parent = target.realpath(&item.target_dir).await?;
        let endpoint = self.endpoint_identity(&item.target_fs_key);
        let mut tasks = active_tasks(&self.active_transfers.read(), None);
        if let Some(history) = &self.history {
            tasks.extend(history.live_peer_destinations(&tasks)?);
        }
        let host = transfer_host_id(&item.target_fs_key);
        // As in Electron, fall back to a timestamp after copy 999. Even the
        // fallback must pass LSTAT and the queue checks before it can be used.
        for index in (1..1000).chain(std::iter::once_with(history::now)) {
            let name = netcatty_sftp_core::path::duplicate_transfer_candidate(
                &item.file_name, item.is_directory, index,
            );
            let path = join_transfer_entry(&item.target_dir, &name).map_err(TransportError::Protocol)?;
            let destination = TransferDestinationRef {
                id: &item.transfer_id,
                target_path: &path,
                target_connection_id: &item.target_fs_key,
                target_host_id: host.as_deref(),
                target_connection_key: Some(destination_key(&item.target_fs_key)),
                target_host_label: None,
                is_directory: item.is_directory,
            };
            if find_active_path_conflict(&tasks, &destination).is_some() {
                continue;
            }
            let physical = join_transfer_entry(&parent, &name).map_err(TransportError::Protocol)?;
            let key = format!("overwrite:{endpoint}:{physical}");
            let Some(guard) = overwrite::DestinationGuard::try_acquire(key) else { continue };
            match target.lstat(&path).await {
                Ok(_) => continue,
                Err(TransportError::NotFound(_)) => return Ok((path, guard)),
                Err(error) => return Err(error),
            }
        }
        Err(TransportError::Io("No free destination for the copy.".into()))
    }
}

pub(super) fn check_targets(
    active: &HashMap<String, ActiveTransferHandle>,
    candidate: &ActiveTransferHandle,
) -> Result<(), TransportError> {
    let tasks = active_tasks(active, candidate.details.parent_id.as_deref());
    let targets = candidate
        .details
        .packed_target_paths
        .as_deref()
        .unwrap_or_else(|| std::slice::from_ref(&candidate.dest_path));
    for path in targets {
        let destination = TransferDestinationRef {
            id: &candidate.transfer_id,
            target_path: path,
            target_connection_id: &candidate.dest_fs_key,
            target_host_id: candidate.details.target_host_id.as_deref(),
            target_connection_key: Some(destination_key(&candidate.dest_fs_key)),
            target_host_label: Some(&candidate.target_label),
            is_directory: candidate.details.is_directory,
        };
        if let Some(conflict) = find_active_path_conflict(&tasks, &destination) {
            return Err(TransportError::Io(path_conflict_message(
                &conflict.file_name,
                conflict.status,
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::sftp::global_center::Command;
    use crate::chrome::sftp::transfer_center::{TransferControlKind, TransferTaskStatus};

    fn handle(id: &str, dest: &str) -> ActiveTransferHandle {
        ActiveTransferHandle {
            selection: SelectionControl::current(),
            transfer_id: id.into(),
            direction: TransferDirection::Download,
            source_fs_key: "mock".into(),
            dest_fs_key: LOCAL_FS_KEY.into(),
            source_path: "/in".into(),
            dest_path: dest.into(),
            source_label: "mock".into(),
            target_label: LOCAL_FS_KEY.into(),
            endpoint_fingerprint: "mock-endpoint".into(),
            controller: TransferController::new(),
            publication_state: None,
            running: true,
            details: TransferDetails {
                start_time: history::now(),
                ..Default::default()
            },
            last_checkpoint: None,
        }
    }

    fn packed() -> ActiveTransferHandle {
        let mut h = handle("packed", "/out");
        h.details.control_kind = Some(TransferControlKind::PackedDownload);
        h.details.is_directory = true;
        h.details.packed_target_paths = Some(vec!["/out/data".into(), "/out/note.txt".into()]);
        h
    }

    #[test]
    fn sidebar_and_retry_reserve_one_profile_but_allow_the_folders_own_children() {
        let profile = format!("host:live#sftp={}", "a".repeat(64));
        let mut folder = handle("folder", "/out/data");
        folder.dest_fs_key = format!("{profile}#sidebar=one#drop=two");
        folder.details.is_directory = true;
        folder.controller.pause();
        let mut child = handle("child", "/out/data/part");
        child.dest_fs_key = format!("dedicated-resume:retry:{profile}");
        let active = HashMap::from([("folder".into(), folder.clone())]);
        let error = check_targets(&active, &child).unwrap_err().to_string();
        assert!(error.contains(r#"Another transfer for "data" is paused. Resume or cancel it first."#));
        let files = HashMap::from([("child".into(), child.clone())]);
        assert!(check_targets(&files, &folder).unwrap_err().to_string().contains("already in progress"));
        child.details.parent_id = Some("folder".into());
        check_targets(&active, &child).unwrap();
        child.details.parent_id = None;
        child.dest_fs_key = format!("host:live#sftp={}", "b".repeat(64));
        check_targets(&active, &child).unwrap();
        child.dest_fs_key = profile;
        child.dest_path = "/out/database".into();
        check_targets(&active, &child).unwrap();
    }

    #[tokio::test]
    async fn recursive_and_compressed_uploads_reject_a_paused_child_before_starting() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("bundle");
        let parent = temp.path().join("out");
        let target = parent.join("bundle");
        let ctrl = LiveSftpController::with_local_home(temp.path().into());
        ctrl.register_session("target", "mock", Arc::new(LocalFsSession::new(Some(temp.path().into()))));
        let mut existing = handle("existing", target.join("part").to_str().unwrap());
        existing.dest_fs_key = "target".into();
        existing.controller.pause();
        ctrl.active_transfers.write().insert("existing".into(), existing);
        let recursive = ctrl.copy_directory_recursive(
            LOCAL_FS_KEY, "target", source.to_str().unwrap(), target.to_str().unwrap(), true,
        ).await;
        let compressed = ctrl.upload_folder_compressed("target", &source, parent.to_str().unwrap(), None).await;
        for error in [recursive.unwrap_err(), compressed.unwrap_err()] {
            assert!(error.to_string().contains(r#"Another transfer for "part" is paused."#), "{error}");
        }
        assert_eq!(ctrl.active_transfers.read().len(), 1);
        assert!(!parent.exists());
    }

    #[test]
    fn windows_destination_case_and_empty_endpoint_fields_follow_electron() {
        use crate::chrome::sftp::transfer_center::same_transfer_destination_endpoint;
        assert!(same_transfer_destination_endpoint(
            "pane", Some(""), Some(""), Some("Local"), "local", None, None, None,
        ));
        assert!(!same_transfer_destination_endpoint(
            "a", Some("first"), Some(""), None, "b", Some("second"), Some(""), None,
        ));
        let file = handle("one", r"C:\ÜBER\Ä.TXT");
        let active = HashMap::from([("one".into(), file)]);
        assert!(check_targets(&active, &handle("two", "c:/über/ä.txt")).is_err());
        let file = handle("one", "/ÜBER/Ä.TXT");
        let active = HashMap::from([("one".into(), file)]);
        check_targets(&active, &handle("two", "/über/ä.txt")).unwrap();
    }

    #[test]
    fn packed_download_reserves_only_the_selected_roots_in_both_directions() {
        let active = HashMap::from([("packed".into(), packed())]);
        for (path, conflict) in [
            ("/out/data/item", true),
            ("/out/note.txt", true),
            ("/out/database", false),
            ("/out/other", false),
        ] {
            let file = handle("file", path);
            assert_eq!(check_targets(&active, &file).is_err(), conflict);
            let first = HashMap::from([("file".into(), file)]);
            assert_eq!(check_targets(&first, &packed()).is_err(), conflict);
        }
    }

    #[test]
    fn packed_stream_is_cancel_only_and_cold_history_cannot_resume_it_as_a_directory() {
        let root = tempfile::tempdir().unwrap();
        let history = history::TransferHistory::new(root.path());
        let h = packed();
        let mut progress = TransferProgress {
            transfer_id: h.transfer_id.clone(),
            direction: h.direction,
            state: TransferState::Running,
            source_path: h.source_path.clone(),
            dest_path: h.dest_path.clone(),
            bytes_transferred: 100,
            total_bytes: None,
            bytes_per_sec: 42,
            error: None,
            checkpoint: None,
        };
        let record = history::record(&h, &progress);
        let mut state = SftpWorkspaceState::unmounted(false);
        LiveSftpController::apply_transfer_progress_to_workspace(
            &mut state,
            &progress,
            "mock",
            "local",
            h.details.clone(),
        );
        assert_eq!(state.transfers.len(), 1);
        assert!(state.transfer_center.get_task("packed").is_some());
        let mut fallback = h.details.clone();
        fallback.dismiss_packed = true;
        progress.state = TransferState::Cancelled;
        LiveSftpController::apply_transfer_progress_to_workspace(
            &mut state, &progress, "mock", "local", fallback,
        );
        assert!(state.transfers.is_empty());
        assert!(state.transfer_center.get_task("packed").is_none());
        assert_eq!(
            record.control_kind,
            Some(TransferControlKind::PackedDownload)
        );
        assert_eq!(record.resumable, Some(false));
        assert_eq!(record.retryable, Some(false));
        assert_eq!(record.status, TransferTaskStatus::Transferring);
        let live = history::item_from_task(record.clone());
        assert!(Command::Pause.action(&live, false).is_none());
        assert!(Command::Cancel.action(&live, false).is_some());
        history.save(record, None).unwrap();
        let mut reopened = history::TransferHistory::new(root.path())
            .items()
            .unwrap()
            .remove(0);
        assert_eq!(reopened.status, SftpTransferStatus::Cancelled);
        assert_eq!(
            reopened.details.packed_target_paths,
            h.details.packed_target_paths
        );
        reopened.status = SftpTransferStatus::Failed;
        reopened.details.checkpoint_bytes = Some(100);
        assert!(Command::Retry.action(&reopened, false).is_none());
        assert!(Command::Resume.action(&reopened, false).is_none());
        assert!(!reopened.can_retry());
    }
}

#[cfg(test)]
pub(super) async fn check_queued_packed(ctrl: &LiveSftpController, remote: &Path, local: &Path) {
    let original = ctrl.transfer_concurrency();
    ctrl.set_transfer_concurrency(1);
    let slot = ctrl
        .concurrency_gate
        .enqueue("hold-test-slot")
        .acquire(&CancellationToken::new())
        .await
        .unwrap();
    let id = "queued-packed-download";
    let names = ["myapp".to_owned()];
    let stream = ctrl.download_packed_selection(
        "host:r1",
        remote.to_str().unwrap(),
        &names,
        local,
        Some(id),
    );
    let cancel = async {
        loop {
            if ctrl
                .history
                .as_ref()
                .unwrap()
                .items()
                .unwrap()
                .iter()
                .any(|item| item.id == id)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!ctrl.pause_transfer(id));
        assert!(!ctrl.resume_transfer(id));
        assert!(!local.join("myapp").exists());
        assert!(ctrl.cancel_transfer(id));
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(stream, cancel)
    })
    .await
    .unwrap();
    drop(slot);
    ctrl.set_transfer_concurrency(original);
    assert_eq!(result.unwrap(), PackedDownloadOutcome::Cancelled);
    assert!(!local.join("myapp").exists());
    let saved = ctrl
        .history
        .as_ref()
        .unwrap()
        .finished(id)
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.status,
        crate::chrome::sftp::transfer_center::TransferTaskStatus::Cancelled
    );
    assert_eq!(
        saved.packed_target_paths.unwrap(),
        [local.join("myapp").to_string_lossy()]
    );
    assert_eq!(saved.resumable, Some(false));
    assert_eq!(saved.retryable, Some(false));
}
