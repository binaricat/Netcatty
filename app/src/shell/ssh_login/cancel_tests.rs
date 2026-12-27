use super::*;
use crate::shell::ui_test_support::{click, connection_action, window};
use gpui_kit::test::TestWindowExt;
use netcatty_domain::models::Host;
use netcatty_terminal::{SessionStatus, TerminalSessionEntity};
use std::time::{Duration, Instant};

fn wait(
    ui: &mut VisualTestContext,
    label: &str,
    mut ready: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ui.run_until_parked();
        ui.update(|w, cx| w.render_frame(cx));
        if ready(ui) {
            return;
        }
        assert!(Instant::now() < deadline, "{label}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn store(shell: &Entity<NetcattyShell>, ui: &mut VisualTestContext, port: u16) -> String {
    let id = "cancel-or-connect-once";
    let host = Host {
        id: id.into(),
        label: "Manual SSH".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "stored-account".into(),
        auth_method: Some(HostAuthMethod::Password),
        auth_policy_version: Some(1),
        ..Default::default()
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
            s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
        })
    });
    id.into()
}

fn open(
    shell: &Entity<NetcattyShell>,
    ui: &mut VisualTestContext,
    id: &str,
) -> (String, Entity<TerminalSessionEntity>) {
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.handle_vault_action(VaultAction::ActivateHost(id.into()), w, cx);
            let tab = s.active_tab_id.clone();
            let session_id = s.workspace_controller.focused_session_id(&tab, cx).unwrap();
            (
                tab,
                s.workspace_controller
                    .sessions
                    .get_session(&session_id)
                    .unwrap(),
            )
        })
    })
}

fn closed(
    shell: &Entity<NetcattyShell>,
    ui: &mut VisualTestContext,
    tab: &str,
    session: &Entity<TerminalSessionEntity>,
) {
    wait(ui, "cancelled connection closed only its pane", |ui| {
        ui.update(|_, cx| {
            let s = shell.read(cx);
            let t = session.read(cx);
            !s.tabs.iter().any(|item| item.id == tab)
                && s.workspace_controller
                    .sessions
                    .get_session(&t.session_id)
                    .is_none()
        })
    });
    ui.update(|_, cx| {
        let t = session.read(cx);
        assert_eq!(t.status, SessionStatus::Disconnected);
        assert_eq!(t.last_error.as_deref(), Some("Connection cancelled"));
        assert_eq!(
            t.connection_logs.last().map(String::as_str),
            Some("Cancelled by user.")
        );
        assert!(t.active_prompt.is_none());
    });
}

