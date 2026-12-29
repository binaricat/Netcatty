use super::*;

#[test]
fn history_holds_only_replay_markers_and_opened_replay_survives_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let raw = "prompt\r\n\x1b[32m中文\x1b[0m\r\n".repeat(16_384);
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let row = serde_json::json!({
        "id": "record", "hostId": "h", "hostLabel": "H", "hostname": "example.invalid",
        "username": "u", "protocol": "ssh", "startTime": 10, "localUsername": "local",
        "localHostname": "mac", "saved": false, "terminalData": raw, "endTime": 0
    });
    let record: ConnectionLog = serde_json::from_value(row).unwrap();
    let input = Arc::downgrade(record.terminal_data.as_ref().unwrap());
    vault.record_connection_log(record).unwrap();
    assert!(input.upgrade().is_none(), "the completed replay is no longer resident");
    assert!(vault.snapshot.connection_logs[0].terminal_data.is_none());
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
    assert!(vault.snapshot.connection_logs[0].terminal_data.is_none());
    assert!(vault.last_saved.lock().connection_logs[0].terminal_data.is_none());
    assert!(replay.transcript.is_empty(), "gallery rows are metadata, not loaded replays");
    let text = vault.load_connection_log_terminal_data("record").unwrap();
    assert_eq!(text.as_ref(), raw);
    let original_bytes = fs::read(&blob_path).unwrap();
    let original_mtime = fs::metadata(&blob_path).unwrap().modified().unwrap();

    let mut other = vault.reopen().unwrap();
    other.create_group("Peer").unwrap();
    vault.set_log_saved("record", true).unwrap();
    let reopened = vault.reopen().unwrap();
    assert!(reopened.payload().custom_groups.iter().any(|s| s == "Peer"));
    assert!(reopened.snapshot.connection_logs[0].saved);
    assert!(reopened.snapshot.connection_logs[0].terminal_data.is_none());
    assert_eq!(reopened.load_connection_log_terminal_data("record").as_deref(), Some(raw.as_str()));
    assert_eq!(fs::read(&blob_path).unwrap(), original_bytes);
    assert_eq!(fs::metadata(&blob_path).unwrap().modified().unwrap(), original_mtime,
        "unrelated edits and stars must not rewrite replay blobs");
    vault.delete_connection_log("record").unwrap();
    assert!(vault.reopen().unwrap().snapshot.connection_logs.is_empty());
    assert!(!blob_path.exists(), "deleting connection log must prune sidecar blob");
    assert_eq!(&*text, raw);
    assert!(vault.load_connection_log_terminal_data("record").is_none());
}

#[test]
fn replay_blob_side_store_recovers_from_corrupt_or_missing_blob() {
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
    assert!(recovered.load_connection_log_terminal_data("corrupt-test").is_none());

    // Missing blob -> reopen must NOT fail and recovers as None.
    fs::remove_file(&blob_path).unwrap();
    let missing = vault.reopen().unwrap();
    assert_eq!(missing.snapshot.connection_logs.len(), 1);
    assert!(missing.snapshot.connection_logs[0].terminal_data.is_none());
    assert!(missing.load_connection_log_terminal_data("corrupt-test").is_none());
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
    assert!(rows.iter().any(|r| r.id == "0" && r.starred));
    assert_eq!(vault.load_connection_log_terminal_data("0").as_deref(), Some("transcript-0"));
    assert!(rows.iter().any(|r| r.id == "1"));
    assert!(!rows.iter().any(|r| r.id == "2"));
    assert!(rows.iter().all(|row| row.transcript.is_empty()));
    assert_eq!(vault.snapshot.connection_logs.iter()
        .filter(|log| !log.saved && secret_seal::has_log_blob(log)).count(), 50);
    let old = vault.load_connection_log_terminal_data("453").unwrap();
    assert_eq!(&*old, "transcript-453");
    vault.record_connection_log(make(503)).unwrap();
    assert!(!secret_seal::log_blob_path(dir.path(), "453").exists());
    assert!(vault.load_connection_log_terminal_data("453").is_none());
    assert_eq!(&*old, "transcript-453", "open replay stays readable after retention");
    let reopened = vault.reopen().unwrap();
    let rows = reopened.history_rows();
    assert_eq!(rows.len(), 502);
    assert_eq!(rows[0].id, "503");
    assert!(rows.iter().all(|row| row.transcript.is_empty()));
    assert!(reopened.load_connection_log_terminal_data("453").is_none());
    assert_eq!(reopened.load_connection_log_terminal_data("454").as_deref(), Some("transcript-454"));
    assert!(rows.iter().any(|r| r.id == "0" && r.starred));
    assert_eq!(reopened.load_connection_log_terminal_data("0").as_deref(), Some("transcript-0"));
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
    assert_eq!(latest.load_connection_log_terminal_data("first").as_deref(), Some("hello"));
    assert_eq!(latest.load_connection_log_terminal_data("second").as_deref(), Some("hello"));
    assert!(latest.snapshot.connection_logs.iter().all(|log| log.terminal_data.is_none()));
    peer.record_connection_log(make("third")).unwrap();
    vault.delete_connection_log("first").unwrap();
    assert_eq!(vault.history_rows().len(), 2);
    assert!(peer.save_log_appearance("first", None, None).is_err());
    peer.delete_connection_log("first").unwrap();
    let rows = peer.reopen().unwrap().history_rows();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|l| l.id != "first"));
}


