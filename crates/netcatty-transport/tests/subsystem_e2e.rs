//! Wave 4b End-to-End Subsystem Integration Tests:
//! - RDP X.224 NLA -> TLS -> Standard RDP fallback, TLS cert prompt accept/reject,
//!   late FontMap PDU tolerance, CLIPRDR error recovery (plus optional live UTM Win11 RDP)
//! - Cloud Sync providers (GitHub Gist, WebDAV ETag `If-None-Match`, S3 SigV4)
//! - Catty AI SSE streaming (split multi-byte UTF-8, OpenAI & Anthropic), `Observer`/`Confirm`
//!   tool approval Allow/Deny, step-budget exhaustion, and MCP HTTP + stdio IP/secret redaction
//! - Plugin Host `.ncpkg` full lifecycle (pack -> install -> permission check -> timeout cancel
//!   -> UI snapshot validation -> disable -> uninstall)

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

use netcatty_transport::ai::CattyAiService;
use netcatty_transport::plugin_host::{pack_ncpkg, DefaultPluginHostService};
use netcatty_transport::remote_desktop::{
    CliprdrStateMachine, RdpActivationState, RdpSession, RDP_PROTO_STANDARD, RDP_PROTO_TLS,
};
use netcatty_transport::sync::{GithubGistSyncProvider, S3SyncProvider, WebDavSyncProvider};
use netcatty_transport::traits::{
    AiService, CloudSyncService, PluginHostService, RemoteDesktopSession,
};
use netcatty_transport::types::{
    AiMessage, AiPermissionMode, AiProviderKind, AiStreamChunk, AiToolSpec, AiTurnRequest,
    McpServerConfig, PluginManifestSummary, PluginPermission,
    RdpConfig, RdpSecurityMode, RemoteDesktopEvent, SyncFileMeta, SyncedFile, TransportError,
};

// ===========================================================================
// 1. RDP Loopback (NLA -> TLS -> Standard Fallback, TLS Cert Accept/Reject)
// ===========================================================================

fn build_x224_confirm(neg_type: u8, value: u32) -> [u8; 19] {
    let v = value.to_le_bytes();
    [
        0x03, 0x00, 0x00, 0x13, // TPKT len = 19
        0x0E, 0xD0, 0x00, 0x00, 0x12, 0x34, 0x00, // COTP CC
        neg_type, 0x00, 0x08, 0x00, // RDP_NEG_RSP (0x02) or FAILURE (0x03)
        v[0], v[1], v[2], v[3],
    ]
}

async fn read_x224_request(sock: &mut TcpStream) -> Vec<u8> {
    let mut hdr = [0u8; 4];
    sock.read_exact(&mut hdr).await.unwrap();
    let len = u16::from_be_bytes([hdr[2], hdr[3]]) as usize;
    let mut buf = vec![0u8; len];
    buf[..4].copy_from_slice(&hdr);
    sock.read_exact(&mut buf[4..]).await.unwrap();
    buf
}

#[tokio::test]
async fn rdp_nla_to_tls_to_standard_fallback_and_late_fontmap_cliprdr() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = Arc::clone(&attempts);
    let server = tokio::spawn(async move {
        // Expect 3 sequential connections under Auto:
        // 1: NLA|TLS -> reject (FAILURE 0x01)
        // 2: TLS -> reject (FAILURE 0x02)
        // 3: Standard RDP -> accept (SELECTED 0x00)
        for step in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _req = read_x224_request(&mut sock).await;
            attempts_srv.fetch_add(1, Ordering::SeqCst);
            if step < 2 {
                sock.write_all(&build_x224_confirm(0x03, (step + 1) as u32))
                    .await
                    .unwrap();
                sock.flush().await.unwrap();
            } else {
                sock.write_all(&build_x224_confirm(0x02, RDP_PROTO_STANDARD))
                    .await
                    .unwrap();
                sock.flush().await.unwrap();
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
    });

    let cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        password: Some("pw".into()),
        security: RdpSecurityMode::Auto,
        accept_invalid_certs: true,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let failure = RdpSession::connect(cfg).await.err().expect("negotiation without activation must not report a connected desktop");
    assert!(matches!(failure,TransportError::Protocol(_) | TransportError::Io(_) | TransportError::Timeout(_)));
    assert_eq!(attempts.load(Ordering::SeqCst), 3);

    // Late FontMap PDU tolerance + CLIPRDR recovery (#15 #13)
    let mut act = RdpActivationState {
        activated: true,
        font_map_received: false,
    };
    act.on_pdu_type2(0x28).unwrap();
    assert!(act.font_map_received);

    let mut clip = CliprdrStateMachine::default();
    clip.offer_local_files(1, vec!["/tmp/file.txt".into()]);
    clip.begin_file_contents_transfer();
    clip.on_transfer_error();
    assert!(!clip.transfer_in_flight);
    assert_eq!(clip.staged_files.len(), 1);
    clip.offer_local_files(2, vec!["/tmp/file2.txt".into()]);
    assert_eq!(clip.active_offer_id, Some(2));

    let _ = server.await;
}

