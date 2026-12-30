//! The cloud format stores winning field values once, alongside the regular vault snapshot.
use super::{
    materialize::materialize_convergent_sync_state,
    register::select_register_winner,
    serialization::{canonicalize_convergent_sync_state, decode_setting_path},
    types::*,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, ConvergentSyncInvariantError>;
fn invalid(message: &str) -> ConvergentSyncInvariantError {
    ConvergentSyncInvariantError(message.into())
}

pub const ENTITIES: [&str; 10] = [
    "hosts",
    "keys",
    "identities",
    "proxyProfiles",
    "snippets",
    "notes",
    "portForwardingRules",
    "browserBookmarks",
    "groupConfigs",
    "monitorPanels",
];
pub const STRINGS: [&str; 3] = ["customGroups", "snippetPackages", "noteGroups"];
const ENCODING: &str = "materialized-winner-v1";

fn fingerprint(payload: &Value) -> Value {
    let mut result = Map::new();
    for key in ENTITIES.into_iter().chain(STRINGS) {
        result.insert(
            key.into(),
            payload
                .get(key)
                .filter(|v| v.is_array())
                .cloned()
                .unwrap_or_else(|| json!([])),
        );
    }
    result.insert(
        "settings".into(),
        payload
            .get("settings")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| json!({})),
    );
    result.into()
}

pub fn materialized_payload(
    state: &ConvergentSyncStateV2,
    previous: &Value,
    synced_at: i64,
) -> Result<Value> {
    if state
        .collections
        .keys()
        .any(|k| !ENTITIES.contains(&k.as_str()))
        || state
            .string_collections
            .keys()
            .any(|k| !STRINGS.contains(&k.as_str()))
    {
        return Err(invalid("Unsupported convergent collection"));
    }
    let visible = materialize_convergent_sync_state(state)?;
    let mut payload = Map::new();
    for key in ENTITIES {
        let mut values = visible.collections.get(key).cloned().unwrap_or_default();
        if key == "groupConfigs" {
            for value in &mut values {
                value.remove("id");
            }
        }
        payload.insert(
            key.into(),
            Value::Array(values.into_iter().map(Value::Object).collect()),
        );
    }
    for key in STRINGS {
        payload.insert(
            key.into(),
            json!(
                visible
                    .string_collections
                    .get(key)
                    .cloned()
                    .unwrap_or_default()
            ),
        );
    }
    if !visible.settings.is_empty() {
        payload.insert("settings".into(), visible.settings.into());
    }
    for key in ["syncMeta", "aiSessions"] {
        if let Some(v) = previous.get(key) {
            payload.insert(key.into(), v.clone());
        }
    }
    if let Some(entries) = previous
        .pointer("/pluginSidecars/entries")
        .filter(|v| v.is_array())
    {
        payload.insert(
            "pluginSidecars".into(),
            json!({"version":1,"entries":entries}),
        );
    }
    payload.insert("syncedAt".into(), synced_at.into());
    Ok(payload.into())
}

fn map_registers(
    state: &mut Map<String, Value>,
    payload: &Value,
    mut translate: impl FnMut(&mut Value, Option<&Value>) -> Result<()>,
) -> Result<()> {
    for (name, collection) in state
        .get_mut("collections")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten()
    {
        if !ENTITIES.contains(&name.as_str()) {
            return Err(invalid("Unsupported entity collection"));
        }
        let id_key = if name == "groupConfigs" { "path" } else { "id" };
        let mut rows = BTreeMap::new();
        for row in payload
            .get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = row
                .get(id_key)
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| invalid("Missing entity identifier"))?;
            rows.entry(id).or_insert(row);
        }
        let entities = collection
            .get_mut("entities")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid("Invalid entity collection"))?;
        for (id, entity) in entities {
            translate(
                entity
                    .get_mut("presence")
                    .ok_or_else(|| invalid("Missing presence"))?,
                None,
            )?;
            if let Some(position) = entity.get_mut("position") {
                translate(position, None)?;
            }
            let fields = entity
                .get_mut("fields")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| invalid("Missing entity fields"))?;
            for (field, register) in fields {
                translate(register, rows.get(id.as_str()).and_then(|v| v.get(field)))?;
            }
        }
    }
    for (path, register) in state
        .get_mut("settings")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten()
    {
        let mut field = payload.get("settings");
        for segment in decode_setting_path(path)? {
            field = field.and_then(|v| v.as_object()?.get(&segment));
        }
        translate(register, field)?;
    }
    for (name, collection) in state
        .get_mut("stringCollections")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flatten()
    {
        if !STRINGS.contains(&name.as_str()) {
            return Err(invalid("Unsupported string collection"));
        }
        let entries = collection
            .get_mut("entries")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| invalid("Invalid string collection"))?;
        for entry in entries.values_mut() {
            translate(
                entry
                    .get_mut("presence")
                    .ok_or_else(|| invalid("Missing presence"))?,
                None,
            )?;
            if let Some(position) = entry.get_mut("position") {
                translate(position, None)?;
            }
        }
    }
    Ok(())
}

fn verify_projection(state: &ConvergentSyncStateV2, payload: &Value) -> Result<()> {
    let expected = materialized_payload(state, &Value::Null, 0)?;
    if fingerprint(&expected) != fingerprint(payload) {
        return Err(invalid(
            "Convergent envelope differs from the vault contents",
        ));
    }
    Ok(())
}

