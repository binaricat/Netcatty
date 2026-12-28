use super::*;

/// Watches a locally downloaded temp file for modifications and emits change notifications.
/// Dropping this handle cleanly unregisters the OS file watcher.
pub struct ExternalEditWatcher {
    pub(super) _watcher: RecommendedWatcher,
    pub(super) changes_rx: async_channel::Receiver<PathBuf>,
}

impl ExternalEditWatcher {
    pub fn watch_file(path: &Path) -> Result<Self, TransportError> {
        let (tx, rx) = async_channel::bounded(32);
        let target = path.to_path_buf();
        let watched = std::fs::canonicalize(path)?;
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(ev) = res {
                if (ev.kind.is_modify() || ev.kind.is_create()) && ev.paths.iter().any(|p|p==&watched || p==&target) {
                    let _ = tx.try_send(target.clone());
                }
            }
        })
        .map_err(|e| TransportError::Io(format!("failed to create file watcher: {e}")))?;

        let watch_root = path.parent().unwrap_or(path);
        watcher
            .watch(watch_root, RecursiveMode::NonRecursive)
            .map_err(|e| TransportError::Io(format!("failed to watch '{}': {e}", path.display())))?;

        Ok(Self {
            _watcher: watcher,
            changes_rx: rx,
        })
    }

    pub fn changes(&self) -> async_channel::Receiver<PathBuf> {
        self.changes_rx.clone()
    }
}

// ---------------------------------------------------------------------------
// SFTP Transfer Session Leases (`electron/bridges/sftpTransferSessionLease.cjs`)
// ---------------------------------------------------------------------------

pub const CHANNEL_ALIAS_LEASE_PREFIX: &str = "sftp-channel-alias:";

