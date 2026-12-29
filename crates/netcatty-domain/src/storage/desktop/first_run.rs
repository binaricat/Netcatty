//! Verify the installed profile before mounting its shared database.
mod collections;
pub(super) mod credentials;
pub(super) use credentials::open_backup as open_sync_password;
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

// Electron restarts its local bridge only for an explicit Always-on + enabled
// pair. Keep this out of generic preference seeding, portable profiles and
// backup restores. HTTP listeners and client grants still require local opt-in.
fn persistent_mcp_enabled(
    db: &Db,
    prefs: &SettingsDiskEnvelope,
    root: &Path,
    account_config: Option<&Path>,
) -> bool {
    account_config.is_some_and(|dir| root == dir.join(ELECTRON_NAME))
        && prefs.local_ui.get(chat::MCP_MODE).and_then(Value::as_str) == Some("persistent")
        && matches!(db.read("netcatty_ai_external_mcp_enabled_v1"), Ok(Some(raw)) if raw == "true")
}

fn inherit_update_opt_out(root: &Path, prefs: &mut SettingsDiskEnvelope) {
    use std::io::Read;
    let Ok(file) = indexed_db::open(&root.join("auto-update-pref.json")) else {
        return;
    };
    let mut bytes = Vec::new();
    if file.take(65537).read_to_end(&mut bytes).is_ok()
        && bytes.len() <= 65536
        && serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["enabled"] == false)
    {
        let system = prefs.settings.extras.entry("systemPrefs".to_owned()).or_default();
        if !system.is_object() {
            *system = json!({});
        }
        system["autoUpdateEnabled"] = false.into();
    }
}

impl FileVaultStore {
    // A settings file alone would make fresh() reject a later vault migration.
    pub fn seed_update_opt_out(local: &Path, initial: &mut SettingsDiskEnvelope) {
        if crate::profile_directory::profile_directory().as_deref() != Some(local)
            || local.join(SETTINGS_FILE_NAME).try_exists().unwrap_or(true)
        {
            return;
        }
        if let Some(root) = electron_root().filter(|root| matches!(unlocked(root), Ok(true))) {
            inherit_update_opt_out(&root, initial);
        }
    }

    /// Counts only: no native store initialization, credential opening or import receipt.
    pub fn preview_desktop_counts() -> Result<Option<[usize; 3]>, DomainError> {
        Self::preview_counts_from(&electron_root().ok_or_else(invalid)?)
    }

    fn preview_counts_from(root: &Path) -> Result<Option<[usize; 3]>, DomainError> {
        if !unlocked(root)? {
            return Err(invalid());
        }
        if !root.join("Local Storage/leveldb").try_exists().map_err(|_| invalid())? {
            return Ok(None);
        }
        let db = Db::open(root)?;
        check_vault_apply(db.read(APPLY_IN_PROGRESS)?)?;
        let count = |name| db.records(name, &mut false).unwrap_or_default()
            .iter().filter(|item| item.is_object()).count();
        let counts = [
            count("netcatty_hosts_v1"),
            count("netcatty_notes_v1"),
            count("netcatty_snippets_v1"),
        ];
        if !unlocked(root)? {
            return Err(invalid());
        }
        Ok(Some(counts))
    }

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
