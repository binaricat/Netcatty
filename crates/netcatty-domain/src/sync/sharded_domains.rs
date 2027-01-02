//! Three-domain cloud sync split (Vault / Config / AI Sessions) with recovery-safe,
//! content-addressed incremental sharding exclusively for AI Sessions.
//!
//! Design invariants:
//! - All three domains remain zero-knowledge E2EE (AES-256-GCM via `WebCryptoCompatibleCrypto`).
//! - Vault (primary convergent v2 document) and Config (`config-<hash>.enc.json`) stay simple,
//!   lightweight single objects because they grow slowly and change infrequently.
//! - Only AI Sessions use content-addressed incremental sharding:
//!   `ai-blob-<sha256>.enc.json` (immutable per-session blobs) +
//!   `ai-manifest-<hash>.enc.json` (immutable manifest referencing blob hashes + delayed GC list).
//! - Publish order is strictly recovery-safe: Blobs -> Manifest -> Config -> Primary Vault CAS.
//!   An interrupted sync or crash never leaves the primary Vault pointing at a missing object.
//! - Unreferenced objects enter `retired_objects` with a timestamp and are only garbage-collected
//!   after `ORPHAN_OBJECT_GRACE_MS` (7 days), preventing concurrent peers from hitting 404s.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::error::DomainError;
use super::ai_sessions::strip_ai_session_payload_for_sync;

pub const SYNC_DOMAINS_SCHEMA_VERSION: u32 = 1;
pub const AI_SESSIONS_SHARDED_MODE: &str = "sharded-v1";

/// Automatically switch multi-object providers to three-domain sharded mode once
/// stripped AI session history reaches 256 KiB or 10 sessions (or when explicitly
/// enabled / when the remote already uses `syncDomains`).
pub const SHARDED_AI_AUTO_THRESHOLD_BYTES: usize = 256 * 1024;
pub const SHARDED_AI_AUTO_THRESHOLD_SESSIONS: usize = 10;

