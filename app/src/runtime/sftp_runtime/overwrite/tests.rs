use super::*;
use netcatty_transport::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tokio::sync::Notify;

#[cfg(unix)]
mod external;
mod recovery;
mod destination;
mod local_destination;

#[derive(Default)]
struct CheckedFilesystem {
    real: LocalFsSession,
    final_path: String,
    reads: AtomicUsize,
    hold_source: AtomicBool,
    verify_reads: AtomicUsize,
    deny_verify: AtomicBool,
    truncate_verify: AtomicBool,
    hold_verify: AtomicBool,
    verify_started: Notify,
    verify_closed: AtomicBool,
    arrived: Notify,
    continue_copy: Notify,
    cleanup_failures: AtomicUsize,
    deny_cleanup: AtomicBool,
    deny_promotion: AtomicBool,
    deny_candidate_stat: AtomicBool,
    collide_directory_stage: AtomicBool,
    pause_cleanup: AtomicBool,
    cleanup_arrived: Notify,
    continue_cleanup: Notify,
    disconnected_cleanup: AtomicBool,
    concurrent_writer: AtomicBool,
    swap_before_backup: AtomicBool,
    deny_restore: AtomicBool,
    truncate_incoming: AtomicBool,
    pause_after_create: AtomicBool,
    pause_after_write: AtomicBool,
    stage_created: Notify,
    release_stage: Notify,
    writes: AtomicUsize,
    owner_attempted: AtomicBool,
    scp_stat: AtomicBool,
}

#[async_trait::async_trait]
impl SftpSession for CheckedFilesystem {
    async fn home_dir(&self) -> Result<String, TransportError> {
        self.real.home_dir().await
    }
    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        self.real.realpath(path).await
    }
    async fn list(&self, path: &str) -> Result<Vec<TransportSftpEntry>, TransportError> {
        self.real.list(path).await
    }
    async fn stat(&self, path: &str) -> Result<TransportSftpEntry, TransportError> {
        if self.scp_stat.load(SeqCst) {
            return self.real.lstat(path).await;
        }
        self.real.stat(path).await
    }
    async fn lstat(&self, path: &str) -> Result<TransportSftpEntry, TransportError> {
        if self.deny_candidate_stat.load(SeqCst) && path.ends_with(" (copy)") {
            return Err(TransportError::PermissionDenied("candidate stat denied".into()));
        }
        if path == self.final_path && self.reads.fetch_add(1, SeqCst) == 1 {
            self.arrived.notify_one();
            self.continue_copy.notified().await;
        }
        self.real.lstat(path).await
    }
    async fn read_stream(
        &self,
        p: &str,
        o: u64,
        tx: async_channel::Sender<Bytes>,
        c: CancellationToken,
    ) -> Result<u64, TransportError> {
        if self.hold_source.swap(false, SeqCst) {
            self.arrived.notify_one();
            self.continue_copy.notified().await;
        }
        if p == self.final_path {
            self.verify_reads.fetch_add(1, SeqCst);
            if self.hold_verify.load(SeqCst) {
                self.verify_started.notify_one();
                c.cancelled().await;
                self.verify_closed.store(true, SeqCst);
                return Err(TransportError::Cancelled);
            }
            if self.deny_verify.load(SeqCst) {
                return Err(TransportError::PermissionDenied("write-only".into()));
            }
            if self.truncate_verify.load(SeqCst) {
                return Ok(0);
            }
        }
        self.real.read_stream(p, o, tx, c).await
    }
    async fn write_stream(
        &self,
        p: &str,
        o: u64,
        rx: async_channel::Receiver<Bytes>,
        c: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.writes.fetch_add(1, SeqCst);
        let sent = self.real.write_stream(p, o, rx, c).await?;
        if self.pause_after_write.swap(false, SeqCst) {
            self.stage_created.notify_one();
            self.release_stage.notified().await;
        }
        if self.truncate_incoming.load(SeqCst) {
            std::fs::write(p, b"")?;
        }
        Ok(sent)
    }
    async fn create_empty_file(&self, p: &str, overwrite: bool) -> Result<(), TransportError> {
        self.real.create_empty_file(p, overwrite).await?;
        if self.pause_after_create.swap(false, SeqCst) {
            self.stage_created.notify_one();
            self.release_stage.notified().await;
        }
        Ok(())
    }
    async fn mkdir(&self, p: &str) -> Result<(), TransportError> {
        if p.contains(".netcatty-incoming-") && self.collide_directory_stage.swap(false, SeqCst) {
            // A concurrent creator won the race after the stage name was checked.
            std::fs::create_dir(p)?;
            std::fs::write(Path::new(p).join("other"), b"other directory")?;
            return Err(TransportError::Io("Directory already exists".into()));
        }
        self.real.mkdir(p).await
    }
    async fn delete(&self, p: &str, rec: bool) -> Result<(), TransportError> {
        if p.contains(".netcatty-backup-") && self.pause_cleanup.swap(false, SeqCst) {
            self.cleanup_arrived.notify_one();
            self.continue_cleanup.notified().await;
        }
        if p.contains(".netcatty-backup-") && self.disconnected_cleanup.load(SeqCst) {
            return Err(TransportError::Connect("connection lost".into()));
        }
        if p.contains(".netcatty-backup-") && self.deny_cleanup.load(SeqCst) {
            self.cleanup_failures.fetch_add(1, SeqCst);
            return Err(TransportError::PermissionDenied("backup in use".into()));
        }
        self.real.delete(p, rec).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> {
        if to == self.final_path
            && ((from.contains(".netcatty-incoming-") && self.deny_promotion.load(SeqCst))
                || (from.contains(".netcatty-backup-") && self.deny_restore.load(SeqCst)))
        {
            return Err(TransportError::PermissionDenied("rename denied".into()));
        }
        if from == self.final_path && self.swap_before_backup.swap(false, SeqCst) {
            let path = Path::new(from).with_file_name("replacement");
            let file = std::fs::File::create_new(&path)?;
            use std::io::Write;
            (&file).write_all(b"new-state")?;
            file.set_modified(std::fs::metadata(from)?.modified()?)?;
            drop(file);
            std::fs::rename(path, from)?;
        }
        if to == self.final_path && self.concurrent_writer.swap(false, SeqCst) {
            use std::io::Write;
            std::fs::File::create_new(to)?.write_all(b"another writer")?;
        }
        self.real.rename_no_replace(from, to).await
    }
    async fn restore_owner(&self, _: &str, _: &TransportSftpEntry) -> Result<(), TransportError> {
        self.owner_attempted.store(true, SeqCst);
        Err(TransportError::Io("not privileged".into()))
    }
    async fn chmod(&self, p: &str, m: u32) -> Result<(), TransportError> {
        self.real.chmod(p, m).await
    }
    async fn create_archive_checked(
        &self,
        o: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        self.real.create_archive_checked(o).await
    }
    async fn extract_archive(&self, a: &str, d: &str) -> Result<(), TransportError> {
        self.real.extract_archive(a, d).await
    }
    async fn close(&self) -> Result<(), TransportError> {
        self.real.close().await
    }
}

