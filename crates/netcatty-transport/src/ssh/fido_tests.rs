use super::*;

#[test]
fn detects_sk_algorithms_public_keys_and_private_key_pems() {
    assert!(is_sk_algorithm(&Algorithm::SkEd25519));
    assert!(is_sk_algorithm(&Algorithm::SkEcdsaSha2NistP256));
    assert!(!is_sk_algorithm(&Algorithm::Ed25519));

    assert!(is_sk_public_key_str(
        "sk-ssh-ed25519@openssh.com AAAAGnNrLXNzaC1lZDI1NTE5QG9wZW5zc2guY29tAAAA"
    ));
    assert!(is_sk_public_key_str(
        "sk-ecdsa-sha2-nistp256@openssh.com AAAA test@host"
    ));
    assert!(is_sk_public_key_str(
        "sk-ssh-ed25519-cert-v01@openssh.com AAAA cert@host"
    ));
    assert!(!is_sk_public_key_str("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA"));

    let b64 = base64::engine::general_purpose::STANDARD
        .encode(b"openssh-key-v1\0\0\0\0none\0\0\0\x1ask-ssh-ed25519@openssh.com");
    let pem = format!(
        "-----BEGIN OPENSSH PRIVATE KEY-----\n{b64}\n-----END OPENSSH PRIVATE KEY-----\n"
    );
    assert!(is_sk_private_key_pem(&pem));

    let non_sk_b64 = base64::engine::general_purpose::STANDARD
        .encode(b"openssh-key-v1\0\0\0\0none\0\0\0\x0bssh-ed25519");
    let non_sk_pem = format!(
        "-----BEGIN OPENSSH PRIVATE KEY-----\n{non_sk_b64}\n-----END OPENSSH PRIVATE KEY-----\n"
    );
    assert!(!is_sk_private_key_pem(&non_sk_pem));
}

#[test]
fn classifies_askpass_prompts_matching_electron_parity() {
    assert_eq!(
        classify_askpass_prompt("Enter PIN for ED25519-SK key /tmp/id_ed25519_sk:"),
        FidoPromptKind::Pin
    );
    // Combined prompt MUST classify as Pin (Electron fidoPromptHandler.cjs:141-143)
    assert_eq!(
        classify_askpass_prompt("Enter PIN and confirm user presence for key ED25519-SK:"),
        FidoPromptKind::Pin
    );
    assert_eq!(
        classify_askpass_prompt("Confirm user presence for key ED25519-SK SHA256:abc"),
        FidoPromptKind::Touch
    );
    assert_eq!(
        classify_askpass_prompt("Touch your security key to continue"),
        FidoPromptKind::Touch
    );
    assert_eq!(
        classify_askpass_prompt("请触摸您的安全密钥"),
        FidoPromptKind::Touch
    );
    assert_eq!(classify_askpass_prompt("请输入密码"), FidoPromptKind::Pin);
}

