#[cfg(test)]
mod export_tests;
mod export;
mod ssh_passphrases;

use super::*;
use netcatty_domain::default_key_passphrases::DefaultKeyPassphraseFile;
use sha2::{Digest, Sha256};

pub(super) const DEFAULT_KEY_PASSPHRASES: &str = netcatty_domain::default_key_passphrases::SECRET_SLOT;

fn home_dir() -> Option<String> {
    dirs::home_dir().map(|path| path.to_string_lossy().into_owned())
}

fn path_key(path: &str) -> String {
    let path = path.trim();
    if path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\") || path.starts_with("//") {
        return path.replace('\\', "/").to_lowercase();
    }
    let expanded = crate::runtime::local_shell::expanded_dir(path);
    expanded
        .as_ref()
        .and_then(|p| p.canonicalize().ok())
        .or(expanded)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}
fn slot(normal: &str) -> String {
    format!(
        "ssh:file-passphrase:{:x}",
        Sha256::digest(normal.as_bytes())
    )
}

impl VaultRuntime {
    pub(crate) fn load_passphrase_file(&self) -> Result<DefaultKeyPassphraseFile, DomainError> {
        match self.load_secret(DEFAULT_KEY_PASSPHRASES)? {
            Some(raw) => serde_json::from_str(&raw)
                .map_err(|err| DomainError::Storage(format!("read default key passphrases: {err}"))),
            None => Ok(DefaultKeyPassphraseFile::default()),
        }
    }

    fn store_passphrase_file(&self, file: &DefaultKeyPassphraseFile) -> Result<(), DomainError> {
        let raw = serde_json::to_string(file)
            .map_err(|err| DomainError::Storage(format!("write default key passphrases: {err}")))?;
        self.store_secret(DEFAULT_KEY_PASSPHRASES, &raw)
    }

    pub(crate) fn save_default_key_passphrase(
        &self,
        path: &str,
        passphrase: &str,
    ) -> Result<(), DomainError> {
        let mut file = self.load_passphrase_file()?;
        file.save(path, passphrase, home_dir().as_deref());
        self.store_passphrase_file(&file)
    }

    pub(crate) fn load_default_key_passphrase(
        &self,
        path: &str,
    ) -> Result<Option<String>, DomainError> {
        Ok(self
            .load_passphrase_file()?
            .load(path, home_dir().as_deref())
            .map(str::to_owned))
    }

    pub(crate) fn remove_default_key_passphrase(&self, path: &str) -> Result<(), DomainError> {
        let mut file = self.load_passphrase_file()?;
        file.remove(&[path.to_owned()], home_dir().as_deref());
        self.store_passphrase_file(&file)
    }

    /// Called with the credential and vault locks held. Only the last reference
    /// owns removal of the shared default and CSV-imported path credentials.
    pub(super) fn stage_reference_deletion(
        &self,
        deleted: &SshKey,
        keys: &[SshKey],
        rollback: &mut Vec<(String, Option<String>)>,
    ) -> Result<(), DomainError> {
        use netcatty_domain::default_key_passphrases::{alias_paths, path_key as alias_key};
        let Some(path) = deleted.file_path.as_deref().filter(|p| !p.trim().is_empty()) else {
            return Ok(());
        };
        let home = home_dir();
        let aliases = alias_paths(path, home.as_deref());
        let names: BTreeSet<_> = aliases.iter().map(|alias| alias_key(alias)).collect();
        let remaining = keys.iter()
            .filter(|k| k.id != deleted.id && k.source == KeySource::Reference)
            .filter_map(|k| k.file_path.as_deref());
        if remaining.clone().any(|other| {
            alias_paths(other, home.as_deref()).iter().any(|s| names.contains(&alias_key(s)))
        }) {
            return Ok(());
        }
        let mut file = self.load_passphrase_file()?;
        let count = file.entries.len();
        file.remove(&aliases, home.as_deref());
        if file.entries.len() != count {
            let previous = self.load_secret(DEFAULT_KEY_PASSPHRASES)?;
            self.store_passphrase_file(&file)?;
            rollback.push((DEFAULT_KEY_PASSPHRASES.into(), previous));
        }
        // CSV also indexes by canonical path. A distinct symlink may still
        // share that slot even though it uses a separate default-key entry.
        let slots: BTreeSet<_> = aliases.iter().map(|alias| path_key(alias)).collect();
        for normal in slots {
            let cache = slot(&normal);
            let Some(value) = self.load_secret(&cache)? else { continue };
            if remaining.clone().any(|other| path_key(other) == normal) {
                continue;
            }
            self.delete_secret(&cache)?;
            rollback.push((cache, Some(value)));
        }
        Ok(())
    }

