use super::ui_test_support::{click, window};
use super::*;
use crate::chrome::overlays::ToastKind;
use bytes::Bytes;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::{BuiltInHostProtocol, Host, HostAuthMethod, HostProtocol as Stored};
use netcatty_terminal::{SessionStatus, TerminalSessionEntity};
use portable_pty::{Child, CommandBuilder, PtySize};
use russh::{server, Channel, ChannelId, Pty};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt as _;

fn wait_until(
    ui: &mut VisualTestContext,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        ui.cx
            .background_executor
            .advance_clock(Duration::from_millis(20));
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if done(ui) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {label}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn activate_host(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    host: Host,
    password: Option<&str>,
) -> Entity<TerminalSessionEntity> {
    let password = password.map(str::to_owned);
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            let vault = shell.vault_runtime.as_mut().unwrap();
            if password.is_some() {
                vault.save_host_form_with_password(host.clone(), password).unwrap();
            } else {
                vault.upsert_host(host.clone()).unwrap();
            }
            shell.handle_vault_action(VaultAction::ActivateHost(host.id), window, cx);
            let sid = shell
                .workspace_controller
                .focused_session_id(&shell.active_tab_id, cx)
                .unwrap();
            shell.workspace_controller.sessions.get_session(&sid).unwrap()
        })
    })
}

fn send_command(
    ui: &mut VisualTestContext,
    session: &Entity<TerminalSessionEntity>,
    command: &str,
) {
    let bytes = Bytes::from(format!("{command}\r"));
    ui.update(|_, cx| {
        session.update(cx, |s, cx| s.send_input(bytes, cx));
    });
}

