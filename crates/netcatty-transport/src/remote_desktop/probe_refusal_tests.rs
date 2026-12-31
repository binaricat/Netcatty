use super::*;
use tokio::net::TcpListener;

async fn request(stream: &mut TcpStream) -> Vec<u8> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).await.unwrap();
    let size = u16::from_be_bytes([header[2], header[3]]) as usize;
    let mut packet = vec![0; size];
    packet[..4].copy_from_slice(&header);
    stream.read_exact(&mut packet[4..]).await.unwrap();
    packet
}

fn reply(kind: u8, value: u32) -> Vec<u8> {
    let mut bytes = vec![3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, kind, 0, 8, 0];
    bytes.extend_from_slice(&value.to_le_bytes());
    bytes
}

#[cfg(windows)]
#[tokio::test]
async fn windows_probe_and_session_retry_only_an_nla_handshake_failure() {
    for probe_only in [true, false] {
        // Fatal handshake_failure (40) versus bad_certificate (42).
        for (selected, alert, retry) in [(2, 40, true), (2, 42, false), (1, 40, false)] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                request(&mut stream).await;
                stream.write_all(&reply(2, selected)).await.unwrap();
                let mut header = [0; 5];
                stream.read_exact(&mut header).await.unwrap();
                assert_eq!(header[0], 22);
                let len = u16::from_be_bytes([header[3], header[4]]);
                stream.read_exact(&mut vec![0; usize::from(len)]).await.unwrap();
                stream.write_all(&[21, 3, 3, 0, 2, 2, alert]).await.unwrap();
                if retry {
                    let (mut second, _) = listener.accept().await.unwrap();
                    let req = request(&mut second).await;
                    assert!(matches!(&req[req.len() - 4..], [2 | 10, 0, 0, 0]));
                    // A server trying to drop NLA must not receive Client Info.
                    second.write_all(&reply(2, 1)).await.unwrap();
                    assert_eq!(second.read(&mut [0]).await.unwrap(), 0);
                }
            };
            let client = async {
                if probe_only {
                    let (tx, _) = async_channel::unbounded();
                    let protocol = ProbeProtocol::Rdp { security: RdpSecurityMode::Auto, load_balance_info: None };
                    probe(DesktopRoute::Direct, None, "127.0.0.1", port, protocol, tx).await.unwrap_err()
                } else {
                    let cfg = RdpConfig { hostname: "127.0.0.1".into(), port, ..Default::default() };
                    RdpSession::connect(cfg).await.err().expect("handshake must fail")
                }
            };
            tokio::time::timeout(Duration::from_secs(4), async { tokio::join!(server, client) }).await.unwrap();
            assert!(tokio::time::timeout(Duration::from_millis(50), listener.accept()).await.is_err());
        }
    }
}

#[tokio::test]
async fn unexpected_standard_selection_stops_before_login_without_redial() {
    for security in [
        RdpSecurityMode::Auto,
        RdpSecurityMode::Nla,
        RdpSecurityMode::Tls,
    ] {
        for response in [reply(2, 0), vec![3, 0, 0, 11, 6, 0xd0, 0, 0, 0, 0, 0]] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let cfg = RdpConfig {
                hostname: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                username: "fixture".into(),
                security,
                connect_timeout_secs: 1,
                ..Default::default()
            };
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let packet = request(&mut stream).await;
                assert_ne!(&packet[packet.len() - 4..], &[0; 4]);
                stream.write_all(&response).await.unwrap();
                assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
            };
            let (_, result) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(server, RdpSession::connect(cfg))
            })
            .await
            .unwrap();
            let error = result
                .err()
                .expect("unexpected standard selection must fail");
            assert!(
                error.to_string().contains("stopped before login"),
                "{error}"
            );
            assert!(
                tokio::time::timeout(Duration::from_millis(10), listener.accept())
                    .await
                    .is_err()
            );
        }
    }
}

