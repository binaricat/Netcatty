use std::sync::Arc;
use std::time::{Duration, Instant};

use netcatty_transport::sftp::LocalFsSession;
use netcatty_transport::ssh::InMemoryHostKeyStore;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::*;

#[cfg(all(unix, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn sftp_approval_is_bound_to_the_submitted_generation_even_after_reconnect() {
    use crate::shell::{TerminalConfig, TerminalLaunchSpec, WorkTabItem, WorkTabKind};
    use crate::shell::ui_test_support::{offline_window, wait};
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let bridge = ui.update(|_, cx| shell.update(cx, |s, cx| {
        s.tabs.push(WorkTabItem {
            id: "work".into(), title: "work".into(), kind: WorkTabKind::Local,
            distro: None, host_id: None, address: None, status: crate::model::SessionStatus::Connected,
        });
        s.workspace_controller.open_workspace_session(
            "work", "term", "term", "local",
            TerminalLaunchSpec::Local(netcatty_transport::LocalPtyConfig {
                program: Some("/bin/cat".into()), ..Default::default()
            }), None, TerminalConfig::default(), cx,
        );
        s.side_panel_state.ai.read_tools.clone().unwrap()
    }));
    let connected = |ui: &mut gpui_kit::VisualTestContext| ui.update(|_, cx| {
        shell.read(cx).session_status("term", cx) == Some(SessionStatus::Connected)
    });
    wait(&mut ui, "first connection", connected);
    let old = ui.update(|_, cx| bridge.sftp_turn("work", cx).unwrap());
    ui.update(|_, cx| {
        assert!(old.current("term", cx));
        assert!(shell.update(cx, |s, cx| s.workspace_controller.sessions.reconnect_session("term", cx)));
    });
    wait(&mut ui, "replacement connection", connected);
    ui.update(|_, cx| {
        assert!(!old.current("term", cx));
        let fresh = bridge.sftp_turn("work", cx).unwrap();
        let prepare = |turn: &SftpTurn| shell.read(cx).prepare_sftp_job(
            Some(turn), "work", "sftp_write_file", &json!({"sessionId":"term"}),
            CancellationToken::new(), cx,
        );
        assert_eq!(prepare(&old).err().as_deref(), Some(SFTP_EXPIRED));
        assert!(prepare(&fresh).is_ok());
        shell.update(cx, |s, _| s.workspace_controller.sessions.close_session("term"));
        assert!(!fresh.current("term", cx));
    });
}

fn job(controller: Arc<LiveSftpController>, name: &str, arguments: Value) -> SftpJob {
    SftpJob {
        _reservation: None,
        recheck: None,
        controller,
        fs_key: "box".into(),
        attach: None,
        name: name.into(),
        arguments,
        cancel: CancellationToken::new(),
    }
}

