//! Verify the installed profile before mounting its shared database.
pub(super) mod credentials;
#[cfg(target_os = "linux")]
mod health;
#[cfg(target_os = "linux")]
mod export;
use super::browser::unlocked;
use super::*;

pub(super) fn open_backup(root: &Path, blob: &[u8]) -> Result<zeroize::Zeroizing<String>, DomainError> {
    if !unlocked(root)? {
        return Err(invalid());
    }
    let data = active(root).ok_or_else(invalid)?;
    let db = &data.db;
    check_vault_apply(db.read(APPLY_IN_PROGRESS)?)?;
    let plain = credentials::open_backup(root, blob)?;
    if !unlocked(root)? {
        return Err(invalid());
    }
    Ok(plain)
}

pub(super) fn validate_backup(payload: &SyncPayload) -> Result<(), DomainError> {
    credentials::validate(payload)
}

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

}
#[cfg(test)]
mod tests;
