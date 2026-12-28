//! A real loopback SSH keyboard-interactive server drives the normal terminal dialogs.
use super::ui_test_support::{click, connection_action, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod, HostTotpConfig};
use netcatty_domain::totp::ManualTotp;
use russh::server::ChannelOpenHandle;
use russh::{server, Channel, ChannelId, Pty};
use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

pub(super) fn check_fixture_binding(s: &NetcattyShell, sid: &str, id: &str, port: u16, pin: Option<&str>) {
    let vault = s.vault_runtime.as_ref().unwrap();
    let host = vault.find_domain_host(id).expect("missing fixture host");
    assert_eq!(host.hostname, "127.0.0.1");
    assert_eq!(host.port, Some(port));
    assert_eq!(host.auth_method, Some(HostAuthMethod::Password));
    let Some(TerminalLaunchSpec::Ssh(c)) = s.workspace_controller.sessions.session_launch_spec(sid) else {
        panic!("missing SSH launch binding");
    };
    assert_eq!(c.vault_host_id.as_deref(), Some(id));
    assert_eq!(c.hostname, "127.0.0.1");
    assert_eq!(c.port, port);
    assert_eq!(c.username, "fixture");
    assert!(matches!(c.auth_method, netcatty_transport::SshAuthMethod::Password));
    assert_eq!(c.host_key_policy, netcatty_transport::types::HostKeyPolicy::Prompt);
    assert!(!c.use_ssh_agent && !c.agent_forwarding && c.keys.is_empty());
    assert!(c.identity_agent.is_none() && c.agent_public_keys.is_empty());
    assert!(c.identity_file_paths.is_empty() && c.proxy.is_none() && c.jump_chain.is_empty());
    let pins = &vault.payload().known_hosts;
    if let Some(expected) = pin {
        let [saved] = pins.as_slice() else { panic!("expected one fixture trust record") };
        assert_eq!(saved.hostname, "127.0.0.1");
        assert_eq!(saved.port, port);
        assert_eq!(saved.key_type, "ssh-ed25519");
        let digest = expected.strip_prefix("SHA256:").unwrap();
        assert!(saved.fingerprint.as_deref() == Some(digest));
        assert!(saved.public_key.starts_with("ssh-ed25519 "));
        assert!(netcatty_domain::credentials::fingerprint_from_public_key(Some(&saved.public_key)) == digest);
    } else {
        assert!(pins.is_empty());
    }
}

