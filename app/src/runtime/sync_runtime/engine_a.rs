use super::*;

impl SyncRuntime {
    pub(super) fn desktop(&self)->Option<netcatty_domain::storage::DesktopSync>{
        netcatty_domain::storage::DesktopSync::at(self.state.checkpoints_dir.parent()?)
    }

    fn read_desktop(&mut self)->Result<(),DomainError>{
        let Some(sync)=self.desktop() else {return Ok(())};
        let saved=sync.state()?;
        self.state.master_key_config=sync.master()?;
        self.state.security_state=if self.state.master_key_config.is_some(){SecurityState::Locked}else{SecurityState::NoKey};
        self.state.device_id=saved["deviceId"].as_str().filter(|s|!s.is_empty()).map(str::to_owned).unwrap_or_else(generate_device_id);
        self.state.device_name=saved["deviceName"].as_str().filter(|s|!s.is_empty()).map(str::to_owned).unwrap_or_else(get_default_device_name);
        self.state.local_version=saved["localVersion"].as_u64().unwrap_or_default();
        self.state.remote_version=saved["remoteVersion"].as_u64().unwrap_or_default();
        self.state.local_updated_at_ms=saved["localUpdatedAt"].as_i64();
        self.state.remote_updated_at_ms=saved["remoteUpdatedAt"].as_i64();
        self.state.strategy=netcatty_domain::sync::normalize_cloud_sync_strategy(saved["syncStrategy"].as_str());
        self.replica_paused=saved["paused"]==true;
        Ok(())
    }

    /// Optional display metadata. Reading a backup preview must not create a sync runtime.
    pub(crate) fn persisted_local_version(checkpoints_dir: &Path) -> Option<u64> {
        if let Some(sync)=checkpoints_dir.parent().and_then(netcatty_domain::storage::DesktopSync::at){
            return sync.state().ok()?["localVersion"].as_u64().filter(|n|*n>0);
        }
        #[derive(Deserialize)]
        struct Version {
            #[serde(rename = "localVersion")]
            local: u64,
        }
        let file = fs::File::open(Self::state_file_path(checkpoints_dir)).ok()?;
        let version: Version = serde_json::from_reader(std::io::BufReader::new(file)).ok()?;
        (version.local > 0).then_some(version.local)
    }

    /// Return a shared process-wide `Arc<tokio::sync::Mutex<SyncRuntime>>` for `checkpoints_dir`
    /// so `NetcattyShell` and `SettingsWindow` operate on a single consistent runtime.
    pub fn shared(checkpoints_dir: PathBuf) -> Arc<AsyncMutex<Self>> {
        if netcatty_domain::profile_directory::profile_detached() {
            // No profile yet. Do not read or create a relative store in the launch directory.
            return Arc::new(AsyncMutex::new(Self::empty(PathBuf::new())));
        }
        let map = SHARED_SYNC_RUNTIMES.get_or_init(|| SyncMutex::new(BTreeMap::new()));
        let mut guard = map.lock();
        guard
            .entry(checkpoints_dir.clone())
            .or_insert_with(|| {
                let mut rt = Self::new(checkpoints_dir);
                rt.attach_profile_store();
                Arc::new(AsyncMutex::new(rt))
            })
            .clone()
    }

    /// Update and persist the user-editable sync device name (`SYNC-04`).
    pub fn set_device_name(&mut self, name: impl Into<String>) -> Result<(), DomainError> {
        let trimmed = name.into().trim().to_owned();
        if trimmed.is_empty() {
            return Err(DomainError::Validation("Device name cannot be empty".into()));
        }
        self.state.device_name = trimmed;
        self.persist_state()
    }

    /// The desktop profile owns credentials and preferences even if the
    /// publication checkpoint is damaged. Never replace it with empty state.
    pub fn new(checkpoints_dir: PathBuf) -> Self {
        let state_path = Self::state_file_path(&checkpoints_dir);
        if let Some(mut runtime) = Self::load_existing(checkpoints_dir.clone()) {
            runtime.desktop_pending=runtime.read_desktop().is_err();
            return runtime;
        }
        let mut runtime = Self::empty(checkpoints_dir);
        runtime.history = history::load(&runtime.state.checkpoints_dir);
        runtime.checkpoint_unreadable = state_path.try_exists().unwrap_or(true);
        runtime.desktop_pending = runtime.read_desktop().is_err() || if runtime.checkpoint_unreadable {
            runtime.desktop().is_none() || runtime.state.master_key_config.is_none()
        } else {
            runtime.persist_state().is_err()
        };
        runtime
    }

