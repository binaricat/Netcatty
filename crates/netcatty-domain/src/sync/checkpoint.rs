use super::*;

/// Origin tag preventing settings/sync echo loops (#15 #14, #2031).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationOrigin {
    pub origin_id: String,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutationEnvelope<T> {
    pub origin: MutationOrigin,
    pub content_hash: String,
    pub payload: T,
}

/// Decides whether an incoming mutation should be applied or ignored as a self-echo / stale event.
pub fn should_apply_mutation(
    local_origin_id: &str,
    last_applied_version: u64,
    last_content_hash: &str,
    incoming: &MutationOrigin,
    incoming_content_hash: &str,
) -> bool {
    if incoming.origin_id == local_origin_id {
        return false;
    }
    if incoming.version <= last_applied_version && incoming_content_hash == last_content_hash {
        return false;
    }
    incoming_content_hash != last_content_hash
}

/// Recursively sort all JSON object keys deterministically.
pub fn canonicalize_json(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted = Map::new();
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            for (k, v) in entries {
                sorted.insert(k, canonicalize_json(v));
            }
            Value::Object(sorted)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(canonicalize_json).collect()),
        other => other,
    }
}

/// Deterministic key-sorted JSON fingerprint string (`domain/syncMerge.ts:fingerprint`).
pub fn json_fingerprint(value: &Value) -> String {
    let canonical = canonicalize_json(value.clone());
    serde_json::to_string(&canonical).unwrap_or_default()
}

pub(super) fn serialize_fingerprint<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(v) => json_fingerprint(&v),
        Err(_) => String::new(),
    }
}

/// Compute a deterministic SHA-256 hex digest of a `SyncPayload`, stripping volatile
/// fields (`syncedAt`, `Host.lastConnectedAt`, `PortForwardRule.{status,error,lastUsedAt}`,
/// `knownHosts`, `remoteDesktopCerts`, `syncMeta`) and sorting object keys recursively (#3519, #2629).
pub fn canonical_payload_hash(payload: &SyncPayload) -> Result<String, DomainError> {
    let mut sanitized = with_hosts_sanitized_for_sync(payload);
    for host in &mut sanitized.hosts {
        host.fill_legacy_ssh_input_compatibility();
    }
    sanitized.synced_at = 0;
    sanitized.known_hosts.clear();
    sanitized.remote_desktop_certs.clear();
    sanitized.sync_meta = None;
    for rule in &mut sanitized.port_forwarding_rules {
        rule.status = crate::models::PortForwardStatus::Inactive;
        rule.error = None;
        rule.last_used_at = None;
    }
    let val = serde_json::to_value(&sanitized)
        .map_err(|e| DomainError::Validation(format!("hash serialize failed: {e}")))?;
    let canonical = canonicalize_json(val);
    let bytes = serde_json::to_vec(&canonical)
        .map_err(|e| DomainError::Validation(format!("canonical json encode failed: {e}")))?;
    let digest = Sha256::digest(&bytes);
    Ok(hex_lower(&digest))
}

/// Returns `Some(next_version)` only when the canonical content hash actually changed (#15 #14).
pub fn next_revision_if_changed(
    current_version: u64,
    previous_hash: Option<&str>,
    candidate: &SyncPayload,
) -> Result<Option<(u64, String)>, DomainError> {
    let new_hash = canonical_payload_hash(candidate)?;
    if previous_hash == Some(new_hash.as_str()) {
        return Ok(None);
    }
    Ok(Some((current_version + 1, new_hash)))
}

// ============================================================================
// Sync Strategy (`domain/syncStrategy.ts`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloudSyncStrategy {
    #[default]
    SmartMerge,
    SmartMergePreserve,
    PreferCloud,
    PreferLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloudSyncConflictAction {
    SmartMerge,
    DownloadRemote,
    UploadLocal,
}