fn seen_toast_ids() -> std::collections::HashSet<String> {
    ToastHub::global()
        .snapshot()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn wait_for_zmodem_toast(
    ui: &mut VisualTestContext,
    seen: &std::collections::HashSet<String>,
    kind: ToastKind,
    expected_message: &str,
) {
    wait_until(ui, expected_message, |_| {
        ToastHub::global().snapshot().into_iter().any(|t| {
            !seen.contains(&t.id)
                && t.kind == kind
                && t.title.as_deref() == Some("ZMODEM")
                && t.message == expected_message
        })
    });
}

fn ssh_server_config() -> Arc<server::Config> {
    let mut config = server::Config::default();
    config.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let mut seed = [0; 32];
    seed[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    seed[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    config
        .keys
        .push(russh::keys::ssh_key::private::Ed25519Keypair::from_seed(&seed).into());
    Arc::new(config)
}

struct SshRzHandler {
    remote_dir: PathBuf,
    runtime: tokio::runtime::Handle,
    pty_pid: Arc<AtomicU32>,
    pty_writer: Option<Arc<parking_lot::Mutex<Box<dyn Write + Send>>>>,
    pty_child: Arc<parking_lot::Mutex<Option<Box<dyn Child + Send + Sync>>>>,
    shell_channel: Option<ChannelId>,
    pending_exec: HashMap<ChannelId, (String, Vec<u8>)>,
    execs: Arc<parking_lot::Mutex<Vec<String>>>,
    fail_remove_match: Option<String>,
}

impl Drop for SshRzHandler {
    fn drop(&mut self) {
        if let Some(mut child) = self.pty_child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl SshRzHandler {
    fn run_exec(
        &self,
        channel: ChannelId,
        cmd: String,
        stdin: Option<Vec<u8>>,
        handle: server::Handle,
    ) {
        let pty_pid = self.pty_pid.load(Ordering::Acquire);
        let remote_dir = self.remote_dir.clone();
        let fail_remove = self.fail_remove_match.clone();
        self.execs.lock().push(cmd.clone());
        self.runtime.spawn(async move {
            let effective_cmd = if let Some(pat) = fail_remove.as_deref() {
                if cmd.contains("rm -f -- \"$@\"") {
                    cmd.replace(
                        "rm -f -- \"$@\"",
                        &format!(
                            "rc=0; for f in \"$@\"; do case \"$f\" in *{pat}*) rc=1;; *) rm -f -- \"$f\" || rc=1;; esac; done; exit $rc"
                        ),
                    )
                } else {
                    cmd
                }
            } else {
                cmd
            };
            let mut process = tokio::process::Command::new("/bin/sh");
            process
                .args(["-c", &effective_cmd])
                .current_dir(&remote_dir)
                .stdin(if stdin.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if effective_cmd.contains("find_fg_leaf")
                && pty_pid != 0
                && !effective_cmd.contains("NETCATTY_LOGIN_PID=")
            {
                process.env("NETCATTY_LOGIN_PID", pty_pid.to_string());
            }
            let mut child = match process.spawn() {
                Ok(child) => child,
                Err(_) => {
                    let _ = handle.exit_status_request(channel, 1).await;
                    let _ = handle.eof(channel).await;
                    let _ = handle.close(channel).await;
                    return;
                }
            };
            if let (Some(bytes), Some(mut child_stdin)) = (stdin, child.stdin.take()) {
                let _ = child_stdin.write_all(&bytes).await;
                let _ = child_stdin.shutdown().await;
            }
            let out = child.wait_with_output().await;
            match out {
                Ok(out) => {
                    if !out.stdout.is_empty() {
                        let _ = handle
                            .data(channel, Bytes::from(out.stdout))
                            .await;
                    }
                    if !out.stderr.is_empty() {
                        let _ = handle
                            .extended_data(channel, 1, Bytes::from(out.stderr))
                            .await;
                    }
                    let code = out.status.code().unwrap_or(1) as u32;
                    let _ = handle.exit_status_request(channel, code).await;
                }
                Err(_) => {
                    let _ = handle.exit_status_request(channel, 1).await;
                }
            }
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
    }
}

impl server::Handler for SshRzHandler {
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
        _: &str,
        _: &str,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)
    }

    async fn shell_request(
        &mut self,
        id: ChannelId,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        s.channel_success(id)?;
        let pty = portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.cwd(&self.remote_dir);
        cmd.env("PS1", "SSH$ ");
        cmd.env("TERM", "xterm-256color");
        let child = pty.slave.spawn_command(cmd).unwrap();
        if let Some(pid) = child.process_id() {
            self.pty_pid.store(pid, Ordering::Release);
        }
        *self.pty_child.lock() = Some(child);
        let mut reader = pty.master.try_clone_reader().unwrap();
        let writer = pty.master.take_writer().unwrap();
        self.pty_writer = Some(Arc::new(parking_lot::Mutex::new(writer)));
        self.shell_channel = Some(id);
        let handle = s.handle();
        let rt = self.runtime.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if rt
                            .block_on(handle.data(id, Bytes::copy_from_slice(&buf[..n])))
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
            rt.block_on(async {
                let _ = handle.eof(id).await;
                let _ = handle.close(id).await;
            });
        });
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).into_owned();
        s.channel_success(channel)?;
        if cmd.contains("NETCATTY_ZMODEM_COMMIT") {
            self.pending_exec.insert(channel, (cmd, Vec::new()));
        } else if cmd.contains("find_fg_leaf") {
            self.run_exec(channel, cmd, None, s.handle());
        } else {
            s.exit_status_request(channel, 0)?;
            s.eof(channel)?;
            s.close(channel)?;
        }
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if self.shell_channel == Some(channel) {
            if let Some(writer) = &self.pty_writer {
                let mut w = writer.lock();
                let _ = w.write_all(data);
                let _ = w.flush();
            }
        } else if let Some((_, stdin)) = self.pending_exec.get_mut(&channel) {
            stdin.extend_from_slice(data);
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        s: &mut server::Session,
    ) -> Result<(), Self::Error> {
        if let Some((cmd, stdin)) = self.pending_exec.remove(&channel) {
            self.run_exec(channel, cmd, Some(stdin), s.handle());
        }
        Ok(())
    }
}

struct SshRzServer {
    port: u16,
    execs: Arc<parking_lot::Mutex<Vec<String>>>,
    pty_child: Arc<parking_lot::Mutex<Option<Box<dyn Child + Send + Sync>>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SshRzServer {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(mut child) = self.pty_child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_ssh_rz_server(
    runtime: &tokio::runtime::Handle,
    remote_dir: PathBuf,
    fail_remove_match: Option<String>,
) -> SshRzServer {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let execs = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let execs_srv = Arc::clone(&execs);
    let pty_child = Arc::new(parking_lot::Mutex::new(None));
    let pty_child_srv = Arc::clone(&pty_child);
    let cfg = ssh_server_config();
    let rt = runtime.clone();
    let task = runtime.spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (socket, _) = listener.accept().await.unwrap();
        let handler = SshRzHandler {
            remote_dir,
            runtime: rt.clone(),
            pty_pid: Arc::new(AtomicU32::new(0)),
            pty_writer: None,
            pty_child: pty_child_srv,
            shell_channel: None,
            pending_exec: HashMap::new(),
            execs: execs_srv,
            fail_remove_match,
        };
        if let Ok(session) = server::run_stream(cfg, socket, handler).await {
            let _ = session.await;
        }
    });
    SshRzServer {
        port,
        execs,
        pty_child,
        task,
    }
}

fn disable_host_key_verification(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
) {
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.settings_runtime
                .as_mut()
                .unwrap()
                .update_settings(|cfg| cfg.terminal_settings.verify_host_keys = false)
                .unwrap();
        });
    });
}

