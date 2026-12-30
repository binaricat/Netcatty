//! Convert only the changes a legacy peer actually supplied into native multi-device edits.
use super::{
    clock::compare_strings,
    envelope::{ENTITIES, STRINGS},
    mutations::apply_mutations,
    serialization::{decode_setting_path, encode_setting_path},
    state::create_convergent_sync_state,
    types::*,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, ConvergentSyncInvariantError>;

fn cloud_fields(input: &Value) -> Value {
    let mut data = input.clone();
    if let Some(hosts) = data.get_mut("hosts").and_then(Value::as_array_mut) {
        for h in hosts {
            if let Some(h) = h.as_object_mut() {
                h.remove("lastConnectedAt");
            }
        }
    }
    data
}

fn ordered(mut keys: Vec<String>) -> Vec<String> {
    keys.sort_by(|a, b| compare_strings(a, b));
    keys.dedup();
    keys
}
fn rows<'a>(p: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    p.get(key).and_then(Value::as_array).into_iter().flatten()
}
fn entity_id<'a>(key: &str, row: &'a Value) -> Option<&'a str> {
    row.get(if key == "groupConfigs" { "path" } else { "id" })?
        .as_str()
        .filter(|s| !s.is_empty())
}
fn entity_upsert(
    key: &str,
    id: &str,
    record: &Value,
    position: usize,
) -> Result<ConvergentMutation> {
    let mut value = record
        .as_object()
        .ok_or_else(|| ConvergentSyncInvariantError("Expected an entity object".into()))?
        .clone();
    value.insert("id".into(), id.into());
    Ok(ConvergentMutation::EntityUpsert {
        collection: key.into(),
        entity_id: id.into(),
        value,
        position: Some(CollectionPosition::Number(position as f64)),
    })
}

fn flatten(value: &Value, path: &mut Vec<String>, leaves: &mut Vec<(Vec<String>, Value)>) {
    if let Some(children) = value.as_object().filter(|v| !v.is_empty()) {
        for key in ordered(children.keys().cloned().collect()) {
            path.push(key.clone());
            flatten(&children[&key], path, leaves);
            path.pop();
        }
    } else if !path.is_empty() {
        leaves.push((path.clone(), value.clone()));
    }
}
fn settings(payload: &Value) -> Vec<(Vec<String>, Value)> {
    let mut out = Vec::new();
    if let Some(value) = payload.get("settings") {
        flatten(value, &mut Vec::new(), &mut out);
    }
    out
}

pub fn create_from_payload(input: &Value, device: &str, now: i64) -> Result<ConvergentSyncStateV2> {
    let payload = cloud_fields(input);
    let mut ops = Vec::new();
    for key in ENTITIES {
        for (position, row) in rows(&payload, key).enumerate() {
            let id = entity_id(key, row).ok_or_else(|| {
                ConvergentSyncInvariantError("Entity lacks a stable identifier".into())
            })?;
            ops.push(entity_upsert(key, id, row, position)?);
        }
    }
    for key in STRINGS {
        for (position, v) in rows(&payload, key).filter_map(Value::as_str).enumerate() {
            ops.push(ConvergentMutation::StringEntryAdd {
                collection: key.into(),
                value: v.into(),
                position: Some(CollectionPosition::Number(position as f64)),
            });
        }
    }
    ops.extend(
        settings(&payload)
            .into_iter()
            .map(|(path, value)| ConvergentMutation::SettingSet { path, value }),
    );
    apply_mutations(&create_convergent_sync_state(), device, &ops, now)
}

