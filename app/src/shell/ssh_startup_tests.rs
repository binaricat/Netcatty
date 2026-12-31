//! A real SSH PTY records inputs to check the order and boundaries of startup writes.
use super::ui_test_support::{click, connection_action, window};
use super::*;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{Host, HostAuthMethod, MultiLineRunMode};
use russh::{server, Channel, ChannelId, Pty};
use std::time::{Duration, Instant};

struct Recorder {
    writes: async_channel::Sender<Vec<u8>>,
    ready: Option<async_channel::Sender<(ChannelId, server::Handle)>>,
    environment: Option<async_channel::Sender<(String, String)>>,
    bracketed: bool,
    end_on_first: bool,
}

pub(super) fn recorder_config() -> Arc<server::Config> {
    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let mut seed = [0; 32];
    seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    config.keys.push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed).into());
    Arc::new(config)
}

impl server::Handler for Recorder {
    type Error = russh::Error;
    async fn auth_password(&mut self, _: &str, pw: &str) -> Result<server::Auth, Self::Error> {
        Ok(if pw == "fixture-password" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }
    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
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
    async fn env_request(
        &mut self,
        id: ChannelId,
        name: &str,
        value: &str,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some(environment) = &self.environment {
            let _ = environment.try_send((name.to_owned(), value.to_owned()));
        }
        s.channel_success(id)
    }
    async fn shell_request(
        &mut self,
        id: ChannelId,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)?;
        if let Some(ready) = &self.ready {
            let _ = ready.try_send((id, s.handle()));
        }
        let ready = if self.bracketed {
            &b"\x1b[?2004hRECORDER_READY\r\n"[..]
        } else {
            &b"RECORDER_READY\r\n"[..]
        };
        s.data(id, bytes::Bytes::from_static(ready))
    }
    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let _ = self.writes.try_send(data.to_vec());
        if self.end_on_first {
            s.exit_status_request(id, 17)?;
            s.close(id)?;
        }
        Ok(())
    }
}

pub(super) fn record_cold_shell(ui: &mut VisualTestContext, socket: std::net::TcpStream) -> async_channel::Receiver<Vec<u8>> {
    socket.set_nonblocking(true).unwrap();
    let (writes, received) = async_channel::unbounded();
    let (ready, started) = async_channel::bounded(1);
    ui.read(TokioRuntime::handle).spawn(async move {
        let socket = tokio::net::TcpStream::from_std(socket).unwrap();
        let peer = server::run_stream(recorder_config(), socket, Recorder {
            writes, ready: Some(ready), environment: None, bracketed: false, end_on_first: false,
        }).await.unwrap();
        let _ = peer.await;
    });
    wait(ui, "cold SSH shell", |_| started.try_recv().is_ok());
    received
}