struct Case {
    temp: tempfile::TempDir,
    rt: Arc<LiveSftpController>,
    fs: Arc<CheckedFilesystem>,
    item: SftpConflictItem,
    updates: async_channel::Receiver<LiveTransferUpdate>,
}
impl Case {
    fn new(dir: bool) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source").join("item");
        let dest = temp.path().join("destination").join("item");
        for path in [&source, &dest] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        }
        if dir {
            std::fs::create_dir_all(source.join("sub")).unwrap();
            std::fs::create_dir(&dest).unwrap();
            std::fs::write(source.join("one"), b"1234").unwrap();
            std::fs::write(source.join("sub/two"), b"56789").unwrap();
            std::fs::write(dest.join("previous"), b"unchanged").unwrap();
        } else {
            std::fs::write(&source, b"new binary bytes\0!").unwrap();
            std::fs::write(&dest, b"unchanged").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o640)).unwrap();
            }
        }
        let dest = dest.to_str().unwrap().to_string();
        let fs = Arc::new(CheckedFilesystem {
            final_path: dest.clone(),
            ..Default::default()
        });
        let rt = Arc::new(
            LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new()))
                .with_transfer_history(Some(temp.path())),
        );
        rt.sessions.write().insert("target".into(), fs.clone());
        let updates = rt.progress_events();
        let item = SftpConflictItem {
            transfer_id: "replacement".into(),
            source_fs_key: LOCAL_FS_KEY.into(),
            target_fs_key: "target".into(),
            target_side: SftpPaneSide::Right,
            target_dir: temp.path().join("destination").to_str().unwrap().into(),
            file_name: "item".into(),
            source_path: source.to_str().unwrap().into(),
            target_path: dest,
            is_directory: dir,
            existing_type: Some(if dir {
                SftpConflictExistingType::Directory
            } else {
                SftpConflictExistingType::File
            }),
            apply_to_all_count: None,
            existing_size: 9,
            new_size: 0,
            existing_modified: String::new(),
            new_modified: String::new(),
        };
        Self {
            temp,
            rt,
            fs,
            item,
            updates,
        }
    }
    fn run(&self) -> tokio::task::JoinHandle<Result<Option<String>, TransportError>> {
        let rt = self.rt.clone();
        let item = self.item.clone();
        tokio::spawn(async move {
            rt.resolve_conflict_item(
                &item,
                SftpConflictResolution::Overwrite,
                "Source label",
                "Destination label",
            )
            .await
        })
    }
    fn original_path(&self) -> PathBuf {
        let p = Path::new(&self.item.target_path);
        if self.item.is_directory {
            p.join("previous")
        } else {
            p.into()
        }
    }
    fn tasks(&self) -> Vec<PersistedTransferTask> {
        let raw =
            std::fs::read_to_string(self.temp.path().join("sftp-transfer-center.json")).unwrap();
        deserialize_sftp_transfer_center(Some(&raw), false, None).tasks
    }
    async fn at_publication(&self) {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.fs.arrived.notified(),
        )
        .await
        .expect("copy did not reach publication");
        assert_eq!(std::fs::read(self.original_path()).unwrap(), b"unchanged");
        let tasks = self.tasks();
        assert_eq!(tasks.len(), if self.item.is_directory { 3 } else { 1 });
        assert!(tasks
            .iter()
            .all(|t| t.end_time.is_none() && t.resumable == Some(false)));
        let mut publishing = 0;
        while let Ok(u) = self.updates.try_recv() {
            assert_ne!(u.progress.state, TransferState::Completed);
            assert!(u.progress.dest_path.starts_with(&self.item.target_path));
            assert_eq!(
                (u.source_label.as_str(), u.target_label.as_str()),
                ("Source label", "Destination label")
            );
            assert!(u.progress.checkpoint.is_none());
            if u.details.phase.as_deref() == Some("publishing") {
                publishing += 1;
            }
        }
        assert_eq!(publishing, tasks.len());
    }
    fn assert_finished(&self, status: TransferState) -> Vec<LiveTransferUpdate> {
        let mut finished = Vec::new();
        while let Ok(u) = self.updates.try_recv() {
            if matches!(
                u.progress.state,
                TransferState::Completed | TransferState::Failed | TransferState::Cancelled
            ) {
                assert_eq!(u.progress.state, status);
                finished.push(u);
            }
        }
        assert_eq!(finished.len(), if self.item.is_directory { 3 } else { 1 });
        assert_eq!(
            finished.last().unwrap().progress.transfer_id,
            self.item.transfer_id
        );
        assert!(self.tasks().iter().all(|t| t.end_time.is_some()));
        finished
    }
}
#[tokio::test]
async fn regular_file_and_folder_publish_only_after_the_final_rename() {
    for dir in [false, true] {
        let case = Case::new(dir);
        let running = case.run();
        case.at_publication().await;
        assert!(case
            .run()
            .await
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("Another transfer"));
        case.fs.continue_copy.notify_one();
        assert_eq!(
            running.await.unwrap().unwrap().as_ref(),
            Some(&case.item.target_path)
        );
        let updates = case.assert_finished(TransferState::Completed);
        let path = Path::new(&case.item.target_path);
        if dir {
            assert_eq!(std::fs::read(path.join("one")).unwrap(), b"1234");
            assert_eq!(std::fs::read(path.join("sub/two")).unwrap(), b"56789");
            assert!(!case.original_path().exists());
            assert_eq!(
                updates[..2]
                    .iter()
                    .map(|u| u.progress.bytes_transferred)
                    .sum::<u64>(),
                9
            );
        } else {
            assert_eq!(std::fs::read(path).unwrap(), b"new binary bytes\0!");
            assert!(case.fs.owner_attempted.load(SeqCst));
            assert_eq!(updates[0].progress.bytes_transferred, 18);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o640);
            }
        }
    }
}
#[tokio::test]
async fn directory_stage_failed_creation_does_not_remove_another_writers_directory() {
    let case = Case::new(true);
    case.fs.collide_directory_stage.store(true, SeqCst);
    let result = tokio::time::timeout(std::time::Duration::from_secs(5), case.run()).await.unwrap().unwrap();
    assert!(matches!(result, Err(TransportError::Io(_))));
    assert_eq!(std::fs::read(case.original_path()).unwrap(), b"unchanged");
    let other = std::fs::read_dir(&case.item.target_dir).unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join("other").exists())
        .expect("the competing directory must survive failed creation");
    assert_eq!(std::fs::read(other.join("other")).unwrap(), b"other directory");
}

