use super::{global_ssh_pool, LeaseKind, TransportState};
use crate::port_forward::SshPortForwardService;
use crate::sftp::{open_sftp_or_scp, SftpOpenOptions};
use crate::ssh::{HostKeyStore, InMemoryHostKeyStore, SshClientConnection, SshTransport};
use crate::traits::{PortForwardService, TerminalTransport};
use crate::types::{
    HostKeyPolicy, PortForwardKind, PortForwardRule, SshAuthMethod, SshConnectConfig,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpStream;

async fn wait_for(condition: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition() {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("SSH pool did not reach the expected state");
}

fn leases(id: &str) -> Option<(TransportState, usize)> {
    let pool = global_ssh_pool().inner.lock();
    pool.transports_by_id
        .get(id)
        .map(|record| (record.state, record.leases.len()))
}

async fn banner(port: u16) {
    let mut reader = BufReader::new(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    let mut first = String::new();
    tokio::time::timeout(Duration::from_secs(3), reader.read_line(&mut first))
        .await
        .unwrap()
        .unwrap();
    assert!(first.starts_with("SSH-2.0-OpenSSH"), "{first}");
}

#[tokio::test]
#[ignore = "requires disposable loopback OpenSSH; takes two real one-minute deadlines"]
async fn ssh_shell_files_and_forward_obey_idle_ttl() {
    let port = std::env::var("NETCATTY_TTL_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let config = SshConnectConfig {
        session_id: "ttl-source".into(),
        hostname: "127.0.0.1".into(),
        port,
        username: "nctclone".into(),
        auth_method: SshAuthMethod::Password,
        password: Some(std::env::var("NETCATTY_TTL_TEST_PASSWORD").unwrap().into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
    let pool = global_ssh_pool();
    pool.set_default_idle_ttl_ms(0);
    let source = SshTransport::connect(config.clone(), store.clone())
        .await
        .unwrap();
    let original = source.connection();
    let id = original.pool_transport_id().unwrap();
    let first_socket = original
        .exec_one_shot("echo \"$SSH_CONNECTION\"")
        .await
        .unwrap()
        .stdout;
    assert!(!first_socket.is_empty());

    let copy_config = SshConnectConfig {
        session_id: "ttl-copy".into(),
        ..config.clone()
    };
    let (tx, rx) = async_channel::bounded(256);
    let copy = SshTransport::open_on_connection(copy_config, original.clone(), tx, rx)
        .await
        .unwrap();
    assert_eq!(leases(&id), Some((TransportState::Live, 2)));
    source.close().await.unwrap();
    wait_for(|| leases(&id) == Some((TransportState::Live, 1))).await;
    copy.write(bytes::Bytes::from_static(
        b"printf '%s' copied-pty > /tmp/netcatty-ttl-shell\r",
    ))
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let read = original
                .exec_one_shot("cat /tmp/netcatty-ttl-shell")
                .await
                .unwrap();
            if read.stdout == "copied-pty" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    copy.close().await.unwrap();
    wait_for(|| leases(&id) == Some((TransportState::Idle, 0))).await;

    let other = SshConnectConfig {
        username: "nctpeer".into(),
        ..config.clone()
    };
    let dedicated = SshConnectConfig {
        single_channel_ssh: true,
        ..config.clone()
    };
    for target in [&other, &dedicated] {
        assert!(SshClientConnection::find_shared_channel(
            target,
            &store.records_for_reuse(),
            LeaseKind::Sftp
        )
        .is_none());
    }

    let (connection, pin) = SshClientConnection::find_shared_channel(
        &config,
        &store.records_for_reuse(),
        LeaseKind::Sftp,
    )
    .expect("parked shell socket");
    assert!(Arc::ptr_eq(&connection, &original));
    let (files, _) = open_sftp_or_scp(connection, SftpOpenOptions::default())
        .await
        .unwrap();
    drop(pin);
    assert_eq!(files.realpath(".").await.unwrap(), "/home/nctclone");
    let forward = SshPortForwardService::new(store.clone());
    let rule = PortForwardRule {
        id: "ttl-rule".into(),
        label: "local loopback".into(),
        kind: PortForwardKind::Local,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(22),
        auto_reconnect: false,
    };
    let (events, _rx) = async_channel::bounded(256);
    let live = forward
        .start_interactive(&rule, &config, None, events)
        .await
        .unwrap();
    assert_eq!(leases(&id), Some((TransportState::Live, 2)));
    banner(live.bound_port.unwrap()).await;
    files.close().await.unwrap();
    assert_eq!(leases(&id), Some((TransportState::Live, 1)));
    banner(live.bound_port.unwrap()).await;
    forward.stop("ttl-rule").await.unwrap();
    wait_for(|| leases(&id) == Some((TransportState::Idle, 0))).await;

    let fresh_config = SshConnectConfig {
        session_id: "ttl-fresh".into(),
        ..config.clone()
    };
    let fresh = SshTransport::connect(fresh_config, store).await.unwrap();
    let second = fresh.connection();
    assert_ne!(
        second
            .exec_one_shot("echo \"$SSH_CONNECTION\"")
            .await
            .unwrap()
            .stdout,
        first_socket
    );
    pool.set_default_idle_ttl_ms(60_000);
    pool.set_default_idle_ttl_ms(0);
    tokio::time::sleep(Duration::from_millis(60_300)).await;
    assert_eq!(leases(&id), Some((TransportState::Idle, 0)));
    pool.set_default_idle_ttl_ms(60_000);
    wait_for(|| leases(&id).is_none() && original.is_disconnected()).await;
    assert_eq!(
        second
            .exec_one_shot("printf still-active")
            .await
            .unwrap()
            .stdout,
        "still-active"
    );
    let fresh_id = second.pool_transport_id().unwrap();
    fresh.close().await.unwrap();
    wait_for(|| leases(&fresh_id) == Some((TransportState::Idle, 0))).await;
    tokio::time::sleep(Duration::from_millis(60_250)).await;
    wait_for(|| leases(&fresh_id).is_none() && second.is_disconnected()).await;
}

#[tokio::test]
#[ignore = "requires disposable OpenSSH fixture that changes forwarding policy for new authentication"]
async fn retry_remote_bind_without_retrying_local_bind() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let port = std::env::var("NETCATTY_TTL_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let sync = std::path::PathBuf::from(std::env::var("NETCATTY_TTL_TEST_SYNC").unwrap());
    let config = SshConnectConfig {
        session_id: "ttl-retry".into(),
        hostname: "127.0.0.1".into(),
        username: "nctclone".into(),
        port,
        auth_method: SshAuthMethod::Password,
        use_ssh_agent: false,
        password: Some(std::env::var("NETCATTY_TTL_TEST_PASSWORD").unwrap().into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
    let source = SshTransport::connect(config.clone(), store.clone())
        .await
        .unwrap();
    let first = source.connection();
    let original = first
        .exec_one_shot("echo \"$SSH_CONNECTION\"")
        .await
        .unwrap()
        .stdout;
    let service = SshPortForwardService::new(store);
    let (events, _rx) = async_channel::bounded(256);
    let reserved = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = reserved.local_addr().unwrap().port();
    let mut rule = PortForwardRule {
        id: "ttl-occupied".into(),
        label: "test".into(),
        kind: PortForwardKind::Local,
        bind_address: "127.0.0.1".into(),
        local_port: port,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(port),
        auto_reconnect: false,
    };
    assert!(service
        .start_interactive(&rule, &config, None, events.clone())
        .await
        .is_err());
    std::fs::write(sync.join("ready"), "").unwrap();
    wait_for(|| sync.join("resumed").is_file()).await;
    assert_eq!(
        first
            .exec_one_shot("echo \"$SSH_CONNECTION\"")
            .await
            .unwrap()
            .stdout,
        original
    );
    rule.id = "ttl-remote".into();
    rule.kind = PortForwardKind::Remote;
    rule.local_port = 0;
    let result = service
        .start_interactive(&rule, &config, None, events)
        .await
        .unwrap();
    let port = result.bound_port.unwrap();
    let echo = tokio::spawn(async move {
        let (mut stream, _) = reserved.accept().await.unwrap();
        let mut bytes = [0; 4];
        stream.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"ping");
        stream.write_all(b"pong\n").await.unwrap();
    });
    let command =
        format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}; printf ping >&3; head -n1 <&3'");
    let actual = first.exec_one_shot(&command).await.unwrap();
    assert_eq!(actual.stdout.trim(), "pong");
    echo.await.unwrap();
    service.stop("ttl-remote").await.unwrap();
    source.close().await.unwrap();
}

fn pool_fixture_config(listener: &tokio::net::TcpListener) -> SshConnectConfig {
    SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "alice".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        use_ssh_agent: false,
        ..Default::default()
    }
}

#[tokio::test]
async fn closing_shell_interrupts_stalled_write_without_closing_sibling() {
    use bytes::Bytes;
    use russh::{server, Channel, ChannelId};

    struct Echo {
        received: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
        sizes: tokio::sync::mpsc::UnboundedSender<(u32, u32)>,
    }
    impl server::Handler for Echo {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }
        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }
        async fn pty_request(
            &mut self,
            id: ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(russh::Pty, u32)],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(id)
        }
        async fn shell_request(
            &mut self,
            id: ChannelId,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(id)
        }
        async fn exec_request(
            &mut self,
            id: ChannelId,
            _: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_failure(id)?;
            session.close(id)
        }
        async fn data(
            &mut self,
            id: ChannelId,
            data: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            self.received.send(data.to_vec()).unwrap();
            session.data(id, Bytes::copy_from_slice(data))
        }
        async fn window_change_request(
            &mut self,
            _: ChannelId,
            cols: u32,
            rows: u32,
            _: u32,
            _: u32,
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            self.sizes.send((cols, rows)).unwrap();
            Ok(())
        }
    }

    let (received, mut wire) = tokio::sync::mpsc::unbounded_channel();
    let (sizes, mut changes) = tokio::sync::mpsc::unbounded_channel();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = pool_fixture_config(&listener);
    let peer = tokio::spawn(async move {
        let config = server::Config {
            keys: vec![russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[9; 32]).into()],
            // russh replenishes below half the window (integer division), never for 1.
            window_size: 1,
            ..Default::default()
        };
        let (socket, _) = listener.accept().await.unwrap();
        let _ = server::run_stream(Arc::new(config), socket, Echo { received, sizes })
            .await
            .unwrap()
            .await;
    });
    tokio::time::timeout(Duration::from_secs(12), async {
        let first = SshTransport::connect(config.clone(), Arc::new(InMemoryHostKeyStore::new()))
            .await
            .unwrap();
        let connection = first.connection();
        let id = connection.pool_transport_id().unwrap();
        let (tx, rx) = async_channel::bounded(64);
        let sibling = SshTransport::open_on_connection(
            SshConnectConfig {
                session_id: "sibling".into(),
                ..config
            },
            connection,
            tx,
            rx,
        )
        .await
        .unwrap();
        assert_eq!(leases(&id), Some((TransportState::Live, 2)));
        first.write(Bytes::from_static(b"ab")).await.unwrap();
        assert_eq!(wire.recv().await.unwrap(), b"a");
        // The second byte cannot advance, but SSH channel requests still can.
        first.resize(142, 40).await.unwrap();
        assert_eq!(changes.recv().await, Some((142, 40)));
        first.close().await.unwrap();
        wait_for(|| leases(&id) == Some((TransportState::Live, 1))).await;
        sibling.write(Bytes::from_static(b"x")).await.unwrap();
        let events = sibling.events();
        loop {
            if let crate::types::TransportEvent::Output(data) = events.recv().await.unwrap() {
                assert_eq!(&data[..], b"x");
                break;
            }
        }
        sibling.close().await.unwrap();
    })
    .await
    .unwrap();
    peer.abort();
}

