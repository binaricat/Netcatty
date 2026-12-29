//! Same-profile import only. Never clear a broken credential in place: doing
//! that can activate inherited passwords, default keys or a different route.
use super::*;
use crate::default_key_passphrases::{alias_paths, path_key, DefaultKeyPassphraseFile};
use serde::Deserialize;
use std::cell::OnceCell;

#[cfg(test)]
mod tests;

// Cache failures too: an incomplete wallet lookup cannot justify trying a
// subset of keys, or probing the same locked wallet for every row.
#[derive(Default)]
pub(in super::super) struct SourceCache {
    pub(super) key: OnceCell<Option<Source>>,
    #[cfg(target_os = "linux")]
    target: OnceCell<bool>,
    pub(in super::super) device: Option<std::sync::Arc<Device>>,
}

fn read_field(root: &Path, source: &SourceCache, value: &Value) -> Option<String> {
    if value == "" {
        return Some(String::new());
    }
    let text = read_secret(root, source, value)?;
    // A readable Electron key does not imply permission to create the native
    // key. Keep the owner pending rather than persisting a cleared credential.
    target_ready(source).then_some(text)
}

fn target_ready(source: &SourceCache) -> bool {
    #[cfg(target_os = "linux")]
    if let Some(device) = &source.device {
        return *source.target.get_or_init(|| device.prepare_import_key());
    }
    true
}

fn read_secret(root: &Path, source: &SourceCache, value: &Value) -> Option<String> {
    let blob = BASE64
        .decode(value.as_str()?.strip_prefix("enc:v1:")?)
        .ok()?;
    #[cfg(target_os = "linux")]
    if !blob.starts_with(b"v11") || blob.len() < 19 || (blob.len() - 3) % 16 != 0 {
        return None;
    }
    #[cfg(windows)]
    if !(blob.starts_with(b"v10") && blob.len() >= 31 || blob.starts_with(b"\x01\0\0\0")) {
        return None;
    }
    source
        .key
        .get_or_init(|| load(root).ok())
        .as_ref()?
        .decrypt(&blob)
        .ok()
        .filter(|s| !s.is_empty() && !s.starts_with("enc:"))
}

fn duplicates(rows: &[Value]) -> HashSet<String> {
    let mut seen = HashSet::new();
    rows.iter()
        .filter_map(|row| row["id"].as_str())
        .filter(|id| !seen.insert(*id))
        .map(str::to_owned)
        .collect()
}

pub(in super::super) fn valid_refs(
    row: &Value,
    keys: &HashSet<String>,
    identities: &HashSet<String>,
    proxies: &HashSet<String>,
) -> bool {
    let reference = |name: &str| row[name].as_str().filter(|id| !id.is_empty());
    let identity = reference("identityId");
    let key = reference("identityFileId");
    if [
        identity,
        reference("telnetIdentityId"),
        row["rdpConfig"]["identityId"].as_str(),
        row["vncConfig"]["identityId"].as_str(),
        row["proxyConfig"]["identityId"].as_str(),
    ]
    .into_iter()
    .flatten()
    .any(|id| !id.is_empty() && !identities.contains(id))
        || key.is_some_and(|id| !keys.contains(id))
        || reference("proxyProfileId").is_some_and(|id| !proxies.contains(id))
    {
        return false;
    }
    if key.is_some() || identity.is_some() {
        return true;
    }
    match row["authMethod"].as_str() {
        Some("certificate") => false,
        Some("key") => row["identityFilePaths"].as_array().is_some_and(|paths| {
            !paths.is_empty()
                && paths.iter().all(|path| {
                    path.as_str()
                        .is_some_and(address_book::valid_reference_path)
                })
        }),
        _ => true,
    }
}

#[cfg(test)]
pub(in super::super) fn recover(
    root: &Path,
    doc: &mut Value,
    protected: bool,
    partial: &mut bool,
) -> Result<(), DomainError> {
    recover_with_source(root, doc, protected, partial, &SourceCache::default())
}

