//! Device-only memory for the sync master password. Never include it in sync
//! state, a vault export, or a cloud payload.
use super::*;
use crate::runtime::{
    cloud_connections, settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime,
};
use netcatty_domain::storage::{DesktopSync, ProfileSecrets};
use zeroize::Zeroizing;

const SLOT: &str = "master-password-v1";

pub(crate) struct RememberedSession {
    // Keep other processes from rotating or forgetting the key before commit.
    _lock: fs::File,
    key: DerivedMasterKey,
    password: Zeroizing<String>,
    base: Option<SyncPayload>,
    desktop: Option<DesktopSync>,
}

impl SyncRuntime {
    pub(super) fn attach_profile_store(&mut self) {
        // Preview, test and explicitly selected offline directories must never
        // open or create credentials in the live user's profile.
        if !cfg!(any(test, feature = "ui-tests"))
            && netcatty_domain::profile_directory::profile_directory()
                .is_some_and(|root| root.join("checkpoints") == self.state.checkpoints_dir)
        {
            self.remembered = Some(Arc::new(ProfileSecrets::current("sync-unlock")));
            self.desktop_pending = self.state.master_key_config.is_none();
        }
    }

    pub(crate) fn prepare_desktop(
        &mut self,
        hosts: &[String],
    ) -> Result<Option<RememberedSession>, DomainError> {
        let root = self
            .state
            .checkpoints_dir
            .parent()
            .ok_or(DomainError::DecryptionFailed)?;
        let mut settings = SettingsRuntime::open_in_dir(root.into())?;
        let handoff = Self::read_desktop(&settings, hosts, true)?;
        self.adopt_desktop(&mut settings, handoff)
    }

    fn read_desktop(
        settings: &SettingsRuntime,
        hosts: &[String],
        credentials: bool,
    ) -> Result<Option<DesktopSync>, DomainError> {
        let verifier = settings
            .app_lock_verifier()
            .filter(|_| settings.is_app_lock_configured())
            .cloned();
        let source = settings.local_ui("desktopSyncSource");
        let receipts = serde_json::json!({
            "oauth": settings.local_ui::<serde_json::Value>("desktopOAuthSources"),
            "webdav": settings.local_ui::<serde_json::Value>("desktopWebDavSource"),
            "drafts": settings.local_ui::<serde_json::Value>("desktopSyncDrafts"),
        });
        DesktopSync::load(
            settings.root_dir(),
            verifier.as_ref(),
            source,
            &receipts,
            hosts,
            credentials,
        )
    }

