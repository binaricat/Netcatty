//! Two-stage Server-to-Server (S2S) local temp staging (`11c2-131`, `11c2-161`,
//! `transferBridge.cjs:7291-7463`):
//! - Stage 1 (`S2sResumeStage::Download`): download remote source into a local `.part`
//!   file under Netcatty's safe temp directory (`0%..50%` unified progress), verifying
//!   exact downloaded size.
//! - Stage 2 (`S2sResumeStage::Upload`): upload the verified local temp file to the
//!   destination remote server (`50%..100%` unified progress). If upload fails, the
//!   completed local temp file is preserved so Retry resumes directly at `Upload`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use netcatty_transport::sftp::{
    transfer_file_with_progress, LocalFsSession, TransferController,
};
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{
    TransferCheckpoint, TransferDirection, TransferProgress, TransferState, TransportError,
};

/// Active stage of a two-stage server-to-server transfer (`11c2-131`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum S2sResumeStage {
    Download,
    Upload,
}

impl S2sResumeStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Download => "download",
            Self::Upload => "upload",
        }
    }

    pub fn from_stored(raw: Option<&str>) -> Option<Self> {
        match raw {
            Some("download") => Some(Self::Download),
            Some("upload") => Some(Self::Upload),
            _ => None,
        }
    }
}

/// Persistent resume metadata for a two-stage S2S transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S2sTransferResume {
    pub stage: S2sResumeStage,
    pub local_stage_path: PathBuf,
    pub expected_size: Option<u64>,
    pub download_checkpoint_bytes: u64,
    pub upload_checkpoint_bytes: u64,
}

/// Map stage-local byte progress into a unified `0..=total` two-stage progress bar
/// where Download occupies the first 50% and Upload occupies the second 50%.
pub fn map_s2s_unified_bytes(stage: S2sResumeStage, stage_bytes: u64, total_bytes: u64) -> u64 {
    if total_bytes == 0 {
        return 0;
    }
    let clamped = stage_bytes.min(total_bytes);
    match stage {
        S2sResumeStage::Download => clamped / 2,
        S2sResumeStage::Upload => (total_bytes / 2).saturating_add(clamped.div_ceil(2)).min(total_bytes),
    }
}

/// Outcome of `run_two_stage_s2s_transfer`: on upload failure, returns the
/// preserved local temp path so a subsequent Retry skips re-downloading.
#[derive(Debug)]
pub struct S2sFailure {
    pub error: TransportError,
    pub resume: S2sTransferResume,
}

