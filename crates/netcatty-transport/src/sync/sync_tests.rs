use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s3_nested_backup_path_and_session_signature_match_the_reference_sdk() {
        let bucket = |endpoint: &str, name: &str, path_style| {
            S3SyncProvider::new(endpoint.into(), "us-east-1".into(), name.into(), String::new(),
                "fixture-id".into(), " fixture secret ".into(), path_style).unwrap()
                .with_session_token(Some("temporary-fixture")).unwrap()
        };
        let key = "同步 A/#?%/netcatty-vault.json";
        let encoded = "%E5%90%8C%E6%AD%A5%20A/%23%3F%25/netcatty-vault.json";
        for (endpoint, name, path_style, wanted_host, base) in [
            ("https://archive.invalid/gateway/", "bucket", true, "archive.invalid", "/gateway/bucket/"),
            ("https://archive.invalid/gate%20way", "bucket", false, "bucket.archive.invalid", "/gate%20way/"),
            ("https://archive.invalid/gateway", "b.with.dots", false, "archive.invalid", "/gateway/b.with.dots/"),
            ("http://127.0.0.1:9000/gateway", "bucket", false, "127.0.0.1:9000", "/gateway/bucket/"),
            ("http://archive.invalid/gateway", "local_bucket", false, "archive.invalid", "/gateway/local_bucket/"),
        ] {
            let service = bucket(endpoint, name, path_style);
            let (url, host, uri) = service.build_object_url(key).unwrap();
            assert_eq!(host, wanted_host);
            assert_eq!(uri, format!("{base}{encoded}"));
            assert_eq!(url::Url::parse(&url).unwrap().path(), uri);
        }
        let service = bucket("https://archive.invalid/gateway", "bucket", true);
        let (_, host, uri) = service.build_object_url(key).unwrap();
        let headers = service.sign_sigv4("HEAD", &host, &uri, "", b"", "20261206T000000Z").unwrap();
        // Independently generated with the original workspace's @smithy/signature-v4.
        assert_eq!(headers[AUTHORIZATION], concat!("AWS4-HMAC-SHA256 Credential=fixture-id/20261206/us-east-1/s3/aws4_request, ",
            "SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, ",
            "Signature=b492c7ae36b04c2ecc682b0e511ac45cf00dee79401d0911fb6a6190e4b5ff43"));
        assert_eq!(headers["x-amz-security-token"], "temporary-fixture");
    }

    #[test]
    fn s3_sigv4_produces_valid_authorization_header() {
        let s3 = S3SyncProvider::new(
            "https://s3.us-east-1.amazonaws.com".into(),
            "us-east-1".into(),
            "my-bucket".into(),
            "vault.json".into(),
            "AKIAIOSFODNN7EXAMPLE".into(),
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            true,
        )
        .unwrap();
        let headers = s3.sign_sigv4(
            "GET",
            "s3.us-east-1.amazonaws.com",
            "/my-bucket/vault.json",
            "",
            b"",
            "20261205T000000Z",
        ).unwrap();
        let auth = headers.get(AUTHORIZATION).unwrap().to_str().unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261205/us-east-1/s3/aws4_request"
        ));
        assert!(auth.contains("Signature="));
    }

    pub(super) fn sample_synced_file(version: u64, payload: &str) -> SyncedFile {
        SyncedFile {
            meta: crate::types::SyncFileMeta {
                version,
                updated_at: 1_700_000_000_000,
                device_id: "dev-1".into(),
                device_name: Some("Dev".into()),
                app_version: "1.0.0".into(),
                iv: "iv-b64".into(),
                salt: "salt-b64".into(),
                algorithm: "AES-256-GCM".into(),
                kdf: "PBKDF2".into(),
                kdf_iterations: Some(600_000),
                sync_schema_version: None,
            },
            payload: payload.into(),
        }
    }

    pub(super) async fn spawn_mock_http_server<F>(handler: F) -> String
    where
        F: Fn(String, String, HashMap<String, String>, Vec<u8>) -> (u16, Vec<(String, String)>, Vec<u8>)
            + Send
            + Sync
            + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = std::sync::Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let mut lines = header_str.lines();
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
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
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    let mut body = buf[header_end..].to_vec();
                    while body.len() < content_len {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        body.extend_from_slice(&tmp[..n]);
                    }
                    body.truncate(content_len);
                    let (status, resp_headers, resp_body) = handler(method, path, headers, body);
                    let mut out = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                        resp_body.len()
                    );
                    for (k, v) in resp_headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let _ = stream.write_all(out.as_bytes()).await;
                    let _ = stream.write_all(&resp_body).await;
                });
            }
        });
        format!("http://127.0.0.1:{}", addr.port())
    }

    #[tokio::test]
    async fn webdav_conditional_put_preserves_concurrent_create_and_same_version_edit() {
        use std::sync::Arc;
        const TARGET: &str = "/netcatty-vault.json";
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let ops: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let f1 = files.clone();
        let o1 = ops.clone();
        let base = spawn_mock_http_server(move |method, path, headers, body| {
            o1.lock().push(format!("{method} {path}"));
            let mut store = f1.lock();
            let etag = store.get(&path).map(|data| format!("\"{:x}\"", Sha256::digest(data)));
            match method.as_str() {
                "PUT" => {
                    if headers.get("if-match").is_some_and(|tag| Some(tag) != etag.as_ref())
                        || (headers.get("if-none-match").is_some_and(|tag| tag == "*") && etag.is_some())
                    {
                        return (412, vec![], vec![]);
                    }
                    // Non-truncating server: a shorter replacement must be padded.
                    let entry = store.entry(path).or_default();
                    if body.len() < entry.len() {
                        entry[..body.len()].copy_from_slice(&body);
                    } else { *entry = body; }
                    (if etag.is_some() { 204 } else { 201 }, vec![], vec![])
                }
                "GET" => match store.get(&path) {
                    Some(data) => (200, vec![("ETag".into(), etag.unwrap())], data.clone()),
                    None => (404, vec![], vec![]),
                },
                "DELETE" => {
                    store.remove(&path);
                    (204, vec![], vec![])
                }
                _ => (405, vec![], vec![]),
            }
        })
        .await;

        let provider =
            WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None).unwrap();
        let long_file = sample_synced_file(1, &"A".repeat(400));
        let short_file = sample_synced_file(2, "short");
        assert!(provider.push(&long_file).await.is_err());
        assert!(ops.lock().is_empty());
        let (_, absent) = provider.pull_for_write().await.unwrap();
        provider.push_checked(&long_file, absent.as_ref()).await.unwrap();
        let cached_tag = || provider.cache.lock().as_ref().unwrap().0.clone();
        let stored_tag = || format!("\"{:x}\"", Sha256::digest(&files.lock()[TARGET]));
        assert_eq!(cached_tag(), stored_tag());
        let error = provider.push_checked(&short_file, absent.as_ref()).await.unwrap_err();
        assert!(error.to_string().contains("HTTP 412"));
        assert_eq!(files.lock()[TARGET], serde_json::to_vec(&long_file).unwrap());
        let (_, reviewed) = provider.pull_for_write().await.unwrap();
        let initial_bytes = serde_json::to_vec(&sample_synced_file(1, &"B".repeat(400))).unwrap();
        files.lock().insert(TARGET.into(), initial_bytes.clone());
        // A second observer refreshing the provider cache cannot refresh our consent.
        let (_, fresh) = provider.pull_for_write().await.unwrap();
        let error = provider.push_checked(&short_file, reviewed.as_ref()).await.unwrap_err();
        assert!(error.to_string().contains("HTTP 412"));
        assert_eq!(files.lock()[TARGET], initial_bytes);
        provider.push_checked(&short_file, fresh.as_ref()).await.unwrap();
        assert_eq!(cached_tag(), stored_tag());
        assert_eq!(ops.lock().iter().filter(|op| *op == "PUT /netcatty-vault.json").count(), 4);
        assert!(!ops.lock().iter().any(|op| op.starts_with("MOVE")));
        assert_eq!(files.lock().len(), 1);
        let stored_raw = String::from_utf8(files.lock()[TARGET].clone()).unwrap();
        assert_eq!(stored_raw.len(), initial_bytes.len());
        assert!(remote_matches_uploaded_body(&stored_raw, &serde_json::to_vec(&short_file).unwrap()));
        let parsed: SyncedFile = serde_json::from_str(&stored_raw).expect("valid padded JSON");
        assert_eq!(parsed.meta.version, 2);
        assert_eq!(parsed.payload, "short");

        // Also verify parse_synced_file_json recovers trailing garbage from legacy servers (11a2-007)
        let corrupted = format!("{}TRAILING_GARBAGE", serde_json::to_string(&short_file).unwrap());
        let recovered = parse_synced_file_json(&corrupted).unwrap().unwrap();
        assert_eq!(recovered.payload, "short");
        assert!(parse_synced_file_json("{not valid").is_err());
    }

    #[tokio::test]
    async fn webdav_unreliable_validator_or_ignored_condition_never_writes_target() {
        use std::sync::Arc;
        for tag in [None, Some("W/\"weak\""), Some("*"), Some("\"a\", \"b\""), Some("\"alias\""), Some("\"strong\"")] {
            let writes = Arc::new(Mutex::new(Vec::new()));
            let seen = writes.clone();
            let base = spawn_mock_http_server(move |method, path, _, _| {
                if method == "GET" {
                    if path != "/vault.json" && tag != Some("\"alias\"") {
                        return (404, vec![], vec![]);
                    }
                    let headers = tag.map(|t| ("ETag".into(), t.into())).into_iter().collect();
                    return (200, headers, serde_json::to_vec(&sample_synced_file(8, "original")).unwrap());
                }
                seen.lock().push(path);
                (201, vec![], vec![]) // server ignores all preconditions
            }).await;
            let dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
            let (file, condition) = dav.pull_for_write().await.unwrap();
            assert_eq!(file.unwrap().payload, "original");
            assert_eq!(condition.is_some(), matches!(tag, Some("\"strong\"" | "\"alias\"")));
            assert!(dav.push_checked(&sample_synced_file(9, "new"), condition.as_ref()).await.is_err());
            assert_eq!(writes.lock().len(), if tag == Some("\"strong\"") { 3 } else { 0 });
            assert!(writes.lock().iter().all(|path| path != "/vault.json" && path.ends_with(".json")));
        }
    }

    #[tokio::test]
    async fn webdav_extension_specific_ignored_conditions_block_create_and_replace() {
        use std::sync::Arc;
        const TARGET: &str = "/dav/backup.vault";
        for replacing in [false, true] {
            let writes = Arc::new(Mutex::new(Vec::new()));
            let seen = writes.clone();
            let base = spawn_mock_http_server(move |method, path, headers, _| {
                if method == "GET" {
                    if path == TARGET && replacing {
                        return (200, vec![("ETag".into(), "\"old\"".into())],
                            serde_json::to_vec(&sample_synced_file(8, "old")).unwrap());
                    }
                    return (404, vec![], vec![]);
                }
                let mut ops = seen.lock();
                let ignored = path.ends_with(".vault");
                let status = if method == "DELETE" {
                    204
                } else if ops.is_empty() {
                    assert_eq!(headers["if-none-match"], "*");
                    201
                } else if ignored {
                    204
                } else {
                    412
                };
                ops.push((method, path));
                (status, vec![], vec![])
            }).await;
            let dav = WebDavSyncProvider::new(base, "dav/backup.vault".into(), None, None).unwrap();
            let (_, condition) = dav.pull_for_write().await.unwrap();
            assert!(dav.push_checked(&sample_synced_file(9, "mine"), condition.as_ref()).await.is_err());
            let ops = writes.lock();
            assert_eq!(ops.len(), 3);
            let probe = &ops[0].1;
            assert!(probe.starts_with("/dav/") && probe.ends_with(".vault") && probe != TARGET);
            assert!(ops.iter().all(|(_, path)| path == probe));
            assert_eq!(ops[2].0, "DELETE");
        }
    }

    #[tokio::test]
    async fn webdav_verification_mismatch_never_retries_or_replaces_a_second_target() {
        use std::sync::Arc;
        let writes = Arc::new(Mutex::new(Vec::new()));
        let seen = writes.clone();
        let base = spawn_mock_http_server(move |method, path, headers, _| {
            if path != "/vault.json" {
                return match method.as_str() {
                    "GET" => (404, vec![], vec![]),
                    "DELETE" => (204, vec![], vec![]),
                    "PUT" if headers.contains_key("if-match") => (412, vec![], vec![]),
                    _ => (201, vec![], vec![]),
                };
            }
            if method == "GET" {
                let body = serde_json::to_vec(&sample_synced_file(8, "other writer")).unwrap();
                return (200, vec![("ETag".into(), "\"original\"".into())], body);
            }
            seen.lock().push((method, path, headers));
            (204, vec![], vec![])
        }).await;
        let dav = WebDavSyncProvider::new(base.clone(), "vault.json".into(), None, None).unwrap();
        let other = WebDavSyncProvider::new(base, "other.json".into(), None, None).unwrap();
        let (_, condition) = dav.pull_for_write().await.unwrap();
        let file = sample_synced_file(9, "mine");
        assert!(other.push_checked(&file, condition.as_ref()).await.is_err());
        let error = dav.push_checked(&file, condition.as_ref()).await.unwrap_err();
        assert!(error.to_string().contains("verification failed"));
        let writes = writes.lock();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].0, "PUT");
        assert_eq!(writes[0].1, "/vault.json");
        assert_eq!(writes[0].2["if-match"], "\"original\"");
        assert!(dav.cache.lock().is_none());
    }

    #[tokio::test]
    async fn webdav_rejects_empty_etag_and_cleans_up_non_201_probe() {
        use std::sync::Arc;

        // Case A: Empty strong ETag `""` yields no write condition and performs zero PUT/probe writes.
        {
            let writes = Arc::new(Mutex::new(Vec::new()));
            let seen = writes.clone();
            let base = spawn_mock_http_server(move |method, path, _, _| {
                if method == "GET" && path == "/vault.json" {
                    return (
                        200,
                        vec![("ETag".into(), "\"\"".into())],
                        serde_json::to_vec(&sample_synced_file(8, "original")).unwrap(),
                    );
                }
                seen.lock().push((method, path));
                (201, vec![], vec![])
            })
            .await;
            let dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
            let (file, condition) = dav.pull_for_write().await.unwrap();
            assert_eq!(file.unwrap().payload, "original");
            assert!(condition.is_none(), "empty ETag must not produce a write condition");
            assert!(dav.push_checked(&sample_synced_file(9, "new"), condition.as_ref()).await.is_err());
            assert!(writes.lock().is_empty(), "must not issue PUT or probe writes");
        }

        // Case B & C: Non-201 2xx probe create (200 OK) and weak probe ETag (201 + W/"weak")
        // both return Unsupported AND issue a cleanup DELETE on the probe with 0 writes to /vault.json.
        for (probe_status, probe_etag) in [(200u16, None), (201u16, Some("W/\"weak\""))] {
            let ops = Arc::new(Mutex::new(Vec::new()));
            let seen = ops.clone();
            let base = spawn_mock_http_server(move |method, path, _, _| {
                if method == "GET" {
                    if path == "/vault.json" {
                        return (
                            200,
                            vec![("ETag".into(), "\"v1\"".into())],
                            serde_json::to_vec(&sample_synced_file(8, "original")).unwrap(),
                        );
                    }
                    return (404, vec![], vec![]);
                }
                seen.lock().push((method.clone(), path));
                if method == "DELETE" {
                    return (204, vec![], vec![]);
                }
                let headers = probe_etag
                    .map(|t| ("ETag".into(), t.into()))
                    .into_iter()
                    .collect();
                (probe_status, headers, vec![])
            })
            .await;
            let dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
            let (_, condition) = dav.pull_for_write().await.unwrap();
            let err = dav
                .push_checked(&sample_synced_file(9, "new"), condition.as_ref())
                .await
                .unwrap_err();
            assert!(
                matches!(err, TransportError::Unsupported(_)),
                "expected Unsupported for ({probe_status}, {probe_etag:?}), got {err:?}"
            );
            let recorded = ops.lock();
            assert!(recorded.iter().all(|(_, p)| p != "/vault.json"));
            assert_eq!(recorded.len(), 2, "expected probe PUT + cleanup DELETE");
            assert_eq!(recorded[0].0, "PUT");
            assert_eq!(recorded[1].0, "DELETE");
            assert_eq!(recorded[0].1, recorded[1].1);
        }
    }

    #[tokio::test]
    async fn webdav_production_put_and_get_etag_hardening() {
        use std::sync::Arc;

        #[derive(Clone, Copy)]
        enum Mode {
            WeakPutEtag,
            WeakThenStrong,
            WeakThenDifferent,
            PersistentWeak,
            UnchangedPutEtag,
            MissingGetEtag,
            UnchangedGetEtag,
            MismatchedPutVsGetEtag,
            HappyPath,
        }

        for mode in [
            Mode::WeakPutEtag,
            Mode::WeakThenStrong,
            Mode::WeakThenDifferent,
            Mode::PersistentWeak,
            Mode::UnchangedPutEtag,
            Mode::MissingGetEtag,
            Mode::UnchangedGetEtag,
            Mode::MismatchedPutVsGetEtag,
            Mode::HappyPath,
        ] {
            let stored = Arc::new(Mutex::new(
                serde_json::to_vec(&sample_synced_file(8, "old")).unwrap(),
            ));
            let wrote = Arc::new(Mutex::new(false));
            let verified = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stored_srv = stored.clone();
            let wrote_srv = wrote.clone();

            let base = spawn_mock_http_server(move |method, path, headers, body| {
                if path != "/vault.json" {
                    return match method.as_str() {
                        "GET" => (404, vec![], vec![]),
                        "DELETE" => (204, vec![], vec![]),
                        "PUT" if headers.contains_key("if-match") => (412, vec![], vec![]),
                        _ => (201, vec![], vec![]),
                    };
                }
                if method == "GET" {
                    let has_written = *wrote_srv.lock();
                    let etag = if !has_written {
                        Some("\"old\"")
                    } else {
                        match mode {
                            Mode::PersistentWeak => Some("W/\"v2\""),
                            Mode::WeakThenStrong | Mode::WeakThenDifferent => {
                                if !verified.swap(true, std::sync::atomic::Ordering::SeqCst) {
                                    Some("W/\"v2\"")
                                } else if matches!(mode, Mode::WeakThenStrong) {
                                    Some("\"v2\"")
                                } else {
                                    Some("\"v3\"")
                                }
                            }
                            Mode::MissingGetEtag => None,
                            Mode::UnchangedGetEtag => Some("\"old\""),
                            Mode::MismatchedPutVsGetEtag => Some("\"v3\""),
                            Mode::WeakPutEtag | Mode::UnchangedPutEtag | Mode::HappyPath => {
                                Some("\"v2\"")
                            }
                        }
                    };
                    let hdrs = etag.map(|t| ("ETag".into(), t.into())).into_iter().collect();
                    return (200, hdrs, stored_srv.lock().clone());
                }
                // Production PUT
                *stored_srv.lock() = body;
                assert!(!std::mem::replace(&mut *wrote_srv.lock(), true), "replayed target PUT");
                let put_etag = match mode {
                    Mode::WeakPutEtag => Some("W/\"weak\""),
                    Mode::UnchangedPutEtag => Some("\"old\""),
                    Mode::WeakThenStrong | Mode::WeakThenDifferent | Mode::PersistentWeak
                    | Mode::MissingGetEtag | Mode::UnchangedGetEtag => None,
                    Mode::MismatchedPutVsGetEtag | Mode::HappyPath => Some("\"v2\""),
                };
                let hdrs = put_etag
                    .map(|t| ("ETag".into(), t.into()))
                    .into_iter()
                    .collect();
                (204, hdrs, vec![])
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
            let (_, condition) = dav.pull_for_write().await.unwrap();
            let res = dav
                .push_checked(&sample_synced_file(9, "new"), condition.as_ref())
                .await;

            match mode {
                Mode::HappyPath | Mode::WeakThenStrong => {
                    assert!(res.is_ok(), "happy path must succeed: {res:?}");
                    let cached = dav.cache.lock();
                    assert_eq!(cached.as_ref().map(|(tag, _)| tag.as_str()), Some("\"v2\""));
                }
                _ => {
                    let err = res.expect_err("broken validator mode must fail");
                    assert!(
                        matches!(err, TransportError::Protocol(_)),
                        "expected Protocol error, got {err:?}"
                    );
                    assert!(dav.cache.lock().is_none(), "cache must remain empty on failure");
                }
            }
        }
    }

    #[tokio::test]
    async fn s3_download_returns_none_on_404_and_empty_200_body() {
        // 11a2-017: handleS3Download returns None on 404 or empty/whitespace 200 body
        let mode = std::sync::Arc::new(Mutex::new("empty"));
        let m = mode.clone();
        let valid_json = serde_json::to_vec(&sample_synced_file(3, "s3-ok")).unwrap();
        let v = valid_json.clone();
        let base = spawn_mock_http_server(move |_method, _path, _headers, _body| {
            match *m.lock() {
                "empty" => (200, vec![], vec![]),
                "spaces" => (200, vec![], b"   \n\t ".to_vec()),
                "404" => (404, vec![], vec![]),
                _ => (200, vec![], v.clone()),
            }
        })
        .await;

        let s3 = S3SyncProvider::new(
            base,
            "us-east-1".into(),
            "bucket".into(),
            "netcatty-vault.json".into(),
            "ak".into(),
            "sk".into(),
            true,
        )
        .unwrap();
        assert!(s3.pull().await.unwrap().is_none());
        *mode.lock() = "spaces";
        assert!(s3.pull().await.unwrap().is_none());
        *mode.lock() = "404";
        assert!(s3.pull().await.unwrap().is_none());
        *mode.lock() = "ok";
        let got = s3.pull().await.unwrap().unwrap();
        assert_eq!(got.payload, "s3-ok");
    }

    #[tokio::test]
    async fn github_device_flow_and_raw_gist_origin_and_truncation_match_official() {
        // 11a2-031: strict gist.githubusercontent.com origin check rejects exfiltration URLs
        assert!(normalize_gist_raw_url("https://example.com/steal").is_err());
        assert!(normalize_gist_raw_url("http://gist.githubusercontent.com/u/id/raw/f.json").is_err());
        assert_eq!(
            normalize_gist_raw_url("https://gist.githubusercontent.com/u/gist/raw/file.json")
                .unwrap(),
            "https://gist.githubusercontent.com/u/gist/raw/file.json"
        );

        // CJK multibyte UTF-8 byte length check (no false positive raw fetch)
        let cjk = "你好世界"; // 4 chars, 12 UTF-8 bytes
        assert!(!gist_file_needs_raw_fetch(&json!({
            "truncated": false,
            "size": cjk.len(),
            "content": cjk,
        })));
        assert!(gist_file_needs_raw_fetch(&json!({
            "truncated": false,
            "size": cjk.len() + 1,
            "content": cjk,
        })));
        assert!(gist_file_needs_raw_fetch(&json!({
            "truncated": true,
            "size": 10,
            "content": "abc",
        })));

        // 11a2-028 + 11a2-029 + 11a2-031: real local HTTP server tests
        let poll_count = std::sync::Arc::new(Mutex::new(0u32));
        let raw_headers_seen: std::sync::Arc<Mutex<Option<(String, String)>>> =
            std::sync::Arc::new(Mutex::new(None));
        let full_file = sample_synced_file(9, "full-untruncated-body");
        let full_json = serde_json::to_string(&full_file).unwrap();

        let pc = poll_count.clone();
        let rhs = raw_headers_seen.clone();
        let fj = full_json.clone();
        let base_holder: std::sync::Arc<Mutex<String>> = std::sync::Arc::new(Mutex::new(String::new()));
        let bh = base_holder.clone();
        let base = spawn_mock_http_server(move |method, path, headers, _body| {
            let base_url = bh.lock().clone();
            match (method.as_str(), path.as_str()) {
                ("POST", "/login/device/code") => (
                    200,
                    vec![],
                    json!({
                        "device_code": "dc-123",
                        "user_code": "ABCD-1234",
                        "verification_uri": "https://github.com/login/device",
                        "expires_in": 900,
                        "interval": 5
                    })
                    .to_string()
                    .into_bytes(),
                ),
                ("POST", "/login/oauth/access_token") => {
                    let mut n = pc.lock();
                    *n += 1;
                    let resp = match *n {
                        1 => json!({ "error": "authorization_pending" }),
                        2 => json!({ "error": "slow_down", "interval": 10 }),
                        _ => json!({
                            "access_token": "gho_secret_token",
                            "token_type": "bearer",
                            "scope": "gist read:user"
                        }),
                    };
                    (200, vec![], resp.to_string().into_bytes())
                }
                ("GET", "/gists?per_page=100") => (
                    200,
                    vec![],
                    json!([{
                        "id": "gist-auto-99",
                        "description": GITHUB_GIST_DESCRIPTION,
                        "files": { "netcatty-vault.json": {} }
                    }])
                    .to_string()
                    .into_bytes(),
                ),
                ("GET", "/gists/gist-auto-99") => (
                    200,
                    vec![],
                    json!({
                        "id": "gist-auto-99",
                        "files": {
                            "netcatty-vault.json": {
                                "truncated": true,
                                "size": fj.len(),
                                "content": "{\"truncated\":",
                                "raw_url": format!("{base_url}/u/gist-auto-99/raw/netcatty-vault.json")
                            }
                        }
                    })
                    .to_string()
                    .into_bytes(),
                ),
                ("GET", "/u/gist-auto-99/raw/netcatty-vault.json") => {
                    *rhs.lock() = Some((
                        headers.get("authorization").cloned().unwrap_or_default(),
                        headers.get("accept").cloned().unwrap_or_default(),
                    ));
                    (200, vec![], fj.as_bytes().to_vec())
                }
                _ => (404, vec![], vec![]),
            }
        })
        .await;
        *base_holder.lock() = base.clone();

        // Device flow start & poll sequence
        let oauth = GithubDeviceFlowClient::new().unwrap().with_auth_base(&base);
        let started = oauth.start_device_flow("client-1", None).await.unwrap();
        assert_eq!(started.device_code, "dc-123");
        assert_eq!(started.user_code, "ABCD-1234");
        assert_eq!(started.interval_secs, 5);

        assert_eq!(
            oauth
                .poll_device_flow_once("client-1", "dc-123", Some("poll-1"))
                .await
                .unwrap(),
            GithubDeviceFlowPollOutcome::AuthorizationPending
        );
        assert_eq!(
            oauth
                .poll_device_flow_once("client-1", "dc-123", Some("poll-1"))
                .await
                .unwrap(),
            GithubDeviceFlowPollOutcome::SlowDown {
                interval_secs: Some(10)
            }
        );
        assert_eq!(
            oauth
                .poll_device_flow_once("client-1", "dc-123", Some("poll-1"))
                .await
                .unwrap(),
            GithubDeviceFlowPollOutcome::Authorized {
                access_token: "gho_secret_token".into(),
                token_type: Some("bearer".into()),
                scope: Some("gist read:user".into()),
            }
        );

        // Truncated >1 MB gist auto-discovers gist ID and fetches full raw content with exact headers
        let gist = GithubGistSyncProvider::new("gho_secret_token".into(), None, None)
            .unwrap()
            .with_api_base(&base)
            .with_raw_origin_override(&base);
        let pulled = gist.pull().await.unwrap().expect("pulled full gist");
        assert_eq!(pulled.meta.version, 9);
        assert_eq!(pulled.payload, "full-untruncated-body");
        assert_eq!(
            raw_headers_seen.lock().as_ref(),
            Some(&(
                "Bearer gho_secret_token".to_string(),
                "application/vnd.github.raw".to_string()
            ))
        );
    }

    #[tokio::test]
    async fn google_and_onedrive_oauth_exchange_refresh_and_encoded_upload_match_official() {
        let auth_url = GoogleOAuthClient::build_auth_url(
            "g-client",
            "http://127.0.0.1:45678/oauth/callback",
            "csrf-state",
            "pkce-challenge",
        );
        assert!(auth_url.contains("drive.appdata"));
        assert!(auth_url.contains("access_type=offline"));
        assert!(auth_url.contains("code_challenge_method=S256"));

        let od_mode = std::sync::Arc::new(Mutex::new("exchange"));
        let upload_path_seen = std::sync::Arc::new(Mutex::new(String::new()));
        let odm = od_mode.clone();
        let ups = upload_path_seen.clone();
        let base = spawn_mock_http_server(move |method, path, _headers, body| {
            let body_str = String::from_utf8_lossy(&body).to_string();
            match (method.as_str(), path.as_str()) {
                ("POST", "/google/token") => {
                    if body_str.contains("grant_type=authorization_code") {
                        (
                            200,
                            vec![],
                            json!({
                                "access_token": "g-access-1",
                                "refresh_token": "g-refresh-1",
                                "expires_in": 3600,
                                "token_type": "Bearer",
                                "scope": "drive.appdata"
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    } else {
                        (
                            200,
                            vec![],
                            json!({
                                "access_token": "g-access-2",
                                "expires_in": 3600,
                                "token_type": "Bearer"
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    }
                }
                ("POST", "/onedrive/token") => match *odm.lock() {
                    "exchange" => (
                        200,
                        vec![],
                        json!({
                            "access_token": "od-access-1",
                            "refresh_token": "od-refresh-1",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        })
                        .to_string()
                        .into_bytes(),
                    ),
                    "rotated" => (
                        200,
                        vec![],
                        json!({
                            "access_token": "od-access-2",
                            "refresh_token": "od-refresh-rotated",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        })
                        .to_string()
                        .into_bytes(),
                    ),
                    "keep" => (
                        200,
                        vec![],
                        json!({
                            "access_token": "od-access-3",
                            "expires_in": 3600,
                            "token_type": "Bearer"
                        })
                        .to_string()
                        .into_bytes(),
                    ),
                    "invalid_grant" => (
                        400,
                        vec![],
                        json!({
                            "error": "invalid_grant",
                            "error_description": "AADSTS70000: refresh token expired"
                        })
                        .to_string()
                        .into_bytes(),
                    ),
                    _ => (
                        500,
                        vec![],
                        json!({ "error": "temporarily_unavailable" })
                            .to_string()
                            .into_bytes(),
                    ),
                },
                ("PUT", p) if p.starts_with("/me/drive/special/approot:") => {
                    *ups.lock() = p.to_string();
                    (200, vec![], json!({ "id": "od-item-7" }).to_string().into_bytes())
                }
                _ => (404, vec![], vec![]),
            }
        })
        .await;

        // 11a2-033 + 11a2-034: Google OAuth PKCE exchange & refresh preserving refresh_token
        let g = GoogleOAuthClient::new()
            .unwrap()
            .with_token_url(format!("{base}/google/token"));
        let ex = g
            .exchange_code("cid", None, "auth-code", "verifier", "http://127.0.0.1:45678/oauth/callback")
            .await
            .unwrap();
        assert_eq!(ex.access_token, "g-access-1");
        assert_eq!(ex.refresh_token.as_deref(), Some("g-refresh-1"));
        let ref_tok = g.refresh_token("cid", None, "g-refresh-1").await.unwrap();
        assert_eq!(ref_tok.access_token, "g-access-2");
        assert_eq!(ref_tok.refresh_token.as_deref(), Some("g-refresh-1"));

        // 11a2-056 + 11a2-057: OneDrive OAuth PKCE exchange, rotated/kept refresh, reauth marker vs 500
        let od = OneDriveOAuthClient::new()
            .unwrap()
            .with_token_url(format!("{base}/onedrive/token"));
        let od_ex = od
            .exchange_code("od-cid", "od-code", "verifier", "http://127.0.0.1:45678/oauth/callback", None)
            .await
            .unwrap();
        assert_eq!(od_ex.access_token, "od-access-1");
        *od_mode.lock() = "rotated";
        let od_rot = od.refresh_token("od-cid", "od-refresh-1", None).await.unwrap();
        assert_eq!(od_rot.refresh_token.as_deref(), Some("od-refresh-rotated"));
        *od_mode.lock() = "keep";
        let od_keep = od.refresh_token("od-cid", "kept-refresh", None).await.unwrap();
        assert_eq!(od_keep.refresh_token.as_deref(), Some("kept-refresh"));
        *od_mode.lock() = "invalid_grant";
        let err_reauth = od.refresh_token("od-cid", "stale", None).await.unwrap_err().to_string();
        assert!(err_reauth.contains(ONEDRIVE_REAUTH_REQUIRED_MARKER));
        assert!(err_reauth.contains("AADSTS70000"));
        *od_mode.lock() = "500";
        let err_500 = od.refresh_token("od-cid", "ok", None).await.unwrap_err().to_string();
        assert!(!err_500.contains(ONEDRIVE_REAUTH_REQUIRED_MARKER));
        assert!(err_500.contains("OneDrive token refresh failed"));

        // 11a2-060: OneDrive upload URL-encodes filename in approot path
        let mut provider = OneDriveSyncProvider::new(
            "od-access-1".into(),
            Some("vault #1.json".into()),
        )
        .unwrap();
        provider.graph_base = base;
        let id = provider.push(&sample_synced_file(1, "od-body")).await.unwrap();
        assert_eq!(id, "od-item-7");
        assert_eq!(
            *upload_path_seen.lock(),
            "/me/drive/special/approot:/vault%20%231.json:/content"
        );
    }

    #[tokio::test]
    async fn oauth_loopback_releases_listener_with_an_idle_browser_connection() {
        use tokio::io::AsyncReadExt;
        for explicit_cancel in [true, false] {
            let server = OAuthLoopbackServer::with_preferred_port(0);
            let prepared = server.prepare_callback().await.unwrap();
            let addr = ("127.0.0.1", prepared.port);
            let mut browser = tokio::net::TcpStream::connect(addr).await.unwrap();
            tokio::task::yield_now().await;
            if explicit_cancel {
                server.cancel_callback(Some(&prepared.session_id));
            } else {
                drop(server);
            }
            let result = tokio::time::timeout(Duration::from_secs(2), browser.read_u8()).await;
            assert!(result.expect("idle browser connection still open").is_err());
            assert!(tokio::net::TcpStream::connect(addr).await.is_err());
        }
    }

    #[tokio::test]
    async fn oauth_loopback_server_handles_fallback_port_csrf_404_premature_and_cancel() {
        // 11a2-042 + 11a2-043 + 11a2-045: port of `electron/bridges/oauthBridge.test.cjs`
        let squatter = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let busy_port = squatter.local_addr().unwrap().port();
        let server = OAuthLoopbackServer::with_preferred_port(busy_port);

        // Fallback to ephemeral port when preferred port is busy (#823)
        let prep = server.prepare_callback().await.unwrap();
        assert_ne!(prep.port, busy_port);
        assert_eq!(
            prep.redirect_uri,
            format!("http://127.0.0.1:{}/oauth/callback", prep.port)
        );
        assert_eq!(server.active_port(), Some(prep.port));

        // Reqwest initializes its TLS backend even for loopback HTTP.
        crate::init_tls_crypto_provider();
        let http = Client::new();
        // 404 on non-/oauth/callback path
        let r404 = http
            .get(format!("http://127.0.0.1:{}/other", prep.port))
            .send()
            .await
            .unwrap();
        assert_eq!(r404.status(), StatusCode::NOT_FOUND);

        // Premature callback before await_callback arms the session is ignored
        let r_pre = http
            .get(format!(
                "http://127.0.0.1:{}/oauth/callback?code=early&state=s1",
                prep.port
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_pre.status(), StatusCode::OK);

        // Armed session resolves valid code & matching state
        let srv = std::sync::Arc::new(server);
        let srv2 = srv.clone();
        let sid = prep.session_id.clone();
        let await_task = tokio::spawn(async move {
            srv2.await_callback(&sid, Some("s1".into()), Duration::from_secs(5))
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let r_ok = http
            .get(format!(
                "http://127.0.0.1:{}/oauth/callback?code=valid-code&state=s1",
                prep.port
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_ok.status(), StatusCode::OK);
        let res = await_task.await.unwrap().unwrap();
        assert_eq!(res.code, "valid-code");
        assert_eq!(res.state.as_deref(), Some("s1"));
        assert_eq!(srv.active_port(), None);

        // State mismatch rejects with CSRF error
        let prep2 = srv.prepare_callback().await.unwrap();
        let srv3 = srv.clone();
        let sid2 = prep2.session_id.clone();
        let await_csrf = tokio::spawn(async move {
            srv3.await_callback(&sid2, Some("expected".into()), Duration::from_secs(5))
                .await
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let r_csrf = http
            .get(format!(
                "http://127.0.0.1:{}/oauth/callback?code=c&state=wrong",
                prep2.port
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(r_csrf.status(), StatusCode::BAD_REQUEST);
        assert!(await_csrf
            .await
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("State mismatch"));

        // Cancel releases port immediately
        let prep3 = srv.prepare_callback().await.unwrap();
        srv.cancel_callback(Some(&prep3.session_id));
        assert_eq!(srv.active_port(), None);
        drop(squatter);
    }

    #[tokio::test]
    async fn sync02_webdav_and_s3_allow_insecure_builders_succeed() {
        let webdav_strict = WebDavSyncProvider::new(
            "https://127.0.0.1:8443/dav".into(),
            "vault.json".into(),
            Some("u".into()),
            Some("p".into()),
        )
        .unwrap()
        .with_allow_insecure(false)
        .unwrap();
        let webdav_insecure = webdav_strict.with_allow_insecure(true).unwrap();
        assert_eq!(webdav_insecure.remote_path, "vault.json");

        let s3_strict = S3SyncProvider::new(
            "https://127.0.0.1:9000".into(),
            "us-east-1".into(),
            "netcatty".into(),
            "vault.json".into(),
            "ak".into(),
            "sk".into(),
            true,
        )
        .unwrap()
        .with_allow_insecure(false)
        .unwrap();
        let s3_insecure = s3_strict.with_allow_insecure(true).unwrap();
        assert_eq!(s3_insecure.object_key, "vault.json");
    }

    #[tokio::test]
    async fn sync03_gist_revision_history_and_download_revision() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            for _ in 0..2 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.starts_with("GET /gists/gist-123/abcdef0123456789 ") {
                    let file_json =
                        serde_json::to_string(&sample_synced_file(7, "rev-1-ciphertext")).unwrap();
                    serde_json::json!({
                        "updated_at": "2026-12-16T12:00:00Z",
                        "files": {
                            "netcatty-vault.json": {
                                "content": file_json,
                                "truncated": false
                            }
                        }
                    })
                    .to_string()
                } else {
                    serde_json::json!({
                        "id": "gist-123",
                        "history": [
                            {
                                "version": "abcdef0123456789",
                                "committed_at": "2026-12-16T12:00:00Z",
                                "change_status": { "total": 10, "additions": 7, "deletions": 3 }
                            },
                            {
                                "version": "1111222233334444",
                                "committed_at": "2026-12-15T10:00:00Z",
                                "change_status": { "total": 4, "additions": 4, "deletions": 0 }
                            }
                        ]
                    })
                    .to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });

        let provider = GithubGistSyncProvider::new(
            "ghp_test_token".into(),
            Some("gist-123".into()),
            Some("netcatty-vault.json".into()),
        )
        .unwrap()
        .with_api_base(format!("http://127.0.0.1:{port}"));

        let history = provider.get_gist_history().await.unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].version, "abcdef0123456789");
        assert_eq!(
            history[0].change_stats,
            Some(GistChangeStats {
                total: 10,
                additions: 7,
                deletions: 3,
            })
        );

        let rev = provider
            .download_gist_revision("abcdef0123456789")
            .await
            .unwrap()
            .expect("revision should download");
        assert_eq!(rev.meta.version, 7);
        assert_eq!(rev.payload, "rev-1-ciphertext");

        // Invalid SHA must be rejected before hitting the network.
        assert!(provider.download_gist_revision("../bad").await.is_err());

        let _ = srv.await;
    }

    #[tokio::test]
    async fn google_drive_media_without_etag_needs_matching_file_metadata_before_upload() {
        for mode in ["verified", "stale", "changed", "wrong_id", "weak", "missing", "unavailable"] {
            let mut media = serde_json::to_vec(&sample_synced_file(2787, "cloud")).unwrap();
            media.push(b'\n');
            let hash = format!("{:x}", Sha256::digest(&media));
            let writes = std::sync::Arc::new(Mutex::new(Vec::new()));
            let seen = writes.clone();
            let base = spawn_mock_http_server(move |method, path, headers, _| {
                match (method.as_str(), path.as_str()) {
                    ("GET", "/drive/v3/files/a%2Fb?alt=media") => (200, vec![], media.clone()),
                    ("GET", "/drive/v2/files/a%2Fb?fields=id,etag,sha256Checksum") => {
                        if mode == "unavailable" {
                            return (403, vec![], vec![]);
                        }
                        let meta = json!({
                            "id": if mode == "wrong_id" { "different" } else { "a/b" },
                            "etag": if mode == "weak" { "W/\"rev\"" } else { "\"rev\"" },
                            "sha256Checksum": match mode {
                                "missing" => None,
                                "stale" => Some("0".repeat(64)),
                                _ => Some(hash.clone()),
                            },
                        });
                        (200, vec![], meta.to_string().into_bytes())
                    }
                    _ => {
                        seen.lock().push((method, path, headers.get("if-match").cloned()));
                        (if mode == "changed" { 412 } else { 200 }, vec![], br#"{"id":"a/b"}"#.to_vec())
                    }
                }
            }).await;
            let drive = GoogleDriveSyncProvider::new("test".into(), Some("a/b".into()), None)
                .unwrap().with_api_base(base);
            let (file, condition) = drive.pull_for_write().await.unwrap();
            assert_eq!(file.unwrap().meta.version, 2787);
            let result = drive.push_checked(&sample_synced_file(2788, "merge"), condition.as_ref()).await;
            if matches!(mode, "verified" | "changed") {
                if mode == "changed" {
                    assert!(matches!(result, Err(TransportError::CloudConflict(412))));
                } else {
                    assert_eq!(result.unwrap(), "a/b");
                }
                assert_eq!(*writes.lock(), vec![("PUT".to_owned(),
                    "/upload/drive/v2/files/a%2Fb?uploadType=media".to_owned(), Some("\"rev\"".to_owned()))]);
            } else {
                assert!(condition.is_none(), "{mode}");
                assert!(matches!(result, Err(TransportError::Unsupported(_))));
                assert!(writes.lock().is_empty(), "{mode}");
            }
        }
    }

    #[tokio::test]
    async fn google_drive_list_query_filter_uuid_boundary_and_encoded_file_id() {
        let seen_paths = std::sync::Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let seen_boundaries = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let paths_srv = seen_paths.clone();
        let bounds_srv = seen_boundaries.clone();
        let expected_file = sample_synced_file(12, "gd-target-payload");
        let expected_bytes = serde_json::to_vec(&expected_file).unwrap();

        let base = spawn_mock_http_server(move |method, path, headers, _body| {
            paths_srv.lock().push((method.clone(), path.clone()));
            if method == "GET" && path.starts_with("/drive/v3/files?") {
                // Return multiple entries so client-side name filter is also verified alongside q=.
                let list_json = json!({
                    "files": [
                        { "id": "wrong-1", "name": "other.json" },
                        { "id": "id/with?special", "name": "netcatty-vault.json" }
                    ]
                });
                return (200, vec![], serde_json::to_vec(&list_json).unwrap());
            }
            if method == "GET" && path.starts_with("/drive/v3/files/id%2Fwith%3Fspecial?alt=media") {
                return (200, vec![("ETag".into(), "\"gd-etag-1\"".into())], expected_bytes.clone());
            }
            if method == "POST" && path == "/upload/drive/v3/files?uploadType=multipart" {
                if let Some(ct) = headers.get("content-type") {
                    if let Some(boundary) = ct.split("boundary=").nth(1) {
                        bounds_srv.lock().push(boundary.to_string());
                    }
                }
                return (200, vec![], br#"{"id":"created-1"}"#.to_vec());
            }
            if method == "DELETE" && path == "/drive/v3/files/id%2Fwith%3Fspecial" {
                return (204, vec![], vec![]);
            }
            (403, vec![], br#"{"error":{"message":"forbidden"}}"#.to_vec())
        })
        .await;

        let gd = GoogleDriveSyncProvider::new("tok".into(), None, Some("netcatty-vault.json".into()))
            .unwrap()
            .with_api_base(&base);
        let (pulled, cond) = gd.pull_for_write().await.unwrap();
        assert_eq!(pulled.unwrap().payload, "gd-target-payload");
        assert!(cond.is_some());
        gd.delete("id/with?special").await.unwrap();

        // Two fresh multipart creates must use distinct randomized UUID boundaries.
        for _ in 0..2 {
            let creator = GoogleDriveSyncProvider::new("tok".into(), None, None)
                .unwrap()
                .with_api_base(&base);
            assert_eq!(creator.push(&sample_synced_file(1, "a")).await.unwrap(), "created-1");
        }
        let boundaries = seen_boundaries.lock().clone();
        assert_eq!(boundaries.len(), 2);
        assert_ne!(boundaries[0], boundaries[1], "multipart boundaries must be randomized UUIDs");
        assert_ne!(boundaries[0], "netcatty_gd_boundary");

        let paths = seen_paths.lock().clone();
        let list_path = &paths[0].1;
        assert!(list_path.contains("spaces=appDataFolder"), "list path={list_path}");
        assert!(
            list_path.contains("q=name+%3D+%27netcatty-vault.json%27")
                || list_path.contains("q=name%20%3D%20%27netcatty-vault.json%27"),
            "missing q=name filter in {list_path}"
        );
    }

    #[tokio::test]
    async fn onedrive_redirect_requires_stable_graph_revision_and_never_uses_cdn_tag() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        const META: &str = "/me/drive/special/approot:/vault%20%231.json";
        const CONTENT: &str = "/me/drive/special/approot:/vault%20%231.json:/content";
        for mode in [
            "redirect", "direct_no_tag", "weak_media", "no_download_url", "raced", "replaced",
            "weak", "missing", "expired", "rejected", "lost_revision",
        ] {
            let state = Arc::new(Mutex::new(Vec::new()));
            let requests = state.clone();
            let address = Arc::new(Mutex::new(String::new()));
            let origin = address.clone();
            let reads = AtomicUsize::new(0);
            let base = spawn_mock_http_server(move |method, path, headers, _| {
                requests.lock().push((method.clone(), path.clone(), headers.clone()));
                let media = || serde_json::to_vec(&sample_synced_file(8, "remote")).unwrap();
                match (method.as_str(), path.as_str()) {
                    ("GET", CONTENT) if mode == "direct_no_tag" => (200, vec![], media()),
                    ("GET", CONTENT) if mode == "weak_media" =>
                        (200, vec![("ETag".into(), "W/\"weak\"".into())], media()),
                    ("GET", CONTENT) => {
                        let path = if mode == "no_download_url" && reads.load(Ordering::SeqCst) == 0 {
                            "/stale-link"
                        } else {
                            "/blob"
                        };
                        (302, vec![("Location".into(), format!("{}{path}", origin.lock()))], vec![])
                    }
                    ("GET", META) => {
                        let second = reads.fetch_add(1, Ordering::SeqCst) != 0;
                        let meta = json!({
                            "id": if second && mode == "replaced" { "new" } else { "original" },
                            "eTag": match mode {
                                "weak" => Some("W/\"graph\""),
                                "missing" => None,
                                "lost_revision" if second => None,
                                "raced" if second => Some("\"newer\""),
                                _ => Some("\"graph\""),
                            },
                            "@microsoft.graph.downloadUrl": (mode != "no_download_url")
                                .then(|| format!("{}/blob", origin.lock())),
                        });
                        (200, vec![], meta.to_string().into_bytes())
                    }
                    ("GET", "/blob") if mode == "expired" => (404, vec![], vec![]),
                    ("GET", "/blob") => (200, vec![("ETag".into(), "\"cdn-only\"".into())], media()),
                    ("PUT", CONTENT) if mode == "rejected" => (412, vec![], vec![]),
                    ("PUT", CONTENT) => (200, vec![], br#"{"id":"original"}"#.to_vec()),
                    _ => (400, vec![], vec![]),
                }
            }).await;
            *address.lock() = base.clone();
            let provider = OneDriveSyncProvider::new("fixture".into(), Some("vault #1.json".into()))
                .unwrap().with_graph_base(base).with_file_id(Some("stale".into()))
                .with_not_found_retry_delays(vec![]);
            let result = provider.pull_for_write().await;
            if matches!(mode, "raced" | "replaced" | "expired") {
                assert!(result.is_err(), "{mode} must not supply stale content or imply deletion");
            } else {
                let (file, condition) = result.unwrap();
                assert_eq!(file.unwrap().payload, "remote");
                let next = sample_synced_file(9, "local");
                let push = provider.push_checked(&next, condition.as_ref()).await;
                match mode {
                    "weak" | "missing" | "lost_revision" => assert!(matches!(push, Err(TransportError::Unsupported(_)))),
                    "rejected" => assert!(matches!(push, Err(TransportError::CloudConflict(412)))),
                    _ => assert_eq!(push.unwrap(), "original"),
                }
            }
            let requests = state.lock();
            let mut uploads = 0;
            for (method, path, headers) in requests.iter() {
                if path == "/blob" {
                    assert_eq!(method, "GET");
                    assert!(!headers.contains_key("authorization"));
                } else {
                    assert!(path == META || path == CONTENT);
                    assert_eq!(headers["authorization"], "Bearer fixture");
                }
                if method == "PUT" {
                    uploads += 1;
                    assert_eq!(path, CONTENT);
                    assert_eq!(headers["if-match"], "\"graph\"");
                }
            }
            assert_eq!(uploads, usize::from(matches!(mode, "redirect" | "direct_no_tag" | "weak_media" | "no_download_url" | "rejected")));
        }
    }

    #[tokio::test]
    async fn onedrive_retry_on_not_found_and_download_url_omits_bearer() {
        let meta_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cdn_auth_seen = std::sync::Arc::new(Mutex::new(Option::<String>::None));
        let mh = meta_hits.clone();
        let ca = cdn_auth_seen.clone();
        let payload_bytes = serde_json::to_vec(&sample_synced_file(21, "od-cdn-body")).unwrap();
        let base_holder = std::sync::Arc::new(Mutex::new(String::new()));
        let bh = base_holder.clone();

        let base = spawn_mock_http_server(move |method, path, headers, _| {
            if method == "GET" && path == "/cdn/preauth-vault" {
                *ca.lock() = headers.get("authorization").cloned();
                return (200, vec![], payload_bytes.clone());
            }
            if method == "GET" && path == "/v1.0/me/drive/special/approot:/netcatty-vault.json" {
                let hit = mh.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if hit < 2 {
                    return (404, vec![], b"{}".to_vec());
                }
                let dl = format!("{}/cdn/preauth-vault", bh.lock());
                let meta = json!({
                    "id": "od-file-77",
                    "@microsoft.graph.downloadUrl": dl,
                });
                return (200, vec![], serde_json::to_vec(&meta).unwrap());
            }
            (404, vec![], vec![])
        })
        .await;
        *base_holder.lock() = base.clone();

        let od = OneDriveSyncProvider::new("od-secret-token".into(), Some("netcatty-vault.json".into()))
            .unwrap()
            .with_graph_base(format!("{base}/v1.0"))
            .with_not_found_retry_delays(vec![Duration::from_millis(5), Duration::from_millis(5)]);

        let pulled = od.pull().await.unwrap().expect("should recover after two transient 404s");
        assert_eq!(pulled.payload, "od-cdn-body");
        assert_eq!(meta_hits.load(std::sync::atomic::Ordering::SeqCst), 3);
        assert!(
            cdn_auth_seen.lock().is_none(),
            "Authorization header must NOT be sent to @microsoft.graph.downloadUrl"
        );
        assert_eq!(od.file_id.lock().as_deref(), Some("od-file-77"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn webdav_timeout_never_falls_back_to_unconditional_put() {
        // A request can time out before any response arrives, or a MOVE can
        // have committed even if its response was lost. Neither is evidence
        // that a fallback write is safe.
        for stall in ["GET", "PUT", "MOVE", "VERIFY"] {
            let operations = std::sync::Arc::new(Mutex::new(Vec::new()));
            let seen = operations.clone();
            let stage = stall;
            let base = spawn_mock_http_server(move |method, path, _, _| {
                seen.lock().push((method.clone(), path.clone()));
                let temp = path.ends_with(".tmp");
                if (temp && method == stage) || (!temp && method == "GET" && stage == "VERIFY") {
                    std::thread::sleep(Duration::from_millis(350));
                }
                match (method.as_str(), temp) {
                    ("GET", true) => (404, vec![], vec![]),
                    ("PUT", true) => (201, vec![], vec![]),
                    ("MOVE", true) => (204, vec![], vec![]),
                    ("GET", false) => (200, vec![], serde_json::to_vec(&sample_synced_file(6, "upload")).unwrap()),
                    _ => (204, vec![], vec![]),
                }
            }).await;
            let mut dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
            // Change only the duration in this loopback fixture, not the
            // production client's real deadline or retry behavior.
            dav.client = Client::builder().no_proxy().timeout(Duration::from_millis(100))
                .retry(reqwest::retry::never()).build().unwrap();
            let file = sample_synced_file(6, "upload");
            let error = dav.push_replacing_fallback(&file).await.unwrap_err();
            assert!(matches!(error, TransportError::Timeout(_)), "{stall}: {error:?}");
            // The public checked path must also fail as an uncertain write,
            // retaining the app's durable WebDAV review reservation.
            let dav = dav.with_replacing_fallback_when_no_etag(true);
            let condition = WebDavCondition::no_etag_fallback(dav.file_url());
            let error = dav.push_checked(&file, Some(&condition)).await.unwrap_err();
            assert!(matches!(error, TransportError::Protocol(ref message) if message.contains("timed out") && message.contains("Review both copies")), "{stall}: {error:?}");
            let ops = operations.lock();
            assert!(!ops.iter().any(|(method, path)| method == "DELETE" || (method == "PUT" && !path.ends_with(".tmp"))), "{stall}: {ops:?}");
        }
    }

    #[tokio::test]
    async fn webdav_mid_body_timeout_stops_before_temp_put() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            while !read.ends_with(b"\r\n\r\n") {
                read.push(socket.read_u8().await.unwrap());
            }
            assert!(read.starts_with(b"GET /vault.json.tmp "));
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1024\r\nConnection: close\r\n\r\npartial").await.unwrap();
            // Deliberately keep the advertised response body incomplete.
            assert!(tokio::time::timeout(Duration::from_millis(400), listener.accept()).await.is_err(), "timeout must not trigger another request");
        });
        let mut dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
        dav.client = Client::builder().no_proxy().timeout(Duration::from_millis(100))
            .retry(reqwest::retry::never()).build().unwrap();
        let error = dav.push_replacing_fallback(&sample_synced_file(6, "upload")).await.unwrap_err();
        assert!(matches!(error, TransportError::Timeout(_)), "{error:?}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn webdav_push_replacing_fallback_atomic_move_and_concurrent_growth_retry() {
        // Case A: Atomic .tmp PUT + MOVE Overwrite: T + strict verify GET (`11a2-005`).
        {
            let files = std::sync::Arc::new(Mutex::new(std::collections::HashMap::<String, Vec<u8>>::new()));
            let move_seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let f_srv = files.clone();
            let m_srv = move_seen.clone();
            let base = spawn_mock_http_server(move |method, path, headers, body| {
                let mut map = f_srv.lock();
                match method.as_str() {
                    "GET" => match map.get(&path) {
                        Some(b) => (200, vec![], b.clone()),
                        None => (404, vec![], vec![]),
                    },
                    "PUT" => {
                        map.insert(path, body);
                        (201, vec![], vec![])
                    }
                    "MOVE" => {
                        assert_eq!(headers.get("overwrite").map(String::as_str), Some("T"));
                        let dest = headers.get("destination").unwrap();
                        let dest_path = url::Url::parse(dest).unwrap().path().to_string();
                        if let Some(data) = map.remove(&path) {
                            map.insert(dest_path, data);
                            m_srv.store(true, std::sync::atomic::Ordering::SeqCst);
                            (204, vec![], vec![])
                        } else {
                            (404, vec![], vec![])
                        }
                    }
                    "DELETE" => {
                        map.remove(&path);
                        (204, vec![], vec![])
                    }
                    _ => (405, vec![], vec![]),
                }
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None).unwrap();
            let res = dav.push_replacing_fallback(&sample_synced_file(4, "atomic-move")).await.unwrap();
            assert_eq!(res, "netcatty-vault.json");
            assert!(move_seen.load(std::sync::atomic::Ordering::SeqCst));
            assert!(!files.lock().contains_key("/netcatty-vault.json.tmp"));
        }

        // Case B: MOVE fails (405), cleans up .tmp, falls back to non-truncating space-padded PUT
        // with concurrent-growth retry (#2223, `11a2-006`).
        {
            let target_buf = std::sync::Arc::new(Mutex::new(vec![b'X'; 400]));
            let tmp_deleted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let put_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let tb = target_buf.clone();
            let td = tmp_deleted.clone();
            let pc = put_count.clone();
            let base = spawn_mock_http_server(move |method, path, _, body| {
                if path.ends_with(".tmp") {
                    return match method.as_str() {
                        "GET" => (404, vec![], vec![]),
                        "PUT" => (201, vec![], vec![]),
                        "MOVE" => (405, vec![], vec![]),
                        "DELETE" => {
                            td.store(true, std::sync::atomic::Ordering::SeqCst);
                            (204, vec![], vec![])
                        }
                        _ => (405, vec![], vec![]),
                    };
                }
                let mut cur = tb.lock();
                match method.as_str() {
                    "GET" => (200, vec![], cur.clone()),
                    "PUT" => {
                        let attempt = pc.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        // Simulate non-truncating overwrite + concurrent growth on first attempt.
                        if attempt == 0 {
                            cur.resize(body.len() + 64, b'Z');
                        }
                        if body.len() > cur.len() {
                            cur.resize(body.len(), b' ');
                        }
                        cur[..body.len()].copy_from_slice(&body);
                        (200, vec![], vec![])
                    }
                    _ => (405, vec![], vec![]),
                }
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None).unwrap();
            dav.push_replacing_fallback(&sample_synced_file(5, "fallback-ok")).await.unwrap();
            assert!(tmp_deleted.load(std::sync::atomic::Ordering::SeqCst));
            assert_eq!(put_count.load(std::sync::atomic::Ordering::SeqCst), 2);
            let stored = String::from_utf8(target_buf.lock().clone()).unwrap();
            let parsed: SyncedFile = serde_json::from_str(&stored).unwrap();
            assert_eq!(parsed.payload, "fallback-ok");
        }
    }

    #[tokio::test]
    async fn webdav_live_push_checked_routes_no_etag_fallback_without_weakening_etag_cas() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        // 1. Server with NO ETag header routes pull_for_write -> push_checked through push_replacing_fallback (.tmp + MOVE).
        {
            let files = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::from([(
                "/netcatty-vault.json".into(),
                serde_json::to_vec(&sample_synced_file(1, "v1-no-etag")).unwrap(),
            )])));
            let move_seen = Arc::new(AtomicBool::new(false));
            let f_srv = files.clone();
            let m_srv = move_seen.clone();
            let base = spawn_mock_http_server(move |method, path, headers, body| {
                let mut map = f_srv.lock();
                match method.as_str() {
                    "GET" => match map.get(&path) {
                        Some(b) => (200, vec![], b.clone()),
                        None => (404, vec![], vec![]),
                    },
                    "PUT" => {
                        map.insert(path, body);
                        (201, vec![], vec![])
                    }
                    "MOVE" => {
                        let dest = headers.get("destination").unwrap();
                        let dest_path = url::Url::parse(dest).unwrap().path().to_string();
                        if let Some(data) = map.remove(&path) {
                            map.insert(dest_path, data);
                            m_srv.store(true, Ordering::SeqCst);
                            (204, vec![], vec![])
                        } else {
                            (404, vec![], vec![])
                        }
                    }
                    "DELETE" => {
                        map.remove(&path);
                        (204, vec![], vec![])
                    }
                    _ => (405, vec![], vec![]),
                }
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None)
                .unwrap()
                .with_replacing_fallback_when_no_etag(true);
            let (pulled, condition) = dav.pull_for_write().await.unwrap();
            assert_eq!(pulled.unwrap().payload, "v1-no-etag");
            assert!(condition.as_ref().is_some_and(|c| c.no_etag_fallback));

            let res = dav
                .push_checked(&sample_synced_file(2, "v2-via-fallback"), condition.as_ref())
                .await
                .unwrap();
            assert_eq!(res, "netcatty-vault.json");
            assert!(move_seen.load(Ordering::SeqCst));
            let stored: SyncedFile =
                serde_json::from_slice(&files.lock()["/netcatty-vault.json"]).unwrap();
            assert_eq!(stored.payload, "v2-via-fallback");
        }

        // 2. Weak or empty ETag header MUST STILL fail closed even with fallback enabled.
        for bad_etag in ["W/\"weak\"", "\"\""] {
            let writes = Arc::new(AtomicUsize::new(0));
            let w_srv = writes.clone();
            let base = spawn_mock_http_server(move |method, path, _, _| {
                if method == "GET" && path == "/netcatty-vault.json" {
                    return (
                        200,
                        vec![("ETag".into(), bad_etag.into())],
                        serde_json::to_vec(&sample_synced_file(1, "original")).unwrap(),
                    );
                }
                w_srv.fetch_add(1, Ordering::SeqCst);
                (204, vec![], vec![])
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None)
                .unwrap()
                .with_replacing_fallback_when_no_etag(true);
            let (_, condition) = dav.pull_for_write().await.unwrap();
            assert!(
                condition.is_none(),
                "weak/empty ETag {bad_etag} must never authorize fallback"
            );
            assert!(dav
                .push_checked(&sample_synced_file(2, "blocked"), condition.as_ref())
                .await
                .is_err());
            assert_eq!(writes.load(Ordering::SeqCst), 0);
        }

        // 3. Strong ETag server MUST STILL enforce strict If-Match CAS and return 412 on mismatch.
        {
            let files = Arc::new(Mutex::new(HashMap::<String, Vec<u8>>::from([(
                "/netcatty-vault.json".into(),
                serde_json::to_vec(&sample_synced_file(1, "etag-v1")).unwrap(),
            )])));
            let move_seen = Arc::new(AtomicBool::new(false));
            let f_srv = files.clone();
            let m_srv = move_seen.clone();
            let base = spawn_mock_http_server(move |method, path, headers, body| {
                let mut map = f_srv.lock();
                let etag = map.get(&path).map(|d| format!("\"{:x}\"", Sha256::digest(d)));
                match method.as_str() {
                    "GET" => match map.get(&path) {
                        Some(d) => (200, vec![("ETag".into(), etag.unwrap())], d.clone()),
                        None => (404, vec![], vec![]),
                    },
                    "PUT" => {
                        if headers.get("if-match").is_some_and(|t| Some(t) != etag.as_ref())
                            || (headers.get("if-none-match").is_some_and(|t| t == "*")
                                && etag.is_some())
                        {
                            return (412, vec![], vec![]);
                        }
                        map.insert(path, body);
                        (if etag.is_some() { 204 } else { 201 }, vec![], vec![])
                    }
                    "DELETE" => {
                        map.remove(&path);
                        (204, vec![], vec![])
                    }
                    "MOVE" => {
                        m_srv.store(true, Ordering::SeqCst);
                        (204, vec![], vec![])
                    }
                    _ => (405, vec![], vec![]),
                }
            })
            .await;

            let dav = WebDavSyncProvider::new(base, "netcatty-vault.json".into(), None, None)
                .unwrap()
                .with_replacing_fallback_when_no_etag(true);
            let (_, stale_cond) = dav.pull_for_write().await.unwrap();
            assert!(stale_cond.as_ref().is_some_and(|c| !c.no_etag_fallback));
            // Simulate concurrent remote update changing strong ETag.
            files.lock().insert(
                "/netcatty-vault.json".into(),
                serde_json::to_vec(&sample_synced_file(2, "remote-raced")).unwrap(),
            );
            let err = dav
                .push_checked(&sample_synced_file(3, "stale-write"), stale_cond.as_ref())
                .await
                .unwrap_err();
            assert!(matches!(err, TransportError::WebDavPreconditionFailed));
            assert!(!move_seen.load(Ordering::SeqCst));
        }
    }

    #[test]
    fn sibling_object_key_validation_and_paths_reject_traversal() {
        assert_eq!(
            sibling_object_path("backups/netcatty-vault.json", "ai-blob-abc.enc.json").unwrap(),
            "backups/netcatty-vault.json.ncshard.ai-blob-abc.enc.json"
        );
        assert_eq!(
            sibling_object_path("netcatty-vault.ncvault.json", "config-1234.enc.json").unwrap(),
            "netcatty-vault.ncvault.json.ncshard.config-1234.enc.json"
        );
        // Distinct primaries in the same directory must never share a sibling namespace.
        assert_ne!(
            sibling_object_prefix("dav/vault.json", "").unwrap(),
            sibling_object_prefix("dav/vault.ncvault.json", "").unwrap()
        );
        assert!(validate_relative_object_key("../escape.json").is_err());
        assert!(validate_relative_object_key("nested/blob.json").is_err());
        assert!(validate_relative_object_key("").is_err());
    }

    #[test]
    fn sibling_webdav_href_normalization_matches_encoded_non_ascii_and_xml_escaped_names() {
        // Spaces percent-encoded by DAV server vs unencoded configured filename.
        let xml_spaces = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response><D:href>/dav/vault%20backup.json</D:href></D:response>
  <D:response><D:href>/dav/vault%20backup.json.ncshard.ai-blob-aaa-11111111.enc.json</D:href></D:response>
  <D:response><D:href>https://example.invalid/dav/vault%20backup.json.ncshard.config-bbb-22222222.enc.json</D:href></D:response>
  <D:response><D:href>/dav/vault%20backup.ncvault.json.ncshard.ai-blob-other.enc.json</D:href></D:response>
</D:multistatus>"#;
        let matched = parse_webdav_sibling_hrefs(xml_spaces, "dav/vault backup.json", "").unwrap();
        assert_eq!(
            matched,
            vec![
                "ai-blob-aaa-11111111.enc.json".to_owned(),
                "config-bbb-22222222.enc.json".to_owned(),
            ]
        );
        // Configured filename already percent-encoded should normalize identically.
        let matched_pre_encoded =
            parse_webdav_sibling_hrefs(xml_spaces, "dav/vault%20backup.json", "").unwrap();
        assert_eq!(matched_pre_encoded, matched);

        // Non-ASCII lowercase percent-encoding + XML-escaped `&amp;` + literal `+`.
        let xml_unicode = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response><d:href>/dav/%e5%a4%87%e4%bb%bd%20a&amp;b+c.json.ncshard.ai-manifest-ccc-33333333.enc.json</d:href></d:response>
</d:multistatus>"#;
        let matched_unicode =
            parse_webdav_sibling_hrefs(xml_unicode, "dav/备份 a&b+c.json", "").unwrap();
        assert_eq!(
            matched_unicode,
            vec!["ai-manifest-ccc-33333333.enc.json".to_owned()]
        );
    }

    #[tokio::test]
    async fn sibling_webdav_put_object_refuses_catch_all_endpoint_without_mutating_backup() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let put_seen = std::sync::Arc::new(AtomicBool::new(false));
        let put_flag = put_seen.clone();
        // Simulated catch-all endpoint that serves the existing backup on every GET path.
        let base = spawn_mock_http_server(move |method, _path, _headers, _body| match method.as_str() {
            "GET" => (200, vec![], b"{\"existing\":\"primary-backup\"}".to_vec()),
            "PUT" => {
                put_flag.store(true, Ordering::SeqCst);
                (200, vec![], vec![])
            }
            _ => (405, vec![], vec![]),
        })
        .await;

        let dav = WebDavSyncProvider::new(base, "vault.json".into(), None, None).unwrap();
        let err = dav
            .put_object("ai-blob-deadbeef-12345678.enc.json", b"{}")
            .await
            .unwrap_err();
        assert!(matches!(err, TransportError::Unsupported(_)));
        assert!(
            !put_seen.load(Ordering::SeqCst),
            "must never PUT a shard onto a catch-all WebDAV endpoint that routes unknown paths to the primary backup"
        );
    }

    #[test]
    fn sibling_s3_list_objects_xml_decodes_entities_and_continuation_token() {
        let (base_prefix, _) = sibling_object_prefix("team&a/netcatty-vault.json", "").unwrap();
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>tok&amp;page=2</NextContinuationToken>
  <Contents><Key>team&amp;a/netcatty-vault.json</Key></Contents>
  <Contents><Key>team&amp;a/netcatty-vault.json.ncshard.ai-blob-aaa-11111111.enc.json</Key></Contents>
  <Contents><Key>team&amp;a/netcatty-vault.json.ncshard.config-bbb-22222222.enc.json</Key></Contents>
</ListBucketResult>"#;
        let (keys, next) = parse_s3_list_objects_v2_xml(xml, &base_prefix).unwrap();
        assert_eq!(
            keys,
            vec![
                "ai-blob-aaa-11111111.enc.json".to_owned(),
                "config-bbb-22222222.enc.json".to_owned(),
            ]
        );
        assert_eq!(next.as_deref(), Some("tok&page=2"));
    }

    #[tokio::test]
    async fn sibling_google_drive_binds_namespace_to_unique_file_id_and_isolates_duplicate_names() {
        let ns_a = GoogleDriveSyncProvider::drive_primary_namespace("primary-file-42");
        let ns_b = GoogleDriveSyncProvider::drive_primary_namespace("primary-file-99");
        assert_ne!(ns_a, ns_b);

        let shard_a = format!("{ns_a}.ncshard.config-abc-12345678.enc.json");
        let shard_b = format!("{ns_b}.ncshard.config-def-87654321.enc.json");
        let shard_a_for_srv = shard_a.clone();
        let shard_b_for_srv = shard_b.clone();
        let base = spawn_mock_http_server(move |method, path, _headers, _body| {
            if method == "GET" && path.starts_with("/drive/v3/files?") {
                if path.contains(&shard_a_for_srv) {
                    let body = serde_json::json!({
                        "files": [{"id": "cfg-id-a", "name": shard_a_for_srv}]
                    });
                    return (
                        200,
                        vec![("Content-Type".into(), "application/json".into())],
                        body.to_string().into_bytes(),
                    );
                }
                // Listing returns all files in appDataFolder; provider must filter by its own file_id namespace.
                let body = serde_json::json!({
                    "files": [
                        {"id": "cfg-id-a", "name": shard_a_for_srv},
                        {"id": "cfg-id-b", "name": shard_b_for_srv}
                    ]
                });
                return (
                    200,
                    vec![("Content-Type".into(), "application/json".into())],
                    body.to_string().into_bytes(),
                );
            }
            if method == "GET" && path == "/drive/v3/files/cfg-id-a?alt=media" {
                return (
                    200,
                    vec![("Content-Type".into(), "application/json".into())],
                    br#"{"ok":true}"#.to_vec(),
                );
            }
            (404, vec![], vec![])
        })
        .await;

        // Brand-new provider with no file_id yet defers multi-object sharding until primary exists.
        let uninitialized = GoogleDriveSyncProvider::new("tok".into(), None, None).unwrap();
        assert!(!uninitialized.supports_multi_object());

        // Device B received the valid primary `file_id` but kept default filename `netcatty-vault.json`.
        let drive_a = GoogleDriveSyncProvider::new(
            "tok".into(),
            Some("primary-file-42".into()),
            Some("netcatty-vault.json".into()),
        )
        .unwrap()
        .with_api_base(base.clone());
        assert!(drive_a.supports_multi_object());
        let bytes = drive_a
            .get_object("config-abc-12345678.enc.json")
            .await
            .unwrap()
            .expect("must resolve sibling via primary file_id namespace regardless of filename");
        assert_eq!(bytes, br#"{"ok":true}"#);

        // Two same-named Drive backups (`netcatty-vault.json`) with distinct file_ids never list each other's shards.
        let drive_b = GoogleDriveSyncProvider::new(
            "tok".into(),
            Some("primary-file-99".into()),
            Some("netcatty-vault.json".into()),
        )
        .unwrap()
        .with_api_base(base);
        assert_eq!(
            drive_a.list_objects("").await.unwrap(),
            vec!["config-abc-12345678.enc.json".to_owned()]
        );
        assert_eq!(
            drive_b.list_objects("").await.unwrap(),
            vec!["config-def-87654321.enc.json".to_owned()]
        );
    }

    #[tokio::test]
    async fn sibling_onedrive_list_objects_enumerates_subdirectory_parent() {
        let base = spawn_mock_http_server(move |method, path, _headers, _body| {
            if method == "GET"
                && path == "/v1.0/me/drive/special/approot:/backups:/children?$top=1000"
            {
                return (
                    200,
                    vec![("Content-Type".into(), "application/json".into())],
                    br#"{"value":[
                        {"id":"1","name":"vault.json"},
                        {"id":"2","name":"vault.json.ncshard.ai-blob-aaa-11111111.enc.json"},
                        {"id":"3","name":"vault.ncvault.json.ncshard.ai-blob-other.enc.json"}
                    ]}"#.to_vec(),
                );
            }
            (404, vec![], vec![])
        })
        .await;

        let od = OneDriveSyncProvider::new("tok".into(), Some("backups/vault.json".into()))
            .unwrap()
            .with_graph_base(format!("{base}/v1.0"));
        let listed = od.list_objects("").await.unwrap();
        assert_eq!(listed, vec!["ai-blob-aaa-11111111.enc.json".to_owned()]);
    }
}

#[cfg(test)]
#[path = "webdav_digest_tests.rs"]
mod webdav_digest_tests;
