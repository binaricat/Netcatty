use super::*;

impl SshClientConnection {
    pub(super) fn supports_additional_channels(&self) -> bool {
        let banner = self.server_id.read();
        !banner.trim().is_empty() && !single_channel_software(&banner)
    }
    pub fn allows_line_replacement(&self) -> bool { self.supports_additional_channels() }

    pub(crate) fn server_requires_single_channel(&self) -> bool {
        single_channel_software(&self.server_id.read())
    }

    pub fn authenticated_endpoint(&self) -> Option<&pool::NormalizedEndpoint> {
        self.authenticated_endpoint.as_ref()
    }

    pub fn endpoint_key(&self) -> Option<String> {
        self.authenticated_endpoint
            .as_ref()
            .map(pool::build_endpoint_key)
    }

    pub(crate) fn jump_peer_public_key(&self)->Option<String>{self._outer_hops.first().map(Self::peer_public_key)}
    pub fn peer_public_key(&self)->String {self.peer_public_key.read().clone()}

    pub fn endpoint_fingerprint(&self) -> &str {
        &self.endpoint_fingerprint
    }

    pub fn server_id(&self) -> String {
        self.server_id.read().clone()
    }

    pub fn allows_directory_probe(&self) -> bool {
        directory_probe_supported(&self.server_id.read())
    }

    pub fn handle(&self) -> Arc<Handle<NetcattySshHandler>> {
        Arc::clone(&self.handle)
    }

    /// Round-trip time in milliseconds of an SSH transport ping (`keepalive@openssh.com`
    /// global request with `want_reply`) on this connection. A `REQUEST_FAILURE` reply
    /// counts as a completed ping, like Electron's probe; a timeout, a send error or a
    /// closed connection give `None`.
    pub async fn transport_ping_ms(&self, timeout: Duration) -> Option<f64> {
        let started = std::time::Instant::now();
        let request = self
            .handle
            .send_global_request("keepalive@openssh.com", &[], true);
        match tokio::time::timeout(timeout, request).await {
            Ok(Ok(_)) | Ok(Err(russh::Error::RequestDenied)) => {
                Some(started.elapsed().as_secs_f64() * 1000.0)
            }
            _ => None,
        }
    }

    pub fn peer_endpoint(&self) -> (&str, u16, &str) {
        (&self.peer_endpoint.0, self.peer_endpoint.1, &self.peer_endpoint.2)
    }

    pub(super) fn reuse_endpoint(cfg: &SshConnectConfig, known: &[KnownHostRecord]) -> Option<pool::NormalizedEndpoint> {
        let mut input = pool::build_connection_reuse_endpoint(cfg, known, cfg.sftp_sudo);
        // Each hop has its own snapshot of the credentials it actually accepted.
        input.jump_hosts.clear();
        pool::normalize_endpoint(&input)
    }

    /// Compare with the authenticated connection, including the route used to reach it.
    pub fn can_reuse_for(&self, requested: &SshConnectConfig, known: &[KnownHostRecord], kind: pool::ReuseKind) -> bool {
        if self.is_disconnected() || !self.supports_additional_channels()
            || self._outer_hops.len() != requested.jump_chain.len() {return false;}
        if kind == pool::ReuseKind::Shell && (!self.shell_trust_unchanged
            || self._outer_hops.iter().any(|hop| !hop.shell_trust_unchanged)) {
            return false;
        }
        let Some(existing) = &self.authenticated_endpoint else {return false};
        let Some(wanted) = Self::reuse_endpoint(requested, known) else {return false};
        pool::endpoint_allows_reuse(&wanted, existing, kind) &&
            self._outer_hops.iter().zip(&requested.jump_chain).all(|(connection, hop)| {
                connection.authenticated_endpoint.as_ref().zip(Self::reuse_endpoint(hop, known))
                    .is_some_and(|(have,need)| pool::same_endpoint(&need, have))
            })
    }

    /// Subscribe to transport-level disconnect notifications (used by both SSH and SFTP).
    pub fn subscribe_disconnect(&self) -> watch::Receiver<bool> {
        self.disconnect_rx.clone()
    }

    pub fn is_disconnected(&self) -> bool {
        self.invalidated.load(Ordering::Acquire)
            || *self.disconnect_rx.borrow()
            || self.handle.is_closed()
    }

    pub fn is_invalidated(&self) -> bool {
        self.invalidated.load(Ordering::Acquire) || self.is_disconnected()
    }

