use super::*;

/// A single terminal login may need one fresh transport if password
/// rejection changed the server's keyboard-interactive policy.
#[derive(Default)]
pub(super) struct LoginAttempt {
    pub(super) interactive: bool,
    pub(super) retrying: bool,
    pub(super) request_retry: bool,
    pin: Arc<PinnedHostKey>,
}

/// Dropping the leader future during a handshake must also wake joined
/// callers. Otherwise every later open can join an abandoned dial.
struct PendingLogin<'a> {
    pool: &'a pool::SshTransportPool<Arc<SshClientConnection>>,
    dial_id: &'a str,
    settled: bool,
}

impl Drop for PendingLogin<'_> {
    fn drop(&mut self) {
        if !self.settled {
            self.pool.fail_transport_dial(self.dial_id, "SSH connection cancelled");
        }
    }
}

impl SshClientConnection {
    /// Dial and authenticate an SSH connection (handling ProxyJump chains, HTTP/SOCKS5 proxies,
    /// algorithms, host key pinning, and all auth methods).
    pub async fn connect(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
    ) -> Result<Self, TransportError> {
        Self::connect_with_login_prompt(config, host_key_store, events_tx, false).await
    }

    pub(super) async fn connect_with_login_prompt(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
        allow_target_login_retry: bool,
    ) -> Result<Self, TransportError> {
        Self::connect_with_effective_login(config, host_key_store, events_tx, allow_target_login_retry)
            .await.map(|(connection, _)| connection)
    }

    /// Returns an updated profile only when authentication changed the supplied
    /// login. ET needs it for the OpenSSH process that starts its remote shell.
    pub async fn connect_for_et(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
    ) -> Result<(Self, Option<SshConnectConfig>), TransportError> {
        Self::connect_with_effective_login(config, host_key_store, events_tx, false).await
    }

    pub(super) async fn connect_with_effective_login(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        events_tx: async_channel::Sender<TransportEvent>,
        allow_target_login_retry: bool,
    ) -> Result<(Self, Option<SshConnectConfig>), TransportError> {
        // Only the first socket is local. An inherited VPN on several hops
        // is fine when they all use that same tunnel.
        let route = config.jump_chain.first().and_then(|h| h.proxy.as_ref()).or(config.proxy.as_ref());
        for selected in config.jump_chain.iter().skip(1).chain(std::iter::once(config))
            .filter_map(|h| h.proxy.as_ref())
        {
            if selected.kind == ProxyKind::OpenVpn && Some(selected) != route {
                return Err(TransportError::Unsupported(
                    "Conflicting SSH routes. Select the same OpenVPN profile on the first jump host.".into()
                ));
            }
        }
        let initial_trust = host_key_store.records_for_reuse();
        let prepared =
            credential_reentry::prepare(config, &events_tx, allow_target_login_retry).await?;
        let config = prepared.as_ref();
        let total_hops = (config.jump_chain.len() + 1) as u32;
        let mut outer_hops = Vec::with_capacity(config.jump_chain.len());
        let mut previous = None;
        let mut entered_hops = Vec::new();
        for (index, hop) in config.jump_chain.iter().enumerate() {
            let number = index as u32 + 1;
            let proxy = hop.proxy.as_ref().filter(|p| match p.kind {
                ProxyKind::OpenVpn => true,
                ProxyKind::Command => p.command.as_deref().is_some_and(|s| !s.trim().is_empty()),
                ProxyKind::Http | ProxyKind::Socks5 => !p.host.is_empty() && p.port != 0,
            }).or(config.proxy.as_ref());
            let stream = Self::route_stream(
                hop,
                proxy,
                previous.zip(outer_hops.last()),
                number,
                total_hops,
                &events_tx,
            )
            .await?;
            let (connection, entered) = Self::connect_over_stream(
                hop,
                stream,
                host_key_store.clone(),
                &initial_trust,
                events_tx.clone(),
                &mut Vec::new(),
                number,
                total_hops,
                &mut LoginAttempt::default(),
            )
            .await?;
            if let Some(entered) = entered {
                entered_hops.push((index, entered));
            }
            outer_hops.push(connection);
            previous = Some(hop);
        }
        let mut attempt = LoginAttempt {
            interactive: allow_target_login_retry,
            ..Default::default()
        };
        let (mut connection, entered) = loop {
            let stream = Self::route_stream(
                config,
                config.proxy.as_ref(),
                previous.zip(outer_hops.last()),
                total_hops,
                total_hops,
                &events_tx,
            )
            .await?;
            match Self::connect_over_stream(
                config,
                stream,
                host_key_store.clone(),
                &initial_trust,
                events_tx.clone(),
                &mut outer_hops,
                total_hops,
                total_hops,
                &mut attempt,
            ).await {
                Err(TransportError::Auth(_)) if attempt.request_retry && !attempt.retrying => {
                    attempt.retrying = true;
                    attempt.request_retry = false;
                }
                result => break result?,
            }
        };
        let mut effective = entered.map(Cow::Owned).unwrap_or(prepared);
        for (index, hop) in entered_hops {
            effective.to_mut().jump_chain[index] = hop;
        }
        let endpoint = pool::build_connection_reuse_endpoint(
            &effective,
            &host_key_store.records_for_reuse(),
            effective.sftp_sudo,
        );
        connection.registry_endpoint = pool::normalize_endpoint(&endpoint);
        Ok((connection, match effective {
            Cow::Borrowed(_) => None,
            Cow::Owned(config) => Some(config),
        }))
    }

