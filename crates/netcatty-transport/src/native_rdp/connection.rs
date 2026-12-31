use super::*;
use ironrdp_pdu::rdp::server_redirection::ServerRedirectionPdu;

pub(super) struct Connection {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(super) drive_peer: Option<[u8;32]>,
    cfg: RdpConfig,
    route: DesktopRoute,
    handover: redirection::Handover,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    pub(super) drives: Option<Arc<Mutex<rdpdr_jail::session::Session>>>,
}

pub(super) struct Active {
    pub session: ConnectionResult,
    pub pending: activation::Pending,
    pub framed: Framed,
    pub selected: u32,
    pub clip_rx: mpsc::UnboundedReceiver<ClipCommand>,
}

fn dynamic_channels(
    audio_enabled: bool,
    events: &async_channel::Sender<RemoteDesktopEvent>,
) -> ironrdp_dvc::DrdynvcClient {
    let mut dvc = ironrdp_dvc::DrdynvcClient::new()
        .with_dynamic_channel(ironrdp_displaycontrol::client::DisplayControlClient::new(|_| Ok(Vec::new())))
        .with_dynamic_channel(graphics::pipeline());
    if audio_enabled {
        // GNOME Remote Desktop sends formats on AUDIO_PLAYBACK_DVC before falling back to RDPSND.
        dvc.attach_dynamic_channel(ironrdp_rdpsnd::client::RdpsndDvc::new(Box::new(
            audio::AudioHandler::new(events.clone()),
        )));
    }
    dvc
}

impl Connection {
    pub(super) fn new(cfg: RdpConfig, route: DesktopRoute) -> Self {
        Self {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drive_peer: None,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            drives: (cfg.negotiate_drives || cfg.drive_profile.as_ref().is_some_and(|p|p.has_saved()))
                .then(|| Arc::new(Mutex::new(rdpdr_jail::session::Session::default()))),
            cfg,
            route,
            handover: Default::default(),
        }
    }

