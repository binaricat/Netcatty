use super::*;

/// Full three-way merge of sync payloads matching `../netcatty/domain/syncMerge.ts:mergeSyncPayloads`.
pub fn merge_sync_payloads(
    base: Option<&SyncPayload>,
    local: &SyncPayload,
    remote: &SyncPayload,
    options: MergeSyncPayloadsOptions,
) -> MergeResult {
    let empty_base = SyncPayload::default();
    let b = base.unwrap_or(&empty_base);
    let merge_opts = EntityMergeOptions {
        preserve_deletions: options.preserve_deletions,
        merge_fields: false,
        delete_wins: false,
    };

    let get_tombstones = |entity_type: CloudSyncPayloadEntityKey| {
        (
            get_deleted_entity_ids(local, entity_type),
            get_deleted_entity_ids(remote, entity_type),
        )
    };

    // 1. Hosts — strip lastConnectedAt on ALL three sides before diffing (#2629)
    let b_hosts = sanitize_hosts_for_sync(&b.hosts);
    let l_hosts = sanitize_hosts_for_sync(&local.hosts);
    let r_hosts = sanitize_hosts_for_sync(&remote.hosts);
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::Hosts);
    let hosts = merge_entity_arrays(
        &b_hosts,
        &l_hosts,
        &r_hosts,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |h| h.id.as_str(),
    );

    // 2. Keys
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::Keys);
    let keys = merge_entity_arrays(
        &b.keys,
        &local.keys,
        &remote.keys,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |k| k.id.as_str(),
    );

    // 3. Identities (optional)
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::Identities);
    let identities = merge_entity_arrays(
        &b.identities,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::Identities,
            &local.identities,
            &b.identities,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::Identities,
            &remote.identities,
            &b.identities,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |i| i.id.as_str(),
    );

    // 4. Proxy profiles (optional)
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::ProxyProfiles);
    let proxy_profiles = merge_entity_arrays(
        &b.proxy_profiles,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::ProxyProfiles,
            &local.proxy_profiles,
            &b.proxy_profiles,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::ProxyProfiles,
            &remote.proxy_profiles,
            &b.proxy_profiles,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |p| p.id.as_str(),
    );

    // 5. Snippets
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::Snippets);
    let snippets = merge_entity_arrays(
        &b.snippets,
        &local.snippets,
        &remote.snippets,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |s| s.id.as_str(),
    );

    // 6. Monitor panels (optional, mergeFields: true, deleteWins: true)
    let b_panels = b.monitor_panels.as_deref().unwrap_or(&[]);
    let l_panels = local.monitor_panels.as_deref().unwrap_or(b_panels);
    let r_panels = remote.monitor_panels.as_deref().unwrap_or(b_panels);
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::MonitorPanels);
    let monitor_panels = merge_value_entity_arrays(
        b_panels,
        l_panels,
        r_panels,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        EntityMergeOptions {
            preserve_deletions: options.preserve_deletions,
            merge_fields: true,
            delete_wins: true,
        },
    );

    // 7. Notes (optional)
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::Notes);
    let notes = merge_entity_arrays(
        &b.notes,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::Notes,
            &local.notes,
            &b.notes,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::Notes,
            &remote.notes,
            &b.notes,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |n| n.id.as_str(),
    );

    // 8. Port forwarding rules (optional)
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::PortForwardingRules);
    let port_forwarding_rules = merge_entity_arrays(
        &b.port_forwarding_rules,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::PortForwardingRules,
            &local.port_forwarding_rules,
            &b.port_forwarding_rules,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::PortForwardingRules,
            &remote.port_forwarding_rules,
            &b.port_forwarding_rules,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |r| r.id.as_str(),
    );

    // 9. Browser bookmarks (optional)
    let b_bms = b.browser_bookmarks.as_deref().unwrap_or(&[]);
    let l_bms = local.browser_bookmarks.as_deref().unwrap_or(b_bms);
    let r_bms = remote.browser_bookmarks.as_deref().unwrap_or(b_bms);
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::BrowserBookmarks);
    let browser_bookmarks = merge_entity_arrays(
        b_bms,
        l_bms,
        r_bms,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |bm| bm.id.as_str(),
    );

    // 10. Group configs (keyed by path, optional)
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::GroupConfigs);
    let group_configs_res = merge_entity_arrays(
        &b.group_configs,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::GroupConfigs,
            &local.group_configs,
            &b.group_configs,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::GroupConfigs,
            &remote.group_configs,
            &b.group_configs,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
        |gc| gc.path.as_str(),
    );

    // 11. AI sessions (optional, append-only messages)
    let b_ai = b.ai_sessions.as_deref().unwrap_or(&[]);
    let l_ai = local.ai_sessions.as_deref().unwrap_or(b_ai);
    let r_ai = remote.ai_sessions.as_deref().unwrap_or(b_ai);
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::AiSessions);
    let ai_sessions = merge_ai_session_arrays(
        b_ai,
        l_ai,
        r_ai,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
    );

    // Aggregate stats
    let mut summary = MergeSummary::default();
    let accumulate = |sum: &mut MergeSummary,
                      added: SideCounts,
                      deleted: SideCounts,
                      modified: SideCounts,
                      conflicts: usize| {
        sum.added.local += added.local;
        sum.added.remote += added.remote;
        sum.deleted.local += deleted.local;
        sum.deleted.remote += deleted.remote;
        sum.modified_local += modified.local;
        sum.modified_remote += modified.remote;
        sum.modified_conflicts += conflicts;
    };
    accumulate(&mut summary, hosts.added, hosts.deleted, hosts.modified, hosts.conflicts);
    accumulate(&mut summary, keys.added, keys.deleted, keys.modified, keys.conflicts);
    accumulate(&mut summary, identities.added, identities.deleted, identities.modified, identities.conflicts);
    accumulate(&mut summary, proxy_profiles.added, proxy_profiles.deleted, proxy_profiles.modified, proxy_profiles.conflicts);
    accumulate(&mut summary, snippets.added, snippets.deleted, snippets.modified, snippets.conflicts);
    accumulate(&mut summary, monitor_panels.added, monitor_panels.deleted, monitor_panels.modified, monitor_panels.conflicts);
    accumulate(&mut summary, notes.added, notes.deleted, notes.modified, notes.conflicts);
    accumulate(&mut summary, port_forwarding_rules.added, port_forwarding_rules.deleted, port_forwarding_rules.modified, port_forwarding_rules.conflicts);
    accumulate(&mut summary, browser_bookmarks.added, browser_bookmarks.deleted, browser_bookmarks.modified, browser_bookmarks.conflicts);
    accumulate(&mut summary, group_configs_res.added, group_configs_res.deleted, group_configs_res.modified, group_configs_res.conflicts);
    accumulate(&mut summary, ai_sessions.added, ai_sessions.deleted, ai_sessions.modified, ai_sessions.conflicts);

    // String arrays
    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::CustomGroups);
    let mut custom_groups = merge_string_arrays(
        &b.custom_groups,
        &local.custom_groups,
        &remote.custom_groups,
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
    );

    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::SnippetPackages);
    let snippet_packages = merge_string_arrays(
        &b.snippet_packages,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::SnippetPackages,
            &local.snippet_packages,
            &b.snippet_packages,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::SnippetPackages,
            &remote.snippet_packages,
            &b.snippet_packages,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
    );

    let (lt, rt) = get_tombstones(CloudSyncPayloadEntityKey::NoteGroups);
    let note_groups = merge_string_arrays(
        &b.note_groups,
        entity_slice_with_legacy(
            local,
            CloudSyncPayloadEntityKey::NoteGroups,
            &local.note_groups,
            &b.note_groups,
        ),
        entity_slice_with_legacy(
            remote,
            CloudSyncPayloadEntityKey::NoteGroups,
            &remote.note_groups,
            &b.note_groups,
        ),
        Some(SideTombstones {
            local: &lt,
            remote: &rt,
        }),
        merge_opts,
    );

    // Settings deep 3-way merge
    let b_settings = settings_to_value(b);
    let l_settings = settings_to_value(local);
    let r_settings = settings_to_value(remote);
    let merged_settings_json = merge_settings_json(
        b_settings.as_ref(),
        l_settings.as_ref(),
        r_settings.as_ref(),
        base.is_none(),
    );
    let merged_settings: Option<AppSettings> = merged_settings_json
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let mut group_configs: Vec<GroupConfig> = group_configs_res.merged;

    // #4344 occupied-group preservation:
    // If local hosts win while independent group merge deleted their path, restore
    // occupied customGroups paths + ancestors and their removed groupConfigs defaults.
    let mut restored_group_paths: BTreeSet<String> = BTreeSet::new();
    for path in local
        .custom_groups
        .iter()
        .chain(remote.custom_groups.iter())
    {
        if !custom_groups.contains(path)
            && hosts.merged.iter().any(|host| {
                host.group.as_deref().is_some_and(|g| {
                    g == path.as_str() || g.starts_with(&format!("{path}/"))
                })
            })
        {
            if restored_group_paths.insert(path.clone()) {
                custom_groups.push(path.clone());
            }
        }
    }
    let mut config_paths: BTreeSet<String> =
        group_configs.iter().map(|c| c.path.clone()).collect();
    for cfg in local
        .group_configs
        .iter()
        .chain(remote.group_configs.iter())
    {
        if restored_group_paths.contains(&cfg.path) && config_paths.insert(cfg.path.clone()) {
            group_configs.push(cfg.clone());
        }
    }

    // Plugin sidecars three-way merge
    let base_has_sidecars = b.plugin_sidecars.is_some();
    let local_has_sidecars = local.plugin_sidecars.is_some();
    let remote_has_sidecars = remote.plugin_sidecars.is_some();
    let base_sidecars = b
        .plugin_sidecars
        .as_ref()
        .map(|s| s.entries.as_slice())
        .unwrap_or(&[]);
    let local_sidecars = if local_has_sidecars {
        local
            .plugin_sidecars
            .as_ref()
            .map(|s| s.entries.as_slice())
            .unwrap_or(&[])
    } else {
        base_sidecars
    };
    let remote_sidecars = if remote_has_sidecars {
        remote
            .plugin_sidecars
            .as_ref()
            .map(|s| s.entries.as_slice())
            .unwrap_or(&[])
    } else {
        base_sidecars
    };
    let merged_sidecar_entries = merge_plugin_sync_sidecars_three_way(
        base_sidecars,
        local_sidecars,
        remote_sidecars,
        PluginSidecarMergeStrategy::Smart,
    );
    let any_side_had_sidecars = base_has_sidecars || local_has_sidecars || remote_has_sidecars;
    let plugin_sidecars = if !merged_sidecar_entries.is_empty() || any_side_had_sidecars {
        Some(PluginSyncSidecarBundle {
            version: 1,
            entries: merged_sidecar_entries,
        })
    } else {
        None
    };

    let any_side_had_ai = base.and_then(|x| x.ai_sessions.as_ref()).is_some()
        || local.ai_sessions.is_some()
        || remote.ai_sessions.is_some();

    let now_ms = chrono::Utc::now().timestamp_millis();
    let mut raw_payload = SyncPayload {
        hosts: hosts.merged,
        keys: keys.merged,
        identities: identities.merged,
        proxy_profiles: proxy_profiles.merged,
        snippets: snippets.merged,
        custom_groups,
        snippet_packages,
        notes: notes.merged,
        note_groups,
        monitor_panels: Some(monitor_panels.merged),
        group_configs,
        port_forwarding_rules: port_forwarding_rules.merged,
        ai_sessions: if any_side_had_ai {
            Some(ai_sessions.merged)
        } else {
            None
        },
        browser_bookmarks: Some(browser_bookmarks.merged),
        // Cloud sync NEVER carries device-local knownHosts or remoteDesktopCerts forward!
        known_hosts: Vec::new(),
        remote_desktop_certs: Vec::new(),
        settings: merged_settings,
        plugin_sidecars,
        synced_at: now_ms,
        sync_meta: None,
        convergent_sync: None,
        omitted_optional_fields: BTreeSet::new(),
        raw_settings_json: merged_settings_json,
        extras: BTreeMap::new(),
    };

    // Preserve unknown top-level extras
    for (k, v) in &remote.extras {
        raw_payload.extras.insert(k.clone(), v.clone());
    }
    for (k, v) in &local.extras {
        if local.synced_at >= remote.synced_at || !raw_payload.extras.contains_key(k) {
            raw_payload.extras.insert(k.clone(), v.clone());
        }
    }

    let payload = carry_forward_sync_deletions(&raw_payload, &[local, remote], now_ms, None);

    MergeResult {
        payload,
        had_conflicts: summary.modified_conflicts > 0,
        summary,
    }
}

