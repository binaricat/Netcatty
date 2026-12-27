//! Host-only bounded SFTP operations for browser plugins (`vault.host-sftp`).
//!
//! Reuses Netcatty's pooled `SshClientConnection` and `RusshSftpSession`.
//! Plugins never receive endpoints, passwords, or private keys; every operation
//! enforces path/size/depth/timeout bounds and aborts immediately on cancel,
//! lock, disable, or binding revocation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use bytes::Bytes;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::sftp::RusshSftpSession;
use crate::ssh::{HostKeyStore, SshChannelLease, SshClientConnection, pool::LeaseKind};
use crate::traits::SftpSession;
use crate::types::{
    SftpEntryKind, SftpFilenameEncoding, SshConnectConfig, TransportError, TransportEvent,
};

/// Electron `VaultHostSftpLimits` parity constants.
pub const MAX_PATH_BYTES: usize = 4096;
pub const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 2000;
pub const TIMEOUT_MS: u64 = 30_000;
pub const MAX_RECURSIVE_DELETE_NODES: usize = 1000;
pub const MAX_RECURSIVE_DELETE_DEPTH: usize = 32;
const WRITE_CHUNK_BYTES: usize = 32 * 1024;
const MAX_CACHED_SESSIONS: usize = 16;

static GLOBAL_SFTP_SLOTS: Semaphore = Semaphore::const_new(64);

struct CachedSession {
    endpoint_fingerprint: String,
    session: Arc<RusshSftpSession>,
    _lease: SshChannelLease,
}

pub struct HostSftpOperations {
    slots: Semaphore,
    sessions: Mutex<HashMap<String, CachedSession>>,
}

impl Default for HostSftpOperations {
    fn default() -> Self {
        Self {
            slots: Semaphore::new(16),
            sessions: Mutex::new(HashMap::new()),
        }
    }
}

impl Drop for HostSftpOperations {
    fn drop(&mut self) {
        self.clear();
    }
}

fn close_cached(cached: CachedSession) {
    let CachedSession {
        session,
        _lease: lease,
        ..
    } = cached;
    drop(lease);
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async move {
            let _ = session.close().await;
        });
    }
}

/// Normalize a POSIX path in the same way as Node's `path.posix.normalize`.
pub fn posix_normalize(input: &str) -> String {
    if input.is_empty() {
        return ".".into();
    }
    let is_abs = input.starts_with('/');
    let trailing_slash = input.ends_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in input.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if let Some(&last) = parts.last() {
                if last != ".." {
                    parts.pop();
                    continue;
                }
            }
            if !is_abs {
                parts.push("..");
            }
        } else {
            parts.push(seg);
        }
    }
    if is_abs {
        if parts.is_empty() {
            "/".into()
        } else {
            let mut out = String::from("/");
            out.push_str(&parts.join("/"));
            if trailing_slash {
                out.push('/');
            }
            out
        }
    } else if parts.is_empty() {
        if trailing_slash {
            "./".into()
        } else {
            ".".into()
        }
    } else {
        let mut out = parts.join("/");
        if trailing_slash {
            out.push('/');
        }
        out
    }
}

pub fn validate_remote_path(value: &str) -> Result<&str, &'static str> {
    if value.is_empty() || value.len() > MAX_PATH_BYTES || value.contains('\0') {
        return Err("Remote SFTP path is invalid");
    }
    Ok(value)
}

pub fn validate_safe_delete_path(value: &str) -> Result<&str, &'static str> {
    let raw = validate_remote_path(value)?.trim();
    if raw.is_empty() {
        return Err("Refusing to delete root or current directory");
    }
    let normalized = posix_normalize(raw);
    if matches!(
        normalized.as_str(),
        "" | "/" | "." | "./" | ".." | "../" | "~" | "~/"
    ) {
        return Err("Refusing to delete root or current directory");
    }
    Ok(raw)
}

pub fn decode_write_payload(data: &str, encoding: &str) -> Result<Vec<u8>, &'static str> {
    match encoding {
        "utf8" => {
            if data.len() > MAX_FILE_BYTES {
                return Err("Remote SFTP write exceeds 2 MiB limit");
            }
            Ok(data.as_bytes().to_vec())
        }
        "base64" => {
            let cleaned: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(&cleaned)
                .map_err(|_| "Invalid base64 payload")?;
            if decoded.len() > MAX_FILE_BYTES {
                return Err("Remote SFTP write exceeds 2 MiB limit");
            }
            Ok(decoded)
        }
        _ => Err("Invalid SFTP encoding"),
    }
}