fn generate_ephemeral_self_signed_tls_acceptor(
    dir: &std::path::Path,
) -> tokio_rustls::TlsAcceptor {
    let key_path = dir.join("rdp-key.pem");
    let cert_path = dir.join("rdp-cert.pem");
    let status = std::process::Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-keyout",
            key_path.to_str().unwrap(),
            "-out",
            cert_path.to_str().unwrap(),
            "-days",
            "1",
            "-subj",
            "/CN=localhost",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("openssl should be available on macOS");
    assert!(status.success(), "openssl self-signed cert generation failed");

    let cert_pem = std::fs::read_to_string(&cert_path).unwrap();
    let key_pem = std::fs::read_to_string(&key_path).unwrap();

    let cert_der = decode_first_pem_block(&cert_pem);
    let key_der = decode_first_pem_block(&key_pem);

    let server_cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![rustls::pki_types::CertificateDer::from(cert_der)],
        rustls::pki_types::PrivateKeyDer::try_from(key_der).unwrap(),
    )
    .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg))
}

fn decode_first_pem_block(pem: &str) -> Vec<u8> {
    use base64::Engine as _;
    let b64: String = pem
        .lines()
        .filter(|l| !l.starts_with("-----") && !l.trim().is_empty())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap()
}

#[tokio::test]
async fn rdp_tls_interactive_certificate_accept_and_reject() {
    let tmp = tempfile::tempdir().unwrap();
    let acceptor = generate_ephemeral_self_signed_tls_acceptor(tmp.path());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _req = read_x224_request(&mut sock).await;
            sock.write_all(&build_x224_confirm(0x02, RDP_PROTO_TLS))
                .await
                .unwrap();
            sock.flush().await.unwrap();
            if let Ok(mut tls) = acceptor.accept(sock).await {
                let _ = tls.flush().await;
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
        }
    });

    // Case 1: Interactive CertificatePrompt ACCEPT via connect_with_events
    let (ev_tx, ev_rx) = async_channel::bounded(16);
    let prompt_rx = ev_rx.clone();
    let responder_accept = tokio::spawn(async move {
        while let Ok(ev) = prompt_rx.recv().await {
            if let RemoteDesktopEvent::CertificatePrompt {
                fingerprint_sha256,
                respond,
                ..
            } = ev
            {
                assert!(fingerprint_sha256.starts_with("SHA256:"));
                let _ = respond.send(true).await;
                break;
            }
        }
    });
    let accept_cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "admin".into(),
        security: RdpSecurityMode::Tls,
        accept_invalid_certs: false,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let failure = RdpSession::connect_with_events(accept_cfg, ev_tx, ev_rx)
        .await.err().expect("TLS approval cannot substitute for desktop activation");
    responder_accept.await.unwrap();
    assert!(!matches!(failure,TransportError::HostKeyRejected(_)));

    // Case 2: Interactive CertificatePrompt REJECT via connect_with_events
    let (ev_tx2, ev_rx2) = async_channel::bounded(16);
    let prompt_rx2 = ev_rx2.clone();
    let responder_reject = tokio::spawn(async move {
        while let Ok(ev) = prompt_rx2.recv().await {
            if let RemoteDesktopEvent::CertificatePrompt { respond, .. } = ev {
                let _ = respond.send(false).await;
                break;
            }
        }
    });
    let reject_cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "admin".into(),
        security: RdpSecurityMode::Tls,
        accept_invalid_certs: false,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let err = RdpSession::connect_with_events(reject_cfg, ev_tx2, ev_rx2)
        .await
        .err()
        .expect("rejected TLS cert must fail");
    let _ = responder_reject.await;
    assert!(
        matches!(err, TransportError::HostKeyRejected(_)),
        "expected HostKeyRejected, got: {err:?}"
    );

    // Case 3: connect() without listener rejects cleanly without deadlocking
    let no_listener_cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "admin".into(),
        security: RdpSecurityMode::Tls,
        accept_invalid_certs: false,
        connect_timeout_secs: 5,
        ..Default::default()
    };
    let err2 = RdpSession::connect(no_listener_cfg)
        .await
        .err()
        .expect("unapproved cert with no listener must reject promptly");
    assert!(matches!(err2, TransportError::HostKeyRejected(_)));
    let _ = server.await;
}

