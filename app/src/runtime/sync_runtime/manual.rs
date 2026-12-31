use super::*;
use crate::runtime::cloud_connections::SyncProviderCredentials;
use netcatty_domain::sync::{resolve_cloud_sync_conflict_action, CloudSyncConflictAction};

pub(crate) struct ManualResult {
    pub payload: Option<SyncPayload>,
    pub version: u64,
    pub resource_id: Option<String>,
    download: Option<ReviewedDownload>,
    reviewed: Option<history::WebDavReview>,
}

struct ReviewedDownload {
    provider: Arc<dyn CloudSyncService>,
    file: SyncedFile,
    remote: SyncPayload,
    record_history: bool,
}

impl ManualResult {
    pub(super) fn reviewed_download(
        provider: Arc<dyn CloudSyncService>,
        file: Option<SyncedFile>,
        remote: Option<SyncPayload>,
        payload: Option<SyncPayload>,
        reviewed: Option<history::WebDavReview>,
        record_history: bool,
    ) -> Result<Self, DomainError> {
        let (Some(file), Some(remote)) = (file, remote) else {
            return Err(DomainError::SyncBlocked("Cloud snapshot unavailable.".into()));
        };
        Ok(Self {
            payload,
            version: file.meta.version,
            resource_id: None,
            reviewed,
            download: Some(ReviewedDownload { provider, file, remote, record_history }),
        })
    }