#[tokio::test]
async fn sftp_tools_list_write_read_move_and_transfer_a_local_tree() {
    let root = tempfile::tempdir().unwrap();
    let controller = Arc::new(LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new())));
    controller.register_session("box", "box", Arc::new(LocalFsSession::new(Some(root.path().to_path_buf()))));
    let dir = root.path().to_string_lossy().to_string();
    let file = root.path().join("note.txt");
    let file_path = file.to_string_lossy().to_string();

    let home = execute_sftp_tool(job(controller.clone(), "sftp_home", json!({"sessionId": "s"}))).await;
    assert_eq!(home["path"], dir);

    let written = execute_sftp_tool(job(
        controller.clone(),
        "sftp_write_file",
        json!({"sessionId": "s", "path": file_path, "content": "alpha"}),
    ))
    .await;
    assert_eq!(written["ok"], true);
    assert!(written["bytesWritten"].as_u64().unwrap() > 0);

    let listed = execute_sftp_tool(job(
        controller.clone(),
        "sftp_list",
        json!({"sessionId": "s", "path": dir}),
    ))
    .await;
    let note = listed["entries"].as_array().unwrap().iter().find(|entry| entry["name"] == "note.txt").unwrap();
    assert_eq!(note["size"], 5);
    assert_eq!(note["permissions"].as_str().unwrap().len(), 9);
    let modified = chrono::DateTime::parse_from_rfc3339(note["lastModified"].as_str().unwrap()).unwrap();
    assert!(modified.timestamp() > 0);

    let read = execute_sftp_tool(job(
        controller.clone(),
        "sftp_read_file",
        json!({"sessionId": "s", "path": file_path}),
    ))
    .await;
    assert_eq!(read["content"], "alpha");

    let mode = execute_sftp_tool(job(
        controller.clone(),
        "sftp_chmod",
        json!({"sessionId": "s", "path": file_path, "mode": "640"}),
    ))
    .await;
    assert_eq!(mode["mode"], "0640");
    let stat = execute_sftp_tool(job(
        controller.clone(),
        "sftp_stat",
        json!({"sessionId": "s", "path": file_path}),
    ))
    .await;
    assert_eq!(stat["kind"], "file");
    assert_eq!(stat["sizeKnown"], true);
    assert_eq!(stat["lastModified"].as_i64().unwrap(), modified.timestamp_millis());
    assert!(stat["mode"].as_str().unwrap().ends_with("640"));

    let folder = root.path().join("nested");
    let folder_path = folder.to_string_lossy().to_string();
    assert_eq!(
        execute_sftp_tool(job(controller.clone(), "sftp_mkdir", json!({"sessionId": "s", "path": folder_path})))
            .await["ok"],
        true
    );
    let moved = root.path().join("nested").join("note.txt");
    let moved_path = moved.to_string_lossy().to_string();
    assert_eq!(
        execute_sftp_tool(job(
            controller.clone(),
            "sftp_rename",
            json!({"sessionId": "s", "oldPath": file_path, "newPath": moved_path}),
        ))
        .await["ok"],
        true
    );

    let download = root.path().join("copy.txt");
    let download_path = download.to_string_lossy().to_string();
    let saved = execute_sftp_tool(job(
        controller.clone(),
        "sftp_download",
        json!({"sessionId": "s", "remotePath": moved_path, "localPath": download_path}),
    ))
    .await;
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(std::fs::read_to_string(&download).unwrap(), "alpha");

    let upload = root.path().join("uploaded.txt");
    std::fs::write(&upload, "beta").unwrap();
    let upload_path = upload.to_string_lossy().to_string();
    let remote_upload = root.path().join("from-upload.txt");
    let remote_upload_path = remote_upload.to_string_lossy().to_string();
    // The source and destination are the same local tree; upload still goes through the tool.
    let uploaded = execute_sftp_tool(job(
        controller.clone(),
        "sftp_upload",
        json!({"sessionId": "s", "localPath": upload_path, "remotePath": remote_upload_path}),
    ))
    .await;
    assert_eq!(uploaded["ok"], true, "{uploaded}");

    assert_eq!(
        execute_sftp_tool(job(controller.clone(), "sftp_delete", json!({"sessionId": "s", "path": moved_path})))
            .await["ok"],
        true
    );
    assert!(execute_sftp_tool(job(controller.clone(), "sftp_list", json!({}))).await["ok"] == false);
    let mut cancelled = job(controller.clone(), "sftp_write_file", json!({"sessionId": "s", "path": file_path, "content": "late"}));
    cancelled.cancel.cancel();
    let blocked = execute_sftp_tool(cancelled).await;
    assert_eq!(blocked["error"], "Turn stopped.");
    assert!(!file.exists());
    std::fs::write(root.path().join("report"), "keep").unwrap();
    let spaced = root.path().join("report ");
    std::fs::write(&spaced, "drop").unwrap();
    let spaced_path = spaced.to_string_lossy().to_string();
    assert_eq!(
        execute_sftp_tool(job(controller.clone(), "sftp_delete", json!({"sessionId": "s", "path": spaced_path}))).await["ok"],
        true
    );
    assert_eq!(std::fs::read_to_string(root.path().join("report")).unwrap(), "keep");
    assert!(!spaced.exists());

    let logs = root.path().join("logs");
    std::fs::create_dir(&logs).unwrap();
    std::fs::write(logs.join("a.txt"), "z").unwrap();
    let listed = execute_sftp_tool(job(
        controller.clone(),
        "sftp_list",
        json!({"sessionId": "s", "path": "logs"}),
    ))
    .await;
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["entries"][0]["name"], "a.txt");
    let dot = execute_sftp_tool(job(
        controller.clone(),
        "sftp_list",
        json!({"sessionId": "s", "path": "."}),
    ))
    .await;
    assert!(dot["entries"].as_array().unwrap().iter().any(|entry| entry["name"] == "logs"), "{dot}");

    #[cfg(unix)]
    {
        let dangling = root.path().join("dangling");
        std::os::unix::fs::symlink("missing-target", &dangling).unwrap();
        let dangling_path = dangling.to_string_lossy().to_string();
        assert_eq!(
            execute_sftp_tool(job(controller.clone(), "sftp_delete", json!({"sessionId": "s", "path": dangling_path}))).await["ok"],
            true
        );
        assert!(std::fs::symlink_metadata(&dangling).is_err());

        let kept = root.path().join("keep-dir");
        std::fs::create_dir(&kept).unwrap();
        std::fs::write(kept.join("inside.txt"), "stay").unwrap();
        let dir_link = root.path().join("dir-link");
        std::os::unix::fs::symlink(&kept, &dir_link).unwrap();
        let dir_link_path = dir_link.to_string_lossy().to_string();
        assert_eq!(
            execute_sftp_tool(job(controller.clone(), "sftp_delete", json!({"sessionId": "s", "path": dir_link_path}))).await["ok"],
            true
        );
        assert_eq!(std::fs::read_to_string(kept.join("inside.txt")).unwrap(), "stay");
        assert!(std::fs::symlink_metadata(&dir_link).is_err());
    }

    let parent = CancellationToken::new();
    let limited = controller
        .read_text_file_until("box", &remote_upload_path, 3, parent.clone())
        .await;
    assert!(limited.is_err(), "{limited:?}");
    assert!(!parent.is_cancelled());
}