#[::core::prelude::v1::test]
fn local_pty_rz_uploads_multiple_files_and_toasts_without_binary_transcript() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();

    let bin_path = src.path().join("local-binary.bin");
    let empty_path = src.path().join("local-empty.txt");
    let notes_path = src.path().join("local-notes.txt");
    let bin_bytes: Vec<u8> = (0..16_384).map(|i| (i % 256) as u8).collect();
    let notes_bytes = b"hello local rz\r\nsecond line";
    std::fs::write(&bin_path, &bin_bytes).unwrap();
    std::fs::write(&empty_path, []).unwrap();
    std::fs::write(&notes_path, notes_bytes).unwrap();

    let (app, shell, mut ui) = window(profile.path());
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "local-rz-multi".into(),
            hostname: "localhost".into(),
            label: "Local rz multi".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
            local_shell: Some("/bin/sh".into()),
            local_start_dir: Some(dest.path().to_string_lossy().into_owned()),
            ..Host::default()
        },
        None,
    );
    wait_until(&mut ui, "local PTY connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    send_command(&mut ui, &session, "echo LOCAL_'READY'");
    wait_until(&mut ui, "local shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("LOCAL_READY"))
    });

    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "local rz opens multi-file picker", |_| {
        app.did_prompt_for_paths()
    });
    app.simulate_path_prompt_response(move |_| {
        Some(vec![bin_path.clone(), empty_path.clone(), notes_path.clone()])
    });

    wait_until(&mut ui, "local rz completes all three files", |ui| {
        dest.path().join("local-notes.txt").is_file()
            && ui.read(|cx| session.read(cx).file_upload.is_none())
    });
    assert_eq!(std::fs::read(dest.path().join("local-binary.bin")).unwrap(), bin_bytes);
    assert_eq!(std::fs::read(dest.path().join("local-empty.txt")).unwrap(), Vec::<u8>::new());
    assert_eq!(std::fs::read(dest.path().join("local-notes.txt")).unwrap(), notes_bytes);
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Success, "Uploaded: local-notes.txt");

    let screen = ui.read(|cx| session.read(cx).engine.screen_snapshot_text(200));
    assert!(!screen.contains("**\x18B01"), "raw ZMODEM header leaked: {screen}");
    assert!(!screen.contains("hello local rz"), "file payload leaked: {screen}");

    send_command(&mut ui, &session, "echo LOCAL_'AFTER'");
    wait_until(&mut ui, "local shell recovers after rz upload", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("LOCAL_AFTER"))
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn cancelling_local_pty_rz_picker_aborts_cleanly_and_restores_shell_input() {
    let profile = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "local-rz-cancel".into(),
            hostname: "localhost".into(),
            label: "Local rz cancel".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
            local_shell: Some("/bin/sh".into()),
            local_start_dir: Some(dest.path().to_string_lossy().into_owned()),
            ..Host::default()
        },
        None,
    );
    wait_until(&mut ui, "local PTY connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    send_command(&mut ui, &session, "echo CANCEL_'READY'");
    wait_until(&mut ui, "local shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("CANCEL_READY"))
    });

    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "rz opens file picker", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(|_| None);

    wait_until(&mut ui, "picker cancel clears upload UI", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Error, "Transfer cancelled");
    let bad_toasts: Vec<_> = ToastHub::global()
        .snapshot()
        .into_iter()
        .filter(|t| !toast_baseline.contains(&t.id) && t.message != "Transfer cancelled")
        .map(|t| t.message)
        .collect();
    assert!(bad_toasts.is_empty(), "unexpected spurious toasts: {bad_toasts:?}");

    send_command(&mut ui, &session, "echo RECOVERED_'AFTER'_CANCEL");
    wait_until(&mut ui, "interactive shell responds after picker cancel", |ui| {
        ui.read(|cx| {
            session
                .read(cx)
                .engine
                .screen_snapshot_text(100)
                .contains("RECOVERED_AFTER_CANCEL")
        })
    });

    let retry_src = tempfile::tempdir().unwrap();
    let retry_file = retry_src.path().join("retry-after-cancel.txt");
    std::fs::write(&retry_file, b"retry payload").unwrap();
    let retry_toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "second rz after cancel opens file picker", |_| {
        app.did_prompt_for_paths()
    });
    app.simulate_path_prompt_response(move |_| Some(vec![retry_file.clone()]));
    wait_until(&mut ui, "retry upload completes", |ui| {
        dest.path().join("retry-after-cancel.txt").is_file()
            && ui.read(|cx| session.read(cx).file_upload.is_none())
    });
    assert_eq!(
        std::fs::read(dest.path().join("retry-after-cancel.txt")).unwrap(),
        b"retry payload"
    );
    wait_for_zmodem_toast(
        &mut ui,
        &retry_toast_baseline,
        ToastKind::Success,
        "Uploaded: retry-after-cancel.txt",
    );
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_remote_rz_handles_conflicts_overwrite_mode_restore_skip_apply_to_rest_cancel_and_clean_skip_all() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let remote = tempfile::tempdir().unwrap();

    let alpha_src = src.path().join("ssh-alpha.sh");
    let beta_src = src.path().join("ssh-beta.txt");
    let gamma_src = src.path().join("ssh-gamma.txt");
    let delta_src = src.path().join("ssh-delta.bin");
    let empty_src = src.path().join("ssh-empty.txt");
    let alpha_new = b"#!/bin/sh\necho new-alpha\n";
    let delta_bytes: Vec<u8> = (0..4099).map(|i| (i % 251) as u8).collect();
    std::fs::write(&alpha_src, alpha_new).unwrap();
    std::fs::write(&beta_src, b"new-beta").unwrap();
    std::fs::write(&gamma_src, b"new-gamma").unwrap();
    std::fs::write(&delta_src, &delta_bytes).unwrap();
    std::fs::write(&empty_src, []).unwrap();

    let alpha_dst = remote.path().join("ssh-alpha.sh");
    let beta_dst = remote.path().join("ssh-beta.txt");
    let gamma_dst = remote.path().join("ssh-gamma.txt");
    std::fs::write(&alpha_dst, b"old-alpha").unwrap();
    std::fs::set_permissions(&alpha_dst, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&beta_dst, b"old-beta").unwrap();
    std::fs::set_permissions(&beta_dst, std::fs::Permissions::from_mode(0o640)).unwrap();
    std::fs::write(&gamma_dst, b"old-gamma").unwrap();
    std::fs::set_permissions(&gamma_dst, std::fs::Permissions::from_mode(0o600)).unwrap();

    let (app, shell, mut ui) = window(profile.path());
    disable_host_key_verification(&mut ui, &shell);
    let runtime = ui.read(TokioRuntime::handle);
    let server = spawn_ssh_rz_server(&runtime, remote.path().to_owned(), None);
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "ssh-rz-conflicts".into(),
            label: "SSH rz conflicts".into(),
            hostname: "127.0.0.1".into(),
            port: Some(server.port),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
            username: "tester".into(),
            auth_method: Some(HostAuthMethod::Password),
            save_password: Some(true),
            ..Host::default()
        },
        Some("fixture-password"),
    );
    wait_until(&mut ui, "SSH host connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });

    send_command(&mut ui, &session, "echo SSH_'READY'");
    wait_until(&mut ui, "SSH shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("SSH_READY"))
    });

    // Pass 1: Overwrite alpha.sh (verify mode 0o755 restored), then Skip + Apply-to-rest on beta.txt (skips beta.txt & gamma.txt), upload delta.bin + empty.txt.
    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "SSH rz opens file picker", |_| app.did_prompt_for_paths());
    let a = alpha_src.clone();
    let b = beta_src.clone();
    let g = gamma_src.clone();
    let d = delta_src.clone();
    let e = empty_src.clone();
    app.simulate_path_prompt_response(move |_| Some(vec![a, b, g, d, e]));

    wait_until(&mut ui, "overwrite dialog opens for ssh-alpha.sh", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
            && ui.read(|cx| {
                session
                    .read(cx)
                    .zmodem_overwrite
                    .as_ref()
                    .is_some_and(|p| p.filename == "ssh-alpha.sh")
            })
    });
    click(&mut ui, "zmodem-overwrite-confirm");

    wait_until(&mut ui, "overwrite dialog opens for ssh-beta.txt", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
            && ui.read(|cx| {
                session
                    .read(cx)
                    .zmodem_overwrite
                    .as_ref()
                    .is_some_and(|p| p.filename == "ssh-beta.txt")
            })
    });
    click(&mut ui, "zmodem-overwrite-apply-all");
    click(&mut ui, "zmodem-overwrite-skip");

    wait_until(&mut ui, "SSH rz batch completes", |ui| {
        remote.path().join("ssh-empty.txt").is_file()
            && ui.read(|cx| {
                let s = session.read(cx);
                s.file_upload.is_none() && s.zmodem_overwrite.is_none()
            })
    });
    assert_eq!(std::fs::read(&alpha_dst).unwrap(), alpha_new);
    assert_eq!(
        std::fs::metadata(&alpha_dst).unwrap().permissions().mode() & 0o777,
        0o755,
        "mode must be restored on overwritten ssh-alpha.sh"
    );
    assert_eq!(std::fs::read(&beta_dst).unwrap(), b"old-beta");
    assert_eq!(std::fs::read(&gamma_dst).unwrap(), b"old-gamma");
    assert_eq!(std::fs::read(remote.path().join("ssh-delta.bin")).unwrap(), delta_bytes);
    assert_eq!(std::fs::read(remote.path().join("ssh-empty.txt")).unwrap(), Vec::<u8>::new());
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Success, "Uploaded: ssh-empty.txt");

    // Pass 2: Cancel inside ZmodemOverwriteDialog aborts cleanly without altering remote files.
    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "second SSH rz opens file picker", |_| app.did_prompt_for_paths());
    let b2 = beta_src.clone();
    app.simulate_path_prompt_response(move |_| Some(vec![b2]));
    wait_until(&mut ui, "overwrite dialog opens for cancel test", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
    });
    click(&mut ui, "zmodem-overwrite-cancel");
    wait_until(&mut ui, "cancel clears upload UI", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Error, "Transfer cancelled");
    assert_eq!(std::fs::read(&beta_dst).unwrap(), b"old-beta");

    // Pass 2b: Pressing Escape on ZmodemOverwriteDialog aborts cleanly as well.
    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "escape-cancel SSH rz opens file picker", |_| app.did_prompt_for_paths());
    let b_esc = beta_src.clone();
    app.simulate_path_prompt_response(move |_| Some(vec![b_esc]));
    wait_until(&mut ui, "overwrite dialog opens for escape test", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
    });
    ui.simulate_keystrokes("escape");
    wait_until(&mut ui, "escape cancel clears upload UI", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Error, "Transfer cancelled");
    assert_eq!(std::fs::read(&beta_dst).unwrap(), b"old-beta");

    // Pass 3: Skip all conflicts cleanly -> empty offer batch finishes cleanly with "Uploaded" toast.
    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "third SSH rz opens file picker", |_| app.did_prompt_for_paths());
    let b3 = beta_src.clone();
    let g3 = gamma_src.clone();
    app.simulate_path_prompt_response(move |_| Some(vec![b3, g3]));
    wait_until(&mut ui, "overwrite dialog opens for clean skip-all", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
    });
    click(&mut ui, "zmodem-overwrite-apply-all");
    click(&mut ui, "zmodem-overwrite-skip");
    wait_until(&mut ui, "skip-all upload closes cleanly", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(&mut ui, &toast_baseline, ToastKind::Success, "Uploaded");
    assert_eq!(std::fs::read(&beta_dst).unwrap(), b"old-beta");
    assert_eq!(std::fs::read(&gamma_dst).unwrap(), b"old-gamma");

    send_command(&mut ui, &session, "echo SSH_'AFTER'");
    wait_until(&mut ui, "SSH shell recovers after all upload passes", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("SSH_AFTER"))
    });
    drop(server);
    app.quit();
}