    pub(crate) fn apply(
        self,
        runtime: &mut SyncRuntime,
        key: &DerivedMasterKey,
        credentials: &crate::runtime::cloud_connections::SyncProviderCredentials,
        apply_payload: impl FnOnce(SyncPayload) -> Result<(), DomainError>,
    ) -> Result<(u64, Option<String>), DomainError> {
        let received = self.payload.is_some();
        if let Some(download) = self.download {
            runtime.validate_key(key)?;
            let payload = self.payload.ok_or_else(|| {
                DomainError::SyncBlocked("The verified download could not be applied.".into())
            })?;
            apply_payload(payload)?;
            runtime.commit_reviewed_download(download, key, credentials)?;
        } else if let Some(payload) = self.payload {
            apply_payload(payload)?;
        }
        if let Some(review) = self.reviewed {
            review.complete(runtime)?;
        }
        if received {
            runtime.finish_download()?;
        }
        Ok((self.version, self.resource_id))
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct ReviewSnapshot {
    review: Option<history::WebDavReview>,
    signature: Option<String>,
    condition: Option<WebDavCondition>,
    context: [u8; 32],
}

impl ReviewSnapshot {
    pub(super) fn probe_pause(&self, condition: Option<&WebDavCondition>) -> Option<&history::WebDavReview> {
        self.review.as_ref().filter(|pause| {
            self.condition.as_ref() == condition && (pause.failed_create_probe() || condition.is_some_and(|c| pause.retryable(c)))
        })
    }
}

#[derive(Clone)]
pub(crate) enum ManualChoice {
    Sync,
    AutomaticWebDav,
    Resolve(ConflictResolution, ReviewSnapshot),
    ConfirmShrink(ShrinkFinding, ReviewSnapshot),
}

impl SyncRuntime {
    pub(crate) async fn pull_for_review(
        &mut self,
        provider: &dyn CloudSyncService,
        credentials: &SyncProviderCredentials,
        local: &SyncPayload,
        password: &str,
    ) -> Result<(Option<SyncedFile>, Option<SyncPayload>, Option<WebDavCondition>), DomainError> {
        use sha2::{Digest, Sha256};
        self.review_snapshot = None;
        let (file, condition) = stop::read(provider.pull_for_write())
            .await?
            .map_err(|e| {
                self.record_pull_error(provider, HistoryFailure::transport(&e.to_string()));
                DomainError::Storage(e.to_string())
            })?;
        let file = file.as_ref().map(transport_to_domain_synced);
        if file
            .as_ref()
            .is_some_and(|f| f.meta.sync_schema_version.is_some_and(|v| v > 1))
            || local.convergent_sync.is_some()
        {
            return Err(DomainError::SyncBlocked(
                "This vault requires convergent synchronization. Its data was preserved.".into(),
            ));
        }
        let id = cloud_key_rotation::provider_key(provider);
        let mut hash = Sha256::new();
        serde_json::to_writer(
            &mut hash,
            &(
                id,
                credentials,
                local,
                self.include_chat_history,
                self.state.strategy,
                self.gist_restore_pending.then(|| self.security_generation()),
            ),
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        self.review_snapshot = Some(ReviewSnapshot {
            review: self.webdav_review(provider)?,
            signature: create_synced_file_signature(file.as_ref()),
            condition: condition.clone(),
            context: hash.finalize().into(),
        });
        let remote = file
            .as_ref()
            .map(|file| {
                self.crypto
                    .decrypt_cloud_payload(file, password)
                    .inspect_err(|error| {
                        self.record_pull_error(provider, HistoryFailure::Decrypt);
                        if matches!(error, DomainError::DecryptionFailed) {
                            self.record_conflict_metadata(id, &file.meta);
                        }
                    })
            })
            .transpose()?;
        if remote
            .as_ref()
            .is_some_and(|payload| payload.convergent_sync.is_some())
        {
            return Err(DomainError::SyncBlocked(
                "This vault requires convergent synchronization. Its data was preserved.".into(),
            ));
        }
        Ok((file, remote, condition))
    }

    pub(super) fn check_drive_revision(
        &mut self,
        id: &str,
        file: &SyncedFile,
        remote: &SyncPayload,
        local: &SyncPayload,
        key: &DerivedMasterKey,
    ) -> Result<(), DomainError> {
        // A download may leave an older upload anchor. Use this provider's last payload,
        // not another mirror's global base or the version number alone.
        if !self.matches_provider_base(id, remote, key)? {
            self.record_conflict(id, local, remote, &file.meta);
            return Err(DomainError::SyncBlocked("Cloud snapshot changed. Review again.".into()));
        }
        Ok(())
    }

    // Old downloads persisted both plaintext baselines but left the previous upload's anchor.
    // Verify without repairing that anchor, including on the last read before an upload.
    pub(super) fn check_webdav_revision(
        &mut self,
        resource: &str,
        file: &SyncedFile,
        remote: &SyncPayload,
        local: &SyncPayload,
        key: &DerivedMasterKey,
    ) -> Result<bool, DomainError> {
        let anchor = self.remote_anchor("webdav");
        let path = anchor
            .and_then(|a| a.resource_id.as_deref())
            .map(|s| s.trim_start_matches('/'));
        let signature = create_synced_file_signature(Some(file));
        if path == Some(resource)
            && signature.is_some()
            && anchor.and_then(|a| a.signature.as_ref()) == signature.as_ref()
        {
            return Ok(false);
        }
        if path != Some(resource)
            || self.state.last_synced_base.as_ref() != Some(remote)
            || !self.matches_provider_base("webdav", remote, key)?
        {
            self.record_conflict("webdav", local, remote, &file.meta);
            return Err(DomainError::SyncBlocked(
                "WebDAV snapshot changed. Review the conflict in Sync settings.".into(),
            ));
        }
        Ok(canonical_payload_hash(local)? == canonical_payload_hash(remote)?)
    }

    fn commit_reviewed_download(
        &mut self,
        download: ReviewedDownload,
        key: &DerivedMasterKey,
        credentials: &SyncProviderCredentials,
    ) -> Result<(), DomainError> {
        let ReviewedDownload { provider, file, remote, record_history } = download;
        let id = cloud_key_rotation::provider_key(provider.as_ref());
        let resource_id = credentials.sync_resource_id(id);
        let hash = canonical_payload_hash(&remote)?;
        let encrypted = Self::encrypt_base(&remote, key)?;
        let old_version = self.state.local_version;
        let old_hash = self.state.last_content_hash.replace(hash);
        let old_base = self.encrypted_base.replace(encrypted);
        let old_anchor = self.remote_anchors.remove(id);
        self.state.local_version = old_version.max(file.meta.version);
        self.record_remote_anchor(id, resource_id, Some(&file));
        // Save the per-provider observation, encrypted base, anchor and version together.
        if let Err(error) = self.remember_legacy_provider(provider.as_ref(), &remote, key) {
            self.state.local_version = old_version;
            self.state.last_content_hash = old_hash;
            self.encrypted_base = old_base;
            self.remote_anchors.remove(id);
            if let Some(anchor) = old_anchor {
                self.remote_anchors.insert(id.into(), anchor);
            }
            return Err(error);
        }
        self.state.last_synced_base = Some(remote);
        if id == "webdav" {
            self.observe_webdav_snapshot(&file.meta, true);
        } else if self.state.local_version == file.meta.version {
            self.state.local_updated_at_ms = (file.meta.updated_at > 0).then_some(file.meta.updated_at);
        }
        if record_history {
            self.record_history(id, SyncHistoryAction::Download, file.meta.version, None, Some(&file));
        }
        Ok(())
    }

    #[cfg(test)]
    async fn manual_provider(
        &mut self,
        provider: Arc<dyn CloudSyncService>,
        local: &SyncPayload,
        password: &str,
        key: &DerivedMasterKey,
        last_provider_version: Option<u64>,
    ) -> Result<ManualResult, DomainError> {
        self.manual_provider_with_choice(
            provider,
            local,
            password,
            key,
            (last_provider_version, &SyncProviderCredentials::default()),
            ManualChoice::Sync,
        )
        .await
    }

    pub(crate) async fn manual_provider_with_choice(
        &mut self,
        provider: Arc<dyn CloudSyncService>,
        local: &SyncPayload,
        password: &str,
        key: &DerivedMasterKey,
        (last_provider_version, credentials): (Option<u64>, &SyncProviderCredentials),
        choice: ManualChoice,
    ) -> Result<ManualResult, DomainError> {
        stop::checkpoint()?;
        self.clear_pending_conflict();
        self.clear_blocked_finding();
        self.validate_key(key)?;
        let recovering = self.awaiting_download == Some(reset::Recovery::Legacy);
        if !recovering && !local.has_meaningful_cloud_data() && !(self.gist_restore_pending
            && matches!(choice, ManualChoice::Sync | ManualChoice::Resolve(ConflictResolution::UseRemote, _))) {
            return Err(DomainError::SyncBlocked(
                "Local vault is empty. Use Download to restore it.".into(),
            ));
        }
        self.unlock_sync_base(key)?;
        if self.gist_restore_pending {
            self.resolved_restore_slot = None;
            if self.pending_key_updates.contains_key(cloud_key_rotation::provider_key(provider.as_ref())) {
                return Err(DomainError::SyncBlocked("Finish the pending key update before reviewing this provider.".into()));
            }
        } else {
            self.finish_remote_key_update(provider.as_ref()).await?;
        }
        let (file, remote, condition) = self
            .pull_for_review(provider.as_ref(), credentials, local, password)
            .await?;
        // From here a verified review can persist checkpoint/history, publish,
        // and apply the result in another window. Never interrupt that unit.
        stop::begin_commit()?;
        let remote_version = file.as_ref().map(|file| file.meta.version);
        let id = cloud_key_rotation::provider_key(provider.as_ref());
        if let Some(file) = &file {
            self.restore_history_device(id, file);
        }
        let webdav_meta = file
            .as_ref()
            .filter(|_| id == "webdav")
            .map(|file| &file.meta);
        let mut action = resolve_cloud_sync_conflict_action(
            self.state.strategy,
            remote_version.is_some() && remote_version != last_provider_version,
            file.is_some(),
        );
        let snapshot = self.review_snapshot.as_ref();
        let retry = snapshot.filter(|_| !matches!(choice, ManualChoice::AutomaticWebDav))
            .and_then(|s| s.probe_pause(condition.as_ref()))
            .filter(|pause| condition.as_ref().is_some_and(|c| c.is_create() == file.is_none() && pause.retryable(c)))
            .cloned();
        let review = snapshot.filter(|_| retry.is_none()).and_then(|s| s.review.clone());
        if self.gist_restore_pending && matches!(choice, ManualChoice::Sync) {
            if let (Some(remote), Some(file)) = (&remote, &file) {
                self.record_conflict(id, local, remote, &file.meta);
            }
            return Err(DomainError::SyncBlocked("Review both copies and choose a sync direction.".into()));
        }
        if self.gist_restore_pending && matches!(choice, ManualChoice::ConfirmShrink(..)) {
            action = CloudSyncConflictAction::UploadLocal;
        }
        // A brand new destination has no snapshot to restore. Only seed it
        // with new vault entities after a successful read of an absent file.
        let seed = recovering && file.is_none() && last_provider_version.is_none()
            && review.is_none() && local.has_vault_entities()
            && matches!(choice, ManualChoice::Sync);
        if recovering {
            if remote.is_none() && !seed {
                return Err(DomainError::SyncBlocked("No cloud snapshot was available to download.".into()));
            }

        } else if let ManualChoice::Resolve(_, reviewed) | ManualChoice::ConfirmShrink(_, reviewed) =
            &choice
        {
            if Some(reviewed) != self.review_snapshot.as_ref() || reviewed.signature.is_none() {
                if let (Some(remote), Some(file)) = (&remote, &file) {
                    self.record_conflict(id, local, remote, &file.meta);
                }
                return Err(DomainError::SyncBlocked(
                    "Snapshot changed. Review again.".into(),
                ));
            }
        } else if review.is_some() {
            if let (Some(remote), Some(file)) = (&remote, &file) {
                self.record_conflict(id, local, remote, &file.meta);
            }
            return Err(DomainError::SyncBlocked("WebDAV upload paused. Review both copies in Sync settings.".into()));
        } else if let (Some(meta), Some(file), Some(remote)) = (webdav_meta, &file, &remote) {
            if remote_version == last_provider_version
                && self.check_webdav_revision(
                    &credentials.webdav_resource_id(),
                    file,
                    remote,
                    local,
                    key,
                )?
            {
                self.observe_webdav_snapshot(meta, true);
                return Ok(ManualResult {
                    payload: None,
                    version: meta.version,
                    resource_id: None,
                    reviewed: retry,
                    download: None,
                });
            }
        } else if matches!(id, "googleDrive" | "oneDrive") && remote_version == last_provider_version {
            if let (Some(file), Some(remote)) = (&file, &remote) {
                self.check_drive_revision(id, file, remote, local, key)?;
            }
        } else if matches!(id, "github" | "s3") && remote_version == last_provider_version {
            if let (Some(file), Some(remote)) = (&file, &remote) {
                let signature = self.review_snapshot.as_ref().and_then(|s| s.signature.as_deref());
                let resource = credentials.sync_resource_id(id);
                let decision = decide_remote_changed(
                    signature, resource.as_deref(), self.remote_anchor(id), true,
                );
                if signature.is_none() || decision.remote_changed {
                    // A peer can publish the same version. Only discard a local copy
                    // known to be unchanged; otherwise require a reviewed choice.
                    let local_hash = canonical_payload_hash(local)?;
                    if local_hash != canonical_payload_hash(remote)?
                        && (self.state.strategy == CloudSyncStrategy::PreferLocal
                            || !self.local_matches_observation(id, &local_hash, key)?)
                    {
                        self.record_conflict(id, local, remote, &file.meta);
                        return Err(DomainError::SyncBlocked("Cloud snapshot changed. Review again.".into()));
                    }
                    action = CloudSyncConflictAction::DownloadRemote;
                }
            }
        }
        if let ManualChoice::Resolve(resolution, _) = choice {
            action = match resolution {
                ConflictResolution::UseRemote => CloudSyncConflictAction::DownloadRemote,
                ConflictResolution::UseLocal => CloudSyncConflictAction::UploadLocal,
                ConflictResolution::AutoMerged => CloudSyncConflictAction::SmartMerge,
            };
        }
        if seed {
            action = CloudSyncConflictAction::UploadLocal;
        } else if recovering {
            action = CloudSyncConflictAction::DownloadRemote;
        }
        let mut apply = None;
        if let Some(remote) = &remote {
            if action != CloudSyncConflictAction::UploadLocal {
                let checkpoint =
                    create_recovery_checkpoint(local, &key.raw_key, Utc::now().timestamp_millis())?;
                self.persist_checkpoint_file(&checkpoint)?;
                let provider_base = self.legacy_base_for(provider.as_ref(), key, local)?;
                let base = provider_base.as_ref();
                let remote = heal_poisoned_secrets_for_merge(remote, local, base);
                let mut merged = if recovering {
                    // A reset is not a deletion. Preserve additions made before
                    // the first pull, including local bookmarks and chats.
                    reset::restore_collections(local, &remote)
                } else if action == CloudSyncConflictAction::DownloadRemote {
                    remote
                } else {
                    let local = heal_poisoned_secrets_for_merge(local, &remote, base);
                    merge_sync_payloads(
                        base,
                        &local,
                        &remote,
                        MergeSyncPayloadsOptions {
                            preserve_deletions: is_preserve_deletions_strategy(self.state.strategy),
                        },
                    )
                    .payload
                };
                if !self.include_chat_history {
                    merged.ai_sessions = local.ai_sessions.clone();
                } else {
                    merged.ai_sessions = netcatty_domain::sync::restore_local_chat_data(
                        local.ai_sessions.as_deref(),
                        merged.ai_sessions.as_deref(),
                    );
                }
                retain_local_host_last_connected_at(&mut merged.hosts, &local.hosts);
                merged.known_hosts = local.known_hosts.clone();
                merged.remote_desktop_certs = local.remote_desktop_certs.clone();
                apply = Some(apply_remote_with_checkpoint(
                    local,
                    &merged,
                    Some(&checkpoint),
                )?);
            }
        }
        if action == CloudSyncConflictAction::DownloadRemote {
            let record = id == "webdav" || remote_version != last_provider_version;
            return ManualResult::reviewed_download(provider, file, remote, apply, review.or(retry), record);
        }
        let previous_hash = self.state.last_content_hash.clone();
        let previous_version = self.state.local_version;
        if let Some(version) = remote_version {
            self.state.local_version = self.state.local_version.max(version);
        }
        // Compare against this provider, including a provider which has just been emptied.
        self.state.last_content_hash = remote.as_ref().map(canonical_payload_hash).transpose()?;
        let outgoing = apply.as_ref().unwrap_or(local);
        let force = matches!(choice, ManualChoice::ConfirmShrink(ref finding, _)
            if finding.suspicious && *finding == self.check_push_safety(outgoing, remote.as_ref()));
        match self
            .push_reviewed_payload(provider.clone(), local, outgoing, key, remote.as_ref(), condition.as_ref(), force, review.as_ref().or(retry.as_ref()), seed)
            .await
        {
            Ok(sent) if !sent.pushed && action == CloudSyncConflictAction::SmartMerge => {
                // A merge that only downloads must commit its anchor after the vault accepts it.
                self.state.last_content_hash = previous_hash;
                self.state.local_version = previous_version;
                let record = id == "webdav" || apply.as_ref().is_some_and(|payload| payload != local);
                ManualResult::reviewed_download(provider, file, remote, apply, review.or(retry), record)
            }
            Ok(sent) => {
                if sent.pushed && seed {
                    self.finish_download()?;
                }
                if sent.pushed
                    && webdav_meta.is_some()
                    && action == CloudSyncConflictAction::SmartMerge
                {
                    self.record_history(id, SyncHistoryAction::Merge, sent.version, None, None);
                }
                if !sent.pushed {
                    if let Some(remote) = remote {
                        self.encrypted_base = Some(Self::encrypt_base(&remote, key)?);
                        self.state.last_synced_base = Some(remote);
                        if id == "webdav" {
                            if let Some(file) = file.as_ref() {
                                self.record_remote_anchor(
                                    "webdav",
                                    Some(credentials.webdav_resource_id()),
                                    Some(file),
                                );
                            }
                        }
                        if let Some(base) = self.state.last_synced_base.clone() {
                            self.remember_legacy_provider(provider.as_ref(), &base, key)?;
                        }
                        if let Some(meta) = webdav_meta {
                            self.observe_webdav_snapshot(meta, true);
                        }
                    }
                }
                Ok(ManualResult {
                    payload: apply,
                    version: if sent.pushed {
                        sent.version
                    } else {
                        remote_version.unwrap_or(sent.version)
                    },
                    resource_id: sent.resource_id,
                    reviewed: if sent.pushed { review } else { review.or(retry) },
                    download: None,
                })
            }
            Err(error) => {
                self.state.last_content_hash = previous_hash;
                self.state.local_version = previous_version;
                // Only a rejected upload invalidates the reviewed snapshot, not a local safety block.
                if matches!(id, "googleDrive" | "oneDrive") && matches!(error, DomainError::SyncBlocked(_))
                    && self.state.sync_state == SyncState::Error
                {
                    if let Ok((Some(latest), Some(payload), _)) = self
                        .pull_for_review(provider.as_ref(), credentials, local, password).await
                    {
                        self.record_conflict(id, local, &payload, &latest.meta);
                    }
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
#[path = "manual_tests.rs"]
pub(super) mod tests;
