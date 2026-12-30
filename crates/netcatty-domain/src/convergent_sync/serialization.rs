//! RFC 6901 setting path encoding, strict CRDT invariant validation, canonicalization,
//! and fail-closed serialization/hydration.
//!
//! Direct port of `../netcatty/domain/convergentSync/serialization.ts`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::sync::canonicalize_json;

use super::clock::{compare_dots, compare_hybrid_logical_clocks, dot_key};
use super::register::{compare_candidates_by_dot, register_id};
use super::types::{
    ConvergentCollectionState, ConvergentEntityState, ConvergentStringCollectionState,
    ConvergentStringEntryState, ConvergentSyncInvariantError, ConvergentSyncStateV2, Dot,
    DotOriginIndex, MultiValueRegister, RegisterAddress, RegisterCandidate, VersionVector,
    MAX_SAFE_INTEGER,
};

/// RFC 6901 JSON Pointer encoding for setting paths (`~` -> `~0`, `/` -> `~1`).
pub fn encode_setting_path(path: &[String]) -> Result<String, ConvergentSyncInvariantError> {
    if path.is_empty() || path.iter().any(|s| s.is_empty()) {
        return Err(ConvergentSyncInvariantError(
            "Setting paths require non-empty segments".into(),
        ));
    }
    let encoded: Vec<String> = path
        .iter()
        .map(|s| s.replace('~', "~0").replace('/', "~1"))
        .collect();
    Ok(format!("/{}", encoded.join("/")))
}

/// RFC 6901 JSON Pointer decoding with canonical round-trip validation.
pub fn decode_setting_path(encoded: &str) -> Result<Vec<String>, ConvergentSyncInvariantError> {
    if !encoded.starts_with('/') || encoded.len() == 1 {
        return Err(ConvergentSyncInvariantError(format!(
            "Invalid encoded setting path: {encoded}"
        )));
    }
    let path: Vec<String> = encoded[1..]
        .split('/')
        .map(|seg| seg.replace("~1", "/").replace("~0", "~"))
        .collect();
    if encode_setting_path(&path)? != encoded {
        return Err(ConvergentSyncInvariantError(format!(
            "Non-canonical setting path: {encoded}"
        )));
    }
    Ok(path)
}

fn assert_non_empty_key(value: &str, label: &str) -> Result<(), ConvergentSyncInvariantError> {
    if value.is_empty() {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} must not be empty"
        )));
    }
    Ok(())
}

fn assert_version_vector(
    vector: &VersionVector,
    label: &str,
) -> Result<(), ConvergentSyncInvariantError> {
    for (device_id, &counter) in vector {
        assert_non_empty_key(device_id, &format!("{label} device ID"))?;
        if counter == 0 || counter > MAX_SAFE_INTEGER {
            return Err(ConvergentSyncInvariantError(format!(
                "{label}.{device_id} must be a positive integer"
            )));
        }
    }
    Ok(())
}

fn assert_dot_origins(
    origins: &DotOriginIndex,
    vector: &VersionVector,
) -> Result<(), ConvergentSyncInvariantError> {
    for (device_id, dev_origins) in origins {
        assert_non_empty_key(device_id, "dotOrigins device ID")?;
        let Some(&vec_counter) = vector.get(device_id) else {
            return Err(ConvergentSyncInvariantError(format!(
                "dotOrigins.{device_id} must cover every counter in the state vector"
            )));
        };
        if dev_origins.len() as u64 != vec_counter {
            return Err(ConvergentSyncInvariantError(format!(
                "dotOrigins.{device_id} must cover every counter in the state vector"
            )));
        }
        for counter in 1..=vec_counter {
            let key = counter.to_string();
            match dev_origins.get(&key) {
                Some(origin) if !origin.is_empty() => {}
                _ => {
                    return Err(ConvergentSyncInvariantError(format!(
                        "dotOrigins.{device_id}.{counter} must contain a register identity"
                    )));
                }
            }
        }
    }
    for device_id in vector.keys() {
        if !origins.contains_key(device_id) {
            return Err(ConvergentSyncInvariantError(format!(
                "dotOrigins.{device_id} must cover every counter in the state vector"
            )));
        }
    }
    Ok(())
}

