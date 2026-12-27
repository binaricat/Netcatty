//! Dedicated per-host SFTP transfer channel pool (`10d2-077`, `10d2-040`,
//! `11c2-088`, `11c2-105`, `11c1-131`), bounded dedicated-resume dial semaphore
//! (`10d2-007`), post-upload remote size verification (`11c2-090`), and atomic
//! staged SCP editor saves (`11c1-143`, `11c1-205`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use netcatty_transport::sftp::{
    open_sftp_or_scp, ActiveFileProtocol, SftpOpenOptions, SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES,
    SMALL_UPLOAD_SHARED_MAX_BYTES,
};
use netcatty_transport::ssh::SshClientConnection;
use netcatty_transport::traits::SftpSession;
use netcatty_transport::types::{SftpEntryKind, TransportError};

use crate::chrome::sftp::state::{join_posix_path, parent_posix_path};

/// Maximum isolated transfer channels pooled per remote host (`transferConnectionPool.ts`).
pub const MAX_TRANSFER_CHANNELS_PER_HOST: usize = 4;
/// Maximum idle isolated channels kept globally across all hosts.
pub const MAX_GLOBAL_IDLE_TRANSFER_CHANNELS: usize = 16;
/// Idle TTL after which unused isolated transfer channels are evicted.
pub const TRANSFER_CHANNEL_IDLE_TTL: Duration = Duration::from_secs(5);
/// Maximum concurrent dedicated SSH/SFTP resume dials (`10d2-007`, `dedicatedTransferResume.ts`).
pub const MAX_CONCURRENT_DEDICATED_SESSION_OPENS: usize = 2;

/// Transfer channel routing decision matching Electron `transferBridge.cjs:2735-3124,5636-5990`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferChannelStrategy {
    /// Small (`<= 2 MiB`), sudo, or single-channel transfers run on the shared browse session.
    SharedChannel,
    /// Large (`> 2 MiB`) non-sudo, multi-channel transfers run on an isolated SFTP channel.
    IsolatedChannel,
}

/// Decide whether an upload should acquire an isolated SFTP channel (`11c2-088`).
pub fn resolve_upload_channel_strategy(
    file_size: Option<u64>,
    sudo: bool,
    single_channel_ssh: bool,
    has_ssh_connection: bool,
) -> TransferChannelStrategy {
    if sudo || single_channel_ssh || !has_ssh_connection {
        return TransferChannelStrategy::SharedChannel;
    }
    if file_size.is_some_and(|sz| sz > SMALL_UPLOAD_SHARED_MAX_BYTES) {
        TransferChannelStrategy::IsolatedChannel
    } else {
        TransferChannelStrategy::SharedChannel
    }
}

/// Decide whether a download should acquire an isolated SFTP channel (`11c2-105`).
pub fn resolve_download_channel_strategy(
    file_size: Option<u64>,
    sudo: bool,
    single_channel_ssh: bool,
    has_ssh_connection: bool,
) -> TransferChannelStrategy {
    if sudo || single_channel_ssh || !has_ssh_connection {
        return TransferChannelStrategy::SharedChannel;
    }
    if file_size.is_some_and(|sz| sz > SMALL_DOWNLOAD_SLOT_EXEMPT_BYTES) {
        TransferChannelStrategy::IsolatedChannel
    } else {
        TransferChannelStrategy::SharedChannel
    }
}

/// Returns `true` when a small (`<= 2 MiB`) shared-channel download error is a
/// stale/closed-channel failure eligible for a 1-shot fresh-channel retry
/// (`11c2-105`, never retrying `NotFound`/`PermissionDenied`/`Cancelled`).
pub fn is_retryable_small_download_error(err: &TransportError) -> bool {
    match err {
        TransportError::NotFound(_)
        | TransportError::PermissionDenied(_)
        | TransportError::Cancelled
        | TransportError::Protocol(_) => false,
        TransportError::Timeout(_) => true,
        TransportError::Io(msg) => {
            let lower = msg.to_ascii_lowercase();
            lower.contains("closed")
                || lower.contains("disconnect")
                || lower.contains("dropped")
                || lower.contains("broken pipe")
                || lower.contains("reset")
                || lower.contains("eof")
        }
        _ => false,
    }
}

struct PooledChannel {
    session: Arc<dyn SftpSession>,
    last_used: Instant,
}

/// Per-host FileZilla-style isolated SFTP transfer channel pool (`10d2-040`, `10d2-077`).
pub(crate) struct TransferChannelPool {
    idle: Mutex<HashMap<String, Vec<PooledChannel>>>,
    dedicated_dial_gate: Arc<Semaphore>,
}

impl Default for TransferChannelPool {
    fn default() -> Self {
        Self::new()
    }
}

