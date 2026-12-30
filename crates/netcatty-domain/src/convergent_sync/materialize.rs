use super::clock::compare_strings;
use super::register::{
    compare_candidates_by_dot, compare_register_candidates, register_has_conflict,
    select_register_winner,
};
use super::serialization::{
    assert_valid_convergent_sync_state, decode_setting_path, encode_setting_path,
};
use super::types::*;
use serde_json::{Map, Value};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

fn winner(register: Option<&MultiValueRegister>) -> Option<&RegisterCandidate> {
    select_register_winner(register).filter(|c| !c.is_tombstone())
}

fn compare_positions(a: Option<&Value>, b: Option<&Value>) -> Ordering {
    fn rank(v: Option<&Value>) -> u8 {
        match v {
            Some(Value::Number(_)) => 0,
            Some(Value::String(_)) => 1,
            _ => 2,
        }
    }
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (Some(Value::Number(x)), Some(Value::Number(y))) => x
            .as_f64()
            .partial_cmp(&y.as_f64())
            .unwrap_or(Ordering::Equal),
        (Some(Value::String(x)), Some(Value::String(y))) => compare_strings(x, y),
        _ => Ordering::Equal,
    })
}

fn candidates(
    register: &MultiValueRegister,
    selected: Option<&Dot>,
    path: Option<&[String]>,
) -> Vec<ConvergentConflictCandidate> {
    let mut order: Vec<_> = register.candidates.iter().collect();
    order.sort_by(|a, b| compare_candidates_by_dot(a, b));
    order
        .into_iter()
        .map(|c| ConvergentConflictCandidate {
            dot: c.dot.clone(),
            hlc: c.hlc,
            tombstone: c.is_tombstone(),
            value: c.value.clone(),
            setting_path: path.map(<[String]>::to_vec),
            selected: selected == Some(&c.dot),
        })
        .collect()
}

fn record(
    conflicts: &mut Vec<ConvergentFieldConflict>,
    address: ConvergentConflictAddress,
    register: Option<&MultiValueRegister>,
) {
    let Some(r) = register.filter(|r| register_has_conflict(r)) else {
        return;
    };
    if let Some(c) = select_register_winner(Some(r)) {
        conflicts.push(ConvergentFieldConflict {
            address,
            candidates: candidates(r, Some(&c.dot), None),
        });
    }
}

fn address_order(address: &ConvergentConflictAddress) -> String {
    use ConvergentConflictAddress::*;
    let path = |p: &[String]| encode_setting_path(p).expect("validated setting path");
    match address {
        EntityPresence {
            collection,
            entity_id,
        } => format!("0:{collection}:{entity_id}:0"),
        EntityPosition {
            collection,
            entity_id,
        } => format!("0:{collection}:{entity_id}:1"),
        EntityField {
            collection,
            entity_id,
            field,
        } => format!("0:{collection}:{entity_id}:2:{field}"),
        Setting { path: p } => format!("1:0:{}", path(p)),
        SettingStructure { paths } => format!(
            "1:1:{}",
            paths.iter().map(|p| path(p)).collect::<Vec<_>>().join("|")
        ),
        StringEntryPresence { collection, value } => format!("2:{collection}:{value}:0"),
        StringEntryPosition { collection, value } => format!("2:{collection}:{value}:1"),
    }
}

struct Setting<'a> {
    encoded: &'a str,
    path: Vec<String>,
    register: &'a MultiValueRegister,
    active: &'a RegisterCandidate,
}

