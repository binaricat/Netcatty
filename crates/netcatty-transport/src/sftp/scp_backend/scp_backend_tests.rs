use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::InMemoryHostKeyStore;
    use crate::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};

    #[tokio::test]
    async fn scp_download_and_close_leave_the_original_ssh_channel_writable() {
        check_pooled_download(false).await;
    }

    #[tokio::test]
    async fn shell_close_preserves_in_flight_scp_download_until_idle_expiry() {
        check_pooled_download(true).await;
    }

    async fn check_pooled_download(shell_first: bool) {
        use crate::ssh::pool::{LeaseKind, ReuseKind, SshTransportPool};
        use russh::{server, Channel, ChannelId};

        #[derive(Default)]
        struct Peer {
            source: Option<ChannelId>,
            acks: usize,
            shell: Option<ChannelId>,
            waiting: Option<Arc<tokio::sync::Notify>>,
        }

        impl server::Handler for Peer {
            type Error = russh::Error;

            async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
                Ok(server::Auth::Accept)
            }

            async fn channel_open_session(
                &mut self, _: Channel<server::Msg>, reply: server::ChannelOpenHandle,
                _: &mut server::Session,
            ) -> Result<(), Self::Error> {
                reply.accept().await;
                Ok(())
            }

            async fn exec_request(
                &mut self, id: ChannelId, command: &[u8], s: &mut server::Session,
            ) -> Result<(), Self::Error> {
                s.channel_success(id)?;
                if command == build_home_b64_command().as_bytes() {
                    s.data(id, Bytes::from_static(b"RAW:/fixture\n"))?;
                } else if command.starts_with(b"scp -f ") {
                    self.source = Some(id);
                    return Ok(());
                } else {
                    assert!(command.starts_with(b"command -v scp"));
                }
                s.exit_status_request(id, 0)?;
                s.eof(id)?;
                s.close(id)
            }

            async fn data(
                &mut self, id: ChannelId, data: &[u8], s: &mut server::Session,
            ) -> Result<(), Self::Error> {
                if self.source != Some(id) {
                    self.shell = Some(id);
                    return s.data(id, Bytes::copy_from_slice(data));
                }
                assert_eq!(data, b"\0");
                self.acks += 1;
                match self.acks {
                    1 => s.data(id, Bytes::from_static(b"C0644 4 sample.bin\n")),
                    2 if self.waiting.is_some() => {
                        self.waiting.take().unwrap().notify_one();
                        Ok(())
                    }
                    2 => s.data(id, Bytes::from_static(b"a\0\xffz\0")),
                    3 => {
                        s.exit_status_request(id, 0)?;
                        s.eof(id)?;
                        s.close(id)
                    }
                    _ => panic!("unexpected SCP acknowledgement"),
                }
            }

            async fn channel_close(
                &mut self, id: ChannelId, s: &mut server::Session,
            ) -> Result<(), Self::Error> {
                // Only the original shell's wire CLOSE can release the pending payload.
                if self.shell == Some(id) && self.acks == 2 {
                    s.data(self.source.unwrap(), Bytes::from_static(b"a\0\xffz\0"))?;
                }
                Ok(())
            }
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut config = server::Config::default();
        config.keys.push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]).into());
        let ready = Arc::new(tokio::sync::Notify::new());
        let handler = Peer { waiting: shell_first.then(|| ready.clone()), ..Default::default() };
        let peer = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            drop(listener);
            let connection = server::run_stream(Arc::new(config), stream, handler).await.unwrap();
            let _ = connection.await;
        });
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(), port, username: "fixture".into(),
            auth_method: SshAuthMethod::Password, password: Some("fixture".into()),
            use_ssh_agent: false, host_key_policy: HostKeyPolicy::AcceptNew,
            ..Default::default()
        };
        let (tx, _rx) = async_channel::bounded(64);
        tokio::time::timeout(Duration::from_secs(10), async {
            let pool = SshTransportPool::new(500, 4);
            let store = Arc::new(InMemoryHostKeyStore::new());
            let (conn, lease, id) = SshClientConnection::connect_or_reuse_on_pool(
                &pool, &cfg, store.clone(), &[], tx.clone(), false,
                ReuseKind::Shell, LeaseKind::Shell, "terminal", None,
            ).await.unwrap();
            let mut channel = conn.open_session_channel().await.unwrap();
            let (shared, file_lease, shared_id) = SshClientConnection::connect_or_reuse_on_pool(
                &pool, &cfg, store, &[], tx, false,
                ReuseKind::Channel, LeaseKind::Sftp, "files", None,
            ).await.unwrap();
            assert_eq!(id, shared_id);
            assert!(Arc::ptr_eq(&conn, &shared));
            let (files, protocol) = open_sftp_or_scp(shared, SftpOpenOptions {
                protocol: FileProtocolPreference::Scp, ..Default::default()
            }).await.unwrap();
            assert_eq!(protocol, ActiveFileProtocol::Scp);
            // The session owns its own lease. Don't let the dial lease mask an early release.
            let returned = pool.return_transport(&file_lease);
            assert!(returned.released && !returned.ended && !returned.idle);
            assert_eq!(returned.remaining, 2);
            let (chunks, received) = async_channel::unbounded();
            let download = files.read_stream("/fixture/sample.bin", 0, chunks, CancellationToken::new());
            let close_shell = async {
                if shell_first {
                    channel.data(&b"shell"[..]).await.unwrap();
                    assert!(matches!(channel.wait().await, Some(ChannelMsg::Data { data }) if data.as_ref() == b"shell"));
                    ready.notified().await;
                    channel.close().await.unwrap();
                    let outcome = pool.return_transport(&lease);
                    assert!(outcome.released && !outcome.ended && !outcome.idle);
                    assert_eq!(outcome.remaining, 1);
                    let stats = pool.get_transport_stats();
                    assert_eq!((stats.transports, stats.live, stats.leases), (1, 1, 1));
                }
            };
            let (result, ()) = tokio::join!(download, close_shell);
            assert_eq!(result.unwrap(), 4);
            let mut payload = Vec::new();
            while let Ok(chunk) = received.recv().await {
                payload.extend_from_slice(&chunk);
            }
            assert_eq!(payload, b"a\0\xffz");
            files.close().await.unwrap();
            assert!(files.home_dir().await.is_err());
            if !shell_first {
                assert_eq!(pool.get_transport_stats().leases, 1);
                channel.data(&b"still open"[..]).await.unwrap();
                assert!(matches!(channel.wait().await, Some(ChannelMsg::Data { data }) if data.as_ref() == b"still open"));
                channel.close().await.unwrap();
                assert!(pool.return_transport(&lease).idle);
            }
            let stats = pool.get_transport_stats();
            assert_eq!((stats.transports, stats.idle, stats.leases), (1, 1, 0));
            peer.await.unwrap();
            assert_eq!(pool.get_transport_stats().transports, 0);
        }).await.unwrap();
    }

    #[tokio::test]
    async fn live_orbstack_scp_backend_end_to_end_and_protocol_negotiation() {
        // Connect to the live OrbStack SSH lab on 127.0.0.1:22222 if running; fail if unreachable
        // when invoked explicitly, or skip gracefully only if lab TCP port is closed.
        if tokio::net::TcpStream::connect(("127.0.0.1", 22222))
            .await
            .is_err()
        {
            return;
        }

        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port: 22222,
            username: "testuser".into(),
            auth_method: SshAuthMethod::Password,
            password: Some("netcatty-test-pw".into()),
            host_key_policy: HostKeyPolicy::AcceptNew,
            ..SshConnectConfig::default()
        };
        let (ev_tx, _ev_rx) = async_channel::bounded(64);
        let conn = Arc::new(
            SshClientConnection::connect(&cfg, Arc::new(InMemoryHostKeyStore::new()), ev_tx)
                .await
                .expect("connect to OrbStack SSH lab"),
        );

        // 1. Contradictory { sudo: true, protocol: Scp } rejected upfront (`11c1-126`)
        let bad = open_sftp_or_scp(
            Arc::clone(&conn),
            SftpOpenOptions {
                protocol: FileProtocolPreference::Scp,
                sudo: true,
                ..SftpOpenOptions::default()
            },
        )
        .await;
        assert!(bad.is_err(), "sudo + scp must be rejected upfront");

        // 2. Forced SCP mode negotiation (`11c1-117`, `11c1-130`)
        let (session, proto) = open_sftp_or_scp(
            Arc::clone(&conn),
            SftpOpenOptions {
                protocol: FileProtocolPreference::Scp,
                ..SftpOpenOptions::default()
            },
        )
        .await
        .expect("forced SCP mode opens against OrbStack");
        assert_eq!(proto, ActiveFileProtocol::Scp);

        let home = session.home_dir().await.expect("SCP home_dir");
        assert!(home.starts_with('/'), "home_dir should be absolute: {home}");

        let test_dir = format!("{home}/.netcatty-scp-test-{}", uuid::Uuid::new_v4().simple());
        session.mkdir(&test_dir).await.expect("SCP mkdir");

        // 3. Upload via ScpSftpSession::write_stream + upload_file, stat, list, chmod, rename, read_bytes_bounded
        let remote_file = format!("{test_dir}/hello world.txt");
        let payload = b"hello from netcatty SCP backend!\nline 2\n";
        let (tx, rx) = async_channel::bounded(4);
        tx.send(Bytes::from_static(payload)).await.unwrap();
        drop(tx);
        let written = session
            .write_stream(&remote_file, 0, rx, CancellationToken::new())
            .await
            .expect("SCP write_stream");
        assert_eq!(written, payload.len() as u64);

        let st = session.stat(&remote_file).await.expect("SCP stat");
        assert_eq!(st.kind, SftpEntryKind::File);
        assert_eq!(st.size, payload.len() as u64);

        session.chmod(&remote_file, 0o600).await.expect("SCP chmod");
        let st2 = session.lstat(&remote_file).await.expect("SCP lstat after chmod");
        assert_eq!(st2.mode & 0o777, 0o600);

        let entries = session.list(&test_dir).await.expect("SCP list");
        assert!(entries.iter().any(|e| e.name == "hello world.txt"));

        // Direct ScpSftpSession read_bytes_bounded + max_bytes header rejection (`11c1-105`, `11c1-110`)
        let scp_direct = ScpSftpSession::open(Arc::clone(&conn), SftpFilenameEncoding::Auto)
            .await
            .expect("direct ScpSftpSession::open");
        let read_back = scp_direct
            .read_bytes_bounded(&remote_file, 1024, CancellationToken::new())
            .await
            .expect("SCP read_bytes_bounded");
        assert_eq!(read_back, payload);

        let too_large = scp_direct
            .read_bytes_bounded(&remote_file, 4, CancellationToken::new())
            .await;
        assert!(
            matches!(too_large, Err(TransportError::Protocol(ref msg)) if msg.contains("SFTP_READ_TOO_LARGE")),
            "expected SFTP_READ_TOO_LARGE, got {too_large:?}"
        );

        // Local file upload_file & download_file round-trip (`11c1-107`, `11c1-109`)
        let tmp = tempfile::tempdir().unwrap();
        let local_src = tmp.path().join("src.bin");
        let local_dst = tmp.path().join("dst.bin");
        let bin_payload: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        std::fs::write(&local_src, &bin_payload).unwrap();
        let remote_bin = format!("{test_dir}/binary.bin");
        let up_n = scp_direct
            .upload_file(&local_src, &remote_bin, CancellationToken::new())
            .await
            .expect("SCP upload_file");
        assert_eq!(up_n, bin_payload.len() as u64);
        let down_n = scp_direct
            .download_file(&remote_bin, &local_dst, CancellationToken::new())
            .await
            .expect("SCP download_file");
        assert_eq!(down_n, bin_payload.len() as u64);
        assert_eq!(std::fs::read(&local_dst).unwrap(), bin_payload);

        // Rename + delete cleanup (`11c1-103`)
        let renamed = format!("{test_dir}/renamed.txt");
        session
            .rename(&remote_file, &renamed)
            .await
            .expect("SCP rename");
        assert!(matches!(
            session.stat(&remote_file).await,
            Err(TransportError::NotFound(_))
        ));
        let exclusive = format!("{test_dir}/new file.txt");
        assert!(session.rename_no_replace(&renamed, &remote_bin).await.is_err());
        assert_eq!(
            scp_direct.read_bytes_bounded(&remote_bin, 4096, CancellationToken::new()).await.unwrap(),
            bin_payload,
        );
        session
            .rename_no_replace(&renamed, &exclusive)
            .await
            .expect("exclusive SCP rename");
        assert_eq!(
            scp_direct.read_bytes_bounded(&exclusive, 1024, CancellationToken::new()).await.unwrap(),
            payload,
        );
        session
            .delete(&test_dir, true)
            .await
            .expect("SCP recursive delete");
        assert!(matches!(
            session.stat(&test_dir).await,
            Err(TransportError::NotFound(_))
        ));

        // Closing SCP session must NOT close the shared SSH connection (`11c1-114`)
        session.close().await.unwrap();
        scp_direct.close().await.unwrap();
        assert!(!conn.is_disconnected());

        // Auto negotiation succeeds with SFTP on OpenSSH (`11c1-130`)
        let (_sftp_sess, auto_proto) =
            open_sftp_or_scp(Arc::clone(&conn), SftpOpenOptions::default())
                .await
                .expect("Auto negotiation opens SFTP");
        assert_eq!(auto_proto, ActiveFileProtocol::Sftp);
    }

    #[tokio::test]
    async fn scp_write_stream_sized_streams_chunks_before_eof_and_validates_size() {
        use russh::keys::ssh_key::{private::Ed25519Keypair, PrivateKey};
        use russh::server::{Auth, Handler as ServerHandler, Msg, Server as _, Session};
        use russh::{Channel, ChannelId};
        use tokio::net::TcpListener;
        use tokio::sync::Notify;

        struct ScpSinkServer {
            received: Arc<parking_lot::Mutex<Vec<u8>>>,
            first_chunk_seen: Arc<Notify>,
        }

        struct ScpSinkHandler {
            received: Arc<parking_lot::Mutex<Vec<u8>>>,
            first_chunk_seen: Arc<Notify>,
            header_seen: bool,
            expected_len: usize,
            body: Vec<u8>,
        }

        impl russh::server::Server for ScpSinkServer {
            type Handler = ScpSinkHandler;
            fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
                ScpSinkHandler {
                    received: Arc::clone(&self.received),
                    first_chunk_seen: Arc::clone(&self.first_chunk_seen),
                    header_seen: false,
                    expected_len: 0,
                    body: Vec::new(),
                }
            }
        }

        impl ServerHandler for ScpSinkHandler {
            type Error = russh::Error;

            async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
                Ok(Auth::Accept)
            }

            async fn channel_open_session(
                &mut self,
                _channel: Channel<Msg>,
                open_handle: russh::server::ChannelOpenHandle,
                _session: &mut Session,
            ) -> Result<(), Self::Error> {
                open_handle.accept().await;
                Ok(())
            }

            async fn exec_request(
                &mut self,
                channel: ChannelId,
                _data: &[u8],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                session.channel_success(channel)?;
                // Initial SCP sink ready ACK
                session.data(channel, Bytes::from_static(&[0u8]))?;
                Ok(())
            }

            async fn data(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                session: &mut Session,
            ) -> Result<(), Self::Error> {
                if !self.header_seen {
                    if let Some(nl) = data.iter().position(|&b| b == b'\n') {
                        let line = String::from_utf8_lossy(&data[..nl]);
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            self.expected_len = parts[1].parse().unwrap_or(0);
                        }
                        self.header_seen = true;
                        session.data(channel, Bytes::from_static(&[0u8]))?;
                        if nl + 1 < data.len() {
                            self.body.extend_from_slice(&data[nl + 1..]);
                        }
                    }
                    return Ok(());
                }
                self.body.extend_from_slice(data);
                if self.body.len() >= 8192 {
                    self.first_chunk_seen.notify_one();
                }
                if self.body.len() >= self.expected_len + 1 {
                    *self.received.lock() = self.body[..self.expected_len].to_vec();
                    session.data(channel, Bytes::from_static(&[0u8]))?;
                    session.exit_status_request(channel, 0)?;
                    session.eof(channel)?;
                    session.close(channel)?;
                }
                Ok(())
            }
        }

        let received = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let first_chunk_seen = Arc::new(Notify::new());
        let host_key: PrivateKey = Ed25519Keypair::from_seed(&[55u8; 32]).into();
        let srv_cfg = Arc::new(russh::server::Config {
            keys: vec![host_key],
            ..Default::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv_recv = Arc::clone(&received);
        let srv_notify = Arc::clone(&first_chunk_seen);
        let _srv = tokio::spawn(async move {
            let mut srv = ScpSinkServer {
                received: srv_recv,
                first_chunk_seen: srv_notify,
            };
            let _ = srv.run_on_socket(srv_cfg, &listener).await;
        });

        let cfg = crate::types::SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            host_key_policy: crate::types::HostKeyPolicy::AcceptAll,
            connect_timeout_secs: 10,
            ..Default::default()
        };
        let (ev_tx, _ev_rx) = async_channel::bounded(32);
        let conn = Arc::new(
            crate::ssh::SshClientConnection::connect(
                &cfg,
                Arc::new(crate::ssh::InMemoryHostKeyStore::default()),
                ev_tx,
            )
            .await
            .expect("loopback ssh connect"),
        );
        let scp = Arc::new(ScpSftpSession::new_unprobed(conn, SftpFilenameEncoding::Utf8));

        // 1. Streaming proof: chunk 1 arrives on wire BEFORE chunk 2 is sent or channel closes!
        let chunk1 = vec![0xABu8; 16 * 1024];
        let chunk2 = vec![0xCDu8; 16 * 1024];
        let total_size = (chunk1.len() + chunk2.len()) as u64;
        let (tx, rx) = async_channel::bounded::<Bytes>(4);
        let scp_up = Arc::clone(&scp);
        let upload_task = tokio::spawn(async move {
            scp_up
                .write_stream_sized("/tmp/streamed.bin", 0, Some(total_size), rx, CancellationToken::new())
                .await
        });

        tx.send(Bytes::from(chunk1.clone())).await.unwrap();
        // MUST arrive on wire while tx is still open and chunk2 has not been sent!
        tokio::time::timeout(Duration::from_secs(3), first_chunk_seen.notified())
            .await
            .expect("chunk 1 must reach SCP sink BEFORE stream closes (no full-file buffering)");

        tx.send(Bytes::from(chunk2.clone())).await.unwrap();
        drop(tx);

        let written = upload_task.await.unwrap().expect("streaming SCP upload succeeds");
        assert_eq!(written, total_size);
        let got = received.lock().clone();
        assert_eq!(got.len(), total_size as usize);
        assert_eq!(&got[..chunk1.len()], &chunk1[..]);
        assert_eq!(&got[chunk1.len()..], &chunk2[..]);

        // 2. Early EOF (< expected_size) fails cleanly with Protocol error
        let (tx_short, rx_short) = async_channel::bounded::<Bytes>(2);
        tx_short.send(Bytes::from_static(b"short")).await.unwrap();
        drop(tx_short);
        let err_short = scp
            .write_stream_sized("/tmp/short.bin", 0, Some(100), rx_short, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(err_short, TransportError::Protocol(_)), "got {err_short:?}");

        // 3. Overflow (> expected_size) fails cleanly with Protocol error
        let (tx_over, rx_over) = async_channel::bounded::<Bytes>(2);
        tx_over.send(Bytes::from_static(b"way-too-long")).await.unwrap();
        drop(tx_over);
        let err_over = scp
            .write_stream_sized("/tmp/over.bin", 0, Some(4), rx_over, CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(err_over, TransportError::Protocol(_)), "got {err_over:?}");
    }
}
