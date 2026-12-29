//! All desktop clients share the installed Chromium profile. Only one writer can open it.
//! Only the app's own origin and explicitly supported keys are used.
use super::*;
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
mod ai;
pub(super) mod backups;
mod chat;
mod completions;
pub(super) mod browser;
pub(super) mod address_book;
#[cfg(any(target_os = "linux", windows))]
mod first_run;
#[cfg(windows)]
mod windows_io;
mod db;
#[cfg(all(test, any(target_os = "linux", windows)))]
mod test_db;
mod display;
pub(super) mod sync_handoff;
#[cfg_attr(target_os = "linux", path = "desktop/fields_linux.rs")]
#[cfg_attr(windows, path = "desktop/fields_windows.rs")]
mod fields;
mod indexed_db;
mod history;
mod replay;
mod preference_write;
mod preferences;
mod seed;
mod records;
mod hosts;
mod sftp;
mod shortcuts;
mod terminal;
use crate::models::{SETTINGS_FILE_NAME, SettingsDiskEnvelope};
use db::Db;
use fields::Fields;

// Electron uses its lowercase package name for both the profile and Keychain.
const ELECTRON_NAME: &str = "netcatty";
impl FileVaultStore {
    pub fn repaired_host(&self, draft: &crate::models::Host, _: &SyncPayload) -> Result<Option<crate::models::Host>, DomainError> {
        if let Some(data) = &self.desktop { return data.repaired_host(draft); }
        Ok(None)
    }
}

// Chromium uses the package name plus " Key" as the macOS item account.
#[cfg(target_os = "macos")]
const ELECTRON_KEYCHAIN_ACCOUNT: &str = "netcatty Key";
const SESSION_RESTORE: &str = "netcatty_session_restore_v1";
const REMOTE_AUDIT: &str = "netcatty_remote_desktop_ai_audit_v1";
const SHARED_FOLDERS: &str = "netcatty_remote_desktop_shared_folders_v1";
const REMOTE_CERTS: &str = "netcatty_known_remote_desktop_certs_v1";
const RETENTION: &str = "netcatty_local_vault_backup_max_count_v1";
const REVISION: &str = "netcatty_native_revision_v1";
const APPLY_IN_PROGRESS: &str = "netcatty_vault_apply_in_progress_v1";

// Match readInterruptedVaultApply in Electron. The source DB is locked for
// this check. Only a successful restore by its owner can clear the marker.
fn check_vault_apply(raw: Option<String>) -> Result<(), DomainError> {
    if raw
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|record| record["startedAt"].as_f64())
        .is_some_and(|started| started != 0.0)
    {
        return Err(DomainError::InterruptedVaultApply);
    }
    Ok(())
}

fn invalid() -> DomainError {
    DomainError::Storage("Cannot safely read or update the Netcatty desktop profile.".into())
}
fn names() -> impl Iterator<Item = (&'static str, &'static str)> {
    electron::COLLECTIONS
        .iter()
        .copied()
        .filter(|(_, field)| *field != "aiSessions")
        // Local profile only. Never include paths in portable vault collections.
        .chain([("netcatty_managed_sources_v1", "managedSources")])
}
// A preferences-only profile must not become a shared vault, lock Chromium
// for the lifetime of the process, or give native saves a path back to it.
type PreferenceSeed = OnceLock<(PathBuf, Box<SettingsDiskEnvelope>)>;
static INITIAL_SETTINGS: PreferenceSeed = OnceLock::new();

