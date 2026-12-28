use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

async fn read_http_request(
    socket: &mut tokio::net::TcpStream,
) -> (String, String, std::collections::HashMap<String, String>, Vec<u8>) {
    let mut reader = BufReader::new(socket);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).await.unwrap();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = std::collections::HashMap::new();
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_len = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).await.unwrap();
    }
    (method, path, headers, body)
}

async fn write_http_response(
    socket: &mut tokio::net::TcpStream,
    status: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
) {
    let mut resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("\r\n");
    resp.push_str(body);
    socket.write_all(resp.as_bytes()).await.unwrap();
}

fn open_test_fixture(
    tmp: &tempfile::TempDir,
    host_id: &str,
    label: &str,
    hostname: &str,
) -> (VaultRuntime, SettingsRuntime, SyncRuntime) {
    let mut vault = VaultRuntime::open_in_dir(tmp.path().join("vault"), true).unwrap();
    let settings = SettingsRuntime::open_in_dir(tmp.path().join("settings")).unwrap();
    let mut host = netcatty_domain::models::Host::default();
    host.id = host_id.into();
    host.label = label.into();
    host.hostname = hostname.into();
    host.username = "root".into();
    vault.save_edited_host(host, None).unwrap();
    let mut rt = SyncRuntime::new(tmp.path().join("sync"));
    rt.unlock_master_key("sync-pass-123").unwrap();
    (vault, settings, rt)
}