#[::core::prelude::v1::test]
fn ssh_remote_rz_partial_zskip_restores_accepted_modes_and_reports_error() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let remote = tempfile::tempdir().unwrap();

    let alpha_src = src.path().join("zskip-alpha.sh");
    let protected_src = src.path().join("zskip-protected.txt");
    std::fs::write(&alpha_src, b"new-alpha").unwrap();
    std::fs::write(&protected_src, b"new-protected").unwrap();

    let alpha_dst = remote.path().join("zskip-alpha.sh");
    let protected_dst = remote.path().join("zskip-protected.txt");
    std::fs::write(&alpha_dst, b"old-alpha").unwrap();
    std::fs::set_permissions(&alpha_dst, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&protected_dst, b"old-protected").unwrap();
    std::fs::set_permissions(&protected_dst, std::fs::Permissions::from_mode(0o640)).unwrap();

    let (app, shell, mut ui) = window(profile.path());
    disable_host_key_verification(&mut ui, &shell);
    let runtime = ui.read(TokioRuntime::handle);
    // Simulate rm failing specifically for zskip-protected.txt so rz (without -y) emits ZSKIP on the second file.
    let server = spawn_ssh_rz_server(
        &runtime,
        remote.path().to_owned(),
        Some("zskip-protected.txt".into()),
    );
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "ssh-rz-partial-zskip".into(),
            label: "SSH rz zskip".into(),
            hostname: "127.0.0.1".into(),
            port: Some(server.port),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
            username: "tester".into(),
            auth_method: Some(HostAuthMethod::Password),
            save_password: Some(true),
            ..Host::default()
        },
        Some("fixture-password"),
    );
    wait_until(&mut ui, "SSH host connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    send_command(&mut ui, &session, "echo ZSKIP_'READY'");
    wait_until(&mut ui, "SSH shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("ZSKIP_READY"))
    });

    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "SSH rz opens picker", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(move |_| Some(vec![alpha_src.clone(), protected_src.clone()]));
    wait_until(&mut ui, "overwrite dialog opens", |ui| {
        ui.debug_bounds("zmodem-overwrite-dialog").is_some()
    });
    click(&mut ui, "zmodem-overwrite-apply-all");
    click(&mut ui, "zmodem-overwrite-confirm");

    wait_until(&mut ui, "partial ZSKIP settles upload UI", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(
        &mut ui,
        &toast_baseline,
        ToastKind::Error,
        "Remote skipped some files (not overwritten): zskip-protected.txt",
    );
    assert_eq!(std::fs::read(&alpha_dst).unwrap(), b"new-alpha");
    assert_eq!(
        std::fs::metadata(&alpha_dst).unwrap().permissions().mode() & 0o777,
        0o755,
        "accepted overwrite must still restore permissions after partial ZSKIP failure"
    );
    assert_eq!(std::fs::read(&protected_dst).unwrap(), b"old-protected");

    // lrzsz rz may exit via SIGABRT on CAN after ZSKIP, leaving -icrnl on the PTY; send LF + stty sane.
    ui.update(|_, cx| {
        session.update(cx, |s, cx| {
            s.send_input(Bytes::from_static(b"\nstty sane\necho ZSKIP_'AFTER'\n"), cx);
        });
    });
    wait_until(&mut ui, "SSH shell recovers after ZSKIP", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("ZSKIP_AFTER"))
    });
    drop(server);
    app.quit();
}