    pub(super) fn redirect(
        &mut self,
        pdu: ServerRedirectionPdu,
        selected: u32,
    ) -> Result<(), TransportError> {
        self.handover.follow(&mut self.cfg, &self.route, pdu, selected)?;
        // A handover must never inherit the previous peer's directory handles.
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            self.drives = None;
            self.drive_peer = None;
        }
        Ok(())
    }

    pub(super) async fn activate(
        &mut self,
        events: &async_channel::Sender<RemoteDesktopEvent>,
        handshake: &async_channel::Sender<RemoteDesktopEvent>,
        interactive: bool,
    ) -> Result<Active, TransportError> {
        let mut auto_retry_krsa = false;
        let mut use_windows_tls = self.cfg.windows_tls;
        loop {
            let cfg = &self.cfg;
            let route = &self.route;
            let timeout = Duration::from_secs(cfg.connect_timeout_secs.max(1));
            let (clip_tx, clip_rx) = mpsc::unbounded_channel();

            let modes = rdp_connection_modes(cfg.security, use_windows_tls)?;
            let mut last = String::new();
            let mut negotiated = None;
            let mut standard_only = false;
            for requested in modes {
                if standard_only && requested != RDP_PROTO_STANDARD {
                    continue;
                }
                let _ = handshake
                    .try_send(RemoteDesktopEvent::Stage("Negotiating RDP security".into()));
                let dial = std::time::Instant::now();
                let (stream, addr) =
                    tokio::time::timeout(timeout, route.open(&cfg.hostname, cfg.port))
                        .await
                        .map_err(|_| TransportError::Timeout("RDP connection".into()))??;
                let dial_latency = dial.elapsed();
                let mut framed = TokioFramed::new(stream);
                let dvc = dynamic_channels(cfg.audio_enabled, &events);
                let mut config = settings(cfg, requested);
                let info = cfg
                    .load_balance_info
                    .as_deref()
                    .map(|s| s.trim_end_matches(['\r', '\n']))
                    .filter(|s| !s.is_empty());
                let token = info
                    .and_then(|s| {
                        s.strip_prefix("Cookie: msts=")
                            .or_else(|| s.strip_prefix("msts="))
                    })
                    .filter(|s| !s.is_empty());
                if let Some(token) = token {
                    config.request_data = Some(ironrdp_pdu::nego::NegoRequestData::routing_token(
                        token.into(),
                    ));
                }
                let mut connector = ClientConnector::new(config, addr)
                    .with_static_channel(dvc)
                    .with_static_channel(CliprdrClient::new(Box::new(TextClipboard::new(
                        clip_tx.clone(),
                        events.clone(),
                    ))));
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                if let Some(state) = &self.drives {
                    connector = connector.with_static_channel(rdpdr_jail::session::DriveChannel(
                        ironrdp_rdpdr::Rdpdr::new(
                            Box::new(rdpdr_jail::session::Backend(state.clone())),
                            "Netcatty".into(),
                        )
                        .with_drives(None),
                    ));
                }
                if cfg.audio_enabled {
                    connector = connector.with_static_channel(ironrdp_rdpsnd::client::Rdpsnd::new(
                        Box::new(audio::AudioHandler::new(events.clone())),
                    ));
                }
                if let Some(info) = info.filter(|_| token.is_none()) {
                    connector = connector.with_load_balance_info(info.to_owned());
                }
                connector = self.handover.configure(connector);
                let x224 = std::time::Instant::now();
                let begin = tokio::time::timeout(
                    timeout,
                    ironrdp_tokio::connect_begin(&mut framed, &mut connector),
                )
                .await
                .map_err(|_| TransportError::Timeout("RDP negotiation".into()))?;
                match begin {
                    Ok(upgrade) => {
                        let latency = if matches!(route, DesktopRoute::Direct) {dial_latency} else {x224.elapsed()};
                        negotiated = Some((framed, connector, upgrade, latency));
                        break;
                    }
                    Err(e) => {
                        // An unexpected selection is not a negotiation failure. Keep the
                        // existing fail-closed behavior even when the profile is automatic.
                        if matches!(e.kind(), ironrdp_connector::ConnectorErrorKind::Reason(reason)
                            if reason.starts_with("client advertised ")
                                && reason.ends_with(", but server selected STANDARD_RDP_SECURITY"))
                        {
                            return Err(TransportError::Protocol(
                                "Server requires Standard RDP instead of TLS or NLA. Connection stopped before login. Select Standard RDP explicitly to use legacy encryption.".into(),
                            ));
                        }
                        let ironrdp_connector::ConnectorErrorKind::Negotiation(failure) = e.kind() else {
                            return Err(session_error(e));
                        };
                        standard_only = failure.code() == ironrdp_pdu::nego::FailureCode::SSL_NOT_ALLOWED_BY_SERVER;
                        last = e.to_string();
                    }
                }
            }
            let (plain, mut connector, upgrade, latency) =
                negotiated.ok_or_else(|| TransportError::Connect(last))?;
            let selected = match &connector.state {
                ClientConnectorState::EnhancedSecurityUpgrade { selected_protocol } => {
                    selected_protocol.bits()
                }
                _ => return Err(session_error("Missing RDP security negotiation")),
            };
            check_windows_tls_selection(use_windows_tls, selected)?;
            // Negotiation alone never authorizes sending a password via Standard
            // Security. Ask again on every reconnect and broker handover.
            if selected == RDP_PROTO_STANDARD && cfg.security != RdpSecurityMode::StandardRdp {
                if !interactive {
                    return Err(session_error("Standard RDP requires approval. Connection stopped before login."));
                }
                let (respond, answer) = async_channel::bounded(1);
                tokio::time::timeout(Duration::from_secs(60), async {
                    handshake.send(RemoteDesktopEvent::StandardSecurityPrompt {
                        hostname: cfg.hostname.clone(), port: cfg.port, respond,
                    }).await.map_err(|_| TransportError::Cancelled)?;
                    match answer.recv().await {
                        Ok(true) => Ok(()),
                        _ => Err(TransportError::Cancelled),
                    }
                }).await.map_err(|_| TransportError::Timeout("Standard RDP approval".into()))??;
            }
            let (tcp, remaining) = plain.into_inner();
            let (io, public_key): (Box<dyn Io>, Vec<u8>) = if selected == RDP_PROTO_STANDARD {
                (Box::new(tcp), Vec::new())
            } else {
                let _ = handshake.try_send(RemoteDesktopEvent::Stage("Establishing TLS".into()));
                let prefer_krsa = cfg.prefer_rsa_key_exchange || auto_retry_krsa;
                let (tls_io, cert_der, fingerprint_sha256): (Box<dyn Io>, Vec<u8>, String) =
                    if use_windows_tls {
                        #[cfg(not(windows))]
                        return Err(session_error("Windows TLS is unavailable"));
                        #[cfg(windows)]
                        {
                            let (stream, der) = tokio::time::timeout(
                                timeout, windows_tls::connect(tcp, &cfg.hostname),
                            )
                            .await
                            .map_err(|_| TransportError::Timeout("RDP TLS handshake".into()))??;
                            let fp = legacy_tls::format_sha256_fingerprint(&der);
                            (Box::new(stream), der, fp)
                        }
                    } else if cfg.allow_legacy_tls || prefer_krsa {
                        let stream = tokio::time::timeout(
                            timeout,
                            legacy_tls::connect_tls(
                                tcp,
                                &cfg.hostname,
                                legacy_tls::LegacyTlsOptions {
                                    allow_legacy_tls: cfg.allow_legacy_tls,
                                    prefer_rsa_key_exchange: prefer_krsa,
                                },
                            ),
                        )
                        .await
                        .map_err(|_| TransportError::Timeout("RDP TLS handshake".into()))??;
                        let cert_der = stream
                            .peer_cert_der()
                            .ok_or_else(|| session_error("Server supplied no RDP certificate"))?
                            .to_vec();
                        let fp = legacy_tls::format_sha256_fingerprint(&cert_der);
                        (Box::new(stream), cert_der, fp)
                    } else {
                        let captured = Arc::new(Mutex::new(None));
                        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
                            rustls::crypto::aws_lc_rs::default_provider(),
                        ))
                        .with_safe_default_protocol_versions()
                        .map_err(session_error)?
                        .dangerous()
                        .with_custom_certificate_verifier(Arc::new(RdpFingerprintVerifier {
                            captured_sha256: captured.clone(),
                        }))
                        .with_no_client_auth();
                        let server_name = legacy_tls::rustls_server_name(&cfg.hostname)?;
                        let tls_result = tokio::time::timeout(
                            timeout,
                            TlsConnector::from(Arc::new(tls)).connect(server_name, tcp),
                        )
                        .await
                        .map_err(|_| TransportError::Timeout("RDP TLS handshake".into()))?;
                        let stream = match tls_result {
                            Ok(stream) => stream,
                            Err(err) => {
                                if retry_windows_tls(selected, &err, captured.lock().is_some()) {
                                    use_windows_tls = true;
                                    let _ = handshake.try_send(RemoteDesktopEvent::Stage(
                                        WINDOWS_TLS_RETRY_STAGE.into(),
                                    ));
                                    continue;
                                }
                                let msg = err.to_string();
                                if !auto_retry_krsa
                                    && !cfg.prefer_rsa_key_exchange
                                    && is_rsa_key_exchange_retryable_error(&msg)
                                    && legacy_tls::is_available()
                                {
                                    auto_retry_krsa = true;
                                    let _ = handshake.try_send(RemoteDesktopEvent::Stage(
                                        "Retrying TLS with RSA key exchange".into(),
                                    ));
                                    continue;
                                }
                                return Err(session_error(err));
                            }
                        };
                        let cert_der = stream
                            .get_ref()
                            .1
                            .peer_certificates()
                            .and_then(|list| list.first())
                            .ok_or_else(|| session_error("Server supplied no RDP certificate"))?
                            .as_ref()
                            .to_vec();
                        let fp = captured
                            .lock()
                            .clone()
                            .map(|(_, fp)| fp)
                            .unwrap_or_else(|| legacy_tls::format_sha256_fingerprint(&cert_der));
                        (Box::new(stream), cert_der, fp)
                    };
                #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                if self.drives.is_some() && !cfg.accept_invalid_certs {
                    self.drive_peer = Some(Sha256::digest(&cert_der).into());
                }
                let approved = self.handover.trusts(&cert_der);
                let cert = Certificate::from_der(&cert_der).map_err(session_error)?;
                if !cfg.accept_invalid_certs && !approved {
                    if !interactive {
                        return Err(TransportError::HostKeyRejected(format!(
                            "RDP certificate requires approval ({fingerprint_sha256})"
                        )));
                    }
                    let (reply, answer) = async_channel::bounded(1);
                    handshake
                        .send(RemoteDesktopEvent::CertificatePrompt {
                            subject: cert.tbs_certificate.subject.to_string(),
                            fingerprint_sha256,
                            respond: reply,
                        })
                        .await
                        .map_err(|_| TransportError::Cancelled)?;
                    if !answer.recv().await.unwrap_or(false) {
                        return Err(TransportError::HostKeyRejected(
                            "RDP server certificate rejected".into(),
                        ));
                    }
                }
                (
                    tls_io,
                    cert.tbs_certificate
                        .subject_public_key_info
                        .subject_public_key
                        .raw_bytes()
                        .to_vec(),
                )
            };
            let _ = handshake.try_send(RemoteDesktopEvent::Stage(
                "Authenticating and activating desktop".into(),
            ));
            let upgraded = ironrdp_tokio::mark_as_upgraded(upgrade, &mut connector);
            let mut framed = TokioFramed::new_with_leftover(io, remaining);
            let (outcome, pending) = tokio::time::timeout(
                timeout,
                activation::finish(upgraded, connector, &mut framed, &cfg.hostname, public_key),
            )
            .await
            .map_err(|_| TransportError::Timeout("RDP logon and activation".into()))??;

            match outcome {
                ConnectionOutcome::Connected(session) => {
                    let direct = matches!(route,DesktopRoute::Direct).then(|| (cfg.hostname.clone(), cfg.port));
                    let (io, remaining) = framed.into_inner();
                    let security = telemetry::Security {
                        tls: selected != RDP_PROTO_STANDARD,
                        ssh_tunnel: matches!(route, DesktopRoute::Ssh(_)),
                    };
                    let measured: Box<dyn Io> = Box::new(telemetry::wrap(io, events, direct, latency, security, None));
                    let framed = TokioFramed::new_with_leftover(measured,remaining);
                    return Ok(Active {
                        session,
                        pending,
                        framed,
                        selected,
                        clip_rx,
                    })
                }
                ConnectionOutcome::Redirected(pdu) => {
                    self.redirect(*pdu, selected)?;
                    let _ = handshake.try_send(RemoteDesktopEvent::Stage(
                        "Following RDP server redirection".into(),
                    ));
                }
            }
        }
    }
}

