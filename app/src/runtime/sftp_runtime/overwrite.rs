//! An overwrite is complete only once the final destination owns the new bytes.
use super::*;
use sha2::{Digest, Sha256};

mod local_identity;
mod external_draft;
mod save_as;
pub(super) use save_as::{discard_interrupted, reconcile};
use local_identity::LocalIdentity;

pub(super) fn verify_local_stage(file: &std::fs::File, path: &Path) -> Result<(), TransportError> {
    LocalIdentity::stage_key(file, path)?;
    Ok(())
}

#[cfg(test)]
mod tests;

pub(super) struct DestinationGuard(String);

fn active_destinations() -> &'static parking_lot::Mutex<std::collections::HashSet<String>> {
    static ACTIVE: std::sync::OnceLock<parking_lot::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

impl DestinationGuard {
    pub(super) fn try_acquire(key: String) -> Option<Self> {
        active_destinations().lock().insert(key.clone()).then(|| Self(key))
    }

    fn acquire(key: String) -> Result<Self, TransportError> {
        Self::try_acquire(key).ok_or_else(|| TransportError::Io(
            "Another transfer is replacing this destination.".into(),
        ))
    }
}

impl Drop for DestinationGuard {
    fn drop(&mut self) {
        active_destinations().lock().remove(&self.0);
    }
}

fn backup_name(path: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(path.as_bytes()));
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("upload");
    let mut length = name.len().min(255 - 38);
    while !name.is_char_boundary(length) {
        length -= 1;
    }
    format!(".netcatty-backup-{}-{}.bak", &digest[..16], &name[..length])
}

fn private_backup(path: &str) -> String {
    join_posix_path(
        &parent_posix_path(path),
        &format!(".netcatty-backup-{}.bak", uuid::Uuid::new_v4()),
    )
}

pub(super) async fn published_file_stat(
    fs: &dyn SftpSession,
    path: &str,
) -> Result<TransportSftpEntry, TransportError> {
    let limit = std::time::Duration::from_millis(netcatty_transport::sftp::SFTP_REQUEST_TIMEOUT_MS);
    tokio::time::timeout(limit, fs.stat(path))
        .await
        .map_err(|_| TransportError::Io(format!("Timed out verifying the saved file at {path}")))?
}

/// The write receipt counts bytes submitted. A server can still publish a short file.
/// SFTP stat follows the link. SCP stat reports the link node and its own size.
pub(super) fn verify_direct_upload(
    path: &str,
    expected: u64,
    written: u64,
    entry: &TransportSftpEntry,
) -> Result<u64, TransportError> {
    let matches = match entry.kind {
        TransportEntryKind::File => entry.size == expected,
        TransportEntryKind::Symlink => true,
        TransportEntryKind::Directory => false,
    };
    if !matches || written != expected {
        return Err(TransportError::Io(format!(
            "Upload size mismatch for {path}: expected {expected} bytes, wrote {written}, found {}.",
            entry.size
        )));
    }
    Ok(written)
}