#[::core::prelude::v1::test]
fn unverified_fallback_names_original_peer_and_cancel_keeps_sftp_closed() {
    let profile = tempfile::tempdir().unwrap();
    let remote = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = window(profile.path());
    disable_host_key_verification(&mut ui, &shell);
    let server = spawn_ssh_rz_server(&ui.read(TokioRuntime::handle), remote.path().into(), None);
    let session = activate_host(&mut ui, &shell, Host {
        id: "outer".into(),
        label: "Saved label".into(),
        hostname: "127.0.0.1".into(),
        port: Some(server.port),
        protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
        username: "tester".into(),
        auth_method: Some(HostAuthMethod::Password),
        save_password: Some(true),
        ..Default::default()
    }, Some("fixture-password"));
    wait_until(&mut ui, "SSH host connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    // An inner shell can emit OSC 7; this server cannot verify a foreground shell.
    send_command(&mut ui, &session, r#"sh() { /bin/sh -c "PATH=/nonexistent; $2"; }; printf '\033]7;file://localhost/drop\007'"#);
    wait_until(&mut ui, "inner directory", |ui| {
        ui.read(|cx| session.read(cx).renderer_cwd_for_files() == Some("/drop"))
    });
    let source = profile.path().join("local.txt");
    std::fs::write(&source, "private").unwrap();
    let sid = ui.read(|cx| session.read(cx).session_id.clone());
    let (workspace, other) = ui.update(|w, cx| shell.update(cx, |s, cx| {
        use netcatty_terminal::{SplitDropHint, SplitDropPosition};
        let orphan = s.active_tab_id.clone();
        s.start_local_tab(None, cx);
        let workspace = s.workspace_controller.get_workspace(&s.active_tab_id).unwrap();
        let other = workspace.read(cx).focused_session_id.clone();
        workspace.update(cx, |ws, _| ws.drop_hint = Some(SplitDropHint {
            target_session_id: other.clone(),
            position: SplitDropPosition::Right,
        }));
        s.drop_tab_on_workspace(&orphan, cx);
        workspace.update(cx, |ws, cx| ws.set_focused(other.clone(), cx));
        assert_eq!(s.sidebar_terminal_id(cx), Some(other.clone()));
        s.receive_terminal_files(&sid, std::slice::from_ref(&source), None, w, cx);
        (workspace, other)
    }));
    wait_until(&mut ui, "fallback destination", |_| app.has_pending_prompt());
    let (_, detail) = app.pending_prompt().unwrap();
    assert!(detail.contains(&format!("tester@127.0.0.1:{}\n/drop", server.port)));
    app.simulate_prompt_answer(ui.read(Messages::current).text("common.cancel"));
    ui.run_until_parked();
    ui.update(|w, cx| shell.update(cx, |s, cx| {
        assert!(!s.sidebar_files.tabs.contains_key(&sid));
        s.route_terminal_files(&sid, &[source], None, true, w, cx);
    }));
    wait_until(&mut ui, "second destination", |_| app.has_pending_prompt());
    ui.update(|_, cx| workspace.update(cx, |ws, cx| ws.set_focused(other, cx)));
    app.simulate_prompt_answer(ui.read(Messages::current).text("sftp.upload"));
    ui.run_until_parked();
    ui.read(|cx| {
        let s = shell.read(cx);
        assert!(!s.sidebar_files.tabs.contains_key(&sid));
        assert!(s.sftp_state.transfers.is_empty());
    });
    app.quit();
}

#[::core::prelude::v1::test]
fn drag_drop_upload_skips_conflict_probe_and_overwrite_dialog() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let remote = tempfile::tempdir().unwrap();

    let drop_src = src.path().join("drag-drop.txt");
    let drop_dst = remote.path().join("drag-drop.txt");
    std::fs::write(&drop_src, b"new-drag-drop-data").unwrap();
    std::fs::write(&drop_dst, b"old-drag-drop-data").unwrap();

    let (app, shell, mut ui) = window(profile.path());
    disable_host_key_verification(&mut ui, &shell);
    let runtime = ui.read(TokioRuntime::handle);
    let server = spawn_ssh_rz_server(&runtime, remote.path().to_owned(), None);
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "ssh-drag-drop-rz".into(),
            label: "SSH drag-drop rz".into(),
            hostname: "127.0.0.1".into(),
            port: Some(server.port),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Ssh)),
            username: "tester".into(),
            auth_method: Some(HostAuthMethod::Password),
            save_password: Some(true),
            ..Host::default()
        },
        Some("fixture-password"),
    );
    wait_until(&mut ui, "SSH host connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    send_command(&mut ui, &session, "echo DROP_'READY'");
    wait_until(&mut ui, "SSH shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("DROP_READY"))
    });

    // Clear any startup execs before triggering drag-drop upload.
    server.execs.lock().clear();
    let sid = ui.read(|cx| session.read(cx).session_id.clone());
    ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive_terminal_files(&sid, &[drop_src.clone()], None, window, cx);
        });
    });

    wait_until(&mut ui, "drag-drop overwrites via rz -y without overwrite dialog", |ui| {
        assert!(
            ui.debug_bounds("zmodem-overwrite-dialog").is_none(),
            "drag-drop must not open overwrite dialog"
        );
        ui.read(|cx| assert!(session.read(cx).zmodem_overwrite.is_none()));
        std::fs::read(&drop_dst).is_ok_and(|bytes| bytes == b"new-drag-drop-data")
            && ui.read(|cx| session.read(cx).file_upload.is_none())
    });
    let recorded_execs = server.execs.lock().clone();
    assert!(
        recorded_execs.is_empty(),
        "drag-drop must not probe conflicts, pre-delete, or restore modes: {recorded_execs:?}"
    );
    drop(server);
    app.quit();
}

