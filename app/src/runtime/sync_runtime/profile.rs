//! Synchronize this profile without requiring its settings window to stay open.
use super::convergent::VerifiedProvider;
use netcatty_sync_core::Tick;
use super::*;
use crate::runtime::{
    cloud_connections::{self, Connection, SyncProviderCredentials, build_sync_provider_config},
    settings_runtime::SettingsRuntime,
    vault_runtime::VaultRuntime,
};

struct Mirror {
    id: String,
    connection: Connection,
    credentials: SyncProviderCredentials,
    provider: Arc<dyn CloudSyncService>,
}

impl Mirror {
    fn verified(
        &mut self,
        settings: &mut SettingsRuntime,
        vault: &VaultRuntime,
        result: VerifiedProvider,
    ) -> Result<(), DomainError> {
        if self.connection.last_version == Some(result.version)
            && result.resource_id.as_ref().is_none_or(|id| {
                id == &self.credentials.github_gist_id || id == &self.credentials.google_file_id
            })
        {
            return Ok(());
        }
        if let Some(resource) = result.resource_id {
            match self.id.as_str() {
                "github" => self.credentials.github_gist_id = resource,
                "google" => self.credentials.google_file_id = resource,
                _ => {}
            }
        }
        let mut display = self.connection.clone();
        display.last_version = Some(result.version);
        display.last_sync_ms = Some(Utc::now().timestamp_millis() as u64);
        cloud_connections::save_connection(
            settings,
            vault,
            &self.id,
            &self.credentials,
            display.clone(),
            Some(&self.connection.credential_slot),
        )?;
        // Refresh the in-memory Connection (including its newly derived credential_slot,
        // last_version, and last_sync_ms) so a follow-up OAuth catch-up round can safely
        // verify this mirror again without submitting a stale credential slot.
        if let Some(updated) = cloud_connections::list(settings).remove(&self.id) {
            self.connection = updated;
        } else {
            self.connection = display;
        }
        Ok(())
    }
    fn rebuild_provider(&mut self) -> Result<(), DomainError> {
        self.provider = build_mirror_provider(&self.id, &self.credentials)?;
        Ok(())
    }

    async fn refresh_if_needed(
        &mut self,
        settings: &mut SettingsRuntime,
        vault: &VaultRuntime,
        force: bool,
    ) -> Result<bool, DomainError> {
        if !cloud_connections::is_oauth_provider(&self.id) {
            return Ok(false);
        }
        if !force
            && !cloud_connections::oauth_token_needs_proactive_refresh(
                &self.id,
                &self.credentials,
                Utc::now().timestamp_millis(),
            )
        {
            return Ok(false);
        }
        let refreshed = cloud_connections::refresh_and_persist_oauth_connection(
            &self.id,
            &mut self.connection,
            &mut self.credentials,
            settings,
            vault,
        )
        .await?;
        if refreshed {
            self.rebuild_provider()?;
        }
        Ok(refreshed)
    }
}

fn build_mirror_provider(
    id: &str,
    credentials: &SyncProviderCredentials,
) -> Result<Arc<dyn CloudSyncService>, DomainError> {
    let config =
        build_sync_provider_config(id, credentials).map_err(DomainError::Validation)?;
    let provider = SyncRuntime::build_provider(&config)?;
    #[cfg(test)]
    let provider: Arc<dyn CloudSyncService> = match (credentials.drive_loopback_port, config) {
        (Some(port), SyncProviderConfig::GoogleDrive { access_token, file_id, filename }) =>
            Arc::new(GoogleDriveSyncProvider::new(access_token, file_id, filename).unwrap().with_loopback_port(port)),
        (Some(port), SyncProviderConfig::OneDrive { access_token, filename }) =>
            Arc::new(OneDriveSyncProvider::new(access_token, filename).unwrap().with_loopback_port(port)),
        _ => provider,
    };
    Ok(provider)
}

