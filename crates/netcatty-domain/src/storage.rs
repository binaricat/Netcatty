//! Atomic local vault persistence (`FileVaultStore`), OS Keychain secret store adapter
//! (`KeyringSecretStore`), backup/restore, and official Netcatty backup importer.

mod native;
mod backup_codec;
mod backup_transaction;
#[cfg(any(target_os="macos",target_os="linux",windows))]
mod desktop;
#[cfg(any(target_os="macos",target_os="linux",windows))]
pub use desktop::history::ChatHistory;
#[cfg(any(target_os="macos",target_os="linux",windows))]
pub use desktop::sync_handoff::{DesktopSync, Login as DesktopLogin};
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
pub use desktop::browser::BookmarkImport;
#[cfg(any(target_os = "linux", windows))]
pub use desktop::address_book::DesktopImport;
#[cfg(any(target_os = "linux", windows))]
pub use desktop::DesktopSystemUnlockPolicy;
#[cfg(test)]
mod native_tests;
mod device;
pub mod electron;
pub mod provider_fields;
pub use device::{Device, ProfileSecrets};

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::Utc;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::crypto::{CryptoService, WebCryptoCompatibleCrypto};
use crate::error::DomainError;
use crate::models::{BackupVersions, SyncPayload, SyncedFile, VaultBackupInfo, VaultSnapshot};

const VAULT_FILE_NAME: &str = "vault.json";
const BACKUPS_DIR_NAME: &str = "backups";
const KEYRING_SERVICE: &str = "netcatty-gpui";
const BACKUP_FILE_PREFIX: &str = "backup-";
const BACKUP_TEMP_PREFIX: &str = ".backup-";
const MAX_BACKUP_FILE_BYTES: u64 = 50 * 1024 * 1024;

/// Local vault persistence boundary.
pub trait VaultStore: Send + Sync {
    fn load_snapshot(&self) -> Result<VaultSnapshot, DomainError>;
    fn save_snapshot(&self, snapshot: &VaultSnapshot) -> Result<(), DomainError>;
    fn create_backup(&self, label: &str, retention: usize, key: &BackupKey) -> Result<Option<PathBuf>, DomainError> {
        self.create_versioned_backup(label, retention, key, BackupVersions::default())
    }
    fn create_versioned_backup(&self, label: &str, retention: usize, key: &BackupKey, versions: BackupVersions)
        -> Result<Option<PathBuf>, DomainError>;
    fn list_backups(&self) -> Result<Vec<VaultBackupInfo>, DomainError>;
    fn read_backup(&self, path: &Path, key: &BackupKey) -> Result<VaultSnapshot, DomainError>;
    fn restore_backup(&self, path: &Path, key: &BackupKey) -> Result<VaultSnapshot, DomainError>;
    fn prune_backups(&self, keep: usize) -> Result<usize, DomainError>;
    fn clear_backups(&self) -> Result<usize, DomainError>;
}

/// Native profile state. With an installed macOS profile attached, shared
/// collections are read from and written to the original Netcatty database.
#[derive(Clone)]
pub struct FileVaultStore {
    desktop: Option<std::sync::Arc<desktop::Desktop>>,
    device: Option<std::sync::Arc<Device>>,
    root_dir: PathBuf,
}

impl FileVaultStore {
    pub fn default_isolated() -> Result<Self, DomainError> {
        let root_dir = crate::profile_directory::profile_directory().ok_or_else(|| {
            DomainError::Storage("could not resolve platform application data directory".into())
        })?;
        Ok(Self::with_dir(root_dir))
    }

