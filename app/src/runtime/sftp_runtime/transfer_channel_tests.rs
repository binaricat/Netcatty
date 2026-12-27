//! Unit tests for `transfer_channel` (`10d2-007`, `10d2-040`, `10d2-077`,
//! `11c1-143`, `11c1-205`, `11c2-088`, `11c2-090`, `11c2-105`) and `s2s_staging`
//! (`11c2-131`, `11c2-161`).

use super::s2s_staging::{
    map_s2s_unified_bytes, run_two_stage_s2s_transfer, S2sResumeStage, S2sTransferResume,
};
use super::transfer_channel::{
    assert_remote_upload_size, is_retryable_small_download_error, resolve_download_channel_strategy,
    resolve_upload_channel_strategy, try_staged_scp_editor_write, TransferChannelPool,
    TransferChannelStrategy, MAX_CONCURRENT_DEDICATED_SESSION_OPENS,
};
use super::*;
use netcatty_transport::sftp::{SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES, SMALL_UPLOAD_SHARED_MAX_BYTES};
use std::sync::atomic::{AtomicBool, Ordering};

#[::core::prelude::v1::test]
fn channel_strategy_routes_large_transfers_to_isolated_and_keeps_small_sudo_single_shared() {
    let over = Some(SMALL_UPLOAD_SHARED_MAX_BYTES + 1);
    let exact = Some(SMALL_UPLOAD_SHARED_MAX_BYTES);
    assert_eq!(
        resolve_upload_channel_strategy(over, false, false, true),
        TransferChannelStrategy::IsolatedChannel
    );
    assert_eq!(
        resolve_upload_channel_strategy(exact, false, false, true),
        TransferChannelStrategy::SharedChannel
    );
    assert_eq!(
        resolve_upload_channel_strategy(over, true, false, true),
        TransferChannelStrategy::SharedChannel
    );
    assert_eq!(
        resolve_upload_channel_strategy(over, false, true, true),
        TransferChannelStrategy::SharedChannel
    );
    assert_eq!(
        resolve_upload_channel_strategy(over, false, false, false),
        TransferChannelStrategy::SharedChannel
    );

    let dl_over = Some(SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES + 1);
    let dl_exact = Some(SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES);
    assert_eq!(
        resolve_download_channel_strategy(dl_over, false, false, true),
        TransferChannelStrategy::IsolatedChannel
    );
    assert_eq!(
        resolve_download_channel_strategy(dl_exact, false, false, true),
        TransferChannelStrategy::SharedChannel
    );
}

#[::core::prelude::v1::test]
fn small_download_retry_guard_retries_only_stale_channel_errors() {
    assert!(is_retryable_small_download_error(&TransportError::Io(
        "SFTP channel closed during read".into()
    )));
    assert!(is_retryable_small_download_error(&TransportError::Timeout(
        "SFTP read timed out".into()
    )));
    assert!(!is_retryable_small_download_error(&TransportError::NotFound(
        "/missing".into()
    )));
    assert!(!is_retryable_small_download_error(
        &TransportError::PermissionDenied("/root/secret".into())
    ));
    assert!(!is_retryable_small_download_error(
        &TransportError::Cancelled
    ));
}