#[test]
fn native_inline_replays_open_without_conversion_or_extra_files() {
    let dir = tempfile::tempdir().unwrap();
    let vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let row: ConnectionLog = serde_json::from_value(serde_json::json!({
        "id":"inline", "hostId":"h", "hostLabel":"H", "hostname":"example.invalid",
        "username":"u", "protocol":"ssh", "startTime":10, "localUsername":"local",
        "localHostname":"mac", "saved":true, "terminalData":"inline replay"
    })).unwrap();
    // Opening existing inline data must leave its original representation intact.
    vault.store.edit_snapshot(|snapshot| {
        snapshot.connection_logs.push(row);
        Ok(())
    }).unwrap();
    let side_dir = dir.path().join(secret_seal::CONNECTION_LOG_BLOBS_DIR);
    assert!(!side_dir.exists());
    let before_metadata = fs::read(dir.path().join("vault.json")).unwrap();
    for blocked_side_store in [false, true] {
        if blocked_side_store {
            fs::write(&side_dir, b"not a directory").unwrap();
        }
        let before_files = fs::read_dir(dir.path()).unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>();
        let reopened = vault.reopen().unwrap();
        let reopened = reopened.reopen().unwrap();
        assert_eq!(reopened.snapshot.connection_logs.len(), 1);
        assert_eq!(reopened.snapshot.connection_logs[0].terminal_data.as_deref(), Some("inline replay"));
        assert!(!secret_seal::has_log_blob(&reopened.snapshot.connection_logs[0]));
        assert_eq!(reopened.load_connection_log_terminal_data("inline").as_deref(), Some("inline replay"));
        assert_eq!(fs::read(dir.path().join("vault.json")).unwrap(), before_metadata);
        let after_files = fs::read_dir(dir.path()).unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(after_files, before_files, "opening must not create or move files");
        if blocked_side_store {
            assert_eq!(fs::read(&side_dir).unwrap(), b"not a directory");
        } else {
            assert!(!side_dir.exists());
        }
    }
}

#[test]
fn failed_new_blob_write_leaves_committed_replays_and_metadata_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let row = |id: &str| serde_json::from_value(serde_json::json!({
        "id":id, "hostId":"h", "hostLabel":"H", "hostname":"example.invalid",
        "username":"u", "protocol":"ssh", "startTime":10, "localUsername":"local",
        "localHostname":"mac", "saved":false, "terminalData":format!("replay {id}")
    })).unwrap();
    vault.record_connection_log(row("first")).unwrap();
    let old_path = secret_seal::log_blob_path(dir.path(), "first");
    let before = fs::read(&old_path).unwrap();
    let blocked = secret_seal::log_blob_path(dir.path(), "blocked");
    fs::create_dir(&blocked).unwrap();
    let before_metadata = fs::read(dir.path().join("vault.json")).unwrap();
    assert!(vault.record_connection_log(row("blocked")).is_err());
    assert_eq!(fs::read(&old_path).unwrap(), before);
    assert_eq!(fs::read(dir.path().join("vault.json")).unwrap(), before_metadata);
    assert_eq!(vault.load_connection_log_terminal_data("first").as_deref(), Some("replay first"));
    assert!(vault.load_connection_log_terminal_data("blocked").is_none());
    assert_eq!(vault.reopen().unwrap().history_rows().len(), 1);
}