    fn file_passphrases(
        &self,
        normal: &str,
        keys: &[SshKey],
        verify_import: bool,
    ) -> Result<BTreeSet<String>, DomainError> {
        let mut values = BTreeSet::new();
        if let Some(p) = self.load_secret(&slot(normal))? {
            values.insert(p);
        }
        for key in keys.iter().filter(|k| {
            k.source == KeySource::Reference
                && k.file_path
                    .as_deref()
                    .is_some_and(|p| path_key(p) == normal)
        }) {
            if !verify_import && key.save_passphrase == Some(false) {
                continue;
            }
            if let Some(p) = key.passphrase.as_ref() {
                if netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(p)) {
                    return Err(DomainError::SecretStore(
                        "The saved key passphrase could not be read".into(),
                    ));
                }
                if !p.is_empty() {
                    values.insert(p.clone());
                }
            }
            if let Some(p) = self.load_secret(&format!("key:{}:passphrase", key.id))? {
                values.insert(p);
            }
        }
        if verify_import {
            // The exact alias may agree with the CSV while a second saved alias
            // conflicts. Saving would remove both, so first verify every value.
            for (alias, saved) in self.load_passphrase_file()?.entries {
                if path_key(&alias) == normal {
                    values.insert(saved);
                }
            }
            if values.iter().any(|v| v.is_empty() ||
                netcatty_domain::credentials::is_encrypted_credential_placeholder(Some(v))) {
                return Err(DomainError::SecretStore("Unreadable key passphrase".into()));
            }
        } else if let Some(saved) = self.load_default_key_passphrase(normal)? {
            values.insert(saved);
        }
        Ok(values)
    }
    pub(crate) fn remembered_file_passphrase(
        &self,
        path: &str,
        keys: &[SshKey],
    ) -> Result<Option<String>, DomainError> {
        let mut values = self.file_passphrases(&path_key(path), keys, false)?;
        Ok(if values.len() == 1 {
            values.pop_first()
        } else {
            None
        })
    }
    pub(super) fn remember_csv_passphrases(
        &mut self,
        entries: &[(String, String)],
        rollback: &mut Vec<(String, Option<String>)>,
        warnings: &mut Vec<String>,
    ) -> Result<(), DomainError> {
        if entries.is_empty() {
            return Ok(());
        }
        let keys = self.store.load_snapshot()?.payload.keys;
        let mut requested = BTreeMap::<String, BTreeSet<&str>>::new();
        for (path, p) in entries {
            requested.entry(path_key(path)).or_default().insert(p);
        }
        for (normal, values) in requested {
            let existing = match self.file_passphrases(&normal, &keys, true) {
                Ok(values) => values,
                Err(_) => {
                    warnings.push(format!(
                        "An existing passphrase for {normal} could not be read."
                    ));
                    continue;
                }
            };
            let value = values.first().copied().unwrap_or_default();
            if values.len() != 1 || existing.iter().any(|saved| saved != value) {
                warnings.push(format!(
                    "Conflicting key passphrases for {normal} were skipped."
                ));
                continue;
            }
            let mut targets = vec![slot(&normal)];
            for key in keys.iter().filter(|k| {
                k.source == KeySource::Reference
                    && k.file_path
                        .as_deref()
                        .is_some_and(|p| path_key(p) == normal)
            }) {
                targets.push(format!("key:{}:passphrase", key.id));
                if let Some(k) = self
                    .snapshot
                    .payload
                    .keys
                    .iter_mut()
                    .find(|k| k.id == key.id)
                {
                    k.save_passphrase = Some(true);
                    k.passphrase = None;
                }
            }
            for id in targets {
                let old = self.load_secret(&id)?;
                if old.as_deref() != Some(value) {
                    rollback.push((id.clone(), old));
                    self.store_secret(&id, value)?;
                }
            }
            // A failed host commit must also restore the shared default-key map.
            if !rollback.iter().any(|(key, _)| key == DEFAULT_KEY_PASSPHRASES) {
                rollback.push((DEFAULT_KEY_PASSPHRASES.into(), self.load_secret(DEFAULT_KEY_PASSPHRASES)?));
            }
            self.save_default_key_passphrase(&normal, value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn importing_credentials_uses_secret_storage_and_existing_key_conflicts_do_not_overwrite() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let sample = "Groups,Label,Hostname/IP,Username,Password,KeyPath,Passphrase\r\nOps,First,first.invalid,ops,fixture-host-password,~/.ssh/fixture-import-key,fixture-key-passphrase\r\n";
        let first = vault.import_from_str(ImportFormat::Csv, sample).unwrap();
        let id = &first.hosts[0].id;
        let reopened = vault.reopen().unwrap();
        assert_eq!(
            reopened
                .load_secret(&format!("host:password:{id}"))
                .unwrap()
                .as_deref(),
            Some("fixture-host-password")
        );
        assert_eq!(
            reopened
                .remembered_file_passphrase("~/.ssh/fixture-import-key", &[])
                .unwrap()
                .as_deref(),
            Some("fixture-key-passphrase")
        );
        let bytes = std::fs::read_to_string(vault.store.vault_file_path()).unwrap();
        for value in ["fixture-host-password", "fixture-key-passphrase"] {
            assert!(!bytes.contains(value));
        }
        let exported = reopened.export_hosts(ExportFormat::Csv).unwrap();
        assert!(
            exported
                .contains("fixture-host-password,~/.ssh/fixture-import-key,fixture-key-passphrase")
        );
        let next = sample
            .replace("first.invalid", "another.invalid")
            .replace("fixture-key-passphrase", "different-secret");
        let result = vault.import_from_str(ImportFormat::Csv, &next).unwrap();
        assert!(result.warnings.iter().any(|s| s.contains("Conflicting")));
        assert_eq!(
            vault
                .remembered_file_passphrase("~/.ssh/fixture-import-key", &[])
                .unwrap()
                .as_deref(),
            Some("fixture-key-passphrase")
        );
        let ambiguous = "Hostname/IP,KeyPath,Passphrase\r\na.invalid,/fixture/other,key-one\r\nb.invalid,/fixture/other,key-two\r\n";
        let result = vault.import_from_str(ImportFormat::Csv, ambiguous).unwrap();
        assert!(result.warnings.iter().any(|s| s.contains("Conflicting")));
        assert_eq!(
            vault
                .remembered_file_passphrase("/fixture/other", &[])
                .unwrap(),
            None
        );
        vault
            .save_default_key_passphrase("~/.ssh/alias-only-key", "alias-passphrase")
            .unwrap();
        assert_eq!(
            vault
                .load_default_key_passphrase("~/.ssh/alias-only-key")
                .unwrap()
                .as_deref(),
            Some("alias-passphrase")
        );
        let bytes = std::fs::read_to_string(vault.store.vault_file_path()).unwrap();
        assert!(!bytes.contains("alias-passphrase"));
    }

    #[test]
    fn csv_jump_uses_the_existing_host_and_moba_master_password_stays_out_of_the_vault_file() {
        let profile = tempfile::tempdir().unwrap();
        let mut vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        vault
            .upsert_host(Host {
                id: "vault-jump".into(),
                label: "Bastion".into(),
                hostname: "bastion.example.com".into(),
                username: "alice".into(),
                port: Some(22),
                group: Some("Prod".into()),
                ..Default::default()
            })
            .unwrap();
        let imported = vault
            .import_texts(
                ImportFormat::Csv,
                &["Groups,Hostname,Username,ProxyJump\nProd,app.example.com,root,alice@bastion.example.com\n"],
                None,
            )
            .unwrap();
        let app = imported
            .hosts
            .iter()
            .find(|host| host.hostname == "app.example.com")
            .unwrap();
        assert_eq!(
            app.host_chain.as_ref().unwrap().host_ids,
            vec!["vault-jump".to_string()]
        );
        let moba = "\
[Sesspass]
Administrator@WIN=dummy
[Passwords]
deploy@10.0.0.20=8rIS+eYGJUNxJGMm7Q==
[Bookmarks]
SubRep=
ImgNum=42
web-server=#109#0%10.0.0.20%2222%deploy%%-1%-1%%%%%0%0%0%%%-1%0%0%0%%1080%%0%0%1%#MobaFont%10%0%0%-1#0# #-1
";
        let imported = vault
            .import_texts_with(ImportFormat::MobaxtermIni, &[moba], None, Some(" 12345678"))
            .unwrap();
        let host = imported.hosts.iter().find(|host| host.label == "web-server").unwrap();
        assert_eq!(
            vault
                .load_secret(&format!("host:password:{}", host.id))
                .unwrap()
                .as_deref(),
            Some("spaced-secret")
        );
        let raw = std::fs::read_to_string(vault.store.vault_file_path()).unwrap();
        assert!(!raw.contains("spaced-secret"));
        assert!(!raw.contains(" 12345678"));
        assert!(!vault.ensure_app_version_backup("1.0.0").unwrap());
        assert!(vault.ensure_app_version_backup("1.1.0").unwrap());
        assert!(vault
            .list_local_backups()
            .unwrap()
            .iter()
            .any(|backup| backup.reason == "app_version_change" && backup.host_count > 0));
    }
}
