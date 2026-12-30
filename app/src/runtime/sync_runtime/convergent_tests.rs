use super::*;
use netcatty_domain::crypto::CryptoService;
use tempfile::tempdir;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downgrade_verifies_gist_and_webdav_preserves_paused_edits_and_local_attachments() {
    let dir = tempdir().unwrap();
    let (gist, gist_body) = super::super::tests::spawn_mock_gist_server().await;
    let (dav, dav_body) = super::super::tests::spawn_mock_gist_server().await;
    let providers = vec![
        SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture".into(),
            gist_id: Some("gist-mock-1".into()),
            filename: None,
            api_base: Some(gist),
        })
        .unwrap(),
        SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
            base_url: dav,
            remote_path: "dav/vault".into(),
            username: None,
            password: None,
            token: None,
            digest: false,
            bearer_scope: None,
            allow_insecure: false,
        })
        .unwrap(),
    ];
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pass = "vault sync fixture";
    let key = rt.unlock_master_key(pass).unwrap();
    rt.include_chat_history = true;
    let local = SyncPayload {
        custom_groups: vec!["office".into()],
        ai_sessions: Some(vec![
            serde_json::json!({"id":"chat","title":"sample","createdAt":1,"updatedAt":2,"scope":{"type":"global"},"agentId":"catty","messages":[{"id":"m","role":"user","timestamp":2,"content":"file","attachments":[{"filename":"notes.txt","mediaType":"text/plain","base64Data":"Y2F0","filePath":"/private/local-only"}]}]}),
        ]),
        ..Default::default()
    };
    vault.replace_payload(local).unwrap();
    let plan = rt
        .prepare_migration(&providers, &vault.cloud_payload().unwrap(), pass, &key)
        .await
        .unwrap();
    assert_eq!(plan.plan.preview.providers.len(), 2);
    rt.initialize_replica(&plan, &mut vault, &key).unwrap();
    let published = rt
        .sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    assert_eq!(published.len(), 2);
    for provider in &providers {
        let remote =
            transport_to_domain_synced(&provider.pull_verified().await.unwrap().unwrap());
        assert_eq!(remote.meta.sync_schema_version, Some(2));
        let cloud = rt
            .crypto
            .decrypt_cloud_document(&remote, pass)
            .unwrap()
            .to_string();
        assert!(cloud.contains("notes.txt"));
        assert!(!cloud.contains("/private/local-only"));
        assert!(!cloud.contains("Y2F0"));
    }
    assert!(
        serde_json::to_string(&vault.cloud_payload().unwrap())
            .unwrap()
            .contains("/private/local-only")
    );
    rt.pause_replica(&key, true).unwrap();
    let mut newer = vault.cloud_payload().unwrap();
    newer.custom_groups.push("paused-work".into());
    vault.replace_payload(newer).unwrap();
    let original = dav_body.lock().replace("bad provider file".into()).unwrap();
    let untouched = gist_body.lock().clone();
    assert!(
        rt.downgrade_replica(&providers, &mut vault, pass, &key)
            .await
            .is_err()
    );
    assert_eq!(*gist_body.lock(), untouched);
    assert_eq!(rt.replica_status(&key).unwrap(), (true, false));
    *dav_body.lock() = Some(original);
    let downgraded = rt
        .downgrade_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    assert_eq!(downgraded.len(), 2);
    assert_eq!(rt.replica_status(&key).unwrap(), (false, false));
    for provider in &providers {
        let file =
            transport_to_domain_synced(&provider.pull_verified().await.unwrap().unwrap());
        let doc = rt.crypto.decrypt_cloud_document(&file, pass).unwrap();
        assert!(file.meta.sync_schema_version.is_none());
        assert!(doc.get("convergentSync").is_none());
        assert_eq!(
            doc["customGroups"],
            serde_json::json!(["office", "paused-work"])
        );
    }
    let mut restart = SyncRuntime::new(dir.path().join("checkpoints"));
    let key = restart.unlock_master_key(pass).unwrap();
    assert_eq!(restart.replica_status(&key).unwrap(), (false, false));
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_devices_preview_publish_reopen_and_verify_each_others_independent_edits() {
    let root = tempdir().unwrap();
    let (url, stored) = super::super::tests::spawn_mock_gist_server().await;
    let service = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(url),
    })
    .unwrap();
    let providers = vec![service.clone()];
    let mut a = SyncRuntime::new(root.path().join("a/checkpoints"));
    let mut va = VaultRuntime::open_in_dir(root.path().join("a"), true).unwrap();
    let mut b = SyncRuntime::new(root.path().join("b/checkpoints"));
    let mut vb = VaultRuntime::open_in_dir(root.path().join("b"), true).unwrap();
    let password = "experiment key";
    let ka = a.unlock_master_key(password).unwrap();
    let kb = b.unlock_master_key(password).unwrap();
    let contents = SyncPayload {
        custom_groups: vec!["private-seed".into()],
        ..Default::default()
    };
    va.replace_payload(contents.clone()).unwrap();
    vb.replace_payload(Default::default()).unwrap();
    let first = a
        .prepare_migration(&providers, &va.cloud_payload().unwrap(), password, &ka)
        .await
        .unwrap();
    assert!(first.plan.preview.can_initialize);
    assert!(stored.lock().is_none());
    let mut changed = contents.clone();
    changed.custom_groups.push("new".into());
    va.replace_payload(changed).unwrap();
    assert!(a.initialize_replica(&first, &mut va, &ka).is_err());
    assert!(!a.replica_status(&ka).unwrap().0);
    va.replace_payload(contents).unwrap();
    a.initialize_replica(&first, &mut va, &ka).unwrap();
    let version = a
        .sync_replica(&providers, &mut va, password, &ka)
        .await
        .unwrap();
    assert_eq!(version[0].version, 1);
    let received = service.pull().await.unwrap().unwrap();
    assert_eq!(received.meta.sync_schema_version, Some(2));
    let original = transport_to_domain_synced(&received);
    let doc = a
        .crypto
        .decrypt_cloud_document(&original, password)
        .unwrap();
    assert_eq!(doc["customGroups"], serde_json::json!(["private-seed"]));
    assert!(!stored.lock().as_ref().unwrap().contains("private-seed"));
    assert!(
        !std::fs::read_to_string(SyncRuntime::state_file_path(&a.state.checkpoints_dir))
            .unwrap()
            .contains("private-seed")
    );
    let latest = stored.lock().clone();
    let adopt = b
        .prepare_migration(&providers, &vb.cloud_payload().unwrap(), password, &kb)
        .await
        .unwrap();
    assert!(adopt.plan.preview.can_initialize);
    b.initialize_replica(&adopt, &mut vb, &kb).unwrap();
    b.sync_replica(&providers, &mut vb, password, &kb)
        .await
        .unwrap();
    assert_eq!(
        stored.lock().as_ref(),
        latest.as_ref(),
        "adoption must not create a cloud revision"
    );
    assert_eq!(
        vb.cloud_payload().unwrap().custom_groups,
        ["private-seed"]
    );
    let mut left = va.cloud_payload().unwrap();
    left.custom_groups.push("west".into());
    va.replace_payload(left).unwrap();
    let mut right = vb.cloud_payload().unwrap();
    right.note_groups.push("east".into());
    vb.replace_payload(right).unwrap();
    a.sync_replica(&providers, &mut va, password, &ka)
        .await
        .unwrap();
    b.sync_replica(&providers, &mut vb, password, &kb)
        .await
        .unwrap();
    let latest = stored.lock().clone();
    let mut reopened = SyncRuntime::new(root.path().join("a/checkpoints"));
    let ka = reopened.unlock_master_key(password).unwrap();
    reopened
        .sync_replica(&providers, &mut va, password, &ka)
        .await
        .unwrap();
    let converged = va.cloud_payload().unwrap();
    assert_eq!(converged.custom_groups, ["private-seed", "west"]);
    assert_eq!(converged.note_groups, ["east"]);
    assert_eq!(stored.lock().as_ref(), latest.as_ref());
    reopened.pause_replica(&ka, true).unwrap();
    assert!(
        reopened
            .sync_replica(&providers, &mut va, password, &ka)
            .await
            .is_err()
    );
    reopened.pause_replica(&ka, false).unwrap();
    *stored.lock() = Some("damaged cloud file".into());
    assert!(
        reopened
            .sync_replica(&providers, &mut va, password, &ka)
            .await
            .is_err()
    );
    assert_eq!(va.cloud_payload().unwrap(), converged);
    assert_eq!(stored.lock().as_deref(), Some("damaged cloud file"));
    let new_key = reopened
        .rotate_master_key(password, "revised secret")
        .unwrap();
    assert_eq!(reopened.replica_status(&new_key).unwrap(), (true, true));
    assert!(reopened.replica_status(&ka).is_err());
    assert_ne!(
        reopened.crypto.verification_hash(&ka),
        reopened.crypto.verification_hash(&new_key)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_reset_downloads_replica_without_exporting_deletions() {
    let dir = tempdir().unwrap();
    let (gist, body) = super::super::tests::spawn_mock_gist_server().await;
    let providers = vec![
        SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
            token: "fixture".into(),
            gist_id: Some("gist-mock-1".into()),
            filename: None,
            api_base: Some(gist),
        })
        .unwrap(),
    ];
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pass = "fixture";
    let key = rt.unlock_master_key(pass).unwrap();
    vault
        .replace_payload(SyncPayload {
            custom_groups: vec!["preserved".into()],
            ..Default::default()
        })
        .unwrap();
    let plan = rt
        .prepare_migration(&providers, &vault.cloud_payload().unwrap(), pass, &key)
        .await
        .unwrap();
    rt.initialize_replica(&plan, &mut vault, &key).unwrap();
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    let remote = body.lock().clone();
    rt.clear_local_vault(&mut vault).unwrap();
    assert!(vault.reopen().unwrap().payload().custom_groups.is_empty());
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let key = rt.unlock_master_key(pass).unwrap();
    assert!(rt.replica_status(&key).unwrap().0);
    vault
        .replace_payload(SyncPayload {
            note_groups: vec!["post-reset".into()],
            ..Default::default()
        })
        .unwrap();
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    assert_eq!(remote, *body.lock());
    assert_eq!(
        vault.reopen().unwrap().payload().custom_groups,
        ["preserved"]
    );
    assert_eq!(
        vault.reopen().unwrap().payload().note_groups,
        ["post-reset"]
    );
    assert!(rt.awaiting_download.is_none());
}