    pub fn with_dir(root_dir: PathBuf) -> Self {
        let device = Device::current().filter(|d| d.root == root_dir);
        Self {
            desktop: desktop::active(&root_dir),
            root_dir, device
        }
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn vault_file_path(&self) -> PathBuf {
        self.root_dir.join(VAULT_FILE_NAME)
    }

    pub fn initialize_if_absent(&self, initial: VaultSnapshot) -> Result<VaultSnapshot, DomainError> {
        let _lock = self.write_lock()?;
        if self.shares_desktop() || self.vault_file_path().exists() {
            return self.load_snapshot();
        }
        self.write_snapshot(&initial)?;
        Ok(initial)
    }

    /// Hold the per-vault lock across a read, mutation and atomic replacement.
    /// A separate stable lock file remains valid when the JSON file is renamed.
    pub fn edit_snapshot(&self, edit: impl FnOnce(&mut VaultSnapshot) -> Result<(), DomainError>) -> Result<(),DomainError> {
        self.edit_snapshot_if_changed(|snapshot| edit(snapshot).map(|_| true)).map(|_| ())
    }

    /// Return the latest snapshot even when the edit has no effect. The decision
    /// to skip a write must use the same locked revision as the edit itself.
    pub fn edit_snapshot_if_changed(
        &self,
        edit: impl FnOnce(&mut VaultSnapshot) -> Result<bool, DomainError>,
    ) -> Result<VaultSnapshot, DomainError> {
        let _lock = self.write_lock()?;
        let mut latest = self.load_snapshot()?;
        if edit(&mut latest)? {
            latest.payload.record_populated_collections();
            self.write_snapshot(&latest)?;
        }
        Ok(latest)
    }

    /// Edit only named JSON fields while retaining newer schema fields on untouched records.
    /// Parse the full result before committing, under the same lock as native window edits.
    pub fn edit_snapshot_fields(
        &self,
        edit: impl FnOnce(&mut serde_json::Value) -> Result<(), DomainError>,
    ) -> Result<VaultSnapshot, DomainError> {
        let _lock = self.write_lock()?;
        let parse = |e: serde_json::Error| DomainError::Storage(e.to_string());
        let mut json = self.current_doc()?;
        edit(&mut json)?;
        let result = serde_json::from_value(json.clone()).map_err(parse)?;
        self.write_json(json)?;
        Ok(result)
    }

    fn lock_file(&self)->Result<File,DomainError> {
        fs::create_dir_all(&self.root_dir).map_err(|e|DomainError::Storage(e.to_string()))?;
        let file=File::options().create(true).truncate(false).write(true).read(true).open(self.root_dir.join("vault.lock"))
            .map_err(|e|DomainError::Storage(format!("open vault lock: {e}")))?;
        Ok(file)
    }
    fn write_lock(&self)->Result<File,DomainError> {
        let file = self.lock_file()?;
        file.lock().map_err(|e|DomainError::Storage(format!("lock vault: {e}")))?;
        Ok(file)
    }
    fn write_snapshot(&self,snapshot:&VaultSnapshot)->Result<(),DomainError>{
        let json=serde_json::to_value(snapshot).map_err(|e|DomainError::Storage(format!("serialize vault snapshot: {e}")))?;
        self.write_json(json)
    }

    fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), DomainError> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| DomainError::Storage(format!("create dir {}: {e}", parent.display())))?;
        }
        let tmp_name = format!(
            ".{}.tmp.{}",
            target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("vault"),
            Uuid::new_v4()
        );
        let tmp_path = target.with_file_name(tmp_name);
        {
            let mut options=File::options();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut f = options.open(&tmp_path).map_err(|e| {
                DomainError::Storage(format!("create temp file {}: {e}", tmp_path.display()))
            })?;
            f.write_all(bytes).map_err(|e| {
                DomainError::Storage(format!("write temp file {}: {e}", tmp_path.display()))
            })?;
            f.sync_all().map_err(|e| {
                DomainError::Storage(format!("fsync temp file {}: {e}", tmp_path.display()))
            })?;
        }
        #[cfg(test)]
        native_tests::before_publish(&tmp_path, target);
        fs::rename(&tmp_path, target).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            DomainError::Storage(format!(
                "atomic rename {} -> {}: {e}",
                tmp_path.display(),
                target.display()
            ))
        })?;
        Ok(())
    }
}

impl VaultStore for FileVaultStore {
    fn load_snapshot(&self) -> Result<VaultSnapshot, DomainError> {
        serde_json::from_value(self.current_doc()?).map_err(|e|DomainError::Storage(format!("parse vault: {e}")))
    }

    fn save_snapshot(&self, snapshot: &VaultSnapshot) -> Result<(), DomainError> {
        let _lock=self.write_lock()?;
        self.write_snapshot(snapshot)
    }

    fn create_versioned_backup(
        &self, label: &str, retention: usize, key: &BackupKey, versions: BackupVersions,
    ) -> Result<Option<PathBuf>, DomainError> {
        self.create_backup_with_settings(label, retention, Some(key), versions, |_| Ok(()))
    }