fn assert_covered_dot(
    dot: &Dot,
    state: &ConvergentSyncStateV2,
    label: &str,
) -> Result<(), ConvergentSyncInvariantError> {
    if dot.device_id.is_empty() {
        return Err(ConvergentSyncInvariantError(format!(
            "{label}.deviceId must not be empty"
        )));
    }
    if dot.counter == 0 || dot.counter > MAX_SAFE_INTEGER {
        return Err(ConvergentSyncInvariantError(format!(
            "{label}.counter must be a positive integer"
        )));
    }
    if state.vector.get(&dot.device_id).copied().unwrap_or(0) < dot.counter {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} is not covered by the state vector"
        )));
    }
    Ok(())
}

fn assert_dot_origin(
    state: &ConvergentSyncStateV2,
    dot: &Dot,
    expected_register_id: &str,
    label: &str,
) -> Result<(), ConvergentSyncInvariantError> {
    let origin = state
        .dot_origins
        .get(&dot.device_id)
        .and_then(|m| m.get(&dot.counter.to_string()));
    if origin.map(String::as_str) != Some(expected_register_id) {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} is assigned to a different register origin"
        )));
    }
    Ok(())
}

struct DotLocation {
    candidate_label: String,
    register_identity: String,
}

struct ContextReference {
    key: String,
    label: String,
    register_identity: String,
}

fn record_witness(witnessed: &mut BTreeMap<String, BTreeSet<u64>>, dot: &Dot) {
    witnessed
        .entry(dot.device_id.clone())
        .or_default()
        .insert(dot.counter);
}

