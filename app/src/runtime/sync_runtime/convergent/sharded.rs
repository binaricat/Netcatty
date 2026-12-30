//! Runtime bridge for three-domain cloud sync (Vault / Config / sharded AI Sessions).
//!
//! Keeps all shard/config encryption zero-knowledge (AES-256-GCM `SyncedFile`),
//! enforces recovery-safe upload ordering (Blobs -> Manifest -> Config -> Primary Vault),
//! seeds content-addressed lookup from local sessions to eliminate cold-start re-downloads,
//! and falls back gracefully to single-file inline sync on unsupported or restricted backends.

use std::collections::{HashMap, HashSet};

use futures::stream::{self, StreamExt};
use netcatty_domain::crypto::{DerivedMasterKey, EncryptMeta};
use netcatty_domain::models::SyncPayload;
use netcatty_domain::sync::sharded_domains::{
    build_sharded_publish_plan, extract_sync_domains_pointer, index_local_sessions_by_sha256,
    reconstruct_hydrated_document, should_use_sharded_domains, AiSessionBlobDocument,
    AiSessionsManifest, ConfigDomainDocument, RemoteDomainState,
};
use netcatty_domain::DomainError;
use netcatty_transport::traits::CloudSyncService;
use netcatty_transport::types::{SyncedFile as TransportSyncedFile, TransportError};
use serde_json::Value;

use super::{
    blocked, domain_to_transport_synced, provider_key, stamp, stop, storage,
    transport_to_domain_synced, CloudCopy, SyncRuntime,
};

const MAX_CACHED_CONFIGS: usize = 16;
const MAX_CACHED_MANIFESTS: usize = 16;
const MAX_CACHED_REMOTE_BLOBS: usize = 1024;
const SHARD_TRANSFER_CONCURRENCY: usize = 4;

/// In-memory content-addressed cache for decrypted immutable domain objects.
/// Keeps the complete per-sync local session hash index separate from the bounded
/// remote blob cache so histories up to/above 1,000 sessions never suffer eviction churn.
/// Never writes plaintext chat/config caches to disk.
#[derive(Default)]
pub(crate) struct DomainObjectCache {
    configs: HashMap<String, ConfigDomainDocument>,
    manifests: HashMap<String, AiSessionsManifest>,
    local_seed_blobs: HashMap<String, Value>,
    remote_blobs: HashMap<String, Value>,
    unsupported_providers: HashSet<String>,
}

impl DomainObjectCache {
    pub(crate) fn clear(&mut self) {
        self.configs.clear();
        self.manifests.clear();
        self.local_seed_blobs.clear();
        self.remote_blobs.clear();
    }

    fn insert_config(&mut self, sha256: String, doc: ConfigDomainDocument) {
        if self.configs.len() >= MAX_CACHED_CONFIGS && !self.configs.contains_key(&sha256) {
            self.configs.clear();
        }
        self.configs.insert(sha256, doc);
    }

    fn insert_manifest(&mut self, sha256: String, doc: AiSessionsManifest) {
        if self.manifests.len() >= MAX_CACHED_MANIFESTS && !self.manifests.contains_key(&sha256) {
            self.manifests.clear();
        }
        self.manifests.insert(sha256, doc);
    }

    fn get_blob(&self, sha256: &str) -> Option<&Value> {
        self.local_seed_blobs
            .get(sha256)
            .or_else(|| self.remote_blobs.get(sha256))
    }

    #[cfg(test)]
    pub(super) fn has_local_seed_blob(&self, sha256: &str) -> bool {
        self.local_seed_blobs.contains_key(sha256)
    }

    fn insert_remote_blob(&mut self, sha256: String, session: Value) {
        if self.local_seed_blobs.contains_key(&sha256) {
            return;
        }
        if self.remote_blobs.len() >= MAX_CACHED_REMOTE_BLOBS
            && !self.remote_blobs.contains_key(&sha256)
        {
            self.remote_blobs.clear();
        }
        self.remote_blobs.insert(sha256, session);
    }
}

