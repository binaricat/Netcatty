use super::*;
use crate::types::HostKeyPolicy;
use russh::server;

// Accept authentication but leave direct-tcpip pending. Keep servicing
// the transport so the peer can still observe a disconnect on the wire.
#[derive(Default)]
struct StalledGateway {
    pending: Option<(Channel<server::Msg>, server::ChannelOpenHandle)>,
}

impl server::Handler for StalledGateway {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<server::Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        assert_eq!((host, port), ("target.example.com", 22));
        self.pending = Some((channel, reply));
        Ok(())
    }
}

#[tokio::test]
async fn stalled_jump_forward_disconnects_the_gateway_at_the_next_hop_deadline() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = SshConnectConfig {
        vault_label: Some("Bastion".into()),
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "alice".into(),
        password: Some("fixture".into()),
        auth_method: SshAuthMethod::Password,
        host_key_policy: HostKeyPolicy::AcceptAll,
        use_ssh_agent: false,
        ..Default::default()
    };
    let peer = tokio::spawn(async move {
        let mut config = server::Config::default();
        config
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]).into());
        let (stream, _) = listener.accept().await.unwrap();
        let session = server::run_stream(Arc::new(config), stream, StalledGateway::default())
            .await
            .unwrap();
        let _ = session.await;
    });
    let target = SshConnectConfig {
        hostname: "target.example.com".into(),
        port: 22,
        connect_timeout_secs: 1,
        jump_chain: vec![gateway.clone()],
        ..gateway
    };
    let (tx, rx) = async_channel::unbounded();
    let result =
        SshClientConnection::connect(&target, Arc::new(InMemoryHostKeyStore::default()), tx).await;
    let message = "Connection timeout from Bastion to target.example.com:22";
    assert!(matches!(result, Err(TransportError::Timeout(ref reason)) if reason == message));
    let mut forwarding = false;
    let mut failed = false;
    while let Ok(event) = rx.try_recv() {
        if let TransportEvent::ConnectionProgress(progress) = event {
            if progress.hop == 1 && progress.label == "Bastion" {
                forwarding |= progress.stage == ConnectionStage::Forwarding;
                failed |= progress.stage == ConnectionStage::Error
                    && progress.detail.as_deref() == Some(message);
            }
        }
    }
    assert!(forwarding && failed);
    tokio::time::timeout(Duration::from_secs(2), peer)
        .await
        .expect("timed-out jump must not retain the SSH transport")
        .unwrap();
}

struct ChallengingGateway;

impl server::Handler for ChallengingGateway {
    type Error = russh::Error;

    async fn auth_keyboard_interactive(
        &mut self,
        _: &str,
        _: &str,
        _: Option<server::Response<'_>>,
    ) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Partial {
            name: "OTP".into(),
            instructions: "".into(),
            prompts: vec![("Verification code:".into(), false)].into(),
        })
    }
}

#[tokio::test]
async fn jump_auth_close_while_waiting_for_password() {
    assert_jump_close(russh::MethodKind::Password).await;
}

#[tokio::test]
async fn jump_auth_close_while_waiting_for_otp() {
    assert_jump_close(russh::MethodKind::KeyboardInteractive).await;
}

async fn assert_jump_close(method: russh::MethodKind) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gateway = SshConnectConfig {
        vault_label: Some("Closing Bastion".into()),
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "alice".into(),
        auth_method: SshAuthMethod::Password,
        host_key_policy: HostKeyPolicy::AcceptAll,
        use_ssh_agent: false,
        ..Default::default()
    };
    let target = SshConnectConfig {
        hostname: "target.example.com".into(),
        port: 22,
        jump_chain: vec![gateway.clone()],
        ..gateway
    };
    let (tx, rx) = async_channel::unbounded();
    let client = tokio::spawn(async move {
        SshClientConnection::connect(&target, Arc::new(InMemoryHostKeyStore::default()), tx).await
    });
    let config = server::Config {
        methods: russh::MethodSet::from(&[method][..]),
        keys: vec![russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]).into()],
        auth_rejection_time: Duration::ZERO,
        ..Default::default()
    };
    let (stream, _) = listener.accept().await.unwrap();
    let socket = stream.into_std().unwrap();
    let stream = tokio::net::TcpStream::from_std(socket.try_clone().unwrap()).unwrap();
    let session = server::run_stream(Arc::new(config), stream, ChallengingGateway)
        .await
        .unwrap();
    // Keep the original challenge unanswered when the server closes the socket.
    let prompt = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let TransportEvent::Prompt(prompt) = rx.recv().await.unwrap() {
                break prompt;
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        (method, &prompt),
        (
            russh::MethodKind::KeyboardInteractive,
            AuthPrompt::KeyboardInteractive { .. }
        ) | (russh::MethodKind::Password, AuthPrompt::Password { .. })
    ));
    socket.shutdown(std::net::Shutdown::Both).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(3), client)
        .await
        .unwrap()
        .unwrap();
    drop(prompt);
    let Err(error) = result else {
        panic!("closed gateway authenticated")
    };
    let expected = "Connection to Closing Bastion closed before authentication completed";
    assert!(
        matches!(&error, TransportError::Connect(message) if message.starts_with(expected)),
        "{error}"
    );
    let mut errors = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            TransportEvent::Prompt(_) => panic!("unexpected retry after EOF"),
            TransportEvent::ConnectionProgress(p) if p.stage == ConnectionStage::Error => {
                assert_eq!(p.hop, 1);
                assert_eq!(p.label, "Closing Bastion");
                assert!(p.detail.unwrap().starts_with(expected));
                errors += 1;
            }
            _ => {}
        }
    }
    assert_eq!(errors, 1);
    let _ = session.await;
}

