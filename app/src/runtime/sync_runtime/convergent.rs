//! Encrypted local replica, provider-specific observations and the two-stage migration.
use super::{cloud_key_rotation::provider_key, *};
use crate::runtime::vault_runtime::VaultRuntime;
use netcatty_domain::convergent_sync::{
    conflicts, envelope, legacy,
    migration::{self, Plan, ProviderContent, ProviderCopy},
    types::{ConvergentConflictAddress, ConvergentSyncStateV2},
};
use serde_json::Value;
mod chat_guard;
mod publish;
mod review;
pub(crate) use review::ReplicaReview;
mod plugin_mirror;
mod recovery;
mod shared_baselines;
mod desktop_replica;

pub(crate) type Providers = Vec<Arc<dyn CloudSyncService>>;
pub(crate) const REPLICA_PAUSED: &str = "Multi-device sync is paused on this device";

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Records {
    replica: Option<ConvergentSyncStateV2>,
    #[serde(default)]
    local_snapshot: Option<Value>,
    #[serde(default)]
    providers: BTreeMap<String, Observation>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
struct Observation {
    payload: Value,
    state: Option<ConvergentSyncStateV2>,
}

pub(crate) struct Prepared {
    pub plan: Plan,
    pub local: Value,
    device: String,
    observations: BTreeMap<String, Observation>,
}

fn blocked(error: impl std::fmt::Display) -> DomainError {
    DomainError::SyncBlocked(error.to_string())
}
fn storage(error: impl std::fmt::Display) -> DomainError {
    DomainError::Storage(error.to_string())
}
fn stamp() -> i64 {
    Utc::now().timestamp_millis()
}

fn strip(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.remove("convergentSync");
    }
    value
}

impl Prepared {
    pub fn choose(
        &mut self,
        address: &ConvergentConflictAddress,
        dot: &str,
    ) -> Result<(), DomainError> {
        let state = self
            .plan
            .state
            .as_ref()
            .ok_or_else(|| blocked("Sync setup has no selectable conflict"))?;
        let now = stamp();
        let resolved =
            conflicts::resolve(state, address, dot, &self.device, now).map_err(blocked)?;
        self.plan.refresh(resolved, now).map_err(blocked)
    }
}

impl SyncRuntime {
    fn read_replica_store(&self, key: &DerivedMasterKey) -> Result<Records, DomainError> {
        self.validate_key(key)?;
        let mut records = match &self.encrypted_replica_store {
            Some(blob)=>shared_baselines::decode(&WebCryptoCompatibleCrypto::decrypt_gzip_blob(blob, &key.raw_key)?)?,
            None=>Records::default(),
        };
        if let Some(sync)=self.desktop(){
            records.replica=desktop_replica::read(&sync,key)?.map(|r|r.state);
        }
        if let Some(state) = &records.replica {
            netcatty_domain::convergent_sync::serialization::assert_valid_convergent_sync_state(
                state,
            )
            .map_err(blocked)?;
        }
        Ok(records)
    }

    /// Preserve the revision/key fence even when a verified idle round does
    /// not need to reencrypt the complete local replica.
    fn persist_replica_if_changed(
        &mut self,
        records: &Records,
        key: &DerivedMasterKey,
        changed: bool,
    ) -> Result<(), DomainError> {
        if changed {
            self.write_replica_store(records, key)
        } else {
            let _guard = self.state_lock()?;
            self.validate_key(key)
        }
    }

