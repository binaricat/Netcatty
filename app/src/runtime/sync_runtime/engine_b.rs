use super::*;

impl SyncRuntime {
    pub(super) fn build_github_gist_provider(
        config: &SyncProviderConfig,
    ) -> Result<GithubGistSyncProvider, DomainError> {
        let SyncProviderConfig::GithubGist {
            token,
            gist_id,
            filename,
            api_base,
        } = config
        else {
            return Err(DomainError::Validation(
                "Revision history is only supported for GitHub Gist".into(),
            ));
        };
        let mut p =
            GithubGistSyncProvider::new(token.clone(), gist_id.clone(), filename.clone())
                .map_err(|e| DomainError::Storage(e.to_string()))?;
        if let Some(base) = api_base {
            p = p.with_api_base(base.clone());
        }
        Ok(p)
    }

    /// Fetch revision history summaries for a GitHub Gist sync profile (`SYNC-03`).
    pub async fn list_gist_revisions(
        config: &SyncProviderConfig,
    ) -> Result<Vec<netcatty_transport::sync::GistRevisionSummary>, DomainError> {
        let provider = Self::build_github_gist_provider(config)?;
        provider
            .get_gist_history()
            .await
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    /// Download a specific GitHub Gist revision by commit SHA for point-in-time preview or restore (`SYNC-03`).
    pub async fn download_gist_revision(
        config: &SyncProviderConfig,
        sha: &str,
    ) -> Result<Option<netcatty_transport::SyncedFile>, DomainError> {
        let provider = Self::build_github_gist_provider(config)?;
        provider
            .download_gist_revision(sha)
            .await
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub(crate) async fn gist_revision_with_metadata(
        config: &SyncProviderConfig, sha: &str, master_password: &str,
    ) -> Result<(SyncPayload, u64, Option<String>), DomainError> {
        let Some(file) = Self::download_gist_revision(config, sha).await? else {
            return Err(DomainError::Storage(format!(
                "Gist revision '{sha}' does not contain a sync payload."
            )));
        };
        let domain_file = transport_to_domain_synced(&file);
        let payload = WebCryptoCompatibleCrypto.decrypt_cloud_payload(&domain_file, master_password)?;
        Ok((payload, domain_file.meta.version, domain_file.meta.device_name))
    }

    /// Apply exactly the reviewed snapshot. No provider access is needed after preview.
    pub(crate) fn restore_gist_preview(
        &mut self,
        payload: &SyncPayload,
        key: &DerivedMasterKey,
        vault: &mut crate::runtime::vault_runtime::VaultRuntime,
    ) -> Result<PathBuf, DomainError> {
        if !self.pending_key_updates.is_empty() {
            return Err(DomainError::SyncBlocked("In Sync settings, run Sync Now to finish pending key updates, then reopen history and retry.".into()));
        }
        let _publication = self.publication_guard()?;
        if self.recovering_vault() || self.replica_status(key)?.0 || payload.convergent_sync.is_some() {
            return Err(DomainError::SyncBlocked("Finish recovery or review multi-device sync before restoring history.".into()));
        }
        let local = vault.cloud_payload_with_chats(self.include_chat_history)?;
        if local.convergent_sync.is_some() {
            return Err(DomainError::SyncBlocked("Review multi-device sync before restoring history.".into()));
        }
        let backup = match vault.create_local_backup("pre-gist-rollback")? {
            Some(path) => path,
            None => {
                let cp = create_recovery_checkpoint(&local, &key.raw_key, Utc::now().timestamp_millis())?;
                self.persist_checkpoint_file(&cp)?
            }
        };
        let mut incoming = netcatty_domain::credentials::strip_sync_payload_encrypted_credentials(payload);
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
        if vault.reopen()?.cloud_payload_with_chats(self.include_chat_history)? != local {
            return Err(DomainError::SyncBlocked(
                "The local vault changed. Review recovery again.".into(),
            ));
        }
        // A crash between the two stores must not turn a local rollback into an upload.
        self.set_gist_restore_pending(true)?;
        self.resolved_restore_slot = None;
        self.bump_security_generation();
        vault.replace_payload_if_chats_unchanged(incoming, &local)?;
        Ok(backup)
    }

    pub(crate) fn require_unpaused_sync(&self) -> Result<(), DomainError> {
        if self.gist_restore_pending {
            return Err(DomainError::SyncBlocked("Review the restored vault in Sync settings first.".into()));
        }
        self.assert_saved_config(self.state.master_key_config.as_ref())
    }

    pub(crate) fn resume_after_restore(&mut self, slot: &str) -> Result<(), DomainError> {
        if !self.gist_restore_pending || self.resolved_restore_slot.as_deref() != Some(slot) || self.unlocked.is_none() {
            return Err(DomainError::SyncBlocked("Review the selected connection again.".into()));
        }
        self.set_gist_restore_pending(false)?;
        self.resolved_restore_slot = None;
        self.bump_security_generation();
        self.schedule = Default::default();
        Ok(())
    }

    fn set_gist_restore_pending(&mut self, pending: bool) -> Result<(), DomainError> {
        let previous = self.gist_restore_pending;
        self.gist_restore_pending = pending;
        if let Err(error) = self.persist_state() {
            self.gist_restore_pending = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Run `test_connection` asynchronously on the Tokio runtime.
    pub async fn test_connection(
        provider: Arc<dyn CloudSyncService>,
    ) -> Result<ProviderAccountInfo, DomainError> {
        provider
            .test_connection()
            .await
            .map_err(|e| DomainError::Storage(e.to_string()))
    }

    /// GPUI-friendly wrapper spawning `test_connection` on `TokioRuntime`.
    pub fn spawn_test_connection(
        cx: &App,
        config: SyncProviderConfig,
    ) -> Task<Result<Result<ProviderAccountInfo, DomainError>, JoinError>> {
        TokioRuntime::spawn(cx, async move {
            let provider = Self::build_provider(&config)?;
            Self::test_connection(provider).await
        })
    }

    /// Evaluate shrink safety guards (`domain/syncGuards.ts`) before pushing.
    pub fn check_push_safety(
        &self,
        outgoing: &SyncPayload,
        remote: Option<&SyncPayload>,
    ) -> ShrinkFinding {
        detect_suspicious_shrink(outgoing, self.state.last_synced_base.as_ref(), remote)
    }

    /// Determine the wire `syncSchemaVersion`: ONLY emit `Some(2)` when a real `convergentSync`
    /// v2 envelope is attached! Writing `syncSchemaVersion: 2` without `convergentSync` causes
    /// official Netcatty's `validateConvergentSyncPayload` to fail closed and reject the payload.
    pub(super) fn wire_schema_version(payload: &SyncPayload) -> Option<u32> {
        if payload.convergent_sync.is_some() {
            Some(2)
        } else {
            None
        }
    }

    pub(crate) async fn remote_snapshot(
        provider: &dyn CloudSyncService,
        password: &str,
    ) -> Result<Option<SyncPayload>, DomainError> {
        let Some(wire)=provider.pull().await.map_err(|e|DomainError::Storage(e.to_string()))? else {return Ok(None)};
        let file=transport_to_domain_synced(&wire);
        let payload=WebCryptoCompatibleCrypto.decrypt_cloud_payload(&file,password)?;
        Ok(Some(payload))
    }

    pub(crate) const WEBDAV_TARGET_APPEARED: &'static str =
        "WebDAV snapshot appeared after the failed create probe. Pull and merge before uploading.";

    /// Encrypt and push `local_payload` to `provider` after passing:
    /// 1. Pre-upload `enc:v1:` encrypted credential placeholder guard (`domain/credentials.ts`)
    /// 2. Empty-local-over-populated-remote (when no trusted base) & suspicious-shrink guards unless `force_push == true`
    /// 3. Canonical content-hash change check (#15 #14 — skips idle version bumps!)
    /// 4. Strip device-local `knownHosts` & `lastConnectedAt` and attach `SyncReliabilityMeta`
    pub async fn push_payload(
        &mut self,
        provider: Arc<dyn CloudSyncService>,
        local_payload: &SyncPayload,
        master_key: &DerivedMasterKey,
        known_remote: Option<&SyncPayload>,
        condition: Option<&WebDavCondition>,
        force_push: bool,
    ) -> Result<SyncPushResult, DomainError> {
        self.require_unpaused_sync()?;
        let pause = self.review_snapshot.as_ref().filter(|_| !force_push)
            .and_then(|s| s.probe_pause(condition));
        if pause.is_some_and(history::WebDavReview::failed_create_probe) && known_remote.is_some()
            && self.webdav_review(provider.as_ref())?.as_ref() == pause {
            return Err(DomainError::SyncBlocked(Self::WEBDAV_TARGET_APPEARED.into()));
        }
        let retry = pause.filter(|p| condition.is_some_and(|c| c.is_create() == known_remote.is_none() && p.retryable(c))).cloned();
        self.push_reviewed_payload(provider, local_payload, local_payload, master_key, known_remote, condition, force_push, retry.as_ref(), false).await
    }

    // Network reads and encryption may outlive a chat edit in another window.
    // Compare with the original local input, never the merged cloud document.
    pub(super) fn check_chat_snapshot(&self, original: &SyncPayload) -> Result<(), DomainError> {
        use netcatty_domain::FileVaultStore;
        if !self.include_chat_history {
            return Ok(());
        }
        let root = self.state.checkpoints_dir.parent()
            .ok_or_else(|| DomainError::Storage("The vault is unavailable".into()))?;
        let current = FileVaultStore::with_dir(root.into()).load_snapshot_with_chats()?.payload;
        fn deletions(payload: &SyncPayload) -> impl Iterator<Item = &netcatty_domain::models::SyncDeletionRecord> {
            payload.sync_meta.iter().flat_map(|meta| &meta.deletions)
                .filter(|d| d.entity_type == CloudSyncPayloadEntityKey::AiSessions)
        }
        if current.ai_sessions != original.ai_sessions || deletions(&current).ne(deletions(original)) {
            return Err(DomainError::SyncBlocked("Local chat history changed during sync. No stale snapshot was sent.".into()));
        }
        Ok(())
    }

    /// Pure comparison used both before upload and at local commit / commit retries
    /// so destructive chat edits (session deletions, new deletion tombstones, or
    /// `historyReset` mutations) are always blocked rather than resurrected.
    pub(super) fn check_chat_snapshot_allows_live_append_against(
        original: &SyncPayload,
        current: &SyncPayload,
    ) -> Result<(), DomainError> {
        fn deletions(payload: &SyncPayload) -> impl Iterator<Item = &netcatty_domain::models::SyncDeletionRecord> {
            payload.sync_meta.iter().flat_map(|meta| &meta.deletions)
                .filter(|d| d.entity_type == CloudSyncPayloadEntityKey::AiSessions)
        }
        if deletions(current).ne(deletions(original)) {
            return Err(DomainError::SyncBlocked("Local chat history changed during sync. No stale snapshot was sent.".into()));
        }
        let current_by_id: std::collections::HashMap<&str, &serde_json::Value> = current
            .ai_sessions
            .iter()
            .flatten()
            .filter_map(|session| Some((session.get("id")?.as_str()?, session)))
            .collect();
        for orig in original.ai_sessions.iter().flatten() {
            let Some(id) = orig.get("id").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(curr) = current_by_id.get(id) else {
                return Err(DomainError::SyncBlocked("Local chat history changed during sync. No stale snapshot was sent.".into()));
            };
            if curr.get("historyReset") != orig.get("historyReset") {
                return Err(DomainError::SyncBlocked("Local chat history changed during sync. No stale snapshot was sent.".into()));
            }
        }
        Ok(())
    }

    /// Variant of `check_chat_snapshot` used during normal convergent sync rounds:
    /// allows monotonic live Agent edits (new sessions, appended messages, title/status updates)
    /// to proceed so active Agents do not starve cloud sync, while still blocking concurrent
    /// local session deletions or history resets so a stale cloud push cannot resurrect deleted chats.
    pub(super) fn check_chat_snapshot_allows_live_append(&self, original: &SyncPayload) -> Result<(), DomainError> {
        use netcatty_domain::FileVaultStore;
        if !self.include_chat_history {
            return Ok(());
        }
        let root = self.state.checkpoints_dir.parent()
            .ok_or_else(|| DomainError::Storage("The vault is unavailable".into()))?;
        let current = FileVaultStore::with_dir(root.into()).load_snapshot_with_chats()?.payload;
        Self::check_chat_snapshot_allows_live_append_against(original, &current)
    }

    pub(super) fn unread_hosts(&self) -> Result<std::collections::HashSet<String>, DomainError> {
        let Some(root) = self.state.checkpoints_dir.parent() else { return Ok(Default::default()) };
        let (ids, ambiguous) = netcatty_domain::FileVaultStore::desktop_unread_hosts(root)?;
        if ambiguous {
            return Err(DomainError::SyncBlocked("Unrecognized host records cannot be matched safely.".into()));
        }
        Ok(ids)
    }

    pub(super) async fn push_reviewed_payload(
        &mut self,
        provider: Arc<dyn CloudSyncService>,
        original: &SyncPayload,
        local_payload: &SyncPayload,
        master_key: &DerivedMasterKey,
        known_remote: Option<&SyncPayload>,
        condition: Option<&WebDavCondition>,
        force_push: bool,
        reviewed: Option<&history::WebDavReview>,
        verified_new_destination: bool,
    ) -> Result<SyncPushResult, DomainError> {
        self.validate_key(master_key)?;
        if self.recovering_vault() && !(verified_new_destination
            && self.awaiting_download == Some(reset::Recovery::Legacy)
            && known_remote.is_none()
            && local_payload.has_vault_entities()
            && !force_push)
        {
            return Err(DomainError::SyncBlocked("Download the cloud vault after clearing local data before uploading.".into()));
        }
        if known_remote.is_some_and(|remote|remote.convergent_sync.is_some()) && local_payload.convergent_sync.is_none() {
            return Err(DomainError::SyncBlocked("Cloud data uses the newer sync format. Review the sync setup in Settings before uploading an older snapshot.".into()));
        }
        self.unlock_sync_base(master_key)?;
        let mut cloud_input = local_payload.clone();
        // A failed local read is neither a replacement nor a deletion. Use this
        // destination's actual row, never another provider's last observation.
        let unread = self.unread_hosts()?;
        retain_unread_hosts(&mut cloud_input.hosts, known_remote.map_or(&[], |r| r.hosts.as_slice()), &unread, |h| &h.id);
        if !self.include_chat_history {cloud_input.ai_sessions=None;}
        let empty_local=cloud_input.is_effectively_empty();
        let provider_base=self.legacy_base_for(provider.as_ref(),master_key,original)?;
        let baseline=provider_base.as_ref();
        let chats=if self.include_chat_history {
            let mut participating=local_payload.clone();
            participating.ai_sessions.get_or_insert_with(Vec::new);
            // A direct upload merges only chats. Keep this provider's chat deletions
            // too, even before we have a baseline. Reliability metadata below
            // deduplicates them and removes records for recreated sessions.
            use netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions;
            let remote_deletions = known_remote.and_then(|r| r.sync_meta.as_ref())
                .filter(|m| m.deletions.iter().any(|d| d.entity_type == AiSessions));
            if let Some(remote) = remote_deletions {
                if let Some(meta) = &mut cloud_input.sync_meta {
                    meta.deletions.extend(remote.deletions.iter().filter(|d| d.entity_type == AiSessions).cloned());
                } else {
                    let mut meta = remote.clone();
                    meta.deletions.retain(|d| d.entity_type == AiSessions);
                    cloud_input.sync_meta = Some(meta);
                }
            }
            if let Some(remote) = known_remote.filter(|r| r.ai_sessions.is_some() || remote_deletions.is_some()) {
                merge_sync_payloads(baseline,&participating,remote,MergeSyncPayloadsOptions{
                    preserve_deletions:is_preserve_deletions_strategy(self.state.strategy)
                }).payload.ai_sessions
            } else {participating.ai_sessions}
        } else {
            // Keep previously uploaded cloud history when this device opts out.
            // A fresh cloud read is authoritative, including an omitted history field.
            known_remote.or(baseline).and_then(|remote|remote.ai_sessions.clone())
        };
        // An opted-out device may carry remote history through an unrelated upload.
        // Its private local deletions must not enter that remote history.
        let cloud_chat_deletions = if self.include_chat_history { None } else {
            use netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions;
            let preserved=known_remote.or(baseline).and_then(|r|r.sync_meta.as_ref()).into_iter()
                .flat_map(|m|&m.deletions).filter(|d|d.entity_type==AiSessions).cloned().collect::<Vec<_>>();
            if let Some(meta)=&mut cloud_input.sync_meta {meta.deletions.retain(|d|d.entity_type!=AiSessions);meta.deletions.extend(preserved.clone());}
            Some(preserved)
        };
        cloud_input.ai_sessions=chats.as_deref().map(netcatty_domain::sync::strip_ai_session_payload_for_sync);
        if let Some(collections)=cloud_input.convergent_sync.as_mut()
            .and_then(|envelope|envelope.pointer_mut("/state/collections")).and_then(serde_json::Value::as_object_mut) {
            // Chat records travel exclusively in the portable aiSessions field.
            collections.remove("aiSessions");
        }
        let local_payload=&cloud_input;
        // Pre-upload guard: refuse to upload device-bound `enc:v1:` ciphertext placeholders
        let enc_issues = find_sync_payload_encrypted_credential_paths(local_payload);
        if !enc_issues.is_empty() {
            self.state.sync_state = SyncState::Blocked;
            return Err(DomainError::SyncBlocked(format!(
                "refusing to upload undecryptable device-bound credentials at: {}",
                enc_issues.join(", ")
            )));
        }

        if !force_push {
            // Hard guard (#683, #4676, useAutoSync.ts:465-475): never push an empty vault
            // unless force-pushing, and surface a structured ShrinkFinding for SyncBlockedBanner.
            if empty_local {
                if let Some(rem) = known_remote.filter(|r| !r.is_effectively_empty()) {
                    let finding = self.check_push_safety(local_payload, Some(rem));
                    let structured = if finding.suspicious {
                        finding
                    } else {
                        let base_count = rem.hosts.len().max(1);
                        ShrinkFinding {
                            suspicious: true,
                            reason: Some(ShrinkReason::BulkShrink),
                            entity_type: Some(CloudSyncPayloadEntityKey::Hosts),
                            base_count,
                            outgoing_count: 0,
                            lost: base_count,
                            via_remote: true,
                        }
                    };
                    self.state.last_blocked_finding = Some(structured);
                    self.state.sync_state = SyncState::Blocked;
                    return Err(DomainError::SyncBlocked(
                        "outgoing sync blocked: refusing to overwrite populated cloud vault with empty local vault without a trusted baseline".into(),
                    ));
                }
                if self.state.last_synced_base.is_none() {
                    self.state.sync_state = SyncState::Blocked;
                    return Err(DomainError::SyncBlocked(
                        "outgoing sync blocked: refusing to push an empty vault".into(),
                    ));
                }
            }

            let finding = self.check_push_safety(local_payload, known_remote);
            if finding.suspicious {
                self.state.last_blocked_finding = Some(finding.clone());
                self.state.sync_state = SyncState::Blocked;
                return Err(DomainError::SyncBlocked(format!(
                    "outgoing sync blocked ({:?} on {:?}: {} -> {}, lost {})",
                    finding.reason,
                    finding.entity_type,
                    finding.base_count,
                    finding.outgoing_count,
                    finding.lost
                )));
            }
        }

        let expected_hash=match known_remote {Some(remote)=>Some(canonical_payload_hash(remote)?),None if baseline.is_none()=>None,None=>self.state.last_content_hash.clone()};
        let Some((next_ver, next_hash)) = next_revision_if_changed(
            self.state.local_version,
            expected_hash.as_deref(),
            local_payload,
        )?
        else {
            return Ok(SyncPushResult {
                pushed: false,
                version: self.state.local_version,
                content_hash: self
                    .state
                    .last_content_hash
                    .clone()
                    .unwrap_or_else(|| canonical_payload_hash(local_payload).unwrap_or_default()),
                resource_id: None,
            });
        };

        self.state.sync_state = SyncState::Syncing;
        let now = Utc::now().timestamp_millis();

        // Prepare cloud-portable payload: strip device-local lastConnectedAt & knownHosts, attach reliability meta
        let mut portable = with_hosts_sanitized_for_sync(local_payload);
        portable.known_hosts.clear();
        portable.remote_desktop_certs.clear();
        portable.synced_at = now;
        let mut portable = with_sync_reliability_meta(
            &portable,
            baseline,
            Some(&self.state.device_id),
            now,
        );

        if let (Some(preserved),Some(meta))=(cloud_chat_deletions,portable.sync_meta.as_mut()){
            meta.deletions.retain(|d|d.entity_type!=netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions);
            meta.deletions.extend(preserved);
        }
        if let Some(meta) = portable.sync_meta.as_mut().filter(|_| !unread.is_empty()) {
            use netcatty_domain::models::CloudSyncPayloadEntityKey::Hosts;
            meta.deletions.retain(|d| d.entity_type != Hosts || !unread.contains(&d.id));
            meta.deletions.extend(known_remote.and_then(|r| r.sync_meta.as_ref()).into_iter()
                .flat_map(|m| &m.deletions).filter(|d| d.entity_type == Hosts && unread.contains(&d.id)).cloned());
        }
        let encrypt_meta = EncryptMeta {
            version: next_ver,
            updated_at: now,
            device_id: self.state.device_id.clone(),
            device_name: Some(self.state.device_name.clone()),
            app_version: self.state.app_version.clone(),
            sync_schema_version: Self::wire_schema_version(&portable),
        };
        let encrypted = if let Some((_, ref password)) = self.unlocked {
            self.crypto
                .encrypt_payload_with_password(&portable, password.as_str(), encrypt_meta)?
        } else {
            self.crypto
                .encrypt_sync_payload(&portable, master_key, encrypt_meta)?
        };
        let wire = domain_to_transport_synced(&encrypted);
        let sec_gen = self.security_generation();
        self.check_chat_snapshot(original).inspect_err(|_| self.state.sync_state = SyncState::Blocked)?;
        let resource_id = match self.push_with_history(provider.as_ref(), &wire, condition, reviewed).await {
            Ok(id) => id,
            Err(e) => {
                self.state.sync_state = SyncState::Error;
                return Err(e);
            }
        };
        self.assert_security_generation(sec_gen)?;

        self.state.local_version = next_ver;
        self.state.local_updated_at_ms = Some(now);
        self.state.remote_version = next_ver;
        self.state.remote_updated_at_ms = Some(now);
        self.state.last_blocked_finding = None;
        self.state.last_content_hash = Some(next_hash.clone());
        let next_encrypted_base = Self::encrypt_base(&portable, master_key)?;
        self.replace_encrypted_base(next_encrypted_base);
        self.state.last_synced_base = Some(portable.clone());
        self.state.sync_state = SyncState::Idle;
        let pkey = cloud_key_rotation::provider_key(provider.as_ref());
        self.record_remote_anchor(pkey, Some(resource_id.clone()), Some(&encrypted));
        self.remember_legacy_provider(provider.as_ref(),&portable,master_key)?;

        Ok(SyncPushResult {
            pushed: true,
            version: next_ver,
            content_hash: next_hash,
            resource_id: Some(resource_id),
        })
    }

    /// Pull encrypted remote file, create a mandatory gzip+AES-256-GCM local recovery
    /// checkpoint BEFORE applying (#15 #1, #4677), heal poisoned `enc:v1:` secrets,
    /// perform a 3-way merge honoring strategy & tombstones, and preserve device-local
    /// `lastConnectedAt`, `known_hosts`, and `remote_desktop_certs`.
    pub async fn pull_and_merge(
        &mut self,
        provider: Arc<dyn CloudSyncService>,
        local_payload: &SyncPayload,
        master_password: &str,
        master_key: &DerivedMasterKey,
    ) -> Result<Option<SyncPullResult>, DomainError> {
        self.require_unpaused_sync()?;
        self.validate_key(master_key)?;
        self.finish_remote_key_update(provider.as_ref()).await?;
        if self.awaiting_download == Some(reset::Recovery::Replica) {
            return Err(DomainError::SyncBlocked("Restore the multi-device replica first.".into()));
        }
        self.state.sync_state = SyncState::Syncing;
        self.unlock_sync_base(master_key)?;
        let Some(remote_wire) = provider
            .pull()
            .await
            .map_err(|e| {
                self.state.sync_state = SyncState::Error;
                self.record_pull_error(provider.as_ref(), HistoryFailure::transport(&e.to_string()));
                DomainError::Storage(e.to_string())
            })?
        else {
            self.state.sync_state = SyncState::Idle;
            return Ok(None);
        };
        let remote_file = transport_to_domain_synced(&remote_wire);
        let remote_version = remote_file.meta.version;
        let mut remote_payload = self
            .crypto
            .decrypt_cloud_payload(&remote_file, master_password)
            .inspect_err(|_| {
                self.state.sync_state = SyncState::Error;
                self.record_pull_error(provider.as_ref(), HistoryFailure::Decrypt);
            })?;

        if self.recovering_vault() &&
            (remote_file.meta.sync_schema_version.is_some_and(|v| v > 1)
                || remote_payload.convergent_sync.is_some())
        {
            self.state.sync_state = SyncState::Error;
            return Err(DomainError::SyncBlocked(
                "The cloud vault requires multi-device sync.".into(),
            ));
        }
        remote_payload.ai_sessions=remote_payload.ai_sessions.as_deref().map(netcatty_domain::sync::strip_ai_session_payload_for_sync);

        // Mandatory pre-apply encrypted gzip recovery checkpoint (#4677)
        let now = Utc::now().timestamp_millis();
        let checkpoint = create_recovery_checkpoint(local_payload, &master_key.raw_key, now)?;
        self.persist_checkpoint_file(&checkpoint)?;

        // Heal poisoned `enc:v1:` secrets on both sides before merging (`domain/credentials.ts`)
        let provider_base=self.legacy_base_for(provider.as_ref(),master_key,local_payload)?;
        let base_ref=provider_base.as_ref();
        let healed_remote = heal_poisoned_secrets_for_merge(&remote_payload, local_payload, base_ref);
        let healed_local = heal_poisoned_secrets_for_merge(local_payload, &healed_remote, base_ref);

        let preserve_deletions = is_preserve_deletions_strategy(self.state.strategy);
        let merge_result = merge_sync_payloads(
            base_ref,
            &healed_local,
            &healed_remote,
            MergeSyncPayloadsOptions { preserve_deletions },
        );

        let mut merged_for_local = if self.recovering_vault() {
            reset::restore_collections(&healed_local, &healed_remote)
        } else {
            merge_result.payload
        };
        merged_for_local.ai_sessions=if self.include_chat_history{netcatty_domain::sync::restore_local_chat_data(local_payload.ai_sessions.as_deref(),merged_for_local.ai_sessions.as_deref())}else{local_payload.ai_sessions.clone()};
        // Restore device-local connection telemetry & local-only known_hosts / RD certs
        retain_local_host_last_connected_at(&mut merged_for_local.hosts, &local_payload.hosts);
        merged_for_local.known_hosts = local_payload.known_hosts.clone();
        merged_for_local.remote_desktop_certs = local_payload.remote_desktop_certs.clone();

        let validated =
            apply_remote_with_checkpoint(local_payload, &merged_for_local, Some(&checkpoint))?;

        let new_hash = canonical_payload_hash(&validated)?;
        self.state.local_version = self.state.local_version.max(remote_version);
        if cloud_key_rotation::provider_key(provider.as_ref()) == "webdav" {
            self.observe_webdav_snapshot(&remote_file.meta, true);
        } else {
            self.state.local_updated_at_ms = Some(now);
            self.state.remote_version = remote_version;
            self.state.remote_updated_at_ms = Some(remote_file.meta.updated_at);
        }
        self.state.last_blocked_finding = None;
        self.state.last_content_hash = Some(new_hash);
        let next_encrypted_base = Self::encrypt_base(&healed_remote, master_key)?;
        self.replace_encrypted_base(next_encrypted_base);
        self.state.last_synced_base = Some(healed_remote.clone());
        self.state.sync_state = SyncState::Idle;
        let pkey = cloud_key_rotation::provider_key(provider.as_ref());
        let existing_rid = self
            .remote_anchors
            .get(pkey)
            .and_then(|a| a.resource_id.clone());
        self.record_remote_anchor(pkey, existing_rid, Some(&remote_file));
        self.remember_legacy_provider(provider.as_ref(),&healed_remote,master_key)?;
        if pkey == "webdav" {
            self.record_history(pkey, SyncHistoryAction::Download, remote_version, None, Some(&remote_file));
        }

        Ok(Some(SyncPullResult {
            pending_download: (validated != *local_payload).then_some(remote_file)
                .and_then(|file| Self::pending_download(pkey, file)),
            merged_payload: validated,
            remote_version,
            checkpoint,
        }))
    }

    /// Write an encrypted `.ncvault.json` local backup file (compatible with official Netcatty).
    pub fn export_encrypted_local_backup(
        &self,
        payload: &SyncPayload,
        master_key: &DerivedMasterKey,
        dest_path: &Path,
    ) -> Result<(), DomainError> {
        self.validate_key(master_key)?;
        let now = Utc::now().timestamp_millis();
        let file = self.crypto.encrypt_sync_payload(
            payload,
            master_key,
            EncryptMeta {
                version: self.state.local_version.max(1),
                updated_at: now,
                device_id: self.state.device_id.clone(),
                device_name: Some(self.state.device_name.clone()),
                app_version: self.state.app_version.clone(),
                sync_schema_version: Self::wire_schema_version(payload),
            },
        )?;
        let json = serde_json::to_vec_pretty(&file)
            .map_err(|e| DomainError::Storage(format!("serialize encrypted backup: {e}")))?;
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| DomainError::Storage(format!("create backup dir: {e}")))?;
        }
        fs::write(dest_path, json)
            .map_err(|e| DomainError::Storage(format!("write encrypted backup: {e}")))
    }

    /// Decrypt and restore an encrypted `.ncvault.json` backup file.
    pub fn restore_encrypted_local_backup(
        &self,
        src_path: &Path,
        master_password: &str,
    ) -> Result<SyncPayload, DomainError> {
        let raw = fs::read_to_string(src_path)
            .map_err(|e| DomainError::Storage(format!("read encrypted backup: {e}")))?;
        let file: SyncedFile = serde_json::from_str(&raw)
            .map_err(|e| DomainError::Import(format!("invalid SyncedFile JSON: {e}")))?;
        self.crypto.decrypt_sync_payload(&file, master_password)
    }

    /// Decrypt a previously created recovery checkpoint back into a `SyncPayload`.
    pub fn restore_checkpoint(
        &self,
        checkpoint: &RecoveryCheckpoint,
        master_key: &DerivedMasterKey,
    ) -> Result<SyncPayload, DomainError> {
        restore_recovery_checkpoint(checkpoint, &master_key.raw_key)
    }

    pub(super) fn persist_checkpoint_file(&self, cp: &RecoveryCheckpoint) -> Result<PathBuf, DomainError> {
        self.write_checkpoint(cp)
    }
}

pub(super) fn domain_to_transport_synced(src: &SyncedFile) -> TransportSyncedFile {
    TransportSyncedFile {
        meta: TransportSyncFileMeta {
            version: src.meta.version,
            updated_at: src.meta.updated_at,
            device_id: src.meta.device_id.clone(),
            device_name: src.meta.device_name.clone(),
            app_version: src.meta.app_version.clone(),
            iv: src.meta.iv.clone(),
            salt: src.meta.salt.clone(),
            algorithm: src.meta.algorithm.clone(),
            kdf: src.meta.kdf.clone(),
            kdf_iterations: src.meta.kdf_iterations,
            sync_schema_version: src.meta.sync_schema_version,
        },
        payload: src.payload.clone(),
    }
}

pub(super) fn transport_to_domain_synced(src: &TransportSyncedFile) -> SyncedFile {
    SyncedFile {
        meta: SyncFileMeta {
            version: src.meta.version,
            updated_at: src.meta.updated_at,
            device_id: src.meta.device_id.clone(),
            device_name: src.meta.device_name.clone(),
            app_version: src.meta.app_version.clone(),
            iv: src.meta.iv.clone(),
            salt: src.meta.salt.clone(),
            algorithm: src.meta.algorithm.clone(),
            kdf: src.meta.kdf.clone(),
            kdf_iterations: src.meta.kdf_iterations,
            sync_schema_version: src.meta.sync_schema_version,
            extras: BTreeMap::new(),
        },
        payload: src.payload.clone(),
    }
}