#[::core::prelude::v1::test]
fn close_during_real_ssh_handshake_removes_the_tab_before_late_server_reply() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let id = store(&shell, &mut ui, listener.local_addr().unwrap().port());
    let (tab, session) = open(&shell, &mut ui, &id);
    listener.set_nonblocking(true).unwrap();
    let mut peer = None;
    wait(&mut ui, "TCP connection reached the test server", |_| {
        peer = listener.accept().ok();
        peer.is_some()
    });
    let close = connection_action(&mut ui, "common.close");
    click(&mut ui, close);
    closed(&shell, &mut ui, &tab, &session);
    drop(peer);
    drop(listener);
    let (_, retry) = open(&shell, &mut ui, &id);
    wait(
        &mut ui,
        "next attempt showed the actual new failure",
        |ui| ui.debug_bounds("connection-action-Reconnect").is_some(),
    );
    ui.update(|_, cx| {
        let retry = retry.read(cx);
        assert!(retry.last_error.is_some());
        assert!(!retry
            .connection_logs
            .iter()
            .any(|s| s == "Cancelled by user."));
    });
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated loopback SSH fixture"]
fn saved_ssh_host_cancels_trust_and_password_then_uses_credentials_only_once() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
    let id = store(&shell, &mut ui, 22222);
    let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(&mut ui, "server key", |ui| {
        ui.debug_bounds(add_key)
            .is_some()
    });
    click(&mut ui, close_dialog);
    closed(&shell, &mut ui, &tab, &session);
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(
        &mut ui,
        "previously cancelled trust must be asked again",
        |ui| {
            ui.debug_bounds(add_key)
                .is_some()
        },
    );
    click(&mut ui, add_key);
    wait(&mut ui, "login fields", |ui| {
        ui.debug_bounds("connection-password-input").is_some()
    });
    click(&mut ui, close_dialog);
    closed(&shell, &mut ui, &tab, &session);
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(&mut ui, "login after closing", |ui| {
        ui.debug_bounds("connection-password-input").is_some()
    });
    click(&mut ui, "connection-username-input");
    ui.update(|w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        )
    });
    ui.simulate_input("testuser");
    click(&mut ui, "connection-password-input");
    ui.simulate_input(&password);
    click(&mut ui, "connection-auth-key-method");
    assert!(ui.debug_bounds("connection-password-disabled").is_some());
    click(&mut ui, "connection-auth-password-method");
    click(&mut ui, "connection-auth-continue");
    wait(
        &mut ui,
        "SSH authenticated with the one-time account",
        |ui| ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected),
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_ref().unwrap();
            assert_eq!(
                vault.find_domain_host(&id).unwrap().username,
                "stored-account"
            );
            assert!(vault
                .load_secret(&format!("host:password:{id}"))
                .unwrap()
                .is_none());
            assert!(session
                .read(cx)
                .connection_logs
                .iter()
                .all(|line| !line.contains(&password)));
            s.close_tab(&tab, cx);
        })
    });
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(
        &mut ui,
        "new session prompts again with the original account",
        |ui| {
            ui.debug_bounds("connection-password-input").is_some() && ui.update(|_,cx| {
            matches!(&session.read(cx).active_prompt,Some(netcatty_terminal::TerminalPrompt::Password { username,.. }) if username=="stored-account")
        })
        },
    );
    click(&mut ui, "connection-password-input");
    ui.simulate_keystrokes("escape");
    closed(&shell, &mut ui, &tab, &session);
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated loopback SSH fixture"]
fn rejected_saved_and_typed_ssh_passwords_show_retry_and_keep_the_original_saved_value() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let id = store(&shell, &mut ui, 22222);
    let saved_password = "unusable-test-fixture-credential";
    let typed_password = "rejected-test-fixture-credential";
    let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host(&id).unwrap().clone();
            host.username = "testuser".into();
            host.save_password = Some(true);
            vault
                .save_edited_host(host, Some(Some(saved_password.to_owned())))
                .unwrap();
        })
    });
    let (_, session) = open(&shell, &mut ui, &id);
    wait(&mut ui, "SSH server key", |ui| {
        ui.debug_bounds(add_key)
            .is_some()
    });
    click(&mut ui, add_key);
    wait(
        &mut ui,
        "saved password rejection visible inside login",
        |ui| ui.debug_bounds("connection-auth-retry-message").is_some(),
    );
    let warning = ui.debug_bounds("connection-auth-retry-message").unwrap();
    let password_field = ui.debug_bounds("connection-password-frame").unwrap();
    ui.update(|window, cx| {
        window.render_frame(cx);
        let scale = window.scale_factor();
        let fill_alpha = |bounds: Bounds<Pixels>| {
            window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    let q = quad.bounds;
                    (q.origin.x.0 / scale - f32::from(bounds.origin.x)).abs() <= 1.0
                        && (q.origin.y.0 / scale - f32::from(bounds.origin.y)).abs() <= 1.0
                        && (q.size.width.0 / scale - f32::from(bounds.size.width)).abs() <= 1.0
                        && (q.size.height.0 / scale - f32::from(bounds.size.height)).abs() <= 1.0
                })
                .filter_map(|q| q.background.as_solid().map(|color| color.a))
                .reduce(f32::max)
                .expect("credential control was painted")
        };
        // The entire card fades in as one layer, including the opaque input surface.
        let opacity = fill_alpha(password_field);
        assert!(opacity > 0.0);
        assert!((fill_alpha(warning) / opacity - 0.07).abs() < 0.002);
    });
    // The saved host's own usable password is prefilled, including after a failed login.
    click(&mut ui, "connection-auth-key-method");
    click(&mut ui, "connection-auth-password-method");
    click(&mut ui, "connection-auth-save-menu");
    assert!(ui.debug_bounds("connection-auth-continue-save").is_some());
    click(&mut ui, "connection-auth-save-menu");
    click(&mut ui, "connection-password-input");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    });
    click(&mut ui, "connection-auth-save-menu");
    assert!(ui.debug_bounds("connection-auth-continue-save").is_none());
    click(&mut ui, "connection-auth-continue");
    assert!(ui.debug_bounds("connection-auth-retry-message").is_some());
    click(&mut ui, "connection-password-input");
    ui.simulate_input(typed_password);
    click(&mut ui, "connection-auth-continue");
    let retry_log = ui.read(netcatty_ui::i18n::Messages::current).text("terminal.auth.retryLog");
    wait(&mut ui, "new prompt after manual rejection", |ui| {
        ui.debug_bounds("connection-auth-retry-message").is_some()
            && ui.update(|_, cx| {
                session
                    .read(cx)
                    .connection_logs
                    .iter()
                    .filter(|line| line.as_str() == retry_log)
                    .count()
                    >= 2
            })
    });
    click(&mut ui, "connection-password-input");
    ui.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    ui.simulate_input(&password);
    click(&mut ui, "connection-auth-continue");
    wait(
        &mut ui,
        "same SSH terminal connected with corrected credential",
        |ui| ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected),
    );
    ui.update(|_, cx| {
        let vault = shell.read(cx).vault_runtime.as_ref().unwrap();
        assert_eq!(
            vault
                .load_secret(&format!("host:password:{id}"))
                .unwrap()
                .as_deref(),
            Some(saved_password)
        );
        let logs = &session.read(cx).connection_logs;
        assert!(logs
            .iter()
            .all(|line| [saved_password, typed_password, password.as_str()]
                .iter()
                .all(|text| !line.contains(text))));
    });
    app.quit();
}

// The same v10 header and sixteen-byte body used by domain/hostConnectionTest.test.ts.
const PREVIOUS_DEVICE_PASSWORD: &str = "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==";

