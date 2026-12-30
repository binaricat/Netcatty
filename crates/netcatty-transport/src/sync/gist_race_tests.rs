use std::sync::Arc;
use super::*;
use crate::types::{SyncFileMeta, SyncedFile};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn file(version: u64, payload: &str) -> SyncedFile {
    SyncedFile {
        meta: SyncFileMeta {
            version,
            updated_at: 1,
            device_id: "dev".into(),
            device_name: None,
            app_version: "1".into(),
            iv: "AAAAAAAAAAAAAAAA".into(),
            salt: "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=".into(),
            algorithm: "AES-256-GCM".into(),
            kdf: "PBKDF2".into(),
            kdf_iterations: Some(1),
            sync_schema_version: Some(1),
        },
        payload: payload.into(),
    }
}

async fn read_http(stream: &mut tokio::net::TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;
    loop {
        let n = stream.read(&mut chunk).await.unwrap();
        if n == 0 { break; }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&buf[..pos]);
                for line in head.lines() {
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
    let end = header_end.unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let body = String::from_utf8_lossy(&buf[end..(end + content_len).min(buf.len())]).to_string();
    (head, body)
}

fn response(body: Value) -> String {
    let body = body.to_string();
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
}

#[tokio::test]
async fn gist_concurrent_patch_restores_other_writer_and_returns_conflict() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new((
        vec![("aa".to_string(), serde_json::to_string_pretty(&file(1, "one")).unwrap())],
        0usize,
        serde_json::to_string_pretty(&file(2, "concurrent")).unwrap(),
    )));
    let server = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { break; };
            let (head, body) = read_http(&mut stream).await;
            let line = head.lines().next().unwrap_or("");
            let method = line.split_whitespace().next().unwrap_or("");
            let path = line.split_whitespace().nth(1).unwrap_or("");
            let reply = {
                let mut st = server.lock();
                if method == "GET" && path == "/gists/g1" {
                    let latest = st.0[0].clone();
                    let history: Vec<Value> = st.0.iter().take(2).map(|(v, _)| json!({"version": v})).collect();
                    let resp = json!({"id":"g1","history":history,"files":{"netcatty-vault.json":{"content":latest.1}}});
                    if st.1 == 0 {
                        st.1 += 1;
                        // Another device writes between our GET and PATCH.
                        let concurrent = st.2.clone();
                        st.0.insert(0, ("bb".into(), concurrent));
                    }
                    response(resp)
                } else if method == "GET" && path == "/gists/g1/bb" {
                    let content = st.0.iter().find(|(v, _)| v == "bb").unwrap().1.clone();
                    response(json!({"id":"g1","files":{"netcatty-vault.json":{"content":content}}}))
                } else if method == "PATCH" && path == "/gists/g1" {
                    let req: Value = serde_json::from_str(&body).unwrap();
                    assert!(req.get("description").is_none());
                    let content = req["files"]["netcatty-vault.json"]["content"].as_str().unwrap().to_string();
                    let new_version = format!("{:x}", 0xc0 + st.0.len());
                    st.0.insert(0, (new_version.clone(), content));
                    let history: Vec<Value> = st.0.iter().take(3).map(|(v, _)| json!({"version": v})).collect();
                    response(json!({"id":"g1","history":history,"files":{"netcatty-vault.json":{"content":st.0[0].1}}}))
                } else {
                    response(json!({"message":"unexpected"}))
                }
            };
            let _ = stream.write_all(reply.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    let provider = GithubGistSyncProvider::new("fixture".into(), Some("g1".into()), None)
        .unwrap()
        .with_api_base(format!("http://{addr}"));
    let (pulled, condition) = provider.pull_for_write().await.unwrap();
    assert_eq!(pulled.unwrap().meta.version, 1);
    assert!(condition.as_ref().is_some_and(|c| c.gist_revision.as_deref() == Some("aa")));
    let result = provider.push_checked(&file(3, "ours"), condition.as_ref()).await;
    assert!(matches!(result, Err(TransportError::CloudConflict(409))), "{result:?}");
    let st = state.lock();
    let latest = &st.0[0];
    assert_eq!(latest.1, st.2, "concurrent writer content was restored");
    assert!(st.0.iter().any(|(_, content)| content == &serde_json::to_string_pretty(&file(3, "ours")).unwrap()), "our write remains recoverable in history");
    assert_eq!(st.1, 1, "only one initial GET");
}

#[tokio::test]
async fn gist_clean_install_finds_electron_backup_and_prefers_existing_native_target() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let legacy = "Netcatty Encrypted Vault (DO NOT EDIT MANUALLY)";
        let entries = json!([
            {"id":"other", "description":"unrelated", "files":{"netcatty-vault.json":{}}},
            {"id":"wrong", "description":legacy, "files":{"unrelated.json":{}}},
            {"id":"old", "description":legacy, "files":{"netcatty-vault.json":{}}}
        ]);
        let mut both = entries.clone();
        both.as_array_mut().unwrap().push(json!({
            "id":"native", "description":"Netcatty Encrypted Vault Sync",
            "files":{"netcatty-vault.json":{}}
        }));
        for (path, body) in [
            ("/gists?per_page=100", entries),
            ("/gists/old", json!({
                "id":"old", "history":[{"version":"abc"}],
                "files":{"netcatty-vault.json":{"content":serde_json::to_string(&file(256, "old")).unwrap()}}
            })),
            ("/gists?per_page=100", both),
        ] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (head, _) = read_http(&mut stream).await;
            assert!(head.starts_with(&format!("GET {path} ")));
            stream.write_all(response(body).as_bytes()).await.unwrap();
        }
    });
    let provider = GithubGistSyncProvider::new("fixture".into(), None, None)
        .unwrap()
        .with_api_base(format!("http://{addr}"));
    let (pulled, condition) = provider.pull_for_write().await.unwrap();
    assert_eq!(pulled.unwrap().meta.version, 256);
    assert_eq!(condition.unwrap().gist_revision.as_deref(), Some("abc"));
    assert_eq!(provider.find_sync_gist().await.unwrap().as_deref(), Some("native"));
    server.await.unwrap();
}