    pub(super) fn load_existing(checkpoints_dir: PathBuf) -> Option<Self> {
        let state_path = Self::state_file_path(&checkpoints_dir);
        if let Ok(raw) = fs::read_to_string(&state_path) {
            if let Ok(persisted) = serde_json::from_str::<PersistedSyncRuntimeState>(&raw) {
                let security_state = if persisted.master_key_config.is_some() {
                    SecurityState::Locked
                } else {
                    SecurityState::NoKey
                };
                return Some(Self {
                    desktop_pending: false,
                    checkpoint_unreadable: false,
                    plugin_host: Default::default(), schedule: Default::default(),
                    replica_review: None,
                    review_snapshot: None,
                    remembered: None, unlocked: None,
                    revision:persisted.revision.into(),
                    security_generation: 0.into(),
                    include_chat_history:false,
                    sharded_domains_enabled: false,
                    domain_cache: SyncMutex::new(convergent::DomainObjectCache::default()),
                    awaiting_download: persisted.awaiting_download,
                    encrypted_base: persisted.encrypted_base,
                    encrypted_base_snapshots: persisted.encrypted_base_snapshots,
                    encrypted_replica_store:persisted.encrypted_replica_store,
                    replica_paused:persisted.replica_paused,
                    gist_restore_pending: persisted.gist_restore_pending,
                    resolved_restore_slot: None,
                    checkpoint_generation: persisted.checkpoint_generation,
                    pending_key_updates: persisted.pending_key_updates,
                    remote_anchors: persisted.remote_anchors,
                    history: history::load(&checkpoints_dir),
                    state: SyncRuntimeState {
                        device_id: persisted.device_id,
                        device_name: persisted.device_name,
                        app_version: env!("CARGO_PKG_VERSION").to_string(),
                        local_version: persisted.local_version,
                        local_updated_at_ms: None,
                        remote_version: 0,
                        remote_updated_at_ms: None,
                        last_content_hash: persisted.last_content_hash,
                        last_synced_base: None,
                        tombstones: persisted.tombstones,
                        strategy: persisted.strategy,
                        security_state,
                        sync_state: SyncState::Idle,
                        last_blocked_finding: None,
                        pending_conflict: None,
                        master_key_config: persisted.master_key_config,
                        checkpoints_dir,
                    },
                    crypto: WebCryptoCompatibleCrypto,
                });
            }
        }
        None
    }

    fn empty(checkpoints_dir: PathBuf) -> Self {
        Self {
            desktop_pending: false,
            checkpoint_unreadable: false,
            plugin_host: Default::default(), schedule: Default::default(),
            replica_review: None,
            review_snapshot: None,
            remembered: None, unlocked: None,
            revision:0.into(),
            security_generation: 0.into(),
            include_chat_history:false,
            sharded_domains_enabled: false,
            domain_cache: SyncMutex::new(convergent::DomainObjectCache::default()),
            awaiting_download: None,
            encrypted_base: None,
            encrypted_base_snapshots: Vec::new(),
            encrypted_replica_store:None,
            replica_paused:false,
            gist_restore_pending: false,
            resolved_restore_slot: None,
            checkpoint_generation: None,
            pending_key_updates: BTreeMap::new(),
            remote_anchors: BTreeMap::new(),
            history: Vec::new(),
            state: SyncRuntimeState {
                device_id: generate_device_id(),
                device_name: get_default_device_name(),
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                local_version: 0,
                local_updated_at_ms: None,
                remote_version: 0,
                remote_updated_at_ms: None,
                last_content_hash: None,
                last_synced_base: None,
                tombstones: TombstoneMap::default(),
                strategy: CloudSyncStrategy::SmartMerge,
                security_state: SecurityState::NoKey,
                sync_state: SyncState::Idle,
                last_blocked_finding: None,
                pending_conflict: None,
                master_key_config: None,
                checkpoints_dir,
            },
            crypto: WebCryptoCompatibleCrypto,
        }
    }

    pub(super) fn state_file_path(checkpoints_dir: &Path) -> PathBuf {
        checkpoints_dir.join(PERSISTED_SYNC_STATE_FILE)
    }