pub fn channel_alias_lease_id(alias_id: &str) -> String {
    format!("{CHANNEL_ALIAS_LEASE_PREFIX}{alias_id}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseReleaseResult {
    pub released: bool,
    pub should_hard_close: bool,
    pub remaining: usize,
}

#[derive(Debug, Default)]
pub(super) struct LeaseStoreInner {
    pub(super) leases: HashMap<String, HashSet<String>>,
    pub(super) soft_closed: HashSet<String>,
    pub(super) hard_close_claims: HashMap<String, (u64, bool)>,
    pub(super) next_hard_close_token: u64,
}

/// Ref-counted transfer-owned SFTP session leases with sticky soft-close and
/// TOCTOU-safe two-phase hard-close tokens (`sftpTransferSessionLease.cjs`).
#[derive(Debug, Default)]
pub struct SftpTransferSessionLeaseStore {
    pub(super) inner: Mutex<LeaseStoreInner>,
}

impl SftpTransferSessionLeaseStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub(super) fn begin_hard_close_locked(inner: &mut LeaseStoreInner, sftp_id: &str) -> u64 {
        if let Some(&(token, _)) = inner.hard_close_claims.get(sftp_id) {
            return token;
        }
        inner.next_hard_close_token += 1;
        let token = inner.next_hard_close_token;
        inner
            .hard_close_claims
            .insert(sftp_id.to_string(), (token, false));
        token
    }

    /// Acquire a lease for `(sftp_id, transfer_id)`.
    /// Returns `false` if hard-close has already been committed or if the lease was already held.
    pub fn acquire(&self, sftp_id: &str, transfer_id: &str) -> bool {
        if sftp_id.is_empty() || transfer_id.is_empty() {
            return false;
        }
        let mut inner = self.inner.lock();
        if let Some(&(_, committed)) = inner.hard_close_claims.get(sftp_id) {
            if committed {
                return false;
            }
            // Before commit, cancel deferred close and keep soft-close sticky.
            inner.hard_close_claims.remove(sftp_id);
            inner.soft_closed.insert(sftp_id.to_string());
        }
        let set = inner.leases.entry(sftp_id.to_string()).or_default();
        set.insert(transfer_id.to_string())
    }

    /// Atomically acquire leases for all unique `sftp_ids` (rolling back if any fails, e.g.
    /// already committed to hard-close) (`transferBridge.cjs:1888-1909`).
    pub fn acquire_all(&self, sftp_ids: &[String], transfer_id: &str) -> bool {
        if transfer_id.is_empty() {
            return false;
        }
        let mut unique: Vec<&str> = Vec::new();
        for id in sftp_ids {
            if !id.is_empty() && !unique.contains(&id.as_str()) {
                unique.push(id.as_str());
            }
        }
        let mut inner = self.inner.lock();
        for &id in &unique {
            if inner
                .hard_close_claims
                .get(id)
                .is_some_and(|&(_, committed)| committed)
            {
                return false;
            }
        }
        for &id in &unique {
            if inner.hard_close_claims.remove(id).is_some() {
                inner.soft_closed.insert(id.to_string());
            }
            inner
                .leases
                .entry(id.to_string())
                .or_default()
                .insert(transfer_id.to_string());
        }
        true
    }

    /// Release `(sftp_id, transfer_id)`. When the final lease on a soft-closed session drops,
    /// begins a pending hard-close claim and reports `should_hard_close = true`.
    pub fn release(&self, sftp_id: &str, transfer_id: &str) -> LeaseReleaseResult {
        if sftp_id.is_empty() || transfer_id.is_empty() {
            return LeaseReleaseResult {
                released: false,
                should_hard_close: false,
                remaining: 0,
            };
        }
        let mut inner = self.inner.lock();
        let has_entry = inner
            .leases
            .get(sftp_id)
            .is_some_and(|set| set.contains(transfer_id));
        if !has_entry {
            let remaining = inner.leases.get(sftp_id).map_or(0, HashSet::len);
            let should_hard_close = inner.soft_closed.contains(sftp_id) && remaining == 0;
            return LeaseReleaseResult {
                released: false,
                should_hard_close,
                remaining,
            };
        }

        let remaining = if let Some(set) = inner.leases.get_mut(sftp_id) {
            set.remove(transfer_id);
            set.len()
        } else {
            0
        };

        if remaining == 0 {
            inner.leases.remove(sftp_id);
            let should_hard_close = inner.soft_closed.remove(sftp_id);
            if should_hard_close {
                Self::begin_hard_close_locked(&mut inner, sftp_id);
            }
            return LeaseReleaseResult {
                released: true,
                should_hard_close,
                remaining: 0,
            };
        }
        LeaseReleaseResult {
            released: true,
            should_hard_close: false,
            remaining,
        }
    }

    /// Release leases across multiple `sftp_ids`, returning any IDs that should now hard-close.
    pub fn release_all(&self, sftp_ids: &[String], transfer_id: &str) -> Vec<(String, u64)> {
        let mut to_close = Vec::new();
        let mut seen = HashSet::new();
        for id in sftp_ids {
            if id.is_empty() || !seen.insert(id.as_str()) {
                continue;
            }
            let res = self.release(id, transfer_id);
            if res.should_hard_close {
                if let Some(token) = self.pending_hard_close_token(id) {
                    to_close.push((id.clone(), token));
                }
            }
        }
        to_close
    }

    pub fn is_held(&self, sftp_id: &str) -> bool {
        !sftp_id.is_empty()
            && self
                .inner
                .lock()
                .leases
                .get(sftp_id)
                .is_some_and(|s| !s.is_empty())
    }

    pub fn lease_count(&self, sftp_id: &str) -> usize {
        if sftp_id.is_empty() {
            return 0;
        }
        self.inner.lock().leases.get(sftp_id).map_or(0, HashSet::len)
    }

    pub fn list_transfer_ids(&self, sftp_id: &str) -> Vec<String> {
        if sftp_id.is_empty() {
            return Vec::new();
        }
        self.inner
            .lock()
            .leases
            .get(sftp_id)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Defer closing an SFTP session while transfers still hold leases.
    /// Returns `true` if close was deferred, `false` if unheld and safe to close immediately.
    pub fn mark_soft_closed(&self, sftp_id: &str) -> bool {
        if sftp_id.is_empty() {
            return false;
        }
        let mut inner = self.inner.lock();
        let held = inner.leases.get(sftp_id).is_some_and(|s| !s.is_empty());
        if !held {
            inner.soft_closed.remove(sftp_id);
            return false;
        }
        inner.soft_closed.insert(sftp_id.to_string());
        true
    }

    pub fn is_soft_closed(&self, sftp_id: &str) -> bool {
        !sftp_id.is_empty() && self.inner.lock().soft_closed.contains(sftp_id)
    }

    pub fn pending_hard_close_token(&self, sftp_id: &str) -> Option<u64> {
        self.inner
            .lock()
            .hard_close_claims
            .get(sftp_id)
            .map(|&(token, _)| token)
    }

    pub fn begin_hard_close(&self, sftp_id: &str) -> Option<u64> {
        if sftp_id.is_empty() {
            return None;
        }
        let mut inner = self.inner.lock();
        Some(Self::begin_hard_close_locked(&mut inner, sftp_id))
    }

    /// Commit a previously claimed hard-close token after verifying no new lease raced in.
    pub fn commit_hard_close(&self, sftp_id: &str, close_token: u64) -> bool {
        let mut inner = self.inner.lock();
        let held = inner.leases.get(sftp_id).is_some_and(|s| !s.is_empty());
        if held {
            inner.hard_close_claims.remove(sftp_id);
            inner.soft_closed.insert(sftp_id.to_string());
            return false;
        }
        let Some((token, committed)) = inner.hard_close_claims.get_mut(sftp_id) else {
            return false;
        };
        if *token != close_token || *committed {
            return false;
        }
        *committed = true;
        true
    }

    pub fn is_hard_close_committed(&self, sftp_id: &str) -> bool {
        self.inner
            .lock()
            .hard_close_claims
            .get(sftp_id)
            .is_some_and(|&(_, committed)| committed)
    }

    pub fn clear(&self, sftp_id: &str) {
        if sftp_id.is_empty() {
            return;
        }
        let mut inner = self.inner.lock();
        inner.leases.remove(sftp_id);
        inner.soft_closed.remove(sftp_id);
        inner.hard_close_claims.remove(sftp_id);
    }
}

// ---------------------------------------------------------------------------
// Atomic Exclusive Local File Publish (`electron/bridges/localFilePublish.cjs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishedLocalFileIdentity {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PublishLocalFileOptions {
    pub copy_only: bool,
    pub preserve_mode: bool,
}

