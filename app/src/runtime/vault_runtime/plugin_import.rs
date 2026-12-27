//! Native confirmation is the only write path. Rebuild the plan under the ordinary
//! vault write lock so a concurrent window's new records cannot be overwritten.
use super::*;
use netcatty_domain::importers::plugin::prepare_plugin_import;
use serde_json::Value;

impl VaultRuntime {
    pub(crate) fn preview_plugin_import(
        &self,
        records: &[Value],
        group: Option<&str>,
    ) -> Result<PluginImportPreview, String> {
        prepare_plugin_import(records, self.payload(), group, |identity| {
            self.identity_password(identity)
        })
        .map(|plan| plan.preview)
        .map_err(|e| e.to_string())
    }

    pub(crate) fn commit_plugin_import(
        &mut self,
        records: &[Value],
        group: Option<&str>,
    ) -> Result<PluginImportCounts, String> {
        self.write_plugin_import(records, group)
            .map_err(|e| e.to_string())
    }

    fn write_plugin_import(
        &mut self,
        records: &[Value],
        group: Option<&str>,
    ) -> Result<PluginImportCounts, DomainError> {
        let _guard = self.host_credential_lock()?;
        if *self.last_saved.get_mut() != self.snapshot {
            self.save()?;
        }
        let mut rollback = Vec::new();
        let mut result = None;
        let saved = self.store.edit_snapshot(|latest| {
            let mut plan = prepare_plugin_import(records, &latest.payload, group, |identity| {
                self.identity_password(identity)
            })?;
            if plan.preview.validation_errors != 0 {
                return Err(DomainError::Storage(
                    "Cannot import records containing errors.".into(),
                ));
            }
            let mut pending = Vec::new();
            // Stage only new credentials: this is an append, not full vault replacement.
            for identity in &mut plan.identities {
                self.stage_new_identity(identity, &mut pending)?;
            }
            for key in &mut plan.keys {
                if let Some(pass) = key.passphrase.take().filter(|p| !p.is_empty()) {
                    key.save_passphrase = Some(true);
                    pending.push((format!("key:{}:passphrase", key.id), Some(pass)));
                }
            }
            for (slot, value) in pending {
                let previous = self.load_secret(&slot)?;
                self.set_optional_host_secret(&slot, value.as_deref())?;
                rollback.push((slot, previous));
            }
            let counts = plan.apply(&mut latest.payload)?;
            if counts.added > 0 {
                latest.payload.synced_at = Utc::now().timestamp_millis();
            }
            result = Some((counts, latest.clone()));
            Ok(())
        });
        if let Err(error) = saved {
            let mut failed = false;
            for (slot, old) in rollback.iter().rev() {
                failed |= self.set_optional_host_secret(slot, old.as_deref()).is_err();
            }
            if failed {
                return Err(DomainError::Storage(format!(
                    "{error}. Restoring an imported credential failed."
                )));
            }
            return Err(error);
        }
        let (counts, latest) = result.expect("successful write supplies a vault snapshot");
        self.snapshot = latest.into();
        self.last_saved.get_mut().clone_from(&self.snapshot);
        Ok(counts)
    }
}

#[cfg(test)]
#[path = "plugin_import_tests.rs"]
mod tests;
