use super::*;

pub(super) enum SshShellCmd {
    Data(Bytes),
    Resize(u16, u16),
}

/// Interactive SSH2 shell implementing `TerminalTransport` with out-of-band priority
/// Ctrl+C (`0x03`), keepalive disconnect propagation, isolated aux exec, distro detection,
/// and live `ServerStats` collection.
pub struct SshTransport {
    pub(super) session_id: String,
    // A reconnect can reuse the session id while the old sample is still in flight.
    stats_samples: crate::shared_stats::SharedStats<(String, Option<u32>)>,
    pub(super) connection: Arc<SshClientConnection>,
    pub(super) events_rx: async_channel::Receiver<TransportEvent>,
    pub(super) events_tx: async_channel::Sender<TransportEvent>,
    pub(super) cmd_tx: mpsc::Sender<SshShellCmd>,
    pub(super) urgent_tx: mpsc::UnboundedSender<Bytes>,
    pub(super) cancel: CancellationToken,
    pub(super) closed: Arc<AtomicBool>,
    pub(super) unexpected_end:Arc<AtomicBool>,
    pub(super) is_network_device: bool,
    pub(super) single_channel_ssh: bool,
    pub(super) keepalive_enabled: bool,
}

/// Sentinel error detail returned when a reused idle-parked shell channel exits
/// immediately during the liveness settle window (SSH-08), signalling callers to
/// fall back to a fresh SSH dial.
pub const REUSED_SHELL_LIVENESS_FAILED: &str = "reused_shell_immediate_exit";

pub fn is_reused_shell_liveness_error(err: &TransportError) -> bool {
    matches!(err, TransportError::Io(msg) if msg.contains(REUSED_SHELL_LIVENESS_FAILED))
}

pub(super) async fn wait_for_reused_shell_liveness(
    ch_read: &mut russh::ChannelReadHalf,
    liveness_ms: u64,
) -> Result<Vec<Bytes>, ()> {
    if liveness_ms == 0 {
        return Ok(Vec::new());
    }
    let mut buffered = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_millis(liveness_ms);
    loop {
        match tokio::time::timeout_at(deadline, ch_read.wait()).await {
            Err(_) => {
                // Settle window elapsed with the channel still open -> shell is alive!
                return Ok(buffered);
            }
            Ok(Some(ChannelMsg::Data { data })) => {
                buffered.push(Bytes::copy_from_slice(&data));
            }
            Ok(Some(ChannelMsg::ExtendedData { data, .. })) => {
                buffered.push(Bytes::copy_from_slice(&data));
            }
            Ok(
                None
                | Some(ChannelMsg::Eof)
                | Some(ChannelMsg::Close)
                | Some(ChannelMsg::ExitStatus { .. })
                | Some(ChannelMsg::ExitSignal { .. }),
            ) => {
                return Err(());
            }
            Ok(Some(_)) => {
                // Ignore WindowAdjusted / Success / etc. while waiting for settle.
            }
        }
    }
}

impl SshTransport {
    pub async fn connect(
        config: SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
    ) -> Result<Self, TransportError> {
        let (events_tx, events_rx) = async_channel::bounded(512);
        Self::connect_with_events(config, host_key_store, events_tx, events_rx).await
    }

    /// Connect with caller-owned event channels so interactive handshake prompts
    /// (`HostKeyVerify`, `Password`, `Passphrase`, `KeyboardInteractive`) can be
    /// pumped to the UI while `connect_with_events` is still awaiting authentication.
    pub async fn connect_with_events(
        config: SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
    ) -> Result<Self, TransportError> {
        Self::connect_shell(config, host_key_store, events_tx, events_rx, false).await
    }

    /// User-initiated terminal connection can request another credential for the destination.
    pub async fn connect_interactive(
        config: SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
    ) -> Result<Self, TransportError> {
        Self::connect_shell(config, host_key_store, events_tx, events_rx, true).await
    }

    async fn connect_shell(
        config: SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
        allow_login_retry: bool,
    ) -> Result<Self, TransportError> {
        let _ = events_tx.try_send(TransportEvent::Status(SessionStatus::Connecting));

        let connection = Arc::new(
            SshClientConnection::connect_with_login_prompt(&config, host_key_store, events_tx.clone(), allow_login_retry).await?,
        );
        Self::open_on_connection(config, connection, events_tx, events_rx).await
    }

