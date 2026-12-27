use super::*;
use netcatty_domain::default_key_passphrases::{alias_paths, path_key as alias_key};
use netcatty_transport::types::PassphraseOutcome;

/// A successful unlock or a failed cached unlock affects every reference to
/// that file. A managed inline key is scoped to its own ID.
impl VaultRuntime {
    pub(crate) fn apply_ssh_passphrase_outcome(
        &mut self,
        outcome: PassphraseOutcome,
    ) -> Result<BTreeMap<String, bool>, DomainError> {
        let (id, path, secret) = match &outcome {
            PassphraseOutcome::Remember { key_id, key_path, passphrase } => {
                (key_id, key_path, Some(passphrase.as_str()))
            }
            PassphraseOutcome::Purge { key_id, key_path } => (key_id, key_path, None),
        };
        let id = id.as_deref().filter(|s| !s.is_empty());
        let path = path.as_deref().filter(|s| !s.trim().is_empty());
        let home = home_dir();
        let aliases = path.map(|p| alias_paths(p, home.as_deref())).unwrap_or_default();
        let names: BTreeSet<_> = aliases.iter().map(|a| alias_key(a)).collect();
        let matches = |key: &SshKey| {
            if path.is_none() {
                return id == Some(key.id.as_str()) && key.source != KeySource::Reference;
            }
            key.source == KeySource::Reference && key.file_path.as_deref().is_some_and(|p| {
                alias_paths(p, home.as_deref()).iter().any(|a| names.contains(&alias_key(a)))
            })
        };
        let _lock = self.host_credential_lock()?;
        let mut baseline = self.last_saved.lock();
        let mut changed = BTreeMap::new();
        let mut rollback = Vec::new();
        let result = self.store.edit_snapshot_if_changed(|latest| {
            // A pending prompt may finish after another window deleted or
            // replaced the selected key. Do not recreate an obsolete secret.
            if let Some(id) = id {
                let Some(selected) = latest.payload.keys.iter().find(|k| k.id == id && matches(k))
                else { return Ok(false) };
                // Compare hydrated material without writing plaintext into the disk snapshot.
                let mut selected = selected.clone();
                super::super::secret_seal::hydrate_key_from_secrets(&*self.secrets, &mut selected);
                if path.is_none() && selected.private_key.is_empty() {
                    return Ok(false);
                }
                if !self.snapshot.payload.keys.iter().any(|k| {
                    k.id == id && matches(k) && k.private_key == selected.private_key
                }) {
                    return Ok(false);
                }
            }
            let mut stage = |slot: String, next: Option<&str>| -> Result<bool, DomainError> {
                let previous = self.load_secret(&slot)?;
                if previous.as_deref() == next {
                    return Ok(false);
                }
                self.set_optional_host_secret(&slot, next)?;
                rollback.push((slot, previous));
                Ok(true)
            };
            if let Some(path) = path {
                let mut file = self.load_passphrase_file()?;
                if let Some(value) = secret {
                    file.save(path, value, home.as_deref());
                } else {
                    file.remove(&aliases, home.as_deref());
                }
                if !file.entries.is_empty() || self.load_secret(DEFAULT_KEY_PASSPHRASES)?.is_some() {
                    let json = serde_json::to_string(&file)
                        .map_err(|err| DomainError::Storage(err.to_string()))?;
                    stage(DEFAULT_KEY_PASSPHRASES.into(), Some(&json))?;
                }
                // The CSV import cache duplicates the default path entry.
                // Retire its old copy instead of leaving two competing values.
                for alias in &aliases {
                    stage(slot(&path_key(alias)), None)?;
                }
            }
            for key in latest.payload.keys.iter_mut().filter(|k| matches(k)) {
                let updated = stage(format!("key:{}:passphrase", key.id), secret)?;
                if !updated && key.passphrase.is_none()
                    && key.save_passphrase.unwrap_or(false) == secret.is_some()
                {
                    continue;
                }
                key.passphrase = None;
                key.save_passphrase = Some(secret.is_some());
                changed.insert(key.id.clone(), secret.is_some());
            }
            if changed.is_empty() {
                return Ok(false);
            }
            latest.payload.synced_at = Utc::now().timestamp_millis();
            Ok(true)
        });
        if let Err(error) = result {
            let mut failure = None;
            for (key, prior) in rollback.into_iter().rev() {
                if let Err(err) = self.set_optional_host_secret(&key, prior.as_deref()) {
                    failure = Some(err);
                }
            }
            return Err(failure.unwrap_or(error));
        }
        // Keep this window's other edits and its merge baseline intact.
        for snapshot in [&mut self.snapshot, &mut *baseline] {
            for key in snapshot.payload.keys.iter_mut().filter(|k| matches(k)) {
                if let Some(remembered) = changed.get(&key.id) {
                    key.passphrase = None;
                    key.save_passphrase = Some(*remembered);
                }
            }
        }
        Ok(changed)
    }
}
