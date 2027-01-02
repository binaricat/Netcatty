//! Electron's device-local autocomplete store is independent of shell history.
use super::{invalid, seed::Reader, Desktop, DomainError};
use crate::completion_history::Entry;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) const HISTORY: &str = "netcatty:commandHistory";
pub(super) const CLEARED: &str = "netcatty:commandHistoryCleared";
pub(super) const SEEDED_PREFIX: &str = "netcatty:localHistSeeded:";
pub(super) const LOCAL_SEEDED: &str = "netcatty:localHistSeeded:local-terminal";

// sessionFactories.ts and TerminalSessionEntity::completion_host_key use
// different sentinels for a local terminal without a saved host.
fn host_key(id: &str) -> &str {
    match id {
        "local-terminal" => "local-shell",
        _ => id,
    }
}

pub(super) fn was_seeded(db: &dyn Reader, host: &str) -> Result<bool, DomainError> {
    let remote_key;
    let key = if host_key(host) == "local-shell" {
        LOCAL_SEEDED
    } else {
        remote_key = format!("{SEEDED_PREFIX}{host}");
        &remote_key
    };
    Ok(db.read(key)?.as_deref() == Some("true"))
}

fn visible(db: &dyn Reader, entries: &[Value]) -> Vec<(usize, Entry)> {
    // Commands recorded after a clear remain valid. Never reconstruct a
    // missing or corrupt command store from old shell-history rows.
    let mut hosts = BTreeMap::<String, usize>::new();
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for (index, value) in entries.iter().enumerate() {
        let Ok(mut row) = Entry::deserialize(value) else {
            db.malformed();
            continue;
        };
        if row.host_id.is_empty()
            || row.command.trim().is_empty()
            || row.command.encode_utf16().count() > 2000
            || row.frequency == 0
            || !matches!(row.os.as_str(), "linux" | "windows" | "macos")
        {
            db.malformed();
            continue;
        }
        row.host_id = host_key(&row.host_id).into();
        let count = hosts.entry(row.host_id.clone()).or_default();
        if *count == 5000 || !seen.insert((row.host_id.clone(), row.command.clone())) {
            continue;
        }
        *count += 1;
        rows.push((index, row));
        if rows.len() == 10000 {
            break;
        }
    }
    rows
}

fn decode(text: &str) -> Option<Value> {
    let store: Value = serde_json::from_str(text).ok()?;
    (store["version"] == 1 && store["entries"].is_array()).then_some(store)
}

pub(super) fn seed(db: &dyn Reader, doc: &mut Value) -> Result<bool, DomainError> {
    let cleared = db.read(CLEARED)?.as_deref() == Some("true");
    let local_seeded = was_seeded(db, "local-shell")?;
    let raw = db.read(HISTORY)?;
    let store = raw.as_deref().and_then(decode);
    if raw.is_some() && store.is_none() { db.malformed(); }
    let rows: Vec<Entry> = store.as_ref().and_then(|s| s["entries"].as_array())
        .map(|entries| visible(db, entries).into_iter().map(|(_, entry)| entry).collect())
        .unwrap_or_default();
    let mut seeded = Vec::new();
    if local_seeded {
        seeded.push("local-shell".to_owned());
    }
    let hosts: std::collections::BTreeSet<_> = rows.iter().map(|entry| &entry.host_id).collect();
    for id in hosts.into_iter().filter(|id| id.as_str() != "local-shell") {
        if was_seeded(db, id)? {
            seeded.push(id.clone());
        }
    }
    doc["completionHistory"] = serde_json::json!(rows);
    doc["completionSeededHosts"] = serde_json::json!(seeded);
    doc["completionHistoryCleared"] = cleared.into();
    Ok(raw.is_some() || cleared || local_seeded)
}

pub(super) fn stage(
    desktop: &Desktop,
    doc: &mut Value,
    updates: &mut Vec<(&'static str, Option<String>)>,
    seeded: &mut Vec<String>,
) -> Result<(), DomainError> {
    let fields = doc.as_object_mut().ok_or_else(invalid)?;
    let next = fields.remove("completionHistory");
    let cleared = fields.remove("completionHistoryCleared") == Some(Value::Bool(true));
    let first_clear = cleared && desktop.read(CLEARED)?.as_deref() != Some("true");
    if first_clear { updates.push((CLEARED, Some("true".into()))); }
    // Seed and clear flags are sticky. Never remove a marker just because
    // the last command for its host was evicted.
    if let Some(Value::Array(hosts)) = fields.remove("completionSeededHosts") {
        let mut seen = HashSet::new();
        for host in &hosts {
            let id = host.as_str().ok_or_else(invalid)?;
            if !seen.insert(host_key(id)) { continue; }
            if host_key(id) == "local-shell" {
                if desktop.read(LOCAL_SEEDED)?.as_deref() != Some("true") {
                    updates.push((LOCAL_SEEDED, Some("true".into())));
                }
            } else {
                let key = format!("{SEEDED_PREFIX}{id}");
                if desktop.db.read(&key)?.as_deref() != Some("true") {
                    seeded.push(key);
                }
            }
        }
    }
    if next.is_none() && !first_clear { return Ok(()); }
    let next: Vec<Entry> = serde_json::from_value(next.unwrap_or_else(|| json!([]))).map_err(|_| invalid())?;
    let mut store = match desktop.db.read_optional(HISTORY, || Some(String::new()))? {
        Some(text) => match decode(&text) {
            Some(store) => store,
            None if next.is_empty() && !first_clear => return Ok(()),
            None => return Err(invalid()),
        },
        None => json!({"clearGeneration":0, "version":1, "entries":[]}),
    };
    let entries = store["entries"].as_array_mut().ok_or_else(invalid)?;
    let before = visible(desktop, entries);
    if !first_clear && before.iter().map(|(_, row)| row).eq(&next) { return Ok(()); }
    let clear = first_clear || (cleared && next.is_empty() && !before.is_empty());
    let mut originals = HashMap::new();
    let mut hidden = Vec::new();
    let mut start = 0;
    for (index, entry) in before {
        hidden.extend(entries[start..index].iter_mut().map(Value::take));
        start = index + 1;
        originals.insert((entry.host_id, entry.command), entries[index].take());
    }
    hidden.extend(entries[start..].iter_mut().map(Value::take));
    let mut merged = Vec::with_capacity(next.len());
    for mut entry in next {
        let original = originals.remove(&(entry.host_id.clone(), entry.command.clone()));
        if entry.host_id == "local-shell" {
            entry.host_id = original.as_ref().and_then(|v| v["hostId"].as_str()).unwrap_or("local-terminal").into();
        }
        let Value::Object(mut row) = original.unwrap_or_else(|| json!({})) else { return Err(invalid()) };
        let Value::Object(fields) = json!(entry) else { return Err(invalid()) };
        row.extend(fields);
        merged.push(Value::Object(row));
    }
    if !clear {
        merged.extend(hidden);
    }
    store["entries"] = Value::Array(merged);
    if clear {
        store["clearGeneration"] = store["clearGeneration"].as_u64().unwrap_or(0).checked_add(1).ok_or_else(invalid)?.into();
    }
    updates.push((HISTORY, Some(store.to_string())));
    Ok(())
}