fn mirrors(host: &cloud_connections::plugin::Host, mut connections: BTreeMap<String, Connection>, vault: &VaultRuntime) -> Result<Vec<Mirror>, DomainError> {
    let mut mirrors = Vec::new();
    let plugins = if connections.keys().any(|id| netcatty_domain::models::is_plugin_cloud_provider_id(id)) {
        host.upgrade().ok_or_else(||DomainError::SyncBlocked(cloud_connections::plugin::UNAVAILABLE.into()))?
            .providers("sync", "en").map_err(|_|DomainError::SyncBlocked(cloud_connections::plugin::UNAVAILABLE.into()))?
    } else {Vec::new()};
    let plugin_ids = connections.keys().filter(|id| netcatty_domain::models::is_plugin_cloud_provider_id(id)).cloned().collect::<Vec<_>>();
    for id in ["github", "google", "onedrive", "webdav", "s3"].into_iter().chain(plugin_ids.iter().map(String::as_str)) {
        let Some(connection) = connections.remove(id) else {
            continue;
        };
        let credentials = vault
            .cloud_credentials(&connection.credential_slot)?
            .ok_or_else(|| DomainError::Storage("Saved cloud credentials are missing".into()))?;
        let provider = if netcatty_domain::models::is_plugin_cloud_provider_id(id) {
            let config = cloud_connections::plugin::config(host, plugins.iter().find(|item| item.provider_id==id), id, &credentials)
                .map_err(DomainError::SyncBlocked)?;
            SyncRuntime::build_provider(&config)?
        } else {
            build_mirror_provider(id, &credentials)?
        };
        mirrors.push(Mirror {
            id: id.into(),
            connection,
            credentials,
            provider,
        });
    }
    Ok(mirrors)
}

// A later mirror can fail after an earlier download has already reached disk.
#[derive(Default)]
pub(crate) struct ProfileProgress {
    pub applied: bool,
    pub uploaded: bool,
    // Absent means this round did not reach the provider; None means it recovered.
    pub checked: BTreeMap<String, Option<String>>,
}