#[::core::prelude::v1::test]
fn telnet_rz_disconnect_while_picker_open_clears_progress_before_picker_returns() {
    use netcatty_transport::telnet::{encode_telnet_tx, TelnetProtocol};
    use std::net::{Shutdown, TcpListener};

    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let src_file = src.path().join("late-upload.txt");
    std::fs::write(&src_file, b"should-not-send").unwrap();

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (drop_tx, drop_rx) = std::sync::mpsc::channel();
    let peer = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut telnet = TelnetProtocol::new("xterm".into(), 80, 24);
        let (_, init) = telnet.process_rx(b"");
        if !init.is_empty() {
            socket.write_all(&init).unwrap();
        }
        // Send ZMODEM ZRINIT header (remote executed `rz`) over Telnet.
        let zrinit = b"**\x18B0100000023be50\r\n\x11";
        socket.write_all(&encode_telnet_tx(zrinit)).unwrap();
        socket.flush().unwrap();
        drop_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let _ = socket.shutdown(Shutdown::Both);
    });

    let (app, shell, mut ui) = window(profile.path());
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "telnet-rz-disconnect".into(),
            hostname: "127.0.0.1".into(),
            port: Some(port),
            label: "Telnet rz disconnect".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Telnet)),
            ..Host::default()
        },
        None,
    );
    wait_until(&mut ui, "Telnet rz opens picker and progress UI", |ui| {
        app.did_prompt_for_paths()
            && ui.debug_bounds("terminal-file-upload-cancel").is_some()
    });
    drop_tx.send(()).unwrap();
    peer.join().unwrap();

    wait_until(&mut ui, "TCP disconnect closes upload progress before picker returns", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.status == SessionStatus::Disconnected
                && s.file_upload.is_none()
                && s.zmodem_overwrite.is_none()
        })
    });
    app.simulate_path_prompt_response(move |_| Some(vec![src_file]));
    ui.run_until_parked();
    ui.read(|cx| assert!(session.read(cx).file_upload.is_none()));
    app.quit();
}