/// Legacy flat tombstone map retained for compatibility with callers passing a `TombstoneMap`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TombstoneMap {
    #[serde(default)]
    pub deleted_at: BTreeMap<EntityId, TimestampMs>,
}

impl TombstoneMap {
    pub fn mark_deleted(&mut self, id: impl Into<EntityId>, ts: TimestampMs) {
        let id = id.into();
        let entry = self.deleted_at.entry(id).or_insert(ts);
        if ts > *entry {
            *entry = ts;
        }
    }

    pub fn is_tombstoned(&self, id: &str) -> bool {
        self.deleted_at.contains_key(id)
    }
}

/// Compatibility wrapper around `merge_sync_payloads` that also applies any legacy `TombstoneMap` entries.
pub fn three_way_merge(
    base: Option<&SyncPayload>,
    local: &SyncPayload,
    remote: &SyncPayload,
    tombstones: &TombstoneMap,
) -> SyncPayload {
    let mut local_adj = local.clone();
    let mut remote_adj = remote.clone();
    if !tombstones.deleted_at.is_empty() {
        local_adj.hosts.retain(|h| !tombstones.is_tombstoned(&h.id));
        remote_adj.hosts.retain(|h| !tombstones.is_tombstoned(&h.id));
        local_adj.keys.retain(|k| !tombstones.is_tombstoned(&k.id));
        remote_adj.keys.retain(|k| !tombstones.is_tombstoned(&k.id));
        local_adj
            .identities
            .retain(|i| !tombstones.is_tombstoned(&i.id));
        remote_adj
            .identities
            .retain(|i| !tombstones.is_tombstoned(&i.id));
        local_adj
            .proxy_profiles
            .retain(|p| !tombstones.is_tombstoned(&p.id));
        remote_adj
            .proxy_profiles
            .retain(|p| !tombstones.is_tombstoned(&p.id));
        local_adj
            .snippets
            .retain(|s| !tombstones.is_tombstoned(&s.id));
        remote_adj
            .snippets
            .retain(|s| !tombstones.is_tombstoned(&s.id));
        local_adj.notes.retain(|n| !tombstones.is_tombstoned(&n.id));
        remote_adj.notes.retain(|n| !tombstones.is_tombstoned(&n.id));
        local_adj
            .group_configs
            .retain(|g| !tombstones.is_tombstoned(&g.path));
        remote_adj
            .group_configs
            .retain(|g| !tombstones.is_tombstoned(&g.path));
        local_adj
            .port_forwarding_rules
            .retain(|r| !tombstones.is_tombstoned(&r.id));
        remote_adj
            .port_forwarding_rules
            .retain(|r| !tombstones.is_tombstoned(&r.id));
    }
    merge_sync_payloads(base, &local_adj, &remote_adj, MergeSyncPayloadsOptions::default()).payload
}

