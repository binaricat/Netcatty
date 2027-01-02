use super::*;
use tokio::io::AsyncReadExt;

#[tokio::test]
async fn prefixed_stream_preserves_coalesced_ssh_banner_bytes() {
    let (mut server, client) = tokio::io::duplex(128);
    server.write_all(b"rest-of-stream").await.unwrap();
    drop(server);

    let mut prefixed = PrefixedStream::new(b"SSH-2.0-OpenSSH_9.9\r\n".to_vec(), client);
    let mut out = Vec::new();
    prefixed.read_to_end(&mut out).await.unwrap();
    assert_eq!(out, b"SSH-2.0-OpenSSH_9.9\r\nrest-of-stream");
}

#[test]
fn known_host_normalization_and_rekey_pinning() {
    assert_eq!(
        normalize_known_host_key("  [Example.COM] ", 2222, "SSH-ED25519"),
        ("example.com".into(), 2222, "ssh-ed25519".into())
    );
    assert_eq!(format_known_host_id("Example.com", 22), "example.com");
    assert_eq!(format_known_host_id("Example.com", 2222), "[example.com]:2222");

    let pinned = PinnedHostKey::new();
    assert_eq!(pinned.check_rekey("ssh-ed25519", "SHA256:abc"), None);
    pinned.pin("ssh-ed25519".into(), "SHA256:abc".into());
    assert_eq!(pinned.check_rekey("ssh-ed25519", "SHA256:abc"), Some(true));
    assert_eq!(pinned.check_rekey("ssh-ed25519", "SHA256:mitm"), Some(false));
}

#[test]
fn algorithm_builder_default_legacy_and_skip_ecdsa() {
    assert_eq!(
        crate::ssh_algorithms::Category::Kex.supported().first().copied(),
        Some("mlkem768x25519-sha256")
    );
    assert_eq!(
        crate::ssh_algorithms::Category::Kex.modern().first().copied(),
        Some("mlkem768x25519-sha256")
    );
    let def = build_preferred_algorithms(false, false, None);
    assert_eq!(def.kex.first(), Some(&kex::MLKEM768X25519_SHA256));
    assert!(def.cipher.contains(&cipher::CHACHA20_POLY1305));
    assert!(!def.kex.contains(&kex::DH_G1_SHA1));
    assert!(def.host_key_certificates.contains(&Algorithm::Ed25519));
    assert!(def.host_key_certificates.contains(&Algorithm::Ecdsa {
        curve: russh::keys::ssh_key::EcdsaCurve::NistP256
    }));

    let leg = build_preferred_algorithms(true, true, None);
    assert_eq!(leg.kex.first(), Some(&kex::MLKEM768X25519_SHA256));
    assert!(leg.kex.contains(&kex::DH_GEX_SHA1));
    assert!(leg.cipher.contains(&cipher::AES_128_CBC));
    assert!(!leg.key.iter().any(|a| matches!(a, Algorithm::Ecdsa { .. })));
    assert!(!leg
        .host_key_certificates
        .iter()
        .any(|a| matches!(a, Algorithm::Ecdsa { .. })));
    assert!(leg
        .host_key_certificates
        .contains(&Algorithm::Rsa { hash: None }));

    let overrides = HostAlgorithmOverrides {
        kex: Some(vec!["curve25519-sha256".into()]),
        cipher: Some(vec!["aes256-gcm@openssh.com".into()]),
        ..Default::default()
    };
    let custom = build_preferred_algorithms(false, false, Some(&overrides));
    assert_eq!(custom.kex.as_ref(), &[kex::CURVE25519]);
    assert_eq!(custom.cipher.as_ref(), &[cipher::AES_256_GCM]);

    let pq_override = HostAlgorithmOverrides {
        kex: Some(vec!["mlkem768x25519-sha256".into()]),
        ..Default::default()
    };
    let pq_custom = build_preferred_algorithms(false, false, Some(&pq_override));
    assert_eq!(pq_custom.kex.as_ref(), &[kex::MLKEM768X25519_SHA256]);
}

#[test]
fn ssh_algorithms_cert_only_and_unsupported_lists_never_admit_defaults() {
    let mut cfg = SshConnectConfig::default();
    cfg.algorithms = Some(HostAlgorithmOverrides {
        kex: Some(vec!["curve25519-sha256".into()]),
        server_host_key: Some(vec!["ssh-ed25519-cert-v01@openssh.com".into()]),
        compress: Some(vec!["zlib@openssh.com".into()]),
        ..Default::default()
    });
    let p=checked_preferred(&cfg).unwrap();
    assert_eq!(p.kex.as_ref(), &[kex::CURVE25519, kex::EXTENSION_SUPPORT_AS_CLIENT]);
    assert!(p.key.is_empty());
    assert_eq!(p.host_key_certificates.as_ref(), &[Algorithm::Ed25519]);
    assert_eq!(p.compression[0].as_ref(), "zlib@openssh.com");
    cfg.algorithms.as_mut().unwrap().cipher = Some(vec!["unknown-only".into()]);
    assert!(matches!(checked_preferred(&cfg),Err(TransportError::Connect(s)) if s.contains("cipher")));
    cfg.algorithms.as_mut().unwrap().cipher = Some(vec![]);
    cfg.algorithms.as_mut().unwrap().server_host_key = Some(vec!["ecdsa-sha2-nistp256".into()]);
    cfg.skip_ecdsa_host_key=true;
    assert!(matches!(checked_preferred(&cfg),Err(TransportError::Connect(s)) if s.contains("host key")));
    cfg.algorithms.as_mut().unwrap().server_host_key=None;
    assert!(checked_preferred(&cfg).is_ok());
    cfg.algorithms.as_mut().unwrap().kex = Some(vec!["ext-info-c".into()]);
    assert!(matches!(checked_preferred(&cfg), Err(TransportError::Connect(s)) if s.contains("key exchange")));
}

#[test]
fn auto_auth_tries_the_saved_password_before_discovered_default_keys() {
    let mut cfg = SshConnectConfig {
        hostname: "example.com".into(),
        username: "alice".into(),
        auth_method: SshAuthMethod::Auto,
        password: Some("pw123".into()),
        use_ssh_agent: true,
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "vault".into(),
            private_key_pem: Some("pem".into()),
            private_key_path: None,
            certificate_openssh: None,
            passphrase: None,
        }],
        ..Default::default()
    };
    let plan = build_auth_attempt_plan(&cfg);
    let agent = plan.iter().position(|s| matches!(s, AuthStep::SshAgent)).unwrap();
    let key = plan.iter().position(|s| matches!(s, AuthStep::ConfiguredKey(0))).unwrap();
    let password = plan.iter().position(|s| matches!(s, AuthStep::SavedPassword)).unwrap();
    assert!(agent < key && key < password);
    if let Some(disk) = plan.iter().position(|s| matches!(s, AuthStep::DefaultDiskKey(_))) {
        assert!(password < disk);
    }
    cfg.identities_only = true;
    let restricted = build_auth_attempt_plan(&cfg);
    assert!(restricted.iter().all(|step| !matches!(step, AuthStep::DefaultDiskKey(_))));
    cfg.identities_only = false;
    cfg.password = None;
    cfg.requires_mfa = true;
    cfg.keys.clear();
    let mfa = build_auth_attempt_plan(&cfg);
    assert!(matches!(mfa.first(), Some(AuthStep::KeyboardInteractive)));
    let agent = mfa.iter().position(|s| matches!(s, AuthStep::SshAgent)).unwrap();
    assert!(agent > 0);
}

#[cfg(target_os = "macos")]
#[test]
fn keychain_login_tries_agent_before_file_prompt_only_when_opted_in() {
    let mut cfg = SshConnectConfig {
        auth_method: SshAuthMethod::Key,
        use_ssh_agent: true,
        identities_only: true,
        add_keys_to_agent: Some(true),
        use_keychain: Some(true),
        keys: vec![SshKeyMaterial {
            key_id: None, label: "sealed".into(), private_key_pem: None,
            private_key_path: Some("~/.ssh/sealed".into()),
            certificate_openssh: None, passphrase: None,
        }],
        ..Default::default()
    };
    assert_eq!(build_auth_attempt_plan(&cfg), [AuthStep::SshAgent, AuthStep::ConfiguredKey(0)]);
    cfg.use_keychain = Some(false);
    assert_eq!(build_auth_attempt_plan(&cfg), [AuthStep::ConfiguredKey(0), AuthStep::SshAgent]);
}