#[tokio::test]
async fn remote_close_evicts_idle_transport_with_unlimited_ttl() {
    assert_remote_close_evicts(true).await;
}

#[tokio::test]
async fn remote_close_evicts_active_transport_and_sibling_leases() {
    assert_remote_close_evicts(false).await;
}

async fn assert_remote_close_evicts(idle: bool) {
    use super::{ReuseKind, SshTransportPool};
    use russh::server;

    struct Gateway;
    impl server::Handler for Gateway {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = pool_fixture_config(&listener);
    let peer = tokio::spawn(async move {
        let config = server::Config {
            keys: vec![russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[8; 32]).into()],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        };
        let (stream, _) = listener.accept().await.unwrap();
        let socket = stream.into_std().unwrap();
        let stream = TcpStream::from_std(socket.try_clone().unwrap()).unwrap();
        let session = server::run_stream(Arc::new(config), stream, Gateway)
            .await
            .unwrap();
        (socket, session)
    });
    let pool = SshTransportPool::new(0, 4);
    let (tx, _rx) = async_channel::unbounded();
    let (connection, lease, id) = SshClientConnection::connect_or_reuse_on_pool(
        &pool,
        &config,
        Arc::new(InMemoryHostKeyStore::default()),
        &[],
        tx,
        false,
        ReuseKind::Channel,
        LeaseKind::Sftp,
        "first",
        None,
    )
    .await
    .unwrap();
    let (_, sibling) = pool
        .borrow_transport(&id, LeaseKind::Monitor, None, false, None)
        .unwrap();
    if idle {
        assert_eq!(pool.return_transport(&lease).remaining, 1);
        assert!(pool.return_transport(&sibling).idle);
    } else {
        assert_eq!(pool.get_transport_stats().leases, 2);
    }
    let (socket, session) = peer.await.unwrap();
    socket.shutdown(std::net::Shutdown::Both).unwrap();
    wait_for(|| connection.is_disconnected()).await;
    // No borrow or endpoint lookup should be needed to reap a dead connection.
    wait_for(|| pool.get_transport_stats().transports == 0).await;
    assert_eq!(pool.get_transport_stats().leases, 0);
    assert!(!pool.return_transport(&lease).released);
    assert!(!pool.return_transport(&sibling).released);
    assert!(!pool.discard_transport(&id, "late close"));
    let _ = session.await;
}

