//! Protocol experiment only. No production Graph client or sync scheduling.
use super::*;
use futures::{stream, StreamExt};
use reqwest::{Client, StatusCode};
use tokio::sync::Notify;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const CREATE: &str = "/v1.0/me/drive/items/parent:/copy.ncvault.json:/createUploadSession";

async fn save_copy(
    origin: &str, runtime: &SyncRuntime, key: &DerivedMasterKey, local: &SyncPayload,
    cancel: &CancellationToken, send_tail: &Arc<Notify>,
) -> Result<Option<String>, reqwest::Error> {
    if cancel.is_cancelled() { return Ok(None); }
    // The local exporter replaces its destination. Never give it an existing path.
    let staging = tempfile::tempdir().unwrap();
    let file = staging.path().join("copy.ncvault.json");
    runtime.export_encrypted_local_backup(local, key, &file).unwrap();
    let mut bytes = fs::read(file).unwrap();
    let client = Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5)).build()?;
    let session: serde_json::Value = client.post(format!("{origin}{CREATE}"))
        .json(&serde_json::json!({"item":{"@microsoft.graph.conflictBehavior":"fail"}}))
        .send().await?.error_for_status()?.json().await?;
    let url = session["uploadUrl"].as_str().unwrap();
    assert_eq!(url, format!("{origin}/session"));
    if cancel.is_cancelled() {
        client.delete(url).send().await?.error_for_status()?;
        return Ok(None);
    }
    // Gate the second half on the receiver, not a sleep or the socket buffer size.
    let length = bytes.len();
    let tail = bytes.split_off(length / 2);
    let send_tail = send_tail.clone();
    let chunks = stream::once(async move { Ok::<_, std::io::Error>(bytes) })
        .chain(stream::once(async move { send_tail.notified().await; Ok(tail) }));
    let upload = client.put(url)
        .header("Content-Length", length)
        .header("Content-Range", format!("bytes 0-{}/{length}", length - 1))
        .body(reqwest::Body::wrap_stream(chunks)).send();
    let response = tokio::select! {
        result = upload => result?,
        _ = cancel.cancelled() => {
            client.delete(url).send().await?.error_for_status()?;
            return Ok(None);
        }
    };
    let item: serde_json::Value = response.error_for_status()?.json().await?;
    Ok(Some(item["id"].as_str().unwrap().to_owned()))
}