#[tokio::test]
async fn onedrive_401_triggers_refresh_persists_rotated_token_and_retries_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, mut settings, mut rt) =
        open_test_fixture(&tmp, "host-od-1", "od-host", "10.0.0.1");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let refresh_hits = Arc::new(AtomicUsize::new(0));
    let graph_401_hits = Arc::new(AtomicUsize::new(0));
    let refresh_hits_srv = refresh_hits.clone();
    let graph_401_hits_srv = graph_401_hits.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let (method, path, headers, body) = read_http_request(&mut socket).await;
            if path == "/token" && method == "POST" {
                let body_str = String::from_utf8_lossy(&body);
                assert!(body_str.contains("refresh_token=rt-old-1"), "body={body_str}");
                refresh_hits_srv.fetch_add(1, Ordering::SeqCst);
                write_http_response(
                    &mut socket,
                    "200 OK",
                    &[],
                    r#"{"access_token":"fresh-od-token","refresh_token":"rt-rotated-2","expires_in":3600}"#,
                )
                .await;
            } else {
                let auth = headers.get("authorization").map(String::as_str).unwrap_or("");
                if auth == "Bearer old-od-token" {
                    graph_401_hits_srv.fetch_add(1, Ordering::SeqCst);
                    write_http_response(
                        &mut socket,
                        "401 Unauthorized",
                        &[],
                        r#"{"error":{"code":"InvalidAuthenticationToken"}}"#,
                    )
                    .await;
                } else if auth == "Bearer fresh-od-token" {
                    if method == "GET" {
                        write_http_response(&mut socket, "404 Not Found", &[], "{}").await;
                    } else if method == "PUT" {
                        write_http_response(
                            &mut socket,
                            "200 OK",
                            &[("ETag", "\"etag-od-1\"")],
                            r#"{"id":"od-item-1"}"#,
                        )
                        .await;
                    }
                } else {
                    write_http_response(&mut socket, "401 Unauthorized", &[], "{}").await;
                }
            }
        }
    });

    let creds = SyncProviderCredentials {
        onedrive_access_token: "old-od-token".into(),
        onedrive_refresh_token: "rt-old-1".into(),
        onedrive_token_expires_at_ms: Some(Utc::now().timestamp_millis() + 3_600_000),
        drive_loopback_port: Some(port),
        oauth_token_url_override: Some(format!("http://127.0.0.1:{port}/token")),
        oauth_client_id_override: Some("od-test-client".into()),
        ..Default::default()
    };
    cloud_connections::remember(
        &mut settings,
        &vault,
        "onedrive",
        &creds,
        Connection {
            name: "OneDrive".into(),
            account: Some("user@example.com".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let mut progress = ProfileProgress::default();
    rt.sync_profile(&mut vault, &mut settings, &mut progress, None)
        .await
        .unwrap();
    server.abort();

    assert_eq!(graph_401_hits.load(Ordering::SeqCst), 1);
    assert_eq!(refresh_hits.load(Ordering::SeqCst), 1);
    assert!(progress.applied);

    let saved_conn = cloud_connections::list(&settings)
        .remove("onedrive")
        .expect("OneDrive connection should remain persisted");
    let saved_creds: SyncProviderCredentials = vault
        .cloud_credentials(&saved_conn.credential_slot)
        .unwrap()
        .expect("refreshed credentials should be persisted");
    assert_eq!(saved_creds.onedrive_access_token, "fresh-od-token");
    assert_eq!(saved_creds.onedrive_refresh_token, "rt-rotated-2");
    assert!(saved_creds.onedrive_token_expires_at_ms.is_some());
}

#[tokio::test]
async fn google_drive_proactively_refreshes_expired_token_and_persists_before_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, mut settings, mut rt) =
        open_test_fixture(&tmp, "host-gd-1", "gd-host", "10.0.0.2");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let refresh_hits = Arc::new(AtomicUsize::new(0));
    let refresh_hits_srv = refresh_hits.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let (method, path, headers, body) = read_http_request(&mut socket).await;
            if path == "/token" && method == "POST" {
                let body_str = String::from_utf8_lossy(&body);
                assert!(body_str.contains("refresh_token=gd-rt-1"), "body={body_str}");
                refresh_hits_srv.fetch_add(1, Ordering::SeqCst);
                write_http_response(
                    &mut socket,
                    "200 OK",
                    &[],
                    r#"{"access_token":"fresh-gd-token","expires_in":3600}"#,
                )
                .await;
            } else {
                let auth = headers.get("authorization").map(String::as_str).unwrap_or("");
                assert_eq!(
                    auth, "Bearer fresh-gd-token",
                    "proactive refresh should send fresh token on first API call"
                );
                if method == "GET" && path.starts_with("/drive/v3/files") {
                    write_http_response(&mut socket, "200 OK", &[], r#"{"files":[]}"#).await;
                } else if method == "POST" {
                    write_http_response(
                        &mut socket,
                        "200 OK",
                        &[],
                        r#"{"id":"gd-file-99"}"#,
                    )
                    .await;
                } else {
                    write_http_response(&mut socket, "404 Not Found", &[], "{}").await;
                }
            }
        }
    });

    let creds = SyncProviderCredentials {
        google_access_token: "expired-gd-token".into(),
        google_refresh_token: "gd-rt-1".into(),
        google_token_expires_at_ms: Some(Utc::now().timestamp_millis() - 5_000),
        drive_loopback_port: Some(port),
        oauth_token_url_override: Some(format!("http://127.0.0.1:{port}/token")),
        oauth_client_id_override: Some("gd-test-client".into()),
        ..Default::default()
    };
    cloud_connections::remember(
        &mut settings,
        &vault,
        "google",
        &creds,
        Connection {
            name: "Google Drive".into(),
            account: Some("gd@example.com".into()),
            ..Default::default()
        },
    )
    .unwrap();

    let mut progress = ProfileProgress::default();
    rt.sync_profile(&mut vault, &mut settings, &mut progress, None)
        .await
        .unwrap();
    server.abort();

    assert_eq!(refresh_hits.load(Ordering::SeqCst), 1);
    let saved_conn = cloud_connections::list(&settings)
        .remove("google")
        .expect("Google Drive connection should remain persisted");
    let saved_creds: SyncProviderCredentials = vault
        .cloud_credentials(&saved_conn.credential_slot)
        .unwrap()
        .expect("refreshed Google Drive credentials should be persisted");
    assert_eq!(saved_creds.google_access_token, "fresh-gd-token");
    assert_eq!(saved_creds.google_refresh_token, "gd-rt-1");
}