pub(super) fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

// ============================================================================
// SyncedFile Signature & Remote Anchor Decision
// (`infrastructure/services/syncSignature.js` & `syncAnchorDecision.js`)
// ============================================================================

/// Compute canonical `v3:<sorted-meta-json>|len=<N>|sha256=<64-hex>` signature for a `SyncedFile`
/// (`infrastructure/services/syncSignature.js:93-130`).
/// Returns `None` when `synced_file` is `None`.
pub fn create_synced_file_signature(
    synced_file: Option<&crate::models::SyncedFile>,
) -> Option<String> {
    let file = synced_file?;
    let meta_val = serde_json::to_value(&file.meta).ok()?;
    let Value::Object(meta_map) = meta_val else {
        return None;
    };
    create_synced_file_signature_from_parts(&meta_map, Some(file.payload.as_str()))
}

/// Lower-level signature helper supporting raw JSON meta maps and optional/non-string payloads
/// (`syncSignature.test.mjs:131-159`).
pub fn create_synced_file_signature_from_parts(
    meta: &Map<String, Value>,
    payload: Option<&str>,
) -> Option<String> {
    let mut keys: Vec<&String> = meta.keys().collect();
    keys.sort();
    let mut canonical = Map::new();
    for key in keys {
        let val = meta.get(key).cloned().unwrap_or(Value::Null);
        canonical.insert(key.clone(), val);
    }
    let meta_serialized = serde_json::to_string(&Value::Object(canonical)).ok()?;
    let payload_str = payload.unwrap_or("");
    let payload_len = payload_str.len();
    let payload_hash = if payload_str.is_empty() {
        "empty".to_string()
    } else {
        hex_lower(&Sha256::digest(payload_str.as_bytes()))
    };
    Some(format!(
        "v3:{meta_serialized}|len={payload_len}|sha256={payload_hash}"
    ))
}