#[tokio::test]
async fn auto_standard_requires_a_fresh_decision_before_gcc_even_if_cert_checks_are_off() {
    for decision in [Some(false), None, Some(true)] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let cfg = RdpConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "fixture".into(),
            password: Some("synthetic".into()),
            accept_invalid_certs: true,
            ..Default::default()
        };
        let (tx, rx) = async_channel::unbounded();
        let server = async {
            let (mut first, _) = listener.accept().await.unwrap();
            request(&mut first).await;
            first.write_all(&reply(3, 2)).await.unwrap();
            let (mut standard, _) = listener.accept().await.unwrap();
            request(&mut standard).await;
            standard.write_all(&reply(2, 0)).await.unwrap();
            loop {
                if let RemoteDesktopEvent::StandardSecurityPrompt {
                    hostname,
                    port: target,
                    respond,
                } = rx.recv().await.unwrap()
                {
                    assert_eq!((hostname.as_str(), target), ("127.0.0.1", port));
                    if let Some(accept) = decision {
                        respond.send(accept).await.unwrap();
                    }
                    break;
                }
            }
            if decision == Some(true) {
                let gcc = request(&mut standard).await;
                assert!(gcc.windows(8).any(|w| w == [2, 0xc0, 12, 0, 0x1b, 0, 0, 0]));
            } else {
                assert_eq!(standard.read(&mut [0]).await.unwrap(), 0);
            }
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(server, RdpSession::connect_with_handshake_events(cfg, tx))
        })
        .await
        .unwrap();
        let error = result.err().expect("server stopped before activation");
        if decision == Some(true) {
            assert!(
                error.to_string().contains("MCS Connect-Response"),
                "{error}"
            );
        } else {
            assert!(matches!(error, TransportError::Cancelled));
        }
    }
}

#[tokio::test]
async fn desktop_probe_names_negotiation_rejections_without_sending_credentials() {
    for (code, name) in [
        (1, "SSL_REQUIRED_BY_SERVER"),
        (2, "SSL_NOT_ALLOWED_BY_SERVER"),
        (3, "SSL_CERT_NOT_ON_SERVER"),
        (4, "INCONSISTENT_FLAGS"),
        (5, "HYBRID_REQUIRED_BY_SERVER"),
        (6, "SSL_WITH_USER_AUTH_REQUIRED_BY_SERVER"),
        (123, "code 123"),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(
                request(&mut stream).await,
                build_x224_connection_request(1, "")
            );
            stream.write_all(&reply(3, code)).await.unwrap();
            assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
        };
        let protocol = ProbeProtocol::Rdp {
            security: RdpSecurityMode::Tls,
            load_balance_info: None,
        };
        let client = probe(
            DesktopRoute::Direct,
            None,
            "127.0.0.1",
            port,
            protocol,
            async_channel::unbounded().0,
        );
        let (_, result) = tokio::join!(server, client);
        let error = result.unwrap_err().to_string();
        assert!(error.contains(name), "{error}");
    }
}

#[tokio::test]
async fn desktop_probe_preserves_vnc_rejection_even_when_explanation_truncated() {
    for version in [3, 8] {
        for (detail, expected) in [
            (&[][..], "Server rejected connection"),
            (&[0, 0, 0, 7, 42][..], "Server rejected connection"),
            (&[0, 0, 0, 4, b' ', b'N', b'o', b' '][..], "No"),
        ] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream
                    .write_all(format!("RFB 003.00{version}\n").as_bytes())
                    .await
                    .unwrap();
                stream.read_exact(&mut [0; 12]).await.unwrap();
                stream
                    .write_all(if version == 3 { &[0; 4] } else { &[0] })
                    .await
                    .unwrap();
                stream.write_all(detail).await.unwrap();
                stream.shutdown().await.unwrap();
                assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
            };
            let client = probe(
                DesktopRoute::Direct,
                None,
                "127.0.0.1",
                port,
                ProbeProtocol::Vnc,
                async_channel::unbounded().0,
            );
            let (_, result) = tokio::join!(server, client);
            let error = result.unwrap_err().to_string();
            assert!(error.ends_with(expected), "{error}");
        }
    }
}
