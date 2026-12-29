//! Chromium stores one JSON array per key. Decode its elements independently;
//! the shared wire types must stay strict for backups and sync.
use super::*;
use crate::models::{Identity, KnownHost, Note, Snippet, SshKey};
use std::collections::HashSet;

impl Db {
    // Device-local metadata only. Never register or open an Electron file path.
    pub(super) fn managed_sources(&self) -> Option<Vec<Value>> {
        let raw = self.read("netcatty_managed_sources_v1").ok()??;
        let mut rows: Vec<Value> = serde_json::from_str(&raw).ok()?;
        let repeated = credentials::recovery::duplicates(&rows);
        rows.retain(|row| {
            row["type"] == "ssh_config"
                && ["id", "groupName", "filePath"].iter().all(|&key| {
                    row[key].as_str().is_some_and(|s| !s.trim().is_empty())
                })
                && !repeated.contains(row["id"].as_str().unwrap_or_default())
        });
        Some(rows)
    }

    pub(super) fn optional(&self, key: &str, partial: &mut bool) -> Option<String> {
        // The DB was already read under lock. Only value decoding can fail here.
        self.read(key).unwrap_or_else(|_| {
            *partial = true;
            None
        })
    }

    pub(super) fn records(&self, key: &str, partial: &mut bool) -> Option<Vec<Value>> {
        match self.read(key) {
            Ok(None) => None,
            Ok(Some(raw)) if let Ok(rows) = serde_json::from_str(&raw) => Some(rows),
            _ => {
                *partial = true;
                Some(Vec::new())
            }
        }
    }
}

fn strings(rows: Vec<Value>, partial: &mut bool) -> Vec<String> {
    rows.into_iter()
        .filter_map(|row| match row {
            Value::String(s) if !s.trim().is_empty() => Some(s),
            _ => {
                *partial = true;
                None
            }
        })
        .collect()
}

fn entities<T: serde::de::DeserializeOwned>(
    rows: Vec<Value>,
    field: &str,
    partial: &mut bool,
) -> Vec<T> {
    let mut ids = HashSet::new();
    let mut ambiguous = HashSet::new();
    for id in rows.iter().filter_map(|row| row["id"].as_str()) {
        if !ids.insert(id.to_owned()) {
            ambiguous.insert(id.to_owned());
        }
    }
    let count = rows.len();
    let mut notes = HashSet::new();
    let mut occurrences = std::collections::HashMap::new();
    let result: Vec<_> = rows
        .into_iter()
        .filter_map(|mut row| {
            let map = row.as_object_mut()?;
            let id = map.get("id").and_then(Value::as_str).unwrap_or_default();
            if field == "notes" {
                if !map.get("title").is_some_and(Value::is_string)
                    && !map.get("content").is_some_and(Value::is_string)
                {
                    return None;
                }
                if id.trim().is_empty() || !notes.insert(id.to_owned()) {
                    // Source order can change when another row is repaired. Give
                    // identical legacy notes distinct, repeatable native IDs.
                    let hash = backup_codec::digest(&serde_json::to_vec(map).ok()?);
                    let stem = Uuid::from_bytes(hash[..16].try_into().ok()?);
                    let n = occurrences.entry(stem).or_insert(0usize);
                    loop {
                        *n += 1;
                        let generated = format!("legacy-{stem}-{n}");
                        if !ids.contains(&generated) {
                            map.insert("id".into(), generated.into());
                            break;
                        }
                    }
                }
                for key in ["title", "content"] {
                    if !map.get(key).is_some_and(Value::is_string) {
                        map.insert(key.into(), "".into());
                    }
                }
                for key in ["tags", "linkedHostIds"] {
                    if let Some(Value::Array(values)) = map.get_mut(key) {
                        values.retain(Value::is_string);
                    }
                }
                let created = map
                    .get("createdAt")
                    .and_then(Value::as_i64)
                    .unwrap_or_default();
                map.insert("createdAt".into(), created.into());
                if !map.get("updatedAt").is_some_and(Value::is_i64) {
                    map.insert("updatedAt".into(), created.into());
                }
            } else if id.trim().is_empty() || ambiguous.contains(id) {
                return None;
            }
            if let Some(order) = map.get_mut("order").filter(|v| !v.is_i64()) {
                *order = order
                    .as_f64()
                    .map(|v| Value::from(v as i64))
                    .unwrap_or_default();
            }
            if field == "knownHosts" {
                map.entry("keyType").or_insert_with(|| "".into());
                map.entry("discoveredAt").or_insert_with(|| 0.into());
            }
            // Retain unknown extension fields. Test optional presentation fields
            // against the typed record, never strip auth, targeting or route data.
            if let Ok(item) = T::deserialize(&row) {
                return Some(item);
            }
            let optional: &[&str] = match field {
                "notes" => &["tags", "linkedHostIds", "isPinned", "group"],
                "knownHosts" => &["lastSeen", "convertedToHostId"],
                "snippets" => &["tags", "description", "package", "shortkey"],
                "keys" => &["keySize"],
                _ => &[],
            };
            let mut clean = row.clone();
            for key in optional {
                clean.as_object_mut()?.remove(*key);
            }
            let mut item = T::deserialize(&clean).ok()?;
            for key in optional {
                if let Some(value) = row.get(*key) {
                    clean[*key] = value.clone();
                    if let Ok(updated) = T::deserialize(&clean) {
                        item = updated;
                    } else {
                        clean.as_object_mut()?.remove(*key);
                    }
                }
            }
            Some(item)
        })
        .collect();
    *partial |= count != result.len();
    result
}

pub(super) fn load(db: &Db, payload: &mut SyncPayload, partial: &mut bool) {
    for &(key, field) in electron::COLLECTIONS {
        match field {
            "notes" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.notes = entities::<Note>(rows, field, partial);
                }
            }
            "noteGroups" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.note_groups = strings(rows, partial);
                }
            }
            "snippets" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.snippets = entities::<Snippet>(rows, field, partial);
                }
            }
            "snippetPackages" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.snippet_packages = strings(rows, partial);
                }
            }
            "keys" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.keys = entities::<SshKey>(rows, field, partial);
                }
            }
            "identities" => {
                if let Some(rows) = db.records(key, partial) {
                    payload.identities = entities::<Identity>(rows, field, partial);
                }
            }
            "knownHosts" => {
                if let Some(rows) = db.records(key, partial) {
                    let mut pins = entities::<KnownHost>(rows, field, partial);
                    crate::credentials::normalize_known_hosts(&mut pins);
                    let mut seen = HashSet::new();
                    let mut conflicts = HashSet::new();
                    let selector = |pin: &KnownHost| {
                        (
                            pin.hostname.trim().to_lowercase(),
                            pin.port,
                            pin.key_type.clone(),
                        )
                    };
                    for pin in &pins {
                        if !seen.insert(selector(pin)) {
                            conflicts.insert(selector(pin));
                        }
                    }
                    let count = pins.len();
                    pins.retain(|pin| {
                        !pin.hostname.trim().is_empty()
                            && pin.port != 0
                            && !pin.key_type.trim().is_empty()
                            && !pin.public_key.trim().is_empty()
                            && !conflicts.contains(&selector(pin))
                    });
                    *partial |= count != pins.len();
                    payload.known_hosts = pins;
                }
            }
            _ => (),
        }
    }
}

pub(super) fn groups(db: &Db, partial: &mut bool) -> Vec<String> {
    strings(
        db.records("netcatty_groups_v1", partial)
            .unwrap_or_default(),
        partial,
    )
}