    pub fn remote_ssh_version_banner(&self) -> String {
        self.server_id.read().clone()
    }

    pub fn set_pool_transport_id(&self, transport_id: Option<String>) {
        *self.pool_registration.write() = transport_id.map(|id| pool::global_ssh_pool().registration(id));
    }

    /// Borrow a validated registered connection before its idle deadline can pass.
    /// Ordinary terminal opens intentionally dial fresh and never call this method.
    pub fn find_shared_channel(
        config: &SshConnectConfig,
        known: &[KnownHostRecord],
        kind: pool::LeaseKind,
    ) -> Option<(Arc<Self>, SshChannelLease)> {
        if config.single_channel_ssh {
            return None;
        }
        let target_pool = pool::global_ssh_pool();
        let wanted = pool::build_connection_reuse_endpoint(config, known, config.sftp_sudo);
        let found = target_pool.find_transport_by_endpoint(&wanted, pool::ReuseKind::Channel)?;
        if !found.connection.can_reuse_for(config, known, pool::ReuseKind::Channel) {
            return None;
        }
        let lease = found.connection.channel_lease(kind, false).ok()??;
        Some((found.connection, lease))
    }

    pub(crate) fn can_register_shared_channel(&self) -> bool {
        self.registry_endpoint.as_ref().is_some_and(|endpoint| !endpoint.single_channel_ssh)
            && self.supports_additional_channels()
    }