    fn list_backups(&self) -> Result<Vec<VaultBackupInfo>, DomainError> {
        let shared = self.desktop.as_ref();
        if let Some(data) = shared {
            let mut list = Vec::new();
            data.add_backups(&mut list);
            return Ok(list);
        }
        let backups_dir = self.backups_dir();
        if !backups_dir.exists() {
            return Ok(Vec::new());
        }
        let mut list = Vec::new();
        for entry in fs::read_dir(&backups_dir).map_err(|e| {
            DomainError::Storage(format!("read backups dir {}: {e}", backups_dir.display()))
        })? {
            let entry = entry.map_err(|e| DomainError::Storage(e.to_string()))?;
            let path = entry.path();
            let is_backup = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(BACKUP_FILE_PREFIX));
            if !is_backup || path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            if !meta.is_file() || meta.len() > MAX_BACKUP_FILE_BYTES {
                continue;
            }
            let file_stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("backup")
                .to_string();
            let created_at_ms = parse_backup_timestamp(&file_stem).unwrap_or_else(|| {
                meta.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            });
            let label = backup_reason_label(&file_stem);
            let raw = backup_codec::read(&path).unwrap_or_default();
            let counts = listed_counts(&raw).unwrap_or_default();
            list.push(VaultBackupInfo {
                file_digest: backup_codec::digest(&raw),
                path,
                reason: label.clone(),
                label: file_stem,
                created_at_ms,
                bytes: meta.len(),
                versions: counts.versions.sanitized(),
                ai_session_count: counts.ai_sessions,
                setting_count: counts.settings,
                host_count: counts.hosts,
                key_count: counts.keys,
                snippet_count: counts.snippets,
                note_count: counts.notes,
                identity_count: counts.identities,
                port_forward_count: counts.port_forwards,
            });
        }
        list.sort_by(|a, b| {
            b.created_at_ms
                .cmp(&a.created_at_ms)
                .then_with(|| b.path.cmp(&a.path))
        });
        Ok(list)
    }

    fn read_backup(&self, path: &Path, key: &BackupKey) -> Result<VaultSnapshot, DomainError> {
        if let Some(data) = &self.desktop {
            if !self.is_desktop_backup(path) { return Err(DomainError::Storage("Unknown backup".into())); }
            return Ok(VaultSnapshot { payload: data.read_backup_payload(path, None)?, ..Default::default() });
        }
        let raw = backup_codec::read(path)?;
        let mut snapshot = decode_backup(&raw, path, Some(key))?;
        crate::models::repair_duplicate_note_ids(&mut snapshot.payload.notes);
        Ok(snapshot)
    }

    fn restore_backup(&self, path: &Path, key: &BackupKey) -> Result<VaultSnapshot, DomainError> {
        let _guard = self.write_lock()?;
        let payload = self.read_backup(path, key)?.payload;
        self.commit_restored(VaultSnapshot { payload, ..self.load_snapshot()? })
    }

    fn prune_backups(&self, keep: usize) -> Result<usize, DomainError> {
        let _guard = self.write_lock()?;
        self.prune_locked(keep, None)
    }

    fn clear_backups(&self) -> Result<usize, DomainError> {
        let _guard = self.lock_file()?;
        _guard.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => DomainError::SyncBlocked("vault busy".into()),
            std::fs::TryLockError::Error(e) => DomainError::Storage(e.to_string()),
        })?;
        let backups_dir = self.backups_dir();
        if !backups_dir.exists() {
            return Ok(0);
        }
        let shared = self.desktop.as_ref();
        if !backups_dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            || shared.is_some_and(|data| data.backup_directory().is_none()) {
            return Err(DomainError::Storage("Invalid local backup directory".into()));
        }
        let mut deleted = 0;
        let mut failed = 0;
        for entry in fs::read_dir(&backups_dir).map_err(|e| {
            DomainError::Storage(format!("read backups dir {}: {e}", backups_dir.display()))
        })? {
            let entry = entry.map_err(|e| DomainError::Storage(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let (is_backup, is_interrupted) = if self.shares_desktop() {
                (name.starts_with("vault-backup-") && name.ends_with(".json"),
                 (name.starts_with("vault-backup-") && name.contains(".json.tmp-")) ||
                 (name.starts_with(".vault-backup-") && name.contains(".json.tmp.")))
            } else {
                (name.starts_with(BACKUP_FILE_PREFIX) && name.ends_with(".json"),
                 name.starts_with(BACKUP_TEMP_PREFIX) && name.contains(".tmp."))
            };
            if !(is_backup || is_interrupted) {
                continue;
            }
            match fs::remove_file(entry.path()) {
                Ok(()) => deleted += 1,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => failed += 1,
            }
        }
        if failed > 0 {
            return Err(DomainError::Storage(format!(
                "Could not delete {failed} vault backup file(s)."
            )));
        }
        Ok(deleted)
    }
}

pub type BackupKey = [u8; 32];

pub const VAULT_BACKUP_DECRYPT_FAILED: &str = "VAULT_BACKUP_DECRYPT_FAILED";
const BACKUP_ENVELOPE_FORMAT: &str = "netcatty-local-backup-gzip-v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupCounts {
    #[serde(default)]
    versions: BackupVersions,
    #[serde(default)]
    ai_sessions: usize,
    #[serde(default)]
    settings: usize,
    hosts: usize,
    keys: usize,
    snippets: usize,
    notes: usize,
    identities: usize,
    port_forwards: usize,
}

