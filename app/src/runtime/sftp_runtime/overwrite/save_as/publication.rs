//! Finish a local publication without an interval in which the final name is
//! missing. Retain both names whenever the displaced file cannot be identified.
use super::*;
#[cfg(test)]
mod tests;
use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;

fn stamp(id: &str, path: &Path, entry: Option<&LocalIdentity>) -> Result<String, TransportError> {
    let bytes = serde_json::to_vec(&(id, path, entry.map(LocalIdentity::moved_identity)))
        .map_err(|_| changed())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

impl SaveAs {
    pub(in crate::runtime::sftp_runtime::overwrite) fn exchange(
        &self,
        target: &str,
        original: &LocalIdentity,
        state: &parking_lot::Mutex<PublicationState>,
    ) -> Result<Option<Option<String>>, TransportError> {
        let target = Path::new(target);
        if LocalIdentity::capture(target)? != *original {
            return Err(changed());
        }
        #[cfg(test)]
        tests::interrupt(self, target, false);
        if !LocalFsSession::exchange_local_files(&self.staged, target)? {
            return Ok(None);
        }
        #[cfg(test)]
        tests::interrupt(self, target, true);
        self.verify_exchange(target, original, state).map(Some)
    }

    fn verify_exchange(
        &self,
        target: &Path,
        original: &LocalIdentity,
        state: &parking_lot::Mutex<PublicationState>,
    ) -> Result<Option<String>, TransportError> {
        *state.lock() = PublicationState::RecoveryRequired;
        let unknown = || {
            TransportError::Io(format!(
                "The local destination changed during publication. Check {} and {}.",
                target.display(),
                self.staged.display()
            ))
        };
        let displaced = LocalIdentity::capture(&self.staged);
        let published = || LocalIdentity::stage_key(&self.file, target).is_ok();
        if !published() {
            return Err(unknown());
        }
        if !displaced.is_ok_and(|entry| entry.moved_identity() == original.moved_identity()) {
            // Another file arrived between preflight and exchange. Restore it
            // only while the visible name still belongs to our open descriptor.
            // No unlink on this branch, including if there is another late writer.
            if published()
                && LocalFsSession::exchange_local_files(&self.staged, target).unwrap_or(false)
                && self.check_stage().is_ok()
            {
                *state.lock() = PublicationState::Copying;
                return Err(changed());
            }
            return Err(unknown());
        }
        *state.lock() = PublicationState::Published;
        if !LocalIdentity::capture(&self.staged)
            .is_ok_and(|entry| entry.moved_identity() == original.moved_identity())
            || std::fs::remove_file(&self.staged).is_err()
        {
            return Ok(Some(format!(
                "Transfer completed. Check retained file at {}.",
                self.staged.display()
            )));
        }
        Ok(None)
    }
}

impl Replacement {
    pub(in crate::runtime::sftp_runtime) async fn record_publication(
        &self,
        ctrl: &LiveSftpController,
        handle: &ActiveTransferHandle,
        progress: &TransferProgress,
    ) -> Result<(), TransportError> {
        if ctrl.window_closed.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let Some(history) = ctrl.history.clone() else {
            return Ok(());
        };
        let mut task = history::record(handle, progress);
        let save = self.save_as.as_ref().ok_or_else(changed)?;
        save.check_destination(&self.destination.final_path)?;
        let prepared = LocalIdentity::capture(&save.staged)?;
        let target = Path::new(&self.destination.final_path);
        task.save_as_receipt = Some(format!(
            "{}{}",
            stamp(&self.id, target, Some(&prepared))?,
            stamp(&self.id, target, self.destination.local_original.as_ref())?
        ));
        tokio::task::spawn_blocking(move || history.save(task, None))
            .await
            .map_err(|err| TransportError::Io(err.to_string()))?
    }
}

fn matches_receipt(id: &str, target: &Path, file: &Path, expected: &str) -> bool {
    LocalIdentity::capture(file)
        .ok()
        .is_some_and(|meta| stamp(id, target, Some(&meta)).is_ok_and(|s| s == expected))
}

/// Called only with the transfer lock held and a fresh on-disk record. Do not
/// replay a download, contact an endpoint, or delete a file on cold start.
pub(in crate::runtime::sftp_runtime) fn reconcile(task: &mut PersistedTransferTask) -> bool {
    let Some(receipt) = task.save_as_receipt.as_deref() else {
        return false;
    };
    if task.status != Status::Transferring
        || task.phase.as_deref() != Some("publishing")
        || task.target_connection_id != LOCAL_FS_KEY
        || receipt.len() != 128
        || !receipt.is_ascii()
    {
        return false;
    }
    let Some((nonce, _)) = task
        .id
        .strip_prefix("saveas-v2-")
        .and_then(|s| s.split_once('-'))
    else {
        return false;
    };
    if nonce.len() != 32 || !nonce.bytes().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let Ok(target) = physical(&task.target_path) else {
        return false;
    };
    let staged = target.with_file_name(format!(".netcatty-download-{nonce}.part"));
    let backup = target.with_file_name(format!(".netcatty-backup-{nonce}.bak"));
    let (prepared, original) = receipt.split_at(64);
    let matches = |path: &Path, expected: &str| matches_receipt(&task.id, &target, path, expected);
    let absent = |p: &Path| {
        p.symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    let retained = || {
        [&staged, &backup]
            .into_iter()
            .filter(|p| !absent(p))
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let retained_original = |path: &Path| absent(path) || matches(path, original);
    if matches(&target, prepared) && retained_original(&staged) && retained_original(&backup) {
        task.status = Status::Completed;
        task.error = None;
        let paths = retained();
        task.warning = (!paths.is_empty())
            .then(|| format!("Transfer completed. Check retained recovery files: {paths}"));
    } else {
        let missing = absent(&target);
        if absent(&backup)
            && matches(&staged, prepared)
            && (matches(&target, original)
                || (missing && stamp(&task.id, &target, None).is_ok_and(|s| s == original)))
        {
            // Interrupted before exchange. Let the usual explicit resume verify
            // the source prefix and the full pre-transfer destination identity.
            task.status = Status::Interrupted;
            task.phase = None;
            task.save_as_receipt = None;
            task.reconnect_required = Some(true);
            return true;
        }
        // On filesystems with no exchange support the original can be in the
        // private backup. Link it back without replacing any concurrent arrival.
        let restored = missing
            && matches(&staged, prepared)
            && matches(&backup, original)
            && std::fs::hard_link(&backup, &target).is_ok()
            && matches(&target, original);
        task.status = Status::Failed;
        task.error = Some(if restored {
            format!(
                "The original was restored. Choose Save As again. Recovery files: {}",
                retained()
            )
        } else {
            format!("Check the destination and any retained recovery files before downloading again. {}",retained())
        });
        task.retryable = Some(false);
        task.resumable = Some(false);
        task.checkpoint_bytes = None;
    }
    task.phase = None;
    task.save_as_receipt = None;
    task.speed = 0;
    task.end_time = Some(history::now());
    task.reconnect_required = Some(false);
    true
}
