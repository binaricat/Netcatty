use super::*;
use crate::remote_desktop::probe::{probe_with_cancel, ProbeOptions, ProbeProtocol};
use crate::remote_desktop::DesktopRoute;
use crate::types::{RdpSecurityMode, RemoteDesktopEvent};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct TestCert {
    _dir: tempfile::TempDir,
    cert_pem: std::path::PathBuf,
    key_pem: std::path::PathBuf,
    der: Vec<u8>,
    fingerprint: String,
}

fn generate_self_signed_rsa_cert() -> TestCert {
    let dir = tempfile::tempdir().expect("tempdir");
    let cert_pem = dir.path().join("cert.pem");
    let key_pem = dir.path().join("key.pem");
    let cert_der = dir.path().join("cert.der");

    let status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key_pem.to_str().unwrap(),
            "-out",
            cert_pem.to_str().unwrap(),
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn openssl req");
    assert!(status.success(), "openssl req failed");

    let status = Command::new("openssl")
        .args([
            "x509",
            "-in",
            cert_pem.to_str().unwrap(),
            "-outform",
            "DER",
            "-out",
            cert_der.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn openssl x509");
    assert!(status.success(), "openssl x509 failed");

    let der = std::fs::read(&cert_der).expect("read cert.der");
    let fingerprint = format_sha256_fingerprint(&der);
    TestCert {
        _dir: dir,
        cert_pem,
        key_pem,
        der,
        fingerprint,
    }
}

fn pick_ephemeral_port() -> u16 {
    let sock = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind ephemeral port");
    sock.local_addr().unwrap().port()
}

fn spawn_openssl_server(cert: &TestCert, extra_args: &[&str]) -> (u16, ChildGuard) {
    let port = pick_ephemeral_port();
    let mut cmd = Command::new("openssl");
    cmd.args([
        "s_server",
        "-accept",
        &format!("127.0.0.1:{port}"),
        "-cert",
        cert.cert_pem.to_str().unwrap(),
        "-key",
        cert.key_pem.to_str().unwrap(),
        "-rev",
    ])
    .args(extra_args)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd.spawn().expect("spawn openssl s_server");
    let stdout = child.stdout.take().expect("s_server stdout");
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let mut signaled = false;
        while let Ok(n) = reader.read_line(&mut line) {
            if n == 0 {
                break;
            }
            if !signaled && line.trim() == "ACCEPT" {
                let _ = ready_tx.send(());
                signaled = true;
            }
            line.clear();
        }
    });
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("openssl s_server did not reach ACCEPT");
    (port, ChildGuard(child))
}

async fn spawn_x224_tls_bridge(tls_port: u16) -> (u16, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let rdp_port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_bg = Arc::clone(&accepts);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut client, _)) = listener.accept().await else {
                break;
            };
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut hdr = [0u8; 4];
                if client.read_exact(&mut hdr).await.is_err() {
                    return;
                }
                let size = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
                if size < 11 {
                    return;
                }
                let mut rest = vec![0u8; size - 4];
                if client.read_exact(&mut rest).await.is_err() {
                    return;
                }
                // X.224 Connection Confirm selecting RDP_PROTO_TLS (1).
                let confirm = [
                    3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0, 1, 0, 0, 0,
                ];
                if client.write_all(&confirm).await.is_err() {
                    return;
                }
                let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", tls_port)).await else {
                    return;
                };
                let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            });
        }
    });
    (rdp_port, accepts, handle)
}