/// Persisted remote observation anchor (`syncAnchorDecision.js:29`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteAnchor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<String>,
}

/// Exact reason codes returned by `decideRemoteChanged` (`syncAnchorDecision.js:34-73`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteChangeReason {
    NoAnchorNoRemote,
    UnreadableRemote,
    NoAnchorRemoteHasData,
    ResourceIdChanged,
    SignatureMismatch,
    AnchorMatches,
}

impl RemoteChangeReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NoAnchorNoRemote => "no-anchor-no-remote",
            Self::UnreadableRemote => "unreadable-remote",
            Self::NoAnchorRemoteHasData => "no-anchor-remote-has-data",
            Self::ResourceIdChanged => "resource-id-changed",
            Self::SignatureMismatch => "signature-mismatch",
            Self::AnchorMatches => "anchor-matches",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteChangeDecision {
    pub remote_changed: bool,
    pub reason: RemoteChangeReason,
}

/// Pure "has the remote changed since we last saw it?" decision (`syncAnchorDecision.js:34-73`).
pub fn decide_remote_changed(
    current_signature: Option<&str>,
    current_resource_id: Option<&str>,
    anchor: Option<&RemoteAnchor>,
    has_remote_file: bool,
) -> RemoteChangeDecision {
    let Some(anchor) = anchor else {
        if !has_remote_file {
            return RemoteChangeDecision {
                remote_changed: false,
                reason: RemoteChangeReason::NoAnchorNoRemote,
            };
        }
        if current_signature.is_none() {
            return RemoteChangeDecision {
                remote_changed: true,
                reason: RemoteChangeReason::UnreadableRemote,
            };
        }
        return RemoteChangeDecision {
            remote_changed: true,
            reason: RemoteChangeReason::NoAnchorRemoteHasData,
        };
    };

    if anchor.resource_id.as_deref() != current_resource_id {
        return RemoteChangeDecision {
            remote_changed: true,
            reason: RemoteChangeReason::ResourceIdChanged,
        };
    }

    if anchor.signature.as_deref() != current_signature {
        return RemoteChangeDecision {
            remote_changed: true,
            reason: RemoteChangeReason::SignatureMismatch,
        };
    }

    RemoteChangeDecision {
        remote_changed: false,
        reason: RemoteChangeReason::AnchorMatches,
    }
}

