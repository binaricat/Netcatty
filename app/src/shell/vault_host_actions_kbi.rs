//! Persist remembered keyboard-interactive passwords onto ONLY the target host,
//! detaching any attached shared Keychain identity without mutating the identity
//! or sibling hosts (`AppHandlers.ts:485-509`, `04b-096`).

use super::*;

pub(crate) fn apply_kbi_password_save_to_vault(
    vault: &mut crate::runtime::vault_runtime::VaultRuntime,
    host_id: &str,
    password: String,
) -> Result<Option<netcatty_domain::models::Host>, String> {
    if password.is_empty() || host_id.is_empty() {
        return Ok(None);
    }
    let Some(mut host) = vault.find_domain_host(host_id).cloned() else {
        return Ok(None);
    };

    // Detach shared Keychain identity without mutating the identity or sibling hosts:
    // snapshot identity.username onto host.username before clearing identity_id (#3982).
    if let Some(identity_id) = host.identity_id.as_deref().filter(|id| !id.is_empty()) {
        if let Some(identity) = vault
            .payload()
            .identities
            .iter()
            .find(|item| item.id == identity_id)
        {
            let detached_username = identity.username.trim();
            if !detached_username.is_empty() {
                host.username = detached_username.to_string();
            }
        }
        host.identity_id = Some(String::new());
    }

    host.save_password = Some(true);
    vault
        .save_edited_host(host.clone(), Some(Some(password)))
        .map_err(|e| e.to_string())?;
    Ok(Some(host))
}

impl NetcattyShell {
    pub(super) fn save_keyboard_interactive_password(
        &mut self,
        session_id: &str,
        password: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if password.is_empty() {
            return Ok(());
        }
        let Some(session_entity) = self.workspace_controller.sessions.get_session(session_id)
        else {
            return Ok(());
        };
        let (is_ephemeral, host_id) = {
            let s = session_entity.read(cx);
            (s.is_ephemeral, s.host_id.clone())
        };
        if is_ephemeral {
            return Ok(());
        }
        let Some(host_id) = host_id.filter(|id| !id.is_empty()) else {
            return Ok(());
        };
        let Some(vault) = self.vault_runtime.as_mut() else {
            return Ok(());
        };
        let Some(host) = apply_kbi_password_save_to_vault(vault, &host_id, password)? else {
            return Ok(());
        };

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
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::models::{Host, Identity, IdentityAuthMethod};

    #[::core::prelude::v1::test]
    fn remember_password_detaches_shared_identity_only_on_target_host() {
        let dir = tempfile::tempdir().unwrap();
        let mut vault = crate::runtime::vault_runtime::VaultRuntime::open_in_dir(
            dir.path().to_path_buf(),
            true,
        )
        .unwrap();

        let shared_identity = Identity {
            id: "id-shared".into(),
            label: "Shared Ops".into(),
            username: "ops-user".into(),
            domain: None,
            auth_method: IdentityAuthMethod::Password,
            password: None,
            key_id: None,
            created: 1,
            order: None,
            extras: Default::default(),
        };
        vault
            .edit_identity(
                "id-shared",
                Some(shared_identity),
                Some(Some("shared-pw".into())),
            )
            .unwrap();

        let target = Host {
            id: "host-a".into(),
            label: "Host A".into(),
            hostname: "a.example.com".into(),
            username: "stale-user".into(),
            identity_id: Some("id-shared".into()),
            os: "linux".into(),
            ..Host::default()
        };
        let sibling = Host {
            id: "host-b".into(),
            label: "Host B".into(),
            hostname: "b.example.com".into(),
            username: "sibling-user".into(),
            identity_id: Some("id-shared".into()),
            os: "linux".into(),
            ..Host::default()
        };
        vault.save_edited_host(target, None).unwrap();
        vault.save_edited_host(sibling, None).unwrap();

        let saved = apply_kbi_password_save_to_vault(&mut vault, "host-a", "rotated-pw".into())
            .unwrap()
            .expect("target host updated");
        assert_eq!(saved.username, "ops-user");
        assert_eq!(saved.identity_id.as_deref(), Some(""));
        assert_eq!(saved.save_password, Some(true));
        assert_eq!(
            vault.load_secret("host:password:host-a").unwrap().as_deref(),
            Some("rotated-pw")
        );

        // Shared identity and sibling host remain completely untouched.
        let id_row = vault
            .payload()
            .identities
            .iter()
            .find(|i| i.id == "id-shared")
            .unwrap();
        assert_eq!(id_row.username, "ops-user");
        assert_eq!(
            vault.identity_password(id_row).unwrap().as_deref(),
            Some("shared-pw")
        );
        let sib_row = vault.find_domain_host("host-b").unwrap();
        assert_eq!(sib_row.identity_id.as_deref(), Some("id-shared"));
        assert!(vault.load_secret("host:password:host-b").unwrap().is_none());
    }
}