#[cfg(unix)]
#[tokio::test]
async fn directory_stage_local_replacement_is_not_a_cleanup_target() {
    let case = Case::new(true);
    let path = case.item.target_path.as_str();
    let stage = DirectoryStage {
        target: case.fs.clone(),
        local: true,
        created: Default::default(),
    };
    assert!(stage.verify(path).await.is_err());
    stage.created.set(stage.identity(path).await.unwrap()).unwrap();
    std::fs::write(Path::new(path).join("uploaded"), b"new child").unwrap();
    stage.verify(path).await.unwrap();
    std::fs::rename(path, case.temp.path().join("moved")).unwrap();
    std::fs::create_dir(path).unwrap();
    assert!(stage.verify(path).await.is_err());
}

#[tokio::test]
async fn cancelled_publication_keeps_current_bytes_and_no_resumable_partial() {
    for dir in [false, true] {
        let case = Case::new(dir);
        let run = case.run();
        case.at_publication().await;
        assert!(case.rt.cancel_transfer(&case.item.transfer_id));
        case.fs.continue_copy.notify_one();
        assert!(matches!(run.await.unwrap(), Err(TransportError::Cancelled)));
        assert_eq!(std::fs::read(case.original_path()).unwrap(), b"unchanged");
        assert_eq!(std::fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
        case.assert_finished(TransferState::Cancelled);
        assert!(case.tasks().iter().all(|t| t.retryable == Some(false)));
    }
}
#[tokio::test]
async fn cleanup_failure_preserves_directories_and_reconciles_remote_files() {
    for dir in [true, false] {
        let case = Case::new(dir);
        case.fs.deny_cleanup.store(true, SeqCst);
        let run = case.run();
        case.at_publication().await;
        case.fs.continue_copy.notify_one();
        run.await.unwrap().unwrap();
        let done = case.assert_finished(TransferState::Completed);
        let backup = recovery::sibling(&case, ".netcatty-backup-");
        let warning = done.last().unwrap().details.warning.as_ref().unwrap();
        assert!(
            warning.contains(&case.item.target_path) && warning.contains(backup.to_str().unwrap())
        );
        assert_eq!(case.fs.cleanup_failures.load(SeqCst), 3);
        assert_eq!(
            std::fs::read(if dir {
                backup.join("previous")
            } else {
                backup.clone()
            })
            .unwrap(),
            b"unchanged"
        );
        let last = done.last().unwrap();
        let mut ws = SftpWorkspaceState::default();
        let mut clean = last.details.clone();
        clean.warning = None;
        for details in [last.details.clone(), clean.clone()] {
            LiveSftpController::apply_transfer_progress_to_workspace(
                &mut ws,
                &last.progress,
                "Source label",
                "Destination label",
                details,
            );
        }
        assert_eq!(ws.transfers[0].details.warning.as_ref(), Some(warning));
        let mut h = case.rt.active_transfers.read()[&case.item.transfer_id].clone();
        h.details = clean;
        case.rt.record_transfer(&h, &last.progress).await;
        assert_eq!(
            case.tasks()
                .iter()
                .find(|t| t.id == case.item.transfer_id)
                .unwrap()
                .warning
                .as_ref(),
            Some(warning)
        );
        if !dir {
            let writes = case.fs.writes.load(SeqCst);
            case.run().await.unwrap().unwrap_err();
            assert_eq!(case.fs.writes.load(SeqCst), writes);
            assert_eq!(recovery::sibling(&case, ".netcatty-backup-"), backup);
        }
        case.fs.deny_cleanup.store(false, SeqCst);
        case.run().await.unwrap().unwrap();
        if dir {
            assert_eq!(std::fs::read(backup.join("previous")).unwrap(), b"unchanged");
        } else {
            assert!(!backup.exists());
        }
    }
}
#[tokio::test]
async fn failed_promotion_restores_original_and_keeps_prepared_bytes_when_restore_fails() {
    for deny_restore in [false, true] {
        let case = Case::new(false);
        case.fs.deny_promotion.store(true, SeqCst);
        case.fs.deny_restore.store(deny_restore, SeqCst);
        let run = case.run();
        case.at_publication().await;
        case.fs.continue_copy.notify_one();
        let error = run.await.unwrap().unwrap_err().to_string();
        case.assert_finished(TransferState::Failed);
        if deny_restore {
            recovery::assert_recovery(&case, &error);
            assert!(!case.original_path().exists());
        } else {
            assert_eq!(std::fs::read(case.original_path()).unwrap(), b"unchanged");
            assert_eq!(std::fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
        }
        case.fs.deny_promotion.store(false, SeqCst);
        case.fs.deny_restore.store(false, SeqCst);
        case.run().await.unwrap().unwrap();
        if deny_restore {
            let prepared = recovery::sibling(&case, ".netcatty-incoming-");
            assert_eq!(std::fs::read(prepared).unwrap(), b"new binary bytes\0!");
            assert!(!Path::new(&case.item.target_dir).join(backup_name(&case.item.target_path)).exists());
        }
        assert_eq!(
            std::fs::read(case.original_path()).unwrap(),
            b"new binary bytes\0!"
        );
    }
}

#[tokio::test]
async fn late_cancel_cannot_turn_published_bytes_into_cancelled_history() {
    let case = Case::new(false);
    case.fs.pause_cleanup.store(true, SeqCst);
    let run = case.run();
    case.at_publication().await;
    case.fs.continue_copy.notify_one();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        case.fs.cleanup_arrived.notified(),
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(case.original_path()).unwrap(),
        b"new binary bytes\0!"
    );
    assert!(!case.rt.cancel_transfer(&case.item.transfer_id));
    case.fs.continue_cleanup.notify_one();
    run.await.unwrap().unwrap();
    case.assert_finished(TransferState::Completed);
}
#[tokio::test]
async fn occupied_at_commit_rejects_rename_and_move_without_losing_either_file() {
    for moving in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("src");
        let dst = root.path().join("dst");
        std::fs::create_dir(&src).unwrap();
        std::fs::create_dir(&dst).unwrap();
        let from = src.join("item");
        let to = if moving { dst.join("item") } else { src.join("renamed") };
        std::fs::write(&from, b"source\0bytes").unwrap();
        let fs = Arc::new(CheckedFilesystem {
            final_path: to.to_str().unwrap().into(),
            concurrent_writer: AtomicBool::new(true),
            ..Default::default()
        });
        let ctrl = LiveSftpController::with_local_home(root.path().into());
        ctrl.register_session("fixture", "fixture", fs.clone());
        // The trait preflight sees no target. The competing create runs in rename,
        // immediately before the local filesystem's exclusive publication.
        let attempt = || async {
            if moving {
                ctrl.move_or_copy_entries("fixture", src.to_str().unwrap(), &["item".into()],
                    dst.to_str().unwrap(), false).await.map(|_| ())
            } else {
                fs.rename_no_replace(from.to_str().unwrap(), to.to_str().unwrap()).await
            }
        };
        attempt().await.unwrap_err();
        assert!(!fs.concurrent_writer.load(SeqCst));
        assert_eq!(std::fs::read(&from).unwrap(), b"source\0bytes");
        assert_eq!(std::fs::read(&to).unwrap(), b"another writer");
        std::fs::remove_file(&to).unwrap();
        // The fixture normally parks the second destination lookup for overwrite tests.
        fs.continue_copy.notify_one();
        attempt().await.unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"source\0bytes");
    }
}

