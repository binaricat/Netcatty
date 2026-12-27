use super::*;
use netcatty_terminal::backend::{TerminalAuthKeyOption, TerminalAuthMethod};
use netcatty_terminal::view::TerminalLoginSelection;
use netcatty_terminal::TerminalPrompt;

#[derive(Default)]
pub(super) struct Login {
    inputs: Vec<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    revealed: Vec<bool>,
    method: TerminalAuthMethod,
    key: Option<String>,
    keys: Vec<TerminalAuthKeyOption>,
    key_menu: bool,
    submit_menu: bool,
    error: Option<String>,
}
impl Login {
    pub(super) fn form(&self, cx: &App) -> AuthDialogUiProps<'_> {
        AuthDialogUiProps {
            can_submit: match self.method {
                TerminalAuthMethod::Password => self.inputs.get(1).is_some_and(|i| !i.read(cx).value().is_empty()),
                TerminalAuthMethod::Key | TerminalAuthMethod::Certificate => self.key.is_some(),
            },
            method: self.method,
            keys: &self.keys,
            selected_key_id: self.key.as_deref(),
            key_dropdown_open: self.key_menu,
            submit_menu_open: self.submit_menu,
            retry_message: self.error.as_deref(),
            ..Default::default()
        }
    }
    pub(super) fn inputs(&self) -> &[Entity<InputState>] {
        &self.inputs[..self.inputs.len().min(2)]
    }
    pub(super) fn revealed(&self) -> &[bool] {
        &self.revealed[..self.revealed.len().min(2)]
    }
}
impl NetcattyShell {
    pub(super) fn prepare_probe_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(probe) = self.host_probe.as_ref() else {
            return;
        };
        let Some(TerminalPrompt::Password { username, reason, .. }) = &probe.key_prompt else {
            return;
        };
        if !probe.login.inputs.is_empty() {
            return;
        }
        let name = username.clone();
        let reason = *reason;
        let keys = self.vault_login_keys();
        let login = &mut self.host_probe.as_mut().unwrap().login;
        use netcatty_domain::ssh_login::LoginPromptReason;
        let messages = netcatty_ui::i18n::Messages::current(cx);
        login.error = match reason {
            LoginPromptReason::Missing => None,
            LoginPromptReason::Rejected => Some(messages.text("terminal.auth.retryMessage").into()),
            LoginPromptReason::Unavailable => Some(messages.text("hostConnectionTest.credentialsUnavailable").into()),
        };
        login.keys = keys;
        // The shared dialog consumes username and one secret field. Keep
        // password and key passphrase drafts (including visibility) separate.
        login.revealed = vec![true, false, false];
        let m = netcatty_ui::i18n::Messages::current(cx);
        for (label, secret, initial) in [
            ("terminal.auth.username.placeholder", false, name.clone()),
            ("terminal.auth.password.placeholder", true, String::new()),
            ("terminal.auth.passphrase.placeholder", true, String::new()),
        ] {
            let input = cx.new(|cx| {
                let mut input = InputState::new(w, cx).placeholder(m.text(label));
                if secret {
                    input = input.masked(true);
                }
                input.set_value(initial, w, cx);
                input
            });
            login.subscriptions.push(cx.subscribe_in(
                &input,
                w,
                |s, _, event: &InputEvent, w, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        s.handle_probe_login(TerminalChromeAction::SubmitPrompt, w, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ));
            login.inputs.push(input);
        }
        login.inputs[usize::from(!name.is_empty())]
            .read(cx)
            .focus_handle(cx)
            .focus(w, cx);
    }