fn store_previous_device_password(
    shell: &Entity<NetcattyShell>,
    ui: &mut VisualTestContext,
    id: &str,
) {
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host(id).unwrap().clone();
            host.username = "testuser".into();
            host.save_password = Some(true);
            vault
                .save_edited_host(host, Some(Some(PREVIOUS_DEVICE_PASSWORD.to_owned())))
                .unwrap();
        })
    });
}

#[::core::prelude::v1::test]
fn unavailable_saved_credential_asks_before_any_socket_in_terminal_and_host_test() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let id = store(&shell, &mut ui, listener.local_addr().unwrap().port());
    store_previous_device_password(&shell, &mut ui, &id);
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(
        &mut ui,
        "terminal offered credential re-entry before dial",
        |ui| ui.debug_bounds("connection-auth-retry-message").is_some(),
    );
    ui.update(|_, cx| {
        let session = session.read(cx);
        assert!(matches!(
            session.active_prompt,
            Some(netcatty_terminal::TerminalPrompt::Password {
                reason: netcatty_domain::ssh_login::LoginPromptReason::Unavailable,
                ..
            })
        ));
        assert!(session
            .connection_logs
            .iter()
            .all(|line| !line.contains(PREVIOUS_DEVICE_PASSWORD)));
    });
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let close = connection_action(&mut ui, "common.close");
    click(&mut ui, close);
    closed(&shell, &mut ui, &tab, &session);
    ui.update(|w, cx| shell.update(cx, |s, cx| s.open_edit_host_aside(&id, w, cx)));
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "host-aside-test-btn");
    wait(
        &mut ui,
        "host test also requests the missing credential before dial",
        |ui| ui.debug_bounds("connection-auth-retry-message").is_some(),
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    click(&mut ui, "connection-password-input");
    ui.simulate_input("ephemeral-fixture-password");
    click(&mut ui, "connection-auth-continue");
    let mut peer = None;
    wait(
        &mut ui,
        "only explicit Continue started the TCP probe",
        |_| {
            peer = listener.accept().ok();
            peer.is_some()
        },
    );
    click(&mut ui, close);
    assert!(ui.update(|_, cx| shell.read(cx).host_probe.is_none()));
    assert_eq!(
        ui.update(|_, cx| shell
            .read(cx)
            .vault_runtime
            .as_ref()
            .unwrap()
            .load_secret(&format!("host:password:{id}"))
            .unwrap())
            .as_deref(),
        Some(PREVIOUS_DEVICE_PASSWORD)
    );
    drop(peer);
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated loopback SSH fixture"]
fn portable_ssh_password_reentry_authenticates_once_without_overwriting_the_old_value() {
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let id = store(&shell, &mut ui, 22222);
    store_previous_device_password(&shell, &mut ui, &id);
    let (_, session) = open(&shell, &mut ui, &id);
    wait(&mut ui, "account requested before host fingerprint", |ui| {
        ui.debug_bounds("connection-auth-retry-message").is_some()
    });
    assert!(ui
        .debug_bounds(add_key)
        .is_none());
    let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
    click(&mut ui, "connection-password-input");
    ui.simulate_input(&password);
    click(&mut ui, "connection-auth-continue");
    wait(&mut ui, "real server fingerprint after re-entry", |ui| {
        ui.debug_bounds(add_key)
            .is_some()
    });
    click(&mut ui, add_key);
    wait(&mut ui, "authenticated with user's replacement", |ui| {
        ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected)
    });
    ui.update(|_, cx| {
        let s = shell.read(cx);
        assert_eq!(
            s.vault_runtime
                .as_ref()
                .unwrap()
                .load_secret(&format!("host:password:{id}"))
                .unwrap()
                .as_deref(),
            Some(PREVIOUS_DEVICE_PASSWORD)
        );
        assert!(session
            .read(cx)
            .connection_logs
            .iter()
            .all(|line| !line.contains(&password) && !line.contains(PREVIOUS_DEVICE_PASSWORD)));
    });
    app.quit();
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "requires the isolated OpenSSH fixture and ssh-agent"]
fn real_ssh_agent_uses_only_the_group_selected_public_key() {
    use netcatty_domain::models::{GroupConfig, SshKey};
    use std::process::{Child, Command, Stdio};

    struct PrivateAgent(Child);
    impl Drop for PrivateAgent {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let profile = tempfile::tempdir().unwrap();
    let agent_files = tempfile::Builder::new()
        .prefix("nca")
        .tempdir_in("/tmp")
        .unwrap();
    let socket = agent_files.path().join("socket");
    let unrelated = agent_files.path().join("unrelated");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&unrelated)
        .status()
        .unwrap()
        .success());
    let mut agent = PrivateAgent(
        Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    while !socket.exists() {
        assert!(
            Instant::now() < deadline && agent.0.try_wait().unwrap().is_none(),
            "isolated ssh-agent start"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let fixture_key = std::env::var_os("NETCATTY_SSH_TEST_KEY")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../evidence/test-lab/id_ed25519"));
    for key in [&unrelated, &fixture_key] {
        assert!(Command::new("ssh-add")
            .env("SSH_AUTH_SOCK", &socket)
            .arg(key)
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());
    }
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
    let id = "group-selected-agent";
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let host = Host {
                id: id.into(),
                label: "Group key".into(),
                hostname: "127.0.0.1".into(),
                port: Some(22222),
                username: String::new(),
                group: Some("Agent/Nested".into()),
                identity_agent: Some(socket.to_string_lossy().into_owned()),
                use_ssh_agent: Some(true),
                ..Default::default()
            };
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                "Agent/Nested",
            );
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            for (label, path) in [("allowed", &fixture_key), ("denied", &unrelated)] {
                let pubkey = std::fs::read_to_string(path.with_extension("pub")).unwrap();
                let key: SshKey = serde_json::from_value(serde_json::json!({
                "id":label,"label":label,"type":"ED25519","privateKey":"","publicKey":pubkey,
                "category":"key","source":"imported","created":0}))
                .unwrap();
                payload.keys.push(key);
            }
            payload.group_configs.push(GroupConfig {
                path: "Agent".into(),
                auth_method: Some(HostAuthMethod::Key),
                username: Some("testuser".into()),
                identity_file_id: Some("allowed".into()),
                ..Default::default()
            });
            payload.hosts.push(host);
            vault.replace_payload(payload).unwrap();
        })
    });
    let (tab, session) = open(&shell, &mut ui, id);
    wait(&mut ui, "server trust prompt", |ui| {
        ui.debug_bounds(add_key)
            .is_some()
    });
    click(&mut ui, add_key);
    wait(
        &mut ui,
        "public-only group key authenticated by private ssh-agent",
        |ui| ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected),
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.close_tab(&tab, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload
                .group_configs
                .iter_mut()
                .find(|g| g.path == "Agent")
                .unwrap()
                .identity_file_id = Some("denied".into());
            vault.replace_payload(payload).unwrap();
        })
    });
    let (tab, session) = open(&shell, &mut ui, id);
    wait(&mut ui,"selected unauthorized key requires a new login even though the authorized key is loaded in the same agent",|ui| ui.debug_bounds("connection-password-input").is_some());
    assert_ne!(
        ui.update(|_, cx| session.read(cx).status),
        SessionStatus::Connected
    );
    click(&mut ui, close_dialog);
    closed(&shell, &mut ui, &tab, &session);
    // Pre-policy hosts displayed Password even when their actual default was the local agent.
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host(id).unwrap().clone();
            host.group = None;
            host.username = "testuser".into();
            host.auth_method = Some(HostAuthMethod::Password);
            host.auth_policy_version = None;
            vault.upsert_host(host).unwrap();
        })
    });
    let (tab, session) = open(&shell, &mut ui, id);
    wait(
        &mut ui,
        "legacy Password default still permits the ambient test agent",
        |ui| ui.update(|_, cx| session.read(cx).status == SessionStatus::Connected),
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.close_tab(&tab, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host(id).unwrap().clone();
            host.auth_policy_version = Some(1);
            vault.upsert_host(host).unwrap();
        })
    });
    let (tab, session) = open(&shell, &mut ui, id);
    wait(
        &mut ui,
        "current explicit Password login does not offer the same agent",
        |ui| ui.debug_bounds("connection-password-input").is_some(),
    );
    click(&mut ui, close_dialog);
    closed(&shell, &mut ui, &tab, &session);
    app.quit();
}

