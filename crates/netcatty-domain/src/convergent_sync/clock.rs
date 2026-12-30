//! Locale-independent UTF-16 code-unit ordering, version vectors, and Hybrid Logical Clocks.
//!
//! Direct port of `../netcatty/domain/convergentSync/clock.ts`.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use super::types::{
    ConvergentSyncInvariantError, Dot, HybridLogicalClock, VersionVector, MAX_SAFE_INTEGER,
};

/// Locale-independent UTF-16 code-unit string comparison matching JS `<` / `>`.
pub fn compare_strings(left: &str, right: &str) -> Ordering {
    left.encode_utf16().cmp(right.encode_utf16())
}

pub fn compare_dots(left: &Dot, right: &Dot) -> Ordering {
    compare_strings(&left.device_id, &right.device_id)
        .then_with(|| left.counter.cmp(&right.counter))
}

pub fn dot_key(dot: &Dot) -> String {
    format!("{}:{}", dot.device_id, dot.counter)
}

pub fn observes_dot(vector: &VersionVector, dot: &Dot) -> bool {
    vector.get(&dot.device_id).copied().unwrap_or(0) >= dot.counter
}

pub fn merge_version_vectors(left: &VersionVector, right: &VersionVector) -> VersionVector {
    let mut merged = VersionVector::new();
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for k in left.keys().chain(right.keys()) {
        keys.insert(k.as_str());
    }
    for device_id in keys {
        let counter = left
            .get(device_id)
            .copied()
            .unwrap_or(0)
            .max(right.get(device_id).copied().unwrap_or(0));
        if counter > 0 {
            merged.insert(device_id.to_string(), counter);
        }
    }
    merged
}

pub fn version_vector_dominates(candidate: &VersionVector, expected: &VersionVector) -> bool {
    expected.iter().all(|(device_id, &exp_counter)| {
        candidate.get(device_id).copied().unwrap_or(0) >= exp_counter
    })
}

pub fn version_vectors_equal(left: &VersionVector, right: &VersionVector) -> bool {
    version_vector_dominates(left, right) && version_vector_dominates(right, left)
}

pub fn compare_hybrid_logical_clocks(
    left: &HybridLogicalClock,
    right: &HybridLogicalClock,
) -> Ordering {
    left.wall_time
        .cmp(&right.wall_time)
        .then_with(|| left.logical.cmp(&right.logical))
}

pub fn max_hybrid_logical_clock(
    left: &HybridLogicalClock,
    right: &HybridLogicalClock,
) -> HybridLogicalClock {
    if compare_hybrid_logical_clocks(left, right) != Ordering::Less {
        *left
    } else {
        *right
    }
}

pub fn tick_hybrid_logical_clock(
    current: &HybridLogicalClock,
    now: i64,
) -> Result<HybridLogicalClock, ConvergentSyncInvariantError> {
    let safe_now: u64 = if now <= 0 { 0 } else { now as u64 };
    if safe_now > MAX_SAFE_INTEGER {
        return Err(ConvergentSyncInvariantError(
            "Hybrid logical clock wall time is out of range".into(),
        ));
    }
    if safe_now > current.wall_time {
        return Ok(HybridLogicalClock {
            wall_time: safe_now,
            logical: 0,
        });
    }
    if current.logical >= MAX_SAFE_INTEGER {
        return Err(ConvergentSyncInvariantError(
            "Hybrid logical clock counter exhausted".into(),
        ));
    }
    Ok(HybridLogicalClock {
        wall_time: current.wall_time,
        logical: current.logical + 1,
    })
}
