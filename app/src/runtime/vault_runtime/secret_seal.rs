//! At-rest protection for `SshKey.private_key` (`11a1-054`), `Host.totp.uri` (`11a1-053`),
//! unreadable `enc:v1:` / sealed-marker preservation (`11a1-052`), boot quarantine for legacy
//! biometric/WebAuthn key records (`10c-177`), and dedicated side store for `ConnectionLog`
//! terminal replay blobs (`11a1-046`).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use netcatty_domain::credentials::is_encrypted_credential_placeholder;
use netcatty_domain::models::{ConnectionLog, Host, KeySource, SshKey, VaultSnapshot};
use netcatty_domain::{DomainError, FileVaultStore, SecretStore};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub(crate) const KEY_PRIVATE_KEY_MARKER: &str = "gpuiKeyPrivateKey";
pub(crate) const HOST_TOTP_URI_MARKER: &str = "gpuiHostTotpUri";
pub(crate) const LOG_TERMINAL_DATA_BLOB_MARKER: &str = "gpuiTerminalDataBlob";
pub(crate) const CONNECTION_LOG_BLOBS_DIR: &str = "connection-log-blobs";
pub(crate) const LEGACY_KEYS_FILE: &str = "legacy-keys.json";

pub(crate) fn key_private_key_slot(id: &str) -> String {
    format!("key:{id}:private-key")
}

pub(crate) fn host_totp_uri_slot(id: &str) -> String {
    format!("host:totp-uri:{id}")
}

fn has_bool_marker(extras: &std::collections::BTreeMap<String, Value>, key: &str) -> bool {
    extras.get(key).and_then(Value::as_bool) == Some(true)
}

// ---------------------------------------------------------------------------
// 1. Legacy Biometric / Passkey / WebAuthn Key Boot Quarantine (`10c-177`)
// ---------------------------------------------------------------------------

pub(crate) fn is_legacy_unsupported_key_json(value: &Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    if let Some(source) = obj.get("source").and_then(Value::as_str) {
        if matches!(source, "biometric" | "fido2" | "passkey") {
            return true;
        }
    }
    obj.contains_key("credentialId")
        || obj.contains_key("rpId")
        || obj.contains_key("userVerification")
}

/// Inspect `vault.json` before typed deserialization and quarantine any legacy
/// unsupported biometric/fido2/passkey/WebAuthn key records into `legacy-keys.json`
/// so boot never fails on legacy Electron key records (`10c-177`).
pub(crate) fn quarantine_legacy_keys_on_disk(store: &FileVaultStore) -> Result<usize, DomainError> {
    let vault_path = store.vault_file_path();
    if !vault_path.exists() {
        return Ok(0);
    }
    let Ok(bytes) = fs::read(&vault_path) else {
        return Ok(0);
    };
    let Ok(parsed) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(0);
    };
    let has_legacy = parsed
        .pointer("/payload/keys")
        .and_then(Value::as_array)
        .is_some_and(|keys| keys.iter().any(is_legacy_unsupported_key_json));
    if !has_legacy {
        return Ok(0);
    }

    let mut quarantined: Vec<Value> = Vec::new();
    store.edit_snapshot_fields(|json| {
        if let Some(keys) = json
            .get_mut("payload")
            .and_then(|p| p.get_mut("keys"))
            .and_then(Value::as_array_mut)
        {
            let mut keep = Vec::with_capacity(keys.len());
            for entry in keys.drain(..) {
                if is_legacy_unsupported_key_json(&entry) {
                    quarantined.push(entry);
                } else {
                    keep.push(entry);
                }
            }
            *keys = keep;
        }
        Ok(())
    })?;

    if !quarantined.is_empty() {
        append_legacy_keys_file(store.root_dir(), &quarantined)?;
    }
    Ok(quarantined.len())
}

fn append_legacy_keys_file(root_dir: &Path, incoming: &[Value]) -> Result<(), DomainError> {
    let path = root_dir.join(LEGACY_KEYS_FILE);
    let mut existing: Vec<Value> = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default();
    for item in incoming {
        if !existing.contains(item) {
            existing.push(item.clone());
        }
    }
    let bytes = serde_json::to_vec_pretty(&existing)
        .map_err(|e| DomainError::Storage(format!("serialize legacy-keys.json: {e}")))?;
    write_atomic_private(&path, &bytes)
}

