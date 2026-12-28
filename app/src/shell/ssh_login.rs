//! Resolve SSH credentials only after the user selects or submits a login.
use super::*;
use netcatty_domain::{
    models::{HostAuthMethod, IdentityAuthMethod, KeyCategory},
    ssh_login::{LoginCredential, SshLogin},
};
use netcatty_terminal::{
    backend::{TerminalAuthIdentityOption, TerminalAuthKeyOption, TerminalAuthMethod},
    view::TerminalLoginSelection,
};

/// The re-entry dialog and initial connection must both respect explicit
/// opt-outs. Only references may reuse a matching file credential.
pub(super) fn selected_key_passphrase(
    vault: &VaultRuntime,
    key: &netcatty_domain::models::SshKey,
) -> Result<Option<String>, String> {
    if key.save_passphrase == Some(false) {
        return Ok(None);
    }
    let mut value = key.passphrase.clone();
    if value.is_none() {
        value = vault.load_secret(&format!("key:{}:passphrase", key.id))
            .map_err(|e| e.to_string())?;
    }
    if value.is_none() && key.source == netcatty_domain::models::KeySource::Reference {
        if let Some(path) = key.file_path.as_deref().filter(|s| !s.trim().is_empty()) {
            value = vault.remembered_file_passphrase(path, &vault.payload().keys)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(value.filter(|p| !p.is_empty() &&
        !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(p))))
}

impl NetcattyShell {
    pub(super) fn vault_login_keys(&self) -> Vec<TerminalAuthKeyOption> {
        let Some(vault) = &self.vault_runtime else {return Vec::new();};
        vault.payload().keys.iter()
            .filter(|key| key.category == KeyCategory::Key
                || key.certificate.as_ref().is_some_and(|value| !value.trim().is_empty()))
            .map(|key| TerminalAuthKeyOption {
                id: key.id.clone(), label: key.label.clone(), key_type: key.key_type.as_str().into(),
                is_certificate: key.certificate.as_deref().is_some_and(|s| !s.trim().is_empty()),
                passphrase: None,
            })
            .collect()
    }

    pub(super) fn vault_password_identities(&self) -> Vec<TerminalAuthIdentityOption> {
        let Some(vault) = &self.vault_runtime else {return Vec::new();};
        vault.payload().identities.iter()
            .filter(|identity| identity.auth_method == IdentityAuthMethod::Password && !identity.username.trim().is_empty())
            .filter(|identity| vault.identity_password(identity).ok().flatten().is_some_and(|password|
                !password.is_empty() && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&password))))
            .map(|identity| TerminalAuthIdentityOption {
                id: identity.id.clone(), label: identity.label.clone(), username: identity.username.clone(),
            })
            .collect()
    }

    pub(super) fn resolve_ssh_login_material(&self,form:&mut TerminalLoginSelection)->Result<(LoginCredential,Option<String>),String>{
        let vault=self.vault_runtime.as_ref();
        let mut selected_identity = None;
        let credential = match form.method {
            TerminalAuthMethod::Password => {
                let password = if let Some(id) = form.identity_id.as_deref() {
                    let owner = vault.ok_or("Vault is unavailable")?;
                    let identity = owner
                        .payload()
                        .identities
                        .iter()
                        .find(|i| {
                            i.id == id
                                && i.username == form.username
                                && i.auth_method == IdentityAuthMethod::Password
                        })
                        .ok_or("Saved identity is unavailable")?;
                    selected_identity = Some(id.to_owned());
                    owner
                        .identity_password(identity)
                        .map_err(|e| e.to_string())?
                        .filter(|s| !s.is_empty() && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(s)))
                        .ok_or("The selected identity has no available password")?
                } else {
                    std::mem::take(&mut form.secret)
                };
                LoginCredential::Password(password)
            }
            TerminalAuthMethod::Key | TerminalAuthMethod::Certificate => {
                let id = form.key_id.as_deref().ok_or("Select an SSH key")?;
                let owner = vault.ok_or("Vault is unavailable")?;
                let mut key = owner
                    .payload()
                    .keys
                    .iter()
                    .find(|k| k.id == id)
                    .cloned()
                    .ok_or("Selected SSH key is unavailable")?;
                let reference = key.source == netcatty_domain::models::KeySource::Reference;
                let available = if reference {
                    key.file_path.as_deref().is_some_and(|path| !path.trim().is_empty())
                } else {
                    !key.private_key.trim().is_empty()
                        && !netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(&key.private_key))
                };
                if !available {
                    return Err("The selected key has no available private key".into());
                }
                key.certificate = key.certificate.filter(|s| !s.trim().is_empty());
                if form.method == TerminalAuthMethod::Certificate && key.certificate.is_none() {
                    return Err("The selected certificate is unavailable".into());
                }
                if key.certificate.is_some() {
                    form.method = TerminalAuthMethod::Certificate;
                }
                key.passphrase = if !form.secret.is_empty() {
                    Some(std::mem::take(&mut form.secret))
                } else {
                    selected_key_passphrase(owner, &key)?
                };
                LoginCredential::Key(Box::new(key))
            }
        };
        Ok((credential,selected_identity))
    }

    fn saved_ssh_login_owner(
        &self,
        session_id: &str,
        hostname: &str,
        port: u16,
        cx: &App,
    ) -> Result<&netcatty_domain::models::Host, String> {
        let sessions = &self.workspace_controller.sessions;
        let spec = sessions
            .session_launch_spec(session_id)
            .ok_or("The terminal has closed")?;
        let dial = match spec {
            TerminalLaunchSpec::Ssh(config) => Some(config),
            TerminalLaunchSpec::Mosh(config) => config.ssh.as_deref(),
            TerminalLaunchSpec::EternalTerminal(config) => config.ssh.as_deref(),
            _ => None,
        }
        .ok_or("No SSH login for this terminal")?;
        let mut endpoints = std::iter::once(dial)
            .chain(&dial.jump_chain)
            .filter(|hop| hop.hostname.eq_ignore_ascii_case(hostname) && hop.port == port);
        let owner = endpoints
            .next()
            .and_then(|hop| hop.vault_host_id.as_deref())
            .ok_or("Cannot identify which saved host requested credentials")?;
        if endpoints.next().is_some() {
            return Err("Multiple saved hosts match this login request".into());
        }
        let tab = self.tabs.iter().find(|t| {
            self.workspace_controller
                .get_workspace(&t.id)
                .is_some_and(|ws| ws.read(cx).has_session(session_id))
        });
        let workspace = if dial.vault_host_id.as_deref() == Some(owner) {
            tab.map(|t| t.id.as_str()).unwrap_or("")
        } else {
            ""
        };
        let current = self
            .resolved_session_host(workspace, owner)
            .ok_or("The saved host was removed")?;
        if !current.hostname.eq_ignore_ascii_case(hostname)
            || super::host_protocol::ssh_dial_port(&current) != port
        {
            return Err("The saved host connection settings have changed".into());
        }
        self.vault_runtime
            .as_ref()
            .and_then(|v| v.find_domain_host(owner))
            .ok_or_else(|| "The saved host was removed".into())
    }

    pub(super) fn saved_retry_password(
        &self,
        session_id: &str,
        hostname: &str,
        port: u16,
        username: &str,
        cx: &App,
    ) -> Option<String> {
        let session = self.workspace_controller.sessions.get_session(session_id)?;
        let session = session.read(cx);
        if session.is_ephemeral {
            return None;
        }
        let host = self
            .saved_ssh_login_owner(session_id, hostname, port, cx)
            .ok()?;
        if host.save_password == Some(false)
            || host.identity_id.as_deref().is_some_and(|id| !id.is_empty())
            || host.username != username
        {
            return None;
        }
        let password = self.resolve_host_password(&host.id)?;
        netcatty_domain::credentials::sanitize_credential_value(Some(&password))
    }

    pub(super) fn resolve_ssh_login(
        &mut self,
        mut form: TerminalLoginSelection,
        cx: &mut Context<Self>,
    ) -> Result<Option<SshLogin>, String> {
        if let Some(reason) = self.session_execution_error(&form.session_id, cx) {
            return Err(reason.into());
        }
        let (credential,selected_identity)=self.resolve_ssh_login_material(&mut form)?;
        if form.remember {
            let session = self
                .workspace_controller
                .sessions
                .get_session(&form.session_id)
                .ok_or("The terminal has closed")?;
            let session = session.read(cx);
            if !session.is_ephemeral {
                let mut host = self.saved_ssh_login_owner(&form.session_id, &form.hostname, form.port, cx)?.clone();
                host.username = form.username.clone();
                host.auth_policy_version=Some(1);
                host.auth_method = Some(match form.method {
                    TerminalAuthMethod::Password => HostAuthMethod::Password,
                    TerminalAuthMethod::Key => HostAuthMethod::Key,
                    TerminalAuthMethod::Certificate => HostAuthMethod::Certificate,
                });
                host.identity_id = Some(selected_identity.clone().unwrap_or_default());
                host.identity_file_id = if form.method == TerminalAuthMethod::Password {
                    None
                } else {
                    form.key_id
                };
                let direct_password = match &credential {
                    LoginCredential::Password(secret) => {
                        host.save_password = Some(true);
                        selected_identity.is_none().then(|| secret.clone())
                    }
                    _ => None,
                };
                self.vault_runtime
                    .as_mut()
                    .unwrap()
                    .save_edited_host(host.clone(), Some(direct_password))
                    .map_err(|e| e.to_string())?;
                let refreshed = crate::runtime::vault_runtime::domain_host_to_ui(&host);
                for row in self
                    .ungrouped_hosts
                    .iter_mut()
                    .chain(self.groups.iter_mut().flat_map(|g| g.hosts.iter_mut()))
                {
                    if row.id == host.id {
                        *row = refreshed.clone();
                    }
                }
            }
        }
        let login = SshLogin {
            username: form.username,
            credential,
            remember: form.remember,
        };
        self.workspace_controller
            .sessions
            .remember_login_for_session(&form.session_id, &form.hostname, form.port, &login, selected_identity);
        if form.previous_username != login.username {
            // OpenSSH requires a new SSH connection to change the username.
            let shell = cx.weak_entity();
            let id = form.session_id;
            cx.defer(move |cx| {
                let _ = shell.update(cx, |s, cx| {
                    if let Some(reason) = s.session_execution_error(&id, cx) {
                        toast_error(reason, None);
                        return false;
                    }
                    s.workspace_controller.sessions.reconnect_session(&id, cx)
                });
            });
            return Ok(None);
        }
        Ok(Some(login))
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{Host, Identity, KeySource, KeyType, SshKey};
    use std::time::{Duration, Instant};
    fn until(
        ui: &mut VisualTestContext,
        label: &str,
        condition: impl Fn(&mut VisualTestContext) -> bool,
    ) {
        let end = Instant::now() + Duration::from_secs(12);
        loop {
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if condition(ui) {
                return;
            }
            assert!(Instant::now() < end, "{label}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires the local isolated SSH fixture and its generated test key"]
    fn native_ssh_save_changed_username_password_saved_identity_and_key_then_reopen() {
        let profile = tempfile::tempdir().unwrap();
        let (mut app, shell, mut ui) = window(profile.path());
        let password = std::env::var("NETCATTY_SSH_TEST_PASSWORD").unwrap();
        let add = crate::shell::ui_test_support::connection_action(&mut ui, "terminal.hostKey.addAndContinue");
        let key_file = std::env::var_os("NETCATTY_SSH_TEST_KEY")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../evidence/test-lab/id_ed25519"))
            .canonicalize()
            .expect("run the local SSH fixture");
        ui.update(|_, cx| {
            shell.update(cx, |s, _| {
                let vault = s.vault_runtime.as_mut().unwrap();
                let mut payload = vault.payload().clone();
                payload.keys.push(SshKey {
                    id: "fixture-key".into(),
                    label: "Local fixture".into(),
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
                    file_path: Some(key_file.to_string_lossy().to_string()),
                    order: None,
                    extras: Default::default(),
                });
                payload.identities.push(Identity {
                    id: "fixture-id".into(),
                    label: "Fixture account".into(),
                    username: "testuser".into(),
                    domain: None,
                    auth_method: IdentityAuthMethod::Password,
                    password: Some(password.clone()),
                    key_id: None,
                    created: 0,
                    order: None,
                    extras: Default::default(),
                });
                let usable = payload.identities.last().unwrap().clone();
                for (id, username, password) in [
                    ("no-password", "testuser", ""),
                    ("no-username", "  ", "unusable-fixture"),
                    ("unreadable", "testuser", "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA=="),
                ] {
                    payload.identities.push(Identity {
                        id: id.into(), label: id.into(), username: username.into(),
                        password: Some(password.into()), ..usable.clone()
                    });
                }
                vault.replace_payload(payload).unwrap();
            })
        });
        let connected = |ui: &mut VisualTestContext| {
            ui.update(|_, cx| {
                let s = shell.read(cx);
                s.workspace_controller
                    .focused_session_id(&s.active_tab_id, cx)
                    .and_then(|id| s.workspace_controller.sessions.get_session(&id))
                    .is_some_and(|t| {
                        t.read(cx).status == netcatty_terminal::SessionStatus::Connected
                    })
            })
        };
        for (index, which) in ["manual", "identity", "key"].iter().enumerate() {
            let id = format!("provided-{which}");
            let host = Host {
                id: id.clone(),
                label: id.clone(),
                hostname: "127.0.0.1".into(),
                port: (*which == "key").then_some(22222),
                group: (*which == "manual").then(|| "SSH lab".into()),
                extras: if *which == "identity" {
                    [("protocols".into(), serde_json::json!([{"protocol":"ssh", "port":22222}]))].into()
                } else {Default::default()},
                username: if which == &"manual" {
                    "unconfigured"
                } else {
                    "testuser"
                }
                .into(),
                auth_method: Some(HostAuthMethod::Password),
                auth_policy_version: Some(1),
                ..Default::default()
            };
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    if let Some(group) = host.group.as_deref() {
                        s.vault_runtime.as_mut().unwrap().create_group(group).unwrap();
                        s.vault_runtime.as_mut().unwrap().save_group_settings(group, group,
                            Some(netcatty_domain::models::GroupConfig { path: group.into(), port: Some(22222), ..Default::default() })
                        ).unwrap();
                    }
                    s.insert_host_in_group(
                        crate::runtime::vault_runtime::domain_host_to_ui(&host),
                        host.group.as_deref().unwrap_or_default(),
                    );
                    s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
                    s.handle_vault_action(VaultAction::ActivateHost(id.clone()), w, cx);
                })
            });
            if index == 0 {
                until(&mut ui, "first-use key", |ui| {
                    ui.debug_bounds(add)
                        .is_some()
                });
                click(&mut ui, add);
            }
            until(&mut ui, "credential selection", |ui| {
                ui.debug_bounds("connection-password-input").is_some()
            });
            match *which {
                "manual" => {
                    click(&mut ui, "connection-username-input");
                    ui.update(|w, cx| w.press("cmd-a", cx));
                    ui.simulate_input("testuser");
                    click(&mut ui, "connection-password-input");
                    ui.simulate_input(&password);
                }
                "identity" => {
                    click(&mut ui, "connection-auth-identity-menu");
                    assert!(ui.debug_bounds("connection-auth-identity-no-password").is_none());
                    assert!(ui.debug_bounds("connection-auth-identity-no-username").is_none());
                    assert!(ui.debug_bounds("connection-auth-identity-unreadable").is_none());
                    click(&mut ui, "connection-auth-identity-fixture-id");
                }
                "key" => {
                    click(&mut ui, "connection-auth-key-method");
                    click(&mut ui, "connection-auth-key-menu");
                    click(&mut ui, "connection-auth-key-fixture-key");
                    click(&mut ui, "connection-password-show");
                    assert!(ui.debug_bounds("connection-password-hide").is_some());
                    click(&mut ui, "connection-auth-password-method");
                    assert!(ui.debug_bounds("connection-password-show").is_some());
                    click(&mut ui, "connection-auth-key-method");
                    assert!(ui.debug_bounds("connection-password-hide").is_some());
                }
                _ => unreachable!(),
            }
            click(&mut ui, "connection-auth-save-menu");
            click(&mut ui, "connection-auth-continue-save");
            until(&mut ui, which, connected);
            ui.update(|_, cx| {
                shell.update(cx, |s, cx| {
                    let vault = s.vault_runtime.as_ref().unwrap().reopen().unwrap();
                    let saved = vault.find_domain_host(&id).unwrap();
                    assert_eq!(saved.username, "testuser");
                    assert_eq!(saved.port, (*which == "key").then_some(22222), "saving credentials must preserve the port source");
                    assert_eq!(
                        saved.identity_id.as_deref(),
                        Some(if which == &"identity" {
                            "fixture-id"
                        } else {
                            ""
                        })
                    );
                    assert_eq!(
                        saved.identity_file_id.as_deref(),
                        (which == &"key").then_some("fixture-key")
                    );
                    assert_eq!(
                        vault
                            .load_secret(&format!("host:password:{id}"))
                            .unwrap()
                            .as_deref(),
                        (which == &"manual").then_some(password.as_str())
                    );
                    s.vault_runtime = Some(vault);
                    s.close_tab(&s.active_tab_id.clone(), cx);
                })
            });
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.handle_vault_action(VaultAction::ActivateHost(id.clone()), w, cx)
                })
            });
            until(&mut ui, "new session uses saved choice", connected);
            ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab(&s.active_tab_id.clone(), cx)));
        }
        app.quit();
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod cancel_tests;
