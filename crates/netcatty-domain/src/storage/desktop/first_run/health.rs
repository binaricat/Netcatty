//! Only the native importer creates this receipt. A normal profile, a source
//! directory or an in-session backup restore is not an installation handoff.
use super::*;

pub(super) const RECEIPT: &str = ".electron-first-window";

#[derive(serde::Serialize, serde::Deserialize)]
struct Pair {
    id: Uuid,
    vault: [u8; 32],
    settings: [u8; 32],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_passphrases: Option<[u8; 32]>,
}

fn matches_file(path: &Path, expected: [u8; 32]) -> Result<bool, DomainError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Ok(meta) if meta.is_file() => (),
        _ => return Err(invalid()),
    }
    use sha2::{Digest, Sha256};
    let mut file = indexed_db::open(path).map_err(|_| invalid())?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash).map_err(|_| invalid())?;
    if <[u8; 32]>::from(hash.finalize()) != expected {
        return Err(invalid());
    }
    Ok(true)
}

#[cfg(windows)]
use super::windows_io::move_new;

#[cfg(target_os = "linux")]
pub(super) fn move_new(from: &Path, to: &Path) -> Result<(), DomainError> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(|_| invalid())
}

pub(super) fn validate_credentials_directory(path: &Path, create: bool) -> Result<(), DomainError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !create => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(path).map_err(|_| invalid())?;
            }
            #[cfg(windows)]
            fs::create_dir(path).map_err(|_| invalid())?;
        }
        Ok(meta) if meta.is_dir() => (),
        _ => return Err(invalid()),
    }
    #[cfg(windows)]
    super::super::windows_io::check_directory(path).map_err(|_| invalid())?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path).map_err(|_| invalid())?;
        if !meta.is_dir() || meta.mode() & 0o022 != 0 || meta.uid() != rustix::process::geteuid().as_raw() { return Err(invalid()); }
    }
    Ok(())
}

impl FileVaultStore {
    pub(super) fn record_bookmarks(&self, id: Uuid, vault: &[u8]) -> Result<(), DomainError> {
        let bytes =
            serde_json::to_vec(&(id, backup_codec::digest(vault))).map_err(|_| invalid())?;
        Self::write_atomic(&self.root_dir.join(RECEIPT), &bytes)
    }

    #[cfg(test)]
    pub(super) fn record_import_pair(
        &self,
        id: Uuid,
        vault: &[u8],
        settings: &[u8],
    ) -> Result<(), DomainError> {
        self.record_import_with_file_passphrases(id, vault, settings, None)
    }

    pub(super) fn record_import_with_file_passphrases(
        &self, id: Uuid, vault: &[u8], settings: &[u8], file_passphrases: Option<&[u8]>,
    ) -> Result<(), DomainError> {
        let pair = Pair {
            id,
            vault: backup_codec::digest(vault),
            settings: backup_codec::digest(settings),
            file_passphrases: file_passphrases.map(backup_codec::digest),
        };
        Self::write_atomic(
            &self.root_dir.join(RECEIPT),
            &serde_json::to_vec(&pair).map_err(|_| invalid())?,
        )
    }

