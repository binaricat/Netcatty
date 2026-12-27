use super::clock::{max_hybrid_logical_clock, merge_version_vectors};
use super::register::merge_multi_value_registers;
use super::serialization::{
    assert_valid_convergent_sync_state, canonicalize_convergent_sync_state,
};
use super::types::*;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, ConvergentSyncInvariantError>;

pub fn create_convergent_sync_state() -> ConvergentSyncStateV2 {
    ConvergentSyncStateV2 {
        schema_version: 2,
        vector: Default::default(),
        dot_origins: Default::default(),
        hlc: Default::default(),
        collections: Default::default(),
        settings: Default::default(),
        string_collections: Default::default(),
    }
}

fn merge_records<T>(
    left: Option<&BTreeMap<String, T>>,
    right: Option<&BTreeMap<String, T>>,
    merge: impl Fn(Option<&T>, Option<&T>) -> Result<Option<T>>,
) -> Result<BTreeMap<String, T>> {
    let keys: BTreeSet<_> = left
        .into_iter()
        .chain(right)
        .flat_map(|map| map.keys())
        .collect();
    let mut result = BTreeMap::new();
    for key in keys {
        if let Some(value) = merge(
            left.and_then(|map| map.get(key)),
            right.and_then(|map| map.get(key)),
        )? {
            result.insert(key.clone(), value);
        }
    }
    Ok(result)
}

pub fn merge_convergent_sync_states(
    left: &ConvergentSyncStateV2,
    right: &ConvergentSyncStateV2,
) -> Result<ConvergentSyncStateV2> {
    assert_valid_convergent_sync_state(left)?;
    assert_valid_convergent_sync_state(right)?;
    let dot_origins = merge_records(Some(&left.dot_origins), Some(&right.dot_origins), |a, b| {
        Ok(Some(merge_records(a, b, |x, y| {
            if let (Some(x), Some(y)) = (x, y) {
                if x != y {
                    return Err(ConvergentSyncInvariantError("Dot origin mismatch".into()));
                }
            }
            Ok(x.or(y).cloned())
        })?))
    })?;
    let collections = merge_records(Some(&left.collections), Some(&right.collections), |a, b| {
        let entities = merge_records(a.map(|c| &c.entities), b.map(|c| &c.entities), |x, y| {
            let presence =
                merge_multi_value_registers(x.map(|e| &e.presence), y.map(|e| &e.presence))?;
            let Some(presence) = presence else {
                return Ok(None);
            };
            let position = merge_multi_value_registers(
                x.and_then(|e| e.position.as_ref()),
                y.and_then(|e| e.position.as_ref()),
            )?;
            let fields = merge_records(
                x.map(|e| &e.fields),
                y.map(|e| &e.fields),
                merge_multi_value_registers,
            )?;
            Ok(Some(ConvergentEntityState {
                presence,
                position,
                fields,
            }))
        })?;
        Ok((!entities.is_empty()).then_some(ConvergentCollectionState { entities }))
    })?;
    let string_collections = merge_records(
        Some(&left.string_collections),
        Some(&right.string_collections),
        |a, b| {
            let entries = merge_records(a.map(|c| &c.entries), b.map(|c| &c.entries), |x, y| {
                let Some(presence) =
                    merge_multi_value_registers(x.map(|s| &s.presence), y.map(|s| &s.presence))?
                else {
                    return Ok(None);
                };
                let position = merge_multi_value_registers(
                    x.and_then(|s| s.position.as_ref()),
                    y.and_then(|s| s.position.as_ref()),
                )?;
                Ok(Some(ConvergentStringEntryState { presence, position }))
            })?;
            Ok((!entries.is_empty()).then_some(ConvergentStringCollectionState { entries }))
        },
    )?;
    canonicalize_convergent_sync_state(&ConvergentSyncStateV2 {
        schema_version: 2,
        vector: merge_version_vectors(&left.vector, &right.vector),
        dot_origins,
        hlc: max_hybrid_logical_clock(&left.hlc, &right.hlc),
        collections,
        settings: merge_records(
            Some(&left.settings),
            Some(&right.settings),
            merge_multi_value_registers,
        )?,
        string_collections,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_devices_merge_to_electron_reference_and_keep_null_distinct_from_deletion() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/two-devices.json")).unwrap();
        let read = |key: &str| {
            serde_json::from_value::<ConvergentSyncStateV2>(fixture[key].clone()).unwrap()
        };
        let (left, right, expected) = (read("left"), read("right"), read("merged"));
        for (a, b) in [(&left, &right), (&right, &left), (&expected, &expected)] {
            let actual = merge_convergent_sync_states(a, b).unwrap();
            assert_eq!(serde_json::to_value(&actual).unwrap(), fixture["merged"]);
        }
        let visible =
            crate::convergent_sync::materialize::materialize_convergent_sync_state(&expected)
                .unwrap();
        assert_eq!(
            serde_json::to_value(visible).unwrap(),
            fixture["materialized"]
        );
        let empty = create_convergent_sync_state();
        assert_eq!(merge_convergent_sync_states(&left, &empty).unwrap(), left);
        let mut invalid = right;
        invalid
            .dot_origins
            .get_mut("base")
            .unwrap()
            .insert("1".into(), "unexpected".into());
        assert!(merge_convergent_sync_states(&left, &invalid).is_err());
    }
}
