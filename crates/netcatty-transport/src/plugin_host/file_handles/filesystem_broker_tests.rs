use super::*;
use crate::plugin_host::file_handles::PluginFiles;

fn canonical_str(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

fn exact_ctx(perm: &str, path: &str) -> FilesystemAuthContext {
    FilesystemAuthContext::new(
        perm,
        FilesystemResourceKind::Exact,
        path,
        None,
        CancellationToken::new(),
    )
}

fn dir_ctx(path: &str) -> FilesystemAuthContext {
    FilesystemAuthContext::new(
        "filesystem.read",
        FilesystemResourceKind::Directory,
        path,
        None,
        CancellationToken::new(),
    )
}

#[test]
fn read_stat_and_write_enforce_overwrite_regular_file_and_canonical_base64() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.txt");
    fs::write(&file, b"hello world").unwrap();
    let cpath = canonical_str(&file);
    let broker = PluginFilesystemBroker::new();

    // readFile utf8 + base64 + maxBytes cap
    let read_utf8 = broker
        .dispatch_rpc(
            "filesystem.readFile",
            &json!({ "path": cpath, "encoding": "utf8", "maxBytes": 64 }),
            &exact_ctx("filesystem.read", &cpath),
        )
        .unwrap();
    assert_eq!(read_utf8["data"], "hello world");

    let read_b64 = broker
        .read_file(
            &json!({ "path": cpath, "encoding": "base64" }),
            &exact_ctx("filesystem.read", &cpath),
        )
        .unwrap();
    assert_eq!(read_b64["data"], BASE64.encode(b"hello world"));

    // Exceeding maxBytes is rejected
    assert!(broker
        .read_file(
            &json!({ "path": cpath, "maxBytes": 4 }),
            &exact_ctx("filesystem.read", &cpath),
        )
        .is_err());

    // stat returns kind/size/modifiedAt
    let st = broker
        .dispatch_rpc(
            "filesystem.stat",
            &json!({ "path": cpath }),
            &exact_ctx("filesystem.read", &cpath),
        )
        .unwrap();
    assert_eq!(st["kind"], "file");
    assert_eq!(st["size"], 11);

    // writeFile MUST reject overwrite=false or omitted overwrite
    assert!(broker
        .write_file(
            &json!({ "path": cpath, "data": "new" }),
            &exact_ctx("filesystem.write", &cpath),
        )
        .is_err());
    assert!(broker
        .write_file(
            &json!({ "path": cpath, "data": "new", "overwrite": false }),
            &exact_ctx("filesystem.write", &cpath),
        )
        .is_err());

    // writeFile MUST reject non-existent files even with overwrite=true
    let missing = format!("{}/does-not-exist.txt", canonical_str(dir.path()));
    assert!(broker
        .write_file(
            &json!({ "path": missing, "data": "new", "overwrite": true }),
            &exact_ctx("filesystem.write", &missing),
        )
        .is_err());

    // writeFile MUST reject non-canonical base64
    assert!(broker
        .write_file(
            &json!({ "path": cpath, "encoding": "base64", "data": "aGVsbG8= ", "overwrite": true }),
            &exact_ctx("filesystem.write", &cpath),
        )
        .is_err());

    // writeFile succeeds with overwrite=true on existing regular file
    let res = broker
        .dispatch_rpc(
            "filesystem.writeFile",
            &json!({ "path": cpath, "data": "updated!", "overwrite": true }),
            &exact_ctx("filesystem.write", &cpath),
        )
        .unwrap();
    assert!(res.is_null());
    assert_eq!(fs::read_to_string(&file).unwrap(), "updated!");
}