#[test]
fn close_ownership_and_reconnect_budget_follow_the_chat_incident() {
    let mut owned = OpenedSessionOwnership::default();
    assert!(owned.validate("chat", "s").is_err());
    assert!(owned.register("chat", "s"));
    assert!(owned.validate("chat", "s").is_ok());
    assert!(owned.validate("other", "s").is_err());
    owned.forget_session("s");
    assert!(owned.validate("chat", "s").is_err());

    let mut budget = ReconnectBudget::default();
    let start = Instant::now();
    assert_eq!(budget.gate("s", start), ReconnectGate::Proceed);
    assert!(budget.reserve("s", start).is_none());
    assert!(matches!(budget.gate("s", start), ReconnectGate::Wait { .. }));
    assert_eq!(budget.gate("s", start + Duration::from_secs(2)), ReconnectGate::Proceed);
    budget.reserve("s", start + Duration::from_secs(2));
    budget.reserve("s", start + Duration::from_secs(7));
    assert_eq!(budget.gate("s", start + Duration::from_secs(20)), ReconnectGate::Denied);
    budget.clear("s");
    budget.reserve("s", start);
    assert_eq!(budget.gate("s", start + Duration::from_secs(120)), ReconnectGate::Denied);
    let previous = budget.reserve("other", start);
    budget.restore("other", previous);
    assert_eq!(budget.gate("other", start), ReconnectGate::Proceed);
}

