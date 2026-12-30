//! Live Cloud Sync runtime bridging `netcatty-transport::sync` (GitHub Gist, WebDAV,
//! S3, Google Drive, OneDrive) with `netcatty-domain` zero-knowledge AES-256-GCM crypto,
//! durable sync metadata persistence, pre-upload `enc:v1:` credential guards, shrink detection,
//! mandatory pre-apply gzip+encrypted recovery checkpoints, and tombstone-aware 3-way merge.

#[cfg(test)]
mod graph_copy_test;
mod key_rotation;
mod manual;
pub(crate) use manual::{ManualChoice, ReviewSnapshot};
mod profile;
pub(crate) mod stop;
use netcatty_sync_core::Schedule;
pub(crate) use profile::{CloudInspection, ProfileProgress, RecoveryPreview};
pub(crate) mod convergent;
mod cloud_key_rotation;
pub(crate) use cloud_key_rotation::RotationError;
mod history;
pub(crate) use history::{HistoryFailure, HistoryEvent};

/// A device that cannot read a row must leave that row at its destination,
/// including its position. CRDT diffs treat moving a row as a full upsert.
pub(crate) fn retain_unread_hosts<T: Clone>(
    rows: &mut Vec<T>,
    destination: &[T],
    unread: &std::collections::HashSet<String>,
    id: impl Fn(&T) -> &str,
) {
    if unread.is_empty() { return; }
    rows.retain(|row| !unread.contains(id(row)));
    for (index, row) in destination.iter().enumerate() {
        if unread.contains(id(row)) {
            rows.insert(index.min(rows.len()), row.clone());
        }
    }
}

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use chrono::Utc;
use gpui_kit::{App, Task};
use netcatty_domain::credentials::{
    find_sync_payload_encrypted_credential_paths, heal_poisoned_secrets_for_merge,
};
use netcatty_domain::crypto::{
    CryptoService, DerivedMasterKey, EncryptMeta, WebCryptoCompatibleCrypto,
};
use netcatty_domain::models::{
    generate_device_id, get_default_device_name, retain_local_host_last_connected_at,
    with_hosts_sanitized_for_sync, CloudSyncPayloadEntityKey, ConflictInfo, ConflictResolution,
    MasterKeyConfig, SecurityState, SyncConstants, SyncFileMeta, SyncHistoryAction, SyncPayload, SyncState,
    SyncedFile,
};
use netcatty_domain::sync::{
    apply_remote_with_checkpoint, canonical_payload_hash, create_recovery_checkpoint,
    create_synced_file_signature, decide_remote_changed, detect_suspicious_shrink,
    is_preserve_deletions_strategy, merge_sync_payloads, next_revision_if_changed,
    restore_recovery_checkpoint, should_apply_mutation, summarize_sync_changes,
    with_sync_reliability_meta, CloudSyncStrategy, MergeSyncPayloadsOptions, MutationOrigin,
    RecoveryCheckpoint, RemoteAnchor, ShrinkFinding, ShrinkReason, TombstoneMap,
    SYNC_SNAPSHOT_LIMIT,
};
use netcatty_domain::DomainError;
use netcatty_transport::sync::{
    GithubGistSyncProvider, GoogleDriveSyncProvider, OneDriveSyncProvider, S3SyncProvider,
    WebDavCondition, WebDavSyncProvider,
};
use netcatty_transport::traits::CloudSyncService;
use netcatty_transport::types::{
    ProviderAccountInfo, SyncFileMeta as TransportSyncFileMeta, SyncedFile as TransportSyncedFile,
};
use parking_lot::Mutex as SyncMutex;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinError;

use crate::tokio_bridge::TokioRuntime;

const PERSISTED_SYNC_STATE_FILE: &str = "sync-runtime-state.json";