#[allow(clippy::too_many_arguments)]
fn assert_candidate(
    cand: &RegisterCandidate,
    state: &ConvergentSyncStateV2,
    label: &str,
    register_identity: &str,
    global_dots: &mut BTreeMap<String, DotLocation>,
    witnessed_dots: &mut BTreeMap<String, BTreeSet<u64>>,
    context_refs: &mut Vec<ContextReference>,
) -> Result<(), ConvergentSyncInvariantError> {
    assert_covered_dot(&cand.dot, state, &format!("{label}.dot"))?;
    assert_dot_origin(state, &cand.dot, register_identity, &format!("{label}.dot"))?;

    let mut ctx_keys = BTreeSet::new();
    let self_key = dot_key(&cand.dot);
    for (idx, ctx_dot) in cand.context.iter().enumerate() {
        let ctx_label = format!("{label}.context[{idx}]");
        assert_covered_dot(ctx_dot, state, &ctx_label)?;
        assert_dot_origin(state, ctx_dot, register_identity, &ctx_label)?;
        let ck = dot_key(ctx_dot);
        if !ctx_keys.insert(ck.clone()) {
            return Err(ConvergentSyncInvariantError(format!(
                "{label}.context contains duplicate dot {ck}"
            )));
        }
        if ck == self_key {
            return Err(ConvergentSyncInvariantError(format!(
                "{label}.context must not contain its own dot"
            )));
        }
        if ctx_dot.device_id == cand.dot.device_id && ctx_dot.counter >= cand.dot.counter {
            return Err(ConvergentSyncInvariantError(format!(
                "{ctx_label} must precede its own device dot"
            )));
        }
        context_refs.push(ContextReference {
            key: ck,
            label: ctx_label,
            register_identity: register_identity.to_string(),
        });
        record_witness(witnessed_dots, ctx_dot);
    }

    if cand.hlc.wall_time > MAX_SAFE_INTEGER || cand.hlc.logical > MAX_SAFE_INTEGER {
        return Err(ConvergentSyncInvariantError(format!(
            "{label}.hlc is out of range"
        )));
    }
    if compare_hybrid_logical_clocks(&cand.hlc, &state.hlc) == std::cmp::Ordering::Greater {
        return Err(ConvergentSyncInvariantError(format!(
            "{label}.hlc exceeds the state clock"
        )));
    }

    let tombstone = cand.is_tombstone();
    if tombstone && cand.value.is_some() {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} tombstones must not contain a value"
        )));
    }
    if !tombstone && cand.value.is_none() {
        return Err(ConvergentSyncInvariantError(format!(
            "{label}.value must be valid JSON"
        )));
    }

    if let Some(prev) = global_dots.get(&self_key) {
        return Err(ConvergentSyncInvariantError(format!(
            "Dot {self_key} is reused by {} and {label}",
            prev.candidate_label
        )));
    }
    global_dots.insert(
        self_key,
        DotLocation {
            candidate_label: label.to_string(),
            register_identity: register_identity.to_string(),
        },
    );
    record_witness(witnessed_dots, &cand.dot);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assert_register(
    reg: &MultiValueRegister,
    state: &ConvergentSyncStateV2,
    label: &str,
    register_identity: &str,
    global_dots: &mut BTreeMap<String, DotLocation>,
    witnessed_dots: &mut BTreeMap<String, BTreeSet<u64>>,
    context_refs: &mut Vec<ContextReference>,
    value_validator: Option<fn(&RegisterCandidate, &str) -> Result<(), ConvergentSyncInvariantError>>,
) -> Result<(), ConvergentSyncInvariantError> {
    if reg.candidates.is_empty() {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} must contain at least one candidate"
        )));
    }
    for (idx, cand) in reg.candidates.iter().enumerate() {
        let cand_label = format!("{label}.candidates[{idx}]");
        assert_candidate(
            cand,
            state,
            &cand_label,
            register_identity,
            global_dots,
            witnessed_dots,
            context_refs,
        )?;
        if let Some(validator) = value_validator {
            validator(cand, &cand_label)?;
        }
    }
    Ok(())
}

fn assert_presence_candidate(
    cand: &RegisterCandidate,
    label: &str,
) -> Result<(), ConvergentSyncInvariantError> {
    if !cand.is_tombstone() && cand.value != Some(Value::Bool(true)) {
        return Err(ConvergentSyncInvariantError(format!(
            "{label} presence values must be true"
        )));
    }
    Ok(())
}

fn assert_position_candidate(
    cand: &RegisterCandidate,
    label: &str,
) -> Result<(), ConvergentSyncInvariantError> {
    if !cand.is_tombstone() {
        match &cand.value {
            Some(Value::String(_) | Value::Number(_)) => {}
            _ => {
                return Err(ConvergentSyncInvariantError(format!(
                    "{label} position must be a string or number"
                )));
            }
        }
    }
    Ok(())
}