#[tokio::test]
async fn onedrive_invalid_grant_wipes_revoked_credentials_and_strips_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, mut settings, mut rt) =
        open_test_fixture(&tmp, "host-od-revoked", "od-host", "10.0.0.3");

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let (method, path, _, _) = read_http_request(&mut socket).await;
            if path == "/token" && method == "POST" {
                write_http_response(
                    &mut socket,
                    "400 Bad Request",
                    &[],
                    r#"{"error":"invalid_grant","error_description":"AADSTS70000: The user could not be authenticated as the grant is expired"}"#,
                )
                .await;
            } else {
                write_http_response(
                    &mut socket,
                    "401 Unauthorized",
                    &[],
                    r#"{"error":{"code":"InvalidAuthenticationToken"}}"#,
                )
                .await;
            }
        }
    });

    let creds = SyncProviderCredentials {
        onedrive_access_token: "revoked-od-token".into(),
        onedrive_refresh_token: "revoked-rt".into(),
        onedrive_token_expires_at_ms: Some(Utc::now().timestamp_millis() + 3_600_000),
        drive_loopback_port: Some(port),
        oauth_token_url_override: Some(format!("http://127.0.0.1:{port}/token")),
        oauth_client_id_override: Some("od-test-client".into()),
        ..Default::default()
    };
    cloud_connections::remember(
        &mut settings,
        &vault,
        "onedrive",
        &creds,
        Connection {
            name: "OneDrive".into(),
            account: Some("revoked@example.com".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let old_slot = cloud_connections::list(&settings)["onedrive"]
        .credential_slot
        .clone();

    let mut progress = ProfileProgress::default();
    let err = rt
        .sync_profile(&mut vault, &mut settings, &mut progress, None)
        .await
        .unwrap_err();
    server.abort();

    let msg = err.to_string();
    assert!(
        matches!(err, DomainError::SyncBlocked(_)),
        "expected SyncBlocked, got {err:?}"
    );
    assert!(
        !msg.contains(netcatty_transport::sync::ONEDRIVE_REAUTH_REQUIRED_MARKER),
        "raw marker must be stripped from user-facing error: {msg}"
    );
    assert!(
        cloud_connections::list(&settings).get("onedrive").is_none(),
        "revoked OneDrive connection must be removed"
    );
    assert!(
        vault
            .cloud_credentials::<SyncProviderCredentials>(&old_slot)
            .unwrap()
            .is_none(),
        "revoked OneDrive credential slot must be wiped from vault"
    );
}

async fn recover_gist_with_peer_edit(edit: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    // A fresh profile ships with sample snippets. Simulate a genuinely empty vault.
    vault.replace_payload(SyncPayload::default()).unwrap();
    assert!(!vault.cloud_payload().unwrap().has_vault_entities());
    let mut settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
    let mut rt = SyncRuntime::new(root.join("sync"));
    let pass = "isolated recovery fixture";
    rt.unlock_master_key(pass).unwrap();
    let (api, stored) = crate::runtime::sync_runtime::tests::spawn_mock_gist_server().await;
    let credentials = SyncProviderCredentials {
        github_gist_id: "gist-mock-1".into(),
        github_api_base: api,
        github_token: "fixture".into(),
        ..Default::default()
    };
    cloud_connections::remember(&mut settings, &vault, "github", &credentials, Connection {
        name: "GitHub".into(), ..Default::default()
    }).unwrap();
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(serde_json::from_value(serde_json::json!({
        "id":"remote", "label":"Remote", "hostname":"remote.invalid", "username":"fixture"
    })).unwrap());
    let file = rt.crypto.encrypt_payload_with_password(&cloud, pass, EncryptMeta {
        version: 9, updated_at: 1_700_000_000_000, device_id: "peer".into(),
        device_name: None, app_version: "fixture".into(), sync_schema_version: None,
    }).unwrap();
    let wire = serde_json::to_string(&file).unwrap();
    *stored.lock() = Some(wire.clone());
    let CloudInspection::Recovery(preview) = rt.inspect_profile(&vault, &settings).await.unwrap()
        else { panic!("expected recovery") };
    if edit {
        let mut peer = vault.reopen().unwrap();
        let mut host = cloud.hosts[0].clone();
        host.id = "new-local".into();
        host.hostname = "local.invalid".into();
        peer.upsert_host(host).unwrap();
        // Exercise the transaction guard independently of the early preview check.
        assert!(matches!(vault.restore_empty_vault(cloud.clone()), Err(DomainError::SyncBlocked(_))));
    }
    let result = rt.restore_preview(&preview, &mut vault, &mut settings).await;
    assert_eq!(stored.lock().as_ref(), Some(&wire));
    let mut cold = SyncRuntime::new(root.join("sync"));
    cold.unlock_master_key(pass).unwrap();
    let latest = vault.reopen().unwrap();
    if edit {
        assert!(matches!(result, Err(DomainError::SyncBlocked(_))), "{result:?}");
        assert!(latest.find_domain_host("new-local").is_some());
        assert!(latest.find_domain_host("remote").is_none());
        assert!(cold.remote_anchor("github").is_none());
        assert_eq!(cold.state.local_version, 0);
        assert!(cold.visible_history().is_empty());
        assert_eq!(cloud_connections::list(&settings)["github"].last_version, None);
    } else {
        result.unwrap();
        assert!(latest.find_domain_host("remote").is_some());
        let anchor = cold.remote_anchor("github").unwrap();
        assert_eq!(anchor.resource_id.as_deref(), Some("gist-mock-1"));
        assert_eq!(anchor.signature, create_synced_file_signature(Some(&file)));
        assert_eq!(cold.state.local_version, 9);
        assert_eq!(cold.visible_history().len(), 1);
        assert_eq!(cold.inspect_profile(&latest, &settings).await.unwrap(), CloudInspection::Unchanged);

        // A legacy checkpoint can retain the version without a resource signature.
        assert_eq!(cloud_connections::list(&settings)["github"].last_version, Some(9));
        cold.remote_anchors.remove("github");
        cold.persist_state().unwrap();
        let mut legacy = SyncRuntime::new(root.join("sync"));
        legacy.unlock_master_key(pass).unwrap();
        cloud.hosts[0].label = "Peer edit".into();
        let peer = legacy.crypto.encrypt_payload_with_password(&cloud, pass, EncryptMeta {
            version: 9, updated_at: 1_700_000_000_001, device_id: "other".into(),
            device_name: None, app_version: "fixture".into(), sync_schema_version: None,
        }).unwrap();
        let changed = serde_json::to_string(&peer).unwrap();
        *stored.lock() = Some(changed.clone());
        assert_eq!(legacy.inspect_profile(&latest, &settings).await.unwrap(), CloudInspection::Changed);
        assert_eq!(stored.lock().as_ref(), Some(&changed));
        assert_eq!(latest.find_domain_host("remote").unwrap().label, "Remote");
    }
}

#[tokio::test]
async fn gist_recovery_rejects_a_new_host_in_another_window() {
    recover_gist_with_peer_edit(true).await;
}

#[tokio::test]
async fn gist_recovery_commits_the_reviewed_resource_across_restart() {
    recover_gist_with_peer_edit(false).await;
}

#[test]
fn edits_match_synced_profile_only_after_reverting_portable_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, _, mut rt) = open_test_fixture(&tmp, "local", "Local", "example.invalid");
    let mut settings = SettingsRuntime::open_in_dir(vault.root_dir().into()).unwrap();
    cloud_connections::remember(
        &mut settings, &vault, "github", &SyncProviderCredentials::default(), Connection::default(),
    ).unwrap();
    let matches = |rt: &SyncRuntime, vault: &VaultRuntime, settings: &SettingsRuntime| {
        rt.edits_match_synced_profile(vault, settings).unwrap()
    };
    assert!(!matches(&rt, &vault, &settings));
    rt.state.last_synced_base = Some(vault.cloud_payload().unwrap());
    assert!(!matches(&rt, &vault, &settings), "new account has no acknowledged version");
    rt.state.local_version = 7;
    cloud_connections::remember(
        &mut settings, &vault, "github", &SyncProviderCredentials::default(),
        Connection { last_version: Some(7), ..Default::default() },
    ).unwrap();
    let original = vault.portable_payload().unwrap();
    let mut local = original.clone();
    local.custom_groups.push("unsent".into());
    vault.replace_payload(local).unwrap();
    assert!(!matches(&rt, &vault, &settings));
    vault.replace_payload(original).unwrap();
    assert!(matches(&rt, &vault, &settings));
    settings.update_settings(|s| s.window_opacity = 0.81).unwrap();
    assert!(matches(&rt, &vault, &settings));
    settings.update_settings(|s| s.terminal_font_size += 1.).unwrap();
    assert!(!matches(&rt, &vault, &settings));
    settings.update_settings(|s| s.terminal_font_size -= 1.).unwrap();
    // An explicit reset to the default is portable, unlike an absent preference.
    assert!(!matches(&rt, &vault, &settings));
    rt.state.last_synced_base = Some(vault.cloud_payload().unwrap());
    settings.update_settings(|s| s.terminal_font_size += 1.).unwrap();
    assert!(!matches(&rt, &vault, &settings));
    settings.update_settings(|s| s.terminal_font_size -= 1.).unwrap();
    assert!(matches(&rt, &vault, &settings));
    cloud_connections::remember(
        &mut settings, &vault, "webdav", &SyncProviderCredentials::default(), Connection::default(),
    ).unwrap();
    assert!(!matches(&rt, &vault, &settings));
}

