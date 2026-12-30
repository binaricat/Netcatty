use super::*;
use crate::types::{HostKeyPolicy, SshAuthMethod};
use russh::server;
use std::net::Ipv4Addr;

#[tokio::test]
async fn queued_stop_cannot_cancel_a_replacement_with_the_same_id() {
    let service = SshPortForwardService::default();
    let register = || {
        let state = Arc::new(TunnelMetrics::new("target".into()));
        let cancel = CancellationToken::new();
        let done = cancel.clone();
        let task = tokio::spawn(async move {
            done.cancelled().await;
            Ok(())
        });
        let generation = state.generation;
        service.tunnels.write().insert(
            "target".into(),
            ActiveTunnel {
                cancel,
                state,
                task,
            },
        );
        generation
    };
    let first = register();
    let queued = service.stop_generation("target", Some(first));
    service.stop("target").await.unwrap();
    let second = register();
    assert!(matches!(queued.await, Err(TransportError::Cancelled)));
    assert_eq!(service.rule_state("target").unwrap().generation, second);
    service
        .stop_generation("target", Some(second))
        .await
        .unwrap();
    assert!(service.rule_state("target").is_none());
}

#[derive(Default)]
struct Peer {
    listeners: HashMap<u32, TcpListener>,
    refused: bool,
    deny_bind: bool,
    session: Option<tokio::sync::oneshot::Sender<server::Handle>>,
    pending_bind: Option<tokio::sync::oneshot::Sender<u16>>,
    opening: Option<tokio::sync::oneshot::Sender<(String, u32)>>,
    delay: Option<Arc<tokio::sync::Notify>>,
}

impl server::Handler for Peer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Accept)
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        _channel: russh::Channel<server::Msg>,
        _: &str,
        _: u32,
        origin: &str,
        origin_port: u32,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(opening) = self.opening.take() {
            let _ = opening.send((origin.to_owned(), origin_port));
            self.delay.take().unwrap().notified().await;
        }
        reply.accept().await;
        Ok(())
    }

    async fn tcpip_forward(
        &mut self,
        _: &str,
        port: &mut u32,
        session: &mut server::Session,
    ) -> Result<bool, Self::Error> {
        if self.deny_bind {
            return Ok(false);
        }
        if let Some(tx) = self.session.take() {
            let _ = tx.send(session.handle());
        }
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        *port = socket.local_addr().unwrap().port().into();
        self.listeners.insert(*port, socket);
        if let Some(pending) = self.pending_bind.take() {
            let _ = pending.send(*port as u16);
            self.delay.take().unwrap().notified().await;
        }
        Ok(true)
    }

    async fn cancel_tcpip_forward(
        &mut self,
        _: &str,
        port: u32,
        _: &mut server::Session,
    ) -> Result<bool, Self::Error> {
        if !self.refused {
            self.refused = true;
            if let Some(gate) = self.delay.take() {
                gate.notified().await;
            } else {
                return Ok(false);
            }
        }
        Ok(self.listeners.remove(&port).is_some())
    }
}

enum Scenario {
    Refuse,
    Late,
    Retry,
    QuitPending,
}

#[tokio::test]
async fn refused_stop_keeps_listener_retryable_and_sibling_connected() {
    exercise(Scenario::Refuse).await;
}

#[tokio::test]
async fn late_confirmation_clears_the_listener_without_a_retry() {
    exercise(Scenario::Late).await;
}

#[tokio::test]
async fn retry_after_timeout_cannot_remove_rebuilt_listener() {
    exercise(Scenario::Retry).await;
}

#[tokio::test]
async fn drop_during_pending_confirmation_releases_both_ports() {
    exercise(Scenario::QuitPending).await;
}