#[tokio::test]
async fn another_writer_at_the_final_name_and_lost_connection_have_distinct_recovery_results() {
    let collision = Case::new(false);
    collision.fs.concurrent_writer.store(true, SeqCst);
    let run = collision.run();
    collision.at_publication().await;
    collision.fs.continue_copy.notify_one();
    let failure = run.await.unwrap().unwrap_err().to_string();
    collision.assert_finished(TransferState::Failed);
    recovery::assert_recovery(&collision, &failure);
    assert_eq!(
        std::fs::read(collision.original_path()).unwrap(),
        b"another writer"
    );

    let disconnected = Case::new(false);
    disconnected.fs.disconnected_cleanup.store(true, SeqCst);
    let run = disconnected.run();
    disconnected.at_publication().await;
    disconnected.fs.continue_copy.notify_one();
    let failure = run.await.unwrap().unwrap_err().to_string();
    assert!(failure.contains("was published") && failure.contains(&disconnected.item.target_path));
    assert_eq!(
        std::fs::read(disconnected.original_path()).unwrap(),
        b"new binary bytes\0!"
    );
    disconnected.assert_finished(TransferState::Failed);
}

#[tokio::test]
async fn incomplete_staged_bytes_never_replace_the_original() {
    for dir in [false, true] {
        let case = Case::new(dir);
        case.fs.truncate_incoming.store(true, SeqCst);
        let failure = case.run().await.unwrap().unwrap_err().to_string();
        assert!(failure.contains("expected") && failure.contains(&case.item.target_path));
        assert_eq!(std::fs::read(case.original_path()).unwrap(), b"unchanged");
        let mut failed = 0;
        while let Ok(u) = case.updates.try_recv() {
            assert_ne!(u.progress.state, TransferState::Completed);
            if u.progress.state == TransferState::Failed {
                failed += 1;
            }
        }
        assert!(failed > 0);
        assert_eq!(std::fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
    }
}

/// The established loopback OpenSSH test service is shared. Only remove the unique directory created here.
#[tokio::test]
#[ignore = "requires the local Netcatty SSH/SFTP test lab"]
async fn real_sftp_replacement_publishes_files_and_nested_directory_with_final_paths() {
    use netcatty_transport::types::{HostKeyPolicy, SshAuthMethod, SshKeyMaterial};
    let temp = tempfile::tempdir().unwrap();
    let rt = LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new()))
        .with_transfer_history(Some(temp.path()));
    let config = SshConnectConfig {
        session_id: "publish-test".into(),
        hostname: "127.0.0.1".into(),
        port: std::env::var("NETCATTY_SSH_TEST_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(22222),
        username: "testuser".into(),
        auth_method: SshAuthMethod::Key,
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "Isolated service".into(),
            private_key_path: Some(
                std::env::var_os("NETCATTY_SSH_TEST_KEY").map(PathBuf::from)
                    .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../evidence/test-lab/id_ed25519")),
            ),
            private_key_pem: None,
            certificate_openssh: None,
            passphrase: None,
        }],
        ..Default::default()
    };
    let key = "host:publish-lab";
    let home = rt
        .connect_ssh_host(SftpPaneSide::Right, key, &config, SftpEncoding::Utf8)
        .await
        .unwrap();
    let remote = rt.session(key).unwrap();
    let root = join_posix_path(
        &home,
        &format!("netcatty-publish-test-{}", uuid::Uuid::new_v4()),
    );
    remote.mkdir(&root).await.unwrap();
    let outcome = async {
        let updates = rt.progress_events();
        for dir in [false, true] {
            let name = if dir { "folder" } else { "file" };
            let source = temp.path().join(name);
            let dest = join_posix_path(&root, name);
            let (local_file, remote_file) = if dir {
                std::fs::create_dir_all(source.join("nested"))?;
                remote.mkdir(&dest).await?;
                rt.write_text_file(key, &join_posix_path(&dest, "previous"), "old")
                    .await?;
                (
                    source.join("nested/new"),
                    join_posix_path(&dest, "nested/new"),
                )
            } else {
                rt.write_text_file(key, &dest, "old").await?;
                (source.clone(), dest.clone())
            };
            let data = "utf8 水\0 new bytes".repeat(8913);
            std::fs::write(local_file, &data)?;
            let item = SftpConflictItem {
                transfer_id: name.into(),
                source_fs_key: LOCAL_FS_KEY.into(),
                target_fs_key: key.into(),
                target_side: SftpPaneSide::Right,
                target_dir: root.clone(),
                file_name: name.into(),
                source_path: source.to_str().unwrap().into(),
                target_path: dest.clone(),
                is_directory: dir,
                existing_type: Some(if dir {
                    SftpConflictExistingType::Directory
                } else {
                    SftpConflictExistingType::File
                }),
                apply_to_all_count: None,
                existing_size: 0,
                new_size: 0,
                existing_modified: String::new(),
                new_modified: String::new(),
            };
            rt.resolve_conflict_item(
                &item,
                SftpConflictResolution::Overwrite,
                "Local files",
                "OpenSSH",
            )
            .await?;
            assert_eq!(
                rt.read_text_file(key, &remote_file, data.len() + 1).await?,
                data
            );
            if dir {
                assert!(matches!(
                    remote.lstat(&join_posix_path(&dest, "previous")).await,
                    Err(TransportError::NotFound(_))
                ));
            }
            let mut completed = Vec::new();
            while let Ok(u) = updates.try_recv() {
                assert!(u.progress.dest_path.starts_with(&dest));
                if u.progress.state == TransferState::Completed {
                    completed.push(u);
                }
            }
            assert_eq!(completed.len(), if dir { 2 } else { 1 });
            assert_eq!(completed[0].progress.bytes_transferred, data.len() as u64);
            assert_eq!(completed.last().unwrap().progress.transfer_id, name);
        }
        // A regular directory upload differs from the atomic replacement above.
        // Disable the single-archive path so each file has its own queue entry.
        crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(temp.path().into())
            .unwrap()
            .update_settings(|settings| settings.sftp_use_compressed_upload = false)
            .unwrap();
        rt.set_transfer_concurrency(1);
        let slot = rt.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
        let local = temp.path().join("subset");
        std::fs::create_dir(&local)?;
        for name in ["first", "second", "third"] {
            std::fs::write(local.join(name), name)?;
        }
        let target = join_posix_path(&root, "subset");
        let selection = SelectionControl {
            upload_results: None,
            member: CancellationToken::new(),
            batch: CancellationToken::new(),
        };
        let copy = SELECTION_CONTROL.scope(selection, rt.run_folder_copy(
            LOCAL_FS_KEY, key, local.to_str().unwrap(), &target, false, None,
        ));
        let cancel = async {
            loop {
                let update = updates.recv().await.unwrap();
                if update.details.parent_id.is_some() && update.progress.state == TransferState::Queued {
                    assert!(rt.cancel_transfer(&update.progress.transfer_id));
                    drop(slot);
                    break update.progress.dest_path;
                }
            }
        };
        let (result, skipped) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            tokio::pin!(copy);
            tokio::select! {
                early = &mut copy => panic!("upload ended without a queued child: {early:?}"),
                skipped = cancel => (copy.await, skipped),
            }
        }).await.expect("regular directory upload did not finish after child cancellation");
        let result = result?;
        assert_eq!(result.state, TransferState::Completed);
        assert_eq!(result.total_bytes, Some(2));
        let survivors = remote.list(&target).await?;
        assert_eq!(survivors.len(), 2);
        assert!(matches!(remote.lstat(&skipped).await, Err(TransportError::NotFound(_))));
        for item in survivors {
            let path = join_posix_path(&target, &item.name);
            assert_eq!(rt.read_text_file(key, &path, 64).await?, item.name);
        }
        // A cancelled drop root must release its scan without stopping the
        // next directory in the same serial selection.
        let paths = ["docs", "images"].map(|name| {
            let path = temp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            path.to_str().unwrap().to_owned()
        });
        for i in 0..400 {
            std::fs::write(Path::new(&paths[0]).join(i.to_string()), b"skip")?;
        }
        std::fs::write(Path::new(&paths[1]).join("c"), b"survivor")?;
        let mut batch = rt.prepare_batch_conflicts(LOCAL_FS_KEY, key, &root, &paths, false).await;
        batch.upload_results = Some(Default::default());
        let gate = rt.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
        let drop_roots = async {
            for (index, path) in paths.iter().enumerate() {
                let copied = rt.copy_or_move_to_directory(
                    LOCAL_FS_KEY, key, path, &root, false, SftpPaneSide::Right, &mut batch,
                ).await?;
                assert_eq!(copied, index == 1);
            }
            Ok::<(), TransportError>(())
        };
        let cancel_root = async {
            loop {
                let update = updates.recv().await.unwrap();
                if let Some(parent) = update.details.parent_id {
                    if update.progress.state == TransferState::Queued
                        && Path::new(&update.progress.source_path).starts_with(&paths[0])
                    {
                        assert!(rt.cancel_transfer(&parent));
                        drop(gate);
                        break;
                    }
                }
            }
        };
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            tokio::join!(drop_roots, cancel_root)
        }).await.expect("dropping two roots stalled after cancelling one");
        result?;
        assert!(remote.list(&join_posix_path(&root, "docs")).await?.is_empty());
        assert_eq!(rt.read_text_file(key, &join_posix_path(&root, "images/c"), 64).await?, "survivor");
        // Relay between independently opened SFTP sessions. The saved
        // snapshot ends in the middle of a packet, before the newer tail.
        let peer = "host:relay-lab";
        let mut peer_config = config.clone();
        peer_config.session_id = "relay-test".into();
        rt.connect_ssh_host(SftpPaneSide::Left, peer, &peer_config, SftpEncoding::Utf8).await?;
        assert!(!Arc::ptr_eq(&remote, &rt.session(peer)?));
        let log = join_posix_path(&root, "growing.log");
        let copy = join_posix_path(&root, "relayed.log");
        let data = "abcdefgh".repeat(18000);
        rt.write_text_file(key, &log, &data).await?;
        let plan = TransferCheckpoint {
            endpoint_fingerprint: transfer_endpoint_fingerprint(&rt.fingerprints.read(), key, peer),
            source_path: log.clone(), dest_path: copy.clone(),
            offset: 33_001, expected_size: Some(90_005), modified_ms: Some(1),
        };
        for changed in [true, false] {
            let mut prefix = data[..plan.offset as usize].to_owned();
            if changed { prefix.replace_range(100..101, "X"); }
            rt.write_text_file(peer, &copy, &prefix).await?;
            let result = rt.transfer_file(format!("relay-{changed}"), key, peer, &log, &copy,
                "source", "destination", Some(&plan)).await;
            if changed {
                assert!(result.is_err());
                assert_eq!(rt.read_text_file(peer, &copy, data.len()).await?, prefix);
            } else {
                assert_eq!(result?.bytes_transferred, 90_005);
                assert_eq!(rt.read_text_file(peer, &copy, data.len()).await?, &data[..90_005]);
            }
        }
        let files = remote.list(&root).await?;
        assert!(files.iter().all(|e| !e.name.contains(".netcatty-")));
        Ok::<(), TransportError>(())
    }
    .await;
    let cleanup = remote.delete(&root, true).await;
    outcome.unwrap();
    cleanup.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn replacing_symlink_unlinks_link_without_touching_target() {
    use std::os::unix::fs::symlink;

    let case = Case::new(false);
    let root = case.temp.path();

    // 1. Incoming file replaces a symlink pointing to an external file -> target untouched.
    let target_file = root.join("real-target.txt");
    std::fs::write(&target_file, b"untouched-file-target").unwrap();
    let file_link = root.join("link-file");
    symlink(&target_file, &file_link).unwrap();
    let incoming_file = root.join("incoming-file.txt");
    std::fs::write(&incoming_file, b"brand-new-file").unwrap();

    let file_item = SftpConflictItem {
        transfer_id: "sym-file".into(),
        source_fs_key: LOCAL_FS_KEY.into(),
        target_fs_key: case.item.target_fs_key.clone(),
        target_side: SftpPaneSide::Right,
        target_dir: root.to_str().unwrap().into(),
        file_name: "link-file".into(),
        source_path: incoming_file.to_str().unwrap().into(),
        target_path: file_link.to_str().unwrap().into(),
        is_directory: false,
        existing_type: Some(SftpConflictExistingType::Symlink),
        apply_to_all_count: None,
        existing_size: 0,
        new_size: 14,
        existing_modified: String::new(),
        new_modified: String::new(),
    };
    case.rt
        .resolve_conflict_item(&file_item, SftpConflictResolution::Overwrite, "src", "dst")
        .await
        .unwrap();
    assert!(!std::fs::symlink_metadata(&file_link).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(&file_link).unwrap(), b"brand-new-file");
    assert_eq!(
        std::fs::read(&target_file).unwrap(),
        b"untouched-file-target",
        "symlink target file must not be overwritten or deleted"
    );

    // 2. Incoming directory replaces a symlink pointing to an external dir -> target dir untouched.
    let target_dir = root.join("real-target-dir");
    std::fs::create_dir_all(&target_dir).unwrap();
    std::fs::write(target_dir.join("keep.txt"), b"untouched-dir-target").unwrap();
    let dir_link = root.join("link-dir");
    symlink(&target_dir, &dir_link).unwrap();
    let incoming_dir = root.join("incoming-dir");
    std::fs::create_dir_all(&incoming_dir).unwrap();
    std::fs::write(incoming_dir.join("fresh.txt"), b"fresh-dir-content").unwrap();

    let dir_item = SftpConflictItem {
        transfer_id: "sym-dir".into(),
        source_fs_key: LOCAL_FS_KEY.into(),
        target_fs_key: case.item.target_fs_key.clone(),
        target_side: SftpPaneSide::Right,
        target_dir: root.to_str().unwrap().into(),
        file_name: "link-dir".into(),
        source_path: incoming_dir.to_str().unwrap().into(),
        target_path: dir_link.to_str().unwrap().into(),
        is_directory: true,
        existing_type: Some(SftpConflictExistingType::Symlink),
        apply_to_all_count: None,
        existing_size: 0,
        new_size: 0,
        existing_modified: String::new(),
        new_modified: String::new(),
    };
    case.rt
        .resolve_conflict_item(&dir_item, SftpConflictResolution::Overwrite, "src", "dst")
        .await
        .unwrap();
    assert!(!std::fs::symlink_metadata(&dir_link).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(dir_link.join("fresh.txt")).unwrap(), b"fresh-dir-content");
    assert_eq!(
        std::fs::read(target_dir.join("keep.txt")).unwrap(),
        b"untouched-dir-target",
        "symlink target directory must not be overwritten or deleted"
    );
}