    /// Pin an already registered connection, or register a fresh authenticated
    /// connection after its first channel succeeds. Keep headless auth probes private.
    pub fn channel_lease(
        self: &Arc<Self>,
        kind: pool::LeaseKind,
        register: bool,
    ) -> Result<Option<SshChannelLease>, TransportError> {
        let mut registered = self.pool_registration.write();
        if registered.is_none() && !register {
            return Ok(None);
        }
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| TransportError::Connect("SSH channel lease requires the app runtime".into()))?;
        if registered.is_none() {
            let target_pool = pool::global_ssh_pool();
            let transport = target_pool.create_transport(
                self.clone(), Vec::new(), self.registry_endpoint.clone(), None,
            );
            *registered = Some(target_pool.registration(transport.id));
        }
        let Some(owner) = registered.as_ref() else { return Ok(None) };
        let target_pool = owner.pool().ok_or_else(|| TransportError::Connect("SSH connection pool closed".into()))?;
        let (_, lease) = target_pool.borrow_transport(
            &owner.id, kind, None, false, None,
        ).map_err(TransportError::Connect)?;
        Ok(Some(SshChannelLease { id: lease, pool: target_pool, runtime }))
    }

    pub fn pool_transport_id(&self) -> Option<String> {
        self.pool_registration.read().as_ref().map(|owner| owner.id.clone())
    }

    pub(super) fn collect_handles_for_shutdown(&self, out: &mut Vec<Arc<Handle<NetcattySshHandler>>>) {
        out.push(Arc::clone(&self.handle));
        for hop in &self._outer_hops {
            hop.collect_handles_for_shutdown(out);
        }
    }

    /// Marks this connection dead and closes the `russh` handle + outer jump hops
    /// without re-entering the global pool lock.
    pub(crate) fn invalidate_for_pool(&self, reason: &str) {
        let was_invalidated = self.invalidated.swap(true, Ordering::AcqRel);
        let _ = self.disconnect_tx.send(true);
        if was_invalidated {
            return;
        }
        let mut handles = Vec::new();
        self.collect_handles_for_shutdown(&mut handles);
        let reason_str = reason.to_string();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                for h in handles {
                    let _ = h
                        .disconnect(russh::Disconnect::ByApplication, &reason_str, "en")
                        .await;
                }
            });
        }
    }

    /// Invalidates this SSH transport, closes its handle + jump chain, and evicts
    /// it from the global SSH connection pool so subsequent callers never reuse it.
    pub fn invalidate(&self, reason: &str) -> bool {
        self.invalidate_for_pool(reason);
        let owner = self.pool_registration.write().take();
        if let Some((registry, id)) = owner.and_then(pool::ConnectionRegistration::resolve) {
            registry.discard_transport(&id, reason);
        } else {
            pool::global_ssh_pool().evict_where(reason, true, |c| Arc::ptr_eq(&c.handle, &self.handle));
        }
        true
    }

    pub fn set_forwarded_tcpip_handler(&self, bind:&str, port:u32, handler:Option<ForwardedTcpipHandler>) {
        let key=(bind.to_owned(),port);
        if let Some(handler)=handler { self.forwarded_handler.write().insert(key,handler); }
        else { self.forwarded_handler.write().remove(&key); }
    }

    pub fn attach_x11_forwarding(&self, session: Option<x11_forwarding::X11ForwardingSession>) {
        *self.x11_session.write() = session;
    }

    pub async fn open_session_channel(&self) -> Result<Channel<Msg>, TransportError> {
        self.open_session_channel_bounded(bounded_channel::BoundedChannelOpenOptions::session())
            .await
    }

    pub async fn open_session_channel_bounded(
        &self,
        options: bounded_channel::BoundedChannelOpenOptions,
    ) -> Result<Channel<Msg>, TransportError> {
        let handle = Arc::clone(&self.handle);
        bounded_channel::open_bounded_ssh_channel(
            self,
            Some(self.subscribe_disconnect()),
            options,
            async move {
                handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("failed to open SSH session channel: {e}"))
            },
            |ch| async move {
                let _ = ch.eof().await;
                let _ = ch.close().await;
            },
        )
        .await
        .map_err(TransportError::from)
    }

    pub async fn open_direct_tcpip(
        &self,
        host: &str,
        port: u16,
        originator_addr: &str,
        originator_port: u16,
    ) -> Result<Channel<Msg>, TransportError> {
        self.open_direct_tcpip_bounded(
            host,
            port,
            originator_addr,
            originator_port,
            bounded_channel::BoundedChannelOpenOptions::forward_out(),
        )
        .await
    }

    pub async fn open_direct_tcpip_bounded(
        &self,
        host: &str,
        port: u16,
        originator_addr: &str,
        originator_port: u16,
        options: bounded_channel::BoundedChannelOpenOptions,
    ) -> Result<Channel<Msg>, TransportError> {
        let handle = Arc::clone(&self.handle);
        let host = host.to_string();
        let originator_addr = originator_addr.to_string();
        bounded_channel::open_bounded_ssh_channel(
            self,
            Some(self.subscribe_disconnect()),
            options,
            async move {
                handle
                    .channel_open_direct_tcpip(
                        host,
                        u32::from(port),
                        originator_addr,
                        u32::from(originator_port),
                    )
                    .await
                    .map_err(|e| format!("direct-tcpip open failed: {e}"))
            },
            |ch| async move {
                let _ = ch.eof().await;
                let _ = ch.close().await;
            },
        )
        .await
        .map_err(TransportError::from)
    }

    pub async fn open_forward_in_bounded(
        &self,
        bind_address: &str,
        bind_port: u32,
        options: bounded_channel::BoundedChannelOpenOptions,
    ) -> Result<u32, TransportError> {
        let handle = Arc::clone(&self.handle);
        let bind_address = bind_address.to_string();
        bounded_channel::open_bounded_ssh_channel(
            self,
            Some(self.subscribe_disconnect()),
            options,
            async move {
                handle
                    .tcpip_forward(bind_address, bind_port)
                    .await
                    .map_err(|e| format!("tcpip-forward request failed: {e}"))
            },
            |_| async {},
        )
        .await
        .map_err(TransportError::from)
    }

    pub async fn open_sftp_channel(&self) -> Result<Channel<Msg>, TransportError> {
        self.open_sftp_channel_bounded(bounded_channel::BoundedChannelOpenOptions::sftp())
            .await
    }

    pub async fn open_sftp_channel_bounded(
        &self,
        options: bounded_channel::BoundedChannelOpenOptions,
    ) -> Result<Channel<Msg>, TransportError> {
        let handle = Arc::clone(&self.handle);
        bounded_channel::open_bounded_ssh_channel(
            self,
            Some(self.subscribe_disconnect()),
            options,
            async move {
                let mut ch = handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("failed to open SSH session channel: {e}"))?;
                ch.request_subsystem(true, "sftp")
                    .await
                    .map_err(|e| format!("SFTP subsystem request failed: {e}"))?;
                while let Some(reply) = ch.wait().await {
                    match reply {
                        ChannelMsg::Success => return Ok(ch),
                        ChannelMsg::Failure => {
                            let _ = ch.close().await;
                            return Err("SSH server refused the SFTP subsystem request".into());
                        }
                        ChannelMsg::Eof | ChannelMsg::Close => break,
                        _ => {}
                    }
                }
                let _ = ch.close().await;
                Err("SSH channel closed before accepting the SFTP subsystem".into())
            },
            |ch| async move {
                let _ = ch.eof().await;
                let _ = ch.close().await;
            },
        )
        .await
        .map_err(TransportError::from)
    }

    /// Opens an SFTP channel on this live connection, acquiring an `sftp` lease in
    /// the global SSH connection pool when registered (`11b1-122`).
    pub async fn open_sftp_on_session_or_pool(
        self: &Arc<Self>,
        holder_id: impl Into<String>,
        options: bounded_channel::BoundedChannelOpenOptions,
    ) -> Result<(Channel<Msg>, Option<String>), TransportError> {
        let owner = self.pool_registration.read().clone();
        if let Some((registry, id)) = owner.and_then(pool::ConnectionRegistration::resolve) {
            let (ch, lease_id) = session_sftp_dial::dial_session_sftp_on_pool(
                &registry,
                &id,
                holder_id,
                |conn| async move { conn.open_sftp_channel_bounded(options).await },
            )
            .await?;
            Ok((ch, Some(lease_id)))
        } else {
            let ch = self.open_sftp_channel_bounded(options).await?;
            Ok((ch, None))
        }
    }

    /// Run a bounded auxiliary `exec` command with separate open/run timeouts,
    /// combined output byte cap, cancellation, SIGKILL on abort/timeout, and
    /// relay-safe exit+EOF settlement (`boundedSshExec.cjs`).
    pub async fn exec_bounded(
        &self,
        command: &str,
        options: bounded_exec::BoundedExecOptions,
    ) -> Result<bounded_exec::BoundedExecOutput, TransportError> {
        self.exec_bounded_detailed(command, options).await.map_err(TransportError::from)
    }

    pub(crate) async fn exec_bounded_detailed(
        &self,
        command: &str,
        options: bounded_exec::BoundedExecOptions,
    ) -> Result<bounded_exec::BoundedExecOutput, bounded_exec::BoundedExecError> {
        let handle = Arc::clone(&self.handle);
        bounded_exec::execute_bounded_ssh_command(
            self,
            Some(self.subscribe_disconnect()),
            &self.abandoned_exec_opens,
            command,
            options,
            async move {
                handle
                    .channel_open_session()
                    .await
                    .map_err(|e| format!("failed to open SSH session channel: {e}"))
            },
        )
        .await
    }

    /// Run an isolated auxiliary `exec` command that enforces bounded open/run
    /// timeouts, output limit, and clean channel teardown without closing the
    /// parent SSH session (#15 #6).
    pub async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError> {
        self.exec_one_shot_with_options(command, ExecOneShotOptions::default())
            .await
    }

    /// Run an isolated auxiliary `exec` command with optional stdin, open/run
    /// timeouts, max output bytes, cancellation, and single-channel SSH guard.
    pub async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        if options.guard_single_channel_ssh && self.is_single_channel() {
            return Err(TransportError::Unsupported(
                "This SSH server allows only one channel.".into(),
            ));
        }
        let mut bounded = bounded_exec::BoundedExecOptions {
            opening_timeout: Duration::from_millis(
                options
                    .opening_timeout_ms
                    .unwrap_or(bounded_exec::DEFAULT_SSH_EXEC_OPEN_TIMEOUT_MS)
                    .max(1),
            ),
            run_timeout: Duration::from_millis(
                options
                    .run_timeout_ms
                    .unwrap_or(bounded_exec::DEFAULT_SSH_EXEC_RUN_TIMEOUT_MS)
                    .max(1),
            ),
            max_output_bytes: options.max_output_bytes.unwrap_or(1024 * 1024).max(1),
            cancel: options.cancel,
            invalidate_on_open_timeout: options.invalidate_on_open_timeout,
            invalidate_transport_on_abort: options.invalidate_transport_on_abort,
            stdin: options.stdin,
            discard_stdout: false,
            require_exit_status: false,
        };
        if bounded.max_output_bytes == 0 {
            bounded.max_output_bytes = bounded_exec::DEFAULT_SSH_EXEC_MAX_OUTPUT_BYTES;
        }
        self.exec_bounded(command, bounded).await.map(ExecOutput::from)
    }

    /// Execute a command and stream raw stdout directly to a newly created local file
    /// with bounded open timeout, idle stream timeout, cancellation, stderr capture,
    /// and strict EOF + exit-0 checks (`packedDownload.cjs:133-217`).
    pub async fn exec_stream_to_file<F>(
        &self,
        command: &str,
        dest_path: &std::path::Path,
        open_timeout: Duration,
        idle_timeout: Duration,
        cancel: CancellationToken,
        mut on_bytes: F,
    ) -> Result<u64, TransportError>
    where
        F: FnMut(u64) + Send,
    {
        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        if self.is_single_channel() {
            return Err(TransportError::Unsupported(
                "This SSH server allows only one channel.".into(),
            ));
        }

        let mut ch = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::Cancelled),
            res = tokio::time::timeout(
                open_timeout,
                self.open_session_channel_bounded(bounded_channel::BoundedChannelOpenOptions::session()),
            ) => match res {
                Ok(Ok(ch)) => ch,
                Ok(Err(err)) => return Err(err),
                Err(_) => return Err(TransportError::Timeout("SSH exec channel open timed out".into())),
            },
        };

        if cancel.is_cancelled() {
            let _ = ch.close().await;
            return Err(TransportError::Cancelled);
        }

        if let Err(err) = ch.exec(true, command.as_bytes().to_vec()).await {
            let _ = ch.close().await;
            return Err(TransportError::Io(format!("Failed to execute remote archive stream: {err}")));
        }

        let mut out_opts = std::fs::OpenOptions::new();
        out_opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            out_opts.mode(0o600);
        }
        let file = out_opts.open(dest_path)?;
        let mut async_file = tokio::fs::File::from_std(file);

        let mut stderr = Vec::<u8>::new();
        let mut exit_code: Option<u32> = None;
        let mut stdout_eof = false;
        let mut received_bytes: u64 = 0;
        let mut last_emit = std::time::Instant::now() - Duration::from_secs(1);
        let mut disconnect_rx = self.subscribe_disconnect();

        let stream_res: Result<(), TransportError> = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let _ = ch.signal(russh::Sig::KILL).await;
                    let _ = ch.close().await;
                    break Err(TransportError::Cancelled);
                }
                _ = disconnect_rx.changed(), if *disconnect_rx.borrow() => {
                    let _ = ch.close().await;
                    break Err(TransportError::Io("SSH connection lost during packed download".into()));
                }
                msg = tokio::time::timeout(idle_timeout, ch.wait()) => {
                    match msg {
                        Err(_) => {
                            let _ = ch.signal(russh::Sig::KILL).await;
                            let _ = ch.close().await;
                            break Err(TransportError::Timeout("Packed download stream stalled".into()));
                        }
                        Ok(Some(ChannelMsg::Data { data })) => {
                            use tokio::io::AsyncWriteExt as _;
                            if let Err(err) = async_file.write_all(&data).await {
                                let _ = ch.close().await;
                                break Err(err.into());
                            }
                            received_bytes = received_bytes.saturating_add(data.len() as u64);
                            if last_emit.elapsed() >= Duration::from_millis(180) {
                                last_emit = std::time::Instant::now();
                                on_bytes(received_bytes);
                            }
                        }
                        Ok(Some(ChannelMsg::ExtendedData { data, ext: 1 })) => {
                            if stderr.len() < 2048 {
                                let take = data.len().min(2048 - stderr.len());
                                stderr.extend_from_slice(&data[..take]);
                            }
                        }
                        Ok(Some(ChannelMsg::ExitStatus { exit_status })) => {
                            exit_code = Some(exit_status);
                        }
                        Ok(Some(ChannelMsg::ExitSignal { signal_name, .. })) => {
                            let _ = ch.close().await;
                            break Err(TransportError::Io(format!("Packed download stream killed by signal {signal_name:?}")));
                        }
                        Ok(Some(ChannelMsg::Eof)) => {
                            stdout_eof = true;
                        }
                        Ok(Some(ChannelMsg::Close)) | Ok(None) => {
                            break Ok(());
                        }
                        Ok(Some(ChannelMsg::Failure)) => {
                            let _ = ch.close().await;
                            break Err(TransportError::Io("Remote server rejected packed download command".into()));
                        }
                        Ok(Some(_)) => {}
                    }
                }
            }
        };

        use tokio::io::AsyncWriteExt as _;
        let _ = async_file.flush().await;
        drop(async_file);
        stream_res?;

        if cancel.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        on_bytes(received_bytes);

        if !stdout_eof || exit_code != Some(0) {
            let err_text = String::from_utf8_lossy(&stderr).trim().to_string();
            return Err(TransportError::Io(if err_text.is_empty() {
                format!(
                    "Packed download stream failed (eof={stdout_eof}, exit={:?})",
                    exit_code
                )
            } else {
                err_text
            }));
        }
        Ok(received_bytes)
    }

    pub(crate) async fn exec_archive(
        &self,
        command: &str,
        run_timeout: Duration,
        discard_stdout: bool,
    ) -> Result<ExecOutput, TransportError> {
        if self.is_single_channel() {
            return Err(TransportError::Unsupported("This SSH server allows only one channel. The file transfer session cannot open an archive shell.".into()));
        }
        let opts = bounded_exec::BoundedExecOptions {
            opening_timeout: Duration::from_secs(15),
            run_timeout,
            max_output_bytes: 64 * 1024,
            discard_stdout,
            require_exit_status: true,
            ..Default::default()
        };
        self.exec_bounded(command, opts).await.map(ExecOutput::from)
    }

    pub async fn disconnect(&self) -> Result<(), TransportError> {
        self.invalidated.store(true, Ordering::Release);
        let _ = self.disconnect_tx.send(true);
        let _ = self
            .handle
            .disconnect(russh::Disconnect::ByApplication, "closed by client", "en")
            .await;
        for hop in &self._outer_hops {
            let _ = Box::pin(hop.disconnect()).await;
        }
        Ok(())
    }
}

