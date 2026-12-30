use super::*;

#[cfg(test)]
mod tests {
    use super::super::*;
    use netcatty_transport::sftp::RusshSftpSession;
    use russh_sftp::protocol::{Attrs, FileAttributes, Handle, OpenFlags, SftpHandle, SftpString, Status, StatusCode};
    use netcatty_transport::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::server::{self, ChannelOpenHandle};
    use russh::{Channel, ChannelId};
    use std::borrow::Cow;

    #[cfg(feature = "ui-tests")]
    #[tokio::test]
    async fn folder_upload_saves_the_scanned_total_before_any_child_finishes() {
        let profile = tempfile::tempdir().unwrap();
        let source = profile.path().join("source");
        let target = profile.path().join("dest");
        std::fs::create_dir(&source).unwrap();
        for name in ["first", "second"] {
            std::fs::write(source.join(name), name).unwrap();
        }
        let controller = Arc::new(
            LiveSftpController::with_local_home(profile.path().into())
                .with_transfer_history(Some(profile.path())),
        );
        let (tx, rx) = std::sync::mpsc::channel();
        *controller.before_test_folder_copy.write() = Some(tx);
        let worker = controller.clone();
        let copy = tokio::spawn(async move {
            worker
                .run_folder_copy(
                    LOCAL_FS_KEY,
                    LOCAL_FS_KEY,
                    source.to_str().unwrap(),
                    target.to_str().unwrap(),
                    false,
                    None,
                )
                .await
        });
        let (ready, rx) = tokio::task::spawn_blocking(move || {
            (
                rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(),
                rx,
            )
        })
        .await
        .unwrap();
        let saved = controller.restored_items().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!((saved[0].transferred_bytes, saved[0].total_bytes), (0, 2));
        *controller.before_test_folder_copy.write() = None;
        ready.1.send(()).unwrap();
        for (_, resume) in rx.try_iter() {
            resume.send(()).unwrap();
        }
        assert_eq!(copy.await.unwrap().unwrap().bytes_transferred, 2);
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum WriteEvent {
        Submitted(u64, usize),
        Received(u64, usize),
        StatusReady(u64),
        CancelRequested,
        CancelAccepted,
        Released,
        Closed,
        Removed,
    }

    #[derive(Clone, Default)]
    struct WriteTrace(Arc<parking_lot::Mutex<Vec<(std::time::Instant, WriteEvent)>>>);

    impl WriteTrace {
        fn record(&self, event: WriteEvent) {
            self.0.lock().push((std::time::Instant::now(), event));
        }

        fn verify(&self) {
            use WriteEvent::*;
            let events = self.0.lock();
            let mut pending = std::collections::VecDeque::new();
            let mut received = None;
            let mut cancelling = false;
            let mut released = false;
            let mut queued = 0;
            let mut drained = 0;
            for &(time, event) in events.iter() {
                eprintln!("+{}us {event:?}", time.duration_since(events[0].0).as_micros());
                match event {
                    Submitted(offset, len) => {
                        assert!(!cancelling, "new WRITE after cancel request");
                        pending.push_back((offset, len));
                    }
                    Received(offset, len) => {
                        assert_eq!(pending.front(), Some(&(offset, len)));
                        assert!(received.replace(offset).is_none());
                        if released { drained += len; }
                    }
                    CancelRequested => cancelling = true,
                    CancelAccepted => {
                        assert_eq!(received, Some(0));
                        queued = pending.iter().skip(1).map(|(_, len)| len).sum::<usize>();
                        eprintln!("{} outstanding, {queued} bytes behind first WRITE", pending.len());
                    }
                    Released => released = true,
                    StatusReady(offset) => {
                        assert!(released);
                        assert_eq!(received.take(), Some(offset));
                        assert_eq!(pending.pop_front().unwrap().0, offset);
                    }
                    Closed | Removed => assert!(pending.is_empty()),
                }
            }
            assert_eq!(drained, queued);
            assert!(matches!(events.as_slice(), [.., (_, Closed)]));
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum WriteFault { Delay, Stall, OmitStatus, DenyRemove, DetachedExtraction, Replaced }

    #[derive(Default)]
    struct WireLog {
        opens: usize,
        writes: usize,
        omit: Option<u32>,
        dropped: Option<u32>,
        requests: Vec<(u8, u32)>,
        replies: Vec<(u8, u32)>,
    }

    // Observe complete SFTP v3 frames on the SSH side of the serial handler.
    // A blocked handler must not prevent us from seeing later inbound requests.
    async fn relay_frames(
        mut reader: impl tokio::io::AsyncRead + Unpin,
        mut writer: impl tokio::io::AsyncWrite + Unpin,
        log: Arc<parking_lot::Mutex<WireLog>>,
        inbound: bool,
    ) -> std::io::Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let len = reader.read_u32().await?;
            assert!((5..=1024 * 1024).contains(&len));
            let mut frame = vec![0; len as usize];
            reader.read_exact(&mut frame).await?;
            let kind = frame[0];
            let id = u32::from_be_bytes(frame[1..5].try_into().unwrap());
            if inbound {
                log.lock().requests.push((kind, id));
            } else if kind == 101 {
                let mut log = log.lock();
                if log.omit == Some(id) {
                    assert_eq!(&frame[5..9], &[0; 4]);
                    log.omit = None;
                    assert!(log.dropped.replace(id).is_none());
                    continue;
                }
            }
            writer.write_u32(len).await?;
            writer.write_all(&frame).await?;
            writer.flush().await?;
            if !inbound {
                if kind == 101 { assert_eq!(&frame[5..9], &[0; 4]); }
                log.lock().replies.push((kind, id));
            }
        }
    }

    #[derive(Clone)]
    struct Archives {
        paths: Arc<parking_lot::Mutex<std::collections::HashMap<&'static str, String>>>,
        trace: WriteTrace,
        fault: WriteFault,
        wire: Arc<parking_lot::Mutex<WireLog>>,
        root: std::path::PathBuf,
        closed: Arc<parking_lot::Mutex<Vec<String>>>,
        first_write: async_channel::Sender<usize>,
        release_write: async_channel::Receiver<()>,
    }

    impl Archives {
        fn resolve(&self, raw: &[u8]) -> (String, &'static str) {
            for (&id, path) in self.paths.lock().iter() {
                if path.as_bytes() == raw {
                    return (path.clone(), id);
                }
            }
            panic!("unexpected SFTP path: {}", String::from_utf8_lossy(raw));
        }
    }

    fn success(id: u32) -> Status {
        Status { id, status_code: StatusCode::Ok, error_message: String::new(), language_tag: String::new() }
    }

    impl russh_sftp::server::Handler for Archives {
        type Error = StatusCode;

        fn unimplemented(&self) -> StatusCode { StatusCode::OpUnsupported }

        async fn open(&mut self, id: u32, path: SftpString, flags: OpenFlags, _: FileAttributes) -> Result<Handle, StatusCode> {
            self.wire.lock().opens += 1;
            assert!(flags.contains(OpenFlags::CREATE | OpenFlags::EXCLUDE));
            assert!(!flags.contains(OpenFlags::TRUNCATE));
            for entry in std::fs::read_dir(safe_netcatty_temp_dir().unwrap()).unwrap().flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                let expected = build_remote_archive_path(self.root.to_str().unwrap(), "myapp", &name);
                if expected.as_bytes() == path.as_bytes() {
                    let transfer = ["owner", "cancel-write", "cancel-before-extraction", "pause-then-cancel", "pause-then-resume"]
                        .into_iter().find(|t| name.starts_with(&format!(".compress-{t}-"))).unwrap();
                    self.paths.lock().insert(transfer, expected);
                    break;
                }
            }
            std::fs::File::create_new(self.resolve(path.as_bytes()).0).unwrap();
            Ok(Handle { id, handle: path.into() })
        }

        async fn write(&mut self, id: u32, handle: SftpHandle, offset: u64, data: Vec<u8>) -> Result<Status, StatusCode> {
            use std::io::Write;
            self.wire.lock().writes += 1;
            let (path, transfer) = self.resolve(handle.as_bytes());
            if transfer == "cancel-write" {
                self.trace.record(WriteEvent::Received(offset, data.len()));
            }
            let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
            assert_eq!(file.metadata().unwrap().len(), offset);
            file.write_all(&data).unwrap();
            if transfer == "cancel-write" && offset == 0 {
                self.first_write.send(data.len()).await.unwrap();
                if self.fault == WriteFault::OmitStatus {
                    self.wire.lock().omit = Some(id);
                } else if self.release_write.recv().await.is_err() {
                    return Err(StatusCode::Failure);
                }
            }
            if transfer == "cancel-write" {
                self.trace.record(WriteEvent::StatusReady(offset));
            }
            Ok(success(id))
        }

        async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
            let (path, transfer) = self.resolve(handle.as_bytes());
            let prefix = format!(".compress-{transfer}-");
            let source = std::fs::read_dir(safe_netcatty_temp_dir().unwrap()).unwrap()
                .flatten().find(|entry| entry.file_name().to_string_lossy().starts_with(&prefix)).unwrap();
            let bytes = std::fs::read(path).unwrap();
            assert!(!bytes.is_empty());
            let original = std::fs::read(source.path()).unwrap();
            if transfer == "cancel-write" {
                self.trace.record(WriteEvent::Closed);
                use netcatty_transport::sftp::{MAX_SFTP_PACKET_BYTES, UPLOAD_TRANSFER_CONCURRENCY};
                // Already dispatched requests can drain, but no second window may start.
                assert!(bytes.len() <= MAX_SFTP_PACKET_BYTES * UPLOAD_TRANSFER_CONCURRENCY);
                assert!(bytes.len() < original.len() && original.starts_with(&bytes));
                eprintln!("partial archive: {} of {} bytes", bytes.len(), original.len());
            } else {
                assert!(bytes == original, "archive mismatch: {transfer}");
            }
            eprintln!("SFTP CLOSE {transfer}: {} bytes matched", bytes.len());
            if transfer == "cancel-write" && self.fault == WriteFault::Replaced {
                let replacement = self.root.join("other-writer");
                std::fs::write(&replacement, vec![0xa5; bytes.len()]).unwrap();
                std::fs::rename(replacement, self.resolve(handle.as_bytes()).0).unwrap();
                eprintln!("replaced archive before CLOSE reply, same length {}", bytes.len());
            }
            self.closed.lock().push(transfer.into());
            Ok(success(id))
        }