#[tokio::test]
async fn retry_does_not_follow_a_rebound_endpoint_after_staging() {
    let dir = tempfile::tempdir().unwrap();
    let rt = LiveSftpController::with_local_home(dir.path().into());
    let original = Arc::new(CheckedFilesystem::default());
    let other = Arc::new(CheckedFilesystem::default());
    let key = "host:retry-stage";
    rt.register_session(key, "same-host", original.clone());
    let source = dir.path().join("source");
    let dest = dir.path().join("destination");
    assert!(rt.transfer_file("retry".into(), LOCAL_FS_KEY, key, source.to_str().unwrap(),
        dest.to_str().unwrap(), "local", "remote", None).await.is_err());
    std::fs::write(&source, b"unpublished").unwrap();
    original.pause_after_create.store(true, SeqCst);
    let (attempt, ()) = tokio::join!(rt.retry_transfer("retry"), async {
        tokio::time::timeout(std::time::Duration::from_secs(5),original.stage_created.notified())
            .await.expect("retry never reserved a staging file on original endpoint");
        rt.register_session(key, "same-host", other.clone());
        original.release_stage.notify_one();
    });
    assert!(attempt.unwrap_err().to_string().contains("endpoints have changed"));
    assert_eq!(other.writes.load(SeqCst), 0);
    assert!(!dest.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read(source).unwrap(), b"unpublished");
}

#[tokio::test]
async fn duplicate_stat_failure_settles_prompt_and_does_not_guess_a_free_name() {
    let case = Case::new(false);
    case.fs.deny_candidate_stat.store(true, SeqCst);
    let result = case.rt.resolve_conflict_item(
        &case.item, SftpConflictResolution::Rename, "source", "target",
    ).await;
    assert!(matches!(result, Err(TransportError::PermissionDenied(_))));
    let progress = case.updates.try_recv().unwrap().progress;
    assert_eq!(progress.transfer_id, case.item.transfer_id);
    assert_eq!(progress.state, TransferState::Failed);
    assert!(progress.error.unwrap().contains("candidate stat denied"));
    assert_eq!(case.fs.writes.load(SeqCst), 0);
    assert_eq!(std::fs::read(&case.item.target_path).unwrap(), b"unchanged");
    assert_eq!(std::fs::read_dir(&case.item.target_dir).unwrap().count(), 1);
}
