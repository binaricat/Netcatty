//! Commit Catty host edits against the latest snapshot with credential rollback.
use super::csv_credentials::DEFAULT_KEY_PASSPHRASES;
use super::*;
use netcatty_domain::catty_vault_tools::hosts;
use serde_json::{json, Value};

impl VaultRuntime {
    pub(crate) fn edit_agent_host(
        &mut self,
        name: &str,
        args: &Value,
    ) -> Result<Value, DomainError> {
        let guard = self.host_credential_lock()?;
        let mut reply = Value::Null;
        let mut rollback: Vec<(String, Option<String>)> = vec![];
        let mut changed = false;
        let result = self.store.edit_snapshot_if_changed(|snapshot| {
            let p = &mut snapshot.payload;
            let start = p.hosts.len();
            let old = if name == "vault_hosts_update" {
                let id = args["hostId"].as_str().unwrap_or("").trim();
                p.hosts.iter().find(|h| h.id == id).cloned()
            } else {
                None
            };
            let changes = match hosts::apply(p, name, args) {
                Ok(c) => c,
                Err(error) => {
                    reply = json!({"ok":false,"error":error});
                    return Ok(false);
                }
            };
            reply = changes.reply;
            changed = changes.changed;
            if !changes.passphrases.is_empty() {
                rollback.push((
                    DEFAULT_KEY_PASSPHRASES.into(),
                    self.load_secret(DEFAULT_KEY_PASSPHRASES)?,
                ));
                for (path, value) in changes.passphrases {
                    if value.is_empty() {
                        self.remove_default_key_passphrase(&path)?
                    } else {
                        self.save_default_key_passphrase(&path, &value)?
                    }
                }
            }
            if !changed {
                return Ok(false);
            }
            if name == "vault_hosts_delete" {
                snapshot
                    .pending_host_password_deletions
                    .push(reply["hostId"].as_str().unwrap().into());
            }
            let mut pending = vec![];
            for (index, h) in p.hosts.iter_mut().enumerate() {
                if index < start && !old.as_ref().is_some_and(|o| o.id == h.id) {
                    continue;
                }
                if let Some(id) = &changes.copy_identity_password {
                    if let Some(i) = p.identities.iter().find(|i| i.id == *id) {
                        h.password = self.identity_password(i)?
                    }
                }
                let key = format!("host:password:{}", h.id);
                if let Some(value) = h.password.take() {
                    h.extras.insert("gpuiHostPassword".into(), true.into());
                    pending.push((key, Some(value)));
                } else if !h.extras.contains_key("gpuiHostPassword")
                    && old
                        .as_ref()
                        .is_some_and(|o| o.extras.contains_key("gpuiHostPassword"))
                {
                    pending.push((key, None));
                }
                if h.proxy_config.is_none()
                    && old
                        .as_ref()
                        .and_then(|o| o.proxy_config.as_ref())
                        .is_some_and(|c| c.extras.contains_key("gpuiHostProxyPassword"))
                {
                    pending.push((format!("host:proxy-password:{}", h.id), None));
                }
            }
            for (key, value) in pending {
                let prior = self.load_secret(&key)?;
                if prior != value {
                    self.set_optional_host_secret(&key, value.as_deref())?;
                    rollback.push((key, prior));
                }
            }
            p.synced_at = Utc::now().timestamp_millis();
            Ok(true)
        });
        let latest = match result {
            Ok(s) => s,
            Err(error) => {
                let mut failed = false;
                for (key, value) in rollback.into_iter().rev() {
                    failed |= self
                        .set_optional_host_secret(&key, value.as_deref())
                        .is_err();
                }
                if failed {
                    return Err(DomainError::SecretStore(
                        "Could not restore all host credentials.".into(),
                    ));
                }
                return Err(error);
            }
        };
        drop(guard);
        if !changed {
            return Ok(reply);
        }
        for state in [&mut self.snapshot, self.last_saved.get_mut()] {
            state.payload.hosts.clone_from(&latest.payload.hosts);
            state
                .payload
                .custom_groups
                .clone_from(&latest.payload.custom_groups);
            state.payload.synced_at = latest.payload.synced_at;
            state
                .pending_host_password_deletions
                .clone_from(&latest.pending_host_password_deletions);
        }
        if name == "vault_hosts_delete" && self.finish_host_secret_deletions().is_err() {
            reply["warning"] = "The host was deleted. Saved credential cleanup is pending.".into();
        }
        Ok(reply)
    }
}
#[cfg(test)]
mod tests;