fn is_sibling_unsupported_error(err: &TransportError) -> bool {
    match err {
        TransportError::Unsupported(_) => true,
        TransportError::Io(msg) | TransportError::Protocol(msg) | TransportError::Auth(msg) => {
            msg.contains("HTTP 403")
                || msg.contains("HTTP 404")
                || msg.contains("HTTP 405")
                || msg.contains("HTTP 501")
        }
        _ => false,
    }
}

impl SyncRuntime {
    /// Populate the complete local session hash index from the local device's existing AI sessions
    /// so unchanged remote shards resolve locally with 0 cloud GETs even after a cold restart
    /// and even when history exceeds 512 sessions.
    pub(super) fn seed_domain_cache_from_local(&self, local: &SyncPayload) {
        if !self.include_chat_history {
            self.domain_cache.lock().local_seed_blobs.clear();
            return;
        }
        let indexed = index_local_sessions_by_sha256(local.ai_sessions.as_deref());
        self.domain_cache.lock().local_seed_blobs = indexed;
    }

    pub(super) fn provider_wants_sharded_domains(
        &self,
        provider: &dyn CloudSyncService,
        outgoing: &Value,
        remote_already_sharded: bool,
    ) -> bool {
        if !provider.supports_multi_object() {
            return false;
        }
        let id = provider_key(provider);
        if !remote_already_sharded && self.domain_cache.lock().unsupported_providers.contains(id) {
            return false;
        }
        should_use_sharded_domains(outgoing, self.sharded_domains_enabled, remote_already_sharded)
    }

    /// Decrypt an auxiliary encrypted `SyncedFile` object fetched from a sibling key.
    fn decrypt_auxiliary_json<T: serde::de::DeserializeOwned>(
        &self,
        bytes: &[u8],
        password: &str,
        object_key: &str,
    ) -> Result<T, DomainError> {
        let transport_file: TransportSyncedFile = serde_json::from_slice(bytes).map_err(|e| {
            blocked(format!(
                "Invalid encrypted sync domain object '{object_key}': {e}"
            ))
        })?;
        let domain_file = transport_to_domain_synced(&transport_file);
        let value = self.crypto.decrypt_cloud_document(&domain_file, password)?;
        serde_json::from_value(value).map_err(|e| {
            blocked(format!(
                "Invalid sync domain payload '{object_key}': {e}"
            ))
        })
    }

    /// Encrypt an auxiliary domain document as a zero-knowledge AES-256-GCM `SyncedFile`.
    fn encrypt_auxiliary_json<T: serde::Serialize>(
        &self,
        doc: &T,
        key: &DerivedMasterKey,
    ) -> Result<Vec<u8>, DomainError> {
        let value = serde_json::to_value(doc).map_err(storage)?;
        let domain_file = self.crypto.encrypt_cloud_document(
            &value,
            key,
            EncryptMeta {
                version: 1,
                updated_at: stamp(),
                device_id: self.state.device_id.clone(),
                device_name: Some(self.state.device_name.clone()),
                app_version: self.state.app_version.clone(),
                sync_schema_version: None,
            },
        )?;
        let wire = domain_to_transport_synced(&domain_file);
        serde_json::to_vec(&wire).map_err(storage)
    }