    /// Open a separate terminal channel on an already authenticated connection.
    pub async fn open_on_connection(
        config: SshConnectConfig,
        connection: Arc<SshClientConnection>,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
    ) -> Result<Self, TransportError> {
        Self::open_on_connection_with_liveness_ms(
            config,
            connection,
            events_tx,
            events_rx,
            idle_park_policy::resolve_reused_shell_liveness_ms(None),
        )
        .await
    }

    /// Like `open_on_connection`, with an explicit liveness settle window (ms)
    /// for reused idle-parked / reconnect-risk transports (SSH-08).
    pub async fn open_on_connection_with_liveness_ms(
        config: SshConnectConfig,
        connection: Arc<SshClientConnection>,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
        liveness_ms: u64,
    ) -> Result<Self, TransportError> {
        let total_hops = (config.jump_chain.len() + 1) as u32;
        let target_addr = format_chain_hop_address(&config.hostname, config.port);
        let target_label = route_label(&config, total_hops, total_hops);
        emit_connection_progress(
            &events_tx,
            total_hops,
            total_hops,
            &target_label,
            &target_addr,
            ConnectionStage::Shell,
            None,
        );
        let (confirm_reused_liveness, pooled_id_for_denylist) = {
            let reg = connection.pool_registration.read();
            if let Some(owner) = reg.as_ref() {
                if let Some(target_pool) = owner.pool() {
                    let was_idle =
                        target_pool.transport_state(&owner.id) == Some(pool::TransportState::Idle);
                    let had_reconnect_risk = target_pool
                        .consume_pending_shell_reconnect_risk(&owner.id)
                        .is_some();
                    let remote_ver = connection.server_id.read().clone();
                    let confirm = idle_park_policy::should_confirm_reused_shell_liveness(
                        was_idle,
                        had_reconnect_risk,
                        &remote_ver,
                    );
                    (confirm, Some((target_pool, owner.id.clone())))
                } else {
                    (false, None)
                }
            } else {
                (false, None)
            }
        };
        let pending_lease = connection.channel_lease(pool::LeaseKind::Shell, false)?;
        let opening = connection.opening_shell.lock().await;
        let has_other_shell =
            !connection.shell_sessions.read().is_empty() && connection.allows_directory_probe();
        let before = if has_other_shell {
            connection.terminal_login_pids().await
        } else {
            Vec::new()
        };
        if let [only] = before.as_slice() {
            let mut sessions = connection.shell_sessions.write();
            if sessions.len() == 1 {
                *sessions.values_mut().next().unwrap() = Some(*only);
            }
        }
        let channel = connection.open_session_channel().await?;
        tracing::debug!(session_id = %config.session_id, "SSH session channel opened");
        if !config.single_channel_ssh && !single_channel_software(&connection.server_id.read()) {
            for (k, v) in &config.env {
                let _ = channel.set_env(false, k.clone(), v.clone()).await;
            }
        }
        if config.agent_forwarding {
            let _ = channel.agent_forward(false).await;
        }
        if config.x11_forwarding {
            let fake_cookie_hex = uuid::Uuid::new_v4().simple().to_string();
            let display = config
                .x11_display
                .clone()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    config
                        .env
                        .iter()
                        .find(|(k, _)| k == "DISPLAY")
                        .map(|(_, v)| v.clone())
                });
            connection.attach_x11_forwarding(Some(x11_forwarding::X11ForwardingSession::new(
                display,
                fake_cookie_hex.clone(),
            )));
            let _ = channel
                .request_x11(
                    false,
                    false,
                    x11_forwarding::MIT_MAGIC_COOKIE_PROTOCOL,
                    fake_cookie_hex,
                    0,
                )
                .await;
        }
        channel
            .request_pty(
                true,
                &config.term,
                u32::from(config.cols.max(1)),
                u32::from(config.rows.max(1)),
                0,
                0,
                &[],
            )
            .await
            .map_err(|e| TransportError::Io(format!("PTY request failed: {e}")))?;
        channel
            .request_shell(true)
            .await
            .map_err(|e| TransportError::Io(format!("shell request failed: {e}")))?;

        let (mut ch_read, ch_write) = channel.split();
        let buffered_liveness_output = if confirm_reused_liveness {
            match wait_for_reused_shell_liveness(&mut ch_read, liveness_ms).await {
                Ok(buffered) => buffered,
                Err(()) => {
                    let _ = ch_write.close().await;
                    drop(opening);
                    drop(pending_lease);
                    if let Some((target_pool, transport_id)) = pooled_id_for_denylist {
                        if let Some(ref ep) = connection.registry_endpoint {
                            let key = pool::build_endpoint_key(ep);
                            target_pool.mark_endpoint_no_idle_park(&key);
                        }
                        target_pool.evict_where(
                            REUSED_SHELL_LIVENESS_FAILED,
                            false,
                            |c| c.pool_transport_id().as_deref() == Some(transport_id.as_str()),
                        );
                    }
                    return Err(TransportError::Io(REUSED_SHELL_LIVENESS_FAILED.into()));
                }
            }
        } else {
            Vec::new()
        };

        let mut login_pid = None;
        if has_other_shell && before.len() == connection.shell_sessions.read().len() {
            for _ in 0..3 {
                let candidates = connection
                    .terminal_login_pids()
                    .await
                    .into_iter()
                    .filter(|pid| !before.contains(pid))
                    .collect::<Vec<_>>();
                if let [pid] = candidates.as_slice() {
                    login_pid = Some(*pid);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        }
        connection
            .shell_sessions
            .write()
            .insert(config.session_id.clone(), login_pid);
        let shell_lease = match pending_lease {
            Some(lease) => Some(lease),
            None => connection.channel_lease(pool::LeaseKind::Shell, true)?,
        };
        if let Some(lease) = &shell_lease {
            lease.pool.mark_shell_open(&lease.id, login_pid);
        }
        drop(opening);
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<SshShellCmd>(256);
        let (urgent_tx, mut urgent_rx) = mpsc::unbounded_channel::<Bytes>();
        let cancel = CancellationToken::new();
        let closed = Arc::new(AtomicBool::new(false));
        let unexpected_end=Arc::new(AtomicBool::new(false));
        let network_loss=unexpected_end.clone();

        emit_connection_progress(
            &events_tx,
            total_hops,
            total_hops,
            &target_label,
            &target_addr,
            ConnectionStage::Connected,
            None,
        );
        let _ = events_tx.try_send(TransportEvent::Status(SessionStatus::Connected));
        for chunk in buffered_liveness_output {
            let _ = events_tx.send(TransportEvent::FileTransferOutput(chunk)).await;
        }

        // Send startup command if configured.
        if let Some(ref startup) = config.startup_command {
            if !startup.trim().is_empty() {
                let mut payload = startup.clone();
                if !payload.ends_with('\n') && !payload.ends_with('\r') {
                    payload.push('\n');
                }
                let _ = cmd_tx.send(SshShellCmd::Data(Bytes::from(payload))).await;
            }
        }

        // Split channel I/O loop with biased select giving urgent Ctrl+C priority (#15 #2).
        let events_tx_loop = events_tx.clone();
        let cancel_loop = cancel.clone();
        let mut disc_rx = connection.subscribe_disconnect();
        let peer_disconnect = connection.peer_disconnect.clone();
        tokio::spawn(async move {
            let _shell_lease = shell_lease;
            let mut end = remote_exit::ShellEnd::default();
            let mut write_error = None;
            loop {
                let bytes = tokio::select! {
                    biased;
                    _ = cancel_loop.cancelled() => {
                        let _ = ch_write.eof().await;
                        let _ = ch_write.close().await;
                        break;
                    }
                    Some(urgent) = urgent_rx.recv() => {
                        // Drain queued normal writes so Ctrl+C bypasses any backlog.
                        // Write only raw 0x03 to the PTY stream so the remote TTY line discipline
                        // delivers SIGINT without sending an unsolicited SSH signal("INT") packet (11b3-169).
                        while cmd_rx.try_recv().is_ok() {}
                        urgent
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            SshShellCmd::Data(bytes) => bytes,
                            SshShellCmd::Resize(cols, rows) => {
                                let _ = ch_write.window_change(u32::from(cols.max(1)), u32::from(rows.max(1)), 0, 0).await;
                                continue;
                            }
                        }
                    }
                    msg = ch_read.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data }) => {
                                end.output(&data);
                                if events_tx_loop.send(TransportEvent::Output(data)).await.is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                end.output(&data);
                                if events_tx_loop.send(TransportEvent::Output(data)).await.is_err() {
                                    break;
                                }
                            }
                            Some(ChannelMsg::ExitStatus { exit_status }) => {
                                end.code = Some(exit_status as i32);
                            }
                            Some(ChannelMsg::ExitSignal {signal_name,..})=>end.signal=Some(signal_name),
                            // EOF ends the output stream. ExitStatus and ExitSignal may follow
                            // before Close, and distinguish logout from network loss.
                            Some(ChannelMsg::Eof)=>{},
                            Some(ChannelMsg::Close) => {
                                end.channel_closed = true;
                                break;
                            }
                            None => break,
                            _ => {}
                        }
                        continue;
                    }
                    // The final data, exit-status and channel close may already be queued
                    // when the peer shuts down its transport immediately after logout.
                    Ok(()) = disc_rx.changed() => {
                        if *disc_rx.borrow() { break; }
                        continue;
                    }
                };
                // A peer may never replenish this channel's send window. On cancellation
                // drop the pending write and let the loop close just this shell above.
                tokio::select! {
                    biased;
                    _ = cancel_loop.cancelled() => continue,
                    _ = disc_rx.changed() => break,
                    result = ch_write.data_bytes(bytes) => {
                        if let Err(error) = result {
                            write_error = Some(error.to_string());
                            break;
                        }
                    }
                }
            }
            network_loss.store(end.code.is_none() && end.signal.is_none() && !cancel_loop.is_cancelled(), Ordering::Release);
            let mut exit = end.classify(cancel_loop.is_cancelled());
            if exit == netcatty_domain::session_exit::SessionExit::Unexpected {
                let peer = peer_disconnect.borrow().clone();
                if let Some(detail) = write_error.or_else(||peer.as_ref().filter(|p|p.io_error).map(|p|p.detail.clone())) {
                    let _ = events_tx_loop.send(TransportEvent::Error(format!("SSH connection lost: {detail}"))).await;
                } else if peer.is_some() {
                    exit = netcatty_domain::session_exit::SessionExit::RemoteClosedWithoutStatus;
                }
            }
            let _ = events_tx_loop.send(TransportEvent::Exited(exit)).await;
            let _ = events_tx_loop
                .send(TransportEvent::Status(SessionStatus::Disconnected))
                .await;
        });

        Ok(Self {
            session_id: config.session_id,
            stats_samples: Default::default(),
            connection,
            events_rx,
            events_tx,
            cmd_tx,
            urgent_tx,
            cancel,
            closed,
            unexpected_end,
            is_network_device: config.is_network_device,
            single_channel_ssh: config.single_channel_ssh,
            keepalive_enabled: config.keepalive_interval_secs > 0,
        })
    }

    pub fn ended_without_remote_exit(&self)->bool { self.unexpected_end.load(Ordering::Acquire) }

    pub fn connection(&self) -> Arc<SshClientConnection> {
        Arc::clone(&self.connection)
    }

    /// Detect the remote OS / Linux distribution via SSH banner inspection first,
    /// falling back to an isolated aux `exec` channel when safe (`04d3-015`, `04d3-016`).
    pub async fn probe_distro(&self) -> Result<String, TransportError> {
        let banner = self.connection.server_id();
        if !self.is_network_device && is_windows_ssh_banner(&banner) {
            let distro = "windows".to_string();
            let _ = self
                .events_tx
                .try_send(TransportEvent::DistroDetected(distro.clone()));
            return Ok(distro);
        }
        let vendor = detect_vendor_from_ssh_version(Some(&banner));
        if !vendor.is_empty() {
            let distro = vendor.to_string();
            let _ = self
                .events_tx
                .try_send(TransportEvent::DistroDetected(distro.clone()));
            return Ok(distro);
        }
        if self.is_network_device
            || self.single_channel_ssh
            || self.connection.is_single_channel()
        {
            return Err(TransportError::Unsupported(
                "SSH distro probe skipped for network device or single-channel server".into(),
            ));
        }

        let probe_cmd = super::bounded_exec::with_posix_remote_watchdog(
            "if [ -f /etc/os-release ]; then cat /etc/os-release; else uname -s; fi",
            super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS,
        );
        let out = self
            .connection
            .exec_one_shot_with_options(
                &probe_cmd,
                ExecOneShotOptions {
                    opening_timeout_ms: Some(super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS),
                    run_timeout_ms: Some(super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS),
                    guard_single_channel_ssh: true,
                    invalidate_on_open_timeout: false,
                    invalidate_transport_on_abort: false,
                    ..Default::default()
                },
            )
            .await?;
        if out.exit_code != 0 {
            return Err(TransportError::Protocol(format!(
                "SSH distro probe exited with code {}",
                out.exit_code
            )));
        }
        let Some(distro) = parse_optional_distro_output(&out.stdout) else {
            return Err(TransportError::Protocol(
                "SSH distro probe did not yield a recognized OS or distribution".into(),
            ));
        };
        let _ = self
            .events_tx
            .try_send(TransportEvent::DistroDetected(distro.clone()));
        Ok(distro)
    }

    /// Collect live CPU, Memory, Disk, Network, Uptime, and LoadAvg telemetry via aux `exec`.
    pub async fn collect_server_stats(
        &self,
        prev_sample: Option<&mut NetCpuSample>,
    ) -> Result<ServerStats, TransportError> {
        let banner = self.connection.server_id();
        if self.is_network_device
            || self.single_channel_ssh
            || self.connection.is_single_channel()
            || is_windows_ssh_banner(&banner)
            || !detect_vendor_from_ssh_version(Some(&banner)).is_empty()
        {
            return Err(TransportError::Unsupported(
                "Server stats polling is skipped for non-POSIX, network device, or single-channel SSH servers"
                    .into(),
            ));
        }
        let cmd = super::stats_command::TERMINAL_STATS;
        let connection = Arc::clone(&self.connection);
        let command = super::bounded_exec::with_posix_remote_watchdog(
            cmd,
            super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS,
        );
        let sample_key = crate::shared_stats::shared_server_stats_key(&self.session_id);
        let ping_enabled = self.keepalive_enabled;
        let (stdout, latency_ms) = self.stats_samples
            .sample(
                &sample_key,
                true,
                std::time::Duration::ZERO,
                std::time::Instant::now(),
                move |_| async move {
                    // Share the RTT with joined readers. Never dial another TCP socket
                    // or send global requests when keepalives were disabled.
                    let ping = async {
                        if !ping_enabled { return None; }
                        connection.transport_ping_ms(std::time::Duration::from_secs(3)).await
                            .map(|ms| ms.round() as u32)
                    };
                    let opts = ExecOneShotOptions {
                        opening_timeout_ms: Some(super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS),
                        run_timeout_ms: Some(super::bounded_exec::AUXILIARY_EXEC_TIMEOUT_MS),
                        guard_single_channel_ssh: true,
                        invalidate_on_open_timeout: false,
                        invalidate_transport_on_abort: false,
                        ..Default::default()
                    };
                    let (out, latency) = tokio::join!(
                        connection.exec_one_shot_with_options(&command, opts),
                        ping
                    );
                    out.map(|result| (result.stdout, latency)).map_err(|err| err.to_string())
                },
            )
            .await
            .map_err(TransportError::Protocol)?;
        // Return a sample only once. The caller delivers it to the matching terminal.
        if !stdout.lines().any(|line| line.starts_with("CPU ") || line.starts_with("CPU_PCT ") || line.starts_with("MEM MemTotal:") || line.starts_with("DISK ")) {
            return Err(TransportError::Protocol("No server metrics in SSH response".into()));
        }
        let mut sample = parse_server_stats(&stdout, prev_sample);
        sample.latency_ms = latency_ms;
        Ok(sample)
    }
}

