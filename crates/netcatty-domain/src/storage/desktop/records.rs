//! Bridge existing runtime secret slots to fields on the same Electron records.
//! A host edit stages ciphertext in memory; committing the vault publishes it.
use super::*;
use crate::default_key_passphrases::{DefaultKeyPassphraseFile, SECRET_SLOT as FILE_PASSPHRASES_SLOT, ELECTRON_STORAGE_KEY as FILE_PASSPHRASES_STORAGE};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub(super) type Slots = BTreeMap<String, String>;


fn slot_name(kind: &str, id: &str) -> String {
    match kind {
        "passphrase" => format!("key:{id}:passphrase"),
        "identity" => format!("identity:password:{id}"),
        _ => format!("host:{kind}:{id}"),
    }
}
fn is_slot(key: &str) -> bool {
    [
        "host:password:",
        "host:telnet-password:",
        "host:proxy-password:",
        "identity:password:",
    ]
    .iter()
    .any(|s| key.starts_with(s))
        || (key.starts_with("key:") && key.ends_with(":passphrase"))
}
impl Desktop {
    fn change_slot(&self, key: &str, value: Option<String>) -> Result<(), DomainError> {
        let mut slots = self.slots.lock().map_err(|_| invalid())?;
        let field = if key.starts_with("host:") {
            "hosts"
        } else if key.starts_with("key:") {
            "keys"
        } else {
            "identities"
        };
        self.dirty.lock().map_err(|_| invalid())?.insert(field);
        if let Some(value) = value {
            slots.insert(key.to_owned(), value);
        } else {
            slots.remove(key);
        }
        Ok(())
    }
}
impl Desktop {
    // The Electron map stores individual safeStorage ciphertexts keyed by
    // filename. The native runtime expects a protected map under one slot.
    // Bridge the two so an SSH file's remembered passphrase survives both
    // entering and leaving a shared desktop profile.
    fn decode_file_passphrases(&self, raw: &str) -> Result<DefaultKeyPassphraseFile, DomainError> {
        let encoded: BTreeMap<String, String> = serde_json::from_str(raw).map_err(|_| invalid())?;
        let mut file = DefaultKeyPassphraseFile::default();
        for (path, text) in encoded {
            if path.trim().is_empty() { return Err(invalid()); }
            file.entries.insert(path, self.fields.open(&text)?);
        }
        Ok(file)
    }

    fn merge_legacy_file_passphrases(
        file: &mut DefaultKeyPassphraseFile, legacy: Option<&str>,
    ) -> Result<(), DomainError> {
        if let Some(raw) = legacy {
            let old: DefaultKeyPassphraseFile = serde_json::from_str(raw).map_err(|_| invalid())?;
            let home = dirs::home_dir().map(|p| p.to_string_lossy().into_owned());
            for (path, text) in old.entries {
                if path.trim().is_empty() { return Err(invalid()); }
                // Older GPUI previews stored this map in native credentials.
                // Never silently replace a conflicting remembered password.
                if let Some(current) = file.load(&path, home.as_deref()) {
                    if current != text {
                        return Err(DomainError::SecretStore(
                            "Saved SSH file passphrases differ between desktop and native storage. Reconcile them before retrying.".into(),
                        ));
                    }
                } else {
                    file.entries.insert(path, text);
                }
            }
        }
        Ok(())
    }