/// Execute a two-stage Server-to-Server transfer through `stage_dir`, preserving
/// the completed local stage file if upload fails and cleaning it up on completion
/// or cancellation.
#[allow(clippy::too_many_arguments)]
pub async fn run_two_stage_s2s_transfer(
    transfer_id: String,
    source: Arc<dyn SftpSession>,
    dest: Arc<dyn SftpSession>,
    source_path: &str,
    dest_path: &str,
    source_fingerprint: &str,
    dest_fingerprint: &str,
    stage_dir: &Path,
    prior_resume: Option<S2sTransferResume>,
    controller: TransferController,
    progress_tx: Option<async_channel::Sender<TransferProgress>>,
) -> Result<TransferProgress, S2sFailure> {
    let local_fs = Arc::new(LocalFsSession::new(None));
    let local_stage_path = prior_resume
        .as_ref()
        .map(|r| r.local_stage_path.clone())
        .unwrap_or_else(|| {
            stage_dir.join(format!(
                ".netcatty-s2s-{}.part",
                uuid::Uuid::new_v4().simple()
            ))
        });
    let local_stage_str = local_stage_path.to_string_lossy().into_owned();
    let mut resume = prior_resume.unwrap_or_else(|| S2sTransferResume {
        stage: S2sResumeStage::Download,
        local_stage_path: local_stage_path.clone(),
        expected_size: None,
        download_checkpoint_bytes: 0,
        upload_checkpoint_bytes: 0,
    });

    let skip_download = resume.stage == S2sResumeStage::Upload
        && std::fs::metadata(&local_stage_path)
            .ok()
            .is_some_and(|m| {
                m.is_file() && resume.expected_size.is_none_or(|exp| m.len() == exp)
            });

    if !skip_download {
        resume.stage = S2sResumeStage::Download;
        let (dl_tx, dl_rx) = async_channel::unbounded::<TransferProgress>();
        let forward_tx = progress_tx.clone();
        let tid = transfer_id.clone();
        let src_p = source_path.to_string();
        let dst_p = dest_path.to_string();
        let relay = tokio::spawn(async move {
            while let Ok(mut p) = dl_rx.recv().await {
                if let Some(total) = p.total_bytes {
                    p.bytes_transferred =
                        map_s2s_unified_bytes(S2sResumeStage::Download, p.bytes_transferred, total);
                }
                p.transfer_id = tid.clone();
                p.direction = TransferDirection::RemoteToRemote;
                p.source_path = src_p.clone();
                p.dest_path = dst_p.clone();
                if let Some(ref out) = forward_tx {
                    let _ = out.try_send(p);
                }
            }
        });

        let dl_cp = (resume.download_checkpoint_bytes > 0).then(|| TransferCheckpoint {
            endpoint_fingerprint: source_fingerprint.to_string(),
            source_path: source_path.to_string(),
            dest_path: local_stage_str.clone(),
            offset: resume.download_checkpoint_bytes,
            expected_size: resume.expected_size,
            modified_ms: None,
        });
        let dl_res = transfer_file_with_progress(
            format!("{transfer_id}:s2s-dl"),
            TransferDirection::Download,
            source,
            local_fs.clone(),
            source_path,
            &local_stage_str,
            source_fingerprint,
            dl_cp.as_ref(),
            controller.clone(),
            Some(dl_tx),
        )
        .await;
        let _ = relay.await;

        let dl_done = match dl_res {
            Ok(done) => done,
            Err(error) => {
                if matches!(error, TransportError::Cancelled) {
                    let _ = std::fs::remove_file(&local_stage_path);
                } else if let Ok(meta) = std::fs::metadata(&local_stage_path) {
                    resume.download_checkpoint_bytes = meta.len();
                }
                return Err(S2sFailure { error, resume });
            }
        };

        let staged_meta = std::fs::metadata(&local_stage_path).map_err(|e| S2sFailure {
            error: TransportError::Io(format!("Staged S2S temp file missing after download: {e}")),
            resume: resume.clone(),
        })?;
        let staged_len = staged_meta.len();
        if let Some(expected) = dl_done.total_bytes {
            if staged_len != expected {
                let _ = std::fs::remove_file(&local_stage_path);
                return Err(S2sFailure {
                    error: TransportError::Io(format!(
                        "S2S download stage size mismatch: expected {expected} bytes, got {staged_len} bytes"
                    )),
                    resume,
                });
            }
        }
        resume.expected_size = Some(staged_len);
        resume.download_checkpoint_bytes = staged_len;
        resume.stage = S2sResumeStage::Upload;
    }

    let (ul_tx, ul_rx) = async_channel::unbounded::<TransferProgress>();
    let forward_tx = progress_tx.clone();
    let tid = transfer_id.clone();
    let src_p = source_path.to_string();
    let dst_p = dest_path.to_string();
    let expected_total = resume.expected_size;
    let relay = tokio::spawn(async move {
        while let Ok(mut p) = ul_rx.recv().await {
            if let Some(total) = p.total_bytes.or(expected_total) {
                p.bytes_transferred =
                    map_s2s_unified_bytes(S2sResumeStage::Upload, p.bytes_transferred, total);
                p.total_bytes = Some(total);
            }
            p.transfer_id = tid.clone();
            p.direction = TransferDirection::RemoteToRemote;
            p.source_path = src_p.clone();
            p.dest_path = dst_p.clone();
            if let Some(ref out) = forward_tx {
                let _ = out.try_send(p);
            }
        }
    });

    let ul_cp = (resume.upload_checkpoint_bytes > 0).then(|| TransferCheckpoint {
        endpoint_fingerprint: dest_fingerprint.to_string(),
        source_path: local_stage_str.clone(),
        dest_path: dest_path.to_string(),
        offset: resume.upload_checkpoint_bytes,
        expected_size: resume.expected_size,
        modified_ms: None,
    });
    let ul_res = transfer_file_with_progress(
        format!("{transfer_id}:s2s-ul"),
        TransferDirection::Upload,
        local_fs,
        dest,
        &local_stage_str,
        dest_path,
        dest_fingerprint,
        ul_cp.as_ref(),
        controller,
        Some(ul_tx),
    )
    .await;
    let _ = relay.await;

    match ul_res {
        Ok(mut done) => {
            let _ = std::fs::remove_file(&local_stage_path);
            done.transfer_id = transfer_id;
            done.direction = TransferDirection::RemoteToRemote;
            done.source_path = source_path.to_string();
            done.dest_path = dest_path.to_string();
            done.state = TransferState::Completed;
            Ok(done)
        }
        Err(error) => {
            // Preserve the completed local temp file on upload failure so Retry
            // resumes immediately at `S2sResumeStage::Upload` without re-downloading.
            if matches!(error, TransportError::Cancelled) {
                let _ = std::fs::remove_file(&local_stage_path);
            }
            Err(S2sFailure { error, resume })
        }
    }
}
