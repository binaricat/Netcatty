use super::*;
use netcatty_domain::credentials::is_encrypted_credential_placeholder as encrypted;
use netcatty_domain::importers::csv_key_path;

#[derive(Default)]
struct Candidates {
    values: BTreeSet<String>,
    unreadable: bool,
    blocked: bool,
}

impl Candidates {
    fn add(&mut self, value: &str) {
        if value.is_empty() || encrypted(Some(value)) {
            self.unreadable = true;
        } else {
            self.values.insert(value.to_owned());
        }
    }
}

impl VaultRuntime {
    /// Only export unambiguous credentials. Never validate via SSH, reconcile
    /// conflicts, or update the cache as part of a plaintext export.
    pub(in crate::runtime::vault_runtime) fn csv_export_passphrases(
        &self,
        payload: &SyncPayload,
    ) -> (BTreeMap<String, String>, usize) {
        let mut requested = BTreeSet::new();
        let mut unreadable = BTreeSet::new();
        for host in &payload.hosts {
            if host
                .protocol
                .as_ref()
                .is_some_and(|p| p.is_plugin() || p.as_str() == "serial")
            {
                continue;
            }
            let (key, path) = csv_key_path(host, &payload.keys);
            if path.is_empty() {
                continue;
            }
            if host
                .identity_file_id
                .as_ref()
                .is_some_and(|id| !id.is_empty())
            {
                let Some(key) = key.filter(|k| k.save_passphrase != Some(false)) else {
                    continue;
                };
                if encrypted(key.passphrase.as_deref()) {
                    unreadable.insert(path);
                } else if key.passphrase.as_ref().is_some_and(|p| !p.is_empty())
                    || key.save_passphrase != Some(true)
                {
                    // The codec uses the explicitly bound key first. Uninitialized
                    // references must not silently acquire another key's secret.
                    continue;
                }
            }
            requested.insert(path);
        }
        let mut phrases = BTreeMap::new();
        if requested.is_empty() {
            return (phrases, 0);
        }
        let mut paths = BTreeMap::<String, Candidates>::new();
        for key in payload
            .keys
            .iter()
            .filter(|k| k.source == KeySource::Reference)
        {
            let Some(path) = key.file_path.as_deref().filter(|p| !p.trim().is_empty()) else {
                continue;
            };
            let candidates = paths.entry(path_key(path)).or_default();
            if key.save_passphrase == Some(false) {
                candidates.blocked = true;
            } else if let Some(value) = key.passphrase.as_deref().filter(|p| !p.is_empty()) {
                candidates.add(value);
            }
        }
        let defaults = std::cell::OnceCell::new();
        for path in requested {
            let normal = path_key(path);
            let candidates = paths.entry(normal.clone()).or_default();
            if candidates.blocked {
                continue;
            }
            match self.load_secret(&slot(&normal)) {
                Ok(Some(value)) => candidates.add(&value),
                Ok(None) => (),
                Err(_) => candidates.unreadable = true,
            }
            match defaults.get_or_init(|| {
                self.load_passphrase_file().map(|file| {
                    let mut by_path = BTreeMap::<String, Vec<String>>::new();
                    for (alias, value) in file.entries {
                        by_path.entry(path_key(&alias)).or_default().push(value);
                    }
                    by_path
                })
            }) {
                Ok(file) => {
                    for value in file.get(&normal).into_iter().flatten() {
                        candidates.add(value);
                    }
                }
                Err(_) => candidates.unreadable = true,
            }
            if candidates.unreadable || candidates.values.len() > 1 {
                unreadable.insert(path);
            } else if let Some(value) = candidates.values.first() {
                phrases.insert(path.to_owned(), value.clone());
                unreadable.remove(path);
            }
        }
        (phrases, unreadable.len())
    }
}