fn entry_type_str(kind: SftpEntryKind) -> &'static str {
    match kind {
        SftpEntryKind::File => "file",
        SftpEntryKind::Directory => "directory",
        SftpEntryKind::Symlink => "symlink",
    }
}

fn join_posix(parent: &str, name: &str) -> String {
    if parent == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", parent.trim_end_matches('/'))
    }
}

fn map_sftp_failure(err: &TransportError) -> &'static str {
    match err {
        TransportError::NotFound(_) => "Remote path not found",
        TransportError::PermissionDenied(_) => "Remote SFTP permission denied",
        TransportError::Cancelled => "SFTP operation was cancelled",
        TransportError::Timeout(_) => "SFTP operation timed out",
        TransportError::Protocol(_) => "Remote SFTP protocol error",
        _ => "SFTP operation failed",
    }
}

fn is_broken_transport(err: &TransportError) -> bool {
    matches!(
        err,
        TransportError::Io(_) | TransportError::Timeout(_) | TransportError::Connect(_)
    )
}

impl HostSftpOperations {
    /// Evict and close any cached SFTP session bound to this host binding token.
    pub fn evict_token(&self, token: &str) {
        self.evict_digest(&super::package::hash(token.as_bytes()));
    }

    pub(super) fn evict_digest(&self, digest: &str) {
        if let Some(cached) = self.sessions.lock().remove(digest) {
            close_cached(cached);
        }
    }

    /// Evict and close all cached SFTP sessions for this plugin runtime.
    pub fn clear(&self) {
        let drained: Vec<_> = self.sessions.lock().drain().map(|(_, v)| v).collect();
        for cached in drained {
            close_cached(cached);
        }
    }

    pub fn cached_session_count(&self) -> usize {
        self.sessions.lock().len()
    }