#[tokio::test]
async fn graph_explicit_copy_preserves_original_and_sync_base() {
    let root = tempfile::tempdir().unwrap();
    let mut runtime = SyncRuntime::new(root.path().join("checkpoints"));
    let key = runtime.unlock_master_key("fixture").unwrap();
    let mut base = SyncPayload::default();
    base.custom_groups.push("original".into());
    runtime.state.local_version = 8;
    runtime.state.last_content_hash = Some(canonical_payload_hash(&base).unwrap());
    runtime.encrypted_base = Some(SyncRuntime::encrypt_base(&base, &key).unwrap());
    runtime.state.last_synced_base = Some(base.clone());
    let original = root.path().join("vault.json");
    runtime.export_encrypted_local_backup(&base, &key, &original).unwrap();
    let original_bytes = fs::read(&original).unwrap();
    let wire = serde_json::from_slice(&original_bytes).unwrap();
    runtime.record_remote_anchor("oneDrive", Some("original-id".into()), Some(&wire));
    runtime.persist_state().unwrap();
    let state = SyncRuntime::state_file_path(&runtime.state.checkpoints_dir);
    let saved = fs::read(&state).unwrap();
    let mut local = base.clone();
    local.custom_groups.push("unsynced-local-marker".into());

    for case in ["save", "collision", "failure", "cancel-before", "cancel-session", "cancel-upload", "lost-reply"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let cancel = CancellationToken::new();
        let send_tail = Arc::new(Notify::new());
        if case == "cancel-before" { cancel.cancel(); }
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("copy.ncvault.json");
        let mut requests = Vec::new();
        let server = async {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                let mut length = 0;
                let mut range = None;
                loop {
                    let mut header = String::new();
                    assert_ne!(reader.read_line(&mut header).await.unwrap(), 0);
                    if header == "\r\n" { break; }
                    let (name, value) = header.split_once(':').unwrap();
                    match name.to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse().unwrap(),
                        "content-range" => range = Some(value.trim().to_owned()),
                        "authorization" => panic!("no identity in this fixture"),
                        _ => {}
                    }
                }
                let mut data = vec![0; length];
                let method = line.split_whitespace().next().unwrap();
                requests.push(method.to_owned());
                if method == "PUT" {
                    assert_eq!(line, "PUT /session HTTP/1.1\r\n");
                    assert!(length > 1);
                    assert_eq!(range, Some(format!("bytes 0-{}/{length}", length - 1)));
                    let (prefix, tail) = data.split_at_mut(length / 2);
                    reader.read_exact(prefix).await.unwrap();
                    if case == "cancel-upload" {
                        cancel.cancel();
                        assert_eq!(reader.read(tail).await.unwrap(), 0);
                        eprintln!("cancelled after {}/{length} bytes", prefix.len());
                        continue;
                    }
                    send_tail.notify_one();
                    reader.read_exact(tail).await.unwrap();
                } else {
                    reader.read_exact(&mut data).await.unwrap();
                }
                let (status, body) = match method {
                    "POST" => {
                        assert_eq!(line, format!("POST {CREATE} HTTP/1.1\r\n"));
                        let options: serde_json::Value = serde_json::from_slice(&data).unwrap();
                        assert_eq!(options["item"]["@microsoft.graph.conflictBehavior"], "fail");
                        if case == "collision" { fs::write(&copy, b"peer").unwrap(); }
                        if case == "cancel-session" { cancel.cancel(); }
                        ("200 OK", serde_json::json!({"uploadUrl":format!("{origin}/session")}).to_string())
                    }
                    "DELETE" => {
                        assert_eq!(line, "DELETE /session HTTP/1.1\r\n");
                        ("204 No Content", String::new())
                    }
                    "PUT" => {
                        assert!(!String::from_utf8_lossy(&data).contains("unsynced-local-marker"));
                        if case == "failure" {
                            ("503 Service Unavailable", String::new())
                        } else {
                            match fs::File::create_new(&copy) {
                                Ok(mut dest) => {
                                    std::io::Write::write_all(&mut dest, &data).unwrap();
                                    if case == "lost-reply" {
                                        dest.sync_all().unwrap();
                                        continue; // Close without sending any response bytes.
                                    }
                                    ("201 Created", r#"{"id":"copy-id"}"#.into())
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists =>
                                    ("409 Conflict", r#"{"error":{"code":"nameAlreadyExists"}}"#.into()),
                                Err(e) => panic!("{e}"),
                            }
                        }
                    }
                    _ => panic!("unexpected request: {line}"),
                };
                let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                reader.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        };
        let result = tokio::select! {
            result = save_copy(&origin, &runtime, &key, &local, &cancel, &send_tail) => result,
            _ = server => unreachable!(),
        };
        match case {
            "save" | "lost-reply" => {
                if case == "lost-reply" {
                    let error = result.unwrap_err();
                    assert!(error.is_request() && !error.is_timeout() && error.status().is_none());
                    eprintln!("commit unacknowledged: client error, one recoverable copy");
                } else {
                    assert_eq!(result.unwrap().as_deref(), Some("copy-id"));
                }
                assert_eq!(runtime.restore_encrypted_local_backup(&copy, "fixture").unwrap(), local);
            }
            "collision" => {
                assert_eq!(result.unwrap_err().status(), Some(StatusCode::CONFLICT));
                assert_eq!(fs::read(&copy).unwrap(), b"peer");
            }
            "failure" => assert_eq!(result.unwrap_err().status(), Some(StatusCode::SERVICE_UNAVAILABLE)),
            _ => assert!(result.unwrap().is_none()),
        }
        match case {
            "cancel-before" => assert!(requests.is_empty()),
            "cancel-session" => assert_eq!(requests, ["POST", "DELETE"]),
            "cancel-upload" => assert_eq!(requests, ["POST", "PUT", "DELETE"]),
            _ => assert_eq!(requests, ["POST", "PUT"]),
        }
        let expected = matches!(case, "save" | "collision" | "lost-reply");
        assert_eq!(copy.exists(), expected);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), usize::from(expected));
        assert_eq!(fs::read(&original).unwrap(), original_bytes);
        assert_eq!(fs::read(&state).unwrap(), saved);
        assert_eq!(runtime.state.local_version, 8);
        assert_eq!(runtime.state.last_synced_base.as_ref(), Some(&base));
        assert_eq!(runtime.remote_anchor("oneDrive").unwrap().signature, create_synced_file_signature(Some(&wire)));
        eprintln!("{case}: {requests:?}, original and v8 baseline unchanged");
    }
}