    /// Archive a superseded encrypted sync base into the bounded `SYNC_SNAPSHOT_LIMIT` (5)
    /// recovery ring (`syncAllStorageMethods.ts:1252-1309`, `11a2-252`, `10b-047`).
    pub(super) fn replace_encrypted_base(&mut self, next: Vec<u8>) {
        if let Some(previous) = self.encrypted_base.replace(next) {
            self.encrypted_base_snapshots.push(previous);
            if self.encrypted_base_snapshots.len() > SYNC_SNAPSHOT_LIMIT {
                let excess = self.encrypted_base_snapshots.len() - SYNC_SNAPSHOT_LIMIT;
                self.encrypted_base_snapshots.drain(0..excess);
            }
        }
    }

    pub fn encrypted_base_snapshots(&self) -> &[Vec<u8>] {
        &self.encrypted_base_snapshots
    }

    pub fn decrypt_base_snapshot(
        &self,
        index: usize,
        master_key: &DerivedMasterKey,
    ) -> Result<Option<SyncPayload>, DomainError> {
        let Some(blob) = self.encrypted_base_snapshots.get(index) else {
            return Ok(None);
        };
        let bytes = WebCryptoCompatibleCrypto::decrypt_gzip_blob(blob, &master_key.raw_key)?;
        let payload = serde_json::from_slice(&bytes)
            .map_err(|e| DomainError::Storage(format!("corrupt sync base snapshot: {e}")))?;
        Ok(Some(payload))
    }

    /// Atomically persist `device_id`, `local_version`, `last_content_hash`, `last_synced_base`,
    /// `tombstones`, `strategy`, and `master_key_config` to disk.
    pub fn persist_state(&self) -> Result<(), DomainError> {
        let _guard=self.state_lock()?;
        self.assert_saved_config(self.state.master_key_config.as_ref())?;
        self.persist_state_locked()
    }

    pub(super) fn persist_state_locked(&self) -> Result<(), DomainError> {
        fs::create_dir_all(&self.state.checkpoints_dir)
            .map_err(|e| DomainError::Storage(format!("create sync state dir: {e}")))?;
        let revision=self.revision.load(std::sync::atomic::Ordering::Relaxed).checked_add(1).ok_or_else(||DomainError::Storage("Sync state revision exhausted".into()))?;
        let persisted = PersistedSyncRuntimeState {
            awaiting_download: self.awaiting_download,
            revision,
            schema_version: 1,
            device_id: self.state.device_id.clone(),
            device_name: self.state.device_name.clone(),
            local_version: self.state.local_version,
            last_content_hash: self.state.last_content_hash.clone(),
            encrypted_base: self.encrypted_base.clone(),
            encrypted_base_snapshots: self.encrypted_base_snapshots.clone(),
            encrypted_replica_store:self.encrypted_replica_store.clone(),
            replica_paused:self.replica_paused,
            gist_restore_pending: self.gist_restore_pending,
            checkpoint_generation: self.checkpoint_generation,
            pending_key_updates: self.pending_key_updates.clone(),
            remote_anchors: self.remote_anchors.clone(),
            tombstones: self.state.tombstones.clone(),
            strategy: self.state.strategy,
            master_key_config: self.state.master_key_config.clone(),
        };
        let mut document=serde_json::to_value(&persisted).map_err(|e|DomainError::Storage(e.to_string()))?;
        let desktop=self.desktop();
        if desktop.is_some(){
            for field in ["deviceId","deviceName","masterKeyConfig","localVersion","strategy","replicaPaused"]{document.as_object_mut().unwrap().remove(field);}
        }
        let bytes = serde_json::to_vec_pretty(&document)
            .map_err(|e| DomainError::Storage(format!("serialize sync state: {e}")))?;
        let dest = Self::state_file_path(&self.state.checkpoints_dir);
        key_rotation::atomic_file(&dest,&bytes)?;
        self.revision.store(revision,std::sync::atomic::Ordering::Relaxed);
        if let Some(sync)=desktop {
            sync.save_state(&serde_json::json!({"deviceId":self.state.device_id,"deviceName":self.state.device_name,
                "localVersion":self.state.local_version,"remoteVersion":self.state.remote_version,
                "localUpdatedAt":self.state.local_updated_at_ms,"remoteUpdatedAt":self.state.remote_updated_at_ms,
                "paused":self.replica_paused}),self.state.master_key_config.as_ref())?;
        }
        Ok(())
    }

    pub fn state(&self) -> &SyncRuntimeState {
        &self.state
    }