impl BackupCounts {
    fn of(payload: &SyncPayload) -> Self {
        // Match SyncPayload serialization. A partial wire object takes precedence
        // over the defaults filled by AppSettings deserialization.
        let serialized;
        let settings = if let Some(raw) = &payload.raw_settings_json {
            Some(raw)
        } else {
            serialized = payload.settings.as_ref().and_then(|s| serde_json::to_value(s).ok());
            serialized.as_ref()
        };
        Self {
            versions: BackupVersions::default(),
            ai_sessions: payload.ai_sessions.as_ref().map_or(0, Vec::len),
            settings: settings.and_then(|s| s.as_object())
                .map_or(0, |s| s.values().filter(|v| !v.is_null()).count()),
            hosts: payload.hosts.len(),
            keys: payload.keys.len(),
            snippets: payload.snippets.len(),
            notes: payload.notes.len(),
            identities: payload.identities.len(),
            port_forwards: payload.port_forwarding_rules.len(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupEnvelope {
    format: String,
    counts: BackupCounts,
    nonce: String,
    ciphertext: String,
}

pub fn generate_backup_key() -> BackupKey {
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    key
}

pub fn encode_backup_key(key: &BackupKey) -> String {
    BASE64.encode(key)
}

pub fn decode_backup_key(encoded: &str) -> Option<BackupKey> {
    BASE64.decode(encoded).ok()?.try_into().ok()
}

fn encode_backup(snapshot: &VaultSnapshot, key: &BackupKey, versions: BackupVersions) -> Result<Vec<u8>, DomainError> {
    let compressed = backup_codec::compress(snapshot)?;
    let mut nonce = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| DomainError::Crypto(e.to_string()))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), compressed.as_slice())
        .map_err(|_| DomainError::Crypto("encrypt vault backup".into()))?;
    let envelope = BackupEnvelope {
        format: BACKUP_ENVELOPE_FORMAT.into(),
        counts: BackupCounts { versions: versions.sanitized(), ..BackupCounts::of(&snapshot.payload) },
        nonce: BASE64.encode(nonce),
        ciphertext: BASE64.encode(ciphertext),
    };
    serde_json::to_vec_pretty(&envelope).map_err(|e| DomainError::Storage(format!("serialize backup: {e}")))
}

fn is_envelope(value: &serde_json::Value) -> bool {
    value.get("format").and_then(serde_json::Value::as_str) == Some(BACKUP_ENVELOPE_FORMAT)
}

fn decode_backup(raw: &[u8], path: &Path, key: Option<&BackupKey>) -> Result<VaultSnapshot, DomainError> {
    let parse = |e: serde_json::Error| DomainError::Storage(format!("parse backup {}: {e}", path.display()));
    let value: serde_json::Value = serde_json::from_slice(raw).map_err(parse)?;
    if !is_envelope(&value) {
        if value.get("format").is_some() || value.get("payload").is_none() {
            return Err(DomainError::Storage("unrecognized local backup format".into()));
        }
        return serde_json::from_value(value).map_err(parse);
    }
    let envelope: BackupEnvelope = serde_json::from_value(value).map_err(parse)?;
    let decrypted = key.and_then(|key| decrypt_envelope(&envelope, key))
        .ok_or_else(|| DomainError::Crypto(VAULT_BACKUP_DECRYPT_FAILED.into()))?;
    serde_json::from_slice(&backup_codec::expand(&decrypted)?).map_err(parse)
}

fn decrypt_envelope(envelope: &BackupEnvelope, key: &BackupKey) -> Option<Vec<u8>> {
    let nonce = BASE64.decode(&envelope.nonce).ok()?;
    if nonce.len() != 12 {
        return None;
    }
    let ciphertext = BASE64.decode(&envelope.ciphertext).ok()?;
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(Nonce::from_slice(&nonce), ciphertext.as_slice()).ok()
}

fn listed_counts(raw: &[u8]) -> Option<BackupCounts> {
    let value: serde_json::Value = serde_json::from_slice(raw).ok()?;
    if is_envelope(&value) {
        return serde_json::from_value::<BackupEnvelope>(value).ok().map(|envelope| envelope.counts);
    }
    serde_json::from_value::<VaultSnapshot>(value).ok().map(|snapshot| BackupCounts::of(&snapshot.payload))
}

/// Digest of a payload used to skip a backup identical to the newest one. The top-level
/// `syncedAt` is excluded so payloads taken seconds apart with the same content match.
pub fn payload_fingerprint(payload: &SyncPayload) -> Result<String, DomainError> {
    let mut value = serde_json::to_value(payload)
        .map_err(|e| DomainError::Storage(format!("serialize backup payload: {e}")))?;
    if let Some(object) = value.as_object_mut() {
        object.remove("syncedAt");
    }
    let bytes = serde_json::to_vec(&value)
        .map_err(|e| DomainError::Storage(format!("serialize backup payload: {e}")))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}


fn backup_reason_label(stem: &str) -> String {
    let Some(rest) = stem.strip_prefix("backup-") else {
        return "manual".into();
    };
    match rest.split_once('-') {
        Some((_, label)) if matches!(label, "manual" | "app_version_change" | "before_restore") => {
            label.to_owned()
        }
        _ => "manual".into(),
    }
}

fn parse_backup_timestamp(stem: &str) -> Option<i64> {
    let rest = stem.strip_prefix("backup-")?;
    let ts_part = rest.split('-').next()?;
    ts_part.parse::<i64>().ok()
}

/// Import an official Netcatty backup JSON file — supports:
/// 1. Plain `SyncPayload` JSON
/// 2. Wrapped `VaultSnapshot` JSON
/// 3. Encrypted `SyncedFile` JSON (requires `master_password`)
pub fn import_official_netcatty_backup(
    raw_json: &str,
    master_password: Option<&str>,
) -> Result<SyncPayload, DomainError> {
    let value: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| DomainError::Import(format!("invalid Netcatty backup JSON: {e}")))?;

    // Encrypted SyncedFile envelope (`{ meta: { algorithm: "AES-256-GCM", ... }, payload: "..." }`)
    if value.get("meta").is_some() && value.get("payload").and_then(|v| v.as_str()).is_some() {
        let synced: SyncedFile = serde_json::from_value(value)
            .map_err(|e| DomainError::Import(format!("invalid encrypted backup envelope: {e}")))?;
        let pwd = master_password.ok_or_else(|| {
            DomainError::DecryptionFailed
        })?;
        return WebCryptoCompatibleCrypto.decrypt_sync_payload(&synced, pwd);
    }

    // Wrapped VaultSnapshot (`{ schemaVersion, payload: { hosts: ... } }`)
    if value.get("schemaVersion").is_some() && value.get("payload").is_some() {
        let snap: VaultSnapshot = serde_json::from_value(value)
            .map_err(|e| DomainError::Import(format!("invalid VaultSnapshot backup: {e}")))?;
        return Ok(snap.payload);
    }

    // Plain SyncPayload
    serde_json::from_value::<SyncPayload>(value)
        .map_err(|e| DomainError::Import(format!("invalid Netcatty SyncPayload backup: {e}")))
}

/// Secret storage boundary for host passwords, SSH key passphrases, and master key material.
pub trait CredentialFields: Send + Sync {
    fn protect(&self, text: &str) -> Result<String, DomainError>;
    fn reveal(&self, text: &str) -> Result<String, DomainError>;
}