#[tokio::test]
async fn remote_write_stopped_during_stat_does_not_open_the_file() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use netcatty_transport::types::SftpEntry;
    use tokio::sync::Notify;

    struct GateSession {
        arrived: Arc<Notify>,
        release: Arc<Notify>,
        opened: Arc<AtomicBool>,
    }

    #[async_trait::async_trait]
    impl SftpSession for GateSession {
        async fn home_dir(&self) -> Result<String, TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn realpath(&self, _: &str) -> Result<String, TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn list(&self, _: &str) -> Result<Vec<netcatty_transport::types::SftpEntry>, TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn stat(&self, _: &str) -> Result<SftpEntry, TransportError> {
            self.arrived.notify_one();
            self.release.notified().await;
            Err(TransportError::NotFound("absent".into()))
        }
        async fn lstat(&self, path: &str) -> Result<SftpEntry, TransportError> {
            self.stat(path).await
        }
        async fn read_stream(
            &self,
            _: &str,
            _: u64,
            _: async_channel::Sender<bytes::Bytes>,
            _: CancellationToken,
        ) -> Result<u64, TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn write_stream(
            &self,
            _: &str,
            _: u64,
            _: async_channel::Receiver<bytes::Bytes>,
            _: CancellationToken,
        ) -> Result<u64, TransportError> {
            self.opened.store(true, Ordering::SeqCst);
            Err(TransportError::Io("opened".into()))
        }
        async fn create_empty_file(&self, _: &str, _: bool) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn mkdir(&self, _: &str) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn delete(&self, _: &str, _: bool) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn rename(&self, _: &str, _: &str) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn chmod(&self, _: &str, _: u32) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn create_archive_checked(
            &self,
            _: &netcatty_transport::scp_protocol::ArchiveCreateOptions,
        ) -> Result<netcatty_transport::scp_protocol::ArchiveCreateResult, TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn extract_archive(&self, _: &str, _: &str) -> Result<(), TransportError> {
            Err(TransportError::Unsupported("unused".into()))
        }
        async fn close(&self) -> Result<(), TransportError> {
            Ok(())
        }
    }

    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let opened = Arc::new(AtomicBool::new(false));
    let controller = Arc::new(LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new())));
    controller.register_session(
        "box",
        "box",
        Arc::new(GateSession {
            arrived: Arc::clone(&arrived),
            release: Arc::clone(&release),
            opened: Arc::clone(&opened),
        }),
    );
    let pending = job(
        controller,
        "sftp_write_file",
        json!({"sessionId": "s", "path": "/remote/note.txt", "content": "late"}),
    );
    let cancel = pending.cancel.clone();
    let waiting = arrived.notified();
    let run = tokio::spawn(async move { execute_sftp_tool(pending).await });
    waiting.await;
    cancel.cancel();
    release.notify_one();
    let blocked = run.await.unwrap();
    assert_eq!(blocked["error"], "Turn stopped.");
    assert!(!opened.load(Ordering::SeqCst));
}

#[test]
fn mode_parser_accepts_octal_and_rejects_decimal_text() {
    assert_eq!(parse_mode("755").unwrap(), 0o755);
    assert!(parse_mode("999").is_err());
    assert!(parse_mode("").is_err());
}