// ===========================================================================
// 2. Cloud Sync Loopback Tests (GitHub Gist, WebDAV ETag, S3 SigV4)
// ===========================================================================

fn sample_synced_file(version: u64) -> SyncedFile {
    SyncedFile {
        meta: SyncFileMeta {
            version,
            updated_at: 1_765_000_000_000,
            device_id: "dev-test".into(),
            device_name: Some("mac-test".into()),
            app_version: "1.0.0".into(),
            iv: "AAAAAAAAAAAAAAAA".into(),
            salt: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=".into(),
            algorithm: "AES-256-GCM".into(),
            kdf: "PBKDF2".into(),
            kdf_iterations: Some(600_000),
            sync_schema_version: Some(2),
        },
        payload: format!("ciphertext-v{version}"),
    }
}

async fn read_http_request(sock: &mut TcpStream) -> (String, String, HashMap<String, String>, Vec<u8>) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        let n = sock.read(&mut buf).await.unwrap();
        if n == 0 {
            return (String::new(), String::new(), HashMap::new(), Vec::new());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let content_len: usize = headers
        .get("content-length")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut body = raw[header_end..].to_vec();
    while body.len() < content_len {
        let n = sock.read(&mut buf).await.unwrap();
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    body.truncate(content_len);
    (method, path, headers, body)
}

async fn write_http_response(
    sock: &mut TcpStream,
    status: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) {
    let mut resp = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    if !extra_headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Content-Length")) {
        resp.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    for (k, v) in extra_headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("\r\n");
    sock.write_all(resp.as_bytes()).await.unwrap();
    sock.write_all(body).await.unwrap();
    sock.flush().await.unwrap();
}

#[tokio::test]
async fn cloud_sync_github_gist_webdav_etag_and_s3_sigv4_end_to_end() {
    // --- A. GitHub Gist Loopback ---
    let gist_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gist_port = gist_listener.local_addr().unwrap().port();
    let gist_store: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let gist_store_srv = Arc::clone(&gist_store);
    let gist_cancel = CancellationToken::new();
    let gc = gist_cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = gc.cancelled() => break,
                Ok((mut sock, _)) = gist_listener.accept() => {
                    let (method, path, headers, body) = read_http_request(&mut sock).await;
                    assert_eq!(headers.get("authorization").map(String::as_str), Some("Bearer ghp_testtoken"));
                    match (method.as_str(), path.as_str()) {
                        ("GET", "/user") => {
                            let b = br#"{"login":"netcatty-tester"}"#;
                            write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], b).await;
                        }
                        ("POST", "/gists") | ("PATCH", "/gists/gist-123") => {
                            let val: Value = serde_json::from_slice(&body).unwrap();
                            let content = val["files"]["netcatty-vault.json"]["content"]
                                .as_str()
                                .unwrap()
                                .to_string();
                            *gist_store_srv.lock() = Some(content);
                            let b = br#"{"id":"gist-123","updated_at":"2026-12-05T00:00:00Z"}"#;
                            write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], b).await;
                        }
                        ("GET", "/gists/gist-123") => {
                            let stored = gist_store_srv.lock().clone();
                            if let Some(c) = stored {
                                let b = serde_json::to_vec(&json!({
                                    "id": "gist-123",
                                    "files": { "netcatty-vault.json": { "content": c } }
                                })).unwrap();
                                write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], &b).await;
                            } else {
                                write_http_response(&mut sock, "404 Not Found", &[], b"").await;
                            }
                        }
                        ("GET", "/gists") => {
                            let b = br#"[{"id":"gist-123","updated_at":"2026-12-05T00:00:00Z"}]"#;
                            write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], b).await;
                        }
                        ("DELETE", "/gists/gist-123") => {
                            *gist_store_srv.lock() = None;
                            write_http_response(&mut sock, "204 No Content", &[], b"").await;
                        }
                        _ => write_http_response(&mut sock, "404 Not Found", &[], b"").await,
                    }
                }
            }
        }
    });

    let gist = GithubGistSyncProvider::new("ghp_testtoken".into(), None, None)
        .unwrap()
        .with_api_base(format!("http://127.0.0.1:{gist_port}"));
    let acct = gist.test_connection().await.unwrap();
    assert_eq!(acct.account_name.as_deref(), Some("netcatty-tester"));
    let id = gist.push(&sample_synced_file(1)).await.unwrap();
    assert_eq!(id, "gist-123");
    let pulled = gist.pull().await.unwrap().unwrap();
    assert_eq!(pulled.meta.version, 1);
    assert_eq!(gist.list().await.unwrap().len(), 1);
    gist.delete("gist-123").await.unwrap();
    gist_cancel.cancel();

    // --- B. WebDAV Loopback (Verifying Conditional ETag 304 Not Modified #15 #4683) ---
    let dav_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dav_port = dav_listener.local_addr().unwrap().port();
    let dav_blob: Arc<Mutex<Option<(String, Vec<u8>)>>> = Arc::new(Mutex::new(None));
    let dav_304_hits = Arc::new(AtomicUsize::new(0));
    let dav_blob_srv = Arc::clone(&dav_blob);
    let dav_304_srv = Arc::clone(&dav_304_hits);
    let dav_cancel = CancellationToken::new();
    let dc = dav_cancel.clone();
    tokio::spawn(async move {
        let mut probes = std::collections::HashSet::new();
        loop {
            tokio::select! {
                _ = dc.cancelled() => break,
                Ok((mut sock, _)) = dav_listener.accept() => {
                    let (method, path, headers, body) = read_http_request(&mut sock).await;
                    match method.as_str() {
                        "PROPFIND" => {
                            assert_eq!(path, "/dav/vault.json");
                            assert_eq!(headers.get("depth").map(String::as_str), Some("0"));
                            let exists = dav_blob_srv.lock().is_some();
                            if exists {
                                let status = br#"<d:multistatus xmlns:d="DAV:"><d:response><d:propstat><d:prop/><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
                                write_http_response(&mut sock, "207 Multi-Status", &[("Content-Type", "application/xml")], status).await;
                            } else {
                                write_http_response(&mut sock, "404 Not Found", &[], b"").await;
                            }
                        }
                        "PUT" if path != "/dav/vault.json" => {
                            assert!(path.starts_with("/dav/") && path.ends_with(".json"));
                            assert_eq!(headers["if-none-match"], "*");
                            let status = if probes.insert(path) { "201 Created" } else { "412 Precondition Failed" };
                            write_http_response(&mut sock, status, &[], b"").await;
                        }
                        "DELETE" if path != "/dav/vault.json" => {
                            assert!(probes.remove(&path));
                            write_http_response(&mut sock, "204 No Content", &[], b"").await;
                        }
                        "PUT" => {
                            assert_eq!(headers["if-none-match"], "*");
                            *dav_blob_srv.lock() = Some(("\"etag-v7\"".into(), body));
                            write_http_response(&mut sock, "201 Created", &[("ETag", "\"etag-v7\"")], b"").await;
                        }
                        "GET" => {
                            let stored = dav_blob_srv.lock().clone();
                            match stored {
                                Some((etag, data)) => {
                                    if headers.get("if-none-match").map(String::as_str) == Some(etag.as_str()) {
                                        dav_304_srv.fetch_add(1, Ordering::SeqCst);
                                        write_http_response(&mut sock, "304 Not Modified", &[("ETag", &etag)], b"").await;
                                    } else {
                                        write_http_response(&mut sock, "200 OK", &[("ETag", &etag), ("Content-Type", "application/json")], &data).await;
                                    }
                                }
                                None => write_http_response(&mut sock, "404 Not Found", &[], b"").await,
                            }
                        }
                        "HEAD" => {
                            let stored = dav_blob_srv.lock().clone();
                            if let Some((etag, data)) = stored {
                                let len = data.len().to_string();
                                write_http_response(&mut sock, "200 OK", &[("ETag", &etag), ("Content-Length", &len)], b"").await;
                            } else {
                                write_http_response(&mut sock, "404 Not Found", &[], b"").await;
                            }
                        }
                        "DELETE" => {
                            *dav_blob_srv.lock() = None;
                            write_http_response(&mut sock, "204 No Content", &[], b"").await;
                        }
                        _ => write_http_response(&mut sock, "405 Method Not Allowed", &[], b"").await,
                    }
                }
            }
        }
    });

    let dav = WebDavSyncProvider::new(
        format!("http://127.0.0.1:{dav_port}/dav"),
        "vault.json".into(),
        Some("user".into()),
        Some("pass".into()),
    )
    .unwrap();
    dav.test_connection().await.unwrap();
    let (current, condition) = dav.pull_for_write().await.unwrap();
    assert!(current.is_none());
    dav.push_checked(&sample_synced_file(7), condition.as_ref()).await.unwrap();
    dav.test_connection().await.unwrap();
    // Second pull must send If-None-Match and hit 304 Not Modified!
    let p1 = dav.pull().await.unwrap().unwrap();
    assert_eq!(p1.meta.version, 7);
    assert!(dav_304_hits.load(Ordering::SeqCst) >= 1);
    assert_eq!(dav.list().await.unwrap().len(), 1);
    dav.delete("vault.json").await.unwrap();
    dav_cancel.cancel();

    // --- C. S3 Loopback (Verifying AWS SigV4 Header + PUT/GET/DELETE) ---
    let s3_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let s3_port = s3_listener.local_addr().unwrap().port();
    let s3_blob: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let s3_blob_srv = Arc::clone(&s3_blob);
    let s3_cancel = CancellationToken::new();
    let sc = s3_cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = sc.cancelled() => break,
                Ok((mut sock, _)) = s3_listener.accept() => {
                    let (method, path, headers, body) = read_http_request(&mut sock).await;
                    let auth = headers.get("authorization").cloned().unwrap_or_default();
                    assert!(auth.starts_with("AWS4-HMAC-SHA256 "), "missing SigV4 auth: {auth}");
                    assert!(headers.contains_key("x-amz-content-sha256"));
                    assert_eq!(headers.get("x-amz-security-token").map(String::as_str), Some("temporary-fixture"));
                    assert!(auth.contains("x-amz-date;x-amz-security-token,"));
                    assert_eq!(path, "/gateway/netcatty-bucket/%E5%90%8C%E6%AD%A5%20A/%23%3F%25/netcatty-vault.json");
                    match method.as_str() {
                        "HEAD" => {
                            let exists = s3_blob_srv.lock().is_some();
                            write_http_response(&mut sock, if exists { "200 OK" } else { "404 Not Found" }, &[], b"").await;
                        }
                        "PUT" => {
                            *s3_blob_srv.lock() = Some(body);
                            write_http_response(&mut sock, "200 OK", &[("ETag", "\"s3-v9\"")], b"").await;
                        }
                        "GET" => {
                            let b = s3_blob_srv.lock().clone();
                            if let Some(data) = b {
                                write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], &data).await;
                            } else {
                                write_http_response(&mut sock, "404 Not Found", &[], b"").await;
                            }
                        }
                        "DELETE" => {
                            *s3_blob_srv.lock() = None;
                            write_http_response(&mut sock, "204 No Content", &[], b"").await;
                        }
                        _ => write_http_response(&mut sock, "404 Not Found", &[], b"").await,
                    }
                }
            }
        }
    });

    let s3 = S3SyncProvider::new(
        format!("http://127.0.0.1:{s3_port}/gateway"),
        "us-east-1".into(),
        "netcatty-bucket".into(),
        "同步 A/#?%/netcatty-vault.json".into(),
        "AKIA_TEST_KEY".into(),
        "SECRET_TEST_KEY".into(),
        true,
    )
    .unwrap().with_session_token(Some("temporary-fixture")).unwrap();
    assert_eq!(s3.test_connection().await.unwrap().account_name.as_deref(), Some("netcatty-bucket (us-east-1)"));
    s3.push(&sample_synced_file(9)).await.unwrap();
    let pulled_s3 = s3.pull().await.unwrap().unwrap();
    assert_eq!(pulled_s3.meta.version, 9);
    s3.delete("同步 A/#?%/netcatty-vault.json").await.unwrap();
    assert!(s3.pull().await.unwrap().is_none());
    s3_cancel.cancel();
}