pub const DEFAULT_CLOUD_SYNC_STRATEGY: CloudSyncStrategy = CloudSyncStrategy::SmartMerge;

/// Validate a string strategy name and fall back to `DEFAULT_CLOUD_SYNC_STRATEGY` (`smartMerge`).
pub fn normalize_cloud_sync_strategy(value: Option<&str>) -> CloudSyncStrategy {
    match value {
        Some("smartMerge") => CloudSyncStrategy::SmartMerge,
        Some("smartMergePreserve") => CloudSyncStrategy::SmartMergePreserve,
        Some("preferCloud") => CloudSyncStrategy::PreferCloud,
        Some("preferLocal") => CloudSyncStrategy::PreferLocal,
        _ => DEFAULT_CLOUD_SYNC_STRATEGY,
    }
}

/// True when the strategy merges with non-destructive (keep-all) semantics.
pub fn is_preserve_deletions_strategy(strategy: CloudSyncStrategy) -> bool {
    strategy == CloudSyncStrategy::SmartMergePreserve
}

/// Decide the conflict action given strategy and remote conflict state.
pub fn resolve_cloud_sync_conflict_action(
    strategy: CloudSyncStrategy,
    has_conflict: bool,
    has_remote_file: bool,
) -> CloudSyncConflictAction {
    if !has_conflict || !has_remote_file {
        return CloudSyncConflictAction::UploadLocal;
    }
    match strategy {
        CloudSyncStrategy::PreferCloud => CloudSyncConflictAction::DownloadRemote,
        CloudSyncStrategy::PreferLocal => CloudSyncConflictAction::UploadLocal,
        CloudSyncStrategy::SmartMerge | CloudSyncStrategy::SmartMergePreserve => {
            CloudSyncConflictAction::SmartMerge
        }
    }
}

// ============================================================================
// Shrink Detection Guard (`domain/syncGuards.ts`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShrinkReason {
    BulkShrink,
    LargeShrink,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShrinkFinding {
    pub suspicious: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ShrinkReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_type: Option<CloudSyncPayloadEntityKey>,
    pub base_count: usize,
    pub outgoing_count: usize,
    pub lost: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_remote: bool,
}

impl ShrinkFinding {
    pub const fn safe() -> Self {
        Self {
            suspicious: false,
            reason: None,
            entity_type: None,
            base_count: 0,
            outgoing_count: 0,
            lost: 0,
            via_remote: false,
        }
    }
}

/// Count-only guard for collections merged independently of the vault.
pub fn collection_shrink_reason(base_count: usize, outgoing_count: usize) -> Option<ShrinkReason> {
    let lost = base_count.saturating_sub(outgoing_count);
    if lost >= LARGE_SHRINK_ABSOLUTE {
        Some(ShrinkReason::LargeShrink)
    } else if lost >= BULK_SHRINK_MIN_ABSOLUTE
        && (lost as f64 / base_count as f64) >= BULK_SHRINK_RATIO
    {
        Some(ShrinkReason::BulkShrink)
    } else {
        None
    }
}