// Public RFC 6238 test vector.
const TEST_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
fn until(
    ui: &mut VisualTestContext,
    what: &str,
    condition: impl Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if condition(ui) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct ChallengeServer {
    auto: bool,
    first_password:bool,
    trusted_ca: Option<russh::keys::ssh_key::Fingerprint>,
    round: usize,
    results: async_channel::Sender<bool>,
    release_password:Option<async_channel::Receiver<()>>,
}
impl server::Handler for ChallengeServer {
    type Error = russh::Error;
    async fn authentication_banner(&mut self)->Result<Option<String>,Self::Error>{
        Ok(Some("Use your approved authenticator to finish this login.".into()))
    }
    async fn auth_password(
        &mut self,
        _user: &str,
        password: &str,
    ) -> Result<server::Auth, Self::Error> {
        if let Some(release)=self.release_password.take(){let _=release.recv().await;}
        if self.trusted_ca.is_some() || password != "login-password" {
            return Ok(server::Auth::reject());
        }
        Ok(server::Auth::Reject {
            proceed_with_methods: Some(russh::MethodSet::from(
                &[russh::MethodKind::KeyboardInteractive][..],
            )),
            partial_success: !self.first_password,
        })
    }
    async fn auth_openssh_certificate(
        &mut self,
        username: &str,
        cert: &russh::keys::ssh_key::Certificate,
    ) -> Result<server::Auth, Self::Error> {
        if let Some(ca) = self.trusted_ca.as_ref() {
            let valid = cert.validate([ca]).is_ok()
                && cert.valid_principals().iter().any(|p| p == username);
            self.results.send(valid).await.unwrap();
            return Ok(if valid {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            });
        }
        Ok(server::Auth::reject())
    }
    async fn auth_keyboard_interactive(
        &mut self,
        _: &str,
        _: &str,
        reply: Option<server::Response<'_>>,
    ) -> Result<server::Auth, Self::Error> {
        if self.trusted_ca.is_some() {
            return Ok(server::Auth::reject());
        }
        if let Some(mut reply) = reply {
            let bytes = reply.next().unwrap_or_default();
            let value = std::str::from_utf8(&bytes).unwrap_or("");
            let now = chrono::Utc::now().timestamp_millis() as u64;
            let accepted = if self.round==0 && self.first_password {value=="login-password"}else if self.round == 0 && !self.auto {
                value == "secondary-only"
            } else if self.auto && self.round == 1 {
                value == "from-message"
            } else {
                let generator = ManualTotp::from_input(TEST_SECRET).unwrap();
                [now.saturating_sub(1000), now, now + 1000]
                    .into_iter()
                    .any(|t| generator.code_at(t).as_deref() == Some(value))
            };
            self.results.send(accepted).await.unwrap();
            if !accepted {
                return Ok(server::Auth::reject());
            }
            self.round += 1;
        }
        if self.round == 2 {
            return Ok(server::Auth::Accept);
        }
        let (name, instructions, prompt) = match (self.auto, self.round) {
            (false, 0) => ("Secure login", "Enter the next credential", "Password:"),
            (false, _) => ("Authenticator", "", "Verification code: "),
            (true,0) if self.first_password => ("Login","","Password:"),
            (true, 0) => ("Authenticator", "", "My rotating token:"),
            (true, _) => ("Authenticator", "SMS delivery", "[SMS Code]:"),
        };
        Ok(server::Auth::Partial {
            name: name.into(),
            instructions: instructions.into(),
            prompts: Cow::Owned(vec![(Cow::Borrowed(prompt), false)]),
        })
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }
    async fn data(&mut self,id:ChannelId, data:&[u8], session:&mut server::Session) -> Result<(),Self::Error> {
        match data {
            b"fixture-idle\r" => {
                session.data(id,bytes::Bytes::from_static(b"\r\n\x07timed out waiting for input: auto-"))?;
                session.data(id,bytes::Bytes::from_static(b"logout\r\n"))?;
                session.exit_status_request(id,0)?;
            }
            b"fixture-success\r" => session.exit_status_request(id,0)?,
            b"fixture-status\r" => session.exit_status_request(id, 17)?,
            b"fixture-signal\r" => session.exit_signal_request(id,russh::Sig::TERM,false,"","")?,
            b"fixture-close\r" => {},
            _ => return Ok(()),
        }
        session.eof(id)?;
        session.close(id)
    }
    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }
}

