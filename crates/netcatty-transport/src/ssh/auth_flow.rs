use super::*;

pub(super) fn tcp_connect_error_text(addr: &str, err: &io::Error) -> String {
    if err.kind() == io::ErrorKind::ConnectionRefused {
        format!("connect ECONNREFUSED {addr}")
    } else {
        format!("TCP connect failed to {addr}: {err}")
    }
}

// A ProxyCommand stream can accept our client identification before it
// connects. Start the SSH ready budget only when the command returns data.
pub(super) struct RoutedStream {
    pub stream: BoxedStream,
    pub command_ready: Option<tokio::sync::oneshot::Receiver<tokio::time::Instant>>,
}

impl RoutedStream {
    pub fn connected(stream: BoxedStream) -> Self {
        Self { stream, command_ready: None }
    }
}

pub(super) async fn dial_base_stream(config: &SshConnectConfig, proxy: Option<&ProxyConfig>, events: &async_channel::Sender<TransportEvent>, hop: u32, total: u32) -> Result<RoutedStream, TransportError> {
    let events=events.clone();
    let name=route_label(config,hop,total);
    let addr=format_chain_hop_address(&config.hostname,config.port);
    let ready=move||emit_connection_progress(&events,hop,total,&name,&addr,ConnectionStage::TcpConnected,None);
    let timeout = Duration::from_secs(config.connect_timeout_secs.max(1));
    if let Some(proxy) = proxy {
        match proxy.kind {
            ProxyKind::OpenVpn => {
                let stream = crate::openvpn::connect(proxy, &config.hostname, config.port, timeout).await?;
                ready();
                return Ok(RoutedStream::connected(Box::new(stream)));
            }
            ProxyKind::Http => {
                let s =
                    connect_via_http_proxy(proxy, &config.hostname, config.port, timeout).await?;
                ready();
                return Ok(RoutedStream::connected(Box::new(s)));
            }
            ProxyKind::Socks5 => {
                let s =
                    connect_via_socks5_proxy(proxy, &config.hostname, config.port, timeout).await?;
                ready();
                return Ok(RoutedStream::connected(Box::new(s)));
            }
            ProxyKind::Command => {
                let (signal, connected) = tokio::sync::oneshot::channel();
                let stream = crate::ssh_proxy_command::open(
                    proxy.command.as_deref().unwrap_or_default(),
                    &config.hostname,
                    config.port,
                    timeout,
                    move || {
                        let _ = signal.send(tokio::time::Instant::now());
                        ready();
                    },
                )?;
                return Ok(RoutedStream { stream, command_ready: Some(connected) });
            }
        }
    }

    let addr = format_chain_hop_address(&config.hostname, config.port);
    let stream = tokio::time::timeout(timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| TransportError::Timeout(format!("TCP connect timeout to {addr}")))?
        .map_err(|e| TransportError::Connect(tcp_connect_error_text(&addr, &e)))?;
    let _ = stream.set_nodelay(true);
    ready();
    Ok(RoutedStream::connected(Box::new(stream)))
}

// ---------------------------------------------------------------------------
// SSH Authentication Engine
// ---------------------------------------------------------------------------

mod factors;
pub(super) use factors::NextAuthFactor;