#[tokio::test]
async fn catty_sftp_loopback_reuses_channel_across_parallel_reads_and_cancels_stalled_stat() {
    use netcatty_transport::ssh::InMemoryHostKeyStore;
    use netcatty_transport::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId};
    use russh_sftp::protocol::{
        Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString,
        Status, StatusCode, Version,
    };
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[derive(Clone)]
    struct LoopbackSftp {
        subsystem_opens: Arc<AtomicUsize>,
        open_writes: Arc<AtomicUsize>,
        write_packets: Arc<AtomicUsize>,
        stat_gate_armed: Arc<AtomicBool>,
        stat_entered: Arc<Notify>,
        listed: Arc<AtomicBool>,
        read_done: Arc<AtomicBool>,
    }

    impl LoopbackSftp {
        fn file_attrs(size: u64) -> FileAttributes {
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(0o100644);
            attrs.size = Some(size);
            attrs
        }

        fn dir_attrs() -> FileAttributes {
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(0o040755);
            attrs.size = Some(0);
            attrs
        }
    }

    struct LoopbackPeer {
        sftp: LoopbackSftp,
        channels: HashMap<ChannelId, Channel<server::Msg>>,
    }

    impl server::Handler for LoopbackPeer {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
            Ok(server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            channel: Channel<server::Msg>,
            reply: ChannelOpenHandle,
            _: &mut server::Session,
        ) -> Result<(), Self::Error> {
            self.channels.insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }

        async fn subsystem_request(
            &mut self,
            id: ChannelId,
            name: &str,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            assert_eq!(name, "sftp");
            self.sftp.subsystem_opens.fetch_add(1, Ordering::SeqCst);
            session.channel_success(id)?;
            if let Some(channel) = self.channels.remove(&id) {
                let handler = self.sftp.clone();
                tokio::spawn(async move {
                    russh_sftp::server::run(channel.into_stream(), handler).await;
                });
            }
            Ok(())
        }
    }

    impl russh_sftp::server::Handler for LoopbackSftp {
        type Error = StatusCode;

        fn unimplemented(&self) -> StatusCode {
            StatusCode::OpUnsupported
        }

        async fn init(&mut self, _: u32, _: HashMap<String, String>) -> Result<Version, StatusCode> {
            Ok(Version::new())
        }

        async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, StatusCode> {
            let text = String::from_utf8_lossy(path.as_bytes()).to_string();
            let resolved = if text == "." || text.is_empty() { "/".to_string() } else { text };
            Ok(Name {
                id,
                files: vec![File::new(resolved, Self::dir_attrs())],
            })
        }

        async fn opendir(&mut self, id: u32, _path: SftpString) -> Result<Handle, StatusCode> {
            self.listed.store(false, Ordering::SeqCst);
            Ok(Handle { id, handle: "dir-1".into() })
        }

        async fn readdir(&mut self, id: u32, _: SftpHandle) -> Result<Name, StatusCode> {
            if self.listed.swap(true, Ordering::SeqCst) {
                return Err(StatusCode::Eof);
            }
            Ok(Name {
                id,
                files: vec![File::new("a.txt", Self::file_attrs(11))],
            })
        }

        async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            if self.stat_gate_armed.load(Ordering::SeqCst) {
                self.stat_entered.notify_one();
                std::future::pending::<()>().await;
            }
            let attrs = if path.as_bytes() == b"/" {
                Self::dir_attrs()
            } else {
                Self::file_attrs(11)
            };
            Ok(Attrs { id, attrs })
        }

        async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            self.stat(id, path).await
        }

        async fn open(
            &mut self,
            id: u32,
            filename: SftpString,
            pflags: OpenFlags,
            _attrs: FileAttributes,
        ) -> Result<Handle, StatusCode> {
            if filename.as_bytes().ends_with(b".gb") && filename.as_bytes() != b"/\xd6\xd0.gb" {
                return Err(StatusCode::NoSuchFile);
            }
            if pflags.contains(OpenFlags::WRITE) {
                self.open_writes.fetch_add(1, Ordering::SeqCst);
            }
            self.read_done.store(false, Ordering::SeqCst);
            Ok(Handle { id, handle: "file-1".into() })
        }

        async fn read(
            &mut self,
            id: u32,
            _: SftpHandle,
            offset: u64,
            _: u32,
        ) -> Result<Data, StatusCode> {
            let content = b"hello world";
            if offset as usize >= content.len() || self.read_done.swap(true, Ordering::SeqCst) {
                return Err(StatusCode::Eof);
            }
            Ok(Data {
                id,
                data: content[offset as usize..].to_vec(),
            })
        }

        async fn write(
            &mut self,
            id: u32,
            _: SftpHandle,
            _: u64,
            _: Vec<u8>,
        ) -> Result<Status, StatusCode> {
            self.write_packets.fetch_add(1, Ordering::SeqCst);
            Ok(Status {
                id,
                status_code: StatusCode::Ok,
                error_message: String::new(),
                language_tag: String::new(),
            })
        }

        async fn close(&mut self, id: u32, _: SftpHandle) -> Result<Status, StatusCode> {
            Ok(Status {
                id,
                status_code: StatusCode::Ok,
                error_message: String::new(),
                language_tag: String::new(),
            })
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut srv_cfg = server::Config::default();
    srv_cfg.keys.push(Ed25519Keypair::from_seed(&[7u8; 32]).into());
    let srv_cfg = Arc::new(srv_cfg);

    let subsystem_opens = Arc::new(AtomicUsize::new(0));
    let open_writes = Arc::new(AtomicUsize::new(0));
    let write_packets = Arc::new(AtomicUsize::new(0));
    let stat_gate_armed = Arc::new(AtomicBool::new(false));
    let stat_entered = Arc::new(Notify::new());
    let disconnect = Arc::new(Notify::new());

    let sftp_handler = LoopbackSftp {
        subsystem_opens: Arc::clone(&subsystem_opens),
        open_writes: Arc::clone(&open_writes),
        write_packets: Arc::clone(&write_packets),
        stat_gate_armed: Arc::clone(&stat_gate_armed),
        stat_entered: Arc::clone(&stat_entered),
        listed: Arc::new(AtomicBool::new(false)),
        read_done: Arc::new(AtomicBool::new(false)),
    };
    let disc_srv = Arc::clone(&disconnect);
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let socket = stream.into_std().unwrap();
        let handle = socket.try_clone().unwrap();
        tokio::spawn(async move {
            disc_srv.notified().await;
            let _ = handle.shutdown(std::net::Shutdown::Both);
        });
        let stream = tokio::net::TcpStream::from_std(socket).unwrap();
        let peer = LoopbackPeer {
            sftp: sftp_handler,
            channels: HashMap::new(),
        };
        let _ = server::run_stream(srv_cfg, stream, peer).await;
    });

    let ssh_cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "tester".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let conn = Arc::new(
        SshClientConnection::connect(
            &ssh_cfg,
            Arc::new(InMemoryHostKeyStore::new()),
            async_channel::bounded(16).0,
        )
        .await
        .unwrap(),
    );

    let controller = Arc::new(LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new())));
    let attach_lock = Arc::new(tokio::sync::Mutex::new(()));
    let make_job = |name: &str, args: Value, cancel: CancellationToken| {
        let (fs_key, encoding) = remote_filesystem("s1", &args, None).unwrap();
        SftpJob {
        _reservation: None,
        recheck: None,
        controller: Arc::clone(&controller),
        fs_key,
        attach: Some(SftpAttach {
            connection: Arc::clone(&conn),
            options: SftpOpenOptions { encoding, ..Default::default() },
            replaced: None,
            probe_cached: false,
            attach_lock: Arc::clone(&attach_lock),
        }),
        name: name.into(),
        arguments: args,
        cancel,
        }
    };

    // 1. Parallel reads share a single SFTP subsystem open.
    let read_job = make_job(
        "sftp_read_file",
        json!({"sessionId": "s1", "path": "/a.txt"}),
        CancellationToken::new(),
    );
    let list_job = make_job(
        "sftp_list",
        json!({"sessionId": "s1", "path": "/"}),
        CancellationToken::new(),
    );
    let (read_res, list_res) = tokio::join!(
        execute_sftp_tool(read_job),
        execute_sftp_tool(list_job)
    );
    assert_eq!(read_res["ok"], true, "read_res={read_res}");
    assert_eq!(read_res["content"], "hello world");
    assert_eq!(list_res["ok"], true, "list_res={list_res}");
    assert_eq!(subsystem_opens.load(Ordering::SeqCst), 1);

    // 2. Sequential sftp_stat reuses the existing SFTP subsystem channel.
    let stat_res = execute_sftp_tool(make_job(
        "sftp_stat",
        json!({"sessionId": "s1", "path": "/a.txt"}),
        CancellationToken::new(),
    ))
    .await;
    assert_eq!(stat_res["ok"], true, "stat_res={stat_res}");
    assert_eq!(subsystem_opens.load(Ordering::SeqCst), 1);

    // 3. Stalled stat on sftp_write_file cancels immediately without opening/writing.
    stat_gate_armed.store(true, Ordering::SeqCst);
    let cancel = CancellationToken::new();
    let write_job = make_job(
        "sftp_write_file",
        json!({"sessionId": "s1", "path": "/a.txt", "content": "should-not-write"}),
        cancel.clone(),
    );
    let entered = stat_entered.notified();
    let write_task = tokio::spawn(execute_sftp_tool(write_job));
    tokio::time::timeout(Duration::from_secs(5), entered)
        .await
        .expect("stat entered");
    cancel.cancel();
    let write_res = tokio::time::timeout(Duration::from_secs(1), write_task)
        .await
        .expect("cancelled stalled stat within 1s")
        .unwrap();
    assert_eq!(write_res["ok"], false);
    assert_eq!(write_res["error"], "Turn stopped.");
    assert_eq!(open_writes.load(Ordering::SeqCst), 0);
    assert_eq!(write_packets.load(Ordering::SeqCst), 0);

    // 4. Disconnect causes subsequent call to fail cleanly without hanging.
    stat_gate_armed.store(false, Ordering::SeqCst);
    let gb = execute_sftp_tool(make_job(
        "sftp_read_file",
        json!({"sessionId": "s1", "path": "/中.gb", "encoding": "gb18030"}),
        CancellationToken::new(),
    )).await;
    assert_eq!(gb["content"], "hello world", "{gb}");
    assert_eq!(subsystem_opens.load(Ordering::SeqCst), 2);
    disconnect.notify_one();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let after_disc = tokio::time::timeout(
        Duration::from_secs(5),
        execute_sftp_tool(make_job(
            "sftp_read_file",
            json!({"sessionId": "s1", "path": "/a.txt"}),
            CancellationToken::new(),
        )),
    )
    .await
    .expect("disconnect fails promptly");
    assert_eq!(after_disc["ok"], false);
}