    fn shared_file_passphrases(&self) -> Result<Option<String>, DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        let legacy = self.other.get_secret(FILE_PASSPHRASES_SLOT)?;
        let raw = self.db.read(FILE_PASSPHRASES_STORAGE)?;
        if raw.is_none() && legacy.is_none() { return Ok(None); }
        let mut file = raw.as_deref().map(|raw| self.decode_file_passphrases(raw))
            .transpose()?.unwrap_or_default();
        Self::merge_legacy_file_passphrases(&mut file, legacy.as_deref())?;
        serde_json::to_string(&file).map(Some).map_err(|_| invalid())
    }

    fn save_shared_file_passphrases(&self, file: DefaultKeyPassphraseFile) -> Result<(), DomainError> {
        let _guard = self.view.lock().map_err(|_| invalid())?;
        // A corrupt/unreadable or conflicting prior record is not permission
        // to overwrite it. Retain the exact encrypted source for rollback.
        let previous = self.db.read(FILE_PASSPHRASES_STORAGE)?;
        let legacy = self.other.get_secret(FILE_PASSPHRASES_SLOT)?;
        let mut existing = previous.as_deref().map(|raw| self.decode_file_passphrases(raw))
            .transpose()?.unwrap_or_default();
        Self::merge_legacy_file_passphrases(&mut existing, legacy.as_deref())?;
        // Finish encrypting and validating the entire map before touching the DB.
        let mut encoded = BTreeMap::new();
        for (path, value) in file.entries {
            if path.trim().is_empty() { return Err(invalid()); }
            encoded.insert(path, self.fields.seal(&value)?);
        }
        let raw = serde_json::to_string(&encoded).map_err(|_| invalid())?;
        self.db.commit(&[(FILE_PASSPHRASES_STORAGE, Some(raw))])?;
        // Remove the legacy copy only after the compatible ciphertext is durable.
        // If that removal fails, restore the previous Electron representation.
        if legacy.is_some() {
            if let Err(error) = self.other.delete_secret(FILE_PASSPHRASES_SLOT) {
                self.db.commit(&[(FILE_PASSPHRASES_STORAGE, previous)])?;
                return Err(error);
            }
        }
        Ok(())
    }
}
impl CredentialFields for Fields {
    fn protect(&self, text: &str) -> Result<String, DomainError> {
        self.seal(text)
    }
    fn reveal(&self, text: &str) -> Result<String, DomainError> {
        self.open(text)
    }
}
impl SecretStore for Desktop {
    fn protection_available(&self, refresh: bool) -> Option<bool> {
        self.fields.protection_available(refresh)
    }
    fn credential_fields(&self) -> Option<&dyn CredentialFields> {
        Some(&self.fields)
    }
    fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
        if key == FILE_PASSPHRASES_SLOT { return self.shared_file_passphrases(); }
        if !is_slot(key) {
            return self.other.get_secret(key);
        }
        let value = self.slots.lock().map_err(|_| invalid())?.get(key).cloned();
        value.map(|s| self.fields.open(&s)).transpose()
    }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        if key == FILE_PASSPHRASES_SLOT {
            let file = serde_json::from_str(value).map_err(|_| invalid())?;
            return self.save_shared_file_passphrases(file);
        }
        if !is_slot(key) {
            return self.other.set_secret(key, value);
        }
        let sealed = self.fields.seal(value)?;
        self.change_slot(key, Some(sealed))
    }
    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
        if key == FILE_PASSPHRASES_SLOT {
            return self.save_shared_file_passphrases(DefaultKeyPassphraseFile::default());
        }
        if !is_slot(key) {
            return self.other.delete_secret(key);
        }
        self.change_slot(key, None)
    }
}
const HOST: &[(&str, &str, &str, &str)] = &[
    ("", "password", "gpuiHostPassword", "password"),
    (
        "",
        "telnetPassword",
        "gpuiTelnetPassword",
        "telnet-password",
    ),
    (
        "/proxyConfig",
        "password",
        "gpuiHostProxyPassword",
        "proxy-password",
    ),
];
fn slots(field: &str) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    match field {
        "hosts" => HOST,
        "identities" => &[("", "password", "gpuiIdentityPassword", "identity")],
        "keys" => &[("", "passphrase", "savePassphrase", "passphrase")],
        _ => &[],
    }
}
fn inline(field: &str) -> &'static [&'static str] {
    match field {
        "keys" => &["/privateKey"],
        "hosts" => &["/totp/uri"],
        "groupConfigs" => &["/password", "/telnetPassword", "/proxyConfig/password"],
        "proxyProfiles" => &["/config/password"],
        _ => &[],
    }
}
// Materialize referenced values only for the encrypted protective snapshot.
// Never let the backup silently depend on the current value of a mutable slot.
pub(super) fn backup_values(
    fields: &Fields, field: &str, rows: &mut Value, saved: &Slots,
) -> Result<(), DomainError> {
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        let id = row["id"].as_str().ok_or_else(invalid)?.to_owned();
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            if map.get(marker).and_then(Value::as_bool) != Some(true) {
                continue;
            }
            if let Some(raw) = saved.get(&slot_name(kind, &id)) {
                map.insert(name.into(), fields.open(raw)?.into());
            } else if kind != "passphrase" {
                return Err(invalid());
            }
            if kind != "passphrase" {
                map.remove(marker);
            }
        }
    }
    Ok(())
}

