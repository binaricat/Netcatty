use super::*;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) use super::manual::tests::{drive_write_server, read_only_snapshots};

    #[test]
    fn unread_host_is_not_a_deletion_in_either_sync_format() {
        use netcatty_domain::convergent_sync::{legacy::diff_legacy, types::ConvergentMutation};
        let host = |id: &str| Host {
            id: id.into(), hostname: format!("{id}.invalid"), label: id.into(), ..Default::default()
        };
        let base = SyncPayload {
            hosts: vec![host("unread"), host("edited"), host("removed")], ..Default::default()
        };
        let mut outgoing = SyncPayload { hosts: vec![host("edited")], ..Default::default() };
        outgoing.hosts[0].label = "new label".into();
        let unread = std::collections::HashSet::from(["unread".to_owned()]);
        retain_unread_hosts(&mut outgoing.hosts, &base.hosts, &unread, |h| &h.id);
        assert_eq!(outgoing.hosts[0], base.hosts[0]);
        assert_eq!(outgoing.hosts[1].label, "new label");
        let published = with_sync_reliability_meta(&outgoing, Some(&base), None, 42);
        let deletions = published.sync_meta.unwrap().deletions;
        assert_eq!(deletions.len(), 1);
        assert_eq!(deletions[0].id, "removed");
        let edits = diff_legacy(&serde_json::to_value(base).unwrap(), &serde_json::to_value(outgoing).unwrap()).unwrap();
        assert_eq!(edits.len(), 2);
        assert!(edits.iter().any(|e| matches!(e, ConvergentMutation::EntityUpsert { entity_id, .. } if entity_id == "edited")));
        assert!(edits.iter().any(|e| matches!(e, ConvergentMutation::EntityDelete { entity_id, .. } if entity_id == "removed")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unreadable_checkpoint_keeps_desktop_authentication_but_blocks_publication() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("fixture-only"), "Netcatty").unwrap();
        let _vault = netcatty_domain::storage::FileVaultStore::desktop_fixture(&root, root.clone(), true).unwrap();
        let path = root.join("checkpoints");
        let mut first = SyncRuntime::new(path.clone());
        first.remembered = Some(Arc::new(first.desktop().unwrap()));
        first.unlock_master_key("fixture").unwrap();
        first.set_device_name("Lab Mac").unwrap();
        drop(first);
        let file = SyncRuntime::state_file_path(&path);
        fs::write(&file, b"{damaged").unwrap();
        let mut reopened = SyncRuntime::new(path);
        assert!(!reopened.desktop_pending);
        assert_eq!(reopened.state.device_name, "Lab Mac");
        reopened.remembered = Some(Arc::new(reopened.desktop().unwrap()));
        assert!(reopened.prepare_session().is_some());
        assert!(reopened.unlock_master_key("wrong").is_err());
        let key = reopened.unlock_master_key("fixture").unwrap();
        assert!(reopened.validate_key(&key).is_err());
        assert!(reopened.publication_guard().is_err());
        assert!(reopened.persist_state().is_err());
        assert_eq!(fs::read(file).unwrap(), b"{damaged");
    }

    #[tokio::test]
    async fn b5_paused_rotation_must_not_export_restored_data() {
        if let Some(root) = std::env::var_os("NETCATTY_B5_RESTORE_CHILD") {
            let root = PathBuf::from(root);
            let mut runtime = SyncRuntime::new(root.join("checkpoints"));
            let key = runtime.unlock_master_key("fixture original").unwrap();
            let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(root, true).unwrap();
            let mut historical = SyncPayload::default();
            historical.custom_groups.push("history-only".into());
            runtime.restore_gist_preview(&historical, &key, &mut vault).unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let (endpoint, stored) = spawn_mock_gist_server().await;
        let provider = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture".into(), gist_id: Some("gist-mock-1".into()), filename: None, api_base: Some(endpoint),
        }).unwrap();
        let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
        let key = rt.unlock_master_key("fixture original").unwrap();
        let mut cloud = SyncPayload::default();
        cloud.custom_groups.push("current".into());
        rt.push_payload(provider.clone(), &cloud, &key, None, None, true).await.unwrap();
        let mut historical = cloud.clone();
        historical.custom_groups.push("history-only".into());
        let mut stale = SyncRuntime::new(dir.path().join("checkpoints"));
        let stale_key = stale.unlock_master_key("fixture original").unwrap();
        let publishing = stale.publication_guard().unwrap();
        assert!(rt.restore_gist_preview(&historical, &key, &mut vault).is_err());
        assert!(!rt.gist_restore_pending);
        drop(publishing);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("b5_paused_rotation_must_not_export_restored_data")
            .env("NETCATTY_B5_RESTORE_CHILD", dir.path()).status().unwrap();
        assert!(status.success());
        let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
        let key = rt.unlock_master_key("fixture original").unwrap();
        let vault = vault.reopen().unwrap();
        assert!(rt.gist_restore_pending && rt.resolved_restore_slot.is_none());
        let before = stored.lock().clone().unwrap();
        let local = vault.cloud_payload().unwrap();
        assert!(local.custom_groups.iter().any(|g| g == "history-only"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let trap = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture".into(), gist_id: Some("other".into()), filename: None,
            api_base: Some(format!("http://{}", listener.local_addr().unwrap())),
        }).unwrap();
        let operations = async {
            assert!(!stale.gist_restore_pending);
            assert!(stale.publication_guard().is_err());
            assert!(stale.push_payload(trap.clone(), &local, &stale_key, None, None, true).await.is_err());
            assert!(stale.rotate_connected_keys("fixture original", "fixture rotated", vec![trap.clone()], Some(&local)).await.is_err());
            assert!(rt.rotate_connected_keys("fixture original", "fixture rotated", vec![trap.clone(), provider.clone()], Some(&local)).await.is_err());
            assert!(rt.push_payload(trap.clone(), &local, &key, None, None, true).await.is_err());
            assert!(rt.pull_and_merge(trap.clone(), &local, "fixture original", &key).await.is_err());
            assert!(rt.finish_remote_key_update(trap.as_ref()).await.is_err());
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), operations).await.unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert_eq!(stored.lock().as_ref(), Some(&before));
        assert_eq!(vault.reopen().unwrap().cloud_payload().unwrap(), local);
        let mut reopened = SyncRuntime::new(dir.path().join("checkpoints"));
        assert!(reopened.gist_restore_pending && reopened.resolved_restore_slot.is_none());
        assert!(reopened.unlock_master_key("fixture rotated").is_err());
        reopened.unlock_master_key("fixture original").unwrap();
    }
    #[test]
    fn master_key_survives_restart_rejects_wrong_password_and_protects_base() {
        let dir=std::env::temp_dir().join(format!("netcatty-sync-master-{}",uuid::Uuid::new_v4()));
        let mut runtime=SyncRuntime::new(dir.clone());
        let mut base=SyncPayload::default();
        base.custom_groups.push("private-sync-marker".into());
        let first=runtime.unlock_master_key("unique fixture password").unwrap();
        runtime.encrypted_base=Some(SyncRuntime::encrypt_base(&base,&first).unwrap());
        runtime.state.last_synced_base=Some(base.clone());
        runtime.persist_state().unwrap();
        let path=SyncRuntime::state_file_path(&dir);
        let raw=fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("private-sync-marker"));
        assert!(!raw.contains("unique fixture password"));
        assert!(raw.contains("encryptedBase"));
        runtime.lock_master_key();
        assert!(runtime.validate_key(&first).is_err());
        assert!(runtime.state.last_synced_base.is_none());
        drop(runtime);
        let mut runtime=SyncRuntime::new(dir.clone());
        assert!(runtime.unlock_master_key("wrong fixture password").is_err());
        assert!(runtime.state.last_synced_base.is_none());
        let second=runtime.unlock_master_key("unique fixture password").unwrap();
        assert_eq!(first.salt,second.salt);
        assert_eq!(&*first.raw_key,&*second.raw_key);
        assert_eq!(runtime.state.last_synced_base.as_ref(),Some(&base));
        fs::remove_dir_all(dir).unwrap();
    }

    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;
    use netcatty_domain::models::{Host, KnownHost};
    use parking_lot::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use uuid::Uuid;

    /// Tiny real HTTP server implementing GitHub Gist GET/POST/PATCH so we test
    /// `SyncRuntime` end-to-end through the real `GithubGistSyncProvider` over loopback.
    #[tokio::test(flavor="multi_thread",worker_threads=2)]
    async fn rotate_connected_backup_over_http_and_resume_a_pending_update() {
        let profile = tempfile::tempdir().unwrap();
        let dir = profile.path().join("checkpoints");
        let (endpoint,stored)=spawn_mock_gist_server().await;
        let provider=SyncRuntime::build_provider(&SyncProviderConfig::GithubGist{
            token:"fixture".into(),gist_id:Some("gist-mock-1".into()),filename:None,api_base:Some(endpoint),
        }).unwrap();
        let mut rt=SyncRuntime::new(dir.clone());
        let old=rt.unlock_master_key("fixture original").unwrap();
        let mut cloud=SyncPayload::default();
        cloud.custom_groups.push("cloud-only".into());
        let mut local=cloud.clone();
        local.custom_groups.push("local-only".into());
        local.ai_sessions = Some(vec![serde_json::json!({"id":"local","messages":[]})]);
        let mut source = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        cloud.ai_sessions = Some(vec![serde_json::json!({"id":"remote","messages":[]})]);
        rt.include_chat_history = true;
        source.replace_payload(cloud.clone()).unwrap();
        rt.push_payload(provider.clone(),&cloud,&old,None,None,true).await.unwrap();
        source.replace_payload(local.clone()).unwrap();
        let (_,errors)=rt.rotate_connected_keys("fixture original","fixture rotated",vec![provider.clone()],Some(&local)).await.unwrap();
        assert!(errors.is_empty(),"{errors:?}");
        let remote=SyncRuntime::remote_snapshot(provider.as_ref(),"fixture rotated").await.unwrap().unwrap();
        assert_eq!(remote.ai_sessions.as_ref().unwrap().len(), 2);
        assert!(cloud.custom_groups.iter().chain(&local.custom_groups).all(|group|remote.custom_groups.contains(group)));
        assert!(SyncRuntime::remote_snapshot(provider.as_ref(),"fixture original").await.is_err());
        let original=transport_to_domain_synced(&provider.pull().await.unwrap().unwrap());
        // Simulate process exit immediately after publishing the local key, before the first PUT.
        rt.rotate_with_remote_files("fixture rotated","fixture final",&[("github".into(),original.clone())]).unwrap();
        drop(rt);
        let mut resumed=SyncRuntime::new(dir.clone());
        let final_key = resumed.unlock_master_key("fixture final").unwrap();
        let before=stored.lock().clone().unwrap();
        let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(dir.join("vault"), true).unwrap();
        let local_before = vault.cloud_payload().unwrap();
        let backups = vault.list_local_backups().unwrap().len();
        assert_eq!(resumed.pending_key_updates.len(), 1);
        let error = resumed.restore_gist_preview(&remote, &final_key, &mut vault).unwrap_err();
        assert!(error.to_string().contains("Sync Now"));
        assert_eq!(vault.list_local_backups().unwrap().len(), backups);
        assert_eq!(vault.reopen().unwrap().cloud_payload().unwrap(), local_before);
        assert_eq!(stored.lock().as_ref(), Some(&before));
        assert!(!SyncRuntime::new(dir.clone()).gist_restore_pending);
        let mut externally_changed=original.clone();
        externally_changed.meta.updated_at+=1;
        *stored.lock()=Some(serde_json::to_string(&externally_changed).unwrap());
        assert!(resumed.finish_remote_key_update(provider.as_ref()).await.is_err());
        assert_eq!(transport_to_domain_synced(&provider.pull().await.unwrap().unwrap()).meta.updated_at,externally_changed.meta.updated_at);
        *stored.lock()=Some(before);
        resumed.finish_remote_key_update(provider.as_ref()).await.unwrap();
        assert_eq!(SyncRuntime::remote_snapshot(provider.as_ref(),"fixture final").await.unwrap().unwrap(),remote);
        assert!(SyncRuntime::new(dir.clone()).pending_key_updates.is_empty());
        resumed.restore_gist_preview(&remote, &final_key, &mut vault).unwrap();
        assert!(SyncRuntime::new(dir.clone()).gist_restore_pending);
        fs::remove_dir_all(dir).unwrap();
    }

    pub(crate) async fn spawn_mock_gist_server() -> (String, Arc<Mutex<Option<String>>>) {
        mock_with_put_count(Default::default(), None, false).await
    }

    pub(crate) async fn mock_with_put_count(puts: Arc<Mutex<usize>>, block_lock: Option<PathBuf>, hold_reply: bool) -> (String, Arc<Mutex<Option<String>>>) {
        mock_dav(puts, block_lock, hold_reply, None).await
    }

    pub(crate) async fn mock_dav(puts: Arc<Mutex<usize>>, block_lock: Option<PathBuf>, hold_reply: bool, first: Option<&'static str>) -> (String, Arc<Mutex<Option<String>>>) {
        mock_dav_with_stall(puts, block_lock, hold_reply, first, None).await
    }

    pub(crate) async fn mock_stalled_gist() -> (String, Arc<Mutex<Option<String>>>, Arc<std::sync::atomic::AtomicBool>) {
        let stalled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (url, stored) = mock_dav_with_stall(Default::default(), None, false, None, Some(stalled.clone())).await;
        (url, stored, stalled)
    }

    async fn mock_dav_with_stall(puts: Arc<Mutex<usize>>, block_lock: Option<PathBuf>, hold_reply: bool, first: Option<&'static str>, stalled: Option<Arc<std::sync::atomic::AtomicBool>>) -> (String, Arc<Mutex<Option<String>>>) {
        let gate = Arc::new((tokio::sync::Barrier::new(2), tokio::sync::Notify::new()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stored: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let stored_ret = stored.clone();
        let probes = Arc::new(Mutex::new(std::collections::HashSet::new()));

        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let stored = stored.clone();
                let probes = probes.clone();
                let puts = puts.clone();
                let gate = gate.clone();
                let block_lock = block_lock.clone();
                let stalled = stalled.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let headers = String::from_utf8_lossy(&buf[..pos]);
                                for line in headers.lines() {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if buf.len() >= end + content_len {
                                break;
                            }
                        }
                    }

                    let Some(end) = header_end else { return };
                    let head = String::from_utf8_lossy(&buf[..end]).to_string();
                    let body = String::from_utf8_lossy(&buf[end..end + content_len]).to_string();
                    let req_line = head.lines().next().unwrap_or("");
                    if req_line.starts_with("GET /gists/") && stalled.as_ref().is_some_and(|flag| !flag.swap(true, std::sync::atomic::Ordering::SeqCst)) {
                        // Stall a genuine first response body; Stop must drop the read.
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9999\r\nConnection: close\r\n\r\n{").await;
                        let _ = stream.read(&mut chunk).await;
                        return;
                    }

                    let backup_path = "/gateway/netcatty-bucket/%E5%90%8C%E6%AD%A5%20A/%23%3F%25/netcatty-vault.json";
                    let (status, resp_body) = if req_line.split_whitespace().nth(1) == Some(backup_path) {
                        let headers = head.to_ascii_lowercase();
                        if !headers.contains("x-amz-security-token: fixture-session-token\r\n")
                            || !headers.contains("x-amz-date;x-amz-security-token,") {
                            ("403 Forbidden", String::new())
                        } else {
                            match req_line.split_whitespace().next() {
                                Some("HEAD") if stored.lock().is_some() => ("200 OK", String::new()),
                                Some("GET") => stored.lock().clone().map_or(
                                    ("404 Not Found", String::new()), |body| ("200 OK", body)),
                                Some("PUT") => { *stored.lock() = Some(body); ("200 OK", String::new()) }
                                _ => ("404 Not Found", String::new()),
                            }
                        }
                    } else if req_line.starts_with("GET /user ") {
                        ("200 OK", r#"{"login":"test-user"}"#.to_string())
                    } else if req_line.contains(" /dav/netcatty-") {
                        let path = req_line.split_whitespace().nth(1).unwrap();
                        let status = if req_line.starts_with("GET ") {
                            "404 Not Found"
                        } else if req_line.starts_with("DELETE ") {
                            probes.lock().remove(path);
                            "204 No Content"
                        } else if probes.lock().insert(path.to_owned()) {
                            "201 Created"
                        } else {
                            "412 Precondition Failed"
                        };
                        (status, String::new())
                    } else if req_line.starts_with("PUT /dav/vault ") {
                        *puts.lock() += 1;
                        if hold_reply {
                            let _ = stream.read(&mut chunk).await;
                            return;
                        }
                        use sha2::{Digest, Sha256};
                        // Both complete HTTP requests must arrive before either can commit.
                        if let Some(first) = first {
                            let file: SyncedFile = serde_json::from_str(&body).unwrap();
                            let tag = format!("\"{:x}\"", Sha256::digest(stored.lock().as_ref().unwrap()));
                            assert!(head.lines().any(|line| line.eq_ignore_ascii_case(&format!("if-match: {tag}"))));
                            eprintln!("PUT {} v{} If-Match {tag}", file.meta.device_id, file.meta.version);
                            let limit = std::time::Duration::from_secs(30);
                            tokio::time::timeout(limit, gate.0.wait()).await.unwrap();
                            if file.meta.device_id != first {
                                tokio::time::timeout(limit, gate.1.notified()).await.unwrap();
                            }
                        }
                        let mut current = stored.lock();
                        let expected = current.as_ref().map_or_else(|| "if-none-match: *".into(),
                            |s| format!("if-match: \"{:x}\"", Sha256::digest(s)));
                        if head.lines().any(|line| line.eq_ignore_ascii_case(&expected)) {
                            *current = Some(body);
                            if first.is_some() { gate.1.notify_one(); }
                            ("200 OK", String::new())
                        } else {
                            if let Some(path) = block_lock {
                                fs::rename(&path, path.with_extension("saved")).unwrap();
                                fs::create_dir(path).unwrap();
                            }
                            ("412 Precondition Failed", String::new())
                        }
                    } else if req_line.starts_with("GET /dav/vault "){
                        match stored.lock().clone(){Some(body)=>("200 OK",body),None=>("404 Not Found",String::new())}
                    } else if req_line.starts_with("POST /gists ")
                        || req_line.starts_with("PATCH /gists/")
                    {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                            if let Some(content) = v
                                .pointer("/files/netcatty-vault.json/content")
                                .and_then(|c| c.as_str())
                            {
                                *stored.lock() = Some(content.to_string());
                            }
                        }
                        ("200 OK", r#"{"id":"gist-mock-1"}"#.to_string())
                    } else if req_line.starts_with("GET /gists/") {
                        if let Some(content) = stored.lock().clone() {
                            let payload = serde_json::json!({
                                "id": "gist-mock-1",
                                "history": [{"version":"abcdef1234","committed_at":"2026-01-01T00:00:00Z"}],
                                "files": {
                                    "netcatty-vault.json": { "content": content }
                                }
                            });
                            ("200 OK", payload.to_string())
                        } else {
                            ("404 Not Found", "{}".to_string())
                        }
                    } else {
                        ("404 Not Found", "{}".to_string())
                    };

                    let etag = if req_line.starts_with("GET /dav/vault ") {
                        use sha2::{Digest, Sha256};
                        format!("ETag: \"{:x}\"\r\n", Sha256::digest(&resp_body))
                    } else { String::new() };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\n{etag}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}"), stored_ret)
    }

    #[tokio::test]
    async fn chat_publication_distinguishes_unseen_deleted_and_stale_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
        let pass = "fixture";
        let key = rt.unlock_master_key(pass).unwrap();
        let (url, stored) = spawn_mock_gist_server().await;
        let provider = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture".into(), gist_id: Some("gist-mock-1".into()), filename: None, api_base: Some(url),
        }).unwrap();
        let mut remote = SyncPayload::default();
        remote.ai_sessions = Some(vec![serde_json::json!({"id":"remote","updatedAt":11,"messages":[]})]);
        let mut local = SyncPayload::default();
        local.custom_groups.push("local edit".into());
        local.ai_sessions = Some(vec![serde_json::json!({"id":"local","updatedAt":23,"messages":[]})]);
        vault.replace_payload(local).unwrap();
        let before = vault.cloud_payload().unwrap();
        rt.include_chat_history = false;
        rt.push_payload(provider.clone(), &before, &key, Some(&remote), None, true).await.unwrap();
        let saved = stored.lock().clone();
        rt.include_chat_history = true;
        let mut newer = before.clone();
        newer.ai_sessions.as_mut().unwrap()[0]["title"] = "edited during fetch".into();
        vault.replace_payload(newer).unwrap();
        let result = rt.push_payload(provider.clone(), &before, &key, Some(&remote), None, true).await;
        assert!(matches!(result, Err(DomainError::SyncBlocked(_))));
        assert_eq!(*stored.lock(), saved);
        let latest = vault.cloud_payload().unwrap();
        rt.push_payload(provider.clone(), &latest, &key, Some(&remote), None, true).await.unwrap();
        let joined = SyncRuntime::remote_snapshot(provider.as_ref(), pass).await.unwrap().unwrap();
        assert_eq!(joined.ai_sessions.as_ref().unwrap().len(), 2);
        assert!(joined.ai_sessions.as_ref().unwrap().iter().any(|row| row["id"] == "remote"));
        vault.replace_payload(joined.clone()).unwrap();
        crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(dir.path().into())
            .remove_chats(&["remote".into()]).unwrap();
        let deleted = vault.cloud_payload().unwrap();
        rt.push_payload(provider.clone(), &deleted, &key, Some(&joined), None, true).await.unwrap();
        let cloud = SyncRuntime::remote_snapshot(provider.as_ref(), pass).await.unwrap().unwrap();
        assert_eq!(cloud.ai_sessions, deleted.ai_sessions);
        assert!(cloud.sync_meta.unwrap().deletions.iter().any(|d| d.id == "remote"));
    }

    #[test]
    fn sync_runtime_durable_state_v1_header_safety_enc_guard_and_checkpoint_pull() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let profile = tempfile::tempdir().unwrap();
        let cp_dir = profile.path().join("checkpoints");
        let mut sync_rt = SyncRuntime::new(cp_dir.clone());
        let initial_device_id = sync_rt.state().device_id.clone();
        let crypto = WebCryptoCompatibleCrypto;
        let key = crypto.derive_key("sync-secret", &[0x11u8; 32], 1_000).unwrap();

        let mut payload = SyncPayload::default();
        payload.hosts.push(Host {
            id: "h-1".into(),
            label: "Edge".into(),
            hostname: "10.0.0.1".into(),
            last_connected_at: Some(12_345),
            ..Host::default()
        });
        payload.ai_sessions=Some(vec![serde_json::json!({"id":"saved","title":"Chat","createdAt":1,"updatedAt":3,
            "scope":{"type":"global"},"agentId":"catty","messages":[{"id":"turn","role":"user","timestamp":1,"content":"inspect file",
            "attachments":[{"filename":"log.txt","mediaType":"text/plain","base64Data":"cHJpdmF0ZQ==","filePath":"/private/device/file"}]}]})]);
        payload.known_hosts.push(KnownHost {
            id: "kh-local".into(),
            hostname: "10.0.0.1".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            public_key: "AAA".into(),
            fingerprint: None,
            discovered_at: 1,
            last_seen: None,
            converted_to_host_id: None,
            order: None,
            extras: BTreeMap::new(),
        });

        rt.block_on(async {
            let (api_base, stored_raw) = spawn_mock_gist_server().await;
            let cfg = SyncProviderConfig::GithubGist {
                token: "ghp_test".into(),
                gist_id: None,
                filename: None,
                api_base: Some(api_base.clone()),
            };
            let provider = SyncRuntime::build_provider(&cfg).unwrap();

            // 0. Test connection
            let acct = SyncRuntime::test_connection(provider.clone()).await.unwrap();
            assert_eq!(acct.account_name.as_deref(), Some("test-user"));

            // 0b. Pre-upload guard rejects enc:v1: ciphertext placeholders
            let mut blob = [0u8; 19];
            blob[0..3].copy_from_slice(b"v10");
            let mut poisoned = payload.clone();
            poisoned.hosts[0].password = Some(format!("enc:v1:{}", BASE64.encode(blob)));
            assert!(sync_rt
                .push_payload(provider.clone(), &poisoned, &key, None, None, false)
                .await
                .is_err());

            // 1. First push succeeds and MUST NOT emit corrupt syncSchemaVersion: 2 without convergentSync
            let p1 = sync_rt
                .push_payload(provider.clone(), &payload, &key, None, None, false)
                .await
                .unwrap();
            assert!(p1.pushed);
            assert_eq!(p1.version, 1);
            assert_eq!(p1.resource_id.as_deref(), Some("gist-mock-1"));

            let uploaded_json = stored_raw.lock().clone().expect("uploaded content");
            let uploaded_file: SyncedFile = serde_json::from_str(&uploaded_json).unwrap();
            assert_eq!(uploaded_file.meta.sync_schema_version, None);
            assert!(crypto.decrypt_sync_payload(&uploaded_file,"sync-secret").unwrap().ai_sessions.is_none());

            // 2. Durable state survives restart (same device_id, local_version, last_synced_base)
            let mut reloaded = SyncRuntime::new(cp_dir.clone());
            assert_eq!(reloaded.state().device_id, initial_device_id);
            assert_eq!(reloaded.state().local_version, 1);
            assert!(reloaded.state().last_synced_base.is_none());
            assert!(reloaded.encrypted_base.is_some());
            reloaded.unlock_sync_base(&key).unwrap();
            assert!(reloaded.state().last_synced_base.is_some());

            // 3. Shared registry returns identical Arc for same checkpoints dir
            let s1 = SyncRuntime::shared(cp_dir.clone());
            let s2 = SyncRuntime::shared(cp_dir.clone());
            assert!(Arc::ptr_eq(&s1, &s2));

            // 4. Identical content -> no idle version bump (#15 #14)
            let p2 = sync_rt
                .push_payload(provider.clone(), &payload, &key, None, None, false)
                .await
                .unwrap();
            assert!(!p2.pushed);
            assert_eq!(p2.version, 1);

            // 5. Empty local vault blocked against populated remote when no trusted base exists
            let empty_dir =
                std::env::temp_dir().join(format!("netcatty-sync-empty-{}", Uuid::new_v4()));
            let mut fresh_rt = SyncRuntime::new(empty_dir.clone());
            let err = fresh_rt
                .push_payload(provider.clone(), &SyncPayload::default(), &key, Some(&payload), None, false)
                .await;
            assert!(err.is_err());
            let _ = fs::remove_dir_all(&empty_dir);

            // 6. Pull from another device creates checkpoint, merges, and preserves local lastConnectedAt & knownHosts
            let other_dir =
                std::env::temp_dir().join(format!("netcatty-sync-other-{}", Uuid::new_v4()));
            let mut local_other = SyncPayload::default();
            local_other.hosts.push(Host {
                id: "h-1".into(),
                label: "Edge".into(),
                hostname: "10.0.0.1".into(),
                last_connected_at: Some(99_999),
                ..Host::default()
            });
            local_other.hosts.push(Host {
                id: "h-local".into(),
                label: "LocalAdded".into(),
                hostname: "10.0.0.2".into(),
                ..Host::default()
            });
            local_other.known_hosts.push(KnownHost {
                id: "kh-device-b".into(),
                hostname: "10.0.0.2".into(),
                port: 22,
                key_type: "ssh-ed25519".into(),
                public_key: "BBB".into(),
                fingerprint: None,
                discovered_at: 2,
                last_seen: None,
                converted_to_host_id: None,
                order: None,
                extras: BTreeMap::new(),
            });
            let mut other_rt = SyncRuntime::new(other_dir.clone());
            let pull_cfg = SyncProviderConfig::GithubGist {
                token: "ghp_test".into(),
                gist_id: Some("gist-mock-1".into()),
                filename: None,
                api_base: Some(api_base),
            };
            let pull_provider = SyncRuntime::build_provider(&pull_cfg).unwrap();
            let pulled = other_rt
                .pull_and_merge(pull_provider, &local_other, "sync-secret", &key)
                .await
                .unwrap()
                .expect("remote exists");
            assert_eq!(pulled.merged_payload.hosts.len(), 2);
            let h1 = pulled
                .merged_payload
                .hosts
                .iter()
                .find(|h| h.id == "h-1")
                .unwrap();
            assert_eq!(h1.last_connected_at, Some(99_999));
            assert_eq!(pulled.merged_payload.known_hosts.len(), 1);
            assert_eq!(pulled.merged_payload.known_hosts[0].id, "kh-device-b");
            let restored_cp = other_rt.restore_checkpoint(&pulled.checkpoint, &key).unwrap();
            assert_eq!(restored_cp.hosts.len(), 2);
            let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
            vault.replace_payload(payload.clone()).unwrap();
            sync_rt.include_chat_history=true;
            sync_rt.push_payload(provider.clone(),&payload,&key,None,None,true).await.unwrap();
            let file:SyncedFile=serde_json::from_str(stored_raw.lock().as_deref().unwrap()).unwrap();
            let cloud=crypto.decrypt_sync_payload(&file,"sync-secret").unwrap();
            let uploaded=&cloud.ai_sessions.as_ref().unwrap()[0];
            assert_eq!(uploaded["messages"][0]["attachments"][0],serde_json::json!({"filename":"log.txt","mediaType":"text/plain","base64Data":"","contentUnavailable":true}));
            assert!(!serde_json::to_string(&cloud).unwrap().contains("/private/device/file"));
            assert!(!serde_json::to_string(&cloud).unwrap().contains("cHJpdmF0ZQ=="));
            let reader=SyncRuntime::build_provider(&pull_cfg).unwrap();
            assert_eq!(SyncRuntime::remote_snapshot(reader.as_ref(),"sync-secret").await.unwrap().unwrap().ai_sessions,cloud.ai_sessions);
            let off=other_rt.pull_and_merge(reader.clone(),&local_other,"sync-secret",&key).await.unwrap().unwrap();
            assert!(off.merged_payload.ai_sessions.is_none());
            other_rt.include_chat_history=true;
            let on=other_rt.pull_and_merge(reader.clone(),&local_other,"sync-secret",&key).await.unwrap().unwrap();
            assert_eq!(on.merged_payload.ai_sessions,cloud.ai_sessions);
            let same_device=other_rt.pull_and_merge(reader.clone(),&payload,"sync-secret",&key).await.unwrap().unwrap();
            assert_eq!(same_device.merged_payload.ai_sessions.as_ref().unwrap()[0]["messages"][0]["attachments"][0]["base64Data"],"cHJpdmF0ZQ==");
            let mut local_only=payload.clone();
            local_only.hosts[0].label="Renamed".into();
            let mut cloud_with_deletion=cloud.clone();
            let remote_deletion=netcatty_domain::models::SyncDeletionRecord{entity_type:netcatty_domain::models::CloudSyncPayloadEntityKey::AiSessions,id:"deleted-on-cloud".into(),deleted_at:123,device_id:None};
            cloud_with_deletion.sync_meta.as_mut().unwrap().deletions.push(remote_deletion.clone());
            sync_rt.push_payload(provider.clone(), &local_only, &key, Some(&cloud_with_deletion), None, true).await.unwrap();
            let wire: SyncedFile = serde_json::from_str(stored_raw.lock().as_deref().unwrap()).unwrap();
            let published = crypto.decrypt_sync_payload(&wire, "sync-secret").unwrap();
            assert!(published.sync_meta.as_ref().unwrap().deletions.contains(&remote_deletion));
            let mut stale = payload.clone();
            stale.ai_sessions.as_mut().unwrap()[0]["id"] = serde_json::json!("deleted-on-cloud");
            let joined = merge_sync_payloads(None, &stale, &published, Default::default()).payload;
            assert_eq!(joined.ai_sessions, published.ai_sessions);
            sync_rt.include_chat_history = false;
            local_only.ai_sessions=Some(vec![serde_json::json!({"id":"never-upload","messages":[]})]);
            local_only.sync_meta=cloud.sync_meta.clone();
            local_only.sync_meta.as_mut().unwrap().deletions.push(netcatty_domain::models::SyncDeletionRecord{id:"private-local-deletion".into(),..remote_deletion.clone()});
            sync_rt.push_payload(provider.clone(),&local_only,&key,Some(&cloud_with_deletion),None,true).await.unwrap();
            let file:SyncedFile=serde_json::from_str(stored_raw.lock().as_deref().unwrap()).unwrap();
            let actual=crypto.decrypt_sync_payload(&file,"sync-secret").unwrap();
            assert_eq!(actual.ai_sessions,cloud.ai_sessions);
            assert!(actual.sync_meta.as_ref().unwrap().deletions.iter().any(|r|r==&remote_deletion));
            assert!(!serde_json::to_string(&actual).unwrap().contains("private-local-deletion"));
            let _ = fs::remove_dir_all(&other_dir);
        });

        // 7. Local encrypted backup round-trip also omits syncSchemaVersion: 2 when v1
        let backup_file = cp_dir.join("vault-backup.ncvault.json");
        sync_rt
            .export_encrypted_local_backup(&payload, &key, &backup_file)
            .unwrap();
        let backup_raw: SyncedFile =
            serde_json::from_str(&fs::read_to_string(&backup_file).unwrap()).unwrap();
        assert_eq!(backup_raw.meta.sync_schema_version, None);
        let restored = sync_rt
            .restore_encrypted_local_backup(&backup_file, "sync-secret")
            .unwrap();
        assert_eq!(restored.hosts.len(), 1);
        assert_eq!(restored.ai_sessions,payload.ai_sessions);
        assert!(!fs::read_to_string(&backup_file).unwrap().contains("cHJpdmF0ZQ=="));
    }

    #[test]
    fn sync_runtime_security_generation_and_remote_anchor_tracking() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = SyncRuntime::new(dir.path().to_path_buf());
        let g0 = rt.security_generation();
        assert!(rt.assert_security_generation(g0).is_ok());

        // Unlock bumps security generation and creates persisted MasterKeyConfig (11a2-079, 11a2-097, 11a2-098)
        let _key = rt.unlock_master_key("master-secret-123").unwrap();
        let g1 = rt.security_generation();
        assert!(g1 > g0);
        assert!(rt.assert_security_generation(g0).is_err());
        assert!(rt.state().master_key_config.is_some());

        // Lock bumps security generation again so stale in-flight ops abort
        rt.lock_master_key();
        let g2 = rt.security_generation();
        assert!(g2 > g1);
        assert!(rt.assert_security_generation(g1).is_err());

        // Wrong password fails unlock; correct password unlocks with single-derivation verifier
        assert!(rt.unlock_master_key("wrong-password").is_err());
        let _key2 = rt.unlock_master_key("master-secret-123").unwrap();
        let g3 = rt.security_generation();
        assert!(g3 > g2);

        // Remote anchor recording + persistence across reload (11a2-111..115)
        let sample_file = SyncedFile {
            meta: SyncFileMeta {
                version: 4,
                updated_at: 1_700_000_000_000,
                device_id: rt.state().device_id.clone(),
                device_name: Some(rt.state().device_name.clone()),
                app_version: "1.0.0".into(),
                iv: "iv-1".into(),
                salt: "salt-1".into(),
                algorithm: "AES-256-GCM".into(),
                kdf: "PBKDF2".into(),
                kdf_iterations: Some(600_000),
                sync_schema_version: None,
                extras: BTreeMap::new(),
            },
            payload: "ciphertext-body".into(),
        };
        let sig = create_synced_file_signature(Some(&sample_file)).unwrap();
        rt.record_remote_anchor("github:gist-1", Some("gist-1".into()), Some(&sample_file));
        rt.persist_state().unwrap();

        let reloaded = SyncRuntime::new(dir.path().to_path_buf());
        let anchor = reloaded.remote_anchor("github:gist-1").expect("anchor persisted");
        assert_eq!(anchor.resource_id.as_deref(), Some("gist-1"));
        assert_eq!(anchor.signature.as_deref(), Some(sig.as_str()));
        assert!(!decide_remote_changed(Some(&sig), Some("gist-1"), Some(anchor), true).remote_changed);
        assert!(decide_remote_changed(Some("v3:other"), Some("gist-1"), Some(anchor), true).remote_changed);
        assert!(decide_remote_changed(Some(&sig), Some("gist-2"), Some(anchor), true).remote_changed);
    }

    #[test]
    fn allow_insecure_builds_webdav_and_s3_providers_and_gist_revisions_roundtrip() {
        use crate::runtime::cloud_connections::{build_sync_provider_config, SyncProviderCredentials};

        let mut creds = SyncProviderCredentials::default();
        creds.webdav_url = "https://127.0.0.1:8443".into();
        creds.webdav_username = "fixture".into();
        creds.webdav_password = "fixture-password".into();
        creds.webdav_allow_insecure = true;
        let dav_cfg = build_sync_provider_config("webdav", &creds).unwrap();
        assert!(matches!(dav_cfg, SyncProviderConfig::WebDav { allow_insecure: true, .. }));
        assert!(SyncRuntime::build_provider(&dav_cfg).is_ok());

        creds.s3_endpoint = "https://127.0.0.1:9000".into();
        creds.s3_region = "auto".into();
        creds.s3_bucket = "vault".into();
        creds.s3_access_key = "ak".into();
        creds.s3_secret_key = "sk".into();
        creds.s3_allow_insecure = true;
        let s3_cfg = build_sync_provider_config("s3", &creds).unwrap();
        assert!(matches!(s3_cfg, SyncProviderConfig::S3 { allow_insecure: true, .. }));
        assert!(SyncRuntime::build_provider(&s3_cfg).is_ok());

        // Loopback mock GitHub Gist revision history + download
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let sample = SyncedFile {
                meta: SyncFileMeta {
                    version: 7,
                    updated_at: 1_700_000_000_000,
                    device_id: "dev-1".into(),
                    device_name: Some("dev".into()),
                    app_version: "1.0.0".into(),
                    iv: "iv".into(),
                    salt: "salt".into(),
                    algorithm: "AES-256-GCM".into(),
                    kdf: "PBKDF2".into(),
                    kdf_iterations: Some(600_000),
                    sync_schema_version: None,
                    extras: BTreeMap::new(),
                },
                payload: "rev-body".into(),
            };
            let sample_json = serde_json::to_string(&sample).unwrap();
            let server = tokio::spawn(async move {
                for _ in 0..2 {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap();
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let body = if req.starts_with("GET /gists/g1/abcdef1234 ") {
                        serde_json::json!({
                            "id": "g1",
                            "files": { "netcatty-vault.json": { "content": sample_json } }
                        })
                        .to_string()
                    } else {
                        serde_json::json!({
                            "id": "g1",
                            "history": [{
                                "version": "abcdef1234",
                                "committed_at": "2026-12-17T00:00:00Z",
                                "change_status": { "total": 10, "additions": 6, "deletions": 4 }
                            }]
                        })
                        .to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            });
            let cfg = SyncProviderConfig::GithubGist {
                token: "tok".into(),
                gist_id: Some("g1".into()),
                filename: None,
                api_base: Some(format!("http://{addr}")),
            };
            let revs = SyncRuntime::list_gist_revisions(&cfg).await.unwrap();
            assert_eq!(revs.len(), 1);
            assert_eq!(revs[0].version, "abcdef1234");
            let downloaded = SyncRuntime::download_gist_revision(&cfg, "abcdef1234")
                .await
                .unwrap()
                .expect("revision file");
            assert_eq!(downloaded.meta.version, 7);
            assert_eq!(downloaded.payload, "rev-body");
            server.await.unwrap();
        });
    }

    #[test]
    fn set_device_name_persists_and_rejects_empty() {
        let dir = tempfile::tempdir().unwrap();
        let mut rt = SyncRuntime::new(dir.path().to_path_buf());
        assert!(rt.set_device_name("   ").is_err());
        rt.set_device_name("  Workstation Linux  ").unwrap();
        assert_eq!(rt.state().device_name, "Workstation Linux");
        let reloaded = SyncRuntime::new(dir.path().to_path_buf());
        assert_eq!(reloaded.state().device_name, "Workstation Linux");
    }

    #[test]
    fn restore_gist_revision_creates_local_backup_and_restores_payload() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut vault =
            crate::runtime::vault_runtime::VaultRuntime::open_in_dir(dir.path().to_path_buf(), true)
                .unwrap();
        // Seed initial vault with a host
        let mut old_payload = vault.payload().clone();
        let mut h = netcatty_domain::models::Host::default();
        h.id = "h-restored".into();
        h.label = "Restored Host".into();
        h.hostname = "restored.example.com".into();
        old_payload.hosts.push(h);
        let crypto = WebCryptoCompatibleCrypto;
        let master_key = crypto.derive_key("pass123", &[7u8; 32], 100_000).unwrap();
        let encrypted = crypto
            .encrypt_sync_payload(
                &old_payload,
                &master_key,
                EncryptMeta {
                    version: 3,
                    updated_at: 1_700_000_000_000,
                    device_id: "dev1".into(),
                    device_name: Some("Dev1".into()),
                    app_version: "1.0.0".into(),
                    sync_schema_version: None,
                },
            )
            .unwrap();
        let encrypted_json = serde_json::to_string(&encrypted).unwrap();

        rt.block_on(async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                {
                    let (mut sock, _) = listener.accept().await.unwrap();
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await.unwrap();
                    let body = serde_json::json!({
                        "id": "g1",
                        "files": { "netcatty-vault.json": { "content": encrypted_json } }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            });
            let cfg = SyncProviderConfig::GithubGist {
                token: "tok".into(),
                gist_id: Some("g1".into()),
                filename: None,
                api_base: Some(format!("http://{addr}")),
            };
            let (preview, version, _) = SyncRuntime::gist_revision_with_metadata(&cfg, "abcdef1234", "pass123")
                .await
                .unwrap();
            assert_eq!(preview.hosts.len(), 1);
            assert_eq!(preview.hosts[0].id, "h-restored");

            assert_eq!(version, 3);
            server.await.unwrap(); // The provider is offline by the time Restore is clicked.
            let mut runtime = SyncRuntime::new(dir.path().join("checkpoints"));
            let blocked = dir.path().join("blocked-state");
            std::fs::create_dir_all(blocked.join(PERSISTED_SYNC_STATE_FILE)).unwrap();
            let mut failed = SyncRuntime::new(blocked);
            let mut existing = vault.payload().clone();
            existing.custom_groups.push("local before restore".into());
            vault.replace_payload(existing).unwrap();
            let original = vault.cloud_payload().unwrap();
            assert!(failed.restore_gist_preview(&preview, &master_key, &mut vault).is_err());
            assert!(!failed.gist_restore_pending);
            assert_eq!(vault.reopen().unwrap().cloud_payload().unwrap(), original);
            use crate::runtime::settings_runtime::SettingsRuntime;
            let mut prefs = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            prefs.update_settings(|s| {
                s.extras.insert("syncPrefs".into(), serde_json::json!({"autoSyncEnabled":true,"autoSyncInterval":17}));
            }).unwrap();
            let backups = vault.local_backups_dir();
            let saved = dir.path().join("saved-backups");
            std::fs::create_dir_all(&backups).unwrap();
            std::fs::rename(&backups, &saved).unwrap();
            std::fs::write(&backups, b"blocked").unwrap();
            assert!(runtime.restore_gist_preview(&preview, &master_key, &mut vault).is_err());
            assert!(!runtime.gist_restore_pending);
            let disk = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            assert_eq!(disk.settings().extras["syncPrefs"], prefs.settings().extras["syncPrefs"]);
            std::fs::remove_file(&backups).unwrap();
            std::fs::rename(&saved, &backups).unwrap();
            let shared = Arc::new(AsyncMutex::new(runtime));
            let mut runtime = shared.lock().await;
            let generation = runtime.security_generation();
            let queued = shared.clone();
            let (started, waiting) = tokio::sync::oneshot::channel();
            let pending = tokio::spawn(async move {
                started.send(()).unwrap();
                let guard = queued.lock().await;
                guard.assert_security_generation(generation)
            });
            waiting.await.unwrap();
            let backup = runtime.restore_gist_preview(&preview, &master_key, &mut vault).unwrap();
            drop(runtime);
            assert!(pending.await.unwrap().is_err());
            assert!(backup.is_file(), "expected pre-rollback local backup checkpoint");
            assert!(vault.reopen().unwrap().find_domain_host("h-restored").is_some());
            let mut reopened = SyncRuntime::new(dir.path().join("checkpoints"));
            assert!(reopened.gist_restore_pending);
            assert!(reopened.resume_after_restore("github/old").is_err());
            let key = reopened.unlock_master_key("pass123").unwrap();
            let providers = vec![SyncRuntime::build_provider(&cfg).unwrap(), SyncRuntime::build_provider(&cfg).unwrap()];
            let error = reopened.sync_replica(&providers, &mut vault, "pass123", &key).await.err().unwrap();
            assert!(error.to_string().contains("paused"));
            use crate::runtime::cloud_connections::{remember, Connection, SyncProviderCredentials};
            let mut settings = crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
            for id in ["github", "webdav"] {
                remember(&mut settings, &vault, id, &SyncProviderCredentials::default(), Connection::default()).unwrap();
            }
            assert_eq!(reopened.inspect_profile(&vault, &settings).await.unwrap(), CloudInspection::Paused);
            for tick in [netcatty_sync_core::Tick::Inspect, netcatty_sync_core::Tick::Edits] {
                let mut progress = ProfileProgress::default();
                reopened.sync_profile(&mut vault, &mut settings, &mut progress, Some(tick)).await.unwrap();
                assert!(!progress.applied && progress.checked.is_empty());
            }
            assert!(reopened.sync_profile(&mut vault, &mut settings, &mut ProfileProgress::default(), None).await.is_err());
            assert!(!SyncRuntime::new(dir.path().join("other-profile")).gist_restore_pending);
            reopened.resolved_restore_slot = Some("github/current".into());
            assert!(reopened.resume_after_restore("github/old").is_err());
            reopened.resume_after_restore("github/current").unwrap();
            assert!(!SyncRuntime::new(dir.path().join("checkpoints")).gist_restore_pending);
        });
    }

    #[test]
    fn encrypted_base_snapshot_archive_bounds_to_five_and_rotates_with_master_key() {
        let dir = tempfile::tempdir().unwrap();
        let cp_dir = dir.path().join("checkpoints");
        let mut rt = SyncRuntime::new(cp_dir.clone());
        let old_key = rt.unlock_master_key("old-secret-pass").unwrap();

        // Simulate 7 sequential sync bases (v1..=v7): current base is v7,
        // archive retains the 5 most recent previous bases (v2..=v6) per SYNC_SNAPSHOT_LIMIT.
        for v in 1..=7u32 {
            let mut payload = SyncPayload::default();
            payload.custom_groups.push(format!("group-{v}"));
            let blob = SyncRuntime::encrypt_base(&payload, &old_key).unwrap();
            rt.replace_encrypted_base(blob);
            rt.persist_state().unwrap();
        }
        assert_eq!(rt.encrypted_base_snapshots().len(), SYNC_SNAPSHOT_LIMIT);

        // Reload from disk and verify v2..=v6 decrypt cleanly under old_key.
        let mut reopened = SyncRuntime::new(cp_dir.clone());
        let old_key_reopened = reopened.unlock_master_key("old-secret-pass").unwrap();
        assert_eq!(reopened.encrypted_base_snapshots().len(), SYNC_SNAPSHOT_LIMIT);
        for (idx, expected_v) in (2..=6u32).enumerate() {
            let snap = reopened
                .decrypt_base_snapshot(idx, &old_key_reopened)
                .unwrap()
                .expect("snapshot must exist");
            assert_eq!(snap.custom_groups, vec![format!("group-{expected_v}")]);
        }

        // Rotate master key and verify all 5 archived snapshots are re-encrypted atomically.
        let new_key = reopened
            .rotate_master_key("old-secret-pass", "new-secret-pass")
            .unwrap();
        assert_eq!(reopened.encrypted_base_snapshots().len(), SYNC_SNAPSHOT_LIMIT);
        assert!(reopened.decrypt_base_snapshot(0, &old_key_reopened).is_err());

        let after_restart = SyncRuntime::new(cp_dir);
        assert_eq!(after_restart.encrypted_base_snapshots().len(), SYNC_SNAPSHOT_LIMIT);
        for (idx, expected_v) in (2..=6u32).enumerate() {
            let snap = after_restart
                .decrypt_base_snapshot(idx, &new_key)
                .unwrap()
                .expect("rotated snapshot must decrypt with new key");
            assert_eq!(snap.custom_groups, vec![format!("group-{expected_v}")]);
        }
    }

    #[test]
    fn live_webdav_build_provider_routes_no_etag_server_to_replacing_fallback() {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let crypto = WebCryptoCompatibleCrypto;
            let mut seed_payload = SyncPayload::default();
            seed_payload.custom_groups.push("v1-no-etag".into());
            let v1_file = crypto
                .encrypt_payload_with_password(
                    &seed_payload,
                    "live-pass",
                    EncryptMeta {
                        version: 1,
                        updated_at: 1_700_000_000_000,
                        device_id: "dev-a".into(),
                        device_name: None,
                        app_version: "1.0.0".into(),
                        sync_schema_version: None,
                    },
                )
                .unwrap();
            let v2_file = crypto
                .encrypt_payload_with_password(
                    &seed_payload,
                    "live-pass",
                    EncryptMeta {
                        version: 2,
                        updated_at: 1_700_000_001_000,
                        device_id: "dev-a".into(),
                        device_name: None,
                        app_version: "1.0.0".into(),
                        sync_schema_version: None,
                    },
                )
                .unwrap();

            let files = Arc::new(parking_lot::Mutex::new(HashMap::<String, Vec<u8>>::from([(
                "/dav/vault.json".into(),
                serde_json::to_vec(&v1_file).unwrap(),
            )])));
            let move_seen = Arc::new(AtomicBool::new(false));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let files_srv = files.clone();
            let move_srv = move_seen.clone();
            let server = tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else { break };
                    let files_srv = files_srv.clone();
                    let move_srv = move_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let header_end;
                        loop {
                            let Ok(n) = stream.read(&mut tmp).await else { return };
                            if n == 0 { return; }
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
                            let Ok(n) = stream.read(&mut tmp).await else { return };
                            if n == 0 { break; }
                            body.extend_from_slice(&tmp[..n]);
                        }
                        body.truncate(content_len);

                        let (status, resp_body) = {
                            let mut map = files_srv.lock();
                            match method.as_str() {
                                "GET" => match map.get(&path) {
                                    Some(b) => (200, b.clone()),
                                    None => (404, vec![]),
                                },
                                "PUT" => {
                                    map.insert(path, body);
                                    (201, vec![])
                                }
                                "MOVE" => {
                                    let dest = headers.get("destination").unwrap();
                                    let dest_path = url::Url::parse(dest).unwrap().path().to_string();
                                    if let Some(data) = map.remove(&path) {
                                        map.insert(dest_path, data);
                                        move_srv.store(true, Ordering::SeqCst);
                                        (204, vec![])
                                    } else {
                                        (404, vec![])
                                    }
                                }
                                "DELETE" => {
                                    map.remove(&path);
                                    (204, vec![])
                                }
                                _ => (405, vec![]),
                            }
                        };
                        let resp = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            resp_body.len()
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                        let _ = stream.write_all(&resp_body).await;
                    });
                }
            });

            let cfg = SyncProviderConfig::WebDav {
                base_url: format!("http://{addr}"),
                remote_path: "dav/vault.json".into(),
                username: None,
                password: None,
                token: None,
                digest: false,
                bearer_scope: None,
                allow_insecure: false,
            };
            let provider = SyncRuntime::build_provider(&cfg).unwrap();
            let (pulled, condition) = provider.pull_for_write().await.unwrap();
            assert_eq!(pulled.unwrap().meta.version, 1);
            assert!(condition.is_some());
            let wire = domain_to_transport_synced(&v2_file);
            provider
                .push_checked(&wire, condition.as_ref())
                .await
                .unwrap();
            assert!(move_seen.load(Ordering::SeqCst));
            let saved: netcatty_domain::models::SyncedFile =
                serde_json::from_slice(&files.lock()["/dav/vault.json"]).unwrap();
            assert_eq!(saved.meta.version, 2);
            server.abort();
        });
    }
}
