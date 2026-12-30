use super::*;

// A retry can reuse both the transfer id and the browser key.
pub(super) struct TransferSessionLease {
    pub(super) key: String,
    channel: Weak<dyn SftpSession>,
}


impl LiveSftpController {
    // A turn must never look up a filesystem installed by a later connection.
    pub(crate) fn isolated_for_turn(&self) -> Self {
        Self::new(self.host_key_store.clone())
    }

    /// Create a new live SFTP controller pre-wired with the real macOS/OS `LocalFsSession`.
    pub fn new(host_key_store: Arc<dyn HostKeyStore>) -> Self {
        let (progress_tx, progress_rx) = async_channel::unbounded();
        let (event_tx, event_rx) = async_channel::unbounded();
        let mut sessions: HashMap<String, Arc<dyn SftpSession>> = HashMap::new();
        sessions.insert(LOCAL_FS_KEY.to_string(), Arc::new(LocalFsSession::new(None)));

        let mut fingerprints = HashMap::new();
        fingerprints.insert(LOCAL_FS_KEY.to_string(), "local".to_string());

        Self {
            sessions: RwLock::new(sessions),
            session_protocols: RwLock::new(HashMap::new()),
            session_leases: Arc::new(SftpTransferSessionLeaseStore::new()),
            channel_pool: Arc::new(transfer_channel::TransferChannelPool::new()),
            idle_transports: Arc::new(transfer_channel::StandaloneIdleTransportRegistry::new()),
            background_ingestor: Arc::new(background_events::BackgroundTransferIngestor::new()),
            s2s_resumes: Default::default(),
            staged_transfers: Default::default(),
            fingerprints: RwLock::new(fingerprints),
            cached_dirs: Default::default(),
            #[cfg(all(test, feature = "ui-tests"))]
            before_test_folder_copy: RwLock::new(None),
            active_transfers: RwLock::new(HashMap::new()),
            concurrency_gate: Arc::new(TransferConcurrencyGate::new(6)),
            window_closed: CancellationToken::new(),
            pending_retries: Default::default(),
            control_epochs: Default::default(),
            dedicated_opener: RwLock::new(None),
            history: None,
            settings_root: None,
            external_watchers: RwLock::new(HashMap::new()),
            external_writes: Default::default(),
            host_key_store,
            progress_tx,
            progress_rx,
            event_tx,
            event_rx,
        }
    }

    pub fn set_transfer_concurrency(&self, limit: usize) {
        self.concurrency_gate.set_limit(limit);
    }

    pub fn transfer_concurrency(&self) -> usize {
        self.concurrency_gate.limit()
    }

    pub fn set_dedicated_opener(&self, opener: DedicatedResumeOpener) {
        *self.dedicated_opener.write() = Some(opener);
    }

    pub fn with_local_home(root_home: PathBuf) -> Self {
        let ctrl = Self::new(Arc::new(InMemoryHostKeyStore::new()));
        ctrl.register_session(
            LOCAL_FS_KEY,
            "local",
            Arc::new(LocalFsSession::new(Some(root_home))),
        );
        ctrl
    }

    pub async fn report_error(&self, message: String) {
        let _ = self.event_tx.send(SftpRuntimeEvent::StatusBanner(message)).await;
    }

    /// Subscribe to streaming transfer progress updates for UI repainting.
    pub fn progress_events(&self) -> async_channel::Receiver<LiveTransferUpdate> {
        self.progress_rx.clone()
    }

    /// Subscribe to non-progress runtime events (dir listings, delete errors, conflicts).
    pub fn runtime_events(&self) -> async_channel::Receiver<SftpRuntimeEvent> {
        self.event_rx.clone()
    }