fn wait(
    ui: &mut VisualTestContext,
    name: &str,
    mut condition: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(12);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if condition(ui) {
            return;
        }
        assert!(Instant::now() < end, "{name}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[::core::prelude::v1::test]
fn native_ssh_zmodem_download_keeps_the_original_interactive_channel() {
    use super::ui_test_support::zmodem::FileSender;
    use netcatty_terminal::SessionStatus;
    use std::{
        collections::VecDeque,
        io::{self, Read, Write},
    };

    struct ChannelWire {
        runtime: tokio::runtime::Handle,
        channel: ChannelId,
        server: server::Handle,
        received: async_channel::Receiver<Vec<u8>>,
        pending: VecDeque<u8>,
    }
    impl Read for ChannelWire {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if self.pending.is_empty() {
                let data = self
                    .runtime
                    .block_on(async {
                        tokio::time::timeout(Duration::from_secs(6), self.received.recv()).await
                    })
                    .map_err(|_| io::Error::other("SSH shell did not respond"))?
                    .map_err(io::Error::other)?;
                self.pending.extend(data);
            }
            let len = output.len().min(self.pending.len());
            for (target, byte) in output[..len].iter_mut().zip(self.pending.drain(..len)) {
                *target = byte;
            }
            Ok(len)
        }
    }
    impl Write for ChannelWire {
        fn write(&mut self, input: &[u8]) -> io::Result<usize> {
            self.runtime
                .block_on(
                    self.server
                        .data(self.channel, bytes::Bytes::copy_from_slice(input)),
                )
                .map_err(|_| io::Error::other("SSH shell closed"))?;
            Ok(input.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let profile = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let runtime = ui.read(TokioRuntime::handle);
    let (writes, received) = async_channel::unbounded();
    let (ready, ready_rx) = async_channel::bounded(2);
    let server = runtime.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        drop(listener);
        let peer = server::run_stream(
            recorder_config(),
            socket,
            Recorder {
                writes,
                ready: Some(ready),
                environment: None,
                bracketed: false,
                end_on_first: false,
            },
        )
        .await
        .unwrap();
        let _ = peer.await;
    });
    let (finished, finished_rx) = std::sync::mpsc::channel();
    let bytes: Vec<u8> = (0..7137).map(|index| (index % 256) as u8).collect();
    let body = bytes.clone();
    let before = b"ssh-before-zmodem";
    let after = b"ssh-after-zmodem";
    let peer = std::thread::spawn(move || {
        let (channel, handle) = ready_rx.recv_blocking().unwrap();
        let mut wire = ChannelWire {
            runtime,
            channel,
            server: handle,
            received,
            pending: VecDeque::new(),
        };
        let mut input = [0; b"ssh-before-zmodem".len()];
        wire.read_exact(&mut input).unwrap();
        assert_eq!(&input, before);
        let mut sender = FileSender::new(wire);
        assert_eq!(sender.send_file(b"ssh-received.bin", &body, None), None);
        let mut wire = sender.finish();
        assert_eq!(wire.channel, channel);
        let mut input = [0; b"ssh-after-zmodem".len()];
        wire.read_exact(&mut input).unwrap();
        assert_eq!(&input, after);
        assert!(ready_rx.is_empty());
        finished.send(()).unwrap();
    });

    let terminal = ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|settings| {
                    settings.terminal_settings.verify_host_keys = false;
                })
                .unwrap();
            let host = Host {
                id: "ssh-file-sender".into(),
                label: "SSH file sender".into(),
                hostname: "127.0.0.1".into(),
                port: Some(port),
                username: "fixture".into(),
                auth_method: Some(HostAuthMethod::Password),
                save_password: Some(true),
                ..Host::default()
            };
            shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            shell
                .vault_runtime
                .as_mut()
                .unwrap()
                .save_host_form_with_password(host.clone(), Some("fixture-password".into()))
                .unwrap();
            shell.handle_vault_action(VaultAction::ActivateHost(host.id), window, cx);
            let id = shell
                .workspace_controller
                .focused_session_id(&shell.active_tab_id, cx)
                .unwrap();
            shell
                .workspace_controller
                .sessions
                .get_session(&id)
                .unwrap()
        })
    });
    wait(&mut ui, "real SSH shell accepted", |ui| {
        ui.read(|cx| {
            let terminal = terminal.read(cx);
            terminal.status == SessionStatus::Connected
                && terminal
                    .screen_snapshot_text(100)
                    .contains("RECORDER_READY")
        })
    });
    click(&mut ui, "terminal-file-drop-target");
    ui.simulate_input(std::str::from_utf8(before).unwrap());
    wait(
        &mut ui,
        "SSH sender opens the native download prompt",
        |_| app.did_prompt_for_paths(),
    );
    app.simulate_path_prompt_response(|_| Some(vec![destination.path().to_path_buf()]));
    let file = destination.path().join("ssh-received.bin");
    wait(&mut ui, "SSH downloads the complete file", |ui| {
        file.is_file() && ui.read(|cx| terminal.read(cx).file_upload.is_none())
    });
    assert_eq!(std::fs::read(file).unwrap(), bytes);
    click(&mut ui, "terminal-file-drop-target");
    ui.simulate_input(std::str::from_utf8(after).unwrap());
    wait(
        &mut ui,
        "the original SSH shell receives the next input",
        |_| finished_rx.try_recv().is_ok(),
    );
    peer.join().unwrap();
    server.abort();
    app.quit();
}