#[cfg(unix)]
mod loopback_fido_tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use russh::keys::ssh_key::{
        self,
        private::{EcdsaKeypair, Ed25519Keypair, SkEd25519 as SkEd25519Private},
        public::{SkEcdsaSha2NistP256 as SkEcdsaPublic, SkEd25519 as SkEd25519Public},
        EcdsaCurve, PrivateKey, PublicKey,
    };
    use russh::server::{Auth, Handler as ServerHandler, Server as _};
    use sha2::{Digest, Sha256};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, UnixListener};
    use tokio::sync::Notify;

    use super::*;
    use crate::ssh::{InMemoryHostKeyStore, SshClientConnection};
    use crate::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};

    const SSH_AGENTC_REQUEST_IDENTITIES: u8 = 11;
    const SSH_AGENT_IDENTITIES_ANSWER: u8 = 12;
    const SSH_AGENT_SIGN_RESPONSE: u8 = 14;

    /// Minimal CSPRNG backed by `Uuid::new_v4()` for test key generation.
    struct TestRng;
    impl russh::keys::ssh_key::rand_core::TryRng for TestRng {
        type Error = std::convert::Infallible;
        fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
            let bytes = *Uuid::new_v4().as_bytes();
            Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
        }
        fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
            let bytes = *Uuid::new_v4().as_bytes();
            Ok(u64::from_le_bytes(bytes[..8].try_into().unwrap()))
        }
        fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Self::Error> {
            for chunk in dest.chunks_mut(16) {
                let bytes = *Uuid::new_v4().as_bytes();
                chunk.copy_from_slice(&bytes[..chunk.len()]);
            }
            Ok(())
        }
    }
    impl russh::keys::ssh_key::rand_core::TryCryptoRng for TestRng {}

    enum MockAgentSignBehavior {
        SignAfterDelay {
            delay: Duration,
            gate: Option<Arc<Notify>>,
        },
        Refuse,
    }

    enum MockIdentity {
        SkEd25519 {
            public: PublicKey,
            signing_key: PrivateKey,
            application: String,
            comment: String,
        },
        SkEcdsaP256 {
            public: PublicKey,
            signing_key: PrivateKey,
            application: String,
            comment: String,
        },
        PlainEd25519 {
            public: PublicKey,
            signing_key: PrivateKey,
            comment: String,
        },
    }

    impl MockIdentity {
        fn new_sk_ed25519(seed: u8, comment: &str) -> (Self, PrivateKey) {
            let ed_kp = Ed25519Keypair::from_seed(&[seed; 32]);
            let raw = PrivateKey::new(ed_kp.clone().into(), comment).unwrap();
            let application = "ssh:".to_string();
            let sk_pub = SkEd25519Public::new(ed_kp.public, application.clone());
            let public = PublicKey::new(sk_pub.clone().into(), comment);
            let sk_priv = SkEd25519Private::new(sk_pub, 0x01, vec![0xAA; 32]).unwrap();
            let handle_priv = PrivateKey::new(sk_priv.into(), comment).unwrap();
            (
                Self::SkEd25519 {
                    public,
                    signing_key: raw,
                    application,
                    comment: comment.to_string(),
                },
                handle_priv,
            )
        }

        fn new_sk_ecdsa_p256(comment: &str) -> Self {
            let kp = EcdsaKeypair::random(&mut TestRng, EcdsaCurve::NistP256).unwrap();
            let raw = PrivateKey::new(kp.into(), comment).unwrap();
            let ec_pub = raw.public_key().key_data().ecdsa().unwrap();
            let ssh_key::public::EcdsaPublicKey::NistP256(point) = ec_pub else {
                panic!("expected P-256 key");
            };
            let application = "ssh:".to_string();
            let sk_pub = SkEcdsaPublic::new(*point, application.clone());
            let public = PublicKey::new(sk_pub.into(), comment);
            Self::SkEcdsaP256 {
                public,
                signing_key: raw,
                application,
                comment: comment.to_string(),
            }
        }

        fn new_plain_ed25519(seed: u8, comment: &str) -> Self {
            let ed_kp = Ed25519Keypair::from_seed(&[seed; 32]);
            let raw = PrivateKey::new(ed_kp.into(), comment).unwrap();
            let public = PublicKey::new(raw.public_key().key_data().clone(), comment);
            Self::PlainEd25519 {
                public,
                signing_key: raw,
                comment: comment.to_string(),
            }
        }

        fn public_key(&self) -> &PublicKey {
            match self {
                Self::SkEd25519 { public, .. }
                | Self::SkEcdsaP256 { public, .. }
                | Self::PlainEd25519 { public, .. } => public,
            }
        }

        fn comment(&self) -> &str {
            match self {
                Self::SkEd25519 { comment, .. }
                | Self::SkEcdsaP256 { comment, .. }
                | Self::PlainEd25519 { comment, .. } => comment,
            }
        }

        fn sign_agent_blob(&self, data: &[u8]) -> Vec<u8> {
            use russh::keys::signature::Signer as _;
            fn push_str(out: &mut Vec<u8>, bytes: &[u8]) {
                out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                out.extend_from_slice(bytes);
            }
            match self {
                Self::SkEd25519 {
                    signing_key,
                    application,
                    ..
                } => {
                    let flags: u8 = 0x01;
                    let counter: u32 = 42;
                    let mut sk_msg = Vec::with_capacity(69);
                    sk_msg.extend_from_slice(&Sha256::digest(application.as_bytes()));
                    sk_msg.push(flags);
                    sk_msg.extend_from_slice(&counter.to_be_bytes());
                    sk_msg.extend_from_slice(&Sha256::digest(data));
                    let sig = signing_key.try_sign(&sk_msg).unwrap();
                    let mut blob = Vec::new();
                    push_str(&mut blob, SK_SSH_ED25519.as_bytes());
                    push_str(&mut blob, sig.as_bytes());
                    blob.push(flags);
                    blob.extend_from_slice(&counter.to_be_bytes());
                    blob
                }
                Self::SkEcdsaP256 {
                    signing_key,
                    application,
                    ..
                } => {
                    let flags: u8 = 0x01;
                    let counter: u32 = 7;
                    let mut sk_msg = Vec::with_capacity(69);
                    sk_msg.extend_from_slice(&Sha256::digest(application.as_bytes()));
                    sk_msg.push(flags);
                    sk_msg.extend_from_slice(&counter.to_be_bytes());
                    sk_msg.extend_from_slice(&Sha256::digest(data));
                    let sig = signing_key.try_sign(&sk_msg).unwrap();
                    let mut blob = Vec::new();
                    push_str(&mut blob, SK_ECDSA_NISTP256.as_bytes());
                    push_str(&mut blob, sig.as_bytes());
                    blob.push(flags);
                    blob.extend_from_slice(&counter.to_be_bytes());
                    blob
                }
                Self::PlainEd25519 { signing_key, .. } => {
                    let sig = signing_key.try_sign(data).unwrap();
                    let mut blob = Vec::new();
                    push_str(&mut blob, b"ssh-ed25519");
                    push_str(&mut blob, sig.as_bytes());
                    blob
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn darwin_agent_prefers_bitwarden_with_keys_over_empty_inherited_socket() {
        let temp = tempfile::tempdir().unwrap();
        let inherited = temp.path().join("empty");
        let bitwarden = temp.path().join(".bitwarden-ssh-agent.sock");
        let behavior = Arc::new(MockAgentSignBehavior::SignAfterDelay {
            delay: Duration::ZERO, gate: None,
        });
        let empty = spawn_mock_agent(inherited.clone(), Arc::new(vec![]), behavior.clone()).await;
        let id = MockIdentity::new_plain_ed25519(41, "standard-ed25519");
        let loaded = spawn_mock_agent(bitwarden.clone(), Arc::new(vec![id]), behavior).await;
        assert_eq!(agent_socket::discover_darwin(vec![inherited.clone()], None).await, Some(inherited.clone()));
        assert_eq!(
            agent_socket::discover_darwin(vec![inherited], Some(temp.path().to_owned())).await,
            Some(bitwarden),
        );
        empty.abort();
        loaded.abort();
    }

    async fn spawn_mock_agent(
        socket_path: PathBuf,
        identities: Arc<Vec<MockIdentity>>,
        behavior: Arc<MockAgentSignBehavior>,
    ) -> tokio::task::JoinHandle<()> {
        let listener = UnixListener::bind(&socket_path).unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let identities = Arc::clone(&identities);
                let behavior = Arc::clone(&behavior);
                tokio::spawn(async move {
                    loop {
                        let mut len_buf = [0u8; 4];
                        if stream.read_exact(&mut len_buf).await.is_err() {
                            break;
                        }
                        let msg_len = u32::from_be_bytes(len_buf) as usize;
                        let mut body = vec![0u8; msg_len];
                        if stream.read_exact(&mut body).await.is_err() {
                            break;
                        }
                        let Some(&msg_type) = body.first() else { break };
                        let reply = match msg_type {
                            SSH_AGENTC_REQUEST_IDENTITIES => {
                                let mut out = Vec::new();
                                out.push(SSH_AGENT_IDENTITIES_ANSWER);
                                out.extend_from_slice(&(identities.len() as u32).to_be_bytes());
                                for id in identities.iter() {
                                    let key_bytes = id.public_key().to_bytes().unwrap();
                                    out.extend_from_slice(
                                        &(key_bytes.len() as u32).to_be_bytes(),
                                    );
                                    out.extend_from_slice(&key_bytes);
                                    let comment = id.comment().as_bytes();
                                    out.extend_from_slice(
                                        &(comment.len() as u32).to_be_bytes(),
                                    );
                                    out.extend_from_slice(comment);
                                }
                                out
                            }
                            SSH_AGENTC_SIGN_REQUEST => {
                                let rest = &body[1..];
                                if let Some((key_blob, rest)) = read_ssh_string(rest) {
                                    if let Some((data_to_sign, _)) = read_ssh_string(rest) {
                                        let matched = identities.iter().find(|id| {
                                            id.public_key().to_bytes().ok().as_deref()
                                                == Some(key_blob)
                                        });
                                        match (matched, behavior.as_ref()) {
                                            (
                                                Some(id),
                                                MockAgentSignBehavior::SignAfterDelay {
                                                    delay,
                                                    gate,
                                                },
                                            ) => {
                                                if !delay.is_zero() {
                                                    tokio::time::sleep(*delay).await;
                                                }
                                                if let Some(g) = gate {
                                                    g.notified().await;
                                                }
                                                let sig_blob = id.sign_agent_blob(data_to_sign);
                                                let mut out =
                                                    Vec::with_capacity(5 + sig_blob.len());
                                                out.push(SSH_AGENT_SIGN_RESPONSE);
                                                out.extend_from_slice(
                                                    &(sig_blob.len() as u32).to_be_bytes(),
                                                );
                                                out.extend_from_slice(&sig_blob);
                                                out
                                            }
                                            _ => vec![SSH_AGENT_FAILURE],
                                        }
                                    } else {
                                        vec![SSH_AGENT_FAILURE]
                                    }
                                } else {
                                    vec![SSH_AGENT_FAILURE]
                                }
                            }
                            _ => vec![SSH_AGENT_FAILURE],
                        };
                        let frame_len = (reply.len() as u32).to_be_bytes();
                        if stream.write_all(&frame_len).await.is_err()
                            || stream.write_all(&reply).await.is_err()
                        {
                            break;
                        }
                    }
                });
            }
        })
    }

    struct LoopbackSshServer {
        allowed_key: PublicKey,
    }

    struct LoopbackHandler {
        allowed_key: PublicKey,
    }

    impl russh::server::Server for LoopbackSshServer {
        type Handler = LoopbackHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            LoopbackHandler {
                allowed_key: self.allowed_key.clone(),
            }
        }
    }

    impl ServerHandler for LoopbackHandler {
        type Error = russh::Error;

        async fn auth_publickey_offered(
            &mut self,
            _user: &str,
            offer: russh::server::PublicKeyOffer<'_>,
        ) -> Result<Auth, Self::Error> {
            if offer.public_key.key_data() == self.allowed_key.key_data() {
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
            if key.public_key.key_data() == self.allowed_key.key_data() {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }
    }

    async fn spawn_loopback_sshd(allowed_key: PublicKey) -> (u16, tokio::task::JoinHandle<()>) {
        let host_key: PrivateKey = Ed25519Keypair::from_seed(&[21u8; 32]).into();
        let config = Arc::new(russh::server::Config {
            keys: vec![host_key],
            methods: russh::MethodSet::from(&[russh::MethodKind::PublicKey][..]),
            ..Default::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            let mut server = LoopbackSshServer { allowed_key };
            let _ = server.run_on_socket(config, &listener).await;
        });
        (port, handle)
    }

    fn base_config(port: u16, agent_sock: &std::path::Path) -> SshConnectConfig {
        SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            auth_method: SshAuthMethod::Agent,
            use_ssh_agent: true,
            identity_agent: Some(agent_sock.to_string_lossy().into_owned()),
            host_key_policy: HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 10,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn loopback_sk_ed25519_agent_auth_emits_and_clears_fido_touch_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent.sock");
        let (id, _) = MockIdentity::new_sk_ed25519(31, "yubikey-ed25519");
        let allowed = id.public_key().clone();
        let gate = Arc::new(Notify::new());

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::from_millis(10),
                gate: Some(Arc::clone(&gate)),
            }),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let cfg = base_config(port, &sock);
        let gate_touch = Arc::clone(&gate);

        let observer = tokio::spawn(async move {
            let mut saw_touch_id = None;
            let mut saw_clear_id = None;
            while let Ok(ev) = events_rx.recv().await {
                match ev {
                    TransportEvent::Prompt(AuthPrompt::FidoTouch {
                        request_id,
                        message,
                        ..
                    }) => {
                        assert!(
                            message.contains("yubikey-ed25519"),
                            "unexpected msg: {message}"
                        );
                        saw_touch_id = Some(request_id);
                        gate_touch.notify_one();
                    }
                    TransportEvent::ClearPrompt { request_id } => {
                        saw_clear_id = Some(request_id);
                        break;
                    }
                    _ => {}
                }
            }
            (saw_touch_id, saw_clear_id)
        });

        let conn = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .expect("sk-ssh-ed25519@openssh.com agent auth must succeed");
        drop(conn);

        let (touch_id, clear_id) = tokio::time::timeout(Duration::from_secs(3), observer)
            .await
            .unwrap()
            .unwrap();
        assert!(touch_id.is_some(), "must emit FidoTouch prompt");
        assert_eq!(touch_id, clear_id, "must emit matching ClearPrompt on completion");
    }

    #[tokio::test]
    async fn loopback_sk_ecdsa_p256_agent_auth_succeeds_with_fido_touch_lifecycle() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-ecdsa.sock");
        let id = MockIdentity::new_sk_ecdsa_p256("yubikey-p256");
        let allowed = id.public_key().clone();

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::from_millis(15),
                gate: None,
            }),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let cfg = base_config(port, &sock);

        let conn = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .expect("sk-ecdsa-sha2-nistp256@openssh.com agent auth must succeed");
        drop(conn);

        let mut saw_touch = None;
        let mut saw_clear = None;
        while let Ok(ev) = events_rx.try_recv() {
            match ev {
                TransportEvent::Prompt(AuthPrompt::FidoTouch { request_id, .. }) => {
                    saw_touch = Some(request_id);
                }
                TransportEvent::ClearPrompt { request_id } => {
                    saw_clear = Some(request_id);
                }
                _ => {}
            }
        }
        assert!(saw_touch.is_some(), "must emit FidoTouch for sk-ecdsa");
        assert_eq!(saw_touch, saw_clear, "must clear FidoTouch for sk-ecdsa");
    }

    #[tokio::test]
    async fn loopback_sk_agent_auth_user_cancel_aborts_cleanly_and_clears_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-cancel.sock");
        let (id, _) = MockIdentity::new_sk_ed25519(33, "yubikey-cancel");
        let allowed = id.public_key().clone();
        let gate = Arc::new(Notify::new());

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::ZERO,
                gate: Some(Arc::clone(&gate)),
            }),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let cfg = base_config(port, &sock);

        let canceller = tokio::spawn(async move {
            let mut touch_id = None;
            let mut clear_id = None;
            while let Ok(ev) = events_rx.recv().await {
                match ev {
                    TransportEvent::Prompt(AuthPrompt::FidoTouch {
                        request_id,
                        cancel,
                        ..
                    }) => {
                        touch_id = Some(request_id);
                        let _ = cancel.send(()).await;
                    }
                    TransportEvent::ClearPrompt { request_id } => {
                        clear_id = Some(request_id);
                        break;
                    }
                    _ => {}
                }
            }
            (touch_id, clear_id)
        });

        let err = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .err()
        .expect("cancelled FIDO touch must fail");

        assert!(
            matches!(err, TransportError::Cancelled),
            "expected TransportError::Cancelled, got {err:?}"
        );
        let (touch_id, clear_id) = tokio::time::timeout(Duration::from_secs(3), canceller)
            .await
            .unwrap()
            .unwrap();
        assert!(touch_id.is_some());
        assert_eq!(touch_id, clear_id);
    }

    #[tokio::test]
    async fn fido_agent_proxy_touch_timeout_records_timeout_and_clears_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-timeout.sock");
        let (id, _) = MockIdentity::new_sk_ed25519(35, "yubikey-timeout");
        let pubkey = id.public_key().clone();
        let gate = Arc::new(Notify::new());

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::ZERO,
                gate: Some(Arc::clone(&gate)),
            }),
        )
        .await;

        let (events_tx, events_rx) = async_channel::bounded(16);
        let mut proxy = connect_fido_agent_proxy(
            &sock,
            events_tx,
            "127.0.0.1",
            Some("yubikey-timeout".into()),
            Duration::from_millis(80),
        )
        .await
        .unwrap();

        let sign_res = proxy
            .client_mut()
            .sign_request(&AgentIdentity::from(pubkey), None, b"test-payload".to_vec())
            .await;
        assert!(sign_res.is_err(), "timed-out touch must fail sign_request");
        let recorded = proxy.take_error().expect("proxy must record Timeout error");
        assert!(matches!(recorded, FidoSignerError::Timeout));
        assert!(recorded.desynchronized_agent());

        let mut touch_id = None;
        let mut clear_id = None;
        while let Ok(ev) = events_rx.try_recv() {
            match ev {
                TransportEvent::Prompt(AuthPrompt::FidoTouch { request_id, .. }) => {
                    touch_id = Some(request_id);
                }
                TransportEvent::ClearPrompt { request_id } => {
                    clear_id = Some(request_id);
                }
                _ => {}
            }
        }
        assert!(touch_id.is_some());
        assert_eq!(touch_id, clear_id);
    }

    #[tokio::test]
    async fn loopback_sk_agent_auth_refusal_propagates_clear_fido_error() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-refuse.sock");
        let (id, _) = MockIdentity::new_sk_ed25519(37, "yubikey-refuse");
        let allowed = id.public_key().clone();

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::Refuse),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let cfg = base_config(port, &sock);

        let err = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .err()
        .expect("refused agent sign must fail");

        let msg = err.to_string().to_ascii_lowercase();
        assert!(
            msg.contains("security key") && msg.contains("refused"),
            "expected clear FIDO refusal error, got: {err}"
        );

        let mut saw_touch = None;
        let mut saw_clear = None;
        while let Ok(ev) = events_rx.try_recv() {
            match ev {
                TransportEvent::Prompt(AuthPrompt::FidoTouch { request_id, .. }) => {
                    saw_touch = Some(request_id);
                }
                TransportEvent::ClearPrompt { request_id } => {
                    saw_clear = Some(request_id);
                }
                _ => {}
            }
        }
        assert!(saw_touch.is_some());
        assert_eq!(saw_touch, saw_clear);
    }

    #[tokio::test]
    async fn loopback_sk_private_key_handle_authenticates_via_matching_agent_identity() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-handle.sock");
        let (id, sk_handle_priv) = MockIdentity::new_sk_ed25519(39, "vault-sk-handle");
        let allowed = id.public_key().clone();
        let handle_pem = sk_handle_priv
            .to_openssh(ssh_key::LineEnding::LF)
            .unwrap()
            .to_string();

        assert!(is_sk_private_key_pem(&handle_pem));

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::from_millis(5),
                gate: None,
            }),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let mut cfg = base_config(port, &sock);
        cfg.auth_method = SshAuthMethod::Key;
        cfg.use_ssh_agent = false;
        cfg.keys = vec![SshKeyMaterial {
            key_id: None,
            label: "vault-sk-handle".into(),
            private_key_pem: Some(handle_pem),
            private_key_path: None,
            certificate_openssh: None,
            passphrase: None,
        }];

        let conn = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .expect("direct sk-* key handle must route to agent signer and succeed");
        drop(conn);

        let mut saw_touch = false;
        let mut saw_clear = false;
        while let Ok(ev) = events_rx.try_recv() {
            match ev {
                TransportEvent::Prompt(AuthPrompt::FidoTouch { .. }) => saw_touch = true,
                TransportEvent::ClearPrompt { .. } => saw_clear = true,
                _ => {}
            }
        }
        assert!(saw_touch, "direct sk-* handle auth must emit FidoTouch");
        assert!(saw_clear, "direct sk-* handle auth must emit ClearPrompt");
    }

    #[tokio::test]
    async fn loopback_standard_ed25519_agent_auth_does_not_emit_fido_touch_prompt() {
        let temp = tempfile::tempdir().unwrap();
        let sock = temp.path().join("mock-agent-plain.sock");
        let id = MockIdentity::new_plain_ed25519(41, "standard-ed25519");
        let allowed = id.public_key().clone();

        let _agent = spawn_mock_agent(
            sock.clone(),
            Arc::new(vec![id]),
            Arc::new(MockAgentSignBehavior::SignAfterDelay {
                delay: Duration::ZERO,
                gate: None,
            }),
        )
        .await;
        let (port, _sshd) = spawn_loopback_sshd(allowed).await;

        let (events_tx, events_rx) = async_channel::bounded(64);
        let cfg = base_config(port, &sock);

        let conn = SshClientConnection::connect(
            &cfg,
            Arc::new(InMemoryHostKeyStore::default()),
            events_tx,
        )
        .await
        .expect("standard ssh-ed25519 agent auth must still succeed");
        drop(conn);

        while let Ok(ev) = events_rx.try_recv() {
            assert!(
                !matches!(
                    ev,
                    TransportEvent::Prompt(AuthPrompt::FidoTouch { .. })
                        | TransportEvent::ClearPrompt { .. }
                ),
                "standard non-SK key must never emit FidoTouch or ClearPrompt"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn staged_key_normalizes_crlf_and_ends_in_one_newline() {
    for text in ["A\r\nB", "A\nB\n\n", "A\r\nB\r\n"] {
        assert_eq!(staged_key_text(text).as_str(), "A\nB\n");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn fido_askpass_server_permissions_short_path_and_python3_free_execution() {
    use std::os::unix::fs::PermissionsExt;

    let (events_tx, events_rx) = async_channel::bounded(16);
    let server = FidoAskpassServer::start(events_tx, "sess-1".into(), "yubikey".into())
        .expect("start askpass server");

    let dir_mode = std::fs::metadata(server.dir()).unwrap().permissions().mode() & 0o777;
    let sock_mode = std::fs::metadata(server.socket_path()).unwrap().permissions().mode() & 0o777;
    let script_mode = std::fs::metadata(server.script_path()).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(sock_mode, 0o600);
    assert_eq!(script_mode, 0o700);
    assert!(
        server.socket_path().as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES,
        "socket path {} must stay <= {} bytes",
        server.socket_path().display(),
        MAX_UNIX_SOCKET_PATH_BYTES
    );

    let script_body = std::fs::read_to_string(server.script_path()).unwrap();
    assert!(
        !script_body.contains("python3"),
        "askpass.sh must not depend on python3"
    );

    // Execute askpass.sh directly (with python3 shadowed to fail) for a PIN prompt.
    let fake_bin = tempfile::tempdir().unwrap();
    let bad_python = fake_bin.path().join("python3");
    std::fs::write(&bad_python, "#!/bin/sh\nexit 99\n").unwrap();
    std::fs::set_permissions(&bad_python, std::fs::Permissions::from_mode(0o755)).unwrap();
    let shadowed_path = format!(
        "{}:{}",
        fake_bin.path().display(),
        std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into())
    );

    let responder = tokio::spawn(async move {
        let ev = tokio::time::timeout(Duration::from_secs(5), events_rx.recv())
            .await
            .expect("prompt event arrives")
            .unwrap();
        match ev {
            TransportEvent::Prompt(AuthPrompt::FidoPrompt { kind, respond, .. }) => {
                assert_eq!(kind, FidoPromptKind::Pin);
                respond.send(Some("123456".into())).await.unwrap();
            }
            other => panic!("expected FidoPrompt, got {other:?}"),
        }
    });

    let script_path = server.script_path().to_path_buf();
    let out = tokio::task::spawn_blocking(move || {
        std::process::Command::new(&script_path)
            .arg("Enter PIN for ED25519-SK key:")
            .env("PATH", shadowed_path)
            .output()
            .expect("run askpass.sh")
    })
    .await
    .unwrap();
    responder.await.unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "123456\n");
}