// Match sftpBridge's streamed fallback when remote hashing is unavailable.
// A write-only target may lack an initial digest. Once a digest exists, a
// failed or short second read must never authorize publication.
async fn digest_file(
    fs: &dyn SftpSession,
    path: &str,
    entry: Option<&TransportSftpEntry>,
    cancel: CancellationToken,
) -> Result<Option<[u8; 32]>, TransportError> {
    let Some(entry) = entry.filter(|e| e.kind == TransportEntryKind::File) else {
        return Ok(None);
    };
    let (tx, rx) = async_channel::bounded::<Bytes>(8);
    let consume = async {
        let mut digest = Sha256::new();
        let mut read = 0_u64;
        while let Ok(chunk) = rx.recv().await {
            read += chunk.len() as u64;
            digest.update(&chunk);
        }
        (read, digest.finalize())
    };
    // Let the session observe cancellation and close its read handle itself.
    // Dropping a live read future would detach its pipelined requests.
    let (result, (read, digest)) = tokio::join!(fs.read_stream(path, 0, tx, cancel.clone()), consume);
    if cancel.is_cancelled() {
        return Err(TransportError::Cancelled);
    }
    match result {
        Err(TransportError::Cancelled) => Err(TransportError::Cancelled),
        Err(_) => Ok(None),
        Ok(n) if n == read && read == entry.size => Ok(Some(digest.into())),
        Ok(_) => Err(TransportError::Io(format!(
            "The destination size changed while verifying {path}."
        ))),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum PublicationState {
    #[default]
    Copying,
    Cancelled,
    Committing,
    RecoveryRequired,
    Published,
}
pub(super) struct Replacement {
    pub(super) id: String,
    pub(super) source_label: String,
    pub(super) target_label: String,
    save_as: Option<save_as::SaveAs>,
    directory_stage: Option<DirectoryStage>,
    destination: ReplacementTarget,
    children: parking_lot::Mutex<Vec<(ActiveTransferHandle, TransferProgress)>>,
}

// A generated name alone never authorizes recursive cleanup. Pin the original
// session, and record successful creation before copying the first child.
struct DirectoryStage {
    target: Arc<dyn SftpSession>,
    local: bool,
    created: std::sync::OnceLock<Option<(u64, u64)>>,
}

fn stage_changed() -> TransportError {
    TransportError::Io("The replacement directory changed during transfer.".into())
}

impl DirectoryStage {
    async fn identity(&self, path: &str) -> Result<Option<(u64, u64)>, TransportError> {
        #[cfg(unix)]
        if self.local {
            use std::os::unix::fs::MetadataExt;
            let meta = tokio::fs::symlink_metadata(path).await?;
            if !meta.is_dir() { return Err(stage_changed()); }
            return Ok(Some((meta.dev(), meta.ino())));
        }
        if self.target.lstat(path).await?.kind != TransportEntryKind::Directory {
            return Err(stage_changed());
        }
        Ok(None)
    }

    async fn verify(&self, path: &str) -> Result<(), TransportError> {
        let created = self.created.get().ok_or_else(stage_changed)?;
        if *created != self.identity(path).await? { return Err(stage_changed()); }
        Ok(())
    }
}

struct ReplacementTarget {
    state: Arc<parking_lot::Mutex<PublicationState>>,
    staged: String,
    backup: String,
    final_path: String,
    original: Option<TransportSftpEntry>,
    local_original: Option<LocalIdentity>,
    directory: bool,
    unlink_before_replace: bool,
}

impl Replacement {
    pub(super) async fn create_directory_stage(
        &self,
        fs: &Arc<dyn SftpSession>,
        path: &str,
    ) -> Result<(), TransportError> {
        let stage = self.directory_stage.as_ref().ok_or_else(stage_changed)?;
        if !Arc::ptr_eq(&stage.target, fs) || self.destination.staged != path {
            return Err(stage_changed());
        }
        if stage.local {
            // The ordinary local mkdir accepts an existing directory.
            tokio::fs::create_dir(path).await?;
        } else {
            LiveSftpController::prepare_copy_dir(fs.as_ref(), path, false).await?;
        }
        let identity = stage.identity(path).await?;
        stage.created.set(identity).map_err(|_| stage_changed())
    }

    pub(super) fn replaces_existing(&self) -> bool {
        self.save_as.is_none() && self.destination.original.is_some()
    }

    pub(super) fn final_path(&self) -> &str {
        &self.destination.final_path
    }

    pub(super) fn publication_state(&self) -> Arc<parking_lot::Mutex<PublicationState>> {
        self.destination.state.clone()
    }

    pub(super) fn display(&self, path: &str) -> String {
        if let Some(save) = &self.save_as { return save.logical.clone(); }
        path.strip_prefix(&self.destination.staged).map_or_else(
            || path.to_owned(),
            |suffix| format!("{}{suffix}", self.final_path()),
        )
    }
    pub(super) fn defer(&self, handle: &ActiveTransferHandle, progress: &TransferProgress) {
        self.children
            .lock()
            .push((handle.clone(), progress.clone()));
    }
    pub(super) async fn verify_staged_file(
        &self,
        fs: &dyn SftpSession,
        path: &str,
        done: &TransferProgress,
    ) -> Result<(), TransportError> {
        let entry = fs.lstat(path).await?;
        let expected = done.total_bytes.unwrap_or(done.bytes_transferred);
        if entry.kind != TransportEntryKind::File
            || entry.size != expected
            || done.bytes_transferred != expected
        {
            return Err(TransportError::Io(format!(
                "Copied file size changed for {}: expected {expected} bytes, found {}.",
                self.display(path),
                entry.size
            )));
        }
        if let Some(save) = &self.save_as {
            let modified = done.checkpoint.as_ref().and_then(|cp| cp.modified_ms);
            let mode = self.destination.original.as_ref().map(|file| file.mode);
            save.flush_and_verify(&self.id, modified, mode).await?;
        }
        Ok(())
    }
    pub(super) async fn snapshot_contents(
        &self,
        fs: &dyn SftpSession,
        control: &TransferController,
    ) -> Result<Option<[u8; 32]>, TransportError> {
        control.wait_if_paused().await?;
        digest_file(fs, self.final_path(), self.destination.original.as_ref(), control.cancel_token()).await
    }

    pub(super) async fn commit(
        &self,
        fs: &dyn SftpSession,
        control: &TransferController,
        original_digest: Option<[u8; 32]>,
    ) -> Result<Option<String>, TransportError> {
        if let Some(stage) = &self.directory_stage {
            if !std::ptr::addr_eq(stage.target.as_ref(), fs) { return Err(stage_changed()); }
            stage.verify(&self.destination.staged).await?;
        }
        self.destination.commit_checked(fs, control, original_digest, self.save_as.as_ref()).await
    }
}

impl ReplacementTarget {
    async fn delete_backup(
        fs: &dyn SftpSession,
        backup: &str,
        dir: bool,
    ) -> Result<(), TransportError> {
        for retry in 0..3 {
            match fs.delete(backup, dir).await {
                Ok(()) | Err(TransportError::NotFound(_)) => return Ok(()),
                Err(e) if retry == 2 => return Err(e),
                Err(_) => {
                    tokio::time::sleep(std::time::Duration::from_millis((retry + 1) * 25)).await
                }
            }
        }
        unreachable!()
    }
    // Electron uses a stable name only for remote file uploads (sftpBridge).
    // A directory or link at that name is never a managed upload artifact.
    async fn prepare_backup(
        fs: &dyn SftpSession,
        path: &str,
        remote_file: bool,
    ) -> Result<String, TransportError> {
        if !remote_file {
            return Ok(private_backup(path));
        }
        let backup = join_posix_path(&parent_posix_path(path), &backup_name(path));
        match fs.lstat(&backup).await {
            Err(TransportError::NotFound(_)) => return Ok(backup),
            Err(e) => return Err(e),
            Ok(prior) if prior.kind != TransportEntryKind::File => return Ok(private_backup(path)),
            Ok(_) => {}
        }
        match fs.lstat(path).await {
            Err(TransportError::NotFound(_)) => fs.rename_no_replace(&backup, path).await?,
            Ok(entry) if entry.kind == TransportEntryKind::File => {
                Self::delete_backup(fs, &backup, false).await.map_err(|error| {
                    TransportError::Io(format!("Could not remove previous backup at {backup}: {error}"))
                })?;
            }
            Ok(_) => return Ok(private_backup(path)),
            Err(error) => return Err(error),
        }
        Ok(backup)
    }

    async fn commit(
        &self,
        fs: &dyn SftpSession,
        control: &TransferController,
        original_digest: Option<[u8; 32]>,
    ) -> Result<Option<String>, TransportError> {
        self.commit_checked(fs, control, original_digest, None).await
    }

    async fn commit_checked(
        &self,
        fs: &dyn SftpSession,
        control: &TransferController,
        original_digest: Option<[u8; 32]>,
        save_as: Option<&save_as::SaveAs>,
    ) -> Result<Option<String>, TransportError> {
        control.wait_if_paused().await?;
        if let Some(save) = save_as { save.check_destination(&self.final_path)?; }
        let Some(original) = &self.original else {
            {
                let mut state = self.state.lock();
                if *state == PublicationState::Cancelled { return Err(TransportError::Cancelled); }
                *state = PublicationState::Committing;
            }
            // The conflict target may have disappeared before confirmation.
            // Directories cannot use the regular-file hard link publication path.
            let warning = if self.directory {
                fs.rename_no_replace(&self.staged, &self.final_path).await?;
                None
            } else {
                fs.publish_new_file(&self.staged, &self.final_path).await?
            };
            *self.state.lock() = PublicationState::Published;
            return Ok(warning);
        };
        if save_as.is_none() && !self.directory
            && original.kind == TransportEntryKind::File
        {
            // A new inode inherits the uploader's uid/gid. Restore before mode,
            // as chown may clear set-id bits. An unprivileged chown can fail.
            let _ = fs.restore_owner(&self.staged, original).await;
            control.wait_if_paused().await?;
            if !original.permissions.is_empty() || (original.mode & 0o7777) != 0 {
                fs.chmod(&self.staged, original.mode & 0o7777).await?;
            }
        }
        if fs.lstat(&self.final_path).await? != *original {
            return Err(TransportError::Io(
                "The destination changed while copying.".into(),
            ));
        }
        if original_digest.is_some() {
            let latest = digest_file(fs, &self.final_path, Some(original), control.cancel_token()).await?;
            control.wait_if_paused().await?;
            if latest != original_digest || fs.lstat(&self.final_path).await? != *original {
                return Err(TransportError::Io(
                    "The destination contents changed while copying.".into(),
                ));
            }
        }
        control.wait_if_paused().await?;
        if let Some(local) = &self.local_original {
            local.verify(&self.final_path, false).await?;
            control.wait_if_paused().await?;
        } else if !self.directory && original.kind == TransportEntryKind::File {
            {
                let mut state = self.state.lock();
                if *state == PublicationState::Cancelled {
                    return Err(TransportError::Cancelled);
                }
                *state = PublicationState::Committing;
            }
            if fs
                .try_atomic_file_replace(&self.staged, &self.final_path)
                .await?
            {
                *self.state.lock() = PublicationState::Published;
                return Ok(None);
            }
            *self.state.lock() = PublicationState::Copying;
            control.wait_if_paused().await?;
        }
        // Never park a Save As while the original is away at the backup name.
        // Once committed, finish publication or rollback even during window shutdown.
        if let Some(save) = save_as {
            save.check_destination(&self.final_path)?;
            {
                let mut state = self.state.lock();
                if *state == PublicationState::Cancelled || control.cancel_token().is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                *state = PublicationState::Committing;
            }
            if let Some(original) = &self.local_original {
                if let Some(warning) = save.exchange(&self.final_path, original, &self.state)? {
                    return Ok(warning);
                }
            }
        }
        let backup = &self.backup;
        fs.rename_no_replace(&self.final_path, backup).await?;
        let promoted = async {
            if let Some(local) = &self.local_original {
                local.verify(backup, true).await?;
            }
            if let Some(save) = save_as {
                save.check_stage()?;
            } else {
                control.wait_if_paused().await?;
            }
            {
                let mut state = self.state.lock();
                if *state == PublicationState::Cancelled {
                    return Err(TransportError::Cancelled);
                }
                *state = PublicationState::Committing;
            }
            fs.rename_no_replace(&self.staged, &self.final_path).await
        }
        .await;
        if let Err(error) = promoted {
            if let Err(e) = fs.rename_no_replace(backup, &self.final_path).await {
                *self.state.lock() = PublicationState::RecoveryRequired;
                return Err(TransportError::Io(format!(
                    "Could not replace {}: {error}. Could not restore original: {e}. Recovery paths: backup {backup}; prepared replacement {}.",
                    self.final_path, self.staged
                )));
            }
            return Err(error);
        }
        *self.state.lock() = PublicationState::Published;
        let recursive_backup_delete =
            !self.unlink_before_replace && original.kind == TransportEntryKind::Directory;
        match Self::delete_backup(fs, backup, recursive_backup_delete).await {
            Ok(())=>Ok(None),
            Err(e @ TransportError::PermissionDenied(_))=>Ok(Some(format!("Transfer completed. The original backup was retained. Final: {}; backup: {}: {e}",self.final_path,backup))),
            Err(e)=>Err(TransportError::Io(format!("The new file was published at {}. Could not verify removal of its backup at {}: {e}",self.final_path,backup))),
        }
    }

}

impl Replacement {
    pub(super) async fn finish_children(
        &self,
        rt: &LiveSftpController,
        outcome: &Result<(), TransportError>,
    ) {
        let children = std::mem::take(&mut *self.children.lock());
        for (mut h, mut p) in children {
            h.running = false;
            h.last_checkpoint = None;
            p.checkpoint = None;
            if let Some(e) = outcome
                .as_ref()
                .err()
                .filter(|_| *self.destination.state.lock() != PublicationState::Published)
            {
                p.state = if matches!(e, TransportError::Cancelled) {
                    TransferState::Cancelled
                } else {
                    TransferState::Failed
                };
                p.error = Some(e.to_string());
            }
            h.details.unpublished = p.state != TransferState::Completed;
            h.details.phase = None;
            rt.active_transfers
                .write()
                .insert(h.transfer_id.clone(), h.clone());
            rt.record_transfer(&h, &p).await;
            rt.notify_progress(&h, &p);
        }
    }
}
impl LiveSftpController {
    async fn lock_external_destination(
        &self,
        key: &str,
        cancel: &CancellationToken,
    ) -> Result<(tokio::sync::OwnedMutexGuard<()>, DestinationGuard), TransportError> {
        let lock = {
            let mut writes = self.external_writes.lock();
            writes.retain(|_, lock| lock.strong_count() != 0);
            if let Some(lock) = writes.get(key).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(Mutex::new(()));
                writes.insert(key.into(), Arc::downgrade(&lock));
                lock
            }
        };
        let guard = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            guard = lock.lock_owned() => guard,
        };
        Ok((guard, DestinationGuard::acquire(key.into())?))
    }

    pub(super) async fn publish_external_edit(
        &self,
        fs: &dyn SftpSession,
        local_path: &Path,
        final_path: &str,
        destination_key: String,
        cancel: CancellationToken,
    ) -> Result<(u64, Option<String>), TransportError> {
        let draft = external_draft::Draft::open(local_path)?;
        let expected = draft.len;
        let parent = parent_posix_path(final_path);
        let preflight = self.lock_external_destination(&destination_key, &cancel).await?;
        let backup = ReplacementTarget::prepare_backup(fs, final_path, true).await?;
        let original = match fs.lstat(final_path).await {
            Ok(entry) if entry.kind == TransportEntryKind::File => Some(entry),
            Ok(entry) if entry.kind == TransportEntryKind::Symlink => {
                // Preserve the link and write through to its target as the formal editor does.
                if cancel.is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                let written = draft.stream(fs, final_path, cancel).await?;
                return verify_direct_upload(final_path, expected, written, &published_file_stat(fs, final_path).await?).map(|n| (n, None));
            }
            Ok(_) => return Err(TransportError::Io(format!("Remote path is a directory: {final_path}"))),
            Err(TransportError::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        let original_digest = digest_file(fs, final_path, original.as_ref(), cancel.clone()).await?;
        drop(preflight);
        let control = TransferController::with_cancellation(cancel);
        control.wait_if_paused().await?;
        let staged = join_posix_path(
            &parent,
            &format!(".netcatty-upload-{}.part", uuid::Uuid::new_v4()),
        );
        let publication = Arc::new(parking_lot::Mutex::new(PublicationState::Copying));
        let result = async {
            let written = draft.stream(fs, &staged, control.cancel_token()).await?;
            let entry = fs.lstat(&staged).await?;
            if entry.kind != TransportEntryKind::File || entry.size != expected || written != expected {
                return Err(TransportError::Io(format!(
                    "Upload size mismatch for {final_path}: expected {expected} bytes, wrote {written}, found {}.",
                    entry.size
                )));
            }
            // Each editor uploads independently. Recheck the observed destination and
            // publish under the same lock so one editor cannot silently replace the other.
            let _publication = self
                .lock_external_destination(&destination_key, &control.cancel_token())
                .await?;
            draft.verify()?;
            let warning = if let Some(original) = original {
                let target = ReplacementTarget {
                    state: publication.clone(),
                    backup,
                    staged: staged.clone(),
                    final_path: final_path.into(),
                    original: Some(original),
                    local_original: None,
                    directory: false,
                    unlink_before_replace: false,
                };
                target.commit(fs, &control, original_digest).await?
            } else {
                control.wait_if_paused().await?;
                fs.rename_no_replace(&staged, final_path).await?;
                None
            };
            Ok((written, warning))
        }
        .await;
        if result.is_err() && *publication.lock() != PublicationState::RecoveryRequired {
            let cleanup = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                fs.delete(&staged, false),
            )
            .await;
            let cleanup_error = match cleanup {
                Ok(Ok(()) | Err(TransportError::NotFound(_))) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(error) = cleanup_error {
                let _ = self.event_tx.try_send(SftpRuntimeEvent::StatusBanner(format!(
                    "Could not remove the interrupted edit at {staged}: {error}"
                )));
            }
        }
        result
    }

    pub(super) async fn publish_editor_bytes(
        &self,
        fs: &dyn SftpSession,
        bytes: Bytes,
        final_path: &str,
        destination_key: String,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        async fn write_bytes(
            fs: &dyn SftpSession,
            path: &str,
            bytes: Bytes,
            cancel: CancellationToken,
        ) -> Result<u64, TransportError> {
            let expected = bytes.len() as u64;
            let (tx, rx) = async_channel::bounded::<Bytes>(8);
            let feeder = tokio::spawn(async move {
                let _ = tx.send(bytes).await;
            });
            let written = fs.write_stream(path, 0, rx, cancel).await?;
            let _ = feeder.await;
            if written != expected {
                return Err(TransportError::Io(format!(
                    "Wrote {written} of {expected} bytes"
                )));
            }
            Ok(written)
        }

        let parent = parent_posix_path(final_path);
        let preflight = self.lock_external_destination(&destination_key, &cancel).await?;
        let backup = ReplacementTarget::prepare_backup(fs, final_path, true).await?;
        let original = match fs.lstat(final_path).await {
            Ok(entry) if entry.kind == TransportEntryKind::File => Some(entry),
            Ok(entry) if entry.kind == TransportEntryKind::Symlink => {
                // Never replay saved UID/GID or mode through a link: the link could
                // already refer to a different file by the time the write returns.
                let expected = bytes.len() as u64;
                let written = write_bytes(fs, final_path, bytes, cancel).await?;
                return verify_direct_upload(final_path, expected, written, &published_file_stat(fs, final_path).await?);
            }
            Ok(_) => {
                return Err(TransportError::Io(format!(
                    "Remote path is a directory: {final_path}"
                )));
            }
            Err(TransportError::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        let original_digest = digest_file(fs, final_path, original.as_ref(), cancel.clone()).await?;
        drop(preflight);
        let control = TransferController::with_cancellation(cancel);
        control.wait_if_paused().await?;
        let expected = bytes.len() as u64;
        let staged = join_posix_path(
            &parent,
            &format!(".netcatty-upload-{}.part", uuid::Uuid::new_v4()),
        );
        let publication = Arc::new(parking_lot::Mutex::new(PublicationState::Copying));
        let result = async {
            let written = write_bytes(fs, &staged, bytes, control.cancel_token()).await?;
            let entry = fs.lstat(&staged).await?;
            if entry.kind != TransportEntryKind::File
                || entry.size != expected
                || written != expected
            {
                return Err(TransportError::Io(format!(
                    "Upload size mismatch for {final_path}: expected {expected} bytes, wrote {written}, found {}.",
                    entry.size
                )));
            }
            let _publication = self
                .lock_external_destination(&destination_key, &control.cancel_token())
                .await?;
            if let Some(original) = original {
                let target = ReplacementTarget {
                    state: publication.clone(),
                    backup,
                    staged: staged.clone(),
                    final_path: final_path.into(),
                    original: Some(original),
                    local_original: None,
                    directory: false,
                    unlink_before_replace: false,
                };
                if let Some(warning) = target.commit(fs, &control, original_digest).await? {
                    let _ = self.event_tx.try_send(SftpRuntimeEvent::StatusBanner(warning));
                }
            } else {
                fs.rename_no_replace(&staged, final_path).await?;
            }
            Ok(written)
        }
        .await;
        if result.is_err() && *publication.lock() != PublicationState::RecoveryRequired {
            let cleanup = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                fs.delete(&staged, false),
            )
            .await;
            let cleanup_error = match cleanup {
                Ok(Ok(()) | Err(TransportError::NotFound(_))) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(error) = cleanup_error {
                let _ = self.event_tx.try_send(SftpRuntimeEvent::StatusBanner(format!(
                    "Could not remove the interrupted edit at {staged}: {error}"
                )));
            }
        }
        result
    }

    pub(super) async fn publish_new_transfer(
        &self, item: &SftpConflictItem, target_path: &str, source_label: &str, target_label: &str,
        source_plan: Option<&TransferCheckpoint>,
    ) -> Result<TransferProgress, TransportError> {
        let endpoints = self.checked_transfer_endpoints(&item.transfer_id, &item.source_fs_key, &item.target_fs_key)?;
        let target = endpoints.target;
        let staged = join_posix_path(&parent_posix_path(target_path),
            &format!(".netcatty-incoming-{}.part", uuid::Uuid::new_v4()));
        target.create_empty_file(&staged, false).await?;
        let plan = Replacement {
            save_as: None,
            directory_stage: None,
            id: item.transfer_id.clone(), source_label: source_label.into(), target_label: target_label.into(),
            destination: ReplacementTarget {
                state: Default::default(), staged: staged.clone(), final_path: target_path.into(),
                backup: String::new(), local_original: None, original: None, directory: false, unlink_before_replace: false,
            },
            children: Default::default(),
        };
        let result = self.transfer_file_in_folder(item.transfer_id.clone(), &item.source_fs_key,
            &item.target_fs_key, &item.source_path, &staged, source_label, target_label,
            source_plan, None, None, Some(&plan)).await;
        if result.is_err() {
            match target.delete(&staged, false).await {
                Ok(()) | Err(TransportError::NotFound(_)) => {}
                Err(error) => { let _ = self.event_tx.try_send(SftpRuntimeEvent::StatusBanner(
                    format!("Could not remove the interrupted copy at {staged}: {error}"))); }
            }
        }
        result
    }

    pub(super) async fn overwrite_item(
        &self,
        item: &SftpConflictItem,
        source_label: &str,
        target_label: &str,
    ) -> Result<Option<String>, TransportError> {
        if !can_replace_sftp_conflict(item.is_directory, item.existing_type) {
            return Err(TransportError::Io(crate::chrome::sftp::transfer_center::sftp_replace_type_mismatch(
                item.is_directory, item.existing_type, &item.target_path,
            )));
        }
        let endpoints = self.checked_transfer_endpoints(&item.transfer_id, &item.source_fs_key, &item.target_fs_key)?;
        let target = endpoints.target;
        let target_endpoint = self.endpoint_identity(&item.target_fs_key);
        let src = absolute_sftp_path(&item.source_path);
        let dst = absolute_sftp_path(&item.target_path);
        let physical_target = Self::physical_entry(target.as_ref(), &dst).await?;
        let exclusive = format!("overwrite:{target_endpoint}:{physical_target}");
        if self.endpoint_identity(&item.source_fs_key) == target_endpoint {
            let source = endpoints.source;
            if Self::physical_entry(source.as_ref(), &src).await? == physical_target {
                return Err(TransportError::Io("Cannot replace a source with itself.".into()));
            }
            if item.is_directory {
                self.guard_folder_destination(&item.source_fs_key, &item.target_fs_key, &src, &dst).await?;
            }
        }
        let _destination = DestinationGuard::acquire(exclusive.clone())?;
        let _guard = self
            .history
            .as_ref()
            .map(|h| h.acquire_task(&exclusive))
            .transpose()?;
        let backup = ReplacementTarget::prepare_backup(
            target.as_ref(),
            &item.target_path,
            item.target_fs_key != LOCAL_FS_KEY
                && !item.is_directory
                && item.existing_type != Some(SftpConflictExistingType::Symlink),
        )
        .await?;
        let original = match target.lstat(&item.target_path).await {
            Ok(entry) => Some(entry),
            Err(TransportError::NotFound(_)) => None,
            Err(error) => return Err(error),
        };
        let actual = original.as_ref().map(|entry| match entry.kind {
            TransportEntryKind::File => SftpConflictExistingType::File,
            TransportEntryKind::Directory => SftpConflictExistingType::Directory,
            TransportEntryKind::Symlink => SftpConflictExistingType::Symlink,
        });
        if let Some(kind) = actual {
            if !can_replace_sftp_conflict(item.is_directory, Some(kind))
                || item.existing_type.is_some_and(|expected| expected != kind)
            {
                return Err(TransportError::Io("The destination type changed.".into()));
            }
        }
        let local_original = if item.target_fs_key == LOCAL_FS_KEY
            && actual == Some(SftpConflictExistingType::File)
        {
            Some(LocalIdentity::read(&item.target_path).await?)
        } else {
            None
        };
        let unlink_before_replace =
            crate::chrome::sftp::transfer_center::should_unlink_sftp_conflict_before_replace(actual);
        let plan = Replacement {
            save_as: None,
            directory_stage: item.is_directory.then(|| DirectoryStage {
                target: target.clone(),
                local: item.target_fs_key == LOCAL_FS_KEY,
                created: Default::default(),
            }),
            id: item.transfer_id.clone(),
            source_label: source_label.into(),
            target_label: target_label.into(),
            destination: ReplacementTarget {
                state: Default::default(),
                final_path: item.target_path.clone(),
                staged: join_posix_path(
                    &item.target_dir,
                    &format!(".netcatty-incoming-{}.part", uuid::Uuid::new_v4()),
                ),
                backup,
                original,
                local_original,
                directory: item.is_directory,
                unlink_before_replace,
            },
            children: Default::default(),
        };
        let result = if item.is_directory {
            self.start_folder_copy(
                &item.source_fs_key,
                &item.target_fs_key,
                &item.source_path,
                &plan.destination.staged,
                false,
                folder::FolderStart::Replace(&plan),
            )
            .await
        } else {
            self.transfer_file_in_folder(
                item.transfer_id.clone(),
                &item.source_fs_key,
                &item.target_fs_key,
                &item.source_path,
                &plan.destination.staged,
                source_label,
                target_label,
                None,
                None,
                None,
                Some(&plan),
            )
            .await
        };
        if let Err(e) = result {
            if matches!(
                *plan.destination.state.lock(),
                PublicationState::Published | PublicationState::RecoveryRequired
            ) {
                return Err(e);
            }
            if let Some(stage) = &plan.directory_stage {
                if stage.created.get().is_none() { return Err(e); }
                if let Err(cleanup) = stage.verify(&plan.destination.staged).await {
                    if !matches!(cleanup, TransportError::NotFound(_)) {
                        let _ = self.event_tx.try_send(SftpRuntimeEvent::StatusBanner(cleanup.to_string()));
                    }
                    return Err(e);
                }
            }
            match target.delete(&plan.destination.staged, plan.destination.directory).await {
                Ok(()) | Err(TransportError::NotFound(_)) => {}
                Err(cleanup) => {
                    let _ = self
                        .event_tx
                        .try_send(SftpRuntimeEvent::StatusBanner(format!(
                            "Could not remove the interrupted copy at {}: {cleanup}",
                            plan.destination.staged
                        )));
                }
            }
            return Err(e);
        }
        self.refresh_after_conflict(item).await;
        Ok(Some(item.target_path.clone()))
    }

    // A completed publish must not be retried just because READDIR is denied.
    pub(super) async fn refresh_after_conflict(&self, item: &SftpConflictItem) {
        match self.list_dir(&item.target_fs_key, &item.target_dir).await {
            Ok(entries) => {
                let _ = self.event_tx.try_send(SftpRuntimeEvent::DirectoryListed {
                    fs_key: item.target_fs_key.clone(),
                    dir_path: item.target_dir.clone(),
                    entries,
                });
            }
            Err(e) => {
                let _ = self
                    .event_tx
                    .try_send(SftpRuntimeEvent::StatusBanner(format!(
                        "Transfer completed. Could not refresh {}: {e}",
                        item.target_dir
                    )));
            }
        }
    }
}