    async fn acquire_session(
        &self,
        token: &str,
        config: &SshConnectConfig,
        store: Arc<dyn HostKeyStore>,
        deadline: Instant,
        cancel: &CancellationToken,
        assert_active: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Arc<RusshSftpSession>, &'static str> {
        let digest = super::package::hash(token.as_bytes());
        let endpoint_fp = super::package::hash(
            format!("{}:{}:{}", config.hostname, config.port, config.username).as_bytes(),
        );
        {
            let mut map = self.sessions.lock();
            if let Some(existing) = map.get(&digest) {
                if existing.endpoint_fingerprint == endpoint_fp
                    && existing.session.ssh_connection().is_some()
                {
                    return Ok(Arc::clone(&existing.session));
                }
                if let Some(stale) = map.remove(&digest) {
                    close_cached(stale);
                }
            }
        }
        if cancel.is_cancelled() || !assert_active() {
            return Err("Cancelled");
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("SFTP operation timed out")?;
        let known = store.records_for_reuse();
        let (tx, rx) = async_channel::bounded(32);
        let dial_cancel = cancel.child_token();
        let _drop_guard = dial_cancel.clone().drop_guard();
        let dial = SshClientConnection::connect_or_reuse_leased(
            config,
            store,
            &known,
            tx,
            false,
            LeaseKind::Sftp,
            format!("plugin-sftp-{}", uuid::Uuid::new_v4()),
            Some(dial_cancel),
        );
        tokio::pin!(dial);
        let timer = tokio::time::sleep(remaining);
        tokio::pin!(timer);
        let (conn, lease) = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err("Cancelled"),
                _ = &mut timer => return Err("SFTP connection timed out"),
                result = &mut dial => break result.map_err(|_| "SSH connection failed")?,
                Ok(event) = rx.recv() => {
                    if matches!(event, TransportEvent::Prompt(_)) {
                        return Err("Open this host in a terminal to complete SSH verification first");
                    }
                }
            }
        };
        if conn.is_single_channel() || cancel.is_cancelled() || !assert_active() {
            drop(lease);
            return Err(if conn.is_single_channel() {
                "SSH channel unavailable"
            } else {
                "Cancelled"
            });
        }
        let open_remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("SFTP operation timed out")?;
        let open_fut = RusshSftpSession::open(conn, SftpFilenameEncoding::Auto);
        tokio::pin!(open_fut);
        let open_timer = tokio::time::sleep(open_remaining);
        tokio::pin!(open_timer);
        let session = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                drop(lease);
                return Err("Cancelled");
            }
            _ = &mut open_timer => {
                drop(lease);
                return Err("Opening SFTP subsystem timed out");
            }
            res = &mut open_fut => match res {
                Ok(session) => Arc::new(session),
                Err(_) => {
                    drop(lease);
                    return Err("Failed to open SFTP subsystem");
                }
            }
        };
        if cancel.is_cancelled() || !assert_active() {
            let _ = session.close().await;
            drop(lease);
            return Err("Cancelled");
        }
        {
            let mut map = self.sessions.lock();
            if map.len() >= MAX_CACHED_SESSIONS && !map.contains_key(&digest) {
                if let Some(evict_key) = map.keys().next().cloned() {
                    if let Some(old) = map.remove(&evict_key) {
                        close_cached(old);
                    }
                }
            }
            if let Some(replaced) = map.insert(
                digest,
                CachedSession {
                    endpoint_fingerprint: endpoint_fp,
                    session: Arc::clone(&session),
                    _lease: lease,
                },
            ) {
                close_cached(replaced);
            }
        }
        Ok(session)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn execute<F>(
        &self,
        token: &str,
        config: SshConnectConfig,
        store: Arc<dyn HostKeyStore>,
        method: &str,
        args: &Value,
        cancel: CancellationToken,
        assert_active: F,
    ) -> Result<Value, &'static str>
    where
        F: Fn() -> bool + Send + Sync,
    {
        if cancel.is_cancelled() || !assert_active() {
            return Err("Cancelled");
        }
        let _runtime = self.slots.try_acquire().map_err(|_| "Host SFTP busy")?;
        let _global = GLOBAL_SFTP_SLOTS
            .try_acquire()
            .map_err(|_| "Host SFTP busy")?;
        let deadline = Instant::now() + Duration::from_millis(TIMEOUT_MS);
        let session = self
            .acquire_session(token, &config, store, deadline, &cancel, &assert_active)
            .await?;
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("SFTP operation timed out")?;
        let op_cancel = cancel.child_token();
        let _drop_guard = op_cancel.clone().drop_guard();
        let fut = execute_on_session(
            session.as_ref(),
            method,
            args,
            op_cancel.clone(),
            &assert_active,
        );
        tokio::pin!(fut);
        let timer = tokio::time::sleep(remaining);
        tokio::pin!(timer);
        let outcome = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                op_cancel.cancel();
                Err((true, "SFTP operation was cancelled"))
            }
            _ = &mut timer => {
                op_cancel.cancel();
                Err((true, "SFTP operation timed out"))
            }
            res = &mut fut => res,
        };
        match outcome {
            Ok(value) => {
                if cancel.is_cancelled() || !assert_active() {
                    self.evict_token(token);
                    return Err("SFTP operation was cancelled");
                }
                Ok(value)
            }
            Err((evict, message)) => {
                if evict || session.ssh_connection().is_none() || !assert_active() {
                    self.evict_token(token);
                }
                Err(message)
            }
        }
    }
}