pub fn hydrate(payload: &Value) -> Result<ConvergentSyncStateV2> {
    let envelope = &payload["convergentSync"];
    if envelope["schemaVersion"] != 2 || envelope["encoding"] != ENCODING {
        return Err(invalid("Unsupported convergent envelope"));
    }
    let mut state = envelope["state"]
        .as_object()
        .cloned()
        .ok_or_else(|| invalid("Invalid convergent envelope state"))?;
    for key in ["vector", "dotOrigins", "hlc"] {
        if !state.get(key).is_some_and(Value::is_object) {
            return Err(invalid("Missing convergent history"));
        }
    }
    state.insert("schemaVersion".into(), 2.into());
    map_registers(&mut state, payload, |register, materialized| {
        let entries = register
            .get_mut("candidates")
            .and_then(Value::as_array_mut)
            .filter(|r| !r.is_empty())
            .ok_or_else(|| invalid("Missing candidates"))?;
        for entry in entries {
            let candidate = entry
                .as_object_mut()
                .ok_or_else(|| invalid("Invalid candidate"))?;
            if candidate.get("tombstone").is_some_and(|v| !v.is_boolean()) {
                return Err(invalid("Invalid tombstone marker"));
            }
            if candidate
                .get("materialized")
                .is_some_and(|v| v.as_bool() != Some(true))
            {
                return Err(invalid("Invalid materialized marker"));
            }
            if candidate.get("tombstone") == Some(&Value::Bool(true)) {
                if candidate.contains_key("materialized") || candidate.contains_key("value") {
                    return Err(invalid("Tombstone contains a value"));
                }
            } else if candidate.remove("materialized").is_some() {
                if candidate.contains_key("value") {
                    return Err(invalid("Duplicate value marker"));
                }
                candidate.insert(
                    "value".into(),
                    materialized
                        .cloned()
                        .ok_or_else(|| invalid("Missing materialized value"))?,
                );
            } else if !candidate.contains_key("value") {
                return Err(invalid("Missing candidate value"));
            }
        }
        Ok(())
    })?;
    let state = serde_json::from_value(Value::Object(state))
        .map_err(|_| invalid("Invalid causal history"))?;
    let canonical = canonicalize_convergent_sync_state(&state)?;
    verify_projection(&canonical, payload)?;
    Ok(canonical)
}

pub fn encode(state: &ConvergentSyncStateV2, payload: &Value) -> Result<Value> {
    let canonical = canonicalize_convergent_sync_state(state)?;
    verify_projection(&canonical, payload)?;
    let Value::Object(mut output) =
        serde_json::to_value(canonical).map_err(|_| invalid("Invalid state"))?
    else {
        unreachable!()
    };
    output.remove("schemaVersion");
    map_registers(&mut output, payload, |register, field| {
        let Some(field) = field else { return Ok(()) };
        let parsed: MultiValueRegister =
            serde_json::from_value(register.clone()).map_err(|_| invalid("Invalid register"))?;
        let Some(winner) = select_register_winner(Some(&parsed)) else {
            return Ok(());
        };
        if !winner.is_tombstone() && winner.value.as_ref() == Some(field) {
            let index = parsed
                .candidates
                .iter()
                .position(|c| c.dot == winner.dot)
                .expect("winner belongs to register");
            let compact = register["candidates"][index]
                .as_object_mut()
                .expect("serialized candidate");
            compact.remove("value");
            compact.insert("materialized".into(), true.into());
        }
        Ok(())
    })?;
    Ok(json!({"schemaVersion":2,"encoding":ENCODING,"state":output}))
}

pub fn validate_wire(
    schema: Option<u32>,
    payload: &Value,
) -> Result<Option<ConvergentSyncStateV2>> {
    match schema {
        None if payload.get("convergentSync").is_none() => Ok(None),
        None => Err(invalid("Convergent envelope is missing schema metadata")),
        Some(2) => hydrate(payload).map(Some),
        Some(_) => Err(invalid("Unsupported cloud sync schema version")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn electron_envelope_roundtrips_and_rejects_inconsistent_winners_and_unknown_versions() {
        let reference: Value =
            serde_json::from_str(include_str!("fixtures/two-devices.json")).unwrap();
        let payload = &reference["payload"];
        let state = validate_wire(Some(2), payload).unwrap().unwrap();
        assert_eq!(serde_json::to_value(&state).unwrap(), reference["merged"]);
        let mut output = materialized_payload(&state, payload, 200).unwrap();
        output["convergentSync"] = encode(&state, &output).unwrap();
        assert_eq!(&output, payload);
        assert!(validate_wire(None, payload).is_err());
        assert!(validate_wire(Some(3), payload).is_err());
        let mut altered = payload.clone();
        altered["hosts"][0]["id"] = "unknown".into();
        assert!(validate_wire(Some(2), &altered).is_err());
        let mut altered = payload.clone();
        altered["convergentSync"]["state"]["collections"]["hosts"]["entities"]["shared"]["fields"]
            ["label"]["candidates"][0]["materialized"] = false.into();
        assert!(validate_wire(Some(2), &altered).is_err());
        assert!(validate_wire(None, &json!({"hosts":[]})).unwrap().is_none());
    }
}
