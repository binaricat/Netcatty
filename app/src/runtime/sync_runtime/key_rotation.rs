//! Stage every recovery copy under a new key before committing the key configuration.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{fs::File, io::Write};
use uuid::Uuid;

fn storage(error: std::io::Error) -> DomainError {
    DomainError::Storage(format!("sync storage: {error}"))
}

impl SyncRuntime {
    fn checkpoint_dir(&self) -> PathBuf {
        self.checkpoint_generation
            .map(|id| self.state.checkpoints_dir.join(format!("checkpoints-{id}")))
            .unwrap_or_else(|| self.state.checkpoints_dir.clone())
    }

    // A revision check alone leaves a gap between encryption and the remote write.
    // Never wait on network I/O while holding the sync-state persistence lock.
    pub(super) fn publication_guard(&self) -> Result<File, DomainError> {
        if self.state.checkpoints_dir.as_os_str().is_empty() {
            return Err(DomainError::Storage("The vault is unavailable".into()));
        }
        let file = File::options().read(true).write(true).create(true).truncate(false)
            .open(self.state.checkpoints_dir.join("sync-publication.lock")).map_err(storage)?;
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => DomainError::SyncBlocked(
                "Another window is uploading or restoring. Wait for it to finish and retry.".into()),
            std::fs::TryLockError::Error(error) => storage(error),
        })?;
        self.assert_saved_config(self.state.master_key_config.as_ref())?;
        Ok(file)
    }

    pub(super) fn state_lock(&self) -> Result<File, DomainError> {
        if self.state.checkpoints_dir.as_os_str().is_empty() {
            return Err(DomainError::Storage("The vault is unavailable".into()));
        }
        fs::create_dir_all(&self.state.checkpoints_dir).map_err(storage)?;
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.state.checkpoints_dir.join("sync-state.lock"))
            .map_err(storage)?;
        file.lock().map_err(storage)?;
        Ok(file)
    }

    pub(super) fn assert_saved_config(
        &self,
        expected: Option<&MasterKeyConfig>,
    ) -> Result<(), DomainError> {
        if self.checkpoint_unreadable {
            return Err(DomainError::SyncBlocked("The sync checkpoint is unreadable; original data was kept.".into()));
        }
        let path = Self::state_file_path(&self.state.checkpoints_dir);
        let actual = match fs::read(path) {
            Ok(bytes) => {
                let saved=serde_json::from_slice::<PersistedSyncRuntimeState>(&bytes)
                    .map_err(|_| {
                        DomainError::Storage(
                            "Saved sync settings could not be read; original data was kept.".into(),
                        )
                    })?;
                if saved.revision!=self.revision.load(std::sync::atomic::Ordering::Relaxed){return Err(DomainError::SyncBlocked("Sync data changed in another process. Reopen sync settings.".into()));}
                saved.master_key_config
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(storage(e)),
        };
        let actual=match self.desktop(){Some(sync)=>sync.master()?,None=>actual};
        if actual.as_ref() != expected {
            return Err(DomainError::SyncBlocked(
                "The master key changed in another window. Reopen sync settings.".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn validate_key(&self, key: &DerivedMasterKey) -> Result<(), DomainError> {
        if self.state.security_state == SecurityState::Locked {
            return Err(DomainError::SyncBlocked("Unlock sync before using the master key.".into()));
        }
        self.assert_saved_config(self.state.master_key_config.as_ref())?;
        if self
            .state
            .master_key_config
            .as_ref()
            .is_some_and(|cfg| self.crypto.verification_hash(key) != cfg.verification_hash)
        {
            return Err(DomainError::DecryptionFailed);
        }
        Ok(())
    }

    pub(super) fn write_checkpoint(&self, cp: &RecoveryCheckpoint) -> Result<PathBuf, DomainError> {
        let _lock = self.state_lock()?;
        self.assert_saved_config(self.state.master_key_config.as_ref())?;
        let dir = self.checkpoint_dir();
        fs::create_dir_all(&dir).map_err(storage)?;
        let path = dir.join(format!("checkpoint-{}.bin", cp.created_at));
        atomic_file(&path, &cp.encrypted_gzip_blob)?;
        Ok(path)
    }

    pub fn rotate_master_key(
        &mut self,
        old_password: &str,
        new_password: &str,
    ) -> Result<DerivedMasterKey, DomainError> {
        self.rotate_with_remote_files(old_password, new_password, &[])
    }

    pub(super) fn rotate_with_remote_files(
        &mut self,
        old_password: &str,
        new_password: &str,
        originals: &[(String, SyncedFile)],
    ) -> Result<DerivedMasterKey, DomainError> {
        let hydrated: Vec<(String, SyncedFile, serde_json::Value)> = originals
            .iter()
            .map(|(id, file)| {
                let doc = self.crypto.decrypt_cloud_document(file, old_password)?;
                Ok((id.clone(), file.clone(), doc))
            })
            .collect::<Result<_, DomainError>>()?;
        self.rotate_with_hydrated_remote_files(old_password, new_password, &hydrated)
    }

    pub(super) fn rotate_with_hydrated_remote_files(
        &mut self,
        old_password: &str,
        new_password: &str,
        originals: &[(String, SyncedFile, serde_json::Value)],
    ) -> Result<DerivedMasterKey, DomainError> {
        if !self.pending_key_updates.is_empty() {
            return Err(DomainError::SyncBlocked(
                "Finish syncing the previous master key change before changing it again.".into(),
            ));
        }
        if new_password.encode_utf16().count() < 8 {
            return Err(DomainError::Validation(
                "New master key must be at least 8 characters".into(),
            ));
        }
        let _lock = self.state_lock()?;
        let config = self
            .state
            .master_key_config
            .as_ref()
            .ok_or_else(|| DomainError::Validation("Configure a master key first".into()))?;
        self.assert_saved_config(Some(config))?;
        let salt = STANDARD
            .decode(&config.salt)
            .ok()
            .and_then(|s| s.try_into().ok())
            .ok_or(DomainError::DecryptionFailed)?;
        let old = self.crypto.derive_key(
            old_password,
            &salt,
            config
                .kdf_iterations
                .unwrap_or(SyncConstants::PBKDF2_ITERATIONS),
        )?;
        if self.crypto.verification_hash(&old) != config.verification_hash {
            return Err(DomainError::DecryptionFailed);
        }
        let next_salt = WebCryptoCompatibleCrypto::random_salt();
        let next =
            self.crypto
                .derive_key(new_password, &next_salt, SyncConstants::PBKDF2_ITERATIONS)?;
        let rotate = |blob: &[u8]| {
            let bytes = WebCryptoCompatibleCrypto::decrypt_gzip_blob(blob, &old.raw_key)?;
            WebCryptoCompatibleCrypto::encrypt_gzip_blob(&bytes, &next.raw_key)
        };
        let new_replica_store=self.encrypted_replica_store.as_deref().map(rotate).transpose()?;
        let new_base = match &self.encrypted_base {
            Some(blob) => Some(rotate(blob)?),
            None => self
                .state
                .last_synced_base
                .as_ref()
                .map(|b| Self::encrypt_base(b, &next))
                .transpose()?,
        };
        let new_base_snapshots = self
            .encrypted_base_snapshots
            .iter()
            .map(|blob| rotate(blob))
            .collect::<Result<Vec<_>, _>>()?;
        let changes = self.prepare_remote_key_updates(originals, &next)?;
        let source = self.checkpoint_dir();
        let id = Uuid::new_v4();
        let dest = self.state.checkpoints_dir.join(format!("checkpoints-{id}"));
        fs::create_dir(&dest).map_err(storage)?;
        let mut old_paths = Vec::new();
        let result = (|| {
            for item in fs::read_dir(&source).map_err(storage)? {
                let item = item.map_err(storage)?;
                let name = item.file_name();
                let Some(time) = name
                    .to_str()
                    .and_then(|s| s.strip_prefix("checkpoint-"))
                    .and_then(|s| s.strip_suffix(".bin"))
                else {
                    continue;
                };
                if time.parse::<i64>().is_err() {
                    continue;
                }
                if !item.file_type().map_err(storage)?.is_file() {
                    return Err(DomainError::Storage("Invalid recovery checkpoint".into()));
                }
                let rotated = rotate(&fs::read(item.path()).map_err(storage)?)?;
                atomic_file(&dest.join(name), &rotated)?;
                old_paths.push(item.path());
            }
            sync_directory(&dest)?;
            self.rekey_desktop_replica(&old,&next)?;
            let previous_replica_store=std::mem::replace(&mut self.encrypted_replica_store,new_replica_store);
            let previous_base = std::mem::replace(&mut self.encrypted_base, new_base);
            let previous_snapshots = std::mem::replace(&mut self.encrypted_base_snapshots, new_base_snapshots);
            let previous_generation = self.checkpoint_generation.replace(id);
            let previous_hash = self.state.last_content_hash.take();
            let previous_config = self.state.master_key_config.replace(MasterKeyConfig {
                verification_hash: self.crypto.verification_hash(&next),
                salt: STANDARD.encode(next_salt),
                kdf: "PBKDF2".into(),
                kdf_iterations: Some(next.iterations),
                created_at: Utc::now().timestamp_millis(),
            });
            self.pending_key_updates = changes;
            if let Err(e) = self.persist_state_locked() {
                self.pending_key_updates.clear();
                self.encrypted_base = previous_base;
                self.encrypted_base_snapshots = previous_snapshots;
                self.encrypted_replica_store=previous_replica_store;
                self.checkpoint_generation = previous_generation;
                self.state.master_key_config = previous_config;
                self.state.last_content_hash = previous_hash;
                self.rekey_desktop_replica(&next,&old)?;
                return Err(e);
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = fs::remove_dir_all(dest);
            return Err(e);
        }
        // Old-format checkpoints may share the root with settings and user exports.
        for path in old_paths {
            let _ = fs::remove_file(path);
        }
        if source != self.state.checkpoints_dir {
            let _ = fs::remove_dir(source);
        }
        self.bump_security_generation();
        self.state.security_state = SecurityState::Unlocked;
        self.unlocked = Some((next.clone(), zeroize::Zeroizing::new(new_password.to_owned())));
        self.remember_locked(new_password);
        Ok(next)
    }
}

fn sync_directory(_path: &Path) -> Result<(), DomainError> {
    #[cfg(unix)]
    File::open(_path)
        .and_then(|f| f.sync_all())
        .map_err(storage)?;
    Ok(())
}

pub(super) fn atomic_file(path: &Path, bytes: &[u8]) -> Result<(), DomainError> {
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = (|| {
        let mut f = File::options()
            .create_new(true)
            .write(true)
            .open(&tmp)
            .map_err(storage)?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(storage)?;
        drop(f);
        fs::rename(&tmp, path).map_err(storage)?;
        // After a successful rename the replacement is visible. A directory-
        // flush failure must never roll the live manifest back independently.
        if let Some(dir) = path.parent() {
            let _ = sync_directory(dir);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_preserves_baseline_and_all_checkpoints_and_rejects_stale_writes() {
        let dir = std::env::temp_dir().join(format!("nct-sync-rotate-{}", Uuid::new_v4()));
        let mut runtime = SyncRuntime::new(dir.clone());
        let old = runtime.unlock_master_key("old test password").unwrap();
        let mut payload = SyncPayload::default();
        payload.custom_groups.push("original テスト".into());
        runtime.state.last_synced_base = Some(payload.clone());
        runtime.encrypted_base = Some(SyncRuntime::encrypt_base(&payload, &old).unwrap());
        runtime.persist_state().unwrap();
        let cp = create_recovery_checkpoint(&payload, &old.raw_key, 1).unwrap();
        runtime.persist_checkpoint_file(&cp).unwrap();
        let mut later = payload.clone();
        later.custom_groups.push("second".into());
        runtime
            .persist_checkpoint_file(&create_recovery_checkpoint(&later, &old.raw_key, 2).unwrap())
            .unwrap();
        let export = dir.join("manual.ncvault.json");
        runtime
            .export_encrypted_local_backup(&later, &old, &export)
            .unwrap();
        let exported = fs::read(&export).unwrap();
        let manifest = SyncRuntime::state_file_path(&dir);
        let before = fs::read(&manifest).unwrap();
        let mut stale = SyncRuntime::new(dir.clone());
        stale.unlock_master_key("old test password").unwrap();
        assert!(runtime
            .rotate_master_key("wrong password", "new test password")
            .is_err());
        assert_eq!(fs::read(&manifest).unwrap(), before);
        // Abort a rotation after encountering a damaged recovery copy.
        let damaged = dir.join("checkpoint-3.bin");
        fs::write(&damaged, b"broken fixture").unwrap();
        assert!(runtime
            .rotate_master_key("old test password", "new test password")
            .is_err());
        assert_eq!(fs::read(&manifest).unwrap(), before);
        assert_eq!(runtime.restore_checkpoint(&cp, &old).unwrap(), payload);
        assert_eq!(
            fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_type().unwrap().is_dir())
                .count(),
            0
        );
        fs::remove_file(damaged).unwrap();
        let next = runtime
            .rotate_master_key("old test password", "new test password")
            .unwrap();
        assert!(runtime.validate_key(&old).is_err());
        assert!(stale.persist_state().is_err());
        assert!(stale.persist_checkpoint_file(&cp).is_err());
        let mut fresh = SyncRuntime::new(dir.clone());
        assert!(fresh.unlock_master_key("old test password").is_err());
        fresh.unlock_master_key("new test password").unwrap();
        assert_eq!(fresh.state.last_synced_base.as_ref(), Some(&payload));
        assert_ne!(next.salt, old.salt);
        for (n, expected) in [(1, &payload), (2, &later)] {
            assert!(!dir.join(format!("checkpoint-{n}.bin")).exists());
            let bytes =
                fs::read(fresh.checkpoint_dir().join(format!("checkpoint-{n}.bin"))).unwrap();
            assert!(WebCryptoCompatibleCrypto::decrypt_gzip_blob(&bytes, &old.raw_key).is_err());
            let raw = WebCryptoCompatibleCrypto::decrypt_gzip_blob(&bytes, &next.raw_key).unwrap();
            assert_eq!(
                &serde_json::from_slice::<SyncPayload>(&raw).unwrap(),
                expected
            );
        }
        assert_eq!(fs::read(export).unwrap(), exported);
        fs::remove_dir_all(dir).unwrap();
    }
}