    pub(super) fn observe_webdav_snapshot(&mut self, meta: &SyncFileMeta, matches_base: bool) {
        let timestamp = (meta.updated_at > 0).then_some(meta.updated_at);
        self.state.remote_version = meta.version;
        self.state.remote_updated_at_ms = timestamp;
        if matches_base && self.state.local_version == meta.version {
            self.state.local_updated_at_ms = timestamp;
        }
    }

    pub fn state_mut(&mut self) -> &mut SyncRuntimeState {
        &mut self.state
    }

    /// Clear a resolved or dismissed shrink-blocked finding.
    pub fn clear_blocked_finding(&mut self) {
        self.state.last_blocked_finding = None;
        if self.state.sync_state == SyncState::Blocked {
            self.state.sync_state = SyncState::Idle;
        }
    }

    /// Inspect local vs remote payloads and record `SyncState::Conflict` + `ConflictInfo`
    /// (`domain/sync.ts:46-68`, `CloudSyncControls.tsx:567-708`).
    pub fn record_conflict(
        &mut self,
        provider_id: &str,
        local_payload: &SyncPayload,
        remote_payload: &SyncPayload,
        remote_meta: &SyncFileMeta,
    ) -> ConflictInfo {
        let base_ref = self.state.last_synced_base.as_ref();
        let summary = summarize_sync_changes(base_ref, local_payload, Some(remote_payload));
        let mut info = self.record_conflict_metadata(provider_id, remote_meta);
        info.change_summary = Some(summary);
        self.state.pending_conflict = Some(info.clone());
        info
    }

    pub(super) fn record_conflict_metadata(&mut self, provider_id: &str, remote_meta: &SyncFileMeta) -> ConflictInfo {
        let info = ConflictInfo {
            provider: provider_id.to_string(),
            local_version: self.state.local_version,
            local_updated_at: self.state.local_updated_at_ms.unwrap_or_default(),
            local_device_name: Some(self.state.device_name.clone()),
            remote_version: remote_meta.version,
            remote_updated_at: remote_meta.updated_at,
            remote_device_name: remote_meta.device_name.clone(),
            change_summary: None,
        };
        self.state.remote_version = remote_meta.version;
        self.state.remote_updated_at_ms = Some(remote_meta.updated_at);
        self.state.pending_conflict = Some(info.clone());
        self.state.sync_state = SyncState::Conflict;
        info
    }

    /// Resolve a recorded `SyncState::Conflict` using `ConflictResolution`
    /// (`USE_LOCAL` / `USE_REMOTE` / `AUTO_MERGED`).
    pub fn resolve_conflict(
        &mut self,
        resolution: ConflictResolution,
        local_payload: &SyncPayload,
        remote_payload: &SyncPayload,
    ) -> Result<SyncPayload, DomainError> {
        let base_ref = self.state.last_synced_base.as_ref();
        let mut resolved = match resolution {
            ConflictResolution::UseLocal => local_payload.clone(),
            ConflictResolution::UseRemote => remote_payload.clone(),
            ConflictResolution::AutoMerged => {
                let preserve_deletions = is_preserve_deletions_strategy(self.state.strategy);
                merge_sync_payloads(
                    base_ref,
                    local_payload,
                    remote_payload,
                    MergeSyncPayloadsOptions { preserve_deletions },
                )
                .payload
            }
        };
        retain_local_host_last_connected_at(&mut resolved.hosts, &local_payload.hosts);
        resolved.known_hosts = local_payload.known_hosts.clone();
        resolved.remote_desktop_certs = local_payload.remote_desktop_certs.clone();
        self.state.pending_conflict = None;
        if self.state.sync_state == SyncState::Conflict {
            self.state.sync_state = SyncState::Idle;
        }
        Ok(resolved)
    }

    /// Clear any pending conflict state (e.g. user closed ConflictModal).
    pub fn clear_pending_conflict(&mut self) {
        self.state.pending_conflict = None;
        if self.state.sync_state == SyncState::Conflict {
            self.state.sync_state = SyncState::Idle;
        }
    }

    /// Update sync conflict resolution strategy and persist durably.
    pub fn set_strategy(&mut self, strategy: CloudSyncStrategy) -> Result<(), DomainError> {
        self.state.strategy = strategy;
        self.persist_state()
    }