    /// Apply a `SftpRuntimeEvent` to `SftpWorkspaceState`.
    pub fn apply_runtime_event(workspace: &mut SftpWorkspaceState, event: SftpRuntimeEvent) {
        match event {
            SftpRuntimeEvent::Credentials { connection, side, host_id, prompt } =>
                workspace.request_connection_credentials(connection, side, host_id, prompt),
            SftpRuntimeEvent::HostKey { connection, modal, reply } =>
                workspace.request_connection_host_key(connection, modal, reply),
            SftpRuntimeEvent::DirectoryListed {
                fs_key,
                dir_path,
                entries,
            } => {
                workspace.set_directory_entries(&fs_key, &dir_path, entries);
            }
            SftpRuntimeEvent::ConflictDetected { item, reply } => workspace.request_transfer_conflict(item,reply),
            SftpRuntimeEvent::OpenResumePanel(_) => {} // Handled by the shell.
            SftpRuntimeEvent::RetryRowRefreshed(task) => {
                let task = *task;
                let row = history::item_from_task(task.clone());
                let id = row.id.clone();
                if let Some(current) = workspace.transfers.iter_mut().find(|t| t.id == id) {
                    if current.status == SftpTransferStatus::Cancelled
                        && row.status == SftpTransferStatus::Attention
                    {
                        return;
                    }
                    *current = row;
                } else {
                    workspace.transfers.insert(0, row);
                }
                if workspace.transfer_center.get_task(&id).is_some() {
                    workspace.transfer_center.update(&id, |current| *current = task);
                } else {
                    let owner = task.owner_id.clone().unwrap_or_else(|| "main-sftp-view".into());
                    workspace.transfer_center.add(&owner, vec![task]);
                }
            }
            SftpRuntimeEvent::StatusBanner(msg) => {
                workspace.status_banner = Some(msg);
            }
            SftpRuntimeEvent::ConnectionProgress {
                connection: _,
                side,
                host_id,
                line,
            } => {
                let pane = workspace.pane_mut(side);
                if let Some(tab) = pane.tabs.iter_mut().find(|t| {
                    t.host_id.as_deref() == Some(host_id.as_str()) || t.fs_key.contains(&host_id)
                }) {
                    if tab.connection_logs.len() >= 200 {
                        tab.connection_logs.remove(0);
                    }
                    tab.connection_logs.push(line);
                }
            }
        }
    }

    /// Ingest a unified panel/sidebar/AI-agent background transfer event (`11c1-179`, `10d2-122`).
    pub fn ingest_background_event(&self, event: background_events::BackgroundTransferEvent) -> bool {
        self.background_ingestor.ingest(event)
    }

    /// Subscribe a peer window to live mirrored transfer progress updates (`10d2-101`).
    pub fn subscribe_transfer_mirror(
        &self,
    ) -> async_channel::Receiver<background_events::BackgroundTransferEvent> {
        self.background_ingestor.subscribe_mirror()
    }

    /// Register any `SftpSession` under `fs_key` (e.g., sharing an existing SSH connection).
    pub fn register_session(
        &self,
        fs_key: impl Into<String>,
        endpoint_fingerprint: impl Into<String>,
        session: Arc<dyn SftpSession>,
    ) {
        let key = fs_key.into();
        let mut sessions = self.sessions.write();
        self.session_leases.clear(&key);
        sessions.insert(key.clone(), session);
        self.cached_dirs.write().retain(|(k, _), _| k != &key);
        self.fingerprints
            .write()
            .insert(key, endpoint_fingerprint.into());
    }

    pub fn active_protocol(&self, fs_key: &str) -> Option<ActiveFileProtocol> {
        self.session_protocols.read().get(fs_key).copied()
    }

    #[cfg(test)]
    pub fn set_active_protocol(&self, fs_key: &str, protocol: ActiveFileProtocol) {
        self.session_protocols.write().insert(fs_key.to_owned(), protocol);
    }

    pub fn session_leases(&self) -> &Arc<SftpTransferSessionLeaseStore> {
        &self.session_leases
    }

    /// Open a new live SFTP/SCP session for a remote SSH host and cache it under `fs_key`.
    pub async fn connect_ssh_host(
        &self,
        side: SftpPaneSide,
        fs_key: &str,
        ssh_config: &SshConnectConfig,
        encoding: SftpEncoding,
    ) -> Result<String, TransportError> {
        self.connect_ssh_host_with_options(
            side,
            fs_key,
            ssh_config,
            SftpOpenOptions {
                encoding: map_ui_encoding(encoding),
                ..SftpOpenOptions::default()
            },
        )
        .await
    }