#[test]
fn parse_distro_and_server_stats() {
    assert_eq!(
        parse_distro_output("NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.21"),
        "alpine"
    );
    let raw = "\
CPU 100 0 50 850 0 0 0
MEM MemTotal: 1000000
MEM MemAvailable: 250000
DISK 1048576 524288
NET 10000 20000
UP 3600.5
LOAD 0.50 0.75 1.00
";
    let stats = parse_server_stats(raw, None);
    assert!((stats.cpu_percent - 15.0).abs() < 0.1);
    assert_eq!(stats.mem_total_bytes, 1_000_000 * 1024);
    assert_eq!(stats.mem_used_bytes, 750_000 * 1024);
    assert_eq!(stats.disk_used_bytes, 524_288 * 1024);
    assert_eq!(stats.uptime_secs, 3600);
    assert_eq!(stats.load_avg, [0.5, 0.75, 1.0]);
}

#[tokio::test]
async fn host_key_verifier_handles_accept_all_save_rekey_and_mismatch() {
    let key1: ssh_key::PublicKey =
        ssh_key::private::Ed25519Keypair::from_seed(&[1u8; 32])
            .public
            .into();
    let key2: ssh_key::PublicKey =
        ssh_key::private::Ed25519Keypair::from_seed(&[2u8; 32])
            .public
            .into();
    let wrap = |k: &ssh_key::PublicKey| PublicKeyOrCertificate::PublicKey {
        key: k.clone(),
        hash_alg: None,
    };

    let make_handler = |policy: HostKeyPolicy, store: Arc<dyn HostKeyStore>| {
        let (ev_tx, ev_rx) = async_channel::bounded(8);
        let (disc_tx, _disc_rx) = watch::channel(false);
        let (peer_tx, _peer_rx) = watch::channel(None);
        let h = NetcattySshHandler {
            diagnostics: Default::default(),
            peer_disconnect: peer_tx,
            auth_banner: Arc::new(RwLock::new(String::new())),
            peer_public_key: Arc::new(RwLock::new(String::new())),
            server_id: Arc::new(RwLock::new(String::new())),
            hostname: "verify-unit.invalid".into(),
            port: 2222,
            username: "tester".into(),
            agent_forwarding: false,
            identity_agent: None,
            policy,
            host_key_store: store,
            pinned_key: Arc::new(PinnedHostKey::new()),
            events_tx: ev_tx,
            disconnect_tx: disc_tx,
            forwarded_handler: Arc::new(RwLock::new(HashMap::new())),
            x11_session: Arc::new(RwLock::new(None)),
        };
        (h, ev_rx)
    };

    // 1. AcceptAll (verifyHostKeys === false) bypasses prompts and accepts without saving.
    let store = Arc::new(InMemoryHostKeyStore::new());
    let (mut h_all, ev_rx_all) = make_handler(HostKeyPolicy::AcceptAll, store.clone());
    assert!(h_all.check_server_key(&wrap(&key1)).await.unwrap());
    assert!(ev_rx_all.try_recv().is_err());
    assert!(store.lookup("verify-unit.invalid", 2222, "ssh-ed25519").is_none());

    struct Disputed;
    impl HostKeyStore for Disputed {
        fn lookup(&self, _: &str, _: u16, _: &str) -> Option<KnownHostRecord> { None }
        fn has_conflict(&self, _: &str, _: u16, _: &str) -> bool { true }
        fn save(&self, _: KnownHostRecord) { panic!("must not overwrite disputed history") }
    }
    let (mut disputed, _) = make_handler(HostKeyPolicy::AcceptNew, Arc::new(Disputed));
    assert!(!disputed.check_server_key(&wrap(&key1)).await.unwrap());
    let (mut disputed, prompts) = make_handler(HostKeyPolicy::Prompt, Arc::new(Disputed));
    let responder = tokio::spawn(async move {
        let TransportEvent::Prompt(AuthPrompt::HostKeyVerify {
            disputed: true, previous_fingerprint: None, respond, ..
        }) = prompts.recv().await.unwrap() else { panic!("expected disputed key warning") };
        respond.send(HostKeyDecision::Reject).await.unwrap();
    });
    assert!(!disputed.check_server_key(&wrap(&key1)).await.unwrap());
    responder.await.unwrap();

    // 2. Prompt + AcceptAndSave persists to store and pins for rekey.
    let (mut h_prompt, ev_rx_prompt) = make_handler(HostKeyPolicy::Prompt, store.clone());
    let responder = tokio::spawn(async move {
        if let Ok(TransportEvent::Prompt(AuthPrompt::HostKeyVerify {
            previous_fingerprint,
            respond,
            ..
        })) = ev_rx_prompt.recv().await
        {
            assert!(previous_fingerprint.is_none());
            let _ = respond.send(HostKeyDecision::AcceptAndSave).await;
        }
    });
    assert!(h_prompt.check_server_key(&wrap(&key1)).await.unwrap());
    responder.await.unwrap();
    let saved = store
        .lookup("verify-unit.invalid", 2222, "ssh-ed25519")
        .expect("AcceptAndSave must persist host key");
    assert_eq!(
        saved.fingerprint_sha256,
        key1.fingerprint(HashAlg::Sha256).to_string()
    );

    for (material, expected) in [(&key1, true), (&key2, false)] {
        let text_store = Arc::new(InMemoryHostKeyStore::new());
        text_store.save(KnownHostRecord {
            public_key_openssh: String::from_utf8_lossy(&material.to_bytes().unwrap()).into_owned(),
            ..saved.clone()
        });
        let (mut verifier, _) = make_handler(HostKeyPolicy::Strict, text_store);
        assert_eq!(verifier.check_server_key(&wrap(&key1)).await.unwrap(), expected);
    }

    // 3. Synchronous rekey with same key succeeds; different key on rekey is rejected.
    assert!(h_prompt.check_server_key(&wrap(&key1)).await.unwrap());
    assert!(!h_prompt.check_server_key(&wrap(&key2)).await.unwrap());

    // 4. New connection with saved key trusts without prompting; changed key reports previous_fingerprint.
    let (mut h_saved, ev_rx_saved) = make_handler(HostKeyPolicy::Prompt, store.clone());
    assert!(h_saved.check_server_key(&wrap(&key1)).await.unwrap());
    assert!(ev_rx_saved.try_recv().is_err());

    let (mut h_changed, ev_rx_changed) = make_handler(HostKeyPolicy::Prompt, store.clone());
    let expected_prev = key1.fingerprint(HashAlg::Sha256).to_string();
    let responder2 = tokio::spawn(async move {
        if let Ok(TransportEvent::Prompt(AuthPrompt::HostKeyVerify {
            previous_fingerprint,
            respond,
            ..
        })) = ev_rx_changed.recv().await
        {
            assert_eq!(previous_fingerprint.as_deref(), Some(expected_prev.as_str()));
            let _ = respond.send(HostKeyDecision::Reject).await;
        }
    });
    assert!(!h_changed.check_server_key(&wrap(&key2)).await.unwrap());
    responder2.await.unwrap();
}