async fn exercise(scenario: Scenario) {
    let gate = Arc::new(tokio::sync::Notify::new());
    let delay = (!matches!(scenario, Scenario::Refuse)).then(|| gate.clone());
    let cfg = start_peer(Peer {
        delay,
        ..Default::default()
    })
    .await;
    let service = SshPortForwardService::default();
    let (tx, _rx) = async_channel::unbounded();
    let conn = Arc::new(
        SshClientConnection::connect(&cfg, service.host_key_store.clone(), tx.clone())
            .await
            .unwrap(),
    );
    let mut ports = vec![];
    let rule = |id: &str| PortForwardRule {
        id: id.into(),
        label: id.into(),
        kind: PortForwardKind::Remote,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(1),
        auto_reconnect: false,
    };
    for id in ["first", "other"] {
        let state = service
            .start_interactive(&rule(id), &cfg, Some(conn.clone()), tx.clone())
            .await
            .unwrap();
        ports.push((Ipv4Addr::LOCALHOST, state.bound_port.unwrap()));
    }
    let first = service.stop("first").await;
    let tracked = service
        .rule_state("first")
        .is_some_and(|s| s.status == PortForwardStatus::Active && s.bound_port == Some(ports[0].1));
    let live = TcpStream::connect(ports[0]).await.is_ok();
    let sibling = TcpStream::connect(ports[1]).await.is_ok();
    if !matches!(scenario, Scenario::Refuse) {
        assert!(matches!(first, Err(TransportError::Timeout(_))) && tracked && live && sibling);
        if matches!(scenario, Scenario::QuitPending) {
            drop(service);
            gate.notify_one();
            assert_released(ports[0], ports[1]).await;
            assert!(!conn.is_disconnected());
            return;
        }
        let retry = matches!(scenario, Scenario::Retry);
        let mut pending = Box::pin(service.stop("first"));
        if retry {
            assert!(
                tokio::time::timeout(Duration::from_millis(50), &mut pending)
                    .await
                    .is_err()
            );
        }
        gate.notify_one();
        tokio::time::timeout(Duration::from_secs(3), async {
            while service.rule_state("first").is_some() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("late success must retire the old listener");
        let updates = service.subscribe();
        assert!(std::iter::from_fn(|| updates.try_recv().ok()).any(|state| {
            state.rule_id == "first"
                && state.status == PortForwardStatus::Inactive
                && state.bound_port.is_none()
        }));
        assert!(TcpStream::connect(ports[0]).await.is_err());
        assert!(TcpStream::connect(ports[1]).await.is_ok());
        let new = service
            .start_interactive(&rule("first"), &cfg, Some(conn.clone()), tx.clone())
            .await
            .unwrap();
        let rebuilt = (Ipv4Addr::LOCALHOST, new.bound_port.unwrap());
        if retry {
            pending.as_mut().await.unwrap();
        }
        drop(pending);
        assert_eq!(
            service.rule_state("first").unwrap().bound_port,
            new.bound_port
        );
        assert!(TcpStream::connect(rebuilt).await.is_ok());
        if retry {
            service.stop_all().await.unwrap();
            assert!(service.snapshot().await.is_empty());
        }
        drop(service);
        assert_released(rebuilt, ports[1]).await;
        assert!(!conn.is_disconnected());
        return;
    }
    let retry = service.stop("first").await;
    let closed = TcpStream::connect(ports[0]).await.is_err();
    assert!(
        first.is_err() && tracked && live && sibling && retry.is_ok() && closed,
        "{first:?} tracked={tracked} live={live} sibling={sibling} retry={retry:?} closed={closed}"
    );
    assert!(TcpStream::connect(ports[1]).await.is_ok());
    assert!(service.rule_state("first").is_none());
    service.stop("first").await.unwrap();
    service.stop("other").await.unwrap();
    assert!(TcpStream::connect(ports[1]).await.is_err());
}

async fn assert_released(first: (Ipv4Addr, u16), other: (Ipv4Addr, u16)) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while TcpStream::connect(first).await.is_ok() || TcpStream::connect(other).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("shutdown must release both listeners");
}

async fn start_peer(peer: Peer) -> SshConnectConfig {
    start_peers([peer]).await
}

async fn start_peers<const N: usize>(peers: [Peer; N]) -> SshConnectConfig {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "fixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    tokio::spawn(async move {
        let mut config = server::Config::default();
        config
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[7; 32]).into());
        let config = Arc::new(config);
        for peer in peers {
            let (stream, _) = listener.accept().await.unwrap();
            let session = server::run_stream(config.clone(), stream, peer).await.unwrap();
            let _ = session.await;
        }
    });
    cfg
}

