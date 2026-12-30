use super::*;

#[tokio::test]
async fn socks5_connect_target_uses_binary_ipv6_except_for_zone_ids() {
    for host in [
        "[::1]",
        "[::ffff:192.0.2.1]",
        "2001:db8::1",
        "[fe80::1%en0]",
        "fe80::1%en0",
        "[not-an-ip]",
    ] {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let proxy = ProxyConfig {
            kind: ProxyKind::Socks5,
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            command: None,
            username: None,
            password: None,
        };
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&[5, 0]).await.unwrap();
            let mut header = [0; 4];
            stream.read_exact(&mut header).await.unwrap();
            assert_eq!(&header[..3], &[5, 1, 0]);
            let size = match header[3] {
                4 => 16,
                3 => usize::from(stream.read_u8().await.unwrap()),
                other => panic!("unexpected address type {other}"),
            };
            let mut address = vec![0; size];
            stream.read_exact(&mut address).await.unwrap();
            assert_eq!(stream.read_u16().await.unwrap(), 2222);
            let mut reply = vec![5, 0, 0, 1, 127, 0, 0, 1, 0, 22];
            reply.extend_from_slice(b"SSH-2.0-test\r\n");
            stream.write_all(&reply).await.unwrap();
            (header[3], address)
        });
        let config = SshConnectConfig {
            hostname: host.into(),
            port: 2222,
            connect_timeout_secs: 2,
            ..Default::default()
        };
        let (tx, _rx) = async_channel::unbounded();
        let mut channel = dial_base_stream(&config, Some(&proxy), &tx, 0, 1)
            .await
            .unwrap();
        let mut banner = String::new();
        channel.stream.read_to_string(&mut banner).await.unwrap();
        assert_eq!(banner, "SSH-2.0-test\r\n");
        let (kind, bytes) = server.await.unwrap();
        if host.contains('%') || host == "[not-an-ip]" {
            assert_eq!(kind, 3, "{host}");
            assert_eq!(bytes, host.as_bytes());
        } else {
            assert_eq!(kind, 4, "{host}");
            let ip: std::net::Ipv6Addr = host.trim_matches(['[', ']']).parse().unwrap();
            assert_eq!(bytes, ip.octets());
        }
    }
}

async fn assert_proxy_failure(kind: ProxyKind, port: u16, expected: &str) {
    let config = SshConnectConfig {
        hostname: "target.invalid".into(),
        port: 22,
        connect_timeout_secs: 2,
        proxy: Some(ProxyConfig {
            kind,
            host: "127.0.0.1".into(),
            port,
            command: None,
            username: None,
            password: None,
        }),
        ..Default::default()
    };
    let (tx, rx) = async_channel::unbounded();
    let error =
        SshClientConnection::connect(&config, Arc::new(InMemoryHostKeyStore::default()), tx)
            .await
            .err()
            .expect("proxy must fail before SSH login");
    assert_eq!(error.ssh_connection_message(), expected);
    let mut details = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TransportEvent::ConnectionProgress(progress) = event {
            if progress.stage == ConnectionStage::Error {
                details.push(progress.detail.unwrap());
            }
        }
    }
    assert_eq!(details, [expected]);
}

#[tokio::test]
async fn proxy_refusal_identifies_the_proxy_endpoint_in_terminal_and_progress() {
    for kind in [ProxyKind::Http, ProxyKind::Socks5] {
        // A bound but non-listening socket can time out on macOS. Close the
        // listener first, just like a proxy process that has stopped.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert_proxy_failure(kind, addr.port(), &format!("connect ECONNREFUSED {addr}")).await;
    }
}

#[tokio::test]
async fn http_proxy_error_preserves_latin1_reason_without_disclosing_headers() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while find_http_header_end(&request).is_none() {
            assert_ne!(peer.read_buf(&mut request).await.unwrap(), 0);
        }
        assert!(request.starts_with(b"CONNECT target.invalid:22 HTTP/1.1\r\n"));
        peer.write_all(b"HTTP/1.1 403 Acc\xe8s refus\xe9\r\nX-Test: private\r\n\r\n")
            .await
            .unwrap();
    });
    assert_proxy_failure(
        ProxyKind::Http,
        port,
        "HTTP proxy error: HTTP/1.1 403 Accès refusé",
    )
    .await;
    server.await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn proxy_command_auth_deadline_starts_after_the_first_server_byte() {
    // The command waits for our SSH identification, then takes longer than
    // auth_timeout to establish its tunnel. The peer stalls in key exchange.
    let config = SshConnectConfig {
        hostname: "fixture.test".into(),
        port: 22,
        username: "fixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        connect_timeout_secs: 4,
        auth_timeout_secs: 1,
        proxy: Some(ProxyConfig {
            kind: ProxyKind::Command,
            command: Some(r"read line; sleep 1.2; printf 'SSH-2.0-local\r\n'; exec sleep 5".into()),
            host: String::new(),
            port: 0,
            username: None,
            password: None,
        }),
        ..Default::default()
    };
    let (tx, rx) = async_channel::unbounded();
    let start = tokio::time::Instant::now();
    let error =
        SshClientConnection::connect(&config, Arc::new(InMemoryHostKeyStore::default()), tx)
            .await
            .err()
            .expect("stalled SSH handshake");
    assert!(
        matches!(error, TransportError::Timeout(ref msg) if msg.contains("SSH handshake")),
        "{error}"
    );
    assert!(start.elapsed() >= Duration::from_secs(2));
    let mut stages = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TransportEvent::ConnectionProgress(progress) = event {
            stages.push(progress.stage);
        }
    }
    assert_eq!(
        stages,
        [
            ConnectionStage::Connecting,
            ConnectionStage::TcpConnected,
            ConnectionStage::Error
        ]
    );
}

#[tokio::test]
async fn openvpn_missing_file_blocks_ssh_before_tcp_ready() {
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let proxy = ProxyConfig {
        kind: ProxyKind::OpenVpn,
        host: dir.path().join("missing.ovpn").display().to_string(),
        port: 0,
        command: None,
        username: None,
        password: None,
    };
    let config = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        ..Default::default()
    };
    let (tx, rx) = async_channel::unbounded();
    let result = dial_base_stream(&config, Some(&proxy), &tx, 0, 1).await;
    assert!(matches!(result, Err(TransportError::Connect(msg)) if msg.contains("OpenVPN")));
    assert!(rx.is_empty());
    assert!(tokio::time::timeout(Duration::from_millis(50), listener.accept()).await.is_err());
}
