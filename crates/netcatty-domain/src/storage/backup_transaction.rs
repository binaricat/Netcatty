//! The backup protecting a restore must describe the same revision that is replaced.
use super::*;

impl FileVaultStore {
    pub fn backups_dir(&self) -> PathBuf {
        self.root_dir.join(BACKUPS_DIR_NAME)
    }

    /// A well-formed slot can belong to a sibling profile. Verify every copy
    /// that retention could remove, including those behind a readable newest one.
    /// History listing skips oversized entries, so check the directory itself.
    pub fn check_backup_key(&self, key: Option<&BackupKey>) -> Result<(), DomainError> {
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

    /// Only the history view includes Electron backups. Retention, deduplication
    /// and automated credential recovery must stay within the native directory.
    pub fn backup_history(&self) -> Result<Vec<VaultBackupInfo>, DomainError> {
        let items = self.list_backups()?;
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(data) = self.electron_history() {
            let mut items = items;
            data.add_backups(&mut items);
            return Ok(items);
        }
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            let mut items = items;
            data.add_backups(&mut items);
            return Ok(items);
        }
        Ok(items)
    }

    pub fn is_desktop_backup(&self, path: &Path) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.desktop
                .as_ref()
                .is_some_and(|data| data.owns_backup(path))
        }
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.electron_history()
                .is_some_and(|data| data.owns_backup(path))
        }
        #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
        {
            let _ = path;
            false
        }
    }

    /// Capture preferences alongside the latest saved collections. Do not
    /// publish the projection back into the live vault on backup creation.
    pub fn create_backup_with_settings(
        &self,
        label: &str,
        retention: usize,
        key: &BackupKey,
        versions: BackupVersions,
        collect: impl FnOnce(&mut SyncPayload) -> Result<(), DomainError>,
    ) -> Result<Option<PathBuf>, DomainError> {
        let _guard = self.write_lock()?;
        let mut latest = self.load_snapshot()?;
        collect(&mut latest.payload)?;
        let written = self.backup_locked(&mut latest, label, key, versions)?;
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
        if !desktop && path.parent() != Some(self.backups_dir().as_path()) {
            return Err(DomainError::Storage("Unknown local backup source".into()));
        }
        // An Electron restore can rewrite shared credentials and preferences outside
        // the local projection. Capture every distinct pre-image, but defer pruning
        // to a native backup or an explicit retention action. A retry is not proof
        // that the user has another usable copy of the original data.
        let prune_to = (!desktop).then_some(retention);
        #[cfg(any(windows, target_os = "linux"))]
        let protection_key = || {
            let key = protection_key()?;
            if desktop {
                let device = self.device.as_ref().ok_or_else(|| DomainError::SecretStore("Unlock the destination vault.".into()))?;
                if ProfileSecrets::new(device.clone(), "vault").protection_available(true) != Some(true) {
                    return Err(DomainError::SecretStore("Cannot reopen the destination key. Unlock the system keyring and retry.".into()));
                }
            }
            Ok(key)
        };
        self.restore_from(protection_key, prune_to, versions, collect, prepare, |current| {
            let native = || {
                let raw = backup_codec::read(path)?;
                backup_codec::verify(expected, backup_codec::digest(&raw))?;
                let mut payload = decode_backup(&raw, path, source_key)?.payload;
                crate::models::repair_duplicate_note_ids(&mut payload.notes);
                Ok::<_, DomainError>(payload)
            };
            #[cfg(target_os = "macos")]
            let payload = match self.desktop.as_ref().filter(|d| d.owns_backup(path)) {
                Some(data) => data.read_payload(path, expected, current)?,
                None => native()?,
            };
            #[cfg(any(windows, target_os = "linux"))]
            let payload = match self.electron_history().filter(|d| d.owns_backup(path)) {
                Some(data) => data.read_payload(self, path, expected, current)?,
                None => native()?,
            };
            #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
            let payload = native()?;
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
        let key = protection_key()?;
        let protected = self.backup_locked(&mut latest, "before_restore", &key, versions)?;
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
        #[cfg(target_os = "macos")]
        if let Some(data) = &self.desktop {
            data.restore_snapshot(self, &mut candidate)?;
        } else {
            self.write_snapshot(&candidate)?;
        }
        #[cfg(not(target_os = "macos"))]
        self.write_snapshot(&candidate)?;
        Ok(candidate)
    }

    pub(super) fn backup_locked(
        &self,
        snapshot: &mut VaultSnapshot,
        label: &str,
        key: &BackupKey,
        versions: BackupVersions,
    ) -> Result<Option<PathBuf>, DomainError> {
        self.check_backup_key(Some(key))?;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(rows) = &mut snapshot.payload.ai_sessions {
            let mut budget = 128 << 20;
            for row in rows {
                self.expand_chat_files(row, &mut budget)?;
            }
        }
        #[cfg(target_os = "macos")]
        let full = self
            .desktop
            .as_ref()
            .map(|data| data.backup_snapshot(snapshot))
            .transpose()?;
        #[cfg(target_os = "macos")]
        let snapshot = full.as_ref().unwrap_or(snapshot);
        // Trust records are local-only but covered by Electron's backup guard.
        if snapshot.payload.known_hosts.is_empty() && !snapshot.payload.has_meaningful_cloud_data()
        {
            return Ok(None);
        }
        let fingerprint = payload_fingerprint(&snapshot.payload)?;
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
