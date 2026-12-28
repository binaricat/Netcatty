//! Electron localStorage hotkey scheme and customKeyBindings.ts records.
//! Only seed a new native profile. The version and origin are Electron's
//! cross-window metadata, not shortcut names or native sync state.
#[cfg(test)]
use super::Db;
use super::{seed::Reader, DomainError};
use crate::models::{AppSettings, KeyBinding, KeyBindingExtra};
use serde_json::Value;
use std::collections::BTreeMap;

const SCHEME: &str = "netcatty_hotkey_scheme_v1";
const BINDINGS: &str = "netcatty_custom_key_bindings_v1";

pub(super) fn seed(db: &dyn Reader, settings: &mut AppSettings) -> Result<(), DomainError> {
    if let Some(scheme) = db
        .read(SCHEME)?
        .filter(|s| matches!(s.as_str(), "mac" | "pc" | "disabled"))
    {
        settings.extras.insert("hotkeyScheme".into(), scheme.into());
    }
    if let Some(raw) = db.read(BINDINGS)? {
        match parse(&raw) {
            Some(bindings) => settings.custom_key_bindings = bindings,
            None => db.malformed(),
        }
    }
    Ok(())
}

fn parse(raw: &str) -> Option<BTreeMap<String, KeyBinding>> {
    let doc: Value = serde_json::from_str(raw).ok()?;
    let record = doc.as_object()?;
    let envelope = [
        ("version", "origin"),
        ("__netcattySyncVersion", "__netcattySyncOrigin"),
    ]
    .iter()
    .any(|(v, o)| doc[*v].is_number() && doc[*o].is_string());
    let rows = if envelope {
        doc["bindings"].as_object()?
    } else {
        record
    };
    let chord = |row: &Value, side: &str| row.get(side)?.as_str().map(str::to_owned);
    let mut out = BTreeMap::new();
    for (id, row) in rows {
        if !row.is_object() {
            continue;
        }
        // Recover each platform independently. Keep Disabled verbatim: it
        // intentionally suppresses the default and does not delete extras.
        let extra = row
            .get("extra")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|e| e.is_object())
            .map(|e| KeyBindingExtra {
                mac: chord(e, "mac"),
                pc: chord(e, "pc"),
            })
            .filter(|e| e.mac.is_some() || e.pc.is_some())
            .collect::<Vec<_>>();
        let mac = chord(row, "mac");
        let pc = chord(row, "pc");
        if mac.is_some() || pc.is_some() || !extra.is_empty() {
            out.insert(id.clone(), KeyBinding { mac, pc, extra });
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
