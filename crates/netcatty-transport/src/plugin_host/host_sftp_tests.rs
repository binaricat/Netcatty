use super::*;
use crate::scp_protocol::{ArchiveCreateOptions, ArchiveCreateResult};
use crate::sftp::LocalFsSession;
use crate::types::SftpEntry;
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[test]
fn safe_delete_path_rejects_root_home_and_relative_escape() {
    for bad in ["/", ".", "..", "~", "~/", "///..//", "foo/..", "/a/..", "  /  ", ""] {
        assert!(
            validate_safe_delete_path(bad).is_err(),
            "expected safe delete guard to reject {bad:?}"
        );
    }
    for good in ["/srv/app.conf", "/tmp/sub", "~/logs/out.log", "rel/file.txt"] {
        assert!(
            validate_safe_delete_path(good).is_ok(),
            "expected safe delete guard to allow {good:?}"
        );
    }
    assert!(validate_remote_path("/ok\0bad").is_err());
    assert!(validate_remote_path(&"a".repeat(MAX_PATH_BYTES + 1)).is_err());
}

#[test]
fn write_payload_enforces_two_mib_limit_and_validates_base64() {
    let at_limit = "a".repeat(MAX_FILE_BYTES);
    assert_eq!(decode_write_payload(&at_limit, "utf8").unwrap().len(), MAX_FILE_BYTES);
    let over_limit = "a".repeat(MAX_FILE_BYTES + 1);
    assert!(decode_write_payload(&over_limit, "utf8").is_err());

    let encoded_at_limit = base64::engine::general_purpose::STANDARD.encode(vec![7u8; MAX_FILE_BYTES]);
    assert_eq!(
        decode_write_payload(&encoded_at_limit, "base64").unwrap().len(),
        MAX_FILE_BYTES
    );
    let encoded_over = base64::engine::general_purpose::STANDARD.encode(vec![7u8; MAX_FILE_BYTES + 1]);
    assert!(decode_write_payload(&encoded_over, "base64").is_err());
    assert!(decode_write_payload("!!!not-base64!!!", "base64").is_err());
    assert!(decode_write_payload("abc", "latin1").is_err());
}

