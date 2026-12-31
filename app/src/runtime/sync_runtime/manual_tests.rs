use super::*;
use crate::runtime::cloud_connections::SyncProviderCredentials;
use crate::runtime::vault_runtime::VaultRuntime;
use netcatty_domain::models::Host;

fn host(id: &str) -> Host {
    serde_json::from_value(serde_json::json!({"id":id,"label":id,"hostname":format!("{id}.example"),"username":"tester"})).unwrap()
}

async fn read_only_webdav(
    file: &SyncedFile,
    reads: usize,
) -> (Arc<dyn CloudSyncService>, tokio::task::JoinHandle<()>) {
    let (base_url, server) = read_only_snapshot(
        serde_json::to_string(file).unwrap(), "/netcatty-vault.json", reads,
    ).await;
    let provider = SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url,
        remote_path: "/netcatty-vault.json".into(),
        username: None,
        password: None,
        token: Some("fixture".into()),
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap();
    (provider, server)
}

async fn read_only_snapshot(
    body: String,
    path: &'static str,
    reads: usize,
) -> (String, tokio::task::JoinHandle<()>) {
    read_only_snapshots(vec![(path, body); reads]).await
}

pub(crate) async fn read_only_snapshots(
    snapshots: Vec<(&'static str, String)>,
) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    const DOWNLOAD: &str = "/download/fixture?signature=synthetic";
    let mut requests = Vec::new();
    for (path, body) in snapshots {
        if path == "/v1.0/me/drive/special/approot:/vault.json" {
            let item = serde_json::json!({
                "id": "fixture",
                "@microsoft.graph.downloadUrl": format!("{base}{DOWNLOAD}"),
            });
            requests.push((path, item.to_string()));
            requests.push((DOWNLOAD, body));
        } else {
            requests.push((path, body));
        }
    }
    let server = tokio::spawn(async move {
        for (path, body) in requests {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut lines = BufReader::new(&mut stream).lines();
            assert_eq!(
                lines.next_line().await.unwrap().unwrap(),
                format!("GET {path} HTTP/1.1")
            );
            let mut authorized = false;
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
                if let Some((key, value)) = line.split_once(':') {
                    if key.eq_ignore_ascii_case("authorization") {
                        assert_ne!(path, DOWNLOAD, "downloadUrl must not receive Authorization");
                        authorized |= value.trim() == "Bearer fixture";
                    }
                }
            }
            if path.starts_with("/v1.0/me/drive/") {
                assert!(authorized, "Graph request missing fixture token: {path}");
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\nETag: \"fixture\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (base, server)
}

#[tokio::test]
async fn smart_merge_remote_superset_only_reads_each_backend() {
    let dir = tempfile::tempdir().unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("shared"));
    local.monitor_panels = Some(vec![]);
    local.browser_bookmarks = Some(vec![]);
    let mut cloud = local.clone();
    cloud.hosts.push(host("remote"));
    let file = SyncRuntime::new(dir.path().join("seed")).crypto.encrypt_payload_with_password(
        &cloud, "fixture", EncryptMeta {
            version: 8, updated_at: 1_700_000_000_000, device_id: "remote".into(),
            device_name: None, app_version: "fixture".into(), sync_schema_version: None,
        },
    ).unwrap();
    let body = serde_json::to_string(&file).unwrap();
    let gist = serde_json::json!({
        "id": "fixture", "files": {"netcatty-vault.json": {"content": body}}
    });
    let (api, gist_server) = read_only_snapshot(gist.to_string(), "/gists/fixture", 1).await;
    let github = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(), gist_id: Some("fixture".into()),
        filename: None, api_base: Some(api),
    }).unwrap();
    let (base, s3_server) = read_only_snapshot(body, "/bucket/vault.json", 1).await;
    let s3 = Arc::new(S3SyncProvider::new(
        base, "local".into(), "bucket".into(), "vault.json".into(),
        "fixture".into(), "fixture".into(), true,
    ).unwrap());
    let (dav, dav_server) = read_only_webdav(&file, 1).await;
    for (name, provider, server) in [
        ("webdav", dav, dav_server), ("s3", s3, s3_server), ("gist", github, gist_server),
    ] {
        let mut rt = SyncRuntime::new(dir.path().join(name));
        let key = rt.unlock_master_key("fixture").unwrap();
        rt.state.strategy = CloudSyncStrategy::SmartMerge;
        let result = rt.manual_provider(provider, &local, "fixture", &key, None)
            .await.unwrap();
        assert_eq!(result.version, 8, "{name}");
        assert_eq!(rt.state.local_version, 0, "{name}");
        assert!(rt.state.last_synced_base.is_none(), "{name}");
        let merged = result.payload.as_ref().unwrap();
        assert_eq!(merged.hosts.len(), 2, "{name}");
        assert_eq!(
            canonical_payload_hash(&merged).unwrap(),
            canonical_payload_hash(&cloud).unwrap(),
            "{name}"
        );
        result.apply(&mut rt, &key, &SyncProviderCredentials::default(), |_| Ok(())).unwrap();
        assert_eq!(rt.state.local_version, 8, "{name}");
        assert_eq!(rt.state.last_synced_base.as_ref().unwrap().hosts.len(), 2, "{name}");
        server.await.unwrap();
    }
}

pub(crate) async fn drive_write_server(path: &'static str, first: String, changed: Option<String>) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let write = if path.starts_with("/drive/") {
            "PATCH /upload/drive/v3/files/fixture?uploadType=media".to_owned()
        } else { format!("PUT {path}") };
        let mut current = first.clone();
        for step in 0..if changed.is_some() { 3 } else { 2 } {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            reader.read_line(&mut request).await.unwrap();
            let expected = if step == 1 { write.clone() } else { format!("GET {path}") };
            assert_eq!(request, format!("{expected} HTTP/1.1\r\n"));
            let mut tag = None;
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                if line == "\r\n" { break; }
                let (name, value) = line.split_once(':').unwrap();
                if name.eq_ignore_ascii_case("if-match") { tag = Some(value.trim().to_owned()); }
                if name.eq_ignore_ascii_case("content-length") { length = value.trim().parse().unwrap(); }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).await.unwrap();
            let (status, body, etag) = match step {
                0 => {
                    if let Some(replacement) = &changed { current = replacement.clone(); }
                    ("200 OK", first.clone(), "old")
                }
                1 => {
                    assert!(length > 0);
                    let stale = current != first;
                    eprintln!("{write} If-Match={tag:?} stale={stale}");
                    assert_eq!(tag.as_deref(), Some("\"old\""));
                    if stale {
                        ("412 Precondition Failed", String::new(), "new")
                    } else {
                        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                        assert_eq!(wire["meta"]["version"], 9);
                        ("200 OK", r#"{"id":"fixture"}"#.into(), "accepted")
                    }
                }
                _ => ("200 OK", current.clone(), "new"),
            };
            let reply = format!("HTTP/1.1 {status}\r\nETag: \"{etag}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (base, server)
}

#[tokio::test]
async fn drive_download_validators_are_not_interchangeable() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use netcatty_transport::types::TransportError;

    async fn missing_metadata(origin: &TcpListener, google: bool) {
        let (mut socket, _) = origin.accept().await.unwrap();
        let mut line = String::new();
        BufReader::new(&mut socket).read_line(&mut line).await.unwrap();
        if google {
            assert!(line.starts_with("GET /drive/v2/files/fixture?"));
        } else {
            assert_eq!(line, "GET /v1.0/me/drive/special/approot:/vault.json HTTP/1.1\r\n");
        }
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
    }

    let body = serde_json::json!({"meta": {
        "version":8, "updatedAt":1, "deviceId":"peer", "appVersion":"fixture",
        "iv":"iv", "salt":"salt", "algorithm":"fixture", "kdf":"fixture"
    }, "payload":"synthetic"}).to_string();
    for google in [true, false] {
        for mode in ["redirect", "absent", "weak"] {
            let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = origin.local_addr().unwrap().port();
            let provider: Box<dyn CloudSyncService> = if google {
                Box::new(GoogleDriveSyncProvider::new("fixture".into(), Some("fixture".into()), None)
                    .unwrap().with_loopback_port(port))
            } else {
                Box::new(OneDriveSyncProvider::new("fixture".into(), Some("vault.json".into()))
                    .unwrap().with_loopback_port(port))
            };
            let serve = async {
                let cdn = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let (mut stream, _) = origin.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).await.unwrap();
                assert!(line.starts_with("GET "));
                let header = match mode {
                    "redirect" => {
                        let reply = format!("HTTP/1.1 302 Found\r\nLocation: http://{}/blob\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", cdn.local_addr().unwrap());
                        stream.write_all(reply.as_bytes()).await.unwrap();
                        if !google {
                            missing_metadata(&origin, false).await;
                        }
                        (stream, _) = cdn.accept().await.unwrap();
                        let mut lines = BufReader::new(&mut stream).lines();
                        assert_eq!(lines.next_line().await.unwrap().unwrap(), "GET /blob HTTP/1.1");
                        loop {
                            let line = lines.next_line().await.unwrap().unwrap();
                            if line.is_empty() { break; }
                            assert!(!line.to_ascii_lowercase().starts_with("authorization:"));
                        }
                        "ETag: \"cdn-only\"\r\n"
                    }
                    "weak" => "ETag: W/\"weak\"\r\n",
                    _ => "",
                };
                let reply = format!("HTTP/1.1 200 OK\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(reply.as_bytes()).await.unwrap();
                if mode != "redirect" {
                    missing_metadata(&origin, google).await;
                }
                cdn
            };
            let (cdn, snapshot) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(serve, provider.pull_for_write())
            }).await.unwrap();
            let (file, condition) = snapshot.unwrap();
            let mut file = file.unwrap();
            assert_eq!(file.payload, "synthetic");
            assert!(condition.is_none());
            file.meta.version += 1;
            tokio::select! {
                _ = origin.accept() => panic!("unexpected origin write"),
                _ = cdn.accept() => panic!("unexpected CDN write"),
                result = provider.push_checked(&file, condition.as_ref()) => {
                    assert!(matches!(result, Err(TransportError::Unsupported(_))));
                }
            }
            eprintln!("{:?} {mode}: read v8, replacement blocked before send", provider.provider());
        }
    }
}

#[tokio::test]
async fn smart_merge_drives_retry_reopen_and_reject_same_version_replacement() {
    use crate::runtime::cloud_connections::{self, Connection};
    use crate::runtime::settings_runtime::SettingsRuntime;

    for (id, path) in [
        ("google", "/drive/v3/files/fixture?alt=media"),
        ("onedrive", "/v1.0/me/drive/special/approot:/vault.json:/content"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut rt = SyncRuntime::new(dir.path().join("sync"));
            let key = rt.unlock_master_key("fixture").unwrap();
            let vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
            let settings = SettingsRuntime::open_in_dir(dir.path().join("vault")).unwrap();
            (rt, key, vault, settings)
        };
        let (mut rt, mut key, mut vault, mut settings) = open();
        let mut local = SyncPayload::default();
        local.hosts.push(host("shared"));
        local.monitor_panels = Some(vec![]);
        local.browser_bookmarks = Some(vec![]);
        vault.replace_payload(local).unwrap();
        let mut cloud = vault.cloud_payload().unwrap();
        cloud.hosts.push(host("remote"));
        let encrypt = |payload: &SyncPayload| {
            let file = WebCryptoCompatibleCrypto.encrypt_payload_with_password(payload, "fixture", EncryptMeta {
                version: 8, updated_at: 1_700_000_000_000, device_id: "peer".into(),
                device_name: None, app_version: "fixture".into(), sync_schema_version: None,
            }).unwrap();
            serde_json::to_string(&file).unwrap()
        };
        let first = encrypt(&cloud);
        cloud.hosts[1] = host("concurrent");
        let changed = encrypt(&cloud);
        let creds = SyncProviderCredentials {
            google_file_id: "fixture".into(), onedrive_folder_or_file: "vault.json".into(),
            ..Default::default()
        };
        for step in 0..6 {
            if step == 2 {
                (rt, key, vault, settings) = open();
            }
            let (base, server) = if step == 3 {
                let mut edit = vault.portable_payload().unwrap();
                edit.hosts[0].label = "local edit".into();
                vault.replace_payload(edit).unwrap();
                drive_write_server(path, first.clone(), Some(changed.clone())).await
            } else if step == 5 {
                drive_write_server(path, first.clone(), None).await
            } else {
                read_only_snapshot(if step == 4 { changed.clone() } else { first.clone() }, path, 1).await
            };
            let port = url::Url::parse(&base).unwrap().port().unwrap();
            let provider: Arc<dyn CloudSyncService> = if id == "google" {
                Arc::new(GoogleDriveSyncProvider::new("fixture".into(), Some("fixture".into()), None)
                    .unwrap().with_loopback_port(port))
            } else {
                Arc::new(OneDriveSyncProvider::new("fixture".into(), Some("vault.json".into()))
                    .unwrap().with_loopback_port(port))
            };
            let last = cloud_connections::list(&settings).get(id).and_then(|c| c.last_version);
            assert_eq!(last, (step > 0).then_some(8));
            let before = vault.cloud_payload().unwrap();
            let result = rt.manual_provider_with_choice(provider, &before, "fixture", &key,
                (last, &creds), ManualChoice::Sync).await;
            tokio::time::timeout(std::time::Duration::from_secs(30), server).await.unwrap().unwrap();
            if step == 5 {
                assert_eq!(result.unwrap().version, 9);
                assert!(rt.state.pending_conflict.is_none());
            } else if step >= 3 {
                if step == 3 {
                    let message = result.as_ref().err().unwrap().to_string();
                    assert!(message.contains("412") && message.contains("Review both copies"));
                    assert_eq!(rt.state.sync_state, SyncState::Conflict);
                    assert_eq!(rt.review_snapshot.as_ref().unwrap().signature,
                        create_synced_file_signature(Some(&serde_json::from_str(&changed).unwrap())));
                }
                assert_eq!(vault.cloud_payload().unwrap().hosts[0].label, "local edit");
                assert_eq!(rt.state.local_version, 8);
                assert!(matches!(result, Err(DomainError::SyncBlocked(_))), "{id}");
                assert!(rt.state.pending_conflict.is_some());
            } else {
                let (version, _) = result.unwrap().apply(&mut rt, &key, &creds, |payload| {
                    vault.apply_manual_merge(&before, payload, false)
                }).unwrap();
                assert_eq!(version, 8);
                cloud_connections::remember(&mut settings, &vault, id, &creds, Connection {
                    name: id.into(), last_version: Some(version), ..Default::default()
                }).unwrap();
            }
            let rows = rt.visible_history();
            let label = if id == "google" { "Google Drive" } else { "Microsoft OneDrive" };
            assert!(rows.iter().all(|row| row.provider.label() == label));
            if step < 3 {
                assert_eq!(rows.len(), 1, "unchanged {id} snapshot recorded again");
                assert_eq!((rows[0].action, rows[0].version), (SyncHistoryAction::Download, 8));
            } else if step == 3 {
                assert_eq!(rows[0].failure, Some(HistoryFailure::Http(412)));
            } else if step == 5 {
                assert_eq!((rows[0].action, rows[0].version), (SyncHistoryAction::Upload, 9));
            }
            let saved = vault.cloud_payload().unwrap();
            assert_eq!(saved.hosts.len(), 2);
            assert_eq!(saved.hosts[1].id, "remote");
        }
    }
}

