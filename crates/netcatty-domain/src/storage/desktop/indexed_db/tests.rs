use super::*;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = db::fixture_temp_dir()
            .join(format!("netcatty-idb-{}", Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[cfg(target_os = "macos")]
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut result = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let file = entry.unwrap();
        if file.file_type().unwrap().is_dir() {
            result.extend(files(&file.path()));
        } else {
            result.insert(file.path(), fs::read(file.path()).unwrap());
        }
    }
    result
}

#[cfg(target_os = "linux")]
#[test]
fn only_the_selected_manifest_resumes_a_pending_first_launch() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let temp = Temp::new();
    let db = temp.0.join("Local Storage/leveldb");
    fs::create_dir_all(&db).unwrap();
    fs::write(db.join("CURRENT"), b"MANIFEST-000007\n").unwrap();
    let mut pending = Box::pin(wait_for_manifest(&temp.0));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    fs::write(db.join("MANIFEST-000006"), b"unrelated").unwrap();
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    fs::rename(db.join("MANIFEST-000006"), db.join("MANIFEST-000007")).unwrap();
    assert_eq!(pending.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert_eq!(fs::read(db.join("CURRENT")).unwrap(), b"MANIFEST-000007\n");

    fs::remove_file(db.join("MANIFEST-000007")).unwrap();
    let mut pending = Box::pin(wait_for_manifest(&temp.0));
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    fs::rename(&db, temp.0.join("aside")).unwrap();
    fs::create_dir(&db).unwrap();
    fs::write(db.join("CURRENT"), b"MANIFEST-000009\n").unwrap();
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    fs::write(db.join("MANIFEST-000009"), b"restored").unwrap();
    assert_eq!(pending.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
}

#[cfg(unix)]
#[test]
fn rejects_linked_source_and_truncated_descriptors() {
    let temp = Temp::new();
    let dir = temp.0.join(PATH);
    fs::create_dir_all(&dir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.0.join("IndexedDB"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(temp.0.join("target"), b"").unwrap();
    std::os::unix::fs::symlink(temp.0.join("target"), dir.join("LOCK")).unwrap();
    assert!(Source::new(&temp.0).is_err());
    fs::remove_file(dir.join("LOCK")).unwrap();
    fs::write(dir.join("LOCK"), b"").unwrap();
    fs::write(dir.join("CURRENT"), b"MANIFEST-../../outside\n").unwrap();
    assert!(Imported::read(&temp.0, None).is_err());
    fs::write(dir.join("CURRENT"), b"MANIFEST-000001\n").unwrap();
    fs::write(dir.join("MANIFEST-000001"), [0, 1]).unwrap();
    assert!(Imported::read(&temp.0, None).is_err());
}

#[test]
fn rejects_bad_lengths_and_unknown_wire_values() {
    assert!(varint(&mut &[255; 64][..]).is_err());
    let mut body = vec![0xff, 21, 0xfe];
    body.resize(15, 0);
    body.extend_from_slice(&[0xff, 16, b'A', 255, 255, 255, 255, 15]);
    assert!(blink::decode(&body, &mut 1024, &mut 100, MAX_ROW).is_err());
    body.truncate(17);
    body.push(b'^');
    assert!(blink::decode(&body, &mut 1024, &mut 100, MAX_ROW).is_err());
}

#[test]
fn initialized_sync_never_uses_a_stale_copy_after_loss_or_truncation() {
    let temp = Temp::new();
    let root = &temp.0;
    let key = crate::models::SyncStorageKeys::CONVERGENT_REPLICA;
    db::install_fixture(root, &[(key, r#""stale""#)]);
    let reopen = || {
        let memory = Arc::new(MemorySecretStore::default());
        sync_handoff::DesktopSync(Desktop::mount(root.clone(), memory.clone(), memory).unwrap())
    };
    assert_eq!(reopen().replica().unwrap(), None);
    reopen().save_replica(Some("first"), true).unwrap();
    assert_eq!(reopen().state().unwrap()["paused"], true);
    assert_eq!(reopen().replica().unwrap().as_deref(), Some("first"));

    // Lose only the active key, not the user's choice to use multi-device sync.
    write_sync_blob(root, key, None).unwrap();
    assert!(reopen().replica().is_err());
    write_sync_blob(root, key, Some("recovered")).unwrap();
    assert_eq!(reopen().replica().unwrap().as_deref(), Some("recovered"));

    // A torn final batch must not expose the earlier, well-formed record.
    write_sync_blob(root, key, Some("newest")).unwrap();
    let log = root.join(PATH).join("000003.log");
    let complete = fs::read(&log).unwrap();
    fs::write(&log, &complete[..complete.len() - 1]).unwrap();
    assert!(reopen().replica().is_err());
    fs::write(&log, complete).unwrap();
    assert_eq!(reopen().replica().unwrap().as_deref(), Some("newest"));
    assert_eq!(reopen().state().unwrap()["paused"], true);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON. Uses a new temporary profile only."]
fn reads_electron_chats_and_replay_once_without_touching_the_original() {
    let generated = Temp::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/electron-idb-check/tests/fixture.cjs");
    assert!(
        std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
            .arg(script)
            .arg(&generated.0)
            .status()
            .unwrap()
            .success()
    );
    let temp = Temp::new();
    let root = &temp.0;
    fs::rename(generated.0.join("IndexedDB"), root.join("IndexedDB")).unwrap();
    let before = files(&root.join("IndexedDB"));
    let expected: Value =
        serde_json::from_slice(&fs::read(generated.0.join("expected.json")).unwrap()).unwrap();

    let mut source = Source::new(root).expect("trusted temporary database");
    let rows = level::live(&mut source).expect("valid checksummed records");
    assert_eq!(
        store(&rows, "netcatty_ai_sessions", "sessions"),
        Ok(Some((2, 1)))
    );
    drop(source);
    let imported = Imported::read(root, None).expect("valid Blink records");
    let chats = imported.chats.unwrap();
    assert_eq!(chats.len(), 4);
    for row in &chats {
        assert!(expected["sessions"].as_array().unwrap().contains(row));
    }
    assert_eq!(imported.replay.len(), 2);
    for row in expected["entries"].as_array().unwrap() {
        assert!(imported.replay[row["id"].as_str().unwrap()] == row["data"]);
    }
    let filtered = Imported::read(
        root,
        Some(r#"{"pendingReadId":"long","quarantinedIds":["image"]}"#),
    )
    .unwrap();
    assert_eq!(filtered.chats.unwrap().len(), 2);
    assert_eq!(filtered.report.skipped_chats, 2);
    assert_eq!(
        serde_json::json!(filtered.report.selections),
        json!({"global:":"changed","terminal:t":null})
    );
    db::install_fixture(
        root,
        &[(
            "netcatty_connection_logs_v1",
            r#"[{"id":"changed","hostId":"h","hostLabel":"host","hostname":"example.invalid","username":"test","protocol":"ssh","startTime":1,"localUsername":"user","localHostname":"local","saved":true}]"#,
        )],
    );
    let memory = Arc::new(MemorySecretStore::default());
    let open = || {
        let local = root.join("native");
        let data = Desktop::open(root.clone(), &local, memory.clone(), memory.clone())
            .unwrap()
            .unwrap();
        FileVaultStore {
            desktop: Some(data),
            device: Some(Device::new(local.clone(), memory.clone())),
            root_dir: local,
        }
    };
    {
        let store = open();
        let mut snapshot = store.load_snapshot().unwrap();
        assert!(store.vault_file_path().is_file());
        let report = snapshot.desktop_history_import.as_ref().unwrap();
        assert_eq!(
            serde_json::json!(report.selections),
            json!({"global:":"changed","workspace:w":"image","terminal:t":null})
        );
        assert_eq!(
            store
                .load_snapshot()
                .unwrap()
                .payload
                .ai_sessions
                .unwrap()
                .len(),
            4
        );
        assert_eq!(snapshot.payload.ai_sessions.take().unwrap().len(), 4);
        assert!(
            snapshot.connection_logs[0].terminal_data.as_deref()
                == Some(imported.replay["changed"].as_str())
        );
        snapshot.payload.ai_sessions = Some(Vec::new());
        snapshot.connection_logs[0].terminal_data = None;
        store.save_snapshot(&snapshot).unwrap();
    }
    let next = open().load_snapshot().unwrap();
    assert_eq!(next.payload.ai_sessions, Some(vec![]));
    assert!(next.connection_logs[0].terminal_data.is_none());
    assert!(before == files(&root.join("IndexedDB")));

    let (log, data) = before
        .iter()
        .find(|(path, _)| path.extension().is_some_and(|e| e == "log"))
        .unwrap();
    let mut damaged = data.clone();
    damaged[12] ^= 1;
    fs::write(log, damaged).unwrap();
    assert!(Imported::read(root, None).is_err());
    fs::write(log, &data[..data.len() - 1]).unwrap();
    assert!(Imported::read(root, None).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn compacted_tables_plus_newer_log_deletions_and_missing_table_on_linux() {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let temp = Temp::new();
    let dir = temp.0.join(PATH);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .unwrap();
    let mut options = rusty_leveldb::in_memory();
    options.write_buffer_size = 4096;
    struct IdbCmp;
    impl rusty_leveldb::Cmp for IdbCmp {
        fn cmp(&self, a: &[u8], b: &[u8]) -> std::cmp::Ordering {
            a.cmp(b)
        }
        fn id(&self) -> &'static str {
            "idb_cmp1"
        }
        fn find_shortest_sep(&self, _: &[u8], _: &[u8]) -> Vec<u8> {
            Vec::new()
        }
        fn find_short_succ(&self, key: &[u8]) -> Vec<u8> {
            key.to_vec()
        }
    }
    options.cmp = std::rc::Rc::new(Box::new(IdbCmp));
    let env = options.env.clone();
    let path = Path::new("idb");
    let mut db = rusty_leveldb::DB::open(path, options).unwrap();
    for i in 1u8..=80 {
        db.put(&[i], &vec![i; 512]).unwrap();
    }
    db.flush().unwrap();
    db.delete(&[1]).unwrap();
    db.put(&[2], b"updated").unwrap();
    db.close().unwrap();
    drop(db);
    let mut private = File::options();
    private.write(true).create_new(true).mode(0o600);
    for name in env.children(path).unwrap() {
        if name == Path::new("LOCK") || name == Path::new("LOG") {
            continue;
        }
        let mut input = env.open_sequential_file(&path.join(&name)).unwrap();
        let mut out = private.open(dir.join(&name)).unwrap();
        std::io::copy(&mut input, &mut out).unwrap();
    }
    private.open(dir.join("LOCK")).unwrap();
    let live = level::live(&mut Source::new(&temp.0).unwrap()).unwrap();
    assert_eq!(live.len(), 79);
    assert_eq!(live.get(&[2u8][..]).map(Vec::as_slice), Some(b"updated".as_slice()));
    assert!(!live.contains_key(&[1u8][..]));
    let table = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| p.extension().is_some_and(|e| e == "ldb" || e == "sst"))
        .unwrap();
    let mut bytes = fs::read(&table).unwrap();
    bytes[0] ^= 1;
    fs::write(&table, bytes).unwrap();
    assert!(level::live(&mut Source::new(&temp.0).unwrap()).is_err());
    fs::remove_file(table).unwrap();
    assert!(level::live(&mut Source::new(&temp.0).unwrap()).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn compacted_tables_plus_newer_log_deletions_and_missing_table() {
    use leveldb::{
        compaction::Compaction,
        comparator::Comparator,
        database::Database,
        kv::KV,
        options::{Options, WriteOptions},
    };
    // Only the manifest comparator name matters for this test. Keys are opaque
    // to the table parser; this database never contains real IndexedDB data.
    struct Numeric;
    impl Comparator for Numeric {
        type K = i32;
        fn name(&self) -> *const std::ffi::c_char {
            c"idb_cmp1".as_ptr()
        }
        fn compare(&self, a: &i32, b: &i32) -> std::cmp::Ordering {
            a.cmp(b)
        }
    }
    let temp = Temp::new();
    let dir = temp.0.join(PATH);
    fs::create_dir_all(&dir).unwrap();
    let mut options = Options::new();
    options.create_if_missing = true;
    options.error_if_exists = true;
    {
        let db = Database::open_with_comparator(&dir, options, Numeric).unwrap();
        for i in 1..=80 {
            db.put(WriteOptions::new(), i, &vec![i as u8; 512]).unwrap();
        }
        db.compact(&0, &100);
        db.delete(WriteOptions::new(), 1).unwrap();
        db.put(WriteOptions::new(), 2, b"updated").unwrap();
    }
    let live = level::live(&mut Source::new(&temp.0).unwrap()).unwrap();
    assert_eq!(live.len(), 79);
    assert!(live.values().any(|v| v == b"updated"));
    assert!(!live.values().any(|v| v.first() == Some(&1)));
    let table = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .find(|p| p.extension().is_some_and(|e| e == "ldb"))
        .unwrap();
    let mut bytes = fs::read(&table).unwrap();
    bytes[0] ^= 1;
    fs::write(&table, bytes).unwrap();
    assert!(level::live(&mut Source::new(&temp.0).unwrap()).is_err());
    fs::remove_file(table).unwrap();
    assert!(level::live(&mut Source::new(&temp.0).unwrap()).is_err());
}

#[test]
fn incomplete_recovery_marker_still_protects_pending_chat() {
    let ids = blocked(Some(r#"{"pendingReadId":"pending"}"#)).unwrap();
    assert_eq!(ids, BTreeSet::from(["pending".to_string()]));
    let ids = blocked(Some(r#"{"quarantinedIds":[null,"",12,"skip","skip"]}"#)).unwrap();
    assert_eq!(ids, BTreeSet::from(["skip".to_string()]));
    assert!(blocked(Some("{")).is_err());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "NETCATTY_TEST_ELECTRON, disposable mixed history profile"]
fn mixed_electron_history_keeps_valid_chats_replays_and_exclusions() {
    let generated = Temp::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/electron-idb-check/tests/fixture.cjs");
    assert!(
        std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
            .arg(script)
            .arg(&generated.0)
            .arg("--mixed-history")
            .status()
            .unwrap()
            .success()
    );
    let temp = Temp::new();
    let root = &temp.0;
    fs::rename(generated.0.join("IndexedDB"), root.join("IndexedDB")).unwrap();
    let before = files(&root.join("IndexedDB"));
    let imported = Imported::read(root, None).unwrap();
    assert_eq!(imported.report.skipped_chats, 3);
    assert_eq!(imported.report.skipped_replays, 1);
    assert_eq!(imported.chats.unwrap().len(), 4);
    assert_eq!(imported.replay.len(), 2);
    let protected = Imported::read(root, Some("{")).unwrap();
    assert!(protected.chats.unwrap().is_empty());
    assert_eq!(protected.report.skipped_chats, 7);
    assert_eq!(protected.replay.len(), 2);

    db::install_fixture(
        root,
        &[
            (
                "netcatty_ai_sessions_idb_recovery_v1",
                r#"{"pendingReadId":"long","quarantinedIds":["image","deleted"]}"#,
            ),
            (
                "netcatty_ai_active_session_map_v1",
                r#"{"global:":"simple"}"#,
            ),
            (
                "netcatty_connection_logs_v1",
                r#"[{"id":"changed","hostId":"h","hostLabel":"host","hostname":"example.invalid","username":"test","protocol":"ssh","startTime":1,"localUsername":"user","localHostname":"local","saved":true}]"#,
            ),
        ],
    );
    let memory = Arc::new(MemorySecretStore::default());
    let local = root.join("native");
    let data = Desktop::open(root.clone(), &local, memory.clone(), memory.clone())
        .unwrap()
        .unwrap();
    let store = FileVaultStore {
        desktop: Some(data),
        device: Some(Device::new(local.clone(), memory)),
        root_dir: local,
    };
    let mut snapshot = store.load_snapshot().unwrap();
    let report = snapshot.desktop_history_import.as_ref().unwrap();
    assert_eq!((report.skipped_chats, report.skipped_replays), (5, 1));
    assert!(
        report.selections.is_empty(),
        "localStorage takes precedence over the mirror"
    );
    let ids = snapshot
        .payload
        .ai_sessions
        .as_ref()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(ids, BTreeSet::from(["simple", "changed"]));
    assert_eq!(
        snapshot.connection_logs[0].terminal_data.as_deref(),
        imported.replay.get("changed").map(String::as_str)
    );
    assert!(
        json!(snapshot.payload)
            .get("desktopHistoryImport")
            .is_none()
    );
    snapshot.payload.ai_sessions = Some(Vec::new());
    store.save_snapshot(&snapshot).unwrap();
    let next = store.load_snapshot().unwrap();
    assert_eq!(snapshot.desktop_history_import, next.desktop_history_import);
    assert_eq!(next.payload.ai_sessions, Some(Vec::new()));
    assert!(before == files(&root.join("IndexedDB")));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "NETCATTY_TEST_ELECTRON, large inline attachments"]
fn large_electron_history_keeps_valid_inline_data_and_strips_only_oversized_contents() {
    let generated = Temp::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/electron-idb-check/tests/fixture.cjs");
    assert!(
        std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
            .arg(script)
            .arg(&generated.0)
            .arg("--large-history")
            .status()
            .unwrap()
            .success()
    );
    let before = files(&generated.0.join("IndexedDB"));
    let imported = Imported::read(&generated.0, None).unwrap();
    assert_eq!(imported.report.skipped_chats, 0);
    let chats = imported.chats.unwrap();
    assert_eq!(chats.len(), 6);
    let message = |id: &str| &chats.iter().find(|r| r["id"] == id).unwrap()["messages"][0];
    assert_eq!(
        message("valid")["images"][0]["base64Data"]
            .as_str()
            .unwrap()
            .len(),
        9 << 20
    );
    assert_eq!(message("sanitize")["content"], "preserve text");
    assert_eq!(
        message("sanitize")["attachments"],
        json!([
            {"filename":"huge.png","mediaType":"image/png","base64Data":"","previewText":"preview","contentUnavailable":true},
            {"filename":"small.txt","mediaType":"text/plain","base64Data":"YWJj"}
        ])
    );
    assert!(before == files(&generated.0.join("IndexedDB")));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "NETCATTY_TEST_ELECTRON, real blob IDs across two shard directories"]
fn electron_external_chat_blobs_survive_counter_rollover_without_following_links() {
    let generated = Temp::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/electron-idb-check/tests/fixture.cjs");
    assert!(
        std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
            .arg(script)
            .arg(&generated.0)
            .arg("--many-files")
            .status()
            .unwrap()
            .success()
    );
    let root = &generated.0;
    let blob = root.join(PATH).with_extension("blob").join("2/01/100");
    assert!(blob.is_file());
    let imported = Imported::read(root, None).unwrap();
    assert_eq!(imported.report.skipped_chats, 0);
    let chats = imported.chats.unwrap();
    assert_eq!(chats.len(), 264);
    let image = chats.iter().find(|r| r["id"] == "image").unwrap()["messages"][0]["content"]
        .as_str()
        .unwrap();
    for chat in chats
        .iter()
        .filter(|r| r["id"].as_str().unwrap().starts_with("ext-"))
    {
        assert_eq!(
            chat["messages"][0]["content"].as_str(),
            Some(&image[..100000])
        );
    }
    drop(chats);
    let target = root.join("detached");
    fs::rename(&blob, &target).unwrap();
    std::os::unix::fs::symlink(&target, &blob).unwrap();
    let other = Imported::read(root, None).unwrap();
    assert_eq!(other.report.skipped_chats, 1);
    assert_eq!(other.chats.unwrap().len(), 263);
    assert_eq!(other.replay.len(), 2);
}

fn old_chat(id: &str, updated: u64) -> Value {
    json!({"id":id,"title":id,"scope":{"type":"global"},"agentId":"agent","updatedAt":updated,
        "messages":[{"id":"m","role":"user","content":"测试🐈","timestamp":1}]})
}

#[test]
fn live_chat_edits_and_clear_override_legacy_chunks_after_reopen() {
    let temp = Temp::new();
    let root = &temp.0;
    let chunk = json!([old_chat("split", 4), old_chat("other", 3)]).to_string();
    db::install_fixture(root, &[("netcatty_ai_sessions_overflow_v1", &chunk)]);
    let reopen = || {
        let memory = Arc::new(MemorySecretStore::default());
        FileVaultStore {
            desktop: Desktop::open(root.clone(), root, memory.clone(), memory).unwrap(),
            device: None,
            root_dir: root.clone(),
        }
    };
    let store = reopen();
    // Old chunks never backfill a missing database, including after reopen.
    assert!(store.desktop.is_some());
    assert!(store.read_chats().unwrap().is_empty());
    drop(store);
    let store = reopen();
    assert!(store.read_chats().unwrap().is_empty());
    assert!(!root.join(PATH).exists());
    store.edit_chats_if_changed(|snapshot| {
        assert!(snapshot.payload.ai_sessions.as_ref().unwrap().is_empty());
        snapshot.payload.ai_sessions = Some(vec![old_chat("current", 5)]);
        Ok(true)
    }).unwrap();
    assert!(store.vault_modified().is_some());
    drop(store);
    let store = reopen();
    assert_eq!(store.read_chats().unwrap(), [old_chat("current", 5)]);
    store.edit_chats_if_changed(|_| Ok(true)).unwrap();
    assert!(store.vault_modified().is_none());
    store.edit_chats_if_changed(|snapshot| {
        snapshot.payload.ai_sessions = Some(vec![]);
        Ok(true)
    }).unwrap();
    assert!(store.vault_modified().is_some());
    drop(store);
    assert!(reopen().read_chats().unwrap().is_empty());
}

#[test]
fn compressed_chats_share_the_expanded_byte_budget() {
    let mut chat = old_chat("compressed", 1);
    chat["messages"][0]["attachments"] = json!([{"base64Data":"ABCD".repeat(16384)}]);
    let wire = encode::encode(&chat, &mut 500_000).unwrap();
    let mut compressed = vec![0xff, 0x11, 2];
    compressed.extend(snap::raw::Encoder::new().compress_vec(&wire).unwrap());
    assert!(compressed.len() < wire.len() / 2);
    for (mut budget, fits) in [(2 * wire.len() - 1, false), (2 * wire.len(), true)] {
        let mut nodes = 500_000;
        assert_eq!(
            blink::decode(&compressed, &mut budget, &mut nodes, MAX_CHAT).unwrap(),
            chat
        );
        assert_eq!(
            blink::decode(&compressed, &mut budget, &mut nodes, MAX_CHAT).is_ok(),
            fits
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn encrypted_desktop_backup_restores_large_attachments_after_sync_and_deletion() {
    use crate::sync::{restore_local_chat_data, strip_ai_session_payload_for_sync};

    let temp = Temp::new();
    let root = &temp.0;
    db::install_fixture(
        root,
        &[("netcatty_notes_v1", r#"[{"id":"n","title":"Note"}]"#)],
    );
    let memory = Arc::new(MemorySecretStore::default());
    memory
        .set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "fixture-key")
        .unwrap();
    let open = || FileVaultStore {
        desktop: Desktop::open(root.clone(), root, memory.clone(), memory.clone()).unwrap(),
        device: None,
        root_dir: root.clone(),
    };
    let store = open();
    let mut chat = old_chat("photo", 7);
    let bytes = "ABCD".repeat(2 << 20);
    chat["messages"][0]["attachments"] =
        json!([{"filename":"photo.png","mediaType":"image/png","base64Data":bytes}]);
    store
        .edit_chat("photo", None, |s| {
            s.payload.ai_sessions = Some(vec![chat]);
            Ok(())
        })
        .unwrap();
    let local = store.read_chats().unwrap();
    let mut peer = strip_ai_session_payload_for_sync(&local);
    assert_eq!(peer[0]["messages"][0]["attachments"][0]["base64Data"], "");
    peer[0]["updatedAt"] = 9.into();
    peer[0]["title"] = "Remote title".into();
    store
        .edit_chats_if_changed(|s| {
            s.payload.ai_sessions = restore_local_chat_data(Some(&local), Some(&peer));
            Ok(true)
        })
        .unwrap();
    let key = generate_backup_key();
    let path = store.create_backup("manual", 2, &key).unwrap().unwrap();
    let record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(record["payloadEncoding"], "safeStorage-gzip-v1");
    store
        .edit_chat("photo", None, |s| {
            s.payload.ai_sessions.as_mut().unwrap().clear();
            Ok(())
        })
        .unwrap();
    drop(store);
    let store = open();
    assert!(store.read_chats().unwrap().is_empty());
    store
        .restore_with_backup(&path, &key, 2, BackupVersions::default(), |_, _| Ok(()))
        .unwrap();
    drop(store);
    let restored = open().read_chat("photo").unwrap().unwrap();
    assert_eq!(restored["title"], "Remote title");
    assert!(restored["messages"][0]["attachments"][0]["base64Data"] == bytes);
}

#[test]
fn installed_chat_exports_restore_and_roll_back_without_startup_reads() {
    let temp = Temp::new();
    let root = &temp.0;
    db::install_fixture(root, &[("netcatty_notes_v1", "[]")]);
    let reopen = || {
        let memory = Arc::new(MemorySecretStore::default());
        #[cfg(target_os = "macos")]
        memory.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "fixture-key").unwrap();
        FileVaultStore {
            desktop: Desktop::open(root.clone(), root, memory.clone(), memory).unwrap(),
            device: None,
            root_dir: root.clone(),
        }
    };
    let store = reopen();
    assert!(store.desktop.is_some());
    let mut full = store.load_snapshot_with_chats().unwrap();
    assert_eq!(full.payload.ai_sessions, Some(vec![]));
    assert!(!root.join(PATH).exists());
    let chat = old_chat("saved", 7);
    full.payload.ai_sessions = Some(vec![chat.clone()]);
    store.save_snapshot(&full).unwrap();
    let light = store.load_snapshot().unwrap();
    assert!(light.payload.ai_sessions.is_none());
    store.save_snapshot(&light).unwrap();
    let backup = store.load_snapshot_with_chats().unwrap();
    assert_eq!(backup.payload.ai_sessions, Some(vec![chat.clone()]));
    let rejected = FileVaultStore::commit_chats(store.desktop.as_ref().unwrap(), VaultSnapshot::default(), None, |s| {
        s.payload.ai_sessions = Some(vec![old_chat("uncommitted", 9)]);
        Ok(true)
    }, |_| Err(invalid()));
    assert!(rejected.is_err());
    assert_eq!(store.read_chats().unwrap(), [chat.clone()]);
    full.payload.ai_sessions = Some(vec![]);
    store.save_snapshot(&full).unwrap();
    assert!(store.read_chats().unwrap().is_empty());
    store.commit_restored(backup).unwrap();
    drop(store);
    assert_eq!(reopen().read_chats().unwrap(), [chat]);

    // Small sessions stay in the panel listing in full. Together they can
    // exceed one record's node budget even when no message is large.
    let store = reopen();
    let messages: Vec<_> = (0..200).map(|i| {
        json!({"id":i.to_string(),"role":"user","content":"hi","timestamp":i})
    }).collect();
    store.edit_chats_if_changed(|s| {
        s.payload.ai_sessions = Some((0..600).map(|i| {
            let mut row = old_chat(&format!("small-{i}"), i);
            row["messages"] = Value::Array(messages.clone());
            row
        }).collect());
        Ok(true)
    }).unwrap();
    assert_eq!(store.read_chats().unwrap().len(), 600);
    let listing = store.chat_history(None).unwrap();
    assert!(listing.unavailable.is_empty());
    assert_eq!(listing.rows.len(), 600);
}

#[test]
fn external_chats_survive_replacement_rollback_and_unrelated_edits() {
    let temp = Temp::new();
    let root = &temp.0;
    db::install_fixture(root, &[("netcatty_notes_v1", "[]")]);
    let memory = Arc::new(MemorySecretStore::default());
    #[cfg(target_os = "macos")]
    memory.set_secret(ELECTRON_KEYCHAIN_ACCOUNT, "fixture-key").unwrap();
    let store = FileVaultStore {
        desktop: Desktop::open(root.clone(), root, memory.clone(), memory).unwrap(),
        device: None,
        root_dir: root.clone(),
    };
    // Four separate messages. The wire value alone exceeds both former limits.
    let mut big = old_chat("big", 9);
    big["scope"] = json!({"type":"terminal","targetId":"closed"});
    big["scopeLabel"] = "Archived terminal".into();
    big["messages"] = Value::Array((0..4).map(|i| {
        let mut msg = json!({"id":i,"role":"user","attachments":[{}]});
        msg["attachments"][0]["base64Data"] = Value::String("ABCD".repeat(4 * 1024 * 1024));
        msg
    }).collect());
    store.edit_chat("big", None, |s| {
        s.payload.ai_sessions = Some(vec![big]);
        Ok(())
    }).unwrap();
    let dir = root.join(PATH).with_extension("blob").join("1/00");
    let first = dir.join("2");
    assert!(fs::metadata(&first).unwrap().len() > MAX_TOTAL as u64);
    let rejected = FileVaultStore::commit_chats(store.desktop.as_ref().unwrap(), VaultSnapshot::default(),
        Some(("big", None)), |s| {
            s.payload.ai_sessions.as_mut().unwrap()[0]["title"] = "rolled back".into();
            Ok(true)
        }, |_| Err(invalid()));
    assert!(rejected.is_err());
    assert!(!dir.join("3").exists());
    assert_eq!(store.read_chats().unwrap()[0]["title"], "big");
    fs::write(dir.join("3"), b"orphan").unwrap();
    store.edit_chat("big", None, |s| {
        s.payload.ai_sessions.as_mut().unwrap()[0]["title"] = "new".into();
        Ok(())
    }).unwrap();
    assert_eq!(fs::read(dir.join("3")).unwrap(), b"orphan");
    assert!(!first.exists());
    let latest = dir.join("4");
    let held = root.join("held");
    fs::rename(&latest, &held).unwrap();
    assert!(store.load_snapshot().is_ok());
    assert!(store.load_snapshot_with_chats().is_err());
    assert!(store.edit_chats_if_changed(|_| panic!("partial replacement")).is_err());
    store.edit_chat("small", Some(1000), |s| {
        s.payload.ai_sessions = Some(vec![old_chat("small", 1)]);
        Ok(())
    }).unwrap();
    let index = store.chat_history(None).unwrap();
    assert_eq!(index.unavailable, ["big"]);
    assert_eq!(index.rows, [old_chat("small", 1)]);
    fs::rename(held, latest).unwrap();
    let index = store.chat_history(None).unwrap();
    assert!(index.deferred.contains("big"));
    assert_eq!(index.rows.len(), 2);
    assert_eq!(index.rows[0]["scopeLabel"], "Archived terminal");
    assert!(index.rows[0]["messages"][0].get("attachments").is_none());
    assert_eq!(store.read_chat("big").unwrap().unwrap()["messages"].as_array().unwrap().len(), 4);
    let rows = store.read_chats().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["title"], "new");
    for msg in rows[0]["messages"].as_array().unwrap() {
        assert_eq!(msg["attachments"][0]["base64Data"].as_str().unwrap().len(), 16 << 20);
    }
    drop(rows);
    let wide = |id: &str| {
        let mut row = old_chat(id, 5);
        row["extra"] = Value::Array(vec![Value::Bool(false); 249_993]);
        row
    };
    store.edit_chat("x", None, |s| {
        s.payload.ai_sessions = Some(vec![wide("x")]);
        Ok(())
    }).unwrap();
    // Crossing the old shared 500k limit must leave the entire backup readable.
    store.edit_chat("y", Some(1000), |s| {
        s.payload.ai_sessions = Some(vec![wide("y")]);
        Ok(())
    }).unwrap();
    let snapshot = store.load_snapshot_with_chats().unwrap();
    let exported = snapshot.payload.ai_sessions.unwrap();
    assert_eq!(exported.len(), 4);
    assert!(exported.contains(&wide("x")) && exported.contains(&wide("y")));
    drop(exported);
    store.edit_chat("z", None, |s| {
        s.payload.ai_sessions = Some(vec![wide("z")]);
        Ok(())
    }).unwrap();
    // Neither a bulk edit nor a scoped insert may break a readable snapshot.
    assert!(store.edit_chats_if_changed(|s| {
        s.payload.ai_sessions.as_mut().unwrap().push(wide("w"));
        Ok(true)
    }).is_err());
    assert!(store.edit_chat("w", Some(1000), |s| {
        s.payload.ai_sessions = Some(vec![wide("w")]);
        Ok(())
    }).is_err());
    assert_eq!(store.read_chats().unwrap().len(), 5);

    // Chromium can write a history larger than our bounded snapshot.
    live::Transaction::open(root, live::CHATS, true).unwrap()
        .commit(BTreeMap::from([("w".to_owned(), Some(wide("w")))])).unwrap();
    assert!(store.read_chats().is_err());
    // Starting and continuing a chat still works when the existing history
    // already exceeds the aggregate node limit.
    let new = old_chat("new", 10);
    store.edit_chat("new", Some(1000), |s| {
        s.payload.ai_sessions = Some(vec![new.clone()]);
        Ok(())
    }).unwrap();
    assert_eq!(store.read_chat("new").unwrap(), Some(new));
    assert_eq!(store.chat_history(None).unwrap().rows.len(), 7);
    store.edit_chat("small", None, |s| {
        s.payload.ai_sessions.as_mut().unwrap()[0]["title"] = "renamed".into();
        Ok(())
    }).unwrap();
    assert_eq!(store.read_chat("small").unwrap().unwrap()["title"], "renamed");
    store.edit_chat("y", None, |s| {
        s.payload.ai_sessions.as_mut().unwrap().clear();
        Ok(())
    }).unwrap();
    assert_eq!(store.read_chats().unwrap().len(), 6);
}

#[test]
fn repeated_blob_edits_can_exceed_the_read_budget_and_still_be_deleted() {
    let temp = Temp::new();
    let root = &temp.0;
    write_sync_blob(root, "untouched", Some("keep")).unwrap();
    // Use high-entropy ASCII so Snappy cannot shrink the writes below 64 MiB.
    let mut state = 937u32;
    let mut value: String = (0..9 * 1024 * 1024).map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (32 + (state % 90) as u8) as char
    }).collect();
    for _ in 0..8 {
        value.push('a');
        write_sync_blob(root, "edited", Some(&value)).unwrap();
    }
    assert!(sync_blob(root, "edited").unwrap().as_ref() == Some(&value));
    write_sync_blob(root, "edited", None).unwrap();
    assert!(sync_blob(root, "edited").unwrap().is_none());
    assert_eq!(sync_blob(root, "untouched").unwrap().as_deref(), Some("keep"));
}

// A separate process must own the exclusive POSIX record lock; another fd in
// the same process would not simulate Chromium's database contention.
#[cfg(target_os = "linux")]
#[test]
fn linux_lock_holder() {
    let Some(lock) = std::env::var_os("NETCATTY_TEST_LEVELDB_LOCK") else { return };
    let ready = std::env::var_os("NETCATTY_TEST_LEVELDB_READY").unwrap();
    let release = std::env::var_os("NETCATTY_TEST_LEVELDB_RELEASE").unwrap();
    let file = fs::OpenOptions::new().read(true).write(true).open(lock).unwrap();
    fcntl_lock(&file, FlockOperation::NonBlockingLockExclusive).unwrap();
    fs::write(ready, b"locked").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !Path::new(&release).exists() {
        assert!(std::time::Instant::now() < deadline, "lock test never released");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    drop(file);
}

#[cfg(target_os = "linux")]
#[test]
fn linux_first_run_waits_for_old_writer_or_fails_closed() {
    use std::time::{Duration, Instant};
    struct Holder(std::process::Child);
    impl Drop for Holder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let temp = Temp::new();
    db::install_fixture(&temp.0, &[("netcatty_theme_v1", "dark")]);
    let dir = temp.0.join("Local Storage/leveldb");
    let snapshot = || fs::read_dir(&dir).unwrap().map(|entry| {
        let path = entry.unwrap().path();
        (path.clone(), fs::read(path).unwrap())
    }).collect::<BTreeMap<_, _>>();
    let before = snapshot();
    let ready = temp.0.join("holder-ready");
    let release = temp.0.join("holder-release");
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "storage::desktop::indexed_db::tests::linux_lock_holder"])
        .env("NETCATTY_TEST_LEVELDB_LOCK", dir.join("LOCK"))
        .env("NETCATTY_TEST_LEVELDB_READY", &ready)
        .env("NETCATTY_TEST_LEVELDB_RELEASE", &release)
        .stdout(std::process::Stdio::null())
        .spawn().unwrap();
    let mut holder = Holder(child);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready.exists() {
        assert!(holder.0.try_wait().unwrap().is_none() && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(local_storage(&temp.0).is_err());
    assert_eq!(snapshot(), before);
    // Same live writer releases while this read waits; both ordinary data and
    // safety checks are still performed after acquiring the real shared lock.
    let release_copy = release.clone();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(3200));
        fs::write(release_copy, b"release").unwrap();
    });
    let begin = Instant::now();
    wait_for_handoff(&temp.0, false).unwrap();
    let (source, rows) = local_storage(&temp.0).unwrap();
    assert!(begin.elapsed() >= Duration::from_secs(3));
    assert_eq!(rows.get(b"_app://netcatty\0\x01netcatty_theme_v1".as_slice()), Some(&b"\x01dark".to_vec()));
    drop(source);
    releaser.join().unwrap();
    assert!(holder.0.wait().unwrap().success());
    assert_eq!(snapshot(), before);
    // Failed checked opens are not treated as lock contention.
    fs::remove_file(dir.join("LOCK")).unwrap();
    std::os::unix::fs::symlink("/nonexistent", dir.join("LOCK")).unwrap();
    let begin = Instant::now();
    assert!(wait_for_handoff(&temp.0, false).is_err());
    assert!(begin.elapsed() < Duration::from_secs(1));
}