    fn adopt_desktop(
        &mut self,
        settings: &mut SettingsRuntime,
        handoff: Option<DesktopSync>,
    ) -> Result<Option<RememberedSession>, DomainError> {
        if !self.desktop_pending || self.state.master_key_config.is_some() {
            return Ok(None);
        }
        let lock = self.state_lock()?;
        if let Err(error) = self.assert_saved_config(None) {
            // Another process may have configured sync while we read the desktop
            // profile. Adopt its complete locked replica, never the stale password.
            let Some(mut saved) = Self::load_existing(self.state.checkpoints_dir.clone())
                .filter(|rt| rt.state.master_key_config.is_some())
            else {
                return Err(error);
            };
            saved.remembered = self.remembered.take();
            saved.include_chat_history = self.include_chat_history;
            saved.plugin_host = std::mem::take(&mut self.plugin_host);
            saved.schedule = std::mem::take(&mut self.schedule);
            std::mem::swap(
                &mut saved.security_generation,
                &mut self.security_generation,
            );
            *self = saved;
            return Ok(None);
        }
        let Some(mut handoff) = handoff else {
            self.desktop_pending = false;
            return Ok(None);
        };
        // Never pair an inherited verifier with a native replica or active sign-in.
        if self.state.local_version != 0
            || self.state.last_synced_base.is_some()
            || self.encrypted_base.is_some()
            || self.encrypted_replica_store.is_some()
            || self.awaiting_download.is_some()
            || !self.remote_anchors.is_empty()
        {
            return Err(DomainError::DecryptionFailed);
        }
        let mut import = false;
        settings.try_update_envelope(|env| {
            if env
                .local_ui
                .get("cloudProviderConnections")
                .is_some_and(|v| !v.as_object().is_some_and(|m| m.is_empty()))
            {
                return Err(DomainError::DecryptionFailed);
            }
            // Even an empty roster can be the result of a deliberate disconnect.
            if !env.local_ui.contains_key("cloudProviderConnections")
                && !env.local_ui.contains_key("desktopSyncDrafts")
            {
                import = true;
            }
            env.local_ui
                .entry("desktopSyncDrafts".into())
                .or_insert_with(|| handoff.drafts.clone());
            let extras = &mut env.settings.extras;
            if !extras.contains_key("syncConfig") {
                let prefs = extras
                    .entry("syncPrefs".into())
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(map) = prefs.as_object_mut() {
                    for (key, value) in handoff.preferences.as_object().into_iter().flatten() {
                        // Chat consent is applied only after password and lock verification.
                        if key == "chatHistory"
                            || (key == "autoSyncEnabled" && map.contains_key("autoSync"))
                        {
                            continue;
                        }
                        map.entry(key.clone()).or_insert_with(|| value.clone());
                    }
                }
            }
            Ok(())
        })?;
        if let Some(strategy) = settings
            .settings()
            .extras
            .get("syncPrefs")
            .and_then(|p| p["syncStrategy"].as_str())
        {
            self.state.strategy =
                netcatty_domain::sync::normalize_cloud_sync_strategy(Some(strategy));
        }
        self.state.master_key_config = Some(handoff.config.clone());
        // Fence legacy uploads before committing the verifier, even if the
        // password is unavailable or the app locks before publication.
        self.pending_desktop_replica = handoff.replica.take();
        if let Err(error) = self.persist_state_locked() {
            self.state.master_key_config = None;
            self.pending_desktop_replica = None;
            return Err(error);
        }
        self.desktop_pending = false;
        self.state.security_state = SecurityState::Locked;
        let Some(password) = handoff.password.clone() else {
            return Ok(None);
        };
        let Some(key) = self
            .crypto
            .unlock_master_key_config(&password, &handoff.config)
        else {
            return Ok(None);
        };
        // One handoff only. Explicit native lock/forget must survive restart even
        // though the original Electron password file is intentionally untouched.
        if let Some(store) = &self.remembered {
            if matches!(store.get_secret(SLOT), Ok(None)) {
                let _ = store.set_secret(SLOT, &password);
            }
        }
        Ok(Some(RememberedSession {
            _lock: lock,
            key,
            password,
            base: None,
            desktop: import.then_some(handoff),
        }))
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

    // RC3 saved the verifier and drafts independently of the provider roster.
    // A later connection or disconnect suppresses credential reads, not CRDT.
    pub(super) fn previous_desktop(&self, hosts: &[String], password: Option<&str>) -> Option<DesktopSync> {
        if self.remembered.is_none() || self.awaiting_download.is_some() || self.state.local_version != 0
            || !self.remote_anchors.is_empty() || self.encrypted_base.is_some()
        {
            return None;
        }
        let root = self.state.checkpoints_dir.parent()?;
        let settings = SettingsRuntime::open_in_dir(root.into()).ok()?;
        settings.local_ui::<serde_json::Value>("desktopSyncDrafts")?;
        let credentials = password.is_some()
            && settings.local_ui::<bool>("desktopConnectionsChecked") != Some(true)
            && settings.local_ui::<serde_json::Value>("cloudProviderConnections").is_none();
        if !credentials && self.encrypted_replica_store.is_some() {
            return None;
        }
        let mut handoff = Self::read_desktop(&settings, hosts, credentials).ok()??;
        if self.state.master_key_config.as_ref() != Some(&handoff.config) {
            return None;
        }
        if !credentials || handoff.password.as_ref().map(|p| p.as_str()) != password {
            handoff.replica.as_ref()?;
            handoff.password = None;
        }
        Some(handoff)
    }

    // The caller holds the runtime mutex through the final app-lock check.
    // Never call unlock_master_key here: it can create a new configuration.
    pub(crate) fn prepare_session(&self, hosts: &[String]) -> Option<RememberedSession> {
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
        let desktop = self.previous_desktop(hosts, Some(&password));
        Some(RememberedSession {
            _lock: lock,
            key,
            password,
            base,
            desktop,
        })
    }

    pub(crate) fn importing_desktop(candidate: &RememberedSession) -> bool {
        candidate.desktop.is_some()
    }

    pub(crate) fn restore_session(
        &mut self,
        candidate: RememberedSession,
        profile: Option<(&mut SettingsRuntime, &VaultRuntime)>,
    ) {
        if !self.can_restore_session() {
            return;
        }
        let mut refreshed = None;
        if let (Some(mut handoff), Some((settings, vault))) = (candidate.desktop, profile) {
            // The shell has rechecked the lock epoch. A missing keychain must
            // not prevent unlocking the vault or require a startup prompt.
            if settings.root_dir().join("checkpoints") == self.state.checkpoints_dir
                && vault.root_dir() == settings.root_dir()
                && self.state.local_version == 0
                && self.remote_anchors.is_empty()
                && self.awaiting_download.is_none()
                && self.encrypted_base.is_none()
            {
                // RC3 saved the verifier but not the encrypted desktop copies.
                if self.encrypted_replica_store.is_none() && handoff.replica.is_some() {
                    if self.pending_desktop_replica.is_some() {
                        refreshed = handoff.replica.take();
                    } else {
                        self.pending_desktop_replica = handoff.replica.take();
                        if self.persist_state_locked().is_err() { return; }
                    }
                }
                if handoff.password.is_some() {
                    let _ = self.restore_desktop_profile(settings, vault, &handoff);
                }
            }
        }
        // The pending ciphertext itself fences legacy sync on failure.
        // replica_status surfaces the error without locking unrelated settings.
        let _ = self.restore_desktop_replica(&candidate.key, refreshed);
        self.state.last_synced_base = candidate.base;
        self.restore_pending_webdav_timestamp(&candidate.password);
        self.bump_security_generation();
        self.state.security_state = SecurityState::Unlocked;
        self.unlocked = Some((candidate.key, candidate.password));
    }

    pub(crate) fn has_pending_replica(&self) -> bool {
        self.pending_desktop_replica.is_some()
    }

    // Called on an ordinary scheduled inspection or manual sync, never in a
    // retry loop. A repaired source must still pass the original profile checks.
    pub(super) fn refresh_pending_replica(&mut self, key: &DerivedMasterKey) -> Result<(), DomainError> {
        if !self.has_pending_replica() { return Ok(()); }
        let _lock = self.state_lock()?;
        self.validate_key(key)?;
        let refreshed = self.previous_desktop(&[], None).and_then(|d| d.replica);
        self.restore_desktop_replica(key, refreshed)
    }

    pub(super) fn restore_desktop_replica(
        &mut self, key: &DerivedMasterKey, refreshed: Option<(bool, Vec<String>)>,
    ) -> Result<(), DomainError> {
        let Some((enabled, copies)) = &self.pending_desktop_replica else { return Ok(()); };
        let (active, current) = match &refreshed {
            Some((active, current)) => (*active && *enabled, current),
            None => (*enabled, copies),
        };
        // A correct master password unlocks the local profile even while the
        // original encrypted copies remain pending and block publication.
        let Ok(store) = convergent::desktop_replica(current, copies, key) else { return Ok(()); };
        self.encrypted_replica_store = Some(store);
        let paused = std::mem::replace(&mut self.replica_paused, !active);
        let pending = self.pending_desktop_replica.take();
        if let Err(error) = self.persist_state_locked() {
            self.pending_desktop_replica = pending;
            self.encrypted_replica_store = None;
            self.replica_paused = paused;
            return Err(error);
        }
        Ok(())
    }

    fn restore_desktop_profile(
        &mut self,
        settings: &mut SettingsRuntime,
        vault: &VaultRuntime,
        handoff: &DesktopSync,
    ) -> Result<(), DomainError> {
        // Keep the fresh device UUID: Electron can still write dots with its
        // original counter. Only the human-readable label follows the user.
        let name = self.state.device_name.clone();
        if let Some(label) = handoff
            .device_name
            .as_ref()
            .filter(|_| name == get_default_device_name())
        {
            self.state.device_name = label.clone();
        }
        if name != self.state.device_name {
            if let Err(error) = self.persist_state_locked() {
                self.state.device_name = name;
                return Err(error);
            }
        }
        cloud_connections::desktop::inherit(settings, vault, handoff)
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
    fn desktop_gate_is_verified_before_restore_and_never_replaces_native_state() {
        use crate::runtime::settings_runtime::SettingsRuntime;
        use netcatty_domain::storage::DesktopSync;
        let pass = "desktop fixture pass";
        let config = WebCryptoCompatibleCrypto
            .create_master_key_config(pass, 123)
            .unwrap();
        let source = |password: &str| DesktopSync {
            config: config.clone(),
            preferences: serde_json::json!({"autoSyncEnabled":true,"autoSyncInterval":11,"chatHistory":true}),
            drafts: serde_json::json!({"webdav":{"endpoint":"https://example.invalid/dav","username":"alice","authType":"digest"}}),
            password: Some(Zeroizing::new(password.to_owned())),
            webdav_password: Some(Zeroizing::new(" provider fixture ".into())),
            oauth: Vec::new(),
            device_name: Some("Studio Mac".into()),
            replica: None,
        };
        let broken = tempfile::tempdir().unwrap();
        let system = Arc::new(MemorySecretStore::default());
        let mut rt = open(broken.path(), system.clone());
        rt.desktop_pending = true;
        let mut settings = SettingsRuntime::open_in_dir(broken.path().into()).unwrap();
        let vault = VaultRuntime::open_in_dir(broken.path().into(), true).unwrap();
        let mut invalid = source(pass);
        invalid.replica = Some((true, vec!["corrupt".into()]));
        let session = rt.adopt_desktop(&mut settings, Some(invalid)).unwrap().unwrap();
        let key = session.key.clone();
        rt.restore_session(session, Some((&mut settings, &vault)));
        let mut restarted = open(broken.path(), system);
        let pending = restarted.prepare_session(&[]).unwrap();
        restarted.restore_session(pending, None);
        for runtime in [&rt, &restarted] {
            assert!(runtime.unlocked_credentials().is_some());
            assert!(matches!(runtime.replica_status(&key), Err(DomainError::SyncBlocked(_))));
        }

        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let iv = WebCryptoCompatibleCrypto::random_iv();
        let mut sealed = iv.to_vec();
        sealed.extend(WebCryptoCompatibleCrypto::encrypt_raw_with_iv(
            br#"{"schemaVersion":2,"updatedAt":123,"state":{"schemaVersion":2}}"#,
            &key.raw_key, &iv,
        ).unwrap());
        let manual = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(manual.path().into()).unwrap();
        let system = Arc::new(MemorySecretStore::default());
        let mut rt = open(manual.path(), system.clone());
        rt.desktop_pending = true;
        let mut pending = source(pass);
        pending.password = None;
        pending.replica = Some((false, vec![STANDARD.encode(sealed)]));
        assert!(rt.adopt_desktop(&mut settings, Some(pending)).unwrap().is_none());
        let mut cold = open(manual.path(), system);
        let unlocked = cold.unlock_master_key(pass).unwrap();
        assert_eq!(cold.replica_status(&unlocked).unwrap(), (true, false));

        for remembered in [pass, "stale password"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            let system = Arc::new(MemorySecretStore::default());
            let mut settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
            settings
                .update_settings(|s| {
                    s.extras.insert(
                        "syncPrefs".into(),
                        serde_json::json!({"autoSyncEnabled":false}),
                    );
                })
                .unwrap();
            let mut rt = open(root, system.clone());
            rt.desktop_pending = true;
            assert!(rt.unlock_master_key("different").is_err());
            let candidate = rt
                .adopt_desktop(&mut settings, Some(source(remembered)))
                .unwrap();
            assert!(rt.unlocked_credentials().is_none());
            assert_eq!(candidate.is_some(), remembered == pass);
            assert!(!settings.auto_sync_enabled());
            assert_eq!(
                settings.settings().extras["syncPrefs"]["autoSyncInterval"],
                11
            );
            assert!(crate::runtime::cloud_connections::list(&settings).is_empty());
            if let Some(session) = candidate {
                let vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
                rt.restore_session(session, Some((&mut settings, &vault)));
                let mut fresh = SettingsRuntime::open_in_dir(root.into()).unwrap();
                assert_eq!(fresh.settings().extras["syncPrefs"]["chatHistory"], true);
                assert_eq!(rt.state.device_name, "Studio Mac");
                let slot = &cloud_connections::list(&fresh)["webdav"].credential_slot;
                let creds = vault
                    .cloud_credentials::<cloud_connections::SyncProviderCredentials>(slot)
                    .unwrap()
                    .unwrap();
                assert!(creds.webdav_password == " provider fixture ");
                assert_eq!(
                    creds.webdav_auth,
                    netcatty_domain::models::WebDavAuthType::Digest
                );
                assert_eq!(creds.webdav_url, "https://example.invalid/dav");
                assert!(cloud_connections::automatic(&fresh, false).is_empty());
                assert!(!fs::read_to_string(root.join("settings.json"))
                    .unwrap()
                    .contains("provider fixture"));
                cloud_connections::disconnect(&mut fresh, &vault, "webdav").unwrap();
                let mut cold = open(root, system.clone());
                let session = cold.prepare_session(&[]).unwrap();
                cold.restore_session(session, Some((&mut fresh, &vault)));
                assert!(cloud_connections::list(&fresh).is_empty());
            }
            let mut next = open(root, system.clone());
            assert_eq!(next.state.master_key_config.as_ref(), Some(&config));
            assert_eq!(next.prepare_session(&[]).is_some(), remembered == pass);
            assert!(next.unlock_master_key("wrong").is_err());
            next.unlock_master_key(pass).unwrap();
            assert!(next.lock_master_key());
            assert!(open(root, system).prepare_session(&[]).is_none());
        }
        let dir = tempfile::tempdir().unwrap();
        let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let mut stale = SyncRuntime::new(dir.path().join("checkpoints"));
        stale.desktop_pending = true;
        let mut native = SyncRuntime::new(dir.path().join("checkpoints"));
        native.unlock_master_key("newer native password").unwrap();
        assert!(stale
            .adopt_desktop(&mut settings, Some(source(pass)))
            .unwrap()
            .is_none());
        assert_eq!(stale.state.security_state, SecurityState::Locked);
        assert!(stale.unlock_master_key(pass).is_err());
        stale.unlock_master_key("newer native password").unwrap();
        assert_eq!(
            SyncRuntime::new(dir.path().join("checkpoints"))
                .state
                .master_key_config,
            native.state.master_key_config
        );
        assert!(!settings.settings().extras.contains_key("syncPrefs"));
    }

    #[test]
    fn reopen_verifies_key_and_restores_encrypted_base_until_explicit_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let system = Arc::new(MemorySecretStore::default());
        let pass = "synthetic session password";
        let mut first = open(root, system.clone());
        assert!(first.prepare_session(&[]).is_none());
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
        assert!(unavailable.prepare_session(&[]).is_none());
        let mut next = open(root, system.clone());
        let pending = next.prepare_session(&[]).unwrap();
        assert!(next.unlocked_credentials().is_none());
        next.restore_session(pending, None);
        assert_eq!(next.state.last_synced_base, Some(base));
        assert!(next.unlocked_credentials().is_some());
        let mut other = open(root, system.clone());
        other.set_device_name("Another process").unwrap();
        assert!(next
            .assert_saved_config(next.state.master_key_config.as_ref())
            .is_err());
        assert!(next.lock_master_key());
        assert!(!next.can_restore_session());
        assert!(open(root, system).prepare_session(&[]).is_none());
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
        assert!(prior.prepare_session(&[]).is_none());
        let mut next = open(root, system.clone());
        let pending = next.prepare_session(&[]).unwrap();
        next.restore_session(pending, None);
        assert!(next.unlocked_credentials().is_some_and(|(_, p)| *p == new));
        next.remembered
            .as_ref()
            .unwrap()
            .set_secret(SLOT, old)
            .unwrap();
        let wrong = open(root, system);
        assert!(wrong.prepare_session(&[]).is_none());
        assert!(wrong.unlocked_credentials().is_none());
        assert!(wrong
            .remembered
            .as_ref()
            .unwrap()
            .get_secret(SLOT)
            .unwrap()
            .is_none());
    }
}