#[tokio::test]
async fn cancelled_dial_leader_releases_waiters_and_allows_immediate_retry() {
    assert_dial_cleanup(true).await;
}

#[tokio::test]
async fn dropped_dial_leader_releases_waiters_and_allows_immediate_retry() {
    assert_dial_cleanup(false).await;
}

async fn assert_dial_cleanup(use_token: bool) {
    use super::{build_connection_reuse_endpoint, DialCoordination, ReuseKind, SshTransportPool};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = pool_fixture_config(&listener);
    let endpoint = build_connection_reuse_endpoint(&config, &[], false);
    let pool = SshTransportPool::new(0, 4);
    let registry = pool.clone();
    let (tx, _rx) = async_channel::unbounded();
    let token = tokio_util::sync::CancellationToken::new();
    let cancel = use_token.then(|| token.clone());
    let leader = tokio::spawn(async move {
        SshClientConnection::connect_or_reuse_on_pool(
            &registry,
            &config,
            Arc::new(InMemoryHostKeyStore::default()),
            &[],
            tx,
            false,
            ReuseKind::Channel,
            LeaseKind::Sftp,
            "first",
            cancel,
        )
        .await
    });
    let _silent_peer = tokio::time::timeout(Duration::from_secs(3), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let waiter = pool
        .begin_transport_dial(&endpoint, ReuseKind::Channel)
        .unwrap();
    assert!(matches!(waiter, DialCoordination::Join { .. }));
    if use_token {
        token.cancel();
        let outcome = tokio::time::timeout(Duration::from_secs(2), leader)
            .await
            .unwrap();
        assert!(matches!(
            outcome,
            Ok(Err(crate::types::TransportError::Cancelled))
        ));
    } else {
        leader.abort();
        assert!(matches!(leader.await, Err(err) if err.is_cancelled()));
    }
    assert_eq!(pool.get_transport_stats().pending_dials, 0);
    assert!(tokio::time::timeout(
        Duration::from_secs(1),
        SshTransportPool::wait_for_transport_dial(waiter, None)
    )
    .await
    .unwrap()
    .is_err());
    let DialCoordination::Leader { dial_id, .. } = pool
        .begin_transport_dial(&endpoint, ReuseKind::Channel)
        .unwrap()
    else {
        panic!("retry must start a fresh dial");
    };
    assert!(pool.fail_transport_dial(&dial_id, "test done"));
}

#[tokio::test]
async fn silent_shell_reports_keepalive_timeout_before_disconnect_and_drops_lease() {
    use crate::types::TransportEvent;
    use netcatty_domain::session_exit::SessionExit;
    use russh::{server, Channel, ChannelId};

    struct SilentPeer;
    impl server::Handler for SilentPeer {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }
        async fn channel_open_session(
            &mut self,
            _: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }
        async fn pty_request(
            &mut self,
            id: ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(russh::Pty, u32)],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(id)
        }
        async fn shell_request(
            &mut self,
            id: ChannelId,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(id)
        }
        // Stop servicing the wire after login, without closing the TCP socket.
        async fn data(
            &mut self,
            _: ChannelId,
            _: &[u8],
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            std::future::pending().await
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SshConnectConfig {
        keepalive_interval_secs: 1,
        keepalive_count_max: 1,
        startup_command: Some("freeze".into()),
        ..pool_fixture_config(&listener)
    };
    let peer = tokio::spawn(async move {
        let config = server::Config {
            keys: vec![russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[9; 32]).into()],
            auth_rejection_time: Duration::ZERO,
            ..Default::default()
        };
        let (socket, _) = listener.accept().await.unwrap();
        let _ = server::run_stream(Arc::new(config), socket, SilentPeer)
            .await
            .unwrap()
            .await;
    });
    let shell = SshTransport::connect(config, Arc::new(InMemoryHostKeyStore::new()))
        .await
        .unwrap();
    let id = shell.connection().pool_transport_id().unwrap();
    let events = shell.events();
    let mut errors = Vec::new();
    let exit = tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            match events.recv().await.unwrap() {
                TransportEvent::Error(reason) => errors.push(reason),
                TransportEvent::Exited(exit) => break exit,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(exit, SessionExit::Unexpected);
    assert_eq!(errors, ["SSH connection lost: Keepalive timeout"]);
    wait_for(|| leases(&id).is_none()).await;
    peer.abort();
}