pub(in super::super) fn recover_with_source(
    root: &Path,
    doc: &mut Value,
    protected: bool,
    partial: &mut bool,
    source: &SourceCache,
) -> Result<(), DomainError> {
    let payload = doc
        .get_mut("payload")
        .and_then(Value::as_object_mut)
        .ok_or_else(invalid)?;
    let mut keys = HashSet::new();
    let mut identities = HashSet::new();
    let mut proxies = HashSet::new();
    let mut blocked = HashSet::new();
    for name in [
        "keys",
        "identities",
        "proxyProfiles",
        "groupConfigs",
        "hosts",
    ] {
        let Some(value) = payload.get_mut(name) else {
            continue;
        };
        let rows = value.as_array_mut().ok_or_else(invalid)?;
        let ambiguous = duplicates(rows);
        for mut row in std::mem::take(rows) {
            let id = row["id"].as_str().unwrap_or_default().to_owned();
            let valid = (name == "groupConfigs"
                || (!id.trim().is_empty() && !ambiguous.contains(&id)))
                && match name {
                    "keys" => crate::models::SshKey::deserialize(&row)
                        .is_ok_and(|key| valid_key(&key, true)),
                    "identities" => {
                        crate::models::Identity::deserialize(&row).is_ok_and(|identity| {
                            identity
                                .extras
                                .iter()
                                .all(|(k, v)| address_book::metadata(k, v))
                                && match identity.key_id {
                                    Some(id) => keys.contains(&id),
                                    None => identity.auth_method == IdentityAuthMethod::Password,
                                }
                        })
                    }
                    "proxyProfiles" => row["config"]["identityId"]
                        .as_str()
                        .is_none_or(|id| id.is_empty() || identities.contains(id)),
                    _ => valid_refs(&row, &keys, &identities, &proxies),
                };
            if !valid || !open_row(root, source, protected, name, &mut row)? {
                *partial = true;
                if name == "groupConfigs" {
                    blocked.insert(row["path"].as_str().ok_or_else(invalid)?.to_owned());
                }
                continue;
            }
            match name {
                "keys" => {
                    keys.insert(id);
                }
                "identities" => {
                    identities.insert(id);
                }
                "proxyProfiles" => {
                    proxies.insert(id);
                }
                _ => {}
            }
            rows.push(row);
        }
    }
    // Never let a descendant inherit a different group's credentials.
    for (name, field) in [("groupConfigs", "path"), ("hosts", "group")] {
        if let Some(rows) = payload.get_mut(name).and_then(Value::as_array_mut) {
            rows.retain(|row| {
                row[field].as_str().is_none_or(|path| {
                    !blocked.contains(path)
                        && !path
                            .match_indices('/')
                            .any(|(i, _)| blocked.contains(&path[..i]))
                })
            });
        }
    }
    Ok(())
}

pub(in super::super) fn open_row(
    root: &Path,
    source: &SourceCache,
    protected: bool,
    name: &str,
    row: &mut Value,
) -> Result<bool, DomainError> {
    for pointer in paths(name) {
        let Some(value) = row.pointer_mut(pointer) else {
            continue;
        };
        if value.is_null() || value == "" {
            continue;
        }
        if !protected {
            return Err(invalid());
        }
        let Some(plain) = read_field(root, source, value) else {
            return Ok(false);
        };
        *value = plain.into();
    }
    Ok(name != "hosts" || check_totp(row).is_ok())
}

// Deserializing into a map would let the last duplicate silently win.
struct Paths(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Paths {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = Paths;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an Electron file-passphrase map")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Paths, M::Error> {
                let mut rows = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    rows.push(pair);
                }
                Ok(Paths(rows))
            }
        }
        de.deserialize_map(Entries)
    }
}

