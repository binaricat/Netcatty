use super::*;

pub(super) struct PluginTerminalRuntime {
    service: Arc<netcatty_transport::plugin_host::DefaultPluginHostService>,
    columns: u16,
    rows: u16,
}

impl PluginTerminalRuntime {
    pub(super) fn for_session(
        spec: &TerminalLaunchSpec,
        entity: &Entity<TerminalSessionEntity>,
        profile: Option<&std::path::Path>,
        cx: &App,
    ) -> Option<Self> {
        use crate::runtime::plugin_host_views as views;
        if !matches!(spec, TerminalLaunchSpec::Plugin(_)) {
            return None;
        }
        let service = views::command_service(cx)?;
        let scoped = views::controller(Some(profile?), cx)?.plugin_host_service();
        if !Arc::ptr_eq(&service, &scoped) {
            return None;
        }
        let (columns, rows) = entity.read(cx).engine.dimensions();
        Some(Self {
            service,
            columns: columns.clamp(1, u16::MAX as usize) as u16,
            rows: rows.clamp(1, u16::MAX as usize) as u16,
        })
    }
}

impl TerminalSessionManager {
    /// Close every managed session cleanly (e.g. on app shutdown).
    pub fn close_all(&mut self) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for id in ids {
            self.close_session(&id);
        }
        for recording in self.recording_attempts.drain(..).filter_map(|weak| weak.upgrade()) {
            let _ = recording.finish_blocking();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn launch_transport_task(
        tokio: TokioHandle,
        session_id: String,
        label: String,
        address: String,
        mut spec: TerminalLaunchSpec,
        plugin_runtime: Option<PluginTerminalRuntime>,
        settings_profile: Option<std::path::PathBuf>,
        reuse: Option<Arc<SshClientConnection>>,
        host_key_store: Arc<dyn HostKeyStore>,
        adapter: Arc<LiveTerminalAdapter>,
        ui_tx: async_channel::Sender<TerminalByteEvent>,
        callbacks: TerminalRuntimeCallbacks,
        cancel: CancellationToken,
        started_at_ms: i64,
        script_output: Arc<ScriptOutputBuffer>,
        boot_epochs: Arc<SessionBootEpochRegistry<RuntimeSlotHandle>>,
        slot_handle: Arc<RuntimeSlotHandle>,
        serial_open: Arc<tokio::sync::Mutex<()>>,
        boot_epoch: u64,
    ) {
        // The terminal owns startup writes so it can use the active screen's paste mode
        // and cancel pending lines with this exact connection. Avoid the direct transport fallback.
        let startup = match &mut spec {
            TerminalLaunchSpec::Plugin(_) => None,
            // A local command can be added to the Vault while the PTY opens.
            TerminalLaunchSpec::Local(c) => Some((c.startup_command.take().unwrap_or_default(), false)),
            TerminalLaunchSpec::Ssh(c) => c.startup_command.take().map(|text| (text, c.startup_command_is_session_override)),
            TerminalLaunchSpec::Telnet(config) => {
                let has_credentials = config.password.is_some()
                    || config.username.as_deref().is_some_and(|name| !name.trim().is_empty());
                config.startup_command.take()
                    .filter(|_| has_credentials)
                    .map(|command| (command, false))
            }
            TerminalLaunchSpec::Serial(config) => {
                config.startup_command.take().map(|command| (command, false))
            }
            TerminalLaunchSpec::Mosh(c) => c.ssh.as_mut().and_then(|s| s.startup_command.take()).map(|text| (text, false)),
            TerminalLaunchSpec::EternalTerminal(c) => c.ssh.as_mut().and_then(|s| s.startup_command.take()).map(|text| (text, false)),
        };
        let tokio_inner = tokio.clone();
        let log = callbacks.on_connection_log.as_ref().map(|publish| {
            use netcatty_domain::models::{HostProtocol as Stored, BuiltInHostProtocol as BuiltIn};
            let (hostname, username, protocol) = match &spec {
                TerminalLaunchSpec::Plugin(launch) => (launch.hostname.as_str(), "", Stored::Plugin(spec.protocol_badge().to_owned())),
                TerminalLaunchSpec::Ssh(c) => (c.hostname.as_str(), c.username.as_str(), Stored::BuiltIn(BuiltIn::Ssh)),
                TerminalLaunchSpec::Mosh(c) => (c.hostname.as_str(), c.username.as_str(), Stored::BuiltIn(BuiltIn::Mosh)),
                TerminalLaunchSpec::EternalTerminal(c) => (c.hostname.as_str(), c.username.as_str(), Stored::BuiltIn(BuiltIn::Et)),
                TerminalLaunchSpec::Telnet(c) => (c.hostname.as_str(), c.username.as_deref().unwrap_or(""), Stored::BuiltIn(BuiltIn::Telnet)),
                TerminalLaunchSpec::Serial(c) => (c.port_name.as_str(), c.auto_login_username.as_deref().unwrap_or(""), Stored::BuiltIn(BuiltIn::Serial)),
                TerminalLaunchSpec::Local(_) => ("localhost", "", Stored::BuiltIn(BuiltIn::Local)),
            };
            let record = ConnectionLogRecord {
                id: uuid::Uuid::new_v4().to_string(),
                session_id: session_id.clone(),
                label: label.clone(),
                hostname: hostname.to_string(),
                username: username.to_string(),
                protocol,
                started_at_ms,
                ended_at_ms: None,
                exit_code: None,
                transcript: Default::default(),
            };
            adapter.recording.start_history();
            publish(record.clone());
            SessionLogAttempt { record, recording: adapter.recording.clone(), publish: publish.clone() }
        });
        tokio.spawn(async move {
            // During the handshake the connect future still owns the private directory.
            #[cfg(target_os = "macos")]
            let _done = slot_handle.task_done.clone().drop_guard();
            let _retire_recording = session_log::RetireOnExit(adapter.recording.clone());
            let preferences = if let Some(profile) = settings_profile.clone() {
                tokio_inner.spawn_blocking(move || {
                    crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(profile)
                        .map(|settings| (settings.session_log_preferences(), settings.ssh_debug_enabled()))
                }).await.ok().and_then(Result::ok)
            } else {
                None
            };
            let diagnostics = match &spec {
                TerminalLaunchSpec::Ssh(cfg) => netcatty_transport::ssh::diagnostics::Session::start(
                    preferences.as_ref().is_some_and(|(_, enabled)| *enabled), cfg, reuse.is_some(),
                ),
                _ => Default::default(),
            };
            let automatic = preferences.map(|(automatic, _)| automatic);
            let mut log = log;
            let _ = ui_tx
                .send(TerminalByteEvent::Status(TermSessionStatus::Connecting))
                .await;

            let automatic_label = spec.automatic_log_label(&label).to_owned();
            let protocol = spec.protocol_badge();
            let is_ssh = matches!(spec, TerminalLaunchSpec::Ssh(_));
            let is_serial = matches!(spec, TerminalLaunchSpec::Serial(_));
            let retryable=matches!(&spec,TerminalLaunchSpec::Ssh(c) if c.hostname!="localhost");
            let report_attempt=|outcome| {
                if retryable && !cancel.is_cancelled() {
                    if let Some(cb)=&callbacks.on_ssh_attempt{cb(SshAttemptEvent{id:session_id.clone(),adapter:Arc::downgrade(&adapter),outcome});}
                }
            };
            if !is_ssh {
                emit_progress_event(
                    build_direct_progress_event(
                        &label,
                        &address,
                        ConnectionStage::Connecting,
                        None,
                    ),
                    &session_id,
                    &ui_tx,
                    &callbacks,
                )
                .await;
            }

            // Connect the requested transport backend.
            // For SSH, supply caller-owned event channels so interactive handshake prompts
            // (HostKeyVerify, Password, Passphrase, KeyboardInteractive) and live connection
            // progress stages stream to the UI immediately while `connect_with_events` runs.
            let mut emitted_error_stage = false;
            let connected: Result<
                (
                    Arc<dyn TerminalTransport>,
                    Option<Arc<SshTransport>>,
                    Option<Arc<LocalPtyTransport>>,
                ),
                TransportError,
            > = match &spec {
                TerminalLaunchSpec::Plugin(launch) => match plugin_runtime {
                    Some(runtime) => runtime.service.connect_terminal(
                        // Old attempts can still be closing when a user reconnects.
                        // Keep the pane ID stable while reserving a distinct provider stream.
                        uuid::Uuid::new_v4().to_string(),
                        (*launch.config).clone(),
                        runtime.columns,
                        runtime.rows,
                        cancel.clone(),
                    ).await.map(|transport| (transport, None, None)),
                    None => Err(TransportError::Unsupported("Plugin host unavailable".into())),
                },
                TerminalLaunchSpec::Local(cfg) => LocalPtyTransport::spawn_local_session(cfg.clone())
                    .map(|t| {
                        let arc = Arc::new(t);
                        let dyn_t: Arc<dyn TerminalTransport> = arc.clone();
                        (dyn_t, None, Some(arc))
                    }),
                TerminalLaunchSpec::Ssh(cfg) => {
                    let saved_kbi_password = cfg.password.clone().filter(|p| !p.is_empty());
                    let (ssh_tx, ssh_rx) = async_channel::bounded::<TransportEvent>(512);
                    let connect_rx = ssh_rx.clone();
                    let connect_fut = async {
                        if let Some(connection) = reuse {
                            match SshTransport::open_on_connection(
                                cfg.clone(),
                                connection,
                                ssh_tx.clone(),
                                connect_rx.clone(),
                            )
                            .await
                            {
                                Err(err) if !matches!(err, TransportError::Cancelled) => {
                                    let _ = ssh_tx.try_send(TransportEvent::ConnectionProgress(
                                        build_direct_progress_event(
                                            &cfg.hostname,
                                            &format!("{}:{}", cfg.hostname, cfg.port),
                                            ConnectionStage::Connecting,
                                            Some(format!(
                                                "Shared SSH connection reuse failed ({err}); opening a fresh connection..."
                                            )),
                                        ),
                                    ));
                                    SshTransport::connect_interactive(
                                        cfg.clone(),
                                        host_key_store,
                                        ssh_tx,
                                        connect_rx,
                                    )
                                    .await
                                }
                                other => other,
                            }
                        } else {
                            SshTransport::connect_interactive(cfg.clone(), host_key_store, ssh_tx, connect_rx).await
                        }
                    };
                    let connect_fut = diagnostics.scope(connect_fut);
                    tokio::pin!(connect_fut);
                    let ssh_res = loop {
                        tokio::select! {
                            biased;
                            _ = cancel.cancelled() => break Err(TransportError::Cancelled),
                            res = &mut connect_fut => break res,
                            ev = ssh_rx.recv() => {
                                if let Ok(ev) = ev {
                                    diagnostics.event(&ev);
                                    if matches!(
                                        &ev,
                                        TransportEvent::ConnectionProgress(p)
                                            if p.stage == ConnectionStage::Error
                                    ) {
                                        emitted_error_stage = true;
                                    }
                                    let _ = forward_transport_event_with_prompt_ctx(
                                        ev,
                                        &session_id,
                                        &ui_tx,
                                        &callbacks,
                                        &script_output,
                                        &adapter.recording,
                                        &tokio_inner,
                                        None,
                                        saved_kbi_password.clone(),
                                    )
                                    .await;
                                }
                            }
                        }
                    };
                    if ssh_res.is_err() {
                        while let Ok(ev) = ssh_rx.try_recv() {
                            diagnostics.event(&ev);
                            if matches!(
                                &ev,
                                TransportEvent::ConnectionProgress(p)
                                    if p.stage == ConnectionStage::Error
                            ) {
                                emitted_error_stage = true;
                            }
                            let _ = forward_transport_event_with_prompt_ctx(
                                ev,
                                &session_id,
                                &ui_tx,
                                &callbacks,
                                &script_output,
                                &adapter.recording,
                                &tokio_inner,
                                None,
                                saved_kbi_password.clone(),
                            )
                            .await;
                        }
                    }
                    ssh_res.map(|t| {
                        let arc = Arc::new(t);
                        let dyn_t: Arc<dyn TerminalTransport> = arc.clone();
                        (dyn_t, Some(arc), None)
                    })
                }
                TerminalLaunchSpec::Telnet(cfg) => {
                    let mut config = cfg.clone();
                    if adapter.configurable_encoding.load(Ordering::Acquire) {
                        config.terminal_charset = Some(adapter.recording.encoding().into());
                    }
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => Err(TransportError::Cancelled),
                        res = TelnetTransport::connect_with_raw_output(config) => {
                            res.map(|t| {
                                let (remote_echo, local_echo) = t.echo_mode();
                                adapter.set_telnet_local_echo(local_echo);
                                let _ = ui_tx.try_send(TerminalByteEvent::TelnetEchoMode {
                                    remote_echo,
                                    local_echo,
                                });
                                (Arc::new(t) as Arc<dyn TerminalTransport>, None, None)
                            })
                        }
                    }
                }
                TerminalLaunchSpec::Serial(cfg) => {
                    let lease = tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return,
                        lease = serial_open.lock_owned() => lease,
                    };
                    let mut device = cfg.clone();
                    device.local_echo = false;
                    if adapter.configurable_encoding.load(Ordering::Acquire) {
                        device.terminal_charset = Some(adapter.recording.encoding().into());
                    }
                    SerialTransport::open_with_raw_output(device, Some(lease))
                        .map(|t| (Arc::new(t) as Arc<dyn TerminalTransport>, None, None))
                }
                TerminalLaunchSpec::Mosh(_) | TerminalLaunchSpec::EternalTerminal(_) => {
                    let (events,handshake)=async_channel::bounded(128);
                    let task=async {
                        let (saved,hostname,username,port)=match &spec {
                            TerminalLaunchSpec::Mosh(c)=>(c.ssh.as_deref(),&c.hostname,&c.username,c.port),
                            TerminalLaunchSpec::EternalTerminal(c)=>(c.ssh.as_deref(),&c.hostname,&c.username,c.ssh_port.unwrap_or(22)),
                            _=>unreachable!(),
                        };
                        let ssh=saved.cloned().unwrap_or_else(||SshConnectConfig{hostname:hostname.clone(),username:username.clone(),port,..Default::default()});
                        let (conn, transport): (_, Arc<dyn TerminalTransport>) = match &spec {
                            TerminalLaunchSpec::Mosh(c) => {
                                let conn = Arc::new(SshClientConnection::connect(&ssh, host_key_store, events.clone()).await?);
                                let transport = MoshTransport::connect(c, conn.clone(), &events).await?;
                                (conn, Arc::new(transport))
                            }
                            TerminalLaunchSpec::EternalTerminal(c) => {
                                let (connection, entered) = SshClientConnection::connect_for_et(&ssh, host_key_store, events.clone()).await?;
                                let conn = Arc::new(connection);
                                let transport = EtTransport::connect(c, entered.as_ref().unwrap_or(&ssh), conn.clone(), &events).await?;
                                (conn, Arc::new(transport))
                            }
                            _ => unreachable!(),
                        };
                        adapter.attach_ssh_connection(conn);
                        Ok((transport,None,None))
                    };
                    tokio::pin!(task);
                    loop {tokio::select! {
                        biased;
                        _=cancel.cancelled()=>break Err(TransportError::Cancelled),
                        Ok(event)=handshake.recv()=>{
                            if matches!(&event,TransportEvent::ConnectionProgress(p) if p.stage==ConnectionStage::Error){emitted_error_stage=true;}
                            forward_transport_event(event,&session_id,&ui_tx,&callbacks,&script_output,&adapter.recording,&tokio_inner).await;
                        }
                        result=&mut task=>break result,
                    }}
                }
            };

            let superseded = boot_epochs.has_newer_boot_epoch(&session_id, boot_epoch)
                || matches!(
                    boot_epochs.claim_session_slot(&session_id, Arc::clone(&slot_handle), Some(boot_epoch)),
                    ClaimSlotResult::Superseded
                );
            if cancel.is_cancelled() || superseded {
                diagnostics.closed(true, false);
                if let Ok((t, _, _)) = connected {
                    let _ = t.close().await;
                }
                return;
            }

            let (transport, ssh_handle, local_handle) = match connected {
                Ok(tuple) => tuple,
                Err(err) => {
                    diagnostics.failed(&err);
                    let msg = if is_ssh { err.ssh_connection_message() } else { err.to_string() };
                    if !emitted_error_stage {
                        emit_progress_event(
                            build_direct_progress_event(
                                &label,
                                &address,
                                ConnectionStage::Error,
                                Some(msg.clone()),
                            ),
                            &session_id,
                            &ui_tx,
                            &callbacks,
                        )
                        .await;
                    }
                    let prefix = match protocol {
                        "ssh" => "Failed to start SSH",
                        "telnet" => "Failed to start Telnet",
                        "mosh" => "Failed to start Mosh",
                        "et" => "Failed to start EternalTerminal",
                        "serial" => "Failed to connect to serial port",
                        p if p.starts_with("plugin:") => "Failed to connect via plugin",
                        _ => "Failed to start local shell",
                    };
                    let printable: String = netcatty_transport::script_runner::strip_ansi_codes(&msg)
                        .chars().filter(|c| !c.is_control()).collect();
                    let line=Bytes::from(format!("\r\n[{prefix}: {printable}]\r\n"));
                    adapter.recording.capture_history(&String::from_utf8_lossy(&line));
                    let _=ui_tx.send(TerminalByteEvent::output(line)).await;
                    let _ = ui_tx.send(TerminalByteEvent::Error(msg)).await;
                    report_attempt(SshAttemptOutcome::Failed);
                    if let Some(cb) = &callbacks.on_status_changed {
                        cb(session_id, TermSessionStatus::Error);
                    }
                    return;
                }
            };

            adapter.recording.connected().await;
            if let Some(prefs) = automatic {
                if let Some(directory) = prefs.auto_directory() {
                    use netcatty_domain::session_log::live::{LogOptions, LogTarget};
                    let options = LogOptions {
                        format: prefs.format,
                        host_label: automatic_label,
                        start_ms: now_millis(),
                        timestamps: prefs.timestamps,
                        initial_line: String::new(),
                        alternate_screen: false,
                    };
                    let _ = adapter.recording.start(LogTarget::Automatic { directory: directory.to_owned() }, options).await;
                }
            }
            if !is_ssh {
                emit_progress_event(
                    build_direct_progress_event(
                        &label,
                        &address,
                        ConnectionStage::Connected,
                        None,
                    ),
                    &session_id,
                    &ui_tx,
                    &callbacks,
                )
                .await;
            }

            *adapter.compose_source.local.write() = local_handle.clone();
            *adapter.compose_source.ssh.write() = ssh_handle.as_ref().map(|ssh| ssh.connection()).or_else(||adapter.current_ssh_connection()).filter(|c|c.allows_directory_probe());
            adapter.attach_transport(Arc::clone(&transport));
            if let Some(ref ssh) = ssh_handle {
                adapter.attach_ssh_connection(ssh.connection());
            }
            // SSH queues its own ordered Connected event after the shell opens.
            // Injecting it here would overtake queued handshake events on fast connections.
            if !is_ssh {
                let _ = ui_tx.send(TerminalByteEvent::Status(TermSessionStatus::Connected)).await;
                if let Some(cb) = &callbacks.on_status_changed {
                    cb(session_id.clone(), TermSessionStatus::Connected);
                }
            }

            if let Some((command, session_override)) = startup {
                let delay_ms = settings_profile.and_then(|path| crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(path).ok())
                    .map_or(600, |r| r.settings().terminal_settings.startup_command_delay_ms);
                let ready = TerminalByteEvent::StartupReady { command, session_override, delay_ms };
                if let Some(progress) = transport.login_startup() {
                    tokio_inner.spawn(forward_login_startup(
                        progress, ready, is_serial, cancel.clone(), ui_tx.clone(),
                    ));
                } else {
                    let _ = ui_tx.send(ready).await;
                }
            }

            // Spawn SSH distro & periodic ServerStats probes (isolated aux exec channels #15 #6).
            let ssh_exit=ssh_handle.clone();
            if let Some(ssh) = ssh_handle {
                report_attempt(SshAttemptOutcome::Ready);
                let is_network_device = spec.ssh_config().is_some_and(|c| c.is_network_device);
                let stats_control = adapter.stats_control().subscribe();
                let ui_tx_stats = ui_tx.clone();
                let cancel_stats = cancel.clone();
                let cb_distro = callbacks.on_distro_detected.clone();
                let sid_stats = session_id.clone();
                tokio_inner.spawn(async move {
                    let mut detected_distro: Option<String> = None;
                    tokio::select! {
                        biased;
                        _ = cancel_stats.cancelled() => return,
                        res = ssh.probe_distro() => {
                            if let Ok(distro) = res {
                                detected_distro = Some(distro.clone());
                                let _ = ui_tx_stats
                                    .send(TerminalByteEvent::Distro(Some(distro.clone())))
                                    .await;
                                if let Some(cb) = &cb_distro {
                                    cb(sid_stats.clone(), boot_epoch, distro);
                                }
                            }
                        }
                    }
                    // Gate inline server stats polling on Electron `shouldCollectServerStats`
                    // (skipping network devices, Windows, FreeBSD, and unknown/undetected OS, `10e2-125`).
                    if !netcatty_terminal::should_collect_terminal_server_stats(
                        is_network_device,
                        detected_distro.as_deref(),
                        None,
                    ) {
                        return;
                    }
                    tokio::select! {
                        biased;
                        _ = cancel_stats.cancelled() => {}
                        _ = poll_toolbar_stats(&ssh, &sid_stats, stats_control, &ui_tx_stats) => {}
                    }
                });
            }

            // Probe initial Local PTY CWD for compose bar / SFTP follow-CWD.
            if let Some(local) = local_handle {
                let ui_tx_cwd = ui_tx.clone();
                let cb_cwd = callbacks.on_cwd_changed.clone();
                let sid_cwd = session_id.clone();
                let cancel_cwd = cancel.clone();
                tokio_inner.spawn(async move {
                    tokio::select! {
                        biased;
                        _ = cancel_cwd.cancelled() => return,
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    }
                    let cwd = match local.pid() { Some(pid) => netcatty_transport::local_pty::probe_local_cwd(pid).await, None => None };
                    if let Some(cwd) = cwd {
                        let _ = ui_tx_cwd.send(TerminalByteEvent::InitialLocalCwd(cwd.clone())).await;
                        if let Some(cb) = &cb_cwd {
                            cb(sid_cwd, cwd);
                        }
                    }
                });
            }

            // Pump transport events -> TerminalByteEvent stream until EOF or cancel.
            use upload::download::sentry::{Input, Sentry};
            let rx = transport.events();
            // Provider streams have no implicit permission to initiate file transfers.
            let detect_transfers = !matches!(spec, TerminalLaunchSpec::Plugin(_))
                && !(cfg!(windows) && protocol == "local");
            let download_callback = callbacks.on_file_download.as_ref().filter(|_| detect_transfers);
            let upload_callback = callbacks.on_file_upload.as_ref().filter(|_| detect_transfers);
            let mut sentry = Sentry::default();
            let mut transport_error = false;
            let mut clean_shell_exit = false;
            loop {
                let deadline = sentry.deadline();
                let (ev, expired) = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    _ = async {
                        if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await; }
                    }, if deadline.is_some() => (TransportEvent::FileTransferOutput(sentry.expire()), true),
                    recv = rx.recv() => match recv {
                        Ok(ev) => (ev, false),
                        Err(_) => break,
                    },
                };
                let transfer_source = matches!(&ev, TransportEvent::FileTransferOutput(_))
                    .then_some(transport.as_ref());
                let ev = if let TransportEvent::Output(bytes) | TransportEvent::FileTransferOutput(bytes) = ev {
                    adapter.compose_source.invalidate_input();
                    let capturing = adapter.upload.lock().is_some();
                    let readable = if capturing && !expired {
                        adapter.filter_upload_output(bytes, transfer_source).await
                    } else {
                        let input = match (download_callback.is_some(), upload_callback.is_some()) {
                            (false, false) => Input::Text(bytes),
                            (detect_dl, detect_ul) if !expired => {
                                sentry.feed_with(bytes, tokio::time::Instant::now(), detect_dl, detect_ul)
                            }
                            _ => Input::Text(bytes),
                        };
                        enum Trigger {
                            Download(Bytes),
                            Upload(Bytes),
                        }
                        let (text, trigger) = match input {
                            Input::Text(text) => (text, None),
                            Input::Download { text, wire } => (text, Some(Trigger::Download(wire))),
                            Input::Upload { text, wire } => (text, Some(Trigger::Upload(wire))),
                        };
                        let text = match transfer_source {
                            Some(source) if !text.is_empty() => source.file_transfer_display_output(text),
                            _ => text,
                        };
                        match trigger {
                            Some(Trigger::Download(wire)) => {
                                if let Some(callback) = download_callback {
                                    let job = upload::download::start(&adapter, &transport, &cancel, wire)
                                        .await.map_err(|error| error.to_string());
                                    callback(session_id.clone(), Arc::downgrade(&adapter), job);
                                }
                            }
                            Some(Trigger::Upload(wire)) => {
                                if let Some(callback) = upload_callback {
                                    let ssh_sid = is_ssh.then(|| session_id.clone());
                                    let job = upload::start_remote(&adapter, &transport, &cancel, wire, ssh_sid)
                                        .map_err(|error| error.to_string());
                                    callback(session_id.clone(), Arc::downgrade(&adapter), job);
                                }
                            }
                            None => {}
                        }
                        text
                    };
                    if readable.is_empty() { continue; }
                    TransportEvent::Output(readable)
                } else {ev};
                diagnostics.event(&ev);
                transport_error |= matches!(&ev, TransportEvent::Error(_));
                let finished = matches!(ev, TransportEvent::Exited(_))
                    || (!is_ssh && matches!(ev, TransportEvent::Status(TransportSessionStatus::Disconnected)));
                if finished {
                    let last = sentry.expire();
                    if !last.is_empty() {
                        let last = transport.file_transfer_display_output(last);
                        forward_transport_event(TransportEvent::Output(last), &session_id, &ui_tx, &callbacks,
                            &script_output, &adapter.recording, &tokio_inner).await;
                    }
                    let tail = adapter.recording.decode(None, now_millis()).await;
                    if !tail.is_empty() {
                        script_output.push_bytes(tail.as_bytes());
                        let _ = ui_tx.send(TerminalByteEvent::output(Bytes::from(tail))).await;
                    }
                }
                if let TransportEvent::Exited(exit) = &ev {
                    // Telnet sockets and serial ports can close normally without a shell exit.
                    clean_shell_exit = !transport_error && matches!(exit, netcatty_domain::session_exit::SessionExit::Exited(Some(0)))
                        && matches!(protocol,"local" | "ssh" | "mosh" | "et");
                    adapter.recording.set_exit_notice(exit.terminal_line(protocol));
                }
                let exit_code = forward_transport_event_with_echo(
                    ev,
                    &session_id,
                    &ui_tx,
                    &callbacks,
                    &script_output,
                    &adapter.recording,
                    &tokio_inner,
                    adapter.telnet_local_echo.as_deref(),
                )
                .await;
                if finished {
                    if let Some(log) = &mut log {
                        log.record.exit_code = exit_code;
                    }
                    break;
                }
            }