/// Minimum retention window before deleting retired immutable blobs/manifests/configs (7 days).
pub const ORPHAN_OBJECT_GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub const CONFIG_KEY_PREFIX: &str = "config-";
pub const MANIFEST_KEY_PREFIX: &str = "ai-manifest-";
pub const BLOB_KEY_PREFIX: &str = "ai-blob-";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncDomainsPointer {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigDomainPointer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_sessions: Option<AiSessionsDomainPointer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDomainPointer {
    pub object_key: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiSessionsDomainPointer {
    pub mode: String,
    pub manifest_key: String,
    pub manifest_sha256: String,
    pub session_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigDomainDocument {
    pub version: u32,
    pub updated_at: i64,
    pub config_hash: String,
    pub settings: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiSessionShardEntry {
    pub id: String,
    pub sha256: String,
    pub blob_key: String,
    pub updated_at: i64,
    pub message_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiSessionsManifest {
    pub version: u32,
    pub updated_at: i64,
    pub sessions: Vec<AiSessionShardEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub retired_objects: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiSessionBlobDocument {
    pub version: u32,
    pub id: String,
    pub sha256: String,
    pub session: Value,
}

/// Observed domain-object state hydrated from a remote provider's `syncDomains` pointer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteDomainState {
    pub config_key: Option<String>,
    pub config_sha256: Option<String>,
    pub manifest_key: Option<String>,
    pub manifest_sha256: Option<String>,
    /// `sha256 -> blob_key` for every AI session blob already present on this provider.
    pub known_blobs: BTreeMap<String, String>,
    /// `object_key -> retired_at_ms` carried over from the remote manifest.
    pub retired_objects: BTreeMap<String, i64>,
}

/// Deterministic publish plan for a single multi-object provider.
#[derive(Debug, Clone)]
pub struct ShardedPublishPlan {
    /// Compact primary Vault document (without inline `aiSessions` / externalized `settings`,
    /// carrying the `syncDomains` pointer).
    pub vault_wire_document: Value,
    pub pointer: SyncDomainsPointer,
    /// Only `Some` when the Config domain content changed compared to remote.
    pub config_to_upload: Option<(String, ConfigDomainDocument)>,
    /// Only the AI session blobs not yet known on this provider (deduplicated by `sha256`).
    pub blobs_to_upload: Vec<(String, AiSessionBlobDocument)>,
    /// Only `Some` when the AI Sessions manifest changed compared to remote.
    pub manifest_to_upload: Option<(String, AiSessionsManifest)>,
    /// Retired object keys older than `ORPHAN_OBJECT_GRACE_MS` eligible for best-effort GC.
    pub gc_candidates: Vec<String>,
}

fn canonicalize_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted: Vec<(&String, &Value)> = map.iter().collect();
            sorted.sort_by(|(a, _), (b, _)| a.cmp(b));
            let mut out = Map::with_capacity(map.len());
            for (k, v) in sorted {
                out.insert(k.clone(), canonicalize_value(v));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_value).collect()),
        other => other.clone(),
    }
}

/// Compute a deterministic lowercase SHA-256 hex digest over canonical key-sorted JSON.
pub fn canonical_json_sha256(value: &Value) -> Result<String, DomainError> {
    let canonical = canonicalize_value(value);
    let bytes = serde_json::to_vec(&canonical)
        .map_err(|e| DomainError::Storage(format!("canonical json encode: {e}")))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

fn fresh_object_nonce() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    raw[..8].to_owned()
}

pub fn config_object_key(sha256: &str) -> String {
    let prefix = sha256.get(..16).unwrap_or(sha256);
    format!("{CONFIG_KEY_PREFIX}{prefix}-{}.enc.json", fresh_object_nonce())
}

pub fn manifest_object_key(sha256: &str) -> String {
    let prefix = sha256.get(..16).unwrap_or(sha256);
    format!(
        "{MANIFEST_KEY_PREFIX}{prefix}-{}.enc.json",
        fresh_object_nonce()
    )
}

pub fn blob_object_key(sha256: &str) -> String {
    format!("{BLOB_KEY_PREFIX}{sha256}-{}.enc.json", fresh_object_nonce())
}

/// Compute the content hash of a manifest excluding its volatile `updated_at` timestamp
/// so Vault-only or Config-only syncs do not unnecessarily rewrite the AI Sessions manifest.
pub fn manifest_content_sha256(
    version: u32,
    sessions: &[AiSessionShardEntry],
    retired_objects: &BTreeMap<String, i64>,
) -> Result<String, DomainError> {
    let digest_input = serde_json::json!({
        "version": version,
        "sessions": sessions,
        "retiredObjects": retired_objects,
    });
    canonical_json_sha256(&digest_input)
}

/// Decide whether a multi-object provider should write in three-domain sharded mode.
pub fn should_use_sharded_domains(
    outgoing: &Value,
    force_enabled: bool,
    remote_already_sharded: bool,
) -> bool {
    if force_enabled || remote_already_sharded {
        return true;
    }
    let Some(sessions) = outgoing.get("aiSessions").and_then(Value::as_array) else {
        return false;
    };
    if sessions.len() >= SHARDED_AI_AUTO_THRESHOLD_SESSIONS {
        return true;
    }
    serde_json::to_vec(sessions).is_ok_and(|bytes| bytes.len() >= SHARDED_AI_AUTO_THRESHOLD_BYTES)
}

/// Extract the optional `syncDomains` pointer from a decrypted primary cloud document.
pub fn extract_sync_domains_pointer(raw: &Value) -> Result<Option<SyncDomainsPointer>, DomainError> {
    let Some(value) = raw.get("syncDomains") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let pointer: SyncDomainsPointer = serde_json::from_value(value.clone())
        .map_err(|e| DomainError::SyncBlocked(format!("Invalid syncDomains pointer: {e}")))?;
    if pointer.version != SYNC_DOMAINS_SCHEMA_VERSION {
        return Err(DomainError::SyncBlocked(format!(
            "Unsupported syncDomains schema version: {}",
            pointer.version
        )));
    }
    if let Some(ai) = &pointer.ai_sessions {
        if ai.mode != AI_SESSIONS_SHARDED_MODE {
            return Err(DomainError::SyncBlocked(format!(
                "Unsupported AI sessions sharding mode: {}",
                ai.mode
            )));
        }
    }
    Ok(Some(pointer))
}

/// Build an in-memory `sha256 -> stripped_session` lookup table from local AI sessions
/// so unchanged remote shards can be resolved locally with zero cloud GETs even after a cold restart.
pub fn index_local_sessions_by_sha256(local_sessions: Option<&[Value]>) -> HashMap<String, Value> {
    let mut index = HashMap::new();
    let Some(sessions) = local_sessions else {
        return index;
    };
    for stripped in strip_ai_session_payload_for_sync(sessions) {
        if let Ok(hash) = canonical_json_sha256(&stripped) {
            index.insert(hash, stripped);
        }
    }
    index
}

/// Build a recovery-safe three-domain publish plan for a multi-object provider.
pub fn build_sharded_publish_plan(
    outgoing: &Value,
    remote_state: Option<&RemoteDomainState>,
    now_ms: i64,
) -> Result<ShardedPublishPlan, DomainError> {
    build_sharded_publish_plan_with_orphans(outgoing, remote_state, &BTreeMap::new(), now_ms)
}

/// Build a recovery-safe three-domain publish plan while folding any unpublished uploads
/// or discovered orphan sibling keys (`extra_retired_objects`) into the 7-day delayed GC ledger.
pub fn build_sharded_publish_plan_with_orphans(
    outgoing: &Value,
    remote_state: Option<&RemoteDomainState>,
    extra_retired_objects: &BTreeMap<String, i64>,
    now_ms: i64,
) -> Result<ShardedPublishPlan, DomainError> {
    let mut vault_wire = outgoing.clone();
    let obj = vault_wire
        .as_object_mut()
        .ok_or_else(|| DomainError::SyncBlocked("Invalid cloud document root".into()))?;

    let mut active_keys: BTreeSet<String> = BTreeSet::new();

    // 1. Config domain (independent lightweight E2EE object, uploaded only when settings hash changes).
    // Reuses the existing remote key whenever the content hash matches; mints a fresh unique key
    // when uploading new content so delayed GC of a retired key can never collide with reactivation.
    let (config_pointer, config_to_upload) = if let Some(settings) = obj
        .get("settings")
        .filter(|v| !v.is_null() && v.as_object().is_none_or(|m| !m.is_empty()))
        .cloned()
    {
        let config_hash = canonical_json_sha256(&settings)?;
        obj.remove("settings");
        let existing_key = remote_state
            .filter(|s| s.config_sha256.as_deref() == Some(config_hash.as_str()))
            .and_then(|s| s.config_key.clone());
        let (object_key, upload) = if let Some(reused_key) = existing_key {
            (reused_key, None)
        } else {
            let new_key = config_object_key(&config_hash);
            (
                new_key.clone(),
                Some((
                    new_key,
                    ConfigDomainDocument {
                        version: SYNC_DOMAINS_SCHEMA_VERSION,
                        updated_at: now_ms,
                        config_hash: config_hash.clone(),
                        settings,
                    },
                )),
            )
        };
        active_keys.insert(object_key.clone());
        (
            Some(ConfigDomainPointer {
                object_key,
                sha256: config_hash,
            }),
            upload,
        )
    } else {
        (None, None)
    };

    // 2. AI Sessions domain (content-addressed immutable blobs + immutable manifest).
    let mut blobs_to_upload: Vec<(String, AiSessionBlobDocument)> = Vec::new();
    let mut queued_blob_keys: HashMap<String, String> = HashMap::new();
    let (ai_pointer, manifest_to_upload, gc_candidates) =
        if let Some(raw_sessions) = obj.remove("aiSessions").and_then(|v| match v {
            Value::Array(arr) => Some(arr),
            _ => None,
        }) {
            let stripped_sessions = strip_ai_session_payload_for_sync(&raw_sessions);
            let mut entries = Vec::with_capacity(stripped_sessions.len());
            for session in stripped_sessions {
                let id = session
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let updated_at = session
                    .get("updatedAt")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                let message_count = session
                    .get("messages")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let sha256 = canonical_json_sha256(&session)?;

                // Reuse the active remote key if this exact content is already live on remote,
                // or the freshly minted key if an identical session was already queued in this
                // batch. Otherwise mint a fresh nonce-scoped key so retired-object GC can never
                // delete a concurrently reactivated blob.
                let blob_key = if let Some(existing_key) =
                    remote_state.and_then(|s| s.known_blobs.get(&sha256))
                {
                    existing_key.clone()
                } else if let Some(batch_key) = queued_blob_keys.get(&sha256) {
                    batch_key.clone()
                } else {
                    let new_key = blob_object_key(&sha256);
                    queued_blob_keys.insert(sha256.clone(), new_key.clone());
                    blobs_to_upload.push((
                        new_key.clone(),
                        AiSessionBlobDocument {
                            version: SYNC_DOMAINS_SCHEMA_VERSION,
                            id: id.clone(),
                            sha256: sha256.clone(),
                            session,
                        },
                    ));
                    new_key
                };
                active_keys.insert(blob_key.clone());

                entries.push(AiSessionShardEntry {
                    id,
                    sha256,
                    blob_key,
                    updated_at,
                    message_count,
                });
            }

            // Track retired objects with grace period so concurrent peers never hit 404.
            let mut retired_objects: BTreeMap<String, i64> = remote_state
                .map(|s| s.retired_objects.clone())
                .unwrap_or_default();
            // Fold in any unpublished uploads or discovered orphan sibling keys that are not
            // currently active and were not live in `remote_state`. Excluding every previously
            // live key (manifest, config, and known blobs) guarantees that:
            // 1. A still-live manifest is never retired/GC'd.
            // 2. Any formerly live config/blob/manifest superseded by this write starts a fresh
            //    7-day grace period at `now_ms`, rather than inheriting a stale timestamp from an
            //    unacknowledged initial upload.
            let mut previously_live_keys: BTreeSet<&str> = BTreeSet::new();
            if let Some(prev) = remote_state {
                if let Some(k) = prev.manifest_key.as_deref() {
                    previously_live_keys.insert(k);
                }
                if let Some(k) = prev.config_key.as_deref() {
                    previously_live_keys.insert(k);
                }
                for k in prev.known_blobs.values() {
                    previously_live_keys.insert(k.as_str());
                }
            }
            for (orphan_key, discovered_at) in extra_retired_objects {
                if !active_keys.contains(orphan_key)
                    && !previously_live_keys.contains(orphan_key.as_str())
                {
                    retired_objects
                        .entry(orphan_key.clone())
                        .or_insert(*discovered_at);
                }
            }
            // Any object that became active again is no longer retired.
            retired_objects.retain(|key, _| !active_keys.contains(key));
            if let Some(prev) = remote_state {
                if let Some(old_cfg) = &prev.config_key {
                    if !active_keys.contains(old_cfg) {
                        retired_objects.entry(old_cfg.clone()).or_insert(now_ms);
                    }
                }
                for old_blob_key in prev.known_blobs.values() {
                    if !active_keys.contains(old_blob_key) {
                        retired_objects.entry(old_blob_key.clone()).or_insert(now_ms);
                    }
                }
            }

            // Collect objects past the 7-day grace period for best-effort GC.
            let mut gc_candidates = Vec::new();
            retired_objects.retain(|key, retired_at| {
                if now_ms.saturating_sub(*retired_at) >= ORPHAN_OBJECT_GRACE_MS {
                    gc_candidates.push(key.clone());
                    false
                } else {
                    true
                }
            });

            // Provisional hash before accounting for previous manifest key retirement:
            // check whether sessions or retired_objects changed at all first.
            let provisional_hash =
                manifest_content_sha256(SYNC_DOMAINS_SCHEMA_VERSION, &entries, &retired_objects)?;
            let existing_manifest_key = remote_state
                .filter(|s| s.manifest_sha256.as_deref() == Some(provisional_hash.as_str()))
                .and_then(|s| s.manifest_key.clone());

            let (manifest_sha256, manifest_key, manifest_upload) =
                if let Some(reused_key) = existing_manifest_key {
                    (provisional_hash, reused_key, None)
                } else {
                    // Retire the previous manifest key now that a new manifest will be written.
                    if let Some(old_manifest) = remote_state.and_then(|s| s.manifest_key.as_ref()) {
                        retired_objects.entry(old_manifest.clone()).or_insert(now_ms);
                    }
                    let final_hash = manifest_content_sha256(
                        SYNC_DOMAINS_SCHEMA_VERSION,
                        &entries,
                        &retired_objects,
                    )?;
                    let final_key = manifest_object_key(&final_hash);
                    let manifest = AiSessionsManifest {
                        version: SYNC_DOMAINS_SCHEMA_VERSION,
                        updated_at: now_ms,
                        sessions: entries.clone(),
                        retired_objects,
                    };
                    (final_hash, final_key.clone(), Some((final_key, manifest)))
                };

            // Defense in depth: never schedule the active/selected manifest or any active key for GC.
            gc_candidates
                .retain(|key| key != &manifest_key && !active_keys.contains(key));

            (
                Some(AiSessionsDomainPointer {
                    mode: AI_SESSIONS_SHARDED_MODE.to_owned(),
                    manifest_key,
                    manifest_sha256,
                    session_count: entries.len(),
                }),
                manifest_upload,
                gc_candidates,
            )
        } else {
            (None, None, Vec::new())
        };

    let pointer = SyncDomainsPointer {
        version: SYNC_DOMAINS_SCHEMA_VERSION,
        config: config_pointer,
        ai_sessions: ai_pointer,
    };
    obj.insert(
        "syncDomains".into(),
        serde_json::to_value(&pointer)
            .map_err(|e| DomainError::Storage(format!("serialize syncDomains: {e}")))?,
    );

    Ok(ShardedPublishPlan {
        vault_wire_document: vault_wire,
        pointer,
        config_to_upload,
        blobs_to_upload,
        manifest_to_upload,
        gc_candidates,
    })
}

/// Reconstruct a full hydrated cloud document (`Vault + Config + AI Sessions`) from
/// the compact primary Vault document and verified domain artifacts.
pub fn reconstruct_hydrated_document(
    raw_vault: &Value,
    pointer: &SyncDomainsPointer,
    config_doc: Option<&ConfigDomainDocument>,
    manifest: Option<&AiSessionsManifest>,
    blobs_by_sha256: &HashMap<String, Value>,
) -> Result<(Value, RemoteDomainState), DomainError> {
    let mut hydrated = raw_vault.clone();
    let obj = hydrated
        .as_object_mut()
        .ok_or_else(|| DomainError::SyncBlocked("Invalid cloud document root".into()))?;
    obj.remove("syncDomains");

    let mut state = RemoteDomainState::default();

    if let Some(cfg_ptr) = &pointer.config {
        let cfg = config_doc.ok_or_else(|| {
            DomainError::SyncBlocked(format!(
                "Missing encrypted config domain object '{}'",
                cfg_ptr.object_key
            ))
        })?;
        let actual_hash = canonical_json_sha256(&cfg.settings)?;
        if actual_hash != cfg_ptr.sha256 || cfg.config_hash != cfg_ptr.sha256 {
            return Err(DomainError::SyncBlocked(format!(
                "Config domain integrity mismatch for '{}'",
                cfg_ptr.object_key
            )));
        }
        obj.insert("settings".into(), cfg.settings.clone());
        state.config_key = Some(cfg_ptr.object_key.clone());
        state.config_sha256 = Some(cfg_ptr.sha256.clone());
    }

    if let Some(ai_ptr) = &pointer.ai_sessions {
        let manifest = manifest.ok_or_else(|| {
            DomainError::SyncBlocked(format!(
                "Missing AI sessions manifest '{}'",
                ai_ptr.manifest_key
            ))
        })?;
        let actual_manifest_hash = manifest_content_sha256(
            manifest.version,
            &manifest.sessions,
            &manifest.retired_objects,
        )?;
        if actual_manifest_hash != ai_ptr.manifest_sha256 {
            return Err(DomainError::SyncBlocked(format!(
                "AI sessions manifest integrity mismatch for '{}'",
                ai_ptr.manifest_key
            )));
        }
        if manifest.sessions.len() != ai_ptr.session_count {
            return Err(DomainError::SyncBlocked(format!(
                "AI sessions manifest count mismatch for '{}'",
                ai_ptr.manifest_key
            )));
        }
        let mut sessions = Vec::with_capacity(manifest.sessions.len());
        for entry in &manifest.sessions {
            let session = blobs_by_sha256.get(&entry.sha256).ok_or_else(|| {
                DomainError::SyncBlocked(format!(
                    "Missing AI session shard '{}' for session '{}'",
                    entry.blob_key, entry.id
                ))
            })?;
            let actual_blob_hash = canonical_json_sha256(session)?;
            if actual_blob_hash != entry.sha256 {
                return Err(DomainError::SyncBlocked(format!(
                    "AI session shard integrity mismatch for '{}'",
                    entry.blob_key
                )));
            }
            state
                .known_blobs
                .insert(entry.sha256.clone(), entry.blob_key.clone());
            sessions.push(session.clone());
        }
        obj.insert("aiSessions".into(), Value::Array(sessions));
        state.manifest_key = Some(ai_ptr.manifest_key.clone());
        state.manifest_sha256 = Some(ai_ptr.manifest_sha256.clone());
        state.retired_objects = manifest.retired_objects.clone();
    }

    Ok((hydrated, state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_session(id: &str, msg: &str, updated_at: i64) -> Value {
        json!({
            "id": id,
            "title": format!("Chat {id}"),
            "createdAt": 1,
            "updatedAt": updated_at,
            "scope": {"type": "global"},
            "agentId": "catty",
            "messages": [{
                "id": format!("m-{id}-{updated_at}"),
                "role": "user",
                "timestamp": updated_at,
                "content": msg
            }]
        })
    }

    #[test]
    fn incremental_plan_uploads_only_changed_blobs_and_skips_unchanged_config_and_manifest() {
        let s1 = sample_session("s1", "hello", 10);
        let s2 = sample_session("s2", "world", 20);
        let outgoing_v1 = json!({
            "hosts": [{"id": "h1", "label": "Prod"}],
            "settings": {"theme": "dark", "fontSize": 14},
            "aiSessions": [s1.clone(), s2.clone()],
        });

        // Initial publish uploads config + 2 blobs + manifest, and strips inline settings/aiSessions.
        let plan1 = build_sharded_publish_plan(&outgoing_v1, None, 1_000).unwrap();
        assert!(plan1.vault_wire_document.get("aiSessions").is_none());
        assert!(plan1.vault_wire_document.get("settings").is_none());
        assert!(plan1.vault_wire_document.get("syncDomains").is_some());
        assert!(plan1.config_to_upload.is_some());
        assert_eq!(plan1.blobs_to_upload.len(), 2);
        assert!(plan1.manifest_to_upload.is_some());

        // Hydrate back and verify lossless round-trip.
        let mut blob_store: HashMap<String, Value> = plan1
            .blobs_to_upload
            .iter()
            .map(|(_, doc)| (doc.sha256.clone(), doc.session.clone()))
            .collect();
        let cfg1 = &plan1.config_to_upload.as_ref().unwrap().1;
        let man1 = &plan1.manifest_to_upload.as_ref().unwrap().1;
        let (hydrated1, remote_state1) = reconstruct_hydrated_document(
            &plan1.vault_wire_document,
            &plan1.pointer,
            Some(cfg1),
            Some(man1),
            &blob_store,
        )
        .unwrap();
        assert_eq!(hydrated1["hosts"], outgoing_v1["hosts"]);
        assert_eq!(hydrated1["settings"], outgoing_v1["settings"]);
        assert_eq!(hydrated1["aiSessions"], outgoing_v1["aiSessions"]);

        // Vault-only edit: 0 config uploads, 0 blob uploads, 0 manifest uploads!
        let mut outgoing_vault_only = outgoing_v1.clone();
        outgoing_vault_only["hosts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "h2", "label": "Staging"}));
        let plan_vault =
            build_sharded_publish_plan(&outgoing_vault_only, Some(&remote_state1), 2_000).unwrap();
        assert!(plan_vault.config_to_upload.is_none());
        assert!(plan_vault.blobs_to_upload.is_empty());
        assert!(plan_vault.manifest_to_upload.is_none());

        // Edit only session s2: 0 config uploads, ONLY 1 blob uploaded, 1 new manifest, old s2 blob retired!
        let s2_updated = sample_session("s2", "world updated", 30);
        let mut outgoing_chat_edit = outgoing_vault_only.clone();
        outgoing_chat_edit["aiSessions"] = json!([s1.clone(), s2_updated.clone()]);
        let plan_chat =
            build_sharded_publish_plan(&outgoing_chat_edit, Some(&remote_state1), 3_000).unwrap();
        assert!(plan_chat.config_to_upload.is_none());
        assert_eq!(plan_chat.blobs_to_upload.len(), 1);
        assert_eq!(plan_chat.blobs_to_upload[0].1.id, "s2");
        assert!(plan_chat.manifest_to_upload.is_some());
        let man2 = &plan_chat.manifest_to_upload.as_ref().unwrap().1;
        assert!(man2.retired_objects.len() >= 2); // old s2 blob + old manifest
        assert!(plan_chat.gc_candidates.is_empty()); // within 7-day grace window

        for (_, doc) in &plan_chat.blobs_to_upload {
            blob_store.insert(doc.sha256.clone(), doc.session.clone());
        }
        let (_, remote_state2) = reconstruct_hydrated_document(
            &plan_chat.vault_wire_document,
            &plan_chat.pointer,
            Some(cfg1),
            Some(man2),
            &blob_store,
        )
        .unwrap();

        // After 7+ days, retired objects become GC candidates.
        let plan_gc = build_sharded_publish_plan(
            &outgoing_chat_edit,
            Some(&remote_state2),
            3_000 + ORPHAN_OBJECT_GRACE_MS + 1,
        )
        .unwrap();
        assert!(!plan_gc.gc_candidates.is_empty());
        assert!(plan_gc.blobs_to_upload.is_empty());
    }

    #[test]
    fn hydrate_rejects_corrupted_blob_or_missing_config() {
        let s1 = sample_session("s1", "hello", 10);
        let outgoing = json!({
            "hosts": [],
            "settings": {"theme": "dark"},
            "aiSessions": [s1],
        });
        let plan = build_sharded_publish_plan(&outgoing, None, 1_000).unwrap();
        let cfg = &plan.config_to_upload.as_ref().unwrap().1;
        let man = &plan.manifest_to_upload.as_ref().unwrap().1;
        let mut tampered_blobs = HashMap::new();
        tampered_blobs.insert(
            plan.blobs_to_upload[0].1.sha256.clone(),
            sample_session("s1", "tampered!", 10),
        );
        assert!(reconstruct_hydrated_document(
            &plan.vault_wire_document,
            &plan.pointer,
            Some(cfg),
            Some(man),
            &tampered_blobs,
        )
        .is_err());
        assert!(reconstruct_hydrated_document(
            &plan.vault_wire_document,
            &plan.pointer,
            None,
            Some(man),
            &HashMap::new(),
        )
        .is_err());
    }

    #[test]
    fn auto_threshold_keeps_small_payloads_inline_and_enables_sharding_for_large_histories() {
        let small = json!({"aiSessions": [sample_session("s1", "hi", 1)]});
        assert!(!should_use_sharded_domains(&small, false, false));
        assert!(should_use_sharded_domains(&small, true, false));
        assert!(should_use_sharded_domains(&small, false, true));

        let many = json!({
            "aiSessions": (0..SHARDED_AI_AUTO_THRESHOLD_SESSIONS)
                .map(|i| sample_session(&format!("s{i}"), "msg", i as i64))
                .collect::<Vec<_>>()
        });
        assert!(should_use_sharded_domains(&many, false, false));
    }

    #[test]
    fn reactivated_content_mints_distinct_object_key_from_retired_gc_candidate() {
        let s1 = sample_session("s1", "reusable content", 10);
        let doc_with_s1 = json!({
            "hosts": [],
            "settings": {"theme": "dark"},
            "aiSessions": [s1.clone()],
        });
        let plan1 = build_sharded_publish_plan(&doc_with_s1, None, 1_000).unwrap();
        let original_blob_key = plan1.blobs_to_upload[0].0.clone();
        let original_cfg_key = plan1.config_to_upload.as_ref().unwrap().0.clone();
        let mut blobs = HashMap::new();
        blobs.insert(plan1.blobs_to_upload[0].1.sha256.clone(), s1.clone());
        let (_, state1) = reconstruct_hydrated_document(
            &plan1.vault_wire_document,
            &plan1.pointer,
            Some(&plan1.config_to_upload.as_ref().unwrap().1),
            Some(&plan1.manifest_to_upload.as_ref().unwrap().1),
            &blobs,
        )
        .unwrap();

        // Remove s1 and change settings -> original keys enter retired_objects.
        let doc_removed = json!({
            "hosts": [],
            "settings": {"theme": "light"},
            "aiSessions": [],
        });
        let plan2 = build_sharded_publish_plan(&doc_removed, Some(&state1), 2_000).unwrap();
        let (_, state2) = reconstruct_hydrated_document(
            &plan2.vault_wire_document,
            &plan2.pointer,
            Some(&plan2.config_to_upload.as_ref().unwrap().1),
            Some(&plan2.manifest_to_upload.as_ref().unwrap().1),
            &blobs,
        )
        .unwrap();

        // Peer reactivates the exact same session and settings content: fresh nonce-scoped keys
        // must be minted so delayed GC of original_blob_key / original_cfg_key can never delete them.
        let plan3 = build_sharded_publish_plan(&doc_with_s1, Some(&state2), 3_000).unwrap();
        let reactivated_blob_key = &plan3.blobs_to_upload[0].0;
        let reactivated_cfg_key = &plan3.config_to_upload.as_ref().unwrap().0;
        assert_ne!(reactivated_blob_key, &original_blob_key);
        assert_ne!(reactivated_cfg_key, &original_cfg_key);
    }

    #[test]
    fn unpublished_and_discovered_orphans_enter_delayed_gc_ledger_and_expire_after_grace_window() {
        let s1 = sample_session("s1", "hello", 10);
        let doc = json!({
            "hosts": [],
            "settings": {"theme": "dark"},
            "aiSessions": [s1.clone()],
        });
        let mut extra_orphans = BTreeMap::new();
        extra_orphans.insert("ai-blob-deadbeef-11111111.enc.json".into(), 1_000);
        let plan1 =
            build_sharded_publish_plan_with_orphans(&doc, None, &extra_orphans, 2_000).unwrap();
        let man1 = &plan1.manifest_to_upload.as_ref().unwrap().1;
        assert_eq!(
            man1.retired_objects
                .get("ai-blob-deadbeef-11111111.enc.json")
                .copied(),
            Some(1_000)
        );
        assert!(plan1.gc_candidates.is_empty());

        let mut blobs = HashMap::new();
        blobs.insert(plan1.blobs_to_upload[0].1.sha256.clone(), s1);
        let (_, state1) = reconstruct_hydrated_document(
            &plan1.vault_wire_document,
            &plan1.pointer,
            Some(&plan1.config_to_upload.as_ref().unwrap().1),
            Some(man1),
            &blobs,
        )
        .unwrap();

        let plan2 = build_sharded_publish_plan(
            &doc,
            Some(&state1),
            1_000 + ORPHAN_OBJECT_GRACE_MS + 1,
        )
        .unwrap();
        assert!(plan2
            .gc_candidates
            .contains(&"ai-blob-deadbeef-11111111.enc.json".to_owned()));

        // Even if the currently referenced manifest key somehow remained in extra_retired_objects
        // past the grace window (e.g. after an unacknowledged initial commit), it must NEVER be
        // retired or scheduled for GC while still selected.
        let plan_clean = build_sharded_publish_plan(&doc, None, 2_000).unwrap();
        let mut blobs_clean = HashMap::new();
        blobs_clean.insert(plan_clean.blobs_to_upload[0].1.sha256.clone(), blobs.remove(&plan1.blobs_to_upload[0].1.sha256).unwrap());
        let (_, state_clean) = reconstruct_hydrated_document(
            &plan_clean.vault_wire_document,
            &plan_clean.pointer,
            Some(&plan_clean.config_to_upload.as_ref().unwrap().1),
            Some(&plan_clean.manifest_to_upload.as_ref().unwrap().1),
            &blobs_clean,
        )
        .unwrap();
        let live_manifest_key = state_clean.manifest_key.clone().unwrap();
        let mut stale_live_manifest = BTreeMap::new();
        stale_live_manifest.insert(live_manifest_key.clone(), 1_000);
        let plan_safe = build_sharded_publish_plan_with_orphans(
            &doc,
            Some(&state_clean),
            &stale_live_manifest,
            1_000 + ORPHAN_OBJECT_GRACE_MS + 10_000,
        )
        .unwrap();
        assert!(plan_safe.manifest_to_upload.is_none());
        assert!(!plan_safe.gc_candidates.contains(&live_manifest_key));
        assert_eq!(
            plan_safe.pointer.ai_sessions.as_ref().unwrap().manifest_key,
            live_manifest_key
        );

        // And if another orphan expires at the same time (causing a new manifest), the old live
        // manifest must be retired with `now_ms`, NOT immediately GC'd with the stale timestamp.
        let old_state1_manifest = state1.manifest_key.clone().unwrap();
        let mut stale_state1_manifest = BTreeMap::new();
        stale_state1_manifest.insert(old_state1_manifest.clone(), 1_000);
        let now_after_grace = 1_000 + ORPHAN_OBJECT_GRACE_MS + 10_000;
        let plan_rotated = build_sharded_publish_plan_with_orphans(
            &doc,
            Some(&state1),
            &stale_state1_manifest,
            now_after_grace,
        )
        .unwrap();
        assert!(!plan_rotated.gc_candidates.contains(&old_state1_manifest));
        assert_eq!(
            plan_rotated
                .manifest_to_upload
                .as_ref()
                .unwrap()
                .1
                .retired_objects
                .get(&old_state1_manifest)
                .copied(),
            Some(now_after_grace)
        );

        // When a formerly live config or blob key remained in `extra_retired_objects` with a
        // stale timestamp (>7 days old) and is now superseded by a new edit, it must NOT be
        // immediately scheduled for GC — its 7-day grace window must begin at `now_after_grace`.
        let old_cfg_key = state_clean.config_key.clone().unwrap();
        let old_blob_key = state_clean.known_blobs.values().next().unwrap().clone();
        let mut stale_live_shards = BTreeMap::new();
        stale_live_shards.insert(old_cfg_key.clone(), 1_000);
        stale_live_shards.insert(old_blob_key.clone(), 1_000);

        let mut edited_doc = doc.clone();
        edited_doc["settings"]["theme"] = json!("light");
        edited_doc["aiSessions"][0]["messages"] = json!([{"role":"user","content":"updated"}]);
        let plan_edited = build_sharded_publish_plan_with_orphans(
            &edited_doc,
            Some(&state_clean),
            &stale_live_shards,
            now_after_grace,
        )
        .unwrap();
        assert!(!plan_edited.gc_candidates.contains(&old_cfg_key));
        assert!(!plan_edited.gc_candidates.contains(&old_blob_key));
        let edited_retired = &plan_edited.manifest_to_upload.as_ref().unwrap().1.retired_objects;
        assert_eq!(edited_retired.get(&old_cfg_key).copied(), Some(now_after_grace));
        assert_eq!(edited_retired.get(&old_blob_key).copied(), Some(now_after_grace));
    }
}