impl TransferChannelPool {
    pub(crate) fn new() -> Self {
        Self {
            idle: Mutex::new(HashMap::new()),
            dedicated_dial_gate: Arc::new(Semaphore::new(MAX_CONCURRENT_DEDICATED_SESSION_OPENS)),
        }
    }

    /// Acquire a bounded FIFO permit before opening a dedicated resume SSH session (`10d2-007`).
    pub(crate) async fn acquire_dedicated_dial_slot(
        &self,
        cancel: &CancellationToken,
    ) -> Result<OwnedSemaphorePermit, TransportError> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(TransportError::Cancelled),
            res = self.dedicated_dial_gate.clone().acquire_owned() => {
                res.map_err(|_| TransportError::Cancelled)
            }
        }
    }

    /// Evict expired or disconnected idle channels and enforce the global cap.
    pub(crate) fn prune_idle(&self, now: Instant) -> Vec<Arc<dyn SftpSession>> {
        let mut map = self.idle.lock();
        let mut evicted = Vec::new();
        for list in map.values_mut() {
            let mut kept = Vec::with_capacity(list.len());
            for item in list.drain(..) {
                let expired = now.saturating_duration_since(item.last_used) >= TRANSFER_CHANNEL_IDLE_TTL;
                let dead = item.session.ssh_connection().is_none();
                if expired || dead {
                    evicted.push(item.session);
                } else {
                    kept.push(item);
                }
            }
            *list = kept;
        }
        map.retain(|_, v| !v.is_empty());

        let mut total: usize = map.values().map(Vec::len).sum();
        while total > MAX_GLOBAL_IDLE_TRANSFER_CHANNELS {
            let oldest_key = map
                .iter()
                .filter_map(|(k, v)| v.first().map(|p| (k.clone(), p.last_used)))
                .min_by_key(|(_, ts)| *ts)
                .map(|(k, _)| k);
            let Some(key) = oldest_key else { break };
            if let Some(list) = map.get_mut(&key) {
                if !list.is_empty() {
                    evicted.push(list.remove(0).session);
                    total -= 1;
                }
                if list.is_empty() {
                    map.remove(&key);
                }
            }
        }
        evicted
    }

    /// Borrow a healthy idle isolated channel for `endpoint_key`, or open a new
    /// SFTP subsystem channel on `ssh_conn` without disturbing the browse session.
    pub(crate) async fn acquire_isolated(
        &self,
        endpoint_key: &str,
        ssh_conn: Arc<SshClientConnection>,
        options: SftpOpenOptions,
    ) -> Result<Arc<dyn SftpSession>, TransportError> {
        let stale = self.prune_idle(Instant::now());
        for s in stale {
            let _ = s.close().await;
        }
        if let Some(existing) = self.pop_idle(endpoint_key) {
            if existing.ssh_connection().is_some() {
                return Ok(existing);
            }
            let _ = existing.close().await;
        }
        let (session, _) = open_sftp_or_scp(ssh_conn, options).await?;
        Ok(session)
    }

    /// Return a healthy isolated channel back to the idle pool (or close it if
    /// unhealthy or if the per-host cap is reached).
    pub(crate) async fn release_isolated(
        &self,
        endpoint_key: &str,
        session: Arc<dyn SftpSession>,
        healthy: bool,
    ) {
        if !healthy || session.ssh_connection().is_none() {
            let _ = session.close().await;
            return;
        }
        let overflow = {
            let mut map = self.idle.lock();
            let list = map.entry(endpoint_key.to_string()).or_default();
            if list.len() >= MAX_TRANSFER_CHANNELS_PER_HOST {
                Some(session)
            } else {
                list.push(PooledChannel {
                    session,
                    last_used: Instant::now(),
                });
                None
            }
        };
        if let Some(extra) = overflow {
            let _ = extra.close().await;
        }
        let evicted = self.prune_idle(Instant::now());
        for s in evicted {
            let _ = s.close().await;
        }
    }

    pub(crate) fn idle_count_for(&self, endpoint_key: &str) -> usize {
        self.idle
            .lock()
            .get(endpoint_key)
            .map_or(0, Vec::len)
    }

    fn pop_idle(&self, endpoint_key: &str) -> Option<Arc<dyn SftpSession>> {
        let mut map = self.idle.lock();
        let list = map.get_mut(endpoint_key)?;
        let item = list.pop()?;
        if list.is_empty() {
            map.remove(endpoint_key);
        }
        Some(item.session)
    }
}