pub(super) fn unpack(
    fields: &Fields,
    field: &str,
    rows: &mut Value,
    saved: &mut Slots,
) -> Result<(), DomainError> {
    let mut seen = HashSet::new();
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        if slots(field).is_empty() && inline(field).is_empty() {
            continue;
        }
        let id = row[if field == "groupConfigs" {
            "path"
        } else {
            "id"
        }]
        .as_str()
        .ok_or_else(invalid)?
        .to_owned();
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(invalid());
        }
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            if kind != "passphrase" {
                map.remove(marker);
            }
            if let Some(value) = map.remove(name).filter(|v| !v.is_null()) {
                let raw = value.as_str().ok_or_else(invalid)?;
                if !raw.is_empty() {
                    saved.insert(slot_name(kind, &id), raw.into());
                    map.insert(marker.into(), true.into());
                }
            }
        }
        for pointer in inline(field) {
            if let Some(Value::String(text)) = row.pointer_mut(pointer) {
                *text = fields.open(text)?;
            }
        }
    }
    Ok(())
}
pub(super) fn pack(
    fields: &Fields,
    field: &str,
    rows: &mut Value,
    saved: &Slots,
) -> Result<(), DomainError> {
    for row in rows.as_array_mut().ok_or_else(invalid)? {
        if slots(field).is_empty() && inline(field).is_empty() {
            continue;
        }
        let id = row[if field == "groupConfigs" {
            "path"
        } else {
            "id"
        }]
        .as_str()
        .ok_or_else(invalid)?
        .to_owned();
        for &(parent, name, marker, kind) in slots(field) {
            let Some(map) = row.pointer_mut(parent).and_then(Value::as_object_mut) else {
                continue;
            };
            let use_saved = map.get(marker).and_then(Value::as_bool) == Some(true);
            if kind != "passphrase" {
                map.remove(marker);
            }
            if let Some(Value::String(text)) = map.get_mut(name) {
                *text = fields.seal(text)?;
            } else if use_saved {
                if let Some(raw) = saved.get(&slot_name(kind, &id)) {
                    map.insert(name.into(), raw.clone().into());
                } else if kind != "passphrase" {
                    return Err(invalid());
                }
            }
        }
        for pointer in inline(field) {
            if let Some(Value::String(text)) = row.pointer_mut(pointer) {
                *text = fields.seal(text)?;
            }
        }
    }
    Ok(())
}

// The native model supplies defaults on read. Do not add them to old records
// when editing another field (or discard opaque fields from newer Electron builds).
pub(super) fn preserve(old: &Value, field: &str, new: &mut Value) -> Result<(), DomainError> {
    if field == "customGroups" {
        return Ok(());
    }
    let mut document = json!({});
    document[field] = old.clone();
    let model: SyncPayload = serde_json::from_value(document).map_err(|_| invalid())?;
    let canonical = serde_json::to_value(model).map_err(|_| invalid())?;
    let Some(previous) = canonical[field].as_array() else {
        return Ok(());
    };
    let key = if field == "groupConfigs" {
        "path"
    } else {
        "id"
    };
    let raw = old.as_array().ok_or_else(invalid)?;
    let by_id = raw
        .iter()
        .zip(previous)
        .filter_map(|(source, model)| {
            let id = source[key].as_str()?;
            (model[key].as_str() == Some(id)).then_some((id, (source, model)))
        })
        .collect::<BTreeMap<_, _>>();
    for item in new.as_array_mut().ok_or_else(invalid)? {
        if let Some((source, model)) = item[key].as_str().and_then(|id| by_id.get(id)) {
            let mut result = (*source).clone();
            apply_diff(&mut result, model, item);
            *item = result;
        }
    }
    Ok(())
}
fn apply_diff(raw: &mut Value, before: &Value, after: &Value) {
    if before == after {
        return;
    }
    if let (Some(original), Some(old), Some(new)) =
        (raw.as_object_mut(), before.as_object(), after.as_object())
    {
        for key in old.keys().filter(|key| !new.contains_key(*key)) {
            original.remove(key);
        }
        for (key, value) in new {
            if old.get(key) == Some(value) {
                continue;
            }
            if let (Some(target), Some(previous)) = (original.get_mut(key), old.get(key)) {
                apply_diff(target, previous, value);
            } else {
                original.insert(key.clone(), value.clone());
            }
        }
    } else {
        *raw = after.clone()
    }
}