#[tokio::test]
async fn zmodem_conflict_helpers_enforce_single_channel_cancel_and_commit_handshake() {
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId};

    struct MockConflictServer {
        execs: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
        pending: HashMap<ChannelId, (String, Vec<u8>)>,
    }

    impl server::Handler for MockConflictServer {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<server::Msg>,
            reply: ChannelOpenHandle,
            _session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            let cmd = String::from_utf8_lossy(data).into_owned();
            session.channel_success(channel)?;
            if cmd.contains("find_fg_leaf") {
                self.execs.lock().push((cmd, Vec::new()));
                session.data(
                    channel,
                    Bytes::from_static(b"DIR\t/home/u/drop dir\nEXIST\ta.sh\t755\nEXIST\tb.txt\t644\n"),
                )?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else {
                self.pending.insert(channel, (cmd, Vec::new()));
            }
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            _session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            if let Some((_, stdin)) = self.pending.get_mut(&channel) {
                stdin.extend_from_slice(data);
            }
            Ok(())
        }

        async fn channel_eof(
            &mut self,
            channel: ChannelId,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            if let Some((cmd, stdin)) = self.pending.remove(&channel) {
                let committed = stdin == b"NETCATTY_ZMODEM_COMMIT\n";
                self.execs.lock().push((cmd, stdin));
                session.exit_status_request(channel, if committed { 0 } else { 125 })?;
                session.eof(channel)?;
                session.close(channel)?;
            }
            Ok(())
        }
    }

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let execs = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
    let execs_srv = Arc::clone(&execs);

    let mut srv_cfg = server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
    srv_cfg.auth_rejection_time = Duration::ZERO;
    srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
    srv_cfg.keys.push(
        russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[7u8; 32]).into(),
    );
    let srv_cfg = Arc::new(srv_cfg);
    let srv_task = tokio::spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let cfg = Arc::clone(&srv_cfg);
            let ex = Arc::clone(&execs_srv);
            tokio::spawn(async move {
                let _ = server::run_stream(
                    cfg,
                    stream,
                    MockConflictServer {
                        execs: ex,
                        pending: HashMap::new(),
                    },
                )
                .await;
            });
        }
    });

    let (ev_tx, _ev_rx) = async_channel::bounded(16);
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());

    let single_cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("pw".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        single_channel_ssh: true,
        ..Default::default()
    };
    let single_conn = SshClientConnection::connect(&single_cfg, Arc::clone(&store), ev_tx.clone())
        .await
        .unwrap();
    assert!(
        single_conn
            .probe_zmodem_receive_conflicts("s1", &["a.sh".into()], CancellationToken::new())
            .await
            .is_none()
    );
    assert!(matches!(
        single_conn
            .remove_remote_files(&["/home/u/a.sh".into()], CancellationToken::new())
            .await,
        Err(TransportError::Unsupported(_))
    ));
    assert!(matches!(
        single_conn
            .restore_remote_modes(
                &[ZmodemModeRestore {
                    path: "/home/u/a.sh".into(),
                    mode: "755".into(),
                }],
                CancellationToken::new(),
            )
            .await,
        Err(TransportError::Unsupported(_))
    ));
    assert!(execs.lock().is_empty(), "single-channel guard must open 0 exec channels");

    let normal_cfg = SshConnectConfig {
        single_channel_ssh: false,
        ..single_cfg
    };
    let conn = SshClientConnection::connect(&normal_cfg, store, ev_tx)
        .await
        .unwrap();

    // Opening only a client connection does not register an interactive shell.
    assert!(conn.terminal_cwd_for_session("s1").await.is_none());
    conn.shell_sessions.write().insert("s1".into(), None);
    conn.shell_sessions.write().insert("closed".into(), None);
    assert!(conn.terminal_cwd_for_session("s1").await.is_none());
    conn.shell_sessions.write().remove("closed");
    assert!(conn.terminal_cwd_for_session("closed").await.is_none());
    assert!(conn.probe_zmodem_receive_conflicts(
        "closed", &["a.sh".into()], CancellationToken::new(),
    ).await.is_none());
    assert!(execs.lock().is_empty(), "a missing shell must not probe its peer");

    let probe = conn
        .probe_zmodem_receive_conflicts(
            "s1",
            &["a.sh".into(), "b.txt".into(), "c.txt".into()],
            CancellationToken::new(),
        )
        .await
        .expect("probe must succeed");
    assert_eq!(probe.dir, "/home/u/drop dir");
    assert_eq!(probe.existing, vec!["a.sh", "b.txt"]);
    assert_eq!(probe.modes.get("a.sh").map(String::as_str), Some("755"));
    assert_eq!(probe.modes.get("b.txt").map(String::as_str), Some("644"));

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let exec_count_before_cancel = execs.lock().len();
    assert!(matches!(
        conn.remove_remote_files(&["/home/u/drop dir/a.sh".into()], cancelled.clone())
            .await,
        Err(TransportError::Cancelled)
    ));
    assert!(matches!(
        conn.restore_remote_modes(
            &[ZmodemModeRestore {
                path: "/home/u/drop dir/a.sh".into(),
                mode: "755".into(),
            }],
            cancelled,
        )
        .await,
        Err(TransportError::Cancelled)
    ));
    assert_eq!(execs.lock().len(), exec_count_before_cancel);

    conn.remove_remote_files(&["/home/u/drop dir/a.sh".into()], CancellationToken::new())
        .await
        .unwrap();
    conn.restore_remote_modes(
        &[ZmodemModeRestore {
            path: "/home/u/drop dir/a.sh".into(),
            mode: "755".into(),
        }],
        CancellationToken::new(),
    )
    .await
    .unwrap();

    let recorded = execs.lock().clone();
    assert_eq!(recorded.len(), 3);
    assert!(
        recorded[1].0.contains("rm -f -- \"$@\"")
            && recorded[1].0.contains("'/home/u/drop dir/a.sh'")
    );
    assert_eq!(recorded[1].1, b"NETCATTY_ZMODEM_COMMIT\n");
    assert!(
        recorded[2].0.contains("chmod \"$1\" \"$2\"")
            && recorded[2].0.contains("'755' '/home/u/drop dir/a.sh'")
    );
    assert_eq!(recorded[2].1, b"NETCATTY_ZMODEM_COMMIT\n");

    let _ = single_conn.disconnect().await;
    let _ = conn.disconnect().await;
    srv_task.abort();
}

#[test]
fn ssh_banner_vendor_windows_and_optional_distro_parsers() {
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-Cisco-1.25")), "cisco");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-CISCO_WLC")), "cisco");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-NetScreen")), "juniper");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0--")), "huawei");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-HUAWEI-1.5")), "huawei");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-Comware-7.1")), "h3c");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-mpSSH_0.2")), "hpe");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-ROSSSH")), "mikrotik");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-FortiSSH_1.0")), "fortinet");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-PaloAltoNetworks_9")), "paloalto");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-Zyxel SSH")), "zyxel");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-RGOS_SSH")), "ruijie");
    assert_eq!(detect_vendor_from_ssh_version(Some("ssh-2.0-Cisco-1.25")), "cisco");
    assert_eq!(detect_vendor_from_ssh_version(Some("SSH-2.0-OpenSSH_9.9")), "");

    assert!(is_windows_ssh_banner("SSH-2.0-OpenSSH_for_Windows_9.5"));
    assert!(is_windows_ssh_banner("Ssh-1.99-OpenSSH_for_Windows"));
    assert!(!is_windows_ssh_banner("SSH-2.0-OpenSSH_9.9"));

    assert_eq!(parse_optional_distro_output("ID=amzn\n"), Some("amazon".into()));
    assert_eq!(parse_optional_distro_output("ID=\"custom-spin\"\n"), Some("linux".into()));
    assert_eq!(parse_optional_distro_output("Darwin\n"), Some("macos".into()));
    assert_eq!(parse_optional_distro_output("FreeBSD\n"), Some("freebsd".into()));
    assert_eq!(parse_optional_distro_output("% Invalid input detected\n"), None);
}

