//! The backup protecting a restore must describe the same revision that is replaced.
use super::*;

impl FileVaultStore {
    pub fn backups_dir(&self) -> PathBuf {
        if let Some(data) = &self.desktop { return data.backup_dir(); }
        self.root_dir.join(BACKUPS_DIR_NAME)
    }

    /// A well-formed slot can belong to a sibling profile. Verify every copy
    /// that retention could remove, including those behind a readable newest one.
    /// History listing skips oversized entries, so check the directory itself.
    pub fn check_backup_key(&self, key: Option<&BackupKey>) -> Result<(), DomainError> {
        if let Some(data) = &self.desktop {
            for item in self.list_backups()? {
                data.read_backup_payload::<SyncPayload>(&item.path, Some(item.file_digest))?;
            }
            return Ok(());
        }
        let dir = self.backups_dir();
        let unavailable = || DomainError::Storage(
            "Cannot verify existing local backups. Restore the original backup key before retrying.".into(),
        );
        match dir.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Ok(meta) if meta.is_dir() => {}
            _ => return Err(unavailable()),
        }
        for entry in fs::read_dir(dir).map_err(|_| unavailable())? {
            let path = entry.map_err(|_| unavailable())?.path();
            if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(BACKUP_FILE_PREFIX))
                && path.extension().is_some_and(|ext| ext == "json")
            {
                let raw = backup_codec::read(&path).map_err(|_| unavailable())?;
                decode_backup(&raw, &path, key).map_err(|_| unavailable())?;
            }
        }
        Ok(())
    }

    pub fn backup_history(&self) -> Result<Vec<VaultBackupInfo>, DomainError> {
        self.list_backups()
    }

    pub fn is_desktop_backup(&self, path: &Path) -> bool {
        self.desktop.as_ref().is_some_and(|data| data.owns_backup(path))
    }

    /// Capture preferences alongside the latest saved collections. Do not
    /// publish the projection back into the live vault on backup creation.
    pub fn create_backup_with_settings(
        &self,
        label: &str,
        retention: usize,
        key: Option<&BackupKey>,
        versions: BackupVersions,
        collect: impl FnOnce(&mut SyncPayload) -> Result<(), DomainError>,
    ) -> Result<Option<PathBuf>, DomainError> {
        let _guard = self.write_lock()?;
        let mut latest = self.load_snapshot()?;
        self.attach_chats(&mut latest.payload)?;
        collect(&mut latest.payload)?;
        let written = self.backup_locked(&latest, label, key, versions)?;
        if let Some(path) = written.as_deref() {
            let _ = self.prune_locked(retention, Some(path));
        }
        Ok(written)
    }

    /// Validate the source before writing anything. The caller may adapt local-only
    /// references, but must not acquire another vault write lock inside prepare.
    pub fn restore_with_backup(
        &self,
        path: &Path,
        key: &BackupKey,
        retention: usize,
        versions: BackupVersions,
        prepare: impl FnOnce(&VaultSnapshot, &mut VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<VaultSnapshot, DomainError> {
        self.restore_with_settings(path, None, Some(key), || Ok(*key), retention, versions, |_| Ok(()), prepare)
    }

    pub fn restore_with_settings(
        &self,
        path: &Path,
        expected: Option<[u8; 32]>,
        source_key: Option<&BackupKey>,
        protection_key: impl FnOnce() -> Result<BackupKey, DomainError>,
        retention: usize,
        versions: BackupVersions,
        collect: impl FnOnce(&mut SyncPayload) -> Result<(), DomainError>,
        prepare: impl FnOnce(&VaultSnapshot, &mut VaultSnapshot) -> Result<(), DomainError>,
    ) -> Result<VaultSnapshot, DomainError> {
        let desktop = self.is_desktop_backup(path);
        if !desktop && (self.shares_desktop() || path.parent() != Some(self.backups_dir().as_path())) {
            return Err(DomainError::Storage("Unknown local backup source".into()));
        }
        self.restore_from(protection_key, Some(retention), versions, collect, prepare, |current| {
            if let Some(data) = &self.desktop {
                if data.protection_available(true) == Some(false) {
                    return Err(DomainError::SecretStore("Unlock the profile's secure storage before restoring.".into()));
                }
                return data.read_payload(path, expected, current);
            }
            let raw = backup_codec::read(path)?;
            backup_codec::verify(expected, backup_codec::digest(&raw))?;
            let mut payload = decode_backup(&raw, path, source_key)?.payload;
            crate::models::repair_duplicate_note_ids(&mut payload.notes);
            Ok(payload)
        })
    }

    pub(super) fn restore_from(
        &self,
        protection_key: impl FnOnce() -> Result<BackupKey, DomainError>,
        prune_to: Option<usize>,
        versions: BackupVersions,
        collect: impl FnOnce(&mut SyncPayload) -> Result<(), DomainError>,
        prepare: impl FnOnce(&VaultSnapshot, &mut VaultSnapshot) -> Result<(), DomainError>,
        read: impl FnOnce(&SyncPayload) -> Result<SyncPayload, DomainError>,
    ) -> Result<VaultSnapshot, DomainError> {
        let _guard = self.write_lock()?;
        let mut latest = self.load_snapshot()?;
        self.attach_chats(&mut latest.payload)?;
        let payload = read(&latest.payload)?;
        // The reference restores vault data, not command logs, completion
        // history, device import markers or pending credential cleanup.
        let mut candidate = latest.clone();
        // The live projection can re-encode a preference (e.g. 19 as 19.0).
        // Keep the original representation to recognize a post-commit retry.
        #[cfg(any(windows, target_os = "linux"))]
        let original_preferences = (candidate.payload.settings.take(), candidate.payload.raw_settings_json.take());
        candidate.payload = payload;
        collect(&mut latest.payload)?;
        // Provisioning a first backup key writes to the destination credential store.
        let key = (!self.shares_desktop()).then(protection_key).transpose()?;
        let protected = self.backup_locked(&latest, "before_restore", key.as_ref(), versions)?;
        prepare(&latest, &mut candidate)?;
        let candidate = self.commit_restored(candidate)?;
        // A failed commit must not remove the user's chosen source, even at retention 1.
        if let (Some(path), Some(retention)) = (protected.as_deref(), prune_to) {
            // A repeated confirmation must not evict the last distinct revision.
            // A shared Mac profile can contain more than the local projection.
            #[cfg(not(target_os = "macos"))]
            if candidate.payload == latest.payload {
                return Ok(candidate);
            }
            #[cfg(any(windows, target_os = "linux"))]
            {
                (latest.payload.settings, latest.payload.raw_settings_json) = original_preferences;
                if candidate.payload == latest.payload {
                    return Ok(candidate);
                }
            }
            let _ = self.prune_locked(retention, Some(path));
        }
        Ok(candidate)
    }

    pub(super) fn commit_restored(
        &self,
        mut candidate: VaultSnapshot,
    ) -> Result<VaultSnapshot, DomainError> {
        candidate.payload.record_populated_collections();
        if candidate.payload.raw_settings_json.is_some() || candidate.payload.settings.is_some() {
            candidate.local_restore_id = Some(Uuid::new_v4().to_string());
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if let Some(data) = &self.desktop {
            data.restore_snapshot(&mut candidate)?;
        } else {
            self.write_snapshot(&candidate)?;
        }
        #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
        self.write_snapshot(&candidate)?;
        Ok(candidate)
    }

    pub(super) fn backup_locked(
        &self,
        snapshot: &VaultSnapshot,
        label: &str,
        key: Option<&BackupKey>,
        versions: BackupVersions,
    ) -> Result<Option<PathBuf>, DomainError> {
        if !self.shares_desktop() { self.check_backup_key(key)?; }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        let full = self
            .desktop
            .as_ref()
            .map(|data| data.backup_snapshot(snapshot))
            .transpose()?;
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        let snapshot = full.as_ref().unwrap_or(snapshot);
        // Trust records are local-only but covered by Electron's backup guard.
        if snapshot.payload.known_hosts.is_empty() && !snapshot.payload.has_meaningful_cloud_data()
        {
            return Ok(None);
        }
        let fingerprint = payload_fingerprint(&snapshot.payload)?;
        if let Some(data) = &self.desktop {
            if let Some(newest) = self.list_backups()?.first() {
                if let Ok(previous) = data.read_backup_payload(&newest.path, Some(newest.file_digest)) {
                    if payload_fingerprint(&previous)? == fingerprint {
                        return Ok(Some(newest.path.clone()));
                    }
                }
            }
            return data.write_backup(&snapshot.payload, label, versions, fingerprint).map(Some);
        }
        let key = key.ok_or_else(|| DomainError::SecretStore("Missing backup key".into()))?;
        if let Some(newest) = self.list_backups()?.first() {
            let previous = self.read_backup(&newest.path, key)?;
            if payload_fingerprint(&previous.payload)? == fingerprint {
                return Ok(Some(newest.path.clone()));
            }
        }
        let backups_dir = self.backups_dir();
        fs::create_dir_all(&backups_dir).map_err(|e| {
            DomainError::Storage(format!("create backups dir {}: {e}", backups_dir.display()))
        })?;
        let safe_label: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let mut ts = Utc::now().timestamp_millis();
        let mut backup_path =
            backups_dir.join(format!("{BACKUP_FILE_PREFIX}{ts}-{safe_label}.json"));
        while backup_path.exists() {
            ts += 1;
            backup_path = backups_dir.join(format!("{BACKUP_FILE_PREFIX}{ts}-{safe_label}.json"));
        }
        Self::write_atomic(&backup_path, &encode_backup(snapshot, key, versions)?)?;
        Ok(Some(backup_path))
    }

    pub(super) fn prune_locked(
        &self,
        keep: usize,
        protected: Option<&Path>,
    ) -> Result<usize, DomainError> {
        let mut entries = self.list_backups()?;
        if self.shares_desktop() && entries.len() > keep.max(1) {
            self.check_backup_key(None)?;
        }
        if let Some(path) = protected {
            // A clock adjustment or a file from the future can change timestamp order.
            entries.sort_by_key(|entry| entry.path != path);
        }
        let mut deleted = 0;
        for entry in entries.into_iter().skip(keep.max(1)) {
            if fs::remove_file(&entry.path).is_ok() {
                deleted += 1;
            }
        }
        Ok(deleted)
    }
}

#[cfg(test)]
#[path = "backup_transaction_tests.rs"]
mod backup_transaction_tests;