static ACTIVE: OnceLock<(PathBuf, Arc<Desktop>)> = OnceLock::new();
// Only a successful installed-profile connection may record this proof.
// The absence of ACTIVE alone could mean connection was never attempted.
static UNATTACHED: OnceLock<PathBuf> = OnceLock::new();
#[cfg(all(target_os="macos", feature = "desktop-fixtures"))]
static FIXTURES: Mutex<BTreeMap<PathBuf, std::sync::Weak<Desktop>>> = Mutex::new(BTreeMap::new());
pub(super) fn active(root: &Path) -> Option<Arc<Desktop>> {
    #[cfg(all(target_os="macos", feature = "desktop-fixtures"))]
    if let Some(fixture) = FIXTURES
        .lock()
        .unwrap()
        .get(root)
        .and_then(std::sync::Weak::upgrade)
    {
        return Some(fixture);
    }
    ACTIVE
        .get()
        .filter(|(p, _)| p == root)
        .map(|(_, d)| d.clone())
}
pub(super) struct Desktop {
    db: Db,
    root: PathBuf,
    fields: Fields,
    slots: Mutex<records::Slots>,
    other: Arc<dyn SecretStore>,
    view: Mutex<Value>,
    vault_modified: Mutex<Option<std::time::SystemTime>>,
    blocked_sessions: std::collections::HashSet<String>,
    cold_transfers: OnceLock<std::sync::Arc<std::collections::HashSet<String>>>,
    pending_repair: Mutex<Option<String>>,
    dirty: Mutex<std::collections::BTreeSet<&'static str>>,
    incomplete: std::sync::atomic::AtomicBool,
    incomplete_outside_hosts: std::sync::atomic::AtomicBool,
}
impl seed::Reader for Desktop {
    fn malformed(&self) {
        self.incomplete_outside_hosts.store(true, std::sync::atomic::Ordering::Release);
        self.incomplete.store(true, std::sync::atomic::Ordering::Release);
    }
    fn recovering(&self) -> bool { true }
    fn read(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.db.read_optional(key, || {
            self.malformed();
            // A broken privacy/clear marker must never enable a service or
            // resurrect data from an older generation.
            match key {
                completions::CLEARED | completions::LOCAL_SEEDED => Some("true".into()),
                "netcatty_restore_previous_session_v1" | "netcatty_ssh_deep_link_enabled_v1"
                | "netcatty_jms_deep_link_enabled_v1" => Some("false".into()),
                "netcatty_connection_log_terminal_data_rev_v1" | "netcatty_ai_sessions_idb_recovery_v1"
                | "netcatty_ai_privacy_v1" | "netcatty_ai_external_mcp_redaction_v1"
                | "netcatty_ai_command_blocklist_v1" | "netcatty_term_settings_v1"
                | "netcatty_ai_active_session_map_v1" => Some(String::new()),
                _ => None,
            }
        })
    }
}
impl Desktop {
    #[cfg(any(test, feature = "desktop-fixtures"))]
    fn open(
        root: PathBuf,
        local: &Path,
        keychain: Arc<dyn SecretStore>,
        other: Arc<dyn SecretStore>,
    ) -> Result<Option<Arc<Self>>, DomainError> {
        Self::open_with_seed(root, local, keychain, other, &OnceLock::new(), || true)
    }

