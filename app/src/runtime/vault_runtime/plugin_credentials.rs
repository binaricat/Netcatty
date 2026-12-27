//! Never share vault records with a plugin. Both the host form and the
//! operation-bound lease use this same short-lived, borrowed catalog.
use super::*;
use netcatty_domain::models::Identity;
use netcatty_domain::plugin_connection::{credential_available, valid_credential_id};
use std::collections::HashMap;

#[derive(Clone, Copy)]
enum Entry<'a> {
    Password(&'a Identity),
    Key(&'a SshKey),
}
impl<'a> Entry<'a> {
    fn label(self) -> (&'a str, &'a str, bool) {
        match self {
            Self::Password(i) => (&i.id, &i.label, false),
            Self::Key(k) => (&k.id, &k.label, true),
        }
    }
    fn available(self) -> bool {
        match self {
            Self::Password(i) => {
                if identity_credentials::referenced(i) {
                    valid_credential_id(&i.id)
                } else {
                    credential_available(&i.id, i.password.as_deref())
                }
            }
            Self::Key(k) => credential_available(&k.id, Some(&k.private_key)),
        }
    }
}

fn catalog(payload: &SyncPayload) -> Vec<Entry<'_>> {
    let entries = payload
        .identities
        .iter()
        .map(Entry::Password)
        .chain(payload.keys.iter().map(Entry::Key));
    let mut counts = HashMap::<_, usize>::new();
    for item in entries.clone() {
        *counts.entry(item.label().0).or_default() += 1;
    }
    let mut result = Vec::new();
    for item in entries {
        if counts[item.label().0] == 1 && item.available() {
            if result.len() == 4096 {
                return Vec::new();
            }
            result.push(item);
        }
    }
    result
}

impl VaultRuntime {
    pub(crate) fn plugin_credential_labels(&self) -> Vec<(&str, &str, bool)> {
        catalog(self.payload())
            .into_iter()
            .map(Entry::label)
            .collect()
    }
    pub(crate) fn plugin_credential_exists(&self, id: &str) -> bool {
        catalog(self.payload())
            .into_iter()
            .any(|item| item.label().0 == id)
    }
    pub(crate) fn resolve_plugin_credential(&self, id: &str) -> Option<String> {
        use zeroize::Zeroize;
        let entry = catalog(self.payload())
            .into_iter()
            .find(|item| item.label().0 == id)?;
        let mut value = match entry {
            Entry::Password(i) => self.identity_password(i).ok()??,
            Entry::Key(k) => k.private_key.clone(),
        };
        if !credential_available(id, Some(&value)) {
            value.zeroize();
            return None;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn identity(id: &str, value: &str) -> Identity {
        serde_json::from_value(json!({"id":id,"username":"fixture","label":"Example","authMethod":"password","password":value,"created":1})).unwrap()
    }
    #[test]
    fn plugin_credentials_resolve_only_existing_unique_eligible_references() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(tmp.path().to_owned(), true).unwrap();
        let id = "org.example.identity";
        let secret = "test-private";
        let payload = &mut vault.snapshot.payload;
        payload.identities = vec![
            identity(id, secret),
            identity("org.example.empty", ""),
            identity("org.example.large", &"x".repeat(64 * 1024 + 1)),
            identity("short", "example"),
        ];
        payload.keys.clear();
        assert_eq!(
            vault.plugin_credential_labels(),
            vec![(id, "Example", false)]
        );
        assert!(vault.plugin_credential_exists(id));
        assert_eq!(vault.resolve_plugin_credential(id).as_deref(), Some(secret));
        vault
            .snapshot
            .payload
            .identities
            .push(identity(id, "other"));
        assert!(!vault.plugin_credential_exists(id));
        assert!(vault.resolve_plugin_credential(id).is_none());
        vault.snapshot.payload.identities.clear();
        assert!(vault.resolve_plugin_credential(id).is_none());
    }

    #[test]
    fn plugin_credentials_reject_cross_kind_collisions_and_encrypted_placeholders() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(tmp.path().to_owned(), true).unwrap();
        let id = "org.example.ssh-key";
        vault.snapshot.payload.keys=vec![serde_json::from_value(json!({
            "id":id,"label":"Fixture key","type":"ED25519","privateKey":"sample-private-key","source":"imported","category":"key","created":1
        })).unwrap()];
        vault.snapshot.payload.identities = vec![identity(id, "example")];
        assert!(!vault.plugin_credential_exists(id));
        assert!(vault.resolve_plugin_credential(id).is_none());
        vault.snapshot.payload.identities.clear();
        assert_eq!(
            vault.plugin_credential_labels(),
            vec![(id, "Fixture key", true)]
        );
        assert_eq!(
            vault.resolve_plugin_credential(id).as_deref(),
            Some("sample-private-key")
        );
        vault.snapshot.payload.keys[0].private_key =
            "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==".to_owned();
        assert!(!vault.plugin_credential_exists(id));
        assert!(vault.resolve_plugin_credential(id).is_none());
    }

    #[test]
    fn plugin_credentials_defer_marker_resolution_until_consumption() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(tmp.path().to_owned(), true).unwrap();
        let id = "org.example.reference";
        let mut record = identity(id, "example");
        let mut changes = vec![];
        vault.stage_new_identity(&mut record, &mut changes).unwrap();
        let slot = &changes[0].0;
        vault.snapshot.payload.identities = vec![record];
        assert!(vault.plugin_credential_exists(id));
        assert!(vault.resolve_plugin_credential(id).is_none());
        vault.store_secret(slot, "current-value").unwrap();
        assert_eq!(
            vault.resolve_plugin_credential(id).as_deref(),
            Some("current-value")
        );
        vault.delete_secret(slot).unwrap();
        assert!(vault.resolve_plugin_credential(id).is_none());
    }
}