#[tokio::test]
async fn ssh_probe_distro_uses_banner_guards_single_channel_and_preserves_prior_on_failure() {
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId};
    use std::borrow::Cow;

    #[derive(Clone)]
    struct DistroMockServer {
        execs: Arc<Mutex<Vec<String>>>,
        stdout: &'static [u8],
        exit_code: u32,
    }

    impl server::Handler for DistroMockServer {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<server::Msg>,
            reply: ChannelOpenHandle,
            _session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: ChannelId,
            _term: &str,
            _col_width: u32,
            _row_height: u32,
            _pix_width: u32,
            _pix_height: u32,
            _modes: &[(russh::Pty, u32)],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: ChannelId,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            self.execs.lock().push(String::from_utf8_lossy(data).into_owned());
            session.channel_success(channel)?;
            if !self.stdout.is_empty() {
                session.data(channel, Bytes::from_static(self.stdout))?;
            }
            session.exit_status_request(channel, self.exit_code)?;
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    async fn spawn_distro_case(
        banner: &'static str,
        stdout: &'static [u8],
        exit_code: u32,
        single_channel_ssh: bool,
        is_network_device: bool,
    ) -> (Result<String, TransportError>, Vec<String>, Vec<TransportEvent>) {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let execs = Arc::new(Mutex::new(Vec::new()));
        let execs_srv = Arc::clone(&execs);

        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed(banner));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg.keys.push(
            russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[11u8; 32]).into(),
        );
        let srv_cfg = Arc::new(srv_cfg);
        let srv = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = server::run_stream(
                srv_cfg,
                stream,
                DistroMockServer {
                    execs: execs_srv,
                    stdout,
                    exit_code,
                },
            )
            .await;
        });

        let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
        let transport = SshTransport::connect(
            SshConnectConfig {
                hostname: "127.0.0.1".into(),
                port,
                username: "tester".into(),
                auth_method: SshAuthMethod::Password,
                password: Some("pw".into()),
                use_ssh_agent: false,
                host_key_policy: HostKeyPolicy::AcceptAll,
                single_channel_ssh,
                is_network_device,
                ..Default::default()
            },
            store,
        )
        .await
        .unwrap();
        let events_rx = transport.events();
        let res = transport.probe_distro().await;
        let _ = transport.close().await;
        srv.abort();
        let mut events = Vec::new();
        while let Ok(ev) = events_rx.try_recv() {
            events.push(ev);
        }
        let recorded_execs = execs.lock().clone();
        (res, recorded_execs, events)
    }

    // 1. Windows banner returns "windows" with 0 exec channels (unless marked network device).
    let (win_res, win_execs, win_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_for_Windows_9.5", b"", 0, false, false).await;
    assert_eq!(win_res.unwrap(), "windows");
    assert!(win_execs.is_empty());
    assert!(win_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(d) if d == "windows")));

    let (net_win_res, net_win_execs, net_win_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_for_Windows_9.5", b"", 0, false, true).await;
    assert!(matches!(net_win_res, Err(TransportError::Unsupported(_))));
    assert!(net_win_execs.is_empty());
    assert!(!net_win_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    // 2. Vendor banner returns "cisco" / "hpe" with 0 exec channels (even when marked network device).
    let (cisco_res, cisco_execs, cisco_evs) =
        spawn_distro_case("SSH-2.0-Cisco-1.25", b"", 0, false, false).await;
    assert_eq!(cisco_res.unwrap(), "cisco");
    assert!(cisco_execs.is_empty());
    assert!(cisco_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(d) if d == "cisco")));

    let (hpe_res, hpe_execs, hpe_evs) =
        spawn_distro_case("SSH-2.0-mpSSH_0.2.1", b"", 0, false, true).await;
    assert_eq!(hpe_res.unwrap(), "hpe");
    assert!(hpe_execs.is_empty());
    assert!(hpe_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(d) if d == "hpe")));

    // 3. Single-channel config / single-channel banner / network-device skips POSIX exec and emits no "unknown".
    let (sc_res, sc_execs, sc_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_9.9", b"ID=ubuntu\n", 0, true, false).await;
    assert!(matches!(sc_res, Err(TransportError::Unsupported(_))));
    assert!(sc_execs.is_empty());
    assert!(!sc_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    let (bastion_res, bastion_execs, bastion_evs) =
        spawn_distro_case("SSH-2.0-BHostSSH_7.0", b"ID=ubuntu\n", 0, false, false).await;
    assert!(matches!(bastion_res, Err(TransportError::Unsupported(_))));
    assert!(bastion_execs.is_empty());
    assert!(!bastion_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    let (net_res, net_execs, net_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_9.9", b"ID=ubuntu\n", 0, false, true).await;
    assert!(matches!(net_res, Err(TransportError::Unsupported(_))));
    assert!(net_execs.is_empty());
    assert!(!net_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    // 4. Unrecognized stdout or non-zero exit returns Err and never emits "unknown".
    let (unk_res, unk_execs, unk_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_9.9", b"% Invalid input\n", 0, false, false).await;
    assert!(unk_res.is_err());
    assert_eq!(unk_execs.len(), 1);
    assert!(!unk_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    let (nz_res, nz_execs, nz_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_9.9", b"ID=ubuntu\n", 1, false, false).await;
    assert!(nz_res.is_err());
    assert_eq!(nz_execs.len(), 1);
    assert!(!nz_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(_))));

    // 5. Fallback POSIX os-release normalizes ID (`amzn` -> `amazon`).
    let (linux_res, linux_execs, linux_evs) =
        spawn_distro_case("SSH-2.0-OpenSSH_9.9", b"ID=\"amzn\"\n", 0, false, false).await;
    assert_eq!(linux_res.unwrap(), "amazon");
    assert_eq!(linux_execs.len(), 1);
    assert!(linux_evs.iter().any(|e| matches!(e, TransportEvent::DistroDetected(d) if d == "amazon")));
}

#[tokio::test]
async fn find_remote_sftp_source_by_endpoint_and_exec_stream_to_file_work_end_to_end() {
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId};

    struct StreamExecServer;
    impl server::Handler for StreamExecServer {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _ch: Channel<server::Msg>,
            reply: ChannelOpenHandle,
            _sess: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            let cmd = String::from_utf8_lossy(data);
            session.channel_success(channel)?;
            if cmd == "fail-exit" {
                session.extended_data(channel, 1, Bytes::from_static(b"tar: failed\n"))?;
                session.exit_status_request(channel, 2)?;
            } else {
                session.data(channel, Bytes::from_static(b"chunk-one-"))?;
                session.data(channel, Bytes::from_static(b"chunk-two"))?;
                session.exit_status_request(channel, 0)?;
            }
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut srv_cfg = server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
    srv_cfg.auth_rejection_time = Duration::ZERO;
    srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
    srv_cfg
        .keys
        .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[19u8; 32]).into());
    let srv_cfg = Arc::new(srv_cfg);
    let srv_task = tokio::spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let cfg = Arc::clone(&srv_cfg);
            tokio::spawn(async move {
                let _ = server::run_stream(cfg, stream, StreamExecServer).await;
            });
        }
    });

    let (ev_tx, _) = async_channel::bounded(16);
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
    let cfg1 = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "alice".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("pw".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let cfg_other = SshConnectConfig {
        username: "bob".into(),
        ..cfg1.clone()
    };
    let conn_other = Arc::new(
        SshClientConnection::connect(&cfg_other, Arc::clone(&store), ev_tx.clone())
            .await
            .unwrap(),
    );
    let conn_alice = Arc::new(
        SshClientConnection::connect(&cfg1, Arc::clone(&store), ev_tx)
            .await
            .unwrap(),
    );

    let candidates = vec![
        RemoteSftpSourceCandidate {
            session_id: "sess-bob",
            connection: &conn_other,
            dedicated_profile: None,
        },
        RemoteSftpSourceCandidate {
            session_id: "sess-alice",
            connection: &conn_alice,
            dedicated_profile: None,
        },
    ];

    // Fallback picks matching alice when requested session is bob
    let found = find_remote_sftp_source_by_endpoint(
        Some("sess-bob"),
        &cfg1,
        &store.records_for_reuse(),
        &candidates,
        false,
    )
    .expect("should fall back to matching alice connection");
    assert_eq!(found.session_id, "sess-alice");

    // require_exact_session rejects fallback when exact session mismatches
    assert!(find_remote_sftp_source_by_endpoint(
        Some("sess-bob"),
        &cfg1,
        &store.records_for_reuse(),
        &candidates,
        true,
    )
    .is_none());

    // exec_stream_to_file streams chunks to new file and rejects non-zero exit
    let tmp = tempfile::tempdir().unwrap();
    let out_ok = tmp.path().join("packed.tar");
    let mut reported = 0u64;
    let n = conn_alice
        .exec_stream_to_file(
            "tar -cf - .",
            &out_ok,
            Duration::from_secs(5),
            Duration::from_secs(5),
            CancellationToken::new(),
            |b| reported = b,
        )
        .await
        .unwrap();
    assert_eq!(n, 19);
    assert_eq!(reported, 19);
    assert_eq!(std::fs::read(&out_ok).unwrap(), b"chunk-one-chunk-two");

    let out_fail = tmp.path().join("fail.tar");
    let err = conn_alice
        .exec_stream_to_file(
            "fail-exit",
            &out_fail,
            Duration::from_secs(5),
            Duration::from_secs(5),
            CancellationToken::new(),
            |_| {},
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("tar: failed"));

    let _ = conn_other.disconnect().await;
    let _ = conn_alice.disconnect().await;
    srv_task.abort();
}

#[tokio::test]
async fn mfa_partial_success_handles_consecutive_ki_and_publickey_plus_password() {
    use russh::keys::ssh_key::{private::Ed25519Keypair, LineEnding, PrivateKey, PublicKey};
    use russh::server::{Auth, Handler as ServerHandler, Response, Server as _};
    use tokio::net::TcpListener;

    // 1. Consecutive keyboard-interactive: 1st KI accepts password with partial_success + remaining [KeyboardInteractive],
    //    2nd KI accepts OTP and returns Auth::Accept.
    struct ConsecutiveKiServer;
    struct ConsecutiveKiHandler {
        stage: u8,
    }
    impl russh::server::Server for ConsecutiveKiServer {
        type Handler = ConsecutiveKiHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            ConsecutiveKiHandler { stage: 0 }
        }
    }
    impl ServerHandler for ConsecutiveKiHandler {
        type Error = russh::Error;

        async fn auth_keyboard_interactive(
            &mut self,
            _user: &str,
            _submethods: &str,
            response: Option<Response<'_>>,
        ) -> Result<Auth, Self::Error> {
            match (self.stage, response) {
                (0, None) => Ok(Auth::Partial {
                    name: "Factor 1".into(),
                    instructions: String::new().into(),
                    prompts: vec![("Password:".into(), false)].into(),
                }),
                (0, Some(mut resp)) => {
                    let ans = resp.next().map(|b| String::from_utf8_lossy(&b).into_owned());
                    if ans.as_deref() == Some("first-secret") {
                        self.stage = 1;
                        Ok(Auth::Reject {
                            proceed_with_methods: Some(russh::MethodSet::from(
                                &[russh::MethodKind::KeyboardInteractive][..],
                            )),
                            partial_success: true,
                        })
                    } else {
                        Ok(Auth::reject())
                    }
                }
                (1, None) => Ok(Auth::Partial {
                    name: "Factor 2".into(),
                    instructions: String::new().into(),
                    prompts: vec![("Verification code:".into(), true)].into(),
                }),
                (1, Some(mut resp)) => {
                    let ans = resp.next().map(|b| String::from_utf8_lossy(&b).into_owned());
                    if ans.as_deref() == Some("654321") {
                        Ok(Auth::Accept)
                    } else {
                        Ok(Auth::reject())
                    }
                }
                _ => Ok(Auth::reject()),
            }
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[61u8; 32]).into();
    let ki_cfg = Arc::new(russh::server::Config {
        keys: vec![host_key.clone()],
        methods: russh::MethodSet::from(&[russh::MethodKind::KeyboardInteractive][..]),
        ..Default::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ki_port = listener.local_addr().unwrap().port();
    let _ki_srv = tokio::spawn(async move {
        let mut srv = ConsecutiveKiServer;
        let _ = srv.run_on_socket(ki_cfg, &listener).await;
    });

    let (ev_tx, ev_rx) = async_channel::bounded(32);
    let responder = tokio::spawn(async move {
        while let Ok(ev) = ev_rx.recv().await {
            if let TransportEvent::Prompt(AuthPrompt::KeyboardInteractive { respond, .. }) = ev
            {
                let _ = respond.send(Some(vec!["654321".into()])).await;
            }
        }
    });
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: ki_port,
        username: "tester".into(),
        auth_method: SshAuthMethod::KeyboardInteractive,
        password: Some("first-secret".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let conn = SshClientConnection::connect(
        &cfg,
        Arc::new(InMemoryHostKeyStore::default()),
        ev_tx,
    )
    .await
    .expect("consecutive keyboard-interactive MFA must succeed");
    let _ = conn.disconnect().await;
    responder.abort();

    // 2. PublicKey + Password partial_success (explicit SshAuthMethod::Key with saved password)
    let client_key: PrivateKey = Ed25519Keypair::from_seed(&[62u8; 32]).into();
    let allowed_pub = client_key.public_key().clone();
    struct PkThenPwServer {
        allowed: PublicKey,
    }
    struct PkThenPwHandler {
        allowed: PublicKey,
        pk_ok: bool,
    }
    impl russh::server::Server for PkThenPwServer {
        type Handler = PkThenPwHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            PkThenPwHandler {
                allowed: self.allowed.clone(),
                pk_ok: false,
            }
        }
    }
    impl ServerHandler for PkThenPwHandler {
        type Error = russh::Error;

        async fn auth_publickey_offered(
            &mut self,
            _user: &str,
            offer: russh::server::PublicKeyOffer<'_>,
        ) -> Result<Auth, Self::Error> {
            if offer.public_key.key_data() == self.allowed.key_data() {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_publickey(
            &mut self,
            _user: &str,
            key: russh::server::VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            if key.public_key.key_data() == self.allowed.key_data() {
                self.pk_ok = true;
                Ok(Auth::Reject {
                    proceed_with_methods: Some(russh::MethodSet::from(
                        &[russh::MethodKind::Password][..],
                    )),
                    partial_success: true,
                })
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_password(
            &mut self,
            _user: &str,
            password: &str,
        ) -> Result<Auth, Self::Error> {
            if self.pk_ok && password == "second-factor-pw" {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }
    }

    let pk_cfg = Arc::new(russh::server::Config {
        keys: vec![host_key],
        methods: russh::MethodSet::from(
            &[russh::MethodKind::PublicKey, russh::MethodKind::Password][..],
        ),
        ..Default::default()
    });
    let pk_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let pk_port = pk_listener.local_addr().unwrap().port();
    let _pk_srv = tokio::spawn(async move {
        let mut srv = PkThenPwServer {
            allowed: allowed_pub,
        };
        let _ = srv.run_on_socket(pk_cfg, &pk_listener).await;
    });

    let (ev_tx2, ev_rx2) = async_channel::bounded(32);
    let cfg2 = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: pk_port,
        username: "tester".into(),
        auth_method: SshAuthMethod::Key,
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "pk-mfa".into(),
            private_key_pem: Some(client_key.to_openssh(LineEnding::LF).unwrap().to_string()),
            private_key_path: None,
            certificate_openssh: None,
            passphrase: None,
        }],
        password: Some("second-factor-pw".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let conn2 = SshClientConnection::connect(
        &cfg2,
        Arc::new(InMemoryHostKeyStore::default()),
        ev_tx2,
    )
    .await
    .expect("publickey + password MFA partial_success must succeed");
    assert!(std::iter::from_fn(|| ev_rx2.try_recv().ok()).any(|event| matches!(
        event, TransportEvent::ConnectionProgress(p)
            if p.detail.as_deref() == Some("configured publickey (ssh-ed25519)")
    )));
    let _ = conn2.disconnect().await;
}

#[tokio::test]
async fn connect_or_reuse_leased_coalesces_concurrent_sftp_and_forward_cold_starts() {
    use russh::keys::ssh_key::{private::Ed25519Keypair, PrivateKey};
    use russh::server::{Auth, Handler as ServerHandler, Server as _};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    let auth_attempts = Arc::new(AtomicUsize::new(0));
    struct CoalesceServer {
        auth_attempts: Arc<AtomicUsize>,
    }
    struct CoalesceHandler {
        auth_attempts: Arc<AtomicUsize>,
    }
    impl russh::server::Server for CoalesceServer {
        type Handler = CoalesceHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            CoalesceHandler {
                auth_attempts: self.auth_attempts.clone(),
            }
        }
    }
    impl ServerHandler for CoalesceHandler {
        type Error = russh::Error;
        async fn auth_password(&mut self, _user: &str, pw: &str) -> Result<Auth, Self::Error> {
            self.auth_attempts.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            if pw == "coalesce-pw" {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[63u8; 32]).into();
    let srv_cfg = Arc::new(russh::server::Config {
        keys: vec![host_key],
        methods: russh::MethodSet::from(&[russh::MethodKind::Password][..]),
        ..Default::default()
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let attempts_srv = auth_attempts.clone();
    let srv_task = tokio::spawn(async move {
        let mut srv = CoalesceServer {
            auth_attempts: attempts_srv,
        };
        let _ = srv.run_on_socket(srv_cfg, &listener).await;
    });

    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "coalesce_user".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("coalesce-pw".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::default());
    let known = store.records_for_reuse();
    let (tx1, _rx1) = async_channel::bounded(16);
    let (tx2, _rx2) = async_channel::bounded(16);

    let (res1, res2) = tokio::join!(
        SshClientConnection::connect_or_reuse_leased(
            &cfg,
            store.clone(),
            &known,
            tx1,
            false,
            pool::LeaseKind::Sftp,
            "sftp:coalesce-test",
            None,
        ),
        SshClientConnection::connect_or_reuse_leased(
            &cfg,
            store.clone(),
            &known,
            tx2,
            false,
            pool::LeaseKind::Forward,
            "pf:coalesce-test",
            None,
        ),
    );
    let (conn1, lease1) = res1.expect("SFTP pooled dial must succeed");
    let (conn2, lease2) = res2.expect("Forward pooled dial must succeed");
    assert!(
        Arc::ptr_eq(&conn1, &conn2),
        "concurrent SFTP and Forward cold starts must share one SSH transport"
    );
    assert_eq!(
        auth_attempts.load(Ordering::SeqCst),
        1,
        "coalesced cold starts must authenticate exactly once"
    );
    drop(lease1);
    drop(lease2);
    let _ = conn1.disconnect().await;
    srv_task.abort();
}

struct DeterministicTestRng(u64);
impl russh::keys::ssh_key::rand_core::TryRng for DeterministicTestRng {
    type Error = std::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        Ok((self.0 >> 32) as u32)
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let hi = self.try_next_u32()? as u64;
        let lo = self.try_next_u32()? as u64;
        Ok((hi << 32) | lo)
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Self::Error> {
        for chunk in dest.chunks_mut(8) {
            let bytes = self.try_next_u64()?.to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
        Ok(())
    }
}
impl russh::keys::ssh_key::rand_core::TryCryptoRng for DeterministicTestRng {}

#[tokio::test]
async fn ssh07_check_server_key_3_rule_classification_and_cert_rekey_pinning() {
    use russh::keys::ssh_key::{self, Certificate, LineEnding, PrivateKey, private::Ed25519Keypair};

    let mut rng = DeterministicTestRng(0x1234_5678_9abc_def0);
    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[11u8; 32]).into();
    let host_pub = host_key.public_key().clone();
    let host_fp = host_pub.fingerprint(ssh_key::HashAlg::Sha256).to_string();

    let other_key: PrivateKey = Ed25519Keypair::from_seed(&[22u8; 32]).into();
    let other_pub = other_key.public_key().clone();
    let other_fp = other_pub.fingerprint(ssh_key::HashAlg::Sha256).to_string();

    // Rule 1: Legacy `"unknown"` key_type with matching SHA-256 fingerprint -> Trusted!
    let legacy_rec = KnownHostRecord {
        hostname: "example.com".into(),
        port: 22,
        key_type: "unknown".into(),
        fingerprint_sha256: host_fp.clone(),
        public_key_openssh: String::new(),
    };
    assert!(matches!(
        classify_host_key(&[legacy_rec.clone()], "ssh-ed25519", &host_fp),
        HostKeyClassification::Trusted(_)
    ));

    // Rule 2: Same key_type with different fingerprint -> Changed!
    let ed_rec = KnownHostRecord {
        hostname: "example.com".into(),
        port: 22,
        key_type: "ssh-ed25519".into(),
        fingerprint_sha256: other_fp.clone(),
        public_key_openssh: other_pub.to_openssh().unwrap(),
    };
    assert!(matches!(
        classify_host_key(&[ed_rec.clone()], "ssh-ed25519", &host_fp),
        HostKeyClassification::Changed { .. }
    ));

    // Rule 3: Different key_type with different fingerprint -> Unknown (not Changed)!
    let rsa_rec = KnownHostRecord {
        hostname: "example.com".into(),
        port: 22,
        key_type: "ssh-rsa".into(),
        fingerprint_sha256: other_fp,
        public_key_openssh: other_pub.to_openssh().unwrap(),
    };
    assert_eq!(
        classify_host_key(&[rsa_rec], "ssh-ed25519", &host_fp),
        HostKeyClassification::Unknown
    );

    // Certificate rekey pinning: build two distinct OpenSSH host certs for the SAME inner pubkey.
    let ca_key: PrivateKey = Ed25519Keypair::from_seed(&[33u8; 32]).into();
    let mut b1 = ssh_key::certificate::Builder::new_with_random_nonce(
        &mut rng,
        host_pub.key_data().clone(),
        0,
        u64::MAX,
    )
    .unwrap();
    b1.serial(1).unwrap();
    b1.key_id("cert-1").unwrap();
    b1.valid_principal("example.com").unwrap();
    b1.cert_type(ssh_key::certificate::CertType::Host).unwrap();
    let cert1: Certificate = b1.sign(&ca_key).unwrap();

    let mut b2 = ssh_key::certificate::Builder::new_with_random_nonce(
        &mut rng,
        host_pub.key_data().clone(),
        0,
        u64::MAX,
    )
    .unwrap();
    b2.serial(2).unwrap();
    b2.key_id("cert-2").unwrap();
    b2.valid_principal("example.com").unwrap();
    b2.cert_type(ssh_key::certificate::CertType::Host).unwrap();
    let cert2: Certificate = b2.sign(&ca_key).unwrap();

    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::default());
    store.save(legacy_rec); // Trusts inner fingerprint!
    let (tx, _rx) = async_channel::bounded(8);
    let (disc_tx, _) = watch::channel(false);
    let (peer_disc_tx, _) = watch::channel(None);
    let mut handler = NetcattySshHandler {
        diagnostics: Default::default(),
        peer_disconnect: peer_disc_tx,
        auth_banner: Arc::new(RwLock::new(String::new())),
        peer_public_key: Arc::new(RwLock::new(String::new())),
        server_id: Arc::new(RwLock::new(String::new())),
        hostname: "example.com".into(),
        port: 22,
        username: "alice".into(),
        agent_forwarding: false,
        identity_agent: None,
        policy: HostKeyPolicy::Strict,
        host_key_store: store,
        pinned_key: Arc::new(PinnedHostKey::new()),
        events_tx: tx,
        disconnect_tx: disc_tx,
        forwarded_handler: Arc::new(RwLock::new(HashMap::new())),
        x11_session: Arc::new(RwLock::new(None)),
    };

    // Initial handshake with cert1 succeeds (matched by legacy inner fingerprint) and pins cert1 raw bytes.
    assert!(
        handler
            .check_server_key(&PublicKeyOrCertificate::Certificate(cert1.clone()))
            .await
            .unwrap()
    );
    // Rekey with identical cert1 succeeds.
    assert!(
        handler
            .check_server_key(&PublicKeyOrCertificate::Certificate(cert1))
            .await
            .unwrap()
    );
    // Rekey with cert2 (same inner pubkey, different cert serial) MUST be rejected!
    assert!(
        !handler
            .check_server_key(&PublicKeyOrCertificate::Certificate(cert2))
            .await
            .unwrap()
    );
    // Rekey downgrading from cert1 to bare PublicKey (same inner pubkey) MUST be rejected!
    let _ = host_key.to_openssh(LineEnding::LF);
    assert!(
        !handler
            .check_server_key(&PublicKeyOrCertificate::PublicKey {
                key: host_pub,
                hash_alg: None,
            })
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn ssh08_idle_park_reused_shell_liveness_denylists_immediate_exit_and_replays_live_banner()
{
    use russh::keys::ssh_key::{LineEnding, PrivateKey, private::Ed25519Keypair};
    use russh::server::{Auth, ChannelOpenHandle, Msg, Server as _, Session};
    use std::sync::atomic::AtomicUsize;

    #[derive(Clone)]
    struct BastionServer {
        shell_count: Arc<AtomicUsize>,
        exit_immediately_on_second: bool,
    }

    struct BastionHandler {
        shell_count: Arc<AtomicUsize>,
        exit_immediately_on_second: bool,
    }

    impl russh::server::Server for BastionServer {
        type Handler = BastionHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            BastionHandler {
                shell_count: Arc::clone(&self.shell_count),
                exit_immediately_on_second: self.exit_immediately_on_second,
            }
        }
    }

    impl russh::server::Handler for BastionHandler {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: russh::Channel<Msg>,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: russh::ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(russh::Pty, u32)],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: russh::ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            let n = self.shell_count.fetch_add(1, Ordering::SeqCst) + 1;
            if n >= 2 && self.exit_immediately_on_second {
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
            } else {
                let _ = session.data(channel, Bytes::from_static(b"bastion-ready\r\n"));
            }
            Ok(())
        }
    }

    // Case 1: CustomBastion that exits 0 immediately on 2nd reused shell -> denylisted & error.
    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[44u8; 32]).into();
    let _ = host_key.to_openssh(LineEnding::LF);
    let mut srv_cfg = russh::server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard("SSH-2.0-CustomBastion".into());
    srv_cfg.keys.push(host_key.clone());
    let srv_cfg = Arc::new(srv_cfg);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_task = tokio::spawn(async move {
        let mut srv = BastionServer {
            shell_count: Arc::new(AtomicUsize::new(0)),
            exit_immediately_on_second: true,
        };
        let _ = srv.run_on_socket(srv_cfg, &listener).await;
    });

    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "bastion_user".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("pw".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::default());
    let (tx1, rx1) = async_channel::bounded(64);
    let conn = Arc::new(
        SshClientConnection::connect(&cfg, store.clone(), tx1.clone())
            .await
            .unwrap(),
    );
    // Open 1st shell to register transport in pool, then close it so transport parks Idle.
    let shell1 = SshTransport::open_on_connection_with_liveness_ms(
        cfg.clone(),
        Arc::clone(&conn),
        tx1,
        rx1,
        120,
    )
    .await
    .unwrap();
    shell1.close().await.unwrap();
    // Wait briefly for the shell lease drop to park the transport Idle.
    tokio::time::sleep(Duration::from_millis(40)).await;

    let (tx2, rx2) = async_channel::bounded(64);
    let err = match SshTransport::open_on_connection_with_liveness_ms(
        cfg.clone(),
        Arc::clone(&conn),
        tx2,
        rx2,
        150,
    )
    .await
    {
        Ok(_) => panic!("reused shell that exits immediately must fail liveness check"),
        Err(e) => e,
    };
    assert!(
        is_reused_shell_liveness_error(&err),
        "expected REUSED_SHELL_LIVENESS_FAILED, got {err:?}"
    );
    srv_task.abort();

    // Case 2: CustomBastion whose reused shell stays alive -> succeeds and replays early banner.
    let mut srv_cfg2 = russh::server::Config::default();
    srv_cfg2.server_id = russh::SshId::Standard("SSH-2.0-CustomBastionLive".into());
    srv_cfg2.keys.push(host_key);
    let srv_cfg2 = Arc::new(srv_cfg2);
    let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port2 = listener2.local_addr().unwrap().port();
    let srv_task2 = tokio::spawn(async move {
        let mut srv = BastionServer {
            shell_count: Arc::new(AtomicUsize::new(0)),
            exit_immediately_on_second: false,
        };
        let _ = srv.run_on_socket(srv_cfg2, &listener2).await;
    });

    let mut cfg2 = cfg;
    cfg2.port = port2;
    let (tx3, rx3) = async_channel::bounded(64);
    let conn2 = Arc::new(
        SshClientConnection::connect(&cfg2, store, tx3.clone())
            .await
            .unwrap(),
    );
    let shell_a = SshTransport::open_on_connection_with_liveness_ms(
        cfg2.clone(),
        Arc::clone(&conn2),
        tx3,
        rx3,
        100,
    )
    .await
    .unwrap();
    shell_a.close().await.unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;

    let (tx4, rx4) = async_channel::bounded(64);
    let shell_b = SshTransport::open_on_connection_with_liveness_ms(
        cfg2,
        Arc::clone(&conn2),
        tx4,
        rx4.clone(),
        100,
    )
    .await
    .expect("healthy reused shell must pass liveness settle");
    let mut saw_banner = false;
    while let Ok(ev) = rx4.try_recv() {
        if let TransportEvent::FileTransferOutput(bytes) | TransportEvent::Output(bytes) = ev {
            if bytes.as_ref().windows(b"bastion-ready".len()).any(|w| w == b"bastion-ready") {
                saw_banner = true;
            }
        }
    }
    assert!(saw_banner, "buffered early banner must be replayed after liveness settle");
    let _ = shell_b.close().await;
    srv_task2.abort();
}

#[tokio::test]
async fn ssh05_passphrase_stale_purge_and_remember_outcome_events() {
    use russh::keys::ssh_key::{self, LineEnding, PrivateKey, private::Ed25519Keypair};
    use russh::server::{Auth, PublicKeyOffer, Server as _, VerifiedPublicKey};

    let mut rng = DeterministicTestRng(0xdead_beef_cafe_babe);
    let client_key: PrivateKey = Ed25519Keypair::from_seed(&[55u8; 32]).into();
    let client_pub = client_key.public_key().clone();
    let encrypted_pem = client_key
        .encrypt(&mut rng, "correct-horse-pass")
        .unwrap()
        .to_openssh(LineEnding::LF)
        .unwrap()
        .to_string();

    #[derive(Clone)]
    struct KeyServer {
        expected_pub: ssh_key::PublicKey,
    }
    struct KeyHandler {
        expected_pub: ssh_key::PublicKey,
    }
    impl russh::server::Server for KeyServer {
        type Handler = KeyHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            KeyHandler {
                expected_pub: self.expected_pub.clone(),
            }
        }
    }
    impl russh::server::Handler for KeyHandler {
        type Error = russh::Error;

        async fn auth_publickey_offered(
            &mut self,
            _: &str,
            offer: PublicKeyOffer<'_>,
        ) -> Result<Auth, Self::Error> {
            if offer.public_key.key_data() == self.expected_pub.key_data() {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_publickey(
            &mut self,
            _: &str,
            key: VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            if key.public_key.key_data() == self.expected_pub.key_data() {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[66u8; 32]).into();
    let mut srv_cfg = russh::server::Config::default();
    srv_cfg.keys.push(host_key);
    let srv_cfg = Arc::new(srv_cfg);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_task = tokio::spawn(async move {
        let mut srv = KeyServer {
            expected_pub: client_pub,
        };
        let _ = srv.run_on_socket(srv_cfg, &listener).await;
    });

    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "key_user".into(),
        auth_method: SshAuthMethod::Key,
        use_ssh_agent: false,
        keys: vec![SshKeyMaterial {
            key_id: Some("vault-key-42".into()),
            label: "work-key".into(),
            private_key_pem: Some(encrypted_pem),
            private_key_path: Some(std::path::PathBuf::from("/tmp/mock_id_ed25519")),
            certificate_openssh: None,
            passphrase: Some("stale-wrong-pass".into()),
        }],
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };

    let (tx, rx) = async_channel::bounded(32);
    let saw_purge = Arc::new(AtomicBool::new(false));
    let saw_remember = Arc::new(AtomicBool::new(false));
    let saw_purge_c = Arc::clone(&saw_purge);
    let saw_remember_c = Arc::clone(&saw_remember);
    let event_task = tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                TransportEvent::PassphraseOutcome(PassphraseOutcome::Purge {
                    key_id,
                    key_path,
                }) => {
                    assert_eq!(key_id.as_deref(), Some("vault-key-42"));
                    assert_eq!(key_path.as_deref(), Some("/tmp/mock_id_ed25519"));
                    saw_purge_c.store(true, Ordering::SeqCst);
                }
                TransportEvent::Prompt(AuthPrompt::Passphrase { respond, .. }) => {
                    let _ = respond
                        .send(Some((Zeroizing::new("correct-horse-pass".into()), true)))
                        .await;
                }
                TransportEvent::PassphraseOutcome(PassphraseOutcome::Remember {
                    key_id,
                    key_path,
                    passphrase,
                }) => {
                    assert_eq!(key_id.as_deref(), Some("vault-key-42"));
                    assert_eq!(key_path.as_deref(), Some("/tmp/mock_id_ed25519"));
                    assert_eq!(passphrase.as_str(), "correct-horse-pass");
                    saw_remember_c.store(true, Ordering::SeqCst);
                }
                _ => {}
            }
        }
    });

    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::default());
    let conn = SshClientConnection::connect(&cfg, store, tx)
        .await
        .expect("encrypted key with remembered passphrase prompt must authenticate");
    drop(conn);
    let _ = event_task.await;
    assert!(
        saw_purge.load(Ordering::SeqCst),
        "stale cached passphrase must trigger PassphraseOutcome::Purge"
    );
    assert!(
        saw_remember.load(Ordering::SeqCst),
        "remember=true on unlock must trigger PassphraseOutcome::Remember"
    );
    // Reconnect to the same listener using an OpenSSH IdentityFile template.
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("%r@%h-%p-%%");
    let actual = dir.path().join(format!("key_user@127.0.0.1-{port}-%"));
    std::fs::write(&actual, client_key.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
    let mut cfg = cfg;
    let key = &mut cfg.keys[0];
    key.private_key_pem = None;
    key.private_key_path = Some(raw.clone());
    key.passphrase = None;
    let (tx, _rx) = async_channel::bounded(32);
    let store = Arc::new(InMemoryHostKeyStore::default());
    let conn = SshClientConnection::connect(&cfg, store, tx)
        .await
        .expect("IdentityFile with connection tokens must authenticate");
    drop(conn);
    assert_eq!(cfg.keys[0].private_key_path.as_ref(), Some(&raw));

    srv_task.abort();
}

#[tokio::test]
async fn identity_file_tokens_select_the_exact_public_file_and_track_rotation() {
    use russh::keys::ssh_key::{PrivateKey, private::Ed25519Keypair};
    let dir = tempfile::tempdir().unwrap();
    let first: PrivateKey = Ed25519Keypair::from_seed(&[17; 32]).into();
    let second: PrivateKey = Ed25519Keypair::from_seed(&[18; 32]).into();
    let configured = dir.path().join("%h-%p-%r.pub");
    let selected = dir.path().join("lab-2022-demo.pub");
    let unrelated = dir.path().join("lab-2022-demo.pub.pub");
    std::fs::write(&selected, first.public_key().to_openssh().unwrap()).unwrap();
    std::fs::write(&unrelated, second.public_key().to_openssh().unwrap()).unwrap();
    let mut cfg = SshConnectConfig {
        hostname: "lab".into(),
        port: 2022,
        username: "demo".into(),
        identities_only: true,
        keys: vec![SshKeyMaterial {
            key_id: None, label: "lab".into(), private_key_pem: None,
            private_key_path: Some(configured), certificate_openssh: None, passphrase: None,
        }],
        ..Default::default()
    };
    let expected = std::collections::HashSet::from([first.public_key().to_bytes().unwrap()]);
    assert_eq!(agent_selection::selected_blobs(&cfg).await, expected);
    let endpoint = pool::build_connection_reuse_endpoint(&cfg, &[], false);
    assert_eq!(endpoint.identity_file_paths, vec![selected.to_string_lossy().into_owned()]);
    let before = pool::fingerprint_identity_files(&endpoint.identity_file_paths);
    cfg.keys[0].private_key_path = Some(dir.path().join("%h-%p-%r"));
    assert_eq!(agent_selection::selected_blobs(&cfg).await, expected);
    std::fs::write(&selected, second.public_key().to_openssh().unwrap()).unwrap();
    assert_ne!(pool::fingerprint_identity_files(&endpoint.identity_file_paths), before);
    assert_eq!(agent_selection::selected_blobs(&cfg).await,
        std::collections::HashSet::from([second.public_key().to_bytes().unwrap()]));
}

#[tokio::test]
async fn sftp05_exec_archive_rejects_explicit_single_channel_ssh() {
    use russh::keys::ssh_key::{PrivateKey, private::Ed25519Keypair};
    use russh::server::{Auth, Server as _};

    #[derive(Clone)]
    struct OpenSshBannerServer;
    struct OpenSshBannerHandler;
    impl russh::server::Server for OpenSshBannerServer {
        type Handler = OpenSshBannerHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            OpenSshBannerHandler
        }
    }
    impl russh::server::Handler for OpenSshBannerHandler {
        type Error = russh::Error;
        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[77u8; 32]).into();
    let mut srv_cfg = russh::server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard("SSH-2.0-OpenSSH_9.6p1".into());
    srv_cfg.keys.push(host_key);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_task = tokio::spawn(async move {
        let mut srv = OpenSshBannerServer;
        let _ = srv.run_on_socket(Arc::new(srv_cfg), &listener).await;
    });

    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "alice".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("pw".into()),
        single_channel_ssh: true,
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let (tx, _rx) = async_channel::bounded(8);
    let conn = SshClientConnection::connect(&cfg, Arc::new(InMemoryHostKeyStore::new()), tx)
        .await
        .unwrap();
    let err = conn
        .exec_archive("tar -czf - .", Duration::from_secs(5), true)
        .await
        .unwrap_err();
    assert!(
        matches!(err, TransportError::Unsupported(_)),
        "expected TransportError::Unsupported for single_channel_ssh=true, got {err:?}"
    );
    srv_task.abort();
}

#[test]
fn linux_file_descriptors_preserve_long_max_and_ignore_invalid_samples() {
    let stats = parse_server_stats("FD 1320 86 9223372036854775807", None);
    assert_eq!((stats.fd_used, stats.fd_max), (Some(1234), Some(i64::MAX as u64)));
    for line in ["", "FD - 0 10", "FD 0 1 10", "FD 10 0 0"] {
        let stats = parse_server_stats(line, None);
        assert_eq!((stats.fd_used, stats.fd_max), (None, None));
    }
}

#[cfg(unix)]
#[test]
fn terminal_cwd_drop_does_not_trust_a_shell_sharing_foreground_with_ssh() {
    let script = include_str!("terminal_cwd.sh").split_once("\nlogin=").unwrap().0;
    // Bash with `set +m` waits for ssh in the same foreground group.
    let probe = format!(
        "{script}\nps() {{ echo '11 1 Ss+ bash'; echo '12 11 S+ ssh'; }}\nfind_active_shell 11 1\n\
         ps() {{ echo '11 1 Ss+ bash'; }}\nfind_active_shell 11 1"
    );
    let output = std::process::Command::new("sh").args(["-c", &probe]).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"11\ndirect:11\n");
}

#[cfg(unix)]
#[test]
fn terminal_cwd_busybox_requires_a_foreground_shell_on_the_login_tree() {
    let dir = tempfile::tempdir().unwrap();
    let script = include_str!("terminal_cwd.sh")
        .split_once("\nlogin=")
        .unwrap()
        .0
        .replace("/proc/", "./");
    let probe = format!(
        "{script}\nps() {{ printf '%s\\n' '11 1 S sh' '12 11 S bash' '13 1 S sh'; }}\nfind_active_shell 11"
    );
    let run = || {
        let result = std::process::Command::new("sh")
            .args(["-c", &probe])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(result.status.success());
        String::from_utf8(result.stdout).unwrap()
    };
    for pid in 11..=13 {
        std::fs::create_dir(dir.path().join(pid.to_string())).unwrap();
        std::fs::write(
            dir.path().join(format!("{pid}/stat")),
            format!("{pid} (a ) shell) S 1 {pid} 11 34816 13 0"),
        )
        .unwrap();
    }
    assert_eq!(run(), "");
    std::fs::write(dir.path().join("12/stat"), "12 (bash) S 11 12 11 34816 12 0").unwrap();
    assert_eq!(run(), "12\n");
    std::fs::write(dir.path().join("12/stat"), "12 (bash) S 11 12 11 0 12 0").unwrap();
    assert_eq!(run(), "");
}

#[cfg(unix)]
#[test]
fn terminal_cwd_busybox_without_ps_options_tracks_nested_shells_and_stops_when_busy() {
    let dir = tempfile::tempdir().unwrap();
    let script = include_str!("terminal_cwd.sh")
        .replace("SELF=$$", "SELF=9999")
        .replace("/proc/", "./")
        .replace("\"$PPID\"", "8000");
    let probe = format!("ps() {{ return 1; }}\nlsof() {{ return 1; }}\n{script}");
    let processes = [
        (8050, "ash", 0, 0, "/wrong-probe"),
        (8100, "ash", 0, 34816, "/root"),
        (8200, "sudo (worker)", 8100, 34816, "/unused"),
        (8300, "ash", 8200, 34816, "/tmp"),
        (8400, "ash", 8300, 34816, "/wrong-background"),
        (9999, "sh", 8000, 0, "/self"),
    ];
    for (pid, comm, _, _, cwd) in processes {
        let path = dir.path().join(pid.to_string());
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("comm"), comm).unwrap();
        std::fs::write(path.join("environ"), b"SSH_CONNECTION=client 1234 server 22\0").unwrap();
        std::os::unix::fs::symlink(cwd, path.join("cwd")).unwrap();
    }
    // Known PTY, sibling of the probe, and cousin found through SSH_CONNECTION.
    for (login, parent) in [("8100", 8000), ("", 8000), ("", 8001)] {
        for (foreground, expected) in [(8300, "/tmp\n"), (8500, ""), (8100, "/root\n")] {
            for (pid, comm, ppid, tty, _) in processes {
                let ppid = if ppid == 0 { parent } else { ppid };
                let tpgid = if tty == 0 { -1 } else { foreground };
                std::fs::write(
                    dir.path().join(format!("{pid}/stat")),
                    format!("{pid} ({comm}) S {ppid} {pid} 8100 {tty} {tpgid} 0\n"),
                )
                .unwrap();
            }
            let result = std::process::Command::new("sh")
                .args(["-c", &probe])
                .env("NETCATTY_LOGIN_PID", login)
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert_eq!(result.status.success(), !expected.is_empty(), "{result:?}");
            assert_eq!(result.stdout, expected.as_bytes());
        }
    }
}

#[tokio::test]
async fn ssh_loopback_deep_link_negotiates_legacy_kex_on_first_connection() {
    use netcatty_domain::deep_link::{
        parse_ssh_deep_link, plan_ssh_deep_link, SshDeepLinkPlan,
    };
    use russh::keys::ssh_key::{PrivateKey, private::Ed25519Keypair};
    use russh::server::{self, Auth, Handler};

    struct OneShotBastion;
    impl Handler for OneShotBastion {
        type Error = russh::Error;
        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if user == "test" && password == "one-time" {
                Auth::Accept
            } else {
                Auth::reject()
            })
        }
    }

    // No retry: each listener accepts only one TCP connection and then closes.
    // Strict host-key verification remains enabled, using the fixture's key.
    for enabled in [false, true] {
        let key: PrivateKey = Ed25519Keypair::from_seed(&[41u8; 32]).into();
        let pubkey = key.public_key().clone();
        let mut server_cfg = server::Config::default();
        server_cfg.auth_rejection_time = Duration::ZERO;
        server_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        server_cfg.keys.push(key);
        server_cfg.preferred.kex = Cow::Owned(vec![kex::DH_G1_SHA1]);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            drop(listener);
            if let Ok(session) =
                server::run_stream(Arc::new(server_cfg), stream, OneShotBastion).await
            {
                let _ = session.await;
            }
        });

        let target = parse_ssh_deep_link(&format!("ssh://test:one-time@127.0.0.1:{port}")).unwrap();
        let saved = (!enabled).then(|| netcatty_domain::models::Host {
            id: "saved".into(),
            hostname: target.hostname.clone(),
            username: "test".into(),
            port: Some(port),
            legacy_algorithms: Some(false),
            ..Default::default()
        });
        let SshDeepLinkPlan::ConnectEphemeral(host) =
            plan_ssh_deep_link(&target, saved.as_ref(), saved.as_ref(), "temporary", 1)
        else {
            panic!("expected ephemeral link");
        };
        let cfg = SshConnectConfig {
            hostname: host.hostname,
            port: host.port.unwrap(),
            username: host.username,
            password: host.password,
            auth_method: SshAuthMethod::Password,
            legacy_algorithms: host.legacy_algorithms.unwrap_or(false),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::Strict,
            connect_timeout_secs: 5,
            auth_timeout_secs: 5,
            ..Default::default()
        };
        assert_eq!(cfg.legacy_algorithms, enabled);
        let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
        store.save(KnownHostRecord {
            hostname: "127.0.0.1".into(),
            port,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: pubkey.fingerprint(HashAlg::Sha256).to_string(),
            public_key_openssh: pubkey.to_openssh().unwrap(),
        });
        let (tx, _rx) = async_channel::unbounded();
        let result = SshClientConnection::connect(&cfg, store, tx).await;
        if enabled {
            let conn = result.expect("legacy KEX must negotiate on the only connection");
            let _ = conn.disconnect().await;
        } else {
            assert!(
                result.is_err(),
                "explicit legacy opt-out must not negotiate DH-SHA1"
            );
        }
        server.abort();
    }
}