    fn open_with_seed(
        root: PathBuf,
        local: &Path,
        keychain: Arc<dyn SecretStore>,
        other: Arc<dyn SecretStore>,
        seed: &PreferenceSeed,
        choose_shared: impl FnOnce() -> bool,
    ) -> Result<Option<Arc<Self>>, DomainError> {
        let db = Db::open(&root)?;
        let reader = db.startup()?;
        check_vault_apply(reader.read(APPLY_IN_PROGRESS)?)?;
        let mut partial = false;
        let ai = ai::read(&reader, &mut partial)?;
        let mut view = json!({});
        let mut source_hosts = None;
        for (name, field) in names() {
            let Some(raw) = reader.projected(name, &mut partial)? else {
                continue;
            };
            // A present but unreadable collection still selects this profile.
            // Never replace its source with a synthetic empty array on save.
            view[field] = serde_json::from_str(&raw).unwrap_or(Value::Null);
            if field == "hosts" {
                source_hosts = Some(raw);
            }
        }
        // A notes-only or snippets-only profile is a real vault too. Preferences
        // alone are not a vault marker (Electron writes defaults on first start).
        if root != local && view.as_object().is_none_or(|map| map.is_empty())
            && ai.get("providers").is_none()
            && ai.get("webSearchConfig").is_none()
            && !reader.contains("netcatty_shell_history_v1")?
            && !reader.contains(completions::HISTORY)?
            && reader.read(completions::CLEARED)?.as_deref() != Some("true")
            && reader.read(completions::LOCAL_SEEDED)?.as_deref() != Some("true")
            && !reader.contains("netcatty_connection_logs_v1")?
            && !reader.contains(REMOTE_CERTS)?
            && !reader.contains(REMOTE_AUDIT)?
            && !reader.contains(crate::models::SyncStorageKeys::MASTER_KEY_CONFIG)?
            && !reader.read(SESSION_RESTORE)?
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .is_some_and(|v| v["version"] == 1 && v["activeTabId"].is_string()
                    && v["tabOrder"].is_array() && v["sessions"].is_array()
                    && v["workspaces"].is_array()
                    && ["sessions", "workspaces"].iter().any(|key|
                        v[*key].as_array().is_some_and(|rows| !rows.is_empty())))
            && !indexed_db::exists(&root)
        {
            drop(reader);
            // Read only supported preferences under the existing database lock.
            // An existing native file always wins, even if it cannot be parsed.
            if !local.join(SETTINGS_FILE_NAME).try_exists().map_err(|_| invalid())?
                && !local.join("desktop-state.json").try_exists().map_err(|_| invalid())?
            {
                let initial = FileVaultStore::standalone_preferences(&db, local)?;
                if seed.get_or_init(|| (local.to_owned(), initial)).0 != local { return Err(invalid()); }
            }
            return Ok(None);
        }
        let mut unknown_proxy = false;
        let proxy = reader.projected(hosts::PROXY, &mut unknown_proxy)?;
        let proxy = proxy.as_deref().map(str::trim).filter(|s| unknown_proxy || !s.is_empty());
        partial |= unknown_proxy;
        drop(reader);
        // Decide before opening any sealed field or publishing a shared handle.
        let dual = root != local && !db::attached(local)?
            && local.join(VAULT_FILE_NAME).try_exists().map_err(|_| invalid())?;
        if dual && !choose_shared() {
            return Ok(None);
        }
        #[cfg(target_os = "macos")]
        let fields = Fields::new(keychain);
        #[cfg(not(target_os = "macos"))]
        let fields = Fields::new(&root, keychain);
        let host_count = view["hosts"].as_array().map_or(0, Vec::len);
        let (host_loss, other_loss) = records::select(&fields, &mut view, proxy)?;
        partial |= other_loss;
        let mut slots = records::Slots::new();
        for (_, field) in names() {
            if let Some(rows) = view.get_mut(field) {
                records::unpack(&fields, field, rows, &mut slots)?;
            }
        }
        // Validate before anything can be saved through the new handle.
        let mut payload: SyncPayload = serde_json::from_value(view).map_err(|_| invalid())?;
        let mut blocked_sessions: std::collections::HashSet<_> = payload.hosts.iter()
            .filter(|h| h.desktop_execution_error().is_some()).map(|h| h.id.clone()).collect();
        let mut positions = json!({});
        if host_count > payload.hosts.len() {
            let rows: Vec<Value> = serde_json::from_str(source_hosts.as_deref().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            let accepted = payload.hosts.len();
            positions = address_book::project_unresolved(&mut payload, &rows);
            let originals: std::collections::HashMap<_, _> = rows.iter()
                .filter_map(|row| Some((row["id"].as_str()?, row))).collect();
            // Include ambiguous IDs even when the editor uses synthetic IDs.
            let known: std::collections::HashSet<_> = payload.hosts[..accepted].iter().map(|h| h.id.as_str()).collect();
            blocked_sessions.extend(originals.keys().copied().filter(|id| !known.contains(id)).map(str::to_owned));
            blocked_sessions.extend(positions.as_object().unwrap().keys().cloned());
        }
        let mut view = serde_json::to_value(payload).map_err(|_| invalid())?;
        view["unverifiedRows"] = positions;
        // An absent Electron key also overrides stale native sidecar metadata.
        if view.get("managedSources").is_none() {
            view["managedSources"] = json!([]);
        }
        view["ai"] = ai;
        if root == local {
            browser::load_installed(&root, &mut view);
        }
        let data = Self {
            db,
            root,
            fields,
            slots: Mutex::new(slots),
            other,
            view: Mutex::new(view),
            vault_modified: Mutex::default(),
            blocked_sessions,
            cold_transfers: OnceLock::new(),
            pending_repair: Mutex::default(),
            dirty: Mutex::default(),
            incomplete: (partial || host_loss).into(),
            incomplete_outside_hosts: partial.into(),
        };
        fs::create_dir_all(local).map_err(|_| invalid())?;
        if data.root != local { data.recover(local)?; }
        Ok(Some(Arc::new(data)))
    }
    pub(super) fn installed_doc(&self, root: &Path) -> Result<Option<Value>, DomainError> {
        if self.root != root { return Ok(None); }
        let mut doc = serde_json::to_value(VaultSnapshot::default()).map_err(|_| invalid())?;
        for (name, field) in LOCAL_METADATA {
            if let Some(raw) = self.db.read(name)? {
                doc[*field] = serde_json::from_str(&raw).map_err(|_| invalid())?;
            }
        }
        self.read_history(&mut doc)?;
        self.attach(&mut doc)?;
        Ok(Some(doc))
    }
    pub(super) fn seed_history(
        &self,
        store: &FileVaultStore,
        doc: &mut Value,
    ) -> Result<(), DomainError> {
        // Serialize first initialization with every desktop save, even if another
        // window read a missing file just before the first importer finished.
        let _guard = self.view.lock().map_err(|_| invalid())?;
        let path = store.vault_file_path();
        if path.try_exists().map_err(|_| invalid())? {
            *doc = store.read_json(&fs::read(path).map_err(|_| invalid())?)?;
            return Ok(());
        }
        if self.read_history(doc)? | indexed_db::seed(self, self, doc, false)? | browser::seed(&self.root, doc) {
            // Persist only native history before attaching any shared records.
            // The atomic rename is also the import marker; no second database
            // commit or contact with the original storage is required.
            FileVaultStore::write_atomic(&path, &store.native_bytes(doc.clone())?)?;
        }
        Ok(())
    }
    pub(super) fn attach(&self, doc: &mut Value) -> Result<(), DomainError> {
        let view = self.view.lock().map_err(|_| invalid())?;
        let payload = doc
            .get_mut("payload")
            .and_then(Value::as_object_mut)
            .ok_or_else(invalid)?;
        // Do not overwrite an independently populated collection on attach.
        if let Some(local) = payload
            .get("monitorPanels")
            .filter(|v| v.as_array().is_some_and(|rows| !rows.is_empty()))
        {
            if view
                .get("monitorPanels")
                .is_some_and(|shared| shared != local)
            {
                return Err(DomainError::Storage(
                    "Conflicting monitor panel collections. Neither profile was changed.".into(),
                ));
            }
        }
        for (_, field) in names() {
            if let Some(rows) = view.get(field) {
                payload.insert(field.into(), rows.clone());
            }
        }
        if let Some(rows) = view.get("browserBookmarks") {
            payload.insert("browserBookmarks".into(), rows.clone());
        }
        doc.as_object_mut().ok_or_else(invalid)?.remove("recoveryHosts");
        doc.as_object_mut().ok_or_else(invalid)?.remove("manualRecoveryIds");
        Ok(())
    }
    // A sidecar contains only native state (history, synchronization metadata,
    // etc.). The atomic LevelDB batch chooses which pending revision is live.
    fn recover(&self, local: &Path) -> Result<(), DomainError> {
        let pending = local.join("desktop-state.pending");
        if !pending.try_exists().map_err(|_| invalid())? {
            return Ok(());
        }
        let data = fs::read(&pending).map_err(|_| invalid())?;
        if self.db.read(REVISION)? == Some(format!("{:x}", Sha256::digest(&data))) {
            fs::rename(pending, local.join("desktop-state.json")).map_err(|_| invalid())?;
        } else {
            fs::remove_file(pending).map_err(|_| invalid())?;
        }
        Ok(())
    }
    pub(super) fn save(&self, store: &FileVaultStore, doc: Value) -> Result<(), DomainError> {
        self.commit(store, doc, None)
    }

    fn commit(&self, store: &FileVaultStore, mut doc: Value, restored: Option<records::Slots>) -> Result<(), DomainError> {
        let installed = self.root == store.root_dir();
        if !installed { self.recover(store.root_dir())?; }
        let mut current = self.view.lock().map_err(|_| invalid())?;
        doc.as_object_mut().ok_or_else(invalid)?.remove("recoveryHosts");
        doc.as_object_mut().ok_or_else(invalid)?.remove("manualRecoveryIds");
        let mut next = json!({});
        next["unverifiedRows"] = current["unverifiedRows"].clone();
        let mut repaired_slots = records::Slots::new();
        let mut updates = Vec::new();
        next["ai"] = current["ai"].clone();
        if let Some(incoming) = doc
            .pointer_mut("/payload/settings/ai")
            .and_then(Value::as_object_mut)
        {
            ai::stage(self, &mut next["ai"], incoming, &mut updates)?;
        }
        let mut slots = self.slots.lock().map_err(|_| invalid())?;
        let mut dirty = self.dirty.lock().map_err(|_| invalid())?;
        for (name, field) in names() {
            let rows = doc["payload"]
                .get_mut(field)
                .map(|v| std::mem::replace(v, json!([])))
                .unwrap_or(json!([]));
            if !dirty.contains(field) && current.get(field) == Some(&rows)
                && (restored.is_none() || !matches!(field, "hosts" | "keys" | "identities")
                    || rows.as_array().is_some_and(Vec::is_empty)) {
                next[field] = rows;
                continue;
            }
            let mut encoded = rows.clone();
            if field == "hosts" && current["unverifiedRows"].as_object().is_some_and(|m| !m.is_empty()) {
                let raw = self.db.read(name)?.ok_or_else(invalid)?;
                let original = serde_json::from_str(&raw).map_err(|_| invalid())?;
                repaired_slots = self.merge_hosts(&original, &current, &mut next["unverifiedRows"],
                    &mut encoded, restored.as_ref().unwrap_or(&slots), restored.is_some())?;
                if original != encoded { updates.push((name, Some(encoded.to_string()))); }
                next[field] = rows;
                continue;
            }
            records::pack(&self.fields, field, &mut encoded, restored.as_ref().unwrap_or(&slots))?;
            // Keep missing optional collections absent until the user adds a row.
            if current.get(field).is_some() || encoded.as_array().is_some_and(|a| !a.is_empty()) {
                next[field] = rows;
                let raw = self.db.read(name)?;
                let old = raw
                    .as_deref()
                    .map(serde_json::from_str::<Value>)
                    .transpose()
                    .map_err(|_| invalid())?;
                if let Some(original) = &old {
                    records::preserve(original, &current[field], field, &mut encoded)?;
                }
                if old.as_ref() != Some(&encoded) {
                    updates.push((name, Some(encoded.to_string())));
                }
            }
        }
        let changed = !updates.is_empty();
        if installed {
            let preferences = self.incoming_preferences(&mut doc["payload"]["settings"])?;
            for &(name, field) in LOCAL_METADATA {
                updates.push((name, doc.get(field).map(Value::to_string)));
            }
            let chats = doc["payload"].get_mut("aiSessions").map(Value::take)
                .map(serde_json::from_value::<Vec<Value>>).transpose().map_err(|_| invalid())?;
            if chats.is_some() {
                if let Some(meta) = doc["payload"].get("syncMeta") {
                    updates.push((crate::models::SyncStorageKeys::LOCAL_SYNC_META, Some(meta.to_string())));
                }
            }
            let bookmarks = doc["payload"]["browserBookmarks"].take();
            browser::commit(&self.root, &current, &mut next, bookmarks, || {
                let mut seeded = Vec::new();
                let undo = self.stage_history(&mut doc, &mut updates, &mut seeded)?;
                let mut updates: Vec<(&str, _)> = updates;
                updates.extend(preferences.iter().map(|(key, value)| (key.as_str(), value.clone())));
                updates.extend(seeded.iter().map(|key| (key.as_str(), Some("true".into()))));
                let result = match chats {
                    Some(rows) => FileVaultStore::commit_chats(self, VaultSnapshot::default(), |snapshot| {
                        snapshot.payload.ai_sessions = Some(rows);
                        Ok(true)
                    }, |_| self.db.commit(&updates)),
                    None => self.db.commit(&updates),
                };
                if let Err(error) = result {
                    if !undo.is_empty() {
                        FileVaultStore::save_desktop_replays(&self.root, &undo)?;
                    }
                    return Err(error);
                }
                Ok(())
            })?;
        } else {
            let bytes = store.native_bytes(doc)?;
            let pending = store.root_dir().join("desktop-state.pending");
            FileVaultStore::write_atomic(&pending, &bytes)?;
            updates.push((REVISION, Some(format!("{:x}", Sha256::digest(&bytes)))));
            self.db.commit(&updates)?;
            // The pending file is recoverable once the batch has committed.
            let _ = fs::rename(pending, store.vault_file_path());
        }
        if let Some(restored) = restored {
            *slots = restored;
        }
        slots.extend(repaired_slots);
        dirty.clear();
        if changed || current["bookmarkRevision"] != next["bookmarkRevision"] {
            *self.vault_modified.lock().unwrap() = Some(std::time::SystemTime::now());
        }
        *current = next;
        Ok(())
    }
}
const LOCAL_METADATA: &[(&str, &str)] = &[
    ("netcatty_manual_forward_ids_v1", "manualForwardIds"),
    ("netcatty_local_restore_id_v1", "localRestoreId"),
    ("netcatty_pending_password_deletions_v1", "pendingHostPasswordDeletions"),
];

impl FileVaultStore {
    pub fn vault_modified(&self) -> Option<std::time::SystemTime> {
        if let Some(data) = &self.desktop {
            return *data.vault_modified.lock().unwrap();
        }
        fs::metadata(self.vault_file_path()).ok()?.modified().ok()
    }