// Credentials may already have been sent. Never re-enter protocol negotiation here.
pub(super) fn activation_error(err: ironrdp_connector::ConnectorError) -> TransportError {
    use ironrdp_connector::{sspi::credssp::NStatusCode, ConnectorErrorKind as Kind};

    let rejection = match err.kind() {
        Kind::AccessDenied => "RDP access denied",
        Kind::Credssp(error) => match error.nstatus {
            Some(NStatusCode::WRONG_PASSWORD) => "Incorrect RDP password",
            Some(NStatusCode::LOGON_FAILURE) => "RDP logon failed",
            _ => return session_error(err),
        },
        _ => return session_error(err),
    };
    TransportError::DesktopAuth(rejection.into())
}

pub(super) fn is_rsa_key_exchange_retryable_error(msg: &str) -> bool {
    legacy_tls::is_rsa_key_exchange_retryable_error(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp_connector::{
        sspi::credssp::{NStatusCode, TsRequest},
        ConnectorError, ConnectorErrorKind as Kind,
    };

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn grd_can_negotiate_audio_on_a_dynamic_channel() {
        use ironrdp_rdpsnd::pdu::{AudioFormat, ServerAudioFormatPdu, ServerAudioOutputPdu, Version, WaveFormat};
        use ironrdp_svc::SvcProcessor;

        let (tx, _rx) = async_channel::bounded(1);
        let mut dvc = dynamic_channels(true, &tx);
        // DYNVC_CREATE followed immediately by DYNVC_DATA on the same server-assigned ID.
        let create = b"\x10\x09AUDIO_PLAYBACK_DVC\0";
        dvc.process(create).unwrap();
        let mut data = vec![0x30, 9];
        let formats = ServerAudioOutputPdu::AudioFormat(ServerAudioFormatPdu {
            version: Version::V8,
            formats: vec![AudioFormat {
                format: WaveFormat::PCM,
                n_channels: 2,
                n_samples_per_sec: 44100,
                n_avg_bytes_per_sec: 176400,
                n_block_align: 4,
                bits_per_sample: 16,
                data: None,
            }],
        });
        data.extend(ironrdp_core::encode_vec(&formats).unwrap());
        assert!(!dvc.process(&data).unwrap().is_empty());

        let mut muted = dynamic_channels(false, &tx);
        muted.process(create).unwrap();
        assert!(muted.get_dvc_by_channel_id::<ironrdp_rdpsnd::client::RdpsndDvc>(9).is_none());
    }

    #[test]
    fn standard_gcc_requires_encryption_before_client_info() {
        use ironrdp_connector::{encode_x224_packet, Sequence};
        use ironrdp_pdu::{mcs, nego::SecurityProtocol};
        for (protocol, methods) in [(RDP_PROTO_STANDARD, 0x1b), (RDP_PROTO_TLS, 0)] {
            let config = settings(&RdpConfig { color_depth: Some(16), ..Default::default() }, protocol);
            let mut connector = ClientConnector::new(config, "127.0.0.1:3389".parse().unwrap());
            connector.state = ClientConnectorState::BasicSettingsExchangeSendInitial {
                selected_protocol: SecurityProtocol::from_bits_retain(protocol),
            };
            let mut out = ironrdp_core::WriteBuf::new();
            connector.step_no_input(&mut out).unwrap();
            let request = ironrdp_core::decode::<mcs::ConnectInitial>(&out.filled()[7..]).unwrap();
            let blocks = request.conference_create_request.gcc_blocks();
            assert_eq!(blocks.security.encryption_methods.bits(), methods);
            assert_eq!(blocks.core.optional_data.high_color_depth, Some(gcc::HighColorDepth::Rgb565Bpp16));

            let blocks = gcc::ServerGccBlocks {
                core: gcc::ServerCoreData { version: gcc::RdpVersion::V5_PLUS, optional_data: Default::default() },
                network: gcc::ServerNetworkData { channel_ids: vec![], io_channel: 1003 },
                security: gcc::ServerSecurityData::no_security(),
                message_channel: None,
                multi_transport_channel: None,
            };
            let response = mcs::ConnectResponse {
                conference_create_response: gcc::ConferenceCreateResponse::new(1001, blocks).unwrap(),
                called_connect_id: 0,
                domain_parameters: mcs::DomainParameters::min(),
            };
            let mut wire = ironrdp_core::WriteBuf::new();
            encode_x224_packet(&response, &mut wire).unwrap();
            out.clear();
            let step = connector.step(wire.filled(), None, &mut out);
            if protocol == RDP_PROTO_STANDARD {
                assert!(step.unwrap_err().to_string().contains("Standard RDP encryption"));
                assert!(out.filled().is_empty());
            } else {
                step.unwrap();
            }
        }
    }

    #[test]
    fn rsa_key_exchange_retry_classifier_matches_expected_tls_errors() {
        for msg in [
            "KEY_USAGE_BIT_INCORRECT",
            "invalid peer certificate: BadEncoding",
            "UnsupportedSignatureAlgorithm",
            "received fatal alert: HandshakeFailure",
            "AlertReceived(HandshakeFailure)",
            "error:0A000410:SSL routines::sslv3 alert handshake failure",
        ] {
            assert!(is_rsa_key_exchange_retryable_error(msg), "should match: {msg}");
        }
        for msg in [
            "Connection refused",
            "RDP TLS handshake timed out",
            "SSL_REQUIRED_BY_SERVER",
            "unexpected eof",
        ] {
            assert!(!is_rsa_key_exchange_retryable_error(msg), "should not match: {msg}");
        }
    }

    #[test]
    fn rdp_activation_prompts_only_for_explicit_credential_rejection() {
        let classify = |kind| activation_error(ConnectorError::new("CredSSP", kind));
        let server = |status| {
            let mut request = TsRequest::default();
            request.error_code = Some(status);
            classify(Kind::Credssp(request.check_error().unwrap_err()))
        };
        for error in [
            classify(Kind::AccessDenied),
            server(NStatusCode::WRONG_PASSWORD),
            server(NStatusCode::LOGON_FAILURE),
        ] {
            assert!(matches!(error, TransportError::DesktopAuth(_)));
        }
        for error in [
            classify(Kind::Reason("wrong password".into())),
            classify(Kind::General),
            server(NStatusCode::ACCOUNT_DISABLED),
            server(NStatusCode::IO_TIMEOUT),
        ] {
            assert!(matches!(error, TransportError::Protocol(_)));
        }
    }
}