/// Candidate live SSH session evaluated by `find_remote_sftp_source_by_endpoint` (`sftpBridge.cjs:781`).
pub struct RemoteSftpSourceCandidate<'a> {
    pub session_id: &'a str,
    pub connection: &'a Arc<SshClientConnection>,
    pub dedicated_profile: Option<&'a session_sftp_dial::SessionSftpDialProfile>,
}

/// Matched live SFTP source returned by `find_remote_sftp_source_by_endpoint`.
#[derive(Clone)]
pub struct MatchedRemoteSftpSource {
    pub session_id: String,
    pub connection: Arc<SshClientConnection>,
}

/// Locate a live SSH connection suitable as an SFTP source matching `expected_config`
/// (`electron/bridges/sftpBridge.cjs:781-834`, `11c1-134`, `11c1-173`, `11c1-178`).
pub fn find_remote_sftp_source_by_endpoint(
    source_session_id: Option<&str>,
    expected_config: &SshConnectConfig,
    known_hosts: &[KnownHostRecord],
    candidates: &[RemoteSftpSourceCandidate<'_>],
    require_exact_session: bool,
) -> Option<MatchedRemoteSftpSource> {
    let expected_input = pool::build_connection_reuse_endpoint(
        expected_config,
        known_hosts,
        expected_config.sftp_sudo,
    );

    let matches_candidate = |candidate: &RemoteSftpSourceCandidate<'_>| -> bool {
        if candidate.connection.is_disconnected() {
            return false;
        }
        if let Some(profile) = candidate.dedicated_profile {
            return profile.matches_dedicated_sftp_endpoint(&expected_input)
                && profile.assert_current_trust(Some(&expected_input)).is_ok();
        }
        candidate
            .connection
            .can_reuse_for(expected_config, known_hosts, pool::ReuseKind::Channel)
    };

    if let Some(requested_id) = source_session_id {
        if let Some(exact) = candidates.iter().find(|c| c.session_id == requested_id) {
            if matches_candidate(exact) {
                return Some(MatchedRemoteSftpSource {
                    session_id: exact.session_id.to_string(),
                    connection: Arc::clone(exact.connection),
                });
            }
        }
    }

    if require_exact_session {
        return None;
    }

    let mut matched = None;
    for candidate in candidates {
        if Some(candidate.session_id) == source_session_id {
            continue;
        }
        if matches_candidate(candidate) {
            matched = Some(MatchedRemoteSftpSource {
                session_id: candidate.session_id.to_string(),
                connection: Arc::clone(candidate.connection),
            });
        }
    }
    matched
}

impl transport_invalidation::InvalidatableTransport for SshClientConnection {
    fn invalidate_transport(&self, reason: &str) -> bool {
        self.invalidate(reason)
    }

    fn is_transport_invalidated(&self) -> bool {
        self.is_invalidated()
    }
}