/// Verify that a remote uploaded file's final `stat().size` equals `expected_size`
/// (`11c2-090`, `transferBridge.cjs:239-261`). Skips verification when `protocol`
/// is `Scp` and `stat` is unsupported on a restricted shell.
pub(crate) async fn assert_remote_upload_size(
    session: &dyn SftpSession,
    remote_path: &str,
    expected_size: u64,
    protocol: Option<ActiveFileProtocol>,
) -> Result<(), TransportError> {
    match session.stat(remote_path).await {
        Ok(entry) => {
            if entry.kind == SftpEntryKind::File && entry.size != expected_size {
                return Err(TransportError::Io(format!(
                    "Uploaded file size mismatch at {remote_path}: expected {expected_size} bytes, got {} bytes",
                    entry.size
                )));
            }
            Ok(())
        }
        Err(_) if protocol == Some(ActiveFileProtocol::Scp) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Stage an SCP/non-pipelined remote editor write into a sibling temp file,
/// verify byte count, restore prior permissions, and atomically rename into place
/// so a mid-write error leaves the original remote file untouched (`11c1-143`, `11c1-205`).
/// Returns `Ok(Some(written))` if staged publication succeeded, or `Ok(None)` if
/// the remote SCP shell cannot stage/rename and caller should fall back.
pub(crate) async fn try_staged_scp_editor_write(
    session: &dyn SftpSession,
    path: &str,
    bytes: Bytes,
    prior_mode: Option<u32>,
) -> Result<Option<u64>, TransportError> {
    let parent = parent_posix_path(path);
    let stage = join_posix_path(
        &parent,
        &format!(".netcatty-editor-{}.tmp", uuid::Uuid::new_v4().simple()),
    );
    let expected = bytes.len() as u64;
    let (tx, rx) = async_channel::bounded::<Bytes>(4);
    let feeder = tokio::spawn(async move {
        let _ = tx.send(bytes).await;
    });
    let write_res = session
        .write_stream_sized(&stage, 0, Some(expected), rx, CancellationToken::new())
        .await;
    let _ = feeder.await;
    let written = match write_res {
        Ok(n) if n == expected => n,
        Ok(n) => {
            let _ = session.delete(&stage, false).await;
            return Err(TransportError::Io(format!(
                "Staged SCP editor write truncated ({n} of {expected} bytes)"
            )));
        }
        Err(err) => {
            let _ = session.delete(&stage, false).await;
            return Err(err);
        }
    };
    if let Some(mode) = prior_mode {
        let _ = session.chmod(&stage, mode & 0o7777).await;
    }
    if session.rename(&stage, path).await.is_ok() {
        return Ok(Some(written));
    }
    let _ = session.delete(&stage, false).await;
    Ok(None)
}

/// Idle TTL for standalone SFTP SSH transports parked for OTP reuse (`11c1-131`).
pub const STANDALONE_IDLE_TRANSPORT_TTL: Duration = Duration::from_secs(60);

struct ParkedTransport {
    connection: Arc<SshClientConnection>,
    parked_at: Instant,
}

/// Shared idle SSH transport registry for standalone SFTP opens without an open
/// terminal so sequential SFTP sessions on OTP/MFA hosts avoid re-prompting (`11c1-131`).
#[derive(Default)]
pub(crate) struct StandaloneIdleTransportRegistry {
    parked: Mutex<HashMap<String, ParkedTransport>>,
}

impl StandaloneIdleTransportRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Park an eligible standalone SSH connection (`!sudo && !single_channel_ssh`).
    pub(crate) fn park(
        &self,
        endpoint_key: &str,
        connection: Arc<SshClientConnection>,
        sudo: bool,
        single_channel_ssh: bool,
        now: Instant,
    ) -> bool {
        if sudo || single_channel_ssh || connection.is_disconnected() {
            return false;
        }
        self.prune(now);
        self.parked.lock().insert(
            endpoint_key.to_string(),
            ParkedTransport {
                connection,
                parked_at: now,
            },
        );
        true
    }

    /// Borrow a healthy non-expired parked connection for `endpoint_key`, if any.
    pub(crate) fn find_healthy(
        &self,
        endpoint_key: &str,
        now: Instant,
    ) -> Option<Arc<SshClientConnection>> {
        self.prune(now);
        let mut map = self.parked.lock();
        let entry = map.get(endpoint_key)?;
        if entry.connection.is_disconnected() {
            map.remove(endpoint_key);
            return None;
        }
        Some(entry.connection.clone())
    }

    pub(crate) fn prune(&self, now: Instant) -> usize {
        let mut map = self.parked.lock();
        let before = map.len();
        map.retain(|_, v| {
            !v.connection.is_disconnected()
                && now.saturating_duration_since(v.parked_at) < STANDALONE_IDLE_TRANSPORT_TTL
        });
        before - map.len()
    }

    pub(crate) fn len(&self) -> usize {
        self.parked.lock().len()
    }
}