fn type_command(ui: &mut VisualTestContext, text: &str) {
    for ch in text.chars() {
        let stroke = Keystroke {
            modifiers: Default::default(),
            key: if ch == ' ' {
                "space".into()
            } else {
                ch.to_string()
            },
            key_char: Some(ch.to_string()),
        };
        ui.simulate_event(KeyDownEvent {
            keystroke: stroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        ui.simulate_event(KeyUpEvent { keystroke: stroke });
    }
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated loopback SSH fixture with its setuid su"]
fn saved_host_password_is_used_only_after_manual_confirmation_on_real_su() {

    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let port = std::env::var("NETCATTY_SU_TEST_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let id = store(&shell, &mut ui, port);
    let password = std::env::var("NETCATTY_SU_TEST_PASSWORD").unwrap();
    let alternate = std::env::var("NETCATTY_SU_SECOND_PASSWORD").unwrap();
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut host = vault.find_domain_host(&id).unwrap().clone();
            host.username = "testuser".into();
            host.save_password = Some(true);
            let identity =
                |id: &str, username: &str, secret: &str| netcatty_domain::models::Identity {
                    id: id.into(),
                    label: username.into(),
                    username: username.into(),
                    domain: None,
                    auth_method: netcatty_domain::models::IdentityAuthMethod::Password,
                    password: Some(secret.into()),
                    key_id: None,
                    created: 1,
                    order: None,
                    extras: Default::default(),
                };
            vault
                .save_host_and_identities(
                    host,
                    Some(Some(password.clone())),
                    vec![
                        identity("duplicate", "testuser", &password),
                        identity("alternate", "suonly", &alternate),
                    ],
                )
                .unwrap();
        })
    });
    let (tab, session) = open(&shell, &mut ui, &id);
    wait(&mut ui, "server key", |ui| {
        ui.debug_bounds(add_key)
            .is_some()
    });
    click(&mut ui, add_key);
    wait(&mut ui, "ready for a command", |ui| {
        ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
    });
    ui.update(|w, cx| {
        let s = shell.read(cx);
        let ws = s.workspace_controller.get_workspace(&tab).unwrap().read(cx);
        w.activate_window();
        let focus = ws.panes[&session.read(cx).session_id]
            .read(cx)
            .focus_handle
            .clone();
        w.focus(&focus, cx);
        w.render_frame(cx);
    });
    let grid: &'static str = Box::leak(
        ui.update(|_, cx| format!("terminal-grid-{}", session.read(cx).session_id))
            .into_boxed_str(),
    );
    click(&mut ui, grid);
    // Printing an ordinary message never arms the assistant.
    type_command(&mut ui, "printf 'Password:\\n'");
    wait(&mut ui, "command echoed", |ui| {
        ui.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(150)
                .contains("printf 'Password:")
        })
    });
    ui.update(|w, cx| w.press("enter", cx));
    wait(&mut ui, "ordinary output complete", |ui| {
        ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
    });
    assert!(ui.debug_bounds("terminal-password-assist").is_none());
    let replace_saved = |ui: &mut VisualTestContext, value: &str| {
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let host = vault.find_domain_host(&id).unwrap().clone();
                vault
                    .save_edited_host(host, Some(Some(value.into())))
                    .unwrap();
            })
        });
    };
    let mut cases = vec![
        ("off", false, false, false),
        ("hint", true, false, false),
        ("picker", true, false, false),
        ("picker", true, false, true),
    ];
    if std::env::var("NETCATTY_SU_TEST_SUDO").as_deref() == Ok("1") {
        cases.push(("picker", true, true, false));
    }
    for (mode, confirm, sudo, manual) in cases {
        ui.update(|_, cx| netcatty_terminal::view::PasswordAssistMode::publish(mode, cx));
        let target = if mode == "picker" {
            "suonly"
        } else {
            "testuser"
        };
        let command = if sudo {
            "sudo -k -u suonly /usr/bin/id -un".to_string()
        } else {
            format!("su {target} -c 'id -un'")
        };
        if sudo {
            replace_saved(&mut ui, "fixture-password-before-change");
        }
        let before = ui.update(|_, cx| {
            session
                .read(cx)
                .screen_snapshot_text(150)
                .lines()
                .filter(|l| l.trim() == target)
                .count()
        });
        type_command(&mut ui, &command);
        wait(&mut ui, "the real shell echoed the command", |ui| {
            ui.update(|_, cx| {
                session
                    .read(cx)
                    .screen_snapshot_text(150)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .last()
                    .is_some_and(|l| l.trim().ends_with(&command))
            })
        });
        ui.update(|w, cx| w.press("enter", cx));
        wait(&mut ui, "su requests its password", |ui| {
            ui.update(|_, cx| {
                session
                    .read(cx)
                    .screen_snapshot_text(150)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .last()
                    .is_some_and(|l| {
                        if sudo {
                            l.trim().starts_with("[sudo]") && l.trim().ends_with(':')
                        } else {
                            l.trim() == "Password:"
                        }
                    })
            })
        });
        if confirm {
            wait(
                &mut ui,
                "saved credential shown for a manually submitted command",
                |ui| ui.debug_bounds("terminal-password-assist").is_some(),
            );
            ui.update(|w, cx| w.press("escape", cx));
            wait(&mut ui, "Escape hides the pending password", |ui| {
                ui.debug_bounds("terminal-password-assist").is_none()
            });
            ui.update(|w, cx| w.press("up", cx));
            wait(&mut ui, "reopen after dismissal", |ui| {
                ui.debug_bounds("terminal-password-assist").is_some()
            });
            if manual {
                type_command(&mut ui,&alternate);
                wait(&mut ui,"typing manually dismisses the picker without accepting a saved password",
                    |ui|ui.debug_bounds("terminal-password-assist").is_none());
                ui.update(|w,cx|w.press("enter",cx));
            } else if mode == "picker" && !sudo {
                assert!(
                    ui.debug_bounds("terminal-password-option-2").is_none(),
                    "identical passwords are listed only once"
                );
                click(&mut ui, "terminal-password-option-1");
            } else {
                assert!(
                    ui.debug_bounds("terminal-password-option-0").is_none(),
                    "only the host hint is shown"
                );
                ui.update(|w, cx| w.press("enter", cx));
            }
            if sudo {
                wait(
                    &mut ui,
                    "sudo rejected the obsolete saved credential and requests confirmation again",
                    |ui| {
                        ui.debug_bounds("terminal-password-assist").is_some()
                            && ui.update(|_, cx| {
                                session
                                    .read(cx)
                                    .screen_snapshot_text(150)
                                    .contains("Sorry, try again")
                            })
                    },
                );
                replace_saved(&mut ui, &password);
                ui.update(|w, cx| w.press("enter", cx));
            }
            wait(
                &mut ui,
                "authenticated command returned to real shell",
                |ui| {
                    ui.update(|_, cx| {
                        let s = session.read(cx);
                        s.engine.idle_prompt_visible()
                            && s.screen_snapshot_text(150)
                                .lines()
                                .filter(|l| l.trim() == target)
                                .count()
                                > before
                    })
                },
            );
        } else {
            assert!(ui.debug_bounds("terminal-password-assist").is_none());
            ui.update(|w, cx| w.press("ctrl-c", cx));
            wait(&mut ui, "cancelled password prompt", |ui| {
                ui.update(|_, cx| session.read(cx).engine.idle_prompt_visible())
            });
        }
        assert!(!ui.update(|_, cx| session
            .read(cx)
            .screen_snapshot_text(40)
            .contains(&password)));
    }
    drop(ui);
    app.quit();
}

