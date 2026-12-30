use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_rdp_connection_can_run_outside_a_tokio_runtime() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || drop(listener.accept().unwrap()));
        let result = futures::executor::block_on(RdpSession::connect(RdpConfig {
            hostname: "127.0.0.1".into(),
            port,
            connect_timeout_secs: 2,
            ..Default::default()
        }));
        peer.join().unwrap();
        assert!(matches!(result, Err(error) if !matches!(error, TransportError::Cancelled)));
    }

    #[test]
    fn vnc_des_challenge_is_deterministic_and_non_trivial() {
        let challenge = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let r1 = vnc_des_encrypt_challenge(b"secret", &challenge);
        let r2 = vnc_des_encrypt_challenge(b"secret", &challenge);
        let r3 = vnc_des_encrypt_challenge(b"other", &challenge);
        assert_eq!(r1, r2);
        assert_ne!(r1, challenge);
        assert_ne!(r1, r3);
    }

    #[test]
    fn rdp_security_fallback_and_x224_pdu_roundtrip() {
        assert_eq!(
            rdp_security_fallback_order(RdpSecurityMode::Auto),
            vec![
                RDP_PROTO_HYBRID_NLA | RDP_PROTO_TLS,
                RDP_PROTO_TLS,
                RDP_PROTO_STANDARD,
            ]
        );
        assert_eq!(rdp_security_fallback_order(RdpSecurityMode::Nla), vec![RDP_PROTO_HYBRID_NLA]);
        assert_eq!(rdp_security_fallback_order(RdpSecurityMode::StandardRdp), vec![RDP_PROTO_STANDARD]);
        let cr = build_x224_connection_request(RDP_PROTO_TLS, "admin");
        assert_eq!(cr[0], 0x03);
        assert_eq!(cr[5], 0xE0);

        let cc_tls: [u8; 19] = [
            0x03, 0x00, 0x00, 0x13, 0x0E, 0xD0, 0x00, 0x00, 0x12, 0x34, 0x00, 0x02, 0x00, 0x08,
            0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        assert_eq!(
            parse_x224_connection_confirm(&cc_tls).unwrap(),
            X224NegotiationOutcome::SelectedProtocol(RDP_PROTO_TLS)
        );
    }

    #[test]
    fn rdp_late_font_map_and_cliprdr_error_recovery() {
        let mut act = RdpActivationState {
            activated: true,
            font_map_received: false,
        };
        act.on_pdu_type2(0x28).unwrap();
        assert!(act.font_map_received);

        let mut clip = CliprdrStateMachine::default();
        clip.offer_local_files(1, vec!["/tmp/a.txt".into()]);
        clip.begin_file_contents_transfer();
        assert_eq!(clip.staged_files.len(), 1);
        clip.on_transfer_error();
        assert!(!clip.transfer_in_flight);
        // Subsequent offer still works cleanly
        clip.offer_local_files(2, vec!["/tmp/b.txt".into()]);
        assert_eq!(clip.active_offer_id, Some(2));
        clip.on_remote_clipboard_owner(Some("remote text".into()));
        assert!(clip.staged_files.is_empty());
        assert_eq!(clip.last_text.as_deref(), Some("remote text"));
    }

    #[test]
    fn vnc_set_encodings_advertises_rfc6143_tight_plus_7_and_presets() {
        let default_encs = build_vnc_set_encodings(None, None);
        assert!([-239, -240, 0x574d5664].iter().all(|id| default_encs.contains(id)));
        assert!(default_encs.contains(&7), "must advertise RFC 6143 Tight (+7)");
        assert!(!default_encs.contains(&-7), "must never advertise invalid -7");
        assert!(default_encs.contains(&-26), "default quality 6 -> -32 + 6 = -26");
        assert!(default_encs.contains(&-254), "default compression 2 -> -256 + 2 = -254");
        assert!(default_encs.contains(&-224), "must advertise LastRect (-224)");

        let high = build_vnc_set_encodings(Some(9), Some(2));
        assert!(high.contains(&-23), "quality 9 -> -23");
        assert!(high.contains(&-254), "compression 2 -> -254");

        let pkt = build_vnc_set_encodings_packet(Some(3), Some(7));
        assert_eq!(pkt[0], 2);
        let count = u16::from_be_bytes([pkt[2], pkt[3]]) as usize;
        assert_eq!(pkt.len(), 4 + count * 4);
        let parsed: Vec<i32> = pkt[4..]
            .chunks_exact(4)
            .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
            .collect();
        assert!(parsed.contains(&7));
        assert!(!parsed.contains(&-7));
        assert!(parsed.contains(&-29)); // -32 + 3
        assert!(parsed.contains(&-249)); // -256 + 7
    }

    #[tokio::test]
    async fn vnc_close_releases_writer_while_server_stops_reading() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(4096).unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener = socket.listen(1).unwrap();
        let config = VncConfig {
            hostname: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            view_only: false,
            ..Default::default()
        };
        let server = async {
            let (mut peer, _) = listener.accept().await.unwrap();
            peer.write_all(b"RFB 003.008\n\x01\x01\0\0\0\0").await.unwrap();
            peer.read_exact(&mut [0; 14]).await.unwrap(); // version, security, shared
            let mut init = [0; 24];
            init[..8].copy_from_slice(&[0, 4, 0, 4, 32, 24, 0, 1]);
            peer.write_all(&init).await.unwrap();
            peer.read_exact(&mut [0; 22]).await.unwrap(); // pixel format + encoding header
            let count = peer.read_u16().await.unwrap();
            peer.read_exact(&mut vec![0; 4 * usize::from(count) + 10]).await.unwrap();
            peer
        };
        let (mut peer, session) = tokio::join!(server, VncSession::connect(config));
        let session = session.unwrap();
        // Windows may buffer even a very large single write. Fill the socket
        // with separate packets until the writer stops draining its input.
        let payload = "x".repeat(32 * 1024);
        session.send_clipboard(payload.clone()).await.unwrap();
        assert_eq!(peer.read_u8().await.unwrap(), 6);
        for _ in 0..512 {
            if tokio::time::timeout(Duration::from_millis(250), session.send_clipboard(payload.clone()))
                .await.is_err() { break; }
        }
        assert_eq!(session.cmd_tx.capacity(), 0, "peer did not stall the writer");
        session.close().await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), session.cmd_tx.closed())
            .await.expect("VNC writer retained the connection after close");
    }

    #[tokio::test]
    async fn vnc_loopback_handshake_sends_tight_plus_7_and_decodes_tight_fill_frame() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            // 1. Server RFB version
            sock.write_all(b"RFB 003.008\n").await.unwrap();
            let mut client_ver = [0u8; 12];
            sock.read_exact(&mut client_ver).await.unwrap();
            // 2. Security types: 1 = None
            sock.write_all(&[1, 1]).await.unwrap();
            let mut chosen_sec = [0u8; 1];
            sock.read_exact(&mut chosen_sec).await.unwrap();
            sock.write_all(&0u32.to_be_bytes()).await.unwrap();
            // 3. ClientInit + ServerInit (4x4 framebuffer)
            let mut shared = [0u8; 1];
            sock.read_exact(&mut shared).await.unwrap();
            let mut server_init = vec![0u8; 24];
            server_init[0..2].copy_from_slice(&4u16.to_be_bytes());
            server_init[2..4].copy_from_slice(&4u16.to_be_bytes());
            server_init[4] = 32;
            server_init[5] = 24;
            server_init[7] = 1;
            sock.write_all(&server_init).await.unwrap();
            // 4. Read SetPixelFormat (20 bytes)
            let mut spf = [0u8; 20];
            sock.read_exact(&mut spf).await.unwrap();
            assert_eq!(spf[0], 0);
            // 5. Read SetEncodings
            let mut enc_hdr = [0u8; 4];
            sock.read_exact(&mut enc_hdr).await.unwrap();
            assert_eq!(enc_hdr[0], 2);
            let n_enc = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
            let mut enc_bytes = vec![0u8; n_enc * 4];
            sock.read_exact(&mut enc_bytes).await.unwrap();
            let encs: Vec<i32> = enc_bytes
                .chunks_exact(4)
                .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
                .collect();
            assert!(encs.contains(&7), "server must receive RFC 6143 Tight (+7)");
            assert!(!encs.contains(&-7), "server must NOT receive -7");
            // 6. Read initial FramebufferUpdateRequest (10 bytes)
            let mut fbur = [0u8; 10];
            sock.read_exact(&mut fbur).await.unwrap();
            // While locked neither the clipboard nor a key reaches the server.
            // A drag started after unlocking must end before relocking.
            let mut pointer=[0u8;12];
            tokio::time::timeout(Duration::from_secs(2),sock.read_exact(&mut pointer)).await.unwrap().unwrap();
            assert_eq!(pointer,[5,1,0,2,0,3,5,0,0,2,0,3]);
            // Compare the actual key frames with Electron's textToVncKeysymSequence.
            for sym in [65u32, 0xff0d, 0xff09, 0x01004e2d, 0xff0d, 233, 0x0101f642] {
                for pressed in [1, 0] {
                    let mut key = [0u8; 8];
                    tokio::time::timeout(Duration::from_secs(2), sock.read_exact(&mut key))
                        .await.unwrap().unwrap();
                    assert_eq!(key[..4], [4, pressed, 0, 0]);
                    assert_eq!(key[4..], sym.to_be_bytes());
                }
            }
            // 7. Send FramebufferUpdate with 1 Tight (+7) solid-fill rect (0x80 = FillCompression, RGB = 0x11, 0x22, 0x33)
            let mut fbu = vec![0u8, 0, 0, 1]; // msg=0, pad=0, rects=1
            fbu.extend_from_slice(&0u16.to_be_bytes()); // x
            fbu.extend_from_slice(&0u16.to_be_bytes()); // y
            fbu.extend_from_slice(&4u16.to_be_bytes()); // w
            fbu.extend_from_slice(&4u16.to_be_bytes()); // h
            fbu.extend_from_slice(&7i32.to_be_bytes()); // Tight (+7)
            fbu.push(0x80); // Tight FillCompression
            fbu.extend_from_slice(&[0x11, 0x22, 0x33]); // RGB
            sock.write_all(&fbu).await.unwrap();
            // LastRect ends an update with an unknown rectangle count. Follow
            // it with a truncated update, which must never signal FrameEnd.
            let mut more = vec![0, 0, 255, 255];
            more.extend_from_slice(&fbu[4..]);
            more.extend_from_slice(&[0; 8]);
            more.extend_from_slice(&(-224i32).to_be_bytes());
            more.extend_from_slice(&[0, 0, 0, 2]);
            more.extend_from_slice(&fbu[4..]);
            sock.write_all(&more).await.unwrap();
            sock.flush().await.unwrap();
            sock.shutdown().await.unwrap();
            let mut requests = [0; 20];
            sock.read_exact(&mut requests).await.ok();
        });

        let cfg = VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            view_only: true,
            quality_level: Some(6),
            compression_level: Some(5),
            ..Default::default()
        };
        let session = VncSession::connect(cfg).await.expect("VNC loopback connect");
        session.send_clipboard("blocked".to_owned()).await.unwrap();
        session.send_key(66,true,None).await.unwrap();
        session.set_vnc_read_only(false).await.unwrap();
        session.send_pointer(2,3,1,0).await.unwrap();
        session.set_vnc_read_only(true).await.unwrap();
        session.send_pointer(0,0,1,0).await.unwrap();
        session.set_vnc_read_only(false).await.unwrap();
        session.send_text("A\r\n\t中\r\u{1b}\u{0080}é🙂", &|| Ok(())).await.unwrap();
        let rx = session.events();
        let mut got_frame = None;
        let mut order = String::new();
        for _ in 0..12 {
            match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await {
                Ok(Ok(RemoteDesktopEvent::Frame(frame))) => {
                    got_frame = Some(frame);
                    order.push('R');
                }
                Ok(Ok(RemoteDesktopEvent::FrameBegin)) => order.push('['),
                Ok(Ok(RemoteDesktopEvent::FrameEnd)) => order.push(']'),
                Ok(Ok(RemoteDesktopEvent::Status(SessionStatus::Disconnected))) => break,
                Ok(Ok(_)) => continue,
                other => panic!("unexpected event before Tight frame: {other:?}"),
            }
        }
        assert_eq!(order, "[R][R][R");
        let frame = got_frame.expect("must decode Tight (+7) frame");
        assert_eq!(frame.width, 4);
        assert_eq!(frame.height, 4);
        assert_eq!(&frame.pixels[..4], &[0x11, 0x22, 0x33, 0xFF]);
        session.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn vnc_continuous_updates_activates_on_server_announcement() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            sock.write_all(b"RFB 003.008\n").await.unwrap();
            let mut client_ver = [0u8; 12];
            sock.read_exact(&mut client_ver).await.unwrap();
            sock.write_all(&[1, 1]).await.unwrap();
            let mut chosen_sec = [0u8; 1];
            sock.read_exact(&mut chosen_sec).await.unwrap();
            sock.write_all(&0u32.to_be_bytes()).await.unwrap();
            let mut shared = [0u8; 1];
            sock.read_exact(&mut shared).await.unwrap();
            let mut server_init = vec![0u8; 24];
            server_init[0..2].copy_from_slice(&4u16.to_be_bytes());
            server_init[2..4].copy_from_slice(&4u16.to_be_bytes());
            server_init[4] = 32;
            server_init[5] = 24;
            server_init[7] = 1;
            sock.write_all(&server_init).await.unwrap();
            let mut spf = [0u8; 20];
            sock.read_exact(&mut spf).await.unwrap();
            let mut enc_hdr = [0u8; 4];
            sock.read_exact(&mut enc_hdr).await.unwrap();
            let n_enc = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
            let mut enc_bytes = vec![0u8; n_enc * 4];
            sock.read_exact(&mut enc_bytes).await.unwrap();
            let encs: Vec<i32> = enc_bytes
                .chunks_exact(4)
                .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
                .collect();
            assert!(encs.contains(&PSEUDO_CONTINUOUS_UPDATES));
            let mut fbur = [0u8; 10];
            sock.read_exact(&mut fbur).await.unwrap();

            // Per RFB ContinuousUpdates (-313) spec, server announces support with EndOfContinuousUpdates (150).
            sock.write_all(&[150]).await.unwrap();
            sock.flush().await.unwrap();

            // Client responds with EnableContinuousUpdates (150, enable=1, 0, 0, 4, 4).
            let mut enable = [0u8; 10];
            tokio::time::timeout(Duration::from_secs(2), sock.read_exact(&mut enable))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(enable, [150, 1, 0, 0, 0, 0, 0, 4, 0, 4]);

            // Stream two updates without expecting incremental FramebufferUpdateRequests.
            let mut fbu = vec![0u8, 0, 0, 1];
            fbu.extend_from_slice(&0u16.to_be_bytes());
            fbu.extend_from_slice(&0u16.to_be_bytes());
            fbu.extend_from_slice(&4u16.to_be_bytes());
            fbu.extend_from_slice(&4u16.to_be_bytes());
            fbu.extend_from_slice(&7i32.to_be_bytes());
            fbu.push(0x80);
            fbu.extend_from_slice(&[0xaa, 0xbb, 0xcc]);
            sock.write_all(&fbu).await.unwrap();
            sock.write_all(&fbu).await.unwrap();
            sock.flush().await.unwrap();

            // Pause should send EnableContinuousUpdates(false).
            let mut disable = [0u8; 10];
            tokio::time::timeout(Duration::from_secs(2), sock.read_exact(&mut disable))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(disable, [150, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            // An in-flight DesktopSize and the disable acknowledgement must
            // not restart streaming before the explicit resume.
            sock.write_all(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 6, 0, 5, 255, 255, 255, 33, 150]).await.unwrap();
            let mut requests = [0; 20];
            tokio::time::timeout(Duration::from_secs(2), sock.read_exact(&mut requests)).await.unwrap().unwrap();
            assert_eq!(&requests[..10], &[3, 0, 0, 0, 0, 0, 0, 6, 0, 5]);
            assert_eq!(&requests[10..], &[150, 1, 0, 0, 0, 0, 0, 6, 0, 5]);
        });

        let session = VncSession::connect(VncConfig {
            hostname: "127.0.0.1".into(),
            port,
            ..Default::default()
        })
        .await
        .expect("VNC continuous connect");
        let rx = session.events();
        let mut frames = 0;
        while frames < 2 {
            match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await {
                Ok(Ok(RemoteDesktopEvent::FrameEnd)) => frames += 1,
                Ok(Ok(_)) => {}
                other => panic!("unexpected event: {other:?}"),
            }
        }
        session.set_paused(true).await.unwrap();
        while !matches!(tokio::time::timeout(Duration::from_secs(2), rx.recv()).await.unwrap().unwrap(), RemoteDesktopEvent::FrameEnd) {}
        session.request_refresh().await.unwrap();
        session.set_paused(false).await.unwrap();
        server.await.unwrap();
        session.close().await.unwrap();
    }
}


#[test]
fn windows_tls_requires_credssp_without_downgrade() {
    assert!(!RdpConfig::default().windows_tls);
    for mode in [RdpSecurityMode::StandardRdp, RdpSecurityMode::Tls] {
        assert!(rdp_connection_modes(mode, true).is_err());
    }
    for mode in [RdpSecurityMode::Auto, RdpSecurityMode::Nla] {
        assert_eq!(rdp_connection_modes(mode, false).unwrap(), rdp_security_fallback_order(mode));
        let modes = rdp_connection_modes(mode, true);
        if cfg!(windows) {
            assert_eq!(modes.unwrap(), vec![RDP_PROTO_HYBRID_NLA]);
        } else {
            assert!(modes.is_err());
        }
    }
    for selected in [0, 1, 2, 3, 4, 8] {
        assert_eq!(check_windows_tls_selection(true, selected).is_ok(), matches!(selected, 2 | 8));
        assert!(check_windows_tls_selection(false, selected).is_ok());
    }
}