    fn write_replica_store(
        &mut self,
        records: &Records,
        key: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        let desktop=self.desktop();
        let raw = if desktop.is_some(){
            let mut native=records.clone();
            native.replica=None;
            shared_baselines::encode(&native)?
        }else{shared_baselines::encode(records)?};
        let next = WebCryptoCompatibleCrypto::encrypt_gzip_blob(&raw, &key.raw_key)?;
        let _guard = self.state_lock()?;
        self.validate_key(key)?;
        if let Some(sync)=desktop {
            let previous=desktop_replica::read(&sync,key)?;
            let encoded=records.replica.as_ref().map(|state|desktop_replica::encode(state,key,previous.as_ref().map(|p|p.updated_at))).transpose()?;
            sync.save_replica(encoded.as_deref(),self.replica_paused)?;
        }
        let previous = self.encrypted_replica_store.replace(next);
        if let Err(error) = self.persist_state_locked() {
            self.encrypted_replica_store = previous;
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn pause_replica(
        &mut self,
        key: &DerivedMasterKey,
        paused: bool,
    ) -> Result<(), DomainError> {
        if !self.replica_status(key)?.0 {
            return Err(blocked("Prepare the sync setup before changing its status"));
        }
        let before = std::mem::replace(&mut self.replica_paused, paused);
        if let Err(e) = self.persist_state() {
            self.replica_paused = before;
            return Err(e);
        }
        self.replica_review = None;
        Ok(())
    }

    pub(super) fn local_matches_observation(
        &self,
        id: &str,
        local_hash: &str,
        key: &DerivedMasterKey,
    ) -> Result<bool, DomainError> {
        let mut records = self.read_replica_store(key)?;
        let Some(seen) = records.providers.remove(id) else { return Ok(false) };
        let base: SyncPayload = serde_json::from_value(seen.payload).map_err(storage)?;
        Ok(records.replica.is_none() && canonical_payload_hash(&base)? == local_hash)
    }

    // A global fallback is useful for merging, but cannot verify an individual mirror.
    pub(super) fn matches_provider_base(
        &self,
        id: &str,
        remote: &SyncPayload,
        key: &DerivedMasterKey,
    ) -> Result<bool, DomainError> {
        let records = self.read_replica_store(key)?;
        let Some(seen) = records.providers.get(id) else { return Ok(false) };
        if matches!(id, "googleDrive" | "oneDrive") {
            // Decode both sides with the same legacy host defaults as a fresh cloud read.
            let base: SyncPayload = serde_json::from_value(seen.payload.clone()).map_err(storage)?;
            return Ok(records.replica.is_none() && &base == remote);
        }
        Ok(records.replica.is_none() && seen.payload == serde_json::to_value(remote).map_err(storage)?)
    }

    // Observing a provider while opted out does not mean its chats ever
    // reached this device. Only use shared rows for inferring deletions.
    pub(super) fn restrict_chat_base(base: &mut SyncPayload, local: &SyncPayload, previous: &[Value]) {
        let Some(rows) = &mut base.ai_sessions else { return };
        let ids: std::collections::HashSet<_> = local.ai_sessions.iter().flatten()
            .chain(previous)
            .filter_map(|row| row.get("id")?.as_str())
            .chain(local.sync_meta.iter().flat_map(|meta| &meta.deletions)
                .filter(|d| d.entity_type == CloudSyncPayloadEntityKey::AiSessions)
                .map(|d| d.id.as_str()))
            .collect();
        rows.retain(|row| row["id"].as_str().is_some_and(|id| ids.contains(id)));
    }

    pub(super) fn legacy_base_for(
        &self,
        provider: &dyn CloudSyncService,
        key: &DerivedMasterKey,
        local: &SyncPayload,
    ) -> Result<Option<SyncPayload>, DomainError> {
        let records = self.read_replica_store(key)?;
        if records.replica.is_some() {
            return Err(blocked(
                "This vault has a multi-device replica. Use the multi-device sync operation.",
            ));
        }
        let mut base = if let Some(seen) = records.providers.get(provider_key(provider)) {
            Some(serde_json::from_value(seen.payload.clone()).map_err(storage)?)
        } else if records.providers.is_empty() && provider.plugin_provider_id().is_none() {
            self.state.last_synced_base.clone()
        } else {
            None
        };
        if let (true, Some(base)) = (self.include_chat_history, &mut base) {
            Self::restrict_chat_base(base, local, &[]);
        }
        Ok(base)
    }

    pub(super) fn remember_legacy_provider(
        &mut self,
        provider: &dyn CloudSyncService,
        payload: &SyncPayload,
        key: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        let mut records = self.read_replica_store(key)?;
        if records.replica.is_some() {
            return Ok(());
        }
        records.providers.insert(
            provider_key(provider).into(),
            Observation {
                payload: serde_json::to_value(payload).map_err(storage)?,
                state: None,
            },
        );
        self.write_replica_store(&records, key)
    }

    // Keep unavailable rows at their observed values when computing local edits.
    // Saving the canonical row in the baseline also makes a later, explicit
    // deletion distinguishable from a row that is still unreadable.
    fn observed_hosts(&self, mut local: Value, observed: &Value) -> Result<Value, DomainError> {
        let unread = self.unread_hosts()?;
        if !unread.is_empty() {
            let rows = local["hosts"].as_array_mut().ok_or_else(|| blocked("Invalid host collection"))?;
            let prior = observed["hosts"].as_array().map_or(&[][..], Vec::as_slice);
            retain_unread_hosts(rows, prior, &unread, |row| row["id"].as_str().unwrap_or_default());
        }
        Ok(local)
    }

    fn migration_local(&self, local: &SyncPayload) -> Result<Value, DomainError> {
        let mut payload = with_hosts_sanitized_for_sync(local);
        payload.known_hosts.clear();
        payload.remote_desktop_certs.clear();
        payload.ai_sessions = if self.include_chat_history {
            Some(netcatty_domain::sync::strip_ai_session_payload_for_sync(
                payload.ai_sessions.as_deref().unwrap_or_default(),
            ))
        } else {
            None
        };
        if !find_sync_payload_encrypted_credential_paths(&payload).is_empty() {
            return Err(blocked("Unlock the saved credentials before syncing"));
        }
        Ok(strip(serde_json::to_value(payload).map_err(storage)?))
    }

    pub(crate) async fn prepare_migration(
        &self,
        providers: &Providers,
        local: &SyncPayload,
        password: &str,
        key: &DerivedMasterKey,
    ) -> Result<Prepared, DomainError> {
        self.require_unpaused_sync()?;
        let records = self.read_replica_store(key)?;
        let local = self.migration_local(local)?;
        let mut inputs = Vec::new();
        let mut observations = BTreeMap::new();
        let mut baselines = Vec::new();
        for provider in providers {
            let id = provider_key(provider.as_ref());
            let baseline = records.providers.get(id).map(|s| s.payload.clone());
            if let Some(b) = &baseline {
                baselines.push(b.clone());
            }
            let downloaded = async {
                let Some(file) = provider.pull_verified().await.map_err(storage)? else {
                    return Ok::<_, DomainError>(None);
                };
                let file = transport_to_domain_synced(&file);
                let raw = self.crypto.decrypt_cloud_document(&file, password)?;
                Ok(Some((file.meta, raw)))
            }
            .await;
            let content = match downloaded {
                Ok(None) => ProviderContent::Empty,
                Err(e) => ProviderContent::Unavailable(e.to_string()),
                Ok(Some((meta, raw))) => {
                    let state =
                        envelope::validate_wire(meta.sync_schema_version, &raw).map_err(blocked)?;
                    observations.insert(
                        id.into(),
                        Observation {
                            payload: strip(raw.clone()),
                            state,
                        },
                    );
                    ProviderContent::Ready {
                        schema: meta.sync_schema_version,
                        device_id: meta.device_id,
                        updated_at: meta.updated_at,
                        payload: raw,
                        baseline,
                    }
                }
            };
            inputs.push(ProviderCopy {
                provider: id.into(),
                content,
            });
        }
        let baseline = baselines.first().filter(|first| {
            baselines
                .iter()
                .all(|raw| legacy::same_cloud_content(first, raw))
        });
        let preview = self.observed_hosts(local.clone(), baseline.unwrap_or(&Value::Null))?;
        let plan = migration::plan(
            &preview,
            baseline,
            &inputs,
            &self.state.device_id,
            stamp(),
            is_preserve_deletions_strategy(self.state.strategy),
        )
        .map_err(blocked)?;
        Ok(Prepared {
            plan,
            device: self.state.device_id.clone(),
            local,
            observations,
        })
    }

    fn apply_replica_payload(
        &self,
        vault: &mut VaultRuntime,
        before: &SyncPayload,
        raw: &Value,
        key: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        let checkpoint = create_recovery_checkpoint(before, &key.raw_key, stamp())?;
        self.persist_checkpoint_file(&checkpoint)?;
        let mut next: SyncPayload = serde_json::from_value(strip(raw.clone())).map_err(storage)?;
        next.known_hosts = before.known_hosts.clone();
        next.remote_desktop_certs = before.remote_desktop_certs.clone();
        retain_local_host_last_connected_at(&mut next.hosts, &before.hosts);
        next.ai_sessions = if self.include_chat_history {
            netcatty_domain::sync::restore_local_chat_data(
                before.ai_sessions.as_deref(),
                next.ai_sessions.as_deref(),
            )
        } else {
            before.ai_sessions.clone()
        };
        vault.replace_payload_if_chats_unchanged(next, before)
    }

    pub(super) fn without_chat_fields(value: &Value) -> Value {
        let mut next = value.clone();
        if let Some(obj) = next.as_object_mut() {
            obj.remove("aiSessions");
            if let Some(deletions) = obj
                .get_mut("syncMeta")
                .and_then(Value::as_object_mut)
                .and_then(|meta| meta.get_mut("deletions"))
                .and_then(Value::as_array_mut)
            {
                deletions.retain(|entry| {
                    entry.get("entityType").and_then(Value::as_str) != Some("aiSessions")
                });
            }
        }
        next
    }

    /// Apply a verified convergent cloud document while preserving concurrent
    /// live Agent chat writes via canonical 3-way merge (`sync_start_local` ->
    /// `current_disk` + `outgoing`). Retries briefly if an Agent appends again
    /// during the commit window, while strictly rejecting any non-chat vault edit.
    pub(super) fn apply_replica_payload_merging_live_chats(
        &self,
        vault: &mut VaultRuntime,
        sync_start_local: &SyncPayload,
        sync_start_non_chat: &Value,
        latest_on_disk: &SyncPayload,
        raw: &Value,
        key: &DerivedMasterKey,
        preserve_deletions: bool,
    ) -> Result<(), DomainError> {
        let checkpoint = create_recovery_checkpoint(latest_on_disk, &key.raw_key, stamp())?;
        self.persist_checkpoint_file(&checkpoint)?;
        let outgoing_payload: SyncPayload =
            serde_json::from_value(strip(raw.clone())).map_err(storage)?;
        let mut base_stripped = sync_start_local.clone();
        base_stripped.ai_sessions = base_stripped
            .ai_sessions
            .as_deref()
            .map(netcatty_domain::sync::strip_ai_session_payload_for_sync);

        let mut current = latest_on_disk.clone();
        for attempt in 0..4 {
            if attempt > 0 {
                current = vault.cloud_payload_with_chats(self.include_chat_history)?;
                let current_local = self.migration_local(&current)?;
                if !legacy::same_cloud_content(
                    &Self::without_chat_fields(&current_local),
                    sync_start_non_chat,
                ) {
                    return Err(blocked(
                        "Local data changed during sync. Retry to include the newer edits.",
                    ));
                }
            }
            if self.include_chat_history {
                Self::check_chat_snapshot_allows_live_append_against(sync_start_local, &current)?;
            }
            let mut next = outgoing_payload.clone();
            next.known_hosts = current.known_hosts.clone();
            next.remote_desktop_certs = current.remote_desktop_certs.clone();
            retain_local_host_last_connected_at(&mut next.hosts, &current.hosts);
            if self.include_chat_history {
                let mut current_stripped = current.clone();
                current_stripped.ai_sessions = current_stripped
                    .ai_sessions
                    .as_deref()
                    .map(netcatty_domain::sync::strip_ai_session_payload_for_sync);
                let merged_chats = merge_sync_payloads(
                    Some(&base_stripped),
                    &current_stripped,
                    &outgoing_payload,
                    MergeSyncPayloadsOptions { preserve_deletions },
                )
                .payload;
                next.ai_sessions = netcatty_domain::sync::restore_local_chat_data(
                    current.ai_sessions.as_deref(),
                    merged_chats.ai_sessions.as_deref(),
                );
                let surviving_ids: std::collections::HashSet<&str> = next
                    .ai_sessions
                    .iter()
                    .flatten()
                    .filter_map(|row| row.get("id").and_then(Value::as_str))
                    .collect();
                let mut chat_deletions = Vec::new();
                let mut seen_deleted = std::collections::HashSet::new();
                for source in [&current.sync_meta, &outgoing_payload.sync_meta] {
                    if let Some(meta) = source {
                        for record in &meta.deletions {
                            if record.entity_type == CloudSyncPayloadEntityKey::AiSessions
                                && !surviving_ids.contains(record.id.as_str())
                                && seen_deleted.insert(record.id.clone())
                            {
                                chat_deletions.push(record.clone());
                            }
                        }
                    }
                }
                if !chat_deletions.is_empty() {
                    let meta = next.sync_meta.get_or_insert_with(|| {
                        current.sync_meta.clone().unwrap_or_else(|| {
                            netcatty_domain::models::SyncReliabilityMeta {
                                schema_version: 1,
                                generated_at: stamp(),
                                device_id: Some(self.state.device_id.clone()),
                                base_synced_at: None,
                                local_changed: true,
                                deletions: Vec::new(),
                                change_summary: Default::default(),
                            }
                        })
                    });
                    meta.deletions
                        .retain(|d| d.entity_type != CloudSyncPayloadEntityKey::AiSessions);
                    meta.deletions.extend(chat_deletions);
                } else if let Some(meta) = &mut next.sync_meta {
                    meta.deletions
                        .retain(|d| d.entity_type != CloudSyncPayloadEntityKey::AiSessions);
                }
            } else {
                next.ai_sessions = current.ai_sessions.clone();
            }
            match vault.replace_payload_if_chats_unchanged(next, &current) {
                Ok(()) => return Ok(()),
                Err(DomainError::SyncBlocked(_)) if attempt + 1 < 4 => continue,
                Err(err) => return Err(err),
            }
        }
        Err(blocked(
            "Local chat history kept changing during sync commit. Retry to include the newer edits.",
        ))
    }

    pub(crate) fn initialize_replica(
        &mut self,
        prepared: &Prepared,
        vault: &mut VaultRuntime,
        key: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        if self.gist_restore_pending {
            return Err(blocked("Review the restored vault before syncing."));
        }
        let mut records = self.read_replica_store(key)?;
        if self.recovering_vault() {
            return Err(blocked("Download the cloud vault before syncing this device."));
        }
        if records.replica.is_some() {
            return Err(blocked(
                "This device already has a multi-device sync replica",
            ));
        }
        let Some(state) = prepared
            .plan
            .state
            .as_ref()
            .filter(|_| prepared.plan.preview.can_initialize)
        else {
            return Err(blocked(prepared.plan.preview.blocked_reasons.join(" · ")));
        };
        let visible = prepared
            .plan
            .payload
            .as_ref()
            .ok_or_else(|| blocked("Missing sync setup payload"))?;
        let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
        if !legacy::same_cloud_content(&self.migration_local(&before)?, &prepared.local) {
            return Err(blocked(
                "Local data changed after the preview. Review the latest changes before enabling sync.",
            ));
        }
        self.apply_replica_payload(vault, &before, visible, key)?;
        for (id, observation) in &prepared.observations {
            let mut seed = observation.clone();
            seed.state.get_or_insert_with(|| state.clone());
            records.providers.insert(id.clone(), seed);
        }
        records.replica = Some(state.clone());
        let applied = vault.cloud_payload_with_chats(self.include_chat_history)?;
        records.local_snapshot = Some(self.observed_hosts(self.migration_local(&applied)?, visible)?);
        if let Err(error) = self.write_replica_store(&records, key) {
            vault.replace_payload_if_chats_unchanged(before, &applied)?;
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct CloudCopy {
    version: u64,
    state: ConvergentSyncStateV2,
    document: Value,
    modern: bool,
}

pub(crate) struct VerifiedProvider {
    pub id: String,
    pub version: u64,
    pub resource_id: Option<String>,
    pub local_applied: bool,
}

impl SyncRuntime {
    async fn read_cloud_copy(
        &self,
        provider: &dyn CloudSyncService,
        password: &str,
        records: &Records,
    ) -> Result<(Option<CloudCopy>, Option<WebDavCondition>), DomainError> {
        use netcatty_domain::convergent_sync::mutations::apply_mutations;
        let (file, condition) = stop::read(provider.pull_for_write()).await?.map_err(storage)?;
        let Some(file) = file else {
            return Ok((None, condition));
        };
        let file = transport_to_domain_synced(&file);
        let raw = self.crypto.decrypt_cloud_document(&file, password)?;
        let id = provider_key(provider);
        let modern = file.meta.sync_schema_version == Some(2);
        let state = if modern {
            envelope::hydrate(&raw).map_err(blocked)?
        } else {
            let observation = records.providers.get(id).ok_or_else(|| {
                blocked(format!(
                    "{id}: no verified baseline for this older cloud file"
                ))
            })?;
            let previous = observation
                .state
                .as_ref()
                .ok_or_else(|| blocked("Missing provider replica"))?;
            let edits = legacy::diff_legacy(&observation.payload, &raw).map_err(blocked)?;
            apply_mutations(
                previous,
                &format!("legacy:{id}:{}", file.meta.device_id),
                &edits,
                file.meta.updated_at,
            )
            .map_err(blocked)?
        };
        Ok((Some(CloudCopy {
            version: file.meta.version,
            state,
            document: raw,
            modern,
        }), condition))
    }

    fn shared_document(
        &self,
        canonical: &ConvergentSyncStateV2,
        local: &Value,
        copies: &[(String, Option<CloudCopy>)],
        records: &Records,
        strategy: CloudSyncStrategy,
    ) -> Result<Value, DomainError> {
        let (document, finding) = self.merge_document(canonical, local, copies, records, strategy)?;
        if finding.is_some() {
            return Err(blocked("Sync would remove too many chat sessions"));
        }
        Ok(document)
    }

    fn merge_document(
        &self,
        canonical: &ConvergentSyncStateV2,
        local: &Value,
        copies: &[(String, Option<CloudCopy>)],
        records: &Records,
        strategy: CloudSyncStrategy,
    ) -> Result<(Value, Option<ShrinkFinding>), DomainError> {
        use netcatty_domain::plugin_sync_sidecar::{
            PluginSidecarMergeStrategy, merge_plugin_sync_sidecars_three_way,
        };
        let preserve = is_preserve_deletions_strategy(strategy);
        let local_payload: SyncPayload = serde_json::from_value(local.clone()).map_err(storage)?;
        let mut joined = local_payload.clone();
        let mut sidecars = joined.plugin_sidecars.clone().unwrap_or_default().entries;
        let mut has_sidecars = joined.plugin_sidecars.is_some();
        for (id, copy) in copies {
            let Some(copy) = copy else {
                continue;
            };
            let remote: SyncPayload =
                serde_json::from_value(copy.document.clone()).map_err(storage)?;
            let mut baseline: Option<SyncPayload> = records
                .providers
                .get(id)
                .map(|b| serde_json::from_value(b.payload.clone()))
                .transpose()
                .map_err(storage)?;
            if let (true, Some(base)) = (self.include_chat_history, &mut baseline) {
                let previous = records.local_snapshot.as_ref()
                    .and_then(|snapshot| snapshot["aiSessions"].as_array())
                    .map_or(&[][..], Vec::as_slice);
                Self::restrict_chat_base(base, &local_payload, previous);
            }
            if let Some(bundle) = remote.plugin_sidecars.as_ref() {
                let base = baseline
                    .as_ref()
                    .and_then(|b| b.plugin_sidecars.as_ref())
                    .map(|s| s.entries.as_slice())
                    .unwrap_or_default();
                let mode = match strategy {
                    CloudSyncStrategy::PreferLocal => PluginSidecarMergeStrategy::PreferLocal,
                    CloudSyncStrategy::PreferCloud => PluginSidecarMergeStrategy::PreferCloud,
                    _ => PluginSidecarMergeStrategy::Smart,
                };
                sidecars =
                    merge_plugin_sync_sidecars_three_way(base, &sidecars, &bundle.entries, mode);
                has_sidecars |= !sidecars.is_empty();
            }
            let chats = if strategy == CloudSyncStrategy::PreferLocal
                && local_payload.ai_sessions.is_some()
            {
                local_payload.ai_sessions.clone()
            } else if strategy == CloudSyncStrategy::PreferCloud && remote.ai_sessions.is_some() {
                remote.ai_sessions.clone()
            } else {
                if !self.include_chat_history && joined.ai_sessions.is_none() {
                    remote.ai_sessions.clone()
                } else {
                    merge_sync_payloads(
                        baseline.as_ref(),
                        &joined,
                        &remote,
                        MergeSyncPayloadsOptions {
                            preserve_deletions: preserve,
                        },
                    )
                    .payload
                    .ai_sessions
                }
            };
            joined.ai_sessions = chats;
        }
        let finding = chat_guard::finding(joined.ai_sessions.as_deref(), strategy, local, copies, records);
        let mut extra = serde_json::json!({});
        if has_sidecars {
            extra["pluginSidecars"] = serde_json::json!({"version":1,"entries":sidecars});
        }
        if let Some(chats) = joined.ai_sessions {
            extra["aiSessions"] = serde_json::json!(
                netcatty_domain::sync::strip_ai_session_payload_for_sync(&chats)
            );
        }
        let mut raw =
            envelope::materialized_payload(canonical, &extra, stamp()).map_err(blocked)?;
        raw["convergentSync"] = envelope::encode(canonical, &raw).map_err(blocked)?;
        Ok((raw, finding))
    }

    pub(crate) async fn sync_replica(
        &mut self,
        providers: &Providers,
        vault: &mut VaultRuntime,
        password: &str,
        key: &DerivedMasterKey,
    ) -> Result<Vec<VerifiedProvider>, DomainError> {
        self.sync_replica_with_strategy(providers, vault, password, key, self.state.strategy)
            .await
    }

    fn record_merge_failure(&mut self, id: &str, error: &DomainError) {
        let failure = match error {
            DomainError::SyncStopped => return,
            DomainError::DecryptionFailed => HistoryFailure::Decrypt,
            _ => HistoryFailure::transport(&error.to_string()),
        };
        self.record_history(id, SyncHistoryAction::Merge, self.state.local_version, Some(failure), None);
    }


}

impl SyncRuntime {
    pub(crate) fn replica_conflicts(
        &self,
        key: &DerivedMasterKey,
    ) -> Result<Vec<netcatty_domain::convergent_sync::types::ConvergentFieldConflict>, DomainError>
    {
        let Some(replica) = self.read_replica_store(key)?.replica else {
            return Ok(vec![]);
        };
        Ok(
            netcatty_domain::convergent_sync::materialize::materialize_convergent_sync_state(
                &replica,
            )
            .map_err(blocked)?
            .conflicts,
        )
    }

    pub(crate) fn choose_replica(
        &mut self,
        vault: &mut VaultRuntime,
        key: &DerivedMasterKey,
        address: &ConvergentConflictAddress,
        dot: &str,
    ) -> Result<(), DomainError> {
        let mut records = self.read_replica_store(key)?;
        let state = records
            .replica
            .as_ref()
            .ok_or_else(|| blocked("This device has no multi-device replica"))?;
        let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
        let local = self.migration_local(&before)?;
        let baseline = records.local_snapshot.as_ref().unwrap_or(&local);
        let now = stamp();
        let with_local = netcatty_domain::convergent_sync::mutations::apply_mutations(
            state,
            &self.state.device_id,
            &legacy::diff_legacy(baseline, &self.observed_hosts(local.clone(), baseline)?).map_err(blocked)?,
            now,
        )
        .map_err(blocked)?;
        let resolved = conflicts::resolve(&with_local, address, dot, &self.state.device_id, now)
            .map_err(blocked)?;
        let document = envelope::materialized_payload(&resolved, &local, now).map_err(blocked)?;
        self.apply_replica_payload(vault, &before, &document, key)?;
        records.replica = Some(resolved);
        let applied = vault.cloud_payload_with_chats(self.include_chat_history)?;
        records.local_snapshot = Some(self.observed_hosts(self.migration_local(&applied)?, &document)?);
        self.write_replica_store(&records, key)
    }
}

#[cfg(test)]
#[path = "convergent_tests.rs"]
mod tests;

impl SyncRuntime {
    pub(crate) async fn downgrade_replica(
        &mut self,
        providers: &Providers,
        vault: &mut VaultRuntime,
        password: &str,
        key: &DerivedMasterKey,
    ) -> Result<Vec<VerifiedProvider>, DomainError> {
        use netcatty_domain::convergent_sync::{
            materialize::materialize_convergent_sync_state, mutations::apply_mutations,
            state::merge_convergent_sync_states,
        };
        let mut records = self.read_replica_store(key)?;
        let replica = records
            .replica
            .as_ref()
            .ok_or_else(|| blocked("Multi-device sync has not been initialized"))?;
        let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
        let local = self.migration_local(&before)?;
        let original = envelope::materialized_payload(replica, &local, stamp()).map_err(blocked)?;
        let base = records.local_snapshot.as_ref().unwrap_or(&original);
        let mut canonical = apply_mutations(
            replica,
            &self.state.device_id,
            &legacy::diff_legacy(base, &self.observed_hosts(local.clone(), base)?).map_err(blocked)?,
            stamp(),
        )
        .map_err(blocked)?;
        let mut copies = Vec::new();
        for provider in providers {
            self.finish_remote_key_update(provider.as_ref()).await?;
            let (copy, _) = self
                .read_cloud_copy(provider.as_ref(), password, &records)
                .await?;
            if let Some(copy) = &copy {
                canonical =
                    merge_convergent_sync_states(&canonical, &copy.state).map_err(blocked)?;
            }
            copies.push((provider_key(provider.as_ref()).to_owned(), copy));
        }
        if is_preserve_deletions_strategy(self.state.strategy) {
            canonical = migration::preserve_survivors(
                &canonical,
                std::iter::once(&local).chain(
                    copies
                        .iter()
                        .filter_map(|(_, c)| c.as_ref().map(|v| &v.document)),
                ),
                &self.state.device_id,
                stamp(),
            )
            .map_err(blocked)?;
        }
        if !materialize_convergent_sync_state(&canonical)
            .map_err(blocked)?
            .conflicts
            .is_empty()
        {
            return Err(blocked("Resolve field conflicts before downgrading"));
        }
        let outgoing = strip(self.shared_document(
            &canonical,
            &local,
            &copies,
            &records,
            self.state.strategy,
        )?);
        let latest = vault.cloud_payload_with_chats(self.include_chat_history)?;
        if !legacy::same_cloud_content(&local, &self.migration_local(&latest)?) {
            return Err(blocked(
                "Local data changed during downgrade. Review it again.",
            ));
        }
        self.apply_replica_payload(vault, &latest, &outgoing, key)?;
        records.replica = Some(canonical.clone());
        let applied = vault.cloud_payload_with_chats(self.include_chat_history)?;
        records.local_snapshot = Some(self.observed_hosts(self.migration_local(&applied)?, &outgoing)?);
        self.write_replica_store(&records, key)?;
        let mut done = Vec::new();
        for (provider, (id, previous)) in providers.iter().zip(&copies) {
            let (current, condition) = self
                .read_cloud_copy(provider.as_ref(), password, &records)
                .await?;
            if current.as_ref().map(|c| (&c.document, c.version))
                != previous.as_ref().map(|c| (&c.document, c.version))
            {
                return Err(blocked(
                    "Cloud data changed before downgrade. Retry to include it.",
                ));
            }
            let version = current
                .as_ref()
                .map_or(self.state.local_version, |s| s.version)
                .checked_add(1)
                .ok_or_else(|| blocked("Cloud revision exhausted"))?;
            let file = self.crypto.encrypt_cloud_document(
                &outgoing,
                key,
                EncryptMeta {
                    version,
                    updated_at: stamp(),
                    device_id: self.state.device_id.clone(),
                    device_name: Some(self.state.device_name.clone()),
                    app_version: self.state.app_version.clone(),
                    sync_schema_version: None,
                },
            )?;
            self.check_chat_snapshot(&applied)?;
            let resource = self
                .push_checked(provider.as_ref(), &domain_to_transport_synced(&file), condition.as_ref(), None)
                .await
                .map_err(storage)?;
            let verified = provider
                .pull_verified()
                .await
                .map_err(storage)?
                .ok_or_else(|| blocked("Missing cloud file after downgrade"))?;
            let verified = transport_to_domain_synced(&verified);
            let remote = self.crypto.decrypt_cloud_document(&verified, password)?;
            if verified.meta.sync_schema_version.is_some()
                || !legacy::same_cloud_content(&outgoing, &remote)
            {
                return Err(blocked(
                    "Provider contents changed during downgrade verification",
                ));
            }
            records.providers.insert(
                id.clone(),
                Observation {
                    payload: remote,
                    state: Some(canonical.clone()),
                },
            );
            self.write_replica_store(&records, key)?;
            done.push(VerifiedProvider {
                id: id.clone(),
                version: verified.meta.version,
                resource_id: Some(resource),
                local_applied: true,
            });
        }
        records.replica = None;
        records.local_snapshot = None;
        for provider in records.providers.values_mut() {
            provider.state = None;
        }
        let legacy: SyncPayload = serde_json::from_value(outgoing).map_err(storage)?;
        self.encrypted_base = Some(Self::encrypt_base(&legacy, key)?);
        self.state.last_content_hash = Some(canonical_payload_hash(&legacy)?);
        self.state.last_synced_base = Some(legacy);
        self.state.local_version = done
            .iter()
            .map(|v| v.version)
            .fold(self.state.local_version, u64::max);
        self.replica_paused = false;
        self.write_replica_store(&records, key)?;
        self.replica_review = None;
        Ok(done)
    }
}

impl SyncRuntime {
    /// Build a recovery preview from verified remote replicas without recording any local edits.
    pub(super) async fn preview_replica_recovery(&self,providers:&Providers,password:&str,key:&DerivedMasterKey)->Result<Option<SyncPayload>,DomainError>{
        use netcatty_domain::convergent_sync::state::merge_convergent_sync_states;
        let records=self.read_replica_store(key)?;
        let mut combined=None;
        let mut chats:Option<Vec<Value>>=None;
        for p in providers {
            let (Some(copy), _)=self.read_cloud_copy(p.as_ref(),password,&records).await? else{continue};
            if let Some(incoming)=copy.document.get("aiSessions").and_then(Value::as_array) {
                chats=Some(netcatty_domain::sync::merge_ai_session_lists(chats.as_deref().unwrap_or_default(),incoming));
            }
            combined=Some(match combined {None=>copy.state,Some(previous)=>merge_convergent_sync_states(&previous,&copy.state).map_err(blocked)?});
        }
        let Some(state)=combined else{return Ok(None)};
        let mut value=envelope::materialized_payload(&state,&Value::Null,stamp()).map_err(blocked)?;
        if let Some(chats)=chats {value["aiSessions"]=Value::Array(chats);}
        Ok(Some(serde_json::from_value(value).map_err(storage)?))
    }
}

impl SyncRuntime {
    pub(crate) fn revision_number(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn pending_hashes(
        &self,
        vault: &VaultRuntime,
    ) -> Result<(String, Option<String>), DomainError> {
        let (key, _) = self.unlocked_credentials().ok_or(DomainError::DecryptionFailed)?;
        let local = vault.cloud_payload_with_chats(self.include_chat_history)?;
        let records = self.read_replica_store(&key)?;
        let base = match records.local_snapshot.filter(|_| records.replica.is_some()) {
            Some(snapshot) => {
                let payload = serde_json::from_value(strip(snapshot)).map_err(storage)?;
                Some(self.migration_local(&payload)?)
            }
            None => self.state.last_synced_base.as_ref().map(|p| self.migration_local(p)).transpose()?,
        };
        let current = self.observed_hosts(self.migration_local(&local)?, base.as_ref().unwrap_or(&Value::Null))?;
        // Apply the same content comparison as next_revision_if_changed after
        // projecting both observations to this device's chat and host scope.
        let hash = |value| canonical_payload_hash(&serde_json::from_value(value).map_err(storage)?);
        Ok((hash(current)?, base.map(hash).transpose()?))
    }
}
