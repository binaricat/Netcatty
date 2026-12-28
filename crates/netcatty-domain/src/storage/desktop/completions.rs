//! Import only the device-local autocomplete store once, independently of
//! shell history. In particular, a global clear forbids future histfile seeding.
use super::{seed::Reader, DomainError};
use crate::completion_history::Entry;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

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

pub(super) fn seed(db: &dyn Reader, doc: &mut Value) -> Result<bool, DomainError> {
    let cleared = db.read(CLEARED)?.as_deref() == Some("true");
    let local_seeded = db.read(LOCAL_SEEDED)?.as_deref() == Some("true");
    let raw = db.read(HISTORY)?;
    if raw.is_none() && !cleared && !local_seeded {
        return Ok(false);
    }
    // Commands recorded after a clear remain valid. Never reconstruct a
    // missing or corrupt command store from old shell-history rows.
    let mut hosts = BTreeMap::<String, usize>::new();
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    let present = raw.is_some();
    let mut store = raw
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|store| store["version"] == 1);
    if let Some(entries) = store
        .as_mut()
        .and_then(|store| store.get_mut("entries"))
        .and_then(Value::as_array_mut)
    {
        for value in entries.drain(..) {
            let Ok(mut row) = serde_json::from_value::<Entry>(value) else {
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
            let count = hosts.entry(row.host_id.clone()).or_default();
            row.host_id = host_key(&row.host_id).into();
            if *count == 5000 || !seen.insert((row.host_id.clone(), row.command.clone())) {
                continue;
            }
            *count += 1;
            rows.push(row);
            if rows.len() == 10000 {
                break;
            }
        }
    } else if present {
        db.malformed();
    }
    let mut seeded = Vec::new();
    if local_seeded {
        seeded.push("local-shell".to_owned());
    }
    for id in hosts.keys().filter(|id| id.as_str() != "local-terminal") {
        if db
            .read(&format!("{SEEDED_PREFIX}{id}"))?
            .as_deref()
            == Some("true")
        {
            seeded.push(id.clone());
        }
    }
    doc["completionHistory"] = serde_json::json!(rows);
    doc["completionSeededHosts"] = serde_json::json!(seeded);
    doc["completionHistoryCleared"] = cleared.into();
    Ok(true)
}
