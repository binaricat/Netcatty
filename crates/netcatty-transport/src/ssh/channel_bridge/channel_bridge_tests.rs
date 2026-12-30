use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::{HostKeyStore, InMemoryHostKeyStore};
    use crate::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};
    use russh::client;

    #[tokio::test]
    async fn ssh_channel_bridge_multiplexes_exec_and_rejects_bad_tokens() {
        struct MockRemoteSsh;
        impl server::Handler for MockRemoteSsh {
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
                _ch: Channel<server::Msg>,
                reply: ChannelOpenHandle,
                _sess: &mut server::Session,
            ) -> Result<(), Self::Error> {
                reply.accept().await;
                Ok(())
            }

            async fn exec_request(
                &mut self,
                channel: ChannelId,
                data: &[u8],
                session: &mut server::Session,
            ) -> Result<(), Self::Error> {
                let cmd = String::from_utf8_lossy(data);
                session.channel_success(channel)?;
                let payload = format!("bridged:{cmd}");
                session.data(channel, Bytes::from(payload))?;
                session.exit_status_request(channel, 0)?;
                session.eof(channel)?;
                session.close(channel)?;
                Ok(())
            }
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg
            .keys
            .push(Ed25519Keypair::from_seed(&[21u8; 32]).into());
        let srv_cfg = Arc::new(srv_cfg);
        let srv_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = server::run_stream(srv_cfg, stream, MockRemoteSsh).await;
        });

        let (ev_tx, _) = async_channel::bounded(8);
        let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "tester".into(),
            auth_method: SshAuthMethod::Password,
            password: Some("pw".into()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let remote_conn = Arc::new(
            SshClientConnection::connect(&cfg, store, ev_tx)
                .await
                .unwrap(),
        );

        let tmp = tempfile::tempdir().unwrap();
        let bridge = Arc::new(SshChannelBridge::new(BridgePathOptions {
            state_dir: Some(tmp.path().join("bridge")),
            user_data_dir: None,
        }));
        let reg = bridge
            .register_target(BridgeTargetRequest {
                bridge_host: "devbox.netcatty".into(),
                connection: Arc::clone(&remote_conn),
                host_id: Some("h-bridge".into()),
                hostname: "127.0.0.1".into(),
                port,
                username: "tester".into(),
                user_data_dir: None,
            })
            .await
            .unwrap();
        assert!(reg.connected);
        assert!(reg.status.discovery_path.exists());

        let discovery: BridgeDiscoveryFile = serde_json::from_str(
            &std::fs::read_to_string(&reg.status.discovery_path).unwrap(),
        )
        .unwrap();

        // 1. Bad token must be rejected
        async fn connect_ep(ep: &str) -> Box<dyn crate::ssh::AsyncByteStream> {
            if let Some(addr) = ep.strip_prefix("tcp://") {
                Box::new(tokio::net::TcpStream::connect(addr).await.unwrap())
            } else {
                #[cfg(unix)]
                {
                    Box::new(tokio::net::UnixStream::connect(ep).await.unwrap())
                }
                #[cfg(not(unix))]
                panic!("unexpected unix endpoint")
            }
        }

        let mut bad_sock = connect_ep(&discovery.endpoint).await;
        let bad_line = format!(
            "{}\n",
            serde_json::to_string(&ProxyHandshakeRequest {
                token: "wrong-token".into(),
                host: reg.bridge_host.clone(),
            })
            .unwrap()
        );
        bad_sock.write_all(bad_line.as_bytes()).await.unwrap();
        let mut bad_resp = vec![0u8; 256];
        let n = bad_sock.read(&mut bad_resp).await.unwrap();
        let parsed: ProxyHandshakeReply =
            serde_json::from_slice(bad_resp[..n].trim_ascii()).unwrap();
        assert!(!parsed.ok);

        // 2. Valid token lets a local SSH client authenticate against the bridge and run exec
        let mut ok_sock = connect_ep(&discovery.endpoint).await;
        let ok_line = format!(
            "{}\n",
            serde_json::to_string(&ProxyHandshakeRequest {
                token: discovery.token.clone(),
                host: reg.bridge_host.clone(),
            })
            .unwrap()
        );
        ok_sock.write_all(ok_line.as_bytes()).await.unwrap();
        let mut line_buf = Vec::new();
        let mut b = [0u8; 1];
        loop {
            assert_eq!(ok_sock.read(&mut b).await.unwrap(), 1);
            if b[0] == b'\n' {
                break;
            }
            line_buf.push(b[0]);
        }
        let ok_reply: ProxyHandshakeReply = serde_json::from_slice(&line_buf).unwrap();
        assert!(ok_reply.ok);

        let expected_pubkey = bridge
            .state
            .lock()
            .host_key_info
            .as_ref()
            .unwrap()
            .public_key_openssh
            .clone();

        struct BridgeClient {
            expected_pubkey: String,
        }
        impl client::Handler for BridgeClient {
            type Error = russh::Error;
            async fn check_server_key(
                &mut self,
                server_public_key: &russh::keys::PublicKeyOrCertificate,
            ) -> Result<bool, Self::Error> {
                let actual = match server_public_key {
                    russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => {
                        key.to_openssh().ok()
                    }
                    russh::keys::PublicKeyOrCertificate::Certificate(c) => {
                        c.to_openssh().ok()
                    }
                };
                Ok(actual.as_deref() == Some(&self.expected_pubkey))
            }
        }

        let mut handle = client::connect_stream(
            Arc::new(client::Config::default()),
            ok_sock,
            BridgeClient { expected_pubkey },
        )
        .await
        .unwrap();
        assert!(handle.authenticate_none("tester").await.unwrap().success());

        let mut ch = handle.channel_open_session().await.unwrap();
        ch.exec(true, "uname -a").await.unwrap();
        let mut stdout = Vec::new();
        let mut status = None;
        while let Some(msg) = ch.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
        assert_eq!(String::from_utf8_lossy(&stdout), "bridged:uname -a");
        assert_eq!(status, Some(0));

        bridge.stop().await;
        assert!(!reg.status.discovery_path.exists());
        let _ = remote_conn.disconnect().await;
        srv_task.abort();
    }
}