#[::core::prelude::v1::test]
fn popped_out_terminal_window_runs_rz_upload_and_tracks_popup_picker_owner() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();

    let bin_path = src.path().join("popup-binary.bin");
    let empty_path = src.path().join("popup-empty.txt");
    let bin_bytes: Vec<u8> = (0..4096).map(|i| (i % 253) as u8).collect();
    std::fs::write(&bin_path, &bin_bytes).unwrap();
    std::fs::write(&empty_path, []).unwrap();

    let (app, shell, mut ui) = window(profile.path());
    let main_window_id = ui.update(|w, _| w.window_handle().window_id());
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "popup-rz-local".into(),
            hostname: "localhost".into(),
            label: "Popup rz local".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
            local_shell: Some("/bin/sh".into()),
            local_start_dir: Some(dest.path().to_string_lossy().into_owned()),
            ..Host::default()
        },
        None,
    );
    wait_until(&mut ui, "local tab connects before pop-out", |ui| {
        ui.read(|cx| {
            let s = shell.read(cx);
            session.read(cx).status == SessionStatus::Connected
                && s.tabs
                    .iter()
                    .any(|t| t.id == s.active_tab_id && t.status == crate::model::SessionStatus::Connected)
        })
    });
    let (tab_id, sid) = ui.read(|cx| {
        let s = shell.read(cx);
        (s.active_tab_id.clone(), session.read(cx).session_id.clone())
    });
    let popup_handle = ui.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.handle_overlay_action(
                OverlayAction::TabMoveToNewWindow(tab_id.clone()),
                window,
                cx,
            );
            shell.terminal_popups.moved_tab_handle(&tab_id).unwrap()
        })
    });
    assert_ne!(popup_handle.window_id(), main_window_id);
    ui.read(|cx| {
        assert_eq!(
            shell.read(cx).terminal_picker_owner(Some(&sid), cx).unwrap().window_id(),
            popup_handle.window_id()
        );
    });
    let mut popup_ui = VisualTestContext::from_window(popup_handle, &app);
    popup_ui.update(|w, cx| w.render_frame(cx));

    send_command(&mut popup_ui, &session, "echo POPUP_'READY'");
    wait_until(&mut popup_ui, "popped-out PTY shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("POPUP_READY"))
    });

    let toast_baseline = seen_toast_ids();
    send_command(&mut popup_ui, &session, "rz");
    wait_until(&mut popup_ui, "popped-out rz opens picker and renders progress in popup", |ui| {
        app.did_prompt_for_paths()
            && ui.debug_bounds("terminal-file-upload-cancel").is_some()
    });
    app.simulate_path_prompt_response(move |_| Some(vec![bin_path.clone(), empty_path.clone()]));

    wait_until(&mut popup_ui, "popped-out rz completes upload", |ui| {
        dest.path().join("popup-empty.txt").is_file()
            && ui.read(|cx| session.read(cx).file_upload.is_none())
    });
    assert_eq!(std::fs::read(dest.path().join("popup-binary.bin")).unwrap(), bin_bytes);
    assert_eq!(std::fs::read(dest.path().join("popup-empty.txt")).unwrap(), Vec::<u8>::new());
    wait_for_zmodem_toast(
        &mut popup_ui,
        &toast_baseline,
        ToastKind::Success,
        "Uploaded: popup-empty.txt",
    );

    let _ = popup_ui.update(|window, _| window.remove_window());
    drop(popup_ui);
    app.quit();
}