#[test]
fn chat_shrink_checks_final_merge_against_every_cycle_baseline() {
    let dir = tempdir().unwrap();
    let mut runtime = SyncRuntime::new(dir.path().join("checkpoints"));
    runtime.include_chat_history = true;
    let state = netcatty_domain::convergent_sync::state::create_convergent_sync_state();
    let payload = |count| runtime.migration_local(&chat_fixture(count)).unwrap();
    let mut records = Records::default();
    records.providers.insert(
        "first".into(),
        Observation {
            payload: payload(3),
            state: Some(state.clone()),
        },
    );
    let local = payload(0);
    let copy = |n| {
        Some(CloudCopy {
            version: 1,
            state: state.clone(),
            document: payload(n),
            modern: true,
        })
    };
    let merge = |copies: &[_], strategy| {
        runtime.shared_document(&state, &local, copies, &records, strategy)
    };
    // Even a temporarily empty provider can have a trusted baseline.
    let missing = [("first".into(), None)];
    assert!(matches!(
        merge(&missing, CloudSyncStrategy::SmartMerge),
        Err(DomainError::SyncBlocked(_))
    ));
    assert!(merge(&missing, CloudSyncStrategy::PreferCloud).is_ok());
    assert!(merge(&missing, CloudSyncStrategy::SmartMergePreserve).is_ok());

    // The next provider can replenish chats missing from the first.
    let restored = [("first".into(), copy(0)), ("second".into(), copy(3))];
    let result = merge(&restored, CloudSyncStrategy::SmartMerge).unwrap();
    assert_eq!(result["aiSessions"].as_array().unwrap().len(), 3);
    assert!(matches!(
        merge(&restored, CloudSyncStrategy::PreferLocal),
        Err(DomainError::SyncBlocked(_))
    ));
}