pub(super) async fn authenticate_session<'a>(
    handle: &mut Handle<NetcattySshHandler>,
    config: &'a SshConnectConfig,
    events_tx: &async_channel::Sender<TransportEvent>,
    hop_num: u32,
    total_hops: u32,
    hop_label: &str,
    hop_addr: &str,
    attempt: &mut super::connect::LoginAttempt,
    auth_banner:&RwLock<String>,
    challenge_io: &auth_io::AuthIo,
) -> Result<Cow<'a, SshConnectConfig>, TransportError> {
    let mut interactive_config = None;
    let allow_login_retry = attempt.interactive;
    let mut rejected_credentials = attempt.retrying;
    let mut lost_keyboard = false;
    let mut plan = if attempt.retrying {
        vec![AuthStep::KeyboardInteractive]
    } else {
        host_key::session_auth_plan(config).await
    };
    if allow_login_retry && !plan.contains(&AuthStep::InteractivePasswordPrompt) {
        plan.push(AuthStep::InteractivePasswordPrompt);
    }
    let mut last_error: Option<String> = None;

    let mut factor = NextAuthFactor::default();
    // Log the request, not the vault label or an inferred reason for rejection.
    let key_attempt = |source: &str, algorithm: Algorithm| {
        if !matches!(algorithm, Algorithm::Other(_)) {
            emit_connection_progress(
                events_tx, hop_num, total_hops, hop_label, hop_addr,
                ConnectionStage::AuthAttempt,
                Some(format!("{source} publickey ({algorithm})")),
            );
        }
    };
    // RFC 4252: probe `"none"` first to support passwordless embedded devices and
    // observe server-advertised authentication methods (`11b2-196`).
    emit_connection_progress(
        events_tx,
        hop_num,
        total_hops,
        hop_label,
        hop_addr,
        ConnectionStage::AuthAttempt,
        Some("none (no credentials)".to_string()),
    );
    if let Ok(none_res) = handle.authenticate_none(config.username.clone()).await {
        if factor.observe(&none_res) {
            return Ok(Cow::Borrowed(config));
        }
    }
    emit_connection_progress(
        events_tx,
        hop_num,
        total_hops,
        hop_label,
        hop_addr,
        ConnectionStage::AuthAttempt,
        Some("none (no credentials) rejected".to_string()),
    );
    for step in plan {
        if !factor.permits(&step) {
            continue;
        }
        match step {
            AuthStep::ConfiguredKey(idx) => {
                if let Some(key_mat) = config.keys.get(idx) {
                    emit_connection_progress(
                        events_tx,
                        hop_num,
                        total_hops,
                        hop_label,
                        hop_addr,
                        ConnectionStage::AuthAttempt,
                        Some("publickey".to_string()),
                    );
                    match try_auth_key_material(
                        handle,
                        config,
                        &config.username,
                        key_mat,
                        events_tx,
                        &mut factor,
                        |alg| key_attempt("configured", alg),
                    )
                    .await
                    {
                        Ok(true) => return Ok(Cow::Borrowed(config)),
                        Ok(false) if factor.accepted => {}
                        Ok(false) => {
                            rejected_credentials = true;
                            let detail = "publickey rejected".to_string();
                            emit_connection_progress(
                                events_tx,
                                hop_num,
                                total_hops,
                                hop_label,
                                hop_addr,
                                ConnectionStage::AuthAttempt,
                                Some(detail.clone()),
                            );
                            last_error = Some(AUTH_ALL_METHODS_FAILED.into());
                        }
                        Err(TransportError::Cancelled) => return Err(TransportError::Cancelled),
                        Err(err) => {
                            last_error = Some(err.to_string());
                        }
                    }
                }
            }
            AuthStep::DefaultDiskKey(path) => {
                emit_connection_progress(
                    events_tx,
                    hop_num,
                    total_hops,
                    hop_label,
                    hop_addr,
                    ConnectionStage::AuthAttempt,
                    Some("publickey".to_string()),
                );
                let home_dir = dirs::home_dir().map(|p| p.to_string_lossy().into_owned());
                let cached_passphrase = config
                    .default_key_passphrases
                    .load(&path, home_dir.as_deref())
                    .map(str::to_owned);
                let key_mat = SshKeyMaterial {
                    key_id: None,
                    label: path.clone(),
                    private_key_pem: None,
                    private_key_path: Some(path.into()),
                    certificate_openssh: None,
                    passphrase: cached_passphrase,
                };
                match try_auth_key_material(
                    handle,
                    config,
                    &config.username,
                    &key_mat,
                    events_tx,
                    &mut factor,
                    |alg| key_attempt("default file", alg),
                )
                .await
                {
                    Ok(true) => return Ok(Cow::Borrowed(config)),
                    Err(TransportError::Cancelled) => return Err(TransportError::Cancelled),
                    _ => {}
                }
            }
            AuthStep::SavedPassword => {
                if let Some(ref pw) = config.password {
                    emit_connection_progress(
                        events_tx,
                        hop_num,
                        total_hops,
                        hop_label,
                        hop_addr,
                        ConnectionStage::AuthAttempt,
                        Some("password".to_string()),
                    );
                    let res = handle
                        .authenticate_password(config.username.clone(), pw.clone())
                        .await
                        .map_err(|e| TransportError::Auth(e.to_string()))?;
                    lost_keyboard = factor.lost_keyboard_after_password(&res);
                    if factor.observe_password(&res) {
                        return Ok(Cow::Borrowed(config));
                    }
                    if !factor.accepted {
                        emit_connection_progress(
                            events_tx,
                            hop_num,
                            total_hops,
                            hop_label,
                            hop_addr,
                            ConnectionStage::AuthAttempt,
                            Some("password rejected".to_string()),
                        );
                        rejected_credentials = true;
                        last_error = Some("saved password rejected".into());
                    }
                }
            }
            AuthStep::KeyboardInteractive => {
                emit_connection_progress(
                    events_tx,
                    hop_num,
                    total_hops,
                    hop_label,
                    hop_addr,
                    ConnectionStage::AuthAttempt,
                    Some("keyboard-interactive".to_string()),
                );
                match try_auth_keyboard_interactive(handle, config, events_tx, &mut factor, auth_banner, challenge_io, |message|{emit_connection_progress(events_tx,hop_num,total_hops,hop_label,hop_addr,ConnectionStage::AuthAttempt,Some(message.into()));})
                    .await
                {
                    Ok(true) => return Ok(Cow::Borrowed(config)),
                    Ok(false) if factor.accepted => {}
                    Ok(false) => {
                        emit_connection_progress(
                            events_tx,
                            hop_num,
                            total_hops,
                            hop_label,
                            hop_addr,
                            ConnectionStage::AuthAttempt,
                            Some("keyboard-interactive rejected".to_string()),
                        );
                        last_error = Some("keyboard-interactive authentication failed".into());
                    }
                    // EOF during a challenge ends the transport, not just this method.
                    Err(e @ TransportError::Connect(_)) => return Err(e),
                    Err(TransportError::Cancelled) => return Err(TransportError::Cancelled),
                    Err(e) => {
                        last_error = Some(e.to_string());
                    }
                }
            }
            AuthStep::SshAgent => {
                emit_connection_progress(
                    events_tx,
                    hop_num,
                    total_hops,
                    hop_label,
                    hop_addr,
                    ConnectionStage::AuthAttempt,
                    Some("agent".to_string()),
                );
                match try_auth_ssh_agent(handle, config, events_tx, &mut factor, |alg| key_attempt("agent", alg)).await {
                    Ok(true) => return Ok(Cow::Borrowed(config)),
                    Ok(false) => {
                        last_error = Some(
                            "SSH agent authentication failed".into(),
                        );
                    }
                    Err(TransportError::Cancelled) => return Err(TransportError::Cancelled),
                    Err(e) => {
                        last_error = Some(e.to_string());
                    }
                }
            }
            AuthStep::InteractivePasswordPrompt if allow_login_retry && lost_keyboard
                && !attempt.retrying && !factor.accepted && !handle.is_closed() => {
                // All other automatic methods have been exhausted. Do not
                // treat ordinary rejection, cancellation or EOF as a retry.
                attempt.request_retry = true;
                return Err(TransportError::Auth(AUTH_ALL_METHODS_FAILED.into()));
            }
            AuthStep::InteractivePasswordPrompt => loop {
                // Forwarding and SFTP can only answer this prompt with a password.
                // Recheck after each rejection. Terminal login can also switch key or user.
                if !allow_login_retry && !factor.permits(&AuthStep::SavedPassword) {
                    break;
                }
                emit_connection_progress(
                    events_tx,
                    hop_num,
                    total_hops,
                    hop_label,
                    hop_addr,
                    ConnectionStage::AuthAttempt,
                    Some("waiting for user input...".to_string()),
                );
                let (tx, rx) = async_channel::bounded(1);
                if events_tx
                    .send(TransportEvent::Prompt(AuthPrompt::Password {
                        reason: if rejected_credentials { netcatty_domain::ssh_login::LoginPromptReason::Rejected }
                            else { netcatty_domain::ssh_login::LoginPromptReason::Missing },
                        prompt: format!("Password for {}@{}:", config.username, config.hostname),
                        hostname: config.hostname.clone(),
                        port: config.port,
                        username: interactive_config
                            .as_ref()
                            .map(|config: &SshConnectConfig| config.username.clone())
                            .unwrap_or_else(|| config.username.clone()),
                        respond: tx,
                    }))
                    .await
                    .is_ok()
                {
                    if let Ok(Some(pw)) = rx.recv().await {
                        emit_connection_progress(
                            events_tx,
                            hop_num,
                            total_hops,
                            hop_label,
                            hop_addr,
                            ConnectionStage::AuthAttempt,
                            Some("user responded".to_string()),
                        );
                        let mut active = config.clone();
                        active.set_login(&pw);
                        let accepted = match pw.credential {
                            netcatty_domain::ssh_login::LoginCredential::Password(password) => {
                                active.password = Some(password.clone());
                                let result = handle
                                    .authenticate_password(active.username.clone(), password)
                                    .await
                                    .map_err(|e| TransportError::Auth(e.to_string()))?;
                                factor.observe_password(&result)
                            }
                            netcatty_domain::ssh_login::LoginCredential::Key(key) => {
                                active.password = None;
                                let material = SshKeyMaterial::from(*key);
                                try_auth_key_material(
                                    handle,
                                    &active,
                                    &active.username,
                                    &material,
                                    events_tx,
                                    &mut factor,
                                    |alg| key_attempt("interactive", alg),
                                )
                                .await?
                            }
                        };
                        if accepted {
                            return Ok(Cow::Owned(active));
                        }
                        if !factor.accepted {
                            emit_connection_progress(
                                events_tx,
                                hop_num,
                                total_hops,
                                hop_label,
                                hop_addr,
                                ConnectionStage::AuthAttempt,
                                Some("provided credentials rejected".to_string()),
                            );
                            rejected_credentials = true;
                            last_error = Some("provided credentials rejected".into());
                        }
                        interactive_config = Some(active);
                        if factor.accepted {
                            break;
                        }
                        if handle.is_closed() {
                            return Err(TransportError::Auth(
                                "SSH server closed the login connection".into(),
                            ));
                        }
                    } else {
                        return Err(TransportError::Cancelled);
                    }
                } else {
                    return Err(TransportError::Cancelled);
                }
            },
        }
        if factor.accepted {
            let active_cfg = interactive_config.as_ref().unwrap_or(config);
            if factor.keyboard {
                emit_connection_progress(
                    events_tx,
                    hop_num,
                    total_hops,
                    hop_label,
                    hop_addr,
                    ConnectionStage::AuthAttempt,
                    Some(
                        "First factor accepted; waiting for keyboard-interactive authentication"
                            .into(),
                    ),
                );
                if try_auth_keyboard_interactive(
                    handle,
                    active_cfg,
                    events_tx,
                    &mut factor,
                    auth_banner,
                    challenge_io,
                    |message| {
                        emit_connection_progress(
                            events_tx,
                            hop_num,
                            total_hops,
                            hop_label,
                            hop_addr,
                            ConnectionStage::AuthAttempt,
                            Some(message.into()),
                        )
                    },
                )
                .await?
                {
                    return Ok(interactive_config
                        .map(Cow::Owned)
                        .unwrap_or(Cow::Borrowed(config)));
                }
            }
            if factor.password {
                // KI-first redial omits the automatic password method even
                // if the server asks for another factor after accepting KI.
                if let Some(pw) = active_cfg.password.as_ref().filter(|_| !attempt.retrying) {
                    emit_connection_progress(
                        events_tx,
                        hop_num,
                        total_hops,
                        hop_label,
                        hop_addr,
                        ConnectionStage::AuthAttempt,
                        Some("First factor accepted; verifying password".into()),
                    );
                    let res = handle
                        .authenticate_password(active_cfg.username.clone(), pw.clone())
                        .await
                        .map_err(|e| TransportError::Auth(e.to_string()))?;
                    if factor.observe_password(&res) {
                        return Ok(interactive_config
                            .map(Cow::Owned)
                            .unwrap_or(Cow::Borrowed(config)));
                    }
                }
                if allow_login_retry && !handle.is_closed() {
                    let (tx, rx) = async_channel::bounded(1);
                    if events_tx
                        .send(TransportEvent::Prompt(AuthPrompt::Password {
                            reason: netcatty_domain::ssh_login::LoginPromptReason::Missing,
                            prompt: format!(
                                "Password for {}@{}:",
                                active_cfg.username, active_cfg.hostname
                            ),
                            hostname: active_cfg.hostname.clone(),
                            port: active_cfg.port,
                            username: active_cfg.username.clone(),
                            respond: tx,
                        }))
                        .await
                        .is_ok()
                    {
                        if let Ok(Some(login)) = rx.recv().await {
                            if let netcatty_domain::ssh_login::LoginCredential::Password(pw) =
                                login.credential
                            {
                                let res = handle
                                    .authenticate_password(active_cfg.username.clone(), pw)
                                    .await
                                    .map_err(|e| TransportError::Auth(e.to_string()))?;
                                if factor.observe_password(&res) {
                                    return Ok(interactive_config
                                        .map(Cow::Owned)
                                        .unwrap_or(Cow::Borrowed(config)));
                                }
                            }
                        } else {
                            return Err(TransportError::Cancelled);
                        }
                    }
                }
            }
            if factor.publickey {
                for key_mat in &active_cfg.keys {
                    if try_auth_key_material(
                        handle,
                        active_cfg,
                        &active_cfg.username,
                        key_mat,
                        events_tx,
                        &mut factor,
                        |alg| key_attempt("additional factor", alg),
                    )
                    .await?
                    {
                        return Ok(interactive_config
                            .map(Cow::Owned)
                            .unwrap_or(Cow::Borrowed(config)));
                    }
                }
                if active_cfg.use_ssh_agent
                    && try_auth_ssh_agent(handle, active_cfg, events_tx, &mut factor, |alg| key_attempt("agent", alg)).await?
                {
                    return Ok(interactive_config
                        .map(Cow::Owned)
                        .unwrap_or(Cow::Borrowed(config)));
                }
            }
            return Err(TransportError::Auth(
                "Additional authentication was rejected".into(),
            ));
        }
    }

    Err(TransportError::Auth(last_error.unwrap_or_else(|| {
        format!(
            "all authentication methods failed for {}@{}",
            config.username, config.hostname
        )
    })))
}