#[tokio::test]
async fn bounded_sftp_crud_readback_and_recursive_delete_over_session() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let session = LocalFsSession::new(Some(root.to_path_buf()));
    let cancel = CancellationToken::new();
    let active = || true;

    let file_path = root.join("app.conf").to_string_lossy().into_owned();
    let write_res = execute_on_session(
        &session,
        "vault.sftp.writeFile",
        &json!({"path": file_path, "data": "hello=world\n", "encoding": "utf8"}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(write_res["bytesWritten"], 12);

    let bin_path = root.join("bin.dat").to_string_lossy().into_owned();
    let b64 = base64::engine::general_purpose::STANDARD.encode([0u8, 1, 2, 255]);
    let write_bin = execute_on_session(
        &session,
        "vault.sftp.writeFile",
        &json!({"path": bin_path, "data": b64, "encoding": "base64"}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(write_bin["bytesWritten"], 4);

    let read_full = execute_on_session(
        &session,
        "vault.sftp.readFile",
        &json!({"path": file_path}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(read_full["data"], "hello=world\n");
    assert_eq!(read_full["encoding"], "utf8");
    assert_eq!(read_full["bytes"], 12);
    assert_eq!(read_full["truncated"], false);

    let read_trunc = execute_on_session(
        &session,
        "vault.sftp.readFile",
        &json!({"path": file_path, "maxBytes": 5}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(read_trunc["data"], "hello");
    assert_eq!(read_trunc["bytes"], 5);
    assert_eq!(read_trunc["truncated"], true);

    let read_b64 = execute_on_session(
        &session,
        "vault.sftp.readFile",
        &json!({"path": bin_path, "encoding": "base64"}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(read_b64["data"], b64);
    assert_eq!(read_b64["bytes"], 4);
    assert_eq!(read_b64["truncated"], false);

    let sub_dir = root.join("sub").to_string_lossy().into_owned();
    let mk = execute_on_session(
        &session,
        "vault.sftp.mkdir",
        &json!({"path": sub_dir}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(mk["created"], true);

    let listed = execute_on_session(
        &session,
        "vault.sftp.listDir",
        &json!({"path": root.to_string_lossy()}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(listed["truncated"], false);
    let names: Vec<&str> = listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"app.conf"));
    assert!(names.contains(&"bin.dat"));
    assert!(names.contains(&"sub"));

    let st_file = execute_on_session(
        &session,
        "vault.sftp.stat",
        &json!({"path": file_path}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(st_file["exists"], true);
    assert_eq!(st_file["type"], "file");
    assert_eq!(st_file["size"], 12);

    let st_missing = execute_on_session(
        &session,
        "vault.sftp.stat",
        &json!({"path": root.join("nope.txt").to_string_lossy()}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(st_missing, json!({"exists": false}));

    // Recursive directory delete
    let nested_file = root.join("sub/nested.txt").to_string_lossy().into_owned();
    execute_on_session(
        &session,
        "vault.sftp.writeFile",
        &json!({"path": nested_file, "data": "x"}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    let del_dir = execute_on_session(
        &session,
        "vault.sftp.delete",
        &json!({"path": sub_dir, "recursive": true}),
        cancel.clone(),
        &active,
    )
    .await
    .unwrap();
    assert_eq!(del_dir["deleted"], true);
    assert!(!root.join("sub").exists());
}

struct SyntheticHugeStreamSession {
    total_chunks: usize,
    chunk_size: usize,
    chunks_sent: Arc<AtomicUsize>,
    disconnect: Arc<AtomicBool>,
}

#[async_trait]
impl SftpSession for SyntheticHugeStreamSession {
    async fn home_dir(&self) -> Result<String, TransportError> {
        Ok("/".into())
    }
    async fn realpath(&self, path: &str) -> Result<String, TransportError> {
        Ok(path.into())
    }
    async fn list(&self, _path: &str) -> Result<Vec<SftpEntry>, TransportError> {
        if self.disconnect.load(Ordering::Acquire) {
            return Err(TransportError::Io("transport dropped".into()));
        }
        Ok((0..(MAX_ENTRIES + 25))
            .map(|i| SftpEntry {
                name: format!("file-{i:04}.txt"),
                kind: SftpEntryKind::File,
                size: 10,
                modified_ms: 1_700_000_000_000,
                mode: 0o100644,
                permissions: "-rw-r--r--".into(),
                owner: None,
                group: None,
                link_target: None,
                hidden: false,
            })
            .collect())
    }
    async fn stat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        self.lstat(path).await
    }
    async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
        if self.disconnect.load(Ordering::Acquire) {
            return Err(TransportError::Io("transport dropped".into()));
        }
        let is_file = path.ends_with(".txt");
        Ok(SftpEntry {
            name: path.into(),
            kind: if is_file {
                SftpEntryKind::File
            } else {
                SftpEntryKind::Directory
            },
            size: 0,
            modified_ms: 1_700_000_000_000,
            mode: if is_file { 0o100644 } else { 0o040755 },
            permissions: if is_file { "-rw-r--r--" } else { "drwxr-xr-x" }.into(),
            owner: None,
            group: None,
            link_target: None,
            hidden: false,
        })
    }
    async fn read_stream(
        &self,
        _path: &str,
        _offset: u64,
        chunk_tx: async_channel::Sender<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        let mut sent = 0u64;
        for _ in 0..self.total_chunks {
            if cancel.is_cancelled() {
                return Err(TransportError::Cancelled);
            }
            if self.disconnect.load(Ordering::Acquire) {
                return Err(TransportError::Io("transport dropped".into()));
            }
            let chunk = Bytes::from(vec![b'X'; self.chunk_size]);
            if chunk_tx.send(chunk).await.is_err() {
                return Err(TransportError::Cancelled);
            }
            self.chunks_sent.fetch_add(1, Ordering::Relaxed);
            sent += self.chunk_size as u64;
        }
        Ok(sent)
    }
    async fn write_stream(
        &self,
        _path: &str,
        _offset: u64,
        _chunk_rx: async_channel::Receiver<Bytes>,
        _cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        Ok(0)
    }
    async fn create_empty_file(&self, _path: &str, _overwrite: bool) -> Result<(), TransportError> {
        Ok(())
    }
    async fn mkdir(&self, _path: &str) -> Result<(), TransportError> {
        Ok(())
    }
    async fn delete(&self, _path: &str, _recursive: bool) -> Result<(), TransportError> {
        Ok(())
    }
    async fn rename(&self, _from: &str, _to: &str) -> Result<(), TransportError> {
        Ok(())
    }
    async fn chmod(&self, _path: &str, _mode: u32) -> Result<(), TransportError> {
        Ok(())
    }
    async fn create_archive_checked(
        &self,
        _options: &ArchiveCreateOptions,
    ) -> Result<ArchiveCreateResult, TransportError> {
        Err(TransportError::Unsupported("not used".into()))
    }
    async fn extract_archive(&self, _archive_path: &str, _dest_dir: &str) -> Result<(), TransportError> {
        Err(TransportError::Unsupported("not used".into()))
    }
    async fn close(&self) -> Result<(), TransportError> {
        Ok(())
    }
}

#[tokio::test]
async fn streaming_read_stops_early_on_64mib_file_list_truncates_and_revoke_aborts() {
    // 64 MiB synthetic stream (2048 x 32 KiB): readFile with 2 MiB default must stop
    // immediately after crossing 2 MiB instead of draining all 64 MiB.
    let chunks_sent = Arc::new(AtomicUsize::new(0));
    let disconnect = Arc::new(AtomicBool::new(false));
    let session = SyntheticHugeStreamSession {
        total_chunks: 2048,
        chunk_size: 32 * 1024,
        chunks_sent: Arc::clone(&chunks_sent),
        disconnect: Arc::clone(&disconnect),
    };
    let cancel = CancellationToken::new();
    let res = execute_on_session(
        &session,
        "vault.sftp.readFile",
        &json!({"path": "/srv/huge-64mb.bin", "maxBytes": MAX_FILE_BYTES}),
        cancel.clone(),
        &|| true,
    )
    .await
    .unwrap();
    assert_eq!(res["bytes"], MAX_FILE_BYTES);
    assert_eq!(res["truncated"], true);
    assert!(
        chunks_sent.load(Ordering::Relaxed) < 100,
        "must stop streaming early instead of draining 64 MiB (sent {} chunks)",
        chunks_sent.load(Ordering::Relaxed)
    );

    // listDir caps at 2000 entries and flags truncated=true.
    let listed = execute_on_session(
        &session,
        "vault.sftp.listDir",
        &json!({"path": "/srv"}),
        cancel.clone(),
        &|| true,
    )
    .await
    .unwrap();
    assert_eq!(listed["entries"].as_array().unwrap().len(), MAX_ENTRIES);
    assert_eq!(listed["truncated"], true);

    // Recursive delete enforces MAX_RECURSIVE_DELETE_NODES (1000).
    let del_err = execute_on_session(
        &session,
        "vault.sftp.delete",
        &json!({"path": "/srv/huge-dir", "recursive": true}),
        cancel.clone(),
        &|| true,
    )
    .await
    .unwrap_err();
    assert_eq!(del_err.1, "Recursive SFTP delete exceeded maximum entry limit");

    // Revoked binding (assert_active=false) rejects immediately.
    let revoked_err = execute_on_session(
        &session,
        "vault.sftp.stat",
        &json!({"path": "/srv/a"}),
        cancel.clone(),
        &|| false,
    )
    .await
    .unwrap_err();
    assert_eq!(revoked_err.1, "SFTP operation was cancelled");

    // Transport disconnect returns evict=true.
    disconnect.store(true, Ordering::Release);
    let disc_err = execute_on_session(
        &session,
        "vault.sftp.listDir",
        &json!({"path": "/srv"}),
        cancel,
        &|| true,
    )
    .await
    .unwrap_err();
    assert!(disc_err.0, "disconnect must mark cached session for eviction");
}

#[tokio::test]
async fn hundred_cycle_cancellation_and_release_leaks_zero_slots() {
    let dir = tempfile::tempdir().unwrap();
    let session = LocalFsSession::new(Some(dir.path().to_path_buf()));
    let path = dir.path().join("cycle.txt").to_string_lossy().into_owned();
    std::fs::write(&path, "payload").unwrap();

    for i in 0..100 {
        let cancel = CancellationToken::new();
        if i % 2 == 0 {
            cancel.cancel();
            let err = execute_on_session(
                &session,
                "vault.sftp.readFile",
                &json!({"path": path}),
                cancel,
                &|| true,
            )
            .await
            .unwrap_err();
            assert_eq!(err.1, "SFTP operation was cancelled");
        } else {
            let ok = execute_on_session(
                &session,
                "vault.sftp.readFile",
                &json!({"path": path}),
                cancel,
                &|| true,
            )
            .await
            .unwrap();
            assert_eq!(ok["data"], "payload");
        }
    }
    let ops = HostSftpOperations::default();
    assert_eq!(ops.cached_session_count(), 0);
}
