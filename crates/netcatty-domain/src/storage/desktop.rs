//! macOS shares the installed profile. Linux and Windows import a read-only snapshot. Chromium and GPUI must not have concurrent
//! writers. Only the app's own origin and explicitly supported keys are used.
use super::*;
use serde_json::{json, Value};
#[cfg(target_os = "macos")]
use std::sync::{Arc, OnceLock};
#[cfg(target_os = "macos")]
mod ai;
pub(super) mod backups;
mod chat;
mod completions;
pub(super) mod browser;
#[cfg(any(target_os = "linux", windows, test))]
pub(super) mod address_book;
#[cfg(any(target_os = "linux", windows))]
mod first_run;
#[cfg(windows)]
mod windows_io;
#[cfg(any(target_os = "linux", windows))]
use first_run::{Desktop, Db};
#[cfg(target_os = "macos")]
mod db;
#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "desktop/test_db.rs"]
mod db;
mod display;
#[cfg(target_os = "macos")]
mod fields;
mod indexed_db;
mod preferences;
mod seed;
#[cfg(target_os = "macos")]
mod records;
mod hosts;
mod sftp;
mod shortcuts;
mod terminal;
use crate::models::{SETTINGS_FILE_NAME, SettingsDiskEnvelope};
#[cfg(target_os = "macos")]
use db::Db;
#[cfg(target_os = "macos")]
use fields::Fields;

// Electron uses its lowercase package name for both the profile and Keychain.
#[cfg(not(windows))]
const ELECTRON_NAME: &str = "netcatty";
// Chromium uses the package name plus " Key" as the macOS item account.
#[cfg(target_os = "macos")]
const ELECTRON_KEYCHAIN_ACCOUNT: &str = "netcatty Key";
#[cfg(target_os = "macos")]
const SESSION_RESTORE: &str = "netcatty_session_restore_v1";
#[cfg(target_os = "macos")]
const REMOTE_AUDIT: &str = "netcatty_remote_desktop_ai_audit_v1";
#[cfg(target_os = "macos")]
const REMOTE_CERTS: &str = "netcatty_known_remote_desktop_certs_v1";
const RETENTION: &str = "netcatty_local_vault_backup_max_count_v1";
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
type PreferenceSeed = OnceLock<(PathBuf, Box<SettingsDiskEnvelope>)>;
#[cfg(target_os = "macos")]
static INITIAL_SETTINGS: PreferenceSeed = OnceLock::new();
#[cfg(target_os = "macos")]
static UPDATE_OPT_OUT: OnceLock<PathBuf> = OnceLock::new();

#[cfg(target_os = "macos")]
fn remember_update_opt_out(root: &Path, local: &Path) {
    use std::io::Read;
    if !matches!(browser::unlocked(root), Ok(true)) {
        return;
    }
    let Ok(file) = indexed_db::open(&root.join("auto-update-pref.json")) else {
        return;
    };
    let mut bytes = Vec::new();
    if file.take(65537).read_to_end(&mut bytes).is_ok()
        && bytes.len() <= 65536
        && serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["enabled"] == false)
    {
        // Do not create settings.json: the Chromium profile may arrive later.
        let _ = UPDATE_OPT_OUT.set(local.to_owned());
    }
}

