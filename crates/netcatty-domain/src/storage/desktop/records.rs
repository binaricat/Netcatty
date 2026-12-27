//! Bridge existing runtime secret slots to fields on the same Electron records.
//! A host edit stages ciphertext in memory; committing the vault publishes it.
use super::*;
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
        if !is_slot(key) {
            return self.other.get_secret(key);
        }
        let value = self.slots.lock().map_err(|_| invalid())?.get(key).cloned();
        value.map(|s| self.fields.open(&s)).transpose()
    }
    fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
        if !is_slot(key) {
            return self.other.set_secret(key, value);
        }
        let sealed = self.fields.seal(value)?;
        self.change_slot(key, Some(sealed))
    }
    fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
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
