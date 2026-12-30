use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telnet_iac_naws_ttype_and_echo_negotiation() {
        let mut proto = TelnetProtocol::new("xterm-256color".into(), 120, 40);
        let incoming = [
            IAC, DO, OPT_NAWS, IAC, DO, OPT_TTYPE, IAC, WILL, OPT_ECHO, b'h', b'i',
        ];
        let (clean, reply) = proto.process_rx(&incoming);
        assert_eq!(clean, b"hi");
        assert!(proto.naws_enabled);
        assert!(proto.server_echo);
        // Should reply WILL NAWS + NAWS subnegotiation + WILL TTYPE + DO ECHO
        assert!(reply.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        assert!(reply.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]));
        assert!(reply.windows(3).any(|w| w == [IAC, DO, OPT_ECHO]));

        // Server asks for TTYPE SEND
        let ttype_req = [IAC, SB, OPT_TTYPE, TTYPE_SEND, IAC, SE];
        let (clean2, reply2) = proto.process_rx(&ttype_req);
        assert!(clean2.is_empty());
        assert!(reply2.starts_with(&[IAC, SB, OPT_TTYPE, TTYPE_IS]));
        assert!(reply2.ends_with(&[IAC, SE]));
        assert!(reply2.windows(14).any(|w| w == b"xterm-256color"));
    }

    #[test]
    fn telnet_nvt_and_iac_escaping() {
        assert_eq!(normalize_nvt_rx(b"line1\r\0line2\r\n"), b"line1\rline2\r\n");
        assert_eq!(encode_telnet_tx(&[b'a', IAC, b'b']), vec![b'a', IAC, IAC, b'b']);
        // NAWS width 255 must escape 0xFF
        let naws = encode_naws(255, 24);
        assert_eq!(naws, vec![IAC, SB, OPT_NAWS, 0, 255, 255, 0, 24, IAC, SE]);
    }

    #[test]
    fn normalize_nvt_newlines_follows_rfc854() {
        assert_eq!(normalize_nvt_newlines("a\rb"), "a\r\nb");
        assert_eq!(normalize_nvt_newlines("a\nb"), "a\r\nb");
        assert_eq!(normalize_nvt_newlines("a\r\nb"), "a\r\nb");
        assert_eq!(normalize_nvt_newlines("a\r\0b"), "a\r\0b");
        assert_eq!(normalize_nvt_newlines("\r\n\r\0\r\n"), "\r\n\r\0\r\n");
    }

    #[test]
    fn direction_aware_option_negotiation_prevents_reply_loops() {
        let mut proto = TelnetProtocol::new("XTERM-256COLOR".into(), 100, 30);
        let init = proto.start_negotiation();
        assert_eq!(
            init,
            vec![IAC, DO, OPT_SGA, IAC, WILL, OPT_TTYPE, IAC, WILL, OPT_NAWS]
        );
        assert_eq!(proto.pending_do_count(), 1);
        assert_eq!(proto.pending_will_count(), 2);

        // Server acknowledges our DO SGA and WILL TTYPE -> MUST NOT send redundant replies!
        let (_, r1) = proto.process_rx(&[IAC, WILL, OPT_SGA, IAC, DO, OPT_TTYPE]);
        assert!(r1.is_empty(), "acks must not trigger duplicate option replies");
        assert_eq!(proto.pending_do_count(), 0);
        assert_eq!(proto.pending_will_count(), 1);

        // Server acknowledges WILL NAWS -> MUST NOT resend WILL NAWS, MUST send NAWS subneg once!
        let (_, r2) = proto.process_rx(&[IAC, DO, OPT_NAWS]);
        assert!(!r2.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        assert_eq!(r2, encode_naws(100, 30));
        assert_eq!(proto.pending_will_count(), 0);

        // Duplicate DO NAWS must NOT resend WILL NAWS or NAWS subneg.
        let (_, r3) = proto.process_rx(&[IAC, DO, OPT_NAWS]);
        assert!(r3.is_empty());

        // Local echo enabled via DO ECHO, then disabled when server sends WILL ECHO.
        let (_, r_local) = proto.process_rx(&[IAC, DO, OPT_ECHO]);
        assert_eq!(r_local, vec![IAC, WILL, OPT_ECHO]);
        assert!(proto.local_echo);
        let (_, r_remote) = proto.process_rx(&[IAC, WILL, OPT_ECHO]);
        assert!(proto.server_echo);
        assert!(!proto.local_echo);
        assert!(r_remote.windows(3).any(|w| w == [IAC, WONT, OPT_ECHO]));
        assert!(r_remote.windows(3).any(|w| w == [IAC, DO, OPT_ECHO]));
    }

    #[test]
    fn auto_login_startup_uses_only_its_own_attempt() {
        let mut first = TelnetAutoLogin::new(Some("first".into()), None);
        let mut second = TelnetAutoLogin::new(Some("second".into()), None);
        let first_state = first.startup().unwrap();
        let second_state = second.startup().unwrap();
        first.feed(b"login:");
        first.feed(b"\r\nrouter> ");
        assert_eq!(*first_state.borrow(), LoginStartup::Ready);
        assert_eq!(*second_state.borrow(), LoginStartup::Waiting);
        first.handle_user_input("\r");
        assert_eq!(*first_state.borrow(), LoginStartup::Cancelled);
        second.feed(b"login:");
        second.feed(b"\r\nPassword:");
        second.feed(b"\r\nrouter> ");
        assert_eq!(*second_state.borrow(), LoginStartup::Ready);
    }

    #[test]
    fn serial_auto_login_expiry_cancels_unanswered_login_prompts() {
        let mut login = TelnetAutoLogin::new(Some("admin".into()), Some("fixture".into()));
        let state = login.startup().unwrap();
        login.feed_serial(b"login:");
        login.feed_serial(b"\r\nPassword:");
        login.feed_serial(b"\r\nLogin incorrect\r\nlogin:");
        login.started_at -= login.timeout + Duration::from_secs(1);
        login.serial_tick();
        assert_eq!(*state.borrow(), LoginStartup::Cancelled);

        let mut quiet = TelnetAutoLogin::new(Some("admin".into()), None);
        let state = quiet.startup().unwrap();
        quiet.started_at -= quiet.timeout + Duration::from_secs(1);
        quiet.serial_tick();
        assert_eq!(*state.borrow(), LoginStartup::Waiting);
        quiet.feed_serial(b"\r\nPassword:");
        assert_eq!(*state.borrow(), LoginStartup::Cancelled);
    }

    #[test]
    fn auto_login_wake_input_and_safe_unicode_tail_truncation() {
        assert!(is_auto_login_wake_input("\r"));
        assert!(is_auto_login_wake_input("\r\n"));
        assert!(!is_auto_login_wake_input("a"));
        assert!(!is_auto_login_wake_input(""));

        let mut login = TelnetAutoLogin::new(Some("alice".into()), Some("secret".into()));
        // Bare CR before login prompt wakes console without cancelling auto-login!
        assert!(!login.handle_user_input("\r"));
        assert!(!login.is_disabled());

        // Multi-byte UTF-8 flood > 2048 chars must NEVER panic on tail truncation.
        let mut flood = "\u{4e2d}\u{6587}\u{1f600}".repeat(900);
        flood.push_str("\n\u{7528}\u{6237}\u{540d}: ");
        let u_reply = login.feed(flood.as_bytes()).expect("must send username");
        assert_eq!(u_reply, b"alice\r\n");

        // Now user types during password prompt -> cancels auto-login and notifies once.
        let _ = login.feed(b"\nPassword: ");
        // Password already sent when prompt appeared:
        assert!(!login.is_disabled());
        assert!(login.handle_user_input("x"));
        assert!(login.is_disabled());
        // Second call returns false (notified only once).
        assert!(!login.handle_user_input("y"));
    }

    #[test]
    fn naws_zero_fallback_and_telnet_config_defaults_match_electron() {
        assert_eq!(encode_naws(0, 0), encode_naws(80, 24));
        assert_eq!(encode_naws(0, 40), encode_naws(80, 40));
        assert_eq!(encode_naws(120, 0), encode_naws(120, 24));

        let defaults = TelnetConfig::default();
        assert_eq!(defaults.term, "XTERM-256COLOR");
        assert_eq!(defaults.connect_timeout_secs, 10);
    }

    #[test]
    fn protocol_emits_bidirectional_echo_events_matching_electron() {
        let mut proto = TelnetProtocol::new("XTERM-256COLOR".into(), 80, 24);
        assert!(proto.server_echo);
        assert!(!proto.local_echo);

        let _ = proto.process_rx(&[IAC, WONT, OPT_ECHO]);
        assert_eq!(proto.take_echo_events(), vec![(false, false)]);

        let _ = proto.process_rx(&[IAC, DO, OPT_ECHO]);
        assert_eq!(proto.take_echo_events(), vec![(false, true)]);

        // WILL ECHO enables remote echo AND revokes local echo with WONT ECHO.
        let (_, reply) = proto.process_rx(&[IAC, WILL, OPT_ECHO]);
        assert!(reply.windows(3).any(|w| w == [IAC, WONT, OPT_ECHO]));
        assert_eq!(proto.take_echo_events(), vec![(true, false)]);
    }

    #[tokio::test]
    async fn telnet_split_cr_nul_only_normalizes_display_bytes() {
        tokio::time::timeout(Duration::from_secs(3), async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            for raw in [false, true] {
                let config = TelnetConfig {
                    hostname: "127.0.0.1".into(),
                    port: listener.local_addr().unwrap().port(),
                    ..Default::default()
                };
                let transport = if raw {
                    TelnetTransport::connect_with_raw_output(config).await.unwrap()
                } else {
                    TelnetTransport::connect(config).await.unwrap()
                };
                let (mut peer, _) = listener.accept().await.unwrap();
                let events = transport.events();
                // Wait for each prefix before sending the suffix to force separate reads.
                for (wire, data, display) in [
                    (&b"\xff\xfb\x03\0A\r"[..], &b"\0A\r"[..], &b"\0A\r"[..]),
                    (b"\xff\xf1\0\0B\r", b"\0\0B\r", b"\0B\r"),
                    (b"\nC\r\0\0D\r", b"\nC\r\0\0D\r", b"\nC\r\0D\r"),
                    (b"E\r", b"E\r", b"E\r"),
                ] {
                    peer.write_all(wire).await.unwrap();
                    let mut text = Vec::new();
                    let mut binary = Vec::new();
                    while text.len() < display.len() {
                        match events.recv().await.unwrap() {
                            TransportEvent::Output(bytes) if !raw => text.extend_from_slice(&bytes),
                            TransportEvent::FileTransferOutput(bytes) if raw => {
                                binary.extend_from_slice(&bytes);
                                text.extend_from_slice(&transport.file_transfer_display_output(bytes));
                            }
                            TransportEvent::Status(SessionStatus::Connected) => {}
                            other => panic!("unexpected event: {other:?}"),
                        }
                    }
                    assert_eq!(text, display);
                    if raw { assert_eq!(binary, data); }
                }
                // A padding-only read must not publish an empty display event.
                peer.write_all(b"\0").await.unwrap();
                peer.shutdown().await.unwrap();
                if raw {
                    let TransportEvent::FileTransferOutput(bytes) = events.recv().await.unwrap() else {
                        panic!("missing raw padding byte");
                    };
                    assert_eq!(bytes.as_ref(), b"\0");
                    assert!(transport.file_transfer_display_output(bytes).is_empty());
                }
                assert!(matches!(events.recv().await.unwrap(), TransportEvent::Exited(_)));
                transport.close().await.unwrap();
            }
        }).await.unwrap();
    }

    #[tokio::test]
    async fn lazy_iac_passthrough_on_raw_tcp_activates_only_on_iac() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let transport = TelnetTransport::connect(TelnetConfig {
            hostname: "127.0.0.1".into(),
            port,
            naws_debounce_ms: 0,
            ..TelnetConfig::default()
        })
        .await
        .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        let events = transport.events();

        // 1. No unsolicited IAC bytes on connect while raw-TCP peer has not sent 0xFF.
        assert!(!transport.is_protocol_active());
        assert!(
            tokio::time::timeout(Duration::from_millis(60), peer.read_u8())
                .await
                .is_err(),
            "lazy IAC must not emit negotiation before peer sends 0xFF"
        );

        // 2. Resize & raw 0xFF write & Ctrl+C stay un-escaped raw TCP while inactive.
        transport.resize(132, 43).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(40), peer.read_u8())
                .await
                .is_err(),
            "resize must not emit NAWS before IAC activation"
        );

        peer.write_all(b"RAW BANNER\r\n").await.unwrap();
        let out = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let TransportEvent::Output(bytes) = events.recv().await.unwrap() {
                    return bytes;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(out.as_ref(), b"RAW BANNER\r\n");

        transport.write(Bytes::from_static(&[b'a', 0xff, b'b'])).await.unwrap();
        let mut raw_tx = [0u8; 3];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut raw_tx))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw_tx, [b'a', 0xff, b'b']);

        transport.interrupt().await.unwrap();
        let mut raw_intr = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut raw_intr))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(raw_intr, [0x03]);
        assert!(!transport.is_protocol_active());

        // 3. Peer sends an IAC byte -> activates Telnet protocol, emits DO SGA / WILL TTYPE / WILL NAWS,
        //    and escapes subsequent 0xFF TX + resize NAWS + IAC IP interrupt.
        peer.write_all(&[IAC, DO, OPT_NAWS]).await.unwrap();
        let mut activated_wire = Vec::new();
        let expected_naws = encode_naws(132, 43);
        tokio::time::timeout(Duration::from_secs(2), async {
            let mut buf = [0u8; 64];
            while !activated_wire.windows(expected_naws.len()).any(|w| w == expected_naws.as_slice()) {
                let n = peer.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                activated_wire.extend_from_slice(&buf[..n]);
            }
        })
        .await
        .unwrap();
        assert!(activated_wire.starts_with(&[IAC, DO, OPT_SGA, IAC, WILL, OPT_TTYPE, IAC, WILL, OPT_NAWS]));
        assert!(transport.is_protocol_active());

        transport.write(Bytes::from_static(&[b'x', 0xff])).await.unwrap();
        let mut escaped_tx = [0u8; 3];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut escaped_tx))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(escaped_tx, [b'x', IAC, IAC]);

        transport.interrupt().await.unwrap();
        let mut telnet_intr = [0u8; 3];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut telnet_intr))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(telnet_intr, [IAC, IP, 0x03]);

        transport.close().await.unwrap();
    }

    #[tokio::test]
    async fn telnet_bidirectional_echo_mode_events_over_real_tcp() {
        for raw_mode in [false, true] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let transport = if raw_mode {
                TelnetTransport::connect_with_raw_output(TelnetConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    ..TelnetConfig::default()
                })
                .await
                .unwrap()
            } else {
                TelnetTransport::connect(TelnetConfig {
                    hostname: "127.0.0.1".into(),
                    port,
                    ..TelnetConfig::default()
                })
                .await
                .unwrap()
            };
            let (mut peer, _) = listener.accept().await.unwrap();
            let events = transport.events();
            assert_eq!(transport.echo_mode(), (true, false));

            peer.write_all(&[IAC, WONT, OPT_ECHO]).await.unwrap();
            let ev1 = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let TransportEvent::TelnetEchoMode { remote_echo, local_echo } =
                        events.recv().await.unwrap()
                    {
                        return (remote_echo, local_echo);
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(ev1, (false, false));

            peer.write_all(&[IAC, DO, OPT_ECHO]).await.unwrap();
            let ev2 = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let TransportEvent::TelnetEchoMode { remote_echo, local_echo } =
                        events.recv().await.unwrap()
                    {
                        return (remote_echo, local_echo);
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(ev2, (false, true));

            peer.write_all(&[IAC, WILL, OPT_ECHO]).await.unwrap();
            let ev3 = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    if let TransportEvent::TelnetEchoMode { remote_echo, local_echo } =
                        events.recv().await.unwrap()
                    {
                        return (remote_echo, local_echo);
                    }
                }
            })
            .await
            .unwrap();
            assert_eq!(ev3, (true, false));
            transport.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn telnet_silent_auto_login_expiry_cancels_startup_without_tcp_traffic() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let transport = TelnetTransport::connect_with_auto_login_timeout(
            TelnetConfig {
                hostname: "127.0.0.1".into(),
                port,
                username: Some("admin".into()),
                password: Some("badpass".into()),
                ..TelnetConfig::default()
            },
            false,
            Duration::from_millis(80),
        )
        .await
        .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut startup = transport.login_startup().unwrap();
        assert_eq!(*startup.borrow(), LoginStartup::Waiting);

        // Device accepts username+password, rejects login, prints login: again, then goes silent.
        peer.write_all(b"login: ").await.unwrap();
        let mut got = vec![0u8; b"admin\r\n".len()];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut got))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&got, b"admin\r\n");

        peer.write_all(b"Password: ").await.unwrap();
        let mut pw_got = vec![0u8; b"badpass\r\n".len()];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut pw_got))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&pw_got, b"badpass\r\n");

        peer.write_all(b"\r\nLogin incorrect\r\nlogin: ").await.unwrap();

        // With zero further TCP bytes, the expiry timer in the reader loop cancels startup!
        tokio::time::timeout(Duration::from_secs(2), async {
            while *startup.borrow() != LoginStartup::Cancelled {
                startup.changed().await.unwrap();
            }
        })
        .await
        .expect("silent TCP expiry must cancel LoginStartup without more bytes");

        transport.close().await.unwrap();
    }

    #[test]
    fn normalize_nvt_newlines_bytes_handles_non_utf8_charsets_and_controls() {
        let mut sjis = encode_terminal_input("東京", "Shift_JIS");
        sjis.push(b'\r');
        let normalized = normalize_nvt_newlines_bytes(&sjis);
        assert!(normalized.ends_with(b"\r\n"));
        assert_eq!(&normalized[..normalized.len() - 2], encode_terminal_input("東京", "Shift_JIS").as_slice());

        assert_eq!(normalize_nvt_newlines_bytes(b"a\rb\nc\r\nd\r\0e"), b"a\r\nb\r\nc\r\nd\r\0e");
        assert_eq!(normalize_nvt_newlines_bytes(&[0x01, 0xff, 0x02]), vec![0x01, 0xff, 0x02]);
    }

    #[test]
    fn auto_login_expiry_quiet_device_vs_late_prompt_matches_electron() {
        let mut quiet = TelnetAutoLogin::with_timeout(
            Some("admin".into()),
            Some("secret".into()),
            Duration::from_millis(20),
        );
        let state = quiet.startup().unwrap();
        // Timer expires on a quiet device: stays Waiting until wake Enter or late prompt arrives.
        quiet.expire_on_timer();
        assert!(quiet.is_disabled());
        assert!(!quiet.is_incomplete());
        assert_eq!(*state.borrow(), LoginStartup::Waiting);

        // Late prompt after expiry never sends credentials, and cancels startup.
        assert!(quiet.feed(b"\r\nUsername: ").is_none());
        assert!(quiet.is_incomplete());
        assert_eq!(*state.borrow(), LoginStartup::Cancelled);

        // Wake Enter after quiet expiry also cancels startup.
        let mut quiet_wake = TelnetAutoLogin::with_timeout(
            Some("admin".into()),
            None,
            Duration::from_millis(20),
        );
        let wake_state = quiet_wake.startup().unwrap();
        quiet_wake.expire_on_timer();
        assert_eq!(*wake_state.borrow(), LoginStartup::Waiting);
        assert!(quiet_wake.handle_user_input("\r"));
        assert_eq!(*wake_state.borrow(), LoginStartup::Cancelled);
    }

    #[tokio::test]
    async fn telnet_quiet_device_expiry_does_not_spin_and_cancels_on_late_prompt() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let transport = TelnetTransport::connect_with_auto_login_timeout(
            TelnetConfig {
                hostname: "127.0.0.1".into(),
                port,
                username: Some("admin".into()),
                password: Some("secret".into()),
                ..TelnetConfig::default()
            },
            false,
            Duration::from_millis(40),
        )
        .await
        .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();
        let mut startup = transport.login_startup().unwrap();

        // Let the 40ms expiry timer fire with zero TCP bytes.
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(*startup.borrow(), LoginStartup::Waiting);

        // Slow-booting device finally sends login: after expiry -> must NOT send credentials, must cancel startup.
        peer.write_all(b"login: ").await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while *startup.borrow() != LoginStartup::Cancelled {
                startup.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), peer.read_u8())
                .await
                .is_err(),
            "must not send credentials after auto-login expiry"
        );

        transport.close().await.unwrap();
    }

    #[tokio::test]
    async fn telnet_default_ttype_and_zero_dimension_naws_over_real_tcp() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let transport = TelnetTransport::connect(TelnetConfig {
            hostname: "127.0.0.1".into(),
            port,
            cols: 0,
            rows: 0,
            naws_debounce_ms: 0,
            ..TelnetConfig::default()
        })
        .await
        .unwrap();
        let (mut peer, _) = listener.accept().await.unwrap();

        peer.write_all(&[
            IAC, DO, OPT_TTYPE,
            IAC, DO, OPT_NAWS,
            IAC, SB, OPT_TTYPE, TTYPE_SEND, IAC, SE,
        ])
        .await
        .unwrap();

        let expected_ttype = [
            IAC, SB, OPT_TTYPE, TTYPE_IS,
            b'X', b'T', b'E', b'R', b'M', b'-', b'2', b'5', b'6', b'C', b'O', b'L', b'O', b'R',
            IAC, SE,
        ];
        let expected_naws = encode_naws(80, 24);
        let mut wire = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), async {
            let mut buf = [0u8; 64];
            while !wire.windows(expected_ttype.len()).any(|w| w == expected_ttype.as_slice())
                || !wire.windows(expected_naws.len()).any(|w| w == expected_naws.as_slice())
            {
                let n = peer.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                wire.extend_from_slice(&buf[..n]);
            }
        })
        .await
        .unwrap();
        assert!(wire.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]));
        assert!(wire.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        transport.close().await.unwrap();
    }

    #[tokio::test]
    async fn interrupt_aborts_paced_line_delay_write_immediately() {
        use tokio::io::AsyncReadExt;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let accept = tokio::spawn(async move { listener.accept().await.unwrap().0 });

        let cfg = TelnetConfig {
            hostname: "127.0.0.1".into(),
            port,
            line_delay_ms: 5_000,
            ..Default::default()
        };
        let transport = Arc::new(TelnetTransport::connect(cfg).await.unwrap());
        let mut peer = accept.await.unwrap();

        let writer = Arc::clone(&transport);
        let paste = tokio::spawn(async move {
            writer
                .write(Bytes::from_static(b"line1\nline2\nline3\n"))
                .await
        });

        let mut first = [0u8; 7];
        tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut first))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&first, b"line1\r\n");

        let started = std::time::Instant::now();
        transport.interrupt().await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), paste)
            .await
            .expect("paced telnet paste aborted promptly")
            .unwrap()
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(1));

        let mut ctrl_c = [0u8; 1];
        tokio::time::timeout(Duration::from_secs(1), peer.read_exact(&mut ctrl_c))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ctrl_c, [0x03]);
        transport.close().await.unwrap();
    }
}