#[cfg(all(unix, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn external_mcp_only_sees_owned_sessions_and_close_resolves_real_tab() {
    use crate::shell::{TerminalConfig, TerminalLaunchSpec, WorkTabItem, WorkTabKind};
    use crate::shell::ui_test_support::offline_window;
    use netcatty_transport::external_mcp_loopback::{shared,http_security::EXTERNAL_MCP_CHAT_SESSION_ID as SCOPE};
    if crate::shell::ai_privacy_tests::ran_in_privacy_child() {return;}
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let handle = ui.update(|_,cx| crate::tokio_bridge::TokioRuntime::handle(cx));
    handle.block_on(shared().start()).unwrap();
    ui.update(|_,cx| shell.update(cx, |s,cx| {
        for id in ["user","agent"] {
            s.tabs.push(WorkTabItem {
                id:id.into(), title:id.into(), kind: WorkTabKind::Local,
                distro: None, host_id: None, address: None, status: crate::model::SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                id, id, id, "local",
                TerminalLaunchSpec::Local(netcatty_transport::LocalPtyConfig {
                    program: Some("/bin/cat".into()), ..Default::default()
                }), None, TerminalConfig::default(), cx,
            );
        }
        s.catty_opened_sessions.register("other-chat", "user");
        s.catty_opened_sessions.register(SCOPE, "agent");
        assert!(s.ensure_session_scope(SCOPE,"user",cx).is_err());
        assert!(s.ensure_session_scope(SCOPE,"agent",cx).is_ok());
        let info = s.read_chat_tool(SCOPE,"get_environment",&json!({}),cx);
        assert_eq!(info["hostCount"],1);
        assert_eq!(info["hosts"][0]["sessionId"],"agent");
        assert_eq!(s.session_close(SCOPE,SCOPE,"user",cx)["ok"],false);
        assert_eq!(s.session_close(SCOPE,SCOPE,"agent",cx)["ok"],true);
        assert!(s.tabs.iter().any(|t|t.id=="user"));
        assert!(s.external_ids(SCOPE, cx).is_empty());
    }));
    shared().stop();
}