            // An EOF without an explicit Exited frame can still complete an incomplete scalar.
            let tail = adapter.recording.decode(None, now_millis()).await;
            if !tail.is_empty() {
                script_output.push_bytes(tail.as_bytes());
                let _ = ui_tx.send(TerminalByteEvent::output(Bytes::from(tail))).await;
            }
            let lost=ssh_exit.as_ref().is_some_and(|s|s.ended_without_remote_exit());
            diagnostics.closed(cancel.is_cancelled(), lost);
            if lost {report_attempt(SshAttemptOutcome::NetworkLoss);}
            let may_close = clean_shell_exit && !cancel.is_cancelled();
            cancel.cancel();
            script_output.mark_closed();
            let _ = ui_tx
                .send(TerminalByteEvent::Status(TermSessionStatus::Disconnected))
                .await;
            drop(log);
            if may_close {
                if let Some(close) = callbacks.on_clean_exit {
                    close(session_id, Arc::downgrade(&adapter));
                }
            }
        });
    }
}

#[path = "server_stats_poll.rs"]
pub(crate) mod server_stats_poll;
pub(crate) use server_stats_poll::{
    poll_toolbar_stats, ServerStatsControl, SharedServerStatsCache,
    SERVER_STATS_INITIAL_WARMUP_MS,
};

