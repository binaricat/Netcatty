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
        self.last_failed_providers.clear();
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
        let can_isolate = providers.len() > 1;
        let mut active_indices: Vec<usize> = (0..providers.len()).collect();
        let mut first_storage_error: Option<DomainError> = None;

        for round in 0..3 {
            stop::checkpoint()?;
            // Complete any pending remote key rotations before pulling.
            let mut key_update_survivors = Vec::with_capacity(active_indices.len());
            for idx in active_indices.iter().copied() {
                let id = provider_key(providers[idx].as_ref()).to_owned();
                if self.pending_key_updates.contains_key(&id) {
                    stop::checkpoint()?;
                    match self.finish_remote_key_update(providers[idx].as_ref()).await {
                        Ok(()) => key_update_survivors.push(idx),
                        Err(error) => {
                            self.record_merge_failure(&id, &error);
                            if can_isolate && matches!(error, DomainError::Storage(_)) {
                                self.last_failed_providers.insert(id, error.to_string());
                                if first_storage_error.is_none() {
                                    first_storage_error = Some(error);
                                }
                            } else {
                                return Err(error);
                            }
                        }
                    }
                } else {
                    key_update_survivors.push(idx);
                }
            }
            active_indices = key_update_survivors;
            if !providers.is_empty() && active_indices.is_empty() {
                return Err(first_storage_error
                    .unwrap_or_else(|| storage("All cloud providers failed during sync.")));
            }

            // Pull all active providers concurrently.
            let pull_results = {
                let this: &SyncRuntime = &*self;
                let records_ref = &records;
                futures::future::join_all(active_indices.iter().map(|&idx| {
                    let provider = providers[idx].as_ref();
                    let id = provider_key(provider).to_owned();
                    async move {
                        let res = this.read_cloud_copy(provider, password, records_ref).await;
                        (idx, id, res)
                    }
                }))
                .await
            };

            let mut round_entries: Vec<(usize, String, Option<CloudCopy>)> =
                Vec::with_capacity(pull_results.len());
            let mut next_active = Vec::with_capacity(pull_results.len());
            for (idx, id, res) in pull_results {
                match res {
                    Ok((copy, _)) => {
                        next_active.push(idx);
                        round_entries.push((idx, id, copy));
                    }
                    Err(error) => {
                        self.record_merge_failure(&id, &error);
                        if can_isolate && matches!(error, DomainError::Storage(_)) {
                            self.last_failed_providers.insert(id, error.to_string());
                            if first_storage_error.is_none() {
                                first_storage_error = Some(error);
                            }
                        } else {
                            return Err(error);
                        }
                    }
                }
            }
            active_indices = next_active;
            if !providers.is_empty() && active_indices.is_empty() {
                return Err(first_storage_error
                    .unwrap_or_else(|| storage("All cloud providers failed during sync.")));
            }

            let copies: Vec<(String, Option<CloudCopy>)> = round_entries
                .iter()
                .map(|(_, id, copy)| (id.clone(), copy.clone()))
                .collect();
            let active_providers: Providers = active_indices
                .iter()
                .map(|&idx| providers[idx].clone())
                .collect();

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
                let review = ReplicaReview::new(
                    finding,
                    strategy,
                    &local,
                    &records,
                    &copies,
                    &active_providers,
                )?;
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

            let same_copy = |copy: &CloudCopy,
                             state: &ConvergentSyncStateV2,
                             doc: &Value| {
                copy.modern
                    && &copy.state == state
                    && legacy::same_cloud_content(&copy.document, doc)
                    && copy.document.get("pluginSidecars").is_some()
                        == doc.get("pluginSidecars").is_some()
            };

            let mut verified = Vec::new();
            let mut pending_publish: Vec<(usize, String, Option<CloudCopy>)> = Vec::new();
            for (idx, id, prior) in round_entries {
                if let Some(existing) = prior
                    .as_ref()
                    .filter(|copy| same_copy(copy, &canonical, &outgoing))
                {
                    verified.push((id, existing.clone()));
                } else {
                    pending_publish.push((idx, id, prior));
                }
            }

            let mut complete = true;
            if !pending_publish.is_empty() {
                // Step 1: Re-read all providers that need an upload concurrently to detect
                // concurrent writes from peers before committing.
                let reread_results = {
                    let this: &SyncRuntime = &*self;
                    let records_ref = &records;
                    futures::future::join_all(pending_publish.iter().map(|(idx, id, _)| {
                        let provider = providers[*idx].as_ref();
                        let id = id.clone();
                        let idx = *idx;
                        async move {
                            let res = this.read_cloud_copy(provider, password, records_ref).await;
                            (idx, id, res)
                        }
                    }))
                    .await
                };

                let mut ready_to_push: Vec<(usize, String, Option<CloudCopy>, Option<WebDavCondition>)> =
                    Vec::new();
                for ((idx, id, res), (_, _, prior)) in
                    reread_results.into_iter().zip(pending_publish.into_iter())
                {
                    match res {
                        Ok((current, condition)) => {
                            if current.as_ref().map(|c| (&c.document, c.version))
                                != prior.as_ref().map(|c| (&c.document, c.version))
                            {
                                if let Some(c) = current {
                                    canonical = merge_convergent_sync_states(&canonical, &c.state)
                                        .map_err(blocked)?;
                                }
                                complete = false;
                            } else {
                                ready_to_push.push((idx, id, prior, condition));
                            }
                        }
                        Err(error) => {
                            self.record_merge_failure(&id, &error);
                            if can_isolate && matches!(error, DomainError::Storage(_)) {
                                self.last_failed_providers.insert(id, error.to_string());
                                if first_storage_error.is_none() {
                                    first_storage_error = Some(error);
                                }
                                active_indices.retain(|&i| i != idx);
                            } else {
                                return Err(error);
                            }
                        }
                    }
                }
                if !providers.is_empty() && active_indices.is_empty() {
                    return Err(first_storage_error
                        .unwrap_or_else(|| storage("All cloud providers failed during sync.")));
                }

                if complete && !ready_to_push.is_empty() {
                    // Encrypt each provider payload up front (preserving per-provider version).
                    let mut prepared_pushes = Vec::with_capacity(ready_to_push.len());
                    for (idx, id, prior, condition) in ready_to_push {
                        let version = prior
                            .as_ref()
                            .map_or(self.state.local_version, |s| s.version)
                            .checked_add(1)
                            .ok_or_else(|| blocked("Cloud revision exhausted"))?;
                        let wire = self.crypto.encrypt_cloud_document(
                            &outgoing,
                            key,
                            EncryptMeta {
                                version,
                                updated_at: stamp(),
                                device_id: self.state.device_id.clone(),
                                device_name: Some(self.state.device_name.clone()),
                                app_version: self.state.app_version.clone(),
                                sync_schema_version: Some(2),
                            },
                        )?;
                        prepared_pushes.push((
                            idx,
                            id,
                            domain_to_transport_synced(&wire),
                            condition,
                        ));
                    }

                    // Under normal merge strategies allow concurrent live Agent appends
                    // without aborting sync; keep strict snapshot checks for PreferCloud
                    // or explicit shrink-review confirmations.
                    let strict_chat_guard =
                        strategy == CloudSyncStrategy::PreferCloud || approval.is_some();
                    if strict_chat_guard {
                        self.check_chat_snapshot(&before)?;
                    } else {
                        self.check_chat_snapshot_allows_live_append(&before)?;
                    }
                    stop::begin_commit()?;

                    // Step 2: Push all ready providers concurrently under a single publication guard.
                    let push_results = {
                        let _publication = self.publication_guard()?;
                        let this: &SyncRuntime = &*self;
                        futures::future::join_all(prepared_pushes.iter().map(
                            |(idx, id, wire, condition)| {
                                let provider = providers[*idx].as_ref();
                                let id = id.clone();
                                let idx = *idx;
                                async move {
                                    let (res, review_update) = this
                                        .push_checked_under_guard(
                                            provider,
                                            wire,
                                            condition.as_ref(),
                                            None,
                                        )
                                        .await;
                                    (idx, id, res, review_update)
                                }
                            },
                        ))
                        .await
                    };

                    let mut pushed = Vec::with_capacity(push_results.len());
                    for (idx, id, res, review_update) in push_results {
                        if let Some(required) = review_update {
                            self.schedule.webdav_review_required = required;
                        }
                        match res {
                            Ok(resource) => {
                                resources.insert(id.clone(), resource);
                                pushed.push((idx, id));
                            }
                            Err(transport_err) => {
                                let error = storage(transport_err);
                                self.record_merge_failure(&id, &error);
                                if can_isolate {
                                    self.last_failed_providers.insert(id, error.to_string());
                                    if first_storage_error.is_none() {
                                        first_storage_error = Some(error);
                                    }
                                    active_indices.retain(|&i| i != idx);
                                } else {
                                    return Err(error);
                                }
                            }
                        }
                    }
                    if !providers.is_empty() && active_indices.is_empty() {
                        return Err(first_storage_error.unwrap_or_else(|| {
                            storage("All cloud providers failed during upload.")
                        }));
                    }

                    // Step 3: Verify all newly pushed providers concurrently.
                    if !pushed.is_empty() {
                        let verify_results = {
                            let this: &SyncRuntime = &*self;
                            let records_ref = &records;
                            futures::future::join_all(pushed.iter().map(|(idx, id)| {
                                let provider = providers[*idx].as_ref();
                                let id = id.clone();
                                let idx = *idx;
                                async move {
                                    let res =
                                        this.read_cloud_copy(provider, password, records_ref).await;
                                    (idx, id, res)
                                }
                            }))
                            .await
                        };

                        for (idx, id, res) in verify_results {
                            match res {
                                Ok((Some(copy), _)) => {
                                    if same_copy(&copy, &canonical, &outgoing) {
                                        verified.push((id, copy));
                                    } else {
                                        canonical =
                                            merge_convergent_sync_states(&canonical, &copy.state)
                                                .map_err(blocked)?;
                                        complete = false;
                                    }
                                }
                                Ok((None, _)) => {
                                    complete = false;
                                }
                                Err(error) => {
                                    self.record_merge_failure(&id, &error);
                                    if can_isolate && matches!(error, DomainError::Storage(_)) {
                                        self.last_failed_providers.insert(id, error.to_string());
                                        if first_storage_error.is_none() {
                                            first_storage_error = Some(error);
                                        }
                                        active_indices.retain(|&i| i != idx);
                                    } else {
                                        return Err(error);
                                    }
                                }
                            }
                        }
                        if !providers.is_empty() && active_indices.is_empty() {
                            return Err(first_storage_error.unwrap_or_else(|| {
                                storage("All cloud providers failed during verification.")
                            }));
                        }
                    }
                }
            }
            if !complete {
                continue;
            }
            stop::begin_commit()?;
            let latest = vault.cloud_payload_with_chats(self.include_chat_history)?;
            let latest_local = self.migration_local(&latest)?;
            let local_non_chat = Self::without_chat_fields(&local);
            let strict_local_check =
                strategy == CloudSyncStrategy::PreferCloud || approval.is_some();
            let live_chats_diverged = if legacy::same_cloud_content(&latest_local, &local) {
                false
            } else if !strict_local_check
                && legacy::same_cloud_content(&Self::without_chat_fields(&latest_local), &local_non_chat)
            {
                if self.include_chat_history {
                    Self::check_chat_snapshot_allows_live_append_against(&before, &latest)?;
                }
                true
            } else {
                return Err(blocked(
                    "Local data changed during sync. Retry to include the newer edits.",
                ));
            };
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
            let starting_local = self.observed_hosts(local.clone(), &outgoing_local)?;
            let local_applied = !legacy::same_cloud_content(&starting_local, &outgoing_local);
            let mut snapshot = if local_applied {
                if live_chats_diverged {
                    self.apply_replica_payload_merging_live_chats(
                        vault,
                        &before,
                        &local_non_chat,
                        &latest,
                        &outgoing,
                        key,
                        is_preserve_deletions_strategy(strategy),
                    )?;
                } else {
                    self.apply_replica_payload(vault, &latest, &outgoing, key)?;
                }
                let applied = vault.cloud_payload_with_chats(self.include_chat_history)?;
                self.observed_hosts(self.migration_local(&applied)?, &outgoing_local)?
            } else {
                starting_local
            };
            // When concurrent Agent writes were live-merged during commit, record the
            // actually-published chat snapshot in `records.local_snapshot` so
            // `pending_hashes()` sees the newer local messages and uploads them next cycle.
            if live_chats_diverged && self.include_chat_history {
                if let Some(obj) = snapshot.as_object_mut() {
                    if let Some(published_chats) = outgoing_local.get("aiSessions") {
                        obj.insert("aiSessions".into(), published_chats.clone());
                    } else {
                        obj.remove("aiSessions");
                    }
                }
            }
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
