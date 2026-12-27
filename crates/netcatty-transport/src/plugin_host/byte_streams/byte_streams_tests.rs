use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

// Self-signed ECDSA P-256 test certificate (/CN=vnc-test.local) and PKCS#8 key.
const TEST_CERT_B64: &str = "MIIBijCCAS+gAwIBAgIUME6/So0d8bclEppocAyOnvD9uEYwCgYIKoZIzj0EAwIwGTEXMBUGA1UEAwwOdm5jLXRlc3QubG9jYWwwIBcNMjYxMjE3MDIxOTMwWhgPMjEyNjExMjMwMjE5MzBaMBkxFzAVBgNVBAMMDnZuYy10ZXN0LmxvY2FsMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE8s91WHIxmrFv3uNCrXnoFxKhbadmvzFMxuj/VnRavAr0iRiEqN9oZ4i7JN33KnxeYRdnVS1bZFcj4Y+HM/xagqNTMFEwHQYDVR0OBBYEFHahQu4xIxNzNmGxSGOF3+TKG/SAMB8GA1UdIwQYMBaAFHahQu4xIxNzNmGxSGOF3+TKG/SAMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSQAwRgIhAIfvUelpjzIaSGjA3R50wjKrai99M+x0zBWdRP+doZeXAiEAuZuxja0UDE0eX0cR6zmtk6JEqFZ52Ux9RgAPEUKf884=";
const TEST_KEY_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg2JPCEqpSc6Qy+HRKdJBV3gLBaFiT53oI+5FPm5wbD/6hRANCAATyz3VYcjGasW/e40KteegXEqFtp2a/MUzG6P9WdFq8CvSJGISo32hniLsk3fcqfF5hF2dVLVtkVyPhj4cz/FqC";

fn test_tls_acceptor() -> TlsAcceptor {
    let cert = CertificateDer::from(STANDARD.decode(TEST_CERT_B64).unwrap());
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
        STANDARD.decode(TEST_KEY_B64).unwrap(),
    ));
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)
    .unwrap();
    TlsAcceptor::from(Arc::new(cfg))
}

#[test]
fn endpoint_canonicalization_and_ssrf_guards() {
    let pg = endpoint::canonicalize_stream_endpoint("tcp://DB.Example.COM:5432").unwrap();
    assert_eq!(pg.endpoint, "tcp://db.example.com:5432");
    assert_eq!(pg.transport, StreamTransport::Tcp);
    assert_eq!(pg.port, 5432);

    let v6 = endpoint::canonicalize_stream_endpoint("tls://[0:0:0:0:0:0:0:1]:6379").unwrap();
    assert_eq!(v6.endpoint, "tls://[::1]:6379");
    assert_eq!(v6.transport, StreamTransport::Tls);

    for bad in [
        "http://example.com:80",
        "tcp://user@example.com:5432",
        "tcp://example.com:5432/path",
        "tcp://example.com:0",
        "tcp://example.com:05432",
        "tcp://example.com:70000",
        "tcp://0127.0.0.1:5432",
        "tcp://-bad.example.com:5432",
    ] {
        assert!(
            endpoint::canonicalize_stream_endpoint(bad).is_err(),
            "expected invalid endpoint: {bad}"
        );
    }

    assert!(endpoint::is_unconditionally_blocked_ip(
        "169.254.169.254".parse().unwrap()
    ));
    assert!(endpoint::is_unconditionally_blocked_ip(
        "::ffff:169.254.169.254".parse().unwrap()
    ));
    assert!(endpoint::is_unconditionally_blocked_ip(
        "fe80::1".parse().unwrap()
    ));
    assert!(endpoint::is_unconditionally_blocked_ip(
        "224.0.0.1".parse().unwrap()
    ));
    assert!(endpoint::is_loopback_ip("::ffff:127.0.0.1".parse().unwrap()));
    assert!(!endpoint::is_unconditionally_blocked_ip(
        "127.0.0.1".parse().unwrap()
    ));
}