#[::core::prelude::v1::test]
fn native_ssh_keyboard_interactive_custom_automatic_and_manual_authenticator() {
    let root = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = super::ui_test_support::offline_window(root.path());
    let rt = ui.update(|_, cx| TokioRuntime::handle(cx));
    for (auto,first_password) in [(false,false),(true,false),(true,true)] {
        let (tx, rx) = async_channel::unbounded();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut config = server::Config::default();
        config.auth_rejection_time = Duration::ZERO;
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        let mut seed = [0u8; 32];
        seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        config
            .keys
            .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed).into());
        let pin = config.keys[0].public_key().fingerprint(russh::keys::ssh_key::HashAlg::Sha256).to_string();
        let (release_password,hold_password)=async_channel::bounded(1);
        let server = rt.spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let ssh = server::run_stream(
                Arc::new(config),
                stream,
                ChallengeServer {
                    auto,
                    first_password,
                    trusted_ca: None,
                    release_password:Some(hold_password),
                    round: 0,
                    results: tx,
                },
            )
            .await
            .unwrap();
            let _ = ssh.await;
        });
        let host = Host {
            id: format!("mfa-{port}"),
            hostname: "127.0.0.1".into(),
            label: "MFA".into(),
            port: Some(port),
            username: "fixture".into(),
            auth_method: Some(HostAuthMethod::Password),
            password: Some("login-password".into()),
            totp: Some(HostTotpConfig {
                uri: TEST_SECRET.into(),
                auto_submit: Some(auto),
                prompt_pattern: Some("^My rotating token:$".into()),
                extras: Default::default(),
            }),
            ..Default::default()
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut p = vault.payload().clone();
                p.hosts.push(host.clone());
                vault.replace_payload(p).unwrap();
                s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
            })
        });
        let accept_once = connection_action(&mut ui, "common.continue");
        let show_logs = connection_action(&mut ui, "terminal.connection.showLogs");
        let hide_logs = connection_action(&mut ui, "terminal.connection.hideLogs");
        until(&mut ui, "first-use host key", |ui| ui.debug_bounds(accept_once).is_some());
        let terminal=ui.read(|cx|{
            let s=shell.read(cx);
            let id=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
            s.workspace_controller.sessions.get_session(&id).unwrap()
        });
        let (progress,lines)=ui.read(|cx|{
            let t=terminal.read(cx);
            check_fixture_binding(shell.read(cx), &t.session_id, &format!("mfa-{port}"), port, None);
            assert!(matches!(&t.active_prompt, Some(netcatty_terminal::TerminalPrompt::HostKeyVerify {
                hostname, port: p, key_type, fingerprint_sha256, previous_fingerprint: None, ..
            }) if hostname == "127.0.0.1" && *p == port && key_type == "ssh-ed25519" && fingerprint_sha256 == &pin));
            assert_ne!(t.status,netcatty_terminal::SessionStatus::Connected);
            assert!(t.connection_stage.is_some());
            assert!(t.is_awaiting_user_input);
            (t.connection_progress_pct,t.connection_logs.clone())
        });
        assert!(progress>0 && progress<100 && !lines.is_empty());
        click(&mut ui, show_logs);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_some());
        assert!(ui.debug_bounds("connection-log-row-0").is_some());
        click(&mut ui, hide_logs);
        assert!(ui.debug_bounds("terminal-connection-log-list").is_none());
        click(&mut ui, accept_once);
        until(&mut ui,"first progress track precedes the second",|ui|ui.debug_bounds("connection-second-segment-waiting").is_some());
        until(&mut ui,"second track fills while the server is still considering the password",|ui|ui.debug_bounds("connection-second-segment-filled").is_some());
        until(&mut ui,"visible width of the second progress track",|ui|ui.debug_bounds("connection-progress-second").is_some_and(|bounds|bounds.size.width>px(1.)));
        let (base, logs) = ui.read(|cx| {
            let session = terminal.read(cx);
            (session.connection_progress_pct, session.connection_logs.clone())
        });
        assert!(base < 95);
        until(&mut ui, "progress moves while the SSH server is still withholding the reply", |ui| {
            let Some(track) = ui.debug_bounds("connection-second-segment-filled") else { return false };
            let Some(fill) = ui.debug_bounds("connection-progress-second") else { return false };
            fill.size.width > track.size.width * ((f32::from(base) - 50.).max(0.) / 50.) + px(1.)
        });
        ui.read(|cx| {
            let session = terminal.read(cx);
            assert_eq!(session.connection_progress_pct, base);
            assert_eq!(session.connection_logs, logs);
            assert_ne!(session.status, netcatty_terminal::SessionStatus::Connected);
        });
        release_password.try_send(()).unwrap();
        if !auto {
            until(&mut ui, "secondary password dialog", |ui| {
                ui.debug_bounds("connection-action-Submit").is_some()
            });
            assert!(
                rx.try_recv().is_err(),
                "secondary password was sent without user input"
            );
            assert!(ui.debug_bounds("keyboard-interactive-fill-0").is_none());
            click(&mut ui, "connection-password-input");
            ui.simulate_input("secondary-only");
            click(&mut ui, "connection-action-Submit");
            until(&mut ui, "manual authenticator fill", |ui| {
                ui.debug_bounds("keyboard-interactive-fill-0").is_some()
            });
            assert!(rx.try_recv().unwrap());
            assert!(rx.try_recv().is_err());
            ui.read(|cx|{
                let session=&terminal;
                assert!(matches!(&session.read(cx).active_prompt,Some(netcatty_terminal::TerminalPrompt::KeyboardInteractive{instructions,..}) if instructions=="Use your approved authenticator to finish this login."));
                assert!(session.read(cx).connection_clock.remaining(Instant::now()).is_none());
            });
            click(&mut ui, "keyboard-interactive-fill-0");
        } else {
            until(
                &mut ui,
                "custom match submits, excluded SMS prompt remains",
                |ui| ui.debug_bounds("connection-action-Submit").is_some() && !rx.is_empty(),
            );
            assert!(rx.try_recv().unwrap());
            assert!(ui.debug_bounds("keyboard-interactive-fill-0").is_none());
            click(&mut ui, "connection-password-input");
            ui.simulate_input("from-message");
        }
        click(&mut ui, "connection-action-Submit");
        until(&mut ui, "final factor acknowledged", |_| !rx.is_empty());
        assert!(rx.try_recv().unwrap());
        until(&mut ui, "logged in", |ui| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        });
        ui.read(|cx|{
            let t=terminal.read(cx);
            assert_eq!(t.connection_progress_pct,100);
            assert!(t.connection_logs.iter().any(|line|line.contains("waiting for user input")));
            assert!(t.connection_logs.iter().any(|line|line.contains("user responded")));
            if auto {let expected=if first_password{"using saved password"}else{"using authenticator code"};assert!(t.connection_logs.iter().any(|line|line.contains(expected)));}
            assert!(t.connection_logs.len()>lines.len());
            assert!(t.connection_logs.starts_with(&lines));
            assert!(t.connection_logs.iter().all(|l|!l.contains("secondary-password")&&!l.contains("login-password")&&!l.contains(TEST_SECRET)));
        });
        let (request,line,code) = match (auto,first_password) {
            (false,_) => ("fixture-status\r","[session closed (code 17)]",Some(17)),
            (true,false) => ("fixture-signal\r","[session closed by remote signal]",None),
            (true,true) => ("fixture-close\r","[session closed by remote (no exit status)]",None),
        };
        ui.read(|cx|terminal.read(cx).sink.send_bytes(bytes::Bytes::from_static(request.as_bytes())));
        until(&mut ui, "server close type reaches the terminal and the saved transcript", |ui|{
            ui.debug_bounds("terminal-disconnected-notice").is_some() && ui.read(|cx|{
                let t=terminal.read(cx);
                t.status==netcatty_terminal::SessionStatus::Disconnected && t.exit_code==code
                    && t.connection_logs.iter().any(|l|l==line)
                    && t.screen_snapshot_text(100).contains(line)
                    && {
                        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
                        vault.snapshot().connection_logs.iter()
                            .any(|entry|entry.session_id.as_deref()==Some(&t.session_id)
                                && vault.load_connection_log_terminal_data(&entry.id).as_deref()
                                    .is_some_and(|s|s.contains(line)))
                    }
            })
        });
        ui.read(|cx| assert!(shell.read(cx).vault_runtime.as_ref().unwrap().payload().known_hosts.is_empty()));
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        server.abort();
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn native_ssh_choose_certificate_then_reopen_with_the_signed_key() {
    use netcatty_domain::models::{KeyCategory, KeySource, KeyType, SshKey};
    use russh::keys::ssh_key::{
        certificate::{Builder, CertType},
        private::Ed25519Keypair,
        Certificate, HashAlg, LineEnding, PrivateKey,
    };
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let rt = ui.update(|_, cx| TokioRuntime::handle(cx));
    let listener = rt
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = || {
        let mut seed = [0u8; 32];
        seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        PrivateKey::from(Ed25519Keypair::from_seed(&seed))
    };
    let ca = key();
    let identity = key();
    let now = chrono::Utc::now().timestamp() as u64;
    let mut builder = Builder::new(
        uuid::Uuid::new_v4().as_bytes().to_vec(),
        identity.public_key().clone(),
        now - 10,
        now + 600,
    )
    .unwrap();
    builder
        .valid_principal("fixture")
        .unwrap()
        .cert_type(CertType::User)
        .unwrap();
    let cert: Certificate = builder.sign(&ca).unwrap();
    let (tx, rx) = async_channel::unbounded();
    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    config.keys.push(key());
    let config = Arc::new(config);
    let fingerprint = ca.public_key().fingerprint(HashAlg::Sha256);
    let listener_task = rt.spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let cfg = config.clone();
            let results = tx.clone();
            let ca = fingerprint;
            tokio::spawn(async move {
                if let Ok(server) = server::run_stream(
                    cfg,
                    stream,
                    ChallengeServer {
                        auto: false,
                        release_password:None,
                        first_password:false,
                trusted_ca: Some(ca),
                        round: 0,
                        results,
                    },
                )
                .await
                {
                    let _ = server.await;
                }
            });
        }
    });
    let host = Host {
        id: "signed-login".into(),
        label: "Signed test".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "fixture".into(),
        auth_method: Some(HostAuthMethod::Password),
        auth_policy_version: Some(1),
        ..Default::default()
    };
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut p = vault.payload().clone();
            p.keys.push(SshKey {
                id: "signed-key".into(),
                label: "CA-signed".into(),
                key_type: KeyType::Ed25519,
                key_size: None,
                private_key: identity.to_openssh(LineEnding::LF).unwrap().to_string(),
                public_key: None,
                certificate: Some(cert.to_openssh().unwrap()),
                passphrase: None,
                save_passphrase: None,
                source: KeySource::Generated,
                category: KeyCategory::Certificate,
                created: 0,
                file_path: None,
                order: None,
                extras: Default::default(),
            });
            p.hosts.push(host.clone());
            vault.replace_payload(p).unwrap();
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            s.handle_vault_action(VaultAction::ActivateHost(host.id.clone()), w, cx);
        })
    });
    let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    until(&mut ui, "host key", |ui| ui.debug_bounds(add).is_some());
    click(&mut ui, add);
    until(&mut ui, "credential chooser", |ui| {
        ui.debug_bounds("connection-auth-key-method").is_some()
    });
    click(&mut ui, "connection-auth-key-method");
    click(&mut ui, "connection-auth-key-menu");
    click(&mut ui, "connection-auth-key-signed-key");
    click(&mut ui, "connection-auth-save-menu");
    click(&mut ui, "connection-auth-continue-save");
    let ready = |ui: &mut VisualTestContext| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            s.workspace_controller
                .focused_session_id(&s.active_tab_id, cx)
                .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                .is_some_and(|t| t.read(cx).status == netcatty_terminal::SessionStatus::Connected)
        })
    };
    until(
        &mut ui,
        "validated signed certificate on first login",
        ready,
    );
    assert!(rx.try_recv().unwrap());
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            let host = s
                .vault_runtime
                .as_ref()
                .unwrap()
                .find_domain_host("signed-login")
                .unwrap();
            assert_eq!(host.auth_method, Some(HostAuthMethod::Certificate));
            assert_eq!(host.identity_file_id.as_deref(), Some("signed-key"));
            s.close_tab(&s.active_tab_id.clone(), cx);
            s.handle_vault_action(VaultAction::ActivateHost("signed-login".into()), w, cx);
        })
    });
    until(&mut ui, "new session uses saved certificate", ready);
    assert!(rx.try_recv().unwrap());
    let (tab,session)=ui.update(|_,cx|shell.update(cx,|s,cx|{
        s.settings_runtime.as_mut().unwrap().update_settings(|settings|settings.terminal_settings.auto_close_on_exit=true).unwrap();
        let id=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
        (s.active_tab_id.clone(),s.workspace_controller.sessions.get_session(&id).unwrap())
    }));
    ui.read(|cx|session.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"fixture-idle\r")));
    until(&mut ui,"administrative idle logout with status zero retains the tab",|ui| {
        ui.debug_bounds("terminal-disconnected-notice").is_some() && ui.read(|cx|{
            let s=session.read(cx);
            s.exit_code==Some(0) && s.screen_snapshot_text(100).contains("auto-logout")
                && s.screen_snapshot_text(100).contains("[session closed (code 0)]")
                && shell.read(cx).tabs.iter().any(|t|t.id==tab)
        })
    });
    click(&mut ui,"terminal-disconnected-notice");
    ui.simulate_keystrokes("enter");
    until(&mut ui, "manual recovery from idle logout", ready);
    ui.read(|cx|session.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"fixture-success\r")));
    until(&mut ui,"explicit clean exit closes the same remote tab",|ui|ui.read(|cx|shell.read(cx).tabs.iter().all(|t|t.id!=tab)));
    listener_task.abort();
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_server_disconnecting_during_a_challenge_retires_the_form_and_retry_starts_fresh() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = super::ui_test_support::offline_window(profile.path());
    let rt = ui.read(TokioRuntime::handle);
    let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1",0))).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut config=server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial=Some(Duration::ZERO);
    let mut key=[0;32];
    key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    config.keys.push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&key).into());
    let pin = config.keys[0].public_key().fingerprint(russh::keys::ssh_key::HashAlg::Sha256).to_string();
    let config=Arc::new(config);
    let (handles,servers)=async_channel::unbounded();
    let (results,answers)=async_channel::unbounded();
    let service=rt.spawn(async move {
        while let Ok((stream,_))=listener.accept().await {
            let config=config.clone();
            let results=results.clone();
            let handles=handles.clone();
            tokio::spawn(async move {
                let session=server::run_stream(config,stream,ChallengeServer {
                    auto:false, first_password:false,trusted_ca:None,round:0,results,release_password:None,
                }).await.unwrap();
                handles.send(session.handle()).await.unwrap();
                let _=session.await;
            });
        }
    });
    let host=Host{id:"challenge-expiry".into(),hostname:"127.0.0.1".into(),port:Some(port),
        label:"Challenge expiry".into(),username:"fixture".into(),password:Some("login-password".into()),
        auth_method:Some(HostAuthMethod::Password), ..Default::default()};
    let session=ui.update(|w,cx|shell.update(cx,|s,cx|{
        s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host),"");
        s.handle_vault_action(VaultAction::ActivateHost(host.id),w,cx);
        let id=s.workspace_controller.focused_session_id(&s.active_tab_id,cx).unwrap();
        s.workspace_controller.sessions.get_session(&id).unwrap()
    }));
    let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    until(&mut ui,"first-use host key",|ui|ui.debug_bounds(add).is_some());
    ui.read(|cx| {
        let t = session.read(cx);
        check_fixture_binding(shell.read(cx), &t.session_id, "challenge-expiry", port, None);
        assert!(matches!(&t.active_prompt, Some(netcatty_terminal::TerminalPrompt::HostKeyVerify {
            hostname, port: p, key_type, fingerprint_sha256, previous_fingerprint: None, ..
        }) if hostname == "127.0.0.1" && *p == port && key_type == "ssh-ed25519" && fingerprint_sha256 == &pin));
    });
    click(&mut ui, add);
    until(&mut ui,"server's interactive prompt",|ui|ui.debug_bounds("connection-action-Submit").is_some());
    click(&mut ui,"connection-password-input");
    ui.simulate_input("unfinished fixture answer");
    let reason="Fixture challenge expired before confirmation";
    rt.block_on(servers.try_recv().unwrap().disconnect(russh::Disconnect::ByApplication,format!("\x1b[31m{reason}\x1b[0m"),"en".into())).unwrap();
    until(&mut ui,"remote disconnect dismisses challenge",|ui|{
        ui.debug_bounds("connection-action-Reconnect").is_some() && ui.read(|cx|{
            let terminal=session.read(cx);
            terminal.active_prompt.is_none() && !terminal.is_awaiting_user_input
                && terminal.last_error.as_ref().is_some_and(|e|e.contains(reason))
        })
    });
    assert!(ui.debug_bounds("connection-password-input").is_none());
    assert!(ui.read(|cx|session.read(cx).screen_snapshot_text(100).contains("[Failed to start SSH:")));
    until(&mut ui,"failed login history includes the real diagnostic",|ui|ui.read(|cx|{
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
        vault.snapshot().connection_logs.iter()
            .any(|log|vault.load_connection_log_terminal_data(&log.id).as_deref()
                .is_some_and(|text|text.contains(reason)&&text.contains("Failed to start SSH")))
    }));
    let show_logs = connection_action(&mut ui, "terminal.connection.showLogs");
    click(&mut ui, show_logs);
    assert!(ui.debug_bounds("connection-log-error").is_some());
    assert!(ui.read(|cx|session.read(cx).connection_logs.iter().all(|s|
        !s.contains("unfinished fixture answer") && !s.contains("[31m") && !s.contains("[0m")
    )));
    until(&mut ui, "fixture host key saved before retry", |ui| ui.read(|cx| {
        !shell.read(cx).vault_runtime.as_ref().unwrap().payload().known_hosts.is_empty()
    }));
    ui.read(|cx| check_fixture_binding(shell.read(cx), &session.read(cx).session_id, "challenge-expiry", port, Some(&pin)));
    click(&mut ui,"connection-action-Reconnect");
    until(&mut ui,"fresh prompt after manual retry",|ui|ui.debug_bounds("connection-action-Submit").is_some());
    ui.read(|cx|{
        let terminal=session.read(cx);
        check_fixture_binding(shell.read(cx), &terminal.session_id, "challenge-expiry", port, Some(&pin));
        assert!(terminal.last_error.is_none() && terminal.exit_code.is_none());
        let reconnecting = netcatty_ui::i18n::Messages::current(cx).text("terminal.progress.reconnecting");
        let divider = terminal.connection_logs.iter().rposition(|line| line == reconnecting)
            .expect("missing localized reconnect divider");
        assert!(terminal.connection_logs[..divider].iter().any(|l|l.contains(reason)));
        assert!(terminal.connection_logs[divider..].iter().all(|l|!l.contains(reason)));
    });
    assert!(ui.debug_bounds("terminal-connection-log-list").is_some());
    assert!(answers.is_empty());
    click(&mut ui, "connection-password-input");
    ui.simulate_input("secondary-only");
    click(&mut ui, "connection-action-Submit");
    until(&mut ui, "new challenge receives the freshly typed answer", |_| {
        let Ok(accepted) = answers.try_recv() else { return false; };
        assert!(accepted, "the retry must submit only the newly entered response");
        true
    });
    ui.update(|_,cx|shell.update(cx,|s,cx|s.close_tab(&s.active_tab_id.clone(),cx)));
    service.abort();
    app.quit();
}