fn settings(
    state: &ConvergentSyncStateV2,
    out: &mut MaterializedConvergentSyncState,
) -> Result<(), ConvergentSyncInvariantError> {
    let mut entries = Vec::new();
    for (encoded, register) in &state.settings {
        let path = decode_setting_path(encoded)?;
        record(
            &mut out.conflicts,
            ConvergentConflictAddress::Setting { path: path.clone() },
            Some(register),
        );
        if let Some(active) = winner(Some(register)) {
            entries.push(Setting {
                encoded,
                path,
                register,
                active,
            });
        }
    }
    entries.sort_by(|a, b| {
        compare_register_candidates(b.active, a.active)
            .then_with(|| compare_strings(a.encoded, b.encoded))
    });
    let mut selected = BTreeSet::new();
    let mut prefixes = BTreeSet::new();
    let mut groups: BTreeMap<&str, Vec<&Setting>> = BTreeMap::new();
    let paths: BTreeSet<_> = entries.iter().map(|e| e.encoded).collect();
    for entry in &entries {
        let parents = (1..entry.path.len())
            .map(|n| encode_setting_path(&entry.path[..n]))
            .collect::<Result<Vec<_>, _>>()?;
        let ancestor = parents
            .iter()
            .find_map(|path| paths.get(path.as_str()).copied())
            .unwrap_or(entry.encoded);
        groups.entry(ancestor).or_default().push(entry);
        if prefixes.contains(entry.encoded)
            || parents.iter().any(|path| selected.contains(path.as_str()))
        {
            continue;
        }
        selected.insert(entry.encoded);
        prefixes.extend(parents);
        let mut target = &mut out.settings;
        for segment in &entry.path[..entry.path.len() - 1] {
            target = target
                .entry(segment.clone())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| ConvergentSyncInvariantError("Overlapping setting paths".into()))?;
        }
        if let Some(value) = &entry.active.value {
            target.insert(entry.path.last().unwrap().clone(), value.clone());
        }
    }
    for mut group in groups.into_values().filter(|g| g.len() > 1) {
        group.sort_by(|a, b| compare_strings(a.encoded, b.encoded));
        let address = ConvergentConflictAddress::SettingStructure {
            paths: group.iter().map(|e| e.path.clone()).collect(),
        };
        let variants = group
            .iter()
            .flat_map(|e| {
                candidates(
                    e.register,
                    selected.contains(e.encoded).then_some(&e.active.dot),
                    Some(&e.path),
                )
            })
            .collect();
        out.conflicts.push(ConvergentFieldConflict {
            address,
            candidates: variants,
        });
    }
    Ok(())
}

pub fn materialize_convergent_sync_state(
    state: &ConvergentSyncStateV2,
) -> Result<MaterializedConvergentSyncState, ConvergentSyncInvariantError> {
    use ConvergentConflictAddress::*;
    assert_valid_convergent_sync_state(state)?;
    let mut out = MaterializedConvergentSyncState::default();
    for (name, collection) in &state.collections {
        let mut entities = Vec::new();
        for (id, e) in &collection.entities {
            record(
                &mut out.conflicts,
                EntityPresence {
                    collection: name.clone(),
                    entity_id: id.clone(),
                },
                Some(&e.presence),
            );
            if winner(Some(&e.presence)).is_none() {
                continue;
            }
            record(
                &mut out.conflicts,
                EntityPosition {
                    collection: name.clone(),
                    entity_id: id.clone(),
                },
                e.position.as_ref(),
            );
            let mut object = Map::from_iter([("id".into(), Value::String(id.clone()))]);
            for (field, register) in &e.fields {
                record(
                    &mut out.conflicts,
                    EntityField {
                        collection: name.clone(),
                        entity_id: id.clone(),
                        field: field.clone(),
                    },
                    Some(register),
                );
                if let Some(value) = winner(Some(register)).and_then(|c| c.value.as_ref()) {
                    object.insert(field.clone(), value.clone());
                }
            }
            entities.push((
                winner(e.position.as_ref()).and_then(|c| c.value.as_ref()),
                id,
                object,
            ));
        }
        entities
            .sort_by(|a, b| compare_positions(a.0, b.0).then_with(|| compare_strings(a.1, b.1)));
        out.collections.insert(
            name.clone(),
            entities.into_iter().map(|(_, _, item)| item).collect(),
        );
    }
    settings(state, &mut out)?;
    for (name, collection) in &state.string_collections {
        let mut values = Vec::new();
        for (value, e) in &collection.entries {
            record(
                &mut out.conflicts,
                StringEntryPresence {
                    collection: name.clone(),
                    value: value.clone(),
                },
                Some(&e.presence),
            );
            if winner(Some(&e.presence)).is_none() {
                continue;
            }
            record(
                &mut out.conflicts,
                StringEntryPosition {
                    collection: name.clone(),
                    value: value.clone(),
                },
                e.position.as_ref(),
            );
            values.push((
                winner(e.position.as_ref()).and_then(|c| c.value.as_ref()),
                value,
            ));
        }
        values.sort_by(|a, b| compare_positions(a.0, b.0).then_with(|| compare_strings(a.1, b.1)));
        out.string_collections.insert(
            name.clone(),
            values.into_iter().map(|(_, v)| v.clone()).collect(),
        );
    }
    out.conflicts
        .sort_by_cached_key(|c| address_order(&c.address).encode_utf16().collect::<Vec<_>>());
    Ok(out)
}
