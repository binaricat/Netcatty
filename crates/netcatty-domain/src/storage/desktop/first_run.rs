//! First-run snapshot. Do not adopt executable agent definitions or cloud sign-ins.
mod credentials;
mod health;
#[cfg(target_os = "linux")]
mod export;
use super::browser::unlocked;
use super::*;

pub(super) fn open_backup(root: &Path, blob: &[u8]) -> Result<zeroize::Zeroizing<String>, DomainError> {
    if !unlocked(root)? {
        return Err(invalid());
    }
    let (source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
    let db = Db { _source: source, rows };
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

pub(super) struct Desktop {
    pub(super) db: Db,
    pub(super) root: PathBuf,
    #[cfg(target_os = "linux")]
    pub(super) lock_deadline: Option<std::time::Instant>,
}

pub(super) struct Db {
    _source: indexed_db::Source,
    rows: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Db {
    #[cfg(test)]
    pub(super) fn open(root: &Path) -> Result<Self, DomainError> {
        let (source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
        Ok(Self {
            _source: source,
            rows,
        })
    }

    pub(super) fn read(&self, name: &str) -> Result<Option<String>, DomainError> {
        let key = format!("_app://netcatty\0\x01{name}");
        self.rows
            .get(key.as_bytes())
            .map(|bytes| decode(bytes))
            .transpose()
    }
}

fn electron_root() -> Option<PathBuf> {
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
        let (source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
        let db = Db { _source: source, rows };
        check_vault_apply(db.read(APPLY_IN_PROGRESS)?)?;
        let count = |name| -> Result<usize, DomainError> {
            let Some(raw) = db.read(name)? else { return Ok(0) };
            let records: Vec<serde_json::Map<String, Value>> =
                serde_json::from_str(&raw).map_err(|_| invalid())?;
            Ok(records.len())
        };
        let counts = [
            count("netcatty_hosts_v1")?,
            count("netcatty_notes_v1")?,
            count("netcatty_snippets_v1")?,
        ];
        if !unlocked(root)? {
            return Err(invalid());
        }
        Ok(Some(counts))
    }

    pub fn import_desktop_snapshot(
        &self,
        initial: impl FnOnce() -> VaultSnapshot,
        confirm_start: impl FnOnce(usize) -> bool,
    ) -> Result<Option<DesktopImport>, DomainError> {
        let Some(root) = electron_root() else { return Ok(None) };
        self.import_from(&root, initial, confirm_start)
    }

    fn import_from(
        &self,
        root: &Path,
        initial: impl FnOnce() -> VaultSnapshot,
        confirm_start: impl FnOnce(usize) -> bool,
    ) -> Result<Option<DesktopImport>, DomainError> {
        self.import_checked(root, initial, confirm_start, None)
    }

    #[cfg(target_os = "linux")]
    pub fn locked_import_required(&self) -> Result<bool, DomainError> {
        for name in [SETTINGS_FILE_NAME, health::RECEIPT] {
            if self.root_dir.join(name).try_exists().map_err(|_| invalid())? {
                return Ok(false);
            }
        }
        if self.vault_file_path().try_exists().map_err(|_| invalid())? {
            return Ok(false);
        }
        let root = dirs::config_dir().ok_or_else(invalid)?.join(ELECTRON_NAME);
        let record = browser::lock_record(&root)?;
        if record["enabled"] == false { return Ok(false); }
        Self::import_verifier(&record)?;
        Ok(true)
    }

    #[cfg(target_os = "linux")]
    fn import_verifier(record: &Value) -> Result<crate::crypto::AppLockVerifier, DomainError> {
        let verifier: crate::crypto::AppLockVerifier = serde_json::from_value(record["passwordVerifier"].clone()).map_err(|_| invalid())?;
        if record["enabled"] != true || !verifier.valid()
            || serde_json::to_value(&verifier).map_err(|_| invalid())? != record["passwordVerifier"]
            || record["systemUnlockEnabled"] != false || record["systemUnlockAutoPromptEnabled"] != false
            || !matches!(record["timeoutMinutes"].as_u64(), Some(0 | 1 | 5 | 15 | 30 | 60))
            || record.as_object().ok_or_else(invalid)?.len() != 5
        {
            return Err(invalid());
        }
        Ok(verifier)
    }

    #[cfg(target_os = "linux")]
    pub fn import_locked_desktop(&self, password: &str, initial: impl FnOnce() -> VaultSnapshot) -> Result<bool, DomainError> {
        let root = dirs::config_dir().ok_or_else(invalid)?.join(ELECTRON_NAME);
        let record = browser::lock_record(&root)?;
        let verifier = Self::import_verifier(&record)?;
        if !crate::crypto::WebCryptoCompatibleCrypto.verify_app_lock(password, &verifier) {
            return Ok(false);
        }
        self.import_checked(&root, initial, |_| false, Some((&record, verifier)))?.ok_or_else(invalid)?;
        Ok(true)
    }

    fn import_checked(
        &self,
        root: &Path,
        initial: impl FnOnce() -> VaultSnapshot,
        confirm_start: impl FnOnce(usize) -> bool,
        authorization: Option<(&Value, crate::crypto::AppLockVerifier)>,
    ) -> Result<Option<DesktopImport>, DomainError> {
        let authorized = || match &authorization {
            Some((record, _)) => Ok(browser::lock_record(root)? == **record),
            None => unlocked(root),
        };
        let prefs = self.root_dir.join(SETTINGS_FILE_NAME);
        let fresh = || -> Result<bool, DomainError> {
            for path in [&prefs, &self.vault_file_path(), &self.root_dir.join(health::RECEIPT)] {
                match fs::symlink_metadata(path) {
                    Ok(_) => return Ok(false),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(_) => return Err(invalid()),
                }
            }
            Ok(true)
        };
        if !fresh()? {
            return Ok(None);
        }
        let has_indexed_db = root.join(indexed_db::PATH).try_exists().map_err(|_| invalid())?;
        if has_indexed_db && !indexed_db::exists(root) {
            return Err(invalid());
        }
        let current = root.join("Local Storage/leveldb/CURRENT");
        if !current.try_exists().map_err(|_| invalid())? {
            // An incomplete database is not a fresh install. Do not let a
            // normal boot (or a bookmarks-only import) mask a later retry.
            if root.join("Local Storage/leveldb").try_exists().map_err(|_| invalid())?
                || has_indexed_db
            {
                return Err(invalid());
            }
            if authorization.is_some() {
                // A missing CURRENT must not turn an incomplete database into a
                // successful bookmarks-only import. Recheck before publication.
                let standalone = || -> Result<bool, DomainError> {
                    for path in [root.join("Local Storage"), root.join("IndexedDB"), self.root_dir.join("desktop-state.json")] {
                        if !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                            return Ok(false);
                        }
                    }
                    authorized()
                };
                let _guard = self.write_lock()?;
                if !fresh()? || !standalone()? {
                    return Err(invalid());
                }
                let mut doc = serde_json::to_value(initial()).map_err(|_| invalid())?;
                if !browser::seed(root, &mut doc)
                    || !doc["payload"]["browserBookmarks"].as_array().is_some_and(|rows| !rows.is_empty())
                    || !fresh()?
                {
                    return Err(invalid());
                }
                self.publish_import(root, doc, Box::default(), None, Value::Object(Default::default()), authorization.as_ref(), standalone)?;
                return Ok(Some(DesktopImport::default()));
            }
            if let Some(snapshot) = browser::standalone(root, &self.root_dir, initial())? {
                let _guard = self.write_lock()?;
                if !fresh()? {
                    return Ok(None);
                }
                let id = Uuid::new_v4();
                let vault = self.native_bytes(serde_json::to_value(snapshot).map_err(|_| invalid())?)?;
                let staged = self.root_dir.join(format!(".electron-{id}"));
                Self::write_atomic(&staged, &vault)?;
                if let Err(error) = self.record_bookmarks(id, &vault) {
                    let _ = fs::remove_file(staged);
                    return Err(error);
                }
                self.resume_import_pair()?;
                browser::seed_icons(root, &self.root_dir);
                return Ok(Some(DesktopImport::default()));
            }
            return Ok(None);
        }
        if !current.is_file() || !authorized()? {
            // A normal empty startup creates native files and prevents retry.
            return Err(invalid());
        }
        let _guard = self.write_lock()?;
        if !fresh()? {
            return Ok(None);
        }
        // A single bounded wait budget for the two databases held by the
        // previous Electron process during its actual AppImage handoff.
        #[cfg(target_os = "linux")]
        let lock_deadline = Some(std::time::Instant::now() + std::time::Duration::from_secs(3));
        #[cfg(target_os = "linux")]
        let (source, rows) = indexed_db::local_storage_until(root, lock_deadline).map_err(|_| invalid())?;
        #[cfg(not(target_os = "linux"))]
        let (source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
        if rows.is_empty() && !indexed_db::exists(root) && !browser::has_bookmarks(root) {
            return Ok(None);
        }
        let data = Desktop {
            db: Db {
                _source: source,
                rows,
            },
            root: root.into(),
            #[cfg(target_os = "linux")]
            lock_deadline,
        };
        check_vault_apply(data.db.read(APPLY_IN_PROGRESS)?)?;
        let mut envelope = Self::standalone_preferences(&data.db, &self.root_dir)?;
        if self.device.is_some() {
            envelope.settings.external_mcp_enabled =
                persistent_mcp_enabled(&data.db, &envelope, root, dirs::config_dir().as_deref());
        }
        let mut doc = serde_json::to_value(initial()).map_err(|_| invalid())?;
        // Restore these collections as a unit. A saved [] takes precedence
        // over built-in snippets. Keep credential fields sealed until validation.
        for &(key, field) in electron::COLLECTIONS {
            if matches!(
                field,
                "notes" | "noteGroups" | "snippets" | "snippetPackages" | "keys" | "identities" | "knownHosts"
            ) {
                if let Some(raw) = data.db.read(key)? {
                    doc["payload"][field] = serde_json::from_str(&raw).map_err(|_| invalid())?;
                }
            }
        }
        data.read_history(&mut doc)?;
        let mut snapshot: VaultSnapshot = serde_json::from_value(doc).map_err(|_| invalid())?;
        // Preserve the existing trust decisions on this device, but refuse
        // malformed or ambiguous records instead of adopting invalid pins.
        let mut known_ids = std::collections::BTreeSet::new();
        if snapshot.payload.known_hosts.iter().any(|known| known.id.trim().is_empty()
            || !known_ids.insert(known.id.as_str()) || known.hostname.trim().is_empty()
            || known.port == 0 || known.key_type.trim().is_empty() || known.public_key.trim().is_empty())
        {
            return Err(invalid());
        }
        let records = |key: &str| -> Result<Vec<Value>, DomainError> {
            match data.db.read(key)? {
                None => Ok(Vec::new()),
                Some(raw) => serde_json::from_str(&raw).map_err(|_| invalid()),
            }
        };
        let groups = records("netcatty_groups_v1")?
            .into_iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(invalid))
            .collect::<Result<Vec<_>, _>>()?;
        let group_count = groups.len();
        let mut report = address_book::transfer_same_profile(
            &mut snapshot.payload,
            records("netcatty_hosts_v1")?,
            records("netcatty_group_configs_v1")?,
            groups,
            records("netcatty_proxy_profiles_v1")?,
            envelope.settings.default_proxy_profile_id.as_deref(),
        );
        if report.skipped_hosts != 0 || report.skipped_group_configs != 0
            || report.skipped_proxies != 0 || snapshot.payload.custom_groups.len() != group_count
        {
            return Err(invalid());
        }
        terminal::seed_host_preferences(&data.db, &snapshot.payload.hosts, &mut envelope)?;
        credentials::validate_same_profile(&snapshot.payload)?;
        report.skipped_forwards = address_book::forwards::transfer_same_profile(
            &mut snapshot.payload,
            records("netcatty_port_forwarding_v1")?,
            confirm_start,
        );
        if report.skipped_forwards != 0 || !authorized()? {
            return Err(invalid());
        }
        if !fresh()? {
            return Ok(None);
        }
        let doc = serde_json::to_value(snapshot).map_err(|_| invalid())?;
        let path_secrets = data.db.read(crate::default_key_passphrases::ELECTRON_STORAGE_KEY)?;
        let mut ai = serde_json::Map::new();
        for &(name, field) in electron::AI {
            let Some(raw) = data.db.read(name)? else { continue };
            let value = if matches!(field, "activeProviderId" | "activeModelId") {
                Value::String(raw)
            } else { serde_json::from_str(&raw).map_err(|_| invalid())? };
            if !value.is_null() { ai.insert(field.into(), value); }
        }
        self.publish_import(root, doc, envelope, path_secrets, Value::Object(ai), authorization.as_ref(), authorized)?;
        Ok(Some(report))
    }

    fn publish_import(
        &self,
        root: &Path,
        mut doc: Value,
        mut envelope: Box<SettingsDiskEnvelope>,
        path_secrets: Option<String>,
        ai: Value,
        authorization: Option<&(&Value, crate::crypto::AppLockVerifier)>,
        authorized: impl FnOnce() -> Result<bool, DomainError>,
    ) -> Result<(), DomainError> {
        inherit_update_opt_out(root, &mut envelope);
        if let Some((record, verifier)) = authorization {
            envelope.settings.app_lock_enabled = true;
            envelope.app_lock_verifier = Some(verifier.clone());
            envelope.settings.extras.insert("appLockTimeoutMinutes".into(), record["timeoutMinutes"].clone());
            for key in ["systemUnlockEnabled", "systemUnlockAutoPromptEnabled"] {
                envelope.settings.extras.insert(key.into(), false.into());
            }
        }
        // Authenticate every original provider field and protect it with the
        // native provider key before any settings snapshot can be published.
        credentials::reprotect_ai(root, ai, &mut envelope, self.device.as_ref())?;
        let mut settings = serde_json::to_value(envelope).map_err(|_| invalid())?;
        electron::pack_settings(&mut settings)?;
        // Finish serialization and both disk writes before publishing either
        // name. A concurrent settings save must never be overwritten.
        let id = Uuid::new_v4();
        let staged = self.root_dir.join(format!(".electron-{id}"));
        let staged_settings = staged.with_extension("settings");
        let staged_passphrases = staged.with_extension("file-passphrases");
        let prepared = (|| {
            credentials::open(root, &mut doc, self.device.is_some())?;
            let passphrases = credentials::open_file_passphrases(root, path_secrets.as_deref(), self.device.is_some())?
                .map(|plain| {
                    let device = self.device.as_ref().ok_or_else(invalid)?;
                    let target = ProfileSecrets::slot_path(&self.root_dir, "vault", crate::default_key_passphrases::SECRET_SLOT);
                    if !matches!(target.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) { return Err(invalid()); }
                    ProfileSecrets::new(device.clone(), "vault").stage_value(crate::default_key_passphrases::SECRET_SLOT, &plain)
                }).transpose()?;
            let vault = self.native_bytes(doc)?;
            let prefs = serde_json::to_vec_pretty(&settings).map_err(|_| invalid())?;
            #[cfg(all(test, windows))]
            tests::kill::pause("before");
            Self::write_atomic(&staged, &vault)?;
            Self::write_atomic(&staged_settings, &prefs)?;
            if let Some(value) = &passphrases { Self::write_atomic(&staged_passphrases, value.as_bytes())?; }
            if !authorized()? {
                return Err(invalid());
            }
            self.record_import_with_file_passphrases(id, &vault, &prefs, passphrases.as_deref().map(str::as_bytes))
        })();
        if let Err(error) = prepared {
            let _ = fs::remove_file(staged);
            let _ = fs::remove_file(staged_settings);
            let _ = fs::remove_file(staged_passphrases);
            return Err(error);
        }
        // From here the receipt owns the staged files, including on error.
        self.resume_import_pair()?;
        browser::seed_icons(root, &self.root_dir);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
