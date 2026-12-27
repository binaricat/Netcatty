use super::{
    clock::{compare_strings, tick_hybrid_logical_clock},
    register::{
        create_register_candidate, register_causal_context, register_has_conflict, register_id,
        select_register_winner,
    },
    serialization::{
        assert_valid_convergent_sync_state, canonicalize_convergent_sync_state,
        decode_setting_path, encode_setting_path,
    },
    types::*,
};
use serde_json::{Map, Value};

type Result<T> = std::result::Result<T, ConvergentSyncInvariantError>;
fn invalid(message: &str) -> ConvergentSyncInvariantError {
    ConvergentSyncInvariantError(message.into())
}
fn required(v: &str) -> Result<()> {
    if v.is_empty() {
        Err(invalid("Empty register identifier"))
    } else {
        Ok(())
    }
}

struct MutationWriter<'a> {
    state: &'a mut ConvergentSyncStateV2,
    device: &'a str,
    now: i64,
}
impl MutationWriter<'_> {
    fn register(&self, address: &RegisterAddress) -> Option<&MultiValueRegister> {
        use RegisterAddress::*;
        let entity = |group: &str, id: &str| self.state.collections.get(group)?.entities.get(id);
        let string =
            |group: &str, value: &str| self.state.string_collections.get(group)?.entries.get(value);
        match address {
            EntityPresence {
                collection,
                entity_id,
            } => Some(&entity(collection, entity_id)?.presence),
            EntityPosition {
                collection,
                entity_id,
            } => entity(collection, entity_id)?.position.as_ref(),
            EntityField {
                collection,
                entity_id,
                field,
            } => entity(collection, entity_id)?.fields.get(field),
            Setting { path } => self.state.settings.get(&encode_setting_path(path).ok()?),
            StringEntryPresence { collection, value } => Some(&string(collection, value)?.presence),
            StringEntryPosition { collection, value } => {
                string(collection, value)?.position.as_ref()
            }
        }
    }
    fn write(&mut self, address: RegisterAddress, value: Option<Value>) -> Result<()> {
        let context = register_causal_context(self.register(&address));
        let count = self.state.vector.entry(self.device.into()).or_default();
        if *count >= MAX_SAFE_INTEGER {
            return Err(invalid("Device counter exhausted"));
        }
        *count += 1;
        self.state
            .dot_origins
            .entry(self.device.into())
            .or_default()
            .insert(count.to_string(), register_id(&address));
        self.state.hlc = tick_hybrid_logical_clock(&self.state.hlc, self.now)?;
        let tombstone = value.is_none();
        let candidate = create_register_candidate(
            Dot {
                device_id: self.device.into(),
                counter: *count,
            },
            context,
            self.state.hlc,
            value,
            tombstone,
        )?;
        let next = MultiValueRegister {
            candidates: vec![candidate],
        };
        use RegisterAddress::*;
        match address {
            Setting { path } => {
                self.state
                    .settings
                    .insert(encode_setting_path(&path)?, next);
            }
            EntityPresence {
                collection,
                entity_id,
            } => {
                self.state
                    .collections
                    .entry(collection)
                    .or_default()
                    .entities
                    .entry(entity_id)
                    .or_default()
                    .presence = next
            }
            EntityPosition {
                collection,
                entity_id,
            } => {
                self.state
                    .collections
                    .entry(collection)
                    .or_default()
                    .entities
                    .entry(entity_id)
                    .or_default()
                    .position = Some(next)
            }
            EntityField {
                collection,
                entity_id,
                field,
            } => {
                self.state
                    .collections
                    .entry(collection)
                    .or_default()
                    .entities
                    .entry(entity_id)
                    .or_default()
                    .fields
                    .insert(field, next);
            }
            StringEntryPresence { collection, value } => {
                self.state
                    .string_collections
                    .entry(collection)
                    .or_default()
                    .entries
                    .entry(value)
                    .or_default()
                    .presence = next
            }
            StringEntryPosition { collection, value } => {
                self.state
                    .string_collections
                    .entry(collection)
                    .or_default()
                    .entries
                    .entry(value)
                    .or_default()
                    .position = Some(next)
            }
        }
        Ok(())
    }
    fn is_present(&self, a: &RegisterAddress) -> bool {
        select_register_winner(self.register(a)).is_some_and(|w| !w.is_tombstone())
    }
    fn changed(&self, a: &RegisterAddress, value: Option<&Value>) -> bool {
        let r = self.register(a);
        r.is_none_or(register_has_conflict)
            || select_register_winner(r)
                .is_none_or(|w| w.is_tombstone() != value.is_none() || w.value.as_ref() != value)
    }
    fn set_if_changed(&mut self, a: RegisterAddress, value: Value) -> Result<bool> {
        let changed = self.changed(&a, Some(&value));
        if changed {
            self.write(a, Some(value))?;
        }
        Ok(changed)
    }
    fn setting(&mut self, path: &[String], value: Option<Value>) -> Result<()> {
        let key = encode_setting_path(path)?;
        let mut others: Vec<_> = self
            .state
            .settings
            .keys()
            .filter(|k| **k != key)
            .cloned()
            .collect();
        others.sort_by(|a, b| compare_strings(a, b));
        for other in others {
            let other = decode_setting_path(&other)?;
            let related = other.starts_with(path) || (value.is_some() && path.starts_with(&other));
            let address = RegisterAddress::Setting { path: other };
            if related && self.is_present(&address) {
                self.write(address, None)?;
            }
        }
        let address = RegisterAddress::Setting {
            path: path.to_vec(),
        };
        if self.changed(&address, value.as_ref()) {
            self.write(address, value)?;
        }
        Ok(())
    }
    fn upsert(
        &mut self,
        group: &str,
        id: &str,
        values: &Map<String, Value>,
        position: &Option<CollectionPosition>,
    ) -> Result<()> {
        required(group)?;
        required(id)?;
        if values.get("id").is_some_and(|v| v.as_str() != Some(id)) {
            return Err(invalid("Entity identifier differs from its structural ID"));
        }
        let presence = RegisterAddress::EntityPresence {
            collection: group.into(),
            entity_id: id.into(),
        };
        let mut changed = !self.is_present(&presence)
            || self.register(&presence).is_some_and(register_has_conflict);
        let fields = self
            .state
            .collections
            .get(group)
            .and_then(|c| c.entities.get(id))
            .into_iter()
            .flat_map(|e| e.fields.keys());
        let mut names: Vec<_> = fields
            .chain(values.keys())
            .filter(|k| k.as_str() != "id")
            .cloned()
            .collect();
        names.sort_by(|a, b| compare_strings(a, b));
        names.dedup();
        for field in names {
            required(&field)?;
            let address = RegisterAddress::EntityField {
                collection: group.into(),
                entity_id: id.into(),
                field: field.clone(),
            };
            if let Some(value) = values.get(&field) {
                changed |= self.set_if_changed(address, value.clone())?;
            } else if self.is_present(&address) {
                self.write(address, None)?;
                changed = true;
            }
        }
        if let Some(pos) = position {
            changed |= self.set_if_changed(
                RegisterAddress::EntityPosition {
                    collection: group.into(),
                    entity_id: id.into(),
                },
                pos.to_json_value(),
            )?;
        }
        if changed {
            self.write(presence, Some(true.into()))?;
        }
        Ok(())
    }
    fn field(&mut self, group: &str, id: &str, name: &str, value: Option<&Value>) -> Result<()> {
        required(name)?;
        if name == "id" {
            return Err(invalid("Entity ID is structural"));
        }
        if value.is_none()
            && !self
                .state
                .collections
                .get(group)
                .is_some_and(|c| c.entities.contains_key(id))
        {
            return Ok(());
        }
        required(group)?;
        required(id)?;
        let field = RegisterAddress::EntityField {
            collection: group.into(),
            entity_id: id.into(),
            field: name.into(),
        };
        let presence = RegisterAddress::EntityPresence {
            collection: group.into(),
            entity_id: id.into(),
        };
        let refresh = if let Some(v) = value {
            self.set_if_changed(field, v.clone())?
        } else if self.is_present(&field) {
            self.write(field, None)?;
            self.is_present(&presence)
        } else {
            false
        };
        if refresh {
            self.write(presence, Some(true.into()))?;
        }
        Ok(())
    }
    fn apply(&mut self, mutation: &ConvergentMutation) -> Result<()> {
        use ConvergentMutation::*;
        match mutation {
            EntityUpsert {
                collection,
                entity_id,
                value,
                position,
            } => self.upsert(collection, entity_id, value, position),
            EntityFieldSet {
                collection,
                entity_id,
                field,
                value,
            } => self.field(collection, entity_id, field, Some(value)),
            EntityFieldDelete {
                collection,
                entity_id,
                field,
            } => self.field(collection, entity_id, field, None),
            EntityDelete {
                collection,
                entity_id,
            } => {
                required(collection)?;
                required(entity_id)?;
                self.write(
                    RegisterAddress::EntityPresence {
                        collection: collection.clone(),
                        entity_id: entity_id.clone(),
                    },
                    None,
                )
            }
            SettingSet { path, value } => self.setting(path, Some(value.clone())),
            SettingDelete { path } => self.setting(path, None),
            StringEntryAdd {
                collection,
                value,
                position,
            } => {
                required(collection)?;
                required(value)?;
                let presence = RegisterAddress::StringEntryPresence {
                    collection: collection.clone(),
                    value: value.clone(),
                };
                let mut changed = !self.is_present(&presence)
                    || self.register(&presence).is_some_and(register_has_conflict);
                if let Some(pos) = position {
                    changed |= self.set_if_changed(
                        RegisterAddress::StringEntryPosition {
                            collection: collection.clone(),
                            value: value.clone(),
                        },
                        pos.to_json_value(),
                    )?;
                }
                if changed {
                    self.write(presence, Some(true.into()))?;
                }
                Ok(())
            }
            StringEntryDelete { collection, value } => {
                required(collection)?;
                required(value)?;
                let address = RegisterAddress::StringEntryPresence {
                    collection: collection.clone(),
                    value: value.clone(),
                };
                if self.is_present(&address) {
                    self.write(address, None)?;
                }
                Ok(())
            }
            ResolveRegister {
                address,
                value,
                tombstone,
            } => {
                if self.register(address).is_none() || *tombstone != value.is_none() {
                    return Err(invalid("Invalid register resolution"));
                }
                if let RegisterAddress::Setting { path } = address {
                    self.setting(path, value.clone())
                } else {
                    self.write(address.clone(), value.clone())
                }
            }
        }
    }
}

