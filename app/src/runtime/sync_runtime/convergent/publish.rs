use super::*;

impl SyncRuntime {
    pub(crate) async fn sync_replica_with_strategy(
        &mut self,
        providers: &Providers,
        vault: &mut VaultRuntime,
        password: &str,
        key: &DerivedMasterKey,
        strategy: CloudSyncStrategy,
    ) -> Result<Vec<VerifiedProvider>, DomainError> {
        self.sync_replica_reviewed(providers, vault, password, key, strategy, None)
            .await
    }

    pub(crate) async fn sync_replica_reviewed(
        &mut self,
        providers: &Providers,
        vault: &mut VaultRuntime,
        password: &str,
        key: &DerivedMasterKey,
        strategy: CloudSyncStrategy,
        approval: Option<ReplicaReview>,
    ) -> Result<Vec<VerifiedProvider>, DomainError> {
        use netcatty_domain::convergent_sync::{
            mutations::apply_mutations, state::merge_convergent_sync_states,
        };
        stop::checkpoint()?;
        if self.replica_paused || self.gist_restore_pending {
            return Err(blocked(REPLICA_PAUSED));
        }
        if self.awaiting_download == Some(reset::Recovery::Replica) {
            if approval.is_some() {
                return Err(blocked("Local data was reset. Review recovery first."));
            }
            stop::begin_commit()?;
            return self
                .recover_after_reset(providers, vault, password, key)
                .await;
        }
        let mut records = self.read_replica_store(key)?;
        let replica = records
            .replica
            .as_ref()
            .ok_or_else(|| blocked("Review and confirm the sync setup first"))?
            .clone();
        let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
        self.seed_domain_cache_from_local(&before);
        let local = self.migration_local(&before)?;
        let materialized =
            envelope::materialized_payload(&replica, &Value::Null, stamp()).map_err(blocked)?;
        let baseline = records.local_snapshot.as_ref().unwrap_or(&materialized);
        let observed = self.observed_hosts(local.clone(), baseline)?;
        let vault_finding = if strategy != CloudSyncStrategy::PreferCloud
            && !is_preserve_deletions_strategy(strategy)
        {
            let finding = detect_suspicious_shrink(
                &serde_json::from_value(observed.clone()).map_err(storage)?,
                Some(&serde_json::from_value(materialized.clone()).map_err(storage)?),
                None,
            );
            finding.suspicious.then_some(finding)
        } else {
            None
        };
        let edits = legacy::diff_legacy(baseline, &observed).map_err(blocked)?;
        let mut local_state =
            apply_mutations(&replica, &self.state.device_id, &edits, stamp()).map_err(blocked)?;
        let mut canonical = local_state.clone();
        let mut resources = BTreeMap::new();
        for round in 0..3 {
            let mut copies = Vec::new();
            for provider in providers {
                stop::checkpoint()?;
                self.finish_remote_key_update(provider.as_ref()).await?;
                let id = provider_key(provider.as_ref());
                let (copy, _) = self
                    .read_cloud_copy(provider.as_ref(), password, &records)
                    .await
                    .inspect_err(|error| self.record_merge_failure(id, error))?;
                copies.push((id.to_owned(), copy));
            }
            let mut remote_states = copies
                .iter()
                .filter_map(|(_, c)| c.as_ref().map(|c| &c.state));
            if round == 0 {
                if strategy == CloudSyncStrategy::PreferCloud {
                    if let Some(first) = remote_states.next() {
                        canonical = first.clone();
                        local_state = replica.clone();
                    }
                } else if strategy == CloudSyncStrategy::PreferLocal {
                    canonical = replica.clone();
                }
            }
            for state in remote_states {
                canonical = merge_convergent_sync_states(&canonical, state).map_err(blocked)?;
            }
            if round == 0 && strategy == CloudSyncStrategy::PreferLocal {
                canonical = apply_mutations(&canonical, &self.state.device_id, &edits, stamp())
                    .map_err(blocked)?;
                local_state = canonical.clone();
            }
            if is_preserve_deletions_strategy(strategy) {
                canonical = migration::preserve_survivors(
                    &canonical,
                    std::iter::once(&local).chain(
                        copies
                            .iter()
                            .filter_map(|(_, c)| c.as_ref().map(|x| &x.document)),
                    ),
                    &self.state.device_id,
                    stamp(),
                )
                .map_err(blocked)?;
            }
            let (outgoing, chat_finding) =
                self.merge_document(&canonical, &local, &copies, &records, strategy)?;
            let mut findings = vault_finding.clone().into_iter().chain(chat_finding);
            if let Some(finding) = findings.next() {
                let review =
                    ReplicaReview::new(finding, strategy, &local, &records, &copies, providers)?;
                self.check_review(review, findings.next(), approval.as_ref())?;
            } else if approval.is_some() {
                self.replica_review = None;
                return Err(blocked("Sync data changed. Review and sync again."));
            }
            if round == 0 {
                stop::checkpoint()?;
                let mut store_changed = records.replica.as_ref() != Some(&local_state);
                records.replica = Some(local_state.clone());
                if strategy != CloudSyncStrategy::PreferCloud
                    || !copies.iter().any(|(_, c)| c.is_some())
                {
                    store_changed |= records.local_snapshot.as_ref() != Some(&observed);
                    records.local_snapshot = Some(observed.clone());
                }
                // Save new local mutations before touching cloud copies; a
                // stable persisted baseline does not need to be rewritten.
                self.persist_replica_if_changed(&records, key, store_changed)?;
            }
            let mut verified = Vec::new();
            let mut complete = true;
            let mut pending_gc: Vec<(Arc<dyn CloudSyncService>, Vec<String>)> = Vec::new();
            for (provider, (id, prior)) in providers.iter().zip(&copies) {
                let wants_sharded = self.provider_wants_sharded_domains(
                    provider.as_ref(),
                    &outgoing,
                    prior.as_ref().is_some_and(|c| c.domain_state.is_some()),
                );
                let same = |copy: &CloudCopy, require_sharded: bool| {
                    copy.modern
                        && copy.state == canonical
                        && legacy::same_cloud_content(&copy.document, &outgoing)
                        && copy.document.get("pluginSidecars").is_some()
                            == outgoing.get("pluginSidecars").is_some()
                        && (!require_sharded || copy.domain_state.is_some())
                };
                if let Some(existing) = prior.as_ref().filter(|copy| same(copy, wants_sharded)) {
                    self.mark_sharded_publish_committed(id, existing.domain_state.as_ref());
                    verified.push((id.clone(), existing.clone()));
                    continue;
                }
                // A provider can change between collecting this round and uploading to it.
                let (current, condition) = self
                    .read_cloud_copy(provider.as_ref(), password, &records)
                    .await
                    .inspect_err(|error| self.record_merge_failure(id, error))?;
                if current.as_ref().map(|c| (&c.document, c.version))
                    != prior.as_ref().map(|c| (&c.document, c.version))
                {
                    if let Some(c) = current {
                        canonical =
                            merge_convergent_sync_states(&canonical, &c.state).map_err(blocked)?;
                    }
                    complete = false;
                    break;
                }
                let version = prior
                    .as_ref()
                    .map_or(self.state.local_version, |s| s.version)
                    .checked_add(1)
                    .ok_or_else(|| blocked("Cloud revision exhausted"))?;
                let (wire_document, gc_candidates) = self
                    .prepare_wire_document_for_provider(
                        provider.as_ref(),
                        &outgoing,
                        prior.as_ref(),
                        key,
                    )
                    .await
                    .inspect_err(|error| self.record_merge_failure(id, error))?;
                let used_sharded = wire_document.get("syncDomains").is_some();
                let meta = EncryptMeta {
                    version,
                    updated_at: stamp(),
                    device_id: self.state.device_id.clone(),
                    device_name: Some(self.state.device_name.clone()),
                    app_version: self.state.app_version.clone(),
                    sync_schema_version: Some(2),
                };
                let wire = if used_sharded {
                    self.crypto
                        .encrypt_sharded_cloud_document(&outgoing, &wire_document, key, meta)?
                } else {
                    self.crypto
                        .encrypt_cloud_document(&wire_document, key, meta)?
                };
                // Once any mirror is published, finish the entire verified
                // replica batch, including verification and local commit.
                self.check_chat_snapshot(&before)?;
                stop::begin_commit()?;
                let resource = self
                    .push_checked(
                        provider.as_ref(),
                        &domain_to_transport_synced(&wire),
                        condition.as_ref(),
                        None,
                    )
                    .await
                    .map_err(storage)
                    .inspect_err(|error| self.record_merge_failure(id, error))?;
                resources.insert(id.clone(), resource);
                let (Some(copy), _) = self
                    .read_cloud_copy(provider.as_ref(), password, &records)
                    .await
                    .inspect_err(|error| self.record_merge_failure(id, error))?
                else {
                    complete = false;
                    break;
                };
                if !same(&copy, used_sharded) {
                    canonical =
                        merge_convergent_sync_states(&canonical, &copy.state).map_err(blocked)?;
                    complete = false;
                    break;
                }
                self.mark_sharded_publish_committed(id, copy.domain_state.as_ref());
                if !gc_candidates.is_empty() {
                    pending_gc.push((provider.clone(), gc_candidates));
                }
                verified.push((id.clone(), copy));
            }
            if !complete {
                continue;
            }
            stop::begin_commit()?;
            let latest = vault.cloud_payload_with_chats(self.include_chat_history)?;
            let latest_local = self.migration_local(&latest)?;
            if !legacy::same_cloud_content(&latest_local, &local) {
                return Err(blocked(
                    "Local data changed during sync. Retry to include the newer edits.",
                ));
            }
            // The complete cloud document keeps merged chats for opted-in peers.
            // Compare only the fields this device participates in before deciding
            // whether we need a protective checkpoint and a local vault write.
            // Keep the verified replica/provider observations even on a no-op.
            let outgoing_local = Value::Object(
                outgoing.as_object().ok_or_else(|| blocked("Invalid merged cloud payload"))?
                    .iter()
                    .filter(|(name, _)| name.as_str() != "convergentSync"
                        && (self.include_chat_history || name.as_str() != "aiSessions"))
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
            );
            let latest_local = self.observed_hosts(latest_local, &outgoing_local)?;
            let local_applied = !legacy::same_cloud_content(&latest_local, &outgoing_local);
            let snapshot = if local_applied {
                self.apply_replica_payload(vault, &latest, &outgoing, key)?;
                let applied = vault.cloud_payload_with_chats(self.include_chat_history)?;
                self.observed_hosts(self.migration_local(&applied)?, &outgoing_local)?
            } else {
                latest_local
            };
            let mut store_changed = records.replica.as_ref() != Some(&canonical)
                || records.local_snapshot.as_ref() != Some(&snapshot);
            records.replica = Some(canonical);
            records.local_snapshot = Some(snapshot);
            let mut result = Vec::new();
            let mut changed = Vec::new();
            for (id, copy) in verified {
                if resources.contains_key(&id)
                    || records
                        .providers
                        .get(&id)
                        .and_then(|prior| prior.state.as_ref())
                        != Some(&copy.state)
                {
                    changed.push((id.clone(), copy.version));
                }
                let version = self.state.local_version.max(copy.version);
                store_changed |= version != self.state.local_version;
                self.state.local_version = version;
                let observation = Observation {
                    payload: strip(copy.document),
                    state: Some(copy.state),
                };
                store_changed |= records.providers.get(&id) != Some(&observation);
                records.providers.insert(id.clone(), observation);
                result.push(VerifiedProvider {
                    version: copy.version,
                    resource_id: resources.remove(&id),
                    local_applied,
                    id,
                });
            }
            self.persist_replica_if_changed(&records, key, store_changed)?;
            if stop::next_unit().is_ok() {
                for (provider, gc_candidates) in pending_gc {
                    self.run_best_effort_gc(provider.as_ref(), &gc_candidates)
                        .await;
                }
            }
            for (id, version) in changed {
                self.record_history(&id, SyncHistoryAction::Merge, version, None, None);
            }
            self.replica_review = None;
            return Ok(result);
        }
        Err(blocked(
            "Cloud data kept changing during verification. Retry to include all edits.",
        ))
    }
}
