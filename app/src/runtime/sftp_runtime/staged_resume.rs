//! Staged `.part` active-panel uploads/downloads, channel-drop checkpoint retry
//! (`10d2-032`, `10d2-120`, `11c1-190`, `11c2-089`, `11c2-106`), and `phase = "verifying"`
//! resume progress emission (`11c2-114`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use netcatty_transport::sftp::{
    is_reusable_stage_path, transfer_file_with_progress, ActiveFileProtocol, TransferController,
};
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{
    TransferCheckpoint, TransferDirection, TransferProgress, TransferState, TransportError,
};

use super::transfer_channel::assert_remote_upload_size;
use crate::chrome::sftp::state::{join_posix_path, parent_posix_path};

/// Returns `true` when a failed active-panel file transfer lost its channel/session
/// after writing durable checkpoint bytes and should retry from its staged `.part`
/// file without restarting at byte 0 or triggering a conflict prompt
/// (`10d2-032`, `10d2-120`, `retryFromCheckpoint.ts:19`).
pub fn can_retry_from_checkpoint(
    error_message: &str,
    checkpoint_bytes: u64,
    is_directory: bool,
    is_background_agent: bool,
) -> bool {
    if is_directory || is_background_agent || checkpoint_bytes == 0 {
        return false;
    }
    let lower = error_message.to_ascii_lowercase();
    lower.contains("sftp channel closed")
        || lower.contains("err_sftp_channel_closed")
        || lower.contains("econnaborted")
        || lower.contains("socket hang up")
        || lower.contains("transport dropped")
        || lower.contains("disconnected")
        || lower.contains("broken pipe")
        || lower.contains("connection reset")
        || lower.contains("channel closed")
        || lower.contains("timed out")
}

/// Deterministic, NAME_MAX-safe (<=255 bytes) hidden sibling `.part` stage path
/// for active-panel remote uploads (`11c2-089`, `11c1-190`).
pub fn build_remote_transfer_stage_path(target_path: &str, transfer_id: &str) -> String {
    let parent = parent_posix_path(target_path);
    let leaf = target_path.rsplit('/').next().unwrap_or("file");
    let digest = format!(
        "{:x}",
        Sha256::digest(format!("{transfer_id}:{target_path}").as_bytes())
    );
    let prefix = format!(".netcatty-upload-{}-", &digest[..16]);
    let suffix = ".part";
    let max_leaf = 255usize.saturating_sub(prefix.len() + suffix.len());
    let mut clipped = String::new();
    for ch in leaf.chars() {
        if clipped.len() + ch.len_utf8() > max_leaf {
            break;
        }
        clipped.push(ch);
    }
    let stage_name = format!("{prefix}{clipped}{suffix}");
    join_posix_path(&parent, &stage_name)
}

/// Deterministic, NAME_MAX-safe hidden sibling `.part` stage path for local downloads (`11c2-106`).
pub fn build_local_transfer_stage_path(target_path: &Path, transfer_id: &str) -> PathBuf {
    let parent = target_path.parent().unwrap_or_else(|| Path::new("."));
    let leaf = target_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let digest = format!(
        "{:x}",
        Sha256::digest(format!("{transfer_id}:{}", target_path.to_string_lossy()).as_bytes())
    );
    let prefix = format!(".netcatty-download-{}-", &digest[..16]);
    let suffix = ".part";
    let max_leaf = 255usize.saturating_sub(prefix.len() + suffix.len());
    let mut clipped = String::new();
    for ch in leaf.chars() {
        if clipped.len() + ch.len_utf8() > max_leaf {
            break;
        }
        clipped.push(ch);
    }
    parent.join(format!("{prefix}{clipped}{suffix}"))
}

