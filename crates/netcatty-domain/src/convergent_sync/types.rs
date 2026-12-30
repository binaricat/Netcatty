//! Convergent Sync v2 CRDT data model & wire types.
//!
//! Direct port of `../netcatty/domain/convergentSync/types.ts`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

// A JSON null is a register value. Only an absent key means there is no value.
fn present_json_value<'de,D:serde::Deserializer<'de>>(deserializer:D)->Result<Option<Value>,D::Error>{
    Value::deserialize(deserializer).map(Some)
}

pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991; // 2^53 - 1

pub type VersionVector = BTreeMap<String, u64>;
pub type DotOriginIndex = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dot {
    pub device_id: String,
    pub counter: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HybridLogicalClock {
    pub wall_time: u64,
    pub logical: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterCandidate {
    pub dot: Dot,
    pub context: Vec<Dot>,
    pub hlc: HybridLogicalClock,
    #[serde(default, deserialize_with = "present_json_value", skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tombstone: Option<bool>,
}

impl RegisterCandidate {
    pub fn is_tombstone(&self) -> bool {
        self.tombstone == Some(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiValueRegister {
    pub candidates: Vec<RegisterCandidate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CollectionPosition {
    Number(f64),
    String(String),
}

impl CollectionPosition {
    pub fn to_json_value(&self) -> Value {
        match self {
            Self::Number(n) => serde_json::Number::from_f64(*n)
                .map(|num| {
                    if n.fract() == 0.0 && *n >= 0.0 && *n <= MAX_SAFE_INTEGER as f64 {
                        Value::Number((*n as u64).into())
                    } else {
                        Value::Number(num)
                    }
                })
                .unwrap_or(Value::Null),
            Self::String(s) => Value::String(s.clone()),
        }
    }

    pub fn from_json_value(v: &Value) -> Option<Self> {
        match v {
            Value::Number(n) => n.as_f64().map(Self::Number),
            Value::String(s) => Some(Self::String(s.clone())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEntityState {
    pub presence: MultiValueRegister,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<MultiValueRegister>,
    #[serde(default)]
    pub fields: BTreeMap<String, MultiValueRegister>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentCollectionState {
    #[serde(default)]
    pub entities: BTreeMap<String, ConvergentEntityState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentStringEntryState {
    pub presence: MultiValueRegister,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<MultiValueRegister>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentStringCollectionState {
    #[serde(default)]
    pub entries: BTreeMap<String, ConvergentStringEntryState>,
}

/// Pure CRDT state (`domain/convergentSync/types.ts:ConvergentSyncStateV2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentSyncStateV2 {
    pub schema_version: u32,
    #[serde(default)]
    pub vector: VersionVector,
    #[serde(default)]
    pub dot_origins: DotOriginIndex,
    #[serde(default)]
    pub hlc: HybridLogicalClock,
    #[serde(default)]
    pub collections: BTreeMap<String, ConvergentCollectionState>,
    #[serde(default)]
    pub settings: BTreeMap<String, MultiValueRegister>,
    #[serde(default)]
    pub string_collections: BTreeMap<String, ConvergentStringCollectionState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeCandidate {
    pub dot: Dot,
    pub context: Vec<Dot>,
    pub hlc: HybridLogicalClock,
    #[serde(default, deserialize_with = "present_json_value", skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tombstone: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub materialized: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeRegister {
    pub candidates: Vec<ConvergentEnvelopeCandidate>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeEntityState {
    pub presence: ConvergentEnvelopeRegister,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<ConvergentEnvelopeRegister>,
    #[serde(default)]
    pub fields: BTreeMap<String, ConvergentEnvelopeRegister>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeCollectionState {
    #[serde(default)]
    pub entities: BTreeMap<String, ConvergentEnvelopeEntityState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeStringEntryState {
    pub presence: ConvergentEnvelopeRegister,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<ConvergentEnvelopeRegister>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeStringCollectionState {
    #[serde(default)]
    pub entries: BTreeMap<String, ConvergentEnvelopeStringEntryState>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentEnvelopeStateV2 {
    #[serde(default)]
    pub vector: VersionVector,
    #[serde(default)]
    pub dot_origins: DotOriginIndex,
    #[serde(default)]
    pub hlc: HybridLogicalClock,
    #[serde(default)]
    pub collections: BTreeMap<String, ConvergentEnvelopeCollectionState>,
    #[serde(default)]
    pub settings: BTreeMap<String, ConvergentEnvelopeRegister>,
    #[serde(default)]
    pub string_collections: BTreeMap<String, ConvergentEnvelopeStringCollectionState>,
}

/// Wire envelope stored inside the encrypted `SyncPayload.convergentSync`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentSyncEnvelopeV2 {
    pub schema_version: u32,
    pub encoding: String,
    pub state: ConvergentEnvelopeStateV2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RegisterAddress {
    #[serde(rename_all = "camelCase")]
    EntityPresence {
        collection: String,
        entity_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EntityPosition {
        collection: String,
        entity_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EntityField {
        collection: String,
        entity_id: String,
        field: String,
    },
    #[serde(rename_all = "camelCase")]
    Setting { path: Vec<String> },
    #[serde(rename_all = "camelCase")]
    StringEntryPresence { collection: String, value: String },
    #[serde(rename_all = "camelCase")]
    StringEntryPosition { collection: String, value: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ConvergentConflictAddress {
    #[serde(rename_all = "camelCase")]
    EntityPresence {
        collection: String,
        entity_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EntityPosition {
        collection: String,
        entity_id: String,
    },
    #[serde(rename_all = "camelCase")]
    EntityField {
        collection: String,
        entity_id: String,
        field: String,
    },
    #[serde(rename_all = "camelCase")]
    Setting { path: Vec<String> },
    #[serde(rename_all = "camelCase")]
    SettingStructure { paths: Vec<Vec<String>> },
    #[serde(rename_all = "camelCase")]
    StringEntryPresence { collection: String, value: String },
    #[serde(rename_all = "camelCase")]
    StringEntryPosition { collection: String, value: String },
}

impl From<RegisterAddress> for ConvergentConflictAddress {
    fn from(value: RegisterAddress) -> Self {
        match value {
            RegisterAddress::EntityPresence {
                collection,
                entity_id,
            } => Self::EntityPresence {
                collection,
                entity_id,
            },
            RegisterAddress::EntityPosition {
                collection,
                entity_id,
            } => Self::EntityPosition {
                collection,
                entity_id,
            },
            RegisterAddress::EntityField {
                collection,
                entity_id,
                field,
            } => Self::EntityField {
                collection,
                entity_id,
                field,
            },
            RegisterAddress::Setting { path } => Self::Setting { path },
            RegisterAddress::StringEntryPresence { collection, value } => {
                Self::StringEntryPresence { collection, value }
            }
            RegisterAddress::StringEntryPosition { collection, value } => {
                Self::StringEntryPosition { collection, value }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag="kind",rename_all="kebab-case",rename_all_fields="camelCase")]
pub enum ConvergentMutation {
    EntityUpsert {
        collection: String,
        entity_id: String,
        value: Map<String, Value>,
        position: Option<CollectionPosition>,
    },
    EntityFieldSet {
        collection: String,
        entity_id: String,
        field: String,
        value: Value,
    },
    EntityFieldDelete {
        collection: String,
        entity_id: String,
        field: String,
    },
    EntityDelete {
        collection: String,
        entity_id: String,
    },
    SettingSet {
        path: Vec<String>,
        value: Value,
    },
    SettingDelete {
        path: Vec<String>,
    },
    StringEntryAdd {
        collection: String,
        value: String,
        position: Option<CollectionPosition>,
    },
    StringEntryDelete {
        collection: String,
        value: String,
    },
    ResolveRegister {
        address: RegisterAddress,
        #[serde(default, deserialize_with="present_json_value",skip_serializing_if="Option::is_none")]
        value: Option<Value>,
        #[serde(default)]
        tombstone: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentConflictCandidate {
    pub dot: Dot,
    pub hlc: HybridLogicalClock,
    pub tombstone: bool,
    #[serde(default, deserialize_with = "present_json_value", skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_path: Option<Vec<String>>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvergentFieldConflict {
    pub address: ConvergentConflictAddress,
    pub candidates: Vec<ConvergentConflictCandidate>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct MaterializedConvergentSyncState {
    pub collections: BTreeMap<String, Vec<Map<String, Value>>>,
    pub settings: Map<String, Value>,
    pub string_collections: BTreeMap<String, Vec<String>>,
    pub conflicts: Vec<ConvergentFieldConflict>,
}

#[derive(Debug, Clone, Error, PartialEq, Eq)]
#[error("{0}")]
pub struct ConvergentSyncInvariantError(pub String);