pub trait SecretStore: Send + Sync {
    #[cfg(target_os = "macos")]
    fn add_if_absent(&self, _key: &str, _value: &str) -> Result<(), DomainError> {
        Err(DomainError::SecretStore("Keychain unavailable".into()))
    }
    #[cfg(target_os = "macos")]
    fn get_without_prompt(&self, _key: &str) -> Result<Option<String>, DomainError> { Ok(None) }
    /// A passive status check must never prompt the OS. Only an explicit
    /// refresh can recheck existing protection, without creating a key.
    fn protection_available(&self, _refresh: bool) -> Option<bool> { None }
    fn credential_fields(&self) -> Option<&dyn CredentialFields> { None }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError>;
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError>;
    fn delete_secret(&self, key: &str) -> Result<(), DomainError>;
}

/// Native OS keychain adapter powered by `keyring 4.2` (macOS Keychain, Linux Secret Service, WinCred).
#[derive(Debug, Clone)]
pub struct KeyringSecretStore {
    service: String,
}

// SecKeychain's interaction policy is process-wide. Never let a background
// lookup suppress an interactive operation or wait for an open prompt.
#[cfg(target_os = "macos")]
static KEYCHAIN_UI: std::sync::RwLock<()> = std::sync::RwLock::new(());

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self {
            service: KEYRING_SERVICE.to_string(),
        }
    }
}

impl KeyringSecretStore {
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn with_entry<T: Send>(
        &self,
        key: &str,
        action: impl FnOnce(&keyring::Entry) -> Result<T, keyring::Error> + Send,
    ) -> Result<T, DomainError> {
        #[cfg(target_os = "macos")]
        let _interactive = KEYCHAIN_UI.read().map_err(|_| DomainError::SecretStore("Keychain unavailable".into()))?;
        let run = || {
            keyring::Entry::new(&self.service, key)
                .and_then(|entry| action(&entry))
                .map_err(|e| DomainError::SecretStore(e.to_string()))
        };
        #[cfg(target_os = "linux")]
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                return tokio::task::block_in_place(run);
            }
            return std::thread::scope(|scope| {
                scope.spawn(run).join().map_err(|_| {
                    DomainError::SecretStore("Secret Service worker failed".into())
                })?
            });
        }
        run()
    }
}

impl SecretStore for KeyringSecretStore {
    #[cfg(target_os = "macos")]
    fn add_if_absent(&self, key: &str, value: &str) -> Result<(), DomainError> {
        use security_framework::os::macos::keychain::SecKeychain;
        let _interactive = KEYCHAIN_UI.read().map_err(|_| DomainError::SecretStore("Keychain unavailable".into()))?;
        SecKeychain::default().and_then(|chain| chain.add_generic_password(&self.service, key, value.as_bytes()))
            .map_err(|e| DomainError::SecretStore(e.to_string()))
    }

    #[cfg(target_os = "macos")]
    fn get_without_prompt(&self, key: &str) -> Result<Option<String>, DomainError> {
        use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
        use security_framework::os::macos::keychain::SecKeychain;
        let Ok(_exclusive) = KEYCHAIN_UI.try_write() else { return Ok(None) };
        // skip_authenticated_items alone still prompts for legacy login-keychain ACLs.
        let _no_ui = match SecKeychain::user_interaction_allowed() {
            Ok(true) => Some(SecKeychain::disable_user_interaction().map_err(|e| DomainError::SecretStore(e.to_string()))?),
            Ok(false) => None,
            Err(_) => return Ok(None),
        };
        let mut items = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(&self.service)
            .account(key)
            .skip_authenticated_items(true)
            .load_data(true)
            .search()
            .map_err(|e| DomainError::SecretStore(e.to_string()))?;
        match items.pop() {
            Some(SearchResult::Data(data)) if items.is_empty() => Ok(String::from_utf8(data).ok()),
            _ => Ok(None),
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        self.with_entry(key, |entry| entry.set_password(value))
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.with_entry(key, |entry| match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e),
        })
    }

    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        self.with_entry(key, |entry| match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e),
        })
    }
}

