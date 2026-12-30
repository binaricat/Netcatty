//! Local-only equivalent of useVaultState.clearVaultData plus forwarding rules.
//! Preserve histories, bookmarks, app preferences, chat, backups and unknown fields.
use super::*;
use serde_json::Value;

const COLLECTIONS: &[&str] = &[
    "hosts",
    "keys",
    "identities",
    "proxyProfiles",
    "snippets",
    "snippetPackages",
    "notes",
    "noteGroups",
    "customGroups",
    "groupConfigs",
    "knownHosts",
    "portForwardingRules",
    "managedSources",
    "monitorPanels",
];

fn confirmation_payload(payload: &SyncPayload) -> Result<Value, DomainError> {
    // Reopen normalizes persisted active/connecting statuses for display. The
    // writer must compare the same projection, while still catching port edits.
    let mut value =
        serde_json::to_value(payload).map_err(|e| DomainError::Storage(e.to_string()))?;
    if !payload.port_forwarding_rules.is_empty() {
        value["portForwardingRules"] = serde_json::to_value(
            netcatty_domain::credentials::migrate_port_forwarding_rules_from_storage(
                &payload.port_forwarding_rules,
            ),
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
    }
    Ok(value)
}

impl VaultRuntime {
    /// Publish the reset sync state while holding the vault writer lock. A
    /// crash must never expose an empty vault with an old deletion baseline.
    pub(crate) fn clear_local_collections(
        &mut self,
        prepare: impl FnOnce() -> Result<(), DomainError>,
    ) -> Result<(), DomainError> {
        let credential_lock = self.host_credential_lock()?;
        let old_proxies = self.proxy_password_keys();
        let expected = confirmation_payload(&self.snapshot.payload)?;
        let mut registration = managed_ssh::ResetRegistration::lock(self.root_dir())?;
        let cleared = self.store.edit_snapshot_fields(|doc| {
            let latest: VaultSnapshot = serde_json::from_value(doc.clone())
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            let current = confirmation_payload(&latest.payload)?;
            if COLLECTIONS.iter().any(|k| current[*k] != expected[*k]) {
                return Err(DomainError::SyncBlocked(
                    "The vault changed. Reopen the confirmation to review the current vault."
                        .into(),
                ));
            }
            let mut removed = latest.pending_host_password_deletions;
            removed.extend(latest.payload.hosts.into_iter().map(|host| host.id));
            removed.sort();
            removed.dedup();
            doc["pendingHostPasswordDeletions"] = serde_json::json!(removed);
            let payload = doc["payload"]
                .as_object_mut()
                .ok_or_else(|| DomainError::Storage("Invalid local vault.".into()))?;
            for field in COLLECTIONS {
                payload.insert((*field).into(), Value::Array(Vec::new()));
            }
            payload.remove("convergentSync");
            payload.remove("syncMeta");
            payload.insert("syncedAt".into(), Value::from(0));
            registration.revoke()?;
            prepare()
        });
        self.snapshot = match cleared {
            Ok(snapshot) => snapshot.into(),
            Err(error) => {
                registration.rollback().map_err(|rollback| {
                    DomainError::Storage(format!(
                        "{error}. Restoring managed SSH registration: {rollback}"
                    ))
                })?;
                return Err(error);
            }
        };
        drop(registration);
        self.last_saved.get_mut().clone_from(&self.snapshot);
        self.release_proxy_passwords(&old_proxies);
        drop(credential_lock);
        // A keychain that is currently locked will retry on the next open.
        let _ = self.finish_host_secret_deletions();
        Ok(())
    }
}

#[cfg(test)]
#[path = "reset_tests.rs"]
mod tests;