fn chat_fixture(count: usize) -> SyncPayload {
    let sessions = (0..count)
        .map(|i| {
            serde_json::json!({
                "id": format!("session-{i}"), "title":"sample", "createdAt":1, "updatedAt":2,
                "scope":{"type":"global"}, "agentId":"catty", "messages":[]
            })
        })
        .collect();
    SyncPayload {
        ai_sessions: Some(sessions),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_shrink_cannot_recreate_missing_webdav_with_empty_history() {
    let dir = tempdir().unwrap();
    let (base_url, body) = super::super::tests::spawn_mock_gist_server().await;
    let providers = vec![SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url,
        remote_path: "dav/vault".into(),
        username: None,
        password: None,
        token: None,
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap()];
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    rt.include_chat_history = true;
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pass = "fixture";
    let key = rt.unlock_master_key(pass).unwrap();
    vault.replace_payload(chat_fixture(3)).unwrap();
    let plan = rt
        .prepare_migration(&providers, &vault.cloud_payload().unwrap(), pass, &key)
        .await
        .unwrap();
    rt.initialize_replica(&plan, &mut vault, &key).unwrap();
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    let saved = body.lock().take().unwrap();
    vault.replace_payload(chat_fixture(0)).unwrap();
    for _ in 0..2 {
        let result = rt
            .sync_replica_with_strategy(
                &providers,
                &mut vault,
                pass,
                &key,
                CloudSyncStrategy::SmartMerge,
            )
            .await;
        assert!(
            matches!(result, Err(DomainError::SyncBlocked(ref message)) if message.contains("chat sessions"))
        );
        assert!(body.lock().is_none());
    }
    let missing_review = rt.replica_review.clone().unwrap();
    assert!(missing_review.finding.lost == 3 && !missing_review.finding.via_remote);
    *body.lock() = Some(saved.clone());
    // The same number of chats would be removed, but the cloud file changed.
    assert!(rt
        .sync_replica_reviewed(
            &providers,
            &mut vault,
            pass,
            &key,
            CloudSyncStrategy::SmartMerge,
            Some(missing_review.clone()),
        )
        .await
        .is_err());
    assert!(rt
        .replica_review
        .as_ref()
        .is_some_and(|r| r != &missing_review));
    assert_eq!(*body.lock(), Some(saved.clone()));
    let stale = rt.replica_review.clone().unwrap();
    let mut edited = chat_fixture(0);
    edited.custom_groups.push("new local group".into());
    vault.replace_payload(edited).unwrap();
    assert!(rt
        .sync_replica_reviewed(
            &providers,
            &mut vault,
            pass,
            &key,
            CloudSyncStrategy::SmartMerge,
            Some(stale.clone()),
        )
        .await
        .is_err());
    assert!(rt.replica_review.as_ref().is_some_and(|r| r != &stale));
    assert_eq!(*body.lock(), Some(saved));
    rt.sync_replica_with_strategy(
        &providers,
        &mut vault,
        pass,
        &key,
        CloudSyncStrategy::PreferCloud,
    )
    .await
    .unwrap();
    assert_eq!(vault.cloud_payload().unwrap().ai_sessions.unwrap().len(), 3);
    assert!(rt.replica_review.is_none());

    let mut both = chat_fixture(3);
    both.custom_groups = vec!["a".into(), "b".into(), "c".into()];
    vault.replace_payload(both).unwrap();
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    let full = body.lock().clone().unwrap();
    vault.replace_payload(chat_fixture(0)).unwrap();
    assert!(rt
        .sync_replica(&providers, &mut vault, pass, &key)
        .await
        .is_err());
    let groups = rt.replica_review.clone().unwrap();
    use netcatty_domain::models::CloudSyncPayloadEntityKey;
    assert_eq!(
        groups.finding.entity_type,
        Some(CloudSyncPayloadEntityKey::CustomGroups)
    );
    assert!(rt
        .sync_replica_reviewed(
            &providers,
            &mut vault,
            pass,
            &key,
            groups.strategy,
            Some(groups)
        )
        .await
        .is_err());
    let chats = rt.replica_review.clone().unwrap();
    assert_eq!(
        chats.finding.entity_type,
        Some(CloudSyncPayloadEntityKey::AiSessions)
    );
    assert_eq!(*body.lock(), Some(full.clone()));
    rt.sync_replica_reviewed(
        &providers,
        &mut vault,
        pass,
        &key,
        chats.strategy,
        Some(chats),
    )
    .await
    .unwrap();
    assert!(rt.replica_review.is_none());
    assert_ne!(*body.lock(), Some(full));
    let after = vault.cloud_payload().unwrap();
    assert!(after.custom_groups.is_empty());
    assert!(after.ai_sessions.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opted_out_chat_only_convergence_does_not_rewrite_vault_or_checkpoint() {
    let root = tempdir().unwrap();
    let (url, stored) = super::super::tests::spawn_mock_gist_server().await;
    let service = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(url),
    })
    .unwrap();
    let providers = vec![service.clone()];
    let mut a = SyncRuntime::new(root.path().join("a/checkpoints"));
    let mut va = VaultRuntime::open_in_dir(root.path().join("a"), true).unwrap();
    let mut b = SyncRuntime::new(root.path().join("b/checkpoints"));
    let mut vb = VaultRuntime::open_in_dir(root.path().join("b"), true).unwrap();
    let pass = "fixture chat sync";
    let ka = a.unlock_master_key(pass).unwrap();
    let kb = b.unlock_master_key(pass).unwrap();
    a.include_chat_history = true;
    b.include_chat_history = false;
    let mut remote_seed = chat_fixture(1);
    remote_seed.custom_groups = vec!["shared vault".into()];
    va.replace_payload(remote_seed.clone()).unwrap();
    let mut private_local = remote_seed.clone();
    private_local.ai_sessions.as_mut().unwrap()[0]["id"] = "private-only".into();
    vb.replace_payload(private_local).unwrap();

    let first = a.prepare_migration(&providers, &va.cloud_payload().unwrap(), pass, &ka).await.unwrap();
    a.initialize_replica(&first, &mut va, &ka).unwrap();
    a.sync_replica(&providers, &mut va, pass, &ka).await.unwrap();
    let adopt = b.prepare_migration(&providers, &vb.cloud_payload().unwrap(), pass, &kb).await.unwrap();
    b.initialize_replica(&adopt, &mut vb, &kb).unwrap();
    b.sync_replica(&providers, &mut vb, pass, &kb).await.unwrap();

    // Snapshot protective checkpoint files, the actual local vault bytes and
    // modification time, not just an in-memory payload comparison.
    let checkpoints = || {
        std::fs::read_dir(root.path().join("b/checkpoints")).unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("checkpoint-"))
            .map(|entry| (entry.file_name(), std::fs::read(entry.path()).unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let local_file = root.path().join("b/vault.json");
    let local_snapshot = || (
        std::fs::read(&local_file).unwrap(),
        std::fs::metadata(&local_file).unwrap().modified().unwrap(),
    );
    let before_local = local_snapshot();
    let before_checkpoint = checkpoints();
    let state_file = SyncRuntime::state_file_path(&root.path().join("b/checkpoints"));
    let state_snapshot = || (
        std::fs::read(&state_file).unwrap(),
        std::fs::metadata(&state_file).unwrap().modified().unwrap(),
    );
    let before_state = state_snapshot();
    let local_chats = vb.cloud_payload().unwrap().ai_sessions;
    assert_eq!(local_chats.as_ref().unwrap()[0]["id"], "private-only");
    let mut edited = va.cloud_payload().unwrap();
    edited.ai_sessions.as_mut().unwrap()[0]["title"] = "remote-only edit".into();
    edited.ai_sessions.as_mut().unwrap()[0]["updatedAt"] = 99.into();
    va.replace_payload(edited).unwrap();
    a.sync_replica(&providers, &mut va, pass, &ka).await.unwrap();
    let remote_wire = stored.lock().clone();
    let remote = transport_to_domain_synced(&service.pull().await.unwrap().unwrap());
    let remote_doc = b.crypto.decrypt_cloud_document(&remote, pass).unwrap();
    assert_eq!(remote_doc["aiSessions"][0]["title"], "remote-only edit");
    let mut verified_state = None;
    for _ in 0..3 {
        let verified = b.sync_replica(&providers, &mut vb, pass, &kb).await.unwrap();
        assert_eq!(verified[0].version, remote.meta.version);
        assert!(!verified[0].local_applied);
        assert!(verified[0].resource_id.is_none());
        assert_eq!(*stored.lock(), remote_wire, "opted-out peer must not rewrite cloud chat");
        assert_eq!(vb.cloud_payload().unwrap().ai_sessions, local_chats);
        assert_eq!(checkpoints(), before_checkpoint, "idle convergence must not create a recovery checkpoint");
        assert_eq!(local_snapshot(), before_local, "idle convergence must not rewrite the local vault");
        let current_state = state_snapshot();
        if let Some(saved) = verified_state.as_ref() {
            assert_eq!(&current_state, saved, "stable verified replica must not rewrite encrypted sync state");
        } else {
            // The first chat-only revision must still be recorded durably.
            assert_ne!(current_state.0, before_state.0);
            assert_eq!(b.state().local_version, remote.meta.version);
            verified_state = Some(current_state);
        }
    }

    // A genuine remote vault change still has to apply with protection.
    let mut edited = va.cloud_payload().unwrap();
    edited.custom_groups.push("new shared group".into());
    va.replace_payload(edited).unwrap();
    a.sync_replica(&providers, &mut va, pass, &ka).await.unwrap();
    let changed_wire = stored.lock().clone();
    // Compare the exact cloud chats immediately before this opted-out peer
    // contributes its own edit, not the previous opted-in device revision.
    let changed_remote = transport_to_domain_synced(&service.pull().await.unwrap().unwrap());
    let changed_doc = b.crypto.decrypt_cloud_document(&changed_remote, pass).unwrap();
    assert_eq!(changed_doc["aiSessions"][0]["title"], "remote-only edit");
    let verified = b.sync_replica(&providers, &mut vb, pass, &kb).await.unwrap();
    assert!(verified[0].local_applied);
    assert_eq!(*stored.lock(), changed_wire);
    assert!(vb.cloud_payload().unwrap().custom_groups.contains(&"new shared group".into()));
    assert_eq!(vb.cloud_payload().unwrap().ai_sessions, local_chats);
    assert_eq!(checkpoints().len(), before_checkpoint.len() + 1);
    assert_ne!(local_snapshot().0, before_local.0);
    assert_ne!(state_snapshot().0, verified_state.unwrap().0);

    // A local-only edit should still upload even though there is no local apply.
    // Keeping the two signals separate lets automatic sync complete rather
    // than retrying the same edit or reloading all vault views.
    let mut local_edit = vb.cloud_payload().unwrap();
    local_edit.custom_groups.push("edit from opted-out peer".into());
    vb.replace_payload(local_edit).unwrap();
    let before_push = local_snapshot();
    let before_push_cp = checkpoints();
    let uploaded = b.sync_replica(&providers, &mut vb, pass, &kb).await.unwrap();
    assert!(uploaded[0].resource_id.is_some());
    assert!(!uploaded[0].local_applied);
    assert_eq!(checkpoints(), before_push_cp);
    assert_eq!(local_snapshot(), before_push);
    let remote = transport_to_domain_synced(&service.pull().await.unwrap().unwrap());
    let doc = b.crypto.decrypt_cloud_document(&remote, pass).unwrap();
    assert!(doc["customGroups"].as_array().unwrap().iter().any(|v| v == "edit from opted-out peer"));
    assert_eq!(doc["aiSessions"], changed_doc["aiSessions"]);

    // The cloud-only chat was observed, never downloaded. Joining with a
    // different local chat must keep both, even after an opted-out upload.
    b.include_chat_history = true;
    b.sync_replica(&providers, &mut vb, pass, &kb).await.unwrap();
    let joined = vb.cloud_payload().unwrap().ai_sessions.unwrap();
    assert_eq!(joined.len(), 2);
    assert!(joined.iter().any(|row| row["id"] == "private-only"));
    assert!(joined.iter().any(|row| row["title"] == "remote-only edit"));
    a.sync_replica(&providers, &mut va, pass, &ka).await.unwrap();
    assert_eq!(va.cloud_payload().unwrap().ai_sessions.unwrap().len(), 2);
}

#[tokio::test]
async fn pending_hashes_match_upload_decisions_after_success() {
    use netcatty_domain::models::{
        Host, PortForwardRule, PortForwardStatus, PortForwardType, SyncReliabilityMeta,
    };
    use serde_json::{Map, json};

    let dir = tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let key = rt.unlock_master_key("pending-hash-legacy").unwrap();

    let mut local_extra_obj = Map::new();
    local_extra_obj.insert("second".into(), json!(2));
    local_extra_obj.insert("first".into(), json!(1));
    let mut base_extra_obj = Map::new();
    base_extra_obj.insert("first".into(), json!(1));
    base_extra_obj.insert("second".into(), json!(2));

    let mut local_settings = Map::new();
    local_settings.insert("zCustom".into(), json!({"b": 2, "a": 1}));
    local_settings.insert("aCustom".into(), json!("kept"));
    let mut base_settings = Map::new();
    base_settings.insert("aCustom".into(), json!("kept"));
    base_settings.insert("zCustom".into(), json!({"a": 1, "b": 2}));

    let chat_with_local_attachment = json!({
        "id": "chat-1",
        "title": "initial",
        "createdAt": 1,
        "updatedAt": 2,
        "scope": {"type": "global"},
        "agentId": "catty",
        "messages": [{
            "id": "m1",
            "role": "user",
            "timestamp": 2,
            "content": "hello",
            "attachments": [{"filename": "a.txt", "mediaType": "text/plain", "base64Data": "Y2F0", "filePath": "/local/only"}]
        }]
    });

    let mut local = SyncPayload {
        hosts: vec![Host {
            id: "host-1".into(),
            label: "Prod".into(),
            hostname: "10.0.0.1".into(),
            port: Some(22),
            username: "root".into(),
            last_connected_at: Some(1_700_000_000_000),
            ssh_input_compatibility: Some(true),
            ..Default::default()
        }],
        port_forwarding_rules: vec![PortForwardRule {
            id: "pf-1".into(),
            label: "Tunnel".into(),
            order: None,
            kind: PortForwardType::Local,
            local_port: 8080,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(80),
            host_id: Some("host-1".into()),
            auto_start: None,
            auto_reconnect: None,
            status: PortForwardStatus::Active,
            error: Some("transient error".into()),
            created_at: 100,
            last_used_at: Some(999_999),
            extras: BTreeMap::new(),
        }],
        ai_sessions: Some(vec![chat_with_local_attachment]),
        raw_settings_json: Some(Value::Object(local_settings)),
        synced_at: 100,
        ..Default::default()
    };
    local
        .extras
        .insert("futureMeta".into(), Value::Object(local_extra_obj));
    vault.replace_payload(local.clone()).unwrap();

    let (api_base, _) = super::super::tests::spawn_mock_gist_server().await;
    let provider = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(), gist_id: None, filename: None, api_base: Some(api_base),
    }).unwrap();
    rt.include_chat_history = false;
    let mut candidate = vault.cloud_payload_with_chats(false).unwrap();
    for (step, should_push) in [true, false, false, true].into_iter().enumerate() {
        if step == 2 {
            candidate.port_forwarding_rules[0].last_used_at = Some(123);
        } else if step == 3 {
            candidate.port_forwarding_rules[0].local_port = 8081;
        }
        vault.replace_payload(candidate.clone()).unwrap();
        let (current, previous) = rt.pending_hashes(&vault).unwrap();
        assert_eq!(previous.as_ref() != Some(&current), should_push);
        let result = rt.push_payload(provider.clone(), &candidate, &key, None, None, false).await.unwrap();
        assert_eq!(result.pushed, should_push);
        let (current, previous) = rt.pending_hashes(&vault).unwrap();
        assert_eq!(previous, Some(current));
    }
    vault.replace_payload(local.clone()).unwrap();
    let mut base = local.clone();
    base.hosts[0].last_connected_at = None;
    base.port_forwarding_rules[0].status = PortForwardStatus::Inactive;
    base.port_forwarding_rules[0].error = None;
    base.port_forwarding_rules[0].last_used_at = None;
    base.raw_settings_json = Some(Value::Object(base_settings));
    base.synced_at = 9_999;
    base.sync_meta = Some(SyncReliabilityMeta {
        schema_version: 1,
        generated_at: 9_999,
        device_id: Some("peer-device".into()),
        base_synced_at: Some(100),
        local_changed: true,
        deletions: Vec::new(),
        change_summary: Default::default(),
    });
    base.convergent_sync = Some(json!({"version": 2, "ignored": true}));
    base.extras
        .insert("futureMeta".into(), Value::Object(base_extra_obj));
    rt.state.last_synced_base = Some(base.clone());

    // Opted out of chat history: key order, host/PF transient fields, syncMeta, convergentSync all match.
    rt.include_chat_history = false;
    let (current, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_eq!(base_hash.as_deref(), Some(current.as_str()));
    let mut expected_no_chats = vault.cloud_payload().unwrap();
    expected_no_chats.ai_sessions = None;
    assert_eq!(current, canonical_payload_hash(&expected_no_chats).unwrap());

    // The direct store preserves explicit SSH choices, including true vs absent.
    base.hosts[0].ssh_input_compatibility = None;
    rt.state.last_synced_base = Some(base.clone());
    let (current, previous) = rt.pending_hashes(&vault).unwrap();
    assert_ne!(previous.unwrap(), current);
    base.hosts[0].ssh_input_compatibility = Some(true);
    rt.state.last_synced_base = Some(base);

    // Opted in to chat history: stripped chats still match and real chat edits are detected.
    rt.include_chat_history = true;
    let (current, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_eq!(base_hash.as_deref(), Some(current.as_str()));
    let mut expected_with_chats = vault.cloud_payload().unwrap();
    expected_with_chats.ai_sessions = Some(
        netcatty_domain::sync::strip_ai_session_payload_for_sync(
            expected_with_chats.ai_sessions.as_deref().unwrap_or_default(),
        ),
    );
    assert_eq!(current, canonical_payload_hash(&expected_with_chats).unwrap());

    let mut chat_edited = vault.cloud_payload().unwrap();
    chat_edited.ai_sessions.as_mut().unwrap()[0]["title"] = json!("renamed chat");
    vault.replace_payload(chat_edited).unwrap();
    let (after_chat, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_ne!(base_hash.as_deref(), Some(after_chat.as_str()));

    // Restore chats, then verify changes in unknown top-level extras are still detected.
    vault.replace_payload(local.clone()).unwrap();
    let mut extra_edited = vault.cloud_payload().unwrap();
    extra_edited
        .extras
        .insert("futureMeta".into(), json!({"first": 99, "second": 2}));
    vault.replace_payload(extra_edited).unwrap();
    let (after_extra, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_ne!(base_hash.as_deref(), Some(after_extra.as_str()));
}

#[test]
fn pending_hashes_matches_canonical_payload_hash_for_replica_snapshot_and_detects_real_edits() {
    use netcatty_domain::models::{Host, PortForwardRule, PortForwardStatus, PortForwardType};
    use serde_json::{Map, json};

    let dir = tempdir().unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let key = rt.unlock_master_key("pending-hash-replica").unwrap();
    rt.include_chat_history = true;

    let mut local_extra_obj = Map::new();
    local_extra_obj.insert("second".into(), json!(2));
    local_extra_obj.insert("first".into(), json!(1));
    let mut local_settings = Map::new();
    local_settings.insert("zCustom".into(), json!({"b": 2, "a": 1}));
    local_settings.insert("aCustom".into(), json!("kept"));

    let mut local = SyncPayload {
        hosts: vec![Host {
            id: "host-r1".into(),
            label: "Replica Host".into(),
            hostname: "10.0.0.2".into(),
            port: Some(22),
            username: "admin".into(),
            last_connected_at: Some(123_456),
            ssh_input_compatibility: Some(true),
            ..Default::default()
        }],
        port_forwarding_rules: vec![PortForwardRule {
            id: "pf-r1".into(),
            label: "Replica Tunnel".into(),
            order: None,
            kind: PortForwardType::Local,
            local_port: 9090,
            bind_address: "127.0.0.1".into(),
            remote_host: Some("127.0.0.1".into()),
            remote_port: Some(90),
            host_id: Some("host-r1".into()),
            auto_start: None,
            auto_reconnect: None,
            status: PortForwardStatus::Inactive,
            error: None,
            created_at: 200,
            last_used_at: None,
            extras: BTreeMap::new(),
        }],
        ai_sessions: Some(vec![json!({
            "id": "chat-r1",
            "title": "replica chat",
            "createdAt": 1,
            "updatedAt": 2,
            "scope": {"type": "global"},
            "agentId": "catty",
            "messages": []
        })]),
        raw_settings_json: Some(Value::Object(local_settings)),
        ..Default::default()
    };
    local
        .extras
        .insert("futureMeta".into(), Value::Object(local_extra_obj));
    vault.replace_payload(local.clone()).unwrap();

    // Build a replica snapshot with differing key order, transient host/PF fields, and convergentSync.
    let mut snapshot = rt.migration_local(&vault.cloud_payload().unwrap()).unwrap();
    snapshot["hosts"][0]["lastConnectedAt"] = json!(999_999);
    snapshot["portForwardingRules"][0]["status"] = json!("active");
    snapshot["portForwardingRules"][0]["error"] = json!("stale runtime error");
    snapshot["portForwardingRules"][0]["lastUsedAt"] = json!(888_888);
    let mut snap_settings = Map::new();
    snap_settings.insert("aCustom".into(), json!("kept"));
    snap_settings.insert("zCustom".into(), json!({"a": 1, "b": 2}));
    snapshot["settings"] = Value::Object(snap_settings);
    let mut snap_extra = Map::new();
    snap_extra.insert("first".into(), json!(1));
    snap_extra.insert("second".into(), json!(2));
    snapshot["futureMeta"] = Value::Object(snap_extra);
    snapshot["syncedAt"] = json!(555_555);
    snapshot["convergentSync"] = json!({"version": 2, "state": {}});

    let records = Records {
        replica: Some(netcatty_domain::convergent_sync::state::create_convergent_sync_state()),
        local_snapshot: Some(snapshot),
        providers: BTreeMap::new(),
    };
    rt.write_replica_store(&records, &key).unwrap();

    let (current, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_eq!(base_hash.as_deref(), Some(current.as_str()));
    let mut expected = vault.cloud_payload().unwrap();
    expected.ai_sessions = Some(
        netcatty_domain::sync::strip_ai_session_payload_for_sync(
            expected.ai_sessions.as_deref().unwrap_or_default(),
        ),
    );
    assert_eq!(current, canonical_payload_hash(&expected).unwrap());

    // Real changes in aiSessions and extras still mark pending edits.
    let mut chat_edited = vault.cloud_payload().unwrap();
    chat_edited.ai_sessions.as_mut().unwrap()[0]["title"] = json!("edited replica chat");
    vault.replace_payload(chat_edited).unwrap();
    let (after_chat, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_ne!(base_hash.as_deref(), Some(after_chat.as_str()));

    vault.replace_payload(local).unwrap();
    let mut extra_edited = vault.cloud_payload().unwrap();
    extra_edited
        .extras
        .insert("futureMeta".into(), json!({"first": 1, "second": 3}));
    vault.replace_payload(extra_edited).unwrap();
    let (after_extra, base_hash) = rt.pending_hashes(&vault).unwrap();
    assert_ne!(base_hash.as_deref(), Some(after_extra.as_str()));
}

struct HookedProvider {
    inner: Arc<dyn CloudSyncService>,
    on_pull: SyncMutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[async_trait::async_trait]
impl CloudSyncService for HookedProvider {
    fn provider(&self) -> netcatty_transport::types::CloudProviderKind {
        self.inner.provider()
    }
    fn plugin_provider_id(&self) -> Option<&str> {
        self.inner.plugin_provider_id()
    }
    fn webdav_review_id(&self) -> Option<String> {
        self.inner.webdav_review_id()
    }
    async fn test_connection(
        &self,
    ) -> Result<ProviderAccountInfo, netcatty_transport::types::TransportError> {
        self.inner.test_connection().await
    }
    async fn pull(&self) -> Result<Option<TransportSyncedFile>, netcatty_transport::types::TransportError> {
        self.inner.pull().await
    }
    async fn pull_verified(
        &self,
    ) -> Result<Option<TransportSyncedFile>, netcatty_transport::types::TransportError> {
        self.inner.pull_verified().await
    }
    async fn pull_for_write(
        &self,
    ) -> Result<
        (Option<TransportSyncedFile>, Option<WebDavCondition>),
        netcatty_transport::types::TransportError,
    > {
        let result = self.inner.pull_for_write().await;
        if let Some(hook) = self.on_pull.lock().take() {
            hook();
        }
        result
    }
    async fn push_checked(
        &self,
        file: &TransportSyncedFile,
        condition: Option<&WebDavCondition>,
    ) -> Result<String, netcatty_transport::types::TransportError> {
        self.inner.push_checked(file, condition).await
    }
    async fn push(
        &self,
        file: &TransportSyncedFile,
    ) -> Result<String, netcatty_transport::types::TransportError> {
        self.inner.push(file).await
    }
    async fn list(
        &self,
    ) -> Result<
        Vec<netcatty_transport::types::CloudSyncObjectInfo>,
        netcatty_transport::types::TransportError,
    > {
        self.inner.list().await
    }
    async fn delete(
        &self,
        resource_id: &str,
    ) -> Result<(), netcatty_transport::types::TransportError> {
        self.inner.delete(resource_id).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_provider_sync_isolates_single_provider_storage_failure_and_preserves_fatal_errors() {
    let dir = tempdir().unwrap();
    let (gist_url, _gist_body) = super::super::tests::spawn_mock_gist_server().await;
    // Bind and immediately drop a listener to get a guaranteed-refused localhost port.
    let dead_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let healthy = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(gist_url),
    })
    .unwrap();
    let dead_dav = SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url: format!("http://127.0.0.1:{dead_port}"),
        remote_path: "dav/vault".into(),
        username: None,
        password: None,
        token: None,
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap();
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pass = "resilient sync key";
    let key = rt.unlock_master_key(pass).unwrap();
    vault
        .replace_payload(SyncPayload {
            custom_groups: vec!["healthy-group".into()],
            ..Default::default()
        })
        .unwrap();
    let single = vec![healthy.clone()];
    let plan = rt
        .prepare_migration(&single, &vault.cloud_payload().unwrap(), pass, &key)
        .await
        .unwrap();
    rt.initialize_replica(&plan, &mut vault, &key).unwrap();

    // Multi-provider sync with one dead WebDAV provider still succeeds on Gist and records the partial failure.
    let mixed = vec![healthy.clone(), dead_dav.clone()];
    let verified = rt
        .sync_replica(&mixed, &mut vault, pass, &key)
        .await
        .unwrap();
    assert_eq!(verified.len(), 1);
    assert_eq!(verified[0].id, "github");
    assert!(rt.last_failed_providers().contains_key("webdav"));
    let remote = transport_to_domain_synced(&healthy.pull_verified().await.unwrap().unwrap());
    let doc = rt.crypto.decrypt_cloud_document(&remote, pass).unwrap();
    assert_eq!(doc["customGroups"], serde_json::json!(["healthy-group"]));

    // When all providers fail with storage errors, sync must still return an error.
    let all_dead = vec![dead_dav.clone(), dead_dav];
    assert!(matches!(
        rt.sync_replica(&all_dead, &mut vault, pass, &key).await,
        Err(DomainError::Storage(_))
    ));

    // A non-storage fatal error (decryption failure) on a peer must not be silently isolated.
    let (wrong_key_url, wrong_key_body) = super::super::tests::spawn_mock_gist_server().await;
    let wrong_key = rt.crypto.derive_key("different-password", &[0x55u8; 32], 1_000).unwrap();
    let wrong_file = rt
        .crypto
        .encrypt_cloud_document(
            &serde_json::json!({"customGroups": []}),
            &wrong_key,
            EncryptMeta {
                version: 1,
                updated_at: stamp(),
                device_id: "peer".into(),
                device_name: None,
                app_version: "2.0.0".into(),
                sync_schema_version: Some(2),
            },
        )
        .unwrap();
    *wrong_key_body.lock() = Some(serde_json::to_string(&wrong_file).unwrap());
    let wrong_key_dav = SyncRuntime::build_provider(&SyncProviderConfig::WebDav {
        base_url: wrong_key_url,
        remote_path: "dav/vault".into(),
        username: None,
        password: None,
        token: None,
        digest: false,
        bearer_scope: None,
        allow_insecure: false,
    })
    .unwrap();
    let fatal_mix = vec![healthy.clone(), wrong_key_dav];
    assert!(matches!(
        rt.sync_replica(&fatal_mix, &mut vault, pass, &key).await,
        Err(DomainError::DecryptionFailed)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn active_agent_chat_writes_during_sync_live_merge_without_aborting_or_losing_messages() {
    let root = tempdir().unwrap();
    let (url, _stored) = super::super::tests::spawn_mock_gist_server().await;
    let service = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(url),
    })
    .unwrap();
    let providers = vec![service.clone()];

    let dir_a = root.path().join("a");
    let dir_b = root.path().join("b");
    let mut a = SyncRuntime::new(dir_a.join("checkpoints"));
    let mut va = VaultRuntime::open_in_dir(dir_a.clone(), true).unwrap();
    let mut b = SyncRuntime::new(dir_b.join("checkpoints"));
    let mut vb = VaultRuntime::open_in_dir(dir_b, true).unwrap();
    let pass = "live agent merge";
    let ka = a.unlock_master_key(pass).unwrap();
    let kb = b.unlock_master_key(pass).unwrap();
    a.include_chat_history = true;
    b.include_chat_history = true;

    let initial = SyncPayload {
        custom_groups: vec!["base".into()],
        ai_sessions: Some(vec![serde_json::json!({
            "id": "chat-1",
            "title": "Shared Agent",
            "createdAt": 1,
            "updatedAt": 10,
            "scope": {"type": "global"},
            "agentId": "catty",
            "messages": [{
                "id": "m1",
                "role": "user",
                "timestamp": 10,
                "content": "hello",
                "attachments": [{
                    "filename": "secret.txt",
                    "mediaType": "text/plain",
                    "base64Data": "c2VjcmV0",
                    "filePath": "/local/secret.txt"
                }]
            }]
        })]),
        ..Default::default()
    };
    va.replace_payload(initial).unwrap();
    let plan_a = a
        .prepare_migration(&providers, &va.cloud_payload().unwrap(), pass, &ka)
        .await
        .unwrap();
    a.initialize_replica(&plan_a, &mut va, &ka).unwrap();
    a.sync_replica(&providers, &mut va, pass, &ka)
        .await
        .unwrap();

    // Device B adopts and pushes a remote vault edit + remote AI message on chat-1.
    let plan_b = b
        .prepare_migration(&providers, &vb.cloud_payload().unwrap(), pass, &kb)
        .await
        .unwrap();
    b.initialize_replica(&plan_b, &mut vb, &kb).unwrap();
    b.sync_replica(&providers, &mut vb, pass, &kb)
        .await
        .unwrap();
    let mut b_edit = vb.cloud_payload().unwrap();
    b_edit.custom_groups.push("from-remote".into());
    b_edit.ai_sessions.as_mut().unwrap()[0]["updatedAt"] = serde_json::json!(20);
    b_edit.ai_sessions.as_mut().unwrap()[0]["messages"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "m-remote",
            "role": "assistant",
            "timestamp": 20,
            "content": "reply from device B"
        }));
    vb.replace_payload(b_edit).unwrap();
    b.sync_replica(&providers, &mut vb, pass, &kb)
        .await
        .unwrap();

    // Device A also has a local vault edit so this round exercises both the pre-upload
    // live-append check AND the post-upload live-chat 3-way merge on local commit.
    let mut a_local_edit = va.cloud_payload().unwrap();
    a_local_edit.custom_groups.push("from-device-a".into());
    va.replace_payload(a_local_edit).unwrap();

    // Simulate an active Agent on device A writing a new message + new session mid-sync.
    let dir_a_for_hook = dir_a.clone();
    let hooked: Arc<dyn CloudSyncService> = Arc::new(HookedProvider {
        inner: service.clone(),
        on_pull: SyncMutex::new(Some(Box::new(move || {
            let mut writer = VaultRuntime::open_in_dir(dir_a_for_hook, true).unwrap();
            let mut live = writer.cloud_payload().unwrap();
            let sessions = live.ai_sessions.as_mut().unwrap();
            sessions[0]["updatedAt"] = serde_json::json!(30);
            sessions[0]["messages"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({
                    "id": "m-live",
                    "role": "assistant",
                    "timestamp": 30,
                    "content": "streaming response on device A"
                }));
            sessions.push(serde_json::json!({
                "id": "chat-live",
                "title": "New Live Agent",
                "createdAt": 31,
                "updatedAt": 31,
                "scope": {"type": "global"},
                "agentId": "catty",
                "messages": [{
                    "id": "m-new-1",
                    "role": "user",
                    "timestamp": 31,
                    "content": "fresh prompt"
                }]
            }));
            writer.replace_payload(live).unwrap();
        }))),
    });
    let hooked_providers = vec![hooked];

    // Sync on device A must succeed instead of aborting on active Agent writes.
    let verified = a
        .sync_replica(&hooked_providers, &mut va, pass, &ka)
        .await
        .unwrap();
    assert_eq!(verified.len(), 1);
    assert!(verified[0].local_applied);

    // Device A's disk must contain remote edits, remote chat message, live Agent message,
    // new live session, AND preserved local attachment bytes/path.
    let after = va.reopen().unwrap().cloud_payload().unwrap();
    assert!(after.custom_groups.contains(&"from-device-a".into()));
    assert!(after.custom_groups.contains(&"from-remote".into()));
    let sessions = after.ai_sessions.as_ref().unwrap();
    assert_eq!(sessions.len(), 2);
    let chat1 = sessions.iter().find(|s| s["id"] == "chat-1").unwrap();
    let msg_ids: Vec<&str> = chat1["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert!(msg_ids.contains(&"m1"));
    assert!(msg_ids.contains(&"m-remote"));
    assert!(msg_ids.contains(&"m-live"));
    let att = &chat1["messages"][0]["attachments"][0];
    assert_eq!(att["base64Data"], "c2VjcmV0");
    assert_eq!(att["filePath"], "/local/secret.txt");
    assert!(sessions.iter().any(|s| s["id"] == "chat-live"));

    // Pending hashes must immediately show the newly appended live Agent messages need upload.
    let (current_hash, base_hash) = a.pending_hashes(&va).unwrap();
    assert_ne!(base_hash.as_deref(), Some(current_hash.as_str()));

    // Follow-up sync uploads the live Agent messages cleanly and converges hashes.
    a.sync_replica(&providers, &mut va, pass, &ka)
        .await
        .unwrap();
    let (current_hash, base_hash) = a.pending_hashes(&va).unwrap();
    assert_eq!(base_hash.as_deref(), Some(current_hash.as_str()));
    b.sync_replica(&providers, &mut vb, pass, &kb)
        .await
        .unwrap();
    let b_sessions = vb.cloud_payload().unwrap().ai_sessions.unwrap();
    assert_eq!(b_sessions.len(), 2);
    let b_chat1 = b_sessions.iter().find(|s| s["id"] == "chat-1").unwrap();
    assert!(b_chat1["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["id"] == "m-live"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_chat_deletion_or_non_chat_vault_edit_still_blocks_sync() {
    let dir = tempdir().unwrap();
    let (url, _stored) = super::super::tests::spawn_mock_gist_server().await;
    let service = SyncRuntime::build_provider(&SyncProviderConfig::GithubGist {
        token: "fixture".into(),
        gist_id: Some("gist-mock-1".into()),
        filename: None,
        api_base: Some(url),
    })
    .unwrap();
    let providers = vec![service.clone()];
    let mut rt = SyncRuntime::new(dir.path().join("checkpoints"));
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let pass = "concurrent safety";
    let key = rt.unlock_master_key(pass).unwrap();
    rt.include_chat_history = true;

    let mut seed = chat_fixture(2);
    seed.custom_groups.push("initial".into());
    vault.replace_payload(seed).unwrap();
    let plan = rt
        .prepare_migration(&providers, &vault.cloud_payload().unwrap(), pass, &key)
        .await
        .unwrap();
    rt.initialize_replica(&plan, &mut vault, &key).unwrap();
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();

    // Case 1: deleting a chat session mid-sync must still block upload so stale data is not pushed.
    let mut local_edit = vault.cloud_payload().unwrap();
    local_edit.custom_groups.push("trigger-push".into());
    vault.replace_payload(local_edit).unwrap();
    let root_for_delete = dir.path().to_path_buf();
    let hooked_delete: Arc<dyn CloudSyncService> = Arc::new(HookedProvider {
        inner: service.clone(),
        on_pull: SyncMutex::new(Some(Box::new(move || {
            crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(root_for_delete)
                .remove_chats(&["session-0".into()])
                .unwrap();
        }))),
    });
    assert!(matches!(
        rt.sync_replica(&vec![hooked_delete], &mut vault, pass, &key)
            .await,
        Err(DomainError::SyncBlocked(_))
    ));

    // Case 2: deleting a chat session mid-sync during a pure download-only round (no local upload)
    // must also block at local commit so the remote edit cannot resurrect the deleted chat.
    // First converge rt cleanly so rt has zero local edits before the peer pushes an update.
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    let dir_remote = tempdir().unwrap();
    let mut peer = SyncRuntime::new(dir_remote.path().join("checkpoints"));
    let mut peer_vault = VaultRuntime::open_in_dir(dir_remote.path().into(), true).unwrap();
    let peer_key = peer.unlock_master_key(pass).unwrap();
    peer.include_chat_history = true;
    let peer_plan = peer
        .prepare_migration(&providers, &peer_vault.cloud_payload().unwrap(), pass, &peer_key)
        .await
        .unwrap();
    peer.initialize_replica(&peer_plan, &mut peer_vault, &peer_key)
        .unwrap();
    peer.sync_replica(&providers, &mut peer_vault, pass, &peer_key)
        .await
        .unwrap();
    let mut remote_chat_edit = peer_vault.cloud_payload().unwrap();
    let target_session = remote_chat_edit
        .ai_sessions
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s["id"] == "session-1")
        .unwrap();
    target_session["updatedAt"] = serde_json::json!(99);
    target_session["messages"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "m-remote-edit",
            "role": "assistant",
            "timestamp": 99,
            "content": "remote reply to deleted chat"
        }));
    peer_vault.replace_payload(remote_chat_edit).unwrap();
    peer.sync_replica(&providers, &mut peer_vault, pass, &peer_key)
        .await
        .unwrap();

    let root_for_dl_delete = dir.path().to_path_buf();
    let hooked_dl_delete: Arc<dyn CloudSyncService> = Arc::new(HookedProvider {
        inner: service.clone(),
        on_pull: SyncMutex::new(Some(Box::new(move || {
            crate::runtime::vault_runtime::chat_sessions::ChatSessionStore::new(root_for_dl_delete)
                .remove_chats(&["session-1".into()])
                .unwrap();
        }))),
    });
    assert!(matches!(
        rt.sync_replica(&vec![hooked_dl_delete], &mut vault, pass, &key)
            .await,
        Err(DomainError::SyncBlocked(_))
    ));
    let after_blocked_dl = vault.reopen().unwrap().cloud_payload().unwrap();
    assert!(
        !after_blocked_dl
            .ai_sessions
            .unwrap()
            .iter()
            .any(|s| s["id"] == "session-1"),
        "deleted session-1 must not be resurrected by a blocked download-only round"
    );

    // Case 3: a concurrent non-chat vault edit mid-sync must still block local commit.
    // Re-converge cleanly so Case 3 isolates the non-chat vault change check.
    rt.sync_replica(&providers, &mut vault, pass, &key)
        .await
        .unwrap();
    let root_for_vault = dir.path().to_path_buf();
    let hooked_vault: Arc<dyn CloudSyncService> = Arc::new(HookedProvider {
        inner: service,
        on_pull: SyncMutex::new(Some(Box::new(move || {
            let mut writer = VaultRuntime::open_in_dir(root_for_vault, true).unwrap();
            let mut edited = writer.cloud_payload().unwrap();
            edited.custom_groups.push("concurrent-vault-edit".into());
            writer.replace_payload(edited).unwrap();
        }))),
    });
    assert!(matches!(
        rt.sync_replica(&vec![hooked_vault], &mut vault, pass, &key)
            .await,
        Err(DomainError::SyncBlocked(_))
    ));
}