#[tokio::test]
async fn stop_releases_local_and_dynamic_clients_before_delayed_open_returns() {
    use tokio::io::AsyncReadExt;
    for kind in [PortForwardKind::Local, PortForwardKind::Dynamic] {
        let (opening, origin) = tokio::sync::oneshot::channel();
        let release = Arc::new(tokio::sync::Notify::new());
        let cfg = start_peer(Peer {
            opening: Some(opening),
            delay: Some(release.clone()),
            ..Default::default()
        })
        .await;
        let service = SshPortForwardService::default();
        let (tx, _rx) = async_channel::unbounded();
        let conn = Arc::new(
            SshClientConnection::connect(&cfg, service.host_key_store.clone(), tx.clone())
                .await
                .unwrap(),
        );
        let rule = PortForwardRule {
            id: "delayed".into(),
            label: "delayed".into(),
            kind,
            bind_address: "localhost".into(),
            local_port: 0,
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(1),
            auto_reconnect: false,
        };
        let updates = service.subscribe();
        let active = service
            .start_interactive(&rule, &cfg, Some(conn.clone()), tx)
            .await
            .unwrap();
        let addr = (rule.bind_address.as_str(), active.bound_port.unwrap());
        let mut client = TcpStream::connect(addr).await.unwrap();
        let mut idle = None;
        if rule.kind == PortForwardKind::Dynamic {
            client
                .write_all(&[5, 1, 0, 5, 1, 0, 1, 127, 0, 0, 1, 0, 1])
                .await
                .unwrap();
            let mut ack = [0; 2];
            client.read_exact(&mut ack).await.unwrap();
            assert_eq!(ack, [5, 0]);
            let mut waiting = TcpStream::connect(addr).await.unwrap();
            waiting.write_all(&[5, 1, 0]).await.unwrap();
            waiting.read_exact(&mut ack).await.unwrap();
            idle = Some(waiting);
        }
        let observed = tokio::time::timeout(Duration::from_secs(2), origin)
            .await
            .unwrap()
            .unwrap();
        let source_port = if rule.kind == PortForwardKind::Local { addr.1 } else { 0 };
        assert_eq!(observed, ("localhost".into(), u32::from(source_port)));
        assert_eq!(
            service.rule_state("delayed").unwrap().active_connections,
            if idle.is_some() { 2 } else { 1 }
        );
        tokio::time::timeout(Duration::from_secs(2), service.stop("delayed"))
            .await
            .unwrap()
            .unwrap();
        let inactive = std::iter::from_fn(|| updates.try_recv().ok())
            .find(|event| event.status == PortForwardStatus::Inactive)
            .unwrap();
        assert_eq!(inactive.active_connections, 0, "{:?}", rule.kind);
        for mut stream in std::iter::once(client).chain(idle) {
            let n = tokio::time::timeout(Duration::from_secs(1), stream.read(&mut [0; 1]))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(n, 0);
        }
        release.notify_one();
        // A late SSH channel must not poison a different rule on the shared transport.
        let ch = tokio::time::timeout(
            Duration::from_secs(2),
            conn.open_direct_tcpip("127.0.0.1", 1, "127.0.0.1", 0),
        )
        .await
        .unwrap()
        .unwrap();
        let _ = ch.close().await;
    }
}