pub(super) async fn try_auth_key_material(
    handle: &mut Handle<NetcattySshHandler>,
    config: &SshConnectConfig,
    username: &str,
    key_mat: &SshKeyMaterial,
    events_tx: &async_channel::Sender<TransportEvent>,
    factor: &mut NextAuthFactor,
    on_attempt: impl FnOnce(Algorithm),
) -> Result<bool, TransportError> {
    let pem_text = if let Some(ref pem) = key_mat.private_key_pem {
        Zeroizing::new(pem.clone())
    } else if let Some(ref path) = key_mat.private_key_path {
        let resolved = agent_socket::identity_path(path, &config.hostname, config.port, username)
            .ok_or_else(|| TransportError::Auth("Invalid SSH identity file path".into()))?;
        let content = tokio::fs::read_to_string(resolved).await.map_err(|e| {
            TransportError::Auth(format!("failed to read private key '{}': {e}", path.display()))
        })?;
        Zeroizing::new(content)
    } else {
        return Ok(false);
    };

    let decode_with_ppk_support = |raw: &str, passphrase: Option<&str>| -> Result<russh::keys::PrivateKey, TransportError> {
        let (normalized_pem, effective_pass) =
            match ppk_converter::normalize_private_key_for_ssh(raw, passphrase) {
                Ok(pair) => pair,
                Err(ppk_converter::PrivateKeyNormalizeError::Passphrase(msg)) => {
                    let code = if ppk_converter::is_ppk_private_key(raw) {
                        "ERR_PPK_PASSPHRASE"
                    } else {
                        "ERR_PRIVATE_KEY_PASSPHRASE"
                    };
                    return Err(TransportError::Auth(format!("{code}: {msg}")));
                }
                Err(ppk_converter::PrivateKeyNormalizeError::Unsupported(msg)) => {
                    return Err(TransportError::Auth(format!(
                        "ERR_PRIVATE_KEY_UNSUPPORTED: {msg}"
                    )));
                }
                Err(ppk_converter::PrivateKeyNormalizeError::Invalid(msg)) => {
                    return Err(TransportError::Auth(format!("ERR_PRIVATE_KEY_INVALID: {msg}")));
                }
            };
        decode_secret_key(&normalized_pem, effective_pass.as_deref()).map_err(|e| {
            use russh::keys::Error as KeyError;
            let retry = match &e {
                KeyError::KeyIsEncrypted
                | KeyError::Pkcs8(pkcs8::Error::EncryptedPrivateKey(
                    pkcs8::pkcs5::Error::DecryptFailed,
                )) => true,
                // Crypto alone is ambiguous. Confirm that the OpenSSH container
                // actually needs a password before purging a saved credential.
                KeyError::SshKey(ssh_key::Error::Crypto) if effective_pass.is_some() => {
                    matches!(decode_secret_key(&normalized_pem, None), Err(KeyError::KeyIsEncrypted))
                }
                _ => false,
            };
            if retry {
                return TransportError::Auth(format!("ERR_PRIVATE_KEY_PASSPHRASE: {e}"));
            }
            TransportError::Auth(format!("failed to decode private key '{}': {e}", key_mat.label))
        })
    };

    // Key labels and paths are user input and can contain words like "encrypted".
    let is_passphrase_error = |err: &TransportError| {
        matches!(err, TransportError::Auth(msg)
            if msg.starts_with("ERR_PPK_PASSPHRASE:") || msg.starts_with("ERR_PRIVATE_KEY_PASSPHRASE:"))
    };

    let key = match decode_with_ppk_support(&pem_text, key_mat.passphrase.as_deref()) {
        Ok(k) => k,
        Err(mut last_err) => {
            if !is_passphrase_error(&last_err) {
                return Err(last_err);
            }
            // If we attempted a cached/saved passphrase and it failed to decrypt,
            // tell the vault/default-key store to purge the stale secret (SSH-05).
            if key_mat.passphrase.is_some() {
                let _ = events_tx
                    .send(TransportEvent::PassphraseOutcome(
                        PassphraseOutcome::Purge {
                            key_id: key_mat.key_id.clone(),
                            key_path: key_mat
                                .private_key_path
                                .as_ref()
                                .map(|p| p.to_string_lossy().into_owned()),
                        },
                    ))
                    .await;
            }
            // Retry passphrase prompt loop until unlocked or user cancels (`11b2-175`, `11b2-176`).
            let mut unlocked = None;
            for _attempt in 0..5 {
                let (tx, rx) = async_channel::bounded(1);
                if events_tx
                    .send(TransportEvent::Prompt(AuthPrompt::Passphrase {
                        key_label: key_mat.label.clone(),
                        respond: tx,
                    }))
                    .await
                    .is_err()
                {
                    return Err(last_err);
                }
                let (pass, remember) = rx
                    .recv()
                    .await
                    .ok()
                    .flatten()
                    .ok_or(TransportError::Cancelled)?;
                match decode_with_ppk_support(&pem_text, Some(pass.as_str())) {
                    Ok(k) => {
                        if remember {
                            let _ = events_tx
                                .send(TransportEvent::PassphraseOutcome(
                                    PassphraseOutcome::Remember {
                                        key_id: key_mat.key_id.clone(),
                                        key_path: key_mat
                                            .private_key_path
                                            .as_ref()
                                            .map(|p| p.to_string_lossy().into_owned()),
                                        passphrase: pass,
                                    },
                                ))
                                .await;
                        }
                        unlocked = Some(k);
                        break;
                    }
                    Err(err) if is_passphrase_error(&err) => {
                        last_err = err;
                        continue;
                    }
                    Err(err) => return Err(err),
                }
            }
            match unlocked {
                Some(k) => k,
                None => return Err(last_err),
            }
        }
    };

    // FIDO2 `sk-*` private keys are hardware key handles and cannot be signed locally by `russh`.
    // Route them through the FIDO2 agent / owned ssh-agent + askpass signing chain (`11b2.2`).
    if fido::is_sk_algorithm(&key.algorithm()) || fido::is_sk_private_key_pem(&pem_text) {
        let cert = match key_mat.certificate_openssh {
            Some(ref cert_text) => Some(
                ssh_key::Certificate::from_openssh(cert_text)
                    .map_err(|e| TransportError::Auth(format!("invalid OpenSSH certificate: {e}")))?,
            ),
            None => None,
        };
        return fido::try_auth_sk_key_material(
            handle,
            config,
            username,
            key_mat,
            &pem_text,
            key.public_key(),
            cert,
            events_tx,
            factor,
        )
        .await;
    }

    let hash_alg = if key.algorithm().is_rsa() {
        handle
            .best_supported_rsa_hash()
            .await
            .ok()
            .flatten()
            .flatten()
            .or(Some(HashAlg::Sha256))
    } else {
        None
    };

    // OpenSSH certificate auth when a certificate is attached
    if let Some(ref cert_text) = key_mat.certificate_openssh {
        let cert = ssh_key::Certificate::from_openssh(cert_text)
            .map_err(|e| TransportError::Auth(format!("invalid OpenSSH certificate: {e}")))?;
        let res = handle
            .authenticate_openssh_cert(username.to_string(), Arc::new(key), cert)
            .await
            .map_err(|e| TransportError::Auth(e.to_string()))?;
        return Ok(factor.observe(&res));
    }

    let key_with_hash = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
    on_attempt(key_with_hash.algorithm());
    let res = handle
        .authenticate_publickey(username.to_string(), key_with_hash)
        .await
        .map_err(|e| TransportError::Auth(e.to_string()))?;
    Ok(factor.observe(&res))
}

