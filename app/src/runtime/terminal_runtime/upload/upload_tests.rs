use super::*;

#[cfg(test)]
pub(super) async fn send(
    transport: &dyn TerminalTransport,
    mut incoming: mpsc::Receiver<Chunk>,
    paths: Vec<PathBuf>,
    fallback: bool,
    status: watch::Sender<Progress>,
) -> anyhow::Result<Outcome> {
    match send_drag_drop(
        transport,
        &mut incoming,
        paths,
        fallback,
        &status,
        &mut Vec::new(),
    )
    .await?
    {
        DragDropStep::Done(outcome, _) => Ok(outcome),
        DragDropStep::RecoveredErr(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_handshake_preserves_normal_terminal_text() {
        let marker = b"\x1b]1337;NetcattyRzMissing=test\x07";
        for split in 0..RZ.len() {
            let mut pending = Vec::new();
            let mut printable = Vec::new();
            for (bytes, last) in [
                ([b"hello".as_slice(), &RZ[..split]].concat(), false),
                ([&RZ[split..], b"rest"].concat(), true),
            ] {
                let (reply, mut got) = oneshot::channel();
                match handshake(
                    &mut pending,
                    Chunk {
                        data: Bytes::from(bytes),
                        display: reply,
                    },
                    marker,
                    None,
                ) {
                    Handshake::More => assert!(!last),
                    Handshake::Ready(wire) => {
                        assert!(last);
                        assert_eq!(wire, [RZ, b"rest"].concat());
                    }
                    Handshake::Missing => panic!("unexpected fallback"),
                }
                printable.extend(got.try_recv().unwrap());
            }
            assert_eq!(printable, b"hello");
        }
    }

    #[tokio::test]
    async fn silent_remote_receiver_is_interrupted_before_file_fallback() {
        use netcatty_transport::{
            telnet::{TelnetProtocol, TelnetTransport},
            types::TelnetConfig,
        };
        use tokio::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut protocol = TelnetProtocol::new("xterm".into(), 80, 24);
            let mut received = Vec::new();
            let mut chunk = [0; 512];
            loop {
                let n = tokio::time::timeout(Duration::from_secs(20), socket.read(&mut chunk))
                    .await
                    .unwrap()
                    .unwrap();
                assert_ne!(n, 0);
                // Telnet negotiates SUPPRESS-GO-AHEAD (option 3) before sending any shell input.
                let (shell_input, _) = protocol.process_rx(&chunk[..n]);
                received.extend(shell_input);
                if received.contains(&3) {
                    break;
                }
            }
            received
        });
        let transport = TelnetTransport::connect(TelnetConfig {
            hostname: "127.0.0.1".into(),
            port,
            ..Default::default()
        })
        .await
        .unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"private-test-file-content").unwrap();
        let (_tx, rx) = mpsc::channel(1);
        let (status, _) = watch::channel(Progress::default());
        let outcome = send(&transport, rx, vec![file.path().to_owned()], true, status)
            .await
            .unwrap();
        assert!(matches!(outcome, Outcome::Missing));
        let wire = peer.await.unwrap();
        assert!(wire
            .windows(b"command -v rz".len())
            .any(|bytes| bytes == b"command -v rz"));
        assert_eq!(wire.last(), Some(&3));
        assert!(!wire
            .windows(b"private-test-file-content".len())
            .any(|bytes| bytes == b"private-test-file-content"));
        transport.close().await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a local lrzsz rz receiver"]
    async fn local_lrzsz_receives_two_files_with_binary_content_and_no_binary_transcript() {
        let src = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let first = src.path().join("native data.bin");
        let second = src.path().join("empty.txt");
        let content = (0..16000).map(|i| (i % 256) as u8).collect::<Vec<_>>();
        std::fs::write(&first, &content).unwrap();
        std::fs::write(&second, []).unwrap();
        std::fs::write(dest.path().join("native data.bin"), b"older file").unwrap();
        let shell = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                program: Some("/bin/sh".into()),
                cwd: Some(dest.path().into()),
                env: vec![("PS1".into(), "NCT$ ".into())],
                ..Default::default()
            })
            .unwrap(),
        );
        let rx = shell.events();
        let (tx, incoming) = mpsc::channel(1);
        let output = Arc::new(Mutex::new(Vec::<u8>::new()));
        let readable = output.clone();
        let pump = tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let TransportEvent::Output(data) = ev {
                    let (display, received) = oneshot::channel();
                    if tx.send(Chunk { data, display }).await.is_err() {
                        break;
                    }
                    if let Ok(plain) = received.await {
                        readable.lock().extend(plain);
                    }
                }
            }
        });
        let (progress, _) = watch::channel(Progress::default());
        let transfer = tokio::time::timeout(
            Duration::from_secs(25),
            send(
                shell.as_ref(),
                incoming,
                vec![first, second],
                false,
                progress,
            ),
        )
        .await;
        shell.close().await.unwrap();
        pump.abort();
        assert!(matches!(transfer.unwrap().unwrap(), Outcome::Complete));
        assert_eq!(
            std::fs::read(dest.path().join("native data.bin")).unwrap(),
            content
        );
        assert_eq!(
            std::fs::read(dest.path().join("empty.txt")).unwrap(),
            Vec::<u8>::new()
        );
        assert!(!output.lock().windows(RZ.len()).any(|s| s == RZ));
    }

    struct MockZmodemTransport {
        session_id: String,
        events_tx: async_channel::Sender<TransportEvent>,
        events_rx: async_channel::Receiver<TransportEvent>,
        tx_to_peer: mpsc::UnboundedSender<Bytes>,
    }

    impl MockZmodemTransport {
        fn new(session_id: &str) -> (Arc<Self>, mpsc::UnboundedReceiver<Bytes>) {
            let (events_tx, events_rx) = async_channel::bounded(128);
            let (tx_to_peer, rx_from_client) = mpsc::unbounded_channel();
            (
                Arc::new(Self {
                    session_id: session_id.to_owned(),
                    events_tx,
                    events_rx,
                    tx_to_peer,
                }),
                rx_from_client,
            )
        }

        async fn emit_wire(&self, bytes: &[u8]) {
            let _ = self
                .events_tx
                .send(TransportEvent::FileTransferOutput(Bytes::copy_from_slice(
                    bytes,
                )))
                .await;
        }
    }

    #[async_trait::async_trait]
    impl TerminalTransport for MockZmodemTransport {
        fn session_id(&self) -> &str {
            &self.session_id
        }

        fn events(&self) -> async_channel::Receiver<TransportEvent> {
            self.events_rx.clone()
        }

        async fn write(&self, data: Bytes) -> Result<(), netcatty_transport::TransportError> {
            let _ = self.tx_to_peer.send(data);
            Ok(())
        }

        async fn write_file_transfer(
            &self,
            data: Bytes,
        ) -> Result<(), netcatty_transport::TransportError> {
            let _ = self.tx_to_peer.send(data);
            Ok(())
        }

        async fn resize(
            &self,
            _cols: u16,
            _rows: u16,
        ) -> Result<(), netcatty_transport::TransportError> {
            Ok(())
        }

        async fn interrupt(&self) -> Result<(), netcatty_transport::TransportError> {
            Ok(())
        }

        async fn exec_one_shot(
            &self,
            _command: &str,
        ) -> Result<netcatty_transport::ExecOutput, netcatty_transport::TransportError> {
            Ok(netcatty_transport::ExecOutput::default())
        }

        async fn close(&self) -> Result<(), netcatty_transport::TransportError> {
            Ok(())
        }
    }

    fn spawn_pump(
        adapter: &Arc<LiveTerminalAdapter>,
        transport: &Arc<MockZmodemTransport>,
    ) -> tokio::task::JoinHandle<Vec<u8>> {
        let events = transport.events();
        let adapter = Arc::clone(adapter);
        let source = Arc::clone(transport) as Arc<dyn TerminalTransport>;
        tokio::spawn(async move {
            let mut shown = Vec::new();
            while let Ok(ev) = events.recv().await {
                if let TransportEvent::FileTransferOutput(bytes) | TransportEvent::Output(bytes) =
                    ev
                {
                    let out = adapter
                        .filter_upload_output(bytes, Some(source.as_ref()))
                        .await;
                    shown.extend_from_slice(&out);
                }
            }
            shown
        })
    }

    fn make_zrinit_wire() -> Vec<u8> {
        let mut receiver = zmodem2::Receiver::with_flow_control(0, true).unwrap();
        let Action::WriteWire(wire) = receiver.poll() else {
            panic!("Receiver did not emit ZRINIT")
        };
        wire.to_vec()
    }

    #[test]
    fn is_zeof_frame_detects_zbin32_zbin16_and_zhex() {
        assert!(is_zeof_frame(b"*\x18C\x0b\x00\x00\x00\x00"));
        assert!(is_zeof_frame(b"*\x18C\x18K\x00\x00\x00\x00"));
        assert!(is_zeof_frame(b"*\x18A\x0b\x00\x00\x00\x00"));
        assert!(is_zeof_frame(b"*\x18A\x18K\x00\x00\x00\x00"));
        assert!(is_zeof_frame(b"**\x18B0b00000000abcd\r\n"));
        assert!(is_zeof_frame(b"**\x18B0B00000000ABCD\r\n"));

        assert!(!is_zeof_frame(b"*\x18C\x0a\x00\x00\x00\x00")); // ZDATA
        assert!(!is_zeof_frame(b"*\x18A\x04\x00\x00\x00\x00")); // ZFILE
        assert!(!is_zeof_frame(b"**\x18B0800000000022d\r\n")); // ZFIN
        assert!(!is_zeof_frame(b"**\x18B0100000023be50\r\n")); // ZRINIT
    }

    #[tokio::test]
    async fn send_files_continues_after_zskip_and_reports_skipped_names_without_zfin() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.txt");
        let second = dir.path().join("second.txt");
        std::fs::write(&first, b"first-payload").unwrap();
        std::fs::write(&second, b"second-payload").unwrap();

        let (transport, mut from_client) = MockZmodemTransport::new("s-zskip");
        let (tx, mut incoming) = mpsc::channel::<Chunk>(1);
        let events = transport.events();
        let pump = tokio::spawn(async move {
            while let Ok(ev) = events.recv().await {
                if let TransportEvent::FileTransferOutput(data) = ev {
                    let (display, rx) = oneshot::channel();
                    if tx.send(Chunk { data, display }).await.is_err() {
                        break;
                    }
                    let _ = rx.await;
                }
            }
        });

        let receiver_task = tokio::spawn({
            let events_tx = transport.events_tx.clone();
            async move {
                let mut receiver = zmodem2::Receiver::with_flow_control(0, true).unwrap();
                receiver.set_manual_file_accept(true);
                let mut incoming_wire = Vec::new();
                let mut received_files: Vec<(String, Vec<u8>)> = Vec::new();
                let mut current_name = String::new();
                let mut current_data = Vec::new();
                let mut saw_session_complete = false;
                loop {
                    match receiver.poll() {
                        Action::WriteWire(packet) => {
                            let len = packet.len();
                            let _ = events_tx
                                .send(TransportEvent::FileTransferOutput(Bytes::copy_from_slice(
                                    packet,
                                )))
                                .await;
                            receiver.wire_written(len);
                        }
                        Action::WriteFile(data) => {
                            current_data.extend_from_slice(data);
                            let len = data.len();
                            receiver.file_written(len).unwrap();
                        }
                        Action::Event(Event::FileStarted(info)) => {
                            current_name = String::from_utf8_lossy(info.name).into_owned();
                            current_data.clear();
                            if current_name == "first.txt" {
                                receiver.skip_file().unwrap();
                            } else {
                                receiver.accept_file_at(0).unwrap();
                            }
                        }
                        Action::Event(Event::FileCompleted) => {
                            if !current_name.is_empty() && !current_data.is_empty() {
                                received_files.push((
                                    std::mem::take(&mut current_name),
                                    std::mem::take(&mut current_data),
                                ));
                            }
                        }
                        Action::Event(Event::SessionCompleted) => {
                            saw_session_complete = true;
                            break;
                        }
                        Action::Idle => {
                            if incoming_wire.is_empty() {
                                let Some(chunk) = from_client.recv().await else {
                                    break;
                                };
                                incoming_wire.extend_from_slice(&chunk);
                            } else {
                                let consumed = receiver.submit_wire(&incoming_wire).unwrap();
                                if consumed == 0 {
                                    let Some(chunk) = from_client.recv().await else {
                                        break;
                                    };
                                    incoming_wire.extend_from_slice(&chunk);
                                } else {
                                    incoming_wire.drain(..consumed);
                                }
                            }
                        }
                        other => panic!("unexpected receiver action: {other:?}"),
                    }
                }
                (received_files, saw_session_complete)
            }
        });

        let entries = collect_files(vec![first, second]).await.unwrap();
        let (status, _) = watch::channel(Progress::default());
        let zrinit = make_zrinit_wire();
        // Wait for initial ZRINIT from receiver_task before starting.
        let _ = incoming.recv().await.map(|c| {
            let _ = c.display.send(Bytes::new());
        });
        let outcome = send_files(
            transport.as_ref(),
            &mut incoming,
            zrinit,
            entries,
            &status,
            true,
            None,
        )
        .await
        .unwrap();
        assert_eq!(outcome.skipped_offer_indices, vec![0]);
        assert_eq!(outcome.completed_names, vec!["second.txt"]);
        assert!(!outcome.peer_cancelled);
        drop(transport);
        drop(incoming);
        pump.abort();
        let (received_files, saw_session_complete) = receiver_task.await.unwrap();
        assert!(
            !saw_session_complete,
            "ZFIN must not run when any offer was skipped"
        );
        assert_eq!(
            received_files,
            vec![("second.txt".to_owned(), b"second-payload".to_vec())]
        );
    }

    #[tokio::test]
    async fn start_remote_picker_cancel_and_peer_cancel_recover_cleanly() {
        // 1. Picker cancel (None) aborts remote rz and releases slot.
        let (transport, mut from_client) = MockZmodemTransport::new("s-picker-cancel");
        let adapter = LiveTerminalAdapter::new(TokioHandle::current());
        adapter.attach_transport(Arc::clone(&transport) as Arc<dyn TerminalTransport>);
        let pump = spawn_pump(&adapter, &transport);

        let closed = CancellationToken::new();
        let zrinit = Bytes::from(make_zrinit_wire());
        let job = start_remote(
            &adapter,
            &(Arc::clone(&transport) as Arc<dyn TerminalTransport>),
            &closed,
            zrinit.clone(),
            None,
        )
        .unwrap();
        assert!(
            adapter.upload.lock().is_some(),
            "slot must be reserved immediately"
        );

        let _ = job.selection.send(None);
        let outcome = tokio::time::timeout(Duration::from_secs(5), job.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(outcome, UploadOutcome::Cancelled);
        assert!(
            adapter.upload.lock().is_none(),
            "slot must be released on cancel"
        );
        let mut sent_bytes = Vec::new();
        while let Ok(chunk) = from_client.try_recv() {
            sent_bytes.extend_from_slice(&chunk);
        }
        assert!(sent_bytes.windows(5).any(|w| w == [0x18; 5]));
        assert!(sent_bytes.contains(&3));
        pump.abort();

        // 2. Peer 5x CAN while picker is open cancels immediately without waiting for selection.
        let (transport2, _from_client2) = MockZmodemTransport::new("s-peer-cancel");
        let adapter2 = LiveTerminalAdapter::new(TokioHandle::current());
        adapter2.attach_transport(Arc::clone(&transport2) as Arc<dyn TerminalTransport>);
        let pump2 = spawn_pump(&adapter2, &transport2);
        let closed2 = CancellationToken::new();
        let job2 = start_remote(
            &adapter2,
            &(Arc::clone(&transport2) as Arc<dyn TerminalTransport>),
            &closed2,
            zrinit,
            None,
        )
        .unwrap();
        let _keep_selection_pending = job2.selection;
        transport2.emit_wire(&[0x18; 5]).await;
        let outcome2 = tokio::time::timeout(Duration::from_secs(5), job2.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(outcome2, UploadOutcome::Cancelled);
        assert!(adapter2.upload.lock().is_none());
        pump2.abort();
    }

    #[tokio::test]
    async fn start_remote_ssh_conflicts_skip_all_finishes_zfin_and_partial_zskip_restores_accepted_modes(
    ) {
        use russh::server::{self, ChannelOpenHandle};
        use russh::{Channel, ChannelId};
        use std::borrow::Cow;

        struct ConflictProbeMockServer {
            execs: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
            pending: HashMap<ChannelId, (String, Vec<u8>)>,
        }

        impl server::Handler for ConflictProbeMockServer {
            type Error = russh::Error;

            async fn auth_password(
                &mut self,
                _user: &str,
                _password: &str,
            ) -> Result<server::Auth, Self::Error> {
                Ok(server::Auth::Accept)
            }

            async fn channel_open_session(
                &mut self,
                _channel: Channel<server::Msg>,
                reply: ChannelOpenHandle,
                _session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                reply.accept().await;
                Ok(())
            }

            async fn pty_request(
                &mut self,
                channel: ChannelId,
                _term: &str,
                _col_width: u32,
                _row_height: u32,
                _pix_width: u32,
                _pix_height: u32,
                _modes: &[(russh::Pty, u32)],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                session.channel_success(channel)?;
                Ok(())
            }

            async fn shell_request(
                &mut self,
                channel: ChannelId,
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                session.channel_success(channel)?;
                Ok(())
            }

            async fn exec_request(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                let cmd = String::from_utf8_lossy(data).into_owned();
                session.channel_success(channel)?;
                if cmd.contains("find_fg_leaf") {
                    self.execs.lock().push((cmd, Vec::new()));
                    session.data(
                        channel,
                        Bytes::from_static(
                            b"DIR\t/home/u\nEXIST\tdup.sh\t755\nEXIST\tskip.txt\t644\n",
                        ),
                    )?;
                    session.exit_status_request(channel, 0)?;
                    session.eof(channel)?;
                    session.close(channel)?;
                } else {
                    self.pending.insert(channel, (cmd, Vec::new()));
                }
                Ok(())
            }

            async fn data(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                _session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                if let Some((_, stdin)) = self.pending.get_mut(&channel) {
                    stdin.extend_from_slice(data);
                }
                Ok(())
            }

            async fn channel_eof(
                &mut self,
                channel: ChannelId,
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                if let Some((cmd, stdin)) = self.pending.remove(&channel) {
                    self.execs.lock().push((cmd, stdin));
                    session.exit_status_request(channel, 0)?;
                    session.eof(channel)?;
                    session.close(channel)?;
                }
                Ok(())
            }
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let execs = Arc::new(Mutex::new(Vec::<(String, Vec<u8>)>::new()));
        let execs_srv = Arc::clone(&execs);

        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[9u8; 32]).into());
        let srv_cfg = Arc::new(srv_cfg);
        let srv_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = server::run_stream(
                srv_cfg,
                stream,
                ConflictProbeMockServer {
                    execs: execs_srv,
                    pending: HashMap::new(),
                },
            )
            .await;
        });

        let (ev_tx, _ev_rx) = async_channel::bounded(16);
        let store: Arc<dyn netcatty_transport::ssh::HostKeyStore> =
            Arc::new(netcatty_transport::ssh::InMemoryHostKeyStore::new());
        let conn = Arc::new(
            SshClientConnection::connect(
                &netcatty_transport::types::SshConnectConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    username: "u".into(),
                    auth_method: netcatty_transport::types::SshAuthMethod::Password,
                    password: Some("pw".into()),
                    use_ssh_agent: false,
                    host_key_policy: netcatty_transport::types::HostKeyPolicy::AcceptAll,
                    ..Default::default()
                },
                store,
                ev_tx,
            )
            .await
            .unwrap(),
        );

        // A connected client alone has no working directory. Both uploads
        // belong to the same live shell, with ZMODEM bytes driven by the mock.
        let (tx, rx) = async_channel::unbounded();
        let shell = netcatty_transport::ssh::SshTransport::open_on_connection(
            netcatty_transport::types::SshConnectConfig {
                session_id: "upload".into(),
                ..Default::default()
            },
            Arc::clone(&conn),
            tx,
            rx,
        )
        .await
        .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let first_dir = dir.path().join("first");
        let second_dir = dir.path().join("second");
        std::fs::create_dir_all(&first_dir).unwrap();
        std::fs::create_dir_all(&second_dir).unwrap();
        let dup_a = first_dir.join("dup.sh");
        let dup_b = second_dir.join("dup.sh");
        let skip_file = dir.path().join("skip.txt");
        std::fs::write(&dup_a, b"first-dup").unwrap();
        std::fs::write(&dup_b, b"second-dup").unwrap();
        std::fs::write(&skip_file, b"skip-me").unwrap();

        // Part 1: Skip all conflicts -> finishes cleanly with ZFIN / OO, no rm or chmod.
        let (transport_skip, mut from_client_skip) = MockZmodemTransport::new(shell.session_id());
        let adapter_skip = LiveTerminalAdapter::new(TokioHandle::current());
        adapter_skip.attach_transport(Arc::clone(&transport_skip) as Arc<dyn TerminalTransport>);
        adapter_skip.attach_ssh_connection(Arc::clone(&conn));
        let pump_skip = spawn_pump(&adapter_skip, &transport_skip);
        let mut job_skip = start_remote(
            &adapter_skip,
            &(Arc::clone(&transport_skip) as Arc<dyn TerminalTransport>),
            &CancellationToken::new(),
            Bytes::from(make_zrinit_wire()),
            Some(shell.session_id().into()),
        )
        .unwrap();
        job_skip
            .selection
            .send(Some(vec![skip_file.clone()]))
            .unwrap();

        let req = job_skip.overwrite_requests.recv().await.unwrap();
        assert_eq!(req.filename, "skip.txt");
        let _ = req.respond.send(OverwriteDecision {
            action: OverwriteAction::Skip,
            apply_to_rest: false,
        });

        let zfin_peer = tokio::spawn({
            let transport_skip = Arc::clone(&transport_skip);
            async move {
                let mut seen = Vec::new();
                while !seen.windows(6).any(|w| w == b"**\x18B08") {
                    let chunk = from_client_skip.recv().await.unwrap();
                    seen.extend_from_slice(&chunk);
                }
                let mut zfin_reply = build_zfin_header();
                zfin_reply.extend_from_slice(b"shell$ ");
                transport_skip.emit_wire(&zfin_reply).await;
                let mut oo_seen = Vec::new();
                while !oo_seen.windows(2).any(|w| w == b"OO") {
                    let chunk = from_client_skip.recv().await.unwrap();
                    oo_seen.extend_from_slice(&chunk);
                }
            }
        });

        let skip_res = tokio::time::timeout(Duration::from_secs(5), job_skip.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(skip_res, UploadOutcome::Complete(Vec::new()));
        zfin_peer.await.unwrap();
        let shown_after_zfin = {
            transport_skip.events_tx.close();
            drop(transport_skip);
            pump_skip.await.unwrap()
        };
        assert_eq!(shown_after_zfin, b"shell$ ");
        assert_eq!(execs.lock().len(), 1, "skip-all must not call rm or chmod");

        // Part 2: Duplicate basenames overwritten, first ZSKIP'd, second accepted -> chmod STILL restores dup.sh 755.
        execs.lock().clear();
        let (transport2, mut from_client2) = MockZmodemTransport::new(shell.session_id());
        let adapter2 = LiveTerminalAdapter::new(TokioHandle::current());
        adapter2.attach_transport(Arc::clone(&transport2) as Arc<dyn TerminalTransport>);
        adapter2.attach_ssh_connection(Arc::clone(&conn));
        let pump2 = spawn_pump(&adapter2, &transport2);
        let mut job2 = start_remote(
            &adapter2,
            &(Arc::clone(&transport2) as Arc<dyn TerminalTransport>),
            &CancellationToken::new(),
            Bytes::from(make_zrinit_wire()),
            Some(shell.session_id().into()),
        )
        .unwrap();
        job2.selection
            .send(Some(vec![dup_a, dup_b, skip_file]))
            .unwrap();

        let prompt_handler = tokio::spawn(async move {
            let r1 = job2.overwrite_requests.recv().await.unwrap();
            assert_eq!(r1.filename, "dup.sh");
            let _ = r1.respond.send(OverwriteDecision {
                action: OverwriteAction::Overwrite,
                apply_to_rest: false,
            });
            let r2 = job2.overwrite_requests.recv().await.unwrap();
            assert_eq!(r2.filename, "dup.sh");
            let _ = r2.respond.send(OverwriteDecision {
                action: OverwriteAction::Overwrite,
                apply_to_rest: false,
            });
            let r3 = job2.overwrite_requests.recv().await.unwrap();
            assert_eq!(r3.filename, "skip.txt");
            let _ = r3.respond.send(OverwriteDecision {
                action: OverwriteAction::Skip,
                apply_to_rest: false,
            });
            job2.result.await.unwrap()
        });

        let receiver2 = tokio::spawn({
            let events_tx2 = transport2.events_tx.clone();
            async move {
                let mut receiver = zmodem2::Receiver::with_flow_control(0, true).unwrap();
                receiver.set_manual_file_accept(true);
                let _ = receiver.poll(); // initial ZRINIT already fed to start_remote
                receiver.wire_written(make_zrinit_wire().len());
                let mut wire_in = Vec::new();
                let mut offer_no = 0usize;
                let mut can_count = 0usize;
                loop {
                    match receiver.poll() {
                        Action::WriteWire(packet) => {
                            let len = packet.len();
                            let _ = events_tx2
                                .send(TransportEvent::FileTransferOutput(Bytes::copy_from_slice(
                                    packet,
                                )))
                                .await;
                            receiver.wire_written(len);
                        }
                        Action::WriteFile(data) => {
                            let n = data.len();
                            receiver.file_written(n).unwrap();
                        }
                        Action::Event(Event::FileStarted(_)) => {
                            offer_no += 1;
                            if offer_no == 1 {
                                receiver.skip_file().unwrap();
                            } else {
                                receiver.accept_file_at(0).unwrap();
                            }
                        }
                        Action::Event(Event::FileCompleted) => {}
                        Action::Event(Event::SessionCompleted) => break,
                        Action::Idle => {
                            if wire_in.is_empty() {
                                let Some(chunk) = from_client2.recv().await else {
                                    break;
                                };
                                for &b in &chunk {
                                    can_count = if b == 0x18 { can_count + 1 } else { 0 };
                                    if can_count >= 5 {
                                        return;
                                    }
                                }
                                wire_in.extend_from_slice(&chunk);
                            } else {
                                let consumed = receiver.submit_wire(&wire_in).unwrap();
                                if consumed == 0 {
                                    let Some(chunk) = from_client2.recv().await else {
                                        break;
                                    };
                                    for &b in &chunk {
                                        can_count = if b == 0x18 { can_count + 1 } else { 0 };
                                        if can_count >= 5 {
                                            return;
                                        }
                                    }
                                    wire_in.extend_from_slice(&chunk);
                                } else {
                                    wire_in.drain(..consumed);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        });

        let err = tokio::time::timeout(Duration::from_secs(5), prompt_handler)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "Remote skipped some files (not overwritten): dup.sh"
        );
        receiver2.await.unwrap();
        let recorded = execs.lock().clone();
        assert_eq!(
            recorded.len(),
            3,
            "expected probe + rm + chmod: {recorded:?}"
        );
        assert!(
            recorded[1].0.contains("rm -f -- \"$@\"") && recorded[1].0.contains("'/home/u/dup.sh'")
        );
        assert_eq!(recorded[1].1, b"NETCATTY_ZMODEM_COMMIT\n");
        assert!(
            recorded[2].0.contains("chmod \"$1\" \"$2\"")
                && recorded[2].0.contains("'755' '/home/u/dup.sh'")
        );
        assert_eq!(recorded[2].1, b"NETCATTY_ZMODEM_COMMIT\n");
        pump2.abort();
        let _ = conn.disconnect().await;
        srv_task.abort();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires a local lrzsz rz receiver"]
    async fn local_lrzsz_remote_rz_cancel_zskip_and_rerun_recover_shell() {
        use download::sentry::{Input, Sentry};
        let src = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let file = src.path().join("hello.txt");
        std::fs::write(&file, b"fresh-upload-payload").unwrap();

        let shell = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                program: Some("/bin/sh".into()),
                cwd: Some(dest.path().into()),
                env: vec![("PS1".into(), "NCT$ ".into())],
                ..Default::default()
            })
            .unwrap(),
        );
        let adapter = LiveTerminalAdapter::new(TokioHandle::current());
        adapter.attach_transport(Arc::clone(&shell) as Arc<dyn TerminalTransport>);
        let (upload_tx, mut upload_rx) = mpsc::channel::<RemoteUpload>(4);
        let visible = Arc::new(Mutex::new(Vec::<u8>::new()));
        let visible_bg = Arc::clone(&visible);
        let closed = CancellationToken::new();
        let pump = {
            let rx = shell.events();
            let adapter = Arc::clone(&adapter);
            let shell = Arc::clone(&shell) as Arc<dyn TerminalTransport>;
            let closed = closed.clone();
            tokio::spawn(async move {
                let mut sentry = Sentry::default();
                loop {
                    let deadline = sentry.deadline();
                    let (ev, expired) = tokio::select! {
                        biased;
                        _ = closed.cancelled() => break,
                        _ = async {
                            if let Some(d) = deadline {
                                tokio::time::sleep_until(d).await;
                            }
                        }, if deadline.is_some() => (TransportEvent::FileTransferOutput(sentry.expire()), true),
                        recv = rx.recv() => match recv {
                            Ok(ev) => (ev, false),
                            Err(_) => break,
                        }
                    };
                    if let TransportEvent::Output(bytes)
                    | TransportEvent::FileTransferOutput(bytes) = ev
                    {
                        let capturing = adapter.upload.lock().is_some();
                        let out = if capturing && !expired {
                            adapter
                                .filter_upload_output(bytes, Some(shell.as_ref()))
                                .await
                        } else if !expired {
                            match sentry.feed_with(bytes, tokio::time::Instant::now(), true, true) {
                                Input::Text(text) => text,
                                Input::Upload { text, wire } => {
                                    let job = start_remote(&adapter, &shell, &closed, wire, None)
                                        .unwrap();
                                    let _ = upload_tx.send(job).await;
                                    text
                                }
                                Input::Download { text, .. } => text,
                            }
                        } else {
                            bytes
                        };
                        if !out.is_empty() {
                            visible_bg.lock().extend_from_slice(&out);
                        }
                    }
                }
            })
        };

        // 1. Run `rz`, cancel picker, verify Cancelled and shell recovers.
        shell.write(Bytes::from_static(b"rz\r")).await.unwrap();
        let job1 = tokio::time::timeout(Duration::from_secs(10), upload_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let _ = job1.selection.send(None);
        let res1 = tokio::time::timeout(Duration::from_secs(10), job1.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(res1, UploadOutcome::Cancelled);
        assert!(!dest.path().join("hello.txt").exists());
        // A PTY can echo input even if rz still owns it. Require shell expansion.
        let check_shell = async |phase: &str| {
            visible.lock().clear();
            shell
                .write(Bytes::from(format!("printf 'AFTER_%s\\n' {phase}\r")))
                .await
                .unwrap();
            let expected = format!("AFTER_{phase}");
            tokio::time::timeout(Duration::from_secs(5), async {
                while !visible
                    .lock()
                    .windows(expected.len())
                    .any(|w| w == expected.as_bytes())
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .expect("shell did not execute printf");
        };
        check_shell("CANCEL").await;

        // 2. Immediately re-run `rz` and upload `hello.txt`.
        shell.write(Bytes::from_static(b"rz\r")).await.unwrap();
        let Ok(Some(job2)) = tokio::time::timeout(Duration::from_secs(10), upload_rx.recv()).await
        else {
            panic!(
                "job2 did not start; visible={:?}",
                String::from_utf8_lossy(&visible.lock())
            );
        };
        visible.lock().clear();
        let _ = job2.selection.send(Some(vec![file.clone()]));
        let res2 = tokio::time::timeout(Duration::from_secs(10), job2.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(res2, UploadOutcome::Complete(vec!["hello.txt".into()]));
        assert_eq!(
            std::fs::read(dest.path().join("hello.txt")).unwrap(),
            b"fresh-upload-payload"
        );

        // ZFIN can complete before rz restores the terminal and returns to sh.
        tokio::time::timeout(Duration::from_secs(5), async {
            while !visible.lock().windows(5).any(|w| w == b"NCT$ ") {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("no shell prompt after rerun");

        // 3. Re-run `rz` (without `-y`) while `hello.txt` exists -> ZSKIP fails loudly, existing file untouched, shell recovers.
        std::fs::write(dest.path().join("hello.txt"), b"keep-protected").unwrap();
        shell.write(Bytes::from_static(b"rz\r")).await.unwrap();
        let job3 = tokio::time::timeout(Duration::from_secs(10), upload_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let _ = job3.selection.send(Some(vec![file]));
        let err3 = tokio::time::timeout(Duration::from_secs(10), job3.result)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(
            err3.to_string(),
            "Remote protected existing files and skipped the upload (not overwritten): hello.txt"
        );
        assert_eq!(
            std::fs::read(dest.path().join("hello.txt")).unwrap(),
            b"keep-protected"
        );

        check_shell("ZSKIP").await;

        closed.cancel();
        shell.close().await.unwrap();
        pump.abort();
    }

    #[test]
    fn zmodem_echo_suppressor_windows_and_zsinit_guard() {
        let mut sup = PendingEchoSuppressor::default();
        let t0 = std::time::Instant::now();
        sup.record_outgoing(b"**\x18B000000", t0);
        sup.record_rz_drop_echo(b"rz -y\r\n", t0);
        // Within 1500ms both outgoing and rz -y echo are stripped
        let cleaned = sup.strip_echoed(
            b"rz -y\r\n**\x18B000000prompt$ ",
            t0 + std::time::Duration::from_millis(500),
        );
        assert_eq!(cleaned, b"prompt$ ");

        // After 1500ms outgoing expires, but rz -y 5s suppression still applies
        sup.record_outgoing(b"OLD_OUT", t0);
        sup.record_rz_drop_echo(b"rz -y\r", t0);
        let cleaned2 = sup.strip_echoed(b"rz -y\rOLD_OUT", t0 + std::time::Duration::from_secs(2));
        assert_eq!(cleaned2, b"OLD_OUT");

        assert!(is_zsinit_frame(b"**\x18B020000"));
        assert!(is_zsinit_frame(b"*\x18A\x02rest"));
        assert!(!is_zsinit_frame(b"**\x18B000000"));
    }

    fn handshake_chunks(
        chunks: &[&[u8]],
        marker: &[u8],
        command: Option<&[u8]>,
    ) -> (Handshake, Vec<u8>) {
        let mut pending = Vec::new();
        let mut echo = command.map(DragDropCommandEcho::new);
        let mut shown = Vec::new();
        let mut last = Handshake::More;
        for bytes in chunks {
            let (reply, mut got) = oneshot::channel();
            last = handshake(
                &mut pending,
                Chunk {
                    data: Bytes::copy_from_slice(bytes),
                    display: reply,
                },
                marker,
                echo.as_mut(),
            );
            shown.extend(got.try_recv().unwrap());
            if !matches!(last, Handshake::More) {
                break;
            }
        }
        (last, shown)
    }

    #[test]
    fn handshake_matches_only_one_wrapped_drop_echo() {
        // Bash 5.3, 112-column PTY: Readline redrew the last column after CR.
        let command = b" sh -lc 'if command -v rz >/dev/null 2>&1; then exec rz -y; else printf \"\\033]1337;NetcattyRzMissing=95f6123270ad4d77be63058f54dc6469\\007\"; fi'\r";
        let wrapped = b" sh -lc 'if command -v rz >/dev/null 2>&1; then exec rz -y; else printf \"\\033]1337;NetcattyRzMissing=95f612\r23270ad4d77be63058f54dc6469\\007\"; fi'\r\n";
        let mut other = wrapped.to_vec();
        other[wrapped.len() - 15] = b'f';
        let marker = b"\x1b]1337;NetcattyRzMissing=95f6123270ad4d77be63058f54dc6469\x07";
        for split in 0..=wrapped.len() {
            let (result, shown) = handshake_chunks(
                &[
                    &other,
                    &wrapped[..split],
                    &wrapped[split..],
                    wrapped,
                    marker,
                ],
                marker,
                Some(command),
            );
            assert!(matches!(result, Handshake::Missing));
            assert_eq!(
                shown,
                [other.as_slice(), b"\r\n", wrapped].concat(),
                "split {split}"
            );
        }
        let mut chunks: Vec<_> = wrapped.chunks(1).collect();
        chunks.extend([b"notice ".as_slice(), RZ]);
        let (result, shown) = handshake_chunks(&chunks, marker, Some(command));
        assert!(matches!(result, Handshake::Ready(_)));
        assert_eq!(shown, b"\r\nnotice \r\n");
    }

    #[test]
    fn handshake_separates_drop_output_across_echo_and_header_splits() {
        let command = b" rz -y\r";
        let marker = b"\x1b]1337;NetcattyRzMissing=test\x07";
        for (text, boundary, expected) in [
            (b"".as_slice(), marker.as_slice(), b"\r\n".as_slice()),
            (b"waiting.", RZ, b"\r\nwaiting.\r\n"),
            (b"waiting.\r", RZ, b"\r\nwaiting.\r\n"),
            (b"waiting.\r\n", RZ, b"\r\nwaiting.\r\n"),
            (b"notice\n", RZ, b"\r\nnotice\n"),
            (b"", RZ, b"\r\n"),
        ] {
            let stream = [command.as_slice(), b"\n", text, boundary].concat();
            for split in 0..=stream.len() {
                let (result, shown) =
                    handshake_chunks(&[&stream[..split], &stream[split..]], marker, Some(command));
                assert_eq!(shown, expected, "split {split}: {text:?}");
                if boundary == RZ {
                    assert!(matches!(result, Handshake::Ready(wire) if wire == RZ));
                } else {
                    assert!(matches!(result, Handshake::Missing));
                }
            }
        }
        let (_, shown) = handshake_chunks(&[b"ordinary output", RZ], marker, Some(command));
        assert_eq!(shown, b"ordinary output");
    }

    #[test]
    fn handshake_suppresses_probe_and_rz_echo_when_rz_is_present_or_missing() {
        let marker = b"\x1b]1337;NetcattyRzMissing=test\x07";
        let probe = b" sh -lc 'if command -v rz >/dev/null 2>&1; then exec rz -y; else printf \"\\033]1337;NetcattyRzMissing=test\\007\"; fi'\r";
        let mut probe_echo = probe.to_vec();
        probe_echo.push(b'\n');
        let (ready, shown_ready) = handshake_chunks(
            &[b"prompt$ ", b" rz -y\r", b"\n", &[RZ, b"rest"].concat()],
            marker,
            Some(b" rz -y\r"),
        );
        match ready {
            Handshake::Ready(wire) => assert_eq!(wire, [RZ, b"rest"].concat()),
            other => panic!("expected ready, got {other:?}"),
        }
        assert_eq!(shown_ready, b"prompt$ \r\n");
        assert!(!shown_ready.windows(5).any(|w| w == b"rz -y"));

        let mut missing_chunks = vec![b"hello".as_slice(), probe_echo.as_slice(), marker];
        let (missing, shown_missing) = handshake_chunks(&missing_chunks, marker, Some(probe));
        assert!(matches!(missing, Handshake::Missing));
        assert_eq!(shown_missing, b"hello\r\n");
        missing_chunks.clear();

        let split_at = probe_echo.len() / 2;
        let (missing_split, shown_split) = handshake_chunks(
            &[
                &probe_echo[..split_at],
                &probe_echo[split_at..],
                b"after",
                marker,
            ],
            marker,
            Some(probe),
        );
        assert!(matches!(missing_split, Handshake::Missing));
        assert_eq!(shown_split, b"\r\nafter");
        assert!(!shown_split
            .windows(b"command -v rz".len())
            .any(|w| w == b"command -v rz"));
    }

    fn spawn_display_pump(
        transport: &Arc<MockZmodemTransport>,
        incoming: mpsc::Sender<Chunk>,
        shown: Arc<Mutex<Vec<u8>>>,
    ) -> tokio::task::JoinHandle<()> {
        let events = transport.events();
        tokio::spawn(async move {
            while let Ok(ev) = events.recv().await {
                if let TransportEvent::FileTransferOutput(data) | TransportEvent::Output(data) = ev
                {
                    let (display, rx) = oneshot::channel();
                    if incoming.send(Chunk { data, display }).await.is_err() {
                        break;
                    }
                    if let Ok(plain) = rx.await {
                        shown.lock().extend_from_slice(&plain);
                    }
                }
            }
        })
    }

    #[tokio::test]
    async fn handshake_hides_in_band_probe_echo_when_rz_is_missing_or_present() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"payload").unwrap();

        let (transport, mut from_client) = MockZmodemTransport::new("echo-missing");
        let (tx, incoming) = mpsc::channel(1);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let pump = spawn_display_pump(&transport, tx, Arc::clone(&shown));
        let peer = tokio::spawn({
            let transport = Arc::clone(&transport);
            async move {
                let mut written = Vec::new();
                while !written.windows(13).any(|w| w == b"command -v rz") {
                    let chunk = from_client.recv().await.unwrap();
                    written.extend_from_slice(&chunk);
                }
                assert!(written.starts_with(b" "));
                let mut echo = written.clone();
                if echo.last() == Some(&b'\r') {
                    echo.push(b'\n');
                }
                transport.emit_wire(&echo).await;
                let nonce_start = written
                    .windows(b"NetcattyRzMissing=".len())
                    .position(|w| w == b"NetcattyRzMissing=")
                    .unwrap()
                    + b"NetcattyRzMissing=".len();
                let nonce_end = written[nonce_start..]
                    .iter()
                    .position(|b| !b.is_ascii_hexdigit())
                    .map(|i| nonce_start + i)
                    .unwrap();
                let nonce = String::from_utf8_lossy(&written[nonce_start..nonce_end]);
                let marker = format!("\x1b]1337;NetcattyRzMissing={nonce}\x07");
                transport.emit_wire(marker.as_bytes()).await;
                written
            }
        });
        let (status, _) = watch::channel(Progress::default());
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            send(
                transport.as_ref(),
                incoming,
                vec![file.path().to_owned()],
                true,
                status,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(outcome, Outcome::Missing));
        let written = peer.await.unwrap();
        assert!(written
            .windows(b"command -v rz".len())
            .any(|w| w == b"command -v rz"));
        let visible = shown.lock().clone();
        assert!(!visible
            .windows(b"command -v rz".len())
            .any(|w| w == b"command -v rz"));
        pump.abort();

        let (transport, mut from_client) = MockZmodemTransport::new("echo-present");
        let (tx, incoming) = mpsc::channel(1);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let pump = spawn_display_pump(&transport, tx, Arc::clone(&shown));
        let peer = tokio::spawn({
            let transport = Arc::clone(&transport);
            async move {
                let mut written = Vec::new();
                while !written.windows(5).any(|w| w == b"rz -y") {
                    let chunk = from_client.recv().await.unwrap();
                    written.extend_from_slice(&chunk);
                }
                assert_eq!(written, b" rz -y\r");
                transport.emit_wire(b" rz -y\r\n").await;
                transport.emit_wire(RZ).await;
                transport.emit_wire(&[0x18; 5]).await;
                written
            }
        });
        let (status, _) = watch::channel(Progress::default());
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            send(
                transport.as_ref(),
                incoming,
                vec![file.path().to_owned()],
                false,
                status,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(outcome, Outcome::Cancelled));
        peer.await.unwrap();
        let visible = shown.lock().clone();
        assert!(!visible.windows(5).any(|w| w == b"rz -y"));
        pump.abort();
    }

    #[derive(Clone, Copy)]
    enum RzProbeMode {
        Present,
        Missing,
    }

    struct RzProbeMockServer {
        mode: RzProbeMode,
        execs: Arc<Mutex<Vec<String>>>,
    }

    impl russh::server::Handler for RzProbeMockServer {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            _user: &str,
            _password: &str,
        ) -> Result<russh::server::Auth, Self::Error> {
            Ok(russh::server::Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: russh::Channel<russh::server::Msg>,
            reply: russh::server::ChannelOpenHandle,
            _session: &mut russh::server::Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: russh::ChannelId,
            data: &[u8],
            session: &mut russh::server::Session,
        ) -> Result<(), Self::Error> {
            let cmd = String::from_utf8_lossy(data).into_owned();
            self.execs.lock().push(cmd);
            session.channel_success(channel)?;
            let code = if matches!(self.mode, RzProbeMode::Present) {
                0
            } else {
                1
            };
            session.exit_status_request(channel, code)?;
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    async fn connect_rz_probe_ssh(
        mode: RzProbeMode,
        single_channel: bool,
    ) -> (
        Arc<SshClientConnection>,
        Arc<Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use russh::server;
        use std::borrow::Cow;

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let execs = Arc::new(Mutex::new(Vec::<String>::new()));
        let execs_srv = Arc::clone(&execs);
        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[11u8; 32]).into());
        let srv_cfg = Arc::new(srv_cfg);
        let srv_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = server::run_stream(
                srv_cfg,
                stream,
                RzProbeMockServer {
                    mode,
                    execs: execs_srv,
                },
            )
            .await;
        });
        let (ev_tx, _ev_rx) = async_channel::bounded(16);
        let store: Arc<dyn netcatty_transport::ssh::HostKeyStore> =
            Arc::new(netcatty_transport::ssh::InMemoryHostKeyStore::new());
        let conn = Arc::new(
            SshClientConnection::connect(
                &netcatty_transport::types::SshConnectConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    username: "u".into(),
                    auth_method: netcatty_transport::types::SshAuthMethod::Password,
                    password: Some("pw".into()),
                    use_ssh_agent: false,
                    host_key_policy: netcatty_transport::types::HostKeyPolicy::AcceptAll,
                    single_channel_ssh: single_channel,
                    ..Default::default()
                },
                store,
                ev_tx,
            )
            .await
            .unwrap(),
        );
        (conn, execs, srv_task)
    }

    #[tokio::test]
    async fn interrupted_handshake_returns_unconfirmed_terminal_text() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"payload").unwrap();
        for cancel in [true, false] {
            let adapter = LiveTerminalAdapter::new(TokioHandle::current());
            let (transport, mut writes) = MockZmodemTransport::new("interrupted");
            adapter.attach_transport(transport);
            let (ui, output) = async_channel::unbounded();
            let job = adapter
                .start_drag_drop(
                    vec![file.path().to_owned()],
                    true,
                    CancellationToken::new(),
                    ui,
                )
                .unwrap();
            let command = writes.recv().await.unwrap();
            let partial = command.slice(..12);
            assert!(adapter
                .filter_upload_output(partial.clone(), None)
                .await
                .is_empty());
            if cancel {
                job.cancel.cancel();
                assert!(matches!(
                    job.result.await.unwrap().unwrap(),
                    Outcome::Cancelled
                ));
            } else {
                adapter.upload.lock().take(); // disconnect the handshake channel
                assert!(job.result.await.unwrap().is_err());
            }
            assert!(
                matches!(output.try_recv(), Ok(TerminalByteEvent::Output { bytes, .. }) if bytes == partial)
            );
            let next = Bytes::from_static(b"next prompt$ ");
            assert_eq!(adapter.filter_upload_output(next.clone(), None).await, next);
        }
    }

    #[tokio::test]
    async fn active_pty_decides_rz_even_when_outer_ssh_disagrees() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"payload").unwrap();

        for (mode, single_channel) in [
            (RzProbeMode::Missing, false),
            (RzProbeMode::Present, false),
            (RzProbeMode::Present, true),
        ] {
            let (conn, execs, srv_task) = connect_rz_probe_ssh(mode, single_channel).await;
            let (transport, mut writes) = MockZmodemTransport::new("nested-shell");
            let adapter = LiveTerminalAdapter::new(TokioHandle::current());
            adapter.attach_transport(transport);
            adapter.attach_ssh_connection(conn.clone());
            let (ui, _output) = async_channel::unbounded();
            let job = adapter
                .start_drag_drop(
                    vec![file.path().to_owned()],
                    true,
                    CancellationToken::new(),
                    ui,
                )
                .unwrap();
            let command = tokio::time::timeout(Duration::from_secs(5), writes.recv())
                .await
                .unwrap()
                .unwrap();
            let command = std::str::from_utf8(&command).unwrap();
            let (_, tail) = command.split_once("NetcattyRzMissing=").unwrap();
            let (nonce, _) = tail.split_once('\\').unwrap();
            if matches!(mode, RzProbeMode::Missing) {
                // The nested receiver starts and cancels rather than falling back to A.
                adapter
                    .filter_upload_output(Bytes::from_static(RZ), None)
                    .await;
                adapter
                    .filter_upload_output(Bytes::from_static(&[0x18; 5]), None)
                    .await;
                assert!(matches!(
                    job.result.await.unwrap().unwrap(),
                    Outcome::Cancelled
                ));
            } else {
                let marker = format!("\x1b]1337;NetcattyRzMissing={nonce}\x07");
                adapter
                    .filter_upload_output(Bytes::from(marker), None)
                    .await;
                assert!(matches!(
                    job.result.await.unwrap().unwrap(),
                    Outcome::Missing
                ));
            }
            assert!(execs.lock().is_empty());
            let _ = conn.disconnect().await;
            srv_task.abort();
        }
    }
}
