//! First-run snapshot. Do not adopt executable agent definitions or cloud sign-ins.
mod collections;
mod credentials;
pub(super) use credentials::open_backup as open_sync_password;
mod retry;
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
        let (source, rows) = indexed_db::local_storage(root).map_err(|_| invalid())?;
        let db = Db { _source: source, rows };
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

    /// The application owns both journal formats. Hand it only the two device
    /// records while the authorized source and native settings are locked.
    pub fn with_journal_import(mut self, import: fn(&Path, &SyncPayload, Option<&str>, Option<&str>) -> bool) -> Self {
        self.journal_import = Some(import);
        self
    }

    fn import_journals(&self, db: &Db, payload: &SyncPayload) {
        let Some(import) = self.journal_import else { return };
        let marker = self.root_dir.join(".electron-journals");
        if !matches!(marker.try_exists(), Ok(false)) { return; }
        let session = match db.read("netcatty_restore_previous_session_v1") {
            Ok(None) => true,
            Ok(Some(flag)) => flag == "true",
            Err(_) => false,
        }.then(|| db.read("netcatty_session_restore_v1").ok().flatten()).flatten();
        let transfers = db.read("netcatty_sftp_transfer_center_v1").ok().flatten();
        if import(&self.root_dir, payload, session.as_deref(), transfers.as_deref()) {
            let _ = Self::write_atomic(&marker, b"1");
        }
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
        let existing = self.vault_file_path().is_file() && self.root_dir.join(SETTINGS_FILE_NAME).is_file()
            && !self.root_dir.join(health::RECEIPT).try_exists().map_err(|_| invalid())?;
        if existing {
            let _guard = self.write_lock()?;
            self.resume_repair()?;
            // An unavailable old profile must never prevent opening a confirmed pair.
            if self.backfill_existing(root).is_err() {
                eprintln!("Deferred optional desktop metadata import; existing profile retained.");
            }
            if !Self::desktop_import_incomplete(&self.root_dir) { return Ok(None); }
        }
        self.import_checked(root, initial, confirm_start, None, existing)
    }

    pub fn locked_import_required(&self) -> Result<bool, DomainError> {
        for name in [SETTINGS_FILE_NAME, health::RECEIPT] {
            if self.root_dir.join(name).try_exists().map_err(|_| invalid())? {
                return Ok(false);
            }
        }
        if self.vault_file_path().try_exists().map_err(|_| invalid())? {
            return Ok(false);
        }
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        if record["enabled"] == false { return Ok(false); }
        Self::import_verifier(&record)?;
        Ok(true)
    }

    pub(super) fn import_verifier(record: &Value) -> Result<crate::crypto::AppLockVerifier, DomainError> {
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

    pub fn import_locked_desktop(&self, password: &str, initial: impl FnOnce() -> VaultSnapshot) -> Result<bool, DomainError> {
        let root = electron_root().ok_or_else(invalid)?;
        let record = browser::lock_record(&root)?;
        let verifier = Self::import_verifier(&record)?;
        if !crate::crypto::WebCryptoCompatibleCrypto.verify_app_lock(password, &verifier) {
            return Ok(false);
        }
        self.import_checked(&root, initial, |_| true, Some((&record, verifier)), false)?.ok_or_else(invalid)?;
        Ok(true)
    }

    fn import_checked(
        &self,
        root: &Path,
        initial: impl FnOnce() -> VaultSnapshot,
        confirm_start: impl FnOnce(usize) -> bool,
        authorization: Option<(&Value, crate::crypto::AppLockVerifier)>,
        retry: bool,
    ) -> Result<Option<DesktopImport>, DomainError> {
        let authorized = || match &authorization {
            Some((record, _)) => Ok(browser::lock_record(root)? == **record),
            None => unlocked(root),
        };
        let prefs = self.root_dir.join(SETTINGS_FILE_NAME);
        let fresh = || -> Result<bool, DomainError> {
            if retry {
                return Ok(Self::desktop_import_incomplete(&self.root_dir)
                    && !self.root_dir.join(health::RECEIPT).try_exists().map_err(|_| invalid())?);
            }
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
        // A previously usable native vault must not depend on the old app
        // remaining installed, unlocked and idle on every subsequent launch.
        if retry && (!matches!(authorized(), Ok(true)) || !root.join("Local Storage/leveldb/CURRENT").is_file()) {
            return Ok(None);
        }
        let has_indexed_db = match root.join(indexed_db::PATH).try_exists() {
            Ok(exists) => exists,
            Err(_) if retry => return Ok(None),
            Err(_) => return Err(invalid()),
        };
        if has_indexed_db && !indexed_db::exists(root) {
            if retry { return Ok(None); }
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
                self.publish_import(root, doc, Box::default(), None, false, false, authorization.as_ref(), standalone)?;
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
        let lock_deadline = (!retry).then(|| std::time::Instant::now() + std::time::Duration::from_secs(3));
        #[cfg(target_os = "linux")]
        let storage = indexed_db::local_storage_until(root, lock_deadline);
        #[cfg(not(target_os = "linux"))]
        let storage = indexed_db::local_storage(root);
        // Only a confirmed native pair can defer an unavailable source. The
        // native repair journal was checked before this optional read.
        let (source, rows) = match storage {
            Ok(pair) => pair,
            Err(_) if retry => return Ok(None),
            Err(_) => return Err(invalid()),
        };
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
        if let Err(error) = data.db.read(APPLY_IN_PROGRESS).and_then(check_vault_apply) {
            if retry { return Ok(None); }
            return Err(error);
        }
        let mut partial = false;
        let mut envelope = Self::recover_preferences(&data.db, &self.root_dir, &mut partial)?;
        if let Ok(Some(raw)) = data.db.read(crate::models::SyncStorageKeys::MASTER_KEY_CONFIG) {
            envelope.local_ui.insert("desktopSyncSource".into(), json!(backup_codec::digest(raw.as_bytes())));
        }
        if self.device.is_some() {
            envelope.settings.external_mcp_enabled =
                persistent_mcp_enabled(&data.db, &envelope, root, dirs::config_dir().as_deref());
        }
        let mut doc = serde_json::to_value(initial()).map_err(|_| invalid())?;
        data.recover_history(&mut doc, &mut partial)?;
        let mut snapshot: VaultSnapshot = serde_json::from_value(doc).map_err(|_| invalid())?;
        collections::load(&data.db, &mut snapshot.payload, &mut partial);
        // Retry merges must not reattach sources the user has since detached.
        if !retry && !self.root_dir.join("managed-ssh-files.json").try_exists().map_err(|_| invalid())? {
            if let Some(sources) = data.db.managed_sources() {
                snapshot.payload.extras.insert("managedSources".into(), sources.into());
            }
        }
        let groups = collections::groups(&data.db, &mut partial);
        let group_count = groups.len();
        let mut broken_configs = false;
        let mut configs = data.db.records("netcatty_group_configs_v1", &mut broken_configs).unwrap_or_default();
        if broken_configs { configs.push(Value::Null); }
        // An unreadable default isn't the explicit empty-string direct override.
        let global = match data.db.read(hosts::PROXY) {
            Ok(_) => envelope.settings.default_proxy_profile_id.as_deref(),
            Err(_) => { partial = true; Some("") }
        };
        let source_hosts = data.db.records("netcatty_hosts_v1", &mut partial).unwrap_or_default();
        let mut report = address_book::transfer_same_profile(
            &mut snapshot.payload,
            source_hosts.clone(),
            configs,
            groups,
            data.db.records("netcatty_proxy_profiles_v1", &mut partial).unwrap_or_default(),
            global,
        );
        let proxies = snapshot.payload.proxy_profiles.len();
        let configs = snapshot.payload.group_configs.len();
        let mut doc = serde_json::to_value(snapshot).map_err(|_| invalid())?;
        let source = Default::default();
        credentials::recovery::recover_with_source(root, &mut doc, self.device.is_some(), &mut partial, &source)?;
        let mut snapshot: VaultSnapshot = serde_json::from_value(doc).map_err(|_| invalid())?;
        let payload = &mut snapshot.payload;
        address_book::retain_resolved(payload, global);
        report.skipped_proxies += proxies.saturating_sub(payload.proxy_profiles.len());
        report.skipped_group_configs += configs.saturating_sub(payload.group_configs.len());
        report.skipped_hosts += report.imported_hosts.saturating_sub(payload.hosts.len());
        report.imported_hosts = payload.hosts.len();
        address_book::project_unresolved(payload, &source_hosts);
        snapshot.manual_recovery_ids = payload.hosts.iter().filter(|host| host.desktop_execution_error().is_some()).map(|h| h.id.clone()).collect();
        if global.is_some_and(|id| !payload.proxy_profiles.iter().any(|p| p.id == id)) {
            partial = true;
            envelope.settings.default_proxy_profile_id = None;
        }
        partial |= report.skipped_hosts != 0 || report.skipped_group_configs != 0
            || report.skipped_proxies != 0 || payload.custom_groups.len() != group_count;
        terminal::recover_host_preferences(&data.db, &payload.hosts, &mut envelope, &mut partial)?;
        let forwards = data.db.records("netcatty_port_forwarding_v1", &mut partial).unwrap_or_default();
        let path_secrets = data.db.optional(crate::default_key_passphrases::ELECTRON_STORAGE_KEY, &mut partial);
        let passphrases = credentials::open_file_passphrases(root, path_secrets.as_deref(), self.device.is_some(), &mut partial)?;
        let mut ai = serde_json::Map::new();
        for &(name, field) in electron::AI {
            let Some(raw) = data.db.optional(name, &mut partial) else { continue };
            let value = if matches!(field, "activeProviderId" | "activeModelId") {
                Value::String(raw)
            } else if let Ok(value) = serde_json::from_str(&raw) { value }
            else { partial = true; continue };
            if !value.is_null() { ai.insert(field.into(), value); }
        }
        credentials::reprotect_ai(root, Value::Object(ai), &mut envelope, self.device.as_ref(), &mut partial)?;
        let original_flags: BTreeMap<_, _> = forwards.iter().filter_map(|row| {
            Some((row["id"].as_str()?.to_owned(), (row["autoStart"].as_bool(), row["autoReconnect"].as_bool())))
        }).collect();
        report.skipped_forwards = address_book::forwards::transfer_same_profile(
            payload, forwards, |count| !partial && !retry && confirm_start(count),
        );
        partial |= report.skipped_forwards != 0;
        if !authorized()? {
            return Err(invalid());
        }
        if !fresh()? {
            return Ok(None);
        }
        if partial || retry {
            envelope.settings.external_mcp_enabled = false;
        }
        for rule in &mut payload.port_forwarding_rules {
            if let Some(&(start, reconnect)) = original_flags.get(&rule.id) {
                if start == Some(true) && (partial || retry || rule.auto_start != Some(true)) {
                    snapshot.manual_forward_ids.push(rule.id.clone());
                }
                rule.auto_start = start;
                rule.auto_reconnect = reconnect;
            }
        }
        let doc = serde_json::to_value(&snapshot).map_err(|_| invalid())?;
        self.publish_import(root, doc, envelope, passphrases, partial, retry, authorization.as_ref(), authorized)?;
        if !retry && self.journal_import.is_some() {
            if let Ok(_settings) = self.settings_guard() {
                self.import_journals(&data.db, &snapshot.payload);
            }
        }
        if retry && Self::desktop_import_incomplete(&self.root_dir) { return Ok(None); }
        Ok(Some(report))
    }

    fn publish_import(
        &self,
        root: &Path,
        doc: Value,
        mut envelope: Box<SettingsDiskEnvelope>,
        passphrases: Option<zeroize::Zeroizing<String>>,
        partial: bool,
        retry: bool,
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
        let mut settings = serde_json::to_value(envelope).map_err(|_| invalid())?;
        electron::pack_settings(&mut settings)?;
        if retry {
            return self.repair_import(doc, settings, passphrases, partial, authorized);
        }
        // Finish serialization and both disk writes before publishing either
        // name. A concurrent settings save must never be overwritten.
        let id = Uuid::new_v4();
        let staged = self.root_dir.join(format!(".electron-{id}"));
        let staged_settings = staged.with_extension("settings");
        let staged_passphrases = staged.with_extension("file-passphrases");
        let prepared = (|| {
            let passphrases = passphrases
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
            if partial {
                self.remember_partial(&vault, &settings, passphrases.as_deref())?;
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