    pub fn desktop_lock_record(root: &Path) -> Result<Value, DomainError> {
        browser::lock_record(root)
    }

    pub fn connect_installed_desktop(choose_shared: impl FnOnce() -> bool) -> Result<(), DomainError> {
        let local = crate::profile_directory::profile_directory().ok_or_else(invalid)?;
        // Settings or update validation may have failed after LevelDB was
        // attached. Reuse its exclusive handle only for the same database.
        if let Some((path, data)) = ACTIVE.get() {
            if path != &local || data.root != local || !data.db.same_directory(&data.root)? {
                return Err(invalid());
            }
            check_vault_apply(data.db.startup()?.read(APPLY_IN_PROGRESS)?)?;
            return Ok(());
        }
        if let Some(path) = UNATTACHED.get() {
            if path != &local { return Err(invalid()); }
            return db::require_unattached(&local);
        }
        // The updater can launch us before Chromium closes Local Storage.
        // Wait on that lock alone and never reopen LOCK after attachment:
        // closing another descriptor drops our process's POSIX lock.
        #[cfg(any(windows, target_os = "linux"))]
        if local.join("Local Storage/leveldb/LOCK").try_exists().map_err(|_| invalid())? {
            indexed_db::wait_for_handoff(&local, false).map_err(|_| invalid())?;
        }
        let attached = Self::connect_profile(local.clone(), local.clone(), choose_shared, || {
            (Arc::new(KeyringSecretStore::with_service(format!("{ELECTRON_NAME} Safe Storage"))),
             Arc::new(ProfileSecrets::current("vault")))
        })?;
        if !attached {
            db::require_unattached(&local)?;
            UNATTACHED.set(local).map_err(|_| invalid())?;
        }
        Ok(())
    }