/// Configuration for a built-in or a verified plugin sync provider.
#[derive(Debug, Clone)]
pub enum SyncProviderConfig {
    Plugin(super::cloud_connections::plugin::PluginTarget),
    GithubGist {
        token: String,
        gist_id: Option<String>,
        filename: Option<String>,
        api_base: Option<String>,
    },
    WebDav {
        base_url: String,
        remote_path: String,
        username: Option<String>,
        password: Option<String>,
        token: Option<String>,
        digest: bool,
        bearer_scope: Option<netcatty_transport::sync::WebDavBearerScope>,
        allow_insecure: bool,
    },
    S3 {
        endpoint: String,
        region: String,
        bucket: String,
        object_key: String,
        session_token: Option<String>,
        access_key_id: String,
        secret_access_key: String,
        force_path_style: bool,
        allow_insecure: bool,
    },
    GoogleDrive {
        access_token: String,
        file_id: Option<String>,
        filename: Option<String>,
    },
    OneDrive {
        access_token: String,
        filename: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct SyncPushResult {
    pub pushed: bool,
    pub version: u64,
    pub content_hash: String,
    pub resource_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SyncPullResult {
    pub merged_payload: SyncPayload,
    pub(crate) pending_download: Option<(netcatty_sync_core::history::HistoryProvider, SyncedFile)>,
    pub remote_version: u64,
    pub checkpoint: RecoveryCheckpoint,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSyncRuntimeState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    awaiting_download: Option<reset::Recovery>,
    #[serde(default)]
    revision:u64,
    schema_version: u32,
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    local_version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    encrypted_base: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    encrypted_base_snapshots: Vec<Vec<u8>>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    encrypted_replica_store: Option<Vec<u8>>,
    #[serde(default)]
    replica_paused: bool,
    #[serde(default)]
    gist_restore_pending: bool,
    #[serde(default, skip_serializing_if="Option::is_none")]
    checkpoint_generation: Option<uuid::Uuid>,
    #[serde(default, skip_serializing_if="BTreeMap::is_empty")]
    pending_key_updates: BTreeMap<String,cloud_key_rotation::PendingUpdate>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    remote_anchors: BTreeMap<String, RemoteAnchor>,
    #[serde(default)]
    tombstones: TombstoneMap,
    #[serde(default)]
    strategy: CloudSyncStrategy,
    #[serde(skip_serializing_if = "Option::is_none")]
    master_key_config: Option<MasterKeyConfig>,
}

#[derive(Debug, Clone)]
pub struct SyncRuntimeState {
    pub device_id: String,
    pub device_name: String,
    pub app_version: String,
    pub local_version: u64,
    pub local_updated_at_ms: Option<i64>,
    pub remote_version: u64,
    pub remote_updated_at_ms: Option<i64>,
    pub last_content_hash: Option<String>,
    pub last_synced_base: Option<SyncPayload>,
    pub tombstones: TombstoneMap,
    pub strategy: CloudSyncStrategy,
    pub security_state: SecurityState,
    pub sync_state: SyncState,
    pub last_blocked_finding: Option<ShrinkFinding>,
    pub pending_conflict: Option<ConflictInfo>,
    pub master_key_config: Option<MasterKeyConfig>,
    pub checkpoints_dir: PathBuf,
}

/// Process-wide registry so `NetcattyShell` and `SettingsWindow` share one `SyncRuntime`
/// per checkpoints directory instead of maintaining split in-memory sync state.
static SHARED_SYNC_RUNTIMES: OnceLock<SyncMutex<BTreeMap<PathBuf, Arc<AsyncMutex<SyncRuntime>>>>> =
    OnceLock::new();

/// Orchestrates zero-knowledge cloud sync, safety guards, durable sync metadata, and encrypted local backups.
pub struct SyncRuntime {
    pub(crate) desktop_pending: bool,
    checkpoint_unreadable: bool,
    awaiting_download: Option<reset::Recovery>,
    pub(crate) plugin_host: super::cloud_connections::plugin::Host,
    pub(crate) schedule: Schedule,
    pub(crate) replica_review: Option<convergent::ReplicaReview>,
    pub(crate) review_snapshot: Option<ReviewSnapshot>,
    remembered: Option<Arc<dyn netcatty_domain::storage::SecretStore>>,
    unlocked: Option<(DerivedMasterKey, zeroize::Zeroizing<String>)>,
    revision:std::sync::atomic::AtomicU64,
    security_generation: std::sync::atomic::AtomicU64,
    pub(crate) include_chat_history:bool,
    pub(crate) sharded_domains_enabled: bool,
    pub(crate) domain_cache: SyncMutex<convergent::DomainObjectCache>,
    encrypted_base: Option<Vec<u8>>,
    encrypted_base_snapshots: Vec<Vec<u8>>,
    encrypted_replica_store: Option<Vec<u8>>,
    replica_paused: bool,
    pub(crate) gist_restore_pending: bool,
    pub(crate) resolved_restore_slot: Option<String>,
    checkpoint_generation: Option<uuid::Uuid>,
    pending_key_updates: BTreeMap<String,cloud_key_rotation::PendingUpdate>,
    remote_anchors: BTreeMap<String, RemoteAnchor>,
    history: Vec<HistoryEvent>,
    state: SyncRuntimeState,
    crypto: WebCryptoCompatibleCrypto,
}


mod reset;
mod engine_a;
mod remembered;
mod engine_b;
#[allow(unused_imports)]
use self::engine_b::*;

#[cfg(test)]
#[path = "sync_runtime/sync_runtime_tests.rs"]
mod sync_runtime_tests;
#[cfg(test)]
pub(crate) use sync_runtime_tests::tests;