impl SyncRuntime {
    pub(crate) async fn sync_profile(
        &mut self,
        vault: &mut VaultRuntime,
        settings: &mut SettingsRuntime,
        progress: &mut ProfileProgress,
        automatic: Option<Tick>,
    ) -> Result<(), DomainError> {
        stop::checkpoint()?;
        let (key, password) = self.unlocked_credentials().ok_or_else(|| {
            DomainError::SyncBlocked("Unlock the master key to sync this vault".into())
        })?;
        if self.gist_restore_pending {
            if automatic.is_some() { return Ok(()); }
            return Err(DomainError::SyncBlocked("Review one provider in Sync settings after restoring history.".into()));
        }
        let replica = self.replica_status(&key)?.0;
        let connections = cloud_connections::list(settings);
        let mut mirrors = mirrors(&self.plugin_host, connections, vault)?;
        if mirrors.is_empty() {
            return Err(DomainError::SyncBlocked(
                "Connect a cloud provider first.".into(),
            ));
        }
        self.include_chat_history = settings.sync_chat_history();
        if replica {
            let can_isolate = mirrors.len() > 1;
            let mut active_ids = Vec::with_capacity(mirrors.len());
            let mut first_refresh_error: Option<DomainError> = None;
            for mirror in &mut mirrors {
                stop::checkpoint()?;
                match mirror.refresh_if_needed(settings, vault, false).await {
                    Ok(_) => {
                        stop::checkpoint()?;
                        active_ids.push(mirror.id.clone());
                    }
                    Err(error) if can_isolate && !matches!(error, DomainError::SyncStopped) => {
                        progress
                            .checked
                            .insert(mirror.id.clone(), Some(error.to_string()));
                        if first_refresh_error.is_none() {
                            first_refresh_error = Some(error);
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            if active_ids.is_empty() {
                if let Some(error) = first_refresh_error {
                    return Err(error);
                }
            }
            let providers: convergent::Providers = mirrors
                .iter()
                .filter(|m| active_ids.contains(&m.id))
                .map(|m| m.provider.clone())
                .collect();
            let verified = match self
                .sync_replica(&providers, vault, &password, &key)
                .await
            {
                Ok(verified) => verified,
                Err(error) if cloud_connections::is_oauth_unauthorized_error(&error.to_string()) => {
                    let mut any_refreshed = false;
                    for mirror in &mut mirrors {
                        if active_ids.contains(&mirror.id)
                            && mirror.refresh_if_needed(settings, vault, true).await?
                        {
                            any_refreshed = true;
                        }
                    }
                    if any_refreshed {
                        let providers = mirrors
                            .iter()
                            .filter(|m| active_ids.contains(&m.id))
                            .map(|m| m.provider.clone())
                            .collect();
                        self.sync_replica(&providers, vault, &password, &key).await?
                    } else {
                        return Err(error);
                    }
                }
                Err(error) => return Err(error),
            };
            let first_round_failed = self.last_failed_providers.clone();
            progress.applied |= verified.iter().any(|result| result.local_applied);
            progress.uploaded |= verified.iter().any(|result| result.resource_id.is_some());
            for result in verified {
                if let Some(mirror) = mirrors
                    .iter_mut()
                    .find(|m| cloud_key_rotation::provider_key(m.provider.as_ref()) == result.id)
                {
                    mirror.verified(settings, vault, result).inspect_err(|error| {
                        progress.checked.insert(mirror.id.clone(), Some(error.to_string()));
                    })?;
                    progress.checked.insert(mirror.id.clone(), None);
                }
            }
            // If one provider in a multi-provider batch failed with an expired OAuth token
            // while others succeeded, refresh that provider once and run a catch-up round,
            // accumulating progress from both rounds and propagating any fatal errors.
            let oauth_failed_keys: Vec<String> = first_round_failed
                .iter()
                .filter(|(_, err)| cloud_connections::is_oauth_unauthorized_error(err))
                .map(|(id, _)| id.clone())
                .collect();
            let mut remaining_failures = first_round_failed;
            if !oauth_failed_keys.is_empty() {
                let mut any_refreshed = false;
                for mirror in &mut mirrors {
                    if oauth_failed_keys.iter().any(|id| {
                        id == cloud_key_rotation::provider_key(mirror.provider.as_ref())
                    }) {
                        if let Ok(true) = mirror.refresh_if_needed(settings, vault, true).await {
                            any_refreshed = true;
                        }
                    }
                }
                if any_refreshed {
                    let providers = mirrors
                        .iter()
                        .filter(|m| active_ids.contains(&m.id))
                        .map(|m| m.provider.clone())
                        .collect();
                    match self.sync_replica(&providers, vault, &password, &key).await {
                        Ok(retried) => {
                            progress.applied |= retried.iter().any(|result| result.local_applied);
                            progress.uploaded |=
                                retried.iter().any(|result| result.resource_id.is_some());
                            remaining_failures = self.last_failed_providers.clone();
                            for result in retried {
                                if let Some(mirror) = mirrors.iter_mut().find(|m| {
                                    cloud_key_rotation::provider_key(m.provider.as_ref())
                                        == result.id
                                }) {
                                    mirror.verified(settings, vault, result).inspect_err(
                                        |error| {
                                            progress
                                                .checked
                                                .insert(mirror.id.clone(), Some(error.to_string()));
                                        },
                                    )?;
                                    progress.checked.insert(mirror.id.clone(), None);
                                }
                            }
                        }
                        Err(retry_error) if matches!(retry_error, DomainError::Storage(_)) => {
                            for failed_key in &oauth_failed_keys {
                                remaining_failures
                                    .insert(failed_key.clone(), retry_error.to_string());
                            }
                        }
                        Err(fatal_error) => return Err(fatal_error),
                    }
                }
            }
            for (failed_key, failed_err) in &remaining_failures {
                if let Some(mirror) = mirrors.iter().find(|m| {
                    cloud_key_rotation::provider_key(m.provider.as_ref()) == failed_key.as_str()
                }) {
                    progress
                        .checked
                        .insert(mirror.id.clone(), Some(failed_err.clone()));
                }
            }
            return Ok(());
        }
        let recovering = self.recovering_vault();
        let mut inspect = automatic == Some(Tick::Inspect) && mirrors.len() > 1;
        let mut errors = Vec::new();
        for mirror in &mut mirrors {
            if let Err(stopped) = stop::next_unit() {
                if errors.is_empty() { return Err(stopped); }
                break;
            }
            if automatic.is_some() && mirror.id == "webdav" {
                let pause = self.webdav_review(mirror.provider.as_ref())?;
                if self.schedule.webdav_review_required || pause.is_some() {
                    let reason = if pause.is_some_and(|p| p.probe_failed()) {
                        "WebDAV conditional PUT could not be verified. Upload stopped; check server support."
                    } else {
                        "WebDAV upload paused. Review both copies and sync manually."
                    };
                    let error = DomainError::SyncBlocked(reason.into());
                    progress.checked.insert(mirror.id.clone(), Some(error.to_string()));
                    errors.push((&mirror.connection.name, error));
                    continue;
                }
            }
            let mut refreshed_this_mirror;
            match mirror.refresh_if_needed(settings, vault, false).await {
                Ok(did_refresh) => refreshed_this_mirror = did_refresh,
                Err(error) => {
                    progress.checked.insert(mirror.id.clone(), Some(error.to_string()));
                    errors.push((&mirror.connection.name, error));
                    continue;
                }
            }
            stop::checkpoint()?;
            let before = vault.cloud_payload_with_chats(self.include_chat_history)?;
            // An unchanged or unreachable first mirror says nothing about the others.
            // Once a change starts a sync, keep the existing downstream merge order.
            if inspect {
                let inspected = match self.inspect_mirror(mirror, &before, &key, &password, false).await {
                    Err(error)
                        if !refreshed_this_mirror
                            && cloud_connections::is_oauth_provider(&mirror.id)
                            && cloud_connections::is_oauth_unauthorized_error(&error.to_string()) =>
                    {
                        match mirror.refresh_if_needed(settings, vault, true).await {
                            Ok(true) => {
                                refreshed_this_mirror = true;
                                self.inspect_mirror(mirror, &before, &key, &password, false).await
                            }
                            Ok(false) => Err(error),
                            Err(refresh_err) => Err(refresh_err),
                        }
                    }
                    other => other,
                };
                match inspected {
                    Ok(CloudInspection::Unchanged) => {
                        progress.checked.insert(mirror.id.clone(), None);
                        continue;
                    }
                    Ok(CloudInspection::Changed) => inspect = false,
                    Ok(_) => return Err(DomainError::SyncBlocked("Review recovery again.".into())),
                    Err(DomainError::SyncStopped) => {
                        if errors.is_empty() { return Err(DomainError::SyncStopped); }
                        break;
                    }
                    Err(error) => {
                        progress.checked.insert(mirror.id.clone(), Some(error.to_string()));
                        errors.push((&mirror.connection.name, error));
                        if matches!(mirror.id.as_str(), "webdav" | "google" | "onedrive") && self.state.pending_conflict.is_some() {
                            break;
                        }
                        continue;
                    }
                }
            }
            let sync_outcome = match self
                .manual_provider_with_choice(
                    mirror.provider.clone(),
                    &before,
                    &password,
                    &key,
                    (mirror.connection.last_version, &mirror.credentials),
                    if automatic.is_some() && mirror.id == "webdav" {
                        ManualChoice::AutomaticWebDav
                    } else {
                        ManualChoice::Sync
                    },
                )
                .await
            {
                Err(error)
                    if !refreshed_this_mirror
                        && cloud_connections::is_oauth_provider(&mirror.id)
                        && cloud_connections::is_oauth_unauthorized_error(&error.to_string()) =>
                {
                    match mirror.refresh_if_needed(settings, vault, true).await {
                        Ok(true) => {
                            self.manual_provider_with_choice(
                                mirror.provider.clone(),
                                &before,
                                &password,
                                &key,
                                (mirror.connection.last_version, &mirror.credentials),
                                ManualChoice::Sync,
                            )
                            .await
                        }
                        Ok(false) => Err(error),
                        Err(refresh_err) => Err(refresh_err),
                    }
                }
                other => other,
            };
            match sync_outcome {
                Ok(synced) => {
                    let include_chats = self.include_chat_history;
                    let (version, resource_id) = synced.apply(self, &key, &mirror.credentials, |payload| {
                        vault.apply_manual_merge(&before, payload, include_chats)?;
                        progress.applied = true;
                        Ok(())
                    }).inspect_err(|e| { progress.checked.insert(mirror.id.clone(), Some(e.to_string())); })?;
                    mirror.verified(
                        settings,
                        vault,
                        VerifiedProvider {
                            id: mirror.id.clone(),
                            version,
                            resource_id,
                            local_applied: progress.applied,
                        },
                    ).inspect_err(|e| { progress.checked.insert(mirror.id.clone(), Some(e.to_string())); })?;
                    progress.applied = true;
                    progress.checked.insert(mirror.id.clone(), None);
                    if recovering {
                        break;
                    }
                }
                Err(DomainError::SyncStopped) => {
                    if errors.is_empty() { return Err(DomainError::SyncStopped); }
                    break;
                }
                Err(error) => {
                    progress.checked.insert(mirror.id.clone(), Some(error.to_string()));
                    errors.push((&mirror.connection.name, error));
                    if matches!(mirror.id.as_str(), "webdav" | "google" | "onedrive") && self.state.pending_conflict.is_some() {
                        break;
                    }
                }
            }
        }
        match errors.len() {
            0 => Ok(()),
            1 => Err(errors.pop().unwrap().1),
            _ => Err(DomainError::SyncBlocked(errors.into_iter()
                .map(|(name, error)| format!("{name}: {error}"))
                .collect::<Vec<_>>().join("\n"))),
        }
    }
}

impl VaultRuntime {
    pub(crate) fn apply_manual_merge(
        &mut self,
        before: &SyncPayload,
        mut merged: SyncPayload,
        include_chats: bool,
    ) -> Result<(), DomainError> {
        let latest = self.cloud_payload_with_chats(include_chats)?;
        if &latest != before {
            merged = merge_sync_payloads(
                Some(before),
                &latest,
                &merged,
                MergeSyncPayloadsOptions {
                    preserve_deletions: false,
                },
            )
            .payload;
            merged.known_hosts = latest.known_hosts.clone();
            merged.remote_desktop_certs = latest.remote_desktop_certs.clone();
            retain_local_host_last_connected_at(&mut merged.hosts, &latest.hosts);
            merged.ai_sessions = if include_chats {
                netcatty_domain::sync::restore_local_chat_data(
                    latest.ai_sessions.as_deref(),
                    merged.ai_sessions.as_deref(),
                )
            } else {
                latest.ai_sessions.clone()
            };
        }
        self.replace_payload_if_chats_unchanged(merged, &latest)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecoveryPreview {
    pub hosts: usize,
    pub keys: usize,
    pub proxies: usize,
    pub snippets: usize,
    pub notes: usize,
    digest: String,
}

impl RecoveryPreview {
    fn from(payload: &SyncPayload) -> Result<Self, DomainError> {
        Ok(Self {
            hosts: payload.hosts.len(),
            keys: payload.keys.len(),
            proxies: payload.proxy_profiles.len(),
            snippets: payload.snippets.len(),
            notes: payload.notes.len(),
            digest: canonical_payload_hash(payload)?,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloudInspection {
    Unchanged,
    Changed,
    InspectMirrors,
    Paused,
    Recovery(RecoveryPreview),
}

impl SyncRuntime {
    /// Only a single legacy mirror has an unambiguous acknowledged base.
    /// Replica snapshots can contain local conflict resolutions awaiting upload.
    pub(crate) fn edits_match_synced_profile(
        &self,
        vault: &VaultRuntime,
        settings: &SettingsRuntime,
    ) -> Result<bool, DomainError> {
        if self.state.last_synced_base.is_none()
            || self.state.pending_conflict.is_some()
            || self.awaiting_download.is_some()
        {
            return Ok(false);
        }
        let connections = cloud_connections::list(settings);
        if connections.len() != 1
            || connections.values().next().and_then(|c| c.last_version) != Some(self.state.local_version)
        {
            return Ok(false);
        }
        let (key, _) = self.unlocked_credentials().ok_or(DomainError::DecryptionFailed)?;
        if self.replica_status(&key)?.0 {
            return Ok(false);
        }
        let (current, base) = self.pending_hashes(vault)?;
        Ok(base.as_deref() == Some(current.as_str()))
    }

    pub(crate) async fn inspect_profile(
        &mut self,
        vault: &VaultRuntime,
        settings: &SettingsRuntime,
    ) -> Result<CloudInspection, DomainError> {
        stop::checkpoint()?;
        let (key, password) = self
            .unlocked_credentials()
            .ok_or_else(|| DomainError::SyncBlocked("Unlock sync first.".into()))?;
        if self.replica_paused || self.gist_restore_pending {
            return Ok(CloudInspection::Paused);
        }
        let replica = self.replica_status(&key)?.0;
        let mirrors = mirrors(&self.plugin_host, cloud_connections::list(settings), vault)?;
        let Some(first) = mirrors.first() else {
            return Ok(CloudInspection::Paused);
        };
        self.include_chat_history = settings.sync_chat_history();
        let local = vault.cloud_payload_with_chats(self.include_chat_history)?;
        if let Some(dav) = mirrors.iter().find(|m| m.id == "webdav") {
            if (self.schedule.webdav_review_required || self.webdav_review(dav.provider.as_ref())?.is_some())
                && (replica || mirrors.len() == 1 || !local.has_vault_entities())
            {
                return Ok(CloudInspection::Paused);
            }
        }
        if replica {
            if !local.has_vault_entities() {
                let providers = mirrors.iter().map(|m| m.provider.clone()).collect();
                if let Some(payload) = self
                    .preview_replica_recovery(&providers, &password, &key)
                    .await?
                {
                    if payload.has_vault_entities() {
                        return Ok(CloudInspection::Recovery(RecoveryPreview::from(&payload)?));
                    }
                }
            }
            return Ok(CloudInspection::Changed);
        }
        // Empty-vault recovery is confirmed against the primary mirror in restore_preview.
        if mirrors.len() > 1 && local.has_vault_entities() {
            return Ok(CloudInspection::InspectMirrors);
        }
        self.inspect_mirror(first, &local, &key, &password, mirrors.len() == 1).await
    }

    async fn inspect_mirror(
        &mut self,
        mirror: &Mirror,
        local: &SyncPayload,
        key: &DerivedMasterKey,
        password: &str,
        sole_mirror: bool,
    ) -> Result<CloudInspection, DomainError> {
        self.finish_remote_key_update(mirror.provider.as_ref())
            .await?;
        let pkey = cloud_key_rotation::provider_key(mirror.provider.as_ref());
        let credentials = &mirror.credentials;
        let current_resource_id = credentials.sync_resource_id(pkey);
        let Some(file) = stop::read(mirror.provider.pull_verified())
            .await?
            .map_err(|e| DomainError::Storage(e.to_string()))?
        else {
            let decision = decide_remote_changed(
                None,
                current_resource_id.as_deref(),
                self.remote_anchor(pkey),
                false,
            );
            return Ok(if decision.remote_changed {
                CloudInspection::Changed
            } else {
                CloudInspection::Unchanged
            });
        };
        let file = transport_to_domain_synced(&file);
        let current_sig = create_synced_file_signature(Some(&file));
        let payload = self.crypto.decrypt_cloud_payload(&file, password)?;
        if payload.convergent_sync.is_some() || file.meta.sync_schema_version == Some(2) {
            return Err(DomainError::SyncBlocked(
                "Review the multi-device sync in Settings first.".into(),
            ));
        }
        if mirror.id == "webdav" {
            let matches_base = self.state.last_synced_base.as_ref() == Some(&payload);
            self.observe_webdav_snapshot(&file.meta, matches_base);
        } else if sole_mirror && mirror.id == "s3" {
            self.state.remote_version = file.meta.version;
            self.state.remote_updated_at_ms = (file.meta.updated_at > 0).then_some(file.meta.updated_at);
        }
        self.restore_history_device(pkey, &file);
        if !local.has_vault_entities() && payload.has_vault_entities() {
            return Ok(CloudInspection::Recovery(RecoveryPreview::from(&payload)?));
        }
        if mirror.id == "webdav" && mirror.connection.last_version == Some(file.meta.version) {
            self.check_webdav_revision(
                &credentials.webdav_resource_id(), &file, &payload, local, key,
            )?;
            // Local edits are handled by the edit timer or explicit Sync, not by unlocking.
            return Ok(CloudInspection::Unchanged);
        }
        if matches!(pkey, "googleDrive" | "oneDrive")
            && mirror.connection.last_version == Some(file.meta.version)
        {
            self.check_drive_revision(pkey, &file, &payload, local, key)?;
        }
        let decision = decide_remote_changed(
            current_sig.as_deref(),
            current_resource_id.as_deref(),
            self.remote_anchor(pkey),
            true,
        );
        Ok(if decision.remote_changed {
            CloudInspection::Changed
        } else {
            CloudInspection::Unchanged
        })
    }

    pub(crate) async fn restore_preview(
        &mut self,
        expected: &RecoveryPreview,
        vault: &mut VaultRuntime,
        settings: &mut SettingsRuntime,
    ) -> Result<(), DomainError> {
        let (key, password) = self
            .unlocked_credentials()
            .ok_or_else(|| DomainError::SyncBlocked("Unlock sync first.".into()))?;
        self.include_chat_history = settings.sync_chat_history();
        let local = vault.cloud_payload_with_chats(self.include_chat_history)?;
        if self.gist_restore_pending || self.replica_paused || local.has_vault_entities() {
            return Err(DomainError::SyncBlocked(
                "The local vault changed. Review recovery again.".into(),
            ));
        }
        let replica = self.replica_status(&key)?.0;
        let mut mirrors = mirrors(&self.plugin_host, cloud_connections::list(settings), vault)?;
        let providers = mirrors.iter().map(|m| m.provider.clone()).collect();
        if replica {
            let preview = self
                .preview_replica_recovery(&providers, &password, &key)
                .await?;
            if preview
                .as_ref()
                .map(RecoveryPreview::from)
                .transpose()?
                .as_ref()
                != Some(expected)
            {
                return Err(DomainError::SyncBlocked(
                    "The cloud vault changed. Review recovery again.".into(),
                ));
            }
            let done = self
                .sync_replica_with_strategy(
                    &providers,
                    vault,
                    &password,
                    &key,
                    CloudSyncStrategy::PreferCloud,
                )
                .await?;
            for result in done {
                if let Some(m) = mirrors
                    .iter_mut()
                    .find(|m| cloud_key_rotation::provider_key(m.provider.as_ref()) == result.id)
                {
                    m.verified(settings, vault, result)?;
                }
            }
            return Ok(());
        }
        let first = mirrors
            .first_mut()
            .ok_or_else(|| DomainError::SyncBlocked("The cloud connection was removed.".into()))?;
        let file = first
            .provider
            .pull_verified()
            .await
            .map_err(|e| DomainError::Storage(e.to_string()))?
            .ok_or_else(|| DomainError::SyncBlocked("The cloud file was removed.".into()))?;
        let file = transport_to_domain_synced(&file);
        let remote = self.crypto.decrypt_cloud_payload(&file, &password)?;
        if file.meta.sync_schema_version == Some(2) || &RecoveryPreview::from(&remote)? != expected
        {
            return Err(DomainError::SyncBlocked(
                "The cloud vault changed. Review recovery again.".into(),
            ));
        }
        let cp = create_recovery_checkpoint(&local, &key.raw_key, Utc::now().timestamp_millis())?;
        self.persist_checkpoint_file(&cp)?;
        let portable = netcatty_domain::credentials::strip_sync_payload_encrypted_credentials(&remote);
        let mut incoming = portable.clone();
        if self.recovering_vault() {
            incoming = reset::restore_collections(&local, &incoming);
        }
        incoming.known_hosts = local.known_hosts.clone();
        incoming.remote_desktop_certs = local.remote_desktop_certs.clone();
        incoming.ai_sessions = if self.include_chat_history {
            netcatty_domain::sync::restore_local_chat_data(
                local.ai_sessions.as_deref(),
                incoming.ai_sessions.as_deref(),
            )
        } else {
            local.ai_sessions.clone()
        };
        if vault.cloud_payload_with_chats(self.include_chat_history)? != local {
            return Err(DomainError::SyncBlocked(
                "The local vault changed. Review recovery again.".into(),
            ));
        }
        // Startup recovery is a reviewed download too. Commit the comparison
        // base, resource and history only after the local transaction succeeds.
        let download = manual::ManualResult::reviewed_download(
            first.provider.clone(),
            Some(file),
            Some(portable),
            Some(incoming),
            None,
            true,
        )?;
        let (version, resource_id) = download.apply(self, &key, &first.credentials, |payload| {
            vault.restore_empty_vault_if_chats_unchanged(payload, &local)
        })?;
        first.verified(
            settings,
            vault,
            VerifiedProvider {
                id: first.id.clone(),
                version,
                resource_id,
                local_applied: true,
            },
        )
    }
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod oauth_auto_refresh_tests;