    /// Open a new live SFTP/SCP session with explicit protocol/sudo/single-channel options
    /// (`openConnection.cjs:1562-1615`, `11c1-098`, `11c1-117`, `11c1-125`, `11c1-126`, `11c1-130`).
    pub async fn connect_ssh_host_with_options(
        &self,
        side: SftpPaneSide,
        fs_key: &str,
        ssh_config: &SshConnectConfig,
        options: SftpOpenOptions,
    ) -> Result<String, TransportError> {
        self.connect_ssh_host_preferring(side, fs_key, ssh_config, options, None, false, ConnectionLog::default(), None).await
    }

    pub async fn connect_ssh_host_preferring(
        &self,
        side: SftpPaneSide,
        fs_key: &str,
        ssh_config: &SshConnectConfig,
        options: SftpOpenOptions,
        preferred: Option<Arc<SshClientConnection>>,
        dedicated_login: bool,
        log: ConnectionLog,
        request: Option<uuid::Uuid>,
    ) -> Result<String, TransportError> {
        let (tx, rx) = async_channel::bounded(32);
        let key = original_host_key(fs_key).unwrap_or(fs_key);
        let id = key.strip_prefix("host:").unwrap_or(key).to_owned();
        // Cancelling a connect future must also stop forwarding its prompts.
        let mut forwarder = tokio::task::JoinSet::new();
        forwarder.spawn(forward_connection_challenges(
            rx,
            self.event_tx.clone(),
            side,
            id,
            request,
            move |line: &str| {
                if line.ends_with(" - TCP connected") || line.contains(" - Error") {
                    return;
                }
                log.lock().push(line.replace(" - Authenticated", " - Connected"));
            },
        ));
        let result: Result<String, TransportError> = async {
        if !dedicated_login && !options.sudo && !options.single_channel_ssh {
            if let Some(connection) = preferred {
                if let Ok(home) = self
                    .attach_ssh_filesystem_with_options(fs_key, connection, options.clone())
                    .await
                {
                    return Ok(home);
                }
            } else {
                if let Some(parked) = self
                    .idle_transports
                    .find_healthy(fs_key, std::time::Instant::now())
                {
                    if let Ok(home) = self
                        .attach_ssh_filesystem_with_options(fs_key, parked, options.clone())
                        .await
                    {
                        return Ok(home);
                    }
                }
                let known = self.host_key_store.records_for_reuse();
                let (connection, _pin) = SshClientConnection::connect_or_reuse_leased(
                    ssh_config,
                    self.host_key_store.clone(),
                    &known,
                    tx,
                    false,
                    netcatty_transport::ssh::pool::LeaseKind::Sftp,
                    format!("sftp:{fs_key}"),
                    None,
                )
                .await?;
                return self
                    .attach_ssh_filesystem_with_options(fs_key, connection, options)
                    .await;
            }
        }
        let conn = Arc::new(
            SshClientConnection::connect(ssh_config, self.host_key_store.clone(), tx).await?,
        );
        self.attach_ssh_filesystem_with_options(fs_key, conn, options)
            .await
        }
        .await;
        if result.is_err() {
            let _ = forwarder.join_next().await;
        }
        result
    }

    /// Attach an SFTP/SCP session over an already-authenticated `SshClientConnection`.
    pub async fn attach_ssh_connection(
        &self,
        fs_key: &str,
        conn: Arc<SshClientConnection>,
        encoding: SftpEncoding,
    ) -> Result<String, TransportError> {
        self.attach_ssh_filesystem(fs_key, conn, map_ui_encoding(encoding)).await
    }

    pub async fn attach_ssh_filesystem(
        &self,
        fs_key: &str,
        conn: Arc<SshClientConnection>,
        transport_enc: netcatty_transport::SftpFilenameEncoding,
    ) -> Result<String, TransportError> {
        self.attach_ssh_filesystem_with_options(
            fs_key,
            conn,
            SftpOpenOptions {
                encoding: transport_enc,
                ..SftpOpenOptions::default()
            },
        )
        .await
    }

