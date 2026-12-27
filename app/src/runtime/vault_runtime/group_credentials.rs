//! Group passwords follow the group across renames, without being stored in clear text.
use super::*;
use crate::chrome::settings::tab_ai::{
    decrypt_secret_field_with_store, encrypt_secret_field_with_store,
};
use netcatty_domain::models::GroupConfig;

const PROXY: &str = "gpuiSealedGroupProxyPassword";
const SSH: &str = "gpuiSealedGroupPassword";
const TELNET: &str = "gpuiSealedGroupTelnetPassword";

impl VaultRuntime {
    fn open_group_password(&self, sealed: &str) -> Result<String, DomainError> {
        let raw = decrypt_secret_field_with_store(sealed, self.provider_keys.as_ref())
            .value
            .ok_or_else(|| {
                DomainError::SecretStore(
                    "Saved group password is unavailable on this device".into(),
                )
            })?;
        serde_json::from_str(&raw)
            .map_err(|_| DomainError::SecretStore("Invalid saved group password".into()))
    }
    pub(crate) fn group_for_edit(&self, group: &GroupConfig) -> Result<GroupConfig, DomainError> {
        let mut group = group.clone();
        for (key, password) in [
            (SSH, &mut group.password),
            (TELNET, &mut group.telnet_password),
        ] {
            if let Some(sealed) = group
                .extras
                .remove(key)
                .and_then(|v| v.as_str().map(str::to_string))
            {
                *password = Some(self.open_group_password(&sealed)?);
            }
        }
        if let Some(proxy) = &mut group.proxy_config {
            self.open_group_proxy_password(proxy)?;
        }
        Ok(group)
    }
    pub(crate) fn preview_group_proxy(&self, proxy: &mut netcatty_domain::models::ProxyConfig) {
        if self.open_group_proxy_password(proxy).is_err() {
            proxy.password = Some(super::proxy_profiles::UNAVAILABLE.into());
        }
    }

    fn open_group_proxy_password(
        &self,
        proxy: &mut netcatty_domain::models::ProxyConfig,
    ) -> Result<(), DomainError> {
        if let Some(sealed) = proxy.extras.remove(PROXY) {
            proxy.password = Some(self.open_group_password(sealed.as_str().unwrap_or_default())?);
        }
        Ok(())
    }

    pub(crate) fn connection_groups(&self, path: &str) -> Result<Vec<GroupConfig>, DomainError> {
        let paths = netcatty_domain::host_tree::ancestor_group_paths(path);
        self.payload()
            .group_configs
            .iter()
            .filter(|g| paths.contains(&g.path))
            .map(|g| self.group_for_edit(g))
            .collect()
    }
    pub(super) fn protect_group_passwords(
        &self,
        group: &mut GroupConfig,
        previous: Option<&GroupConfig>,
    ) -> Result<(), DomainError> {
        if self.store.shares_desktop(){return Ok(())}
        if let Some(proxy) = &mut group.proxy_config {
            let previous = previous.and_then(|g| g.proxy_config.as_ref()).and_then(|p| p.extras.get(PROXY));
            let incoming = proxy.extras.remove(PROXY);
            if let Some(sealed) = self.seal_group_field(&mut proxy.password, incoming, previous)? {
                proxy.extras.insert(PROXY.into(), sealed.into());
            }
        }
        for (key, field) in [
            (SSH, &mut group.password),
            (TELNET, &mut group.telnet_password),
        ] {
            let previous = previous.and_then(|g| g.extras.get(key));
            let incoming = group.extras.remove(key);
            if let Some(sealed) = self.seal_group_field(field, incoming, previous)? {
                group.extras.insert(key.into(), sealed.into());
            }
        }
        Ok(())
    }

    fn seal_group_field(
        &self,
        field: &mut Option<String>,
        incoming: Option<serde_json::Value>,
        previous: Option<&serde_json::Value>,
    ) -> Result<Option<String>, DomainError> {
        let previous = previous.and_then(|v| v.as_str());
        let Some(password) = field.take().filter(|s| !s.is_empty()) else {
            return Ok(previous.filter(|s| incoming.as_ref().and_then(|v| v.as_str()) == Some(*s)).map(str::to_owned));
        };
        if let Some(s) = previous.filter(|s| self.open_group_password(s).is_ok_and(|p| p == password)) {
            return Ok(Some(s.to_owned()));
        }
        let raw = serde_json::to_string(&password).expect("serialize string");
        encrypt_secret_field_with_store(&raw, self.provider_keys.as_ref())
            .map(Some)
            .map_err(DomainError::SecretStore)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_password_changes_merge_or_conflict_without_leaving_unused_desktop_identities() {
        let root = tempfile::tempdir().unwrap();
        let mut first = VaultRuntime::open_in_dir(root.path().into(), true).unwrap();
        first.create_group("Team").unwrap();
        let original = GroupConfig {
            path: "Team".into(),
            password: Some("fixture-original".into()),
            ..Default::default()
        };
        first
            .save_group_settings("Team", "Team", Some(original))
            .unwrap();
        let mut other = first.reopen().unwrap();
        let mut stale = other
            .group_for_edit(&other.payload().group_configs[0])
            .unwrap();
        let mut edited = stale.clone();
        edited.password = Some("fixture-new".into());
        first
            .save_group_settings("Team", "Team", Some(edited))
            .unwrap();
        stale.password = Some("fixture-conflict".into());
        let identity:netcatty_domain::models::Identity=serde_json::from_value(serde_json::json!({"id":"not-saved","label":"Desk","username":"tester","authMethod":"password","password":"desktop-fixture","created":1})).unwrap();
        assert!(other
            .save_group_with_identities("Team", "Team", Some(stale), vec![identity])
            .is_err());
        assert!(other
            .load_secret("identity:password:not-saved")
            .unwrap()
            .is_none());
        let mut live = other.reopen().unwrap();
        assert!(live.payload().identities.is_empty());
        assert!(
            live.portable_payload().unwrap().group_configs[0]
                .password
                .as_deref()
                == Some("fixture-new")
        );
        let portable = live.portable_payload().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let mut imported = VaultRuntime::open_in_dir(dest.path().into(), true).unwrap();
        imported.replace_payload(portable).unwrap();
        let imported = imported.reopen().unwrap();
        assert!(imported.payload().group_configs[0].password.is_none());
        assert!(
            imported.connection_groups("Team/Child").unwrap()[0]
                .password
                .as_deref()
                == Some("fixture-new")
        );
        let mut unlinked = live
            .group_for_edit(&live.payload().group_configs[0])
            .unwrap();
        unlinked.password = None;
        live.save_group_settings("Team", "Renamed", Some(unlinked))
            .unwrap();
        assert!(live.portable_payload().unwrap().group_configs[0]
            .password
            .is_none());
    }
}
