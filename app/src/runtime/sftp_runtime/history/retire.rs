use super::*;
use crate::chrome::sftp::state::IMPORTED_TRANSFER_PREFIX;
use std::collections::HashSet;

impl TransferHistory {
    /// The UI can still show the last failure while the owning window is
    /// reconnecting or choosing a conflict resolution. Check ownership and the
    /// latest directory relationships before deleting any part of the batch.
    pub fn clear(&self, ids: &[String], dismissed: &HashSet<String>) -> Result<(), TransportError> {
        if ids.is_empty() && dismissed.is_empty() {
            return Ok(());
        }
        let selected = ids.iter().map(String::as_str).collect::<HashSet<_>>();
        // Prevent a new writer from taking a task between validation and rename.
        // Running writers never wait here: probe their files non-blockingly.
        let (dir, _registry) = self.lock_registry()?;
        let files = std::fs::read_dir(&dir)?
            .map(|entry| entry.map(|file| file.file_name()))
            .collect::<std::io::Result<HashSet<_>>>()?;
        let busy = || {
            TransportError::Io(
                "Transfer history changed. Check the transfer in its original window.".into(),
            )
        };
        let mut abandoned = Vec::new();
        self.update_checked(|tasks| {
            let by_id = tasks
                .iter()
                .map(|t| (t.id.as_str(), t))
                .collect::<HashMap<_, _>>();
            let removing = |row: &PersistedTransferTask| {
                selected.contains(row.id.as_str())
                    || row
                        .parent_task_id
                        .as_deref()
                        .is_some_and(|id| selected.contains(id))
            };
            let mut check = HashSet::new();
            for row in tasks.iter().filter(|t| removing(t) || dismissed.contains(&t.id)) {
                if row.id.starts_with(IMPORTED_TRANSFER_PREFIX) {
                    continue;
                }
                let parent = row
                    .parent_task_id
                    .as_deref()
                    .and_then(|id| by_id.get(id))
                    .copied();
                if dismissed.contains(&row.id)
                    && (!matches!(row.status, Status::Completed | Status::Cancelled)
                        || !parent.is_some_and(|p| p.status == Status::Failed))
                {
                    return Err(busy());
                }
                if !parent.unwrap_or(row).status.is_terminal()
                    || (!row.status.is_terminal()
                        && !parent.is_some_and(|p| selected.contains(p.id.as_str())))
                {
                    return Err(busy());
                }
                if row.id.starts_with("saveas-v2-") && row.status == Status::Failed {
                    abandoned.push((row.id.clone(), row.target_path.clone()));
                }
                check.insert(row.id.as_str());
                if let Some(parent) = parent {
                    check.insert(parent.id.as_str());
                }
            }
            for id in check {
                for name in [lock_name(id), lock_name(&format!("retry:{id}"))] {
                    if !files.contains(std::ffi::OsStr::new(&name)) {
                        continue;
                    }
                    let file = open_lock(&dir.join(name))?;
                    match file.try_lock() {
                        Ok(()) => {}
                        Err(std::fs::TryLockError::WouldBlock) => return Err(busy()),
                        Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
                    }
                }
            }
            tasks.retain(|row| !removing(row));
            for row in tasks.iter_mut().filter(|row| dismissed.contains(&row.id)) {
                row.dismissed_child = true;
            }
            Ok(())
        })?;
        for (id, target) in abandoned {
            super::super::overwrite::discard_interrupted(&id, &target);
        }
        Ok(())
    }

    /// An unsupported packed download retires its own still-locked reservation.
    pub(in crate::runtime::sftp_runtime) fn retire_packed(
        &self,
        id: &str,
    ) -> Result<(), TransportError> {
        self.update(|tasks| tasks.retain(|t| t.id != id))
    }
}