/// Validate all CRDT v2 invariants (`domain/convergentSync/serialization.ts:assertValidConvergentSyncState`).
pub fn assert_valid_convergent_sync_state(
    state: &ConvergentSyncStateV2,
) -> Result<(), ConvergentSyncInvariantError> {
    if state.schema_version != 2 {
        return Err(ConvergentSyncInvariantError(
            "Expected convergent sync schema version 2".into(),
        ));
    }
    assert_version_vector(&state.vector, "vector")?;
    assert_dot_origins(&state.dot_origins, &state.vector)?;
    if state.hlc.wall_time > MAX_SAFE_INTEGER || state.hlc.logical > MAX_SAFE_INTEGER {
        return Err(ConvergentSyncInvariantError("hlc is out of range".into()));
    }

    let mut global_dots: BTreeMap<String, DotLocation> = BTreeMap::new();
    let mut witnessed_dots: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    let mut context_refs: Vec<ContextReference> = Vec::new();

    for (collection_name, collection) in &state.collections {
        assert_non_empty_key(collection_name, "Collection name")?;
        for (entity_id, entity) in &collection.entities {
            assert_non_empty_key(entity_id, &format!("Entity ID in {collection_name}"))?;
            let entity_label = format!("collections.{collection_name}.{entity_id}");
            assert_register(
                &entity.presence,
                state,
                &format!("{entity_label}.presence"),
                &register_id(&RegisterAddress::EntityPresence {
                    collection: collection_name.clone(),
                    entity_id: entity_id.clone(),
                }),
                &mut global_dots,
                &mut witnessed_dots,
                &mut context_refs,
                Some(assert_presence_candidate),
            )?;
            if let Some(pos) = &entity.position {
                assert_register(
                    pos,
                    state,
                    &format!("{entity_label}.position"),
                    &register_id(&RegisterAddress::EntityPosition {
                        collection: collection_name.clone(),
                        entity_id: entity_id.clone(),
                    }),
                    &mut global_dots,
                    &mut witnessed_dots,
                    &mut context_refs,
                    Some(assert_position_candidate),
                )?;
            }
            for (field, reg) in &entity.fields {
                assert_non_empty_key(field, &format!("{entity_label} field"))?;
                if field == "id" {
                    return Err(ConvergentSyncInvariantError(format!(
                        "{entity_label} must not store structural ID as a field"
                    )));
                }
                assert_register(
                    reg,
                    state,
                    &format!("{entity_label}.fields.{field}"),
                    &register_id(&RegisterAddress::EntityField {
                        collection: collection_name.clone(),
                        entity_id: entity_id.clone(),
                        field: field.clone(),
                    }),
                    &mut global_dots,
                    &mut witnessed_dots,
                    &mut context_refs,
                    None,
                )?;
            }
        }
    }

    for (encoded_path, reg) in &state.settings {
        let path = decode_setting_path(encoded_path)?;
        assert_register(
            reg,
            state,
            &format!("settings.{encoded_path}"),
            &register_id(&RegisterAddress::Setting { path }),
            &mut global_dots,
            &mut witnessed_dots,
            &mut context_refs,
            None,
        )?;
    }

    for (collection_name, collection) in &state.string_collections {
        assert_non_empty_key(collection_name, "String collection name")?;
        for (entry_value, entry) in &collection.entries {
            assert_non_empty_key(entry_value, &format!("Entry value in {collection_name}"))?;
            let entry_label = format!("stringCollections.{collection_name}.{entry_value}");
            assert_register(
                &entry.presence,
                state,
                &format!("{entry_label}.presence"),
                &register_id(&RegisterAddress::StringEntryPresence {
                    collection: collection_name.clone(),
                    value: entry_value.clone(),
                }),
                &mut global_dots,
                &mut witnessed_dots,
                &mut context_refs,
                Some(assert_presence_candidate),
            )?;
            if let Some(pos) = &entry.position {
                assert_register(
                    pos,
                    state,
                    &format!("{entry_label}.position"),
                    &register_id(&RegisterAddress::StringEntryPosition {
                        collection: collection_name.clone(),
                        value: entry_value.clone(),
                    }),
                    &mut global_dots,
                    &mut witnessed_dots,
                    &mut context_refs,
                    Some(assert_position_candidate),
                )?;
            }
        }
    }

    for reference in &context_refs {
        if let Some(retained) = global_dots.get(&reference.key) {
            let loc = if retained.register_identity == reference.register_identity {
                "the same register"
            } else {
                "another register"
            };
            return Err(ConvergentSyncInvariantError(format!(
                "{} references candidate dot {} retained in {loc}",
                reference.label, reference.key
            )));
        }
    }

    for (device_id, &counter) in &state.vector {
        let Some(counters) = witnessed_dots.get(device_id) else {
            return Err(ConvergentSyncInvariantError(format!(
                "vector.{device_id} is not witnessed by retained candidate dots and contexts"
            )));
        };
        if counters.len() as u64 != counter || !counters.contains(&counter) {
            return Err(ConvergentSyncInvariantError(format!(
                "vector.{device_id} is not witnessed by retained candidate dots and contexts"
            )));
        }
    }

    Ok(())
}

