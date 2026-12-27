//! Multi-value register candidates, causal contexts, conflict detection, and register IDs.
//!
//! Direct port of `../netcatty/domain/convergentSync/register.ts` and `registerId.ts`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::sync::{canonicalize_json, json_fingerprint};

use super::clock::{compare_dots, compare_hybrid_logical_clocks, compare_strings, dot_key};
use super::types::{
    ConvergentSyncInvariantError, Dot, HybridLogicalClock, MultiValueRegister, RegisterAddress,
    RegisterCandidate,
};

/// Collision-free JSON-array canonical identity persisted for causal-origin validation
/// (`domain/convergentSync/registerId.ts:registerId`).
pub fn register_id(address: &RegisterAddress) -> String {
    let arr: Vec<&str> = match address {
        RegisterAddress::EntityPresence {
            collection,
            entity_id,
        } => vec!["entity-presence", collection, entity_id],
        RegisterAddress::EntityPosition {
            collection,
            entity_id,
        } => vec!["entity-position", collection, entity_id],
        RegisterAddress::EntityField {
            collection,
            entity_id,
            field,
        } => vec!["entity-field", collection, entity_id, field],
        RegisterAddress::Setting { path } => {
            let mut v = Vec::with_capacity(1 + path.len());
            v.push("setting");
            for seg in path {
                v.push(seg.as_str());
            }
            v
        }
        RegisterAddress::StringEntryPresence { collection, value } => {
            vec!["string-entry-presence", collection, value]
        }
        RegisterAddress::StringEntryPosition { collection, value } => {
            vec!["string-entry-position", collection, value]
        }
    };
    serde_json::to_string(&arr).unwrap_or_default()
}

pub fn is_tombstone_candidate(candidate: &RegisterCandidate) -> bool {
    candidate.is_tombstone()
}

pub fn create_register_candidate(
    dot: Dot,
    context: Vec<Dot>,
    hlc: HybridLogicalClock,
    value: Option<Value>,
    tombstone: bool,
) -> Result<RegisterCandidate, ConvergentSyncInvariantError> {
    if tombstone {
        if value.is_some() {
            return Err(ConvergentSyncInvariantError(
                "A tombstone candidate cannot contain a value".into(),
            ));
        }
        return Ok(RegisterCandidate {
            dot,
            context,
            hlc,
            value: None,
            tombstone: Some(true),
        });
    }
    let Some(val) = value else {
        return Err(ConvergentSyncInvariantError(
            "A non-tombstone candidate requires a value".into(),
        ));
    };
    Ok(RegisterCandidate {
        dot,
        context,
        hlc,
        value: Some(canonicalize_json(val)),
        tombstone: None,
    })
}

fn candidate_fingerprint(candidate: &RegisterCandidate) -> String {
    let mut ctx = candidate.context.clone();
    ctx.sort_by(compare_dots);
    let ctx_json = serde_json::to_string(&ctx).unwrap_or_default();
    let val_str = if candidate.is_tombstone() {
        "<tombstone>".to_string()
    } else {
        candidate
            .value
            .as_ref()
            .map(json_fingerprint)
            .unwrap_or_default()
    };
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        candidate.dot.device_id,
        candidate.dot.counter,
        ctx_json,
        candidate.hlc.wall_time,
        candidate.hlc.logical,
        candidate.is_tombstone(),
        val_str
    )
}

fn assert_equivalent_candidates(
    left: &RegisterCandidate,
    right: &RegisterCandidate,
) -> Result<(), ConvergentSyncInvariantError> {
    if candidate_fingerprint(left) != candidate_fingerprint(right) {
        return Err(ConvergentSyncInvariantError(format!(
            "Dot {} has conflicting candidate payloads",
            dot_key(&left.dot)
        )));
    }
    Ok(())
}

fn candidate_dominates(winner: &RegisterCandidate, candidate: &RegisterCandidate) -> bool {
    let target = dot_key(&candidate.dot);
    winner.context.iter().any(|d| dot_key(d) == target)
}

/// Union of all candidates' context dots and dots sorted by `compare_dots`.
pub fn register_causal_context(register: Option<&MultiValueRegister>) -> Vec<Dot> {
    let mut map: BTreeMap<String, Dot> = BTreeMap::new();
    if let Some(reg) = register {
        for cand in &reg.candidates {
            for d in &cand.context {
                map.insert(dot_key(d), d.clone());
            }
            map.insert(dot_key(&cand.dot), cand.dot.clone());
        }
    }
    let mut out: Vec<Dot> = map.into_values().collect();
    out.sort_by(compare_dots);
    out
}

