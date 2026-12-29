//! AI credentials stay sealed while settings are displayed and saved. Only the
//! provider editor, request builder and encrypted cloud exchange need their values.
use super::*;
use crate::models::settings::AiSettings;
use serde_json::Map;

fn string_field(field: &str) -> bool {
    matches!(field, "activeProviderId" | "activeModelId")
}
fn records<'a>(field: &str, value: &'a Value) -> Result<&'a [Value], DomainError> {
    match field {
        "providers" => {
            let rows = value.as_array().ok_or_else(invalid)?;
            let mut seen = std::collections::BTreeSet::new();
            for row in rows {
                let id = row["id"].as_str().ok_or_else(invalid)?;
                if id.is_empty() || !seen.insert(id) {
                    return Err(invalid());
                }
            }
            Ok(rows)
        }
        "webSearchConfig" if value.is_object() && value.get("credentialSlot").is_none() => {
            Ok(std::slice::from_ref(value))
        }
        _ if string_field(field) && value.is_string() => Ok(&[]),
        _ => Err(invalid()),
    }
}

pub(super) fn read(db: &db::Startup<'_>, partial: &mut bool) -> Result<Value, DomainError> {
    let mut ai = json!({});
    for &(name, field) in electron::AI {
        let Some(raw) = db.projected(name, partial)? else { continue };
        let mut value = if string_field(field) {
            Value::String(raw)
        } else {
            serde_json::from_str(&raw).unwrap_or(Value::Null)
        };
        if field == "providers" {
            if let Some(rows) = value.as_array_mut() {
                let count = rows.len();
                let repeated = records::duplicates(field, rows);
                rows.retain(|row| row["id"].as_str().is_some_and(|id| !id.trim().is_empty() && !repeated.contains(id))
                    && supported_credentials(row));
                *partial |= rows.len() != count;
            } else {
                *partial = true;
                value = json!([]);
            }
        } else if records(field, &value).is_err() || !supported_credentials(&value) {
            *partial = true;
            continue;
        }
        ai[field] = value;
    }
    Ok(ai)
}

fn supported_credentials(row: &Value) -> bool {
    let valid = |v: &Value| v.is_null() || v == "" || v.as_str().is_some_and(Fields::sealed);
    valid(&row["apiKey"]) && (row["customHeaders"].is_null()
        || row["customHeaders"].as_object().is_some_and(|headers| headers.values().all(valid)))
}

// Omitted cloud fields leave the installed settings alone. Explicit removals
// delete the storage key and adjust Chromium's usage in the same batch.
pub(super) fn stage(
    data: &Desktop,
    current: &mut Value,
    incoming: &mut Map<String, Value>,
    updates: &mut Vec<(&'static str, Option<String>)>,
) -> Result<(), DomainError> {
    for &(name, field) in electron::AI {
        let Some(value) = incoming.remove(field) else {
            continue;
        };
        if current[field] == value {
            continue;
        }
        let mut packed = value.clone();
        if field == "providers" {
            if let Some(raw) = data.db.read(name)? {
                let old = serde_json::from_str(&raw).map_err(|_| invalid())?;
                if packed.is_null() { packed = json!([]); }
                records::preserve(&old, &current[field], field, &mut packed)?;
            }
        } else if field == "webSearchConfig" && current.get(field).is_none() && data.db.read(name)?.is_some() {
            return Err(invalid());
        }
        if value.is_null() {
            current.as_object_mut().ok_or_else(invalid)?.remove(field);
            let retained = packed.as_array().filter(|rows| !rows.is_empty()).map(|_| packed.to_string());
            updates.push((name, retained));
            continue;
        }
        // Reject accidental cleartext and unreadable device-bound replacements.
        let check = |v: &Value| -> Result<(), DomainError> {
            if v.is_null() || v == "" {
                return Ok(());
            }
            let encrypted = v
                .as_str()
                .filter(|s| s.starts_with("enc:v1:"))
                .ok_or_else(invalid)?;
            data.fields.open(encrypted)?;
            Ok(())
        };
        for record in records(field, &value)? {
            let previous = if field == "providers" {
                current[field].as_array().and_then(|rows| rows.iter().find(|r| r["id"] == record["id"]))
            } else { current.get(field) };
            if previous.is_none_or(|old| old["apiKey"] != record["apiKey"]) {
                check(&record["apiKey"])?;
            }
            if !record["customHeaders"].is_null() {
                for (name, v) in record["customHeaders"]
                    .as_object()
                    .ok_or_else(invalid)?
                {
                    if previous.is_none_or(|old| old["customHeaders"][name] != *v) { check(v)?; }
                }
            }
        }
        let encoded = if string_field(field) {
            value.as_str().ok_or_else(invalid)?.to_owned()
        } else {
            packed.to_string()
        };
        current[field] = value;
        updates.push((name, Some(encoded)));
    }
    Ok(())
}

impl Desktop {
    pub(super) fn validate_upgrade(&self) -> Result<(), DomainError> {
        for raw in self.slots.lock().map_err(|_| invalid())?.values() {
            if raw.is_empty() || (raw.starts_with("enc:") && !Fields::sealed(raw)) {
                return Err(invalid());
            }
        }
        // Validate envelopes only. Authorization belongs to the first use.
        let view = self.view.lock().map_err(|_| invalid())?;
        for (field, value) in view["ai"].as_object().ok_or_else(invalid)? {
            for row in records(field, value)? {
                if !supported_credentials(row) { return Err(invalid()); }
            }
        }
        drop(view);
        // The installed client will validate IndexedDB on its history worker.
        if ACTIVE.get().is_some_and(|(_, active)| std::ptr::eq(active.as_ref(), self)) && indexed_db::exists(&self.root) {
            return Ok(());
        }
        indexed_db::validate_upgrade(self)
    }
}

// No default-vault fallback in a protected successor transaction. Read the
// existing no-follow file through the ordinary native codec, including device
// field decryption, and recheck that there is no linked Electron receipt.
pub(super) fn validate_unattached_upgrade(
    store: &FileVaultStore,
    proof: Option<&Path>,
    native_successor: bool,
) -> Result<(), DomainError> {
    use std::io::Read;
    if !native_successor || proof != Some(store.root_dir()) || store.shares_desktop() {
        return Err(invalid());
    }
    db::require_unattached(store.root_dir())?;
    let mut file = indexed_db::open(&store.vault_file_path()).map_err(|_| invalid())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| invalid())?;
    let doc = store.read_json(&bytes)?;
    if !doc.get("payload").is_some_and(Value::is_object) {
        return Err(invalid());
    }
    let _: VaultSnapshot = serde_json::from_value(doc).map_err(|_| invalid())?;
    // An existing profile key must remain usable. A completely credential-free
    // vault without a key is legitimate. Never create a key to pass validation.
    if let Some(device) = &store.device {
        if ProfileSecrets::new(device.clone(), "vault").protection_available(true) == Some(false) {
            return Err(invalid());
        }
    }
    Ok(())
}