    /// Connects or reuses an authenticated SSH transport through the process-wide
    /// `pool::global_ssh_pool()` with dial coalescing, idle-park wake, and typed
    /// lease borrowing (`sshConnectionPool.cjs`).
    pub async fn connect_or_reuse_pooled(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        known_hosts: &[KnownHostRecord],
        events_tx: async_channel::Sender<TransportEvent>,
        allow_target_login_retry: bool,
        reuse_kind: pool::ReuseKind,
        lease_kind: pool::LeaseKind,
        holder_id: impl Into<String>,
        cancel: Option<CancellationToken>,
    ) -> Result<(Arc<Self>, String, String), TransportError> {
        Self::connect_or_reuse_on_pool(
            pool::global_ssh_pool(),
            config,
            host_key_store,
            known_hosts,
            events_tx,
            allow_target_login_retry,
            reuse_kind,
            lease_kind,
            holder_id,
            cancel,
        )
        .await
    }

    /// Connect or reuse a pooled SSH transport with cold-start dial coalescing,
    /// returning an RAII [`SshChannelLease`] that releases the borrow on drop (`SSH-03`).
    #[allow(clippy::too_many_arguments)]
    pub async fn connect_or_reuse_leased(
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        known_hosts: &[KnownHostRecord],
        events_tx: async_channel::Sender<TransportEvent>,
        allow_target_login_retry: bool,
        lease_kind: pool::LeaseKind,
        holder_id: impl Into<String>,
        cancel: Option<CancellationToken>,
    ) -> Result<(Arc<Self>, SshChannelLease), TransportError> {
        let (conn, lease_id, _transport_id) = Self::connect_or_reuse_pooled(
            config,
            host_key_store,
            known_hosts,
            events_tx,
            allow_target_login_retry,
            pool::ReuseKind::Channel,
            lease_kind,
            holder_id,
            cancel,
        )
        .await?;
        let lease = SshChannelLease {
            id: lease_id,
            pool: pool::global_ssh_pool().clone(),
            runtime: tokio::runtime::Handle::current(),
        };
        Ok((conn, lease))
    }

