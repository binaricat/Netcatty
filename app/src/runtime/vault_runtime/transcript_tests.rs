use super::*;

#[test]
fn history_shares_one_transcript_across_snapshots_and_replay() {
    let dir = tempfile::tempdir().unwrap();
    let raw = "prompt\r\n\x1b[32m中文\x1b[0m\r\n".repeat(16_384);
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let row = serde_json::json!({
        "id": "record", "hostId": "h", "hostLabel": "H", "hostname": "example.invalid",
        "username": "u", "protocol": "ssh", "startTime": 10, "localUsername": "local",
        "localHostname": "mac", "saved": false, "terminalData": raw, "endTime": 0
    });
    vault
        .record_connection_log(serde_json::from_value(row).unwrap())
        .unwrap();
    let disk: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("vault.json")).unwrap()).unwrap();
    assert!(
        disk["connectionLogs"][0].get("terminalData").is_none(),
        "terminalData must be externalized out of vault.json"
    );
    assert_eq!(disk["connectionLogs"][0]["gpuiTerminalDataBlob"], true);
    let blob_path = secret_seal::log_blob_path(dir.path(), "record");
    assert!(blob_path.is_file(), "replay blob must exist in side store");

    let mut vault = vault.reopen().unwrap();
    let list = vault.to_ui_subpages().logs;
    let replay = list.logs[0].clone();
    assert_eq!(vault.snapshot.connection_logs[0].end_time, Some(0));
    assert_eq!(replay.end_time, None);
    let text = vault.snapshot.connection_logs[0]
        .terminal_data
        .as_ref()
        .unwrap();
    assert_eq!(text.as_ref(), raw);
    let saved = vault.last_saved.lock();
    let baseline = saved.connection_logs[0].terminal_data.as_ref().unwrap();
    assert!(Arc::ptr_eq(text, baseline));
    assert!(Arc::ptr_eq(text, &replay.transcript));
    drop(saved);

    let mut other = vault.reopen().unwrap();
    other.create_group("Peer").unwrap();
    vault.set_log_saved("record", true).unwrap();
    let reopened = vault.reopen().unwrap();
    assert!(reopened.payload().custom_groups.iter().any(|s| s == "Peer"));
    assert!(reopened.snapshot.connection_logs[0].saved);
    assert_eq!(
        reopened.snapshot.connection_logs[0]
            .terminal_data
            .as_deref(),
        Some(raw.as_str())
    );
    vault.delete_connection_log("record").unwrap();
    assert!(vault.reopen().unwrap().snapshot.connection_logs.is_empty());
    assert!(!blob_path.exists(), "deleting connection log must prune sidecar blob");
    assert_eq!(&*replay.transcript, raw);
}

#[test]
fn replay_blob_side_store_recovers_from_corrupt_or_missing_blob_and_reads_legacy_inline() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let row: ConnectionLog = serde_json::from_value(serde_json::json!({
        "id": "corrupt-test", "hostId": "h", "hostLabel": "H", "hostname": "example.invalid",
        "username": "u", "protocol": "ssh", "startTime": 10, "localUsername": "local",
        "localHostname": "mac", "saved": true, "terminalData": "hello replay"
    }))
    .unwrap();
    vault.record_connection_log(row).unwrap();
    let blob_path = secret_seal::log_blob_path(dir.path(), "corrupt-test");
    assert!(blob_path.is_file());

    // Corrupt blob with invalid UTF-8 -> reopen must NOT fail and recovers as None.
    fs::write(&blob_path, [0xffu8, 0xfe, 0xfd]).unwrap();
    let recovered = vault.reopen().unwrap();
    assert_eq!(recovered.snapshot.connection_logs.len(), 1);
    assert!(recovered.snapshot.connection_logs[0].terminal_data.is_none());

    // Missing blob -> reopen must NOT fail and recovers as None.
    fs::remove_file(&blob_path).unwrap();
    let missing = vault.reopen().unwrap();
    assert_eq!(missing.snapshot.connection_logs.len(), 1);
    assert!(missing.snapshot.connection_logs[0].terminal_data.is_none());
}

