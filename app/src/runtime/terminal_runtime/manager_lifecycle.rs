use super::*;

impl TerminalSessionManager {
    pub fn new(host_key_store: Arc<dyn HostKeyStore>) -> Self {
        Self {
            visible_jobs: visible_jobs::Registry::default(),
            sessions: HashMap::new(),
            recording_attempts: Vec::new(),
            settings_profile:None,
            host_key_store,
            boot_epochs: Arc::new(SessionBootEpochRegistry::new()),
            next_boot_epoch: 0,
            fresh_shell_hosts: std::collections::HashSet::new(),
        }
    }

    pub fn set_fresh_shell_hosts(&mut self, hosts: std::collections::HashSet<String>) {
        self.fresh_shell_hosts = hosts;
    }

    pub(super) fn allocate_boot_epoch(&mut self) -> u64 {
        self.next_boot_epoch = self.next_boot_epoch.saturating_add(1);
        self.next_boot_epoch
    }

    pub fn with_settings_profile(mut self,path:Option<std::path::PathBuf>)->Self {
        self.settings_profile=path;self
    }

    pub fn host_key_store(&self) -> Arc<dyn HostKeyStore> {
        Arc::clone(&self.host_key_store)
    }

    pub fn set_host_key_store(&mut self, store: Arc<dyn HostKeyStore>) {
        self.host_key_store = store;
    }