    /// Connects or reuses an authenticated SSH transport through `target_pool`.
    pub async fn connect_or_reuse_on_pool(
        target_pool: &pool::SshTransportPool<Arc<Self>>,
        config: &SshConnectConfig,
        host_key_store: Arc<dyn HostKeyStore>,
        known_hosts: &[KnownHostRecord],
        events_tx: async_channel::Sender<TransportEvent>,
        allow_target_login_retry: bool,
        reuse_kind: pool::ReuseKind,
        lease_kind: pool::LeaseKind,
        holder_id: impl Into<String>,
        cancel: Option<CancellationToken>,
    ) -> Result<(Arc<Self>, String, String), TransportError> {
        let holder_id = holder_id.into();
        let endpoint_input = pool::build_connection_reuse_endpoint(config, known_hosts, config.sftp_sudo);
        let active_shell = lease_kind == pool::LeaseKind::Shell;

        loop {
            match target_pool
                .begin_transport_dial(&endpoint_input, reuse_kind)
                .map_err(TransportError::Connect)?
            {
                pool::DialCoordination::Reuse { transport, .. } => {
                    if let Ok((handle, lease_id)) = target_pool.borrow_transport(
                        &transport.id,
                        lease_kind,
                        Some(holder_id.clone()),
                        active_shell,
                        None,
                    ) {
                        return Ok((handle.connection, lease_id, handle.id));
                    }
                    continue;
                }
                join @ pool::DialCoordination::Join { .. } => {
                    let transport =
                        pool::SshTransportPool::wait_for_transport_dial(join, cancel.clone())
                            .await
                            .map_err(|msg| {
                                if msg.contains("cancelled") {
                                    TransportError::Cancelled
                                } else {
                                    TransportError::Connect(msg)
                                }
                            })?;
                    if let Ok((handle, lease_id)) = target_pool.borrow_transport(
                        &transport.id,
                        lease_kind,
                        Some(holder_id.clone()),
                        active_shell,
                        None,
                    ) {
                        return Ok((handle.connection, lease_id, handle.id));
                    }
                    continue;
                }
                pool::DialCoordination::Leader {
                    dial_id, endpoint, ..
                } => {
                    let mut pending = PendingLogin {
                        pool: target_pool,
                        dial_id: &dial_id,
                        settled: false,
                    };
                    let login = Self::connect_with_login_prompt(
                        config,
                        host_key_store.clone(),
                        events_tx.clone(),
                        allow_target_login_retry,
                    );
                    let result = match &cancel {
                        Some(token) => token.run_until_cancelled(login).await
                            .ok_or(TransportError::Cancelled)?,
                        None => login.await,
                    };
                    pending.settled = true;
                    match result {
                        Ok(conn) => {
                            let conn = Arc::new(conn);
                            let handle = target_pool.create_transport(
                                Arc::clone(&conn),
                                Vec::new(),
                                Some(endpoint),
                                None,
                            );
                            *conn.pool_registration.write() = Some(target_pool.registration(handle.id.clone()));
                            let (borrowed, lease_id) = target_pool
                                .borrow_transport(
                                    &handle.id,
                                    lease_kind,
                                    Some(holder_id),
                                    active_shell,
                                    None,
                                )
                                .map_err(|message| {
                                    target_pool.fail_transport_dial(&dial_id, &message);
                                    TransportError::Connect(message)
                                })?;
                            target_pool.complete_transport_dial(&dial_id, borrowed.clone());
                            return Ok((borrowed.connection, lease_id, borrowed.id));
                        }
                        Err(err) => {
                            target_pool.fail_transport_dial(&dial_id, &err.to_string());
                            return Err(err);
                        }
                    }
                }
            }
        }
    }

    pub(super) async fn route_stream(
        destination: &SshConnectConfig,
        first_hop_proxy: Option<&ProxyConfig>,
        gateway: Option<(&SshConnectConfig, &Self)>,
        hop: u32,
        total: u32,
        events: &async_channel::Sender<TransportEvent>,
    ) -> Result<RoutedStream, TransportError> {
        let label = route_label(destination, hop, total);
        let address = format_chain_hop_address(&destination.hostname, destination.port);
        let notify = |stage, detail| {
            emit_connection_progress(events, hop, total, &label, &address, stage, detail)
        };
        if let Some((gateway, connection)) = gateway {
            let gateway_label = route_label(gateway, hop - 1, total);
            let gateway_address = format_chain_hop_address(&gateway.hostname, gateway.port);
            let forwarding = |stage, detail| {
                emit_connection_progress(
                    events,
                    hop - 1,
                    total,
                    &gateway_label,
                    &gateway_address,
                    stage,
                    detail,
                )
            };
            forwarding(ConnectionStage::Forwarding, None);
            let timeout = Duration::from_secs(destination.connect_timeout_secs.max(1));
            // Let the channel guard own both deadlines. Timing out its future
            // externally leaves the pending open and its gateway alive.
            let mut options = bounded_channel::BoundedChannelOpenOptions::forward_out();
            let hop_deadline = timeout <= options.timeout;
            options.timeout = timeout.min(options.timeout);
            let channel = match connection.open_direct_tcpip_bounded(
                &destination.hostname, destination.port, "127.0.0.1", 0, options,
            ).await {
                Ok(channel) => channel,
                Err(TransportError::Timeout(_)) if hop_deadline => {
                    let message = format!("Connection timeout from {gateway_label} to {address}");
                    forwarding(ConnectionStage::Error, Some(message.clone()));
                    return Err(TransportError::Timeout(message));
                }
                Err(err) => {
                    forwarding(
                        ConnectionStage::Error,
                        Some(format!(
                            "Forwarding from {gateway_label} to {address}: {err}"
                        )),
                    );
                    return Err(err);
                }
            };
            notify(ConnectionStage::Connecting, None);
            notify(ConnectionStage::TcpConnected, None);
            Ok(RoutedStream::connected(Box::new(channel.into_stream())))
        } else {
            notify(ConnectionStage::Connecting, None);
            dial_base_stream(destination, first_hop_proxy, events, hop, total)
                .await
                .inspect_err(|err| notify(ConnectionStage::Error, Some(err.ssh_connection_message())))
        }
    }