    pub async fn attach_ssh_filesystem_with_options(
        &self,
        fs_key: &str,
        conn: Arc<SshClientConnection>,
        options: SftpOpenOptions,
    ) -> Result<String, TransportError> {
        let fp = conn.endpoint_fingerprint().to_string();
        let (session, protocol) = open_sftp_or_scp(conn, options).await?;
        let home = session.home_dir().await?;
        self.register_ssh_filesystem(fs_key, fp, session, protocol);
        Ok(home)
    }

    pub(crate) fn register_ssh_filesystem(
        &self,
        key: &str,
        fingerprint: String,
        session: Arc<dyn SftpSession>,
        protocol: ActiveFileProtocol,
    ) {
        self.register_session(key, fingerprint, session);
        self.session_protocols.write().insert(key.to_owned(), protocol);
    }

    /// Stop all external-editor watchers owned by `fs_key`, cancelling any in-flight syncs
    /// and unlinking temp files (`fileWatcherBridge.cjs:517-547`, `11c3-064`, `11c1-157`).
    pub fn has_external_edit_for_session(&self, fs_key: &str) -> bool {
        self.external_watchers.read().values().any(|edit| edit.fs_key == fs_key)
    }

    pub fn stop_watchers_for_session(&self, fs_key: &str, cleanup_temp_files: bool) {
        let mut removed = Vec::new();
        self.external_watchers.write().retain(|path, watch| {
            if watch.fs_key == fs_key {
                watch.sync_cancel.cancel();
                removed.push(path.clone());
                false
            } else {
                true
            }
        });
        if cleanup_temp_files {
            for path in removed {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Invalidate and close a cached SFTP session (`fileOps.cjs:closeSftp`, `11c1-011`, `11c1-012`,
    /// `11c1-145`, `11c1-157`). Always stops external-editor watchers for `fs_key`; if active
    /// transfers hold a lease on `fs_key`, marks it soft-closed and defers closing the underlying
    /// transport until the final transfer lease releases.
    pub async fn disconnect_session(&self, fs_key: &str) -> Result<(), TransportError> {
        if let Some(session) = self.release_browse_session(fs_key) {
            session.close().await?;
        }
        Ok(())
    }

    // Remove the exact browse session before scheduling transport shutdown, allowing
    // a subsequent open of the same endpoint to register its own session.
    pub(crate) fn release_browse_session(&self, fs_key: &str) -> Option<Arc<dyn SftpSession>> {
        self.release_browser(fs_key, None)
    }

    /// An interactive terminal owns its transport. Never park it in the
    /// independent file login pool when the sidebar retires its channel.
    pub(crate) fn release_sidebar_session(
        &self,
        fs_key: &str,
        expected: &Weak<dyn SftpSession>,
    ) -> Option<Arc<dyn SftpSession>> {
        self.release_browser(fs_key, Some(expected))
    }

    fn release_browser(
        &self,
        fs_key: &str,
        sidebar: Option<&Weak<dyn SftpSession>>,
    ) -> Option<Arc<dyn SftpSession>> {
        if fs_key == LOCAL_FS_KEY {
            return None;
        }
        // Exclude a new external-edit lease while deciding whether this channel can close.
        let mut sessions = self.sessions.write();
        if let Some(expected) = sidebar {
            if !Weak::ptr_eq(expected, &Arc::downgrade(sessions.get(fs_key)?)) {
                return None;
            }
        }
        if self.session_leases.mark_soft_closed(fs_key) {
            self.stop_watchers_for_session(fs_key, true);
            return None;
        }
        self.session_leases.clear(fs_key);
        let removed = sessions.remove(fs_key);
        if let Some(ref session) = removed {
            if sidebar.is_none() && !self.window_closed.is_cancelled() {
                if let Some(conn) = session.ssh_connection() {
                    let is_sudo = session.pipelined_writer().is_some_and(|w| w.is_sudo());
                    let is_scp = self.active_protocol(fs_key) == Some(ActiveFileProtocol::Scp);
                    self.idle_transports.park(
                        fs_key,
                        conn,
                        is_sudo,
                        is_scp,
                        std::time::Instant::now(),
                    );
                }
            }
        }
        self.clear_session_state(fs_key);
        removed
    }

    pub(crate) fn idle_transport_count(&self) -> usize {
        self.idle_transports.len()
    }

    pub(crate) fn background_ingestor(&self) -> &Arc<background_events::BackgroundTransferIngestor> {
        &self.background_ingestor
    }

    pub(crate) fn has_browse_dependents(
        &self,
        key: &str,
        center: &crate::chrome::sftp::transfer_center::SftpTransferCenter,
    ) -> bool {
        self.session_leases.is_held(key)
            || self.external_watchers.read().values().any(|watch| watch.fs_key == key)
            || self.active_transfers.read().values().any(|transfer| {
                transfer.details.parent_id.is_none()
                    && (transfer.source_fs_key == key || transfer.dest_fs_key == key)
                    && center.keeps_browse_session(&transfer.transfer_id, transfer.running)
            })
    }

    pub fn take_session(&self, fs_key: &str) -> Option<Arc<dyn SftpSession>> {
        if fs_key == LOCAL_FS_KEY {
            return None;
        }
        let mut sessions = self.sessions.write();
        let removed = sessions.remove(fs_key);
        self.clear_session_state(fs_key);
        removed
    }

    pub(super) fn clear_session_state(&self, fs_key: &str) {
        self.session_protocols.write().remove(fs_key);
        self.fingerprints.write().remove(fs_key);
        self.cached_dirs.write().retain(|(k, _), _| k != fs_key);
        self.stop_watchers_for_session(fs_key, true);
    }

    pub(super) fn acquire_transfer_leases(
        &self, transfer_id: &str, source_fs: &str, dest_fs: &str,
    ) -> Vec<TransferSessionLease> {
        self.lease_registered_channels(&self.sessions.read(), transfer_id, source_fs, dest_fs)
    }

    pub(super) fn lease_registered_channels(
        &self,
        sessions: &HashMap<String, Arc<dyn SftpSession>>,
        transfer_id: &str,
        source_fs: &str,
        dest_fs: &str,
    ) -> Vec<TransferSessionLease> {
        let mut acquired = Vec::new();
        for key in [source_fs, dest_fs] {
            if key == LOCAL_FS_KEY {
                continue;
            }
            let Some(session) = sessions.get(key) else { continue };
            if self.session_leases.acquire(key, transfer_id) {
                acquired.push(TransferSessionLease {
                    key: key.to_owned(),
                    channel: Arc::downgrade(session),
                });
            }
        }
        acquired
    }

    // Keep the registry locked from generation check through removal. Otherwise
    // a concurrent registration could be closed by the previous transfer.
    fn release_channel_lease(
        &self, transfer_id: &str, lease: &TransferSessionLease,
    ) -> Option<Arc<dyn SftpSession>> {
        let mut sessions = self.sessions.write();
        let key = &lease.key;
        if sessions.get(key).is_some_and(|current| {
            !Weak::ptr_eq(&lease.channel, &Arc::downgrade(current))
        }) {
            return None;
        }
        let outcome = self.session_leases.release(key, transfer_id);
        if !outcome.released || !outcome.should_hard_close {
            return None;
        }
        let token = self.session_leases.pending_hard_close_token(key)?;
        if !self.session_leases.commit_hard_close(key, token) {
            return None;
        }
        let removed = sessions.remove(key);
        self.clear_session_state(key);
        removed
    }

    pub(super) async fn release_transfer_leases(
        &self, transfer_id: &str, leases: &[TransferSessionLease],
    ) {
        for lease in leases {
            if let Some(session) = self.release_channel_lease(transfer_id, lease) {
                let _ = session.close().await;
            }
        }
    }

    pub fn session(&self, fs_key: &str) -> Result<Arc<dyn SftpSession>, TransportError> {
        let sessions = self.sessions.read();
        self.validate_selection_sessions(&sessions)?;
        sessions.get(fs_key)
            .cloned()
            .ok_or_else(|| TransportError::Io(format!("SFTP session '{fs_key}' is not connected")))
    }

    // Caller holds the same registry lock as register_session. Directory
    // walkers use session(), while staged writes acquire both ends together.
    pub(super) fn validate_selection_sessions(
        &self, sessions: &HashMap<String, Arc<dyn SftpSession>>,
    ) -> Result<(), TransportError> {
        let changed = SELECTION_ENDPOINTS.try_with(|pin| {
            let original = &pin.captured;
            !sessions.get(&pin.source).is_some_and(|s| Arc::ptr_eq(s, &original.source))
                || !sessions.get(&pin.target).is_some_and(|s| Arc::ptr_eq(s, &original.target))
                || original.fingerprint != transfer_endpoint_fingerprint(
                    &self.fingerprints.read(), &pin.source, &pin.target,
                )
        }).unwrap_or(false);
        if changed {
            return Err(TransportError::Io(
                "The original transfer endpoints have changed. Reconnect and retry.".into(),
            ));
        }
        Ok(())
    }

    /// Resolve both under the registry lock held by register_session and take_session.
    /// A reused pane key alone cannot authorize a write to a different SSH account.
    pub(crate) fn editor_session(
        &self,
        key: &str,
        expected: Option<&str>,
    ) -> Result<(Arc<dyn SftpSession>, String), TransportError> {
        let sessions = self.sessions.read();
        let files = sessions.get(key).ok_or_else(|| TransportError::Io(
            "SFTP connection is no longer available".into(),
        ))?;
        let endpoint = self.endpoint_identity(key);
        if expected.is_some_and(|original| original != endpoint) {
            return Err(TransportError::Io("SFTP connection changed while editing".into()));
        }
        Ok((files.clone(), endpoint))
    }

    /// A live SSH transport can outlast its SFTP subsystem. Probe the subsystem itself.
    pub async fn check_session(&self, fs_key: &str) -> bool {
        if fs_key == LOCAL_FS_KEY { return true; }
        let Ok(session) = self.session(fs_key) else { return false; };
        self.check_session_handle(fs_key, &session).await
    }

    pub(crate) async fn check_session_handle(
        &self,
        fs_key: &str,
        session: &Arc<dyn SftpSession>,
    ) -> bool {
        if fs_key == LOCAL_FS_KEY {
            return true;
        }
        match self.session(fs_key) {
            Ok(current) if !Arc::ptr_eq(&current, session) => return true,
            Err(_) => return false,
            _ => {}
        }
        let alive = matches!(session.realpath(".").await,
            Ok(_) | Err(TransportError::PermissionDenied(_) | TransportError::NotFound(_)
                | TransportError::Unsupported(_)));
        if alive { return true; }
        let mut sessions = self.sessions.write();
        // A concurrent open may already have replaced the failed channel.
        if let Some(current) = sessions.get(fs_key) {
            if !Arc::ptr_eq(current, session) { return true; }
            sessions.remove(fs_key);
        }
        false
    }

    pub fn cached_entries(&self, fs_key: &str, dir_path: &str) -> Arc<Vec<SftpFileEntry>> {
        let key = (fs_key.to_string(), absolute_sftp_path(dir_path));
        self.cached_dirs
            .read()
            .get(&key)
            .and_then(|cached| cached.current.upgrade())
            .unwrap_or_default()
    }

    pub(crate) fn endpoint_identity(&self, key: &str) -> String {
        self.fingerprints.read().get(key).cloned().unwrap_or_else(|| key.to_owned())
    }

    /// Identify the directory entry being replaced or created. Its parent must already
    /// exist, but the leaf may be absent or a dangling symbolic link.
    pub(super) async fn physical_entry(session: &dyn SftpSession, path: &str) -> Result<String, TransportError> {
        let path = absolute_sftp_path(path);
        if path == netcatty_sftp_core::path::pane_root(&path) || netcatty_sftp_core::path::path_leaf(&path) == Some("..") {
            return session.realpath(&path).await;
        }
        let parent = session.realpath(&parent_posix_path(&path)).await?;
        let name = netcatty_sftp_core::path::path_leaf(&path).unwrap_or_default();
        if parent.starts_with(r"\\?\") {
            return join_transfer_entry(&parent, name).map_err(TransportError::Protocol);
        }
        Self::entry_path(&parent, name)
    }

    pub(super) async fn guard_folder_destination(&self, src_fs: &str, dst_fs: &str, src: &str, dst: &str) -> Result<(), TransportError> {
        if self.endpoint_identity(src_fs) != self.endpoint_identity(dst_fs) {
            return Ok(());
        }
        let source = self.session(src_fs)?.realpath(src).await?;
        let target = self.session(dst_fs)?;
        // Merging an existing symlink-to-directory follows that link. A new folder
        // (or a replaced dangling link) is determined by its physical parent.
        let destination = match target.realpath(dst).await {
            Ok(existing) => existing,
            Err(_) => Self::physical_entry(target.as_ref(), dst).await?,
        };
        if normalize_for_compare(&source) == normalize_for_compare(&destination) || is_descendant(&destination, &source) {
            return Err(TransportError::Io("Cannot copy or move a directory into itself.".into()));
        }
        Ok(())
    }

    /// Resolve the home directory for a connected local or remote SFTP session.
    pub async fn home_dir(&self, fs_key: &str) -> Result<String, TransportError> {
        let sess = self.session(fs_key)?;
        sess.home_dir().await
    }

    // A transfer can queue a listing before a codec switch and deliver it afterwards.
    pub(crate) fn listing_is_current(&self, key: &str, dir: &str, entries: &Arc<Vec<SftpFileEntry>>) -> bool {
        self.cached_dirs.read().get(&(key.to_owned(), absolute_sftp_path(dir)))
            .is_some_and(|cached| cached.current.as_ptr() == Arc::as_ptr(entries))
    }

    pub(crate) fn change_filename_encoding(
        &self,
        tab: &mut crate::chrome::sftp::state::SftpTabState,
        encoding: SftpEncoding,
        shared: bool,
    ) -> Result<String, TransportError> {
        let mut sessions = self.sessions.write();
        let old_key = tab.fs_key.clone();
        let session = sessions.get(&old_key).ok_or(TransportError::Cancelled)?.clone();
        let unsupported = || TransportError::Protocol("Filename encoding unavailable for this session".into());
        let old = session.filename_detector().ok_or_else(unsupported)?;
        let next = session.with_filename_encoding(map_ui_encoding(encoding)).ok_or_else(unsupported)?;
        let detector = next.filename_detector().ok_or_else(unsupported)?;
        detector.inherit_auto_resolution(old);
        // Preserve wire bytes, including non-ASCII ancestors, before publishing the new view.
        let translate = |path: &str| detector.decode_directory(old.encode_path(path).as_bytes());
        let current = translate(&tab.current_path)?;
        let home = translate(&tab.home_path)?;
        let history = tab.history.iter().map(|s| translate(s)).collect::<Result<Vec<_>, _>>()?;
        // Decoding older history entries may detect another charset. Only
        // the new live listing should revise the active Auto resolution.
        detector.inherit_auto_resolution(old);
        tab.current_path = current;
        tab.home_path = home;
        tab.history = history;
        let target_key = if shared {
            let base = old_key.split("#enc-").next().unwrap_or(&old_key);
            let new_key = format!("{base}#enc-{}", uuid::Uuid::new_v4());
            sessions.insert(new_key.clone(), next);
            let fp = self.fingerprints.read().get(&old_key).cloned();
            if let Some(fp) = fp {
                self.fingerprints.write().insert(new_key.clone(), fp);
            }
            let proto = self.session_protocols.read().get(&old_key).copied();
            if let Some(proto) = proto {
                self.session_protocols.write().insert(new_key.clone(), proto);
            }
            tab.fs_key = new_key.clone();
            new_key
        } else {
            sessions.insert(old_key.clone(), next);
            self.cached_dirs.write().retain(|(key, _), _| key != &old_key);
            old_key
        };
        Ok(target_key)
    }

}

#[cfg(test)]
mod sidebar_lease_tests;
