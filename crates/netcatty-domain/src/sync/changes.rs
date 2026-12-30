use super::*;

pub(super) fn extract_entity_map(payload: &SyncPayload, entity_type: CloudSyncPayloadEntityKey) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    match entity_type {
        CloudSyncPayloadEntityKey::Hosts => {
            for item in &payload.hosts {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::Keys => {
            for item in &payload.keys {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::Identities => {
            for item in &payload.identities {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::ProxyProfiles => {
            for item in &payload.proxy_profiles {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::Snippets => {
            for item in &payload.snippets {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::CustomGroups => {
            for item in &payload.custom_groups {
                map.insert(item.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::SnippetPackages => {
            for item in &payload.snippet_packages {
                map.insert(item.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::Notes => {
            for item in &payload.notes {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::NoteGroups => {
            for item in &payload.note_groups {
                map.insert(item.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::PortForwardingRules => {
            for item in &payload.port_forwarding_rules {
                map.insert(item.id.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::BrowserBookmarks => {
            if let Some(items) = &payload.browser_bookmarks {
                for item in items {
                    map.insert(item.id.clone(), serialize_fingerprint(item));
                }
            }
        }
        CloudSyncPayloadEntityKey::GroupConfigs => {
            for item in &payload.group_configs {
                map.insert(item.path.clone(), serialize_fingerprint(item));
            }
        }
        CloudSyncPayloadEntityKey::MonitorPanels => {
            if let Some(items) = &payload.monitor_panels {
                for item in items {
                    if let Some(id) = item.get("id").and_then(Value::as_str) {
                        map.insert(id.to_string(), json_fingerprint(item));
                    }
                }
            }
        }
        CloudSyncPayloadEntityKey::AiSessions => {
            if let Some(items) = &payload.ai_sessions {
                for item in items {
                    if let Some(id) = item.get("id").and_then(Value::as_str) {
                        map.insert(id.to_string(), json_fingerprint(item));
                    }
                }
            }
        }
    }
    map
}

pub(super) fn entity_map_with_legacy_fallback(
    payload: &SyncPayload,
    entity_type: CloudSyncPayloadEntityKey,
    base: Option<&SyncPayload>,
) -> BTreeMap<String, String> {
    if let Some(base_payload) = base {
        if RELIABILITY_OPTIONAL_KEYS.contains(&entity_type) && payload.is_optional_omitted(entity_type) {
            return extract_entity_map(base_payload, entity_type);
        }
    }
    extract_entity_map(payload, entity_type)
}

pub(super) fn settings_fingerprint(payload: &SyncPayload) -> Option<String> {
    if let Some(raw) = &payload.raw_settings_json {
        return Some(json_fingerprint(raw));
    }
    payload.settings.as_ref().map(serialize_fingerprint)
}

/// Summarize added/modified/deleted counts and conflicts between `base`, `local`, and optional `remote`
/// (`domain/syncReliability.ts:summarizeSyncChanges`).
pub fn summarize_sync_changes(
    base: Option<&SyncPayload>,
    local: &SyncPayload,
    remote: Option<&SyncPayload>,
) -> SyncChangeSummary {
    let empty_base = SyncPayload::default();
    let reference = with_hosts_sanitized_for_sync(base.unwrap_or(&empty_base));
    let local_payload = with_hosts_sanitized_for_sync(local);
    let remote_payload = remote.map(with_hosts_sanitized_for_sync);

    let mut summary = SyncChangeSummary::default();

    for entity_type in CLOUD_SYNC_PAYLOAD_ENTITY_KEYS {
        let base_map = extract_entity_map(&reference, entity_type);
        let local_map = entity_map_with_legacy_fallback(&local_payload, entity_type, Some(&reference));
        let remote_map = remote_payload
            .as_ref()
            .map(|r| entity_map_with_legacy_fallback(r, entity_type, Some(&reference)));

        let mut all_ids = BTreeSet::new();
        for k in base_map.keys() {
            all_ids.insert(k.clone());
        }
        for k in local_map.keys() {
            all_ids.insert(k.clone());
        }
        if let Some(ref rmap) = remote_map {
            for k in rmap.keys() {
                all_ids.insert(k.clone());
            }
        }

        let change_key = SyncChangeEntityKey::from(entity_type);
        for id in all_ids {
            let b_fp = base_map.get(&id);
            let l_fp = local_map.get(&id);
            let r_fp = remote_map.as_ref().and_then(|m| m.get(&id));

            let local_added = b_fp.is_none() && l_fp.is_some();
            let local_deleted = b_fp.is_some() && l_fp.is_none();
            let local_modified = matches!((b_fp, l_fp), (Some(b), Some(l)) if b != l);

            if local_added {
                summary.has_local_changes = true;
                summary.by_entity.entry(change_key).or_default().added.local += 1;
            }
            if local_deleted {
                summary.has_local_changes = true;
                summary.by_entity.entry(change_key).or_default().deleted.local += 1;
            }
            if local_modified {
                summary.has_local_changes = true;
                summary.by_entity.entry(change_key).or_default().modified.local += 1;
            }

            if remote_map.is_none() {
                continue;
            }

            let remote_added = b_fp.is_none() && r_fp.is_some();
            let remote_deleted = b_fp.is_some() && r_fp.is_none();
            let remote_modified = matches!((b_fp, r_fp), (Some(b), Some(r)) if b != r);

            if remote_added {
                summary.has_remote_changes = true;
                summary.by_entity.entry(change_key).or_default().added.remote += 1;
            }
            if remote_deleted {
                summary.has_remote_changes = true;
                summary.by_entity.entry(change_key).or_default().deleted.remote += 1;
            }
            if remote_modified {
                summary.has_remote_changes = true;
                summary.by_entity.entry(change_key).or_default().modified.remote += 1;
            }

            if local_added && remote_added && l_fp != r_fp {
                summary.has_conflicts = true;
                summary.conflicts.push(SyncConflictDetail {
                    entity_type: change_key,
                    id: Some(id),
                    kind: SyncConflictKind::BothAdded,
                });
            } else if local_modified && remote_modified && l_fp != r_fp {
                summary.has_conflicts = true;
                summary.conflicts.push(SyncConflictDetail {
                    entity_type: change_key,
                    id: Some(id),
                    kind: SyncConflictKind::BothModified,
                });
            } else if local_deleted && remote_modified {
                summary.has_conflicts = true;
                summary.conflicts.push(SyncConflictDetail {
                    entity_type: change_key,
                    id: Some(id),
                    kind: SyncConflictKind::LocalDeletedRemoteModified,
                });
            } else if remote_deleted && local_modified {
                summary.has_conflicts = true;
                summary.conflicts.push(SyncConflictDetail {
                    entity_type: change_key,
                    id: Some(id),
                    kind: SyncConflictKind::RemoteDeletedLocalModified,
                });
            }
        }
    }

    // Settings changes
    let base_s = settings_fingerprint(&reference);
    let local_s = settings_fingerprint(&local_payload);
    let remote_s = remote_payload.as_ref().map(settings_fingerprint);

    let local_changed = local_s != base_s;
    let remote_changed = remote_s.as_ref().is_some_and(|rs| rs != &base_s);

    if local_changed {
        summary.has_local_changes = true;
        summary
            .by_entity
            .entry(SyncChangeEntityKey::Settings)
            .or_default()
            .modified
            .local += 1;
    }
    if remote_changed {
        summary.has_remote_changes = true;
        summary
            .by_entity
            .entry(SyncChangeEntityKey::Settings)
            .or_default()
            .modified
            .remote += 1;
    }
    if local_changed && remote_changed && remote_s.as_ref().is_some_and(|rs| rs != &local_s) {
        summary.has_conflicts = true;
        summary.conflicts.push(SyncConflictDetail {
            entity_type: SyncChangeEntityKey::Settings,
            id: None,
            kind: SyncConflictKind::BothModified,
        });
    }

    summary
}

/// Collect explicit deletion records between `base` and `current` across all 14 cloud collections
/// (`domain/syncReliability.ts:collectSyncDeletions`).
pub fn collect_sync_deletions(
    base: Option<&SyncPayload>,
    current: &SyncPayload,
    deleted_at: TimestampMs,
    device_id: Option<&str>,
) -> Vec<SyncDeletionRecord> {
    let Some(base) = base else {
        return Vec::new();
    };
    let mut deletions = Vec::new();
    for entity_type in CLOUD_SYNC_PAYLOAD_ENTITY_KEYS {
        let base_items = extract_entity_map(base, entity_type);
        let current_items = entity_map_with_legacy_fallback(current, entity_type, Some(base));
        for id in base_items.keys() {
            if !current_items.contains_key(id) {
                deletions.push(SyncDeletionRecord {
                    entity_type,
                    id: id.clone(),
                    deleted_at,
                    device_id: device_id.map(str::to_string),
                });
            }
        }
    }
    deletions
}

pub(super) fn merge_deletion_records(
    payload: &SyncPayload,
    new_deletions: &[SyncDeletionRecord],
) -> Vec<SyncDeletionRecord> {
    let mut by_key: BTreeMap<(CloudSyncPayloadEntityKey, String), SyncDeletionRecord> =
        BTreeMap::new();
    let existing = payload
        .sync_meta
        .as_ref()
        .map(|m| m.deletions.as_slice())
        .unwrap_or(&[]);

    for record in existing.iter().chain(new_deletions.iter()) {
        let current_items = extract_entity_map(payload, record.entity_type);
        if current_items.contains_key(&record.id) {
            continue;
        }
        let key = (record.entity_type, record.id.clone());
        let replace = match by_key.get(&key) {
            None => true,
            Some(prev) => record.deleted_at >= prev.deleted_at,
        };
        if replace {
            by_key.insert(key, record.clone());
        }
    }

    let mut out: Vec<SyncDeletionRecord> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        a.entity_type
            .as_str()
            .cmp(b.entity_type.as_str())
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Attach `SyncReliabilityMeta` (change summary + carried & newly collected deletions)
/// (`domain/syncReliability.ts:withSyncReliabilityMeta`).
pub fn with_sync_reliability_meta(
    payload: &SyncPayload,
    base: Option<&SyncPayload>,
    device_id: Option<&str>,
    now: TimestampMs,
) -> SyncPayload {
    let change_summary = summarize_sync_changes(base, payload, None);
    let mut combined_deletions = base
        .and_then(|b| b.sync_meta.as_ref())
        .map(|m| m.deletions.clone())
        .unwrap_or_default();
    combined_deletions.extend(collect_sync_deletions(base, payload, now, device_id));
    let deletions = merge_deletion_records(payload, &combined_deletions);

    let meta = SyncReliabilityMeta {
        schema_version: 1,
        generated_at: now,
        device_id: device_id.map(str::to_string),
        base_synced_at: base.map(|b| b.synced_at).filter(|&ts| ts != 0),
        local_changed: change_summary.has_local_changes,
        deletions,
        change_summary,
    };

    let mut out = payload.clone();
    out.sync_meta = Some(meta);
    out
}

/// Preserve surviving deletion records across merges until entities are recreated
/// (`domain/syncReliability.ts:carryForwardSyncDeletions`).
pub fn carry_forward_sync_deletions(
    payload: &SyncPayload,
    sources: &[&SyncPayload],
    generated_at: TimestampMs,
    device_id: Option<&str>,
) -> SyncPayload {
    let source_deletions: Vec<SyncDeletionRecord> = sources
        .iter()
        .filter_map(|s| s.sync_meta.as_ref())
        .flat_map(|m| m.deletions.iter().cloned())
        .collect();

    let mut temp = payload.clone();
    temp.sync_meta = Some(SyncReliabilityMeta {
        schema_version: 1,
        generated_at,
        device_id: device_id.map(str::to_string),
        base_synced_at: None,
        local_changed: false,
        deletions: source_deletions,
        change_summary: summarize_sync_changes(None, payload, None),
    });

    let deletions = merge_deletion_records(&temp, &[]);
    if deletions.is_empty() {
        return payload.clone();
    }

    let mut out = payload.clone();
    out.sync_meta = Some(SyncReliabilityMeta {
        schema_version: 1,
        generated_at,
        device_id: device_id.map(str::to_string),
        base_synced_at: None,
        local_changed: false,
        deletions,
        change_summary: summarize_sync_changes(None, payload, None),
    });
    out
}

/// Extract the tombstoned IDs for a specific entity collection namespace
/// (`domain/syncReliability.ts:getDeletedEntityIds`).
pub fn get_deleted_entity_ids(
    payload: &SyncPayload,
    entity_type: CloudSyncPayloadEntityKey,
) -> BTreeSet<String> {
    payload
        .sync_meta
        .as_ref()
        .map(|m| {
            m.deletions
                .iter()
                .filter(|r| r.entity_type == entity_type)
                .map(|r| r.id.clone())
                .collect()
        })
        .unwrap_or_default()
}

// ============================================================================
// AI Session Sanitization & Append-Only Merge (`domain/syncMerge.ts`)
// ============================================================================