    fn connect_profile(
        root: PathBuf,
        local: PathBuf,
        choose_shared: impl FnOnce() -> bool,
        stores: impl FnOnce() -> (Arc<dyn SecretStore>, Arc<dyn SecretStore>),
    ) -> Result<bool, DomainError> {
        if root != local && !db::installed(&root, &local)? {
            browser::remember_source(&root, &local);
            return Ok(false);
        }
        let (system, other) = stores();
        let attached = if let Some(data) = Desktop::open_with_seed(root.clone(), &local, system, other, &INITIAL_SETTINGS, choose_shared)? {
            // A read-only session may never write a history sidecar. Remember
            // attachment without manufacturing history or touching either vault.
            if root != local && !db::attached(&local)? {
                Self::write_atomic(&local.join("desktop-selected"), b"electron\n")?;
            }
            ACTIVE.set((local.clone(), data)).map_err(|_| invalid())?;
            true
        } else {
            db::require_unattached(&local)?;
            browser::remember_source(&root, &local);
            false
        };
        Ok(attached)
    }

    /// Only identifiable host rows can be excluded from a cloud edit. Backups
    /// still require a complete view, including those rows.
    pub fn desktop_sync_incomplete(root: &Path) -> bool {
        let Some(data) = active(root) else { return Self::desktop_import_incomplete(root) };
        data.incomplete_outside_hosts.load(std::sync::atomic::Ordering::Acquire)
            || !matches!(Self::desktop_unread_hosts(root), Ok((_, false)))
    }

