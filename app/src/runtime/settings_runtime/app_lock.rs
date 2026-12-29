use super::*;

/// Notify other windows only after a successful write; passwords never leave the initiating operation.
pub struct LockSettingsChanged(pub PathBuf);
impl gpui_kit::Global for LockSettingsChanged {}

impl SettingsRuntime {
    pub fn is_app_lock_configured(&self) -> bool {
        self.envelope.settings.app_lock_enabled
            && self
                .envelope
                .app_lock_verifier
                .as_ref()
                .is_some_and(AppLockVerifier::valid)
    }

    pub fn app_lock_verifier(&self) -> Option<&AppLockVerifier> {
        self.envelope.app_lock_verifier.as_ref()
    }

    pub fn refresh_lock_settings(&mut self) -> Result<(), DomainError> {
        let latest = Self::open_in_dir(self.root_dir.clone())?;
        self.envelope.settings.app_lock_enabled = latest.envelope.settings.app_lock_enabled;
        self.envelope.app_lock_verifier = latest.envelope.app_lock_verifier.clone();
        for name in ["appLockTimeoutMinutes", "appLockTimeout"] {
            if let Some(v) = latest.settings().extras.get(name) {
                self.envelope.settings.extras.insert(name.into(), v.clone());
            } else {
                self.envelope.settings.extras.remove(name);
            }
        }
        Ok(())
    }

    pub fn set_app_lock_password_with_iterations(
        &mut self,
        password: &str,
        iterations: u32,
    ) -> Result<(), DomainError> {
        self.update_lock_password(None, Some(password), iterations)
    }
    pub fn set_app_lock_password(&mut self, password: &str) -> Result<(), DomainError> {
        self.set_app_lock_password_with_iterations(password, SyncConstants::PBKDF2_ITERATIONS)
    }
    pub fn change_app_lock_password(
        &mut self,
        current: &str,
        next: &str,
    ) -> Result<(), DomainError> {
        self.update_lock_password(Some(current), Some(next), SyncConstants::PBKDF2_ITERATIONS)
    }
    pub fn clear_app_lock(&mut self, current: &str) -> Result<(), DomainError> {
        self.update_lock_password(Some(current), None, SyncConstants::PBKDF2_ITERATIONS)
    }

    pub fn verify_app_lock_password(&self, password: &str) -> bool {
        let Ok(latest) = Self::open_in_dir(self.root_dir.clone()) else {
            return false;
        };
        latest.is_app_lock_configured()
            && latest
                .app_lock_verifier()
                .is_some_and(|v| self.crypto.verify_app_lock(password, v))
    }

    fn update_lock_password(
        &mut self,
        current: Option<&str>,
        next: Option<&str>,
        iterations: u32,
    ) -> Result<(), DomainError> {
        if next.is_some_and(str::is_empty) {
            return Err(DomainError::Validation(
                "App Lock password cannot be empty".into(),
            ));
        }
        let existing = Self::open_in_dir(self.root_dir.clone())?;
        let previous = existing.app_lock_verifier().cloned();
        match (current, &previous) {
            (None, None) => {}
            (Some(password), Some(verifier))
                if existing.is_app_lock_configured()
                    && self.crypto.verify_app_lock(password, verifier) => {}
            _ => {
                return Err(DomainError::Validation(
                    "Current master password is incorrect.".into(),
                ))
            }
        }
        let replacement = next
            .map(|p| self.crypto.create_app_lock_verifier(p, iterations))
            .transpose()?;
        self.try_update_envelope(|envelope| {
            if envelope.app_lock_verifier != previous
                || envelope.settings.app_lock_enabled != existing.settings().app_lock_enabled
            {
                return Err(DomainError::Validation(
                    "App Lock changed in another window. Try again.".into(),
                ));
            }
            envelope.settings.app_lock_enabled = replacement.is_some();
            envelope.app_lock_verifier = replacement;
            Ok(())
        })?;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(previous) = previous {
            netcatty_domain::FileVaultStore::preserve_desktop_media(&self.root_dir, &previous);
        }
        Ok(())
    }
}

#[cfg(test)]
mod app_lock_normalization_tests {
    use super::*;

    #[test]
    fn malformed_or_invalid_app_lock_verifier_normalizes_to_disabled_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE_NAME);

        // 1. Structurally malformed appLockVerifier JSON does not hard-error on open_in_dir
        let malformed = serde_json::json!({
            "settings": {
                "appLockEnabled": true,
                "systemUnlockEnabled": true,
                "systemUnlockAutoPromptEnabled": true
            },
            "appLockVerifier": { "version": "broken", "iterations": -5 }
        });
        std::fs::write(&path, serde_json::to_vec(&malformed).unwrap()).unwrap();
        let rt = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert!(!rt.is_app_lock_configured());
        assert!(!rt.settings().app_lock_enabled);
        assert!(rt.app_lock_verifier().is_none());
        assert_eq!(
            rt.settings().extras.get("systemUnlockEnabled"),
            Some(&serde_json::json!(false))
        );
        assert_eq!(
            rt.settings().extras.get("systemUnlockAutoPromptEnabled"),
            Some(&serde_json::json!(false))
        );

        // 2. Deserializable but invalid AppLockVerifier (low iterations / bad salt) normalizes off
        let invalid = serde_json::json!({
            "settings": {
                "appLockEnabled": true,
                "systemUnlockEnabled": true,
                "systemUnlockAutoPromptEnabled": true
            },
            "appLockVerifier": {
                "version": 1,
                "algorithm": "PBKDF2-SHA256",
                "iterations": 10,
                "salt": "short",
                "hash": "short"
            }
        });
        std::fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
        let rt2 = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        assert!(!rt2.is_app_lock_configured());
        assert!(!rt2.settings().app_lock_enabled);
        assert!(rt2.app_lock_verifier().is_none());
        assert_eq!(
            rt2.settings().extras.get("systemUnlockEnabled"),
            Some(&serde_json::json!(false))
        );
    }
}