pub(super) fn allows_saved_keyboard_password(
    prompts: &[(String, bool)],
    name: &str,
    instructions: &str,
) -> bool {
    static SECONDARY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)one[\s-]?time|\botp\b|verification|passcode|\btoken\b|2fa|two[\s-]?factor|multi[\s-]?factor|\bmfa\b|second\s+factor|(?:secondary|second|additional)(?:\s+\w+){0,3}\s+passw|re[-\s]?enter\s+passw|confirm\s+passw|\bedr\b|duo|动态|一次性|验证码|验证信息|令牌|双因素|多因素|短信验证|手机验证|二次|安全密码|挑战码").unwrap()
    });
    static PASSWORD: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)passw(or)?d|密\s*码|口\s*令").unwrap());
    matches!(prompts,[(text,false)] if PASSWORD.is_match(text) && !SECONDARY.is_match(&format!("{name}\n{instructions}\n{text}")))
}
pub(super) async fn try_auth_keyboard_interactive(
    handle: &mut Handle<NetcattySshHandler>,
    config: &SshConnectConfig,
    events_tx: &async_channel::Sender<TransportEvent>,
    factor: &mut NextAuthFactor,
    auth_banner:&RwLock<String>,
    challenge_io: &auth_io::AuthIo,
    progress:impl Fn(&'static str),
) -> Result<bool, TransportError> {
    use netcatty_domain::totp::{ManualTotp, TotpAutoSubmitDecision, TotpEngine};
    let mut resp = handle
        .authenticate_keyboard_interactive_start(config.username.clone(), None::<String>)
        .await
        .map_err(|e| TransportError::Auth(e.to_string()))?;

    let mut used_saved_pw = factor.skip_keyboard_password();

    for _round in 0..8 {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success,
            } => {
                if factor.observe_ki_failure(&remaining_methods, partial_success) {
                    if factor.keyboard {
                        used_saved_pw = true;
                        progress("First factor accepted; starting next keyboard-interactive factor");
                        resp = handle
                            .authenticate_keyboard_interactive_start(
                                config.username.clone(),
                                None::<String>,
                            )
                            .await
                            .map_err(|e| TransportError::Auth(e.to_string()))?;
                        continue;
                    }
                }
                return Ok(false);
            }
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                if prompts.is_empty() {
                    resp = handle
                        .authenticate_keyboard_interactive_respond(Vec::new())
                        .await
                        .map_err(|e| TransportError::Auth(e.to_string()))?;
                    continue;
                }

                let pairs: Vec<_> = prompts.iter().map(|p| (p.prompt.clone(), p.echo)).collect();
                let texts: Vec<_> = pairs.iter().map(|p| p.0.as_str()).collect();
                let uri = config.totp_secret.as_deref().unwrap_or("");
                let login_password = !used_saved_pw
                    && allows_saved_keyboard_password(&pairs, &name, &instructions);
                let auto_pw = login_password
                    .then(|| config.password.clone())
                    .flatten()
                    .filter(|s| !s.is_empty());
                let plan = if factor.totp_auto_blocked || auto_pw.is_some() {
                    TotpAutoSubmitDecision::Skip
                } else {
                    TotpEngine::plan_auto_submit(
                        uri,
                        &texts,
                        &name,
                        &instructions,
                        config.totp_prompt_pattern.as_deref(),
                        config.totp_auto_submit,
                        chrono::Utc::now().timestamp_millis().max(0) as u64,
                    )
                };
                let answers = if let Some(password) = auto_pw {
                    used_saved_pw = true;
                    progress("using saved password");
                    vec![password]
                } else if let TotpAutoSubmitDecision::Submit(plan) = plan {
                    factor.totp_auto_blocked = true;
                    progress("using authenticator code");
                    if plan.delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(plan.delay_ms)).await;
                    }
                    vec![plan.code]
                } else {
                    // A manual challenge may already include a code. Only a first
                    // login password can safely precede automatic TOTP without
                    // inspecting the user's answers.
                    factor.totp_auto_blocked |= !login_password
                        || matches!(plan, TotpAutoSubmitDecision::Fail);
                    // Multi-field login forms are never auto-submitted. The UI
                    // can still offer the password field before a factor is used.
                    let allow_login_password = login_password || (!used_saved_pw && pairs.len() > 1);
                    used_saved_pw |= allow_login_password;
                    let (tx, rx) = async_channel::bounded(1);
                    let instructions=if instructions.is_empty(){
                        let banner=auth_banner.read();
                        if !banner.is_empty(){banner.clone()}else if pairs.len()==1 && pairs[0].0.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase().contains("secondary authentication password"){
                            "为保障主机安全，请输入二次认证密码，如有疑问，请联系xxx，电话xxx。".into()
                        }else{instructions}
                    }else{instructions};
                    progress("waiting for user input...");
                    let prompt = AuthPrompt::KeyboardInteractive {
                        name,
                        instructions,
                        prompts: pairs,
                        allow_login_password,
                        totp_suggestion: ManualTotp::from_input(uri),
                        respond: tx,
                    };
                    events_tx
                        .send(TransportEvent::Prompt(prompt))
                        .await
                        .map_err(|_| TransportError::Cancelled)?;
                    let reply = tokio::select! {
                        biased;
                        _ = challenge_io.closed_during_challenge() => {
                            // EOF is conclusive. Wake the protocol reader without providing
                            // any credential, so it can deliver a buffered disconnect reason.
                            let _ = handle.authenticate_keyboard_interactive_respond(Vec::new()).await;
                            return Err(TransportError::Connect("SSH server disconnected during authentication".into()));
                        }
                        reply = rx.recv() => reply,
                    };
                    let answer=reply.ok()
                        .flatten()
                        .ok_or(TransportError::Cancelled)?;
                    progress("user responded");
                    answer
                };

                resp = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| TransportError::Auth(e.to_string()))?;
            }
        }
    }

    Ok(false)
}