/// In-memory `SecretStore` for deterministic unit tests without touching the OS keychain.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    entries: Mutex<BTreeMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    #[cfg(all(test, target_os = "macos"))]
    fn add_if_absent(&self, key: &str, value: &str) -> Result<(), DomainError> {
        let mut entries = self.entries.lock().unwrap();
        assert!(!entries.contains_key(key));
        entries.insert(key.into(), value.into());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn get_without_prompt(&self, key: &str) -> Result<Option<String>, DomainError> {
        self.get_secret(key)
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        self.entries
            .lock()
            .map_err(|e| DomainError::SecretStore(e.to_string()))?
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        Ok(self
            .entries
            .lock()
            .map_err(|e| DomainError::SecretStore(e.to_string()))?
            .get(key)
            .cloned())
    }

    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        self.entries
            .lock()
            .map_err(|e| DomainError::SecretStore(e.to_string()))?
            .remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;
    use crate::models::Host;

    const TEST_KEY: BackupKey = [7u8; 32];

    fn temp_store() -> (FileVaultStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("netcatty-backup-test-{}", Uuid::new_v4()));
        (FileVaultStore::with_dir(dir.clone()), dir)
    }

    fn snapshot_with_hosts(count: usize) -> VaultSnapshot {
        let mut snapshot = VaultSnapshot::default();
        for index in 0..count {
            snapshot.payload.hosts.push(Host {
                id: format!("h{index}"),
                label: format!("host {index}"),
                hostname: format!("10.0.0.{index}"),
                ..Host::default()
            });
        }
        snapshot
    }

    #[test]
    fn legacy_linked_fields_survive_upgrade_and_encrypted_restore() {
        use serde_json::json;
        let (store, dir) = temp_store();
        fs::create_dir_all(&dir).unwrap();
        let legacy = json!({"payload": {
            "hosts":[{"id":"h", "label":"串口 Ω", "hostname":"COM77", "protocol":"serial", "port":19200,
                "group":"lab", "identityId":"i", "identityFileId":"k", "proxyProfileId":"p"}],
            "keys":[{"id":"k", "label":"certificate", "type":"ED25519", "privateKey":"",
                "publicKey":"fixture-public", "certificate":"fixture-cert", "savePassphrase":false,
                "source":"imported", "category":"certificate", "created":17, "futureKey":{"v":2}}],
            "identities":[{"id":"i", "label":"identity", "username":"测试", "domain":"LAB",
                "authMethod":"certificate", "keyId":"k", "created":18, "order":0}],
            "proxyProfiles":[{"id":"p", "label":"profile", "createdAt":19, "config":{
                "type":"http", "host":"proxy.invalid", "port":8181, "gpuiPasswordRef":"00000000-0000-4000-8000-000000000001"}}],
            "groupConfigs":[{"path":"lab", "identityId":"i", "proxyProfileId":"p", "savePassword":false,
                "gpuiSealedGroupPassword":"fixture-sealed-a", "gpuiSealedGroupTelnetPassword":"fixture-sealed-b"}],
            "knownHosts":[{"id":"trust", "hostname":"host.invalid", "port":2222, "keyType":"ssh-ed25519",
                "publicKey":"fixture-trust", "discoveredAt":20, "convertedToHostId":"h"}],
            "remoteDesktopCerts":[{"id":"rd", "hostname":"rd.invalid", "port":3389, "protocol":"rdp",
                "subject":"fixture-subject", "fingerprintSha256":"fixture-pin", "trustedAt":21, "expiresAt":42}],
            "futureCollection":{"enabled":false}
        }});
        fs::write(store.vault_file_path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let upgraded = store.load_snapshot().unwrap();
        assert_eq!(upgraded.schema_version, VaultSnapshot::default().schema_version);
        let host = &upgraded.payload.hosts[0];
        let serial = host.serial_config.as_ref().unwrap();
        assert_eq!((serial.path.as_str(), serial.baud_rate), ("COM77", 19200));
        assert_eq!(host.identity_id.as_deref(), Some("i"));
        assert_eq!(host.identity_file_id.as_deref(), Some("k"));
        assert_eq!(host.proxy_profile_id.as_deref(), Some("p"));
        store.save_snapshot(&upgraded).unwrap();
        let backup = store.create_backup("upgrade", 3, &TEST_KEY).unwrap().unwrap();
        let listed = store.list_backups().unwrap();
        assert_eq!((listed[0].key_count, listed[0].identity_count), (1, 1));
        store.save_snapshot(&VaultSnapshot::default()).unwrap();
        store.restore_backup(&backup, &TEST_KEY).unwrap();
        let reopened = FileVaultStore::with_dir(dir.clone()).load_snapshot().unwrap();
        assert_eq!(reopened, upgraded);
        let wire = serde_json::to_value(reopened).unwrap();
        for field in ["keys", "identities", "groupConfigs", "knownHosts", "remoteDesktopCerts", "futureCollection"] {
            assert_eq!(wire["payload"][field], legacy["payload"][field], "{field}");
        }
        assert_eq!(wire["payload"]["proxyProfiles"][0]["config"]["gpuiPasswordRef"],
                   legacy["payload"]["proxyProfiles"][0]["config"]["gpuiPasswordRef"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn encrypted_envelope_round_trips_distinct_non_host_secret_fields() {
        use serde_json::json;
        let payload = json!({
            "keys":[{"id":"k", "label":"synthetic", "type":"RSA", "privateKey":"marker-private-450a",
                "passphrase":"marker-phrase-450a", "savePassphrase":true, "source":"imported", "category":"key", "created":1}],
            "identities":[{"id":"i", "label":"identity", "username":"user", "authMethod":"password",
                "password":"marker-identity-450a", "created":2}],
            "proxyProfiles":[{"id":"p", "label":"profile", "createdAt":3, "config":{
                "type":"http", "host":"proxy.invalid", "port":3128, "password":"marker-profile-450a"}}],
            "groupConfigs":[{"path":"lab", "password":"marker-group-450a", "telnetPassword":"marker-secondary-450a"}]
        });
        let snapshot: VaultSnapshot = serde_json::from_value(json!({"payload":payload})).unwrap();
        // Only the encrypted envelope leaves memory. Live-store protection belongs to VaultRuntime.
        let bytes = encode_backup(&snapshot, &TEST_KEY, BackupVersions::default()).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("marker-"));
        let (store, dir) = temp_store();
        fs::create_dir_all(store.backups_dir()).unwrap();
        let path = store.backups_dir().join("backup-1700000000000-fields.json");
        fs::write(&path, bytes).unwrap();
        let restored = store.read_backup(&path, &TEST_KEY).unwrap().payload;
        assert_eq!(restored.keys[0].private_key, "marker-private-450a");
        assert_eq!(restored.keys[0].passphrase.as_deref(), Some("marker-phrase-450a"));
        assert_eq!(restored.identities[0].password.as_deref(), Some("marker-identity-450a"));
        assert_eq!(restored.proxy_profiles[0].config.password.as_deref(), Some("marker-profile-450a"));
        assert_eq!(restored.group_configs[0].password.as_deref(), Some("marker-group-450a"));
        assert_eq!(restored.group_configs[0].telnet_password.as_deref(), Some("marker-secondary-450a"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backup_previews_match_partial_settings_and_keep_old_envelopes_readable() {
        let mut snapshot = snapshot_with_hosts(1);
        snapshot.payload.ai_sessions = Some(vec![serde_json::json!({"text":"synthetic-only"})]);
        snapshot.payload.raw_settings_json = Some(serde_json::json!({
            "future": false, "empty": null, "zero": 0, "nested": {"a":"synthetic-only"}
        }));
        let versions = BackupVersions {
            sync_data_version: Some(7),
            source_app_version: Some("v1.0.1-rc.1".into()),
            target_app_version: Some("bad/label".into()),
        };
        let bytes = encode_backup(&snapshot, &TEST_KEY, versions).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("synthetic-only"));
        let counts = listed_counts(&bytes).unwrap();
        assert_eq!((counts.ai_sessions, counts.settings), (1, 3));
        assert_eq!(counts.versions.sync_data_version, Some(7));
        assert_eq!(counts.versions.source_app_version.as_deref(), Some("v1.0.1-rc.1"));
        assert!(counts.versions.target_app_version.is_none());

        let mut old: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for field in ["versions", "aiSessions", "settings"] {
            old["counts"].as_object_mut().unwrap().remove(field).unwrap();
        }
        let old = serde_json::to_vec(&old).unwrap();
        let counts = listed_counts(&old).unwrap();
        assert_eq!((counts.hosts, counts.settings, counts.ai_sessions), (1, 0, 0));
        assert_eq!(counts.versions, BackupVersions::default());
        let read = decode_backup(&old, Path::new("fixture.json"), Some(&TEST_KEY)).unwrap();
        assert_eq!(read.payload.ai_sessions, snapshot.payload.ai_sessions);
    }

    #[test]
    fn protected_restore_prevents_peer_clear_and_keeps_source_on_preparation_failure() {
        let (store, dir) = temp_store();
        let peer = FileVaultStore::with_dir(dir.clone());
        store.save_snapshot(&snapshot_with_hosts(1)).unwrap();
        let source = store.create_backup("manual", 1, &TEST_KEY).unwrap().unwrap();
        peer.save_snapshot(&snapshot_with_hosts(2)).unwrap();
        let result = store.restore_with_backup(&source, &TEST_KEY, 1, BackupVersions::default(), |latest, target| {
            assert_eq!((latest.payload.hosts.len(), target.payload.hosts.len()), (2, 1));
            assert!(matches!(peer.clear_backups(), Err(DomainError::SyncBlocked(_))));
            assert!(matches!(peer.lock_file()?.try_lock(), Err(std::fs::TryLockError::WouldBlock)));
            Err(DomainError::Storage("interrupted".into()))
        });
        assert!(result.is_err());
        assert!(source.exists());
        assert_eq!(peer.load_snapshot().unwrap().payload.hosts.len(), 2);
        peer.save_snapshot(&snapshot_with_hosts(3)).unwrap();
        store.restore_with_backup(&source, &TEST_KEY, 1, BackupVersions::default(), |_, _| Ok(())).unwrap();
        let remaining = peer.list_backups().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(peer.read_backup(&remaining[0].path, &TEST_KEY).unwrap().payload.hosts.len(), 3);
        assert_eq!(peer.load_snapshot().unwrap().payload.hosts.len(), 1);
        assert_eq!(peer.clear_backups().unwrap(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn trust_only_local_backup_never_rewinds_device_history() {
        let (store, dir) = temp_store();
        let snapshot: VaultSnapshot = serde_json::from_value(serde_json::json!({
            "payload":{"knownHosts":[{"id":"trust","hostname":"host.invalid","port":22,
                "keyType":"ssh-ed25519","publicKey":"example","discoveredAt":1}]},
            "completionSeededHosts":["before"]
        })).unwrap();
        assert!(!snapshot.payload.has_meaningful_cloud_data());
        store.save_snapshot(&snapshot).unwrap();
        let source = store.create_backup("before_restore", 20, &TEST_KEY).unwrap().unwrap();
        assert!(store.read_backup(&source, &TEST_KEY).unwrap().completion_seeded_hosts.is_empty());
        let mut latest = snapshot_with_hosts(1);
        latest.completion_seeded_hosts.push("after".into());
        latest.completion_history_cleared = true;
        store.save_snapshot(&latest).unwrap();
        let restored = store.restore_with_backup(&source, &TEST_KEY, 20, BackupVersions::default(), |_,_| Ok(())).unwrap();
        assert_eq!(restored.payload.known_hosts, snapshot.payload.known_hosts);
        assert_eq!(restored.completion_seeded_hosts, ["after"]);
        assert!(restored.completion_history_cleared);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_vault_creates_no_backup() {
        let (store, dir) = temp_store();
        store.save_snapshot(&VaultSnapshot::default()).unwrap();
        assert!(store.create_backup("before_restore", 20, &TEST_KEY).unwrap().is_none());
        assert!(store.list_backups().unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn identical_payload_reuses_the_newest_backup() {
        let (store, dir) = temp_store();
        store.save_snapshot(&snapshot_with_hosts(2)).unwrap();
        let first = store.create_backup("app_version_change", 20, &TEST_KEY).unwrap().unwrap();
        let again = store.create_backup("before_restore", 20, &TEST_KEY).unwrap().unwrap();
        assert_eq!(first, again);
        assert_eq!(store.list_backups().unwrap().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changed_payload_writes_a_new_backup_and_retention_prunes_the_oldest() {
        let (store, dir) = temp_store();
        for count in 1..=4 {
            store.save_snapshot(&snapshot_with_hosts(count)).unwrap();
            store.create_backup("before_restore", 2, &TEST_KEY).unwrap().unwrap();
        }
        let kept = store.list_backups().unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].host_count, 4);
        assert_eq!(kept[1].host_count, 3);
        let selected = &kept[0];
        let before = fs::read(store.vault_file_path()).unwrap();
        fs::copy(&kept[1].path, &selected.path).unwrap();
        let refreshed = store.list_backups().unwrap();
        assert_eq!(store.read_backup(&selected.path, &TEST_KEY).unwrap().payload.hosts.len(), 3);
        let result = store.restore_with_settings(
            &selected.path, Some(selected.file_digest), Some(&TEST_KEY), || panic!(), 2, Default::default(),
            |_| panic!(), |_, _| panic!(),
        );
        assert!(matches!(result, Err(DomainError::Storage(s)) if s.contains("Backup changed")));
        assert_eq!(fs::read(store.vault_file_path()).unwrap(), before);
        assert_eq!(store.list_backups().unwrap(), refreshed);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prune_keeps_at_least_one_backup() {
        let (store, dir) = temp_store();
        for count in 1..=3 {
            store.save_snapshot(&snapshot_with_hosts(count)).unwrap();
            store.create_backup("before_restore", 20, &TEST_KEY).unwrap().unwrap();
        }
        assert_eq!(store.prune_backups(0).unwrap(), 2);
        assert_eq!(store.list_backups().unwrap().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn clear_removes_backups_and_interrupted_writes_only() {
        let (store, dir) = temp_store();
        store.save_snapshot(&snapshot_with_hosts(1)).unwrap();
        store.create_backup("before_restore", 20, &TEST_KEY).unwrap().unwrap();
        let backups = store.backups_dir();
        fs::write(backups.join(".backup-1.json.tmp.abc"), b"partial").unwrap();
        fs::write(backups.join("netcatty-20260101.ncvault.json"), b"{}").unwrap();
        assert_eq!(store.list_backups().unwrap().len(), 1);
        assert_eq!(store.clear_backups().unwrap(), 2);
        assert!(store.list_backups().unwrap().is_empty());
        assert!(backups.join("netcatty-20260101.ncvault.json").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_backup_fails_to_read_without_touching_the_vault() {
        let (store, dir) = temp_store();
        store.save_snapshot(&snapshot_with_hosts(2)).unwrap();
        let broken = store.backups_dir().join("backup-1-before_restore.json");
        fs::create_dir_all(store.backups_dir()).unwrap();
        fs::write(&broken, b"{not json").unwrap();
        assert!(store.read_backup(&broken, &TEST_KEY).is_err());
        assert_eq!(store.load_snapshot().unwrap().payload.hosts.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn encrypted_backup_hides_payload_and_needs_the_same_key() {
        let (store, dir) = temp_store();
        let mut snapshot = snapshot_with_hosts(1);
        snapshot.payload.hosts[0].hostname = "secret-marker.example.com".into();
        store.save_snapshot(&snapshot).unwrap();
        let path = store.create_backup("before_restore", 20, &TEST_KEY).unwrap().unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("secret-marker"));
        assert_eq!(store.list_backups().unwrap()[0].host_count, 1);
        assert_eq!(store.read_backup(&path, &TEST_KEY).unwrap().payload.hosts.len(), 1);
        let error = store.read_backup(&path, &[9u8; 32]).unwrap_err().to_string();
        assert!(error.contains(VAULT_BACKUP_DECRYPT_FAILED), "{error}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn large_chat_backup_is_compressed_before_encryption_and_restored() {
        let (store, dir) = temp_store();
        let mut snapshot = snapshot_with_hosts(1);
        let text = "chat line\n".repeat(2_700_000);
        snapshot.payload.ai_sessions = Some(vec![serde_json::json!({"text": text})]);
        let raw = encode_backup(&snapshot, &TEST_KEY, BackupVersions::default()).unwrap();
        assert!(raw.len() < 1024 * 1024);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("protected.json");
        fs::write(&path, raw).unwrap();
        let restored = store.read_backup(&path, &TEST_KEY).unwrap();
        assert_eq!(restored.payload.ai_sessions, snapshot.payload.ai_sessions);
        fs::write(&path, br#"{"format":"unknown","payload":{}}"#).unwrap();
        assert!(store.read_backup(&path, &TEST_KEY).is_err());
        fs::File::create(&path).unwrap().set_len(MAX_BACKUP_FILE_BYTES + 1).unwrap();
        assert!(store.read_backup(&path, &TEST_KEY).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_plaintext_backups_still_read_and_list() {
        let (store, dir) = temp_store();
        let snapshot = snapshot_with_hosts(2);
        fs::create_dir_all(store.backups_dir()).unwrap();
        let legacy = store.backups_dir().join("backup-1700000000000-before_restore.json");
        fs::write(&legacy, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert_eq!(store.list_backups().unwrap()[0].host_count, 2);
        assert_eq!(store.read_backup(&legacy, &TEST_KEY).unwrap().payload.hosts.len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn backup_key_round_trips_through_its_text_form() {
        let key = generate_backup_key();
        assert_eq!(decode_backup_key(&encode_backup_key(&key)), Some(key));
        assert_eq!(decode_backup_key("not-a-key"), None);
    }
}