#[cfg(target_os = "macos")]
static ACTIVE: OnceLock<(PathBuf, Arc<Desktop>)> = OnceLock::new();
#[cfg(target_os = "macos")]
// Only a successful installed-profile connection may record this proof.
// The absence of ACTIVE alone could mean connection was never attempted.
static UNATTACHED: OnceLock<PathBuf> = OnceLock::new();
#[cfg(all(target_os="macos", feature = "desktop-fixtures"))]
static FIXTURES: Mutex<BTreeMap<PathBuf, std::sync::Weak<Desktop>>> = Mutex::new(BTreeMap::new());
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
pub(super) struct Desktop {
    db: Db,
    root: PathBuf,
    fields: Fields,
    slots: Mutex<records::Slots>,
    other: Arc<dyn SecretStore>,
    view: Mutex<Value>,
    dirty: Mutex<std::collections::BTreeSet<&'static str>>,
}
#[cfg(target_os = "macos")]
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
        let ai = ai::read(&reader)?;
        let mut view = json!({});
        for (name, field) in names() {
            let Some(raw) = reader.read(name)? else {
                continue;
            };
            view[field] = serde_json::from_str(&raw).map_err(|_| invalid())?;
        }
        // A notes-only or snippets-only profile is a real vault too. Preferences
        // alone are not a vault marker (Electron writes defaults on first start).
        if view.as_object().is_none_or(|map| map.is_empty())
            && ai.get("providers").is_none()
            && ai.get("webSearchConfig").is_none()
            && !reader.contains("netcatty_shell_history_v1")?
            && !reader.contains(completions::HISTORY)?
            && reader.read(completions::CLEARED)?.as_deref() != Some("true")
            && reader.read(completions::LOCAL_SEEDED)?.as_deref() != Some("true")
            && !reader.contains("netcatty_connection_logs_v1")?
            && !reader.contains(REMOTE_CERTS)?
            && !reader.contains(REMOTE_AUDIT)?
            && !reader.read(SESSION_RESTORE)?
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .is_some_and(|v| v["version"] == 1 && v["activeTabId"].is_string()
                    && v["tabOrder"].is_array() && v["sessions"].is_array()
                    && v["workspaces"].is_array()
                    && ["sessions", "workspaces"].iter().any(|key|
                        v[*key].as_array().is_some_and(|rows| !rows.is_empty())))
            && !indexed_db::exists(&root)
            && !indexed_db::has_legacy(&reader, &root)?
        {
            drop(reader);
            // Read only supported preferences under the existing database lock.
            // An existing native file always wins, even if it cannot be parsed.
            if !local.join(SETTINGS_FILE_NAME).try_exists().map_err(|_| invalid())?
                && !local.join("desktop-state.json").try_exists().map_err(|_| invalid())?
            {
                let initial = FileVaultStore::standalone_preferences(&db, local)?;
                seed.set((local.to_owned(), initial)).map_err(|_| invalid())?;
            }
            return Ok(None);
        }
        drop(reader);
        // Decide before opening any sealed field or publishing a shared handle.
        let dual = !db::attached(local)?
            && local.join(VAULT_FILE_NAME).try_exists().map_err(|_| invalid())?;
        if dual && !choose_shared() {
            return Ok(None);
        }
        let fields = Fields::new(keychain);
        let mut slots = records::Slots::new();
        for (_, field) in names() {
            if let Some(rows) = view.get_mut(field) {
                records::unpack(&fields, field, rows, &mut slots)?;
            }
        }
        // Validate before anything can be saved through the new handle.
        let payload: SyncPayload = serde_json::from_value(view).map_err(|_| invalid())?;
        let mut view = serde_json::to_value(payload).map_err(|_| invalid())?;
        // An absent Electron key also overrides stale native sidecar metadata.
        if view.get("managedSources").is_none() {
            view["managedSources"] = json!([]);
        }
        view["ai"] = ai;
        let data = Self {
            db,
            root,
            fields,
            slots: Mutex::new(slots),
            other,
            view: Mutex::new(view),
            dirty: Mutex::default(),
        };
        fs::create_dir_all(local).map_err(|_| invalid())?;
        data.recover(local)?;
        Ok(Some(Arc::new(data)))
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
        if self.read_history(doc)? {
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
        self.recover(store.root_dir())?;
        let mut current = self.view.lock().map_err(|_| invalid())?;
        let mut next = json!({});
        let mut updates = Vec::new();
        next["ai"] = current["ai"].clone();
        if let Some(incoming) = doc
            .pointer_mut("/payload/settings/ai")
            .and_then(Value::as_object_mut)
        {
            ai::stage(&self.fields, &mut next["ai"], incoming, &mut updates)?;
        }
        let mut slots = self.slots.lock().map_err(|_| invalid())?;
        let mut dirty = self.dirty.lock().map_err(|_| invalid())?;
        for (name, field) in names() {
            let rows = doc["payload"]
                .get_mut(field)
                .map(|v| std::mem::replace(v, json!([])))
                .unwrap_or(json!([]));
            if restored.is_none() && !dirty.contains(field) && current.get(field) == Some(&rows) {
                next[field] = rows;
                continue;
            }
            let mut encoded = rows.clone();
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
                    records::preserve(original, field, &mut encoded)?;
                }
                if old.as_ref() != Some(&encoded) {
                    updates.push((name, Some(encoded.to_string())));
                }
            }
        }
        let bytes = store.native_bytes(doc)?;
        if updates.is_empty() {
            FileVaultStore::write_atomic(&store.vault_file_path(), &bytes)?;
        } else {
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
        dirty.clear();
        *current = next;
        Ok(())
    }
}
#[cfg(target_os = "macos")]
impl FileVaultStore {
    pub fn connect_installed_desktop(choose_shared: impl FnOnce() -> bool) -> Result<(), DomainError> {
        let base = dirs::config_dir().ok_or_else(invalid)?;
        let local = crate::profile_directory::profile_directory().ok_or_else(invalid)?;
        let attached = Self::connect_profile(base.join(ELECTRON_NAME), local.clone(), choose_shared, || {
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
        if !db::installed(&root, &local)? {
            remember_update_opt_out(&root, &local);
            browser::remember_source(&root, &local);
            return Ok(false);
        }
        let (system, other) = stores();
        let attached = if let Some(data) = Desktop::open_with_seed(root.clone(), &local, system, other, &INITIAL_SETTINGS, choose_shared)? {
            // A read-only session may never write a history sidecar. Remember
            // attachment without manufacturing history or touching either vault.
            if !db::attached(&local)? {
                Self::write_atomic(&local.join("desktop-selected"), b"electron\n")?;
            }
            ACTIVE.set((local.clone(), data)).map_err(|_| invalid())?;
            true
        } else {
            db::require_unattached(&local)?;
            browser::remember_source(&root, &local);
            false
        };
        remember_update_opt_out(&root, &local);
        Ok(attached)
    }

    pub fn desktop_update_opt_out(local: &Path) -> bool {
        UPDATE_OPT_OUT.get().is_some_and(|path| path == local)
    }

    /// Seed the native settings file from Electron once. Never rewrite the
    /// full terminal settings blob, which can contain unknown desktop fields.
    pub fn seed_desktop_preferences(
        root: &Path,
        initial: &mut crate::models::SettingsDiskEnvelope,
    ) -> Result<(), DomainError> {
        if let Some(data) = active(root) {
            return Self::seed_from_db(&data.db, initial);
        }
        if let Some((local, seed)) = INITIAL_SETTINGS.get().filter(|(path, _)| path == root) {
            if !local.join(SETTINGS_FILE_NAME).try_exists().map_err(|_| invalid())? {
                initial.clone_from(seed);
            }
        }
        Ok(())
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

    pub fn desktop_remote_audit(root: &Path) -> Result<Option<String>, DomainError> {
        match active(root) {
            Some(data) => data.db.read(REMOTE_AUDIT),
            None => Ok(None),
        }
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