pub(super) async fn try_auth_ssh_agent(
    handle: &mut Handle<NetcattySshHandler>,
    config: &SshConnectConfig,
    events_tx: &async_channel::Sender<TransportEvent>,
    factor:&mut NextAuthFactor,
    on_attempt: impl Fn(Algorithm),
) -> Result<bool, TransportError> {
    #[cfg(any(unix,windows))]
    {
        let username=&config.username;
        let Some(path)=agent_socket::resolve(config.identity_agent.as_deref(),&config.hostname,config.port,username,false).await else{return Ok(false);};
        let mut proxy = match fido::connect_fido_agent_proxy(
            &path,
            events_tx.clone(),
            config.hostname.clone(),
            None,
            fido::DEFAULT_FIDO_TOUCH_TIMEOUT,
        )
        .await
        {
            Ok(p) => p,
            Err(_) => return Ok(false),
        };
        let identities = proxy
            .client_mut()
            .request_identities()
            .await
            .map_err(|e| TransportError::Auth(format!("SSH agent list failed: {e}")))?;
        #[cfg(target_os = "macos")]
        let identities = if agent_selection::load_keychain_identities(config, &path, &identities).await {
            proxy.client_mut().request_identities().await.unwrap_or(identities)
        } else {
            identities
        };
        if identities.is_empty() {
            return Ok(false);
        }
        let rsa_hash = handle
            .best_supported_rsa_hash()
            .await
            .ok()
            .flatten()
            .flatten()
            .or(Some(HashAlg::Sha256));

        // Prioritize configured IdentityFile/vault identities ahead of unrelated agent keys,
        // and exclude unrelated keys when `identities_only` is enabled (`11b2-166`).
        let selected = agent_selection::selected_blobs(config).await;
        let mut preferred = Vec::new();
        let mut fallback = Vec::new();
        for identity in identities {
            if !selected.is_empty() && agent_selection::matches(&identity, &selected) {
                preferred.push(identity);
            } else if !config.identities_only {
                fallback.push(identity);
            }
        }
        let ordered_identities = preferred.into_iter().chain(fallback);
        let mut last_fido_error: Option<TransportError> = None;
        for identity in ordered_identities {
            let is_sk = fido::is_sk_identity(&identity);
            let comment = identity.comment().trim().to_string();
            let key_label = (!comment.is_empty()).then_some(comment);
            proxy.set_key_label(key_label);
            let pubkey = identity.public_key().into_owned();
            let hash_alg = if pubkey.algorithm().is_rsa() {
                rsa_hash
            } else {
                None
            };
            use russh::keys::agent::AgentIdentity;
            let res = match identity {
                AgentIdentity::PublicKey{..} => {
                    on_attempt(match pubkey.algorithm() {
                        Algorithm::Rsa { .. } => Algorithm::Rsa { hash: hash_alg },
                        other => other,
                    });
                    handle.authenticate_publickey_with(username, pubkey, hash_alg, proxy.client_mut()).await
                }
                AgentIdentity::Certificate{certificate,..} => handle.authenticate_certificate_with(username, certificate, hash_alg, proxy.client_mut()).await,
            };
            if let Some(fido_err) = proxy.take_error() {
                if matches!(fido_err, fido::FidoSignerError::Cancelled) {
                    return Err(TransportError::Cancelled);
                }
                let desync = fido_err.desynchronized_agent();
                if is_sk {
                    last_fido_error = Some(fido_err.into_transport_error());
                }
                if desync {
                    break;
                }
                continue;
            }
            if let Ok(result) = res {
                if factor.observe(&result) {return Ok(true);}
                if factor.accepted {return Ok(false);}
            }
        }
        if let Some(err) = last_fido_error {
            return Err(err);
        }
        Ok(false)
    }
    #[cfg(not(any(unix,windows)))]
    {
        let _ = (handle, config, events_tx, factor);
        Ok(false)
    }
}

// ---------------------------------------------------------------------------
// Interactive SSH TerminalTransport (Priority Ctrl+C + Distro + ServerStats)
// ---------------------------------------------------------------------------