fn entity_index<'a>(payload: &'a Value, key: &str) -> BTreeMap<String, (usize, &'a Value)> {
    let mut index = BTreeMap::new();
    for row in rows(payload, key) {
        if let Some(id) = entity_id(key, row) {
            let len = index.len();
            index.entry(id.into()).or_insert((len, row)).1 = row;
        }
    }
    index
}
fn string_index(payload: &Value, key: &str) -> BTreeMap<String, usize> {
    let mut index = BTreeMap::new();
    for s in rows(payload, key).filter_map(Value::as_str) {
        let n = index.len();
        index.entry(s.into()).or_insert(n);
    }
    index
}
fn setting_index(payload: &Value) -> Result<BTreeMap<String, Value>> {
    settings(payload)
        .into_iter()
        .map(|(p, v)| Ok((encode_setting_path(&p)?, v)))
        .collect()
}
pub fn diff_legacy(baseline: &Value, legacy: &Value) -> Result<Vec<ConvergentMutation>> {
    let base = cloud_fields(baseline);
    let current = cloud_fields(legacy);
    let mut edits = Vec::new();
    for key in ENTITIES {
        if current.get(key).is_none() {
            continue;
        }
        let before = entity_index(&base, key);
        let after = entity_index(&current, key);
        for id in ordered(before.keys().chain(after.keys()).cloned().collect()) {
            match (before.get(&id), after.get(&id)) {
                (Some(_), None) => edits.push(ConvergentMutation::EntityDelete {
                    collection: key.into(),
                    entity_id: id,
                }),
                (old, Some(new)) if old != Some(new) => {
                    edits.push(entity_upsert(key, &id, new.1, new.0)?)
                }
                _ => {}
            }
        }
    }
    for key in STRINGS {
        if current.get(key).is_none() {
            continue;
        }
        let before = string_index(&base, key);
        let after = string_index(&current, key);
        for value in ordered(
            before
                .keys()
                .filter(|k| !after.contains_key(*k))
                .cloned()
                .collect(),
        ) {
            edits.push(ConvergentMutation::StringEntryDelete {
                collection: key.into(),
                value,
            });
        }
        for value in ordered(
            after
                .keys()
                .filter(|k| before.get(*k) != after.get(*k))
                .cloned()
                .collect(),
        ) {
            edits.push(ConvergentMutation::StringEntryAdd {
                position: Some(CollectionPosition::Number(after[&value] as f64)),
                collection: key.into(),
                value,
            });
        }
    }
    if current.get("settings").is_some() {
        let before = setting_index(&base)?;
        let after = setting_index(&current)?;
        for k in ordered(before.keys().chain(after.keys()).cloned().collect()) {
            let old = before.get(&k);
            let next = after.get(&k);
            if old != next {
                let path = decode_setting_path(&k)?;
                edits.push(match next {
                    Some(v) => ConvergentMutation::SettingSet {
                        path,
                        value: v.clone(),
                    },
                    None => ConvergentMutation::SettingDelete { path },
                });
            }
        }
    }
    Ok(edits)
}

pub fn inherit_omitted(baseline: &Value, legacy: &Value) -> Value {
    let mut result = legacy.as_object().cloned().unwrap_or_else(Map::new);
    for key in ENTITIES
        .into_iter()
        .chain(STRINGS)
        .chain(["settings", "aiSessions"])
    {
        if !result.contains_key(key) {
            if let Some(value) = baseline.get(key) {
                result.insert(key.into(), value.clone());
            }
        }
    }
    result.into()
}

pub fn same_cloud_content(a: &Value, b: &Value) -> bool {
    fn projection(raw: &Value) -> Value {
        let p = cloud_fields(raw);
        let mut result = Map::new();
        for key in ENTITIES.into_iter().chain(STRINGS).chain(["aiSessions"]) {
            result.insert(
                key.into(),
                p.get(key)
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            );
        }
        result.insert(
            "settings".into(),
            p.get("settings")
                .filter(|v| !v.is_null())
                .cloned()
                .unwrap_or_else(|| json!({})),
        );
        result.insert(
            "pluginSidecars".into(),
            p.get("pluginSidecars")
                .filter(|v| !v.is_null())
                .cloned()
                .unwrap_or_else(|| json!({"version":1,"entries":[]})),
        );
        result.into()
    }
    projection(a) == projection(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_legacy_edits_match_electron_with_omissions_reorders_and_deletions() {
        let fixture: Value = serde_json::from_str(include_str!("fixtures/legacy.json")).unwrap();
        let (before, after) = (&fixture["before"], &fixture["after"]);
        let initial = create_from_payload(before, "start", 5).unwrap();
        assert_eq!(serde_json::to_value(&initial).unwrap(), fixture["start"]);
        let changes = diff_legacy(before, after).unwrap();
        let expected: Vec<ConvergentMutation> =
            serde_json::from_value(fixture["edits"].clone()).unwrap();
        assert_eq!(changes, expected);
        let actual = apply_mutations(&initial, "change", &changes, 10).unwrap();
        assert_eq!(serde_json::to_value(&actual).unwrap(), fixture["result"]);
        assert_eq!(inherit_omitted(before, after), fixture["inherit"]);
        let mut telemetry = before.clone();
        telemetry["hosts"][0]["lastConnectedAt"] = 1234.into();
        telemetry.as_object_mut().unwrap().remove("pluginSidecars");
        assert!(same_cloud_content(before, &telemetry));
    }
}
