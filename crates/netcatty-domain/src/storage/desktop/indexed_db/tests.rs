use super::*;

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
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

#[cfg(any(target_os = "linux", windows))]
#[test]
fn streamed_chat_keeps_private_bytes_across_sync_and_portable_backup() {
    let dir = Temp::new();
    let path = dir.0.join("blob");
    let mut wire = vec![0xff, 21, 0xfe];
    wire.resize(15, 0);
    wire.extend_from_slice(b"\xff\x10o\"\x08messagesA\x01o\"\x0battachmentsA\x01o\"\x0abase64Data\"\x80\x80\x80\x04");
    wire.resize(wire.len() + (8 << 20), b'A');
    wire.extend_from_slice(b"{\x01$\0\x01{\x01$\0\x01{\x01");
    fs::write(&path, &wire).unwrap();
    let mut file = File::open(&path).unwrap();
    let mut header = [0; 17];
    file.read_exact(&mut header).unwrap();
    let mut source = Source {
        comparator: b"idb_cmp1", path: dir.0.clone(), _lock: File::open(&path).unwrap(), remaining: 1024,
    };
    let device = Device::new(dir.0.clone(), std::sync::Arc::new(MemorySecretStore::default()));
    let mut decoder = Decoder {
        source: &mut source, rows: &Rows::new(), limit: 1024, nodes: 100,
    };
    let mut budget = MAX_HISTORY;
    let mut row = decoder.stream_chat(file, path.metadata().unwrap(), header, &device, &mut budget).unwrap().unwrap();
    assert_eq!(budget, MAX_HISTORY - (8 << 20));
    assert_eq!(fs::read(path).unwrap(), wire);
    row["id"] = "session".into();
    row["messages"][0]["id"] = "turn".into();
    let id = row["messages"][0]["attachments"][0]["localAttachment"].as_str().unwrap().to_owned();
    let store = FileVaultStore::with_device(dir.0.clone(), device);
    let cloud = crate::sync::strip_ai_session_payload_for_sync(std::slice::from_ref(&row));
    assert_eq!(cloud[0]["messages"][0]["attachments"][0], json!({"base64Data":"", "contentUnavailable":true}));
    let restored = crate::sync::restore_local_chat_data(Some(&[row]), Some(&cloud)).unwrap();
    assert_eq!(restored[0]["messages"][0]["attachments"][0]["localAttachment"], id);
    let mut vault = VaultSnapshot::default();
    vault.payload.ai_sessions = Some(restored);
    vault.payload.hosts.push(crate::models::Host { id: "host".into(), ..Default::default() });
    store.save_snapshot(&vault).unwrap();
    let key = generate_backup_key();
    let backup = store.create_backup("manual", 1, &key).unwrap().unwrap();
    vault.payload.ai_sessions = Some(vec![]);
    store.save_snapshot(&vault).unwrap();
    assert!(!dir.0.join(format!("chat-attachment-{id}")).exists());
    let saved = store.read_backup(&backup, &key).unwrap().payload.ai_sessions.unwrap();
    let item = &saved[0]["messages"][0]["attachments"][0];
    assert!(item.get("localAttachment").is_none());
    assert_eq!(item["base64Data"], "A".repeat(8 << 20));
}