fn stop_test_webdav(port: u16) -> SyncProviderCredentials {
    SyncProviderCredentials {
        webdav_url: format!("http://127.0.0.1:{port}"), webdav_path: "dav/vault".into(),
        webdav_username: "fixture".into(), webdav_password: "test-only".into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn stop_sync_interrupts_stalled_native_read_without_failure_or_write() {
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, mut settings, mut rt) = open_test_fixture(&tmp, "stop-read", "fixture", "fixture.invalid");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    cloud_connections::remember(&mut settings, &vault, "webdav", &stop_test_webdav(port), Connection::default()).unwrap();
    let original = vault.cloud_payload().unwrap();
    let path = settings.root_dir().to_owned();
    let lease = stop::Lease::acquire(&path).unwrap();
    let (seen, started) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let (method, target, _, _) = read_http_request(&mut sock).await;
        assert_eq!((method.as_str(), target.as_str()), ("GET", "/dav/vault"));
        sock.write_all(b"HTTP/1.1 200 OK\r\nETag: \"fixture\"\r\nContent-Length: 9999\r\nConnection: close\r\n\r\n{").await.unwrap();
        seen.send(()).unwrap();
        // The response body is still outstanding when Stop is requested.
        let mut byte = [0];
        match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut byte)).await.unwrap() {
            Ok(0) => {},
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {},
            other => panic!("stalled response connection not cancelled: {other:?}"),
        }
    });
    let mut progress = ProfileProgress::default();
    let (result, _) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(5), stop::scope(Some(lease.clone()), rt.sync_profile(&mut vault, &mut settings, &mut progress, None))),
        async { tokio::time::timeout(Duration::from_secs(5), started).await.unwrap().unwrap(); assert!(stop::request(&path)); }
    );
    assert!(matches!(result.unwrap(), Err(DomainError::SyncStopped)));
    server.await.unwrap();
    assert!(rt.visible_history().is_empty());
    assert_eq!(vault.cloud_payload().unwrap(), original);
    assert!(progress.checked.is_empty() && !progress.applied && !progress.uploaded);
    assert!(cloud_connections::list(&settings)["webdav"].last_version.is_none());
    drop(lease);
    assert!(stop::Lease::acquire(&path).is_some());
}