#[tokio::test]
async fn remote_stop_drains_connected_clients_before_inactive() {
    use tokio::io::AsyncReadExt;

    let (session, peer) = tokio::sync::oneshot::channel();
    let cfg = start_peer(Peer {
        session: Some(session),
        ..Default::default()
    })
    .await;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let rule = PortForwardRule {
        id: "reverse".into(),
        label: "reverse".into(),
        kind: PortForwardKind::Remote,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(listener.local_addr().unwrap().port()),
        auto_reconnect: false,
    };
    let service = SshPortForwardService::default();
    let updates = service.subscribe();
    let (tx, _rx) = async_channel::unbounded();
    let conn = Arc::new(
        SshClientConnection::connect(&cfg, service.host_key_store.clone(), tx.clone())
            .await
            .unwrap(),
    );
    let state = service
        .start_interactive(&rule, &cfg, Some(conn.clone()), tx)
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(5), async {
        let peer = peer.await.unwrap();
        let mut remote = peer
            .channel_open_forwarded_tcpip(
                "127.0.0.1",
                state.bound_port.unwrap().into(),
                "127.0.0.1",
                1,
            )
            .await
            .unwrap()
            .into_stream();
        let (mut local, _) = listener.accept().await.unwrap();
        assert!(service.stop(&rule.id).await.is_err());
        remote.write_all(b"a").await.unwrap();
        assert_eq!(local.read_u8().await.unwrap(), b'a');
        assert_eq!(service.rule_state(&rule.id).unwrap().active_connections, 1);

        service.stop(&rule.id).await.unwrap();
        let inactive = std::iter::from_fn(|| updates.try_recv().ok())
            .find(|event| event.status == PortForwardStatus::Inactive)
            .unwrap();
        assert_eq!(inactive.active_connections, 0);
        assert_eq!(local.read(&mut [0; 1]).await.unwrap(), 0);
        assert!(updates.try_recv().is_err());
        assert!(!conn.is_disconnected());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn stop_pending_remote_bind_discards_transport_before_late_ack() {
    let (pending, bound) = tokio::sync::oneshot::channel();
    let release = Arc::new(tokio::sync::Notify::new());
    let cfg = start_peer(Peer {
        pending_bind: Some(pending),
        delay: Some(release.clone()),
        ..Default::default()
    })
    .await;
    let service = SshPortForwardService::default();
    let (tx, _rx) = async_channel::unbounded();
    let conn = Arc::new(
        SshClientConnection::connect(&cfg, service.host_key_store.clone(), tx.clone())
            .await
            .unwrap(),
    );
    let rule = PortForwardRule {
        id: "pending".into(),
        label: "pending".into(),
        kind: PortForwardKind::Remote,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(1),
        auto_reconnect: true,
    };
    let ready = service.begin_interactive(&rule, &cfg, Some(conn.clone()), tx);
    let port = tokio::time::timeout(Duration::from_secs(3), bound)
        .await
        .unwrap()
        .unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(1), service.stop(&rule.id)).await;
    release.notify_one();
    stopped
        .expect("Stop must not wait for forwardIn acknowledgement")
        .unwrap();
    assert!(conn.is_disconnected());
    assert!(service.rule_state(&rule.id).is_none());
    assert!(matches!(
        ready.await,
        Err(_) | Ok(Err(TransportError::Cancelled))
    ));
    tokio::time::timeout(Duration::from_secs(3), async {
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_ok()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("discarded SSH transport must release the remote port");
}

#[tokio::test]
async fn saved_reconnect_changes_apply_before_disconnect_and_before_retry() {
    for enable_while_active in [true, false] {
        let cfg = start_peer(Peer::default()).await;
        let service = SshPortForwardService::default();
        let updates = service.subscribe();
        let (tx, _rx) = async_channel::unbounded();
        let conn = Arc::new(
            SshClientConnection::connect(&cfg, service.host_key_store.clone(), tx.clone())
                .await
                .unwrap(),
        );
        let rule = PortForwardRule {
            id: "live-edit".into(),
            label: "live-edit".into(),
            kind: PortForwardKind::Local,
            bind_address: "127.0.0.1".into(),
            local_port: 0,
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(1),
            auto_reconnect: !enable_while_active,
        };
        let active = service.start_interactive(&rule, &cfg, Some(conn.clone()), tx).await.unwrap();
        service.set_auto_reconnect(&rule.id, enable_while_active);
        assert_eq!(service.rule_state(&rule.id).unwrap().bound_port, active.bound_port);
        conn.disconnect().await.unwrap();
        let mut saw_retry = false;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let event = updates.recv().await.unwrap();
                match event.status {
                    PortForwardStatus::Reconnecting => {
                        assert!(enable_while_active && !saw_retry);
                        saw_retry = true;
                        service.set_auto_reconnect(&rule.id, false);
                        service.nudge_reconnecting();
                    }
                    PortForwardStatus::Inactive => break,
                    PortForwardStatus::Connecting if !saw_retry => {}
                    PortForwardStatus::Active => {}
                    other => panic!("unexpected status {other:?}"),
                }
            }
        }).await.unwrap();
        assert_eq!(saw_retry, enable_while_active);
        assert!(service.rule_state(&rule.id).is_none());
    }
}

