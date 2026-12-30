//! Saved credentials offered at a user-initiated terminal password prompt.
use super::*;
use netcatty_domain::{credentials::sanitize_credential_value, models::IdentityAuthMethod};
use netcatty_terminal::view::PasswordCredential;

impl NetcattyShell {
    pub(super) fn prompt_passwords(
        &self,
        session_id: &str,
        list: bool,
        cx: &App,
    ) -> Vec<PasswordCredential> {
        let Some(session) = self.workspace_controller.sessions.get_session(session_id) else {
            return vec![];
        };
        let session = session.read(cx);
        let Some(host_id) = session
            .host_id
            .as_deref()
            .filter(|_| !session.is_ephemeral && session.protocol == "ssh")
        else {
            return vec![];
        };
        let Some(tab) = self.tabs.iter().find(|t| {
            self.workspace_controller
                .get_workspace(&t.id)
                .is_some_and(|ws| ws.read(cx).has_session(session_id))
        }) else {
            return vec![];
        };
        let Some(vault) = self.vault_runtime.as_ref() else {
            return vec![];
        };
        let Some(host) = self.resolved_session_host(&tab.id, host_id) else {
            return vec![];
        };
        let endpoint = netcatty_domain::host_tree::format_host_port(
            &host.hostname,
            Some(host.port.unwrap_or(22)),
        );
        if !session.connection_address.eq_ignore_ascii_case(&endpoint) {
            return vec![];
        }
        let payload = vault.payload();
        let login =
            netcatty_domain::ssh_auth::resolve(&host, &payload.keys, &payload.identities, false);
        let mut result: Vec<PasswordCredential> = Vec::new();
        let mut add = |id: String, label: &str, username: &str, secret: Option<String>| {
            if let Some(password) = sanitize_credential_value(secret.as_deref())
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            {
                if !result.iter().any(|item| item.password == password) {
                    result.push(PasswordCredential {
                        id,
                        label: label.to_owned(),
                        username: username.to_owned(),
                        password,
                    });
                }
            }
        };
        if host.save_password != Some(false) {
            let password = self.quick_session_password(&tab.id, host_id);
            add(
                "host".into(),
                if host.label.trim().is_empty() {
                    &host.hostname
                } else {
                    &host.label
                },
                login.username,
                password,
            );
        }
        if list {
            let mut identities: Vec<_> = payload
                .identities
                .iter()
                .filter(|i| i.auth_method == IdentityAuthMethod::Password)
                .collect();
            identities.sort_by(|a, b| {
                (a.order.unwrap_or(i64::MAX), a.created, &a.id).cmp(&(
                    b.order.unwrap_or(i64::MAX),
                    b.created,
                    &b.id,
                ))
            });
            for identity in identities {
                let label = [&identity.label, &identity.username, &identity.id]
                    .into_iter()
                    .find(|s| !s.trim().is_empty())
                    .map(String::as_str)
                    .unwrap_or("");
                add(
                    format!("identity:{}", identity.id),
                    label,
                    &identity.username,
                    vault.identity_password(identity).ok().flatten(),
                );
            }
        }
        result
    }
}