        async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
            let meta = std::fs::metadata(self.resolve(path.as_bytes()).0).map_err(|_| StatusCode::NoSuchFile)?;
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(0o100600);
            attrs.size = Some(meta.len());
            Ok(Attrs { id, attrs })
        }

        async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
            let (file, transfer) = self.resolve(path.as_bytes());
            assert!(matches!(transfer, "cancel-write" | "cancel-before-extraction" | "pause-then-cancel"));
            assert_eq!(self.closed.lock().last().unwrap(), transfer);
            if self.fault == WriteFault::DenyRemove {
                self.closed.lock().push("denied".into());
                return Err(StatusCode::PermissionDenied);
            }
            std::fs::remove_file(file).unwrap();
            if transfer == "cancel-write" {
                self.trace.record(WriteEvent::Removed);
            }
            Ok(success(id))
        }
    }

    #[tokio::test]
    async fn compressed_upload_and_packed_download_end_to_end_over_loopback_ssh() {
        compressed_loopback(WriteFault::Delay).await;
    }

    #[tokio::test]
    async fn compressed_cancel_during_tar_on_peer_that_ignores_signals() {
        const PHASE: &str = "NETCATTY_TEST_CANCEL_TAR_PHASE";
        if let Ok(phase) = std::env::var(PHASE) {
            let tmp = std::env::temp_dir();
            let base = tmp.join("cancel-tar");
            match phase.as_str() {
                "write" => std::fs::create_dir(&base).unwrap(),
                "cold" => assert!(base.join("receipt").is_file()),
                _ => panic!("unexpected test phase"),
            }
            compressed_loopback_at(WriteFault::DetachedExtraction, &base).await;
            std::fs::write(base.join(phase), std::process::id().to_string()).unwrap();
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("cancel-tar");
        let run = |phase: &str| {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "runtime::sftp_runtime::folder::folder_tests::tests::compressed_cancel_during_tar_on_peer_that_ignores_signals", "--nocapture"])
                .env(PHASE, phase)
                .env("TMPDIR", tmp.path())
                .env("TMP", tmp.path())
                .env("TEMP", tmp.path())
                .env("HOME", tmp.path())
                .status().unwrap();
            assert!(status.success() && base.join(phase).is_file());
        };
        run("write");
        let history = base.join("profile/sftp-transfer-center.json");
        let before = std::fs::read(&history).unwrap();
        run("cold");
        assert_eq!(std::fs::read(history).unwrap(), before);
        let remote = base.join("remote-root");
        assert_eq!(std::fs::read(remote.join("myapp/app.txt")).unwrap(), b"original");
        assert_eq!(std::fs::read(remote.join("myapp/existing")).unwrap(), b"preserved");
        assert!(!remote.join("myapp/data").exists());
        assert_eq!(std::fs::read_dir(&remote).unwrap().count(), 4);
        let receipt = std::fs::read_to_string(base.join("receipt")).unwrap();
        let (attempt, archive) = receipt.split_once('\n').unwrap();
        let stage = remote.join(format!(".netcatty-compress-{attempt}.stage"));
        assert_eq!(std::fs::read(stage.join("marker")).unwrap(), b"unrelated");
        assert_eq!(std::fs::read(archive).unwrap(), b"next attempt");
        assert!(std::fs::read(base.join("original-stage/myapp/data")).unwrap()
            == std::fs::read(base.join("owner/myapp/data")).unwrap());
    }

    fn assert_cancelled_not_queued(ctrl: &LiveSftpController) {
        use crate::chrome::sftp::{global_center::Command, SftpWorkspaceState};
        let mut state = SftpWorkspaceState::default();
        state.transfers = ctrl.restored_items().unwrap();
        assert_eq!(state.transfers.len(), 1);
        let row = &state.transfers[0];
        assert_eq!(row.id, "owner");
        assert_eq!(row.status, SftpTransferStatus::Cancelled);
        for cmd in [Command::Resume, Command::Retry] {
            assert!(cmd.actions(&state, Some(&row.id)).is_empty());
            assert!(cmd.actions(&state, None).is_empty());
        }
        assert!(ctrl.active_transfers.read().values().all(|handle| !handle.running));
    }

    #[tokio::test]
    async fn compressed_cancel_preserves_same_name_replacement() {
        compressed_loopback(WriteFault::Replaced).await;
    }

    #[tokio::test]
    async fn compressed_cancel_with_denied_remove() {
        compressed_loopback(WriteFault::DenyRemove).await;
    }

    #[tokio::test]
    async fn compressed_cancel_with_only_first_write_status_missing() {
        compressed_loopback(WriteFault::OmitStatus).await;
    }

    #[tokio::test]
    async fn compressed_cancel_with_stalled_write_status() {
        compressed_loopback(WriteFault::Stall).await;
    }

    async fn compressed_loopback(fault: WriteFault) {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        compressed_loopback_at(fault, &base).await;
    }

    async fn compressed_loopback_at(fault: WriteFault, base: &std::path::Path) {
        // CLOSE compares the sender archive by transfer ID in the process temp root.
        static FIXTURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = FIXTURE.lock().await;
        let stall = fault == WriteFault::Stall;
        let base = base.canonicalize().unwrap();
        let closed = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let (first_write, written) = async_channel::bounded(1);
        let (release, release_write) = async_channel::bounded(1);
        let trace = WriteTrace::default();
        let wire = Arc::new(parking_lot::Mutex::new(WireLog::default()));
        let paths = Arc::new(parking_lot::Mutex::new(std::collections::HashMap::new()));
        let archives = Archives { paths: paths.clone(), root: base.join("remote-root"), closed: closed.clone(), first_write, release_write, trace: trace.clone(), fault, wire: wire.clone() };
        let password = uuid::Uuid::new_v4().to_string();
        let secret = password.clone();
        let exec_commands = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let exec_commands_srv = Arc::clone(&exec_commands);
        let (started, extracting) = async_channel::bounded(1);
        let (resume, gate) = async_channel::bounded(1);
        let (child_tx, child_rx) = async_channel::bounded(1);

        struct ShellTarServer {
            child_tx: async_channel::Sender<tokio::process::Child>,
            password: String,
            archives: Archives,
            channel: Option<Channel<server::Msg>>,
            commands: Arc<parking_lot::Mutex<Vec<String>>>,
            first_extract: Option<(async_channel::Sender<()>, async_channel::Receiver<()>)>,
        }
        impl server::Handler for ShellTarServer {
            type Error = russh::Error;

            async fn auth_password(&mut self, _: &str, password: &str) -> Result<server::Auth, Self::Error> {
                Ok(if password == self.password { server::Auth::Accept } else { server::Auth::reject() })
            }

            async fn channel_open_session(
                &mut self,
                channel: Channel<server::Msg>,
                reply: ChannelOpenHandle,
                _: &mut server::Session,
            ) -> Result<(), Self::Error> {
                self.channel = Some(channel);
                reply.accept().await;
                Ok(())
            }

            async fn subsystem_request(&mut self, id: ChannelId, name: &str, session: &mut server::Session) -> Result<(), Self::Error> {
                assert_eq!(name, "sftp");
                session.channel_success(id)?;
                let stream = self.channel.take().unwrap().into_stream();
                if !matches!(self.archives.fault, WriteFault::Stall | WriteFault::OmitStatus) {
                    russh_sftp::server::run(stream, self.archives.clone()).await;
                } else {
                    let (handler, proxy) = tokio::io::duplex(4 * 1024 * 1024);
                    let (rx, tx) = tokio::io::split(stream);
                    let (responses, requests) = tokio::io::split(proxy);
                    tokio::spawn(relay_frames(rx, requests, self.archives.wire.clone(), true));
                    tokio::spawn(relay_frames(responses, tx, self.archives.wire.clone(), false));
                    russh_sftp::server::run(handler, self.archives.clone()).await;
                }
                Ok(())
            }

            async fn signal(&mut self, _: ChannelId, signal: russh::Sig, _: &mut server::Session) -> Result<(), Self::Error> {
                self.commands.lock().push(format!("signal:{signal:?}"));
                Ok(())
            }

            async fn exec_request(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                let cmd = String::from_utf8_lossy(data).into_owned();
                self.commands.lock().push(cmd.clone());
                session.channel_success(channel)?;
                if cmd.contains("rollback_compressed_upload") {
                    if self.archives.fault == WriteFault::DetachedExtraction {
                        // A detached server job outlives its SSH channel. Feed the real tar
                        // only the first 512 KiB until the test releases stdin.
                        let feeder = r#"tar() {
                            archive_file=$2
                            shift 2
                            { dd if="$archive_file" bs=65536 count=8 2>/dev/null
                              read -r release || exit 1
                              dd if="$archive_file" bs=65536 skip=8 2>/dev/null
                            } | command tar -xzf - "$@"
                        }"#;
                        let child = tokio::process::Command::new("/bin/sh")
                            .arg("-c").arg(format!("{feeder}\n{cmd}"))
                            .stdin(std::process::Stdio::piped()).kill_on_drop(true).spawn().unwrap();
                        self.child_tx.send(child).await.unwrap();
                        return Ok(());
                    }
                    if let Some((started, gate)) = self.first_extract.take() {
                        // Keep the SSH event loop available for queued SFTP transfers.
                        let handle = session.handle();
                        tokio::spawn(async move {
                            started.send(()).await.unwrap();
                            if gate.recv().await.is_err() {
                                return;
                            }
                            let out = std::process::Command::new("/bin/sh").args(["-c", &cmd]).output().unwrap();
                            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                            handle.exit_status_request(channel, 0).await.unwrap();
                            handle.eof(channel).await.unwrap();
                            handle.close(channel).await.unwrap();
                        });
                        return Ok(());
                    }
                }

                let out = std::process::Command::new("/bin/sh")
                    .args(["-c", &cmd])
                    .output()
                    .expect("run /bin/sh");
                if !out.stdout.is_empty() {
                    for chunk in out.stdout.chunks(16 * 1024) {
                        session.data(channel, Bytes::copy_from_slice(chunk))?;
                    }
                }
                if !out.stderr.is_empty() {
                    session.extended_data(channel, 1, Bytes::from(out.stderr))?;
                }
                session.exit_status_request(channel, out.status.code().unwrap_or(1) as u32)?;
                session.eof(channel)?;
                session.close(channel)?;
                Ok(())
            }
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
        srv_cfg.auth_rejection_time = std::time::Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(std::time::Duration::ZERO);
        srv_cfg
            .keys
            .push(Ed25519Keypair::from_seed(&[41u8; 32]).into());
        let srv_cfg = Arc::new(srv_cfg);
        let srv_task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { break; };
                let cfg = Arc::clone(&srv_cfg);
                let cmds = Arc::clone(&exec_commands_srv);
                let first_extract = Some((started.clone(), gate.clone()));
                let archives = archives.clone();
                let password = secret.clone();
                let child_tx = child_tx.clone();
                tokio::spawn(async move {
                    let _ = server::run_stream(cfg, stream, ShellTarServer { child_tx, commands: cmds, first_extract, archives, password, channel: None }).await;
                });
            }
        });

        let (ev_tx, _) = async_channel::bounded(16);
        let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            auth_method: SshAuthMethod::Password,
            password: Some(password.into()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let conn = Arc::new(
            SshClientConnection::connect(&cfg, Arc::clone(&store), ev_tx.clone())
                .await
                .unwrap(),
        );

        let counts = || {
            let log = wire.lock();
            (log.opens, log.writes, exec_commands.lock().len())
        };
        if fault == WriteFault::DetachedExtraction && base.join("receipt").is_file() {
            let cold = LiveSftpController::new(store.clone()).with_transfer_history(Some(&base.join("profile")));
            let session = RusshSftpSession::open(conn.clone(), SftpFilenameEncoding::Auto).await.unwrap();
            cold.register_ssh_filesystem("host:r1", format!("tester@127.0.0.1:{port}"), Arc::new(session), ActiveFileProtocol::Sftp);
            assert_cancelled_not_queued(&cold);
            let receipt = std::fs::read_to_string(base.join("receipt")).unwrap();
            let (attempt, _) = receipt.split_once('\n').unwrap();
            assert_eq!(cold.restored_items().unwrap()[0].details.warning,
                Some(format!("{}:{attempt}", crate::chrome::sftp::UNKNOWN_EXTRACTION)));
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            assert!(cold.active_transfers.read().is_empty());
            assert_eq!(counts(), (0, 0, 0));
            eprintln!("cold pid={} OPEN/WRITE/exec={:?}", std::process::id(), counts());
            srv_task.abort();
            let _ = conn.disconnect().await;
            return;
        }
        let src_folder = base.join("local-src").join("myapp");
        std::fs::create_dir_all(src_folder.join("nested")).unwrap();
        std::fs::write(src_folder.join("app.txt"), b"hello-compressed").unwrap();
        std::fs::write(src_folder.join("nested/sub.txt"), b"nested-payload").unwrap();
        std::fs::write(src_folder.join(".DS_Store"), b"skip").unwrap();
        let payload: Vec<u8> = (0..6250).flat_map(|_| uuid::Uuid::new_v4().into_bytes()).collect();
        std::fs::write(src_folder.join("payload.bin"), &payload).unwrap();

        let remote_parent = base.join("remote-root");
        std::fs::create_dir_all(&remote_parent).unwrap();

        let profile = base.join("profile");
        let ctrl = LiveSftpController::new(store.clone()).with_transfer_history(Some(&profile));
        let mut session = RusshSftpSession::open(conn.clone(), SftpFilenameEncoding::Auto).await.unwrap();
        let client_trace = trace.clone();
        session.on_write_submitted = Some(Arc::new(move |offset, len| {
            client_trace.record(WriteEvent::Submitted(offset, len));
        }));
        ctrl.register_ssh_filesystem(
            "host:r1",
            format!("tester@127.0.0.1:{port}"),
            Arc::new(session),
            ActiveFileProtocol::Sftp,
        );

        let updates = ctrl.progress_events();
        // Stop the owner inside its SSH extraction request, before it writes the target.
        let parent = remote_parent.to_str().unwrap();
        let target = remote_parent.join("myapp");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("app.txt"), b"original").unwrap();
        let owner_src = base.join("owner/myapp");
        std::fs::create_dir_all(&owner_src).unwrap();
        std::fs::write(owner_src.join("app.txt"), b"owner").unwrap();
        if fault == WriteFault::DetachedExtraction {
            use tokio::io::AsyncWriteExt;
            let data: Vec<u8> = (0..65536).flat_map(|_| uuid::Uuid::new_v4().into_bytes()).collect();
            std::fs::write(owner_src.join("data"), &data).unwrap();
            std::fs::write(target.join("existing"), b"preserved").unwrap();
            let sibling = remote_parent.join("._unrelated");
            std::fs::write(&sibling, b"keep").unwrap();
            let upload = ctrl.upload_folder_compressed("host:r1", &owner_src, parent, Some("owner"));
            let cancel = async {
                let child = child_rx.recv().await.unwrap();
                loop {
                    let staged = std::fs::read_dir(&remote_parent).unwrap().flatten()
                        .find(|e| e.file_name().to_string_lossy().ends_with(".stage"));
                    if let Some(prefix) = staged.and_then(|e| std::fs::read(e.path().join("myapp/data")).ok()) {
                        if !prefix.is_empty() {
                            assert!(prefix.len() < data.len() && data.starts_with(&prefix));
                            eprintln!("tar staged {} of {} bytes before cancel", prefix.len(), data.len());
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
                assert!(ctrl.cancel_transfer("owner"));
                child
            };
            let (result, mut child) = timeout(Duration::from_secs(10), async { tokio::join!(upload, cancel) }).await.unwrap();
            eprintln!("client={result:?}, remote still running");
            assert!(matches!(result, Err(TransportError::Cancelled)));
            timeout(Duration::from_secs(3), async {
                while !exec_commands.lock().iter().any(|c| c == "signal:KILL") {
                    tokio::task::yield_now().await;
                }
            }).await.expect("peer did not receive the SSH cancel signal");
            assert!(child.try_wait().unwrap().is_none());
            assert!(!std::fs::read_dir(safe_netcatty_temp_dir().unwrap()).unwrap()
                .any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".compress-owner-")));
            let archive = paths.lock()["owner"].clone();
            assert!(!Path::new(&archive).exists() && !target.join("data").exists());
            std::fs::write(&archive, b"next attempt").unwrap();
            assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
            let baseline = counts();
            assert!(baseline.0 > 0 && baseline.1 > 0);
            let history = profile.join("sftp-transfer-center.json");
            let original = std::fs::read(&history).unwrap();
            let reconnect = || async {
                let next = Arc::new(SshClientConnection::connect(&cfg, store.clone(), ev_tx.clone()).await.unwrap());
                let session = RusshSftpSession::open(next.clone(), SftpFilenameEncoding::Auto).await.unwrap();
                ctrl.register_ssh_filesystem("host:r1", format!("tester@127.0.0.1:{port}"), Arc::new(session), ActiveFileProtocol::Sftp);
                assert_cancelled_not_queued(&ctrl);
                assert_eq!(counts(), baseline);
                assert_eq!(std::fs::read(&history).unwrap(), original);
                assert_eq!(std::fs::read(&archive).unwrap(), b"next attempt");
                assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
                assert!(!target.join("data").exists());
                next
            };
            conn.disconnect().await.unwrap();
            let live = reconnect().await;
            assert!(child.try_wait().unwrap().is_none());
            child.stdin.take().unwrap().write_all(b"resume\n").await.unwrap();
            assert!(timeout(Duration::from_secs(5), child.wait()).await.unwrap().unwrap().success());
            assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
            assert!(!target.join("data").exists());
            let stage = std::fs::read_dir(&remote_parent).unwrap().flatten()
                .find(|e| e.file_name().to_string_lossy().ends_with(".stage")).unwrap();
            assert!(std::fs::read(stage.path().join("myapp/data")).unwrap() == data);
            assert_eq!(std::fs::read(target.join("existing")).unwrap(), b"preserved");
            assert_eq!(std::fs::read(sibling).unwrap(), b"keep");
            assert_eq!(std::fs::read(&archive).unwrap(), b"next attempt");
            assert_eq!(std::fs::read_dir(&remote_parent).unwrap().count(), 4);
            let mut terminal = Vec::new();
            while let Ok(event) = updates.try_recv() {
                if matches!(event.progress.state, TransferState::Completed | TransferState::Failed | TransferState::Cancelled) {
                    let warning = event.details.warning.as_deref().unwrap();
                    let (key, attempt) = warning.split_once(':').unwrap();
                    assert_eq!(key, crate::chrome::sftp::UNKNOWN_EXTRACTION);
                    assert_eq!(stage.path(), remote_parent.join(format!(".netcatty-compress-{attempt}.stage")));
                    terminal.push(event.progress.state);
                }
            }
            assert_eq!(terminal, [TransferState::Cancelled]);
            let reopened = LiveSftpController::new(store.clone()).with_transfer_history(Some(&profile));
            let saved = reopened.restored_items().unwrap();
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].status, SftpTransferStatus::Cancelled);
            let name = stage.file_name();
            let attempt = name.to_str().unwrap().strip_prefix(".netcatty-compress-").unwrap().strip_suffix(".stage").unwrap();
            assert_eq!(saved[0].details.warning, Some(format!("{}:{attempt}", crate::chrome::sftp::UNKNOWN_EXTRACTION)));
            assert_eq!(exec_commands.lock().iter().filter(|c| c.contains("rollback_compressed_upload")).count(), 1);
            live.disconnect().await.unwrap();
            let stopped = reconnect().await;
            // Only the fixture knows the writer exited. A reused pathname is not ownership.
            std::fs::rename(stage.path(), base.join("original-stage")).unwrap();
            std::fs::create_dir(stage.path()).unwrap();
            std::fs::write(stage.path().join("marker"), b"unrelated").unwrap();
            assert_cancelled_not_queued(&ctrl);
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(counts(), baseline);
            assert_eq!(std::fs::read(history).unwrap(), original);
            assert_eq!(std::fs::read(stage.path().join("marker")).unwrap(), b"unrelated");
            std::fs::write(base.join("receipt"), format!("{attempt}\n{archive}")).unwrap();
            eprintln!("writer pid={} reconnected live and stopped, OPEN/WRITE/exec={baseline:?}", std::process::id());
            srv_task.abort();
            let _ = stopped.disconnect().await;
            return;
        }
        // A single queue now rejects overlapping targets before any WRITE.
        // Use a second window on the same endpoint to exercise the shared
        // extraction lock and cancellation of an already submitted archive.
        let peer = LiveSftpController::new(store.clone()).with_transfer_history(Some(&profile));
        peer.register_ssh_filesystem(
            "host:r1", format!("tester@127.0.0.1:{port}"),
            ctrl.session("host:r1").unwrap(), ActiveFileProtocol::Sftp,
        );
        let owner = peer.upload_folder_compressed("host:r1", &owner_src, parent, Some("owner"));
        tokio::pin!(owner);
        tokio::select! {
            result = &mut owner => panic!("owner exited before extraction: {result:?}"),
            ready = tokio::time::timeout(std::time::Duration::from_secs(10), extracting.recv()) => ready.unwrap().unwrap(),
        }
        let collision = peer.upload_folder_compressed("host:r1", &src_folder, parent, Some("same-window"))
            .await.unwrap_err();
        assert!(collision.to_string().contains("already in progress"), "{collision}");
        assert!(!paths.lock().contains_key("same-window"));
        // Exceed one full WRITE window so cancellation cannot masquerade as EOF.
        let large = base.join("large/myapp");
        std::fs::create_dir_all(&large).unwrap();
        let input: Vec<u8> = (0..160_000).flat_map(|_| uuid::Uuid::new_v4().into_bytes()).collect();
        std::fs::write(large.join("data"), &input).unwrap();
        let owner_archive = paths.lock()["owner"].clone();
        let owner_bytes = std::fs::read(&owner_archive).unwrap();
        let sibling = remote_parent.join("._unrelated");
        std::fs::write(&sibling, b"keep").unwrap();
        let id = "cancel-write";
        // The owner is already extracting; only this upload submits writes until cleanup.
        trace.0.lock().clear();
        *wire.lock() = WireLog::default();
        let upload = ctrl.upload_folder_compressed("host:r1", &large, parent, Some(id));
        tokio::pin!(upload);
        use std::time::Duration;
        use tokio::time::timeout;
        let first = tokio::select! {
            result = &mut upload => panic!("upload exited before WRITE: {result:?}"),
            ready = timeout(Duration::from_secs(10), written.recv()) => ready.unwrap().unwrap(),
        };
        let partial = paths.lock()[id].clone();
        let requested = std::time::Instant::now();
        trace.record(WriteEvent::CancelRequested);
        assert!(ctrl.cancel_transfer(id));
        trace.record(WriteEvent::CancelAccepted);
        if fault != WriteFault::OmitStatus {
            assert!(timeout(Duration::from_millis(200), &mut upload).await.is_err());
            assert_eq!(std::fs::metadata(&partial).unwrap().len(), first as u64);
        }
        // Never unblock WRITE to manufacture a terminal state.
        let wire_fault = matches!(fault, WriteFault::Stall | WriteFault::OmitStatus);
        let budget = if wire_fault {
            Duration::from_secs(5)
        } else {
            trace.record(WriteEvent::Released);
            release.send(()).await.unwrap();
            Duration::from_secs(5)
        };
        let observed = timeout(budget, upload).await;
        eprintln!("cancel elapsed={:?}, product={observed:?}, residual={:?}",
            requested.elapsed(), std::fs::metadata(&partial).ok().map(|m| m.len()));
        let result = observed.expect("test watchdog expired without product termination");
        assert!(matches!(result, Err(TransportError::Cancelled)), "{result:?}");
        assert!(std::fs::read(large.join("data")).unwrap() == input);
        assert_eq!(std::fs::read(&owner_archive).unwrap(), owner_bytes);
        assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
        if fault == WriteFault::Replaced {
            let bytes = std::fs::read(&partial).expect("cancellation deleted the other writer's replacement");
            assert!(bytes.len() >= first && bytes.iter().all(|&b| b == 0xa5));
        }
        let mut cancelled = 0;
        let warning = Some(crate::chrome::sftp::ARCHIVE_CLEANUP_WARNING);
        while let Ok(event) = updates.try_recv() {
            if event.progress.transfer_id == id {
                assert_ne!(event.details.phase.as_deref(), Some("extracting"));
                assert_ne!(event.progress.state, TransferState::Completed);
                assert_ne!(event.progress.state, TransferState::Failed);
                if event.progress.state == TransferState::Cancelled {
                    cancelled += 1;
                    assert_eq!(event.details.warning.as_deref(), warning);
                    if warning.is_some() {
                        let mut workspace = SftpWorkspaceState::default();
                        let mut progress = event.progress;
                        LiveSftpController::apply_transfer_progress_to_workspace(
                            &mut workspace, &progress, "local", "remote", event.details,
                        );
                        for state in [TransferState::Cancelled, TransferState::Running, TransferState::Completed] {
                            progress.state = state;
                            LiveSftpController::apply_transfer_progress_to_workspace(
                                &mut workspace, &progress, "local", "remote", TransferDetails::default(),
                            );
                            assert_eq!(workspace.transfers[0].status, SftpTransferStatus::Cancelled);
                            assert_eq!(workspace.transfers[0].details.warning.as_deref(), warning);
                        }
                        let history = ctrl.history.as_ref().unwrap();
                        let mut late = history.finished(id).unwrap().unwrap();
                        late.warning = None;
                        history.save(late.clone(), None).unwrap();
                        late.status = crate::chrome::sftp::transfer_center::TransferTaskStatus::Completed;
                        history.save(late, None).unwrap();
                    }
                }
            }
        }
        assert_eq!(cancelled, 1);
        if fault == WriteFault::DenyRemove {
            assert_eq!(*closed.lock(), ["owner", "cancel-write"]);
            assert!(std::fs::metadata(&partial).unwrap().len() > 0);
            std::fs::write(&partial, b"replacement").unwrap();
        }
        let reopened = LiveSftpController::new(store).with_transfer_history(Some(&profile));
        let saved = reopened.restored_items().unwrap().into_iter().find(|t| t.id == id).unwrap();
        assert_eq!(saved.status, SftpTransferStatus::Cancelled);
        assert_eq!(saved.details.warning.as_deref(), warning);
        if fault == WriteFault::DenyRemove {
            assert_eq!(std::fs::read(&partial).unwrap(), b"replacement");
            srv_task.abort();
            let _ = conn.disconnect().await;
            return;
        }
        if wire_fault {
            let log = wire.lock();
            eprintln!("SFTP requests {:?}, dropped {:?}, flushed replies {:?}", log.requests, log.dropped, log.replies);
            // OPEN=3, CLOSE=4, WRITE=6, LSTAT=7, REMOVE=13.
            let mut cleanup = Vec::new();
            let mut expected = Vec::new();
            let mut first_write = None;
            for &(kind, request) in &log.requests {
                if kind == 6 { first_write.get_or_insert(request); }
                if matches!(kind, 4 | 7 | 13) { cleanup.push(kind); }
                if stall && first_write.is_some() { continue; }
                if first_write != Some(request) {
                    let reply = match kind { 3 => 102, 7 => 105, 4 | 6 | 13 => 101, _ => panic!("unexpected request {kind}") };
                    expected.push((reply, request));
                }
            }
            assert!(first_write.is_some());
            assert_eq!(log.dropped, if stall { None } else { first_write });
            assert_eq!(log.replies, expected);
            assert_eq!(cleanup, [4]);
            assert_eq!(std::fs::read(&sibling).unwrap(), b"keep");
        }
        if fault != WriteFault::Delay {
            if stall {
                assert_eq!(std::fs::metadata(&partial).unwrap().len(), first as u64);
                assert_eq!(*closed.lock(), ["owner"]);
            } else {
                assert!(Path::new(&partial).exists());
                assert_eq!(*closed.lock(), ["owner", "cancel-write"]);
            }
            assert_eq!(exec_commands.lock().iter().filter(|cmd| cmd.contains("rollback_compressed_upload")).count(), 1);
            srv_task.abort();
            let _ = conn.disconnect().await;
            return;
        }
        trace.verify();
        let mut retained = vec![partial];
        for id in ["cancel-before-extraction", "pause-then-cancel"] {
            let cancel = async {
                while let Ok(event) = updates.recv().await {
                    if event.progress.transfer_id == id && event.details.phase.as_deref() == Some("extracting") {
                        assert!(std::fs::metadata(&paths.lock()[id]).unwrap().len() > 0);
                        if id == "pause-then-cancel" {
                            assert!(ctrl.pause_transfer(id));
                            tokio::task::yield_now().await;
                        }
                        let replacement = remote_parent.join("other-writer");
                        std::fs::write(&replacement, id).unwrap();
                        std::fs::rename(replacement, &paths.lock()[id]).unwrap();
                        assert!(ctrl.cancel_transfer(id));
                        return;
                    }
                }
                panic!("missing extraction phase");
            };
            let upload = ctrl.upload_folder_compressed("host:r1", &src_folder, parent, Some(id));
            let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                tokio::join!(upload, cancel)
            }).await.expect("cancelled upload waited for the destination owner");
            assert!(matches!(result, Err(TransportError::Cancelled)));
            let cancelled = updates.try_recv().unwrap();
            assert_eq!(cancelled.progress.state, TransferState::Cancelled);
            assert_eq!(cancelled.details.warning.as_deref(), warning);
            assert_eq!(std::fs::read_to_string(&paths.lock()[id]).unwrap(), id);
            retained.push(paths.lock()[id].clone());
            assert!(Path::new(&owner_archive).exists());
            assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
            assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
            assert_eq!(std::fs::read(src_folder.join("app.txt")).unwrap(), b"hello-compressed");
            assert_eq!(std::fs::read(src_folder.join("nested/sub.txt")).unwrap(), b"nested-payload");
        }

        let id = "pause-then-resume";
        let waiter = ctrl.upload_folder_compressed("host:r1", &src_folder, parent, Some(id));
        tokio::pin!(waiter);
        let mut seen_phases = Vec::new();
        let queued = async {
            loop {
                let event = updates.recv().await.unwrap();
                if event.progress.transfer_id == id {
                    if let Some(phase) = event.details.phase {
                        let extracting = phase == "extracting";
                        seen_phases.push(phase);
                        if extracting {
                            break;
                        }
                    }
                }
            }
        };
        tokio::select! {
            result = &mut waiter => panic!("waiter bypassed owner: {result:?}"),
            ready = tokio::time::timeout(std::time::Duration::from_secs(5), queued) => ready.unwrap(),
        }
        assert!(ctrl.pause_transfer(id));
        assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"original");
        assert_eq!(exec_commands.lock().iter().filter(|cmd| cmd.contains("rollback_compressed_upload")).count(), 1);
        resume.send(()).await.unwrap();
        assert_eq!(owner.await.unwrap().state, TransferState::Completed);
        assert_eq!(std::fs::read(target.join("app.txt")).unwrap(), b"owner");
        assert!(!target.join("nested").exists());

        // As in the reference bridge, extraction is atomic; pause defers completion.
        let committed = async {
            while !target.join("nested/sub.txt").exists() {
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            biased;
            result = &mut waiter => panic!("completed while paused: {result:?}"),
            ready = tokio::time::timeout(std::time::Duration::from_secs(5), committed) => ready.unwrap(),
        }
        assert!(tokio::time::timeout(std::time::Duration::from_millis(250), &mut waiter)
            .await
            .is_err());
        assert!(!ctrl.cancel_transfer(id), "publication cannot be cancelled");
        assert!(ctrl.resume_transfer(id));
        let progress = tokio::time::timeout(std::time::Duration::from_secs(5), waiter).await.unwrap().unwrap();
        assert_eq!(progress.state, TransferState::Completed);
        assert_eq!(exec_commands.lock().iter().filter(|cmd| cmd.contains("rollback_compressed_upload")).count(), 2);

        let remote_app = remote_parent.join("myapp");
        assert_eq!(std::fs::read(remote_app.join("app.txt")).unwrap(), b"hello-compressed");
        assert_eq!(
            std::fs::read(remote_app.join("nested/sub.txt")).unwrap(),
            b"nested-payload"
        );
        assert!(!remote_app.join(".DS_Store").exists());
        assert!(std::fs::read(remote_app.join("payload.bin")).unwrap() == payload);

        assert!(seen_phases.contains(&"compressing".to_string()));
        assert!(seen_phases.contains(&"uploading".to_string()));
        assert!(seen_phases.contains(&"extracting".to_string()));

        // Both successful attempts retain staging data alongside cancelled archives.
        let stages = std::fs::read_dir(&remote_parent).unwrap().flatten()
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "stage")).count();
        assert_eq!(stages, 2);
        let mut leftover_archives: Vec<_> = std::fs::read_dir(&remote_parent)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .filter(|e| e.file_name().to_string_lossy().contains(".netcatty-"))
            .map(|e| e.path().to_str().unwrap().to_owned())
            .collect();
        retained.sort();
        leftover_archives.sort();
        assert_eq!(leftover_archives, retained);
        assert_eq!(std::fs::read(sibling).unwrap(), b"keep");
        assert_eq!(*closed.lock(), ["owner", "cancel-write", "cancel-before-extraction", "pause-then-cancel", "pause-then-resume"]);

        // Now test packed download of `myapp` into a fresh local destination
        let dl_dest = base.join("local-dl");
        std::fs::create_dir_all(&dl_dest).unwrap();
        // The public convenience entry point must respect the live session,
        // even when all selected names happen to be ASCII.
        let gb = ctrl.session("host:r1").unwrap()
            .with_filename_encoding(SftpFilenameEncoding::Gb18030).unwrap();
        ctrl.register_ssh_filesystem("host:gb", "gb".into(), gb, ActiveFileProtocol::Sftp);
        let denied = ctrl.download_packed_selection(
            "host:gb", remote_parent.to_str().unwrap(), &["myapp".into()], &dl_dest, None,
        ).await.unwrap();
        assert_eq!(denied, PackedDownloadOutcome::Unsupported);
        assert!(!dl_dest.join("myapp").exists());
        admission::check_queued_packed(&ctrl, &remote_parent, &dl_dest).await;
        let outcome = ctrl
            .download_packed_selection(
                "host:r1",
                remote_parent.to_str().unwrap(),
                &["myapp".to_string()],
                &dl_dest,
                None,
            )
            .await
            .unwrap();
        assert!(matches!(outcome, PackedDownloadOutcome::Completed { .. }));
        assert_eq!(std::fs::read(dl_dest.join("myapp/app.txt")).unwrap(), b"hello-compressed");
        assert_eq!(
            std::fs::read(dl_dest.join("myapp/nested/sub.txt")).unwrap(),
            b"nested-payload"
        );

        // Second packed download into same destination detects Conflict cleanly
        let conflict = ctrl
            .download_packed_selection(
                "host:r1",
                remote_parent.to_str().unwrap(),
                &["myapp".to_string()],
                &dl_dest,
                Some("packed-conflict"),
            )
            .await
            .unwrap();
        assert_eq!(conflict, PackedDownloadOutcome::Conflict);
        assert!(ctrl.restored_items().unwrap().iter().all(|row| row.id != "packed-conflict"));

        // Single-channel SSH falls back to Unsupported cleanly
        let sc_cfg = SshConnectConfig {
            single_channel_ssh: true,
            ..cfg
        };
        let sc_conn = Arc::new(
            SshClientConnection::connect(&sc_cfg, Arc::new(InMemoryHostKeyStore::new()), ev_tx)
                .await
                .unwrap(),
        );
        ctrl.register_ssh_filesystem(
            "host:sc",
            "sc@127.0.0.1".into(),
            Arc::new(RusshSftpSession::open(sc_conn.clone(), SftpFilenameEncoding::Auto).await.unwrap()),
            ActiveFileProtocol::Sftp,
        );
        let fallback = ctrl
            .download_packed_selection(
                "host:sc",
                remote_parent.to_str().unwrap(),
                &["myapp".to_string()],
                &base.join("sc-dest"),
                None,
            )
            .await
            .unwrap();
        assert_eq!(fallback, PackedDownloadOutcome::Unsupported);

        assert!(
            exec_commands.lock().iter().any(|c| c.contains("tar --version")),
            "expected remote tar probe command"
        );
        assert!(
            exec_commands.lock().iter().any(|c| c.contains("rollback_compressed_upload")),
            "expected atomic extraction transaction command"
        );
        let _ = sc_conn.disconnect().await;
        let _ = conn.disconnect().await;
        srv_task.abort();
    }
}