    /// If `raw` contains a `syncDomains` pointer, fetch & decrypt any uncached Config,
    /// AI Sessions manifest, and AI Session blobs and reconstruct the complete cloud document.
    pub(crate) async fn hydrate_sharded_document(
        &self,
        provider: &dyn CloudSyncService,
        raw: Value,
        password: &str,
    ) -> Result<(Value, Option<RemoteDomainState>), DomainError> {
        let Some(pointer) = extract_sync_domains_pointer(&raw)? else {
            return Ok((raw, None));
        };

        // 1. Hydrate Config domain (if externalized).
        let config_doc = if let Some(cfg_ptr) = &pointer.config {
            let cached = self.domain_cache.lock().configs.get(&cfg_ptr.sha256).cloned();
            if let Some(doc) = cached {
                Some(doc)
            } else {
                let bytes = stop::read(provider.get_object(&cfg_ptr.object_key))
                    .await?
                    .map_err(storage)?
                    .ok_or_else(|| {
                        blocked(format!(
                            "Missing encrypted config object '{}'",
                            cfg_ptr.object_key
                        ))
                    })?;
                let doc: ConfigDomainDocument =
                    self.decrypt_auxiliary_json(&bytes, password, &cfg_ptr.object_key)?;
                self.domain_cache
                    .lock()
                    .insert_config(cfg_ptr.sha256.clone(), doc.clone());
                Some(doc)
            }
        } else {
            None
        };

        // 2. Hydrate AI Sessions manifest + missing content-addressed blobs.
        let mut blobs_by_sha256: HashMap<String, Value> = HashMap::new();
        let manifest = if let Some(ai_ptr) = &pointer.ai_sessions {
            let manifest = {
                let cached = self
                    .domain_cache
                    .lock()
                    .manifests
                    .get(&ai_ptr.manifest_sha256)
                    .cloned();
                if let Some(doc) = cached {
                    doc
                } else {
                    let bytes = stop::read(provider.get_object(&ai_ptr.manifest_key))
                        .await?
                        .map_err(storage)?
                        .ok_or_else(|| {
                            blocked(format!(
                                "Missing AI sessions manifest '{}'",
                                ai_ptr.manifest_key
                            ))
                        })?;
                    let doc: AiSessionsManifest =
                        self.decrypt_auxiliary_json(&bytes, password, &ai_ptr.manifest_key)?;
                    self.domain_cache
                        .lock()
                        .insert_manifest(ai_ptr.manifest_sha256.clone(), doc.clone());
                    doc
                }
            };

            let mut missing: Vec<(String, String)> = Vec::new();
            let mut seen_missing: HashSet<String> = HashSet::new();
            {
                let cache = self.domain_cache.lock();
                for entry in &manifest.sessions {
                    if let Some(session) = cache.get_blob(&entry.sha256) {
                        blobs_by_sha256.insert(entry.sha256.clone(), session.clone());
                    } else if seen_missing.insert(entry.sha256.clone()) {
                        missing.push((entry.sha256.clone(), entry.blob_key.clone()));
                    }
                }
            }

            if !missing.is_empty() {
                let fetched: Vec<Result<(String, Value), DomainError>> = stream::iter(missing)
                    .map(|(expected_sha, blob_key)| async move {
                        stop::checkpoint()?;
                        let bytes = stop::read(provider.get_object(&blob_key))
                            .await?
                            .map_err(storage)?
                            .ok_or_else(|| {
                                blocked(format!("Missing AI session shard '{blob_key}'"))
                            })?;
                        let blob: AiSessionBlobDocument =
                            self.decrypt_auxiliary_json(&bytes, password, &blob_key)?;
                        if blob.sha256 != expected_sha {
                            return Err(blocked(format!(
                                "AI session shard hash mismatch for '{blob_key}'"
                            )));
                        }
                        Ok((expected_sha, blob.session))
                    })
                    .buffer_unordered(SHARD_TRANSFER_CONCURRENCY)
                    .collect()
                    .await;

                let mut cache = self.domain_cache.lock();
                for item in fetched {
                    let (sha, session) = item?;
                    cache.insert_remote_blob(sha.clone(), session.clone());
                    blobs_by_sha256.insert(sha, session);
                }
            }
            Some(manifest)
        } else {
            None
        };

        let (hydrated, state) = reconstruct_hydrated_document(
            &raw,
            &pointer,
            config_doc.as_ref(),
            manifest.as_ref(),
            &blobs_by_sha256,
        )?;
        Ok((hydrated, Some(state)))
    }