pub(super) fn file_identity(meta: &std::fs::Metadata) -> PublishedLocalFileIdentity {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        PublishedLocalFileIdentity {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
        }
    }
    #[cfg(not(unix))]
    {
        PublishedLocalFileIdentity {
            dev: 0,
            ino: 0,
            size: meta.len(),
        }
    }
}

pub(super) fn is_hardlink_unsupported(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
    ) || matches!(err.raw_os_error(), Some(18 | 38 | 45 | 95 | 1 | 13))
}

/// Publish a prepared staged local file to `target` without ever replacing an existing entry
/// (`localFilePublish.cjs:11-94`).
///
/// Uses atomic `hard_link` first (guaranteeing `AlreadyExists` if `target` already exists),
/// falling back to `create_new(true)` exclusive copy only when the filesystem does not support
/// hardlinks (e.g. exFAT/FAT32/cross-device).
pub fn publish_local_file_exclusive(
    source: &Path,
    target: &Path,
    options: PublishLocalFileOptions,
    cancel: Option<&CancellationToken>,
) -> Result<PublishedLocalFileIdentity, TransportError> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(TransportError::Cancelled);
    }
    if !options.copy_only {
        match std::fs::hard_link(source, target) {
            Ok(()) => {
                let meta = std::fs::symlink_metadata(source)?;
                return Ok(file_identity(&meta));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(TransportError::Io(format!(
                    "target already exists: {}",
                    target.display()
                )));
            }
            Err(err) if !is_hardlink_unsupported(&err) => {
                return Err(err.into());
            }
            Err(_) => {
                // Fall through to exclusive `create_new(true)` copy on filesystems without hardlink support.
            }
        }
    }

    let mut input = std::fs::File::open(source)?;
    #[cfg(unix)]
    let src_meta = input.metadata()?;
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(TransportError::Cancelled);
    }
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;

    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(TransportError::Cancelled);
        }
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
    }
    output.flush()?;

    #[cfg(unix)]
    if options.preserve_mode {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(src_meta.permissions().mode() & 0o7777);
        let _ = output.set_permissions(perms);
    }

    let owned_meta = output.metadata()?;
    let target_meta = std::fs::symlink_metadata(target)?;
    let owned_id = file_identity(&owned_meta);
    let target_id = file_identity(&target_meta);
    if !target_meta.is_file() || owned_id.dev != target_id.dev || owned_id.ino != target_id.ino {
        return Err(TransportError::Io(
            "Local download target changed during replacement".to_string(),
        ));
    }
    Ok(owned_id)
}