#[tokio::test]
async fn folder_child_cancel_preserves_queued_siblings_and_excludes_the_skipped_file() {
    exercise_child_cancel(3, false).await;
    exercise_child_cancel(1, false).await;
}

#[tokio::test]
async fn folder_child_cancel_still_obeys_parent_cancellation() {
    exercise_child_cancel(3, true).await;
}

async fn exercise_child_cancel(count: usize, stop_parent: bool) {
    let profile = tempfile::tempdir().unwrap();
    let src = profile.path().join("source");
    let dst = profile.path().join("destination");
    std::fs::create_dir(&src).unwrap();
    for i in 0..count {
        std::fs::write(src.join(i.to_string()), format!("file-{i}")).unwrap();
    }
    let ctrl = LiveSftpController::with_local_home(profile.path().into())
        .with_transfer_history(Some(profile.path()));
    ctrl.set_transfer_concurrency(1);
    let slot = ctrl.concurrency_gate.acquire(&CancellationToken::new()).await.unwrap();
    let events = ctrl.progress_events();
    let selection = SelectionControl {
        upload_results: None,
        member: CancellationToken::new(),
        batch: CancellationToken::new(),
    };
    let copy = SELECTION_CONTROL.scope(selection.clone(), ctrl.run_folder_copy(
        LOCAL_FS_KEY, LOCAL_FS_KEY, src.to_str().unwrap(), dst.to_str().unwrap(), false, None,
    ));
    let cancel = async {
        loop {
            let update = events.recv().await.unwrap();
            let Some(parent) = update.details.parent_id else { continue };
            if update.progress.state != TransferState::Queued { continue; }
            assert!(ctrl.cancel_transfer(&update.progress.transfer_id));
            assert!(!selection.member.is_cancelled() && !selection.batch.is_cancelled());
            if stop_parent {
                assert!(ctrl.cancel_transfer(&parent));
                assert!(selection.member.is_cancelled());
            }
            drop(slot);
            break PathBuf::from(update.progress.source_path);
        }
    };
    let (outcome, skipped) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(copy, cancel)
    }).await.unwrap();
    if count == 1 || stop_parent {
        assert!(matches!(outcome, Err(TransportError::Cancelled)));
        assert_eq!(std::fs::read_dir(&dst).unwrap().count(), 0);
    } else {
        let done = outcome.unwrap();
        assert_eq!(done.state, TransferState::Completed);
        assert_eq!(done.total_bytes, Some(2));
        assert_eq!(done.bytes_transferred, 2);
        let (_, children) = ctrl.history.as_ref().unwrap().folder_snapshot(&done.transfer_id).unwrap();
        use crate::chrome::sftp::transfer_center::TransferTaskStatus as Status;
        assert_eq!(children.iter().filter(|c| c.status == Status::Completed).count(), 2);
        assert_eq!(children.iter().filter(|c| c.status == Status::Cancelled).count(), 1);
        for i in 0..count {
            let path = dst.join(i.to_string());
            if src.join(i.to_string()) == skipped {
                assert!(!path.exists());
            } else {
                assert_eq!(std::fs::read_to_string(path).unwrap(), format!("file-{i}"));
            }
        }
    }
}