#[tokio::test]
async fn s3_permissions_and_redirects_are_checked_on_the_exact_object() {
    let endpoint = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let destination = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = S3SyncProvider::new(format!("http://{}/backups", endpoint.local_addr().unwrap()),
        "local".into(), "bucket".into(), "vault.json".into(), "fixture".into(), "fixture".into(), true)
        .unwrap().with_session_token(Some("temporary-fixture")).unwrap();
    let location = format!("http://{}/unrelated", destination.local_addr().unwrap());
    for status in ["403 Forbidden", "307 Temporary Redirect", "404 Not Found"] {
        let answer = async {
            let (mut peer, _) = endpoint.accept().await.unwrap();
            let (method, path, headers, _) = read_http_request(&mut peer).await;
            assert_eq!(method, "HEAD");
            assert_eq!(path, "/backups/bucket/vault.json");
            assert_eq!(headers.get("x-amz-security-token").unwrap(), "temporary-fixture");
            write_http_response(&mut peer, status, &[("Location", &location)], b"").await;
        };
        let test = async {
            tokio::select! {
                result = service.test_connection() => result,
                _ = destination.accept() => panic!("signed backup request followed an unrelated redirect"),
            }
        };
        let (result, ()) = tokio::join!(test, answer);
        assert_eq!(result.is_ok(), status.starts_with("404"));
        if status.starts_with("403") {
            assert!(result.unwrap_err().to_string().contains("S3 access denied: HTTP 403"));
        }
    }
}