pub(in super::super) fn open_file_passphrases(
    root: &Path,
    raw: Option<&str>,
    protected: bool,
    partial: &mut bool,
    source: &SourceCache,
) -> Result<Option<Zeroizing<String>>, DomainError> {
    let Some(raw) = raw else { return Ok(None) };
    let Ok(Paths(rows)) = serde_json::from_str(raw) else {
        *partial = true;
        return Ok(None);
    };
    if !protected && !rows.is_empty() {
        return Err(invalid());
    }
    let mut file = DefaultKeyPassphraseFile::default();
    let home = dirs::home_dir();
    let home = home.as_ref().and_then(|p| p.to_str());
    // A bad entry must not expose another value through a path alias.
    let mut seen = HashSet::new();
    let mut ambiguous = HashSet::new();
    let aliases = |path: &str| {
        alias_paths(path, home)
            .iter()
            .map(|p| path_key(p))
            .collect::<HashSet<_>>()
    };
    for (path, _) in &rows {
        for key in aliases(path) {
            if !seen.insert(key.clone()) {
                ambiguous.insert(key);
            }
        }
    }
    for (path, text) in rows {
        if !address_book::valid_reference_path(&path) || !aliases(&path).is_disjoint(&ambiguous) {
            *partial = true;
            continue;
        }
        if let Some(value) = read_field(root, source, &text) {
            file.entries.insert(path, value);
        } else {
            *partial = true;
        }
    }
    if file.entries.is_empty() {
        return Ok(None);
    }
    // Even a map containing only empty passphrases is sealed as one slot.
    if !target_ready(source) {
        *partial = true;
        return Ok(None);
    }
    serde_json::to_string(&file)
        .map(Zeroizing::new)
        .map(Some)
        .map_err(|_| invalid())
}

// The strict backup codec subsequently seals and verifies every retained field.
pub(super) fn filter_ai(
    root: &Path,
    source: &SourceCache,
    ai: &mut Value,
    partial: &mut bool,
) -> Result<(), DomainError> {
    let readable = |row: &Value, provider: bool| -> bool {
        let Some(object) = row.as_object() else {
            return false;
        };
        if !object.iter().all(|(k, v)| match k.as_str() {
            "providerId" | "apiKey" => v.is_string(),
            "enabled" => v.is_boolean(),
            "apiHost" => !provider && v.is_string(),
            "maxResults" => !provider && v.is_number(),
            "id" | "name" | "style" | "openaiApi" | "iconId" | "iconDataUrl" | "baseURL"
            | "baseUrl" | "defaultModel" => provider && v.is_string(),
            "customHeaders" => provider && v.is_object(),
            "skipTLSVerify" => provider && v.is_boolean(),
            "contextWindow" => provider && v.is_number(),
            "modelContextWindows" => {
                provider
                    && v.as_object()
                        .is_some_and(|m| m.values().all(Value::is_number))
            }
            "advancedParams" => {
                provider
                    && v.as_object().is_some_and(|m| {
                        m.iter().all(|(name, value)| match name.as_str() {
                            "maxTokens" | "temperature" | "topP" | "frequencyPenalty"
                            | "presencePenalty" => value.is_number(),
                            "reasoningEffort" => value.is_string(),
                            _ => false,
                        })
                    })
            }
            // An unknown string may be an unprotected credential. Only carry
            // additional presentation and numeric metadata into native settings.
            "color" | "description" | "label" => v.is_string(),
            _ => (v.is_number() || v.is_boolean() || v.is_null()) && address_book::metadata(k, v),
        }) {
            return false;
        }
        let headers = row["customHeaders"].as_object().map(|map| map.values());
        for value in row
            .get("apiKey")
            .into_iter()
            .chain(headers.into_iter().flatten())
        {
            if read_field(root, source, value)
                .map(Zeroizing::new)
                .is_none()
            {
                return false;
            }
        }
        true
    };
    let object = ai.as_object_mut().ok_or_else(invalid)?;
    if let Some(value) = object.get_mut("providers") {
        if !value.is_array() {
            *value = json!([]);
            *partial = true;
        }
        let rows = value.as_array_mut().ok_or_else(invalid)?;
        let ambiguous = duplicates(rows);
        for row in std::mem::take(rows) {
            if row["id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty() && !ambiguous.contains(id))
                && readable(&row, true)
            {
                rows.push(row);
            } else {
                *partial = true;
            }
        }
    }
    if let Some(search) = object.get("webSearchConfig") {
        if !readable(search, false) {
            object.remove("webSearchConfig");
            *partial = true;
        }
    }
    let selected = object
        .get("activeProviderId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !object
        .get("providers")
        .and_then(Value::as_array)
        .is_some_and(|rows| rows.iter().any(|r| r["id"] == selected))
    {
        *partial |= !selected.is_empty() || object.get("activeModelId").is_some_and(|m| m != "");
        object.remove("activeProviderId");
        object.remove("activeModelId");
    }
    Ok(())
}
