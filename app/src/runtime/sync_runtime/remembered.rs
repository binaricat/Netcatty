//! Device-only memory for the sync master password. Never include it in sync
//! state, a vault export, or a cloud payload.
use super::*;
use netcatty_domain::storage::ProfileSecrets;
use zeroize::Zeroizing;

const SLOT: &str = "master-password-v1";

pub(crate) struct RememberedSession {
    // Keep other processes from rotating or forgetting the key before commit.
    _lock: fs::File,
    key: DerivedMasterKey,
    password: Zeroizing<String>,
    base: Option<SyncPayload>,
}

impl SyncRuntime {
    pub(super) fn attach_profile_store(&mut self) {
        // Preview, test and explicitly selected offline directories must never
        // open or create credentials in the live user's profile.
        if !cfg!(any(test, feature = "ui-tests"))
            && netcatty_domain::profile_directory::profile_directory()
                .is_some_and(|root| root.join("checkpoints") == self.state.checkpoints_dir)
        {
            self.remembered = Some(match self.desktop() {
                Some(store) => Arc::new(store),
                None => Arc::new(ProfileSecrets::current("sync-unlock")),
            });
        }
    }

    pub(super) fn remember_locked(&self, password: &str) {
        if let Some(store) = &self.remembered {
            // A disabled/denied keychain must not prevent a manual unlock.
            if store.set_secret(SLOT, password).is_err() {
                let _ = store.delete_secret(SLOT);
            }
        }
    }

    pub(super) fn forget_locked(&self) -> Result<(), DomainError> {
        if let Some(store) = &self.remembered {
            store.delete_secret(SLOT)?;
        }
        Ok(())
    }

    pub(crate) fn can_restore_session(&self) -> bool {
        self.remembered.is_some()
            && self.state.security_state == SecurityState::Locked
            && self.security_generation() == 0
            && self.state.master_key_config.is_some()
    }

    // The caller holds the runtime mutex through the final app-lock check.
    // Never call unlock_master_key here: it can create a new configuration.
    pub(crate) fn prepare_session(&self) -> Option<RememberedSession> {
        if !self.can_restore_session() {
            return None;
        }
        let config = self.state.master_key_config.as_ref()?;
        let lock = self.state_lock().ok()?;
        self.assert_saved_config(Some(config)).ok()?;
        let store = self.remembered.as_ref()?;
        let password = Zeroizing::new(store.get_secret(SLOT).ok()??);
        let Some(key) = self.crypto.unlock_master_key_config(&password, config) else {
            let _ = store.delete_secret(SLOT);
            return None;
        };
        let base = match &self.encrypted_base {
            Some(blob) => {
                let bytes = Zeroizing::new(
                    WebCryptoCompatibleCrypto::decrypt_gzip_blob(blob, &key.raw_key).ok()?,
                );
                Some(serde_json::from_slice(&bytes).ok()?)
            }
            // Upgrading a legacy plaintext baseline requires an explicit unlock.
            None if self.state.last_synced_base.is_some() => return None,
            None => None,
        };
        Some(RememberedSession {
            _lock: lock,
            key,
            password,
            base,
        })
    }

    pub(crate) fn restore_session(&mut self, candidate: RememberedSession) {
        if !self.can_restore_session() {
            return;
        }
        self.state.last_synced_base = candidate.base;
        self.restore_pending_webdav_timestamp(&candidate.password);
        self.bump_security_generation();
        self.state.security_state = SecurityState::Unlocked;
        self.unlocked = Some((candidate.key, candidate.password));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::storage::{Device, MemorySecretStore, SecretStore};

    fn open(root: &Path, keychain: Arc<dyn SecretStore>) -> SyncRuntime {
        let mut rt = SyncRuntime::new(root.join("checkpoints"));
        let device = Device::new(root.to_owned(), keychain);
        rt.remembered = Some(Arc::new(ProfileSecrets::new(device, "sync-unlock")));
        rt
    }

    #[test]
    fn reopen_verifies_key_and_restores_encrypted_base_until_explicit_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let system = Arc::new(MemorySecretStore::default());
        let pass = "synthetic session password";
        let mut first = open(root, system.clone());
        assert!(first.prepare_session().is_none());
        let key = first.unlock_master_key(pass).unwrap();
        let mut base = SyncPayload::default();
        base.custom_groups.push("group".into());
        first.state.last_synced_base = Some(base.clone());
        first.unlock_sync_base(&key).unwrap();
        drop(first);
        for path in fs::read_dir(root.join("credentials")).unwrap() {
            let raw = fs::read_to_string(path.unwrap().path()).unwrap();
            assert!(raw.starts_with("enc:gpui:v1:") && !raw.contains(pass));
        }
        let state =
            fs::read_to_string(SyncRuntime::state_file_path(&root.join("checkpoints"))).unwrap();
        assert!(!state.contains(pass));
        let unavailable = open(root, Arc::new(MemorySecretStore::default()));
        assert!(unavailable.prepare_session().is_none());
        let mut next = open(root, system.clone());
        let pending = next.prepare_session().unwrap();
        assert!(next.unlocked_credentials().is_none());
        next.restore_session(pending);
        assert_eq!(next.state.last_synced_base, Some(base));
        assert!(next.unlocked_credentials().is_some());
        let mut other = open(root, system.clone());
        other.set_device_name("Another process").unwrap();
        assert!(
            next.assert_saved_config(next.state.master_key_config.as_ref())
                .is_err()
        );
        assert!(next.lock_master_key());
        assert!(!next.can_restore_session());
        assert!(open(root, system).prepare_session().is_none());
    }

    #[test]
    fn rotation_replaces_memory_and_rejects_stale_or_mismatched_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let system = Arc::new(MemorySecretStore::default());
        let old = "old fixture password";
        let new = "new fixture password";
        let mut first = open(root, system.clone());
        first.unlock_master_key(old).unwrap();
        let prior = open(root, system.clone());
        first.rotate_master_key(old, new).unwrap();
        assert!(prior.prepare_session().is_none());
        let mut next = open(root, system.clone());
        let pending = next.prepare_session().unwrap();
        next.restore_session(pending);
        assert!(next.unlocked_credentials().is_some_and(|(_, p)| *p == new));
        next.remembered
            .as_ref()
            .unwrap()
            .set_secret(SLOT, old)
            .unwrap();
        let wrong = open(root, system);
        assert!(wrong.prepare_session().is_none());
        assert!(wrong.unlocked_credentials().is_none());
        assert!(
            wrong
                .remembered
                .as_ref()
                .unwrap()
                .get_secret(SLOT)
                .unwrap()
                .is_none()
        );
    }
}