    /// Recompute on every attachment. A local edit does not prove that
    /// records outside the current projection have been recovered.
    pub fn desktop_import_incomplete(root: &Path) -> bool {
        if let Some(data) = active(root) {
            return data.incomplete.load(std::sync::atomic::Ordering::Acquire);
        }
        db::require_unattached(root).is_err()
            || (crate::profile_directory::profile_directory().as_deref() == Some(root)
                && UNATTACHED.get().map(PathBuf::as_path) != Some(root))
    }

    /// Seed the native settings file from Electron once. Never rewrite the
    /// full terminal settings blob, which can contain unknown desktop fields.
    pub fn seed_desktop_preferences(
        root: &Path,
        initial: &mut crate::models::SettingsDiskEnvelope,
    ) -> Result<(), DomainError> {
        if let Some(data) = active(root) {
            initial.revision = data.db.read("netcatty_settings_revision_v1")?.and_then(|s| s.parse().ok()).unwrap_or(0);
            if let Some(count) = Self::read_retention(data.as_ref())? { initial.local_ui.insert(RETENTION.into(), count.into()); }
            return Self::seed_from_db(data.as_ref(), initial);
        }
        if let Some((local, seed)) = INITIAL_SETTINGS.get().filter(|(path, _)| path == root) {
            if !local.join(SETTINGS_FILE_NAME).try_exists().map_err(|_| invalid())? {
                initial.clone_from(seed);
            }
        }
        Ok(())
    }