#[test]
fn terminal_history_retains_saved_and_recorded_rows_and_releases_old_transcripts() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let make = |n: i64| -> ConnectionLog {
        serde_json::from_value(serde_json::json!({
            "id":n.to_string(),"hostId":"h","hostLabel":"H","hostname":"example.invalid",
            "username":"u","protocol":"ssh","startTime":n,"endTime":n+1,"localUsername":"u",
            "localHostname":"local","saved":false,"terminalData":format!("transcript-{n}")
        }))
        .unwrap()
    };
    vault.snapshot.connection_logs = (0..502).map(make).collect();
    vault.snapshot.connection_logs[1].recording_id = Some("keep-video".into());
    vault.save().unwrap();
    // A concurrent window protects the oldest record after the first window opened.
    vault.reopen().unwrap().set_log_saved("0", true).unwrap();
    vault.record_connection_log(make(502)).unwrap();
    let rows = vault.history_rows();
    assert_eq!(rows.len(), 502);
    assert!(rows
        .iter()
        .any(|r| r.id == "0" && r.starred && &*r.transcript == "transcript-0"));
    assert!(rows.iter().any(|r| r.id == "1"));
    assert!(!rows.iter().any(|r| r.id == "2"));
    assert_eq!(
        rows.iter()
            .filter(|r| !r.starred && !r.transcript.is_empty())
            .count(),
        50
    );
    let old = Arc::downgrade(&rows.iter().find(|r| r.id == "453").unwrap().transcript);
    drop(rows);
    vault.record_connection_log(make(503)).unwrap();
    assert!(old.upgrade().is_none());
    let reopened = vault.reopen().unwrap();
    let rows = reopened.history_rows();
    assert_eq!(rows.len(), 502);
    assert_eq!(rows[0].id, "503");
    assert!(rows
        .iter()
        .find(|r| r.id == "453")
        .unwrap()
        .transcript
        .is_empty());
    assert_eq!(
        &*rows.iter().find(|r| r.id == "454").unwrap().transcript,
        "transcript-454"
    );
    assert!(rows
        .iter()
        .any(|r| r.id == "0" && r.starred && &*r.transcript == "transcript-0"));
    assert!(reopened
        .snapshot
        .connection_logs
        .iter()
        .any(|r| r.recording_id.as_deref() == Some("keep-video")));
}

#[test]
fn history_replay_edits_and_deletions_use_latest_rows_across_windows() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let make = |id: &str| {
        serde_json::from_value(serde_json::json!({
            "id":id, "hostId":"h", "hostLabel":"H", "hostname":"example.invalid",
            "username":"u", "protocol":"ssh", "startTime":10, "localUsername":"local",
            "localHostname":"mac", "saved":false, "terminalData":"hello"
        })).unwrap()
    };
    vault.record_connection_log(make("first")).unwrap();
    let mut peer = vault.reopen().unwrap();
    peer.set_log_saved("first", true).unwrap();
    peer.record_connection_log(make("second")).unwrap();
    vault.save_log_appearance("first", Some("new".into()), Some(15.)).unwrap();
    assert_eq!(vault.history_rows().len(), 2);
    let latest = vault.reopen().unwrap();
    let first = latest.snapshot.connection_logs.iter().find(|l| l.id == "first").unwrap();
    assert!(first.saved);
    assert_eq!(first.font_size, Some(15.));
    assert_eq!(first.theme_id.as_deref(), Some("new"));
    peer.record_connection_log(make("third")).unwrap();
    vault.delete_connection_log("first").unwrap();
    assert_eq!(vault.history_rows().len(), 2);
    assert!(peer.save_log_appearance("first", None, None).is_err());
    peer.delete_connection_log("first").unwrap();
    let rows = peer.reopen().unwrap().history_rows();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|l| l.id != "first"));
}