    // Validate all parts before moving any of them. A completed rename consumes
    // its staging name. Two copies or a missing part cannot prove ownership.
    pub(super) fn resume_import_pair(&self) -> Result<(), DomainError> {
        use std::io::Read;
        let receipt = self.root_dir.join(RECEIPT);
        match fs::symlink_metadata(&receipt) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Ok(meta) if meta.is_file() && meta.len() <= 512 => (),
            _ => return Err(invalid()),
        }
        let mut bytes = Vec::new();
        indexed_db::open(&receipt)
            .map_err(|_| invalid())?
            .take(513)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        if matches!(bytes.as_slice(), b"profile" | b"bookmarks" | b"profile+file") {
            return Ok(());
        }
        #[cfg(all(test, windows))]
        super::tests::kill::pause("journal");
        if bytes.starts_with(b"[") {
            let (id, digest): (Uuid, [u8; 32]) =
                serde_json::from_slice(&bytes).map_err(|_| invalid())?;
            let staged = self.root_dir.join(format!(".electron-{id}"));
            let vault = self.vault_file_path();
            let present = matches_file(&vault, digest)?;
            if present == matches_file(&staged, digest)?
                || !matches!(fs::symlink_metadata(self.root_dir.join(SETTINGS_FILE_NAME)), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(invalid());
            }
            if !present {
                move_new(&staged, &vault)?;
            }
            #[cfg(all(test, windows))]
            super::tests::kill::pause("vault");
            if !matches_file(&vault, digest)? {
                return Err(invalid());
            }
            return self.mark_import_pending(false);
        }
        let pair: Pair = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        let staged = self.root_dir.join(format!(".electron-{}", pair.id));
        let prefs = staged.with_extension("settings");
        let vault = self.vault_file_path();
        let settings = self.root_dir.join(SETTINGS_FILE_NAME);
        let has_vault = matches_file(&vault, pair.vault)?;
        let has_settings = matches_file(&settings, pair.settings)?;
        if (!has_vault && has_settings)
            || has_vault == matches_file(&staged, pair.vault)?
            || has_settings == matches_file(&prefs, pair.settings)?
        {
            return Err(invalid());
        }
        // This optional third part is already device-encrypted; the journal owns only
        // its digest, never plaintext. Check every name before publishing any.
        let secret = if let Some(digest) = pair.file_passphrases {
            let source = staged.with_extension("file-passphrases");
            let destination = ProfileSecrets::slot_path(&self.root_dir, "vault", crate::default_key_passphrases::SECRET_SLOT);
            let parent = destination.parent().ok_or_else(invalid)?;
            validate_credentials_directory(parent, false)?;
            let present = matches_file(&destination, digest)?;
            if (present && !has_settings) || present == matches_file(&source, digest)? {
                return Err(invalid());
            }
            Some((source, destination, digest, present))
        } else { None };
        if !has_vault {
            move_new(&staged, &vault)?;
        }
        #[cfg(all(test, windows))]
        super::tests::kill::pause("vault");
        if !has_settings {
            move_new(&prefs, &settings)?;
        }
        #[cfg(all(test, windows))]
        super::tests::kill::pause("both");
        if let Some((source, destination, digest, present)) = secret {
            if !present {
                validate_credentials_directory(destination.parent().ok_or_else(invalid)?, true)?;
                move_new(&source, &destination)?;
            }
            if !matches_file(&destination, digest)? { return Err(invalid()); }
        }
        if !matches_file(&vault, pair.vault)? || !matches_file(&settings, pair.settings)? {
            return Err(invalid());
        }
        if pair.file_passphrases.is_some() {
            Self::write_atomic(&self.root_dir.join(RECEIPT), b"profile+file")
        } else {
            self.mark_import_pending(true)
        }
    }

    // The pair journal becomes a health receipt only after both names are complete.
    pub(super) fn mark_import_pending(&self, settings: bool) -> Result<(), DomainError> {
        let kind: &[u8] = if settings { b"profile" } else { b"bookmarks" };
        Self::write_atomic(&self.root_dir.join(RECEIPT), kind)
    }

    fn pending_locked(&self) -> Result<bool, DomainError> {
        let path = self.root_dir.join(RECEIPT);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Ok(meta) if meta.is_file() && meta.len() <= 12 => (),
            _ => return Err(invalid()),
        }
        let regular = |p| fs::symlink_metadata(p).is_ok_and(|meta| meta.is_file());
        if !regular(self.vault_file_path()) {
            return Err(invalid());
        }
        match fs::read(path).map_err(|_| invalid())?.as_slice() {
            b"bookmarks" => Ok(true),
            b"profile" if regular(self.root_dir.join(SETTINGS_FILE_NAME)) => Ok(true),
            b"profile+file" if regular(self.root_dir.join(SETTINGS_FILE_NAME)) => {
                let device = self.device.as_ref().ok_or_else(invalid)?;
                let slot = crate::default_key_passphrases::SECRET_SLOT;
                let target = ProfileSecrets::slot_path(&self.root_dir, "vault", slot);
                // Validate the protected file through the same no-link checks
                // as publication, before attempting to open it with the device.
                indexed_db::open(&target).map_err(|_| invalid())?;
                let raw = ProfileSecrets::new(device.clone(), "vault").get_secret(slot)?.ok_or_else(invalid)?;
                let file: crate::default_key_passphrases::DefaultKeyPassphraseFile = serde_json::from_str(&raw).map_err(|_| invalid())?;
                if file.entries.is_empty() { return Err(invalid()); }
                Ok(true)
            }
            _ => Err(invalid()),
        }
    }

    pub fn desktop_import_pending(&self) -> Result<bool, DomainError> {
        let _guard = self.write_lock()?;
        self.resume_import_pair()?;
        self.pending_locked()
    }

    pub fn confirm_desktop_import(&self) -> Result<(), DomainError> {
        let _guard = self.write_lock()?;
        if !self.pending_locked()? {
            return Err(invalid());
        }
        fs::remove_file(self.root_dir.join(RECEIPT)).map_err(|_| invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_pair_only_completes_verified_missing_names() {
        for case in [
            "prepared",
            "vault",
            "both",
            "edited",
            "missing",
            "corrupt",
            "duplicate",
        ] {
            let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
            let open = || FileVaultStore::with_dir(root.clone());
            let id = Uuid::new_v4();
            let a = root.join(format!(".electron-{id}"));
            let b = a.with_extension("settings");
            let vault = open().vault_file_path();
            let settings = root.join(SETTINGS_FILE_NAME);
            FileVaultStore::write_atomic(&a, b"original").unwrap();
            FileVaultStore::write_atomic(&b, b"preferences").unwrap();
            open()
                .record_import_pair(id, b"original", b"preferences")
                .unwrap();
            let receipt = fs::read(root.join(RECEIPT)).unwrap();
            if case != "prepared" {
                move_new(&a, &vault).unwrap();
            }
            match case {
                "both" => move_new(&b, &settings).unwrap(),
                "edited" => fs::write(&vault, b"new data").unwrap(),
                "missing" => fs::remove_file(&b).unwrap(),
                "corrupt" => fs::write(&b, b"replacement").unwrap(),
                "duplicate" => fs::write(&a, b"original").unwrap(),
                _ => (),
            }
            for _ in 0..2 {
                if matches!(case, "prepared" | "vault" | "both") {
                    assert!(open().desktop_import_pending().unwrap());
                    assert_eq!(fs::read(&vault).unwrap(), b"original");
                    assert_eq!(fs::read(&settings).unwrap(), b"preferences");
                    assert!(!a.exists() && !b.exists());
                } else {
                    assert!(open().desktop_import_pending().is_err());
                    assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), receipt);
                    assert_eq!(
                        fs::read(&vault).unwrap(),
                        if case == "edited" {
                            b"new data"
                        } else {
                            b"original"
                        }
                    );
                    assert!(!settings.exists());
                    assert_eq!(b.exists(), case != "missing");
                }
            }
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn file_passphrase_import_journal_recovers_without_overwriting_native_secret() {
        use std::sync::Arc;
        for case in ["prepared", "vault", "both", "all", "missing", "corrupt", "existing", "duplicate"] {
            let root = std::env::temp_dir().canonicalize().unwrap().join(Uuid::new_v4().to_string());
            let system = Arc::new(MemorySecretStore::default());
            let device = Device::new(root.clone(), system.clone());
            let store = FileVaultStore::with_device(root.clone(), device.clone());
            let secrets = ProfileSecrets::new(device, "vault");
            let slot = crate::default_key_passphrases::SECRET_SLOT;
            let raw = r#"{"entries":{"/synthetic/key":"fixture-passphrase"}}"#;
            let encrypted = secrets.stage_value(slot, raw).unwrap();
            assert!(!encrypted.contains("fixture-passphrase"));
            let id = Uuid::new_v4();
            let staged = root.join(format!(".electron-{id}"));
            let prefs = staged.with_extension("settings");
            let key = staged.with_extension("file-passphrases");
            let target = ProfileSecrets::slot_path(&root, "vault", slot);
            let vault = store.vault_file_path();
            let settings = root.join(SETTINGS_FILE_NAME);
            FileVaultStore::write_atomic(&staged, b"original").unwrap();
            FileVaultStore::write_atomic(&prefs, b"preferences").unwrap();
            FileVaultStore::write_atomic(&key, encrypted.as_bytes()).unwrap();
            store.record_import_with_file_passphrases(id, b"original", b"preferences", Some(encrypted.as_bytes())).unwrap();
            let receipt = fs::read(root.join(RECEIPT)).unwrap();
            assert!(receipt.len() <= 512);
            if matches!(case, "vault" | "both" | "all") { move_new(&staged, &vault).unwrap(); }
            if matches!(case, "both" | "all") { move_new(&prefs, &settings).unwrap(); }
            if case == "all" {
                validate_credentials_directory(target.parent().unwrap(), true).unwrap();
                move_new(&key, &target).unwrap();
            }
            match case {
                "missing" => fs::remove_file(&key).unwrap(),
                "corrupt" => fs::write(&key, b"wrong").unwrap(),
                "existing" => FileVaultStore::write_atomic(&target, b"keep").unwrap(),
                "duplicate" => FileVaultStore::write_atomic(&target, encrypted.as_bytes()).unwrap(),
                _ => (),
            }
            for _ in 0..2 {
                if matches!(case, "prepared" | "vault" | "both" | "all") {
                    assert!(store.desktop_import_pending().unwrap());
                    let cold = ProfileSecrets::new(Device::new(root.clone(), system.clone()), "vault");
                    assert_eq!(cold.get_secret(slot).unwrap().as_deref(), Some(raw));
                    assert!(!key.exists() && !staged.exists() && !prefs.exists());
                    assert_eq!(fs::read(&vault).unwrap(), b"original");
                    assert_eq!(fs::read(&settings).unwrap(), b"preferences");
                } else {
                    assert!(store.desktop_import_pending().is_err());
                    assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), receipt);
                    assert!(!vault.exists() && !settings.exists());
                    if case == "existing" { assert_eq!(fs::read(&target).unwrap(), b"keep"); }
                }
            }
            if matches!(case, "prepared" | "vault" | "both" | "all") {
                // The first-window could run later, after a damaged or missing
                // encrypted sidecar. Do not report successful migration then.
                fs::remove_file(&target).unwrap();
                assert!(store.desktop_import_pending().is_err());
                assert!(store.confirm_desktop_import().is_err());
            }
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn first_window_receipt_survives_interruption_and_is_consumed_once() {
        for settings in [true, false] {
            let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
            let open = || FileVaultStore::with_dir(root.clone());
            assert!(!open().desktop_import_pending().unwrap());
            open().mark_import_pending(settings).unwrap();
            assert!(open().desktop_import_pending().is_err());
            open().write_snapshot(&VaultSnapshot::default()).unwrap();
            if settings {
                assert!(open().desktop_import_pending().is_err());
                assert!(open().confirm_desktop_import().is_err());
                fs::write(root.join(SETTINGS_FILE_NAME), b"{}").unwrap();
            }
            assert!(open().desktop_import_pending().unwrap());
            assert!(open().desktop_import_pending().unwrap());
            open().confirm_desktop_import().unwrap();
            assert!(open().confirm_desktop_import().is_err());
            assert!(!open().desktop_import_pending().unwrap());
            fs::write(root.join(RECEIPT), b"invalid").unwrap();
            assert!(open().desktop_import_pending().is_err());
            fs::remove_dir_all(root).unwrap();
        }
    }
}
