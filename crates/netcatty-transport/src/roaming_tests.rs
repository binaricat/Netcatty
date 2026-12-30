use super::*;

#[test]
fn term03_mosh_options_parses_port_range_and_rejects_invalid() {
    let single = mosh_options(&["-p".into(), "60001".into()]).unwrap();
    assert_eq!(single.udp.as_deref(), Some("60001"));

    let range = mosh_options(&["-p".into(), "60000:61000".into()]).unwrap();
    assert_eq!(range.udp.as_deref(), Some("60000:61000"));

    let inline = mosh_options(&["--port=60010:60020".into()]).unwrap();
    assert_eq!(inline.udp.as_deref(), Some("60010:60020"));

    assert!(mosh_options(&["-p".into(), "61000:60000".into()]).is_err());
    assert!(mosh_options(&["-p".into(), "0".into()]).is_err());
    assert!(mosh_options(&["-p".into(), "not-a-port".into()]).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn term04_start_mosh_interactive_pty_fallback_handles_bastion_mfa_and_swaps_to_mosh_client() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use russh::keys::ssh_key::{PrivateKey, private::Ed25519Keypair};
    use russh::server::{Auth, ChannelOpenHandle, Msg, Server as _, Session};
    use crate::ssh::{HostKeyStore, InMemoryHostKeyStore};
    use crate::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};

    let tmp = tempfile::tempdir().unwrap();
    let captured_token_file = tmp.path().join("token.txt");
    let captured_args_file = tmp.path().join("args.txt");
    let captured_key_file = tmp.path().join("key.txt");
    let stub_client = tmp.path().join("stub-mosh-client");
    std::fs::write(
        &stub_client,
        format!(
            "#!/bin/sh\nprintf '%s %s' \"$1\" \"$2\" > {}\nprintf '%s' \"$MOSH_KEY\" > {}\ntoken=$(cat {})\nprintf '%s' \"$token\"\nIFS= read -r _ack\nprintf 'MOSH_SESSION_LIVE\\n'\nsleep 2\n",
            quote(&captured_args_file.to_string_lossy()),
            quote(&captured_key_file.to_string_lossy()),
            quote(&captured_token_file.to_string_lossy()),
        ),
    )
    .unwrap();
    let mut perms = std::fs::metadata(&stub_client).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&stub_client, perms).unwrap();

    #[derive(Clone)]
    struct BastionMoshServer {
        token_file: std::path::PathBuf,
        saw_port_arg: Arc<AtomicBool>,
    }

    struct BastionMoshHandler {
        token_file: std::path::PathBuf,
        saw_port_arg: Arc<AtomicBool>,
        stage: u8,
        input_buf: String,
    }

    impl russh::server::Server for BastionMoshServer {
        type Handler = BastionMoshHandler;
        fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self::Handler {
            BastionMoshHandler {
                token_file: self.token_file.clone(),
                saw_port_arg: Arc::clone(&self.saw_port_arg),
                stage: 0,
                input_buf: String::new(),
            }
        }
    }

    impl russh::server::Handler for BastionMoshHandler {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: russh::Channel<Msg>,
            reply: ChannelOpenHandle,
            _session: &mut Session,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(
            &mut self,
            channel: russh::ChannelId,
            _data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            // Simulate a bastion that rejects non-interactive exec_one_shot.
            session.channel_failure(channel)?;
            session.close(channel)?;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: russh::ChannelId,
            _: &str,
            _: u32,
            _: u32,
            _: u32,
            _: u32,
            _: &[(russh::Pty, u32)],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: russh::ChannelId,
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            // Bastion presents an interactive MFA prompt first!
            session.data(
                channel,
                Bytes::from_static(b"Bastion Gateway\r\nVerification code: "),
            )?;
            Ok(())
        }

        async fn data(
            &mut self,
            channel: russh::ChannelId,
            data: &[u8],
            session: &mut Session,
        ) -> Result<(), Self::Error> {
            self.input_buf.push_str(&String::from_utf8_lossy(data));
            if self.stage == 0 && self.input_buf.contains("123456") {
                self.stage = 1;
                self.input_buf.clear();
                session.data(channel, Bytes::from_static(b"bastion$ "))?;
            } else if self.stage == 1 && self.input_buf.contains("mosh-server") {
                self.stage = 2;
                if self.input_buf.contains("-p 60000:61000") {
                    self.saw_port_arg.store(true, Ordering::SeqCst);
                }
                // Extract the NCTREADY... token from the launch command so stub mosh-client echoes it.
                if let Some(pos) = self.input_buf.find("NCTREADY") {
                    let rest = &self.input_buf[pos..];
                    let tok: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric())
                        .collect();
                    let _ = std::fs::write(&self.token_file, tok);
                }
                session.data(
                    channel,
                    Bytes::from_static(
                        b"MOSH IP 127.0.0.1\r\nMOSH CONNECT 60001 AAAAAAAAAAAAAAAAAAAAAA\r\n",
                    ),
                )?;
            }
            Ok(())
        }
    }

    let host_key: PrivateKey = Ed25519Keypair::from_seed(&[88u8; 32]).into();
    let mut srv_cfg = russh::server::Config::default();
    srv_cfg.keys.push(host_key);
    let srv_cfg = Arc::new(srv_cfg);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let saw_port_arg = Arc::new(AtomicBool::new(false));
    let saw_port_c = Arc::clone(&saw_port_arg);
    let token_file_c = captured_token_file.clone();
    let srv_task = tokio::spawn(async move {
        let mut srv = BastionMoshServer {
            token_file: token_file_c,
            saw_port_arg: saw_port_c,
        };
        let _ = srv.run_on_socket(srv_cfg, &listener).await;
    });

    let ssh_cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "bastion".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("pw".into()),
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 10,
        ..Default::default()
    };
    let (tx, rx) = async_channel::bounded(64);
    let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
    let conn = SshClientConnection::connect(&ssh_cfg, store, tx.clone())
        .await
        .unwrap();

    let saw_secret_leak = Arc::new(AtomicBool::new(false));
    let saw_secret_c = Arc::clone(&saw_secret_leak);
    let responder = tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                TransportEvent::Prompt(crate::AuthPrompt::KeyboardInteractive {
                    respond,
                    ..
                }) => {
                    let _ = respond.send(Some(vec!["123456".into()])).await;
                }
                TransportEvent::Output(bytes) => {
                    let s = String::from_utf8_lossy(&bytes);
                    if s.contains("AAAAAAAAAAAAAAAAAAAAAA") || s.contains("MOSH CONNECT") {
                        saw_secret_c.store(true, Ordering::SeqCst);
                    }
                }
                _ => {}
            }
        }
    });

    let mosh_cfg = MoshConfig {
        session_id: "mosh-bastion-test".into(),
        hostname: "127.0.0.1".into(),
        port,
        username: "bastion".into(),
        mosh_binary: Some(stub_client.to_string_lossy().into_owned()),
        mosh_server_path: None,
        ssh_identity_file: None,
        ssh: Some(Box::new(ssh_cfg)),
        extra_args: vec!["-p".into(), "60000:61000".into()],
        cols: 80,
        rows: 24,
    };

    let pty = start_mosh(&mosh_cfg, &conn, &tx)
        .await
        .expect("interactive PTY fallback must complete Mosh handshake and swap to mosh-client");
    assert!(
        saw_port_arg.load(Ordering::SeqCst),
        "mosh-server launch must include -p 60000:61000"
    );
    assert!(
        !saw_secret_leak.load(Ordering::SeqCst),
        "MoshPtySwap must redact MOSH CONNECT key from visible terminal output"
    );
    assert_eq!(
        std::fs::read_to_string(&captured_args_file).unwrap(),
        "127.0.0.1 60001"
    );
    assert_eq!(
        std::fs::read_to_string(&captured_key_file).unwrap(),
        "AAAAAAAAAAAAAAAAAAAAAA"
    );

    let _ = pty.close().await;
    responder.abort();
    srv_task.abort();
}