#[tokio::test]
async fn direct_tcp_loopback_echo_chunking_and_eof() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        loop {
            let n = sock.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            sock.write_all(&buf[..n]).await.unwrap();
        }
        let _ = sock.shutdown().await;
    });

    let broker = ByteStreamBroker::default();
    let stop = CancellationToken::new();

    // Without host-verified local_approved, loopback MUST be blocked even if plugin passes allowLocal: true!
    let denied = broker
        .connect_direct(
            "com.example.db",
            1,
            &json!({
                "endpoint": format!("tcp://127.0.0.1:{}", addr.port()),
                "allowLocal": true,
            }),
            false,
            stop.clone(),
        )
        .await;
    assert!(denied.is_err());

    let opened = broker
        .connect_direct(
            "com.example.db",
            1,
            &json!({
                "endpoint": format!("tcp://127.0.0.1:{}", addr.port()),
                "allowLocal": true,
            }),
            true,
            stop,
        )
        .await
        .unwrap();
    assert_eq!(broker.active_count(), 1);

    // Send > 64 KiB payload to verify internal chunking + full echo.
    let payload: Vec<u8> = (0..100_000).map(|i| (i % 251) as u8).collect();
    let write_broker = &broker;
    let handle = opened.handle_id.clone();

    let (write_res, read_all) = tokio::join!(
        async {
            write_broker
                .write("com.example.db", 1, &handle, payload.clone())
                .await
                .unwrap();
            write_broker
                .end_write("com.example.db", 1, &handle)
                .await
                .unwrap();
        },
        async {
            let mut got = Vec::new();
            while let Some(chunk) = write_broker
                .read("com.example.db", 1, &handle)
                .await
                .unwrap()
            {
                got.extend_from_slice(&chunk);
            }
            got
        }
    );
    let _ = write_res;
    assert_eq!(read_all, payload);

    // Cross-plugin isolation check
    assert!(broker.read("other.plugin", 1, &handle).await.is_err());

    broker.close("com.example.db", 1, &handle);
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(broker.active_count(), 0);
}

#[tokio::test]
async fn direct_tls_and_inband_starttls_with_aws_lc_rs() {
    let acceptor = test_tls_acceptor();

    // 1. Direct TLS server
    let tls_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tls_port = tls_listener.local_addr().unwrap().port();
    let acc1 = acceptor.clone();
    tokio::spawn(async move {
        for _ in 0..2 {
            let Ok((tcp, _)) = tls_listener.accept().await else {
                break;
            };
            let acc = acc1.clone();
            tokio::spawn(async move {
                if let Ok(mut tls) = acc.accept(tcp).await {
                    let mut buf = [0u8; 64];
                    if let Ok(n) = tls.read(&mut buf).await {
                        let _ = tls.write_all(&buf[..n]).await;
                    }
                }
            });
        }
    });

    let broker = ByteStreamBroker::default();
    let stop = CancellationToken::new();

    // Reject untrusted self-signed when allowSelfSigned is false
    let rejected = broker
        .connect_direct(
            "com.example.db",
            1,
            &json!({
                "endpoint": format!("tls://127.0.0.1:{tls_port}"),
                "allowLocal": true,
                "servername": "vnc-test.local",
                "allowSelfSigned": false,
            }),
            true,
            stop.clone(),
        )
        .await;
    assert!(rejected.is_err());

    // Succeed when allowSelfSigned is true
    let opened = broker
        .connect_direct(
            "com.example.db",
            1,
            &json!({
                "endpoint": format!("tls://127.0.0.1:{tls_port}"),
                "allowLocal": true,
                "servername": "vnc-test.local",
                "allowSelfSigned": true,
            }),
            true,
            stop.clone(),
        )
        .await
        .unwrap();
    broker
        .write("com.example.db", 1, &opened.handle_id, b"hello-tls".to_vec())
        .await
        .unwrap();
    let echoed = broker
        .read("com.example.db", 1, &opened.handle_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(echoed, b"hello-tls");
    broker.close("com.example.db", 1, &opened.handle_id);

    // 2. In-band STARTTLS server (like PostgreSQL SSLRequest -> 'S' -> TLS handshake)
    let starttls_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let starttls_port = starttls_listener.local_addr().unwrap().port();
    let acc2 = acceptor.clone();
    tokio::spawn(async move {
        let (mut tcp, _) = starttls_listener.accept().await.unwrap();
        let mut req = [0u8; 8];
        tcp.read_exact(&mut req).await.unwrap();
        assert_eq!(&req, b"STARTTLS");
        tcp.write_all(b"S").await.unwrap();
        let mut tls = acc2.accept(tcp).await.unwrap();
        let mut msg = [0u8; 10];
        tls.read_exact(&mut msg).await.unwrap();
        tls.write_all(&msg).await.unwrap();
    });

    let plain = broker
        .connect_direct(
            "com.example.db",
            1,
            &json!({
                "endpoint": format!("tcp://127.0.0.1:{starttls_port}"),
                "allowLocal": true,
            }),
            true,
            stop,
        )
        .await
        .unwrap();
    broker
        .write("com.example.db", 1, &plain.handle_id, b"STARTTLS".to_vec())
        .await
        .unwrap();
    let ack = broker
        .read("com.example.db", 1, &plain.handle_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ack, b"S");

    let upgraded = broker
        .upgrade_tls(
            "com.example.db",
            1,
            &plain.handle_id,
            &json!({ "servername": "vnc-test.local", "allowSelfSigned": true }),
        )
        .await
        .unwrap();
    assert_eq!(upgraded["upgraded"], true);
    assert!(upgraded["fingerprint256"].as_str().is_some());

    broker
        .write("com.example.db", 1, &plain.handle_id, b"pg-secret!".to_vec())
        .await
        .unwrap();
    let sec_echo = broker
        .read("com.example.db", 1, &plain.handle_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sec_echo, b"pg-secret!");
    broker.close("com.example.db", 1, &plain.handle_id);
}

#[tokio::test]
async fn quotas_idle_timeout_and_release_plugin_teardown() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });

    let broker = ByteStreamBroker::new(ByteStreamLimits {
        connections_per_runtime: 2,
        idle_timeout: Duration::from_millis(120),
        ..ByteStreamLimits::default()
    });
    let stop = CancellationToken::new();
    let params = json!({
        "endpoint": format!("tcp://127.0.0.1:{port}"),
        "allowLocal": true,
    });
    let a = broker
        .connect_direct("com.example.db", 1, &params, true, stop.clone())
        .await
        .unwrap();
    let _b = broker
        .connect_direct("com.example.db", 1, &params, true, stop.clone())
        .await
        .unwrap();
    // 3rd exceeds per-runtime quota
    let third = broker
        .connect_direct("com.example.db", 1, &params, true, stop.clone())
        .await;
    assert_eq!(
        third.unwrap_err(),
        "Byte stream connection limit exceeded"
    );

    // Idle timeout aborts blocked read cleanly
    let err = broker
        .read("com.example.db", 1, &a.handle_id)
        .await
        .unwrap_err();
    assert_eq!(err, "Byte stream idle timeout");

    // Release plugin tears down all remaining streams immediately
    broker.release_plugin("com.example.db");
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(broker.active_count(), 0);
}