#[test]
fn folder_skip_unchanged_requires_known_lengths_on_both_sides() {
    use super::recursive_copy::unchanged_file_size;
    let file = TransportSftpEntry {
        name: "empty".into(),
        kind: TransportEntryKind::File,
        size: 0,
        modified_ms: 1_700_000_000_100,
        mode: 0o644,
        permissions: "-rw-r--r--".into(),
        owner: None,
        group: None,
        link_target: None,
        hidden: false,
    };
    let mut target = file.clone();
    target.modified_ms += 800;
    assert_eq!(unchanged_file_size(&file, Some(0), &target, Some(0)), Some(0));
    assert_eq!(unchanged_file_size(&file, None, &target, Some(0)), None);
    assert_eq!(unchanged_file_size(&file, Some(0), &target, None), None);
    assert_eq!(unchanged_file_size(&file, None, &target, None), None);
    target.modified_ms += 1000;
    assert_eq!(unchanged_file_size(&file, Some(0), &target, Some(0)), None);

    let mut source = file;
    source.size = 10;
    target.size = 10;
    for base in [2_678_400_000_i64, 946_684_800_000, 1_700_000_000_000] {
        source.modified_ms = base + 999;
        target.modified_ms = base;
        assert_eq!(
            unchanged_file_size(&source, Some(10), &target, Some(10)),
            Some(10)
        );
        assert_eq!(unchanged_file_size(&source, Some(10), &target, Some(11)), None);
        target.modified_ms += 1000;
        assert_eq!(unchanged_file_size(&source, Some(10), &target, Some(10)), None);
    }
    for invalid in [-1000, 0, 999] {
        source.modified_ms = invalid;
        target.modified_ms = invalid;
        assert_eq!(unchanged_file_size(&source, Some(10), &target, Some(10)), None);
    }
}