#[test]
fn et_profiles_keep_selected_agent_keys_and_password_policy_separate() {
    let root = tempfile::tempdir().unwrap();
    let mut files = BootstrapFiles {
        dir: root.path(),
        pending: Vec::new(),
    };
    let mut prompts = Vec::new();
    let target = SshConnectConfig {
        hostname: "target.invalid".into(),
        username: "admin".into(),
        port: 2222,
        auth_method: SshAuthMethod::Key,
        use_ssh_agent: true,
        identities_only: true,
        identity_agent: Some("/tmp/fixture agent.sock".into()),
        agent_public_keys: vec![" ".into(), "ssh-ed25519 SYNTHETIC".into()],
        ..Default::default()
    };
    let hop = SshConnectConfig {
        hostname: "jump.invalid".into(),
        username: "ops".into(),
        port: 3333,
        auth_method: SshAuthMethod::Password,
        requires_mfa: true,
        password: Some("synthetic".into()),
        ..target.clone()
    };
    let dest = crate::et_ssh::profile(&mut files, 0, &target, target.identity_agent.as_deref(), "fixture", &mut prompts).unwrap();
    let jump = crate::et_ssh::profile(&mut files, 1, &hop, hop.identity_agent.as_deref(), "fixture", &mut prompts).unwrap();
    assert!(dest.contains("  Port 2222\n"));
    assert!(dest.contains("  IdentityAgent \"/tmp/fixture agent.sock\"\n"));
    assert!(dest.contains("selector-0-1.pub"));
    assert_eq!(dest.matches("  IdentityFile ").count(), 1);
    assert!(dest.contains("  IdentitiesOnly yes\n"));
    assert!(dest.contains("  PreferredAuthentications publickey\n"));
    assert!(dest.contains("  NumberOfPasswordPrompts 1\n"));
    assert!(jump.contains("  Port 3333\n"));
    assert!(jump.contains("  IdentityAgent none\n"));
    assert!(jump.contains("  PubkeyAuthentication no\n"));
    assert!(jump.contains("  PreferredAuthentications password,keyboard-interactive\n"));
    assert!(!jump.contains("IdentityFile") && !jump.contains("agent.sock"));
    assert_eq!(prompts.len(), 1);
    assert!(!jump.contains("synthetic") && !dest.contains("synthetic"));
    assert!(files.pending.iter().any(|(name, _, value)| {
        name == "selector-0-1.pub" && value == "ssh-ed25519 SYNTHETIC"
    }));
}

#[test]
fn et_profiles_suppress_unrelated_default_keys_only_for_strict_auth() {
    for index in [0, 1] {
        for method in [SshAuthMethod::Key, SshAuthMethod::Certificate, SshAuthMethod::Auto] {
            let root = tempfile::tempdir().unwrap();
            let mut files = BootstrapFiles {
                dir: root.path(),
                pending: Vec::new(),
            };
            let host = SshConnectConfig {
                hostname: "fixture.invalid".into(),
                username: "user".into(),
                auth_method: method,
                use_ssh_agent: false,
                ..Default::default()
            };
            let block = crate::et_ssh::profile(&mut files, index, &host, None, "fixture", &mut Vec::new()).unwrap();
            let automatic = method == SshAuthMethod::Auto;
            assert_eq!(block.contains("  IdentityFile none\n"), !automatic);
            assert_eq!(block.contains("  IdentitiesOnly yes\n"), !automatic);
            assert_eq!(
                block.contains("  PreferredAuthentications publickey,password,keyboard-interactive\n"),
                automatic
            );
        }
    }
}