/// Compare candidates: non-tombstone beats tombstone -> HLC -> UTF-16 `deviceId` -> `counter`.
pub fn compare_register_candidates(
    left: &RegisterCandidate,
    right: &RegisterCandidate,
) -> Ordering {
    let lt = left.is_tombstone();
    let rt = right.is_tombstone();
    if lt != rt {
        return if lt { Ordering::Less } else { Ordering::Greater };
    }
    compare_hybrid_logical_clocks(&left.hlc, &right.hlc)
        .then_with(|| compare_strings(&left.dot.device_id, &right.dot.device_id))
        .then_with(|| left.dot.counter.cmp(&right.dot.counter))
}

pub fn compare_candidates_by_dot(
    left: &RegisterCandidate,
    right: &RegisterCandidate,
) -> Ordering {
    compare_dots(&left.dot, &right.dot)
}

pub fn select_register_winner(register: Option<&MultiValueRegister>) -> Option<&RegisterCandidate> {
    let reg = register?;
    reg.candidates.iter().reduce(|winner, cand| {
        if compare_register_candidates(cand, winner) == Ordering::Greater {
            cand
        } else {
            winner
        }
    })
}

pub fn merge_multi_value_registers(
    left: Option<&MultiValueRegister>,
    right: Option<&MultiValueRegister>,
) -> Result<Option<MultiValueRegister>, ConvergentSyncInvariantError> {
    let left_candidates = left.map(|r| r.candidates.as_slice()).unwrap_or(&[]);
    let right_candidates = right.map(|r| r.candidates.as_slice()).unwrap_or(&[]);
    let left_ctx_keys: BTreeSet<String> = register_causal_context(left)
        .iter()
        .map(dot_key)
        .collect();
    let right_ctx_keys: BTreeSet<String> = register_causal_context(right)
        .iter()
        .map(dot_key)
        .collect();

    let left_by_dot: BTreeMap<String, &RegisterCandidate> = left_candidates
        .iter()
        .map(|c| (dot_key(&c.dot), c))
        .collect();
    let right_by_dot: BTreeMap<String, &RegisterCandidate> = right_candidates
        .iter()
        .map(|c| (dot_key(&c.dot), c))
        .collect();

    let mut all_keys = BTreeSet::new();
    for k in left_by_dot.keys().chain(right_by_dot.keys()) {
        all_keys.insert(k.clone());
    }

    let mut candidates: Vec<RegisterCandidate> = Vec::new();
    for key in all_keys {
        match (left_by_dot.get(&key).copied(), right_by_dot.get(&key).copied()) {
            (Some(l), Some(r)) => {
                assert_equivalent_candidates(l, r)?;
                candidates.push(l.clone());
            }
            (Some(l), None) => {
                if !right_ctx_keys.contains(&dot_key(&l.dot)) {
                    candidates.push(l.clone());
                }
            }
            (None, Some(r)) => {
                if !left_ctx_keys.contains(&dot_key(&r.dot)) {
                    candidates.push(r.clone());
                }
            }
            (None, None) => {}
        }
    }

    let mut maximal: Vec<RegisterCandidate> = candidates
        .iter()
        .enumerate()
        .filter(|(idx, cand)| {
            !candidates
                .iter()
                .enumerate()
                .any(|(other_idx, other)| *idx != other_idx && candidate_dominates(other, cand))
        })
        .map(|(_, cand)| cand.clone())
        .collect();

    if maximal.is_empty() {
        return Ok(None);
    }
    maximal.sort_by(compare_candidates_by_dot);
    Ok(Some(MultiValueRegister {
        candidates: maximal,
    }))
}

/// True iff register has >= 2 distinct candidate values / tombstones.
pub fn register_has_conflict(register: &MultiValueRegister) -> bool {
    if register.candidates.len() < 2 {
        return false;
    }
    let mut distinct = BTreeSet::new();
    for cand in &register.candidates {
        if cand.is_tombstone() {
            distinct.insert("<tombstone>".to_string());
        } else {
            distinct.insert(
                cand.value
                    .as_ref()
                    .map(json_fingerprint)
                    .unwrap_or_default(),
            );
        }
    }
    distinct.len() > 1
}

pub fn json_values_equal(left: &Value, right: &Value) -> bool {
    json_fingerprint(left) == json_fingerprint(right)
}