    pub fn save_desktop_session_restore(root: &Path, next: Option<String>) -> Result<(), DomainError> {
        active(root).ok_or_else(invalid)?.db.commit(&[(SESSION_RESTORE, next)])
    }

    /// A device-only snapshot. Never read session launches from sync payloads.
    pub fn desktop_session_restore(root: &Path) -> Result<Option<String>, DomainError> {
        let Some(data) = active(root) else { return Ok(None) };
        if data.db.read("netcatty_restore_previous_session_v1")?.as_deref() == Some("false") {
            return Ok(None);
        }
        let Some(raw) = data.db.read(SESSION_RESTORE)? else { return Ok(None) };
        let Ok(mut snapshot) = serde_json::from_str::<Value>(&raw) else { return Ok(None) };
        let Some(rows) = snapshot.get_mut("sessions").and_then(Value::as_array_mut) else { return Ok(None) };
        // Never convert a legacy launch into an independent direct connection
        // when the shared host needs repair or explicit manual selection.
        rows.retain(|row| !row["hostId"].as_str().is_some_and(|id| data.blocked_sessions.contains(id)));
        // Older snapshots omitted the protocol. Only consult matching hosts
        // in the active device profile, never copy host credentials or commands.
        let view = data.view.lock().map_err(|_| invalid())?;
        let hosts: std::collections::HashMap<_, _> = view.get("hosts")
            .and_then(Value::as_array).into_iter().flatten()
            .filter_map(|h| Some((h["id"].as_str()?, h))).collect();
        for row in rows {
            let Some(host) = row["hostId"].as_str().and_then(|id| hosts.get(id)) else { continue };
            if row["protocol"].is_null() {
                row["protocol"] = host["protocol"].clone();
            }
            if row["protocol"] == "local" && host["protocol"] == "local"
                && row["localStartDir"].is_null() {
                row["localStartDir"] = host["localStartDir"].clone();
            }
        }
        Ok(Some(snapshot.to_string()))
    }

    pub fn desktop_profile_attached(root: &Path) -> bool {
        active(root).is_some()
    }

    pub fn desktop_nav(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read("netcatty_vault_nav_config_v1"))
    }

    pub fn save_desktop_nav(root: &Path, layout: &Value) -> Result<(), DomainError> {
        let data = active(root).ok_or_else(invalid)?;
        data.db.commit(&[("netcatty_vault_nav_config_v1", Some(layout.to_string()))])
    }

    pub fn desktop_remote_audit(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read(REMOTE_AUDIT))
    }

    pub fn desktop_shared_folders(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read(SHARED_FOLDERS))
    }

    pub fn save_desktop_shared_folders(root: &Path, host: &str, folders: &Value) -> Result<(), DomainError> {
        let data = active(root).ok_or_else(invalid)?;
        let _guard = data.view.lock().map_err(|_| invalid())?;
        let mut hosts = data.db.read(SHARED_FOLDERS)?.map(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s))
            .transpose().map_err(|_| invalid())?.unwrap_or_default();
        if folders.as_array().is_some_and(Vec::is_empty) {
            hosts.remove(host);
        } else {
            hosts.insert(host.into(), folders.clone());
        }
        data.db.commit(&[(SHARED_FOLDERS, (!hosts.is_empty()).then(|| Value::Object(hosts).to_string()))])
    }

    pub fn save_desktop_remote_audit(root: &Path, rows: Vec<Value>) -> Result<(), DomainError> {
        let data = active(root).ok_or_else(invalid)?;
        data.db.commit(&[(REMOTE_AUDIT, (!rows.is_empty()).then(|| Value::Array(rows).to_string()))])
    }

    /// A shared profile without pins is distinct from a native-only profile.
    pub fn desktop_remote_certs(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read(REMOTE_CERTS))
    }

    pub fn save_desktop_remote_certs(
        root: &Path,
        expected: Option<&str>,
        next: String,
    ) -> Result<(), DomainError> {
        let data = active(root).ok_or_else(invalid)?;
        let _guard = data.view.lock().map_err(|_| invalid())?;
        if data.db.read(REMOTE_CERTS)?.as_deref() != expected {
            return Err(invalid());
        }
        data.db.commit(&[(REMOTE_CERTS, Some(next))])
    }

    pub fn desktop_panel_preset(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read(crate::side_panel::preset::PRESET_KEY))
    }

    pub fn save_desktop_panel_preset(
        root: &Path,
        raw: Option<String>,
    ) -> Result<bool, DomainError> {
        let Some(data) = active(root) else {
            return Ok(false);
        };
        let _guard = data.view.lock().map_err(|_| invalid())?;
        data.db
            .commit(&[(crate::side_panel::preset::PRESET_KEY, raw)])?;
        Ok(true)
    }

    pub fn desktop_panel_position(root: &Path) -> Option<Result<Option<String>, DomainError>> {
        active(root).map(|data| data.db.read(crate::side_panel::SIDE_PANEL_POSITION_KEY))
    }

    pub fn save_desktop_panel_position(root: &Path, position: &str) -> Result<bool, DomainError> {
        let Some(data) = active(root) else {
            return Ok(false);
        };
        // Serialize origin byte-count changes with vault and AI writes.
        let _guard = data.view.lock().map_err(|_| invalid())?;
        data.db.commit(&[(
            crate::side_panel::SIDE_PANEL_POSITION_KEY,
            Some(position.to_owned()),
        )])?;
        Ok(true)
    }

    pub fn desktop_lock_path(root: &Path) -> Option<PathBuf> {
        active(root).map(|data| data.root.join("app-lock-settings.json"))
    }
}