    pub(super) async fn connect_over_stream(
        config: &SshConnectConfig,
        stream: RoutedStream,
        host_key_store: Arc<dyn HostKeyStore>,
        initial_trust: &[KnownHostRecord],
        events_tx: async_channel::Sender<TransportEvent>,
        outer_hops: &mut Vec<SshClientConnection>,
        hop_num: u32,
        total_hops: u32,
        attempt: &mut LoginAttempt,
    ) -> Result<(Self, Option<SshConnectConfig>), TransportError> {
        let mut russh_cfg = Config {
            preferred: checked_preferred(config)?,
            keepalive_interval: if config.keepalive_interval_secs > 0 {
                Some(Duration::from_secs(config.keepalive_interval_secs as u64))
            } else {
                None
            },
            keepalive_max: config.keepalive_count_max.max(1) as usize,
            nodelay: true,
            // Tuned high-water window for WAN BDP (#15 #2)
            window_size: 4 * 1024 * 1024,
            maximum_packet_size: 32_768,
            ..Default::default()
        };
        russh_cfg.client_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-Netcatty_GPUI"));

        let (disconnect_tx, disconnect_rx) = watch::channel(false);
        let forwarded_handler = Arc::new(RwLock::new(HashMap::new()));
        let x11_session = Arc::new(RwLock::new(None));

        let peer_public_key=Arc::new(RwLock::new(String::new()));
        let server_id=Arc::new(RwLock::new(String::new()));
        let auth_banner=Arc::new(RwLock::new(String::new()));
        let (peer_disconnect_tx, peer_disconnect) = watch::channel(None);
        let mut auth_disconnect = peer_disconnect.clone();
        let handler = NetcattySshHandler {
            diagnostics: diagnostics::Handshake::current(hop_num),
            peer_disconnect: peer_disconnect_tx,
            auth_banner:auth_banner.clone(),
            peer_public_key:peer_public_key.clone(),
            server_id:server_id.clone(),
            hostname: config.hostname.clone(),
            port: config.port,
            username: config.username.clone(),
            agent_forwarding: config.agent_forwarding,
            identity_agent: config.identity_agent.clone(),
            // Never forward the login password to a different peer on
            // automatic redial, even if initial verification was disabled.
            policy: if attempt.retrying { HostKeyPolicy::Strict } else { config.host_key_policy },
            host_key_store: host_key_store.clone(),
            pinned_key: Arc::clone(&attempt.pin),
            events_tx: events_tx.clone(),
            disconnect_tx: disconnect_tx.clone(),
            forwarded_handler: Arc::clone(&forwarded_handler),
            x11_session: Arc::clone(&x11_session),
        };

        let hop_addr = format_chain_hop_address(&config.hostname, config.port);
        let hop_label = route_label(config, hop_num, total_hops);
        let RoutedStream { stream, command_ready } = stream;
        let auth_budget = Duration::from_secs(config.auth_timeout_secs.max(1));
        let (stream, handshake_ready) = auth_io::AuthIo::new(stream);
        let challenge_io = stream.clone();
        // sshBridge uses the same ready deadline for handshake and login.
        // The failure dialog sees only the error text, not the progress label.
        let ready_timeout = |target_message: String| {
            let msg = if hop_num < total_hops {
                format!("Connection timeout to {hop_label}")
            } else {
                target_message
            };
            emit_connection_progress(
                &events_tx,
                hop_num,
                total_hops,
                &hop_label,
                &hop_addr,
                ConnectionStage::Error,
                Some(msg.clone()),
            );
            TransportError::Timeout(msg)
        };
        let handshake = client::connect_stream(Arc::new(russh_cfg), stream, handler);
        tokio::pin!(handshake);
        // Poll both: some commands wait for the client's SSH identification.
        // Never restart a completed handshake or lose an early process error.
        let mut deadline = tokio::time::Instant::now() + auth_budget;
        let result = if let Some(mut ready) = command_ready {
            let dial_budget = Duration::from_secs(config.connect_timeout_secs.max(1));
            tokio::select! {
                biased;
                connected = &mut ready => {
                    if let Ok(at) = connected {
                        deadline = at + auth_budget;
                    }
                    tokio::time::timeout_at(deadline, handshake).await
                }
                _ = tokio::time::sleep(dial_budget) => {
                    return Err(ready_timeout(format!("ProxyCommand connection timeout to {hop_addr}")));
                }
                result = &mut handshake => {
                    // The same poll could deliver the first bytes and finish.
                    if let Ok(at) = ready.try_recv() {
                        deadline = at + auth_budget;
                    }
                    Ok(result)
                }
            }
        } else {
            tokio::time::timeout_at(deadline, handshake).await
        };
        let mut handle = result
        .map_err(|_| {
            ready_timeout(format!(
                "SSH handshake timed out to {}:{}",
                config.hostname, config.port
            ))
        })?
        .map_err(|e| {
            let err = diagnose_ssh_error(&e, config.legacy_algorithms);
            emit_connection_progress(
                &events_tx,
                hop_num,
                total_hops,
                &hop_label,
                &hop_addr,
                ConnectionStage::Error,
                Some(err.to_string()),
            );
            err
        })?;

        let _ = handshake_ready.send(());
        emit_connection_progress(
            &events_tx,
            hop_num,
            total_hops,
            &hop_label,
            &hop_addr,
            ConnectionStage::Authenticating,
            None,
        );

        // Both the SSH handler and the keyboard-interactive EOF watcher can
        // observe the close first. Report one failure on the affected hop.
        let disconnected = |reason: Option<PeerDisconnect>| {
            let mut message = if hop_num < total_hops {
                format!("Connection to {hop_label} closed before authentication completed")
            } else {
                String::from("SSH server disconnected during authentication")
            };
            if let Some(reason) = reason.filter(|reason| !reason.detail.trim().is_empty()) {
                message.push_str(": ");
                message.push_str(reason.detail.trim());
            }
            emit_connection_progress(
                &events_tx,
                hop_num,
                total_hops,
                &hop_label,
                &hop_addr,
                ConnectionStage::Error,
                Some(message.clone()),
            );
            TransportError::Connect(message)
        };
        let authenticated_config = tokio::select! {
            biased;
            closed = auth_disconnect.wait_for(Option::is_some) => {
                return Err(disconnected(closed.ok().and_then(|guard| guard.clone())));
            }
            result = tokio::time::timeout_at(deadline, authenticate_session(
                &mut handle, config, &events_tx, hop_num, total_hops, &hop_label,
                &hop_addr, attempt, &auth_banner, &challenge_io,
            )) => result.map_err(|_| {
                ready_timeout(format!("SSH authentication timed out after {} seconds", config.auth_timeout_secs))
            })?.map_err(|err| {
                if matches!(err, TransportError::Connect(_)) {
                    return disconnected(peer_disconnect.borrow().clone());
                }
                if hop_num < total_hops {
                    if let TransportError::Auth(reason) = &err {
                        emit_connection_progress(&events_tx, hop_num, total_hops, &hop_label, &hop_addr, ConnectionStage::Error, Some(reason.clone()));
                        return TransportError::Auth(format!("Jump host authentication failed for \"{hop_label}\": {reason}"));
                    }
                }
                err
            })?,
        };

        emit_connection_progress(
            &events_tx,
            hop_num,
            total_hops,
            &hop_label,
            &hop_addr,
            if hop_num < total_hops { ConnectionStage::Connected } else { ConnectionStage::Authenticated },
            None,
        );

        let authenticated_username = authenticated_config.username.clone();
        let authenticated_endpoint = Self::reuse_endpoint(&authenticated_config, &host_key_store.records_for_reuse());
        // Copies must match both the trust sent at dial time and the authenticated
        // endpoint. Removing a key saved by this handshake must not re-enable sharing.
        let shell_trust_unchanged =
            authenticated_endpoint == Self::reuse_endpoint(&authenticated_config, initial_trust);
        let endpoint_fingerprint = format!(
            "{}@{}:{}",
            authenticated_username,
            config.hostname.to_ascii_lowercase(),
            config.port
        );

        // If any outer jump hop disconnects, propagate disconnect to target too (#15 #6).
        for hop in outer_hops.iter() {
            let mut hop_rx = hop.subscribe_disconnect();
            let target_disc_tx = disconnect_tx.clone();
            tokio::spawn(async move {
                while hop_rx.changed().await.is_ok() {
                    if *hop_rx.borrow() {
                        let _ = target_disc_tx.send(true);
                        break;
                    }
                }
            });
        }

        let connection = Self {
            shell_sessions: Default::default(),
            opening_shell: Default::default(),
            peer_public_key,
            handle: Arc::new(handle),
            server_id,
            endpoint_fingerprint,
            authenticated_endpoint,
            single_channel_ssh: config.single_channel_ssh,
            shell_trust_unchanged,
            registry_endpoint: None,
            peer_endpoint: (config.hostname.clone(), config.port, authenticated_username),
            peer_disconnect,
            disconnect_rx,
            disconnect_tx,
            invalidated: Arc::new(AtomicBool::new(false)),
            abandoned_exec_opens: Arc::new(AtomicUsize::new(0)),
            pool_registration: RwLock::new(None),
            forwarded_handler,
            x11_session,
            _outer_hops: std::mem::take(outer_hops),
        };
        let entered = match authenticated_config {
            Cow::Borrowed(_) => None,
            Cow::Owned(config) => Some(config),
        };
        Ok((connection, entered))
    }