impl FileVaultStore {
    pub fn validate_desktop_upgrade(native_successor: bool) -> Result<(), DomainError> {
        let local = crate::profile_directory::profile_directory().ok_or_else(invalid)?;
        if let Some((root, data)) = ACTIVE.get() {
            if root != &local {
                return Err(invalid());
            }
            return data.validate_upgrade();
        }
        // A preferences-only Electron profile has no vault to migrate.
        if !native_successor && INITIAL_SETTINGS.get().is_some_and(|(path, _)| path == &local) {
            return Ok(());
        }
        validate_unattached_upgrade(
            &Self::with_dir(local),
            UNATTACHED.get().map(PathBuf::as_path),
            native_successor,
        )
    }

    pub fn desktop_has_providers(dir: &Path) -> Result<bool, DomainError> {
        let Some(data) = active(dir) else {
            return Ok(false);
        };
        let view = data.view.lock().map_err(|_| invalid())?;
        Ok(view["ai"].get("providers").is_some())
    }
    pub fn read_desktop_ai(dir: &Path, ai: &mut AiSettings) -> Result<(), DomainError> {
        let Some(data) = active(dir) else {
            return Ok(());
        };
        let view = data.view.lock().map_err(|_| invalid())?;
        let shared = &view["ai"];
        ai.providers = shared["providers"].as_array().cloned().unwrap_or_default();
        ai.active_provider_id = shared["activeProviderId"].as_str().map(str::to_owned);
        ai.active_model_id = shared["activeModelId"].as_str().map(str::to_owned);
        ai.extras.remove("webSearchConfig");
        if let Some(search) = shared.get("webSearchConfig") {
            ai.extras.insert("webSearchConfig".into(), search.clone());
        }
        Ok(())
    }

    pub fn save_desktop_ai(
        dir: &Path,
        before: &AiSettings,
        disk: &mut Value,
    ) -> Result<(), DomainError> {
        let Some(data) = active(dir) else {
            return Ok(());
        };
        let before = serde_json::to_value(before).map_err(|_| invalid())?;
        let mut view = data.view.lock().map_err(|_| invalid())?;
        let mut current = view["ai"].clone();
        let mut changes = Map::new();
        let ai = disk.as_object_mut().ok_or_else(invalid)?;
        for &(_, field) in electron::AI {
            let value = ai.remove(field).unwrap_or(Value::Null);
            if before[field] == value {
                continue;
            }
            if before[field] != current[field]
                && current[field] != value
                && !(field == "providers" && before[field] == json!([]) && current[field].is_null())
            {
                return Err(DomainError::Storage(
                    "AI settings changed. Reopen settings before editing.".into(),
                ));
            }
            changes.insert(field.into(), value);
        }
        let mut updates = vec![];
        stage(&data, &mut current, &mut changes, &mut updates)?;
        if !updates.is_empty() {
            data.db.commit(&updates)?;
            view["ai"] = current;
        }
        Ok(())
    }
}