    pub(super) fn handle_probe_login(
        &mut self,
        action: TerminalChromeAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(probe) = self.host_probe.as_mut() else {
            return;
        };
        let Some(TerminalPrompt::Password {
            username,
            hostname,
            port,
            respond,
            ..
        }) = &probe.key_prompt
        else {
            return;
        };
        let login = &mut probe.login;
        let Some(secret) = login.inputs.get(1) else {
            return;
        };
        match action {
            TerminalChromeAction::SelectAuthMethod(next) => {
                login.method.switch_login_tab(
                    next,
                    &mut login.inputs,
                    &mut login.revealed,
                    &login.keys,
                    login.key.as_deref(),
                );
                login.key_menu = false;
                login.submit_menu = false;
            }
            TerminalChromeAction::ToggleAuthKeyDropdown => {
                login.key_menu = !login.key_menu;
                login.submit_menu = false;
            }
            TerminalChromeAction::SelectAuthKey(id) => {
                let Some(key) = login.keys.iter().find(|key| key.id == id) else {
                    return;
                };
                if login.method == TerminalAuthMethod::Password { return; }
                // Resolve only the chosen key. Never reuse another key's typed passphrase.
                let value = self.vault_runtime.as_ref().and_then(|vault| {
                    let selected = vault.payload().keys.iter().find(|k| k.id == id)?;
                    crate::shell::ssh_login::selected_key_passphrase(vault, selected).ok().flatten()
                });
                login.revealed[1] = false;
                secret.update(cx, |input, cx| {
                    input.set_masked(true, w, cx);
                    input.set_value(value.unwrap_or_default(), w, cx);
                });
                login.method = if key.is_certificate {
                    TerminalAuthMethod::Certificate
                } else {
                    TerminalAuthMethod::Key
                };
                login.key = Some(id);
                login.key_menu = false;
            }
            TerminalChromeAction::ToggleAuthSubmitMenu => {
                login.submit_menu = !login.submit_menu;
                login.key_menu = false;
            }
            TerminalChromeAction::TogglePromptMask(index) => {
                if let Some((input, visible)) =
                    login.inputs.get(index).zip(login.revealed.get_mut(index))
                {
                    *visible = !*visible;
                    input.update(cx, |s, cx| s.set_masked(!*visible, w, cx));
                }
            }
            TerminalChromeAction::DismissPrompt => self.cancel_host_probe(),
            TerminalChromeAction::SubmitPrompt | TerminalChromeAction::SubmitAuth { .. } => {
                if respond.is_closed() {
                    return;
                }
                let value = secret.read(cx).value().to_string();
                if (login.method == TerminalAuthMethod::Password && value.is_empty())
                    || (login.method != TerminalAuthMethod::Password && login.key.is_none())
                {
                    return;
                }
                let entered = login.inputs[0].read(cx).value().trim().to_owned();
                let mut form = TerminalLoginSelection {
                    session_id: String::new(),
                    hostname: hostname.clone(),
                    port: *port,
                    previous_username: username.clone(),
                    username: if entered.is_empty() {
                        username.clone()
                    } else {
                        entered
                    },
                    method: login.method,
                    key_id: login.key.clone(),
                    identity_id: None,
                    secret: value,
                    remember: false,
                };
                let reply = respond.clone();
                let (credential, _) = match self.resolve_ssh_login_material(&mut form) {
                    Ok(material) => material,
                    Err(error) => {
                        self.host_probe.as_mut().unwrap().login.error = Some(error);
                        cx.notify();
                        return;
                    }
                };
                let answer = netcatty_domain::ssh_login::SshLogin {
                    username: form.username,
                    credential,
                    remember: false,
                };
                let probe = self.host_probe.as_mut().unwrap();
                if form.previous_username != answer.username {
                    let Some((host, mut config)) = probe.ssh_draft.take() else {
                        return;
                    };
                    if !crate::runtime::terminal_runtime::apply_login_to_endpoint(
                        &mut config,
                        &form.hostname,
                        form.port,
                        &answer,
                    ) {
                        return;
                    }
                    let logs = std::mem::take(&mut probe.logs);
                    let show = probe.show_logs;
                    let source = probe.source.clone();
                    self.cancel_host_probe();
                    let _ = reply.try_send(None);
                    self.start_ssh_host_probe(host, config, source, cx);
                    if let Some(probe) = &mut self.host_probe {
                        probe.logs = logs;
                        probe.show_logs = show;
                    }
                } else {
                    let _ = reply.try_send(Some(answer));
                    probe.login = Default::default();
                    probe.key_prompt = None;
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{Host, HostAuthMethod, KeyCategory, KeySource, KeyType, SshKey};
    fn until(
        ui: &mut VisualTestContext,
        label: &str,
        mut predicate: impl FnMut(&mut VisualTestContext) -> bool,
    ) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(16);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if predicate(ui) {
                return;
            }
            assert!(std::time::Instant::now() < end, "waiting for {label}");
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires the local isolated SSH fixture and generated test key"]
    fn live_test_host_inline_login_changed_account_password_or_key_does_not_save() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(dir.path());
        let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
        let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
        let path = std::env::var_os("NETCATTY_SSH_TEST_KEY")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../evidence/test-lab/id_ed25519"));
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.keys.push(SshKey {
                    id: "key-probe".into(),
                    label: "Test SSH key".into(),
                    key_type: KeyType::Ed25519,
                    key_size: None,
                    private_key: String::new(),
                    public_key: None,
                    certificate: None,
                    passphrase: None,
                    save_passphrase: None,
                    source: KeySource::Reference,
                    category: KeyCategory::Key,
                    created: 0,
                    file_path: Some(path.to_string_lossy().into_owned()),
                    order: None,
                    extras: Default::default(),
                });
                vault.replace_payload(payload).unwrap();
            });
        });
        for (index, auth) in ["password", "key"].iter().enumerate() {
            let host = Host {
                id: format!("probe-{auth}"),
                label: format!("Test {auth}"),
                hostname: "127.0.0.1".into(),
                username: if index == 0 {
                    "previous-account"
                } else {
                    "testuser"
                }
                .into(),
                port: Some(22222),
                auth_method: Some(HostAuthMethod::Password),
                auth_policy_version: Some(1),
                ..Default::default()
            };
            let id = host.id.clone();
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.vault_runtime
                        .as_mut()
                        .unwrap()
                        .upsert_host(host.clone())
                        .unwrap();
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&host),
                        "",
                    );
                    s.open_edit_host_aside(&id, w, cx);
                })
            });
            ui.update(|w, cx| w.render_frame(cx));
            click(&mut ui, "host-aside-test-btn");
            if index == 0 {
                until(&mut ui, "host fingerprint", |ui| {
                    ui.debug_bounds(add_key)
                        .is_some()
                });
                click(&mut ui, add_key);
            }
            until(&mut ui, "inline SSH login", |ui| {
                ui.debug_bounds("connection-password-input").is_some()
            });
            if index == 0 {
                click(&mut ui, "connection-username-input");
                ui.simulate_keystrokes(if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                });
                ui.simulate_input("testuser");
                click(&mut ui, "connection-password-input");
                ui.simulate_input(&password);
                ui.simulate_keystrokes("enter");
            } else {
                click(&mut ui, "connection-auth-key-method");
                click(&mut ui, "connection-auth-key-menu");
                click(&mut ui, "connection-auth-key-key-probe");
                click(&mut ui, "connection-auth-save-menu");
                click(&mut ui, "connection-auth-continue-save");
            }
            until(&mut ui, "SSH probe completed", |ui| {
                ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .host_probe
                        .as_ref()
                        .and_then(|p| p.report.as_ref())
                        .is_some()
                })
            });
            ui.update(|_, cx| {
                let s = shell.read(cx);
                let p = s.host_probe.as_ref().unwrap();
                assert!(
                    p.report.as_ref().unwrap().ok,
                    "{:?}",
                    p.report.as_ref().unwrap().error
                );
                assert!(p.logs.iter().all(|line| !line.contains(&password)));
                let vault = s.vault_runtime.as_ref().unwrap();
                let saved = vault.find_domain_host(&id).unwrap();
                assert_eq!(saved.username, host.username);
                assert!(saved.identity_file_id.is_none());
                assert!(vault
                    .load_secret(&format!("host:password:{id}"))
                    .unwrap()
                    .is_none());
            });
            click(&mut ui, close_dialog);
        }
        app.quit();
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires a loopback SSH server trusting the isolated test user certificate"]
    fn live_host_test_chooses_signed_user_certificate_and_unlocks_key_without_saving() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(dir.path());
        let add_key = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        let close_dialog = crate::shell::ui_test_support::connection_action(&mut ui, "common.close");
        let port = std::env::var("NETCATTY_PROBE_CERT_PORT")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let key = std::env::var("NETCATTY_PROBE_CERT_KEY").unwrap();
        let cert =
            std::fs::read_to_string(std::env::var("NETCATTY_PROBE_CERT_FILE").unwrap()).unwrap();
        let pass = std::env::var("NETCATTY_PROBE_CERT_PHRASE").unwrap();
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.keys.push(SshKey {
                    id: "cert-probe".into(),
                    label: "Signed fixture".into(),
                    key_type: KeyType::Ed25519,
                    key_size: None,
                    private_key: String::new(),
                    public_key: None,
                    certificate: Some(cert),
                    passphrase: None,
                    save_passphrase: None,
                    source: KeySource::Reference,
                    category: KeyCategory::Certificate,
                    created: 0,
                    file_path: Some(key),
                    order: None,
                    extras: Default::default(),
                });
                let host = Host {
                    id: "signed-host".into(),
                    label: "Certificate login".into(),
                    hostname: "127.0.0.1".into(),
                    username: "testuser".into(),
                    port: Some(port),
                    auth_method: Some(HostAuthMethod::Password),
                    auth_policy_version: Some(1),
                    ..Host::default()
                };
                payload.hosts.push(host.clone());
                vault.replace_payload(payload).unwrap();
                s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
                s.open_edit_host_aside(&host.id, w, cx);
            })
        });
        ui.update(|w, cx| w.render_frame(cx));
        click(&mut ui, "host-aside-test-btn");
        until(&mut ui, "host fingerprint", |ui| {
            ui.debug_bounds(add_key)
                .is_some()
        });
        click(&mut ui, add_key);
        until(&mut ui, "inline login", |ui| {
            ui.debug_bounds("connection-password-input").is_some()
        });
        click(&mut ui, "connection-auth-key-method");
        click(&mut ui, "connection-auth-key-menu");
        click(&mut ui, "connection-auth-key-cert-probe");
        click(&mut ui, "connection-password-input");
        ui.simulate_input(&pass);
        ui.simulate_keystrokes("enter");
        until(&mut ui, "certificate check completed", |ui| {
            ui.update(|_, cx| {
                shell
                    .read(cx)
                    .host_probe
                    .as_ref()
                    .and_then(|p| p.report.as_ref())
                    .is_some()
            })
        });
        ui.update(|_, cx| {
            let shell = shell.read(cx);
            let probe = shell.host_probe.as_ref().unwrap();
            assert!(
                probe.report.as_ref().unwrap().ok,
                "{:?}",
                probe.report.as_ref().unwrap().error
            );
            assert!(probe.logs.iter().all(|line| !line.contains(&pass)));
            let v = shell.vault_runtime.as_ref().unwrap();
            assert!(v
                .find_domain_host("signed-host")
                .unwrap()
                .identity_file_id
                .is_none());
            assert!(v
                .load_secret("key:cert-probe:passphrase")
                .unwrap()
                .is_none());
        });
        click(&mut ui, close_dialog);
        app.quit();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod retry_tests;