#[::core::prelude::v1::test]
fn edited_host_and_group_environment_reaches_the_real_ssh_channel() {
    use super::ui_test_support::scroll_click;
    use netcatty_domain::models::{EnvVar, GroupConfig};
    use netcatty_terminal::SessionStatus;

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let profile = tempfile::tempdir().unwrap();
    let mut settings = SettingsRuntime::open_in_dir(profile.path().into()).unwrap();
    settings.update_settings(|s| s.terminal_settings.verify_host_keys = false).unwrap();
    let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
    let initial = vec![EnvVar { name: "LC_NETCATTY".into(), value: "old".into() }];
    let mut payload = vault.payload().clone();
    payload.custom_groups.push("Lab".into());
    payload.group_configs.push(GroupConfig {
        path: "Lab".into(),
        environment_variables: Some(initial.clone()),
        ..GroupConfig::default()
    });
    for (id, variables) in [("override", Some(initial)), ("inherited", None)] {
        payload.hosts.push(Host {
            id: id.into(),
            label: id.into(),
            hostname: "127.0.0.1".into(),
            protocol: Some(netcatty_domain::models::HostProtocol::default()),
            port: Some(port),
            group: Some("Lab".into()),
            username: id.into(),
            auth_method: Some(HostAuthMethod::Password),
            password: Some("fixture-password".into()),
            environment_variables: variables,
            ..Host::default()
        });
    }
    vault.replace_payload(payload).unwrap();

    let (app, shell, mut ui) = window(profile.path());
    // The window has its own in-memory keyring, separate from the disk fixture.
    ui.read(|cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
        for id in ["override", "inherited"] {
            vault.store_secret(&format!("host:password:{id}"), "fixture-password").unwrap();
        }
    });
    let rt = ui.read(TokioRuntime::handle);
    let (writes, _) = async_channel::unbounded();
    let (env_tx, env_rx) = async_channel::unbounded();
    let mut config = recorder_config();
    // The default russh banner opts into single-channel compatibility and suppresses env requests.
    Arc::get_mut(&mut config).unwrap().server_id =
        russh::SshId::Standard("SSH-2.0-NetcattyEnvFixture".into());
    let server = rt.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((stream, _)) = listener.accept().await {
            let peer = server::run_stream(config.clone(), stream, Recorder {
                writes: writes.clone(),
                ready: None,
                environment: Some(env_tx.clone()),
                bracketed: false,
                end_on_first: false,
            }).await.unwrap();
            tokio::spawn(async move { let _ = peer.await; });
        }
    });

    for (group, id, value, trigger, save) in [
        (true, "inherited", " from group ", "group-aside-env", "group-details-save-btn"),
        (false, "override", " from host ", "host-aside-open-env", "host-aside-save-footer"),
    ] {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                if group {
                    s.open_group_form("Lab", w, cx);
                } else {
                    s.edit_host_from_overlay(id, w, cx);
                }
            });
            w.render_frame(cx);
        });
        scroll_click(&mut ui, trigger);
        ui.update(|w, cx| UiInputRegistry::focus("host-aside.sub.env_row.0.value", w, cx));
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.simulate_input(value);
        click(&mut ui, "host-env-save");
        click(&mut ui, save);

        let session = ui.update(|w, cx| shell.update(cx, |s, cx| {
            let host = s.resolved_session_host("", id).unwrap();
            assert_eq!(host.port, Some(port), "{id}");
            assert_eq!(host.environment_variables.as_ref().unwrap()[0].value, value, "{id}");
            s.handle_vault_action(VaultAction::ActivateHost(id.to_owned()), w, cx);
            let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
            s.workspace_controller.sessions.get_session(&sid).unwrap()
        }));
        let deadline = Instant::now() + Duration::from_secs(12);
        wait(&mut ui, &format!("{id} SSH shell after saving its environment"), |ui| ui.read(|cx| {
            let session = session.read(cx);
            assert!(session.status != SessionStatus::Error && Instant::now() < deadline,
                "{id} SSH state {:?}, stage {:?}, detail {:?}, logs {:?}",
                session.status, session.connection_stage, session.connection_detail, session.connection_logs);
            session.status == SessionStatus::Connected
        }));
        let mut received = None;
        wait(&mut ui, "edited variable received through an SSH env request", |_| {
            while let Ok((key, value)) = env_rx.try_recv() {
                if key == "LC_NETCATTY" {
                    received = Some(value);
                    return true;
                }
            }
            false
        });
        assert_eq!(received.as_deref(), Some(value), "{id}");
    }
    server.abort();
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_network_loss_reopens_the_shell_without_replaying_startup() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (connections, sockets) = async_channel::unbounded();
    let (writes, received) = async_channel::unbounded();
    let task = rt.spawn(async move {
        let config = recorder_config();
        for connection in 1..=9 {
            let (stream, _) = listener.accept().await.unwrap();
            // After automatic recovery, reject five consecutive SSH handshakes.
            if (3..=7).contains(&connection) {
                continue;
            }
            let socket = stream.into_std().unwrap();
            connections.send(socket.try_clone().unwrap()).await.unwrap();
            let peer = server::run_stream(config.clone(), tokio::net::TcpStream::from_std(socket).unwrap(), Recorder {
                writes: writes.clone(), ready: None, environment: None, bracketed: false, end_on_first: false,
            }).await.unwrap();
            let _ = peer.await;
        }
    });
    let host = Host {
        id: "retry-recorder".into(), label: "Retry recorder".into(),
        hostname: "127.0.0.1".into(), port: Some(port), username: "fixture".into(),
        password: Some("fixture-password".into()), auth_method: Some(HostAuthMethod::Password),
        startup_command: Some("initial".into()), ..Default::default()
    };
    let session = ui.update(|w, cx| shell.update(cx, |s, cx| {
        s.settings_runtime.as_mut().unwrap().update_settings(|settings| {
            settings.terminal_settings.startup_command_delay_ms = 0;
            settings.terminal_settings.verify_host_keys = false;
        }).unwrap();
        s.vault_runtime.as_mut().unwrap().upsert_host(host.clone()).unwrap();
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
        let id = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        s.workspace_controller.sessions.get_session(&id).unwrap()
    }));
    let expect = |ui: &mut VisualTestContext, expected: &[u8]| {
        let mut data = Vec::new();
        wait(ui, "recorder input", |ui| {
            ui.cx.background_executor.advance_clock(Duration::from_millis(20));
            while let Ok(bytes) = received.try_recv() { data.extend(bytes); }
            data.len() >= expected.len()
        });
        assert_eq!(data, expected);
    };
    expect(&mut ui, b"initial\r");
    sockets.try_recv().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
    wait(&mut ui, "retry scheduled", |ui| ui.read(|cx| session.read(cx).auto_reconnect_notice.is_some()));
    ui.cx.background_executor.advance_clock(Duration::from_secs(4));
    ui.run_until_parked();
    assert!(sockets.is_empty());
    ui.cx.background_executor.advance_clock(Duration::from_secs(1));
    wait(&mut ui, "replacement shell", |ui| !sockets.is_empty() && ui.read(|cx| {
        let state = session.read(cx);
        state.status == netcatty_terminal::SessionStatus::Connected && state.auto_reconnect_notice.is_none()
    }));
    ui.cx.background_executor.advance_clock(Duration::from_secs(1));
    ui.run_until_parked();
    ui.read(|cx| session.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"after\r")));
    expect(&mut ui, b"after\r");

    sockets.try_recv().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
    for attempt in 1..=5 {
        wait(&mut ui, "next scheduled retry", |ui| ui.read(|cx| {
            session.read(cx).auto_reconnect_notice.is_some()
        }));
        ui.cx.background_executor.advance_clock(Duration::from_secs(5));
        ui.run_until_parked();
        assert!(sockets.is_empty(), "unexpected recovery on attempt {attempt}");
    }
    wait(&mut ui, "retry budget exhausted", |ui| ui.read(|cx| {
        let state = session.read(cx);
        state.auto_reconnect_notice.is_none() && state.can_reconnect_on_enter()
    }));
    ui.cx.background_executor.advance_clock(Duration::from_secs(10));
    ui.run_until_parked();
    click(&mut ui, "terminal-disconnected-notice");
    ui.simulate_keystrokes("enter");
    expect(&mut ui, b"initial\r");

    sockets.try_recv().unwrap().shutdown(std::net::Shutdown::Both).unwrap();
    wait(&mut ui, "retry pending", |ui| ui.read(|cx| session.read(cx).auto_reconnect_notice.is_some()));
    click(&mut ui, "terminal-disconnected-notice");
    ui.simulate_keystrokes("enter");
    expect(&mut ui, b"initial\r");
    ui.cx.background_executor.advance_clock(Duration::from_secs(6));
    ui.run_until_parked();
    ui.read(|cx| session.read(cx).sink.send_bytes(bytes::Bytes::from_static(b"still here\r")));
    expect(&mut ui, b"still here\r");
    app.quit();
    task.abort();
}