#[test]
fn compressed_chat_attachments_share_one_expansion_budget() {
    // V8 array of two 17 MiB base64 strings, each below Electron's file cap.
    let mut wire = vec![0xff, 21, 0xfe];
    wire.resize(15, 0);
    wire.extend([0xff, 16, b'A', 2]);
    for byte in [b'A', b'B'] {
        wire.extend([b'"', 0x80, 0x80, 0xc0, 0x08]);
        wire.resize(wire.len() + (17 << 20), byte);
    }
    wire.extend([b'$', 0, 2]);
    let mut compressed = vec![0xff, 0x11, 2];
    compressed.extend(snap::raw::Encoder::new().compress_vec(&wire).unwrap());
    drop(wire);
    let mut remaining = MAX_HISTORY;
    let mut nodes = 500_000;
    for _ in 0..3 {
        let row = blink::decode(&compressed, &mut remaining, &mut nodes, MAX_CHAT).unwrap();
        assert_eq!(row[1].as_str().unwrap().len(), 17 << 20);
    }
    assert!(blink::decode(&compressed, &mut remaining, &mut nodes, MAX_CHAT).is_err());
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

#[cfg(target_os = "macos")]
fn old_chat(id: &str, updated: u64) -> Value {
    json!({"id":id,"title":id,"scope":{"type":"global"},"agentId":"agent","updatedAt":updated,
        "messages":[{"id":"m","role":"user","content":"测试🐈","timestamp":1}]})
}

#[cfg(target_os = "macos")]
fn legacy_store(root: &Path) -> FileVaultStore {
    let local = root.join("native");
    let memory = Arc::new(MemorySecretStore::default());
    let data = Desktop::open(root.into(), &local, memory.clone(), memory.clone())
        .unwrap()
        .unwrap();
    FileVaultStore {
        desktop: Some(data),
        device: Some(Device::new(local.clone(), memory)),
        root_dir: local,
    }
}

#[cfg(target_os = "macos")]
#[test]
fn legacy_chunks_merge_and_only_marked_disk_sessions_survive_once() {
    let temp = Temp::new();
    let root = &temp.0;
    let dir = root.join("ai-sessions-backup");
    fs::create_dir(&dir).unwrap();
    let backup = json!([old_chat("disk", 5), old_chat("removed", 8)]).to_string();
    fs::write(dir.join("ai-sessions-1.json"), &backup).unwrap();
    fs::write(dir.join("ai-sessions-2.json"), "{").unwrap();
    let mut equal = old_chat("tie", 3);
    equal["title"] = "old".into();
    let chunk = json!([old_chat("split", 2), old_chat("newer", 4), equal]).to_string();
    let (a, b) = chunk.split_at(chunk.find('🐈').unwrap());
    let primary = json!([old_chat("tie", 3), old_chat("newer", 1), null]).to_string();
    db::install_fixture(
        root,
        &[
            ("netcatty_ai_sessions_v1", &primary),
            ("netcatty_ai_sessions_overflow_v1", a),
            ("netcatty_ai_sessions_overflow_v1_2", b),
            (
                "netcatty_ai_sessions_disk_overflow_v1",
                r#"["disk","missing"]"#,
            ),
        ],
    );
    {
        let store = legacy_store(root);
        let mut snapshot = store.load_snapshot().unwrap();
        assert_eq!(
            snapshot.payload.ai_sessions.take().unwrap(),
            vec![
                old_chat("disk", 5),
                old_chat("newer", 4),
                old_chat("tie", 3),
                old_chat("split", 2)
            ]
        );
        assert_eq!(
            snapshot
                .desktop_history_import
                .as_ref()
                .unwrap()
                .skipped_chats,
            2
        );
        snapshot.payload.ai_sessions = Some(vec![]);
        store.save_snapshot(&snapshot).unwrap();
    }
    assert_eq!(
        legacy_store(root)
            .load_snapshot()
            .unwrap()
            .payload
            .ai_sessions,
        Some(vec![])
    );
    assert_eq!(
        fs::read_to_string(dir.join("ai-sessions-1.json")).unwrap(),
        backup
    );
}

#[cfg(target_os = "macos")]
#[test]
fn partial_history_skips_quarantine_stale_primary_and_cleared_generations() {
    let temp = Temp::new();
    let root = &temp.0;
    let dir = root.join("ai-sessions-backup");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("ai-sessions-1.json"),
        json!([old_chat("old", 1)]).to_string(),
    )
    .unwrap();
    fs::write(dir.join("ai-sessions-2.json"), "[]").unwrap();
    let raw = json!([
        old_chat("blocked", 6),
        old_chat("unreadable", 7),
        old_chat("live", 5),
        old_chat("removed", 4),
        old_chat("missing", 3)
    ])
    .to_string();
    db::install_fixture(
        root,
        &[
            ("netcatty_ai_sessions_v1", &raw),
            (
                "netcatty_ai_sessions_disk_overflow_v1",
                r#"["old","blocked","live","missing","unreadable"]"#,
            ),
        ],
    );
    let store = legacy_store(root);
    let mut items = Imported {
        chats: Some(vec![old_chat("live", 1)]),
        unreadable_ids: BTreeSet::from(["unreadable".into()]),
        ..Default::default()
    };
    legacy::recover(
        store.desktop.as_ref().unwrap(),
        &mut items,
        Some(r#"{"quarantinedIds":["blocked"]}"#),
    )
    .unwrap();
    assert_eq!(
        items.chats.unwrap(),
        vec![old_chat("missing", 3), old_chat("live", 1)]
    );
    assert_eq!(items.report.skipped_chats, 1);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "Requires NETCATTY_TEST_ELECTRON. Uses a new temporary profile only."]
fn cleared_electron_store_blocks_legacy_recovery() {
    let generated = Temp::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/electron-idb-check/tests/fixture.cjs");
    assert!(
        std::process::Command::new(std::env::var_os("NETCATTY_TEST_ELECTRON").unwrap())
            .arg(script)
            .arg(&generated.0)
            .arg("--cleared")
            .status()
            .unwrap()
            .success()
    );
    let temp = Temp::new();
    let root = &temp.0;
    fs::rename(generated.0.join("IndexedDB"), root.join("IndexedDB")).unwrap();
    db::install_fixture(
        root,
        &[(
            "netcatty_ai_sessions_v1",
            &json!([old_chat("old", 1)]).to_string(),
        )],
    );
    assert!(Imported::read(root, None).unwrap().migration_completed);
    assert_eq!(
        legacy_store(root)
            .load_snapshot()
            .unwrap()
            .payload
            .ai_sessions,
        Some(vec![])
    );
}

#[cfg(target_os = "macos")]
#[test]
fn missing_or_corrupt_legacy_restores_latest_but_never_after_valid_empty() {
    for (primary, sync, expected) in [
        (None, false, 50),
        (Some("{"), false, 50),
        (None, true, 56),
        (Some("[]"), false, 0),
    ] {
        let temp = Temp::new();
        let root = &temp.0;
        let dir = root.join("ai-sessions-backup");
        fs::create_dir(&dir).unwrap();
        let mut row = old_chat("saved", 20);
        row["messages"] = Value::Array(
            (0..56)
                .map(
                    |n| json!({"id":n.to_string(),"role":"user","content":"content","timestamp":n}),
                )
                .collect(),
        );
        row["contextCompaction"] = json!({"compactedMessageCount":9});
        fs::write(dir.join("ai-sessions-1.json"), json!([row]).to_string()).unwrap();
        fs::write(dir.join("export-2.json"), "[]").unwrap();
        let mut fields = vec![("netcatty_ai_session_message_cap_v1", "50")];
        if sync {
            fields.push(("netcatty_cloud_sync_ai_sessions_v1", r#"{"enabled":true}"#));
        }
        if let Some(value) = primary {
            fields.push(("netcatty_ai_sessions_v1", value));
        }
        db::install_fixture(root, &fields);
        let chats = legacy_store(root)
            .load_snapshot()
            .unwrap()
            .payload
            .ai_sessions
            .unwrap();
        if expected == 0 {
            assert!(chats.is_empty());
            continue;
        }
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0]["messages"].as_array().unwrap().len(), expected);
        assert_eq!(
            chats[0]["contextCompaction"]["compactedMessageCount"],
            if sync { 9 } else { 3 }
        );
    }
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
    let begin = Instant::now();
    assert!(local_storage_until(&temp.0, Some(begin + Duration::from_millis(120))).is_err());
    assert!(begin.elapsed() >= Duration::from_millis(120));
    assert_eq!(snapshot(), before);
    // Same live writer releases while this read waits; both ordinary data and
    // safety checks are still performed after acquiring the real shared lock.
    let release_copy = release.clone();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        fs::write(release_copy, b"release").unwrap();
    });
    let begin = Instant::now();
    let (source, rows) = local_storage_until(&temp.0, Some(begin + Duration::from_secs(3))).unwrap();
    assert!(begin.elapsed() >= Duration::from_millis(100));
    assert_eq!(rows.get(b"_app://netcatty\0\x01netcatty_theme_v1".as_slice()), Some(&b"\x01dark".to_vec()));
    drop(source);
    releaser.join().unwrap();
    assert!(holder.0.wait().unwrap().success());
    assert_eq!(snapshot(), before);
    // Failed checked opens are not treated as lock contention.
    fs::remove_file(dir.join("LOCK")).unwrap();
    std::os::unix::fs::symlink("/nonexistent", dir.join("LOCK")).unwrap();
    let begin = Instant::now();
    assert!(local_storage_until(&temp.0, Some(begin + Duration::from_secs(3))).is_err());
    assert!(begin.elapsed() < Duration::from_secs(1));
}