#[test]
fn non_ip_sni_hostname_and_rustls_server_name_rules() {
    assert_eq!(sni_hostname("127.0.0.1"), None);
    assert_eq!(sni_hostname("10.20.30.40"), None);
    assert_eq!(sni_hostname("::1"), None);
    assert_eq!(sni_hostname("[::1]"), None);
    assert_eq!(sni_hostname("fe80::1%eth0"), None);
    assert_eq!(sni_hostname("[fe80::1%eth0]"), None);
    assert_eq!(sni_hostname(""), None);
    assert_eq!(sni_hostname("   "), None);
    assert_eq!(sni_hostname("bad\0host"), None);
    assert_eq!(
        sni_hostname("rdp.example.com").as_deref(),
        Some("rdp.example.com")
    );
    assert_eq!(
        sni_hostname(" win-host.internal ").as_deref(),
        Some("win-host.internal")
    );

    assert!(matches!(
        rustls_server_name("127.0.0.1").unwrap(),
        ServerName::IpAddress(_)
    ));
    assert!(matches!(
        rustls_server_name("[::1]").unwrap(),
        ServerName::IpAddress(_)
    ));
    assert!(matches!(
        rustls_server_name("fe80::1%eth0").unwrap(),
        ServerName::IpAddress(_)
    ));
    assert!(matches!(
        rustls_server_name("rdp.example.com").unwrap(),
        ServerName::DnsName(_)
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn real_tls1_0_handshake_echo_and_cert_fingerprint() {
    assert!(is_available(), "libssl must be dynamically loadable on Linux");
    let cert = generate_self_signed_rsa_cert();
    let (port, _server) =
        spawn_openssl_server(&cert, &["-tls1", "-cipher", "AES128-SHA:@SECLEVEL=0"]);

    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut tls = connect_tls(
        tcp,
        "127.0.0.1",
        LegacyTlsOptions {
            allow_legacy_tls: true,
            prefer_rsa_key_exchange: false,
        },
    )
    .await
    .expect("TLS 1.0 handshake must succeed");

    assert_eq!(tls.protocol_version(), "TLSv1");
    assert_eq!(tls.cipher_name(), "AES128-SHA");
    assert_eq!(tls.peer_cert_der(), Some(cert.der.as_slice()));
    assert_eq!(
        tls.peer_cert_sha256_fingerprint().as_deref(),
        Some(cert.fingerprint.as_str())
    );

    tls.write_all(b"netcatty-tls1-echo\n").await.unwrap();
    tls.flush().await.unwrap();
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(5), tls.read(&mut buf))
        .await
        .expect("read timeout")
        .unwrap();
    let echoed = String::from_utf8_lossy(&buf[..n]);
    assert!(
        echoed.contains("ohce-1slt-yttacten"),
        "expected reversed echo over TLS 1.0, got: {echoed:?}"
    );
    tls.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn real_tls1_2_krsa_handshake_reports_version_and_cipher() {
    let cert = generate_self_signed_rsa_cert();
    let (port, _server) = spawn_openssl_server(
        &cert,
        &["-tls1_2", "-cipher", "AES128-GCM-SHA256:@SECLEVEL=0"],
    );

    let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut tls = connect_tls(
        tcp,
        "rdp.example.test",
        LegacyTlsOptions {
            allow_legacy_tls: false,
            prefer_rsa_key_exchange: true,
        },
    )
    .await
    .expect("TLS 1.2 kRSA handshake must succeed");

    assert_eq!(tls.protocol_version(), "TLSv1.2");
    assert_eq!(tls.cipher_name(), "AES128-GCM-SHA256");
    assert_eq!(tls.peer_cert_der(), Some(cert.der.as_slice()));
    assert_eq!(
        tls.peer_cert_sha256_fingerprint().as_deref(),
        Some(cert.fingerprint.as_str())
    );

    tls.write_all(b"krsa-ok\n").await.unwrap();
    tls.flush().await.unwrap();
    let mut buf = [0u8; 64];
    let n = tokio::time::timeout(Duration::from_secs(5), tls.read(&mut buf))
        .await
        .expect("read timeout")
        .unwrap();
    let echoed = String::from_utf8_lossy(&buf[..n]);
    assert!(
        echoed.contains("ko-asrk"),
        "expected reversed echo over TLS 1.2 kRSA, got: {echoed:?}"
    );
    tls.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn real_rdp_probe_with_cancel_legacy_tls1_0_and_stage_callbacks() {
    let cert = generate_self_signed_rsa_cert();
    let (tls_port, _ssl_server) =
        spawn_openssl_server(&cert, &["-tls1", "-cipher", "AES128-SHA:@SECLEVEL=0"]);
    let (rdp_port, accepts, bridge) = spawn_x224_tls_bridge(tls_port).await;

    let (tx, rx) = async_channel::unbounded();
    let report = probe_with_cancel(
        DesktopRoute::Direct,
        None,
        "127.0.0.1",
        rdp_port,
        ProbeProtocol::Rdp {
            security: RdpSecurityMode::Tls,
            load_balance_info: None,
        },
        ProbeOptions {
            windows_tls: false,
            allow_legacy_tls: true,
            prefer_rsa_key_exchange: false,
        },
        tx,
        CancellationToken::new(),
    )
    .await
    .expect("legacy TLS 1.0 RDP probe must succeed");

    bridge.abort();
    assert_eq!(accepts.load(Ordering::SeqCst), 1);
    assert_eq!(report.banner, "TLS");
    assert!(report.rtt_ms < 5_000, "unexpected rtt_ms: {}", report.rtt_ms);
    assert_eq!(report.tls.as_deref(), Some("TLSv1 · AES128-SHA"));
    let cert_info = report.certificate.expect("certificate info");
    assert_eq!(cert_info.fingerprint, cert.fingerprint);
    assert!(
        cert_info.subject.contains("localhost"),
        "unexpected subject: {}",
        cert_info.subject
    );

    let mut stages = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let RemoteDesktopEvent::Stage(line) = ev {
            stages.push(line);
        }
    }
    assert!(stages.iter().any(|s| s.starts_with("Connecting to ")));
    assert!(stages.iter().any(|s| s == "TCP connected"));
    assert!(stages.iter().any(|s| s == "RDP negotiated · TLS"));
    assert!(stages.iter().any(|s| s == "TLS handshake"));
}

#[cfg(unix)]
#[tokio::test]
async fn real_rdp_probe_auto_redials_once_with_rsa_key_exchange() {
    let cert = generate_self_signed_rsa_cert();
    let (tls_port, _ssl_server) = spawn_openssl_server(
        &cert,
        &["-tls1_2", "-cipher", "AES128-GCM-SHA256:@SECLEVEL=0"],
    );
    let (rdp_port, accepts, bridge) = spawn_x224_tls_bridge(tls_port).await;

    let (tx, rx) = async_channel::unbounded();
    let report = probe_with_cancel(
        DesktopRoute::Direct,
        None,
        "127.0.0.1",
        rdp_port,
        ProbeProtocol::Rdp {
            security: RdpSecurityMode::Tls,
            load_balance_info: None,
        },
        ProbeOptions::default(),
        tx,
        CancellationToken::new(),
    )
    .await
    .expect("RDP probe should auto-retry once with RSA key exchange");

    bridge.abort();
    assert_eq!(
        accepts.load(Ordering::SeqCst),
        2,
        "expected exactly one initial rustls attempt plus one kRSA redial"
    );
    assert_eq!(report.banner, "TLS");
    assert_eq!(report.tls.as_deref(), Some("TLSv1.2 · AES128-GCM-SHA256"));
    let cert_info = report.certificate.expect("certificate info");
    assert_eq!(cert_info.fingerprint, cert.fingerprint);

    let mut stages = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let RemoteDesktopEvent::Stage(line) = ev {
            stages.push(line);
        }
    }
    assert!(
        stages
            .iter()
            .any(|s| s == "Retrying TLS with RSA key exchange"),
        "expected kRSA retry stage event, got: {stages:?}"
    );
}

#[tokio::test]
async fn probe_with_cancel_returns_cancelled_immediately_on_token_cancel() {
    // 1. Pre-cancelled token returns Cancelled immediately without dialing.
    let pre_cancel = CancellationToken::new();
    pre_cancel.cancel();
    let err = probe_with_cancel(
        DesktopRoute::Direct,
        None,
        "127.0.0.1",
        1,
        ProbeProtocol::Vnc,
        ProbeOptions::default(),
        async_channel::unbounded().0,
        pre_cancel,
    )
    .await
    .expect_err("pre-cancelled probe must fail");
    assert!(matches!(err, TransportError::Cancelled), "got {err:?}");

    // 2. Mid-flight cancellation interrupts stalled handshake immediately.
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (_sock, _) = listener.accept().await.unwrap();
        let _ = accepted_tx.send(());
        // Hold socket open without sending X.224 reply until dropped.
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let cancel = CancellationToken::new();
    let cancel_trigger = cancel.clone();
    tokio::spawn(async move {
        let _ = accepted_rx.await;
        cancel_trigger.cancel();
    });

    let started = std::time::Instant::now();
    let err = probe_with_cancel(
        DesktopRoute::Direct,
        None,
        "127.0.0.1",
        port,
        ProbeProtocol::Rdp {
            security: RdpSecurityMode::Tls,
            load_balance_info: None,
        },
        ProbeOptions::default(),
        async_channel::unbounded().0,
        cancel,
    )
    .await
    .expect_err("cancelled in-flight probe must fail");
    server.abort();
    assert!(matches!(err, TransportError::Cancelled), "got {err:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancellation should abort promptly, took {:?}",
        started.elapsed()
    );
}
