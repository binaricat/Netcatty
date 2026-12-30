use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use netcatty_transport::types::CloudProviderKind;
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub(crate) enum RotationError {
    UnreadableRemote,
    Other(DomainError),
}

impl From<DomainError> for RotationError {
    fn from(error: DomainError) -> Self {
        Self::Other(error)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PendingUpdate {
    original_digest: String,
    replacement: SyncedFile,
}

pub(super) fn provider_key(provider: &dyn CloudSyncService) -> &str {
    match provider.provider() {
        CloudProviderKind::Plugin => provider.plugin_provider_id().expect("plugin provider has an id"),
        CloudProviderKind::GithubGist => "github",
        CloudProviderKind::WebDav => "webdav",
        CloudProviderKind::S3 => "s3",
        CloudProviderKind::GoogleDrive => "googleDrive",
        CloudProviderKind::OneDrive => "oneDrive",
    }
}

fn digest(file: &SyncedFile) -> Result<String, DomainError> {
    let bytes = serde_json::to_vec(file).map_err(|e| DomainError::Storage(e.to_string()))?;
    Ok(STANDARD.encode(Sha256::digest(bytes)))
}

impl SyncRuntime {
    pub(crate) fn pending_webdav_version(&self) -> Option<(u64, i64)> {
        let meta = &self.pending_key_updates.get("webdav")?.replacement.meta;
        Some((meta.version, meta.updated_at))
    }

    pub(super) fn restore_pending_webdav_timestamp(&mut self, password: &str) {
        let Some(plan) = self.pending_key_updates.get("webdav") else {
            return;
        };
        let Some(base) = self.state.last_synced_base.as_ref() else {
            return;
        };
        let file = &plan.replacement;
        if self.state.local_version == file.meta.version
            && file.meta.updated_at > 0
            && self
                .crypto
                .decrypt_cloud_payload(file, password)
                .is_ok_and(|payload| &payload == base)
        {
            self.state.local_updated_at_ms = Some(file.meta.updated_at);
        }
    }

    pub(super) fn prepare_remote_key_updates(
        &self,
        originals: &[(String, SyncedFile, serde_json::Value)],
        next: &DerivedMasterKey,
    ) -> Result<BTreeMap<String, PendingUpdate>, DomainError> {
        originals
            .iter()
            .map(|(id, file, hydrated)| {
                if netcatty_domain::sync::extract_sync_domains_pointer(hydrated)?.is_some() {
                    return Err(DomainError::SyncBlocked(
                        "Sharded remote domains must be hydrated before master-key rotation."
                            .into(),
                    ));
                }
                let mut replacement = self.crypto.encrypt_cloud_document(
                    hydrated,
                    next,
                    EncryptMeta {
                        version: file.meta.version,
                        updated_at: file.meta.updated_at,
                        device_id: file.meta.device_id.clone(),
                        device_name: file.meta.device_name.clone(),
                        app_version: file.meta.app_version.clone(),
                        sync_schema_version: file.meta.sync_schema_version,
                    },
                )?;
                replacement.meta.extras.clone_from(&file.meta.extras);
                Ok((
                    id.clone(),
                    PendingUpdate {
                        original_digest: digest(file)?,
                        replacement,
                    },
                ))
            })
            .collect()
    }

    pub(crate) async fn finish_remote_key_update(
        &mut self,
        provider: &dyn CloudSyncService,
    ) -> Result<(), DomainError> {
        self.require_unpaused_sync()?;
        let id = provider_key(provider);
        let Some(plan) = self.pending_key_updates.get(id) else {
            return Ok(());
        };
        let (current, condition) = provider
            .pull_for_write()
            .await
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let current = current.ok_or_else(|| {
            DomainError::SyncBlocked("The remote backup was removed during the key change.".into())
        })?;
        let current = transport_to_domain_synced(&current);
        if current != plan.replacement {
            if digest(&current)? != plan.original_digest {
                return Err(DomainError::SyncBlocked("The remote backup changed during the key change. Its newer contents were kept.".into()));
            }
            let wire = domain_to_transport_synced(&plan.replacement);
            self.push_with_history(provider, &wire, condition.as_ref(), None).await?;
        }
        let completed = self
            .pending_key_updates
            .remove(id)
            .expect("pending provider");
        if let Err(error) = self.persist_state() {
            self.pending_key_updates.insert(id.into(), completed);
            return Err(error);
        }
        Ok(())
    }

    /// Returns the usable new local key even when a remote write needs a retry.
    /// The durable retry record contains only ciphertext and a digest of the old ciphertext.
    pub(crate) async fn rotate_connected_keys(
        &mut self,
        old: &str,
        new: &str,
        providers: Vec<Arc<dyn CloudSyncService>>,
        payload: Option<&SyncPayload>,
    ) -> Result<(DerivedMasterKey, Vec<String>), RotationError> {
        if !providers.is_empty() {
            self.require_unpaused_sync()?;
        }
        let mut originals = Vec::new();
        for provider in &providers {
            self.finish_remote_key_update(provider.as_ref()).await?;
            if let Some(remote) = provider
                .pull()
                .await
                .map_err(|e| DomainError::Storage(e.to_string()))?
            {
                let file = transport_to_domain_synced(&remote);
                let map_decrypt_err = |error: DomainError| -> RotationError {
                    if matches!(error, DomainError::DecryptionFailed)
                        && self.state.master_key_config.as_ref().is_some_and(|cfg| {
                            self.crypto.verify_master_key_config(old, cfg)
                        })
                    {
                        RotationError::UnreadableRemote
                    } else {
                        error.into()
                    }
                };
                let raw = self
                    .crypto
                    .decrypt_cloud_document_raw(&file, old)
                    .map_err(map_decrypt_err)?;
                // Hydrate any sharded `syncDomains` objects under `old` so the rotated
                // replacement is a self-contained document encrypted under `new` (no stale
                // pointers left referencing old-key sibling objects).
                let (hydrated, _) = self
                    .hydrate_sharded_document(provider.as_ref(), raw, old)
                    .await
                    .map_err(map_decrypt_err)?;
                netcatty_domain::convergent_sync::envelope::validate_wire(
                    file.meta.sync_schema_version,
                    &hydrated,
                )
                .map_err(|e| DomainError::SyncBlocked(e.to_string()))?;
                originals.push((
                    provider_key(provider.as_ref()).to_owned(),
                    file,
                    hydrated,
                ));
            }
        }
        let mut merged = payload.cloned();
        let mut baseline = self.state.last_synced_base.clone();
        if let (true, Some(base), Some(original)) = (self.include_chat_history, &mut baseline, payload) {
            Self::restrict_chat_base(base, original, &[]);
        }
        for (_, _, hydrated) in &originals {
            if let Some(local) = merged.take() {
                let remote: SyncPayload = serde_json::from_value(hydrated.clone())
                    .map_err(|e| DomainError::Crypto(format!("invalid decrypted sync JSON: {e}")))?;
                merged = Some(
                    merge_sync_payloads(
                        baseline.as_ref(),
                        &local,
                        &remote,
                        MergeSyncPayloadsOptions::default(),
                    )
                    .payload,
                );
            }
        }
        if merged
            .as_ref()
            .is_some_and(|p| !find_sync_payload_encrypted_credential_paths(p).is_empty())
        {
            return Err(DomainError::SyncBlocked(
                "Unlock all saved credentials before changing the master key.".into(),
            )
            .into());
        }
        let key = self.rotate_with_hydrated_remote_files(old, new, &originals)?;
        self.domain_cache.lock().clear();
        let mut errors = Vec::new();
        for provider in providers {
            let id = provider_key(provider.as_ref()).to_owned();
            let outcome = async {
                let expected = self.pending_key_updates.get(&id).map(|p| p.replacement.clone());
                self.finish_remote_key_update(provider.as_ref()).await?;
                if let (Some(original), Some(local)) = (payload, &merged) {
                    let (wire, condition) = provider.pull_for_write().await
                        .map_err(|e| DomainError::Storage(e.to_string()))?;
                    let file = wire.as_ref().map(transport_to_domain_synced);
                    if id == "webdav" && file != expected {
                        return Err(DomainError::SyncBlocked("WebDAV backup changed after key rotation. Review again.".into()));
                    }
                    let remote = file.as_ref().map(|f| self.crypto.decrypt_cloud_payload(f, new)).transpose()?;
                    self.push_reviewed_payload(provider, original, local, &key, remote.as_ref(), condition.as_ref(), true, None, false)
                        .await?;
                }
                Ok::<_, DomainError>(())
            }
            .await;
            if let Err(e) = outcome {
                errors.push(format!("{id}: {e}"));
            }
        }
        Ok((key, errors))
    }
}