    /// Spawn a new live terminal session for any terminal protocol and return its GPUI entity.
    ///
    /// Returns immediately with `SessionStatus::Connecting` so the UI tab opens with zero latency
    /// while the Tokio runtime establishes the underlying PTY/SSH/Telnet/Serial/Mosh/ET session.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_session(
        &mut self,
        session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        callbacks: TerminalRuntimeCallbacks,
        cx: &mut App,
    ) -> Entity<TerminalSessionEntity> {
        self.spawn_session_reusing(session_id, label, address, spec, theme, config, callbacks, None, cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::runtime) fn spawn_session_reusing(
        &mut self,
        session_id: impl Into<String>,
        label: impl Into<String>,
        address: impl Into<String>,
        spec: TerminalLaunchSpec,
        theme: Option<TerminalTheme>,
        config: TerminalConfig,
        callbacks: TerminalRuntimeCallbacks,
        reuse: Option<Arc<SshClientConnection>>,
        cx: &mut App,
    ) -> Entity<TerminalSessionEntity> {
        self.prepare_session(session_id,label,address,spec,theme,config,callbacks,reuse,false,cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::runtime) fn prepare_session(
        &mut self,session_id:impl Into<String>,label:impl Into<String>,address:impl Into<String>,
        spec:TerminalLaunchSpec,theme:Option<TerminalTheme>,config:TerminalConfig,
        callbacks:TerminalRuntimeCallbacks,reuse:Option<Arc<SshClientConnection>>,restored:bool,cx:&mut App,
    )->Entity<TerminalSessionEntity> {
        // Restored layouts and splits also need the fonts before the first grid measurement.
        crate::assets::ensure_terminal_fonts_registered(cx);
        let session_id = session_id.into();
        let label = label.into();
        let address = address.into();
        let spec = spec.with_session_id(session_id.clone());
        let protocol = spec.protocol_badge().to_string();

        let tokio = TokioRuntime::handle(cx);
        let boot_epoch = self.allocate_boot_epoch();
        let (ui_tx, ui_rx) = async_channel::bounded::<TerminalByteEvent>(512);
        let telnet_local_echo = matches!(&spec, TerminalLaunchSpec::Telnet(_))
            .then(|| Arc::new(AtomicBool::new(false)));
        let adapter = LiveTerminalAdapter::with_recording(
            tokio.clone(),
            session_id.clone(),
            callbacks.on_input_bytes.clone(),
            AttemptSessionLog::new(tokio.clone(), boot_epoch),
            SerialInput::from_spec(&spec, &ui_tx),
            telnet_local_echo,
            matches!(&spec, TerminalLaunchSpec::Telnet(_)).then(|| ui_tx.clone()),
            spec.input_write_policy(),
        );
        adapter.configurable_encoding.store(
            netcatty_terminal::terminal_encoding::should_sync_terminal_encoding_on_attach(
                Some(spec.protocol_badge()),
            ),
            Ordering::Release,
        );
        self.recording_attempts.retain(|old| old.strong_count() > 0);
        self.recording_attempts.push(Arc::downgrade(&adapter.recording));
        let sink: Arc<dyn TerminalByteSink> = adapter.clone();

        let entity = cx.new(|cx| {
            TerminalSessionEntity::new(
                session_id.clone(),
                label.clone(),
                address.clone(),
                protocol,
                sink,
                Some(ui_rx),
                theme,
                config,
                cx,
            )
        });

        entity.update(cx, |s, cx| {
            Self::apply_launch_spec(s, &spec, cx);
            s.on_history_command = callbacks.on_history_command.clone();
            s.on_bell = callbacks.on_bell.clone();
            s.on_osc7337 = callbacks.on_osc7337.clone();
            s.on_osc_notification = callbacks.on_osc_notification.clone().map(|cb| {
                std::rc::Rc::new(
                    move |sid: &str, note, mode, focused, cx: &mut App| {
                        cb(sid, note, mode, focused, cx);
                    },
                ) as std::rc::Rc<_>
            });
        });
        Self::watch_session_log(&entity, &adapter, cx);
        let cancel = self
            .boot_epochs
            .register_pending_boot_abort(&session_id, Some(boot_epoch));
        let script_output = Arc::new(ScriptOutputBuffer::default());
        let started_at_ms = now_millis();
        let slot_handle = RuntimeSlotHandle::new(
            boot_epoch,
            cancel.clone(),
            Arc::clone(&adapter),
            ui_tx.clone(),
            Arc::clone(&script_output),
        );
        // Atomically claim the boot-epoch slot and dispose any displaced prior session.
        let _ = self
            .boot_epochs
            .claim_session_slot(&session_id, Arc::clone(&slot_handle), Some(boot_epoch));

        let serial_open = self.sessions.get(&session_id)
            .map(|entry| entry.serial_open.clone())
            .unwrap_or_default();
        let policies;
        if restored {
            policies = HashMap::new();
            entity.update(cx, |s,cx| {
                s.set_status(TermSessionStatus::Disconnected,cx);
                s.restore_disconnected=true;
            });
        } else {
            let launch = environment::launch(&spec, self.settings_profile.as_deref());
            policies = launch_policies(&launch);
            Self::launch_transport_task(
                tokio,
                session_id.clone(),
                label.clone(),
                address.clone(),
                launch,
                super::manager_transport::PluginTerminalRuntime::for_session(&spec, &entity, self.settings_profile.as_deref(), cx),
                self.settings_profile.clone(),
                reuse,
                Arc::clone(&self.host_key_store),
                Arc::clone(&adapter),
                ui_tx.clone(),
                callbacks.for_attempt(&session_id, boot_epoch, cx),
                cancel.clone(),
                started_at_ms,
                Arc::clone(&script_output),
                Arc::clone(&self.boot_epochs),
                Arc::clone(&slot_handle),
                serial_open.clone(),
                boot_epoch,
            );
        }

        if let Some(previous) = self.sessions.insert(
            session_id.clone(),
            ManagedTerminalSession {
                opening_identity: opening_identity(&spec),
                serial_open,
                launch_policies: policies,
                session_logins: HashMap::new(),
                auto_attempt:0,
                manually_stopped:false,
                mount_sequence: boot_epoch,
                boot_epoch,
                slot_handle,
                session_id,
                label,
                address,
                spec,
                entity: entity.clone(),
                adapter,
                callbacks,
                ui_events:ui_tx,
                cancel,
                started_at_ms,
                script_output,
            },
        ) {
            previous.adapter.recording.close_session();
            previous.slot_handle.dispose();
        }

        entity
    }

    /// Reconnect an existing session in place (preserving scrollback, theme, and `TerminalView`).
    pub fn reconnect_session(&mut self,session_id:&str,cx:&mut App)->bool {
        self.reconnect_session_with_launch(session_id, None, cx)
    }

    pub(crate) fn reconnect_session_with_launch(
        &mut self,
        session_id: &str,
        launch: Option<TerminalLaunchSpec>,
        cx: &mut App,
    ) -> bool {
        if let Some(entry)=self.sessions.get_mut(session_id){entry.auto_attempt=0;}
        self.restart_transport(session_id, launch, cx)
    }
    pub fn is_current_attempt(&self, id: &str, attempt: &std::sync::Weak<LiveTerminalAdapter>) -> bool {
        self.sessions.get(id).is_some_and(|session| !session.manually_stopped &&
            attempt.ptr_eq(&Arc::downgrade(&session.adapter)))
    }
    pub fn stop_automatic_reconnect(&mut self,cx:&mut App){
        for entry in self.sessions.values_mut(){
            if entry.auto_attempt>0{entry.auto_attempt=0;entry.entity.update(cx,|s,cx|{s.auto_reconnect_notice=None;cx.notify();});}
        }
    }
    pub fn plan_automatic_retry(&mut self,event:&SshAttemptEvent)->Option<u32>{
        const MAX_AUTO_ATTEMPTS: u32 = 5;
        let entry=self.sessions.get_mut(&event.id)?;
        if entry.manually_stopped || !event.adapter.ptr_eq(&Arc::downgrade(&entry.adapter)){return None;}
        match event.outcome{
            SshAttemptOutcome::Ready=>{entry.auto_attempt=0;None}
            SshAttemptOutcome::Failed if entry.auto_attempt==0=>None,
            _ if entry.auto_attempt >= MAX_AUTO_ATTEMPTS => None,
            _ => {
                entry.auto_attempt += 1;
                Some(entry.auto_attempt)
            }
        }
    }
    pub(crate) fn set_next_ssh_input_compatibility(&mut self, id: &str, enabled: Option<bool>) {
        if let (Some(enabled), Some(entry)) = (enabled, self.sessions.get_mut(id)) {
            match &mut entry.spec {
                TerminalLaunchSpec::Ssh(config) => config.input_compatibility = enabled,
                TerminalLaunchSpec::Local(config) if config.ssh_input_compatibility.is_some() => {
                    config.ssh_input_compatibility = Some(enabled);
                }
                _ => {}
            }
        }
    }

    pub fn retry_if_current(
        &mut self, event: &SshAttemptEvent, attempt: u32, input_compatibility: Option<bool>, cx: &mut App,
    ) -> bool {
        let active = self.sessions.get(&event.id).is_some_and(|entry|
            entry.auto_attempt == attempt && event.adapter.ptr_eq(&Arc::downgrade(&entry.adapter)));
        if !active {
            return false;
        }
        self.set_next_ssh_input_compatibility(&event.id, input_compatibility);
        self.restart_transport(&event.id, None, cx)
    }

    pub(super) fn apply_launch_spec(
        session: &mut TerminalSessionEntity,
        spec: &TerminalLaunchSpec,
        cx: &mut gpui_kit::Context<TerminalSessionEntity>,
    ) {
        let protocol = spec.protocol_badge();
        let charset = spec.configured_charset();
        let remembered = session.config.encoding_preference_key.as_deref()
            .filter(|_| netcatty_domain::terminal_encoding::should_sync_terminal_encoding_on_attach(Some(protocol)))
            .and_then(|key| cx.try_global::<netcatty_terminal::backend::HostEncodingPreference>()
                .and_then(|prefs| (prefs.load)(key)));
        if session.protocol != protocol || charset.is_some() || remembered.is_some() {
            session.set_encoding(netcatty_domain::terminal_encoding::resolve_terminal_encoding_preference(
                charset, remembered.as_deref(), None,
            ), cx);
        }
        session.set_transport_protocol(protocol, cx);
        session.connection_address = spec.connection_address(&session.address);
        if let TerminalLaunchSpec::Telnet(config) = spec {
            // The vault card may still name the SSH account or a previous manual login.
            session.address = match config.username.as_deref() {
                Some(user) if !user.is_empty() => format!("{user}@{}", config.hostname),
                _ => config.hostname.clone(),
            };
        }
        let limits = match spec {
            TerminalLaunchSpec::Ssh(config) => config.jump_chain.iter().chain(std::iter::once(config))
                .map(|hop| (hop.connect_timeout_secs, hop.auth_timeout_secs)).collect(),
            _ => Vec::new(),
        };
        session.connection_clock.configure(limits);
        session.refresh_connection_clock();
        if let TerminalLaunchSpec::Local(config) = spec {
            let (program, _) = netcatty_transport::local_pty::resolve_shell_program(config);
            session.set_local_file_shell(&program);
        }
    }

    pub(super) fn restart_transport(&mut self, session_id: &str, replacement: Option<TerminalLaunchSpec>, cx: &mut App) -> bool {
        if !self.sessions.contains_key(session_id) {
            return false;
        }
        self.visible_jobs.forget_terminal(session_id);
        let boot_epoch = self.allocate_boot_epoch();
        let new_cancel = self
            .boot_epochs
            .register_pending_boot_abort(session_id, Some(boot_epoch));
        let Some(entry) = self.sessions.get_mut(session_id) else {return false;};
        entry.manually_stopped=false;
        let replaced = replacement.is_some();
        if let Some(spec) = replacement {
            entry.opening_identity = opening_identity(&spec);
            entry.spec = spec.with_session_id(session_id.to_owned());
        }
        let recording = entry.adapter.recording.successor(boot_epoch);
        entry.slot_handle.dispose();

        let tokio = TokioRuntime::handle(cx);
        let (ui_tx, ui_rx) = async_channel::bounded::<TerminalByteEvent>(512);
        let telnet_local_echo = matches!(&entry.spec, TerminalLaunchSpec::Telnet(_))
            .then(|| Arc::new(AtomicBool::new(false)));
        let new_adapter = LiveTerminalAdapter::with_recording(
            tokio.clone(), entry.session_id.clone(), entry.callbacks.on_input_bytes.clone(), recording,
            SerialInput::from_spec(&entry.spec, &ui_tx),
            telnet_local_echo,
            matches!(&entry.spec, TerminalLaunchSpec::Telnet(_)).then(|| ui_tx.clone()),
            entry.spec.input_write_policy(),
        );
        new_adapter.configurable_encoding.store(
            netcatty_terminal::terminal_encoding::should_sync_terminal_encoding_on_attach(
                Some(entry.spec.protocol_badge()),
            ),
            Ordering::Release,
        );
        self.recording_attempts.retain(|old| old.strong_count() > 0);
        self.recording_attempts.push(Arc::downgrade(&new_adapter.recording));
        entry.ui_events=ui_tx.clone();
        let new_script_output = Arc::new(ScriptOutputBuffer::default());
        let started_at_ms = now_millis();
        let new_slot_handle = RuntimeSlotHandle::new(
            boot_epoch,
            new_cancel.clone(),
            Arc::clone(&new_adapter),
            ui_tx.clone(),
            Arc::clone(&new_script_output),
        );
        let _ = self.boot_epochs.claim_session_slot(
            &entry.session_id,
            Arc::clone(&new_slot_handle),
            Some(boot_epoch),
        );

        entry.boot_epoch = boot_epoch;
        entry.slot_handle = Arc::clone(&new_slot_handle);
        entry.adapter = Arc::clone(&new_adapter);
        entry.cancel = new_cancel.clone();
        entry.script_output = Arc::clone(&new_script_output);
        entry.started_at_ms = started_at_ms;

        let sink: Arc<dyn TerminalByteSink> = new_adapter.clone();
        let messages = netcatty_ui::i18n::Messages::current(cx);
        let attempt_message = if entry.auto_attempt == 0 {
            messages.text("terminal.progress.reconnecting").to_owned()
        } else {
            messages.format("terminal.progress.autoReconnectAttempt",&[("attempt",&entry.auto_attempt.to_string())])
        };
        entry.entity.update(cx, |session, cx| {
            session.auto_reconnect_notice=None;
            session.replace_sink(sink);
            if replaced {
                Self::apply_launch_spec(session, &entry.spec, cx);
            }
            session.attach_stream(ui_rx, cx);
            session.set_status(TermSessionStatus::Reconnecting, cx);
            session.push_connection_log(attempt_message.clone());
            session.reconnect_message=Some(attempt_message);
        });

        Self::watch_session_log(&entry.entity, &new_adapter, cx);
        let mut launch = environment::launch(&entry.spec, self.settings_profile.as_deref());
        entry.launch_policies = launch_policies(&launch);
        if entry.auto_attempt > 0 {
            if let TerminalLaunchSpec::Ssh(config) = &mut launch {
                if !config.startup_command_is_session_override {
                    config.startup_command = None;
                }
            }
        }
        Self::launch_transport_task(
            tokio,
            entry.session_id.clone(),
            entry.label.clone(),
            entry.address.clone(),
            launch,
            super::manager_transport::PluginTerminalRuntime::for_session(&entry.spec, &entry.entity, self.settings_profile.as_deref(), cx),
            self.settings_profile.clone(),
            None,
            Arc::clone(&self.host_key_store),
            new_adapter,
            ui_tx,
            entry.callbacks.for_attempt(session_id, boot_epoch, cx),
            new_cancel,
            started_at_ms,
            new_script_output,
            Arc::clone(&self.boot_epochs),
            new_slot_handle,
            entry.serial_open.clone(),
            boot_epoch,
        );
        true
    }

    /// Stop the active attempt while keeping the pane and launch details for reconnect.
    pub fn disconnect_session(&mut self, session_id: &str, cx: &mut App) {
        if let Some(entry) = self.sessions.get_mut(session_id) {
            if entry.manually_stopped { return; }
            entry.auto_attempt=0;
            entry.manually_stopped=true;
            self.boot_epochs.abort_pending_boot(session_id, Some(entry.boot_epoch));
            entry.cancel.cancel();
            entry.adapter.close();
            entry.script_output.mark_closed();
            entry.entity.update(cx, |session, cx| {
                session.auto_reconnect_notice=None;
                session.detach_stream();
                session.dismiss_prompt(cx);
                session.last_error = None;
                session.exit_code = None;
                session.push_connection_log("Disconnected by user.");
                session.set_status(TermSessionStatus::Disconnected, cx);
            });
        }
    }

    /// Permanently close a terminal session, stopping background probes and freeing its transport.
    pub fn close_session(&mut self, session_id: &str) {
        self.visible_jobs.forget_terminal(session_id);
        if let Some(entry) = self.sessions.remove(session_id) {
            self.boot_epochs.abort_pending_boot(session_id, Some(entry.boot_epoch));
            self.boot_epochs.remove_if_epoch(session_id, Some(entry.boot_epoch));
            self.boot_epochs.forget_boot_epoch(session_id, Some(entry.boot_epoch));
            entry.adapter.recording.close_session();
            // Stop delivery to the closing window before waking the transport on its I/O thread.
            entry.slot_handle.dispose();
            if let Some(root) = self.settings_profile.as_deref() {
                netcatty_transport::ai::ToolOutputProfile::close_terminal(root, session_id);
            }
        }
    }

    pub fn clear_compose_histories(&self, cx: &mut App) {
        for entry in self.sessions.values() {
            entry.entity.update(cx, |session, cx| {
                session.compose.clear_history();
                cx.notify();
            });
        }
    }

    pub fn remember_login_for_session(
        &mut self,
        id: &str,
        hostname: &str,
        port: u16,
        login: &netcatty_domain::ssh_login::SshLogin,
        identity_id: Option<String>,
    ) {
        let Some(session) = self.sessions.get_mut(id) else {
            return;
        };
        let cfg = match &mut session.spec {
            TerminalLaunchSpec::Ssh(cfg) => Some(cfg),
            TerminalLaunchSpec::Mosh(cfg) => cfg.ssh.as_deref_mut(),
            TerminalLaunchSpec::EternalTerminal(cfg) => cfg.ssh.as_deref_mut(),
            _ => None,
        };
        let Some(cfg) = cfg else {
            return;
        };
        let Some(node) = login_endpoint(cfg, hostname, port) else { return };
        let key = (node.vault_host_id.clone(), node.hostname.to_ascii_lowercase(), node.port);
        let policy = session.launch_policies.get(&key).copied();
        session.session_logins.entry(key)
            .and_modify(|record| {
                record.login = login.clone();
                record.identity_id.clone_from(&identity_id);
            })
            .or_insert_with(|| SessionLogin {
                identity_id,
                saved_username: node.username.clone(),
                saved_auth_fingerprint: {
                    // Fingerprinting can read identity files. Only do it when a
                    // login is provided, never on every terminal launch.
                    let mut effective = node.clone();
                    if let Some(policy) = policy {
                        effective.host_key_policy = policy;
                    }
                    profile_auth_fingerprint(&effective)
                },
                login: login.clone(),
            });
        node.set_login(login);
    }

    /// Only the final destination's choice belongs to the file panel, never
    /// an independently authenticated jump host. A manual login clears the
    /// saved identity, which is distinct from having no session override.
    pub(crate) fn file_login_identity(&self, id: &str, host_id: &str) -> Option<&Option<String>> {
        let session = self.sessions.get(id)?;
        let cfg = session.spec.ssh_config()?;
        if cfg.vault_host_id.as_deref() != Some(host_id) {
            return None;
        }
        let key = (cfg.vault_host_id.clone(), cfg.hostname.to_ascii_lowercase(), cfg.port);
        let record = session.session_logins.get(&key)?;
        (record.login.username == cfg.username).then_some(&record.identity_id)
    }

    /// A terminal's own file browser inherits credentials entered for this session
    /// only while the saved login still matches the profile that prompted for them.
    pub fn apply_session_logins_for_files(&self, id: &str, requested: &mut SshConnectConfig) {
        let Some(session) = self.sessions.get(id) else { return };
        let apply = |node: &mut SshConnectConfig| {
            let key = (node.vault_host_id.clone(), node.hostname.to_ascii_lowercase(), node.port);
            if let Some(record) = session.session_logins.get(&key) {
                if node.username == record.saved_username &&
                    profile_auth_fingerprint(node) == record.saved_auth_fingerprint {
                    node.set_login(&record.login);
                }
            }
        };
        apply(requested);
        for hop in &mut requested.jump_chain {
            apply(hop);
        }
    }

    pub fn local_shell_pid(&self, id: &str) -> Option<u32> {
        self.sessions.get(id)?.adapter.compose_source.local.read().as_ref()?.pid()
    }

    pub(super) fn watch_session_log(entity: &Entity<TerminalSessionEntity>, adapter: &Arc<LiveTerminalAdapter>, cx: &mut App) {
        let entity = entity.downgrade();
        let sink: Arc<dyn TerminalByteSink> = adapter.clone();
        let sink = Arc::downgrade(&sink);
        let mut updates = adapter.recording.subscribe();
        cx.spawn(async move |cx| {
            loop {
                let status = updates.borrow_and_update().clone();
                let applied = entity.update(cx, |session, cx| {
                    if !sink.ptr_eq(&Arc::downgrade(&session.sink)) {
                        return false;
                    }
                    session.set_session_log_status(status.manual_active, status.preferred_path().is_some(), cx);
                    true
                });
                if !matches!(applied, Ok(true)) || updates.changed().await.is_err() {
                    break;
                }
            }
        }).detach();
    }

    pub(crate) fn session_log_attempt(&self, id: &str) -> Option<(u64, Arc<AttemptSessionLog>)> {
        let session = self.sessions.get(id)?;
        Some((session.boot_epoch, session.adapter.recording.clone()))
    }

    pub(crate) fn mount_sequence(&self, id: &str) -> Option<u64> {
        self.sessions.get(id).map(|entry| entry.mount_sequence)
    }

    pub fn session_generation(&self, id: &str) -> Option<u64> {
        self.sessions.get(id).map(|entry| entry.boot_epoch)
    }

    pub fn session_launch_spec(&self, id: &str) -> Option<&TerminalLaunchSpec> {
        self.sessions.get(id).map(|s| &s.spec)
    }

    pub fn update_local_launch(&mut self, id: &str, config: LocalPtyConfig) {
        if let Some(entry) = self.sessions.get_mut(id) {
            if matches!(entry.spec, TerminalLaunchSpec::Local(_)) {
                entry.spec = TerminalLaunchSpec::Local(config);
                entry.opening_identity = opening_identity(&entry.spec);
            }
        }
    }

    /// Live sessions in creation order (oldest first) for host-owned listings.
    pub fn session_entities(&self) -> Vec<(String, Entity<TerminalSessionEntity>)> {
        let mut items: Vec<_> = self
            .sessions
            .iter()
            .map(|(id, entry)| (entry.mount_sequence, id.clone(), entry.entity.clone()))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        items.into_iter().map(|(_, id, entity)| (id, entity)).collect()
    }

    /// Lookup a live session entity by ID.
    pub fn get_session(&self, session_id: &str) -> Option<Entity<TerminalSessionEntity>> {
        self.sessions.get(session_id).map(|m| m.entity.clone())
    }

    /// Return active `Arc<dyn TerminalTransport>` (used by SFTP / System Manager / AI tools).
    pub fn get_transport(&self, session_id: &str) -> Option<Arc<dyn TerminalTransport>> {
        self.sessions
            .get(session_id)
            .and_then(|m| m.adapter.current_transport())
    }

    /// Return active `Arc<SshClientConnection>` for an SSH session (used by SFTP / PortForward / SystemManager).
    pub fn get_ssh_connection(&self, session_id: &str) -> Option<Arc<SshClientConnection>> {
        self.sessions
            .get(session_id)
            .and_then(|m| m.adapter.current_ssh_connection())
    }

    pub(crate) fn reusable_shell_connection(&self, id: &str, target: &TerminalLaunchSpec) -> Option<Arc<SshClientConnection>> {
        let TerminalLaunchSpec::Ssh(requested) = target else {
            return None;
        };
        if requested.x11_forwarding || self.fresh_shell_hosts.contains(&requested.hostname) {
            return None;
        }
        let conn = self.get_ssh_connection(id)?;
        // Compare the same effective settings used when actually dialing the connection.
        let TerminalLaunchSpec::Ssh(target) = environment::launch(target, self.settings_profile.as_deref()) else {
            return None;
        };
        if target.x11_forwarding {
            return None;
        }
        conn.can_reuse_for(&target, &self.host_key_store.records_for_reuse(),
            netcatty_transport::ssh::pool::ReuseKind::Shell).then_some(conn)
    }

    pub fn reusable_sftp_connection(
        &self, host_id: &str, cfg: &SshConnectConfig, cx: &App,
    ) -> Option<Arc<SshClientConnection>> {
        let known = self.host_key_store.records_for_reuse();
        self.sessions.values()
            .filter(|entry| entry.entity.read(cx).host_id.as_deref() == Some(host_id))
            .filter_map(|entry| entry.adapter.current_ssh_connection())
            .find(|conn| conn.allows_directory_probe() && conn.can_reuse_for(cfg, &known,
                netcatty_transport::ssh::pool::ReuseKind::Channel))
    }

    /// Return the live ANSI-stripped `ScriptOutputBuffer` for a session (used by `ScriptRunner`).
    pub fn get_script_output_buffer(&self, session_id: &str) -> Option<Arc<ScriptOutputBuffer>> {
        self.sessions
            .get(session_id)
            .map(|m| Arc::clone(&m.script_output))
    }

    /// Export recent visible/scrollback screen text for AI / MCP `read_context`.
    pub fn screen_snapshot_text(
        &self,
        session_id: &str,
        max_rows: usize,
        cx: &App,
    ) -> Option<String> {
        let entity = self.sessions.get(session_id)?.entity.clone();
        Some(entity.read(cx).screen_snapshot_text(max_rows))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn et_quit_guard(&self) -> Option<impl std::future::Future<Output = ()> + use<>> {
        let mut pending: Vec<_> = self.sessions.values()
            .filter(|session| matches!(session.spec, TerminalLaunchSpec::EternalTerminal(_)))
            .map(|session| (session.slot_handle.task_done.clone(), session.adapter.current_transport()))
            .collect();
        if pending.is_empty() { return None; }
        Some(async move {
            // Keep the final reference until both the event pump and close task let go.
            // Dropping it here finishes TempDir removal before GPUI ends its 200 ms drain.
            let _ = tokio::time::timeout(Duration::from_millis(150), async {
                loop {
                    pending.retain(|(done, transport)| match transport {
                        Some(transport) => Arc::strong_count(transport) > 1,
                        None => !done.is_cancelled(),
                    });
                    if pending.is_empty() { break; }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }).await;
        })
    }

}