#[::core::prelude::v1::test]
fn native_ssh_startup_uses_real_pty_paste_boundaries_per_line_timers_and_cancellation() {
    const RAW: &str = "  first  \r\n\r\n \t\nsecond\r\n";
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    for (index, (line_delay, bracketed, allow_brackets, stop)) in [
        (false, true, true, false),
        (false, false, true, false),
        (false, true, false, false),
        (true, true, true, false),
        (true, true, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let delay = if index == 1 {175} else {600};
        let (writes, received) = async_channel::unbounded();
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let cfg = recorder_config();
        let task = rt.spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let conn = server::run_stream(
                cfg,
                stream,
                Recorder {
                    writes,
                    ready: None,
                    environment: None,
                    bracketed,
                    end_on_first: stop,
                },
            )
            .await
            .unwrap();
            let _ = conn.await;
        });
        let host = Host {
            id: format!("startup-{index}"),
            label: "SSH startup recorder".into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            username: "fixture".into(),
            password: Some("fixture-password".into()),
            auth_method: Some(HostAuthMethod::Password),
            startup_command: Some(RAW.into()),
            startup_command_run_mode: Some(if line_delay {
                MultiLineRunMode::LineDelay
            } else {
                MultiLineRunMode::Paste
            }),
            ..Default::default()
        };
        let session = ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let settings = s.settings_runtime.as_mut().unwrap();
                settings
                    .update_settings(|app| {
                        app.terminal_settings.startup_command_delay_ms = delay;
                        app.terminal_settings.disable_bracketed_paste = !allow_brackets;
                    })
                    .unwrap();
                netcatty_terminal::input::PastePreferences::from(
                    &settings.settings().terminal_settings,
                )
                .publish(cx);
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .upsert_host(host.clone())
                    .unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
                let id = s
                    .workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .unwrap();
                s.workspace_controller.sessions.get_session(&id).unwrap()
            })
        });
        let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        wait(&mut ui, "host key", |ui| ui.debug_bounds(add).is_some());
        click(&mut ui, add);
        wait(&mut ui, "authenticated terminal status", |ui| ui.read(|cx| {
            let state = session.read(cx);
            assert!(!matches!(state.status, netcatty_terminal::SessionStatus::Error | netcatty_terminal::SessionStatus::Disconnected), "case {index} {:?}: {:?}", state.status, state.connection_logs);
            state.status == netcatty_terminal::SessionStatus::Connected
        }));
        wait(&mut ui, &format!("case {index}: server banner received"), |ui|
            ui.read(|cx|session.read(cx).screen_snapshot_text(100).contains("RECORDER_READY")));
        let advance = |ui: &mut VisualTestContext, ms| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(ms));
            ui.run_until_parked();
        };
        advance(&mut ui, u64::from(delay) - 1);
        assert!(
            received.is_empty(),
            "first write before delay in case {index}"
        );
        advance(&mut ui, 1);
        let mut first = None;
        wait(&mut ui, "first startup data", |_| {
            first = received.try_recv().ok();
            first.is_some()
        });
        let history = |ui: &mut VisualTestContext| ui.read(|cx| {
            let sid = &session.read(cx).session_id;
            let records = &shell.read(cx).vault_runtime.as_ref().unwrap().snapshot().shell_history;
            records.iter().filter(|r| &r.session_id == sid).map(|r| r.command.clone()).collect::<Vec<_>>()
        });
        wait(&mut ui, "first confirmed write enters command history", |ui| history(ui).iter().any(|c|c=="first"));
        if !line_delay {
            let expected = if bracketed && allow_brackets {
                "\x1b[200~  first  \n\n \t\nsecond\n\x1b[201~\r"
            } else {
                "  first  \n\n \t\nsecond\n\r"
            };
            assert_eq!(first.unwrap(), expected.as_bytes());
        } else {
            assert_eq!(first.unwrap(), b"  first  \r");
            if stop {
                wait(&mut ui, "remote exits before the second line", |ui| {
                    ui.read(|cx| session.read(cx).exit_code == Some(17))
                });
                advance(&mut ui, 1200);
            } else {
                advance(&mut ui, u64::from(delay) - 1);
                assert!(received.is_empty());
                advance(&mut ui, 1);
                wait(&mut ui, "second nonblank line", |_| {
                    received.try_recv().is_ok_and(|s| {
                        assert_eq!(s, b"second\r");
                        true
                    })
                });
            }
        }
        assert!(received.is_empty());
        if stop {
            assert_eq!(history(&mut ui), ["first"]);
        } else {
            wait(&mut ui, "confirmed startup instructions recorded separately", |ui| {
                let rows = history(ui);
                rows.len() == 2 && rows.iter().any(|c| c == "second")
            });
        }
        ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        task.abort();
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_editor_input_compatibility_splits_real_channel_data_until_reconnect() {
    use super::ui_test_support::scroll_click;
    use bytes::Bytes;
    use gpui_kit::{ClipboardItem, EntityInputHandler};
    use netcatty_terminal::SessionStatus as Status;

    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (writes, received) = async_channel::unbounded();
    let (ready, channel) = async_channel::unbounded();
    let config = recorder_config();
    let server = rt.spawn(async move {
        for _ in 0..2 {
            let (stream, _) = listener.accept().await.unwrap();
            let peer = server::run_stream(config.clone(), stream, Recorder {
                writes: writes.clone(),
                ready: Some(ready.clone()),
                environment: None,
                bracketed: false,
                end_on_first: false,
            }).await.unwrap();
            tokio::spawn(async move { let _ = peer.await; });
        }
    });

    let host = Host {
        id: "ssh-text".into(),
        label: "SSH text input".into(),
        hostname: "127.0.0.1".into(),
        username: "fixture".into(),
        port: Some(port),
        auth_method: Some(HostAuthMethod::Password),
        password: Some("fixture-password".into()),
        ..Host::default()
    };
    let session = ui.update(|w, cx| shell.update(cx, |s, cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        vault.upsert_host(host.clone()).unwrap();
        assert_eq!(vault.find_domain_host(&host.id).unwrap().ssh_input_compatibility, None);
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        s.handle_vault_action(VaultAction::ActivateHost(host.id.clone()), w, cx);
        let sid = s.workspace_controller.focused_session_id(&s.active_tab_id, cx).unwrap();
        s.workspace_controller.sessions.get_session(&sid).unwrap()
    }));
    let add = connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    wait(&mut ui, "SSH host key", |ui| ui.debug_bounds(add).is_some());
    click(&mut ui, add);

    let connected = |ui: &mut VisualTestContext| {
        let mut endpoint = None;
        wait(ui, "SSH shell is connected", |ui| {
            if endpoint.is_none() {
                endpoint = channel.try_recv().ok();
            }
            endpoint.is_some() && ui.read(|cx| session.read(cx).status == Status::Connected)
        });
        endpoint.unwrap()
    };
    let (peer_id, peer) = connected(&mut ui);
    let paste = |ui: &mut VisualTestContext, text: &str| {
        ui.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
        let point = ui.debug_bounds("terminal-file-drop-target").unwrap().center();
        ui.simulate_mouse_down(point, MouseButton::Middle, Default::default());
        ui.simulate_mouse_up(point, MouseButton::Middle, Default::default());
    };
    let chunks = |ui: &mut VisualTestContext, expected: &[&[u8]]| {
        let size: usize = expected.iter().map(|chunk| chunk.len()).sum();
        let mut total = 0;
        let mut actual = Vec::new();
        wait(ui, "complete SSH channel input", |_| {
            while let Ok(next) = received.try_recv() {
                total += next.len();
                actual.push(next);
            }
            total >= size
        });
        assert_eq!(actual.iter().map(Vec::as_slice).collect::<Vec<_>>(), expected);
    };
    const TEXT: &str = "中A🙂";
    let split = ["中".as_bytes(), b"A", "🙂".as_bytes()];
    paste(&mut ui, TEXT);
    chunks(&mut ui, &split);
    paste(&mut ui, &"中".repeat(32));
    chunks(&mut ui, &["中".as_bytes(); 32]);
    let long_paste = "中".repeat(33);
    paste(&mut ui, &long_paste);
    chunks(&mut ui, &[long_paste.as_bytes()]);
    let with_controls = "A\u{009f}B";
    paste(&mut ui, with_controls);
    chunks(&mut ui, &[with_controls.as_bytes()]);
    let ime = "中".repeat(520);
    ui.update(|w, cx| {
        let s = shell.read(cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap().read(cx);
        let view = workspace.panes[&workspace.focused_session_id].clone();
        view.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "中", Some(1..1), w, cx);
            view.replace_text_in_range(None, &ime, w, cx);
        });
    });
    chunks(&mut ui, &["中".as_bytes(); 520]);
    rt.block_on(peer.data(peer_id, Bytes::from_static(b"\x1b[?2004hBRACKET_ON\r\n"))).unwrap();
    wait(&mut ui, "server enabled bracketed paste", |ui|
        ui.read(|cx| session.read(cx).screen_snapshot_text(80).contains("BRACKET_ON")));
    paste(&mut ui, TEXT);
    chunks(&mut ui, &["\x1b[200~中A🙂\x1b[201~".as_bytes()]);
    rt.block_on(peer.data(peer_id, Bytes::from_static(b"\x1b[?2004lBRACKET_OFF\r\n"))).unwrap();
    wait(&mut ui, "server disabled bracketed paste", |ui|
        ui.read(|cx| session.read(cx).screen_snapshot_text(80).contains("BRACKET_OFF")));

    ui.update(|w, cx| shell.update(cx, |s, cx| s.edit_host_from_overlay(&host.id, w, cx)));
    scroll_click(&mut ui, "host-ssh-input-compatibility");
    click(&mut ui, "host-aside-save-footer");
    assert_eq!(ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().reopen()
        .unwrap().find_domain_host(&host.id).unwrap().ssh_input_compatibility), Some(false));
    paste(&mut ui, TEXT);
    chunks(&mut ui, &split);
    ui.update(|_, cx| shell.update(cx, |s, cx| {
        let id = session.read(cx).session_id.clone();
        s.workspace_controller.sessions.disconnect_session(&id, cx);
        assert!(s.reconnect_terminal_session(&id, cx));
    }));
    connected(&mut ui);
    paste(&mut ui, TEXT);
    chunks(&mut ui, &[TEXT.as_bytes()]);
    server.abort();
    app.quit();
}