/// Wait for this connection's login, then keep listening while its startup input is delayed.
async fn forward_login_startup(
    mut progress: tokio::sync::watch::Receiver<LoginStartup>,
    ready: TerminalByteEvent,
    is_serial: bool,
    disconnected: CancellationToken,
    ui: async_channel::Sender<TerminalByteEvent>,
) {
    tokio::select! {
        biased;
        _ = disconnected.cancelled() => return,
        result = progress.wait_for(|state| *state != LoginStartup::Waiting) => {
            if result.is_err() {
                return;
            }
        }
        _ = tokio::time::sleep(Duration::from_secs(65)), if is_serial => {}
    }

    if *progress.borrow() != LoginStartup::Cancelled {
        if ui.send(ready).await.is_err() {
            return;
        }
        tokio::select! {
            biased;
            _ = disconnected.cancelled() => return,
            result = progress.wait_for(|state| *state == LoginStartup::Cancelled) => {
                if result.is_err() {
                    return;
                }
            }
        }
    }

    let _ = ui.send(TerminalByteEvent::StartupCancelled).await;
}


#[allow(clippy::too_many_arguments)]
pub(super) async fn forward_transport_event(
    ev: TransportEvent,
    session_id: &str,
    ui_tx: &async_channel::Sender<TerminalByteEvent>,
    callbacks: &TerminalRuntimeCallbacks,
    script_output: &Arc<ScriptOutputBuffer>,
    recording: &AttemptSessionLog,
    tokio_inner: &TokioHandle,
) -> Option<i32> {
    forward_transport_event_with_echo(
        ev,
        session_id,
        ui_tx,
        callbacks,
        script_output,
        recording,
        tokio_inner,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn forward_transport_event_with_echo(
    ev: TransportEvent,
    session_id: &str,
    ui_tx: &async_channel::Sender<TerminalByteEvent>,
    callbacks: &TerminalRuntimeCallbacks,
    script_output: &Arc<ScriptOutputBuffer>,
    recording: &AttemptSessionLog,
    tokio_inner: &TokioHandle,
    telnet_local_echo: Option<&AtomicBool>,
) -> Option<i32> {
    forward_transport_event_with_prompt_ctx(
        ev,
        session_id,
        ui_tx,
        callbacks,
        script_output,
        recording,
        tokio_inner,
        telnet_local_echo,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn forward_transport_event_with_prompt_ctx(
    ev: TransportEvent,
    session_id: &str,
    ui_tx: &async_channel::Sender<TerminalByteEvent>,
    callbacks: &TerminalRuntimeCallbacks,
    script_output: &Arc<ScriptOutputBuffer>,
    recording: &AttemptSessionLog,
    tokio_inner: &TokioHandle,
    telnet_local_echo: Option<&AtomicBool>,
    saved_kbi_password: Option<String>,
) -> Option<i32> {
    match ev {
        TransportEvent::FileTransferOutput(_) => None,
        TransportEvent::Output(bytes) => {
            let bytes = visible_command::filter(recording, bytes);
            if bytes.is_empty() {
                return None;
            }
            let decoded = recording.decode(Some(&bytes), now_millis()).await;
            if !decoded.is_empty() {
                // Recording, output triggers and waits must see the same decoded
                // text as the grid.
                script_output.push_bytes(decoded.as_bytes());
                if let Some(cb) = &callbacks.on_output_bytes {
                    cb(session_id.to_string(), decoded.as_bytes());
                }
                let _ = ui_tx.send(TerminalByteEvent::output(Bytes::from(decoded))).await;
            }
            None
        }
        TransportEvent::TelnetEchoMode {
            remote_echo,
            local_echo,
        } => {
            if let Some(flag) = telnet_local_echo {
                flag.store(local_echo, Ordering::Release);
            }
            let _ = ui_tx
                .send(TerminalByteEvent::TelnetEchoMode {
                    remote_echo,
                    local_echo,
                })
                .await;
            None
        }
        TransportEvent::Status(st) => {
            let mapped = map_session_status(st);
            let _ = ui_tx.send(TerminalByteEvent::Status(mapped)).await;
            if let Some(cb) = &callbacks.on_status_changed {
                cb(session_id.to_string(), mapped);
            }
            None
        }
        TransportEvent::ConnectionProgress(progress) => {
            emit_progress_event(progress, session_id, ui_tx, callbacks).await;
            None
        }
        TransportEvent::ServerStats(stats) => {
            let _ = ui_tx
                .send(TerminalByteEvent::Stats(map_server_stats(stats)))
                .await;
            None
        }
        TransportEvent::DistroDetected(distro) => {
            let _ = ui_tx
                .send(TerminalByteEvent::Distro(Some(distro.clone())))
                .await;
            if let Some(cb) = &callbacks.on_distro_detected {
                cb(session_id.to_string(), recording.generation(), distro);
            }
            None
        }
        TransportEvent::CwdChanged(cwd) => {
            let _ = ui_tx.send(TerminalByteEvent::Cwd(cwd.clone())).await;
            if let Some(cb) = &callbacks.on_cwd_changed {
                cb(session_id.to_string(), cwd);
            }
            None
        }
        TransportEvent::Prompt(prompt) => {
            let save_tx = callbacks
                .on_save_keyboard_interactive_password
                .as_ref()
                .map(|cb| {
                    let cb = Arc::clone(cb);
                    let sid = session_id.to_string();
                    let (tx, rx) = async_channel::bounded::<String>(1);
                    tokio_inner.spawn(async move {
                        if let Ok(pw) = rx.recv().await {
                            if !pw.is_empty() {
                                cb(sid, pw);
                            }
                        }
                    });
                    tx
                });
            let bridged =
                bridge_auth_prompt_with_context(prompt, tokio_inner, saved_kbi_password, save_tx);
            let _ = ui_tx.send(TerminalByteEvent::Prompt(bridged)).await;
            None
        }
        TransportEvent::ClearPrompt { request_id } => {
            let _ = ui_tx
                .send(TerminalByteEvent::ClearPrompt { request_id })
                .await;
            None
        }
        TransportEvent::PassphraseOutcome(outcome) => {
            if let Some(cb) = &callbacks.on_passphrase_outcome {
                cb(outcome);
            }
            None
        }
        TransportEvent::Exited(exit) => {
            let code = exit.code();
            let _ = ui_tx.send(TerminalByteEvent::Exited(exit)).await;
            if let Some(cb) = &callbacks.on_status_changed {
                cb(session_id.to_string(), TermSessionStatus::Disconnected);
            }
            code
        }
        TransportEvent::Error(err) => {
            let _ = ui_tx.send(TerminalByteEvent::Error(err)).await;
            if let Some(cb) = &callbacks.on_status_changed {
                cb(session_id.to_string(), TermSessionStatus::Error);
            }
            None
        }
    }
}

pub(super) fn now_millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn server_stats_warmup_and_shared_cache_dedup_within_ttl() {
    assert_eq!(SERVER_STATS_INITIAL_WARMUP_MS, 2000);
    let cache = SharedServerStatsCache::new();
    let sample = netcatty_terminal::backend::ServerStats { cpu_percent: 42.5, ..Default::default() };
    cache.store("ssh-sess-1".into(), sample);
    assert_eq!(cache.get_fresh("ssh-sess-1", Duration::from_secs(2)).map(|s| s.cpu_percent), Some(42.5));
    assert!(cache.get_fresh("ssh-sess-1", Duration::ZERO).is_none());
    assert!(cache.get_fresh("ssh-sess-other", Duration::from_secs(2)).is_none());
}