#[async_trait]
impl TerminalTransport for SshTransport {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.events_rx.clone()
    }

    async fn transport_ping(&self, timeout: std::time::Duration) -> Option<f64> {
        if !self.keepalive_enabled {
            return None;
        }
        self.connection.transport_ping_ms(timeout).await
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Relaxed) || self.connection.is_disconnected() {
            return Err(TransportError::Io("SSH session closed".into()));
        }
        self.cmd_tx
            .send(SshShellCmd::Data(data))
            .await
            .map_err(|_| TransportError::Io("SSH channel closed".into()))
    }

    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        self.cmd_tx
            .send(SshShellCmd::Resize(cols, rows))
            .await
            .map_err(|_| TransportError::Io("SSH channel closed".into()))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.urgent_tx
            .send(Bytes::from_static(&[0x03]))
            .map_err(|_| TransportError::Io("SSH channel closed".into()))
    }

    async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError> {
        self.connection.exec_one_shot(command).await
    }

    async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        self.connection
            .exec_one_shot_with_options(command, options)
            .await
    }

    async fn close(&self) -> Result<(), TransportError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.cancel.cancel();
        // The channel loop sends EOF and closes this shell independently of other users.
        let _ = self
            .events_tx
            .try_send(TransportEvent::Status(SessionStatus::Disconnected));
        Ok(())
    }
}

impl Drop for SshTransport {
    fn drop(&mut self) {
        self.connection.shell_sessions.write().remove(&self.session_id);
        self.cancel.cancel();
    }
}

// ---------------------------------------------------------------------------
// Distro & ServerStats Parsers
// ---------------------------------------------------------------------------