/// Detect suspicious outgoing collection shrink matching `../netcatty/domain/syncGuards.ts`
/// exactly across all 14 `CLOUD_SYNC_PAYLOAD_ENTITY_KEYS` (excluding device-local `knownHosts`).
pub fn detect_suspicious_shrink(
    outgoing: &SyncPayload,
    base: Option<&SyncPayload>,
    remote: Option<&SyncPayload>,
) -> ShrinkFinding {
    let (reference, via_remote) = match (base, remote) {
        (Some(b), _) => (b, false),
        (None, Some(r)) => (r, true),
        (None, None) => return ShrinkFinding::safe(),
    };

    for entity_type in CLOUD_SYNC_PAYLOAD_ENTITY_KEYS {
        let base_count = reference.cloud_entity_count(entity_type);
        let outgoing_count = outgoing.cloud_entity_count(entity_type);
        if outgoing_count >= base_count {
            continue;
        }
        let lost = base_count - outgoing_count;

        // Specific `groupConfigs` hydration-race guard (#2757):
        // Flag wiping `groupConfigs` to 0 ONLY when at least one other checked entity remains non-empty.
        if entity_type == CloudSyncPayloadEntityKey::GroupConfigs
            && outgoing_count == 0
            && base_count > 0
            && CLOUD_SYNC_PAYLOAD_ENTITY_KEYS
                .iter()
                .any(|&other| other != entity_type && outgoing.cloud_entity_count(other) > 0)
        {
            return ShrinkFinding {
                suspicious: true,
                reason: Some(if lost >= LARGE_SHRINK_ABSOLUTE {
                    ShrinkReason::LargeShrink
                } else {
                    ShrinkReason::BulkShrink
                }),
                entity_type: Some(entity_type),
                base_count,
                outgoing_count,
                lost,
                via_remote,
            };
        }

        if let Some(reason) = collection_shrink_reason(base_count, outgoing_count) {
            return ShrinkFinding {
                suspicious: true,
                reason: Some(reason),
                entity_type: Some(entity_type),
                base_count,
                outgoing_count,
                lost,
                via_remote,
            };
        }
    }

    ShrinkFinding::safe()
}

// ============================================================================
// Pre-Apply Encrypted Gzip Recovery Checkpoints (#4677)
// ============================================================================

/// Mandatory gzip + AES-256-GCM encrypted pre-apply recovery checkpoint (#15 #1, #4677).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCheckpoint {
    pub created_at: TimestampMs,
    pub content_hash: String,
    pub encrypted_gzip_blob: Vec<u8>,
}

/// Create an encrypted gzip checkpoint of the current local payload before applying remote state.
pub fn create_recovery_checkpoint(
    local: &SyncPayload,
    master_key: &[u8; 32],
    now_ms: TimestampMs,
) -> Result<RecoveryCheckpoint, DomainError> {
    let content_hash = canonical_payload_hash(local)?;
    let raw_json = serde_json::to_vec(local)
        .map_err(|e| DomainError::Crypto(format!("serialize checkpoint: {e}")))?;
    let encrypted_gzip_blob = WebCryptoCompatibleCrypto::encrypt_gzip_blob(&raw_json, master_key)?;
    Ok(RecoveryCheckpoint {
        created_at: now_ms,
        content_hash,
        encrypted_gzip_blob,
    })
}

/// Decrypt and restore a recovery checkpoint back into a `SyncPayload`.
pub fn restore_recovery_checkpoint(
    checkpoint: &RecoveryCheckpoint,
    master_key: &[u8; 32],
) -> Result<SyncPayload, DomainError> {
    let raw_json =
        WebCryptoCompatibleCrypto::decrypt_gzip_blob(&checkpoint.encrypted_gzip_blob, master_key)?;
    serde_json::from_slice(&raw_json)
        .map_err(|e| DomainError::Crypto(format!("invalid checkpoint JSON: {e}")))
}

/// Apply a remote payload ONLY if a valid recovery checkpoint was created first (#4677).
pub fn apply_remote_with_checkpoint(
    local: &SyncPayload,
    remote: &SyncPayload,
    checkpoint: Option<&RecoveryCheckpoint>,
) -> Result<SyncPayload, DomainError> {
    let Some(cp) = checkpoint else {
        return Err(DomainError::SyncBlocked(
            "cannot apply remote sync without a pre-apply recovery checkpoint".into(),
        ));
    };
    let local_hash = canonical_payload_hash(local)?;
    if cp.content_hash != local_hash || cp.encrypted_gzip_blob.is_empty() {
        return Err(DomainError::SyncBlocked(
            "recovery checkpoint does not match current local vault state".into(),
        ));
    }
    Ok(remote.clone())
}

// ============================================================================
// Sync Reliability Metadata (`domain/syncReliability.ts`)
// ============================================================================