#[::core::prelude::v1::test]
fn password_assist_settings_select_all_three_modes_and_reopen_without_resetting_picker() {
    use crate::runtime::settings_runtime::SettingsRuntime;
    use crate::shell::ui_test_support::scroll_click;
    let dir = tempfile::tempdir().unwrap();
    let mut seed = SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    seed.update_settings(|s| s.terminal_settings.password_prompt_assist = "picker".to_string())
        .unwrap();
    let (mut app, shell, mut main) = window(dir.path());
    let handle = main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.open_settings(w, cx);
            s.settings_window(cx).unwrap()
        })
    });
    let mut settings = VisualTestContext::from_window(handle, &app);
    settings.update(|w, cx| w.render_frame(cx));
    click(&mut settings,"settings-search-open");settings.simulate_input("password prompt assist");
    settings.run_until_parked();settings.update(|w,cx|w.render_frame(cx));
    click(&mut settings,"settings-search-hit-terminal-password-prompt-assist");
    wait(&mut settings,"search jumps to the actual password mode",|ui|{
        ui.debug_bounds("terminal-password-prompt-assist").zip(ui.debug_bounds("settings-scroll-pane"))
            .is_some_and(|(row,scroll)|row.top()>=scroll.top() && row.bottom()<=scroll.bottom())
    });
    for (index, mode) in [(0, "off"), (1, "hint"), (2, "picker")] {
        if index==0 {
            settings.simulate_keystrokes("enter");
            settings.update(|w,cx|w.render_frame(cx));
        } else {
            scroll_click(&mut settings,"term-password-assist");
        }
        let selector: &'static str =
            Box::leak(format!("term-password-assist-popover-option-{index}").into_boxed_str());
        click(&mut settings, selector);
        assert_eq!(
            SettingsRuntime::open_in_dir(dir.path().into())
                .unwrap()
                .settings()
                .terminal_settings
                .password_prompt_assist,
            mode
        );
    }
    drop(settings);
    drop(main);
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated loopback OpenSSH group credentials fixture"]
fn group_form_credentials_authenticate_a_saved_child_on_real_openssh() {
    use crate::chrome::vault::aside::{group_protocols::{SSH_PASS,AUTH},KEY_GROUP_USER,KEY_GROUP_PORT};
    use crate::shell::ui_test_support::scroll_click;
    let root=tempfile::tempdir().unwrap();
    let (mut app,shell,mut ui)=window(root.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let port=std::env::var("NETCATTY_SU_TEST_PORT").unwrap();
    let password=std::env::var("NETCATTY_SU_TEST_PASSWORD").unwrap();
    ui.update(|w,cx|shell.update(cx,|s,cx|{
        let vault=s.vault_runtime.as_mut().unwrap();
        let mut payload=vault.payload().clone();
        payload.custom_groups=vec!["Team".into(),"Team/Child".into()];
        payload.hosts=vec![Host{id:"group-child".into(),label:"Group child".into(),hostname:"127.0.0.1".into(),group:Some("Team/Child".into()),username:String::new(),..Default::default()}];
        vault.replace_payload(payload).unwrap();
        s.groups=vault.to_ui_host_groups();s.set_active_tab_id(VAULT_TAB_ID.into());s.vault_view_mode=VaultViewMode::Grid;
        s.open_group_form("Team",w,cx);
    }));
    ui.update(|w,cx|w.render_frame(cx));
    scroll_click(&mut ui,"group-protocol-add");
    ui.update(|w,cx|{
        for (k,v) in [(KEY_GROUP_PORT,port.as_str()),(KEY_GROUP_USER,"testuser"),(SSH_PASS,password.as_str()),(AUTH,"Password")]{
            UiInputRegistry::set_value(k,v,w,cx);
        }
        w.render_frame(cx);
    });
    click(&mut ui,"group-details-save-btn");
    ui.update(|_,cx|shell.update(cx,|s,_|{
        assert!(s.vault_aside.is_none());
        s.vault_runtime=Some(s.vault_runtime.as_ref().unwrap().reopen().unwrap());
        assert!(s.vault_runtime.as_ref().unwrap().find_domain_host("group-child").unwrap().password.is_none());
    }));
    let (tab,session)=open(&shell,&mut ui,"group-child");
    wait(&mut ui,"group child reached the real server",|ui|ui.debug_bounds(add_key).is_some());
    click(&mut ui,add_key);
    wait(&mut ui,"OpenSSH accepted the group's password",|ui|ui.update(|_,cx|session.read(cx).engine.idle_prompt_visible()));
    ui.update(|w,cx|{
        let s=shell.read(cx);let workspace=s.workspace_controller.get_workspace(&tab).unwrap().read(cx);
        let focus=workspace.panes[&session.read(cx).session_id].read(cx).focus_handle.clone();
        w.focus(&focus,cx);w.render_frame(cx);
    });
    type_command(&mut ui,"id -un");
    ui.update(|w,cx|w.press("enter",cx));
    wait(&mut ui,"group account identified by the server",|ui|ui.update(|_,cx|session.read(cx).screen_snapshot_text(100).lines().any(|line|line.trim()=="testuser")));
    app.quit();
}

#[::core::prelude::v1::test]
fn actual_silent_ssh_handshake_counts_down_the_saved_host_auth_timeout(){
    let root=tempfile::tempdir().unwrap();let (app,shell,mut ui)=window(root.path());
    let rt=ui.update(|_,cx|TokioRuntime::handle(cx));
    let listener=rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1",0))).unwrap();
    let port=listener.local_addr().unwrap().port();
    let server=rt.spawn(async move{let (_stream,_)=listener.accept().await.unwrap();std::future::pending::<()>().await;});
    let id=store(&shell,&mut ui,port);
    ui.update(|_,cx|shell.update(cx,|s,_|{
        let store=s.vault_runtime.as_mut().unwrap();
        let mut h=store.find_domain_host(&id).unwrap().clone();
        h.ssh_auth_ready_timeout_seconds=Some(4);h.ssh_tcp_connect_timeout_seconds=Some(7);
        store.upsert_host(h).unwrap();
    }));
    let (_,session)=open(&shell,&mut ui,&id);
    wait(&mut ui,"real server accepted TCP, showing the requested four seconds",|u|u.debug_bounds("terminal-connection-countdown-4").is_some());
    let spinner = ui.debug_bounds("terminal-connection-status-spinner").unwrap();
    let countdown = ui.debug_bounds("terminal-connection-countdown-4").unwrap();
    assert_eq!(spinner.size, gpui_kit::size(gpui_kit::px(12.), gpui_kit::px(12.)));
    assert_eq!(countdown.left() - spinner.right(), gpui_kit::px(8.));
    assert_eq!(spinner.top() - countdown.top(), gpui_kit::px(2.));
    wait(&mut ui,"countdown moves without another server byte",|u|u.debug_bounds("terminal-connection-countdown-3").is_some());
    wait(&mut ui,"real handshake expires",|u|u.read(|cx|matches!(session.read(cx).status,SessionStatus::Error|SessionStatus::Disconnected)));
    assert!(ui.read(|cx|session.read(cx).connection_logs.iter().any(|l|l.to_lowercase().contains("timed out"))));
    server.abort();app.quit();
}
#[::core::prelude::v1::test]
#[ignore="requires the established loopback OpenSSH test service"]
fn detected_ssh_host_icon_survives_an_application_restart() {
    let root=tempfile::tempdir().unwrap();
    let id;
    {
        let (app,shell,mut ui)=window(root.path());
        let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        id=store(&shell,&mut ui,22222);
        ui.update(|_,cx|shell.update(cx,|s,_|{
            let vault=s.vault_runtime.as_mut().unwrap();
            let mut host=vault.find_domain_host(&id).unwrap().clone();
            host.username="testuser".into();host.distro=None;host.manual_distro=None;
            let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD")
                .unwrap_or_else(|_| "netcatty-test-pw".into());
            vault.save_host_form_with_password(host, Some(password)).unwrap();
        }));
        let (_,session)=open(&shell,&mut ui,&id);
        wait(&mut ui,"first use key for icon test",|ui|ui.debug_bounds(add_key).is_some());
        click(&mut ui,add_key);
        wait(&mut ui,"detected Alpine saved and visible in Vault",|ui|ui.read(|cx|{
            let s=shell.read(cx);
            session.read(cx).distro.as_deref()==Some("alpine") && s.host_by_id(&id).is_some_and(|h|h.distro=="alpine")
            && s.vault_runtime.as_ref().unwrap().find_domain_host(&id).unwrap().distro.as_deref()==Some("alpine")
        }));
        app.quit();
    }
    let (app,shell,mut ui)=window(root.path());
    ui.update(|w,cx|{
        netcatty_terminal::distro_avatar::set_host_logo_test_assets(crate::assets::AppAssets,cx);
        w.render_frame(cx);
    });
    ui.read(|cx|assert_eq!(shell.read(cx).host_by_id(&id).unwrap().distro,"alpine"));
    wait(&mut ui,"Alpine SVG and its brand color are drawn in the reopened host list",|ui|ui.debug_bounds("host-brand-alpine-0d597f").is_some());
    app.quit();
}

#[::core::prelude::v1::test]
fn credential_owner_uses_the_dialed_host_and_rejects_a_group_port_edited_during_login() {
    use netcatty_domain::models::GroupConfig;
    let profile = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (mut app, shell, mut ui) = window(profile.path());
    let group = "Operations";
    let config = |port| GroupConfig {
        path: group.into(),
        port: Some(port),
        ..Default::default()
    };
    let host = Host {
        id: "host-in-group".into(),
        label: "Manual login".into(),
        hostname: "127.0.0.1".into(),
        group: Some(group.into()),
        ..Default::default()
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            vault.create_group(group).unwrap();
            vault
                .save_group_settings(group, group, Some(config(port)))
                .unwrap();
            vault.upsert_host(host.clone()).unwrap();
            s.insert_host_in_group(
                crate::runtime::vault_runtime::domain_host_to_ui(&host),
                group,
            );
        })
    });
    let (tab, session) = open(&shell, &mut ui, &host.id);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let sid = session.read(cx).session_id.clone();
            assert_eq!(
                s.saved_ssh_login_owner(&sid, &host.hostname, port, cx)
                    .unwrap()
                    .id,
                host.id
            );
            assert!(s
                .saved_ssh_login_owner(&sid, "other.invalid", port, cx)
                .is_err());
            let new_port = if port == 2222 { 2223 } else { 2222 };
            s.vault_runtime
                .as_mut()
                .unwrap()
                .save_group_settings(group, group, Some(config(new_port)))
                .unwrap();
            assert!(s
                .saved_ssh_login_owner(&sid, &host.hostname, port, cx)
                .is_err());
            assert!(s
                .saved_ssh_login_owner(&sid, &host.hostname, new_port, cx)
                .is_err());
            s.close_tab(&tab, cx);
        })
    });
    app.quit();
}