/// Execute one of the 6 `vault.sftp.*` operations against any `SftpSession`.
/// Returns `Err((should_evict_session, message))`.
pub async fn execute_on_session<F>(
    sftp: &dyn SftpSession,
    method: &str,
    args: &Value,
    cancel: CancellationToken,
    assert_active: &F,
) -> Result<Value, (bool, &'static str)>
where
    F: Fn() -> bool + Send + Sync + ?Sized,
{
    if cancel.is_cancelled() || !assert_active() {
        return Err((false, "SFTP operation was cancelled"));
    }
    match method {
        "vault.sftp.listDir" => {
            let path = args["path"]
                .as_str()
                .ok_or((false, "Remote SFTP path is invalid"))
                .and_then(|p| validate_remote_path(p).map_err(|e| (false, e)))?;
            let items = sftp
                .list(path)
                .await
                .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
            if cancel.is_cancelled() || !assert_active() {
                return Err((false, "SFTP operation was cancelled"));
            }
            let truncated = items.len() > MAX_ENTRIES;
            let entries: Vec<Value> = items
                .into_iter()
                .take(MAX_ENTRIES)
                .filter_map(|item| {
                    let name: String = item.name.chars().take(1024).collect();
                    if name.is_empty() {
                        return None;
                    }
                    let mtime = (item.modified_ms.max(0) as u64) / 1000;
                    Some(json!({
                        "name": name,
                        "type": entry_type_str(item.kind),
                        "size": item.size,
                        "mtime": mtime,
                        "mode": item.mode & 0o7777,
                    }))
                })
                .collect();
            Ok(json!({
                "path": path,
                "entries": entries,
                "truncated": truncated,
            }))
        }
        "vault.sftp.stat" => {
            let path = args["path"]
                .as_str()
                .ok_or((false, "Remote SFTP path is invalid"))
                .and_then(|p| validate_remote_path(p).map_err(|e| (false, e)))?;
            match sftp.lstat(path).await {
                Ok(item) => {
                    if cancel.is_cancelled() || !assert_active() {
                        return Err((false, "SFTP operation was cancelled"));
                    }
                    let mtime = (item.modified_ms.max(0) as u64) / 1000;
                    Ok(json!({
                        "exists": true,
                        "type": entry_type_str(item.kind),
                        "size": item.size,
                        "mtime": mtime,
                        "mode": item.mode & 0o7777,
                    }))
                }
                Err(TransportError::NotFound(_)) => Ok(json!({ "exists": false })),
                Err(e) => Err((is_broken_transport(&e), map_sftp_failure(&e))),
            }
        }
        "vault.sftp.readFile" => read_file_bounded(sftp, args, cancel, assert_active).await,
        "vault.sftp.writeFile" => write_file_bounded(sftp, args, cancel, assert_active).await,
        "vault.sftp.mkdir" => {
            let path = args["path"]
                .as_str()
                .ok_or((false, "Remote SFTP path is invalid"))
                .and_then(|p| validate_remote_path(p).map_err(|e| (false, e)))?;
            sftp.mkdir(path)
                .await
                .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
            Ok(json!({ "created": true }))
        }
        "vault.sftp.delete" => delete_bounded(sftp, args, cancel, assert_active).await,
        _ => Err((false, "Unsupported SFTP operation")),
    }
}

async fn read_file_bounded<F>(
    sftp: &dyn SftpSession,
    args: &Value,
    cancel: CancellationToken,
    assert_active: &F,
) -> Result<Value, (bool, &'static str)>
where
    F: Fn() -> bool + Send + Sync + ?Sized,
{
    let path = args["path"]
        .as_str()
        .ok_or((false, "Remote SFTP path is invalid"))
        .and_then(|p| validate_remote_path(p).map_err(|e| (false, e)))?;
    let encoding = args
        .get("encoding")
        .and_then(Value::as_str)
        .unwrap_or("utf8");
    if !matches!(encoding, "utf8" | "base64") {
        return Err((false, "Invalid SFTP encoding"));
    }
    let limit = args
        .get("maxBytes")
        .and_then(Value::as_u64)
        .unwrap_or(MAX_FILE_BYTES as u64)
        .clamp(1, MAX_FILE_BYTES as u64) as usize;

    let (chunk_tx, chunk_rx) = async_channel::bounded::<Bytes>(4);
    let read_cancel = cancel.child_token();
    let _drop_guard = read_cancel.clone().drop_guard();
    let read_fut = sftp.read_stream(path, 0, chunk_tx, read_cancel.clone());
    let collect_fut = async {
        let mut buf = Vec::with_capacity(limit.min(64 * 1024));
        let mut truncated = false;
        loop {
            if cancel.is_cancelled() || !assert_active() {
                read_cancel.cancel();
                drop(chunk_rx);
                return Err("SFTP operation was cancelled");
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    read_cancel.cancel();
                    drop(chunk_rx);
                    return Err("SFTP operation was cancelled");
                }
                chunk = chunk_rx.recv() => match chunk {
                    Ok(bytes) => {
                        if bytes.is_empty() {
                            continue;
                        }
                        if buf.len() + bytes.len() > limit {
                            let remaining = limit - buf.len();
                            if remaining > 0 {
                                buf.extend_from_slice(&bytes[..remaining]);
                            }
                            truncated = true;
                            read_cancel.cancel();
                            drop(chunk_rx);
                            break;
                        }
                        buf.extend_from_slice(&bytes);
                    }
                    Err(_) => break,
                }
            }
        }
        Ok((buf, truncated))
    };

    let (read_res, collected) = tokio::join!(read_fut, collect_fut);
    let (buf, truncated) = collected.map_err(|msg| (false, msg))?;
    if !truncated {
        if let Err(err) = read_res {
            return Err((is_broken_transport(&err), map_sftp_failure(&err)));
        }
    }
    if cancel.is_cancelled() || !assert_active() {
        return Err((false, "SFTP operation was cancelled"));
    }
    let data = if encoding == "base64" {
        base64::engine::general_purpose::STANDARD.encode(&buf)
    } else {
        String::from_utf8_lossy(&buf).into_owned()
    };
    Ok(json!({
        "data": data,
        "encoding": encoding,
        "bytes": buf.len(),
        "truncated": truncated,
    }))
}

async fn write_file_bounded<F>(
    sftp: &dyn SftpSession,
    args: &Value,
    cancel: CancellationToken,
    assert_active: &F,
) -> Result<Value, (bool, &'static str)>
where
    F: Fn() -> bool + Send + Sync + ?Sized,
{
    let path = args["path"]
        .as_str()
        .ok_or((false, "Remote SFTP path is invalid"))
        .and_then(|p| validate_remote_path(p).map_err(|e| (false, e)))?;
    let raw_data = args["data"]
        .as_str()
        .ok_or((false, "Remote SFTP write data is invalid"))?;
    let encoding = args
        .get("encoding")
        .and_then(Value::as_str)
        .unwrap_or("utf8");
    let bytes = decode_write_payload(raw_data, encoding).map_err(|e| (false, e))?;
    let total_len = bytes.len();

    let (chunk_tx, chunk_rx) = async_channel::bounded::<Bytes>(4);
    let write_cancel = cancel.child_token();
    let _drop_guard = write_cancel.clone().drop_guard();
    let write_fut = sftp.write_stream(path, 0, chunk_rx, write_cancel.clone());
    let feed_fut = async move {
        for chunk in bytes.chunks(WRITE_CHUNK_BYTES) {
            if cancel.is_cancelled() || !assert_active() {
                write_cancel.cancel();
                return Err("SFTP operation was cancelled");
            }
            if chunk_tx.send(Bytes::copy_from_slice(chunk)).await.is_err() {
                break;
            }
        }
        drop(chunk_tx);
        Ok(())
    };
    let (write_res, feed_res) = tokio::join!(write_fut, feed_fut);
    feed_res.map_err(|msg| (false, msg))?;
    write_res.map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
    Ok(json!({ "bytesWritten": total_len }))
}

async fn delete_bounded<F>(
    sftp: &dyn SftpSession,
    args: &Value,
    cancel: CancellationToken,
    assert_active: &F,
) -> Result<Value, (bool, &'static str)>
where
    F: Fn() -> bool + Send + Sync + ?Sized,
{
    let path = args["path"]
        .as_str()
        .ok_or((false, "Remote SFTP path is invalid"))
        .and_then(|p| validate_safe_delete_path(p).map_err(|e| (false, e)))?;
    let recursive = args["recursive"].as_bool().unwrap_or(false);
    let mut visited = 0usize;
    delete_node_recursive(sftp, path, recursive, 0, &mut visited, &cancel, assert_active).await?;
    Ok(json!({ "deleted": true }))
}

async fn delete_node_recursive<F>(
    sftp: &dyn SftpSession,
    target: &str,
    recursive: bool,
    depth: usize,
    visited: &mut usize,
    cancel: &CancellationToken,
    assert_active: &F,
) -> Result<(), (bool, &'static str)>
where
    F: Fn() -> bool + Send + Sync + ?Sized,
{
    if cancel.is_cancelled() || !assert_active() {
        return Err((false, "SFTP operation was cancelled"));
    }
    if depth > MAX_RECURSIVE_DELETE_DEPTH {
        return Err((false, "Recursive SFTP delete exceeded maximum depth"));
    }
    *visited += 1;
    if *visited > MAX_RECURSIVE_DELETE_NODES {
        return Err((false, "Recursive SFTP delete exceeded maximum entry limit"));
    }
    let entry = sftp
        .lstat(target)
        .await
        .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
    if cancel.is_cancelled() || !assert_active() {
        return Err((false, "SFTP operation was cancelled"));
    }
    if entry.kind != SftpEntryKind::Directory {
        sftp.delete(target, false)
            .await
            .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
        return Ok(());
    }
    if recursive {
        let children = sftp
            .list(target)
            .await
            .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
        for child in children {
            if cancel.is_cancelled() || !assert_active() {
                return Err((false, "SFTP operation was cancelled"));
            }
            if child.name.is_empty() || child.name == "." || child.name == ".." {
                continue;
            }
            let child_path = join_posix(target, &child.name);
            Box::pin(delete_node_recursive(
                sftp,
                &child_path,
                true,
                depth + 1,
                visited,
                cancel,
                assert_active,
            ))
            .await?;
        }
    }
    if cancel.is_cancelled() || !assert_active() {
        return Err((false, "SFTP operation was cancelled"));
    }
    sftp.delete(target, false)
        .await
        .map_err(|e| (is_broken_transport(&e), map_sftp_failure(&e)))?;
    Ok(())
}

#[cfg(test)]
#[path = "host_sftp_tests.rs"]
mod host_sftp_tests;
