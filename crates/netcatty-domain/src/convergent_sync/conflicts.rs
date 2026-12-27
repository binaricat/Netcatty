use super::{
    clock::dot_key, materialize::materialize_convergent_sync_state, mutations::apply_mutations,
    types::*,
};
use serde_json::{Value, json};
use std::sync::LazyLock;

pub fn address_key(address: &ConvergentConflictAddress) -> String {
    use ConvergentConflictAddress::*;
    let fields = match address {
        EntityPresence {
            collection,
            entity_id,
        } => json!(["entity-presence", collection, entity_id]),
        EntityPosition {
            collection,
            entity_id,
        } => json!(["entity-position", collection, entity_id]),
        EntityField {
            collection,
            entity_id,
            field,
        } => json!(["entity-field", collection, entity_id, field]),
        Setting { path } => Value::Array(
            std::iter::once(json!("setting"))
                .chain(path.iter().map(|s| json!(s)))
                .collect(),
        ),
        SettingStructure { paths } => Value::Array(
            std::iter::once(json!("setting-structure"))
                .chain(paths.iter().map(|s| json!(s)))
                .collect(),
        ),
        StringEntryPresence { collection, value } => {
            json!(["string-entry-presence", collection, value])
        }
        StringEntryPosition { collection, value } => {
            json!(["string-entry-position", collection, value])
        }
    };
    fields.to_string()
}

pub fn resolve(
    state: &ConvergentSyncStateV2,
    address: &ConvergentConflictAddress,
    selected: &str,
    device: &str,
    now: i64,
) -> Result<ConvergentSyncStateV2, ConvergentSyncInvariantError> {
    let conflict = materialize_convergent_sync_state(state)?
        .conflicts
        .into_iter()
        .find(|c| &c.address == address)
        .ok_or_else(|| {
            ConvergentSyncInvariantError("The selected conflict no longer exists".into())
        })?;
    let candidate = conflict
        .candidates
        .into_iter()
        .find(|c| dot_key(&c.dot) == selected)
        .ok_or_else(|| {
            ConvergentSyncInvariantError("The selected candidate no longer exists".into())
        })?;
    let register = match address {
        ConvergentConflictAddress::SettingStructure { .. } => RegisterAddress::Setting {
            path: candidate
                .setting_path
                .filter(|p| !p.is_empty())
                .ok_or_else(|| {
                    ConvergentSyncInvariantError("Missing candidate setting path".into())
                })?,
        },
        _ => serde_json::from_value(serde_json::to_value(address).expect("conflict address"))
            .map_err(|_| ConvergentSyncInvariantError("Unknown conflict address".into()))?,
    };
    apply_mutations(
        state,
        device,
        &[ConvergentMutation::ResolveRegister {
            address: register,
            value: candidate.value,
            tombstone: candidate.tombstone,
        }],
        now,
    )
}

pub fn is_secret(conflict: &ConvergentFieldConflict) -> bool {
    static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            "(?i)(?:password|passphrase|privatekey|secret|token|api[_-]?key|access[_-]?key)",
        )
        .unwrap()
    });
    fn contains(v: &Value) -> bool {
        match v {
            Value::Array(a) => a.iter().any(contains),
            Value::Object(o) => o
                .iter()
                .any(|(key, value)| SECRET.is_match(key) || contains(value)),
            _ => false,
        }
    }
    let sensitive = match &conflict.address {
        ConvergentConflictAddress::EntityField { field, .. } => SECRET.is_match(field),
        ConvergentConflictAddress::Setting { path } => {
            path.iter().any(|segment| SECRET.is_match(segment))
        }
        ConvergentConflictAddress::SettingStructure { paths } => paths
            .iter()
            .flatten()
            .any(|segment| SECRET.is_match(segment)),
        _ => false,
    };
    sensitive
        || conflict
            .candidates
            .iter()
            .filter_map(|c| c.value.as_ref())
            .any(contains)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selecting_a_conflict_keeps_both_device_histories_and_protects_nested_secrets() {
        let f: Value = serde_json::from_str(include_str!("fixtures/two-devices.json")).unwrap();
        let state: ConvergentSyncStateV2 = serde_json::from_value(f["merged"].clone()).unwrap();
        let mut conflict = materialize_convergent_sync_state(&state)
            .unwrap()
            .conflicts
            .remove(0);
        assert_eq!(
            address_key(&conflict.address),
            r#"["entity-field","hosts","shared","label"]"#
        );
        let dot = dot_key(
            &conflict
                .candidates
                .iter()
                .find(|c| !c.selected)
                .unwrap()
                .dot,
        );
        let settled = resolve(&state, &conflict.address, &dot, "reviewer", 23).unwrap();
        assert!(
            materialize_convergent_sync_state(&settled)
                .unwrap()
                .conflicts
                .is_empty()
        );
        assert!(resolve(&settled, &conflict.address, &dot, "reviewer", 24).is_err());
        assert!(!is_secret(&conflict));
        conflict.candidates[0].value = Some(json!([{"nested":{"api-key":"demo"}}]));
        assert!(is_secret(&conflict));
    }
}