/// Stage an upload into a deterministic hidden `.netcatty-upload-*.part` sibling,
/// emit `phase = "verifying"` when resuming from a non-zero checkpoint, clamp &
/// verify the existing `.part` prefix, verify remote final size, and atomically
/// promote onto `final_remote_path` (`10d2-032`, `11c1-190`, `11c2-089`, `11c2-114`).
#[allow(clippy::too_many_arguments)]
pub async fn run_staged_remote_upload(
    transfer_id: String,
    source: Arc<dyn SftpSession>,
    dest: Arc<dyn SftpSession>,
    source_path: &str,
    final_remote_path: &str,
    endpoint_fingerprint: &str,
    protocol: Option<ActiveFileProtocol>,
    resume_checkpoint: Option<&TransferCheckpoint>,
    controller: TransferController,
    progress_tx: Option<async_channel::Sender<TransferProgress>>,
    mut on_phase: impl FnMut(Option<&'static str>),
) -> Result<TransferProgress, TransportError> {
    let stage_path = build_remote_transfer_stage_path(final_remote_path, &transfer_id);
    debug_assert!(is_reusable_stage_path(&stage_path));

    let stage_cp = resume_checkpoint.map(|cp| TransferCheckpoint {
        dest_path: stage_path.clone(),
        ..cp.clone()
    });
    if stage_cp.as_ref().is_some_and(|cp| cp.offset > 0) {
        on_phase(Some("verifying"));
    }

    let mut done = match transfer_file_with_progress(
        transfer_id.clone(),
        TransferDirection::Upload,
        source,
        dest.clone(),
        source_path,
        &stage_path,
        endpoint_fingerprint,
        stage_cp.as_ref(),
        controller,
        progress_tx,
    )
    .await
    {
        Ok(done) => done,
        Err(err) => {
            if matches!(err, TransportError::Cancelled) {
                let _ = dest.delete(&stage_path, false).await;
            }
            return Err(err);
        }
    };

    on_phase(Some("publishing"));
    let expected = done.total_bytes.unwrap_or(done.bytes_transferred);
    assert_remote_upload_size(dest.as_ref(), &stage_path, expected, protocol).await?;
    if !dest.try_atomic_file_replace(&stage_path, final_remote_path).await? {
        dest.publish_new_file(&stage_path, final_remote_path).await?;
    }
    on_phase(None);
    done.dest_path = final_remote_path.to_string();
    done.state = TransferState::Completed;
    Ok(done)
}

/// Stage a download into a deterministic hidden `.netcatty-download-*.part` sibling,
/// emit `phase = "verifying"` when resuming from a non-zero checkpoint, verify exact
/// local file size, and atomically rename onto `final_local_path` (`11c2-106`, `11c2-114`).
#[allow(clippy::too_many_arguments)]
pub async fn run_staged_local_download(
    transfer_id: String,
    source: Arc<dyn SftpSession>,
    local_dest: Arc<dyn SftpSession>,
    source_path: &str,
    final_local_path: &Path,
    endpoint_fingerprint: &str,
    resume_checkpoint: Option<&TransferCheckpoint>,
    controller: TransferController,
    progress_tx: Option<async_channel::Sender<TransferProgress>>,
    mut on_phase: impl FnMut(Option<&'static str>),
) -> Result<TransferProgress, TransportError> {
    let stage_path = build_local_transfer_stage_path(final_local_path, &transfer_id);
    let stage_str = stage_path.to_string_lossy().into_owned();
    let final_str = final_local_path.to_string_lossy().into_owned();
    debug_assert!(is_reusable_stage_path(&stage_str));

    let stage_cp = resume_checkpoint.map(|cp| TransferCheckpoint {
        dest_path: stage_str.clone(),
        ..cp.clone()
    });
    if stage_cp.as_ref().is_some_and(|cp| cp.offset > 0) {
        on_phase(Some("verifying"));
    }

    let mut done = match transfer_file_with_progress(
        transfer_id.clone(),
        TransferDirection::Download,
        source,
        local_dest.clone(),
        source_path,
        &stage_str,
        endpoint_fingerprint,
        stage_cp.as_ref(),
        controller,
        progress_tx,
    )
    .await
    {
        Ok(done) => done,
        Err(err) => {
            if matches!(err, TransportError::Cancelled) {
                let _ = std::fs::remove_file(&stage_path);
            }
            return Err(err);
        }
    };

    on_phase(Some("publishing"));
    let expected = done.total_bytes.unwrap_or(done.bytes_transferred);
    let meta = std::fs::metadata(&stage_path)?;
    if meta.len() != expected {
        return Err(TransportError::Io(format!(
            "Staged local download size mismatch: expected {expected} bytes, got {} bytes",
            meta.len()
        )));
    }
    std::fs::rename(&stage_path, final_local_path)?;
    on_phase(None);
    done.dest_path = final_str;
    done.state = TransferState::Completed;
    Ok(done)
}