#[::core::prelude::v1::test]
#[ignore = "requires the isolated OpenSSH service with local forwarding enabled"]
fn saving_an_inherited_jump_login_updates_only_its_saved_host() {
    use netcatty_domain::models::{GroupConfig, HostChainConfig};
    let profile = tempfile::tempdir().unwrap();
    let (mut app, shell, mut ui) = window(profile.path());
    let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
    let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
    let hop = Host {
        id: "saved-hop".into(),
        label: "Bastion".into(),
        hostname: "127.0.0.1".into(),
        group: Some("Bastions".into()),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Password),
        auth_policy_version: Some(1),
        ..Default::default()
    };
    let target = Host {
        id: "saved-destination".into(),
        label: "Destination".into(),
        hostname: "127.0.0.1".into(),
        port: Some(22),
        group: Some("Servers".into()),
        username: "testuser".into(),
        auth_method: Some(HostAuthMethod::Password),
        auth_policy_version: Some(1),
        ..Default::default()
    };
    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            let vault = s.vault_runtime.as_mut().unwrap();
            for config in [
                GroupConfig {
                    path: "Bastions".into(),
                    port: Some(22222),
                    ..Default::default()
                },
                GroupConfig {
                    path: "Servers".into(),
                    host_chain: Some(HostChainConfig {
                        host_ids: vec![hop.id.clone()],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ] {
                vault.create_group(&config.path).unwrap();
                vault
                    .save_group_settings(&config.path, &config.path, Some(config.clone()))
                    .unwrap();
            }
            vault.upsert_host(hop.clone()).unwrap();
            vault
                .save_edited_host(target.clone(), Some(Some(password.clone())))
                .unwrap();
            for host in [&hop, &target] {
                s.insert_host_in_group(
                    crate::runtime::vault_runtime::domain_host_to_ui(host),
                    host.group.as_deref().unwrap(),
                );
            }
        })
    });
    let (tab, session) = open(&shell, &mut ui, &target.id);
    let mut submitted = false;
    wait(
        &mut ui,
        "both SSH handshakes complete after saving only the requested bastion password",
        |ui| {
            if ui
                .debug_bounds(add_key)
                .is_some()
            {
                click(ui, add_key);
            } else if ui.debug_bounds("connection-password-input").is_some() && !submitted {
                click(ui, "connection-password-input");
                ui.simulate_input(&password);
                click(ui, "connection-auth-save-menu");
                click(ui, "connection-auth-continue-save");
                submitted = true;
            }
            ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
        },
    );
    assert!(submitted);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let reopened = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
            let saved = reopened.find_domain_host(&hop.id).unwrap();
            assert_eq!(saved.port, None);
            assert_eq!(saved.identity_id.as_deref(), Some(""));
            assert_eq!(saved.save_password, Some(true));
            assert_eq!(
                reopened.find_domain_host(&target.id).unwrap().identity_id,
                None
            );
            assert!(reopened
                .load_secret(&format!("host:password:{}", hop.id))
                .unwrap()
                .is_some_and(|v| v == password));
            s.vault_runtime = Some(reopened);
            s.close_tab(&tab, cx);
        })
    });
    let (_, session) = open(&shell, &mut ui, &target.id);
    wait(
        &mut ui,
        "a new two-hop connection uses the stored bastion credential",
        |ui| {
            assert!(ui.debug_bounds("connection-password-input").is_none());
            ui.read(|cx| session.read(cx).status == SessionStatus::Connected)
        },
    );
    app.quit();
}