#[tokio::test]
async fn network_recovery_resets_sleeping_and_in_flight_retries_without_restarting_stopped_rules() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = SshPortForwardService::default();
    let updates = service.subscribe();
    let rule = PortForwardRule {
        id: "offline".into(),
        label: "Offline".into(),
        kind: PortForwardKind::Dynamic,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: None,
        remote_port: None,
        auto_reconnect: true,
    };
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "fixture".into(),
        use_ssh_agent: false,
        ..Default::default()
    };
    let (tx, _rx) = async_channel::unbounded();
    let _ready = service.begin_interactive(&rule, &cfg, None, tx);
    let dial = || async {
        tokio::time::timeout(Duration::from_secs(1), listener.accept())
            .await.expect("recovery must interrupt the old timer").unwrap().0
    };
    let backoff = |attempt, seconds| {
        let updates = updates.clone();
        async move {
            let message = tokio::time::timeout(Duration::from_secs(1), async {
                loop {
                    let event = updates.recv().await.unwrap();
                    if event.status == PortForwardStatus::Reconnecting {
                        break event.error.unwrap();
                    }
                }
            }).await.unwrap();
            assert!(message.contains(&format!("attempt #{attempt}, next in {seconds}s")), "{message}");
        }
    };
    for (attempt, seconds) in [(1, 3), (2, 6), (3, 12), (4, 24), (5, 48), (6, 60)] {
        if attempt > 1 {
            service.nudge_reconnecting();
        }
        drop(dial().await);
        backoff(attempt, seconds).await;
    }
    service.network_restored();
    drop(dial().await);
    backoff(1, 3).await;

    service.nudge_reconnecting();
    let pending = dial().await;
    service.network_restored();
    drop(pending);
    backoff(1, 3).await;
    assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());

    service.set_auto_reconnect(&rule.id, false);
    service.network_restored();
    assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
    service.set_auto_reconnect(&rule.id, true);
    service.stop(&rule.id).await.unwrap();
    service.network_restored();
    assert!(service.rule_state(&rule.id).is_none());
    assert!(tokio::time::timeout(Duration::from_millis(100), listener.accept()).await.is_err());
}

#[tokio::test]
async fn remote_bind_rejection_can_recover_on_the_next_auto_reconnect() {
    let mut cfg = start_peers([
        Peer {
            deny_bind: true,
            ..Default::default()
        },
        Peer {
            refused: true,
            ..Default::default()
        },
    ])
    .await;
    cfg.single_channel_ssh = true;
    let service = SshPortForwardService::default();
    let updates = service.subscribe();
    let (tx, _rx) = async_channel::unbounded();
    let rule = PortForwardRule {
        id: "remote-retry".into(),
        label: "remote-retry".into(),
        kind: PortForwardKind::Remote,
        bind_address: "127.0.0.1".into(),
        local_port: 0,
        remote_host: Some("127.0.0.1".into()),
        remote_port: Some(1),
        auto_reconnect: true,
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let error = service
            .start_interactive(&rule, &cfg, None, tx)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("remote tcpip_forward"),
            "{error}"
        );
        let mut retries = 0;
        loop {
            let event = updates.recv().await.unwrap();
            match event.status {
                PortForwardStatus::Connecting => {}
                PortForwardStatus::Reconnecting => {
                    retries += 1;
                    assert_eq!(retries, 1);
                    service.nudge_reconnecting();
                }
                PortForwardStatus::Active => {
                    assert_eq!(retries, 1);
                    let addr = (Ipv4Addr::LOCALHOST, event.bound_port.unwrap());
                    TcpStream::connect(addr).await.unwrap();
                    service.stop(&rule.id).await.unwrap();
                    assert!(TcpStream::connect(addr).await.is_err());
                    break;
                }
                _ => panic!("unexpected state: {event:?}"),
            }
        }
    })
    .await
    .unwrap();
}