pub fn apply_mutations(
    state: &ConvergentSyncStateV2,
    device: &str,
    mutations: &[ConvergentMutation],
    now: i64,
) -> Result<ConvergentSyncStateV2> {
    assert_valid_convergent_sync_state(state)?;
    required(device)?;
    let mut next = canonicalize_convergent_sync_state(state)?;
    let mut writer = MutationWriter {
        state: &mut next,
        device,
        now,
    };
    for mutation in mutations {
        writer.apply(mutation)?;
    }
    canonicalize_convergent_sync_state(&next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convergent_sync::state::create_convergent_sync_state;
    #[test]
    fn native_offline_edits_reproduce_original_state_after_each_batch() {
        let batches: Vec<Value> =
            serde_json::from_str(include_str!("fixtures/edits.json")).unwrap();
        let mut state = create_convergent_sync_state();
        for b in batches {
            let edits: Vec<ConvergentMutation> =
                serde_json::from_value(b["mutations"].clone()).unwrap();
            state = apply_mutations(
                &state,
                b["device"].as_str().unwrap(),
                &edits,
                b["now"].as_i64().unwrap(),
            )
            .unwrap();
            assert_eq!(serde_json::to_value(&state).unwrap(), b["expected"]);
        }
        let invalid = ConvergentMutation::EntityFieldSet {
            collection: "hosts".into(),
            entity_id: "host-a".into(),
            field: "id".into(),
            value: "other".into(),
        };
        assert!(apply_mutations(&state, "fixture", &[invalid], 150).is_err());
    }
}