// ---------------------------------------------------------------------------
// 2. Connection-Log Replay Blob Side Store (`11a1-046`)
// ---------------------------------------------------------------------------

pub(crate) fn log_blobs_dir(root_dir: &Path) -> PathBuf {
    root_dir.join(CONNECTION_LOG_BLOBS_DIR)
}

pub(crate) fn log_blob_path(root_dir: &Path, log_id: &str) -> PathBuf {
    let hash = format!("{:x}", Sha256::digest(log_id.as_bytes()));
    log_blobs_dir(root_dir).join(format!("{hash}.blob"))
}

pub(crate) fn write_log_blob(
    root_dir: &Path,
    log_id: &str,
    data: &str,
) -> Result<(), DomainError> {
    let dir = log_blobs_dir(root_dir);
    fs::create_dir_all(&dir)
        .map_err(|e| DomainError::Storage(format!("create connection-log-blobs dir: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    write_atomic_private(&log_blob_path(root_dir, log_id), data.as_bytes())
}

pub(crate) fn read_log_blob(root_dir: &Path, log_id: &str) -> Option<Arc<str>> {
    let bytes = fs::read(log_blob_path(root_dir, log_id)).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(Arc::from(text))
}

pub(crate) fn has_log_blob(log: &ConnectionLog) -> bool {
    has_bool_marker(&log.extras, LOG_TERMINAL_DATA_BLOB_MARKER)
}

pub(crate) fn has_log_replay(root: &Path, log: &ConnectionLog) -> bool {
    log.terminal_data.is_some() || (has_log_blob(log) && log_blob_path(root, &log.id).is_file())
}

pub(crate) fn clear_log_replay(log: &mut ConnectionLog) {
    log.terminal_data = None;
    log.extras.remove(LOG_TERMINAL_DATA_BLOB_MARKER);
}

/// Externalize `terminal_data` replay blobs out of `logs` into `<root_dir>/connection-log-blobs/`
/// and prune orphaned blob files no longer referenced by any retained log (`11a1-046`).
pub(crate) fn externalize_connection_log_blobs(
    root_dir: &Path,
    logs: &mut [ConnectionLog],
) -> Result<(), DomainError> {
    let mut keep_filenames: HashSet<String> = HashSet::new();
    for log in logs.iter_mut() {
        if let Some(data) = log.terminal_data.take() {
            write_log_blob(root_dir, &log.id, &data)?;
            log.extras
                .insert(LOG_TERMINAL_DATA_BLOB_MARKER.into(), Value::Bool(true));
            if let Some(name) = log_blob_path(root_dir, &log.id)
                .file_name()
                .and_then(|s| s.to_str())
            {
                keep_filenames.insert(name.to_string());
            }
        } else {
            log.extras.remove(LOG_TERMINAL_DATA_BLOB_MARKER);
        }
    }
    prune_orphan_log_blobs(root_dir, &keep_filenames);
    Ok(())
}

/// Write only in-memory `terminal_data` blobs and project to their on-disk marker
/// shape WITHOUT pruning. Native marker-only rows already own their sidecar; the
/// shared Electron adapter retains its prior hydrate-then-project behavior.
pub(crate) fn write_connection_log_blobs_and_project(
    root_dir: &Path,
    logs: &mut [ConnectionLog],
    preserve_markers: bool,
) -> Result<(), DomainError> {
    for log in logs.iter_mut() {
        if let Some(data) = log.terminal_data.take() {
            write_log_blob(root_dir, &log.id, &data)?;
            log.extras
                .insert(LOG_TERMINAL_DATA_BLOB_MARKER.into(), Value::Bool(true));
        } else if !preserve_markers {
            log.extras.remove(LOG_TERMINAL_DATA_BLOB_MARKER);
        }
    }
    Ok(())
}

/// Prune only against a committed snapshot, under the same vault writer lock.
/// A failed metadata commit must not remove an old replay, and a second window
/// may have added a blob between the first commit and cleanup. Cleanup is best
/// effort: metadata/deletion already committed successfully.
pub(crate) fn prune_committed_connection_log_blobs(store: &FileVaultStore) {
    let root = store.root_dir();
    let _ = store.edit_snapshot_if_changed(|latest| {
        let keep = latest.connection_logs.iter().filter(|log| has_log_blob(log))
            .filter_map(|log| log_blob_path(root, &log.id).file_name()
                .and_then(|name| name.to_str()).map(str::to_owned))
            .collect();
        prune_orphan_log_blobs(root, &keep);
        Ok(false)
    });
}

/// Finalize merged on-disk `connection_logs` after 3-way merge: write any remaining
/// inline `terminal_data` blobs and prune only blobs unreferenced by any retained marker.
pub(crate) fn finalize_connection_log_blobs(
    root_dir: &Path,
    logs: &mut [ConnectionLog],
) -> Result<(), DomainError> {
    let mut keep_filenames: HashSet<String> = HashSet::new();
    for log in logs.iter_mut() {
        if let Some(data) = log.terminal_data.take() {
            write_log_blob(root_dir, &log.id, &data)?;
            log.extras
                .insert(LOG_TERMINAL_DATA_BLOB_MARKER.into(), Value::Bool(true));
        }
        if has_bool_marker(&log.extras, LOG_TERMINAL_DATA_BLOB_MARKER) {
            if let Some(name) = log_blob_path(root_dir, &log.id)
                .file_name()
                .and_then(|s| s.to_str())
            {
                keep_filenames.insert(name.to_string());
            }
        }
    }
    prune_orphan_log_blobs(root_dir, &keep_filenames);
    Ok(())
}

/// Strip `terminal_data` in-place to the on-disk shape (without touching disk files),
/// used to compare `before` / `local` / `latest` cleanly during 3-way merges.
pub(crate) fn project_connection_logs_for_disk(logs: &mut [ConnectionLog]) {
    for log in logs.iter_mut() {
        if log.terminal_data.take().is_some() {
            log.extras
                .insert(LOG_TERMINAL_DATA_BLOB_MARKER.into(), Value::Bool(true));
        }
    }
}

/// Hydrate `terminal_data` from `<root_dir>/connection-log-blobs/` into memory.
/// Missing or corrupt blob files recover gracefully as `None` without failing vault load.
pub(crate) fn hydrate_connection_log_blobs(root_dir: &Path, logs: &mut [ConnectionLog]) {
    for log in logs.iter_mut() {
        if log.terminal_data.is_none() && has_bool_marker(&log.extras, LOG_TERMINAL_DATA_BLOB_MARKER)
        {
            log.terminal_data = read_log_blob(root_dir, &log.id);
        }
    }
}

fn prune_orphan_log_blobs(root_dir: &Path, keep_filenames: &HashSet<String>) {
    let dir = log_blobs_dir(root_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".blob") && !keep_filenames.contains(&name) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------
// 3. SSH Key `private_key` & Host `totp.uri` At-Rest Sealing (`11a1-052/053/054`)
// ---------------------------------------------------------------------------

/// Strip plaintext `SshKey.private_key` and `Host.totp.uri` into their on-disk
/// marker shape WITHOUT writing to `SecretStore` (used for 3-way merge baselines).
pub(crate) fn project_secrets_for_disk(snapshot: &mut VaultSnapshot) {
    for key in &mut snapshot.payload.keys {
        project_key_for_disk(key);
    }
    for host in &mut snapshot.payload.hosts {
        project_host_totp_for_disk(host);
    }
}

pub(crate) fn project_key_for_disk(key: &mut SshKey) {
    if key.source == KeySource::Reference {
        return;
    }
    if is_encrypted_credential_placeholder(Some(&key.private_key)) {
        return;
    }
    if !key.private_key.is_empty() {
        key.private_key.clear();
        key.extras
            .insert(KEY_PRIVATE_KEY_MARKER.into(), Value::Bool(true));
    }
}

fn project_host_totp_for_disk(host: &mut Host) {
    if let Some(totp) = host.totp.as_mut() {
        if is_encrypted_credential_placeholder(Some(&totp.uri)) {
            return;
        }
        if !totp.uri.is_empty() {
            totp.uri.clear();
            host.extras
                .insert(HOST_TOTP_URI_MARKER.into(), Value::Bool(true));
        }
    } else {
        host.extras.remove(HOST_TOTP_URI_MARKER);
    }
}

/// Seal all plaintext `SshKey.private_key` and `Host.totp.uri` values into
/// `SecretStore` and scrub them from `snapshot` before writing `vault.json`.
/// Never overwrites unreadable `enc:v1:` placeholders or existing sealed markers
/// when the in-memory field is empty due to a temporary `SecretStore` outage.
pub(crate) fn seal_snapshot_secrets_for_disk(
    secrets: &dyn SecretStore,
    snapshot: &mut VaultSnapshot,
) -> Result<(), DomainError> {
    for key in &mut snapshot.payload.keys {
        if key.source == KeySource::Reference {
            continue;
        }
        if is_encrypted_credential_placeholder(Some(&key.private_key)) {
            continue;
        }
        if !key.private_key.is_empty() {
            let slot = key_private_key_slot(&key.id);
            let existing = secrets.get_secret(&slot)?;
            if existing.as_deref() != Some(key.private_key.as_str()) {
                secrets.set_secret(&slot, &key.private_key)?;
            }
            key.private_key.clear();
            key.extras
                .insert(KEY_PRIVATE_KEY_MARKER.into(), Value::Bool(true));
        }
    }

    for host in &mut snapshot.payload.hosts {
        let slot = host_totp_uri_slot(&host.id);
        if let Some(totp) = host.totp.as_mut() {
            if is_encrypted_credential_placeholder(Some(&totp.uri)) {
                continue;
            }
            if !totp.uri.is_empty() {
                let existing = secrets.get_secret(&slot)?;
                if existing.as_deref() != Some(totp.uri.as_str()) {
                    secrets.set_secret(&slot, &totp.uri)?;
                }
                totp.uri.clear();
                host.extras
                    .insert(HOST_TOTP_URI_MARKER.into(), Value::Bool(true));
            }
        } else if host.extras.remove(HOST_TOTP_URI_MARKER).is_some() {
            let _ = secrets.delete_secret(&slot);
        }
    }

    Ok(())
}

/// Hydrate sealed `SshKey.private_key` and `Host.totp.uri` from `SecretStore` into memory.
/// If `SecretStore` is temporarily unavailable, leaves the marker intact and the field empty
/// so subsequent non-secret edits preserve the sealed material (`11a1-052`).
pub(crate) fn hydrate_snapshot_from_secrets(
    secrets: &dyn SecretStore,
    snapshot: &mut VaultSnapshot,
) {
    for key in &mut snapshot.payload.keys {
        if key.private_key.is_empty() && has_bool_marker(&key.extras, KEY_PRIVATE_KEY_MARKER) {
            if let Ok(Some(pem)) = secrets.get_secret(&key_private_key_slot(&key.id)) {
                key.private_key = pem;
            }
        }
    }
    for host in &mut snapshot.payload.hosts {
        if let Some(totp) = host.totp.as_mut() {
            if totp.uri.is_empty() && has_bool_marker(&host.extras, HOST_TOTP_URI_MARKER) {
                if let Ok(Some(uri)) = secrets.get_secret(&host_totp_uri_slot(&host.id)) {
                    totp.uri = uri;
                }
            }
        }
    }
}

/// Hydrate a single key's private key if sealed on disk (used when comparing disk rows).
pub(crate) fn hydrate_key_from_secrets(secrets: &dyn SecretStore, key: &mut SshKey) {
    if key.private_key.is_empty() && has_bool_marker(&key.extras, KEY_PRIVATE_KEY_MARKER) {
        if let Ok(Some(pem)) = secrets.get_secret(&key_private_key_slot(&key.id)) {
            key.private_key = pem;
        }
    }
}

fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<(), DomainError> {
    let parent = path
        .parent()
        .ok_or_else(|| DomainError::Storage("missing parent dir".into()))?;
    fs::create_dir_all(parent)
        .map_err(|e| DomainError::Storage(format!("create parent dir: {e}")))?;
    let tmp = parent.join(format!(
        ".{}.tmp-{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        uuid::Uuid::new_v4()
    ));
    fs::write(&tmp, bytes).map_err(|e| DomainError::Storage(format!("write temp file: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        DomainError::Storage(format!("rename temp file: {e}"))
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "secret_seal_tests.rs"]
mod tests;

