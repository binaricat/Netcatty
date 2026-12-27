use super::*;
use russh::server::{self, ChannelOpenHandle, Server as _};
use russh::ChannelOpenFailure;

#[derive(Clone, Default)]
struct Fixture {
    dials: Arc<AtomicUsize>,
    authenticated: Arc<AtomicUsize>,
    session_channels: Arc<AtomicUsize>,
}

impl server::Server for Fixture {
    type Handler = Fixture;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
        self.dials.fetch_add(1, Ordering::SeqCst);
        self.clone()
    }
}

impl server::Handler for Fixture {
    type Error = russh::Error;
    async fn auth_password(
        &mut self,
        username: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        assert!(username == "fixture" && password == "local-only");
        self.authenticated.fetch_add(1, Ordering::SeqCst);
        Ok(server::Auth::Accept)
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        self.session_channels.fetch_add(1, Ordering::SeqCst);
        reply
            .reject(ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
    }
}

#[tokio::test]
async fn host_editor_authenticates_once_without_preflight_or_remote_commands() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let mut server = server::Config::default();
    server.server_id = russh::SshId::Standard("SSH-2.0-OpenSSH_9.6p1".into());
    server.auth_rejection_time = Duration::ZERO;
    server.auth_rejection_time_initial = Some(Duration::ZERO);
    server
        .keys
        .push(ssh_key::private::Ed25519Keypair::from_seed(&[39; 32]).into());
    let fixture = Fixture::default();
    let mut serving = fixture.clone();
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "fixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("local-only".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 3,
        auth_timeout_secs: 3,
        ..Default::default()
    };
    let serving_task = tokio::spawn(async move {
        let _ = serving.run_on_socket(Arc::new(server), &listener).await;
    });
    let store = Arc::new(InMemoryHostKeyStore::new());
    for expected in 1..=2 {
        let (tx, _rx) = async_channel::unbounded();
        let report = test_ssh_connection_with_events(&cfg, store.clone(), tx).await;
        assert!(report.ok && report.auth_ok, "{:?}", report.error);
        assert!(report.remote_uname.is_none() && report.distro.is_none());
        assert!(report.tcp_connect_ms.is_none() && report.handshake_ms.is_some());
        assert!(report
            .ssh_banner
            .as_deref()
            .is_some_and(|banner| banner.contains("OpenSSH_9.6p1")));
        assert_eq!(fixture.dials.load(Ordering::SeqCst), expected);
        assert_eq!(fixture.authenticated.load(Ordering::SeqCst), expected);
        assert_eq!(fixture.session_channels.load(Ordering::SeqCst), 0);
    }
    // Verify the fixture can detect both extra operations in explicit diagnostics.
    let diag = test_ssh_connection(&cfg, store).await;
    assert!(diag.ok && diag.tcp_connect_ms.is_some());
    assert_eq!(fixture.dials.load(Ordering::SeqCst), 4);
    assert_eq!(fixture.authenticated.load(Ordering::SeqCst), 3);
    assert_eq!(fixture.session_channels.load(Ordering::SeqCst), 1);
    serving_task.abort();
}