#[cfg(all(unix, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn external_mcp_clients_isolate_host_open_sessions() {
    use crate::chrome::side_panel::state::AiPermissionMode;
    use crate::shell::ui_test_support::{offline_window, wait};
    use netcatty_domain::models::{BuiltInHostProtocol, Host, HostProtocol};
    use netcatty_transport::external_mcp_loopback::{shared, ExternalMcpToolDispatcher};
    if crate::shell::ai_privacy_tests::ran_in_privacy_child() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(dir.path());
    let handle = ui.update(|_, cx| crate::tokio_bridge::TokioRuntime::handle(cx));
    handle.block_on(shared().start()).unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|settings| settings.ai.global_permission_mode = "auto".into())
                .unwrap();
            s.side_panel_state.ai.permission_mode = AiPermissionMode::Auto;
            let vault = s.vault_runtime.as_mut().unwrap();
            vault
                .upsert_host(Host {
                    id: "shared-host".into(),
                    label: "shared-host".into(),
                    hostname: "localhost".into(),
                    protocol: Some(HostProtocol::BuiltIn(BuiltInHostProtocol::Local)),
                    local_shell: Some("/bin/cat".into()),
                    ..Default::default()
                })
                .unwrap();
            s.groups = vault.to_ui_host_groups();
            cx.notify();
        });
    });
    let dispatcher = shared().dispatcher().expect("external MCP dispatcher");
    let call = |ui: &mut gpui_kit::VisualTestContext,
                sid: &'static str,
                name: &'static str,
                args: serde_json::Value|
     -> Result<serde_json::Value, String> {
        let (tx, rx) = async_channel::bounded(1);
        let dispatcher = dispatcher.clone();
        ui.update(|_, cx| {
            crate::tokio_bridge::TokioRuntime::handle(cx).spawn(async move {
                let _ = tx.send(dispatcher.call_tool(sid, name, args).await).await;
            });
        });
        wait(ui, "external MCP reply", |_| !rx.is_empty() || rx.is_closed());
        rx.try_recv().unwrap()
    };

    let first = call(&mut ui, "client-a", "host_open", json!({"hostId":"shared-host"})).unwrap();
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["reused"], false, "{first}");
    let first_id = first["sessionId"].as_str().unwrap().to_owned();

    let second = call(&mut ui, "client-b", "host_open", json!({"hostId":"shared-host"})).unwrap();
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["reused"], false, "{second}");
    let second_id = second["sessionId"].as_str().unwrap().to_owned();
    assert_ne!(first_id, second_id, "each MCP client must open its own SSH session");

    let first_again = call(&mut ui, "client-a", "host_open", json!({"hostId":"shared-host"})).unwrap();
    assert_eq!(first_again["reused"], true, "{first_again}");
    assert_eq!(first_again["sessionId"], first_id);

    let second_again = call(&mut ui, "client-b", "host_open", json!({"hostId":"shared-host"})).unwrap();
    assert_eq!(second_again["reused"], true, "{second_again}");
    assert_eq!(second_again["sessionId"], second_id);

    let env_a = call(&mut ui, "client-a", "get_environment", json!({})).unwrap();
    let env_b = call(&mut ui, "client-b", "get_environment", json!({})).unwrap();
    let ids = |env: &serde_json::Value| {
        env["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|host| host["sessionId"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&env_a), vec![first_id.clone()]);
    assert_eq!(ids(&env_b), vec![second_id.clone()]);

    let cross = call(
        &mut ui,
        "client-b",
        "terminal_execute",
        json!({"sessionId": first_id, "command": "true"}),
    );
    assert!(cross.is_err(), "{cross:?}");

    ui.update(|_, cx| {
        assert_eq!(crate::shell::ai_context::external_scope::count(cx), 2);
    });
    shared().stop();
}

#[tokio::test]
async fn sftp_tool_reads_lossy_utf8_and_writes_normalized_bytes_with_limits() {
    let root = tempfile::tempdir().unwrap();
    let controller = Arc::new(LiveSftpController::new(Arc::new(InMemoryHostKeyStore::new())));
    controller.register_session("box", "box", Arc::new(LocalFsSession::new(Some(root.path().to_path_buf()))));
    let file = root.path().join("中.txt");
    let path = file.to_str().unwrap();
    let read = || job(controller.clone(), "sftp_read_file", json!({"path": path, "encoding": "gb18030", "offset": 2}));
    std::fs::write(&file, b"\xef\xbb\xbf\xff\x00\r\n\xe4\xb8").unwrap();
    let value = execute_sftp_tool(read()).await;
    assert_eq!(value["content"], "\u{feff}\u{fffd}\0\r\n\u{fffd}");
    assert!(controller.read_text_file("box", path, READ_LIMIT).await.is_err());

    let write = |content: &str| job(controller.clone(), "sftp_write_file", json!({"path": path, "content": content, "encoding": "gb18030"}));
    let body = format!("中文\r\n{}\r", "a".repeat(300_000));
    let value = execute_sftp_tool(write(&body)).await;
    assert_eq!(value["bytesWritten"], body.len() - 1);
    assert_eq!(std::fs::read(&file).unwrap(), body.replace("\r\n", "\n").as_bytes());
    assert_eq!(execute_sftp_tool(read()).await["content"], body.replace("\r\n", "\n"));
    let rejected = execute_sftp_tool(write(&"a".repeat(WRITE_LIMIT + 1))).await;
    assert_eq!(rejected["ok"], false);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), (body.len() - 1) as u64);
    assert_eq!(execute_sftp_tool(write("")).await["bytesWritten"], 0);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 0);
    std::fs::File::create(&file).unwrap().set_len((READ_LIMIT + 1) as u64).unwrap();
    let rejected = execute_sftp_tool(read()).await;
    assert!(rejected["error"].as_str().unwrap().contains("SFTP_READ_TOO_LARGE"));
}

#[test]
fn sftp_filename_overrides_are_canonical_and_isolated() {
    let resolve = |args| remote_filesystem("s", &args, Some(HostEncoding::Gb18030));
    let host = resolve(json!({})).unwrap();
    assert_eq!(host.1, HostEncoding::Gb18030);
    let utf8 = resolve(json!({"encoding":"UTF8"})).unwrap();
    assert_eq!(utf8.1, HostEncoding::Utf8);
    assert_ne!(utf8.0, host.0);
    assert_eq!(utf8, resolve(json!({"encoding":"utf-8"})).unwrap());
    assert!(resolve(json!({"encoding":"UTF-16"})).is_err());
    assert!(resolve(json!({"encoding":false})).is_err());
}