// ---------------------------------------------------------------------------
// Safe Local Tree Traversal with Safety Budgets & Cycle Guard (`localFsBridge.cjs`)
// ---------------------------------------------------------------------------

pub const MAX_LOCAL_TREE_DIRECTORIES: usize = 50_000;
pub const MAX_LOCAL_TREE_ENTRIES: usize = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTreeTraversalBudget {
    pub directories: usize,
    pub entries: usize,
    pub max_directories: usize,
    pub max_entries: usize,
}

impl Default for LocalTreeTraversalBudget {
    fn default() -> Self {
        Self {
            directories: 0,
            entries: 0,
            max_directories: MAX_LOCAL_TREE_DIRECTORIES,
            max_entries: MAX_LOCAL_TREE_ENTRIES,
        }
    }
}

impl LocalTreeTraversalBudget {
    pub fn with_limits(max_directories: usize, max_entries: usize) -> Self {
        Self {
            directories: 0,
            entries: 0,
            max_directories,
            max_entries,
        }
    }

    pub fn claim_directory(&mut self) -> Result<(), TransportError> {
        if self.directories >= self.max_directories {
            return Err(TransportError::Protocol(format!(
                "Local directory traversal directory limit exceeded ({}). Select a smaller folder to upload.",
                self.max_directories
            )));
        }
        self.directories += 1;
        Ok(())
    }

    pub fn account_entries(&mut self, count: usize) -> Result<(), TransportError> {
        let next = self.entries.saturating_add(count);
        if next > self.max_entries {
            return Err(TransportError::Protocol(format!(
                "Local directory traversal entry limit exceeded ({}). Select a smaller folder to upload.",
                self.max_entries
            )));
        }
        self.entries = next;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTreeEntry {
    pub local_path: PathBuf,
    pub relative_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ms: i64,
}

/// Cumulative scan counters emitted alongside each streaming local tree batch (`11c3-113`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalTreeBatchProgress {
    pub scanned_dirs: usize,
    pub scanned_entries: usize,
}

/// Streaming variant of [`collect_local_tree_entries`] (`11c3-113`, `localFsBridge.cjs:533-602`):
/// emits bounded entry batches as directories are discovered, checks `cancel` between
/// directories and children, and always flushes remaining entries before returning.
pub fn collect_local_tree_entries_streaming<F>(
    root_path: &Path,
    mut budget: LocalTreeTraversalBudget,
    batch_size: usize,
    cancel: Option<&CancellationToken>,
    mut on_batch: F,
) -> Result<LocalTreeBatchProgress, TransportError>
where
    F: FnMut(Vec<LocalTreeEntry>, LocalTreeBatchProgress),
{
    let batch_cap = batch_size.max(1);
    let root_stat = std::fs::metadata(root_path)?;
    if !root_stat.is_dir() {
        return Err(TransportError::Protocol(
            "Selected path is not a directory".to_string(),
        ));
    }
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        return Err(TransportError::Cancelled);
    }

