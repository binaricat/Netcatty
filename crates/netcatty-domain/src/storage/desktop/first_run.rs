//! Verify the installed profile before mounting its shared database.
#[cfg(target_os = "linux")]
pub(super) mod credentials;
use super::*;

pub(super) fn electron_root() -> Option<PathBuf> {
    #[cfg(windows)]
    return crate::profile_directory::electron_directory();
    #[cfg(target_os = "linux")]
    return dirs::config_dir().map(|base| base.join(ELECTRON_NAME));
}

impl FileVaultStore {
    #[cfg(target_os = "linux")]
    pub async fn wait_for_desktop_manifest() -> Result<(), DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        indexed_db::wait_for_manifest(&root).await.map_err(|_| invalid())
    }

    pub fn desktop_password_required() -> Result<bool, DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        if record["enabled"] == false { return Ok(false); }
        Self::import_verifier(&record)?;
        Ok(true)
    }

    pub(super) fn import_verifier(record: &Value) -> Result<crate::crypto::AppLockVerifier, DomainError> {
        let verifier: crate::crypto::AppLockVerifier = serde_json::from_value(record["passwordVerifier"].clone()).map_err(|_| invalid())?;
        if record["enabled"] != true || !verifier.valid()
        {
            return Err(invalid());
        }
        Ok(verifier)
    }

    pub fn authorize_desktop(password: &str)
        -> Result<Option<impl FnOnce() -> Result<(), DomainError> + Send + 'static>, DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        let verifier = Self::import_verifier(&record)?;
        if !crate::crypto::WebCryptoCompatibleCrypto.verify_app_lock(password, &verifier) {
            return Ok(None);
        }
        Ok(Some(move || {
            (browser::lock_record(&root)? == record).then_some(()).ok_or_else(invalid)
        }))
    }

    /// System-unlock flags from `app-lock-settings.json`. Disabled when App Lock is off.
    pub fn desktop_system_unlock_policy() -> Result<DesktopSystemUnlockPolicy, DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        if record["enabled"] == false {
            return Ok(DesktopSystemUnlockPolicy::default());
        }
        Self::import_verifier(&record)?;
        let enabled = record["systemUnlockEnabled"] == true;
        Ok(DesktopSystemUnlockPolicy {
            enabled,
            auto_prompt_enabled: enabled && record["systemUnlockAutoPromptEnabled"] == true,
        })
    }

    /// Capture the current lock record for a system-unlock attempt. The returned
    /// recheck fails if App Lock settings change before the prompt completes.
    pub fn authorize_desktop_system_unlock()
        -> Result<Option<impl FnOnce() -> Result<(), DomainError> + Send + 'static>, DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        Self::import_verifier(&record)?;
        if record["systemUnlockEnabled"] != true {
            return Ok(None);
        }
        Ok(Some(move || {
            (browser::lock_record(&root)? == record).then_some(()).ok_or_else(invalid)
        }))
    }
}

/// Installed App Lock system-unlock policy read before the profile is mounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopSystemUnlockPolicy {
    pub enabled: bool,
    pub auto_prompt_enabled: bool,
}
#[cfg(all(test, target_os = "linux"))]
mod tests;