#[::core::prelude::v1::test]
fn startup_delay_field_writes_valid_numbers_and_preserves_the_previous_setting() {
    use super::ui_test_support::scroll_click;
    let frames = |ui: &mut VisualTestContext| {
        ui.run_until_parked();
        ui.update(|w,cx| w.render_frame(cx));
        ui.run_until_parked();
    };
    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(profile.path());
    let handle = main.update(|w,cx| shell.update(cx, |s,cx| {
        s.open_settings(w,cx);
        s.settings_window(cx).unwrap()
    }));
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w,_| w.activate_window());
    frames(&mut ui);
    click(&mut ui, "settings-search-open");
    ui.simulate_input("Startup command delay");
    frames(&mut ui);
    click(&mut ui, "settings-search-hit-terminal-startup-command-delay");
    wait(&mut ui, "search scrolls to the startup command setting", |ui| {
        ui.debug_bounds("terminal-startup-command-delay").zip(ui.debug_bounds("settings-scroll-pane"))
            .is_some_and(|(field, pane)| (field.top() - pane.top() - px(24.)).abs() < px(2.))
    });
    let saved = || SettingsRuntime::open_in_dir(profile.path().into()).unwrap().settings().terminal_settings.startup_command_delay_ms;
    assert_eq!(saved(), 600);
    for (text, expected) in [("175", 175), ("10001", 1000), ("0", 0), ("10000", 10000)] {
        scroll_click(&mut ui, "term-startup-delay");
        ui.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" });
        ui.simulate_input(text);
        ui.simulate_keystrokes("enter");
        frames(&mut ui);
        assert_eq!(saved(), expected, "input {text}");
    }
    for (key, expected) in [("up", 10_000), ("down", 9_999), ("up", 10_000)] {
        ui.simulate_keystrokes(key);
        frames(&mut ui);
        assert_eq!(saved(), expected, "step {key}");
    }
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_debug_real_pty_is_opt_in_and_excludes_terminal_data() {
    // A new process isolates the process-wide temporary directory from other
    // tests. Neither the profile nor the debug log can point at the user's data.
    if std::env::var_os("NETCATTY_TEST_SSH_DIAGNOSTICS").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "ssh_debug_real_pty_is_opt_in_and_excludes_terminal_data",
                "--nocapture",
            ])
            .env_remove("NETCATTY_SSH_DEBUG")
            .env("NETCATTY_TEMP_DIR", home.path().join("debug"))
            .env("NETCATTY_TEST_SSH_DIAGNOSTICS", home.path())
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let path = netcatty_transport::ssh::diagnostics::path();
    assert_eq!(
        path.parent().unwrap(),
        std::path::PathBuf::from(std::env::var_os("NETCATTY_TEST_SSH_DIAGNOSTICS").unwrap())
            .join("debug")
    );
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    for (index, enabled) in [false, true, false].into_iter().enumerate() {
        let listener = rt
            .block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0)))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (writes, received) = async_channel::unbounded();
        let task = rt.spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let peer = server::run_stream(
                recorder_config(),
                stream,
                Recorder {
                    writes,
                    ready: None,
                    environment: None,
                    bracketed: false,
                    end_on_first: true,
                },
            )
            .await
            .unwrap();
            let _ = peer.await;
        });
        let host = Host {
            id: format!("debug-{index}"),
            label: "secret-fixture-label".into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            username: "fixture".into(),
            password: Some("fixture-password".into()),
            auth_method: Some(HostAuthMethod::Password),
            startup_command: Some("secret-command".into()),
            ..Default::default()
        };
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.settings_runtime
                    .as_mut()
                    .unwrap()
                    .update_settings(|settings| {
                        settings.extras.insert(
                            "systemPrefs".into(),
                            serde_json::json!({"sshDebugLogsEnabled":enabled}),
                        );
                        settings.terminal_settings.verify_host_keys = false;
                        settings.terminal_settings.startup_command_delay_ms = 0;
                    })
                    .unwrap();
                s.vault_runtime
                    .as_mut()
                    .unwrap()
                    .upsert_host(host.clone())
                    .unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.handle_vault_action(VaultAction::ActivateHost(host.id), w, cx);
            })
        });
        wait(&mut ui, "startup input", |ui| {
            ui.cx
                .background_executor
                .advance_clock(Duration::from_millis(20));
            !received.is_empty()
        });
        if enabled {
            wait(&mut ui, "diagnostic close", |_| {
                std::fs::read_to_string(&path).is_ok_and(|s| s.contains("connection closed"))
            });
            let log = std::fs::read_to_string(&path).unwrap();
            for field in ["handshake", "auth-attempt", "shell exit", "\"code\":17"] {
                assert!(log.contains(field), "missing {field} in {log}");
            }
            for excluded in [
                "secret-command",
                "RECORDER_READY",
                "fixture-password",
                "secret-fixture-label",
            ] {
                assert!(!log.contains(excluded));
            }
        } else if index == 0 {
            assert!(!path.exists());
        }
        task.abort();
    }
    assert_eq!(
        std::fs::read_to_string(&path)
            .unwrap()
            .matches("session starting")
            .count(),
        1
    );
    app.quit();
}