    /// Obtain the foreground shell's actual directory over this exact SSH connection.
    /// The probe uses its own short-lived channel and leaves the terminal's input untouched.
    pub async fn terminal_cwd(&self) -> Option<String> {
        if self.shell_sessions.read().len() > 1 {
            return None;
        }
        self.probe_terminal_cwd(None).await
    }

    // Only the sole registered shell may use discovery without a known PID.
    // A missing session may be a closed split whose peer is still connected.
    fn shell_probe_target(&self, session: &str) -> Option<Option<u32>> {
        let shells = self.shell_sessions.read();
        let pid = *shells.get(session)?;
        (pid.is_some() || shells.len() == 1).then_some(pid)
    }

    pub async fn terminal_cwd_for_session(&self, session: &str) -> Option<String> {
        let pid = self.shell_probe_target(session)?;
        let cwd = self.probe_terminal_cwd(pid).await?;
        (self.shell_probe_target(session) == Some(pid)).then_some(cwd)
    }

    pub(super) async fn terminal_login_pids(&self) -> Vec<u32> {
        let script = format!(
            "exec sh -c '{}'",
            include_str!("terminal_login_pids.sh").replace('\'', "'\\''")
        );
        tokio::time::timeout(Duration::from_secs(2), self.exec_one_shot(&script))
            .await
            .ok()
            .and_then(Result::ok)
            .map(|out| {
                out.stdout
                    .lines()
                    .filter_map(|pid| pid.parse().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) async fn probe_terminal_cwd(&self, pid: Option<u32>) -> Option<String> {
        if !self.allows_directory_probe() {
            return None;
        }
        let mut channel = tokio::time::timeout(Duration::from_secs(5), self.open_session_channel())
            .await
            .ok()?
            .ok()?;
        let command = format!(
            "NETCATTY_LOGIN_PID={} exec sh -c '{}'",
            pid.map(|n| n.to_string()).unwrap_or_default(),
            include_str!("terminal_cwd.sh").replace('\'', "'\\''")
        );
        let read = tokio::time::timeout(Duration::from_secs(2), async {
            channel.exec(true, command.as_bytes()).await.ok()?;
            let mut bytes = Vec::new();
            while let Some(message) = channel.wait().await {
                match message {
                    ChannelMsg::Data { data } => {
                        if bytes.len() + data.len() > 32768 {
                            return None;
                        }
                        bytes.extend_from_slice(&data);
                    }
                    ChannelMsg::ExitStatus { exit_status } if exit_status != 0 => return None,
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
            let raw = std::str::from_utf8(&bytes).ok()?.strip_suffix('\n')?;
            let path = match raw.strip_prefix("NETCATTY_LSOF_CWD=") {
                Some(escaped) => decode_lsof_path(escaped)?,
                None => raw.to_owned(),
            };
            (path.starts_with('/') && path.len() <= 8192 && !path.chars().any(char::is_control))
                .then_some(path)
        })
        .await
        .ok()
        .flatten();
        let _ = channel.close().await;
        read
    }

    pub fn is_single_channel(&self) -> bool {
        self.single_channel_ssh
            || single_channel_software(&self.server_id.read())
            || self
                .authenticated_endpoint
                .as_ref()
                .is_some_and(|endpoint| endpoint.single_channel_ssh)
    }

    pub async fn probe_zmodem_receive_conflicts(
        &self,
        session_id: &str,
        names: &[String],
        cancel: CancellationToken,
    ) -> Option<ZmodemConflictProbe> {
        if cancel.is_cancelled()
            || !self.allows_directory_probe()
            || self.is_single_channel()
            || names.is_empty()
        {
            return None;
        }
        let pid = self.shell_probe_target(session_id)?;
        let command = zmodem_conflicts::build_probe_conflicts_command(pid, names).ok()?;
        let out = self
            .exec_one_shot_with_options(
                &command,
                ExecOneShotOptions {
                    stdin: None,
                    opening_timeout_ms: Some(5_000),
                    run_timeout_ms: Some(5_000),
                    max_output_bytes: Some(1024 * 1024),
                    cancel: Some(cancel),
                    invalidate_on_open_timeout: false,
                    invalidate_transport_on_abort: false,
                    guard_single_channel_ssh: true,
                },
            )
            .await
            .ok()?;
        if out.exit_code != 0 || self.shell_probe_target(session_id) != Some(pid) {
            return None;
        }
        zmodem_conflicts::parse_conflict_probe_output(&out.stdout)
    }

    pub async fn remove_remote_files(
        &self,
        paths: &[String],
        cancel: CancellationToken,
    ) -> Result<(), TransportError> {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if paths.is_empty() {
            return Ok(());
        }
        if self.is_single_channel() {
            return Err(TransportError::Unsupported(
                "This SSH server allows only one channel.".into(),
            ));
        }
        let (command, stdin) = zmodem_conflicts::build_remove_files_command(paths)?;
        let out = self
            .exec_one_shot_with_options(
                &command,
                ExecOneShotOptions {
                    stdin: Some(stdin),
                    opening_timeout_ms: Some(5_000),
                    run_timeout_ms: Some(5_000),
                    max_output_bytes: Some(64 * 1024),
                    cancel: Some(cancel.clone()),
                    invalidate_on_open_timeout: false,
                    invalidate_transport_on_abort: false,
                    guard_single_channel_ssh: true,
                },
            )
            .await?;
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if out.exit_code != 0 {
            return Err(TransportError::Io(format!(
                "remove_remote_files exited with {}: {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(())
    }

    pub async fn restore_remote_modes(
        &self,
        entries: &[ZmodemModeRestore],
        cancel: CancellationToken,
    ) -> Result<(), TransportError> {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let Some((command, stdin)) = zmodem_conflicts::build_restore_modes_command(entries)? else {
            return Ok(());
        };
        if self.is_single_channel() {
            return Err(TransportError::Unsupported(
                "This SSH server allows only one channel.".into(),
            ));
        }
        let out = self
            .exec_one_shot_with_options(
                &command,
                ExecOneShotOptions {
                    stdin: Some(stdin),
                    opening_timeout_ms: Some(5_000),
                    run_timeout_ms: Some(5_000),
                    max_output_bytes: Some(64 * 1024),
                    cancel: Some(cancel.clone()),
                    invalidate_on_open_timeout: false,
                    invalidate_transport_on_abort: false,
                    guard_single_channel_ssh: true,
                },
            )
            .await?;
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if out.exit_code != 0 {
            return Err(TransportError::Io(format!(
                "restore_remote_modes exited with {}: {}",
                out.exit_code,
                out.stderr.trim()
            )));
        }
        Ok(())
    }

}