#[tokio::test]
async fn ordinary_download_skips_a_second_packing_probe_on_the_remote_directory() {
    use crate::runtime::sftp_runtime::pause_tests::{DeleteDirectory, Target};

    // The fixture lists /lab but deliberately rejects LSTAT on the directory.
    // The automatic tar candidate check would issue that extra LSTAT.
    let root = tempfile::tempdir().unwrap();
    let ctrl = LiveSftpController::with_local_home(root.path().into())
        .with_transfer_history(Some(root.path()));
    let directory = Arc::new(parking_lot::Mutex::new(DeleteDirectory::default()));
    let key = "host:ordinary-download";
    Target::for_delete(directory.clone()).connect(&ctrl, key).await;
    let dest = root.path().join("lab");
    let args = dest.to_str().unwrap();
    let result = ctrl.start_folder_copy(
        key, LOCAL_FS_KEY, "/lab", args, false, FolderStart::OrdinaryDownload,
    ).await.unwrap();
    assert_eq!(result.state, TransferState::Completed);
    assert!(dest.is_dir());
    assert!(directory.lock().probes.is_empty());
    std::fs::remove_dir(&dest).unwrap();
    assert!(ctrl.start_folder_copy(
        key, LOCAL_FS_KEY, "/lab", args, false, FolderStart::New,
    ).await.is_err());
    assert_eq!(directory.lock().probes, ["/lab"]);
}