// ============================================================================
// Auto-Sync Hash Decision, Remote Check Schedule, Provider Selection & Restore Barrier
// (`application/state/autoSyncHashDecision.ts`, `autoSyncRemoteSchedule.ts`, `useAutoSync.ts`)
// ============================================================================

/// Outcome of comparing local vault hash against last-synced & just-applied skip hashes
/// (`application/state/autoSyncHashDecision.ts:1-16`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoSyncHashDecision {
    SkipApplied,
    Unchanged,
    Sync,
}

pub fn resolve_auto_sync_hash_decision(
    current_hash: &str,
    last_synced_hash: &str,
    applied_skip_hash: Option<&str>,
) -> AutoSyncHashDecision {
    if let Some(skip) = applied_skip_hash {
        if current_hash == skip {
            AutoSyncHashDecision::SkipApplied
        } else {
            AutoSyncHashDecision::Sync
        }
    } else if current_hash == last_synced_hash {
        AutoSyncHashDecision::Unchanged
    } else {
        AutoSyncHashDecision::Sync
    }
}

/// Official `getRuntimeRemoteCheckIntervalMs` (`application/state/autoSyncRemoteSchedule.ts:4-10`):
/// clamps `floor(max(1, minutes) * 60_000 / 2)` into `[30_000, 300_000]`.
pub fn get_runtime_remote_check_interval_ms(auto_sync_interval_minutes: u64) -> u64 {
    let mins = auto_sync_interval_minutes.max(1);
    let half_ms = mins.saturating_mul(60_000) / 2;
    half_ms.clamp(30_000, 300_000)
}