#[tokio::test]
async fn smart_merge_webdav_profile_retries_and_checks_same_version_after_restart() {
    use crate::runtime::cloud_connections::{self, Connection};
    use crate::runtime::settings_runtime::SettingsRuntime;

    let dir = tempfile::tempdir().unwrap();
    let open = || {
        let mut rt = SyncRuntime::new(dir.path().join("sync"));
        rt.unlock_master_key("fixture").unwrap();
        let vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
        let settings = SettingsRuntime::open_in_dir(dir.path().join("vault")).unwrap();
        (rt, vault, settings)
    };
    let (mut rt, mut vault, mut settings) = open();
    let (webdav_url, stored) = super::super::tests::spawn_mock_gist_server().await;
    let creds = SyncProviderCredentials {
        webdav_url, webdav_path: "dav/vault".into(), webdav_auth: netcatty_domain::models::WebDavAuthType::Token,
        webdav_token: "fixture".into(), ..Default::default()
    };
    cloud_connections::remember(&mut settings, &vault, "webdav", &creds, Connection {
        name: "WebDAV".into(), ..Default::default()
    }).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("shared"));
    local.monitor_panels = Some(vec![]);
    local.browser_bookmarks = Some(vec![]);
    vault.replace_payload(local).unwrap();
    let mut cloud = vault.cloud_payload().unwrap();
    cloud.hosts.push(host("remote"));
    let encrypt = |payload: &SyncPayload| {
        let file = WebCryptoCompatibleCrypto.encrypt_payload_with_password(payload, "fixture", EncryptMeta {
            version: 8, updated_at: 1_700_000_000_000, device_id: "peer".into(),
            device_name: None, app_version: "fixture".into(), sync_schema_version: None,
        }).unwrap();
        serde_json::to_string(&file).unwrap()
    };
    let first = encrypt(&cloud);
    *stored.lock() = Some(first.clone());
    for _ in 0..2 {
        rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.unwrap();
        assert_eq!(cloud_connections::list(&settings)["webdav"].last_version, Some(8));
        assert_eq!(vault.cloud_payload().unwrap().hosts.len(), 2);
        assert_eq!(stored.lock().as_ref(), Some(&first));
    }
    drop((rt, vault, settings));
    let (mut rt, mut vault, mut settings) = open();
    let connection = &cloud_connections::list(&settings)["webdav"];
    assert_eq!(connection.last_version, Some(8));
    // Restore only the synthetic secret into the fresh in-memory keyring.
    vault.store_cloud_credentials(&connection.credential_slot, &creds).unwrap();
    assert_eq!(rt.inspect_profile(&vault, &settings).await.unwrap(), CloudInspection::Unchanged);
    rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.unwrap();
    assert_eq!(stored.lock().as_ref(), Some(&first));
    cloud.hosts[1] = host("concurrent");
    let changed = encrypt(&cloud);
    *stored.lock() = Some(changed.clone());
    assert!(matches!(rt.inspect_profile(&vault, &settings).await, Err(DomainError::SyncBlocked(_))));
    assert_eq!(stored.lock().as_ref(), Some(&changed));
    assert_eq!(vault.cloud_payload().unwrap().hosts[1].id, "remote");
}

#[tokio::test]
async fn smart_merge_webdav_legacy_omission_inherits_but_empty_deletes() {
    let mut local = SyncPayload::default();
    local.hosts.push(host("shared"));
    local.monitor_panels = Some(vec![serde_json::json!({"id":"panel","title":"CPU"})]);
    local.browser_bookmarks = Some(serde_json::from_value(serde_json::json!([{
        "id":"bookmark", "title":"app", "url":"https://app.invalid/", "scope":"host",
        "hostId":"shared", "icon":"A", "color":"#247969", "order":0, "createdAt":1, "updatedAt":1
    }])).unwrap());
    for (omit_panels, omit_bookmarks) in [(true, false), (false, true), (false, false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = SyncRuntime::new(dir.path().into());
        let key = rt.unlock_master_key("fixture").unwrap();
        let (base, stored) = super::super::tests::spawn_mock_gist_server().await;
        let provider: Arc<dyn CloudSyncService> = Arc::new(
            WebDavSyncProvider::new(base, "dav/vault".into(), None, None).unwrap(),
        );
        rt.remember_legacy_provider(provider.as_ref(), &local, &key).unwrap();
        let mut remote = local.clone();
        remote.monitor_panels = (!omit_panels).then(Vec::new);
        remote.browser_bookmarks = (!omit_bookmarks).then(Vec::new);
        let file = rt.crypto.encrypt_sync_payload(&remote, &key, EncryptMeta {
            version: 8, updated_at: 1_700_000_000_000, device_id: "peer".into(),
            device_name: None, app_version: "fixture".into(), sync_schema_version: None,
        }).unwrap();
        *stored.lock() = Some(serde_json::to_string(&file).unwrap());
        let result = rt.manual_provider(provider.clone(), &local, "fixture", &key, Some(7)).await.unwrap();
        assert_eq!(result.version, if omit_panels || omit_bookmarks { 9 } else { 8 });
        let merged = result.payload.unwrap();
        assert_eq!(merged.monitor_panels.as_ref().unwrap().len(), usize::from(omit_panels));
        assert_eq!(merged.browser_bookmarks.as_ref().unwrap().len(), usize::from(omit_bookmarks));
        let saved = SyncRuntime::remote_snapshot(provider.as_ref(), "fixture").await.unwrap().unwrap();
        assert_eq!(saved.monitor_panels, merged.monitor_panels);
        assert_eq!(saved.browser_bookmarks, merged.browser_bookmarks);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_pause_survives_rotation_without_a_new_write() {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};

    let dir = tempfile::tempdir().unwrap();
    let puts = Arc::new(parking_lot::Mutex::new(0));
    let (base, stored) = super::super::tests::mock_with_put_count(puts.clone(), None, false).await;
    let mut creds = SyncProviderCredentials {
        webdav_url: base,
        webdav_path: "dav/vault".into(),
        webdav_auth: netcatty_domain::models::WebDavAuthType::Token,
        webdav_token: "first".into(),
        ..Default::default()
    };
    let config = cloud_connections::build_sync_provider_config("webdav", &creds).unwrap();
    let provider = SyncRuntime::build_provider(&config).unwrap();
    let review_id = provider.webdav_review_id().unwrap();
    let path = dir.path().join(format!("webdav-412-{review_id}"));
    let generation = uuid::Uuid::new_v4();
    fs::write(&path, generation.as_bytes()).unwrap();
    creds.edit_webdav_token("second".into());
    creds.edit_webdav_token("third".into());
    let mut settings = SettingsRuntime::open_in_dir(dir.path().join("settings")).unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
    let mut draft = SyncPayload::default();
    draft.hosts.push(host("draft"));
    vault.replace_payload(draft).unwrap();
    cloud_connections::remember(&mut settings, &vault, "webdav", &creds, Default::default()).unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    rt.unlock_master_key("fixture").unwrap();
    assert_eq!(rt.inspect_profile(&vault, &settings).await.unwrap(), CloudInspection::Paused);
    for tick in [netcatty_sync_core::Tick::Inspect, netcatty_sync_core::Tick::Edits] {
        let result = rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), Some(tick)).await;
        assert!(result.unwrap_err().to_string().contains("upload paused"));
    }
    assert_eq!(fs::read(path).unwrap(), generation.as_bytes());
    assert_eq!(vault.cloud_payload().unwrap().hosts[0].label, "draft");
    assert_eq!(*puts.lock(), 0);
    assert!(stored.lock().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_rejected_write_keeps_bases_and_requires_manual_sync() {
    rejected_write(None).await;
}

#[cfg(any(target_os = "linux", windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unrelated_files_do_not_pause_webdav_uploads() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let key = rt.unlock_master_key("fixture").unwrap();
    let puts = Arc::new(parking_lot::Mutex::new(0));
    let (base, stored) = super::super::tests::mock_with_put_count(puts.clone(), None, false).await;
    let provider = Arc::new(WebDavSyncProvider::new(base, "dav/vault".into(), None, None).unwrap());
    let (_, create) = provider.pull_for_write().await.unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("survivor"));
    fs::write(dir.path().join(".electron-partial"), []).unwrap();
    fs::write(dir.path().join(".electron-repair"), []).unwrap();
    rt.push_payload(provider, &local, &key, None, create.as_ref(), false).await.unwrap();
    assert_eq!(*puts.lock(), 1);
    assert!(stored.lock().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_restart_after_rejection() {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};
    use netcatty_sync_core::Tick;
    let Ok(root) = std::env::var("NC_TEST_412_ROOT") else {
        for case in ["retarget", "rotate", "disk", "missing", "same", "newer"] {
            rejected_write(Some(case)).await;
        }
        return;
    };
    let root = std::path::PathBuf::from(root);
    let mut rt = SyncRuntime::new(root.clone());
    rt.unlock_master_key("fixture").unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.join("settings")).unwrap();
    let mut source = VaultRuntime::open_in_dir(root.join("source"), true).unwrap();
    assert_eq!(source.cloud_payload().unwrap().hosts[0].label, "edited");
    let base = std::env::var("NC_TEST_412_URL").unwrap();
    assert!(base.strip_prefix("http://127.0.0.1:").unwrap().parse::<u16>().is_ok());
    let case = std::env::var("NC_CASE").unwrap();
    let connection = &cloud_connections::list(&settings)["webdav"];
    // The isolated vault's secret store is process-local.
    let mut creds: SyncProviderCredentials = serde_json::from_str(&std::env::var("NC_TEST_CREDS").unwrap()).unwrap();
    assert_eq!(creds.webdav_url, base);
    if case == "rotate" {
        creds.edit_webdav_token("second".into());
        creds.edit_webdav_token("third".into());
        let other = WebDavSyncProvider::new(base.clone(), "dav/vault".into(), None, None).unwrap()
            .with_bearer_token(Some("separate-account".into()));
        assert!(rt.webdav_review(&other).unwrap().is_none());
        let moved = WebDavSyncProvider::new(base.clone(), "dav/other".into(), None, None).unwrap()
            .with_bearer_token(Some("third".into())).with_bearer_scope(creds.webdav_bearer_scope.clone());
        assert!(rt.webdav_review(&moved).unwrap().is_none());
    }
    source.store_cloud_credentials(&connection.credential_slot, &creds).unwrap();
    let provider = SyncRuntime::build_provider(&cloud_connections::build_sync_provider_config("webdav", &creds).unwrap()).unwrap();
    let before = provider.pull_verified().await.unwrap().unwrap();
    let inspection = rt.inspect_profile(&source, &settings).await.unwrap();
    eprintln!("inspection={inspection:?}");
    for tick in [Tick::Inspect, Tick::Edits] {
        assert!(rt.sync_profile(&mut source, &mut settings, &mut ProfileProgress::default(), Some(tick)).await.is_err());
        assert_eq!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused);
    }
    assert_eq!(inspection, CloudInspection::Paused);
    let local = source.cloud_payload().unwrap();
    let key = rt.unlocked_credentials().unwrap().0;
    let context = (connection.last_version, &creds);
    assert!(rt.manual_provider_with_choice(provider.clone(), &local, "fixture", &key, context, ManualChoice::Sync).await.is_err());
    assert!(rt.state.pending_conflict.is_some());
    let snapshot = rt.review_snapshot.clone().unwrap();
    let mut stale = local.clone();
    stale.hosts[0].label = "changed-after-review".into();
    assert!(rt.manual_provider_with_choice(provider.clone(), &stale, "fixture", &key, context,
        ManualChoice::Resolve(ConflictResolution::UseLocal, snapshot.clone())).await.is_err());
    assert!(rt.webdav_review(provider.as_ref()).unwrap().is_some());
    let download = rt.manual_provider_with_choice(provider.clone(), &local, "fixture", &key, context,
        ManualChoice::Resolve(ConflictResolution::UseRemote, snapshot.clone())).await.unwrap();
    assert!(download.apply(&mut rt, &key, &creds, |_| Err(DomainError::Storage("refused".into()))).is_err());
    assert_eq!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused);
    assert_eq!(source.cloud_payload().unwrap().hosts[0].label, "edited");
    assert_eq!(serde_json::to_vec(&before).unwrap(), serde_json::to_vec(&provider.pull_verified().await.unwrap().unwrap()).unwrap());
    let resolution = if context.0.is_none() { ConflictResolution::UseLocal } else { ConflictResolution::UseRemote };
    let accepted = rt.manual_provider_with_choice(provider.clone(), &local, "fixture", &key, context,
        ManualChoice::Resolve(resolution, snapshot)).await.unwrap();
    assert!(rt.webdav_review(provider.as_ref()).unwrap().is_some());
    accepted.apply(&mut rt, &key, &creds, |payload| source.apply_manual_merge(&local, payload, false)).unwrap();
    assert!(rt.webdav_review(provider.as_ref()).unwrap().is_none());
    assert_eq!(source.cloud_payload().unwrap().hosts[0].label, if context.0.is_none() { "edited" } else { "peer-edit" });
    assert_ne!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_restart_before_put_reply() {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};
    if let Ok(root) = std::env::var("NC_INFLIGHT_ROOT") {
        let port: u16 = std::env::var("NC_INFLIGHT_PORT").unwrap().parse().unwrap();
        let mut rt = SyncRuntime::new(root.into());
        let key = rt.unlock_master_key("fixture").unwrap();
        let provider = Arc::new(WebDavSyncProvider::new(format!("http://127.0.0.1:{port}"), "dav/vault".into(), Some("fixture".into()), Some("secret".into())).unwrap());
        let (_, create) = provider.pull_for_write().await.unwrap();
        let mut local = SyncPayload::default();
        local.hosts.push(host("inflight"));
        rt.push_payload(provider, &local, &key, None, create.as_ref(), false).await.unwrap();
        panic!("unexpected reply");
    }
    let dir = tempfile::tempdir().unwrap();
    let puts = Arc::new(parking_lot::Mutex::new(0));
    let (base, _) = super::super::tests::mock_with_put_count(puts.clone(), None, true).await;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "runtime::sync_runtime::manual::tests::webdav_restart_before_put_reply"])
        .env("NC_INFLIGHT_ROOT", dir.path())
        .env("NC_INFLIGHT_PORT", base.rsplit(':').next().unwrap())
        .spawn().unwrap();
    let received = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while *puts.lock() == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await;
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    received.unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    rt.unlock_master_key("fixture").unwrap();
    let mut settings = SettingsRuntime::open_in_dir(dir.path().join("settings")).unwrap();
    let mut source = VaultRuntime::open_in_dir(dir.path().join("source"), true).unwrap();
    let creds = SyncProviderCredentials { webdav_url: base, webdav_path: "dav/vault".into(), webdav_username: "fixture".into(), webdav_password: "secret".into(), ..Default::default() };
    cloud_connections::remember(&mut settings, &source, "webdav", &creds, Default::default()).unwrap();
    assert_eq!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused);
    assert!(rt.sync_profile(&mut source, &mut settings, &mut ProfileProgress::default(), Some(netcatty_sync_core::Tick::Edits)).await.is_err());
    assert_eq!(*puts.lock(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_cas_two_profiles() {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};
    use netcatty_sync_core::Tick;
    if let Ok(root) = std::env::var("NC_CAS_ROOT") {
        let id = std::env::var("NC_CAS_ID").unwrap();
        let won = id == std::env::var("NC_CAS_FIRST").unwrap();
        let cold = std::env::var_os("NC_CAS_COLD").is_some();
        let port: u16 = std::env::var("NC_CAS_PORT").unwrap().parse().unwrap();
        let root = std::path::PathBuf::from(root);
        let mut rt = SyncRuntime::new(root.join("sync"));
        if !cold { rt.state.device_id = id.clone(); }
        rt.unlock_master_key("fixture").unwrap();
        let mut vault = VaultRuntime::open_in_dir(root.join("vault"), true).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(root.join("settings")).unwrap();
        let creds = SyncProviderCredentials {
            webdav_url: format!("http://127.0.0.1:{port}"), webdav_path: "dav/vault".into(),
            webdav_username: "fixture".into(), webdav_password: "secret".into(),
            ..Default::default()
        };
        if cold {
            let connection = &cloud_connections::list(&settings)["webdav"];
            vault.store_cloud_credentials(&connection.credential_slot, &creds).unwrap();
            assert_eq!(rt.state.device_id, id);
            if !won {
                assert_eq!(rt.inspect_profile(&vault, &settings).await.unwrap(), CloudInspection::Paused);
                for tick in [Tick::Inspect, Tick::Edits] {
                    assert!(rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), Some(tick)).await.is_err());
                }
            }
        } else {
            cloud_connections::remember(&mut settings, &vault, "webdav", &creds, Default::default()).unwrap();
            let mut local = SyncPayload::default();
            local.hosts.push(host("shared"));
            local.monitor_panels = Some(vec![]);
            local.browser_bookmarks = Some(vec![]);
            vault.replace_payload(local).unwrap();
            rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.unwrap();
            assert_eq!(rt.state.local_version, 8);
            let mut local = vault.cloud_payload().unwrap();
            assert_eq!(local.hosts.len(), 2);
            assert_eq!(local.hosts[0].label, "shared");
            local.hosts[0].label = id.clone();
            vault.replace_payload(local).unwrap();
            let result = rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await;
            if won {
                result.unwrap();
            } else {
                assert!(result.is_err());
                assert_eq!(rt.history[0].failure, Some(HistoryFailure::Http(412)));
            }
        }
        let version = if won { 9 } else { 8 };
        assert_eq!(rt.state.local_version, version);
        assert_eq!(cloud_connections::list(&settings)["webdav"].last_version, Some(version));
        assert_eq!(vault.cloud_payload().unwrap().hosts[0].label, id);
        eprintln!("{id} cold={cold} committed=v{version} won={won}");
        return;
    }

    for first in ["A", "B"] {
        let dir = tempfile::tempdir().unwrap();
        let puts = Arc::new(parking_lot::Mutex::new(0));
        let (base, stored) = super::super::tests::mock_dav(puts.clone(), None, false, Some(first)).await;
        let mut seed = SyncPayload::default();
        seed.hosts.push(host("shared"));
        seed.monitor_panels = Some(vec![]);
        seed.browser_bookmarks = Some(vec![]);
        let mut source = VaultRuntime::open_in_dir(dir.path().join("seed"), true).unwrap();
        source.replace_payload(seed).unwrap();
        let mut seed = source.cloud_payload().unwrap();
        seed.hosts.push(host("seed"));
        let file = WebCryptoCompatibleCrypto.encrypt_payload_with_password(&seed, "fixture", EncryptMeta {
            version: 8, updated_at: 1_700_000_000_000, device_id: "seed".into(),
            device_name: None, app_version: "fixture".into(), sync_schema_version: None,
        }).unwrap();
        *stored.lock() = Some(serde_json::to_string(&file).unwrap());
        let run = |cold: bool| {
            let children = ["A", "B"].map(|id| {
                let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
                if cold { cmd.env("NC_CAS_COLD", "1"); }
                cmd.args(["--exact", "runtime::sync_runtime::manual::tests::webdav_cas_two_profiles", "--nocapture"])
                    .env("NC_CAS_ROOT", dir.path().join(id)).env("NC_CAS_ID", id)
                    .env("NC_CAS_FIRST", first).env("NC_CAS_PORT", base.rsplit(':').next().unwrap())
                    .spawn().unwrap()
            });
            let statuses = children.map(|mut child| child.wait().unwrap());
            assert!(statuses.iter().all(|status| status.success()));
            assert_eq!(*puts.lock(), 2);
        };
        run(false);
        let bytes = stored.lock().clone().unwrap();
        let winner: SyncedFile = serde_json::from_str(&bytes).unwrap();
        assert_eq!(winner.meta.version, 9);
        assert_eq!(winner.meta.device_id, first);
        let payload = WebCryptoCompatibleCrypto.decrypt_cloud_payload(&winner, "fixture").unwrap();
        assert_eq!(payload.hosts[0].label, first);
        run(true);
        assert_eq!(stored.lock().as_ref(), Some(&bytes));
        eprintln!("server v8 -> v9 {first}, unchanged after both restarts");
    }
}