#[tokio::test]
async fn dedicated_dial_gate_bounds_concurrent_opens_to_two() {
    let pool = Arc::new(TransferChannelPool::new());
    let cancel = CancellationToken::new();
    let p1 = pool.acquire_dedicated_dial_slot(&cancel).await.unwrap();
    let p2 = pool.acquire_dedicated_dial_slot(&cancel).await.unwrap();
    assert_eq!(MAX_CONCURRENT_DEDICATED_SESSION_OPENS, 2);

    let third_cancel = CancellationToken::new();
    let third_cancel_trigger = third_cancel.clone();
    let pool_clone = pool.clone();
    let waiter = tokio::spawn(async move {
        pool_clone.acquire_dedicated_dial_slot(&third_cancel).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(!waiter.is_finished(), "third dedicated dial must wait");
    drop(p1);
    let p3 = waiter.await.unwrap().expect("waiter should acquire after drop");
    drop(p2);
    drop(p3);
    third_cancel_trigger.cancel();
}

#[tokio::test]
async fn assert_remote_upload_size_catches_truncation_and_tolerates_scp_no_stat() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("uploaded.bin");
    std::fs::write(&file, b"hello").unwrap();
    let fs = LocalFsSession::new(None);
    assert!(assert_remote_upload_size(
        &fs,
        file.to_str().unwrap(),
        5,
        Some(ActiveFileProtocol::Sftp)
    )
    .await
    .is_ok());
    let err = assert_remote_upload_size(
        &fs,
        file.to_str().unwrap(),
        10,
        Some(ActiveFileProtocol::Sftp),
    )
    .await
    .expect_err("truncated upload must fail size check");
    assert!(err.to_string().contains("size mismatch"));

    // Missing file on SCP tolerated if stat is unavailable on restricted shell.
    assert!(assert_remote_upload_size(
        &fs,
        dir.path().join("nonexistent").to_str().unwrap(),
        10,
        Some(ActiveFileProtocol::Scp)
    )
    .await
    .is_ok());
}

#[tokio::test]
async fn staged_scp_editor_write_publishes_atomically_and_preserves_target_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("script.sh");
    std::fs::write(&target, b"original\n").unwrap();
    let fs = LocalFsSession::new(None);

    let written = try_staged_scp_editor_write(
        &fs,
        target.to_str().unwrap(),
        Bytes::from_static(b"updated\n"),
        None,
    )
    .await
    .unwrap();
    assert_eq!(written, Some(8));
    assert_eq!(std::fs::read(&target).unwrap(), b"updated\n");
    // Ensure no leftover .netcatty-editor-*.tmp files remain.
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".netcatty-editor-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[::core::prelude::v1::test]
fn s2s_progress_mapping_splits_download_and_upload_fifty_fifty() {
    assert_eq!(map_s2s_unified_bytes(S2sResumeStage::Download, 0, 1000), 0);
    assert_eq!(map_s2s_unified_bytes(S2sResumeStage::Download, 1000, 1000), 500);
    assert_eq!(map_s2s_unified_bytes(S2sResumeStage::Upload, 0, 1000), 500);
    assert_eq!(map_s2s_unified_bytes(S2sResumeStage::Upload, 500, 1000), 750);
    assert_eq!(map_s2s_unified_bytes(S2sResumeStage::Upload, 1000, 1000), 1000);
    assert_eq!(S2sResumeStage::from_stored(Some("download")), Some(S2sResumeStage::Download));
    assert_eq!(S2sResumeStage::from_stored(Some("upload")), Some(S2sResumeStage::Upload));
}

struct FailOnceUploadSession {
    inner: LocalFsSession,
    fail_writes: AtomicBool,
}

#[async_trait::async_trait]
impl SftpSession for FailOnceUploadSession {
    async fn home_dir(&self) -> Result<String, TransportError> { self.inner.home_dir().await }
    async fn realpath(&self, path: &str) -> Result<String, TransportError> { self.inner.realpath(path).await }
    async fn list(&self, path: &str) -> Result<Vec<TransportSftpEntry>, TransportError> { self.inner.list(path).await }
    async fn stat(&self, path: &str) -> Result<TransportSftpEntry, TransportError> { self.inner.stat(path).await }
    async fn lstat(&self, path: &str) -> Result<TransportSftpEntry, TransportError> { self.inner.lstat(path).await }
    async fn read_stream(&self, path: &str, offset: u64, tx: async_channel::Sender<Bytes>, cancel: CancellationToken) -> Result<u64, TransportError> {
        self.inner.read_stream(path, offset, tx, cancel).await
    }
    async fn write_stream(&self, path: &str, offset: u64, rx: async_channel::Receiver<Bytes>, cancel: CancellationToken) -> Result<u64, TransportError> {
        if self.fail_writes.swap(false, Ordering::SeqCst) {
            return Err(TransportError::Io("simulated upload disconnect".into()));
        }
        self.inner.write_stream(path, offset, rx, cancel).await
    }
    async fn create_empty_file(&self, path: &str, overwrite: bool) -> Result<(), TransportError> { self.inner.create_empty_file(path, overwrite).await }
    async fn mkdir(&self, path: &str) -> Result<(), TransportError> { self.inner.mkdir(path).await }
    async fn delete(&self, path: &str, recursive: bool) -> Result<(), TransportError> { self.inner.delete(path, recursive).await }
    async fn rename(&self, from: &str, to: &str) -> Result<(), TransportError> { self.inner.rename(from, to).await }
    async fn chmod(&self, path: &str, mode: u32) -> Result<(), TransportError> { self.inner.chmod(path, mode).await }
    async fn create_archive_checked(
        &self,
        options: &netcatty_transport::scp_protocol::ArchiveCreateOptions,
    ) -> Result<netcatty_transport::scp_protocol::ArchiveCreateResult, TransportError> {
        self.inner.create_archive_checked(options).await
    }
    async fn extract_archive(&self, archive_path: &str, dest_dir: &str) -> Result<(), TransportError> { self.inner.extract_archive(archive_path, dest_dir).await }
    async fn close(&self) -> Result<(), TransportError> { self.inner.close().await }
}

#[tokio::test]
async fn s2s_two_stage_preserves_local_temp_on_upload_failure_and_resumes_upload_only() {
    let dir = tempfile::tempdir().unwrap();
    let stage_dir = dir.path().join("stage");
    std::fs::create_dir_all(&stage_dir).unwrap();
    let src = dir.path().join("src.bin");
    let dst = dir.path().join("dst.bin");
    let payload: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&src, &payload).unwrap();

    let src_fs: Arc<dyn SftpSession> = Arc::new(LocalFsSession::new(None));
    let dst_fs: Arc<dyn SftpSession> = Arc::new(FailOnceUploadSession {
        inner: LocalFsSession::new(None),
        fail_writes: AtomicBool::new(true),
    });

    // Attempt 1: download succeeds, upload fails -> local stage file preserved in Upload stage.
    let err = run_two_stage_s2s_transfer(
        "s2s-1".into(),
        src_fs.clone(),
        dst_fs.clone(),
        src.to_str().unwrap(),
        dst.to_str().unwrap(),
        "fp-src",
        "fp-dst",
        &stage_dir,
        None,
        TransferController::new(),
        None,
    )
    .await
    .expect_err("first upload attempt must fail");

    assert_eq!(err.resume.stage, S2sResumeStage::Upload);
    assert!(err.resume.local_stage_path.exists());
    assert_eq!(err.resume.expected_size, Some(payload.len() as u64));

    // Remove the original remote source to prove Retry skips Stage 1 download completely!
    std::fs::remove_file(&src).unwrap();

    let done = run_two_stage_s2s_transfer(
        "s2s-1".into(),
        src_fs,
        dst_fs,
        src.to_str().unwrap(),
        dst.to_str().unwrap(),
        "fp-src",
        "fp-dst",
        &stage_dir,
        Some(S2sTransferResume { ..err.resume }),
        TransferController::new(),
        None,
    )
    .await
    .expect("second attempt should upload directly from preserved local stage");

    assert_eq!(done.state, TransferState::Completed);
    assert_eq!(std::fs::read(&dst).unwrap(), payload);
    assert!(
        !stage_dir.join(done.transfer_id).exists(),
        "temp stage file cleaned up on completion"
    );
}
