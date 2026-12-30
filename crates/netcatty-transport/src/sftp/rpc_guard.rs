//! Bounded SFTP RPC execution with channel-death select (#4739, #4815, 11c1-206),
//! closed-channel 0-byte read guard (11c2-180), and no-`lstat` broken-symlink
//! disambiguation via `readlink` (11c1-184).

use std::future::Future;
use std::time::Duration;

use russh_sftp::client::error::Error as SftpError;
use tokio::sync::watch;

use super::charset_and_helpers::map_sftp_err;
use crate::types::TransportError;

/// Request timeout applied to individual SFTP wrapper RPCs (`stat`, `lstat`,
/// `setstat`, `chmod`, `opendir`, `readdir`, `mkdir`, `remove`, `rmdir`,
/// `rename`, `realpath`, `readlink`, `close`), matching Electron `#4739`.
pub const SFTP_RPC_TIMEOUT: Duration = Duration::from_secs(15);

/// Run a raw `russh-sftp` RPC bounded by both `timeout` and live SSH/SFTP
/// disconnect notifications (`disconnect_rx`), returning the raw `SftpError`
/// so callers can inspect `StatusCode::Eof` / `StatusCode::OpUnsupported`.
pub(super) async fn run_bounded_sftp_rpc_raw<T, F>(
    op: &'static str,
    disconnect_rx: &watch::Receiver<bool>,
    timeout: Duration,
    fut: F,
) -> Result<Result<T, SftpError>, TransportError>
where
    F: Future<Output = Result<T, SftpError>>,
{
    if *disconnect_rx.borrow() {
        return Err(TransportError::Io(format!(
            "SFTP channel closed before {op}"
        )));
    }
    let mut disc = disconnect_rx.clone();
    tokio::pin!(fut);
    let timer = tokio::time::sleep(timeout);
    tokio::pin!(timer);

    loop {
        tokio::select! {
            biased;
            changed = disc.changed() => {
                match changed {
                    Ok(()) => {
                        if *disc.borrow() {
                            return Err(TransportError::Io(format!(
                                "SFTP channel closed during {op}"
                            )));
                        }
                    }
                    Err(_) => {
                        return Err(TransportError::Io(format!(
                            "SFTP channel closed during {op}"
                        )));
                    }
                }
            }
            () = &mut timer => {
                return Err(TransportError::Timeout(format!(
                    "SFTP {op} timed out after {}s",
                    timeout.as_secs()
                )));
            }
            res = &mut fut => return Ok(res),
        }
    }
}

/// Run a raw `russh-sftp` RPC bounded by `timeout` and `disconnect_rx`, mapping
/// `SftpError` into `TransportError`.
pub(super) async fn run_bounded_sftp_rpc<T, F>(
    op: &'static str,
    disconnect_rx: &watch::Receiver<bool>,
    timeout: Duration,
    fut: F,
) -> Result<T, TransportError>
where
    F: Future<Output = Result<T, SftpError>>,
{
    run_bounded_sftp_rpc_raw(op, disconnect_rx, timeout, fut)
        .await?
        .map_err(map_sftp_err)
}

/// Guard against mistaking an unexpected 0-byte SFTP `DATA` reply on a dropped
/// channel for clean EOF (`11c2-180`, `transferBridge.cjs:3805-3874`).
pub fn check_read_stream_empty_packet(channel_closed: bool) -> Result<(), TransportError> {
    if channel_closed {
        return Err(TransportError::Io(
            "SFTP channel closed during read".to_string(),
        ));
    }
    Ok(())
}

/// Classification when `lstat` is unsupported on a remote SFTP server and
/// `readlink` is used to distinguish a genuinely missing target from a broken
/// symlink (`11c1-184`, `sftpBridge.cjs:962-1069`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingTargetProbe {
    /// Confirmed absent (neither file nor broken symlink).
    Missing,
    /// Path is a symlink (including a dangling/broken symlink) targeting `target`.
    Symlink { target: String },
}

/// Returns `true` if `err` indicates that the SFTP server does not support
/// `lstat` (e.g. `OP_UNSUPPORTED` / unimplemented).
pub fn is_lstat_unsupported_error(err: &TransportError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("unsupported")
        || msg.contains("op_unsupported")
        || msg.contains("not implemented")
        || msg.contains("operation not supported")
}

/// When `lstat` fails with an unsupported error and `stat` reports `NotFound`,
/// probe `readlink` to tell apart a genuinely missing destination from a broken
/// symlink. If `readlink` itself is unsupported or fails unexpectedly, fail
/// closed (`unsafeUploadTarget`) so we never clobber an unknown link node.
pub async fn distinguish_missing_target_from_broken_symlink<F, Fut>(
    readlink: F,
) -> Result<MissingTargetProbe, TransportError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String, TransportError>>,
{
    match readlink().await {
        Ok(target) => Ok(MissingTargetProbe::Symlink { target }),
        Err(TransportError::NotFound(_)) => Ok(MissingTargetProbe::Missing),
        // Local and SFTP backends already map explicit absence to NotFound.
        // Diagnostics can include untrusted paths and cannot prove absence.
        Err(err) => Err(TransportError::Protocol(format!(
            "unsafeUploadTarget: cannot verify whether destination is a broken symlink ({err})"
        ))),
    }
}