async fn rejected_write(restart: Option<&str>) {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("fixture").unwrap();
    let puts = Arc::new(parking_lot::Mutex::new(0));
    let lock = dir.path().join("sync-state.lock");
    let disk = restart == Some("disk");
    let rotate = restart == Some("rotate");
    let retarget = restart == Some("retarget");
    let (base, stored) = super::super::tests::mock_with_put_count(puts.clone(), disk.then(|| lock.clone()), false).await;
    let (endpoint, control) = super::super::tests::spawn_mock_gist_server().await;
    let mut creds = SyncProviderCredentials {
        webdav_url: base.clone(), webdav_path: "dav/vault".into(),
        webdav_username: "fixture".into(), webdav_password: "secret".into(),
        webdav_auth: if rotate || retarget { netcatty_domain::models::WebDavAuthType::Token } else { Default::default() }, webdav_token: "first".into(),
        ..Default::default()
    };
    if retarget {
        creds.webdav_url = endpoint.clone();
        creds.webdav_token = "initial".into();
        creds.edit_webdav_token("first".into());
        creds.webdav_url = base.clone();
    }
    let provider = SyncRuntime::build_provider(&cloud_connections::build_sync_provider_config("webdav", &creds).unwrap()).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("original"));
    let (_, create) = provider.pull_for_write().await.unwrap();
    if disk {
        fs::rename(&lock, lock.with_extension("saved")).unwrap();
        fs::create_dir(&lock).unwrap();
        assert!(rt.push_payload(provider.clone(), &local, &key, None, create.as_ref(), false).await.is_err());
        assert_eq!(*puts.lock(), 0);
        assert!(stored.lock().is_none());
        fs::remove_dir(&lock).unwrap();
        fs::rename(lock.with_extension("saved"), &lock).unwrap();
    }
    rt.push_payload(provider.clone(), &local, &key, None, create.as_ref(), false)
        .await.unwrap();
    let (_, reviewed) = provider.pull_for_write().await.unwrap();
    let prior = rt.state.last_synced_base.clone().unwrap();
    let persisted = SyncRuntime::new(dir.path().into());
    let encrypted_base = persisted.encrypted_base.unwrap();
    let encrypted_replicas = persisted.encrypted_replica_store.unwrap();
    let anchors = rt.remote_anchors.clone();
    let mut concurrent = prior.clone();
    concurrent.hosts[0].label = "peer-edit".into();
    let mut file: SyncedFile = serde_json::from_str(stored.lock().as_ref().unwrap()).unwrap();
    file = rt.crypto.encrypt_sync_payload(&concurrent, &key, EncryptMeta {
        version: file.meta.version + u64::from(restart == Some("newer")),
        updated_at: file.meta.updated_at,
        device_id: file.meta.device_id,
        device_name: None,
        app_version: file.meta.app_version,
        sync_schema_version: None,
    }).unwrap();
    let changed = serde_json::to_string(&file).unwrap();
    *stored.lock() = Some(changed.clone());
    local.hosts[0].label = "edited".into();
    let result = rt.push_payload(provider.clone(), &local, &key, Some(&prior), reviewed.as_ref(), false).await;
    let error = result.err().unwrap().to_string();
    eprintln!("{error}");
    assert!(error.contains("HTTP 412"));
    if disk {
        fs::remove_dir(&lock).unwrap();
        fs::rename(lock.with_extension("saved"), &lock).unwrap();
    }
    assert_eq!(stored.lock().as_ref(), Some(&changed));
    if !disk {
        assert_eq!(rt.history[0].failure, Some(HistoryFailure::Http(412)));
    }
    assert!(rt.webdav_review(provider.as_ref()).unwrap().is_some());
    let other = WebDavSyncProvider::new(base.clone(), "dav/other".into(), None, None).unwrap();
    assert!(rt.webdav_review(&other).unwrap().is_none());
    assert!(SyncRuntime::new(dir.path().join("other")).webdav_review(provider.as_ref()).unwrap().is_none());
    let independent = WebDavSyncProvider::new(endpoint, "dav/vault".into(), None, None).unwrap();
    let (_, create) = independent.pull_for_write().await.unwrap();
    let wire = domain_to_transport_synced(&file);
    rt.push_checked(&independent, &wire, create.as_ref(), None).await.unwrap();
    assert!(control.lock().is_some());
    let (_, fresh) = provider.pull_for_write().await.unwrap();
    assert!(rt.push_checked(provider.as_ref(), &wire, fresh.as_ref(), None).await.is_err());
    assert_eq!(*puts.lock(), 2);
    let mut settings = SettingsRuntime::open_in_dir(dir.path().join("settings")).unwrap();
    let mut source = VaultRuntime::open_in_dir(dir.path().join("source"), true).unwrap();
    source.replace_payload(local).unwrap();
    cloud_connections::remember(
        &mut settings, &source, "webdav", &creds,
        cloud_connections::Connection { last_version: matches!(restart, Some("same" | "newer")).then_some(1), ..Default::default() },
    ).unwrap();
    rt.schedule.manual_success(std::time::Instant::now());
    rt.lock_master_key();
    rt.unlock_master_key("fixture").unwrap();
    for _ in 0..3 {
        assert!(matches!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused));
    }
    if let Some(case) = restart {
        if retarget {
            creds.edit_webdav_token("second".into());
            let slot = &cloud_connections::list(&settings)["webdav"].credential_slot;
            source.store_cloud_credentials(slot, &creds).unwrap();
        }
        eprintln!("case={case}");
        let slot = &cloud_connections::list(&settings)["webdav"].credential_slot;
        let saved: SyncProviderCredentials = source.cloud_credentials(slot).unwrap().unwrap();
        if retarget {
            cloud_connections::disconnect(&mut settings, &source, "webdav").unwrap();
            assert!(source.cloud_credentials::<SyncProviderCredentials>(slot).unwrap().is_none());
            let other = SyncProviderCredentials {
                webdav_url: base.clone(), webdav_path: "dav/vault".into(),
                webdav_auth: netcatty_domain::models::WebDavAuthType::Token, webdav_token: "other-account".into(), ..Default::default()
            };
            cloud_connections::remember(&mut settings, &source, "webdav", &other, Default::default()).unwrap();
            assert_ne!(rt.inspect_profile(&source, &settings).await.unwrap(), CloudInspection::Paused);
            cloud_connections::disconnect(&mut settings, &source, "webdav").unwrap();
            cloud_connections::remember(&mut settings, &source, "webdav", &saved, Default::default()).unwrap();
        }
        drop((source, settings, rt));
        assert_eq!(*puts.lock(), 2);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "runtime::sync_runtime::manual::tests::webdav_restart_after_rejection", "--nocapture"])
            .env("NC_TEST_412_ROOT", dir.path()).env("NC_TEST_412_URL", base)
            .env("NC_TEST_CREDS", serde_json::to_string(&saved).unwrap())
            .env("NC_CASE", case)
            .output().unwrap();
        eprintln!("{} {} total PUT={}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr), *puts.lock());
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        let file = serde_json::from_str(stored.lock().as_ref().unwrap()).unwrap();
        let merged = WebCryptoCompatibleCrypto.decrypt_sync_payload(&file, "fixture").unwrap();
        eprintln!("cloud={}",merged.hosts[0].label);
        let upload = matches!(case, "missing" | "disk" | "rotate" | "retarget");
        assert_eq!(*puts.lock(), if upload { 3 } else { 2 });
        assert_eq!(merged.hosts[0].label, if upload { "edited" } else { "peer-edit" });
        assert!(SyncRuntime::new(dir.path().into()).webdav_review(provider.as_ref()).unwrap().is_none());
        return;
    }
    let local = source.portable_payload().unwrap();

    // Model only an explicit picker completion. The exporter itself truncates
    // existing destinations, so publish a private sibling without replacing.
    let save = |choice: Option<&std::path::Path>| -> Result<bool, Box<dyn std::error::Error>> {
        let Some(path) = choice else { return Ok(false) };
        let temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        rt.export_encrypted_local_backup(&local, &key, temp.path())?;
        temp.persist_noclobber(path)?;
        Ok(true)
    };
    let output = tempfile::tempdir().unwrap();
    assert!(!save(None).unwrap());
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
    let existing = output.path().join("existing.ncvault.json");
    std::fs::write(&existing, b"keep").unwrap();
    assert!(save(Some(&existing.join("blocked"))).is_err());
    assert!(save(Some(&existing)).is_err());
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");
    let saved = output.path().join("edited.ncvault.json");
    assert!(save(Some(&saved)).unwrap());
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 2);
    assert!(rt.webdav_review(provider.as_ref()).unwrap().is_some());
    assert_eq!(rt.state.local_version, 1);
    assert_eq!(rt.remote_anchors, anchors);
    rt.schedule.manual_success(std::time::Instant::now());
    assert!(!rt.schedule.webdav_review_required);
    drop(rt);
    let mut reopened = SyncRuntime::new(dir.path().into());
    let reopened_key = reopened.unlock_master_key("fixture").unwrap();
    let encrypted = std::fs::read_to_string(saved).unwrap();
    assert!(!encrypted.contains("edited"));
    let dest = dir.path().join("restored");
    let mut vault = VaultRuntime::open_in_dir(dest.clone(), true).unwrap();
    vault.import_official_backup(&encrypted, Some("fixture")).unwrap();
    drop(vault);
    let restored = VaultRuntime::open_in_dir(dest, true).unwrap().portable_payload().unwrap();
    assert_eq!(restored.hosts.len(), 1);
    assert_eq!(restored.hosts[0].label, "edited");
    assert_eq!(stored.lock().as_ref(), Some(&changed));
    assert_eq!(reopened.state.local_version, 1);
    assert_eq!(reopened.remote_anchors, anchors);
    assert_eq!(reopened.encrypted_base, Some(encrypted_base));
    assert_eq!(reopened.encrypted_replica_store, Some(encrypted_replicas));
    assert!(reopened.matches_provider_base("webdav", &prior, &reopened_key).unwrap());
    assert_eq!(reopened.state.last_synced_base, Some(prior));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn s3_history_records_only_applied_downloads_and_survives_reopen() {
    exercise_download_history("s3", "S3").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn github_history_records_only_applied_downloads_and_survives_reopen() {
    exercise_download_history("github", "GitHub Gist").await;
}

async fn exercise_download_history(id: &str, label: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("fixture").unwrap();
    let (base, stored) = super::super::tests::spawn_mock_gist_server().await;
    let provider: Arc<dyn CloudSyncService> = if id == "github" {
        SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture-token".into(),
            gist_id: Some("gist-mock-1".into()),
            filename: None,
            api_base: Some(base),
        }).unwrap()
    } else {
        Arc::new(S3SyncProvider::new(
            format!("{base}/gateway"), "local".into(), "netcatty-bucket".into(),
            "同步 A/#?%/netcatty-vault.json".into(), "fixture-id".into(),
            "fixture-secret".into(), true,
        ).unwrap().with_session_token(Some("fixture-session-token")).unwrap())
    };
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    rt.push_payload(provider.clone(), &local, &key, None, None, false).await.unwrap();
    let mut cloud = local.clone();
    cloud.hosts.push(host("private-host"));
    let file = rt.crypto.encrypt_payload_with_password(&cloud, "fixture", EncryptMeta {
        version: 8, updated_at: 1_700_000_000_000, device_id: "remote".into(),
        device_name: Some("Remote workstation".into()), app_version: "fixture".into(),
        sync_schema_version: None,
    }).unwrap();
    *stored.lock() = Some(serde_json::to_string(&file).unwrap());
    rt.state.strategy = CloudSyncStrategy::PreferCloud;
    let credentials = SyncProviderCredentials {
        github_gist_id: "selected-gist".into(),
        s3_prefix: Some("selected-prefix".into()),
        ..Default::default()
    };
    let previous_hash = rt.state.last_content_hash.clone();
    let previous_anchor = rt.remote_anchor(id).unwrap().signature.clone();
    let previous_providers = rt.encrypted_replica_store.clone();
    let previous_base = rt.encrypted_base.clone();
    for reject in [true, false] {
        let result = rt.manual_provider_with_choice(
            provider.clone(), &local, "fixture", &key, (Some(1), &credentials), ManualChoice::Sync,
        ).await.unwrap();
        assert_eq!(rt.visible_history().len(), 1);
        let applied = result.apply(&mut rt, &key, &credentials, |payload| {
            if reject { return Err(DomainError::Storage("fixture refusal".into())); }
            local = payload;
            Ok(())
        });
        assert_eq!(applied.is_err(), reject);
        let mut disk = SyncRuntime::new(dir.path().into());
        disk.unlock_master_key("fixture").unwrap();
        for state in [&rt, &disk] {
            assert_eq!(state.state.local_version, if reject { 1 } else { 8 });
            let base = state.state.last_synced_base.as_ref().unwrap();
            assert_eq!(base.hosts.len(), if reject { 1 } else { 2 });
            // Compare the typed provider baseline, just as the next legacy merge
            // would. A JSON round trip can materialize omitted host defaults.
            let provider_base = state.legacy_base_for(provider.as_ref(), &key, &local).unwrap().unwrap();
            let expected: SyncPayload = serde_json::from_value(serde_json::to_value(base).unwrap()).unwrap();
            assert_eq!(provider_base, expected);
            if reject {
                assert_eq!(state.encrypted_base, previous_base);
                assert_eq!(state.encrypted_replica_store, previous_providers);
                assert_eq!(state.state.last_content_hash, previous_hash);
                assert_eq!(state.remote_anchor(id).unwrap().signature, previous_anchor);
            } else {
                let anchor = state.remote_anchor(id).unwrap();
                assert_eq!(anchor.signature, create_synced_file_signature(Some(&file)));
                let resource = if id == "github" { "selected-gist" } else { "selected-prefix/netcatty-vault.json" };
                assert_eq!(anchor.resource_id.as_deref(), Some(resource));
            }
        }
    }
    assert_eq!(local.hosts.len(), 2);
    rt.manual_provider(provider.clone(), &local, "fixture", &key, Some(8)).await.unwrap();
    let disk = std::fs::read_to_string(dir.path().join("webdav-history.json")).unwrap();
    for private in ["fixture-token", "fixture-secret", "Remote workstation", "private-host"] {
        assert!(!disk.contains(private));
    }
    let mut reopened = SyncRuntime::new(dir.path().into());
    reopened.restore_history_device("webdav", &file);
    let rows = reopened.visible_history();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.provider.label() == label && row.failure.is_none()));
    assert_eq!((rows[0].action, rows[0].version), (SyncHistoryAction::Download, 8));
    assert_eq!((rows[1].action, rows[1].version), (SyncHistoryAction::Upload, 1));
    assert!(rows[0].device_name.is_none());
    reopened.restore_history_device(id, &file);
    assert_eq!(reopened.visible_history()[0].device_name.as_deref(), Some("Remote workstation"));

    let key = reopened.unlock_master_key("fixture").unwrap();
    reopened.state.strategy = CloudSyncStrategy::PreferCloud;
    let mut edited = local.clone();
    edited.hosts[0].label = "local edit".into();
    let mut peer = local.clone();
    peer.hosts[0].label = "peer edit".into();
    let replacement = rt.crypto.encrypt_payload_with_password(&peer, "fixture", EncryptMeta {
        version: 8, updated_at: 1_700_000_000_001, device_id: "peer".into(),
        device_name: None, app_version: "fixture".into(), sync_schema_version: None,
    }).unwrap();
    let wire = serde_json::to_string(&replacement).unwrap();
    *stored.lock() = Some(wire.clone());
    for missing in [false, true] {
        if missing {
            reopened.remote_anchors.remove(id);
        }
        let conflict = reopened.manual_provider_with_choice(
            provider.clone(), &edited, "fixture", &key, (Some(8), &credentials), ManualChoice::Sync,
        ).await;
        assert!(matches!(conflict, Err(DomainError::SyncBlocked(_))));
        assert!(reopened.state.pending_conflict.is_some());
        assert_eq!(stored.lock().as_ref(), Some(&wire));
    }
    let reviewed = reopened.review_snapshot.clone().unwrap();
    *stored.lock() = Some(serde_json::to_string(&file).unwrap());
    let stale = reopened.manual_provider_with_choice(
        provider.clone(), &edited, "fixture", &key, (Some(8), &credentials),
        ManualChoice::Resolve(ConflictResolution::UseLocal, reviewed),
    ).await;
    assert!(matches!(stale, Err(DomainError::SyncBlocked(_))));
    assert_eq!(stored.lock().as_ref(), Some(&serde_json::to_string(&file).unwrap()));
    *stored.lock() = Some(wire.clone());

    // A global base alone cannot prove which mirror the local data came from.
    let observations = reopened.encrypted_replica_store.take();
    let unknown = reopened.manual_provider_with_choice(
        provider.clone(), &local, "fixture", &key, (Some(8), &credentials), ManualChoice::Sync,
    ).await;
    assert!(matches!(unknown, Err(DomainError::SyncBlocked(_))));
    assert_eq!(stored.lock().as_ref(), Some(&wire));
    reopened.encrypted_replica_store = observations;
    let received = reopened.manual_provider_with_choice(
        provider.clone(), &local, "fixture", &key, (Some(8), &credentials), ManualChoice::Sync,
    ).await.unwrap();
    received.apply(&mut reopened, &key, &credentials, |payload| {
        local = payload;
        Ok(())
    }).unwrap();
    assert_eq!(local.hosts[0].label, "peer edit");
    assert_eq!(stored.lock().as_ref(), Some(&wire));

    // A committed anchor still allows a local-only edit after restart.
    let mut cold = SyncRuntime::new(dir.path().into());
    let key = cold.unlock_master_key("fixture").unwrap();
    cold.state.strategy = CloudSyncStrategy::PreferCloud;
    local.hosts[0].label = "local only".into();
    let sent = cold.manual_provider_with_choice(
        provider.clone(), &local, "fixture", &key, (Some(8), &credentials), ManualChoice::Sync,
    ).await.unwrap();
    assert_eq!(sent.version, 9);
    let saved = SyncRuntime::remote_snapshot(provider.as_ref(), "fixture").await.unwrap().unwrap();
    assert_eq!(saved.hosts[0].label, "local only");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_history_tracks_real_download_not_unchanged_checks() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("webdav fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(host("remote"));
    let mut file = rt
        .crypto
        .encrypt_payload_with_password(
            &cloud,
            "webdav fixture",
            EncryptMeta {
                version: 8,
                updated_at: 1_700_000_000_000,
                device_id: "fixture-id".into(),
                device_name: Some("Remote workstation".into()),
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    let (provider, server) = read_only_webdav(&file, 2).await;
    rt.state.strategy = CloudSyncStrategy::PreferCloud;
    let start = Utc::now().timestamp_millis();
    let verified = rt
        .manual_provider(provider.clone(), &local, "webdav fixture", &key, None)
        .await
        .unwrap();
    let downloaded = verified.payload.clone().unwrap();
    assert!(rt.visible_history().is_empty());
    let mut vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
    verified
        .apply(
            &mut rt,
            &key,
            &SyncProviderCredentials::default(),
            |payload| vault.replace_payload(payload),
        )
        .unwrap();
    let first = rt.visible_history();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].action, SyncHistoryAction::Download);
    assert_eq!(first[0].version, 8);
    assert!(first[0].timestamp >= start);
    assert_eq!(first[0].device_name.as_deref(), Some("Remote workstation"));
    assert!(first[0].failure.is_none());
    rt.manual_provider(provider, &downloaded, "webdav fixture", &key, Some(8))
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(rt.visible_history().len(), 1);
    let mut reopened = SyncRuntime::new(dir.path().into());
    assert_eq!(
        reopened.visible_history()[0].timestamp,
        first[0].timestamp
    );
    assert!(reopened.visible_history()[0].device_name.is_none());
    let original = file.payload.clone();
    file.payload.push('x');
    reopened.restore_history_device("webdav", &file);
    assert!(reopened.visible_history()[0].device_name.is_none());
    file.payload = original;
    reopened.restore_history_device("webdav", &file);
    assert_eq!(
        reopened.visible_history()[0].device_name.as_deref(),
        Some("Remote workstation")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_webdav_download_and_verified_repeat_use_the_file_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("webdav fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(host("remote"));
    cloud.synced_at = 1_797_033_600_000;
    let updated_at = 1_700_000_000_000;
    let file = rt
        .crypto
        .encrypt_payload_with_password(
            &cloud,
            "webdav fixture",
            EncryptMeta {
                version: 8,
                updated_at,
                device_id: "remote".into(),
                device_name: None,
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    let (provider, server) = read_only_webdav(&file, 2).await;
    rt.state.strategy = CloudSyncStrategy::PreferCloud;
    let verified = rt
        .manual_provider(provider.clone(), &local, "webdav fixture", &key, None)
        .await
        .unwrap();
    let downloaded = verified.payload.clone().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
    verified
        .apply(
            &mut rt,
            &key,
            &SyncProviderCredentials::default(),
            |payload| vault.replace_payload(payload),
        )
        .unwrap();
    assert_eq!(downloaded.hosts[0].id, "remote");
    assert_eq!(vault.cloud_payload().unwrap().hosts[0].id, "remote");
    let check = |rt: &SyncRuntime| {
        assert_eq!((rt.state.local_version, rt.state.remote_version), (8, 8));
        assert_eq!(rt.state.local_updated_at_ms, Some(updated_at));
        assert_eq!(rt.state.remote_updated_at_ms, Some(updated_at));
    };
    check(&rt);
    drop(rt);
    let mut reopened = SyncRuntime::new(dir.path().into());
    let key = reopened.unlock_master_key("webdav fixture").unwrap();
    reopened
        .manual_provider(provider, &downloaded, "webdav fixture", &key, Some(8))
        .await
        .unwrap();
    check(&reopened);
    let anchor = reopened.remote_anchor("webdav").unwrap();
    assert_eq!(anchor.resource_id.as_deref(), Some("netcatty-vault.json"));
    assert_eq!(anchor.signature, create_synced_file_signature(Some(&file)));
    server.await.unwrap();
    reopened
        .rotate_with_remote_files(
            "webdav fixture",
            "rotated fixture",
            &[("webdav".into(), file)],
        )
        .unwrap();
    drop(reopened);
    let mut pending = SyncRuntime::new(dir.path().into());
    pending.unlock_master_key("rotated fixture").unwrap();
    assert_eq!(pending.state.local_updated_at_ms, Some(updated_at));
    assert_eq!(pending.pending_webdav_version(), Some((8, updated_at)));
    pending.state.local_updated_at_ms = None;
    pending
        .state
        .last_synced_base
        .as_mut()
        .unwrap()
        .hosts
        .clear();
    pending.restore_pending_webdav_timestamp("rotated fixture");
    assert_eq!(pending.state.local_updated_at_ms, None);
    assert_eq!(pending.pending_webdav_version(), Some((8, updated_at)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_webdav_advances_only_the_successfully_applied_resource() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("webdav fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(host("remote"));
    let fixture = |version| {
        rt.crypto
            .encrypt_payload_with_password(
                &cloud,
                "webdav fixture",
                EncryptMeta {
                    version,
                    updated_at: 1_700_000_000_000 + version as i64,
                    device_id: "remote".into(),
                    device_name: None,
                    app_version: "fixture".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap()
    };
    let first = fixture(1);
    let file = fixture(8);
    let next = fixture(9);
    let same_version = fixture(8);
    let (provider, server) = read_only_webdav(&file, 5).await;
    let creds = SyncProviderCredentials {
        webdav_path: "/netcatty-vault.json".into(),
        ..Default::default()
    };
    let resource = creds.webdav_resource_id();
    rt.state.strategy = CloudSyncStrategy::PreferCloud;
    rt.state.local_version = 1;
    rt.record_remote_anchor("webdav", Some(resource.clone()), Some(&first));
    rt.record_remote_anchor("s3", Some("other".into()), Some(&first));
    rt.persist_state().unwrap();
    let assert_original = |rt: &SyncRuntime| {
        assert_eq!(rt.state.local_version, 1);
        assert_eq!(
            rt.remote_anchor("webdav").unwrap().signature,
            create_synced_file_signature(Some(&first))
        );
        assert!(rt.state.last_synced_base.is_none());
        assert!(rt.encrypted_base.is_none());
    };
    let prepare = async |rt: &mut SyncRuntime| {
        rt.manual_provider(provider.clone(), &local, "webdav fixture", &key, Some(1))
            .await
            .unwrap()
    };
    drop(prepare(&mut rt).await);
    assert_original(&rt);
    assert!(
        rt.manual_provider(provider.clone(), &local, "wrong", &key, Some(1))
            .await
            .is_err()
    );
    assert_original(&rt);
    let failed = prepare(&mut rt).await;
    assert!(
        failed
            .apply(&mut rt, &key, &creds, |_| Err(DomainError::Storage(
                "vault write failed".into()
            )))
            .is_err()
    );
    assert_original(&rt);
    let stale = prepare(&mut rt).await;
    let peer = SyncRuntime::new(dir.path().into());
    assert!(
        stale
            .apply(&mut rt, &key, &creds, |_| peer.persist_state())
            .is_err()
    );
    assert_original(&rt);
    let mut rt = SyncRuntime::new(dir.path().into());
    assert_original(&rt);
    rt.unlock_master_key("webdav fixture").unwrap();
    let verified = prepare(&mut rt).await;
    let mut vault = VaultRuntime::open_in_dir(dir.path().join("vault"), true).unwrap();
    verified
        .apply(&mut rt, &key, &creds, |payload| {
            vault.replace_payload(payload)
        })
        .unwrap();
    server.await.unwrap();
    let restarted = SyncRuntime::new(dir.path().into());
    let anchor = restarted.remote_anchor("webdav");
    assert_eq!(restarted.state.local_version, 8);
    assert_eq!(
        restarted.remote_anchor("s3").unwrap().signature,
        create_synced_file_signature(Some(&first))
    );
    let changed = |file: &SyncedFile, path: &str| {
        decide_remote_changed(
            create_synced_file_signature(Some(file)).as_deref(),
            Some(path),
            anchor,
            true,
        )
        .remote_changed
    };
    assert!(!changed(&file, &resource));
    assert!(changed(&next, &resource));
    assert!(changed(&same_version, &resource));
    assert!(changed(&file, "another/vault.json"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_webdav_legacy_anchor_requires_both_bases_and_fresh_consent() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let password = "legacy fixture";
    let key = rt.unlock_master_key(password).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("original"));
    let mut extra = local.clone();
    extra.hosts.push(host("extra"));
    let encrypt = |payload: &SyncPayload| {
        WebCryptoCompatibleCrypto
            .encrypt_sync_payload(
                payload,
                &key,
                EncryptMeta {
                    version: 8,
                    updated_at: 123,
                    device_id: "peer".into(),
                    device_name: None,
                    app_version: "fixture".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap()
    };
    let original = encrypt(&local);
    let reencrypted = encrypt(&local);
    let changed = encrypt(&extra);
    extra.hosts[1] = host("replacement");
    let replacement = encrypt(&extra);
    let local = rt.crypto.decrypt_cloud_payload(&original, password).unwrap();
    let creds = SyncProviderCredentials::default();
    let resource = creds.webdav_resource_id();
    let (provider, server) = read_only_webdav(&reencrypted, 3).await;
    rt.state.local_version = 8;
    rt.state.strategy = CloudSyncStrategy::PreferLocal;
    rt.record_remote_anchor("webdav", Some(format!("/{resource}")), Some(&original));
    rt.record_remote_anchor("s3", Some("other".into()), Some(&changed));
    let anchors = rt.remote_anchors.clone();
    assert!(!rt.check_webdav_revision(&resource, &original, &local, &local, &key).unwrap());
    rt.state.last_synced_base = Some(local.clone());
    assert!(rt
        .manual_provider(provider.clone(), &local, password, &key, Some(8))
        .await
        .is_err());
    assert!(rt.state.pending_conflict.is_some()); // No independent provider observation.
    rt.remember_legacy_provider(provider.as_ref(), &local, &key)
        .unwrap();
    rt.state.last_synced_base = Some(extra.clone());
    assert!(rt
        .manual_provider(provider.clone(), &local, password, &key, Some(8))
        .await
        .is_err());
    rt.state.last_synced_base = Some(local.clone());
    let result = rt
        .manual_provider(provider, &local, password, &key, Some(8))
        .await
        .unwrap();
    assert!(result.payload.is_none());
    assert_eq!(rt.remote_anchors, anchors);
    assert!(rt.visible_history().is_empty());
    server.await.unwrap();

    let (provider, server) = read_only_webdav(&changed, 3).await;
    for _ in 0..2 {
        assert!(rt
            .manual_provider(provider.clone(), &local, password, &key, Some(8))
            .await
            .is_err());
        assert!(rt
            .state
            .pending_conflict
            .as_ref()
            .unwrap()
            .change_summary
            .is_some());
        rt.clear_pending_conflict();
    }
    let reviewed = rt.review_snapshot.clone().unwrap();
    let other = SyncProviderCredentials {
        webdav_path: "other.json".into(),
        ..Default::default()
    };
    assert!(rt
        .manual_provider_with_choice(
            provider,
            &local,
            password,
            &key,
            (Some(8), &other),
            ManualChoice::Resolve(ConflictResolution::UseLocal, reviewed.clone())
        )
        .await
        .is_err());
    server.await.unwrap();
    let (provider, server) = read_only_webdav(&replacement, 2).await;
    assert!(rt
        .manual_provider_with_choice(
            provider.clone(),
            &local,
            password,
            &key,
            (Some(8), &creds),
            ManualChoice::Resolve(ConflictResolution::UseLocal, reviewed)
        )
        .await
        .is_err());
    assert_eq!(rt.remote_anchors, anchors);
    assert_eq!(rt.state.last_synced_base.as_ref(), Some(&local));
    let fresh = rt.review_snapshot.clone().unwrap();
    let download = rt
        .manual_provider_with_choice(
            provider,
            &local,
            password,
            &key,
            (Some(8), &creds),
            ManualChoice::Resolve(ConflictResolution::UseRemote, fresh),
        )
        .await
        .unwrap();
    download
        .apply(&mut rt, &key, &creds, |p| {
            assert_eq!(p.hosts.len(), 2);
            assert_eq!(p.hosts[1].id, "replacement");
            Ok(())
        })
        .unwrap();
    assert_eq!(
        rt.remote_anchor("webdav").unwrap().signature,
        create_synced_file_signature(Some(&replacement))
    );
    assert_eq!(rt.remote_anchor("s3"), anchors.get("s3"));
    server.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_webdav_rejects_damaged_ciphertext_even_at_the_last_seen_version() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let dir = tempfile::tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().into());
    let key = rt.unlock_master_key("webdav fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    let mut cloud = SyncPayload::default();
    cloud.hosts = (0..30).map(|i| host(&format!("remote-{i}"))).collect();
    let mut file = rt
        .crypto
        .encrypt_payload_with_password(
            &cloud,
            "webdav fixture",
            EncryptMeta {
                version: 8,
                updated_at: 123,
                device_id: "remote".into(),
                device_name: None,
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    let mut bytes = STANDARD.decode(&file.payload).unwrap();
    bytes[0] ^= 1;
    file.payload = STANDARD.encode(bytes);
    let (provider, server) = read_only_webdav(&file, 5).await;
    rt.state.strategy = CloudSyncStrategy::PreferLocal;
    assert!(matches!(
        rt.manual_provider(provider.clone(), &local, "webdav fixture", &key, Some(8))
            .await,
        Err(DomainError::DecryptionFailed)
    ));
    let snapshot = rt.review_snapshot.clone().unwrap();
    for choice in [
        ManualChoice::Resolve(ConflictResolution::UseLocal, snapshot.clone()),
        ManualChoice::Resolve(ConflictResolution::UseRemote, snapshot.clone()),
        ManualChoice::ConfirmShrink(rt.check_push_safety(&local, Some(&cloud)), snapshot),
    ] {
        assert!(matches!(
            rt.manual_provider_with_choice(
                provider.clone(),
                &local,
                "webdav fixture",
                &key,
                (Some(8), &SyncProviderCredentials::default()),
                choice,
            )
            .await,
            Err(DomainError::DecryptionFailed)
        ));
        assert_eq!(
            rt.state.pending_conflict.as_ref().unwrap().remote_version,
            8
        );
        assert!(rt.state.last_synced_base.is_none());
        assert!(rt.state.last_blocked_finding.is_none());
    }
    assert!(matches!(
        rt.rotate_connected_keys(
            "webdav fixture",
            "replacement fixture",
            vec![provider],
            Some(&local)
        )
        .await,
        Err(RotationError::UnreadableRemote)
    ));
    assert!(rt.validate_key(&key).is_ok());
    assert!(rt.pending_key_updates.is_empty());
    server.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_review_never_applies_unreadable_data_or_reuses_a_stale_shrink() {
    let (endpoint, data) = super::super::tests::spawn_mock_gist_server().await;
    let provider = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(endpoint),
    })
    .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let mut sender = SyncRuntime::new(workspace.path().join("sender"));
    let sender_key = sender.unlock_master_key("sync fixture").unwrap();
    let mut cloud = SyncPayload::default();
    cloud.hosts = (0..30).map(|i| host(&format!("host-{i}"))).collect();
    sender
        .manual_provider(provider.clone(), &cloud, "sync fixture", &sender_key, None)
        .await
        .unwrap();
    let stored = data.lock().clone();
    let mut rt = SyncRuntime::new(workspace.path().join("receiver"));
    let key = rt.unlock_master_key("sync fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    assert!(matches!(
        rt.manual_provider(provider.clone(), &local, "other fixture", &key, None)
            .await,
        Err(DomainError::DecryptionFailed)
    ));
    let snapshot = rt.review_snapshot.clone().unwrap();
    for choice in [
        ManualChoice::Resolve(ConflictResolution::UseRemote, snapshot.clone()),
        ManualChoice::Resolve(ConflictResolution::UseLocal, snapshot),
    ] {
        assert!(matches!(
            rt.manual_provider_with_choice(
                provider.clone(),
                &local,
                "other fixture",
                &key,
                (None, &SyncProviderCredentials::default()),
                choice
            )
            .await,
            Err(DomainError::DecryptionFailed)
        ));
        let conflict = rt.state.pending_conflict.as_ref().unwrap();
        assert_eq!(conflict.remote_version, 1);
        assert!(conflict.change_summary.is_none());
        assert!(rt.state.last_blocked_finding.is_none());
        assert_eq!(*data.lock(), stored);
    }
    rt.state.strategy = CloudSyncStrategy::PreferLocal;
    assert!(rt
        .manual_provider(provider.clone(), &local, "sync fixture", &key, None)
        .await
        .is_err());
    assert!(rt.state.pending_conflict.is_none());
    let finding = rt.state.last_blocked_finding.clone().unwrap();
    assert_eq!(finding.lost, 29);
    local.hosts[0] = host("replacement");
    assert!(rt
        .manual_provider_with_choice(
            provider.clone(),
            &local,
            "sync fixture",
            &key,
            (None, &SyncProviderCredentials::default()),
            ManualChoice::ConfirmShrink(finding, rt.review_snapshot.clone().unwrap())
        )
        .await
        .is_err());
    assert_eq!(*data.lock(), stored);
    assert!(rt.state.pending_conflict.is_some());
    local.hosts.push(host("second"));
    assert!(rt
        .manual_provider(provider.clone(), &local, "sync fixture", &key, None)
        .await
        .is_err());
    let updated = rt.state.last_blocked_finding.clone().unwrap();
    assert_eq!(updated.lost, 28);
    let sent = rt
        .manual_provider_with_choice(
            provider.clone(),
            &local,
            "sync fixture",
            &key,
            (None, &SyncProviderCredentials::default()),
            ManualChoice::ConfirmShrink(updated, rt.review_snapshot.clone().unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(sent.version, 2);
    assert!(rt.state.last_blocked_finding.is_none());
    let remote = SyncRuntime::remote_snapshot(provider.as_ref(), "sync fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(remote.hosts.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn manual_sync_merges_remote_edits_and_preserves_unreadable_or_empty_vaults() {
    let (endpoint, data) = super::super::tests::spawn_mock_gist_server().await;
    let provider = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(endpoint),
    })
    .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let mut first = SyncRuntime::new(workspace.path().join("first"));
    let key = first.unlock_master_key("sync fixture").unwrap();
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(host("cloud-host"));
    let pushed = first
        .manual_provider(provider.clone(), &cloud, "sync fixture", &key, None)
        .await
        .unwrap();
    assert_eq!(pushed.version, 1);
    let mut second = SyncRuntime::new(workspace.path().join("second"));
    let second_key = second.unlock_master_key("sync fixture").unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local-host"));
    let merged = second
        .manual_provider(provider.clone(), &local, "sync fixture", &second_key, None)
        .await
        .unwrap();
    assert_eq!(merged.version, 2);
    let combined = merged.payload.unwrap();
    let labels = |p: &SyncPayload| {
        p.hosts
            .iter()
            .map(|h| h.id.clone())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        labels(&combined),
        ["local-host".into(), "cloud-host".into()]
            .into_iter()
            .collect()
    );
    let downloaded = SyncRuntime::remote_snapshot(provider.as_ref(), "sync fixture")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(labels(&downloaded), labels(&combined));
    let stored = data.lock().clone();
    let repeated = second
        .manual_provider(
            provider.clone(),
            &combined,
            "sync fixture",
            &second_key,
            Some(2),
        )
        .await
        .unwrap();
    assert_eq!(repeated.version, 2);
    assert_eq!(*data.lock(), stored);
    assert!(
        first
            .manual_provider(
                provider.clone(),
                &SyncPayload::default(),
                "sync fixture",
                &key,
                Some(1)
            )
            .await
            .is_err()
    );
    assert!(
        first
            .manual_provider(provider.clone(), &cloud, "wrong fixture", &key, Some(1))
            .await
            .is_err()
    );
    assert_eq!(*data.lock(), stored);
    first.state.strategy = CloudSyncStrategy::PreferCloud;
    let received = first
        .manual_provider(provider.clone(), &cloud, "sync fixture", &key, Some(1))
        .await
        .unwrap();
    assert_eq!(labels(&received.payload.unwrap()), labels(&combined));
    assert_eq!(*data.lock(), stored);
    *data.lock() = Some("{malformed".into());
    assert!(
        first
            .manual_provider(provider, &cloud, "sync fixture", &key, Some(2))
            .await
            .is_err()
    );
    assert_eq!(data.lock().as_deref(), Some("{malformed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn webdav_cas_two_profiles_counterexamples_and_positive_control() {
    use crate::runtime::{cloud_connections, settings_runtime::SettingsRuntime};
    use netcatty_sync_core::Tick;
    use sha2::{Digest, Sha256};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ServerMode {
        StrictCas,
        IgnorePreconditions,
        Probe503,
        CommitThen503,
        Conflict409,
    }

    #[derive(Clone, Debug)]
    struct RecordedReq {
        method: String,
        path: String,
        if_match: Option<String>,
        if_none_match: Option<String>,
        status: u16,
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let stored: Arc<parking_lot::Mutex<Option<Vec<u8>>>> = Arc::new(parking_lot::Mutex::new(None));
    let probes = Arc::new(parking_lot::Mutex::new(std::collections::HashMap::<String, Vec<u8>>::new()));
    let mode: Arc<parking_lot::Mutex<ServerMode>> =
        Arc::new(parking_lot::Mutex::new(ServerMode::StrictCas));
    let log: Arc<parking_lot::Mutex<Vec<RecordedReq>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));

    let s_stored = stored.clone();
    let s_probes = probes.clone();
    let s_mode = mode.clone();
    let s_log = log.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let stored = s_stored.clone();
            let probes = s_probes.clone();
            let mode = s_mode.clone();
            let log = s_log.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 { break; }
                    buf.extend_from_slice(&chunk[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            for line in String::from_utf8_lossy(&buf[..pos]).lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + content_len { break; }
                    }
                }
                let Some(end) = header_end else { return };
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let body = buf[end..end + content_len].to_vec();
                let mut lines = head.lines();
                let req_line = lines.next().unwrap_or("");
                let mut parts = req_line.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let mut if_match = None;
                let mut if_none_match = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("if-match") {
                            if_match = Some(v.trim().to_string());
                        } else if k.trim().eq_ignore_ascii_case("if-none-match") {
                            if_none_match = Some(v.trim().to_string());
                        }
                    }
                }
                let cur_mode = *mode.lock();
                let (status_code, status_text, etag, resp_body) = if path.starts_with("/dav/netcatty-") {
                    match method.as_str() {
                        "GET" => match probes.lock().get(&path) {
                            Some(bytes) => (200, "OK", None, bytes.clone()),
                            None => (404, "Not Found", None, Vec::new()),
                        },
                        "DELETE" => {
                            probes.lock().remove(&path);
                            (204, "No Content", None, Vec::new())
                        }
                        "PUT" => {
                            if cur_mode == ServerMode::Probe503 {
                                (503, "Service Unavailable", None, Vec::new())
                            } else if probes.lock().insert(path.clone(), body).is_none() {
                                (200, "OK", None, Vec::new())
                            } else if cur_mode == ServerMode::IgnorePreconditions {
                                (204, "No Content", None, Vec::new())
                            } else {
                                (412, "Precondition Failed", None, Vec::new())
                            }
                        }
                        _ => (405, "Method Not Allowed", None, Vec::new()),
                    }
                } else if path == "/dav/vault.json" {
                    match method.as_str() {
                        "GET" => match stored.lock().clone() {
                            Some(data) => {
                                let tag = format!("\"{:x}\"", Sha256::digest(&data));
                                (200, "OK", Some(tag), data)
                            }
                            None => (404, "Not Found", None, Vec::new()),
                        },
                        "PUT" => {
                            if cur_mode == ServerMode::Conflict409 {
                                (409, "Conflict", None, Vec::new())
                            } else {
                                let mut cur = stored.lock();
                                let current_etag = cur.as_ref().map(|d| format!("\"{:x}\"", Sha256::digest(d)));
                                let ok = cur_mode == ServerMode::IgnorePreconditions
                                    || match &current_etag {
                                        Some(tag) => if_match.as_deref() == Some(tag.as_str()),
                                        None => if_none_match.as_deref() == Some("*"),
                                    };
                                if ok {
                                    let created = cur.is_none();
                                    *cur = Some(body);
                                    if cur_mode == ServerMode::CommitThen503 {
                                        (503, "Service Unavailable", None, Vec::new())
                                    } else if created {
                                        (201, "Created", None, Vec::new())
                                    } else {
                                        (204, "No Content", None, Vec::new())
                                    }
                                } else {
                                    (412, "Precondition Failed", None, Vec::new())
                                }
                            }
                        }
                        _ => (405, "Method Not Allowed", None, Vec::new()),
                    }
                } else {
                    (404, "Not Found", None, Vec::new())
                };
                log.lock().push(RecordedReq {
                    method,
                    path,
                    if_match,
                    if_none_match,
                    status: status_code,
                });
                let etag_hdr = etag.map(|t| format!("ETag: {t}\r\n")).unwrap_or_default();
                let header = format!(
                    "HTTP/1.1 {status_code} {status_text}\r\n{etag_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(&resp_body).await;
            });
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let password = "cas-counterexample-fixture";
    let creds = SyncProviderCredentials {
        webdav_url: base.clone(),
        webdav_path: "dav/vault.json".into(),
        webdav_username: "user-a".into(),
        webdav_password: "secret".into(),
        ..Default::default()
    };
    let target_puts = || {
        log.lock()
            .iter()
            .filter(|r| r.method == "PUT" && r.path == "/dav/vault.json")
            .count()
    };
    let remote_digest = || {
        stored
            .lock()
            .as_ref()
            .map(|b| format!("{:x}", Sha256::digest(b)))
    };
    let decrypt_remote = || -> (u64, Vec<String>) {
        let raw = stored.lock().clone().expect("remote object present");
        let file: SyncedFile = serde_json::from_slice(&raw).unwrap();
        let payload = WebCryptoCompatibleCrypto
            .decrypt_cloud_payload(&file, password)
            .unwrap();
        let labels = payload.hosts.iter().map(|h| h.label.clone()).collect();
        (file.meta.version, labels)
    };
    let open_profile = |name: &str, init_creds: bool| {
        let root = dir.path().join(name);
        let mut rt = SyncRuntime::new(root.join("sync"));
        let key = rt.unlock_master_key(password).unwrap();
        let vault = VaultRuntime::open_in_dir(root.join("vault"), true).unwrap();
        let mut settings = SettingsRuntime::open_in_dir(root.join("settings")).unwrap();
        if init_creds {
            cloud_connections::remember(&mut settings, &vault, "webdav", &creds, Default::default())
                .unwrap();
        } else {
            let slot = cloud_connections::list(&settings)["webdav"].credential_slot.clone();
            vault.store_cloud_credentials(&slot, &creds).unwrap();
        }
        (rt, key, vault, settings)
    };

    // 1. Positive control: Profile A creates v1 (1 host), Profile B restores via empty-vault
    //    restore_preview, cold-restarts without false conflict, then explicitly writes v2 (2 hosts).
    let (mut rt_a, key_a, mut vault_a, mut settings_a) = open_profile("profile_a", true);
    let mut init_payload = SyncPayload::default();
    init_payload.hosts.push(host("alpha"));
    vault_a.replace_payload(init_payload).unwrap();
    // An unsupported sibling probe never sent the create. Manual retries must
    // probe again, but neither a background tick nor a new peer file is consent.
    let provider_a = SyncRuntime::build_provider(
        &cloud_connections::build_sync_provider_config("webdav", &creds).unwrap(),
    )
    .unwrap();
    let local = vault_a.cloud_payload().unwrap();
    for (failure, reason) in [
        (ServerMode::IgnorePreconditions, "conditional PUT"),
        (ServerMode::Probe503, "503"),
    ] {
        *mode.lock() = failure;
        let (_, remote, condition) = rt_a
            .pull_for_review(provider_a.as_ref(), &creds, &local, password)
            .await.unwrap();
        let error = rt_a
            .push_payload(provider_a.clone(), &local, &key_a, remote.as_ref(), condition.as_ref(), false)
            .await.unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
        assert_eq!(target_puts(), 0);
    }
    *mode.lock() = ServerMode::StrictCas;
    // Drop the in-memory pause so the background check must use durable state.
    rt_a.schedule.manual_success(std::time::Instant::now());
    assert_eq!(rt_a.inspect_profile(&vault_a, &settings_a).await.unwrap(), CloudInspection::Paused);
    assert!(rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), Some(Tick::Edits))
        .await.is_err());
    let mut peer = local.clone();
    peer.hosts[0] = host("peer");
    let file = rt_a.crypto.encrypt_payload_with_password(&peer, password, EncryptMeta {
        version: 7, updated_at: 1_700_000_000_000, device_id: "peer".into(),
        device_name: None, app_version: "fixture".into(), sync_schema_version: None,
    }).unwrap();
    *stored.lock() = Some(serde_json::to_vec(&file).unwrap());
    let (_, remote, condition) = rt_a.pull_for_review(provider_a.as_ref(), &creds, &local, password).await.unwrap();
    let error = rt_a.push_payload(provider_a.clone(), &local, &key_a, remote.as_ref(), condition.as_ref(), false)
        .await.unwrap_err();
    assert!(matches!(error, DomainError::SyncBlocked(reason) if reason == SyncRuntime::WEBDAV_TARGET_APPEARED));
    assert_eq!(decrypt_remote(), (7, vec!["peer".into()]));
    assert_eq!(target_puts(), 0);
    *stored.lock() = None;
    rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), None)
        .await
        .unwrap();
    assert!(!rt_a.schedule.webdav_review_required);
    assert_eq!(target_puts(), 1);
    assert_eq!(decrypt_remote(), (1, vec!["alpha".into()]));

    // Capture Profile A's real v1 WebDavCondition before Profile B writes v2.
    let (_, stale_v1_cond) = provider_a.pull_for_write().await.unwrap();
    assert!(stale_v1_cond.is_some());

    let (mut rt_b, _key_b, mut vault_b, mut settings_b) = open_profile("profile_b", true);
    vault_b.replace_payload(SyncPayload::default()).unwrap();
    let preview = match rt_b.inspect_profile(&vault_b, &settings_b).await.unwrap() {
        CloudInspection::Recovery(preview) => preview,
        other => panic!("expected Recovery preview for empty profile B, got {other:?}"),
    };
    assert_eq!(preview.hosts, 1);
    rt_b.restore_preview(&preview, &mut vault_b, &mut settings_b)
        .await
        .unwrap();
    assert_eq!(target_puts(), 1);
    assert_eq!(vault_b.cloud_payload().unwrap().hosts.len(), 1);

    // Cold restart Profile B: restore_preview must have committed the WebDAV anchor so
    // inspect_profile returns Unchanged (not a false conflict).
    drop((rt_b, vault_b, settings_b));
    let (mut rt_b, _key_b, mut vault_b, mut settings_b) = open_profile("profile_b", false);
    assert_eq!(
        rt_b.inspect_profile(&vault_b, &settings_b).await.unwrap(),
        CloudInspection::Unchanged,
        "restore_preview must commit WebDAV remote anchor so cold restart stays Unchanged"
    );
    assert_eq!(target_puts(), 1);

    // Profile B explicitly adds `beta` and syncs v2.
    let mut p_b = vault_b.cloud_payload().unwrap();
    p_b.hosts.push(host("beta"));
    vault_b.replace_payload(p_b).unwrap();
    rt_b.sync_profile(&mut vault_b, &mut settings_b, &mut ProfileProgress::default(), None)
        .await
        .unwrap();
    assert_eq!(target_puts(), 2);
    assert_eq!(decrypt_remote(), (2, vec!["alpha".into(), "beta".into()]));
    let v2_digest = remote_digest().unwrap();

    // 2. Stale baseline + 412 handling + durable pause across restart.
    let mut edited_a = vault_a.cloud_payload().unwrap();
    edited_a.hosts[0].label = "alpha-stale".into();
    let err_412 = rt_a
        .push_payload(
            provider_a.clone(),
            &edited_a,
            &key_a,
            None,
            stale_v1_cond.as_ref(),
            false,
        )
        .await
        .unwrap_err();
    assert!(err_412.to_string().contains("HTTP 412"));
    assert_eq!(target_puts(), 3);
    assert_eq!(remote_digest().unwrap(), v2_digest);
    assert_eq!(decrypt_remote(), (2, vec!["alpha".into(), "beta".into()]));

    // Restart Profile A -> paused for inspect & auto-sync, 0 additional PUTs.
    drop((rt_a, vault_a, settings_a));
    let (mut rt_a, key_a, mut vault_a, mut settings_a) = open_profile("profile_a", false);
    assert_eq!(
        rt_a.inspect_profile(&vault_a, &settings_a).await.unwrap(),
        CloudInspection::Paused
    );
    for tick in [Tick::Inspect, Tick::Edits] {
        assert!(
            rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), Some(tick))
                .await
                .is_err()
        );
    }
    assert_eq!(target_puts(), 3);

    // Profile A resolves 412 with UseRemote -> downloads v2 (2 hosts), clears 412 pause.
    let local_a = vault_a.cloud_payload().unwrap();
    let last_v = cloud_connections::list(&settings_a)["webdav"].last_version;
    assert!(
        rt_a.manual_provider_with_choice(
            provider_a.clone(),
            &local_a,
            password,
            &key_a,
            (last_v, &creds),
            ManualChoice::Sync,
        )
        .await
        .is_err()
    );
    let snap_v2 = rt_a.review_snapshot.clone().unwrap();
    let dl_v2 = rt_a
        .manual_provider_with_choice(
            provider_a.clone(),
            &local_a,
            password,
            &key_a,
            (last_v, &creds),
            ManualChoice::Resolve(ConflictResolution::UseRemote, snap_v2),
        )
        .await
        .unwrap();
    dl_v2
        .apply(&mut rt_a, &key_a, &creds, |p| vault_a.replace_payload(p))
        .unwrap();
    let conn_a = cloud_connections::list(&settings_a)["webdav"].clone();
    cloud_connections::save_connection(
        &mut settings_a,
        &vault_a,
        "webdav",
        &creds,
        cloud_connections::Connection {
            last_version: Some(2),
            ..conn_a.clone()
        },
        Some(&conn_a.credential_slot),
    )
    .unwrap();
    assert_eq!(vault_a.cloud_payload().unwrap().hosts.len(), 2);
    assert_eq!(target_puts(), 3);

    // 3. Same revision / different content + Use Cloud snapshot re-check + Remote changed after confirm.
    let mut same_ver_diff = vault_b.cloud_payload().unwrap();
    same_ver_diff.hosts.push(host("gamma"));
    let v2_replaced = WebCryptoCompatibleCrypto
        .encrypt_payload_with_password(
            &same_ver_diff,
            password,
            EncryptMeta {
                version: 2,
                updated_at: 1_700_000_002_000,
                device_id: "peer-b".into(),
                device_name: None,
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    *stored.lock() = Some(serde_json::to_vec(&v2_replaced).unwrap());
    let v2_replaced_digest = remote_digest().unwrap();
    assert!(rt_a.inspect_profile(&vault_a, &settings_a).await.is_err());
    let local_a = vault_a.cloud_payload().unwrap();
    assert!(
        rt_a.manual_provider_with_choice(
            provider_a.clone(),
            &local_a,
            password,
            &key_a,
            (Some(2), &creds),
            ManualChoice::Sync,
        )
        .await
        .is_err()
    );
    assert!(rt_a.state.pending_conflict.is_some());
    assert_eq!(target_puts(), 3);
    assert_eq!(remote_digest().unwrap(), v2_replaced_digest);
    let stale_review = rt_a.review_snapshot.clone().unwrap();

    // Remote changes AGAIN after user reviewed (v3 with 4 hosts).
    let mut v3_payload = same_ver_diff.clone();
    v3_payload.hosts.push(host("delta"));
    let v3_file = WebCryptoCompatibleCrypto
        .encrypt_payload_with_password(
            &v3_payload,
            password,
            EncryptMeta {
                version: 3,
                updated_at: 1_700_000_003_000,
                device_id: "peer-b".into(),
                device_name: None,
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    *stored.lock() = Some(serde_json::to_vec(&v3_file).unwrap());
    let v3_digest = remote_digest().unwrap();

    // Both Use Cloud (UseRemote) and Use Local (UseLocal) with stale snapshot MUST fail with 0 PUTs.
    for resolution in [ConflictResolution::UseRemote, ConflictResolution::UseLocal] {
        let err = rt_a
            .manual_provider_with_choice(
                provider_a.clone(),
                &local_a,
                password,
                &key_a,
                (Some(2), &creds),
                ManualChoice::Resolve(resolution, stale_review.clone()),
            )
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Snapshot changed"));
    }
    assert_eq!(target_puts(), 3);
    assert_eq!(remote_digest().unwrap(), v3_digest);
    assert_eq!(vault_a.cloud_payload().unwrap().hosts.len(), 2);
    assert_eq!(
        decrypt_remote(),
        (3, vec!["alpha".into(), "beta".into(), "gamma".into(), "delta".into()])
    );

    // Fresh snapshot UseRemote succeeds and downloads v3 (4 hosts) with 0 PUTs.
    let fresh_review = rt_a.review_snapshot.clone().unwrap();
    let dl_v3 = rt_a
        .manual_provider_with_choice(
            provider_a.clone(),
            &local_a,
            password,
            &key_a,
            (Some(2), &creds),
            ManualChoice::Resolve(ConflictResolution::UseRemote, fresh_review),
        )
        .await
        .unwrap();
    dl_v3
        .apply(&mut rt_a, &key_a, &creds, |p| vault_a.replace_payload(p))
        .unwrap();
    let conn_a = cloud_connections::list(&settings_a)["webdav"].clone();
    cloud_connections::save_connection(
        &mut settings_a,
        &vault_a,
        "webdav",
        &creds,
        cloud_connections::Connection {
            last_version: Some(3),
            ..conn_a.clone()
        },
        Some(&conn_a.credential_slot),
    )
    .unwrap();
    assert_eq!(vault_a.cloud_payload().unwrap().hosts.len(), 4);
    assert_eq!(target_puts(), 3);

    // 4. Server ignoring conditional PUT (If-Match / If-None-Match):
    //    0 PUTs to production path, remote untouched, durable pause survives cold restart,
    //    and switching account/target is isolated from the paused target.
    *mode.lock() = ServerMode::IgnorePreconditions;
    let mut edited_5 = vault_a.cloud_payload().unwrap();
    edited_5.hosts.push(host("epsilon"));
    vault_a.replace_payload(edited_5).unwrap();
    let err_unsup = rt_a
        .sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), None)
        .await
        .unwrap_err();
    assert!(err_unsup.to_string().contains("conditional PUT"));
    assert_eq!(target_puts(), 3, "server ignoring preconditions must receive 0 PUTs on production path");
    assert_eq!(remote_digest().unwrap(), v3_digest);
    assert_eq!(
        decrypt_remote(),
        (3, vec!["alpha".into(), "beta".into(), "gamma".into(), "delta".into()])
    );

    // Restart Profile A: pause MUST survive restart!
    drop((rt_a, vault_a, settings_a));
    let (mut rt_a, _key_a, mut vault_a, mut settings_a) = open_profile("profile_a", false);
    assert_eq!(
        rt_a.inspect_profile(&vault_a, &settings_a).await.unwrap(),
        CloudInspection::Paused,
        "Unsupported conditional PUT pause must persist across restarts"
    );
    assert!(
        rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), Some(Tick::Edits))
            .await
            .is_err()
    );
    assert_eq!(target_puts(), 3);

    // Account / target switch isolation: different target or account is not paused; original remains paused.
    let other_target = WebDavSyncProvider::new(
        base.clone(),
        "dav/other.json".into(),
        Some("user-a".into()),
        Some("secret".into()),
    )
    .unwrap();
    let other_account = WebDavSyncProvider::new(
        base.clone(),
        "dav/vault.json".into(),
        Some("user-b".into()),
        Some("secret".into()),
    )
    .unwrap();
    assert!(rt_a.webdav_review(&other_target).unwrap().is_none());
    assert!(rt_a.webdav_review(&other_account).unwrap().is_none());
    assert!(rt_a.webdav_review(provider_a.as_ref()).unwrap().is_some());

    // The manual retry must re-probe the same revision, not report a conflict.
    let error = rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), None)
        .await.unwrap_err();
    assert!(error.to_string().contains("conditional PUT"), "{error}");
    assert!(rt_a.state.pending_conflict.is_none());
    assert_eq!(target_puts(), 3);
    *mode.lock() = ServerMode::StrictCas;
    *stored.lock() = Some(serde_json::to_vec(&v2_replaced).unwrap());
    assert!(rt_a.sync_profile(&mut vault_a, &mut settings_a, &mut ProfileProgress::default(), None)
        .await.is_err());
    assert!(rt_a.state.pending_conflict.is_some());
    assert_eq!(target_puts(), 3);
    assert_eq!(remote_digest().unwrap(), v2_replaced_digest);
    *stored.lock() = Some(serde_json::to_vec(&v3_file).unwrap());

    // 5. 409 Conflict on production path: remote untouched and durable pause survives restart.
    *mode.lock() = ServerMode::Conflict409;
    let (mut rt_c, _key_c, mut vault_c, mut settings_c) = open_profile("profile_c", true);
    let mut p_c = vault_b.cloud_payload().unwrap();
    p_c.hosts.push(host("zeta"));
    vault_c.replace_payload(p_c).unwrap();
    let err_409 = rt_c
        .sync_profile(&mut vault_c, &mut settings_c, &mut ProfileProgress::default(), None)
        .await
        .unwrap_err();
    assert!(err_409.to_string().contains("409"));
    assert_eq!(remote_digest().unwrap(), v3_digest);
    drop((rt_c, vault_c, settings_c));
    let (mut rt_c, _key_c, vault_c, settings_c) = open_profile("profile_c", false);
    assert_eq!(
        rt_c.inspect_profile(&vault_c, &settings_c).await.unwrap(),
        CloudInspection::Paused,
        "409 Conflict / Protocol upload failure pause must persist across restarts"
    );

    // A 503 after storing the target is not a failed probe. Even another 404
    // must not authorize a second create after restarting.
    *stored.lock() = None;
    let (mut rt, _, mut vault, mut settings) = open_profile("uncertain", true);
    vault.replace_payload(local).unwrap();
    *mode.lock() = ServerMode::CommitThen503;
    let before = target_puts();
    let err = rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.unwrap_err();
    assert!(err.to_string().contains("503"));
    assert!(stored.lock().take().is_some());
    drop((rt, vault, settings));
    *mode.lock() = ServerMode::StrictCas;
    let (mut rt, _, mut vault, mut settings) = open_profile("uncertain", false);
    assert_eq!(rt.inspect_profile(&vault, &settings).await.unwrap(), CloudInspection::Paused);
    assert!(rt.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.is_err());
    assert_eq!(target_puts(), before + 1);

    server.abort();
}

#[tokio::test]
async fn local_reset_restarts_at_zero_and_downloads_even_when_prefer_local() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let checkpoints = dir.path().join("checkpoints");
    let mut rt = SyncRuntime::new(checkpoints.clone());
    let pass = "reset fixture";
    rt.unlock_master_key(pass).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("local"));
    local.custom_groups.push("prior".into());
    local.browser_bookmarks = Some(
        serde_json::from_value(serde_json::json!([{
            "id":"bookmark", "title":"fixture", "url":"https://fixture.invalid/", "scope":"host",
            "hostId":"local", "icon":"A", "color":"#247969", "order":0, "createdAt":1, "updatedAt":1
        }]))
        .unwrap(),
    );
    let bookmarks = local.browser_bookmarks.clone();
    local
        .extras
        .insert("managedSources".into(), serde_json::json!([{"id":"old"}]));
    local
        .extras
        .insert("futureField".into(), serde_json::json!(42));
    vault.replace_payload(local.clone()).unwrap();
    rt.state.local_version = 11;
    rt.state.last_synced_base = Some(local);
    rt.state.strategy = CloudSyncStrategy::PreferLocal;
    rt.persist_state().unwrap();
    rt.record_history("s3", SyncHistoryAction::Download, 11, None, None);
    assert!(!rt.visible_history().is_empty());
    let device = rt.state.device_id.clone();
    rt.clear_local_vault(&mut vault).unwrap();
    let mut vault = vault.reopen().unwrap();
    assert!(vault.payload().hosts.is_empty() && vault.payload().custom_groups.is_empty());
    assert_eq!(
        vault.payload().extras["managedSources"],
        serde_json::json!([])
    );
    assert_eq!(vault.payload().extras["futureField"], 42);
    assert_eq!(vault.payload().browser_bookmarks, bookmarks);
    let mut rt = SyncRuntime::new(checkpoints.clone());
    let key = rt.unlock_master_key(pass).unwrap();
    assert_eq!(rt.state.device_id, device);
    assert_eq!(rt.state.local_version, 0);
    assert!(rt.state.last_synced_base.is_none());
    assert!(rt.visible_history().is_empty());
    let mut cloud = SyncPayload::default();
    cloud.hosts.push(host("remote"));
    let file = rt
        .crypto
        .encrypt_payload_with_password(
            &cloud,
            pass,
            EncryptMeta {
                version: 8,
                updated_at: 1_700_000_000_000,
                device_id: "remote".into(),
                device_name: None,
                app_version: "fixture".into(),
                sync_schema_version: None,
            },
        )
        .unwrap();
    let (provider, server) = read_only_webdav(&file, 1).await;
    let creds = SyncProviderCredentials::default();
    vault
        .replace_payload(SyncPayload {
            note_groups: vec!["new".into()],
            ..Default::default()
        })
        .unwrap();
    let synced = rt
        .manual_provider(
            provider,
            &vault.cloud_payload().unwrap(),
            pass,
            &key,
            Some(8),
        )
        .await
        .unwrap();
    synced
        .apply(&mut rt, &key, &creds, |payload| {
            vault.replace_payload(payload)
        })
        .unwrap();
    server.await.unwrap();
    assert_eq!(vault.reopen().unwrap().payload().hosts[0].id, "remote");
    assert_eq!(vault.reopen().unwrap().payload().note_groups, ["new"]);
    let reopened = SyncRuntime::new(checkpoints);
    assert_eq!(reopened.state.local_version, 8);
    assert!(reopened.awaiting_download.is_none());
}

#[test]
fn local_reset_rolls_back_when_remembered_password_cannot_be_removed() {
    use netcatty_domain::storage::SecretStore;
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let checkpoints = dir.path().join("checkpoints");
    let mut rt = SyncRuntime::new(checkpoints.clone());
    let key = rt.unlock_master_key("fixture").unwrap();
    rt.state.local_version = 19;
    let payload = vault.cloud_payload().unwrap();
    rt.encrypted_base = Some(SyncRuntime::encrypt_base(&payload, &key).unwrap());
    rt.state.last_synced_base = Some(payload);
    rt.persist_state().unwrap();
    let base = rt.encrypted_base.clone();
    struct Denied;
    impl SecretStore for Denied {
        fn set_secret(&self, _: &str, _: &str) -> Result<(), DomainError> { unreachable!() }
        fn get_secret(&self, _: &str) -> Result<Option<String>, DomainError> { unreachable!() }
        fn delete_secret(&self, _: &str) -> Result<(), DomainError> {
            Err(DomainError::SecretStore("fixture denied".into()))
        }
    }
    rt.remembered = Some(std::sync::Arc::new(Denied));

    assert!(rt.clear_local_vault(&mut vault).is_err());
    for copy in [&rt, &SyncRuntime::new(checkpoints)] {
        assert_eq!(copy.state.local_version, 19);
        assert_eq!(copy.encrypted_base, base);
        assert!(copy.awaiting_download.is_none());
    }
}

#[test]
fn local_reset_rejects_a_changed_vault_and_preserves_the_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    assert!(rt.clear_local_vault(&mut vault).is_err());
    rt.unlock_master_key("fixture").unwrap();
    rt.state.local_version = 19;
    rt.persist_state().unwrap();
    let mut newer = vault.reopen().unwrap();
    newer
        .replace_payload(SyncPayload {
            hosts: vec![host("new")],
            ..Default::default()
        })
        .unwrap();
    assert!(rt.clear_local_vault(&mut vault).is_err());
    assert_eq!(vault.reopen().unwrap().payload().hosts[0].id, "new");
    assert_eq!(rt.state.local_version, 19);
    let disk = SyncRuntime::new(dir.path().join("checkpoints"));
    assert_eq!(disk.state.local_version, 19);
    assert!(disk.awaiting_download.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_reset_never_seeds_an_empty_or_previously_seen_destination() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let pass = "local fixture only";
    let key = rt.unlock_master_key(pass).unwrap();
    let (endpoint, data) = super::super::tests::spawn_mock_gist_server().await;
    let provider = SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url: endpoint,
        remote_path: "dav/vault".into(),
        username: None,
        password: None,
        token: Some("fixture".into()),
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap();
    rt.clear_local_vault(&mut vault).unwrap();
    let empty = vault.cloud_payload().unwrap();
    assert!(
        rt.manual_provider(provider.clone(), &empty, pass, &key, None)
            .await
            .is_err()
    );
    vault
        .replace_payload(SyncPayload {
            hosts: vec![host("after")],
            ..Default::default()
        })
        .unwrap();
    let local = vault.cloud_payload().unwrap();
    assert!(
        rt.manual_provider(provider.clone(), &local, pass, &key, Some(5))
            .await
            .is_err()
    );
    assert!(
        rt.push_payload(provider.clone(), &local, &key, None, None, true)
            .await
            .is_err()
    );
    assert!(data.lock().is_none());
    assert!(rt.recovering_vault());
    rt.manual_provider(provider, &local, pass, &key, None)
        .await
        .unwrap();
    assert!(data.lock().is_some());
    assert!(!rt.recovering_vault());
}

#[test]
fn local_reset_never_adopts_remote_managed_sources() {
    let mut a = SyncPayload::default();
    let mut b = SyncPayload::default();
    a.extras.insert(
        "managedSources".into(),
        serde_json::json!([{"id":"a"},{"id":"shared"}]),
    );
    b.extras.insert(
        "managedSources".into(),
        serde_json::json!([{"id":"b"},{"id":"shared"}]),
    );
    let merged = reset::restore_collections(&a, &b);
    assert_eq!(
        merged.extras["managedSources"],
        serde_json::json!([{"id":"a"},{"id":"shared"}])
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_reset_profile_stops_before_a_second_mirror_even_under_prefer_local() {
    use crate::runtime::cloud_connections::{self, Connection};
    use crate::runtime::settings_runtime::SettingsRuntime;

    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut settings = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    rt.unlock_master_key("fixture").unwrap();
    rt.state.strategy = CloudSyncStrategy::PreferLocal;
    let (github_api_base, first) = super::super::tests::spawn_mock_gist_server().await;
    let (webdav_url, second) = super::super::tests::spawn_mock_gist_server().await;
    let github = SyncProviderCredentials {
        github_api_base,
        github_gist_id: "gist-mock-1".into(),
        github_token: "fixture".into(),
        ..Default::default()
    };
    let dav = SyncProviderCredentials {
        webdav_url,
        webdav_path: "dav/vault".into(),
        webdav_auth: netcatty_domain::models::WebDavAuthType::Token,
        webdav_token: "fixture".into(),
        ..Default::default()
    };
    for (name, credentials, body) in [("github", github, &first), ("webdav", dav, &second)] {
        cloud_connections::remember(
            &mut settings,
            &vault,
            name,
            &credentials,
            Connection {
                name: name.into(),
                last_version: Some(3),
                ..Default::default()
            },
        )
        .unwrap();
        let remote = SyncPayload {
            hosts: vec![host(name)],
            ..Default::default()
        };
        let file = WebCryptoCompatibleCrypto
            .encrypt_payload_with_password(
                &remote,
                "fixture",
                EncryptMeta {
                    version: 3,
                    updated_at: 1_700_000_000_000,
                    device_id: "peer".into(),
                    device_name: None,
                    app_version: "fixture".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap();
        *body.lock() = Some(serde_json::to_string(&file).unwrap());
    }
    let original = (first.lock().clone(), second.lock().clone());
    rt.clear_local_vault(&mut vault).unwrap();
    let mut progress = ProfileProgress::default();
    rt.sync_profile(&mut vault, &mut settings, &mut progress, None)
        .await
        .unwrap();
    assert_eq!(vault.cloud_payload().unwrap().hosts[0].id, "github");
    assert!(progress.applied && progress.checked.contains_key("github"));
    assert!(!progress.checked.contains_key("webdav"));
    assert_eq!(original, (first.lock().clone(), second.lock().clone()));
}

#[tokio::test]
#[ignore = "Requires local Apache WebDAV Digest fixture on NETCATTY_TEST_DIGEST_PORT"]
async fn webdav_digest_encrypted_two_profiles() {
    use crate::runtime::cloud_connections::build_sync_provider_config;
    let port: u16 = std::env::var("NETCATTY_TEST_DIGEST_PORT").unwrap().parse().unwrap();
    let name = format!("vault-{}.json", uuid::Uuid::new_v4());
    let creds = SyncProviderCredentials {
        webdav_url: format!("http://127.0.0.1:{port}"),
        webdav_path: name.clone(),
        webdav_auth: netcatty_domain::models::WebDavAuthType::Digest,
        webdav_username: "fixture".into(),
        webdav_password: " fixture-password ".into(),
        ..Default::default()
    };
    let config = build_sync_provider_config("webdav", &creds).unwrap();
    let root = tempfile::tempdir().unwrap();
    let password = "isolated cloud fixture";
    let mut first = SyncRuntime::new(root.path().join("first"));
    let key = first.unlock_master_key(password).unwrap();
    let mut local = SyncPayload::default();
    local.hosts.push(host("private-host-marker"));
    let provider = SyncRuntime::build_provider(&config).unwrap();
    provider.test_connection().await.unwrap();
    let (previous, create) = provider.pull_for_write().await.unwrap();
    assert!(previous.is_none());
    let uploaded = first.push_payload(provider.clone(), &local, &key, None, create.as_ref(), false).await.unwrap();
    assert!(uploaded.pushed);
    let wire = provider.pull_verified().await.unwrap().unwrap();
    assert!(!serde_json::to_string(&wire).unwrap().contains("private-host-marker"));
    drop(provider);
    let mut second = SyncRuntime::new(root.path().join("second"));
    let other_key = second.unlock_master_key(password).unwrap();
    let peer = SyncRuntime::build_provider(&config).unwrap();
    let restored = second.pull_and_merge(peer.clone(), &SyncPayload::default(), password, &other_key)
        .await.unwrap().unwrap();
    assert_eq!(restored.remote_version, uploaded.version);
    assert_eq!(restored.merged_payload.hosts[0].id, "private-host-marker");
    peer.delete(&name).await.unwrap();
}