#[tokio::test]
async fn stop_sync_during_upload_finishes_verified_provider_before_skipping_next() {
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let (mut vault, mut settings, mut rt) = open_test_fixture(&tmp, "stop-put", "fixture", "fixture.invalid");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let next = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let next_port = next.local_addr().unwrap().port();
    cloud_connections::remember(&mut settings, &vault, "webdav", &stop_test_webdav(port), Connection::default()).unwrap();
    cloud_connections::remember(&mut settings, &vault, "s3", &SyncProviderCredentials {
        s3_endpoint: format!("http://127.0.0.1:{next_port}"), s3_bucket: "fixture".into(), s3_region: "us-east-1".into(),
        s3_access_key: "test-access".into(), s3_secret_key: "test-secret".into(), s3_force_path_style: true, ..Default::default()
    }, Connection::default()).unwrap();
    let path = settings.root_dir().to_owned();
    let lease = stop::Lease::acquire(&path).unwrap();
    let (seen, started) = tokio::sync::oneshot::channel();
    let (release, reply) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut probes = std::collections::HashSet::<String>::new();
        let mut seen = Some(seen);
        let mut reply = Some(reply);
        let mut stored = None::<String>;
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (method, target, headers, body) = read_http_request(&mut sock).await;
            if target == "/dav/vault" {
                match method.as_str() {
                    "GET" => match &stored {
                        Some(body) => { write_http_response(&mut sock, "200 OK", &[("ETag", "\"committed\"")], body).await; return body.clone(); }
                        None => write_http_response(&mut sock, "404 Not Found", &[], "").await,
                    },
                    "PUT" => {
                        assert_eq!(headers.get("if-none-match").map(String::as_str), Some("*"));
                        stored = Some(String::from_utf8(body).unwrap());
                        seen.take().unwrap().send(()).unwrap();
                        // The server has accepted the atomic write, but no response yet.
                        reply.take().unwrap().await.unwrap();
                        write_http_response(&mut sock, "200 OK", &[("ETag", "\"committed\"")], "").await;
                    }
                    other => panic!("unexpected {other} {target}"),
                }
            } else {
                assert!(target.starts_with("/dav/netcatty-"), "{target}");
                let status = match method.as_str() {
                    "GET" => "404 Not Found",
                    "DELETE" => { probes.remove(&target); "204 No Content" },
                    "PUT" if probes.insert(target) => "201 Created",
                    "PUT" => "412 Precondition Failed",
                    other => panic!("unexpected probe {other}"),
                };
                write_http_response(&mut sock, status, &[], "").await;
            }
        }
    });
    let mut progress = ProfileProgress::default();
    let (result, _) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(15), stop::scope(Some(lease.clone()), rt.sync_profile(&mut vault, &mut settings, &mut progress, None))),
        async {
            tokio::time::timeout(Duration::from_secs(10), started).await.unwrap().unwrap();
            assert!(stop::request(&path));
            assert!(stop::Lease::acquire(&path).is_none());
            tokio::time::sleep(Duration::from_millis(75)).await;
            release.send(()).unwrap();
        }
    );
    assert!(matches!(result.unwrap(), Err(DomainError::SyncStopped)));
    let stored = server.await.unwrap();
    let file: SyncedFile = serde_json::from_str(&stored).unwrap();
    assert_eq!(rt.state().local_version, file.meta.version);
    assert_eq!(cloud_connections::list(&settings)["webdav"].last_version, Some(file.meta.version));
    assert!(cloud_connections::list(&settings)["s3"].last_version.is_none());
    assert_eq!(progress.checked.get("webdav"), Some(&None));
    assert!(!progress.checked.contains_key("s3"));
    assert!(tokio::time::timeout(Duration::from_millis(100), next.accept()).await.is_err());
    assert!(rt.visible_history().iter().all(|entry| entry.failure.is_none()));
    assert!(!stored.contains("fixture.invalid"));
    drop(lease);
    assert!(stop::Lease::acquire(&path).is_some());
}