#[test]
fn directory_enumeration_requires_adapter_sorts_en_and_caps_at_1000() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("zebra.txt"), b"z").unwrap();
    fs::write(dir.path().join("alpha.txt"), b"a").unwrap();
    fs::create_dir(dir.path().join("Beta")).unwrap();
    let cdir = canonical_str(dir.path());

    // Without adapter -> unsupported (fail-closed)
    let without = PluginFilesystemBroker::new();
    assert!(!without.supports_directory_enumeration());
    let err = without
        .read_directory(&json!({ "path": cdir }), &dir_ctx(&cdir))
        .unwrap_err();
    assert!(matches!(err, TransportError::Unsupported(_)));

    // With OS directory adapter -> sorted en entries
    let broker = PluginFilesystemBroker::new().with_os_directory_adapter();
    assert!(broker.supports_directory_enumeration());

    // Exact resourceKind must NOT satisfy readDirectory (requires Directory kind)
    assert!(broker
        .read_directory(
            &json!({ "path": cdir }),
            &exact_ctx("filesystem.read", &cdir),
        )
        .is_err());

    let listed = broker
        .dispatch_rpc(
            "filesystem.readDirectory",
            &json!({ "path": cdir }),
            &dir_ctx(&cdir),
        )
        .unwrap();
    let entries = listed["entries"].as_array().unwrap();
    let names: Vec<&str> = entries
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["alpha.txt", "Beta", "zebra.txt"]);
    assert_eq!(entries[0]["kind"], "file");
    assert_eq!(entries[1]["kind"], "directory");
    assert_eq!(entries[2]["kind"], "file");

    // > 1,000 entries fails cleanly
    let big = tempfile::tempdir().unwrap();
    for i in 0..=MAX_DIRECTORY_ENTRIES {
        fs::File::create(big.path().join(format!("f_{i:04}"))).unwrap();
    }
    let cbig = canonical_str(big.path());
    let err = broker
        .read_directory(&json!({ "path": cbig }), &dir_ctx(&cbig))
        .unwrap_err();
    assert!(err.to_string().contains("too many entries"));
}

#[test]
fn blocks_protected_host_audit_plugin_and_conversation_directories() {
    let root = tempfile::tempdir().unwrap();
    let plugins_root = root.path().join("plugins");
    let audit_dir = plugins_root.join("audit");
    let conv_dir = root.path().join("conversations");
    fs::create_dir_all(&audit_dir).unwrap();
    fs::create_dir_all(&conv_dir).unwrap();

    let audit_file = audit_dir.join("plugin.json");
    let conv_file = conv_dir.join("chat.json");
    fs::write(&audit_file, b"{}").unwrap();
    fs::write(&conv_file, b"{}").unwrap();

    let broker = PluginFilesystemBroker::for_plugins_root(&plugins_root)
        .with_protected_directories([root.path().join("extra-protected-dir")])
        .with_protected_read_directories([conv_dir.clone()])
        .with_protected_files([root.path().join("host.lock")])
        .with_os_directory_adapter();
    assert_eq!(
        FILESYSTEM_DIRECTORY_ENUMERATION_FEATURE,
        "filesystem.directory-enumeration"
    );
    let read_desc = broker
        .describe_read_authorization(&json!({ "path": canonical_str(&audit_dir) }), FilesystemResourceKind::Directory)
        .unwrap();
    assert_eq!(read_desc["permission"], "filesystem.read");
    assert_eq!(read_desc["resourceKinds"][0], "directory");
    let write_desc = broker
        .describe_write_authorization(
            &json!({ "path": canonical_str(&audit_file), "data": "ok", "overwrite": true }),
        )
        .unwrap();
    assert_eq!(write_desc["permission"], "filesystem.write");
    assert_eq!(write_desc["resourceKinds"][0], "exact");

    let c_audit = canonical_str(&audit_file);
    let c_conv = canonical_str(&conv_file);
    let c_audit_dir = canonical_str(&audit_dir);

    assert!(matches!(
        broker.read_file(&json!({ "path": c_audit }), &exact_ctx("filesystem.read", &c_audit)),
        Err(TransportError::PermissionDenied(_))
    ));
    assert!(matches!(
        broker.write_file(
            &json!({ "path": c_audit, "data": "pwn", "overwrite": true }),
            &exact_ctx("filesystem.write", &c_audit),
        ),
        Err(TransportError::PermissionDenied(_))
    ));
    assert!(matches!(
        broker.read_file(&json!({ "path": c_conv }), &exact_ctx("filesystem.read", &c_conv)),
        Err(TransportError::PermissionDenied(_))
    ));
    assert!(matches!(
        broker.read_directory(&json!({ "path": c_audit_dir }), &dir_ctx(&c_audit_dir)),
        Err(TransportError::PermissionDenied(_))
    ));
}