    budget.claim_directory()?;
    let root_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "root".to_string());
    let root_real = std::fs::canonicalize(root_path)?;
    let root_mtime = root_stat
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let mut progress = LocalTreeBatchProgress {
        scanned_dirs: 1,
        scanned_entries: 1,
    };
    let mut batch = Vec::with_capacity(batch_cap.min(256));
    batch.push(LocalTreeEntry {
        local_path: root_path.to_path_buf(),
        relative_path: root_name.clone(),
        is_dir: true,
        size: root_stat.len(),
        modified_ms: root_mtime,
    });
    if batch.len() >= batch_cap {
        on_batch(std::mem::take(&mut batch), progress);
    }

    struct QueueItem {
        local_path: PathBuf,
        relative_path: String,
        real_path: PathBuf,
        ancestors: HashSet<PathBuf>,
    }

    let mut root_ancestors = HashSet::new();
    root_ancestors.insert(root_real.clone());
    let mut queue = VecDeque::new();
    queue.push_back(QueueItem {
        local_path: root_path.to_path_buf(),
        relative_path: root_name,
        real_path: root_real,
        ancestors: root_ancestors,
    });

    while let Some(current) = queue.pop_front() {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(TransportError::Cancelled);
        }
        let Ok(rd) = std::fs::read_dir(&current.local_path) else {
            continue;
        };
        let mut children: Vec<(String, PathBuf)> = rd
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .collect();
        budget.account_entries(children.len())?;
        children.sort_by(|a, b| a.0.cmp(&b.0));

        for (child_name, child_path) in children {
            if cancel.is_some_and(CancellationToken::is_cancelled) {
                return Err(TransportError::Cancelled);
            }
            let Ok(link_stat) = std::fs::symlink_metadata(&child_path) else {
                continue;
            };
            let follow_link = link_stat.file_type().is_symlink();
            let stat = if follow_link {
                std::fs::metadata(&child_path).unwrap_or(link_stat)
            } else {
                link_stat
            };
            let is_dir = stat.is_dir();
            let real_path = if !is_dir {
                None
            } else if follow_link {
                std::fs::canonicalize(&child_path).ok()
            } else {
                Some(current.real_path.join(&child_name))
            };
            let is_cycle = real_path
                .as_ref()
                .is_some_and(|rp| current.ancestors.contains(rp));

            if is_dir {
                budget.claim_directory()?;
            }
            if is_cycle {
                continue;
            }

            let child_rel = format!("{}/{child_name}", current.relative_path);
            let mtime = stat
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            batch.push(LocalTreeEntry {
                local_path: child_path.clone(),
                relative_path: child_rel.clone(),
                is_dir,
                size: stat.len(),
                modified_ms: mtime,
            });
            progress.scanned_entries += 1;
            if is_dir {
                progress.scanned_dirs += 1;
                if let Some(rp) = real_path {
                    let mut next_ancestors = current.ancestors.clone();
                    next_ancestors.insert(rp.clone());
                    queue.push_back(QueueItem {
                        local_path: child_path,
                        relative_path: child_rel,
                        real_path: rp,
                        ancestors: next_ancestors,
                    });
                }
            }
            if batch.len() >= batch_cap {
                on_batch(std::mem::take(&mut batch), progress);
            }
        }
    }

    if !batch.is_empty() {
        on_batch(batch, progress);
    }
    Ok(progress)
}

/// Traverse a local directory tree with safety caps, empty-directory preservation, deterministic
/// child ordering, non-cyclic directory symlink following, target metadata for leaf file symlinks,
/// and ancestor realpath cycle suppression (`localFsBridge.cjs:381-531`).
pub fn collect_local_tree_entries(
    root_path: &Path,
    budget: LocalTreeTraversalBudget,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<LocalTreeEntry>, TransportError> {
    let mut entries = Vec::new();
    collect_local_tree_entries_streaming(root_path, budget, 256, cancel, |batch, _| {
        entries.extend(batch);
    })?;
    Ok(entries)
}