#[derive(Debug, Clone, Copy)]
pub struct RuntimeRemoteCheckInput {
    pub has_any_connected_provider: bool,
    pub auto_sync_enabled: bool,
    pub is_unlocked: bool,
    pub startup_remote_check_done: bool,
    pub is_syncing: bool,
    pub is_sync_running: bool,
    pub remote_check_in_flight: bool,
    pub force: bool,
    pub now_ms: u64,
    pub last_remote_check_at_ms: Option<u64>,
    pub min_interval_ms: u64,
}

/// Official `shouldRunRuntimeRemoteCheck` (`application/state/autoSyncRemoteSchedule.ts:26-35`).
pub fn should_run_runtime_remote_check(input: &RuntimeRemoteCheckInput) -> bool {
    if !input.has_any_connected_provider
        || !input.auto_sync_enabled
        || !input.is_unlocked
        || !input.startup_remote_check_done
        || input.is_syncing
        || input.is_sync_running
        || input.remote_check_in_flight
    {
        return false;
    }
    if input.force {
        return true;
    }
    match input.last_remote_check_at_ms {
        None => true,
        Some(last) => input.now_ms.saturating_sub(last) >= input.min_interval_ms,
    }
}

/// Official `pickConnectedAutoSyncProvider` (`application/state/useAutoSync.ts:103-118`):
/// prefers built-in order `github`, `google`, `onedrive`, `webdav`, `s3`, then any connected plugin provider.
pub fn pick_connected_auto_sync_provider<'a, I>(connected_ids: I) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a str>,
{
    let list: Vec<&'a str> = connected_ids.into_iter().collect();
    for builtin in crate::models::BUILTIN_CLOUD_PROVIDERS {
        if let Some(&found) = list.iter().find(|&&id| id == builtin) {
            return Some(found);
        }
    }
    list.into_iter().next()
}

/// Maximum valid restore-barrier TTL (10 minutes) (`application/state/useAutoSync.ts:131-152`).
pub const RESTORE_BARRIER_MAX_TTL_MS: i64 = 10 * 60 * 1000;

/// Evaluates cross-window restore barrier deadline (`useAutoSync.ts:131-152`):
/// returns `(in_progress, should_clear_stale_or_corrupt)`.
pub fn evaluate_restore_in_progress(deadline_ms: Option<i64>, now_ms: i64) -> (bool, bool) {
    let Some(until) = deadline_ms else {
        return (false, false);
    };
    if until <= now_ms || until - now_ms > RESTORE_BARRIER_MAX_TTL_MS {
        (false, true)
    } else {
        (true, false)
    }
}

