use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_terminal::TerminalEngine;

    #[tokio::test]
    async fn visible_toolbar_resumes_after_remount_without_a_show_event() {
        let adapter = LiveTerminalAdapter::new(TokioHandle::current());
        adapter.set_server_stats_interval(Some(5));
        adapter.set_server_stats_visibility(false);
        adapter.set_server_stats_interval(None);
        assert!(adapter.stats_control().borrow().hidden);
        adapter.set_server_stats_interval(Some(5));
        let mut rx = adapter.stats_control().subscribe();
        assert!(!rx.borrow().hidden);
        assert_eq!(rx.borrow_and_update().interval_secs, Some(5));
        adapter.set_server_stats_interval(Some(5));
        assert!(!rx.has_changed().unwrap(), "rendering must not restart the timer");
    }

    #[tokio::test]
    async fn script_output_matches_decoded_terminal_across_multibyte_and_escape_splits() {
        let rt = tokio::runtime::Handle::current();
        let recording = AttemptSessionLog::new(rt.clone(), 1);
        recording.set_encoding("gb18030");
        let script = Arc::new(ScriptOutputBuffer::default());
        recording.start_history();
        let (tx, rx) = async_channel::unbounded();
        let observed = Arc::new(Mutex::new(Vec::new()));
        let capture = Arc::clone(&observed);
        let callbacks = TerminalRuntimeCallbacks {
            on_output_bytes: Some(Arc::new(move |_, bytes| {
                capture.lock().extend_from_slice(bytes)
            })),
            ..Default::default()
        };
        let wire = recording.encode_input(Bytes::from_static(
            "前\x1b[31m中文\x1b[0m\x1b]0;密码 $ \x07后".as_bytes(),
        ));
        for b in wire.iter() {
            forward_transport_event(
                TransportEvent::Output(Bytes::copy_from_slice(&[*b])),
                "split",
                &tx,
                &callbacks,
                &script,
                &recording,
                &rt,
            )
            .await;
        }
        let mut screen = Vec::new();
        while let Ok(TerminalByteEvent::Output { bytes, .. }) = rx.try_recv() {
            screen.extend_from_slice(&bytes);
        }
        assert_eq!(observed.lock().as_slice(), screen.as_slice());
        assert_eq!(
            String::from_utf8(screen).unwrap(),
            "前\x1b[31m中文\x1b[0m\x1b]0;密码 $ \x07后"
        );
        assert_eq!(script.read_tail(0), "前中文后");
        assert_eq!(recording.finish_history(), "前\x1b[31m中文\x1b[0m后");
    }

    #[test]
    fn host_entry_maps_all_six_terminal_protocols_and_skips_rdp_vnc() {
        let make = |protocol| HostEntry {
            group: None,
            companion_rdp: false,
            companion_vnc: false,
            vault_index: usize::MAX,
            notes: None,
            avatar: None,
            id: "h1".into(),
            label: "demo".into(),
            hostname: "127.0.0.1".into(),
            username: "tester".into(),
            port: 0,
            distro: "alpine".into(),
            protocol,
            domain: None,
            local_shell_name: None,
            tags: Vec::new(),
            created_at: 0,
        };

        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Local), None)
                .unwrap()
                .protocol_badge(),
            "local"
        );
        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Ssh), Some("pw".into()))
                .unwrap()
                .protocol_badge(),
            "ssh"
        );
        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Telnet), None)
                .unwrap()
                .protocol_badge(),
            "telnet"
        );
        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Serial), None)
                .unwrap()
                .protocol_badge(),
            "serial"
        );
        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Mosh), None)
                .unwrap()
                .protocol_badge(),
            "mosh"
        );
        assert_eq!(
            launch_spec_from_host(&make(HostProtocol::Et), None)
                .unwrap()
                .protocol_badge(),
            "et"
        );
        for (protocol, port) in [
            (HostProtocol::Ssh, 2222), (HostProtocol::Mosh, 2223),
            (HostProtocol::Telnet, 2323), (HostProtocol::Et, 9022),
        ] {
            let mut host = make(protocol);
            host.hostname = "fe80::1%en0".into();
            host.port = port;
            let mut spec = launch_spec_from_host(&host, None).unwrap();
            if let TerminalLaunchSpec::EternalTerminal(config) = &mut spec { config.ssh_port = Some(22); }
            assert_eq!(spec.connection_address("stale-tab-host"), format!("[fe80::1%en0]:{port}"));
        }
        assert!(launch_spec_from_host(&make(HostProtocol::Rdp), None).is_none());
        assert!(launch_spec_from_host(&make(HostProtocol::Vnc), None).is_none());
    }

    #[test]
    fn auth_prompt_host_key_decision_bridges_back_to_transport() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (tx, rx) = async_channel::bounded(1);
        let prompt = AuthPrompt::HostKeyVerify {
            hostname: "127.0.0.1".into(),
            port: 22222,
            key_type: "ssh-ed25519".into(),
            fingerprint_sha256: "SHA256:test".into(),
            disputed: false,
            previous_fingerprint: None,
            respond: tx,
        };
        let bridged = bridge_auth_prompt(prompt, rt.handle());
        if let TerminalPrompt::HostKeyVerify { respond, .. } = bridged {
            respond
                .try_send(TermHostKeyDecision::AcceptAndSave)
                .unwrap();
        } else {
            panic!("expected HostKeyVerify");
        }
        let received = rt.block_on(async { rx.recv().await.unwrap() });
        assert_eq!(received, TransportHostKeyDecision::AcceptAndSave);
    }

    #[test]
    fn live_local_pty_echo_round_trips_through_adapter_and_terminal_engine() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        let adapter = LiveTerminalAdapter::new(rt.handle().clone());
        let engine = Arc::new(TerminalEngine::new(80, 24, 500));

        let pty = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                launch_target: None,
                startup_command:None,
                ssh_input_compatibility: None,
                session_id: "test-local-pty".into(),
                program: Some("/bin/sh".into()),
                args: Vec::new(),
                cwd: None,
                env: Vec::new(),
                cols: 80,
                rows: 24,
                term: "xterm-256color".into(),
            })
            .expect("spawn local /bin/sh PTY"),
        );

        let rx = pty.events();
        adapter.attach_transport(pty.clone());

        let engine_bg = Arc::clone(&engine);
        let reader = rt.spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let TransportEvent::Output(bytes) = ev {
                    engine_bg.feed_bytes(&bytes);
                }
            }
        });

        adapter.send_bytes(Bytes::from_static(b"echo NETCATTY_LIVE_PTY_OK\r"));

        let mut found = false;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            let snap = engine.screen_snapshot_text(24);
            if snap.contains("NETCATTY_LIVE_PTY_OK") {
                found = true;
                break;
            }
        }
        adapter.close();
        reader.abort();
        assert!(
            found,
            "expected echoed marker in TerminalEngine snapshot, got: {:?}",
            engine.screen_snapshot_text(24)
        );
    }

    #[tokio::test]
    async fn real_handshake_progress_and_history_cover_connected_and_failed_attempts() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut peer, _) = listener.accept().await.unwrap();
            peer.write_all(b"diagnostic marker\r\n").await.unwrap();
        });
        let telnet = TerminalLaunchSpec::Telnet(TelnetConfig {
            hostname: "127.0.0.1".into(), port, ..Default::default()
        });
        for spec in [telnet, TerminalLaunchSpec::Ssh(SshConnectConfig {
            hostname: "127.0.0.1".into(), port, ..Default::default()
        })] {
            let expect_success = matches!(spec, TerminalLaunchSpec::Telnet(_));
            let (ui_tx, ui_rx) = async_channel::unbounded();
            let (log_tx, log_rx) = async_channel::unbounded();
            let callbacks = TerminalRuntimeCallbacks {
                on_connection_log: Some(Arc::new(move |event| log_tx.try_send(event).unwrap())),
                ..Default::default()
            };
            let cancel = CancellationToken::new();
            let adapter = LiveTerminalAdapter::new(TokioHandle::current());
            let script_output = Arc::new(ScriptOutputBuffer::default());
            let boot_epochs = Arc::new(SessionBootEpochRegistry::new());
            let slot_handle = RuntimeSlotHandle::new(
                1,
                cancel.clone(),
                Arc::clone(&adapter),
                ui_tx.clone(),
                Arc::clone(&script_output),
            );
            TerminalSessionManager::launch_transport_task(
                TokioHandle::current(), "test".into(), "Loopback".into(), format!("127.0.0.1:{port}"),
                spec, None, None, None, Arc::new(InMemoryHostKeyStore::new()), adapter,
                ui_tx, callbacks, cancel, now_millis(),
                script_output,
                boot_epochs, slot_handle, Arc::new(tokio::sync::Mutex::new(())), 1,
            );
            let start = log_rx.recv().await.unwrap();
            assert!(start.ended_at_ms.is_none());
            let end = tokio::time::timeout(Duration::from_secs(5), log_rx.recv()).await.unwrap().unwrap();
            assert_eq!(start.id, end.id);
            assert!(end.ended_at_ms.is_some());
            let mut stages = Vec::new();
            while let Ok(event) = ui_rx.try_recv() {
                if let TerminalByteEvent::ConnectionProgress(p) = event {
                    assert!(!p.log_line.is_empty());
                    stages.push(p.stage);
                }
            }
            assert_eq!(stages.first(), Some(&TerminalConnectionStage::Connecting));
            if expect_success {
                assert!(end.transcript.contains("diagnostic marker"));
                assert_eq!(stages.last(), Some(&TerminalConnectionStage::Connected));
            } else {
                assert_eq!(stages.last(), Some(&TerminalConnectionStage::Error));
                assert!(!stages.contains(&TerminalConnectionStage::Connected));
            }
        }
        server.await.unwrap();
    }

    #[test]
    fn connection_progress_and_distro_events_forward_to_terminal_byte_stream() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (ui_tx, ui_rx) = async_channel::bounded::<TerminalByteEvent>(8);
        let seen_progress = Arc::new(Mutex::new(Vec::<ConnectionProgressEvent>::new()));
        let seen_progress_cb = Arc::clone(&seen_progress);
        let seen_distro = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_distro_cb = Arc::clone(&seen_distro);
        let callbacks = TerminalRuntimeCallbacks {
            on_connection_progress: Some(Arc::new(move |_sid, ev| {
                seen_progress_cb.lock().push(ev);
            })),
            on_distro_detected: Some(Arc::new(move |_sid, epoch, d| {
                assert_eq!(epoch, 0);
                seen_distro_cb.lock().push(d);
            })),
            ..TerminalRuntimeCallbacks::default()
        };
        let script_output = Arc::new(ScriptOutputBuffer::default());

        let recording = AttemptSessionLog::new(rt.handle().clone(), 0);
        let progress_ev = build_direct_progress_event(
            "Target Host",
            "10.0.0.5:22",
            ConnectionStage::Authenticating,
            Some("publickey".into()),
        );
        rt.block_on(async {
            forward_transport_event(
                TransportEvent::ConnectionProgress(progress_ev.clone()),
                "sess-1",
                &ui_tx,
                &callbacks,
                &script_output,
                &recording,
                rt.handle(),
            )
            .await;
            forward_transport_event(
                TransportEvent::DistroDetected("ubuntu".into()),
                "sess-1",
                &ui_tx,
                &callbacks,
                &script_output,
                &recording,
                rt.handle(),
            )
            .await;
        });

        match ui_rx.try_recv().unwrap() {
            TerminalByteEvent::ConnectionProgress(mapped) => {
                assert_eq!(mapped.stage, TerminalConnectionStage::Authenticating);
                assert_eq!(mapped.label, "Target Host");
                assert_eq!(mapped.address, "10.0.0.5:22");
                assert_eq!(mapped.detail.as_deref(), Some("publickey"));
                assert!(mapped.log_line.contains("Target Host"));
            }
            other => panic!("expected ConnectionProgress, got {other:?}"),
        }
        match ui_rx.try_recv().unwrap() {
            TerminalByteEvent::Distro(distro) => {
                assert_eq!(distro.as_deref(), Some("ubuntu"));
            }
            other => panic!("expected Distro, got {other:?}"),
        }
        assert_eq!(seen_progress.lock().len(), 1);
        assert_eq!(seen_distro.lock().as_slice(), &["ubuntu".to_string()]);
    }

    #[test]
    fn runtime_slot_handle_enforces_boot_epoch_and_disposes_displaced_session() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let registry = SessionBootEpochRegistry::<RuntimeSlotHandle>::new();

        let cancel1 = registry.register_pending_boot_abort("sess-dup", Some(1));
        let adapter1 = LiveTerminalAdapter::new(rt.handle().clone());
        let (ui_tx1, _ui_rx1) = async_channel::bounded::<TerminalByteEvent>(8);
        let script1 = Arc::new(ScriptOutputBuffer::default());
        let slot1 = RuntimeSlotHandle::new(1, cancel1.clone(), adapter1, ui_tx1.clone(), script1);

        assert!(matches!(
            registry.claim_session_slot("sess-dup", Arc::clone(&slot1), Some(1)),
            ClaimSlotResult::Claimed { displaced: None }
        ));
        assert!(!cancel1.is_cancelled());
        assert!(!ui_tx1.is_closed());

        // Newer boot epoch cancels old pending boot, claims the slot, and disposes the displaced slot.
        let cancel2 = registry.register_pending_boot_abort("sess-dup", Some(2));
        assert!(cancel1.is_cancelled());
        let adapter2 = LiveTerminalAdapter::new(rt.handle().clone());
        let (ui_tx2, _ui_rx2) = async_channel::bounded::<TerminalByteEvent>(8);
        let script2 = Arc::new(ScriptOutputBuffer::default());
        let slot2 = RuntimeSlotHandle::new(2, cancel2.clone(), adapter2, ui_tx2.clone(), script2);

        assert!(matches!(
            registry.claim_session_slot("sess-dup", Arc::clone(&slot2), Some(2)),
            ClaimSlotResult::Claimed { displaced: Some(_) }
        ));
        assert!(ui_tx1.is_closed());
        assert!(!ui_tx2.is_closed());
        assert!(!cancel2.is_cancelled());

        // Late-arriving epoch 1 is atomically rejected without touching epoch 2.
        assert!(matches!(
            registry.claim_session_slot("sess-dup", slot1, Some(1)),
            ClaimSlotResult::Superseded
        ));
        assert!(registry.has_newer_boot_epoch("sess-dup", 1));
        assert!(!ui_tx2.is_closed());
    }

    #[test]
    fn telnet_echo_mode_updates_adapter_local_echo_and_session_log() {
        struct MockTelnetTransport {
            id: String,
            events_rx: async_channel::Receiver<TransportEvent>,
            writes: Arc<Mutex<Vec<Bytes>>>,
        }

        #[async_trait::async_trait]
        impl TerminalTransport for MockTelnetTransport {
            fn session_id(&self) -> &str {
                &self.id
            }
            fn events(&self) -> async_channel::Receiver<TransportEvent> {
                self.events_rx.clone()
            }
            async fn write(&self, data: Bytes) -> Result<(), TransportError> {
                self.writes.lock().push(data);
                Ok(())
            }
            async fn resize(&self, _cols: u16, _rows: u16) -> Result<(), TransportError> {
                Ok(())
            }
            async fn interrupt(&self) -> Result<(), TransportError> {
                Ok(())
            }
            async fn exec_one_shot(&self, _command: &str) -> Result<netcatty_transport::ExecOutput, TransportError> {
                Err(TransportError::Unsupported("mock".into()))
            }
            async fn close(&self) -> Result<(), TransportError> {
                Ok(())
            }
        }

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("telnet.log");
        let recording = AttemptSessionLog::new(rt.handle().clone(), 1);
        rt.block_on(async {
            recording
                .start(
                    netcatty_domain::session_log::live::LogTarget::Selected {
                        path: log_path.clone(),
                        overwrite_confirmed: false,
                    },
                    netcatty_domain::session_log::live::LogOptions {
                        host_label: "telnet-host".into(),
                        format: netcatty_domain::session_log::live::LogFormat::Raw,
                        start_ms: 0,
                        timestamps: false,
                        initial_line: String::new(),
                        alternate_screen: false,
                    },
                )
                .await
                .unwrap();
        });

        let (ui_tx, ui_rx) = async_channel::bounded::<TerminalByteEvent>(32);
        let telnet_flag = Arc::new(AtomicBool::new(false));
        let adapter = LiveTerminalAdapter::with_recording(
            rt.handle().clone(),
            "telnet-sess".into(),
            None,
            recording.clone(),
            None,
            Some(Arc::clone(&telnet_flag)),
            Some(ui_tx.clone()),
            InputWritePolicy::Legacy,
        );
        let (_ev_tx, ev_rx) = async_channel::bounded::<TransportEvent>(8);
        let writes = Arc::new(Mutex::new(Vec::new()));
        let transport = Arc::new(MockTelnetTransport {
            id: "telnet-sess".into(),
            events_rx: ev_rx,
            writes: Arc::clone(&writes),
        });
        adapter.attach_transport(transport);

        let script_output = Arc::new(ScriptOutputBuffer::default());
        let callbacks = TerminalRuntimeCallbacks::default();

        // While local_echo is false, typing produces no LocalEcho events.
        adapter.send_user_input(Bytes::from_static(b"hi\r"), false);
        rt.block_on(async {
            tokio::time::sleep(Duration::from_millis(40)).await;
        });
        assert!(ui_rx.try_recv().is_err());

        recording.start_history();
        rt.block_on(async {
            assert!(adapter.write_editable_command(Bytes::from_static(b"private-draft"), true).recv().await.unwrap());
            recording.decode(Some(b"private-"), 10).await;
            recording.decode(Some(b"draft\r\n"), 11).await;
            assert!(adapter.write_compose(Bytes::from_static(b"private-run\r"), true).recv().await.unwrap());
            recording.decode(Some(b"private-run\r\n"), 12).await;
            let block = Bytes::from_static(b"\x1b[200~private-first\nprivate-second\x1b[201~\r");
            assert!(adapter.write_compose(block, true).recv().await.unwrap());
            recording.decode(Some(b"private-first\r\nprivate-se"), 13).await;
            recording.decode(Some(b"cond\r\n"), 14).await;
            let overlap = Bytes::from_static(b"private-long\nprivate\r");
            assert!(adapter.write_compose(overlap, true).recv().await.unwrap());
            recording.decode(Some(b"private"), 15).await;
            recording.decode(Some(b"-long\r\nprivate\r\n"), 16).await;
        });
        let history = recording.finish_history();
        assert!(!history.contains("private") && !history.contains("-long"));
        assert_eq!(history.matches("[sensitive]").count(), 6);

        // Enabling local_echo via TransportEvent::TelnetEchoMode updates the flag and emits to UI.
        rt.block_on(async {
            forward_transport_event_with_echo(
                TransportEvent::TelnetEchoMode {
                    remote_echo: false,
                    local_echo: true,
                },
                "telnet-sess",
                &ui_tx,
                &callbacks,
                &script_output,
                &recording,
                rt.handle(),
                adapter.telnet_local_echo.as_deref(),
            )
            .await;
        });
        assert!(telnet_flag.load(Ordering::Acquire));
        match ui_rx.try_recv().unwrap() {
            TerminalByteEvent::TelnetEchoMode {
                remote_echo,
                local_echo,
            } => {
                assert!(!remote_echo);
                assert!(local_echo);
            }
            other => panic!("expected TelnetEchoMode, got {other:?}"),
        }

        // Non-sensitive input echoes locally AND enters the session log; sensitive skips the log.
        adapter.send_user_input(Bytes::from_static(b"ls\x7f\x1b[A\r"), false);
        adapter.send_user_input(Bytes::from_static(b"secret\r"), true);
        let mut echoed = Vec::new();
        rt.block_on(async {
            for _ in 0..2 {
                if let Ok(TerminalByteEvent::LocalEcho(bytes)) =
                    tokio::time::timeout(Duration::from_secs(2), ui_rx.recv())
                        .await
                        .unwrap()
                {
                    echoed.push(String::from_utf8_lossy(&bytes).into_owned());
                }
            }
            recording.stop().await.unwrap();
        });
        assert_eq!(echoed, vec!["ls\x08 \x08\r\n".to_string(), "secret\r\n".to_string()]);
        let logged = std::fs::read_to_string(&log_path).unwrap();
        assert!(logged.contains("ls\x08 \x08\r\n"));
        assert!(!logged.contains("secret"));
        assert!(!logged.contains("private") && !logged.contains("-long"));
        assert_eq!(logged.matches("[sensitive]").count(), 6);

        // Turning local_echo off suppresses subsequent LocalEcho events.
        rt.block_on(async {
            forward_transport_event_with_echo(
                TransportEvent::TelnetEchoMode {
                    remote_echo: true,
                    local_echo: false,
                },
                "telnet-sess",
                &ui_tx,
                &callbacks,
                &script_output,
                &recording,
                rt.handle(),
                adapter.telnet_local_echo.as_deref(),
            )
            .await;
        });
        let _ = ui_rx.try_recv().unwrap();
        adapter.send_user_input(Bytes::from_static(b"after\r"), false);
        rt.block_on(async {
            tokio::time::sleep(Duration::from_millis(40)).await;
        });
        assert!(ui_rx.try_recv().is_err());
    }

    #[test]
    fn only_own_typed_input_is_marked_recordable() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let seen = Arc::new(Mutex::new(Vec::<(String, Vec<u8>, bool, bool)>::new()));
        let observer: TerminalInputObserver = {
            let seen = Arc::clone(&seen);
            Arc::new(move |sid: &str, bytes: &Bytes, sensitive: bool, recorded: bool| {
                seen.lock().push((sid.to_owned(), bytes.to_vec(), sensitive, recorded));
                None
            })
        };
        let adapter = LiveTerminalAdapter::new_with_hooks(
            rt.handle().clone(),
            "sess-a".into(),
            Some(observer),
        );
        adapter.send_user_input(Bytes::from_static(b"ls\r"), false);
        adapter.send_user_text(Bytes::from_static(b"secret\r"), true, TextInputKind::Paste);
        adapter.send_broadcast_input(Bytes::from_static(b"peer\r"), false);
        adapter.send_broadcast_input(Bytes::from_static(b"q"), true);
        adapter.send_broadcast_input(Bytes::from_static(b"\r"), true);
        let _ = adapter.write_compose(Bytes::from_static(b"\r"), true);
        adapter.send_key_record(Bytes::from_static(b"\x1b[65;30;97;1;0;1_"), Bytes::from_static(b"a"), false, true);
        adapter.send_key_record(Bytes::from_static(b"\x1b[65;30;97;0;0;1_"), Bytes::new(), false, false);
        adapter.send_key_record(Bytes::from_static(b"\x1b[66;48;98;1;0;1_"), Bytes::from_static(b"b"), true, false);
        let _ = adapter.write_compose(Bytes::from_static(b"snippet\r"), false);
        let _ = adapter.write_paced_line(Bytes::from_static(b"pasted\r"), false);
        let version = adapter.input_version();
        adapter.send_paced_broadcast_line(Bytes::from_static(b"peer1\r"), false);
        adapter.send_paced_broadcast_line(Bytes::from_static(b"peer2\r"), true);
        assert_eq!(adapter.input_version(), version);
        assert_eq!(
            seen.lock().clone(),
            vec![
                ("sess-a".to_owned(), b"ls\r".to_vec(), false, true),
                ("sess-a".to_owned(), b"secret\r".to_vec(), true, true),
                ("sess-a".to_owned(), b"peer\r".to_vec(), false, false),
                ("sess-a".to_owned(), b"q".to_vec(), true, false),
                ("sess-a".to_owned(), b"\r".to_vec(), true, true),
                ("sess-a".to_owned(), b"\r".to_vec(), true, false),
                ("sess-a".to_owned(), b"a".to_vec(), false, true),
                ("sess-a".to_owned(), b"b".to_vec(), true, false),
                ("sess-a".to_owned(), b"snippet\r".to_vec(), false, false),
                ("sess-a".to_owned(), b"pasted\r".to_vec(), false, true),
                ("sess-a".to_owned(), b"peer1\r".to_vec(), false, false),
                ("sess-a".to_owned(), b"peer2\r".to_vec(), true, false),
            ]
        );
    }

    #[cfg(feature = "ui-tests")]
    #[test]
    fn runtime_callbacks_wire_bell_and_osc_notification_to_session() {
        use gpui_kit::TestAppContext;

        let test = TestAppContext::single();
        let bells = Arc::new(Mutex::new(Vec::<String>::new()));
        let bells_cb = Arc::clone(&bells);
        let notes = Arc::new(Mutex::new(Vec::<(String, OscNotification, OscNotificationMode, bool)>::new()));
        let notes_cb = Arc::clone(&notes);

        test.update(|cx| {
            TokioRuntime::init(cx);
            let mut manager = TerminalSessionManager::new(Arc::new(InMemoryHostKeyStore::default()));
            let callbacks = TerminalRuntimeCallbacks {
                on_bell: Some(Arc::new(move |sid| {
                    bells_cb.lock().push(sid.to_owned());
                })),
                on_osc_notification: Some(Arc::new(move |sid, note, mode, focused, _cx| {
                    notes_cb.lock().push((sid.to_owned(), note, mode, focused));
                })),
                ..TerminalRuntimeCallbacks::default()
            };
            let entity = manager.prepare_session(
                "cb-sess",
                "Local",
                "local",
                TerminalLaunchSpec::Local(LocalPtyConfig::default()),
                None,
                TerminalConfig::default(),
                callbacks,
                None,
                false,
                cx,
            );
            entity.update(cx, |s, cx| {
                s.pane_focused_in_active_window = true;
                (s.on_bell.as_ref().unwrap())(&s.session_id);
                (s.on_osc_notification.as_ref().unwrap())(
                    &s.session_id,
                    OscNotification {
                        title: None,
                        body: "done".into(),
                    },
                    OscNotificationMode::Always,
                    s.pane_focused_in_active_window,
                    cx,
                );
            });
        });
        assert_eq!(bells.lock().as_slice(), &["cb-sess".to_string()]);
        assert_eq!(notes.lock().len(), 1);
        assert_eq!(notes.lock()[0].0, "cb-sess");
        assert_eq!(notes.lock()[0].1.body, "done");
        assert!(notes.lock()[0].3);
    }

    #[test]
    fn fido_touch_prompt_bridge_wires_cancel_and_clear_lifecycle() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let handle = rt.handle();

        // 1. AuthPrompt::FidoTouch cancel sender flows straight through to TerminalPrompt::FidoTouch
        let (cancel_tx, cancel_rx) = async_channel::bounded::<()>(1);
        let bridged = bridge_auth_prompt(
            AuthPrompt::FidoTouch {
                request_id: "req-1".into(),
                session_id: "sess-1".into(),
                message: "Touch your YubiKey".into(),
                cancel: cancel_tx,
            },
            handle,
        );
        let mut active = Some(bridged);
        netcatty_terminal::resolve_auth_prompt_dismiss(&mut active);
        assert!(active.is_none());
        assert_eq!(cancel_rx.try_recv().ok(), Some(()));

        // 2. AuthPrompt::FidoPrompt PIN submission flows straight through to transport responder
        let (pin_tx, pin_rx) = async_channel::bounded::<Option<String>>(1);
        let bridged_pin = bridge_auth_prompt(
            AuthPrompt::FidoPrompt {
                request_id: "req-pin".into(),
                session_id: "sess-1".into(),
                kind: netcatty_transport::types::FidoPromptKind::Pin,
                title: Some("Security key PIN".into()),
                message: Some("Enter PIN".into()),
                key_name: Some("yubikey-1".into()),
                notification_only: false,
                reason: netcatty_transport::types::FidoRecoveryReason::Failed,
                allow_password_fallback: false,
                respond: pin_tx,
            },
            handle,
        );
        let mut active_pin = Some(bridged_pin);
        assert!(netcatty_terminal::resolve_auth_prompt_submit(
            &mut active_pin,
            vec!["123456".into()],
            false,
        ));
        assert!(active_pin.is_none());
        assert_eq!(pin_rx.try_recv().ok(), Some(Some("123456".to_string())));

        // 3. TransportEvent::ClearPrompt forwards to TerminalByteEvent::ClearPrompt
        let (ui_tx, ui_rx) = async_channel::bounded(8);
        let recording = AttemptSessionLog::new(handle.clone(), 0);
        let script_output = Arc::new(ScriptOutputBuffer::new(1024));
        let callbacks = TerminalRuntimeCallbacks::default();
        rt.block_on(async {
            forward_transport_event(
                TransportEvent::ClearPrompt {
                    request_id: "req-1".into(),
                },
                "sess-1",
                &ui_tx,
                &callbacks,
                &script_output,
                &recording,
                handle,
            )
            .await;
        });
        match ui_rx.try_recv().unwrap() {
            TerminalByteEvent::ClearPrompt { request_id } => assert_eq!(request_id, "req-1"),
            other => panic!("expected TerminalByteEvent::ClearPrompt, got {other:?}"),
        }
    }
}
