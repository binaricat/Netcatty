//! Group changes must see concurrent host and snippet edits under one store lock.
use super::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

impl VaultRuntime {
    pub(crate) fn edit_agent_group(
        &mut self,
        name: &str,
        args: &Value,
    ) -> Result<Value, DomainError> {
        let guard = self.host_credential_lock()?;
        let mut reply = Value::Null;
        let latest = self.store.edit_snapshot_if_changed(|snapshot| {
            let p = &mut snapshot.payload;
            let ids: HashSet<_> = p.hosts.iter().map(|h| h.id.clone()).collect();
            reply = netcatty_domain::catty_vault_tools::apply_catalog_tool(p, name, args)
                .expect("registered group mutation");
            if reply["ok"] != true {
                return Ok(false);
            }
            if reply["deletedHosts"] == true {
                let kept: HashSet<_> = p.hosts.iter().map(|h| h.id.as_str()).collect();
                snapshot
                    .pending_host_password_deletions
                    .extend(ids.into_iter().filter(|id| !kept.contains(id.as_str())));
            }
            p.synced_at = Utc::now().timestamp_millis();
            Ok(true)
        })?;
        drop(guard);
        if reply["ok"] != true {
            return Ok(reply);
        }
        // Keep unrelated editors and their merge baselines intact. Only update
        // script scopes here, never import another window's commands as drafts.
        let src = &latest.payload;
        let scopes: HashMap<_, _> = src
            .snippets
            .iter()
            .map(|s| (&s.id, &s.target_groups))
            .collect();
        for state in [&mut self.snapshot, self.last_saved.get_mut()] {
            let dst = &mut state.payload;
            dst.hosts.clone_from(&src.hosts);
            dst.custom_groups.clone_from(&src.custom_groups);
            dst.group_configs.clone_from(&src.group_configs);
            dst.synced_at = src.synced_at;
            if let Some(sources) = src.extras.get("managedSources") {
                dst.extras.insert("managedSources".into(), sources.clone());
            } else {
                dst.extras.remove("managedSources");
            }
            for s in &mut dst.snippets {
                if let Some(groups) = scopes.get(&s.id) {
                    s.target_groups.clone_from(groups);
                }
            }
            state
                .pending_host_password_deletions
                .clone_from(&latest.pending_host_password_deletions);
        }
        // A locked keychain cannot undo the persisted deletion. Publish the
        // committed tree and leave the durable cleanup queue for startup.
        if reply["deletedHosts"] == true && self.finish_host_secret_deletions().is_err() {
            reply["warning"] = "The group was deleted. Saved credential cleanup is pending.".into();
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct Keychain {
        entries: MemorySecretStore,
        locked: AtomicBool,
    }

    impl SecretStore for Keychain {
        fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
            self.entries.get_secret(key)
        }
        fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
            self.entries.set_secret(key, value)
        }
        fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
            if self.locked.load(Ordering::Relaxed) {
                return Err(DomainError::SecretStore("locked".into()));
            }
            self.entries.delete_secret(key)
        }
    }

    #[test]
    fn catty_groups_rejected_save_preserves_credentials_and_committed_delete_retries_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let store = FileVaultStore::with_dir(root.path().to_owned());
        let secrets = Arc::new(Keychain::default());
        let mut vault = VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();
        let mut p = vault.payload().clone();
        p.custom_groups.push("Team".into());
        for id in ["gone", "kept"] {
            p.hosts.push(netcatty_domain::models::Host {
                id: id.into(),
                label: id.into(),
                hostname: "host.invalid".into(),
                group: (id == "gone").then(|| "Team".into()),
                ..Default::default()
            });
        }
        vault.replace_payload(p).unwrap();
        for id in ["gone", "kept"] {
            vault
                .store_secret(&format!("host:password:{id}"), "fixture")
                .unwrap();
        }
        let file = root.path().join("vault.json");
        let backup = root.path().join("original.json");
        std::fs::rename(&file, &backup).unwrap();
        std::fs::create_dir(&file).unwrap();
        let args = json!({"path":"Team","deleteHosts":true});
        assert!(vault
            .edit_agent_group("vault_groups_delete", &args)
            .is_err());
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(backup, file).unwrap();
        assert_eq!(vault.payload().hosts.len(), 2);
        assert!(vault.load_secret("host:password:gone").unwrap().is_some());
        secrets.locked.store(true, Ordering::Relaxed);
        let reply = vault
            .edit_agent_group("vault_groups_delete", &args)
            .unwrap();
        assert!(
            reply["warning"].is_string() && reply["ok"] == true,
            "{reply}"
        );
        assert_eq!(vault.payload().hosts.len(), 1);
        assert_eq!(vault.snapshot().pending_host_password_deletions, ["gone"]);
        drop(vault);
        secrets.locked.store(false, Ordering::Relaxed);
        let vault = VaultRuntime::open_with_store(store, secrets).unwrap();
        assert!(vault.load_secret("host:password:gone").unwrap().is_none());
        assert!(vault.load_secret("host:password:kept").unwrap().is_some());
        assert!(vault.snapshot().pending_host_password_deletions.is_empty());
        assert!(vault.payload().custom_groups.is_empty());
    }
}