    /// Prepare the primary wire document for `provider`.
    /// When sharded domains are active for this provider, uploads auxiliary E2EE objects in
    /// recovery-safe order (Blobs -> Manifest -> Config) BEFORE the caller pushes the primary
    /// Vault file, returning `(compact_vault_wire_doc, delayed_gc_candidates)`.
    /// Falls back transparently to inline single-file `outgoing` if the backend does not
    /// support multi-object storage or rejects sibling writes on first upgrade.
    pub(super) async fn prepare_wire_document_for_provider(
        &self,
        provider: &dyn CloudSyncService,
        outgoing: &Value,
        prior: Option<&CloudCopy>,
        key: &DerivedMasterKey,
    ) -> Result<(Value, Vec<String>), DomainError> {
        let remote_state = prior.and_then(|c| c.domain_state.as_ref());
        if !self.provider_wants_sharded_domains(provider, outgoing, remote_state.is_some()) {
            return Ok((outgoing.clone(), Vec::new()));
        }

        let plan = build_sharded_publish_plan(outgoing, remote_state, stamp())?;

        // Helper to run sibling put_object and distinguish unsupported/restricted backends
        // on initial upgrade from genuine transient storage errors.
        let id = provider_key(provider);
        let allow_inline_fallback = remote_state.is_none();

        // 1. Upload only new/changed immutable AI session blobs first (bounded concurrency).
        if !plan.blobs_to_upload.is_empty() {
            let mut encoded_blobs = Vec::with_capacity(plan.blobs_to_upload.len());
            for (blob_key, blob_doc) in &plan.blobs_to_upload {
                let bytes = self.encrypt_auxiliary_json(blob_doc, key)?;
                encoded_blobs.push((blob_key.clone(), bytes));
            }
            let results: Vec<Result<(), Result<TransportError, DomainError>>> =
                stream::iter(encoded_blobs)
                    .map(|(blob_key, bytes)| async move {
                        stop::checkpoint().map_err(Err)?;
                        provider.put_object(&blob_key, &bytes).await.map_err(Ok)
                    })
                    .buffer_unordered(SHARD_TRANSFER_CONCURRENCY)
                    .collect()
                    .await;
            for result in results {
                match result {
                    Ok(()) => {}
                    Err(Err(domain_err)) => return Err(domain_err),
                    Err(Ok(transport_err)) => {
                        if allow_inline_fallback && is_sibling_unsupported_error(&transport_err) {
                            self.domain_cache
                                .lock()
                                .unsupported_providers
                                .insert(id.to_owned());
                            return Ok((outgoing.clone(), Vec::new()));
                        }
                        return Err(storage(transport_err));
                    }
                }
            }
        }

        // 2. Upload immutable AI sessions manifest ONLY after all referenced blobs succeeded.
        if let Some((manifest_key, manifest_doc)) = &plan.manifest_to_upload {
            stop::checkpoint()?;
            let bytes = self.encrypt_auxiliary_json(manifest_doc, key)?;
            if let Err(transport_err) = provider.put_object(manifest_key, &bytes).await {
                if allow_inline_fallback && is_sibling_unsupported_error(&transport_err) {
                    self.domain_cache
                        .lock()
                        .unsupported_providers
                        .insert(id.to_owned());
                    return Ok((outgoing.clone(), Vec::new()));
                }
                return Err(storage(transport_err));
            }
        }

        // 3. Upload immutable Config domain object only when settings changed.
        if let Some((config_key, config_doc)) = &plan.config_to_upload {
            stop::checkpoint()?;
            let bytes = self.encrypt_auxiliary_json(config_doc, key)?;
            if let Err(transport_err) = provider.put_object(config_key, &bytes).await {
                if allow_inline_fallback && is_sibling_unsupported_error(&transport_err) {
                    self.domain_cache
                        .lock()
                        .unsupported_providers
                        .insert(id.to_owned());
                    return Ok((outgoing.clone(), Vec::new()));
                }
                return Err(storage(transport_err));
            }
        }

        Ok((plan.vault_wire_document, plan.gc_candidates))
    }

    /// Best-effort deletion of retired sibling objects past the 7-day orphan grace window.
    /// Called only after the new primary Vault revision has been committed and verified.
    pub(super) async fn run_best_effort_gc(
        &self,
        provider: &dyn CloudSyncService,
        gc_candidates: &[String],
    ) {
        if gc_candidates.is_empty() || !provider.supports_multi_object() {
            return;
        }
        for key in gc_candidates {
            if stop::checkpoint().is_err() {
                break;
            }
            let _ = provider.delete_object(key).await;
        }
    }
}