#[cfg(all(target_os="macos", feature = "desktop-fixtures"))]
impl FileVaultStore {
    pub fn connect_update_fixture(root: &Path, local: &Path, values: Option<&[(&str, &str)]>) -> Result<(), DomainError> {
        Self::connect_choice_fixture(root, local, values, || panic!("unexpected vault choice"))
    }

    pub fn connect_choice_fixture(
        root: &Path, local: &Path, values: Option<&[(&str, &str)]>, choose_shared: impl FnOnce() -> bool,
    ) -> Result<(), DomainError> {
        assert_eq!(fs::read(root.join("fixture-only")).unwrap(), b"Netcatty");
        if let Some(values) = values {
            db::install_fixture(root, values);
        }
        Self::connect_profile(root.into(), local.into(), choose_shared, || {
            let memory = Arc::new(MemorySecretStore::default());
            (memory.clone(), memory)
        }).map(|_| ())
    }

    /// Exercise the installed-profile fallback without consulting a system keychain.
    pub fn desktop_preferences_fixture(root: &Path, local: &Path) -> Result<(), DomainError> {
        if fs::read(root.join("fixture-only")).map_err(|_| invalid())? != b"Netcatty" {
            return Err(invalid());
        }
        let memory = Arc::new(MemorySecretStore::default());
        if Desktop::open_with_seed(root.into(), local, memory.clone(), memory, &INITIAL_SETTINGS, || false)?.is_some() {
            return Err(invalid());
        }
        Ok(())
    }

    /// Test-only constructor. Use the same fake Keychain as Electron's test switch.
    pub fn desktop_fixture(
        root: &Path,
        local: PathBuf,
        allowed: bool,
    ) -> Result<Self, DomainError> {
        if fs::read(root.join("fixture-only")).map_err(|_| invalid())? != b"Netcatty" {
            return Err(invalid());
        }
        let system = Arc::new(MemorySecretStore::default());
        if allowed {
            system.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "mock_password")?;
        }
        let data = Desktop::open(root.into(), &local, system.clone(), system.clone())?
            .ok_or_else(invalid)?;
        let mut fixtures = FIXTURES.lock().unwrap();
        fixtures.retain(|_, weak| weak.strong_count() > 0);
        fixtures.insert(local.clone(), Arc::downgrade(&data));
        Ok(Self {
            desktop: Some(data),
            device: Some(Device::new(local.clone(), system)),
            root_dir: local,
        })
    }
}

#[cfg(all(target_os="macos", test))]
mod tests;
#[cfg(test)]
#[path = "desktop/seed_tests.rs"]
mod seed_tests;

fn decode(bytes: &[u8]) -> Result<String, DomainError> {
    match bytes.split_first() {
        Some((1, b)) => Ok(b.iter().copied().map(char::from).collect()),
        Some((0, b)) if b.len() % 2 == 0 => {
            char::decode_utf16(b.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])))
                .collect::<Result<String, _>>()
                .map_err(|_| invalid())
        }
        _ => Err(invalid()),
    }
}
