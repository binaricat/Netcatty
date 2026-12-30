use super::*;
use netcatty_domain::models::Identity;

const MARKER: &str = "gpuiIdentityPassword";

pub(super) fn referenced(identity: &Identity) -> bool {
    identity.extras.get(MARKER).and_then(|v| v.as_bool()) == Some(true)
}
fn key(id: &str) -> String {
    format!("identity:password:{id}")
}

impl VaultRuntime {
    pub fn identity_password(&self, identity: &Identity) -> Result<Option<String>, DomainError> {
        if !referenced(identity) {
            return Ok(identity.password.clone());
        }
        self.load_secret(&key(&identity.id))?
            .map(Some)
            .ok_or_else(|| {
                DomainError::SecretStore("Saved identity password is unavailable".into())
            })
    }

    pub(super) fn stage_new_identity(
        &self,
        identity: &mut Identity,
        changes: &mut Vec<(String, Option<String>)>,
    ) -> Result<(), DomainError> {
        if let Some(password) = identity.password.take().filter(|s| !s.is_empty()) {
            changes.push((key(&identity.id), Some(password)));
            identity.extras.insert(MARKER.into(), true.into());
        } else {
            identity.extras.remove(MARKER);
        }
        Ok(())
    }

    pub(super) fn prepare_imported_identity_passwords(
        &self,
        previous: &SyncPayload,
        next: &mut SyncPayload,
        changes: &mut Vec<(String, Option<String>)>,
    ) -> Result<(), DomainError> {
        let previous = previous
            .identities
            .iter()
            .map(|i| (i.id.as_str(), i))
            .collect::<BTreeMap<_, _>>();
        let mut incoming = std::collections::BTreeSet::new();
        for identity in &mut next.identities {
            if !incoming.insert(identity.id.clone()) {
                return Err(DomainError::Storage(
                    "Duplicate identity ID in vault".into(),
                ));
            }
            let old = previous.get(identity.id.as_str()).copied();
            if identity.password.is_none()
                && referenced(identity)
                && old.is_some_and(|v| {
                    referenced(v)
                        && v.username == identity.username
                        && v.domain == identity.domain
                        && v.auth_method == identity.auth_method
                        && v.key_id == identity.key_id
                })
            {
                continue;
            }
            if old.is_some_and(referenced) && identity.password.as_deref().is_none_or(str::is_empty)
            {
                changes.push((key(&identity.id), None));
            }
            self.stage_new_identity(identity, changes)?;
        }
        for (id, old) in previous {
            if referenced(old)
                && !incoming.contains(id)
                && self.snapshot.payload.identities.iter().any(|i| i.id == id)
            {
                changes.push((key(id), None));
            }
        }
        Ok(())
    }

    pub fn edit_identity(
        &mut self,
        id: &str,
        record: Option<Identity>,
        password_edit: Option<Option<String>>,
    ) -> Result<(), DomainError> {
        self.edit_identity_checked(id, record, password_edit, None)
    }

    pub(crate) fn edit_identity_checked(
        &mut self,
        id: &str,
        record: Option<Identity>,
        password_edit: Option<Option<String>>,
        expected_password: Option<&str>,
    ) -> Result<(), DomainError> {
        let conflict = || DomainError::Storage(
            KEYCHAIN_EDIT_CONFLICT.into()
        );
        let _guard = self.host_credential_lock()?;
        let mut proposed = self.snapshot.clone();
        let previous = proposed.payload.identities.iter().position(|i| i.id == id);
        let secret_key = key(id);
        let old = self.load_secret(&secret_key)?;
        let original = previous.map(|index| &self.snapshot.payload.identities[index]);
        // Password-only edits need a separate comparison because the vault stores
        // a stable reference even when the secret in that slot has changed.
        if let (Some(expected), Some(identity)) = (expected_password, original) {
            let current = if referenced(identity) { old.as_deref() } else { identity.password.as_deref() };
            if current.unwrap_or_default() != expected {
                return Err(conflict());
            }
        }
        let keep_reference = password_edit.is_none()
            && previous.is_some_and(|index| referenced(&proposed.payload.identities[index]));
        let next_password = match record.as_ref() {
            Some(i) => password_edit.unwrap_or_else(|| old.clone().or_else(|| i.password.clone())),
            None => None,
        };
        if let Some(mut identity) = record {
            identity.password = None;
            if next_password.is_some() || keep_reference {
                identity.extras.insert(MARKER.into(), true.into());
            } else {
                identity.extras.remove(MARKER);
            }
            if let Some(pos) = previous {
                proposed.payload.identities[pos] = identity;
            } else {
                if identity.order.is_none() {
                    identity.order = super::key_ops::appended_order(
                        proposed.payload.identities.iter().map(|i| i.order),
                    );
                }
                proposed.payload.identities.push(identity);
            }
        } else if let Some(pos) = previous {
            proposed.payload.identities.remove(pos);
        } else {
            return Ok(());
        }
        let changed = next_password != old;
        if changed {
            self.set_optional_host_secret(&secret_key, next_password.as_deref())?;
        }
        proposed.payload.synced_at = chrono::Utc::now().timestamp_millis();
        proposed.payload.record_populated_collections();
        if let Err(error) = self.persist_window_checked(&proposed, false, |latest| {
            if latest.payload.identities.iter().find(|i| i.id == id) != original {
                return Err(conflict());
            }
            Ok(())
        }) {
            if changed {
                self.set_optional_host_secret(&secret_key, old.as_deref())?;
            }
            return Err(error);
        }
        self.snapshot = proposed;
        Ok(())
    }

    pub(super) fn export_identity_passwords(
        &self,
        payload: &mut SyncPayload,
    ) -> Result<(), DomainError> {
        for identity in &mut payload.identities {
            identity.password = self.identity_password(identity)?;
            identity.extras.remove(MARKER);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_stale_delete_and_edit_leave_newer_record_and_password_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
        let mut row: Identity = serde_json::from_value(serde_json::json!({
            "id":"one", "label":"Original", "username":"demo", "authMethod":"password", "created":1
        })).unwrap();
        first.edit_identity("one", Some(row.clone()), Some(Some("initial".into()))).unwrap();
        let mut peer = first.reopen().unwrap();
        row.label = "Peer label".into();
        peer.edit_identity("one", Some(row.clone()), None).unwrap();
        assert!(first.edit_identity_checked("one", None, None, Some("initial")).is_err());
        row.label = "Stale".into();
        assert!(first.edit_identity_checked("one", Some(row), Some(Some("other".into())), Some("initial")).is_err());
        let saved = first.reopen().unwrap();
        let record = &saved.payload().identities[0];
        assert_eq!(record.label, "Peer label");
        assert_eq!(saved.identity_password(record).unwrap().as_deref(), Some("initial"));
        peer.edit_identity("one", Some(record.clone()), Some(Some("updated".into()))).unwrap();
        let mut stale = saved;
        assert!(stale.edit_identity_checked("one", None, None, Some("initial")).is_err());
        assert_eq!(peer.identity_password(&peer.payload().identities[0]).unwrap().as_deref(), Some("updated"));
    }
}