    /// Persist a newly configured `MasterKeyConfig` and mark security state unlocked.
    pub(super) fn set_master_key_config(&mut self, config: MasterKeyConfig) -> Result<(), DomainError> {
        let _guard=self.state_lock()?;
        self.assert_saved_config(self.state.master_key_config.as_ref())?;
        let prior = self.state.master_key_config.replace(config);
        if let Err(error) = self.persist_state_locked() {
            self.state.master_key_config=prior;
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn check_desktop_master(&self) -> Result<(), DomainError> {
        let saved = self.desktop().ok_or(DomainError::DecryptionFailed)?.master()?;
        if saved.is_none() || saved != self.state.master_key_config {
            return Err(DomainError::DecryptionFailed);
        }
        Ok(())
    }

    pub fn unlock_master_key(&mut self, password: &str) -> Result<DerivedMasterKey, DomainError> {

        if self.desktop_pending { return Err(DomainError::DecryptionFailed); }
        let configured = self.state.master_key_config.is_some();
        // Reopening the gate after another process synced reloads its committed replica.
        if self.checkpoint_unreadable {
            self.check_desktop_master()?;
        } else if let Ok(raw)=fs::read(Self::state_file_path(&self.state.checkpoints_dir)) {
            let saved:PersistedSyncRuntimeState=serde_json::from_slice(&raw).map_err(|e|DomainError::Storage(e.to_string()))?;
            if saved.revision!=self.revision.load(std::sync::atomic::Ordering::Relaxed){
                let chats=self.include_chat_history;
                let remembered = self.remembered.take();
                *self=Self::new(self.state.checkpoints_dir.clone());
                self.remembered = remembered;
                self.include_chat_history=chats;
            }
        }
        if self.desktop_pending || configured != self.state.master_key_config.is_some() {
            return Err(DomainError::DecryptionFailed);
        }
        let config = self.state.master_key_config.as_ref();
        let (key, created_config) = if let Some(config) = config {
            let key = self
                .crypto
                .unlock_master_key_config(password, config)
                .ok_or(DomainError::DecryptionFailed)?;
            (key, None)
        } else {
            let new_config = self
                .crypto
                .create_master_key_config(password, Utc::now().timestamp_millis())?;
            let key = self
                .crypto
                .unlock_master_key_config(password, &new_config)
                .ok_or(DomainError::DecryptionFailed)?;
            (key, Some(new_config))
        };
        if let Some(new_config) = created_config {
            self.set_master_key_config(new_config)?;
        }
        self.unlock_sync_base(&key)?;
        self.restore_pending_webdav_timestamp(password);
        self.bump_security_generation();
        self.state.security_state=SecurityState::Unlocked;
        self.unlocked = Some((key.clone(), zeroize::Zeroizing::new(password.to_owned())));
        if self.remembered.is_some() {
            if let Ok(_lock) = self.state_lock() {
                if self.assert_saved_config(self.state.master_key_config.as_ref()).is_ok() {
                    self.remember_locked(password);
                }
            }
        }
        Ok(key)
    }

    /// Monotonic security generation token (`CloudSyncManager.ts:369-386`) invalidating
    /// in-flight sync/encrypt/upload/unlock operations across lock or master-key rotation.
    pub fn bump_security_generation(&self) -> u64 {
        self.security_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    pub fn security_generation(&self) -> u64 {
        self.security_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn assert_security_generation(&self, expected: u64) -> Result<(), DomainError> {
        if self.security_generation() != expected {
            return Err(DomainError::SyncBlocked(
                "Sync security state changed while operation was in progress.".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn record_remote_anchor(
        &mut self,
        provider_key: &str,
        resource_id: Option<String>,
        file: Option<&SyncedFile>,
    ) {
        let signature = create_synced_file_signature(file);
        self.remote_anchors.insert(
            provider_key.to_string(),
            RemoteAnchor {
                signature,
                resource_id,
            },
        );
    }

    pub(crate) fn remote_anchor(&self, provider_key: &str) -> Option<&RemoteAnchor> {
        self.remote_anchors.get(provider_key)
    }

    pub(super) fn unlock_sync_base(&mut self, key:&DerivedMasterKey) -> Result<(), DomainError> {
        if let Some(encrypted)=&self.encrypted_base {
            if self.state.last_synced_base.is_none() {
                let raw=WebCryptoCompatibleCrypto::decrypt_gzip_blob(encrypted,&key.raw_key)?;
                self.state.last_synced_base=Some(serde_json::from_slice(&raw).map_err(|e|DomainError::Storage(e.to_string()))?);
            }
        }
        Ok(())
    }

    pub(super) fn encrypt_base(base:&SyncPayload, key:&DerivedMasterKey) -> Result<Vec<u8>,DomainError> {
        let raw=serde_json::to_vec(base).map_err(|e|DomainError::Storage(e.to_string()))?;
        WebCryptoCompatibleCrypto::encrypt_gzip_blob(&raw,&key.raw_key)
    }

    pub(crate) fn unlocked_credentials(&self) -> Option<(DerivedMasterKey, zeroize::Zeroizing<String>)> {
        self.unlocked.clone()
    }

    pub fn lock_master_key(&mut self) -> bool {
        self.bump_security_generation();
        self.resolved_restore_slot = None;
        self.replica_review = None;
        self.unlocked = None;
        self.schedule=Default::default();
        if self.encrypted_base.is_some() { self.state.last_synced_base=None; }
        self.state.security_state=SecurityState::Locked;
        // Forgetting is profile-wide even if another process advanced the sync
        // revision. Serialize with credential writers without publishing state.
        self.remembered.is_none() || self.state_lock().and_then(|_lock| self.forget_locked()).is_ok()
    }

    /// Check whether an incoming sync/settings mutation should be applied (prevents echo loops #15 #14).
    pub fn should_apply_remote_mutation(
        &self,
        incoming_origin: &MutationOrigin,
        incoming_hash: &str,
    ) -> bool {
        should_apply_mutation(
            &self.state.device_id,
            self.state.local_version,
            self.state.last_content_hash.as_deref().unwrap_or(""),
            incoming_origin,
            incoming_hash,
        )
    }

    /// Construct a concrete `CloudSyncService` from `SyncProviderConfig`.
    pub fn build_provider(
        config: &SyncProviderConfig,
    ) -> Result<Arc<dyn CloudSyncService>, DomainError> {
        let provider: Arc<dyn CloudSyncService> = match config {
            SyncProviderConfig::Plugin(target) => Arc::new(target.build()?),
            SyncProviderConfig::GithubGist {
                token,
                gist_id,
                filename,
                api_base,
            } => {
                let mut p =
                    GithubGistSyncProvider::new(token.clone(), gist_id.clone(), filename.clone())
                        .map_err(|e| DomainError::Storage(e.to_string()))?;
                if let Some(base) = api_base {
                    p = p.with_api_base(base.clone());
                }
                Arc::new(p)
            }
            SyncProviderConfig::WebDav {
                base_url,
                remote_path,
                username,
                password,
                token,
                digest,
                bearer_scope,
                allow_insecure,
            } => Arc::new(
                WebDavSyncProvider::new(
                    base_url.clone(),
                    remote_path.clone(),
                    username.clone(),
                    password.clone(),
                )
                .and_then(|p| p.with_allow_insecure(*allow_insecure))
                .map_err(|e| DomainError::Storage(e.to_string()))?
                .with_digest(*digest)
                .with_bearer_token(token.clone())
                .with_bearer_scope(bearer_scope.clone())
                .with_replacing_fallback_when_no_etag(true),
            ),
            SyncProviderConfig::S3 {
                endpoint,
                region,
                bucket,
                object_key,
                session_token,
                access_key_id,
                secret_access_key,
                force_path_style,
                allow_insecure,
            } => Arc::new(
                S3SyncProvider::new(
                    endpoint.clone(),
                    region.clone(),
                    bucket.clone(),
                    object_key.clone(),
                    access_key_id.clone(),
                    secret_access_key.clone(),
                    *force_path_style,
                )
                .and_then(|provider| provider.with_allow_insecure(*allow_insecure))
                .and_then(|provider| provider.with_session_token(session_token.as_deref()))
                .map_err(|e| DomainError::Storage(e.to_string()))?,
            ),
            SyncProviderConfig::GoogleDrive {
                access_token,
                file_id,
                filename,
            } => Arc::new(
                GoogleDriveSyncProvider::new(
                    access_token.clone(),
                    file_id.clone(),
                    filename.clone(),
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?,
            ),
            SyncProviderConfig::OneDrive {
                access_token,
                filename,
            } => Arc::new(
                OneDriveSyncProvider::new(access_token.clone(), filename.clone())
                    .map_err(|e| DomainError::Storage(e.to_string()))?,
            ),
        };
        Ok(provider)
    }

}