#[test]
fn enforces_scope_expiry_revocation_and_file_handle_integration() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scoped.txt");
    let other = dir.path().join("other.txt");
    fs::write(&file, b"secret-a").unwrap();
    fs::write(&other, b"secret-b").unwrap();
    let c_file = canonical_str(&file);
    let c_other = canonical_str(&other);
    let broker = PluginFilesystemBroker::new();

    // Scope mismatch (authorized for c_file, requesting c_other)
    assert!(matches!(
        broker.read_file(
            &json!({ "path": c_other }),
            &exact_ctx("filesystem.read", &c_file),
        ),
        Err(TransportError::PermissionDenied(_))
    ));

    // Expired authorization
    let expired = FilesystemAuthContext::new(
        "filesystem.read",
        FilesystemResourceKind::Exact,
        &c_file,
        Some(1_000),
        CancellationToken::new(),
    )
    .with_clock_ms(1_000);
    assert!(matches!(
        broker.read_file(&json!({ "path": c_file }), &expired),
        Err(TransportError::PermissionDenied(_))
    ));

    // Revoked authorization
    let revocable = exact_ctx("filesystem.read", &c_file);
    revocable.revoke();
    assert!(matches!(
        broker.read_file(&json!({ "path": c_file }), &revocable),
        Err(TransportError::PermissionDenied(_))
    ));

    // Reusing PluginFiles handle lease -> works while active, fails once closed
    let files = PluginFiles::new(
        dir.path(),
        "org.example.fs",
        "gen1",
        CancellationToken::new(),
    );
    let handle_id = files.selected(&file).unwrap();
    let access = files.access(&handle_id).unwrap();
    let handle_ctx = FilesystemAuthContext::from_file_access(&access, "filesystem.read", None).unwrap();
    assert_eq!(
        broker
            .read_file(&json!({ "path": c_file }), &handle_ctx)
            .unwrap()["data"],
        "secret-a"
    );
    files.close(&handle_id);
    assert!(matches!(
        broker.read_file(&json!({ "path": c_file }), &handle_ctx),
        Err(TransportError::Cancelled)
    ));
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_and_detects_directory_dev_ino_swap() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.txt");
    let link = dir.path().join("link.txt");
    fs::write(&target, b"real").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let broker = PluginFilesystemBroker::new().with_os_directory_adapter();
    let link_str = link.to_str().unwrap().to_owned();
    // Even if lexical path was authorized, realpath resolves to target != link_str -> denied!
    assert!(matches!(
        broker.read_file(
            &json!({ "path": link_str }),
            &exact_ctx("filesystem.read", &link_str),
        ),
        Err(TransportError::PermissionDenied(_))
    ));

    // Directory adapter returning swapped (dev, ino) after open is rejected
    struct SwappingDirHandle {
        first: FileIdentity,
        second: FileIdentity,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl SecureDirectoryHandle for SwappingDirHandle {
        fn stat(&self) -> Result<FileIdentity, TransportError> {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(if n == 0 { self.first } else { self.second })
        }
        fn read_entries(&self, _: usize) -> Result<Vec<DirectoryEntry>, TransportError> {
            Ok(vec![])
        }
    }
    struct SwappingAdapter(FileIdentity);
    impl SecureDirectoryAdapter for SwappingAdapter {
        fn open_directory(
            &self,
            _: &Path,
        ) -> Result<Box<dyn SecureDirectoryHandle>, TransportError> {
            let mut swapped = self.0;
            swapped.ino = swapped.ino.wrapping_add(1);
            Ok(Box::new(SwappingDirHandle {
                first: self.0,
                second: swapped,
                calls: std::sync::atomic::AtomicUsize::new(0),
            }))
        }
    }
    let real_id = FileIdentity::from_metadata(&fs::symlink_metadata(dir.path()).unwrap());
    let swap_broker =
        PluginFilesystemBroker::new().with_directory_adapter(Arc::new(SwappingAdapter(real_id)));
    let cdir = canonical_str(dir.path());
    assert!(matches!(
        swap_broker.read_directory(&json!({ "path": cdir }), &dir_ctx(&cdir)),
        Err(TransportError::PermissionDenied(_))
    ));
}