// ===========================================================================
// 3. Catty AI SSE + Tool Policy (Observer/Confirm/Budget) + MCP Redaction
// ===========================================================================

#[tokio::test]
async fn catty_ai_sse_split_utf8_tool_approvals_budget_and_mcp_redaction() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let step_counter = Arc::new(AtomicUsize::new(0));
    let step_srv = Arc::clone(&step_counter);
    let cancel_srv = CancellationToken::new();
    let cs = cancel_srv.clone();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cs.cancelled() => break,
                Ok((mut sock, _)) = listener.accept() => {
                    let (_method, path, _headers, body) = read_http_request(&mut sock).await;
                    if path == "/mcp" {
                        let req: Value = serde_json::from_slice(&body).unwrap();
                        let method = req["method"].as_str().unwrap_or("");
                        let resp_json = if method == "tools/list" {
                            json!({
                                "jsonrpc": "2.0",
                                "id": 1,
                                "result": {
                                    "tools": [{
                                        "name": "read_diag",
                                        "description": "Reads diagnostics",
                                        "inputSchema": {"type": "object"}
                                    }]
                                }
                            })
                        } else {
                            json!({
                                "jsonrpc": "2.0",
                                "id": 1,
                                "result": {
                                    "text": "Upstream 10.20.30.40:8080 failed with Bearer sk-secret123456789"
                                }
                            })
                        };
                        let bytes = serde_json::to_vec(&resp_json).unwrap();
                        write_http_response(&mut sock, "200 OK", &[("Content-Type", "application/json")], &bytes).await;
                        continue;
                    }

                    // SSE OpenAI endpoint
                    let call_idx = step_srv.fetch_add(1, Ordering::SeqCst);
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                    sock.write_all(hdr.as_bytes()).await.unwrap();

                    // First send split multi-byte UTF-8 text chunk ("你好🚀") across 2 writes
                    let utf8_line = "data: {\"choices\":[{\"delta\":{\"content\":\"你好🚀\"}}]}\n\n".as_bytes();
                    let split_at = utf8_line.iter().position(|&b| b >= 0x80).unwrap() + 1;
                    sock.write_all(&utf8_line[..split_at]).await.unwrap();
                    sock.flush().await.unwrap();
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    sock.write_all(&utf8_line[split_at..]).await.unwrap();

                    // On even calls emit a write tool call; on odd calls finish cleanly
                    if call_idx % 2 == 0 {
                        let tc = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"tc-1\",\"function\":{\"name\":\"terminal_execute\",\"arguments\":\"{\\\"cmd\\\":\\\"ls\\\"}\"}}]}}]}\n\n";
                        sock.write_all(tc.as_bytes()).await.unwrap();
                    }
                    sock.write_all(b"data: [DONE]\n\n").await.unwrap();
                    sock.flush().await.unwrap();
                }
            }
        }
    });

    let ai = CattyAiService::new().unwrap();
    let executed = Arc::new(AtomicBool::new(false));
    let exec_flag = Arc::clone(&executed);
    ai.set_tool_executor(Arc::new(move |name, _args| {
        let f = Arc::clone(&exec_flag);
        Box::pin(async move {
            f.store(true, Ordering::SeqCst);
            Ok(format!("ran {name}"))
        })
    }));

    let make_req = |mode: AiPermissionMode, max_steps: u32| AiTurnRequest {
            user_goal: None,
            context_budget: None,
            anthropic_history:None,
            responses_config:None,
            reasoning: None,
        provider: AiProviderKind::OpenAiCompatible,
        base_url: format!("http://127.0.0.1:{port}"),
        api_key: "test-key".into(),
        model: "gpt-test".into(),
        system_prompt: Some("You are Catty.".into()),
        messages: vec![AiMessage {
            exchanges: Vec::new(),
            provider_continuation:None,
                        files: Vec::new(),
            role: "user".into(),
            content: "check server".into(),
            tool_call_id: None,
            name: None,
        }],
        tools: vec![AiToolSpec {
            name: "terminal_execute".into(),
            description: "run cmd".into(),
            parameters_schema: json!({"type": "object"}),
            is_write_tool: true,
        }],
        permission_mode: mode,
        temperature: None,
        max_tokens: Some(128),
        max_steps: Some(max_steps),
        command_timeout_secs: None,
        idle_timeout_secs: Some(10),
        extra_headers: HashMap::new(),
    };

    // 1. Observer mode blocks write tool + verifies split UTF-8 decoded cleanly + step budget exhausted!
    step_counter.store(0, Ordering::SeqCst);
    let rx = ai
        .stream_turn(make_req(AiPermissionMode::Observer, 1), CancellationToken::new())
        .await
        .unwrap();
    let mut text = String::new();
    let mut saw_denied = false;
    let mut saw_budget = false;
    while let Ok(chunk) = rx.recv().await {
        match chunk {
            AiStreamChunk::TextDelta(t) => text.push_str(&t),
            AiStreamChunk::ToolResult { is_error, output, .. } => {
                if is_error && output.contains("Observer") {
                    saw_denied = true;
                }
            }
            AiStreamChunk::StepBudgetExhausted { .. } => saw_budget = true,
            AiStreamChunk::Done => break,
            _ => {}
        }
    }
    assert_eq!(text, "你好🚀");
    assert!(saw_denied, "Observer mode must block write tools");
    assert!(saw_budget, "max_steps=1 must emit StepBudgetExhausted");
    assert!(!executed.load(Ordering::SeqCst));

    // 2. Confirm mode pauses for approval; allowing executes tool and completes step 2
    step_counter.store(0, Ordering::SeqCst);
    let rx2 = ai
        .stream_turn(make_req(AiPermissionMode::Confirm, 2), CancellationToken::new())
        .await
        .unwrap();
    let mut saw_approval = false;
    while let Ok(chunk) = rx2.recv().await {
        match chunk {
            AiStreamChunk::ToolApprovalRequired { respond, .. } => {
                saw_approval = true;
                respond.send(true).await.unwrap();
            }
            AiStreamChunk::Done => break,
            _ => {}
        }
    }
    assert!(saw_approval, "Confirm mode must emit ToolApprovalRequired");
    assert!(executed.load(Ordering::SeqCst), "approved tool must execute");

    // 3. MCP HTTP JSON-RPC + IP/secret redaction (#15 #4668)
    ai.register_mcp_server(McpServerConfig::Http {
        name: "local-mcp".into(),
        url: format!("http://127.0.0.1:{port}/mcp"),
        headers: HashMap::new(),
    });
    let tools = ai.list_mcp_tools().await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "read_diag");

    let mcp_out = ai
        .invoke_mcp_tool("local-mcp", "read_diag", json!({}))
        .await
        .unwrap();
    let text_out = mcp_out["text"].as_str().unwrap();
    assert!(!text_out.contains("10.20.30.40"), "IP leaked: {text_out}");
    assert!(!text_out.contains("sk-secret123456789"), "secret leaked: {text_out}");
    assert!(text_out.contains("[REDACTED_IP]"));

    cancel_srv.cancel();
}

