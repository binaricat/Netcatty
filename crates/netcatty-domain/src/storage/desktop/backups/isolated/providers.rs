//! Electron embeds independently protected fields inside the encrypted backup.
use super::*;
use crate::storage::provider_fields::{
    decrypt_secret_field_with_store, encrypt_secret_field_with_store,
};

fn unavailable() -> DomainError {
    DomainError::SecretStore("Cannot verify provider credentials. Unlock the original profile and destination keyring, then retry.".into())
}

fn visit(
    ai: &mut Value,
    mut field: impl FnMut(&mut Value) -> Result<(), DomainError>,
) -> Result<(), DomainError> {
    let object = ai.as_object_mut().ok_or_else(incomplete)?;
    let mut ids = std::collections::HashSet::new();
    if let Some(list) = object.get_mut("providers") {
        for row in list.as_array_mut().ok_or_else(incomplete)? {
            let id = row["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(incomplete)?;
            if !ids.insert(id.to_owned()) || row.get("credentialSlot").is_some() {
                return Err(incomplete());
            }
            if let Some(value) = row.get_mut("apiKey") {
                field(value)?;
            }
            if let Some(headers) = row.get_mut("customHeaders") {
                let headers = headers.as_object_mut().ok_or_else(incomplete)?;
                let mut names: Vec<_> = headers.keys().cloned().collect();
                names.sort();
                for name in names {
                    field(&mut headers[&name])?;
                }
            }
        }
    }
    if let Some(search) = object.get_mut("webSearchConfig") {
        if !search.is_object() || search.get("credentialSlot").is_some() {
            return Err(incomplete());
        }
        if let Some(value) = search.get_mut("apiKey") {
            field(value)?;
        }
    }
    Ok(())
}

pub(in crate::storage::desktop) fn reprotect(
    payload: &mut SyncPayload,
    current: &SyncPayload,
    target: &dyn SecretStore,
    mut open: impl FnMut(&[u8]) -> Result<Zeroizing<String>, DomainError>,
) -> Result<(), DomainError> {
    reprotect_fields(payload, current, target, |field| {
        let raw = field.as_str().ok_or_else(incomplete)?;
        let data = BASE64
            .decode(raw.strip_prefix("enc:v1:").ok_or_else(incomplete)?)
            .map_err(|_| incomplete())?;
        if data.is_empty() {
            return Err(incomplete());
        }
        open(&data).map_err(|_| unavailable())
    })
}

pub(in crate::storage::desktop) fn reprotect_fields(
    payload: &mut SyncPayload,
    current: &SyncPayload,
    target: &dyn SecretStore,
    mut open: impl FnMut(&Value) -> Result<Zeroizing<String>, DomainError>,
) -> Result<(), DomainError> {
    let Some(settings) = payload.raw_settings_json.as_mut() else {
        return Ok(());
    };
    let Some(ai) = settings.get_mut("ai") else {
        return Ok(());
    };
    // Finish all source authorizations before provisioning the destination key.
    let mut clear = Vec::new();
    visit(ai, |field| {
        let raw = field.as_str().ok_or_else(incomplete)?;
        if raw.is_empty() {
            return Ok(());
        }
        let value = open(field)?;
        if value.is_empty() || value.starts_with("enc:") {
            return Err(unavailable());
        }
        clear.push(value);
        Ok(())
    })?;
    if clear.is_empty() {
        return Ok(());
    }
    // Reuse only a complete matching configuration after verifying every source
    // value. A name, ID or endpoint alone cannot authorize a local credential.
    let prior = current.raw_settings_json.as_ref().and_then(|s| s.get("ai"));
    // Never replace a lost field key underneath the rollback copy.
    if let Some(mut local) = prior.cloned() {
        if let Some(search) = local
            .get_mut("webSearchConfig")
            .and_then(Value::as_object_mut)
        {
            search.remove("credentialSlot");
        }
        visit(&mut local, |field| {
            if field == "" || field.is_null() {
                return Ok(());
            }
            let raw = field
                .as_str()
                .filter(|s| s.starts_with("enc:v1:"))
                .ok_or_else(unavailable)?;
            if decrypt_secret_field_with_store(raw, target).unread {
                return Err(unavailable());
            }
            Ok(())
        })?;
    }
    let mut old = ai.clone();
    for name in ["providers", "webSearchConfig"] {
        if ai.get(name).is_some() {
            old[name] = prior
                .and_then(|p| p.get(name))
                .cloned()
                .unwrap_or(Value::Null);
        }
    }
    let mut shape = ai.clone();
    let mut previous = old.clone();
    let mut values = clear.iter();
    let matched = visit(&mut previous, |field| {
        if field == "" {
            return Ok(());
        }
        let raw = field
            .as_str()
            .filter(|s| s.starts_with("enc:v1:"))
            .ok_or_else(unavailable)?;
        let expected = values.next().ok_or_else(unavailable)?;
        if decrypt_secret_field_with_store(raw, target)
            .value
            .as_deref()
            != Some(expected.as_str())
        {
            return Err(unavailable());
        }
        *field = Value::Null;
        Ok(())
    })
    .is_ok();
    visit(&mut shape, |field| {
        if field != "" {
            *field = Value::Null;
        }
        Ok(())
    })?;
    if matched && shape == previous && values.next().is_none() {
        *ai = old;
    } else {
        let mut values = clear.iter();
        visit(ai, |field| {
            if field == "" {
                return Ok(());
            }
            let value = values.next().ok_or_else(unavailable)?;
            let sealed =
                encrypt_secret_field_with_store(value, target).map_err(|_| unavailable())?;
            if decrypt_secret_field_with_store(&sealed, target)
                .value
                .as_deref()
                != Some(value.as_str())
            {
                return Err(unavailable());
            }
            *field = Value::String(sealed);
            Ok(())
        })?;
    }
    payload.settings = serde_json::from_value(settings.clone()).ok();
    Ok(())
}