#[tokio::test]
async fn http_request_loopback_and_ssrf_block() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0u8; 1024];
        let _ = sock.read(&mut req).await;
        let resp = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"rows\":42}";
        let _ = sock.write_all(resp).await;
    });

    let stop = CancellationToken::new();
    let res = http::execute_http_request(
        &json!({
            "url": format!("http://127.0.0.1:{port}/query"),
            "method": "POST",
            "headers": { "X-DB": "clickhouse" },
            "body": { "encoding": "utf8", "data": "SELECT 42" },
            "timeoutMs": 5000,
        }),
        true,
        stop.clone(),
    )
    .await
    .unwrap();
    assert_eq!(res["status"], 200);
    assert_eq!(res["headers"]["content-type"], "application/json");
    let decoded = STANDARD
        .decode(res["body"]["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(decoded, br#"{"rows":42}"#);

    // Cloud metadata IP must ALWAYS be blocked even with allow_local=true
    let blocked = http::execute_http_request(
        &json!({ "url": "http://169.254.169.254/latest/meta-data/", "method": "GET" }),
        true,
        stop,
    )
    .await;
    assert!(blocked.is_err());
}

#[tokio::test]
async fn ssh_tunnel_loopback_direct_tcpip_end_to_end() {
    exercise_tunnel(false, false).await;
}

#[tokio::test]
async fn ssh_tunnel_loopback_direct_tcpip_end_to_end_external_revoke() {
    exercise_tunnel(true, false).await;
}

#[tokio::test]
async fn ssh_tunnel_loopback_direct_tcpip_temporary_selection_external_revoke() {
    exercise_tunnel(true, true).await;
}

async fn exercise_tunnel(external: bool, temporary: bool) {
    use russh::keys::{PrivateKey, ssh_key::private::Ed25519Keypair};
    use russh::server::{Auth, ChannelOpenHandle, Msg, Server as _, Session};

    // 1. Backend "DB" TCP echo server on loopback
    let db_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let db_port = db_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = db_listener.accept().await.unwrap();
        let mut buf = [0u8; 256];
        while let Ok(n) = sock.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let _ = sock.write_all(&buf[..n]).await;
        }
    });

    // 2. Real loopback russh server supporting direct-tcpip forwarding
    struct TunnelServer;
    struct TunnelHandler;

    impl russh::server::Server for TunnelServer {
        type Handler = TunnelHandler;
        fn new_client(&mut self, _: Option<SocketAddr>) -> Self::Handler {
            TunnelHandler
        }
    }

    impl russh::server::Handler for TunnelHandler {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_direct_tcpip(
            &mut self,
            channel: russh::Channel<Msg>,
            host_to_connect: &str,
            port_to_connect: u32,
            _originator_address: &str,
            _originator_port: u32,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            let mut remote = TcpStream::connect((host_to_connect, port_to_connect as u16))
                .await
                .map_err(|_| russh::Error::Disconnect)?;
            reply.accept().await;
            let mut ssh_stream = channel.into_stream();
            tokio::spawn(async move {
                let _ = tokio::io::copy_bidirectional(&mut ssh_stream, &mut remote).await;
            });
            Ok(())
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[77u8; 32]).into();
    let mut srv_cfg = russh::server::Config::default();
    srv_cfg.server_id = russh::SshId::Standard("SSH-2.0-OpenSSH_9.6".into());
    srv_cfg.keys.push(host_key);
    let srv_cfg = Arc::new(srv_cfg);
    let ssh_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ssh_port = ssh_listener.local_addr().unwrap().port();
    let srv_task = tokio::spawn(async move {
        let mut srv = TunnelServer;
        let _ = srv.run_on_socket(srv_cfg, &ssh_listener).await;
    });

    let ssh_cfg = SshConnectConfig {
        session_id: "plugin-tunnel-test".into(),
        hostname: "127.0.0.1".into(),
        port: ssh_port,
        username: "dbuser".into(),
        auth_method: crate::types::SshAuthMethod::Password,
        password: Some("secret-never-exposed".into()),
        host_key_policy: crate::types::HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let store: Arc<dyn HostKeyStore> = Arc::new(crate::ssh::InMemoryHostKeyStore::default());
    let broker = ByteStreamBroker::default();
    let stop = CancellationToken::new();

    let dir = tempfile::tempdir().unwrap();
    let grants = Arc::new(crate::plugin_host::HostBindings::load(
        dir.path(), "external-fixture", CancellationToken::new(),
    ));
    let scope = format!("tcp://127.0.0.1:{db_port}");
    let picker = grants.begin_picker().unwrap();
    let selection = grants.select_for_picker(&[("db".into(), "fixture".into())], false, &[], &picker).unwrap();
    drop(picker);
    let token = (!temporary).then(|| grants.remember_tunnel(&selection[0].0, &scope).unwrap());
    grants.observe_revocations(&tokio::runtime::Handle::current());
    if let Some(token) = &token {
        assert!(grants.watch_host(token).is_none());
        assert!(grants.watch_tunnel(token, "tcp://other:3306").is_none());
    }
    let opened = broker
        .connect_via_ssh(
            "com.example.db",
            1,
            ssh_cfg,
            store,
            &json!({ "endpoint": format!("tcp://127.0.0.1:{db_port}") }),
            token.clone(),
            stop,
        )
        .await
        .unwrap();
    assert_eq!(opened.host_binding_token, token);
    if let Some(token) = &token {
        let watch = grants.watch_tunnel(token, &scope).unwrap();
        assert!(broker.bind_revocation("com.example.db", 2, &opened.handle_id, watch.clone()).is_err());
        broker.bind_revocation("com.example.db", 1, &opened.handle_id, watch).unwrap();
    } else {
        let authority = grants.verified_selection(&selection[0].0).unwrap();
        assert!(broker.bind_selection("com.example.db", 2, &opened.handle_id, authority.clone()).is_err());
        broker.bind_selection("com.example.db", 1, &opened.handle_id, authority).unwrap();
        // Replacing the picker batch must not orphan a running connection.
        let next = grants.begin_picker().unwrap();
        grants.select_for_picker(&[("other".into(), "another".into())], false, &[], &next).unwrap();
        drop(next);
        assert!(grants.verified_selection(&selection[0].0).is_err());
    }
    assert_eq!(broker.active_count(), 1);

    broker
        .write("com.example.db", 1, &opened.handle_id, b"SELECT 1;".to_vec())
        .await
        .unwrap();
    let echoed = broker
        .read("com.example.db", 1, &opened.handle_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(echoed, b"SELECT 1;");

    if external {
        if temporary {
            std::fs::write(dir.path().join("temporary-selection.fixture"), []).unwrap();
        }
        crate::plugin_host::bindings::revoke_in_child(dir.path(), token.as_deref().unwrap_or("clear-fixture"));
        tokio::time::timeout(Duration::from_secs(4), async {
            while broker.active_count() != 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.expect("revoked tunnel remained open");
        if let Some(token) = token {
            assert!(grants.resolve_tunnel(&token, &scope).is_none());
        } else {
            assert!(!dir.path().join("host-bindings.json").exists());
        }
        assert!(broker.write("com.example.db", 1, &opened.handle_id, b"late".to_vec()).await.is_err());
    } else {
        broker.close("com.example.db", 1, &opened.handle_id);
    }
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(broker.active_count(), 0);
    srv_task.abort();
}