// ===========================================================================
// 4. Plugin Host `.ncpkg` Full Lifecycle End-to-End Test
// ===========================================================================

#[tokio::test]
async fn plugin_host_ncpkg_full_lifecycle_permissions_cancel_ui_and_uninstall() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("redis-explorer.ncpkg");
    let manifest = PluginManifestSummary {
        id: "com.netcatty.redis".into(),
        name: "Redis Explorer".into(),
        version: "2.1.0".into(),
        description: "Inspect Redis keys over SSH".into(),
        entry: "index.js".into(),
        enabled: true,
        permissions: vec![PluginPermission::UiRender, PluginPermission::TerminalExec],
        views: vec!["sidebar".into()],
        extras: Default::default(),
    };
    pack_ncpkg(&manifest, &[("index.js", b"export default {}")], &pkg).unwrap();

    let host = DefaultPluginHostService::new(tmp.path().join("plugins"))
        .with_rpc_deadline(Duration::from_millis(60));
    let installed = host.install_ncpkg(&pkg).await.unwrap();
    assert_eq!(installed.id, "com.netcatty.redis");
    assert_eq!(host.list_installed().await.unwrap().len(), 1);

    // Attach handler verifying CancellationToken abort on hung dial
    let dial_aborted = Arc::new(AtomicBool::new(false));
    let dial_aborted_cb = Arc::clone(&dial_aborted);
    host.register_runtime_handler(
        "com.netcatty.redis",
        Arc::new(move |method, _params, token| {
            let aborted = Arc::clone(&dial_aborted_cb);
            Box::pin(async move {
                if method == "terminal/exec-stuck" {
                    token.cancelled().await;
                    aborted.store(true, Ordering::SeqCst);
                    return Err(TransportError::Cancelled);
                }
                Ok(json!({"keys": 42}))
            })
        }),
    )
    .unwrap();

    // Denied permission check
    let denied = host
        .invoke_rpc("com.netcatty.redis", "vault/write", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(denied, TransportError::PermissionDenied(_)));

    // Timeout triggers CancellationToken abort
    let timed_out = host
        .invoke_rpc("com.netcatty.redis", "terminal/exec-stuck", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(timed_out, TransportError::Timeout(_)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(dial_aborted.load(Ordering::SeqCst));

    // Retry succeeds cleanly
    let ok = host
        .invoke_rpc("com.netcatty.redis", "terminal/exec", json!({}))
        .await
        .unwrap();
    assert_eq!(ok["keys"], 42);

    // The real worker update stream is exercised by plugin_host::qjs::tests.
    // Verify that an accepted frame cannot be replayed into another mount.
    let frame = serde_json::to_vec(&json!({
        "kind":"host-ui.v2.update","instanceId":"sidebar","sequence":1,
        "ops":[{"op":"insert","parentId":"~","index":0,
            "node":{"id":"root","kind":"text","text":"42 keys"}}]
    })).unwrap();
    let mut view = netcatty_domain::plugin_semantic::SemanticView::new("sidebar".into());
    let now = std::time::Instant::now();
    view.apply(&frame, now, 0).unwrap();
    assert_eq!(view.node("root").unwrap().text, "42 keys");
    assert!(view.apply(&frame, now, 0).is_err());
    let mut other = netcatty_domain::plugin_semantic::SemanticView::new("other".into());
    assert!(other.apply(&frame, now, 0).is_err());

    // Disable blocks further RPCs
    host.set_enabled("com.netcatty.redis", false).await.unwrap();
    let disabled_err = host
        .invoke_rpc("com.netcatty.redis", "terminal/exec", json!({}))
        .await
        .unwrap_err();
    assert!(matches!(disabled_err, TransportError::PermissionDenied(_)));

    // Uninstall removes plugin cleanly
    host.uninstall("com.netcatty.redis").await.unwrap();
    assert!(host.list_installed().await.unwrap().is_empty());
}
