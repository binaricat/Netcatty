//! Keep the selected search configuration portable and its credential in this profile's secret store.
use super::{settings_runtime::SettingsRuntime, vault_runtime::VaultRuntime};
use netcatty_domain::{DomainError, models::AppSettings};
use netcatty_transport::web_search::{Config, Provider};
use serde_json::Value;
use uuid::Uuid;

pub(crate) fn config(settings: &AppSettings) -> Config {
    if let Some(raw) = settings.ai.extras.get("webSearchConfig") {
        return serde_json::from_value(raw.clone()).unwrap_or_default();
    }
    let Some(old) = settings.ai.extras.get("webSearch") else {
        return Config::default();
    };
    let provider = old["provider"].as_str().and_then(Provider::from_id);
    Config {
        provider_id: provider.unwrap_or_default(),
        enabled: provider.is_some() && old["enabled"].as_bool() == Some(true),
        api_host: if provider.is_some() {
            old["endpoint"].as_str().unwrap_or_default().into()
        } else {
            String::new()
        },
        ..Default::default()
    }
}
fn slot(id: Uuid) -> String {
    format!("ai-search/{id}")
}
pub(crate) fn key(vault: &VaultRuntime, config: &Config) -> Result<Option<String>, DomainError> {
    match config.credential_slot {
        Some(id) => vault.cloud_credentials(&slot(id)),
        None => config
            .sealed_api_key
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| vault.unseal_ai_credential(s))
            .transpose(),
    }
}

pub(crate) enum Edit {
    Enabled(bool),
    Provider(Provider),
    Key(String),
    Connection { host: String, key: Option<String> },
    Limit(u8),
}

pub(crate) fn same_binding(a: &Config, b: &Config) -> bool {
    a.provider_id == b.provider_id
        && a.endpoint() == b.endpoint()
        && a.credential_slot == b.credential_slot
        && a.sealed_api_key == b.sealed_api_key
}

pub(crate) fn update(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
    observed: &Config,
    edit: Edit,
) -> Result<Config, DomainError> {
    let mut stored = None;
    let mut sealed = None;
    if let Edit::Key(value) | Edit::Connection { key: Some(value), .. } = &edit {
        if !value.trim().is_empty() {
            if vault.shares_desktop() {
                sealed = Some(vault.seal_ai_credential(value.trim())?);
            } else {
                let id = Uuid::new_v4();
                vault.store_cloud_credentials(&slot(id), &value.trim())?;
                stored = Some(id);
            }
        }
    }
    let mut removed = None;
    let mut result = None;
    let saved = settings.try_update_envelope(|disk| {
        let current = config(&disk.settings);
        // Host, provider and key travel together. Never attach an old draft
        // to a changed destination or remove a concurrently rotated key.
        if current.provider_id != observed.provider_id
            || (!matches!(edit, Edit::Limit(_)) && !same_binding(&current, observed))
        {
            return Err(DomainError::Storage(
                "The search provider changed in another window. Reopen its settings.".into(),
            ));
        }
        let mut next = current.clone();
        if let Edit::Connection { host, .. } = &edit {
            next.api_host = host.clone();
        }
        let replace_key = matches!(edit, Edit::Key(_) | Edit::Provider(_) | Edit::Connection { key: Some(_), .. });
        if replace_key {
            next.sealed_api_key = None;
        }
        match edit {
            Edit::Enabled(on) => next.enabled = on,
            Edit::Provider(p) => {
                next.provider_id = p;
                next.api_host = p.endpoint().into();
                removed = next.credential_slot.take();
            }
            Edit::Key(_) | Edit::Connection { key: Some(_), .. } => {
                removed = next.credential_slot;
                next.credential_slot = stored;
                next.sealed_api_key = sealed;
            }
            Edit::Connection { key: None, .. } => {}
            Edit::Limit(limit) => next.max_results = limit.clamp(1, 20),
        }
        let mut wire =
            serde_json::to_value(&next).map_err(|e| DomainError::Storage(e.to_string()))?;
        // Retain fields written by a newer desktop release.
        if let Some(raw) = disk.settings.ai.extras.get("webSearchConfig").and_then(Value::as_object) {
            for (field, value) in raw {
                if !matches!(field.as_str(), "apiKey" | "credentialSlot" | "providerId" | "enabled" | "apiHost" | "maxResults") {
                    wire[field] = value.clone();
                }
            }
        }
        // Preserve a key imported from Electron until this user supplies a replacement.
        if !replace_key {
            if let Some(value) = disk
                .settings
                .ai
                .extras
                .get("webSearchConfig")
                .and_then(|v| v.get("apiKey"))
                .filter(|v| v.as_str().is_some_and(|s| s.starts_with("enc:v1:")))
            {
                wire["apiKey"] = value.clone();
            }
        }
        disk.settings
            .ai
            .extras
            .insert("webSearchConfig".into(), wire);
        if disk
            .settings
            .ai
            .extras
            .get("webSearch")
            .and_then(|v| v.get("provider"))
            .and_then(Value::as_str)
            .is_some_and(|p| Provider::from_id(p).is_some() || p == "Built-in")
        {
            disk.settings.ai.extras.remove("webSearch");
        }
        result = Some(next);
        Ok(())
    });
    if let Err(error) = saved {
        if let Some(id) = stored {
            vault.remove_cloud_credentials(&slot(id))?;
        }
        return Err(error);
    }
    if let Some(id) = removed {
        vault.remove_cloud_credentials(&slot(id))?;
    }
    Ok(result.unwrap())
}

pub(crate) fn migrate(
    settings: &mut SettingsRuntime,
    vault: &VaultRuntime,
) -> Result<Config, DomainError> {
    let initial = config(settings.settings());
    let current = settings.settings().ai.extras.get("webSearchConfig");
    let old = settings.settings().ai.extras.get("webSearch");
    let recognized = current.is_some()
        || old
            .and_then(|v| v["provider"].as_str())
            .and_then(Provider::from_id)
            .is_some();
    let clear = if recognized {
        current
            .or(old)
            .and_then(|v| v["apiKey"].as_str())
            .filter(|v| !v.is_empty() && !v.starts_with("enc:v1:"))
            .map(str::to_owned)
    } else {
        None
    };
    if let Some(clear) = clear {
        return update(settings, vault, &initial, Edit::Key(clear));
    }
    Ok(initial)
}