#[::core::prelude::v1::test]
fn plain_rz_zskip_all_files_fails_loudly_and_recovers_shell() {
    let profile = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();

    let src_file = src.path().join("protected.txt");
    let dst_file = dest.path().join("protected.txt");
    std::fs::write(&src_file, b"new-payload").unwrap();
    std::fs::write(&dst_file, b"keep-protected").unwrap();

    let (app, shell, mut ui) = window(profile.path());
    let session = activate_host(
        &mut ui,
        &shell,
        Host {
            id: "local-rz-zskip".into(),
            hostname: "localhost".into(),
            label: "Local rz zskip".into(),
            protocol: Some(Stored::BuiltIn(BuiltInHostProtocol::Local)),
            local_shell: Some("/bin/sh".into()),
            local_start_dir: Some(dest.path().to_string_lossy().into_owned()),
            ..Host::default()
        },
        None,
    );
    wait_until(&mut ui, "local PTY connects", |ui| {
        ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
    });
    send_command(&mut ui, &session, "echo PLAIN_'READY'");
    wait_until(&mut ui, "local shell ready", |ui| {
        ui.read(|cx| session.read(cx).engine.screen_snapshot_text(100).contains("PLAIN_READY"))
    });

    let toast_baseline = seen_toast_ids();
    send_command(&mut ui, &session, "rz");
    wait_until(&mut ui, "plain rz opens picker", |_| app.did_prompt_for_paths());
    app.simulate_path_prompt_response(move |_| Some(vec![src_file.clone()]));

    wait_until(&mut ui, "plain rz all-files ZSKIP settles UI", |ui| {
        ui.read(|cx| {
            let s = session.read(cx);
            s.file_upload.is_none() && s.zmodem_overwrite.is_none()
        })
    });
    wait_for_zmodem_toast(
        &mut ui,
        &toast_baseline,
        ToastKind::Error,
        "Remote protected existing files and skipped the upload (not overwritten): protected.txt",
    );
    assert_eq!(std::fs::read(&dst_file).unwrap(), b"keep-protected");

    send_command(&mut ui, &session, "echo PLAIN_ZSKIP_'AFTER'");
    wait_until(&mut ui, "shell recovers cleanly after ZSKIP", |ui| {
        ui.read(|cx| {
            session
                .read(cx)
                .engine
                .screen_snapshot_text(100)
                .contains("PLAIN_ZSKIP_AFTER")
        })
    });
    app.quit();
}