fn canonical_candidate(cand: &RegisterCandidate) -> RegisterCandidate {
    let mut ctx = cand.context.clone();
    ctx.sort_by(compare_dots);
    if cand.is_tombstone() {
        RegisterCandidate {
            dot: cand.dot.clone(),
            context: ctx,
            hlc: cand.hlc,
            value: None,
            tombstone: Some(true),
        }
    } else {
        RegisterCandidate {
            dot: cand.dot.clone(),
            context: ctx,
            hlc: cand.hlc,
            value: cand.value.clone().map(canonicalize_json),
            tombstone: None,
        }
    }
}

fn canonical_register(reg: &MultiValueRegister) -> MultiValueRegister {
    let mut cands: Vec<RegisterCandidate> =
        reg.candidates.iter().map(canonical_candidate).collect();
    cands.sort_by(compare_candidates_by_dot);
    MultiValueRegister { candidates: cands }
}

/// Validate and canonically sort all maps, dot origins, candidate contexts, and JSON values.
pub fn canonicalize_convergent_sync_state(
    state: &ConvergentSyncStateV2,
) -> Result<ConvergentSyncStateV2, ConvergentSyncInvariantError> {
    assert_valid_convergent_sync_state(state)?;

    let collections = state
        .collections
        .iter()
        .map(|(cn, col)| {
            let entities = col
                .entities
                .iter()
                .map(|(eid, ent)| {
                    (
                        eid.clone(),
                        ConvergentEntityState {
                            presence: canonical_register(&ent.presence),
                            position: ent.position.as_ref().map(canonical_register),
                            fields: ent
                                .fields
                                .iter()
                                .map(|(f, r)| (f.clone(), canonical_register(r)))
                                .collect(),
                        },
                    )
                })
                .collect();
            (cn.clone(), ConvergentCollectionState { entities })
        })
        .collect();

    let settings = state
        .settings
        .iter()
        .map(|(k, r)| (k.clone(), canonical_register(r)))
        .collect();

    let string_collections = state
        .string_collections
        .iter()
        .map(|(cn, col)| {
            let entries = col
                .entries
                .iter()
                .map(|(val, ent)| {
                    (
                        val.clone(),
                        ConvergentStringEntryState {
                            presence: canonical_register(&ent.presence),
                            position: ent.position.as_ref().map(canonical_register),
                        },
                    )
                })
                .collect();
            (cn.clone(), ConvergentStringCollectionState { entries })
        })
        .collect();

    Ok(ConvergentSyncStateV2 {
        schema_version: 2,
        vector: state.vector.clone(),
        dot_origins: state.dot_origins.clone(),
        hlc: state.hlc,
        collections,
        settings,
        string_collections,
    })
}

pub fn serialize_convergent_sync_state(
    state: &ConvergentSyncStateV2,
) -> Result<String, ConvergentSyncInvariantError> {
    let canonical = canonicalize_convergent_sync_state(state)?;
    serde_json::to_string(&canonical)
        .map_err(|e| ConvergentSyncInvariantError(format!("Failed to serialize state: {e}")))
}

pub fn hydrate_convergent_sync_state(
    serialized: &str,
) -> Result<ConvergentSyncStateV2, ConvergentSyncInvariantError> {
    let parsed: ConvergentSyncStateV2 = serde_json::from_str(serialized)
        .map_err(|e| ConvergentSyncInvariantError(format!("Invalid convergent sync JSON: {e}")))?;
    canonicalize_convergent_sync_state(&parsed)
}
