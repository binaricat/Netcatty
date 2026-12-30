//! Convergent / tombstone-aware sync merge, shrink guards, sync strategy, and reliability metadata.
//!
//! Direct port of:
//! - `../netcatty/domain/syncGuards.ts`
//! - `../netcatty/domain/syncStrategy.ts`
//! - `../netcatty/domain/syncReliability.ts`
//! - `../netcatty/domain/syncMerge.ts`

use std::collections::{BTreeMap, BTreeSet, HashMap};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::crypto::WebCryptoCompatibleCrypto;
use crate::error::DomainError;
use crate::models::{
    sanitize_hosts_for_sync, with_hosts_sanitized_for_sync,
    AppSettings, CloudSyncPayloadEntityKey, EntityId, GroupConfig, SideCounts,
    SyncChangeEntityKey, SyncChangeSummary, SyncConflictDetail, SyncConflictKind,
    SyncDeletionRecord, SyncPayload, SyncReliabilityMeta, TimestampMs,
    CLOUD_SYNC_PAYLOAD_ENTITY_KEYS,
};
use crate::plugin_sync_sidecar::{
    merge_plugin_sync_sidecars_three_way, PluginSidecarMergeStrategy, PluginSyncSidecarBundle,
};

const BULK_SHRINK_RATIO: f64 = 0.5;
const BULK_SHRINK_MIN_ABSOLUTE: usize = 3;
const LARGE_SHRINK_ABSOLUTE: usize = 10;

/// Maximum local sync recovery snapshots kept (`domain/syncReliability.ts:SYNC_SNAPSHOT_LIMIT`).
pub const SYNC_SNAPSHOT_LIMIT: usize = 5;

const RELIABILITY_OPTIONAL_KEYS: [CloudSyncPayloadEntityKey; 8] = [
    CloudSyncPayloadEntityKey::Identities,
    CloudSyncPayloadEntityKey::ProxyProfiles,
    CloudSyncPayloadEntityKey::SnippetPackages,
    CloudSyncPayloadEntityKey::PortForwardingRules,
    CloudSyncPayloadEntityKey::BrowserBookmarks,
    CloudSyncPayloadEntityKey::GroupConfigs,
    CloudSyncPayloadEntityKey::MonitorPanels,
    CloudSyncPayloadEntityKey::AiSessions,
];

const MERGE_OPTIONAL_KEYS: [CloudSyncPayloadEntityKey; 10] = [
    CloudSyncPayloadEntityKey::Identities,
    CloudSyncPayloadEntityKey::ProxyProfiles,
    CloudSyncPayloadEntityKey::SnippetPackages,
    CloudSyncPayloadEntityKey::Notes,
    CloudSyncPayloadEntityKey::NoteGroups,
    CloudSyncPayloadEntityKey::PortForwardingRules,
    CloudSyncPayloadEntityKey::BrowserBookmarks,
    CloudSyncPayloadEntityKey::GroupConfigs,
    CloudSyncPayloadEntityKey::MonitorPanels,
    CloudSyncPayloadEntityKey::AiSessions,
];

// ============================================================================
// Echo-Loop & Content-Hash Helpers
// ============================================================================


mod checkpoint;
mod changes;
mod ai_sessions;
mod merge_entities;
mod merge_payloads;
pub mod sharded_domains;

pub use checkpoint::*;
pub use changes::*;
pub use ai_sessions::*;
pub use merge_entities::*;
pub use merge_payloads::*;
pub use sharded_domains::*;
#[allow(unused_imports)]
use self::{
    ai_sessions::*, changes::*, checkpoint::*, merge_entities::*, merge_payloads::*,
};

#[cfg(test)]
#[path = "sync_tests.rs"]
mod sync_tests;