struct SlowLogin(tokio::sync::oneshot::Receiver<()>);

impl server::Handler for SlowLogin {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        // Hold the password request until the client reports its timeout.
        let _ = (&mut self.0).await;
        Ok(server::Auth::Accept)
    }
}

#[tokio::test]
async fn jump_ready_timeout_names_the_gateway_during_handshake() {
    assert_ready_timeout(true, false).await;
}

#[tokio::test]
async fn jump_ready_timeout_names_the_gateway_during_authentication() {
    assert_ready_timeout(true, true).await;
}

#[tokio::test]
async fn target_ready_timeout_preserves_the_original_handshake_message() {
    assert_ready_timeout(false, false).await;
}

#[tokio::test]
async fn target_ready_timeout_preserves_the_original_authentication_message() {
    assert_ready_timeout(false, true).await;
}

async fn assert_ready_timeout(jump: bool, authenticate: bool) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let gateway = SshConnectConfig {
        vault_label: Some("Slow Bastion".into()),
        hostname: "127.0.0.1".into(),
        port,
        username: "alice".into(),
        password: Some("fixture".into()),
        auth_method: SshAuthMethod::Password,
        host_key_policy: HostKeyPolicy::AcceptAll,
        auth_timeout_secs: 1,
        use_ssh_agent: false,
        ..Default::default()
    };
    let target = if jump {
        SshConnectConfig {
            hostname: "target.example.com".into(),
            jump_chain: vec![gateway],
            ..Default::default()
        }
    } else {
        gateway
    };
    let (release, wait) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        if authenticate {
            let config = server::Config {
                keys: vec![
                    russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[8; 32]).into(),
                ],
                auth_rejection_time: Duration::ZERO,
                ..Default::default()
            };
            let session = server::run_stream(Arc::new(config), stream, SlowLogin(wait))
                .await
                .unwrap();
            let _ = session.await;
        } else {
            // A valid banner starts the russh protocol reader. Stall the key
            // exchange there and check that timeout closes the TCP socket.
            if jump {
                use tokio::io::AsyncWriteExt;
                stream.write_all(b"SSH-2.0-QuietGateway\r\n").await.unwrap();
            }
            tokio::io::copy(&mut stream, &mut tokio::io::sink())
                .await
                .unwrap();
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let result = tokio::time::timeout(
        Duration::from_secs(4),
        SshClientConnection::connect_with_login_prompt(
            &target,
            Arc::new(InMemoryHostKeyStore::default()),
            tx,
            true,
        ),
    )
    .await
    .unwrap();
    let _ = release.send(());
    tokio::time::timeout(Duration::from_secs(2), peer)
        .await
        .expect("timeout retained the SSH socket")
        .unwrap();
    let expected = if jump {
        "Connection timeout to Slow Bastion".to_owned()
    } else if authenticate {
        "SSH authentication timed out after 1 seconds".to_owned()
    } else {
        format!("SSH handshake timed out to 127.0.0.1:{port}")
    };
    let Err(TransportError::Timeout(message)) = result else {
        panic!("expected timeout")
    };
    assert_eq!(message, expected);
    let mut reached_auth = false;
    let mut errors = 0;
    while let Ok(event) = rx.try_recv() {
        match event {
            TransportEvent::Prompt(_) => panic!("timeout must not request credentials"),
            TransportEvent::ConnectionProgress(p) => {
                assert_eq!(p.hop, 1);
                reached_auth |= p.stage == ConnectionStage::Authenticating;
                if p.stage == ConnectionStage::Error {
                    if jump {
                        assert_eq!(p.label, "Slow Bastion");
                    }
                    assert_eq!(p.detail, Some(expected.clone()));
                    errors += 1;
                }
            }
            _ => {}
        }
    }
    assert_eq!(reached_auth, authenticate);
    assert_eq!(errors, 1);
}
